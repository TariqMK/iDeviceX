// Reads Calendars, Call history, Voicemail, Voice Memos and Safari (history, bookmarks,
// Reading List) from an open backup, and writes their exports: iCal, CSV, a browser
// bookmarks file, and copies of the audio files. Everything is read in memory.

use chrono::{Datelike, Duration, NaiveDate, Utc};
use rusqlite::Connection;
use rusqlite::types::Value as Sql;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

use crate::backupdata::{
    APPLE_EPOCH, col, columns, csv_row, fold, html_escape, local, name_for, text,
};
use crate::backupread::{Session, safe_name};
use crate::files::unique_local;
use crate::ops::CANCELLED;

const HOME: &str = "HomeDomain";
const CALENDAR_DB: &str = "Library/Calendar/Calendar.sqlitedb";
const CALL_DB: &str = "Library/CallHistoryDB/CallHistory.storedata";
const VOICEMAIL_DB: &str = "Library/Voicemail/voicemail.db";
const SAFARI_APP: &str = "AppDomain-com.apple.mobilesafari";

/// A date range in ms since 1970; either end may be open.
#[derive(Clone, Copy, Debug, Default, Deserialize)]
pub struct Range {
    pub from: Option<i64>,
    pub to: Option<i64>,
}

impl Range {
    pub fn all() -> Range {
        Range::default()
    }
    pub fn has(&self, ms: i64) -> bool {
        self.from.is_none_or(|f| ms >= f) && self.to.is_none_or(|t| ms <= t)
    }
    pub fn is_all(&self) -> bool {
        self.from.is_none() && self.to.is_none()
    }
}

/// Seconds since 2001 (Apple's Core Data dates) as ms since 1970. 0 or missing gives 0.
pub(crate) fn apple_ms(v: Option<f64>) -> i64 {
    match v {
        Some(s) if s != 0.0 && s.is_finite() => ((s + APPLE_EPOCH as f64) * 1000.0).round() as i64,
        _ => 0,
    }
}

fn real(v: Sql) -> Option<f64> {
    match v {
        Sql::Real(r) => Some(r),
        Sql::Integer(i) => Some(i as f64),
        Sql::Text(t) => t.trim().parse().ok(),
        _ => None,
    }
}

fn stamp(ms: i64) -> String {
    local(ms)
        .map(|d| d.format("%Y-%m-%d %H:%M:%S").to_string())
        .unwrap_or_default()
}

/// "1:05:09" or "4:03".
pub fn duration_text(secs: f64) -> String {
    let s = secs.max(0.0).round() as u64;
    if s >= 3600 {
        format!("{}:{:02}:{:02}", s / 3600, s / 60 % 60, s % 60)
    } else {
        format!("{}:{:02}", s / 60, s % 60)
    }
}

fn plural(n: usize, w: &str) -> String {
    format!("{n} {w}{}", if n == 1 { "" } else { "s" })
}

fn write_file(p: &Path, body: impl AsRef<[u8]>) -> Result<(), String> {
    std::fs::write(p, body).map_err(|e| format!("Could not write {}: {e}", p.display()))
}

fn make_dir(p: &Path) -> Result<(), String> {
    std::fs::create_dir_all(p).map_err(|e| format!("Could not create {}: {e}", p.display()))
}

// ---------- Calendars ----------

#[derive(Serialize, Clone, Debug)]
pub struct CalendarInfo {
    pub id: i64,
    pub title: String,
    pub color: String,
    pub count: u64,
}

#[derive(Serialize, Clone, Debug)]
pub struct Event {
    pub id: i64,
    pub calendar_id: i64,
    pub calendar: String,
    pub title: String,
    pub location: String,
    pub notes: String,
    pub url: String,
    /// ms since 1970. All-day events start at midnight UTC of their day.
    pub start: i64,
    pub end: i64,
    pub all_day: bool,
    /// "Every 2 weeks", or empty.
    pub repeats: String,
    #[serde(skip)]
    pub rrule: String,
    #[serde(skip)]
    pub uid: String,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Calendars {
    pub calendars: Vec<CalendarInfo>,
    pub events: Vec<Event>,
}

pub fn has_calendars(s: &Session) -> bool {
    s.has_file(HOME, CALENDAR_DB)
}

/// (RRULE, words) for a recurrence row.
fn recurrence(freq: i64, interval: i64, count: i64, end_ms: i64) -> (String, String) {
    let (f, unit) = match freq {
        1 => ("DAILY", "day"),
        2 => ("WEEKLY", "week"),
        3 => ("MONTHLY", "month"),
        4 => ("YEARLY", "year"),
        _ => return (String::new(), String::new()),
    };
    let n = interval.max(1);
    let mut rule = format!("FREQ={f}");
    let mut words = if n == 1 {
        format!("Every {unit}")
    } else {
        format!("Every {n} {unit}s")
    };
    if n > 1 {
        let _ = write!(rule, ";INTERVAL={n}");
    }
    if count > 0 {
        let _ = write!(rule, ";COUNT={count}");
        let _ = write!(words, ", {}", plural(count as usize, "time"));
    } else if end_ms > 0 {
        if let Some(d) = chrono::DateTime::from_timestamp_millis(end_ms) {
            let _ = write!(rule, ";UNTIL={}", d.format("%Y%m%dT%H%M%SZ"));
        }
        if let Some(d) = local(end_ms) {
            let _ = write!(words, ", until {}", d.format("%-d %b %Y"));
        }
    }
    (rule, words)
}

pub fn calendars(s: &Session) -> Result<Calendars, String> {
    let db = s.open_db(HOME, CALENDAR_DB)?;
    let db = db.lock().unwrap();
    let e = |e: rusqlite::Error| format!("Could not read calendars: {e}");
    let cc = columns(&db, "Calendar");
    let mut cals: Vec<CalendarInfo> = {
        let mut st = db
            .prepare(&format!(
                "SELECT c.ROWID, {}, {} FROM Calendar c",
                col(&cc, "title", "c"),
                col(&cc, "color", "c")
            ))
            .map_err(e)?;
        st.query_map([], |r| {
            Ok(CalendarInfo {
                id: r.get(0)?,
                title: text(r.get(1)?).unwrap_or_else(|| "Calendar".into()),
                color: text(r.get(2)?).unwrap_or_default(),
                count: 0,
            })
        })
        .map_err(e)?
        .filter_map(Result::ok)
        .collect()
    };

    let ic = columns(&db, "CalendarItem");
    let lc = columns(&db, "Location");
    let has_loc = !lc.is_empty() && ic.iter().any(|c| c == "location_id");
    // Reminders shared this table before iOS 13 (entity_type 3); events are type 2.
    let only_events = if ic.iter().any(|c| c == "entity_type") {
        "WHERE (i.entity_type IS NULL OR i.entity_type = 2)"
    } else {
        ""
    };
    let sql = format!(
        "SELECT i.ROWID, {cal}, {sum}, {desc}, {url}, {start}, {end}, {allday}, {uuid}, {lt}, {la} FROM CalendarItem i {join} {only_events}",
        cal = col(&ic, "calendar_id", "i"),
        sum = col(&ic, "summary", "i"),
        desc = col(&ic, "description", "i"),
        url = col(&ic, "url", "i"),
        start = col(&ic, "start_date", "i"),
        end = col(&ic, "end_date", "i"),
        allday = col(&ic, "all_day", "i"),
        uuid = col(&ic, "UUID", "i"),
        lt = if has_loc { col(&lc, "title", "l") } else { "NULL".into() },
        la = if has_loc { col(&lc, "address", "l") } else { "NULL".into() },
        join = if has_loc { "LEFT JOIN Location l ON l.ROWID = i.location_id" } else { "" },
    );
    let names: HashMap<i64, String> = cals.iter().map(|c| (c.id, c.title.clone())).collect();
    let mut events: Vec<Event> = {
        let mut st = db.prepare(&sql).map_err(e)?;
        st.query_map([], |r| {
            let cal: i64 = r.get::<_, Option<i64>>(1)?.unwrap_or(0);
            let all_day = r.get::<_, Option<i64>>(7)?.unwrap_or(0) != 0;
            let start = apple_ms(real(r.get(5)?));
            let mut end = apple_ms(real(r.get(6)?));
            if end < start {
                end = start;
            }
            let location = [text(r.get(9)?), text(r.get(10)?)]
                .into_iter()
                .flatten()
                .fold(String::new(), |acc, x| {
                    if acc.is_empty() {
                        x
                    } else if acc.contains(&x) {
                        acc
                    } else {
                        format!("{acc}, {x}")
                    }
                });
            let id: i64 = r.get(0)?;
            Ok(Event {
                id,
                calendar_id: cal,
                calendar: names.get(&cal).cloned().unwrap_or_default(),
                title: text(r.get(2)?).unwrap_or_else(|| "New Event".into()),
                notes: text(r.get(3)?).unwrap_or_default(),
                url: text(r.get(4)?).unwrap_or_default(),
                start,
                end,
                all_day,
                location,
                repeats: String::new(),
                rrule: String::new(),
                uid: text(r.get(8)?).unwrap_or_else(|| format!("idevicex-event-{id}")),
            })
        })
        .map_err(e)?
        .filter_map(Result::ok)
        .collect()
    };

    let rc = columns(&db, "Recurrence");
    if rc.iter().any(|c| c == "owner_id") {
        let sql = format!(
            "SELECT r.owner_id, {}, {}, {}, {} FROM Recurrence r",
            col(&rc, "frequency", "r"),
            col(&rc, "interval", "r"),
            col(&rc, "count", "r"),
            col(&rc, "end_date", "r"),
        );
        if let Ok(mut st) = db.prepare(&sql)
            && let Ok(rows) = st.query_map([], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, Option<i64>>(1)?.unwrap_or(0),
                    r.get::<_, Option<i64>>(2)?.unwrap_or(1),
                    r.get::<_, Option<i64>>(3)?.unwrap_or(0),
                    apple_ms(real(r.get(4)?)),
                ))
            })
        {
            let index: HashMap<i64, usize> = events.iter().enumerate().map(|(i, e)| (e.id, i)).collect();
            for (owner, freq, interval, count, end) in rows.filter_map(Result::ok) {
                if let Some(&i) = index.get(&owner) {
                    let (rule, words) = recurrence(freq, interval, count, end);
                    events[i].rrule = rule;
                    events[i].repeats = words;
                }
            }
        }
    }

    events.sort_by_key(|e| std::cmp::Reverse(e.start));
    for c in &mut cals {
        c.count = events.iter().filter(|e| e.calendar_id == c.id).count() as u64;
    }
    cals.retain(|c| c.count > 0);
    cals.sort_by_key(|c| c.title.to_lowercase());
    Ok(Calendars { calendars: cals, events })
}

fn ics_escape(s: &str) -> String {
    s.replace('\\', "\\\\")
        .replace(';', "\\;")
        .replace(',', "\\,")
        .replace("\r\n", "\\n")
        .replace('\n', "\\n")
}

fn utc_day(ms: i64) -> NaiveDate {
    chrono::DateTime::from_timestamp_millis(ms)
        .map(|d| d.date_naive())
        .unwrap_or_default()
}

/// One iCalendar file (RFC 5545) holding the given events.
pub fn ics(events: &[&Event], name: &str) -> String {
    let mut out = String::new();
    let mut line = |l: String| fold(&l, &mut out);
    line("BEGIN:VCALENDAR".into());
    line("VERSION:2.0".into());
    line("PRODID:-//iDeviceX//Backup export//EN".into());
    line("CALSCALE:GREGORIAN".into());
    line(format!("X-WR-CALNAME:{}", ics_escape(name)));
    let now = Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    for e in events {
        line("BEGIN:VEVENT".into());
        line(format!("UID:{}", ics_escape(&e.uid)));
        line(format!("DTSTAMP:{now}"));
        if e.all_day {
            let first = utc_day(e.start);
            // The stored end is the last moment of the last day; DTEND is the day after.
            let mut after = utc_day(e.end - 1000).succ_opt().unwrap_or(first);
            if after <= first {
                after = first + Duration::days(1);
            }
            line(format!("DTSTART;VALUE=DATE:{:04}{:02}{:02}", first.year(), first.month(), first.day()));
            line(format!("DTEND;VALUE=DATE:{:04}{:02}{:02}", after.year(), after.month(), after.day()));
        } else {
            let t = |ms: i64| {
                chrono::DateTime::from_timestamp_millis(ms)
                    .map(|d| d.format("%Y%m%dT%H%M%SZ").to_string())
                    .unwrap_or_default()
            };
            line(format!("DTSTART:{}", t(e.start)));
            line(format!("DTEND:{}", t(e.end.max(e.start))));
        }
        line(format!("SUMMARY:{}", ics_escape(&e.title)));
        if !e.location.is_empty() {
            line(format!("LOCATION:{}", ics_escape(&e.location)));
        }
        if !e.notes.is_empty() {
            line(format!("DESCRIPTION:{}", ics_escape(&e.notes)));
        }
        if !e.url.is_empty() {
            line(format!("URL:{}", e.url.replace(['\r', '\n'], "")));
        }
        if !e.rrule.is_empty() {
            line(format!("RRULE:{}", e.rrule));
        }
        if !e.calendar.is_empty() {
            line(format!("CATEGORIES:{}", ics_escape(&e.calendar)));
        }
        line("END:VEVENT".into());
    }
    line("END:VCALENDAR".into());
    out
}

pub fn events_csv(events: &[&Event]) -> String {
    let mut o = String::from("\u{feff}");
    csv_row(
        &["Calendar", "Title", "Start", "End", "All day", "Location", "Repeats", "Notes", "URL"],
        &mut o,
    );
    for e in events {
        let (start, end) = if e.all_day {
            (utc_day(e.start).to_string(), utc_day(e.end - 1000).max(utc_day(e.start)).to_string())
        } else {
            (stamp(e.start), stamp(e.end))
        };
        csv_row(
            &[
                &e.calendar,
                &e.title,
                &start,
                &end,
                if e.all_day { "Yes" } else { "No" },
                &e.location,
                &e.repeats,
                &e.notes,
                &e.url,
            ],
            &mut o,
        );
    }
    o
}

/// Events in the chosen calendars (all when empty) that touch the date range.
pub fn pick_events<'a>(all: &'a Calendars, cals: &[i64], range: Range) -> Vec<&'a Event> {
    all.events
        .iter()
        .filter(|e| cals.is_empty() || cals.contains(&e.calendar_id))
        .filter(|e| {
            range.is_all()
                || !e.rrule.is_empty()
                || (range.to.is_none_or(|t| e.start <= t) && range.from.is_none_or(|f| e.end >= f))
        })
        .collect()
}

// ---------- Call history ----------

#[derive(Serialize, Clone, Debug)]
pub struct Call {
    pub id: i64,
    pub date: i64,
    pub duration: f64,
    pub number: String,
    pub name: String,
    /// "Outgoing", "Incoming" or "Missed".
    pub direction: String,
    /// "Phone", "FaceTime Video", "FaceTime Audio", or the app's name ("WhatsApp").
    pub kind: String,
}

pub fn has_calls(s: &Session) -> bool {
    s.has_file(HOME, CALL_DB)
}

fn call_kind(provider: &str, call_type: i64) -> String {
    match provider {
        "" | "com.apple.Telephony" => "Phone".into(),
        "com.apple.FaceTime" => match call_type {
            8 => "FaceTime Video".into(),
            16 => "FaceTime Audio".into(),
            _ => "FaceTime".into(),
        },
        p => {
            let last = p.rsplit('.').next().unwrap_or(p);
            let mut c = last.chars();
            match c.next() {
                Some(f) => f.to_uppercase().chain(c).collect(),
                None => p.into(),
            }
        }
    }
}

pub fn calls(s: &Session, book: &HashMap<String, String>) -> Result<Vec<Call>, String> {
    let db = s.open_db(HOME, CALL_DB)?;
    let db = db.lock().unwrap();
    let e = |e: rusqlite::Error| format!("Could not read call history: {e}");
    let cc = columns(&db, "ZCALLRECORD");
    if cc.is_empty() {
        return Err("This call history is in a format iDeviceX cannot read.".into());
    }
    let sql = format!(
        "SELECT c.Z_PK, {}, {}, {}, {}, {}, {}, {}, {} FROM ZCALLRECORD c ORDER BY c.ZDATE DESC",
        col(&cc, "ZDATE", "c"),
        col(&cc, "ZDURATION", "c"),
        col(&cc, "ZADDRESS", "c"),
        col(&cc, "ZNAME", "c"),
        col(&cc, "ZORIGINATED", "c"),
        col(&cc, "ZANSWERED", "c"),
        col(&cc, "ZCALLTYPE", "c"),
        col(&cc, "ZSERVICE_PROVIDER", "c"),
    );
    let mut st = db.prepare(&sql).map_err(e)?;
    let rows = st
        .query_map([], |r| {
            let number = text(r.get(3)?).unwrap_or_default();
            let out = r.get::<_, Option<i64>>(5)?.unwrap_or(0) != 0;
            let answered = r.get::<_, Option<i64>>(6)?.unwrap_or(0) != 0;
            let duration = real(r.get(2)?).unwrap_or(0.0);
            let name = text(r.get(4)?)
                .or_else(|| book.get(&crate::backupdata::handle_key(&number)).cloned())
                .unwrap_or_default();
            Ok(Call {
                id: r.get(0)?,
                date: apple_ms(real(r.get(1)?)),
                duration,
                name,
                direction: if out {
                    "Outgoing"
                } else if answered || duration > 0.0 {
                    "Incoming"
                } else {
                    "Missed"
                }
                .into(),
                kind: call_kind(
                    &text(r.get(8)?).unwrap_or_default(),
                    r.get::<_, Option<i64>>(7)?.unwrap_or(1),
                ),
                number,
            })
        })
        .map_err(e)?;
    Ok(rows.filter_map(Result::ok).collect())
}

pub fn calls_csv(calls: &[&Call]) -> String {
    let mut o = String::from("\u{feff}");
    csv_row(&["Date", "Name", "Number", "Direction", "Type", "Duration"], &mut o);
    for c in calls {
        csv_row(
            &[
                &stamp(c.date),
                &c.name,
                &c.number,
                &c.direction,
                &c.kind,
                &duration_text(c.duration),
            ],
            &mut o,
        );
    }
    o
}

// ---------- Voicemail and Voice Memos ----------

/// A voicemail or a voice memo: details plus where its audio is in the backup.
#[derive(Serialize, Clone, Debug)]
pub struct Recording {
    pub id: i64,
    pub date: i64,
    pub duration: f64,
    pub title: String,
    /// Voicemail: the caller's number.
    pub number: String,
    /// Voicemail in the trash, or a memo in Recently Deleted.
    pub deleted: bool,
    pub domain: String,
    /// Empty when the audio is not in the backup.
    pub path: String,
    pub size: u64,
}

pub fn has_voicemail(s: &Session) -> bool {
    s.has_file(HOME, VOICEMAIL_DB)
}

pub fn voicemail(s: &Session, book: &HashMap<String, String>) -> Result<Vec<Recording>, String> {
    let db = s.open_db(HOME, VOICEMAIL_DB)?;
    let db = db.lock().unwrap();
    let e = |e: rusqlite::Error| format!("Could not read voicemail: {e}");
    let vc = columns(&db, "voicemail");
    let sql = format!(
        "SELECT v.ROWID, {}, {}, {}, {}, {} FROM voicemail v ORDER BY v.date DESC",
        col(&vc, "date", "v"),
        col(&vc, "duration", "v"),
        col(&vc, "sender", "v"),
        col(&vc, "callback_num", "v"),
        col(&vc, "trashed_date", "v"),
    );
    let mut st = db.prepare(&sql).map_err(e)?;
    let rows: Vec<(i64, i64, f64, String, i64)> = st
        .query_map([], |r| {
            let sender = text(r.get(3)?).or(text(r.get(4)?)).unwrap_or_default();
            Ok((
                r.get(0)?,
                // Voicemail dates are seconds since 1970.
                r.get::<_, Option<i64>>(1)?.unwrap_or(0) * 1000,
                real(r.get(2)?).unwrap_or(0.0),
                sender,
                r.get::<_, Option<i64>>(5)?.unwrap_or(0),
            ))
        })
        .map_err(e)?
        .filter_map(Result::ok)
        .collect();
    Ok(rows
        .into_iter()
        .map(|(id, date, duration, number, trashed)| {
            let path = ["amr", "m4a"]
                .iter()
                .map(|x| format!("Library/Voicemail/{id}.{x}"))
                .find(|p| s.has_file(HOME, p))
                .unwrap_or_default();
            let size = if path.is_empty() { 0 } else { s.file_size(HOME, &path).unwrap_or(0) };
            let title = if number.is_empty() {
                "Unknown".into()
            } else {
                name_for(book, &number)
            };
            Recording {
                id,
                date,
                duration,
                title,
                number,
                deleted: trashed != 0,
                domain: HOME.into(),
                path,
                size,
            }
        })
        .collect())
}

/// The Voice Memos database: newer CloudRecordings.db first, then the old Recordings.db.
fn memo_db(s: &Session) -> Option<(String, String)> {
    let mut found = s.find("Recordings/CloudRecordings.db");
    if found.is_empty() {
        found = s.find("Recordings/Recordings.db");
    }
    found.into_iter().next()
}

pub fn has_memos(s: &Session) -> bool {
    memo_db(s).is_some()
}

pub fn memos(s: &Session) -> Result<Vec<Recording>, String> {
    let (domain, path) = memo_db(s).ok_or("This backup has no voice memos.")?;
    let dir = path.rsplit_once('/').map(|(d, _)| d.to_string()).unwrap_or_default();
    let db = s.open_db(&domain, &path)?;
    let db = db.lock().unwrap();
    let e = |e: rusqlite::Error| format!("Could not read voice memos: {e}");
    let table = if columns(&db, "ZCLOUDRECORDING").is_empty() { "ZRECORDING" } else { "ZCLOUDRECORDING" };
    let rc = columns(&db, table);
    let sql = format!(
        "SELECT r.Z_PK, {}, {}, {}, {}, {}, {} FROM {table} r ORDER BY r.ZDATE DESC",
        col(&rc, "ZDATE", "r"),
        col(&rc, "ZDURATION", "r"),
        col(&rc, "ZENCRYPTEDTITLE", "r"),
        col(&rc, "ZCUSTOMLABEL", "r"),
        col(&rc, "ZPATH", "r"),
        col(&rc, "ZEVICTIONDATE", "r"),
    );
    let mut st = db.prepare(&sql).map_err(e)?;
    let rows = st
        .query_map([], |r| {
            Ok((
                r.get::<_, i64>(0)?,
                apple_ms(real(r.get(1)?)),
                real(r.get(2)?).unwrap_or(0.0),
                text(r.get(3)?).or(text(r.get(4)?)),
                text(r.get(5)?).unwrap_or_default(),
                real(r.get(6)?).unwrap_or(0.0),
            ))
        })
        .map_err(e)?
        .filter_map(Result::ok)
        .collect::<Vec<_>>();
    Ok(rows
        .into_iter()
        .map(|(id, date, duration, title, file, evicted)| {
            // ZPATH is a file name (newer iOS) or a full path on the device (older).
            let name = file.rsplit('/').next().unwrap_or("").to_string();
            let rel = if name.is_empty() {
                String::new()
            } else if dir.is_empty() {
                name.clone()
            } else {
                format!("{dir}/{name}")
            };
            let has = !rel.is_empty() && s.has_file(&domain, &rel);
            let title = title.unwrap_or_else(|| {
                name.rsplit_once('.').map(|(a, _)| a.to_string()).unwrap_or_else(|| "New Recording".into())
            });
            Recording {
                id,
                date,
                duration,
                title,
                number: String::new(),
                deleted: evicted != 0.0,
                domain: domain.clone(),
                size: if has { s.file_size(&domain, &rel).unwrap_or(0) } else { 0 },
                path: if has { rel } else { String::new() },
            }
        })
        .collect())
}

pub fn recordings_csv(items: &[&Recording], voicemail: bool, files: &HashMap<i64, String>) -> String {
    let mut o = String::from("\u{feff}");
    if voicemail {
        csv_row(&["Date", "From", "Number", "Duration", "Deleted", "Audio file"], &mut o);
    } else {
        csv_row(&["Date", "Title", "Duration", "Recently deleted", "Audio file"], &mut o);
    }
    for r in items {
        let file = files.get(&r.id).cloned().unwrap_or_default();
        let del = if r.deleted { "Yes" } else { "No" };
        if voicemail {
            csv_row(&[&stamp(r.date), &r.title, &r.number, &duration_text(r.duration), del, &file], &mut o);
        } else {
            csv_row(&[&stamp(r.date), &r.title, &duration_text(r.duration), del, &file], &mut o);
        }
    }
    o
}

/// Copies the audio of the given recordings into a new folder in `dest`, named by date and
/// title, with a CSV list beside them. Returns (saved, missing, folder).
pub fn export_recordings(
    s: &Session,
    items: &[&Recording],
    voicemail: bool,
    dest: &Path,
    cancel: &CancellationToken,
    progress: &dyn Fn(u64, u64, &str),
) -> Result<(u64, u64, PathBuf), String> {
    let label = if voicemail { "Voicemail" } else { "Voice Memos" };
    let root = unique_local(dest, &safe_name(&format!("{label} - {}", s.device_name)));
    make_dir(&root)?;
    let total: u64 = items.iter().map(|r| r.size).sum();
    let (mut done, mut saved, mut missing) = (0u64, 0u64, 0u64);
    let mut files = HashMap::new();
    for r in items {
        if cancel.is_cancelled() {
            return Err(CANCELLED.into());
        }
        progress(done, total, &r.title);
        if r.path.is_empty() {
            missing += 1;
            continue;
        }
        let ext = r.path.rsplit_once('.').map(|(_, x)| x).unwrap_or("m4a");
        let when = local(r.date).map(|d| d.format("%Y-%m-%d %H.%M").to_string()).unwrap_or_default();
        let target = unique_local(&root, &safe_name(&format!("{when} {}.{ext}", r.title)));
        s.copy_file(&r.domain, &r.path, &target, cancel)?;
        files.insert(r.id, target.file_name().unwrap().to_string_lossy().to_string());
        saved += 1;
        done += r.size;
    }
    write_file(&root.join(format!("{label}.csv")), recordings_csv(items, voicemail, &files))?;
    progress(total, total, "");
    Ok((saved, missing, root))
}

// ---------- Safari ----------

#[derive(Serialize, Clone, Debug)]
pub struct Visit {
    pub id: i64,
    pub date: i64,
    pub title: String,
    pub url: String,
}

#[derive(Serialize, Clone, Debug)]
pub struct Bookmark {
    pub id: i64,
    pub title: String,
    pub url: String,
    /// The folder path, such as "Favourites / News".
    pub folder: String,
}

#[derive(Serialize, Clone, Debug, Default)]
pub struct Safari {
    pub history: Vec<Visit>,
    pub bookmarks: Vec<Bookmark>,
    pub reading_list: Vec<Bookmark>,
}

/// A Safari database: the Safari app's own domain first (newer iOS), then HomeDomain.
fn safari_db(s: &Session, name: &str) -> Option<(String, String)> {
    let path = format!("Library/Safari/{name}");
    [SAFARI_APP, HOME]
        .iter()
        .find(|d| s.has_file(d, &path))
        .map(|d| (d.to_string(), path.clone()))
}

pub fn has_safari(s: &Session) -> bool {
    safari_db(s, "History.db").is_some() || safari_db(s, "Bookmarks.db").is_some()
}

fn history(db: &Connection) -> Result<Vec<Visit>, String> {
    let e = |e: rusqlite::Error| format!("Could not read Safari history: {e}");
    let vc = columns(db, "history_visits");
    let mut st = db
        .prepare(&format!(
            "SELECT v.id, v.visit_time, {}, i.url FROM history_visits v JOIN history_items i ON i.id = v.history_item ORDER BY v.visit_time DESC",
            col(&vc, "title", "v")
        ))
        .map_err(e)?;
    let rows = st
        .query_map([], |r| {
            Ok(Visit {
                id: r.get(0)?,
                date: apple_ms(real(r.get(1)?)),
                title: text(r.get(2)?).unwrap_or_default(),
                url: text(r.get(3)?).unwrap_or_default(),
            })
        })
        .map_err(e)?;
    Ok(rows.filter_map(Result::ok).collect())
}

fn bookmarks(db: &Connection) -> Result<(Vec<Bookmark>, Vec<Bookmark>), String> {
    let e = |e: rusqlite::Error| format!("Could not read Safari bookmarks: {e}");
    let bc = columns(db, "bookmarks");
    let mut st = db
        .prepare(&format!(
            "SELECT b.id, b.parent, b.type, {}, {}, {} FROM bookmarks b ORDER BY b.parent, {}",
            col(&bc, "title", "b"),
            col(&bc, "url", "b"),
            col(&bc, "deleted", "b"),
            if bc.iter().any(|c| c == "order_index") { "b.order_index" } else { "b.id" },
        ))
        .map_err(e)?;
    let rows: Vec<(i64, Option<i64>, i64, String, String, bool)> = st
        .query_map([], |r| {
            Ok((
                r.get(0)?,
                r.get(1)?,
                r.get::<_, Option<i64>>(2)?.unwrap_or(0),
                text(r.get(3)?).unwrap_or_default(),
                text(r.get(4)?).unwrap_or_default(),
                r.get::<_, Option<i64>>(5)?.unwrap_or(0) != 0,
            ))
        })
        .map_err(e)?
        .filter_map(Result::ok)
        .collect();
    let folders: HashMap<i64, (Option<i64>, String)> = rows
        .iter()
        .filter(|r| r.2 == 1)
        .map(|r| (r.0, (r.1, r.3.clone())))
        .collect();
    let friendly = |t: &str| match t {
        "BookmarksBar" => "Favourites".to_string(),
        "BookmarksMenu" | "" => String::new(),
        "com.apple.ReadingList" => "Reading List".into(),
        other => other.to_string(),
    };
    // (folder path, in the Reading List)
    let path_of = |mut id: Option<i64>| -> (String, bool) {
        let mut parts = Vec::new();
        let mut reading = false;
        let mut guard = 0;
        while let Some(i) = id {
            guard += 1;
            if guard > 64 {
                break;
            }
            let Some((parent, title)) = folders.get(&i) else { break };
            if parent.is_none() {
                break; // the root folder
            }
            if title == "com.apple.ReadingList" {
                reading = true;
            }
            let f = friendly(title);
            if !f.is_empty() && f != "Reading List" {
                parts.push(f);
            }
            id = *parent;
        }
        parts.reverse();
        (parts.join(" / "), reading)
    };
    let (mut marks, mut reading) = (Vec::new(), Vec::new());
    for (id, parent, kind, title, url, deleted) in rows {
        if kind != 0 || url.is_empty() || deleted {
            continue;
        }
        let (folder, in_reading) = path_of(parent);
        let b = Bookmark {
            id,
            title: if title.is_empty() { url.clone() } else { title },
            url,
            folder,
        };
        if in_reading { reading.push(b) } else { marks.push(b) }
    }
    Ok((marks, reading))
}

pub fn safari(s: &Session) -> Result<Safari, String> {
    let mut out = Safari::default();
    if let Some((d, p)) = safari_db(s, "History.db") {
        let db = s.open_db(&d, &p)?;
        out.history = history(&db.lock().unwrap())?;
    }
    if let Some((d, p)) = safari_db(s, "Bookmarks.db") {
        let db = s.open_db(&d, &p)?;
        let (b, r) = bookmarks(&db.lock().unwrap())?;
        out.bookmarks = b;
        out.reading_list = r;
    }
    Ok(out)
}

pub fn history_csv(items: &[&Visit]) -> String {
    let mut o = String::from("\u{feff}");
    csv_row(&["Date", "Title", "URL"], &mut o);
    for v in items {
        csv_row(&[&stamp(v.date), &v.title, &v.url], &mut o);
    }
    o
}

pub fn bookmarks_csv(items: &[&Bookmark]) -> String {
    let mut o = String::from("\u{feff}");
    csv_row(&["Folder", "Title", "URL"], &mut o);
    for b in items {
        csv_row(&[&b.folder, &b.title, &b.url], &mut o);
    }
    o
}

/// A bookmarks file in the Netscape format that every browser can import.
pub fn bookmarks_html(items: &[&Bookmark], title: &str) -> String {
    let mut o = String::from(
        "<!DOCTYPE NETSCAPE-Bookmark-file-1>\n<META HTTP-EQUIV=\"Content-Type\" CONTENT=\"text/html; charset=UTF-8\">\n",
    );
    let _ = writeln!(o, "<TITLE>{0}</TITLE>\n<H1>{0}</H1>\n<DL><p>", html_escape(title));
    let mut open: Vec<String> = Vec::new();
    for b in items {
        let want: Vec<String> = if b.folder.is_empty() {
            vec![]
        } else {
            b.folder.split(" / ").map(String::from).collect()
        };
        let common = open.iter().zip(&want).take_while(|(a, b)| a == b).count();
        while open.len() > common {
            open.pop();
            let _ = writeln!(o, "{}</DL><p>", "    ".repeat(open.len() + 1));
        }
        for f in &want[common..] {
            let pad = "    ".repeat(open.len() + 1);
            let _ = writeln!(o, "{pad}<DT><H3>{}</H3>\n{pad}<DL><p>", html_escape(f));
            open.push(f.clone());
        }
        let _ = writeln!(
            o,
            "{}<DT><A HREF=\"{}\">{}</A>",
            "    ".repeat(open.len() + 1),
            html_escape(&b.url),
            html_escape(&b.title)
        );
    }
    while open.pop().is_some() {
        let _ = writeln!(o, "{}</DL><p>", "    ".repeat(open.len() + 1));
    }
    o.push_str("</DL><p>\n");
    o
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::backupdata::tests::bytes_of;

    pub const MEMO_DOMAIN: &str = "AppDomainGroup-group.com.apple.VoiceMemos.shared";

    /// 2026-12-08 09:15 UTC in seconds since 2001.
    const T: f64 = (1_796_721_300 - APPLE_EPOCH) as f64;

    pub fn calendar_db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(&format!(
            "CREATE TABLE Calendar (ROWID INTEGER PRIMARY KEY, title TEXT, color TEXT);
             CREATE TABLE Location (ROWID INTEGER PRIMARY KEY, title TEXT, address TEXT);
             CREATE TABLE CalendarItem (ROWID INTEGER PRIMARY KEY, summary TEXT, location_id INTEGER, description TEXT, start_date REAL, end_date REAL, all_day INTEGER, calendar_id INTEGER, UUID TEXT, url TEXT, entity_type INTEGER);
             CREATE TABLE Recurrence (ROWID INTEGER PRIMARY KEY, frequency INTEGER, interval INTEGER, count INTEGER, end_date REAL, owner_id INTEGER);
             INSERT INTO Calendar VALUES (1, 'Home', '#0F766E'), (2, 'Work', '#B45309'), (3, 'Empty', NULL);
             INSERT INTO Location VALUES (1, 'Leeds Station', 'New Station St, Leeds');
             INSERT INTO CalendarItem VALUES (1, 'Climbing; bring shoes, chalk', 1, 'Line one\nLine two', {t}, {t2}, 0, 1, 'uid-1', NULL, 2);
             INSERT INTO CalendarItem VALUES (2, 'Bank holiday', NULL, NULL, {day}, {day_end}, 1, 2, 'uid-2', NULL, 2);
             INSERT INTO CalendarItem VALUES (3, 'Old reminder', NULL, NULL, {t}, {t}, 0, 2, 'uid-3', NULL, 3);
             INSERT INTO Recurrence VALUES (1, 2, 2, 0, 0, 1);",
            t = T,
            t2 = T + 5400.0,
            // 2026-12-25 00:00 UTC, all day.
            day = (1_798_156_800 - APPLE_EPOCH) as f64,
            day_end = (1_798_156_800 - APPLE_EPOCH + 86_399) as f64,
        ))
        .unwrap();
        db
    }

    pub fn call_db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(&format!(
            "CREATE TABLE ZCALLRECORD (Z_PK INTEGER PRIMARY KEY, ZDATE REAL, ZDURATION REAL, ZADDRESS BLOB, ZNAME TEXT, ZORIGINATED INTEGER, ZANSWERED INTEGER, ZCALLTYPE INTEGER, ZSERVICE_PROVIDER TEXT);
             INSERT INTO ZCALLRECORD VALUES (1, {t}, 125.4, CAST('+447700900123' AS BLOB), NULL, 1, 0, 1, 'com.apple.Telephony');
             INSERT INTO ZCALLRECORD VALUES (2, {t2}, 0, '+15550100', NULL, 0, 0, 8, 'com.apple.FaceTime');
             INSERT INTO ZCALLRECORD VALUES (3, {t3}, 61, '447700900999', 'Sam', 0, 1, 1, 'net.whatsapp.WhatsApp');",
            t = T,
            t2 = T + 60.0,
            t3 = T - 60.0
        ))
        .unwrap();
        db
    }

    pub fn voicemail_db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE voicemail (ROWID INTEGER PRIMARY KEY, remote_uid INTEGER, date INTEGER, token TEXT, sender TEXT, callback_num TEXT, duration INTEGER, expiration INTEGER, trashed_date INTEGER, flags INTEGER);
             INSERT INTO voicemail VALUES (1, 1, 1796721300, '', '+447700900123', NULL, 31, 0, 0, 0);
             INSERT INTO voicemail VALUES (2, 2, 1796700000, '', NULL, '+15550100', 5, 0, 12345, 0);",
        )
        .unwrap();
        db
    }

    pub fn memo_db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(&format!(
            "CREATE TABLE ZCLOUDRECORDING (Z_PK INTEGER PRIMARY KEY, ZDATE REAL, ZDURATION REAL, ZENCRYPTEDTITLE TEXT, ZCUSTOMLABEL TEXT, ZPATH TEXT, ZEVICTIONDATE REAL);
             INSERT INTO ZCLOUDRECORDING VALUES (1, {T}, 3725, 'Band practice', NULL, '20261208 091500-A1B2.m4a', NULL);
             INSERT INTO ZCLOUDRECORDING VALUES (2, {T}, 12, NULL, NULL, '20261207 080000-C3D4.m4a', 5.0);"
        ))
        .unwrap();
        db
    }

    pub fn history_db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(&format!(
            "CREATE TABLE history_items (id INTEGER PRIMARY KEY, url TEXT, visit_count INTEGER);
             CREATE TABLE history_visits (id INTEGER PRIMARY KEY, history_item INTEGER, visit_time REAL, title TEXT);
             INSERT INTO history_items VALUES (1, 'https://example.com/', 2), (2, 'https://example.org/a?b=1', 1);
             INSERT INTO history_visits VALUES (1, 1, {T}, 'Example Domain'), (2, 2, {t2}, NULL), (3, 1, {t3}, 'Example Domain');",
            t2 = T + 10.0,
            t3 = T - 86400.0
        ))
        .unwrap();
        db
    }

    pub fn bookmarks_db() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE bookmarks (id INTEGER PRIMARY KEY, special_id INTEGER, parent INTEGER, type INTEGER, title TEXT, url TEXT, num_children INTEGER, deleted INTEGER, order_index INTEGER);
             INSERT INTO bookmarks VALUES (0, 0, NULL, 1, 'Root', NULL, 3, 0, 0);
             INSERT INTO bookmarks VALUES (1, 1, 0, 1, 'BookmarksBar', NULL, 1, 0, 0);
             INSERT INTO bookmarks VALUES (2, 0, 1, 1, 'News & <Weather>', NULL, 1, 0, 0);
             INSERT INTO bookmarks VALUES (3, 0, 2, 0, 'BBC', 'https://www.bbc.co.uk/', 0, 0, 0);
             INSERT INTO bookmarks VALUES (4, 0, 0, 0, 'Docs', 'https://docs.example.com/', 0, 0, 1);
             INSERT INTO bookmarks VALUES (5, 3, 0, 1, 'com.apple.ReadingList', NULL, 1, 0, 2);
             INSERT INTO bookmarks VALUES (6, 0, 5, 0, 'Long read', 'https://example.net/story', 0, 0, 0);
             INSERT INTO bookmarks VALUES (7, 0, 0, 0, 'Gone', 'https://gone.example/', 0, 1, 3);",
        )
        .unwrap();
        db
    }

    /// Files for the shared test backup.
    pub fn files() -> Vec<(&'static str, &'static str, Vec<u8>)> {
        vec![
            (HOME, CALENDAR_DB, bytes_of(&calendar_db())),
            (HOME, CALL_DB, bytes_of(&call_db())),
            (HOME, VOICEMAIL_DB, bytes_of(&voicemail_db())),
            (HOME, "Library/Voicemail/1.amr", b"#!AMR\nvoice".to_vec()),
            (MEMO_DOMAIN, "Recordings/CloudRecordings.db", bytes_of(&memo_db())),
            (MEMO_DOMAIN, "Recordings/20261208 091500-A1B2.m4a", b"m4a-audio".to_vec()),
            (SAFARI_APP, "Library/Safari/History.db", bytes_of(&history_db())),
            (HOME, "Library/Safari/Bookmarks.db", bytes_of(&bookmarks_db())),
        ]
    }

    #[test]
    fn reads_calendars_and_writes_ical() {
        let (_d, s) = crate::backupdata::tests::session(Some("pw"));
        assert!(has_calendars(&s));
        let c = calendars(&s).unwrap();
        let names: Vec<&str> = c.calendars.iter().map(|c| c.title.as_str()).collect();
        assert_eq!(names, ["Home", "Work"], "empty calendars are left out");
        assert_eq!(c.events.len(), 2, "reminders are left out");
        let climb = c.events.iter().find(|e| e.id == 1).unwrap();
        assert_eq!(climb.location, "Leeds Station, New Station St, Leeds");
        assert_eq!(climb.start, 1_796_721_300_000);
        assert_eq!(climb.repeats, "Every 2 weeks");
        let all: Vec<&Event> = c.events.iter().collect();
        let ics = ics(&all, "All");
        assert!(ics.contains("SUMMARY:Climbing\\; bring shoes\\, chalk\r\n"));
        assert!(ics.contains("DTSTART:20261208T091500Z\r\n"));
        assert!(ics.contains("RRULE:FREQ=WEEKLY;INTERVAL=2\r\n"));
        assert!(ics.contains("DESCRIPTION:Line one\\nLine two\r\n"));
        assert!(ics.contains("DTSTART;VALUE=DATE:20261225\r\nDTEND;VALUE=DATE:20261226\r\n"));
        assert!(ics.lines().all(|l| l.len() <= 75));
        let csv = events_csv(&all);
        assert!(csv.contains("Work,Bank holiday,2026-12-25,2026-12-25,Yes"));
        // Ranges: only the holiday is in late December, but repeating events always stay.
        let late = Range { from: Some(1_798_000_000_000), to: None };
        assert_eq!(pick_events(&c, &[2], late).len(), 1);
        assert_eq!(pick_events(&c, &[], late).len(), 2);
    }

    #[test]
    fn reads_calls() {
        let (_d, s) = crate::backupdata::tests::session(None);
        let book = crate::backupdata::name_book(&s);
        let c = calls(&s, &book).unwrap();
        assert_eq!(c.len(), 3);
        assert_eq!((c[0].direction.as_str(), c[0].kind.as_str()), ("Missed", "FaceTime Video"));
        assert_eq!(c[1].name, "Priya Shah", "names come from contacts; the blob address is read");
        assert_eq!((c[1].direction.as_str(), duration_text(c[1].duration).as_str()), ("Outgoing", "2:05"));
        assert_eq!((c[2].name.as_str(), c[2].kind.as_str()), ("Sam", "WhatsApp"));
        let all: Vec<&Call> = c.iter().collect();
        assert!(calls_csv(&all).contains(",Priya Shah,'+447700900123,Outgoing,Phone,2:05"));
    }

    #[test]
    fn reads_and_exports_recordings() {
        let (_d, s) = crate::backupdata::tests::session(Some("pw"));
        let book = crate::backupdata::name_book(&s);
        let vm = voicemail(&s, &book).unwrap();
        assert_eq!(vm.len(), 2);
        assert_eq!((vm[0].title.as_str(), vm[0].path.as_str()), ("Priya Shah", "Library/Voicemail/1.amr"));
        assert!(vm[1].deleted && vm[1].path.is_empty() && vm[1].number == "+15550100");

        let m = memos(&s).unwrap();
        assert_eq!(m[0].title, "Band practice");
        assert_eq!(duration_text(m[0].duration), "1:02:05");
        assert_eq!(m[0].size, 9);
        assert_eq!(m[1].title, "20261207 080000-C3D4");
        assert!(m[1].deleted && m[1].path.is_empty());

        let out = tempfile::tempdir().unwrap();
        let refs: Vec<&Recording> = m.iter().collect();
        let (saved, missing, root) =
            export_recordings(&s, &refs, false, out.path(), &CancellationToken::new(), &|_, _, _| {}).unwrap();
        assert_eq!((saved, missing), (1, 1));
        let names: Vec<String> = std::fs::read_dir(&root)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .collect();
        assert!(names.iter().any(|n| n.ends_with("Band practice.m4a")), "{names:?}");
        let csv = std::fs::read_to_string(root.join("Voice Memos.csv")).unwrap();
        assert!(csv.contains("Band practice,1:02:05,No,"));
    }

    #[test]
    fn reads_safari() {
        let (_d, s) = crate::backupdata::tests::session(None);
        assert!(has_safari(&s));
        let sf = safari(&s).unwrap();
        assert_eq!(sf.history.len(), 3);
        assert_eq!(sf.history[0].url, "https://example.org/a?b=1");
        assert_eq!(sf.history[1].title, "Example Domain");
        let marks: Vec<(&str, &str)> = sf.bookmarks.iter().map(|b| (b.folder.as_str(), b.title.as_str())).collect();
        assert_eq!(marks, [("", "Docs"), ("Favourites / News & <Weather>", "BBC")]);
        assert_eq!(sf.reading_list.len(), 1);
        assert_eq!(sf.reading_list[0].title, "Long read");
        let refs: Vec<&Bookmark> = sf.bookmarks.iter().collect();
        let html = bookmarks_html(&refs, "Bookmarks");
        assert!(html.contains("<DT><H3>News &amp; &lt;Weather&gt;</H3>"));
        assert!(html.contains("<A HREF=\"https://www.bbc.co.uk/\">BBC</A>"));
        assert_eq!(html.matches("<DL>").count(), html.matches("</DL>").count());
    }
}
