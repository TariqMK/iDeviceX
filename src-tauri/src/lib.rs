// iDeviceX app setup and the commands the UI calls.

mod appdata;
mod applog;
mod apps;
mod backup;
mod backupdata;
mod backupphotos;
mod backupread;
mod compare;
mod datacheck;
mod device;
mod exportall;
mod files;
mod health;
mod heic;
mod history;
mod notes;
mod ops;
mod partial;
mod pdf;
mod records;
mod reminders;
mod secrets;
mod tools;
mod update;
mod verify;
mod whatsapp;

use appdata::Settings;
use files::{Copy, UndoEntry};
use ops::{Ops, Reporter};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Emitter, Manager, State, WebviewUrl, WebviewWindowBuilder};
use tauri_plugin_opener::OpenerExt;
use tokio_util::sync::CancellationToken;

pub const VERSION: &str = env!("CARGO_PKG_VERSION");

pub struct AppState {
    data: PathBuf,
    data_error: Option<String>,
    settings: Mutex<Settings>,
    settings_warning: Mutex<Option<String>>,
    ops: Ops,
    undo: Mutex<Option<UndoEntry>>,
    syslog: Mutex<HashMap<String, CancellationToken>>,
    /// Backups open for browsing, by session ID. Holds unlocked keys in memory until closed.
    open_backups: Mutex<HashMap<String, Arc<backupread::Session>>>,
}

impl AppState {
    fn backup_root(&self) -> PathBuf {
        self.settings.lock().unwrap().backup_root(&self.data)
    }
    /// Where new backups of this device go.
    fn root_for(&self, udid: &str) -> PathBuf {
        self.settings.lock().unwrap().root_for(&self.data, udid)
    }
    /// Every folder that may hold iDeviceX backups.
    fn backup_roots(&self) -> Vec<PathBuf> {
        self.settings.lock().unwrap().all_roots(&self.data)
    }
    fn ready(&self) -> Result<(), String> {
        match &self.data_error {
            Some(e) => Err(e.clone()),
            None => Ok(()),
        }
    }
    /// Stores the new last change. A replaced delete's saved copies go to the Trash, not away for good.
    fn set_undo(&self, entry: Option<UndoEntry>) {
        let old = std::mem::replace(&mut *self.undo.lock().unwrap(), entry);
        if let Some(UndoEntry::Delete { stash, .. }) = old {
            let _ = trash::delete(&stash);
        }
    }
}

type R<T> = Result<T, String>;

// ---------- App ----------

#[derive(Serialize)]
struct AppInfo {
    version: String,
    os: String,
    os_version: String,
    log_path: String,
    data_dir: String,
    data_error: Option<String>,
    settings_warning: Option<String>,
    backup_folder: String,
    backup_root: String,
}

#[tauri::command]
fn app_info(state: State<AppState>) -> AppInfo {
    info(&state)
}

fn info(state: &AppState) -> AppInfo {
    // Take each lock in its own statement: a guard inside the struct literal would still be
    // held when backup_root() locks the settings again, and the app would freeze.
    let settings_warning = state.settings_warning.lock().unwrap().take();
    let backup_folder = state.settings.lock().unwrap().backup_folder.clone();
    let backup_root = state.backup_root().to_string_lossy().into();
    AppInfo {
        version: VERSION.into(),
        os: std::env::consts::OS.into(),
        os_version: applog::os_version(),
        log_path: applog::path(&state.data).to_string_lossy().into(),
        data_dir: state.data.to_string_lossy().into(),
        data_error: state.data_error.clone(),
        settings_warning,
        backup_folder,
        backup_root,
    }
}

#[tauri::command]
fn set_backup_folder(state: State<AppState>, folder: String) -> R<String> {
    state.ready()?;
    let mut s = state.settings.lock().unwrap();
    let mut next = s.clone();
    // Backups already in the old folder stay listed.
    next.remember(s.backup_root(&state.data));
    next.backup_folder = folder;
    appdata::save_settings(&state.data, &next)?;
    log::info!(
        "Backup folder: {} -> {}",
        s.backup_root(&state.data).display(),
        next.backup_root(&state.data).display()
    );
    *s = next;
    Ok(s.backup_root(&state.data).to_string_lossy().into())
}

#[tauri::command]
fn keep_rules(state: State<AppState>) -> appdata::KeepRules {
    state.settings.lock().unwrap().keep_rules.clone()
}

#[tauri::command]
fn set_keep_rules(state: State<AppState>, rules: appdata::KeepRules) -> R<()> {
    state.ready()?;
    let mut s = state.settings.lock().unwrap();
    let mut next = s.clone();
    next.keep_rules = rules;
    appdata::save_settings(&state.data, &next)?;
    log::info!("Setting: keep rules = {:?}", next.keep_rules);
    *s = next;
    Ok(())
}

/// Versions the keep-rules would remove, for one device or (no udid) all. Nothing is removed.
#[tauri::command]
async fn tidy_preview(state: State<'_, AppState>, udid: Option<String>) -> R<Vec<backup::BackupEntry>> {
    let roots = state.backup_roots();
    let rules = state.settings.lock().unwrap().keep_rules.clone();
    blocking(move || Ok(backup::tidy_preview(&roots, udid.as_deref(), &rules))).await
}

/// Moves to the Trash the chosen versions that the keep-rules still say can go. Anything else
/// passed in is left alone, so a stale list in the window can never remove a version to keep.
#[tauri::command]
async fn tidy_versions(app: AppHandle, state: State<'_, AppState>, paths: Vec<String>, op_id: String) -> R<String> {
    let roots = state.backup_roots();
    let rules = state.settings.lock().unwrap().keep_rules.clone();
    with_progress(app, &state, &op_id, move |t, p| {
        let allowed: std::collections::HashSet<String> =
            backup::tidy_preview(&roots, None, &rules).into_iter().map(|b| b.path).collect();
        let picked: Vec<&String> = paths.iter().filter(|x| allowed.contains(*x)).collect();
        let total = picked.len() as u64;
        let mut done = 0u64;
        for path in picked {
            if t.is_cancelled() {
                break;
            }
            p(done, total, "Moving old versions to the Trash…");
            backup::delete(Path::new(path), &roots)?;
            log::info!("Keep rules: moved {path} to the Trash");
            done += 1;
        }
        Ok(format!(
            "Moved {} to the {}.",
            plural(done as usize, "old version"),
            if cfg!(windows) { "Recycle Bin" } else { "Trash" }
        ))
    })
    .await
}

#[derive(Serialize)]
struct DeviceFolder {
    path: String,
    /// True when this device has its own folder rather than the main one.
    custom: bool,
}

#[tauri::command]
fn device_backup_folder(state: State<AppState>, udid: String) -> DeviceFolder {
    let s = state.settings.lock().unwrap();
    DeviceFolder {
        path: s.root_for(&state.data, &udid).to_string_lossy().into(),
        custom: s.device_folders.contains_key(&udid.to_uppercase()),
    }
}

/// Sets the folder for one device's backups. An empty folder means the main backup folder.
#[tauri::command]
fn set_device_backup_folder(
    state: State<AppState>,
    udid: String,
    folder: String,
) -> R<DeviceFolder> {
    state.ready()?;
    if !folder.trim().is_empty() {
        std::fs::create_dir_all(&folder).map_err(|e| format!("Could not use {folder}: {e}"))?;
        appdata::check_writable(Path::new(&folder))?;
    }
    let mut s = state.settings.lock().unwrap();
    let mut next = s.clone();
    let key = udid.to_uppercase();
    next.remember(s.root_for(&state.data, &udid));
    if folder.trim().is_empty() {
        next.device_folders.remove(&key);
    } else {
        next.device_folders.insert(key.clone(), folder);
    }
    appdata::save_settings(&state.data, &next)?;
    *s = next;
    Ok(DeviceFolder {
        path: s.root_for(&state.data, &udid).to_string_lossy().into(),
        custom: s.device_folders.contains_key(&key),
    })
}

#[tauri::command]
fn cancel_op(state: State<AppState>, op_id: String) {
    state.ops.cancel(&op_id);
}

#[tauri::command]
fn write_text_file(path: String, text: String) -> R<()> {
    std::fs::write(&path, text).map_err(|e| format!("Could not save the file: {e}"))
}

// ---------- Devices ----------

#[tauri::command]
async fn list_devices() -> R<Vec<device::DeviceSummary>> {
    device::list_devices().await
}

/// Reads the Overview page. Sends an "overview-step" event with what is being read now.
#[tauri::command]
async fn device_overview(app: AppHandle, state: State<'_, AppState>, udid: String) -> R<device::Overview> {
    let step = |message: &str| {
        let _ = app.emit(
            "overview-step",
            serde_json::json!({ "udid": udid, "message": message }),
        );
    };
    let o = device::overview(&udid, step).await?;
    // Battery health over time, kept in the data folder (one reading per day).
    if state.ready().is_ok() {
        history::record(&state.data, &udid, &o.battery);
    }
    Ok(o)
}

#[tauri::command]
async fn wifi_sync(udid: String) -> R<bool> {
    device::wifi_sync(&udid).await
}

#[tauri::command]
async fn set_wifi_sync(udid: String, on: bool) -> R<()> {
    device::set_wifi_sync(&udid, on).await
}

#[tauri::command]
fn battery_history(state: State<AppState>, udid: String) -> Vec<history::Entry> {
    history::read(&state.data, &udid)
}

#[tauri::command]
async fn pair_device(state: State<'_, AppState>, udid: String, op_id: String) -> R<()> {
    let token = state.ops.start(&op_id);
    let r = device::pair(&udid, token).await;
    state.ops.finish(&op_id);
    r
}

#[tauri::command]
async fn unpair_device(udid: String) -> R<()> {
    device::unpair(&udid).await
}

#[tauri::command]
async fn rename_device(udid: String, name: String) -> R<()> {
    device::rename(&udid, &name).await
}

#[tauri::command]
async fn device_power(udid: String, action: String) -> R<()> {
    device::power(&udid, &action).await
}

// ---------- Files ----------

#[tauri::command]
async fn list_dir(udid: String, scope: String, path: String) -> R<Vec<files::Entry>> {
    let mut ac = files::open(&udid, &scope).await?;
    files::list(&mut ac, &path).await
}

fn summary(verb: &str, files: u64, bytes: u64) -> String {
    format!(
        "{verb} {files} file{} ({}).",
        if files == 1 { "" } else { "s" },
        human(bytes)
    )
}

fn human(b: u64) -> String {
    let units = ["bytes", "KB", "MB", "GB", "TB"];
    let mut v = b as f64;
    let mut i = 0;
    while v >= 1000.0 && i < units.len() - 1 {
        v /= 1000.0;
        i += 1;
    }
    if i == 0 {
        format!("{b} bytes")
    } else {
        format!("{v:.1} {}", units[i])
    }
}

#[tauri::command]
async fn download_items(
    app: AppHandle,
    state: State<'_, AppState>,
    udid: String,
    scope: String,
    paths: Vec<String>,
    dest: String,
    op_id: String,
) -> R<String> {
    let token = state.ops.start(&op_id);
    let rep = Reporter::new(&app, &op_id);
    let r = async {
        let mut ac = files::open(&udid, &scope).await?;
        let mut c = Copy {
            rep: &rep,
            cancel: &token,
            done: 0,
            total: 0,
            files: 0,
        };
        files::download(&mut ac, &paths, Path::new(&dest), &mut c).await?;
        Ok(summary("Copied", c.files, c.done))
    }
    .await;
    state.ops.finish(&op_id);
    r
}

#[tauri::command]
async fn upload_items(
    app: AppHandle,
    state: State<'_, AppState>,
    udid: String,
    scope: String,
    locals: Vec<String>,
    dest: String,
    op_id: String,
) -> R<String> {
    if files::is_protected(&scope, &dest) {
        return Err(
            "Photos and videos cannot be added here. iDeviceX does not change the Photos library."
                .into(),
        );
    }
    let token = state.ops.start(&op_id);
    let rep = Reporter::new(&app, &op_id);
    let r = async {
        let mut ac = files::open(&udid, &scope).await?;
        let mut c = Copy {
            rep: &rep,
            cancel: &token,
            done: 0,
            total: 0,
            files: 0,
        };
        let locals: Vec<PathBuf> = locals.iter().map(PathBuf::from).collect();
        files::upload(&mut ac, &locals, &dest, &mut c).await?;
        Ok(summary("Copied", c.files, c.done))
    }
    .await;
    state.ops.finish(&op_id);
    r
}

#[tauri::command]
async fn make_folder(udid: String, scope: String, dir: String, name: String) -> R<String> {
    let mut ac = files::open(&udid, &scope).await?;
    files::mkdir(&mut ac, &scope, &dir, &name).await
}

#[tauri::command]
async fn rename_item(
    state: State<'_, AppState>,
    udid: String,
    scope: String,
    path: String,
    new_name: String,
) -> R<String> {
    let mut ac = files::open(&udid, &scope).await?;
    let to = files::rename(&mut ac, &scope, &path, &new_name).await?;
    state.set_undo(Some(UndoEntry::Rename {
        udid,
        scope,
        from: path,
        to: to.clone(),
    }));
    Ok(to)
}

#[tauri::command]
async fn delete_items(
    app: AppHandle,
    state: State<'_, AppState>,
    udid: String,
    scope: String,
    paths: Vec<String>,
    op_id: String,
) -> R<String> {
    state.ready()?;
    let token = state.ops.start(&op_id);
    let rep = Reporter::new(&app, &op_id);
    let stash = state.data.join("Undo").join(
        chrono::Local::now()
            .format("%Y-%m-%d %H.%M.%S%.3f")
            .to_string(),
    );
    let r = async {
        let mut ac = files::open(&udid, &scope).await?;
        let mut c = Copy {
            rep: &rep,
            cancel: &token,
            done: 0,
            total: 0,
            files: 0,
        };
        let items = files::delete(&mut ac, &scope, &paths, &stash, &mut c).await?;
        let n = items.len();
        state.set_undo(Some(UndoEntry::Delete {
            udid: udid.clone(),
            scope: scope.clone(),
            items,
            stash: stash.clone(),
        }));
        Ok(format!(
            "Deleted {n} item{}. Select Undo to put {} back.",
            if n == 1 { "" } else { "s" },
            if n == 1 { "it" } else { "them" }
        ))
    }
    .await;
    if r.is_err() {
        // Nothing was deleted if saving the copies failed, so the partial copies are not needed.
        let _ = std::fs::remove_dir_all(&stash);
    }
    state.ops.finish(&op_id);
    r
}

#[tauri::command]
fn undo_info(state: State<AppState>) -> Option<String> {
    state.undo.lock().unwrap().as_ref().map(|u| u.describe())
}

#[tauri::command]
async fn undo_last(app: AppHandle, state: State<'_, AppState>, op_id: String) -> R<String> {
    let Some(entry) = state.undo.lock().unwrap().clone() else {
        return Err("There is nothing to undo.".into());
    };
    let token = state.ops.start(&op_id);
    let rep = Reporter::new(&app, &op_id);
    let r = async {
        match &entry {
            UndoEntry::Rename { udid, scope, from, to } => {
                let mut ac = files::open(udid, scope).await?;
                let name = from.rsplit('/').next().unwrap_or(from);
                files::rename(&mut ac, scope, to, name).await?;
                Ok(format!("Undid {}.", entry.describe().to_lowercase()))
            }
            UndoEntry::Delete { udid, scope, items, .. } => {
                let mut ac = files::open(udid, scope).await?;
                let mut c = Copy { rep: &rep, cancel: &token, done: 0, total: 0, files: 0 };
                let skipped = files::undo_delete(&mut ac, items, &mut c).await?;
                if skipped.is_empty() {
                    Ok("Deleted items are back in their place.".to_string())
                } else {
                    Ok(format!("Put back the deleted items, except: {}. An item with the same name is there now.", skipped.join(", ")))
                }
            }
        }
    }
    .await;
    state.ops.finish(&op_id);
    if r.is_ok() {
        // The saved copies go to the Trash, so nothing is lost for good.
        state.set_undo(None);
    }
    r
}

// ---------- Apps ----------

#[tauri::command]
async fn list_apps(udid: String) -> R<Vec<apps::App>> {
    apps::list(&udid).await
}

#[tauri::command]
async fn app_icons(udid: String, ids: Vec<String>) -> R<Vec<(String, Option<String>)>> {
    apps::icons(&udid, &ids).await
}

#[tauri::command]
async fn install_app(
    app: AppHandle,
    state: State<'_, AppState>,
    udid: String,
    path: String,
    op_id: String,
) -> R<String> {
    let token = state.ops.start(&op_id);
    let rep = Reporter::new(&app, &op_id);
    let r = apps::install(&udid, Path::new(&path), &rep, &token).await;
    state.ops.finish(&op_id);
    r.map(|_| "App installed.".to_string())
}

#[tauri::command]
async fn uninstall_app(udid: String, bundle_id: String) -> R<()> {
    apps::uninstall(&udid, &bundle_id).await
}

/// Copies a backup to a folder of the user's choice, as a folder or a .zip file.
#[tauri::command]
async fn backup_export_copy(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    dest: String,
    zip: bool,
    op_id: String,
) -> R<String> {
    let roots = state.backup_roots();
    let token = state.ops.start(&op_id);
    let t = token.clone();
    let op = op_id.clone();
    let r = tokio::task::spawn_blocking(move || {
        let entry = backup::known(Path::new(&path), &roots)?;
        let rep = Reporter::new(&app, &op);
        backup::export(&entry, Path::new(&dest), zip, &t, &|done, total, name| {
            rep.report(done, total, true, format!("Copying {name}"))
        })
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|r| r);
    state.ops.finish(&op_id);
    let (out, files) = r?;
    Ok(format!(
        "Exported {files} file{} to {}.",
        if files == 1 { "" } else { "s" },
        out.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default()
    ))
}

// ---------- Photos ----------

#[tauri::command]
async fn photo_albums(udid: String) -> R<Vec<files::Album>> {
    let mut ac = files::open(&udid, "media").await?;
    files::albums(&mut ac).await
}

#[tauri::command]
fn heic_support() -> heic::Support {
    heic::support()
}

/// Copies photos to the computer. With `convert` set to "jpeg" or "png", HEIC photos are
/// converted after copying; any that cannot be converted are kept as HEIC.
#[tauri::command]
async fn export_photos(
    app: AppHandle,
    state: State<'_, AppState>,
    udid: String,
    paths: Vec<String>,
    dest: String,
    convert: Option<String>,
    op_id: String,
) -> R<String> {
    let token = state.ops.start(&op_id);
    let rep = Reporter::new(&app, &op_id);
    let r = async {
        let mut ac = files::open(&udid, "media").await?;
        let mut c = Copy {
            rep: &rep,
            cancel: &token,
            done: 0,
            total: 0,
            files: 0,
        };
        let tops = files::download(&mut ac, &paths, Path::new(&dest), &mut c).await?;
        let mut msg = summary("Copied", c.files, c.done);
        if let Some(fmt) = convert.filter(|f| f == "jpeg" || f == "png") {
            let png = fmt == "png";
            let t = token.clone();
            let app2 = app.clone();
            let op = op_id.clone();
            let (done, kept) = tokio::task::spawn_blocking(move || {
                let rep = Reporter::new(&app2, &op);
                heic::convert_exported(&tops, png, &t, &|n, total| {
                    rep.report(
                        n,
                        total,
                        false,
                        format!("Converting {n} of {total} HEIC photos"),
                    )
                })
            })
            .await
            .map_err(|e| e.to_string())?;
            let kind = if png { "PNG" } else { "JPEG" };
            if done > 0 {
                msg.push_str(&format!(
                    " Converted {done} HEIC photo{} to {kind}.",
                    if done == 1 { "" } else { "s" }
                ));
            }
            if kept > 0 {
                msg.push_str(&format!(
                    " {kept} could not be converted and {} kept as HEIC.",
                    if kept == 1 { "was" } else { "were" }
                ));
            }
        }
        Ok(msg)
    }
    .await;
    state.ops.finish(&op_id);
    r
}

#[tauri::command]
async fn list_photos(app: AppHandle, udid: String, op_id: String) -> R<Vec<files::Photo>> {
    let rep = Reporter::new(&app, &op_id);
    let mut ac = files::open(&udid, "media").await?;
    files::list_photos(&mut ac, &rep).await
}

#[tauri::command]
async fn photo_thumbnails(udid: String, paths: Vec<String>) -> R<Vec<(String, Option<String>)>> {
    let mut ac = files::open(&udid, "media").await?;
    Ok(files::thumbnails(&mut ac, &paths).await)
}

// ---------- Backups ----------

#[tauri::command]
async fn list_backups(state: State<'_, AppState>) -> R<backup::BackupList> {
    let roots = state.backup_roots();
    tokio::task::spawn_blocking(move || backup::list(&roots))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn backup_size(path: String) -> R<u64> {
    tokio::task::spawn_blocking(move || backup::folder_size(Path::new(&path)))
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
async fn start_backup(
    app: AppHandle,
    state: State<'_, AppState>,
    udid: String,
    op_id: String,
) -> R<String> {
    state.ready()?;
    let token = state.ops.start(&op_id);
    let rep = Reporter::new(&app, &op_id);
    let root = state.root_for(&udid);
    let r = backup::run_backup(&udid, &root, &rep, &token).await;
    // Check the new backup straight away when it can be read without asking: not encrypted, or
    // its password is saved. A failed check never fails the backup; it is reported with it.
    let r = match r {
        Ok(done) => {
            let dir = root.join(&udid);
            let rep2 = rep.clone();
            let t = token.clone();
            let u = udid.clone();
            let check = tokio::task::spawn_blocking(move || -> Option<String> {
                let s = match backupread::Session::open(&dir, None) {
                    Ok(s) => s,
                    Err(e) if e == backupread::PASSWORD_NEEDED => {
                        backupread::Session::open(&dir, Some(&secrets::get(&u)?)).ok()?
                    }
                    Err(e) => return Some(format!("The backup could not be checked: {e}")),
                };
                rep2.force(0, 0, false, "Checking the backup…");
                verify::verify(&s, &t, &|d, n, m| rep2.report(d, n, false, m.to_string()))
                    .map(|r| r.summary())
                    .ok()
            })
            .await
            .ok()
            .flatten();
            Ok(match check {
                Some(c) => format!("{done} {c}"),
                None => done,
            })
        }
        e => e,
    };
    state.ops.finish(&op_id);
    r
}

/// Free space for the next backup of a device and about how much it may need.
/// `device_used` is the data in use on the device, from its Overview.
#[tauri::command]
async fn backup_space(state: State<'_, AppState>, udid: String, device_used: Option<u64>) -> R<backup::Space> {
    let root = state.root_for(&udid);
    blocking(move || Ok(backup::space_for(&root, &udid, device_used))).await
}

/// Checks a backup: every listed file is there, the right size, and (encrypted) decrypts.
/// With no password typed, a saved one is used. Reads only.
#[tauri::command]
async fn verify_backup(
    app: AppHandle,
    state: State<'_, AppState>,
    path: String,
    password: Option<String>,
    op_id: String,
) -> R<String> {
    let roots = state.backup_roots();
    let p = PathBuf::from(&path);
    with_progress(app, &state, &op_id, move |t, prog| {
        let entry = backup::known(&p, &roots)?;
        let typed = password.filter(|x| !x.is_empty());
        prog(0, 0, "Opening the backup…");
        let s = match (typed, entry.encrypted == Some(true)) {
            (Some(pw), _) => backupread::Session::open(&p, Some(&pw))?,
            (None, true) => match secrets::get(&entry.udid) {
                Some(saved) => backupread::Session::open(&p, Some(&saved))?,
                None => return Err(backupread::PASSWORD_NEEDED.into()),
            },
            (None, false) => backupread::Session::open(&p, None)?,
        };
        Ok(verify::verify(&s, t, prog)?.summary())
    })
    .await
}

#[tauri::command]
async fn set_backup_encryption(
    app: AppHandle,
    state: State<'_, AppState>,
    udid: String,
    old_password: Option<String>,
    new_password: Option<String>,
    remember: bool,
    op_id: String,
) -> R<String> {
    state.ready()?;
    let rep = Reporter::new(&app, &op_id);
    // An empty old password means "use the saved one", if there is one.
    let old = old_password
        .filter(|p| !p.is_empty())
        .or_else(|| secrets::get(&udid));
    let turning_on = old.is_none();
    backup::set_encryption(
        &udid,
        &state.root_for(&udid),
        old,
        new_password.clone(),
        &rep,
    )
    .await?;
    let mut msg = match (turning_on, &new_password) {
        (true, _) => "Backup encryption is on.".to_string(),
        (false, Some(_)) => "The backup password is changed. Later backups use the new password; earlier ones keep the password they were made with.".to_string(),
        (false, None) => "Backup encryption is off.".to_string(),
    };
    // The saved password must match the device's current one, or be gone.
    let saved = match &new_password {
        Some(p) if remember => secrets::save(&udid, p).map(|_| true),
        _ => secrets::forget(&udid).map(|_| false),
    };
    match saved {
        Ok(true) => msg.push_str(&format!(
            " The password is saved in {}.",
            secrets::store_name()
        )),
        Ok(false) => {}
        Err(e) => msg.push_str(&format!(" {e}")),
    }
    Ok(msg)
}

#[tauri::command]
fn saved_password(udid: String) -> bool {
    secrets::get(&udid).is_some()
}

#[tauri::command]
fn forget_password(udid: String) -> R<()> {
    secrets::forget(&udid)
}

#[tauri::command]
fn password_store_name() -> String {
    secrets::store_name().into()
}

#[tauri::command]
async fn restore_backup(
    app: AppHandle,
    state: State<'_, AppState>,
    udid: String,
    path: String,
    password: Option<String>,
    op_id: String,
) -> R<String> {
    state.ready()?;
    let token = state.ops.start(&op_id);
    let rep = Reporter::new(&app, &op_id);
    let work = state.data.join("RestoreTemp");
    let roots = state.backup_roots();
    // With no password typed, use the one saved for the device the backup came from.
    let password = match password.filter(|p| !p.is_empty()) {
        Some(p) => Some(p),
        None => backup::known(Path::new(&path), &roots)
            .ok()
            .and_then(|b| secrets::get(&b.udid)),
    };
    let r = backup::restore(
        &udid,
        Path::new(&path),
        &roots,
        &work,
        password,
        &rep,
        &token,
    )
    .await;
    state.ops.finish(&op_id);
    r
}

#[tauri::command]
async fn delete_backup(state: State<'_, AppState>, path: String) -> R<()> {
    let roots = state.backup_roots();
    tokio::task::spawn_blocking(move || backup::delete(Path::new(&path), &roots))
        .await
        .map_err(|e| e.to_string())?
}

// ---------- Reading backups ----------

/// Opens a backup for browsing. Encrypted backups need their password; unlocking takes a few seconds.
#[tauri::command]
async fn backup_open(
    state: State<'_, AppState>,
    path: String,
    password: Option<String>,
    remember: bool,
) -> R<backupread::OpenInfo> {
    let roots = state.backup_roots();
    let p = PathBuf::from(&path);
    let session = tokio::task::spawn_blocking(move || {
        let entry = backup::known(&p, &roots)?;
        let typed = password.filter(|p| !p.is_empty());
        if typed.is_none()
            && entry.encrypted == Some(true)
            && let Some(saved) = secrets::get(&entry.udid)
        {
            return match backupread::Session::open(&p, Some(&saved)) {
                Err(e) if e == backupread::WRONG_PASSWORD => Err(format!(
                    "{} The password saved in {} did not work.",
                    backupread::PASSWORD_NEEDED,
                    secrets::store_name()
                )),
                other => other,
            };
        }
        let s = backupread::Session::open(&p, typed.as_deref())?;
        if remember && let Some(pw) = &typed {
            // Unlocking worked, so the password is right. Failing to save it is not fatal.
            let _ = secrets::save(&entry.udid, pw);
        }
        Ok(s)
    })
    .await
    .map_err(|e| e.to_string())??;
    let info = backupread::OpenInfo {
        id: uuid::Uuid::new_v4().to_string(),
        device_name: session.device_name.clone(),
        encrypted: session.encrypted,
        files: session.file_count(),
    };
    state
        .open_backups
        .lock()
        .unwrap()
        .insert(info.id.clone(), Arc::new(session));
    Ok(info)
}

/// Closes a backup and forgets its keys.
#[tauri::command]
fn backup_close(state: State<AppState>, id: String) {
    state.open_backups.lock().unwrap().remove(&id);
}

fn open_backup(state: &AppState, id: &str) -> R<Arc<backupread::Session>> {
    state
        .open_backups
        .lock()
        .unwrap()
        .get(id)
        .cloned()
        .ok_or_else(|| "This backup is no longer open. Open it again.".into())
}

#[tauri::command]
async fn backup_list(
    state: State<'_, AppState>,
    id: String,
    domain: String,
    dir: String,
) -> R<Vec<backupread::BEntry>> {
    let s = open_backup(&state, &id)?;
    tokio::task::spawn_blocking(move || s.list(&domain, &dir))
        .await
        .map_err(|e| e.to_string())?
}

/// Copies files out of a backup to a folder on the computer. Items are (domain, path) pairs.
#[tauri::command]
async fn backup_export(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    items: Vec<(String, String)>,
    dest: String,
    op_id: String,
) -> R<String> {
    let s = open_backup(&state, &id)?;
    let token = state.ops.start(&op_id);
    let t = token.clone();
    let op = op_id.clone();
    let r = tokio::task::spawn_blocking(move || {
        let rep = Reporter::new(&app, &op);
        s.export(&items, Path::new(&dest), &t, &|done, total, name| {
            rep.report(done, total, true, name.to_string())
        })
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|r| r);
    state.ops.finish(&op_id);
    let (files, bytes, missing) = r?;
    let mut msg = summary("Copied", files, bytes);
    if missing > 0 {
        let (n, verb) = if missing == 1 {
            ("file", "was")
        } else {
            ("files", "were")
        };
        msg.push_str(&format!(
            " {missing} {n} listed in the backup {verb} not in its folder and {verb} skipped."
        ));
    }
    Ok(msg)
}

// ---------- Data inside backups ----------

#[derive(Serialize)]
struct BackupContents {
    messages: bool,
    whatsapp: bool,
    whatsapp_business: bool,
    contacts: bool,
    calendars: bool,
    notes: bool,
    calls: bool,
    voicemail: bool,
    memos: bool,
    safari: bool,
    photos: bool,
    reminders: bool,
    health: bool,
}

/// Which data views a backup can show.
#[tauri::command]
async fn backup_contents(state: State<'_, AppState>, id: String) -> R<BackupContents> {
    let s = open_backup(&state, &id)?;
    tokio::task::spawn_blocking(move || BackupContents {
        messages: backupdata::has_messages(&s),
        whatsapp: whatsapp::has_whatsapp(&s, false),
        whatsapp_business: whatsapp::has_whatsapp(&s, true),
        contacts: backupdata::has_contacts(&s),
        calendars: records::has_calendars(&s),
        notes: notes::has_notes(&s),
        calls: records::has_calls(&s),
        voicemail: records::has_voicemail(&s),
        memos: records::has_memos(&s),
        safari: records::has_safari(&s),
        photos: backupphotos::has_photos(&s),
        reminders: reminders::has_reminders(&s),
        health: health::has_health(&s),
    })
    .await
    .map_err(|e| e.to_string())
}

/// Runs blocking work on a backup off the main thread.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> R<T> + Send + 'static) -> R<T> {
    tokio::task::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

/// Runs a long export with progress events and Cancel.
async fn with_progress<T: Send + 'static>(
    app: AppHandle,
    state: &AppState,
    op_id: &str,
    f: impl FnOnce(&CancellationToken, &dyn Fn(u64, u64, &str)) -> R<T> + Send + 'static,
) -> R<T> {
    let token = state.ops.start(op_id);
    let op = op_id.to_string();
    let r = tokio::task::spawn_blocking(move || {
        let rep = Reporter::new(&app, &op);
        f(&token, &|done, total, name| rep.report(done, total, false, name.to_string()))
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|r| r);
    state.ops.finish(op_id);
    r
}

fn plural(n: usize, w: &str) -> String {
    format!("{n} {w}{}", if n == 1 { "" } else { "s" })
}

fn save_text(path: &str, body: String) -> R<()> {
    std::fs::write(path, body).map_err(|e| format!("Could not save {path}: {e}"))
}

fn folder_name(p: &Path) -> String {
    p.file_name().map(|n| n.to_string_lossy().to_string()).unwrap_or_default()
}

#[tauri::command]
async fn backup_calendars(state: State<'_, AppState>, id: String) -> R<records::Calendars> {
    let s = open_backup(&state, &id)?;
    blocking(move || records::calendars(&s)).await
}

/// Saves events as one iCal (.ics) or CSV file. `calendars` empty means all calendars.
#[tauri::command]
async fn backup_save_calendars(
    state: State<'_, AppState>,
    id: String,
    path: String,
    format: String,
    calendars: Vec<i64>,
) -> R<String> {
    let s = open_backup(&state, &id)?;
    blocking(move || {
        let all = records::calendars(&s)?;
        let ev = records::pick_events(&all, &calendars, records::Range::all());
        let name = match calendars.as_slice() {
            [one] => all.calendars.iter().find(|c| c.id == *one).map(|c| c.title.clone()).unwrap_or_default(),
            _ => format!("Calendars - {}", s.device_name),
        };
        save_text(&path, if format == "csv" { records::events_csv(&ev) } else { records::ics(&ev, &name) })?;
        Ok(format!("Saved {}.", plural(ev.len(), "event")))
    })
    .await
}

#[tauri::command]
async fn backup_calls(state: State<'_, AppState>, id: String) -> R<Vec<records::Call>> {
    let s = open_backup(&state, &id)?;
    blocking(move || records::calls(&s, &backupdata::name_book(&s))).await
}

#[tauri::command]
async fn backup_save_calls(state: State<'_, AppState>, id: String, path: String) -> R<String> {
    let s = open_backup(&state, &id)?;
    blocking(move || {
        let calls = records::calls(&s, &backupdata::name_book(&s))?;
        let refs: Vec<&records::Call> = calls.iter().collect();
        save_text(&path, records::calls_csv(&refs))?;
        Ok(format!("Saved {}.", plural(calls.len(), "call")))
    })
    .await
}

fn recordings(s: &backupread::Session, kind: &str) -> R<Vec<records::Recording>> {
    if kind == "voicemail" {
        records::voicemail(s, &backupdata::name_book(s))
    } else {
        records::memos(s)
    }
}

/// Voicemail ("voicemail") or voice memos ("memos").
#[tauri::command]
async fn backup_recordings(state: State<'_, AppState>, id: String, kind: String) -> R<Vec<records::Recording>> {
    let s = open_backup(&state, &id)?;
    blocking(move || recordings(&s, &kind)).await
}

/// Copies the audio of the chosen recordings (all when empty) into a new folder, with a CSV list.
#[tauri::command]
async fn backup_export_recordings(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    kind: String,
    ids: Vec<i64>,
    dest: String,
    op_id: String,
) -> R<String> {
    let s = open_backup(&state, &id)?;
    with_progress(app, &state, &op_id, move |t, p| {
        let all = recordings(&s, &kind)?;
        let picked: Vec<&records::Recording> = all.iter().filter(|r| ids.is_empty() || ids.contains(&r.id)).collect();
        let (saved, missing, root) = records::export_recordings(&s, &picked, kind == "voicemail", Path::new(&dest), t, p)?;
        let mut msg = format!("Saved {} to {}.", plural(saved as usize, "recording"), folder_name(&root));
        if missing > 0 {
            msg.push_str(&format!(" {} had no audio in the backup.", plural(missing as usize, "recording")));
        }
        Ok(msg)
    })
    .await
}

#[tauri::command]
async fn backup_safari(state: State<'_, AppState>, id: String) -> R<records::Safari> {
    let s = open_backup(&state, &id)?;
    blocking(move || records::safari(&s)).await
}

/// Saves Safari "history", "bookmarks" or "reading" (Reading List) as "csv", or bookmarks as "html".
#[tauri::command]
async fn backup_save_safari(
    state: State<'_, AppState>,
    id: String,
    path: String,
    what: String,
    format: String,
) -> R<String> {
    let s = open_backup(&state, &id)?;
    blocking(move || {
        let sf = records::safari(&s)?;
        let (body, n, word) = match what.as_str() {
            "history" => {
                let v: Vec<&records::Visit> = sf.history.iter().collect();
                (records::history_csv(&v), v.len(), "history item")
            }
            _ => {
                let list = if what == "reading" { &sf.reading_list } else { &sf.bookmarks };
                let v: Vec<&records::Bookmark> = list.iter().collect();
                let title = if what == "reading" { "Reading List" } else { "Bookmarks" };
                let body = if format == "html" { records::bookmarks_html(&v, title) } else { records::bookmarks_csv(&v) };
                (body, v.len(), if what == "reading" { "Reading List item" } else { "bookmark" })
            }
        };
        save_text(&path, body)?;
        Ok(format!("Saved {}.", plural(n, word)))
    })
    .await
}

#[tauri::command]
async fn backup_notes(state: State<'_, AppState>, id: String) -> R<Vec<notes::Note>> {
    let s = open_backup(&state, &id)?;
    blocking(move || notes::notes(&s)).await
}

/// Exports the chosen notes (all when empty) as text, HTML and/or PDF into a new folder.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn backup_export_notes(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    ids: Vec<i64>,
    dest: String,
    txt: bool,
    html: bool,
    pdf: bool,
    op_id: String,
) -> R<String> {
    let s = open_backup(&state, &id)?;
    with_progress(app, &state, &op_id, move |t, p| {
        let f = notes::NoteFormats { txt, html, pdf };
        let (n, root) = notes::export_notes(&s, &ids, Path::new(&dest), &f, records::Range::all(), t, p)?;
        Ok(format!("Exported {} to {}.", plural(n as usize, "note"), folder_name(&root)))
    })
    .await
}

#[tauri::command]
async fn backup_photos(state: State<'_, AppState>, id: String) -> R<Vec<files::Photo>> {
    let s = open_backup(&state, &id)?;
    blocking(move || backupphotos::photos(&s)).await
}

#[tauri::command]
async fn backup_photo_albums(state: State<'_, AppState>, id: String) -> R<Vec<files::Album>> {
    let s = open_backup(&state, &id)?;
    blocking(move || backupphotos::albums(&s)).await
}

#[tauri::command]
async fn backup_photo_thumbs(state: State<'_, AppState>, id: String, paths: Vec<String>) -> R<Vec<(String, Option<String>)>> {
    let s = open_backup(&state, &id)?;
    blocking(move || Ok(backupphotos::previews(&s, &paths))).await
}

/// Copies photos out of an open backup, converting HEIC to "jpeg" or "png" if asked.
#[tauri::command]
async fn backup_export_photos(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    paths: Vec<String>,
    dest: String,
    convert: Option<String>,
    op_id: String,
) -> R<String> {
    let s = open_backup(&state, &id)?;
    with_progress(app, &state, &op_id, move |t, p| {
        let (files, bytes, written) = backupphotos::export(&s, &paths, Path::new(&dest), t, p)?;
        let mut msg = summary("Copied", files, bytes);
        if let Some(fmt) = convert.filter(|f| f == "jpeg" || f == "png") {
            let png = fmt == "png";
            let (done, kept) = heic::convert_exported(&written, png, t, &|n, total| {
                p(n, total, &format!("Converting {n} of {total} HEIC photos"))
            });
            if done > 0 {
                msg.push_str(&format!(" Converted {} to {}.", plural(done as usize, "HEIC photo"), if png { "PNG" } else { "JPEG" }));
            }
            if kept > 0 {
                msg.push_str(&format!(" {} could not be converted and stayed HEIC.", plural(kept as usize, "photo")));
            }
        }
        Ok(msg)
    })
    .await
}

/// Opens a known backup for reading: with the typed password, else the saved one.
fn open_known(path: &Path, roots: &[PathBuf], password: Option<&str>) -> R<backupread::Session> {
    let entry = backup::known(path, roots)?;
    let typed = password.filter(|x| !x.is_empty());
    match (typed, entry.encrypted == Some(true)) {
        (Some(pw), _) => backupread::Session::open(path, Some(pw)),
        (None, true) => match secrets::get(&entry.udid) {
            Some(saved) => backupread::Session::open(path, Some(&saved)),
            None => Err(backupread::PASSWORD_NEEDED.into()),
        },
        (None, false) => backupread::Session::open(path, None),
    }
}

/// Compares two backups of a device by their data. One password is tried for both, as
/// versions of a device usually share it; a saved password is used when none is typed.
#[tauri::command]
async fn compare_backups(
    app: AppHandle,
    state: State<'_, AppState>,
    old_path: String,
    new_path: String,
    password: Option<String>,
    op_id: String,
) -> R<Vec<compare::Section>> {
    let roots = state.backup_roots();
    with_progress(app, &state, &op_id, move |t, p| {
        p(0, 0, "Opening the older backup…");
        let old = open_known(Path::new(&old_path), &roots, password.as_deref())?;
        p(0, 0, "Opening the newer backup…");
        let new = open_known(Path::new(&new_path), &roots, password.as_deref())?;
        compare::compare(&old, &new, t, p)
    })
    .await
}

#[tauri::command]
async fn backup_reminders(state: State<'_, AppState>, id: String) -> R<Vec<reminders::Reminder>> {
    let s = open_backup(&state, &id)?;
    blocking(move || reminders::reminders(&s)).await
}

/// Saves reminders (all, or those with the given IDs) as "csv" or "ics".
#[tauri::command]
async fn backup_save_reminders(state: State<'_, AppState>, id: String, path: String, format: String, ids: Vec<String>) -> R<String> {
    let s = open_backup(&state, &id)?;
    blocking(move || {
        let all = reminders::reminders(&s)?;
        let picked: Vec<&reminders::Reminder> = all.iter().filter(|r| ids.is_empty() || ids.contains(&r.id)).collect();
        save_text(&path, if format == "csv" { reminders::csv(&picked) } else { reminders::ics(&picked) })?;
        Ok(format!("Saved {}.", plural(picked.len(), "reminder")))
    })
    .await
}

#[tauri::command]
async fn backup_health(state: State<'_, AppState>, id: String) -> R<Vec<health::Kind>> {
    let s = open_backup(&state, &id)?;
    blocking(move || health::kinds(&s)).await
}

/// One value per day for a kind of Health data, up to the last `limit` days with data.
#[tauri::command]
async fn backup_health_days(state: State<'_, AppState>, id: String, code: i64, limit: usize) -> R<Vec<health::Day>> {
    let s = open_backup(&state, &id)?;
    blocking(move || health::days(&s, code, limit)).await
}

/// Saves Health measurements (all, or one kind) as a CSV file.
#[tauri::command]
async fn backup_save_health(app: AppHandle, state: State<'_, AppState>, id: String, path: String, code: Option<i64>, op_id: String) -> R<String> {
    let s = open_backup(&state, &id)?;
    with_progress(app, &state, &op_id, move |t, p| {
        let n = health::export_csv(&s, code, Path::new(&path), t, p)?;
        Ok(format!("Saved {}.", plural(n as usize, "measurement")))
    })
    .await
}

/// Reads every kind of data an open backup can show and reports how each went.
#[tauri::command]
async fn backup_check(state: State<'_, AppState>, id: String) -> R<Vec<datacheck::Item>> {
    let s = open_backup(&state, &id)?;
    blocking(move || Ok(datacheck::check(&s))).await
}

/// The kinds of data an open backup can put back on a device (partial restore).
#[tauri::command]
async fn backup_restorable(state: State<'_, AppState>, id: String) -> R<Vec<partial::Kind>> {
    let s = open_backup(&state, &id)?;
    blocking(move || Ok(partial::available(&s))).await
}

/// Puts chosen data from an open backup back on a device: backs the device up first, replaces
/// that data in a working copy of the new backup, then restores the copy. `password` is the
/// device's backup password, when its backups are encrypted.
#[tauri::command]
async fn restore_selected(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    udid: String,
    kinds: Vec<partial::Kind>,
    password: Option<String>,
    op_id: String,
) -> R<String> {
    state.ready()?;
    let s = open_backup(&state, &id)?;
    let password = password.filter(|p| !p.is_empty()).or_else(|| secrets::get(&udid));
    let token = state.ops.start(&op_id);
    let rep = Reporter::new(&app, &op_id);
    let work = state.data.join("RestoreTemp");
    let r = partial::restore_selected(&udid, s, kinds, &state.root_for(&udid), &work, password, &rep, &token).await;
    state.ops.finish(&op_id);
    r
}

/// Exports every chosen kind of data into one new folder.
#[tauri::command]
async fn backup_export_all(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    options: exportall::AllOptions,
    dest: String,
    op_id: String,
) -> R<String> {
    let s = open_backup(&state, &id)?;
    with_progress(app, &state, &op_id, move |t, p| {
        let (lines, root) = exportall::export_all(&s, &options, Path::new(&dest), t, p)?;
        Ok(format!("Saved to {}. {}.", folder_name(&root), lines.join(". ")))
    })
    .await
}

#[tauri::command]
async fn backup_contacts(state: State<'_, AppState>, id: String) -> R<Vec<backupdata::Contact>> {
    let s = open_backup(&state, &id)?;
    tokio::task::spawn_blocking(move || backupdata::contacts(&s))
        .await
        .map_err(|e| e.to_string())?
}

/// Saves all contacts as one vCard (.vcf) or CSV file at the path the user chose.
#[tauri::command]
async fn backup_save_contacts(
    state: State<'_, AppState>,
    id: String,
    path: String,
    format: String,
) -> R<String> {
    let s = open_backup(&state, &id)?;
    tokio::task::spawn_blocking(move || {
        let people = backupdata::contacts(&s)?;
        let body = if format == "csv" {
            backupdata::contacts_csv(&people)
        } else {
            backupdata::vcard(&people)
        };
        std::fs::write(&path, body).map_err(|e| format!("Could not save {path}: {e}"))?;
        Ok(format!(
            "Saved {} contact{}.",
            people.len(),
            if people.len() == 1 { "" } else { "s" }
        ))
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn backup_conversations(
    state: State<'_, AppState>,
    id: String,
    source: backupdata::Source,
) -> R<Vec<backupdata::Conversation>> {
    let s = open_backup(&state, &id)?;
    tokio::task::spawn_blocking(move || backupdata::chat_list(&s, source, &backupdata::name_book(&s)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn backup_messages(
    state: State<'_, AppState>,
    id: String,
    source: backupdata::Source,
    chat: i64,
) -> R<Vec<backupdata::Message>> {
    let s = open_backup(&state, &id)?;
    tokio::task::spawn_blocking(move || backupdata::chat_messages(&s, source, chat, &backupdata::name_book(&s)))
        .await
        .map_err(|e| e.to_string())?
}

/// Exports conversations as HTML and/or CSV, with their attachments if asked, into a new folder.
#[allow(clippy::too_many_arguments)]
#[tauri::command]
async fn backup_export_messages(
    app: AppHandle,
    state: State<'_, AppState>,
    id: String,
    source: backupdata::Source,
    chats: Vec<i64>,
    dest: String,
    html: bool,
    csv: bool,
    pdf: bool,
    attachments: bool,
    op_id: String,
) -> R<String> {
    let s = open_backup(&state, &id)?;
    let token = state.ops.start(&op_id);
    let t = token.clone();
    let op = op_id.clone();
    let r = tokio::task::spawn_blocking(move || {
        let rep = Reporter::new(&app, &op);
        let opt = backupdata::ExportOptions {
            html,
            csv,
            pdf,
            attachments,
            range: records::Range::all(),
        };
        backupdata::export_messages(
            &s,
            source,
            &chats,
            Path::new(&dest),
            &opt,
            &t,
            &|done, total, name| rep.report(done, total, false, name.to_string()),
        )
    })
    .await
    .map_err(|e| e.to_string())
    .and_then(|r| r);
    state.ops.finish(&op_id);
    let (convs, msgs, saved, missing, root) = r?;
    let plural = |n: u64, w: &str| format!("{n} {w}{}", if n == 1 { "" } else { "s" });
    let mut msg = format!(
        "Exported {} ({}) to {}.",
        plural(convs, "conversation"),
        plural(msgs, "message"),
        root.file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default()
    );
    if attachments {
        msg.push_str(&format!(" Saved {}.", plural(saved, "attachment")));
        if missing > 0 {
            msg.push_str(&format!(
                " {} not in the backup.",
                plural(missing, "attachment")
            ));
        }
    }
    Ok(msg)
}

// ---------- Tools ----------

#[tauri::command]
fn start_syslog(app: AppHandle, state: State<AppState>, udid: String) {
    let token = CancellationToken::new();
    if let Some(old) = state
        .syslog
        .lock()
        .unwrap()
        .insert(udid.clone(), token.clone())
    {
        old.cancel();
    }
    tauri::async_runtime::spawn(async move {
        if let Err(e) = tools::stream_syslog(app.clone(), udid.clone(), token).await {
            use tauri::Emitter;
            let _ = app.emit("syslog-error", (&udid, e));
        }
    });
}

#[tauri::command]
fn stop_syslog(state: State<AppState>, udid: String) {
    if let Some(t) = state.syslog.lock().unwrap().remove(&udid) {
        t.cancel();
    }
}

#[tauri::command]
async fn export_crash_reports(
    app: AppHandle,
    state: State<'_, AppState>,
    udid: String,
    dest: String,
    op_id: String,
) -> R<String> {
    let token = state.ops.start(&op_id);
    let rep = Reporter::new(&app, &op_id);
    let r = tools::export_crash_reports(&udid, Path::new(&dest), &rep, &token).await;
    state.ops.finish(&op_id);
    let (folder, n) = r?;
    Ok(format!(
        "Copied {n} crash report{} to {}.",
        if n == 1 { "" } else { "s" },
        folder.display()
    ))
}

#[tauri::command]
async fn export_pair_record(udid: String, path: String) -> R<()> {
    device::export_pair_record(&udid, Path::new(&path)).await
}

#[tauri::command]
async fn export_ioregistry(udid: String, path: String) -> R<()> {
    let xml = device::ioregistry_xml(&udid).await?;
    std::fs::write(&path, xml).map_err(|e| format!("Could not save the file: {e}"))
}

// ---------- Help: updates, logs, problems ----------

/// Asks GitHub for the latest release. Only runs when the user selects the version number.
#[tauri::command]
async fn check_for_updates() -> R<update::UpdateInfo> {
    let started = std::time::Instant::now();
    let result = update::check(VERSION).await;
    let took = started.elapsed().as_millis();
    match &result {
        Ok(i) => log::info!(target: "update", "Checked api.github.com in {took} ms: latest {}, {:?}", i.latest, i.case),
        Err(e) => log::warn!(target: "update", "Update check failed after {took} ms: {e}"),
    }
    result
}

/// Opens a release page in the browser. Only GitHub pages of this project are opened.
#[tauri::command]
fn open_release_page(app: AppHandle, url: String) -> R<()> {
    let url = if url.starts_with(&format!("https://github.com/{}/", update::REPOSITORY)) {
        url
    } else {
        update::RELEASES_PAGE.to_string()
    };
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

/// Opens the bug form on GitHub with the version and OS filled in. Nothing is sent until the user submits it.
#[tauri::command]
fn report_problem(app: AppHandle) -> R<()> {
    log::info!(target: "ui", "Report a Problem opened");
    let url = update::report_url(VERSION, &applog::os_version());
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

/// Shows the log file in the file manager. On failure the UI shows the path with Copy Path.
#[tauri::command]
fn view_logs(app: AppHandle, state: State<AppState>) -> R<()> {
    log::logger().flush();
    let path = applog::path(&state.data);
    if !path.exists() {
        return Err(format!("There is no log file at {}.", path.display()));
    }
    if cfg!(target_os = "linux") {
        // Most Linux file managers can't select a file, so open its folder.
        app.opener()
            .open_path(state.data.to_string_lossy(), None::<&str>)
            .map_err(|e| e.to_string())
    } else {
        app.opener().reveal_item_in_dir(&path).map_err(|e| e.to_string())
    }
}

/// A line from the interface: unhandled errors, failed commands and what the user did.
#[tauri::command]
fn log_event(level: String, message: String) {
    match level.as_str() {
        "error" => log::error!(target: "ui", "{message}"),
        "warning" => log::warn!(target: "ui", "{message}"),
        _ => log::info!(target: "ui", "{message}"),
    }
}

// ---------- Start-up ----------

fn make_state() -> AppState {
    let data = appdata::data_dir();
    let data_error = appdata::check_writable(&data).err();
    let loaded = appdata::load_settings(&data);
    // A restore that was stopped can leave its working copy behind.
    let _ = std::fs::remove_dir_all(data.join("RestoreTemp"));
    AppState {
        data,
        data_error,
        settings: Mutex::new(loaded.settings),
        settings_warning: Mutex::new(loaded.warning),
        ops: Ops::default(),
        undo: Mutex::new(None),
        syslog: Mutex::new(HashMap::new()),
        open_backups: Mutex::new(HashMap::new()),
    }
}

/// The app's configuration and bundled web files. Generated once, as the macro can only expand once.
fn context() -> tauri::Context<tauri::Wry> {
    tauri::generate_context!()
}

/// Checks that the build has everything it needs, without showing a window.
/// Prints "iDeviceX vX.Y.Z" as the last line and returns true on success.
pub fn self_test() -> bool {
    use std::io::Write;
    let mut out = std::io::stdout();
    let mut ok = true;
    let mut say = |line: String| {
        let _ = writeln!(out, "{line}");
    };
    let context = context();
    // A debug build gets its pages from the dev server, so only built apps carry them.
    // Release builds also carry the third-party licence notices, made by the release workflow.
    let mut assets = if cfg!(debug_assertions) { vec![] } else { vec!["index.html"] };
    if !cfg!(debug_assertions) && !VERSION.ends_with("-dev") {
        assets.push("THIRD-PARTY-LICENSES.txt");
    }
    for asset in assets {
        if context.assets().get(&asset.into()).is_none() {
            say(format!("Missing bundled file: {asset}"));
            ok = false;
        }
    }
    if update::parse_version("v1.2.3") != Some((1, 2, 3)) {
        say("Version parsing failed".into());
        ok = false;
    }
    let tmp = std::env::temp_dir().join(format!("idevicex-self-test-{}", std::process::id()));
    if let Err(e) = appdata::check_writable(&tmp) {
        say(format!("Data folder check failed: {e}"));
        ok = false;
    }
    let _ = std::fs::remove_dir_all(&tmp);
    if device::model_name("iPhone15,2") != "iPhone 14 Pro" {
        say("Model table failed".into());
        ok = false;
    }
    if ok {
        say(format!("iDeviceX v{VERSION}"));
    }
    ok
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let started = std::time::Instant::now();
    let state = make_state();
    start_log(&state);
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(state)
        .setup(move |app| {
            let state = app.state::<AppState>();
            #[cfg(target_os = "macos")]
            app.set_menu(mac_menu(app.handle())?)?;
            app.on_menu_event(|app, event| {
                let id = event.id().as_ref();
                if ["settings", "view_logs", "report_problem"].contains(&id) {
                    log::info!(target: "menu", "Menu: {id}");
                    let _ = app.emit("menu", id);
                }
            });
            let mut builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title("iDeviceX")
                .inner_size(1180.0, 760.0)
                .min_inner_size(900.0, 600.0);
            if state.data_error.is_none() {
                // Keep the web view's own files in the portable data folder.
                builder = builder.data_directory(state.data.join("WebView"));
            }
            let window = builder.build()?;
            let screens = window.available_monitors().map(|m| m.len()).unwrap_or(0);
            let scale = window.scale_factor().unwrap_or(1.0);
            log::info!(target: "start", "Screens: {screens}, display scale {:.0}%", scale * 100.0);
            device::start_watcher(app.handle().clone());
            log::info!(target: "start", "Window ready in {} ms", started.elapsed().as_millis());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            check_for_updates,
            open_release_page,
            report_problem,
            view_logs,
            log_event,
            set_backup_folder,
            device_backup_folder,
            set_device_backup_folder,
            saved_password,
            forget_password,
            password_store_name,
            backup_export_copy,
            photo_albums,
            heic_support,
            export_photos,
            export_pair_record,
            cancel_op,
            write_text_file,
            list_devices,
            device_overview,
            pair_device,
            unpair_device,
            rename_device,
            device_power,
            list_dir,
            download_items,
            upload_items,
            make_folder,
            rename_item,
            delete_items,
            undo_info,
            undo_last,
            list_apps,
            app_icons,
            install_app,
            uninstall_app,
            list_photos,
            photo_thumbnails,
            list_backups,
            backup_size,
            start_backup,
            set_backup_encryption,
            restore_backup,
            delete_backup,
            start_syslog,
            stop_syslog,
            export_crash_reports,
            export_ioregistry,
            backup_open,
            backup_close,
            backup_list,
            backup_export,
            backup_contents,
            backup_contacts,
            backup_save_contacts,
            backup_conversations,
            backup_messages,
            backup_export_messages,
            backup_calendars,
            backup_save_calendars,
            backup_calls,
            backup_save_calls,
            backup_recordings,
            backup_export_recordings,
            backup_safari,
            backup_save_safari,
            backup_notes,
            backup_export_notes,
            backup_export_all,
            backup_restorable,
            restore_selected,
            verify_backup,
            backup_space,
            keep_rules,
            set_keep_rules,
            tidy_preview,
            tidy_versions,
            backup_check,
            battery_history,
            wifi_sync,
            set_wifi_sync,
            backup_reminders,
            backup_save_reminders,
            backup_health,
            backup_health_days,
            backup_save_health,
            compare_backups,
            backup_photos,
            backup_photo_albums,
            backup_photo_thumbs,
            backup_export_photos,
        ])
        .build(context())
        .expect("error while starting iDeviceX")
        .run(|_, event| {
            if let tauri::RunEvent::Exit = event {
                applog::end();
            }
        });
}

/// Writes the session header: version, build, system and every setting that isn't the default.
fn start_log(state: &AppState) {
    let mut header = vec![
        format!(
            "iDeviceX v{VERSION} ({} build, {})",
            applog::build_kind(VERSION),
            if cfg!(debug_assertions) { "run from source" } else { "built app" }
        ),
        format!("{}, {}", applog::os_version(), std::env::consts::ARCH),
        format!(
            "Tauri {}, web view {}",
            tauri::VERSION,
            tauri::webview_version().unwrap_or_else(|e| format!("unknown ({e})"))
        ),
        format!(
            "Language: {}",
            ["LC_ALL", "LANG"]
                .iter()
                .find_map(|v| std::env::var(v).ok().filter(|x| !x.is_empty()))
                .unwrap_or_else(|| "not set (the interface logs its own)".into())
        ),
        format!("Data folder: {}", state.data.display()),
    ];
    {
        let s = state.settings.lock().unwrap();
        let d = Settings::default();
        if s.backup_folder != d.backup_folder {
            header.push(format!("Setting: backup folder = {}", s.backup_folder));
        }
        for (udid, folder) in &s.device_folders {
            header.push(format!("Setting: backup folder for {udid} = {folder}"));
        }
        if !s.past_folders.is_empty() {
            header.push(format!("Setting: {} earlier backup folders still listed", s.past_folders.len()));
        }
    }
    applog::start(&state.data, header);
    if let Some(e) = &state.data_error {
        log::error!(target: "start", "{e}");
    }
    if let Some(w) = state.settings_warning.lock().unwrap().as_ref() {
        log::warn!(target: "start", "{w}");
    }
}

/// The macOS menu bar: the standard menus, plus Settings… (Cmd+,) and a Help menu with View Logs and Report a Problem…
#[cfg(target_os = "macos")]
fn mac_menu(app: &AppHandle) -> tauri::Result<tauri::menu::Menu<tauri::Wry>> {
    use tauri::menu::{HELP_SUBMENU_ID, Menu, MenuItem, MenuItemKind, PredefinedMenuItem};
    let menu = Menu::default(app)?;
    if let Some(MenuItemKind::Submenu(app_menu)) = menu.items()?.first() {
        app_menu.insert(&PredefinedMenuItem::separator(app)?, 1)?;
        app_menu.insert(&MenuItem::with_id(app, "settings", "Settings…", true, Some("CmdOrCtrl+,"))?, 2)?;
    }
    if let Some(MenuItemKind::Submenu(help)) = menu.get(HELP_SUBMENU_ID) {
        help.append(&MenuItem::with_id(app, "view_logs", "View Logs", true, None::<&str>)?)?;
        help.append(&MenuItem::with_id(app, "report_problem", "Report a Problem…", true, None::<&str>)?)?;
    }
    Ok(menu)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn self_test_passes_from_source() {
        assert!(self_test());
    }

    #[test]
    fn app_info_does_not_lock_settings_twice() {
        // app_info used to freeze the app: it held the settings lock while asking for it again.
        let dir = tempfile::tempdir().unwrap();
        let state = AppState {
            data: dir.path().to_path_buf(),
            data_error: None,
            settings: Mutex::new(Settings::default()),
            settings_warning: Mutex::new(Some("note".into())),
            ops: Ops::default(),
            undo: Mutex::new(None),
            syslog: Mutex::new(HashMap::new()),
            open_backups: Mutex::new(HashMap::new()),
        };
        let (tx, rx) = std::sync::mpsc::channel();
        std::thread::spawn(move || {
            let i = info(&state);
            let _ = tx.send((i.settings_warning, i.backup_root));
        });
        let (warning, root) = rx
            .recv_timeout(std::time::Duration::from_secs(5))
            .expect("info() hung");
        assert_eq!(warning.as_deref(), Some("note"));
        assert!(root.ends_with("Backups"));
    }
}
