// "Export everything": saves every kind of data in an open backup into one new folder,
// optionally only from a date range. Each part uses the same export as its own tab.

use serde::Deserialize;
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

use crate::backupdata::{self, ExportOptions, Source};
use crate::backupread::{Session, safe_name};
use crate::files::unique_local;
use crate::notes;
use crate::ops::CANCELLED;
use crate::records::{self, Range};

#[derive(Deserialize, Clone, Debug, Default)]
pub struct AllOptions {
    pub messages: bool,
    pub whatsapp: bool,
    pub whatsapp_business: bool,
    pub contacts: bool,
    pub calendars: bool,
    pub notes: bool,
    pub calls: bool,
    pub voicemail: bool,
    pub memos: bool,
    pub safari: bool,
    pub reminders: bool,
    pub health: bool,
    /// Message attachments, and the audio of voicemail and voice memos.
    pub attachments: bool,
    /// Chats and notes as PDF as well as HTML.
    pub pdf: bool,
    pub range: Range,
}

fn write(p: &Path, body: impl AsRef<[u8]>) -> Result<(), String> {
    std::fs::write(p, body).map_err(|e| format!("Could not write {}: {e}", p.display()))
}

fn n(count: usize, word: &str) -> String {
    format!("{count} {word}{}", if count == 1 { "" } else { "s" })
}

/// Returns (what was saved, one line per part; the new folder).
pub fn export_all(
    s: &Session,
    o: &AllOptions,
    dest: &Path,
    cancel: &CancellationToken,
    progress: &dyn Fn(u64, u64, &str),
) -> Result<(Vec<String>, PathBuf), String> {
    let day = chrono::Local::now().format("%Y-%m-%d");
    let root = unique_local(dest, &safe_name(&format!("{} data {day}", s.device_name)));
    std::fs::create_dir_all(&root).map_err(|e| format!("Could not create {}: {e}", root.display()))?;
    let r = o.range;

    type Part<'a> = (&'a str, bool);
    let parts: Vec<Part> = vec![
        ("Messages", o.messages && backupdata::has_messages(s)),
        ("WhatsApp", o.whatsapp && crate::whatsapp::has_whatsapp(s, false)),
        ("WhatsApp Business", o.whatsapp_business && crate::whatsapp::has_whatsapp(s, true)),
        ("Contacts", o.contacts && backupdata::has_contacts(s)),
        ("Calendars", o.calendars && records::has_calendars(s)),
        ("Notes", o.notes && notes::has_notes(s)),
        ("Call history", o.calls && records::has_calls(s)),
        ("Voicemail", o.voicemail && records::has_voicemail(s)),
        ("Voice Memos", o.memos && records::has_memos(s)),
        ("Safari", o.safari && records::has_safari(s)),
        ("Reminders", o.reminders && crate::reminders::has_reminders(s)),
        ("Health", o.health && crate::health::has_health(s)),
    ];
    let todo: Vec<&str> = parts.iter().filter(|p| p.1).map(|p| p.0).collect();
    if todo.is_empty() {
        return Err("Choose at least one kind of data that this backup holds.".into());
    }
    const STEP: u64 = 1000;
    let total = todo.len() as u64 * STEP;
    let book = backupdata::name_book(s);
    let mut done_lines = Vec::new();

    for (i, part) in todo.iter().enumerate() {
        if cancel.is_cancelled() {
            return Err(CANCELLED.into());
        }
        let base = i as u64 * STEP;
        let inner = |d: u64, t: u64, name: &str| {
            let f = (d.min(t) * STEP).checked_div(t).unwrap_or(0);
            progress(base + f, total, &format!("{part}: {name}"));
        };
        inner(0, 1, "");
        let line = match *part {
            "Messages" | "WhatsApp" | "WhatsApp Business" => {
                let src = match *part {
                    "Messages" => Source::Messages,
                    "WhatsApp" => Source::Whatsapp,
                    _ => Source::Whatsappbusiness,
                };
                let ids: Vec<i64> = backupdata::chat_list(s, src, &book)?.iter().map(|c| c.id).collect();
                let opt = ExportOptions { html: true, csv: true, pdf: o.pdf, attachments: o.attachments, range: r };
                let (convs, msgs, saved, ..) = backupdata::export_messages(s, src, &ids, &root, &opt, cancel, &inner)?;
                let mut l = format!("{part}: {} ({})", n(convs as usize, "conversation"), n(msgs as usize, "message"));
                if o.attachments {
                    l.push_str(&format!(", {}", n(saved as usize, "attachment")));
                }
                l
            }
            "Contacts" => {
                let people = backupdata::contacts(s)?;
                write(&root.join("Contacts.vcf"), backupdata::vcard(&people))?;
                write(&root.join("Contacts.csv"), backupdata::contacts_csv(&people))?;
                format!("Contacts: {}", n(people.len(), "contact"))
            }
            "Calendars" => {
                let c = records::calendars(s)?;
                let ev = records::pick_events(&c, &[], r);
                write(&root.join("Calendars.ics"), records::ics(&ev, &format!("Calendars - {}", s.device_name)))?;
                write(&root.join("Calendars.csv"), records::events_csv(&ev))?;
                format!("Calendars: {}", n(ev.len(), "event"))
            }
            "Notes" => {
                let f = notes::NoteFormats { txt: true, html: true, pdf: o.pdf };
                let (count, _) = notes::export_notes(s, &[], &root, &f, r, cancel, &inner)?;
                format!("Notes: {}", n(count as usize, "note"))
            }
            "Call history" => {
                let calls = records::calls(s, &book)?;
                let picked: Vec<&records::Call> = calls.iter().filter(|c| r.has(c.date)).collect();
                write(&root.join("Call history.csv"), records::calls_csv(&picked))?;
                format!("Call history: {}", n(picked.len(), "call"))
            }
            "Voicemail" | "Voice Memos" => {
                let vm = *part == "Voicemail";
                let list = if vm { records::voicemail(s, &book)? } else { records::memos(s)? };
                let picked: Vec<&records::Recording> = list.iter().filter(|x| r.has(x.date)).collect();
                let word = if vm { "voicemail" } else { "memo" };
                if o.attachments {
                    let (saved, ..) = records::export_recordings(s, &picked, vm, &root, cancel, &inner)?;
                    format!("{part}: {} ({} with audio)", n(picked.len(), word), saved)
                } else {
                    let csv = records::recordings_csv(&picked, vm, &Default::default());
                    write(&root.join(format!("{part}.csv")), csv)?;
                    format!("{part}: {}", n(picked.len(), word))
                }
            }
            "Safari" => {
                let sf = records::safari(s)?;
                let hist: Vec<&records::Visit> = sf.history.iter().filter(|v| r.has(v.date)).collect();
                let marks: Vec<&records::Bookmark> = sf.bookmarks.iter().collect();
                let reading: Vec<&records::Bookmark> = sf.reading_list.iter().collect();
                if !hist.is_empty() {
                    write(&root.join("Safari history.csv"), records::history_csv(&hist))?;
                }
                if !marks.is_empty() {
                    write(&root.join("Safari bookmarks.html"), records::bookmarks_html(&marks, "Bookmarks"))?;
                    write(&root.join("Safari bookmarks.csv"), records::bookmarks_csv(&marks))?;
                }
                if !reading.is_empty() {
                    write(&root.join("Safari Reading List.csv"), records::bookmarks_csv(&reading))?;
                }
                format!(
                    "Safari: {}, {}, {}",
                    n(hist.len(), "history item"),
                    n(marks.len(), "bookmark"),
                    n(reading.len(), "Reading List item")
                )
            }
            "Reminders" => {
                let all = crate::reminders::reminders(s)?;
                // Reminders without a due date are kept: a date range would hide open to-dos.
                let picked: Vec<&crate::reminders::Reminder> = all.iter().filter(|x| x.due == 0 || r.has(x.due)).collect();
                write(&root.join("Reminders.csv"), crate::reminders::csv(&picked))?;
                write(&root.join("Reminders.ics"), crate::reminders::ics(&picked))?;
                format!("Reminders: {}", n(picked.len(), "reminder"))
            }
            "Health" => {
                let rows = crate::health::export_csv(s, None, &root.join("Health.csv"), cancel, &inner)?;
                format!("Health: {}", n(rows as usize, "measurement"))
            }
            _ => continue,
        };
        done_lines.push(line);
    }
    progress(total, total, "");
    Ok((done_lines, root))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exports_everything_in_a_range() {
        let (_d, s) = crate::backupdata::tests::session(Some("pw"));
        let out = tempfile::tempdir().unwrap();
        let o = AllOptions {
            messages: true,
            whatsapp: true,
            whatsapp_business: true,
            contacts: true,
            calendars: true,
            notes: true,
            calls: true,
            voicemail: true,
            memos: true,
            safari: true,
            reminders: true,
            health: true,
            attachments: true,
            pdf: false,
            // 2026-12-08 00:00 UTC onwards.
            range: Range { from: Some(1_796_688_000_000), to: None },
        };
        let (lines, root) = export_all(&s, &o, out.path(), &CancellationToken::new(), &|_, _, _| {}).unwrap();
        let text = lines.join("\n");
        assert!(text.contains("Contacts: 3 contacts"), "{text}");
        assert!(text.contains("Call history: 3 calls"), "{text}");
        assert!(text.contains("Safari: 2 history items"), "the visit a day earlier is left out: {text}");
        assert!(text.contains("Voicemail: 2 voicemails (1 with audio)"), "{text}");
        assert!(!text.contains("WhatsApp Business"), "not in this backup");
        for f in ["Contacts.vcf", "Calendars.ics", "Call history.csv", "Safari bookmarks.html"] {
            assert!(root.join(f).exists(), "{f}");
        }
        assert!(root.join("Messages - Test iPhone/Priya Shah/Conversation.html").exists());
        // The SMS from a day earlier is outside the range: that conversation is left out.
        assert!(!root.join("Messages - Test iPhone/+15550100").exists());
    }
}
