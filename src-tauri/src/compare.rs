// Compares two backups of a device (two versions, or a version and the latest backup) by the
// data in them, not by files: photos, apps, messages, WhatsApp, contacts, notes, calendars,
// calls, voicemail, voice memos and Safari bookmarks, each with what was added and removed.
// This is how "my photos disappeared on Tuesday" is found. Reads only.

use serde::Serialize;
use std::collections::{BTreeMap, HashMap};
use tokio_util::sync::CancellationToken;

use crate::backupdata::{self, Source};
use crate::backupread::Session;
use crate::ops::CANCELLED;
use crate::{backupphotos, notes, records, whatsapp};

/// Items listed per section; the counts are always complete.
const LISTED: usize = 300;

#[derive(Serialize, Clone, Debug, Default, PartialEq)]
pub struct Section {
    pub name: String,
    /// "ok", "absent" (in neither backup) or "error".
    pub state: String,
    pub added: u64,
    pub removed: u64,
    pub changed: u64,
    /// What changed, as short lines; "+ " added, "− " removed, "~ " changed.
    pub items: Vec<String>,
    pub error: String,
}

/// Keyed items of one kind: key -> (label, a number that should match, such as a message count).
type Items = BTreeMap<String, (String, u64)>;

fn diff(name: &str, old: Items, new: Items, unit: &str) -> Section {
    let mut s = Section { name: name.into(), state: "ok".into(), ..Default::default() };
    let push = |s: &mut Section, line: String| {
        if s.items.len() < LISTED {
            s.items.push(line);
        }
    };
    for (k, (label, n)) in &new {
        match old.get(k) {
            None => {
                s.added += 1;
                push(&mut s, format!("+ {label}"));
            }
            Some((_, m)) if m != n => {
                s.changed += 1;
                let d = *n as i64 - *m as i64;
                // With a unit the number is a count ("+3 messages"); without, it is an edit
                // time or a size, which only says that the item changed.
                if unit.is_empty() {
                    push(&mut s, format!("~ {label}: changed"));
                } else {
                    push(&mut s, format!("~ {label}: {}{d} {unit}{}", if d > 0 { "+" } else { "" }, if d.abs() == 1 { "" } else { "s" }));
                }
            }
            _ => {}
        }
    }
    for (k, (label, _)) in &old {
        if !new.contains_key(k) {
            s.removed += 1;
            push(&mut s, format!("− {label}"));
        }
    }
    s
}

fn when(ms: i64) -> String {
    backupdata::local(ms).map(|d| d.format("%-d %b %Y, %H:%M").to_string()).unwrap_or_default()
}

/// Reads one kind from both backups and compares. A kind in neither backup is "absent".
fn section(
    name: &str,
    unit: &str,
    old: &Session,
    new: &Session,
    has: impl Fn(&Session) -> bool,
    read: impl Fn(&Session) -> Result<Items, String>,
) -> Section {
    let (ho, hn) = (has(old), has(new));
    if !ho && !hn {
        return Section { name: name.into(), state: "absent".into(), ..Default::default() };
    }
    let get = |s: &Session, h: bool| if h { read(s) } else { Ok(Items::new()) };
    match (get(old, ho), get(new, hn)) {
        (Ok(a), Ok(b)) => diff(name, a, b, unit),
        (Err(e), _) | (_, Err(e)) => {
            log::warn!("Compare: {name}: {e}");
            Section { name: name.into(), state: "error".into(), error: e, ..Default::default() }
        }
    }
}

fn chats(s: &Session, src: Source) -> Result<Items, String> {
    let book = backupdata::name_book(s);
    Ok(backupdata::chat_list(s, src, &book)?
        .into_iter()
        .map(|c| {
            // The chat's handles identify it across backups; its row number may not.
            let mut h = c.handles.clone();
            h.sort();
            (format!("{}|{}", c.service, h.join(",")), (c.title, c.count))
        })
        .collect())
}

pub fn compare(
    old: &Session,
    new: &Session,
    cancel: &CancellationToken,
    progress: &dyn Fn(u64, u64, &str),
) -> Result<Vec<Section>, String> {
    type Step<'a> = (&'a str, &'a str, Box<dyn Fn(&Session) -> bool + 'a>, Box<dyn Fn(&Session) -> Result<Items, String> + 'a>);
    let steps: Vec<Step> = vec![
        ("Photos and videos", "", Box::new(backupphotos::has_photos), Box::new(|s| {
            Ok(backupphotos::photos(s)?
                .into_iter()
                .map(|p| (p.path.clone(), (format!("{} ({})", p.name, when(p.modified)), p.size)))
                .collect())
        })),
        ("Apps", "", Box::new(|s| s.list("@apps", "").is_ok_and(|l| !l.is_empty())), Box::new(|s| {
            Ok(s.list("@apps", "")?.into_iter().map(|e| (e.name.clone(), (e.name, 0))).collect())
        })),
        ("Messages", "message", Box::new(backupdata::has_messages), Box::new(|s| chats(s, Source::Messages))),
        ("WhatsApp", "message", Box::new(|s| whatsapp::has_whatsapp(s, false)), Box::new(|s| chats(s, Source::Whatsapp))),
        ("WhatsApp Business", "message", Box::new(|s| whatsapp::has_whatsapp(s, true)), Box::new(|s| chats(s, Source::Whatsappbusiness))),
        ("Contacts", "", Box::new(backupdata::has_contacts), Box::new(|s| {
            let mut m = Items::new();
            let mut seen: HashMap<String, u32> = HashMap::new();
            for p in backupdata::contacts(s)? {
                // The same name twice is two contacts.
                let n = seen.entry(p.name.clone()).or_default();
                *n += 1;
                m.insert(format!("{}#{n}", p.name), (p.name, 0));
            }
            Ok(m)
        })),
        ("Notes", "", Box::new(notes::has_notes), Box::new(|s| {
            Ok(notes::notes(s)?
                .into_iter()
                .map(|n| (n.id.to_string(), (n.title, n.modified.max(0) as u64)))
                .collect())
        })),
        ("Calendar events", "", Box::new(records::has_calendars), Box::new(|s| {
            Ok(records::calendars(s)?
                .events
                .into_iter()
                .map(|e| (format!("{}|{}", e.title, e.start), (format!("{} ({})", e.title, when(e.start)), 0)))
                .collect())
        })),
        ("Call history", "", Box::new(records::has_calls), Box::new(|s| {
            let book = backupdata::name_book(s);
            Ok(records::calls(s, &book)?
                .into_iter()
                .map(|c| {
                    let who = if c.name.is_empty() { c.number.clone() } else { c.name.clone() };
                    (format!("{}|{}", c.date, c.number), (format!("{} call, {who} ({})", c.direction, when(c.date)), 0))
                })
                .collect())
        })),
        ("Voicemail", "", Box::new(records::has_voicemail), Box::new(|s| {
            let book = backupdata::name_book(s);
            Ok(records::voicemail(s, &book)?
                .into_iter()
                .map(|r| (format!("{}|{}", r.date, r.number), (format!("{} ({})", r.title, when(r.date)), 0)))
                .collect())
        })),
        ("Voice Memos", "", Box::new(records::has_memos), Box::new(|s| {
            Ok(records::memos(s)?
                .into_iter()
                .map(|r| (format!("{}|{}", r.date, r.title), (format!("{} ({})", r.title, when(r.date)), 0)))
                .collect())
        })),
        ("Safari bookmarks", "", Box::new(records::has_safari), Box::new(|s| {
            let sf = records::safari(s)?;
            Ok(sf.bookmarks.into_iter().chain(sf.reading_list).map(|b| (b.url.clone(), (b.title, 0))).collect())
        })),
    ];
    let total = steps.len() as u64;
    let mut out = Vec::new();
    for (i, (name, unit, has, read)) in steps.into_iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(CANCELLED.into());
        }
        progress(i as u64, total, &format!("Comparing {name}…"));
        out.push(section(name, unit, old, new, has, read));
    }
    progress(total, total, "");
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backupdata::tests::{address_book, bytes_of, sms};
    use crate::backupread::tests::make_backup;

    fn item(k: &str, n: u64) -> (String, (String, u64)) {
        (k.into(), (k.into(), n))
    }

    #[test]
    fn diff_finds_added_removed_and_changed() {
        let old: Items = [item("a", 1), item("b", 5), item("c", 2)].into_iter().collect();
        let new: Items = [item("a", 1), item("b", 8), item("d", 0)].into_iter().collect();
        let s = diff("X", old, new, "message");
        assert_eq!((s.added, s.removed, s.changed), (1, 1, 1));
        assert!(s.items.contains(&"+ d".to_string()));
        assert!(s.items.contains(&"− c".to_string()));
        assert!(s.items.contains(&"~ b: +3 messages".to_string()));
        // Notes compare their edit time: an edited note is "changed", not "+86400000".
        let old: Items = [item("note", 1_000)].into_iter().collect();
        let new: Items = [item("note", 86_401_000)].into_iter().collect();
        assert_eq!(diff("Notes", old, new, "").items, vec!["~ note: changed"]);
    }

    #[test]
    fn compares_two_versions_by_their_data() {
        let dir = tempfile::tempdir().unwrap();
        let (a, b) = (dir.path().join("old"), dir.path().join("new"));
        std::fs::create_dir_all(&a).unwrap();
        std::fs::create_dir_all(&b).unwrap();
        // Old: two photos, all contacts, an app. New: one photo deleted, a contact gone, a new
        // message in one chat, and another app.
        let fewer = {
            let db = address_book();
            db.execute_batch("DELETE FROM ABPerson WHERE ROWID = 3; DELETE FROM ABMultiValue WHERE record_id = 3;").unwrap();
            bytes_of(&db)
        };
        let more_msgs = {
            let db = sms();
            db.execute_batch("INSERT INTO message VALUES (99, 99, 'One more', NULL, 1, 0, 0, 'iMessage', 0); INSERT INTO chat_message_join VALUES (1, 99, 0);").unwrap();
            bytes_of(&db)
        };
        make_backup(
            &a,
            &[
                ("CameraRollDomain", "Media/DCIM/100APPLE/IMG_0001.HEIC", b"x".to_vec()),
                ("CameraRollDomain", "Media/DCIM/100APPLE/IMG_0002.HEIC", b"y".to_vec()),
                ("HomeDomain", "Library/AddressBook/AddressBook.sqlitedb", bytes_of(&address_book())),
                ("HomeDomain", "Library/SMS/sms.db", bytes_of(&sms())),
                ("AppDomain-com.example.notes", "Documents/a", b"1".to_vec()),
            ],
            Some("pw"),
        );
        make_backup(
            &b,
            &[
                ("CameraRollDomain", "Media/DCIM/100APPLE/IMG_0001.HEIC", b"x".to_vec()),
                ("HomeDomain", "Library/AddressBook/AddressBook.sqlitedb", fewer),
                ("HomeDomain", "Library/SMS/sms.db", more_msgs),
                ("AppDomain-com.example.notes", "Documents/a", b"1".to_vec()),
                ("AppDomain-com.example.game", "Documents/b", b"2".to_vec()),
            ],
            None,
        );
        let old = Session::open(&a, Some("pw")).unwrap();
        let new = Session::open(&b, None).unwrap();
        let r = compare(&old, &new, &CancellationToken::new(), &|_, _, _| {}).unwrap();
        let get = |n: &str| r.iter().find(|s| s.name == n).unwrap().clone();
        let photos = get("Photos and videos");
        assert_eq!((photos.added, photos.removed), (0, 1));
        assert!(photos.items[0].starts_with("− IMG_0002.HEIC"));
        assert_eq!(get("Apps").items, vec!["+ com.example.game"]);
        assert_eq!(get("Contacts").items, vec!["− Tom Reed"]);
        let msgs = get("Messages");
        assert_eq!(msgs.changed, 1);
        assert_eq!(msgs.items, vec!["~ Priya Shah: +1 message"]);
        assert_eq!(get("Notes").state, "absent");
    }
}
