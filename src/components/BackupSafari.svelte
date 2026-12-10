<!-- Safari from an open backup: history, bookmarks and Reading List, with search and export. -->
<script lang="ts">
  import { onMount } from "svelte";
  import { save } from "@tauri-apps/plugin-dialog";
  import { Download } from "@lucide/svelte";
  import { api, errText, when, type Safari } from "../lib/api";
  import { ui } from "../lib/ui.svelte";

  let { id, deviceName }: { id: string; deviceName: string } = $props();

  type View = "history" | "bookmarks" | "reading";
  const PAGE = 500;
  let data = $state<Safari | null>(null);
  let error = $state("");
  let view = $state<View>("history");
  let query = $state("");
  let limit = $state(PAGE);

  const labels: Record<View, string> = { history: "History", bookmarks: "Bookmarks", reading: "Reading List" };
  const has = (t: string, q: string) => t.toLowerCase().includes(q);
  let history = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return (data?.history ?? []).filter((v) => !q || has(v.title, q) || has(v.url, q));
  });
  let marks = $derived.by(() => {
    const q = query.trim().toLowerCase();
    const list = view === "reading" ? (data?.reading_list ?? []) : (data?.bookmarks ?? []);
    return list.filter((b) => !q || has(b.title, q) || has(b.url, q) || has(b.folder, q));
  });
  let count = $derived(view === "history" ? history.length : marks.length);

  onMount(async () => {
    try {
      data = await api.backupSafari(id);
      if (!data.history.length) view = data.bookmarks.length ? "bookmarks" : "reading";
    } catch (e) {
      error = errText(e);
    }
  });

  function size(v: View) {
    if (!data) return 0;
    return v === "history" ? data.history.length : v === "bookmarks" ? data.bookmarks.length : data.reading_list.length;
  }

  async function exportAs(format: "csv" | "html") {
    const name = `Safari ${labels[view]} - ${deviceName}`;
    const path = await save({
      title: `Save ${labels[view]}`,
      defaultPath: `${name}.${format}`,
      filters: [format === "csv" ? { name: "CSV", extensions: ["csv"] } : { name: "Bookmarks file (HTML)", extensions: ["html"] }],
    });
    if (!path) return;
    await ui.run(`Export Safari ${labels[view]}`, () => api.backupSaveSafari(id, path, view, format), false);
  }
</script>

{#if error}
  <p class="notice bad">{error}</p>
{:else if !data}
  <p class="t-2">Reading Safari…</p>
{:else}
  <div class="bar">
    <div class="seg" role="tablist">
      {#each ["history", "bookmarks", "reading"] as const as v}
        <button class:on={view === v} role="tab" aria-selected={view === v} onclick={() => ((view = v), (limit = PAGE))}>
          {labels[v]} <span class="t-muted">{size(v).toLocaleString()}</span>
        </button>
      {/each}
    </div>
    <input type="search" placeholder="Search" bind:value={query} aria-label="Search Safari" />
    <span class="spacer"></span>
    {#if view === "bookmarks"}
      <button class="btn" disabled={!count} onclick={() => exportAs("html")} title="A bookmarks file that every browser can import"><Download size={16} strokeWidth={1.5} />Export HTML</button>
    {/if}
    <button class="btn" disabled={!count} onclick={() => exportAs("csv")}><Download size={16} strokeWidth={1.5} />Export CSV</button>
  </div>
  <div class="card table">
    {#if view === "history"}
      <table class="list">
        <thead><tr><th>Date</th><th>Title</th><th>Address</th></tr></thead>
        <tbody>
          {#each history.slice(0, limit) as v (v.id)}
            <tr><td class="t-2 num">{when(v.date)}</td><td class="clip">{v.title}</td><td class="t-2 clip url">{v.url}</td></tr>
          {/each}
        </tbody>
      </table>
    {:else}
      <table class="list">
        <thead><tr><th>Title</th><th>Address</th>{#if view === "bookmarks"}<th>Folder</th>{/if}</tr></thead>
        <tbody>
          {#each marks.slice(0, limit) as b (b.id)}
            <tr><td class="clip">{b.title}</td><td class="t-2 clip url">{b.url}</td>{#if view === "bookmarks"}<td class="t-2">{b.folder}</td>{/if}</tr>
          {/each}
        </tbody>
      </table>
    {/if}
    {#if count > limit}
      <button class="btn quiet more" onclick={() => (limit += PAGE)}>Show more ({(count - limit).toLocaleString()} more)</button>
    {:else if !count}
      <p class="empty">{query ? "No matches." : `No ${labels[view]} in this backup.`}</p>
    {/if}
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
  .seg {
    display: inline-flex;
    border: 1px solid var(--line);
    border-radius: 8px;
    padding: 2px;
    gap: 2px;
  }
  .seg button {
    border: none;
    background: none;
    padding: 4px 10px;
    border-radius: 6px;
    color: var(--text-2);
    cursor: pointer;
    white-space: nowrap;
  }
  .seg button.on {
    background: var(--raised);
    color: var(--text);
  }
  .table {
    overflow: auto;
    max-height: calc(100vh - 260px);
  }
  .num {
    font-variant-numeric: tabular-nums;
  }
  .clip {
    max-width: 340px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .url {
    user-select: text;
  }
  .more {
    display: flex;
    margin: 8px auto;
  }
</style>
