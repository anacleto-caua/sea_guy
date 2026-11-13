<script lang="ts">
  import { formatAge, formatEpisodes, formatSize, type SearchResult } from "./api";

  // One torrent search result with Download / ☆ Later / Copy magnet. The
  // page decides what those do (raw search vs. a picked title).
  let {
    r,
    ondownload,
    onlater,
  }: {
    r: SearchResult;
    ondownload: () => Promise<unknown>;
    onlater: () => Promise<unknown>;
  } = $props();

  // "adding" | "added" | error text
  let grabbing = $state("");
  // "saving" | "saved" | error text
  let saving = $state("");
  let copied = $state(false);
  const rel = $derived(r.release);
  const hasLink = $derived(!!(r.magnet || r.torrent_url));

  async function grab() {
    grabbing = "adding";
    try {
      await ondownload();
      grabbing = "added";
    } catch (e) {
      grabbing = String(e);
    }
  }

  async function later() {
    saving = "saving";
    try {
      await onlater();
      saving = "saved";
    } catch (e) {
      saving = String(e);
    }
  }

  async function copyMagnet() {
    if (!r.magnet) return;
    await navigator.clipboard.writeText(r.magnet);
    copied = true;
    setTimeout(() => (copied = false), 1500);
  }
</script>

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
    {#if grabbing === "added"}
      <button disabled>✓ Added</button>
    {:else}
      <button class="primary" onclick={grab} disabled={grabbing === "adding" || !hasLink}>
        {grabbing === "adding" ? "Fetching…" : "Download"}
      </button>
    {/if}
    <button
      class="later"
      title="Save to Watch later in the Library without downloading it now"
      onclick={later}
      disabled={saving === "saving" || saving === "saved" || !hasLink}
    >
      {saving === "saved" ? "✓ Saved" : saving === "saving" ? "Saving…" : "☆ Later"}
    </button>
    {#if saving && !["saving", "saved"].includes(saving)}
      <span class="err" title={saving}>save failed</span>
    {/if}
    <button class="link" onclick={copyMagnet} disabled={!r.magnet}>{copied ? "Copied" : "Copy magnet"}</button>
    {#if grabbing && !["adding", "added"].includes(grabbing)}
      <span class="err" title={grabbing}>failed</span>
    {/if}
    <span class="score muted" title="profile score">{r.score}</span>
  </div>
</li>

<style>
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
  .tag.nosubs { color: #e0b252; border-color: #e0b252; }
  .stats { display: flex; flex-direction: column; gap: 3px; font-size: 13px; }
  .seeds { color: var(--ok); font-weight: 600; }
  .actions { display: flex; flex-direction: column; align-items: flex-end; gap: 4px; }
  .score { font-size: 11px; }
  .later { padding: 3px 10px; font-size: 12px; }
  .link { background: none; border: none; padding: 0; font-size: 12px; color: var(--muted); }
  .link:hover { color: var(--accent); }
  .err { color: var(--danger); font-size: 12px; cursor: help; }
  /* Phones: title on top, then stats, then a row of buttons. */
  @media (max-width: 700px) {
    li { grid-template-columns: minmax(0, 1fr); gap: 8px; padding: 12px; }
    .title { white-space: normal; }
    .stats { flex-direction: row; flex-wrap: wrap; gap: 4px 14px; }
    .actions { flex-direction: row; flex-wrap: wrap; align-items: center; gap: 8px; }
    .later, .link { font-size: 14px; }
    .link { padding: 0 8px; }
  }
</style>
