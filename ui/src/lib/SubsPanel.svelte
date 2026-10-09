<script lang="ts">
  import { api, type SubtitleHit } from "./api";

  let { episodeId, onclose }: { episodeId: number; onclose: () => void } = $props();

  let hits = $state<SubtitleHit[] | null>(null);
  let error = $state("");
  let saved = $state<Record<number, string>>({});
  let busy = $state<number | null>(null);

  async function search() {
    error = "";
    try {
      hits = await api.findSubtitles(episodeId);
    } catch (e) {
      error = String(e);
      hits = [];
    }
  }

  async function get(h: SubtitleHit) {
    busy = h.file_id;
    error = "";
    try {
      saved[h.file_id] = await api.downloadSubtitle(episodeId, h.file_id, h.language);
    } catch (e) {
      error = String(e);
    } finally {
      busy = null;
    }
  }

  search();
</script>

<div class="panel">
  <div class="head">
    <b>Subtitles</b>
    <span class="muted">saved next to the video; mpv picks them up automatically</span>
    <button class="close" onclick={onclose}>✕</button>
  </div>
  {#if error}<p class="error">{error}</p>{/if}
  {#if hits === null}
    <p class="muted">Searching OpenSubtitles…</p>
  {:else if hits.length === 0 && !error}
    <p class="muted">Nothing found in your subtitle languages.</p>
  {:else}
    <ul>
      {#each hits.slice(0, 15) as h (h.file_id)}
        <li>
          <span class="lang">{h.language}</span>
          <span class="rel" title={h.release}>{h.release || h.file_name || "untitled"}</span>
          {#if h.hash_match}<span class="tag accent" title="Made for this exact file">exact</span>{/if}
          {#if h.trusted}<span class="tag">trusted</span>{/if}
          {#if h.hearing_impaired}<span class="tag">SDH</span>{/if}
          {#if h.machine_translated}<span class="tag warn">machine</span>{/if}
          <span class="muted dl">{h.downloads}↓</span>
          {#if saved[h.file_id]}
            <span class="ok" title={saved[h.file_id]}>✓ saved</span>
          {:else}
            <button disabled={busy !== null} onclick={() => get(h)}>{busy === h.file_id ? "…" : "Download"}</button>
          {/if}
        </li>
      {/each}
    </ul>
  {/if}
</div>

<style>
  .panel { background: var(--panel-2); border: 1px solid var(--border); border-radius: 6px; padding: 10px 12px; margin: 2px 0 6px 44px; }
  .head { display: flex; gap: 10px; align-items: baseline; font-size: 13px; margin-bottom: 6px; }
  .close { margin-left: auto; padding: 0 8px; background: none; border: none; color: var(--muted); }
  .error { color: var(--danger); font-size: 13px; }
  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 4px; }
  li { display: flex; gap: 8px; align-items: center; font-size: 13px; }
  .lang { font-weight: 600; color: var(--accent); min-width: 44px; }
  .rel { flex: 1; min-width: 0; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .tag { margin: 0; }
  .tag.warn { color: #e0b252; border-color: #e0b252; }
  .dl { font-size: 12px; min-width: 52px; text-align: right; }
  .ok { color: var(--ok); }
  li button { padding: 2px 10px; font-size: 12px; }
</style>
