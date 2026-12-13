// Reads local backups: unlocks encrypted ones with the user's password, lists their files and
// copies files out. Never writes to the backup. The file list (Manifest.db, or Manifest.mbdb
// in backups from iOS 10.1 and earlier) is read into memory only, never to disk.

use aes::cipher::{BlockDecryptMut, KeyIvInit, generic_array::GenericArray};
use aes_kw::KekAes256;
use plist::Value;
use rusqlite::{Connection, MAIN_DB, params};
use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tokio_util::sync::CancellationToken;

use crate::files::unique_local;
use crate::ops::CANCELLED;

type Aes256CbcDec = cbc::Decryptor<aes::Aes256>;

pub const PASSWORD_NEEDED: &str = "This backup is encrypted. Enter its password.";
pub const WRONG_PASSWORD: &str =
    "Wrong password. Enter the password that was set when backup encryption was turned on.";

const CHUNK: usize = 1024 * 1024;

// ---------- Keybag ----------

/// One class key record from the backup keybag.
struct ClassRecord {
    class: u32,
    wrap: u32,
    wpky: Vec<u8>,
}

struct Keybag {
    salt: Vec<u8>,
    iter: u32,
    dpsl: Option<Vec<u8>>,
    dpic: u32,
    classes: Vec<ClassRecord>,
}

fn be_u32(v: &[u8]) -> u32 {
    v.iter().take(4).fold(0, |a, b| (a << 8) | *b as u32)
}

fn le_u32(v: &[u8]) -> Option<u32> {
    Some(u32::from_le_bytes(v.get(..4)?.try_into().ok()?))
}

/// Parses the keybag: 4-byte tag, 4-byte big-endian length, value. The first UUID belongs to the
/// keybag itself; each later UUID starts a class key record.
fn parse_keybag(blob: &[u8]) -> Result<Keybag, String> {
    let damaged = || "The backup's key list is damaged.".to_string();
    let mut header: HashMap<[u8; 4], Vec<u8>> = HashMap::new();
    let mut records: Vec<HashMap<[u8; 4], Vec<u8>>> = Vec::new();
    let mut seen_uuid = false;
    let mut i = 0;
    while i + 8 <= blob.len() {
        let tag: [u8; 4] = blob[i..i + 4].try_into().unwrap();
        let len = be_u32(&blob[i + 4..i + 8]) as usize;
        let val = blob.get(i + 8..i + 8 + len).ok_or_else(damaged)?.to_vec();
        i += 8 + len;
        if &tag == b"UUID" {
            if !seen_uuid {
                seen_uuid = true;
                header.insert(tag, val);
            } else {
                records.push(HashMap::from([(tag, val)]));
            }
        } else if let Some(r) = records.last_mut() {
            r.insert(tag, val);
        } else {
            header.insert(tag, val);
        }
    }
    let get = |k: &[u8; 4]| header.get(k).cloned().ok_or_else(damaged);
    let classes = records
        .into_iter()
        .filter_map(|r| {
            Some(ClassRecord {
                class: be_u32(r.get(b"CLAS")?),
                wrap: be_u32(r.get(b"WRAP")?),
                wpky: r.get(b"WPKY")?.clone(),
            })
        })
        .collect::<Vec<_>>();
    if classes.is_empty() {
        return Err(damaged());
    }
    Ok(Keybag {
        salt: get(b"SALT")?,
        iter: be_u32(&get(b"ITER")?),
        dpsl: header.get(b"DPSL").cloned(),
        dpic: header.get(b"DPIC").map(|v| be_u32(v)).unwrap_or(0),
        classes,
    })
}

/// The key that unwraps the class keys: PBKDF2-SHA256 (iOS 10.2+), then PBKDF2-SHA1.
fn passcode_key(kb: &Keybag, password: &str) -> [u8; 32] {
    let mut key = [0u8; 32];
    match &kb.dpsl {
        Some(dpsl) if kb.dpic > 0 => {
            let mut first = [0u8; 32];
            pbkdf2::pbkdf2_hmac::<sha2::Sha256>(password.as_bytes(), dpsl, kb.dpic, &mut first);
            pbkdf2::pbkdf2_hmac::<sha1::Sha1>(&first, &kb.salt, kb.iter, &mut key);
        }
        _ => pbkdf2::pbkdf2_hmac::<sha1::Sha1>(password.as_bytes(), &kb.salt, kb.iter, &mut key),
    }
    key
}

fn unwrap_key(kek: &[u8], wrapped: &[u8]) -> Option<Vec<u8>> {
    let kek: [u8; 32] = kek.try_into().ok()?;
    KekAes256::from(kek).unwrap_vec(wrapped).ok()
}

/// Unlocks every class key the password protects. A wrong password fails the key unwrap check.
fn unlock(kb: &Keybag, password: &str) -> Result<HashMap<u32, Vec<u8>>, String> {
    let pk = passcode_key(kb, password);
    let mut keys = HashMap::new();
    for c in kb.classes.iter().filter(|c| c.wrap & 2 != 0) {
        let k = unwrap_key(&pk, &c.wpky).ok_or(WRONG_PASSWORD)?;
        keys.insert(c.class, k);
    }
    if keys.is_empty() {
        return Err("This backup's keys cannot be unlocked with a password.".into());
    }
    Ok(keys)
}

/// Wraps a key with a class key (AES key wrap, RFC 3394).
pub(crate) fn wrap_key(kek: &[u8], key: &[u8]) -> Option<Vec<u8>> {
    let kek: [u8; 32] = kek.try_into().ok()?;
    KekAes256::from(kek).wrap_vec(key).ok()
}

pub(crate) fn unwrap_file_key(kek: &[u8], wrapped: &[u8]) -> Option<Vec<u8>> {
    unwrap_key(kek, wrapped)
}

/// Encrypts with AES-256-CBC, a zero IV and PKCS#7 padding, as iOS encrypts backup files.
pub(crate) fn encrypt_padded(key: &[u8], data: &[u8]) -> Result<Vec<u8>, String> {
    use aes::cipher::{BlockEncryptMut, block_padding::Pkcs7};
    let mut buf = data.to_vec();
    buf.resize(data.len() + 16, 0);
    let n = cbc::Encryptor::<aes::Aes256>::new_from_slices(key, &[0u8; 16])
        .map_err(|_| "A file key is damaged.".to_string())?
        .encrypt_padded_mut::<Pkcs7>(&mut buf, data.len())
        .map_err(|_| "Could not encrypt a file.".to_string())?
        .len();
    buf.truncate(n);
    Ok(buf)
}

/// Whether the end of an encrypted file decrypts to valid PKCS#7 padding with `key`: a quick
/// check that the key is right and the file is whole, without decrypting all of it.
pub(crate) fn last_block_ok(key: &[u8], path: &Path) -> std::io::Result<bool> {
    use std::io::{Seek, SeekFrom};
    let mut f = std::fs::File::open(path)?;
    let len = f.metadata()?.len();
    if len < 16 || len % 16 != 0 {
        return Ok(false);
    }
    let (iv, at) = if len >= 32 { (None, len - 32) } else { (Some([0u8; 16]), 0) };
    f.seek(SeekFrom::Start(at))?;
    let mut buf = vec![0u8; (len - at) as usize];
    f.read_exact(&mut buf)?;
    let (iv, block) = match iv {
        Some(z) => (z, &mut buf[..16]),
        None => {
            let (a, b) = buf.split_at_mut(16);
            (<[u8; 16]>::try_from(&*a).unwrap(), b)
        }
    };
    let Ok(mut dec) = Aes256CbcDec::new_from_slices(key, &iv) else {
        return Ok(false);
    };
    dec.decrypt_block_mut(GenericArray::from_mut_slice(block));
    let pad = block[15] as usize;
    Ok((1..=16).contains(&pad) && block[16 - pad..].iter().all(|b| *b as usize == pad))
}

/// Decrypts AES-256-CBC with a zero IV, in place. The length must be a multiple of 16.
fn cbc_decrypt(dec: &mut Aes256CbcDec, buf: &mut [u8]) {
    for block in buf.as_chunks_mut::<16>().0 {
        dec.decrypt_block_mut(GenericArray::from_mut_slice(block));
    }
}

fn new_dec(key: &[u8]) -> Result<Aes256CbcDec, String> {
    Aes256CbcDec::new_from_slices(key, &[0u8; 16])
        .map_err(|_| "A file key in the backup is damaged.".to_string())
}

// ---------- File records ----------

/// One file to copy: (domain, relativePath, path below the item's folder, record).
type Job = (String, String, PathBuf, Meta);

#[derive(Default, Clone)]
pub(crate) struct Meta {
    pub(crate) size: u64,
    pub(crate) modified_ms: i64,
    pub(crate) key: Option<Vec<u8>>,
}

/// Reads the NSKeyedArchiver record stored for each file in Manifest.db.
pub(crate) fn parse_meta(blob: &[u8]) -> Meta {
    let Ok(v) = Value::from_reader(std::io::Cursor::new(blob)) else {
        return Meta::default();
    };
    let Some(d) = v.as_dictionary() else {
        return Meta::default();
    };
    let objects = d.get("$objects").and_then(|o| o.as_array());
    let deref = |v: &Value| -> Option<Value> {
        match v {
            Value::Uid(u) => objects?.get(u.get() as usize).cloned(),
            other => Some(other.clone()),
        }
    };
    let root = d
        .get("$top")
        .and_then(|t| t.as_dictionary())
        .and_then(|t| t.get("root"))
        .and_then(deref);
    let Some(root) = root.as_ref().and_then(|r| r.as_dictionary()) else {
        return Meta::default();
    };
    let int = |k: &str| {
        root.get(k).and_then(|v| {
            v.as_signed_integer()
                .or(v.as_unsigned_integer().map(|u| u as i64))
        })
    };
    let key = root
        .get("EncryptionKey")
        .and_then(deref)
        .and_then(|k| match k {
            Value::Data(d) => Some(d),
            Value::Dictionary(d) => d
                .get("NS.data")
                .and_then(|x| x.as_data())
                .map(|x| x.to_vec()),
            _ => None,
        });
    Meta {
        size: int("Size").unwrap_or(0).max(0) as u64,
        modified_ms: int("LastModified").unwrap_or(0) * 1000,
        key,
    }
}

// ---------- Names ----------

/// "CameraRollDomain" becomes "Camera Roll".
fn friendly(domain: &str) -> String {
    let base = domain.strip_suffix("Domain").unwrap_or(domain);
    let mut out = String::new();
    let mut prev_lower = false;
    for c in base.chars() {
        if c.is_uppercase() && prev_lower {
            out.push(' ');
        }
        prev_lower = c.is_lowercase();
        out.push(c);
    }
    out
}

/// Domain groups shown as one folder at the top level: (key, label, domain prefix).
const GROUPS: [(&str, &str, &str); 5] = [
    ("@groups", "App groups", "AppDomainGroup-"),
    ("@plugins", "App extensions", "AppDomainPlugin-"),
    ("@apps", "Apps", "AppDomain-"),
    ("@shared", "System containers", "SysSharedContainerDomain-"),
    ("@sys", "System containers", "SysContainerDomain-"),
];

fn group_of(domain: &str) -> Option<(&'static str, &'static str, &'static str)> {
    GROUPS
        .iter()
        .copied()
        .find(|(_, _, p)| domain.starts_with(p))
}

/// The folder name a domain gets: the app's bundle ID inside a group, otherwise a friendly name.
fn domain_name(domain: &str) -> String {
    match group_of(domain) {
        Some((_, _, p)) => domain[p.len()..].to_string(),
        None => friendly(domain),
    }
}

/// Makes a name from the backup safe as one file or folder name on any system.
pub fn safe_name(s: &str) -> String {
    let mapped: String = s
        .chars()
        .map(|c| {
            if c.is_control() || "/\\:*?\"<>|".contains(c) {
                '_'
            } else {
                c
            }
        })
        .collect();
    let trimmed = mapped.trim_end_matches(['.', ' ']);
    if trimmed.is_empty() {
        return "_".into();
    }
    let stem = trimmed.split('.').next().unwrap_or("").to_ascii_uppercase();
    let reserved = ["CON", "PRN", "AUX", "NUL"].contains(&stem.as_str())
        || ((stem.starts_with("COM") || stem.starts_with("LPT"))
            && stem.len() == 4
            && stem.as_bytes()[3].is_ascii_digit());
    if reserved {
        format!("_{trimmed}")
    } else {
        trimmed.to_string()
    }
}

/// Turns a path inside the backup into a safe relative path on the computer.
fn safe_rel(path: &str) -> PathBuf {
    path.split('/')
        .filter(|c| !c.is_empty())
        .map(safe_name)
        .collect()
}

// ---------- Session ----------

#[derive(Serialize, Clone, Debug)]
pub struct BEntry {
    pub name: String,
    pub domain: String,
    pub path: String,
    pub is_dir: bool,
    pub size: u64,
    pub modified: i64,
}

#[derive(Serialize, Clone, Debug)]
pub struct OpenInfo {
    pub id: String,
    pub device_name: String,
    pub encrypted: bool,
    pub files: u64,
}

/// An open backup: its file list in memory and, for encrypted backups, the unlocked class keys.
/// A database opened from inside the backup, shared between commands.
pub type SharedDb = Arc<Mutex<Connection>>;

pub struct Session {
    root: PathBuf,
    db: Mutex<Connection>,
    /// Databases from inside the backup (sms.db and others), decrypted in memory, by domain and path.
    dbs: Mutex<HashMap<(String, String), SharedDb>>,
    keys: Option<HashMap<u32, Vec<u8>>>,
    /// The key of Manifest.db, kept only for sessions opened to edit a working copy.
    manifest_key: Option<Vec<u8>>,
    pub device_name: String,
    pub encrypted: bool,
}

fn read_plist(path: &Path) -> Option<plist::Dictionary> {
    Value::from_file(path).ok()?.into_dictionary()
}

impl Session {
    pub fn open(root: &Path, password: Option<&str>) -> Result<Session, String> {
        Self::open_with(root, password, false)
    }

    /// Opens a working copy of a backup whose file list will be changed and saved back
    /// (partial restore). Never use this on a backup the user keeps.
    pub(crate) fn open_for_edit(root: &Path, password: Option<&str>) -> Result<Session, String> {
        Self::open_with(root, password, true)
    }

    fn open_with(root: &Path, password: Option<&str>, edit: bool) -> Result<Session, String> {
        let old = !root.join("Manifest.db").exists() && root.join("Manifest.mbdb").exists();
        let Some(manifest) = read_plist(&root.join("Manifest.plist")) else {
            return Err("This backup has no readable Manifest.plist. It may be incomplete.".into());
        };
        let device_name = read_plist(&root.join("Info.plist"))
            .and_then(|i| {
                i.get("Device Name")
                    .and_then(|v| v.as_string())
                    .map(String::from)
            })
            .unwrap_or_else(|| "Unknown device".into());
        let encrypted = manifest
            .get("IsEncrypted")
            .and_then(|v| v.as_boolean())
            .unwrap_or(false);

        if old {
            let data = std::fs::read(root.join("Manifest.mbdb"))
                .map_err(|e| format!("Could not read the backup's file list (Manifest.mbdb): {e}"))?;
            let keys = if encrypted {
                let password = password.filter(|p| !p.is_empty()).ok_or(PASSWORD_NEEDED)?;
                let bag = manifest
                    .get("BackupKeyBag")
                    .and_then(|v| v.as_data())
                    .ok_or("The backup has no key list.")?;
                Some(unlock(&parse_keybag(bag)?, password)?)
            } else {
                None
            };
            if edit {
                return Err("Backups from iOS 10.1 and earlier cannot be changed.".into());
            }
            return Ok(Session {
                root: root.to_path_buf(),
                db: Mutex::new(mbdb_files(&data)?),
                dbs: Mutex::new(HashMap::new()),
                keys,
                manifest_key: None,
                device_name,
                encrypted,
            });
        }
        let mut data = std::fs::read(root.join("Manifest.db"))
            .map_err(|e| format!("Could not read the backup's file list (Manifest.db): {e}"))?;
        let mut manifest_key = None;
        let keys = if encrypted {
            let password = password.filter(|p| !p.is_empty()).ok_or(PASSWORD_NEEDED)?;
            let bag = manifest
                .get("BackupKeyBag")
                .and_then(|v| v.as_data())
                .ok_or("The backup has no key list.")?;
            let keys = unlock(&parse_keybag(bag)?, password)?;
            let mk = manifest
                .get("ManifestKey")
                .and_then(|v| v.as_data())
                .ok_or("The backup has no file list key.")?;
            let class = le_u32(mk).ok_or("The file list key is damaged.")?;
            let class_key = keys.get(&class).ok_or("The file list key is damaged.")?;
            let key = unwrap_key(class_key, &mk[4..]).ok_or("The file list key is damaged.")?;
            if edit {
                manifest_key = Some(key.clone());
            }
            if data.len() % 16 != 0 {
                return Err("The backup's file list is damaged.".into());
            }
            cbc_decrypt(&mut new_dec(&key)?, &mut data);
            // A file whose size is a multiple of 16 gets one full block of padding.
            if data.len() >= 16 && data[data.len() - 16..].iter().all(|b| *b == 16) {
                data.truncate(data.len() - 16);
            }
            Some(keys)
        } else {
            None
        };
        if !data.starts_with(b"SQLite format 3\0") {
            return Err("The backup's file list is damaged.".into());
        }
        // Newer iOS writes Manifest.db in WAL mode. A WAL log beside a plain backup's file list
        // is applied first; then the header is set to rollback mode, as an in-memory copy in
        // WAL mode cannot be opened ("unable to open database file").
        if data.len() >= 100 && (data[18] == 2 || data[19] == 2) {
            if !encrypted && let Ok(wal) = std::fs::read(root.join("Manifest.db-wal")) {
                apply_wal(&mut data, &wal);
            }
            data[18] = 1;
            data[19] = 1;
        }
        let mut db = Connection::open_in_memory().map_err(|e| e.to_string())?;
        let len = data.len();
        db.deserialize_read_exact(MAIN_DB, &data[..], len, !edit)
            .map_err(|e| format!("Could not open the backup's file list: {e}"))?;
        Ok(Session {
            root: root.to_path_buf(),
            db: Mutex::new(db),
            dbs: Mutex::new(HashMap::new()),
            keys,
            manifest_key,
            device_name,
            encrypted,
        })
    }

    // ---------- For partial restore (partial.rs) ----------

    /// The unlocked key of a protection class, in an encrypted backup.
    pub(crate) fn class_key(&self, class: u32) -> Option<&[u8]> {
        self.keys.as_ref()?.get(&class).map(|k| k.as_slice())
    }

    /// The file list, to change in a session opened with `open_for_edit`.
    pub(crate) fn files_db(&self) -> std::sync::MutexGuard<'_, Connection> {
        self.db.lock().unwrap()
    }

    /// Rows in a domain at `prefix` or below it (all the domain when empty): (path, flags, record).
    pub(crate) fn rows(&self, domain: &str, prefix: &str) -> Result<Vec<(String, i64, Vec<u8>)>, String> {
        self.rows_under(domain, prefix)
    }

    /// Where a file's data is stored in this backup's folder.
    pub(crate) fn blob_of(&self, domain: &str, path: &str) -> PathBuf {
        self.blob(&file_id(domain, path))
    }

    /// Writes the changed file list back to Manifest.db, encrypted again when the backup is.
    /// It goes through a new file and a rename, so a hard-linked original is never changed.
    pub(crate) fn save_manifest(&self) -> Result<(), String> {
        let bytes = {
            let db = self.db.lock().unwrap();
            db.serialize(MAIN_DB)
                .map_err(|e| format!("Could not save the file list: {e}"))?
                .to_vec()
        };
        let out = match (&self.manifest_key, self.encrypted) {
            (Some(k), true) => encrypt_padded(k, &bytes)?,
            (None, true) => return Err("The file list key is not available.".into()),
            _ => bytes,
        };
        let dest = self.root.join("Manifest.db");
        let tmp = self.root.join("Manifest.db.idevicex-part");
        std::fs::write(&tmp, out).map_err(|e| format!("Could not write {}: {e}", tmp.display()))?;
        std::fs::rename(&tmp, &dest).map_err(|e| format!("Could not save {}: {e}", dest.display()))
    }

    /// Every file the backup lists: (domain, path, record). For verification.
    pub(crate) fn all_files(&self) -> Result<Vec<(String, String, Vec<u8>)>, String> {
        let db = self.db.lock().unwrap();
        let mut st = db
            .prepare("SELECT domain, relativePath, file FROM Files WHERE flags = 1")
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, Option<Vec<u8>>>(2)?.unwrap_or_default(),
                ))
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    pub fn file_count(&self) -> u64 {
        let n = self
            .db
            .lock()
            .unwrap()
            .query_row("SELECT COUNT(*) FROM Files WHERE flags = 1", [], |r| {
                r.get::<_, i64>(0)
            });
        match n {
            Ok(n) => n.max(0) as u64,
            Err(e) => {
                log::warn!("Could not count the files in the backup's file list: {e}");
                0
            }
        }
    }

    fn domains(&self) -> Result<Vec<String>, String> {
        let db = self.db.lock().unwrap();
        let mut st = db
            .prepare("SELECT DISTINCT domain FROM Files")
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map([], |r| r.get::<_, String>(0))
            .map_err(|e| e.to_string())?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Rows in a domain at `path` or below it: (relativePath, flags, record).
    fn rows_under(&self, domain: &str, path: &str) -> Result<Vec<(String, i64, Vec<u8>)>, String> {
        let db = self.db.lock().unwrap();
        let mut st = db
            .prepare(
                "SELECT relativePath, flags, file FROM Files WHERE domain = ?1 AND (?2 = '' OR relativePath = ?2 OR substr(relativePath, 1, length(?2) + 1) = ?2 || '/')",
            )
            .map_err(|e| e.to_string())?;
        let rows = st
            .query_map(params![domain, path], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, Option<Vec<u8>>>(2)?.unwrap_or_default(),
                ))
            })
            .map_err(|e| e.to_string())?;
        Ok(rows.filter_map(Result::ok).collect())
    }

    /// Lists one level. domain "" lists the top level; a group key ("@apps") lists its domains;
    /// otherwise the children of `dir` in that domain.
    pub fn list(&self, domain: &str, dir: &str) -> Result<Vec<BEntry>, String> {
        let folder = |name: String, domain: String| BEntry {
            name,
            domain,
            path: String::new(),
            is_dir: true,
            size: 0,
            modified: 0,
        };
        let mut out: Vec<BEntry> = Vec::new();
        if domain.is_empty() {
            let mut seen = Vec::new();
            for d in self.domains()? {
                match group_of(&d) {
                    Some((key, label, _)) => {
                        let key = if key == "@shared" { "@sys" } else { key };
                        if !seen.contains(&key) {
                            seen.push(key);
                            out.push(folder(label.into(), key.into()));
                        }
                    }
                    None => out.push(folder(friendly(&d), d)),
                }
            }
        } else if domain.starts_with('@') {
            for d in self.domains()? {
                let key = group_of(&d).map(|(k, _, _)| if k == "@shared" { "@sys" } else { k });
                if key == Some(domain) {
                    out.push(folder(domain_name(&d), d));
                }
            }
        } else {
            let prefix = if dir.is_empty() {
                String::new()
            } else {
                format!("{dir}/")
            };
            let mut kids: BTreeMap<String, BEntry> = BTreeMap::new();
            for (rp, flags, blob) in self.rows_under(domain, dir)? {
                let Some(rest) = rp.strip_prefix(&prefix) else {
                    continue;
                };
                if rest.is_empty() {
                    continue;
                }
                match rest.split_once('/') {
                    Some((first, _)) => {
                        kids.entry(first.to_string()).or_insert_with(|| BEntry {
                            name: first.into(),
                            domain: domain.into(),
                            path: format!("{prefix}{first}"),
                            is_dir: true,
                            size: 0,
                            modified: 0,
                        });
                    }
                    None if flags == 1 || flags == 2 => {
                        let m = parse_meta(&blob);
                        kids.insert(
                            rest.to_string(),
                            BEntry {
                                name: rest.into(),
                                domain: domain.into(),
                                path: rp.clone(),
                                is_dir: flags == 2,
                                size: if flags == 1 { m.size } else { 0 },
                                modified: m.modified_ms,
                            },
                        );
                    }
                    None => {} // Links are skipped.
                }
            }
            out = kids.into_values().collect();
        }
        out.sort_by(|a, b| {
            b.is_dir
                .cmp(&a.is_dir)
                .then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase()))
        });
        Ok(out)
    }

    /// Where a file's data is: in a folder named by the first two characters of its ID, or,
    /// in backups from iOS 9 and earlier, directly in the backup folder.
    pub(crate) fn blob(&self, id: &str) -> PathBuf {
        let nested = self.root.join(&id[..2]).join(id);
        let flat = self.root.join(id);
        if !nested.exists() && flat.exists() { flat } else { nested }
    }

    /// The record of one file, if the backup lists it.
    fn record(&self, domain: &str, path: &str) -> Option<Meta> {
        let db = self.db.lock().unwrap();
        db.query_row(
            "SELECT file FROM Files WHERE domain = ?1 AND relativePath = ?2 AND flags = 1",
            params![domain, path],
            |r| r.get::<_, Option<Vec<u8>>>(0),
        )
        .ok()
        .map(|b| parse_meta(&b.unwrap_or_default()))
    }

    /// Whether the backup holds this file.
    pub fn has_file(&self, domain: &str, path: &str) -> bool {
        self.record(domain, path).is_some()
    }

    /// Files whose path ends with `suffix` (after a '/' or as the whole path): (domain, path).
    /// Used for data that has moved between domains across iOS versions.
    pub fn find(&self, suffix: &str) -> Vec<(String, String)> {
        let db = self.db.lock().unwrap();
        let Ok(mut st) = db.prepare(
            "SELECT domain, relativePath FROM Files WHERE flags = 1 AND (relativePath = ?1 OR relativePath LIKE '%/' || ?1) ORDER BY domain, relativePath",
        ) else {
            return vec![];
        };
        st.query_map([suffix], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))
            .map(|rows| {
                rows.filter_map(Result::ok)
                    // LIKE treats _ and % as wildcards; check the real ending.
                    .filter(|(_, p)| p == suffix || p.ends_with(&format!("/{suffix}")))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// The size of a file as recorded in the backup, if it is listed.
    pub fn file_size(&self, domain: &str, path: &str) -> Option<u64> {
        self.record(domain, path).map(|m| m.size)
    }

    /// Reads one file from the backup into memory, decrypted.
    pub fn read_file(&self, domain: &str, path: &str) -> Result<Vec<u8>, String> {
        let meta = self
            .record(domain, path)
            .ok_or_else(|| format!("The backup does not contain {path}."))?;
        let id = file_id(domain, path);
        let src = self.blob(&id);
        if !src.exists() {
            return Err(format!(
                "{path} is listed in the backup but missing from its folder."
            ));
        }
        let mut out = Vec::with_capacity(meta.size as usize);
        self.copy_into(
            &src,
            &mut out,
            &meta,
            &CancellationToken::new(),
            &mut |_| {},
        )
        .map_err(|e| e.replace("{out}", "memory"))?;
        Ok(out)
    }

    /// Copies one file from the backup to `target` (through a temporary file), decrypting as needed.
    pub fn copy_file(
        &self,
        domain: &str,
        path: &str,
        target: &Path,
        cancel: &CancellationToken,
    ) -> Result<(), String> {
        let meta = self
            .record(domain, path)
            .ok_or_else(|| format!("The backup does not contain {path}."))?;
        let id = file_id(domain, path);
        let src = self.blob(&id);
        let name = target
            .file_name()
            .map(|n| n.to_string_lossy().to_string())
            .unwrap_or_default();
        let part = target.with_file_name(format!("{name}.idevicex-part"));
        if let Err(e) = self.copy_one(&src, &part, &meta, cancel, &mut |_| {}) {
            let _ = std::fs::remove_file(&part);
            return Err(e);
        }
        std::fs::rename(&part, target)
            .map_err(|e| format!("Could not save {}: {e}", target.display()))
    }

    /// Opens an SQLite database from inside the backup, read-only and in memory. Opened once per session.
    pub fn open_db(&self, domain: &str, path: &str) -> Result<SharedDb, String> {
        let key = (domain.to_string(), path.to_string());
        if let Some(c) = self.dbs.lock().unwrap().get(&key) {
            return Ok(c.clone());
        }
        let data = self.read_file(domain, path)?;
        // Recent changes may still be in the write-ahead log beside the database.
        let wal = format!("{path}-wal");
        let wal = if self.has_file(domain, &wal) {
            self.read_file(domain, &wal).ok()
        } else {
            None
        };
        let c = db_from_bytes(data, wal.as_deref(), path)?;
        let c = Arc::new(Mutex::new(c));
        self.dbs.lock().unwrap().insert(key, c.clone());
        Ok(c)
    }

    /// Every file to copy for one selected item: (domain, relativePath, path on the computer below
    /// the item's folder, record).
    fn plan(&self, domain: &str, path: &str) -> Result<(String, Vec<Job>), String> {
        let mut files = Vec::new();
        if domain.starts_with('@') {
            let label = GROUPS
                .iter()
                .find(|g| g.0 == domain)
                .map(|g| g.1)
                .unwrap_or("Domains");
            for d in self.domains()? {
                let key = group_of(&d).map(|(k, _, _)| if k == "@shared" { "@sys" } else { k });
                if key == Some(domain) {
                    let (top, inner) = self.plan(&d, "")?;
                    files.extend(
                        inner
                            .into_iter()
                            .map(|(d, p, rel, m)| (d, p, Path::new(&safe_name(&top)).join(rel), m)),
                    );
                }
            }
            return Ok((label.into(), files));
        }
        let top = if path.is_empty() {
            domain_name(domain)
        } else {
            path.rsplit('/').next().unwrap_or(path).to_string()
        };
        for (rp, flags, blob) in self.rows_under(domain, path)? {
            if flags != 1 {
                continue;
            }
            let rel = if rp == path {
                PathBuf::new()
            } else {
                safe_rel(&rp[if path.is_empty() { 0 } else { path.len() + 1 }..])
            };
            files.push((domain.to_string(), rp, rel, parse_meta(&blob)));
        }
        Ok((top, files))
    }

    /// Copies the selected items into `dest`, decrypting as needed. Never overwrites: names that
    /// already exist get " (2)" and so on. Returns (files copied, bytes, files missing from the backup).
    pub fn export(
        &self,
        items: &[(String, String)],
        dest: &Path,
        cancel: &CancellationToken,
        progress: &dyn Fn(u64, u64, &str),
    ) -> Result<(u64, u64, u64), String> {
        let mut jobs: Vec<(PathBuf, String, String, Meta)> = Vec::new();
        for (domain, path) in items {
            let (top, files) = self.plan(domain, path)?;
            let top_dir = unique_local(dest, &safe_name(&top));
            for (d, rp, rel, m) in files {
                // A single selected file has an empty relative path: it is saved as `top` itself.
                let target = if rel.as_os_str().is_empty() {
                    top_dir.clone()
                } else {
                    top_dir.join(rel)
                };
                jobs.push((target, d, rp, m));
            }
        }
        let total: u64 = jobs.iter().map(|j| j.3.size).sum();
        let (mut done, mut copied, mut missing) = (0u64, 0u64, 0u64);
        for (target, domain, rp, meta) in jobs {
            if cancel.is_cancelled() {
                return Err(CANCELLED.into());
            }
            let name = rp.rsplit('/').next().unwrap_or(&rp).to_string();
            progress(done, total, &name);
            let id = file_id(&domain, &rp);
            let src = self.blob(&id);
            if !src.exists() {
                missing += 1;
                continue;
            }
            let parent = target.parent().unwrap_or(dest);
            std::fs::create_dir_all(parent)
                .map_err(|e| format!("Could not create {}: {e}", parent.display()))?;
            let file_name = target
                .file_name()
                .map(|n| n.to_string_lossy().to_string())
                .unwrap_or_else(|| "_".into());
            let target = unique_local(parent, &file_name);
            let part = target.with_file_name(format!("{file_name}.idevicex-part"));
            let r = self.copy_one(&src, &part, &meta, cancel, &mut |n| {
                done += n;
                progress(done, total, &name);
            });
            if let Err(e) = r {
                let _ = std::fs::remove_file(&part);
                return Err(e);
            }
            std::fs::rename(&part, &target)
                .map_err(|e| format!("Could not save {}: {e}", target.display()))?;
            copied += 1;
        }
        progress(total, total, "");
        Ok((copied, done, missing))
    }

    fn copy_one(
        &self,
        src: &Path,
        out_path: &Path,
        meta: &Meta,
        cancel: &CancellationToken,
        step: &mut dyn FnMut(u64),
    ) -> Result<(), String> {
        let mut out = std::fs::File::create(out_path)
            .map_err(|e| format!("Could not write {}: {e}", out_path.display()))?;
        self.copy_into(src, &mut out, meta, cancel, step)
            .map_err(|e| e.replace("{out}", &out_path.display().to_string()))
    }

    /// Copies one backup file into `out`, decrypting it when the backup is encrypted.
    fn copy_into(
        &self,
        src: &Path,
        out: &mut dyn Write,
        meta: &Meta,
        cancel: &CancellationToken,
        step: &mut dyn FnMut(u64),
    ) -> Result<(), String> {
        let read_err = |e: std::io::Error| format!("Could not read {}: {e}", src.display());
        let write_err = |e: std::io::Error| format!("Could not write {{out}}: {e}");
        let mut input = std::fs::File::open(src).map_err(read_err)?;
        let mut dec = match &self.keys {
            None => None,
            Some(keys) => {
                let wrapped = meta
                    .key
                    .as_ref()
                    .ok_or("A file in the backup has no key.")?;
                let class = le_u32(wrapped).ok_or("A file key in the backup is damaged.")?;
                let class_key = keys
                    .get(&class)
                    .ok_or("A file in the backup uses a key this password does not unlock.")?;
                let key = unwrap_key(class_key, &wrapped[4..])
                    .ok_or("A file key in the backup is damaged.")?;
                Some(new_dec(&key)?)
            }
        };
        let mut left = meta.size;
        let mut buf = vec![0u8; CHUNK];
        loop {
            if cancel.is_cancelled() {
                return Err(CANCELLED.into());
            }
            let n = read_full(&mut input, &mut buf).map_err(read_err)?;
            if n == 0 {
                break;
            }
            let chunk = &mut buf[..n];
            let keep = match dec.as_mut() {
                Some(d) => {
                    if n % 16 != 0 {
                        return Err(format!("{} is damaged.", src.display()));
                    }
                    cbc_decrypt(d, chunk);
                    // Encrypted files end with padding; the record holds the real size.
                    (left.min(n as u64)) as usize
                }
                None => n,
            };
            out.write_all(&chunk[..keep]).map_err(write_err)?;
            left = left.saturating_sub(keep as u64);
            step(keep as u64);
        }
        out.flush().map_err(write_err)
    }
}

/// Reads Manifest.mbdb (iOS 5 to 10.1) into an in-memory Files table shaped like Manifest.db's,
/// with each record stored as a small plist that `parse_meta` reads.
pub fn mbdb_files(data: &[u8]) -> Result<Connection, String> {
    let damaged = || "The backup's file list (Manifest.mbdb) is damaged.".to_string();
    if !data.starts_with(b"mbdb\x05\x00") {
        return Err(damaged());
    }
    let mut at = 6;
    let bytes = |at: &mut usize, n: usize| -> Option<&[u8]> {
        let b = data.get(*at..at.checked_add(n)?)?;
        *at += n;
        Some(b)
    };
    let string = |at: &mut usize| -> Option<Vec<u8>> {
        let n = u16::from_be_bytes(bytes(at, 2)?.try_into().ok()?);
        if n == 0xFFFF { Some(vec![]) } else { Some(bytes(at, n as usize)?.to_vec()) }
    };
    let num = |at: &mut usize, n: usize| -> Option<u64> { Some(bytes(at, n)?.iter().fold(0u64, |a, b| (a << 8) | *b as u64)) };
    let db = Connection::open_in_memory().map_err(|e| e.to_string())?;
    db.execute_batch(
        "CREATE TABLE Files (fileID TEXT, domain TEXT, relativePath TEXT, flags INTEGER, file BLOB); BEGIN;",
    )
    .map_err(|e| e.to_string())?;
    {
        let mut st = db.prepare("INSERT INTO Files VALUES (?1, ?2, ?3, ?4, ?5)").map_err(|e| e.to_string())?;
        while at < data.len() {
            let mut rec = || -> Option<(String, String, i64, Vec<u8>)> {
                let domain = String::from_utf8_lossy(&string(&mut at)?).into_owned();
                let path = String::from_utf8_lossy(&string(&mut at)?).into_owned();
                string(&mut at)?; // link target
                string(&mut at)?; // data hash
                let key = string(&mut at)?;
                let mode = num(&mut at, 2)?;
                num(&mut at, 8)?; // inode
                num(&mut at, 8)?; // user and group
                let modified = num(&mut at, 4)?;
                num(&mut at, 8)?; // accessed and created
                let size = num(&mut at, 8)?;
                num(&mut at, 1)?; // protection class
                for _ in 0..num(&mut at, 1)? {
                    string(&mut at)?;
                    string(&mut at)?;
                }
                let flags = match mode & 0xF000 {
                    0x4000 => 2,
                    0xA000 => 4,
                    _ => 1,
                };
                let mut root = plist::Dictionary::new();
                root.insert("Size".into(), Value::Integer(size.into()));
                root.insert("LastModified".into(), Value::Integer(modified.into()));
                if !key.is_empty() {
                    root.insert("EncryptionKey".into(), Value::Data(key));
                }
                let mut top = plist::Dictionary::new();
                top.insert("root".into(), Value::Dictionary(root));
                let mut d = plist::Dictionary::new();
                d.insert("$top".into(), Value::Dictionary(top));
                let mut blob = Vec::new();
                Value::Dictionary(d).to_writer_binary(&mut blob).ok()?;
                Some((domain, path, flags, blob))
            };
            let (domain, path, flags, blob) = rec().ok_or_else(damaged)?;
            st.execute(params![file_id(&domain, &path), domain, path, flags, blob]).map_err(|e| e.to_string())?;
        }
    }
    db.execute_batch("COMMIT; CREATE INDEX files_domain ON Files(domain, relativePath);").map_err(|e| e.to_string())?;
    Ok(db)
}

/// Opens an SQLite database held in memory, read-only, after applying its write-ahead log if given.
pub fn db_from_bytes(
    mut data: Vec<u8>,
    wal: Option<&[u8]>,
    name: &str,
) -> Result<Connection, String> {
    if data.len() < 100 || !data.starts_with(b"SQLite format 3\0") {
        return Err(format!("{name} is not a readable database."));
    }
    if let Some(w) = wal {
        apply_wal(&mut data, w);
    }
    // Mark it as a plain (rollback journal) database so SQLite reads it from memory as is.
    data[18] = 1;
    data[19] = 1;
    let mut c = Connection::open_in_memory().map_err(|e| e.to_string())?;
    let len = data.len();
    c.deserialize_read_exact(MAIN_DB, &data[..], len, true)
        .map_err(|e| format!("Could not open {name}: {e}"))?;
    Ok(c)
}

/// Applies the committed frames of an SQLite write-ahead log to a database image, in memory.
/// Frames from an older log (different salt) and frames after the last commit are ignored.
pub fn apply_wal(db: &mut Vec<u8>, wal: &[u8]) {
    let be = |b: &[u8], i: usize| u32::from_be_bytes(b[i..i + 4].try_into().unwrap());
    if wal.len() < 32 || db.len() < 100 || !matches!(be(wal, 0), 0x377f0682 | 0x377f0683) {
        return;
    }
    let page = be(wal, 8) as usize;
    let db_page = match u16::from_be_bytes([db[16], db[17]]) {
        1 => 65536,
        n => n as usize,
    };
    if page == 0 || page != db_page {
        return;
    }
    let (salt1, salt2) = (be(wal, 16), be(wal, 20));
    let mut pending: Vec<(usize, &[u8])> = Vec::new();
    let mut at = 32;
    while at + 24 + page <= wal.len() {
        let f = &wal[at..at + 24];
        if be(f, 8) != salt1 || be(f, 12) != salt2 {
            break;
        }
        let pgno = be(f, 0) as usize;
        pending.push((pgno, &wal[at + 24..at + 24 + page]));
        let commit = be(f, 4) as usize;
        if commit > 0 {
            if db.len() < commit * page {
                db.resize(commit * page, 0);
            }
            for (n, bytes) in pending.drain(..) {
                if n >= 1 {
                    let start = (n - 1) * page;
                    if db.len() < start + page {
                        db.resize(start + page, 0);
                    }
                    db[start..start + page].copy_from_slice(bytes);
                }
            }
            db.truncate(commit * page);
        }
        at += 24 + page;
    }
}

/// Reads until the buffer is full or the file ends.
fn read_full(r: &mut impl Read, buf: &mut [u8]) -> std::io::Result<usize> {
    let mut n = 0;
    while n < buf.len() {
        match r.read(&mut buf[n..])? {
            0 => break,
            k => n += k,
        }
    }
    Ok(n)
}

/// A file's name in the backup folder: SHA-1 of "domain-relativePath", in hex.
pub fn file_id(domain: &str, path: &str) -> String {
    use sha1::Digest;
    let h = sha1::Sha1::digest(format!("{domain}-{path}").as_bytes());
    h.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use aes::cipher::{BlockEncryptMut, block_padding::Pkcs7};
    use plist::{Dictionary, Uid};

    type Enc = cbc::Encryptor<aes::Aes256>;

    fn encrypt(key: &[u8], data: &[u8]) -> Vec<u8> {
        let mut buf = data.to_vec();
        buf.resize(data.len() + 16, 0);
        let n = Enc::new_from_slices(key, &[0u8; 16])
            .unwrap()
            .encrypt_padded_mut::<Pkcs7>(&mut buf, data.len())
            .unwrap()
            .len();
        buf.truncate(n);
        buf
    }

    fn wrap(kek: &[u8], key: &[u8]) -> Vec<u8> {
        KekAes256::from(<[u8; 32]>::try_from(kek).unwrap())
            .wrap_vec(key)
            .unwrap()
    }

    fn record(size: u64, modified: i64, key: Option<Vec<u8>>) -> Vec<u8> {
        let mut root = Dictionary::new();
        root.insert("Size".into(), Value::Integer(size.into()));
        root.insert("LastModified".into(), Value::Integer(modified.into()));
        root.insert("ProtectionClass".into(), Value::Integer(3.into()));
        root.insert("$class".into(), Value::Uid(Uid::new(3)));
        let mut key_obj = Dictionary::new();
        if let Some(k) = key {
            root.insert("EncryptionKey".into(), Value::Uid(Uid::new(2)));
            key_obj.insert("NS.data".into(), Value::Data(k));
        }
        let mut class = Dictionary::new();
        class.insert("$classname".into(), Value::String("MBFile".into()));
        let mut top = Dictionary::new();
        top.insert("root".into(), Value::Uid(Uid::new(1)));
        let mut d = Dictionary::new();
        d.insert("$archiver".into(), Value::String("NSKeyedArchiver".into()));
        d.insert("$version".into(), Value::Integer(100000.into()));
        d.insert("$top".into(), Value::Dictionary(top));
        d.insert(
            "$objects".into(),
            Value::Array(vec![
                Value::String("$null".into()),
                Value::Dictionary(root),
                Value::Dictionary(key_obj),
                Value::Dictionary(class),
            ]),
        );
        let mut out = Vec::new();
        Value::Dictionary(d).to_writer_binary(&mut out).unwrap();
        out
    }

    fn tlv(out: &mut Vec<u8>, tag: &[u8; 4], val: &[u8]) {
        out.extend_from_slice(tag);
        out.extend_from_slice(&(val.len() as u32).to_be_bytes());
        out.extend_from_slice(val);
    }

    thread_local! {
        static SEED: std::cell::Cell<u8> = const { std::cell::Cell::new(0) };
        static WAL_MANIFEST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    }

    /// Makes the next fixtures write Manifest.db marked as WAL mode, as newer iOS does.
    fn with_wal_manifest(on: bool) {
        WAL_MANIFEST.with(|w| w.set(on));
    }

    /// Runs `f` with fixtures whose class keys differ from the default ones, as two real
    /// backups' keys do.
    pub(crate) fn with_seed<T>(seed: u8, f: impl FnOnce() -> T) -> T {
        SEED.with(|s| s.set(seed));
        let r = f();
        SEED.with(|s| s.set(0));
        r
    }

    fn class_key(c: u32) -> Vec<u8> {
        let seed = SEED.with(|s| s.get());
        (0..32)
            .map(|i| (i as u8).wrapping_mul(7).wrapping_add(c as u8) ^ seed.wrapping_mul(29))
            .collect()
    }

    /// Writes a backup in Apple's layout. With a password, it is encrypted the way iOS does it.
    pub(crate) fn make_backup(dir: &Path, files: &[(&str, &str, Vec<u8>)], password: Option<&str>) {
        make_backup_as(dir, files, password, false)
    }

    fn mbdb_string(out: &mut Vec<u8>, b: &[u8]) {
        if b.is_empty() {
            out.extend_from_slice(&[0xFF, 0xFF]);
        } else {
            out.extend_from_slice(&(b.len() as u16).to_be_bytes());
            out.extend_from_slice(b);
        }
    }

    fn mbdb_record(out: &mut Vec<u8>, domain: &str, path: &str, mode: u16, size: u64, key: &[u8]) {
        mbdb_string(out, domain.as_bytes());
        mbdb_string(out, path.as_bytes());
        mbdb_string(out, b"");
        mbdb_string(out, &[7u8; 20]);
        mbdb_string(out, key);
        out.extend_from_slice(&mode.to_be_bytes());
        out.extend_from_slice(&[0u8; 16]); // inode, user, group
        out.extend_from_slice(&1_700_000_000u32.to_be_bytes());
        out.extend_from_slice(&[0u8; 8]); // accessed, created
        out.extend_from_slice(&size.to_be_bytes());
        out.push(3);
        out.push(1);
        mbdb_string(out, b"com.apple.backup.test");
        mbdb_string(out, b"x");
    }

    /// With `old`, writes the layout of iOS 9 and earlier: Manifest.mbdb, files directly in the folder.
    pub(crate) fn make_backup_as(dir: &Path, files: &[(&str, &str, Vec<u8>)], password: Option<&str>, old: bool) {
        let mut info = Dictionary::new();
        info.insert("Device Name".into(), Value::String("Test iPhone".into()));
        Value::Dictionary(info)
            .to_file_xml(dir.join("Info.plist"))
            .unwrap();

        let mut kb = Vec::new();
        let salt = [5u8; 20];
        let dpsl = [9u8; 20];
        tlv(&mut kb, b"VERS", &4u32.to_be_bytes());
        tlv(&mut kb, b"TYPE", &1u32.to_be_bytes());
        tlv(&mut kb, b"UUID", &[1u8; 16]);
        tlv(&mut kb, b"HMCK", &[0u8; 40]);
        tlv(&mut kb, b"WRAP", &0u32.to_be_bytes());
        tlv(&mut kb, b"SALT", &salt);
        tlv(&mut kb, b"ITER", &10u32.to_be_bytes());
        tlv(&mut kb, b"DPWT", &1u32.to_be_bytes());
        tlv(&mut kb, b"DPIC", &10u32.to_be_bytes());
        tlv(&mut kb, b"DPSL", &dpsl);
        let pk = password.map(|p| {
            passcode_key(
                &Keybag {
                    salt: salt.to_vec(),
                    iter: 10,
                    dpsl: Some(dpsl.to_vec()),
                    dpic: 10,
                    classes: vec![],
                },
                p,
            )
        });
        if let Some(pk) = pk {
            for c in 1..=4u32 {
                tlv(&mut kb, b"UUID", &[c as u8; 16]);
                tlv(&mut kb, b"CLAS", &c.to_be_bytes());
                tlv(&mut kb, b"WRAP", &2u32.to_be_bytes());
                tlv(&mut kb, b"KTYP", &0u32.to_be_bytes());
                tlv(&mut kb, b"WPKY", &wrap(&pk, &class_key(c)));
            }
        }

        let db_path = dir.join("build.db");
        let mut mbdb = b"mbdb\x05\x00".to_vec();
        {
            let db = Connection::open(&db_path).unwrap();
            db.execute_batch(
                "CREATE TABLE Files (fileID TEXT PRIMARY KEY, domain TEXT, relativePath TEXT, flags INTEGER, file BLOB);",
            )
            .unwrap();
            let mut domains: Vec<&str> = files.iter().map(|f| f.0).collect();
            domains.sort();
            domains.dedup();
            for d in domains {
                mbdb_record(&mut mbdb, d, "", 0o040755, 0, b"");
                db.execute(
                    "INSERT INTO Files VALUES (?1, ?2, '', 2, ?3)",
                    params![file_id(d, ""), d, record(0, 0, None)],
                )
                .unwrap();
            }
            for (i, (domain, path, data)) in files.iter().enumerate() {
                let id = file_id(domain, path);
                let (stored, key) = match password {
                    Some(_) => {
                        let fk: Vec<u8> = (0..32).map(|b| (b as u8) ^ (i as u8 + 1)).collect();
                        let mut wrapped = 3u32.to_le_bytes().to_vec();
                        wrapped.extend(wrap(&class_key(3), &fk));
                        (encrypt(&fk, data), Some(wrapped))
                    }
                    None => (data.clone(), None),
                };
                if old {
                    std::fs::write(dir.join(&id), stored).unwrap();
                    let k = key.clone().unwrap_or_default();
                    mbdb_record(&mut mbdb, domain, path, 0o100644, data.len() as u64, &k);
                } else {
                    std::fs::create_dir_all(dir.join(&id[..2])).unwrap();
                    std::fs::write(dir.join(&id[..2]).join(&id), stored).unwrap();
                }
                db.execute(
                    "INSERT INTO Files VALUES (?1, ?2, ?3, 1, ?4)",
                    params![
                        id,
                        domain,
                        path,
                        record(data.len() as u64, 1_700_000_000, key)
                    ],
                )
                .unwrap();
            }
        }
        let mut db_bytes = std::fs::read(&db_path).unwrap();
        if WAL_MANIFEST.with(|w| w.get()) {
            db_bytes[18] = 2;
            db_bytes[19] = 2;
        }
        std::fs::remove_file(&db_path).unwrap();

        let mut manifest = Dictionary::new();
        manifest.insert("IsEncrypted".into(), Value::Boolean(password.is_some()));
        manifest.insert("BackupKeyBag".into(), Value::Data(kb));
        if old {
            std::fs::write(dir.join("Manifest.mbdb"), mbdb).unwrap();
        } else if password.is_some() {
            let mk = [0x33u8; 32];
            let mut wrapped = 4u32.to_le_bytes().to_vec();
            wrapped.extend(wrap(&class_key(4), &mk));
            manifest.insert("ManifestKey".into(), Value::Data(wrapped));
            std::fs::write(dir.join("Manifest.db"), encrypt(&mk, &db_bytes)).unwrap();
        } else {
            std::fs::write(dir.join("Manifest.db"), db_bytes).unwrap();
        }
        Value::Dictionary(manifest)
            .to_file_binary(dir.join("Manifest.plist"))
            .unwrap();
    }

    fn sample() -> Vec<(&'static str, &'static str, Vec<u8>)> {
        vec![
            (
                "CameraRollDomain",
                "Media/DCIM/100APPLE/IMG_0001.JPG",
                b"jpeg bytes".to_vec(),
            ),
            (
                "HomeDomain",
                "Library/SMS/sms.db",
                (0..70_000u32).map(|i| (i % 251) as u8).collect(),
            ),
            ("HomeDomain", "Library/Notes/empty.txt", Vec::new()),
            ("HomeDomain", "Library/exact16.bin", vec![7u8; 16]),
            (
                "HomeDomain",
                "Library/big.bin",
                (0..(CHUNK as u32 + 5)).map(|i| (i % 13) as u8).collect(),
            ),
            (
                "AppDomain-net.whatsapp.WhatsApp",
                "Documents/ChatStorage.sqlite",
                b"chats".to_vec(),
            ),
        ]
    }

    fn export_all(s: &Session, items: &[(String, String)], dest: &Path) -> (u64, u64, u64) {
        s.export(items, dest, &CancellationToken::new(), &|_, _, _| {})
            .unwrap()
    }

    fn check_contents(s: &Session) {
        let out = tempfile::tempdir().unwrap();
        export_all(s, &[("HomeDomain".into(), "".into())], out.path());
        for (d, p, data) in sample().into_iter().filter(|f| f.0 == "HomeDomain") {
            let got = std::fs::read(out.path().join("Home").join(p)).unwrap();
            assert_eq!(got, data, "{d} {p}");
        }
    }

    #[test]
    fn aes_key_wrap_matches_rfc_3394() {
        let kek: Vec<u8> = (0u8..32).collect();
        let wrapped =
            hex("28C9F404C4B810F4CBCCB35CFB87F8263F5786E2D80ED326CBC7F0E71A99F43BFB988B9B7A02DD21");
        assert_eq!(
            unwrap_key(&kek, &wrapped).unwrap(),
            hex("00112233445566778899AABBCCDDEEFF000102030405060708090A0B0C0D0E0F")
        );
    }

    fn hex(s: &str) -> Vec<u8> {
        (0..s.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap())
            .collect()
    }

    #[test]
    fn reads_a_plain_backup() {
        let dir = tempfile::tempdir().unwrap();
        make_backup(dir.path(), &sample(), None);
        let s = Session::open(dir.path(), None).unwrap();
        assert!(!s.encrypted);
        assert_eq!(s.device_name, "Test iPhone");
        assert_eq!(s.file_count(), 6);

        let top: Vec<String> = s
            .list("", "")
            .unwrap()
            .into_iter()
            .map(|e| e.name)
            .collect();
        assert_eq!(top, ["Apps", "Camera Roll", "Home"]);
        let apps = s.list("@apps", "").unwrap();
        assert_eq!(apps[0].name, "net.whatsapp.WhatsApp");
        let lib = s.list("HomeDomain", "Library").unwrap();
        let names: Vec<(&str, bool)> = lib.iter().map(|e| (e.name.as_str(), e.is_dir)).collect();
        assert_eq!(
            names,
            [
                ("Notes", true),
                ("SMS", true),
                ("big.bin", false),
                ("exact16.bin", false)
            ]
        );
        assert_eq!(lib[3].size, 16);
        assert_eq!(lib[3].modified, 1_700_000_000_000);
        check_contents(&s);
    }

    #[test]
    fn unlocks_an_encrypted_backup() {
        let dir = tempfile::tempdir().unwrap();
        make_backup(dir.path(), &sample(), Some("correct horse"));
        assert_eq!(
            Session::open(dir.path(), None).err().unwrap(),
            PASSWORD_NEEDED
        );
        assert_eq!(
            Session::open(dir.path(), Some("wrong")).err().unwrap(),
            WRONG_PASSWORD
        );
        let s = Session::open(dir.path(), Some("correct horse")).unwrap();
        assert!(s.encrypted);
        assert_eq!(s.file_count(), 6);
        check_contents(&s);
        // Files are never left decrypted in the backup folder.
        let id = file_id("HomeDomain", "Library/SMS/sms.db");
        assert_ne!(
            std::fs::read(dir.path().join(&id[..2]).join(&id)).unwrap(),
            sample()[1].2
        );
    }

    /// Newer iOS writes Manifest.db in WAL mode (header bytes 18 and 19 are 2). An in-memory copy
    /// in WAL mode cannot be opened: SQLite says "unable to open database file".
    #[test]
    fn reads_a_manifest_in_wal_mode() {
        for pw in [None, Some("pw")] {
            let dir = tempfile::tempdir().unwrap();
            make_backup_as(dir.path(), &sample(), pw, false);
            let path = dir.path().join("Manifest.db");
            if pw.is_none() {
                let mut b = std::fs::read(&path).unwrap();
                b[18] = 2;
                b[19] = 2;
                std::fs::write(&path, b).unwrap();
            } else {
                with_wal_manifest(true);
                make_backup_as(dir.path(), &sample(), pw, false);
                with_wal_manifest(false);
            }
            let s = Session::open(dir.path(), pw).unwrap();
            assert_eq!(s.file_count(), 6);
            assert_eq!(s.list("", "").unwrap().len(), 3);
            check_contents(&s);
            // A working copy for partial restore saves back a file list that opens again.
            let e = Session::open_for_edit(dir.path(), pw).unwrap();
            e.save_manifest().unwrap();
            assert_eq!(Session::open(dir.path(), pw).unwrap().file_count(), 6);
        }
    }

    #[test]
    fn reads_old_backups_with_manifest_mbdb() {
        for pw in [None, Some("old horse")] {
            let dir = tempfile::tempdir().unwrap();
            make_backup_as(dir.path(), &sample(), pw, true);
            assert!(dir.path().join("Manifest.mbdb").exists() && !dir.path().join("Manifest.db").exists());
            if pw.is_some() {
                assert_eq!(Session::open(dir.path(), Some("wrong")).err().unwrap(), WRONG_PASSWORD);
            }
            let s = Session::open(dir.path(), pw).unwrap();
            assert_eq!(s.encrypted, pw.is_some());
            assert_eq!(s.file_count(), 6);
            let top: Vec<String> = s.list("", "").unwrap().into_iter().map(|e| e.name).collect();
            assert_eq!(top, ["Apps", "Camera Roll", "Home"]);
            let lib = s.list("HomeDomain", "Library").unwrap();
            assert_eq!(lib[3].size, 16);
            assert_eq!(lib[3].modified, 1_700_000_000_000);
            check_contents(&s);
        }
    }

    #[test]
    fn data_views_work_on_old_backups() {
        let dir = tempfile::tempdir().unwrap();
        let files = vec![(
            "HomeDomain",
            "Library/AddressBook/AddressBook.sqlitedb",
            crate::backupdata::tests::bytes_of(&crate::backupdata::tests::address_book()),
        )];
        make_backup_as(dir.path(), &files, Some("pw"), true);
        let s = Session::open(dir.path(), Some("pw")).unwrap();
        assert_eq!(crate::backupdata::contacts(&s).unwrap().len(), 3);
    }

    #[test]
    fn export_stays_inside_the_folder_and_never_overwrites() {
        let dir = tempfile::tempdir().unwrap();
        make_backup(
            dir.path(),
            &[
                ("HomeDomain", "../../escape.txt", b"x".to_vec()),
                ("HomeDomain", "a/CON", b"y".to_vec()),
            ],
            None,
        );
        let s = Session::open(dir.path(), None).unwrap();
        let out = tempfile::tempdir().unwrap();
        let dest = out.path().join("dest");
        std::fs::create_dir(&dest).unwrap();
        let items = [("HomeDomain".to_string(), String::new())];
        assert_eq!(export_all(&s, &items, &dest), (2, 2, 0));
        assert_eq!(
            std::fs::read(dest.join("Home/_/_/escape.txt")).unwrap(),
            b"x"
        );
        assert_eq!(std::fs::read(dest.join("Home/a/_CON")).unwrap(), b"y");
        export_all(&s, &items, &dest);
        assert!(dest.join("Home (2)/a/_CON").exists());
        assert_eq!(
            std::fs::read_dir(out.path()).unwrap().count(),
            1,
            "nothing written beside dest"
        );
        // A single file is saved under its own name.
        export_all(&s, &[("HomeDomain".into(), "a/CON".into())], &dest);
        assert_eq!(std::fs::read(dest.join("_CON")).unwrap(), b"y");
    }

    #[test]
    fn missing_files_are_counted_not_fatal() {
        let dir = tempfile::tempdir().unwrap();
        make_backup(dir.path(), &sample(), None);
        let id = file_id("CameraRollDomain", "Media/DCIM/100APPLE/IMG_0001.JPG");
        std::fs::remove_file(dir.path().join(&id[..2]).join(&id)).unwrap();
        let s = Session::open(dir.path(), None).unwrap();
        let out = tempfile::tempdir().unwrap();
        let (copied, _, missing) =
            export_all(&s, &[("CameraRollDomain".into(), "".into())], out.path());
        assert_eq!((copied, missing), (0, 1));
    }

    #[test]
    fn names() {
        assert_eq!(friendly("CameraRollDomain"), "Camera Roll");
        assert_eq!(friendly("SystemPreferencesDomain"), "System Preferences");
        assert_eq!(
            domain_name("AppDomainGroup-group.net.whatsapp"),
            "group.net.whatsapp"
        );
        assert_eq!(safe_name(".."), "_");
        assert_eq!(safe_name("a:b?"), "a_b_");
        assert_eq!(safe_name("lpt1.txt"), "_lpt1.txt");
        assert_eq!(safe_name(".hidden"), ".hidden");
    }

    /// Writes an encrypted demo backup with made-up data, for trying the app without a device.
    /// Run: IDEVICEX_DEMO_DIR=<backup folder> cargo test --lib write_demo_backup -- --ignored
    /// The password is `demo-password`.
    #[test]
    #[ignore]
    fn write_demo_backup() {
        let root =
            PathBuf::from(std::env::var("IDEVICEX_DEMO_DIR").expect("set IDEVICEX_DEMO_DIR"));
        let dir = root.join("00008110-000A1B2C3D4E5F6A");
        std::fs::create_dir_all(&dir).unwrap();
        let text = |s: &str| s.as_bytes().to_vec();
        let blob = |n: usize, seed: u8| {
            (0..n)
                .map(|i| (i as u8).wrapping_mul(31).wrapping_add(seed))
                .collect::<Vec<u8>>()
        };
        let files = vec![
            (
                "CameraRollDomain",
                "Media/DCIM/100APPLE/IMG_0412.HEIC",
                blob(2_418_000, 1),
            ),
            (
                "CameraRollDomain",
                "Media/DCIM/100APPLE/IMG_0413.HEIC",
                blob(2_207_500, 2),
            ),
            (
                "CameraRollDomain",
                "Media/DCIM/100APPLE/IMG_0414.MOV",
                blob(9_830_400, 3),
            ),
            (
                "CameraRollDomain",
                "Media/PhotoData/Photos.sqlite",
                blob(1_310_720, 4),
            ),
            (
                "HomeDomain",
                "Library/SMS/sms.db",
                crate::backupdata::tests::bytes_of(&crate::backupdata::tests::sms()),
            ),
            (
                "HomeDomain",
                "Library/AddressBook/AddressBook.sqlitedb",
                crate::backupdata::tests::bytes_of(&crate::backupdata::tests::address_book()),
            ),
            (
                "MediaDomain",
                "Library/SMS/Attachments/ab/01/X/IMG_0001.JPG",
                blob(48_000, 6),
            ),
            (
                "HomeDomain",
                "Library/Calendar/Calendar.sqlitedb",
                blob(655_360, 7),
            ),
            (
                "HomeDomain",
                "Library/CallHistoryDB/CallHistory.storedata",
                blob(212_992, 8),
            ),
            (
                "HomeDomain",
                "Library/Safari/History.db",
                blob(1_048_576, 9),
            ),
            (
                "HomeDomain",
                "Library/Safari/Bookmarks.db",
                blob(98_304, 10),
            ),
            (
                "HomeDomain",
                "Library/Preferences/com.apple.Preferences.plist",
                text("<plist/>"),
            ),
            (
                "HomeDomain",
                "Media/Recordings/Walk to the station.m4a",
                blob(1_843_200, 11),
            ),
            (
                "HomeDomain",
                "Media/Recordings/Kitchen ideas.m4a",
                blob(921_600, 12),
            ),
            (
                "AppDomain-com.example.journal",
                "Documents/Journal.sqlite",
                blob(512_000, 13),
            ),
            (
                "AppDomain-com.example.journal",
                "Documents/Attachments/garden.jpg",
                blob(1_200_000, 14),
            ),
            (
                "AppDomain-org.example.recipes",
                "Library/Application Support/recipes.json",
                text("{\"recipes\": []}"),
            ),
            (
                "AppDomainGroup-group.com.example.journal",
                "Shared/settings.plist",
                text("<plist/>"),
            ),
            ("KeychainDomain", "keychain-backup.plist", blob(65_536, 15)),
            (
                "WirelessDomain",
                "Library/Preferences/com.apple.commcenter.plist",
                text("<plist/>"),
            ),
        ];
        make_backup(&dir, &files, Some("demo-password"));
        let mut info = Dictionary::new();
        for (k, v) in [
            ("Device Name", "Sam's iPhone"),
            ("Display Name", "Sam's iPhone"),
            ("Product Type", "iPhone15,2"),
            ("Product Version", "18.2"),
            ("Target Identifier", "00008110-000A1B2C3D4E5F6A"),
        ] {
            info.insert(k.into(), Value::String(v.into()));
        }
        let date =
            std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_796_800_000);
        info.insert("Last Backup Date".into(), Value::Date(date.into()));
        Value::Dictionary(info)
            .to_file_xml(dir.join("Info.plist"))
            .unwrap();
    }
}
