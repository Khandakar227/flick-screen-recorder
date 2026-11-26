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
}
