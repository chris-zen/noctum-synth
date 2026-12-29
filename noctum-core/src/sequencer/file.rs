//! How a pattern is written in a patch file: only the steps that differ from
//! an untouched one, and rates, swing and lengths as people read them.
//!
//! A pattern that does not fit, or has fields that this version does not know,
//! is an error: loaded without them, the next save would lose them.

use core::{fmt, marker::PhantomData};

use serde::{
    Deserialize, Deserializer, Serialize, Serializer,
    de::{Error, Expected, MapAccess, SeqAccess, Unexpected, Visitor},
    ser::SerializeMap,
};

use crate::control::ModDestinationIndex;
use crate::sequencer::{
    Direction, KeySettings, MAX_ROWS, MAX_STEPS, MIDDLE_C, NoteStep, ParamSettings, ParamStep,
    ParamTarget, Pattern, PatternBank, PatternLoop, PatternRow, Percent, Rate, RecordMode, RowKind,
    RowSettings, RowSteps, RunMode, Scale, ScaleKind, ScaleSettings, StepLength, StepOffset, Swing,
    Transpose,
    bank::{MAX_PATTERNS, PatternList},
    name::PatternName,
    pattern::MAX_LOOP_LENGTH,
};

impl Serialize for PatternBank {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Fields<'a> {
            selected: u8,
            list: &'a [Pattern],
        }
        Fields {
            selected: self.selected_index(),
            list: self.patterns(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for PatternBank {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Default, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        struct Fields {
            selected: u8,
            list: List<PatternList>,
        }
        let Fields { selected, list } = Fields::deserialize(deserializer)?;
        Ok(Self::from_patterns(list.0, selected))
    }
}

impl Serialize for Pattern {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct Fields<'a> {
            #[serde(skip_serializing_if = "str::is_empty")]
            name: &'a str,
            #[serde(rename = "loop")]
            repeat: PatternLoop,
            #[serde(skip_serializing_if = "is_default")]
            keys: KeySettings,
            #[serde(skip_serializing_if = "is_default")]
            scale: ScaleSettings,
            #[serde(skip_serializing_if = "is_default")]
            record: RecordMode,
            rows: &'a [PatternRow],
        }
        Fields {
            name: self.name.as_str(),
            repeat: self.repeat,
            keys: self.keys,
            scale: self.scale,
            record: self.record,
            rows: &self.rows,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for Pattern {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Default, Deserialize)]
        #[serde(default, deny_unknown_fields)]
        struct Fields {
            name: PatternName,
            #[serde(rename = "loop")]
            repeat: PatternLoop,
            keys: KeySettings,
            scale: ScaleSettings,
            record: RecordMode,
            rows: List<heapless::Vec<PatternRow, MAX_ROWS>>,
        }
        let Fields {
            name,
            repeat,
            keys,
            scale,
            record,
            rows,
        } = Fields::deserialize(deserializer)?;
        let mut pattern = Self {
            rows: rows.0,
            repeat,
            keys,
            scale,
            record,
            name,
        };
        pattern.validate();
        Ok(pattern)
    }
}

/// Cut if it is too long, as that changes nothing that plays.
impl<'de> Deserialize<'de> for PatternName {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct NameVisitor;

        impl Visitor<'_> for NameVisitor {
            type Value = PatternName;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a name")
            }

            fn visit_str<E: Error>(self, name: &str) -> Result<PatternName, E> {
                Ok(PatternName::new(name))
            }
        }
        deserializer.deserialize_str(NameVisitor)
    }
}

/// A list, which is an error if it has more items than there is room for.
#[derive(Default)]
struct List<C>(C);

trait Items: Default {
    type Item;
    const CAPACITY: usize;

    /// Adds an item, or gives it back if there is no room.
    fn add(&mut self, item: Self::Item) -> Result<(), Self::Item>;
}

impl<T, const N: usize> Items for heapless::Vec<T, N> {
    type Item = T;
    const CAPACITY: usize = N;

    fn add(&mut self, item: T) -> Result<(), T> {
        self.push(item)
    }
}

#[cfg(feature = "large-patterns")]
impl Items for PatternList {
    type Item = Pattern;
    const CAPACITY: usize = MAX_PATTERNS;

    fn add(&mut self, item: Pattern) -> Result<(), Pattern> {
        if self.len() == MAX_PATTERNS {
            return Err(item);
        }
        self.push(item);
        Ok(())
    }
}

impl<'de, C: Items<Item: Deserialize<'de>>> Deserialize<'de> for List<C> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct ListVisitor<C>(PhantomData<C>);

        impl<'de, C: Items<Item: Deserialize<'de>>> Visitor<'de> for ListVisitor<C> {
            type Value = List<C>;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                write!(f, "a list of at most {}", C::CAPACITY)
            }

            fn visit_seq<A: SeqAccess<'de>>(self, mut items: A) -> Result<List<C>, A::Error> {
                let mut list = C::default();
                while let Some(item) = items.next_element()? {
                    if list.add(item).is_err() {
                        return Err(A::Error::invalid_length(C::CAPACITY + 1, &self));
                    }
                }
                Ok(List(list))
            }
        }
        deserializer.deserialize_seq(ListVisitor(PhantomData))
    }
}

/// Too long is an error, as it would play another way when cut short.
fn check_length<E: Error>(length: u16, max: u16, expected: &dyn Expected) -> Result<(), E> {
    if length <= max {
        return Ok(());
    }
    Err(E::invalid_value(
        Unexpected::Unsigned(length.into()),
        expected,
    ))
}

impl Serialize for PatternLoop {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        LoopFields {
            length: self.length,
            restart_rows: self.restart_rows,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for PatternLoop {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let fields = LoopFields::deserialize(deserializer)?;
        check_length(
            fields.length,
            MAX_LOOP_LENGTH,
            &"a loop of at most 2048 sixteenth notes",
        )?;
        Ok(Self {
            length: fields.length,
            restart_rows: fields.restart_rows,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct LoopFields {
    /// In sixteenth notes.
    length: u16,
    restart_rows: bool,
}

impl Default for LoopFields {
    fn default() -> Self {
        let PatternLoop {
            length,
            restart_rows,
        } = PatternLoop::default();
        Self {
            length,
            restart_rows,
        }
    }
}

impl Serialize for KeySettings {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let (run, rewind) = match self.run {
            RunMode::Free => (RunField::Free, true),
            RunMode::KeyStart { rewind } => (RunField::KeyStart, rewind),
            RunMode::KeyStep => (RunField::KeyStep, true),
        };
        KeyFields {
            run,
            rewind,
            transpose: self.transpose,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for KeySettings {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let fields = KeyFields::deserialize(deserializer)?;
        Ok(Self {
            run: match fields.run {
                RunField::Free => RunMode::Free,
                RunField::KeyStart => RunMode::KeyStart {
                    rewind: fields.rewind,
                },
                RunField::KeyStep => RunMode::KeyStep,
            },
            transpose: fields.transpose,
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct KeyFields {
    run: RunField,
    /// Only for key start.
    #[serde(skip_serializing_if = "is_true")]
    rewind: bool,
    transpose: Transpose,
}

impl Default for KeyFields {
    fn default() -> Self {
        Self {
            run: RunField::Free,
            rewind: true,
            transpose: Transpose::Off,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum RunField {
    Free,
    KeyStart,
    KeyStep,
}

impl Serialize for ScaleSettings {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        ScaleFields {
            root: self.scale.map_or(0, |scale| scale.root),
            kind: self.scale.map(|scale| scale.kind),
            // Builds that could leave a scale unfitted read this.
            fit: self.scale.is_some(),
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for ScaleSettings {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let ScaleFields { root, kind, fit: _ } = ScaleFields::deserialize(deserializer)?;
        Ok(Self {
            scale: kind.map(|kind| Scale { root, kind }),
        })
    }
}

#[derive(Default, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ScaleFields {
    /// 0 for C to 11 for B.
    root: u8,
    /// None for no scale.
    #[serde(rename = "type")]
    kind: Option<ScaleKind>,
    fit: bool,
}

impl Serialize for PatternRow {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let RowSettings {
            kind,
            step_count,
            rate,
            direction,
            swing,
            muted,
        } = self.settings;
        let (note, fixed, param) = match kind {
            RowKind::Note { note, fixed } => (Some(note), fixed, None),
            RowKind::Gate => (None, false, None),
            RowKind::Param(param) => (None, false, Some(param.into())),
        };
        let (steps, param_steps) = match self.steps {
            RowSteps::Notes(steps) => (Steps(steps), Steps::default()),
            RowSteps::Params(steps) => (Steps::default(), Steps(steps)),
        };
        RowFields {
            note,
            fixed,
            gate: kind == RowKind::Gate,
            param,
            step_count,
            rate,
            direction,
            swing: swing.percent(),
            muted,
            steps,
            param_steps,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for PatternRow {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let fields = RowFields::deserialize(deserializer)?;
        check_length(
            fields.step_count.into(),
            MAX_STEPS as u16,
            &"a step count that fits in a row",
        )?;
        let kind = match (fields.param, fields.note) {
            (Some(param), _) => RowKind::Param(param.into()),
            _ if fields.gate => RowKind::Gate,
            (None, note) => RowKind::Note {
                note: note.unwrap_or(MIDDLE_C),
                fixed: fields.fixed,
            },
        };
        Ok(Self {
            settings: RowSettings {
                kind,
                step_count: fields.step_count,
                rate: fields.rate,
                direction: fields.direction,
                swing: Swing::from_percent(fields.swing),
                muted: fields.muted,
            },
            steps: match kind {
                RowKind::Note { .. } | RowKind::Gate => RowSteps::Notes(fields.steps.0),
                RowKind::Param(_) => RowSteps::Params(fields.param_steps.0),
            },
        })
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct RowFields {
    #[serde(skip_serializing_if = "Option::is_none")]
    note: Option<u8>,
    #[serde(skip_serializing_if = "is_default")]
    fixed: bool,
    #[serde(skip_serializing_if = "is_default")]
    gate: bool,
    /// Only a parameter row has it.
    #[serde(skip_serializing_if = "Option::is_none")]
    param: Option<ParamFields>,
    step_count: u8,
    rate: Rate,
    direction: Direction,
    /// Percent that the first step of a pair takes.
    swing: f32,
    muted: bool,
    #[serde(skip_serializing_if = "Steps::is_untouched")]
    steps: Steps<NoteStep>,
    #[serde(skip_serializing_if = "Steps::is_untouched")]
    param_steps: Steps<ParamStep>,
}

impl Default for RowFields {
    fn default() -> Self {
        let settings = RowSettings::default();
        Self {
            note: None,
            fixed: false,
            gate: false,
            param: None,
            step_count: settings.step_count,
            rate: settings.rate,
            direction: settings.direction,
            swing: settings.swing.percent(),
            muted: settings.muted,
            steps: Steps::default(),
            param_steps: Steps::default(),
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ParamFields {
    /// By its place in the instrument's list.
    #[serde(skip_serializing_if = "Option::is_none")]
    destination: Option<u8>,
    /// A row, from 0.
    #[serde(skip_serializing_if = "Option::is_none")]
    glide_time_of: Option<u8>,
    /// Percent.
    amount: f32,
    glide: f32,
}

impl Default for ParamFields {
    fn default() -> Self {
        ParamSettings::default().into()
    }
}

impl From<ParamSettings> for ParamFields {
    fn from(settings: ParamSettings) -> Self {
        let (destination, glide_time_of) = match settings.target {
            ParamTarget::Off => (None, None),
            ParamTarget::Destination(destination) => (Some(destination.0), None),
            ParamTarget::GlideTime { row } => (None, Some(row)),
        };
        Self {
            destination,
            glide_time_of,
            amount: rounded_percent(settings.amount),
            glide: rounded_percent(settings.glide),
        }
    }
}

impl From<ParamFields> for ParamSettings {
    fn from(fields: ParamFields) -> Self {
        Self {
            target: match (fields.destination, fields.glide_time_of) {
                (Some(destination), _) => {
                    ParamTarget::Destination(ModDestinationIndex(destination))
                }
                (None, Some(row)) => ParamTarget::GlideTime { row },
                (None, None) => ParamTarget::Off,
            },
            amount: Percent::from_percent(fields.amount),
            glide: Percent::from_percent(fields.glide),
        }
    }
}

impl Serialize for Rate {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(self.name())
    }
}

impl<'de> Deserialize<'de> for Rate {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct RateVisitor;

        impl Visitor<'_> for RateVisitor {
            type Value = Rate;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                f.write_str("a rate such as 1/16, 1/16T or 1/16D")
            }

            fn visit_str<E: Error>(self, name: &str) -> Result<Rate, E> {
                Rate::from_name(name).ok_or_else(|| E::invalid_value(Unexpected::Str(name), &self))
            }
        }
        deserializer.deserialize_str(RateVisitor)
    }
}

/// The steps of a row by number, from 0, without the untouched ones.
struct Steps<T>([T; MAX_STEPS]);

impl<T: FileStep> Default for Steps<T> {
    fn default() -> Self {
        Self([T::default(); MAX_STEPS])
    }
}

impl<T: FileStep> Steps<T> {
    fn touched(&self) -> impl Iterator<Item = (usize, &T)> {
        let steps = self.0.iter().enumerate();
        steps.filter(|(_, step)| **step != T::default())
    }

    fn is_untouched(&self) -> bool {
        self.touched().next().is_none()
    }
}

/// A step with the form it has in a file.
trait FileStep: Copy + Default + PartialEq + From<Self::Fields> {
    type Fields: Serialize + for<'de> Deserialize<'de> + From<Self>;
}

impl FileStep for NoteStep {
    type Fields = NoteStepFields;
}

impl FileStep for ParamStep {
    type Fields = ParamStepFields;
}

impl<T: FileStep> Serialize for Steps<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut map = serializer.serialize_map(Some(self.touched().count()))?;
        for (index, step) in self.touched() {
            map.serialize_entry(&(index as u8), &T::Fields::from(*step))?;
        }
        map.end()
    }
}

impl<'de, T: FileStep> Deserialize<'de> for Steps<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct StepsVisitor<T>(PhantomData<T>);

        impl<'de, T: FileStep> Visitor<'de> for StepsVisitor<T> {
            type Value = Steps<T>;

            fn expecting(&self, f: &mut fmt::Formatter) -> fmt::Result {
                write!(f, "steps by their number, from 0 to {}", MAX_STEPS - 1)
            }

            fn visit_map<A: MapAccess<'de>>(self, mut map: A) -> Result<Steps<T>, A::Error> {
                let mut steps = Steps::default();
                while let Some((index, step)) = map.next_entry::<u8, T::Fields>()? {
                    let Some(place) = steps.0.get_mut(usize::from(index)) else {
                        let index = Unexpected::Unsigned(index.into());
                        return Err(A::Error::invalid_value(index, &self));
                    };
                    *place = step.into();
                }
                Ok(steps)
            }
        }
        deserializer.deserialize_map(StepsVisitor(PhantomData))
    }
}

/// The first four are always written, the others when they are not at rest.
#[derive(Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct NoteStepFields {
    on: bool,
    velocity: u8,
    pitch: i8,
    /// In steps.
    length: f32,
    #[serde(skip_serializing_if = "is_default")]
    slide: bool,
    /// Percent of a step.
    #[serde(skip_serializing_if = "is_default")]
    offset: f32,
    #[serde(skip_serializing_if = "is_one")]
    repeats: u8,
    #[serde(skip_serializing_if = "is_default")]
    ramp: i8,
    #[serde(skip_serializing_if = "is_hundred")]
    chance: u8,
}

impl Default for NoteStepFields {
    fn default() -> Self {
        NoteStep::default().into()
    }
}

impl From<NoteStep> for NoteStepFields {
    fn from(step: NoteStep) -> Self {
        Self {
            on: step.on,
            velocity: step.velocity,
            pitch: step.pitch,
            length: step.length.steps(),
            slide: step.slide,
            offset: libm::roundf(step.offset.percent() * 100.0) / 100.0,
            repeats: step.repeats,
            ramp: step.ramp,
            chance: step.chance,
        }
    }
}

impl From<NoteStepFields> for NoteStep {
    fn from(fields: NoteStepFields) -> Self {
        Self {
            on: fields.on,
            slide: fields.slide,
            velocity: fields.velocity,
            pitch: fields.pitch,
            length: StepLength::from_steps(fields.length),
            offset: StepOffset::from_percent(fields.offset),
            repeats: fields.repeats,
            ramp: fields.ramp,
            chance: fields.chance,
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct ParamStepFields {
    on: bool,
    /// Percent.
    value: f32,
    #[serde(skip_serializing_if = "is_default")]
    glide: bool,
    #[serde(skip_serializing_if = "is_hundred")]
    chance: u8,
}

impl Default for ParamStepFields {
    fn default() -> Self {
        ParamStep::default().into()
    }
}

impl From<ParamStep> for ParamStepFields {
    fn from(step: ParamStep) -> Self {
        Self {
            on: step.on,
            value: rounded_percent(step.value),
            glide: step.glide,
            chance: step.chance,
        }
    }
}

impl From<ParamStepFields> for ParamStep {
    fn from(fields: ParamStepFields) -> Self {
        Self {
            on: fields.on,
            glide: fields.glide,
            value: Percent::from_percent(fields.value),
            chance: fields.chance,
        }
    }
}

/// Without the noise of the conversion, and exact enough to read back.
fn rounded_percent(value: Percent) -> f32 {
    libm::roundf(value.percent() * 1_000.0) / 1_000.0
}

fn is_default<T: Default + PartialEq>(value: &T) -> bool {
    *value == T::default()
}

fn is_true(value: &bool) -> bool {
    *value
}

fn is_one(value: &u8) -> bool {
    *value == 1
}

fn is_hundred(value: &u8) -> bool {
    *value == 100
}

#[cfg(test)]
mod tests {
    extern crate std;

    use std::format;

    use crate::sequencer::{NoteValue, PatternEdit, RateFeel};

    use super::*;

    #[test]
    fn a_bank_survives_a_file_with_its_keys_and_scale() {
        let mut second = Pattern {
            keys: KeySettings {
                run: RunMode::KeyStart { rewind: false },
                transpose: Transpose::On,
            },
            scale: ScaleSettings {
                scale: Some(Scale {
                    root: 2,
                    kind: ScaleKind::HarmonicMinor,
                }),
            },
            record: RecordMode::Mono,
            name: PatternName::new("Bass \"1\""),
            ..Pattern::default()
        };
        second.apply(PatternEdit::InsertRow {
            row: 0,
            settings: RowSettings {
                kind: RowKind::Note {
                    note: 36,
                    fixed: true,
                },
                ..RowSettings::default()
            },
        });
        let bank = PatternBank::from_patterns([Pattern::default(), second], 1);
        let json = serde_json::to_string(&bank).unwrap();
        assert_eq!(serde_json::from_str::<PatternBank>(&json).unwrap(), bank);
        let keys = r#""keys":{"run":"key_start","rewind":false,"transpose":"on"}"#;
        assert!(json.contains(keys), "{json}");
        let scale = r#""scale":{"root":2,"type":"harmonic_minor","fit":true}"#;
        assert!(json.contains(scale), "{json}");
        assert!(json.contains(r#""record":"mono""#), "{json}");
    }

    #[test]
    fn only_a_named_pattern_has_a_name_in_a_file() {
        let json = serde_json::to_string(&Pattern::default()).unwrap();
        assert!(!json.contains("name"), "{json}");
        let named: Pattern = serde_json::from_str(r#"{"name":"Bass"}"#).unwrap();
        assert_eq!(named.name, PatternName::new("Bass"));
        assert_eq!(named.is_empty(), named.name.is_empty());
    }

    #[test]
    fn a_bank_with_wrong_values_is_brought_into_range() {
        let list = std::vec!["{}"; MAX_PATTERNS].join(",");
        let bank: PatternBank =
            serde_json::from_str(&format!(r#"{{"selected":200,"list":[{list}]}}"#)).unwrap();
        assert_eq!(bank.patterns().len(), MAX_PATTERNS);
        assert_eq!(usize::from(bank.selected_index()), MAX_PATTERNS - 1);
        let empty: PatternBank = serde_json::from_str("{}").unwrap();
        assert_eq!(empty, PatternBank::default());
        let root: Pattern =
            serde_json::from_str(r#"{"scale":{"root":99,"type":"blues"}}"#).unwrap();
        assert_eq!(root.scale.scale.unwrap().root, 11);
    }

    #[test]
    fn a_pattern_survives_a_file() {
        let mut pattern = Pattern {
            repeat: PatternLoop {
                length: 48,
                restart_rows: false,
            },
            ..Pattern::default()
        };
        for row in 0..2 {
            pattern.apply(PatternEdit::InsertRow {
                row,
                settings: RowSettings {
                    kind: RowKind::note(36 + row),
                    step_count: 7,
                    rate: Rate::new(NoteValue::Eighth, RateFeel::Triplet),
                    direction: Direction::BackAndForth,
                    swing: Swing::from_percent(200.0 / 3.0),
                    muted: row == 1,
                },
            });
            pattern.apply(PatternEdit::SetNoteStep {
                row,
                step: 11,
                value: NoteStep {
                    on: row == 0,
                    velocity: 33,
                    pitch: -7,
                    length: StepLength::from_steps(2.3),
                    offset: StepOffset::from_percent(-12.0),
                    repeats: 3,
                    ramp: -40,
                    chance: 75,
                    slide: true,
                },
            });
        }
        for (row, target) in [
            (2, ParamTarget::Destination(ModDestinationIndex(9))),
            (3, ParamTarget::GlideTime { row: 2 }),
            (4, ParamTarget::Off),
        ] {
            pattern.apply(PatternEdit::InsertRow {
                row,
                settings: RowSettings::for_param(ParamSettings {
                    target,
                    amount: Percent::from_percent(-33.0),
                    glide: Percent::from_percent(12.8),
                }),
            });
            pattern.apply(PatternEdit::SetParamStep {
                row,
                step: 5,
                value: ParamStep {
                    on: true,
                    glide: true,
                    value: Percent::from_percent(-0.8),
                    chance: 40,
                },
            });
        }
        let settings = RowSettings {
            kind: RowKind::Gate,
            ..RowSettings::default()
        };
        assert!(pattern.apply(PatternEdit::InsertRow { row: 5, settings }));
        let json = serde_json::to_string(&pattern).unwrap();
        assert_eq!(serde_json::from_str::<Pattern>(&json).unwrap(), pattern);
    }

    #[test]
    fn every_percent_survives_a_file() {
        for raw in -125..=125 {
            let value = Percent::from_percent(raw as f32 * 0.8);
            assert_eq!(Percent::from_percent(rounded_percent(value)), value);
        }
    }

    #[test]
    fn untouched_steps_are_left_out() {
        let mut pattern = Pattern::default();
        pattern.apply(PatternEdit::InsertRow {
            row: 0,
            settings: RowSettings::default(),
        });
        pattern.apply(PatternEdit::SetNoteStep {
            row: 0,
            step: 4,
            value: NoteStep {
                on: true,
                ..NoteStep::default()
            },
        });
        assert_eq!(
            serde_json::to_string(&pattern).unwrap(),
            concat!(
                r#"{"loop":{"length":16,"restart_rows":true},"rows":[{"note":60,"#,
                r#""step_count":16,"rate":"1/16","direction":"forward","swing":50.0,"#,
                r#""muted":false,"steps":{"4":{"on":true,"velocity":100,"pitch":0,"#,
                r#""length":1.0}}}]}"#
            )
        );
    }

    #[test]
    fn every_offset_survives_a_file() {
        for percent in -50..=50 {
            let step = NoteStep {
                offset: StepOffset::from_percent(percent as f32),
                ..NoteStep::default()
            };
            let json = serde_json::to_string(&NoteStepFields::from(step)).unwrap();
            let read: NoteStepFields = serde_json::from_str(&json).unwrap();
            assert_eq!(NoteStep::from(read), step);
        }
    }

    /// Values left out of a file must keep their meaning in later versions.
    #[test]
    fn what_a_file_leaves_out_has_fixed_values() {
        let pattern: Pattern =
            serde_json::from_str(r#"{"rows":[{"steps":{"2":{"on":true}}}]}"#).unwrap();
        assert_eq!(pattern.repeat.length, 16);
        assert!(pattern.repeat.restart_rows);
        let row = &pattern.rows[0];
        assert_eq!(row.settings, RowSettings::default());
        assert_eq!(row.settings.kind, RowKind::note(60));
        assert_eq!(row.settings.step_count, 16);
        assert_eq!(row.settings.rate.name(), "1/16");
        let steps = row.note_steps();
        assert_eq!(steps[2].velocity, 100);
        assert_eq!(steps[2].length.steps(), 1.0);
        assert!(!steps[2].slide);
        assert_eq!(steps[2].offset, StepOffset::NONE);
        assert_eq!((steps[2].repeats, steps[2].ramp), (1, 0));
        assert_eq!(steps[2].chance, 100);
        assert!(!steps[1].on);

        let pattern: Pattern =
            serde_json::from_str(r#"{"rows":[{"param":{},"param_steps":{"2":{}}}]}"#).unwrap();
        let row = &pattern.rows[0];
        assert_eq!(row.settings.param(), Some(ParamSettings::default()));
        let ParamSettings { amount, glide, .. } = ParamSettings::default();
        assert_eq!((amount.percent(), glide.percent()), (100.0, 0.0));
        assert_eq!(row.param_steps()[2], ParamStep::default());
    }

    #[test]
    fn values_beyond_the_limits_do_not_get_in() {
        let row = r#"{"note":255,"step_count":0,"steps":{"0":{"velocity":0}}}"#;
        let json = format!(r#"{{"rows":[{row}]}}"#);
        let pattern: Pattern = serde_json::from_str(&json).unwrap();
        assert_eq!(pattern.rows[0].settings.kind, RowKind::note(127));
        assert_eq!(pattern.rows[0].settings.step_count, 1);
        assert_eq!(pattern.rows[0].note_steps()[0].velocity, 1);
        assert!(serde_json::from_str::<Pattern>(r#"{"rows":[{"rate":"1/5"}]}"#).is_err());
    }

    /// Left out, they would be gone from the file with the next save.
    #[test]
    fn a_pattern_that_does_not_fit_or_is_not_understood_is_an_error() {
        let error = |json: std::string::String| {
            let error = serde_json::from_str::<PatternBank>(&json).unwrap_err();
            format!("{error}")
        };
        let pattern = |rows: std::string::String| format!(r#"{{"list":[{{"rows":[{rows}]}}]}}"#);
        let list = |item: &str, count: usize| std::vec![item; count].join(",");
        assert!(serde_json::from_str::<PatternBank>(&pattern(list("{}", MAX_ROWS))).is_ok());
        for json in [
            format!(r#"{{"list":[{}]}}"#, list("{}", MAX_PATTERNS + 1)),
            pattern(list("{}", MAX_ROWS + 1)),
        ] {
            assert!(error(json).contains("invalid length"));
        }
        for row in [
            format!(r#"{{"step_count":{}}}"#, MAX_STEPS + 1),
            format!(r#"{{"steps":{{"{MAX_STEPS}":{{}}}}}}"#),
        ] {
            assert!(error(pattern(row)).contains("invalid value"));
        }
        let long = format!(
            r#"{{"list":[{{"loop":{{"length":{}}}}}]}}"#,
            MAX_LOOP_LENGTH + 1
        );
        assert!(error(long).contains("invalid value"));
        for json in [
            r#"{"later":1}"#,
            r#"{"list":[{"later":1}]}"#,
            r#"{"list":[{"loop":{"later":1}}]}"#,
            r#"{"list":[{"keys":{"later":1}}]}"#,
            r#"{"list":[{"scale":{"later":1}}]}"#,
            r#"{"list":[{"rows":[{"later":1}]}]}"#,
            r#"{"list":[{"rows":[{"param":{"later":1}}]}]}"#,
            r#"{"list":[{"rows":[{"steps":{"0":{"later":1}}}]}]}"#,
            r#"{"list":[{"rows":[{"param_steps":{"0":{"later":1}}}]}]}"#,
        ] {
            assert!(error(json.into()).contains("unknown field"), "{json}");
        }
    }
}
