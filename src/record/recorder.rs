//! Records a screen share (or, in tests, a moving test pattern) to an `.mkv`.
//!
//! Two pipelines joined by a small bridge: the source pipeline hands frames to
//! an appsink; the bridge passes the very same buffers to the encode pipeline's
//! appsrc, labelled as system-memory BGRx and carrying a crop meta. VA imports
//! the DMA-BUFs directly (spike S2b), so pixels never pass through the CPU.

use super::audio::AudioPlan;
use super::encoder::Encoder;
use super::pipeline::{encode_with_branches, sound_branches, source_description};
#[cfg(test)]
use super::pipeline::{test_audio_branch, test_source_description, TestTone, FPS};
use super::region::{rescale_crop, Crop};
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use gstreamer_video as gst_video;
use gtk::glib;
use std::cell::{Cell, RefCell};
use std::collections::VecDeque;
use std::os::fd::{AsRawFd, OwnedFd};
use std::path::{Path, PathBuf};
use std::rc::{Rc, Weak};
use std::sync::atomic::{AtomicBool, Ordering};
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
    /// A moving test pattern sending `fps` frames a second, like GNOME while
    /// a video plays (tests only).
    #[cfg(test)]
    TestAt {
        width: u32,
        height: u32,
        fps: u32,
    },
    /// A test pattern that stops sending frames after `frames`, like GNOME
    /// when nothing on screen changes (tests only).
    #[cfg(test)]
    TestIdleAfter {
        width: u32,
        height: u32,
        frames: u32,
    },
    /// A moving test pattern plus test sound sources, by branch name; with
    /// `no_picture`, the pattern never sends a frame (tests only).
    #[cfg(test)]
    TestWithAudio {
        width: u32,
        height: u32,
        branches: Vec<(String, TestTone)>,
        no_picture: bool,
    },
}

#[derive(Debug, Clone, PartialEq)]
pub enum RecorderEvent {
    /// The first frame reached the encoder.
    Started,
    /// The screen share ended on its own (e.g. GNOME's "Stop sharing").
    SourceEnded,
    /// The recording is over.
    Finished(Finished),
}

/// How a recording ended.
#[derive(Debug, Clone, PartialEq)]
pub struct Finished {
    /// The closed `.mkv`, or `None` when no picture was recorded (the empty
    /// file is deleted).
    pub file: Option<PathBuf>,
    /// The file has a sound track.
    pub has_audio: bool,
    /// Why the recording ended early, if it did (the file keeps what was written).
    pub error: Option<String>,
    /// Sound sources that couldn't start and were left out (`desktop`, `mic`).
    pub lost_sound: Vec<String>,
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
    /// Branches that couldn't start and were left out.
    lost_sound: Vec<String>,
    /// What reached the file.
    written: Written,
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
        #[cfg(test)]
        let idle_after = match &source {
            Source::TestIdleAfter { frames, .. } => Some(*frames),
            Source::TestWithAudio {
                no_picture: true, ..
            } => Some(0),
            _ => None,
        };
        let (branches, aac) = match &source {
            #[cfg(test)]
            Source::TestWithAudio { branches, .. } => (
                branches
                    .iter()
                    .map(|(n, tone)| (n.clone(), test_audio_branch(n, *tone)))
                    .collect(),
                "avenc_aac",
            ),
            _ => match &audio {
                Some(plan) => (sound_branches(plan)?, plan.encoder),
                None => (Vec::new(), ""),
            },
        };
        let written = Written::default();
        let (encode, audio_branches, lost_sound) =
            start_encoder(encoder, stream, crop, &out_mkv, branches, aac, &written)?;
        let (source_desc, fd) = match source {
            Source::ScreenShare { fd, node } => {
                (source_description(fd.as_raw_fd(), node), Some(fd))
            }
            #[cfg(test)]
            Source::Test { width, height }
            | Source::TestWithAudio { width, height, .. }
            | Source::TestIdleAfter { width, height, .. } => {
                (test_source_description(width, height, FPS), None)
            }
            #[cfg(test)]
            Source::TestAt { width, height, fps } => {
                (test_source_description(width, height, fps), None)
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
                        // appsrc stamps buffers with the running time as they
                        // arrive. The first frame is stamped at the start
                        // instead, so the picture begins with the sound and
                        // covers any frames skipped before it.
                        let at = if b.started {
                            gst::ClockTime::NONE
                        } else {
                            Some(gst::ClockTime::ZERO)
                        };
                        buf.set_pts(at);
                        buf.set_dts(at);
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
            lost_sound,
            written,
            fd: RefCell::new(fd),
            watches: RefCell::new(Vec::new()),
        });
        watch_buses(&inner)?;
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

    /// How many frames the screen share has sent (tests only).
    #[cfg(test)]
    pub fn frames_sent_for_test(&self) -> u64 {
        self.inner.bridge.lock().map(|b| b.seen as u64).unwrap_or(0)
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

/// Points the file element `name` at `path` (as a property, so quotes,
/// backslashes and spaces in folder names are fine).
pub fn set_location(pipeline: &gst::Pipeline, name: &str, path: &Path) -> Result<(), String> {
    let path = path
        .to_str()
        .ok_or("The recording's folder name isn't valid text.")?;
    pipeline
        .by_name(name)
        .ok_or("Couldn't set up the recording.")?
        .set_property("location", path);
    Ok(())
}

/// Whether any video, and any sound, reached the file.
#[derive(Default, Clone)]
struct Written {
    video: Arc<AtomicBool>,
    audio: Arc<AtomicBool>,
}

/// Notes the first buffer of each track arriving at the muxer.
fn watch_tracks(encode: &gst::Pipeline, written: &Written) {
    let Some(mux) = encode.by_name("mux") else {
        return;
    };
    for pad in mux.sink_pads() {
        let flag = match pad.name() {
            n if n.starts_with("video") => written.video.clone(),
            n if n.starts_with("audio") => written.audio.clone(),
            _ => continue,
        };
        pad.add_probe(gst::PadProbeType::BUFFER, move |_, _| {
            flag.store(true, Ordering::Relaxed);
            gst::PadProbeReturn::Remove
        });
    }
}

/// GStreamer's VA encoders stamp their output as if frames came at a fixed
/// rate, but GNOME sends a frame only when the screen changes. Frames leave
/// the encoder in the order they went in (no B-frames), so each encoded
/// picture gets its own frame's time back, shifted by whatever offset the
/// encoder applies to its output.
fn keep_frame_times(encode: &gst::Pipeline) -> Result<(), String> {
    let enc = encode
        .by_name("video-enc")
        .ok_or("Couldn't set up the recording.")?;
    let (Some(sink), Some(src)) = (enc.static_pad("sink"), enc.static_pad("src")) else {
        return Err("Couldn't set up the recording.".into());
    };
    let times = Arc::new(Mutex::new(VecDeque::<gst::ClockTime>::new()));
    let incoming = times.clone();
    sink.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
        if let Some(pts) = info.buffer().and_then(|b| b.pts()) {
            if let Ok(mut q) = incoming.lock() {
                q.push_back(pts);
            }
        }
        gst::PadProbeReturn::Ok
    });
    let offset = Mutex::new(None::<gst::ClockTime>);
    src.add_probe(gst::PadProbeType::BUFFER, move |_, info| {
        let Some(original) = times.lock().ok().and_then(|mut q| q.pop_front()) else {
            return gst::PadProbeReturn::Ok;
        };
        let Some(buffer) = info.buffer_mut() else {
            return gst::PadProbeReturn::Ok;
        };
        let Some(stamped) = buffer.pts() else {
            return gst::PadProbeReturn::Ok;
        };
        let shift = match offset.lock() {
            Ok(mut o) => *o.get_or_insert(stamped.saturating_sub(original)),
            Err(_) => return gst::PadProbeReturn::Ok,
        };
        let b = buffer.make_mut();
        b.set_pts(original + shift);
        b.set_dts(original + shift);
        b.set_duration(gst::ClockTime::NONE);
        gst::PadProbeReturn::Ok
    });
    Ok(())
}

/// Starts the encoder pipeline. A sound source that can't start (no such
/// device, nothing to link to) is left out and the pipeline built again
/// without it, so the picture is never lost to a sound problem. Returns the
/// pipeline, the sound branches in it and the ones left out.
fn start_encoder(
    encoder: Encoder,
    stream: (u32, u32),
    crop: Crop,
    out: &Path,
    mut branches: Vec<(String, String)>,
    aac: &str,
    written: &Written,
) -> Result<(gst::Pipeline, Vec<String>, Vec<String>), String> {
    let mut lost = Vec::new();
    loop {
        let encode = launch(&encode_with_branches(
            encoder, stream, crop, &branches, aac,
        )?)?;
        set_location(&encode, "file", out)?;
        keep_frame_times(&encode)?;
        watch_tracks(&encode, written);
        if encode.set_state(gst::State::Playing).is_ok() {
            let names = branches.into_iter().map(|(n, _)| n).collect();
            return Ok((encode, names, lost));
        }
        let names: Vec<String> = branches.iter().map(|(n, _)| n.clone()).collect();
        let mut failed = Vec::new();
        let mut other_error = false;
        if let Some(bus) = encode.bus() {
            while let Some(msg) = bus.pop_filtered(&[gst::MessageType::Error]) {
                match msg
                    .src()
                    .and_then(|src| audio_branch_of(&names, src.name().as_str()))
                {
                    Some(branch) if !failed.contains(&branch) => failed.push(branch),
                    Some(_) => {}
                    None => other_error = true,
                }
            }
        }
        let _ = encode.set_state(gst::State::Null);
        if failed.is_empty() {
            if other_error || branches.is_empty() {
                return Err("Couldn't start the encoder.".into());
            }
            // Nothing says which source failed: record without sound.
            failed = names;
        }
        for branch in &failed {
            eprintln!("flick: the {branch} sound source couldn't start; recording without it");
        }
        branches.retain(|(n, _)| !failed.contains(n));
        lost.extend(failed);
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
    let error = inner
        .failure
        .borrow()
        .clone()
        .map(|message| format!("The recording stopped: {message}"));
    // No picture at all: there's nothing worth keeping.
    let file = if inner.written.video.load(Ordering::Relaxed) {
        Some(inner.out.clone())
    } else {
        let _ = std::fs::remove_file(&inner.out);
        None
    };
    (inner.on_event)(RecorderEvent::Finished(Finished {
        file,
        has_audio: inner.written.audio.load(Ordering::Relaxed),
        error,
        lost_sound: inner.lost_sound.clone(),
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::encoder::{pick_installed, Encoder};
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

    /// The recording finished cleanly into `out`.
    fn finished_into(ev: &Events, out: &Path) -> bool {
        matches!(
            ev.borrow().last(),
            Some(RecorderEvent::Finished(f)) if f.file.as_deref() == Some(out) && f.error.is_none()
        )
    }

    /// Decodes `path` and returns (frames, width, height).
    fn decode(path: &Path) -> (u64, i32, i32) {
        let p = gst::parse::launch(
            "filesrc name=in ! matroskademux ! h264parse ! avdec_h264 ! fakesink name=sink",
        )
        .unwrap()
        .downcast::<gst::Pipeline>()
        .unwrap();
        set_location(&p, "in", path).unwrap();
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
        with_source_encoded_by(source, pick_installed().unwrap(), body);
    }

    /// `with_source`, encoding with `encoder`.
    fn with_source_encoded_by(
        source: Source,
        encoder: Encoder,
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
                encoder,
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

    #[test]
    fn a_still_screen_keeps_its_timing_in_the_mp4() {
        // Frames now carry their own times, with gaps while the screen is
        // still; the MP4 must keep them, not squeeze them together.
        let source = Source::TestIdleAfter {
            width: 640,
            height: 360,
            frames: 15,
        };
        with_source(source, |ctx, rec, ev, out| {
            run_until(ctx, Duration::from_millis(2500), || false);
            rec.stop();
            run_until(ctx, Duration::from_secs(10), || finished(ev));
            let mkv = inspect(out, "matroskademux").video.unwrap();
            let mp4 = out.with_extension("mp4");
            crate::record::finalize::remux(out, &mp4, false).unwrap();
            let video = inspect(&mp4, "qtdemux").video.unwrap();
            assert_eq!(video.buffers, mkv.buffers);
            assert!(
                video.span() >= gst::ClockTime::from_mseconds(2200),
                "the MP4 lasts {}",
                video.span()
            );
        });
    }

    /// Records a 20 fps screen for a second with `encoder` and checks
    /// every frame it sent is in the file exactly once.
    fn keeps_every_frame_once(encoder: Encoder) {
        // GNOME sends a frame only when the screen changes, at most 30 a
        // second: a video playing at 20 fps sends 20. Padding to a fixed
        // 30 fps would repeat some of them, and drop others whenever two
        // land in the same 1/30 s slot.
        let source = Source::TestAt {
            width: 640,
            height: 360,
            fps: 20,
        };
        with_source_encoded_by(source, encoder, |ctx, rec, ev, out| {
            run_until(ctx, Duration::from_secs(1), || false);
            rec.stop();
            run_until(ctx, Duration::from_secs(10), || finished(ev));
            assert!(finished_into(ev, out), "{:?}", ev.borrow());
            let sent = rec.frames_sent_for_test();
            let (frames, _, _) = decode(out);
            assert!(sent >= 15, "only {sent} frames sent");
            // Plus the last frame once more at stop, so the video lasts until then.
            assert_eq!(
                frames,
                sent + 1,
                "{encoder:?}: {sent} frames sent, {frames} recorded"
            );
        });
    }

    #[test]
    fn every_frame_the_screen_sends_is_kept_once() {
        // One after the other, so the suite doesn't run two more recordings
        // at once.
        gst::init().unwrap();
        keeps_every_frame_once(pick_installed().unwrap());
        keeps_every_frame_once(Encoder::X264);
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
            assert!(finished_into(ev, out), "{:?}", ev.borrow());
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
            drop(events);
            assert!(finished_into(ev, out), "{:?}", ev.borrow());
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
        branches: Vec<(&str, TestTone)>,
        body: impl FnOnce(&glib::MainContext, &Recorder, &Events, &Path),
    ) {
        with_audio_source(branches, false, body);
    }

    fn with_audio_source(
        branches: Vec<(&str, TestTone)>,
        no_picture: bool,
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
                        .map(|(n, tone)| (n.to_string(), tone))
                        .collect(),
                    no_picture,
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
            vec![
                ("desktop", TestTone::Tone(440)),
                ("mic", TestTone::Tone(880)),
            ],
            |ctx, rec, ev, out| {
                record_two_seconds(ctx, rec, ev);
                assert!(finished_into(ev, out), "{:?}", ev.borrow());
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
        with_audio_recording(
            vec![("desktop", TestTone::Tone(440))],
            |ctx, rec, ev, out| {
                record_two_seconds(ctx, rec, ev);
                let s = inspect(out, "matroskademux");
                let v = s.video.unwrap().first_pts.unwrap().nseconds() as i64;
                let a = s.audio.unwrap().first_pts.unwrap().nseconds() as i64;
                assert!(
                    (v - a).abs() <= 50_000_000,
                    "video starts {v} ns, audio {a} ns"
                );
            },
        );
    }

    #[test]
    fn audio_branch_error_keeps_recording() {
        with_audio_recording(
            vec![
                ("desktop", TestTone::Tone(440)),
                (
                    "mic",
                    TestTone::FailsAfter {
                        freq: 880,
                        buffers: 20,
                    },
                ),
            ],
            |ctx, rec, ev, out| {
                record_two_seconds(ctx, rec, ev);
                assert!(finished_into(ev, out), "{:?}", ev.borrow());
                let s = inspect(out, "matroskademux");
                assert!(s.video.as_ref().unwrap().buffers >= 45, "{s:?}");
                assert!(s.audio.is_some(), "{s:?}");
            },
        );
    }

    #[test]
    fn stop_with_audio_is_prompt() {
        with_audio_recording(
            vec![("desktop", TestTone::Tone(440))],
            |ctx, rec, ev, _out| {
                run_until(ctx, Duration::from_secs(1), || false);
                let t = Instant::now();
                rec.stop();
                run_until(ctx, Duration::from_secs(10), || finished(ev));
                assert!(
                    t.elapsed() < Duration::from_secs(2),
                    "stop took {:?}",
                    t.elapsed()
                );
            },
        );
    }

    #[test]
    fn records_without_audio() {
        with_recording(FULL, |ctx, rec, ev, out| {
            record_two_seconds(ctx, rec, ev);
            assert!(!last_finished(ev).has_audio);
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
        with_source(source, |ctx, _rec, ev, out| {
            run_until(ctx, FIRST_FRAME_TIMEOUT + Duration::from_secs(5), || {
                finished(ev)
            });
            let events = ev.borrow();
            assert!(!events.contains(&RecorderEvent::Started), "{events:?}");
            assert!(
                matches!(events.last(), Some(RecorderEvent::Finished(f)) if f.error.is_some()),
                "{events:?}"
            );
            drop(events);
            assert_eq!(last_finished(ev).file, None);
            assert!(!out.exists(), "the empty file is left behind");
        });
    }

    fn last_finished(ev: &Events) -> Finished {
        match ev.borrow().last() {
            Some(RecorderEvent::Finished(f)) => f.clone(),
            other => panic!("not finished: {other:?}"),
        }
    }

    #[test]
    fn stop_before_first_frame_discards_file() {
        // Print (or GNOME's Stop sharing) right after starting, with sound on.
        with_audio_source(
            vec![("desktop", TestTone::Tone(440))],
            true,
            |ctx, rec, ev, out| {
                run_until(ctx, Duration::from_millis(300), || false);
                let t = Instant::now();
                rec.stop();
                run_until(ctx, Duration::from_secs(10), || finished(ev));
                assert!(t.elapsed() < Duration::from_secs(2), "{:?}", t.elapsed());
                let f = last_finished(ev);
                assert_eq!(f.file, None, "{f:?}");
                assert_eq!(f.error, None, "{f:?}");
                assert!(!out.exists(), "the empty file is left behind");
            },
        );
    }

    #[test]
    fn sound_source_that_cannot_start_is_left_out() {
        // A missing mic must not cost the video or the desktop sound.
        with_audio_recording(
            vec![
                ("desktop", TestTone::Tone(440)),
                ("mic", TestTone::CantStart),
            ],
            |ctx, rec, ev, out| {
                record_two_seconds(ctx, rec, ev);
                let f = last_finished(ev);
                assert_eq!(f.file.as_deref(), Some(out), "{f:?}");
                assert_eq!(f.error, None, "{f:?}");
                assert!(f.has_audio, "{f:?}");
                assert_eq!(f.lost_sound, vec!["mic".to_string()]);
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
    fn recording_goes_on_when_no_sound_source_can_start() {
        with_audio_recording(
            vec![
                ("desktop", TestTone::CantStart),
                ("mic", TestTone::CantStart),
            ],
            |ctx, rec, ev, out| {
                record_two_seconds(ctx, rec, ev);
                let f = last_finished(ev);
                assert_eq!(f.file.as_deref(), Some(out), "{f:?}");
                assert_eq!(f.error, None, "{f:?}");
                assert!(!f.has_audio, "{f:?}");
                assert_eq!(f.lost_sound, vec!["desktop".to_string(), "mic".to_string()]);
                let s = inspect(out, "matroskademux");
                assert!(s.video.as_ref().unwrap().buffers >= 45, "{s:?}");
                assert!(s.audio.is_none(), "{s:?}");
            },
        );
    }

    #[test]
    fn unusual_folder_names_are_recorded_exactly() {
        // Quotes and backslashes used to refuse to record or write elsewhere.
        gst::init().unwrap();
        let ctx = glib::MainContext::new();
        ctx.with_thread_default(|| {
            let tmp = tempfile::tempdir().unwrap();
            let dir = tmp.path().join("Vidéos \"mine\" \\ back");
            std::fs::create_dir_all(&dir).unwrap();
            let out = dir.join("Screencast from 2026-11-26 21-00-00.mkv");
            let events: Events = Rc::new(RefCell::new(Vec::new()));
            let ev = events.clone();
            let rec = Recorder::start(
                Source::Test {
                    width: 640,
                    height: 360,
                },
                (640, 360),
                FULL,
                pick_installed().unwrap(),
                None,
                out.clone(),
                Rc::new(move |e| ev.borrow_mut().push(e)),
            )
            .unwrap();
            record_two_seconds(&ctx, &rec, &events);
            assert!(finished_into(&events, &out), "{:?}", events.borrow());
            assert!(decode(&out).0 >= 45);
        })
        .unwrap();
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
                // The opening is filled with the first clean frame, so the
                // video still starts when the recording did, with the sound.
                let start = inspect(out, "matroskademux")
                    .video
                    .unwrap()
                    .first_pts
                    .unwrap();
                assert!(
                    start <= gst::ClockTime::from_mseconds(50),
                    "video starts at {start}"
                );
            },
        );
    }
}
