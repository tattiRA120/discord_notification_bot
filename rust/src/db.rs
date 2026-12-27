use crate::constants;
use sqlx::sqlite::SqliteRow;
use sqlx::{Row, SqlitePool};
use std::collections::HashMap;
use std::sync::OnceLock;
use tracing::{debug, info};

// データベースファイル名
static DB_POOL: OnceLock<SqlitePool> = OnceLock::new();

/// データベース接続プールを取得する
pub fn get_pool() -> &'static SqlitePool {
    DB_POOL.get().expect("Database pool not initialized. Call init_db() first.")
}

/// データベースを初期化する
pub async fn init_db() -> Result<(), sqlx::Error> {
    let db_file = constants::DB_FILE_NAME;
    info!("Starting database '{}' initialization.", db_file);

    if !std::path::Path::new(db_file).exists() {
        info!(
            "Database file '{}' not found. Creating a new one.",
            db_file
        );
    }

    let pool = SqlitePool::connect(db_file).await?;
    DB_POOL.set(pool).map_err(|_| {
        sqlx::Error::PoolTimedOut
    })?;

    let pool = get_pool();

    // sessions テーブル
    sqlx::query(&format!(
        "CREATE TABLE IF NOT EXISTS {} (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            {} TEXT NOT NULL,
            {} TEXT NOT NULL,
            duration INTEGER NOT NULL
        )",
        constants::TABLE_SESSIONS,
        constants::COLUMN_MONTH_KEY,
        constants::COLUMN_START_TIME
    ))
    .execute(pool)
    .await?;
    debug!("Checked or created table '{}'.", constants::TABLE_SESSIONS);

    // session_participants テーブル
    sqlx::query(&format!(
        "CREATE TABLE IF NOT EXISTS {} (
            {} INTEGER,
            {} INTEGER NOT NULL,
            PRIMARY KEY ({}, {}),
            FOREIGN KEY ({}) REFERENCES {}({}) ON DELETE CASCADE
        )",
        constants::TABLE_SESSION_PARTICIPANTS,
        constants::COLUMN_SESSION_ID,
        constants::COLUMN_MEMBER_ID,
        constants::COLUMN_SESSION_ID,
        constants::COLUMN_MEMBER_ID,
        constants::COLUMN_SESSION_ID,
        constants::TABLE_SESSIONS,
        "id"
    ))
    .execute(pool)
    .await?;
    debug!("Checked or created table '{}'.", constants::TABLE_SESSION_PARTICIPANTS);

    // member_monthly_stats テーブル
    sqlx::query(&format!(
        "CREATE TABLE IF NOT EXISTS {} (
            {} TEXT NOT NULL,
            {} INTEGER NOT NULL,
            {} INTEGER NOT NULL DEFAULT {},
            PRIMARY KEY ({}, {})
        )",
        constants::TABLE_MEMBER_MONTHLY_STATS,
        constants::COLUMN_MONTH_KEY,
        constants::COLUMN_MEMBER_ID,
        constants::COLUMN_TOTAL_DURATION,
        constants::DEFAULT_TOTAL_DURATION,
        constants::COLUMN_MONTH_KEY,
        constants::COLUMN_MEMBER_ID
    ))
    .execute(pool)
    .await?;
    debug!("Checked or created table '{}'.", constants::TABLE_MEMBER_MONTHLY_STATS);

    // settings テーブル
    sqlx::query(&format!(
        "CREATE TABLE IF NOT EXISTS {} (
            {} TEXT PRIMARY KEY,
            {} INTEGER DEFAULT {},
            {} INTEGER DEFAULT {}
        )",
        constants::TABLE_SETTINGS,
        constants::COLUMN_GUILD_ID,
        constants::COLUMN_LONELY_TIMEOUT_MINUTES,
        constants::DEFAULT_LONELY_TIMEOUT_MINUTES,
        constants::COLUMN_REACTION_WAIT_MINUTES,
        constants::DEFAULT_REACTION_WAIT_MINUTES
    ))
    .execute(pool)
    .await?;
    debug!("Checked or created table '{}'.", constants::TABLE_SETTINGS);

    // user_mute_stats テーブル
    sqlx::query(&format!(
        "CREATE TABLE IF NOT EXISTS {} (
            {} INTEGER PRIMARY KEY,
            {} INTEGER NOT NULL DEFAULT 0
        )",
        constants::TABLE_USER_MUTE_STATS,
        constants::COLUMN_MEMBER_ID,
        constants::COLUMN_MUTE_COUNT
    ))
    .execute(pool)
    .await?;
    debug!("Checked or created table '{}'.", constants::TABLE_USER_MUTE_STATS);

    // mute_events テーブル
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS mute_events (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            user_id INTEGER NOT NULL,
            timestamp TEXT NOT NULL
        )",
    )
    .execute(pool)
    .await?;
    debug!("Checked or created table 'mute_events'.");

    // active_muted_members テーブル
    sqlx::query(
        "CREATE TABLE IF NOT EXISTS active_muted_members (
            member_id INTEGER PRIMARY KEY,
            muted_at TEXT NOT NULL
        )",
    )
    .execute(pool)
    .await?;
    debug!("Checked or created table 'active_muted_members'.");

    // インデックスの作成
    sqlx::query(&format!(
        "CREATE INDEX IF NOT EXISTS idx_sessions_month_key ON {} ({})",
        constants::TABLE_SESSIONS, constants::COLUMN_MONTH_KEY
    ))
    .execute(pool)
    .await?;

    sqlx::query(&format!(
        "CREATE INDEX IF NOT EXISTS idx_session_participants_session_id ON {} ({})",
        constants::TABLE_SESSION_PARTICIPANTS, constants::COLUMN_SESSION_ID
    ))
    .execute(pool)
    .await?;

    sqlx::query(&format!(
        "CREATE INDEX IF NOT EXISTS idx_session_participants_member_id ON {} ({})",
        constants::TABLE_SESSION_PARTICIPANTS, constants::COLUMN_MEMBER_ID
    ))
    .execute(pool)
    .await?;

    sqlx::query(&format!(
        "CREATE INDEX IF NOT EXISTS idx_member_monthly_stats_month_key ON {} ({})",
        constants::TABLE_MEMBER_MONTHLY_STATS, constants::COLUMN_MONTH_KEY
    ))
    .execute(pool)
    .await?;

    sqlx::query(&format!(
        "CREATE INDEX IF NOT EXISTS idx_member_monthly_stats_member_id ON {} ({})",
        constants::TABLE_MEMBER_MONTHLY_STATS, constants::COLUMN_MEMBER_ID
    ))
    .execute(pool)
    .await?;

    debug!("Checked or created indexes.");
    info!("Database '{}' initialization complete.", db_file);

    Ok(())
}

/// 指定された月のメンバーの累計通話時間を更新または挿入します。
/// 更新後の total_duration を返します。
#[allow(dead_code)]
pub async fn update_member_monthly_stats(
    month_key: &str,
    member_id: i64,
    duration: i64,
) -> Result<i64, sqlx::Error> {
    let pool = get_pool();

    let _ = sqlx::query(&format!(
        "INSERT INTO {} ({}, {}, {})
         VALUES (?, ?, ?)
         ON CONFLICT({}, {}) DO UPDATE SET
         {} = {} + excluded.{}",
        constants::TABLE_MEMBER_MONTHLY_STATS,
        constants::COLUMN_MONTH_KEY,
        constants::COLUMN_MEMBER_ID,
        constants::COLUMN_TOTAL_DURATION,
        constants::COLUMN_MONTH_KEY,
        constants::COLUMN_MEMBER_ID,
        constants::COLUMN_TOTAL_DURATION,
        constants::COLUMN_TOTAL_DURATION,
        constants::COLUMN_TOTAL_DURATION
    ))
    .bind(month_key)
    .bind(member_id)
    .bind(duration)
    .execute(pool)
    .await?;

    let row: Option<SqliteRow> = sqlx::query(&format!(
        "SELECT {} FROM {} WHERE {} = ? AND {} = ?",
        constants::COLUMN_TOTAL_DURATION,
        constants::TABLE_MEMBER_MONTHLY_STATS,
        constants::COLUMN_MONTH_KEY,
        constants::COLUMN_MEMBER_ID
    ))
    .bind(month_key)
    .bind(member_id)
    .fetch_optional(pool)
    .await?;

    let updated_total = row
        .map(|r| r.try_get::<i64, _>(constants::COLUMN_TOTAL_DURATION))
        .transpose()?
        .unwrap_or(constants::DEFAULT_TOTAL_DURATION);

    info!(
        "Updated monthly stats for member {} (Month: {}, Duration: {}). New total: {}",
        member_id, month_key, duration, updated_total
    );

    Ok(updated_total)
}

/// 通話セッションの情報をデータベースに記録します。
pub async fn record_voice_session_to_db(
    session_start: &str,
    session_duration: i64,
    participants: &[i64],
) -> Result<i64, sqlx::Error> {
    let pool = get_pool();
    let mut tx = pool.begin().await?;

    let month_key = &session_start[..7]; // "YYYY-MM"
    let start_time_iso = session_start;

    let result = sqlx::query(&format!(
        "INSERT INTO {} ({}, {}, duration)
         VALUES (?, ?, ?)",
        constants::TABLE_SESSIONS,
        constants::COLUMN_MONTH_KEY,
        constants::COLUMN_START_TIME
    ))
    .bind(month_key)
    .bind(start_time_iso)
    .bind(session_duration)
    .execute(&mut *tx)
    .await?;

    let session_id = result.last_insert_rowid();
    info!(
        "Recorded new session. Session ID: {}, Start time: {}, Duration: {}",
        session_id, start_time_iso, session_duration
    );

    if !participants.is_empty() {
        for &p in participants {
            sqlx::query(&format!(
                "INSERT INTO {} ({}, {}) VALUES (?, ?)",
                constants::TABLE_SESSION_PARTICIPANTS,
                constants::COLUMN_SESSION_ID,
                constants::COLUMN_MEMBER_ID
            ))
            .bind(session_id)
            .bind(p)
            .execute(&mut *tx)
            .await?;
        }
        debug!("Recorded participants {:?} for session {}.", participants, session_id);
    }

    tx.commit().await?;
    debug!("Committed database changes.");

    Ok(session_id)
}

/// ギルド設定を取得する
pub async fn get_guild_settings(guild_id: u64) -> Result<SqliteRow, sqlx::Error> {
    let pool = get_pool();
    let row = sqlx::query(&format!(
        "SELECT * FROM {} WHERE {} = ?",
        constants::TABLE_SETTINGS, constants::COLUMN_GUILD_ID
    ))
    .bind(guild_id.to_string())
    .fetch_optional(pool)
    .await?;

    match row {
        Some(r) => Ok(r),
        None => {
            // デフォルト値を挿入して返す
            sqlx::query(&format!(
                "INSERT INTO {} ({}, {}, {}) VALUES (?, ?, ?)",
                constants::TABLE_SETTINGS,
                constants::COLUMN_GUILD_ID,
                constants::COLUMN_LONELY_TIMEOUT_MINUTES,
                constants::COLUMN_REACTION_WAIT_MINUTES
            ))
            .bind(guild_id.to_string())
            .bind(constants::DEFAULT_LONELY_TIMEOUT_MINUTES)
            .bind(constants::DEFAULT_REACTION_WAIT_MINUTES)
            .execute(pool)
            .await?;

            let row = sqlx::query(&format!(
                "SELECT * FROM {} WHERE {} = ?",
                constants::TABLE_SETTINGS, constants::COLUMN_GUILD_ID
            ))
            .bind(guild_id.to_string())
            .fetch_one(pool)
            .await?;
            Ok(row)
        }
    }
}

/// ギルド設定を更新または挿入する (UPSERT)
#[allow(dead_code)]
pub async fn update_guild_settings(
    guild_id: u64,
    lonely_timeout_minutes: Option<i64>,
    reaction_wait_minutes: Option<i64>,
) -> Result<(), sqlx::Error> {
    let pool = get_pool();

    // 現在の設定を取得
    let settings = get_guild_settings(guild_id).await?;
    let current_lonely: i64 = settings
        .try_get::<i64, _>(constants::COLUMN_LONELY_TIMEOUT_MINUTES)
        .unwrap_or(constants::DEFAULT_LONELY_TIMEOUT_MINUTES);
    let current_reaction: i64 = settings
        .try_get::<i64, _>(constants::COLUMN_REACTION_WAIT_MINUTES)
        .unwrap_or(constants::DEFAULT_REACTION_WAIT_MINUTES);

    let lonely = lonely_timeout_minutes.unwrap_or(current_lonely);
    let reaction = reaction_wait_minutes.unwrap_or(current_reaction);

    sqlx::query(&format!(
        "INSERT INTO {} ({}, {}, {}) VALUES (?, ?, ?)
         ON CONFLICT({}) DO UPDATE SET
         {} = ?, {} = ?",
        constants::TABLE_SETTINGS,
        constants::COLUMN_GUILD_ID,
        constants::COLUMN_LONELY_TIMEOUT_MINUTES,
        constants::COLUMN_REACTION_WAIT_MINUTES,
        constants::COLUMN_GUILD_ID,
        constants::COLUMN_LONELY_TIMEOUT_MINUTES,
        constants::COLUMN_REACTION_WAIT_MINUTES
    ))
    .bind(guild_id.to_string())
    .bind(lonely)
    .bind(reaction)
    .bind(lonely)
    .bind(reaction)
    .execute(pool)
    .await?;

    info!("Settings updated for guild {}.", guild_id);
    Ok(())
}

/// 指定されたメンバーの総通話時間をデータベースから取得します。
#[allow(dead_code)]
pub async fn get_total_call_time(member_id: i64) -> Result<i64, sqlx::Error> {
    let pool = get_pool();
    let row: Option<(Option<i64>,)> = sqlx::query_as(&format!(
        "SELECT SUM({}) as total
         FROM {}
         WHERE {} = ?",
        constants::COLUMN_TOTAL_DURATION,
        constants::TABLE_MEMBER_MONTHLY_STATS,
        constants::COLUMN_MEMBER_ID
    ))
    .bind(member_id)
    .fetch_optional(pool)
    .await?;

    let total = row
        .and_then(|r| r.0)
        .unwrap_or(constants::DEFAULT_TOTAL_DURATION);
    debug!("Total call time for member {}: {}", member_id, total);
    Ok(total)
}

#[derive(Debug, Clone)]
pub struct SessionWithParticipants {
    pub id: i64,
    pub start_time: String,
    pub duration: i64,
    #[allow(dead_code)]
    pub participants: Vec<i64>,
}

/// 指定された月の全セッションと参加者を取得します。
pub async fn get_monthly_voice_sessions(
    month_key: &str,
) -> Result<Vec<SessionWithParticipants>, sqlx::Error> {
    let pool = get_pool();

    let sessions_data: Vec<(i64, String, i64)> = sqlx::query_as(
        &format!(
            "SELECT id, {}, duration FROM {} WHERE {} = ?",
            constants::COLUMN_START_TIME,
            constants::TABLE_SESSIONS,
            constants::COLUMN_MONTH_KEY
        ),
    )
    .bind(month_key)
    .fetch_all(pool)
    .await?;

    debug!("Found {} sessions for month {}", sessions_data.len(), month_key);

    let session_ids: Vec<i64> = sessions_data.iter().map(|s| s.0).collect();

    let session_participants_map = if !session_ids.is_empty() {
        get_participants_by_session_ids_inner(&session_ids).await
    } else {
        HashMap::new()
    };

    let mut sessions = Vec::new();
    for (id, start_time, duration) in sessions_data {
        sessions.push(SessionWithParticipants {
            id,
            start_time,
            duration,
            participants: session_participants_map
                .get(&id)
                .cloned()
                .unwrap_or_default(),
        });
    }

    debug!(
        "Prepared {} sessions with participants for month {}",
        sessions.len(),
        month_key
    );
    Ok(sessions)
}

/// 指定されたセッションIDリストに含まれるセッションの参加者を取得し、セッションIDごとにグループ化して返します。
pub async fn get_participants_by_session_ids(session_ids: &[i64]) -> HashMap<i64, Vec<i64>> {
    get_participants_by_session_ids_inner(session_ids).await
}

/// 指定されたセッションIDリストに含まれるセッションの参加者を取得し、セッションIDごとにグループ化して返します。
#[allow(dead_code)]
pub(crate) async fn get_participants_by_session_ids_inner(session_ids: &[i64]) -> HashMap<i64, Vec<i64>> {
    if session_ids.is_empty() {
        return HashMap::new();
    }

    let pool = get_pool();
    let placeholders: String = session_ids
        .iter()
        .map(|_| "?".to_string())
        .collect::<Vec<_>>()
        .join(",");

    let sql = format!(
        "SELECT {}, {} FROM {} WHERE {} IN ({})",
        constants::COLUMN_SESSION_ID,
        constants::COLUMN_MEMBER_ID,
        constants::TABLE_SESSION_PARTICIPANTS,
        constants::COLUMN_SESSION_ID,
        placeholders
    );
    let mut query = sqlx::query_as::<_, (i64, i64)>(&sql);
    for id in session_ids {
        query = query.bind(*id);
    }
    let rows: Vec<(i64, i64)> = query.fetch_all(pool).await.unwrap_or_default();

    let mut map: HashMap<i64, Vec<i64>> = HashMap::new();
    for (session_id, member_id) in rows {
        map.entry(session_id).or_default().push(member_id);
    }
    map
}

/// 指定された月のメンバー別累計通話時間を取得します。
pub async fn get_monthly_member_stats(
    month_key: &str,
) -> Result<HashMap<i64, i64>, sqlx::Error> {
    let pool = get_pool();
    let rows: Vec<(i64, i64)> = sqlx::query_as(&format!(
        "SELECT {}, {} FROM {}
         WHERE {} = ?",
        constants::COLUMN_MEMBER_ID,
        constants::COLUMN_TOTAL_DURATION,
        constants::TABLE_MEMBER_MONTHLY_STATS,
        constants::COLUMN_MONTH_KEY
    ))
    .bind(month_key)
    .fetch_all(pool)
    .await?;

    let member_stats: HashMap<i64, i64> = rows.into_iter().collect();
    debug!(
        "Found stats for {} members for month {}",
        member_stats.len(),
        month_key
    );
    Ok(member_stats)
}

/// 指定された年度の全セッションと参加者を取得します。
#[allow(dead_code)]
pub async fn get_annual_voice_sessions(
    year: &str,
) -> Result<Vec<SessionWithParticipants>, sqlx::Error> {
    let pool = get_pool();

    let sessions_data: Vec<(i64, String, i64)> = sqlx::query_as(
        &format!(
            "SELECT id, {}, duration FROM {} WHERE strftime('%Y', {}) = ?",
            constants::COLUMN_START_TIME,
            constants::TABLE_SESSIONS,
            constants::COLUMN_START_TIME
        ),
    )
    .bind(year)
    .fetch_all(pool)
    .await?;

    debug!("Found {} sessions for year {}", sessions_data.len(), year);

    let session_ids: Vec<i64> = sessions_data.iter().map(|s| s.0).collect();

    let session_participants_map = if !session_ids.is_empty() {
        get_participants_by_session_ids_inner(&session_ids).await
    } else {
        HashMap::new()
    };

    let mut sessions = Vec::new();
    for (id, start_time, duration) in sessions_data {
        sessions.push(SessionWithParticipants {
            id,
            start_time,
            duration,
            participants: session_participants_map
                .get(&id)
                .cloned()
                .unwrap_or_default(),
        });
    }

    Ok(sessions)
}

/// 指定された年度のメンバー別累計通話時間を取得します。
#[allow(dead_code)]
pub async fn get_annual_member_total_stats(
    year: &str,
) -> Result<HashMap<i64, i64>, sqlx::Error> {
    let pool = get_pool();
    let rows: Vec<(i64, i64)> = sqlx::query_as(&format!(
        "SELECT {}, SUM({}) as total_duration
         FROM {}
         WHERE substr({}, 1, 4) = ?
         GROUP BY {}",
        constants::COLUMN_MEMBER_ID,
        constants::COLUMN_TOTAL_DURATION,
        constants::TABLE_MEMBER_MONTHLY_STATS,
        constants::COLUMN_MONTH_KEY,
        constants::COLUMN_MEMBER_ID
    ))
    .bind(year)
    .fetch_all(pool)
    .await?;

    let members_total: HashMap<i64, i64> = rows.into_iter().collect();
    debug!(
        "Found stats for {} members for year {}",
        members_total.len(),
        year
    );
    Ok(members_total)
}

/// 指定されたメンバーIDリストに含まれるメンバーの総通話時間を取得します。
#[allow(dead_code)]
pub async fn get_total_call_time_for_guild_members(
    member_ids: &[i64],
) -> Result<HashMap<i64, i64>, sqlx::Error> {
    if member_ids.is_empty() {
        return Ok(HashMap::new());
    }

    let pool = get_pool();
    let placeholders: String = member_ids
        .iter()
        .map(|_| "?".to_string())
        .collect::<Vec<_>>()
        .join(",");

    let sql = format!(
        "SELECT {}, SUM({}) as total
         FROM {}
         WHERE {} IN ({})
         GROUP BY {}",
        constants::COLUMN_MEMBER_ID,
        constants::COLUMN_TOTAL_DURATION,
        constants::TABLE_MEMBER_MONTHLY_STATS,
        constants::COLUMN_MEMBER_ID,
        placeholders,
        constants::COLUMN_MEMBER_ID
    );
    let mut query = sqlx::query_as::<_, (i64, i64)>(&sql);
    for id in member_ids {
        query = query.bind(*id);
    }
    let rows: Vec<(i64, i64)> = query.fetch_all(pool).await?;

    let mut member_call_times: HashMap<i64, i64> = rows.into_iter().collect();

    for &member_id in member_ids {
        member_call_times.entry(member_id).or_insert(constants::DEFAULT_TOTAL_DURATION);
    }

    debug!(
        "Fetched total call times for {} members.",
        member_call_times.len()
    );
    Ok(member_call_times)
}

/// 指定されたユーザーのミュート回数をインクリメントし、ミュートイベントを記録します。
pub async fn increment_mute_count(user_id: i64) -> Result<(), sqlx::Error> {
    let pool = get_pool();
    let mut tx = pool.begin().await?;

    sqlx::query(&format!(
        "INSERT INTO {} ({}, {}) VALUES (?, 1)
         ON CONFLICT({}) DO UPDATE SET
         {} = {} + 1",
        constants::TABLE_USER_MUTE_STATS,
        constants::COLUMN_MEMBER_ID,
        constants::COLUMN_MUTE_COUNT,
        constants::COLUMN_MEMBER_ID,
        constants::COLUMN_MUTE_COUNT,
        constants::COLUMN_MUTE_COUNT
    ))
    .bind(user_id)
    .execute(&mut *tx)
    .await?;

    let timestamp = chrono::Utc::now().to_rfc3339();
    sqlx::query("INSERT INTO mute_events (user_id, timestamp) VALUES (?, ?)")
        .bind(user_id)
        .bind(timestamp)
        .execute(&mut *tx)
        .await?;

    tx.commit().await?;
    info!("Incremented mute count and recorded event for user {}.", user_id);
    Ok(())
}

/// 指定されたユーザーのミュート回数を取得します。
#[allow(dead_code)]
pub async fn get_mute_count(user_id: i64) -> Result<i64, sqlx::Error> {
    let pool = get_pool();
    let row: Option<(i64,)> = sqlx::query_as(&format!(
        "SELECT {} FROM {} WHERE {} = ?",
        constants::COLUMN_MUTE_COUNT,
        constants::TABLE_USER_MUTE_STATS,
        constants::COLUMN_MEMBER_ID
    ))
    .bind(user_id)
    .fetch_optional(pool)
    .await?;

    let count = row.map(|r| r.0).unwrap_or(0);
    info!("Fetched mute count for user {}: {}", user_id, count);
    Ok(count)
}

/// 指定された月のメンバー別ミュート回数を取得する。
pub async fn get_monthly_mute_counts(month_key: &str) -> Result<Vec<(i64, i64)>, sqlx::Error> {
    let pool = get_pool();
    let rows: Vec<(i64, i64)> = sqlx::query_as(
        "SELECT user_id, COUNT(*)
         FROM mute_events
         WHERE STRFTIME('%Y-%m', timestamp) = ?
         GROUP BY user_id
         ORDER BY COUNT(*) DESC",
    )
    .bind(month_key)
    .fetch_all(pool)
    .await?;
    Ok(rows)
}

/// 全メンバーの累計ミュート回数を取得する。
#[allow(dead_code)]
pub async fn get_total_mute_counts() -> Result<Vec<(i64, i64)>, sqlx::Error> {
    let pool = get_pool();
    let rows: Vec<(i64, i64)> = sqlx::query_as(&format!(
        "SELECT {}, {} FROM {}
         ORDER BY {} DESC",
        constants::COLUMN_MEMBER_ID,
        constants::COLUMN_MUTE_COUNT,
        constants::TABLE_USER_MUTE_STATS,
        constants::COLUMN_MUTE_COUNT
    ))
    .fetch_all(pool)
    .await?;
    info!("Fetched total mute counts for {} users.", rows.len());
    Ok(rows)
}

/// 現在寝落ちミュート状態のメンバーとしてデータベースに記録します。
pub async fn add_active_muted_member(member_id: i64) -> Result<(), sqlx::Error> {
    let pool = get_pool();
    let timestamp = chrono::Utc::now().to_rfc3339();
    sqlx::query(
        "INSERT OR REPLACE INTO active_muted_members (member_id, muted_at) VALUES (?, ?)",
    )
    .bind(member_id)
    .bind(timestamp)
    .execute(pool)
    .await?;
    debug!("Added member {} to active_muted_members in DB.", member_id);
    Ok(())
}

/// 寝落ちミュート状態から解除されたメンバーをデータベースから削除します。
pub async fn remove_active_muted_member(member_id: i64) -> Result<(), sqlx::Error> {
    let pool = get_pool();
    sqlx::query(
        "DELETE FROM active_muted_members WHERE member_id = ?",
    )
    .bind(member_id)
    .execute(pool)
    .await?;
    debug!("Removed member {} from active_muted_members in DB.", member_id);
    Ok(())
}

/// 現在寝落ちミュート状態として記録されているすべてのメンバーIDを取得します。
pub async fn get_all_active_muted_members() -> Result<Vec<i64>, sqlx::Error> {
    let pool = get_pool();
    let rows: Vec<(i64,)> = sqlx::query_as("SELECT member_id FROM active_muted_members")
        .fetch_all(pool)
        .await?;
    Ok(rows.into_iter().map(|r| r.0).collect())
}