// Reads Notes from an open backup: NoteStore.sqlite (iOS 9 and later, note text in gzipped
// protobuf) or the old notes.sqlite (HTML bodies). Exports notes as text, HTML and PDF.
// Locked notes stay locked: their text is encrypted with the note's own password.

use rusqlite::types::Value as Sql;
use serde::Serialize;
use std::io::Read;
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

use crate::backupdata::{col, columns, html_escape, local, text};
use crate::backupread::{Session, safe_name};
use crate::files::unique_local;
use crate::ops::CANCELLED;
use crate::records::{Range, apple_ms};

const NOTES_GROUP: &str = "AppDomainGroup-group.com.apple.notes";
const NOTE_STORE: &str = "NoteStore.sqlite";
const OLD_DOMAIN: &str = "HomeDomain";
const OLD_NOTES: &str = "Library/Notes/notes.sqlite";

#[derive(Serialize, Clone, Debug)]
pub struct Note {
    pub id: i64,
    pub title: String,
    pub folder: String,
    pub created: i64,
    pub modified: i64,
    pub text: String,
    /// Protected with a note password: the text cannot be read.
    pub locked: bool,
    /// In Recently Deleted.
    pub deleted: bool,
}

fn store(s: &Session) -> Option<(String, String)> {
    if s.has_file(NOTES_GROUP, NOTE_STORE) {
        return Some((NOTES_GROUP.into(), NOTE_STORE.into()));
    }
    if let Some(f) = s.find(NOTE_STORE).into_iter().find(|(d, _)| d.contains("com.apple.notes")) {
        return Some(f);
    }
    if s.has_file(OLD_DOMAIN, OLD_NOTES) {
        return Some((OLD_DOMAIN.into(), OLD_NOTES.into()));
    }
    None
}

pub fn has_notes(s: &Session) -> bool {
    store(s).is_some()
}

// ---------- Protobuf ----------

fn varint(b: &[u8], at: &mut usize) -> Option<u64> {
    let mut v = 0u64;
    for shift in (0..64).step_by(7) {
        let byte = *b.get(*at)?;
        *at += 1;
        v |= ((byte & 0x7f) as u64) << shift;
        if byte & 0x80 == 0 {
            return Some(v);
        }
    }
    None
}

/// The first length-delimited field numbered `num` in a protobuf message.
fn field(b: &[u8], num: u64) -> Option<&[u8]> {
    let mut at = 0;
    while at < b.len() {
        let key = varint(b, &mut at)?;
        let (n, wire) = (key >> 3, key & 7);
        match wire {
            0 => {
                varint(b, &mut at)?;
            }
            1 => at += 8,
            5 => at += 4,
            2 => {
                let len = varint(b, &mut at)? as usize;
                let body = b.get(at..at.checked_add(len)?)?;
                if n == num {
                    return Some(body);
                }
                at += len;
            }
            _ => return None,
        }
    }
    None
}

/// The plain text of a note: ZDATA is gzip, holding NoteStoreProto.document(2).note(3).note_text(2).
pub fn note_text(data: &[u8]) -> Option<String> {
    let raw = if data.starts_with(&[0x1f, 0x8b]) {
        let mut out = Vec::new();
        flate2::read::GzDecoder::new(data).read_to_end(&mut out).ok()?;
        out
    } else {
        data.to_vec()
    };
    let t = field(field(field(&raw, 2)?, 3)?, 2)?;
    // U+FFFC marks an attachment (photo, drawing, table) inside the text.
    Some(String::from_utf8_lossy(t).replace('\u{fffc}', "[Attachment]"))
}

/// Text from the HTML bodies of old notes.
fn html_text(h: &str) -> String {
    let mut out = String::new();
    let mut tag = String::new();
    let mut in_tag = false;
    for c in h.chars() {
        match (in_tag, c) {
            (false, '<') => {
                in_tag = true;
                tag.clear();
            }
            (true, '>') => {
                in_tag = false;
                let t = tag.trim_start_matches('/').to_ascii_lowercase();
                let name = t.split(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or("");
                if ["br", "div", "p", "li", "tr", "h1", "h2", "h3"].contains(&name) && !out.ends_with('\n') {
                    out.push('\n');
                }
            }
            (true, c) => tag.push(c),
            (false, c) => out.push(c),
        }
    }
    out.replace("&nbsp;", " ")
        .replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&#39;", "'")
        .replace("&amp;", "&")
        .trim()
        .to_string()
}

fn first_line(t: &str) -> String {
    t.lines().map(str::trim).find(|l| !l.is_empty()).unwrap_or("New Note").chars().take(120).collect()
}

fn real(v: Sql) -> Option<f64> {
    match v {
        Sql::Real(r) => Some(r),
        Sql::Integer(i) => Some(i as f64),
        _ => None,
    }
}

pub fn notes(s: &Session) -> Result<Vec<Note>, String> {
    let (domain, path) = store(s).ok_or("This backup has no notes.")?;
    let db = s.open_db(&domain, &path)?;
    let db = db.lock().unwrap();
    let e = |e: rusqlite::Error| format!("Could not read notes: {e}");
    let mut out = Vec::new();

    if path.ends_with(NOTE_STORE) {
        let c = columns(&db, "ZICCLOUDSYNCINGOBJECT");
        let first = |names: &[&str], alias: &str| {
            names
                .iter()
                .find(|n| c.iter().any(|x| x.eq_ignore_ascii_case(n)))
                .map(|n| format!("{alias}.{n}"))
                .unwrap_or_else(|| "NULL".into())
        };
        let sql = format!(
            "SELECT n.Z_PK, {title}, {created}, {modified}, {locked}, {gone}, {ftitle}, {ftype}, d.ZDATA \
             FROM ZICCLOUDSYNCINGOBJECT n JOIN ZICNOTEDATA d ON d.ZNOTE = n.Z_PK \
             LEFT JOIN ZICCLOUDSYNCINGOBJECT f ON f.Z_PK = {folder}",
            title = first(&["ZTITLE1", "ZTITLE"], "n"),
            created = first(&["ZCREATIONDATE3", "ZCREATIONDATE1", "ZCREATIONDATE"], "n"),
            modified = first(&["ZMODIFICATIONDATE1", "ZMODIFICATIONDATE"], "n"),
            locked = col(&c, "ZISPASSWORDPROTECTED", "n"),
            gone = col(&c, "ZMARKEDFORDELETION", "n"),
            ftitle = first(&["ZTITLE2", "ZTITLE"], "f"),
            ftype = col(&c, "ZFOLDERTYPE", "f"),
            folder = first(&["ZFOLDER"], "n"),
        );
        let mut st = db.prepare(&sql).map_err(e)?;
        let rows = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    text(r.get(1)?),
                    real(r.get(2)?),
                    real(r.get(3)?),
                    r.get::<_, Option<i64>>(4)?.unwrap_or(0) != 0,
                    r.get::<_, Option<i64>>(5)?.unwrap_or(0) != 0,
                    text(r.get(6)?),
                    r.get::<_, Option<i64>>(7)?.unwrap_or(0),
                    r.get::<_, Option<Vec<u8>>>(8)?,
                ))
            })
            .map_err(e)?;
        for (id, title, created, modified, locked, gone, folder, ftype, data) in rows.filter_map(Result::ok) {
            if gone {
                continue;
            }
            let body = if locked {
                String::new()
            } else {
                data.as_deref().and_then(note_text).unwrap_or_default()
            };
            out.push(Note {
                id,
                title: title.unwrap_or_else(|| if locked { "Locked note".into() } else { first_line(&body) }),
                folder: folder.unwrap_or_else(|| "Notes".into()),
                created: apple_ms(created),
                modified: apple_ms(modified.or(created)),
                text: body,
                locked,
                // Folder type 1 is Recently Deleted.
                deleted: ftype == 1,
            });
        }
    } else {
        let c = columns(&db, "ZNOTE");
        let sql = format!(
            "SELECT n.Z_PK, {}, {}, {}, b.ZCONTENT FROM ZNOTE n LEFT JOIN ZNOTEBODY b ON b.ZOWNER = n.Z_PK",
            col(&c, "ZTITLE", "n"),
            col(&c, "ZCREATIONDATE", "n"),
            col(&c, "ZMODIFICATIONDATE", "n"),
        );
        let mut st = db.prepare(&sql).map_err(e)?;
        let rows = st
            .query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    text(r.get(1)?),
                    real(r.get(2)?),
                    real(r.get(3)?),
                    text(r.get(4)?),
                ))
            })
            .map_err(e)?;
        for (id, title, created, modified, body) in rows.filter_map(Result::ok) {
            let body = body.map(|h| html_text(&h)).unwrap_or_default();
            out.push(Note {
                id,
                title: title.unwrap_or_else(|| first_line(&body)),
                folder: "Notes".into(),
                created: apple_ms(created),
                modified: apple_ms(modified.or(created)),
                text: body,
                locked: false,
                deleted: false,
            });
        }
    }
    out.sort_by_key(|n| std::cmp::Reverse(n.modified));
    Ok(out)
}

fn when(ms: i64) -> String {
    local(ms).map(|d| d.format("%-d %B %Y at %H:%M").to_string()).unwrap_or_default()
}

pub fn meta_line(n: &Note) -> String {
    let mut parts = vec![n.folder.clone()];
    if n.modified > 0 {
        parts.push(format!("Edited {}", when(n.modified)));
    }
    if n.created > 0 && n.created != n.modified {
        parts.push(format!("Created {}", when(n.created)));
    }
    parts.join(" · ")
}

const LOCKED: &str = "This note is locked with a note password. iDeviceX cannot read locked notes.";

fn body(n: &Note) -> &str {
    if n.locked { LOCKED } else { &n.text }
}

pub fn note_txt(n: &Note) -> String {
    format!("{}\n{}\n\n{}\n", n.title, meta_line(n), body(n))
}

pub fn note_html(n: &Note, device: &str) -> String {
    format!(
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
<title>{t}</title><style>body{{font:16px/1.5 -apple-system,BlinkMacSystemFont,\"Segoe UI\",system-ui,sans-serif;margin:0;background:#fafafa;color:#171717}}\
main{{max-width:720px;margin:0 auto;padding:40px 24px}}h1{{font-size:24px;font-weight:600;margin:0}}.meta{{color:#737373;font-size:13px;margin:6px 0 28px}}\
.body{{white-space:pre-wrap;overflow-wrap:anywhere}}@media (prefers-color-scheme:dark){{body{{background:#141415;color:#ededed}}}}</style></head>\
<body><main><h1 dir=\"auto\">{t}</h1><p class=\"meta\">{m} · exported from a backup of {d} by iDeviceX</p><div class=\"body\" dir=\"auto\">{b}</div></main></body></html>\n",
        t = html_escape(&n.title),
        m = html_escape(&meta_line(n)),
        d = html_escape(device),
        b = html_escape(body(n)),
    )
}

pub fn note_pdf(n: &Note, fonts: &mut crate::pdf::Fonts) -> Result<Vec<u8>, String> {
    let mut w = crate::pdf::Writer::new(fonts, &n.title);
    w.heading(&n.title);
    w.meta(&meta_line(n));
    w.gap(10.0);
    w.paragraphs(body(n), 11.0);
    w.finish()
}

pub struct NoteFormats {
    pub txt: bool,
    pub html: bool,
    pub pdf: bool,
}

/// Exports notes into a new folder in `dest`, one folder per Notes folder and one file per
/// note and format. Returns (notes exported, the new folder).
pub fn export_notes(
    s: &Session,
    ids: &[i64],
    dest: &Path,
    f: &NoteFormats,
    range: Range,
    cancel: &CancellationToken,
    progress: &dyn Fn(u64, u64, &str),
) -> Result<(u64, PathBuf), String> {
    let all = notes(s)?;
    let picked: Vec<&Note> = all
        .iter()
        .filter(|n| ids.is_empty() || ids.contains(&n.id))
        .filter(|n| range.has(n.modified))
        .collect();
    let root = unique_local(dest, &safe_name(&format!("Notes - {}", s.device_name)));
    std::fs::create_dir_all(&root).map_err(|e| format!("Could not create {}: {e}", root.display()))?;
    let mut fonts = if f.pdf { Some(crate::pdf::Fonts::new()) } else { None };
    let total = picked.len() as u64;
    for (i, n) in picked.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(CANCELLED.into());
        }
        progress(i as u64, total, &n.title);
        let folder = if n.deleted { "Recently Deleted".to_string() } else { n.folder.clone() };
        let dir = root.join(safe_name(&folder));
        std::fs::create_dir_all(&dir).map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
        let base: String = safe_name(&n.title).chars().take(80).collect();
        let write = |ext: &str, body: &[u8]| {
            let p = unique_local(&dir, &format!("{base}.{ext}"));
            std::fs::write(&p, body).map_err(|e| format!("Could not write {}: {e}", p.display()))
        };
        if f.txt {
            write("txt", note_txt(n).as_bytes())?;
        }
        if f.html {
            write("html", note_html(n, &s.device_name).as_bytes())?;
        }
        if let Some(fonts) = fonts.as_mut() {
            write("pdf", &note_pdf(n, fonts)?)?;
        }
    }
    progress(total, total, "");
    Ok((total, root))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::backupdata::tests::bytes_of;
    use rusqlite::Connection;
    use std::io::Write;

    fn pb_len(num: u64, body: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut put = |mut v: u64| loop {
            let b = (v & 0x7f) as u8;
            v >>= 7;
            if v == 0 {
                out.push(b);
                break;
            }
            out.push(b | 0x80);
        };
        put(num << 3 | 2);
        put(body.len() as u64);
        out.extend_from_slice(body);
        out
    }

    pub fn note_data(t: &str) -> Vec<u8> {
        // version (field 1, varint) first, as Notes writes it, then document(2).note(3).text(2).
        let mut note = vec![0x08, 0x00];
        note.extend(pb_len(2, t.as_bytes()));
        note.extend(pb_len(5, b"\x08\x01")); // an attribute run, skipped
        let mut doc = vec![0x08, 0x00, 0x10, 0x00];
        doc.extend(pb_len(3, &note));
        let proto = pb_len(2, &doc);
        let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        gz.write_all(&proto).unwrap();
        gz.finish().unwrap()
    }

    pub fn note_store() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE ZICCLOUDSYNCINGOBJECT (Z_PK INTEGER PRIMARY KEY, ZTITLE1 TEXT, ZTITLE2 TEXT, ZCREATIONDATE3 REAL, ZMODIFICATIONDATE1 REAL, ZISPASSWORDPROTECTED INTEGER, ZMARKEDFORDELETION INTEGER, ZFOLDER INTEGER, ZFOLDERTYPE INTEGER, ZNOTEDATA INTEGER);
             CREATE TABLE ZICNOTEDATA (Z_PK INTEGER PRIMARY KEY, ZNOTE INTEGER, ZDATA BLOB);
             INSERT INTO ZICCLOUDSYNCINGOBJECT (Z_PK, ZTITLE2, ZFOLDERTYPE) VALUES (10, 'Recipes', 0), (11, 'Recently Deleted', 1);
             INSERT INTO ZICCLOUDSYNCINGOBJECT VALUES (1, 'Shopping', NULL, 818000000, 818400000, 0, 0, 10, NULL, 1);
             INSERT INTO ZICCLOUDSYNCINGOBJECT VALUES (2, 'Diary', NULL, 818000000, 818300000, 1, 0, 10, NULL, 2);
             INSERT INTO ZICCLOUDSYNCINGOBJECT VALUES (3, 'Old idea', NULL, 818000000, 818200000, 0, 0, 11, NULL, 3);
             INSERT INTO ZICCLOUDSYNCINGOBJECT VALUES (4, 'Purged', NULL, 818000000, 818100000, 0, 1, 10, NULL, 4);",
        )
        .unwrap();
        let mut st = db.prepare("INSERT INTO ZICNOTEDATA VALUES (?1, ?1, ?2)").unwrap();
        st.execute(rusqlite::params![1, note_data("Shopping\nEggs & <milk>\n\u{fffc}\nسلام دنیا")]).unwrap();
        st.execute(rusqlite::params![2, b"\x00encrypted".to_vec()]).unwrap();
        st.execute(rusqlite::params![3, note_data("Old idea\nBuild a boat")]).unwrap();
        st.execute(rusqlite::params![4, note_data("gone")]).unwrap();
        drop(st);
        db
    }

    pub fn files() -> Vec<(&'static str, &'static str, Vec<u8>)> {
        vec![(NOTES_GROUP, NOTE_STORE, bytes_of(&note_store()))]
    }

    #[test]
    fn reads_notes() {
        let (_d, s) = crate::backupdata::tests::session(Some("pw"));
        assert!(has_notes(&s));
        let n = notes(&s).unwrap();
        let titles: Vec<&str> = n.iter().map(|n| n.title.as_str()).collect();
        assert_eq!(titles, ["Shopping", "Diary", "Old idea"], "purged notes are left out");
        assert_eq!(n[0].text, "Shopping\nEggs & <milk>\n[Attachment]\nسلام دنیا");
        assert_eq!(n[0].folder, "Recipes");
        assert!(n[1].locked && n[1].text.is_empty());
        assert!(n[2].deleted);
        assert!(note_html(&n[0], "Test").contains("Eggs &amp; &lt;milk&gt;"));
        assert!(note_txt(&n[1]).contains("locked"));
    }

    #[test]
    fn exports_notes_with_pdf() {
        let (_d, s) = crate::backupdata::tests::session(None);
        let out = tempfile::tempdir().unwrap();
        let f = NoteFormats { txt: true, html: true, pdf: true };
        let (count, root) =
            export_notes(&s, &[], out.path(), &f, Range::all(), &CancellationToken::new(), &|_, _, _| {}).unwrap();
        assert_eq!(count, 3);
        assert!(root.join("Recipes/Shopping.txt").exists());
        assert!(root.join("Recipes/Diary.html").exists());
        let pdf = std::fs::read(root.join("Recently Deleted/Old idea.pdf")).unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
    }

    #[test]
    fn reads_old_html_notes() {
        assert_eq!(html_text("<div>One &amp; two</div><div>Three<br>Four</div>"), "One & two\nThree\nFour");
    }
}
