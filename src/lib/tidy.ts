// "Tidy up versions": shows which older versions the keep-rules would move to the Trash,
// and moves them only after the user confirms. Used by the Backups page and a device's Backup tab.

import { api, errText, trashName, when } from "./api";
import { ui } from "./ui.svelte";

/** Previews and, on confirmation, removes the versions the rules let go. Returns true if any were moved. */
export async function tidyUp(udid: string | null): Promise<boolean> {
  let gone;
  try {
    gone = await api.tidyPreview(udid);
  } catch (e) {
    await ui.tell("Could not check the versions", errText(e));
    return false;
  }
  if (!gone.length) {
    await ui.tell("Nothing to tidy up", "Every version is one your keep-rules keep. You can change the rules in Settings.");
    return false;
  }
  const lines = gone.map((b) => `${b.device_name} · ${when(b.date)}`);
  const shown = lines.length > 12 ? [...lines.slice(0, 12), `…and ${lines.length - 12} more`] : lines;
  const n = gone.length;
  const ok = await ui.confirm({
    title: `Move ${n} old version${n === 1 ? "" : "s"} to the ${trashName}?`,
    body: `Your keep-rules don't keep ${n === 1 ? "this version" : "these versions"}. The latest backup of each device and every other version stay as they are. Files shared with versions you keep are not affected.`,
    pre: shown.join("\n"),
    confirm: `Move to ${trashName}`,
    danger: true,
  });
  if (!ok) return false;
  const r = await ui.run(`Tidy up ${n} old version${n === 1 ? "" : "s"}`, (op) => api.tidyVersions(gone.map((b) => b.path), op));
  return r !== null;
}
