//! The screenshot flow as a state machine. The UI only sends events; the
//! controller decides every transition and returns the effects to carry out.

use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Idle,
    Selecting,
    Grabbing,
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
    ShowOverlay,
    /// Make the overlay invisible but keep it focused (clipboard needs focus).
    VeilOverlay,
    /// Grab the screen once the veiled frame is on screen.
    StartGrab,
    /// Crop, set the clipboard (overlay still focused), then save in the background.
    StartSave,
    HideOverlay,
    NotifySaved(Option<PathBuf>),
    NotifyError(String),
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
            (State::Idle, Event::ScreenshotRequested) => (State::Selecting, vec![ShowOverlay]),
            (State::Selecting, Event::Capture) => (State::Grabbing, vec![VeilOverlay, StartGrab]),
            (State::Selecting, Event::Cancel) => (State::Idle, vec![HideOverlay]),
            (State::Grabbing, Event::GrabFinished(Ok(()))) => (State::Saving, vec![StartSave, HideOverlay]),
            (State::Grabbing, Event::GrabFinished(Err(m))) => (State::Idle, vec![HideOverlay, NotifyError(m)]),
            (State::Saving, Event::SaveFinished(Ok(p))) => (State::Idle, vec![NotifySaved(p)]),
            (State::Saving, Event::SaveFinished(Err(m))) => (State::Idle, vec![NotifyError(m)]),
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

    fn selecting() -> Controller {
        let mut c = Controller::new();
        c.handle(Event::ScreenshotRequested);
        c
    }

    fn grabbing() -> Controller {
        let mut c = selecting();
        c.handle(Event::Capture);
        c
    }

    fn saving() -> Controller {
        let mut c = grabbing();
        c.handle(Event::GrabFinished(Ok(())));
        c
    }

    #[test]
    fn print_opens_overlay() {
        let mut c = Controller::new();
        assert_eq!(c.handle(Event::ScreenshotRequested), vec![Effect::ShowOverlay]);
        assert_eq!(c.state(), State::Selecting);
    }

    #[test]
    fn capture_veils_then_grabs() {
        let mut c = selecting();
        assert_eq!(c.handle(Event::Capture), vec![Effect::VeilOverlay, Effect::StartGrab]);
        assert_eq!(c.state(), State::Grabbing);
    }

    #[test]
    fn cancel_hides() {
        let mut c = selecting();
        assert_eq!(c.handle(Event::Cancel), vec![Effect::HideOverlay]);
        assert_eq!(c.state(), State::Idle);
    }

    #[test]
    fn grab_ok_saves_before_hiding() {
        let mut c = grabbing();
        assert_eq!(c.handle(Event::GrabFinished(Ok(()))), vec![Effect::StartSave, Effect::HideOverlay]);
        assert_eq!(c.state(), State::Saving);
    }

    #[test]
    fn grab_error_hides_and_notifies() {
        let mut c = grabbing();
        assert_eq!(
            c.handle(Event::GrabFinished(Err("denied".into()))),
            vec![Effect::HideOverlay, Effect::NotifyError("denied".into())]
        );
        assert_eq!(c.state(), State::Idle);
    }

    #[test]
    fn save_ok_notifies() {
        let mut c = saving();
        let p = PathBuf::from("/p/Screenshots/S.png");
        assert_eq!(c.handle(Event::SaveFinished(Ok(Some(p.clone())))), vec![Effect::NotifySaved(Some(p))]);
        assert_eq!(c.state(), State::Idle);
    }

    #[test]
    fn save_error_notifies() {
        let mut c = saving();
        assert_eq!(
            c.handle(Event::SaveFinished(Err("disk full".into()))),
            vec![Effect::NotifyError("disk full".into())]
        );
        assert_eq!(c.state(), State::Idle);
    }

    #[test]
    fn print_while_busy_is_ignored() {
        let mut c = Controller::new();
        c.handle(Event::ScreenshotRequested);
        assert_eq!(c.handle(Event::ScreenshotRequested), vec![]);
        assert_eq!(c.state(), State::Selecting);
        c.handle(Event::Capture);
        assert_eq!(c.handle(Event::ScreenshotRequested), vec![]);
        assert_eq!(c.state(), State::Grabbing);
        c.handle(Event::GrabFinished(Ok(())));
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
