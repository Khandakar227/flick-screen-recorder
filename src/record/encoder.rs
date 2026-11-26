//! Which H.264 encoder to use: Intel's low-power VA encoder first, then the
//! full VA encoder, then software x264.

use gstreamer as gst;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Encoder {
    VaLowPower,
    Va,
    X264,
}

const VA_PROPERTIES: &str = "rate-control=cqp qpi=24 qpp=26 b-frames=0 key-int-max=60";

impl Encoder {
    pub fn element(&self) -> &'static str {
        match self {
            Encoder::VaLowPower => "vah264lpenc",
            Encoder::Va => "vah264enc",
            Encoder::X264 => "x264enc",
        }
    }

    pub fn properties(&self) -> &'static str {
        match self {
            Encoder::VaLowPower | Encoder::Va => VA_PROPERTIES,
            Encoder::X264 => "speed-preset=veryfast tune=zerolatency key-int-max=60",
        }
    }

    /// VA's converter crops on the GPU from a crop meta; x264's path crops
    /// with `videocrop` instead.
    pub fn crops_with_meta(&self) -> bool {
        matches!(self, Encoder::VaLowPower | Encoder::Va)
    }
}

/// The first encoder `has` reports as installed, in order of preference.
pub fn pick(has: &dyn Fn(&str) -> bool) -> Option<Encoder> {
    [Encoder::VaLowPower, Encoder::Va, Encoder::X264]
        .into_iter()
        .find(|e| has(e.element()))
}

/// `pick` against the GStreamer elements installed on this system.
pub fn pick_installed() -> Option<Encoder> {
    pick(&|name| gst::ElementFactory::find(name).is_some())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pick_prefers_low_power() {
        assert_eq!(
            pick(&|n| matches!(n, "vah264lpenc" | "vah264enc" | "x264enc")),
            Some(Encoder::VaLowPower)
        );
    }

    #[test]
    fn pick_uses_full_va_without_low_power() {
        assert_eq!(
            pick(&|n| matches!(n, "vah264enc" | "x264enc")),
            Some(Encoder::Va)
        );
    }

    #[test]
    fn pick_falls_back_to_x264() {
        assert_eq!(pick(&|n| n == "x264enc"), Some(Encoder::X264));
    }

    #[test]
    fn pick_none_when_nothing_installed() {
        assert_eq!(pick(&|_| false), None);
    }

    #[test]
    fn only_va_encoders_crop_with_meta() {
        assert!(Encoder::VaLowPower.crops_with_meta());
        assert!(Encoder::Va.crops_with_meta());
        assert!(!Encoder::X264.crops_with_meta());
    }
}
