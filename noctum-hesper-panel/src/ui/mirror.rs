//! Hands what the synth is playing from the audio task to the screen.
//!
//! The audio task owns the engine, so the screen works on a copy.

use noctum_core::sequencer::PatternBank;
use noctum_hesper::instrument::{
    ControlMessage, FilterParam, LayerId, LayerMode, LayerPatch, MIDI_CC_FILTER_CUTOFF,
    MIDI_CC_FILTER_RESONANCE, ParamId, changes_program, is_layer_setup, midi_filter_cutoff_hz,
};
use noctum_panel::mirror::Mirror;

use crate::ui::pattern::PatternCopy;

/// What the screen shows of the program.
pub struct Snapshot {
    /// The layer the encoders edit.
    pub layer: LayerPatch,
    /// The selected pattern of that layer.
    pub pattern: PatternCopy,
    pub mode: LayerMode,
    pub split_point: u8,
    pub edit_layer: LayerId,
}

/// The slot with what the screen shows. A [`Feed`] is the audio task's side of
/// it.
pub type PatchMirror = Mirror<Snapshot>;

/// What the audio task remembers for the screen.
pub struct Feed {
    /// Something changed since the last copy.
    dirty: bool,
    /// Where the filter controllers left the voices, which the program does not
    /// record.
    cutoff: Option<f32>,
    resonance: Option<f32>,
}

impl Default for Feed {
    fn default() -> Self {
        Self {
            dirty: true,
            cutoff: None,
            resonance: None,
        }
    }
}

impl Feed {
    /// Takes note of a command on its way to the engine.
    pub fn observe(&mut self, command: impl Into<ControlMessage>) {
        let command = command.into();
        match command {
            ControlMessage::SetParam { param, .. } => match ParamId::from_index(param) {
                Some(ParamId::Filter(FilterParam::Cutoff)) => self.cutoff = None,
                Some(ParamId::Filter(FilterParam::Resonance)) => self.resonance = None,
                _ => {}
            },
            ControlMessage::ControlChange { controller, value } => match controller {
                MIDI_CC_FILTER_CUTOFF => {
                    self.cutoff = Some(midi_filter_cutoff_hz(value));
                    self.dirty = true;
                }
                MIDI_CC_FILTER_RESONANCE => {
                    self.resonance = Some(value.clamp(0.0, 1.0));
                    self.dirty = true;
                }
                _ => {}
            },
            _ => {}
        }
        self.dirty |= changes_program(&command) || is_layer_setup(&command);
    }

    /// A new program is playing.
    pub fn program_changed(&mut self) {
        self.cutoff = None;
        self.resonance = None;
        self.dirty = true;
    }

    /// Copies the edit layer into `mirror`, if something changed and the screen
    /// has read the last copy.
    pub fn publish(
        &mut self,
        mirror: &PatchMirror,
        layer: &LayerPatch,
        patterns: Option<&PatternBank>,
        mode: LayerMode,
        split_point: u8,
        edit_layer: LayerId,
    ) {
        if !self.dirty {
            return;
        }
        let (cutoff, resonance) = (self.cutoff, self.resonance);
        self.dirty = !mirror.write(|slot| {
            let snapshot = slot.get_or_insert_with(|| Snapshot {
                layer: LayerPatch::default(),
                pattern: PatternCopy::new(),
                mode,
                split_point,
                edit_layer,
            });
            snapshot.layer.clone_from(layer);
            snapshot.pattern.copy(patterns);
            snapshot.mode = mode;
            snapshot.split_point = split_point;
            snapshot.edit_layer = edit_layer;
            if let Some(cutoff) = cutoff {
                snapshot.layer.filter.cutoff = cutoff;
            }
            if let Some(resonance) = resonance {
                snapshot.layer.filter.resonance = resonance;
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use noctum_hesper::instrument::{
        ControlMessage, FilterParam, LayerId, LayerMode, LayerPatch, LayerTarget,
        MIDI_CC_FILTER_RESONANCE, ParamId,
    };

    use crate::ui::mirror::{Feed, PatchMirror};

    #[test]
    fn a_copy_is_made_once_per_change_and_waits_for_the_reader() {
        let (mirror, mut feed) = (PatchMirror::new(), Feed::default());
        let mut layer = LayerPatch::default();
        assert_eq!(resonance_read(&mirror), None);

        publish(&mut feed, &mirror, &layer);
        layer.filter.resonance = 0.5;
        feed.program_changed();
        // The first copy has not been read: the new one waits.
        publish(&mut feed, &mirror, &layer);
        assert_eq!(
            resonance_read(&mirror),
            Some(LayerPatch::default().filter.resonance)
        );
        publish(&mut feed, &mirror, &layer);
        assert_eq!(resonance_read(&mirror), Some(0.5));

        publish(&mut feed, &mirror, &layer);
        assert_eq!(resonance_read(&mirror), None);
    }

    #[test]
    fn a_filter_controller_shows_until_the_value_is_set_again() {
        let (mirror, mut feed) = (PatchMirror::new(), Feed::default());
        let layer = LayerPatch::default();
        feed.observe(ControlMessage::ControlChange {
            controller: MIDI_CC_FILTER_RESONANCE,
            value: 0.75,
        });
        publish(&mut feed, &mirror, &layer);
        assert_eq!(resonance_read(&mirror), Some(0.75));

        feed.observe(ControlMessage::SetParam {
            target: LayerTarget::Edit,
            param: ParamId::Filter(FilterParam::Resonance).into(),
            value: layer.filter.resonance,
        });
        publish(&mut feed, &mirror, &layer);
        assert_eq!(resonance_read(&mirror), Some(layer.filter.resonance));
    }

    fn publish(feed: &mut Feed, mirror: &PatchMirror, layer: &LayerPatch) {
        feed.publish(mirror, layer, None, LayerMode::Normal, 60, LayerId::A);
    }

    fn resonance_read(mirror: &PatchMirror) -> Option<f32> {
        let mut resonance = None;
        mirror.read(|snapshot| resonance = Some(snapshot.layer.filter.resonance));
        resonance
    }
}
