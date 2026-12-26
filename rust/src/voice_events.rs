use crate::config;
use crate::constants;
use crate::db;
use crate::formatters;
use crate::voice_state_manager::VoiceStateManager;
use serenity::all::{Colour, CreateEmbed};
use serenity::model::prelude::*;
use serenity::prelude::*;
use std::collections::HashMap;
use std::sync::Arc;
use std::sync::RwLock;
use tracing::{debug, error, info, warn};

// --- SleepCheckManager ---

pub struct SleepCheckManager {
    pub lonely_voice_channels: Arc<RwLock<HashMap<(u64, u64), LonelyChannelInfo>>>,
    pub sleep_check_messages: Arc<RwLock<HashMap<u64, SleepCheckMessageInfo>>>,
    pub bot_muted_members: Arc<RwLock<Vec<u64>>>,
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
    pub fn new() -> Self {
        info!("SleepCheckManager initialized.");
        Self {
            lonely_voice_channels: Arc::new(RwLock::new(HashMap::new())),
            sleep_check_messages: Arc::new(RwLock::new(HashMap::new())),
            bot_muted_members: Arc::new(RwLock::new(Vec::new())),
        }
    }

    pub async fn load_active_muted_members(&self) {
        match db::get_all_active_muted_members().await {
            Ok(members) => {
                let mut muted = self.bot_muted_members.write().unwrap();
                *muted = members;
                info!("Loaded {} bot_muted_members from DB.", members.len());
            }
            Err(e) => {
                error!("Failed to load active muted members: {}", e);
            }
        }
    }

    pub async fn add_bot_muted_member(&self, member_id: u64) {
        let mut muted = self.bot_muted_members.write().unwrap();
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
        let mut muted = self.bot_muted_members.write().unwrap();
        muted.retain(|&id| id != member_id);
        drop(muted);

        if let Err(e) = db::remove_active_muted_member(member_id as i64).await {
            error!("Failed to remove active muted member from DB: {}", e);
        }
        info!("Removed member {} from bot_muted_members.", member_id);
    }

    pub fn add_lonely_channel(&self, guild_id: u64, channel_id: u64, member_id: u64) {
        let key = (guild_id, channel_id);
        let mut channels = self.lonely_voice_channels.write().unwrap();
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
        let mut channels = self.lonely_voice_channels.write().unwrap();

        if let Some(info) = channels.remove(&key) {
            let mut messages = self.sleep_check_messages.write().unwrap();
            let to_remove: Vec<u64> = messages
                .iter()
                .filter(|(_, v)| v.channel_id == channel_id && v.member_id == info.member_id)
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
        ctx: &Context,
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

        let guild = match ctx.cache.guild(GuildId(guild_id)) {
            Some(g) => g,
            None => {
                warn!("Guild {} not found. Ending lonely state check.", guild_id);
                let key = (guild_id, channel_id);
                self.lonely_voice_channels.write().unwrap().remove(&key);
                return;
            }
        };

        let channel = match guild.channel(channel_id) {
            Some(c) => c,
            None => {
                info!(
                    "Channel {} does not exist. Ending lonely state check.",
                    channel_id
                );
                let key = (guild_id, channel_id);
                self.lonely_voice_channels.write().unwrap().remove(&key);
                return;
            }
        };

        let member_in_channel = channel.members.iter().any(|m| m.user.id.0 == member_id);
        if !member_in_channel {
            info!(
                "Member {} is not in channel {}. Ending lonely state check.",
                member_id, channel_id
            );
            let key = (guild_id, channel_id);
            self.lonely_voice_channels.write().unwrap().remove(&key);
            return;
        }

        info!(
            "Channel {} ({}) remains in a lonely state. Sending sleep check message.",
            channel_id, guild_id
        );

        if let Some(nc_id) = notification_channel_id {
            let notification_channel = match ctx.cache.guild_channel(nc_id) {
                Some(c) => c,
                None => {
                    warn!("Notification channel not found: Guild ID {}", guild_id);
                    let key = (guild_id, channel_id);
                    self.lonely_voice_channels.write().unwrap().remove(&key);
                    return;
                }
            };

            let lonely_member = guild.members.iter().find(|m| m.user.id.0 == member_id);
            if let Some(lm) = lonely_member {
                let mut embed = CreateEmbed::new();
                embed.title(constants::EMBED_TITLE_SLEEP_CHECK);
                embed.description(format!(
                    "{}さん、{} chで一人になってから時間が経ちました。\n寝落ちしていませんか？反応がない場合、自動でサーバーミュートします。\nミュートをキャンセルする場合は、 :white_check_mark: を押してください。",
                    lm.mention(),
                    channel.name()
                ));
                embed.colour(Colour::from(constants::EMBED_COLOR_WARNING));

                match notification_channel.id.send_message(ctx, |m| m.embed(embed)).await {
                    Ok(message) => {
                        let _ = message.react(ctx, '✅').await;

                        info!(
                            "Sent sleep check message to channel {}. Message ID: {}",
                            nc_id, message.id
                        );

                        let message_id = message.id.0;
                        let ctx_clone = ctx.clone();
                        let lonely_clone = self.lonely_voice_channels.clone();
                        let messages_clone = self.sleep_check_messages.clone();
                        let nc_id_clone = nc_id;

                        tokio::spawn(async move {
                            tokio::time::sleep(tokio::time::Duration::from_secs(300)).await;

                            let guild = match ctx_clone.cache.guild(GuildId(guild_id)) {
                                Some(g) => g,
                                None => return,
                            };
                            let member = guild.members.iter().find(|m| m.user.id.0 == member_id);
                            if let Some(m) = member {
                                let _ = m.user_id.edit(&ctx_clone, guild_id, |me| {
                                    me.mute(true).deafen(true)
                                }).await;

                                if let Err(e) = db::increment_mute_count(member_id as i64).await {
                                    error!("Failed to increment mute count: {}", e);
                                }

                                let _ = lonely_clone.write().unwrap().remove(&(guild_id, channel_id));
                                let _ = messages_clone.write().unwrap().remove(&message_id);

                                if let Some(nc) = ctx_clone.cache.guild_channel(nc_id_clone) {
                                    let mut mute_embed = CreateEmbed::new();
                                    mute_embed.title(constants::EMBED_TITLE_SLEEP_CHECK);
                                    mute_embed.description(format!(
                                        "{}さんからの反応がなかったため、サーバーミュートしました。\n再入室するとサーバーミュートが解除されます。",
                                        m.mention()
                                    ));
                                    mute_embed.colour(Colour::from(constants::EMBED_COLOR_ERROR));
                                    let _ = nc.id.send_message(&ctx_clone, |me| me.embed(mute_embed)).await;
                                }
                            }
                        });
                    }
                    Err(e) => {
                        error!("Error sending sleep check message: {}", e);
                        let key = (guild_id, channel_id);
                        self.lonely_voice_channels.write().unwrap().remove(&key);
                    }
                }
            } else {
                warn!("Member {} not found.", member_id);
                let key = (guild_id, channel_id);
                self.lonely_voice_channels.write().unwrap().remove(&key);
            }
        } else {
            warn!(
                "Notification channel not set for guild {}. Removing from lonely state management.",
                guild_id
            );
            let key = (guild_id, channel_id);
            self.lonely_voice_channels.write().unwrap().remove(&key);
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
