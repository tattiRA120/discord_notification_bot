use crate::config;
use crate::constants;
use crate::db;
use crate::formatters;
use crate::voice_state_manager::VoiceStateManager;
use serenity::all::{Colour, CreateEmbed};
use serenity::builder::{CreateMessage, EditMember};
use serenity::http::Http;
use serenity::model::id::{ChannelId, GuildId, UserId};
use serenity::all::ReactionType;
use serenity::model::prelude::*;
use sqlx::Row;
use serenity::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;
use tokio::sync::RwLock;
use tracing::{debug, error, info, warn};

// --- SleepCheckManager ---

#[derive(Clone)]
pub struct SleepCheckManager {
    pub lonely_voice_channels: Arc<RwLock<HashMap<(u64, u64), LonelyChannelInfo>>>,
    pub sleep_check_messages: Arc<RwLock<HashMap<u64, SleepCheckMessageInfo>>>,
    pub bot_muted_members: Arc<RwLock<Vec<u64>>>,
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

impl SleepCheckManager {
    pub fn new(http: Http) -> Self {
        info!("SleepCheckManager initialized.");
        Self {
            lonely_voice_channels: Arc::new(RwLock::new(HashMap::new())),
            sleep_check_messages: Arc::new(RwLock::new(HashMap::new())),
            bot_muted_members: Arc::new(RwLock::new(Vec::new())),
            http: Arc::new(http),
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

        match self.http.get_guild(GuildId::new(guild_id)).await {
            Ok(_guild) => {},
            Err(e) => {
                warn!("Guild {} not found. Ending lonely state check. Error: {}", guild_id, e);
                let key = (guild_id, channel_id);
                self.lonely_voice_channels.write().await.remove(&key);
                return;
            }
        }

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
                    "{}さん、{} chで一人になってから時間が経ちました。\\n寝落ちしていませんか？反応がない場合、自動でサーバーミュートします。\\nミュートをキャンセルする場合は、 :white_check_mark: を押してください。",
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

                    tokio::time::sleep(tokio::time::Duration::from_secs(300)).await;

                    let member = match self.http.get_member(GuildId::new(guild_id), UserId::new(member_id)).await {
                        Ok(m) => m,
                        Err(e) => {
                            warn!("Member {} not found in channel {}. Error: {}", member_id, channel_id, e);
                            let key = (guild_id, channel_id);
                            self.lonely_voice_channels.write().await.remove(&key);
                            return;
                        }
                    };

                    let mut edit_builder = EditMember::new().mute(true).deafen(true);
                    if let Err(e) = self.http.edit_member(GuildId::new(guild_id), UserId::new(member_id), &mut edit_builder, None).await {
                        error!("Failed to mute member {}: {}", member_id, e);
                    } else {
                        info!("Muted member {} ({}).", member.user.id, member_id);
                    }

                    if let Err(e) = db::increment_mute_count(member_id as i64).await {
                        error!("Failed to increment mute count: {}", e);
                    }

                    let _ = self.lonely_voice_channels.write().await.remove(&(guild_id, channel_id));
                    let _ = self.sleep_check_messages.write().await.remove(&message_id);

                    let mute_channel_id = ChannelId::new(nc_id);
                    let mute_embed = CreateEmbed::new()
                        .title(constants::EMBED_TITLE_SLEEP_CHECK)
                        .description(format!(
                            "{}さんからの反応がなかったため、サーバーミュートしました。\\n再入室するとサーバーミュートが解除されます。",
                            member.user.id.mention()
                        ))
                        .colour(Colour::from(constants::EMBED_COLOR_ERROR));
                    let _ = mute_channel_id.send_message(&self.http, CreateMessage::new().embed(mute_embed)).await;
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
}


#[serenity::async_trait]
impl EventHandler for VoiceEvents {
    async fn voice_state_update(&self, ctx: Context, before: Option<VoiceState>, after: VoiceState) {
        let guild_id = after.guild_id.or_else(|| before.as_ref().and_then(|v| v.guild_id));
        let Some(guild_id) = guild_id else { return };
        let Some(member) = ctx.cache.member(guild_id, after.user_id).map(|m| m.clone()) else { return };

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
            (None, Some(channel_after)) => {
                if let Some(ch) = channel_after_obj {
                    let channel_id_u64 = ch.id.get();
                    let member_id_u64 = member.user.id.get();
                    let mut vsm = self.voice_state_manager.write().await;
                    let ended = vsm.notify_member_joined(&ctx, guild_id.get(), channel_id_u64, member_id_u64).await;
                    drop(vsm);

                    let mut scm = self.sleep_check_manager.write().await;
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
                            let http = self.sleep_check_manager.read().await.http.clone();
                            let guild_id_u64 = guild_id.get();
                            let nc_u64 = nc;
                            tokio::spawn(async move {
                                scm_clone.lock().await.check_lonely_channel(guild_id_u64, channel_id_u64, member_id_u64, nc_u64).await;
                            });
                            let mut scm2 = self.sleep_check_manager.write().await;
                            scm2.add_lonely_channel(guild_id.get(), ch.id.get(), lonely_member.user.id.get()).await;
                        }
                    }
                }
            }
            (Some(before_channel_id), Some(channel_after)) => {
                if channel_after != before_channel_id {
                    if let Some(ch_before) = channel_before_obj {
                        if let Some(ch_after) = channel_after_obj {
                            let mut vsm = self.voice_state_manager.write().await;
                            let (ended_before, _joined) = vsm.notify_member_moved(&ctx, &member, &ch_before, &ch_after).await;
                            drop(vsm);
                        }
                    }
                }
            }
            _ => {}
        }
        }
    }
