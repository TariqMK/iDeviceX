// Creates, lists, restores and deletes device backups, and keeps hard-linked versions of each backup.

use crate::device::{friendly, model_label, model_name, provider, s, session};
use crate::ops::{CANCELLED, Reporter};
use idevice::{
    IdeviceError, IdeviceService,
    mobilebackup2::{
        BackupDelegate, BackupProgress, DirEntryInfo, FsBackupDelegate, MobileBackup2Client,
        RestoreOptions,
    },
};
use plist::{Dictionary, Value};
use serde::Serialize;
use std::future::Future;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use tokio_util::sync::CancellationToken;

pub const SNAPSHOTS: &str = "Snapshots";

type Fut<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// Backup storage that never writes into an existing file.
///
/// Older versions share files with the current backup through hard links. Writing into a
/// shared file would change every version at once, so each write first unlinks the old
/// name and then creates a new file.
pub struct SafeDelegate<'a> {
    pub rep: &'a Reporter,
    /// The device's message for each file it could not send, in order.
    pub file_errors: std::sync::Mutex<Vec<String>>,
}

impl<'a> SafeDelegate<'a> {
    pub fn new(rep: &'a Reporter) -> Self {
        Self {
            rep,
            file_errors: Default::default(),
        }
    }
}

fn unlink_if_file(path: &Path) {
    if std::fs::symlink_metadata(path).is_ok_and(|m| m.is_file()) {
        let _ = std::fs::remove_file(path);
    }
}

impl BackupDelegate for SafeDelegate<'_> {
    fn get_free_disk_space(&self, path: &Path) -> u64 {
        FsBackupDelegate.get_free_disk_space(path)
    }
    fn open_file_read<'a>(
        &'a self,
        path: &'a Path,
    ) -> Fut<'a, Result<Box<dyn Read + Send>, IdeviceError>> {
        FsBackupDelegate.open_file_read(path)
    }
    fn create_file_write<'a>(
        &'a self,
        path: &'a Path,
    ) -> Fut<'a, Result<Box<dyn Write + Send>, IdeviceError>> {
        unlink_if_file(path);
        FsBackupDelegate.create_file_write(path)
    }
    fn create_dir_all<'a>(&'a self, path: &'a Path) -> Fut<'a, Result<(), IdeviceError>> {
        FsBackupDelegate.create_dir_all(path)
    }
    fn remove<'a>(&'a self, path: &'a Path) -> Fut<'a, Result<(), IdeviceError>> {
        // Removing a name never changes the data another version links to.
        FsBackupDelegate.remove(path)
    }
    fn rename<'a>(&'a self, from: &'a Path, to: &'a Path) -> Fut<'a, Result<(), IdeviceError>> {
        FsBackupDelegate.rename(from, to)
    }
    fn copy<'a>(&'a self, src: &'a Path, dst: &'a Path) -> Fut<'a, Result<(), IdeviceError>> {
        unlink_if_file(dst);
        FsBackupDelegate.copy(src, dst)
    }
    fn exists<'a>(&'a self, path: &'a Path) -> Fut<'a, bool> {
        FsBackupDelegate.exists(path)
    }
    fn is_dir<'a>(&'a self, path: &'a Path) -> Fut<'a, bool> {
        FsBackupDelegate.is_dir(path)
    }
    fn list_dir<'a>(&'a self, path: &'a Path) -> Fut<'a, Result<Vec<DirEntryInfo>, IdeviceError>> {
        FsBackupDelegate.list_dir(path)
    }
    fn on_file_error(&self, path: &str, _code: u8, message: &str) {
        log::warn!("The device could not send {path}: {message}");
        if let Ok(mut v) = self.file_errors.lock() {
            v.push(message.trim().to_string());
        }
    }
    fn on_progress(&self, p: BackupProgress) {
        let pct = if p.overall_progress >= 0.0 {
            (p.overall_progress * 10.0) as u64
        } else {
            0
        };
        let mb = p.session_bytes_done as f64 / 1_000_000.0;
        self.rep
            .report(pct, 1000, false, format!("Transferring… {mb:.0} MB so far"));
    }
}

/// Copies a folder tree as hard links. Falls back to a real copy where links are not possible
/// (for example across drives). Returns the number of files.
pub fn link_tree(
    src: &Path,
    dst: &Path,
    cancel: &CancellationToken,
    on_file: &dyn Fn(u64),
) -> Result<u64, String> {
    let mut count = 0u64;
    let mut stack = vec![(src.to_path_buf(), dst.to_path_buf())];
    while let Some((s, d)) = stack.pop() {
        std::fs::create_dir_all(&d).map_err(|e| format!("{}: {e}", d.display()))?;
        for entry in std::fs::read_dir(&s).map_err(|e| format!("{}: {e}", s.display()))? {
            if cancel.is_cancelled() {
                return Err(CANCELLED.into());
            }
            let entry = entry.map_err(|e| e.to_string())?;
            let from = entry.path();
            let to = d.join(entry.file_name());
            let ft = entry.file_type().map_err(|e| e.to_string())?;
            if ft.is_dir() {
                stack.push((from, to));
            } else if ft.is_file() {
                if std::fs::hard_link(&from, &to).is_err() {
                    std::fs::copy(&from, &to).map_err(|e| format!("{}: {e}", from.display()))?;
                }
                count += 1;
                on_file(count);
            }
        }
    }
    Ok(count)
}

fn read_plist(path: &Path) -> Option<Dictionary> {
    plist::from_file::<_, Value>(path).ok()?.into_dictionary()
}

/// Writes a plist through a temporary file. The rename replaces the name only,
/// so versions that link to the old file keep it.
fn write_plist_atomic(path: &Path, dict: Dictionary) -> Result<(), String> {
    let tmp = path.with_extension("plist.tmp");
    plist::to_file_xml(&tmp, &Value::Dictionary(dict)).map_err(|e| e.to_string())?;
    std::fs::rename(&tmp, path).map_err(|e| e.to_string())
}

/// MBErrorDomain 104: the device could not read some of its own files during a backup.
const ERR_UPLOAD_FILES: i64 = 104;

fn check_result(res: Option<Dictionary>) -> Result<(), String> {
    check_backup_result(res, &[])
}

/// Like `check_result`, with the device's per-file messages from the backup, which explain error 104.
fn check_backup_result(res: Option<Dictionary>, file_errors: &[String]) -> Result<(), String> {
    let Some(d) = res else { return Ok(()) };
    let code = d
        .get("ErrorCode")
        .and_then(|v| v.as_signed_integer())
        .unwrap_or(0);
    if code == 0 {
        return Ok(());
    }
    let desc = s(&d, "ErrorDescription").unwrap_or_else(|| "Unknown error".into());
    if code == ERR_UPLOAD_FILES {
        let what = match file_errors.len() {
            0 => "some of its files".to_string(),
            1 => "1 file".to_string(),
            n => format!("{n} files"),
        };
        let mut msg = format!(
            "The device could not send {what}, so it stopped the backup. \
             Restart the device, check it has free space, and try again. \
             Earlier versions of this backup are unchanged."
        );
        if !file_errors.is_empty() {
            msg.push_str(" View Logs lists each file and the reason.");
        }
        return Err(format!("{msg} (Device error {code}: {desc})"));
    }
    Err(format!("The device reported an error ({code}): {desc}"))
}

/// Backs up a device into `root/<udid>`, then saves a hard-linked version in `root/Snapshots/<udid>/<time>`.
pub async fn run_backup(
    udid: &str,
    root: &Path,
    rep: &Reporter,
    cancel: &CancellationToken,
) -> Result<String, String> {
    std::fs::create_dir_all(root)
        .map_err(|e| format!("Cannot create the backup folder {}: {e}", root.display()))?;
    let p = provider(udid).await?;

    // Facts for Info.plist, which Apple's tools and iDeviceX use to label the backup.
    let mut ld = session(&p).await?;
    let all = ld
        .get_value(None, None)
        .await
        .map_err(friendly)?
        .into_dictionary()
        .unwrap_or_default();
    drop(ld);

    rep.force(
        0,
        1000,
        false,
        "Starting backup. If the device asks for its passcode, enter it there.",
    );
    let delegate = SafeDelegate::new(rep);
    let mut mb = MobileBackup2Client::connect(&p).await.map_err(friendly)?;
    let res = tokio::select! {
        r = mb.backup_from_path(root, Some(udid), None, &delegate) => r.map_err(friendly)?,
        _ = cancel.cancelled() => return Err(format!("{CANCELLED} Earlier versions of this backup are unchanged.")),
    };
    let _ = mb.disconnect().await;
    let file_errors = delegate.file_errors.lock().map(|v| v.clone()).unwrap_or_default();
    if !file_errors.is_empty() {
        log::warn!("The device could not send {} files in this backup", file_errors.len());
    }
    check_backup_result(res, &file_errors)?;

    let dir = root.join(udid);
    let mut info = Dictionary::new();
    let copy = [
        ("Build Version", "BuildVersion"),
        ("Device Name", "DeviceName"),
        ("Display Name", "DeviceName"),
        ("IMEI", "InternationalMobileEquipmentIdentity"),
        ("Phone Number", "PhoneNumber"),
        ("Product Type", "ProductType"),
        ("Product Version", "ProductVersion"),
        ("Serial Number", "SerialNumber"),
    ];
    for (to, from) in copy {
        if let Some(v) = s(&all, from) {
            info.insert(to.into(), Value::String(v));
        }
    }
    info.insert(
        "Product Name".into(),
        Value::String(model_name(&s(&all, "ProductType").unwrap_or_default())),
    );
    info.insert("Target Identifier".into(), Value::String(udid.into()));
    info.insert(
        "Unique Identifier".into(),
        Value::String(udid.to_uppercase()),
    );
    info.insert("Target Type".into(), Value::String("Device".into()));
    info.insert(
        "Last Backup Date".into(),
        Value::Date(std::time::SystemTime::now().into()),
    );
    write_plist_atomic(&dir.join("Info.plist"), info)?;

    rep.force(1000, 1000, false, "Saving this version…");
    let stamp = chrono::Local::now().format("%Y-%m-%d %H.%M.%S").to_string();
    let snap = root.join(SNAPSHOTS).join(udid).join(&stamp);
    let never = CancellationToken::new();
    let files = link_tree(&dir, &snap, &never, &|_| {})?;
    Ok(format!(
        "Backup complete. Saved as version {stamp} ({files} files)."
    ))
}

/// Turns backup encryption on (new password) or off (old password). The device may ask for its passcode.
pub async fn set_encryption(
    udid: &str,
    root: &Path,
    old: Option<String>,
    new: Option<String>,
    rep: &Reporter,
) -> Result<(), String> {
    std::fs::create_dir_all(root).map_err(|e| e.to_string())?;
    let p = provider(udid).await?;
    rep.force(
        0,
        0,
        false,
        "Waiting for the device. If it asks for its passcode, enter it there.",
    );
    let delegate = SafeDelegate::new(rep);
    let mut mb = MobileBackup2Client::connect(&p).await.map_err(friendly)?;
    mb.change_password_from_path(root, old.as_deref(), new.as_deref(), &delegate)
        .await
        .map_err(|e| match e {
            IdeviceError::UnexpectedResponse(_) => {
                "The device refused the change. Check the password and try again.".into()
            }
            other => friendly(other),
        })?;
    let _ = mb.disconnect().await;
    Ok(())
}

// ---------- Listing ----------

#[derive(Serialize, Clone, Debug)]
pub struct BackupEntry {
    pub path: String,
    /// "current" (latest backup by iDeviceX), "version" (saved version) or "apple" (made by Finder, iTunes or Apple Devices).
    pub kind: String,
    pub udid: String,
    pub device_name: String,
    pub model: String,
    pub ios_version: String,
    /// Milliseconds since 1970.
    pub date: i64,
    pub encrypted: Option<bool>,
    pub complete: bool,
}

#[derive(Serialize, Debug, Default)]
pub struct BackupList {
    pub backups: Vec<BackupEntry>,
    pub notes: Vec<String>,
}

/// Folders where Finder, iTunes and Apple Devices keep backups on this system.
pub fn apple_backup_dirs() -> Vec<PathBuf> {
    let mut v = Vec::new();
    if cfg!(target_os = "macos") {
        if let Some(h) = std::env::var_os("HOME") {
            v.push(PathBuf::from(h).join("Library/Application Support/MobileSync/Backup"));
        }
    } else if cfg!(target_os = "windows") {
        if let Some(a) = std::env::var_os("APPDATA") {
            v.push(
                PathBuf::from(a)
                    .join("Apple Computer")
                    .join("MobileSync")
                    .join("Backup"),
            );
        }
        if let Some(u) = std::env::var_os("USERPROFILE") {
            v.push(
                PathBuf::from(u)
                    .join("Apple")
                    .join("MobileSync")
                    .join("Backup"),
            );
        }
    }
    v
}

fn entry_for(dir: &Path, kind: &str) -> Option<BackupEntry> {
    let manifest = read_plist(&dir.join("Manifest.plist"));
    let info = read_plist(&dir.join("Info.plist"));
    if manifest.is_none() && info.is_none() {
        return None;
    }
    let info = info.unwrap_or_default();
    let status = read_plist(&dir.join("Status.plist")).unwrap_or_default();
    let date_of = |d: &Dictionary, k: &str| {
        d.get(k)
            .and_then(|v| v.as_date())
            .map(std::time::SystemTime::from)
    };
    let date = date_of(&info, "Last Backup Date")
        .or_else(|| date_of(&status, "Date"))
        .or_else(|| std::fs::metadata(dir).and_then(|m| m.modified()).ok())
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let product = s(&info, "Product Type").unwrap_or_default();
    let folder = dir
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    Some(BackupEntry {
        path: dir.to_string_lossy().to_string(),
        kind: kind.into(),
        udid: s(&info, "Target Identifier").unwrap_or_else(|| folder.clone()),
        device_name: s(&info, "Device Name")
            .or_else(|| s(&info, "Display Name"))
            .unwrap_or_else(|| "Unknown device".into()),
        model: if product.is_empty() {
            String::new()
        } else {
            model_label(&product)
        },
        ios_version: s(&info, "Product Version").unwrap_or_default(),
        date,
        encrypted: manifest
            .as_ref()
            .and_then(|m| m.get("IsEncrypted"))
            .and_then(|v| v.as_boolean()),
        complete: s(&status, "SnapshotState").is_none_or(|x| x == "finished"),
    })
}

fn subdirs(dir: &Path) -> std::io::Result<Vec<PathBuf>> {
    let mut v: Vec<PathBuf> = std::fs::read_dir(dir)?
        .filter_map(|e| e.ok())
        .filter(|e| e.file_type().is_ok_and(|t| t.is_dir()))
        .map(|e| e.path())
        .collect();
    v.sort();
    Ok(v)
}

/// Lists the backups in every iDeviceX backup folder (`roots`) and in Apple's backup folders.
pub fn list(roots: &[PathBuf]) -> BackupList {
    let mut out = BackupList::default();
    for root in roots {
        for d in subdirs(root).unwrap_or_default() {
            if d.file_name().is_some_and(|n| n == SNAPSHOTS) {
                continue;
            }
            if let Some(e) = entry_for(&d, "current") {
                out.backups.push(e);
            }
        }
        for dev in subdirs(&root.join(SNAPSHOTS)).unwrap_or_default() {
            // The latest backup of this device, if it finished. Each backup is saved as a
            // version straight away, so its newest version is the same backup: list it once.
            let latest = dev
                .file_name()
                .map(|n| root.join(n))
                .filter(|c| entry_for(c, "current").is_some_and(|e| e.complete));
            for v in subdirs(&dev).unwrap_or_default() {
                if latest.as_deref().is_some_and(|c| same_backup(c, &v)) {
                    continue;
                }
                if let Some(mut e) = entry_for(&v, "version") {
                    // Versions are named by the time they were saved.
                    e.complete = true;
                    out.backups.push(e);
                }
            }
        }
    }
    for apple in apple_backup_dirs() {
        match subdirs(&apple) {
            Ok(dirs) => out
                .backups
                .extend(dirs.iter().filter_map(|d| entry_for(d, "apple"))),
            Err(e) if e.kind() == std::io::ErrorKind::PermissionDenied => {
                if cfg!(target_os = "macos") {
                    out.notes.push("To show backups made by Finder, allow iDeviceX in System Settings > Privacy & Security > Full Disk Access, then open iDeviceX again.".into());
                }
            }
            Err(_) => {}
        }
    }
    out.backups.sort_by_key(|b| std::cmp::Reverse(b.date));
    out
}

/// True when two backup folders hold the same backup: the same "Last Backup Date" in Info.plist.
fn same_backup(a: &Path, b: &Path) -> bool {
    let saved = |d: &Path| {
        read_plist(&d.join("Info.plist"))?
            .get("Last Backup Date")?
            .as_date()
    };
    saved(a).is_some_and(|x| Some(x) == saved(b))
}

// ---------- Keep-rules ----------

/// Which versions the rules would remove, from (version, date in ms since 1970). The newest is
/// always kept. Within each later span, the newest version of each week, month or year is kept.
pub fn versions_to_remove<T: Clone>(versions: &[(T, i64)], rules: &crate::appdata::KeepRules, now_ms: i64) -> Vec<T> {
    use chrono::{DateTime, Datelike, Local};
    if !rules.enabled {
        return vec![];
    }
    const DAY: i64 = 86_400_000;
    let all_until = rules.days as i64 * DAY;
    let weekly_until = all_until + rules.weeks as i64 * 7 * DAY;
    let monthly_until = weekly_until + (rules.months as i64 * 30_437 * DAY) / 1000;
    let mut sorted: Vec<&(T, i64)> = versions.iter().collect();
    sorted.sort_by_key(|v| std::cmp::Reverse(v.1));
    let mut seen = std::collections::HashSet::new();
    let mut remove = Vec::new();
    for (i, (v, date)) in sorted.into_iter().enumerate() {
        let age = now_ms - date;
        let local: DateTime<Local> = DateTime::from_timestamp_millis(*date).unwrap_or_default().into();
        let bucket = if i == 0 || age <= all_until {
            None // kept: the newest, or within the "keep all" span
        } else if age <= weekly_until {
            let w = local.iso_week();
            Some(format!("w{}-{}", w.year(), w.week()))
        } else if age <= monthly_until {
            Some(format!("m{}-{}", local.year(), local.month()))
        } else if rules.yearly {
            Some(format!("y{}", local.year()))
        } else {
            remove.push(v.clone());
            continue;
        };
        if let Some(b) = bucket
            && !seen.insert(b)
        {
            remove.push(v.clone());
        }
    }
    remove
}

/// The versions (not the latest backups) that the keep-rules would remove, for one device or all.
pub fn tidy_preview(roots: &[PathBuf], udid: Option<&str>, rules: &crate::appdata::KeepRules) -> Vec<BackupEntry> {
    let now = chrono::Utc::now().timestamp_millis();
    let all = list(roots).backups;
    let mut udids: Vec<String> = all.iter().filter(|b| b.kind == "version").map(|b| b.udid.to_uppercase()).collect();
    udids.sort();
    udids.dedup();
    let mut out = Vec::new();
    for u in udids.iter().filter(|u| udid.is_none_or(|x| x.eq_ignore_ascii_case(u))) {
        let mine: Vec<(BackupEntry, i64)> = all
            .iter()
            .filter(|b| b.udid.eq_ignore_ascii_case(u) && (b.kind == "version" || b.kind == "current"))
            .map(|b| (b.clone(), b.date))
            .collect();
        // The latest backup counts as the newest, so it is always kept and never offered.
        out.extend(versions_to_remove(&mine, rules, now).into_iter().filter(|b| b.kind == "version"));
    }
    out.sort_by_key(|b| b.date);
    out
}

/// Free space for the next backup of a device, and how much it may need.
#[derive(serde::Serialize, Debug, PartialEq)]
pub struct Space {
    /// Free bytes on the drive that holds the backups; None when it cannot be read.
    pub free: Option<u64>,
    /// About how many bytes the backup may need; 0 when unknown.
    pub needed: u64,
    /// This device has no backup in this folder yet.
    pub first: bool,
}

/// A later backup copies only what changed since the last one: usually well under this.
const LATER_BACKUP: u64 = 2_000_000_000;

/// The space a backup may need. A first backup can be as large as the data in use on the device
/// (it is usually smaller, as apps and iCloud data are left out); later ones only copy changes.
pub fn needed_space(first: bool, device_used: Option<u64>) -> u64 {
    if first {
        device_used.unwrap_or(0)
    } else {
        LATER_BACKUP
    }
}

/// Free space at `dir`, or at the nearest folder above it that exists.
pub fn free_space_at(dir: &Path) -> Option<u64> {
    let mut p = Some(dir);
    while let Some(d) = p {
        if d.exists() {
            return fs4::available_space(d).ok();
        }
        p = d.parent();
    }
    None
}

pub fn space_for(root: &Path, udid: &str, device_used: Option<u64>) -> Space {
    let first = !root.join(udid).join("Manifest.db").exists();
    Space { free: free_space_at(root), needed: needed_space(first, device_used), first }
}

/// Total size of a folder in bytes.
pub fn folder_size(dir: &Path) -> u64 {
    let mut total = 0;
    let mut stack = vec![dir.to_path_buf()];
    while let Some(d) = stack.pop() {
        for e in std::fs::read_dir(&d).into_iter().flatten().flatten() {
            match e.file_type() {
                Ok(t) if t.is_dir() => stack.push(e.path()),
                Ok(t) if t.is_file() => total += e.metadata().map(|m| m.len()).unwrap_or(0),
                _ => {}
            }
        }
    }
    total
}

/// Only folders that `list` shows may be restored, revealed or deleted.
pub fn check_known(path: &Path, roots: &[PathBuf]) -> Result<(), String> {
    known(path, roots).map(|_| ())
}

/// The listed backup at `path`, if `list` shows it.
pub fn known(path: &Path, roots: &[PathBuf]) -> Result<BackupEntry, String> {
    list(roots)
        .backups
        .into_iter()
        .find(|b| Path::new(&b.path) == path)
        .ok_or_else(|| "This backup is no longer in the list. Refresh and try again.".into())
}

/// Moves a backup or version to the Trash or Recycle Bin.
pub fn delete(path: &Path, roots: &[PathBuf]) -> Result<(), String> {
    check_known(path, roots)?;
    trash::delete(path).map_err(|e| {
        format!(
            "Could not move the backup to the {}: {e}",
            if cfg!(windows) {
                "Recycle Bin"
            } else {
                "Trash"
            }
        )
    })
}

/// Restores a backup to a device. The device works on a hard-linked copy, so the backup itself never changes.
pub async fn restore(
    udid: &str,
    backup: &Path,
    roots: &[PathBuf],
    work: &Path,
    password: Option<String>,
    rep: &Reporter,
    cancel: &CancellationToken,
) -> Result<String, String> {
    check_known(backup, roots)?;
    let entry = entry_for(backup, "x").ok_or("This folder is not a backup.")?;
    let source_id = entry.udid.clone();
    let tmp = work.join(uuid::Uuid::new_v4().to_string());
    let clone = tmp.join(&source_id);
    rep.force(0, 0, false, "Preparing the backup…");
    let src = backup.to_path_buf();
    let c2 = cancel.clone();
    let clone2 = clone.clone();
    let copied = tokio::task::spawn_blocking(move || link_tree(&src, &clone2, &c2, &|_| {}))
        .await
        .map_err(|e| e.to_string())?;
    let result = async {
        copied?;
        restore_folder(udid, &tmp, &source_id, password, rep, cancel).await
    }
    .await;
    // The working copy holds only links and copies made for this restore.
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

/// Sends the backup in `parent/<source_id>` to the device. The device restarts when it ends.
pub async fn restore_folder(
    udid: &str,
    parent: &Path,
    source_id: &str,
    password: Option<String>,
    rep: &Reporter,
    cancel: &CancellationToken,
) -> Result<String, String> {
    let p = provider(udid).await?;
    rep.force(0, 1000, false, "Restoring. Keep the device connected. It restarts when the restore ends.");
    let delegate = SafeDelegate::new(rep);
    let mut mb = MobileBackup2Client::connect(&p).await.map_err(friendly)?;
    let mut opts = RestoreOptions::new().with_copy(false).with_reboot(true);
    if let Some(pw) = password.filter(|p| !p.is_empty()) {
        opts = opts.with_password(pw);
    }
    let res = tokio::select! {
        r = mb.restore_from_path(parent, Some(source_id), Some(opts), &delegate) => r.map_err(friendly)?,
        _ = cancel.cancelled() => return Err(format!("{CANCELLED} The device may need to be restored again.")),
    };
    check_result(res)?;
    Ok("Restore complete. The device restarts now.".to_string())
}

// ---------- Export ----------

/// Regular files under `dir` (relative paths and sizes), sorted. Links and special files are skipped.
fn files_under(dir: &Path) -> Result<Vec<(PathBuf, u64)>, String> {
    let mut out = Vec::new();
    let mut stack = vec![PathBuf::new()];
    while let Some(rel) = stack.pop() {
        let here = dir.join(&rel);
        let rd = std::fs::read_dir(&here)
            .map_err(|e| format!("Could not read {}: {e}", here.display()))?;
        for e in rd.flatten() {
            let Ok(t) = e.file_type() else { continue };
            let r = rel.join(e.file_name());
            if t.is_dir() {
                stack.push(r);
            } else if t.is_file() {
                out.push((r, e.metadata().map(|m| m.len()).unwrap_or(0)));
            }
        }
    }
    out.sort();
    Ok(out)
}

fn zip_time(path: &Path) -> zip::DateTime {
    use chrono::{Datelike, Timelike};
    std::fs::metadata(path)
        .and_then(|m| m.modified())
        .ok()
        .map(chrono::DateTime::<chrono::Local>::from)
        .and_then(|t| {
            zip::DateTime::from_date_and_time(
                t.year().clamp(1980, 2107) as u16,
                t.month() as u8,
                t.day() as u8,
                t.hour() as u8,
                t.minute() as u8,
                t.second().min(59) as u8,
            )
            .ok()
        })
        .unwrap_or_default()
}

/// Copies `src` into `out` in chunks, reporting each chunk and stopping on Cancel.
fn copy_stream(
    src: &Path,
    out: &mut dyn Write,
    cancel: &CancellationToken,
    step: &mut dyn FnMut(u64),
) -> Result<(), String> {
    let mut input =
        std::fs::File::open(src).map_err(|e| format!("Could not read {}: {e}", src.display()))?;
    let mut buf = vec![0u8; 1 << 20];
    loop {
        if cancel.is_cancelled() {
            return Err(CANCELLED.into());
        }
        let n = input
            .read(&mut buf)
            .map_err(|e| format!("Could not read {}: {e}", src.display()))?;
        if n == 0 {
            return Ok(());
        }
        out.write_all(&buf[..n])
            .map_err(|e| format!("Could not write the export: {e}"))?;
        step(n as u64);
    }
}

/// Copies a backup to `dest` as a new folder, or as a .zip file when `zip` is set. Inside is the
/// backup folder itself, named by the device ID, so Finder, iTunes and iDeviceX can use it again.
/// Nothing is overwritten, and a stopped export leaves nothing behind.
/// Returns the new folder or file and the number of files.
pub fn export(
    entry: &BackupEntry,
    dest: &Path,
    zip: bool,
    cancel: &CancellationToken,
    progress: &dyn Fn(u64, u64, &str),
) -> Result<(PathBuf, u64), String> {
    let src = PathBuf::from(&entry.path);
    progress(0, 0, "Counting files…");
    let files = files_under(&src)?;
    let total: u64 = files.iter().map(|f| f.1).sum();
    let date = chrono::DateTime::from_timestamp_millis(entry.date)
        .map(|d| {
            d.with_timezone(&chrono::Local)
                .format("%Y-%m-%d %H.%M")
                .to_string()
        })
        .unwrap_or_default();
    let name = crate::backupread::safe_name(format!("{} backup {date}", entry.device_name).trim());
    let inner = crate::backupread::safe_name(&entry.udid);
    std::fs::create_dir_all(dest)
        .map_err(|e| format!("Could not create {}: {e}", dest.display()))?;
    let target = crate::files::unique_local(dest, &if zip { format!("{name}.zip") } else { name });
    let part = PathBuf::from(format!("{}.idevicex-part", target.display()));
    let mut done = 0u64;
    let result = (|| -> Result<(), String> {
        if zip {
            use zip::write::SimpleFileOptions;
            let f = std::fs::File::create(&part)
                .map_err(|e| format!("Could not create {}: {e}", part.display()))?;
            let mut z = zip::ZipWriter::new(std::io::BufWriter::new(f));
            for (rel, size) in &files {
                let rel_name = rel.to_string_lossy().replace('\\', "/");
                progress(done, total, &rel_name);
                let opts = SimpleFileOptions::default()
                    .compression_method(zip::CompressionMethod::Stored)
                    .large_file(*size >= u32::MAX as u64)
                    .last_modified_time(zip_time(&src.join(rel)));
                z.start_file(format!("{inner}/{rel_name}"), opts)
                    .map_err(|e| format!("Could not write the export: {e}"))?;
                copy_stream(&src.join(rel), &mut z, cancel, &mut |n| {
                    done += n;
                })?;
            }
            let mut w = z
                .finish()
                .map_err(|e| format!("Could not finish the export: {e}"))?;
            w.flush()
                .map_err(|e| format!("Could not finish the export: {e}"))?;
        } else {
            for (rel, _) in &files {
                let rel_name = rel.to_string_lossy().to_string();
                progress(done, total, &rel_name);
                let out_path = part.join(&inner).join(rel);
                if let Some(p) = out_path.parent() {
                    std::fs::create_dir_all(p)
                        .map_err(|e| format!("Could not create {}: {e}", p.display()))?;
                }
                let mut out = std::fs::File::create(&out_path)
                    .map_err(|e| format!("Could not write {}: {e}", out_path.display()))?;
                copy_stream(&src.join(rel), &mut out, cancel, &mut |n| {
                    done += n;
                })?;
            }
        }
        Ok(())
    })();
    if let Err(e) = result {
        // Only the unfinished export, which this call created, is removed.
        let _ = if zip {
            std::fs::remove_file(&part)
        } else {
            std::fs::remove_dir_all(&part)
        };
        return Err(e);
    }
    std::fs::rename(&part, &target)
        .map_err(|e| format!("Could not save {}: {e}", target.display()))?;
    progress(total, total, "Done");
    Ok((target, files.len() as u64))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn safe_writes_leave_linked_versions_unchanged() {
        let dir = tempfile::tempdir().unwrap();
        let current = dir.path().join("current");
        std::fs::create_dir_all(&current).unwrap();
        std::fs::write(current.join("file"), b"old").unwrap();
        let version = dir.path().join("version");
        let never = CancellationToken::new();
        assert_eq!(link_tree(&current, &version, &never, &|_| {}).unwrap(), 1);

        // What the backup does when the device sends a newer copy of the file.
        unlink_if_file(&current.join("file"));
        std::fs::write(current.join("file"), b"new").unwrap();

        assert_eq!(std::fs::read(current.join("file")).unwrap(), b"new");
        assert_eq!(std::fs::read(version.join("file")).unwrap(), b"old");
    }

    #[test]
    fn plist_rewrite_keeps_linked_copy() {
        let dir = tempfile::tempdir().unwrap();
        let a = dir.path().join("a");
        std::fs::create_dir_all(&a).unwrap();
        let mut d = Dictionary::new();
        d.insert("Device Name".into(), Value::String("One".into()));
        write_plist_atomic(&a.join("Info.plist"), d).unwrap();
        let never = CancellationToken::new();
        link_tree(&a, &dir.path().join("b"), &never, &|_| {}).unwrap();
        let mut d2 = Dictionary::new();
        d2.insert("Device Name".into(), Value::String("Two".into()));
        write_plist_atomic(&a.join("Info.plist"), d2).unwrap();
        assert_eq!(
            entry_for(&dir.path().join("b"), "version")
                .unwrap()
                .device_name,
            "One"
        );
        assert_eq!(entry_for(&a, "current").unwrap().device_name, "Two");
    }

    #[test]
    fn listing_finds_current_and_versions() {
        let root = tempfile::tempdir().unwrap();
        let cur = root.path().join("abc");
        std::fs::create_dir_all(&cur).unwrap();
        let mut d = Dictionary::new();
        d.insert("Device Name".into(), Value::String("Phone".into()));
        d.insert("Target Identifier".into(), Value::String("abc".into()));
        write_plist_atomic(&cur.join("Info.plist"), d).unwrap();
        let never = CancellationToken::new();
        link_tree(
            &cur,
            &root
                .path()
                .join(SNAPSHOTS)
                .join("abc")
                .join("2026-01-01 10.00.00"),
            &never,
            &|_| {},
        )
        .unwrap();
        let roots = [root.path().to_path_buf()];
        let l = list(&roots);
        let kinds: Vec<_> = l
            .backups
            .iter()
            .filter(|b| b.udid == "abc")
            .map(|b| b.kind.as_str())
            .collect();
        assert!(kinds.contains(&"current"));
        assert!(kinds.contains(&"version"));
        assert!(check_known(&cur, &roots).is_ok());
        assert!(check_known(&root.path().join("other"), &roots).is_err());
    }

    #[test]
    fn keep_rules_thin_out_older_versions() {
        use crate::appdata::KeepRules;
        const DAY: i64 = 86_400_000;
        let now = chrono::NaiveDate::from_ymd_opt(2026, 12, 13).unwrap().and_hms_opt(12, 0, 0).unwrap()
            .and_local_timezone(chrono::Local).unwrap().timestamp_millis();
        // A version every day for 400 days.
        let v: Vec<(i64, i64)> = (0..400).map(|d| (d, now - d * DAY)).collect();
        let rules = KeepRules { enabled: true, days: 14, weeks: 12, months: 24, yearly: true };
        let gone = versions_to_remove(&v, &rules, now);
        let kept: Vec<i64> = (0..400).filter(|d| !gone.contains(d)).collect();
        // Every one of the last 14 days.
        assert!((0..=14).all(|d| kept.contains(&d)));
        // Then about one a week for 12 weeks, then about one a month.
        let weekly = kept.iter().filter(|d| **d > 14 && **d <= 14 + 84).count();
        assert!((12..=13).contains(&weekly), "{weekly}");
        let monthly = kept.iter().filter(|d| **d > 98).count();
        assert!((10..=11).contains(&monthly), "{monthly} in about 10 months");
        // Off: nothing is removed.
        assert!(versions_to_remove(&v, &KeepRules::default(), now).is_empty());
        // The newest is always kept, however old.
        let old = [(1, now - 900 * DAY), (2, now - 950 * DAY)];
        let strict = KeepRules { enabled: true, days: 0, weeks: 0, months: 0, yearly: false };
        assert_eq!(versions_to_remove(&old, &strict, now), vec![2]);
    }

    #[test]
    fn tidy_preview_never_offers_the_latest_backup() {
        use crate::appdata::KeepRules;
        let root = tempfile::tempdir().unwrap();
        let cur = root.path().join("abc");
        std::fs::create_dir_all(&cur).unwrap();
        let info = |secs: i64| {
            let mut d = Dictionary::new();
            d.insert("Device Name".into(), Value::String("Phone".into()));
            d.insert("Target Identifier".into(), Value::String("abc".into()));
            let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs as u64);
            d.insert("Last Backup Date".into(), Value::Date(t.into()));
            d
        };
        let never = CancellationToken::new();
        let now = chrono::Utc::now().timestamp();
        // Three backups on the same day, a year ago, each saved as a version; the latest is current.
        for (i, age) in [400, 399, 398].iter().enumerate() {
            let _ = std::fs::remove_file(cur.join("Info.plist"));
            write_plist_atomic(&cur.join("Info.plist"), info(now - age * 86_400)).unwrap();
            link_tree(&cur, &root.path().join(SNAPSHOTS).join("abc").join(format!("v{i}")), &never, &|_| {}).unwrap();
        }
        let roots = [root.path().to_path_buf()];
        let rules = KeepRules { enabled: true, days: 0, weeks: 0, months: 0, yearly: false };
        let gone = tidy_preview(&roots, None, &rules);
        assert_eq!(gone.len(), 2, "the two older versions; the latest backup stays");
        assert!(gone.iter().all(|b| b.kind == "version"));
        assert!(tidy_preview(&roots, Some("other"), &rules).is_empty());
    }

    #[test]
    fn estimates_the_space_a_backup_needs() {
        assert_eq!(needed_space(true, Some(110_000_000_000)), 110_000_000_000);
        assert_eq!(needed_space(true, None), 0);
        assert_eq!(needed_space(false, Some(110_000_000_000)), LATER_BACKUP);
        let root = tempfile::tempdir().unwrap();
        // A folder that does not exist yet is measured on the drive it will be made on.
        let s = space_for(&root.path().join("not/made/yet"), "abc", Some(5));
        assert!(s.first && s.free.is_some_and(|f| f > 0));
        std::fs::create_dir_all(root.path().join("abc")).unwrap();
        std::fs::write(root.path().join("abc/Manifest.db"), b"x").unwrap();
        assert!(!space_for(root.path(), "abc", Some(5)).first);
    }

    #[test]
    fn listing_shows_the_latest_backup_once() {
        let root = tempfile::tempdir().unwrap();
        let cur = root.path().join("abc");
        std::fs::create_dir_all(&cur).unwrap();
        let info = |secs: u64| {
            let mut d = Dictionary::new();
            d.insert("Device Name".into(), Value::String("Phone".into()));
            d.insert("Target Identifier".into(), Value::String("abc".into()));
            let t = std::time::UNIX_EPOCH + std::time::Duration::from_secs(secs);
            d.insert("Last Backup Date".into(), Value::Date(t.into()));
            d
        };
        let snaps = root.path().join(SNAPSHOTS).join("abc");
        let never = CancellationToken::new();
        // An earlier backup, saved as a version, then the latest one, saved the same way.
        write_plist_atomic(&cur.join("Info.plist"), info(1_000)).unwrap();
        link_tree(&cur, &snaps.join("2026-01-01 10.00.00"), &never, &|_| {}).unwrap();
        std::fs::remove_file(cur.join("Info.plist")).unwrap();
        write_plist_atomic(&cur.join("Info.plist"), info(2_000)).unwrap();
        link_tree(&cur, &snaps.join("2026-01-02 10.00.00"), &never, &|_| {}).unwrap();
        let roots = [root.path().to_path_buf()];
        let kinds = |l: BackupList| -> Vec<String> { l.backups.iter().map(|b| b.kind.clone()).collect() };
        // Latest, plus the earlier version only.
        assert_eq!(kinds(list(&roots)), ["current", "version"]);

        // A cancelled backup leaves Latest incomplete: its last complete version is listed again.
        let mut st = Dictionary::new();
        st.insert("SnapshotState".into(), Value::String("uploading".into()));
        write_plist_atomic(&cur.join("Status.plist"), st).unwrap();
        assert_eq!(kinds(list(&roots)), ["current", "version", "version"]);
    }

    fn sample_backup(root: &Path) -> BackupEntry {
        let cur = root.join("00008110-AAA");
        std::fs::create_dir_all(cur.join("ab")).unwrap();
        let mut d = Dictionary::new();
        d.insert("Device Name".into(), Value::String("Sam's iPhone".into()));
        d.insert(
            "Target Identifier".into(),
            Value::String("00008110-AAA".into()),
        );
        write_plist_atomic(&cur.join("Info.plist"), d).unwrap();
        std::fs::write(cur.join("ab/abcdef"), vec![7u8; 3_000_000]).unwrap();
        std::fs::write(cur.join("Manifest.db"), b"manifest").unwrap();
        entry_for(&cur, "current").unwrap()
    }

    #[test]
    fn exports_as_folder_and_zip() {
        use std::io::Read;
        let src = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let e = sample_backup(src.path());
        let never = CancellationToken::new();
        let (folder, n) = export(&e, out.path(), false, &never, &|_, _, _| {}).unwrap();
        assert_eq!(n, 3);
        assert!(
            folder
                .file_name()
                .unwrap()
                .to_string_lossy()
                .starts_with("Sam's iPhone backup ")
        );
        assert_eq!(
            std::fs::read(folder.join("00008110-AAA/ab/abcdef"))
                .unwrap()
                .len(),
            3_000_000
        );
        assert!(
            entry_for(&folder.join("00008110-AAA"), "x").is_some(),
            "the copy is a usable backup"
        );

        let (zip_path, _) = export(&e, out.path(), true, &never, &|_, _, _| {}).unwrap();
        assert_eq!(zip_path.extension().unwrap(), "zip");
        let mut z = zip::ZipArchive::new(std::fs::File::open(&zip_path).unwrap()).unwrap();
        let mut buf = Vec::new();
        z.by_name("00008110-AAA/Manifest.db")
            .unwrap()
            .read_to_end(&mut buf)
            .unwrap();
        assert_eq!(buf, b"manifest");
        assert_eq!(z.len(), 3);

        // A second export gets a new name; nothing is overwritten.
        let (again, _) = export(&e, out.path(), true, &never, &|_, _, _| {}).unwrap();
        assert_ne!(again, zip_path);
        // The backup itself is unchanged.
        assert_eq!(
            std::fs::read(src.path().join("00008110-AAA/Manifest.db")).unwrap(),
            b"manifest"
        );
    }

    #[test]
    fn cancelled_export_leaves_nothing() {
        let src = tempfile::tempdir().unwrap();
        let out = tempfile::tempdir().unwrap();
        let e = sample_backup(src.path());
        let stop = CancellationToken::new();
        stop.cancel();
        for zip in [false, true] {
            assert!(
                export(&e, out.path(), zip, &stop, &|_, _, _| {})
                    .unwrap_err()
                    .starts_with("Cancelled")
            );
        }
        assert_eq!(std::fs::read_dir(out.path()).unwrap().count(), 0);
    }

    #[test]
    fn device_errors_are_reported() {
        let mut d = Dictionary::new();
        d.insert("ErrorCode".into(), Value::Integer(211.into()));
        d.insert(
            "ErrorDescription".into(),
            Value::String("Find My is on".into()),
        );
        assert!(check_result(Some(d)).unwrap_err().contains("Find My is on"));
        assert!(check_result(None).is_ok());
    }

    fn upload_error() -> Dictionary {
        let mut d = Dictionary::new();
        d.insert("ErrorCode".into(), Value::Integer(104.into()));
        d.insert(
            "ErrorDescription".into(),
            Value::String("Multiple errors uploading files (MBErrorDomain/104)".into()),
        );
        d
    }

    #[test]
    fn upload_errors_explain_the_cause() {
        let errs = vec!["No such file or directory".to_string(), "Permission denied".into()];
        let msg = check_backup_result(Some(upload_error()), &errs).unwrap_err();
        assert!(msg.starts_with("The device could not send 2 files"), "{msg}");
        assert!(msg.contains("Restart the device"), "{msg}");
        assert!(msg.contains("View Logs"), "{msg}");
        assert!(msg.contains("Device error 104"), "{msg}");

        let msg = check_backup_result(Some(upload_error()), &[]).unwrap_err();
        assert!(msg.starts_with("The device could not send some of its files"), "{msg}");
        assert!(!msg.contains("View Logs"), "{msg}");
    }
}
