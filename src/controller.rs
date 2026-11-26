//! The capture flow as a state machine. The UI only sends events; the
//! controller decides every transition and returns the effects to carry out.

use std::path::PathBuf;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Mode {
    Screenshot,
    Record,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum State {
    Idle,
    Grabbing(Mode),
    Selecting,
    Saving,
    Starting,
    Recording,
    Stopping,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Event {
    ScreenshotRequested,
    RecordRequested,
    GrabFinished(Result<(), String>),
    Capture(Mode),
    Cancel,
    /// `Ok(None)`: saving to disk is disabled by GNOME's lockdown setting.
    SaveFinished(Result<Option<PathBuf>, String>),
    RecordingStarted,
    RecordingFailed(String),
    /// GNOME ended the screen share ("Stop sharing").
    StopRequested,
    RecordingFinished(Result<PathBuf, String>),
}

#[derive(Debug, Clone, PartialEq)]
pub enum Effect {
    /// Grab one frame of the screen.
    StartGrab,
    /// Show the overlay over the frozen frame, opening in this mode.
    ShowOverlay(Mode),
    /// Crop, set the clipboard (overlay still focused), then save in the background.
    StartSave,
    HideOverlay,
    /// Start a screen share for the chosen target and record it.
    StartRecording,
    /// Finish the recording: close the file and turn it into an MP4.
    StopRecording,
    NotifySaved(Option<PathBuf>),
    NotifyRecorded(PathBuf),
    NotifyError(String),
    /// Back to idle: hand memory freed by the capture back to the system.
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
        use State::*;
        let (next, effects) = match (self.state, event) {
            (Idle, Event::ScreenshotRequested) => (Grabbing(Mode::Screenshot), vec![StartGrab]),
            (Idle, Event::RecordRequested) => (Grabbing(Mode::Record), vec![StartGrab]),
            (Grabbing(mode), Event::GrabFinished(Ok(()))) => (Selecting, vec![ShowOverlay(mode)]),
            (Grabbing(_), Event::GrabFinished(Err(m))) => {
                (Idle, vec![NotifyError(m), ReleaseMemory])
            }
            (Selecting, Event::Capture(Mode::Screenshot)) => (Saving, vec![StartSave, HideOverlay]),
            (Selecting, Event::Capture(Mode::Record)) => {
                (Starting, vec![HideOverlay, StartRecording])
            }
            (Selecting, Event::Cancel) => (Idle, vec![HideOverlay, ReleaseMemory]),
            (Saving, Event::SaveFinished(Ok(p))) => (Idle, vec![NotifySaved(p), ReleaseMemory]),
            (Saving, Event::SaveFinished(Err(m))) => (Idle, vec![NotifyError(m), ReleaseMemory]),
            (Starting, Event::RecordingStarted) => (Recording, vec![]),
            (Starting, Event::RecordingFailed(m)) => (Idle, vec![NotifyError(m), ReleaseMemory]),
            // Print, the record command or GNOME's "Stop sharing" stop a recording,
            // and also one still starting (an escape hatch if GNOME never answers).
            (
                Starting | Recording,
                Event::ScreenshotRequested | Event::RecordRequested | Event::StopRequested,
            ) => (Stopping, vec![StopRecording]),
            (Recording, Event::RecordingFailed(_)) => (Stopping, vec![StopRecording]),
            // A finished recording always ends, whichever state it finds.
            (Starting | Recording | Stopping, Event::RecordingFinished(Ok(p))) => {
                (Idle, vec![NotifyRecorded(p), ReleaseMemory])
            }
            (Starting | Recording | Stopping, Event::RecordingFinished(Err(m))) => {
                (Idle, vec![NotifyError(m), ReleaseMemory])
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

    fn after(events: &[Event]) -> Controller {
        let mut c = Controller::new();
        for e in events {
            c.handle(e.clone());
        }
        c
    }

    fn selecting(mode: Mode) -> Controller {
        let request = match mode {
            Mode::Screenshot => Event::ScreenshotRequested,
            Mode::Record => Event::RecordRequested,
        };
        after(&[request, Event::GrabFinished(Ok(()))])
    }

    fn recording() -> Controller {
        let mut c = selecting(Mode::Record);
        c.handle(Event::Capture(Mode::Record));
        c.handle(Event::RecordingStarted);
        c
    }

    #[test]
    fn print_starts_grab() {
        let mut c = Controller::new();
        assert_eq!(
            c.handle(Event::ScreenshotRequested),
            vec![Effect::StartGrab]
        );
        assert_eq!(c.state(), State::Grabbing(Mode::Screenshot));
    }

    #[test]
    fn grab_ok_shows_overlay() {
        let mut c = after(&[Event::ScreenshotRequested]);
        assert_eq!(
            c.handle(Event::GrabFinished(Ok(()))),
            vec![Effect::ShowOverlay(Mode::Screenshot)]
        );
        assert_eq!(c.state(), State::Selecting);
    }

    #[test]
    fn grab_error_notifies() {
        let mut c = after(&[Event::ScreenshotRequested]);
        assert_eq!(
            c.handle(Event::GrabFinished(Err("denied".into()))),
            vec![Effect::NotifyError("denied".into()), Effect::ReleaseMemory]
        );
        assert_eq!(c.state(), State::Idle);
    }

    #[test]
    fn capture_saves_before_hiding() {
        let mut c = selecting(Mode::Screenshot);
        assert_eq!(
            c.handle(Event::Capture(Mode::Screenshot)),
            vec![Effect::StartSave, Effect::HideOverlay]
        );
        assert_eq!(c.state(), State::Saving);
    }

    #[test]
    fn cancel_hides() {
        let mut c = selecting(Mode::Screenshot);
        assert_eq!(
            c.handle(Event::Cancel),
            vec![Effect::HideOverlay, Effect::ReleaseMemory]
        );
        assert_eq!(c.state(), State::Idle);
    }

    #[test]
    fn save_ok_notifies() {
        let mut c = selecting(Mode::Screenshot);
        c.handle(Event::Capture(Mode::Screenshot));
        let p = PathBuf::from("/p/Screenshots/S.png");
        assert_eq!(
            c.handle(Event::SaveFinished(Ok(Some(p.clone())))),
            vec![Effect::NotifySaved(Some(p)), Effect::ReleaseMemory]
        );
        assert_eq!(c.state(), State::Idle);
    }

    #[test]
    fn save_error_notifies() {
        let mut c = selecting(Mode::Screenshot);
        c.handle(Event::Capture(Mode::Screenshot));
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
        assert_eq!(c.state(), State::Grabbing(Mode::Screenshot));
        c.handle(Event::GrabFinished(Ok(())));
        assert_eq!(c.handle(Event::ScreenshotRequested), vec![]);
        assert_eq!(c.state(), State::Selecting);
        c.handle(Event::Capture(Mode::Screenshot));
        assert_eq!(c.handle(Event::ScreenshotRequested), vec![]);
        assert_eq!(c.state(), State::Saving);
    }

    #[test]
    fn stray_events_are_ignored() {
        let mut c = Controller::new();
        assert_eq!(c.handle(Event::Capture(Mode::Screenshot)), vec![]);
        assert_eq!(c.handle(Event::Cancel), vec![]);
        assert_eq!(c.handle(Event::StopRequested), vec![]);
        assert_eq!(c.handle(Event::RecordingStarted), vec![]);
        assert_eq!(c.state(), State::Idle);
    }

    #[test]
    fn record_hotkey_starts_record_grab() {
        let mut c = Controller::new();
        assert_eq!(c.handle(Event::RecordRequested), vec![Effect::StartGrab]);
        assert_eq!(c.state(), State::Grabbing(Mode::Record));
    }

    #[test]
    fn grab_ok_shows_overlay_in_record_mode() {
        let mut c = after(&[Event::RecordRequested]);
        assert_eq!(
            c.handle(Event::GrabFinished(Ok(()))),
            vec![Effect::ShowOverlay(Mode::Record)]
        );
        assert_eq!(c.state(), State::Selecting);
    }

    #[test]
    fn record_capture_hides_overlay_then_starts() {
        let mut c = selecting(Mode::Record);
        assert_eq!(
            c.handle(Event::Capture(Mode::Record)),
            vec![Effect::HideOverlay, Effect::StartRecording]
        );
        assert_eq!(c.state(), State::Starting);
    }

    #[test]
    fn switching_to_record_in_the_overlay_records() {
        // Opened with Print, switched to record mode with V.
        let mut c = selecting(Mode::Screenshot);
        assert_eq!(
            c.handle(Event::Capture(Mode::Record)),
            vec![Effect::HideOverlay, Effect::StartRecording]
        );
        assert_eq!(c.state(), State::Starting);
    }

    #[test]
    fn recording_started_enters_recording() {
        let mut c = selecting(Mode::Record);
        c.handle(Event::Capture(Mode::Record));
        assert_eq!(c.handle(Event::RecordingStarted), vec![]);
        assert_eq!(c.state(), State::Recording);
    }

    #[test]
    fn record_hotkey_while_recording_stops() {
        let mut c = recording();
        assert_eq!(
            c.handle(Event::RecordRequested),
            vec![Effect::StopRecording]
        );
        assert_eq!(c.state(), State::Stopping);
    }

    #[test]
    fn gnome_stop_finishes_recording() {
        let mut c = recording();
        assert_eq!(c.handle(Event::StopRequested), vec![Effect::StopRecording]);
        assert_eq!(c.state(), State::Stopping);
        let p = PathBuf::from("/v/Screencasts/S.mp4");
        assert_eq!(
            c.handle(Event::RecordingFinished(Ok(p.clone()))),
            vec![Effect::NotifyRecorded(p), Effect::ReleaseMemory]
        );
        assert_eq!(c.state(), State::Idle);
    }

    #[test]
    fn failure_while_recording_notifies() {
        let mut c = recording();
        assert_eq!(
            c.handle(Event::RecordingFailed("disk full".into())),
            vec![Effect::StopRecording]
        );
        assert_eq!(c.state(), State::Stopping);
        assert_eq!(
            c.handle(Event::RecordingFinished(Err("disk full".into()))),
            vec![
                Effect::NotifyError("disk full".into()),
                Effect::ReleaseMemory
            ]
        );
        assert_eq!(c.state(), State::Idle);
    }

    #[test]
    fn start_failure_notifies() {
        let mut c = selecting(Mode::Record);
        c.handle(Event::Capture(Mode::Record));
        assert_eq!(
            c.handle(Event::RecordingFailed("no screen".into())),
            vec![
                Effect::NotifyError("no screen".into()),
                Effect::ReleaseMemory
            ]
        );
        assert_eq!(c.state(), State::Idle);
    }

    #[test]
    fn print_while_recording_stops() {
        let mut c = recording();
        assert_eq!(
            c.handle(Event::ScreenshotRequested),
            vec![Effect::StopRecording]
        );
        assert_eq!(c.state(), State::Stopping);
    }

    fn starting() -> Controller {
        let mut c = selecting(Mode::Record);
        c.handle(Event::Capture(Mode::Record));
        c
    }

    #[test]
    fn stop_while_starting_stops() {
        for e in [
            Event::StopRequested,
            Event::ScreenshotRequested,
            Event::RecordRequested,
        ] {
            let mut c = starting();
            assert_eq!(c.handle(e.clone()), vec![Effect::StopRecording], "{e:?}");
            assert_eq!(c.state(), State::Stopping);
        }
    }

    #[test]
    fn recording_finished_from_recording_ends() {
        let mut c = recording();
        let p = PathBuf::from("/v/S.mp4");
        assert_eq!(
            c.handle(Event::RecordingFinished(Ok(p.clone()))),
            vec![Effect::NotifyRecorded(p), Effect::ReleaseMemory]
        );
        assert_eq!(c.state(), State::Idle);
    }

    #[test]
    fn recording_finished_while_starting_ends() {
        let mut c = starting();
        assert_eq!(
            c.handle(Event::RecordingFinished(Err("no picture".into()))),
            vec![
                Effect::NotifyError("no picture".into()),
                Effect::ReleaseMemory
            ]
        );
        assert_eq!(c.state(), State::Idle);
    }

    #[test]
    fn print_while_stopping_is_ignored() {
        let mut c = recording();
        c.handle(Event::ScreenshotRequested);
        assert_eq!(c.handle(Event::ScreenshotRequested), vec![]);
        assert_eq!(c.handle(Event::RecordRequested), vec![]);
        assert_eq!(c.state(), State::Stopping);
    }

    #[test]
    fn record_key_while_selecting_is_ignored() {
        let mut c = selecting(Mode::Record);
        assert_eq!(c.handle(Event::RecordRequested), vec![]);
        assert_eq!(c.state(), State::Selecting);
    }
}
