use crate::config;
use crate::constants;
use crate::db;
use crate::formatters;
use crate::voice_state_manager::VoiceStateManager;
use serenity::all::{Colour, CreateEmbed, CreateInteractionResponse, CreateInteractionResponseMessage, EditInteractionResponse};
use serenity::builder::{CreateCommandOption, CreateMessage, EditMember};
use serenity::http::Http;
use serenity::model::id::{ChannelId, GuildId, UserId};
use serenity::all::ReactionType;
use serenity::model::prelude::*;
use serenity::prelude::*;
use sqlx::Row;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use chrono::Datelike;
use tracing::{debug, error, info, warn};

// --- SleepCheckManager ---

#[derive(Clone)]
pub struct SleepCheckManager {
    pub lonely_voice_channels: Arc<RwLock<HashMap<(u64, u64), LonelyChannelInfo>>>,
    pub sleep_check_messages: Arc<RwLock<HashMap<u64, SleepCheckMessageInfo>>>,
    pub bot_muted_members: Arc<RwLock<Vec<u64>>>,
    pub pending_reaction_waits: Arc<RwLock<HashMap<u64, ReactionWaitInfo>>>,
    pub http: Arc<Http>,
}

#[derive(Clone, Debug)]
pub struct LonelyChannelInfo {
    pub start_time: chrono::DateTime<chrono::Utc>,
    pub member_id: u64,
}

#[derive(Clone, Debug)]
pub struct SleepCheckMessageInfo {
    pub member_id: u64,
    pub channel_id: u64,
    pub notification_channel_id: u64,
}

#[derive(Clone, Debug)]
pub struct ReactionWaitInfo {
    pub member_id: u64,
    pub channel_id: u64,
    pub notification_channel_id: u64,
    pub guild_id: u64,
    pub message_id: u64,
}

impl SleepCheckManager {
    pub fn new(http: Arc<Http>) -> Self {
        info!("SleepCheckManager initialized.");
        Self {
            lonely_voice_channels: Arc::new(RwLock::new(HashMap::new())),
            sleep_check_messages: Arc::new(RwLock::new(HashMap::new())),
            bot_muted_members: Arc::new(RwLock::new(Vec::new())),
            pending_reaction_waits: Arc::new(RwLock::new(HashMap::new())),
            http,
        }
    }

    pub async fn load_active_muted_members(&self) {
        match db::get_all_active_muted_members().await {
            Ok(members) => {
                let mut muted = self.bot_muted_members.write().await;
                *muted = members.iter().map(|&x| x as u64).collect();
                info!("Loaded {} bot_muted_members from DB.", members.len());
            }
            Err(e) => {
                error!("Failed to load active muted members: {}", e);
            }
        }
    }

    pub async fn add_bot_muted_member(&self, member_id: u64) {
        let mut muted = self.bot_muted_members.write().await;
        if !muted.contains(&member_id) {
            muted.push(member_id);
        }
        drop(muted);

        if let Err(e) = db::add_active_muted_member(member_id as i64).await {
            error!("Failed to add active muted member to DB: {}", e);
        }
        info!("Added member {} to bot_muted_members.", member_id);
    }

    pub async fn remove_bot_muted_member(&self, member_id: u64) {
        let mut muted = self.bot_muted_members.write().await;
        muted.retain(|&id| id != member_id);
        drop(muted);

        if let Err(e) = db::remove_active_muted_member(member_id as i64).await {
            error!("Failed to remove active muted member from DB: {}", e);
        }
        info!("Removed member {} from bot_muted_members.", member_id);
    }

    pub async fn add_lonely_channel(&self, guild_id: u64, channel_id: u64, member_id: u64) {
        let key = (guild_id, channel_id);
        let mut channels = self.lonely_voice_channels.write().await;
        channels.insert(
            key,
            LonelyChannelInfo {
                start_time: chrono::Utc::now(),
                member_id,
            },
        );
        info!(
            "Channel {} ({}) has one or fewer members. Member: {}",
            channel_id, guild_id, member_id
        );
    }

    pub async fn remove_lonely_channel(&self, guild_id: u64, channel_id: u64) {
        let key = (guild_id, channel_id);
        let mut channels = self.lonely_voice_channels.write().await;

        if let Some(info) = channels.remove(&key) {
            let mut messages = self.sleep_check_messages.write().await;
            let to_remove: Vec<u64> = messages
                .iter()
                .filter(|(_, v)| channel_id == v.channel_id && v.member_id == info.member_id)
                .map(|(k, _)| *k)
                .collect();

            for msg_id in to_remove {
                messages.remove(&msg_id);
            }
            drop(messages);

            info!("Removed lonely state for channel {} ({}).", channel_id, guild_id);
        }
    }

    pub async fn check_lonely_channel(
        &self,
        guild_id: u64,
        channel_id: u64,
        member_id: u64,
        notification_channel_id: Option<u64>,
    ) {
        info!(
            "Starting lonely state check for channel {} ({}). Member: {}",
            channel_id, guild_id, member_id
        );
        let timeout_seconds = self._get_lonely_timeout_seconds(guild_id).await;
        debug!("Configured timeout: {} seconds", timeout_seconds);

        tokio::time::sleep(tokio::time::Duration::from_secs(timeout_seconds as u64)).await;

        let member = match self.http.get_member(GuildId::new(guild_id), UserId::new(member_id)).await {
            Ok(m) => m,
            Err(e) => {
                info!(
                    "Member {} is not in channel {}. Ending lonely state check. Error: {}",
                    member_id, channel_id, e
                );
                let key = (guild_id, channel_id);
                self.lonely_voice_channels.write().await.remove(&key);
                return;
            }
        };

        // メンバーがギルドに存在することを確認（voice_state は Member にないため、
        // チャンネル退出・移動ハンドラでの remove_lonely_channel 呼び出しで事前クリアを行う）

        info!(
            "Channel {} ({}) remains in a lonely state. Sending sleep check message.",
            channel_id, guild_id
        );

        if let Some(nc_id) = notification_channel_id {
            let notification_channel_id = ChannelId::new(nc_id);
            let channel_id_obj = ChannelId::new(channel_id);

            let embed = CreateEmbed::new()
                .title(constants::EMBED_TITLE_SLEEP_CHECK)
                .description(format!(
                    "{}さん、{} chで一人になってから時間が経ちました。\n寝落ちしていませんか？反応がない場合、自動でサーバーミュートします。\nミュートをキャンセルする場合は、 :white_check_mark: を押してください。",
                    member.user.id.mention(),
                    channel_id
                ))
                .colour(Colour::from(constants::EMBED_COLOR_WARNING));

            match channel_id_obj.send_message(&self.http, CreateMessage::new().embed(embed)).await {
                Ok(message) => {
                    let _ = self.http.create_reaction(notification_channel_id, message.id, &ReactionType::Unicode('✅'.to_string())).await;

                    info!(
                        "Sent sleep check message to channel {}. Message ID: {}",
                        nc_id, message.id
                    );

                    let message_id = message.id.get();

                    let reaction_wait = ReactionWaitInfo {
                        member_id,
                        channel_id,
                        notification_channel_id: nc_id,
                        guild_id,
                        message_id,
                    };
                    self.pending_reaction_waits.write().await.insert(message_id, reaction_wait);
                    self.sleep_check_messages.write().await.insert(message_id, SleepCheckMessageInfo {
                        member_id,
                        channel_id,
                        notification_channel_id: nc_id,
                    });

                    let scm = self.clone();
                    let nc = nc_id;
                    let gid = guild_id;
                    let cid = channel_id;
                    let mid = member_id;
                    let msg_id = message_id;
                    tokio::spawn(async move {
                        let wait_seconds = scm._get_reaction_wait_seconds(gid).await;
                        tokio::time::sleep(tokio::time::Duration::from_secs(wait_seconds as u64)).await;

                        let mut waits = scm.pending_reaction_waits.write().await;
                        let still_waiting = waits.remove(&msg_id).is_some();
                        drop(waits);

                        if still_waiting {
                            scm.handle_reaction_timeout(gid, cid, mid, nc, msg_id).await;
                        }
                    });
                }
                Err(e) => {
                    error!("Error sending sleep check message: {}", e);
                    let key = (guild_id, channel_id);
                    self.lonely_voice_channels.write().await.remove(&key);
                }
            }
        } else {
            warn!(
                "Notification channel not set for guild {}. Removing from lonely state management.",
                guild_id
            );
            let key = (guild_id, channel_id);
            self.lonely_voice_channels.write().await.remove(&key);
        }
    }

    async fn handle_reaction_timeout(
        &self,
        guild_id: u64,
        channel_id: u64,
        member_id: u64,
        notification_channel_id: u64,
        message_id: u64,
    ) {
        let member = match self.http.get_member(GuildId::new(guild_id), UserId::new(member_id)).await {
            Ok(m) => m,
            Err(e) => {
                warn!("Member {} not found in channel {}. Error: {}", member_id, channel_id, e);
                let key = (guild_id, channel_id);
                self.lonely_voice_channels.write().await.remove(&key);
                return;
            }
        };

        let edit_builder = EditMember::new().mute(true).deafen(true);
        match self
            .http
            .edit_member(GuildId::new(guild_id), UserId::new(member_id), &edit_builder, None)
            .await
        {
            Ok(_) => {
                info!("Muted member {} ({}).", member.user.id, member_id);
                // ミュート成功時のみカウントをインクリメント
                if let Err(e) = db::increment_mute_count(member_id as i64).await {
                    error!("Failed to increment mute count: {}", e);
                }
                let _ = self.lonely_voice_channels.write().await.remove(&(guild_id, channel_id));
                let _ = self.sleep_check_messages.write().await.remove(&message_id);
            }
            Err(e) => {
                error!("Failed to mute member {}: {}", member_id, e);
                // ミュート失敗時は寝落ち状態をクリアしてリターン（ミュートカウントは増やさない）
                let _ = self.lonely_voice_channels.write().await.remove(&(guild_id, channel_id));
                let _ = self.sleep_check_messages.write().await.remove(&message_id);
                return;
            }
        }

        let _ = self.lonely_voice_channels.write().await.remove(&(guild_id, channel_id));
        let _ = self.sleep_check_messages.write().await.remove(&message_id);

        let mute_channel_id = ChannelId::new(notification_channel_id);
        let mute_embed = CreateEmbed::new()
            .title(constants::EMBED_TITLE_SLEEP_CHECK)
            .description(format!(
                "{}さんからの反応がなかったため、サーバーミュートしました。\n再入室するとサーバーミュートが解除されます。",
                member.user.id.mention()
            ))
            .colour(Colour::from(constants::EMBED_COLOR_ERROR));
        let _ = mute_channel_id.send_message(&self.http, CreateMessage::new().embed(mute_embed)).await;
    }

    pub async fn handle_reaction_received(
        &self,
        guild_id: u64,
        channel_id: u64,
        member_id: u64,
        notification_channel_id: u64,
        message_id: u64,
    ) {
        let member = match self.http.get_member(GuildId::new(guild_id), UserId::new(member_id)).await {
            Ok(m) => m,
            Err(e) => {
                warn!("Member {} not found. Error: {}", member_id, e);
                return;
            }
        };

        let notification_channel = ChannelId::new(notification_channel_id);
        let cancel_embed = CreateEmbed::new()
            .title(constants::EMBED_TITLE_SLEEP_CHECK)
            .description(format!(
                "{}さんが反応しました。\nサーバーミュートをキャンセルしました。",
                member.user.id.mention()
            ))
            .colour(Colour::from(constants::EMBED_COLOR_SUCCESS));
        let _ = notification_channel.send_message(&self.http, CreateMessage::new().embed(cancel_embed)).await;

        let channel_id_obj = ChannelId::new(notification_channel_id);
        if let Ok(message) = channel_id_obj.message(&self.http, message_id).await {
            let _ = message.delete(&self.http).await;
        }

        let _ = self.lonely_voice_channels.write().await.remove(&(guild_id, channel_id));
        let _ = self.sleep_check_messages.write().await.remove(&message_id);
        let _ = self.pending_reaction_waits.write().await.remove(&message_id);

        let key = (guild_id, channel_id);
        let scm_read = self.lonely_voice_channels.read().await;
        let already_lonely = scm_read.contains_key(&key);
        drop(scm_read);
        let already_muted = self.bot_muted_members.read().await.contains(&member_id);
        drop(self.bot_muted_members.read().await);
        if !already_lonely && !already_muted {
            let nc_id = crate::config::get_notification_channel_id(guild_id);
            let scm = self.clone();
            let mid = member_id;
            let cid = channel_id;
            let gid = guild_id;
            tokio::spawn(async move {
                let nc = nc_id;
                scm.check_lonely_channel(gid, cid, mid, nc).await;
                scm.add_lonely_channel(gid, cid, mid).await;
            });
        }
    }

    async fn _get_lonely_timeout_seconds(&self, guild_id: u64) -> i64 {
        match db::get_guild_settings(guild_id).await {
            Ok(r) => {
                let minutes: i64 = r
                    .try_get::<i64, _>(constants::COLUMN_LONELY_TIMEOUT_MINUTES)
                    .unwrap_or(constants::DEFAULT_LONELY_TIMEOUT_MINUTES);
                minutes * constants::SECONDS_PER_MINUTE
            }
            Err(e) => {
                error!("Failed to get lonely timeout: {}", e);
                constants::DEFAULT_LONELY_TIMEOUT_MINUTES * constants::SECONDS_PER_MINUTE
            }
        }
    }

    async fn _get_reaction_wait_seconds(&self, guild_id: u64) -> i64 {
        match db::get_guild_settings(guild_id).await {
            Ok(r) => {
                let minutes: i64 = r
                    .try_get::<i64, _>(constants::COLUMN_REACTION_WAIT_MINUTES)
                    .unwrap_or(constants::DEFAULT_REACTION_WAIT_MINUTES);
                minutes * constants::SECONDS_PER_MINUTE
            }
            Err(e) => {
                error!("Failed to get reaction wait: {}", e);
                constants::DEFAULT_REACTION_WAIT_MINUTES * constants::SECONDS_PER_MINUTE
            }
        }
    }
}

// --- VoiceEvents (イベントハンドラ) ---

pub struct VoiceEvents {
    pub sleep_check_manager: Arc<RwLock<SleepCheckManager>>,
    pub voice_state_manager: Arc<RwLock<VoiceStateManager>>,
}

impl VoiceEvents {
    pub fn new(
        sleep_check_manager: SleepCheckManager,
        voice_state_manager: VoiceStateManager,
    ) -> Self {
        Self {
            sleep_check_manager: Arc::new(RwLock::new(sleep_check_manager)),
            voice_state_manager: Arc::new(RwLock::new(voice_state_manager)),
        }
    }

    /// 退出したメンバーに関連付けられた寝落ち確認タスクをキャンセルし、メッセージを削除する
    #[allow(dead_code)]
    async fn handle_leave_cleanup(
        scm: Arc<RwLock<SleepCheckManager>>,
        member_id: u64,
        _channel_id: u64,
        _guild_id: u64,
    ) {
        let scm_guard = scm.read().await;
        let messages_guard = scm_guard.sleep_check_messages.read().await;
        let message_ids_to_remove: Vec<u64> = messages_guard
            .iter()
            .filter(|(_, v)| v.member_id == member_id)
            .map(|(k, _)| *k)
            .collect();
        drop(messages_guard);
        drop(scm_guard);

        for message_id in message_ids_to_remove {
            let scm_guard = scm.read().await;
            let messages_guard = scm_guard.sleep_check_messages.read().await;
            let notification_channel_id = messages_guard
                .get(&message_id)
                .map(|v| v.notification_channel_id);
            let http = scm_guard.http.clone();
            drop(messages_guard);
            drop(scm_guard);

            if let Some(nc_id) = notification_channel_id {
                if let Err(e) = Self::delete_sleep_check_message(nc_id, message_id, &http).await {
                    error!("Failed to delete sleep check message {}: {}", message_id, e);
                }
            }

            let mut scm_write = scm.write().await;
            let messages_write = &mut scm_write.sleep_check_messages;
            let mut messages_guard = messages_write.write().await;
            messages_guard.remove(&message_id);
        }
    }

    async fn delete_sleep_check_message(
        notification_channel_id: u64,
        message_id: u64,
        http: &Arc<Http>,
    ) -> Result<(), serenity::Error> {
        let channel_id = ChannelId::new(notification_channel_id);
        let message = channel_id.message(http, message_id).await?;
        message.delete(http).await?;
        Ok(())
    }

    async fn handle_stats_monthly(
        &self,
        ctx: &Context,
        command: &serenity::all::CommandInteraction,
        month: &str,
    ) {
        let _guild_id = match command.guild_id {
            Some(id) => id.get(),
            None => return,
        };

        let _ = command.create_response(&ctx.http, CreateInteractionResponse::Defer(
            CreateInteractionResponseMessage::new().ephemeral(true)
        )).await;

        let use_month = if month.is_empty() {
            let now = chrono::Utc::now().with_timezone(&chrono_tz::Asia::Tokyo);
            now.format("%Y-%m").to_string()
        } else {
            month.to_string()
        };

        match db::get_monthly_voice_sessions(&use_month).await {
            Ok(sessions) => {
                if sessions.is_empty() {
                    let _ = command.edit_response(
                        &ctx.http,
                        EditInteractionResponse::new().content(format!("{}は通話記録がありませんでした", use_month))
                    ).await;
                    return;
                }
                let monthly_avg = sessions.iter().map(|s| s.duration).sum::<i64>() / sessions.len() as i64;
                let content = format!(
                    "{}の月間統計:
平均通話時間: {}
セッション数: {}",
                    use_month,
                    formatters::format_duration(monthly_avg),
                    sessions.len()
                );
                let _ = command.edit_response(
                    &ctx.http,
                    EditInteractionResponse::new().content(content)
                ).await;
            }
            Err(e) => {
                error!("Failed to get monthly sessions: {}", e);
                let _ = command.edit_response(
                    &ctx.http,
                    EditInteractionResponse::new().content("統計の取得に失敗しました。")
                ).await;
            }
        }
    }

    async fn handle_stats_total(
        &self,
        ctx: &Context,
        command: &serenity::all::CommandInteraction,
    ) {
        let _guild_id = match command.guild_id {
            Some(id) => id.get(),
            None => return,
        };

        let _ = command.create_response(&ctx.http, CreateInteractionResponse::Defer(
            CreateInteractionResponseMessage::new().ephemeral(true)
        )).await;

        let member_id = command.user.id.get() as i64;

        match db::get_total_call_time(member_id).await {
            Ok(total) => {
                let content = format!("総通話時間: {}", formatters::format_duration(total));
                let _ = command.edit_response(
                    &ctx.http,
                    EditInteractionResponse::new().content(content)
                ).await;
            }
            Err(e) => {
                error!("Failed to get total call time: {}", e);
                let _ = command.edit_response(
                    &ctx.http,
                    EditInteractionResponse::new().content("統計の取得に失敗しました。")
                ).await;
            }
        }
    }

    async fn handle_stats_ranking(
        &self,
        ctx: &Context,
        command: &serenity::all::CommandInteraction,
    ) {
        let _guild_id = match command.guild_id {
            Some(id) => id.get(),
            None => return,
        };

        let _ = command.create_response(&ctx.http, CreateInteractionResponse::Defer(
            CreateInteractionResponseMessage::new().ephemeral(true)
        )).await;

        match db::get_total_mute_counts().await {
            Ok(mute_counts) => {
                let content = if mute_counts.is_empty() {
                    "まだ寝落ちミュートされたデータがありません。".to_string()
                } else {
                    let mut sorted: Vec<(i64, i64)> = mute_counts;
                    sorted.sort_by(|a, b| b.1.cmp(&a.1));
                    let lines: Vec<String> = sorted.iter().take(10).enumerate().map(|(i, (id, count))| {
                        format!("{}. {} 回  <@{}>", i + 1, count, id)
                    }).collect();
                    format!("寝落ちミュートランキング:
{}", lines.join("\n"))
                };
                let _ = command.edit_response(
                    &ctx.http,
                    EditInteractionResponse::new().content(content)
                ).await;
            }
            Err(e) => {
                error!("Failed to get mute counts: {}", e);
                let _ = command.edit_response(
                    &ctx.http,
                    EditInteractionResponse::new().content("統計の取得に失敗しました。")
                ).await;
            }
        }
    }

    async fn handle_stats_current(
        &self,
        ctx: &Context,
        command: &serenity::all::CommandInteraction,
    ) {
        let guild_id = match command.guild_id {
            Some(id) => id.get(),
            None => return,
        };

        let _ = command.create_response(&ctx.http, CreateInteractionResponse::Defer(
            CreateInteractionResponseMessage::new().ephemeral(true)
        )).await;

        let active_calls = {
            let vsm = self.voice_state_manager.read().await;
            vsm.get_active_call_durations(guild_id).await
        };

        if active_calls.is_empty() {
            let _ = command.edit_response(
                &ctx.http,
                EditInteractionResponse::new().content("現在アクティブな通話はありません")
            ).await;
            return;
        }

        let content: String = active_calls.iter().map(|info| {
            format!("チャンネル {}: {}", info.channel_id, info.duration)
        }).collect::<Vec<_>>().join("\n");

        let _ = command.edit_response(
            &ctx.http,
            EditInteractionResponse::new().content(format!("現在の通話状況:
{}", content))
        ).await;
    }

    async fn handle_unmute(
        &self,
        ctx: &Context,
        command: &serenity::all::CommandInteraction,
    ) {
        let guild_id = match command.guild_id {
            Some(id) => id.get(),
            None => return,
        };

        let _ = command.create_response(&ctx.http, CreateInteractionResponse::Defer(
            CreateInteractionResponseMessage::new().ephemeral(true)
        )).await;

        let user_id = command.user.id.get();

        match ctx.http.edit_member(GuildId::new(guild_id), UserId::new(user_id), &serenity::all::EditMember::new().mute(false).deafen(false), None).await {
            Ok(_) => {
                let _ = self.sleep_check_manager.write().await.remove_bot_muted_member(user_id).await;
                let _ = command.edit_response(
                    &ctx.http,
                    EditInteractionResponse::new().content("ミュートを強制解除しました。")
                ).await;
            }
            Err(e) => {
                error!("Failed to unmute: {}", e);
                let _ = command.edit_response(
                    &ctx.http,
                    EditInteractionResponse::new().content("ミュート解除に失敗しました。ボットに権限があるか確認してください。")
                ).await;
            }
        }
    }
}

#[serenity::async_trait]
impl EventHandler for VoiceEvents {
    async fn ready(&self, ctx: Context, ready: Ready) {
        info!("Logged in as {}", ready.user.name);

        // スラッシュコマンドをグローバル登録
        let commands = vec![
            serenity::all::CreateCommand::new("stats")
                .description("通話統計に関するコマンド")
                .add_option(
                    CreateCommandOption::new(
                        CommandOptionType::SubCommandGroup,
                        "stats",
                        "通話統計に関するコマンド",
                    )
                    .add_sub_option(
                        CreateCommandOption::new(
                            CommandOptionType::SubCommand,
                            "monthly",
                            "指定した月の通話統計と寝落ちミュート回数ランキングを表示します。",
                        )
                        .add_sub_option(
                            CreateCommandOption::new(
                                CommandOptionType::String,
                                "month",
                                "表示したい月をYYYY-MM形式で入力してください (例: 2023-01)",
                            )
                        ),
                    )
                    .add_sub_option(
                        CreateCommandOption::new(
                            CommandOptionType::SubCommand,
                            "total",
                            "指定したメンバーの総通話時間と寝落ちミュート回数を表示します。",
                        )
                        .add_sub_option(
                            CreateCommandOption::new(
                                CommandOptionType::User,
                                "member",
                                "表示したいメンバーを選択してください",
                            )
                            .required(true),
                        ),
                    )
                    .add_sub_option(
                        CreateCommandOption::new(
                            CommandOptionType::SubCommand,
                            "ranking",
                            "総通話時間と寝落ちミュート回数のランキングを表示します。",
                        ),
                    )
                    .add_sub_option(
                        CreateCommandOption::new(
                            CommandOptionType::SubCommand,
                            "current",
                            "現在の通話状況を表示します。",
                        ),
                    ),
                ),
            serenity::all::CreateCommand::new("help").description("コマンド一覧を表示します"),
            serenity::all::CreateCommand::new("changesendchannel")
                .description("通知を送信するチャンネルを設定します（管理者用）")
                .add_option(
                    CreateCommandOption::new(
                        CommandOptionType::Channel,
                        "channel",
                        "通知を送信するチャンネル",
                    )
                    .channel_types(vec![ChannelType::Text])
                    .required(true),
                ),
            serenity::all::CreateCommand::new("debug_annual_stats")
                .description("指定した年度の年間通話統計情報を表示します（管理者用）")
                .add_option(
                    CreateCommandOption::new(
                        CommandOptionType::String,
                        "year",
                        "表示する年度（形式: YYYY）。省略時は今年",
                    )
                )
                .add_option(
                    CreateCommandOption::new(
                        CommandOptionType::Boolean,
                        "public",
                        "結果をチャンネルに公開して送信するかどうか（Trueで公開）",
                    )
                ),
            serenity::all::CreateCommand::new("set_sleep_check")
                .description("寝落ち確認の設定を変更します（管理者用）")
                .add_option(
                    CreateCommandOption::new(
                        CommandOptionType::Integer,
                        "lonely_timeout_minutes",
                        "一人以下の状態が続く時間（分単位）",
                    )
                )
                .add_option(
                    CreateCommandOption::new(
                        CommandOptionType::Integer,
                        "reaction_wait_minutes",
                        "反応を待つ時間（分単位）",
                    )
                ),
            serenity::all::CreateCommand::new("unmute")
                .description("寝落ちミュートを強制的に解除します"),
        ];
        if let Err(e) = ctx.http.create_global_commands(&commands).await {
            error!("Failed to register global commands: {}", e);
        } else {
            info!("Global commands registered.");
        }

        // 各ギルドにコマンドを同期（即座に反映させるため）
        for guild in ready.guilds.iter() {
            if let Err(e) = ctx.http.create_guild_commands(guild.id, &commands).await {
                error!("Failed to register guild commands for {}: {}", guild.id, e);
            }
        }
        info!("Command synchronization completed for {} guilds.", ready.guilds.len());

        // ステータス更新ループを開始
        let vsm_guard = self.voice_state_manager.read().await;
        let vsm_clone = vsm_guard.clone();
        drop(vsm_guard);
        let ctx_clone = ctx.clone();
        tokio::spawn(async move {
            VoiceStateManager::run_status_update_loop(vsm_clone, ctx_clone).await;
        });
    }

    async fn voice_state_update(&self, ctx: Context, before: Option<VoiceState>, after: VoiceState) {
        let guild_id = after.guild_id.or_else(|| before.as_ref().and_then(|v| v.guild_id));
        let Some(guild_id) = guild_id else { return };
        let Some(member) = ctx.cache.guild(guild_id).and_then(|g| g.members.get(&after.user_id).cloned()) else { return };

        let channel_before = before.as_ref().and_then(|v| v.channel_id);
        let channel_after = after.channel_id;

        let (channel_after_obj, channel_before_obj) = {
            let guild_arc = ctx.cache.guild(guild_id);
            (
                channel_after.and_then(|c| guild_arc.as_ref().and_then(|g| g.channels.get(&c).cloned())),
                channel_before.and_then(|c| guild_arc.as_ref().and_then(|g| g.channels.get(&c).cloned())),
            )
        };

        match (channel_before, channel_after) {
            (None, Some(_channel_after)) => {
                if let Some(ch) = channel_after_obj {
                    let channel_id_u64 = ch.id.get();
                    let member_id_u64 = member.user.id.get();
                    let vsm = self.voice_state_manager.write().await;
                    let _ended = vsm.notify_member_joined(&ctx, guild_id.get(), channel_id_u64, member_id_u64).await;
                    drop(vsm);

                    let scm = self.sleep_check_manager.write().await;
                    let members: Vec<Member> = ctx.cache.guild(guild_id)
                        .map(|g| g.members.values().cloned().collect())
                        .unwrap_or_default();
                    if members.len() == 1 {
                        let lonely_member = members.into_iter().next().unwrap();
                        let key = (guild_id.get(), ch.id.get());
                        let already_lonely = scm.lonely_voice_channels.read().await.contains_key(&key);
                        let already_muted = scm.bot_muted_members.read().await.contains(&lonely_member.user.id.get());
                        if !already_lonely && !already_muted {
                            let nc_id = config::get_notification_channel_id(guild_id.get());
                            scm.add_lonely_channel(guild_id.get(), ch.id.get(), lonely_member.user.id.get()).await;
                            let scm_clone_inner = self.sleep_check_manager.read().await.clone();
                            let scm_clone = Arc::new(tokio::sync::Mutex::new(scm_clone_inner));
                            drop(scm);
                            let nc = nc_id;
                            let _http = self.sleep_check_manager.read().await.http.clone();
                            let guild_id_u64 = guild_id.get();
                            let nc_u64 = nc;
                            tokio::spawn(async move {
                                scm_clone.lock().await.check_lonely_channel(guild_id_u64, channel_id_u64, member_id_u64, nc_u64).await;
                            });
                            let scm2 = self.sleep_check_manager.write().await;
                            scm2.add_lonely_channel(guild_id.get(), ch.id.get(), lonely_member.user.id.get()).await;
                        }
                    }
                }
            }
            (Some(_before_channel_id), None) => {
                if let Some(ch_before) = channel_before_obj {
                    let channel_id_u64 = ch_before.id.get();
                    let member_id_u64 = member.user.id.get();
                    let guild_id_u64 = guild_id.get();

                    let vsm = self.voice_state_manager.write().await;
                    let _ended = vsm.notify_member_left(&ctx, &member, &ch_before).await;
                    drop(vsm);

                    // Remove sleep check messages for this member inline
                    {
                        let scm = self.sleep_check_manager.clone();
                        let _http = scm.read().await.http.clone();
                        let scm_read = scm.read().await;
                        let messages_guard = scm_read.sleep_check_messages.read().await;
                        let message_ids: Vec<u64> = messages_guard
                            .iter()
                            .filter(|(_, v)| v.member_id == member_id_u64)
                            .map(|(k, _)| *k)
                            .collect();
                        drop(messages_guard);
                        drop(scm_read);

                        for message_id in message_ids {
                            let scm_read = scm.read().await;
                            let messages_guard = scm_read.sleep_check_messages.read().await;
                            let nc_id = messages_guard.get(&message_id).map(|v| v.notification_channel_id);
                            let http_clone = scm_read.http.clone();
                            drop(messages_guard);
                            drop(scm_read);

                            if let Some(nc_id) = nc_id {
                                if let Err(e) = Self::delete_sleep_check_message(nc_id, message_id, &http_clone).await {
                                    error!("Failed to delete sleep check message {}: {}", message_id, e);
                                }
                            }

                            let scm_write = self.sleep_check_manager.write().await;
                            scm_write.sleep_check_messages.write().await.remove(&message_id);
                        }
                    }

                    // チャンネル内の残りメンバーを収集（キャッシュガードを早期に解放するため）
                    let remaining_member_ids: Vec<u64> = match ctx.cache.guild(guild_id) {
                        Some(guild) => {
                            let voice_states = &guild.voice_states;
                            let members = &guild.members;
                            voice_states
                                .values()
                                .filter(|vs| vs.channel_id == Some(ChannelId::new(channel_id_u64)))
                                .filter_map(|vs| members.get(&vs.user_id).map(|m| m.user.id.get()))
                                .collect()
                        }
                        None => {
                            let scm = self.sleep_check_manager.clone();
                            let gid = guild_id_u64;
                            let cid = channel_id_u64;
                            tokio::spawn(async move {
                                scm.read().await.remove_lonely_channel(gid, cid).await;
                            });
                            Vec::new()
                        }
                    };

                    let key = (guild_id_u64, channel_id_u64);

                    match remaining_member_ids.len() {
                        0 => {
                            // チャンネルが空になった → 寝落ち状態をクリア
                            let scm = self.sleep_check_manager.clone();
                            let gid = guild_id_u64;
                            let cid = channel_id_u64;
                            tokio::spawn(async move {
                                scm.read().await.remove_lonely_channel(gid, cid).await;
                            });
                        }
                        1 => {
                            // 1人残った → そのメンバーに対して寝落ちチェックを開始
                            let lonely_member_id = remaining_member_ids[0];
                            let already_lonely = {
                                let scm_read = self.sleep_check_manager.read().await;
                                scm_read.lonely_voice_channels.read().await.contains_key(&key)
                            };
                            let already_muted = {
                                let scm_read = self.sleep_check_manager.read().await;
                                scm_read.bot_muted_members.read().await.contains(&lonely_member_id)
                            };
                            if !already_lonely && !already_muted {
                                let nc_id = config::get_notification_channel_id(guild_id_u64);
                                let scm = self.sleep_check_manager.clone();
                                let mid = lonely_member_id;
                                let cid = channel_id_u64;
                                let gid = guild_id_u64;
                                let nc = nc_id;
                                tokio::spawn(async move {
                                    scm.read().await.check_lonely_channel(gid, cid, mid, nc).await;
                                    scm.write().await.add_lonely_channel(gid, cid, mid).await;
                                });
                            }
                        }
                        _ => {
                            // 2人以上 → 寝落ち状態をクリア
                            let scm = self.sleep_check_manager.clone();
                            let gid = guild_id_u64;
                            let cid = channel_id_u64;
                            tokio::spawn(async move {
                                scm.read().await.remove_lonely_channel(gid, cid).await;
                            });
                        }
                    }
                }
            }
            (Some(before_channel_id), Some(channel_after)) => {
                if channel_after != before_channel_id
                    && let Some(ch_before) = channel_before_obj
                    && let Some(ch_after) = channel_after_obj
                {
                    let guild_id_u64 = guild_id.get();
                    let before_channel_id_u64 = before_channel_id.get();
                    let after_channel_id_u64 = channel_after.get();

                    // 移動元チャンネルの寝落ち状態を解除
                    {
                        let scm = self.sleep_check_manager.clone();
                        let gid = guild_id_u64;
                        let cid = before_channel_id_u64;
                        tokio::spawn(async move {
                            scm.read().await.remove_lonely_channel(gid, cid).await;
                        });
                    }

                    // 移動先チャンネルの状態に応じた処理
                    let remaining_members_after: Vec<u64> = match ctx.cache.guild(guild_id) {
                        Some(guild) => {
                            let voice_states = &guild.voice_states;
                            let members = &guild.members;
                            voice_states
                                .values()
                                .filter(|vs| vs.channel_id == Some(ChannelId::new(after_channel_id_u64)))
                                .filter_map(|vs| members.get(&vs.user_id).map(|m| m.user.id.get()))
                                .collect()
                        }
                        None => Vec::new(),
                    };

                    let key_after = (guild_id_u64, after_channel_id_u64);

                    match remaining_members_after.len() {
                        1 => {
                            // 移動先に1人だけ → そのメンバーに寝落ちチェックを開始
                            let lonely_member_id = remaining_members_after[0];
                            let already_lonely = {
                                let scm_read = self.sleep_check_manager.read().await;
                                scm_read.lonely_voice_channels.read().await.contains_key(&key_after)
                            };
                            let already_muted = {
                                let scm_read = self.sleep_check_manager.read().await;
                                scm_read.bot_muted_members.read().await.contains(&lonely_member_id)
                            };
                            if !already_lonely && !already_muted {
                                let nc_id = config::get_notification_channel_id(guild_id_u64);
                                let scm = self.sleep_check_manager.clone();
                                let mid = lonely_member_id;
                                let cid = after_channel_id_u64;
                                let gid = guild_id_u64;
                                let nc = nc_id;
                                tokio::spawn(async move {
                                    scm.read().await.check_lonely_channel(gid, cid, mid, nc).await;
                                    scm.write().await.add_lonely_channel(gid, cid, mid).await;
                                });
                            }
                        }
                        _ => {
                            // 2人以上または0人 → 寝落ち状態をクリア
                            let scm = self.sleep_check_manager.clone();
                            let gid = guild_id_u64;
                            let cid = after_channel_id_u64;
                            tokio::spawn(async move {
                                scm.read().await.remove_lonely_channel(gid, cid).await;
                            });
                        }
                    }

                    let vsm = self.voice_state_manager.write().await;
                    let (_ended_before, _joined) = vsm.notify_member_moved(&ctx, &member, &ch_before, &ch_after).await;
                    drop(vsm);
                }
            }
            _ => {}
        }
    }

    async fn interaction_create(&self, ctx: Context, interaction: Interaction) {
        if let Interaction::Command(command) = interaction {
            let command_name = command.data.name.as_str();

            match command_name {
                "stats" => {
                    // サブコマンドグループとして登録されているため、options[0] が stats グループ
                    let stats_group = command.data.options.iter().find(|o| o.name == "stats");
                    if let Some(group) = stats_group {
                        if let serenity::model::application::CommandDataOptionValue::SubCommandGroup(sub_opts) = &group.value {
                            if let Some(subcommand) = sub_opts.first() {
                                match subcommand.name.as_str() {
                                    "monthly" => {
                                        if let serenity::model::application::CommandDataOptionValue::SubCommand(monthly_opts) = &subcommand.value {
                                            let month = monthly_opts.iter()
                                                .find(|o| o.name == "month")
                                                .and_then(|o| o.value.as_str())
                                                .unwrap_or("");
                                            self.handle_stats_monthly(&ctx, &command, month).await;
                                        }
                                    }
                                    "total" => {
                                        self.handle_stats_total(&ctx, &command).await;
                                    }
                                    "ranking" => {
                                        self.handle_stats_ranking(&ctx, &command).await;
                                    }
                                    "current" => {
                                        self.handle_stats_current(&ctx, &command).await;
                                    }
                                    _ => {
                                        let _ = command.create_response(&ctx.http, CreateInteractionResponse::Message(
                                            CreateInteractionResponseMessage::new().ephemeral(true).content("不明なサブコマンドです。")
                                        )).await;
                                    }
                                }
                            } else {
                                let _ = command.create_response(&ctx.http, CreateInteractionResponse::Message(
                                    CreateInteractionResponseMessage::new().ephemeral(true).content("サブコマンドを指定してください。")
                                )).await;
                            }
                        } else {
                            let _ = command.create_response(&ctx.http, CreateInteractionResponse::Message(
                                CreateInteractionResponseMessage::new().ephemeral(true).content("サブコマンドを指定してください。")
                            )).await;
                        }
                    } else {
                        let _ = command.create_response(&ctx.http, CreateInteractionResponse::Message(
                            CreateInteractionResponseMessage::new().ephemeral(true).content("サブコマンドを指定してください。")
                        )).await;
                    }
                }
                "help" => {
                    let help_commands = vec![
                        ("stats monthly", "指定した月の通話統計と寝落ちミュート回数ランキングを表示します。"),
                        ("stats total", "指定したメンバーの総通話時間と寝落ちミュート回数を表示します。"),
                        ("stats ranking", "総通話時間と寝落ちミュート回数のランキングを表示します。"),
                        ("stats current", "現在の通話状況を表示します。"),
                        ("help", "コマンド一覧を表示します"),
                        ("changesendchannel", "通知を送信するチャンネルを設定します（管理者用）"),
                        ("debug_annual_stats", "指定した年度の年間通話統計情報を表示します（管理者用）"),
                        ("set_sleep_check", "寝落ち確認の設定を変更します（管理者用）"),
                        ("unmute", "寝落ちミュートを強制的に解除します"),
                    ];
                    let mut embed = CreateEmbed::new()
                        .title(constants::EMBED_TITLE_COMMAND_LIST)
                        .colour(Colour::from(constants::EMBED_COLOR_SUCCESS));
                    for (name, desc) in help_commands {
                        embed = embed.field(name, desc, false);
                    }
                    let _ = command.create_response(&ctx.http, CreateInteractionResponse::Message(
                        CreateInteractionResponseMessage::new().ephemeral(true).embed(embed)
                    )).await;
                },
                "changesendchannel" => {
                    self.handle_change_send_channel(&ctx, &command).await;
                }
                "debug_annual_stats" => {
                    self.handle_debug_annual_stats(&ctx, &command).await;
                }
                "set_sleep_check" => {
                    self.handle_set_sleep_check(&ctx, &command).await;
                }
                "unmute" => {
                    self.handle_unmute(&ctx, &command).await;
                }
                _ => {
                    let _ = command.create_response(&ctx.http, CreateInteractionResponse::Message(
                        CreateInteractionResponseMessage::new().ephemeral(true).content("不明なコマンドです。")
                    )).await;
                }
            }
        }
    }

}
impl VoiceEvents {
    async fn handle_change_send_channel(
        &self,
        ctx: &Context,
        command: &serenity::all::CommandInteraction,
    ) {
        let guild_id = match command.guild_id {
            Some(id) => id.get(),
            None => return,
        };

        let _ = command.create_response(&ctx.http, CreateInteractionResponse::Defer(
            CreateInteractionResponseMessage::new().ephemeral(true)
        )).await;

        let channel_id = command.data.options.iter()
            .find(|o| o.name == "channel")
            .and_then(|o| o.value.as_channel_id())
            .map(|c| c.get());

        let Some(channel_id) = channel_id else {
            let _ = command.edit_response(
                &ctx.http,
                EditInteractionResponse::new().content("チャンネルが指定されていません。")
            ).await;
            return;
        };

        crate::config::set_notification_channel_id(guild_id, channel_id);

        let channel_mention = serenity::all::ChannelId::new(channel_id).mention();
        let content = format!("通知チャンネルを {} に設定しました", channel_mention);
        let _ = command.edit_response(
            &ctx.http,
            EditInteractionResponse::new().content(content)
        ).await;
    }

    async fn handle_debug_annual_stats(
        &self,
        ctx: &Context,
        command: &serenity::all::CommandInteraction,
    ) {
        let _guild_id = match command.guild_id {
            Some(id) => id.get(),
            None => return,
        };

        let _ = command.create_response(&ctx.http, CreateInteractionResponse::Defer(
            CreateInteractionResponseMessage::new().ephemeral(true)
        )).await;

        let year = command.data.options.iter()
            .find(|o| o.name == "year")
            .and_then(|o| o.value.as_str())
            .unwrap_or("")
            .to_string();

        let year_str = if year.is_empty() {
            let now = chrono::Utc::now().with_timezone(&chrono_tz::Asia::Tokyo);
            now.year().to_string()
        } else {
            year
        };

        match db::get_annual_voice_sessions(&year_str).await {
            Ok(sessions) => {
                if sessions.is_empty() {
                    let _ = command.edit_response(
                        &ctx.http,
                        EditInteractionResponse::new().content(format!("{}年には通話記録がありませんでした", year_str))
                    ).await;
                    return;
                }

                let avg_duration = sessions.iter().map(|s| s.duration).sum::<i64>() / sessions.len() as i64;
                let longest = sessions.iter().max_by_key(|s| s.duration).unwrap();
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
                        match ctx.http.get_user(serenity::all::UserId::new(pid as u64)).await {
                            Ok(user) => names.push(user.name),
                            Err(_) => names.push(pid.to_string()),
                        }
                    }
                    names
                };

                let content = format!(
                    "【{}年】年間通話統計情報
年間: 平均通話時間: {}
年間: 最長通話: {}（{}）
参加: {}",
                    year_str,
                    formatters::format_duration(avg_duration),
                    formatters::format_duration(longest_duration),
                    longest_date,
                    participant_names.join(", ")
                );
                let _ = command.edit_response(
                    &ctx.http,
                    EditInteractionResponse::new().content(content)
                ).await;
            }
            Err(e) => {
                error!("Failed to get annual sessions: {}", e);
                let _ = command.edit_response(
                    &ctx.http,
                    EditInteractionResponse::new().content("統計の取得に失敗しました。")
                ).await;
            }
        }
    }

    async fn handle_set_sleep_check(
        &self,
        ctx: &Context,
        command: &serenity::all::CommandInteraction,
    ) {
        let guild_id = match command.guild_id {
            Some(id) => id.get(),
            None => return,
        };

        let _ = command.create_response(&ctx.http, CreateInteractionResponse::Defer(
            CreateInteractionResponseMessage::new().ephemeral(true)
        )).await;

        let lonely_timeout_minutes = command.data.options.iter()
            .find(|o| o.name == "lonely_timeout_minutes")
            .and_then(|o| o.value.as_i64());

        let reaction_wait_minutes = command.data.options.iter()
            .find(|o| o.name == "reaction_wait_minutes")
            .and_then(|o| o.value.as_i64());

        if lonely_timeout_minutes.is_none() && reaction_wait_minutes.is_none() {
            match db::get_guild_settings(guild_id).await {
                Ok(settings) => {
                    let lonely: i64 = settings
                        .try_get::<i64, _>(crate::constants::COLUMN_LONELY_TIMEOUT_MINUTES)
                        .unwrap_or(crate::constants::DEFAULT_LONELY_TIMEOUT_MINUTES);
                    let reaction: i64 = settings
                        .try_get::<i64, _>(crate::constants::COLUMN_REACTION_WAIT_MINUTES)
                        .unwrap_or(crate::constants::DEFAULT_REACTION_WAIT_MINUTES);
                    let content = format!(
                        "現在の寝落ち確認設定:
一人以下の状態が続く時間: {} 分
反応を待つ時間: {} 分",
                        lonely, reaction
                    );
                    let _ = command.edit_response(
                        &ctx.http,
                        EditInteractionResponse::new().content(content)
                    ).await;
                }
                Err(e) => {
                    error!("Failed to get guild settings: {}", e);
                    let _ = command.edit_response(
                        &ctx.http,
                        EditInteractionResponse::new().content("設定の取得に失敗しました。")
                    ).await;
                }
            }
            return;
        }

        if let Some(lt) = lonely_timeout_minutes {
            if lt <= 0 {
                let _ = command.edit_response(
                    &ctx.http,
                    EditInteractionResponse::new().content(crate::constants::MESSAGE_LONELY_TIMEOUT_MIN_ERROR)
                ).await;
                return;
            }
        }
        if let Some(rw) = reaction_wait_minutes {
            if rw <= 0 {
                let _ = command.edit_response(
                    &ctx.http,
                    EditInteractionResponse::new().content(crate::constants::MESSAGE_REACTION_WAIT_MIN_ERROR)
                ).await;
                return;
            }
        }

        if let Err(e) = db::update_guild_settings(guild_id, lonely_timeout_minutes, reaction_wait_minutes).await {
            error!("Failed to update guild settings: {}", e);
            let _ = command.edit_response(
                &ctx.http,
                EditInteractionResponse::new().content("設定の更新に失敗しました。")
            ).await;
            return;
        }

        match db::get_guild_settings(guild_id).await {
            Ok(settings) => {
                let lonely: i64 = settings
                    .try_get::<i64, _>(crate::constants::COLUMN_LONELY_TIMEOUT_MINUTES)
                        .unwrap_or(crate::constants::DEFAULT_LONELY_TIMEOUT_MINUTES);
                let reaction: i64 = settings
                    .try_get::<i64, _>(crate::constants::COLUMN_REACTION_WAIT_MINUTES)
                        .unwrap_or(crate::constants::DEFAULT_REACTION_WAIT_MINUTES);
                let content = format!(
                    "寝落ち確認設定を更新しました:
一人以下の状態が続く時間: {} 分
反応を待つ時間: {} 分",
                    lonely, reaction
                );
                let _ = command.edit_response(
                    &ctx.http,
                    EditInteractionResponse::new().content(content)
                ).await;
            }
            Err(e) => {
                error!("Failed to get guild settings after update: {}", e);
                let _ = command.edit_response(
                    &ctx.http,
                    EditInteractionResponse::new().content("設定は更新されましたが、取得に失敗しました。")
                ).await;
            }
        }
    }
}
