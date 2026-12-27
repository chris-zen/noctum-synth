//! What Chimera has for the tools of the app's MCP server: the [`GUIDE`] to its
//! parameters, and offline renders ([`render()`]).

mod render;

pub use render::{Controllers, RenderNote, render};

/// What the parameters mean and how they work together, for an AI client.
pub const GUIDE: &str = include_str!("guide.md");
