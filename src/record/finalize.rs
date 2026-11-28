//! Turning the finished `.mkv` into the `.mp4` people expect, without
//! re-encoding. The `.mkv` is kept if anything goes wrong.

use super::pipeline::remux_description;
use super::recorder::set_location;
use gstreamer as gst;
use gstreamer::prelude::*;
use std::path::{Path, PathBuf};
use std::time::Duration;

/// A remux is given at least this long before it's treated as failed...
const REMUX_MIN_TIME: Duration = Duration::from_secs(60);
/// ...or as long as copying the file at this (slow) rate would take.
const REMUX_SLOWEST_BYTES_PER_S: u64 = 10_000_000;

/// How long a remux of a `bytes`-long file may take.
fn remux_timeout(bytes: u64) -> Duration {
    REMUX_MIN_TIME.max(Duration::from_secs(bytes / REMUX_SLOWEST_BYTES_PER_S))
}

/// Where `mp4mux` keeps the movie data while it writes the index first: next
/// to the output, not in `/tmp` (which may be small, or RAM).
fn faststart_temp(mp4: &Path) -> PathBuf {
    let name = mp4.file_name().unwrap_or_default().to_string_lossy();
    mp4.with_file_name(format!(".{name}.part"))
}

/// Blocking: run with `gio::spawn_blocking`.
pub fn remux(mkv: &Path, mp4: &Path, has_audio: bool) -> Result<(), String> {
    let result = run_remux(mkv, mp4, has_audio);
    match &result {
        Ok(()) => {
            if let Err(e) = std::fs::remove_file(mkv) {
                eprintln!("flick: couldn't delete {}: {e}", mkv.display());
            }
        }
        Err(_) => {
            let _ = std::fs::remove_file(mp4);
            let _ = std::fs::remove_file(faststart_temp(mp4));
        }
    }
    result
}

fn run_remux(mkv: &Path, mp4: &Path, has_audio: bool) -> Result<(), String> {
    let pipeline = gst::parse::launch(&remux_description(has_audio))
        .map_err(|e| format!("Couldn't finish the recording: {e}"))?
        .downcast::<gst::Pipeline>()
        .map_err(|_| "Couldn't finish the recording.".to_string())?;
    set_location(&pipeline, "in", mkv)?;
    set_location(&pipeline, "out", mp4)?;
    let temp = faststart_temp(mp4);
    pipeline
        .by_name("mux")
        .ok_or("Couldn't finish the recording.")?
        .set_property("faststart-file", temp.to_str().unwrap_or_default());
    let bytes = std::fs::metadata(mkv).map(|m| m.len()).unwrap_or(0);
    pipeline
        .set_state(gst::State::Playing)
        .map_err(|_| "Couldn't finish the recording.".to_string())?;
    let bus = pipeline.bus().ok_or("Couldn't finish the recording.")?;
    let msg = bus.timed_pop_filtered(
        gst::ClockTime::from_nseconds(remux_timeout(bytes).as_nanos() as u64),
        &[gst::MessageType::Eos, gst::MessageType::Error],
    );
    let _ = pipeline.set_state(gst::State::Null);
    match msg.as_ref().map(|m| m.view()) {
        Some(gst::MessageView::Eos(_)) if std::fs::metadata(mp4).is_ok_and(|m| m.len() > 0) => {
            Ok(())
        }
        Some(gst::MessageView::Error(e)) => {
            Err(format!("Couldn't finish the recording: {}", e.error()))
        }
        _ => Err("Couldn't finish the recording.".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gstreamer as gst;

    fn run(description: &str) {
        let p = gst::parse::launch(description).unwrap();
        p.set_state(gst::State::Playing).unwrap();
        let _ = p.bus().unwrap().timed_pop_filtered(
            gst::ClockTime::from_seconds(20),
            &[gst::MessageType::Eos, gst::MessageType::Error],
        );
        p.set_state(gst::State::Null).unwrap();
    }

    fn count_mp4_frames(path: &Path) -> u64 {
        let p = gst::parse::launch(
            "filesrc name=in ! qtdemux ! h264parse ! avdec_h264 ! fakesink name=sink",
        )
        .unwrap()
        .downcast::<gst::Pipeline>()
        .unwrap();
        set_location(&p, "in", path).unwrap();
        let n = std::sync::Arc::new(std::sync::atomic::AtomicU64::new(0));
        let c = n.clone();
        p.by_name("sink")
            .unwrap()
            .static_pad("sink")
            .unwrap()
            .add_probe(gst::PadProbeType::BUFFER, move |_, _| {
                c.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                gst::PadProbeReturn::Ok
            });
        p.set_state(gst::State::Playing).unwrap();
        let _ = p.bus().unwrap().timed_pop_filtered(
            gst::ClockTime::from_seconds(20),
            &[gst::MessageType::Eos, gst::MessageType::Error],
        );
        p.set_state(gst::State::Null).unwrap();
        n.load(std::sync::atomic::Ordering::Relaxed)
    }

    #[test]
    fn remux_makes_playable_mp4_and_deletes_mkv() {
        gst::init().unwrap();
        let t = tempfile::tempdir().unwrap();
        let (mkv, mp4) = (t.path().join("a b.mkv"), t.path().join("a b.mp4"));
        run(&format!(
            "videotestsrc num-buffers=60 ! video/x-raw,width=320,height=240,framerate=30/1 ! x264enc ! h264parse ! matroskamux ! filesink location=\"{}\"",
            mkv.display()
        ));
        remux(&mkv, &mp4, false).unwrap();
        assert_eq!(count_mp4_frames(&mp4), 60);
        assert!(!mkv.exists());
    }

    #[test]
    fn remux_handles_unusual_folder_names() {
        gst::init().unwrap();
        let t = tempfile::tempdir().unwrap();
        let dir = t.path().join("Vidéos \"mine\" \\ back");
        std::fs::create_dir_all(&dir).unwrap();
        let (mkv, mp4) = (dir.join("a.mkv"), dir.join("a.mp4"));
        let p = gst::parse::launch(
            "videotestsrc num-buffers=30 ! video/x-raw,width=320,height=240,framerate=30/1 \
             ! x264enc ! h264parse ! matroskamux ! filesink name=out",
        )
        .unwrap()
        .downcast::<gst::Pipeline>()
        .unwrap();
        p.by_name("out")
            .unwrap()
            .set_property("location", mkv.to_str().unwrap());
        p.set_state(gst::State::Playing).unwrap();
        let _ = p.bus().unwrap().timed_pop_filtered(
            gst::ClockTime::from_seconds(20),
            &[gst::MessageType::Eos, gst::MessageType::Error],
        );
        p.set_state(gst::State::Null).unwrap();
        remux(&mkv, &mp4, false).unwrap();
        assert_eq!(count_mp4_frames(&mp4), 30);
        // Nothing is left behind next to it.
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().collect();
        assert_eq!(left.len(), 1, "{left:?}");
    }

    #[test]
    fn remux_timeout_grows_with_the_file() {
        assert_eq!(remux_timeout(0), Duration::from_secs(60));
        assert_eq!(remux_timeout(100_000_000), Duration::from_secs(60));
        // 5 GB at a slow 10 MB/s.
        assert_eq!(remux_timeout(5_000_000_000), Duration::from_secs(500));
    }

    #[test]
    fn faststart_temp_sits_next_to_the_output() {
        assert_eq!(
            faststart_temp(Path::new("/v/Screencast from x.mp4")),
            PathBuf::from("/v/.Screencast from x.mp4.part")
        );
    }

    #[test]
    fn remux_failure_keeps_mkv() {
        gst::init().unwrap();
        let t = tempfile::tempdir().unwrap();
        let (mkv, mp4) = (t.path().join("bad.mkv"), t.path().join("bad.mp4"));
        std::fs::write(&mkv, b"not a matroska file").unwrap();
        assert!(remux(&mkv, &mp4, false).is_err());
        assert!(mkv.exists());
        assert!(!mp4.exists());
    }

    #[test]
    fn remux_with_audio_keeps_both_tracks() {
        gst::init().unwrap();
        let t = tempfile::tempdir().unwrap();
        let (mkv, mp4) = (t.path().join("a.mkv"), t.path().join("a.mp4"));
        run(&format!(
            "videotestsrc num-buffers=60 ! video/x-raw,width=320,height=240,framerate=30/1 ! x264enc ! h264parse ! queue ! mux. \
             audiotestsrc num-buffers=94 ! audio/x-raw,rate=48000,channels=2 ! avenc_aac ! aacparse ! queue ! mux. \
             matroskamux name=mux ! filesink location=\"{}\"",
            mkv.display()
        ));
        remux(&mkv, &mp4, true).unwrap();
        let s = crate::record::testutil::inspect(&mp4, "qtdemux");
        assert_eq!(s.video.as_ref().map(|v| v.buffers), Some(60), "{s:?}");
        assert!(s.audio.as_ref().is_some_and(|a| a.buffers > 0), "{s:?}");
    }

    #[test]
    fn remux_with_audio_and_a_mostly_still_screen() {
        // GNOME sends frames only when the screen changes, so a still screen
        // gives a video frame every half second or so while the sound runs
        // on. The demuxer then fills the sound queue while the muxer waits
        // for the next picture, and with small queues the two lock up.
        gst::init().unwrap();
        let t = tempfile::tempdir().unwrap();
        let (mkv, mp4) = (t.path().join("a.mkv"), t.path().join("a.mp4"));
        run(&format!(
            "videotestsrc num-buffers=20 ! video/x-raw,width=320,height=240,framerate=2/1 ! x264enc ! h264parse ! queue ! mux. \
             audiotestsrc num-buffers=469 ! audio/x-raw,rate=48000,channels=2 ! avenc_aac ! aacparse ! queue ! mux. \
             matroskamux name=mux ! filesink location=\"{}\"",
            mkv.display()
        ));
        let started = std::time::Instant::now();
        remux(&mkv, &mp4, true).unwrap();
        assert!(
            started.elapsed() < Duration::from_secs(10),
            "took {:?}",
            started.elapsed()
        );
        let s = crate::record::testutil::inspect(&mp4, "qtdemux");
        assert_eq!(s.video.as_ref().map(|v| v.buffers), Some(20), "{s:?}");
        assert!(s.audio.as_ref().is_some_and(|a| a.buffers >= 460), "{s:?}");
    }
}
