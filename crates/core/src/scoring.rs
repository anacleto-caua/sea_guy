//! Ranks search results against the user's quality profile.

use serde::{Deserialize, Serialize};

use crate::indexers::SearchResult;
use crate::parser::VideoCodec;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Profile {
    /// Vertical resolution to aim for, e.g. 1080.
    pub resolution: u32,
    pub prefer_dual_audio: bool,
    pub prefer_hevc: bool,
    /// Case-insensitive release group names.
    pub preferred_groups: Vec<String>,
    pub blocked_groups: Vec<String>,
    pub min_seeders: u32,
    /// Hide releases bigger than this (GiB); None = no cap.
    pub max_size_gb: Option<f32>,
}

impl Default for Profile {
    fn default() -> Self {
        Self {
            resolution: 1080,
            prefer_dual_audio: false,
            prefer_hevc: false,
            preferred_groups: Vec::new(),
            blocked_groups: Vec::new(),
            min_seeders: 1,
            max_size_gb: None,
        }
    }
}

impl Profile {
    /// Defaults for movies: 1080p, and no 60 GB remuxes.
    pub fn movies() -> Self {
        Self { max_size_gb: Some(15.0), ..Self::default() }
    }
}

/// `None` = filtered out (blocked group).
pub fn score(r: &SearchResult, p: &Profile) -> Option<i32> {
    let rel = &r.release;
    let group = rel.group.as_deref().unwrap_or("");
    let in_list = |list: &[String]| list.iter().any(|g| g.eq_ignore_ascii_case(group));

    if !group.is_empty() && in_list(&p.blocked_groups) {
        return None;
    }
    if let (Some(max), Some(size)) = (p.max_size_gb, r.size_bytes) {
        if size as f64 > f64::from(max) * 1024.0 * 1024.0 * 1024.0 {
            return None;
        }
    }

    let mut s = 0;
    if let Some(res) = rel.resolution {
        s += match res.cmp(&p.resolution) {
            std::cmp::Ordering::Equal => 30,
            std::cmp::Ordering::Greater => 10,
            std::cmp::Ordering::Less => -15,
        };
    }
    // Must outweigh the seeder bonus (~35 at 1000 seeders): explicit taste beats popularity.
    if !group.is_empty() && in_list(&p.preferred_groups) {
        s += 60;
    }
    if p.prefer_dual_audio && rel.dual_audio {
        s += 20;
    }
    if p.prefer_hevc && rel.video_codec == Some(VideoCodec::Hevc) {
        s += 10;
    }
    let seeders = r.seeders.unwrap_or(0);
    if seeders < p.min_seeders {
        s -= 50;
    }
    s += ((seeders as f32 + 1.0).ln() * 5.0) as i32;
    Some(s)
}
