//! The parameter tabs: what each of the eight encoder positions changes.

use synth_prophet::rev2::{
    AmpParam, ArpParam, AuxEnvParam, EffectParam, EnvId, EnvParam, FilterParam, GlobalParam,
    LfoParam, LfoSlot, OscParam, OscSlot, ParamId, Rev2Param, VoiceParam,
};

use crate::ui::{
    draw::waveform::Waveform,
    nav::names::{DESTINATIONS, SUSTAIN_MODES},
    widgets::COLUMNS,
};

/// What the column above a value encoder changes.
#[derive(Clone, Copy)]
pub(crate) enum Control {
    /// A parameter shown as its spec says: a knob for a number, a list for a
    /// choice.
    Param(ParamId),
    /// A choice whose names in the spec do not fit a column.
    Named(ParamId, &'static [&'static str]),
    /// A waveform, drawn as well as named.
    Wave(ParamId, &'static [(Waveform, &'static str)]),
    /// How many voices a unison note takes, up to what one layer has.
    UnisonVoices,
    /// One oscillator's glide, in milliseconds.
    Glide(OscSlot),
    /// Both oscillators' glide at once.
    GlideBoth,
    /// Hertz, or a step length while the LFO follows the clock.
    LfoRate(LfoSlot),
    /// The first or second knob of the effect, named by the effect.
    EffectKnob(usize),
    /// Which MIDI channel to listen on: a device setting, not a parameter.
    MidiChannel,
    /// The output level of the whole synth: not stored in the patch.
    MasterVolume,
}

#[derive(Clone, Copy)]
pub(crate) struct Knob {
    pub(crate) label: &'static str,
    pub(crate) control: Control,
}

#[derive(Clone, Copy)]
pub(crate) struct Switch {
    /// `None` reads "On" or "Off".
    pub(crate) label: Option<&'static str>,
    pub(crate) id: ParamId,
}

/// The picture under the columns.
#[derive(Clone, Copy)]
pub(crate) enum Picture {
    Oscillator(OscSlot),
    Lfo(LfoSlot),
    Envelope(EnvId),
    Filter,
}

/// Tabs that belong together: the control encoder jumps between these when
/// turned while pushed.
#[derive(Clone, Copy, Eq, PartialEq)]
pub(crate) enum Section {
    Oscillators,
    Unison,
    Glide,
    Filter,
    Amplifier,
    Envelope3,
    Lfos,
    Effects,
    Arpeggiator,
    Misc,
}

pub(crate) struct Page {
    pub(crate) tab: &'static str,
    pub(crate) section: Section,
    pub(crate) knobs: [Option<Knob>; COLUMNS],
    pub(crate) switches: [Option<Switch>; COLUMNS],
    pub(crate) picture: Option<Picture>,
}

pub(crate) const PAGE_COUNT: usize = 20;

pub(crate) const PAGES: [Page; PAGE_COUNT] = [
    oscillator("OSC1", OscSlot::Osc1),
    oscillator("OSC2", OscSlot::Osc2),
    page(
        "OSC ALL",
        Section::Oscillators,
        [
            param("Sub", ParamId::rev2(Rev2Param::SubLevel)),
            param("Noise", ParamId::rev2(Rev2Param::NoiseLevel)),
            param("Mix", ParamId::rev2(Rev2Param::Mix)),
            param("Slop", ParamId::rev2(Rev2Param::Slop)),
        ],
    ),
    Page {
        switches: [power(voice(VoiceParam::UnisonEnabled)), None, None, None],
        ..page(
            "UNISON",
            Section::Unison,
            [
                knob("Voices", Control::UnisonVoices),
                param("Detune", voice(VoiceParam::UnisonDetune)),
                param("Key Mode", voice(VoiceParam::KeyMode)),
                None,
            ],
        )
    },
    Page {
        switches: [power(voice(VoiceParam::GlideEnabled)), None, None, None],
        ..page(
            "GLIDE",
            Section::Glide,
            [
                param("Mode", voice(VoiceParam::GlideMode)),
                knob("Rate 1", Control::Glide(OscSlot::Osc1)),
                knob("Rate 2", Control::Glide(OscSlot::Osc2)),
                knob("Rate 1+2", Control::GlideBoth),
            ],
        )
    },
    Page {
        switches: [
            switch("4-Pole", ParamId::Filter(FilterParam::Poles)),
            None,
            None,
            None,
        ],
        picture: Some(Picture::Filter),
        ..page(
            "FILTER",
            Section::Filter,
            [
                param("Cutoff", ParamId::Filter(FilterParam::Cutoff)),
                param("Reso", ParamId::Filter(FilterParam::Resonance)),
                param("Env Amt", ParamId::Env(EnvId::Filter, EnvParam::Amount)),
                param("Key Trk", ParamId::Filter(FilterParam::KeyTrack)),
            ],
        )
    },
    page(
        "FILTER+",
        Section::Filter,
        [
            param("Velocity", ParamId::Env(EnvId::Filter, EnvParam::Velocity)),
            param("Audio Mod", ParamId::Filter(FilterParam::AudioMod)),
            param("Env Delay", ParamId::Env(EnvId::Filter, EnvParam::Delay)),
            None,
        ],
    ),
    envelope("FILT ENV", Section::Filter, EnvId::Filter),
    page(
        "AMP",
        Section::Amplifier,
        [
            param("Level", ParamId::Global(GlobalParam::ProgramVolume)),
            param("Velocity", ParamId::Env(EnvId::Amp, EnvParam::Velocity)),
            param("Env Amt", ParamId::Env(EnvId::Amp, EnvParam::Amount)),
            param("Env Delay", ParamId::Env(EnvId::Amp, EnvParam::Delay)),
        ],
    ),
    page(
        "AMP+",
        Section::Amplifier,
        [
            param("Pan Sprd", ParamId::Amp(AmpParam::PanSpread)),
            param("Pan Mode", ParamId::Amp(AmpParam::PanModMode)),
            None,
            None,
        ],
    ),
    envelope("AMP ENV", Section::Amplifier, EnvId::Amp),
    Page {
        switches: [
            switch("Loop", ParamId::AuxEnv(AuxEnvParam::Loop)),
            None,
            None,
            None,
        ],
        ..page(
            "ENV3",
            Section::Envelope3,
            [
                knob(
                    "Dest",
                    Control::Named(ParamId::AuxEnv(AuxEnvParam::Destination), &DESTINATIONS),
                ),
                param("Amount", ParamId::Env(EnvId::Aux, EnvParam::Amount)),
                param("Velocity", ParamId::Env(EnvId::Aux, EnvParam::Velocity)),
                param("Delay", ParamId::Env(EnvId::Aux, EnvParam::Delay)),
            ],
        )
    },
    envelope("ENV3+", Section::Envelope3, EnvId::Aux),
    lfo("LFO1", LfoSlot::Lfo1),
    lfo("LFO2", LfoSlot::Lfo2),
    lfo("LFO3", LfoSlot::Lfo3),
    lfo("LFO4", LfoSlot::Lfo4),
    Page {
        switches: [
            power(ParamId::Effect(EffectParam::Enabled)),
            // Shown for the delays only.
            switch("Clk Sync", ParamId::Effect(EffectParam::ClockSync)),
            None,
            None,
        ],
        ..page(
            "FX",
            Section::Effects,
            [
                param("Type", ParamId::Effect(EffectParam::Type)),
                param("Mix", ParamId::Effect(EffectParam::Mix)),
                knob("", Control::EffectKnob(1)),
                knob("", Control::EffectKnob(2)),
            ],
        )
    },
    Page {
        switches: [
            power(ParamId::Arp(ArpParam::Enabled)),
            switch("Hold", ParamId::Arp(ArpParam::Hold)),
            switch("Relatch", ParamId::Arp(ArpParam::Relatch)),
            switch("Beat Sync", ParamId::Arp(ArpParam::BeatSync)),
        ],
        ..page(
            "ARP",
            Section::Arpeggiator,
            [
                param("Mode", ParamId::Arp(ArpParam::Mode)),
                param("Range", ParamId::Arp(ArpParam::Range)),
                param("Repeats", ParamId::Arp(ArpParam::Repeats)),
                knob(
                    "Sustain",
                    Control::Named(ParamId::Arp(ArpParam::SustainMode), &SUSTAIN_MODES),
                ),
            ],
        )
    },
    page(
        "MISC",
        Section::Misc,
        [
            param("Bend", voice(VoiceParam::PitchBendRange)),
            knob("MIDI Ch", Control::MidiChannel),
            knob("Master", Control::MasterVolume),
            None,
        ],
    ),
];

pub(crate) const TABS: [&str; PAGE_COUNT] = {
    let mut tabs = [""; PAGE_COUNT];
    let mut index = 0;
    while index < PAGE_COUNT {
        tabs[index] = PAGES[index].tab;
        index += 1;
    }
    tabs
};

const OSCILLATOR_WAVES: [(Waveform, &str); 4] = [
    (Waveform::Saw, "Saw"),
    (Waveform::SawTriangle, "Saw+Tri"),
    (Waveform::Triangle, "Triangle"),
    (Waveform::Pulse, "Pulse"),
];

const LFO_WAVES: [(Waveform, &str); 5] = [
    (Waveform::Triangle, "Triangle"),
    (Waveform::Saw, "Saw"),
    (Waveform::ReverseSaw, "Reverse Saw"),
    (Waveform::Square, "Square"),
    (Waveform::SampleAndHold, "S & H"),
];

const fn page(tab: &'static str, section: Section, knobs: [Option<Knob>; COLUMNS]) -> Page {
    Page {
        tab,
        section,
        knobs,
        switches: [None; COLUMNS],
        picture: None,
    }
}

const fn oscillator(tab: &'static str, slot: OscSlot) -> Page {
    // Only oscillator 1 can be synced to the other.
    let sync = match slot {
        OscSlot::Osc1 => switch("Sync", ParamId::rev2(Rev2Param::HardSync)),
        OscSlot::Osc2 => None,
    };
    Page {
        tab,
        section: Section::Oscillators,
        knobs: [
            param("Freq", ParamId::rev2_osc(slot, OscParam::Pitch)),
            param("Fine", ParamId::rev2_osc(slot, OscParam::FineTune)),
            knob(
                "Shape",
                Control::Wave(
                    ParamId::rev2_osc(slot, OscParam::Waveform),
                    &OSCILLATOR_WAVES,
                ),
            ),
            param("Shape Mod", ParamId::rev2_osc(slot, OscParam::Shape)),
        ],
        switches: [
            power(ParamId::rev2_osc(slot, OscParam::Enabled)),
            switch("Key", ParamId::rev2_osc(slot, OscParam::KeyTrack)),
            switch("Reset", ParamId::rev2_osc(slot, OscParam::NoteReset)),
            sync,
        ],
        picture: Some(Picture::Oscillator(slot)),
    }
}

const fn envelope(tab: &'static str, section: Section, env: EnvId) -> Page {
    Page {
        picture: Some(Picture::Envelope(env)),
        ..page(
            tab,
            section,
            [
                param("Attack", ParamId::Env(env, EnvParam::Attack)),
                param("Decay", ParamId::Env(env, EnvParam::Decay)),
                param("Sustain", ParamId::Env(env, EnvParam::Sustain)),
                param("Release", ParamId::Env(env, EnvParam::Release)),
            ],
        )
    }
}

const fn lfo(tab: &'static str, slot: LfoSlot) -> Page {
    Page {
        switches: [
            switch("Clk Sync", ParamId::Lfo(slot, LfoParam::ClockSync)),
            switch("Key Sync", ParamId::Lfo(slot, LfoParam::KeySync)),
            None,
            None,
        ],
        picture: Some(Picture::Lfo(slot)),
        ..page(
            tab,
            Section::Lfos,
            [
                knob(
                    "Dest",
                    Control::Named(ParamId::Lfo(slot, LfoParam::Destination), &DESTINATIONS),
                ),
                knob(
                    "Shape",
                    Control::Wave(ParamId::Lfo(slot, LfoParam::Waveform), &LFO_WAVES),
                ),
                knob("Rate", Control::LfoRate(slot)),
                param("Amount", ParamId::Lfo(slot, LfoParam::Depth)),
            ],
        )
    }
}

const fn knob(label: &'static str, control: Control) -> Option<Knob> {
    Some(Knob { label, control })
}

const fn param(label: &'static str, id: ParamId) -> Option<Knob> {
    knob(label, Control::Param(id))
}

const fn switch(label: &'static str, id: ParamId) -> Option<Switch> {
    Some(Switch {
        label: Some(label),
        id,
    })
}

const fn power(id: ParamId) -> Option<Switch> {
    Some(Switch { label: None, id })
}

const fn voice(param: VoiceParam) -> ParamId {
    ParamId::Voice(param)
}
