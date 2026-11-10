<script lang="ts">
  import { untrack } from "svelte";
  import { api, type DeletePlan } from "./api";
  import Confirm from "./Confirm.svelte";

  // Asks the core what a delete would remove (dry run), shows it, and only
  // deletes once confirmed. With `episodeId` it deletes that episode alone.
  let {
    mediaId,
    episodeId = null,
    title,
    ondone,
    oncancel,
  }: {
    mediaId: number;
    episodeId?: number | null;
    title: string;
    ondone: (plan: DeletePlan) => void;
    oncancel: () => void;
  } = $props();

  let plan = $state<DeletePlan | null>(null);
  let error = $state("");
  let busy = $state(false);
  // Whole entries: put it on Watch later (or keep it there) while deleting. Off unless it's already on the list.
  let later = $state(false);

  const call = (dryRun: boolean) =>
    episodeId != null
      ? api.deleteEpisode(episodeId, dryRun)
      : api.deleteMedia(mediaId, dryRun, dryRun ? null : later);

  untrack(() => call(true))
    .then((p) => {
      plan = p;
      later = p.watchlist;
    })
    .catch((e) => (error = String(e)));

  async function confirm() {
    if (!plan) return;
    busy = true;
    error = "";
    try {
      ondone(await call(false));
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
    }
  }

  const fileName = (p: string) => p.split(/[\\/]/).pop() ?? p;
</script>

{#if plan || error}
  <Confirm title={`Delete ${title}?`} {busy} onconfirm={confirm} {oncancel}>
    {#if error}<p class="error">{error}</p>{/if}
    {#if plan}
      {#if plan.files.length}
        <p>These files are deleted from disk:</p>
        <ul>{#each plan.files as f}<li title={f}>{fileName(f)}</li>{/each}</ul>
      {:else}
        <p>No files on disk.</p>
      {/if}
      {#if plan.torrents.length}
        <p>These torrents are removed, along with their downloaded files (seeding stops):</p>
        <ul>{#each plan.torrents as t}<li>{t}</li>{/each}</ul>
      {/if}
      {#if plan.kept_torrents.length}
        <p class="warn">
          Kept, because other episodes still come from it:
          {plan.kept_torrents.join(", ")}. Its copy of this episode stays on disk until those are deleted too.
        </p>
      {/if}
      {#if plan.skipped.length}
        <p class="warn">Outside the library, so left alone:</p>
        <ul>{#each plan.skipped as f}<li title={f}>{f}</li>{/each}</ul>
      {/if}
      {#if episodeId == null}
        <label class="check">
          <input type="checkbox" bind:checked={later} />
          <span>{plan.watchlist ? "Keep it on Watch later" : "Add it to Watch later"}</span>
        </label>
        <p class="muted">
          {plan.followed
            ? "It stays in the Library because you follow it."
            : later
              ? "It stays in the Library under Watch later."
              : "It leaves the Library. Its watch history is kept, so it comes back as it was if you get it again."}
        </p>
      {/if}
    {/if}
  </Confirm>
{/if}

<style>
  p { margin: 0 0 6px; }
  ul { margin: 0 0 10px; padding-left: 18px; max-height: 180px; overflow: auto; }
  li { white-space: nowrap; overflow: hidden; text-overflow: ellipsis; }
  .warn { color: #e0b252; }
  .error { color: var(--danger); }
  .check { display: flex; gap: 8px; align-items: center; margin: 10px 0 6px; cursor: pointer; }
</style>
