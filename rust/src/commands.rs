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
use tokio::sync::RwLock;
use tracing::{debug, error, info};

pub struct BotCommands {
    pub sleep_check_manager: Arc<RwLock<crate::voice_events::SleepCheckManager>>,
    pub voice_state_manager: Arc<RwLock<VoiceStateManager>>,
}

impl BotCommands {
    pub fn new(
        sleep_check_manager: crate::voice_events::SleepCheckManager,
        voice_state_manager: VoiceStateManager,
    ) -> Self {
        Self {
            sleep_check_manager: Arc::new(RwLock::new(sleep_check_manager)),
            voice_state_manager: Arc::new(RwLock::new(voice_state_manager)),
        }
    }

    fn _get_member_display_names(&self, guild: &Guild, member_ids: &[u64]) -> Vec<String> {
        let member_lookup: HashMap<u64, &Member> = guild.members.iter().map(|(uid, m)| (uid.get(), m)).collect();
        member_ids.iter().map(|&mid| {
            member_lookup.get(&mid).map(|m| m.display_name().to_string()).unwrap_or_else(|| mid.to_string())
        }).collect()
    }

    pub async fn create_monthly_stats_embed(&self, guild: &Guild, month: &str) -> Option<(CreateEmbed, String)> {
        let sessions_data = match db::get_monthly_voice_sessions(month).await {
            Ok(s) => s,
            Err(e) => {
                error!("Failed to get monthly voice sessions: {}", e);
                return None;
            }
        };

        let member_stats = match db::get_monthly_member_stats(month).await {
            Ok(s) => s,
            Err(e) => {
                error!("Failed to get monthly member stats: {}", e);
                return None;
            }
        };

        if sessions_data.is_empty() {
            return None;
        }

        let monthly_avg = sessions_data.iter().map(|s| s.duration).sum::<i64>() / sessions_data.len() as i64;

        let longest_session = sessions_data.iter().max_by_key(|s| s.duration).unwrap();
        let longest_duration = longest_session.duration;
        let longest_date = formatters::convert_utc_to_jst(
            chrono::DateTime::parse_from_rfc3339(&longest_session.start_time)
                .unwrap_or_else(|_| chrono::Utc::now().into())
                .into()
        ).format("%Y/%m/%d").to_string();

        let participants_map = db::get_participants_by_session_ids_inner(&[longest_session.id]).await;
        let longest_participants = participants_map.get(&longest_session.id).cloned().unwrap_or_default();
        let longest_names = self._get_member_display_names(guild, &longest_participants.iter().map(|&x| x as u64).collect::<Vec<u64>>());
        let longest_info = format!("{}（{})
参加: {}", formatters::format_duration(longest_duration), longest_date, longest_names.join(", "));

        let mut sorted_members: Vec<(u64, &i64)> = member_stats.iter().map(|(k, v)| (*k as u64, v)).collect();
        sorted_members.sort_by(|a, b| b.1.cmp(a.1));
        let member_ids_in_ranking: Vec<u64> = sorted_members.iter().map(|(id, _)| *id).collect();
        let ranking_display_names = self._get_member_display_names(guild, &member_ids_in_ranking);

        let mut ranking_lines = Vec::new();
        for (i, (member_id, duration)) in sorted_members.iter().enumerate() {
            let name = ranking_display_names.get(i).cloned().unwrap_or_else(|| member_id.to_string());
            ranking_lines.push(format!("{}.  {}  {}", i + 1, formatters::format_duration(**duration), name));
        }
        let ranking_text = if ranking_lines.is_empty() { "なし".to_string() } else { ranking_lines.join("\n") };

        let year_mon: Vec<&str> = month.split('-').collect();
        let month_display = if year_mon.len() == 2 {
            format!("{}年{}月", year_mon[0], year_mon[1])
        } else {
            month.to_string()
        };

        let mute_ranking_text = self._get_monthly_mute_ranking(guild, month).await;

        if monthly_avg == 0 && ranking_text == "なし" && mute_ranking_text == "なし" {
            return None;
        }

        let embed = CreateEmbed::new()
            .title(format!("【{}】通話統計情報", month_display))
            .colour(Colour::from(constants::EMBED_COLOR_SUCCESS))
            .field(constants::EMBED_FIELD_AVERAGE_CALL_TIME, formatters::format_duration(monthly_avg), false)
            .field(constants::EMBED_FIELD_LONGEST_CALL, longest_info, false)
            .field(constants::EMBED_FIELD_CALL_RANKING, ranking_text, false)
            .field(constants::EMBED_FIELD_MUTE_RANKING, mute_ranking_text, false);

        Some((embed, month_display))
    }

    async fn _get_monthly_mute_ranking(&self, guild: &Guild, month: &str) -> String {
        let mute_counts = match db::get_monthly_mute_counts(month).await {
            Ok(c) => c,
            Err(e) => {
                error!("Failed to get monthly mute counts: {}", e);
                Vec::new()
            }
        };

        let mut sorted_mutes = mute_counts;
        sorted_mutes.sort_by(|a, b| b.1.cmp(&a.1));

        let member_ids: Vec<u64> = sorted_mutes.iter().map(|(id, _)| *id as u64).collect();
        let display_names = self._get_member_display_names(guild, &member_ids);

        let mut lines = Vec::new();
        for (i, ((_id, count), name)) in sorted_mutes.iter().take(constants::RANKING_LIMIT).zip(display_names.iter()).enumerate() {
            lines.push(format!("{}.  {} 回  {}", i + 1, count, name));
        }
        if lines.is_empty() { "なし".to_string() } else { lines.join("\n") }
    }
}
