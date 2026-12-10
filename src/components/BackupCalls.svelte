<!-- Call history from an open backup: phone, FaceTime and app calls, with search and CSV export. -->
<script lang="ts">
  import { onMount } from "svelte";
  import { save } from "@tauri-apps/plugin-dialog";
  import { Download } from "@lucide/svelte";
  import { api, duration, errText, when, type Call } from "../lib/api";
  import { ui } from "../lib/ui.svelte";

  let { id, deviceName }: { id: string; deviceName: string } = $props();

  const PAGE = 500;
  let calls = $state<Call[]>([]);
  let error = $state("");
  let loading = $state(true);
  let query = $state("");
  let direction = $state("all");
  let limit = $state(PAGE);

  let shown = $derived.by(() => {
    const q = query.trim().toLowerCase();
    const d = q.replace(/\D/g, "");
    return calls.filter(
      (c) =>
        (direction === "all" || c.direction === direction) &&
        (!q || c.name.toLowerCase().includes(q) || (d.length >= 3 && c.number.replace(/\D/g, "").includes(d)) || c.kind.toLowerCase().includes(q)),
    );
  });

  onMount(async () => {
    try {
      calls = await api.backupCalls(id);
    } catch (e) {
      error = errText(e);
    }
    loading = false;
  });

  async function exportCsv() {
    const path = await save({ title: "Save call history", defaultPath: `Call history - ${deviceName}.csv`, filters: [{ name: "CSV", extensions: ["csv"] }] });
    if (!path) return;
    await ui.run("Export call history", () => api.backupSaveCalls(id, path), false);
  }
</script>

{#if error}
  <p class="notice bad">{error}</p>
{:else if loading}
  <p class="t-2">Reading call history…</p>
{:else if !calls.length}
  <div class="card"><p class="empty">This backup has no call history.</p></div>
{:else}
  <div class="bar">
    <select bind:value={direction} aria-label="Direction" onchange={() => (limit = PAGE)}>
      <option value="all">All calls</option>
      <option value="Missed">Missed</option>
      <option value="Incoming">Incoming</option>
      <option value="Outgoing">Outgoing</option>
    </select>
    <input type="search" placeholder="Search" bind:value={query} aria-label="Search calls" />
    <span class="t-muted count">{shown.length.toLocaleString()} calls</span>
    <span class="spacer"></span>
    <button class="btn" onclick={exportCsv}><Download size={16} strokeWidth={1.5} />Export CSV</button>
  </div>
  <div class="card table">
    <table class="list">
      <thead><tr><th>Date</th><th>Name</th><th>Number</th><th>Type</th><th>Direction</th><th class="right">Duration</th></tr></thead>
      <tbody>
        {#each shown.slice(0, limit) as c (c.id)}
          <tr>
            <td class="t-2 num">{when(c.date)}</td>
            <td class:missed={c.direction === "Missed"}>{c.name || c.number || "Unknown"}</td>
            <td class="t-2 mono">{c.name ? c.number : ""}</td>
            <td class="t-2">{c.kind}</td>
            <td class:missed={c.direction === "Missed"} class:t-2={c.direction !== "Missed"}>{c.direction}</td>
            <td class="right t-2 num">{c.duration > 0 ? duration(c.duration) : ""}</td>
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
    width: 220px;
  }
  .count {
    font-size: 12px;
    white-space: nowrap;
  }
  .table {
    overflow: auto;
    max-height: calc(100vh - 260px);
  }
  .num {
    font-variant-numeric: tabular-nums;
  }
  .missed {
    color: var(--bad);
  }
  .more {
    display: flex;
    margin: 8px auto;
  }
</style>
