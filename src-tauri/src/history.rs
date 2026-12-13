// Battery health over time: each time a device's Overview is read, its battery health, charge
// cycles and capacity are saved in battery-history.json in the data folder, one entry per
// device per day (a later reading the same day replaces the earlier one). Stays on this computer.
// A file that cannot be read is kept beside the original, and a new history starts.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::Path;
use std::sync::Mutex;

const FILE: &str = "battery-history.json";
/// Only one writer at a time, so two devices read at once cannot lose an entry.
static LOCK: Mutex<()> = Mutex::new(());

#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
pub struct Entry {
    /// "2026-12-13", local date.
    pub day: String,
    pub health_percent: Option<u64>,
    pub cycle_count: Option<u64>,
    pub full_capacity: Option<u64>,
    pub design_capacity: Option<u64>,
}

type History = BTreeMap<String, Vec<Entry>>;

fn load(data: &Path) -> History {
    let path = data.join(FILE);
    let Ok(bytes) = std::fs::read(&path) else { return History::new() };
    let text = String::from_utf8_lossy(&bytes);
    match serde_json::from_str(text.trim_start_matches('\u{feff}')) {
        Ok(h) => h,
        Err(e) => {
            let stamp = chrono::Local::now().format("%Y-%m-%d-%H%M%S");
            let copy = data.join(format!("battery-history.broken-{stamp}.json"));
            let kept = std::fs::rename(&path, &copy).is_ok();
            log::warn!(
                "The battery history could not be read ({e}). {} A new history starts.",
                if kept { format!("It was kept as {}.", copy.display()) } else { "It could not be kept.".into() }
            );
            History::new()
        }
    }
}

/// Saves today's reading for a device. Readings without battery health are not saved.
pub fn record(data: &Path, udid: &str, b: &crate::device::Battery) {
    if b.health_percent.is_none() && b.full_capacity.is_none() {
        return;
    }
    let _guard = LOCK.lock().unwrap();
    let mut h = load(data);
    let day = chrono::Local::now().format("%Y-%m-%d").to_string();
    let e = Entry {
        day: day.clone(),
        health_percent: b.health_percent,
        cycle_count: b.cycle_count,
        full_capacity: b.full_capacity,
        design_capacity: b.design_capacity,
    };
    let list = h.entry(udid.to_uppercase()).or_default();
    match list.last_mut() {
        Some(last) if last.day == day => *last = e,
        _ => list.push(e),
    }
    let tmp = data.join(format!("{FILE}.tmp"));
    let ok = serde_json::to_vec_pretty(&h)
        .map_err(|e| e.to_string())
        .and_then(|b| std::fs::write(&tmp, b).map_err(|e| e.to_string()))
        .and_then(|_| std::fs::rename(&tmp, data.join(FILE)).map_err(|e| e.to_string()));
    if let Err(e) = ok {
        log::warn!("Could not save the battery history: {e}");
    }
}

pub fn read(data: &Path, udid: &str) -> Vec<Entry> {
    let _guard = LOCK.lock().unwrap();
    load(data).remove(&udid.to_uppercase()).unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::device::Battery;

    fn battery(h: u64) -> Battery {
        Battery { health_percent: Some(h), cycle_count: Some(300), full_capacity: Some(2900), design_capacity: Some(3200), ..Default::default() }
    }

    #[test]
    fn keeps_one_reading_per_device_per_day() {
        let d = tempfile::tempdir().unwrap();
        record(d.path(), "abc", &battery(92));
        record(d.path(), "ABC", &battery(91));
        record(d.path(), "other", &battery(80));
        record(d.path(), "abc", &Battery::default()); // no health: not saved
        let h = read(d.path(), "abc");
        assert_eq!(h.len(), 1);
        assert_eq!(h[0].health_percent, Some(91), "a later reading the same day replaces the earlier one");
        assert_eq!(read(d.path(), "other").len(), 1);
        assert!(read(d.path(), "nobody").is_empty());
    }

    #[test]
    fn a_broken_file_is_kept_and_a_new_history_starts() {
        let d = tempfile::tempdir().unwrap();
        std::fs::write(d.path().join(FILE), b"{ not json").unwrap();
        record(d.path(), "abc", &battery(90));
        assert_eq!(read(d.path(), "abc").len(), 1);
        let kept: Vec<String> = std::fs::read_dir(d.path())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().to_string())
            .filter(|n| n.starts_with("battery-history.broken-"))
            .collect();
        assert_eq!(kept.len(), 1);
        assert_eq!(std::fs::read(d.path().join(&kept[0])).unwrap(), b"{ not json");
    }
}
