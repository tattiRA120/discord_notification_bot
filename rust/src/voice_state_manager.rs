use crate::config;
use crate::constants;
use crate::db;
use crate::formatters;
use serenity::all::{ActivityType, Colour, CreateEmbed, OnlineStatus};
use serenity::builder::CreateMessage;
use serenity::client::Context;
use serenity::gateway::ActivityData;
use serenity::model::prelude::*;
use serenity::prelude::*;
use std::collections::{HashMap, HashSet};
use std::sync::Arc;
use tokio::sync::RwLock;
use tokio::time::{interval, Duration};
use tracing::{debug, error, info, warn};

// --- CallNotificationManager ---

#[derive(Clone, Debug)]
pub struct CallSessionInfo {
    pub start_time: chrono::DateTime<chrono::Utc>,
    pub first_member: u64,
}

#[derive(Clone)]
pub struct CallNotificationManager {
    pub call_sessions: Arc<RwLock<HashMap<(u64, u64), CallSessionInfo>>>,
}

impl Default for CallNotificationManager {
    fn default() -> Self {
        Self::new()
    }
}

impl CallNotificationManager {
    pub fn new() -> Self {
        info!("CallNotificationManager initialized.");
        Self {
            call_sessions: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub async fn send_notification_embed(
        ctx: &Context,
        guild_id: u64,
        embed: CreateEmbed,
        content: Option<&str>,
        _allowed_mentions: Option<serenity::builder::CreateAllowedMentions>,
    ) {
        let notification_channel_id = match config::get_notification_channel_id(guild_id) {
            Some(id) => id,
            None => {
                info!(
                    "Notification channel not set for guild {}. Notification will not be sent.",
                    guild_id
                );
                return;
            }
        };

        let channel_id = serenity::model::id::ChannelId::new(notification_channel_id);
        if let Err(e) = channel_id.send_message(ctx.http(), CreateMessage::new()
            .content(content.unwrap_or(""))
            .embed(embed)
        ).await {
            error!("An error occurred while sending notification: {}", e);
        } else {
            info!(
                "Sent notification to channel {} in guild {}",
                notification_channel_id, guild_id
            );
        }
    }

    pub async fn notify_call_start(
        ctx: &Context,
        member: &Member,
        channel: &GuildChannel,
        call_sessions: &Arc<RwLock<HashMap<(u64, u64), CallSessionInfo>>>,
    ) {
        info!(
            "notify_call_start: Member {} joined channel {} ({}).",
            member.user.id, channel.id, channel.name
        );
        let guild_id = member.guild_id.get();

        let mut sessions = call_sessions.write().await;

        if let std::collections::hash_map::Entry::Vacant(e) =
            sessions.entry((guild_id, channel.id.get()))
        {
            e.insert(CallSessionInfo {
                start_time: chrono::Utc::now(),
                first_member: member.user.id.get(),
            });
            info!("Starting new call session in channel {} ({}).", channel.id, guild_id);

            let jst_time = formatters::convert_utc_to_jst(chrono::Utc::now());
            let embed = CreateEmbed::new()
                .title(constants::EMBED_TITLE_CALL_START)
                .colour(Colour::from(constants::EMBED_COLOR_CALL_START))
                .thumbnail(format!(
                    "{}?size=128",
                    member.user.avatar_url().unwrap_or_default()
                ))
                .field(constants::EMBED_FIELD_CHANNEL, &channel.name, true)
                .field(constants::EMBED_FIELD_STARTED_BY, member.display_name(), true)
                .field(
                    constants::EMBED_FIELD_START_TIME,
                    jst_time.format("%Y/%m/%d %H:%M:%S").to_string(),
                    true,
                );

            Self::send_notification_embed(
                ctx,
                guild_id,
                embed,
                Some(constants::MENTION_EVERYONE),
                Some(constants::allowed_mentions_everyone()),
            )
            .await;
        } else {
            debug!(
                "Channel {} ({}) has an existing call session. Skipping call start notification.",
                channel.id, guild_id
            );
        }
    }

    pub async fn notify_call_end(
        ctx: &Context,
        guild_id: u64,
        channel: &GuildChannel,
        call_sessions: &Arc<RwLock<HashMap<(u64, u64), CallSessionInfo>>>,
    ) {
        info!(
            "notify_call_end: Channel {} ({}) is now empty. Considering call ended.",
            channel.id, guild_id
        );
        let now = chrono::Utc::now();

        let mut sessions = call_sessions.write().await;
        if let Some(session) = sessions.remove(&(guild_id, channel.id.get())) {
            let start_time = session.start_time;
            let call_duration = (now - start_time).num_seconds();
            let duration_str = formatters::format_duration(call_duration);
            debug!("Call duration: {}", duration_str);

            let embed = CreateEmbed::new()
                .title(constants::EMBED_TITLE_CALL_END)
                .colour(Colour::from(constants::EMBED_COLOR_CALL_END))
                .field("チャンネル", &channel.name, true)
                .field("通話時間", &duration_str, true);

            Self::send_notification_embed(ctx, guild_id, embed, None, None).await;
        } else {
            debug!(
                "No active call session in channel {} ({}).",
                channel.id, guild_id
            );
        }
    }
}

// --- StatisticalSessionManager ---

#[derive(Clone)]
pub struct SessionData {
    pub session_start: chrono::DateTime<chrono::Utc>,
    pub current_members: HashMap<u64, chrono::DateTime<chrono::Utc>>,
    pub all_participants: HashMap<u64, ()>,
}

#[derive(Clone)]
pub struct StatisticalSessionManager {
    pub active_voice_sessions: Arc<RwLock<HashMap<(u64, u64), SessionData>>>,
}

impl Default for StatisticalSessionManager {
    fn default() -> Self {
        Self::new()
    }
}

impl StatisticalSessionManager {
    pub fn new() -> Self {
        info!("StatisticalSessionManager initialized.");
        Self {
            active_voice_sessions: Arc::new(RwLock::new(HashMap::new())),
        }
    }

    pub async fn start_session(
        &self,
        ctx: &Context,
        guild_id: u64,
        channel_id: u64,
    ) {
        info!(
            "Starting new two-or-more-member call session in channel {} ({}).",
            channel_id, guild_id
        );
        let now = chrono::Utc::now();
        let key = (guild_id, channel_id);

        let mut current_members = HashMap::new();
        let mut all_participants = HashMap::new();
        if let Some(guild) = ctx.cache.guild(GuildId::new(guild_id)) {
            for m in guild.members.values() {
                current_members.insert(m.user.id.get(), now);
                all_participants.insert(m.user.id.get(), ());
            }
        }

        let mut sessions = self.active_voice_sessions.write().await;
        sessions.insert(
            key,
            SessionData {
                session_start: now,
                current_members,
                all_participants,
            },
        );
        debug!("Created new active_voice_sessions entry: {:?}", key);
    }

    pub async fn update_session_members(
        &self,
        ctx: &Context,
        guild_id: u64,
        channel_id: u64,
    ) -> Vec<(u64, i64, chrono::DateTime<chrono::Utc>)> {
        debug!(
            "Updating two-or-more-member call session members in channel {} ({}).",
            channel_id, guild_id
        );
        let now = chrono::Utc::now();
        let key = (guild_id, channel_id);

        let mut sessions = self.active_voice_sessions.write().await;
        let mut ended_sessions_data = Vec::new();

        if let Some(session_data) = sessions.get_mut(&key) {
            let current_member_ids: HashSet<u64> = if let Some(guild) = ctx.cache.guild(GuildId::new(guild_id)) {
                guild.members.keys().map(|uid| uid.get()).collect()
            } else {
                HashSet::new()
            };
            let previous_member_ids: HashSet<u64> =
                session_data.current_members.keys().copied().collect();

            for member_id in &current_member_ids - &previous_member_ids {
                session_data.current_members.insert(member_id, now);
                session_data.all_participants.insert(member_id, ());
                debug!("Added member {} to active_voice_sessions[{:?}].", member_id, key);
            }

            for member_id in &previous_member_ids - &current_member_ids {
                if let Some(join_time) = session_data.current_members.remove(&member_id) {
                    let duration = (now - join_time).num_seconds();
                    ended_sessions_data.push((member_id, duration, join_time));
                    debug!(
                        "Individual session end data for member {}: Duration {}, Join time {}",
                        member_id, duration, join_time
                    );
                }
            }

            debug!(
                "Updated active_voice_sessions[{:?}]. Current members: {:?}, All participants count: {}",
                key,
                session_data.current_members.keys().map(|&k| k as i64).collect::<Vec<i64>>().as_slice(),
                session_data.all_participants.len()
            );
        } else {
            warn!(
                "Attempted to update session members for non-existent active session in channel {} ({}).",
                channel_id, guild_id
            );
        }

        ended_sessions_data
    }

    pub async fn end_session(
        &self,
        ctx: &Context,
        guild_id: u64,
        channel_id: u64,
    ) -> Vec<(u64, i64, chrono::DateTime<chrono::Utc>)> {
        info!(
            "Ending two-or-more-member call session for channel {} ({}).",
            channel_id, guild_id
        );
        let key = (guild_id, channel_id);
        let mut ended_sessions_data = Vec::new();

        let mut sessions = self.active_voice_sessions.write().await;

        if let Some(session_data) = sessions.remove(&key) {
            let now = chrono::Utc::now();
            debug!("Active session found for channel {:?}.", key);

            let remaining_members_data: Vec<(u64, chrono::DateTime<chrono::Utc>)> =
                session_data.current_members.into_iter().collect();

            for (m_id, join_time) in remaining_members_data {
                let d = (now - join_time).num_seconds();
                ended_sessions_data.push((m_id, d, join_time));
                debug!(
                    "Data for member {} remaining in ended session: Duration {}, Join time {}",
                    m_id, d, join_time
                );
            }

            let overall_duration = (now - session_data.session_start).num_seconds();
            info!(
                "Recording overall two-or-more-member call session for channel {} ({}). Start time: {}, Duration: {}, All participants: {:?}",
                channel_id, guild_id, session_data.session_start, overall_duration,
                session_data.all_participants.keys().map(|&k| k.to_string()).collect::<Vec<_>>()
            );

            if let Err(e) = db::record_voice_session_to_db(
                &session_data.session_start.to_rfc3339(),
                overall_duration,
                &session_data.all_participants.keys().map(|&k| k as i64).collect::<Vec<i64>>(),
            )
            .await
            {
                error!(
                    "An error occurred while recording voice session to DB for channel {} ({}): {}",
                    channel_id, guild_id, e
                );

                let notification_channel_id = config::get_notification_channel_id(guild_id);
                if let Some(nc_id) = notification_channel_id {
                    let channel_id = serenity::model::id::ChannelId::new(nc_id);
                    let error_embed = CreateEmbed::new()
                        .title("データベースエラー発生")
                        .description(format!(
                            "チャンネル {} のセッション記録中にエラーが発生しました。\nエラー: `{}`",
                            nc_id, e
                        ))
                        .colour(Colour::from(constants::EMBED_COLOR_ERROR));
                    let _ = channel_id.send_message(ctx.http(), CreateMessage::new().embed(error_embed)).await;
                }
            }
        } else {
            warn!(
                "No active two-or-more-member call session found for channel {} ({}). Skipping end process.",
                channel_id, guild_id
            );
        }

        ended_sessions_data
    }

    pub async fn get_active_session_keys(&self) -> Vec<(u64, u64)> {
        self.active_voice_sessions.read().await.keys().copied().collect()
    }

    pub async fn get_session_start_time(
        &self,
        guild_id: u64,
        channel_id: u64,
    ) -> Option<chrono::DateTime<chrono::Utc>> {
        self.active_voice_sessions
            .read()
            .await
            .get(&(guild_id, channel_id))
            .map(|d| d.session_start)
    }

    pub async fn is_session_active(&self, guild_id: u64, channel_id: u64) -> bool {
        self.active_voice_sessions
            .read()
            .await
            .contains_key(&(guild_id, channel_id))
    }

    pub async fn get_formatted_active_sessions(&self, guild_id: u64) -> Vec<ActiveCallInfo> {
        let now = chrono::Utc::now();
        let mut active_calls = Vec::new();

        let sessions = self.active_voice_sessions.read().await;

        for (key, session_data) in sessions.iter() {
            if key.0 == guild_id {
                let duration_seconds = (now - session_data.session_start).num_seconds();
                let formatted_duration = formatters::format_duration(duration_seconds);
                let fd_clone = formatted_duration.clone();
                active_calls.push(ActiveCallInfo {
                    channel_id: key.1,
                    duration: formatted_duration,
                });
                debug!(
                    "Active call channel ID: {}, Duration: {}",
                    key.1, fd_clone
                );
            }
        }

        info!(
            "Number of active call channels for guild {}: {}",
            guild_id,
            active_calls.len()
        );
        active_calls
    }
}

#[derive(Clone, Debug)]
pub struct ActiveCallInfo {
    pub channel_id: u64,
    pub duration: String,
}

// --- BotStatusUpdater ---

#[derive(Clone)]
pub struct BotStatusUpdater {
    pub active_status_channels: Arc<RwLock<HashSet<(u64, u64)>>>,
}

impl Default for BotStatusUpdater {
    fn default() -> Self {
        Self::new()
    }
}

impl BotStatusUpdater {
    pub fn new() -> Self {
        Self {
            active_status_channels: Arc::new(RwLock::new(HashSet::new())),
        }
    }

    pub async fn add_active_channel(&self, guild_id: u64, channel_id: u64) {
        let key = (guild_id, channel_id);
        let mut channels = self.active_status_channels.write().await;
        if channels.insert(key) {
            debug!("Added channel {:?} to active_status_channels.", key);
        }
    }

    pub async fn remove_active_channel(&self, guild_id: u64, channel_id: u64) {
        let key = (guild_id, channel_id);
        let mut channels = self.active_status_channels.write().await;
        if channels.remove(&key) {
            debug!("Removed channel {:?} from active_status_channels.", key);
        }
    }
}

// --- VoiceStateManager ---

#[derive(Clone)]
pub struct VoiceStateManager {
    pub call_notification_manager: CallNotificationManager,
    pub statistical_session_manager: StatisticalSessionManager,
    pub bot_status_updater: BotStatusUpdater,
    pub last_call_end_time: Arc<RwLock<Option<chrono::DateTime<chrono::Utc>>>>,
}

impl VoiceStateManager {
    pub fn new(
        call_notification_manager: CallNotificationManager,
        statistical_session_manager: StatisticalSessionManager,
        bot_status_updater: BotStatusUpdater,
    ) -> Self {
        info!("VoiceStateManager initialized with decomposed components.");
        Self {
            call_notification_manager,
            statistical_session_manager,
            bot_status_updater,
            last_call_end_time: Arc::new(RwLock::new(None)),
        }
    }

    /// ボイスチャンネルに1人でも接続中かどうかを判定する。
    /// call_sessions にエントリがあれば、誰かがボイスチャンネルにいるとみなす。
    pub async fn is_anyone_in_voice_channel(&self) -> bool {
        let sessions = self.call_notification_manager.call_sessions.read().await;
        !sessions.is_empty()
    }

    /// 最後に通話が終了した時刻を取得する。
    pub async fn get_last_call_end_time(&self) -> Option<chrono::DateTime<chrono::Utc>> {
        *self.last_call_end_time.read().await
    }

    /// 最後に通話が終了した時刻を記録する。
    pub async fn record_call_end_time(&self, time: chrono::DateTime<chrono::Utc>) {
        *self.last_call_end_time.write().await = Some(time);
        info!("Recorded last call end time: {}", time);
    }

    pub async fn notify_member_joined(
        &self,
        ctx: &Context,
        guild_id: u64,
        channel_id: u64,
        member_id: u64,
    ) -> Vec<(u64, i64, chrono::DateTime<chrono::Utc>)> {
        info!(
            "notify_member_joined: Member {} joined channel {} ({}).",
            member_id, channel_id, channel_id
        );
        let member_count = ctx.cache.guild(guild_id)
            .map(|g| g.voice_states.values()
                .filter(|vs| vs.channel_id == Some(channel_id.into()))
                .count())
            .unwrap_or(0);

        if member_count == 1 {
            let guild_id_obj = GuildId::new(guild_id);
            let member = ctx.cache.guild(guild_id_obj).and_then(|g| g.members.get(&UserId::new(member_id)).cloned());
            let channel = ctx.cache.guild(guild_id_obj)
                .and_then(|g| g.channels.get(&ChannelId::new(channel_id)).cloned());
            if let (Some(member), Some(channel)) = (member, channel) {
                CallNotificationManager::notify_call_start(
                    ctx,
                    &member,
                    &channel,
                    &self.call_notification_manager.call_sessions,
                )
                .await;
            }
        }

        if member_count >= constants::MIN_MEMBERS_FOR_SESSION {
            if !self.statistical_session_manager.is_session_active(guild_id, channel_id).await {
                self.statistical_session_manager.start_session(ctx, guild_id, channel_id).await;
            }
            self.bot_status_updater.add_active_channel(guild_id, channel_id).await;
        }

        self
            .statistical_session_manager
            .update_session_members(ctx, guild_id, channel_id)
            .await
    }

    pub async fn notify_member_left(
        &self,
        ctx: &Context,
        member: &Member,
        channel_before: &GuildChannel,
    ) -> Vec<(u64, i64, chrono::DateTime<chrono::Utc>)> {
        info!(
            "notify_member_left: Member {} left channel {} ({}).",
            member.user.id, channel_before.id, channel_before.name
        );
        let guild_id = member.guild_id.get();

        let before_member_count = ctx.cache.guild(guild_id)
            .map(|g| g.voice_states.values()
                .filter(|vs| vs.channel_id == Some(channel_before.id.get().into()))
                .count())
            .unwrap_or(0);

        if before_member_count == 0 {
            CallNotificationManager::notify_call_end(
                ctx,
                guild_id,
                channel_before,
                &self.call_notification_manager.call_sessions,
            )
            .await;
            self.record_call_end_time(chrono::Utc::now()).await;
        }

        let mut ended_sessions_data = Vec::new();

        if self.statistical_session_manager.is_session_active(guild_id, channel_before.id.get()).await {
            if before_member_count < constants::MIN_MEMBERS_FOR_SESSION {
                ended_sessions_data = self
                    .statistical_session_manager
                    .end_session(ctx, guild_id, channel_before.id.get())
                    .await;
                self.bot_status_updater
                    .remove_active_channel(guild_id, channel_before.id.get())
                    .await;
            } else {
                ended_sessions_data = self
                    .statistical_session_manager
                    .update_session_members(ctx, guild_id, channel_before.id.get())
                    .await;
            }
        }

        ended_sessions_data
    }

    pub async fn notify_member_moved(
        &self,
        ctx: &Context,
        member: &Member,
        channel_before: &GuildChannel,
        channel_after: &GuildChannel,
    ) -> (
        Vec<(u64, i64, chrono::DateTime<chrono::Utc>)>,
        Option<(u64, i64, chrono::DateTime<chrono::Utc>)>,
    ) {
        info!(
            "notify_member_moved: Member {} moved from channel {} ({}) to channel {} ({}).",
            member.user.id, channel_before.id, channel_before.name, channel_after.id, channel_after.name
        );
        let guild_id = member.guild_id.get();

        let before_member_count = ctx.cache.guild(guild_id)
            .map(|g| g.voice_states.values()
                .filter(|vs| vs.channel_id == Some(channel_before.id.get().into()))
                .count())
            .unwrap_or(0);

        if before_member_count == 0 {
            CallNotificationManager::notify_call_end(
                ctx,
                guild_id,
                channel_before,
                &self.call_notification_manager.call_sessions,
            )
            .await;
        }

        let after_member_count = ctx.cache.guild(guild_id)
            .map(|g| g.voice_states.values()
                .filter(|vs| vs.channel_id == Some(channel_after.id.get().into()))
                .count())
            .unwrap_or(0);

        if after_member_count == 1 {
            CallNotificationManager::notify_call_start(
                ctx,
                member,
                channel_after,
                &self.call_notification_manager.call_sessions,
            )
            .await;
        }

        let mut ended_sessions_from_before = Vec::new();
        let mut joined_session_data: Option<(u64, i64, chrono::DateTime<chrono::Utc>)> = None;

        if self.statistical_session_manager.is_session_active(guild_id, channel_before.id.get()).await {
            if before_member_count < constants::MIN_MEMBERS_FOR_SESSION {
                ended_sessions_from_before = self
                    .statistical_session_manager
                    .end_session(ctx, guild_id, channel_before.id.get())
                    .await;
                self.bot_status_updater
                    .remove_active_channel(guild_id, channel_before.id.get())
                    .await;
            } else {
                ended_sessions_from_before = self
                    .statistical_session_manager
                    .update_session_members(ctx, guild_id, channel_before.id.get())
                    .await;
            }
        }

        if after_member_count >= constants::MIN_MEMBERS_FOR_SESSION {
            if !self.statistical_session_manager.is_session_active(guild_id, channel_after.id.get()).await {
                self.statistical_session_manager.start_session(ctx, guild_id, channel_after.id.get()).await;
            }
            self.bot_status_updater.add_active_channel(guild_id, channel_after.id.get()).await;

            let now = chrono::Utc::now();
            let key = (guild_id, channel_after.id.get());
            let sessions = self.statistical_session_manager.active_voice_sessions.read().await;
            if let Some(session) = sessions.get(&key)
                && !session.current_members.contains_key(&member.user.id.get())
            {
                joined_session_data = Some((member.user.id.get(), 0, now));
            }
            drop(sessions);
        } else if self.statistical_session_manager.is_session_active(guild_id, channel_after.id.get()).await {
            let now = chrono::Utc::now();
            let key = (guild_id, channel_after.id.get());
            let sessions = self.statistical_session_manager.active_voice_sessions.read().await;
            if let Some(session) = sessions.get(&key)
                && !session.current_members.contains_key(&member.user.id.get())
            {
                joined_session_data = Some((member.user.id.get(), 0, now));
            }
            drop(sessions);
        }

        (ended_sessions_from_before, joined_session_data)
    }

    pub async fn get_active_call_durations(&self, guild_id: u64) -> Vec<ActiveCallInfo> {
        self.statistical_session_manager
            .get_formatted_active_sessions(guild_id).await
    }

    /// ボットステータス更新タスクロープ（15秒間隔）
    pub async fn run_status_update_loop(vsm: VoiceStateManager, ctx: Context) {
        let mut interval = interval(Duration::from_secs(constants::STATUS_UPDATE_INTERVAL_SECONDS as u64));
        loop {
            interval.tick().await;
            Self::_update_call_status(&vsm, &ctx).await;
        }
    }

    async fn _update_call_status(vsm: &VoiceStateManager, ctx: &Context) {
        let active_channels = {
            let channels = vsm.bot_status_updater.active_status_channels.read().await;
            channels.clone()
        };

        if active_channels.is_empty() {
            ctx.set_presence(None, OnlineStatus::Online);
            return;
        }

        let channel_key_to_display = active_channels.into_iter().next();
        let Some((guild_id, channel_id)) = channel_key_to_display else {
            ctx.set_presence(None, OnlineStatus::Online);
            return;
        };

        if !vsm.statistical_session_manager.is_session_active(guild_id, channel_id).await {
            vsm.bot_status_updater.active_status_channels.write().await.remove(&(guild_id, channel_id));
            if vsm.bot_status_updater.active_status_channels.read().await.is_empty() {
                ctx.set_presence(None, OnlineStatus::Online);
            }
            return;
        }

        let session_start_time = vsm.statistical_session_manager.get_session_start_time(guild_id, channel_id).await;
        let Some(session_start) = session_start_time else {
            vsm.bot_status_updater.active_status_channels.write().await.remove(&(guild_id, channel_id));
            if vsm.bot_status_updater.active_status_channels.read().await.is_empty() {
                ctx.set_presence(None, OnlineStatus::Online);
            }
            return;
        };

        let duration_seconds = (chrono::Utc::now() - session_start).num_seconds();
        let formatted_duration = formatters::format_duration(duration_seconds);

        let channel_name = match ctx.http.get_channel(ChannelId::new(channel_id)).await {
            Ok(channel) => match channel {
                Channel::Guild(c) => c.name().to_string(),
                _ => format!("チャンネル {}", channel_id),
            },
            Err(_) => format!("チャンネル {}", channel_id),
        };

        let activity_name = format!("{}: {}", channel_name, formatted_duration);
        let activity = ActivityData {
            name: activity_name,
            kind: ActivityType::Custom,
            state: None,
            url: None,
        };
        ctx.set_presence(Some(activity), OnlineStatus::Online);
    }
}
