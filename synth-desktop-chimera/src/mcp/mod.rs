//! What Chimera answers to the app's MCP server, for AI-assisted sound design.
//!
//! The server and its tools are the app's. What reads or edits the live patch, its
//! library or a buffer comes to [`Chimera::mcp`](crate::Chimera::mcp) on the UI thread,
//! and `answer` does it. The rest needs no live patch and runs on the server's threads:
//! [`describe()`], the guides, and a [`RenderSnapshot`], which renders on an engine of
//! its own and never touches the live one.

pub(crate) mod answer;
mod describe;
mod hints;
mod render;
mod sequence;

pub use describe::{SEMANTICS_GUIDE, SOUND_DESIGN_GUIDE, describe, parameters};
pub use render::RenderSnapshot;
