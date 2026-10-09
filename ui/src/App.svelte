<script lang="ts">
  import Search from "./routes/Search.svelte";
  import Library from "./routes/Library.svelte";
  import Downloads from "./routes/Downloads.svelte";
  import SettingsPage from "./routes/Settings.svelte";

  const pages = [
    { id: "search", label: "Search", component: Search },
    { id: "library", label: "Library", component: Library },
    { id: "downloads", label: "Downloads", component: Downloads },
    { id: "settings", label: "Settings", component: SettingsPage },
  ] as const;

  let current = $state<(typeof pages)[number]["id"]>("search");
  const Page = $derived(pages.find((p) => p.id === current)!.component);
</script>

<div class="shell">
  <nav>
    <div class="brand">sea_guy</div>
    {#each pages as p}
      <button class:active={current === p.id} onclick={() => (current = p.id)}>{p.label}</button>
    {/each}
  </nav>
  <main>
    <Page />
  </main>
</div>

<style>
  .shell { display: grid; grid-template-columns: 180px 1fr; height: 100%; }
  nav {
    background: var(--panel);
    border-right: 1px solid var(--border);
    padding: 16px 10px;
    display: flex;
    flex-direction: column;
    gap: 4px;
  }
  .brand { font-weight: 700; font-size: 17px; padding: 4px 10px 16px; color: var(--accent); }
  nav button { text-align: left; background: none; border: 1px solid transparent; }
  nav button.active { background: var(--panel-2); border-color: var(--border); }
  main { overflow: auto; padding: 24px 28px; }
</style>
