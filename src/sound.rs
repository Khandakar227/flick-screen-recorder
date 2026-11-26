//! The camera-shutter sound GNOME's own tool plays when it captures, looked up
//! in the user's sound theme like GNOME does, and only if event sounds are on.

use gstreamer as gst;
use gstreamer::prelude::*;
use gtk::prelude::*;
use gtk::{gio, glib};
use std::cell::RefCell;
use std::path::PathBuf;

/// Sound names to try, in order (freedesktop sound naming spec).
pub const CAPTURE_SOUNDS: &[&str] = &["screen-capture", "camera-shutter"];
const EXTENSIONS: &[&str] = &["oga", "ogg", "wav"];

/// The first `names` file in `theme`, then in the `freedesktop` fallback theme,
/// under `<dir>/sounds/<theme>/stereo/` for each data dir.
pub fn find_sound(data_dirs: &[PathBuf], theme: &str, names: &[&str]) -> Option<PathBuf> {
    for t in [theme, "freedesktop"] {
        for name in names {
            for dir in data_dirs {
                for ext in EXTENSIONS {
                    let path = dir
                        .join("sounds")
                        .join(t)
                        .join("stereo")
                        .join(format!("{name}.{ext}"));
                    if path.is_file() {
                        return Some(path);
                    }
                }
            }
        }
    }
    None
}

thread_local! {
    /// The sound being played and its bus watch; released when it ends.
    static PLAYER: RefCell<Option<(gst::Element, gst::bus::BusWatchGuard)>> = const { RefCell::new(None) };
}

fn stop_player() {
    if let Some((player, _watch)) = PLAYER.with(|p| p.borrow_mut().take()) {
        let _ = player.set_state(gst::State::Null);
    }
}

/// Plays the capture sound once, in the background.
pub fn play_capture_sound() {
    let settings = gio::Settings::new("org.gnome.desktop.sound");
    if !settings.boolean("event-sounds") {
        return;
    }
    let mut dirs = vec![glib::user_data_dir()];
    dirs.extend(glib::system_data_dirs());
    let Some(path) = find_sound(&dirs, &settings.string("theme-name"), CAPTURE_SOUNDS) else {
        return;
    };
    let uri = gio::File::for_path(&path).uri();
    let Ok(player) = gst::ElementFactory::make("playbin")
        .property("uri", uri.as_str())
        .build()
    else {
        return;
    };
    let Some(bus) = player.bus() else { return };
    let watch = bus.add_watch_local(|_, msg| {
        if matches!(
            msg.view(),
            gst::MessageView::Eos(_) | gst::MessageView::Error(_)
        ) {
            // Release outside the watch's own dispatch.
            glib::idle_add_local_once(stop_player);
        }
        glib::ControlFlow::Continue
    });
    let Ok(watch) = watch else { return };
    stop_player();
    if player.set_state(gst::State::Playing).is_ok() {
        PLAYER.with(|p| *p.borrow_mut() = Some((player, watch)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    fn touch(root: &Path, rel: &str) {
        let p = root.join(rel);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, b"").unwrap();
    }

    #[test]
    fn theme_sound_wins() {
        let t = tempfile::tempdir().unwrap();
        touch(t.path(), "sounds/Yaru/stereo/screen-capture.oga");
        touch(t.path(), "sounds/freedesktop/stereo/screen-capture.oga");
        assert_eq!(
            find_sound(&[t.path().to_path_buf()], "Yaru", CAPTURE_SOUNDS),
            Some(t.path().join("sounds/Yaru/stereo/screen-capture.oga"))
        );
    }

    #[test]
    fn falls_back_to_freedesktop() {
        let t = tempfile::tempdir().unwrap();
        touch(t.path(), "sounds/freedesktop/stereo/screen-capture.oga");
        assert_eq!(
            find_sound(&[t.path().to_path_buf()], "Yaru", CAPTURE_SOUNDS),
            Some(
                t.path()
                    .join("sounds/freedesktop/stereo/screen-capture.oga")
            )
        );
    }

    #[test]
    fn falls_back_to_camera_shutter() {
        let t = tempfile::tempdir().unwrap();
        touch(t.path(), "sounds/freedesktop/stereo/camera-shutter.ogg");
        assert_eq!(
            find_sound(&[t.path().to_path_buf()], "Yaru", CAPTURE_SOUNDS),
            Some(
                t.path()
                    .join("sounds/freedesktop/stereo/camera-shutter.ogg")
            )
        );
    }

    #[test]
    fn none_when_missing() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(
            find_sound(&[t.path().to_path_buf()], "Yaru", CAPTURE_SOUNDS),
            None
        );
    }
}
