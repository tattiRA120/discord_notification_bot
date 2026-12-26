use crate::constants;
use crate::db;
use crate::formatters;
use chrono::Datelike;
use serenity::all::{Colour, CreateEmbed};
use serenity::model::id::GuildId;
use serenity::prelude::*;
use tracing::{debug, error, info};

pub struct BotTasks {}

impl BotTasks {
    pub fn new() -> Self {
        Self {}
    }

    pub async fn send_monthly_stats_task(ctx: &Context) {
        let now = chrono::Utc::now().with_timezone(&chrono_tz::Asia::Tokyo);
        if now.day() != 1 {
            return;
        }

        let prev_month = (now - chrono::Duration::days(1)).format("%Y-%m").to_string();
        info!("Starting monthly stats task for {}.", prev_month);

        for guild_id in ctx.cache.guilds().iter() {
            let guild = match ctx.cache.guild(*guild_id) {
                Some(g) => g,
                None => continue,
            };

            let nc_id = match crate::config::get_notification_channel_id(guild_id.get()) {
                Some(id) => id,
                None => continue,
            };

            let nc = match ctx.cache.guild_channel(nc_id) {
                Some(c) => c,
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
                let mut embed = serenity::builder::CreateEmbed::new();
                embed.title(constants::EMBED_TITLE_MONTHLY_STATS);
                embed.description(format!("{}は通話記録がありませんでした", prev_month));
                embed.colour(Colour::from(constants::EMBED_COLOR_WARNING));
                let _ = nc.id.send_message(ctx, |m| m.embed(embed)).await;
                continue;
            }

            let monthly_avg = sessions_data.iter().map(|s| s.duration).sum::<i64>() / sessions_data.len() as i64;
            let longest = sessions_data.iter().max_by_key(|s| s.duration).unwrap();
            let longest_duration = longest.duration;
            let longest_date = formatters::convert_utc_to_jst(
                chrono::DateTime::parse_from_rfc3339(&longest.start_time)
                    .unwrap_or_else(|_| chrono::Utc::now().into()).into()
            ).format("%Y/%m/%d").to_string();

            let participants_map = db::get_participants_by_session_ids_inner(&[longest.id]).await;
            let participants = participants_map.get(&longest.id).cloned().unwrap_or_default();
            let participant_names: Vec<String> = participants.iter().filter_map(|&pid| {
                guild.members.iter().find(|m| m.user.id.0 == pid).map(|m| m.display_name().to_string())
            }).collect();

            let mut embed = serenity::builder::CreateEmbed::new();
            embed.title(format!("【{}】通話統計情報", prev_month));
            embed.colour(Colour::from(constants::EMBED_COLOR_SUCCESS));
            embed.field(constants::EMBED_FIELD_AVERAGE_CALL_TIME, formatters::format_duration(monthly_avg), false);
            embed.field(constants::EMBED_FIELD_LONGEST_CALL, format!("{}（{})\n参加: {}", formatters::format_duration(longest_duration), longest_date, participant_names.join(", ")), false);

            let _ = nc.id.send_message(ctx, |m| m.embed(embed)).await;
            info!("Monthly stats sent for guild {}.", guild_id.get());
        }
    }

    pub async fn send_annual_stats_task(ctx: &Context) {
        let now = chrono::Utc::now().with_timezone(&chrono_tz::Asia::Tokyo);
        if now.month() != 12 || now.day() != 31 {
            return;
        }

        let year = now.year().to_string();
        info!("Starting annual stats task for {}.", year);

        for guild_id in ctx.cache.guilds().iter() {
            let guild = match ctx.cache.guild(*guild_id) {
                Some(g) => g,
                None => continue,
            };

            let nc_id = match crate::config::get_notification_channel_id(guild_id.get()) {
                Some(id) => id,
                None => continue,
            };

            let nc = match ctx.cache.guild_channel(nc_id) {
                Some(c) => c,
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
                let mut embed = serenity::builder::CreateEmbed::new();
                embed.title(constants::EMBED_TITLE_ANNUAL_STATS);
                embed.description(format!("{}年は通話記録がありませんでした", year));
                embed.colour(Colour::from(constants::EMBED_COLOR_WARNING));
                let _ = nc.id.send_message(ctx, |m| m.embed(embed)).await;
                continue;
            }

            let avg_duration = sessions_data.iter().map(|s| s.duration).sum::<i64>() / sessions_data.len() as i64;
            let longest = sessions_data.iter().max_by_key(|s| s.duration).unwrap();
            let longest_duration = longest.duration;
            let longest_date = formatters::convert_utc_to_jst(
                chrono::DateTime::parse_from_rfc3339(&longest.start_time)
                    .unwrap_or_else(|_| chrono::Utc::now().into()).into()
            ).format("%Y/%m/%d").to_string();

            let participants_map = db::get_participants_by_session_ids_inner(&[longest.id]).await;
            let participants = participants_map.get(&longest.id).cloned().unwrap_or_default();
            let participant_names: Vec<String> = participants.iter().filter_map(|&pid| {
                guild.members.iter().find(|m| m.user.id.0 == pid).map(|m| m.display_name().to_string())
            }).collect();

            let mut embed = serenity::builder::CreateEmbed::new();
            embed.title(format!("【{}年】年間通話統計情報", year));
            embed.colour(Colour::from(constants::EMBED_COLOR_MILESTONE));
            embed.field("年間: 平均通話時間", formatters::format_duration(avg_duration), false);
            embed.field("年間: 最長通話", format!("{}（{}）\n参加: {}", formatters::format_duration(longest_duration), longest_date, participant_names.join(", ")), false);

            let _ = nc.id.send_message(ctx, |m| m.embed(embed)).await;
            info!("Annual stats sent for guild {}.", guild_id.get());
        }
    }
}
