//! What an offline render has to play. Each instrument renders it with an engine
//! of its own.

/// A note to play during a render.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RenderNote {
    pub note: u8,
    /// 0..1.
    pub velocity: f32,
    pub start_s: f32,
    pub length_s: f32,
}

/// What to play and for how long.
#[derive(Debug, Clone, PartialEq)]
pub struct RenderRequest {
    pub notes: Vec<RenderNote>,
    pub duration_s: f32,
    /// Starts the sequencers of the audible layers at time zero.
    pub run_sequencer: bool,
    pub controllers: Controllers,
}

/// Where the mod wheel and the aftertouch stand during a render, from 0 to 1.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Controllers {
    pub mod_wheel: f32,
    pub aftertouch: f32,
}
