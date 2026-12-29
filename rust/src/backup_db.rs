use crate::constants::{BACKUP_FILE_PREFIX, BACKUP_SUBPATH, DB_FILE_EXTENSION, DB_FILE_NAME, NUM_BACKUP_FILES_TO_KEEP};
use crate::db::get_pool;
use std::fs;
use std::path::Path;
use sqlx;
use tracing::{error, info, warn};

/// データベースのバックアップを作成し、古いバックアップファイルを削除します。
/// ホームディレクトリ以下の ~/backups/discord_bot_db/ に保存します。
/// 通話アイドル時のみ呼び出すことを前提としています。
pub async fn backup_database() -> Result<(), String> {
    info!("Starting database backup.");

    // ホームディレクトリを取得
    let home = std::env::var("HOME").map_err(|e| format!("Failed to get HOME env var: {}", e))?;
    let backup_root = format!("{}/{}", home, BACKUP_SUBPATH);

    // バックアップディレクトリを作成
    if !Path::new(&backup_root).exists() {
        if let Err(e) = fs::create_dir_all(&backup_root) {
            error!("Failed to create backup directory '{}': {}", backup_root, e);
            return Err(format!("Failed to create backup directory: {}", e));
        }
        info!("Created backup directory '{}'.", backup_root);
    }

    // WALチェックポイントを実行して、WALファイルの変更をメインDBに反映
    // これにより、ファイルコピー時の整合性を高める
    match sqlx::query("PRAGMA wal_checkpoint(TRUNCATE)").execute(get_pool()).await {
        Ok(_) => info!("WAL checkpoint completed."),
        Err(e) => warn!("WAL checkpoint failed (non-critical): {}", e),
    }

    // タイムスタンプ付きバックアップファイル名を生成
    let timestamp = chrono::Utc::now().format("%Y%m%d%H%M%S").to_string();
    let backup_file = format!(
        "{}/{}{}{}",
        backup_root, BACKUP_FILE_PREFIX, timestamp, DB_FILE_EXTENSION
    );
    let temp_file = format!("{}.tmp", backup_file);
    info!("Backup file name: {}", backup_file);

    // データベースファイルを一時ファイルにコピー
    match fs::copy(DB_FILE_NAME, &temp_file) {
        Ok(_) => {
            info!("Database backup copied to temp file: {}", temp_file);
        }
        Err(e) => {
            error!("Failed to copy database file: {}", e);
            return Err(format!("Failed to copy database file: {}", e));
        }
    }

    // アトミックに最終パスへリネーム（部分的なファイルが残らないように）
    if let Err(e) = fs::rename(&temp_file, &backup_file) {
        error!("Failed to rename temp backup file: {}", e);
        // 一時ファイルを削除してクリーンアップ
        let _ = fs::remove_file(&temp_file);
        return Err(format!("Failed to rename temp backup file: {}", e));
    }
    info!("Database backup completed: {}", backup_file);

    // 古いバックアップファイルを削除
    info!("Starting deletion of old backup files.");

    let mut backup_files: Vec<_> = match fs::read_dir(&backup_root) {
        Ok(entries) => entries
            .filter_map(|e| e.ok())
            .filter(|e| {
                let name = e.file_name();
                let name_str = name.to_string_lossy();
                name_str.starts_with(BACKUP_FILE_PREFIX) && name_str.ends_with(DB_FILE_EXTENSION)
            })
            .collect(),
        Err(e) => {
            error!("Failed to read backup directory: {}", e);
            return Err(format!("Failed to read backup directory: {}", e));
        }
    };

    // 最終更新時間でソート
    backup_files.sort_by_key(|e| {
        e.metadata()
            .and_then(|m| m.modified())
            .unwrap_or(std::time::SystemTime::UNIX_EPOCH)
    });

    info!("Found {} backup files.", backup_files.len());

    // 最新の NUM_BACKUP_FILES_TO_KEEP 個以外を削除
    if backup_files.len() > NUM_BACKUP_FILES_TO_KEEP {
        let old_files_count = backup_files.len() - NUM_BACKUP_FILES_TO_KEEP;
        info!(
            "Found {} old files exceeding the retention count ({}).",
            old_files_count, NUM_BACKUP_FILES_TO_KEEP
        );

        for entry in backup_files.iter().take(old_files_count) {
            let path = entry.path();
            if let Err(e) = fs::remove_file(&path) {
                error!("Failed to delete old backup file {:?}: {}", path, e);
            } else {
                info!("Deleted old backup file: {:?}", path);
            }
        }
    } else {
        info!("No old files exceeding the retention count were found.");
    }

    info!("Database backup process finished.");
    Ok(())
}