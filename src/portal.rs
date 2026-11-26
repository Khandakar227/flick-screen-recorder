//! GNOME's ScreenCast portal: one frozen frame for the overlay, fast
//! (~60 ms with a restore token), silent, and without the pointer. GNOME's
//! orange "sharing" pill is in the frame; the user accepted that (spike S7).
//! Also the screen share a recording reads from (`ScreenShare`).

use crate::image::RgbaImage;
use ashpd::desktop::screencast::{CursorMode, Screencast, SourceType};
use ashpd::desktop::{PersistMode, Session};
use ashpd::WindowIdentifier;
use futures_util::StreamExt;
use gstreamer as gst;
use gstreamer::prelude::*;
use gstreamer_app as gst_app;
use gtk::{gio, glib};
use std::os::fd::{AsRawFd, OwnedFd};
use std::rc::Rc;
use std::time::{Duration, Instant};

/// How long to wait for GNOME's first frame before giving up.
const FRAME_TIMEOUT: Duration = Duration::from_secs(5);

pub struct Grab {
    pub image: RgbaImage,
    /// A new restore token to remember, if GNOME issued one.
    pub token: Option<String>,
    /// The shared monitor's logical position, if GNOME reported it.
    pub stream_origin: Option<(i32, i32)>,
}

/// A failed screen share. GNOME's restore tokens are single-use, so a token
/// issued before the failure is passed back to be remembered.
#[derive(Debug)]
pub struct StartError {
    pub message: String,
    pub token: Option<String>,
}

/// GNOME draws the pointer into the frames when Show Pointer is on.
pub fn cursor_mode(pointer: bool) -> CursorMode {
    if pointer {
        CursorMode::Embedded
    } else {
        CursorMode::Hidden
    }
}

/// Copies `h` rows of `w` RGBA pixels out of a buffer whose rows are `stride` bytes.
pub fn pack_rgba(w: u32, h: u32, stride: usize, data: &[u8]) -> Result<RgbaImage, String> {
    let row = w as usize * 4;
    let needed = if h == 0 {
        0
    } else {
        stride * (h as usize - 1) + row
    };
    if stride < row || data.len() < needed {
        return Err("GNOME sent an incomplete frame.".into());
    }
    let mut out = Vec::with_capacity(row * h as usize);
    for y in 0..h as usize {
        out.extend_from_slice(&data[y * stride..y * stride + row]);
    }
    Ok(RgbaImage {
        width: w,
        height: h,
        data: out,
    })
}

/// An open ScreenCast session on the remembered monitor. GNOME shows its
/// orange sharing pill for as long as it's open.
pub struct ScreenShare {
    session: Rc<Session<'static, Screencast<'static>>>,
    fd: Option<OwnedFd>,
    closed_watch: Option<glib::JoinHandle<()>>,
    pub node: u32,
    /// The shared monitor's logical position, if GNOME reported it.
    pub origin: Option<(i32, i32)>,
    /// A new restore token to remember, if GNOME issued one.
    pub token: Option<String>,
}

impl ScreenShare {
    /// Starts sharing the remembered monitor. Without a valid `token`, GNOME
    /// shows its screen picker first.
    pub async fn start(
        token: Option<String>,
        cursor: CursorMode,
    ) -> Result<ScreenShare, StartError> {
        let fail = |message: String, token: Option<String>| StartError { message, token };
        let proxy = Screencast::new()
            .await
            .map_err(|e| fail(describe(e), None))?;
        let session = proxy
            .create_session()
            .await
            .map_err(|e| fail(describe(e), None))?;
        let opened = open(&proxy, &session, cursor, token).await;
        match opened {
            Ok((fd, node, origin, token)) => Ok(ScreenShare {
                session: Rc::new(session),
                fd: Some(fd),
                closed_watch: None,
                node,
                origin,
                token,
            }),
            Err(e) => {
                let _ = session.close().await;
                Err(e)
            }
        }
    }

    /// The PipeWire connection for this share (once).
    pub fn take_fd(&mut self) -> Option<OwnedFd> {
        self.fd.take()
    }

    /// Calls `f` if GNOME closes the share ("Stop sharing" in the top bar).
    pub fn on_closed(&mut self, f: impl FnOnce() + 'static) {
        let session = self.session.clone();
        self.closed_watch = Some(glib::MainContext::default().spawn_local(async move {
            if let Ok(mut closed) = session.receive_closed().await {
                if closed.next().await.is_some() {
                    f();
                }
            }
        }));
    }

    pub async fn close(self) {
        if let Some(watch) = self.closed_watch {
            watch.abort();
        }
        if let Err(e) = self.session.close().await {
            eprintln!("flick: couldn't close the screen-share session: {e}");
        }
    }
}

async fn open(
    proxy: &Screencast<'static>,
    session: &Session<'static, Screencast<'static>>,
    cursor: CursorMode,
    token: Option<String>,
) -> Result<(OwnedFd, u32, Option<(i32, i32)>, Option<String>), StartError> {
    let fail = |message: String, token: Option<String>| StartError { message, token };
    proxy
        .select_sources(
            session,
            cursor,
            SourceType::Monitor.into(),
            false,
            token.as_deref(),
            PersistMode::ExplicitlyRevoked,
        )
        .await
        .map_err(|e| fail(describe(e), None))?;
    let response = proxy
        .start(session, &WindowIdentifier::default())
        .await
        .and_then(|r| r.response())
        .map_err(|e| fail(describe(e), None))?;
    let new_token = response.restore_token().map(str::to_string);
    let stream = response
        .streams()
        .first()
        .cloned()
        .ok_or_else(|| fail("GNOME didn't share a screen.".into(), new_token.clone()))?;
    let fd = proxy
        .open_pipe_wire_remote(session)
        .await
        .map_err(|e| fail(describe(e), new_token.clone()))?;
    Ok((fd, stream.pipe_wire_node_id(), stream.position(), new_token))
}

/// Grabs one frame of the remembered monitor, without the pointer.
pub async fn grab_screen(token: Option<String>) -> Result<Grab, StartError> {
    let mut share = ScreenShare::start(token, CursorMode::Hidden).await?;
    let node = share.node;
    let frame = match share.take_fd() {
        Some(fd) => gio::spawn_blocking(move || first_frame(fd, node))
            .await
            .unwrap_or_else(|_| Err("Reading the screen failed unexpectedly.".to_string())),
        None => Err("Couldn't read the screen.".to_string()),
    };
    let (token, origin) = (share.token.clone(), share.origin);
    share.close().await;
    match frame {
        Ok(image) => Ok(Grab {
            image,
            token,
            stream_origin: origin,
        }),
        Err(message) => Err(StartError { message, token }),
    }
}

/// Pulls the first frame of PipeWire node `node` as RGBA.
fn first_frame(fd: OwnedFd, node: u32) -> Result<RgbaImage, String> {
    let description = format!(
        "pipewiresrc fd={} path={node} always-copy=true ! videoconvert ! video/x-raw,format=RGBA \
         ! appsink name=sink max-buffers=1 drop=true sync=false",
        fd.as_raw_fd()
    );
    let pipeline = gst::parse::launch(&description)
        .map_err(|e| format!("Couldn't read the screen: {e}"))?
        .downcast::<gst::Pipeline>()
        .map_err(|_| "Couldn't read the screen.".to_string())?;
    let result = pull_frame(&pipeline);
    let _ = pipeline.set_state(gst::State::Null);
    drop(fd); // pipewiresrc keeps its own copy; close ours only once it has stopped.
    result
}

fn pull_frame(pipeline: &gst::Pipeline) -> Result<RgbaImage, String> {
    let sink = pipeline
        .by_name("sink")
        .and_downcast::<gst_app::AppSink>()
        .ok_or("Couldn't read the screen.")?;
    pipeline
        .set_state(gst::State::Playing)
        .map_err(|e| format!("Couldn't read the screen: {e}"))?;
    let bus = pipeline.bus().ok_or("Couldn't read the screen.")?;
    let start = Instant::now();
    let sample = loop {
        if let Some(sample) = sink.try_pull_sample(gst::ClockTime::from_mseconds(100)) {
            break sample;
        }
        if let Some(msg) = bus.pop_filtered(&[gst::MessageType::Error]) {
            if let gst::MessageView::Error(err) = msg.view() {
                return Err(format!("Couldn't read the screen: {}", err.error()));
            }
        }
        if start.elapsed() > FRAME_TIMEOUT {
            return Err("GNOME didn't send a frame of the screen.".into());
        }
    };
    let caps = sample
        .caps()
        .ok_or("GNOME sent a frame without a format.")?;
    let s = caps
        .structure(0)
        .ok_or("GNOME sent a frame without a format.")?;
    let w = s.get::<i32>("width").map_err(|e| e.to_string())? as u32;
    let h = s.get::<i32>("height").map_err(|e| e.to_string())? as u32;
    let buffer = sample.buffer().ok_or("GNOME sent an empty frame.")?;
    let map = buffer.map_readable().map_err(|e| e.to_string())?;
    let stride = if h > 0 && map.size() % h as usize == 0 {
        map.size() / h as usize
    } else {
        w as usize * 4
    };
    pack_rgba(w, h, stride, map.as_slice())
}

fn describe(e: ashpd::Error) -> String {
    match e {
        ashpd::Error::Response(ashpd::desktop::ResponseError::Cancelled) => {
            "GNOME didn't allow Flick to capture the screen.".to_string()
        }
        other => format!("GNOME couldn't capture the screen: {other}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pack_rgba_drops_row_padding() {
        // 2×2 image, rows padded to 12 bytes.
        let data = [
            1, 2, 3, 4, 5, 6, 7, 8, 0, 0, 0, 0, 9, 10, 11, 12, 13, 14, 15, 16, 0, 0, 0, 0,
        ];
        let img = pack_rgba(2, 2, 12, &data).unwrap();
        assert_eq!((img.width, img.height), (2, 2));
        assert_eq!(
            img.data,
            vec![1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16]
        );
    }

    #[test]
    fn cursor_mode_follows_pointer_toggle() {
        assert_eq!(cursor_mode(true), CursorMode::Embedded);
        assert_eq!(cursor_mode(false), CursorMode::Hidden);
    }

    #[test]
    fn pack_rgba_rejects_short_buffer() {
        assert!(pack_rgba(2, 2, 8, &[0; 12]).is_err());
    }
}
