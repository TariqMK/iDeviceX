<!-- Main window: device sidebar, the selected page, progress cards and dialogs. -->
<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import { onMount } from "svelte";
  import { Archive, Settings as SettingsIcon, Smartphone, Tablet } from "@lucide/svelte";
  import { api, errText, type AppInfo, type DeviceSummary } from "./lib/api";
  import { ui } from "./lib/ui.svelte";
  import DeviceView from "./components/DeviceView.svelte";
  import BackupsPage from "./components/BackupsPage.svelte";
  import BackupBrowser from "./components/BackupBrowser.svelte";
  import CompareView from "./components/CompareView.svelte";
  import SettingsPage from "./components/SettingsPage.svelte";
  import OpsPanel from "./components/OpsPanel.svelte";
  import Dialog from "./components/Dialog.svelte";
  import VersionButton from "./components/VersionButton.svelte";
  import { help } from "./lib/help";

  let info = $state<AppInfo | null>(null);
  let devices = $state<DeviceSummary[]>([]);
  let deviceError = $state("");
  let view = $state<string>("backups"); // a device UDID, "backups" or "settings"
  let chosenByUser = false;

  async function refresh() {
    try {
      devices = await api.listDevices();
      deviceError = "";
      // Open the first device when one appears, unless the user picked a page.
      if (!chosenByUser && devices.length && !devices.some((d) => d.udid === view)) view = devices[0].udid;
    } catch (e) {
      devices = [];
      deviceError = errText(e);
    }
  }

  function go(v: string) {
    view = v;
    ui.browse = null;
    ui.compare = null;
    chosenByUser = true;
  }

  onMount(() => {
    api.appInfo().then((i) => {
      info = i;
      if (i.settings_warning) ui.tell("Settings reset", i.settings_warning);
    });
    refresh();
    ui.refreshUndo();
    const un = listen("devices-changed", () => refresh());
    // macOS menu bar items.
    const unMenu = listen<string>("menu", (e) => {
      if (e.payload === "settings") go("settings");
      else if (e.payload === "view_logs") help.viewLogs(info);
      else if (e.payload === "report_problem") help.reportProblem();
    });
    return () => {
      un.then((f) => f());
      unMenu.then((f) => f());
    };
  });

  let current = $derived(devices.find((d) => d.udid === view));
</script>

<div class="shell">
  <nav class="side">
    <div class="group-label">Devices</div>
    {#if deviceError}
      <p class="side-note">{deviceError}</p>
    {:else if devices.length === 0}
      <p class="side-note">Connect an iPhone or iPad with a USB cable.</p>
    {/if}
    {#each devices as d (d.udid)}
      <button class="row" class:active={view === d.udid} onclick={() => go(d.udid)}>
        {#if d.model.startsWith("iPad")}<Tablet size={16} strokeWidth={1.5} />{:else}<Smartphone size={16} strokeWidth={1.5} />{/if}
        <span class="row-label">{d.name}</span>
        <span class="link" class:wifi={d.connection !== "USB"} title={d.connection}></span>
      </button>
    {/each}

    <div class="group-label">Library</div>
    <button class="row" class:active={view === "backups"} onclick={() => go("backups")}>
      <Archive size={16} strokeWidth={1.5} /><span class="row-label">Backups</span>
    </button>
    <button class="row" class:active={view === "settings"} onclick={() => go("settings")}>
      <SettingsIcon size={16} strokeWidth={1.5} /><span class="row-label">Settings</span>
    </button>

    <!-- Last in the tab order, shown first: the version must not take the first focus. -->
    <div class="brand">
      <span class="wordmark">iDeviceX</span>
      {#if info}<VersionButton version={info.version} />{/if}
    </div>
  </nav>

  <main class="content">
    {#if info?.data_error}
      <div class="page"><p class="notice bad">{info.data_error}</p></div>
    {:else if ui.compare}
      {#key ui.compare.path}
        <CompareView backup={ui.compare} />
      {/key}
    {:else if ui.browse}
      {#key ui.browse.path}
        <BackupBrowser backup={ui.browse} />
      {/key}
    {:else if current}
      {#key current.udid}
        <DeviceView device={current} onChanged={refresh} />
      {/key}
    {:else if view === "settings"}
      <SettingsPage {info} onInfo={(i) => (info = i)} />
    {:else}
      <BackupsPage {devices} />
    {/if}
  </main>
</div>

<OpsPanel />
<Dialog />

<style>
  .shell {
    display: grid;
    grid-template-columns: 248px 1fr;
    height: 100%;
  }
  .side {
    background: var(--side);
    border-right: 1px solid var(--line);
    padding: 16px 12px;
    overflow-y: auto;
    display: flex;
    flex-direction: column;
    gap: 2px;
  }
  .brand {
    order: -1;
    display: flex;
    align-items: baseline;
    gap: 8px;
    padding: 4px 8px 0;
  }
  .wordmark {
    font-size: 16px;
    font-weight: 600;
  }
  .group-label {
    font-size: 12px;
    color: var(--muted);
    padding: 0 8px;
    margin: 24px 0 6px;
  }
  .side-note {
    font-size: 13px;
    color: var(--text-2);
    padding: 4px 8px;
  }
  .row {
    display: flex;
    align-items: center;
    gap: 10px;
    height: 32px;
    padding: 0 8px;
    border: none;
    border-radius: 8px;
    background: transparent;
    color: var(--text-2);
    text-align: left;
    cursor: pointer;
    transition: background-color 140ms var(--ease), color 140ms var(--ease);
  }
  .row:hover {
    background: var(--raised);
    color: var(--text);
  }
  .row.active {
    background: var(--card);
    color: var(--text);
    box-shadow: 0 0 0 1px var(--line);
  }
  .row-label {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  /* Signature: a steady dot for a live link. Solid for USB, ring for Wi-Fi. */
  .link {
    width: 8px;
    height: 8px;
    border-radius: 4px;
    background: var(--accent);
    flex: none;
  }
  .link.wifi {
    background: transparent;
    box-shadow: inset 0 0 0 1.5px var(--accent);
  }
  .content {
    overflow-y: auto;
    height: 100%;
  }
</style>
