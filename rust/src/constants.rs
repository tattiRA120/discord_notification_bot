#![allow(dead_code)]

// マジックナンバーを定義するファイル

use serenity::builder::CreateAllowedMentions;

// Time related constants
pub const SECONDS_PER_MINUTE: i64 = 60;
pub const SECONDS_PER_HOUR: i64 = 3600;
pub const TIMEZONE_JST: &str = "Asia/Tokyo";

// Database related constants
pub const DB_FILE_NAME: &str = "voice_stats.db";
pub const TABLE_SETTINGS: &str = "settings";
pub const COLUMN_GUILD_ID: &str = "guild_id";
pub const COLUMN_LONELY_TIMEOUT_MINUTES: &str = "lonely_timeout_minutes";
pub const COLUMN_REACTION_WAIT_MINUTES: &str = "reaction_wait_minutes";
pub const TABLE_SESSIONS: &str = "sessions";
pub const COLUMN_MONTH_KEY: &str = "month_key";
pub const COLUMN_START_TIME: &str = "start_time";
pub const TABLE_SESSION_PARTICIPANTS: &str = "session_participants";
pub const COLUMN_SESSION_ID: &str = "session_id";
pub const COLUMN_MEMBER_ID: &str = "member_id";
pub const TABLE_MEMBER_MONTHLY_STATS: &str = "member_monthly_stats";
pub const COLUMN_TOTAL_DURATION: &str = "total_duration";
pub const TABLE_USER_MUTE_STATS: &str = "user_mute_stats";
pub const COLUMN_MUTE_COUNT: &str = "mute_count";
pub const DEFAULT_TOTAL_DURATION: i64 = 0;
pub const DEFAULT_LONELY_TIMEOUT_MINUTES: i64 = 180; // 3 hours
pub const DEFAULT_REACTION_WAIT_MINUTES: i64 = 5;

// Milestone related constants
pub const MILESTONE_THRESHOLD_SECONDS: i64 = 36000; // マイルストーン通知の閾値（秒）

// Backup related constants
pub const BACKUP_DIR_NAME: &str = "backups";
pub const BACKUP_SUBPATH: &str = "backups/discord_bot_db"; // ホームディレクトリ以下の相対パス
pub const BACKUP_INTERVAL_SECS: i64 = 24 * 60 * 60; // 1日1回
pub const CALL_IDLE_WAIT_SECS: i64 = 30 * 60; // 通話終了後30分待機
pub const NUM_BACKUP_FILES_TO_KEEP: usize = 7;
pub const BACKUP_FILE_PREFIX: &str = "voice_stats_";
pub const DB_FILE_EXTENSION: &str = ".db";

// Task related constants
pub const STATS_SEND_HOUR: u32 = 18;
pub const STATS_SEND_MINUTE: u32 = 0;
pub const DAY_OF_MONTH_FIRST: u32 = 1;
pub const DAY_OF_YEAR_LAST: u32 = 31;
pub const MONTH_OF_YEAR_LAST: u32 = 12;

// Logging related constants
pub const LOGGING_LEVEL: &str = "WARNING"; // デフォルト値
pub const LOGGING_FORMAT: &str = "%(asctime)s - %(levelname)s - %(message)s";

// Bot related constants
pub const COMMAND_PREFIX: &str = "!";

// Embed related constants (Discord.py Follow the color standards of discord.Colour)
pub const EMBED_COLOR_ERROR: u32 = 0xFF0000; // Red(Exceptionally not following the standards)
pub const EMBED_COLOR_SUCCESS: u32 = 0x2ECC71; // Green
pub const EMBED_COLOR_WARNING: u32 = 0xE67E22; // Orange
pub const EMBED_COLOR_INFO: u32 = 0x3498DB; // Blue
pub const EMBED_COLOR_MILESTONE: u32 = 0xF1C40F; // Gold
pub const EMBED_COLOR_CALL_START: u32 = 0xE74C3C; // Red
pub const EMBED_COLOR_CALL_END: u32 = 0x5865F2; // Blurple

pub const RANKING_LIMIT: usize = 10; // ランキング表示件数

pub const EMBED_TITLE_MONTHLY_STATS: &str = "【前月の通話統計】";
pub const EMBED_TITLE_ANNUAL_STATS: &str = "【年間の通話統計】";
pub const EMBED_TITLE_MILESTONE: &str = "🎉 通話時間達成！ 🎉";
pub const EMBED_TITLE_SLEEP_CHECK: &str = "寝落ちミュート";
pub const EMBED_TITLE_CALL_START: &str = "通話開始";
pub const EMBED_TITLE_CALL_END: &str = "通話終了";
pub const EMBED_TITLE_CURRENT_CALL_STATUS: &str = "現在の通話状況";
pub const EMBED_TITLE_TOTAL_CALL_RANKING: &str = "総通話時間ランキング";
pub const EMBED_TITLE_COMMAND_LIST: &str = "コマンド一覧";

pub const MESSAGE_NO_CALL_RECORDS: &str = "は通話記録がありませんでした";
pub const MESSAGE_NO_CALL_HISTORY: &str = "通話履歴がありません";
pub const MESSAGE_NO_RANKING_DATA: &str = "通話時間データがありません";
pub const MESSAGE_NO_ACTIVE_CALLS: &str = "現在アクティブな通話はありません";
pub const MESSAGE_NOTIFICATION_CHANNEL_ALREADY_SET: &str =
    "通知チャンネルは既に {current_channel} に設定されています";
pub const MESSAGE_NOTIFICATION_CHANNEL_SET: &str = "通知チャンネルを {channel} に設定しました";
pub const MESSAGE_CURRENT_SLEEP_CHECK_SETTINGS: &str = "現在の寝落ち確認設定:\n";
pub const MESSAGE_LONELY_TIMEOUT_MIN_ERROR: &str =
    "一人以下の状態が続く時間は1分以上の整数で指定してください。";
pub const MESSAGE_REACTION_WAIT_MIN_ERROR: &str = "反応を待つ時間は1分以上の整数で指定してください。";
pub const MESSAGE_SLEEP_CHECK_SETTINGS_UPDATED: &str = "寝落ち確認設定を更新しました:\n";
pub const MESSAGE_NO_MUTE_HISTORY: &str = "まだ寝落ちミュートされたことはありません。";
pub const MESSAGE_NO_MUTE_RANKING_DATA: &str = "まだ寝落ちミュートされたデータがありません。";

pub const EMBED_FIELD_MEMBER: &str = "メンバー";
pub const EMBED_FIELD_AVERAGE_CALL_TIME: &str = "月間: 平均通話時間";
pub const EMBED_FIELD_LONGEST_CALL: &str = "月間: 最長通話";
pub const EMBED_FIELD_CALL_RANKING: &str = "月間: 通話時間ランキング";
pub const EMBED_FIELD_MUTE_RANKING: &str = "月間: 自動ミュート回数ランキング";
pub const EMBED_FIELD_TOTAL_CALL_TIME: &str = "総通話時間";
pub const EMBED_FIELD_MUTE_COUNT: &str = "寝落ちミュート回数";
pub const EMBED_FIELD_LONELY_TIMEOUT: &str = "一人以下の状態が続く時間";
pub const EMBED_FIELD_REACTION_WAIT: &str = "反応を待つ時間";
pub const EMBED_FIELD_ACHIEVED_TIME: &str = "達成時間";
pub const EMBED_FIELD_CURRENT_TOTAL: &str = "現在の総累計時間";
pub const EMBED_FIELD_CHANNEL: &str = "チャンネル";
pub const EMBED_FIELD_STARTED_BY: &str = "始めた人";
pub const EMBED_FIELD_START_TIME: &str = "開始時間";
pub const EMBED_FIELD_CALL_DURATION: &str = "通話時間";

pub const EMBED_DESCRIPTION_SLEEP_CHECK: &str =
    " さん、{channel_name} chで一人になってから時間が経ちました。\n寝落ちしていませんか？反応がない場合、自動でサーバーミュートします。\nミュートをキャンセルする場合は、 :white_check_mark: を押してください。";
pub const EMBED_DESCRIPTION_SLEEP_CHECK_CANCEL: &str =
    " さんが反応しました。\nサーバーミュートをキャンセルしました。";
pub const EMBED_DESCRIPTION_SLEEP_CHECK_MUTE: &str =
    " さんからの反応がなかったため、サーバーミュートしました。\n再入室するとサーバーミュートが解除されます。";
pub const EMBED_DESCRIPTION_UNMUTE_ON_REJOIN: &str =
    " さんが再入室したため、サーバーミュートを解除しました。";
pub const EMBED_DESCRIPTION_UNMUTE_ON_CHANNEL_ACTIVE: &str =
    " さんのいるチャンネルに他のメンバーが入室したため、サーバーミュートを解除しました。";

pub const EMBED_DESCRIPTION_MILESTONE: &str =
    "{member} さんが通話時間 {achieved_hours} 時間を達成しました！";

// Voice state related constants
pub const MIN_MEMBERS_FOR_SESSION: usize = 2;
pub const STATUS_UPDATE_INTERVAL_SECONDS: u64 = 15;
pub const UNMUTE_DELAY_SECONDS: u64 = 1;

// Reaction related constants
pub const REACTION_EMOJI_SLEEP_CHECK: &str = "✅";

// Mention related constants
pub const MENTION_EVERYONE: &str = "@everyone";

// Config related constants
pub const CHANNELS_FILE_NAME: &str = "channels.json";

// Helper to create allowed mentions with everyone
pub fn allowed_mentions_everyone() -> CreateAllowedMentions {
    CreateAllowedMentions::new().everyone(true)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_time_constants() {
        assert_eq!(SECONDS_PER_MINUTE, 60);
        assert_eq!(SECONDS_PER_HOUR, 3600);
        assert_eq!(SECONDS_PER_HOUR, SECONDS_PER_MINUTE * 60);
    }

    #[test]
    fn test_default_values() {
        assert_eq!(DEFAULT_TOTAL_DURATION, 0);
        assert_eq!(DEFAULT_LONELY_TIMEOUT_MINUTES, 180);
        assert_eq!(DEFAULT_REACTION_WAIT_MINUTES, 5);
    }

    #[test]
    fn test_milestone_threshold() {
        assert_eq!(MILESTONE_THRESHOLD_SECONDS, 36000);
        assert_eq!(MILESTONE_THRESHOLD_SECONDS, SECONDS_PER_HOUR * 10);
    }

    #[test]
    fn test_embed_colors() {
        assert_eq!(EMBED_COLOR_ERROR, 0xFF0000);
        assert_eq!(EMBED_COLOR_SUCCESS, 0x2ECC71);
        assert_eq!(EMBED_COLOR_WARNING, 0xE67E22);
        assert_eq!(EMBED_COLOR_INFO, 0x3498DB);
        assert_eq!(EMBED_COLOR_MILESTONE, 0xF1C40F);
    }

    #[test]
    fn test_allowed_mentions_everyone() {
        let mentions = allowed_mentions_everyone();
        let _ = format!("{:?}", mentions);
    }
}