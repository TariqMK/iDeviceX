// Photos and videos inside a backup (or an older version of it): the camera roll in
// CameraRollDomain under Media/DCIM, its albums, small previews, and export with HEIC conversion.
// With versions this recovers a photo that was deleted from the device since.
// Paths are given as on the device ("/DCIM/100APPLE/IMG_0001.HEIC"), as the Photos tab uses.

use base64::Engine;
use std::path::{Path, PathBuf};
use tokio_util::sync::CancellationToken;

use crate::backupread::{Session, parse_meta, safe_name};
use crate::files::{Album, Photo, albums_from, unique_local};
use crate::ops::CANCELLED;

const DOMAIN: &str = "CameraRollDomain";
const DCIM: &str = "Media/DCIM";
const LIBRARY: &str = "Media/PhotoData/Photos.sqlite";
/// Originals up to this size are shown as their own preview when iOS kept no small one.
const PREVIEW_MAX: u64 = 12_000_000;

const PHOTO_EXT: [&str; 9] = ["heic", "heif", "jpg", "jpeg", "png", "gif", "dng", "tif", "webp"];
const VIDEO_EXT: [&str; 4] = ["mov", "mp4", "m4v", "avi"];

fn ext(name: &str) -> String {
    name.rsplit_once('.').map(|(_, e)| e.to_ascii_lowercase()).unwrap_or_default()
}

/// "Media/DCIM/100APPLE/IMG_1.HEIC" <-> "/DCIM/100APPLE/IMG_1.HEIC".
fn device_path(backup_path: &str) -> String {
    backup_path.strip_prefix("Media").unwrap_or(backup_path).to_string()
}

fn backup_path(device_path: &str) -> Option<String> {
    device_path.starts_with("/DCIM/").then(|| format!("Media{device_path}")).filter(|p| !p.contains("/../"))
}

pub fn photos(s: &Session) -> Result<Vec<Photo>, String> {
    let mut out: Vec<Photo> = s
        .rows(DOMAIN, DCIM)?
        .into_iter()
        .filter(|(_, flags, _)| *flags == 1)
        .filter_map(|(path, _, record)| {
            let name = path.rsplit('/').next().unwrap_or(&path).to_string();
            let e = ext(&name);
            let video = VIDEO_EXT.contains(&e.as_str());
            if !video && !PHOTO_EXT.contains(&e.as_str()) {
                return None;
            }
            let meta = parse_meta(&record);
            Some(Photo { path: device_path(&path), name, size: meta.size, modified: meta.modified_ms, video })
        })
        .collect();
    out.sort_by_key(|p| std::cmp::Reverse(p.modified));
    Ok(out)
}

pub fn has_photos(s: &Session) -> bool {
    photos(s).is_ok_and(|p| !p.is_empty())
}

/// Albums from the backup's own Photos library, if it holds one.
pub fn albums(s: &Session) -> Result<Vec<Album>, String> {
    if !s.has_file(DOMAIN, LIBRARY) {
        return Ok(vec![]);
    }
    let db = s.open_db(DOMAIN, LIBRARY)?;
    let c = db.lock().unwrap();
    albums_from(&c)
}

fn data_url(mime: &str, bytes: &[u8]) -> String {
    format!("data:{mime};base64,{}", base64::engine::general_purpose::STANDARD.encode(bytes))
}

/// A preview of one photo: the small JPEG iOS keeps, if the backup holds it, or the original
/// when a browser can show it. HEIC and video without a small preview give None.
fn preview(s: &Session, device_path: &str) -> Option<String> {
    for size in ["5005", "5003"] {
        let thumb = format!("Media/PhotoData/Thumbnails/V2{device_path}/{size}.JPG");
        if s.has_file(DOMAIN, &thumb)
            && let Ok(b) = s.read_file(DOMAIN, &thumb)
            && !b.is_empty()
        {
            return Some(data_url("image/jpeg", &b));
        }
    }
    let path = backup_path(device_path)?;
    let mime = match ext(device_path).as_str() {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        _ => return None,
    };
    if s.file_size(DOMAIN, &path)? > PREVIEW_MAX {
        return None;
    }
    s.read_file(DOMAIN, &path).ok().map(|b| data_url(mime, &b))
}

pub fn previews(s: &Session, paths: &[String]) -> Vec<(String, Option<String>)> {
    paths.iter().map(|p| (p.clone(), preview(s, p))).collect()
}

/// Copies the chosen photos (device paths) into `dest`, named as on the device. Never
/// overwrites. Returns (copied files, bytes, the files written).
pub fn export(
    s: &Session,
    paths: &[String],
    dest: &Path,
    cancel: &CancellationToken,
    progress: &dyn Fn(u64, u64, &str),
) -> Result<(u64, u64, Vec<PathBuf>), String> {
    let jobs: Vec<(String, String, u64)> = paths
        .iter()
        .filter_map(|p| {
            let bp = backup_path(p)?;
            let size = s.file_size(DOMAIN, &bp)?;
            Some((p.rsplit('/').next().unwrap_or(p).to_string(), bp, size))
        })
        .collect();
    let total: u64 = jobs.iter().map(|j| j.2).sum();
    let (mut done, mut files, mut written) = (0u64, 0u64, Vec::new());
    for (name, bp, size) in jobs {
        if cancel.is_cancelled() {
            return Err(CANCELLED.into());
        }
        progress(done, total, &name);
        let target = unique_local(dest, &safe_name(&name));
        s.copy_file(DOMAIN, &bp, &target, cancel)?;
        written.push(target);
        done += size;
        files += 1;
    }
    progress(total, total, "");
    Ok((files, done, written))
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::backupread::tests::make_backup;

    pub fn files() -> Vec<(&'static str, &'static str, Vec<u8>)> {
        vec![
            (DOMAIN, "Media/DCIM/100APPLE/IMG_0001.HEIC", b"heic-bytes".to_vec()),
            (DOMAIN, "Media/DCIM/100APPLE/IMG_0002.JPG", b"\xff\xd8jpeg".to_vec()),
            (DOMAIN, "Media/DCIM/100APPLE/IMG_0003.MOV", b"movie".to_vec()),
            (DOMAIN, "Media/DCIM/100APPLE/.MISC/Info.plist", b"x".to_vec()),
            (DOMAIN, "Media/PhotoData/Thumbnails/V2/DCIM/100APPLE/IMG_0001.HEIC/5005.JPG", b"\xff\xd8thumb".to_vec()),
        ]
    }

    #[test]
    fn lists_previews_and_exports_photos() {
        for pw in [None, Some("pw")] {
            let d = tempfile::tempdir().unwrap();
            make_backup(d.path(), &files(), pw);
            let s = Session::open(d.path(), pw).unwrap();
            let p = photos(&s).unwrap();
            let names: Vec<&str> = p.iter().map(|x| x.name.as_str()).collect();
            assert_eq!(p.len(), 3, "{names:?}");
            assert!(p.iter().any(|x| x.path == "/DCIM/100APPLE/IMG_0003.MOV" && x.video));
            assert!(has_photos(&s));

            let pv = previews(&s, &["/DCIM/100APPLE/IMG_0001.HEIC".into(), "/DCIM/100APPLE/IMG_0002.JPG".into(), "/DCIM/100APPLE/IMG_0003.MOV".into()]);
            assert!(pv[0].1.as_deref().unwrap().starts_with("data:image/jpeg;base64,"), "HEIC uses the kept small preview");
            assert!(pv[1].1.is_some(), "a JPEG is its own preview");
            assert!(pv[2].1.is_none());

            let out = tempfile::tempdir().unwrap();
            let picked = ["/DCIM/100APPLE/IMG_0002.JPG".to_string(), "/DCIM/../Library/x".to_string()];
            let (n, _, written) = export(&s, &picked, out.path(), &CancellationToken::new(), &|_, _, _| {}).unwrap();
            assert_eq!(n, 1, "paths outside DCIM are refused");
            assert_eq!(std::fs::read(&written[0]).unwrap(), b"\xff\xd8jpeg");
            // Exporting again never overwrites.
            let (_, _, again) = export(&s, &picked[..1], out.path(), &CancellationToken::new(), &|_, _, _| {}).unwrap();
            assert_eq!(again[0].file_name().unwrap(), "IMG_0002 (2).JPG");
        }
    }

    #[test]
    fn a_backup_without_a_camera_roll_has_no_photos() {
        let d = tempfile::tempdir().unwrap();
        make_backup(d.path(), &[("HomeDomain", "Library/x", b"x".to_vec())], None);
        let s = Session::open(d.path(), None).unwrap();
        assert!(!has_photos(&s));
        assert!(albums(&s).unwrap().is_empty());
    }
}
