// Reads Messages (sms.db) and Contacts (AddressBook.sqlitedb) from an open backup, and exports
// them: conversations as HTML and CSV with their attachments, contacts as vCard and CSV.
// WhatsApp chats (whatsapp.rs) use the same conversation types and the same export.
// Everything is read in memory; only the exports the user asks for are written.

use chrono::{Local, TimeZone};
use rusqlite::Connection;
use rusqlite::types::Value as Sql;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

use crate::backupread::{Session, safe_name};
use crate::files::unique_local;
use crate::ops::CANCELLED;
use crate::pdf;
use crate::records::Range;
use crate::whatsapp;

const HOME: &str = "HomeDomain";
const MEDIA: &str = "MediaDomain";
const SMS_DB: &str = "Library/SMS/sms.db";
const ADDRESS_BOOK: &str = "Library/AddressBook/AddressBook.sqlitedb";
/// Seconds between 1970-01-01 and 2001-01-01, where Apple's dates start.
pub(crate) const APPLE_EPOCH: i64 = 978_307_200;

pub(crate) fn text(v: Sql) -> Option<String> {
    match v {
        Sql::Text(s) => Some(s),
        Sql::Integer(i) => Some(i.to_string()),
        Sql::Real(r) => Some(r.to_string()),
        Sql::Blob(b) => String::from_utf8(b).ok(),
        Sql::Null => None,
    }
    .map(|s| s.trim().to_string())
    .filter(|s| !s.is_empty())
}

pub(crate) fn columns(db: &Connection, table: &str) -> Vec<String> {
    let Ok(mut st) = db.prepare(&format!("PRAGMA table_info({table})")) else {
        return vec![];
    };
    st.query_map([], |r| r.get::<_, String>(1))
        .map(|rows| rows.filter_map(Result::ok).collect())
        .unwrap_or_default()
}

/// A column if the table has it, otherwise NULL, so one query works across iOS versions.
pub(crate) fn col(cols: &[String], name: &str, alias: &str) -> String {
    if cols.iter().any(|c| c.eq_ignore_ascii_case(name)) {
        format!("{alias}.{name}")
    } else {
        "NULL".into()
    }
}

// ---------- Contacts ----------

#[derive(Serialize, Clone, Debug, Default)]
pub struct Labeled {
    pub label: String,
    pub value: String,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Address {
    pub label: String,
    pub street: String,
    pub city: String,
    pub region: String,
    pub postcode: String,
    pub country: String,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Contact {
    pub id: i64,
    pub name: String,
    pub first: String,
    pub middle: String,
    pub last: String,
    pub nickname: String,
    pub organization: String,
    pub job_title: String,
    pub note: String,
    /// YYYY-MM-DD
    pub birthday: String,
    pub phones: Vec<Labeled>,
    pub emails: Vec<Labeled>,
    pub addresses: Vec<Address>,
    pub urls: Vec<Labeled>,
}

/// "_$!<Mobile>!$_" becomes "Mobile".
fn clean_label(l: Option<String>) -> String {
    let l = l.unwrap_or_default();
    l.strip_prefix("_$!<")
        .and_then(|x| x.strip_suffix(">!$_"))
        .unwrap_or(&l)
        .to_string()
}

/// Apple stores birthdays as seconds since 2001, as text or a number.
fn birthday(v: Option<String>) -> String {
    let Some(secs) = v.and_then(|s| s.parse::<f64>().ok()) else {
        return String::new();
    };
    // Birthdays are saved around midnight in some time zone; noon UTC lands on the right day.
    let t = APPLE_EPOCH + secs.round() as i64 + 12 * 3600;
    chrono::DateTime::from_timestamp(t, 0)
        .map(|d| d.format("%Y-%m-%d").to_string())
        .unwrap_or_default()
}

pub fn has_contacts(s: &Session) -> bool {
    s.has_file(HOME, ADDRESS_BOOK)
}

pub fn has_messages(s: &Session) -> bool {
    s.has_file(HOME, SMS_DB)
}

pub fn contacts(s: &Session) -> Result<Vec<Contact>, String> {
    let db = s.open_db(HOME, ADDRESS_BOOK)?;
    let db = db.lock().unwrap();
    let e = |e: rusqlite::Error| format!("Could not read contacts: {e}");
    let pc = columns(&db, "ABPerson");
    let sql = format!(
        "SELECT p.ROWID, {}, {}, {}, {}, {}, {}, {}, {} FROM ABPerson p",
        col(&pc, "First", "p"),
        col(&pc, "Middle", "p"),
        col(&pc, "Last", "p"),
        col(&pc, "Nickname", "p"),
        col(&pc, "Organization", "p"),
        col(&pc, "JobTitle", "p"),
        col(&pc, "Note", "p"),
        col(&pc, "Birthday", "p"),
    );
    let mut people: Vec<Contact> = {
        let mut st = db.prepare(&sql).map_err(e)?;
        let rows = st
            .query_map([], |r| {
                let t = |i: usize| r.get::<_, Sql>(i).map(text);
                Ok(Contact {
                    id: r.get(0)?,
                    first: t(1)?.unwrap_or_default(),
                    middle: t(2)?.unwrap_or_default(),
                    last: t(3)?.unwrap_or_default(),
                    nickname: t(4)?.unwrap_or_default(),
                    organization: t(5)?.unwrap_or_default(),
                    job_title: t(6)?.unwrap_or_default(),
                    note: t(7)?.unwrap_or_default(),
                    birthday: birthday(t(8)?),
                    ..Default::default()
                })
            })
            .map_err(e)?;
        rows.filter_map(Result::ok).collect()
    };
    let index: HashMap<i64, usize> = people.iter().enumerate().map(|(i, p)| (p.id, i)).collect();

    // Address parts, by multi-value ID.
    let mut parts: HashMap<i64, HashMap<String, String>> = HashMap::new();
    if let Ok(mut st) = db.prepare(
        "SELECT e.parent_id, k.value, e.value FROM ABMultiValueEntry e JOIN ABMultiValueEntryKey k ON k.ROWID = e.key",
    ) && let Ok(rows) = st.query_map([], |r| {
        Ok((r.get::<_, i64>(0)?, text(r.get(1)?), text(r.get(2)?)))
    }) {
        for (id, k, v) in rows.filter_map(Result::ok) {
            if let (Some(k), Some(v)) = (k, v) {
                parts.entry(id).or_default().insert(k, v);
            }
        }
    }

    let mut st = db
        .prepare(
            "SELECT mv.UID, mv.record_id, mv.property, l.value, mv.value FROM ABMultiValue mv LEFT JOIN ABMultiValueLabel l ON l.ROWID = mv.label ORDER BY mv.UID",
        )
        .map_err(e)?;
    let rows = st
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, i64>(1)?,
                r.get::<_, i64>(2)?,
                text(r.get(3)?),
                text(r.get(4)?),
            ))
        })
        .map_err(e)?;
    for (uid, record, property, label, value) in rows.filter_map(Result::ok) {
        let Some(&i) = index.get(&record) else {
            continue;
        };
        let p = &mut people[i];
        let label = clean_label(label);
        match (property, value) {
            (3, Some(v)) => p.phones.push(Labeled { label, value: v }),
            (4, Some(v)) => p.emails.push(Labeled { label, value: v }),
            (22, Some(v)) => p.urls.push(Labeled { label, value: v }),
            (5, _) => {
                let a = parts.remove(&uid).unwrap_or_default();
                let g = |k: &str| a.get(k).cloned().unwrap_or_default();
                p.addresses.push(Address {
                    label,
                    street: g("Street"),
                    city: g("City"),
                    region: g("State"),
                    postcode: g("ZIP"),
                    country: g("Country"),
                });
            }
            _ => {}
        }
    }
    for p in &mut people {
        p.name = display_name(p);
    }
    people.sort_by_key(|p| p.name.to_lowercase());
    Ok(people)
}

fn display_name(p: &Contact) -> String {
    let full = [&p.first, &p.middle, &p.last]
        .iter()
        .filter(|x| !x.is_empty())
        .map(|x| x.as_str())
        .collect::<Vec<_>>()
        .join(" ");
    [full, p.organization.clone()]
        .into_iter()
        .chain(p.phones.first().map(|x| x.value.clone()))
        .chain(p.emails.first().map(|x| x.value.clone()))
        .find(|x| !x.is_empty())
        .unwrap_or_else(|| "No name".into())
}

/// The key used to match a phone number or email to a contact: the last 9 digits, or the
/// lower-case email. Good enough to match "+44 7700 900123" and "07700900123".
pub(crate) fn handle_key(h: &str) -> String {
    if h.contains('@') {
        return h.trim().to_lowercase();
    }
    let d: String = h.chars().filter(|c| c.is_ascii_digit()).collect();
    if d.len() > 9 {
        d[d.len() - 9..].to_string()
    } else {
        d
    }
}

/// Names for phone numbers and emails, from the backup's contacts. Empty if there are none.
pub fn name_book(s: &Session) -> HashMap<String, String> {
    let mut m = HashMap::new();
    if !has_contacts(s) {
        return m;
    }
    for p in contacts(s).unwrap_or_default() {
        for h in p.phones.iter().chain(p.emails.iter()) {
            let k = handle_key(&h.value);
            if !k.is_empty() {
                m.entry(k).or_insert_with(|| p.name.clone());
            }
        }
    }
    m
}

pub(crate) fn vcard_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace(',', "\\,")
        .replace(';', "\\;")
        .replace("\r\n", "\\n")
        .replace('\n', "\\n")
}

/// Folds a vCard line at 75 bytes without splitting a character.
pub(crate) fn fold(line: &str, out: &mut String) {
    let mut width = 0;
    for c in line.chars() {
        let n = c.len_utf8();
        if width + n > 75 {
            out.push_str("\r\n ");
            width = 1;
        }
        out.push(c);
        width += n;
    }
    out.push_str("\r\n");
}

fn vcard_type(label: &str, kind: &str) -> String {
    let l = label.to_lowercase();
    let t = if l.contains("fax") {
        "FAX"
    } else if l == "mobile" || l == "iphone" {
        "CELL"
    } else if l == "home" {
        "HOME"
    } else if l == "work" {
        "WORK"
    } else if l == "main" {
        "MAIN"
    } else {
        ""
    };
    match (kind, t) {
        ("TEL", "MAIN") => ";TYPE=VOICE".into(),
        (_, "") => String::new(),
        ("EMAIL" | "ADR" | "URL", "CELL" | "FAX" | "MAIN") => String::new(),
        _ => format!(";TYPE={t}"),
    }
}

pub fn vcard(people: &[Contact]) -> String {
    let mut out = String::new();
    for p in people {
        let mut lines = vec!["BEGIN:VCARD".to_string(), "VERSION:3.0".to_string()];
        lines.push(format!(
            "N:{};{};{};;",
            vcard_escape(&p.last),
            vcard_escape(&p.first),
            vcard_escape(&p.middle)
        ));
        lines.push(format!("FN:{}", vcard_escape(&p.name)));
        if !p.nickname.is_empty() {
            lines.push(format!("NICKNAME:{}", vcard_escape(&p.nickname)));
        }
        if !p.organization.is_empty() {
            lines.push(format!("ORG:{}", vcard_escape(&p.organization)));
        }
        if !p.job_title.is_empty() {
            lines.push(format!("TITLE:{}", vcard_escape(&p.job_title)));
        }
        for t in &p.phones {
            lines.push(format!(
                "TEL{}:{}",
                vcard_type(&t.label, "TEL"),
                vcard_escape(&t.value)
            ));
        }
        for m in &p.emails {
            lines.push(format!(
                "EMAIL;TYPE=INTERNET{}:{}",
                vcard_type(&m.label, "EMAIL"),
                vcard_escape(&m.value)
            ));
        }
        for a in &p.addresses {
            lines.push(format!(
                "ADR{}:;;{};{};{};{};{}",
                vcard_type(&a.label, "ADR"),
                vcard_escape(&a.street),
                vcard_escape(&a.city),
                vcard_escape(&a.region),
                vcard_escape(&a.postcode),
                vcard_escape(&a.country)
            ));
        }
        for u in &p.urls {
            lines.push(format!("URL:{}", vcard_escape(&u.value)));
        }
        if !p.birthday.is_empty() {
            lines.push(format!("BDAY:{}", p.birthday));
        }
        if !p.note.is_empty() {
            lines.push(format!("NOTE:{}", vcard_escape(&p.note)));
        }
        lines.push("END:VCARD".into());
        for l in lines {
            fold(&l, &mut out);
        }
    }
    out
}

/// One CSV field. Text that a spreadsheet would run as a formula gets a leading apostrophe.
pub(crate) fn csv_field(s: &str) -> String {
    let s = if s.starts_with(['=', '+', '-', '@', '\t', '\r']) {
        format!("'{s}")
    } else {
        s.to_string()
    };
    if s.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", s.replace('"', "\"\""))
    } else {
        s
    }
}

pub(crate) fn csv_row(fields: &[&str], out: &mut String) {
    out.push_str(
        &fields
            .iter()
            .map(|f| csv_field(f))
            .collect::<Vec<_>>()
            .join(","),
    );
    out.push_str("\r\n");
}

fn joined(v: &[Labeled]) -> String {
    v.iter()
        .map(|x| {
            if x.label.is_empty() {
                x.value.clone()
            } else {
                format!("{}: {}", x.label, x.value)
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

pub fn contacts_csv(people: &[Contact]) -> String {
    let mut out = String::from("\u{feff}");
    csv_row(
        &[
            "Name",
            "First name",
            "Middle name",
            "Last name",
            "Nickname",
            "Company",
            "Job title",
            "Phones",
            "Emails",
            "Addresses",
            "Websites",
            "Birthday",
            "Note",
        ],
        &mut out,
    );
    for p in people {
        let addresses = p
            .addresses
            .iter()
            .map(|a| {
                let body = [&a.street, &a.city, &a.region, &a.postcode, &a.country]
                    .iter()
                    .filter(|x| !x.is_empty())
                    .map(|x| x.replace('\n', ", "))
                    .collect::<Vec<_>>()
                    .join(", ");
                if a.label.is_empty() {
                    body
                } else {
                    format!("{}: {body}", a.label)
                }
            })
            .collect::<Vec<_>>()
            .join("\n");
        csv_row(
            &[
                &p.name,
                &p.first,
                &p.middle,
                &p.last,
                &p.nickname,
                &p.organization,
                &p.job_title,
                &joined(&p.phones),
                &joined(&p.emails),
                &addresses,
                &joined(&p.urls),
                &p.birthday,
                &p.note,
            ],
            &mut out,
        );
    }
    out
}

// ---------- Messages ----------

#[derive(Serialize, Clone, Debug)]
pub struct Conversation {
    pub id: i64,
    pub title: String,
    pub handles: Vec<String>,
    pub service: String,
    /// A group chat: messages show who sent them.
    pub group: bool,
    pub count: u64,
    /// Milliseconds since 1970.
    pub last_date: i64,
    pub last_text: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct Attachment {
    pub name: String,
    pub mime: String,
    pub size: u64,
    /// The file's domain and path inside the backup; the path is empty when unknown.
    pub domain: String,
    pub path: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct Message {
    pub id: i64,
    pub date: i64,
    pub from_me: bool,
    pub sender: String,
    pub text: String,
    pub service: String,
    pub attachments: Vec<Attachment>,
}

/// Message dates: nanoseconds since 2001 on iOS 11 and later, seconds before. Returns ms since 1970.
fn message_ms(d: i64) -> i64 {
    if d == 0 {
        0
    } else if d.abs() > 100_000_000_000 {
        d / 1_000_000 + APPLE_EPOCH * 1000
    } else {
        (d + APPLE_EPOCH) * 1000
    }
}

/// Newer iOS versions keep the text only in `attributedBody`, an archived NSAttributedString.
/// The plain text follows the "NSString" class name: a '+' marker, a length, then UTF-8 bytes.
pub fn attributed_text(b: &[u8]) -> Option<String> {
    let at = b.windows(8).position(|w| w == b"NSString")? + 8;
    let plus = at + b.get(at..at + 12)?.iter().position(|x| *x == b'+')? + 1;
    let (len, start) = match *b.get(plus)? {
        0x81 => (
            u16::from_le_bytes(b.get(plus + 1..plus + 3)?.try_into().ok()?) as usize,
            plus + 3,
        ),
        0x82 => (
            u32::from_le_bytes(b.get(plus + 1..plus + 5)?.try_into().ok()?) as usize,
            plus + 5,
        ),
        n if n < 0x80 => (n as usize, plus + 1),
        _ => return None,
    };
    let bytes = b.get(start..start + len)?;
    Some(String::from_utf8_lossy(bytes).into_owned())
}

fn message_text(t: Option<String>, body: Option<Vec<u8>>) -> String {
    let s = t
        .or_else(|| body.as_deref().and_then(attributed_text))
        .unwrap_or_default();
    // U+FFFC marks where an attachment sat in the text.
    s.replace('\u{fffc}', "").trim().to_string()
}

pub(crate) fn name_for(book: &HashMap<String, String>, handle: &str) -> String {
    book.get(&handle_key(handle))
        .cloned()
        .unwrap_or_else(|| handle.to_string())
}

pub fn conversations(
    s: &Session,
    book: &HashMap<String, String>,
) -> Result<Vec<Conversation>, String> {
    let db = s.open_db(HOME, SMS_DB)?;
    let db = db.lock().unwrap();
    let e = |e: rusqlite::Error| format!("Could not read messages: {e}");
    let cc = columns(&db, "chat");
    let mc = columns(&db, "message");

    let mut handles: HashMap<i64, Vec<String>> = HashMap::new();
    {
        let mut st = db
            .prepare("SELECT chj.chat_id, h.id FROM chat_handle_join chj JOIN handle h ON h.ROWID = chj.handle_id")
            .map_err(e)?;
        for (c, h) in st
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(e)?
            .filter_map(Result::ok)
        {
            handles.entry(c).or_default().push(h);
        }
    }

    let sql = format!(
        "SELECT c.ROWID, c.chat_identifier, {}, {}, COUNT(cmj.message_id), MAX(m.date) FROM chat c \
         LEFT JOIN chat_message_join cmj ON cmj.chat_id = c.ROWID LEFT JOIN message m ON m.ROWID = cmj.message_id \
         GROUP BY c.ROWID",
        col(&cc, "display_name", "c"),
        col(&cc, "service_name", "c"),
    );
    let mut out = Vec::new();
    let mut st = db.prepare(&sql).map_err(e)?;
    let rows: Vec<_> = st
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                text(r.get(1)?).unwrap_or_default(),
                text(r.get(2)?),
                text(r.get(3)?).unwrap_or_default(),
                r.get::<_, i64>(4)?,
                r.get::<_, Option<i64>>(5)?.unwrap_or(0),
            ))
        })
        .map_err(e)?
        .filter_map(Result::ok)
        .collect();
    let last_sql = format!(
        "SELECT m.text, {} FROM message m JOIN chat_message_join cmj ON cmj.message_id = m.ROWID \
         WHERE cmj.chat_id = ?1 ORDER BY m.date DESC LIMIT 1",
        col(&mc, "attributedBody", "m")
    );
    let mut last = db.prepare(&last_sql).map_err(e)?;
    for (id, ident, display, service, count, date) in rows {
        if count == 0 {
            continue;
        }
        let hs = handles.remove(&id).unwrap_or_else(|| vec![ident.clone()]);
        let title = display.unwrap_or_else(|| {
            let names: Vec<String> = hs.iter().map(|h| name_for(book, h)).collect();
            if names.is_empty() {
                ident.clone()
            } else {
                names.join(", ")
            }
        });
        let last_text = last
            .query_row([id], |r| {
                Ok(message_text(
                    text(r.get(0)?),
                    r.get::<_, Option<Vec<u8>>>(1)?,
                ))
            })
            .unwrap_or_default();
        out.push(Conversation {
            id,
            title,
            group: hs.len() > 1,
            handles: hs,
            service,
            count: count as u64,
            last_date: message_ms(date),
            last_text,
        });
    }
    out.sort_by_key(|c| std::cmp::Reverse(c.last_date));
    Ok(out)
}

/// Where an attachment lives in the backup: "~/Library/SMS/Attachments/…" is in MediaDomain.
fn attachment_path(filename: &str) -> String {
    ["~/", "/private/var/mobile/", "/var/mobile/"]
        .iter()
        .find_map(|p| filename.strip_prefix(p))
        .unwrap_or("")
        .to_string()
}

pub fn messages(
    s: &Session,
    chat: i64,
    book: &HashMap<String, String>,
) -> Result<Vec<Message>, String> {
    let db = s.open_db(HOME, SMS_DB)?;
    let db = db.lock().unwrap();
    let e = |e: rusqlite::Error| format!("Could not read messages: {e}");
    let mc = columns(&db, "message");
    // Reactions ("Loved", "Liked") are stored as messages; they are left out.
    let reactions = if mc.iter().any(|c| c == "associated_message_type") {
        "AND (m.associated_message_type IS NULL OR m.associated_message_type < 2000 OR m.associated_message_type > 3999)"
    } else {
        ""
    };
    let sql = format!(
        "SELECT m.ROWID, m.date, m.is_from_me, m.text, {}, h.id, {} FROM message m \
         JOIN chat_message_join cmj ON cmj.message_id = m.ROWID LEFT JOIN handle h ON h.ROWID = m.handle_id \
         WHERE cmj.chat_id = ?1 {reactions} ORDER BY m.date, m.ROWID",
        col(&mc, "attributedBody", "m"),
        col(&mc, "service", "m"),
    );
    let mut st = db.prepare(&sql).map_err(e)?;
    let mut out: Vec<Message> = st
        .query_map([chat], |r| {
            let from_me = r.get::<_, Option<i64>>(2)?.unwrap_or(0) != 0;
            let handle = text(r.get(5)?).unwrap_or_default();
            Ok(Message {
                id: r.get(0)?,
                date: message_ms(r.get::<_, Option<i64>>(1)?.unwrap_or(0)),
                from_me,
                sender: if from_me {
                    "Me".into()
                } else {
                    name_for(book, &handle)
                },
                text: message_text(text(r.get(3)?), r.get::<_, Option<Vec<u8>>>(4)?),
                service: text(r.get(6)?).unwrap_or_default(),
                attachments: vec![],
            })
        })
        .map_err(e)?
        .filter_map(Result::ok)
        .collect();

    let index: HashMap<i64, usize> = out.iter().enumerate().map(|(i, m)| (m.id, i)).collect();
    if let Ok(mut st) = db.prepare(
        "SELECT maj.message_id, a.filename, a.mime_type, a.transfer_name, a.total_bytes FROM message_attachment_join maj \
         JOIN attachment a ON a.ROWID = maj.attachment_id JOIN chat_message_join cmj ON cmj.message_id = maj.message_id \
         WHERE cmj.chat_id = ?1 ORDER BY a.ROWID",
    ) && let Ok(rows) = st.query_map([chat], |r| {
        Ok((
            r.get::<_, i64>(0)?,
            text(r.get(1)?).unwrap_or_default(),
            text(r.get(2)?).unwrap_or_default(),
            text(r.get(3)?),
            r.get::<_, Option<i64>>(4)?.unwrap_or(0),
        ))
    }) {
        for (mid, filename, mime, transfer, size) in rows.filter_map(Result::ok) {
            if let Some(&i) = index.get(&mid) {
                let name = transfer.unwrap_or_else(|| filename.rsplit('/').next().unwrap_or("attachment").to_string());
                out[i].attachments.push(Attachment {
                    name,
                    mime,
                    size: size.max(0) as u64,
                    domain: MEDIA.into(),
                    path: attachment_path(&filename),
                });
            }
        }
    }
    // Messages with nothing to show (empty and no attachments) are left out.
    out.retain(|m| !m.text.is_empty() || !m.attachments.is_empty());
    Ok(out)
}

pub(crate) fn html_escape(s: &str) -> String {
    let mut o = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => o.push_str("&amp;"),
            '<' => o.push_str("&lt;"),
            '>' => o.push_str("&gt;"),
            '"' => o.push_str("&quot;"),
            '\'' => o.push_str("&#39;"),
            _ => o.push(c),
        }
    }
    o
}

/// A relative link that works in HTML whatever the characters in the file name.
pub(crate) fn url_path(rel: &str) -> String {
    let mut o = String::new();
    for b in rel.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~/".contains(&b) {
            o.push(b as char);
        } else {
            let _ = write!(o, "%{b:02X}");
        }
    }
    o
}

pub(crate) fn local(ms: i64) -> Option<chrono::DateTime<Local>> {
    Local.timestamp_millis_opt(ms).single()
}

/// Attachment files saved for each message, as paths relative to the conversation folder.
type Saved = HashMap<i64, Vec<(String, Attachment)>>;

fn conversation_html(c: &Conversation, msgs: &[Message], saved: &Saved, device: &str) -> String {
    let mut o = String::new();
    let _ = write!(
        o,
        "<!doctype html>\n<html lang=\"en\"><head><meta charset=\"utf-8\"><meta name=\"viewport\" content=\"width=device-width, initial-scale=1\">\
<title>{t}</title><style>\
body{{font:15px/1.4 -apple-system,BlinkMacSystemFont,\"Segoe UI\",system-ui,sans-serif;margin:0;background:#fafafa;color:#171717}}\
main{{max-width:760px;margin:0 auto;padding:32px 24px}}h1{{font-size:22px;font-weight:600;margin:0}}\
.meta{{color:#737373;font-size:13px;margin:4px 0 24px}}.day{{text-align:center;color:#737373;font-size:12px;margin:24px 0 8px}}\
.m{{display:flex;flex-direction:column;align-items:flex-start;margin:4px 0}}.m.me{{align-items:flex-end}}\
.who{{font-size:12px;color:#737373;margin:0 12px 2px}}.b{{max-width:75%;padding:8px 12px;border-radius:16px;background:#e9e9eb;white-space:pre-wrap;overflow-wrap:anywhere}}\
.me .b{{background:#0f766e;color:#fff}}.t{{font-size:11px;color:#737373;margin:2px 12px}}.a{{display:block;margin-top:6px}}\
.a img{{max-width:280px;max-height:320px;border-radius:10px;display:block}}.me .a a{{color:#fff}}\
@media (prefers-color-scheme:dark){{body{{background:#141415;color:#ededed}}.b{{background:#2a2a2d}}.me .b{{background:#3fb8aa;color:#0b1f1d}}.me .a a{{color:#0b1f1d}}}}\
</style></head><body><main><h1>{t}</h1><p class=\"meta\">{n} messages · {who} · exported from a backup of {d} by iDeviceX</p>\n",
        t = html_escape(&c.title),
        n = msgs.len(),
        who = html_escape(&c.handles.join(", ")),
        d = html_escape(device),
    );
    let mut day = String::new();
    let mut last_sender = String::new();
    for m in msgs {
        let when = local(m.date);
        let this_day = when
            .map(|d| d.format("%A %-d %B %Y").to_string())
            .unwrap_or_default();
        if this_day != day {
            let _ = writeln!(o, "<p class=\"day\">{}</p>", html_escape(&this_day));
            day = this_day;
            last_sender.clear();
        }
        let _ = write!(o, "<div class=\"m{}\">", if m.from_me { " me" } else { "" });
        if !m.from_me && c.group && m.sender != last_sender {
            let _ = write!(o, "<span class=\"who\">{}</span>", html_escape(&m.sender));
        }
        last_sender = m.sender.clone();
        o.push_str("<div class=\"b\">");
        o.push_str(&html_escape(&m.text));
        for (rel, a) in saved.get(&m.id).map(|v| v.as_slice()).unwrap_or(&[]) {
            let href = url_path(rel);
            if a.mime.starts_with("image/") {
                let _ = write!(
                    o,
                    "<a class=\"a\" href=\"{href}\"><img src=\"{href}\" alt=\"{}\" loading=\"lazy\"></a>",
                    html_escape(&a.name)
                );
            } else {
                let _ = write!(
                    o,
                    "<a class=\"a\" href=\"{href}\">{}</a>",
                    html_escape(&a.name)
                );
            }
        }
        for a in &m.attachments {
            if !saved
                .get(&m.id)
                .is_some_and(|v| v.iter().any(|(_, s)| s.name == a.name))
            {
                let _ = write!(o, "<span class=\"a\">[{}]</span>", html_escape(&a.name));
            }
        }
        o.push_str("</div>");
        let _ = writeln!(
            o,
            "<span class=\"t\">{}</span></div>",
            when.map(|d| d.format("%H:%M").to_string())
                .unwrap_or_default()
        );
    }
    o.push_str("</main></body></html>\n");
    o
}

fn conversation_csv(msgs: &[Message], saved: &Saved) -> String {
    let mut o = String::from("\u{feff}");
    csv_row(
        &[
            "Date",
            "Sender",
            "Direction",
            "Text",
            "Attachments",
            "Service",
        ],
        &mut o,
    );
    for m in msgs {
        let date = local(m.date)
            .map(|d| d.format("%Y-%m-%d %H:%M:%S").to_string())
            .unwrap_or_default();
        let files = match saved.get(&m.id) {
            Some(v) => v
                .iter()
                .map(|(rel, _)| rel.clone())
                .collect::<Vec<_>>()
                .join("\n"),
            None => m
                .attachments
                .iter()
                .map(|a| a.name.clone())
                .collect::<Vec<_>>()
                .join("\n"),
        };
        csv_row(
            &[
                &date,
                &m.sender,
                if m.from_me { "Sent" } else { "Received" },
                &m.text,
                &files,
                &m.service,
            ],
            &mut o,
        );
    }
    o
}

/// Where conversations come from: Messages (sms.db), WhatsApp or WhatsApp Business (ChatStorage.sqlite).
#[derive(Clone, Copy, PartialEq, Eq, Debug, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Source {
    Messages,
    Whatsapp,
    Whatsappbusiness,
}

impl Source {
    pub fn label(self) -> &'static str {
        match self {
            Source::Messages => "Messages",
            Source::Whatsapp => "WhatsApp",
            Source::Whatsappbusiness => "WhatsApp Business",
        }
    }
}

pub fn chat_list(s: &Session, src: Source, book: &HashMap<String, String>) -> Result<Vec<Conversation>, String> {
    match src {
        Source::Messages => conversations(s, book),
        Source::Whatsapp => whatsapp::conversations(s, false, book),
        Source::Whatsappbusiness => whatsapp::conversations(s, true, book),
    }
}

pub fn chat_messages(
    s: &Session,
    src: Source,
    chat: i64,
    book: &HashMap<String, String>,
) -> Result<Vec<Message>, String> {
    match src {
        Source::Messages => messages(s, chat, book),
        Source::Whatsapp => whatsapp::messages(s, false, chat, book),
        Source::Whatsappbusiness => whatsapp::messages(s, true, chat, book),
    }
}

pub struct ExportOptions {
    pub html: bool,
    pub csv: bool,
    pub pdf: bool,
    pub attachments: bool,
    /// Only messages in this date range are exported.
    pub range: Range,
}

/// Most photos embedded in one conversation's PDF; later ones are listed by name.
/// Every photo is still saved in the Attachments folder.
const PDF_IMAGES: usize = 200;

fn conversation_pdf(
    c: &Conversation,
    msgs: &[Message],
    saved: &Saved,
    dir: &Path,
    device: &str,
    fonts: &mut pdf::Fonts,
) -> Result<Vec<u8>, String> {
    let mut w = pdf::Writer::new(fonts, &c.title);
    w.heading(&c.title);
    w.meta(&format!(
        "{} messages · {} · exported from a backup of {device} by iDeviceX",
        msgs.len(),
        c.handles.join(", ")
    ));
    w.gap(4.0);
    let (mut day, mut last_sender, mut embedded) = (String::new(), String::new(), 0usize);
    for m in msgs {
        let when = local(m.date);
        let this_day = when.map(|d| d.format("%A %-d %B %Y").to_string()).unwrap_or_default();
        if this_day != day {
            w.day(&this_day);
            day = this_day;
            last_sender.clear();
        }
        let sender = (!m.from_me && c.group && m.sender != last_sender).then_some(m.sender.as_str());
        last_sender = m.sender.clone();
        let (mut images, mut others) = (Vec::new(), Vec::new());
        for a in &m.attachments {
            let file = saved.get(&m.id).and_then(|v| v.iter().find(|(_, x)| x.name == a.name));
            let img = match file {
                Some((rel, _)) if a.mime.starts_with("image/") && embedded < PDF_IMAGES => {
                    std::fs::read(dir.join(rel)).ok().and_then(pdf::image)
                }
                _ => None,
            };
            match img {
                Some(i) => {
                    embedded += 1;
                    images.push(i);
                }
                None => others.push(a.name.clone()),
            }
        }
        let time = when.map(|d| d.format("%H:%M").to_string()).unwrap_or_default();
        w.bubble(m.from_me, sender, &m.text, images, &others, &time);
    }
    w.finish()
}

/// Exports conversations into a new folder in `dest`: one folder per conversation with
/// Conversation.html, Conversation.csv and an Attachments folder. Returns
/// (conversations, messages, attachments saved, attachments missing, the new folder).
pub fn export_messages(
    s: &Session,
    src: Source,
    chats: &[i64],
    dest: &Path,
    opt: &ExportOptions,
    cancel: &CancellationToken,
    progress: &dyn Fn(u64, u64, &str),
) -> Result<(u64, u64, u64, u64, PathBuf), String> {
    let book = name_book(s);
    let all = chat_list(s, src, &book)?;
    let picked: Vec<&Conversation> = all.iter().filter(|c| chats.contains(&c.id)).collect();
    let total: u64 = picked.iter().map(|c| c.count).sum();
    let root = unique_local(dest, &safe_name(&format!("{} - {}", src.label(), s.device_name)));
    std::fs::create_dir_all(&root)
        .map_err(|e| format!("Could not create {}: {e}", root.display()))?;
    let (mut done, mut saved_n, mut missing, mut exported) = (0u64, 0u64, 0u64, 0u64);
    let mut count = 0u64;
    let mut fonts = opt.pdf.then(pdf::Fonts::new);
    for c in picked {
        if cancel.is_cancelled() {
            return Err(CANCELLED.into());
        }
        progress(done, total, &c.title);
        let mut msgs = chat_messages(s, src, c.id, &book)?;
        if !opt.range.is_all() {
            msgs.retain(|m| opt.range.has(m.date));
            if msgs.is_empty() {
                done += c.count;
                continue;
            }
        }
        let dir = unique_local(&root, &safe_name(&c.title));
        std::fs::create_dir_all(&dir)
            .map_err(|e| format!("Could not create {}: {e}", dir.display()))?;
        let mut saved: Saved = HashMap::new();
        if opt.attachments {
            let att_dir = dir.join("Attachments");
            for m in &msgs {
                for a in &m.attachments {
                    if cancel.is_cancelled() {
                        return Err(CANCELLED.into());
                    }
                    if a.path.is_empty() || !s.has_file(&a.domain, &a.path) {
                        missing += 1;
                        continue;
                    }
                    std::fs::create_dir_all(&att_dir)
                        .map_err(|e| format!("Could not create {}: {e}", att_dir.display()))?;
                    let target = unique_local(&att_dir, &safe_name(&a.name));
                    s.copy_file(&a.domain, &a.path, &target, cancel)?;
                    let rel = format!(
                        "Attachments/{}",
                        target.file_name().unwrap().to_string_lossy()
                    );
                    saved.entry(m.id).or_default().push((rel, a.clone()));
                    saved_n += 1;
                }
            }
        }
        let write = |name: &str, body: String| {
            let p = dir.join(name);
            std::fs::write(&p, body).map_err(|e| format!("Could not write {}: {e}", p.display()))
        };
        if opt.html {
            write(
                "Conversation.html",
                conversation_html(c, &msgs, &saved, &s.device_name),
            )?;
        }
        if opt.csv {
            write("Conversation.csv", conversation_csv(&msgs, &saved))?;
        }
        if let Some(fonts) = fonts.as_mut() {
            let p = dir.join("Conversation.pdf");
            let body = conversation_pdf(c, &msgs, &saved, &dir, &s.device_name, fonts)?;
            std::fs::write(&p, body).map_err(|e| format!("Could not write {}: {e}", p.display()))?;
        }
        done += c.count;
        exported += msgs.len() as u64;
        count += 1;
        progress(done, total, &c.title);
    }
    Ok((count, exported, saved_n, missing, root))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    fn conn() -> Connection {
        Connection::open_in_memory().unwrap()
    }

    pub fn address_book() -> Connection {
        let db = conn();
        db.execute_batch(
            "CREATE TABLE ABPerson (ROWID INTEGER PRIMARY KEY, First TEXT, Middle TEXT, Last TEXT, Nickname TEXT, Organization TEXT, JobTitle TEXT, Note TEXT, Birthday TEXT);
             CREATE TABLE ABMultiValue (UID INTEGER PRIMARY KEY, record_id INTEGER, property INTEGER, identifier INTEGER, label INTEGER, value TEXT);
             CREATE TABLE ABMultiValueLabel (ROWID INTEGER PRIMARY KEY, value TEXT);
             CREATE TABLE ABMultiValueEntry (parent_id INTEGER, key INTEGER, value TEXT);
             CREATE TABLE ABMultiValueEntryKey (ROWID INTEGER PRIMARY KEY, value TEXT);
             INSERT INTO ABMultiValueLabel VALUES (1, '_$!<Mobile>!$_'), (2, '_$!<Home>!$_'), (3, 'Gym');
             INSERT INTO ABMultiValueEntryKey VALUES (1, 'Street'), (2, 'City'), (3, 'ZIP'), (4, 'Country');
             INSERT INTO ABPerson VALUES (1, 'Priya', NULL, 'Shah', NULL, NULL, NULL, 'Line one\nLine, two; three', '-31622400');
             INSERT INTO ABPerson VALUES (2, NULL, NULL, NULL, NULL, 'Northside Dental', NULL, NULL, NULL);
             INSERT INTO ABPerson VALUES (3, 'Tom', NULL, 'Reed', 'Tommy', NULL, NULL, NULL, NULL);
             INSERT INTO ABMultiValue VALUES (1, 1, 3, 0, 1, '+44 7700 900123');
             INSERT INTO ABMultiValue VALUES (2, 1, 4, 0, 2, 'priya@example.com');
             INSERT INTO ABMultiValue VALUES (3, 1, 5, 0, 2, NULL);
             INSERT INTO ABMultiValueEntry VALUES (3, 1, '1 High Street'), (3, 2, 'Leeds'), (3, 3, 'LS1 1AA'), (3, 4, 'United Kingdom');
             INSERT INTO ABMultiValue VALUES (4, 2, 3, 0, 3, '0113 496 0000');
             INSERT INTO ABMultiValue VALUES (5, 3, 4, 0, NULL, 'tom@example.org');",
        )
        .unwrap();
        db
    }

    pub fn attributed(s: &str) -> Vec<u8> {
        let mut b = b"\x04\x0bstreamtyped\x81\xe8\x03\x84\x01@\x84\x84\x84\x12NSAttributedString\x00\x84\x84\x08NSObject\x00\x85\x92\x84\x84\x84\x08NSString\x01\x94\x84\x01+".to_vec();
        let n = s.len();
        if n < 0x80 {
            b.push(n as u8);
        } else {
            b.push(0x81);
            b.extend_from_slice(&(n as u16).to_le_bytes());
        }
        b.extend_from_slice(s.as_bytes());
        b.extend_from_slice(b"\x86\x84\x02iI\x01");
        b
    }

    /// 2026-12-08 09:15 UTC in Apple nanoseconds.
    pub const T0: i64 = (1_796_721_300 - APPLE_EPOCH) * 1_000_000_000;

    pub fn sms() -> Connection {
        let db = conn();
        db.execute_batch(
            "CREATE TABLE handle (ROWID INTEGER PRIMARY KEY, id TEXT, service TEXT);
             CREATE TABLE chat (ROWID INTEGER PRIMARY KEY, guid TEXT, chat_identifier TEXT, display_name TEXT, service_name TEXT);
             CREATE TABLE message (ROWID INTEGER PRIMARY KEY, guid TEXT, text TEXT, attributedBody BLOB, handle_id INTEGER, date INTEGER, is_from_me INTEGER, service TEXT, associated_message_type INTEGER);
             CREATE TABLE chat_message_join (chat_id INTEGER, message_id INTEGER, message_date INTEGER);
             CREATE TABLE chat_handle_join (chat_id INTEGER, handle_id INTEGER);
             CREATE TABLE attachment (ROWID INTEGER PRIMARY KEY, filename TEXT, mime_type TEXT, transfer_name TEXT, total_bytes INTEGER);
             CREATE TABLE message_attachment_join (message_id INTEGER, attachment_id INTEGER);
             INSERT INTO handle VALUES (1, '+447700900123', 'iMessage'), (2, 'tom@example.org', 'iMessage'), (3, '+15550100', 'SMS');
             INSERT INTO chat VALUES (1, 'a', '+447700900123', '', 'iMessage'), (2, 'b', 'chat123', 'Climbing', 'iMessage'), (3, 'c', '+15550100', NULL, 'SMS');
             INSERT INTO chat_handle_join VALUES (1, 1), (2, 1), (2, 2), (3, 3);",
        )
        .unwrap();
        let add = |id: i64,
                   chat: i64,
                   handle: i64,
                   mins: i64,
                   me: i64,
                   text: Option<&str>,
                   body: Option<Vec<u8>>,
                   assoc: i64| {
            db.execute(
                "INSERT INTO message VALUES (?1, ?1, ?2, ?3, ?4, ?5, ?6, 'iMessage', ?7)",
                rusqlite::params![
                    id,
                    text,
                    body,
                    handle,
                    T0 + mins * 60_000_000_000,
                    me,
                    assoc
                ],
            )
            .unwrap();
            db.execute(
                "INSERT INTO chat_message_join VALUES (?1, ?2, 0)",
                [chat, id],
            )
            .unwrap();
        };
        add(1, 1, 1, 0, 0, Some("Are we still on for Friday?"), None, 0);
        add(
            2,
            1,
            0,
            2,
            1,
            None,
            Some(attributed(
                "Yes! 7pm <b>at</b> the usual place & bring \"snacks\"",
            )),
            0,
        );
        add(3, 1, 1, 3, 0, Some("\u{fffc}"), None, 0);
        add(
            4,
            1,
            1,
            4,
            0,
            Some("Loved \u{201c}Yes!\u{201d}"),
            None,
            2000,
        );
        add(
            5,
            2,
            2,
            10,
            0,
            None,
            Some(attributed(&"long ".repeat(40))),
            0,
        );
        add(6, 2, 0, 11, 1, Some("=SUM(A1)"), None, 0);
        add(7, 3, 3, -1440, 0, Some("Your code is 123456"), None, 0);
        db.execute_batch(
            "INSERT INTO attachment VALUES (1, '~/Library/SMS/Attachments/ab/01/X/IMG_0001.JPG', 'image/jpeg', 'IMG_0001.JPG', 10);
             INSERT INTO attachment VALUES (2, '~/Library/SMS/Attachments/ab/02/Y/missing.pdf', 'application/pdf', 'missing.pdf', 5);
             INSERT INTO message_attachment_join VALUES (3, 1), (3, 2);",
        )
        .unwrap();
        db
    }

    pub fn bytes_of(db: &Connection) -> Vec<u8> {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("x.db");
        db.execute("VACUUM INTO ?1", [p.to_string_lossy()]).unwrap();
        std::fs::read(p).unwrap()
    }

    pub fn session(password: Option<&str>) -> (tempfile::TempDir, Session) {
        let dir = tempfile::tempdir().unwrap();
        let mut files = vec![
                (HOME, SMS_DB, bytes_of(&sms())),
                (HOME, ADDRESS_BOOK, bytes_of(&address_book())),
                (
                    MEDIA,
                    "Library/SMS/Attachments/ab/01/X/IMG_0001.JPG",
                    b"jpegdata!!".to_vec(),
                ),
                (
                    whatsapp::tests::DOMAIN,
                    "ChatStorage.sqlite",
                    bytes_of(&whatsapp::tests::chat_storage()),
                ),
                (whatsapp::tests::DOMAIN, whatsapp::tests::PHOTO, b"jpegdata!!".to_vec()),
        ];
        files.extend(crate::records::tests::files());
        files.extend(crate::notes::tests::files());
        crate::backupread::tests::make_backup(dir.path(), &files, password);
        let s = Session::open(dir.path(), password).unwrap();
        (dir, s)
    }

    #[test]
    fn reads_attributed_body() {
        assert_eq!(
            attributed_text(&attributed("Hi there")).as_deref(),
            Some("Hi there")
        );
        let long = "x".repeat(300);
        assert_eq!(attributed_text(&attributed(&long)), Some(long));
        assert_eq!(attributed_text(b"nothing here"), None);
    }

    #[test]
    fn reads_contacts() {
        let (_d, s) = session(Some("pw"));
        let people = contacts(&s).unwrap();
        let names: Vec<&str> = people.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(names, ["Northside Dental", "Priya Shah", "Tom Reed"]);
        let priya = &people[1];
        assert_eq!(priya.phones[0].label, "Mobile");
        assert_eq!(priya.addresses[0].city, "Leeds");
        assert_eq!(priya.birthday, "2000-01-01");
        assert_eq!(people[0].phones[0].label, "Gym");

        let v = vcard(&people);
        assert!(v.contains("FN:Priya Shah\r\n"));
        assert!(v.contains("TEL;TYPE=CELL:+44 7700 900123\r\n"));
        assert!(v.contains("ADR;TYPE=HOME:;;1 High Street;Leeds;;LS1 1AA;United Kingdom\r\n"));
        assert!(v.contains("NOTE:Line one\\nLine\\, two\\; three\r\n"));
        assert!(v.contains("NICKNAME:Tommy"));
        assert!(v.lines().all(|l| l.len() <= 75));

        let c = contacts_csv(&people);
        assert!(c.starts_with('\u{feff}'));
        assert!(c.contains(",Mobile: +44 7700 900123,"));
        assert!(c.contains("\"Line one\nLine, two; three\""));
    }

    #[test]
    fn reads_conversations_and_messages() {
        let (_d, s) = session(None);
        let book = name_book(&s);
        let convs = conversations(&s, &book).unwrap();
        let titles: Vec<&str> = convs.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(titles, ["Climbing", "Priya Shah", "+15550100"]);
        assert_eq!(convs[0].handles.len(), 2);

        let priya = convs.iter().find(|c| c.title == "Priya Shah").unwrap();
        let msgs = messages(&s, priya.id, &book).unwrap();
        // The reaction is left out; the attachment-only message stays.
        assert_eq!(msgs.len(), 3);
        assert_eq!(msgs[0].sender, "Priya Shah");
        assert_eq!(msgs[0].date, 1_796_721_300_000);
        assert!(msgs[1].from_me);
        assert!(msgs[1].text.starts_with("Yes! 7pm"));
        assert_eq!(msgs[2].text, "");
        assert_eq!(msgs[2].attachments.len(), 2);
        assert_eq!(
            msgs[2].attachments[0].path,
            "Library/SMS/Attachments/ab/01/X/IMG_0001.JPG"
        );
    }

    #[test]
    fn exports_conversations_safely() {
        let (_d, s) = session(Some("pw"));
        let convs = conversations(&s, &name_book(&s)).unwrap();
        let out = tempfile::tempdir().unwrap();
        let opt = ExportOptions {
            html: true,
            csv: true,
            pdf: true,
            attachments: true,
            range: Range::all(),
        };
        let ids: Vec<i64> = convs.iter().map(|c| c.id).collect();
        let (n, msgs, saved, missing, root) = export_messages(
            &s,
            Source::Messages,
            &ids,
            out.path(),
            &opt,
            &CancellationToken::new(),
            &|_, _, _| {},
        )
        .unwrap();
        assert_eq!((n, saved, missing), (3, 1, 1));
        assert_eq!(msgs, 6);
        assert_eq!(root.file_name().unwrap(), "Messages - Test iPhone");
        let dir = root.join("Priya Shah");
        assert_eq!(
            std::fs::read(dir.join("Attachments/IMG_0001.JPG")).unwrap(),
            b"jpegdata!!"
        );
        let html = std::fs::read_to_string(dir.join("Conversation.html")).unwrap();
        assert!(
            html.contains(
                "7pm &lt;b&gt;at&lt;/b&gt; the usual place &amp; bring &quot;snacks&quot;"
            )
        );
        assert!(!html.contains("<b>at</b>"));
        assert!(html.contains("<img src=\"Attachments/IMG_0001.JPG\""));
        assert!(html.contains("[missing.pdf]"));
        let pdf = std::fs::read(dir.join("Conversation.pdf")).unwrap();
        assert!(pdf.starts_with(b"%PDF-"));
        let csv = std::fs::read_to_string(root.join("Climbing/Conversation.csv")).unwrap();
        assert!(csv.contains("'=SUM(A1)"), "formulas are defused");
        // Exporting again never overwrites.
        let (.., root2) = export_messages(
            &s,
            Source::Messages,
            &ids,
            out.path(),
            &opt,
            &CancellationToken::new(),
            &|_, _, _| {},
        )
        .unwrap();
        assert_eq!(root2.file_name().unwrap(), "Messages - Test iPhone (2)");
    }

    #[test]
    fn handle_keys_match_formats() {
        assert_eq!(handle_key("+44 7700 900123"), handle_key("07700900123"));
        assert_eq!(handle_key("Tom@Example.org"), "tom@example.org");
    }
}
