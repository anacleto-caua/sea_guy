<script lang="ts">
  import { api, type MediaDetail } from "./api";
  import FixMatch from "./FixMatch.svelte";

  let { id, onback }: { id: number; onback: () => void } = $props();

  let m = $state<MediaDetail | null>(null);
  let error = $state("");
  let fixing = $state(false);

  async function load(target = id) {
    try {
      m = await api.libraryGet(target);
    } catch (e) {
      error = String(e);
    }
  }

  const fileName = (p: string) => p.split(/[\\/]/).pop() ?? p;
  const folderOf = (p: string) => p.replace(/[\\/][^\\/]*$/, "");

  load();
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
        <button onclick={() => (fixing = !fixing)}>{fixing ? "Cancel" : "Fix match"}</button>
        {#if m.path}<button onclick={() => api.openPath(m!.path!)}>Open folder</button>{/if}
      </div>
    </div>
  </div>

  {#if fixing}
    <FixMatch
      media={m}
      ondone={(d) => { m = d; fixing = false; }}
    />
  {/if}

  <h2>{m.kind === "movie" ? "File" : "Episodes"}</h2>
  {#if m.episodes.length === 0}
    <p class="muted">No files yet.</p>
  {/if}
  <ul class="eps">
    {#each m.episodes as e (e.id)}
      <li class:missing={!e.file_path}>
        <span class="num">{m.kind === "movie" ? "▶" : `${e.season && e.season > 1 ? `S${e.season} ` : ""}E${e.number}`}</span>
        <span class="file" title={e.file_path ?? ""}>{e.file_path ? fileName(e.file_path) : "missing"}</span>
        {#if e.watched}<span class="tag">watched</span>{/if}
        {#if e.file_path}
          <button onclick={() => api.openPath(folderOf(e.file_path!))}>Folder</button>
        {/if}
      </li>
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
  .actions { display: flex; gap: 8px; margin-top: 12px; }

  .eps { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; max-width: 900px; }
  .eps li {
    display: flex; gap: 12px; align-items: center;
    background: var(--panel); border: 1px solid var(--border); border-radius: 6px; padding: 7px 12px;
  }
  .eps li.missing { opacity: 0.5; }
  .num { font-weight: 600; color: var(--accent); min-width: 54px; }
  .file { flex: 1; min-width: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; font-size: 13px; }
  .eps button { padding: 3px 10px; font-size: 12px; }
</style>
