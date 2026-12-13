<!-- Library page: every backup on this computer, made by iDeviceX or by Finder, iTunes or Apple Devices, with Tidy up versions when keep-rules are on. -->
<script lang="ts">
  import { onMount } from "svelte";
  import { BrushCleaning, RefreshCw } from "@lucide/svelte";
  import { api, errText, type BackupList, type DeviceSummary } from "../lib/api";
  import BackupTable from "./BackupTable.svelte";
  import { tidyUp } from "../lib/tidy";

  let { devices }: { devices: DeviceSummary[] } = $props();
  let list = $state<BackupList>({ backups: [], notes: [] });
  let error = $state("");
  let loading = $state(true);
  let rulesOn = $state(false);

  async function load() {
    loading = true;
    try {
      list = await api.listBackups();
      error = "";
    } catch (e) {
      error = errText(e);
    }
    loading = false;
  }
  onMount(load);
  onMount(() => {
    api.keepRules().then((r) => (rulesOn = r.enabled)).catch(() => {});
  });
</script>

<div class="page">
  <header class="page-head">
    <h1>Backups</h1>
    <span class="spacer"></span>
    {#if rulesOn}
      <button class="btn quiet" onclick={async () => (await tidyUp(null)) && load()}><BrushCleaning size={16} strokeWidth={1.5} />Tidy up versions…</button>
    {/if}
    <button class="btn quiet" onclick={load}><RefreshCw size={16} strokeWidth={1.5} />Refresh</button>
  </header>
  {#each list.notes as n}<p class="notice note">{n}</p>{/each}
  {#if error}
    <p class="notice bad">{error}</p>
  {:else if loading && !list.backups.length}
    <p class="t-2">Looking for backups…</p>
  {:else}
    <BackupTable backups={list.backups} {devices} onChanged={load} />
  {/if}
</div>

<style>
  .note {
    margin-bottom: 16px;
  }
</style>
