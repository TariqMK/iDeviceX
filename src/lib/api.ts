// Typed wrappers for the Rust commands, plus formatting helpers.

import { invoke as tauriInvoke } from "@tauri-apps/api/core";

/** Commands too frequent or too minor to log each success. Failures are always logged. */
const QUIET = new Set(["log_event", "photo_thumbnails", "app_icons", "undo_info", "backup_size", "app_info"]);

/** Calls a Rust command and writes what happened to the log file. Arguments are never logged. */
async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  const t = performance.now();
  try {
    const r = await tauriInvoke<T>(cmd, args);
    if (!QUIET.has(cmd)) logEvent("info", `${cmd} finished in ${Math.round(performance.now() - t)} ms`);
    return r;
  } catch (e) {
    if (cmd !== "log_event") logEvent("warning", `${cmd} failed after ${Math.round(performance.now() - t)} ms: ${errText(e)}`);
    throw e;
  }
}

/** Writes a line to the log file. Never throws. */
export function logEvent(level: "info" | "warning" | "error", message: string) {
  tauriInvoke("log_event", { level, message }).catch(() => {});
}

export type DeviceSummary = {
  udid: string;
  name: string;
  model: string;
  ios_version: string;
  connection: string;
  paired: boolean;
};

export type Battery = {
  level: number | null;
  charging: boolean | null;
  health_percent: number | null;
  cycle_count: number | null;
  design_capacity: number | null;
  full_capacity: number | null;
};

export type Overview = {
  udid: string;
  name: string;
  model: string;
  product_type: string;
  ios_version: string;
  build: string;
  serial: string;
  model_number: string;
  phone_number: string;
  imei: string;
  wifi_address: string;
  bluetooth_address: string;
  storage_total: number | null;
  storage_free: number | null;
  battery: Battery;
  backup_encrypted: boolean | null;
  /** Parts the device did not give, for example "storage". Usually the device is locked or busy. */
  missing: string[];
};

export type Entry = { name: string; path: string; is_dir: boolean; size: number; modified: number };
export type Photo = { path: string; name: string; size: number; modified: number; video: boolean };
export type Album = { name: string; paths: string[] };
export type App = {
  bundle_id: string;
  name: string;
  version: string;
  app_size: number | null;
  data_size: number | null;
  file_sharing: boolean;
};
export type BackupEntry = {
  path: string;
  kind: "current" | "version" | "apple";
  udid: string;
  device_name: string;
  model: string;
  ios_version: string;
  date: number;
  encrypted: boolean | null;
  complete: boolean;
};
export type BackupList = { backups: BackupEntry[]; notes: string[] };
/** An item inside a backup. domain "@apps" and similar are groups of app folders. */
export type BEntry = { name: string; domain: string; path: string; is_dir: boolean; size: number; modified: number };
export type OpenedBackup = { id: string; device_name: string; encrypted: boolean; files: number };
export type Labeled = { label: string; value: string };
export type Address = { label: string; street: string; city: string; region: string; postcode: string; country: string };
export type Contact = {
  id: number;
  name: string;
  first: string;
  middle: string;
  last: string;
  nickname: string;
  organization: string;
  job_title: string;
  note: string;
  birthday: string;
  phones: Labeled[];
  emails: Labeled[];
  addresses: Address[];
  urls: Labeled[];
};
export type Conversation = {
  id: number;
  title: string;
  handles: string[];
  service: string;
  group: boolean;
  count: number;
  last_date: number;
  last_text: string;
};
export type MessageAttachment = { name: string; mime: string; size: number; domain: string; path: string };
export type ChatSource = "messages" | "whatsapp" | "whatsappbusiness";
export type Message = {
  id: number;
  date: number;
  from_me: boolean;
  sender: string;
  text: string;
  service: string;
  attachments: MessageAttachment[];
};
export type BackupContents = {
  messages: boolean;
  whatsapp: boolean;
  whatsapp_business: boolean;
  contacts: boolean;
  calendars: boolean;
  notes: boolean;
  calls: boolean;
  voicemail: boolean;
  memos: boolean;
  safari: boolean;
  photos: boolean;
  reminders: boolean;
  health: boolean;
};
export type CalendarInfo = { id: number; title: string; color: string; count: number };
export type CalendarEvent = {
  id: number;
  calendar_id: number;
  calendar: string;
  title: string;
  location: string;
  notes: string;
  url: string;
  start: number;
  end: number;
  all_day: boolean;
  repeats: string;
};
export type Call = { id: number; date: number; duration: number; number: string; name: string; direction: string; kind: string };
export type Recording = {
  id: number;
  date: number;
  duration: number;
  title: string;
  number: string;
  deleted: boolean;
  domain: string;
  path: string;
  size: number;
};
export type Visit = { id: number; date: number; title: string; url: string };
export type Bookmark = { id: number; title: string; url: string; folder: string };
export type Safari = { history: Visit[]; bookmarks: Bookmark[]; reading_list: Bookmark[] };
export type Note = {
  id: number;
  title: string;
  folder: string;
  created: number;
  modified: number;
  text: string;
  locked: boolean;
  deleted: boolean;
};
/** A date range in ms since 1970; null is open. */
export type DateRange = { from: number | null; to: number | null };
export type ExportAllOptions = {
  messages: boolean;
  whatsapp: boolean;
  whatsapp_business: boolean;
  contacts: boolean;
  calendars: boolean;
  notes: boolean;
  calls: boolean;
  voicemail: boolean;
  memos: boolean;
  safari: boolean;
  reminders: boolean;
  health: boolean;
  attachments: boolean;
  pdf: boolean;
  range: DateRange;
};
/** Which older versions to keep. Off unless turned on. */
export type KeepRules = { enabled: boolean; days: number; weeks: number; months: number; yearly: boolean };
/** One kind of data in a comparison of two backups. items: "+ added", "− removed", "~ changed". */
export type CompareSection = {
  name: string;
  state: "ok" | "absent" | "error";
  added: number;
  removed: number;
  changed: number;
  items: string[];
  error: string;
};
export type Reminder = {
  id: string;
  title: string;
  notes: string;
  list: string;
  due: number;
  completed: boolean;
  completed_at: number;
  created: number;
  priority: number;
  flagged: boolean;
};
export type HealthKind = {
  code: number;
  name: string;
  unit: string;
  count: number;
  first: number;
  last: number;
  latest: number | null;
  total_per_day: boolean;
};
export type HealthDay = { day: string; value: number };
/** One day's battery reading, saved each time the Overview is read. */
export type BatteryEntry = {
  day: string;
  health_percent: number | null;
  cycle_count: number | null;
  full_capacity: number | null;
  design_capacity: number | null;
};
/** One line of "Check data": state is "ok", "absent" or "error". */
export type CheckItem = { name: string; state: "ok" | "absent" | "error"; detail: string };
/** Kinds of data a partial restore can put back. */
export type RestoreKind = "contacts" | "calendars" | "notes" | "messages" | "calls" | "safari" | "memos" | "voicemail";
export type AppInfo = {
  version: string;
  os: string;
  os_version: string;
  log_path: string;
  data_dir: string;
  data_error: string | null;
  settings_warning: string | null;
  backup_folder: string;
  backup_root: string;
};

export type UpdateInfo = {
  current: string;
  latest: string;
  url: string;
  notes: string;
  case: "newer" | "up_to_date" | "dev_build" | "branch_build";
  headline: string;
  detail: string;
};

const overviewReads = new Map<string, Promise<Overview>>();

export const api = {
  appInfo: () => invoke<AppInfo>("app_info"),
  checkForUpdates: () => invoke<UpdateInfo>("check_for_updates"),
  openReleasePage: (url: string) => invoke<void>("open_release_page", { url }),
  reportProblem: () => invoke<void>("report_problem"),
  viewLogs: () => invoke<void>("view_logs"),
  setBackupFolder: (folder: string) => invoke<string>("set_backup_folder", { folder }),
  cancelOp: (opId: string) => invoke<void>("cancel_op", { opId }),
  writeTextFile: (path: string, text: string) => invoke<void>("write_text_file", { path, text }),

  listDevices: () => invoke<DeviceSummary[]>("list_devices"),
  overview: (udid: string) => {
    // One read per device at a time: the page can be shown again while a slow read is still running.
    let p = overviewReads.get(udid);
    if (!p) {
      p = invoke<Overview>("device_overview", { udid }).finally(() => overviewReads.delete(udid));
      overviewReads.set(udid, p);
    }
    return p;
  },
  pair: (udid: string, opId: string) => invoke<void>("pair_device", { udid, opId }),
  unpair: (udid: string) => invoke<void>("unpair_device", { udid }),
  rename: (udid: string, name: string) => invoke<void>("rename_device", { udid, name }),
  power: (udid: string, action: "restart" | "shutdown") => invoke<void>("device_power", { udid, action }),

  listDir: (udid: string, scope: string, path: string) => invoke<Entry[]>("list_dir", { udid, scope, path }),
  download: (udid: string, scope: string, paths: string[], dest: string, opId: string) =>
    invoke<string>("download_items", { udid, scope, paths, dest, opId }),
  upload: (udid: string, scope: string, locals: string[], dest: string, opId: string) =>
    invoke<string>("upload_items", { udid, scope, locals, dest, opId }),
  makeFolder: (udid: string, scope: string, dir: string, name: string) =>
    invoke<string>("make_folder", { udid, scope, dir, name }),
  renameItem: (udid: string, scope: string, path: string, newName: string) =>
    invoke<string>("rename_item", { udid, scope, path, newName }),
  deleteItems: (udid: string, scope: string, paths: string[], opId: string) =>
    invoke<string>("delete_items", { udid, scope, paths, opId }),
  undoInfo: () => invoke<string | null>("undo_info"),
  undoLast: (opId: string) => invoke<string>("undo_last", { opId }),

  listApps: (udid: string) => invoke<App[]>("list_apps", { udid }),
  appIcons: (udid: string, ids: string[]) => invoke<[string, string | null][]>("app_icons", { udid, ids }),
  installApp: (udid: string, path: string, opId: string) => invoke<string>("install_app", { udid, path, opId }),
  uninstallApp: (udid: string, bundleId: string) => invoke<void>("uninstall_app", { udid, bundleId }),

  listPhotos: (udid: string, opId: string) => invoke<Photo[]>("list_photos", { udid, opId }),
  thumbnails: (udid: string, paths: string[]) => invoke<[string, string | null][]>("photo_thumbnails", { udid, paths }),

  listBackups: () => invoke<BackupList>("list_backups"),
  backupSize: (path: string) => invoke<number>("backup_size", { path }),
  startBackup: (udid: string, opId: string) => invoke<string>("start_backup", { udid, opId }),
  setEncryption: (udid: string, oldPassword: string | null, newPassword: string | null, remember: boolean, opId: string) =>
    invoke<string>("set_backup_encryption", { udid, oldPassword, newPassword, remember, opId }),
  restore: (udid: string, path: string, password: string | null, opId: string) =>
    invoke<string>("restore_backup", { udid, path, password, opId }),
  deleteBackup: (path: string) => invoke<void>("delete_backup", { path }),
  backupOpen: (path: string, password: string | null, remember = false) =>
    invoke<OpenedBackup>("backup_open", { path, password, remember }),
  savedPassword: (udid: string) => invoke<boolean>("saved_password", { udid }),
  forgetPassword: (udid: string) => invoke<void>("forget_password", { udid }),
  passwordStoreName: () => invoke<string>("password_store_name"),
  deviceBackupFolder: (udid: string) => invoke<{ path: string; custom: boolean }>("device_backup_folder", { udid }),
  setDeviceBackupFolder: (udid: string, folder: string) =>
    invoke<{ path: string; custom: boolean }>("set_device_backup_folder", { udid, folder }),
  backupExportCopy: (path: string, dest: string, zip: boolean, opId: string) =>
    invoke<string>("backup_export_copy", { path, dest, zip, opId }),
  photoAlbums: (udid: string) => invoke<Album[]>("photo_albums", { udid }),
  heicSupport: () => invoke<{ available: boolean; note: string }>("heic_support"),
  exportPhotos: (udid: string, paths: string[], dest: string, convert: "jpeg" | "png" | null, opId: string) =>
    invoke<string>("export_photos", { udid, paths, dest, convert, opId }),
  exportPairRecord: (udid: string, path: string) => invoke<void>("export_pair_record", { udid, path }),
  backupClose: (id: string) => invoke<void>("backup_close", { id }),
  backupList: (id: string, domain: string, dir: string) => invoke<BEntry[]>("backup_list", { id, domain, dir }),
  backupExport: (id: string, items: [string, string][], dest: string, opId: string) =>
    invoke<string>("backup_export", { id, items, dest, opId }),
  backupContents: (id: string) => invoke<BackupContents>("backup_contents", { id }),
  backupContacts: (id: string) => invoke<Contact[]>("backup_contacts", { id }),
  backupSaveContacts: (id: string, path: string, format: "vcf" | "csv") =>
    invoke<string>("backup_save_contacts", { id, path, format }),
  backupConversations: (id: string, source: ChatSource) => invoke<Conversation[]>("backup_conversations", { id, source }),
  backupMessages: (id: string, source: ChatSource, chat: number) => invoke<Message[]>("backup_messages", { id, source, chat }),
  backupExportMessages: (
    id: string,
    source: ChatSource,
    chats: number[],
    dest: string,
    f: { html: boolean; csv: boolean; pdf: boolean; attachments: boolean },
    opId: string,
  ) => invoke<string>("backup_export_messages", { id, source, chats, dest, ...f, opId }),
  backupCalendars: (id: string) => invoke<{ calendars: CalendarInfo[]; events: CalendarEvent[] }>("backup_calendars", { id }),
  backupSaveCalendars: (id: string, path: string, format: "ics" | "csv", calendars: number[]) =>
    invoke<string>("backup_save_calendars", { id, path, format, calendars }),
  backupCalls: (id: string) => invoke<Call[]>("backup_calls", { id }),
  backupSaveCalls: (id: string, path: string) => invoke<string>("backup_save_calls", { id, path }),
  backupRecordings: (id: string, kind: "voicemail" | "memos") => invoke<Recording[]>("backup_recordings", { id, kind }),
  backupExportRecordings: (id: string, kind: "voicemail" | "memos", ids: number[], dest: string, opId: string) =>
    invoke<string>("backup_export_recordings", { id, kind, ids, dest, opId }),
  backupSafari: (id: string) => invoke<Safari>("backup_safari", { id }),
  backupSaveSafari: (id: string, path: string, what: "history" | "bookmarks" | "reading", format: "csv" | "html") =>
    invoke<string>("backup_save_safari", { id, path, what, format }),
  backupNotes: (id: string) => invoke<Note[]>("backup_notes", { id }),
  backupExportNotes: (id: string, ids: number[], dest: string, f: { txt: boolean; html: boolean; pdf: boolean }, opId: string) =>
    invoke<string>("backup_export_notes", { id, ids, dest, ...f, opId }),
  backupRestorable: (id: string) => invoke<RestoreKind[]>("backup_restorable", { id }),
  keepRules: () => invoke<KeepRules>("keep_rules"),
  setKeepRules: (rules: KeepRules) => invoke<void>("set_keep_rules", { rules }),
  tidyPreview: (udid: string | null) => invoke<BackupEntry[]>("tidy_preview", { udid }),
  tidyVersions: (paths: string[], opId: string) => invoke<string>("tidy_versions", { paths, opId }),
  backupSpace: (udid: string, deviceUsed: number | null) =>
    invoke<{ free: number | null; needed: number; first: boolean }>("backup_space", { udid, deviceUsed }),
  backupPhotos: (id: string) => invoke<Photo[]>("backup_photos", { id }),
  backupPhotoAlbums: (id: string) => invoke<Album[]>("backup_photo_albums", { id }),
  backupPhotoThumbs: (id: string, paths: string[]) => invoke<[string, string | null][]>("backup_photo_thumbs", { id, paths }),
  backupExportPhotos: (id: string, paths: string[], dest: string, convert: "jpeg" | "png" | null, opId: string) =>
    invoke<string>("backup_export_photos", { id, paths, dest, convert, opId }),
  compareBackups: (oldPath: string, newPath: string, password: string | null, opId: string) =>
    invoke<CompareSection[]>("compare_backups", { oldPath, newPath, password, opId }),
  backupReminders: (id: string) => invoke<Reminder[]>("backup_reminders", { id }),
  backupSaveReminders: (id: string, path: string, format: "csv" | "ics", ids: string[]) =>
    invoke<string>("backup_save_reminders", { id, path, format, ids }),
  backupHealth: (id: string) => invoke<HealthKind[]>("backup_health", { id }),
  backupHealthDays: (id: string, code: number, limit: number) => invoke<HealthDay[]>("backup_health_days", { id, code, limit }),
  backupSaveHealth: (id: string, path: string, code: number | null, opId: string) =>
    invoke<string>("backup_save_health", { id, path, code, opId }),
  wifiSync: (udid: string) => invoke<boolean>("wifi_sync", { udid }),
  setWifiSync: (udid: string, on: boolean) => invoke<void>("set_wifi_sync", { udid, on }),
  batteryHistory: (udid: string) => invoke<BatteryEntry[]>("battery_history", { udid }),
  backupCheck: (id: string) => invoke<CheckItem[]>("backup_check", { id }),
  verifyBackup: (path: string, password: string | null, opId: string) =>
    invoke<string>("verify_backup", { path, password, opId }),
  restoreSelected: (id: string, udid: string, kinds: RestoreKind[], password: string | null, opId: string) =>
    invoke<string>("restore_selected", { id, udid, kinds, password, opId }),
  backupExportAll: (id: string, options: ExportAllOptions, dest: string, opId: string) =>
    invoke<string>("backup_export_all", { id, options, dest, opId }),

  startSyslog: (udid: string) => invoke<void>("start_syslog", { udid }),
  stopSyslog: (udid: string) => invoke<void>("stop_syslog", { udid }),
  exportCrashReports: (udid: string, dest: string, opId: string) =>
    invoke<string>("export_crash_reports", { udid, dest, opId }),
  exportIoRegistry: (udid: string, path: string) => invoke<void>("export_ioregistry", { udid, path }),
};

/** Error text from a failed command. */
export function errText(e: unknown): string {
  return typeof e === "string" ? e : e instanceof Error ? e.message : String(e);
}

export function bytes(n: number | null | undefined): string {
  if (n == null) return "—";
  const units = ["bytes", "KB", "MB", "GB", "TB"];
  let v = n;
  let i = 0;
  while (v >= 1000 && i < units.length - 1) {
    v /= 1000;
    i++;
  }
  return i === 0 ? `${n} bytes` : `${v.toFixed(v < 10 ? 1 : 0)} ${units[i]}`;
}

const dateFmt = new Intl.DateTimeFormat(undefined, { dateStyle: "medium", timeStyle: "short" });
export function when(ms: number): string {
  return ms > 0 ? dateFmt.format(new Date(ms)) : "—";
}

/** "4:03" or "1:05:09". */
export function duration(secs: number): string {
  const s = Math.max(0, Math.round(secs));
  const h = Math.floor(s / 3600);
  const m = Math.floor((s % 3600) / 60);
  const pad = (n: number) => String(n).padStart(2, "0");
  return h ? `${h}:${pad(m)}:${pad(s % 60)}` : `${m}:${pad(s % 60)}`;
}

export const isWindows = navigator.userAgent.includes("Windows");
export const isMac = navigator.userAgent.includes("Mac");
export const fileManager = isMac ? "Finder" : isWindows ? "File Explorer" : "file manager";
export const trashName = isWindows ? "Recycle Bin" : "Trash";
