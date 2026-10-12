<script lang="ts">
  import type { Snippet } from "svelte";

  // In-app "are you sure?" dialog; window.confirm isn't dependable in the webview.
  let {
    title,
    confirmLabel = "Delete",
    busy = false,
    onconfirm,
    oncancel,
    children,
  }: {
    title: string;
    confirmLabel?: string;
    busy?: boolean;
    onconfirm: () => void;
    oncancel: () => void;
    children?: Snippet;
  } = $props();

  function onkeydown(e: KeyboardEvent) {
    if (e.key === "Escape" && !busy) oncancel();
  }
</script>

<svelte:window {onkeydown} />

<div class="backdrop" role="presentation" onclick={(e) => { if (e.target === e.currentTarget && !busy) oncancel(); }}>
  <div class="dialog" role="alertdialog" aria-modal="true" aria-label={title}>
    <h3>{title}</h3>
    <div class="body">{@render children?.()}</div>
    <div class="buttons">
      <button onclick={oncancel} disabled={busy}>Cancel</button>
      <!-- svelte-ignore a11y_autofocus -->
      <button class="danger" onclick={onconfirm} disabled={busy} autofocus>{busy ? "Working…" : confirmLabel}</button>
    </div>
  </div>
</div>

<style>
  .backdrop {
    position: fixed; inset: 0; z-index: 100;
    background: rgba(0, 0, 0, 0.6);
    display: grid; place-items: center; padding: 16px;
  }
  .dialog {
    background: var(--panel); border: 1px solid var(--border); border-radius: var(--radius);
    padding: 20px 22px; width: min(560px, 100%); max-height: 80vh; display: flex; flex-direction: column;
  }
  h3 { margin: 0 0 12px; font-size: 17px; }
  .body { overflow: auto; font-size: 13px; line-height: 1.5; }
  .buttons { display: flex; justify-content: flex-end; gap: 8px; margin-top: 18px; }
  .danger { background: var(--danger); border-color: var(--danger); color: #1a0606; font-weight: 600; }
</style>
