<!-- "Restore selected data" for an open backup: pick kinds of data and a device. The device is backed up first, then only that data is replaced. -->
<script lang="ts">
  import { onMount } from "svelte";
  import { api, errText, when, type DeviceSummary, type RestoreKind } from "../lib/api";
  import { ui } from "../lib/ui.svelte";
  import { help } from "../lib/help";

  let { id, deviceName, date, onClose }: { id: string; deviceName: string; date: number; onClose: () => void } = $props();

  const LABELS: Record<RestoreKind, string> = {
    contacts: "Contacts",
    calendars: "Calendars",
    notes: "Notes",
    messages: "Messages",
    calls: "Call history",
    safari: "Safari",
    memos: "Voice Memos",
    voicemail: "Voicemail",
  };
  // Data that iOS can sync with iCloud: iCloud may put its own copy back after the restore.
  const ICLOUD: RestoreKind[] = ["contacts", "calendars", "notes", "messages", "safari", "memos"];

  let kinds = $state<RestoreKind[]>([]);
  let chosen = $state<Record<string, boolean>>({});
  let devices = $state<DeviceSummary[]>([]);
  let udid = $state("");
  let needsPassword = $state(false);
  let password = $state("");
  let error = $state("");
  let loading = $state(true);

  let picked = $derived(kinds.filter((k) => chosen[k]));
  let target = $derived(devices.find((d) => d.udid === udid));

  onMount(async () => {
    try {
      const [k, d] = await Promise.all([api.backupRestorable(id), api.listDevices()]);
      kinds = k;
      devices = d.filter((x) => x.paired);
      udid = (devices.find((x) => x.name === deviceName) ?? devices[0])?.udid ?? "";
    } catch (e) {
      error = errText(e);
    }
    loading = false;
  });

  // The device's own backups need its backup password, unless it is saved.
  $effect(() => {
    const u = udid;
    needsPassword = false;
    if (!u) return;
    Promise.all([api.overview(u).catch(() => null), api.savedPassword(u).catch(() => false)]).then(([o, saved]) => {
      if (u === udid) needsPassword = !!o?.backup_encrypted && !saved;
    });
  });

  async function run() {
    if (!target || !picked.length) return;
    const join = (n: string[]) => (n.length > 1 ? `${n.slice(0, -1).join(", ")} and ${n.at(-1)}` : (n[0] ?? ""));
    const list = join(picked.map((k) => LABELS[k]));
    const synced = join(picked.filter((k) => ICLOUD.includes(k)).map((k) => LABELS[k]));
    const ok = await ui.confirm({
      title: `Restore ${list} to ${target.name}?`,
      body:
        `${list} on ${target.name} will be replaced with the copy from this backup (${when(date)}). Anything added to them since then is lost from the device. ` +
        `Everything else on the device is kept. iDeviceX backs up ${target.name} first, and keeps that backup as a version you can go back to. ` +
        `Turn off Find My on the device first. The device restarts at the end.` +
        (synced ? `\n\nIf ${synced} sync with iCloud on this device, iCloud may replace the restored data with its own copy. Turn that sync off in Settings first.` : ""),
      confirm: "Back up and restore",
      danger: true,
    });
    if (!ok) return;
    const t = target;
    const pw = password || null;
    onClose();
    await ui.run(`Restore ${list} to ${t.name}`, (op) => api.restoreSelected(id, t.udid, picked, pw, op));
  }
</script>

<div class="card panel">
  <div class="head">
    <h2>Restore selected data</h2>
    <p class="t-2">Put chosen data from this backup back on a device. Everything else on the device stays as it is now.</p>
  </div>
  {#if error}
    <p class="notice bad">{error}</p>
  {:else if loading}
    <p class="t-2">Checking the backup…</p>
  {:else if !kinds.length}
    <p class="notice">This backup holds none of the data that can be restored on its own.</p>
  {:else if !devices.length}
    <p class="notice">Connect and pair the device you want to restore to, then open this again.</p>
  {:else}
    <div class="kinds">
      {#each kinds as k (k)}
        <label><input type="checkbox" bind:checked={chosen[k]} />{LABELS[k]}</label>
      {/each}
    </div>
    <div class="row">
      <span class="t-2 lbl">Device</span>
      <select bind:value={udid} aria-label="Device">
        {#each devices as d (d.udid)}<option value={d.udid}>{d.name} ({d.model})</option>{/each}
      </select>
      {#if needsPassword}
        <label class="pw">Backup password of {target?.name} <input type="password" bind:value={password} autocomplete="off" /></label>
        <button class="link" onclick={help.forgotPassword}>Forgot it?</button>
      {/if}
    </div>
    <ol class="steps t-2">
      <li>iDeviceX backs up the device, so its current data is kept.</li>
      <li>The chosen data in that backup is replaced with this backup's copy.</li>
      <li>The result is restored to the device, which then restarts.</li>
    </ol>
  {/if}
  <div class="actions">
    <span class="t-muted small">Chosen data is replaced, not merged. Turn off Find My on the device first.</span>
    <span class="spacer"></span>
    <span class="buttons">
      <button class="btn quiet" onclick={onClose}>Cancel</button>
      <button class="btn danger" disabled={!picked.length || !target || (needsPassword && !password)} onclick={run}>Restore to device…</button>
    </span>
  </div>
</div>

<style>
  .panel {
    padding: 16px 20px;
    margin-bottom: 16px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  h2 {
    font-size: 15px;
    font-weight: 500;
  }
  .kinds {
    display: flex;
    flex-wrap: wrap;
    gap: 8px 20px;
  }
  label {
    display: inline-flex;
    align-items: center;
    gap: 6px;
    white-space: nowrap;
  }
  .row,
  .actions {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px 16px;
  }
  .lbl {
    width: 56px;
  }
  .pw input {
    width: 180px;
  }
  .steps {
    margin: 0;
    padding-left: 20px;
    font-size: 13px;
    line-height: 1.6;
  }
  .buttons {
    display: flex;
    gap: 8px;
    margin-left: auto;
  }
  .link {
    border: none;
    background: none;
    padding: 0;
    color: var(--accent);
    cursor: pointer;
    font: inherit;
    font-size: 13px;
    text-decoration: underline;
  }
  .small {
    font-size: 12px;
  }
</style>
