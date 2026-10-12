<script lang="ts">
  import {
    api,
    formatAge,
    formatEpisodes,
    formatSize,
    type Scope,
    type SearchResponse,
    type SearchResult,
  } from "../lib/api";

  let { active = true }: { active?: boolean } = $props();

  let query = $state("");
  let scope = $state<Scope>("all");
  let input = $state<HTMLInputElement | null>(null);
  // Focus the box when the tab is opened, without clearing anything.
  $effect(() => {
    if (active && !resp) input?.focus();
  });
  let loading = $state(false);
  let resp = $state<SearchResponse | null>(null);
  let error = $state("");
  let copied = $state<string | null>(null);
  // Per-result download state, keyed like the list.
  let grabbing = $state<Record<string, "adding" | "added" | string>>({});
  const key = (r: SearchResult) => r.info_hash ?? r.title;
  // Watch later: "saving" | "saved" | error text.
  let saving = $state<Record<string, string>>({});

  async function later(r: SearchResult) {
    saving[key(r)] = "saving";
    try {
      await api.saveForLater(r, scope);
      saving[key(r)] = "saved";
    } catch (e) {
      saving[key(r)] = String(e);
    }
  }

  async function grab(r: SearchResult) {
    const link = r.magnet ?? r.torrent_url;
    if (!link) return;
    grabbing[key(r)] = "adding";
    try {
      await api.download(r.title, link);
      grabbing[key(r)] = "added";
    } catch (e) {
      grabbing[key(r)] = String(e);
    }
  }

  async function run() {
    const q = query.trim();
    if (!q) return;
    loading = true;
    error = "";
    try {
      resp = await api.search(q, scope);
    } catch (e) {
      error = String(e);
    } finally {
      loading = false;
    }
  }

  async function copyMagnet(r: SearchResult) {
    if (!r.magnet) return;
    await navigator.clipboard.writeText(r.magnet);
    copied = r.info_hash ?? r.title;
    setTimeout(() => (copied = null), 1500);
  }
</script>

<h1>Search</h1>

<form onsubmit={(e) => { e.preventDefault(); run(); }}>
  <select bind:value={scope} title="Which sources to search (Settings → Sources)">
    <option value="anime">Anime</option>
    <option value="movies">Movies</option>
    <option value="tv">TV</option>
    <option value="all">All</option>
  </select>
  <input
    bind:this={input}
    bind:value={query}
    placeholder={scope === "movies" ? "Movie title, e.g. some movie 2019" : "Show or movie, e.g. frieren 1080p"}
  />
  <button class="primary" type="submit" disabled={loading}>{loading ? "Searching…" : "Search"}</button>
</form>

{#if error}<p class="error">{error}</p>{/if}

{#if resp}
  {#each resp.errors as e}
    <p class="warn">{e.indexer} unavailable: {e.message}</p>
  {/each}
  <p class="muted count">{resp.results.length} results</p>

  <ul class="results">
    {#each resp.results as r (r.info_hash ?? r.title)}
      {@const rel = r.release}
      <li>
        <div class="main">
          <div class="title" title={r.title}>
            {rel.title || r.title}
            {#if rel.season != null}<span class="ep">S{rel.season}</span>{/if}
            {#if rel.episodes}<span class="ep">{formatEpisodes(rel.episodes)}</span>{/if}
          </div>
          <div class="raw muted" title={r.title}>{r.title}</div>
          <div class="tags">
            {#if rel.group}<span class="tag accent">{rel.group}</span>{/if}
            {#if rel.resolution}<span class="tag">{rel.resolution}p</span>{/if}
            {#if rel.source}<span class="tag">{rel.source}</span>{/if}
            {#if rel.video_codec}<span class="tag">{rel.video_codec}</span>{/if}
            {#if rel.bit_depth === 10}<span class="tag">10-bit</span>{/if}
            {#each rel.audio as a}<span class="tag">{a}</span>{/each}
            {#if rel.dual_audio}<span class="tag accent">dual audio</span>{/if}
            {#if rel.batch}<span class="tag accent">batch</span>{/if}
            {#if r.no_subs}
              <span class="tag nosubs" title="This kind of release ships without subtitles. With an OpenSubtitles key they can be fetched after download.">
                ⚠ likely no subs
              </span>
            {/if}
          </div>
        </div>
        <div class="stats">
          <span class="seeds" title="seeders / leechers">▲ {r.seeders ?? "?"} <span class="muted">▼ {r.leechers ?? "?"}</span></span>
          <span class="muted">{formatSize(r.size_bytes)}</span>
          <span class="muted">{formatAge(r.published)} · {r.indexer_name}</span>
        </div>
        <div class="actions">
          {#if grabbing[key(r)] === "added"}
            <button disabled>✓ Added</button>
          {:else}
            <button
              class="primary"
              onclick={() => grab(r)}
              disabled={grabbing[key(r)] === "adding" || !(r.magnet || r.torrent_url)}
            >
              {grabbing[key(r)] === "adding" ? "Fetching…" : "Download"}
            </button>
          {/if}
          <button
            class="later"
            title="Save to Watch later in the Library without downloading it now"
            onclick={() => later(r)}
            disabled={saving[key(r)] === "saving" || saving[key(r)] === "saved" || !(r.magnet || r.torrent_url)}
          >
            {saving[key(r)] === "saved" ? "✓ Saved" : saving[key(r)] === "saving" ? "Saving…" : "☆ Later"}
          </button>
          {#if saving[key(r)] && !["saving", "saved"].includes(saving[key(r)])}
            <span class="err" title={saving[key(r)]}>save failed</span>
          {/if}
          <button class="link" onclick={() => copyMagnet(r)} disabled={!r.magnet}>
            {copied === key(r) ? "Copied" : "Copy magnet"}
          </button>
          {#if grabbing[key(r)] && !["adding", "added"].includes(grabbing[key(r)])}
            <span class="err" title={grabbing[key(r)]}>failed</span>
          {/if}
          <span class="score muted" title="profile score">{r.score}</span>
        </div>
      </li>
    {/each}
  </ul>
{/if}

<style>
  form { display: flex; gap: 8px; max-width: 760px; margin-bottom: 16px; }
  form input { flex: 1; }
  .error { color: var(--danger); }
  .tag.nosubs { color: #e0b252; border-color: #e0b252; }
  .warn { color: #e0b252; margin: 4px 0; font-size: 13px; }
  .count { margin: 8px 0; font-size: 13px; }

  .results { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; }
  li {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 150px 120px;
    gap: 16px;
    align-items: center;
    background: var(--panel);
    border: 1px solid var(--border);
    border-radius: var(--radius);
    padding: 10px 14px;
  }
  .title { font-weight: 600; font-size: 15px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .ep { color: var(--accent); margin-left: 6px; font-weight: 600; }
  .raw { font-size: 12px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; margin: 2px 0 6px; }
  .tags { line-height: 1; }
  .stats { display: flex; flex-direction: column; gap: 3px; font-size: 13px; }
  .seeds { color: var(--ok); font-weight: 600; }
  .actions { display: flex; flex-direction: column; align-items: flex-end; gap: 4px; }
  .score { font-size: 11px; }
  .later { padding: 3px 10px; font-size: 12px; }
  .link { background: none; border: none; padding: 0; font-size: 12px; color: var(--muted); }
  .link:hover { color: var(--accent); }
  .err { color: var(--danger); font-size: 12px; cursor: help; }
</style>
