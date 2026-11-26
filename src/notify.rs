//! Desktop notifications for finished or failed screenshots.

use adw::prelude::*;
use gtk::{gio, glib};
use std::path::Path;

const ID: &str = "screenshot";

pub fn notify_saved(app: &adw::Application, path: Option<&Path>) {
    let n = gio::Notification::new("Screenshot captured");
    n.set_body(Some("You can paste the image from the clipboard."));
    if let Some(p) = path {
        n.set_icon(&gio::FileIcon::new(&gio::File::for_path(p)));
        let target = p.to_string_lossy().to_variant();
        n.set_default_action_and_target_value("app.open-file", Some(&target));
        n.add_button_with_target_value("Show in Files", "app.show-in-files", Some(&target));
    }
    app.send_notification(Some(ID), &n);
}

/// The "Screencast recorded" text. Says so when sound was wanted but no AAC
/// encoder is installed, or when sound sources (`desktop`, `mic`) were lost.
pub fn recorded_body(no_encoder: bool, lost: &[String]) -> String {
    let lost_one = |name: &str| lost.iter().any(|l| l == name);
    let note = if no_encoder {
        " Recorded without sound: no AAC encoder is installed."
    } else {
        match (lost_one("desktop"), lost_one("mic")) {
            (true, true) => {
                " Recorded without sound: neither desktop sound nor the microphone could be opened."
            }
            (false, true) => " Recorded without the microphone: it couldn't be opened.",
            (true, false) => " Recorded without desktop sound: it couldn't be captured.",
            (false, false) => "",
        }
    };
    format!("Click here to view the video.{note}")
}

pub fn notify_recorded(app: &adw::Application, path: &Path, no_encoder: bool, lost: &[String]) {
    let n = gio::Notification::new("Screencast recorded");
    n.set_body(Some(&recorded_body(no_encoder, lost)));
    let target = path.to_string_lossy().to_variant();
    n.set_default_action_and_target_value("app.open-file", Some(&target));
    n.add_button_with_target_value("Show in Files", "app.show-in-files", Some(&target));
    app.send_notification(Some(ID), &n);
}

pub fn notify_record_error(app: &adw::Application, body: &str) {
    notify_problem(app, "Screencast failed", body);
}

pub fn notify_error(app: &adw::Application, body: &str) {
    notify_problem(app, "Screenshot failed", body);
}

pub fn notify_problem(app: &adw::Application, title: &str, body: &str) {
    let n = gio::Notification::new(title);
    n.set_body(Some(body));
    app.send_notification(Some(ID), &n);
}

/// `app.open-file(s)` and `app.show-in-files(s)`, used by the notification.
pub fn register_actions(app: &adw::Application) {
    let open = gio::SimpleAction::new("open-file", Some(glib::VariantTy::STRING));
    open.connect_activate(|_, v| {
        if let Some(path) = v.and_then(|v| v.get::<String>()) {
            let uri = gio::File::for_path(&path).uri();
            if let Err(e) =
                gio::AppInfo::launch_default_for_uri(&uri, None::<&gio::AppLaunchContext>)
            {
                eprintln!("flick: can't open {path}: {e}");
            }
        }
    });
    app.add_action(&open);

    let show = gio::SimpleAction::new("show-in-files", Some(glib::VariantTy::STRING));
    show.connect_activate(|_, v| {
        if let Some(path) = v.and_then(|v| v.get::<String>()) {
            show_in_files(&path);
        }
    });
    app.add_action(&show);
}

fn show_in_files(path: &str) {
    let uri = gio::File::for_path(path).uri().to_string();
    let Ok(bus) = gio::bus_get_sync(gio::BusType::Session, None::<&gio::Cancellable>) else {
        return;
    };
    bus.call(
        Some("org.freedesktop.FileManager1"),
        "/org/freedesktop/FileManager1",
        "org.freedesktop.FileManager1",
        "ShowItems",
        Some(&(vec![uri], "").to_variant()),
        None,
        gio::DBusCallFlags::NONE,
        -1,
        None::<&gio::Cancellable>,
        |r| {
            if let Err(e) = r {
                eprintln!("flick: can't show the file in Files: {e}");
            }
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn recorded_body_mentions_missing_encoder() {
        assert_eq!(recorded_body(false, &[]), "Click here to view the video.");
        assert_eq!(
            recorded_body(true, &[]),
            "Click here to view the video. Recorded without sound: no AAC encoder is installed."
        );
    }

    #[test]
    fn recorded_body_says_which_sound_was_lost() {
        let lost = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert_eq!(
            recorded_body(false, &lost(&["mic"])),
            "Click here to view the video. Recorded without the microphone: it couldn't be opened."
        );
        assert_eq!(
            recorded_body(false, &lost(&["desktop"])),
            "Click here to view the video. Recorded without desktop sound: it couldn't be captured."
        );
        assert_eq!(
            recorded_body(false, &lost(&["desktop", "mic"])),
            "Click here to view the video. Recorded without sound: neither desktop sound nor the \
             microphone could be opened."
        );
    }
}
