<script lang="ts">
  import { onDestroy } from "svelte";
  import { api, formatTime, type EpisodeRow, type MediaDetail, type NowPlaying } from "./api";
  import FixMatch from "./FixMatch.svelte";
  import SubsPanel from "./SubsPanel.svelte";

  let { id, onback }: { id: number; onback: () => void } = $props();

  let m = $state<MediaDetail | null>(null);
  let error = $state("");
  let fixing = $state(false);
  let playing = $state<NowPlaying | null>(null);
  let editingLangs = $state(false);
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

  // While mpv is open, refresh now-playing; reload once it closes so progress shows.
  async function poll() {
    const was = playing;
    playing = await api.nowPlaying().catch(() => null);
    if (was && !playing && m) load(m.id);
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
  const label = (e: EpisodeRow) =>
    m?.kind === "movie" ? "Movie" : `${e.season && e.season > 1 ? `S${e.season} ` : ""}E${e.number}`;

  const next = $derived(m?.episodes.find((e) => !e.watched && e.file_path) ?? null);
  const playingHere = $derived(playing?.media_id === m?.id ? playing : null);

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
          </div>
          <button onclick={() => run(api.stopPlayback)}>Close player</button>
        {:else if next}
          <button class="primary" onclick={() => run(() => api.playEpisode(next!.id))}>
            {next.position_s > 5 ? `▶ Resume ${label(next)} at ${formatTime(next.position_s)}` : `▶ Play ${label(next)}`}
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
        <button onclick={() => (editingLangs = !editingLangs)}>Languages</button>
        <button onclick={() => (fixing = !fixing)}>{fixing ? "Cancel" : "Fix match"}</button>
        {#if m.path}<button onclick={() => api.openPath(m!.path!)}>Open folder</button>{/if}
      </div>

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

  <h2>{m.kind === "movie" ? "File" : "Episodes"}</h2>
  {#if m.episodes.length === 0}
    <p class="muted">No files yet.</p>
  {/if}
  <ul class="eps">
    {#each m.episodes as e (e.id)}
      {@const isPlaying = playing?.episode_id === e.id}
      <li class:missing={!e.file_path} class:watched={e.watched} class:playing={isPlaying}>
        <button class="play" title="Play" disabled={!e.file_path} onclick={() => run(() => api.playEpisode(e.id))}>
          {isPlaying ? "♪" : "▶"}
        </button>
        <span class="num">{label(e)}</span>
        <div class="file">
          <span title={e.file_path ?? ""}>{e.file_path ? fileName(e.file_path) : "missing"}</span>
          {#if !e.watched && e.position_s > 5}
            <span class="resume muted">at {formatTime(e.position_s)}</span>
          {/if}
        </div>
        <button class="small" onclick={() => run(() => api.setWatched(e.id, !e.watched)).then(() => load(m!.id))}>
          {e.watched ? "✓ Watched" : "Mark watched"}
        </button>
        {#if e.file_path}
          <button class="small" onclick={() => (subsFor = subsFor === e.id ? null : e.id)}>Subs</button>
          <button class="small" onclick={() => api.openPath(folderOf(e.file_path!))}>Folder</button>
        {/if}
      </li>
      {#if subsFor === e.id}
        <SubsPanel episodeId={e.id} onclose={() => (subsFor = null)} />
      {/if}
    {/each}
  </ul>
{/if}

<style>
  .back { background: none; border: none; padding: 0; color: var(--muted); margin-bottom: 12px; }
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
  .file span:first-child { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .resume { flex: 0 0 auto; font-size: 12px; }
  .small { padding: 3px 10px; font-size: 12px; }

  @media (max-width: 700px) {
    .banner { display: none; }
    .hero { flex-direction: column; gap: 12px; }
    .cover { flex: none; }
    .cover img, .ph { width: 120px; }
    .info { padding-top: 0; }
    .eps li { flex-wrap: wrap; }
  }
</style>
