// Browses and copies files on the device (media area and app file-sharing folders), with Undo.

use crate::device::{friendly, provider};
use crate::ops::{CANCELLED, Reporter};
use base64::Engine;
use idevice::{
    IdeviceService,
    afc::{AfcClient, opcode::AfcFopenMode},
    house_arrest::HouseArrestClient,
};
use serde::Serialize;
use std::path::{Path, PathBuf};
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio_util::sync::CancellationToken;

const CHUNK: usize = 1024 * 1024;
const PART: &str = ".idevicex-part";

/// "media" for the device's media area, or "app:<bundle id>" for an app's Documents folder.
pub async fn open(udid: &str, scope: &str) -> Result<AfcClient, String> {
    let p = provider(udid).await?;
    match scope.strip_prefix("app:") {
        None => AfcClient::connect(&p).await.map_err(friendly),
        Some(bundle) => HouseArrestClient::connect(&p)
            .await
            .map_err(friendly)?
            .vend_documents(bundle.to_string())
            .await
            .map_err(|_| "This app does not share its files.".to_string()),
    }
}

/// Folders that the Photos library manages. Changing them through file access
/// can damage the library, so iDeviceX only reads them.
pub fn is_protected(scope: &str, path: &str) -> bool {
    if scope != "media" {
        return false;
    }
    let p = path.trim_start_matches('/');
    ["DCIM", "PhotoData", "iTunes_Control", "Purchases"]
        .iter()
        .any(|d| p == *d || p.starts_with(&format!("{d}/")))
}

fn protected_msg() -> String {
    "This folder belongs to the Photos library or Apple Media. iDeviceX does not change it, to keep the library safe.".into()
}

pub fn join(dir: &str, name: &str) -> String {
    if dir.is_empty() || dir == "/" {
        format!("/{name}")
    } else {
        format!("{}/{}", dir.trim_end_matches('/'), name)
    }
}

fn base_name(path: &str) -> String {
    path.trim_end_matches('/')
        .rsplit('/')
        .next()
        .unwrap_or(path)
        .to_string()
}

fn parent(path: &str) -> String {
    match path.trim_end_matches('/').rfind('/') {
        Some(0) | None => "/".into(),
        Some(i) => path[..i].to_string(),
    }
}

#[derive(Serialize, Clone, Debug)]
pub struct Entry {
    pub name: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    /// Milliseconds since 1970, or 0 when unknown.
    pub modified: i64,
}

async fn stat(ac: &mut AfcClient, path: &str) -> Option<Entry> {
    let info = ac.get_file_info(path.to_string()).await.ok()?;
    Some(Entry {
        name: base_name(path),
        path: path.to_string(),
        is_dir: info.st_ifmt == "S_IFDIR",
        size: info.size as u64,
        modified: info.modified.and_utc().timestamp_millis(),
    })
}

pub async fn list(ac: &mut AfcClient, dir: &str) -> Result<Vec<Entry>, String> {
    let names = ac.list_dir(dir.to_string()).await.map_err(friendly)?;
    let mut out = Vec::new();
    for name in names {
        if name == "." || name == ".." || name.ends_with(PART) {
            continue;
        }
        if let Some(e) = stat(ac, &join(dir, &name)).await {
            out.push(e);
        }
    }
    out.sort_by(|a, b| {
        b.is_dir
            .cmp(&a.is_dir)
            .then(a.name.to_lowercase().cmp(&b.name.to_lowercase()))
    });
    Ok(out)
}

/// Every file under `path`, as (device path, relative path, size, is folder).
async fn walk(ac: &mut AfcClient, path: &str) -> Result<Vec<(String, PathBuf, u64, bool)>, String> {
    let top = stat(ac, path)
        .await
        .ok_or_else(|| format!("{path} no longer exists on the device."))?;
    let mut out = vec![(
        path.to_string(),
        PathBuf::from(&top.name),
        top.size,
        top.is_dir,
    )];
    let mut i = 0;
    while i < out.len() {
        let (p, rel, _, is_dir) = out[i].clone();
        if is_dir {
            for e in list(ac, &p).await? {
                out.push((e.path.clone(), rel.join(&e.name), e.size, e.is_dir));
            }
        }
        i += 1;
    }
    Ok(out)
}

/// A free name in a local folder: "name", then "name (2)", "name (3)"…
pub fn unique_local(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (stem, ext) = split_ext(name);
    (2..)
        .map(|i| dir.join(format!("{stem} ({i}){ext}")))
        .find(|p| !p.exists())
        .unwrap()
}

async fn unique_remote(ac: &mut AfcClient, dir: &str, name: &str) -> String {
    let first = join(dir, name);
    if stat(ac, &first).await.is_none() {
        return first;
    }
    let (stem, ext) = split_ext(name);
    for i in 2.. {
        let p = join(dir, &format!("{stem} ({i}){ext}"));
        if stat(ac, &p).await.is_none() {
            return p;
        }
    }
    unreachable!()
}

fn split_ext(name: &str) -> (String, String) {
    match name.rfind('.') {
        Some(i) if i > 0 => (name[..i].to_string(), name[i..].to_string()),
        _ => (name.to_string(), String::new()),
    }
}

/// Running totals shared by one copy operation.
pub struct Copy<'a> {
    pub rep: &'a Reporter,
    pub cancel: &'a CancellationToken,
    pub done: u64,
    pub total: u64,
    pub files: u64,
}

/// Copies one device file to `dest` through a ".part" file, so a stopped copy leaves nothing behind.
async fn pull_file(
    ac: &mut AfcClient,
    remote: &str,
    dest: &Path,
    size: u64,
    c: &mut Copy<'_>,
) -> Result<(), String> {
    let part = PathBuf::from(format!("{}{PART}", dest.display()));
    let result = async {
        let mut out = tokio::fs::File::create(&part)
            .await
            .map_err(|e| e.to_string())?;
        let mut fd = ac
            .open(remote.to_string(), AfcFopenMode::RdOnly)
            .await
            .map_err(friendly)?;
        let mut read = 0u64;
        let name = base_name(remote);
        loop {
            if c.cancel.is_cancelled() {
                return Err(CANCELLED.to_string());
            }
            let chunk = fd.read_n(CHUNK).await.map_err(friendly)?;
            if chunk.is_empty() {
                break;
            }
            out.write_all(&chunk).await.map_err(|e| e.to_string())?;
            read += chunk.len() as u64;
            c.done += chunk.len() as u64;
            c.rep
                .report(c.done, c.total, true, format!("Copying {name}"));
            if read >= size {
                break;
            }
        }
        let _ = fd.close().await;
        out.flush().await.map_err(|e| e.to_string())?;
        drop(out);
        tokio::fs::rename(&part, dest)
            .await
            .map_err(|e| e.to_string())
    }
    .await;
    if result.is_err() {
        let _ = tokio::fs::remove_file(&part).await;
    }
    result
}

/// Copies device files and folders into a local folder. Existing files are never replaced.
pub async fn download(
    ac: &mut AfcClient,
    paths: &[String],
    dest_dir: &Path,
    c: &mut Copy<'_>,
) -> Result<Vec<PathBuf>, String> {
    c.rep.force(0, 0, false, "Counting files…");
    let mut plan = Vec::new();
    for p in paths {
        plan.push(walk(ac, p).await?);
    }
    c.total += plan
        .iter()
        .flatten()
        .filter(|x| !x.3)
        .map(|x| x.2)
        .sum::<u64>();
    std::fs::create_dir_all(dest_dir).map_err(|e| e.to_string())?;
    let mut tops = Vec::new();
    for items in plan {
        // Only the top item can clash with something already in the folder.
        let top = unique_local(dest_dir, &items[0].1.to_string_lossy());
        tops.push(top.clone());
        for (remote, rel, size, is_dir) in items {
            let mut target = top.clone();
            if let Ok(rest) = rel.strip_prefix(rel.components().next().unwrap())
                && !rest.as_os_str().is_empty()
            {
                target = top.join(rest);
            }
            if is_dir {
                std::fs::create_dir_all(&target).map_err(|e| e.to_string())?;
            } else {
                pull_file(ac, &remote, &target, size, c).await?;
                c.files += 1;
            }
        }
    }
    Ok(tops)
}

async fn push_file(
    ac: &mut AfcClient,
    local: &Path,
    remote: &str,
    c: &mut Copy<'_>,
) -> Result<(), String> {
    let part = format!("{remote}{PART}");
    let name = local
        .file_name()
        .map(|n| n.to_string_lossy().to_string())
        .unwrap_or_default();
    let result = async {
        let mut input = tokio::fs::File::open(local)
            .await
            .map_err(|e| e.to_string())?;
        let mut fd = ac
            .open(part.clone(), AfcFopenMode::WrOnly)
            .await
            .map_err(friendly)?;
        let mut buf = vec![0u8; CHUNK];
        loop {
            if c.cancel.is_cancelled() {
                return Err(CANCELLED.to_string());
            }
            let n = input.read(&mut buf).await.map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            fd.write_entire(&buf[..n]).await.map_err(friendly)?;
            c.done += n as u64;
            c.rep
                .report(c.done, c.total, true, format!("Copying {name}"));
        }
        fd.close().await.map_err(friendly)?;
        ac.rename(part.clone(), remote.to_string())
            .await
            .map_err(friendly)
    }
    .await;
    if result.is_err() {
        let _ = ac.remove(part).await;
    }
    result
}

/// Copies local files and folders into a device folder. Existing items are never replaced.
pub async fn upload(
    ac: &mut AfcClient,
    locals: &[PathBuf],
    remote_dir: &str,
    c: &mut Copy<'_>,
) -> Result<Vec<String>, String> {
    c.rep.force(0, 0, false, "Counting files…");
    let mut plan: Vec<Vec<(PathBuf, PathBuf, bool)>> = Vec::new();
    for l in locals {
        let name = PathBuf::from(l.file_name().ok_or("Invalid file name.")?);
        let mut items = vec![(l.clone(), name.clone(), l.is_dir())];
        let mut i = 0;
        while i < items.len() {
            let (p, rel, is_dir) = items[i].clone();
            if is_dir {
                let mut kids: Vec<_> = std::fs::read_dir(&p)
                    .map_err(|e| e.to_string())?
                    .filter_map(|e| e.ok())
                    .collect();
                kids.sort_by_key(|e| e.file_name());
                for k in kids {
                    let kp = k.path();
                    items.push((kp.clone(), rel.join(k.file_name()), kp.is_dir()));
                }
            } else {
                c.total += std::fs::metadata(&p).map(|m| m.len()).unwrap_or(0);
            }
            i += 1;
        }
        plan.push(items);
    }
    let mut tops = Vec::new();
    for items in plan {
        let top_name = items[0].1.to_string_lossy().to_string();
        let top = unique_remote(ac, remote_dir, &top_name).await;
        tops.push(top.clone());
        for (local, rel, is_dir) in items {
            let mut target = top.clone();
            for comp in rel.components().skip(1) {
                target = join(&target, &comp.as_os_str().to_string_lossy());
            }
            if is_dir {
                ac.mk_dir(target.clone()).await.map_err(friendly)?;
            } else {
                push_file(ac, &local, &target, c).await?;
                c.files += 1;
            }
        }
    }
    Ok(tops)
}

// ---------- Changes with Undo ----------

/// The last change that can be undone.
#[derive(Debug, Clone)]
pub enum UndoEntry {
    Rename {
        udid: String,
        scope: String,
        from: String,
        to: String,
    },
    /// Deleted items, each with the saved copy that Undo puts back.
    Delete {
        udid: String,
        scope: String,
        items: Vec<(String, PathBuf)>,
        stash: PathBuf,
    },
}

impl UndoEntry {
    pub fn describe(&self) -> String {
        match self {
            Self::Rename { from, to, .. } => {
                format!("Rename of {} to {}", base_name(from), base_name(to))
            }
            Self::Delete { items, .. } if items.len() == 1 => {
                format!("Delete of {}", base_name(&items[0].0))
            }
            Self::Delete { items, .. } => format!("Delete of {} items", items.len()),
        }
    }
}

pub async fn mkdir(
    ac: &mut AfcClient,
    scope: &str,
    dir: &str,
    name: &str,
) -> Result<String, String> {
    if is_protected(scope, dir) {
        return Err(protected_msg());
    }
    check_name(name)?;
    let path = unique_remote(ac, dir, name.trim()).await;
    ac.mk_dir(path.clone()).await.map_err(friendly)?;
    Ok(path)
}

fn check_name(name: &str) -> Result<(), String> {
    let n = name.trim();
    if n.is_empty() || n == "." || n == ".." || n.contains('/') {
        return Err("Enter a name without \"/\".".into());
    }
    Ok(())
}

pub async fn rename(
    ac: &mut AfcClient,
    scope: &str,
    from: &str,
    new_name: &str,
) -> Result<String, String> {
    if is_protected(scope, from) {
        return Err(protected_msg());
    }
    check_name(new_name)?;
    let to = join(&parent(from), new_name.trim());
    if stat(ac, &to).await.is_some() {
        return Err(format!(
            "An item named {} already exists here.",
            new_name.trim()
        ));
    }
    ac.rename(from.to_string(), to.clone())
        .await
        .map_err(friendly)?;
    Ok(to)
}

/// Saves a copy of each item into `stash`, then deletes it from the device.
pub async fn delete(
    ac: &mut AfcClient,
    scope: &str,
    paths: &[String],
    stash: &Path,
    c: &mut Copy<'_>,
) -> Result<Vec<(String, PathBuf)>, String> {
    if let Some(p) = paths.iter().find(|p| is_protected(scope, p)) {
        let _ = p;
        return Err(protected_msg());
    }
    let mut saved = Vec::new();
    for (i, p) in paths.iter().enumerate() {
        let slot = stash.join(i.to_string());
        let tops = download(ac, std::slice::from_ref(p), &slot, c).await?;
        saved.push((p.clone(), tops[0].clone()));
    }
    // Delete only after every copy is safe on the computer.
    for (p, _) in &saved {
        ac.remove_all(p.clone()).await.map_err(friendly)?;
    }
    Ok(saved)
}

/// Puts deleted items back where they were. An item whose place is taken now is skipped.
pub async fn undo_delete(
    ac: &mut AfcClient,
    items: &[(String, PathBuf)],
    c: &mut Copy<'_>,
) -> Result<Vec<String>, String> {
    let mut skipped = Vec::new();
    for (remote, local) in items {
        if stat(ac, remote).await.is_some() {
            skipped.push(base_name(remote));
            continue;
        }
        let dir = parent(remote);
        let tops = upload(ac, std::slice::from_ref(local), &dir, c).await?;
        // Upload keeps the saved copy's name, which is the original name.
        if tops[0] != *remote {
            ac.rename(tops[0].clone(), remote.clone())
                .await
                .map_err(friendly)?;
        }
    }
    Ok(skipped)
}

// ---------- Photos ----------

#[derive(Serialize, Clone, Debug)]
pub struct Photo {
    pub path: String,
    pub name: String,
    pub size: u64,
    pub modified: i64,
    pub video: bool,
}

pub async fn list_photos(ac: &mut AfcClient, rep: &Reporter) -> Result<Vec<Photo>, String> {
    let mut out = Vec::new();
    let mut dirs = vec!["/DCIM".to_string()];
    while let Some(d) = dirs.pop() {
        for e in list(ac, &d).await.unwrap_or_default() {
            if e.is_dir {
                dirs.push(e.path);
            } else if !e.name.starts_with('.') {
                let lower = e.name.to_lowercase();
                let video = [".mov", ".mp4", ".m4v"].iter().any(|x| lower.ends_with(x));
                out.push(Photo {
                    path: e.path,
                    name: e.name,
                    size: e.size,
                    modified: e.modified,
                    video,
                });
                rep.force(
                    out.len() as u64,
                    0,
                    false,
                    format!("Found {} items…", out.len()),
                );
            }
        }
    }
    out.sort_by_key(|p| std::cmp::Reverse(p.modified));
    Ok(out)
}

/// A user album from the Photos app, with the device paths of its photos and videos.
#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Album {
    pub name: String,
    pub paths: Vec<String>,
}

async fn read_whole(ac: &mut AfcClient, path: &str) -> Option<Vec<u8>> {
    let mut fd = ac.open(path.to_string(), AfcFopenMode::RdOnly).await.ok()?;
    let data = fd.read_entire().await.ok();
    let _ = fd.close().await;
    data
}

/// Reads the user's albums from the Photos library database on the device, in memory.
pub async fn albums(ac: &mut AfcClient) -> Result<Vec<Album>, String> {
    let db = read_whole(ac, "/PhotoData/Photos.sqlite")
        .await
        .ok_or("The Photos library on the device could not be read.")?;
    let wal = read_whole(ac, "/PhotoData/Photos.sqlite-wal").await;
    tokio::task::spawn_blocking(move || {
        let c = crate::backupread::db_from_bytes(db, wal.as_deref(), "The Photos library")?;
        albums_from(&c)
    })
    .await
    .map_err(|e| e.to_string())?
}

fn table_columns(c: &rusqlite::Connection, table: &str) -> Vec<String> {
    c.prepare(&format!("PRAGMA table_info({table})"))
        .and_then(|mut st| {
            st.query_map([], |r| r.get::<_, String>(1))
                .map(|rows| rows.filter_map(Result::ok).collect())
        })
        .unwrap_or_default()
}

/// Albums from a Photos.sqlite database. Table names differ between iOS versions
/// (ZASSET or ZGENERICASSET, and a join table such as Z_26ASSETS), so they are looked up.
pub fn albums_from(c: &rusqlite::Connection) -> Result<Vec<Album>, String> {
    let e = |e: rusqlite::Error| format!("Could not read the photo albums: {e}");
    let tables: Vec<String> = c
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .and_then(|mut st| {
            st.query_map([], |r| r.get(0))
                .map(|r| r.filter_map(Result::ok).collect())
        })
        .map_err(e)?;
    let asset = ["ZASSET", "ZGENERICASSET"]
        .into_iter()
        .find(|t| tables.iter().any(|x| x == t))
        .ok_or("This version of the Photos library is not supported.")?;
    if !tables.iter().any(|x| x == "ZGENERICALBUM") {
        return Err("This version of the Photos library is not supported.".into());
    }
    // The join table has one column ending in ALBUMS and one ending in ASSETS.
    let join = tables
        .iter()
        .filter(|t| t.starts_with("Z_") && t.ends_with("ASSETS"))
        .find_map(|t| {
            let cols = table_columns(c, t);
            let album = cols.iter().find(|x| x.ends_with("ALBUMS"))?.clone();
            let item = cols
                .iter()
                .find(|x| x.ends_with("ASSETS") && !x.starts_with("Z_FOK"))?
                .clone();
            let order = cols.iter().find(|x| x.starts_with("Z_FOK")).cloned();
            Some((t.clone(), album, item, order))
        })
        .ok_or("This version of the Photos library is not supported.")?;
    let (jt, album_col, item_col, order_col) = join;
    let not_trashed = |t: &str, alias: &str| {
        if table_columns(c, t).iter().any(|x| x == "ZTRASHEDSTATE") {
            format!("AND COALESCE({alias}.ZTRASHEDSTATE, 0) = 0")
        } else {
            String::new()
        }
    };
    let sql = format!(
        "SELECT a.Z_PK, a.ZTITLE, s.ZDIRECTORY, s.ZFILENAME FROM ZGENERICALBUM a \
         JOIN {jt} j ON j.{album_col} = a.Z_PK JOIN {asset} s ON s.Z_PK = j.{item_col} \
         WHERE a.ZKIND = 2 AND a.ZTITLE IS NOT NULL {} {} ORDER BY a.ZTITLE COLLATE NOCASE, a.Z_PK, {}",
        not_trashed("ZGENERICALBUM", "a"),
        not_trashed(asset, "s"),
        order_col
            .map(|o| format!("j.{o}"))
            .unwrap_or_else(|| "s.Z_PK".into()),
    );
    let mut st = c.prepare(&sql).map_err(e)?;
    let rows = st
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, Option<String>>(2)?.unwrap_or_default(),
                r.get::<_, Option<String>>(3)?.unwrap_or_default(),
            ))
        })
        .map_err(e)?;
    let mut out: Vec<(i64, Album)> = Vec::new();
    for (id, title, dir, file) in rows.filter_map(Result::ok) {
        if file.is_empty() {
            continue;
        }
        if out.last().is_none_or(|(last, _)| *last != id) {
            out.push((
                id,
                Album {
                    name: title,
                    paths: vec![],
                },
            ));
        }
        let dir = dir.trim_matches('/');
        out.last_mut()
            .unwrap()
            .1
            .paths
            .push(format!("/{dir}/{file}"));
    }
    Ok(out.into_iter().map(|(_, a)| a).collect())
}

/// Small JPEG previews that iOS keeps for each photo, as data URLs.
pub async fn thumbnails(ac: &mut AfcClient, paths: &[String]) -> Vec<(String, Option<String>)> {
    let mut out = Vec::new();
    for p in paths {
        let mut data = None;
        for size in ["5005", "5003"] {
            let thumb = format!("/PhotoData/Thumbnails/V2{}/{size}.JPG", p);
            if let Ok(mut fd) = ac.open(thumb, AfcFopenMode::RdOnly).await {
                if let Ok(bytes) = fd.read_entire().await
                    && !bytes.is_empty()
                {
                    data = Some(format!(
                        "data:image/jpeg;base64,{}",
                        base64::engine::general_purpose::STANDARD.encode(bytes)
                    ));
                }
                let _ = fd.close().await;
                if data.is_some() {
                    break;
                }
            }
        }
        out.push((p.clone(), data));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paths() {
        assert_eq!(join("/", "a"), "/a");
        assert_eq!(join("/x/", "a"), "/x/a");
        assert_eq!(parent("/x/a"), "/x");
        assert_eq!(parent("/a"), "/");
        assert_eq!(base_name("/x/a.txt"), "a.txt");
    }

    #[test]
    fn photos_library_is_protected() {
        assert!(is_protected("media", "/DCIM"));
        assert!(is_protected("media", "/DCIM/100APPLE/IMG_1.HEIC"));
        assert!(is_protected("media", "/PhotoData"));
        assert!(!is_protected("media", "/Downloads"));
        assert!(!is_protected("media", "/DCIMX"));
        assert!(!is_protected("app:com.x", "/DCIM"));
    }

    #[test]
    fn unique_local_never_reuses_a_name() {
        let dir = tempfile::tempdir().unwrap();
        assert_eq!(unique_local(dir.path(), "a.txt"), dir.path().join("a.txt"));
        std::fs::write(dir.path().join("a.txt"), "1").unwrap();
        assert_eq!(
            unique_local(dir.path(), "a.txt"),
            dir.path().join("a (2).txt")
        );
        std::fs::write(dir.path().join("a (2).txt"), "2").unwrap();
        assert_eq!(
            unique_local(dir.path(), "a.txt"),
            dir.path().join("a (3).txt")
        );
        assert_eq!(unique_local(dir.path(), "noext"), dir.path().join("noext"));
    }

    #[test]
    fn reads_photo_albums() {
        let c = rusqlite::Connection::open_in_memory().unwrap();
        c.execute_batch(
            "CREATE TABLE ZGENERICALBUM (Z_PK INTEGER PRIMARY KEY, ZKIND INTEGER, ZTITLE TEXT, ZTRASHEDSTATE INTEGER);
             CREATE TABLE ZASSET (Z_PK INTEGER PRIMARY KEY, ZDIRECTORY TEXT, ZFILENAME TEXT, ZTRASHEDSTATE INTEGER);
             CREATE TABLE Z_30ASSETS (Z_30ALBUMS INTEGER, Z_3ASSETS INTEGER, Z_FOK_3ASSETS INTEGER);
             INSERT INTO ZGENERICALBUM VALUES (1, 2, 'Walks', 0), (2, 2, 'birthdays', 0), (3, 1505, 'Shared', 0), (4, 2, 'Old', 1);
             INSERT INTO ZASSET VALUES (1, 'DCIM/100APPLE', 'IMG_0001.HEIC', 0), (2, 'DCIM/100APPLE', 'IMG_0002.JPG', 0), (3, 'DCIM/101APPLE', 'IMG_0100.MOV', 1);
             INSERT INTO Z_30ASSETS VALUES (1, 2, 1), (1, 1, 2), (1, 3, 3), (2, 1, 1), (3, 1, 1), (4, 1, 1);",
        )
        .unwrap();
        let a = albums_from(&c).unwrap();
        assert_eq!(
            a,
            [
                Album {
                    name: "birthdays".into(),
                    paths: vec!["/DCIM/100APPLE/IMG_0001.HEIC".into()]
                },
                Album {
                    name: "Walks".into(),
                    paths: vec![
                        "/DCIM/100APPLE/IMG_0002.JPG".into(),
                        "/DCIM/100APPLE/IMG_0001.HEIC".into()
                    ]
                },
            ]
        );
    }

    #[test]
    fn names_are_checked() {
        assert!(check_name("ok").is_ok());
        assert!(check_name("a/b").is_err());
        assert!(check_name("  ").is_err());
        assert!(check_name("..").is_err());
    }
}
