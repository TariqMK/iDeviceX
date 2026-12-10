<!-- Contacts from an open backup: searchable list, details, and export as vCard or CSV. -->
<script lang="ts">
  import { onMount } from "svelte";
  import { save } from "@tauri-apps/plugin-dialog";
  import { Download, UserRound } from "@lucide/svelte";
  import { api, errText, type Contact } from "../lib/api";
  import { ui } from "../lib/ui.svelte";

  let { id, deviceName }: { id: string; deviceName: string } = $props();

  let people = $state<Contact[]>([]);
  let error = $state("");
  let loading = $state(true);
  let query = $state("");
  let pickedId = $state<number | null>(null);

  // Phone numbers match on digits, ignoring a leading 0 or country code: "07700 900" finds "+44 7700 900123".
  const digits = (s: string) => s.replace(/\D/g, "");
  let shown = $derived.by(() => {
    const q = query.trim().toLowerCase();
    if (!q) return people;
    const d = digits(q).replace(/^0+/, "");
    return people.filter(
      (p) =>
        p.name.toLowerCase().includes(q) ||
        p.organization.toLowerCase().includes(q) ||
        (d.length >= 3 && p.phones.some((x) => digits(x.value).includes(d))) ||
        p.emails.some((x) => x.value.toLowerCase().includes(q)),
    );
  });
  let picked = $derived(shown.find((p) => p.id === pickedId) ?? shown[0] ?? null);

  onMount(async () => {
    try {
      people = await api.backupContacts(id);
    } catch (e) {
      error = errText(e);
    }
    loading = false;
  });

  async function exportAs(format: "vcf" | "csv") {
    const path = await save({
      title: "Save contacts",
      defaultPath: `Contacts - ${deviceName}.${format}`,
      filters: [format === "vcf" ? { name: "vCard", extensions: ["vcf"] } : { name: "CSV", extensions: ["csv"] }],
    });
    if (!path) return;
    await ui.run(`Export contacts as ${format === "vcf" ? "vCard" : "CSV"}`, () => api.backupSaveContacts(id, path, format), false);
  }

  function addressLines(a: Contact["addresses"][number]) {
    return [a.street, [a.city, a.region, a.postcode].filter(Boolean).join(" "), a.country].filter(Boolean);
  }
</script>

{#if error}
  <p class="notice bad">{error}</p>
{:else if loading}
  <p class="t-2">Reading contacts…</p>
{:else if !people.length}
  <div class="card"><p class="empty">This backup has no contacts.</p></div>
{:else}
  <div class="bar">
    <input type="search" placeholder="Search" bind:value={query} aria-label="Search contacts" />
    <span class="t-muted count">{shown.length === people.length ? `${people.length} contacts` : `${shown.length} of ${people.length}`}</span>
    <span class="spacer"></span>
    <button class="btn" onclick={() => exportAs("vcf")}><Download size={16} strokeWidth={1.5} />Export vCard</button>
    <button class="btn" onclick={() => exportAs("csv")}><Download size={16} strokeWidth={1.5} />Export CSV</button>
  </div>
  <div class="split">
    <div class="card list-pane">
      {#each shown as p (p.id)}
        <button class="person" class:sel={picked?.id === p.id} onclick={() => (pickedId = p.id)}>
          <span class="pname">{p.name}</span>
          {#if p.organization && p.organization !== p.name}<span class="t-muted sub">{p.organization}</span>{/if}
        </button>
      {:else}
        <p class="empty">No matches.</p>
      {/each}
    </div>
    <div class="card detail">
      {#if picked}
        <div class="who">
          <span class="avatar"><UserRound size={20} strokeWidth={1.5} /></span>
          <div>
            <h2>{picked.name}</h2>
            {#if picked.job_title || (picked.organization && picked.organization !== picked.name)}
              <p class="t-2">{[picked.job_title, picked.organization !== picked.name ? picked.organization : ""].filter(Boolean).join(", ")}</p>
            {/if}
          </div>
        </div>
        <dl>
          {#if picked.nickname}<dt>Nickname</dt><dd>{picked.nickname}</dd>{/if}
          {#each picked.phones as x}<dt>{x.label || "Phone"}</dt><dd class="mono">{x.value}</dd>{/each}
          {#each picked.emails as x}<dt>{x.label || "Email"}</dt><dd>{x.value}</dd>{/each}
          {#each picked.addresses as a}
            <dt>{a.label || "Address"}</dt>
            <dd>{#each addressLines(a) as l}<span class="line">{l}</span>{/each}</dd>
          {/each}
          {#each picked.urls as x}<dt>{x.label || "Website"}</dt><dd>{x.value}</dd>{/each}
          {#if picked.birthday}<dt>Birthday</dt><dd>{new Date(picked.birthday + "T12:00:00").toLocaleDateString(undefined, { dateStyle: "long" })}</dd>{/if}
          {#if picked.note}<dt>Note</dt><dd class="note">{picked.note}</dd>{/if}
        </dl>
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
  .person {
    display: flex;
    flex-direction: column;
    align-items: flex-start;
    width: 100%;
    border: none;
    background: none;
    text-align: left;
    padding: 8px 10px;
    border-radius: 8px;
    cursor: pointer;
  }
  .person:hover {
    background: var(--raised);
  }
  .person.sel {
    background: var(--accent-soft);
  }
  .sub {
    font-size: 12px;
  }
  .detail {
    overflow-y: auto;
    padding: 24px;
  }
  .who {
    display: flex;
    align-items: center;
    gap: 12px;
    margin-bottom: 24px;
  }
  .who h2 {
    font-size: 18px;
    font-weight: 500;
  }
  .avatar {
    width: 40px;
    height: 40px;
    border-radius: 50%;
    background: var(--raised);
    color: var(--muted);
    display: inline-flex;
    align-items: center;
    justify-content: center;
  }
  dl {
    display: grid;
    grid-template-columns: 120px minmax(0, 1fr);
    gap: 10px 16px;
    margin: 0;
  }
  dt {
    color: var(--muted);
  }
  dd {
    margin: 0;
    overflow-wrap: anywhere;
  }
  .line {
    display: block;
  }
  .note {
    white-space: pre-wrap;
  }
</style>
