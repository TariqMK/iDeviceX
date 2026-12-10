// The log file, iDeviceX.log in the data folder: one file, always on, that drops its oldest lines.
// It records what the app does and any errors, with the home folder shown as "~". It never leaves the computer.

use std::fs::{File, OpenOptions};
use std::io::Write;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};

pub const FILE_NAME: &str = "iDeviceX.log";
const MAX_BYTES: u64 = 1_000_000;
const KEEP_BYTES: usize = 500_000;
const MARKER: &str = "--- older entries removed ---\n";
const SEPARATOR: &str = "==========";
const ENDED: &str = "Session ended";
/// Areas named by hand rather than by module path.
const OWN_AREAS: &[&str] = &["start", "panic", "ui", "update", "menu"];

struct FileLog {
    path: PathBuf,
    file: Mutex<Option<File>>,
    home: Option<String>,
}

static LOGGER: OnceLock<FileLog> = OnceLock::new();

pub fn path(data: &Path) -> PathBuf {
    data.join(FILE_NAME)
}

/// Starts the log: trims the file, warns if the last session didn't end, writes the header
/// and catches panics. If the file can't be written, the app carries on without a log.
pub fn start(data: &Path, header: Vec<String>) {
    let path = path(data);
    let _ = trim(&path, MAX_BYTES, KEEP_BYTES);
    let crashed = !previous_ended(&path);
    let file = open(&path);
    let home = home_dir();
    if LOGGER
        .set(FileLog {
            path,
            file: Mutex::new(file),
            home,
        })
        .is_err()
    {
        return;
    }
    let _ = log::set_logger(LOGGER.get().unwrap());
    log::set_max_level(log::LevelFilter::Info);
    raw(&format!("{SEPARATOR} iDeviceX {SEPARATOR}"));
    for line in header {
        log::info!(target: "start", "{line}");
    }
    if crashed {
        log::warn!(target: "start", "The previous session did not close normally (a crash or a force quit)");
    }
    let default_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        let thread = std::thread::current();
        let name = thread.name().unwrap_or("unnamed");
        let backtrace = std::backtrace::Backtrace::force_capture();
        log::error!(target: "panic", "Unhandled error on thread {name}: {info}\n{backtrace}");
        default_hook(info);
    }));
}

/// Writes the last line of a session that closed normally.
pub fn end() {
    log::info!(target: "start", "{ENDED}");
    log::logger().flush();
}

fn open(path: &Path) -> Option<File> {
    OpenOptions::new().create(true).append(true).open(path).ok()
}

/// Writes a line with no time or level (the session separator).
fn raw(line: &str) {
    if let Some(l) = LOGGER.get()
        && let Some(f) = l.file.lock().unwrap().as_mut()
    {
        let _ = writeln!(f, "{line}");
    }
}

impl log::Log for FileLog {
    fn enabled(&self, meta: &log::Metadata) -> bool {
        // Our own code at Info; libraries only when something goes wrong.
        let t = meta.target();
        meta.level() <= log::Level::Warn || t.starts_with("idevicex") || OWN_AREAS.contains(&t)
    }

    fn log(&self, record: &log::Record) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let text = format_line(
            &chrono::Local::now().format("%Y-%m-%d %H:%M:%S%.3f %:z").to_string(),
            record.level(),
            record.target(),
            &record.args().to_string(),
        );
        let text = match &self.home {
            Some(h) => scrub(&text, h, cfg!(windows)),
            None => text,
        };
        let mut file = self.file.lock().unwrap();
        let Some(f) = file.as_mut() else { return };
        if writeln!(f, "{text}").is_err() {
            return;
        }
        if f.metadata().map(|m| m.len() > MAX_BYTES).unwrap_or(false) {
            *file = None;
            let _ = trim(&self.path, MAX_BYTES, KEEP_BYTES);
            *file = open(&self.path);
        }
    }

    fn flush(&self) {
        if let Some(f) = self.file.lock().unwrap().as_mut() {
            let _ = f.flush();
        }
    }
}

/// One entry: "2026-11-18 14:03:22.481 +00:00 INFO    [export] Export finished".
pub fn format_line(time: &str, level: log::Level, target: &str, message: &str) -> String {
    let area = target.strip_prefix("idevicex_lib::").unwrap_or(target);
    let area = area.strip_prefix("idevicex_lib").unwrap_or(area);
    let area = if area.is_empty() { "app" } else { area };
    let level = match level {
        log::Level::Error => "ERROR",
        log::Level::Warn => "WARNING",
        _ => "INFO",
    };
    format!("{time} {level:<7} [{area}] {message}")
}

/// Keeps about `keep` bytes of the newest lines once the file is past `max`, cut at a line start.
/// Returns true if it trimmed.
pub fn trim(path: &Path, max: u64, keep: usize) -> std::io::Result<bool> {
    if std::fs::metadata(path)?.len() <= max {
        return Ok(false);
    }
    let data = std::fs::read(path)?;
    let mut tail = &data[data.len().saturating_sub(keep)..];
    if let Some(nl) = tail.iter().position(|&b| b == b'\n') {
        tail = &tail[nl + 1..];
    }
    let mut out = Vec::with_capacity(MARKER.len() + tail.len());
    out.extend_from_slice(MARKER.as_bytes());
    out.extend_from_slice(tail);
    std::fs::write(path, out)?;
    Ok(true)
}

/// True when the last session in the file wrote "Session ended", or there is no earlier session.
pub fn previous_ended(path: &Path) -> bool {
    let Ok(data) = std::fs::read(path) else {
        return true;
    };
    let text = String::from_utf8_lossy(&data);
    let Some(start) = text.rfind(SEPARATOR) else {
        return true;
    };
    text[start..]
        .lines()
        .rev()
        .find(|l| !l.trim().is_empty())
        .is_some_and(|l| l.ends_with(ENDED))
}

/// Shows the home folder as "~". On Windows it matches either slash, in any case.
pub fn scrub(text: &str, home: &str, windows: bool) -> String {
    let home = home.trim_end_matches(['/', '\\']);
    if home.len() < 2 {
        return text.to_string();
    }
    if !windows {
        return text.replace(home, "~");
    }
    let norm = |s: &str| s.replace('\\', "/").to_lowercase();
    let want = norm(home);
    // Lower-casing and slash changes keep byte positions for ASCII, so search a normalised copy.
    let hay = norm(text);
    if hay.len() != text.len() {
        return text.to_string();
    }
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while let Some(pos) = hay[i..].find(&want) {
        let at = i + pos;
        out.push_str(&text[i..at]);
        out.push('~');
        i = at + want.len();
    }
    out.push_str(&text[i..]);
    out
}

fn home_dir() -> Option<String> {
    let var = if cfg!(windows) { "USERPROFILE" } else { "HOME" };
    std::env::var(var).ok().filter(|h| h.len() > 1)
}

/// "release", "development" or "branch build", from the version.
pub fn build_kind(version: &str) -> &'static str {
    if version.ends_with("-dev") {
        "development"
    } else if version.contains('-') {
        "branch build"
    } else {
        "release"
    }
}

/// The OS name and version, for example "macOS 26.1", "Windows 11 (10.0.26100)" or "Ubuntu 24.04.1 LTS".
pub fn os_version() -> String {
    static CACHE: OnceLock<String> = OnceLock::new();
    CACHE.get_or_init(read_os_version).clone()
}

#[cfg(target_os = "macos")]
fn read_os_version() -> String {
    let v = std::process::Command::new("/usr/bin/sw_vers")
        .arg("-productVersion")
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).trim().to_string())
        .unwrap_or_default();
    if v.is_empty() { "macOS".into() } else { format!("macOS {v}") }
}

#[cfg(target_os = "windows")]
fn read_os_version() -> String {
    use std::os::windows::process::CommandExt;
    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let out = std::process::Command::new("cmd")
        .args(["/c", "ver"])
        .creation_flags(CREATE_NO_WINDOW)
        .output()
        .ok()
        .map(|o| String::from_utf8_lossy(&o.stdout).to_string())
        .unwrap_or_default();
    windows_name(&out)
}

/// Turns the output of "ver" into "Windows 11 (10.0.26100)". Builds from 22000 are Windows 11.
#[cfg_attr(not(windows), allow(dead_code))]
pub fn windows_name(ver: &str) -> String {
    let number: String = ver
        .split(|c: char| !(c.is_ascii_digit() || c == '.'))
        .find(|p| p.matches('.').count() >= 2)
        .unwrap_or("")
        .to_string();
    let build: u32 = number.split('.').nth(2).and_then(|b| b.parse().ok()).unwrap_or(0);
    let major = number.split('.').next().unwrap_or("");
    let short: String = number.split('.').take(3).collect::<Vec<_>>().join(".");
    match (major, build) {
        ("", _) => "Windows".into(),
        ("10", b) if b >= 22000 => format!("Windows 11 ({short})"),
        ("10", _) => format!("Windows 10 ({short})"),
        _ => format!("Windows ({short})"),
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
fn read_os_version() -> String {
    std::fs::read_to_string("/etc/os-release")
        .ok()
        .and_then(|t| {
            t.lines()
                .find_map(|l| l.strip_prefix("PRETTY_NAME="))
                .map(|v| v.trim_matches('"').to_string())
        })
        .unwrap_or_else(|| "Linux".into())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn trims_to_whole_lines_with_marker() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("t.log");
        let body: String = (0..200).map(|i| format!("line {i:04}\n")).collect();
        std::fs::write(&p, &body).unwrap();
        assert!(!trim(&p, 10_000, 500).unwrap());
        assert!(trim(&p, 1000, 500).unwrap());
        let after = std::fs::read_to_string(&p).unwrap();
        assert!(after.starts_with(MARKER));
        assert!(after.ends_with("line 0199\n"));
        let first = after.lines().nth(1).unwrap();
        assert!(first.starts_with("line ") && first.len() == 9, "cut mid-line: {first}");
        assert!(after.len() <= 500 + MARKER.len());
        // Still works as a log after the trim.
        let mut f = open(&p).unwrap();
        writeln!(f, "next").unwrap();
        assert!(std::fs::read_to_string(&p).unwrap().ends_with("next\n"));
    }

    #[test]
    fn home_becomes_tilde() {
        let t = "Opened /Users/alex/Backups/x\n  at /Users/alex/src/main.rs:4";
        assert_eq!(scrub(t, "/Users/alex", false), "Opened ~/Backups/x\n  at ~/src/main.rs:4");
        let w = r"Saved C:\Users\Alex\Pictures and c:/users/alex/Desktop";
        assert_eq!(scrub(w, r"C:\Users\Alex", true), r"Saved ~\Pictures and ~/Desktop");
        assert_eq!(scrub("nothing here", "/", false), "nothing here");
    }

    #[test]
    fn line_format() {
        let l = format_line("2026-11-18 14:03:22.481 +00:00", log::Level::Warn, "idevicex_lib::backup", "Slow");
        assert_eq!(l, "2026-11-18 14:03:22.481 +00:00 WARNING [backup] Slow");
        let l = format_line("t", log::Level::Info, "ui", "Ready");
        assert_eq!(l, "t INFO    [ui] Ready");
    }

    #[test]
    fn notices_a_session_that_did_not_end() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("t.log");
        assert!(previous_ended(&p));
        std::fs::write(&p, format!("{SEPARATOR} iDeviceX {SEPARATOR}\nx INFO [start] {ENDED}\n")).unwrap();
        assert!(previous_ended(&p));
        std::fs::write(&p, format!("{SEPARATOR} iDeviceX {SEPARATOR}\nx INFO [start] {ENDED}\n{SEPARATOR} iDeviceX {SEPARATOR}\nx INFO [backup] Started\n")).unwrap();
        assert!(!previous_ended(&p));
    }

    #[test]
    fn names_build_kinds_and_windows_versions() {
        assert_eq!(build_kind("0.0.0-dev"), "development");
        assert_eq!(build_kind("1.5.0-new-sync.1"), "branch build");
        assert_eq!(build_kind("1.5.0"), "release");
        assert_eq!(windows_name("\r\nMicrosoft Windows [Version 10.0.26100.2605]\r\n"), "Windows 11 (10.0.26100)");
        assert_eq!(windows_name("Microsoft Windows [Version 10.0.19045.5247]"), "Windows 10 (10.0.19045)");
        assert_eq!(windows_name(""), "Windows");
    }
}
