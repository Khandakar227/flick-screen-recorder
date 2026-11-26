//! What sound to record: the desktop's own sound and/or a microphone, mixed
//! into one AAC track.

use gstreamer as gst;
use gstreamer::prelude::*;
use serde::{Deserialize, Serialize};

/// A microphone PipeWire offers.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioInput {
    /// PipeWire's `node.name`, used as `pipewiresrc target-object`.
    pub node_name: String,
    /// What people see in the menu (`node.description`).
    pub label: String,
}

/// Which microphone to record.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub enum MicChoice {
    /// Follow GNOME's default input.
    Default,
    /// A specific device, by `node.name`.
    Device(String),
}

/// The sound chosen in the panel.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioChoice {
    pub desktop: bool,
    /// `None`: the mic is off.
    pub mic: Option<MicChoice>,
}

/// What the recorder actually records.
#[derive(Debug, Clone, PartialEq)]
pub struct AudioPlan {
    pub desktop: bool,
    /// `None`: no mic. `Some(None)`: the default input. `Some(Some(name))`: that device.
    pub mic: Option<Option<String>>,
    /// The AAC encoder element.
    pub encoder: &'static str,
}

/// The `target-object` for `choice`; `None` means "the default input",
/// including when a remembered device isn't connected any more.
pub fn mic_target(choice: &MicChoice, inputs: &[AudioInput]) -> Option<String> {
    match choice {
        MicChoice::Default => None,
        MicChoice::Device(name) => inputs
            .iter()
            .any(|i| &i.node_name == name)
            .then(|| name.clone()),
    }
}

/// The first AAC encoder `has` reports as installed.
pub fn aac_encoder(has: &dyn Fn(&str) -> bool) -> Option<&'static str> {
    ["avenc_aac", "voaacenc"].into_iter().find(|e| has(e))
}

/// `aac_encoder` against the GStreamer elements installed on this system.
pub fn installed_aac_encoder() -> Option<&'static str> {
    aac_encoder(&|name| gst::ElementFactory::find(name).is_some())
}

/// The recording's audio, or `None` for a video-only recording (nothing
/// chosen, or no AAC encoder installed).
pub fn plan(
    choice: &AudioChoice,
    inputs: &[AudioInput],
    encoder: Option<&'static str>,
) -> Option<AudioPlan> {
    if !choice.desktop && choice.mic.is_none() {
        return None;
    }
    Some(AudioPlan {
        desktop: choice.desktop,
        mic: choice.mic.as_ref().map(|m| mic_target(m, inputs)),
        encoder: encoder?,
    })
}

/// The microphones PipeWire currently offers.
pub fn list_inputs() -> Vec<AudioInput> {
    let monitor = gst::DeviceMonitor::new();
    monitor.add_filter(Some("Audio/Source"), None);
    if monitor.start().is_err() {
        return Vec::new();
    }
    let inputs = monitor
        .devices()
        .iter()
        .filter_map(|d| {
            let props = d.properties()?;
            let node_name = props.get::<String>("node.name").ok()?;
            let label = props
                .get::<String>("node.description")
                .unwrap_or_else(|_| d.display_name().to_string());
            Some(AudioInput { node_name, label })
        })
        .collect();
    monitor.stop();
    inputs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn builtin() -> AudioInput {
        AudioInput {
            node_name: "alsa_input.builtin".into(),
            label: "Built-in Audio".into(),
        }
    }

    #[test]
    fn mic_target_keeps_present_device() {
        assert_eq!(
            mic_target(
                &MicChoice::Device("alsa_input.builtin".into()),
                &[builtin()]
            ),
            Some("alsa_input.builtin".into())
        );
    }

    #[test]
    fn missing_remembered_mic_falls_back_to_default() {
        assert_eq!(
            mic_target(&MicChoice::Device("usb".into()), &[builtin()]),
            None
        );
    }

    #[test]
    fn default_mic_has_no_target() {
        assert_eq!(mic_target(&MicChoice::Default, &[builtin()]), None);
    }

    #[test]
    fn aac_encoder_prefers_avenc() {
        assert_eq!(
            aac_encoder(&|n| matches!(n, "avenc_aac" | "voaacenc")),
            Some("avenc_aac")
        );
    }

    #[test]
    fn aac_encoder_falls_back_to_voaacenc() {
        assert_eq!(aac_encoder(&|n| n == "voaacenc"), Some("voaacenc"));
    }

    #[test]
    fn aac_encoder_none() {
        assert_eq!(aac_encoder(&|_| false), None);
    }

    #[test]
    fn plan_none_when_both_off() {
        let choice = AudioChoice {
            desktop: false,
            mic: None,
        };
        assert_eq!(plan(&choice, &[builtin()], Some("avenc_aac")), None);
    }

    #[test]
    fn plan_none_without_encoder() {
        let choice = AudioChoice {
            desktop: true,
            mic: Some(MicChoice::Default),
        };
        assert_eq!(plan(&choice, &[builtin()], None), None);
    }

    #[test]
    fn plan_desktop_only() {
        let choice = AudioChoice {
            desktop: true,
            mic: None,
        };
        assert_eq!(
            plan(&choice, &[builtin()], Some("avenc_aac")),
            Some(AudioPlan {
                desktop: true,
                mic: None,
                encoder: "avenc_aac"
            })
        );
    }

    #[test]
    fn plan_pinned_mic() {
        let choice = AudioChoice {
            desktop: false,
            mic: Some(MicChoice::Device("alsa_input.builtin".into())),
        };
        assert_eq!(
            plan(&choice, &[builtin()], Some("voaacenc")),
            Some(AudioPlan {
                desktop: false,
                mic: Some(Some("alsa_input.builtin".into())),
                encoder: "voaacenc"
            })
        );
    }
}
