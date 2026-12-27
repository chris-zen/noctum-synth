//! What the Rev2 answers to the app's MCP server, for AI-assisted sound design.
//!
//! The server and its tools are the app's. What reads or edits the live patch, its
//! library or a buffer comes to [`Rev2::mcp`](crate::Rev2::mcp) on the UI thread:
//! [`answer`] checks what the client wrote, and [`dispatch`] applies it through the
//! same code paths the knobs use. The rest needs no live patch, and runs on the
//! server's threads: [`describe()`], the guides, and a [`RenderSnapshot`], which
//! renders on an engine of its own and never touches the live one.

pub(crate) mod answer;
pub(crate) mod buffers;
mod describe;
pub(crate) mod dispatch;
mod hints;
pub(crate) mod op;
mod params;
mod render;
mod semantics;
mod sequence;

pub use describe::{SOUND_DESIGN_GUIDE, describe, parameters};
pub use render::RenderSnapshot;
pub use semantics::SEMANTICS_GUIDE;
