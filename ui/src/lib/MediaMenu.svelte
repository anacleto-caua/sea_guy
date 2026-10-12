<script lang="ts">
  import { untrack } from "svelte";
  import { api, nextEpisode, playLabel, type MediaDetail, type MediaSummary } from "./api";

  // Right-click menu on a Library card: everything the show page offers.
  // Panels with forms (languages, fix match) open the show page on them.
  let {
    item,
    x,
    y,
    onclose,
    onopen,
    ondelete,
    onchanged,
    onerror,
  }: {
    item: MediaSummary;
    x: number;
    y: number;
    onclose: () => void;
    onopen: (item: MediaSummary, panel: "langs" | "fix" | null) => void;
    ondelete: (item: MediaSummary) => void;
    onchanged: () => void;
    onerror: (message: string) => void;
  } = $props();

  let m = $state<MediaDetail | null>(null);
  let el = $state<HTMLDivElement>();
  let left = $state(untrack(() => x));
  let top = $state(untrack(() => y));

  untrack(() => api.libraryGet(item.id))
    .then((d) => (m = d))
    .catch((e) => onerror(String(e)));

  // Keep the whole menu on screen; it grows once the details load.
  $effect(() => {
    void m;
    if (!el) return;
    const r = el.getBoundingClientRect();
    left = Math.max(4, Math.min(x, window.innerWidth - r.width - 4));
    top = Math.max(4, Math.min(y, window.innerHeight - r.height - 4));
  });

  const next = $derived(m ? nextEpisode(m) : null);
  const hasFiles = $derived(m?.episodes.some((e) => e.file_path) ?? false);

  /** Act before closing: closing unmounts the menu. */
  function then(fn: () => void) {
    fn();
    onclose();
  }

  /** Close, run an API action, and refresh the Library. */
  async function act(fn: () => Promise<unknown>) {
    onclose();
    try {
      await fn();
    } catch (e) {
      onerror(String(e));
    }
    onchanged();
  }

  function onpointerdown(e: PointerEvent) {
    if (el && !el.contains(e.target as Node)) onclose();
  }
  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Escape") onclose();
  }
</script>

<svelte:window {onpointerdown} {onkeydown} onblur={onclose} onresize={onclose} />
<svelte:document onscrollcapture={onclose} />

<div class="menu" role="menu" tabindex="-1" bind:this={el} style="left: {left}px; top: {top}px" oncontextmenu={(e) => e.preventDefault()}>
  <div class="head" title={item.title}>{item.title}</div>
  {#if !m}
    <div class="muted loading">Loading…</div>
  {:else}
    {#if next}
      <button role="menuitem" class="play" onclick={() => act(() => api.playEpisode(next!.id))}>{playLabel(next, m.kind)}</button>
    {:else if hasFiles}
      <div class="muted loading">All watched</div>
    {/if}
    <button role="menuitem" onclick={() => then(() => onopen(item, null))}>Open</button>
    <hr />
    {#if m.kind !== "movie"}
      <button role="menuitem" onclick={() => act(() => api.setFollowed(m!.id, !m!.followed))}>
        {m.followed ? "★ Unfollow" : "☆ Follow"}
      </button>
    {/if}
    <button role="menuitem" onclick={() => act(() => api.setWatchLater(m!.id, !m!.watchlist))}>
      {m.watchlist ? "Remove from Watch later" : "☆ Watch later"}
    </button>
    <button role="menuitem" onclick={() => then(() => onopen(item, "langs"))}>Languages…</button>
    <button role="menuitem" onclick={() => then(() => onopen(item, "fix"))}>Fix match…</button>
    {#if m.path}
      <button role="menuitem" onclick={() => then(() => api.openPath(m!.path!).catch((e) => onerror(String(e))))}>
        Open folder
      </button>
    {/if}
    {#if hasFiles}
      <hr />
      <button role="menuitem" class="danger" onclick={() => then(() => ondelete(item))}>Delete…</button>
    {/if}
  {/if}
</div>

<style>
  .menu {
    position: fixed; z-index: 90; min-width: 220px; max-width: 320px;
    background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius);
    padding: 4px; box-shadow: 0 8px 28px rgba(0, 0, 0, 0.5);
    display: flex; flex-direction: column;
  }
  .head {
    font-weight: 600; font-size: 13px; padding: 6px 10px 6px;
    white-space: nowrap; overflow: hidden; text-overflow: ellipsis; color: var(--muted);
  }
  .loading { padding: 6px 10px; font-size: 13px; }
  button { text-align: left; background: none; border: 1px solid transparent; padding: 7px 10px; border-radius: 5px; }
  button:hover { background: var(--panel-2); border-color: transparent; }
  .play { color: var(--accent); font-weight: 600; }
  .danger { color: var(--danger); }
  hr { border: none; border-top: 1px solid var(--border); margin: 4px 2px; width: auto; }
</style>
