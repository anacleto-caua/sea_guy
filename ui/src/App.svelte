<script lang="ts">
  import Search from "./routes/Search.svelte";
  import Library from "./routes/Library.svelte";
  import Downloads from "./routes/Downloads.svelte";
  import SettingsPage from "./routes/Settings.svelte";
  import { nav, type Tab } from "./lib/nav.svelte";

  const pages = [
    { id: "library", label: "Library", component: Library },
    { id: "search", label: "Search", component: Search },
    { id: "downloads", label: "Downloads", component: Downloads },
    { id: "settings", label: "Settings", component: SettingsPage },
  ] as const;

  // Clicking the open Library tab again leaves the show page, like a home button.
  function select(id: Tab) {
    nav.go(id === "library" && nav.loc.tab === "library" ? { media: null } : { tab: id });
  }

  // Mouse back/forward (buttons 3/4). Default prevented on both press and
  // release, or the webview tries its own history navigation.
  function onmouse(e: MouseEvent) {
    if (e.button !== 3 && e.button !== 4) return;
    e.preventDefault();
    if (e.type === "mouseup") {
      if (e.button === 3) nav.back();
      else nav.forward();
    }
  }
</script>

<svelte:window onmousedown={onmouse} onmouseup={onmouse} />

<div class="shell">
  <nav>
    <div class="brand">sea_guy</div>
    {#each pages as p}
      <button class:active={nav.loc.tab === p.id} onclick={() => select(p.id)}>{p.label}</button>
    {/each}
  </nav>
  <!-- Every page stays mounted so switching tabs keeps searches, filters and scroll. -->
  {#each pages as p (p.id)}
    <main hidden={nav.loc.tab !== p.id}>
      <p.component active={nav.loc.tab === p.id} />
    </main>
  {/each}
</div>

<style>
  .shell { display: grid; grid-template-columns: 220px 1fr; height: 100%; }
  nav {
    background: var(--panel);
    border-right: 1px solid var(--border);
    padding: 20px 12px;
    display: flex;
    flex-direction: column;
    gap: 6px;
  }
  .brand { font-weight: 700; font-size: 20px; padding: 4px 14px 20px; color: var(--accent); }
  nav button { text-align: left; background: none; border: 1px solid transparent; font-size: 16px; padding: 11px 14px; }
  nav button.active { background: var(--panel-2); border-color: var(--border); }
  @media (min-width: 2000px) {
    .shell { grid-template-columns: 260px 1fr; }
    .brand { font-size: 23px; }
    nav button { font-size: 18px; padding: 13px 16px; }
  }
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
    nav button { text-align: center; flex: 1; min-height: 52px; padding: 6px 2px; font-size: 15px; }
    main { padding: 16px 16px 24px; }
  }
</style>
