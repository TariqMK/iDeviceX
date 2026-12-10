<!-- Progress cards for long tasks, in the bottom-right corner, each with Cancel. -->
<script lang="ts">
  import { Check, LoaderCircle, X, CircleAlert } from "@lucide/svelte";
  import { bytes } from "../lib/api";
  import { ui } from "../lib/ui.svelte";

  function pct(o: { done: number; total: number }) {
    return o.total > 0 ? Math.min(100, (o.done / o.total) * 100) : 0;
  }
  function amount(o: { done: number; total: number; bytes: boolean }) {
    if (!o.total) return "";
    if (o.bytes) return `${bytes(o.done)} of ${bytes(o.total)}`;
    if (o.total === 1000 || o.total === 100) return `${Math.round(pct(o))}%`;
    return `${o.done} of ${o.total}`;
  }
</script>

{#if ui.ops.length}
  <div class="stack" aria-live="polite">
    {#each ui.ops as o (o.id)}
      <div class="op card">
        <div class="head">
          {#if o.state === "running"}
            <LoaderCircle size={16} strokeWidth={1.5} class="spin" />
          {:else if o.state === "done"}
            <Check size={16} strokeWidth={1.5} color="var(--good)" />
          {:else}
            <CircleAlert size={16} strokeWidth={1.5} color={o.state === "failed" ? "var(--bad)" : "var(--muted)"} />
          {/if}
          <span class="label">{o.label}</span>
          {#if o.state === "running"}
            {#if o.cancellable}<button class="btn quiet small" onclick={() => ui.cancel(o.id)}>Cancel</button>{/if}
          {:else}
            <button class="btn quiet icon" aria-label="Close" onclick={() => ui.dismiss(o.id)}><X size={16} strokeWidth={1.5} /></button>
          {/if}
        </div>
        {#if o.state === "running"}
          <div class="bar" class:unknown={!o.total}><span style:width="{pct(o)}%"></span></div>
          <div class="meta">
            <span class="msg">{o.message}</span>
            <span class="mono t-muted">{amount(o)}</span>
          </div>
        {:else}
          <p class="result" class:bad={o.state === "failed"}>{o.result}</p>
        {/if}
      </div>
    {/each}
  </div>
{/if}

<style>
  .stack {
    position: fixed;
    right: 16px;
    bottom: 16px;
    width: 360px;
    display: flex;
    flex-direction: column;
    gap: 8px;
    z-index: 20;
  }
  .op {
    padding: 12px 16px;
    box-shadow: var(--shadow-float);
  }
  .head {
    display: flex;
    align-items: center;
    gap: 8px;
    min-height: 28px;
  }
  .label {
    flex: 1;
    font-weight: 500;
  }
  .small {
    height: 28px;
  }
  .icon {
    height: 28px;
    width: 28px;
    padding: 0;
    justify-content: center;
  }
  .bar {
    height: 4px;
    border-radius: 2px;
    background: var(--raised);
    margin: 8px 0;
    overflow: hidden;
  }
  .bar span {
    display: block;
    height: 100%;
    background: var(--accent);
    transition: width 300ms var(--ease);
  }
  .bar.unknown span {
    width: 30% !important;
    animation: slide 1.4s var(--ease) infinite;
  }
  @keyframes slide {
    from {
      transform: translateX(-100%);
    }
    to {
      transform: translateX(340%);
    }
  }
  .meta {
    display: flex;
    gap: 12px;
    font-size: 13px;
    color: var(--text-2);
  }
  .msg {
    flex: 1;
    overflow: hidden;
    text-overflow: ellipsis;
    white-space: nowrap;
  }
  .result {
    font-size: 13px;
    color: var(--text-2);
    margin-top: 4px;
    word-break: break-word;
  }
  .result.bad {
    color: var(--bad);
  }
</style>
