//! Advice on a comparison: which controls bring a sound nearer to its reference.
//!
//! Which control does what is the instrument's to know. Advice looks at the patch
//! that was compared, so that it does not suggest turning up what is already at its
//! end stop.

use synth_core::param::ParamSpec;

use crate::mcp::params::display_value;

/// Most suggestions per difference.
const MAX_HINTS: usize = 4;

/// One thing to try.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Hint {
    /// Turn a control up.
    Raise(&'static str),
    /// Turn a control down.
    Lower(&'static str),
    /// Anything else, with the control it is about.
    Set(&'static str, &'static str),
    /// A move that is not one control.
    Do(String),
}

impl Hint {
    /// The key of the control it is about.
    pub fn key(&self) -> Option<&'static str> {
        match self {
            Self::Raise(key) | Self::Lower(key) | Self::Set(key, _) => Some(key),
            Self::Do(_) => None,
        }
    }

    /// The hint in words with the current value, unless the control cannot move that
    /// way.
    pub fn phrase(
        self,
        value_of: impl Fn(&str) -> Option<(&'static ParamSpec, f32)>,
    ) -> Option<String> {
        let described = |key: &str, verb: &str, room: &dyn Fn(&ParamSpec, f32) -> bool| {
            let (spec, value) = value_of(key)?;
            let now = display_value(spec, value);
            let now = now.as_str().map_or_else(|| now.to_string(), str::to_owned);
            room(spec, value).then(|| format!("{verb} {key} (now {now})"))
        };
        match self {
            Self::Raise(key) => described(key, "raise", &|spec, value| value < spec.max),
            Self::Lower(key) => described(key, "lower", &|spec, value| value > spec.min),
            Self::Set(key, why) => {
                described(key, "change", &|_, _| true).map(|text| format!("{text}: {why}"))
            }
            Self::Do(text) => Some(text),
        }
    }
}

/// The first of `hints` that can be done, in words. `value_of` gives a control of the
/// patch by its key.
pub fn phrases(
    hints: Vec<Hint>,
    value_of: impl Fn(&str) -> Option<(&'static ParamSpec, f32)>,
) -> Vec<String> {
    hints
        .into_iter()
        .filter_map(|hint| hint.phrase(&value_of))
        .take(MAX_HINTS)
        .collect()
}
