<!-- Notes from an open backup: folders, list and the note's text, with export as text, HTML or PDF. -->
<script lang="ts">
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { Download, Lock } from "@lucide/svelte";
  import { api, errText, when, type Note } from "../lib/api";
  import { ui } from "../lib/ui.svelte";

  let { id }: { id: string } = $props();

  let notes = $state<Note[]>([]);
  let error = $state("");
  let loading = $state(true);
  let query = $state("");
  let folder = $state("all");
  let pickedId = $state<number | null>(null);

  let exporting = $state<number[] | null>(null);
  let optTxt = $state(true);
  let optHtml = $state(false);
  let optPdf = $state(true);

  const folderOf = (n: Note) => (n.deleted ? "Recently Deleted" : n.folder);
  let folders = $derived([...new Set(notes.map(folderOf))].sort((a, b) => (a === "Recently Deleted" ? 1 : b === "Recently Deleted" ? -1 : a.localeCompare(b))));
  let shown = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return notes.filter((n) => (folder === "all" || folderOf(n) === folder) && (!q || n.title.toLowerCase().includes(q) || n.text.toLowerCase().includes(q)));
  });
  let picked = $derived(shown.find((n) => n.id === pickedId) ?? shown[0] ?? null);

  const shortFmt = new Intl.DateTimeFormat(undefined, { dateStyle: "short" });

  function snippet(n: Note) {
    if (n.locked) return "Locked";
    const rest = n.text.split("\n").map((l) => l.trim()).filter(Boolean);
    return (rest[0] === n.title ? rest[1] : rest[0]) ?? "";
  }

  onMount(async () => {
    try {
      notes = await api.backupNotes(id);
    } catch (e) {
      error = errText(e);
    }
    loading = false;
  });

  async function runExport() {
    const ids = exporting;
    if (!ids || (!optTxt && !optHtml && !optPdf)) return;
    const dest = await open({ directory: true, title: "Choose where to save the notes" });
    if (!dest || Array.isArray(dest)) return;
    exporting = null;
    const n = ids.length || notes.length;
    await ui.run(`Export ${n} note${n === 1 ? "" : "s"}`, (op) => api.backupExportNotes(id, ids, dest, { txt: optTxt, html: optHtml, pdf: optPdf }, op));
  }
</script>

{#if error}
  <p class="notice bad">{error}</p>
{:else if loading}
  <p class="t-2">Reading notes…</p>
{:else if !notes.length}
  <div class="card"><p class="empty">This backup has no notes.</p></div>
{:else}
  <div class="bar">
    <select bind:value={folder} aria-label="Folder">
      <option value="all">All folders</option>
      {#each folders as f}<option value={f}>{f}</option>{/each}
    </select>
    <input type="search" placeholder="Search" bind:value={query} aria-label="Search notes" />
    <span class="t-muted count">{shown.length.toLocaleString()} notes</span>
    <span class="spacer"></span>
    <button class="btn" disabled={!picked} onclick={() => picked && (exporting = [picked.id])}><Download size={16} strokeWidth={1.5} />Export note</button>
    <button class="btn" disabled={!shown.length} onclick={() => (exporting = shown.length === notes.length ? [] : shown.map((n) => n.id))}><Download size={16} strokeWidth={1.5} />Export {shown.length === notes.length ? "all" : "these"}</button>
  </div>

  {#if exporting}
    <div class="card export">
      <span class="t-2">{exporting.length === 1 ? `Export “${notes.find((n) => n.id === exporting![0])?.title}” as` : `Export ${exporting.length || notes.length} notes as`}</span>
      <label><input type="checkbox" bind:checked={optTxt} />Text</label>
      <label><input type="checkbox" bind:checked={optHtml} />Web page (HTML)</label>
      <label><input type="checkbox" bind:checked={optPdf} />PDF</label>
      <span class="spacer"></span>
      <button class="btn quiet" onclick={() => (exporting = null)}>Cancel</button>
      <button class="btn primary" disabled={!optTxt && !optHtml && !optPdf} onclick={runExport}>Choose folder…</button>
    </div>
  {/if}

  <div class="split">
    <div class="card list-pane">
      {#each shown as n (n.id)}
        <button class="item" class:sel={picked?.id === n.id} onclick={() => (pickedId = n.id)}>
          <span class="top">
            {#if n.locked}<Lock size={12} strokeWidth={1.5} />{/if}
            <span class="title">{n.title}</span>
            <span class="t-muted date">{n.modified ? shortFmt.format(new Date(n.modified)) : ""}</span>
          </span>
          <span class="t-2 preview">{snippet(n)}</span>
        </button>
      {:else}
        <p class="empty">No matches.</p>
      {/each}
    </div>
    <div class="card detail">
      {#if picked}
        <h2 dir="auto">{picked.title}</h2>
        <p class="t-muted meta">{folderOf(picked)} · Edited {when(picked.modified)}</p>
        {#if picked.locked}
          <p class="notice">This note is locked with a note password. iDeviceX cannot read locked notes.</p>
        {:else}
          <div class="body" dir="auto">{picked.text}</div>
        {/if}
      {/if}
    </div>
  </div>
{/if}

<style>
  .bar {
    display: flex;
    align-items: center;
    flex-wrap: wrap;
    gap: 8px;
    margin-bottom: 12px;
  }
  input[type="search"] {
    width: 200px;
  }
  .count {
    font-size: 12px;
    white-space: nowrap;
  }
  .export {
    display: flex;
    align-items: center;
    gap: 16px;
    padding: 12px 16px;
    margin-bottom: 12px;
    flex-wrap: wrap;
  }
  .export label {
    display: inline-flex;
    align-items: center;
    gap: 6px;
  }
  .split {
    display: grid;
    grid-template-columns: 280px minmax(0, 1fr);
    gap: 16px;
    height: calc(100vh - 260px);
    min-height: 320px;
  }
  .list-pane {
    overflow-y: auto;
    padding: 4px;
  }
  .item {
    display: flex;
    flex-direction: column;
    gap: 2px;
    width: 100%;
    border: none;
    background: none;
    text-align: left;
    padding: 8px 10px;
    border-radius: 8px;
    cursor: pointer;
    min-width: 0;
  }
  .item:hover {
    background: var(--raised);
  }
  .item.sel {
    background: var(--accent-soft);
  }
  .top {
    display: flex;
    align-items: center;
    gap: 6px;
    width: 100%;
  }
  .title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .date {
    font-size: 12px;
  }
  .preview {
    font-size: 12px;
    width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .detail {
    overflow-y: auto;
    padding: 24px 28px;
  }
  .detail h2 {
    font-size: 20px;
    font-weight: 600;
    overflow-wrap: anywhere;
  }
  .meta {
    font-size: 12px;
    margin: 4px 0 20px;
  }
  .body {
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
    line-height: 1.55;
  }
</style>
