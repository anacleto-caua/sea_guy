<script lang="ts">
  import { api, type MediaKind, type MediaMeta, type MetaSource } from "./api";

  let { onadded }: { onadded: (mediaId: number) => void } = $props();

  let query = $state("");
  let source = $state<MetaSource>("anilist");
  let kind = $state<MediaKind>("series");
  let results = $state<MediaMeta[]>([]);
  let busy = $state(false);
  let error = $state("");

  async function search() {
    if (!query.trim()) return;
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

  async function add(r: MediaMeta, follow: boolean) {
    busy = true;
    try {
      onadded(await api.addMedia(r.source, r.kind === "movie" ? "movie" : kind, r.id, follow && r.kind !== "movie"));
    } catch (e) {
      error = String(e);
      busy = false;
    }
  }
</script>

<div class="panel">
  <form onsubmit={(e) => { e.preventDefault(); search(); }}>
    <select bind:value={source}>
      <option value="anilist">AniList (anime)</option>
      <option value="imdb">IMDb (no key)</option>
      <option value="tmdb">TMDB</option>
    </select>
    {#if source !== "anilist"}
      <select bind:value={kind}>
        <option value="series">TV series</option>
        <option value="movie">Movie</option>
      </select>
    {/if}
    <input bind:value={query} placeholder="Title of a show to add or follow" />
    <button class="primary" disabled={busy}>Search</button>
  </form>

  {#if error}<p class="error">{error}</p>{/if}

  <ul>
    {#each results as r (r.source + r.id)}
      <li>
        {#if r.cover_url}<img src={r.cover_url} alt="" />{:else}<div class="ph"></div>{/if}
        <div class="meta">
          <div class="t">{r.title}</div>
          <div class="muted s">
            {[r.year, r.format, r.status?.toLowerCase(), r.episodes && r.kind !== "movie" ? `${r.episodes} eps` : null]
              .filter(Boolean)
              .join(" · ")}
          </div>
          <div class="btns">
            {#if r.kind !== "movie"}
              <button class="primary" disabled={busy} onclick={() => add(r, true)}>Add & follow</button>
            {/if}
            <button disabled={busy} onclick={() => add(r, false)}>Add</button>
          </div>
        </div>
      </li>
    {/each}
  </ul>
</div>

<style>
  .panel { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 14px; margin-bottom: 18px; }
  form { display: flex; gap: 8px; margin-bottom: 10px; }
  form input { flex: 1; }
  .error { color: var(--danger); }
  ul { list-style: none; margin: 0; padding: 0; display: grid; grid-template-columns: repeat(auto-fill, minmax(300px, 1fr)); gap: 8px; max-height: 460px; overflow: auto; }
  li { display: flex; gap: 10px; padding: 8px; border: 1px solid var(--border); border-radius: 6px; background: var(--panel-2); }
  img, .ph { width: 52px; height: 74px; object-fit: cover; border-radius: 4px; background: var(--bg); flex: 0 0 auto; }
  .meta { min-width: 0; flex: 1; }
  .t { font-weight: 600; }
  .s { font-size: 12px; margin: 2px 0 6px; }
  .btns { display: flex; gap: 6px; }
  .btns button { padding: 3px 10px; font-size: 12px; }
</style>
