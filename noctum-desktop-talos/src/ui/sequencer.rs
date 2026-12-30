//! Talos's sequencer: what the sequencer views of the desktop host ask of it.

use noctum_core::{
    control::ModDestinationIndex,
    sequencer::{BankEdit, Pattern, PatternBank},
};
use noctum_desktop_core::sequencer::{
    Destination, Drum, SequencerHost, SequencerPlaybackStatus, Tempo,
};
use noctum_talos::{
    FIRST_ROW_NOTE, Kit, KitParam, ParamId, Program, VOICES, VoiceParam, glide_seconds,
    pattern_target, pattern_target_index,
};

use crate::output::Control;

/// The patterns of the live program, and the engine that plays them. No message has
/// patterns, so the MIDI output is told only the tempo.
pub struct TalosSequencer<'a> {
    pub program: &'a mut Program,
    pub control: &'a Control,
    pub playback: SequencerPlaybackStatus,
    /// The tempo of the MIDI clock while one is followed, in place of the kit's.
    pub followed_bpm: Option<f32>,
}

impl SequencerHost for TalosSequencer<'_> {
    fn layer_names(&self) -> &'static [&'static str] {
        &["Talos"]
    }

    fn bank(&self, _layer: usize) -> &PatternBank {
        &self.program.patterns
    }

    fn bank_mut(&mut self, _layer: usize) -> &mut PatternBank {
        &mut self.program.patterns
    }

    fn send_edit(&mut self, _layer: usize, edit: BankEdit) {
        self.control.engine.edit_pattern(edit);
    }

    fn send_change(&mut self, _layer: usize, before: &PatternBank) -> bool {
        let engine = &self.control.engine;
        engine.change_patterns(before, &self.program.patterns)
    }

    fn reload(&mut self, _layer: usize) {
        self.control.engine.play_program(self.program);
    }

    fn playback(&self, _layer: usize) -> SequencerPlaybackStatus {
        self.playback
    }

    fn record(&mut self, _layer: usize, recording: bool) {
        self.control.engine.record_pattern(recording);
    }

    fn run(&mut self, _layer: usize, running: bool) {
        self.control.engine.run_sequencer(running);
    }

    fn tempo(&self, _layer: usize) -> Tempo {
        Tempo {
            bpm: self.followed_bpm.unwrap_or(self.program.kit.bpm),
            follows_clock: self.followed_bpm.is_some(),
        }
    }

    fn set_bpm(&mut self, _layer: usize, bpm: f32) {
        let id = ParamId::Kit(KitParam::Bpm);
        self.program.kit.set_param(id, bpm);
        self.control.set_param(id, bpm);
    }

    fn drums(&self) -> Vec<Drum> {
        let rows = (FIRST_ROW_NOTE..).zip(0..VOICES);
        rows.map(|(note, voice)| Drum {
            note,
            name: voice_name(&self.program.kit, voice),
        })
        .collect()
    }

    fn unnamed_pattern(&self, pattern: &Pattern) -> &'static str {
        let mut steps = pattern.rows.iter().flat_map(|row| row.note_steps());
        if steps.any(|step| step.on) {
            "Beat"
        } else {
            "Empty"
        }
    }

    fn destinations(&self) -> impl Iterator<Item = ModDestinationIndex> {
        ParamId::all().filter_map(pattern_target_index)
    }

    fn destination(&self, index: ModDestinationIndex) -> Option<Destination> {
        let name = match pattern_target(index)? {
            ParamId::Voice(voice, param) => {
                let voice = usize::from(voice);
                let name = voice_name(&self.program.kit, voice);
                format!("{name} {}", param_name(&self.program.kit, voice, param)).into()
            }
            ParamId::Kit(KitParam::Drive) => "Kit Drive".into(),
            ParamId::Kit(KitParam::Level) => "Kit Level".into(),
            ParamId::Kit(KitParam::Coupling) => "Coupling".into(),
            id => id.spec().label.into(),
        };
        Some(Destination {
            name,
            semitones: None,
        })
    }

    fn glide_seconds(&self, time: f32) -> f32 {
        glide_seconds(time)
    }
}

/// What a voice is called wherever there may be two of a model.
pub fn voice_name(kit: &Kit, voice: usize) -> String {
    format!("{} {}", kit.voices[voice].model.label(), voice + 1)
}

/// The name of a knob of a voice, which for two of them depends on the model.
pub fn param_name(kit: &Kit, voice: usize, param: VoiceParam) -> &'static str {
    let [first, second] = kit.voices[voice].model.own_knobs();
    match param {
        VoiceParam::Model => "Model",
        VoiceParam::Tune => "Tune",
        VoiceParam::Decay => "Decay",
        VoiceParam::Color => "Color",
        VoiceParam::Shape => "Shape",
        VoiceParam::Own1 => first,
        VoiceParam::Own2 => second,
        VoiceParam::Level => "Level",
        VoiceParam::Pan => "Pan",
        VoiceParam::Drive => "Drive",
        VoiceParam::Choke => "Choke",
        VoiceParam::Note => "Note",
        VoiceParam::Mute => "Mute",
        VoiceParam::Delay => "Delay",
        VoiceParam::Reverb => "Reverb",
    }
}

#[cfg(test)]
mod tests {
    use eframe::egui;

    use noctum_desktop_core::sequencer::{PatternKey, PatternView, sequencer_tab};
    use noctum_talos::{FACTORY_KITS, drum_pattern, voice_of_row};

    use crate::test_engine::Played;

    use super::*;

    #[test]
    fn edits_of_the_editor_reach_the_program_and_the_engine() {
        let mut played = Played::new();
        let control = played.control();
        let mut program = Program::default();
        control.play_program(&program);
        let mut view = PatternView::for_drums();
        let mut host = host(&mut program, &control);
        host.set_bpm(0, 90.0);
        for key in [PatternKey::Toggle, PatternKey::Mute] {
            view.handle_key(key, &mut host, 0);
        }
        let row = &program.patterns.selected().rows[0];
        assert!(row.note_steps()[0].on && row.settings.muted);
        played.take();
        assert_eq!(played.engine.patterns(), Some(&program.patterns));
        assert_eq!(played.engine.kit().bpm, 90.0);
    }

    #[test]
    fn every_target_and_every_drum_has_a_name_of_its_own() {
        let played = Played::new();
        let control = played.control();
        let mut program = Program::default();
        let host = host(&mut program, &control);
        let mut names: Vec<_> = host
            .destinations()
            .map(|index| host.destination(index).unwrap().name)
            .collect();
        assert!(names.contains(&"Kick 1 Punch".into()));
        let count = names.len();
        names.sort_unstable();
        names.dedup();
        assert_eq!(names.len(), count);
        for (voice, drum) in host.drums().into_iter().enumerate() {
            assert_eq!(voice_of_row(drum.note), Some(voice));
        }
        assert_eq!(host.drums()[3].name, "Hat 4");
        assert_eq!(host.unnamed_pattern(&drum_pattern()), "Empty");
        let beat = FACTORY_KITS[0].program();
        assert_eq!(host.unnamed_pattern(beat.patterns.selected()), "Beat");
    }

    #[test]
    fn the_page_draws_a_running_pattern() {
        let played = Played::new();
        let control = played.control();
        let mut program = FACTORY_KITS[0].program();
        let mut view = PatternView::for_drums();
        let mut host = host(&mut program, &control);
        host.playback.running = true;
        let ctx = egui::Context::default();
        for _ in 0..3 {
            let _ = ctx.run_ui(egui::RawInput::default(), |ui| {
                sequencer_tab(ui, &mut view, &mut host, 0);
            });
        }
    }

    fn host<'a>(program: &'a mut Program, control: &'a Control) -> TalosSequencer<'a> {
        TalosSequencer {
            program,
            control,
            playback: SequencerPlaybackStatus::default(),
            followed_bpm: None,
        }
    }
}
