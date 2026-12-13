<!-- "Check data" for an open backup: reads each kind of data and shows what was read, what the backup does not hold, and any errors. -->
<script lang="ts">
  import { onMount } from "svelte";
  import { CircleAlert, CircleCheck, CircleMinus, LoaderCircle } from "@lucide/svelte";
  import { api, errText, type CheckItem } from "../lib/api";
  import { help } from "../lib/help";

  let { id, onClose }: { id: string; onClose: () => void } = $props();

  let items = $state<CheckItem[] | null>(null);
  let error = $state("");
  let errors = $derived(items?.filter((i) => i.state === "error").length ?? 0);

  async function run() {
    items = null;
    error = "";
    try {
      items = await api.backupCheck(id);
    } catch (e) {
      error = errText(e);
    }
  }

  onMount(run);
</script>

<div class="card panel">
  <div class="head">
    <h2>Check data</h2>
    <p class="t-2">Reads each kind of data in this backup, to show what iDeviceX can open. The backup is not changed.</p>
  </div>
  {#if error}
    <p class="notice bad">{error}</p>
  {:else if !items}
    <p class="t-2 status"><LoaderCircle size={16} strokeWidth={1.5} class="spin" />Reading the data. Large backups take a moment…</p>
  {:else}
    <ul class="list">
      {#each items as i (i.name)}
        <li class={i.state}>
          {#if i.state === "ok"}<CircleCheck size={16} strokeWidth={1.5} />{:else if i.state === "error"}<CircleAlert size={16} strokeWidth={1.5} />{:else}<CircleMinus size={16} strokeWidth={1.5} />{/if}
          <span class="name">{i.name}</span>
          <span class="detail">{i.detail}</span>
        </li>
      {/each}
    </ul>
    {#if errors}
      <p class="notice bad">
        iDeviceX could not read {errors === 1 ? "one kind of data" : `${errors} kinds of data`} in this backup. A new iOS version may store it differently. Please report it with the log, so it can be fixed.
      </p>
    {/if}
  {/if}
  <div class="actions">
    <span class="spacer"></span>
    {#if errors}<button class="btn" onclick={help.reportProblem}>Report a Problem</button>{/if}
    <button class="btn quiet" onclick={run} disabled={!items && !error}>Check again</button>
    <button class="btn quiet" onclick={onClose}>Close</button>
  </div>
</div>

<style>
  .panel {
    padding: 16px 20px;
    margin-bottom: 16px;
    display: flex;
    flex-direction: column;
    gap: 14px;
  }
  h2 {
    font-size: 15px;
    font-weight: 500;
  }
  .status {
    display: flex;
    align-items: center;
    gap: 8px;
  }
  .list {
    list-style: none;
    margin: 0;
    padding: 0;
    display: grid;
    grid-template-columns: 16px max-content minmax(0, 1fr);
    gap: 8px 12px;
    align-items: center;
  }
  .list li {
    display: contents;
  }
  .name {
    color: var(--text);
  }
  .detail {
    color: var(--text-2);
    overflow-wrap: anywhere;
  }
  .ok :global(svg) {
    color: var(--accent);
  }
  .absent :global(svg),
  .absent .name,
  .absent .detail {
    color: var(--muted);
  }
  .error :global(svg),
  .error .detail {
    color: var(--bad);
  }
  .actions {
    display: flex;
    align-items: center;
    gap: 8px;
  }
</style>
