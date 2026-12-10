<!-- File browser for the device's media area and app file-sharing folders, with copy, rename, delete and Undo. -->
<script lang="ts">
  import { onMount, untrack } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { getCurrentWebview } from "@tauri-apps/api/webview";
  import { ArrowUp, Download, File, Folder, FolderPlus, Pencil, RefreshCw, Trash2, Undo2, Upload } from "@lucide/svelte";
  import { api, bytes, errText, fileManager, when, type App, type Entry } from "../lib/api";
  import { ui } from "../lib/ui.svelte";

  let { udid, initialScope = "media" }: { udid: string; initialScope?: string } = $props();

  let scope = $state(untrack(() => initialScope));
  // An app shares only its Documents folder, so an app scope starts there.
  let path = $state(untrack(() => (initialScope === "media" ? "/" : "/Documents")));
  let entries = $state<Entry[]>([]);
  let selected = $state<Set<string>>(new Set());
  let error = $state("");
  let loading = $state(false);
  let sharingApps = $state<App[]>([]);
  let dropping = $state(false);

  const protectedRoots = ["DCIM", "PhotoData", "iTunes_Control", "Purchases"];
  let locked = $derived(
    scope === "media" && protectedRoots.some((d) => path.replace(/^\//, "") === d || path.replace(/^\//, "").startsWith(d + "/")),
  );
  // An app shares only its Documents folder; the iPad refuses access to the rest of the app.
  let root = $derived(scope === "media" ? "/" : "/Documents");
  let crumbs = $derived(path === root ? [] : path.slice(root.length).split("/").filter(Boolean));
  let scopeName = $derived(scope === "media" ? "Media" : (sharingApps.find((a) => `app:${a.bundle_id}` === scope)?.name ?? "App"));

  async function load() {
    loading = true;
    try {
      entries = await api.listDir(udid, scope, path);
      error = "";
    } catch (e) {
      entries = [];
      error = errText(e);
    }
    selected = new Set();
    loading = false;
  }

  function goTo(p: string) {
    path = p || "/";
    load();
  }

  function pick(e: MouseEvent, item: Entry) {
    const next = new Set(e.metaKey || e.ctrlKey ? selected : []);
    if (next.has(item.path) && (e.metaKey || e.ctrlKey)) next.delete(item.path);
    else next.add(item.path);
    selected = next;
  }

  function openItem(item: Entry) {
    if (item.is_dir) goTo(item.path);
  }

  async function copyToComputer() {
    const dest = await open({ directory: true, title: "Choose where to save the copies" });
    if (!dest || Array.isArray(dest)) return;
    const paths = [...selected];
    await ui.run(`Copy ${paths.length} item${paths.length === 1 ? "" : "s"} to computer`, (id) => api.download(udid, scope, paths, dest, id));
  }

  async function copyToDevice(locals: string[]) {
    if (!locals.length) return;
    if (locked) return ui.tell("Cannot add here", "This folder belongs to the Photos library. iDeviceX does not change it.");
    await ui.run(`Copy ${locals.length} item${locals.length === 1 ? "" : "s"} to device`, (id) => api.upload(udid, scope, locals, path, id));
    load();
  }

  async function addFiles(folders: boolean) {
    const r = await open({ multiple: true, directory: folders, title: folders ? "Choose folders to copy" : "Choose files to copy" });
    if (r) copyToDevice(Array.isArray(r) ? r : [r]);
  }

  async function newFolder() {
    const v = await ui.ask({ title: "New folder", fields: [{ key: "name", label: "Name", value: "New Folder" }], confirm: "Create" });
    if (!v) return;
    try {
      await api.makeFolder(udid, scope, path, v.name);
      load();
    } catch (e) {
      ui.tell("Could not create the folder", errText(e));
    }
  }

  async function rename() {
    const item = entries.find((e) => selected.has(e.path));
    if (!item) return;
    const v = await ui.ask({ title: "Rename", fields: [{ key: "name", label: "Name", value: item.name }], confirm: "Rename" });
    if (!v || v.name === item.name) return;
    try {
      await api.renameItem(udid, scope, item.path, v.name);
      await ui.refreshUndo();
      load();
    } catch (e) {
      ui.tell("Could not rename", errText(e));
    }
  }

  async function remove() {
    const paths = [...selected];
    const what = paths.length === 1 ? entries.find((e) => e.path === paths[0])?.name : `${paths.length} items`;
    const ok = await ui.confirm({
      title: `Delete ${what}?`,
      body: "iDeviceX first saves a copy on this computer, then deletes the items from the device. Select Undo to put them back.",
      confirm: "Delete",
      danger: true,
    });
    if (!ok) return;
    await ui.run(`Delete ${what}`, (id) => api.deleteItems(udid, scope, paths, id));
    load();
  }

  async function undo() {
    await ui.run(`Undo ${ui.undo?.toLowerCase() ?? ""}`, (id) => api.undoLast(id), false);
    load();
  }

  onMount(() => {
    load();
    api
      .listApps(udid)
      .then((a) => (sharingApps = a.filter((x) => x.file_sharing)))
      .catch(() => {});
    const un = getCurrentWebview().onDragDropEvent((e) => {
      if (e.payload.type === "over" || e.payload.type === "enter") dropping = true;
      else if (e.payload.type === "leave") dropping = false;
      else if (e.payload.type === "drop") {
        dropping = false;
        copyToDevice(e.payload.paths);
      }
    });
    return () => {
      un.then((f) => f());
    };
  });
</script>

<div class="bar">
  <select class="scope" bind:value={scope} onchange={() => goTo(root)} aria-label="Location">
    <option value="media">Media</option>
    {#each sharingApps as a (a.bundle_id)}
      <option value={`app:${a.bundle_id}`}>{a.name}</option>
    {/each}
  </select>
  <button class="btn quiet" title="Up" aria-label="Up" disabled={path === root} onclick={() => goTo(path.split("/").slice(0, -1).join("/"))}>
    <ArrowUp size={16} strokeWidth={1.5} />
  </button>
  <nav class="crumbs" aria-label="Folder">
    <button class="crumb" onclick={() => goTo(root)}>{scopeName}</button>
    {#each crumbs as c, i}
      <span class="t-muted">/</span>
      <button class="crumb" onclick={() => goTo(root.replace(/\/$/, "") + "/" + crumbs.slice(0, i + 1).join("/"))}>{c}</button>
    {/each}
  </nav>
  <span class="spacer"></span>
  {#if ui.undo}
    <button class="btn quiet" onclick={undo} title={`Undo ${ui.undo.toLowerCase()}`}><Undo2 size={16} strokeWidth={1.5} />Undo</button>
  {/if}
  <button class="btn quiet" onclick={load} title="Refresh" aria-label="Refresh"><RefreshCw size={16} strokeWidth={1.5} /></button>
</div>

<div class="bar">
  <button class="btn" disabled={!selected.size} onclick={copyToComputer}><Download size={16} strokeWidth={1.5} />Copy to computer</button>
  <button class="btn" disabled={locked} onclick={() => addFiles(false)}><Upload size={16} strokeWidth={1.5} />Add files</button>
  <button class="btn" disabled={locked} onclick={() => addFiles(true)}><Upload size={16} strokeWidth={1.5} />Add folder</button>
  <button class="btn" disabled={locked} onclick={newFolder}><FolderPlus size={16} strokeWidth={1.5} />New folder</button>
  <button class="btn" disabled={locked || selected.size !== 1} onclick={rename}><Pencil size={16} strokeWidth={1.5} />Rename</button>
  <button class="btn danger" disabled={locked || !selected.size} onclick={remove}><Trash2 size={16} strokeWidth={1.5} />Delete</button>
</div>

{#if locked}
  <p class="notice lock">This folder belongs to the Photos library. You can copy from it. To keep the library safe, iDeviceX does not change it.</p>
{/if}

<div class="card table" class:drop={dropping && !locked}>
  {#if error}
    <p class="empty">{error}</p>
  {:else if !entries.length}
    <p class="empty">{loading ? "Loading…" : `This folder is empty. Drag files here from ${fileManager} to copy them to the device.`}</p>
  {:else}
    <table class="list">
      <thead><tr><th>Name</th><th class="right">Size</th><th>Modified</th></tr></thead>
      <tbody>
        {#each entries as item (item.path)}
          <tr class:sel={selected.has(item.path)} onclick={(e) => pick(e, item)} ondblclick={() => openItem(item)}>
            <td class="name">
              {#if item.is_dir}<Folder size={16} strokeWidth={1.5} color="var(--muted)" />{:else}<File size={16} strokeWidth={1.5} color="var(--muted)" />{/if}
              <span>{item.name}</span>
            </td>
            <td class="right mono t-2">{item.is_dir ? "" : bytes(item.size)}</td>
            <td class="t-2">{when(item.modified)}</td>
          </tr>
        {/each}
      </tbody>
    </table>
  {/if}
</div>
<p class="hint t-muted">Double-click a folder to open it. Hold {navigator.userAgent.includes("Mac") ? "Cmd" : "Ctrl"} to select more than one item.</p>

<style>
  .bar {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-bottom: 12px;
    flex-wrap: wrap;
  }
  .scope {
    height: 32px;
    border-radius: 8px;
    border: 1px solid var(--line-strong);
    background: var(--card);
    color: var(--text);
    padding: 0 8px;
    font: inherit;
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
  .lock {
    margin-bottom: 12px;
  }
  .table {
    overflow: hidden;
    user-select: none;
    transition: border-color 140ms var(--ease);
  }
  .table.drop {
    border-color: var(--accent);
    box-shadow: 0 0 0 1px var(--accent);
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
