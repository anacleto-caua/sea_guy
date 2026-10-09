<script lang="ts">
  import { api, type TorznabIndexer } from "./api";

  let { indexers = $bindable() }: { indexers: TorznabIndexer[] } = $props();

  let status = $state<Record<number, string>>({});

  function add() {
    indexers.push({
      name: `Indexer ${indexers.length + 1}`,
      url: "",
      api_key: "",
      enabled: true,
      movie_categories: [2000],
      tv_categories: [5000],
      anime_categories: [5070],
    });
  }

  const cats = (v: number[]) => v.join(", ");
  const parseCats = (s: string) =>
    s.split(",").map((x) => parseInt(x.trim(), 10)).filter((n) => Number.isFinite(n) && n > 0);

  async function test(i: number) {
    status[i] = "testing…";
    try {
      await api.testTorznab($state.snapshot(indexers[i]));
      status[i] = "✓ works";
    } catch (e) {
      status[i] = `✕ ${e}`;
    }
  }
</script>

{#each indexers as ix, i}
  <div class="ix">
    <div class="row top">
      <label class="check"><input type="checkbox" bind:checked={ix.enabled} /> on</label>
      <input class="name" bind:value={ix.name} placeholder="Name" />
      <button type="button" onclick={() => test(i)}>Test</button>
      <button type="button" class="danger" onclick={() => indexers.splice(i, 1)}>Remove</button>
      {#if status[i]}<span class="st" class:bad={status[i].startsWith("✕")}>{status[i]}</span>{/if}
    </div>
    <input bind:value={ix.url} placeholder="Torznab URL, e.g. http://127.0.0.1:9117/api/v2.0/indexers/all/results/torznab/" />
    <input bind:value={ix.api_key} type="password" placeholder="API key" />
    <div class="row cats">
      <label>Movies <input value={cats(ix.movie_categories)} onchange={(e) => (ix.movie_categories = parseCats(e.currentTarget.value))} /></label>
      <label>TV <input value={cats(ix.tv_categories)} onchange={(e) => (ix.tv_categories = parseCats(e.currentTarget.value))} /></label>
      <label>Anime <input value={cats(ix.anime_categories)} onchange={(e) => (ix.anime_categories = parseCats(e.currentTarget.value))} /></label>
    </div>
  </div>
{/each}
<button type="button" onclick={add}>+ Add Torznab indexer</button>

<style>
  .ix { display: flex; flex-direction: column; gap: 6px; padding: 10px; border: 1px solid var(--border); border-radius: 6px; background: var(--panel); }
  .row { display: flex; gap: 8px; align-items: center; }
  .top .name { flex: 1; }
  .check { display: flex; gap: 4px; align-items: center; font-size: 13px; }
  .cats label { display: flex; flex-direction: column; gap: 3px; font-size: 12px; color: var(--muted); flex: 1; }
  .danger { border-color: var(--danger); color: var(--danger); }
  .st { font-size: 12px; color: var(--ok); max-width: 260px; overflow: hidden; text-overflow: ellipsis; white-space: nowrap; }
  .st.bad { color: var(--danger); }
</style>
