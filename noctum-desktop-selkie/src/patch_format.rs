//! What a Selkie patch is to the desktop host: a [`Multi`], kept in the
//! JSON form of the preset format.

use noctum_desktop_core::patches::{PatchFormat, history, store};
use noctum_selkie::{
    Multi,
    preset::json::{self, File},
};

/// The history of the live patch.
pub type History = history::History<SelkiePatches>;

/// Selkie's library, and which of its patches is loaded.
pub type PatchStore = store::PatchStore<SelkiePatches>;

/// Names Selkie's [`PatchFormat`]; there is no value of it.
pub enum SelkiePatches {}

impl PatchFormat for SelkiePatches {
    type Patch = Multi;
    type File = File;

    const EXTENSION: &'static str = "selkie";
    // Above those of the files from before the preset format.
    const SCHEMA_VERSION: u8 = 5;

    /// Without a name: a patch has none but that of its file.
    fn to_file(patch: &Multi) -> File {
        json::to_file(patch, "")
    }

    /// Not a program that this build cannot play whole, so that it never saves
    /// over one.
    fn from_file(file: File) -> Option<Multi> {
        let (setup, _, omissions) = json::from_file(file).ok()?;
        (!omissions.any()).then_some(setup)
    }

    fn same(a: &Multi, b: &Multi) -> bool {
        a == b
    }

    /// A patch has no name but that of its file.
    fn title(_patch: &Multi) -> &str {
        ""
    }

    /// `layers[0].params.resonator_damping` as `resonator_damping`, and the
    /// same of another timbre with its number before it.
    fn value_name(path: &str) -> String {
        let layer = path
            .strip_prefix("layers[")
            .and_then(|rest| rest.split_once("]."))
            .and_then(|(index, tail)| Some((index.parse::<usize>().ok()?, tail)));
        let Some((index, tail)) = layer else {
            return path.to_owned();
        };
        let name = tail.strip_prefix("params.").unwrap_or(tail);
        match index {
            0 => name.to_owned(),
            _ => format!("timbre {} {name}", index + 1),
        }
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
            format!("resonator_damping: {before} -> 0.75")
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
    fn a_file_that_this_build_cannot_play_whole_is_refused() {
        let mut file = serde_json::to_value(SelkiePatches::to_file(&Multi::default())).unwrap();
        file["layers"][0]["params"]["a_later_value"] = 0.5.into();
        assert!(SelkiePatches::parse(&file.to_string()).is_err());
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
