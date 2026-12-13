<!-- Settings: backup folder, keep-rules for older versions, data folder location, privacy and About with View Logs, Report a Problem and Licences. -->
<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { revealItemInDir } from "@tauri-apps/plugin-opener";
  import { Bug, FileText, FolderOpen, FolderSearch, Scale } from "@lucide/svelte";
  import { help } from "../lib/help";
  import { onMount } from "svelte";
  import { api, errText, fileManager, type AppInfo, type KeepRules } from "../lib/api";
  import { ui } from "../lib/ui.svelte";

  let { info, onInfo }: { info: AppInfo | null; onInfo: (i: AppInfo) => void } = $props();

  let rules = $state<KeepRules | null>(null);
  let rulesError = $state("");
  onMount(() => {
    api.keepRules().then((r) => (rules = r)).catch((e) => (rulesError = errText(e)));
  });
  async function saveRules() {
    if (!rules) return;
    const clamp = (n: number, max: number) => Math.min(max, Math.max(0, Math.round(Number(n) || 0)));
    rules = { ...rules, days: clamp(rules.days, 3650), weeks: clamp(rules.weeks, 520), months: clamp(rules.months, 1200) };
    try {
      await api.setKeepRules(rules);
      rulesError = "";
    } catch (e) {
      rulesError = errText(e);
    }
  }

  async function choose() {
    const dir = await open({ directory: true, title: "Choose the backup folder" });
    if (!dir || Array.isArray(dir)) return;
    await setFolder(dir);
  }
  async function setFolder(dir: string) {
    try {
      await api.setBackupFolder(dir);
      onInfo(await api.appInfo());
    } catch (e) {
      ui.tell("Could not change the folder", errText(e));
    }
  }
</script>

<div class="page narrow">
  <header class="page-head"><h1>Settings</h1></header>

  {#if info}
    <section class="block">
      <h2 class="section-title">Backup folder</h2>
      <p class="t-2">New backups are saved here. Existing backups stay where they are.</p>
      <p class="mono path">{info.backup_root}</p>
      <div class="row">
        <button class="btn" onclick={choose}><FolderOpen size={16} strokeWidth={1.5} />Change…</button>
        <button class="btn quiet" onclick={() => revealItemInDir(info!.backup_root)}><FolderSearch size={16} strokeWidth={1.5} />Show in {fileManager}</button>
        {#if info.backup_folder}<button class="btn quiet" onclick={() => setFolder("")}>Use default</button>{/if}
      </div>
    </section>

    <section class="block">
      <h2 class="section-title">Older versions</h2>
      <p class="t-2">
        Each backup is kept as a version. Keep-rules choose which older versions to keep, so the backup folder doesn't keep growing.
        Nothing is removed until you select <strong>Tidy up versions…</strong> on the Backups page and confirm. Removed versions go to the Trash.
      </p>
      {#if rules}
        <label class="check"><input type="checkbox" bind:checked={rules.enabled} onchange={saveRules} />Use keep-rules</label>
        <div class="rules" class:off={!rules.enabled}>
          <label>Keep every version for <input type="number" min="0" bind:value={rules.days} onchange={saveRules} disabled={!rules.enabled} /> days,</label>
          <label>then one a week for <input type="number" min="0" bind:value={rules.weeks} onchange={saveRules} disabled={!rules.enabled} /> weeks,</label>
          <label>then one a month for <input type="number" min="0" bind:value={rules.months} onchange={saveRules} disabled={!rules.enabled} /> months,</label>
          <label class="check"><input type="checkbox" bind:checked={rules.yearly} onchange={saveRules} disabled={!rules.enabled} />then one a year.</label>
        </div>
        <p class="t-muted small">The latest backup of each device is always kept.</p>
      {/if}
      {#if rulesError}<p class="notice bad">{rulesError}</p>{/if}
    </section>

    <section class="block">
      <h2 class="section-title">Data folder</h2>
      <p class="t-2">
        Settings, saved copies for Undo and default backups are kept in this folder next to iDeviceX. Move iDeviceX together with this folder to take everything with it.
      </p>
      <p class="mono path">{info.data_dir}</p>
    </section>

    <section class="block">
      <h2 class="section-title">Privacy</h2>
      <p class="t-2">
        iDeviceX works offline. It talks only to devices connected to this computer and has no accounts, tracking or analytics.
        It goes online only when you select the version number, to ask GitHub for the latest release, and when you choose Report a Problem, which opens GitHub in your browser.
      </p>
      <p class="t-2 gap">
        It keeps a log file, iDeviceX.log, in its data folder. The log records what the app does and any errors, including file names, to help fix problems. It never leaves your computer unless you send it.
      </p>
    </section>

    <section class="block">
      <h2 class="section-title">About</h2>
      <p class="t-2">
        iDeviceX v{info.version}{info.version.includes("-") ? (info.version.endsWith("-dev") ? " (development build)" : " (test build)") : ""}. Free software under the GNU General Public License v3 or later.
        iDeviceX is not affiliated with or endorsed by Apple Inc. iPhone and iPad are trademarks of Apple Inc.
      </p>
      <div class="row gap">
        <button class="btn" title={`Show the log file in ${fileManager === "file manager" ? "the file manager" : fileManager}`} onclick={() => help.viewLogs(info)}>
          <FileText size={16} strokeWidth={1.5} />View Logs
        </button>
        <button class="btn" title="Open a bug report on GitHub with your version filled in" onclick={() => help.reportProblem()}>
          <Bug size={16} strokeWidth={1.5} />Report a Problem…
        </button>
        <button class="btn quiet" onclick={() => help.licences()}><Scale size={16} strokeWidth={1.5} />Licences</button>
      </div>
      <p class="t-muted small">Reporting a problem needs a free GitHub account. Nothing is sent until you submit the report there.</p>
    </section>
  {/if}
</div>

<style>
  .narrow {
    max-width: 720px;
  }
  .block {
    margin-bottom: 32px;
  }
  .check {
    display: inline-flex;
    align-items: center;
    gap: 8px;
    margin-top: 12px;
  }
  .rules {
    display: flex;
    flex-direction: column;
    gap: 8px;
    margin: 8px 0 0 24px;
  }
  .rules .check {
    margin-top: 0;
  }
  .rules.off {
    opacity: 0.5;
  }
  .rules label {
    display: inline-flex;
    align-items: center;
    gap: 8px;
  }
  .rules input[type="number"] {
    width: 72px;
    height: 30px;
    padding: 0 8px;
    border: 1px solid var(--line-strong);
    border-radius: 8px;
    background: var(--card);
    color: var(--text);
    font: inherit;
  }
  .small {
    font-size: 12px;
    margin-top: 8px;
  }
  .block .section-title {
    margin-bottom: 4px;
  }
  .path {
    margin: 12px 0;
    padding: 8px 12px;
    background: var(--raised);
    border-radius: 8px;
    word-break: break-all;
    user-select: text;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .gap {
    margin-top: 12px;
  }
  .small {
    font-size: 12px;
    margin-top: 8px;
  }
</style>
