<!-- Table of backups with Open, Show in folder, Verify, Compare, Export a copy, Restore and Delete (to the Trash). -->
<script lang="ts">
  import { revealItemInDir } from "@tauri-apps/plugin-opener";
  import { open } from "@tauri-apps/plugin-dialog";
  import { Archive, FolderOpen, FolderSearch, GitCompareArrows, Lock, RotateCcw, ShieldCheck, Trash2 } from "@lucide/svelte";
  import { api, bytes, errText, fileManager, trashName, when, type BackupEntry, type DeviceSummary } from "../lib/api";
  import { ui } from "../lib/ui.svelte";
  import { forgotPassword } from "../lib/help";

  let {
    backups,
    devices,
    onChanged,
    showDevice = true,
  }: { backups: BackupEntry[]; devices: DeviceSummary[]; onChanged: () => void; showDevice?: boolean } = $props();

  let sizes = $state<Record<string, number>>({});

  // Sizes are read one at a time in the background, as large backups take a moment.
  $effect(() => {
    const todo = backups.map((b) => b.path).filter((p) => !(p in sizes));
    let stop = false;
    (async () => {
      for (const p of todo) {
        if (stop) return;
        try {
          sizes[p] = await api.backupSize(p);
        } catch {
          /* size stays unknown */
        }
      }
    })();
    return () => {
      stop = true;
    };
  });

  function kindLabel(b: BackupEntry) {
    if (b.kind === "current") return b.complete ? "Latest" : "Latest (incomplete)";
    if (b.kind === "version") return "Version";
    return "Finder / Apple Devices";
  }

  /** Checks that every file of the backup is there and readable. Encrypted backups need their password. */
  async function verify(b: BackupEntry) {
    let password: string | null = null;
    if (b.encrypted && !(await api.savedPassword(b.udid).catch(() => false))) {
      const v = await ui.ask({
        title: `Verify the backup of ${b.device_name}?`,
        body: "iDeviceX checks that every file in the backup is there, complete and readable. This backup is encrypted, so the check needs its password. The backup is not changed.",
        fields: [{ key: "pw", label: "Backup password", type: "password" }],
        details: forgotPassword,
        confirm: "Verify",
      });
      if (!v) return;
      password = v.pw || null;
    }
    await ui.run(`Verify the backup of ${b.device_name}`, (id) => api.verifyBackup(b.path, password, id));
  }

  async function restore(b: BackupEntry) {
    const paired = devices.filter((d) => d.paired);
    if (!paired.length) return ui.tell("No device to restore to", "Connect and pair the device you want to restore, then try again.");
    let target = paired.find((d) => d.udid.toLowerCase() === b.udid.toLowerCase()) ?? paired[0];
    if (paired.length > 1) {
      const v = await ui.ask({
        title: "Restore to which device?",
        body: paired.map((d, i) => `${i + 1}. ${d.name} (${d.model})`).join("\n"),
        fields: [{ key: "n", label: "Device number", value: String(paired.indexOf(target) + 1) }],
        confirm: "Next",
      });
      if (!v) return;
      const pick = paired[Number(v.n) - 1];
      if (!pick) return ui.tell("Unknown device", "Enter one of the numbers shown.");
      target = pick;
    }
    const fields = b.encrypted ? [{ key: "pw", label: "Backup password", type: "password" as const }] : [];
    const saved = b.encrypted ? await api.savedPassword(b.udid).catch(() => false) : false;
    const store = saved ? await api.passwordStoreName().catch(() => "the password store") : "";
    const v = await ui.ask({
      title: `Restore ${target.name}?`,
      body: `All content and settings on ${target.name} are replaced with the backup of ${b.device_name} from ${when(b.date)}. Turn off Find My on the device first. The backup itself is not changed.${saved ? ` Leave the password empty to use the one saved in ${store}.` : ""}`,
      fields,
      details: b.encrypted ? forgotPassword : undefined,
      confirm: "Restore",
      danger: true,
    });
    if (!v) return;
    await ui.run(`Restore ${target.name}`, (id) => api.restore(target.udid, b.path, v.pw ?? null, id));
  }

  async function exportCopy(b: BackupEntry) {
    const v = await ui.ask({
      title: "Export a copy of this backup",
      body: `${b.device_name}, ${when(b.date)}${b.path in sizes ? `, ${bytes(sizes[b.path])}` : ""}. The copy holds the backup folder itself, so Finder, iTunes, Apple Devices or iDeviceX can use it again. The backup here is not changed.`,
      fields: [{ key: "zip", label: "Save as one .zip file (otherwise a folder)", type: "checkbox", value: "1" }],
      confirm: "Choose folder…",
    });
    if (!v) return;
    const dest = await open({ directory: true, title: "Choose where to save the copy" });
    if (!dest || Array.isArray(dest)) return;
    await ui.run(`Export backup of ${b.device_name}`, (id) => api.backupExportCopy(b.path, dest, v.zip === "1", id));
  }

  async function remove(b: BackupEntry) {
    const yes = await ui.confirm({
      title: `Move this backup to the ${trashName}?`,
      body: `${b.device_name}, ${when(b.date)}. You can put it back from the ${trashName} until you empty it.`,
      confirm: `Move to ${trashName}`,
      danger: true,
    });
    if (!yes) return;
    try {
      await api.deleteBackup(b.path);
      onChanged();
    } catch (e) {
      ui.tell("Could not delete", errText(e));
    }
  }
</script>

<div class="card scroll">
  {#if !backups.length}
    <p class="empty">No backups yet.</p>
  {:else}
    <table class="list">
      <thead>
        <tr>
          {#if showDevice}<th>Device</th>{/if}
          <th>Date</th><th class="right">Size</th><th></th>
        </tr>
      </thead>
      <tbody>
        {#each backups as b (b.path)}
          <tr>
            {#if showDevice}
              <td class="wrap">{b.device_name}{#if b.model}<span class="model t-muted">{b.model}</span>{/if}</td>
            {/if}
            <td class="num wrap">
              {when(b.date)}
              {#if b.encrypted}<span class="lock" title="Encrypted"><Lock size={14} strokeWidth={1.5} /></span>{/if}
              <span class="sub t-muted">{kindLabel(b)}{b.ios_version ? ` · iOS ${b.ios_version}` : ""}</span>
            </td>
            <td class="right mono t-2">{b.path in sizes ? bytes(sizes[b.path]) : "…"}</td>
            <td class="right actions"><div class="row-actions">
              <button class="btn quiet sq" title={`Show in ${fileManager}`} aria-label={`Show in ${fileManager}`} onclick={() => revealItemInDir(b.path)}>
                <FolderSearch size={16} strokeWidth={1.5} />
              </button>
              <button class="btn quiet sq" title="Verify" aria-label="Verify" onclick={() => verify(b)}>
                <ShieldCheck size={16} strokeWidth={1.5} />
              </button>
              {#if backups.some((o) => o.path !== b.path && o.udid.toLowerCase() === b.udid.toLowerCase())}
                <button class="btn quiet sq" title="Compare with another backup" aria-label="Compare" onclick={() => (ui.compare = b)}>
                  <GitCompareArrows size={16} strokeWidth={1.5} />
                </button>
              {/if}
              <button class="btn quiet sq" title="Export a copy" aria-label="Export a copy" onclick={() => exportCopy(b)}>
                <Archive size={16} strokeWidth={1.5} />
              </button>
              <button class="btn quiet" title="Browse the messages, photos and files in this backup" aria-label="Open" onclick={() => (ui.browse = b)}><FolderOpen size={16} strokeWidth={1.5} /><span class="label">Open</span></button>
              <button class="btn quiet" title="Restore this backup to a connected device" aria-label="Restore" onclick={() => restore(b)}><RotateCcw size={16} strokeWidth={1.5} /><span class="label">Restore</span></button>
              <button class="btn quiet sq" title={`Move to ${trashName}`} aria-label={`Move to ${trashName}`} onclick={() => remove(b)}>
                <Trash2 size={16} strokeWidth={1.5} />
              </button>
            </div></td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}
</div>
<p class="t-muted foot">Versions share unchanged files, so their sizes overlap. Restore and delete never change other versions.</p>

<style>
  .lock {
    display: inline-flex;
    vertical-align: -2px;
    margin-left: 6px;
    color: var(--muted);
  }
  .actions {
    width: 1%;
  }
  /* The device and date may wrap in a narrow window; the size and buttons stay on one line. */
  td.wrap {
    white-space: normal;
  }
  .row-actions {
    display: flex;
    justify-content: flex-end;
    gap: 2px;
  }
  /* Icon-only buttons are 32 px squares, so all the row's buttons fit beside the date and size. */
  .sq {
    width: 32px;
    padding: 0;
    justify-content: center;
  }
  /* The model, the type and the iOS version sit on a second line so the buttons fit in a narrow window. */
  .model,
  .sub {
    display: block;
    font-size: 12px;
    line-height: 16px;
  }
  .scroll {
    overflow-x: auto;
    container-type: inline-size;
  }
  /* In a narrow window, Open and Restore show only their icons; their tooltips still name them. */
  @container (max-width: 790px) {
    .label {
      display: none;
    }
    .row-actions .btn {
      width: 32px;
      padding: 0;
      justify-content: center;
    }
  }
  .foot {
    font-size: 12px;
    margin-top: 8px;
  }
</style>
