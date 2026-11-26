//! Records a screen share (or, in tests, a moving test pattern) to an `.mkv`.
//!
//! Two pipelines joined by a small bridge: the source pipeline hands frames to
//! an appsink; the bridge passes the very same buffers to the encode pipeline's
//! appsrc, labelled as system-memory BGRx and carrying a crop meta. VA imports
//! the DMA-BUFs directly (spike S2b), so pixels never pass through the CPU.

use super::audio::AudioPlan;
use super::encoder::Encoder;
use super::pipeline::{encode_description, source_description};
#[cfg(test)]
use super::pipeline::{
    encode_description_with_test_audio, test_audio_branch, test_source_description,
};
use super::region::{rescale_crop, Crop};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use gstreamer_video as gst_video;
use gtk::glib;
use std::cell::{Cell, RefCell};
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::PathBuf;
use std::rc::{Rc, Weak};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

pub enum Source {
    ScreenShare {
        fd: OwnedFd,
        node: u32,
    },
    /// A moving test pattern (tests only).
    #[cfg(test)]
    Test {
        width: u32,
        height: u32,
    },
    /// A moving test pattern plus test tones as sound sources (tests only):
    /// `(name, frequency, fail after this many buffers)`.
    /// A test pattern that stops sending frames after `frames`, like GNOME
    /// when nothing on screen changes (tests only).
    #[cfg(test)]
    TestIdleAfter {
        width: u32,
        height: u32,
        frames: u32,
    },
    #[cfg(test)]
    TestWithAudio {
        width: u32,
        height: u32,
        branches: Vec<(String, u32, Option<u32>)>,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum RecorderEvent {
    /// The first frame reached the encoder.
    Started,
    /// The screen share ended on its own (e.g. GNOME's "Stop sharing").
    SourceEnded,
    /// The `.mkv` is closed; `Err` if writing failed (the file keeps what was written).
    Finished(Result<PathBuf, String>),
}

/// How long `stop` waits for the encoder to flush before closing anyway.
const STOP_TIMEOUT: Duration = Duration::from_secs(5);
/// If no picture arrives this long after starting, the recording fails
/// instead of waiting forever.
#[cfg(not(test))]
pub const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(10);
#[cfg(test)]
pub const FIRST_FRAME_TIMEOUT: Duration = Duration::from_secs(1);
/// GNOME sends no frames while the screen is still. After this long without
/// one, the last frame is sent again so the video keeps its true length.
const KEEPALIVE: Duration = Duration::from_millis(500);
/// How often the keep-alive check runs.
const KEEPALIVE_CHECK: Duration = Duration::from_millis(250);
/// Bus message the bridge posts when the first frame has been pushed.
const STARTED: &str = "flick-recording-started";

/// State shared with the bridge, which runs on a GStreamer streaming thread.
struct Bridge {
    crop: Crop,
    size: (u32, u32),
    crops_with_meta: bool,
    started: bool,
    /// Frames arriving before this are dropped (a closing window is fading out).
    skip_until: Option<Instant>,
    /// The last frame pushed, for keep-alive and the final frame at stop.
    last: Option<gst::Buffer>,
    last_push: Option<Instant>,
    /// Tests: ignore frames after this many, like a still screen.
    #[cfg(test)]
    idle_after: Option<u32>,
    #[cfg(test)]
    seen: u32,
    /// Tests: when the bridge was made, and how long until its first push.
    #[cfg(test)]
    created: Instant,
    #[cfg(test)]
    first_push_after: Option<Duration>,
}

struct Inner {
    source: gst::Pipeline,
    encode: gst::Pipeline,
    appsrc: gst_app::AppSrc,
    bridge: Arc<Mutex<Bridge>>,
    out: PathBuf,
    on_event: Rc<dyn Fn(RecorderEvent)>,
    started: Cell<bool>,
    stopping: Cell<bool>,
    source_ended: Cell<bool>,
    finished: Cell<bool>,
    failure: RefCell<Option<String>>,
    /// Sound sources by branch name (`desktop`, `mic`), each `audio-{name}…`.
    audio_branches: Vec<String>,
    /// Branches whose device failed and were ended early.
    silenced: RefCell<Vec<String>>,
    /// The PipeWire connection; closed once the recording is finished.
    fd: RefCell<Option<OwnedFd>>,
    watches: RefCell<Vec<gst::bus::BusWatchGuard>>,
}

impl Drop for Inner {
    fn drop(&mut self) {
        let _ = self.source.set_state(gst::State::Null);
        let _ = self.encode.set_state(gst::State::Null);
    }
}

pub struct Recorder {
    inner: Rc<Inner>,
}

fn launch(description: &str) -> Result<gst::Pipeline, String> {
    gst::parse::launch(description)
        .map_err(|e| format!("Couldn't set up the recording: {e}"))?
        .downcast::<gst::Pipeline>()
        .map_err(|_| "Couldn't set up the recording.".to_string())
}

fn caps_size(caps: &gst::CapsRef) -> Option<(u32, u32)> {
    let s = caps.structure(0)?;
    Some((
        s.get::<i32>("width").ok()? as u32,
        s.get::<i32>("height").ok()? as u32,
    ))
}

fn bgrx_caps((w, h): (u32, u32)) -> gst::Caps {
    gst::Caps::builder("video/x-raw")
        .field("format", "BGRx")
        .field("width", w as i32)
        .field("height", h as i32)
        .field("framerate", gst::Fraction::new(0, 1))
        .build()
}

impl Recorder {
    pub fn start(
        source: Source,
        stream: (u32, u32),
        crop: Crop,
        encoder: Encoder,
        audio: Option<AudioPlan>,
        out_mkv: PathBuf,
        on_event: Rc<dyn Fn(RecorderEvent)>,
    ) -> Result<Recorder, String> {
        let mut audio_branches = Vec::new();
        if let Some(plan) = &audio {
            if plan.desktop {
                audio_branches.push("desktop".to_string());
            }
            if plan.mic.is_some() {
                audio_branches.push("mic".to_string());
            }
        }
        #[cfg(test)]
        let idle_after = match &source {
            Source::TestIdleAfter { frames, .. } => Some(*frames),
            _ => None,
        };
        let encode_desc = match &source {
            #[cfg(test)]
            Source::TestWithAudio { branches, .. } => {
                audio_branches = branches.iter().map(|(n, _, _)| n.clone()).collect();
                let b: Vec<String> = branches
                    .iter()
                    .map(|(n, f, e)| test_audio_branch(n, *f, *e))
                    .collect();
                encode_description_with_test_audio(encoder, stream, crop, &out_mkv, &b)?
            }
            _ => encode_description(encoder, stream, crop, &out_mkv, audio.as_ref())?,
        };
        let encode = launch(&encode_desc)?;
        let (source_desc, fd) = match source {
            Source::ScreenShare { fd, node } => {
                (source_description(fd.as_raw_fd(), node), Some(fd))
            }
            #[cfg(test)]
            Source::Test { width, height }
            | Source::TestWithAudio { width, height, .. }
            | Source::TestIdleAfter { width, height, .. } => {
                (test_source_description(width, height), None)
            }
        };
        let source = launch(&source_desc)?;
        let appsrc = encode
            .by_name("src")
            .and_downcast::<gst_app::AppSrc>()
            .ok_or("Couldn't set up the recording.")?;
        let sink = source
            .by_name("sink")
            .and_downcast::<gst_app::AppSink>()
            .ok_or("Couldn't set up the recording.")?;

        let bridge = Arc::new(Mutex::new(Bridge {
            crop,
            size: stream,
            crops_with_meta: encoder.crops_with_meta(),
            started: false,
            skip_until: None,
            last: None,
            last_push: None,
            #[cfg(test)]
            idle_after,
            #[cfg(test)]
            seen: 0,
            #[cfg(test)]
            created: Instant::now(),
            #[cfg(test)]
            first_push_after: None,
        }));
        let to = appsrc.clone();
        let keepalive_bridge = bridge.clone();
        sink.set_callbacks(
            gst_app::AppSinkCallbacks::builder()
                .new_sample(move |s| {
                    let sample = s.pull_sample().map_err(|_| gst::FlowError::Eos)?;
                    let mut buffer = sample.buffer_owned().ok_or(gst::FlowError::Error)?;
                    let first = {
                        let mut b = bridge.lock().map_err(|_| gst::FlowError::Error)?;
                        if b.skip_until.is_some_and(|t| Instant::now() < t) {
                            return Ok(gst::FlowSuccess::Ok);
                        }
                        #[cfg(test)]
                        {
                            b.seen += 1;
                            if b.idle_after.is_some_and(|n| b.seen > n) {
                                return Ok(gst::FlowSuccess::Ok);
                            }
                        }
                        if let Some(size) = sample.caps().and_then(caps_size) {
                            if size != b.size {
                                b.crop = rescale_crop(b.crop, b.size, size);
                                b.size = size;
                                to.set_caps(Some(&bgrx_caps(size)));
                            }
                        }
                        let buf = buffer.make_mut();
                        // appsrc stamps buffers with the running time as they arrive.
                        buf.set_pts(gst::ClockTime::NONE);
                        buf.set_dts(gst::ClockTime::NONE);
                        if b.crops_with_meta {
                            let c = b.crop;
                            match buf.meta_mut::<gst_video::VideoCropMeta>() {
                                Some(mut meta) => meta.set_rect((c.x, c.y, c.w, c.h)),
                                None => {
                                    gst_video::VideoCropMeta::add(buf, (c.x, c.y, c.w, c.h));
                                }
                            }
                        }
                        b.last = Some(buffer.clone());
                        b.last_push = Some(Instant::now());
                        #[cfg(test)]
                        if b.first_push_after.is_none() {
                            b.first_push_after = Some(b.created.elapsed());
                        }
                        !std::mem::replace(&mut b.started, true)
                    };
                    to.push_buffer(buffer)?;
                    if first {
                        let msg =
                            gst::message::Application::builder(gst::Structure::new_empty(STARTED))
                                .src(&to)
                                .build();
                        let _ = to.post_message(msg);
                    }
                    Ok(gst::FlowSuccess::Ok)
                })
                .build(),
        );

        let inner = Rc::new(Inner {
            source,
            encode,
            appsrc,
            bridge: keepalive_bridge,
            out: out_mkv,
            on_event,
            started: Cell::new(false),
            stopping: Cell::new(false),
            source_ended: Cell::new(false),
            finished: Cell::new(false),
            failure: RefCell::new(None),
            audio_branches,
            silenced: RefCell::new(Vec::new()),
            fd: RefCell::new(fd),
            watches: RefCell::new(Vec::new()),
        });
        watch_buses(&inner)?;
        inner
            .encode
            .set_state(gst::State::Playing)
            .map_err(|_| "Couldn't start the encoder.".to_string())?;
        inner
            .source
            .set_state(gst::State::Playing)
            .map_err(|_| "Couldn't read the screen.".to_string())?;
        // No picture at all (a stuck stream): fail rather than wait forever.
        let weak = Rc::downgrade(&inner);
        glib::MainContext::ref_thread_default().spawn_local(async move {
            glib::timeout_future(FIRST_FRAME_TIMEOUT).await;
            if let Some(inner) = weak.upgrade() {
                if !inner.started.get() && !inner.finished.get() {
                    inner.failure.borrow_mut().get_or_insert_with(|| {
                        "GNOME didn't send any picture of the screen.".into()
                    });
                    stop(&inner);
                }
            }
        });
        // Runs on the caller's main context (the app's, or a test's own).
        let weak = Rc::downgrade(&inner);
        glib::MainContext::ref_thread_default().spawn_local(async move {
            loop {
                glib::timeout_future(KEEPALIVE_CHECK).await;
                let Some(inner) = weak.upgrade() else { break };
                if inner.stopping.get() || inner.finished.get() {
                    break;
                }
                let stale = inner
                    .bridge
                    .lock()
                    .map(|b| b.last_push.is_some_and(|t| t.elapsed() >= KEEPALIVE))
                    .unwrap_or(false);
                if stale {
                    push_last_again(&inner);
                }
            }
        });
        Ok(Recorder { inner })
    }

    /// Drops frames for `d` from now: GNOME's screen picker, if it was just
    /// shown, is still fading out.
    pub fn skip_initial(&self, d: Duration) {
        if let Ok(mut b) = self.inner.bridge.lock() {
            b.skip_until = Some(Instant::now() + d);
        }
    }

    /// Finishes the recording: stops reading the screen, flushes the encoder
    /// and closes the file, then reports `Finished`. Safe to call repeatedly.
    pub fn stop(&self) {
        stop(&self.inner);
    }

    /// How long after start the first frame was accepted (tests only).
    #[cfg(test)]
    pub fn first_push_after_for_test(&self) -> Option<Duration> {
        self.inner.bridge.lock().ok()?.first_push_after
    }

    /// Simulates the screen share ending on its own.
    #[cfg(test)]
    pub fn end_source_for_test(&self) {
        self.inner.source.send_event(gst::event::Eos::new());
    }

    /// Simulates Flick being killed: both pipelines stop without flushing.
    #[cfg(test)]
    pub fn kill_for_test(&self) {
        let _ = self.inner.source.set_state(gst::State::Null);
        let _ = self.inner.encode.set_state(gst::State::Null);
    }
}

fn watch_buses(inner: &Rc<Inner>) -> Result<(), String> {
    let weak: Weak<Inner> = Rc::downgrade(inner);
    let source_watch = inner
        .source
        .bus()
        .ok_or("Couldn't watch the screen share.")?
        .add_watch_local(move |_, msg| {
            let Some(inner) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            if matches!(
                msg.view(),
                gst::MessageView::Eos(_) | gst::MessageView::Error(_)
            ) {
                if !inner.stopping.get() && !inner.source_ended.replace(true) {
                    (inner.on_event)(RecorderEvent::SourceEnded);
                }
                stop(&inner);
            }
            glib::ControlFlow::Continue
        })
        .map_err(|e| e.to_string())?;

    let weak: Weak<Inner> = Rc::downgrade(inner);
    let encode_watch = inner
        .encode
        .bus()
        .ok_or("Couldn't watch the encoder.")?
        .add_watch_local(move |_, msg| {
            let Some(inner) = weak.upgrade() else {
                return glib::ControlFlow::Break;
            };
            match msg.view() {
                gst::MessageView::Application(a)
                    if a.structure().is_some_and(|s| s.name() == STARTED) =>
                {
                    if !inner.started.replace(true) {
                        (inner.on_event)(RecorderEvent::Started);
                    }
                }
                gst::MessageView::Eos(_) => finish(&inner),
                gst::MessageView::Error(e) => {
                    let lost = msg.src().and_then(|src| {
                        audio_branch_of(&inner.audio_branches, src.name().as_str())
                    });
                    if let Some(branch) = lost {
                        // A sound device went away: that source goes silent, the recording goes on.
                        eprintln!("flick: lost the {branch} sound source: {}", e.error());
                        silence(&inner, &branch);
                    } else {
                        inner
                            .failure
                            .borrow_mut()
                            .get_or_insert_with(|| e.error().to_string());
                        // An errored pipeline sends no EOS: close what was written now.
                        finish(&inner);
                    }
                }
                _ => {}
            }
            glib::ControlFlow::Continue
        })
        .map_err(|e| e.to_string())?;
    inner
        .watches
        .borrow_mut()
        .extend([source_watch, encode_watch]);
    Ok(())
}

/// The sound branch an element belongs to: `audio-mic`, `audio-mic-convert`…
/// belong to `mic`. Shared elements (the mixer, the AAC encoder) belong to none.
fn audio_branch_of(branches: &[String], element: &str) -> Option<String> {
    let rest = element.strip_prefix("audio-")?;
    branches
        .iter()
        .find(|b| rest == b.as_str() || rest.starts_with(&format!("{b}-")))
        .cloned()
}

/// Ends a failed sound branch at the mixer, so mixing (and stopping) carries on without it.
fn silence(inner: &Rc<Inner>, branch: &str) {
    if inner.silenced.borrow().iter().any(|b| b == branch) {
        return;
    }
    inner.silenced.borrow_mut().push(branch.to_string());
    let mixer_pad = inner
        .encode
        .by_name(&format!("audio-{branch}-queue"))
        .and_then(|q| q.static_pad("src"))
        .and_then(|p| p.peer());
    if let Some(pad) = mixer_pad {
        pad.send_event(gst::event::Eos::new());
    }
}

/// Sends the last frame again, stamped now, so a still screen keeps counting
/// toward the video's length.
fn push_last_again(inner: &Inner) {
    let copy = {
        let Ok(mut b) = inner.bridge.lock() else {
            return;
        };
        let Some(last) = b.last.as_ref() else { return };
        let mut copy = last.copy();
        {
            let buf = copy.make_mut();
            buf.set_pts(gst::ClockTime::NONE);
            buf.set_dts(gst::ClockTime::NONE);
        }
        b.last_push = Some(Instant::now());
        copy
    };
    let _ = inner.appsrc.push_buffer(copy);
}

fn stop(inner: &Rc<Inner>) {
    if inner.stopping.replace(true) || inner.finished.get() {
        return;
    }
    let _ = inner.source.set_state(gst::State::Null);
    // The video ends when stop was pressed, even if the screen was still.
    push_last_again(inner);
    let _ = inner.appsrc.end_of_stream();
    // Live sound sources never end on their own; end them so the file can close.
    for branch in &inner.audio_branches {
        if !inner.silenced.borrow().contains(branch) {
            if let Some(src) = inner.encode.by_name(&format!("audio-{branch}")) {
                src.send_event(gst::event::Eos::new());
            }
        }
    }
    let weak = Rc::downgrade(inner);
    glib::MainContext::ref_thread_default().spawn_local(async move {
        glib::timeout_future(STOP_TIMEOUT).await;
        if let Some(inner) = weak.upgrade() {
            finish(&inner);
        }
    });
}

fn finish(inner: &Rc<Inner>) {
    if inner.finished.replace(true) {
        return;
    }
    let _ = inner.source.set_state(gst::State::Null);
    let _ = inner.encode.set_state(gst::State::Null);
    inner.fd.borrow_mut().take();
    let result = match inner.failure.borrow().clone() {
        Some(message) => Err(format!("The recording stopped: {message}")),
        None => Ok(inner.out.clone()),
    };
    (inner.on_event)(RecorderEvent::Finished(result));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::encoder::pick_installed;
    use crate::record::region::Crop;
    use crate::record::testutil::inspect;
    use gstreamer as gst;
    use gtk::glib;
    use std::cell::RefCell;
    use std::path::Path;
    use std::rc::Rc;
    use std::time::{Duration, Instant};

    type Events = Rc<RefCell<Vec<RecorderEvent>>>;

    fn run_until(ctx: &glib::MainContext, max: Duration, done: impl Fn() -> bool) {
        let t = Instant::now();
        while !done() && t.elapsed() < max {
            while ctx.iteration(false) {}
            std::thread::sleep(Duration::from_millis(5));
        }
    }

    fn finished(ev: &Events) -> bool {
        ev.borrow()
            .iter()
            .any(|e| matches!(e, RecorderEvent::Finished(_)))
    }

    /// Decodes `path` and returns (frames, width, height).
    fn decode(path: &Path) -> (u64, i32, i32) {
        let p = gst::parse::launch(&format!(
            "filesrc location=\"{}\" ! matroskademux ! h264parse ! avdec_h264 ! fakesink name=sink",
            path.display()
        ))
        .unwrap()
        .downcast::<gst::Pipeline>()
        .unwrap();
        let count = std::sync::Arc::new(std::sync::Mutex::new((0u64, 0i32, 0i32)));
        let c = count.clone();
        let pad = p.by_name("sink").unwrap().static_pad("sink").unwrap();
        pad.add_probe(gst::PadProbeType::BUFFER, move |pad, _| {
            let mut c = c.lock().unwrap();
            c.0 += 1;
            if let Some(s) = pad
                .current_caps()
                .and_then(|caps| caps.structure(0).map(|s| s.to_owned()))
            {
                c.1 = s.get("width").unwrap_or(0);
                c.2 = s.get("height").unwrap_or(0);
            }
            gst::PadProbeReturn::Ok
        });
        p.set_state(gst::State::Playing).unwrap();
        let _ = p.bus().unwrap().timed_pop_filtered(
            gst::ClockTime::from_seconds(10),
            &[gst::MessageType::Eos, gst::MessageType::Error],
        );
        p.set_state(gst::State::Null).unwrap();
        let c = *count.lock().unwrap();
        c
    }

    /// Starts a test-source recording on a fresh main context and runs `body`.
    fn with_source(
        source: Source,
        body: impl FnOnce(&glib::MainContext, &Recorder, &Events, &Path),
    ) {
        gst::init().unwrap();
        let ctx = glib::MainContext::new();
        ctx.with_thread_default(|| {
            let tmp = tempfile::tempdir().unwrap();
            let out = tmp.path().join("rec.mkv");
            let events: Events = Rc::new(RefCell::new(Vec::new()));
            let ev = events.clone();
            let rec = Recorder::start(
                source,
                (640, 360),
                FULL,
                pick_installed().unwrap(),
                None,
                out.clone(),
                Rc::new(move |e| ev.borrow_mut().push(e)),
            )
            .unwrap();
            body(&ctx, &rec, &events, &out);
        })
        .unwrap();
    }

    #[test]
    fn still_screen_at_the_end_is_kept() {
        // GNOME sends no frames while nothing on screen changes.
        let source = Source::TestIdleAfter {
            width: 640,
            height: 360,
            frames: 15,
        };
        with_source(source, |ctx, rec, ev, out| {
            run_until(ctx, Duration::from_millis(2500), || false);
            rec.stop();
            run_until(ctx, Duration::from_secs(10), || finished(ev));
            let video = inspect(out, "matroskademux").video.unwrap();
            assert!(
                video.span() >= gst::ClockTime::from_mseconds(2200),
                "video lasts {}",
                video.span()
            );
        });
    }

    fn with_recording(
        crop: Crop,
        body: impl FnOnce(&glib::MainContext, &Recorder, &Events, &Path),
    ) {
        gst::init().unwrap();
        let ctx = glib::MainContext::new();
        ctx.with_thread_default(|| {
            let tmp = tempfile::tempdir().unwrap();
            let out = tmp.path().join("rec.mkv");
            let events: Events = Rc::new(RefCell::new(Vec::new()));
            let ev = events.clone();
            let rec = Recorder::start(
                Source::Test {
                    width: 640,
                    height: 360,
                },
                (640, 360),
                crop,
                pick_installed().unwrap(),
                None,
                out.clone(),
                Rc::new(move |e| ev.borrow_mut().push(e)),
            )
            .unwrap();
            body(&ctx, &rec, &events, &out);
        })
        .unwrap();
    }

    const FULL: Crop = Crop {
        x: 0,
        y: 0,
        w: 640,
        h: 360,
    };

    #[test]
    fn records_test_source_to_decodable_mkv() {
        with_recording(FULL, |ctx, rec, ev, out| {
            run_until(ctx, Duration::from_secs(2), || false);
            assert_eq!(ev.borrow().first(), Some(&RecorderEvent::Started));
            rec.stop();
            run_until(ctx, Duration::from_secs(10), || finished(ev));
            assert_eq!(
                ev.borrow().last(),
                Some(&RecorderEvent::Finished(Ok(out.to_path_buf())))
            );
            let (frames, w, h) = decode(out);
            assert!(frames >= 45, "only {frames} frames");
            assert_eq!((w, h), (640, 360));
        });
    }

    #[test]
    fn crop_meta_sets_output_size() {
        with_recording(
            Crop {
                x: 160,
                y: 90,
                w: 320,
                h: 180,
            },
            |ctx, rec, ev, out| {
                run_until(ctx, Duration::from_secs(1), || false);
                rec.stop();
                run_until(ctx, Duration::from_secs(10), || finished(ev));
                let (_, w, h) = decode(out);
                assert_eq!((w, h), (320, 180));
            },
        );
    }

    #[test]
    fn source_end_finalizes_file() {
        with_recording(FULL, |ctx, rec, ev, out| {
            run_until(ctx, Duration::from_secs(1), || false);
            rec.end_source_for_test();
            run_until(ctx, Duration::from_secs(10), || finished(ev));
            let events = ev.borrow();
            assert!(events.contains(&RecorderEvent::SourceEnded), "{events:?}");
            assert_eq!(
                events.last(),
                Some(&RecorderEvent::Finished(Ok(out.to_path_buf())))
            );
            drop(events);
            assert!(decode(out).0 >= 15);
        });
    }

    #[test]
    fn abrupt_stop_leaves_decodable_mkv() {
        with_recording(FULL, |ctx, rec, _ev, out| {
            run_until(ctx, Duration::from_secs(2), || false);
            rec.kill_for_test();
            let (frames, _, _) = decode(out);
            assert!(frames >= 30, "only {frames} frames");
        });
    }

    #[test]
    fn stop_twice_is_harmless() {
        with_recording(FULL, |ctx, rec, ev, _out| {
            run_until(ctx, Duration::from_secs(1), || false);
            rec.stop();
            rec.stop();
            run_until(ctx, Duration::from_secs(10), || finished(ev));
            let n = ev
                .borrow()
                .iter()
                .filter(|e| matches!(e, RecorderEvent::Finished(_)))
                .count();
            assert_eq!(n, 1);
        });
    }

    fn with_audio_recording(
        branches: Vec<(&str, u32, Option<u32>)>,
        body: impl FnOnce(&glib::MainContext, &Recorder, &Events, &Path),
    ) {
        gst::init().unwrap();
        let ctx = glib::MainContext::new();
        ctx.with_thread_default(|| {
            let tmp = tempfile::tempdir().unwrap();
            let out = tmp.path().join("rec.mkv");
            let events: Events = Rc::new(RefCell::new(Vec::new()));
            let ev = events.clone();
            let rec = Recorder::start(
                Source::TestWithAudio {
                    width: 640,
                    height: 360,
                    branches: branches
                        .into_iter()
                        .map(|(n, f, e)| (n.to_string(), f, e))
                        .collect(),
                },
                (640, 360),
                FULL,
                pick_installed().unwrap(),
                None,
                out.clone(),
                Rc::new(move |e| ev.borrow_mut().push(e)),
            )
            .unwrap();
            body(&ctx, &rec, &events, &out);
        })
        .unwrap();
    }

    fn record_two_seconds(ctx: &glib::MainContext, rec: &Recorder, ev: &Events) {
        run_until(ctx, Duration::from_secs(2), || false);
        rec.stop();
        run_until(ctx, Duration::from_secs(10), || finished(ev));
    }

    #[test]
    fn records_with_two_audio_sources() {
        with_audio_recording(
            vec![("desktop", 440, None), ("mic", 880, None)],
            |ctx, rec, ev, out| {
                record_two_seconds(ctx, rec, ev);
                assert_eq!(
                    ev.borrow().last(),
                    Some(&RecorderEvent::Finished(Ok(out.to_path_buf())))
                );
                let s = inspect(out, "matroskademux");
                assert!(s.video.as_ref().unwrap().buffers >= 45, "{s:?}");
                assert!(
                    s.audio.as_ref().unwrap().span() >= gst::ClockTime::from_mseconds(1800),
                    "{s:?}"
                );
            },
        );
    }

    #[test]
    fn av_start_times_align() {
        with_audio_recording(vec![("desktop", 440, None)], |ctx, rec, ev, out| {
            record_two_seconds(ctx, rec, ev);
            let s = inspect(out, "matroskademux");
            let v = s.video.unwrap().first_pts.unwrap().nseconds() as i64;
            let a = s.audio.unwrap().first_pts.unwrap().nseconds() as i64;
            assert!(
                (v - a).abs() <= 50_000_000,
                "video starts {v} ns, audio {a} ns"
            );
        });
    }

    #[test]
    fn audio_branch_error_keeps_recording() {
        with_audio_recording(
            vec![("desktop", 440, None), ("mic", 880, Some(20))],
            |ctx, rec, ev, out| {
                record_two_seconds(ctx, rec, ev);
                assert_eq!(
                    ev.borrow().last(),
                    Some(&RecorderEvent::Finished(Ok(out.to_path_buf())))
                );
                let s = inspect(out, "matroskademux");
                assert!(s.video.as_ref().unwrap().buffers >= 45, "{s:?}");
                assert!(s.audio.is_some(), "{s:?}");
            },
        );
    }

    #[test]
    fn stop_with_audio_is_prompt() {
        with_audio_recording(vec![("desktop", 440, None)], |ctx, rec, ev, _out| {
            run_until(ctx, Duration::from_secs(1), || false);
            let t = Instant::now();
            rec.stop();
            run_until(ctx, Duration::from_secs(10), || finished(ev));
            assert!(
                t.elapsed() < Duration::from_secs(2),
                "stop took {:?}",
                t.elapsed()
            );
        });
    }

    #[test]
    fn records_without_audio() {
        with_recording(FULL, |ctx, rec, ev, out| {
            record_two_seconds(ctx, rec, ev);
            let s = inspect(out, "matroskademux");
            assert!(s.video.is_some());
            assert!(s.audio.is_none(), "{s:?}");
        });
    }

    #[test]
    fn no_picture_fails_instead_of_waiting() {
        let source = Source::TestIdleAfter {
            width: 640,
            height: 360,
            frames: 0,
        };
        with_source(source, |ctx, _rec, ev, _out| {
            run_until(ctx, FIRST_FRAME_TIMEOUT + Duration::from_secs(5), || {
                finished(ev)
            });
            let events = ev.borrow();
            assert!(!events.contains(&RecorderEvent::Started), "{events:?}");
            assert!(
                matches!(events.last(), Some(RecorderEvent::Finished(Err(_)))),
                "{events:?}"
            );
        });
    }

    #[test]
    fn initial_frames_can_be_skipped() {
        with_source(
            Source::Test {
                width: 640,
                height: 360,
            },
            |ctx, rec, ev, out| {
                rec.skip_initial(Duration::from_millis(500));
                run_until(ctx, Duration::from_secs(2), || false);
                let first = rec.first_push_after_for_test().unwrap();
                assert!(
                    first >= Duration::from_millis(450),
                    "first frame accepted after {first:?}"
                );
                rec.stop();
                run_until(ctx, Duration::from_secs(10), || finished(ev));
                // The opening is filled with the first clean frame, so the video is still full length.
                assert!(inspect(out, "matroskademux").video.unwrap().buffers >= 45);
            },
        );
    }
}
