use crate::backup_db;
use crate::constants;
use crate::db;
use crate::formatters;
use crate::voice_state_manager::VoiceStateManager;
use chrono::{Datelike, Timelike};
use serenity::all::{Colour, CreateEmbed};
use serenity::builder::CreateMessage;
use serenity::http::Http;
use serenity::model::id::{ChannelId, UserId};
use std::sync::Arc;
use tokio::time::{interval, Duration};
use tracing::{debug, error, info};

pub struct BotTasks {}

impl BotTasks {
    #[allow(dead_code)]
    pub fn new() -> Self {
        Self {}
    }

    /// 定期タスクロープ：毎分チェックして月次/年次統計とDBバックアップを実行
    pub async fn run_task_loop(http: Arc<Http>, voice_state_mgr: VoiceStateManager) {
        let mut interval = interval(Duration::from_secs(60));
        let mut last_backup_time: Option<chrono::DateTime<chrono::Utc>> = None;
        let mut backup_skipped: bool = false;
        loop {
            interval.tick().await;
            let now = chrono::Utc::now().with_timezone(&chrono_tz::Asia::Tokyo);

            // 月次統計：毎月1日 18:00
            if now.day() == 1 && now.hour() == 18 && now.minute() == 0 {
                Self::send_monthly_stats_task(&http).await;
            }

            // 年次統計：12月31日 18:00
            if now.month() == 12 && now.day() == 31 && now.hour() == 18 && now.minute() == 0 {
                Self::send_annual_stats_task(&http).await;
            }

            // DBバックアップ：1日1回周期、ボイスチャンネルに誰もいなくなってから30分経過後
            // スキップ済みフラグが立っている場合は24時間周期を無視して即実行対象とする
            let now_utc = chrono::Utc::now();
            let interval_elapsed = last_backup_time.map_or(true, |last| {
                (now_utc - last).num_seconds() >= constants::BACKUP_INTERVAL_SECS
            });
            let should_check_backup = interval_elapsed || backup_skipped;

            if should_check_backup {
                // ボイスチャンネルに1人でもいればスキップ
                if voice_state_mgr.is_anyone_in_voice_channel().await {
                    backup_skipped = true;
                    debug!("Skipping backup: voice channel is not empty");
                } else {
                    // 通話終了から30分経過しているか確認
                    let last_call_end = voice_state_mgr.get_last_call_end_time().await;
                    let idle_enough = match last_call_end {
                        Some(t) => (now_utc - t).num_seconds() >= constants::CALL_IDLE_WAIT_SECS,
                        None => true, // 通話履歴がない場合は即実行可能
                    };

                    if idle_enough {
                        info!("Starting scheduled database backup.");
                        match backup_db::backup_database().await {
                            Ok(()) => {
                                last_backup_time = Some(now_utc);
                                backup_skipped = false;
                                info!("Scheduled database backup completed.");
                            }
                            Err(e) => {
                                error!("Scheduled database backup failed: {}", e);
                            }
                        }
                    } else {
                        debug!("Skipping backup: call ended less than 30 minutes ago");
                    }
                }
            }
        }
    }

    pub async fn send_monthly_stats_task(http: &Arc<Http>) {
        let now = chrono::Utc::now().with_timezone(&chrono_tz::Asia::Tokyo);
        let prev_month = (now - chrono::Duration::days(1)).format("%Y-%m").to_string();
        info!("Starting monthly stats task for {}.", prev_month);

        use crate::db::get_pool;

        let pool = get_pool();
        let rows: Vec<(String,)> = match sqlx::query_as("SELECT guild_id FROM settings")
            .fetch_all(pool)
            .await
        {
            Ok(r) => r,
            Err(e) => {
                error!("Failed to get guilds from settings: {}", e);
                return;
            }
        };

        for (guild_id_str,) in rows {
            let guild_id: u64 = match guild_id_str.parse() {
                Ok(id) => id,
                Err(_) => continue,
            };

            let nc_id = match crate::config::get_notification_channel_id(guild_id) {
                Some(id) => id,
                None => continue,
            };

            let sessions_data = match db::get_monthly_voice_sessions(&prev_month).await {
                Ok(s) => s,
                Err(e) => {
                    error!("Failed to get monthly sessions: {}", e);
                    continue;
                }
            };

            if sessions_data.is_empty() {
                let embed = CreateEmbed::new()
                    .title(constants::EMBED_TITLE_MONTHLY_STATS)
                    .description(format!("{}は通話記録がありませんでした", prev_month))
                    .colour(Colour::from(constants::EMBED_COLOR_WARNING));
                let _ = ChannelId::new(nc_id).send_message(http, CreateMessage::new().embed(embed)).await;
                continue;
            }

            let monthly_avg = sessions_data.iter().map(|s| s.duration).sum::<i64>() / sessions_data.len() as i64;
            let longest = sessions_data.iter().max_by_key(|s| s.duration).unwrap();
            let longest_duration = longest.duration;
            let longest_date = formatters::convert_utc_to_jst(
                chrono::DateTime::parse_from_rfc3339(&longest.start_time)
                    .unwrap_or_else(|_| chrono::Utc::now().into()).into()
            ).format("%Y/%m/%d").to_string();

            let participants_map = db::get_participants_by_session_ids(&[longest.id]).await;
            let participants = participants_map.get(&longest.id).cloned().unwrap_or_default();
            let participant_names: Vec<String> = {
                let mut names = Vec::new();
                for &pid in &participants {
                    match http.get_user(UserId::new(pid as u64)).await {
                        Ok(user) => names.push(user.name),
                        Err(_) => names.push(pid.to_string()),
                    }
                }
                names
            };

            let embed = CreateEmbed::new()
                .title(format!("【{}】通話統計情報", prev_month))
                .colour(Colour::from(constants::EMBED_COLOR_SUCCESS))
                .field(constants::EMBED_FIELD_AVERAGE_CALL_TIME, formatters::format_duration(monthly_avg), false)
                .field(constants::EMBED_FIELD_LONGEST_CALL, format!("{}（{})\n参加: {}", formatters::format_duration(longest_duration), longest_date, participant_names.join(", ")), false);

            let _ = ChannelId::new(nc_id).send_message(http, CreateMessage::new().embed(embed)).await;
            info!("Monthly stats sent for guild {}.", guild_id);
        }
    }

    pub async fn send_annual_stats_task(http: &Arc<Http>) {
        let now = chrono::Utc::now().with_timezone(&chrono_tz::Asia::Tokyo);
        let year = now.year().to_string();
        info!("Starting annual stats task for {}.", year);

        use crate::db::get_pool;

        let pool = get_pool();
        let rows: Vec<(String,)> = match sqlx::query_as("SELECT guild_id FROM settings")
            .fetch_all(pool)
            .await
        {
            Ok(r) => r,
            Err(e) => {
                error!("Failed to get guilds from settings: {}", e);
                return;
            }
        };

        for (guild_id_str,) in rows {
            let guild_id: u64 = match guild_id_str.parse() {
                Ok(id) => id,
                Err(_) => continue,
            };

            let nc_id = match crate::config::get_notification_channel_id(guild_id) {
                Some(id) => id,
                None => continue,
            };

            let sessions_data = match db::get_annual_voice_sessions(&year).await {
                Ok(s) => s,
                Err(e) => {
                    error!("Failed to get annual sessions: {}", e);
                    continue;
                }
            };

            if sessions_data.is_empty() {
                let embed = CreateEmbed::new()
                    .title(constants::EMBED_TITLE_ANNUAL_STATS)
                    .description(format!("{}年は通話記録がありませんでした", year))
                    .colour(Colour::from(constants::EMBED_COLOR_WARNING));
                let _ = ChannelId::new(nc_id).send_message(http, CreateMessage::new().embed(embed)).await;
                continue;
            }

            let avg_duration = sessions_data.iter().map(|s| s.duration).sum::<i64>() / sessions_data.len() as i64;
            let longest = sessions_data.iter().max_by_key(|s| s.duration).unwrap();
            let longest_duration = longest.duration;
            let longest_date = formatters::convert_utc_to_jst(
                chrono::DateTime::parse_from_rfc3339(&longest.start_time)
                    .unwrap_or_else(|_| chrono::Utc::now().into()).into()
            ).format("%Y/%m/%d").to_string();

            let participants_map = db::get_participants_by_session_ids(&[longest.id]).await;
            let participants = participants_map.get(&longest.id).cloned().unwrap_or_default();
            let participant_names: Vec<String> = {
                let mut names = Vec::new();
                for &pid in &participants {
                    match http.get_user(UserId::new(pid as u64)).await {
                        Ok(user) => names.push(user.name),
                        Err(_) => names.push(pid.to_string()),
                    }
                }
                names
            };

            let embed = CreateEmbed::new()
                .title(format!("【{}年】年間通話統計情報", year))
                .colour(Colour::from(constants::EMBED_COLOR_MILESTONE))
                .field("年間: 平均通話時間", formatters::format_duration(avg_duration), false)
                .field("年間: 最長通話", format!("{}（{}）\n参加: {}", formatters::format_duration(longest_duration), longest_date, participant_names.join(", ")), false);

            let _ = ChannelId::new(nc_id).send_message(http, CreateMessage::new().embed(embed)).await;
            info!("Annual stats sent for guild {}.", guild_id);
        }
    }
}
