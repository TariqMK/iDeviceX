<!-- Voicemail or Voice Memos from an open backup: the list, and export of the audio files with a CSV list. -->
<script lang="ts">
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { Download } from "@lucide/svelte";
  import { api, bytes, duration, errText, when, type Recording } from "../lib/api";
  import { ui } from "../lib/ui.svelte";

  let { id, kind }: { id: string; kind: "voicemail" | "memos" } = $props();
  let noun = $derived(kind === "voicemail" ? "voicemails" : "voice memos");

  let items = $state<Recording[]>([]);
  let error = $state("");
  let loading = $state(true);
  let query = $state("");
  let selected = $state<Set<number>>(new Set());

  let shown = $derived.by(() => {
    const q = query.trim().toLowerCase();
    return items.filter((r) => !q || r.title.toLowerCase().includes(q) || r.number.includes(q));
  });

  onMount(async () => {
    try {
      items = await api.backupRecordings(id, kind);
    } catch (e) {
      error = errText(e);
    }
    loading = false;
  });

  function pick(ev: MouseEvent, r: Recording) {
    const multi = ev.metaKey || ev.ctrlKey;
    const next = new Set(multi ? selected : []);
    if (multi && next.has(r.id)) next.delete(r.id);
    else next.add(r.id);
    selected = next;
  }

  async function exportAudio(ids: number[]) {
    const dest = await open({ directory: true, title: "Choose where to save the audio files" });
    if (!dest || Array.isArray(dest)) return;
    const n = ids.length || items.length;
    await ui.run(`Export ${n} ${n === 1 ? noun.replace(/s$/, "") : noun}`, (op) => api.backupExportRecordings(id, kind, ids, dest, op));
  }
</script>

{#if error}
  <p class="notice bad">{error}</p>
{:else if loading}
  <p class="t-2">Reading {noun}…</p>
{:else if !items.length}
  <div class="card"><p class="empty">This backup has no {noun}.</p></div>
{:else}
  <div class="bar">
    <input type="search" placeholder="Search" bind:value={query} aria-label="Search {noun}" />
    <span class="t-muted count">{shown.length.toLocaleString()} {noun}</span>
    <span class="spacer"></span>
    <button class="btn" disabled={!selected.size} onclick={() => exportAudio([...selected])}><Download size={16} strokeWidth={1.5} />Export selected</button>
    <button class="btn" onclick={() => exportAudio([])}><Download size={16} strokeWidth={1.5} />Export all</button>
  </div>
  <div class="card table">
    <table class="list">
      <thead>
        <tr><th>Date</th><th>{kind === "voicemail" ? "From" : "Title"}</th><th class="right">Length</th><th class="right">Size</th><th></th></tr>
      </thead>
      <tbody>
        {#each shown as r (r.id)}
          <tr class:sel={selected.has(r.id)} onclick={(ev) => pick(ev, r)}>
            <td class="t-2 num">{when(r.date)}</td>
            <td class="clip">{r.title}{#if kind === "voicemail" && r.number && r.number !== r.title}<span class="t-muted mono sub">{r.number}</span>{/if}</td>
            <td class="right t-2 num">{duration(r.duration)}</td>
            <td class="right t-2 num">{r.path ? bytes(r.size) : ""}</td>
            <td class="t-muted tags">
              {#if !r.path}<span class="tag">No audio in backup</span>{/if}
              {#if r.deleted}<span class="tag">{kind === "voicemail" ? "Deleted" : "Recently Deleted"}</span>{/if}
            </td>
          </tr>
        {/each}
      </tbody>
    </table>
    {#if !shown.length}<p class="empty">No matches.</p>{/if}
  </div>
  <p class="hint t-muted">
    Click to select; Ctrl-click or Cmd-click to select more. Audio is saved as the original file ({kind === "voicemail" ? "usually AMR, which VLC can play" : "M4A"}), with a CSV list beside it.
  </p>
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
    width: 220px;
  }
  .count {
    font-size: 12px;
    white-space: nowrap;
  }
  .table {
    overflow: auto;
    max-height: calc(100vh - 290px);
    user-select: none;
  }
  tbody tr {
    cursor: default;
  }
  .num {
    font-variant-numeric: tabular-nums;
  }
  .clip {
    max-width: 360px;
    overflow: hidden;
    text-overflow: ellipsis;
  }
  .sub {
    margin-left: 8px;
    font-size: 12px;
  }
  .tags {
    font-size: 12px;
  }
  .tag + .tag::before {
    content: " · ";
  }
  .hint {
    font-size: 12px;
    margin-top: 8px;
  }
</style>
