use crate::constants;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::RwLock;
use tracing::{debug, error, info, warn};

// サーバーごとの通知先チャンネルIDを保存する構造体
// キー: guild_id (String), 値: channel_id (u64)
static SERVER_NOTIFICATION_CHANNELS: RwLock<HashMap<String, u64>> = RwLock::new(HashMap::new());

// 通知チャンネル設定を保存するファイルのパス
const CHANNELS_FILE: &str = constants::CHANNELS_FILE_NAME;

#[derive(Debug, Serialize, Deserialize)]
struct ChannelSettings(HashMap<String, u64>);

/// 通知チャンネル設定をファイルに保存する
pub fn save_channels_to_file() {
    info!("Saving notification channel settings to file '{}'.", CHANNELS_FILE);
    let channels = SERVER_NOTIFICATION_CHANNELS
        .read()
        .expect("Failed to read notification channels lock");
    match serde_json::to_string_pretty(&*channels) {
        Ok(json) => {
            if let Err(e) = std::fs::write(CHANNELS_FILE, json) {
                error!(
                    "An error occurred while saving notification channel settings to file '{}': {}",
                    CHANNELS_FILE, e
                );
            } else {
                debug!("Notification channel settings saved successfully.");
            }
        }
        Err(e) => {
            error!(
                "Failed to serialize notification channel settings: {}",
                e
            );
        }
    }
}

/// ファイルから通知チャンネル設定を読み込む
pub fn load_channels_from_file() {
    info!(
        "Loading notification channel settings from file '{}'.",
        CHANNELS_FILE
    );
    if std::path::Path::new(CHANNELS_FILE).exists() {
        match std::fs::read_to_string(CHANNELS_FILE) {
            Ok(content) => {
                let trimmed = content.trim();
                if !trimmed.is_empty() {
                    match serde_json::from_str::<HashMap<String, u64>>(trimmed) {
                        Ok(channels) => {
                            *SERVER_NOTIFICATION_CHANNELS
                                .write()
                                .expect("Failed to write notification channels lock") = channels;
                            debug!(
                                "Loaded notification channel settings from file '{}'.",
                                CHANNELS_FILE
                            );
                        }
                        Err(e) => {
                            error!("Error: Failed to load {}. Invalid JSON format.", CHANNELS_FILE);
                            *SERVER_NOTIFICATION_CHANNELS
                                .write()
                                .expect("Failed to write notification channels lock") =
                                HashMap::new();
                        }
                    }
                } else {
                    *SERVER_NOTIFICATION_CHANNELS
                        .write()
                        .expect("Failed to write notification channels lock") = HashMap::new();
                    debug!(
                        "File '{}' was empty. Loading empty settings.",
                        CHANNELS_FILE
                    );
                }
            }
            Err(e) => {
                error!(
                    "An error occurred while loading notification channel settings from file '{}': {}",
                    CHANNELS_FILE, e
                );
                *SERVER_NOTIFICATION_CHANNELS
                    .write()
                    .expect("Failed to write notification channels lock") = HashMap::new();
            }
        }
    } else {
        *SERVER_NOTIFICATION_CHANNELS
            .write()
            .expect("Failed to write notification channels lock") = HashMap::new();
        info!(
            "Notification channel settings file '{}' not found. Loading empty settings.",
            CHANNELS_FILE
        );
    }

    // JSONに保存されるキーは文字列になるため、読み込み後も辞書のキーを文字列に統一する
    let channels = SERVER_NOTIFICATION_CHANNELS
        .read()
        .expect("Failed to read notification channels lock");
    debug!("Loaded notification channel settings: {:?}", *channels);
}

/// 指定されたギルドの通知チャンネルIDを取得する
pub fn get_notification_channel_id(guild_id: u64) -> Option<u64> {
    let guild_id_str = guild_id.to_string();
    let channels = SERVER_NOTIFICATION_CHANNELS
        .read()
        .expect("Failed to read notification channels lock");
    let channel_id = channels.get(&guild_id_str).copied();
    debug!(
        "Fetched notification channel ID for guild {}: {:?}",
        guild_id, channel_id
    );
    channel_id
}

/// 指定されたギルドの通知チャンネルIDを設定する
pub fn set_notification_channel_id(guild_id: u64, channel_id: u64) {
    let guild_id_str = guild_id.to_string();
    {
        let mut channels = SERVER_NOTIFICATION_CHANNELS
            .write()
            .expect("Failed to write notification channels lock");
        channels.insert(guild_id_str, channel_id);
    }
    info!(
        "Set notification channel ID for guild {} to {}.",
        guild_id, channel_id
    );
    save_channels_to_file();
}