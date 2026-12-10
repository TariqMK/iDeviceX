<!-- One device: pairing if needed, then tabs for Overview, Files, Photos, Apps, Backup and Tools. -->
<script lang="ts">
  import { Link } from "@lucide/svelte";
  import { api, type DeviceSummary } from "../lib/api";
  import { ui } from "../lib/ui.svelte";
  import Overview from "./Overview.svelte";
  import Files from "./Files.svelte";
  import Photos from "./Photos.svelte";
  import Apps from "./Apps.svelte";
  import BackupTab from "./BackupTab.svelte";
  import Tools from "./Tools.svelte";

  let { device, onChanged }: { device: DeviceSummary; onChanged: () => void } = $props();
  const tabs = ["Overview", "Files", "Photos", "Apps", "Backup", "Tools"] as const;
  let tab = $state<(typeof tabs)[number]>("Overview");

  async function pair() {
    const r = await ui.run(`Pair ${device.name}`, async (id) => {
      ui.ops.find((o) => o.id === id)!.message = "Unlock the device and tap Trust, then enter the passcode.";
      await api.pair(device.udid, id);
      return "Paired. iDeviceX can now read this device.";
    });
    if (r) onChanged();
  }
</script>

<div class="page">
  <header class="page-head">
    <div>
      <h1>{device.name}</h1>
      <p class="t-2 sub">
        {device.model}{device.ios_version ? ` · iOS ${device.ios_version}` : ""} · <span class="conn">{device.connection}</span>
      </p>
    </div>
  </header>

  {#if !device.paired}
    <div class="card pairing">
      <Link size={18} strokeWidth={1.5} color="var(--muted)" />
      <div class="pair-text">
        <h2 class="section-title">Pair this {device.model.startsWith("iPad") ? "iPad" : "iPhone"} with this computer</h2>
        <ol class="t-2">
          <li>Unlock the device.</li>
          <li>Select Pair.</li>
          <li>On the device, tap Trust, then enter the passcode.</li>
        </ol>
        <button class="btn primary" onclick={pair}>Pair</button>
      </div>
    </div>
  {:else}
    <div class="tabs" role="tablist">
      {#each tabs as t}
        <button role="tab" class="tab" aria-selected={tab === t} class:on={tab === t} onclick={() => (tab = t)}>{t}</button>
      {/each}
    </div>
    <div class="tab-body">
      {#if tab === "Overview"}
        <Overview udid={device.udid} {onChanged} />
      {:else if tab === "Files"}
        <Files udid={device.udid} />
      {:else if tab === "Photos"}
        <Photos udid={device.udid} />
      {:else if tab === "Apps"}
        <Apps udid={device.udid} onOpenFiles={() => (tab = "Files")} />
      {:else if tab === "Backup"}
        <BackupTab {device} />
      {:else}
        <Tools {device} {onChanged} />
      {/if}
    </div>
  {/if}
</div>

<style>
  .sub {
    margin-top: 4px;
  }
  .page-head {
    margin-bottom: 16px;
  }
  .pairing {
    display: flex;
    gap: 16px;
    padding: 24px;
    max-width: 560px;
  }
  .pair-text ol {
    margin: 0 0 16px;
    padding-left: 20px;
    line-height: 24px;
  }
  .tabs {
    display: flex;
    gap: 4px;
    border-bottom: 1px solid var(--line);
    margin-bottom: 24px;
  }
  .tab {
    height: 36px;
    padding: 0 12px;
    border: none;
    background: none;
    color: var(--text-2);
    cursor: pointer;
    border-bottom: 2px solid transparent;
    margin-bottom: -1px;
    transition: color 140ms var(--ease), border-color 140ms var(--ease);
  }
  .tab:hover {
    color: var(--text);
  }
  .tab.on {
    color: var(--text);
    border-bottom-color: var(--accent);
  }
</style>
