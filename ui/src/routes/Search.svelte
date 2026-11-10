<script lang="ts">
  import { api, type Scope, type SearchResult, type TitleHit, type TitleReleases } from "../lib/api";
  import RawSearch from "../lib/RawSearch.svelte";
  import ReleaseRow from "../lib/ReleaseRow.svelte";
  import { nav } from "../lib/nav.svelte";

  // Match first: find the title in the catalogs, then its torrents, so every
  // download already knows which library entry it belongs to. Searching
  // torrents by name stays available as the fallback.
  let { active = true }: { active?: boolean } = $props();

  let mode = $state<"titles" | "raw">("titles");
  let query = $state("");
  let scope = $state<Scope>("all");
  let input = $state<HTMLInputElement | null>(null);
  $effect(() => {
    if (active && mode === "titles" && !hits) input?.focus();
  });
  let loading = $state(false);
  let hits = $state<TitleHit[] | null>(null);
  let error = $state("");

  let picked = $state<TitleHit | null>(null);
  let releases = $state<TitleReleases | null>(null);
  let releasesError = $state("");
  let showOthers = $state(false);
  let titleBusy = $state(false);
  let titleError = $state("");
  // Ignores answers for a title that's no longer the picked one.
  let pickSeq = 0;

  async function run() {
    const q = query.trim();
    if (!q) return;
    loading = true;
    error = "";
    picked = null;
    try {
      hits = await api.findTitles(q, scope);
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  }

  async function pick(h: TitleHit) {
    const seq = ++pickSeq;
    picked = h;
    releases = null;
    releasesError = "";
    titleError = "";
    showOthers = false;
    try {
      const r = await api.titleReleases($state.snapshot(h));
      if (seq === pickSeq) releases = r;
    } catch (e) {
      if (seq === pickSeq) releasesError = String(e);
    }
  }

  /** The picked title's library entry, created the first time it's needed. */
  async function entry(follow = false): Promise<number> {
    const h = picked!;
    if (h.media_id == null || follow) h.media_id = await api.addMedia(h.source, h.kind, h.id, follow);
    h.listed = true;
    return h.media_id;
  }

  const linkOf = (r: SearchResult) => (r.magnet ?? r.torrent_url)!;
  const download = async (r: SearchResult) => api.downloadFor(await entry(), r.title, linkOf(r));
  const later = async (r: SearchResult) => {
    await api.saveFor(await entry(), r);
    picked!.watchlist = true;
  };

  async function titleAction(fn: () => Promise<void>) {
    titleBusy = true;
    titleError = "";
    try {
      await fn();
    } catch (e) {
      titleError = String(e);
    } finally {
      titleBusy = false;
    }
  }
  const toggleFollow = () =>
    titleAction(async () => {
      const h = picked!;
      if (h.followed) await api.setFollowed(h.media_id!, false);
      else await entry(true);
      h.followed = !h.followed;
    });
  const toggleLater = () =>
    titleAction(async () => {
      const h = picked!;
      await api.setWatchLater(await entry(), !h.watchlist);
      h.watchlist = !h.watchlist;
    });

  const kindLabel = (h: TitleHit) =>
    h.kind === "movie" ? "Movie" : h.kind === "series" ? "TV" : "Anime";
  const metaLine = (h: TitleHit) =>
    [h.year, h.format ?? kindLabel(h), h.status?.toLowerCase(), h.episodes && h.kind !== "movie" ? `${h.episodes} eps` : null]
      .filter(Boolean)
      .join(" · ");
</script>

<div class="head">
  <h1>Search</h1>
  <div class="tabs">
    <button class:active={mode === "titles"} onclick={() => (mode = "titles")}>By title</button>
    <button
      class:active={mode === "raw"}
      title="Search the torrent sources by release name, without picking a title first"
      onclick={() => (mode = "raw")}
    >
      Torrents by name
    </button>
  </div>
</div>

<div hidden={mode !== "titles"}>
  <form onsubmit={(e) => { e.preventDefault(); run(); }}>
    <select bind:value={scope} title="Which catalogs to look in">
      <option value="all">All</option>
      <option value="anime">Anime</option>
      <option value="tv">TV</option>
      <option value="movies">Movies</option>
    </select>
    <input bind:this={input} bind:value={query} placeholder="Show or movie title, e.g. frieren" />
    <button class="primary" type="submit" disabled={loading}>{loading ? "Searching…" : "Search"}</button>
  </form>

  {#if error}<p class="error">{error}</p>{/if}

  {#if picked}
    {@const h = picked}
    <button class="back" onclick={() => (picked = null)}>← Results</button>
    <div class="picked">
      {#if h.cover_url}<img src={h.cover_url} alt="" />{:else}<div class="ph"></div>{/if}
      <div class="info">
        <h2>{h.title}</h2>
        <div class="muted">{metaLine(h)}</div>
        {#if h.alt_titles.length}<div class="muted alt">{h.alt_titles.slice(0, 3).join(" · ")}</div>{/if}
        {#if h.description}<p class="desc">{h.description}</p>{/if}
        <div class="btns">
          {#if h.kind !== "movie"}
            <button
              class:following={h.followed}
              disabled={titleBusy}
              title="While the app is open, new episodes are downloaded automatically"
              onclick={toggleFollow}
            >
              {h.followed ? "★ Following" : "☆ Follow"}
            </button>
          {/if}
          <button class:following={h.watchlist} disabled={titleBusy} onclick={toggleLater}>
            {h.watchlist ? "☆ On Watch later" : "☆ Watch later"}
          </button>
          {#if h.media_id != null && h.listed}
            <button onclick={() => nav.go({ tab: "library", media: h.media_id })}>Open in Library</button>
          {/if}
        </div>
        {#if h.media_id != null && !h.listed}
          <p class="muted note">You've had this before; its watch history is kept and comes back with it.</p>
        {/if}
        {#if titleError}<p class="error">{titleError}</p>{/if}
      </div>
    </div>

    {#if releasesError}
      <p class="error">{releasesError}</p>
    {:else if !releases}
      <p class="muted">Searching the sources for {h.title}…</p>
    {:else}
      {#each releases.errors as e}
        <p class="warn">{e.indexer} unavailable: {e.message}</p>
      {/each}
      {#if releases.matches.length}
        <p class="muted count">{releases.matches.length} releases of {h.title}</p>
        <ul class="results">
          {#each releases.matches as r (r.info_hash ?? r.title)}
            <ReleaseRow {r} ondownload={() => download(r)} onlater={() => later(r)} />
          {/each}
        </ul>
      {:else}
        <p class="muted">No release looked like {h.title}.</p>
      {/if}
      {#if releases.others.length}
        <button class="more" onclick={() => (showOthers = !showOthers)}>
          {showOthers ? "Hide" : "Show"} {releases.others.length} other results
        </button>
        {#if showOthers}
          <p class="muted count">
            Didn't look like this title by name. Downloading one still files it under {h.title}.
          </p>
          <ul class="results">
            {#each releases.others as r (r.info_hash ?? r.title)}
              <ReleaseRow {r} ondownload={() => download(r)} onlater={() => later(r)} />
            {/each}
          </ul>
        {/if}
      {/if}
    {/if}
  {:else if hits}
    {#if hits.length === 0}
      <p class="muted">
        Nothing found. Try another spelling, or search <button class="inline" onclick={() => (mode = "raw")}>torrents by name</button>.
      </p>
    {/if}
    <ul class="hits">
      {#each hits as h (h.source + h.id)}
        <li>
          <button class="hit" onclick={() => pick(h)}>
            {#if h.cover_url}<img src={h.cover_url} alt="" loading="lazy" />{:else}<div class="ph"></div>{/if}
            <div class="meta">
              <div class="t">{h.title}</div>
              <div class="muted s">{metaLine(h)}</div>
              <div class="badges">
                <span class="tag">{kindLabel(h)}</span>
                {#if h.listed}<span class="tag accent">in Library</span>{/if}
                {#if h.followed}<span class="tag accent">★ following</span>{/if}
                {#if h.watchlist}<span class="tag accent">☆ later</span>{/if}
              </div>
            </div>
          </button>
        </li>
      {/each}
    </ul>
  {/if}
</div>

<div hidden={mode !== "raw"}>
  <RawSearch active={active && mode === "raw"} />
</div>

<style>
  .head { display: flex; justify-content: space-between; align-items: center; gap: 12px; margin-bottom: 12px; flex-wrap: wrap; }
  .head h1 { margin: 0; }
  .tabs { display: flex; gap: 4px; }
  .tabs button { background: none; border-color: transparent; }
  .tabs button.active { background: var(--panel-2); border-color: var(--border); }
  [hidden] { display: none; }

  form { display: flex; gap: 8px; max-width: 760px; margin-bottom: 16px; }
  form input { flex: 1; min-width: 0; }
  .error { color: var(--danger); }
  .warn { color: #e0b252; margin: 4px 0; font-size: 13px; }
  .count { margin: 8px 0; font-size: 13px; }

  .hits { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: repeat(auto-fill, minmax(300px, 1fr)); gap: 8px; }
  .hit {
    display: flex; gap: 12px; width: 100%; text-align: left; padding: 8px;
    background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius);
  }
  .hit:hover { border-color: var(--accent); }
  .hit img, .hit .ph { width: 60px; height: 86px; object-fit: cover; border-radius: 4px; background: var(--panel-2); flex: 0 0 auto; }
  .meta { min-width: 0; flex: 1; }
  .t { font-weight: 600; overflow: hidden; text-overflow: ellipsis; display: -webkit-box; -webkit-line-clamp: 2; line-clamp: 2; -webkit-box-orient: vertical; }
  .s { font-size: 12px; margin: 2px 0 6px; }
  .badges { line-height: 1.6; }

  .back { background: none; border: none; padding: 0; color: var(--muted); margin-bottom: 10px; }
  .back:hover { color: var(--accent); }
  .picked { display: flex; gap: 16px; margin-bottom: 16px; max-width: 900px; }
  .picked img, .picked .ph { width: 110px; height: 158px; object-fit: cover; border-radius: var(--radius); background: var(--panel-2); flex: 0 0 auto; }
  .info { min-width: 0; }
  .info h2 { margin: 0 0 4px; }
  .alt { font-size: 12px; margin-top: 2px; }
  .desc {
    font-size: 13px; margin: 8px 0; color: var(--muted);
    overflow: hidden; display: -webkit-box; -webkit-line-clamp: 3; line-clamp: 3; -webkit-box-orient: vertical;
  }
  .btns { display: flex; gap: 6px; flex-wrap: wrap; margin-top: 8px; }
  .following { color: #e0b252; border-color: #e0b252; }
  .note { font-size: 12px; margin: 6px 0 0; }
  .results { list-style: none; margin: 0 0 12px; padding: 0; display: flex; flex-direction: column; gap: 6px; }
  .more { margin: 4px 0 8px; }
  .inline { background: none; border: none; padding: 0; color: var(--accent); }

  @media (max-width: 700px) {
    .picked img, .picked .ph { width: 80px; height: 115px; }
  }
</style>
