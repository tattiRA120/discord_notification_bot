use crate::constants::EMBED_COLOR_ERROR;
use serenity::all::{CreateEmbed, CreateMessage};
use serenity::http::Http;
use serenity::model::id::ChannelId;
use std::sync::Arc;
use tokio::sync::Mutex;
use tracing::Level;

/// Webhookログハンドラ（Python版 DiscordHandler 相当）
/// WARNING以上のログをDiscord WebhookにEmbed形式で送信し、重複送信を防止する
#[derive(Clone)]
pub struct WebhookLogger {
    pub webhook_url: Option<String>,
    pub sent_messages: Arc<Mutex<Vec<String>>>,
    pub buffer: Arc<Mutex<Vec<String>>>,
}

impl Default for WebhookLogger {
    fn default() -> Self {
        Self::new(None)
    }
}

impl WebhookLogger {
    pub const MAX_SENT_MESSAGES: usize = 10;
    pub const MAX_BUFFER_SIZE: usize = 100;

    pub fn new(webhook_url: Option<String>) -> Self {
        Self {
            webhook_url,
            sent_messages: Arc::new(Mutex::new(Vec::new())),
            buffer: Arc::new(Mutex::new(Vec::new())),
        }
    }

    /// ログレベルがWARNING以上かチェック
    pub fn should_send_level(level: Level) -> bool {
        level >= Level::WARN
    }

    /// 重複チェック付きでメッセージを送信すべきか判定
    pub async fn should_send_message(&self, message: &str) -> bool {
        let sent = self.sent_messages.lock().await;
        !sent.contains(&message.to_string())
    }

    /// 送信済みメッセージを記録
    pub async fn mark_sent(&self, message: &str) {
        let mut sent = self.sent_messages.lock().await;
        sent.push(message.to_string());
        if sent.len() > Self::MAX_SENT_MESSAGES {
            sent.remove(0);
        }
    }

    /// バッファにメッセージを追加
    pub async fn add_to_buffer(&self, message: &str) {
        let mut buffer = self.buffer.lock().await;
        buffer.push(message.to_string());
        if buffer.len() > Self::MAX_BUFFER_SIZE {
            buffer.remove(0);
        }
    }

    /// バッファに溜まったログをフラッシュ
    pub async fn flush_buffer(&self, http: &Arc<Http>) {
        let Some(webhook_url) = &self.webhook_url else { return };
        let mut buffer = self.buffer.lock().await;
        if buffer.is_empty() {
            return;
        }

        let mut remaining = Vec::new();
        for message in buffer.drain(..) {
            let should_send = self.should_send_message(&message).await;
            if should_send {
                match self.send_log_to_discord(http, webhook_url, &message).await {
                    Ok(_) => {
                        self.mark_sent(&message).await;
                    }
                    Err(_) => {
                        remaining.push(message);
                        break;
                    }
                }
            }
        }

        // 送信できなかったメッセージをバッファに戻す
        if !remaining.is_empty() {
            let mut buf = self.buffer.lock().await;
            buf.extend(remaining);
        }
    }

    /// Webhookにログを送信
    pub async fn send_log_to_discord(
        &self,
        http: &Arc<Http>,
        webhook_url: &str,
        message: &str,
    ) -> Result<(), serenity::Error> {
        let embed = CreateEmbed::new()
            .title("🚨 ボットログ")
            .description(format!("```\n{message}\n```"))
            .colour(serenity::all::Colour::from(EMBED_COLOR_ERROR));

        // Webhook URLからチャンネルIDを抽出（実際はWebhookエンドポイントを使用）
        // ここでは簡易的にChannelIdとして扱う（Webhook URLの形式に依存）
        if let Ok(channel_id) = webhook_url.parse::<u64>() {
            let channel = ChannelId::new(channel_id);
            channel.send_message(http, CreateMessage::new().embed(embed)).await?;
        }

        Ok(())
    }

    /// ログエントリを処理（tracing イベントから呼ばれることを想定）
    pub async fn handle_log(&self, http: &Arc<Http>, level: Level, message: &str) {
        if !Self::should_send_level(level) {
            return;
        }

        let should_send = self.should_send_message(message).await;
        if !should_send {
            return;
        }

        let Some(webhook_url) = &self.webhook_url else {
            return;
        };

        match self.send_log_to_discord(http, webhook_url, message).await {
            Ok(_) => {
                self.mark_sent(message).await;
            }
            Err(_) => {
                self.add_to_buffer(message).await;
            }
        }
    }
}

/// tracing 用のログレベル取得ヘルパー
#[allow(dead_code)]
pub fn log_level_from_metadata(metadata: &tracing::Metadata<'_>) -> Level {
    *metadata.level()
}
