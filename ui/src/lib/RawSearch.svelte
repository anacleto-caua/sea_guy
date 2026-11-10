<script lang="ts">
  import { api, type Scope, type SearchResponse } from "./api";
  import ReleaseRow from "./ReleaseRow.svelte";

  // The fallback: search the torrent sources with free text. Downloads are
  // matched to a library entry by release name when they finish.
  let { active = true }: { active?: boolean } = $props();

  let query = $state("");
  let scope = $state<Scope>("all");
  let input = $state<HTMLInputElement | null>(null);
  $effect(() => {
    if (active && !resp) input?.focus();
  });
  let loading = $state(false);
  let resp = $state<SearchResponse | null>(null);
  let error = $state("");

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
</script>

<p class="muted hint">
  Searches the torrent sources directly. Finished downloads are matched to a title by their release name.
</p>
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
    placeholder={scope === "movies" ? "Release name, e.g. some movie 2019" : "Release name, e.g. frieren 1080p"}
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
      <ReleaseRow
        {r}
        ondownload={() => api.download(r.title, (r.magnet ?? r.torrent_url)!)}
        onlater={() => api.saveForLater(r, scope)}
      />
    {/each}
  </ul>
{/if}

<style>
  form { display: flex; gap: 8px; max-width: 760px; margin-bottom: 16px; }
  form input { flex: 1; }
  .hint { font-size: 13px; margin: 0 0 10px; }
  .error { color: var(--danger); }
  .warn { color: #e0b252; margin: 4px 0; font-size: 13px; }
  .count { margin: 8px 0; font-size: 13px; }
  .results { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 6px; }
</style>
