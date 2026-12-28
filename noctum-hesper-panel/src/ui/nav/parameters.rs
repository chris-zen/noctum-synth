//! The knobs that are more than one parameter, and the pictures of the pages.

use noctum_core::param::ParamIndex;
use noctum_hesper::instrument::{
    EffectParam, EffectType, EnvParam, FilterParam, GlobalParam, LfoParam, LfoSlot,
    MASTER_VOLUME_STEPS, OscParam, OscSlot, ParamId, UnisonMode, VoiceParam, glide_seconds,
    master_volume_from_step, master_volume_step,
};
use noctum_panel::nav::{Action, Edit};

use crate::ui::{
    draw::{math::round, waveform::Waveform},
    nav::{
        column::{Cell, knob, list, parameter},
        effects::{first_knob, knob_name, second_knob},
        format::{self, Text},
        input::Turn,
        pages::{Picture, Special},
        stepped,
        values::Values,
    },
    views::parameters::Graph,
    widgets::column::{Column, Widget},
};

/// Omni and the sixteen channels.
const MIDI_CHOICES: usize = 17;
const OMNI: usize = 0;
const CHANNELS: [&str; MIDI_CHOICES] = [
    "Omni", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];

/// What those knobs hold that is no parameter.
pub(crate) struct SpecialKnobs {
    /// The channel the host listens to, 0 for omni, if the host has one to
    /// choose.
    midi_channel: Option<usize>,
    /// Where the Master knob is, 0 to [`MASTER_VOLUME_STEPS`].
    master: u8,
    /// The gain the synth last reported, so that only a change moves the knob:
    /// an old report must not undo a turn that is on its way.
    master_reported: f32,
}

impl Default for SpecialKnobs {
    fn default() -> Self {
        Self {
            midi_channel: None,
            master: MASTER_VOLUME_STEPS,
            master_reported: 1.0,
        }
    }
}

impl SpecialKnobs {
    pub(crate) fn turn(&mut self, knob: Special, turn: Turn, voices: usize, edit: &mut Edit<'_>) {
        let Edit { values, actions } = edit;
        match knob {
            Special::UnisonVoices => {
                // The choices are 1 to `voices`, then the stored chord.
                let shown = unison_choice(values, voices);
                let chosen = stepped(shown, turn.detents, voices + 1);
                let mode = if chosen == voices {
                    UnisonMode::Chord.index()
                } else {
                    chosen
                };
                values.set(ParamId::Voice(VoiceParam::UnisonMode), mode as f32);
            }
            Special::Glide(slot) => values.turn(glide(slot), turn),
            Special::GlideBoth => {
                values.turn(glide(OscSlot::Osc1), turn);
                let both = values.get(glide(OscSlot::Osc1));
                values.set(glide(OscSlot::Osc2), both);
            }
            Special::LfoRate(slot) => values.turn(lfo_rate(values, slot), turn),
            Special::EffectKnob(1) => values.turn(ParamId::Effect(EffectParam::Param1), turn),
            Special::EffectKnob(_) if effect(values) == EffectType::RingMod => {
                // A switch on a knob: tracking or not.
                let tracking = if turn.detents > 0 { 1.0 } else { 0.0 };
                values.set(ParamId::Effect(EffectParam::Param2), tracking);
            }
            Special::EffectKnob(_) => values.turn(ParamId::Effect(EffectParam::Param2), turn),
            // A host that has no channel to choose leaves it on omni.
            Special::MidiChannel => {
                if let Some(at) = self.midi_channel {
                    let next = stepped(at, turn.detents, MIDI_CHOICES);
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
                    .min(MASTER_VOLUME_STEPS);
                if next != self.master {
                    self.master = next;
                    let gain = master_volume_from_step(next);
                    actions.control(GlobalParam::MasterVolume(gain));
                }
            }
        }
    }

    /// The channel the host listens to, 0 for omni; `None` if it has none to
    /// choose. Returns whether it changed.
    pub(crate) fn set_midi_channel(&mut self, channel: Option<usize>) -> bool {
        let channel = channel.map(|channel| channel.min(MIDI_CHOICES - 1));
        core::mem::replace(&mut self.midi_channel, channel) != channel
    }

    /// The gain the synth plays at. Returns whether the knob moved.
    pub(crate) fn set_master_volume(&mut self, gain: f32) -> bool {
        if gain == self.master_reported {
            return false;
        }
        self.master_reported = gain;
        let position = master_volume_step(gain);
        core::mem::replace(&mut self.master, position) != position
    }

    // Out of line for its size, as in the shell of `noctum_panel`.
    #[inline(never)]
    pub(crate) fn column<'a>(
        &self,
        knob_id: Special,
        label: &'static str,
        values: &Values,
        voices: usize,
        rows: usize,
        cell: &'a mut Cell,
    ) -> Column<'a> {
        match knob_id {
            Special::UnisonVoices => {
                let chosen = unison_choice(values, voices);
                Column {
                    label,
                    widget: Widget::Value {
                        text: if chosen == voices {
                            UnisonMode::Chord.name()
                        } else {
                            VOICE_COUNTS.get(chosen).copied().unwrap_or("")
                        },
                        selected: chosen,
                        count: voices + 1,
                    },
                }
            }
            Special::Glide(slot) => {
                let id = glide(slot);
                let amount = values.get(id);
                knob(cell, label, values.position(id), false, |text| {
                    glide_time(text, amount);
                })
            }
            Special::GlideBoth => {
                let first = glide(OscSlot::Osc1);
                let amount = values.get(first);
                let mixed = amount != values.get(glide(OscSlot::Osc2));
                knob(cell, label, values.position(first), false, |text| {
                    if mixed {
                        let _ = text.push_str("Mixed");
                    } else {
                        glide_time(text, amount);
                    }
                })
            }
            Special::LfoRate(slot) => parameter(
                cell,
                label,
                lfo_rate(values, slot),
                values,
                rows,
                format::parameter,
            ),
            Special::EffectKnob(number) => effect_column(cell, number, values, rows),
            Special::MasterVolume => {
                let share = f32::from(self.master) / f32::from(MASTER_VOLUME_STEPS);
                knob(cell, label, share, false, |text| {
                    format::volume(text, master_volume_from_step(self.master));
                })
            }
            Special::MidiChannel => {
                let selected = self.midi_channel.unwrap_or(OMNI);
                Column {
                    label,
                    widget: Widget::Value {
                        text: CHANNELS.get(selected).copied().unwrap_or(""),
                        selected,
                        count: MIDI_CHOICES,
                    },
                }
            }
        }
    }
}

/// Only the delays follow the clock.
pub(crate) fn key_is_shown(id: ParamIndex, values: &Values) -> bool {
    id != ParamId::Effect(EffectParam::ClockSync).param_index() || effect(values).is_delay()
}

fn effect_column<'a>(
    cell: &'a mut Cell,
    number: usize,
    values: &Values,
    rows: usize,
) -> Column<'a> {
    let effect = effect(values);
    let label = knob_name(effect, number);
    let id = ParamId::Effect(if number == 1 {
        EffectParam::Param1
    } else {
        EffectParam::Param2
    });
    let value = values.get(id);
    let tracking = values.is_on(ParamId::Effect(EffectParam::Param2));
    if number != 1 && effect == EffectType::RingMod {
        let names = ["Off", "On"];
        return list(cell, label, 2, usize::from(tracking), rows, move |n| {
            names[n.min(1)]
        });
    }
    let synced = values.is_on(ParamId::Effect(EffectParam::ClockSync));
    knob(cell, label, values.position(id), false, |text| {
        if number == 1 {
            first_knob(text, effect, value, synced, tracking);
        } else {
            second_knob(text, effect, value);
        }
    })
}

pub(crate) fn graph(picture: Picture, values: &Values) -> Graph {
    match picture {
        Picture::Oscillator(slot) => {
            let id = |param| ParamId::hesper_osc(slot, param);
            Graph::Oscillator {
                wave: match values.choice(id(OscParam::Waveform)) {
                    0 => Waveform::Saw,
                    1 => Waveform::SawTriangle,
                    2 => Waveform::Triangle,
                    _ => Waveform::Pulse,
                },
                duty: 0.1 + values.position(id(OscParam::Shape)) * 0.8,
                on: values.is_on(id(OscParam::Enabled)),
            }
        }
        Picture::Lfo(slot) => Graph::Lfo {
            wave: match values.choice(ParamId::Lfo(slot, LfoParam::Waveform)) {
                0 => Waveform::Triangle,
                1 => Waveform::Saw,
                2 => Waveform::ReverseSaw,
                3 => Waveform::Square,
                _ => Waveform::SampleAndHold,
            },
        },
        Picture::Envelope(env) => {
            let at = |param| values.position(ParamId::Env(env, param));
            Graph::Envelope {
                attack: at(EnvParam::Attack),
                decay: at(EnvParam::Decay),
                sustain: at(EnvParam::Sustain),
                release: at(EnvParam::Release),
            }
        }
        Picture::Filter => Graph::Filter {
            cutoff: values.position(ParamId::Filter(FilterParam::Cutoff)),
            resonance: values.position(ParamId::Filter(FilterParam::Resonance)),
            four_pole: values.is_on(ParamId::Filter(FilterParam::Poles)),
        },
    }
}

/// The number of voices a unison note takes, as the digit to read.
const VOICE_COUNTS: [&str; 16] = [
    "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];

/// Where the stored unison mode sits among 1 to `voices` and the chord. More
/// voices than a layer has read as all of them.
fn unison_choice(values: &Values, voices: usize) -> usize {
    let mode = values.choice(ParamId::Voice(VoiceParam::UnisonMode));
    if mode == UnisonMode::Chord.index() {
        voices
    } else {
        mode.min(voices.saturating_sub(1))
    }
}

fn effect(values: &Values) -> EffectType {
    EffectType::from_index(values.choice(ParamId::Effect(EffectParam::Type)))
}

fn glide(slot: OscSlot) -> ParamId {
    ParamId::hesper_osc(slot, OscParam::Glide)
}

fn glide_time(text: &mut Text, amount: f32) {
    if round(amount * 127.0) <= 0 {
        let _ = text.push_str("Off");
    } else {
        format::milliseconds(text, glide_seconds(amount));
    }
}

/// The parameter the rate column changes.
fn lfo_rate(values: &Values, slot: LfoSlot) -> ParamId {
    let param = if values.is_on(ParamId::Lfo(slot, LfoParam::ClockSync)) {
        LfoParam::SyncDivision
    } else {
        LfoParam::Rate
    };
    ParamId::Lfo(slot, param)
}
