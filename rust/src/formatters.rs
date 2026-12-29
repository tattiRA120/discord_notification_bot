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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_duration() {
        assert_eq!(format_duration(0), "00:00:00");
        assert_eq!(format_duration(60), "00:01:00");
        assert_eq!(format_duration(3600), "01:00:00");
        assert_eq!(format_duration(3661), "01:01:01");
        assert_eq!(format_duration(7200), "02:00:00");
        assert_eq!(format_duration(86399), "23:59:59");
    }
}