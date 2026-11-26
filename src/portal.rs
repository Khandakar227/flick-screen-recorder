//! Full-screen grabs through GNOME's Screenshot portal.

use crate::image::{decode_png, RgbaImage};
use ashpd::desktop::screenshot::Screenshot;
use gtk::prelude::*;
use gtk::{gio, glib};
use std::path::PathBuf;

/// One full-screen grab: the PNG GNOME produced and its decoded pixels.
pub struct Grab {
    pub png: glib::Bytes,
    pub image: RgbaImage,
}

pub fn uri_to_path(uri: &str) -> Result<PathBuf, String> {
    if !uri.starts_with("file://") {
        return Err(format!("GNOME returned an unexpected screenshot location: {uri}"));
    }
    gio::File::for_uri(uri)
        .path()
        .ok_or_else(|| format!("GNOME returned an unreadable screenshot location: {uri}"))
}

/// Asks GNOME for a full-screen grab (no dialog after the first time), reads it,
/// and deletes GNOME's copy, which it would otherwise leave in ~/Pictures.
pub async fn grab_screen() -> Result<Grab, String> {
    let request = Screenshot::request()
        .interactive(false)
        .modal(false)
        .send()
        .await
        .map_err(describe)?;
    let response = request.response().map_err(describe)?;
    let path = uri_to_path(response.uri().as_str())?;
    let bytes = std::fs::read(&path).map_err(|e| format!("Couldn't read GNOME's screenshot: {e}"))?;
    if let Err(e) = std::fs::remove_file(&path) {
        eprintln!("flick: couldn't delete {}: {e}", path.display());
    }
    let (bytes, decoded) = gio::spawn_blocking(move || {
        let decoded = decode_png(&bytes);
        (bytes, decoded)
    })
    .await
    .map_err(|_| "Couldn't decode GNOME's screenshot.".to_string())?;
    let image = decoded.map_err(|e| e.to_string())?;
    Ok(Grab { png: glib::Bytes::from_owned(bytes), image })
}

fn describe(e: ashpd::Error) -> String {
    match e {
        ashpd::Error::Response(ashpd::desktop::ResponseError::Cancelled) => {
            "GNOME didn't allow the screenshot.".to_string()
        }
        other => format!("GNOME couldn't take the screenshot: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn uri_to_path_decodes_spaces() {
        assert_eq!(
            uri_to_path("file:///home/u/Pictures/Screenshot%20from%20x.png").unwrap(),
            PathBuf::from("/home/u/Pictures/Screenshot from x.png")
        );
    }

    #[test]
    fn uri_to_path_rejects_non_file() {
        assert!(uri_to_path("https://example.com/a.png").is_err());
    }
}
