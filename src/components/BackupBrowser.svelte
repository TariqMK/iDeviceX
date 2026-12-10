<!-- An open backup: its files, messages, WhatsApp chats and contacts, with copy and export. Unlocks encrypted backups with their password. -->
<script lang="ts">
  import { onDestroy, onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { ArrowLeft, Download, File, Folder, LoaderCircle, Lock } from "@lucide/svelte";
  import { api, bytes, errText, when, type BackupEntry, type BEntry, type OpenedBackup } from "../lib/api";
  import { ui } from "../lib/ui.svelte";
  import BackupMessages from "./BackupMessages.svelte";
  import BackupContacts from "./BackupContacts.svelte";

  let { backup }: { backup: BackupEntry } = $props();

  type Place = { name: string; domain: string; path: string };
  let session = $state<OpenedBackup | null>(null);
  // svelte-ignore state_referenced_locally
  let status = $state(backup.encrypted ? "Waiting for the password…" : "Opening…");
  let failed = $state("");
  let trail = $state<Place[]>([]);
  let entries = $state<BEntry[]>([]);
  let selected = $state<Set<string>>(new Set());
  let listError = $state("");
  let loading = $state(false);
  let closed = false;
  let tabs = $state<string[]>(["Files"]);
  let tab = $state("Files");

  const key = (e: BEntry) => `${e.domain}\u0000${e.path}`;
  let here = $derived(trail.at(-1) ?? { name: "", domain: "", path: "" });

  function back() {
    ui.browse = null;
  }

  let store = "password store";
  let remember = false;

  async function askPassword(note: string): Promise<string | null> {
    const v = await ui.ask({
      title: `Unlock the backup of ${backup.device_name}`,
      body:
        note ||
        "This backup is encrypted. Enter the password that was set when backup encryption was turned on. iDeviceX keeps the unlocked keys in memory only while the backup is open.",
      fields: [
        { key: "pw", label: "Backup password", type: "password" },
        { key: "remember", label: `Remember the password in ${store}`, type: "checkbox" },
      ],
      confirm: "Unlock",
    });
    remember = v?.remember === "1";
    return v ? v.pw : null;
  }

  async function start() {
    store = await api.passwordStoreName().catch(() => store);
    // The first try sends no password: iDeviceX uses a saved one if there is one.
    let password: string | null = null;
    for (;;) {
      status = password || backup.encrypted ? "Unlocking the backup. This takes a few seconds…" : "Opening…";
      try {
        const s = await api.backupOpen(backup.path, password, remember);
        if (closed) return void api.backupClose(s.id);
        session = s;
        api.backupContents(s.id).then((c) => {
          tabs = ["Files", ...(c.messages ? ["Messages"] : []), ...(c.whatsapp ? ["WhatsApp"] : []), ...(c.contacts ? ["Contacts"] : [])];
        });
        break;
      } catch (e) {
        const msg = errText(e);
        if (msg.startsWith("This backup is encrypted") || msg.startsWith("Wrong password")) {
          status = "Waiting for the password…";
          const note = msg.startsWith("Wrong") ? msg : msg.includes("saved in") ? msg : "";
          password = await askPassword(note);
          if (password === null) return back();
          continue;
        }
        failed = msg;
        return;
      }
    }
    load();
  }

  async function load() {
    if (!session) return;
    loading = true;
    try {
      entries = await api.backupList(session.id, here.domain, here.path);
      listError = "";
    } catch (e) {
      entries = [];
      listError = errText(e);
    }
    selected = new Set();
    loading = false;
  }

  function enter(e: BEntry) {
    if (!e.is_dir) return;
    trail = [...trail, { name: e.name, domain: e.domain, path: e.path }];
    load();
  }

  function goTo(depth: number) {
    trail = trail.slice(0, depth);
    load();
  }

  function pick(ev: MouseEvent, e: BEntry) {
    const k = key(e);
    const next = new Set(ev.metaKey || ev.ctrlKey ? selected : []);
    if (next.has(k) && (ev.metaKey || ev.ctrlKey)) next.delete(k);
    else next.add(k);
    selected = next;
  }

  async function copyOut() {
    if (!session) return;
    const dest = await open({ directory: true, title: "Choose where to save the copies" });
    if (!dest || Array.isArray(dest)) return;
    const items = entries.filter((e) => selected.has(key(e))).map((e) => [e.domain, e.path] as [string, string]);
    const id = session.id;
    await ui.run(`Copy ${items.length} item${items.length === 1 ? "" : "s"} from the backup`, (op) => api.backupExport(id, items, dest, op));
  }

  onMount(start);
  onDestroy(() => {
    closed = true;
    if (session) api.backupClose(session.id);
  });
</script>

<div class="page">
  <button class="btn quiet back" onclick={back}><ArrowLeft size={16} strokeWidth={1.5} />Backups</button>
  <header class="page-head">
    <div>
      <h1>{backup.device_name}</h1>
      <p class="t-2 meta">
        {when(backup.date)}
        {#if backup.ios_version}<span class="t-muted"> · iOS {backup.ios_version}</span>{/if}
        {#if session}<span class="t-muted"> · {session.files.toLocaleString()} files</span>{/if}
        {#if session?.encrypted}<span class="lock" title="Encrypted"><Lock size={14} strokeWidth={1.5} /></span>{/if}
      </p>
    </div>
  </header>

  {#if failed}
    <p class="notice bad">{failed}</p>
  {:else if !session}
    <p class="t-2 status"><LoaderCircle size={16} strokeWidth={1.5} class="spin" />{status}</p>
  {:else}
    {#if tabs.length > 1}
      <div class="tabs" role="tablist">
        {#each tabs as t}
          <button class="tab" class:on={tab === t} role="tab" aria-selected={tab === t} onclick={() => (tab = t)}>{t}</button>
        {/each}
      </div>
    {/if}
    {#if tab === "Messages"}
      <BackupMessages id={session.id} />
    {:else if tab === "WhatsApp"}
      <BackupMessages id={session.id} source="whatsapp" />
    {:else if tab === "Contacts"}
      <BackupContacts id={session.id} deviceName={session.device_name} />
    {:else}
    <div class="bar">
      <nav class="crumbs" aria-label="Folder">
        <button class="crumb" onclick={() => goTo(0)}>Backup</button>
        {#each trail as p, i}
          <span class="t-muted">/</span>
          <button class="crumb" onclick={() => goTo(i + 1)}>{p.name}</button>
        {/each}
      </nav>
      <span class="spacer"></span>
      <button class="btn" disabled={!selected.size} onclick={copyOut}><Download size={16} strokeWidth={1.5} />Copy to computer</button>
    </div>

    <div class="card table">
      {#if listError}
        <p class="empty">{listError}</p>
      {:else if !entries.length}
        <p class="empty">{loading ? "Loading…" : "This folder is empty."}</p>
      {:else}
        <table class="list">
          <thead><tr><th>Name</th><th class="right">Size</th><th>Modified</th></tr></thead>
          <tbody>
            {#each entries as e (key(e))}
              <tr class:sel={selected.has(key(e))} onclick={(ev) => pick(ev, e)} ondblclick={() => enter(e)}>
                <td class="name">
                  {#if e.is_dir}<Folder size={16} strokeWidth={1.5} color="var(--muted)" />{:else}<File size={16} strokeWidth={1.5} color="var(--muted)" />{/if}
                  <span>{e.name}</span>
                </td>
                <td class="right mono t-2">{e.is_dir ? "" : bytes(e.size)}</td>
                <td class="t-2">{e.modified ? when(e.modified) : ""}</td>
              </tr>
            {/each}
          </tbody>
        </table>
      {/if}
    </div>
    <p class="hint t-muted">
      Double-click a folder to open it. Copies are new files on your computer; the backup is never changed.
    </p>
    {/if}
  {/if}
</div>

<style>
  .back {
    margin: -8px 0 8px -8px;
  }
  .meta {
    margin-top: 4px;
    display: flex;
    align-items: center;
    gap: 4px;
  }
  .lock {
    display: inline-flex;
    color: var(--muted);
    margin-left: 4px;
  }
  .status {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .bar {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-bottom: 12px;
  }
  .crumbs {
    display: flex;
    align-items: center;
    gap: 4px;
    min-width: 0;
    overflow: hidden;
  }
  .crumb {
    border: none;
    background: none;
    color: var(--text-2);
    padding: 4px 6px;
    border-radius: 6px;
    cursor: pointer;
    white-space: nowrap;
  }
  .crumb:hover {
    background: var(--raised);
    color: var(--text);
  }
  .table {
    overflow: hidden;
    user-select: none;
  }
  .name {
    display: flex;
    align-items: center;
    gap: 10px;
  }
  tbody tr {
    cursor: default;
  }
  .hint {
    font-size: 12px;
    margin-top: 8px;
  }
</style>
