// iDeviceX app setup and the commands the UI calls.

mod appdata;
mod apps;
mod backup;
mod backupdata;
mod backupread;
mod device;
mod files;
mod ops;
mod tools;

use appdata::Settings;
use files::{Copy, UndoEntry};
use ops::{Ops, Reporter};
use serde::Serialize;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tauri::{AppHandle, Manager, State, WebviewUrl, WebviewWindowBuilder};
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
    next.backup_folder = folder;
    appdata::save_settings(&state.data, &next)?;
    *s = next;
    Ok(s.backup_root(&state.data).to_string_lossy().into())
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

#[tauri::command]
async fn device_overview(udid: String) -> R<device::Overview> {
    device::overview(&udid).await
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

// ---------- Photos ----------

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
    let root = state.backup_root();
    tokio::task::spawn_blocking(move || backup::list(&root))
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
    let r = backup::run_backup(&udid, &state.backup_root(), &rep, &token).await;
    state.ops.finish(&op_id);
    r
}

#[tauri::command]
async fn set_backup_encryption(
    app: AppHandle,
    state: State<'_, AppState>,
    udid: String,
    old_password: Option<String>,
    new_password: Option<String>,
    op_id: String,
) -> R<()> {
    state.ready()?;
    let rep = Reporter::new(&app, &op_id);
    backup::set_encryption(
        &udid,
        &state.backup_root(),
        old_password,
        new_password,
        &rep,
    )
    .await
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
    let r = backup::restore(
        &udid,
        Path::new(&path),
        &state.backup_root(),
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
    let root = state.backup_root();
    tokio::task::spawn_blocking(move || backup::delete(Path::new(&path), &root))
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
) -> R<backupread::OpenInfo> {
    let root = state.backup_root();
    let p = PathBuf::from(&path);
    let session = tokio::task::spawn_blocking(move || {
        backup::check_known(&p, &root)?;
        backupread::Session::open(&p, password.as_deref())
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
    contacts: bool,
}

/// Which data views a backup can show.
#[tauri::command]
fn backup_contents(state: State<AppState>, id: String) -> R<BackupContents> {
    let s = open_backup(&state, &id)?;
    Ok(BackupContents {
        messages: backupdata::has_messages(&s),
        contacts: backupdata::has_contacts(&s),
    })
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
) -> R<Vec<backupdata::Conversation>> {
    let s = open_backup(&state, &id)?;
    tokio::task::spawn_blocking(move || backupdata::conversations(&s, &backupdata::name_book(&s)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn backup_messages(
    state: State<'_, AppState>,
    id: String,
    chat: i64,
) -> R<Vec<backupdata::Message>> {
    let s = open_backup(&state, &id)?;
    tokio::task::spawn_blocking(move || backupdata::messages(&s, chat, &backupdata::name_book(&s)))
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
    chats: Vec<i64>,
    dest: String,
    html: bool,
    csv: bool,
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
            attachments,
        };
        backupdata::export_messages(
            &s,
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
async fn export_ioregistry(udid: String, path: String) -> R<()> {
    let xml = device::ioregistry_xml(&udid).await?;
    std::fs::write(&path, xml).map_err(|e| format!("Could not save the file: {e}"))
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
    {
        let asset = "index.html";
        if context.assets().get(&asset.into()).is_none() {
            say(format!("Missing bundled file: {asset}"));
            ok = false;
        }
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
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .manage(make_state())
        .setup(|app| {
            let state = app.state::<AppState>();
            let mut builder = WebviewWindowBuilder::new(app, "main", WebviewUrl::default())
                .title("iDeviceX")
                .inner_size(1180.0, 760.0)
                .min_inner_size(900.0, 600.0);
            if state.data_error.is_none() {
                // Keep the web view's own files in the portable data folder.
                builder = builder.data_directory(state.data.join("WebView"));
            }
            builder.build()?;
            device::start_watcher(app.handle().clone());
            Ok(())
        })
        .invoke_handler(tauri::generate_handler![
            app_info,
            set_backup_folder,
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
        ])
        .run(context())
        .expect("error while running iDeviceX");
}

#[cfg(test)]
mod tests {
    use super::*;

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
