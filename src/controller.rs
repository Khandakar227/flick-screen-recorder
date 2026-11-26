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
    /// The recording ended before any picture was recorded, because it was
    /// stopped: nothing to save and nothing to report.
    RecordingCancelled,
    /// Quit Flick (`--quit`, SIGTERM, logout), finishing any capture first.
    QuitRequested,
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
    /// Quit Flick; always the last effect.
    Quit,
}

#[derive(Debug)]
pub struct Controller {
    state: State,
    /// Quit was asked for while a capture was still finishing.
    quit_pending: bool,
}

impl Default for Controller {
    fn default() -> Self {
        Self::new()
    }
}

impl Controller {
    pub fn new() -> Self {
        Self {
            state: State::Idle,
            quit_pending: false,
        }
    }

    pub fn state(&self) -> State {
        self.state
    }

    pub fn handle(&mut self, event: Event) -> Vec<Effect> {
        use Effect::*;
        use State::*;
        let quit = event == Event::QuitRequested;
        let (next, mut effects) = match (self.state, event) {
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
            (Starting | Recording | Stopping, Event::RecordingCancelled) => {
                (Idle, vec![ReleaseMemory])
            }
            // Quitting finishes what can be finished (a recording, a save) first.
            (Idle, Event::QuitRequested) => (Idle, vec![]),
            (Grabbing(_), Event::QuitRequested) => (Idle, vec![ReleaseMemory]),
            (Selecting, Event::QuitRequested) => (Idle, vec![HideOverlay, ReleaseMemory]),
            (Starting | Recording, Event::QuitRequested) => (Stopping, vec![StopRecording]),
            (s, _) => (s, vec![]),
        };
        self.quit_pending |= quit;
        if self.quit_pending && next == Idle {
            effects.push(Quit);
        }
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
    fn cancelled_recording_ends_quietly() {
        for mut c in [starting(), recording()] {
            assert_eq!(
                c.handle(Event::RecordingCancelled),
                vec![Effect::ReleaseMemory]
            );
            assert_eq!(c.state(), State::Idle);
        }
        let mut c = starting();
        c.handle(Event::StopRequested);
        assert_eq!(
            c.handle(Event::RecordingCancelled),
            vec![Effect::ReleaseMemory]
        );
        assert_eq!(c.state(), State::Idle);
    }

    #[test]
    fn quit_when_idle_quits_now() {
        let mut c = Controller::new();
        assert_eq!(c.handle(Event::QuitRequested), vec![Effect::Quit]);
    }

    #[test]
    fn quit_while_selecting_closes_the_overlay_and_quits() {
        let mut c = selecting(Mode::Screenshot);
        assert_eq!(
            c.handle(Event::QuitRequested),
            vec![Effect::HideOverlay, Effect::ReleaseMemory, Effect::Quit]
        );
        assert_eq!(c.state(), State::Idle);
    }

    #[test]
    fn quit_while_recording_finishes_the_file_first() {
        let mut c = recording();
        assert_eq!(c.handle(Event::QuitRequested), vec![Effect::StopRecording]);
        assert_eq!(c.state(), State::Stopping);
        let path = PathBuf::from("/v/a.mp4");
        assert_eq!(
            c.handle(Event::RecordingFinished(Ok(path.clone()))),
            vec![
                Effect::NotifyRecorded(path),
                Effect::ReleaseMemory,
                Effect::Quit
            ]
        );
    }

    #[test]
    fn quit_while_saving_waits_for_the_screenshot() {
        let mut c = selecting(Mode::Screenshot);
        c.handle(Event::Capture(Mode::Screenshot));
        assert_eq!(c.handle(Event::QuitRequested), vec![]);
        assert_eq!(c.state(), State::Saving);
        assert_eq!(
            c.handle(Event::SaveFinished(Ok(None))),
            vec![
                Effect::NotifySaved(None),
                Effect::ReleaseMemory,
                Effect::Quit
            ]
        );
    }

    #[test]
    fn quit_while_stopping_quits_once_finished() {
        let mut c = recording();
        c.handle(Event::StopRequested);
        assert_eq!(c.handle(Event::QuitRequested), vec![]);
        assert_eq!(
            c.handle(Event::RecordingCancelled),
            vec![Effect::ReleaseMemory, Effect::Quit]
        );
    }

    /// Every event the app can send, with representative payloads.
    fn all_events() -> Vec<Event> {
        vec![
            Event::ScreenshotRequested,
            Event::RecordRequested,
            Event::GrabFinished(Ok(())),
            Event::GrabFinished(Err("e".into())),
            Event::Capture(Mode::Screenshot),
            Event::Capture(Mode::Record),
            Event::Cancel,
            Event::SaveFinished(Ok(Some(PathBuf::from("/p.png")))),
            Event::SaveFinished(Err("e".into())),
            Event::RecordingStarted,
            Event::RecordingFailed("e".into()),
            Event::StopRequested,
            Event::RecordingFinished(Ok(PathBuf::from("/v.mp4"))),
            Event::RecordingFinished(Err("e".into())),
            Event::RecordingCancelled,
            Event::QuitRequested,
        ]
    }

    /// What finishing every piece of outstanding work looks like: whatever
    /// state the app is in, these bring it home.
    fn drain() -> Vec<Event> {
        vec![
            Event::Cancel,
            Event::GrabFinished(Err("e".into())),
            Event::SaveFinished(Err("e".into())),
            Event::RecordingFinished(Err("e".into())),
        ]
    }

    /// Runs every event sequence up to `len` long, then `drain`, checking the
    /// controller's promises after each step.
    fn check_all_sequences(len: usize) {
        let events = all_events();
        let n = events.len();
        let total = n.pow(len as u32);
        for code in 0..total {
            let mut seq = Vec::with_capacity(len + 4);
            let mut k = code;
            for _ in 0..len {
                seq.push(events[k % n].clone());
                k /= n;
            }
            seq.extend(drain());
            let mut c = Controller::new();
            let (mut quit_asked, mut quits) = (false, 0);
            for e in &seq {
                let before = c.state();
                quit_asked |= *e == Event::QuitRequested;
                let fx = c.handle(e.clone());
                let after = c.state();
                let releases = fx.iter().filter(|f| **f == Effect::ReleaseMemory).count();
                // Coming back to idle hands memory back exactly once; staying never does.
                let back_home = before != State::Idle && after == State::Idle;
                assert_eq!(releases, usize::from(back_home), "{seq:?} at {e:?}");
                // The overlay is only hidden when leaving the selection.
                if fx.contains(&Effect::HideOverlay) {
                    assert_eq!(before, State::Selecting, "{seq:?} at {e:?}");
                }
                // Only a running recording can be stopped.
                if fx.contains(&Effect::StopRecording) {
                    assert!(
                        matches!(before, State::Starting | State::Recording),
                        "{seq:?} at {e:?}"
                    );
                    assert_eq!(after, State::Stopping, "{seq:?} at {e:?}");
                }
                if fx.contains(&Effect::StartRecording) {
                    assert_eq!(after, State::Starting, "{seq:?} at {e:?}");
                }
                // Quit is the last thing done, and only once idle.
                if let Some(i) = fx.iter().position(|f| *f == Effect::Quit) {
                    assert!(quit_asked, "{seq:?} at {e:?}");
                    assert_eq!(i, fx.len() - 1, "{seq:?} at {e:?}");
                    assert_eq!(after, State::Idle, "{seq:?} at {e:?}");
                    quits += 1;
                    break; // the app is gone
                }
            }
            // Never stuck: everything outstanding finishes and Flick is idle again.
            if quits == 0 {
                assert_eq!(c.state(), State::Idle, "stuck after {seq:?}");
            }
            assert_eq!(quits, usize::from(quit_asked), "quit after {seq:?}");
        }
    }

    #[test]
    fn every_event_sequence_ends_idle_and_keeps_its_promises() {
        for len in 1..=5 {
            check_all_sequences(len);
        }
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
