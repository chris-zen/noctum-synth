//! The parameter view: which tab is open and what its encoders do.

use synth_prophet::rev2::{
    ControlMessage, EffectParam, EffectType, EnvParam, FilterParam, LfoParam, LfoSlot,
    MASTER_VOLUME_STEPS, OscParam, OscSlot, ParamId, ParamKind, UnisonMode, VoiceParam,
    glide_seconds, master_volume_from_step, master_volume_step,
};

use crate::ui::{
    draw::{math::round, waveform::Waveform},
    nav::{
        Action,
        column::{Cell, knob, list},
        effects::{first_knob, knob_name, second_knob},
        format::{self, Text},
        input::Turn,
        pages::{Control, PAGE_COUNT, PAGES, Picture, TABS},
        values::Values,
    },
    views::parameters::{Graph, Parameters},
    widgets::{
        COLUMNS,
        column::{Column, LONG_LIST, SHORT_LIST, Widget},
        switch::Toggle,
    },
};

/// Omni and the sixteen channels.
const MIDI_CHOICES: usize = 17;
const OMNI: usize = 0;
const CHANNELS: [&str; MIDI_CHOICES] = [
    "Omni", "1", "2", "3", "4", "5", "6", "7", "8", "9", "10", "11", "12", "13", "14", "15", "16",
];

pub(crate) struct ParameterPages {
    tab: usize,
    /// The channel the host listens to, 0 for omni, if the host has one to
    /// choose.
    midi_channel: Option<usize>,
    /// Where the Master knob is, 0 to [`MASTER_VOLUME_STEPS`].
    master: u8,
    /// The gain the synth last reported, so that only a change moves the knob:
    /// an old report must not undo a turn that is on its way.
    master_reported: f32,
}

impl Default for ParameterPages {
    fn default() -> Self {
        Self {
            tab: 0,
            midi_channel: None,
            master: MASTER_VOLUME_STEPS,
            master_reported: 1.0,
        }
    }
}

impl ParameterPages {
    pub(crate) fn tab(&self) -> usize {
        self.tab
    }

    pub(crate) fn turn_tab(&mut self, detents: i8) {
        self.tab = stepped(self.tab, detents, PAGE_COUNT);
    }

    /// Jumps to the first tab of the next section, or back to the first of
    /// this one and then of those before it. Both ends wrap.
    pub(crate) fn turn_section(&mut self, detents: i8) {
        for _ in 0..detents.unsigned_abs() {
            self.tab = if detents > 0 {
                next_section(self.tab)
            } else {
                previous_section(self.tab)
            };
        }
    }

    /// Turns the knob of `column`. Returns what the host has to do, for a knob
    /// that changes no parameter of the patch.
    pub(crate) fn turn(
        &mut self,
        column: usize,
        turn: Turn,
        values: &mut Values,
        voices: usize,
    ) -> Option<Action> {
        let Some(Some(knob)) = PAGES[self.tab].knobs.get(column) else {
            return None;
        };
        match knob.control {
            Control::Param(id) | Control::Named(id, _) | Control::Wave(id, _) => {
                values.turn(id, turn);
            }
            Control::UnisonVoices => {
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
            Control::Glide(slot) => values.turn(glide(slot), turn),
            Control::GlideBoth => {
                values.turn(glide(OscSlot::Osc1), turn);
                let both = values.get(glide(OscSlot::Osc1));
                values.set(glide(OscSlot::Osc2), both);
            }
            Control::LfoRate(slot) => values.turn(lfo_rate(values, slot), turn),
            Control::EffectKnob(1) => values.turn(ParamId::Effect(EffectParam::Param1), turn),
            Control::EffectKnob(_) if effect(values) == EffectType::RingMod => {
                // A switch on a knob: tracking or not.
                let tracking = if turn.detents > 0 { 1.0 } else { 0.0 };
                values.set(ParamId::Effect(EffectParam::Param2), tracking);
            }
            Control::EffectKnob(_) => values.turn(ParamId::Effect(EffectParam::Param2), turn),
            // A host that has no channel to choose leaves it on omni.
            Control::MidiChannel => {
                let at = self.midi_channel?;
                let next = stepped(at, turn.detents, MIDI_CHOICES);
                if next != at {
                    self.midi_channel = Some(next);
                    return Some(Action::MidiChannel(next as u8));
                }
            }
            Control::MasterVolume => {
                let next = self
                    .master
                    .saturating_add_signed(turn.wide_steps())
                    .min(MASTER_VOLUME_STEPS);
                if next != self.master {
                    self.master = next;
                    let gain = master_volume_from_step(next);
                    return Some(Action::Control(ControlMessage::SetMasterVolume(gain)));
                }
            }
        }
        None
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

    pub(crate) fn push(&mut self, column: usize, values: &mut Values) {
        if let Some(id) = self.switch(column, values).map(|(_, id)| id) {
            values.flip(id);
        }
    }

    pub(crate) fn view<'a>(
        &self,
        values: &Values,
        voices: usize,
        cells: &'a mut [Cell; COLUMNS],
    ) -> Parameters<'a> {
        let page = &PAGES[self.tab];
        let rows = match page.picture {
            Some(_) => SHORT_LIST,
            None => LONG_LIST,
        };
        let mut columns = [None; COLUMNS];
        for ((column, spec), cell) in columns.iter_mut().zip(&page.knobs).zip(cells) {
            *column =
                spec.map(|knob| self.column(knob.label, knob.control, values, voices, rows, cell));
        }
        let mut toggles = [None; COLUMNS];
        for (index, toggle) in toggles.iter_mut().enumerate() {
            *toggle = self.switch(index, values).map(|(label, id)| {
                let on = values.is_on(id);
                let label = label.unwrap_or(if on { "On" } else { "Off" });
                Toggle { label, on }
            });
        }
        Parameters {
            tabs: &TABS,
            tab: self.tab,
            columns,
            toggles,
            graph: page.picture.map(|picture| graph(picture, values)),
        }
    }

    /// The label and parameter of the switch under `column`, if it has one now.
    fn switch(&self, column: usize, values: &Values) -> Option<(Option<&'static str>, ParamId)> {
        let switch = (*PAGES[self.tab].switches.get(column)?)?;
        // Only the delays follow the clock.
        if switch.id == ParamId::Effect(EffectParam::ClockSync) && !effect(values).is_delay() {
            return None;
        }
        Some((switch.label, switch.id))
    }

    fn column<'a>(
        &self,
        label: &'static str,
        control: Control,
        values: &Values,
        voices: usize,
        rows: usize,
        cell: &'a mut Cell,
    ) -> Column<'a> {
        match control {
            Control::Param(id) => parameter_column(cell, label, id, values, rows),
            Control::Named(id, names) => {
                list(cell, label, names.len(), values.choice(id), rows, |n| {
                    names.get(n).copied().unwrap_or("")
                })
            }
            Control::Wave(id, waves) => {
                let selected = values.choice(id).min(waves.len() - 1);
                let (wave, name) = waves[selected];
                let widget = Widget::Shape {
                    wave,
                    name,
                    selected,
                    count: waves.len(),
                };
                Column { label, widget }
            }
            Control::UnisonVoices => {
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
            Control::Glide(slot) => {
                let id = glide(slot);
                let amount = values.get(id);
                knob(cell, label, values.position(id), false, |text| {
                    glide_time(text, amount);
                })
            }
            Control::GlideBoth => {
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
            Control::LfoRate(slot) => {
                parameter_column(cell, label, lfo_rate(values, slot), values, rows)
            }
            Control::EffectKnob(number) => effect_column(cell, number, values, rows),
            Control::MasterVolume => {
                let share = f32::from(self.master) / f32::from(MASTER_VOLUME_STEPS);
                knob(cell, label, share, false, |text| {
                    format::volume(text, master_volume_from_step(self.master));
                })
            }
            Control::MidiChannel => {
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

/// A knob for a number, a list for a choice.
fn parameter_column<'a>(
    cell: &'a mut Cell,
    label: &'static str,
    id: ParamId,
    values: &Values,
    rows: usize,
) -> Column<'a> {
    let spec = id.spec();
    match spec.kind {
        ParamKind::Choice { count, label: name } => {
            list(cell, label, count, values.choice(id), rows, name)
        }
        _ => {
            let value = values.get(id);
            let bipolar = spec.min < 0.0;
            knob(cell, label, values.position(id), bipolar, |text| {
                format::parameter(text, id, value);
            })
        }
    }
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

fn graph(picture: Picture, values: &Values) -> Graph {
    match picture {
        Picture::Oscillator(slot) => {
            let id = |param| ParamId::rev2_osc(slot, param);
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
    ParamId::rev2_osc(slot, OscParam::Glide)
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

/// `at` moved by `detents` within `count` entries.
pub(crate) fn stepped(at: usize, detents: i8, count: usize) -> usize {
    at.saturating_add_signed(isize::from(detents))
        .min(count.saturating_sub(1))
}

fn next_section(tab: usize) -> usize {
    let section = PAGES[tab].section;
    (tab + 1..PAGE_COUNT)
        .find(|&next| PAGES[next].section != section)
        .unwrap_or(0)
}

fn previous_section(tab: usize) -> usize {
    let first_of = |tab: usize| {
        let section = PAGES[tab].section;
        (0..=tab)
            .rev()
            .take_while(|&before| PAGES[before].section == section)
            .last()
            .unwrap_or(tab)
    };
    let first = first_of(tab);
    if first < tab {
        first
    } else {
        first_of((tab + PAGE_COUNT - 1) % PAGE_COUNT)
    }
}
