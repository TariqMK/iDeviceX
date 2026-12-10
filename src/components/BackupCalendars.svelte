<!-- Calendar events from an open backup: filter by calendar, search, and export as iCal or CSV. -->
<script lang="ts">
  import { onMount } from "svelte";
  import { save } from "@tauri-apps/plugin-dialog";
  import { Download } from "@lucide/svelte";
  import { api, errText, type CalendarEvent, type CalendarInfo } from "../lib/api";
  import { ui } from "../lib/ui.svelte";

  let { id, deviceName }: { id: string; deviceName: string } = $props();

  const PAGE = 500;
  let calendars = $state<CalendarInfo[]>([]);
  let events = $state<CalendarEvent[]>([]);
  let error = $state("");
  let loading = $state(true);
  let query = $state("");
  let calendar = $state<number | "all">("all");
  let limit = $state(PAGE);
  let picked = $state<number | null>(null);

  let shown = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return events.filter(
      (e) =>
        (calendar === "all" || e.calendar_id === calendar) &&
        (!q || e.title.toLowerCase().includes(q) || e.location.toLowerCase().includes(q) || e.notes.toLowerCase().includes(q)),
    );
  });
  let detail = $derived(events.find((e) => e.id === picked) ?? null);

  // All-day events are stored at midnight UTC: show their day without a time zone shift.
  const dayFmt = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeZone: "UTC" });
  const timeFmt = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });
  const shortTime = new Intl.DateTimeFormat(undefined, { timeStyle: "short" });
  function span(e: CalendarEvent) {
    if (e.all_day) {
      const last = Math.max(e.start, e.end - 1000);
      const a = dayFmt.format(new Date(e.start));
      const b = dayFmt.format(new Date(last));
      return a === b ? `${a}, all day` : `${a} – ${b}`;
    }
    const sameDay = new Date(e.start).toDateString() === new Date(e.end).toDateString();
    return `${timeFmt.format(new Date(e.start))} – ${sameDay ? shortTime.format(new Date(e.end)) : timeFmt.format(new Date(e.end))}`;
  }

  onMount(async () => {
    try {
      const r = await api.backupCalendars(id);
      calendars = r.calendars;
      events = r.events;
    } catch (e) {
      error = errText(e);
    }
    loading = false;
  });

  async function exportAs(format: "ics" | "csv") {
    const name = calendar === "all" ? `Calendars - ${deviceName}` : (calendars.find((c) => c.id === calendar)?.title ?? "Calendar");
    const path = await save({
      title: "Save calendar",
      defaultPath: `${name}.${format}`,
      filters: [format === "ics" ? { name: "iCalendar", extensions: ["ics"] } : { name: "CSV", extensions: ["csv"] }],
    });
    if (!path) return;
    const cals = calendar === "all" ? [] : [calendar];
    await ui.run(`Export events as ${format === "ics" ? "iCal" : "CSV"}`, () => api.backupSaveCalendars(id, path, format, cals), false);
  }
</script>

{#if error}
  <p class="notice bad">{error}</p>
{:else if loading}
  <p class="t-2">Reading calendars…</p>
{:else if !events.length}
  <div class="card"><p class="empty">This backup has no calendar events.</p></div>
{:else}
  <div class="bar">
    <select bind:value={calendar} aria-label="Calendar" onchange={() => (limit = PAGE)}>
      <option value="all">All calendars</option>
      {#each calendars as c (c.id)}<option value={c.id}>{c.title} ({c.count})</option>{/each}
    </select>
    <input type="search" placeholder="Search" bind:value={query} aria-label="Search events" />
    <span class="t-muted count">{shown.length.toLocaleString()} events</span>
    <span class="spacer"></span>
    <button class="btn" onclick={() => exportAs("ics")}><Download size={16} strokeWidth={1.5} />Export iCal</button>
    <button class="btn" onclick={() => exportAs("csv")}><Download size={16} strokeWidth={1.5} />Export CSV</button>
  </div>
  <div class="split">
    <div class="card table">
      <table class="list">
        <thead><tr><th>When</th><th>Title</th><th>Calendar</th></tr></thead>
        <tbody>
          {#each shown.slice(0, limit) as e (e.id)}
            <tr class:sel={picked === e.id} onclick={() => (picked = e.id)}>
              <td class="t-2 when">{span(e)}</td>
              <td class="clip">{e.title}</td>
              <td class="t-2"><span class="dot" style:background={calendars.find((c) => c.id === e.calendar_id)?.color || "var(--muted)"}></span>{e.calendar}</td>
            </tr>
          {/each}
        </tbody>
      </table>
      {#if shown.length > limit}
        <button class="btn quiet more" onclick={() => (limit += PAGE)}>Show more ({(shown.length - limit).toLocaleString()} more)</button>
      {:else if !shown.length}
        <p class="empty">No matches.</p>
      {/if}
    </div>
    <div class="card detail">
      {#if detail}
        <h2>{detail.title}</h2>
        <dl>
          <dt>When</dt><dd>{span(detail)}</dd>
          {#if detail.repeats}<dt>Repeats</dt><dd>{detail.repeats}</dd>{/if}
          <dt>Calendar</dt><dd>{detail.calendar}</dd>
          {#if detail.location}<dt>Location</dt><dd>{detail.location}</dd>{/if}
          {#if detail.url}<dt>URL</dt><dd>{detail.url}</dd>{/if}
          {#if detail.notes}<dt>Notes</dt><dd class="pre">{detail.notes}</dd>{/if}
        </dl>
      {:else}
        <p class="empty">Select an event to see its details.</p>
      {/if}
    </div>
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
  .split {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 300px;
    gap: 16px;
    height: calc(100vh - 260px);
    min-height: 320px;
  }
  .table {
    overflow: auto;
  }
  .when {
    font-variant-numeric: tabular-nums;
  }
  .clip {
    max-width: 320px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  tbody tr {
    cursor: default;
  }
  .dot {
    display: inline-block;
    width: 8px;
    height: 8px;
    border-radius: 50%;
    margin-right: 8px;
  }
  .more {
    display: flex;
    margin: 8px auto;
  }
  .detail {
    overflow-y: auto;
    padding: 20px;
  }
  .detail h2 {
    font-size: 16px;
    font-weight: 500;
    margin-bottom: 16px;
    overflow-wrap: anywhere;
  }
  dl {
    display: grid;
    grid-template-columns: 80px minmax(0, 1fr);
    gap: 8px 12px;
    margin: 0;
  }
  dt {
    color: var(--muted);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
    user-select: text;
  }
  .pre {
    white-space: pre-wrap;
  }
</style>
