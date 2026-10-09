<script lang="ts">
  import { onDestroy } from "svelte";
  import {
    api,
    formatDuration,
    formatEta,
    formatSize,
    formatSpeed,
    type DownloadView,
    type EngineStatus,
    type SessionInfo,
  } from "../lib/api";

  let { active = true }: { active?: boolean } = $props();

  let downloads = $state<DownloadView[]>([]);
  let status = $state<EngineStatus | null>(null);
  let session = $state<SessionInfo | null>(null);
  let error = $state("");
  let confirming = $state<string | null>(null);

  async function refresh() {
    try {
      [downloads, status, session] = await Promise.all([api.listDownloads(), api.engineStatus(), api.sessionInfo()]);
    } catch (e) {
      error = String(e);
    }
  }

  async function act(fn: () => Promise<void>) {
    error = "";
    try {
      await fn();
    } catch (e) {
      error = String(e);
    }
    refresh();
  }

  const anyRunning = $derived(downloads.some((d) => d.state === "downloading" || d.state === "seeding" || d.state === "initializing"));
  const anyPaused = $derived(downloads.some((d) => d.state === "paused"));

  refresh();
  const timer = setInterval(() => active && refresh(), 1000);
  onDestroy(() => clearInterval(timer));
</script>

<div class="head">
  <h1>Downloads</h1>
  <div class="head-actions">
    {#if anyPaused}
      <button onclick={() => act(async () => { await api.resumeAll(); })}>▶ Resume all</button>
    {/if}
    <button class="danger" disabled={!anyRunning} title="Pause every torrent (downloads and seeding)" onclick={() => act(async () => { await api.pauseAll(); })}>
      ■ Stop all
    </button>
  </div>
</div>

{#if status}
  <div class="status {status.kind}">
    {#if status.kind === "running"}
      ● Engine running
      {#if session}
        <span class="muted">
          · ↓ {formatSpeed(session.down_speed) || "0 B/s"} · ↑ {formatSpeed(session.up_speed) || "0 B/s"}
          · up {formatDuration(session.uptime_secs)}
          · this session ↓ {formatSize(session.fetched_bytes)} ↑ {formatSize(session.uploaded_bytes)}
          · {session.peers} peer{session.peers === 1 ? "" : "s"}
        </span>
      {/if}
    {:else if status.kind === "blocked"}
      ■ Torrents stopped: {status.reason}. They resume automatically when it's back.
    {:else if status.kind === "failed"}
      ✕ Engine failed: {status.error}. Fix it in Settings and save.
    {:else if status.kind === "starting"}
      … Engine starting
    {:else}
      Engine stopped
    {/if}
  </div>
{/if}

{#if error}<p class="error">{error}</p>{/if}

{#if downloads.length === 0}
  <p class="muted">Nothing here yet. Use Search and press Download.</p>
{/if}

<ul>
  {#each downloads as d (d.info_hash)}
    <li>
      <div class="top">
        <div class="name" title={d.name}>{d.name}</div>
        <span class="state {d.state}">{d.state}</span>
      </div>
      <div class="bar"><div class="fill {d.state}" style="width: {(d.progress * 100).toFixed(1)}%"></div></div>
      <div class="meta">
        <span>{(d.progress * 100).toFixed(1)}%</span>
        <span class="muted">{formatSize(d.done_bytes)} / {formatSize(d.total_bytes)}</span>
        {#if d.down_speed}<span>↓ {formatSpeed(d.down_speed)}</span>{/if}
        {#if d.up_speed}<span class="muted">↑ {formatSpeed(d.up_speed)}</span>{/if}
        {#if d.eta_secs != null}<span class="muted">ETA {formatEta(d.eta_secs)}</span>{/if}
        {#if d.state === "downloading" || d.state === "seeding"}<span class="muted">{d.peers} peer{d.peers === 1 ? "" : "s"}</span>{/if}
      </div>
      <div class="meta stats">
        <span title="Uploaded in total, across every time the app was open">↑ {formatSize(d.uploaded_total)} uploaded</span>
        <span title="Uploaded / size, across sessions">ratio {d.total_ratio.toFixed(2)}</span>
        <span title="Time spent downloading or seeding">active {formatDuration(d.active_secs)}</span>
        {#if d.added_at}<span title="Added (UTC)">added {d.added_at.slice(0, 16)}</span>{/if}
        {#if d.imported_at}
          <span class="ok">✓ in library</span>
        {:else if d.import_error}
          <span class="error" title={d.import_error}>import failed</span>
          <button onclick={() => act(() => api.retryImport(d.info_hash))}>Retry import</button>
        {/if}
      </div>
      <div class="meta">
        <span class="spacer"></span>
        <button onclick={() => api.openPath(d.path)}>Open folder</button>
        {#if d.state === "paused"}
          <button onclick={() => act(() => api.resumeDownload(d.info_hash))}>Resume</button>
        {:else if d.state !== "blocked"}
          <button onclick={() => act(() => api.pauseDownload(d.info_hash))}>Pause</button>
        {/if}
        {#if confirming === d.info_hash}
          <button onclick={() => act(() => api.removeDownload(d.info_hash, false)).then(() => (confirming = null))}>Keep files</button>
          <button class="danger" onclick={() => act(() => api.removeDownload(d.info_hash, true)).then(() => (confirming = null))}>Delete files</button>
          <button onclick={() => (confirming = null)}>Cancel</button>
        {:else}
          <button onclick={() => (confirming = d.info_hash)}>Remove</button>
        {/if}
      </div>
      {#if d.error}<div class="error small">{d.error}</div>{/if}
    </li>
  {/each}
</ul>

<style>
  .head { display: flex; justify-content: space-between; align-items: center; max-width: 900px; margin-bottom: 8px; }
  .head h1 { margin: 0; }
  .head-actions { display: flex; gap: 8px; }
  .stats { margin-top: 4px; color: var(--muted); font-size: 12px; }
  .ok { color: var(--ok); }
  .status {
    padding: 10px 14px;
    border-radius: var(--radius);
    border: 1px solid var(--border);
    background: var(--panel);
    margin-bottom: 16px;
    max-width: 900px;
  }
  .status.running { border-color: color-mix(in srgb, var(--ok) 50%, var(--border)); color: var(--ok); }
  .status.blocked, .status.failed { border-color: var(--danger); color: var(--danger); }

  ul { list-style: none; margin: 0; padding: 0; display: flex; flex-direction: column; gap: 8px; max-width: 900px; }
  li { background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius); padding: 12px 14px; }
  .top { display: flex; justify-content: space-between; gap: 12px; align-items: baseline; }
  .name { font-weight: 600; white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .state { font-size: 12px; text-transform: uppercase; letter-spacing: 0.04em; color: var(--muted); }
  .state.downloading { color: var(--accent); }
  .state.seeding { color: var(--ok); }
  .state.error, .state.blocked { color: var(--danger); }

  .bar { height: 6px; background: var(--panel-2); border-radius: 3px; overflow: hidden; margin: 8px 0; }
  .fill { height: 100%; background: var(--accent); transition: width 0.4s; }
  .fill.seeding { background: var(--ok); }
  .fill.paused, .fill.blocked { background: var(--muted); }

  .meta { display: flex; gap: 14px; align-items: center; font-size: 13px; flex-wrap: wrap; }
  .meta button { padding: 4px 10px; font-size: 12px; }
  .spacer { flex: 1; }
  .danger { border-color: var(--danger); color: var(--danger); }
  .error { color: var(--danger); }
  .small { font-size: 12px; margin-top: 6px; }
</style>
