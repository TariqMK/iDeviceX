<!-- Backup for one device: back up now, encryption, and the saved versions with Restore. -->
<script lang="ts">
  import { onMount } from "svelte";
  import { HardDriveDownload, Lock, LockOpen } from "@lucide/svelte";
  import { api, type BackupEntry, type DeviceSummary } from "../lib/api";
  import { ui } from "../lib/ui.svelte";
  import BackupTable from "./BackupTable.svelte";

  let { device }: { device: DeviceSummary } = $props();
  let backups = $state<BackupEntry[]>([]);
  let encrypted = $state<boolean | null>(null);
  let busy = $state(false);

  async function load() {
    try {
      const l = await api.listBackups();
      backups = l.backups.filter((b) => b.udid.toLowerCase() === device.udid.toLowerCase());
    } catch {
      backups = [];
    }
    api.overview(device.udid).then((o) => (encrypted = o.backup_encrypted)).catch(() => {});
  }

  async function backUp() {
    busy = true;
    await ui.run(`Back up ${device.name}`, (id) => api.startBackup(device.udid, id));
    busy = false;
    load();
  }

  async function toggleEncryption() {
    if (encrypted) {
      const v = await ui.ask({
        title: "Turn off backup encryption",
        body: "Enter the backup password. The device may also ask for its passcode. Later backups will not include saved passwords, Health data or call history.",
        fields: [{ key: "pw", label: "Backup password", type: "password" }],
        confirm: "Turn off",
      });
      if (!v) return;
      await ui.run("Turn off backup encryption", async (id) => {
        await api.setEncryption(device.udid, v.pw, null, id);
        return "Backup encryption is off.";
      }, false);
    } else {
      const v = await ui.ask({
        title: "Turn on backup encryption",
        body: "Encrypted backups also keep saved passwords, Health data and call history. Keep the password safe. Without it, encrypted backups cannot be restored.",
        fields: [
          { key: "pw", label: "New password", type: "password" },
          { key: "pw2", label: "Repeat password", type: "password" },
        ],
        confirm: "Turn on",
      });
      if (!v) return;
      if (!v.pw || v.pw !== v.pw2) return ui.tell("Passwords do not match", "Enter the same password in both fields.");
      await ui.run("Turn on backup encryption", async (id) => {
        await api.setEncryption(device.udid, null, v.pw, id);
        return "Backup encryption is on.";
      }, false);
    }
    load();
  }

  onMount(load);
</script>

<div class="top">
  <section class="card now">
    <h2 class="section-title">Back up this device</h2>
    <p class="t-2">
      Saves a full backup on this computer. Each backup is kept as a version. Versions share unchanged files, so they use little extra space.
    </p>
    <button class="btn primary" onclick={backUp} disabled={busy}><HardDriveDownload size={16} strokeWidth={1.5} />Back up now</button>
  </section>
  <section class="card enc">
    <h2 class="section-title">Encryption</h2>
    <p class="t-2">
      {#if encrypted == null}Checking…{:else if encrypted}On. Backups are protected with a password and include saved passwords and Health data.{:else}Off. Turn it on to include saved passwords, Health data and call history.{/if}
    </p>
    <button class="btn" onclick={toggleEncryption} disabled={encrypted == null}>
      {#if encrypted}<LockOpen size={16} strokeWidth={1.5} />Turn off{:else}<Lock size={16} strokeWidth={1.5} />Turn on{/if}
    </button>
  </section>
</div>

<h2 class="section-title list-title">Backups of {device.name}</h2>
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
  .list-title {
    margin-bottom: 8px;
  }
</style>
