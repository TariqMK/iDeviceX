// Reads Reminders from an open backup and exports them as CSV or iCal (VTODO).
// iOS 13 and later keep them in Core Data stores named Data-<UUID>.sqlite under
// Container_v1/Stores in the Reminders app group (table ZREMCDREMINDER). Earlier iOS keeps
// them in Calendar.sqlitedb as calendar items of type 3. Columns are found by name, so
// differences between iOS versions leave a field empty instead of failing.

use rusqlite::Connection;
use rusqlite::types::Value as Sql;
use serde::Serialize;
use std::collections::HashMap;

use crate::backupdata::{col, columns, csv_row, fold, local, text};
use crate::backupread::Session;
use crate::records::apple_ms;

const OLD_CALENDAR: &str = "Library/Calendar/Calendar.sqlitedb";

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Reminder {
    pub id: String,
    pub title: String,
    pub notes: String,
    pub list: String,
    /// ms since 1970, 0 when none.
    pub due: i64,
    pub completed: bool,
    pub completed_at: i64,
    pub created: i64,
    /// 0 none, 1 high, 5 medium, 9 low (as iOS stores it).
    pub priority: i64,
    pub flagged: bool,
}

fn real(v: Sql) -> Option<f64> {
    match v {
        Sql::Real(r) => Some(r),
        Sql::Integer(i) => Some(i as f64),
        _ => None,
    }
}

/// The Reminders stores (iOS 13+) in this backup: (domain, path).
fn stores(s: &Session) -> Vec<(String, String)> {
    s.all_files()
        .unwrap_or_default()
        .into_iter()
        .filter(|(d, p, _)| {
            d.contains("reminders")
                && p.contains("Container_v1/Stores/")
                && p.rsplit('/').next().is_some_and(|n| n.starts_with("Data-") && n.ends_with(".sqlite"))
        })
        .map(|(d, p, _)| (d, p))
        .collect()
}

pub fn has_reminders(s: &Session) -> bool {
    !stores(s).is_empty() || (s.has_file("HomeDomain", OLD_CALENDAR) && old_count(s) > 0)
}

fn old_count(s: &Session) -> i64 {
    let Ok(db) = s.open_db("HomeDomain", OLD_CALENDAR) else { return 0 };
    let db = db.lock().unwrap();
    if !columns(&db, "CalendarItem").iter().any(|c| c == "entity_type") {
        return 0;
    }
    db.query_row("SELECT COUNT(*) FROM CalendarItem WHERE entity_type = 3", [], |r| r.get(0))
        .unwrap_or(0)
}

/// Reminders from one Core Data store.
fn from_store(db: &Connection, store: &str) -> Result<Vec<Reminder>, String> {
    let rc = columns(db, "ZREMCDREMINDER");
    if rc.is_empty() {
        return Ok(vec![]);
    }
    // The list table: the first one with a name column that the reminders point to.
    let list_table = ["ZREMCDBASELIST", "ZREMCDLIST"]
        .into_iter()
        .find(|t| columns(db, t).iter().any(|c| c == "ZNAME"));
    let mut lists: HashMap<i64, String> = HashMap::new();
    if let Some(t) = list_table
        && let Ok(mut st) = db.prepare(&format!("SELECT Z_PK, ZNAME FROM {t}"))
        && let Ok(rows) = st.query_map([], |r| Ok((r.get::<_, i64>(0)?, text(r.get(1)?))))
    {
        for (id, name) in rows.filter_map(Result::ok) {
            if let Some(n) = name {
                lists.insert(id, n);
            }
        }
    }
    let gone = if rc.iter().any(|c| c == "ZMARKEDFORDELETION") { "WHERE IFNULL(r.ZMARKEDFORDELETION, 0) = 0" } else { "" };
    let sql = format!(
        "SELECT r.Z_PK, {}, {}, {}, {}, {}, {}, {}, {}, {} FROM ZREMCDREMINDER r {gone}",
        col(&rc, "ZTITLE", "r"),
        col(&rc, "ZNOTES", "r"),
        col(&rc, "ZLIST", "r"),
        col(&rc, "ZDUEDATE", "r"),
        col(&rc, "ZCOMPLETED", "r"),
        col(&rc, "ZCOMPLETIONDATE", "r"),
        col(&rc, "ZCREATIONDATE", "r"),
        col(&rc, "ZPRIORITY", "r"),
        col(&rc, "ZFLAGGED", "r"),
    );
    let mut st = db.prepare(&sql).map_err(|e| format!("Could not read reminders: {e}"))?;
    let rows = st
        .query_map([], |r| {
            let list: Option<i64> = r.get(3)?;
            Ok(Reminder {
                id: format!("{store}#{}", r.get::<_, i64>(0)?),
                title: text(r.get(1)?).unwrap_or_else(|| "New Reminder".into()),
                notes: text(r.get(2)?).unwrap_or_default(),
                list: list.and_then(|l| lists.get(&l).cloned()).unwrap_or_else(|| "Reminders".into()),
                due: apple_ms(real(r.get(4)?)),
                completed: r.get::<_, Option<i64>>(5)?.unwrap_or(0) != 0,
                completed_at: apple_ms(real(r.get(6)?)),
                created: apple_ms(real(r.get(7)?)),
                priority: r.get::<_, Option<i64>>(8)?.unwrap_or(0),
                flagged: r.get::<_, Option<i64>>(9)?.unwrap_or(0) != 0,
            })
        })
        .map_err(|e| format!("Could not read reminders: {e}"))?;
    Ok(rows.filter_map(Result::ok).collect())
}

/// Reminders stored as calendar items (before iOS 13).
fn from_calendar(s: &Session) -> Result<Vec<Reminder>, String> {
    let db = s.open_db("HomeDomain", OLD_CALENDAR)?;
    let db = db.lock().unwrap();
    let ic = columns(&db, "CalendarItem");
    let has_cal = !columns(&db, "Calendar").is_empty();
    let sql = format!(
        "SELECT i.ROWID, {}, {}, {}, {}, {}, {} FROM CalendarItem i {} WHERE i.entity_type = 3",
        col(&ic, "summary", "i"),
        col(&ic, "description", "i"),
        if has_cal { "c.title".to_string() } else { "NULL".into() },
        col(&ic, "due_date", "i"),
        col(&ic, "completion_date", "i"),
        col(&ic, "priority", "i"),
        if has_cal { "LEFT JOIN Calendar c ON c.ROWID = i.calendar_id" } else { "" },
    );
    let mut st = db.prepare(&sql).map_err(|e| format!("Could not read reminders: {e}"))?;
    let rows = st
        .query_map([], |r| {
            let done = apple_ms(real(r.get(5)?));
            Ok(Reminder {
                id: format!("calendar#{}", r.get::<_, i64>(0)?),
                title: text(r.get(1)?).unwrap_or_else(|| "New Reminder".into()),
                notes: text(r.get(2)?).unwrap_or_default(),
                list: text(r.get(3)?).unwrap_or_else(|| "Reminders".into()),
                due: apple_ms(real(r.get(4)?)),
                completed: done > 0,
                completed_at: done,
                created: 0,
                priority: r.get::<_, Option<i64>>(6)?.unwrap_or(0),
                flagged: false,
            })
        })
        .map_err(|e| format!("Could not read reminders: {e}"))?;
    Ok(rows.filter_map(Result::ok).collect())
}

pub fn reminders(s: &Session) -> Result<Vec<Reminder>, String> {
    let mut out = Vec::new();
    for (d, p) in stores(s) {
        let db = s.open_db(&d, &p)?;
        let store = p.rsplit('/').next().unwrap_or(&p).to_string();
        out.extend(from_store(&db.lock().unwrap(), &store)?);
    }
    if out.is_empty() && s.has_file("HomeDomain", OLD_CALENDAR) {
        out = from_calendar(s)?;
    }
    // Open reminders first, then by due date (no date last), then title.
    out.sort_by(|a, b| {
        a.completed
            .cmp(&b.completed)
            .then((a.due == 0).cmp(&(b.due == 0)))
            .then(a.due.cmp(&b.due))
            .then(a.title.to_lowercase().cmp(&b.title.to_lowercase()))
    });
    Ok(out)
}

fn stamp(ms: i64) -> String {
    if ms <= 0 {
        return String::new();
    }
    local(ms).map(|d| d.format("%Y-%m-%d %H:%M").to_string()).unwrap_or_default()
}

fn priority_word(p: i64) -> &'static str {
    match p {
        1..=4 => "High",
        5 => "Medium",
        6..=9 => "Low",
        _ => "",
    }
}

pub fn csv(items: &[&Reminder]) -> String {
    let mut o = String::from("\u{feff}");
    csv_row(&["List", "Title", "Notes", "Due", "Completed", "Completed on", "Priority", "Flagged"], &mut o);
    for r in items {
        csv_row(
            &[
                &r.list,
                &r.title,
                &r.notes,
                &stamp(r.due),
                if r.completed { "Yes" } else { "No" },
                &stamp(r.completed_at),
                priority_word(r.priority),
                if r.flagged { "Yes" } else { "No" },
            ],
            &mut o,
        );
    }
    o
}

fn ics_escape(s: &str) -> String {
    s.replace('\\', "\\\\").replace(';', "\\;").replace(',', "\\,").replace("\r\n", "\\n").replace('\n', "\\n")
}

fn utc(ms: i64) -> String {
    chrono::DateTime::from_timestamp_millis(ms).map(|d| d.format("%Y%m%dT%H%M%SZ").to_string()).unwrap_or_default()
}

/// One iCalendar file of to-dos (VTODO), which calendar and task apps can import.
pub fn ics(items: &[&Reminder]) -> String {
    let mut out = String::new();
    let mut line = |l: String| fold(&l, &mut out);
    line("BEGIN:VCALENDAR".into());
    line("VERSION:2.0".into());
    line("PRODID:-//iDeviceX//Backup export//EN".into());
    let now = chrono::Utc::now().format("%Y%m%dT%H%M%SZ").to_string();
    for r in items {
        line("BEGIN:VTODO".into());
        line(format!("UID:idevicex-reminder-{}", ics_escape(&r.id)));
        line(format!("DTSTAMP:{now}"));
        line(format!("SUMMARY:{}", ics_escape(&r.title)));
        if !r.notes.is_empty() {
            line(format!("DESCRIPTION:{}", ics_escape(&r.notes)));
        }
        if r.due > 0 {
            line(format!("DUE:{}", utc(r.due)));
        }
        if r.priority > 0 {
            line(format!("PRIORITY:{}", r.priority.min(9)));
        }
        line(format!("CATEGORIES:{}", ics_escape(&r.list)));
        if r.completed {
            line("STATUS:COMPLETED".into());
            if r.completed_at > 0 {
                line(format!("COMPLETED:{}", utc(r.completed_at)));
            }
        } else {
            line("STATUS:NEEDS-ACTION".into());
        }
        line("END:VTODO".into());
    }
    line("END:VCALENDAR".into());
    out
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::backupdata::tests::bytes_of;
    use crate::backupread::tests::make_backup;

    pub const DOMAIN: &str = "AppDomainGroup-group.com.apple.reminders";
    pub const STORE: &str = "Container_v1/Stores/Data-1A2B3C4D.sqlite";

    pub fn store() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(
            "CREATE TABLE ZREMCDBASELIST (Z_PK INTEGER PRIMARY KEY, ZNAME TEXT);
             CREATE TABLE ZREMCDREMINDER (Z_PK INTEGER PRIMARY KEY, ZTITLE TEXT, ZNOTES TEXT, ZLIST INTEGER, ZDUEDATE REAL, ZCOMPLETED INTEGER, ZCOMPLETIONDATE REAL, ZCREATIONDATE REAL, ZPRIORITY INTEGER, ZFLAGGED INTEGER, ZMARKEDFORDELETION INTEGER);
             INSERT INTO ZREMCDBASELIST VALUES (1, 'Shopping'), (2, 'Work');
             INSERT INTO ZREMCDREMINDER VALUES (1, 'Buy milk, eggs', 'Semi-skimmed', 1, 818400000, 0, NULL, 818000000, 1, 1, 0);
             INSERT INTO ZREMCDREMINDER VALUES (2, 'Send report', NULL, 2, NULL, 1, 818300000, 818000000, 0, 0, 0);
             INSERT INTO ZREMCDREMINDER VALUES (3, 'Deleted one', NULL, 2, NULL, 0, NULL, 818000000, 0, 0, 1);
             INSERT INTO ZREMCDREMINDER VALUES (4, 'Book dentist', NULL, 2, NULL, 0, NULL, 818000000, 5, 0, 0);",
        )
        .unwrap();
        db
    }

    pub fn files() -> Vec<(&'static str, &'static str, Vec<u8>)> {
        vec![(DOMAIN, STORE, bytes_of(&store()))]
    }

    #[test]
    fn reads_and_exports_reminders() {
        let d = tempfile::tempdir().unwrap();
        make_backup(d.path(), &files(), Some("pw"));
        let s = Session::open(d.path(), Some("pw")).unwrap();
        assert!(has_reminders(&s));
        let r = reminders(&s).unwrap();
        let titles: Vec<&str> = r.iter().map(|x| x.title.as_str()).collect();
        assert_eq!(titles, ["Buy milk, eggs", "Book dentist", "Send report"], "open first, due first; deleted left out");
        assert_eq!((r[0].list.as_str(), r[0].flagged, r[0].priority), ("Shopping", true, 1));
        assert!(r[2].completed && r[2].completed_at > 0);
        let all: Vec<&Reminder> = r.iter().collect();
        let c = csv(&all);
        assert!(c.contains("Shopping,\"Buy milk, eggs\",Semi-skimmed,"));
        assert!(c.contains(",High,Yes"));
        let i = ics(&all);
        assert!(i.contains("SUMMARY:Buy milk\\, eggs\r\n"));
        assert!(i.contains("STATUS:COMPLETED\r\nCOMPLETED:"));
        assert!(i.contains("PRIORITY:5\r\n"));
        assert_eq!(i.matches("BEGIN:VTODO").count(), 3);
    }

    #[test]
    fn reads_reminders_from_the_old_calendar_database() {
        let d = tempfile::tempdir().unwrap();
        let cal = Connection::open_in_memory().unwrap();
        cal.execute_batch(
            "CREATE TABLE Calendar (ROWID INTEGER PRIMARY KEY, title TEXT);
             CREATE TABLE CalendarItem (ROWID INTEGER PRIMARY KEY, summary TEXT, description TEXT, calendar_id INTEGER, due_date REAL, completion_date REAL, priority INTEGER, entity_type INTEGER);
             INSERT INTO Calendar VALUES (1, 'Errands');
             INSERT INTO CalendarItem VALUES (1, 'Post parcel', NULL, 1, 818400000, NULL, 0, 3), (2, 'An event', NULL, 1, NULL, NULL, 0, 2);",
        )
        .unwrap();
        make_backup(d.path(), &[("HomeDomain", OLD_CALENDAR, bytes_of(&cal))], None);
        let s = Session::open(d.path(), None).unwrap();
        assert!(has_reminders(&s));
        let r = reminders(&s).unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!((r[0].title.as_str(), r[0].list.as_str()), ("Post parcel", "Errands"));
    }
}
