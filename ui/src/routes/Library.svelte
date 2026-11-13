<script lang="ts">
  import { onDestroy } from "svelte";
  import { api, type FollowReport, type MediaSummary, type ScanReport } from "../lib/api";
  import AddShow from "../lib/AddShow.svelte";
  import DeleteDialog from "../lib/DeleteDialog.svelte";
  import MediaMenu from "../lib/MediaMenu.svelte";
  import MediaView from "../lib/MediaView.svelte";
  import { nav, type Panel } from "../lib/nav.svelte";

  let { active = true }: { active?: boolean } = $props();

  type Filter = "all" | "anime" | "movie" | "later" | "unmatched";

  let items = $state<MediaSummary[]>([]);
  let filter = $state<Filter>("all");
  let query = $state("");
  // Which show is open lives in the app-wide history (mouse back/forward).
  const selected = $derived(nav.loc.media);
  let menu = $state<{ item: MediaSummary; x: number; y: number } | null>(null);
  let deleting = $state<MediaSummary | null>(null);
  let scanning = $state(false);
  let report = $state<ScanReport | null>(null);
  let error = $state("");
  let adding = $state(false);
  let checking = $state(false);
  let followReport = $state<FollowReport[] | null>(null);

  async function checkNow() {
    checking = true;
    error = "";
    try {
      followReport = await api.checkFollowed();
      await load();
    } catch (e) {
      error = String(e);
    } finally {
      checking = false;
    }
  }

  async function load() {
    try {
      items = await api.libraryList();
    } catch (e) {
      error = String(e);
    }
  }

  async function scan() {
    scanning = true;
    error = "";
    report = null;
    try {
      report = await api.scanLibrary();
      await load();
    } catch (e) {
      error = String(e);
    } finally {
      scanning = false;
    }
  }

  // Watch later entries with nothing on disk live only under their own filter;
  // once something is downloaded they show everywhere.
  const onlyLater = (m: MediaSummary) => m.watchlist && m.available + m.extras === 0;
  const shown = $derived(
    items.filter((m) => {
      if (filter === "anime" && m.kind === "movie") return false;
      if (filter === "movie" && m.kind !== "movie") return false;
      if (filter === "later" ? !m.watchlist : onlyLater(m)) return false;
      if (filter === "unmatched" && m.matched) return false;
      return !query || m.title.toLowerCase().includes(query.toLowerCase());
    }),
  );
  const unmatchedCount = $derived(items.filter((m) => !m.matched && !onlyLater(m)).length);
  const laterCount = $derived(items.filter((m) => m.watchlist).length);
  const filters = $derived([
    ["all", "All"],
    ["anime", "Shows"],
    ["movie", "Movies"],
    ["later", `Watch later (${laterCount})`],
    ["unmatched", `Unmatched (${unmatchedCount})`],
  ]);

  /** Watched out of the whole show (announced episodes when known), extras left out,
   *  unless extras are all there is (a single-file compilation stands in for the show). */
  function progress(m: MediaSummary) {
    if (m.available === 0 && m.extras > 0) {
      const total = m.extras;
      return { total, watched: m.extras_watched, pct: (100 * m.extras_progress) / total };
    }
    const total = Math.max(m.total_episodes ?? 0, m.available, m.watched);
    return { total, watched: m.watched, pct: total ? (100 * m.progress) / total : 0 };
  }

  function open(id: number, panel: Panel = null) {
    nav.go({ media: id, panel });
  }

  async function play(m: MediaSummary) {
    error = "";
    try {
      await api.playNext(m.id);
    } catch (e) {
      error = `${m.title}: ${e}`;
    }
  }

  function openMenu(e: MouseEvent, m: MediaSummary) {
    e.preventDefault();
    menu = { item: m, x: e.clientX, y: e.clientY };
  }

  // Imports and background rescans land in the database; pick them up while visible.
  load();
  const timer = setInterval(() => {
    if (active && selected == null && !scanning) load();
  }, 5000);
  onDestroy(() => clearInterval(timer));
  // Also on coming back from a show page, which may have changed things.
  $effect(() => {
    if (active && selected == null) load();
  });
</script>

{#if selected != null}
  {#key selected}
    <MediaView id={selected} {active} panel={nav.loc.panel} onback={() => nav.go({ media: null })} />
  {/key}
{:else}
  <div class="head">
    <h1>Library</h1>
    <div class="head-actions">
      <button onclick={() => (adding = !adding)}>{adding ? "Close" : "+ Add show"}</button>
      <button onclick={checkNow} disabled={checking} title="Look for new episodes of followed shows now">
        {checking ? "Checking…" : "Check followed now"}
      </button>
      <button class="primary" onclick={scan} disabled={scanning}>
        {scanning ? "Scanning… (looking up titles)" : "Scan library"}
      </button>
    </div>
  </div>

  {#if adding}
    <AddShow onadded={(id) => { adding = false; open(id); }} />
  {/if}

  {#if followReport}
    <p class="muted report">
      {#each followReport as r}
        <b>{r.title}</b>:
        {r.grabbed.length ? `downloading ${r.grabbed.length} new` : "nothing new"}
        {#if r.error}<span class="warn"> ({r.error})</span>{/if}<br />
      {:else}
        No followed shows yet. Open a show and press ☆ Follow.
      {/each}
    </p>
  {/if}

  {#if error}<p class="error">{error}</p>{/if}
  {#if report}
    <p class="muted report">
      Scanned {report.groups} folders · {report.matched} matched · {report.unmatched} need a match ·
      {report.episodes} files
      {#each report.errors as e}<br /><span class="warn">{e}</span>{/each}
    </p>
  {/if}

  <div class="bar">
    <div class="tabs">
      {#each filters as [id, label]}
        <button class:active={filter === id} onclick={() => (filter = id as Filter)}>{label}</button>
      {/each}
    </div>
    <input bind:value={query} placeholder="Filter…" />
  </div>

  {#if items.length === 0 && !scanning}
    <p class="muted">
      Empty. Downloads appear here once they finish, and folders you put in your library directory are picked up
      automatically (or press <b>Scan library</b>). Files are never moved.
    </p>
  {/if}
  {#if filter === "later" && laterCount === 0}
    <p class="muted">Nothing saved. In Search, press <b>☆ Later</b> on a result to keep it here without downloading it.</p>
  {/if}

  <div class="grid">
    {#each shown as m (m.id)}
      {@const p = progress(m)}
      <div class="card" role="group" oncontextmenu={(e) => openMenu(e, m)}>
        <button class="open" onclick={() => open(m.id)} title={m.title}>
          <div class="poster">
            {#if m.cover_url}
              <img src={m.cover_url} alt="" loading="lazy" />
            {:else}
              <div class="placeholder">{m.matched ? m.title.slice(0, 1) : "?"}</div>
            {/if}
            {#if !m.matched || m.missing_subs > 0}
              <div class="badges-left">
                {#if !m.matched}<span class="badge warn-badge">unmatched</span>{/if}
                {#if m.missing_subs > 0}
                  <span class="badge warn-badge" title="{m.missing_subs} file{m.missing_subs > 1 ? 's' : ''} without subtitles in your languages">
                    no subs{m.kind !== "movie" && m.missing_subs > 1 ? ` (${m.missing_subs})` : ""}
                  </span>
                {/if}
              </div>
            {/if}
            {#if m.followed}<span class="badge follow-badge" title="Following">★</span>
            {:else if m.watchlist}<span class="badge follow-badge" title="Watch later">☆</span>{/if}
            {#if m.kind !== "movie" && (m.available > 0 || m.extras > 0)}
              <span class="badge count">
                {#if m.available > 0}{m.available}{m.total_episodes ? `/${m.total_episodes}` : ""}{/if}
                {#if m.extras > 0}<span class="muted">{m.available > 0 ? " + " : ""}{m.extras} extra{m.extras > 1 ? "s" : ""}</span>{/if}
              </span>
            {:else if m.available === 0 && m.extras === 0 && m.saved_releases > 0}
              <span class="badge count">{m.saved_releases} saved</span>
            {/if}
          </div>
          <div class="title">{m.title}</div>
          <div class="sub muted">{[m.year, m.format].filter(Boolean).join(" · ")}</div>
          <!-- Nothing for an unwatched single file: an empty bar says nothing. -->
          {#if p.pct >= 1 || (p.total > 1 && m.available + m.extras > 0)}
            <div class="progress" title="{p.watched} of {p.total} watched">
              {#if p.pct >= 1}<div class="track"><div class="fill" style:width="{p.pct}%"></div></div>{/if}
              {#if p.total > 1}<span class="muted">{p.watched}/{p.total}</span>{/if}
            </div>
          {/if}
        </button>
        {#if m.available + m.extras > 0}
          <!-- Sits over the poster; a sibling of the card button since buttons can't nest. -->
          <div class="play-layer">
            <button class="play" title="Play next episode" aria-label={`Play ${m.title}`} onclick={() => play(m)}>▶</button>
          </div>
        {/if}
      </div>
    {/each}
  </div>
{/if}

{#if menu}
  <MediaMenu
    item={menu.item}
    x={menu.x}
    y={menu.y}
    onclose={() => (menu = null)}
    onopen={(item, p) => open(item.id, p)}
    ondelete={(item) => (deleting = item)}
    onchanged={load}
    onerror={(e) => (error = e)}
  />
{/if}

{#if deleting}
  <DeleteDialog
    mediaId={deleting.id}
    title={deleting.title}
    ondone={(plan) => {
      if (!plan.listed) nav.forget(deleting!.id);
      deleting = null;
      load();
    }}
    oncancel={() => (deleting = null)}
  />
{/if}

<style>
  .head { display: flex; justify-content: space-between; align-items: center; margin-bottom: 8px; }
  .head h1 { margin: 0; }
  .error { color: var(--danger); }
  .warn { color: #e0b252; }
  .report { font-size: 13px; }

  .bar { display: flex; justify-content: space-between; gap: 12px; margin: 12px 0 18px; flex-wrap: wrap; }
  .tabs { display: flex; gap: 4px; }
  .tabs button { background: none; border-color: transparent; }
  .tabs button.active { background: var(--panel-2); border-color: var(--border); }
  .bar input { width: 220px; }

  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(200px, 1fr)); gap: 22px; }
  @media (min-width: 2000px) {
    .grid { grid-template-columns: repeat(auto-fill, minmax(240px, 1fr)); gap: 26px; }
  }
  /* Two posters across on a phone instead of one huge one. */
  @media (max-width: 700px) {
    .grid { grid-template-columns: repeat(auto-fill, minmax(140px, 1fr)); gap: 14px; }
  }
  .card { position: relative; min-width: 0; }
  .open { display: block; width: 100%; background: none; border: none; padding: 0; text-align: left; cursor: pointer; }
  .card:hover .poster { outline: 2px solid var(--accent); }
  /* Same box as the poster, so the button lands in its bottom-right corner. */
  .play-layer {
    position: absolute; top: 0; left: 0; width: 100%; aspect-ratio: 2 / 3;
    display: flex; align-items: flex-end; justify-content: flex-end; padding: 10px;
    pointer-events: none;
  }
  .play {
    pointer-events: auto; width: 76px; height: 76px; padding: 0 0 0 6px; border-radius: 16px;
    font-size: 34px; line-height: 1; color: var(--accent-text); background: var(--accent); border: none;
    box-shadow: 0 6px 20px rgba(0, 0, 0, 0.6);
    opacity: 0; transform: translateY(6px); transition: opacity 0.12s, transform 0.12s, filter 0.12s;
  }
  .card:hover .play, .play:focus-visible { opacity: 1; transform: none; }
  .play:hover { filter: brightness(1.12); transform: scale(1.06); }
  /* Touch screens have no hover: keep it visible. */
  @media (hover: none) {
    .play { opacity: 1; transform: none; width: 60px; height: 60px; font-size: 27px; border-radius: 13px; }
  }
  .poster {
    position: relative;
    aspect-ratio: 2 / 3;
    border-radius: var(--radius);
    overflow: hidden;
    background: var(--panel-2);
    outline-offset: 2px;
  }
  .poster img { width: 100%; height: 100%; object-fit: cover; display: block; }
  .placeholder {
    width: 100%; height: 100%;
    display: grid; place-items: center;
    font-size: 48px; font-weight: 700; color: var(--muted);
  }
  .badge {
    position: absolute; font-size: 11px; font-weight: 600;
    padding: 2px 7px; border-radius: 4px; background: rgba(0, 0, 0, 0.75);
  }
  /* Bottom-left: the play button owns the bottom-right corner. */
  .count { left: 6px; bottom: 6px; }
  .badges-left { position: absolute; left: 6px; top: 6px; display: flex; flex-direction: column; align-items: flex-start; gap: 4px; }
  .badges-left .badge { position: static; }
  .warn-badge { color: #e0b252; }
  .follow-badge { right: 6px; top: 6px; color: #e0b252; }
  .head-actions { display: flex; gap: 8px; }
  .title { font-weight: 600; font-size: 15px; margin-top: 8px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .sub { font-size: 13px; margin-top: 2px; }
  .progress { display: flex; align-items: center; gap: 8px; margin-top: 6px; font-size: 12px; }
  .track { flex: 1; height: 4px; border-radius: 2px; background: var(--panel-2); overflow: hidden; }
  .fill { height: 100%; background: var(--accent); }
</style>
