<script lang="ts">
  import { untrack } from "svelte";
  import { api, type MediaDetail, type MediaKind, type MediaMeta, type MetaSource } from "./api";

  let { media, ondone }: { media: MediaDetail; ondone: (d: MediaDetail) => void } = $props();

  // Seeded once from the media; the user edits them freely afterwards.
  let query = $state(untrack(() => media.title));
  let source = $state<MetaSource>(
    untrack(() => (media.tmdb_id ? "tmdb" : media.imdb_id || media.kind !== "anime" ? "imdb" : "anilist")),
  );
  let kind = $state<MediaKind>(untrack(() => (media.kind === "movie" ? "movie" : "series")));
  let results = $state<MediaMeta[]>([]);
  let busy = $state(false);
  let error = $state("");

  async function search() {
    busy = true;
    error = "";
    try {
      results = await api.metadataSearch(source, kind, query);
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  async function pick(r: MediaMeta) {
    busy = true;
    try {
      ondone(await api.setMatch(media.id, r.source, r.kind === "movie" ? "movie" : kind, r.id));
    } catch (e) {
      error = String(e);
      busy = false;
    }
  }

  search();
</script>

<div class="panel">
  <form onsubmit={(e) => { e.preventDefault(); search(); }}>
    <select bind:value={source}>
      <option value="anilist">AniList (anime)</option>
      <option value="imdb">IMDb (movies / TV, no key)</option>
      <option value="tmdb">TMDB (movies / TV, needs key)</option>
    </select>
    {#if source !== "anilist"}
      <select bind:value={kind}>
        <option value="movie">Movie</option>
        <option value="series">TV series</option>
      </select>
    {/if}
    <input bind:value={query} />
    <button class="primary" disabled={busy}>Search</button>
  </form>

  {#if error}<p class="error">{error}</p>{/if}

  <ul>
    {#each results as r (r.source + r.id)}
      <li>
        <button onclick={() => pick(r)} disabled={busy}>
          {#if r.cover_url}<img src={r.cover_url} alt="" />{:else}<div class="ph"></div>{/if}
          <div>
            <div class="t">{r.title}</div>
            <div class="muted s">
              {[r.year, r.format, r.episodes && r.kind !== "movie" ? `${r.episodes} eps` : null].filter(Boolean).join(" · ")}
            </div>
            {#if r.alt_titles.length}<div class="muted s">{r.alt_titles.slice(0, 2).join(" · ")}</div>{/if}
          </div>
        </button>
      </li>
    {/each}
  </ul>
  {#if !busy && results.length === 0}<p class="muted">No results.</p>{/if}
</div>

<style>
  .panel { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; margin-top: 16px; max-width: 900px; }
  form { display: flex; gap: 8px; margin-bottom: 10px; }
  form input { flex: 1; }
  .error { color: var(--danger); }
  ul { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: repeat(auto-fill, minmax(260px, 1fr)); gap: 8px; max-height: 420px; overflow: auto; }
  li button { width: 100%; display: flex; gap: 10px; text-align: left; align-items: flex-start; padding: 8px; }
  img, .ph { width: 46px; height: 66px; object-fit: cover; border-radius: 4px; background: var(--panel-2); flex: 0 0 auto; }
  .t { font-weight: 600; }
  .s { font-size: 12px; margin-top: 2px; }
</style>
