// Partial restore: puts chosen data (contacts, notes, messages and so on) from an old backup
// back on a device, and leaves everything else as it is now.
//
// 1. Back up the device, so its current data is in a fresh backup (kept as a normal version).
// 2. Make a hard-linked working copy of that fresh backup.
// 3. In the copy, replace the files of each chosen kind with the old backup's. Keys are
//    re-wrapped (or files encrypted or decrypted) to match the copy's encryption.
// 4. Restore the copy to the device. The working copy is then deleted.
//
// Files are never changed in place: a changed file is a new file, so the fresh backup and
// its versions, which share files with the copy through hard links, stay as they were.

use plist::{Dictionary, Value};
use rusqlite::params;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio_util::sync::CancellationToken;

use crate::backupread::{Session, encrypt_padded, file_id, parse_meta, unwrap_file_key, wrap_key};
use crate::ops::{CANCELLED, Reporter};

#[derive(Deserialize, Serialize, Clone, Copy, PartialEq, Eq, Debug)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Contacts,
    Calendars,
    Notes,
    Messages,
    Calls,
    Safari,
    Memos,
    Voicemail,
}

impl Kind {
    pub fn label(self) -> &'static str {
        match self {
            Kind::Contacts => "Contacts",
            Kind::Calendars => "Calendars",
            Kind::Notes => "Notes",
            Kind::Messages => "Messages",
            Kind::Calls => "Call history",
            Kind::Safari => "Safari",
            Kind::Memos => "Voice Memos",
            Kind::Voicemail => "Voicemail",
        }
    }

    /// Where each kind lives in a backup: (domain, folder). An empty folder means the whole domain.
    fn places(self) -> &'static [(&'static str, &'static str)] {
        match self {
            Kind::Contacts => &[("HomeDomain", "Library/AddressBook")],
            Kind::Calendars => &[("HomeDomain", "Library/Calendar")],
            Kind::Notes => &[("AppDomainGroup-group.com.apple.notes", ""), ("HomeDomain", "Library/Notes")],
            Kind::Messages => &[("HomeDomain", "Library/SMS"), ("MediaDomain", "Library/SMS")],
            Kind::Calls => &[("HomeDomain", "Library/CallHistoryDB"), ("WirelessDomain", "Library/CallHistory")],
            Kind::Safari => &[("AppDomain-com.apple.mobilesafari", ""), ("HomeDomain", "Library/Safari")],
            Kind::Memos => &[("AppDomainGroup-group.com.apple.VoiceMemos.shared", ""), ("MediaDomain", "Media/Recordings")],
            Kind::Voicemail => &[("HomeDomain", "Library/Voicemail")],
        }
    }
}

/// Places of a kind that hold at least one file in this backup.
fn places_with_files(s: &Session, k: Kind) -> Result<Vec<(&'static str, &'static str)>, String> {
    let mut out = Vec::new();
    for &(d, p) in k.places() {
        if s.rows(d, p)?.iter().any(|r| r.1 == 1) {
            out.push((d, p));
        }
    }
    Ok(out)
}

/// The kinds this backup can put back.
pub fn available(s: &Session) -> Vec<Kind> {
    use Kind::*;
    [Contacts, Calendars, Notes, Messages, Calls, Safari, Memos, Voicemail]
        .into_iter()
        .filter(|k| places_with_files(s, *k).is_ok_and(|p| !p.is_empty()))
        .collect()
}

// ---------- File records ----------

fn record_dict(rec: &[u8]) -> Result<Dictionary, String> {
    Value::from_reader(std::io::Cursor::new(rec))
        .ok()
        .and_then(Value::into_dictionary)
        .ok_or_else(|| "A file record in the backup is damaged.".to_string())
}

fn uid_of(v: Option<&Value>) -> Option<usize> {
    match v? {
        Value::Uid(u) => Some(u.get() as usize),
        _ => None,
    }
}

/// The index of the root object in an archived file record.
fn root_index(d: &Dictionary) -> Option<usize> {
    uid_of(d.get("$top")?.as_dictionary()?.get("root"))
}

fn protection_class(rec: &[u8]) -> Option<u32> {
    let d = record_dict(rec).ok()?;
    let objs = d.get("$objects")?.as_array()?;
    let root = objs.get(root_index(&d)?)?.as_dictionary()?;
    let v = root.get("ProtectionClass")?;
    v.as_unsigned_integer().or(v.as_signed_integer().map(|i| i as u64)).map(|c| c as u32)
}

/// A file record with its encryption key replaced, added or removed. Adding a key copies the
/// shape of the key object (and its class) from `template`, a record of the target backup.
fn with_key(rec: &[u8], key: Option<&[u8]>, template: Option<&[u8]>) -> Result<Vec<u8>, String> {
    let bad = || "A file record in the backup is damaged.".to_string();
    let mut d = record_dict(rec)?;
    let ri = root_index(&d).ok_or_else(bad)?;
    let objs = d.get_mut("$objects").and_then(Value::as_array_mut).ok_or_else(bad)?;
    let existing = uid_of(objs.get(ri).and_then(Value::as_dictionary).and_then(|r| r.get("EncryptionKey")));
    match (key, existing) {
        (None, _) => {
            if let Some(Value::Dictionary(root)) = objs.get_mut(ri) {
                root.remove("EncryptionKey");
            }
        }
        (Some(k), Some(ki)) => match objs.get_mut(ki) {
            Some(Value::Dictionary(o)) => {
                o.insert("NS.data".into(), Value::Data(k.to_vec()));
            }
            Some(other) => *other = Value::Data(k.to_vec()),
            None => return Err(bad()),
        },
        (Some(k), None) => {
            let mut key_obj = Dictionary::new();
            key_obj.insert("NS.data".into(), Value::Data(k.to_vec()));
            if let Some(t) = template {
                let td = record_dict(t)?;
                let tobjs = td.get("$objects").and_then(Value::as_array).ok_or_else(bad)?;
                let troot = root_index(&td).and_then(|i| tobjs.get(i)).and_then(Value::as_dictionary);
                let tkey = uid_of(troot.and_then(|r| r.get("EncryptionKey")))
                    .and_then(|i| tobjs.get(i))
                    .and_then(Value::as_dictionary);
                if let Some(class) = uid_of(tkey.and_then(|k| k.get("$class"))).and_then(|i| tobjs.get(i)) {
                    objs.push(class.clone());
                    key_obj.insert("$class".into(), Value::Uid(plist::Uid::new((objs.len() - 1) as u64)));
                }
            }
            objs.push(Value::Dictionary(key_obj));
            let ki = (objs.len() - 1) as u64;
            if let Some(Value::Dictionary(root)) = objs.get_mut(ri) {
                root.insert("EncryptionKey".into(), Value::Uid(plist::Uid::new(ki)));
            }
        }
    }
    let mut out = Vec::new();
    Value::Dictionary(d).to_writer_binary(&mut out).map_err(|e| e.to_string())?;
    Ok(out)
}

// ---------- Merge ----------

/// Puts `to` at `from`'s data: a hard link when possible, else a copy. Never writes into `from`.
fn link_or_copy(from: &Path, to: &Path) -> Result<(), String> {
    let _ = std::fs::remove_file(to);
    if std::fs::hard_link(from, to).is_err() {
        std::fs::copy(from, to).map_err(|e| format!("Could not copy {}: {e}", from.display()))?;
    }
    Ok(())
}

/// Writes a new file (temporary name, then rename), so a linked file is never changed.
fn write_new(to: &Path, data: &[u8]) -> Result<(), String> {
    let tmp = to.with_extension("idevicex-part");
    std::fs::write(&tmp, data).map_err(|e| format!("Could not write {}: {e}", tmp.display()))?;
    std::fs::rename(&tmp, to).map_err(|e| format!("Could not write {}: {e}", to.display()))
}

/// A record of the target backup that has an encryption key, used as a template for new keys.
fn key_template(dst: &Session) -> Option<Vec<u8>> {
    let db = dst.files_db();
    let mut st = db.prepare("SELECT file FROM Files WHERE flags = 1 LIMIT 500").ok()?;
    let rows = st.query_map([], |r| r.get::<_, Option<Vec<u8>>>(0)).ok()?;
    rows.filter_map(Result::ok).flatten().find(|b| parse_meta(b).key.is_some())
}

/// Copies one file from `src` into `dst`'s folder, matched to `dst`'s encryption. Returns the
/// record to store in `dst`'s file list, or None when the file is missing from `src`'s folder.
fn transfer(
    src: &Session,
    dst: &Session,
    domain: &str,
    path: &str,
    record: &[u8],
    template: Option<&[u8]>,
    cancel: &CancellationToken,
) -> Result<Option<Vec<u8>>, String> {
    let from = src.blob_of(domain, path);
    if !from.exists() {
        return Ok(None);
    }
    let to = dst.blob_of(domain, path);
    if let Some(dir) = to.parent() {
        std::fs::create_dir_all(dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
    }
    let meta = parse_meta(record);
    let damaged = || format!("The key of {path} in the backup is damaged.");
    match (src.encrypted, dst.encrypted) {
        (false, false) => {
            link_or_copy(&from, &to)?;
            Ok(Some(record.to_vec()))
        }
        (true, true) => {
            // The data stays encrypted with the same file key; only the key's wrapping changes.
            let wrapped = meta.key.ok_or_else(damaged)?;
            let class = u32::from_le_bytes(wrapped.get(..4).ok_or_else(damaged)?.try_into().unwrap());
            let raw = src
                .class_key(class)
                .and_then(|k| unwrap_file_key(k, &wrapped[4..]))
                .ok_or_else(damaged)?;
            let dkey = dst
                .class_key(class)
                .ok_or("The device's backup does not have a key this file needs.")?;
            let mut rewrapped = class.to_le_bytes().to_vec();
            rewrapped.extend(wrap_key(dkey, &raw).ok_or_else(damaged)?);
            link_or_copy(&from, &to)?;
            Ok(Some(with_key(record, Some(&rewrapped), None)?))
        }
        (true, false) => {
            let _ = std::fs::remove_file(&to);
            src.copy_file(domain, path, &to, cancel)?;
            Ok(Some(with_key(record, None, None)?))
        }
        (false, true) => {
            let class = protection_class(record).unwrap_or(3);
            let dkey = dst
                .class_key(class)
                .or_else(|| dst.class_key(3))
                .ok_or("The device's backup does not have a key this file needs.")?;
            let class = if dst.class_key(class).is_some() { class } else { 3 };
            let mut key = [0u8; 32];
            getrandom::fill(&mut key).map_err(|e| format!("Could not make a file key: {e}"))?;
            let data = std::fs::read(&from).map_err(|e| format!("Could not read {}: {e}", from.display()))?;
            write_new(&to, &encrypt_padded(&key, &data)?)?;
            let mut wrapped = class.to_le_bytes().to_vec();
            wrapped.extend(wrap_key(dkey, &key).ok_or_else(damaged)?);
            Ok(Some(with_key(record, Some(&wrapped), template)?))
        }
    }
}

/// In `dst` (a working copy opened with `open_for_edit`), replaces each chosen kind's files
/// with `src`'s, then saves the file list. Returns the number of files put in.
pub fn merge(
    src: &Session,
    dst: &Session,
    kinds: &[Kind],
    cancel: &CancellationToken,
    progress: &dyn Fn(u64, u64, &str),
) -> Result<u64, String> {
    let template = if dst.encrypted && !src.encrypted { key_template(dst) } else { None };
    let mut plan = Vec::new();
    for &k in kinds {
        let places = places_with_files(src, k)?;
        if places.is_empty() {
            return Err(format!("This backup has no {} to restore.", k.label()));
        }
        for (d, p) in places {
            plan.push((k, d, p, src.rows(d, p)?));
        }
    }
    let total: u64 = plan.iter().map(|x| x.3.len() as u64).sum();
    let mut done = 0u64;
    let mut files = 0u64;
    for (k, domain, prefix, rows) in plan {
        // Remove the device's current files of this kind from the copy.
        for (path, flags, _) in dst.rows(domain, prefix)? {
            if flags == 1 {
                let _ = std::fs::remove_file(dst.blob_of(domain, &path));
            }
        }
        dst.files_db()
            .execute(
                "DELETE FROM Files WHERE domain = ?1 AND (?2 = '' OR relativePath = ?2 OR substr(relativePath, 1, length(?2) + 1) = ?2 || '/')",
                params![domain, prefix],
            )
            .map_err(|e| e.to_string())?;
        // Put in the old backup's files.
        for (path, flags, record) in rows {
            if cancel.is_cancelled() {
                return Err(CANCELLED.into());
            }
            done += 1;
            progress(done, total, k.label());
            let record = if flags == 1 {
                match transfer(src, dst, domain, &path, &record, template.as_deref(), cancel)? {
                    Some(r) => {
                        files += 1;
                        r
                    }
                    None => continue,
                }
            } else {
                record
            };
            dst.files_db()
                .execute(
                    "INSERT OR REPLACE INTO Files (fileID, domain, relativePath, flags, file) VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![file_id(domain, &path), domain, path, flags, record],
                )
                .map_err(|e| e.to_string())?;
        }
    }
    dst.save_manifest()?;
    Ok(files)
}

/// The whole partial restore: fresh backup, working copy, merge, restore.
#[allow(clippy::too_many_arguments)]
pub async fn restore_selected(
    udid: &str,
    src: Arc<Session>,
    kinds: Vec<Kind>,
    root: &Path,
    work: &Path,
    password: Option<String>,
    rep: &Reporter,
    cancel: &CancellationToken,
) -> Result<String, String> {
    if kinds.is_empty() {
        return Err("Choose at least one kind of data to restore.".into());
    }
    for &k in &kinds {
        if places_with_files(&src, k)?.is_empty() {
            return Err(format!("This backup has no {} to restore.", k.label()));
        }
    }
    rep.force(0, 0, false, "Step 1 of 3: backing up the device's current data…");
    let backed_up = crate::backup::run_backup(udid, root, rep, cancel).await?;
    log::info!("Partial restore: {backed_up}");

    let tmp: PathBuf = work.join(uuid::Uuid::new_v4().to_string());
    let clone = tmp.join(udid);
    let result = async {
        rep.force(0, 0, false, "Step 2 of 3: putting back the chosen data…");
        let fresh = root.join(udid);
        let (c, cl, pw, k, r) = (cancel.clone(), clone.clone(), password.clone(), kinds.clone(), rep.clone());
        let files = tokio::task::spawn_blocking(move || -> Result<u64, String> {
            crate::backup::link_tree(&fresh, &cl, &c, &|_| {})?;
            let dst = match Session::open_for_edit(&cl, pw.as_deref()) {
                Err(e) if e == crate::backupread::PASSWORD_NEEDED || e == crate::backupread::WRONG_PASSWORD => {
                    return Err(format!(
                        "{} The device's backup password is needed. Nothing was restored; the new backup was kept.",
                        if e == crate::backupread::WRONG_PASSWORD { "Wrong password." } else { "" }
                    )
                    .trim()
                    .to_string());
                }
                other => other?,
            };
            merge(&src, &dst, &k, &c, &|d, t, name| r.report(d, t, false, format!("Step 2 of 3: {name}")))
        })
        .await
        .map_err(|e| e.to_string())??;
        log::info!("Partial restore: {files} files put back for {}", kinds.iter().map(|k| k.label()).collect::<Vec<_>>().join(", "));
        rep.force(0, 1000, false, "Step 3 of 3: restoring. Keep the device connected.");
        crate::backup::restore_folder(udid, &tmp, udid, password, rep, cancel).await?;
        Ok(format!(
            "Restored {} from the backup. Everything else on the device was kept. The device restarts now.",
            join_labels(&kinds)
        ))
    }
    .await;
    let _ = std::fs::remove_dir_all(&tmp);
    result
}

fn join_labels(kinds: &[Kind]) -> String {
    let l: Vec<&str> = kinds.iter().map(|k| k.label()).collect();
    match l.as_slice() {
        [] => String::new(),
        [one] => one.to_string(),
        [rest @ .., last] => format!("{} and {last}", rest.join(", ")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backupdata::tests::{address_book, bytes_of, sms};
    use crate::backupread::tests::{make_backup_as, with_seed};

    /// Source: an old backup with 3 contacts. Target: a newer backup with no contacts but its
    /// own messages. Each pair of encryption states, with different class keys on each side.
    fn check(src_pw: Option<&str>, dst_pw: Option<&str>) {
        let src_dir = tempfile::tempdir().unwrap();
        let dst_dir = tempfile::tempdir().unwrap();
        let old_book = bytes_of(&address_book());
        let empty_book = {
            let db = address_book();
            db.execute_batch("DELETE FROM ABPerson; DELETE FROM ABMultiValue;").unwrap();
            bytes_of(&db)
        };
        let new_sms = bytes_of(&sms());
        with_seed(1, || {
            make_backup_as(
                src_dir.path(),
                &[
                    ("HomeDomain", "Library/AddressBook/AddressBook.sqlitedb", old_book.clone()),
                    ("HomeDomain", "Library/AddressBook/AddressBookImages.sqlitedb", vec![7u8; 33]),
                    ("HomeDomain", "Library/SMS/sms.db", b"old messages".to_vec()),
                ],
                src_pw,
                false,
            )
        });
        with_seed(2, || {
            make_backup_as(
                dst_dir.path(),
                &[
                    ("HomeDomain", "Library/AddressBook/AddressBook.sqlitedb", empty_book.clone()),
                    ("HomeDomain", "Library/AddressBook/AddressBook.sqlitedb-wal", b"stale".to_vec()),
                    ("HomeDomain", "Library/SMS/sms.db", new_sms.clone()),
                ],
                dst_pw,
                false,
            )
        });
        // The working copy is a hard-linked copy of the target, as in a real partial restore.
        let work = tempfile::tempdir().unwrap();
        let copy = work.path().join("copy");
        crate::backup::link_tree(dst_dir.path(), &copy, &CancellationToken::new(), &|_| {}).unwrap();
        let manifest_before = std::fs::read(dst_dir.path().join("Manifest.db")).unwrap();

        let src = Session::open(src_dir.path(), src_pw).unwrap();
        let dst = Session::open_for_edit(&copy, dst_pw).unwrap();
        let n = merge(&src, &dst, &[Kind::Contacts], &CancellationToken::new(), &|_, _, _| {}).unwrap();
        assert_eq!(n, 2);
        drop(dst);

        let merged = Session::open(&copy, dst_pw).unwrap();
        assert_eq!(merged.encrypted, dst_pw.is_some());
        assert_eq!(crate::backupdata::contacts(&merged).unwrap().len(), 3, "contacts come from the old backup");
        assert_eq!(merged.read_file("HomeDomain", "Library/AddressBook/AddressBookImages.sqlitedb").unwrap(), vec![7u8; 33]);
        assert!(!merged.has_file("HomeDomain", "Library/AddressBook/AddressBook.sqlitedb-wal"), "the device's own files of that kind are gone");
        assert_eq!(merged.read_file("HomeDomain", "Library/SMS/sms.db").unwrap(), new_sms, "other data stays as it is now");

        // The original target backup is unchanged.
        assert_eq!(std::fs::read(dst_dir.path().join("Manifest.db")).unwrap(), manifest_before);
        let orig = Session::open(dst_dir.path(), dst_pw).unwrap();
        assert_eq!(crate::backupdata::contacts(&orig).unwrap().len(), 0);
        assert_eq!(orig.read_file("HomeDomain", "Library/AddressBook/AddressBook.sqlitedb-wal").unwrap(), b"stale");
    }

    #[test]
    fn merges_between_encrypted_backups() {
        check(Some("old password"), Some("new password"));
    }

    #[test]
    fn merges_plain_into_encrypted() {
        check(None, Some("new password"));
    }

    #[test]
    fn merges_encrypted_into_plain() {
        check(Some("old password"), None);
    }

    #[test]
    fn merges_plain_backups() {
        check(None, None);
    }

    #[test]
    fn refuses_kinds_the_backup_lacks() {
        let (_d, s) = crate::backupdata::tests::session(None);
        let kinds = available(&s);
        assert!(kinds.contains(&Kind::Contacts) && kinds.contains(&Kind::Notes) && kinds.contains(&Kind::Memos));
        let work = tempfile::tempdir().unwrap();
        let empty = work.path().join("e");
        std::fs::create_dir_all(&empty).unwrap();
        make_backup_as(&empty, &[("HomeDomain", "Library/SMS/sms.db", b"x".to_vec())], None, false);
        let dst = Session::open_for_edit(&empty, None).unwrap();
        let src = Session::open(&empty, None).unwrap();
        let e = merge(&src, &dst, &[Kind::Notes], &CancellationToken::new(), &|_, _, _| {}).unwrap_err();
        assert_eq!(e, "This backup has no Notes to restore.");
    }

    #[test]
    fn labels_read_well() {
        assert_eq!(join_labels(&[Kind::Contacts, Kind::Notes, Kind::Calls]), "Contacts, Notes and Call history");
    }
}
