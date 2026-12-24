use eframe::egui;
use std::ops::Range;

use synth_core::{ClockDivision, midi::clock::MidiClockMode};
use synth_prophet::rev2::{
    GatedDestination, GatedSequencerMode, GatedStep, LayerId, LayerParam, LayerPlaybackStatus,
    LayerTarget, ModDestination, ParamId, Patch, SequenceClear, SequenceUpdate, SequencerFeedback,
    SequencerRecordCommand, SequencerType,
    sequencer::model::{POLY_LANE_COUNT, POLY_STEP_COUNT},
};

use crate::{
    engine::{SequencerPlaybackStatus, SynthEngineControl},
    ui::{
        params::layer_control_bar,
        poly_cell::{Cell, CellEdit, CellEditor, Field, clear_step},
        widgets,
    },
};

const TRANSPORT_BUTTON_WIDTH: f32 = 72.0;
const TYPE_SEGMENT_WIDTH: f32 = 84.0;
const SECTION_LABEL_WIDTH: f32 = 72.0;
/// "Position", its value and the two arrows.
const POSITION_WIDTH: f32 = 120.0;
const LANE_NUMBER_WIDTH: f32 = 26.0;
const FIELD_LABEL_WIDTH: f32 = 52.0;
const POLY_CELL_WIDTH: f32 = 48.0;
const POLY_CELL_GAP: f32 = 2.0;
/// Space above and below the step grids.
const GRID_MARGIN: f32 = 12.0;
const GRID_ROW_GAP: f32 = 3.0;
const POLY_GRID_LEADING_WIDTH: f32 = LANE_NUMBER_WIDTH + FIELD_LABEL_WIDTH + POLY_CELL_GAP * 2.0;
const POLY_CELL_STRIDE: f32 = POLY_CELL_WIDTH + POLY_CELL_GAP;
const POLY_GRID_OVERSCAN: isize = 1;

#[cfg(test)]
std::thread_local! {
    static POLY_CELL_RENDER_COUNT: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[derive(Default)]
pub struct SequencerViewState {
    recording: [bool; 2],
    cursor: [u8; 2],
    gated_position: [u8; 2],
    overflow: [bool; 2],
    cell_edit: Option<CellEdit>,
    /// Set when Position moves, so the grid scrolls to show it.
    reveal_position: bool,
    confirm_clear_gated: bool,
    confirm_clear_poly: bool,
}

impl SequencerViewState {
    pub fn recording(&self, layer: LayerId) -> bool {
        self.recording[layer_index(layer)]
    }

    pub fn position(&self, layer: LayerId, sequencer_type: SequencerType) -> u8 {
        let index = layer_index(layer);
        match sequencer_type {
            SequencerType::Gated => self.gated_position[index],
            SequencerType::Polyphonic => self.cursor[index],
        }
    }

    /// Whether a grid cell is being typed into.
    pub fn editing_cell(&self) -> bool {
        self.cell_edit.is_some()
    }

    /// Applies the edit of a cell that was left, also when the grid is no
    /// longer shown.
    pub fn finish_cell_edit(
        &mut self,
        ctx: &egui::Context,
        patch: &mut Patch,
        engine: &SynthEngineControl,
    ) {
        CellEditor {
            edit: &mut self.cell_edit,
            patch,
            engine,
        }
        .finish_if_left(ctx);
    }

    pub fn handle_key(
        &mut self,
        key: SequencerKey,
        patch: &mut Patch,
        layer: LayerId,
        engine: &SynthEngineControl,
        playback: SequencerPlaybackStatus,
    ) {
        let delta = match key {
            SequencerKey::PlayStop => {
                engine.set_patch_sequencers_running(patch.mode, layer, !playback.running);
                return;
            }
            SequencerKey::Previous => -1,
            SequencerKey::Next => 1,
            SequencerKey::ClearStep => {
                let (step, _) = position_and_count(self, patch, layer);
                match patch.layer(layer).sequence.sequencer_type {
                    SequencerType::Gated => {
                        // A rest, since a reset would loop the track early.
                        // A track already looping here keeps doing so.
                        let step = usize::from(step);
                        for track in 0..4 {
                            let gated = &patch.layer(layer).sequence.gated;
                            if gated.tracks[track].steps[step] != GatedStep::Reset {
                                let rest = GatedStep::Rest;
                                write_gated_step(patch, engine, layer, track, step, rest);
                            }
                        }
                    }
                    SequencerType::Polyphonic => {
                        clear_step(patch, engine, layer, usize::from(step));
                    }
                }
                return;
            }
        };
        move_position(self, patch, layer, delta, engine);
    }

    pub fn apply_feedback(&mut self, feedback: SequencerFeedback) {
        match feedback {
            SequencerFeedback::RecordStatus {
                layer,
                recording,
                cursor,
            } => {
                let index = layer_index(layer);
                self.recording[index] = recording;
                self.cursor[index] = cursor;
                if recording {
                    self.overflow[index] = false;
                }
            }
            SequencerFeedback::RecordOverflow { layer, cursor } => {
                let index = layer_index(layer);
                self.cursor[index] = cursor;
                self.overflow[index] = true;
            }
            // The recorder reports the new cursor in a `RecordStatus`.
            SequencerFeedback::StepChanged { .. } => {}
        }
    }
}

/// A key the sequencer claims from the rest of the window.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SequencerKey {
    PlayStop,
    Previous,
    Next,
    ClearStep,
}

/// Removes the sequencer's keys from `input` before egui sees them, so they do
/// not also move focus or press the focused button. Space is claimed if
/// `space`, Left and Right if `arrows`, Backspace if `backspace`.
pub fn take_sequencer_keys(
    input: &mut egui::RawInput,
    space: bool,
    arrows: bool,
    backspace: bool,
) -> Vec<SequencerKey> {
    let mut keys = Vec::new();
    input.events.retain(|event| match event {
        egui::Event::Text(text) => !(space && text == " "),
        egui::Event::Key {
            key,
            pressed: true,
            repeat,
            modifiers,
            ..
        } if modifiers.is_none() => match key {
            egui::Key::Space if space => {
                if !repeat {
                    keys.push(SequencerKey::PlayStop);
                }
                false
            }
            egui::Key::ArrowLeft if arrows => {
                keys.push(SequencerKey::Previous);
                false
            }
            egui::Key::ArrowRight if arrows => {
                keys.push(SequencerKey::Next);
                false
            }
            egui::Key::Backspace if backspace => {
                keys.push(SequencerKey::ClearStep);
                false
            }
            _ => true,
        },
        _ => true,
    });
    keys
}

pub fn show(
    ui: &mut egui::Ui,
    state: &mut SequencerViewState,
    patch: &mut Patch,
    edit_layer: &mut LayerId,
    engine: &SynthEngineControl,
    layer_playback: LayerPlaybackStatus,
    playback: [SequencerPlaybackStatus; 2],
) -> bool {
    state.finish_cell_edit(ui.ctx(), patch, engine);
    let layer_changed = layer_control_bar(ui, patch, edit_layer, layer_playback, engine);
    if layer_changed {
        state.confirm_clear_gated = false;
        state.confirm_clear_poly = false;
    }

    ui.add_space(8.0);
    let playback = playback[layer_index(*edit_layer)];
    sequencer_control_bar(ui, state, patch, *edit_layer, engine, playback);

    ui.add_space(8.0);
    let sequence_type = patch.layer(*edit_layer).sequence.sequencer_type;
    match sequence_type {
        SequencerType::Gated => gated_editor(ui, state, patch, *edit_layer, engine, playback),
        SequencerType::Polyphonic => poly_editor(ui, state, patch, *edit_layer, engine, playback),
    }
    layer_changed
}

pub(crate) fn sequencer_control_bar(
    ui: &mut egui::Ui,
    state: &mut SequencerViewState,
    patch: &mut Patch,
    layer: LayerId,
    engine: &SynthEngineControl,
    playback: SequencerPlaybackStatus,
) {
    let index = layer_index(layer);
    let layer_mode = patch.mode;
    let available_width = ui.available_width();
    egui::Frame::group(ui.style())
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            // Both margins and both borders, so the bars line up on the right.
            ui.set_min_width((available_width - 22.0).max(0.0));
            ui.horizontal_wrapped(|ui| {
                section_label(ui, "Sequencer", ui.spacing().interact_size.y);
                ui.separator();
                ui.label("BPM");
                let clock_status = engine.clock_status_for_ui();
                let slave = clock_status.is_some_and(|status| {
                    matches!(
                        status.configured_mode,
                        MidiClockMode::Slave | MidiClockMode::SlaveNoStartStop
                    )
                });
                let layer_bpm = patch.layer(layer).bpm;
                let mut bpm = if slave {
                    clock_status.map_or(layer_bpm, |status| status.effective_bpm)
                } else {
                    layer_bpm
                };
                let bpm_response = ui.add_enabled(
                    !slave,
                    egui::DragValue::new(&mut bpm)
                        .range(30.0..=250.0)
                        .speed(0.5)
                        .fixed_decimals(0),
                );
                if !slave && bpm_response.changed() {
                    let layer_patch = patch.layer_mut(layer);
                    layer_patch.set_param(ParamId::Layer(LayerParam::Bpm), bpm);
                    engine.set_param(ParamId::Layer(LayerParam::Bpm), bpm);
                }
                bpm_response.on_hover_text(if slave {
                    "Effective BPM estimated from MIDI clock; switch MIDI Clock away from Slave to edit"
                } else {
                    "Beats per minute (30–250)"
                });

                ui.label("Div");
                let current_divide = patch.layer(layer).clock_divide;
                egui::ComboBox::from_id_salt("sequencer_bar_clock_divide")
                    .width(72.0)
                    .selected_text(current_divide.name())
                    .show_ui(ui, |ui| {
                        for division in ClockDivision::ALL {
                            if ui
                                .selectable_label(current_divide == division, division.name())
                                .clicked()
                            {
                                let value = division.index() as f32;
                                let layer_patch = patch.layer_mut(layer);
                                layer_patch.set_param(ParamId::Layer(LayerParam::ClockDivide), value);
                                engine.set_param(ParamId::Layer(LayerParam::ClockDivide), value);
                                ui.close();
                            }
                        }
                    });

                ui.separator();
                let sequence = &mut patch.layer_mut(layer).sequence;
                let previous_type = sequence.sequencer_type;
                // Sized up front, so a narrow bar wraps the selector as one.
                let selector = egui::vec2(TYPE_SEGMENT_WIDTH * 2.0, ui.spacing().interact_size.y);
                let layout = egui::Layout::left_to_right(egui::Align::Center);
                ui.allocate_ui_with_layout(selector, layout, |ui| {
                    ui.spacing_mut().item_spacing.x = 0.0;
                    for (sequencer_type, label, corner_radius) in [
                        (
                            SequencerType::Gated,
                            "Gated",
                            egui::CornerRadius {
                                nw: 4,
                                ne: 0,
                                sw: 4,
                                se: 0,
                            },
                        ),
                        (
                            SequencerType::Polyphonic,
                            "Polyphonic",
                            egui::CornerRadius {
                                nw: 0,
                                ne: 4,
                                sw: 0,
                                se: 4,
                            },
                        ),
                    ] {
                        let selected = sequence.sequencer_type == sequencer_type;
                        let mut button = egui::Button::selectable(selected, label)
                            .min_size(egui::vec2(TYPE_SEGMENT_WIDTH, 0.0))
                            .corner_radius(corner_radius);
                        if !selected {
                            button = button.fill(egui::Color32::from_gray(80));
                        }
                        if ui.add(button).clicked() {
                            sequence.sequencer_type = sequencer_type;
                        }
                    }
                });
                if sequence.sequencer_type != previous_type {
                    engine.set_sequence(
                        LayerTarget::Explicit(layer.into()),
                        SequenceUpdate::Type(sequence.sequencer_type),
                    );
                }

                ui.separator();
                match sequence.sequencer_type {
                    SequencerType::Gated => {
                        ui.label("Mode");
                        let previous_mode = sequence.gated_mode;
                        egui::ComboBox::from_id_salt("sequencer_bar_gated_mode")
                            .selected_text(gated_mode_name(sequence.gated_mode))
                            .show_ui(ui, |ui| {
                                for mode in [
                                    GatedSequencerMode::Normal,
                                    GatedSequencerMode::NoReset,
                                    GatedSequencerMode::NoGate,
                                    GatedSequencerMode::NoGateNoReset,
                                    GatedSequencerMode::KeyStep,
                                ] {
                                    ui.selectable_value(
                                        &mut sequence.gated_mode,
                                        mode,
                                        gated_mode_name(mode),
                                    );
                                }
                            });
                        if sequence.gated_mode != previous_mode {
                            engine.set_sequence(
                                LayerTarget::Explicit(layer.into()),
                                SequenceUpdate::GatedMode(sequence.gated_mode),
                            );
                        }
                    }
                    SequencerType::Polyphonic => {
                        let transport = ui.add(
                            egui::Button::new(if playback.running { "Stop" } else { "Play" })
                                .min_size(egui::vec2(TRANSPORT_BUTTON_WIDTH, 0.0)),
                        );
                        if transport.clicked() {
                            engine.set_patch_sequencers_running(
                                layer_mode,
                                layer,
                                !playback.running,
                            );
                        }

                        let recording = state.recording(layer);
                        let mut record_button = egui::Button::selectable(recording, "Record")
                            .min_size(egui::vec2(TRANSPORT_BUTTON_WIDTH, 0.0));
                        if !recording {
                            record_button = record_button.fill(egui::Color32::from_gray(80));
                        }
                        if ui.add(record_button).clicked() {
                            engine
                                .set_sequencer_recording(LayerTarget::Explicit(layer.into()), !recording);
                        }
                    }
                }

                ui.separator();
                // Sized up front like the type selector, to wrap as one.
                let size = egui::vec2(POSITION_WIDTH, ui.spacing().interact_size.y);
                let layout = egui::Layout::left_to_right(egui::Align::Center);
                ui.allocate_ui_with_layout(size, layout, |ui| {
                    ui.label("Position");
                    let (position, _) = position_and_count(state, patch, layer);
                    if ui.button("<").clicked() {
                        move_position(state, patch, layer, -1, engine);
                    }
                    ui.monospace(format!("{:02}", position + 1));
                    if ui.button(">").clicked() {
                        move_position(state, patch, layer, 1, engine);
                    }
                });
                if state.overflow[index] {
                    ui.colored_label(ui.visuals().warn_fg_color, "Chord limited to six notes");
                }
            });
        });
}

fn section_label(ui: &mut egui::Ui, label: &str, height: f32) {
    ui.allocate_ui_with_layout(
        egui::vec2(SECTION_LABEL_WIDTH, height),
        egui::Layout::left_to_right(egui::Align::Center),
        |ui| {
            ui.strong(label);
        },
    );
}

/// Position of the selected sequencer, and the number of steps it runs over.
fn position_and_count(state: &SequencerViewState, patch: &Patch, layer: LayerId) -> (u8, u8) {
    let sequence = &patch.layer(layer).sequence;
    let count = match sequence.sequencer_type {
        SequencerType::Gated => sequence.gated_length,
        SequencerType::Polyphonic => sequence.poly_length,
    };
    let position = state.position(layer, sequence.sequencer_type);
    (position.min(count - 1), count)
}

fn move_position(
    state: &mut SequencerViewState,
    patch: &Patch,
    layer: LayerId,
    delta: i8,
    engine: &SynthEngineControl,
) {
    let (position, count) = position_and_count(state, patch, layer);
    let next = offset_position(position, count, delta);
    let index = layer_index(layer);
    match patch.layer(layer).sequence.sequencer_type {
        SequencerType::Gated => state.gated_position[index] = next,
        SequencerType::Polyphonic => {
            state.cursor[index] = next;
            engine.sequencer_record_command(
                LayerTarget::Explicit(layer.into()),
                SequencerRecordCommand::SetCursor(next),
            );
        }
    }
    state.reveal_position = true;
}

fn offset_position(position: u8, position_count: u8, delta: i8) -> u8 {
    (i16::from(position) + i16::from(delta)).rem_euclid(i16::from(position_count)) as u8
}

fn gated_editor(
    ui: &mut egui::Ui,
    state: &mut SequencerViewState,
    patch: &mut Patch,
    layer: LayerId,
    engine: &SynthEngineControl,
    playback: SequencerPlaybackStatus,
) {
    steps_bar(ui, |ui| {
        let sequence = &mut patch.layer_mut(layer).sequence;
        if widgets::length_knob(ui, &mut sequence.gated_length, 16) {
            engine.set_sequence(
                LayerTarget::Explicit(layer.into()),
                SequenceUpdate::GatedLength(sequence.gated_length),
            );
        }
        ui.separator();
        if !state.confirm_clear_gated {
            if ui.button("Clear gated sequence...").clicked() {
                state.confirm_clear_gated = true;
            }
        } else {
            ui.colored_label(ui.visuals().warn_fg_color, "Clear all four tracks?");
            if ui.button("Confirm clear").clicked() {
                patch.layer_mut(layer).sequence.gated =
                    synth_prophet::rev2::GatedSequence::default();
                engine.clear_sequence(LayerTarget::Explicit(layer.into()), SequenceClear::Gated);
                state.confirm_clear_gated = false;
            }
            if ui.button("Cancel").clicked() {
                state.confirm_clear_gated = false;
            }
        }
    });

    ui.add_space(GRID_MARGIN);
    let length = usize::from(patch.layer(layer).sequence.gated_length);
    egui::ScrollArea::horizontal()
        .id_salt("gated_grid_scroll")
        .show(ui, |ui| {
            egui::Grid::new("gated_grid")
                .striped(true)
                .spacing([POLY_CELL_GAP, GRID_ROW_GAP])
                .show(ui, |ui| {
                    ui.strong("Track");
                    ui.strong("Destination");
                    for step in 0..length {
                        let selected = state.position(layer, SequencerType::Gated) == step as u8;
                        let playing = playback.active_step == Some(step as u8);
                        let response =
                            position_header(ui, step, selected, playing, POLY_CELL_WIDTH);
                        if playing {
                            response.scroll_to_me(Some(egui::Align::Center));
                        } else if selected && state.reveal_position {
                            response.scroll_to_me(None);
                        }
                    }
                    state.reveal_position = false;
                    ui.end_row();

                    for track in 0..4 {
                        ui.strong(format!("{}", track + 1));
                        gated_destination(ui, patch, layer, track, engine);
                        for step in 0..length {
                            let current =
                                patch.layer(layer).sequence.gated.tracks[track].steps[step];
                            let mut raw = i32::from(current.rev2_raw());
                            let response = ui.add_sized(
                                [POLY_CELL_WIDTH, ui.spacing().interact_size.y],
                                egui::DragValue::new(&mut raw)
                                    .range(0..=127)
                                    .speed(0.2)
                                    .custom_formatter(|value, _| gated_value_label(value as u16))
                                    .custom_parser(parse_gated_value),
                            );
                            if response.changed() {
                                let value = GatedStep::from_rev2_raw(raw as u16);
                                write_gated_step(patch, engine, layer, track, step, value);
                            }
                        }
                        ui.end_row();
                    }
                });
        });
    ui.add_space(GRID_MARGIN);
    ui.label(
        "Left/Right: move · Backspace: clear step · Drag or click a value (0-125) · - rest · \
         < back to step 1 · Track 1 gates the envelope",
    );
}

fn write_gated_step(
    patch: &mut Patch,
    engine: &SynthEngineControl,
    layer: LayerId,
    track: usize,
    step: usize,
    value: GatedStep,
) {
    patch.layer_mut(layer).sequence.gated.tracks[track].steps[step] = value;
    engine.set_sequence(
        LayerTarget::Explicit(layer.into()),
        SequenceUpdate::GatedStep {
            track: track as u8,
            step: step as u8,
            value,
        },
    );
}

fn gated_destination(
    ui: &mut egui::Ui,
    patch: &mut Patch,
    layer: LayerId,
    track: usize,
    engine: &SynthEngineControl,
) {
    let current = patch.layer(layer).sequence.gated.tracks[track].destination;
    let mut selected = current;
    egui::ComboBox::from_id_salt(("gated_destination", track))
        .width(130.0)
        .selected_text(gated_destination_name(current))
        .show_ui(ui, |ui| {
            ui.selectable_value(&mut selected, GatedDestination::Off, "Off");
            if matches!(track, 1 | 3) {
                ui.selectable_value(&mut selected, GatedDestination::Slew, "Slew previous track");
            }
            for destination in ModDestination::ALL {
                if destination != ModDestination::Off {
                    ui.selectable_value(
                        &mut selected,
                        GatedDestination::Modulation(destination),
                        destination.name(),
                    );
                }
            }
        });
    if selected != current {
        patch.layer_mut(layer).sequence.gated.tracks[track].destination = selected;
        engine.set_sequence(
            LayerTarget::Explicit(layer.into()),
            SequenceUpdate::GatedDestination {
                track: track as u8,
                destination: selected,
            },
        );
    }
}

fn poly_editor(
    ui: &mut egui::Ui,
    state: &mut SequencerViewState,
    patch: &mut Patch,
    layer: LayerId,
    engine: &SynthEngineControl,
    playback: SequencerPlaybackStatus,
) {
    poly_steps_bar(ui, state, patch, layer, engine);
    let length = usize::from(patch.layer(layer).sequence.poly_length);
    let grid_width = poly_grid_width(length);
    let viewport_width = ui.available_width();
    let mut scroll =
        egui::ScrollArea::horizontal().id_salt(("poly_grid_scroll", layer_index(layer)));
    // The grid must hold still under the pointer and under a cell being typed
    // into: scrolling would move the target of a click or hide the cell.
    let frozen = state.editing_cell() || pointer_holds(ui, ui.available_rect_before_wrap());
    if playback.running
        && !frozen
        && let Some(step) = playback.active_step
    {
        scroll = scroll.horizontal_scroll_offset(poly_follow_offset(step, viewport_width, length));
    }
    let (position, _) = position_and_count(state, patch, layer);
    let reveal = std::mem::take(&mut state.reveal_position);
    ui.add_space(GRID_MARGIN);
    scroll.show_viewport(ui, |ui, viewport| {
        ui.set_min_width(grid_width);
        ui.spacing_mut().item_spacing = egui::vec2(POLY_CELL_GAP, GRID_ROW_GAP);
        if reveal {
            let column = poly_column(ui.max_rect(), usize::from(position));
            ui.scroll_to_rect(column, None);
        }
        let visible_steps = poly_visible_step_range(viewport, length);
        poly_position_headers(ui, state, patch, layer, playback, visible_steps.clone());
        let mut cells = CellEditor {
            edit: &mut state.cell_edit,
            patch,
            engine,
        };
        for lane in 0..POLY_LANE_COUNT {
            poly_lane_rows(ui, &mut cells, layer, lane, visible_steps.clone());
        }
    });
    ui.add_space(GRID_MARGIN);
    ui.label(
        "Left/Right: move · Backspace: clear step · Space: play/stop · \
         Click a cell to type a note (C5) or = (tie)",
    );
}

/// The framed "Steps" section above a step grid.
fn steps_bar(ui: &mut egui::Ui, add_contents: impl FnOnce(&mut egui::Ui)) {
    let available_width = ui.available_width();
    egui::Frame::group(ui.style())
        .inner_margin(egui::Margin::symmetric(10, 8))
        .show(ui, |ui| {
            // Both margins and both borders, so the bars line up on the right.
            ui.set_min_width((available_width - 22.0).max(0.0));
            ui.horizontal_wrapped(|ui| {
                ui.set_row_height(widgets::INLINE_KNOB_HEIGHT);
                section_label(ui, "Steps", widgets::INLINE_KNOB_HEIGHT);
                ui.separator();
                add_contents(ui);
            });
        });
}

fn poly_steps_bar(
    ui: &mut egui::Ui,
    state: &mut SequencerViewState,
    patch: &mut Patch,
    layer: LayerId,
    engine: &SynthEngineControl,
) {
    steps_bar(ui, |ui| {
        let sequence = &mut patch.layer_mut(layer).sequence;
        if widgets::length_knob(ui, &mut sequence.poly_length, POLY_STEP_COUNT as u8) {
            engine.set_sequence(
                LayerTarget::Explicit(layer.into()),
                SequenceUpdate::PolyLength(sequence.poly_length),
            );
        }
        ui.separator();
        if ui.button("Clear cursor step").clicked() {
            let (step, _) = position_and_count(state, patch, layer);
            clear_step(patch, engine, layer, usize::from(step));
        }
        if !state.confirm_clear_poly {
            if ui.button("Clear poly sequence...").clicked() {
                state.confirm_clear_poly = true;
            }
        } else {
            ui.colored_label(ui.visuals().warn_fg_color, "Clear all 64 steps?");
            if ui.button("Confirm clear").clicked() {
                patch.layer_mut(layer).sequence.poly = synth_prophet::rev2::PolySequence::default();
                engine.clear_sequence(
                    LayerTarget::Explicit(layer.into()),
                    SequenceClear::Polyphonic,
                );
                state.confirm_clear_poly = false;
            }
            if ui.button("Cancel").clicked() {
                state.confirm_clear_poly = false;
            }
        }
    });
}

/// Whether the pointer is pressed, or was just released, over `area`.
fn pointer_holds(ui: &egui::Ui, area: egui::Rect) -> bool {
    ui.input(|input| {
        let pointer = &input.pointer;
        (pointer.any_down() && pointer.press_origin().is_some_and(|pos| area.contains(pos)))
            || (pointer.any_released()
                && pointer.interact_pos().is_some_and(|pos| area.contains(pos)))
    })
}

fn poly_position_headers(
    ui: &mut egui::Ui,
    state: &SequencerViewState,
    patch: &Patch,
    layer: LayerId,
    playback: SequencerPlaybackStatus,
    visible_steps: Range<usize>,
) {
    ui.horizontal(|ui| {
        ui.add_space(POLY_GRID_LEADING_WIDTH);
        let (selected, _) = position_and_count(state, patch, layer);
        ui.add_space(visible_steps.start as f32 * POLY_CELL_STRIDE);
        for step in visible_steps {
            position_header(
                ui,
                step,
                usize::from(selected) == step,
                playback.running && playback.active_step == Some(step as u8),
                POLY_CELL_WIDTH,
            );
        }
    });
}

fn poly_lane_rows(
    ui: &mut egui::Ui,
    cells: &mut CellEditor<'_>,
    layer: LayerId,
    lane: usize,
    visible_steps: Range<usize>,
) {
    let row_height = ui.spacing().interact_size.y;
    let rows_height = row_height * 2.0 + ui.spacing().item_spacing.y;
    ui.horizontal(|ui| {
        ui.allocate_ui_with_layout(
            egui::vec2(LANE_NUMBER_WIDTH, rows_height),
            egui::Layout::top_down(egui::Align::Center),
            |ui| {
                ui.add_space((rows_height - row_height) * 0.5);
                ui.strong(format!("{}", lane + 1));
            },
        );
        ui.vertical(|ui| {
            for (label, field) in [("Event", Field::Event), ("Velocity", Field::Velocity)] {
                poly_editor_row(ui, label, visible_steps.clone(), |ui, step| {
                    #[cfg(test)]
                    POLY_CELL_RENDER_COUNT.with(|count| count.set(count.get() + 1));
                    let cell = Cell {
                        layer,
                        lane,
                        step,
                        field,
                    };
                    let size = egui::vec2(POLY_CELL_WIDTH, ui.spacing().interact_size.y);
                    cells.show(ui, cell, size);
                });
            }
        });
    });
}

fn poly_editor_row(
    ui: &mut egui::Ui,
    label: &str,
    visible_steps: Range<usize>,
    mut add_cell: impl FnMut(&mut egui::Ui, usize),
) {
    ui.horizontal(|ui| {
        ui.add_sized(
            [FIELD_LABEL_WIDTH, ui.spacing().interact_size.y],
            egui::Label::new(label),
        );
        ui.add_space(visible_steps.start as f32 * POLY_CELL_STRIDE);
        for step in visible_steps {
            add_cell(ui, step);
        }
    });
}

fn poly_grid_width(length: usize) -> f32 {
    POLY_GRID_LEADING_WIDTH + POLY_CELL_STRIDE * length as f32 - POLY_CELL_GAP
}

/// The part of the grid's `content` to bring into view for `step`, with half a
/// cell to either side. The first step brings the row labels with it.
fn poly_column(content: egui::Rect, step: usize) -> egui::Rect {
    let left = content.left() + POLY_GRID_LEADING_WIDTH + step as f32 * POLY_CELL_STRIDE;
    let start = if step == 0 { content.left() } else { left };
    egui::Rect::from_x_y_ranges(
        start..=left + POLY_CELL_WIDTH * 1.5,
        content.top()..=content.top(),
    )
}

fn poly_visible_step_range(viewport: egui::Rect, length: usize) -> Range<usize> {
    let relative_min = (viewport.min.x - POLY_GRID_LEADING_WIDTH) / POLY_CELL_STRIDE;
    let relative_max = (viewport.max.x - POLY_GRID_LEADING_WIDTH) / POLY_CELL_STRIDE;
    let length = length.min(POLY_STEP_COUNT) as isize;
    let start = (relative_min.floor() as isize - POLY_GRID_OVERSCAN).clamp(0, length) as usize;
    let end =
        (relative_max.ceil() as isize + POLY_GRID_OVERSCAN).clamp(start as isize, length) as usize;
    start..end
}

fn poly_follow_offset(step: u8, viewport_width: f32, length: usize) -> f32 {
    let center = POLY_GRID_LEADING_WIDTH
        + f32::from(step).min((length - 1) as f32) * POLY_CELL_STRIDE
        + POLY_CELL_WIDTH * 0.5;
    (center - viewport_width * 0.5).clamp(0.0, (poly_grid_width(length) - viewport_width).max(0.0))
}

fn position_header(
    ui: &mut egui::Ui,
    step: usize,
    selected: bool,
    playing: bool,
    column_width: f32,
) -> egui::Response {
    let text = position_header_label(step, selected);
    ui.allocate_ui_with_layout(
        egui::vec2(column_width, ui.spacing().interact_size.y),
        egui::Layout::top_down(egui::Align::Center),
        |ui| {
            let mut text = egui::RichText::new(text).monospace();
            if playing {
                text = text.color(ui.visuals().selection.stroke.color);
            }
            ui.label(text);
        },
    )
    .response
}

fn position_header_label(step: usize, selected: bool) -> String {
    if selected {
        format!("[ {:02} ]", step + 1)
    } else {
        format!("  {:02}  ", step + 1)
    }
}

fn layer_index(layer: LayerId) -> usize {
    match layer {
        LayerId::A => 0,
        LayerId::B => 1,
    }
}

fn gated_mode_name(mode: GatedSequencerMode) -> &'static str {
    match mode {
        GatedSequencerMode::Normal => "Normal",
        GatedSequencerMode::NoReset => "No Reset",
        GatedSequencerMode::NoGate => "No Gate",
        GatedSequencerMode::NoGateNoReset => "No Gate / No Reset",
        GatedSequencerMode::KeyStep => "Key Step",
    }
}

fn gated_destination_name(destination: GatedDestination) -> &'static str {
    match destination {
        GatedDestination::Off => "Off",
        GatedDestination::Slew => "Slew previous track",
        GatedDestination::Modulation(destination) => destination.name(),
    }
}

fn gated_value_label(raw: u16) -> String {
    match raw {
        126 => "<".to_owned(),
        127.. => "-".to_owned(),
        value => value.to_string(),
    }
}

fn parse_gated_value(text: &str) -> Option<f64> {
    let text = text.trim();
    if text == "<" || text.eq_ignore_ascii_case("reset") {
        return Some(126.0);
    }
    if text == "-" || text.eq_ignore_ascii_case("rest") {
        return Some(127.0);
    }
    text.parse::<u16>()
        .ok()
        .filter(|value| *value <= 127)
        .map(f64::from)
}

#[cfg(test)]
mod tests {
    use synth_prophet::rev2::{
        PolyLaneStep, PolyNote, PolyVelocity, Rev2Message, SequencerMessage,
    };

    use crate::engine::{AudioCommand, SynthEngineAudio, SynthEngineBridge};

    use super::*;

    const SCREEN: egui::Vec2 = egui::vec2(1_000.0, 800.0);

    #[test]
    fn gated_labels_and_parser_cover_the_special_values() {
        assert_eq!(gated_value_label(0), "0");
        assert_eq!(gated_value_label(125), "125");
        assert_eq!(gated_value_label(126), "<");
        assert_eq!(gated_value_label(127), "-");
        assert_eq!(parse_gated_value("0"), Some(0.0));
        assert_eq!(parse_gated_value("125"), Some(125.0));
        assert_eq!(parse_gated_value("<"), Some(126.0));
        assert_eq!(parse_gated_value("-"), Some(127.0));
        assert_eq!(parse_gated_value("128"), None);
    }

    #[test]
    fn feedback_moves_cursor_and_tracks_overflow_per_layer() {
        let mut state = SequencerViewState::default();
        state.apply_feedback(SequencerFeedback::RecordStatus {
            layer: LayerId::B,
            recording: true,
            cursor: 63,
        });
        assert_eq!(state.cursor[1], 63);
        assert!(state.recording[1]);
        state.apply_feedback(SequencerFeedback::RecordOverflow {
            layer: LayerId::B,
            cursor: 63,
        });
        assert!(state.overflow[1]);
        assert!(!state.overflow[0]);
    }

    #[test]
    fn position_navigation_wraps_at_each_sequence_range() {
        assert_eq!(offset_position(0, 16, -1), 15);
        assert_eq!(offset_position(15, 16, 1), 0);
        assert_eq!(offset_position(0, 64, -1), 63);
        assert_eq!(offset_position(63, 64, 1), 0);
    }

    #[test]
    fn poly_grid_constructs_only_visible_columns_with_overscan() {
        let viewport = egui::Rect::from_min_max(egui::pos2(0.0, 0.0), egui::pos2(640.0, 400.0));
        assert_eq!(poly_visible_step_range(viewport, 64), 0..13);
        assert_eq!(poly_visible_step_range(viewport, 5), 0..5);

        let viewport =
            egui::Rect::from_min_max(egui::pos2(1_000.0, 0.0), egui::pos2(1_640.0, 400.0));
        assert_eq!(poly_visible_step_range(viewport, 64), 17..33);

        let viewport =
            egui::Rect::from_min_max(egui::pos2(3_000.0, 0.0), egui::pos2(3_640.0, 400.0));
        assert_eq!(poly_visible_step_range(viewport, 64), 57..64);
    }

    #[test]
    fn playback_follow_keeps_every_position_in_the_virtualized_range() {
        for viewport_width in [320.0, 640.0, 1_200.0] {
            for step in 0..POLY_STEP_COUNT as u8 {
                let offset = poly_follow_offset(step, viewport_width, 64);
                let viewport = egui::Rect::from_min_max(
                    egui::pos2(offset, 0.0),
                    egui::pos2(offset + viewport_width, 400.0),
                );
                assert!(poly_visible_step_range(viewport, 64).contains(&usize::from(step)));
            }
        }
        assert_eq!(poly_follow_offset(0, 640.0, 64), 0.0);
        assert_eq!(poly_follow_offset(63, poly_grid_width(64) * 2.0, 64), 0.0);
        assert_eq!(poly_follow_offset(7, 640.0, 8), 0.0);
    }

    #[test]
    fn gated_and_polyphonic_positions_are_independent_per_layer() {
        let state = SequencerViewState {
            cursor: [42, 63],
            gated_position: [7, 15],
            ..Default::default()
        };
        assert_eq!(state.position(LayerId::A, SequencerType::Polyphonic), 42);
        assert_eq!(state.position(LayerId::B, SequencerType::Polyphonic), 63);
        assert_eq!(state.position(LayerId::A, SequencerType::Gated), 7);
        assert_eq!(state.position(LayerId::B, SequencerType::Gated), 15);
    }

    #[test]
    fn selected_position_is_bracketed() {
        assert_eq!(position_header_label(0, false), "  01  ");
        assert_eq!(position_header_label(1, true), "[ 02 ]");
    }

    #[test]
    fn typed_note_applies_on_enter() {
        let mut editor = Editor::new();
        editor.click_cell(0, 2, Field::Event);
        editor.type_text("D5");
        assert_eq!(editor.lane(0, 2), PolyLaneStep::default(), "not yet left");
        editor.key(egui::Key::Enter);

        assert_eq!(editor.lane(0, 2), note(62, 127));
        assert!(!editor.state.editing_cell());
        assert_eq!(editor.sent_lanes(), [(2, 0, note(62, 127))]);
    }

    #[test]
    fn leaving_a_cell_applies_it_and_a_note_without_octave_is_rejected() {
        let mut editor = Editor::new();
        editor.set_lane(0, 1, note(60, 90));
        editor.click_cell(0, 0, Field::Event);
        editor.type_text("E5");
        editor.click_cell(0, 1, Field::Event);
        assert_eq!(editor.lane(0, 0), note(64, 127));

        editor.type_text("F");
        editor.click_cell(0, 2, Field::Event);
        assert_eq!(editor.lane(0, 1), note(60, 90));
    }

    #[test]
    fn escape_discards_what_was_typed() {
        let mut editor = Editor::new();
        editor.click_cell(0, 0, Field::Event);
        editor.type_text("E5");
        editor.key(egui::Key::Escape);
        editor.frame(Vec::new());

        assert_eq!(editor.lane(0, 0), PolyLaneStep::default());
        assert!(!editor.state.editing_cell());
    }

    #[test]
    fn a_value_stays_with_its_cell_when_the_grid_scrolls_during_the_edit() {
        let mut editor = Editor::new();
        editor.click_cell(0, 8, Field::Event);
        editor.type_text("D5");
        editor.scroll(-3.0 * POLY_CELL_STRIDE);
        assert!(editor.state.editing_cell(), "the cell is still in view");
        editor.key(egui::Key::Enter);

        assert_eq!(editor.lane(0, 8), note(62, 127));
        assert_eq!(editor.sent_lanes(), [(8, 0, note(62, 127))]);
    }

    #[test]
    fn a_value_is_applied_when_its_cell_scrolls_out_of_view() {
        let mut editor = Editor::new();
        editor.click_cell(0, 1, Field::Event);
        editor.type_text("D5");
        editor.scroll(-40.0 * POLY_CELL_STRIDE);

        assert_eq!(editor.lane(0, 1), note(62, 127));
        assert!(!editor.state.editing_cell());
    }

    #[test]
    fn the_grid_holds_still_for_a_click_and_an_edit_while_playing() {
        let mut editor = Editor::new();
        editor.playing(0);
        editor.frame(Vec::new());
        let before = editor.rect(0, 3, Field::Event);

        editor.pointer(before.center(), true);
        editor.playing(40);
        editor.frame(Vec::new());
        editor.pointer(before.center(), false);
        editor.frame(Vec::new());
        assert!(editor.state.editing_cell(), "the click was lost");

        editor.playing(50);
        editor.frame(Vec::new());
        editor.frame(Vec::new());
        assert_eq!(editor.rect(0, 3, Field::Event), before);

        editor.type_text("D5");
        editor.key(egui::Key::Enter);
        assert_eq!(editor.lane(0, 3), note(62, 127));
    }

    #[test]
    fn up_and_down_apply_and_move_skipping_disabled_cells() {
        let mut editor = Editor::new();
        editor.click_cell(0, 0, Field::Event);
        editor.type_text("D5");
        editor.key(egui::Key::ArrowDown);
        assert_eq!(editor.lane(0, 0), note(62, 127));

        // The note enabled the velocity below it, which is now selected.
        editor.type_text("80");
        editor.key(egui::Key::ArrowDown);
        assert_eq!(editor.lane(0, 0), note(62, 80));

        // Lane 2 has no note, so its velocity is skipped.
        editor.key(egui::Key::ArrowDown);
        editor.type_text("E5");
        editor.key(egui::Key::ArrowUp);
        assert_eq!(editor.lane(2, 0), note(64, 127));
        assert_eq!(editor.lane(1, 0), PolyLaneStep::default());

        editor.type_text("F5");
        editor.key(egui::Key::ArrowUp);
        assert_eq!(editor.lane(1, 0), note(65, 127));
    }

    #[test]
    fn up_from_the_top_cell_applies_it_and_keeps_it_selected() {
        let mut editor = Editor::new();
        editor.click_cell(0, 0, Field::Event);
        editor.type_text("D5");
        editor.key(egui::Key::ArrowUp);
        assert_eq!(editor.lane(0, 0), note(62, 127));

        editor.type_text("E5");
        editor.key(egui::Key::Enter);
        assert_eq!(editor.lane(0, 0), note(64, 127));
    }

    #[test]
    fn delete_clears_the_selected_lane_at_once() {
        for field in [Field::Event, Field::Velocity] {
            let mut editor = Editor::new();
            editor.set_lane(0, 0, note(62, 80));
            editor.set_lane(1, 0, note(65, 80));
            editor.click_cell(0, 0, field);
            editor.key(egui::Key::Delete);

            assert_eq!(editor.lane(0, 0), PolyLaneStep::default());
            assert_eq!(editor.lane(1, 0), note(65, 80));
            assert_eq!(editor.sent_lanes(), [(0, 0, PolyLaneStep::default())]);
        }
    }

    #[test]
    fn backspace_clears_every_lane_of_the_selected_step() {
        for field in [Field::Event, Field::Velocity] {
            let mut editor = Editor::new();
            editor.set_lane(0, 0, note(62, 80));
            editor.set_lane(1, 0, note(65, 80));
            editor.set_lane(0, 1, note(67, 80));
            editor.click_cell(1, 0, field);
            editor.key(egui::Key::Backspace);

            assert_eq!(editor.lane(0, 0), PolyLaneStep::default());
            assert_eq!(editor.lane(1, 0), PolyLaneStep::default());
            assert_eq!(editor.lane(0, 1), note(67, 80), "other steps stay");
        }
    }

    #[test]
    fn erase_keys_edit_the_text_while_typing_and_an_emptied_cell_clears() {
        let mut editor = Editor::new();
        editor.set_lane(0, 0, note(62, 80));
        editor.click_cell(0, 0, Field::Event);
        editor.type_text("E55");
        editor.key(egui::Key::Backspace);
        editor.key(egui::Key::Enter);
        assert_eq!(editor.lane(0, 0), note(64, 80));

        editor.click_cell(0, 0, Field::Event);
        editor.type_text("F");
        editor.key(egui::Key::Backspace);
        editor.key(egui::Key::Backspace);
        assert_eq!(editor.lane(0, 0), note(64, 80), "still being typed");
        editor.click_cell(0, 1, Field::Event);
        assert_eq!(editor.lane(0, 0), PolyLaneStep::default());
    }

    #[test]
    fn only_the_steps_within_the_length_are_drawn() {
        let mut editor = Editor::new();
        editor.patch.layer_a.sequence.poly_length = 4;
        POLY_CELL_RENDER_COUNT.with(|count| count.set(0));
        editor.frame(Vec::new());
        assert_eq!(
            POLY_CELL_RENDER_COUNT.with(std::cell::Cell::get),
            4 * POLY_LANE_COUNT * 2
        );
    }

    #[test]
    fn sequencer_keys_are_removed_from_the_input() {
        let events = vec![
            key_event(egui::Key::Space),
            egui::Event::Text(" ".into()),
            key_event(egui::Key::ArrowLeft),
            key_event(egui::Key::ArrowRight),
            key_event(egui::Key::Backspace),
            key_event(egui::Key::Enter),
        ];
        let mut input = egui::RawInput {
            events: events.clone(),
            ..Default::default()
        };
        assert_eq!(
            take_sequencer_keys(&mut input, true, true, true),
            [
                SequencerKey::PlayStop,
                SequencerKey::Previous,
                SequencerKey::Next,
                SequencerKey::ClearStep
            ]
        );
        assert_eq!(input.events, [key_event(egui::Key::Enter)]);

        let mut input = egui::RawInput {
            events: events.clone(),
            ..Default::default()
        };
        assert!(take_sequencer_keys(&mut input, false, false, false).is_empty());
        assert_eq!(input.events, events);
    }

    #[test]
    fn backspace_without_a_cell_clears_the_step_at_position() {
        let mut editor = Editor::new();
        editor.set_lane(0, 0, note(62, 80));
        editor.set_lane(0, 1, note(65, 80));
        editor.set_lane(1, 1, note(67, 80));
        editor.handle(SequencerKey::Next);
        editor.handle(SequencerKey::ClearStep);

        assert_eq!(editor.lane(0, 1), PolyLaneStep::default());
        assert_eq!(editor.lane(1, 1), PolyLaneStep::default());
        assert_eq!(editor.lane(0, 0), note(62, 80), "other steps stay");
    }

    #[test]
    fn backspace_rests_the_gated_step_without_adding_a_loop_point() {
        let mut editor = Editor::new();
        let sequence = &mut editor.patch.layer_a.sequence;
        sequence.sequencer_type = SequencerType::Gated;
        for track in &mut sequence.gated.tracks {
            track.steps[..2].fill(GatedStep::Value(9));
        }
        sequence.gated.tracks[3].steps[1] = GatedStep::Reset;
        editor.handle(SequencerKey::Next);
        editor.handle(SequencerKey::ClearStep);

        let tracks = &editor.patch.layer_a.sequence.gated.tracks;
        let steps = [0, 1, 2, 3].map(|track| tracks[track].steps[1]);
        let rest = GatedStep::Rest;
        assert_eq!(steps, [rest, rest, rest, GatedStep::Reset]);
        assert_eq!(tracks[0].steps[0], GatedStep::Value(9));
    }

    #[test]
    fn arrow_keys_move_position_within_the_length_and_space_toggles_playback() {
        let mut editor = Editor::new();
        editor.patch.layer_a.sequence.poly_length = 4;
        editor.handle(SequencerKey::Previous);
        assert_eq!(
            position_and_count(&editor.state, &editor.patch, LayerId::A),
            (3, 4)
        );
        editor.handle(SequencerKey::Next);
        assert_eq!(
            position_and_count(&editor.state, &editor.patch, LayerId::A),
            (0, 4)
        );
        editor.commands();

        editor.handle(SequencerKey::PlayStop);
        assert!(matches!(
            editor.commands().as_slice(),
            [Rev2Message::Sequencer(
                SequencerMessage::SetSequencerRunning { running: true, .. }
            )]
        ));
    }

    #[test]
    fn moving_position_scrolls_the_grid_to_show_it() {
        let mut editor = Editor::new();
        editor.patch.layer_a.sequence.poly_length = 64;
        editor.handle(SequencerKey::Previous);
        for _ in 0..60 {
            editor.frame(Vec::new());
        }
        let last = editor.rect(0, 63, Field::Event);
        assert!(last.left() >= 0.0 && last.right() <= SCREEN.x, "{last:?}");
    }

    #[test]
    fn full_range_editors_render_without_mutating_program_data() {
        let (mut audio, bridge) = crate::engine::create_synth_engine_bridge(1);
        let mut state = SequencerViewState::default();
        let mut patch = Patch::default();
        patch.layer_a.sequence.poly.steps[0].lanes[0] = PolyLaneStep {
            note: PolyNote::Note(37),
            velocity: PolyVelocity::Rest,
        };
        patch.layer_a.sequence.poly.steps[1].lanes[0] = PolyLaneStep {
            note: PolyNote::Tie,
            velocity: PolyVelocity::Velocity(91),
        };
        let mut edit_layer = LayerId::A;
        let layer_playback = LayerPlaybackStatus {
            mode: synth_prophet::rev2::LayerMode::Normal,
            edit_layer,
            rendered_mask: 0b01,
            degraded: false,
        };
        let expected = patch.layer_a.sequence;

        POLY_CELL_RENDER_COUNT.with(|count| count.set(0));
        egui::__run_test_ui(|ui| {
            ui.set_width(640.0);
            ui.set_min_height(800.0);
            show(
                ui,
                &mut state,
                &mut patch,
                &mut edit_layer,
                &bridge.control,
                layer_playback,
                [SequencerPlaybackStatus::default(); 2],
            );
        });
        let rendered_cells = POLY_CELL_RENDER_COUNT.with(std::cell::Cell::get);
        assert!(
            rendered_cells <= 13 * 6 * 2,
            "640 px virtualized grid constructed {rendered_cells} cells"
        );
        assert_eq!(patch.layer_a.sequence, expected);
        let mut commands = 0;
        audio.control.drain(|_| commands += 1);
        assert_eq!(commands, 0, "drawing the grid must not emit edits");

        patch.layer_a.sequence.sequencer_type = SequencerType::Gated;
        let expected = patch.layer_a.sequence;
        egui::__run_test_ui(|ui| {
            ui.set_width(640.0);
            ui.set_min_height(800.0);
            show(
                ui,
                &mut state,
                &mut patch,
                &mut edit_layer,
                &bridge.control,
                layer_playback,
                [SequencerPlaybackStatus::default(); 2],
            );
        });
        assert_eq!(patch.layer_a.sequence, expected);
        audio.control.drain(|_| commands += 1);
        assert_eq!(commands, 0, "drawing the grid must not emit edits");
    }

    /// The polyphonic editor of layer A, driven frame by frame.
    struct Editor {
        ctx: egui::Context,
        state: SequencerViewState,
        patch: Patch,
        audio: SynthEngineAudio,
        bridge: SynthEngineBridge,
        playback: SequencerPlaybackStatus,
        time: f64,
    }

    impl Editor {
        fn new() -> Self {
            let (audio, bridge) = crate::engine::create_synth_engine_bridge(1);
            let mut patch = Patch::default();
            patch.layer_a.sequence.poly_length = 64;
            let mut editor = Self {
                ctx: egui::Context::default(),
                state: SequencerViewState::default(),
                patch,
                audio,
                bridge,
                playback: SequencerPlaybackStatus::default(),
                time: 0.0,
            };
            editor.frame(Vec::new());
            editor
        }

        fn frame(&mut self, events: Vec<egui::Event>) {
            // Far enough apart that two clicks never make a double click, and
            // close enough that a press held over a frame is still a click.
            self.time += 0.35;
            let input = egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN)),
                time: Some(self.time),
                events,
                ..Default::default()
            };
            let mut edit_layer = LayerId::A;
            let layer_playback = LayerPlaybackStatus {
                mode: synth_prophet::rev2::LayerMode::Normal,
                edit_layer,
                rendered_mask: 0b01,
                degraded: false,
            };
            let _ = self.ctx.run_ui(input, |ui| {
                egui::CentralPanel::default().show_inside(ui, |ui| {
                    show(
                        ui,
                        &mut self.state,
                        &mut self.patch,
                        &mut edit_layer,
                        &self.bridge.control,
                        layer_playback,
                        [self.playback; 2],
                    );
                });
            });
        }

        fn rect(&self, lane: usize, step: usize, field: Field) -> egui::Rect {
            let cell = Cell {
                layer: LayerId::A,
                lane,
                step,
                field,
            };
            self.ctx.read_response(cell.id()).expect("cell drawn").rect
        }

        fn pointer(&mut self, pos: egui::Pos2, pressed: bool) {
            self.frame(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }

        fn click_cell(&mut self, lane: usize, step: usize, field: Field) {
            let center = self.rect(lane, step, field).center();
            self.pointer(center, true);
            self.pointer(center, false);
            self.frame(Vec::new());
        }

        fn type_text(&mut self, text: &str) {
            for character in text.chars() {
                self.frame(vec![egui::Event::Text(character.to_string())]);
            }
        }

        fn key(&mut self, key: egui::Key) {
            self.frame(vec![key_event(key)]);
            self.frame(Vec::new());
        }

        /// Scrolls the grid sideways with the pointer over it.
        fn scroll(&mut self, points: f32) {
            let over_grid = self.rect(5, 12, Field::Velocity).center();
            self.frame(vec![
                egui::Event::PointerMoved(over_grid),
                egui::Event::MouseWheel {
                    unit: egui::MouseWheelUnit::Point,
                    delta: egui::vec2(points, 0.0),
                    phase: egui::TouchPhase::Move,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
            for _ in 0..10 {
                self.frame(Vec::new());
            }
        }

        fn playing(&mut self, step: u8) {
            self.playback = SequencerPlaybackStatus {
                running: true,
                active_step: Some(step),
            };
        }

        fn handle(&mut self, key: SequencerKey) {
            self.state.handle_key(
                key,
                &mut self.patch,
                LayerId::A,
                &self.bridge.control,
                self.playback,
            );
        }

        fn lane(&self, lane: usize, step: usize) -> PolyLaneStep {
            self.patch.layer_a.sequence.poly.steps[step].lanes[lane]
        }

        fn set_lane(&mut self, lane: usize, step: usize, value: PolyLaneStep) {
            self.patch.layer_a.sequence.poly.steps[step].lanes[lane] = value;
            self.frame(Vec::new());
        }

        fn commands(&mut self) -> Vec<Rev2Message> {
            let mut commands = Vec::new();
            self.audio.control.drain(|command| {
                if let AudioCommand::Control(message) = command {
                    commands.push(message);
                }
            });
            commands
        }

        /// Lane steps sent to the engine since the last call.
        fn sent_lanes(&mut self) -> Vec<(u8, u8, PolyLaneStep)> {
            self.commands()
                .into_iter()
                .filter_map(|message| match message {
                    Rev2Message::Sequencer(SequencerMessage::SetSequence {
                        update: SequenceUpdate::PolyLaneStep { step, lane, value },
                        ..
                    }) => Some((step, lane, value)),
                    _ => None,
                })
                .collect()
        }
    }

    fn key_event(key: egui::Key) -> egui::Event {
        egui::Event::Key {
            key,
            physical_key: Some(key),
            pressed: true,
            repeat: false,
            modifiers: egui::Modifiers::NONE,
        }
    }

    fn note(note: u8, velocity: u8) -> PolyLaneStep {
        PolyLaneStep {
            note: PolyNote::Note(note),
            velocity: PolyVelocity::Velocity(velocity),
        }
    }
}
