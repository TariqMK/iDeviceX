<!-- Backup for one device: back up now, where backups go, Wi-Fi sync, encryption and its password, and the saved versions with Restore. -->
<script lang="ts">
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { revealItemInDir } from "@tauri-apps/plugin-opener";
  import { FolderInput, FolderSearch, HardDriveDownload, KeyRound, Lock, LockOpen } from "@lucide/svelte";
  import { api, bytes, errText, fileManager, isMac, isWindows, type BackupEntry, type DeviceSummary } from "../lib/api";
  import { ui } from "../lib/ui.svelte";
  import { forgotPassword, help } from "../lib/help";
  import { tidyUp } from "../lib/tidy";
  import BackupTable from "./BackupTable.svelte";

  let { device }: { device: DeviceSummary } = $props();
  let backups = $state<BackupEntry[]>([]);
  let encrypted = $state<boolean | null>(null);
  /** Data in use on the device, from its Overview, for the free-space check. */
  let deviceUsed = $state<number | null>(null);
  let rulesOn = $state(false);
  let wifi = $state<boolean | null>(null);
  let wifiBusy = $state(false);
  const linux = !isMac && !isWindows;

  async function toggleWifi() {
    if (wifi == null) return;
    wifiBusy = true;
    try {
      await api.setWifiSync(device.udid, !wifi);
      wifi = !wifi;
    } catch (e) {
      ui.tell("Could not change Wi-Fi sync", `${errText(e)} Connect the device with a cable, unlock it, and try again.`);
    }
    wifiBusy = false;
  }
  let busy = $state(false);
  let saved = $state(false);
  let store = $state("password store");
  let folder = $state<{ path: string; custom: boolean } | null>(null);

  const remember = () => ({ key: "remember", label: `Remember the password in ${store}`, type: "checkbox" as const });

  async function load() {
    api.savedPassword(device.udid).then((v) => (saved = v)).catch(() => (saved = false));
    api.keepRules().then((r) => (rulesOn = r.enabled)).catch(() => {});
    api.wifiSync(device.udid).then((v) => (wifi = v)).catch(() => (wifi = null));
    api.deviceBackupFolder(device.udid).then((f) => (folder = f)).catch(() => {});
    try {
      const l = await api.listBackups();
      backups = l.backups.filter((b) => b.udid.toLowerCase() === device.udid.toLowerCase());
    } catch {
      backups = [];
    }
    api
      .overview(device.udid)
      .then((o) => {
        encrypted = o.backup_encrypted;
        deviceUsed = o.storage_total != null && o.storage_free != null ? Math.max(0, o.storage_total - o.storage_free) : null;
      })
      .catch(() => {});
  }

  /** Warns when the drive with the backups may be too full. Returns false if the user stops. */
  async function enoughSpace(): Promise<boolean> {
    const sp = await api.backupSpace(device.udid, deviceUsed).catch(() => null);
    if (!sp || sp.free == null || !sp.needed || sp.free >= sp.needed) return true;
    return ui.confirm({
      title: "Not much space for this backup",
      body:
        `The drive that holds the backups has ${bytes(sp.free)} free. ` +
        (sp.first
          ? `A first backup of ${device.name} can need up to ${bytes(sp.needed)}, the data in use on it. It is usually less, as apps and iCloud data are left out. `
          : `A new backup copies only what changed, which is usually less than ${bytes(sp.needed)}. `) +
        `If the drive fills up, the backup stops and earlier versions stay as they were. To use another drive, select Change… under the backup folder.`,
      confirm: "Back up anyway",
    });
  }

  async function backUp() {
    if (!(await enoughSpace())) return;
    busy = true;
    await ui.run(`Back up ${device.name}`, (id) => api.startBackup(device.udid, id));
    busy = false;
    load();
  }

  async function toggleEncryption() {
    if (encrypted) {
      const v = await ui.ask({
        title: "Turn off backup encryption",
        body: `Enter the backup password${saved ? `, or leave it empty to use the one saved in ${store}` : ""}. The device may also ask for its passcode. Later backups will not include saved passwords, Health data or call history.`,
        fields: [{ key: "pw", label: "Backup password", type: "password" }],
        details: forgotPassword,
        confirm: "Turn off",
      });
      if (!v) return;
      await ui.run("Turn off backup encryption", (id) => api.setEncryption(device.udid, v.pw || null, null, false, id), false);
    } else {
      const v = await ui.ask({
        title: "Turn on backup encryption",
        body: "Encrypted backups also keep saved passwords, Health data and call history. Keep the password safe. Without it, encrypted backups cannot be restored.",
        fields: [
          { key: "pw", label: "New password", type: "password" },
          { key: "pw2", label: "Repeat password", type: "password" },
          remember(),
        ],
        confirm: "Turn on",
      });
      if (!v) return;
      if (!v.pw || v.pw !== v.pw2) return ui.tell("Passwords do not match", "Enter the same password in both fields.");
      await ui.run("Turn on backup encryption", (id) => api.setEncryption(device.udid, null, v.pw, v.remember === "1", id), false);
    }
    load();
  }

  async function changePassword() {
    const v = await ui.ask({
      title: "Change the backup password",
      body: `The device may ask for its passcode. Later backups use the new password. Backups already made keep the password they were made with.${saved ? ` Leave the current password empty to use the one saved in ${store}.` : ""}`,
      fields: [
        { key: "old", label: "Current password", type: "password" },
        { key: "pw", label: "New password", type: "password" },
        { key: "pw2", label: "Repeat new password", type: "password" },
        { ...remember(), value: saved ? "1" : "" },
      ],
      details: forgotPassword,
      confirm: "Change",
    });
    if (!v) return;
    if (!v.pw || v.pw !== v.pw2) return ui.tell("Passwords do not match", "Enter the same new password in both fields.");
    await ui.run("Change backup password", (id) => api.setEncryption(device.udid, v.old || null, v.pw, v.remember === "1", id), false);
    load();
  }

  async function forget() {
    const yes = await ui.confirm({
      title: "Forget the saved password?",
      body: `The backup password for ${device.name} is removed from ${store}. Backups are not changed. You will need to type the password to open or restore them.`,
      confirm: "Forget",
    });
    if (!yes) return;
    try {
      await api.forgetPassword(device.udid);
    } catch (e) {
      ui.tell("Could not forget the password", errText(e));
    }
    load();
  }

  async function chooseFolder() {
    const dir = await open({ directory: true, title: `Choose where to save backups of ${device.name}` });
    if (!dir || Array.isArray(dir)) return;
    setFolder(dir);
  }

  async function setFolder(dir: string) {
    try {
      folder = await api.setDeviceBackupFolder(device.udid, dir);
      load();
    } catch (e) {
      ui.tell("Could not use this folder", errText(e));
    }
  }

  onMount(() => {
    api.passwordStoreName().then((n) => (store = n)).catch(() => {});
  });
  onMount(load);
</script>

<div class="top">
  <section class="card now">
    <h2 class="section-title">Back up this device</h2>
    <p class="t-2">
      Saves a full backup on this computer. Each backup is kept as a version. Versions share unchanged files, so they use little extra space.
    </p>
    {#if encrypted && !saved}
      <p class="notice warn">
        This device encrypts its backups. To open or restore them, you need its backup password. It may have been set long ago in iTunes or Finder.
        <button class="link" onclick={help.forgotPassword}>Forgot the password?</button>
      </p>
    {/if}
    <button class="btn primary" onclick={backUp} disabled={busy}><HardDriveDownload size={16} strokeWidth={1.5} />Back up now</button>
    {#if folder}
      <div class="where">
        <span class="t-muted">Saved in {folder.custom ? "this device's own folder" : "the main backup folder"}</span>
        <span class="mono path">{folder.path}</span>
        <div class="row">
          <button class="btn quiet" onclick={chooseFolder}><FolderInput size={16} strokeWidth={1.5} />Change…</button>
          <button class="btn quiet" onclick={() => revealItemInDir(folder!.path)}><FolderSearch size={16} strokeWidth={1.5} />Show in {fileManager}</button>
          {#if folder.custom}<button class="btn quiet" onclick={() => setFolder("")}>Use main folder</button>{/if}
        </div>
      </div>
    {/if}
  </section>
  <section class="card enc">
    <h2 class="section-title">Encryption</h2>
    <p class="t-2">
      {#if encrypted == null}Checking…{:else if encrypted}On. Backups are protected with a password and include saved passwords and Health data.{:else}Off. Turn it on to include saved passwords, Health data and call history.{/if}
    </p>
    <div class="row">
      {#if encrypted}
        <button class="btn" onclick={changePassword}><KeyRound size={16} strokeWidth={1.5} />Change password</button>
      {/if}
      <button class="btn" onclick={toggleEncryption} disabled={encrypted == null}>
        {#if encrypted}<LockOpen size={16} strokeWidth={1.5} />Turn off{:else}<Lock size={16} strokeWidth={1.5} />Turn on{/if}
      </button>
    </div>
    {#if saved}
      <p class="t-muted saved">Password saved in {store}. <button class="link" onclick={forget}>Forget it</button></p>
    {/if}
    <h2 class="section-title wifi-title">Wi-Fi sync</h2>
    <p class="t-2">
      {#if wifi == null}Checking…{:else if wifi}On. When {device.name} and this computer are on the same Wi-Fi network, you can back it up without the cable.{:else}Off. Turn it on to back up over Wi-Fi, without the cable.{/if}
    </p>
    {#if wifi != null}
      <button class="btn" onclick={toggleWifi} disabled={wifiBusy}>{wifi ? "Turn off" : "Turn on"}</button>
    {/if}
    {#if linux && wifi}
      <p class="t-muted saved">On Linux, the usual usbmuxd service finds devices by cable only. Wi-Fi needs a version with network support, such as usbmuxd2.</p>
    {/if}
  </section>
</div>

<div class="list-head">
  <h2 class="section-title list-title">Backups of {device.name}</h2>
  <span class="spacer"></span>
  {#if rulesOn}
    <button class="btn quiet" onclick={async () => (await tidyUp(device.udid)) && load()}>Tidy up versions…</button>
  {/if}
</div>
<BackupTable {backups} devices={[device]} onChanged={load} showDevice={false} />

<style>
  .top {
    display: grid;
    grid-template-columns: minmax(0, 3fr) minmax(0, 2fr);
    gap: 16px;
    margin-bottom: 32px;
  }
  .now,
  .enc {
    padding: 24px;
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    gap: 12px;
  }
  .now .section-title,
  .enc .section-title {
    margin: 0;
  }
  .row {
    display: flex;
    flex-wrap: wrap;
    gap: 8px;
  }
  .where {
    display: flex;
    flex-direction: column;
    gap: 4px;
    margin-top: 8px;
    font-size: 12px;
    max-width: 100%;
  }
  .path {
    overflow-wrap: anywhere;
    color: var(--text-2);
  }
  .saved {
    font-size: 12px;
  }
  .wifi-title {
    margin-top: 12px !important;
  }
  .warn {
    font-size: 13px;
  }
  .link {
    border: none;
    background: none;
    padding: 0;
    color: var(--accent);
    cursor: pointer;
    font: inherit;
    text-decoration: underline;
  }
  .list-title {
    margin-bottom: 8px;
  }
  .list-head {
    display: flex;
    align-items: center;
    gap: 8px;
  }
</style>
