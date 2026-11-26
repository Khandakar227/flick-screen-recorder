//! Taking over GNOME's Print key with a custom shortcut, and giving it back.
//!
//! GNOME 46 has no global-shortcuts portal, so Flick clears GNOME's own binding
//! and adds a GNOME custom shortcut that runs `flick --screenshot`. The command
//! heals itself: if Flick has been uninstalled, pressing the key resets GNOME's
//! binding and disables Flick's.

use crate::config::SavedShortcuts;
use gtk::gio;
use gtk::gio::prelude::*;
use std::fmt;
use std::path::Path;

pub const SHELL_KEYS: &str = "org.gnome.shell.keybindings";
pub const MEDIA_KEYS: &str = "org.gnome.settings-daemon.plugins.media-keys";
pub const CUSTOM_SCHEMA: &str = "org.gnome.settings-daemon.plugins.media-keys.custom-keybinding";
pub const CUSTOM_BASE: &str = "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/";
const CUSTOM_LIST: &str = "custom-keybindings";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ShortcutSpec {
    /// Last path segment of the custom shortcut, e.g. `flick-screenshot`.
    pub id: &'static str,
    /// Name shown in GNOME Settings → Keyboard → Custom Shortcuts.
    pub name: &'static str,
    /// Argument passed to `flick`.
    pub arg: &'static str,
    pub binding: &'static str,
    /// The GNOME Shell key whose binding Flick takes over.
    pub gnome_key: &'static str,
}

impl ShortcutSpec {
    fn path(&self) -> String {
        format!("{CUSTOM_BASE}{}/", self.id)
    }
}

pub const SCREENSHOT: ShortcutSpec = ShortcutSpec {
    id: "flick-screenshot",
    name: "Flick: Screenshot",
    arg: "--screenshot",
    binding: "Print",
    gnome_key: "show-screenshot-ui",
};

/// Shift+Ctrl+Alt+R. A short-lived build took this key too; Flick now only
/// gives it back (`drop_record_key`). Print, then V, records instead.
pub const RECORD: ShortcutSpec = ShortcutSpec {
    id: "flick-record",
    name: "Flick: Record Screen",
    arg: "--record",
    binding: "<Ctrl><Shift><Alt>R",
    gnome_key: "show-screen-recording-ui",
};

/// The keys Flick takes over: Print only. Print opens Flick; V there records,
/// and Print stops a running recording.
pub const TAKEN: [ShortcutSpec; 1] = [SCREENSHOT];

/// The few GSettings operations Flick needs; faked in tests.
pub trait KeySettings {
    fn get_strv(&self, schema: &str, path: Option<&str>, key: &str) -> Vec<String>;
    fn set_strv(&self, schema: &str, path: Option<&str>, key: &str, v: &[String]);
    fn set_string(&self, schema: &str, path: Option<&str>, key: &str, v: &str);
    /// Puts a key back to its default value.
    fn reset(&self, schema: &str, path: Option<&str>, key: &str);
}

/// The real GSettings, synced to disk after every write.
pub struct GioKeySettings;

impl GioKeySettings {
    fn open(schema: &str, path: Option<&str>) -> gio::Settings {
        match path {
            Some(p) => gio::Settings::with_path(schema, p),
            None => gio::Settings::new(schema),
        }
    }
}

impl KeySettings for GioKeySettings {
    fn get_strv(&self, schema: &str, path: Option<&str>, key: &str) -> Vec<String> {
        Self::open(schema, path)
            .strv(key)
            .iter()
            .map(|s| s.to_string())
            .collect()
    }

    fn set_strv(&self, schema: &str, path: Option<&str>, key: &str, v: &[String]) {
        let refs: Vec<&str> = v.iter().map(String::as_str).collect();
        if let Err(e) = Self::open(schema, path).set_strv(key, refs.as_slice()) {
            eprintln!("flick: can't set {schema} {key}: {e}");
        }
        gio::Settings::sync();
    }

    fn set_string(&self, schema: &str, path: Option<&str>, key: &str, v: &str) {
        if let Err(e) = Self::open(schema, path).set_string(key, v) {
            eprintln!("flick: can't set {schema} {key}: {e}");
        }
        gio::Settings::sync();
    }

    fn reset(&self, schema: &str, path: Option<&str>, key: &str) {
        Self::open(schema, path).reset(key);
        gio::Settings::sync();
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ShortcutError {
    /// The path to `flick` contains characters that would break the shell command.
    UnsafePath,
}

impl fmt::Display for ShortcutError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ShortcutError::UnsafePath => {
                write!(f, "Flick can't set up Print from this install location.")
            }
        }
    }
}

/// The shell command GNOME runs for `spec`. If `exe` is gone, it instead gives
/// every key in `all` back to GNOME and disables Flick's shortcuts.
pub fn command_for(
    exe: &Path,
    spec: &ShortcutSpec,
    all: &[ShortcutSpec],
) -> Result<String, ShortcutError> {
    let exe = exe.to_str().ok_or(ShortcutError::UnsafePath)?;
    if exe
        .chars()
        .any(|c| matches!(c, '\'' | '"' | '$' | '`' | '\\' | '\n'))
    {
        return Err(ShortcutError::UnsafePath);
    }
    let resets = all
        .iter()
        .map(|s| format!("gsettings reset {SHELL_KEYS} {}", s.gnome_key));
    let disables = all
        .iter()
        .map(|s| format!("gsettings set {CUSTOM_SCHEMA}:{} binding \"\"", s.path()));
    let fallback: Vec<String> = resets.chain(disables).collect();
    Ok(format!(
        "sh -c '[ -x \"{exe}\" ] && exec \"{exe}\" {}; {}'",
        spec.arg,
        fallback.join("; ")
    ))
}

/// Whether any of Flick's custom shortcuts is in GNOME's list right now.
pub fn is_installed(s: &dyn KeySettings, specs: &[ShortcutSpec]) -> bool {
    let list = s.get_strv(MEDIA_KEYS, None, CUSTOM_LIST);
    specs.iter().any(|sp| list.contains(&sp.path()))
}

/// Clears GNOME's bindings for `specs` and adds Flick's custom shortcuts.
/// Originals already in `previous` are kept, so installing twice never loses
/// them. If Flick's shortcut is already installed (its config was lost) or
/// GNOME's key is already empty, no original is recorded: `restore` then
/// resets GNOME's key to its default instead of writing back an empty one.
pub fn install(
    s: &dyn KeySettings,
    exe: &Path,
    specs: &[ShortcutSpec],
    previous: Option<&SavedShortcuts>,
) -> Result<SavedShortcuts, ShortcutError> {
    // Build every command first so a bad path changes nothing.
    let commands = specs
        .iter()
        .map(|sp| command_for(exe, sp, specs))
        .collect::<Result<Vec<_>, _>>()?;
    let mut saved = previous.cloned().unwrap_or_default();
    let mut list = s.get_strv(MEDIA_KEYS, None, CUSTOM_LIST);
    for (sp, command) in specs.iter().zip(commands) {
        let path = sp.path();
        if !saved.originals.contains_key(sp.gnome_key) && !list.contains(&path) {
            let current = s.get_strv(SHELL_KEYS, None, sp.gnome_key);
            if !current.is_empty() {
                saved.originals.insert(sp.gnome_key.to_string(), current);
            }
        }
        // Release GNOME's grab before Flick's shortcut asks for the same key.
        s.set_strv(SHELL_KEYS, None, sp.gnome_key, &[]);
        s.set_string(CUSTOM_SCHEMA, Some(&path), "name", sp.name);
        s.set_string(CUSTOM_SCHEMA, Some(&path), "command", &command);
        s.set_string(CUSTOM_SCHEMA, Some(&path), "binding", sp.binding);
        if !list.contains(&path) {
            list.push(path);
        }
    }
    s.set_strv(MEDIA_KEYS, None, CUSTOM_LIST, &list);
    Ok(saved)
}

/// Removes Flick's shortcuts and puts GNOME's bindings back.
pub fn restore(s: &dyn KeySettings, saved: &SavedShortcuts, specs: &[ShortcutSpec]) {
    let mut list = s.get_strv(MEDIA_KEYS, None, CUSTOM_LIST);
    for sp in specs {
        let path = sp.path();
        s.set_string(CUSTOM_SCHEMA, Some(&path), "binding", "");
        list.retain(|p| *p != path);
    }
    s.set_strv(MEDIA_KEYS, None, CUSTOM_LIST, &list);
    for sp in specs {
        match saved.originals.get(sp.gnome_key) {
            Some(original) if !original.is_empty() => {
                s.set_strv(SHELL_KEYS, None, sp.gnome_key, original)
            }
            _ => s.reset(SHELL_KEYS, None, sp.gnome_key),
        }
    }
}

/// Gives Shift+Ctrl+Alt+R back to GNOME if an earlier Flick took it, and
/// refreshes Print's command so its fallback no longer mentions that key.
/// Returns the updated saved originals, or `None` if there was nothing to do.
pub fn drop_record_key(
    s: &dyn KeySettings,
    exe: &Path,
    saved: &SavedShortcuts,
) -> Option<SavedShortcuts> {
    if !is_installed(s, &[RECORD]) {
        return None;
    }
    restore(s, saved, &[RECORD]);
    let mut saved = saved.clone();
    saved.originals.remove(RECORD.gnome_key);
    if is_installed(s, &TAKEN) {
        match install(s, exe, &TAKEN, Some(&saved)) {
            Ok(updated) => saved = updated,
            Err(e) => eprintln!("flick: can't refresh the Print shortcut: {e}"),
        }
    }
    Some(saved)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::SavedShortcuts;
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::path::Path;

    type Key = (String, Option<String>, String);

    #[derive(Default)]
    struct FakeKeySettings {
        strv: RefCell<HashMap<Key, Vec<String>>>,
        strings: RefCell<HashMap<Key, String>>,
        resets: RefCell<Vec<Key>>,
    }

    fn key(schema: &str, path: Option<&str>, k: &str) -> Key {
        (schema.to_string(), path.map(str::to_string), k.to_string())
    }

    impl FakeKeySettings {
        fn string(&self, schema: &str, path: Option<&str>, k: &str) -> String {
            self.strings
                .borrow()
                .get(&key(schema, path, k))
                .cloned()
                .unwrap_or_default()
        }
    }

    impl KeySettings for FakeKeySettings {
        fn get_strv(&self, schema: &str, path: Option<&str>, k: &str) -> Vec<String> {
            self.strv
                .borrow()
                .get(&key(schema, path, k))
                .cloned()
                .unwrap_or_default()
        }
        fn set_strv(&self, schema: &str, path: Option<&str>, k: &str, v: &[String]) {
            self.strv
                .borrow_mut()
                .insert(key(schema, path, k), v.to_vec());
        }
        fn set_string(&self, schema: &str, path: Option<&str>, k: &str, v: &str) {
            self.strings
                .borrow_mut()
                .insert(key(schema, path, k), v.to_string());
        }
        fn reset(&self, schema: &str, path: Option<&str>, k: &str) {
            self.strv.borrow_mut().remove(&key(schema, path, k));
            self.resets.borrow_mut().push(key(schema, path, k));
        }
    }

    const EXE: &str = "/home/u/.local/bin/flick";
    const OURS: &str =
        "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/flick-screenshot/";
    const THEIRS: &str =
        "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/custom0/";

    fn fake() -> FakeKeySettings {
        let s = FakeKeySettings::default();
        s.set_strv(
            SHELL_KEYS,
            None,
            "show-screenshot-ui",
            &["Print".to_string()],
        );
        s.set_strv(
            MEDIA_KEYS,
            None,
            "custom-keybindings",
            &[THEIRS.to_string()],
        );
        s
    }

    #[test]
    fn install_takes_over_print_and_saves_original() {
        let s = fake();
        let saved = install(&s, Path::new(EXE), &[SCREENSHOT], None).unwrap();
        assert_eq!(
            s.get_strv(SHELL_KEYS, None, "show-screenshot-ui"),
            Vec::<String>::new()
        );
        assert_eq!(
            saved.originals["show-screenshot-ui"],
            vec!["Print".to_string()]
        );
        assert_eq!(
            s.get_strv(MEDIA_KEYS, None, "custom-keybindings"),
            vec![THEIRS.to_string(), OURS.to_string()]
        );
        assert_eq!(s.string(CUSTOM_SCHEMA, Some(OURS), "binding"), "Print");
        assert_eq!(
            s.string(CUSTOM_SCHEMA, Some(OURS), "name"),
            "Flick: Screenshot"
        );
    }

    #[test]
    fn install_twice_keeps_original_and_no_duplicate() {
        let s = fake();
        let first = install(&s, Path::new(EXE), &[SCREENSHOT], None).unwrap();
        let second = install(&s, Path::new(EXE), &[SCREENSHOT], Some(&first)).unwrap();
        assert_eq!(
            second.originals["show-screenshot-ui"],
            vec!["Print".to_string()]
        );
        assert_eq!(
            s.get_strv(MEDIA_KEYS, None, "custom-keybindings")
                .iter()
                .filter(|p| *p == OURS)
                .count(),
            1
        );
    }

    #[test]
    fn restore_gives_print_back_and_removes_ours() {
        let s = fake();
        let saved = install(&s, Path::new(EXE), &[SCREENSHOT], None).unwrap();
        restore(&s, &saved, &[SCREENSHOT]);
        assert_eq!(
            s.get_strv(SHELL_KEYS, None, "show-screenshot-ui"),
            vec!["Print".to_string()]
        );
        assert_eq!(
            s.get_strv(MEDIA_KEYS, None, "custom-keybindings"),
            vec![THEIRS.to_string()]
        );
        assert_eq!(s.string(CUSTOM_SCHEMA, Some(OURS), "binding"), "");
    }

    #[test]
    fn command_exact_for_screenshot() {
        assert_eq!(
            command_for(Path::new(EXE), &SCREENSHOT, &[SCREENSHOT]).unwrap(),
            r#"sh -c '[ -x "/home/u/.local/bin/flick" ] && exec "/home/u/.local/bin/flick" --screenshot; gsettings reset org.gnome.shell.keybindings show-screenshot-ui; gsettings set org.gnome.settings-daemon.plugins.media-keys.custom-keybinding:/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/flick-screenshot/ binding ""'"#
        );
    }

    #[test]
    fn command_quotes_path_with_spaces() {
        assert!(command_for(
            Path::new("/home/u/my apps/flick"),
            &SCREENSHOT,
            &[SCREENSHOT]
        )
        .unwrap()
        .contains(
            "[ -x \"/home/u/my apps/flick\" ] && exec \"/home/u/my apps/flick\" --screenshot;"
        ));
    }

    #[test]
    fn command_rejects_shell_characters() {
        for bad in [
            "/h/it's/flick",
            "/h/a\"b/flick",
            "/h/$x/flick",
            "/h/a`b/flick",
            "/h/a\\b/flick",
            "/h/a\nb/flick",
        ] {
            assert!(
                matches!(
                    command_for(Path::new(bad), &SCREENSHOT, &[SCREENSHOT]),
                    Err(ShortcutError::UnsafePath)
                ),
                "{bad}"
            );
        }
    }

    #[test]
    fn reinstall_after_lost_config_records_no_empty_original() {
        let s = fake();
        install(&s, Path::new(EXE), &[SCREENSHOT], None).unwrap();
        // The config was deleted: no saved originals, GNOME's key is now [].
        let again = install(&s, Path::new(EXE), &[SCREENSHOT], None).unwrap();
        assert_eq!(again.originals.get("show-screenshot-ui"), None);
    }

    #[test]
    fn restore_without_original_resets_gnome_default() {
        let s = fake();
        install(&s, Path::new(EXE), &[SCREENSHOT], None).unwrap();
        restore(&s, &SavedShortcuts::default(), &[SCREENSHOT]);
        assert_eq!(
            *s.resets.borrow(),
            vec![key(SHELL_KEYS, None, "show-screenshot-ui")]
        );
        assert_eq!(
            s.get_strv(MEDIA_KEYS, None, "custom-keybindings"),
            vec![THEIRS.to_string()]
        );
    }

    #[test]
    fn is_installed_reads_live_settings() {
        let s = fake();
        assert!(!is_installed(&s, &[SCREENSHOT]));
        install(&s, Path::new(EXE), &[SCREENSHOT], None).unwrap();
        assert!(is_installed(&s, &[SCREENSHOT]));
    }

    const OURS_RECORD: &str =
        "/org/gnome/settings-daemon/plugins/media-keys/custom-keybindings/flick-record/";

    /// An install from the short-lived build that also took Shift+Ctrl+Alt+R.
    fn legacy_install() -> (FakeKeySettings, SavedShortcuts) {
        let s = fake();
        s.set_strv(
            SHELL_KEYS,
            None,
            "show-screen-recording-ui",
            &["<Ctrl><Shift><Alt>R".to_string()],
        );
        let saved = install(&s, Path::new(EXE), &[SCREENSHOT, RECORD], None).unwrap();
        (s, saved)
    }

    #[test]
    fn flick_takes_print_only() {
        assert_eq!(TAKEN, [SCREENSHOT]);
    }

    #[test]
    fn dropping_the_record_key_gives_it_back_and_keeps_print() {
        let (s, saved) = legacy_install();
        let saved = drop_record_key(&s, Path::new(EXE), &saved).unwrap();
        assert_eq!(
            s.get_strv(SHELL_KEYS, None, "show-screen-recording-ui"),
            vec!["<Ctrl><Shift><Alt>R".to_string()]
        );
        assert_eq!(
            s.get_strv(SHELL_KEYS, None, "show-screenshot-ui"),
            Vec::<String>::new()
        );
        assert_eq!(
            s.get_strv(MEDIA_KEYS, None, "custom-keybindings"),
            vec![THEIRS.to_string(), OURS.to_string()]
        );
        assert!(!saved.originals.contains_key("show-screen-recording-ui"));
        assert_eq!(
            saved.originals["show-screenshot-ui"],
            vec!["Print".to_string()]
        );
        // Print's command no longer mentions the record key in its fallback.
        assert!(!s
            .string(CUSTOM_SCHEMA, Some(OURS), "command")
            .contains("show-screen-recording-ui"));
        assert_eq!(s.string(CUSTOM_SCHEMA, Some(OURS_RECORD), "binding"), "");
    }

    #[test]
    fn dropping_the_record_key_is_a_no_op_when_absent() {
        let s = fake();
        let saved = install(&s, Path::new(EXE), &TAKEN, None).unwrap();
        assert_eq!(drop_record_key(&s, Path::new(EXE), &saved), None);
    }
}
