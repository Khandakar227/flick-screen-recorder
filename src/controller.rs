//! The screenshot flow as a state machine. The UI only sends events; the
//! controller decides every transition and returns the effects to carry out.

use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Idle,
    Grabbing,
    Selecting,
    Saving,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    ScreenshotRequested,
    Capture,
    Cancel,
    GrabFinished(Result<(), String>),
    /// `Ok(None)`: saving to disk is disabled by GNOME's lockdown setting.
    SaveFinished(Result<Option<PathBuf>, String>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Grab one frame of the screen.
    StartGrab,
    /// Show the overlay over the frozen frame.
    ShowOverlay,
    /// Crop, set the clipboard (overlay still focused), then save in the background.
    StartSave,
    HideOverlay,
    NotifySaved(Option<PathBuf>),
    NotifyError(String),
    /// Back to idle: hand memory freed by the screenshot back to the system.
    ReleaseMemory,
}

#[derive(Debug)]
pub struct Controller {
    state: State,
}

impl Default for Controller {
    fn default() -> Self {
        Self::new()
    }
}

impl Controller {
    pub fn new() -> Self {
        Self { state: State::Idle }
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn handle(&mut self, event: Event) -> Vec<Effect> {
        use Effect::*;
        let (next, effects) = match (self.state, event) {
            (State::Idle, Event::ScreenshotRequested) => (State::Grabbing, vec![StartGrab]),
            (State::Grabbing, Event::GrabFinished(Ok(()))) => (State::Selecting, vec![ShowOverlay]),
            (State::Grabbing, Event::GrabFinished(Err(m))) => {
                (State::Idle, vec![NotifyError(m), ReleaseMemory])
            }
            (State::Selecting, Event::Capture) => (State::Saving, vec![StartSave, HideOverlay]),
            (State::Selecting, Event::Cancel) => (State::Idle, vec![HideOverlay, ReleaseMemory]),
            (State::Saving, Event::SaveFinished(Ok(p))) => {
                (State::Idle, vec![NotifySaved(p), ReleaseMemory])
            }
            (State::Saving, Event::SaveFinished(Err(m))) => {
                (State::Idle, vec![NotifyError(m), ReleaseMemory])
            }
            (s, _) => (s, vec![]),
        };
        self.state = next;
        effects
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn grabbing() -> Controller {
        let mut c = Controller::new();
        c.handle(Event::ScreenshotRequested);
        c
    }

    fn selecting() -> Controller {
        let mut c = grabbing();
        c.handle(Event::GrabFinished(Ok(())));
        c
    }

    fn saving() -> Controller {
        let mut c = selecting();
        c.handle(Event::Capture);
        c
    }

    #[test]
    fn print_starts_grab() {
        let mut c = Controller::new();
        assert_eq!(
            c.handle(Event::ScreenshotRequested),
            vec![Effect::StartGrab]
        );
        assert_eq!(c.state(), State::Grabbing);
    }

    #[test]
    fn grab_ok_shows_overlay() {
        let mut c = grabbing();
        assert_eq!(
            c.handle(Event::GrabFinished(Ok(()))),
            vec![Effect::ShowOverlay]
        );
        assert_eq!(c.state(), State::Selecting);
    }

    #[test]
    fn grab_error_notifies() {
        let mut c = grabbing();
        assert_eq!(
            c.handle(Event::GrabFinished(Err("denied".into()))),
            vec![Effect::NotifyError("denied".into()), Effect::ReleaseMemory]
        );
        assert_eq!(c.state(), State::Idle);
    }

    #[test]
    fn capture_saves_before_hiding() {
        let mut c = selecting();
        assert_eq!(
            c.handle(Event::Capture),
            vec![Effect::StartSave, Effect::HideOverlay]
        );
        assert_eq!(c.state(), State::Saving);
    }

    #[test]
    fn cancel_hides() {
        let mut c = selecting();
        assert_eq!(
            c.handle(Event::Cancel),
            vec![Effect::HideOverlay, Effect::ReleaseMemory]
        );
        assert_eq!(c.state(), State::Idle);
    }

    #[test]
    fn save_ok_notifies() {
        let mut c = saving();
        let p = PathBuf::from("/p/Screenshots/S.png");
        assert_eq!(
            c.handle(Event::SaveFinished(Ok(Some(p.clone())))),
            vec![Effect::NotifySaved(Some(p)), Effect::ReleaseMemory]
        );
        assert_eq!(c.state(), State::Idle);
    }

    #[test]
    fn save_error_notifies() {
        let mut c = saving();
        assert_eq!(
            c.handle(Event::SaveFinished(Err("disk full".into()))),
            vec![
                Effect::NotifyError("disk full".into()),
                Effect::ReleaseMemory
            ]
        );
        assert_eq!(c.state(), State::Idle);
    }

    #[test]
    fn print_while_busy_is_ignored() {
        let mut c = Controller::new();
        c.handle(Event::ScreenshotRequested);
        assert_eq!(c.handle(Event::ScreenshotRequested), vec![]);
        assert_eq!(c.state(), State::Grabbing);
        c.handle(Event::GrabFinished(Ok(())));
        assert_eq!(c.handle(Event::ScreenshotRequested), vec![]);
        assert_eq!(c.state(), State::Selecting);
        c.handle(Event::Capture);
        assert_eq!(c.handle(Event::ScreenshotRequested), vec![]);
        assert_eq!(c.state(), State::Saving);
    }

    #[test]
    fn stray_events_are_ignored() {
        let mut c = Controller::new();
        assert_eq!(c.handle(Event::Capture), vec![]);
        assert_eq!(c.handle(Event::Cancel), vec![]);
        assert_eq!(c.state(), State::Idle);
    }
}
