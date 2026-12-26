use crate::constants;
use tracing::debug;

#[allow(dead_code)]
pub struct WebhookLog {
    pub webhook_url: Option<String>,
}

#[allow(dead_code)]
impl WebhookLog {
    pub fn new() -> Self {
        let webhook_url = std::env::var("DISCORD_WEBHOOK_URL").ok();
        Self { webhook_url }
    }

    pub async fn send_log(&self, _ctx: &serenity::prelude::Context, level: &str, message: &str) {
        let _color = match level {
            "ERROR" => constants::EMBED_COLOR_ERROR,
            "WARNING" => constants::EMBED_COLOR_WARNING,
            _ => constants::EMBED_COLOR_INFO,
        };

        let title = match level {
            "ERROR" => "🚨 エラー発生！ 🚨",
            "WARNING" => "⚠️ 警告！ ⚠️",
            _ => "ℹ️ 情報 ℹ️",
        };

        if let Some(url) = &self.webhook_url {
            debug!("Webhook log to {}: {} {}", url, title, message);
        } else {
            debug!("{} {} (no webhook URL)", title, message);
        }
    }
}
