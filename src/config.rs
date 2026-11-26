//! Settings (`~/.config/flick/config.toml`) and remembered UI state
//! (`~/.local/state/flick/state.toml`). Missing or broken files mean defaults.

use crate::record::audio::MicChoice;
use crate::selection::SavedSelection;
use gtk::glib;
use serde::de::DeserializeOwned;
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::io;
use std::path::{Path, PathBuf};

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub first_run_done: bool,
    pub screenshot_dir: Option<PathBuf>,
    pub shortcuts: Option<SavedShortcuts>,
}

/// GNOME's own key bindings, saved so they can be put back.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct SavedShortcuts {
    /// GNOME key name → its original binding list.
    pub originals: BTreeMap<String, Vec<String>>,
}

#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct UiState {
    pub last_selection: Option<SavedSelection>,
    /// GNOME's restore token for the remembered screen share.
    pub screencast_token: Option<String>,
    /// Show Pointer for recordings; `None` means on.
    pub record_pointer: Option<bool>,
    /// Desktop sound for recordings; `None` means on.
    pub record_desktop_audio: Option<bool>,
    /// The microphone for recordings; `None` means off.
    pub record_mic: Option<bool>,
    /// Which microphone; `None` means the default input.
    pub record_mic_device: Option<MicChoice>,
}

pub fn load<T: DeserializeOwned + Default>(path: &Path) -> T {
    let text = match std::fs::read_to_string(path) {
        Ok(t) => t,
        Err(e) if e.kind() == io::ErrorKind::NotFound => return T::default(),
        Err(e) => {
            eprintln!("flick: can't read {}: {e}; using defaults", path.display());
            return T::default();
        }
    };
    toml::from_str(&text).unwrap_or_else(|e| {
        eprintln!(
            "flick: {} is not valid ({e}); using defaults",
            path.display()
        );
        T::default()
    })
}

/// Writes atomically: a temporary file next to `path`, then a rename.
pub fn save<T: Serialize>(path: &Path, v: &T) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let text = toml::to_string(v).map_err(io::Error::other)?;
    let tmp = path.with_extension("toml.tmp");
    std::fs::write(&tmp, text)?;
    std::fs::rename(&tmp, path)
}

pub fn config_path() -> PathBuf {
    glib::user_config_dir().join("flick").join("config.toml")
}

pub fn state_path() -> PathBuf {
    let base = std::env::var_os("XDG_STATE_HOME")
        .map(PathBuf::from)
        .filter(|p| p.is_absolute())
        .unwrap_or_else(|| glib::home_dir().join(".local/state"));
    base.join("flick").join("state.toml")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::selection::SavedSelection;

    #[test]
    fn load_missing_returns_default() {
        let t = tempfile::tempdir().unwrap();
        assert_eq!(
            load::<Config>(&t.path().join("none.toml")),
            Config::default()
        );
    }

    #[test]
    fn load_corrupt_returns_default() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("c.toml");
        std::fs::write(&p, "first_run_done = [").unwrap();
        assert_eq!(load::<Config>(&p), Config::default());
    }

    #[test]
    fn save_then_load_roundtrip() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("x/y/state.toml");
        let s = UiState {
            last_selection: Some(SavedSelection {
                connector: "eDP-1".into(),
                x: 1.,
                y: 2.,
                w: 3.,
                h: 4.,
            }),
            screencast_token: Some("token".into()),
            record_pointer: Some(false),
            record_desktop_audio: Some(true),
            record_mic: Some(true),
            record_mic_device: Some(MicChoice::Device("alsa_input.builtin".into())),
        };
        save(&p, &s).unwrap();
        assert_eq!(load::<UiState>(&p), s);
    }

    #[test]
    fn unknown_fields_are_ignored() {
        let t = tempfile::tempdir().unwrap();
        let p = t.path().join("c.toml");
        std::fs::write(&p, "first_run_done = true\nfuture = 1\n").unwrap();
        assert!(load::<Config>(&p).first_run_done);
    }
}
