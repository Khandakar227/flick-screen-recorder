//! Overlay keyboard shortcuts, matching GNOME's screenshot UI where it has one.

use crate::geometry::Direction;
use gtk::gdk::{Key, ModifierType};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Source {
    Selection,
    Screen,
    Window,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Command {
    Capture,
    Cancel,
    SetSource(Source),
    Nudge {
        dx: f64,
        dy: f64,
    },
    PickMonitor(Direction),
    /// Switch between screenshot and record mode.
    ToggleMode,
    /// Show or hide the pointer in the recording.
    TogglePointer,
    /// Record the microphone or not.
    ToggleMic,
    /// Record the desktop's sound or not.
    ToggleDesktopAudio,
}

pub fn map_key(key: Key, mods: ModifierType, source: Source) -> Option<Command> {
    let ctrl = mods.contains(ModifierType::CONTROL_MASK);
    let step = if mods.contains(ModifierType::SHIFT_MASK) {
        10.0
    } else {
        1.0
    };
    let arrow = |dir: Direction, dx: f64, dy: f64| match source {
        Source::Selection => Some(Command::Nudge {
            dx: dx * step,
            dy: dy * step,
        }),
        Source::Screen => Some(Command::PickMonitor(dir)),
        Source::Window => None,
    };
    match key {
        Key::Return | Key::KP_Enter | Key::ISO_Enter | Key::space => Some(Command::Capture),
        Key::c | Key::C if ctrl => Some(Command::Capture),
        Key::Escape => Some(Command::Cancel),
        Key::s | Key::S => Some(Command::SetSource(Source::Selection)),
        Key::c | Key::C => Some(Command::SetSource(Source::Screen)),
        Key::v | Key::V => Some(Command::ToggleMode),
        Key::p | Key::P => Some(Command::TogglePointer),
        Key::m | Key::M => Some(Command::ToggleMic),
        Key::a | Key::A => Some(Command::ToggleDesktopAudio),
        Key::Left => arrow(Direction::Left, -1.0, 0.0),
        Key::Right => arrow(Direction::Right, 1.0, 0.0),
        Key::Up => arrow(Direction::Up, 0.0, -1.0),
        Key::Down => arrow(Direction::Down, 0.0, 1.0),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geometry::Direction;
    use gtk::gdk::{Key, ModifierType};

    const NONE: ModifierType = ModifierType::empty();

    #[test]
    fn capture_keys() {
        for k in [Key::Return, Key::KP_Enter, Key::ISO_Enter, Key::space] {
            assert_eq!(
                map_key(k, NONE, Source::Selection),
                Some(Command::Capture),
                "{k:?}"
            );
        }
        assert_eq!(
            map_key(Key::c, ModifierType::CONTROL_MASK, Source::Selection),
            Some(Command::Capture)
        );
    }

    #[test]
    fn ctrl_c_captures_plain_c_picks_screen() {
        assert_eq!(
            map_key(
                Key::C,
                ModifierType::CONTROL_MASK | ModifierType::SHIFT_MASK,
                Source::Screen
            ),
            Some(Command::Capture)
        );
        assert_eq!(
            map_key(Key::c, NONE, Source::Selection),
            Some(Command::SetSource(Source::Screen))
        );
        assert_eq!(
            map_key(Key::C, ModifierType::SHIFT_MASK, Source::Selection),
            Some(Command::SetSource(Source::Screen))
        );
    }

    #[test]
    fn escape_cancels() {
        assert_eq!(
            map_key(Key::Escape, NONE, Source::Screen),
            Some(Command::Cancel)
        );
    }

    #[test]
    fn s_picks_selection() {
        assert_eq!(
            map_key(Key::s, NONE, Source::Screen),
            Some(Command::SetSource(Source::Selection))
        );
        assert_eq!(
            map_key(Key::S, ModifierType::SHIFT_MASK, Source::Screen),
            Some(Command::SetSource(Source::Selection))
        );
    }

    #[test]
    fn arrows_nudge_in_selection() {
        assert_eq!(
            map_key(Key::Left, NONE, Source::Selection),
            Some(Command::Nudge { dx: -1., dy: 0. })
        );
        assert_eq!(
            map_key(Key::Down, ModifierType::SHIFT_MASK, Source::Selection),
            Some(Command::Nudge { dx: 0., dy: 10. })
        );
    }

    #[test]
    fn arrows_pick_monitor_in_screen() {
        assert_eq!(
            map_key(Key::Right, NONE, Source::Screen),
            Some(Command::PickMonitor(Direction::Right))
        );
    }

    #[test]
    fn w_does_nothing() {
        for k in [Key::w, Key::W, Key::x] {
            assert_eq!(map_key(k, NONE, Source::Selection), None, "{k:?}");
        }
    }

    #[test]
    fn v_toggles_mode() {
        for source in [Source::Selection, Source::Screen] {
            assert_eq!(map_key(Key::v, NONE, source), Some(Command::ToggleMode));
            assert_eq!(
                map_key(Key::V, ModifierType::SHIFT_MASK, source),
                Some(Command::ToggleMode)
            );
        }
    }

    #[test]
    fn p_toggles_pointer() {
        for source in [Source::Selection, Source::Screen] {
            assert_eq!(map_key(Key::p, NONE, source), Some(Command::TogglePointer));
            assert_eq!(
                map_key(Key::P, ModifierType::SHIFT_MASK, source),
                Some(Command::TogglePointer)
            );
        }
    }

    #[test]
    fn m_toggles_mic() {
        assert_eq!(
            map_key(Key::m, NONE, Source::Selection),
            Some(Command::ToggleMic)
        );
        assert_eq!(
            map_key(Key::M, ModifierType::SHIFT_MASK, Source::Screen),
            Some(Command::ToggleMic)
        );
    }

    #[test]
    fn a_toggles_desktop_audio() {
        assert_eq!(
            map_key(Key::a, NONE, Source::Selection),
            Some(Command::ToggleDesktopAudio)
        );
        assert_eq!(
            map_key(Key::A, ModifierType::SHIFT_MASK, Source::Screen),
            Some(Command::ToggleDesktopAudio)
        );
    }
}
