<!-- Photos and videos on the device, or in an open backup (backupId), grouped by month or shown by album, with export to the computer (HEIC can be converted). -->
<script lang="ts">
  import { onMount } from "svelte";
  import { open } from "@tauri-apps/plugin-dialog";
  import { listen } from "@tauri-apps/api/event";
  import { Check, Download, Film, RefreshCw } from "@lucide/svelte";
  import { api, bytes, errText, type Album, type Photo } from "../lib/api";
  import { ui } from "../lib/ui.svelte";

  let { udid = "", backupId = "" }: { udid?: string; backupId?: string } = $props();
  // A backup holds a copy of the camera roll; the device is never touched from here.
  let onWhere = $derived(backupId ? "in the backup" : "on the device");
  let photos = $state<Photo[]>([]);
  let thumbs = $state<Record<string, string | null>>({});
  let selected = $state<Set<string>>(new Set());
  let error = $state("");
  let loading = $state(true);
  let found = $state(0);
  let albums = $state<Album[]>([]);
  let album = $state("");
  let convert = $state<"keep" | "jpeg" | "png">("keep");
  let heic = $state<{ available: boolean; note: string }>({ available: false, note: "" });

  // The photos to show: all, or one album's.
  let shown = $derived.by(() => {
    const a = albums.find((x) => x.name + "\u0000" + albums.indexOf(x) === album);
    if (!a) return photos;
    const inAlbum = new Set(a.paths);
    return photos.filter((p) => inAlbum.has(p.path));
  });
  let selectedHeic = $derived(photos.filter((p) => selected.has(p.path) && /\.(heic|heif)$/i.test(p.name)).length);

  const monthFmt = new Intl.DateTimeFormat(undefined, { month: "long", year: "numeric" });
  let groups = $derived.by(() => {
    const out: { label: string; items: Photo[] }[] = [];
    for (const p of shown) {
      const label = p.modified ? monthFmt.format(new Date(p.modified)) : "Unknown date";
      if (out.at(-1)?.label !== label) out.push({ label, items: [] });
      out.at(-1)!.items.push(p);
    }
    return out;
  });
  let selectedSize = $derived(photos.filter((p) => selected.has(p.path)).reduce((a, p) => a + p.size, 0));

  async function load() {
    loading = true;
    error = "";
    const id = crypto.randomUUID();
    const un = await listen<{ op_id: string; done: number }>("op-progress", (e) => {
      if (e.payload.op_id === id) found = e.payload.done;
    });
    try {
      photos = backupId ? await api.backupPhotos(backupId) : await api.listPhotos(udid, id);
    } catch (e) {
      error = errText(e);
    }
    un();
    loading = false;
    // Albums come from the Photos library database; without it, photos still show by month.
    (backupId ? api.backupPhotoAlbums(backupId) : api.photoAlbums(udid)).then((a) => (albums = a)).catch(() => (albums = []));
  }

  // Thumbnails load in small batches as they scroll into view.
  let queue: string[] = [];
  let busy = false;
  async function pump() {
    if (busy) return;
    busy = true;
    while (queue.length) {
      const batch = queue.splice(0, 24).filter((p) => !(p in thumbs));
      if (!batch.length) continue;
      try {
        const got = backupId ? await api.backupPhotoThumbs(backupId, batch) : await api.thumbnails(udid, batch);
        for (const [p, d] of got) thumbs[p] = d;
      } catch {
        for (const p of batch) thumbs[p] = null;
      }
    }
    busy = false;
  }
  const observer = new IntersectionObserver(
    (entries) => {
      for (const e of entries) {
        const p = (e.target as HTMLElement).dataset.path!;
        if (e.isIntersecting && !(p in thumbs) && !queue.includes(p)) queue.push(p);
      }
      pump();
    },
    { rootMargin: "400px" },
  );
  function watch(node: HTMLElement) {
    observer.observe(node);
    return { destroy: () => observer.unobserve(node) };
  }

  function toggle(p: string) {
    const next = new Set(selected);
    if (next.has(p)) next.delete(p);
    else next.add(p);
    selected = next;
  }

  async function exportPhotos(paths: string[]) {
    const dest = await open({ directory: true, title: "Choose where to save the photos" });
    if (!dest || Array.isArray(dest)) return;
    const to = convert === "keep" || !heic.available ? null : convert;
    await ui.run(`Export ${paths.length} photo${paths.length === 1 ? "" : "s"}`, (id) =>
      backupId ? api.backupExportPhotos(backupId, paths, dest, to, id) : api.exportPhotos(udid, paths, dest, to, id),
    );
  }

  onMount(() => {
    load();
    api.heicSupport().then((h) => (heic = h)).catch(() => {});
    return () => observer.disconnect();
  });
</script>

<div class="bar">
  <p class="t-2 count num">
    {#if loading}Finding photos… {found ? `${found} so far` : ""}{:else}{shown.length} items{/if}
    {#if selected.size}· {selected.size} selected ({bytes(selectedSize)}){/if}
  </p>
  <span class="spacer"></span>
  {#if albums.length}
    <select bind:value={album} aria-label="Album" onchange={() => (selected = new Set())}>
      <option value="">All photos</option>
      {#each albums as a, i}<option value={a.name + "\u0000" + i}>{a.name} ({a.paths.length})</option>{/each}
    </select>
  {/if}
  {#if selected.size}
    <button class="btn quiet" onclick={() => (selected = new Set())}>Clear selection</button>
  {:else if photos.length}
    <button class="btn quiet" onclick={() => (selected = new Set(shown.map((p) => p.path)))}>Select all</button>
  {/if}
  <button class="btn quiet" onclick={load} aria-label="Refresh" title="Refresh"><RefreshCw size={16} strokeWidth={1.5} /></button>
  <select bind:value={convert} aria-label="HEIC photos" disabled={!heic.available} title={heic.note}>
    <option value="keep">Keep HEIC</option>
    <option value="jpeg">HEIC to JPEG</option>
    <option value="png">HEIC to PNG</option>
  </select>
  <button class="btn primary" disabled={!selected.size} onclick={() => exportPhotos([...selected])}>
    <Download size={16} strokeWidth={1.5} />Export
  </button>
</div>
<p class="t-muted note">
  {#if convert !== "keep" && heic.available}
    HEIC photos are converted to {convert === "jpeg" ? "JPEG" : "PNG"} on your computer{selectedHeic ? ` (${selectedHeic} selected)` : ""}. Photos that cannot be converted are kept as HEIC.
  {:else}
    Photos are copied in their original format, such as HEIC.
  {/if}
  {heic.available ? "" : heic.note} iDeviceX does not change or delete photos {onWhere}.
</p>

{#if error}
  <p class="notice bad">{error}</p>
{:else if !loading && !photos.length}
  <p class="empty">
    {#if backupId}No photos or videos in this backup. With iCloud Photos on, photos are stored in iCloud, not in the backup.{:else}No photos or videos on this device.{/if}
  </p>
{:else if !loading && !shown.length}
  <p class="empty">This album has no photos {onWhere}.</p>
{/if}

{#each groups as g (g.label)}
  <h2 class="month">{g.label}</h2>
  <div class="grid">
    {#each g.items as p (p.path)}
      <button class="tile" class:sel={selected.has(p.path)} data-path={p.path} use:watch onclick={() => toggle(p.path)} title={`${p.name} · ${bytes(p.size)}`}>
        {#if thumbs[p.path]}
          <img src={thumbs[p.path]} alt={p.name} loading="lazy" />
        {:else}
          <span class="ph mono">{p.name.split(".").pop()}</span>
        {/if}
        {#if p.video}<span class="badge"><Film size={14} strokeWidth={1.5} /></span>{/if}
        {#if selected.has(p.path)}<span class="tick"><Check size={14} strokeWidth={2} /></span>{/if}
      </button>
    {/each}
  </div>
{/each}

<style>
  .bar {
    display: flex;
    align-items: center;
    gap: 8px;
    margin-bottom: 4px;
  }
  select {
    width: auto;
    max-width: 220px;
  }
  .count {
    white-space: nowrap;
  }
  .note {
    font-size: 12px;
    margin-bottom: 24px;
  }
  .month {
    font-size: 15px;
    font-weight: 500;
    margin: 24px 0 8px;
  }
  .grid {
    display: grid;
    grid-template-columns: repeat(auto-fill, minmax(112px, 1fr));
    gap: 4px;
  }
  .tile {
    position: relative;
    aspect-ratio: 1;
    border: none;
    padding: 0;
    border-radius: 6px;
    overflow: hidden;
    background: var(--raised);
    cursor: pointer;
  }
  .tile img {
    width: 100%;
    height: 100%;
    object-fit: cover;
    display: block;
  }
  .ph {
    display: grid;
    place-items: center;
    height: 100%;
    color: var(--muted);
    text-transform: uppercase;
  }
  .tile.sel {
    box-shadow: inset 0 0 0 3px var(--accent);
  }
  .tile.sel img {
    opacity: 0.85;
  }
  .badge,
  .tick {
    position: absolute;
    display: grid;
    place-items: center;
    width: 22px;
    height: 22px;
    border-radius: 11px;
  }
  .badge {
    left: 6px;
    bottom: 6px;
    background: rgba(0, 0, 0, 0.55);
    color: #fff;
  }
  .tick {
    right: 6px;
    top: 6px;
    background: var(--accent);
    color: var(--accent-ink);
  }
</style>
