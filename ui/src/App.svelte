<script lang="ts">
  import Search from "./routes/Search.svelte";
  import Library from "./routes/Library.svelte";
  import Downloads from "./routes/Downloads.svelte";
  import SettingsPage from "./routes/Settings.svelte";

  const pages = [
    { id: "library", label: "Library", component: Library },
    { id: "search", label: "Search", component: Search },
    { id: "downloads", label: "Downloads", component: Downloads },
    { id: "settings", label: "Settings", component: SettingsPage },
  ] as const;

  let current = $state<(typeof pages)[number]["id"]>("library");
</script>

<div class="shell">
  <nav>
    <div class="brand">sea_guy</div>
    {#each pages as p}
      <button class:active={current === p.id} onclick={() => (current = p.id)}>{p.label}</button>
    {/each}
  </nav>
  <!-- Every page stays mounted so switching tabs keeps searches, filters and scroll. -->
  {#each pages as p (p.id)}
    <main hidden={current !== p.id}>
      <p.component active={current === p.id} />
    </main>
  {/each}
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
  main[hidden] { display: none; }

  /* Phones: tabs along the bottom, content full width. */
  @media (max-width: 700px) {
    .shell { grid-template-columns: 1fr; grid-template-rows: 1fr auto; }
    nav {
      grid-row: 2;
      flex-direction: row;
      justify-content: space-around;
      padding: 6px 4px calc(6px + env(safe-area-inset-bottom));
      border-right: none;
      border-top: 1px solid var(--border);
    }
    .brand { display: none; }
    nav button { text-align: center; flex: 1; padding: 8px 4px; }
    main { padding: 16px; }
  }
</style>
