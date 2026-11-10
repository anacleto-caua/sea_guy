<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  import {
    api,
    episodeLabel,
    formatSize,
    formatTime,
    nextEpisode,
    playLabel,
    type DeletePlan,
    type EpisodeRow,
    type LaterReport,
    type MediaDetail,
    type NowPlaying,
    type SearchResult,
  } from "./api";
  import DeleteDialog from "./DeleteDialog.svelte";
  import FixMatch from "./FixMatch.svelte";
  import { nav } from "./nav.svelte";
  import SubsPanel from "./SubsPanel.svelte";

  let {
    id,
    onback,
    active = true,
    panel = null,
  }: {
    id: number;
    onback: () => void;
    active?: boolean;
    /** Opened from the Library's right-click menu straight into a panel. */
    panel?: "langs" | "fix" | null;
  } = $props();

  let m = $state<MediaDetail | null>(null);
  let error = $state("");
  let fixing = $state(untrack(() => panel === "fix"));
  let playing = $state<NowPlaying | null>(null);
  let editingLangs = $state(untrack(() => panel === "langs"));
  let subsFor = $state<number | null>(null);
  let audio = $state("");
  let subs = $state("");

  async function load(target = id) {
    try {
      m = await api.libraryGet(target);
      audio = m.audio_langs ?? "";
      subs = m.sub_langs ?? "";
    } catch (e) {
      error = String(e);
    }
  }

  async function run(fn: () => Promise<void>) {
    error = "";
    try {
      await fn();
    } catch (e) {
      error = String(e);
    }
  }

  // While mpv is open, refresh now-playing; reload once it closes so progress
  // shows. New episodes (imports) are picked up every few seconds too.
  let ticks = 0;
  async function poll() {
    if (!active) return;
    const was = playing;
    playing = await api.nowPlaying().catch(() => null);
    if ((was && !playing && m) || (++ticks % 3 === 0 && m && !editingLangs)) load(m!.id);
  }
  const timer = setInterval(poll, 2000);
  onDestroy(() => clearInterval(timer));

  async function saveLangs() {
    if (!m) return;
    await run(() => api.setMediaLangs(m!.id, audio || null, subs || null));
    editingLangs = false;
    load(m.id);
  }

  const fileName = (p: string) => p.split(/[\\/]/).pop() ?? p;
  const folderOf = (p: string) => p.replace(/[\\/][^\\/]*$/, "");
  const label = (e: EpisodeRow) => episodeLabel(e, m?.kind ?? "anime");

  const episodes = $derived(m?.episodes.filter((e) => e.season !== 0) ?? []);
  const extras = $derived(m?.episodes.filter((e) => e.season === 0) ?? []);
  const next = $derived(m ? nextEpisode(m) : null);
  let busySaved = $state<number | null>(null);

  async function grabSaved(savedId: number) {
    busySaved = savedId;
    await run(async () => {
      await api.downloadSaved(savedId);
    });
    busySaved = null;
    if (m) load(m.id);
  }

  // "Find & download": strict picks start right away; close calls are listed to choose from.
  let finding = $state(false);
  let findReport = $state<LaterReport | null>(null);
  let busyCandidate = $state<string | null>(null);
  async function findAndDownload() {
    if (!m) return;
    finding = true;
    findReport = null;
    await run(async () => {
      findReport = await api.grabForLater(m!.id);
    });
    finding = false;
    load(m.id);
  }
  async function grabCandidate(r: SearchResult) {
    const link = r.magnet ?? r.torrent_url;
    if (!m || !link) return;
    busyCandidate = r.title;
    await run(async () => {
      await api.downloadFor(m!.id, r.title, link);
      findReport = { grabbed: [r.title], candidates: [], error: null };
    });
    busyCandidate = null;
    load(m.id);
  }
  const playingHere = $derived(playing?.media_id === m?.id ? playing : null);

  const missingSubs = $derived(m?.episodes.filter((e) => e.missing_subs) ?? []);
  let fetchingSubs = $state(false);
  let fetchReport = $state("");
  async function fetchSubs() {
    if (!m) return;
    fetchingSubs = true;
    fetchReport = "";
    await run(async () => {
      const r = await api.fetchMissingSubtitles(m!.id);
      fetchReport = [r.fetched ? `downloaded ${r.fetched}` : "", ...r.failed].filter(Boolean).join(" · ") || "nothing to fetch";
    });
    fetchingSubs = false;
    load(m.id);
  }

  /** What the delete dialog is open for: the whole entry, or one episode. */
  let deleting = $state<{ episode: EpisodeRow | null } | null>(null);
  function deleted(plan: DeletePlan) {
    const whole = deleting?.episode == null;
    deleting = null;
    // Hidden from the Library now: drop it from history too, so back doesn't return to it.
    if (whole && !plan.listed) nav.forget(id);
    else if (m) load(m.id);
  }

  load();
  poll();
</script>

<button class="back" onclick={onback}>← Library</button>

{#if error}<p class="error">{error}</p>{/if}

{#if m}
  {#if m.banner_url}
    <div class="banner" style="background-image: url({m.banner_url})"></div>
  {/if}

  <div class="hero">
    <div class="cover">
      {#if m.cover_url}<img src={m.cover_url} alt="" />{:else}<div class="ph">?</div>{/if}
    </div>
    <div class="info">
      <h1>{m.title}</h1>
      {#if m.alt_titles.length}
        <div class="muted alt">{m.alt_titles.slice(0, 3).join(" · ")}</div>
      {/if}
      <div class="tags">
        {#if m.year}<span class="tag">{m.year}</span>{/if}
        {#if m.format}<span class="tag">{m.format}</span>{/if}
        {#if m.status}<span class="tag">{m.status.toLowerCase()}</span>{/if}
        {#if m.total_episodes && m.kind !== "movie"}<span class="tag">{m.total_episodes} episodes</span>{/if}
        {#if m.anilist_id}<span class="tag accent">AniList #{m.anilist_id}</span>{/if}
        {#if m.tmdb_id}<span class="tag accent">TMDB #{m.tmdb_id}</span>{/if}
        {#if !m.anilist_id && !m.tmdb_id}<span class="tag warn">unmatched</span>{/if}
        {#if m.manual_match}<span class="tag">manual match</span>{/if}
      </div>
      {#if m.description}<p class="desc">{m.description}</p>{/if}

      <div class="actions">
        {#if playingHere}
          <div class="now">
            ▶ {playingHere.title} · {formatTime(playingHere.position_s)}{playingHere.duration_s ? ` / ${formatTime(playingHere.duration_s)}` : ""}
            {#if playingHere.subtitles}<span class="muted subs-now">· subs: {playingHere.subtitles}</span>{/if}
          </div>
          <button onclick={() => run(api.stopPlayback)}>Close player</button>
        {:else if next}
          <button class="primary" onclick={() => run(() => api.playEpisode(next!.id))}>
            {playLabel(next, m.kind)}
          </button>
        {:else if m.episodes.some((e) => e.file_path)}
          <span class="muted">All watched</span>
        {/if}
        {#if m.kind !== "movie"}
          <button
            class:following={m.followed}
            title="While the app is open, new episodes are downloaded automatically"
            onclick={() => run(() => api.setFollowed(m!.id, !m!.followed)).then(() => load(m!.id))}
          >
            {m.followed ? "★ Following" : "☆ Follow"}
          </button>
        {/if}
        <button
          class:following={m.watchlist}
          title="Keep it on the Watch later list"
          onclick={() => run(() => api.setWatchLater(m!.id, !m!.watchlist)).then(() => {
            // An entry that only existed for the list leaves the Library with it.
            if (m!.watchlist && !m!.followed && !m!.episodes.some((e) => e.file_path)) nav.forget(m!.id);
            else load(m!.id);
          })}
        >
          {m.watchlist ? "☆ On Watch later" : "☆ Watch later"}
        </button>
        {#if m.watchlist && !(m.kind === "movie" && m.episodes.some((e) => e.file_path))}
          <button
            title="Search the sources and start the release that matches; close calls are listed to pick from"
            disabled={finding}
            onclick={findAndDownload}
          >
            {finding ? "Searching…" : "⬇ Find & download"}
          </button>
        {/if}
        <button onclick={() => (editingLangs = !editingLangs)}>Languages</button>
        <button onclick={() => (fixing = !fixing)}>{fixing ? "Cancel" : "Fix match"}</button>
        {#if m.path}<button onclick={() => api.openPath(m!.path!)}>Open folder</button>{/if}
        {#if m.episodes.some((e) => e.file_path)}
          <button class="danger" title="Delete the files and their torrents" onclick={() => (deleting = { episode: null })}>
            Delete…
          </button>
        {/if}
      </div>

      {#if findReport}
        <div class="find">
          {#if findReport.grabbed.length}
            <span class="ok">Started: {findReport.grabbed.join(" · ")}</span>
          {:else if findReport.candidates.length}
            <span class="muted">No release matched closely enough to start on its own. Pick one:</span>
          {:else}
            <span class="muted">Nothing found for this title.</span>
          {/if}
          {#if findReport.error}<span class="error">{findReport.error}</span>{/if}
        </div>
        {#if findReport.candidates.length}
          <ul class="saved">
            {#each findReport.candidates as r (r.title)}
              <li>
                <div class="file">
                  <span title={r.title}>{r.title}</span>
                  <span class="muted">{[formatSize(r.size_bytes), r.seeders != null ? `▲ ${r.seeders}` : null, r.indexer_name].filter(Boolean).join(" · ")}</span>
                </div>
                <button class="small primary" disabled={busyCandidate !== null} onclick={() => grabCandidate(r)}>
                  {busyCandidate === r.title ? "Fetching…" : "Download"}
                </button>
              </li>
            {/each}
          </ul>
        {/if}
      {/if}

      {#if missingSubs.length}
        <div class="subs-warn">
          ⚠ {missingSubs.length === 1 && m.kind === "movie" ? "No subtitles" : `${missingSubs.length} file${missingSubs.length > 1 ? "s" : ""} without subtitles`}
          in your languages.
          <button class="small" disabled={fetchingSubs} onclick={fetchSubs}>{fetchingSubs ? "Fetching…" : "Fetch subtitles"}</button>
          {#if fetchReport}<span class="muted">{fetchReport}</span>{/if}
        </div>
      {/if}

      {#if m.followed}
        <div class="muted hint">
          New episodes download automatically while sea_guy is open ·
          {m.last_checked ? `last checked ${m.last_checked} UTC` : "not checked yet"}
        </div>
      {/if}

      {#if editingLangs}
        <form class="langs" onsubmit={(e) => { e.preventDefault(); saveLangs(); }}>
          <label>Audio <input bind:value={audio} placeholder="default from Settings" /></label>
          <label>Subtitles <input bind:value={subs} placeholder="default from Settings" /></label>
          <button class="primary">Save</button>
          <span class="muted hint">e.g. <code>jpn,eng</code> · leave empty to use Settings</span>
        </form>
      {:else if m.audio_langs || m.sub_langs}
        <div class="muted hint">
          This show: audio {m.audio_langs ?? "default"} · subs {m.sub_langs ?? "default"}
        </div>
      {/if}
    </div>
  </div>

  {#if fixing}
    <FixMatch media={m} ondone={(d) => { m = d; fixing = false; }} />
  {/if}

  {#if m.saved.length}
    <h2>Saved for later</h2>
    <ul class="saved">
      {#each m.saved as r (r.id)}
        <li>
          <div class="file">
            <span title={r.title}>{r.title}</span>
            <span class="muted">{[formatSize(r.size_bytes), r.seeders != null ? `▲ ${r.seeders}` : null, r.indexer_name].filter(Boolean).join(" · ")}</span>
          </div>
          <button class="small primary" disabled={busySaved === r.id} onclick={() => grabSaved(r.id)}>
            {busySaved === r.id ? "Fetching…" : "Download"}
          </button>
          <button class="small" onclick={() => run(() => api.removeSaved(r.id)).then(() => load(m!.id))}>Remove</button>
        </li>
      {/each}
    </ul>
  {/if}

  {#if episodes.length || !extras.length}
    <h2>{m.kind === "movie" ? "File" : "Episodes"}</h2>
  {/if}
  {#if m.episodes.length === 0}
    <p class="muted">No files yet.</p>
  {/if}
  {#snippet row(e: EpisodeRow)}
    {@const isPlaying = playing?.episode_id === e.id}
    <li class:missing={!e.file_path} class:watched={e.watched} class:playing={isPlaying}>
      <button class="play" title="Play" disabled={!e.file_path} onclick={() => run(() => api.playEpisode(e.id))}>
        {isPlaying ? "♪" : "▶"}
      </button>
      <span class="num">{label(e)}</span>
      <div class="file">
        {#if e.label}<span class="xlabel" title={e.file_path ?? ""}>{e.label}</span>{/if}
        <span class:muted={!!e.label} title={e.file_path ?? ""}>{e.file_path ? fileName(e.file_path) : "missing"}</span>
        {#if e.missing_subs}
          <span
            class="nosubs"
            title={e.subs_fetch && e.subs_fetch !== "ok" ? `Not downloaded automatically: ${e.subs_fetch}` : "No subtitles in your languages"}
          >no subs</span>
        {/if}
        {#if !e.watched && e.position_s > 5}
          <span class="resume muted">at {formatTime(e.position_s)}</span>
        {/if}
      </div>
      <button class="small" onclick={() => run(() => api.setWatched(e.id, !e.watched)).then(() => load(m!.id))}>
        {e.watched ? "✓ Watched" : "Mark watched"}
      </button>
      {#if e.file_path}
        <button class="small" class:warn-btn={e.missing_subs} onclick={() => (subsFor = subsFor === e.id ? null : e.id)}>Subs</button>
        <button class="small" onclick={() => api.openPath(folderOf(e.file_path!))}>Folder</button>
        <button class="small danger" title="Delete this episode's file" onclick={() => (deleting = { episode: e })}>Delete</button>
      {/if}
    </li>
    {#if subsFor === e.id}
      <SubsPanel episodeId={e.id} onclose={() => (subsFor = null)} />
    {/if}
  {/snippet}
  <ul class="eps">
    {#each episodes as e (e.id)}{@render row(e)}{/each}
  </ul>
  {#if extras.length}
    <h2>Specials & extras <small class="muted">recaps, OVAs, bonus files</small></h2>
    <ul class="eps">
      {#each extras as e (e.id)}{@render row(e)}{/each}
    </ul>
  {/if}

  {#if deleting}
    <DeleteDialog
      mediaId={m.id}
      episodeId={deleting.episode?.id ?? null}
      title={deleting.episode ? `${label(deleting.episode)} of ${m.title}` : m.title}
      ondone={deleted}
      oncancel={() => (deleting = null)}
    />
  {/if}
{/if}

<style>
  .back { font-size: 16px; font-weight: 600; padding: 10px 18px; margin-bottom: 16px; }
  .back:hover { color: var(--accent); }
  .error { color: var(--danger); }

  .banner {
    height: 160px; margin: -8px 0 -60px; border-radius: var(--radius);
    background-size: cover; background-position: center; opacity: 0.35;
  }
  .hero { display: flex; gap: 24px; position: relative; }
  .cover { flex: 0 0 180px; }
  .cover img, .ph { width: 180px; aspect-ratio: 2 / 3; object-fit: cover; border-radius: var(--radius); background: var(--panel-2); }
  .ph { display: grid; place-items: center; font-size: 48px; color: var(--muted); }
  .info { flex: 1; min-width: 0; padding-top: 60px; }
  .info h1 { margin-bottom: 4px; }
  .alt { font-size: 13px; margin-bottom: 10px; }
  .tag.warn { color: #e0b252; border-color: #e0b252; }
  .desc { white-space: pre-line; line-height: 1.5; max-width: 760px; color: #c9ced6; max-height: 9.5em; overflow: auto; }
  .actions { display: flex; gap: 8px; margin-top: 12px; align-items: center; flex-wrap: wrap; }
  .now { color: var(--ok); font-weight: 600; margin-right: 4px; }
  .subs-now { font-weight: 400; font-size: 13px; }
  .following { border-color: #e0b252; color: #e0b252; }
  .langs { display: flex; gap: 10px; align-items: flex-end; margin-top: 12px; flex-wrap: wrap; }
  .langs label { display: flex; flex-direction: column; gap: 4px; font-size: 13px; }
  .langs input { width: 180px; }
  .hint { font-size: 12px; margin-top: 8px; }

  .eps { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; max-width: 900px; }
  .eps li {
    display: flex; gap: 12px; align-items: center;
    background: var(--panel); border: 1px solid var(--border); border-radius: 6px; padding: 6px 12px 6px 6px;
  }
  .eps li.missing { opacity: 0.5; }
  .eps li.watched .num, .eps li.watched .file { opacity: 0.55; }
  .eps li.playing { border-color: var(--ok); }
  .play { width: 32px; height: 32px; padding: 0; border-radius: 50%; color: var(--accent); }
  .num { font-weight: 600; color: var(--accent); min-width: 50px; }
  .file { flex: 1; min-width: 0; display: flex; gap: 8px; font-size: 13px; }
  .file span:not(.resume):not(.xlabel) { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .resume { flex: 0 0 auto; font-size: 12px; }
  .xlabel { flex: 0 0 auto; font-weight: 600; }
  .saved { list-style: none; margin: 0 0 8px; padding: 0; display: flex; flex-direction: column; gap: 4px; max-width: 900px; }
  .saved li {
    display: flex; gap: 10px; align-items: center;
    background: var(--panel); border: 1px dashed var(--border); border-radius: 6px; padding: 6px 12px;
  }
  .saved .file { flex-direction: column; gap: 2px; }
  .saved .file span { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  h2 small { font-size: 12px; font-weight: 400; margin-left: 6px; }
  .small { padding: 3px 10px; font-size: 12px; }
  .danger { border-color: var(--danger); color: var(--danger); }
  .find { margin-top: 12px; font-size: 13px; display: flex; gap: 10px; flex-wrap: wrap; }
  .find + .saved { margin-top: 8px; }
  .ok { color: var(--ok); }
  .subs-warn { margin-top: 12px; color: #e0b252; font-size: 13px; display: flex; gap: 10px; align-items: center; flex-wrap: wrap; }
  .nosubs { flex: 0 0 auto; font-size: 11px; font-weight: 600; color: #e0b252; border: 1px solid #e0b252; border-radius: 4px; padding: 0 5px; }
  .warn-btn { border-color: #e0b252; color: #e0b252; }

  @media (max-width: 700px) {
    .banner { display: none; }
    .hero { flex-direction: column; gap: 12px; }
    .cover { flex: none; }
    .cover img, .ph { width: 120px; }
    .info { padding-top: 0; }
    .eps li { flex-wrap: wrap; }
  }
</style>
