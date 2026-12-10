<!-- Messages or WhatsApp chats from an open backup: conversations, the selected thread, and export as HTML, PDF or CSV with attachments. -->
<script lang="ts">
  import { onMount, tick } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { Download, Paperclip } from "@lucide/svelte";
  import { api, bytes, errText, type ChatSource, type Conversation, type Message } from "../lib/api";
  import { ui } from "../lib/ui.svelte";

  let { id, source = "messages" }: { id: string; source?: ChatSource } = $props();
  let what = $derived(source === "whatsapp" ? "WhatsApp chats" : source === "whatsappbusiness" ? "WhatsApp Business chats" : "messages");

  const PAGE = 300;
  let convs = $state<Conversation[]>([]);
  let error = $state("");
  let loading = $state(true);
  let query = $state("");
  let current = $state<Conversation | null>(null);
  let msgs = $state<Message[]>([]);
  let threadError = $state("");
  let threadLoading = $state(false);
  let showCount = $state(PAGE);
  let thread = $state<HTMLDivElement | null>(null);

  // Export panel: which conversations, and in which formats.
  let exporting = $state<number[] | null>(null);
  let optHtml = $state(true);
  let optCsv = $state(false);
  let optPdf = $state(false);
  let optAttachments = $state(true);

  let shown = $derived.by(() => {
    const q = query.trim().toLowerCase();
    if (!q) return convs;
    return convs.filter((c) => c.title.toLowerCase().includes(q) || c.handles.some((h) => h.toLowerCase().includes(q)));
  });
  let visible = $derived(msgs.slice(Math.max(0, msgs.length - showCount)));

  const dayFmt = new Intl.DateTimeFormat(undefined, { weekday: "long", day: "numeric", month: "long", year: "numeric" });
  const timeFmt = new Intl.DateTimeFormat(undefined, { timeStyle: "short" });
  const shortFmt = new Intl.DateTimeFormat(undefined, { dateStyle: "short" });

  onMount(async () => {
    try {
      convs = await api.backupConversations(id, source);
      if (convs.length) pick(convs[0]);
    } catch (e) {
      error = errText(e);
    }
    loading = false;
  });

  async function pick(c: Conversation) {
    current = c;
    showCount = PAGE;
    threadLoading = true;
    try {
      msgs = await api.backupMessages(id, source, c.id);
      threadError = "";
    } catch (e) {
      msgs = [];
      threadError = errText(e);
    }
    threadLoading = false;
    await tick();
    if (thread) thread.scrollTop = thread.scrollHeight;
  }

  function dayOf(m: Message) {
    return m.date ? dayFmt.format(new Date(m.date)) : "";
  }

  async function runExport() {
    const chats = exporting;
    if (!chats || (!optHtml && !optCsv && !optPdf)) return;
    const dest = await open({ directory: true, title: "Choose where to save the export" });
    if (!dest || Array.isArray(dest)) return;
    exporting = null;
    const label = chats.length === 1 ? "Export conversation" : `Export ${chats.length} conversations`;
    await ui.run(label, (op) => api.backupExportMessages(id, source, chats, dest, { html: optHtml, csv: optCsv, pdf: optPdf, attachments: optAttachments }, op));
  }
</script>

{#if error}
  <p class="notice bad">{error}</p>
{:else if loading}
  <p class="t-2">Reading {what}…</p>
{:else if !convs.length}
  <div class="card"><p class="empty">This backup has no {what}.</p></div>
{:else}
  <div class="bar">
    <input type="search" placeholder="Search" bind:value={query} aria-label="Search conversations" />
    <span class="t-muted count">{convs.length} conversations</span>
    <span class="spacer"></span>
    <button class="btn" disabled={!current} onclick={() => current && (exporting = [current.id])}><Download size={16} strokeWidth={1.5} />Export conversation</button>
    <button class="btn" onclick={() => (exporting = convs.map((c) => c.id))}><Download size={16} strokeWidth={1.5} />Export all</button>
  </div>

  {#if exporting}
    <div class="card export">
      <span class="t-2">
        {exporting.length === 1 ? `Export “${convs.find((c) => c.id === exporting![0])?.title}” as` : `Export all ${exporting.length} conversations as`}
      </span>
      <label><input type="checkbox" bind:checked={optHtml} />Web page (HTML)</label>
      <label><input type="checkbox" bind:checked={optPdf} />PDF</label>
      <label><input type="checkbox" bind:checked={optCsv} />Spreadsheet (CSV)</label>
      <label><input type="checkbox" bind:checked={optAttachments} />Include attachments</label>
      <span class="spacer"></span>
      <button class="btn quiet" onclick={() => (exporting = null)}>Cancel</button>
      <button class="btn primary" disabled={!optHtml && !optCsv && !optPdf} onclick={runExport}>Choose folder…</button>
    </div>
  {/if}

  <div class="split">
    <div class="card list-pane">
      {#each shown as c (c.id)}
        <button class="conv" class:sel={current?.id === c.id} onclick={() => pick(c)}>
          <span class="top"><span class="title">{c.title}</span><span class="t-muted when">{c.last_date ? shortFmt.format(new Date(c.last_date)) : ""}</span></span>
          <span class="t-2 preview">{c.last_text || "Attachment"}</span>
        </button>
      {:else}
        <p class="empty">No matches.</p>
      {/each}
    </div>

    <div class="card thread" bind:this={thread}>
      {#if threadError}
        <p class="empty">{threadError}</p>
      {:else if threadLoading}
        <p class="empty">Loading…</p>
      {:else if current}
        {#if msgs.length > visible.length}
          <button class="btn quiet more" onclick={() => (showCount += PAGE)}>Show earlier messages ({msgs.length - visible.length} more)</button>
        {/if}
        {#each visible as m, i (m.id)}
          {#if i === 0 || dayOf(m) !== dayOf(visible[i - 1])}
            <p class="day t-muted">{dayOf(m)}</p>
          {/if}
          <div class="msg" class:me={m.from_me}>
            {#if !m.from_me && current.group && (i === 0 || visible[i - 1].sender !== m.sender)}
              <span class="sender t-muted">{m.sender}</span>
            {/if}
            <div class="bubble">
              {#if m.text}{m.text}{/if}
              {#each m.attachments as a}
                <span class="att"><Paperclip size={14} strokeWidth={1.5} />{a.name}<span class="att-size">{a.size ? bytes(a.size) : ""}</span></span>
              {/each}
            </div>
            <span class="time t-muted">{m.date ? timeFmt.format(new Date(m.date)) : ""}</span>
          </div>
        {/each}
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
    width: 240px;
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
    grid-template-columns: 300px minmax(0, 1fr);
    gap: 16px;
    height: calc(100vh - 260px);
    min-height: 320px;
  }
  .list-pane {
    overflow-y: auto;
    padding: 4px;
  }
  .conv {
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
  .conv:hover {
    background: var(--raised);
  }
  .conv.sel {
    background: var(--accent-soft);
  }
  .top {
    display: flex;
    gap: 8px;
    width: 100%;
  }
  .title {
    flex: 1;
    min-width: 0;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .when {
    font-size: 12px;
  }
  .preview {
    font-size: 12px;
    width: 100%;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .thread {
    overflow-y: auto;
    padding: 16px 20px;
  }
  .more {
    display: flex;
    margin: 0 auto 8px;
  }
  .day {
    text-align: center;
    font-size: 12px;
    margin: 16px 0 8px;
  }
  .msg {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    margin: 4px 0;
  }
  .msg.me {
    align-items: flex-end;
  }
  .sender {
    font-size: 12px;
    margin: 0 12px 2px;
  }
  .bubble {
    max-width: 70%;
    padding: 8px 12px;
    border-radius: 16px;
    background: var(--raised);
    white-space: pre-wrap;
    overflow-wrap: anywhere;
    user-select: text;
  }
  .me .bubble {
    background: var(--accent);
    color: var(--accent-ink);
  }
  .att {
    display: flex;
    align-items: center;
    gap: 6px;
    font-size: 13px;
  }
  .att-size {
    opacity: 0.7;
    font-size: 12px;
  }
  .time {
    font-size: 11px;
    margin: 2px 12px 0;
  }
</style>
