use serde_json::Value;

use synth_desktop_prophet_rev2::mcp as rev2;

/// What an instrument tells clients that does not depend on its live patch, so
/// that the server need not ask the UI thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Guide {
    Rev2,
}

impl Guide {
    /// The answer of `describe_synth`: the parameters of these groups, or
    /// everything there is to know before designing.
    pub fn describe(self, groups: Option<&[String]>) -> Result<Value, String> {
        match self {
            Self::Rev2 => rev2::describe(groups),
        }
    }

    /// Every parameter with its range, unit and meaning, by group.
    pub fn parameters(self) -> Value {
        match self {
            Self::Rev2 => rev2::parameters(),
        }
    }

    /// The rules as Markdown.
    pub fn semantics(self) -> &'static str {
        match self {
            Self::Rev2 => rev2::SEMANTICS_GUIDE,
        }
    }

    /// Recipes as Markdown.
    pub fn sound_design(self) -> &'static str {
        match self {
            Self::Rev2 => rev2::SOUND_DESIGN_GUIDE,
        }
    }
}
