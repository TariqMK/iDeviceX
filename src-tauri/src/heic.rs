// Converts HEIC photos to JPEG or PNG with the converter the system already has:
// sips on macOS, Windows' own image codecs (through PowerShell), and libheif's command-line
// tool on Linux when it is installed. Nothing is bundled. A photo that cannot be converted is kept.

use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use tokio_util::sync::CancellationToken;

#[derive(Serialize, Clone, Debug)]
pub struct Support {
    pub available: bool,
    /// Shown beside the option: what is needed, or a caveat.
    pub note: String,
}

fn on_path(name: &str) -> Option<PathBuf> {
    let paths = std::env::var_os("PATH")?;
    std::env::split_paths(&paths)
        .map(|d| d.join(name))
        .find(|p| p.is_file())
}

/// The Linux tool: newer libheif ships heif-dec, older ones heif-convert.
fn linux_tool() -> Option<PathBuf> {
    on_path("heif-dec").or_else(|| on_path("heif-convert"))
}

pub fn support() -> Support {
    if cfg!(target_os = "macos") {
        let ok = Path::new("/usr/bin/sips").exists();
        Support {
            available: ok,
            note: if ok {
                String::new()
            } else {
                "The macOS image converter (sips) was not found.".into()
            },
        }
    } else if cfg!(windows) {
        Support {
            available: true,
            note: "Uses Windows' HEIF and HEVC extensions from the Microsoft Store. Photos that cannot be converted are kept as HEIC.".into(),
        }
    } else {
        match linux_tool() {
            Some(_) => Support { available: true, note: String::new() },
            None => Support {
                available: false,
                note: "Install libheif's tools to convert HEIC (for example: sudo apt install libheif-examples).".into(),
            },
        }
    }
}

pub fn is_heic(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("heic") || e.eq_ignore_ascii_case("heif"))
}

fn quiet(cmd: &mut Command) -> &mut Command {
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        cmd.creation_flags(0x0800_0000); // CREATE_NO_WINDOW
    }
    cmd.stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
}

/// Converts one file with sips or libheif. `dst`'s extension decides the format for libheif.
fn convert_one(src: &Path, dst: &Path, png: bool) -> bool {
    if cfg!(target_os = "macos") {
        let mut c = Command::new("/usr/bin/sips");
        c.arg("-s")
            .arg("format")
            .arg(if png { "png" } else { "jpeg" });
        if !png {
            c.args(["-s", "formatOptions", "90"]);
        }
        c.arg(src).arg("--out").arg(dst);
        return quiet(&mut c).status().is_ok_and(|s| s.success()) && dst.exists();
    }
    let Some(tool) = linux_tool() else {
        return false;
    };
    let mut c = Command::new(tool);
    if !png {
        c.args(["-q", "90"]);
    }
    c.arg(src).arg(dst);
    quiet(&mut c).status().is_ok_and(|s| s.success()) && dst.exists()
}

/// One PowerShell process converts every file through Windows' imaging codecs. It reads
/// "source|target" lines (Windows paths cannot contain '|') and prints ok or fail for each.
#[cfg(windows)]
fn convert_windows(
    jobs: &[(PathBuf, PathBuf)],
    png: bool,
    cancel: &CancellationToken,
    progress: &dyn Fn(u64, u64),
) -> Vec<bool> {
    use base64::Engine;
    use std::io::{BufRead, Write};
    use std::os::windows::process::CommandExt;
    let encoder = if png {
        "$e = New-Object System.Windows.Media.Imaging.PngBitmapEncoder"
    } else {
        "$e = New-Object System.Windows.Media.Imaging.JpegBitmapEncoder; $e.QualityLevel = 90"
    };
    let script = format!(
        "$ErrorActionPreference = 'Stop'; [Console]::InputEncoding = [Text.Encoding]::UTF8; \
         Add-Type -AssemblyName PresentationCore; \
         while ($null -ne ($line = [Console]::In.ReadLine())) {{ \
           $p = $line.Split('|'); $s = $null; $o = $null; \
           try {{ $s = [IO.File]::OpenRead($p[0]); \
             $d = [System.Windows.Media.Imaging.BitmapDecoder]::Create($s, 'PreservePixelFormat', 'OnLoad'); \
             {encoder}; $e.Frames.Add($d.Frames[0]); $o = [IO.File]::Create($p[1]); $e.Save($o); 'ok' }} \
           catch {{ 'fail' }} finally {{ if ($o) {{ $o.Close() }}; if ($s) {{ $s.Close() }} }} \
           [Console]::Out.Flush() }}"
    );
    let utf16: Vec<u8> = script
        .encode_utf16()
        .flat_map(|u| u.to_le_bytes())
        .collect();
    let encoded = base64::engine::general_purpose::STANDARD.encode(utf16);
    let child = Command::new("powershell")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-ExecutionPolicy",
            "Bypass",
            "-EncodedCommand",
            &encoded,
        ])
        .creation_flags(0x0800_0000)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn();
    let Ok(mut child) = child else {
        return vec![false; jobs.len()];
    };
    let mut stdin = child.stdin.take().unwrap();
    let mut out = std::io::BufReader::new(child.stdout.take().unwrap());
    let mut results = Vec::new();
    for (i, (src, dst)) in jobs.iter().enumerate() {
        if cancel.is_cancelled() {
            break;
        }
        let line = format!("{}|{}\n", src.display(), dst.display());
        let mut answer = String::new();
        let ok = stdin
            .write_all(line.as_bytes())
            .and_then(|_| stdin.flush())
            .is_ok()
            && out.read_line(&mut answer).is_ok()
            && answer.trim() == "ok";
        results.push(ok && dst.exists());
        progress(i as u64 + 1, jobs.len() as u64);
    }
    drop(stdin);
    let _ = child.wait();
    results.resize(jobs.len(), false);
    results
}

/// Converts each (source, target) pair. Returns whether each one worked; stops early on Cancel
/// (the rest count as not converted).
pub fn convert_all(
    jobs: &[(PathBuf, PathBuf)],
    png: bool,
    cancel: &CancellationToken,
    progress: &dyn Fn(u64, u64),
) -> Vec<bool> {
    #[cfg(windows)]
    {
        convert_windows(jobs, png, cancel, progress)
    }
    #[cfg(not(windows))]
    {
        let mut out = Vec::with_capacity(jobs.len());
        for (i, (src, dst)) in jobs.iter().enumerate() {
            if cancel.is_cancelled() {
                break;
            }
            out.push(convert_one(src, dst, png));
            progress(i as u64 + 1, jobs.len() as u64);
        }
        out.resize(jobs.len(), false);
        out
    }
}

/// Converts the HEIC files among `files` (just exported by iDeviceX) and replaces each with its
/// JPEG or PNG. A file that cannot be converted is kept as it is.
/// Returns (converted, kept as HEIC).
pub fn convert_exported(
    files: &[PathBuf],
    png: bool,
    cancel: &CancellationToken,
    progress: &dyn Fn(u64, u64),
) -> (u64, u64) {
    let ext = if png { "png" } else { "jpg" };
    let heics: Vec<&PathBuf> = files.iter().filter(|f| is_heic(f)).collect();
    let jobs: Vec<(PathBuf, PathBuf)> = heics
        .iter()
        .map(|src| {
            let stem = src.file_stem().unwrap_or_default().to_string_lossy();
            // The extension stays last so every converter picks the right format.
            (
                src.to_path_buf(),
                src.with_file_name(format!("{stem}.idevicex-part.{ext}")),
            )
        })
        .collect();
    let results = convert_all(&jobs, png, cancel, progress);
    let (mut done, mut kept) = (0, 0);
    for ((src, tmp), ok) in jobs.iter().zip(results) {
        let dir = src.parent().unwrap_or(Path::new("."));
        let stem = src.file_stem().unwrap_or_default().to_string_lossy();
        let target = crate::files::unique_local(dir, &format!("{stem}.{ext}"));
        if ok && std::fs::rename(tmp, &target).is_ok() {
            // The HEIC is the copy this export just made; the photo on the device is untouched.
            let _ = std::fs::remove_file(src);
            done += 1;
        } else {
            let _ = std::fs::remove_file(tmp);
            kept += 1;
        }
    }
    (done, kept)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn finds_heic_files() {
        assert!(is_heic(Path::new("a/IMG_1.HEIC")));
        assert!(is_heic(Path::new("b.heif")));
        assert!(!is_heic(Path::new("c.jpg")));
        assert!(!is_heic(Path::new("heic")));
    }

    /// Makes a real HEIC with sips, converts it, and checks the copy is replaced by a JPEG.
    #[cfg(target_os = "macos")]
    #[test]
    fn converts_with_the_system_tool() {
        let dir = tempfile::tempdir().unwrap();
        let png = dir.path().join("src.png");
        // A 2x2 PNG.
        let bytes = base64::Engine::decode(
            &base64::engine::general_purpose::STANDARD,
            "iVBORw0KGgoAAAANSUhEUgAAAAIAAAACCAIAAAD91JpzAAAAFklEQVR4nGP8z8DAwMDAxMDAwMDAAAANHQEDasKb6QAAAABJRU5ErkJggg==",
        )
        .unwrap();
        std::fs::write(&png, bytes).unwrap();
        let heic = dir.path().join("IMG_0001.HEIC");
        let made = Command::new("/usr/bin/sips")
            .args(["-s", "format", "heic"])
            .arg(&png)
            .arg("--out")
            .arg(&heic)
            .output()
            .unwrap();
        if !made.status.success() || !heic.exists() {
            eprintln!("sips cannot write HEIC here; skipping");
            return;
        }
        std::fs::write(dir.path().join("IMG_0001.jpg"), b"already here").unwrap();
        let never = CancellationToken::new();
        let (done, kept) = convert_exported(std::slice::from_ref(&heic), false, &never, &|_, _| {});
        assert_eq!((done, kept), (1, 0));
        assert!(!heic.exists());
        let out = std::fs::read(dir.path().join("IMG_0001 (2).jpg")).unwrap();
        assert_eq!(&out[..3], &[0xFF, 0xD8, 0xFF], "a JPEG");
        assert_eq!(
            std::fs::read(dir.path().join("IMG_0001.jpg")).unwrap(),
            b"already here"
        );

        // Something that is not an image is kept.
        let bad = dir.path().join("broken.heic");
        std::fs::write(&bad, b"not an image").unwrap();
        let (done, kept) = convert_exported(std::slice::from_ref(&bad), false, &never, &|_, _| {});
        assert_eq!((done, kept), (0, 1));
        assert!(bad.exists());
        assert!(!dir.path().join("broken.idevicex-part.jpg").exists());
    }
}
