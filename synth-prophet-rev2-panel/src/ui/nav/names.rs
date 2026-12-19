//! The screen's own names, where those of `synth-prophet` do not fit a column.

use synth_prophet::rev2::{DedicatedModSource, ModDestination, ModSource};

/// In the order of [`ModDestination`].
pub(crate) const DESTINATIONS: [&str; ModDestination::COUNT] = [
    "Off",
    "Osc 1 Freq",
    "Osc 2 Freq",
    "Osc All Freq",
    "Osc Mix",
    "Noise Level",
    "Sub Level",
    "Osc 1 Shape",
    "Osc 2 Shape",
    "Osc All Shape",
    "Filter Cutoff",
    "Filter Reso",
    "Filter Audio",
    "VCA",
    "Pan",
    "LFO 1 Freq",
    "LFO 2 Freq",
    "LFO 3 Freq",
    "LFO 4 Freq",
    "LFO All Freq",
    "LFO 1 Amt",
    "LFO 2 Amt",
    "LFO 3 Amt",
    "LFO 4 Amt",
    "LFO All Amt",
    "LPF Env Amt",
    "Amp Env Amt",
    "Env 3 Amt",
    "Env All Amt",
    "LPF Attack",
    "VCA Attack",
    "Env 3 Attack",
    "Env All Attack",
    "LPF Decay",
    "VCA Decay",
    "Env 3 Decay",
    "Env All Decay",
    "LPF Release",
    "VCA Release",
    "Env 3 Release",
    "Env All Release",
    "Mod 1 Amt",
    "Mod 2 Amt",
    "Mod 3 Amt",
    "Mod 4 Amt",
    "Mod 5 Amt",
    "Mod 6 Amt",
    "Mod 7 Amt",
    "Mod 8 Amt",
    "Osc Slop",
    "FX Mix",
    "FX Param 1",
    "FX Param 2",
];

pub(crate) fn source(source: ModSource) -> &'static str {
    match source {
        ModSource::ExpressionPedal => "Exp Pedal",
        ModSource::NoteNumber => "Note Num",
        other => other.name(),
    }
}

pub(crate) fn dedicated(source: DedicatedModSource) -> &'static str {
    match source {
        DedicatedModSource::Footswitch => "Footswitch",
        other => other.name(),
    }
}

pub(crate) const GATED_MODES: [&str; 5] =
    ["Normal", "No Reset", "No Gate", "No Gate/Reset", "Key Step"];

pub(crate) const SUSTAIN_MODES: [&str; 3] = ["Arp Hold", "Sustain", "Momentary"];
