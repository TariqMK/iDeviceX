<!-- Settings: backup folder, data folder location, privacy and About with View Logs, Report a Problem and Licences. -->
<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { revealItemInDir } from "@tauri-apps/plugin-opener";
  import { Bug, FileText, FolderOpen, FolderSearch, Scale } from "@lucide/svelte";
  import { help } from "../lib/help";
  import { api, errText, fileManager, type AppInfo } from "../lib/api";
  import { ui } from "../lib/ui.svelte";

  let { info, onInfo }: { info: AppInfo | null; onInfo: (i: AppInfo) => void } = $props();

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
        iDeviceX is not affiliated with or endorsed by Apple Inc. or DigiDNA. iPhone and iPad are trademarks of Apple Inc.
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
