use crate::constants::{BACKUP_DIR_NAME, BACKUP_FILE_PREFIX, DB_FILE_EXTENSION, DB_FILE_NAME, NUM_BACKUP_FILES_TO_KEEP};
use std::fs;
use std::path::Path;
use tracing::{error, info};

/// データベースのバックアップを作成し、古いバックアップファイルを削除します。
/// Python版 backup_db.py に相当。
#[allow(dead_code)]
pub fn backup_database() {
    info!("Starting database backup.");

    // バックアップディレクトリを作成
    if !Path::new(BACKUP_DIR_NAME).exists() {
        if let Err(e) = fs::create_dir_all(BACKUP_DIR_NAME) {
            error!("Failed to create backup directory '{}': {}", BACKUP_DIR_NAME, e);
            return;
        }
        info!("Created backup directory '{}'.", BACKUP_DIR_NAME);
    }

    // タイムスタンプ付きバックアップファイル名を生成
    let timestamp = chrono::Utc::now().format("%Y%m%d%H%M%S").to_string();
    let backup_file = format!(
        "{}/{}{}{}",
        BACKUP_DIR_NAME, BACKUP_FILE_PREFIX, timestamp, DB_FILE_EXTENSION
    );
    info!("Backup file name: {}", backup_file);

    // データベースファイルをコピー
    match fs::copy(DB_FILE_NAME, &backup_file) {
        Ok(_) => {
            info!("Database backup completed: {}", backup_file);
        }
        Err(e) => {
            error!("Failed to copy database file: {}", e);
            return;
        }
    }

    // 古いバックアップファイルを削除
    info!("Starting deletion of old backup files.");

    let mut backup_files: Vec<_> = match fs::read_dir(BACKUP_DIR_NAME) {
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
            return;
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
}