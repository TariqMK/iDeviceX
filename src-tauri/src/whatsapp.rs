// Reads WhatsApp chats (ChatStorage.sqlite) from an open backup as Messages conversations,
// so the Messages viewer and its HTML and CSV export work for them too.
// WhatsApp and WhatsApp Business are read separately; a backup can hold both.

use rusqlite::Connection;
use std::collections::HashMap;

use crate::backupdata::{
    APPLE_EPOCH, Attachment, Conversation, Message, col, columns, handle_key, name_for, text,
};
use crate::backupread::Session;

const DOMAINS: [&str; 2] = [
    "AppDomainGroup-group.net.whatsapp.WhatsApp.shared",
    "AppDomainGroup-group.net.whatsapp.WhatsAppSMB.shared",
];
const CHAT_DB: &str = "ChatStorage.sqlite";

// Message types in ZWAMESSAGE.ZMESSAGETYPE.
const IMAGE: i64 = 1;
const VIDEO: i64 = 2;
const AUDIO: i64 = 3;
const CONTACT: i64 = 4;
const LOCATION: i64 = 5;
const GROUP_EVENT: i64 = 6;
const DOCUMENT: i64 = 8;
const SYSTEM: i64 = 10;
const GIF: i64 = 11;
const DELETED: i64 = 14;
const STICKER: i64 = 15;

/// The app group of WhatsApp, or of WhatsApp Business.
fn domain(business: bool) -> &'static str {
    DOMAINS[business as usize]
}

pub fn has_whatsapp(s: &Session, business: bool) -> bool {
    s.has_file(domain(business), CHAT_DB)
}

fn open(s: &Session, business: bool) -> Result<(&'static str, crate::backupread::SharedDb), String> {
    let d = domain(business);
    if !s.has_file(d, CHAT_DB) {
        return Err("This backup has no WhatsApp chats.".into());
    }
    Ok((d, s.open_db(d, CHAT_DB)?))
}

/// WhatsApp dates are seconds since 2001, with a fraction. Returns ms since 1970.
fn wa_ms(d: Option<f64>) -> i64 {
    match d {
        Some(d) if d != 0.0 => ((d + APPLE_EPOCH as f64) * 1000.0).round() as i64,
        _ => 0,
    }
}

/// "447700900123@s.whatsapp.net" becomes "+447700900123". Other IDs are kept as they are.
fn jid_number(jid: &str) -> String {
    match jid.split_once('@') {
        Some((n, "s.whatsapp.net")) if n.chars().all(|c| c.is_ascii_digit()) => format!("+{n}"),
        _ => jid.to_string(),
    }
}

/// Names WhatsApp itself shows for people (their profile "push" names), by JID.
fn push_names(db: &Connection) -> HashMap<String, String> {
    let mut m = HashMap::new();
    if let Ok(mut st) = db.prepare("SELECT ZJID, ZPUSHNAME FROM ZWAPROFILEPUSHNAME")
        && let Ok(rows) = st.query_map([], |r| Ok((text(r.get(0)?), text(r.get(1)?))))
    {
        for (j, n) in rows.filter_map(Result::ok) {
            if let (Some(j), Some(n)) = (j, n) {
                m.insert(j, n);
            }
        }
    }
    m
}

/// A person's name: the device's contacts first, then their WhatsApp name, then the number.
fn person(jid: &str, contact_name: Option<String>, book: &HashMap<String, String>, push: &HashMap<String, String>) -> String {
    let number = jid_number(jid);
    if let Some(n) = contact_name {
        return n;
    }
    if !handle_key(&number).is_empty() && book.contains_key(&handle_key(&number)) {
        return name_for(book, &number);
    }
    push.get(jid).map(|n| format!("~{n}")).unwrap_or(number)
}

pub fn conversations(s: &Session, business: bool, book: &HashMap<String, String>) -> Result<Vec<Conversation>, String> {
    let (_, db) = open(s, business)?;
    let db = db.lock().unwrap();
    let e = |e: rusqlite::Error| format!("Could not read WhatsApp chats: {e}");
    let push = push_names(&db);
    let sc = columns(&db, "ZWACHATSESSION");

    // Group members, for search and the header of an export.
    let mut members: HashMap<i64, Vec<String>> = HashMap::new();
    if let Ok(mut st) = db.prepare("SELECT ZCHATSESSION, ZMEMBERJID FROM ZWAGROUPMEMBER")
        && let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, Option<i64>>(0)?, text(r.get(1)?))))
    {
        for (c, j) in rows.filter_map(Result::ok) {
            if let (Some(c), Some(j)) = (c, j) {
                members.entry(c).or_default().push(jid_number(&j));
            }
        }
    }

    let sql = format!(
        "SELECT s.Z_PK, s.ZCONTACTJID, {}, COUNT(m.Z_PK), MAX(m.ZMESSAGEDATE) FROM ZWACHATSESSION s \
         LEFT JOIN ZWAMESSAGE m ON m.ZCHATSESSION = s.Z_PK AND COALESCE(m.ZMESSAGETYPE, 0) NOT IN ({GROUP_EVENT}, {SYSTEM}) \
         GROUP BY s.Z_PK",
        col(&sc, "ZPARTNERNAME", "s"),
    );
    let mut st = db.prepare(&sql).map_err(e)?;
    let rows: Vec<_> = st
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                text(r.get(1)?).unwrap_or_default(),
                text(r.get(2)?),
                r.get::<_, i64>(3)?,
                r.get::<_, Option<f64>>(4)?,
            ))
        })
        .map_err(e)?
        .filter_map(Result::ok)
        .collect();
    drop(st);
    drop(db);

    let mut out = Vec::new();
    for (id, jid, partner, count, date) in rows {
        // Status updates are kept in a chat of their own; they are not a conversation.
        if count == 0 || jid == "status@broadcast" {
            continue;
        }
        let group = jid.ends_with("@g.us");
        let title = if group {
            partner.unwrap_or_else(|| "Group".into())
        } else {
            person(&jid, partner, book, &push)
        };
        let handles = if group {
            members.remove(&id).unwrap_or_default()
        } else {
            vec![jid_number(&jid)]
        };
        let last_text = messages(s, business, id, book)?
            .last()
            .map(|m| m.text.clone())
            .unwrap_or_default();
        out.push(Conversation {
            id,
            title,
            handles,
            service: "WhatsApp".into(),
            group,
            count: count as u64,
            last_date: wa_ms(date),
            last_text,
        });
    }
    out.sort_by_key(|c| std::cmp::Reverse(c.last_date));
    Ok(out)
}

fn mime_of(name: &str) -> &'static str {
    let ext = name.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "heic" => "image/heic",
        "mp4" => "video/mp4",
        "mov" => "video/quicktime",
        "opus" | "ogg" => "audio/ogg",
        "m4a" | "aac" => "audio/mp4",
        "mp3" => "audio/mpeg",
        "pdf" => "application/pdf",
        _ => "application/octet-stream",
    }
}

/// What a media message is called when its file is not in the backup.
fn kind_name(t: i64) -> &'static str {
    match t {
        IMAGE => "Photo",
        VIDEO => "Video",
        AUDIO => "Voice message",
        DOCUMENT => "Document",
        GIF => "GIF",
        STICKER => "Sticker",
        _ => "Attachment",
    }
}

/// Where a media file is in the backup. WhatsApp stores "Media/…"; the backup has "Message/Media/…".
fn media_path(s: &Session, domain: &str, local: &str) -> String {
    let p = local.trim_start_matches('/');
    let candidates = [p.to_string(), format!("Message/{p}")];
    candidates
        .iter()
        .find(|c| s.has_file(domain, c))
        .cloned()
        .unwrap_or_else(|| candidates[1].clone())
}

pub fn messages(s: &Session, business: bool, chat: i64, book: &HashMap<String, String>) -> Result<Vec<Message>, String> {
    let (domain, db) = open(s, business)?;
    let db = db.lock().unwrap();
    let e = |e: rusqlite::Error| format!("Could not read WhatsApp messages: {e}");
    let push = push_names(&db);
    let mc = columns(&db, "ZWAMESSAGE");
    let ic = columns(&db, "ZWAMEDIAITEM");
    let gc = columns(&db, "ZWAGROUPMEMBER");

    // Who sent each message in a chat, for groups.
    let mut senders: HashMap<i64, String> = HashMap::new();
    let member_sql = format!(
        "SELECT Z_PK, ZMEMBERJID, {} FROM ZWAGROUPMEMBER g",
        col(&gc, "ZCONTACTNAME", "g")
    );
    if let Ok(mut st) = db.prepare(&member_sql)
        && let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, text(r.get(1)?), text(r.get(2)?))))
    {
        for (pk, j, n) in rows.filter_map(Result::ok) {
            senders.insert(pk, person(&j.unwrap_or_default(), n, book, &push));
        }
    }
    let partner: (String, bool) = db
        .query_row(
            &format!(
                "SELECT ZCONTACTJID, {} FROM ZWACHATSESSION s WHERE Z_PK = ?1",
                col(&columns(&db, "ZWACHATSESSION"), "ZPARTNERNAME", "s")
            ),
            [chat],
            |r| {
                let jid = text(r.get(0)?).unwrap_or_default();
                let group = jid.ends_with("@g.us");
                Ok((if group { String::new() } else { person(&jid, text(r.get(1)?), book, &push) }, group))
            },
        )
        .map_err(e)?;

    let sql = format!(
        "SELECT m.Z_PK, m.ZMESSAGEDATE, m.ZISFROMME, m.ZTEXT, COALESCE(m.ZMESSAGETYPE, 0), {}, {}, \
         {}, {}, {}, {}, {}, {} FROM ZWAMESSAGE m LEFT JOIN ZWAMEDIAITEM i ON i.ZMESSAGE = m.Z_PK \
         WHERE m.ZCHATSESSION = ?1 ORDER BY m.ZMESSAGEDATE, m.Z_PK",
        col(&mc, "ZGROUPMEMBER", "m"),
        col(&mc, "ZFROMJID", "m"),
        col(&ic, "ZMEDIALOCALPATH", "i"),
        col(&ic, "ZFILESIZE", "i"),
        col(&ic, "ZTITLE", "i"),
        col(&ic, "ZVCARDNAME", "i"),
        col(&ic, "ZLATITUDE", "i"),
        col(&ic, "ZLONGITUDE", "i"),
    );
    let mut st = db.prepare(&sql).map_err(e)?;
    let rows: Vec<_> = st
        .query_map([chat], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                r.get::<_, Option<f64>>(1)?,
                r.get::<_, Option<i64>>(2)?.unwrap_or(0) != 0,
                text(r.get(3)?),
                r.get::<_, i64>(4)?,
                r.get::<_, Option<i64>>(5)?,
                text(r.get(6)?),
                text(r.get(7)?),
                r.get::<_, Option<i64>>(8)?.unwrap_or(0),
                text(r.get(9)?),
                text(r.get(10)?),
                r.get::<_, Option<f64>>(11)?,
                r.get::<_, Option<f64>>(12)?,
            ))
        })
        .map_err(e)?
        .filter_map(Result::ok)
        .collect();
    drop(st);
    drop(db);

    let mut out = Vec::new();
    for (id, date, from_me, body, kind, member, from_jid, local, size, title, vcard, lat, lon) in rows {
        // Group events ("Priya added Tom") and security notices have no readable text.
        if kind == GROUP_EVENT || kind == SYSTEM {
            continue;
        }
        let sender = if from_me {
            "Me".to_string()
        } else if let Some(n) = member.and_then(|m| senders.get(&m)) {
            n.clone()
        } else if partner.1 {
            from_jid.as_deref().map(jid_number).unwrap_or_default()
        } else {
            partner.0.clone()
        };
        let mut msg_text = body.unwrap_or_default();
        let mut attachments = vec![];
        match kind {
            CONTACT => msg_text = format!("Contact: {}", vcard.or(title).unwrap_or_default()),
            LOCATION => {
                let place = title.map(|t| format!("{t} ")).unwrap_or_default();
                msg_text = match (lat, lon) {
                    (Some(a), Some(b)) => format!("Location: {place}({a:.5}, {b:.5})"),
                    _ => format!("Location: {place}").trim_end().to_string(),
                };
            }
            DELETED => msg_text = "This message was deleted.".into(),
            IMAGE | VIDEO | AUDIO | DOCUMENT | GIF | STICKER => {
                let path = local.as_deref().map(|l| media_path(s, domain, l)).unwrap_or_default();
                let file = path.rsplit('/').next().unwrap_or("").to_string();
                let name = match (kind, &title) {
                    (DOCUMENT, Some(t)) => t.clone(),
                    _ if !file.is_empty() => file.clone(),
                    _ => kind_name(kind).to_string(),
                };
                // A photo's or document's title is its caption; keep it as the text.
                if kind != DOCUMENT
                    && let Some(t) = &title
                    && msg_text.is_empty()
                {
                    msg_text = t.clone();
                }
                attachments.push(Attachment {
                    mime: mime_of(if file.is_empty() { &name } else { &file }).into(),
                    name,
                    size: size.max(0) as u64,
                    domain: domain.into(),
                    path,
                });
            }
            _ => {}
        }
        if msg_text.trim().is_empty() && attachments.is_empty() {
            continue;
        }
        out.push(Message {
            id,
            date: wa_ms(date),
            from_me,
            sender,
            text: msg_text.trim().to_string(),
            service: "WhatsApp".into(),
            attachments,
        });
    }
    Ok(out)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::backupdata::tests::session;
    use crate::backupdata::{ExportOptions, Source, export_messages};
    use tokio_util::sync::CancellationToken;

    pub const DOMAIN: &str = DOMAINS[0];
    pub const PHOTO: &str = "Message/Media/447700900123@s.whatsapp.net/a/b/photo1.jpg";

    /// A small ChatStorage.sqlite: a one-to-one chat, a group and the status chat.
    pub fn chat_storage() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE ZWACHATSESSION (Z_PK INTEGER PRIMARY KEY, ZCONTACTJID TEXT, ZPARTNERNAME TEXT);
             CREATE TABLE ZWAMESSAGE (Z_PK INTEGER PRIMARY KEY, ZCHATSESSION INTEGER, ZMESSAGEDATE REAL, ZISFROMME INTEGER,
               ZTEXT TEXT, ZMESSAGETYPE INTEGER, ZGROUPMEMBER INTEGER, ZFROMJID TEXT);
             CREATE TABLE ZWAMEDIAITEM (Z_PK INTEGER PRIMARY KEY, ZMESSAGE INTEGER, ZMEDIALOCALPATH TEXT, ZFILESIZE INTEGER,
               ZTITLE TEXT, ZVCARDNAME TEXT, ZLATITUDE REAL, ZLONGITUDE REAL);
             CREATE TABLE ZWAGROUPMEMBER (Z_PK INTEGER PRIMARY KEY, ZCHATSESSION INTEGER, ZMEMBERJID TEXT, ZCONTACTNAME TEXT);
             CREATE TABLE ZWAPROFILEPUSHNAME (Z_PK INTEGER PRIMARY KEY, ZJID TEXT, ZPUSHNAME TEXT);

             INSERT INTO ZWACHATSESSION VALUES (1, '447700900123@s.whatsapp.net', NULL);
             INSERT INTO ZWACHATSESSION VALUES (2, '120363000000@g.us', 'Book club');
             INSERT INTO ZWACHATSESSION VALUES (3, 'status@broadcast', NULL);

             INSERT INTO ZWAMESSAGE VALUES (1, 1, 818400000.5, 0, 'Hi <there> & welcome', 0, NULL, '447700900123@s.whatsapp.net');
             INSERT INTO ZWAMESSAGE VALUES (2, 1, 818400060, 1, NULL, 1, NULL, NULL);
             INSERT INTO ZWAMESSAGE VALUES (3, 1, 818400120, 0, NULL, 3, NULL, '447700900123@s.whatsapp.net');
             INSERT INTO ZWAMESSAGE VALUES (4, 1, 818400180, 1, NULL, 5, NULL, NULL);
             INSERT INTO ZWAMEDIAITEM VALUES (1, 2, 'Media/447700900123@s.whatsapp.net/a/b/photo1.jpg', 10, 'Sunset', NULL, NULL, NULL);
             INSERT INTO ZWAMEDIAITEM VALUES (2, 3, NULL, 0, NULL, NULL, NULL, NULL);
             INSERT INTO ZWAMEDIAITEM VALUES (3, 4, NULL, 0, 'Leeds Station', NULL, 53.7949, -1.5474);

             INSERT INTO ZWAGROUPMEMBER VALUES (1, 2, '447700900999@s.whatsapp.net', NULL);
             INSERT INTO ZWAGROUPMEMBER VALUES (2, 2, '15550100@s.whatsapp.net', NULL);
             INSERT INTO ZWAPROFILEPUSHNAME VALUES (1, '447700900999@s.whatsapp.net', 'Sam');
             INSERT INTO ZWAMESSAGE VALUES (5, 2, 818500000, 0, NULL, 6, NULL, '120363000000@g.us');
             INSERT INTO ZWAMESSAGE VALUES (6, 2, 818500060, 0, 'Chapter 3 tonight?', 0, 1, '120363000000@g.us');
             INSERT INTO ZWAMESSAGE VALUES (7, 2, 818500120, 0, 'Yes', 0, 2, '120363000000@g.us');
             INSERT INTO ZWAMESSAGE VALUES (8, 2, 818500180, 1, 'See you', 0, NULL, NULL);

             INSERT INTO ZWAMESSAGE VALUES (9, 3, 818600000, 0, 'status text', 0, NULL, NULL);",
        )
        .unwrap();
        db
    }

    #[test]
    fn reads_whatsapp_chats() {
        let (_d, s) = session(Some("pw"));
        assert!(has_whatsapp(&s, false));
        assert!(!has_whatsapp(&s, true));
        let book = crate::backupdata::name_book(&s);
        let convs = conversations(&s, false, &book).unwrap();
        let titles: Vec<&str> = convs.iter().map(|c| c.title.as_str()).collect();
        // Status updates are left out. The number matches a contact in the backup.
        assert_eq!(titles, ["Book club", "Priya Shah"]);
        assert!(convs[0].group && !convs[1].group);
        assert_eq!(convs[0].count, 3, "group events are not counted");
        assert_eq!(convs[0].last_text, "See you");

        let group = messages(&s, false, convs[0].id, &book).unwrap();
        let who: Vec<&str> = group.iter().map(|m| m.sender.as_str()).collect();
        assert_eq!(who, ["~Sam", "+15550100", "Me"]);

        let chat = messages(&s, false, convs[1].id, &book).unwrap();
        assert_eq!(chat.len(), 4);
        assert_eq!(chat[0].sender, "Priya Shah");
        assert_eq!(chat[0].date, (818_400_000_500 + APPLE_EPOCH * 1000));
        assert_eq!(chat[1].text, "Sunset");
        assert_eq!(chat[1].attachments[0].path, PHOTO);
        assert_eq!(chat[1].attachments[0].mime, "image/jpeg");
        assert_eq!(chat[2].attachments[0].name, "Voice message");
        assert_eq!(chat[3].text, "Location: Leeds Station (53.79490, -1.54740)");
    }

    #[test]
    fn exports_whatsapp_chats() {
        let (_d, s) = session(None);
        let convs = conversations(&s, false, &crate::backupdata::name_book(&s)).unwrap();
        let out = tempfile::tempdir().unwrap();
        let opt = ExportOptions { html: true, csv: true, pdf: false, attachments: true, range: crate::records::Range::all() };
        let ids: Vec<i64> = convs.iter().map(|c| c.id).collect();
        let (n, msgs, saved, missing, root) =
            export_messages(&s, Source::Whatsapp, &ids, out.path(), &opt, &CancellationToken::new(), &|_, _, _| {})
                .unwrap();
        assert_eq!((n, msgs, saved, missing), (2, 7, 1, 1));
        assert_eq!(root.file_name().unwrap(), "WhatsApp - Test iPhone");
        let dir = root.join("Priya Shah");
        assert_eq!(std::fs::read(dir.join("Attachments/photo1.jpg")).unwrap(), b"jpegdata!!");
        let html = std::fs::read_to_string(dir.join("Conversation.html")).unwrap();
        assert!(html.contains("Hi &lt;there&gt; &amp; welcome"));
        assert!(html.contains("<img src=\"Attachments/photo1.jpg\""));
        assert!(html.contains("[Voice message]"));
        let group = std::fs::read_to_string(root.join("Book club/Conversation.html")).unwrap();
        assert!(group.contains("<span class=\"who\">~Sam</span>"));
    }

    #[test]
    fn numbers_from_jids() {
        assert_eq!(jid_number("447700900123@s.whatsapp.net"), "+447700900123");
        assert_eq!(jid_number("120363000000@g.us"), "120363000000@g.us");
    }
}
