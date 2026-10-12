//! Shared HTTP client: per-host rate limiting + SQLite response cache, so
//! sources like nyaa are never hammered. Requests abort on shutdown.

use std::collections::HashMap;
use std::time::{Duration, Instant};

use anyhow::{bail, Result};
use sqlx::SqlitePool;
use tokio::sync::Mutex;
use tokio_util::sync::CancellationToken;

/// A non-2xx response. Callers find it in the error chain to react to
/// rate limits (429) and the like.
#[derive(Debug, thiserror::Error)]
#[error("{bucket}: HTTP {status} {detail}")]
pub struct StatusError {
    pub bucket: &'static str,
    pub status: reqwest::StatusCode,
    pub detail: String,
}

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
        self.fetch_cached(bucket, min_interval, url, ttl, |c| c.get(url)).await
    }

    /// GET with an `Authorization: Bearer` token (not part of the cache key).
    pub async fn get_cached_with_bearer(
        &self,
        bucket: &'static str,
        min_interval: Duration,
        url: &str,
        token: &str,
        ttl: Duration,
    ) -> Result<String> {
        self.fetch_cached(bucket, min_interval, url, ttl, |c| c.get(url).bearer_auth(token)).await
    }

    /// POST a JSON body (e.g. GraphQL). Cached by URL + body.
    pub async fn post_json_cached(
        &self,
        bucket: &'static str,
        min_interval: Duration,
        url: &str,
        body: &serde_json::Value,
        ttl: Duration,
    ) -> Result<String> {
        let key = format!("POST {url} {body}");
        self.fetch_cached(bucket, min_interval, &key, ttl, |c| c.post(url).json(body)).await
    }

    /// Cached text request with any request shape (headers, method...).
    /// `cache_key` must not contain secrets you don't want in the local DB.
    pub async fn fetch_cached(
        &self,
        bucket: &'static str,
        min_interval: Duration,
        cache_key: &str,
        ttl: Duration,
        build: impl Fn(&reqwest::Client) -> reqwest::RequestBuilder,
    ) -> Result<String> {
        let now = chrono::Utc::now().timestamp();
        let cached: Option<(String, i64)> = sqlx::query_as("SELECT body, fetched_at FROM http_cache WHERE url = ?")
            .bind(cache_key)
            .fetch_optional(&self.db)
            .await?;
        if let Some((body, at)) = cached {
            if now - at < ttl.as_secs() as i64 {
                return Ok(body);
            }
        }

        let resp = self.send(bucket, min_interval, build).await?;
        let body = tokio::select! {
            r = resp.text() => r?,
            _ = self.shutdown.cancelled() => bail!("shutting down"),
        };

        sqlx::query("INSERT OR REPLACE INTO http_cache (url, body, fetched_at) VALUES (?, ?, ?)")
            .bind(cache_key)
            .bind(&body)
            .bind(now)
            .execute(&self.db)
            .await?;
        Ok(body)
    }

    /// Uncached, rate-limited, cancellable request; errors on non-2xx
    /// (including the response body, which APIs use for the reason).
    pub async fn send(
        &self,
        bucket: &'static str,
        min_interval: Duration,
        build: impl Fn(&reqwest::Client) -> reqwest::RequestBuilder,
    ) -> Result<reqwest::Response> {
        let wait = {
            let mut slots = self.next_slot.lock().await;
            let t = Instant::now();
            let slot = slots.get(bucket).copied().filter(|s| *s > t).unwrap_or(t);
            slots.insert(bucket, slot + min_interval);
            slot - t
        };
        let fetch = async {
            tokio::time::sleep(wait).await;
            let resp = build(&self.client).send().await?;
            let status = resp.status();
            if !status.is_success() {
                let detail = resp.text().await.unwrap_or_default();
                let detail: String = detail.chars().take(200).collect();
                return Err(StatusError { bucket, status, detail }.into());
            }
            Ok(resp)
        };
        tokio::select! {
            r = fetch => r,
            _ = self.shutdown.cancelled() => bail!("shutting down"),
        }
    }
}
