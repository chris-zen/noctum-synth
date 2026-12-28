//! What a Selkie patch is to the desktop host: a [`Multi`], kept as a
//! [`PatchFile`].

use noctum_desktop_core::patches::{PatchFormat, history, store};
use noctum_selkie::{Multi, PatchFile, TIMBRES_SCHEMA_VERSION};

/// The history of the live patch.
pub type History = history::History<SelkiePatches>;

/// Selkie's library, and which of its patches is loaded.
pub type PatchStore = store::PatchStore<SelkiePatches>;

/// Names Selkie's [`PatchFormat`]; there is no value of it.
pub enum SelkiePatches {}

impl PatchFormat for SelkiePatches {
    type Patch = Multi;
    type File = PatchFile;

    const EXTENSION: &'static str = "selkie";
    const SCHEMA_VERSION: u8 = TIMBRES_SCHEMA_VERSION;

    fn to_file(patch: &Multi) -> PatchFile {
        PatchFile::from(patch)
    }

    fn from_file(file: PatchFile) -> Option<Multi> {
        file.into_multi()
    }

    fn same(a: &Multi, b: &Multi) -> bool {
        a == b
    }

    /// A patch has no name but that of its file.
    fn title(_patch: &Multi) -> &str {
        ""
    }

    fn value_name(path: &str) -> String {
        path.to_owned()
    }
}

#[cfg(test)]
mod tests {
    use noctum_desktop_core::patches::{PatchFormat, history::Source};
    use noctum_selkie::{ExciterEngine, Multi, ParamId, Program};

    use crate::patch_format::{History, SelkiePatches};

    #[test]
    fn a_change_is_labelled_with_its_value() {
        let mut history = History::default();
        let mut patch = Multi::default();
        history.observe(&patch, "", Source::User);
        let before = patch.layer(0).program.resonator.damping;
        patch.set_param(0, ParamId::ResonatorDamping, 0.75);
        history.observe(&patch, "", Source::User);
        assert_eq!(
            history.entries()[1].label,
            format!("resonator.damping: {before} -> 0.75")
        );
        assert_eq!(
            history
                .undo()
                .unwrap()
                .patch
                .layer(0)
                .program
                .resonator
                .damping,
            before
        );
    }

    #[test]
    fn an_old_file_with_a_missing_field_still_loads() {
        for resonator in ["resonator", "body"] {
            let text = format!(r#"{{"schema_version": 1, "{resonator}": {{"engine": "modal"}}}}"#);
            let loaded = SelkiePatches::parse(&text).unwrap();
            let mut expected = Program::default();
            expected.resonator.engine = noctum_selkie::ResonatorEngine::Modal;
            assert_eq!(loaded, Multi::from(expected));
        }
    }

    #[test]
    fn a_file_of_a_newer_version_is_refused() {
        assert!(SelkiePatches::parse(r#"{"schema_version": 200}"#).is_err());
        assert!(SelkiePatches::parse("{").is_err());
    }

    /// The files hold an engine by its name.
    #[test]
    fn every_value_and_engine_loads_back() {
        let mut moved = Program::default();
        for (index, id) in ParamId::ALL.into_iter().enumerate() {
            moved.set_param(id, index as f32 * 0.09);
        }
        let engines = ExciterEngine::ALL.map(|engine| {
            let mut patch = Program::default();
            patch.exciter.engine = engine;
            patch
        });
        for patch in engines.into_iter().chain([moved]) {
            let text =
                serde_json::to_string(&SelkiePatches::to_file(&patch.clone().into())).unwrap();
            assert_eq!(SelkiePatches::parse(&text), Ok(patch.into()));
        }
    }
}
