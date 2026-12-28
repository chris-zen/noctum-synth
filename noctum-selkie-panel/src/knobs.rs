//! The knobs that are more than a parameter, and how values read.

use noctum_core::{
    midi::clock::MidiClockMode,
    param::{ParamIndex, ParamKind, ParamSpec, ParamUnit},
};
use noctum_panel::{
    draw::math::round,
    nav::{
        Action, Edit,
        column::{Cell, knob, list, parameter},
        format::{self, Text},
        input::Turn,
        stepped,
        values::Values,
    },
    widgets::column::{Column, Widget},
};
use noctum_selkie::{
    DelaySync, GlobalParam, MOD_ENABLED_PARAMS, MOD_SLOT_PARAMS, ModDestination, ModSource,
    ParamId, delay_time_seconds, delay_tone_hz, envelope_seconds, glide_seconds, lfo_rate_hz,
    reverb_decay_seconds, reverb_tone_hz,
};

use crate::ui::INTERNAL_CLOCK;

/// Omni and the sixteen channels.
const CHANNELS: [&str; 17] = [
    "Omni", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];
const CLOCK_SOURCES: [&str; 2] = ["Internal", "MIDI"];
/// Detents from silence to full Master Volume.
const MASTER_STEPS: u8 = 100;
/// The note an echo takes when Clk Sync was never on: a dotted eighth.
const FIRST_NOTE: usize = 7;

/// The knobs that are code.
#[derive(Clone, Copy)]
pub enum Special {
    /// A macro, with an arc where a route to this destination moves it.
    Macro(ParamIndex, Option<ModDestination>),
    /// A choice alone and big.
    Value(ParamIndex),
    /// The rate of the LFO, or its length in steps while it follows the clock.
    LfoRate,
    /// The same of the second LFO.
    Lfo2Rate,
    /// The time of the delay, or a note value while it follows the clock.
    DelayTime,
    ClockSource,
    MidiChannel,
    MasterVolume,
}

/// What those knobs hold that is no parameter.
pub(crate) struct SpecialKnobs {
    clock: MidiClockMode,
    /// The channel the host listens to, 0 for omni, if it told one.
    midi_channel: Option<usize>,
    /// Where the Master knob is, 0 to [`MASTER_STEPS`].
    master: u8,
    /// The gain the synth last reported, so that only a change moves the knob:
    /// an old report must not undo a turn that is on its way.
    master_reported: f32,
    /// The note value that Clk Sync of the delay brings back.
    note: usize,
}

impl Default for SpecialKnobs {
    fn default() -> Self {
        Self {
            clock: INTERNAL_CLOCK,
            midi_channel: None,
            master: MASTER_STEPS,
            master_reported: 1.0,
            note: FIRST_NOTE,
        }
    }
}

impl SpecialKnobs {
    pub(crate) fn sync(&mut self, clock: MidiClockMode, values: &Values) {
        self.clock = clock;
        let sync = values.choice(ParamId::DelaySync);
        if sync != 0 {
            self.note = sync;
        }
    }

    pub(crate) fn set_midi_channel(&mut self, channel: usize) -> bool {
        let channel = Some(channel.min(CHANNELS.len() - 1));
        core::mem::replace(&mut self.midi_channel, channel) != channel
    }

    /// The gain the synth plays at. Returns whether the knob moved.
    pub(crate) fn set_master_volume(&mut self, gain: f32) -> bool {
        if gain == self.master_reported {
            return false;
        }
        self.master_reported = gain;
        let position = round(gain.clamp(0.0, 1.0) * f32::from(MASTER_STEPS)) as u8;
        core::mem::replace(&mut self.master, position) != position
    }

    pub(crate) fn flip_delay_sync(&mut self, values: &mut Values) {
        let sync = values.choice(ParamId::DelaySync);
        if sync != 0 {
            self.note = sync;
            values.set(ParamId::DelaySync, 0.0);
        } else {
            values.set(ParamId::DelaySync, self.note as f32);
        }
    }

    pub(crate) fn turn(&mut self, special: Special, turn: Turn, edit: &mut Edit<'_>) {
        let Edit { values, actions } = edit;
        match special {
            Special::Macro(id, _) | Special::Value(id) => values.turn(id, turn),
            Special::LfoRate => values.turn(lfo_rate_id(values), turn),
            Special::Lfo2Rate => values.turn(lfo2_rate_id(values), turn),
            Special::DelayTime => match values.choice(ParamId::DelaySync) {
                0 => values.turn(ParamId::DelayTime, turn),
                // The list of notes does not have Off.
                sync => {
                    let notes = DelaySync::ALL.len() - 1;
                    self.note = stepped(sync - 1, turn.detents, notes) + 1;
                    values.set(ParamId::DelaySync, self.note as f32);
                }
            },
            Special::ClockSource => {
                let external = stepped(usize::from(self.follows_midi()), turn.detents, 2);
                if external != usize::from(self.follows_midi()) {
                    self.clock = match external {
                        0 => MidiClockMode::Off,
                        _ => MidiClockMode::Slave,
                    };
                    actions.control(GlobalParam::MidiClockMode(self.clock));
                }
            }
            Special::MidiChannel => {
                // A host that told none listens to all.
                if let Some(at) = self.midi_channel {
                    let next = stepped(at, turn.detents, CHANNELS.len());
                    if next != at {
                        self.midi_channel = Some(next);
                        actions.push(Action::MidiChannel(next as u8));
                    }
                }
            }
            Special::MasterVolume => {
                let next = self
                    .master
                    .saturating_add_signed(turn.wide_steps())
                    .min(MASTER_STEPS);
                if next != self.master {
                    self.master = next;
                    let gain = f32::from(next) / f32::from(MASTER_STEPS);
                    actions.control(GlobalParam::MasterVolume(gain));
                }
            }
        }
    }

    pub(crate) fn column<'a>(
        &self,
        special: Special,
        label: &'static str,
        values: &Values,
        rows: usize,
        cell: &'a mut Cell,
    ) -> Column<'a> {
        match special {
            Special::Macro(id, destination) => {
                let position = values.position(id);
                let span = destination.and_then(|to| reach(values, to, position));
                let mut column = knob(cell, label, position, false, |text| {
                    percent_number(text, values.get(id));
                });
                if let Some((from, to)) = span
                    && let Widget::Knob { value, text, .. } = column.widget
                {
                    column.widget = Widget::Modulated {
                        value,
                        from,
                        to,
                        text,
                    };
                }
                column
            }
            Special::Value(id) => {
                let selected = values.choice(id);
                let (text, count) = match values.spec(id).map(|spec| spec.kind) {
                    Some(ParamKind::Choice { count, label }) => (label(selected), count),
                    _ => ("", 0),
                };
                big(label, text, selected, count)
            }
            Special::LfoRate | Special::Lfo2Rate => {
                let (synced, rate, division) = if matches!(special, Special::LfoRate) {
                    (
                        ParamId::LfoClockSync,
                        ParamId::LfoRate,
                        ParamId::LfoSyncDivision,
                    )
                } else {
                    (
                        ParamId::Lfo2ClockSync,
                        ParamId::Lfo2Rate,
                        ParamId::Lfo2SyncDivision,
                    )
                };
                if values.is_on(synced) {
                    parameter(cell, "Length", division, values, rows, format::parameter)
                } else {
                    knob(cell, label, values.position(rate), false, |text| {
                        format::decimal(text, lfo_rate_hz(values.get(rate)), 2, " Hz");
                    })
                }
            }
            Special::DelayTime => match values.choice(ParamId::DelaySync) {
                0 => {
                    let id = ParamId::DelayTime;
                    knob(cell, label, values.position(id), false, |text| {
                        seconds(text, delay_time_seconds(values.get(id)));
                    })
                }
                sync => list(
                    cell,
                    "Note",
                    DelaySync::ALL.len() - 1,
                    sync - 1,
                    rows,
                    |n| DelaySync::ALL.get(n + 1).map_or("", |note| note.name()),
                ),
            },
            Special::ClockSource => {
                let selected = usize::from(self.follows_midi());
                big(
                    label,
                    CLOCK_SOURCES[selected],
                    selected,
                    CLOCK_SOURCES.len(),
                )
            }
            Special::MidiChannel => {
                let selected = self.midi_channel.unwrap_or(0);
                let text = CHANNELS.get(selected).copied().unwrap_or("");
                big(label, text, selected, CHANNELS.len())
            }
            Special::MasterVolume => {
                let share = f32::from(self.master) / f32::from(MASTER_STEPS);
                knob(cell, label, share, false, |text| {
                    percent_number(text, share)
                })
            }
        }
    }

    fn follows_midi(&self) -> bool {
        self.clock.receives_clock()
    }
}

/// Where the routes of the matrix can take a knob that is at `value`, or `None`
/// if none move it. Routes to the Level only take away from it, each a share of
/// what the others leave; the others add, either way.
fn reach(values: &Values, destination: ModDestination, value: f32) -> Option<(f32, f32)> {
    let on = |id| values.get(id) >= 0.5;
    let live = |source: usize| match ModSource::ALL.get(source) {
        None | Some(ModSource::Off) => false,
        Some(ModSource::Lfo) => on(ParamId::LfoEnabled),
        Some(ModSource::Lfo2) => on(ParamId::Lfo2Enabled),
        Some(_) => true,
    };
    let amounts = MOD_SLOT_PARAMS
        .iter()
        .zip(MOD_ENABLED_PARAMS)
        .filter(|&(&[source, to, _], enabled)| {
            on(enabled) && live(values.choice(source)) && values.choice(to) == destination as usize
        })
        .map(|(&[_, _, amount], _)| values.get(amount).abs());
    let (from, to) = if destination == ModDestination::Level {
        let left = amounts.fold(1.0, |left, amount| left * (1.0 - amount));
        (value * left, value)
    } else {
        let depth: f32 = amounts.sum();
        (value - depth, value + depth)
    };
    (to > from).then_some((from, to))
}

/// Writes what a parameter of Selkie means: the laws of the engine, where the
/// 0 to 1 of its spec says nothing.
pub(crate) fn format_parameter(text: &mut Text, spec: &ParamSpec, value: f32) {
    let Some(id) = ParamId::from_index(spec.index) else {
        return;
    };
    match id {
        ParamId::PlayGlide => seconds(text, glide_seconds(value)),
        ParamId::EnvelopeAttack
        | ParamId::EnvelopeDecay
        | ParamId::EnvelopeRelease
        | ParamId::Envelope2Attack
        | ParamId::Envelope2Decay
        | ParamId::Envelope2Release => {
            seconds(text, envelope_seconds(value));
        }
        ParamId::DelayTone => kilohertz(text, delay_tone_hz(value)),
        ParamId::ReverbDecay => seconds(text, reverb_decay_seconds(value)),
        ParamId::ReverbTone => kilohertz(text, reverb_tone_hz(value)),
        _ => match spec.kind {
            ParamKind::Continuous(ParamUnit::Amount) => percent_number(text, value),
            ParamKind::Continuous(ParamUnit::Bipolar) => {
                format::signed(text, round(value * 100.0), "");
            }
            _ => format::parameter(text, spec, value),
        },
    }
}

/// An amount of 0 to 1 as 0 to 100.
fn percent_number(text: &mut Text, share: f32) {
    format::number(text, round(share * 100.0));
}

fn seconds(text: &mut Text, seconds: f32) {
    if seconds < 1.0 {
        format::milliseconds(text, seconds);
    } else {
        format::decimal(text, seconds, 1, " s");
    }
}

fn kilohertz(text: &mut Text, hertz: f32) {
    format::decimal(text, hertz / 1000.0, 1, " kHz");
}

/// The knob of the LFO's speed: its rate, or its length while synced.
fn lfo_rate_id(values: &Values) -> ParamId {
    if values.is_on(ParamId::LfoClockSync) {
        ParamId::LfoSyncDivision
    } else {
        ParamId::LfoRate
    }
}

fn lfo2_rate_id(values: &Values) -> ParamId {
    if values.is_on(ParamId::Lfo2ClockSync) {
        ParamId::Lfo2SyncDivision
    } else {
        ParamId::Lfo2Rate
    }
}

fn big<'a>(label: &'a str, text: &'a str, selected: usize, count: usize) -> Column<'a> {
    let widget = Widget::FittedValue {
        text,
        selected,
        count,
    };
    Column { label, widget }
}

#[cfg(test)]
mod tests {
    use noctum_selkie::{ModDestination, ModSource, ParamId};

    use super::reach;
    use crate::ui::init_values;

    #[test]
    fn routes_to_the_level_only_take_away_from_it() {
        let mut values = init_values();
        let level = ModDestination::Level;
        for (source, destination, amount, to) in [
            (
                ParamId::Mod1Source,
                ParamId::Mod1Destination,
                ParamId::Mod1Amount,
                level,
            ),
            (
                ParamId::Mod2Source,
                ParamId::Mod2Destination,
                ParamId::Mod2Amount,
                level,
            ),
        ] {
            values.set(source, ModSource::Envelope as usize as f32);
            values.set(destination, to as usize as f32);
            values.set(amount, 0.5);
        }
        assert_eq!(reach(&values, level, 0.8), Some((0.2, 0.8)));
        assert_eq!(reach(&values, level, 0.0), None);

        values.set(ParamId::Mod1Amount, -0.25);
        let colour = ModDestination::ExciterColour;
        values.set(ParamId::Mod1Destination, colour as usize as f32);
        assert_eq!(reach(&values, colour, 0.5), Some((0.25, 0.75)));
    }
}
