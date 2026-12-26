use crate::constants;
use serenity::all::{Colour, Http};
use serenity::prelude::*;
use tracing::{debug, error, info, warn};

pub struct WebhookLog {
    pub webhook_url: Option<String>,
}

impl WebhookLog {
    pub fn new() -> Self {
        let webhook_url = std::env::var("DISCORD_WEBHOOK_URL").ok();
        Self { webhook_url }
    }

    pub async fn send_log(&self, ctx: &Context, level: &str, message: &str) {
        let Some(url) = &self.webhook_url else { return };

        let color = match level {
            "ERROR" => constants::EMBED_COLOR_ERROR,
            "WARNING" => constants::EMBED_COLOR_WARNING,
            _ => constants::EMBED_COLOR_INFO,
        };

        let title = match level {
            "ERROR" => "🚨 エラー発生！ 🚨",
            "WARNING" => "⚠️ 警告！ ⚠️",
            _ => "ℹ️ 情報 ℹ️",
        };

        let mut embed = serenity::builder::CreateEmbed::new();
        embed.title(title);
        embed.description(format!("```\n{}\n```", message));
        embed.colour(Colour::from(color));

        // webhook_url から Webhook を作成して送信
        match Http::new(url).execute_webhook(url, |w| {
            w.content("").embeds(vec![embed.build()])
        }).await {
            Ok(_) => debug!("Log sent to Discord webhook."),
            Err(e) => error!("Failed to send log to webhook: {}", e),
        }
    }
}
