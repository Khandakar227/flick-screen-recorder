//! Turning the finished `.mkv` into the `.mp4` people expect, without
//! re-encoding. The `.mkv` is kept if anything goes wrong.

use super::pipeline::remux_description;
use gstreamer as gst;
use gstreamer::prelude::*;
use std::path::Path;

/// The longest a remux may take before it's treated as failed.
const REMUX_TIMEOUT_S: u64 = 300;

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
        }
    }
    result
}

fn run_remux(mkv: &Path, mp4: &Path, has_audio: bool) -> Result<(), String> {
    let pipeline = gst::parse::launch(&remux_description(mkv, mp4, has_audio)?)
        .map_err(|e| format!("Couldn't finish the recording: {e}"))?;
    pipeline
        .set_state(gst::State::Playing)
        .map_err(|_| "Couldn't finish the recording.".to_string())?;
    let bus = pipeline.bus().ok_or("Couldn't finish the recording.")?;
    let msg = bus.timed_pop_filtered(
        gst::ClockTime::from_seconds(REMUX_TIMEOUT_S),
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
    use std::path::Path;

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
        let p = gst::parse::launch(&format!(
            "filesrc location=\"{}\" ! qtdemux ! h264parse ! avdec_h264 ! fakesink name=sink",
            path.display()
        ))
        .unwrap()
        .downcast::<gst::Pipeline>()
        .unwrap();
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
}
