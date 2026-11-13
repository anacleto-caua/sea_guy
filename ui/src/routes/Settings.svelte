<script lang="ts">
  import { api, type AppInfo, type IndexerId, type NetInterface, type Settings } from "../lib/api";
  import TorznabEditor from "../lib/TorznabEditor.svelte";
  import Devices from "../lib/Devices.svelte";

  // The form keeps unsaved edits across tab switches; only Devices polls.
  let { active = true }: { active?: boolean } = $props();
  let devicesView: Devices | undefined = $state();

  let s = $state<Settings | null>(null);
  let info = $state<AppInfo | null>(null);
  let interfaces = $state<NetInterface[]>([]);
  let mpvFound = $state<string | null>(null);

  const builtins: { id: IndexerId; name: string; covers: string }[] = [
    { id: "nyaa", name: "nyaa", covers: "anime" },
    { id: "animetosho", name: "AnimeTosho", covers: "anime, nyaa mirror" },
    { id: "yts", name: "YTS", covers: "movies, small encodes" },
    { id: "apibay", name: "The Pirate Bay", covers: "movies, TV" },
    { id: "knaben", name: "Knaben", covers: "meta-search: movies, TV, anime" },
    { id: "bitsearch", name: "BitSearch", covers: "movies, TV" },
    { id: "torrentscsv", name: "Torrents-CSV", covers: "movies, TV" },
  ];
  let status = $state("");
  let error = $state("");

  // Comma-separated editing for list fields.
  let audio = $state("");
  let subs = $state("");
  let preferred = $state("");
  let blocked = $state("");

  async function load() {
    try {
      [s, info, interfaces, mpvFound] = await Promise.all([
        api.getSettings(),
        api.appInfo(),
        api.listInterfaces(),
        api.mpvLocation(),
      ]);
      audio = s.audio_langs.join(", ");
      subs = s.sub_langs.join(", ");
      preferred = s.profile.preferred_groups.join(", ");
      blocked = s.profile.blocked_groups.join(", ");
    } catch (e) {
      error = String(e);
    }
  }

  const splitList = (v: string) => v.split(",").map((x) => x.trim()).filter(Boolean);
  const splitLangs = (v: string) => splitList(v).map((x) => x.toLowerCase());

  async function save() {
    if (!s) return;
    error = "";
    s.audio_langs = splitLangs(audio);
    s.sub_langs = splitLangs(subs);
    s.profile.preferred_groups = splitList(preferred);
    s.profile.blocked_groups = splitList(blocked);
    s.bind_interface = s.bind_interface?.trim() || null;
    s.tmdb_api_key = s.tmdb_api_key?.trim() || null;
    s.mpv_path = s.mpv_path?.trim() || null;
    s.opensubtitles_api_key = s.opensubtitles_api_key?.trim() || null;
    s.device_name = s.device_name?.trim() || null;
    // An emptied number input binds as null/""; both mean "no cap".
    if (!s.movie_profile.max_size_gb) s.movie_profile.max_size_gb = null;
    try {
      await api.saveSettings($state.snapshot(s));
      status = "Saved";
      devicesView?.refresh();
      setTimeout(() => (status = ""), 2000);
    } catch (e) {
      error = String(e);
    }
  }

  load();
</script>

<h1>Settings</h1>

{#if error}<p class="error">{error}</p>{/if}

{#if s}
  <form onsubmit={(e) => { e.preventDefault(); save(); }}>
    <h2>Library</h2>
    <label>
      <span>Library folder</span>
      <input bind:value={s.library_dir} />
    </label>

    <label class="check">
      <input type="checkbox" bind:checked={s.auto_import} />
      <span>Import finished downloads into Anime/ and Movies/ automatically (hardlinked; torrents keep seeding)</span>
    </label>

    <label>
      <span>Check followed shows every (minutes) <small class="muted">only while the app is open · 0 = off</small></span>
      <input type="number" min="0" bind:value={s.follow_interval_min} />
    </label>

    <h2>Playback</h2>
    <label>
      <span>Audio languages <small class="muted">in order, e.g. jpn, eng</small></span>
      <input bind:value={audio} />
    </label>
    <label>
      <span>Subtitle languages <small class="muted">in order, e.g. eng, por · full dialogue is preferred over Signs & Songs</small></span>
      <input bind:value={subs} />
    </label>
    <label class="check">
      <input type="checkbox" bind:checked={s.signs_overlay} />
      <span>When a release has a separate Signs & Songs track, show it on top of the dialogue subtitles</span>
    </label>

    <label>
      <span>mpv path <small class="muted">{mpvFound ? `using ${mpvFound}` : "mpv not found: install it or set the path"}</small></span>
      <input bind:value={s.mpv_path} placeholder="auto-detect" />
    </label>

    <h2>Release preferences</h2>
    <div class="row">
      <label>
        <span>Preferred resolution</span>
        <select bind:value={s.profile.resolution}>
          <option value={2160}>2160p</option>
          <option value={1080}>1080p</option>
          <option value={720}>720p</option>
          <option value={480}>480p</option>
        </select>
      </label>
      <label>
        <span>Minimum seeders</span>
        <input type="number" min="0" bind:value={s.profile.min_seeders} />
      </label>
    </div>
    <label class="check">
      <input type="checkbox" bind:checked={s.profile.prefer_dual_audio} />
      <span>Prefer dual-audio releases</span>
    </label>
    <label class="check">
      <input type="checkbox" bind:checked={s.profile.prefer_hevc} />
      <span>Prefer HEVC / x265 (smaller files)</span>
    </label>
    <label>
      <span>Preferred groups <small class="muted">comma-separated, ranked first</small></span>
      <input bind:value={preferred} placeholder="SubsPlease, Erai-raws" />
    </label>
    <label>
      <span>Blocked groups <small class="muted">hidden from results</small></span>
      <input bind:value={blocked} />
    </label>

    <h2>Movies</h2>
    <div class="row">
      <label>
        <span>Movie resolution</span>
        <select bind:value={s.movie_profile.resolution}>
          <option value={2160}>2160p</option>
          <option value={1080}>1080p</option>
          <option value={720}>720p</option>
        </select>
      </label>
      <label>
        <span>Max movie size (GiB) <small class="muted">empty = no cap</small></span>
        <input type="number" min="0" step="0.5" bind:value={s.movie_profile.max_size_gb} />
      </label>
    </div>
    <label class="check">
      <input type="checkbox" bind:checked={s.movie_profile.prefer_hevc} />
      <span>Prefer HEVC / x265 for movies</span>
    </label>

    <h2>Sources</h2>
    <div class="sources">
      {#each builtins as b}
        <label class="check">
          <input
            type="checkbox"
            checked={!s.disabled_indexers.includes(b.id)}
            onchange={(e) => {
              s!.disabled_indexers = e.currentTarget.checked
                ? s!.disabled_indexers.filter((x) => x !== b.id)
                : [...s!.disabled_indexers, b.id];
            }}
          />
          <span><b>{b.name}</b> <small class="muted">{b.covers}</small></span>
        </label>
      {/each}
    </div>

    <h2>Torznab indexers</h2>
    <p class="muted small">
      Extra sources for movies and TV (and anime), e.g. from Jackett or Prowlarr. nyaa and AnimeTosho are built in.
    </p>
    <TorznabEditor bind:indexers={s.torznab} />

    <h2>Network</h2>
    <label>
      <span>VPN kill switch <small class="muted">torrents only run while this adapter is up</small></span>
      <select bind:value={s.bind_interface}>
        <option value={null}>Off (any network)</option>
        {#each interfaces as i}
          <option value={i.name}>{i.name} ({i.addrs.join(", ")})</option>
        {/each}
        {#if s.bind_interface && !interfaces.some((i) => i.name === s!.bind_interface)}
          <option value={s.bind_interface}>{s.bind_interface} (not connected)</option>
        {/if}
      </select>
    </label>
    <div class="row">
      <label>
        <span>Download limit (KiB/s, 0 = unlimited)</span>
        <input type="number" min="0" bind:value={s.download_limit} />
      </label>
      <label>
        <span>Upload limit (KiB/s, 0 = unlimited)</span>
        <input type="number" min="0" bind:value={s.upload_limit} />
      </label>
    </div>
    <label class="check">
      <input type="checkbox" bind:checked={s.upnp} />
      <span>Open the torrent port on the router (UPnP) so peers can connect and seeding works · skipped while a VPN adapter is set</span>
    </label>
    <label class="check">
      <input type="checkbox" bind:checked={s.keep_in_tray} />
      <span>Keep running in tray while downloads are active (otherwise closing the window stops everything)</span>
    </label>

    <h2>Devices</h2>
    <p class="muted small">
      Share Watch later (with saved releases), what you've watched and where you stopped with your other devices on the same
      Wi-Fi, while sea_guy is open on both. Videos, downloads and followed shows stay on each device. Watched on any device
      wins; the furthest position wins. Only titles matched to AniList, IMDb or TMDB sync.
    </p>
    <label class="check">
      <input type="checkbox" bind:checked={s.sync_devices} />
      <span>Sync with my devices <small class="muted">Windows asks once to allow connections: allow private networks</small></span>
    </label>
    <label>
      <span>This device's name <small class="muted">shown on your other devices</small></span>
      <input bind:value={s.device_name} placeholder="computer name" />
    </label>

    <h2>Metadata</h2>
    <label>
      <span>TMDB API key <small class="muted">optional · movies and TV are matched via IMDb (Cinemeta) without it</small></span>
      <input bind:value={s.tmdb_api_key} type="password" />
    </label>

    <label>
      <span>OpenSubtitles API key <small class="muted">free at opensubtitles.com/consumers · for the "Subs" button</small></span>
      <input bind:value={s.opensubtitles_api_key} type="password" />
    </label>
    <label class="check">
      <input type="checkbox" bind:checked={s.auto_subs} />
      <span>
        Download subtitles automatically for files that have none in your languages
        <small class="muted">
          needs the key · files from the last 30 days · only subtitles made for the exact file (or an IMDb-identified movie) ·
          pauses when OpenSubtitles says to slow down · name your API consumer "sea_guy"
        </small>
      </span>
    </label>

    <div class="actions">
      <button class="primary" type="submit">Save</button>
      <span class="muted">{status}</span>
    </div>
  </form>

  <Devices bind:this={devicesView} {active} />

  {#if info}
    <p class="muted foot">
      v{info.version} · data: {info.data_dir}{info.portable ? " (portable)" : ""}
    </p>
  {/if}
{/if}

<style>
  form { max-width: 640px; display: flex; flex-direction: column; gap: 12px; }
  label { display: flex; flex-direction: column; gap: 5px; }
  label.check { flex-direction: row; align-items: center; gap: 8px; }
  .row { display: grid; grid-template-columns: 1fr 1fr; gap: 12px; }
  .actions { display: flex; gap: 12px; align-items: center; margin-top: 12px; }
  .error { color: var(--danger); }
  .small { font-size: 12px; margin: -4px 0 0; }
  .sources { display: grid; grid-template-columns: 1fr 1fr; gap: 6px 16px; }
  .foot { margin-top: 32px; font-size: 12px; }
  @media (max-width: 700px) {
    .row, .sources { grid-template-columns: 1fr; }
    .foot { word-break: break-all; }
  }
</style>
