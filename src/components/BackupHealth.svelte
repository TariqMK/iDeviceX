<!-- Health data from an encrypted backup: each kind of measurement with how much there is, a chart of the last days, and CSV export. -->
<script lang="ts">
  import { onMount } from "svelte";
  import { save } from "@tauri-apps/plugin-dialog";
  import { Download } from "@lucide/svelte";
  import { api, errText, when, type HealthDay, type HealthKind } from "../lib/api";
  import { ui } from "../lib/ui.svelte";

  let { id, deviceName }: { id: string; deviceName: string } = $props();
  const DAYS = 60;

  let kinds = $state<HealthKind[]>([]);
  let error = $state("");
  let loading = $state(true);
  let picked = $state<HealthKind | null>(null);
  let days = $state<HealthDay[]>([]);
  let daysError = $state("");

  const num = new Intl.NumberFormat(undefined, { maximumFractionDigits: 1 });
  let max = $derived(Math.max(1, ...days.map((d) => d.value)));
  let avg = $derived(days.length ? days.reduce((a, d) => a + d.value, 0) / days.length : 0);

  onMount(async () => {
    try {
      kinds = await api.backupHealth(id);
      if (kinds.length) pick(kinds[0]);
    } catch (e) {
      error = errText(e);
    }
    loading = false;
  });

  async function pick(k: HealthKind) {
    picked = k;
    days = [];
    daysError = "";
    try {
      days = await api.backupHealthDays(id, k.code, DAYS);
    } catch (e) {
      daysError = errText(e);
    }
  }

  async function exportCsv(k: HealthKind | null) {
    const path = await save({
      title: "Save Health data",
      defaultPath: `${k ? k.name : "Health"} - ${deviceName}.csv`,
      filters: [{ name: "CSV", extensions: ["csv"] }],
    });
    if (!path) return;
    await ui.run(k ? `Export ${k.name}` : "Export Health data", (op) => api.backupSaveHealth(id, path, k ? k.code : null, op));
  }
</script>

{#if error}
  <p class="notice bad">{error}</p>
{:else if loading}
  <p class="t-2">Reading Health data…</p>
{:else if !kinds.length}
  <div class="card"><p class="empty">This backup has no Health measurements.</p></div>
{:else}
  <div class="bar">
    <span class="t-muted count">{kinds.length} kinds of data · {kinds.reduce((a, k) => a + k.count, 0).toLocaleString()} measurements</span>
    <span class="spacer"></span>
    <button class="btn" disabled={!picked} onclick={() => exportCsv(picked)}><Download size={16} strokeWidth={1.5} />Export {picked?.name ?? "selected"}</button>
    <button class="btn" onclick={() => exportCsv(null)}><Download size={16} strokeWidth={1.5} />Export all</button>
  </div>
  <div class="split">
    <div class="card list-pane">
      {#each kinds as k (k.code)}
        <button class="kind" class:sel={picked?.code === k.code} onclick={() => pick(k)}>
          <span class="top"><span class="name">{k.name}</span><span class="t-muted n">{k.count.toLocaleString()}</span></span>
          <span class="t-2 sub">
            {[k.latest != null ? `Latest ${num.format(k.latest)} ${k.unit}` : "", k.last ? when(k.last) : ""].filter(Boolean).join(" · ")}
          </span>
        </button>
      {/each}
    </div>
    <div class="card detail">
      {#if picked}
        <h2>{picked.name}</h2>
        <p class="t-muted meta">
          {picked.count.toLocaleString()} measurements{picked.first ? ` from ${when(picked.first)} to ${when(picked.last)}` : ""}
        </p>
        {#if daysError}
          <p class="notice bad">{daysError}</p>
        {:else if days.length}
          <p class="t-2">
            {picked.total_per_day ? "Total per day" : "Average per day"}, last {days.length} days with data. Average {num.format(avg)} {picked.unit}.
          </p>
          <svg class="chart" viewBox="0 0 {days.length * 10} 100" preserveAspectRatio="none" role="img" aria-label="{picked.name} per day">
            {#each days as d, i (d.day)}
              <rect x={i * 10 + 1} y={100 - (d.value / max) * 100} width="8" height={(d.value / max) * 100}><title>{d.day}: {num.format(d.value)} {picked.unit}</title></rect>
            {/each}
          </svg>
          <div class="axis t-muted"><span>{days[0].day}</span><span>{days.at(-1)?.day}</span></div>
        {/if}
        <p class="t-muted note">Values are in the unit the device recorded. Kinds iDeviceX cannot name yet are shown by their number and unit.</p>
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
  .count {
    font-size: 12px;
  }
  .split {
    display: grid;
    grid-template-columns: 300px minmax(0, 1fr);
    gap: 16px;
    height: calc(100vh - 260px);
    min-height: 320px;
  }
  .list-pane {
    overflow-y: auto;
    padding: 4px;
  }
  .kind {
    display: flex;
    flex-direction: column;
    gap: 2px;
    width: 100%;
    border: none;
    background: none;
    text-align: left;
    padding: 8px 10px;
    border-radius: 8px;
    cursor: pointer;
  }
  .kind:hover {
    background: var(--raised);
  }
  .kind.sel {
    background: var(--accent-soft);
  }
  .top {
    display: flex;
    gap: 8px;
  }
  .name {
    flex: 1;
  }
  .n,
  .sub {
    font-size: 12px;
  }
  .detail {
    padding: 24px;
    overflow-y: auto;
  }
  .detail h2 {
    font-size: 18px;
    font-weight: 500;
  }
  .meta {
    font-size: 12px;
    margin: 4px 0 16px;
  }
  .chart {
    width: 100%;
    height: 180px;
    margin-top: 12px;
    display: block;
  }
  .chart rect {
    fill: var(--accent);
  }
  .chart rect:hover {
    opacity: 0.7;
  }
  .axis {
    display: flex;
    justify-content: space-between;
    font-size: 11px;
    margin-top: 4px;
  }
  .note {
    font-size: 12px;
    margin-top: 16px;
  }
</style>
