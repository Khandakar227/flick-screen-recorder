//! GStreamer pipeline descriptions for recording. Pure strings, parsed with
//! `gst::parse::launch` by the recorder and the finalizer.

use super::audio::AudioPlan;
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

fn quoted_text(s: &str) -> Result<String, String> {
    if s.contains('"') {
        return Err("The microphone's name contains a quote character.".into());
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

/// The bridge's appsrc through to the `.mkv`, plus the sound branches. The
/// bridge labels buffers as system-memory BGRx; VA imports their DMA-BUFs
/// anyway (spike S2b). Every audio element is named `audio-…`, so the recorder
/// can tell a lost sound device from a broken recording.
#[cfg(test)]
pub fn encode_description(
    enc: Encoder,
    stream: (u32, u32),
    crop: Crop,
    out: &Path,
    audio: Option<&AudioPlan>,
) -> Result<String, String> {
    match audio {
        Some(plan) => {
            encode_with_branches(enc, stream, crop, out, &sound_branches(plan)?, plan.encoder)
        }
        None => build(enc, stream, crop, out, None),
    }
}

/// The plan's sound sources as `(name, pipeline text)`: `desktop`, then `mic`.
pub fn sound_branches(plan: &AudioPlan) -> Result<Vec<(String, String)>, String> {
    let mut branches = Vec::new();
    if plan.desktop {
        branches.push((
            "desktop".to_string(),
            audio_branch(
                "desktop",
                "stream-properties=\"props,stream.capture.sink=true\"",
            ),
        ));
    }
    if let Some(target) = &plan.mic {
        let target = match target {
            Some(name) => format!("target-object={}", quoted_text(name)?),
            None => String::new(),
        };
        branches.push(("mic".to_string(), audio_branch("mic", &target)));
    }
    Ok(branches)
}

/// The encoder pipeline with these sound branches mixed into one AAC track
/// (`aac` names the encoder); with none, the file has no sound track.
pub fn encode_with_branches(
    enc: Encoder,
    stream: (u32, u32),
    crop: Crop,
    out: &Path,
    branches: &[(String, String)],
    aac: &str,
) -> Result<String, String> {
    let sound =
        (!branches.is_empty()).then(|| (branches.iter().map(|(_, d)| d.clone()).collect(), aac));
    build(enc, stream, crop, out, sound)
}

/// `encode_description` with test tones in place of PipeWire sound (tests only).
#[cfg(test)]
pub fn encode_description_with_test_audio(
    enc: Encoder,
    stream: (u32, u32),
    crop: Crop,
    out: &Path,
    branches: &[String],
) -> Result<String, String> {
    build(
        enc,
        stream,
        crop,
        out,
        Some((branches.to_vec(), "avenc_aac")),
    )
}

/// A test sound source (tests only).
#[cfg(test)]
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum TestTone {
    /// A tone at this frequency.
    Tone(u32),
    /// A tone that fails after this many buffers, like an unplugged device.
    FailsAfter { freq: u32, buffers: u32 },
    /// A source that fails while starting, like a device that isn't there.
    CantStart,
}

/// A test sound branch named `audio-{name}…` (tests only).
#[cfg(test)]
pub fn test_audio_branch(name: &str, tone: TestTone) -> String {
    let (freq, fail) = match tone {
        TestTone::CantStart => {
            return format!(
                "filesrc name=audio-{name} location=/nonexistent/flick-test.wav \
                 ! queue name=audio-{name}-queue ! audio-mix."
            );
        }
        TestTone::Tone(freq) => (freq, String::new()),
        TestTone::FailsAfter { freq, buffers } => (
            freq,
            format!(" ! identity name=audio-{name}-fail error-after={buffers}"),
        ),
    };
    format!(
        "audiotestsrc name=audio-{name} is-live=true freq={freq} ! audio/x-raw,rate=48000,channels=2{fail} \
         ! queue name=audio-{name}-queue ! audio-mix."
    )
}

fn audio_branch(name: &str, source_options: &str) -> String {
    let options = if source_options.is_empty() {
        String::new()
    } else {
        format!(" {source_options}")
    };
    format!(
        "pipewiresrc name=audio-{name}{options} ! audio/x-raw ! audioconvert name=audio-{name}-convert \
         ! audioresample name=audio-{name}-resample ! queue name=audio-{name}-queue ! audio-mix."
    )
}

fn build(
    enc: Encoder,
    stream: (u32, u32),
    crop: Crop,
    out: &Path,
    sound: Option<(Vec<String>, &str)>,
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
    let mut parts = vec![format!(
        "{source} ! {convert} ! {} {} ! h264parse ! queue ! mux.",
        enc.element(),
        enc.properties()
    )];
    if let Some((branches, encoder)) = sound {
        parts.extend(branches);
        parts.push(format!(
            "audiomixer name=audio-mix ! audio/x-raw,rate=48000,channels=2 ! {encoder} bitrate=160000 \
             ! aacparse name=audio-parse ! queue name=audio-out-queue ! mux."
        ));
    }
    parts.push(format!(
        "matroskamux name=mux ! filesink location={}",
        quoted(out)?
    ));
    Ok(parts.join(" "))
}

/// Repackages the finished `.mkv` as an `.mp4` without re-encoding.
pub fn remux_description(input: &Path, output: &Path, has_audio: bool) -> Result<String, String> {
    let (input, output) = (quoted(input)?, quoted(output)?);
    Ok(if has_audio {
        format!(
            "filesrc location={input} ! matroskademux name=demux demux.video_0 ! h264parse ! queue ! mux. \
             demux.audio_0 ! aacparse ! queue ! mux. mp4mux name=mux faststart=true ! filesink location={output}"
        )
    } else {
        format!(
            "filesrc location={input} ! matroskademux ! h264parse ! queue ! mux. \
             mp4mux name=mux faststart=true ! filesink location={output}"
        )
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::record::audio::AudioPlan;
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
    const VA_VIDEO: &str = r#"appsrc name=src is-live=true format=time do-timestamp=true caps="video/x-raw,format=BGRx,width=1920,height=1080,framerate=0/1" ! vapostproc ! video/x-raw(memory:VAMemory),format=NV12,width=1280,height=720 ! videorate ! video/x-raw(memory:VAMemory),framerate=30/1 ! vah264lpenc rate-control=cqp qpi=24 qpp=26 b-frames=0 key-int-max=60 ! h264parse ! queue ! mux."#;
    const DESKTOP: &str = r#"pipewiresrc name=audio-desktop stream-properties="props,stream.capture.sink=true" ! audio/x-raw ! audioconvert name=audio-desktop-convert ! audioresample name=audio-desktop-resample ! queue name=audio-desktop-queue ! audio-mix."#;
    const MIXER: &str = "audiomixer name=audio-mix ! audio/x-raw,rate=48000,channels=2 ! avenc_aac bitrate=160000 ! aacparse name=audio-parse ! queue name=audio-out-queue ! mux.";

    fn plan(desktop: bool, mic: Option<Option<&str>>) -> AudioPlan {
        AudioPlan {
            desktop,
            mic: mic.map(|m| m.map(str::to_string)),
            encoder: "avenc_aac",
        }
    }

    #[test]
    fn encode_description_va_exact() {
        assert_eq!(
            encode_description(
                Encoder::VaLowPower,
                (1920, 1080),
                CROP,
                Path::new("/v/a b.mkv"),
                None
            )
            .unwrap(),
            format!(r#"{VA_VIDEO} matroskamux name=mux ! filesink location="/v/a b.mkv""#)
        );
    }

    #[test]
    fn encode_description_x264_crops_with_videocrop() {
        assert_eq!(
            encode_description(
                Encoder::X264,
                (1920, 1080),
                CROP,
                Path::new("/v/a.mkv"),
                None
            )
            .unwrap(),
            r#"appsrc name=src is-live=true format=time do-timestamp=true caps="video/x-raw,format=BGRx,width=1920,height=1080,framerate=0/1" ! videocrop left=320 top=180 right=320 bottom=180 ! videoconvert ! video/x-raw,format=I420 ! videorate ! video/x-raw,framerate=30/1 ! x264enc speed-preset=veryfast tune=zerolatency key-int-max=60 ! h264parse ! queue ! mux. matroskamux name=mux ! filesink location="/v/a.mkv""#
        );
    }

    #[test]
    fn encode_description_desktop_and_default_mic_exact() {
        let mic = r#"pipewiresrc name=audio-mic ! audio/x-raw ! audioconvert name=audio-mic-convert ! audioresample name=audio-mic-resample ! queue name=audio-mic-queue ! audio-mix."#;
        assert_eq!(
            encode_description(
                Encoder::VaLowPower,
                (1920, 1080),
                CROP,
                Path::new("/v/a.mkv"),
                Some(&plan(true, Some(None)))
            )
            .unwrap(),
            format!(
                r#"{VA_VIDEO} {DESKTOP} {mic} {MIXER} matroskamux name=mux ! filesink location="/v/a.mkv""#
            )
        );
    }

    #[test]
    fn encode_description_pinned_mic_exact() {
        let mic = r#"pipewiresrc name=audio-mic target-object="alsa_input.builtin" ! audio/x-raw ! audioconvert name=audio-mic-convert ! audioresample name=audio-mic-resample ! queue name=audio-mic-queue ! audio-mix."#;
        assert_eq!(
            encode_description(
                Encoder::VaLowPower,
                (1920, 1080),
                CROP,
                Path::new("/v/a.mkv"),
                Some(&plan(false, Some(Some("alsa_input.builtin"))))
            )
            .unwrap(),
            format!(
                r#"{VA_VIDEO} {mic} {MIXER} matroskamux name=mux ! filesink location="/v/a.mkv""#
            )
        );
    }

    #[test]
    fn encode_description_without_audio_has_no_mixer() {
        let d = encode_description(
            Encoder::VaLowPower,
            (1920, 1080),
            CROP,
            Path::new("/v/a.mkv"),
            None,
        )
        .unwrap();
        assert!(!d.contains("audiomixer"));
    }

    #[test]
    fn encode_description_rejects_quote_in_target() {
        let p = plan(false, Some(Some("bad\"mic")));
        assert!(encode_description(
            Encoder::VaLowPower,
            (1920, 1080),
            CROP,
            Path::new("/v/a.mkv"),
            Some(&p)
        )
        .is_err());
    }

    #[test]
    fn encode_description_rejects_quote_in_path() {
        assert!(encode_description(
            Encoder::VaLowPower,
            (1920, 1080),
            CROP,
            Path::new("/v/a\"b.mkv"),
            None
        )
        .is_err());
    }

    #[test]
    fn remux_description_exact() {
        assert_eq!(
            remux_description(Path::new("/v/a b.mkv"), Path::new("/v/a b.mp4"), false).unwrap(),
            r#"filesrc location="/v/a b.mkv" ! matroskademux ! h264parse ! queue ! mux. mp4mux name=mux faststart=true ! filesink location="/v/a b.mp4""#
        );
    }

    #[test]
    fn remux_with_audio_exact() {
        assert_eq!(
            remux_description(Path::new("/v/a.mkv"), Path::new("/v/a.mp4"), true).unwrap(),
            r#"filesrc location="/v/a.mkv" ! matroskademux name=demux demux.video_0 ! h264parse ! queue ! mux. demux.audio_0 ! aacparse ! queue ! mux. mp4mux name=mux faststart=true ! filesink location="/v/a.mp4""#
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
    fn test_audio_branch_exact() {
        assert_eq!(
            test_audio_branch("mic", TestTone::FailsAfter { freq: 440, buffers: 20 }),
            "audiotestsrc name=audio-mic is-live=true freq=440 ! audio/x-raw,rate=48000,channels=2 ! identity name=audio-mic-fail error-after=20 ! queue name=audio-mic-queue ! audio-mix."
        );
    }

    #[test]
    fn descriptions_with_audio_parse() {
        gst::init().unwrap();
        let tmp = tempfile::tempdir().unwrap();
        let mkv = tmp.path().join("a.mkv");
        let full = Crop {
            x: 0,
            y: 0,
            w: 640,
            h: 360,
        };
        let branches = vec![
            test_audio_branch("desktop", TestTone::Tone(440)),
            test_audio_branch(
                "mic",
                TestTone::FailsAfter {
                    freq: 880,
                    buffers: 5,
                },
            ),
        ];
        for d in [
            encode_description(Encoder::X264, (640, 360), full, &mkv, None).unwrap(),
            encode_description_with_test_audio(Encoder::X264, (640, 360), full, &mkv, &branches)
                .unwrap(),
            remux_description(&mkv, &tmp.path().join("a.mp4"), true).unwrap(),
            remux_description(&mkv, &tmp.path().join("a.mp4"), false).unwrap(),
            test_source_description(640, 360),
        ] {
            assert!(gst::parse::launch(&d).is_ok(), "{d}");
        }
    }
}
