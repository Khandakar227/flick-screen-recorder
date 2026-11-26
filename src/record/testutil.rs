//! Inspecting recorded files in tests: which streams a container holds, how
//! many buffers each has, and where they start and end.

use gstreamer as gst;
use gstreamer::prelude::*;
use std::path::Path;
use std::sync::{Arc, Mutex};

#[derive(Debug, Clone, Default)]
pub struct StreamInfo {
    pub buffers: u64,
    pub first_pts: Option<gst::ClockTime>,
    pub last_end: Option<gst::ClockTime>,
}

impl StreamInfo {
    pub fn span(&self) -> gst::ClockTime {
        match (self.first_pts, self.last_end) {
            (Some(a), Some(b)) if b > a => b - a,
            _ => gst::ClockTime::ZERO,
        }
    }
}

#[derive(Debug, Default)]
pub struct Streams {
    pub video: Option<StreamInfo>,
    pub audio: Option<StreamInfo>,
}

/// Demuxes `path` with `demuxer` (`matroskademux` or `qtdemux`) and reports each stream.
pub fn inspect(path: &Path, demuxer: &str) -> Streams {
    gst::init().unwrap();
    let pipeline = gst::Pipeline::new();
    let src = gst::ElementFactory::make("filesrc")
        .property("location", path.to_str().unwrap())
        .build()
        .unwrap();
    let demux = gst::ElementFactory::make(demuxer).build().unwrap();
    pipeline.add_many([&src, &demux]).unwrap();
    src.link(&demux).unwrap();
    let streams = Arc::new(Mutex::new(Streams::default()));
    let weak = pipeline.downgrade();
    let st = streams.clone();
    demux.connect_pad_added(move |_, pad| {
        let Some(pipeline) = weak.upgrade() else {
            return;
        };
        let is_video = pad
            .current_caps()
            .or_else(|| Some(pad.query_caps(None)))
            .and_then(|c| c.structure(0).map(|s| s.name().starts_with("video/")))
            .unwrap_or(false);
        {
            let mut s = st.lock().unwrap();
            let slot = if is_video { &mut s.video } else { &mut s.audio };
            slot.get_or_insert_with(StreamInfo::default);
        }
        let queue = gst::ElementFactory::make("queue").build().unwrap();
        let sink = gst::ElementFactory::make("fakesink")
            .property("sync", false)
            .build()
            .unwrap();
        pipeline.add_many([&queue, &sink]).unwrap();
        queue.link(&sink).unwrap();
        queue.sync_state_with_parent().unwrap();
        sink.sync_state_with_parent().unwrap();
        pad.link(&queue.static_pad("sink").unwrap()).unwrap();
        let st = st.clone();
        sink.static_pad("sink")
            .unwrap()
            .add_probe(gst::PadProbeType::BUFFER, move |_, info| {
                if let Some(buf) = info.buffer() {
                    let mut s = st.lock().unwrap();
                    let slot = if is_video {
                        s.video.as_mut()
                    } else {
                        s.audio.as_mut()
                    };
                    if let Some(i) = slot {
                        i.buffers += 1;
                        if let Some(pts) = buf.pts() {
                            i.first_pts = Some(i.first_pts.map_or(pts, |f| f.min(pts)));
                            let end = pts + buf.duration().unwrap_or(gst::ClockTime::ZERO);
                            i.last_end = Some(i.last_end.map_or(end, |l| l.max(end)));
                        }
                    }
                }
                gst::PadProbeReturn::Ok
            });
    });
    pipeline.set_state(gst::State::Playing).unwrap();
    let _ = pipeline.bus().unwrap().timed_pop_filtered(
        gst::ClockTime::from_seconds(20),
        &[gst::MessageType::Eos, gst::MessageType::Error],
    );
    pipeline.set_state(gst::State::Null).unwrap();
    let s = std::mem::take(&mut *streams.lock().unwrap());
    s
}
