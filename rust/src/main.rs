mod commands;
mod config;
mod constants;
mod db;
mod formatters;
mod tasks;
mod voice_events;
mod voice_state_manager;
mod backup_db;
mod webhook_log;

use commands::BotCommands;
use tasks::BotTasks;
use voice_events::{SleepCheckManager, VoiceEvents};
use voice_state_manager::{BotStatusUpdater, CallNotificationManager, StatisticalSessionManager, VoiceStateManager};
use serenity::http::Http;
use serenity::prelude::*;
use std::sync::Arc;
use tracing::{error, info};
use tracing_subscriber::{fmt, layer::SubscriberExt, util::SubscriberInitExt, Layer};

struct BotData;

impl TypeMapKey for BotData {
    type Value = Arc<AppState>;
}

pub struct AppState {
    pub sleep_check_manager: SleepCheckManager,
    pub voice_state_manager: VoiceStateManager,
    pub bot_commands: BotCommands,
    pub http: Arc<Http>,
    pub webhook_logger: webhook_log::WebhookLogger,
}

#[tokio::main]
async fn main() {
    // ログディレクトリを作成（存在しない場合）
    let _ = std::fs::create_dir_all("logs");

    // 日替わりローテーション付きファイルアペンダー（非ブロッキング）
    let file_appender = tracing_appender::rolling::daily("logs", "bot.log");
    let (non_blocking_file, _guard) = tracing_appender::non_blocking(file_appender);

    tracing_subscriber::registry()
        .with(
            fmt::layer()
                .with_ansi(true)
                .with_writer(std::io::stdout)
                .with_filter(
                    tracing_subscriber::EnvFilter::builder()
                        .with_default_directive(tracing::Level::INFO.into())
                        .from_env_lossy(),
                ),
        )
        .with(
            fmt::layer()
                .with_writer(non_blocking_file)
                .with_ansi(false)
                .with_filter(
                    tracing_subscriber::EnvFilter::builder()
                        .with_default_directive(tracing::Level::INFO.into())
                        .from_env_lossy(),
                ),
        )
        .init();

    dotenvy::dotenv().ok();

    let token = std::env::var("DISCORD_BOT_TOKEN")
        .expect("DISCORD_BOT_TOKEN environment variable is not set.");

    if let Err(e) = db::init_db().await {
        error!("Database initialization failed: {}", e);
        std::process::exit(1);
    }
    info!("Database initialized.");

    // 起動時に1回バックアップを実行
    if let Err(e) = backup_db::backup_database().await {
        error!("Startup database backup failed: {}", e);
    } else {
        info!("Startup database backup completed.");
    }

    config::load_channels_from_file();

    let http = Arc::new(Http::new(&token));
    let sleep_check_mgr = SleepCheckManager::new(http.clone());
    sleep_check_mgr.load_active_muted_members().await;

    let call_notification_mgr = CallNotificationManager::new();
    let statistical_session_mgr = StatisticalSessionManager::new();
    let bot_status_updater = BotStatusUpdater::new();
    let voice_state_mgr = VoiceStateManager::new(
        call_notification_mgr,
        statistical_session_mgr,
        bot_status_updater,
    );

    let bot_commands = BotCommands::new(
        sleep_check_mgr.clone(),
        voice_state_mgr.clone(),
    );

    let webhook_url = std::env::var("DISCORD_WEBHOOK_URL").ok();
    let webhook_logger = webhook_log::WebhookLogger::new(webhook_url);

    let app_state = Arc::new(AppState {
        sleep_check_manager: sleep_check_mgr,
        voice_state_manager: voice_state_mgr,
        bot_commands,
        http: http.clone(),
        webhook_logger,
    });

    // 定期タスクロープをバックグラウンドで開始（client.start()より前にスポーン）
    let tasks_http = app_state.http.clone();
    let tasks_vsm = app_state.voice_state_manager.clone();
    tokio::spawn(async move {
        BotTasks::run_task_loop(tasks_http, tasks_vsm).await;
    });

    let intents = GatewayIntents::all();
    let mut builder = Client::builder(&token, intents);

    // イベントハンドラを登録
    let voice_events = VoiceEvents::new(
        app_state.sleep_check_manager.clone(),
        app_state.voice_state_manager.clone(),
    );
    builder = builder.event_handler(voice_events);

    let mut client = builder.await.expect("Error creating client");

    {
        let mut data = client.data.write().await;
        data.insert::<BotData>(Arc::clone(&app_state));
    }

    if let Err(e) = client.start().await {
        error!("Bot error: {}", e);
    }
}

// コマンド同期は VoiceEvents::ready ハンドラ内で実行（serenity 0.12 の制約により）
