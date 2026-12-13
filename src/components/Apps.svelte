<!-- Installed apps: icons, sizes sorted largest first (what fills the device), install from .ipa and remove. -->
<script lang="ts">
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { FolderOpen, Package, RefreshCw, Trash2 } from "@lucide/svelte";
  import { api, bytes, errText, type App } from "../lib/api";
  import { ui } from "../lib/ui.svelte";

  let { udid, onOpenFiles }: { udid: string; onOpenFiles: (bundleId: string) => void } = $props();
  let apps = $state<App[]>([]);
  let icons = $state<Record<string, string | null>>({});
  let error = $state("");
  let loading = $state(true);
  let query = $state("");
  let sort = $state<"total" | "data" | "app" | "name">("total");

  const sizeOf = (a: App) => (a.app_size ?? 0) + (a.data_size ?? 0);
  let shown = $derived.by(() => {
    const q = query.toLowerCase();
    const list = apps.filter((a) => !q || a.name.toLowerCase().includes(q) || a.bundle_id.includes(q));
    const by: Record<typeof sort, (a: App, b: App) => number> = {
      total: (a, b) => sizeOf(b) - sizeOf(a),
      data: (a, b) => (b.data_size ?? 0) - (a.data_size ?? 0),
      app: (a, b) => (b.app_size ?? 0) - (a.app_size ?? 0),
      name: (a, b) => a.name.localeCompare(b.name),
    };
    return list.sort(by[sort]);
  });
  let largest = $derived(Math.max(1, ...apps.map(sizeOf)));
  let total = $derived(apps.reduce((s, a) => s + (a.app_size ?? 0) + (a.data_size ?? 0), 0));

  async function load() {
    loading = true;
    try {
      apps = await api.listApps(udid);
      error = "";
      loadIcons();
    } catch (e) {
      error = errText(e);
    }
    loading = false;
  }

  async function loadIcons() {
    const ids = apps.map((a) => a.bundle_id).filter((id) => !(id in icons));
    for (let i = 0; i < ids.length; i += 20) {
      try {
        for (const [id, d] of await api.appIcons(udid, ids.slice(i, i + 20))) icons[id] = d;
      } catch {
        return;
      }
    }
  }

  async function install() {
    const path = await open({ filters: [{ name: "iOS app", extensions: ["ipa"] }], title: "Choose an .ipa file" });
    if (!path || Array.isArray(path)) return;
    const name = path.split(/[\\/]/).pop();
    const ok = await ui.run(`Install ${name}`, (id) => api.installApp(udid, path, id));
    if (ok) load();
  }

  async function uninstall(a: App) {
    const yes = await ui.confirm({
      title: `Remove ${a.name}?`,
      body: `The app and its data are deleted from the device (${bytes((a.app_size ?? 0) + (a.data_size ?? 0))}). This cannot be undone. To keep the data, back up the device first.`,
      confirm: "Remove app",
      danger: true,
    });
    if (!yes) return;
    const ok = await ui.run(`Remove ${a.name}`, async () => {
      await api.uninstallApp(udid, a.bundle_id);
      return `${a.name} removed.`;
    }, false);
    if (ok) load();
  }

  onMount(load);
</script>

<div class="bar">
  <input type="search" placeholder="Search" bind:value={query} aria-label="Search apps" />
  <p class="t-2 num">{loading ? "Reading apps…" : `${apps.length} apps · ${bytes(total)}`}</p>
  <span class="spacer"></span>
  <select bind:value={sort} aria-label="Sort">
    <option value="total">Largest first</option>
    <option value="data">Most data first</option>
    <option value="app">Largest app first</option>
    <option value="name">By name</option>
  </select>
  <button class="btn quiet" onclick={load} aria-label="Refresh" title="Refresh"><RefreshCw size={16} strokeWidth={1.5} /></button>
  <button class="btn" onclick={install}><Package size={16} strokeWidth={1.5} />Install .ipa</button>
</div>

{#if error}
  <p class="notice bad">{error}</p>
{:else}
  <div class="card">
    <table class="list">
      <thead>
        <tr><th>App</th><th>Version</th><th class="right">App size</th><th class="right">Data</th><th class="total-col">Total</th><th></th></tr>
      </thead>
      <tbody>
        {#each shown as a (a.bundle_id)}
          <tr>
            <td>
              <div class="app">
                {#if icons[a.bundle_id]}<img src={icons[a.bundle_id]} alt="" />{:else}<span class="icon-ph"></span>{/if}
                <div class="app-text">
                  <span>{a.name}</span>
                  <span class="mono t-muted">{a.bundle_id}</span>
                </div>
              </div>
            </td>
            <td class="mono t-2">{a.version}</td>
            <td class="right mono t-2">{bytes(a.app_size)}</td>
            <td class="right mono t-2">{bytes(a.data_size)}</td>
            <td class="total-col">
              <span class="mono">{bytes(sizeOf(a))}</span>
              <span class="meter" aria-hidden="true"><span style:width="{(sizeOf(a) / largest) * 100}%"></span></span>
            </td>
            <td class="right actions">
              {#if a.file_sharing}
                <button class="btn quiet" title="Shows this app's documents in Files" onclick={() => onOpenFiles(a.bundle_id)}><FolderOpen size={16} strokeWidth={1.5} />Files</button>
              {/if}
              <button class="btn quiet" aria-label={`Remove ${a.name}`} title="Remove" onclick={() => uninstall(a)}><Trash2 size={16} strokeWidth={1.5} /></button>
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
    {#if !loading && !shown.length}<p class="empty">{query ? "No apps match." : "No apps installed."}</p>{/if}
  </div>
{/if}

<style>
  .bar {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-bottom: 16px;
  }
  input[type="search"] {
    width: 240px;
  }
  .list td {
    height: 52px;
  }
  .app {
    display: flex;
    align-items: center;
    gap: 12px;
  }
  .app img,
  .icon-ph {
    width: 32px;
    height: 32px;
    border-radius: 8px;
    flex: none;
  }
  .icon-ph {
    background: var(--raised);
  }
  .app-text {
    display: flex;
    flex-direction: column;
  }
  .actions {
    width: 1%;
  }
  .total-col {
    width: 160px;
  }
  td.total-col {
    font-size: 13px;
  }
  .meter {
    display: block;
    height: 4px;
    border-radius: 2px;
    background: var(--raised);
    margin-top: 4px;
    overflow: hidden;
  }
  .meter span {
    display: block;
    height: 100%;
    background: var(--accent);
  }
  .actions :global(.btn) {
    margin-left: 4px;
  }
</style>
