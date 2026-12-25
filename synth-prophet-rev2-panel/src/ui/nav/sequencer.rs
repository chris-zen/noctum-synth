//! The sequencer view: the selected pattern of the edit layer. It is chosen and
//! played here, and edited elsewhere.

use synth_core::sequencer::BankEdit;
use synth_prophet::rev2::{ControlMessage, LayerParam, LayerTarget, ParamId};

use crate::ui::{
    nav::{
        column::{Cell, knob, list},
        format,
        input::Turn,
        names::DESTINATIONS,
        parameters::stepped,
        values::Values,
    },
    pattern::{LaneCopy, LaneRow, PatternCopy, Playback},
    views::sequencer::{Lane, STEP_COUNT, Sequencer, Shown, Step},
    widgets::{
        COLUMNS,
        column::{Column, SHORT_LIST},
    },
};

const BPM: ParamId = ParamId::Layer(LayerParam::Bpm);
/// The steps of the arpeggiator. Each row of a pattern has its own rate.
const DIVISION: ParamId = ParamId::Layer(LayerParam::ClockDivide);

pub(crate) struct SequencerState {
    pattern: PatternCopy,
    /// The step looked at while the pattern stands still, from 0.
    pub(crate) position: usize,
    playback: Playback,
}

impl SequencerState {
    pub(crate) fn new() -> Self {
        Self {
            pattern: PatternCopy::new(),
            position: 0,
            playback: Playback::default(),
        }
    }

    pub(crate) fn sync(&mut self, pattern: &PatternCopy) {
        self.pattern.clone_from(pattern);
    }

    pub(crate) fn set_playback(&mut self, playback: Playback) {
        self.playback = playback;
    }

    pub(crate) fn turn(
        &mut self,
        column: usize,
        turn: Turn,
        values: &mut Values,
    ) -> Option<ControlMessage> {
        match column {
            0 => values.turn(BPM, turn),
            1 => values.turn(DIVISION, turn),
            2 => {
                let at = usize::from(self.pattern.selected);
                let chosen = stepped(at, turn.detents, self.pattern.count.into()) as u8;
                if chosen != self.pattern.selected {
                    self.pattern.selected = chosen;
                    let edit = BankEdit::Select {
                        pattern: chosen,
                        now: false,
                    };
                    return Some(ControlMessage::EditPattern {
                        target: LayerTarget::Edit,
                        edit,
                    });
                }
            }
            _ => self.position = stepped(self.step(), turn.detents, self.length()),
        }
        None
    }

    pub(crate) fn view<'a>(
        &'a self,
        values: &Values,
        cells: &'a mut [Cell; COLUMNS],
    ) -> Sequencer<'a> {
        let [first, second, third, fourth] = cells;
        let bpm = values.get(BPM);
        let step = self.step();
        let columns = [
            knob(first, "BPM", values.position(BPM), false, |text| {
                format::parameter(text, BPM, bpm);
            }),
            choice(second, "Arp Division", DIVISION, values),
            number_column(
                third,
                "Pattern",
                self.pattern.selected.into(),
                self.pattern.count.into(),
            ),
            number_column(fourth, "Step", step, self.length()),
        ];
        let first = step / STEP_COUNT * STEP_COUNT;
        let shown = if self.pattern.has_notes {
            Shown::Notes {
                notes: core::array::from_fn(|n| self.pattern.notes(first + n)),
                length: self.length() - first,
                position: step - first,
            }
        } else {
            Shown::Lanes(core::array::from_fn(|n| {
                let lane = &self.pattern.lanes[n];
                let position = self.playback.steps[n].map_or(step, usize::from);
                lane.row.map(|row| Lane {
                    name: lane_name(row),
                    steps: core::array::from_fn(|n| step_of(lane, first + n)),
                    position: position.checked_sub(first),
                })
            }))
        };
        Sequencer {
            columns,
            shown,
            playing: self.playback.running,
        }
    }

    fn length(&self) -> usize {
        usize::from(self.pattern.length).max(1)
    }

    /// The step on show: the one that plays, else the one chosen.
    fn step(&self) -> usize {
        let mut playing = self.playback.steps.iter().flatten();
        playing
            .next()
            .map_or(self.position, |&step| step.into())
            .min(self.length() - 1)
    }
}

/// The knob over number `at` of `count`, shown from 1.
fn number_column<'a>(
    cell: &'a mut Cell,
    label: &'static str,
    at: usize,
    count: usize,
) -> Column<'a> {
    let turned = at as f32 / count.saturating_sub(1).max(1) as f32;
    knob(cell, label, turned, false, |text| {
        format::number(text, at as i32 + 1);
    })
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

fn lane_name(row: LaneRow) -> &'static str {
    match row {
        LaneRow::Gate => "Gate",
        LaneRow::Param(None) => "Off",
        LaneRow::Param(Some(destination)) => DESTINATIONS[destination.index()],
    }
}

fn step_of(lane: &LaneCopy, step: usize) -> Step {
    if step >= usize::from(lane.length) {
        return Step::Unused;
    }
    match lane.steps.get(step).copied().flatten() {
        Some(value) => Step::Value(value),
        None => Step::Rest,
    }
}
