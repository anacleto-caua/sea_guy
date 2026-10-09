import { invoke } from "@tauri-apps/api/core";

// Mirrors sea_core::Settings (snake_case, serde).
export interface Settings {
  library_dir: string;
  audio_langs: string[];
  sub_langs: string[];
  bind_interface: string | null;
  download_limit: number;
  upload_limit: number;
  seed_ratio: number | null;
  keep_in_tray: boolean;
  tmdb_api_key: string | null;
  profile: Profile;
  auto_import: boolean;
  mpv_path: string | null;
  follow_interval_min: number;
  opensubtitles_api_key: string | null;
  movie_profile: Profile;
  torznab: TorznabIndexer[];
  disabled_indexers: IndexerId[];
}

export type MetaSource = "anilist" | "tmdb";
export type MediaKind = "anime" | "series" | "movie";

export interface MediaSummary {
  id: number;
  kind: MediaKind;
  title: string;
  year: number | null;
  cover_url: string | null;
  format: string | null;
  total_episodes: number | null;
  available: number;
  watched: number;
  matched: boolean;
  followed: boolean;
}

export interface EpisodeRow {
  id: number;
  season: number | null;
  number: number;
  file_path: string | null;
  position_s: number;
  watched: boolean;
}

export interface MediaDetail {
  id: number;
  kind: MediaKind;
  title: string;
  alt_titles: string[];
  year: number | null;
  format: string | null;
  status: string | null;
  total_episodes: number | null;
  cover_url: string | null;
  banner_url: string | null;
  description: string | null;
  path: string | null;
  anilist_id: number | null;
  tmdb_id: number | null;
  manual_match: boolean;
  audio_langs: string | null;
  sub_langs: string | null;
  followed: boolean;
  last_checked: string | null;
  episodes: EpisodeRow[];
}

export interface MediaMeta {
  source: MetaSource;
  id: number;
  kind: MediaKind;
  title: string;
  alt_titles: string[];
  year: number | null;
  format: string | null;
  status: string | null;
  episodes: number | null;
  cover_url: string | null;
  banner_url: string | null;
  description: string | null;
}

export interface ScanReport {
  groups: number;
  matched: number;
  unmatched: number;
  episodes: number;
  errors: string[];
}

// Mirrors sea_core::scoring::Profile.
export interface Profile {
  resolution: number;
  prefer_dual_audio: boolean;
  prefer_hevc: boolean;
  preferred_groups: string[];
  blocked_groups: string[];
  min_seeders: number;
  max_size_gb: number | null;
}

export type IndexerId =
  | "nyaa"
  | "animetosho"
  | "yts"
  | "apibay"
  | "knaben"
  | "bitsearch"
  | "torrentscsv"
  | "torznab";
export type Scope = "anime" | "movies" | "tv" | "all";

// Mirrors sea_core::indexers::TorznabIndexer.
export interface TorznabIndexer {
  name: string;
  url: string;
  api_key: string;
  enabled: boolean;
  movie_categories: number[];
  tv_categories: number[];
  anime_categories: number[];
}

export interface SearchResult {
  indexer: IndexerId;
  indexer_name: string;
  title: string;
  info_hash: string | null;
  magnet: string | null;
  torrent_url: string | null;
  page_url: string | null;
  size_bytes: number | null;
  seeders: number | null;
  leechers: number | null;
  published: number | null;
  release: Release;
  score: number;
}

export interface SearchResponse {
  results: SearchResult[];
  errors: { indexer: string; message: string }[];
}

export type Episodes = { single: number } | { range: [number, number] };

// Mirrors sea_core::parser::Release.
export interface Release {
  title: string;
  group: string | null;
  season: number | null;
  episodes: Episodes | null;
  version: number | null;
  year: number | null;
  resolution: number | null;
  source: string | null;
  video_codec: string | null;
  bit_depth: number | null;
  audio: string[];
  dual_audio: boolean;
  batch: boolean;
  checksum: string | null;
}

export interface AppInfo {
  version: string;
  data_dir: string;
  portable: boolean;
}

export const api = {
  appInfo: () => invoke<AppInfo>("app_info"),
  getSettings: () => invoke<Settings>("get_settings"),
  saveSettings: (settings: Settings) => invoke<void>("save_settings", { settings }),
  parseRelease: (name: string) => invoke<Release>("parse_release", { name }),
  search: (query: string, scope: Scope) => invoke<SearchResponse>("search", { query, scope }),
  testTorznab: (indexer: TorznabIndexer) => invoke<void>("test_torznab", { indexer }),
  download: (releaseName: string, magnet: string) =>
    invoke<DownloadInfo>("download", { releaseName, magnet }),
  listDownloads: () => invoke<DownloadInfo[]>("list_downloads"),
  engineStatus: () => invoke<EngineStatus>("engine_status"),
  pauseDownload: (infoHash: string) => invoke<void>("pause_download", { infoHash }),
  resumeDownload: (infoHash: string) => invoke<void>("resume_download", { infoHash }),
  removeDownload: (infoHash: string, deleteFiles: boolean) =>
    invoke<void>("remove_download", { infoHash, deleteFiles }),
  listInterfaces: () => invoke<NetInterface[]>("list_interfaces"),
  openPath: (path: string) => invoke<void>("open_path", { path }),
  scanLibrary: () => invoke<ScanReport>("scan_library"),
  importNow: () => invoke<unknown[]>("import_now"),
  libraryList: () => invoke<MediaSummary[]>("library_list"),
  libraryGet: (id: number) => invoke<MediaDetail>("library_get", { id }),
  metadataSearch: (source: MetaSource, kind: MediaKind, query: string) =>
    invoke<MediaMeta[]>("metadata_search", { source, kind, query }),
  setMatch: (mediaId: number, source: MetaSource, kind: MediaKind, id: number) =>
    invoke<MediaDetail>("set_match", { mediaId, source, kind, id }),
  playEpisode: (episodeId: number) => invoke<void>("play_episode", { episodeId }),
  playNext: (mediaId: number) => invoke<void>("play_next", { mediaId }),
  stopPlayback: () => invoke<void>("stop_playback"),
  nowPlaying: () => invoke<NowPlaying | null>("now_playing"),
  setWatched: (episodeId: number, watched: boolean) => invoke<void>("set_watched", { episodeId, watched }),
  setMediaLangs: (mediaId: number, audio: string | null, subs: string | null) =>
    invoke<void>("set_media_langs", { mediaId, audio, subs }),
  mpvLocation: () => invoke<string | null>("mpv_location"),
  setFollowed: (mediaId: number, followed: boolean) => invoke<void>("set_followed", { mediaId, followed }),
  addMedia: (source: MetaSource, kind: MediaKind, id: number, follow: boolean) =>
    invoke<number>("add_media", { source, kind, id, follow }),
  checkFollowed: () => invoke<FollowReport[]>("check_followed"),
  findSubtitles: (episodeId: number) => invoke<SubtitleHit[]>("find_subtitles", { episodeId }),
  downloadSubtitle: (episodeId: number, fileId: number, language: string) =>
    invoke<string>("download_subtitle", { episodeId, fileId, language }),
};

export interface SubtitleHit {
  file_id: number;
  language: string;
  release: string;
  file_name: string | null;
  downloads: number;
  hearing_impaired: boolean;
  machine_translated: boolean;
  trusted: boolean;
  hash_match: boolean;
}

export interface FollowReport {
  media_id: number;
  title: string;
  grabbed: string[];
  error: string | null;
}

export interface NowPlaying {
  title: string;
  position_s: number;
  duration_s: number | null;
  episode_id: number | null;
  media_id: number | null;
}

export function formatTime(s: number): string {
  const t = Math.max(0, Math.floor(s));
  const h = Math.floor(t / 3600);
  const m = Math.floor((t % 3600) / 60);
  const sec = String(t % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${sec}` : `${m}:${sec}`;
}

export type EngineStatus =
  | { kind: "starting" }
  | { kind: "running" }
  | { kind: "blocked"; reason: string }
  | { kind: "failed"; error: string }
  | { kind: "stopped" };

export type DownloadState = "initializing" | "downloading" | "seeding" | "paused" | "error" | "blocked";

// Mirrors sea_core::torrent::DownloadInfo.
export interface DownloadInfo {
  info_hash: string;
  name: string;
  state: DownloadState;
  progress: number;
  total_bytes: number;
  done_bytes: number;
  uploaded_bytes: number;
  ratio: number;
  down_speed: number;
  up_speed: number;
  eta_secs: number | null;
  path: string;
  error: string | null;
}

export interface NetInterface {
  name: string;
  addrs: string[];
}

export function formatSpeed(bps: number): string {
  return bps > 0 ? `${formatSize(bps)}/s` : "";
}

export function formatEta(secs: number | null): string {
  if (secs == null) return "";
  if (secs < 60) return `${secs}s`;
  if (secs < 3600) return `${Math.round(secs / 60)}m`;
  return `${Math.floor(secs / 3600)}h ${Math.round((secs % 3600) / 60)}m`;
}

export function formatSize(bytes: number | null): string {
  if (bytes == null) return "";
  const units = ["B", "KiB", "MiB", "GiB", "TiB"];
  let i = 0;
  let n = bytes;
  while (n >= 1024 && i < units.length - 1) {
    n /= 1024;
    i++;
  }
  return `${n.toFixed(i >= 3 ? 2 : 0)} ${units[i]}`;
}

export function formatAge(unix: number | null): string {
  if (unix == null) return "";
  const s = Date.now() / 1000 - unix;
  if (s < 3600) return `${Math.max(1, Math.round(s / 60))}m`;
  if (s < 86400) return `${Math.round(s / 3600)}h`;
  if (s < 86400 * 60) return `${Math.round(s / 86400)}d`;
  return new Date(unix * 1000).toISOString().slice(0, 10);
}

export function formatEpisodes(e: Episodes | null): string {
  if (!e) return "";
  return "single" in e ? `E${e.single}` : `E${e.range[0]}–${e.range[1]}`;
}
