import { invoke } from "@tauri-apps/api/core";

// Mirrors sea_core::Settings (snake_case, serde).
export interface Settings {
  library_dir: string;
  audio_langs: string[];
  sub_langs: string[];
  signs_overlay: boolean;
  bind_interface: string | null;
  download_limit: number;
  upload_limit: number;
  keep_in_tray: boolean;
  tmdb_api_key: string | null;
  profile: Profile;
  auto_import: boolean;
  mpv_path: string | null;
  follow_interval_min: number;
  opensubtitles_api_key: string | null;
  auto_subs: boolean;
  movie_profile: Profile;
  torznab: TorznabIndexer[];
  disabled_indexers: IndexerId[];
  upnp: boolean;
  sync_devices: boolean;
  device_name: string | null;
}

// Mirrors sea_core::sync::DevicesView.
export interface DeviceView {
  id: string;
  name: string;
  state: "paired" | "banned";
  online: boolean;
}

export interface PairingHost {
  id: string;
  name: string;
  addr: string;
}

export interface DevicesView {
  enabled: boolean;
  id: string | null;
  name: string | null;
  code: string | null;
  devices: DeviceView[];
  hosts: PairingHost[];
}

export type MetaSource = "anilist" | "tmdb" | "imdb";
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
  /** Episodes' worth watched: finished ones count 1, started ones their fraction. */
  progress: number;
  extras: number;
  /** Same as watched/progress, for extras (a show that's only a single-file compilation). */
  extras_watched: number;
  extras_progress: number;
  matched: boolean;
  followed: boolean;
  watchlist: boolean;
  saved_releases: number;
  /** Files without subtitles in the preferred languages. */
  missing_subs: number;
}

export interface EpisodeRow {
  id: number;
  season: number | null;
  number: number;
  file_path: string | null;
  position_s: number;
  watched: boolean;
  label: string | null;
  /** Subtitle languages found ("eng,eng:signs"); null until checked. */
  subs: string | null;
  audio: string | null;
  /** Automatic subtitle download: "ok", or why it didn't happen. */
  subs_fetch: string | null;
  missing_subs: boolean;
}

export interface SavedRelease {
  id: number;
  media_id: number | null;
  title: string;
  link: string;
  size_bytes: number | null;
  seeders: number | null;
  indexer_name: string;
  saved_at: string;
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
  imdb_id: number | null;
  manual_match: boolean;
  audio_langs: string | null;
  sub_langs: string | null;
  followed: boolean;
  watchlist: boolean;
  last_checked: string | null;
  episodes: EpisodeRow[];
  saved: SavedRelease[];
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
  /** The release name says it ships without subtitles (YTS, RAW). */
  no_subs: boolean;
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

/** The parts of a search result Watch later keeps (sea_core::watchlist::SaveRequest). */
function saveRequest(r: SearchResult) {
  return {
    title: r.title,
    magnet: r.magnet,
    torrent_url: r.torrent_url,
    size_bytes: r.size_bytes,
    seeders: r.seeders,
    indexer_name: r.indexer_name,
  };
}

/** A title found in Search (sea_core::TitleHit). */
export interface TitleHit extends MediaMeta {
  /** Its library entry, if there is one already. */
  media_id: number | null;
  /** The Library shows that entry (it may exist but be hidden). */
  listed: boolean;
  followed: boolean;
  watchlist: boolean;
}

/** Torrents for a picked title (sea_core::TitleReleases). */
export interface TitleReleases {
  media_id: number | null;
  /** Results that look like the title, best first. */
  matches: SearchResult[];
  others: SearchResult[];
  errors: { indexer: string; message: string }[];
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
  listDownloads: () => invoke<DownloadView[]>("list_downloads"),
  sessionInfo: () => invoke<SessionInfo | null>("session_info"),
  pauseAll: () => invoke<number>("pause_all"),
  resumeAll: () => invoke<number>("resume_all"),
  retryImport: (infoHash: string) => invoke<void>("retry_import", { infoHash }),
  saveForLater: (r: SearchResult, scope: Scope) =>
    invoke<number>("save_for_later", { release: saveRequest(r), scope }),
  findTitles: (query: string, scope: Scope) => invoke<TitleHit[]>("find_titles", { query, scope }),
  titleReleases: (meta: MediaMeta) => invoke<TitleReleases>("title_releases", { meta }),
  saveFor: (mediaId: number, r: SearchResult) => invoke<void>("save_for", { mediaId, release: saveRequest(r) }),
  downloadSaved: (savedId: number) => invoke<DownloadInfo>("download_saved", { savedId }),
  grabForLater: (mediaId: number) => invoke<LaterReport>("grab_for_later", { mediaId }),
  downloadFor: (mediaId: number, releaseName: string, link: string) =>
    invoke<DownloadInfo>("download_for", { mediaId, releaseName, link }),
  removeSaved: (savedId: number) => invoke<void>("remove_saved", { savedId }),
  setWatchLater: (mediaId: number, on: boolean) => invoke<void>("set_watch_later", { mediaId, on }),
  devices: () => invoke<DevicesView>("devices"),
  pairShowCode: () => invoke<string>("pair_show_code"),
  pairCancel: () => invoke<void>("pair_cancel"),
  pairJoin: (host: string, code: string) => invoke<string>("pair_join", { host, code }),
  forgetDevice: (id: string) => invoke<void>("forget_device", { id }),
  banDevice: (id: string) => invoke<void>("ban_device", { id }),
  syncDevicesNow: () => invoke<number>("sync_devices_now"),
  engineStatus: () => invoke<EngineStatus>("engine_status"),
  pauseDownload: (infoHash: string) => invoke<void>("pause_download", { infoHash }),
  resumeDownload: (infoHash: string) => invoke<void>("resume_download", { infoHash }),
  moveToLater: (infoHash: string) => invoke<number>("move_to_later", { infoHash }),
  removeDownload: (infoHash: string, deleteFiles: boolean) =>
    invoke<void>("remove_download", { infoHash, deleteFiles }),
  /** `later`: put the entry on (true) / take it off (false) Watch later as it's deleted; null leaves it. */
  deleteMedia: (mediaId: number, dryRun: boolean, later: boolean | null = null) =>
    invoke<DeletePlan>("delete_media", { mediaId, dryRun, later }),
  deleteEpisode: (episodeId: number, dryRun: boolean) => invoke<DeletePlan>("delete_episode", { episodeId, dryRun }),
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
  fetchMissingSubtitles: (mediaId: number) => invoke<FetchReport>("fetch_missing_subtitles", { mediaId }),
};

export interface FetchReport {
  fetched: number;
  failed: string[];
}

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

export interface LaterReport {
  grabbed: string[];
  /** Close results that weren't safe to start automatically. */
  candidates: SearchResult[];
  error: string | null;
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
  /** Subtitle tracks the app picked, e.g. "eng · Full + eng · Signs & Songs". */
  subtitles: string | null;
}

export function formatTime(s: number): string {
  const t = Math.max(0, Math.floor(s));
  const h = Math.floor(t / 3600);
  const m = Math.floor((t % 3600) / 60);
  const sec = String(t % 60).padStart(2, "0");
  return h ? `${h}:${String(m).padStart(2, "0")}:${sec}` : `${m}:${sec}`;
}

/** "E5", "S2 E5", "SP1" (extras) or "Movie". */
export function episodeLabel(e: EpisodeRow, kind: MediaKind): string {
  if (e.season === 0) return `SP${e.number}`;
  if (kind === "movie") return "Movie";
  return `${e.season && e.season > 1 ? `S${e.season} ` : ""}E${e.number}`;
}

/** What "Play" starts: the first unwatched episode with a file, extras last. */
export function nextEpisode(m: MediaDetail): EpisodeRow | null {
  const ready = (e: EpisodeRow) => !e.watched && !!e.file_path;
  return m.episodes.find((e) => e.season !== 0 && ready(e)) ?? m.episodes.find((e) => e.season === 0 && ready(e)) ?? null;
}

/** "▶ Resume E5 at 12:30" / "▶ Play E5". */
export function playLabel(e: EpisodeRow, kind: MediaKind): string {
  const l = episodeLabel(e, kind);
  return e.position_s > 5 ? `▶ Resume ${l} at ${formatTime(e.position_s)}` : `▶ Play ${l}`;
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
  fetched_bytes: number;
  ratio: number;
  peers: number;
  down_speed: number;
  up_speed: number;
  eta_secs: number | null;
  path: string;
  content_path: string;
  error: string | null;
}

// Mirrors sea_core::DownloadView (DownloadInfo flattened in).
/** What a library delete removes (a dry run only reports it). */
export interface DeletePlan {
  files: string[];
  torrents: string[];
  kept_torrents: string[];
  skipped: string[];
  /** Followed / on Watch later before the delete. */
  followed: boolean;
  watchlist: boolean;
  /** Still shown in the Library afterwards; otherwise hidden (its history is kept). */
  listed: boolean;
}

export interface DownloadView extends DownloadInfo {
  uploaded_total: number;
  downloaded_total: number;
  total_ratio: number;
  active_secs: number;
  added_at: string | null;
  imported_at: string | null;
  import_error: string | null;
  media_id: number | null;
}

export interface SessionInfo {
  uptime_secs: number;
  uploaded_bytes: number;
  fetched_bytes: number;
  peers: number;
  down_speed: number;
  up_speed: number;
}

export function formatDuration(secs: number): string {
  const d = Math.floor(secs / 86400);
  const h = Math.floor((secs % 86400) / 3600);
  const m = Math.floor((secs % 3600) / 60);
  if (d) return `${d}d ${h}h`;
  if (h) return `${h}h ${m}m`;
  return `${m}m ${Math.floor(secs % 60)}s`;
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
