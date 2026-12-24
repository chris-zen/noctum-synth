//! The sequencer view: the gated tracks or the polyphonic sequence.

use synth_prophet::rev2::{
    GatedDestination, GatedSequencerMode, GatedStep, LayerParam, LayerSequence, LayerTarget,
    ModDestination, POLY_STEP_COUNT, ParamId, PolyNote, PolyVelocity, SequenceUpdate,
    SequencerMessage, SequencerParam, SequencerRecordCommand, SequencerTransportCommand,
    SequencerType,
};

use crate::ui::{
    nav::{
        column::{Cell, knob, list},
        format,
        input::Turn,
        names::{DESTINATIONS, GATED_MODES},
        parameters::stepped,
        values::Values,
    },
    views::sequencer::{Lane, MAX_STEP_VALUE, STEP_COUNT, Sequencer, Step, TRACK_COUNT},
    widgets::{
        COLUMNS,
        column::{Column, SHORT_LIST},
    },
};

/// What the Rest and Reset pushes leave a step they clear.
const CLEARED_STEP: u8 = 64;
const BPM: ParamId = ParamId::Layer(LayerParam::Bpm);
const DIVISION: ParamId = ParamId::Layer(LayerParam::ClockDivide);
const TYPE: ParamId = ParamId::Sequencer(SequencerParam::Type);
const MODE: ParamId = ParamId::Sequencer(SequencerParam::GatedMode);
/// Notes one step of the polyphonic sequence can hold.
const LANES: usize = 6;

/// What the sequencer of the edit layer is doing.
#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub struct Playback {
    pub running: bool,
    pub recording: bool,
    /// The step sounding, or the one recording writes next, from 0.
    pub step: Option<u8>,
    /// The step of each gated track while notes play, from 0.
    pub gated: [Option<u8>; TRACK_COUNT],
}

pub(crate) struct SequencerState {
    /// 0 is the overview, then one tab per gated track.
    tab: usize,
    sequence: LayerSequence,
    /// The step being edited, from 0.
    pub(crate) position: usize,
    playback: Playback,
    /// The notes of the polyphonic steps in view.
    notes: [[u8; LANES]; STEP_COUNT],
    counts: [usize; STEP_COUNT],
}

impl SequencerState {
    pub(crate) fn new() -> Self {
        Self {
            tab: 0,
            sequence: LayerSequence::default(),
            position: 0,
            playback: Playback::default(),
            notes: [[0; LANES]; STEP_COUNT],
            counts: [0; STEP_COUNT],
        }
    }

    pub(crate) fn sync(&mut self, sequence: &LayerSequence) {
        self.sequence.clone_from(sequence);
        self.collect_notes();
    }

    pub(crate) fn set_playback(&mut self, playback: Playback) {
        self.playback = playback;
        self.collect_notes();
    }

    /// The open tab: 0 for the overview and always for the polyphonic type.
    pub(crate) fn tab(&self, values: &Values) -> usize {
        if is_gated(values) { self.tab } else { 0 }
    }

    pub(crate) fn turn_tab(&mut self, detents: i8, values: &Values) {
        if is_gated(values) {
            self.tab = stepped(self.tab, detents, TRACK_COUNT + 1);
        }
    }

    pub(crate) fn turn(
        &mut self,
        column: usize,
        turn: Turn,
        values: &mut Values,
    ) -> Option<SequencerMessage> {
        match self.tab(values).checked_sub(1) {
            Some(track) => return self.turn_track(track, column, turn).map(update),
            None => match column {
                0 => values.turn(BPM, turn),
                1 => values.turn(DIVISION, turn),
                2 => values.turn(TYPE, turn),
                3 if is_gated(values) => values.turn(MODE, turn),
                3 => return self.turn_poly_step(turn.detents),
                _ => {}
            },
        }
        None
    }

    pub(crate) fn push(&mut self, column: usize, values: &Values) -> Option<SequencerMessage> {
        if let Some(track) = self.tab(values).checked_sub(1) {
            // The polyphonic sequence is longer.
            self.position = self.position.min(STEP_COUNT - 1);
            let mark = match column {
                0 => GatedStep::Rest,
                1 => GatedStep::Reset,
                _ => return None,
            };
            let stored = self.sequence.gated.tracks[track].steps[self.position];
            let value = if stored == mark {
                GatedStep::Value(CLEARED_STEP)
            } else {
                mark
            };
            return Some(update(self.set_step(track, value)));
        }
        if is_gated(values) {
            return None;
        }
        let target = LayerTarget::Edit;
        match column {
            2 => {
                self.playback.running = !self.playback.running;
                let command = if self.playback.running {
                    SequencerTransportCommand::Start
                } else {
                    SequencerTransportCommand::Stop
                };
                Some(SequencerMessage::SetSequencerTransport { target, command })
            }
            3 => {
                self.playback.recording = !self.playback.recording;
                let command = if self.playback.recording {
                    SequencerRecordCommand::Start
                } else {
                    SequencerRecordCommand::Stop
                };
                Some(SequencerMessage::SequencerRecord { target, command })
            }
            _ => None,
        }
    }

    pub(crate) fn view<'a>(
        &'a self,
        values: &Values,
        cells: &'a mut [Cell; COLUMNS],
    ) -> Sequencer<'a> {
        let length = usize::from(self.sequence.gated_length).clamp(1, STEP_COUNT);
        let position = self.position.min(STEP_COUNT - 1);
        let [first, second, third, fourth] = cells;
        if let Some(track) = self.tab(values).checked_sub(1) {
            return Sequencer::Track {
                track,
                columns: self.track_columns(track, [first, second, third, fourth]),
                steps: self.steps(track),
                position,
                playing: self.gated_playing(track),
                length,
            };
        }
        let bpm = values.get(BPM);
        let tempo = knob(first, "BPM", values.position(BPM), false, |text| {
            format::parameter(text, BPM, bpm);
        });
        let division = choice(second, "Division", DIVISION, values);
        let kind = choice(third, "Type", TYPE, values);
        if is_gated(values) {
            let mode = list(
                fourth,
                "Mode",
                GATED_MODES.len(),
                GatedSequencerMode::from_index(values.choice(MODE)).index(),
                SHORT_LIST,
                |n| GATED_MODES.get(n).copied().unwrap_or(""),
            );
            let lanes = core::array::from_fn(|n| {
                let destination = self.sequence.gated.tracks[n].destination;
                Lane {
                    destination: destination_name(destination),
                    used: destination != GatedDestination::Off,
                    steps: self.steps(n),
                    // While notes play, each track is marked where it is.
                    position: self.gated_playing(n).unwrap_or(position),
                }
            });
            Sequencer::Overview {
                columns: [tempo, division, kind, mode],
                lanes,
                length,
            }
        } else {
            let step = self.poly_position();
            Sequencer::Polyphonic {
                columns: [
                    tempo,
                    division,
                    kind,
                    step_column(fourth, step, self.poly_length()),
                ],
                notes: core::array::from_fn(|n| &self.notes[n][..self.counts[n]]),
                position: step % STEP_COUNT,
                playing: self.playback.running,
                recording: self.playback.recording,
            }
        }
    }

    /// The step `track` sounds. Held notes drive the gated tracks, so neither
    /// the transport nor the recording cursor says anything about them.
    fn gated_playing(&self, track: usize) -> Option<usize> {
        let step = self.playback.gated[track];
        step.map(|step| usize::from(step).min(STEP_COUNT - 1))
    }

    fn turn_track(&mut self, track: usize, column: usize, turn: Turn) -> Option<SequenceUpdate> {
        let detents = turn.detents;
        let stored = self.sequence.gated.tracks[track];
        self.position = self.position.min(STEP_COUNT - 1);
        match column {
            0 => {
                let at = destination_index(track, stored.destination);
                let chosen = stepped(at, detents, destination_count(track));
                let destination = destination_at(track, chosen);
                self.sequence.gated.tracks[track].destination = destination;
                (chosen != at).then_some(SequenceUpdate::GatedDestination {
                    track: track as u8,
                    destination,
                })
            }
            1 => {
                self.position = stepped(self.position, detents, STEP_COUNT);
                None
            }
            2 => {
                let from = match stored.steps[self.position] {
                    GatedStep::Value(value) => value,
                    GatedStep::Reset | GatedStep::Rest => 0,
                };
                let count = usize::from(MAX_STEP_VALUE) + 1;
                let value = GatedStep::Value(stepped(from.into(), turn.wide_steps(), count) as u8);
                (value != stored.steps[self.position]).then(|| self.set_step(track, value))
            }
            3 => {
                let at = usize::from(self.sequence.gated_length).clamp(1, STEP_COUNT) - 1;
                let length = stepped(at, detents, STEP_COUNT) as u8 + 1;
                (length != self.sequence.gated_length).then(|| {
                    self.sequence.gated_length = length;
                    SequenceUpdate::GatedLength(length)
                })
            }
            _ => None,
        }
    }

    /// Stores `value` in the step being edited.
    fn set_step(&mut self, track: usize, value: GatedStep) -> SequenceUpdate {
        self.sequence.gated.tracks[track].steps[self.position] = value;
        SequenceUpdate::GatedStep {
            track: track as u8,
            step: self.position as u8,
            value,
        }
    }

    /// Moves along the polyphonic sequence, and the recording cursor with it.
    fn turn_poly_step(&mut self, detents: i8) -> Option<SequencerMessage> {
        let at = stepped(self.poly_position(), detents, self.poly_length());
        self.position = at;
        if self.playback.recording {
            self.playback.step = Some(at as u8);
        }
        self.collect_notes();
        self.playback
            .recording
            .then_some(SequencerMessage::SequencerRecord {
                target: LayerTarget::Edit,
                command: SequencerRecordCommand::SetCursor(at as u8),
            })
    }

    fn poly_length(&self) -> usize {
        usize::from(self.sequence.poly_length).clamp(1, POLY_STEP_COUNT)
    }

    /// The polyphonic step shown: the one sounding or being recorded, else the
    /// one chosen.
    fn poly_position(&self) -> usize {
        let live = self.playback.running || self.playback.recording;
        let step = self.playback.step.filter(|_| live);
        step.map_or(self.position, usize::from)
            .min(self.poly_length() - 1)
    }

    /// Gathers the notes of the sixteen steps around the one shown.
    fn collect_notes(&mut self) {
        let first = self.poly_position() / STEP_COUNT * STEP_COUNT;
        for n in 0..STEP_COUNT {
            let mut count = 0;
            let lanes = &self.sequence.poly.steps[(first + n).min(POLY_STEP_COUNT - 1)].lanes;
            for lane in lanes.iter().take(LANES) {
                if let (PolyNote::Note(note), PolyVelocity::Velocity(_)) =
                    (lane.note, lane.velocity)
                {
                    self.notes[n][count] = note;
                    count += 1;
                }
            }
            self.counts[n] = count;
        }
    }

    fn track_columns<'a>(
        &self,
        track: usize,
        [destination, step, value, length]: [&'a mut Cell; COLUMNS],
    ) -> [Column<'a>; COLUMNS] {
        let chosen = destination_index(track, self.sequence.gated.tracks[track].destination);
        let destination = list(
            destination,
            "Dest",
            destination_count(track),
            chosen,
            SHORT_LIST,
            // Only the even-numbered tracks can slew.
            if track % 2 == 1 {
                |n| destination_name(destination_at(1, n))
            } else {
                |n| destination_name(destination_at(0, n))
            },
        );
        let at = self.position.min(STEP_COUNT - 1);
        let stored = self.sequence.gated.tracks[track].steps[at];
        let level = match stored {
            GatedStep::Value(value) => f32::from(value) / f32::from(MAX_STEP_VALUE),
            GatedStep::Reset | GatedStep::Rest => 0.0,
        };
        let value = knob(value, "Value", level, false, |text| match stored {
            GatedStep::Value(value) => format::number(text, value.into()),
            GatedStep::Reset => {
                let _ = text.push_str("Reset");
            }
            GatedStep::Rest => {
                let _ = text.push_str("Rest");
            }
        });
        let steps = usize::from(self.sequence.gated_length).clamp(1, STEP_COUNT);
        let last = (STEP_COUNT - 1) as f32;
        let length = knob(length, "Length", (steps - 1) as f32 / last, false, |text| {
            format::number(text, steps as i32)
        });
        [
            destination,
            step_column(step, at, STEP_COUNT),
            value,
            length,
        ]
    }

    fn steps(&self, track: usize) -> [Step; STEP_COUNT] {
        self.sequence.gated.tracks[track]
            .steps
            .map(|step| match step {
                GatedStep::Value(value) => Step::Value(value),
                GatedStep::Reset => Step::Reset,
                GatedStep::Rest => Step::Rest,
            })
    }
}

/// The knob over step `at` of `count`.
fn step_column(cell: &mut Cell, at: usize, count: usize) -> Column<'_> {
    let turned = at as f32 / count.saturating_sub(1).max(1) as f32;
    knob(cell, "Step", turned, false, |text| {
        format::number(text, at as i32 + 1);
    })
}

fn update(update: SequenceUpdate) -> SequencerMessage {
    SequencerMessage::SetSequence {
        target: LayerTarget::Edit,
        update,
    }
}

fn is_gated(values: &Values) -> bool {
    values.choice(TYPE) == SequencerType::Gated.index()
}

fn choice<'a>(cell: &'a mut Cell, label: &'static str, id: ParamId, values: &Values) -> Column<'a> {
    let spec = id.spec();
    list(
        cell,
        label,
        spec.choice_count(),
        values.choice(id),
        SHORT_LIST,
        |n| spec.choice_label(n).unwrap_or(""),
    )
}

/// The destinations of a track: off, slew on the even-numbered ones, then what
/// the modulation matrix can reach.
fn destination_count(track: usize) -> usize {
    ModDestination::COUNT + track % 2
}

fn destination_at(track: usize, index: usize) -> GatedDestination {
    let slews = track % 2 == 1;
    match index {
        0 => GatedDestination::Off,
        1 if slews => GatedDestination::Slew,
        _ => GatedDestination::Modulation(ModDestination::from_index(index - usize::from(slews))),
    }
}

fn destination_index(track: usize, destination: GatedDestination) -> usize {
    match destination {
        GatedDestination::Off => 0,
        GatedDestination::Slew => 1,
        GatedDestination::Modulation(modulation) => modulation.index() + track % 2,
    }
}

fn destination_name(destination: GatedDestination) -> &'static str {
    match destination {
        GatedDestination::Off => "Off",
        GatedDestination::Slew => "Slew",
        GatedDestination::Modulation(modulation) => DESTINATIONS[modulation.index()],
    }
}
