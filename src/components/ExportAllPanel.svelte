<!-- "Export everything" for an open backup: pick the kinds of data and an optional date range, then a folder. -->
<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { api, type BackupContents, type ExportAllOptions } from "../lib/api";
  import { ui } from "../lib/ui.svelte";

  let { id, contents, onClose }: { id: string; contents: BackupContents; onClose: () => void } = $props();

  type Key = keyof BackupContents;
  const kinds: [Key, string][] = [
    ["messages", "Messages"],
    ["whatsapp", "WhatsApp"],
    ["whatsapp_business", "WhatsApp Business"],
    ["contacts", "Contacts"],
    ["calendars", "Calendars"],
    ["notes", "Notes"],
    ["calls", "Call history"],
    ["voicemail", "Voicemail"],
    ["memos", "Voice Memos"],
    ["safari", "Safari"],
    ["reminders", "Reminders"],
    ["health", "Health"],
  ];
  let available = $derived(kinds.filter(([k]) => contents[k]));
  // svelte-ignore state_referenced_locally
  let chosen = $state<Record<string, boolean>>(Object.fromEntries(kinds.map(([k]) => [k, contents[k]])));
  let attachments = $state(true);
  let pdf = $state(false);
  let from = $state("");
  let to = $state("");

  let count = $derived(available.filter(([k]) => chosen[k]).length);
  let badRange = $derived(!!from && !!to && from > to);

  /** "2026-12-08" at local midnight, or the last moment of that day. */
  function day(v: string, end: boolean): number | null {
    if (!v) return null;
    const [y, m, d] = v.split("-").map(Number);
    return end ? new Date(y, m - 1, d, 23, 59, 59, 999).getTime() : new Date(y, m - 1, d).getTime();
  }

  async function run() {
    const dest = await open({ directory: true, title: "Choose where to save the export" });
    if (!dest || Array.isArray(dest)) return;
    const options = {
      ...Object.fromEntries(kinds.map(([k]) => [k, !!chosen[k] && contents[k]])),
      attachments,
      pdf,
      range: { from: day(from, false), to: day(to, true) },
    } as ExportAllOptions;
    onClose();
    await ui.run("Export everything", (op) => api.backupExportAll(id, options, dest, op));
  }
</script>

<div class="card panel">
  <div class="head">
    <h2>Export everything</h2>
    <p class="t-2">Saves the chosen data into one new folder. The backup is not changed.</p>
  </div>
  <div class="kinds">
    {#each available as [k, label] (k)}
      <label><input type="checkbox" bind:checked={chosen[k]} />{label}</label>
    {/each}
  </div>
  <div class="row">
    <span class="t-2 lbl">Dates</span>
    <label>From <input type="date" bind:value={from} /></label>
    <label>To <input type="date" bind:value={to} /></label>
    <span class="t-muted small">Leave empty for all dates. Contacts and bookmarks have no dates and are always included.</span>
  </div>
  <div class="row">
    <span class="t-2 lbl">Include</span>
    <label><input type="checkbox" bind:checked={attachments} />Attachments and audio</label>
    <label><input type="checkbox" bind:checked={pdf} />PDF copies of chats and notes</label>
  </div>
  {#if badRange}<p class="notice bad">The start date is after the end date.</p>{/if}
  <div class="actions">
    <span class="t-muted small">Chats are saved as HTML and CSV, contacts as vCard and CSV, calendars as iCal and CSV.</span>
    <span class="spacer"></span>
    <span class="buttons">
      <button class="btn quiet" onclick={onClose}>Cancel</button>
      <button class="btn primary" disabled={!count || badRange} onclick={run}>Choose folder…</button>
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
  .buttons {
    display: flex;
    gap: 8px;
    margin-left: auto;
  }
  .small {
    font-size: 12px;
  }
  input[type="date"] {
    height: 32px;
    padding: 0 8px;
    border: 1px solid var(--line-strong);
    border-radius: 8px;
    background: var(--card);
    color: var(--text);
    font: inherit;
  }
</style>
