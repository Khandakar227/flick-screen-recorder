//! GStreamer pipeline descriptions for recording. Pure strings, parsed with
//! `gst::parse::launch` by the recorder and the finalizer.

use super::encoder::Encoder;
use super::region::Crop;
use std::path::Path;

/// Frame rate of every recording.
pub const FPS: u32 = 30;

fn quoted(path: &Path) -> Result<String, String> {
    let s = path
        .to_str()
        .ok_or("The recording path isn't valid text.")?;
    if s.contains('"') {
        return Err("The recording path contains a quote character.".into());
    }
    Ok(format!("\"{s}\""))
}

/// GNOME's screen share as linear DMA-BUFs, handed to the bridge's appsink.
pub fn source_description(fd: i32, node: u32) -> String {
    format!(
        "pipewiresrc fd={fd} path={node} always-copy=false ! video/x-raw(memory:DMABuf),max-framerate={FPS}/1 \
         ! appsink name=sink sync=false max-buffers=2 drop=true"
    )
}

/// A moving test pattern in place of the screen share (tests only).
#[cfg(test)]
pub fn test_source_description(w: u32, h: u32) -> String {
    format!(
        "videotestsrc is-live=true pattern=ball ! video/x-raw,format=BGRx,width={w},height={h},framerate={FPS}/1 \
         ! appsink name=sink sync=false max-buffers=2 drop=true"
    )
}

/// The bridge's appsrc through to the `.mkv`. The bridge labels buffers as
/// system-memory BGRx; VA imports their DMA-BUFs anyway (spike S2b).
pub fn encode_description(
    enc: Encoder,
    stream: (u32, u32),
    crop: Crop,
    out: &Path,
) -> Result<String, String> {
    let (sw, sh) = stream;
    let source = format!(
        "appsrc name=src is-live=true format=time do-timestamp=true \
         caps=\"video/x-raw,format=BGRx,width={sw},height={sh},framerate=0/1\""
    );
    let convert = if enc.crops_with_meta() {
        format!(
            "vapostproc ! video/x-raw(memory:VAMemory),format=NV12,width={},height={} ! videorate \
             ! video/x-raw(memory:VAMemory),framerate={FPS}/1",
            crop.w, crop.h
        )
    } else {
        let right = sw.saturating_sub(crop.x + crop.w);
        let bottom = sh.saturating_sub(crop.y + crop.h);
        format!(
            "videocrop left={} top={} right={right} bottom={bottom} ! videoconvert ! video/x-raw,format=I420 \
             ! videorate ! video/x-raw,framerate={FPS}/1",
            crop.x, crop.y
        )
    };
    Ok(format!(
        "{source} ! {convert} ! {} {} ! h264parse ! matroskamux ! filesink location={}",
        enc.element(),
        enc.properties(),
        quoted(out)?
    ))
}

/// Repackages the finished `.mkv` as an `.mp4` without re-encoding.
pub fn remux_description(input: &Path, output: &Path) -> Result<String, String> {
    Ok(format!(
        "filesrc location={} ! matroskademux ! h264parse ! mp4mux faststart=true ! filesink location={}",
        quoted(input)?,
        quoted(output)?
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::encoder::Encoder;
    use crate::record::region::Crop;
    use gstreamer as gst;
    use std::path::Path;

    const CROP: Crop = Crop {
        x: 320,
        y: 180,
        w: 1280,
        h: 720,
    };

    #[test]
    fn encode_description_va_exact() {
        assert_eq!(
            encode_description(
                Encoder::VaLowPower,
                (1920, 1080),
                CROP,
                Path::new("/v/a b.mkv")
            )
            .unwrap(),
            r#"appsrc name=src is-live=true format=time do-timestamp=true caps="video/x-raw,format=BGRx,width=1920,height=1080,framerate=0/1" ! vapostproc ! video/x-raw(memory:VAMemory),format=NV12,width=1280,height=720 ! videorate ! video/x-raw(memory:VAMemory),framerate=30/1 ! vah264lpenc rate-control=cqp qpi=24 qpp=26 b-frames=0 key-int-max=60 ! h264parse ! matroskamux ! filesink location="/v/a b.mkv""#
        );
    }

    #[test]
    fn encode_description_x264_crops_with_videocrop() {
        assert_eq!(
            encode_description(Encoder::X264, (1920, 1080), CROP, Path::new("/v/a.mkv")).unwrap(),
            r#"appsrc name=src is-live=true format=time do-timestamp=true caps="video/x-raw,format=BGRx,width=1920,height=1080,framerate=0/1" ! videocrop left=320 top=180 right=320 bottom=180 ! videoconvert ! video/x-raw,format=I420 ! videorate ! video/x-raw,framerate=30/1 ! x264enc speed-preset=veryfast tune=zerolatency key-int-max=60 ! h264parse ! matroskamux ! filesink location="/v/a.mkv""#
        );
    }

    #[test]
    fn encode_description_rejects_quote_in_path() {
        assert!(encode_description(
            Encoder::VaLowPower,
            (1920, 1080),
            CROP,
            Path::new("/v/a\"b.mkv")
        )
        .is_err());
    }

    #[test]
    fn remux_description_exact() {
        assert_eq!(
            remux_description(Path::new("/v/a b.mkv"), Path::new("/v/a b.mp4")).unwrap(),
            r#"filesrc location="/v/a b.mkv" ! matroskademux ! h264parse ! mp4mux faststart=true ! filesink location="/v/a b.mp4""#
        );
    }

    #[test]
    fn source_descriptions_exact() {
        assert_eq!(
            source_description(42, 77),
            "pipewiresrc fd=42 path=77 always-copy=false ! video/x-raw(memory:DMABuf),max-framerate=30/1 ! appsink name=sink sync=false max-buffers=2 drop=true"
        );
        assert_eq!(
            test_source_description(640, 360),
            "videotestsrc is-live=true pattern=ball ! video/x-raw,format=BGRx,width=640,height=360,framerate=30/1 ! appsink name=sink sync=false max-buffers=2 drop=true"
        );
    }

    #[test]
    fn descriptions_parse() {
        gst::init().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let mkv = tmp.path().join("a.mkv");
        for d in [
            encode_description(
                Encoder::X264,
                (640, 360),
                Crop {
                    x: 0,
                    y: 0,
                    w: 640,
                    h: 360,
                },
                &mkv,
            )
            .unwrap(),
            remux_description(&mkv, &tmp.path().join("a.mp4")).unwrap(),
            test_source_description(640, 360),
        ] {
            assert!(gst::parse::launch(&d).is_ok(), "{d}");
        }
    }
}
