//! What a host needs to know about an instrument's parameters.
//!
//! An instrument numbers its parameters without gaps from 0 and describes each
//! one in a [`ParamTable`]. A [`ParamIndex`] is one of those numbers, so code
//! that knows no instrument can list, show and set its parameters. Inside the
//! instrument an enum of its own is better: the compiler checks its matches.
//!
//! Numbers are for running code only, since they can change between versions.
//! Files and other programs use [`ParamSpec::key`].

/// The number of a parameter in its instrument's [`ParamTable`].
///
/// It says nothing about which instrument it belongs to: another instrument's
/// number names the wrong parameter, or none.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct ParamIndex(pub u16);

impl ParamIndex {
    /// The index as an array position.
    #[inline]
    pub const fn position(self) -> usize {
        self.0 as usize
    }
}

/// An instrument's parameters in index order.
#[derive(Debug, Clone, Copy)]
pub struct ParamTable {
    specs: &'static [ParamSpec],
}

impl ParamTable {
    /// # Panics
    ///
    /// When a spec is not at the position its index names. In a `static` or
    /// `const` table this stops the build.
    pub const fn new(specs: &'static [ParamSpec]) -> Self {
        let mut position = 0;
        while position < specs.len() {
            assert!(
                specs[position].index.position() == position,
                "a parameter is not at the position of its index"
            );
            position += 1;
        }
        Self { specs }
    }

    pub const fn specs(&self) -> &'static [ParamSpec] {
        self.specs
    }

    pub fn get(&self, index: ParamIndex) -> Option<&'static ParamSpec> {
        self.specs.get(index.position())
    }

    /// Looks up a parameter by its [`ParamSpec::key`], ignoring ASCII case.
    pub fn from_key(&self, key: &str) -> Option<&'static ParamSpec> {
        self.specs
            .iter()
            .find(|spec| spec.key.eq_ignore_ascii_case(key))
    }
}

/// What one parameter is called, which values it takes and what they mean.
///
/// Values are in real units for times and frequencies, `0.0`/`1.0` for toggles,
/// and the choice index for enumerations.
#[derive(Debug, Clone, Copy)]
pub struct ParamSpec {
    pub index: ParamIndex,
    /// Stable snake_case identifier for text protocols, e.g. `filter_cutoff`.
    pub key: &'static str,
    /// Name for people, e.g. `Filter Cutoff`.
    pub label: &'static str,
    /// Key of the panel section it belongs to, e.g. `filter_envelope`. Each
    /// instrument has its own sections.
    pub group: &'static str,
    pub kind: ParamKind,
    pub min: f32,
    pub max: f32,
    /// One-sentence description in sound-designer language.
    pub description: &'static str,
    /// True for aliases and no-op ids that hosts should not list.
    pub hidden: bool,
}

impl ParamSpec {
    /// Clamps `value` into range; toggles become `0.0`/`1.0` and choices a whole index.
    pub fn clamp(&self, value: f32) -> f32 {
        match self.kind {
            ParamKind::Continuous(_) => value.clamp(self.min, self.max),
            ParamKind::Toggle => {
                if value >= 0.5 {
                    1.0
                } else {
                    0.0
                }
            }
            ParamKind::Choice { .. } => round_half_up(value.clamp(self.min, self.max)),
        }
    }

    /// Limits `value` to `min..=max` without snapping toggles or choices.
    ///
    /// This is the check for a value to store; [`Self::clamp`] additionally normalises toggles and choices for
    /// hosts that display the result. NaN is returned unchanged: callers
    /// decide what an absent value means.
    pub fn bound(&self, value: f32) -> f32 {
        value.clamp(self.min, self.max)
    }

    /// Label of choice `index`, or `None` for non-choice parameters and bad indices.
    pub fn choice_label(&self, index: usize) -> Option<&'static str> {
        match self.kind {
            ParamKind::Choice { count, label } if index < count => Some(label(index)),
            _ => None,
        }
    }

    /// Index of the choice whose label matches `text`, ignoring ASCII case.
    pub fn choice_index(&self, text: &str) -> Option<usize> {
        match self.kind {
            ParamKind::Choice { count, label } => {
                (0..count).find(|&index| label(index).eq_ignore_ascii_case(text))
            }
            _ => None,
        }
    }

    pub const fn choice_count(&self) -> usize {
        match self.kind {
            ParamKind::Choice { count, .. } => count,
            _ => 0,
        }
    }
}

/// How a parameter value is interpreted.
#[derive(Debug, Clone, Copy)]
pub enum ParamKind {
    /// Any value in `min..=max`, measured in the given unit.
    Continuous(ParamUnit),
    /// Off (`0.0`) or on (`1.0`).
    Toggle,
    /// One of `count` choices addressed by index `0..count`.
    Choice {
        count: usize,
        label: fn(usize) -> &'static str,
    },
}

/// Unit of a [`ParamKind::Continuous`] value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParamUnit {
    /// Unipolar amount, `0.0..=1.0` unless the range says otherwise.
    Amount,
    /// Bipolar amount, `-1.0..=1.0`.
    Bipolar,
    Hz,
    Seconds,
    Cents,
    Semitones,
    /// Note number, one step per semitone.
    NoteIndex,
    Samples,
    Bpm,
    /// Keyboard-tracking multiplier, `1.0` = unity.
    Multiplier,
}

impl ParamUnit {
    pub const fn symbol(self) -> &'static str {
        match self {
            Self::Amount | Self::Bipolar => "",
            Self::Hz => "Hz",
            Self::Seconds => "s",
            Self::Cents => "cents",
            Self::Semitones => "semitones",
            Self::NoteIndex => "note",
            Self::Samples => "samples",
            Self::Bpm => "BPM",
            Self::Multiplier => "x",
        }
    }
}

fn round_half_up(value: f32) -> f32 {
    let floor = value as i32 as f32;
    if value - floor >= 0.5 {
        floor + 1.0
    } else {
        floor
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    static SPECS: [ParamSpec; 3] = [
        spec(0, "level", ParamKind::Continuous(ParamUnit::Amount), 1.0),
        spec(1, "sync", ParamKind::Toggle, 1.0),
        spec(2, "mode", ParamKind::Choice { count: 3, label }, 2.0),
    ];
    static TABLE: ParamTable = ParamTable::new(&SPECS);

    #[test]
    fn a_parameter_is_found_by_index_and_by_key() {
        assert_eq!(TABLE.get(ParamIndex(2)).unwrap().key, "mode");
        assert!(TABLE.get(ParamIndex(3)).is_none());
        assert_eq!(TABLE.from_key("SYNC").unwrap().index, ParamIndex(1));
        assert!(TABLE.from_key("synth").is_none());
    }

    #[test]
    #[should_panic(expected = "not at the position of its index")]
    fn a_table_out_of_order_is_refused() {
        static SWAPPED: [ParamSpec; 2] = [
            spec(1, "sync", ParamKind::Toggle, 1.0),
            spec(0, "level", ParamKind::Toggle, 1.0),
        ];
        ParamTable::new(&SWAPPED);
    }

    #[test]
    fn clamp_normalises_and_bound_only_limits() {
        let [level, sync, mode] = &SPECS;
        assert_eq!((level.clamp(1.5), level.bound(1.5)), (1.0, 1.0));
        assert_eq!((sync.clamp(0.7), sync.bound(0.7)), (1.0, 0.7));
        assert_eq!((sync.clamp(0.2), sync.bound(-1.0)), (0.0, 0.0));
        assert_eq!((mode.clamp(1.5), mode.bound(1.5)), (2.0, 1.5));
        assert_eq!((mode.clamp(9.0), mode.bound(9.0)), (2.0, 2.0));
    }

    #[test]
    fn only_choices_have_labels() {
        let [_, sync, mode] = &SPECS;
        assert_eq!(mode.choice_count(), 3);
        assert_eq!(mode.choice_label(1), Some("Low"));
        assert_eq!(mode.choice_label(3), None);
        assert_eq!(mode.choice_index("HIGH"), Some(2));
        assert_eq!((sync.choice_count(), sync.choice_label(0)), (0, None));
    }

    fn label(index: usize) -> &'static str {
        ["Off", "Low", "High"][index]
    }

    const fn spec(index: u16, key: &'static str, kind: ParamKind, max: f32) -> ParamSpec {
        ParamSpec {
            index: ParamIndex(index),
            key,
            label: key,
            group: "test",
            kind,
            min: 0.0,
            max,
            description: "",
            hidden: false,
        }
    }
}
