//! What a Talos patch is to the desktop host: a [`Program`], kept in the JSON
//! form of the preset format.

use noctum_desktop_core::patches::{PatchFormat, history, store};
use noctum_talos::{Program, preset::json};

/// The history of the live program.
pub type History = history::History<TalosPatches>;

/// Talos's library, and which of its programs is loaded.
pub type PatchStore = store::PatchStore<TalosPatches>;

/// Names Talos's [`PatchFormat`]; there is no value of it.
pub enum TalosPatches {}

impl PatchFormat for TalosPatches {
    type Patch = Program;
    type File = json::File;

    const EXTENSION: &'static str = "talos";
    /// Of the autosave and the history, which hold programs.
    const SCHEMA_VERSION: u8 = 2;

    fn to_file(patch: &Program) -> json::File {
        json::to_file(patch, "")
    }

    /// A program that would play only in part is refused, so that it is never
    /// saved over.
    fn from_file(file: json::File) -> Option<Program> {
        let (program, _, omissions) = json::from_file(file).ok()?;
        (!omissions.any()).then_some(program)
    }

    /// Which pattern is selected is no change: MIDI notes select them while it plays.
    fn same(a: &Program, b: &Program) -> bool {
        a.kit == b.kit && a.patterns.patterns() == b.patterns.patterns()
    }

    /// A program has no name but that of its file.
    fn title(_patch: &Program) -> &str {
        ""
    }

    fn value_name(path: &str) -> String {
        let name = path.strip_prefix("layers[0].").unwrap_or(path);
        name.strip_prefix("params.").unwrap_or(name).to_owned()
    }
}

#[cfg(test)]
mod tests {
    use noctum_core::sequencer::BankEdit;
    use noctum_desktop_core::patches::{PatchFormat, history::Source};
    use noctum_talos::{FACTORY_KITS, ParamId, Program, VoiceParam};

    use crate::patch_format::{History, TalosPatches};

    #[test]
    fn a_change_is_labelled_with_its_value() {
        let mut history = History::default();
        let mut patch = Program::default();
        history.observe(&patch, "", Source::User);
        let id = ParamId::Voice(2, VoiceParam::Decay);
        let before = patch.kit.param(id);
        patch.kit.set_param(id, 0.75);
        history.observe(&patch, "", Source::User);
        let label = &history.entries()[1].label;
        assert!(
            label.ends_with(&format!("voice_3_decay: {before} -> 0.75")),
            "{label}"
        );
        assert_eq!(history.undo().unwrap().patch.kit.param(id), before);
    }

    #[test]
    fn a_file_that_this_build_cannot_play_whole_is_refused() {
        let program = Program::default();
        let mut file = serde_json::to_value(TalosPatches::to_file(&program)).unwrap();
        assert_eq!(TalosPatches::parse(&file.to_string()), Ok(program));
        file["layers"][0]["params"]["voice_1_model"] = "Theremin".into();
        assert!(TalosPatches::parse(&file.to_string()).is_err());
        file["version"] = 200.into();
        assert!(TalosPatches::parse(&file.to_string()).is_err());
        assert!(TalosPatches::parse("{").is_err());
    }

    #[test]
    fn another_selected_pattern_is_the_same_patch() {
        let program = FACTORY_KITS[0].program();
        let mut other = program.clone();
        other.patterns.apply(BankEdit::Select {
            pattern: 1,
            now: false,
        });
        assert_ne!(program, other);
        assert!(TalosPatches::same(&program, &other));
        other.kit.voices[0].level = 0.1;
        assert!(!TalosPatches::same(&program, &other));
    }
}
