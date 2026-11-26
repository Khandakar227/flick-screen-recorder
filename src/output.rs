//! Where screenshots go and what they're called, matching GNOME's tool.

use gtk::glib;
use std::fs::OpenOptions;
use std::io::{self, Write};
use std::path::{Path, PathBuf};

/// `<Pictures>/Screenshots`, or `<home>/Screenshots` if there's no Pictures folder.
pub fn screenshots_dir(pictures: Option<&Path>, home: &Path) -> PathBuf {
    pictures.unwrap_or(home).join("Screenshots")
}

/// `Screenshot from YYYY-MM-DD HH-MM-SS`, the name GNOME's own tool uses.
pub fn screenshot_stem(t: &glib::DateTime) -> String {
    let stamp = t
        .format("%Y-%m-%d %H-%M-%S")
        .map(|s| s.to_string())
        .unwrap_or_default();
    format!("Screenshot from {stamp}")
}

/// Writes `png` as `dir/stem.png`, or `stem-1.png`, `stem-2.png`… if taken.
/// Never overwrites an existing file. Creates `dir` if needed.
pub fn save_screenshot(dir: &Path, stem: &str, png: &[u8]) -> io::Result<PathBuf> {
    std::fs::create_dir_all(dir)?;
    for i in 0u32.. {
        let name = if i == 0 {
            format!("{stem}.png")
        } else {
            format!("{stem}-{i}.png")
        };
        let path = dir.join(name);
        match OpenOptions::new().write(true).create_new(true).open(&path) {
            Ok(mut f) => {
                f.write_all(png)?;
                return Ok(path);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    unreachable!("ran out of file name suffixes")
}

/// `<Videos>/Screencasts`, or `<home>/Screencasts` if there's no Videos folder.
pub fn screencasts_dir(videos: Option<&Path>, home: &Path) -> PathBuf {
    videos.unwrap_or(home).join("Screencasts")
}

/// `Screencast from YYYY-MM-DD HH-MM-SS`, matching GNOME's naming.
pub fn screencast_stem(t: &glib::DateTime) -> String {
    let stamp = t
        .format("%Y-%m-%d %H-%M-%S")
        .map(|s| s.to_string())
        .unwrap_or_default();
    format!("Screencast from {stamp}")
}

/// Picks the first `stem.mkv`/`stem.mp4`, `stem-1.…`, … where neither file
/// exists, and creates the `.mkv` empty so no one else takes the name.
pub fn reserve_pair(dir: &Path, stem: &str) -> io::Result<(PathBuf, PathBuf)> {
    std::fs::create_dir_all(dir)?;
    for i in 0u32.. {
        let base = if i == 0 {
            stem.to_string()
        } else {
            format!("{stem}-{i}")
        };
        let (mkv, mp4) = (
            dir.join(format!("{base}.mkv")),
            dir.join(format!("{base}.mp4")),
        );
        if mp4.exists() {
            continue;
        }
        match OpenOptions::new().write(true).create_new(true).open(&mkv) {
            Ok(_) => return Ok((mkv, mp4)),
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    unreachable!("ran out of file name suffixes")
}

#[cfg(test)]
mod tests {
    use super::*;
    use gtk::glib;
    use std::path::{Path, PathBuf};

    #[test]
    fn stem_format() {
        let t = glib::DateTime::from_local(2026, 11, 26, 14, 3, 22.0).unwrap();
        assert_eq!(screenshot_stem(&t), "Screenshot from 2026-11-26 14-03-22");
    }

    #[test]
    fn dir_uses_pictures_or_home() {
        assert_eq!(
            screenshots_dir(Some(Path::new("/p")), Path::new("/h")),
            PathBuf::from("/p/Screenshots")
        );
        assert_eq!(
            screenshots_dir(None, Path::new("/h")),
            PathBuf::from("/h/Screenshots")
        );
    }

    #[test]
    fn save_creates_missing_dir() {
        let t = tempfile::tempdir().unwrap();
        let p = save_screenshot(&t.path().join("a/b"), "S", b"x").unwrap();
        assert_eq!(p, t.path().join("a/b/S.png"));
        assert_eq!(std::fs::read(p).unwrap(), b"x");
    }

    #[test]
    fn save_adds_suffix_on_collision() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path();
        assert_eq!(save_screenshot(d, "S", b"1").unwrap(), d.join("S.png"));
        assert_eq!(save_screenshot(d, "S", b"2").unwrap(), d.join("S-1.png"));
        assert_eq!(save_screenshot(d, "S", b"3").unwrap(), d.join("S-2.png"));
        assert_eq!(std::fs::read(d.join("S.png")).unwrap(), b"1");
    }

    #[test]
    fn save_reports_unwritable_dir() {
        use std::os::unix::fs::PermissionsExt;
        let t = tempfile::tempdir().unwrap();
        std::fs::set_permissions(t.path(), std::fs::Permissions::from_mode(0o500)).unwrap();
        assert!(save_screenshot(t.path(), "S", b"x").is_err());
    }

    #[test]
    fn screencast_stem_format() {
        let t = glib::DateTime::from_local(2026, 11, 26, 14, 3, 22.0).unwrap();
        assert_eq!(screencast_stem(&t), "Screencast from 2026-11-26 14-03-22");
    }

    #[test]
    fn screencasts_dir_uses_videos_or_home() {
        assert_eq!(
            screencasts_dir(Some(Path::new("/v")), Path::new("/h")),
            PathBuf::from("/v/Screencasts")
        );
        assert_eq!(
            screencasts_dir(None, Path::new("/h")),
            PathBuf::from("/h/Screencasts")
        );
    }

    #[test]
    fn reserve_pair_first_free() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("Screencasts");
        let (mkv, mp4) = reserve_pair(&d, "S").unwrap();
        assert_eq!((mkv.clone(), mp4), (d.join("S.mkv"), d.join("S.mp4")));
        assert!(mkv.exists());
    }

    #[test]
    fn reserve_pair_skips_taken_names() {
        let t = tempfile::tempdir().unwrap();
        std::fs::write(t.path().join("S.mp4"), b"x").unwrap();
        std::fs::write(t.path().join("S-1.mkv"), b"x").unwrap();
        assert_eq!(
            reserve_pair(t.path(), "S").unwrap(),
            (t.path().join("S-2.mkv"), t.path().join("S-2.mp4"))
        );
    }
}
