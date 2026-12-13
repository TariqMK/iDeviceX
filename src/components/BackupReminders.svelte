<!-- Reminders from an open backup: by list, open or completed, with export as CSV or iCal. -->
<script lang="ts">
  import { onMount } from "svelte";
  import { save } from "@tauri-apps/plugin-dialog";
  import { Circle, CircleCheck, Download, Flag } from "@lucide/svelte";
  import { api, errText, when, type Reminder } from "../lib/api";
  import { ui } from "../lib/ui.svelte";

  let { id, deviceName }: { id: string; deviceName: string } = $props();

  let items = $state<Reminder[]>([]);
  let error = $state("");
  let loading = $state(true);
  let list = $state("all");
  let show = $state<"open" | "all">("open");
  let query = $state("");

  let lists = $derived([...new Set(items.map((r) => r.list))].sort((a, b) => a.localeCompare(b)));
  let shown = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return items.filter(
      (r) => (list === "all" || r.list === list) && (show === "all" || !r.completed) && (!q || r.title.toLowerCase().includes(q) || r.notes.toLowerCase().includes(q)),
    );
  });
  const priority = (p: number) => (p >= 1 && p <= 4 ? "!!!" : p === 5 ? "!!" : p >= 6 ? "!" : "");

  onMount(async () => {
    try {
      items = await api.backupReminders(id);
    } catch (e) {
      error = errText(e);
    }
    loading = false;
  });

  async function exportAs(format: "csv" | "ics") {
    const name = list === "all" ? `Reminders - ${deviceName}` : list;
    const path = await save({
      title: "Save reminders",
      defaultPath: `${name}.${format}`,
      filters: [format === "csv" ? { name: "CSV", extensions: ["csv"] } : { name: "iCalendar", extensions: ["ics"] }],
    });
    if (!path) return;
    const ids = shown.length === items.length ? [] : shown.map((r) => r.id);
    await ui.run(`Export reminders as ${format === "csv" ? "CSV" : "iCal"}`, () => api.backupSaveReminders(id, path, format, ids), false);
  }
</script>

{#if error}
  <p class="notice bad">{error}</p>
{:else if loading}
  <p class="t-2">Reading reminders…</p>
{:else if !items.length}
  <div class="card"><p class="empty">This backup has no reminders.</p></div>
{:else}
  <div class="bar">
    <select bind:value={list} aria-label="List">
      <option value="all">All lists</option>
      {#each lists as l}<option value={l}>{l}</option>{/each}
    </select>
    <select bind:value={show} aria-label="Show">
      <option value="open">Not completed</option>
      <option value="all">All, with completed</option>
    </select>
    <input type="search" placeholder="Search" bind:value={query} aria-label="Search reminders" />
    <span class="t-muted count">{shown.length.toLocaleString()} reminders</span>
    <span class="spacer"></span>
    <button class="btn" disabled={!shown.length} onclick={() => exportAs("ics")}><Download size={16} strokeWidth={1.5} />Export iCal</button>
    <button class="btn" disabled={!shown.length} onclick={() => exportAs("csv")}><Download size={16} strokeWidth={1.5} />Export CSV</button>
  </div>
  <div class="card listing">
    {#each shown as r (r.id)}
      <div class="row" class:done={r.completed}>
        <span class="mark">{#if r.completed}<CircleCheck size={18} strokeWidth={1.5} />{:else}<Circle size={18} strokeWidth={1.5} />{/if}</span>
        <div class="body">
          <span class="title">{#if priority(r.priority)}<span class="prio">{priority(r.priority)}</span>{/if}{r.title}</span>
          {#if r.notes}<span class="t-2 notes">{r.notes}</span>{/if}
          <span class="t-muted meta">
            {r.list}{#if r.due} · Due {when(r.due)}{/if}{#if r.completed && r.completed_at} · Completed {when(r.completed_at)}{/if}
          </span>
        </div>
        {#if r.flagged}<span class="flag" title="Flagged"><Flag size={14} strokeWidth={1.5} /></span>{/if}
      </div>
    {:else}
      <p class="empty">{show === "open" ? "Everything here is completed. Choose All, with completed to see it." : "No matches."}</p>
    {/each}
  </div>
{/if}

<style>
  .bar {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    margin-bottom: 12px;
  }
  input[type="search"] {
    width: 200px;
  }
  .count {
    font-size: 12px;
    white-space: nowrap;
  }
  .listing {
    max-height: calc(100vh - 260px);
    overflow-y: auto;
    padding: 4px 0;
  }
  .row {
    display: flex;
    align-items: flex-start;
    gap: 12px;
    padding: 10px 16px;
    border-bottom: 1px solid var(--line);
  }
  .row:last-child {
    border-bottom: none;
  }
  .mark {
    color: var(--muted);
    padding-top: 1px;
  }
  .done .mark {
    color: var(--accent);
  }
  .done .title {
    color: var(--text-2);
  }
  .body {
    display: flex;
    flex-direction: column;
    gap: 2px;
    flex: 1;
    min-width: 0;
    user-select: text;
  }
  .prio {
    color: var(--accent);
    font-weight: 600;
    margin-right: 6px;
  }
  .notes {
    font-size: 13px;
    white-space: pre-wrap;
  }
  .meta {
    font-size: 12px;
  }
  .flag {
    color: #c2410c;
  }
</style>
