//! Global develop parameters (the "Basic" and "Presence" panels).
//!
//! Each parameter has a stable serialised name (it is written into sidecars, so never
//! rename one), a range, and a default. All values are unitless and resolution independent.

use serde::{Deserialize, Serialize};

macro_rules! params {
    ($( $(#[$doc:meta])* $variant:ident = $key:literal, $min:expr, $max:expr, $default:expr; )*) => {
        /// A global develop parameter.
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
        pub enum Param {
            $( $(#[$doc])* #[serde(rename = $key)] $variant, )*
        }

        impl Param {
            /// Every parameter, in panel order.
            pub const ALL: &'static [Param] = &[$(Param::$variant),*];

            /// Stable name used in sidecar files.
            #[must_use]
            pub const fn key(self) -> &'static str {
                match self { $(Param::$variant => $key,)* }
            }

            /// Allowed range, inclusive.
            #[must_use]
            pub const fn range(self) -> (f32, f32) {
                match self { $(Param::$variant => ($min, $max),)* }
            }

            /// Value of an untouched photo.
            #[must_use]
            pub const fn default_value(self) -> f32 {
                match self { $(Param::$variant => $default,)* }
            }
        }
    };
}

params! {
    /// White balance: blue (−1) to amber (+1), relative to the as-shot balance.
    Temperature = "temperature", -1.0, 1.0, 0.0;
    /// White balance: green (−1) to magenta (+1), relative to the as-shot balance.
    Tint = "tint", -1.0, 1.0, 0.0;
    /// Exposure in stops.
    Exposure = "exposure", -5.0, 5.0, 0.0;
    /// Global contrast around mid grey.
    Contrast = "contrast", -1.0, 1.0, 0.0;
    /// Brightness of the brightest tones.
    Highlights = "highlights", -1.0, 1.0, 0.0;
    /// Brightness of the darkest tones.
    Shadows = "shadows", -1.0, 1.0, 0.0;
    /// White point.
    Whites = "whites", -1.0, 1.0, 0.0;
    /// Black point.
    Blacks = "blacks", -1.0, 1.0, 0.0;
    /// Fine detail contrast.
    Texture = "texture", -1.0, 1.0, 0.0;
    /// Mid-frequency local contrast.
    Clarity = "clarity", -1.0, 1.0, 0.0;
    /// Haze removal (+) or addition (−).
    Dehaze = "dehaze", -1.0, 1.0, 0.0;
    /// Saturation weighted towards muted colours and away from skin tones.
    Vibrance = "vibrance", -1.0, 1.0, 0.0;
    /// Uniform saturation.
    Saturation = "saturation", -1.0, 1.0, 0.0;
}

/// Current value of every [`Param`].
#[derive(Clone, Debug, PartialEq)]
pub struct DevelopSettings {
    values: Vec<f32>,
}

impl Default for DevelopSettings {
    fn default() -> Self {
        Self {
            values: Param::ALL.iter().map(|p| p.default_value()).collect(),
        }
    }
}

impl DevelopSettings {
    fn index(param: Param) -> usize {
        Param::ALL
            .iter()
            .position(|&p| p == param)
            .expect("Param::ALL lists every variant")
    }

    /// Current value of `param`.
    #[must_use]
    pub fn get(&self, param: Param) -> f32 {
        self.values[Self::index(param)]
    }

    /// Sets `param`, clamped to its range. Non-finite values reset it to its default.
    pub fn set(&mut self, param: Param, value: f32) {
        let (lo, hi) = param.range();
        self.values[Self::index(param)] = if value.is_finite() {
            value.clamp(lo, hi)
        } else {
            param.default_value()
        };
    }

    /// Whether every parameter is at its default.
    #[must_use]
    pub fn is_default(&self) -> bool {
        *self == Self::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keys_are_unique_and_stable() {
        let mut keys: Vec<_> = Param::ALL.iter().map(|p| p.key()).collect();
        keys.sort_unstable();
        keys.dedup();
        assert_eq!(keys.len(), Param::ALL.len());
        assert_eq!(
            serde_json::to_string(&Param::Exposure).unwrap(),
            "\"exposure\""
        );
    }

    #[test]
    fn set_clamps_and_rejects_nan() {
        let mut s = DevelopSettings::default();
        s.set(Param::Exposure, 99.0);
        assert_eq!(s.get(Param::Exposure), 5.0);
        s.set(Param::Exposure, f32::NAN);
        assert_eq!(s.get(Param::Exposure), 0.0);
        assert!(s.is_default());
    }
}
