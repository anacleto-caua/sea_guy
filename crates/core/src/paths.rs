use std::path::{Path, PathBuf};

/// Where sea_guy keeps its own state (not the media library).
#[derive(Debug, Clone)]
pub struct AppPaths {
    pub data_dir: PathBuf,
    pub portable: bool,
}

impl AppPaths {
    /// Portable mode if a file named `portable` sits next to the executable:
    /// all state lives in `<exe dir>/data`. Otherwise the OS data dir.
    pub fn detect() -> Self {
        if let Some(exe_dir) = std::env::current_exe().ok().and_then(|p| p.parent().map(Path::to_path_buf)) {
            if exe_dir.join("portable").exists() {
                return Self { data_dir: exe_dir.join("data"), portable: true };
            }
        }
        let data_dir = directories::ProjectDirs::from("", "", "sea_guy")
            .map(|d| d.data_dir().to_path_buf())
            .unwrap_or_else(|| PathBuf::from("data"));
        Self { data_dir, portable: false }
    }

    pub fn at(dir: impl Into<PathBuf>) -> Self {
        Self { data_dir: dir.into(), portable: true }
    }

    pub fn db_file(&self) -> PathBuf {
        self.data_dir.join("sea_guy.db")
    }

    pub fn torrent_state_dir(&self) -> PathBuf {
        self.data_dir.join("torrents")
    }
}
