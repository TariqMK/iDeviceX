<!-- Device overview: storage and battery gauges, battery health over time, device details and export of the details. -->
<script lang="ts">
  import { onDestroy } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { save } from "@tauri-apps/plugin-dialog";
  import { Check, Copy, FileText, LoaderCircle, Pencil, RefreshCw } from "@lucide/svelte";
  import { api, bytes, errText, type BatteryEntry, type Overview } from "../lib/api";
  import { ui } from "../lib/ui.svelte";

  let { udid, onChanged }: { udid: string; onChanged: () => void } = $props();
  let o = $state<Overview | null>(null);
  let history = $state<BatteryEntry[]>([]);
  // The health line: one point per saved day, scaled to the range seen (at least 10 points tall).
  let points = $derived(history.filter((h) => h.health_percent != null));
  let lo = $derived(Math.min(...points.map((p) => p.health_percent!), 100) - 2);
  let hi = $derived(Math.max(...points.map((p) => p.health_percent!), lo + 10));
  let line = $derived(
    points.map((p, i) => `${points.length === 1 ? 50 : (i / (points.length - 1)) * 100},${100 - ((p.health_percent! - lo) / (hi - lo)) * 100}`).join(" "),
  );
  let error = $state("");
  let loading = $state(true);

  // What the device is being asked for now, and since when, so a slow step can say so.
  const SLOW_MS = 10_000;
  let step = $state("Connecting to the device…");
  let stepSince = $state(Date.now());
  let now = $state(Date.now());
  let slow = $derived(loading && now - stepSince >= SLOW_MS);
  const tick = setInterval(() => (now = Date.now()), 1000);
  const unStep = listen<{ udid: string; message: string }>("overview-step", (e) => {
    if (e.payload.udid !== udid) return;
    step = e.payload.message;
    stepSince = Date.now();
  });
  onDestroy(() => {
    clearInterval(tick);
    unStep.then((f) => f());
  });

  async function load() {
    loading = true;
    stepSince = now = Date.now();
    try {
      o = await api.overview(udid);
      error = "";
      // Read after the Overview, which saves today's reading.
      history = await api.batteryHistory(udid).catch(() => []);
    } catch (e) {
      error = errText(e);
    }
    loading = false;
  }
  load();

  let kind = $derived(o?.product_type.startsWith("iPad") ? "iPad" : o?.product_type.startsWith("iPhone") ? "iPhone" : "device");
  // "storage, free space and battery health"
  let missingText = $derived.by(() => {
    const m = o?.missing ?? [];
    return m.length < 2 ? (m[0] ?? "") : `${m.slice(0, -1).join(", ")} and ${m[m.length - 1]}`;
  });

  let used = $derived(o?.storage_total != null && o.storage_free != null ? o.storage_total - o.storage_free : null);
  let usedPct = $derived(o?.storage_total && used != null ? (used / o.storage_total) * 100 : 0);

  let rows = $derived(
    o
      ? ([
          ["Model", `${o.model} (${o.product_type})`],
          ["iOS", `${o.ios_version} (${o.build})`],
          ["Serial number", o.serial],
          ["Model number", o.model_number],
          ["Phone number", o.phone_number],
          ["IMEI", o.imei],
          ["Wi-Fi address", o.wifi_address],
          ["Bluetooth address", o.bluetooth_address],
          ["Device ID (UDID)", o.udid],
          ["Backup encryption", o.backup_encrypted == null ? "" : o.backup_encrypted ? "On" : "Off"],
        ].filter(([, v]) => v) as [string, string][])
      : [],
  );

  // Which row was just copied; its button shows a tick for 1.5 s.
  let copied = $state<string | null>(null);
  let copiedTimer: ReturnType<typeof setTimeout> | undefined;

  async function copy(key: string, value: string) {
    try {
      await navigator.clipboard.writeText(value);
      copied = key;
      clearTimeout(copiedTimer);
      copiedTimer = setTimeout(() => (copied = null), 1500);
    } catch (e) {
      ui.tell("Could not copy", errText(e));
    }
  }

  async function rename() {
    if (!o) return;
    const v = await ui.ask({ title: "Rename device", fields: [{ key: "name", label: "Name", value: o.name }], confirm: "Rename" });
    if (!v) return;
    try {
      await api.rename(udid, v.name);
      await load();
      onChanged();
    } catch (e) {
      ui.tell("Could not rename", errText(e));
    }
  }

  async function exportInfo() {
    if (!o) return;
    const path = await save({ defaultPath: `${o.name} info.txt`, filters: [{ name: "Text", extensions: ["txt"] }] });
    if (!path) return;
    const lines = [`${o.name}`, ...rows.map(([k, v]) => `${k}: ${v}`)];
    lines.push(`Storage: ${bytes(used)} used of ${bytes(o.storage_total)}`);
    const b = o.battery;
    if (b.health_percent != null) lines.push(`Battery health: ${b.health_percent}%`);
    if (b.cycle_count != null) lines.push(`Battery cycles: ${b.cycle_count}`);
    try {
      await api.writeTextFile(path, lines.join("\n") + "\n");
    } catch (e) {
      ui.tell("Could not save", errText(e));
    }
  }
</script>

{#if error && !loading}
  <p class="notice bad">{error}</p>
  <button class="btn" style="margin-top: 12px" onclick={load}><RefreshCw size={16} strokeWidth={1.5} />Try again</button>
{:else if !o}
  <p class="t-2 status" role="status"><LoaderCircle size={16} strokeWidth={1.5} class="spin" />{step}</p>
  {#if slow}
    <p class="t-muted hint">The device is taking longer than usual to answer. Unlock it and keep it connected.</p>
  {/if}
{:else}
  {#if o.missing.length && !loading}
    <div class="notice missing">
      <span>Could not read {missingText}. This happens when the {kind} is locked or busy. Unlock it, then select Try again.</span>
      <button class="btn" onclick={load}><RefreshCw size={16} strokeWidth={1.5} />Try again</button>
    </div>
  {/if}
  <div class="grid">
    <section class="card plate">
      <div class="plate-head">
        <div>
          <h2 class="name">{o.name}</h2>
          <p class="t-2">{o.model}</p>
        </div>
        <button class="btn quiet" onclick={rename}><Pencil size={16} strokeWidth={1.5} />Rename</button>
      </div>

      <div class="gauge-label">
        <span>Storage</span>
        <span class="num t-2">{bytes(used)} used of {bytes(o.storage_total)}</span>
      </div>
      <div class="meter" role="meter" aria-valuenow={Math.round(usedPct)} aria-valuemin={0} aria-valuemax={100} aria-label="Storage used">
        <span style:width="{usedPct}%"></span>
      </div>
      <p class="mono t-muted">{bytes(o.storage_free)} free</p>
    </section>

    <section class="card battery">
      <div class="gauge-label"><span>Battery health</span></div>
      <div class="big num">
        {o.battery.health_percent != null ? `${o.battery.health_percent}%` : "—"}
      </div>
      <dl>
        <div><dt>Charge</dt><dd class="num">{o.battery.level != null ? `${o.battery.level}%` : "—"}{o.battery.charging ? ", charging" : ""}</dd></div>
        <div><dt>Charge cycles</dt><dd class="num">{o.battery.cycle_count ?? "—"}</dd></div>
        <div>
          <dt>Capacity</dt>
          <dd class="num">
            {o.battery.full_capacity != null && o.battery.design_capacity != null
              ? `${o.battery.full_capacity} of ${o.battery.design_capacity} mAh`
              : "—"}
          </dd>
        </div>
      </dl>
      {#if points.length > 1}
        <div class="history">
          <span class="t-muted small">Battery health over time</span>
          <svg viewBox="0 0 100 100" preserveAspectRatio="none" role="img" aria-label="Battery health over time">
            <polyline points={line} fill="none" vector-effect="non-scaling-stroke" />
          </svg>
          <div class="axis t-muted">
            <span>{points[0].day} · {points[0].health_percent}%</span>
            <span>{points.at(-1)?.day} · {points.at(-1)?.health_percent}%</span>
          </div>
        </div>
      {:else}
        <p class="t-muted small">iDeviceX saves the battery health each day you connect, to show it over time.</p>
      {/if}
    </section>
  </div>

  <section class="details">
    <div class="details-head">
      <h2 class="section-title">Details</h2>
      <span class="spacer"></span>
      <button class="btn quiet" onclick={load} disabled={loading}><RefreshCw size={16} strokeWidth={1.5} />Refresh</button>
      <button class="btn quiet" onclick={exportInfo}><FileText size={16} strokeWidth={1.5} />Export as text</button>
    </div>
    <div class="card">
      <table class="list">
        <tbody>
          {#each rows as [k, v]}
            <tr>
              <td class="t-2 key">{k}</td>
              <td class="mono val">{v}</td>
              <td class="copy-cell">
                <button class="copy" class:done={copied === k} aria-label={`Copy ${k}`} title={copied === k ? "Copied" : "Copy"} onclick={() => copy(k, String(v))}>
                  {#if copied === k}<Check size={14} strokeWidth={1.5} />{:else}<Copy size={14} strokeWidth={1.5} />{/if}
                </button>
              </td>
            </tr>
          {/each}
        </tbody>
      </table>
    </div>
  </section>
{/if}

<style>
  .status {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .hint {
    margin-top: 8px;
  }
  .missing {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-bottom: 16px;
  }
  .missing span {
    flex: 1;
  }
  .grid {
    display: grid;
    grid-template-columns: minmax(0, 2fr) minmax(240px, 1fr);
    gap: 16px;
  }
  .history {
    margin-top: 16px;
  }
  .history svg {
    width: 100%;
    height: 64px;
    display: block;
    margin-top: 6px;
  }
  .history polyline {
    stroke: var(--accent);
    stroke-width: 2;
  }
  .axis {
    display: flex;
    justify-content: space-between;
    font-size: 11px;
    margin-top: 4px;
  }
  .small {
    font-size: 12px;
  }
  .plate,
  .battery {
    padding: 24px;
  }
  .plate-head {
    display: flex;
    align-items: flex-start;
    justify-content: space-between;
    margin-bottom: 32px;
  }
  .name {
    font-size: 20px;
    line-height: 28px;
    font-weight: 500;
  }
  .gauge-label {
    display: flex;
    justify-content: space-between;
    margin-bottom: 8px;
  }
  /* The moment: a machined storage meter with a fine scale. */
  .meter {
    position: relative;
    height: 20px;
    border-radius: 6px;
    background: repeating-linear-gradient(90deg, transparent 0 calc(10% - 1px), var(--line-strong) calc(10% - 1px) 10%), var(--raised);
    box-shadow: inset 0 0 0 1px var(--line);
    overflow: hidden;
    margin-bottom: 8px;
  }
  .meter span {
    position: absolute;
    inset: 0 auto 0 0;
    background: var(--accent);
    border-radius: 6px 0 0 6px;
    transition: width 500ms var(--ease);
  }
  .big {
    font-size: 32px;
    line-height: 40px;
    font-weight: 500;
    margin-bottom: 16px;
  }
  dl {
    margin: 0;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  dl div {
    display: flex;
    justify-content: space-between;
    gap: 12px;
  }
  dt {
    color: var(--text-2);
  }
  dd {
    margin: 0;
  }
  .details {
    margin-top: 32px;
  }
  .details-head {
    display: flex;
    align-items: center;
    gap: 4px;
    margin-bottom: 8px;
  }
  .details-head .section-title {
    margin: 0;
  }
  .key {
    width: 200px;
  }
  .val {
    user-select: text;
  }
  .copy-cell {
    width: 40px;
    text-align: right;
  }
  /* Faint until the row is hovered or the button has focus, so the table stays calm. */
  .copy {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    width: 28px;
    height: 28px;
    padding: 0;
    border: 0;
    border-radius: 6px;
    background: transparent;
    color: var(--muted);
    opacity: 0.35;
    cursor: pointer;
    transition: opacity 120ms, background-color 120ms;
  }
  tr:hover .copy,
  .copy:focus-visible,
  .copy.done {
    opacity: 1;
  }
  .copy:hover {
    background: color-mix(in srgb, currentColor 12%, transparent);
  }
  @media (prefers-reduced-motion: reduce) {
    .copy {
      transition: none;
    }
  }
</style>
