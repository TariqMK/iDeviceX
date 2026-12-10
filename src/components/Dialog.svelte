<!-- The one modal dialog: confirmations, messages and short forms such as passwords. -->
<script lang="ts">
  import { ui } from "../lib/ui.svelte";

  let values = $state<Record<string, string>>({});
  let copied = $state(false);

  async function copy(text: string) {
    try {
      await navigator.clipboard.writeText(text);
      copied = true;
      setTimeout(() => (copied = false), 2000);
    } catch {
      copied = false;
    }
  }
  let first = $state<HTMLElement | null>(null);

  $effect(() => {
    const d = ui.dialog;
    if (d) {
      values = Object.fromEntries((d.fields ?? []).map((f) => [f.key, f.value ?? ""]));
      queueMicrotask(() => first?.focus());
    }
  });

  function submit(e: Event) {
    e.preventDefault();
    ui.close({ ...values });
  }
  function onKey(e: KeyboardEvent) {
    if (e.key === "Escape" && ui.dialog && ui.dialog.cancel !== null) ui.close(null);
  }
</script>

<svelte:window onkeydown={onKey} />

{#if ui.dialog}
  {@const d = ui.dialog}
  <div class="scrim">
    <div role="dialog" aria-modal="true" aria-labelledby="dlg-title">
    <form class="dialog card" onsubmit={submit}>
      <h2 id="dlg-title">{d.title}</h2>
      {#if d.lead}<p class="lead">{d.lead}</p>{/if}
      {#if d.body}<p class="body">{d.body}</p>{/if}
      {#if d.copy}
        <p class="mono copy-text">{d.copy.text}</p>
        <button type="button" class="btn quiet" onclick={() => copy(d.copy!.text)}>{copied ? "Copied" : d.copy.label}</button>
      {/if}
      {#if d.details?.text}
        <details class="more">
          <summary>{d.details.summary}</summary>
          <pre>{d.details.text}</pre>
        </details>
      {/if}
      {#if d.pre}<pre class="pre">{d.pre}</pre>{/if}
      {#each d.fields ?? [] as f, i (f.key)}
        {#if f.type === "checkbox"}
          <label class="check">
            <input type="checkbox" checked={values[f.key] === "1"} onchange={(e) => (values[f.key] = e.currentTarget.checked ? "1" : "")} />
            <span>{f.label}</span>
          </label>
        {:else}
        <label class="field">
          <span>{f.label}</span>
          {#if i === 0}
            <input bind:this={first} type={f.type ?? "text"} bind:value={values[f.key]} autocomplete="off" />
          {:else}
            <input type={f.type ?? "text"} bind:value={values[f.key]} autocomplete="off" />
          {/if}
        </label>
        {/if}
      {/each}
      <div class="actions">
        {#if d.cancel !== null}
          <button type="button" class="btn" onclick={() => ui.close(null)}>{d.cancel ?? "Cancel"}</button>
        {/if}
        {#if d.fields?.length}
          <button type="submit" class="btn" class:primary={!d.danger} class:danger={d.danger}>{d.confirm ?? "OK"}</button>
        {:else}
          <button type="submit" class="btn" class:primary={!d.danger} class:danger={d.danger} bind:this={first}>{d.confirm ?? "OK"}</button>
        {/if}
      </div>
    </form>
    </div>
  </div>
{/if}

<style>
  .lead {
    color: var(--text);
    margin-top: 8px;
  }
  .copy-text {
    margin: 12px 0 8px;
    padding: 8px 12px;
    background: var(--raised);
    border-radius: 8px;
    word-break: break-all;
    user-select: text;
  }
  .more {
    margin-top: 12px;
    color: var(--text-2);
  }
  .more summary {
    cursor: pointer;
  }
  .more pre,
  .pre {
    margin-top: 8px;
    max-height: 280px;
    overflow: auto;
    padding: 8px 12px;
    background: var(--raised);
    border-radius: 8px;
    font-family: var(--mono);
    font-size: 12px;
    white-space: pre-wrap;
    user-select: text;
  }
  .pre {
    max-height: 420px;
  }
  .check {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-top: 12px;
    color: var(--text-2);
  }
  .scrim {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.32);
    display: grid;
    place-items: center;
    z-index: 30;
    animation: fade 160ms var(--ease);
  }
  .dialog {
    width: 440px;
    max-width: calc(100vw - 48px);
    padding: 24px;
    box-shadow: var(--shadow-float);
    display: flex;
    flex-direction: column;
    gap: 12px;
    animation: rise 220ms var(--ease);
  }
  h2 {
    font-size: 16px;
    font-weight: 500;
  }
  .body {
    color: var(--text-2);
    white-space: pre-line;
  }
  .field {
    display: flex;
    flex-direction: column;
    gap: 4px;
    font-size: 13px;
    color: var(--text-2);
  }
  .actions {
    display: flex;
    justify-content: flex-end;
    gap: 8px;
    margin-top: 8px;
  }
  .btn.danger {
    background: var(--bad);
    border-color: transparent;
    color: #fff;
  }
  @keyframes fade {
    from {
      opacity: 0;
    }
  }
  @keyframes rise {
    from {
      opacity: 0;
      transform: translateY(8px);
    }
  }
</style>
