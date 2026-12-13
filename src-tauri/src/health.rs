// Reads Health data from an open backup: the measurements in healthdb_secure.sqlite, which only
// encrypted backups hold. Each kind of data is a number (samples.data_type). Only numbers
// confirmed in published forensic sources are named; any other kind is shown by its number and
// unit, never guessed. Values come from quantity_samples, in the unit the device recorded.

use rusqlite::Connection;
use rusqlite::types::Value as Sql;
use serde::Serialize;
use std::collections::BTreeMap;
use std::io::Write;
use std::path::Path;
use tokio_util::sync::CancellationToken;

use crate::backupdata::{columns, csv_row, local, text};
use crate::backupread::{Session, SharedDb};
use crate::ops::CANCELLED;
use crate::records::apple_ms;

const FILE: &str = "healthdb_secure.sqlite";

/// Named kinds: (code, name, added up per day rather than averaged).
/// Sources: kacos2000/queries healthdb_secure.sql; DFRWS 2019 "The iPhone Health App from a
/// forensic perspective"; DFIR Review "Enriching Investigations with Apple Watch Data".
const KINDS: [(i64, &str, bool); 7] = [
    (3, "Weight", false),
    (5, "Heart rate", false),
    (7, "Steps", true),
    (8, "Walking + running distance", true),
    (9, "Resting energy", true),
    (10, "Active energy", true),
    (12, "Flights climbed", true),
];

pub fn kind_name(code: i64) -> String {
    KINDS.iter().find(|k| k.0 == code).map(|k| k.1.to_string()).unwrap_or_else(|| format!("Health data type {code}"))
}

fn adds_up(code: i64) -> bool {
    KINDS.iter().any(|k| k.0 == code && k.2)
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Kind {
    pub code: i64,
    pub name: String,
    pub unit: String,
    pub count: u64,
    pub first: i64,
    pub last: i64,
    pub latest: Option<f64>,
    /// Added up per day (steps) rather than averaged (heart rate).
    pub total_per_day: bool,
}

#[derive(Serialize, Clone, Debug, PartialEq)]
pub struct Day {
    /// "2026-12-08", in local time.
    pub day: String,
    pub value: f64,
}

fn store(s: &Session) -> Option<(String, String)> {
    let mut found = s.find(FILE);
    found.sort_by_key(|(d, _)| (d != "HealthDomain") as u8);
    found.into_iter().next()
}

pub fn has_health(s: &Session) -> bool {
    store(s).is_some()
}

fn open(s: &Session) -> Result<SharedDb, String> {
    let (d, p) = store(s).ok_or("This backup has no Health data. Only encrypted backups include it.")?;
    s.open_db(&d, &p)
}

/// SQL pieces for value and unit, from the columns this iOS version has.
fn value_sql(db: &Connection) -> Result<(String, String), String> {
    let q = columns(db, "quantity_samples");
    if q.is_empty() || columns(db, "samples").is_empty() {
        return Err("This Health database is in a form iDeviceX cannot read.".into());
    }
    let has = |c: &str| q.iter().any(|x| x == c);
    let value = match (has("original_quantity"), has("quantity")) {
        (true, true) => "COALESCE(q.original_quantity, q.quantity)",
        (true, false) => "q.original_quantity",
        _ => "q.quantity",
    };
    let unit = if has("original_unit") && !columns(db, "unit_strings").is_empty() {
        "(SELECT unit_string FROM unit_strings u WHERE u.ROWID = q.original_unit)"
    } else {
        "NULL"
    };
    Ok((value.to_string(), unit.to_string()))
}

fn real(v: Sql) -> Option<f64> {
    match v {
        Sql::Real(r) => Some(r),
        Sql::Integer(i) => Some(i as f64),
        _ => None,
    }
}

pub fn kinds(s: &Session) -> Result<Vec<Kind>, String> {
    let db = open(s)?;
    let db = db.lock().unwrap();
    let (value, unit) = value_sql(&db)?;
    let e = |e: rusqlite::Error| format!("Could not read Health data: {e}");
    let mut st = db
        .prepare(
            "SELECT s.data_type, COUNT(*), MIN(s.start_date), MAX(s.start_date) FROM samples s \
             JOIN quantity_samples q ON q.data_id = s.data_id GROUP BY s.data_type",
        )
        .map_err(e)?;
    let rows: Vec<(i64, i64, Option<f64>, Option<f64>)> = st
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, real(r.get(2)?), real(r.get(3)?))))
        .map_err(e)?
        .filter_map(Result::ok)
        .collect();
    let mut latest = db
        .prepare(&format!(
            "SELECT {value}, {unit} FROM samples s JOIN quantity_samples q ON q.data_id = s.data_id \
             WHERE s.data_type = ?1 ORDER BY s.start_date DESC LIMIT 1"
        ))
        .map_err(e)?;
    let mut out: Vec<Kind> = rows
        .into_iter()
        .map(|(code, count, first, last)| {
            let (v, u) = latest
                .query_row([code], |r| Ok((real(r.get(0)?), text(r.get(1)?))))
                .unwrap_or((None, None));
            Kind {
                code,
                name: kind_name(code),
                unit: u.unwrap_or_default(),
                count: count.max(0) as u64,
                first: apple_ms(first),
                last: apple_ms(last),
                latest: v,
                total_per_day: adds_up(code),
            }
        })
        .collect();
    // Named kinds first, then by how much there is.
    out.sort_by_key(|k| (!KINDS.iter().any(|n| n.0 == k.code), std::cmp::Reverse(k.count)));
    Ok(out)
}

/// One value per day for a kind, newest last: the day's total (steps) or average (heart rate).
pub fn days(s: &Session, code: i64, limit: usize) -> Result<Vec<Day>, String> {
    let db = open(s)?;
    let db = db.lock().unwrap();
    let (value, _) = value_sql(&db)?;
    let mut st = db
        .prepare(&format!(
            "SELECT s.start_date, {value} FROM samples s JOIN quantity_samples q ON q.data_id = s.data_id WHERE s.data_type = ?1"
        ))
        .map_err(|e| format!("Could not read Health data: {e}"))?;
    let mut by_day: BTreeMap<String, (f64, u64)> = BTreeMap::new();
    let rows = st
        .query_map([code], |r| Ok((real(r.get(0)?), real(r.get(1)?))))
        .map_err(|e| format!("Could not read Health data: {e}"))?;
    for (start, v) in rows.filter_map(Result::ok) {
        let (Some(v), Some(day)) = (v, local(apple_ms(start)).map(|d| d.format("%Y-%m-%d").to_string())) else {
            continue;
        };
        let e = by_day.entry(day).or_default();
        e.0 += v;
        e.1 += 1;
    }
    let total = adds_up(code);
    let mut out: Vec<Day> = by_day
        .into_iter()
        .map(|(day, (sum, n))| Day { day, value: if total { sum } else { sum / n as f64 } })
        .collect();
    if out.len() > limit {
        out.drain(..out.len() - limit);
    }
    Ok(out)
}

/// Writes every measurement (or one kind's) to a CSV file, row by row. Returns the row count.
pub fn export_csv(
    s: &Session,
    code: Option<i64>,
    path: &Path,
    cancel: &CancellationToken,
    progress: &dyn Fn(u64, u64, &str),
) -> Result<u64, String> {
    let db = open(s)?;
    let db = db.lock().unwrap();
    let (value, unit) = value_sql(&db)?;
    let filter = if code.is_some() { "WHERE s.data_type = ?1" } else { "WHERE ?1 IS NULL OR 1" };
    let total: i64 = db
        .query_row(
            &format!("SELECT COUNT(*) FROM samples s JOIN quantity_samples q ON q.data_id = s.data_id {filter}"),
            [code],
            |r| r.get(0),
        )
        .unwrap_or(0);
    let mut st = db
        .prepare(&format!(
            "SELECT s.data_type, s.start_date, s.end_date, {value}, {unit} FROM samples s \
             JOIN quantity_samples q ON q.data_id = s.data_id {filter} ORDER BY s.start_date"
        ))
        .map_err(|e| format!("Could not read Health data: {e}"))?;
    let tmp = path.with_extension("idevicex-part");
    let f = std::fs::File::create(&tmp).map_err(|e| format!("Could not write {}: {e}", tmp.display()))?;
    let mut w = std::io::BufWriter::new(f);
    let werr = |e: std::io::Error| format!("Could not write {}: {e}", tmp.display());
    let mut head = String::from("\u{feff}");
    csv_row(&["Type", "Start", "End", "Value", "Unit"], &mut head);
    w.write_all(head.as_bytes()).map_err(werr)?;
    let stamp = |v: Option<f64>| local(apple_ms(v)).map(|d| d.format("%Y-%m-%d %H:%M:%S").to_string()).unwrap_or_default();
    let mut rows = st.query([code]).map_err(|e| format!("Could not read Health data: {e}"))?;
    let mut n = 0u64;
    let mut line = String::new();
    while let Some(r) = rows.next().map_err(|e| format!("Could not read Health data: {e}"))? {
        if n.is_multiple_of(5000) {
            if cancel.is_cancelled() {
                drop(w);
                let _ = std::fs::remove_file(&tmp);
                return Err(CANCELLED.into());
            }
            progress(n, total.max(0) as u64, "Writing Health data…");
        }
        let code: i64 = r.get(0).unwrap_or(0);
        let v = real(r.get(3).unwrap_or(Sql::Null)).map(|v| v.to_string()).unwrap_or_default();
        line.clear();
        csv_row(
            &[
                &kind_name(code),
                &stamp(real(r.get(1).unwrap_or(Sql::Null))),
                &stamp(real(r.get(2).unwrap_or(Sql::Null))),
                &v,
                &text(r.get(4).unwrap_or(Sql::Null)).unwrap_or_default(),
            ],
            &mut line,
        );
        w.write_all(line.as_bytes()).map_err(werr)?;
        n += 1;
    }
    w.flush().map_err(werr)?;
    drop(w);
    std::fs::rename(&tmp, path).map_err(|e| format!("Could not save {}: {e}", path.display()))?;
    progress(n, n, "");
    Ok(n)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::backupdata::tests::bytes_of;
    use crate::backupread::tests::make_backup;

    /// 2026-12-08 09:15 UTC in seconds since 2001.
    const T: f64 = (1_796_721_300 - crate::backupdata::APPLE_EPOCH) as f64;

    pub fn healthdb() -> Connection {
        let db = Connection::open_in_memory().unwrap();
        db.execute_batch(&format!(
            "CREATE TABLE samples (data_id INTEGER PRIMARY KEY, start_date REAL, end_date REAL, data_type INTEGER);
             CREATE TABLE quantity_samples (data_id INTEGER PRIMARY KEY, quantity REAL, original_quantity REAL, original_unit INTEGER);
             CREATE TABLE unit_strings (ROWID INTEGER PRIMARY KEY, unit_string TEXT);
             INSERT INTO unit_strings VALUES (1, 'count'), (2, 'count/min'), (3, 'kg'), (4, 'mL');
             INSERT INTO samples VALUES (1, {T}, {T}, 7), (2, {t2}, {t2}, 7), (3, {t3}, {t3}, 7);
             INSERT INTO quantity_samples VALUES (1, 1200, 1200, 1), (2, 800, 800, 1), (3, 500, 500, 1);
             INSERT INTO samples VALUES (4, {T}, {T}, 5), (5, {t2}, {t2}, 5);
             INSERT INTO quantity_samples VALUES (4, 1.2, 72, 2), (5, 1.0, 60, 2);
             INSERT INTO samples VALUES (6, {T}, {T}, 3);
             INSERT INTO quantity_samples VALUES (6, 70.5, 70.5, 3);
             INSERT INTO samples VALUES (7, {T}, {T}, 999);
             INSERT INTO quantity_samples VALUES (7, 0.25, 250, 4);
             INSERT INTO samples VALUES (8, {T}, {T}, 79);",
            t2 = T + 600.0,
            t3 = T - 86400.0,
        ))
        .unwrap();
        db
    }

    pub fn files() -> Vec<(&'static str, &'static str, Vec<u8>)> {
        vec![("HealthDomain", "Health/healthdb_secure.sqlite", bytes_of(&healthdb()))]
    }

    #[test]
    fn reads_health_kinds_days_and_csv() {
        let d = tempfile::tempdir().unwrap();
        make_backup(d.path(), &files(), Some("pw"));
        let s = Session::open(d.path(), Some("pw")).unwrap();
        assert!(has_health(&s));
        let k = kinds(&s).unwrap();
        let names: Vec<&str> = k.iter().map(|x| x.name.as_str()).collect();
        assert_eq!(names, ["Steps", "Heart rate", "Weight", "Health data type 999"], "a workout without a value is not a measurement");
        assert_eq!((k[0].count, k[1].latest, k[1].unit.as_str()), (3, Some(60.0), "count/min"));
        assert_eq!(k[3].unit, "mL", "an unknown kind keeps its unit, so it can still be told apart");

        let steps = days(&s, 7, 30).unwrap();
        assert_eq!(steps.len(), 2);
        assert_eq!(steps[1].value, 2000.0, "steps add up per day");
        let hr = days(&s, 5, 30).unwrap();
        assert_eq!(hr[0].value, 66.0, "heart rate is averaged");

        let out = tempfile::tempdir().unwrap();
        let p = out.path().join("Health.csv");
        let n = export_csv(&s, None, &p, &CancellationToken::new(), &|_, _, _| {}).unwrap();
        assert_eq!(n, 7);
        let csv = std::fs::read_to_string(&p).unwrap();
        assert!(csv.contains("Heart rate,") && csv.contains(",72,count/min"));
        let only = export_csv(&s, Some(3), &out.path().join("w.csv"), &CancellationToken::new(), &|_, _, _| {}).unwrap();
        assert_eq!(only, 1);
    }

    #[test]
    fn a_plain_backup_has_no_health_data() {
        let d = tempfile::tempdir().unwrap();
        make_backup(d.path(), &[("HomeDomain", "Library/x", b"x".to_vec())], None);
        let s = Session::open(d.path(), None).unwrap();
        assert!(!has_health(&s));
        assert!(kinds(&s).unwrap_err().contains("Only encrypted backups"));
    }
}
