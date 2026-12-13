<!-- Compare two backups of a device by their data: photos, apps, messages, contacts, notes and more, each with what was added, removed or changed. Reads only. -->
<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { listen } from "@tauri-apps/api/event";
  import { ArrowLeft, ArrowRight, CircleAlert, LoaderCircle } from "@lucide/svelte";
  import { api, errText, when, type BackupEntry, type CompareSection } from "../lib/api";
  import { ui } from "../lib/ui.svelte";
  import { forgotPassword, help } from "../lib/help";

  let { backup }: { backup: BackupEntry } = $props();

  let others = $state<BackupEntry[]>([]);
  // svelte-ignore state_referenced_locally
  let newer = $state(backup.path);
  let older = $state("");
  let saved = $state(false);
  let password = $state("");
  let askPassword = $state(false);
  let passwordNote = $state("");
  let running = $state(false);
  let opId = "";
  let message = $state("");
  let error = $state("");
  let result = $state<CompareSection[] | null>(null);
  let unlisten: (() => void) | null = null;

  const label = (b: BackupEntry) => `${when(b.date)} · ${b.kind === "current" ? "Latest" : b.kind === "version" ? "Version" : "Finder / Apple Devices"}`;
  let byPath = $derived(new Map(others.map((b) => [b.path, b])));
  let encrypted = $derived([byPath.get(older), byPath.get(newer)].some((b) => b?.encrypted));
  /** A password must be typed: the backups are encrypted and none is saved, or one was refused. */
  let needsPassword = $derived(askPassword || (encrypted && !saved));
  let changes = $derived(result?.filter((s) => s.state === "ok" && s.added + s.removed + s.changed > 0) ?? []);
  let same = $derived(result?.filter((s) => s.state === "ok" && s.added + s.removed + s.changed === 0) ?? []);
  let absent = $derived(result?.filter((s) => s.state === "absent") ?? []);
  let failed = $derived(result?.filter((s) => s.state === "error") ?? []);

  onMount(async () => {
    try {
      const all = (await api.listBackups()).backups;
      others = all.filter((b) => b.udid.toLowerCase() === backup.udid.toLowerCase()).sort((a, b) => b.date - a.date);
      older = others.find((b) => b.date < backup.date)?.path ?? others.find((b) => b.path !== backup.path)?.path ?? "";
    } catch (e) {
      error = errText(e);
    }
    saved = await api.savedPassword(backup.udid).catch(() => false);
    unlisten = await listen<{ op_id: string; message: string }>("op-progress", (e) => {
      if (e.payload.op_id === opId) message = e.payload.message;
    });
  });
  onDestroy(() => {
    unlisten?.();
    if (running) api.cancelOp(opId);
  });

  function swap() {
    [older, newer] = [newer, older];
  }

  async function run() {
    if (!older || !newer || older === newer) return;
    // Compare older to newer by date, whichever way round they were picked.
    let [a, b] = [byPath.get(older)!, byPath.get(newer)!];
    if (a.date > b.date) [a, b] = [b, a];
    running = true;
    error = "";
    result = null;
    message = "Opening the backups…";
    opId = crypto.randomUUID();
    try {
      result = await api.compareBackups(a.path, b.path, password || null, opId);
      askPassword = false;
    } catch (e) {
      const msg = errText(e);
      if (msg.startsWith("This backup is encrypted") || msg.startsWith("Wrong password")) {
        askPassword = true;
        passwordNote = msg.startsWith("Wrong") ? "Wrong password. Enter the backup password of this device." : "These backups are encrypted. Enter the backup password of this device.";
      } else if (msg !== "Cancelled.") {
        error = msg;
      }
    }
    running = false;
  }

  function stop() {
    api.cancelOp(opId);
  }

  const sign = (line: string) => (line.startsWith("+") ? "add" : line.startsWith("−") ? "del" : "chg");
  function counts(s: CompareSection) {
    return [s.added && `${s.added} added`, s.removed && `${s.removed} removed`, s.changed && `${s.changed} changed`].filter(Boolean).join(" · ");
  }
</script>

<div class="page">
  <button class="btn quiet back" onclick={() => (ui.compare = null)}><ArrowLeft size={16} strokeWidth={1.5} />Backups</button>
  <header class="page-head">
    <div>
      <h1>Compare backups of {backup.device_name}</h1>
      <p class="t-2 sub">See what was added or removed between two backups. The backups are not changed.</p>
    </div>
  </header>

  {#if others.length < 2 && !error}
    <p class="notice">There is only one backup of this device, so there is nothing to compare it with yet.</p>
  {:else}
    <div class="card pick">
      <label>Older <select bind:value={older} aria-label="Older backup">{#each others as b (b.path)}<option value={b.path}>{label(b)}</option>{/each}</select></label>
      <button class="btn quiet" onclick={swap} aria-label="Swap" title="Swap"><ArrowRight size={16} strokeWidth={1.5} /></button>
      <label>Newer <select bind:value={newer} aria-label="Newer backup">{#each others as b (b.path)}<option value={b.path}>{label(b)}</option>{/each}</select></label>
      <span class="spacer"></span>
      {#if running}
        <button class="btn" onclick={stop}>Cancel</button>
      {:else}
        <button class="btn primary" disabled={!older || !newer || older === newer || (needsPassword && !password)} onclick={run}>Compare</button>
      {/if}
    </div>
    {#if older === newer}<p class="t-muted hint">Choose two different backups.</p>{/if}
    {#if needsPassword}
      <div class="card pw">
        <p class="t-2">{passwordNote || "These backups are encrypted. Enter the backup password of this device."}</p>
        <input type="password" bind:value={password} aria-label="Backup password" autocomplete="off" />
        <details class="more"><summary>{forgotPassword.summary}</summary><p class="t-2 pre">{forgotPassword.text}</p></details>
      </div>
    {/if}
  {/if}

  {#if error}<p class="notice bad">{error}</p>{/if}
  {#if running}
    <p class="t-2 status"><LoaderCircle size={16} strokeWidth={1.5} class="spin" />{message || "Comparing…"}</p>
  {/if}

  {#if result}
    {#if !changes.length && !failed.length}
      <p class="notice">No changes found in the data iDeviceX can read.</p>
    {/if}
    {#each changes as s (s.name)}
      <details class="card section" open={changes.length <= 6}>
        <summary><span class="name">{s.name}</span><span class="t-2">{counts(s)}</span></summary>
        <ul>
          {#each s.items as line}<li class={sign(line)}>{line}</li>{/each}
          {#if s.items.length < s.added + s.removed + s.changed}<li class="t-muted">…and {s.added + s.removed + s.changed - s.items.length} more</li>{/if}
        </ul>
      </details>
    {/each}
    {#each failed as s (s.name)}
      <p class="notice bad"><CircleAlert size={14} strokeWidth={1.5} /> {s.name} could not be compared: {s.error}</p>
    {/each}
    {#if failed.length}<button class="btn quiet" onclick={help.reportProblem}>Report a Problem</button>{/if}
    {#if same.length}<p class="t-muted foot">No changes: {same.map((s) => s.name).join(", ")}.</p>{/if}
    {#if absent.length}<p class="t-muted foot">In neither backup: {absent.map((s) => s.name).join(", ")}.</p>{/if}
  {/if}
</div>

<style>
  .back {
    margin: -8px 0 8px -8px;
  }
  .sub {
    margin-top: 4px;
  }
  .pick {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px 12px;
    padding: 12px 16px;
    margin-bottom: 12px;
  }
  .pick label {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }
  .pw {
    padding: 12px 16px;
    margin-bottom: 12px;
    display: flex;
    flex-direction: column;
    gap: 8px;
  }
  .pw input {
    max-width: 320px;
  }
  .pre {
    white-space: pre-line;
    font-size: 13px;
    margin-top: 8px;
  }
  .hint,
  .foot {
    font-size: 12px;
    margin: 8px 0;
  }
  .status {
    display: flex;
    align-items: center;
    gap: 8px;
    margin: 12px 0;
  }
  .section {
    margin-bottom: 8px;
    padding: 12px 16px;
  }
  .section summary {
    display: flex;
    gap: 12px;
    cursor: pointer;
  }
  .name {
    font-weight: 500;
  }
  .section ul {
    list-style: none;
    margin: 12px 0 0;
    padding: 0;
    max-height: 320px;
    overflow-y: auto;
    font-size: 13px;
    line-height: 1.7;
    user-select: text;
  }
  .add {
    color: var(--accent);
  }
  .del {
    color: var(--bad);
  }
  .chg {
    color: var(--text-2);
  }
</style>
