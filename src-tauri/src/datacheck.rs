// "Check data": reads every kind of data an open backup can show (messages, notes, calendars
// and so on) and reports, for each, whether it is there, how much was read, or the error.
// A change in a new iOS version then shows as one clear line, not a blank tab.

use serde::Serialize;

use crate::backupdata::{self, Source};
use crate::backupread::Session;
use crate::{notes, records, whatsapp};

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Item {
    pub name: String,
    /// "ok", "absent" (the backup does not hold it) or "error".
    pub state: String,
    /// "212 conversations", or the error.
    pub detail: String,
}

fn n(count: usize, word: &str) -> String {
    format!("{count} {word}{}", if count == 1 { "" } else { "s" })
}

fn item(name: &str, has: bool, read: impl FnOnce() -> Result<String, String>) -> Item {
    let (state, detail) = if !has {
        ("absent", "Not in this backup".to_string())
    } else {
        match read() {
            Ok(d) => ("ok", d),
            Err(e) => ("error", e),
        }
    };
    if state == "error" {
        log::warn!("Data check: {name}: {detail}");
    }
    Item { name: name.into(), state: state.into(), detail }
}

pub fn check(s: &Session) -> Vec<Item> {
    let book = backupdata::name_book(s);
    let chats = |src: Source| -> Result<String, String> {
        let convs = backupdata::chat_list(s, src, &book)?;
        // Read the newest conversation too, so its messages are checked, not only the list.
        if let Some(c) = convs.first() {
            backupdata::chat_messages(s, src, c.id, &book)?;
        }
        let msgs: u64 = convs.iter().map(|c| c.count).sum();
        Ok(format!("{} ({})", n(convs.len(), "conversation"), n(msgs as usize, "message")))
    };
    vec![
        item("Messages", backupdata::has_messages(s), || chats(Source::Messages)),
        item("WhatsApp", whatsapp::has_whatsapp(s, false), || chats(Source::Whatsapp)),
        item("WhatsApp Business", whatsapp::has_whatsapp(s, true), || chats(Source::Whatsappbusiness)),
        item("Contacts", backupdata::has_contacts(s), || {
            Ok(n(backupdata::contacts(s)?.len(), "contact"))
        }),
        item("Calendars", records::has_calendars(s), || {
            let c = records::calendars(s)?;
            Ok(format!("{}, {}", n(c.calendars.len(), "calendar"), n(c.events.len(), "event")))
        }),
        item("Notes", notes::has_notes(s), || {
            let all = notes::notes(s)?;
            let locked = all.iter().filter(|x| x.locked).count();
            Ok(if locked > 0 {
                format!("{} ({locked} locked)", n(all.len(), "note"))
            } else {
                n(all.len(), "note")
            })
        }),
        item("Call history", records::has_calls(s), || Ok(n(records::calls(s, &book)?.len(), "call"))),
        item("Voicemail", records::has_voicemail(s), || {
            Ok(n(records::voicemail(s, &book)?.len(), "voicemail"))
        }),
        item("Voice Memos", records::has_memos(s), || Ok(n(records::memos(s)?.len(), "recording"))),
        item("Reminders", crate::reminders::has_reminders(s), || {
            Ok(n(crate::reminders::reminders(s)?.len(), "reminder"))
        }),
        item("Health", crate::health::has_health(s), || {
            let k = crate::health::kinds(s)?;
            let total: u64 = k.iter().map(|x| x.count).sum();
            Ok(format!("{} of {}", n(total as usize, "measurement"), n(k.len(), "kind")))
        }),
        item("Safari", records::has_safari(s), || {
            let sf = records::safari(s)?;
            Ok(format!(
                "{}, {}, {}",
                n(sf.history.len(), "history item"),
                n(sf.bookmarks.len(), "bookmark"),
                n(sf.reading_list.len(), "Reading List item")
            ))
        }),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::backupdata::tests::{bytes_of, session};
    use crate::backupread::tests::make_backup;

    #[test]
    fn reports_each_kind_of_data() {
        let (_d, s) = session(Some("pw"));
        let r = check(&s);
        let get = |name: &str| r.iter().find(|i| i.name == name).unwrap().clone();
        assert_eq!(get("Messages").detail, "3 conversations (7 messages)");
        assert_eq!(get("Contacts").detail, "3 contacts");
        assert_eq!(get("Notes").detail, "3 notes (1 locked)");
        assert_eq!(get("WhatsApp Business").state, "absent");
        assert!(r.iter().all(|i| i.state != "error"), "{r:?}");
    }

    #[test]
    fn names_a_database_it_cannot_read() {
        let d = tempfile::tempdir().unwrap();
        let broken = rusqlite::Connection::open_in_memory().unwrap();
        broken.execute_batch("CREATE TABLE unrelated (x INTEGER);").unwrap();
        make_backup(
            d.path(),
            &[
                ("HomeDomain", "Library/AddressBook/AddressBook.sqlitedb", bytes_of(&broken)),
                ("HomeDomain", "Library/Calendar/Calendar.sqlitedb", b"not a database".to_vec()),
            ],
            None,
        );
        let s = Session::open(d.path(), None).unwrap();
        let r = check(&s);
        let get = |name: &str| r.iter().find(|i| i.name == name).unwrap().clone();
        assert_eq!(get("Contacts").state, "error");
        assert!(get("Contacts").detail.starts_with("Could not read contacts"), "{:?}", get("Contacts"));
        assert_eq!(get("Calendars").state, "error");
        assert_eq!(get("Messages").state, "absent");
    }
}
