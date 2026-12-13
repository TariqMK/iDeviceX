// Verifies a backup: every file in its file list is in the backup folder, has the size the list
// records, and, in an encrypted backup, has a key the password unlocks and an end that decrypts
// correctly. Reads only; never changes the backup. Fast: it reads the last block of each file,
// not the whole file.

use serde::Serialize;
use tokio_util::sync::CancellationToken;

use crate::backupread::{Session, last_block_ok, parse_meta, unwrap_file_key};
use crate::ops::CANCELLED;

/// Problem files listed by name, at most this many per kind of problem.
const LISTED: usize = 20;

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub files: u64,
    pub bytes: u64,
    /// Listed in the file list but not in the backup folder.
    pub missing: u64,
    /// In the folder, but not the size the file list records.
    pub wrong_size: u64,
    /// Encrypted files whose key does not unlock, or whose data does not decrypt.
    pub unreadable: u64,
    /// The first problem files, as "domain/path: problem".
    pub examples: Vec<String>,
}

impl Report {
    pub fn problems(&self) -> u64 {
        self.missing + self.wrong_size + self.unreadable
    }

    /// One line for the user.
    pub fn summary(&self) -> String {
        if self.problems() == 0 {
            return format!("Verified: all {} files are complete.", group(self.files));
        }
        let mut parts = Vec::new();
        if self.missing > 0 {
            parts.push(format!("{} missing", group(self.missing)));
        }
        if self.wrong_size > 0 {
            parts.push(format!("{} the wrong size", group(self.wrong_size)));
        }
        if self.unreadable > 0 {
            parts.push(format!("{} that cannot be decrypted", group(self.unreadable)));
        }
        format!(
            "Verified {} files: {}. View Logs lists them. The rest of the backup can still be opened.",
            group(self.files),
            parts.join(", ")
        )
    }
}

/// 182406 becomes "182,406".
fn group(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn verify(
    s: &Session,
    cancel: &CancellationToken,
    progress: &dyn Fn(u64, u64, &str),
) -> Result<Report, String> {
    let files = s.all_files()?;
    let total = files.len() as u64;
    let mut r = Report::default();
    for (i, (domain, path, record)) in files.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(CANCELLED.into());
        }
        if i % 500 == 0 {
            progress(i as u64, total, "Checking files…");
        }
        r.files += 1;
        let meta = parse_meta(record);
        r.bytes += meta.size;
        let problem = |r: &mut Report, what: &str| {
            if r.examples.len() < LISTED * 3 {
                r.examples.push(format!("{domain}/{path}: {what}"));
            }
        };
        let blob = s.blob_of(domain, path);
        let Ok(md) = std::fs::metadata(&blob) else {
            // Empty files may be listed without data.
            if meta.size > 0 {
                r.missing += 1;
                problem(&mut r, "missing");
            }
            continue;
        };
        let len = md.len();
        match (s.encrypted, &meta.key) {
            (false, _) => {
                if len != meta.size {
                    r.wrong_size += 1;
                    problem(&mut r, &format!("{len} bytes, expected {}", meta.size));
                }
            }
            (true, None) => {
                if meta.size > 0 {
                    r.unreadable += 1;
                    problem(&mut r, "no key");
                }
            }
            (true, Some(wrapped)) => {
                // Encrypted data is padded to the next 16 bytes, by up to one full block.
                if len % 16 != 0 || len < meta.size || len - meta.size > 16 {
                    r.wrong_size += 1;
                    problem(&mut r, &format!("{len} bytes, expected about {}", meta.size));
                    continue;
                }
                let key = wrapped
                    .get(..4)
                    .map(|c| u32::from_le_bytes(c.try_into().unwrap()))
                    .and_then(|c| s.class_key(c))
                    .and_then(|k| unwrap_file_key(k, &wrapped[4..]));
                let Some(key) = key else {
                    r.unreadable += 1;
                    problem(&mut r, "its key does not unlock");
                    continue;
                };
                // With a full block of padding, the end must decrypt to valid padding.
                if len > meta.size && len - meta.size <= 16 && !last_block_ok(&key, &blob).unwrap_or(false) {
                    r.unreadable += 1;
                    problem(&mut r, "does not decrypt");
                }
            }
        }
    }
    progress(total, total, "");
    for e in &r.examples {
        log::warn!("Backup check: {e}");
    }
    log::info!(
        "Backup check: {} files, {} bytes, {} missing, {} wrong size, {} unreadable",
        r.files, r.bytes, r.missing, r.wrong_size, r.unreadable
    );
    Ok(r)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backupread::file_id;
    use crate::backupread::tests::make_backup;

    fn files() -> Vec<(&'static str, &'static str, Vec<u8>)> {
        vec![
            ("HomeDomain", "Library/a.db", vec![1u8; 100]),
            ("HomeDomain", "Library/exact16.bin", vec![2u8; 16]),
            ("MediaDomain", "Media/DCIM/IMG_1.JPG", vec![3u8; 70_000]),
        ]
    }

    fn blob(dir: &std::path::Path, domain: &str, path: &str) -> std::path::PathBuf {
        let id = file_id(domain, path);
        dir.join(&id[..2]).join(&id)
    }

    #[test]
    fn a_whole_backup_verifies() {
        for pw in [None, Some("pw")] {
            let d = tempfile::tempdir().unwrap();
            make_backup(d.path(), &files(), pw);
            let s = Session::open(d.path(), pw).unwrap();
            let r = verify(&s, &CancellationToken::new(), &|_, _, _| {}).unwrap();
            assert_eq!(r.problems(), 0, "{r:?}");
            assert_eq!(r.files, 3);
            assert_eq!(r.bytes, 70_116);
            assert_eq!(r.summary(), "Verified: all 3 files are complete.");
        }
    }

    #[test]
    fn finds_missing_cut_and_damaged_files() {
        for pw in [None, Some("pw")] {
            let d = tempfile::tempdir().unwrap();
            make_backup(d.path(), &files(), pw);
            std::fs::remove_file(blob(d.path(), "HomeDomain", "Library/a.db")).unwrap();
            let img = blob(d.path(), "MediaDomain", "Media/DCIM/IMG_1.JPG");
            let mut b = std::fs::read(&img).unwrap();
            if pw.is_some() {
                // Damage the last block: the end no longer decrypts to valid padding.
                let n = b.len();
                b[n - 1] ^= 0x5a;
            } else {
                b.truncate(1000);
            }
            std::fs::write(&img, b).unwrap();
            let s = Session::open(d.path(), pw).unwrap();
            let r = verify(&s, &CancellationToken::new(), &|_, _, _| {}).unwrap();
            assert_eq!(r.missing, 1);
            if pw.is_some() {
                assert_eq!((r.wrong_size, r.unreadable), (0, 1), "{r:?}");
            } else {
                assert_eq!((r.wrong_size, r.unreadable), (1, 0), "{r:?}");
            }
            assert!(r.examples.iter().any(|e| e.starts_with("HomeDomain/Library/a.db: missing")));
            assert!(r.summary().contains("1 missing"));
            // The backup itself is never changed by a check.
            assert!(!blob(d.path(), "HomeDomain", "Library/a.db").exists());
        }
    }

    #[test]
    fn groups_thousands() {
        assert_eq!(group(182_406), "182,406");
        assert_eq!(group(7), "7");
        assert_eq!(group(1_000_000), "1,000,000");
    }
}
