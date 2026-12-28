//! The parameter tabs: what each of the eight encoder positions changes.

use noctum_hesper::instrument::{
    AmpParam, ArpParam, AuxEnvParam, EffectParam, EnvId, EnvParam, FilterParam, HesperParam,
    LayerParam, LfoParam, LfoSlot, OscParam, OscSlot, ParamId, VoiceParam,
};
use noctum_panel::nav::page::{self, Control, Key, Knobs, knob, special, tab_names};

use crate::ui::{
    draw::waveform::Waveform,
    nav::names::{DESTINATIONS, SUSTAIN_MODES},
};

/// The knobs that are more than one parameter.
#[derive(Clone, Copy)]
pub enum Special {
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

/// The picture under the columns.
#[derive(Clone, Copy)]
pub enum Picture {
    Oscillator(OscSlot),
    Lfo(LfoSlot),
    Envelope(EnvId),
    Filter,
}

type Page = page::Page<Special, Picture>;
type Knob = page::Knob<Special>;

/// Tabs that belong together: the control encoder jumps between these when
/// turned while pushed.
#[derive(Clone, Copy)]
enum Section {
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

pub(crate) const PAGE_COUNT: usize = 20;

pub(crate) const PAGES: [Page; PAGE_COUNT] = [
    oscillator("OSC1", OscSlot::Osc1),
    oscillator("OSC2", OscSlot::Osc2),
    page(
        "OSC ALL",
        Section::Oscillators,
        [
            param("Sub", ParamId::hesper(HesperParam::SubLevel)),
            param("Noise", ParamId::hesper(HesperParam::NoiseLevel)),
            param("Mix", ParamId::hesper(HesperParam::Mix)),
            param("Slop", ParamId::hesper(HesperParam::Slop)),
        ],
    ),
    Page {
        keys: [power(voice(VoiceParam::UnisonEnabled)), None, None, None],
        ..page(
            "UNISON",
            Section::Unison,
            [
                special("Voices", Special::UnisonVoices),
                param("Detune", voice(VoiceParam::UnisonDetune)),
                param("Key Mode", voice(VoiceParam::KeyMode)),
                None,
            ],
        )
    },
    Page {
        keys: [power(voice(VoiceParam::GlideEnabled)), None, None, None],
        ..page(
            "GLIDE",
            Section::Glide,
            [
                param("Mode", voice(VoiceParam::GlideMode)),
                special("Rate 1", Special::Glide(OscSlot::Osc1)),
                special("Rate 2", Special::Glide(OscSlot::Osc2)),
                special("Rate 1+2", Special::GlideBoth),
            ],
        )
    },
    Page {
        keys: [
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
            param("Level", ParamId::Layer(LayerParam::ProgramVolume)),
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
        keys: [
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
                    Control::Named(
                        ParamId::AuxEnv(AuxEnvParam::Destination).param_index(),
                        &DESTINATIONS,
                    ),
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
        keys: [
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
                special("", Special::EffectKnob(1)),
                special("", Special::EffectKnob(2)),
            ],
        )
    },
    Page {
        keys: [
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
                    Control::Named(
                        ParamId::Arp(ArpParam::SustainMode).param_index(),
                        &SUSTAIN_MODES,
                    ),
                ),
            ],
        )
    },
    page(
        "MISC",
        Section::Misc,
        [
            param("Bend", voice(VoiceParam::PitchBendRange)),
            special("MIDI Ch", Special::MidiChannel),
            special("Master", Special::MasterVolume),
            None,
        ],
    ),
];

pub(crate) const TABS: [&str; PAGE_COUNT] = tab_names(&PAGES);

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

const fn page(tab: &'static str, section: Section, knobs: Knobs<Special>) -> Page {
    page::page(tab, section as u8, knobs)
}

const fn oscillator(tab: &'static str, slot: OscSlot) -> Page {
    // Only oscillator 1 can be synced to the other.
    let sync = match slot {
        OscSlot::Osc1 => switch("Sync", ParamId::hesper(HesperParam::HardSync)),
        OscSlot::Osc2 => None,
    };
    Page {
        tab,
        section: Section::Oscillators as u8,
        knobs: [
            param("Freq", ParamId::hesper_osc(slot, OscParam::Pitch)),
            param("Fine", ParamId::hesper_osc(slot, OscParam::FineTune)),
            knob(
                "Shape",
                Control::Wave(
                    ParamId::hesper_osc(slot, OscParam::Waveform).param_index(),
                    &OSCILLATOR_WAVES,
                ),
            ),
            param("Shape Mod", ParamId::hesper_osc(slot, OscParam::Shape)),
        ],
        keys: [
            power(ParamId::hesper_osc(slot, OscParam::Enabled)),
            switch("Key", ParamId::hesper_osc(slot, OscParam::KeyTrack)),
            switch("Reset", ParamId::hesper_osc(slot, OscParam::NoteReset)),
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
        keys: [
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
                    Control::Named(
                        ParamId::Lfo(slot, LfoParam::Destination).param_index(),
                        &DESTINATIONS,
                    ),
                ),
                knob(
                    "Shape",
                    Control::Wave(
                        ParamId::Lfo(slot, LfoParam::Waveform).param_index(),
                        &LFO_WAVES,
                    ),
                ),
                special("Rate", Special::LfoRate(slot)),
                param("Amount", ParamId::Lfo(slot, LfoParam::Depth)),
            ],
        )
    }
}

const fn param(label: &'static str, id: ParamId) -> Option<Knob> {
    page::param(label, id.param_index())
}

const fn switch(label: &'static str, id: ParamId) -> Option<Key> {
    page::switch(label, id.param_index())
}

const fn power(id: ParamId) -> Option<Key> {
    page::power(id.param_index())
}

const fn voice(param: VoiceParam) -> ParamId {
    ParamId::Voice(param)
}
