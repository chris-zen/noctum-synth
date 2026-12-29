use serde_json::Value;

use noctum_desktop_hesper::mcp as hesper;
use noctum_desktop_selkie::mcp as selkie;
use noctum_desktop_talos::mcp as talos;

/// What an instrument tells clients that does not depend on its live patch, so
/// that the server need not ask the UI thread.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Guide {
    Hesper,
    Selkie,
    Talos,
}

impl Guide {
    /// The answer of `describe_synth`: the parameters of these groups, or
    /// everything there is to know before designing.
    pub fn describe(self, groups: Option<&[String]>) -> Result<Value, String> {
        match self {
            Self::Hesper => hesper::describe(groups),
            Self::Selkie => selkie::describe(groups),
            Self::Talos => talos::describe(groups),
        }
    }

    /// Every parameter with its range, unit and meaning, by group.
    pub fn parameters(self) -> Value {
        match self {
            Self::Hesper => hesper::parameters(),
            Self::Selkie => selkie::parameters(),
            Self::Talos => talos::parameters(),
        }
    }

    /// The rules as Markdown.
    pub fn semantics(self) -> &'static str {
        match self {
            Self::Hesper => hesper::SEMANTICS_GUIDE,
            Self::Selkie => selkie::SEMANTICS_GUIDE,
            Self::Talos => talos::SEMANTICS_GUIDE,
        }
    }

    /// Recipes as Markdown.
    pub fn sound_design(self) -> &'static str {
        match self {
            Self::Hesper => hesper::SOUND_DESIGN_GUIDE,
            Self::Selkie => selkie::SOUND_DESIGN_GUIDE,
            Self::Talos => talos::SOUND_DESIGN_GUIDE,
        }
    }
}
