//! Shared HTTP client: per-host rate limiting + SQLite response cache, so
//! sources like nyaa are never hammered. Requests abort on shutdown.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use sqlx::SqlitePool;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

pub struct Http {
    client: reqwest::Client,
    db: SqlitePool,
    next_slot: Mutex<HashMap<&'static str, Instant>>,
    shutdown: CancellationToken,
}

impl Http {
    pub fn new(db: SqlitePool, shutdown: CancellationToken) -> Result<Self> {
        let client = reqwest::Client::builder()
            .user_agent(concat!("sea_guy/", env!("CARGO_PKG_VERSION")))
            .timeout(Duration::from_secs(20))
            .build()?;
        Ok(Self { client, db, next_slot: Mutex::new(HashMap::new()), shutdown })
    }

    /// GET `url` as text. Served from cache if younger than `ttl`; otherwise
    /// waits until `bucket` is allowed another request (`min_interval` apart).
    pub async fn get_cached(&self, bucket: &'static str, min_interval: Duration, url: &str, ttl: Duration) -> Result<String> {
        let now = chrono::Utc::now().timestamp();
        let cached: Option<(String, i64)> = sqlx::query_as("SELECT body, fetched_at FROM http_cache WHERE url = ?")
            .bind(url)
            .fetch_optional(&self.db)
            .await?;
        if let Some((body, at)) = cached {
            if now - at < ttl.as_secs() as i64 {
                return Ok(body);
            }
        }

        let wait = {
            let mut slots = self.next_slot.lock().await;
            let t = Instant::now();
            let slot = slots.get(bucket).copied().filter(|s| *s > t).unwrap_or(t);
            slots.insert(bucket, slot + min_interval);
            slot - t
        };

        let fetch = async {
            tokio::time::sleep(wait).await;
            let resp = self.client.get(url).send().await?;
            let status = resp.status();
            if !status.is_success() {
                bail!("{bucket}: HTTP {status}");
            }
            Ok(resp.text().await?)
        };
        let body = tokio::select! {
            r = fetch => r?,
            _ = self.shutdown.cancelled() => bail!("shutting down"),
        };

        sqlx::query("INSERT OR REPLACE INTO http_cache (url, body, fetched_at) VALUES (?, ?, ?)")
            .bind(url)
            .bind(&body)
            .bind(now)
            .execute(&self.db)
            .await?;
        Ok(body)
    }
}
