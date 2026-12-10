<!-- Settings: backup folder, data folder location and About. -->
<script lang="ts">
  import { open } from "@tauri-apps/plugin-dialog";
  import { revealItemInDir } from "@tauri-apps/plugin-opener";
  import { FolderOpen, FolderSearch } from "@lucide/svelte";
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
        iDeviceX works offline. It talks only to devices connected to this computer and sends nothing over the internet. It has no accounts, tracking or analytics.
      </p>
    </section>

    <section class="block">
      <h2 class="section-title">About</h2>
      <p class="t-2">
        iDeviceX {info.version === "0.0.0" ? "development build" : `v${info.version}`}. Free software under the GNU General Public License v3 or later.
        iDeviceX is not affiliated with or endorsed by Apple Inc. or DigiDNA. iPhone and iPad are trademarks of Apple Inc.
      </p>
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
    gap: 8px;
  }
</style>
