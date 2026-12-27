use crate::constants;
use chrono::{DateTime, Utc};
use chrono_tz::Tz;

/// 秒数を時間:分:秒の形式にフォーマットする
pub fn format_duration(duration_seconds: i64) -> String {
    let seconds = duration_seconds;
    let hours = seconds / constants::SECONDS_PER_HOUR;
    let remainder = seconds % constants::SECONDS_PER_HOUR;
    let minutes = remainder / constants::SECONDS_PER_MINUTE;
    let secs = remainder % constants::SECONDS_PER_MINUTE;
    format!("{hours:02}:{minutes:02}:{secs:02}")
}

/// UTC時刻をJSTに変換する
pub fn convert_utc_to_jst(utc_time: DateTime<Utc>) -> DateTime<Tz> {
    utc_time.with_timezone(&chrono_tz::Asia::Tokyo)
}

/// Webhookログ用のEmbedデータを構造体として保持する
#[derive(Clone, Debug)]
pub struct LogEmbedData {
    pub title: String,
    pub description: String,
    pub color: u32,
    pub fields: Vec<(String, String, bool)>,
    pub timestamp: Option<String>,
}

/// ログレコードからDiscord埋め込みデータを作成する（Python版 create_log_embed 相当）
pub fn create_log_embed(
    level: &str,
    message: &str,
    file: Option<&str>,
    line: Option<u32>,
    function: Option<&str>,
) -> LogEmbedData {
    let (color, title) = match level {
        "ERROR" => (constants::EMBED_COLOR_ERROR, "🚨 エラー発生！ 🚨".to_string()),
        "WARNING" => (constants::EMBED_COLOR_WARNING, "⚠️ 警告！ ⚠️".to_string()),
        _ => (constants::EMBED_COLOR_INFO, "ℹ️ 情報 ℹ️".to_string()),
    };

    let mut fields: Vec<(String, String, bool)> = Vec::new();
    fields.push(("レベル".to_string(), level.to_string(), true));
    if let (Some(f), Some(l)) = (file, line) {
        fields.push((format!("{f}:{l}"), "".to_string(), true));
    }
    if let Some(fn_name) = function {
        fields.push(("関数".to_string(), fn_name.to_string(), true));
    }

    let now_jst = Utc::now().with_timezone(&chrono_tz::Asia::Tokyo);
    let timestamp = Some(now_jst.format("%Y-%m-%d %H:%M:%S").to_string());

    LogEmbedData {
        title,
        description: format!("```\n{message}\n```"),
        color,
        fields,
        timestamp,
    }
}

/// Webhookペイロード用にEmbedをJSON化する（簡易版）
pub fn log_embed_to_json(data: &LogEmbedData) -> String {
    let fields_json: String = data
        .fields
        .iter()
        .map(|(name, value, inline)| {
            format!(
                r#"{{"name":"{}","value":"{}","inline":{}}}"#,
                escape_json(name),
                escape_json(value),
                inline
            )
        })
        .collect::<Vec<_>>()
        .join(",");

    let timestamp_part = data
        .timestamp
        .as_ref()
        .map(|t| format!(r#","timestamp":"{}""#, t))
        .unwrap_or_default();

    format!(
        r#"{{"embeds":[{{"title":"{}","description":"{}","color":{},"fields":[{}] {}}}]}}"#,
        escape_json(&data.title),
        escape_json(&data.description),
        data.color,
        fields_json,
        timestamp_part
    )
}

fn escape_json(s: &str) -> String {
    s.replace('\\', r#"\\#")
        .replace('"', r#"\""#)
        .replace('\n', "\\n")
        .replace('\r', "\\r")
}