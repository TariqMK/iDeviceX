<!-- Device tools: live console, crash reports, I/O Registry export, restart, shut down and unpair. -->
<script lang="ts">
  import { onDestroy } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { open, save } from "@tauri-apps/plugin-dialog";
  import { Bug, Cpu, FileKey, Pause, Play, Power, RotateCw, Save, Trash2, Unlink } from "@lucide/svelte";
  import { api, errText, type DeviceSummary } from "../lib/api";
  import { ui } from "../lib/ui.svelte";

  let { device, onChanged }: { device: DeviceSummary; onChanged: () => void } = $props();
  const MAX = 20000;
  let lines = $state<string[]>([]);
  let running = $state(false);
  let filter = $state("");
  let consoleError = $state("");
  let box = $state<HTMLElement | null>(null);
  let shown = $derived(filter ? lines.filter((l) => l.toLowerCase().includes(filter.toLowerCase())) : lines);

  const unLines = listen<[string, string[]]>("syslog", (e) => {
    if (e.payload[0] !== device.udid) return;
    const atBottom = box ? box.scrollHeight - box.scrollTop - box.clientHeight < 40 : true;
    lines = [...lines, ...e.payload[1]].slice(-MAX);
    if (atBottom) queueMicrotask(() => box && (box.scrollTop = box.scrollHeight));
  });
  const unErr = listen<[string, string]>("syslog-error", (e) => {
    if (e.payload[0] === device.udid) {
      consoleError = e.payload[1];
      running = false;
    }
  });

  function toggleConsole() {
    consoleError = "";
    if (running) api.stopSyslog(device.udid);
    else api.startSyslog(device.udid);
    running = !running;
  }

  async function saveLog() {
    const path = await save({ defaultPath: `${device.name} console.log`, filters: [{ name: "Log", extensions: ["log", "txt"] }] });
    if (path) await api.writeTextFile(path, shown.join("\n") + "\n").catch((e) => ui.tell("Could not save", errText(e)));
  }

  async function crashReports() {
    const dest = await open({ directory: true, title: "Choose where to save the crash reports" });
    if (!dest || Array.isArray(dest)) return;
    await ui.run("Export crash reports", (id) => api.exportCrashReports(device.udid, dest, id));
  }

  async function ioreg() {
    const path = await save({ defaultPath: `${device.name} IORegistry.plist`, filters: [{ name: "Property list", extensions: ["plist"] }] });
    if (!path) return;
    await ui.run("Export I/O Registry", async () => {
      await api.exportIoRegistry(device.udid, path);
      return "I/O Registry saved.";
    }, false);
  }

  async function pairRecord() {
    const ok = await ui.confirm({
      title: "Export the pairing record?",
      body: "This file holds the keys that let this computer talk to the device. Anyone who has it can read data from the device while it is unlocked, from any computer. Keep it somewhere safe and do not share it.",
      confirm: "Choose where to save",
    });
    if (!ok) return;
    const path = await save({ defaultPath: `${device.name} pairing record.plist`, filters: [{ name: "Property list", extensions: ["plist"] }] });
    if (!path) return;
    await ui.run("Export pairing record", async () => {
      await api.exportPairRecord(device.udid, path);
      return "Pairing record saved.";
    }, false);
  }

  async function power(action: "restart" | "shutdown") {
    const word = action === "restart" ? "Restart" : "Shut down";
    if (!(await ui.confirm({ title: `${word} ${device.name}?`, body: "Unsaved work in apps on the device may be lost.", confirm: word }))) return;
    try {
      await api.power(device.udid, action);
    } catch (e) {
      ui.tell(`Could not ${word.toLowerCase()}`, errText(e));
    }
  }

  async function unpair() {
    const yes = await ui.confirm({
      title: `Unpair ${device.name}?`,
      body: "This computer forgets the device, and the device stops trusting this computer. Pair again to use it with iDeviceX. Backups are kept.",
      confirm: "Unpair",
      danger: true,
    });
    if (!yes) return;
    try {
      await api.unpair(device.udid);
      onChanged();
    } catch (e) {
      ui.tell("Could not unpair", errText(e));
    }
  }

  onDestroy(() => {
    if (running) api.stopSyslog(device.udid);
    unLines.then((f) => f());
    unErr.then((f) => f());
  });
</script>

<div class="layout">
  <section class="console-wrap">
    <div class="bar">
      <h2 class="section-title">Console</h2>
      <span class="spacer"></span>
      <input type="search" placeholder="Filter" bind:value={filter} aria-label="Filter console" />
      <button class="btn" onclick={toggleConsole}>
        {#if running}<Pause size={16} strokeWidth={1.5} />Pause{:else}<Play size={16} strokeWidth={1.5} />Start{/if}
      </button>
      <button class="btn quiet" onclick={() => (lines = [])} aria-label="Clear" title="Clear"><Trash2 size={16} strokeWidth={1.5} /></button>
      <button class="btn quiet" onclick={saveLog} disabled={!lines.length} aria-label="Save" title="Save"><Save size={16} strokeWidth={1.5} /></button>
    </div>
    <div class="console card mono" bind:this={box}>
      {#if consoleError}
        <p class="bad">{consoleError}</p>
      {:else if !lines.length}
        <p class="t-muted">{running ? "Waiting for messages…" : "Select Start to show the device's live log."}</p>
      {/if}
      {#each shown as l}<div class="line">{l}</div>{/each}
    </div>
    <p class="t-muted mono count">{shown.length} of {lines.length} lines kept (last {MAX.toLocaleString()})</p>
  </section>

  <aside class="tools">
    <h2 class="section-title">Diagnostics</h2>
    <button class="btn wide" onclick={crashReports}><Bug size={16} strokeWidth={1.5} />Export crash reports</button>
    <button class="btn wide" onclick={ioreg}><Cpu size={16} strokeWidth={1.5} />Export I/O Registry</button>

    <h2 class="section-title gap">Power</h2>
    <button class="btn wide" onclick={() => power("restart")}><RotateCw size={16} strokeWidth={1.5} />Restart</button>
    <button class="btn wide" onclick={() => power("shutdown")}><Power size={16} strokeWidth={1.5} />Shut down</button>

    <h2 class="section-title gap">Pairing</h2>
    <button class="btn wide" onclick={pairRecord}><FileKey size={16} strokeWidth={1.5} />Export pairing record</button>
    <button class="btn wide danger" onclick={unpair}><Unlink size={16} strokeWidth={1.5} />Unpair device</button>
  </aside>
</div>

<style>
  .layout {
    display: grid;
    grid-template-columns: minmax(0, 1fr) 240px;
    gap: 24px;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-bottom: 8px;
  }
  .bar .section-title {
    margin: 0;
  }
  .bar input {
    width: 200px;
  }
  .console {
    height: 480px;
    overflow: auto;
    padding: 12px 16px;
    user-select: text;
  }
  .line {
    white-space: pre-wrap;
    word-break: break-all;
  }
  .bad {
    color: var(--bad);
  }
  .count {
    margin-top: 8px;
  }
  .tools {
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .tools .section-title {
    margin: 0 0 4px;
  }
  .gap {
    margin-top: 16px !important;
  }
  .wide {
    justify-content: flex-start;
  }
</style>
