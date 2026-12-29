//! What a Hesper patch is to the desktop host: a [`Program`], kept in the JSON
//! form of the preset format.

use noctum_desktop_core::patches::{PatchFormat, history};
use noctum_hesper::instrument::{
    Program,
    preset::json::{self, File},
};

/// The history of the live program.
pub type History = history::History<HesperPatches>;

/// Names Hesper's [`PatchFormat`]; there is no value of it.
pub enum HesperPatches {}

impl PatchFormat for HesperPatches {
    type Patch = Program;
    type File = File;

    const EXTENSION: &'static str = "json";
    // Above those of the files from before the preset format.
    const SCHEMA_VERSION: u8 = 4;

    fn to_file(patch: &Program) -> File {
        json::to_file(patch)
    }

    /// Not a program that this build cannot play whole, so that it never saves
    /// over one.
    fn from_file(file: File) -> Option<Program> {
        let (program, omissions) = json::from_file(file).ok()?;
        (!omissions.any()).then_some(program)
    }

    /// Layer A's, which names the program.
    fn title(patch: &Program) -> &str {
        patch.layer_a.name.as_str()
    }

    /// `layers[0].params.filter_cutoff` as `A filter_cutoff`.
    fn value_name(path: &str) -> String {
        let layer = path
            .strip_prefix("layers[")
            .and_then(|rest| rest.split_once("]."))
            .and_then(|(index, tail)| Some((['A', 'B'].get(index.parse::<usize>().ok()?)?, tail)));
        match layer {
            Some((layer, tail)) => {
                format!("{layer} {}", tail.strip_prefix("params.").unwrap_or(tail))
            }
            None => path.to_owned(),
        }
    }
}

#[cfg(test)]
mod tests {
    use noctum_core::sequencer::{PatternEdit, RowSettings};
    use noctum_desktop_core::patches::history::Source;
    use noctum_hesper::instrument::Program;

    use crate::patch_format::History;

    #[test]
    fn a_change_is_labelled_with_its_layer() {
        let mut history = History::default();
        let base = Program::default();
        let first_cutoff = base.layer_a.filter.cutoff;
        history.observe(&base, "", Source::User);
        for cutoff in [600.0, 1000.0] {
            let mut patch = base.clone();
            patch.layer_a.filter.cutoff = cutoff;
            history.observe(&patch, "", Source::User);
        }
        assert_eq!(history.entries().len(), 2);
        assert_eq!(
            history.entries()[1].label,
            format!("A filter_cutoff: {first_cutoff} -> 1000")
        );
    }

    #[test]
    fn a_replaced_program_is_named_after_layer_a() {
        let mut history = History::default();
        history.observe(&Program::default(), "", Source::User);
        let mut loaded = Program::default();
        let _ = loaded.layer_a.name.push_str("Brass");
        for layer in [&mut loaded.patch.layer_a, &mut loaded.patch.layer_b] {
            layer.filter.cutoff = 300.0;
            layer.filter.resonance = 0.3;
            layer.filter.eg_attack = 0.4;
            layer.filter.eg_decay = 0.5;
            layer.filter.eg_release = 0.6;
            layer.osc_mix = 0.5;
            layer.sub_osc_level = 0.5;
            layer.noise_level = 0.2;
            layer.program_volume = 0.5;
            layer.pan = 0.5;
            layer.bpm = 90.0;
            layer.unison_detune = 10.0;
            for (index, slot) in layer.mod_matrix.free_slots.iter_mut().enumerate() {
                slot.amount = 0.1 + index as f32 * 0.05;
            }
        }
        history.observe(&loaded, "", Source::User);
        assert_eq!(history.entries()[1].label, "Loaded Brass");
    }

    #[test]
    fn undo_and_redo_bring_back_the_patterns() {
        let mut history = History::default();
        let empty = Program::default();
        history.observe(&empty, "", Source::User);
        let mut with_row = empty.clone();
        with_row
            .patterns
            .layer_b
            .selected_mut()
            .apply(PatternEdit::InsertRow {
                row: 0,
                settings: RowSettings::default(),
            });
        history.observe(&with_row, "", Source::User);
        assert_eq!(history.entries().len(), 2);
        assert_eq!(history.undo().unwrap().patch.patterns, empty.patterns);
        assert_eq!(history.redo().unwrap().patch.patterns, with_row.patterns);
    }
}
