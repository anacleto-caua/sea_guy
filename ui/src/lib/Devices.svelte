<script lang="ts">
  import { onDestroy } from "svelte";
  import { api, type DevicesView } from "./api";

  let { active = true }: { active?: boolean } = $props();

  let view = $state<DevicesView | null>(null);
  let error = $state("");
  let note = $state("");
  let busy = $state(false);
  // Joining: a nearby device picked from the list, or an address typed by hand.
  let host = $state("");
  let address = $state("");
  let code = $state("");

  export async function refresh() {
    try {
      view = await api.devices();
    } catch (e) {
      error = String(e);
    }
  }

  async function run(f: () => Promise<unknown>, done?: string) {
    busy = true;
    error = "";
    note = "";
    try {
      await f();
      if (done) note = done;
    } catch (e) {
      error = String(e);
    } finally {
      busy = false;
      await refresh();
    }
  }

  async function join() {
    const target = address.trim() || host;
    if (!target || code.trim().length !== 4) return;
    await run(async () => {
      const name = await api.pairJoin(target, code);
      note = `Paired with ${name}`;
      code = "";
      address = "";
    });
  }

  const short = (id: string) => id.slice(0, 8);

  refresh();
  const timer = setInterval(() => active && refresh(), 2000);
  onDestroy(() => clearInterval(timer));

  // The picked device stopped showing its code.
  $effect(() => {
    if (host && view && !view.hosts.some((h) => h.id === host)) host = "";
  });
</script>

{#if view?.enabled}
  <section class="devices">
    <h2>Paired devices</h2>
    {#if error}<p class="error">{error}</p>{/if}
    {#if note}<p class="ok">{note}</p>{/if}

    <p class="muted small">This device: <b>{view.name}</b> · {short(view.id ?? "")}</p>

    {#if view.devices.length}
      <ul>
        {#each view.devices as d (d.id)}
          <li>
            <span class="dot" class:on={d.online} title={d.online ? "connected" : "not connected"}></span>
            <span class="name">{d.name} <small class="muted">{short(d.id)}{d.state === "banned" ? " · banned" : ""}</small></span>
            {#if d.state === "paired"}
              <button disabled={busy} onclick={() => run(() => api.forgetDevice(d.id))}>Unpair</button>
              <button disabled={busy} onclick={() => run(() => api.banDevice(d.id))}>Ban</button>
            {:else}
              <button disabled={busy} onclick={() => run(() => api.forgetDevice(d.id))}>Lift ban</button>
            {/if}
          </li>
        {/each}
      </ul>
      <div class="actions">
        <button
          disabled={busy}
          onclick={() => run(async () => { note = `${await api.syncDevicesNow()} titles updated`; })}>Sync now</button>
      </div>
    {:else}
      <p class="muted small">No devices yet. Show a code here and type it on the other device, or the other way round.</p>
    {/if}

    <h2>Pair a device</h2>
    <div class="pair">
      <div>
        <h3>Show a code</h3>
        {#if view.code}
          <p class="code">{view.code}</p>
          <p class="muted small">Type it on the other device within 2 minutes.</p>
          <button disabled={busy} onclick={() => run(() => api.pairCancel())}>Cancel</button>
        {:else}
          <button disabled={busy} onclick={() => run(() => api.pairShowCode())}>Show code</button>
        {/if}
      </div>
      <div>
        <h3>Enter a code</h3>
        {#if view.hosts.length}
          {#each view.hosts as h (h.id)}
            <label class="check">
              <input type="radio" bind:group={host} value={h.id} />
              <span>{h.name} <small class="muted">{h.addr}</small></span>
            </label>
          {/each}
        {:else}
          <p class="muted small">No device nearby is showing a code.</p>
        {/if}
        <label>
          <span>…or its address <small class="muted">if it isn't listed, e.g. 192.168.1.5</small></span>
          <input bind:value={address} placeholder="optional" />
        </label>
        <form class="join" onsubmit={(e) => { e.preventDefault(); join(); }}>
          <input bind:value={code} inputmode="numeric" maxlength="4" placeholder="4 digits" />
          <button class="primary" type="submit" disabled={busy || code.trim().length !== 4 || !(host || address.trim())}>Pair</button>
        </form>
      </div>
    </div>
  </section>
{/if}

<style>
  .devices { max-width: 640px; display: flex; flex-direction: column; gap: 10px; margin-top: 24px; }
  ul { list-style: none; padding: 0; margin: 0; display: flex; flex-direction: column; gap: 6px; }
  li { display: flex; align-items: center; gap: 8px; }
  .name { flex: 1; }
  .dot { width: 8px; height: 8px; border-radius: 50%; background: var(--muted); }
  .dot.on { background: var(--ok); }
  .pair { display: grid; grid-template-columns: 1fr 1fr; gap: 16px; }
  .pair > div { display: flex; flex-direction: column; gap: 8px; align-items: flex-start; }
  h3 { margin: 0; font-size: 14px; }
  .code { font-size: 32px; letter-spacing: 8px; font-weight: 600; margin: 0; }
  label { display: flex; flex-direction: column; gap: 5px; }
  label.check { flex-direction: row; align-items: center; gap: 8px; }
  .join { display: flex; gap: 8px; }
  .join input { width: 8em; }
  .actions { display: flex; gap: 8px; }
  .error { color: var(--danger); margin: 0; }
  .ok { color: var(--ok); margin: 0; }
  .small { font-size: 12px; margin: 0; }
  @media (max-width: 600px) {
    .pair { grid-template-columns: 1fr; }
  }
</style>
