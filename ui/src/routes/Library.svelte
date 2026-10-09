<script lang="ts">
  import { api, type MediaSummary, type ScanReport } from "../lib/api";
  import MediaView from "../lib/MediaView.svelte";

  type Filter = "all" | "anime" | "movie" | "unmatched";

  let items = $state<MediaSummary[]>([]);
  let filter = $state<Filter>("all");
  let query = $state("");
  let selected = $state<number | null>(null);
  let scanning = $state(false);
  let report = $state<ScanReport | null>(null);
  let error = $state("");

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

  const shown = $derived(
    items.filter((m) => {
      if (filter === "anime" && m.kind === "movie") return false;
      if (filter === "movie" && m.kind !== "movie") return false;
      if (filter === "unmatched" && m.matched) return false;
      return !query || m.title.toLowerCase().includes(query.toLowerCase());
    }),
  );
  const unmatchedCount = $derived(items.filter((m) => !m.matched).length);

  load();
</script>

{#if selected != null}
  <MediaView id={selected} onback={() => { selected = null; load(); }} />
{:else}
  <div class="head">
    <h1>Library</h1>
    <button class="primary" onclick={scan} disabled={scanning}>
      {scanning ? "Scanning… (looking up titles)" : "Scan library"}
    </button>
  </div>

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
      {#each [["all", "All"], ["anime", "Anime"], ["movie", "Movies"], ["unmatched", `Unmatched (${unmatchedCount})`]] as [id, label]}
        <button class:active={filter === id} onclick={() => (filter = id as Filter)}>{label}</button>
      {/each}
    </div>
    <input bind:value={query} placeholder="Filter…" />
  </div>

  {#if items.length === 0 && !scanning}
    <p class="muted">Empty. Press <b>Scan library</b> to index the folders in your library directory. Files are never moved.</p>
  {/if}

  <div class="grid">
    {#each shown as m (m.id)}
      <button class="card" onclick={() => (selected = m.id)}>
        <div class="poster">
          {#if m.cover_url}
            <img src={m.cover_url} alt="" loading="lazy" />
          {:else}
            <div class="placeholder">{m.matched ? m.title.slice(0, 1) : "?"}</div>
          {/if}
          {#if !m.matched}<span class="badge warn-badge">unmatched</span>{/if}
          {#if m.kind !== "movie" && m.available > 0}
            <span class="badge count">{m.available}{m.total_episodes ? `/${m.total_episodes}` : ""}</span>
          {/if}
        </div>
        <div class="title" title={m.title}>{m.title}</div>
        <div class="sub muted">{[m.year, m.format].filter(Boolean).join(" · ")}</div>
      </button>
    {/each}
  </div>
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

  .grid { display: grid; grid-template-columns: repeat(auto-fill, minmax(150px, 1fr)); gap: 18px; }
  .card { background: none; border: none; padding: 0; text-align: left; cursor: pointer; }
  .card:hover .poster { outline: 2px solid var(--accent); }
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
  .count { right: 6px; bottom: 6px; }
  .warn-badge { left: 6px; top: 6px; color: #e0b252; }
  .title { font-weight: 600; margin-top: 8px; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .sub { font-size: 12px; margin-top: 2px; }
</style>
