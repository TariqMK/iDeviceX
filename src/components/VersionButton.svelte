<!-- The version next to the app name. Selecting it asks GitHub for a newer release; nothing else checks. -->
<script lang="ts">
  import { api, errText } from "../lib/api";
  import { ui } from "../lib/ui.svelte";

  let { version }: { version: string } = $props();

  let checking = $state(false);
  let newer = $state(""); // the newer tag, once found; kept until the app closes

  let label = $derived(`v${version}`);
  let tip = $derived(newer ? `${newer} is available. Click for details.` : "Check for updates");

  async function check() {
    if (checking) return;
    checking = true;
    try {
      const info = await api.checkForUpdates();
      checking = false;
      if (info.case === "newer") newer = info.latest;
      const offersPage = info.case !== "up_to_date";
      const open = await ui.confirm({
        title: "Check for updates",
        lead: info.headline,
        body: info.detail,
        details: offersPage ? { summary: "Release notes", text: info.notes } : undefined,
        confirm: offersPage ? "Open release page" : "Close",
        cancel: offersPage ? "Close" : null,
      });
      if (open && offersPage) await api.openReleasePage(info.url).catch((e) => ui.tell("Check for updates", errText(e)));
    } catch (e) {
      checking = false;
      const msg = errText(e);
      ui.tell("Check for updates", msg || "The check failed.");
    }
  }
</script>

<button
  class="version mono"
  class:newer={!!newer}
  disabled={checking}
  title={tip}
  aria-label={`Version ${label}`}
  aria-describedby="version-desc"
  onclick={check}>{checking ? "checking…" : label}</button
>
<span id="version-desc" hidden>Check GitHub for a newer release.</span>

<style>
  .version {
    font-size: 12px;
    line-height: 16px;
    color: var(--muted);
    background: transparent;
    border: none;
    border-radius: 6px;
    padding: 2px 6px;
    margin: -2px -6px;
    cursor: pointer;
    white-space: nowrap;
    transition: background-color 140ms var(--ease), color 140ms var(--ease);
  }
  .version:hover:not(:disabled) {
    background: var(--raised);
    color: var(--text-2);
  }
  .version:disabled {
    cursor: default;
  }
  .version.newer {
    color: var(--accent);
  }
</style>
