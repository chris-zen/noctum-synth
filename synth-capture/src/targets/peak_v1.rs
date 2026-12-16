//! Novation Peak adapter, used as the analog-filter reference.
//!
//! Source for every CC/NRPN number, range and default: Novation, *Peak User
//! Guide* ("Peak 1.2 Manual - English.pdf", downloads.novationmusic.com/
//! novation/synthesisers/peak), section "MIDI parameters list" (pages 40-43).
//! Init Patch values come from page 38; waveform, voice mode, key tracking and
//! shape descriptions from pages 17-29.
//!
//! The guide lists the 0..=255 controls as "CC pair" but does **not** say how
//! the value splits across the two controllers. This adapter assumes the usual
//! MIDI MSB/LSB layout (CC *n* and CC *n*+32 carrying `value << 6`):
//! MSB = `value >> 1`, LSB = `(value & 1) << 6`. The operator procedure in
//! `docs/characterise-a-filter-peak.md` verifies this against a MIDI monitor.
//!
//! NRPN values are 7-bit and travel in Data Entry MSB (CC 6) only. CC 38, the
//! usual Data Entry LSB, is an Oscillator 2 control on the Peak and must never
//! be sent as part of an NRPN.

use crate::{
    domain::{
        DurationSecs, FilterId, FilterPoles, FilterTopology, MidiChannel, MidiNote, MidiVelocity,
        OscillatorId, OscillatorWaveform, ParameterSetting, UnitInterval,
    },
    midi::MidiTransport,
    project::sha256_bytes,
    protocols::TargetCapabilities,
    targets::{
        AudioRequirements, OperatorSetupStep, SettlePolicy, SynthTarget, TargetDescriptor,
        TargetError, note_off_status, note_on_status,
        nrpn::{PARAMETER_LSB_CC, PARAMETER_MSB_CC, VALUE_MSB_CC},
        send_cc,
    },
};

pub const TARGET_ID: &str = "peak-v1";
pub const TARGET_REVISION: &str = "peak-v1";
pub const ADAPTER_REVISION: &str = "1";
pub const REQUIRED_SAMPLE_RATE_HZ: u32 = 96_000;

/// Noise mixer level (of 255) used when a protocol asks for the noise source.
/// Mid-travel leaves headroom so response measurements stay near small-signal.
pub const NOISE_STIMULUS_LEVEL: u8 = 128;

const MOD_WHEEL_CC: u8 = 1;
const DAMPER_CC: u8 = 64;
const ALL_NOTES_OFF_CC: u8 = 123;
const FULL_LEVEL: u8 = 255;
const CENTER_7BIT: u8 = 64;
const CENTER_8BIT: u8 = 128;
const ENV_DEPTH_SPAN: f32 = 63.0;
const FINE_TUNE_CENTS_SPAN: f32 = 100.0;
const SQUARE_DUTY: f32 = 0.5;
const WAVE_TRIANGLE: u8 = 1;
const WAVE_SAW: u8 = 2;
const WAVE_PULSE: u8 = 3;
const SLOPE_12_DB: u8 = 0;
const SLOPE_24_DB: u8 = 1;
const MOD_MATRIX_SLOTS: u8 = 16;
const MOD_SOURCE_1_LSB: u8 = 0;
const MOD_SOURCE_2_LSB: u8 = 1;
const MOD_DEPTH_LSB: u8 = 2;
const MOD_DESTINATION_LSB: u8 = 3;
const CC_PAIR_ENCODING: &str = "cc-pair msb=value>>1 lsb=(value&1)<<6";

/// How one Peak parameter is addressed over MIDI.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Control {
    Cc(u8),
    CcPair(u8, u8),
    Nrpn(u8, u8),
}

// (control, semantic, maximum, capture-neutral value). Reset sends the rows in
// this order. The table is the adapter contract and therefore participates in
// the project scientific fingerprint.
const MAPPING_ROWS: &[(Control, &str, u8, u8)] = &[
    (Control::Nrpn(0, 121), "arp_on", 1, 0),
    (Control::Nrpn(0, 122), "arp_key_latch", 1, 0),
    (Control::Nrpn(0, 2), "voice_mode_mono", 4, 0),
    (Control::Nrpn(0, 3), "voice_unison", 4, 0),
    (Control::Nrpn(0, 4), "voice_unison_detune", 127, 0),
    (Control::Nrpn(0, 5), "voice_unison_spread", 127, 0),
    (
        Control::Nrpn(0, 6),
        "voice_keyboard_octave",
        67,
        CENTER_7BIT,
    ),
    (Control::Nrpn(0, 7), "voice_pre_glide", 76, CENTER_7BIT),
    (Control::Cc(35), "glide_on", 1, 0),
    (Control::Cc(114), "animate1_hold", 1, 0),
    (Control::Cc(115), "animate2_hold", 1, 0),
    (Control::Nrpn(0, 9), "osc_divergence", 127, 0),
    (Control::Nrpn(0, 10), "osc_drift", 127, 0),
    (Control::Nrpn(0, 11), "osc_noise_lpf", 127, 127),
    (Control::Cc(3), "osc1_range", 66, CENTER_7BIT),
    (Control::CcPair(14, 46), "osc1_coarse", 255, CENTER_8BIT),
    (Control::CcPair(15, 47), "osc1_fine", 228, CENTER_8BIT),
    (Control::Cc(9), "osc1_mod_env2_pitch", 127, CENTER_7BIT),
    (Control::CcPair(16, 48), "osc1_lfo2_pitch", 255, CENTER_8BIT),
    (Control::Nrpn(0, 14), "osc1_wave", 4, WAVE_SAW),
    (Control::Nrpn(0, 16), "osc1_shape_source", 2, 0),
    (Control::Cc(12), "osc1_shape", 127, CENTER_7BIT),
    (Control::Cc(119), "osc1_mod_env1_shape", 127, CENTER_7BIT),
    (Control::Cc(33), "osc1_lfo1_shape", 127, CENTER_7BIT),
    (Control::Cc(34), "osc1_vsync", 127, 0),
    (Control::Nrpn(0, 17), "osc1_saw_density", 127, 0),
    (Control::Nrpn(0, 19), "osc1_fixed_note", 88, 0),
    (Control::Cc(37), "osc2_range", 66, CENTER_7BIT),
    (Control::CcPair(17, 49), "osc2_coarse", 255, CENTER_8BIT),
    (Control::CcPair(18, 50), "osc2_fine", 228, CENTER_8BIT),
    (Control::Cc(38), "osc2_mod_env2_pitch", 127, CENTER_7BIT),
    (Control::CcPair(19, 51), "osc2_lfo2_pitch", 255, CENTER_8BIT),
    (Control::Nrpn(0, 23), "osc2_wave", 4, WAVE_SAW),
    (Control::Nrpn(0, 25), "osc2_shape_source", 2, 0),
    (Control::Cc(39), "osc2_shape", 127, CENTER_7BIT),
    (Control::Cc(40), "osc2_mod_env1_shape", 127, CENTER_7BIT),
    (Control::Cc(41), "osc2_lfo1_shape", 127, CENTER_7BIT),
    (Control::Cc(42), "osc2_vsync", 127, 0),
    (Control::Nrpn(0, 26), "osc2_saw_density", 127, 0),
    (Control::Nrpn(0, 28), "osc2_fixed_note", 88, 0),
    (Control::Cc(65), "osc3_range", 66, CENTER_7BIT),
    (Control::CcPair(20, 52), "osc3_coarse", 255, CENTER_8BIT),
    (Control::CcPair(21, 53), "osc3_fine", 228, CENTER_8BIT),
    (Control::Cc(43), "osc3_mod_env2_pitch", 127, CENTER_7BIT),
    (Control::CcPair(22, 54), "osc3_lfo2_pitch", 255, CENTER_8BIT),
    (Control::Cc(71), "osc3_shape", 127, CENTER_7BIT),
    (Control::Cc(72), "osc3_mod_env1_shape", 127, CENTER_7BIT),
    (Control::Cc(73), "osc3_lfo1_shape", 127, CENTER_7BIT),
    (Control::Cc(44), "osc3_vsync", 127, 0),
    (Control::CcPair(23, 55), "mixer_osc1", 255, FULL_LEVEL),
    (Control::CcPair(24, 56), "mixer_osc2", 255, 0),
    (Control::CcPair(25, 57), "mixer_osc3", 255, 0),
    (Control::CcPair(26, 58), "mixer_ring", 255, 0),
    (Control::CcPair(27, 59), "mixer_noise", 255, 0),
    (Control::Nrpn(0, 41), "mixer_patch_level", 127, 64),
    (Control::Nrpn(0, 42), "mixer_vca_gain", 127, 127),
    (Control::Nrpn(0, 43), "mixer_dry_level", 127, 127),
    (Control::Cc(80), "filter_overdrive", 127, 0),
    (Control::Cc(36), "filter_post_drive", 127, 0),
    (Control::Nrpn(0, 45), "filter_slope", 1, SLOPE_24_DB),
    (Control::Nrpn(0, 46), "filter_shape_low_pass", 2, 0),
    (Control::Cc(75), "filter_key_tracking", 127, 0),
    (Control::Cc(79), "filter_resonance", 127, 0),
    (Control::CcPair(29, 61), "filter_frequency", 255, FULL_LEVEL),
    (
        Control::CcPair(28, 60),
        "filter_lfo1_depth",
        255,
        CENTER_8BIT,
    ),
    (Control::Cc(76), "filter_osc3_mod", 127, 0),
    (Control::Cc(77), "filter_amp_env_depth", 127, CENTER_7BIT),
    (Control::Cc(78), "filter_mod_env1_depth", 127, CENTER_7BIT),
    (Control::Nrpn(0, 48), "filter_divergence", 127, 0),
    (Control::Cc(86), "amp_env_attack", 127, 0),
    (Control::Cc(87), "amp_env_decay", 127, 0),
    (Control::Cc(88), "amp_env_sustain", 127, 127),
    (Control::Cc(89), "amp_env_release", 127, 8),
    (Control::Nrpn(0, 55), "amp_env_velocity", 127, CENTER_7BIT),
    (Control::Cc(104), "distortion_level", 127, 0),
    (Control::Nrpn(0, 88), "effects_master_bypass", 1, 1),
    (Control::Cc(105), "chorus_level", 127, 0),
    (Control::Cc(108), "delay_level", 127, 0),
    (Control::Cc(112), "reverb_level", 127, 0),
];

pub struct PeakV1 {
    channel: MidiChannel,
}

impl PeakV1 {
    pub fn new(channel: MidiChannel) -> Self {
        Self { channel }
    }

    fn send(
        &self,
        midi: &mut dyn MidiTransport,
        semantic: &str,
        value: u8,
    ) -> Result<(), TargetError> {
        let (control, _) = lookup(semantic)?;
        send_control(midi, self.channel, control, value)
    }

    fn select_waveform(
        &self,
        midi: &mut dyn MidiTransport,
        oscillator: OscillatorId,
        waveform: OscillatorWaveform,
    ) -> Result<(), TargetError> {
        let wave = match waveform {
            OscillatorWaveform::Saw => WAVE_SAW,
            OscillatorWaveform::Triangle => WAVE_TRIANGLE,
            OscillatorWaveform::Pulse => WAVE_PULSE,
            OscillatorWaveform::Noise => {
                for semantic in ["mixer_osc1", "mixer_osc2", "mixer_osc3", "mixer_ring"] {
                    self.send(midi, semantic, 0)?;
                }
                return self.send(midi, "mixer_noise", NOISE_STIMULUS_LEVEL);
            }
        };
        let prefix = oscillator_prefix(oscillator);
        self.send(midi, "mixer_noise", 0)?;
        self.send(midi, &format!("{prefix}_wave"), wave)?;
        self.send(midi, &format!("{prefix}_shape"), CENTER_7BIT)?;
        self.send(midi, mixer_semantic(oscillator), FULL_LEVEL)
    }
}

impl SynthTarget for PeakV1 {
    fn descriptor(&self) -> TargetDescriptor {
        descriptor()
    }

    fn capabilities(&self) -> TargetCapabilities {
        capabilities()
    }

    fn audio_requirements(&self) -> AudioRequirements {
        AudioRequirements {
            required_sample_rate_hz: Some(REQUIRED_SAMPLE_RATE_HZ),
            require_native_float32: true,
        }
    }

    fn operator_setup_steps(&self) -> Vec<OperatorSetupStep> {
        setup_steps(self.channel)
    }

    fn reset(&mut self, midi: &mut dyn MidiTransport) -> Result<(), TargetError> {
        send_cc(midi, self.channel, ALL_NOTES_OFF_CC, 0)?;
        send_cc(midi, self.channel, DAMPER_CC, 0)?;
        send_cc(midi, self.channel, MOD_WHEEL_CC, 0)?;
        midi.send(&[0xE0 | (self.channel.get() - 1), 0, CENTER_7BIT])?;
        for &(control, _, _, neutral) in MAPPING_ROWS {
            send_control(midi, self.channel, control, neutral)?;
        }
        // A zero-depth slot is inert whatever the Init Patch left in it.
        for slot in 1..=MOD_MATRIX_SLOTS {
            for (lsb, value) in [
                (MOD_DEPTH_LSB, CENTER_7BIT),
                (MOD_SOURCE_1_LSB, 0),
                (MOD_SOURCE_2_LSB, 0),
                (MOD_DESTINATION_LSB, 0),
            ] {
                send_control(midi, self.channel, Control::Nrpn(slot, lsb), value)?;
            }
        }
        midi.flush()?;
        Ok(())
    }

    fn set_parameter(
        &mut self,
        midi: &mut dyn MidiTransport,
        setting: &ParameterSetting,
    ) -> Result<(), TargetError> {
        match setting {
            ParameterSetting::OscillatorWaveform {
                oscillator,
                waveform,
            } => self.select_waveform(midi, *oscillator, *waveform),
            ParameterSetting::OscillatorPulseWidth {
                oscillator,
                normalized,
            } => {
                // The guide only fixes one point of the shape law: centre is square.
                if (normalized.get() - SQUARE_DUTY).abs() > f32::EPSILON {
                    return Err(TargetError::UnsupportedParameter(
                        "peak-v1 only maps a 50% pulse width",
                    ));
                }
                let semantic = format!("{}_shape", oscillator_prefix(*oscillator));
                self.send(midi, &semantic, CENTER_7BIT)
            }
            ParameterSetting::OscillatorLevel {
                oscillator,
                normalized,
            } => self.send(
                midi,
                mixer_semantic(*oscillator),
                scale(*normalized, FULL_LEVEL),
            ),
            ParameterSetting::OscillatorMix(mix) => {
                let two = scale(*mix, FULL_LEVEL);
                self.send(midi, "mixer_osc1", FULL_LEVEL - two)?;
                self.send(midi, "mixer_osc2", two)
            }
            ParameterSetting::OscillatorFineTune {
                oscillator,
                normalized,
            } => {
                let semantic = format!("{}_fine", oscillator_prefix(*oscillator));
                let value = offset(CENTER_8BIT, normalized.get() * FINE_TUNE_CENTS_SPAN);
                self.send(midi, &semantic, value)
            }
            ParameterSetting::NoiseLevel(level) => {
                self.send(midi, "mixer_noise", scale(*level, FULL_LEVEL))
            }
            ParameterSetting::FilterSelection(FilterId::One) => Ok(()),
            ParameterSetting::FilterPoles(poles) => self.send(
                midi,
                "filter_slope",
                match poles {
                    FilterPoles::Two => SLOPE_12_DB,
                    FilterPoles::Four => SLOPE_24_DB,
                },
            ),
            ParameterSetting::FilterCutoffNormalized(cutoff) => {
                self.send(midi, "filter_frequency", scale(*cutoff, FULL_LEVEL))
            }
            ParameterSetting::FilterResonance(resonance) => {
                self.send(midi, "filter_resonance", scale(*resonance, 127))
            }
            ParameterSetting::FilterEnvelopeAmount(amount) => self.send(
                midi,
                "filter_mod_env1_depth",
                offset(CENTER_7BIT, amount.get() * ENV_DEPTH_SPAN),
            ),
            ParameterSetting::DriveAmount(drive) => {
                self.send(midi, "filter_overdrive", scale(*drive, 127))
            }
            ParameterSetting::ProgramLevel(level) => {
                self.send(midi, "mixer_patch_level", scale(*level, 127))
            }
            ParameterSetting::VoiceDispersion(dispersion) => {
                let value = scale(*dispersion, 127);
                self.send(midi, "osc_drift", value)?;
                self.send(midi, "osc_divergence", value)?;
                self.send(midi, "filter_divergence", value)
            }
            ParameterSetting::UnisonEnabled(false) => self.send(midi, "voice_unison", 0),
            ParameterSetting::UnisonEnabled(true)
            | ParameterSetting::OscillatorTuneSemitones { .. }
            | ParameterSetting::OscillatorKeyboardTracking { .. }
            | ParameterSetting::OscillatorLowFrequencyMode { .. }
            | ParameterSetting::OscillatorSyncEnabled(_)
            | ParameterSetting::OscillatorSlop { .. }
            | ParameterSetting::FilterSelection(FilterId::Two)
            | ParameterSetting::Filter2CutoffNormalized(_)
            | ParameterSetting::Filter2Resonance(_)
            | ParameterSetting::Filter2Mode(_)
            | ParameterSetting::Filter2BandPass(_)
            | ParameterSetting::AmplifierEnvelope(_)
            | ParameterSetting::FilterEnvelope(_)
            | ParameterSetting::MasterLevel(_)
            | ParameterSetting::LfoRate { .. }
            | ParameterSetting::LfoDepth { .. }
            | ParameterSetting::LfoDestination { .. }
            | ParameterSetting::LfoModulation { .. } => Err(TargetError::UnsupportedParameter(
                "parameter is not available on peak-v1",
            )),
        }
    }

    fn note_on(
        &mut self,
        midi: &mut dyn MidiTransport,
        note: MidiNote,
        velocity: MidiVelocity,
    ) -> Result<(), TargetError> {
        midi.send(&[note_on_status(self.channel), note.get(), velocity.get()])?;
        Ok(())
    }

    fn note_off(
        &mut self,
        midi: &mut dyn MidiTransport,
        note: MidiNote,
    ) -> Result<(), TargetError> {
        midi.send(&[note_off_status(self.channel), note.get(), 0])?;
        Ok(())
    }

    fn panic(&mut self, midi: &mut dyn MidiTransport) -> Result<(), TargetError> {
        send_cc(midi, self.channel, ALL_NOTES_OFF_CC, 0)?;
        send_cc(midi, self.channel, DAMPER_CC, 0)?;
        midi.flush()?;
        Ok(())
    }

    fn settle_policy(&self) -> SettlePolicy {
        SettlePolicy {
            reset_settle: DurationSecs::try_new(0.5).expect("valid"),
            parameter_settle: DurationSecs::try_new(0.25).expect("valid"),
        }
    }
}

pub fn descriptor() -> TargetDescriptor {
    TargetDescriptor {
        id: TARGET_ID.to_string(),
        revision: TARGET_REVISION.to_string(),
        adapter_revision: ADAPTER_REVISION.to_string(),
        mapping_fingerprint: mapping_fingerprint(),
    }
}

pub fn mapping_fingerprint() -> String {
    let mut lines: Vec<String> = MAPPING_ROWS
        .iter()
        .map(|(control, semantic, maximum, neutral)| {
            format!("{control:?}\t{semantic}\t{maximum}\t{neutral}")
        })
        .collect();
    lines.push(format!(
        "mod_matrix\t{MOD_MATRIX_SLOTS} slots\tzero depth {CENTER_7BIT}"
    ));
    lines.push(CC_PAIR_ENCODING.to_string());
    lines.sort();
    sha256_bytes(lines.join("\n").as_bytes())
}

pub fn mapping_rows() -> &'static [(Control, &'static str, u8, u8)] {
    MAPPING_ROWS
}

pub fn capabilities() -> TargetCapabilities {
    TargetCapabilities {
        oscillators: vec![OscillatorId::One, OscillatorId::Two],
        waveforms: vec![
            OscillatorWaveform::Saw,
            OscillatorWaveform::Triangle,
            OscillatorWaveform::Pulse,
            OscillatorWaveform::Noise,
        ],
        min_midi_note: MidiNote::try_new(0).expect("valid"),
        max_midi_note: MidiNote::try_new(127).expect("valid"),
        supports_silence: true,
        pitch_control: true,
        pulse_width_sweep: None,
        filter_control: true,
        amplifier_envelope_control: false,
        filter_envelope_control: false,
        lfo_control: false,
        lfo_count: 0,
        supports_slop: false,
        supports_drive: true,
        has_resonant_filter: true,
        filter_topologies: vec![FilterTopology::LowPass2Pole, FilterTopology::LowPass4Pole],
        has_filter2: false,
        slop_scope: None,
        supports_level_nonlinearity: true,
        supports_oscillator_mix: true,
        // The adapter pins Mono mode so every take uses the same voice and filter.
        supported_voice_counts: Vec::new(),
        preferred_capture_oscillator: Some(OscillatorId::One),
        recommended_settle: DurationSecs::try_new(0.5).expect("valid"),
    }
}

/// The 0..=255 or 0..=127 value a single-parameter setting puts on the wire.
pub fn native_value(setting: &ParameterSetting) -> Option<u16> {
    let value = match setting {
        ParameterSetting::FilterCutoffNormalized(value) => scale(*value, FULL_LEVEL),
        ParameterSetting::OscillatorLevel { normalized, .. } => scale(*normalized, FULL_LEVEL),
        ParameterSetting::NoiseLevel(value) => scale(*value, FULL_LEVEL),
        ParameterSetting::FilterResonance(value)
        | ParameterSetting::DriveAmount(value)
        | ParameterSetting::ProgramLevel(value) => scale(*value, 127),
        _ => return None,
    };
    Some(u16::from(value))
}

fn setup_steps(channel: MidiChannel) -> Vec<OperatorSetupStep> {
    let step = |id: &str, title: String, instructions: &str| OperatorSetupStep {
        id: id.to_string(),
        title,
        instructions: instructions.to_string(),
    };
    vec![
        step(
            "peak_identity",
            "Record the Peak's serial number and firmware version".to_string(),
            "Note them with the session; --plugin-version should name the firmware.",
        ),
        step(
            "midi_settings",
            format!(
                "Settings menu: MidiChan = {}, CC/NRPN = Rec+Tran, Local = On",
                channel.get()
            ),
            "MIDI pages 4/10 and 5/10. Also set VolRange = 0dB (page 8/10) and use the default tuning table.",
        ),
        step(
            "init_patch",
            "Press Initialise to load the Init Patch, then leave the panel alone".to_string(),
            "Initialise Mode must be IniPatch (not Live). A moved knob overrides the values sent over MIDI.",
        ),
        step(
            "cc_pair_encoding",
            "Confirm the two-CC encoding once with a MIDI monitor".to_string(),
            "Turn Filter Frequency slowly: CC 29 should step through 0..127 and CC 61 should be 0 or 64.\nPress Slope: CC 99 = 0, CC 98 = 45, then CC 6 = 0 or 1.\nType abort if you see anything else, because the adapter would set wrong values.",
        ),
        step(
            "audio_chain",
            "Left output only, into one Scarlett line input, Peak master fully up, fixed Scarlett gain"
                .to_string(),
            "Turn the Peak MASTER knob fully clockwise to its end-stop and never move it again: it has no MIDI\ncontrol, and the end-stop is the one reproducible position. Set the level with the Scarlett input\ngain only (analog, after the Peak, so it cannot change the Peak's own saturation): self-oscillation\n(Resonance max) and full Overdrive should peak near -6 dBFS without clipping. Then do not touch it.\nNo pads, Air, direct processing or EQ.",
        ),
        step("warm_up", "Warm up for at least 30 minutes".to_string(), ""),
    ]
}

fn lookup(semantic: &str) -> Result<(Control, u8), TargetError> {
    MAPPING_ROWS
        .iter()
        .find(|(_, name, _, _)| *name == semantic)
        .map(|(control, _, _, neutral)| (*control, *neutral))
        .ok_or_else(|| TargetError::Message(format!("missing Peak mapping for {semantic}")))
}

fn send_control(
    midi: &mut dyn MidiTransport,
    channel: MidiChannel,
    control: Control,
    value: u8,
) -> Result<(), TargetError> {
    match control {
        Control::Cc(number) => send_cc(midi, channel, number, value),
        Control::CcPair(msb, lsb) => {
            send_cc(midi, channel, msb, value >> 1)?;
            send_cc(midi, channel, lsb, (value & 1) << 6)
        }
        Control::Nrpn(msb, lsb) => {
            send_cc(midi, channel, PARAMETER_MSB_CC, msb)?;
            send_cc(midi, channel, PARAMETER_LSB_CC, lsb)?;
            send_cc(midi, channel, VALUE_MSB_CC, value)
        }
    }
}

fn oscillator_prefix(oscillator: OscillatorId) -> &'static str {
    match oscillator {
        OscillatorId::One => "osc1",
        OscillatorId::Two => "osc2",
    }
}

fn mixer_semantic(oscillator: OscillatorId) -> &'static str {
    match oscillator {
        OscillatorId::One => "mixer_osc1",
        OscillatorId::Two => "mixer_osc2",
    }
}

fn scale(value: UnitInterval, maximum: u8) -> u8 {
    (value.get() * f32::from(maximum)).round() as u8
}

fn offset(center: u8, delta: f32) -> u8 {
    (f32::from(center) + delta).round() as u8
}

#[cfg(test)]
mod tests {
    use crate::{
        domain::{
            BipolarUnit, FilterId, FilterPoles, MidiChannel, OscillatorId, OscillatorWaveform,
            ParameterSetting, UnitInterval,
        },
        midi::{FakeMidiTransport, TranscriptTransport},
        protocols::{registered_protocol_ids, resolve_protocol},
        targets::{
            SynthTarget, TargetError, build_target, native_value_for,
            peak_v1::{
                Control, NOISE_STIMULUS_LEVEL, PeakV1, TARGET_ID, capabilities, descriptor,
                mapping_fingerprint, mapping_rows,
            },
            resolve_target,
        },
    };

    const FILTER_PROTOCOLS: [&str; 10] = [
        "chain-loopback-v1",
        "control-law-cutoff-v1",
        "control-law-resonance-v1",
        "filter-frf-v1",
        "filter-resonance-level-v1",
        "filter-resonance-level-v2",
        "filter-self-oscillation-v1",
        "filter-stage-drive-v1",
        "level-nonlinearity-v1",
        "drive-level-v1",
    ];
    const UNSUPPORTED_PROTOCOLS: [&str; 7] = [
        "amp-env-shape-v1",
        "drift-longform-v1",
        "filter-env-shape-v1",
        "lfo-rate-law-v1",
        "lfo-rate-law-v2",
        "oscillator-pwm-static-v1",
        "voice-variation-v1",
    ];

    #[test]
    fn descriptor_is_registered_and_stable() {
        assert_eq!(resolve_target(TARGET_ID), Some(descriptor()));
        assert_eq!(
            build_target(TARGET_ID, channel()).unwrap().descriptor(),
            descriptor()
        );
        assert_eq!(descriptor().mapping_fingerprint, mapping_fingerprint());
        assert_eq!(mapping_fingerprint().len(), 64);
    }

    #[test]
    fn mapping_has_unique_names_and_never_reuses_a_controller() {
        let mut names = std::collections::BTreeSet::new();
        let mut controllers = std::collections::BTreeSet::new();
        let mut nrpns = std::collections::BTreeSet::new();
        for &(control, semantic, maximum, neutral) in mapping_rows() {
            assert!(names.insert(semantic), "duplicate {semantic}");
            assert!(neutral <= maximum, "{semantic}");
            match control {
                Control::Cc(number) => assert!(controllers.insert(number), "{semantic}"),
                Control::CcPair(msb, lsb) => {
                    assert_eq!(lsb, msb + 32, "{semantic}");
                    assert!(controllers.insert(msb), "{semantic}");
                    assert!(controllers.insert(lsb), "{semantic}");
                }
                Control::Nrpn(msb, lsb) => assert!(nrpns.insert((msb, lsb)), "{semantic}"),
            }
        }
        for reserved in [6, 98, 99] {
            assert!(!controllers.contains(&reserved));
        }
    }

    #[test]
    fn reset_emits_a_neutral_filter_capture_state() {
        let mut target = PeakV1::new(channel());
        let mut midi = FakeMidiTransport::default();
        target.reset(&mut midi).unwrap();
        let sent = midi.sent;

        assert_eq!(sent[0], vec![0xB0, 123, 0]);
        assert!(contains_nrpn(&sent, 0, 2, 0), "mono mode");
        assert!(contains_nrpn(&sent, 0, 14, 2), "osc1 saw");
        assert!(contains_pair(&sent, 23, 255), "osc1 full");
        for (msb, name) in [(24, "osc2"), (25, "osc3"), (26, "ring"), (27, "noise")] {
            assert!(contains_pair(&sent, msb, 0), "{name} silent");
        }
        assert!(contains_pair(&sent, 29, 255), "cutoff open");
        assert!(contains_pair(&sent, 28, 128), "LFO1 to filter zero");
        assert!(contains_nrpn(&sent, 0, 45, 1), "24 dB");
        assert!(contains_nrpn(&sent, 0, 46, 0), "low-pass");
        assert!(contains_nrpn(&sent, 0, 48, 0), "no filter divergence");
        for (controller, value, name) in [
            (79, 0, "resonance"),
            (80, 0, "overdrive"),
            (36, 0, "post drive"),
            (104, 0, "distortion"),
            (75, 0, "key tracking"),
            (76, 0, "osc3 filter mod"),
            (77, 64, "amp env to filter"),
            (78, 64, "mod env to filter"),
            (86, 0, "amp attack"),
            (88, 127, "amp sustain"),
        ] {
            assert!(sent.contains(&vec![0xB0, controller, value]), "{name}");
        }
        assert!(contains_nrpn(&sent, 0, 88, 1), "effects bypassed");
        for slot in 1..=16 {
            assert!(contains_nrpn(&sent, slot, 2, 64), "mod slot {slot} depth");
        }
    }

    #[test]
    fn nrpn_values_use_data_entry_msb_only() {
        let sent = render(&ParameterSetting::FilterPoles(FilterPoles::Two));
        assert_eq!(
            sent,
            vec![vec![0xB0, 99, 0], vec![0xB0, 98, 45], vec![0xB0, 6, 0]]
        );
    }

    #[test]
    fn eight_bit_controls_split_into_msb_and_low_bit() {
        for (normalized, msb, lsb) in [(0.0, 0, 0), (0.2, 25, 64), (0.5, 64, 0), (1.0, 127, 64)] {
            let sent = render(&ParameterSetting::FilterCutoffNormalized(unit(normalized)));
            assert_eq!(sent, vec![vec![0xB0, 29, msb], vec![0xB0, 61, lsb]]);
        }
    }

    #[test]
    fn filter_settings_reach_their_controllers() {
        assert_eq!(
            render(&ParameterSetting::FilterResonance(unit(1.0))),
            vec![vec![0xB0, 79, 127]]
        );
        assert_eq!(
            render(&ParameterSetting::DriveAmount(unit(1.0))),
            vec![vec![0xB0, 80, 127]]
        );
        for (amount, value) in [(-1.0, 1), (0.0, 64), (1.0, 127)] {
            let setting =
                ParameterSetting::FilterEnvelopeAmount(BipolarUnit::try_new(amount).unwrap());
            assert_eq!(render(&setting), vec![vec![0xB0, 78, value]]);
        }
        assert!(render(&ParameterSetting::FilterSelection(FilterId::One)).is_empty());
    }

    #[test]
    fn noise_stimulus_mutes_oscillators_and_leaves_headroom() {
        let sent = render(&ParameterSetting::OscillatorWaveform {
            oscillator: OscillatorId::One,
            waveform: OscillatorWaveform::Noise,
        });
        for msb in [23, 24, 25, 26] {
            assert!(contains_pair(&sent, msb, 0));
        }
        assert!(contains_pair(&sent, 27, NOISE_STIMULUS_LEVEL));
    }

    #[test]
    fn oscillator_mix_crossfades_the_two_mixer_levels() {
        let sent = render(&ParameterSetting::OscillatorMix(unit(1.0)));
        assert!(contains_pair(&sent, 23, 0));
        assert!(contains_pair(&sent, 24, 255));
    }

    #[test]
    fn unsupported_settings_are_rejected() {
        let mut target = PeakV1::new(channel());
        let mut midi = FakeMidiTransport::default();
        for setting in [
            ParameterSetting::FilterSelection(FilterId::Two),
            ParameterSetting::Filter2CutoffNormalized(unit(0.5)),
            ParameterSetting::OscillatorPulseWidth {
                oscillator: OscillatorId::One,
                normalized: unit(0.25),
            },
        ] {
            assert!(matches!(
                target.set_parameter(&mut midi, &setting),
                Err(TargetError::UnsupportedParameter(_))
            ));
        }
        assert!(midi.sent.is_empty());
    }

    #[test]
    fn native_values_report_the_full_parameter_not_the_last_byte() {
        let cutoff = ParameterSetting::FilterCutoffNormalized(unit(0.2));
        assert_eq!(native_value_for(TARGET_ID, &cutoff), Some(51));
        let resonance = ParameterSetting::FilterResonance(unit(1.0));
        assert_eq!(native_value_for(TARGET_ID, &resonance), Some(127));
    }

    #[test]
    fn filter_protocols_are_accepted_and_every_case_renders() {
        let capabilities = capabilities();
        for protocol_id in FILTER_PROTOCOLS {
            let protocol = resolve_protocol(protocol_id).unwrap();
            protocol.validate_target(&capabilities).unwrap();
        }
        for protocol_id in registered_protocol_ids() {
            let protocol = resolve_protocol(protocol_id).unwrap();
            if protocol.validate_target(&capabilities).is_err() {
                assert!(
                    UNSUPPORTED_PROTOCOLS.contains(&protocol_id),
                    "{protocol_id}"
                );
                continue;
            }
            assert!(
                !UNSUPPORTED_PROTOCOLS.contains(&protocol_id),
                "{protocol_id}"
            );
            let mut config = protocol.default_config(TARGET_ID).unwrap();
            config.capture_oscillator = OscillatorId::One;
            for case in protocol
                .build_cases_for_target(&config, &capabilities)
                .unwrap()
            {
                let mut target = PeakV1::new(channel());
                let mut midi = FakeMidiTransport::default();
                for setting in &case.settings {
                    target
                        .set_parameter(&mut midi, setting)
                        .unwrap_or_else(|error| panic!("{protocol_id} case {}: {error}", case.id));
                }
            }
        }
    }

    #[test]
    fn frf_matrix_covers_both_slopes_and_skips_filter_two() {
        let protocol = resolve_protocol("filter-frf-v1").unwrap();
        let config = protocol.default_config(TARGET_ID).unwrap();
        let cases = protocol
            .build_cases_for_target(&config, &capabilities())
            .unwrap();
        assert_eq!(cases.len(), 1 + 2 * 4 * 3);
        assert!(!cases.iter().any(|case| case.id.contains("/f2-")));
    }

    #[test]
    fn operator_steps_cover_what_midi_cannot_reach() {
        let steps = PeakV1::new(channel()).operator_setup_steps();
        let ids: Vec<&str> = steps.iter().map(|step| step.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                "peak_identity",
                "midi_settings",
                "init_patch",
                "cc_pair_encoding",
                "audio_chain",
                "warm_up",
            ]
        );
    }

    #[test]
    fn reset_and_panic_flush_the_transport() {
        let mut target = PeakV1::new(channel());
        let mut midi = TranscriptTransport::new(FakeMidiTransport::default());
        target.reset(&mut midi).unwrap();
        target.panic(&mut midi).unwrap();
        let (inner, _) = midi.into_inner();
        assert_eq!(inner.flushed, 2);
    }

    fn channel() -> MidiChannel {
        MidiChannel::try_new(1).unwrap()
    }

    fn unit(value: f32) -> UnitInterval {
        UnitInterval::try_new(value).unwrap()
    }

    fn render(setting: &ParameterSetting) -> Vec<Vec<u8>> {
        let mut target = PeakV1::new(channel());
        let mut midi = FakeMidiTransport::default();
        target.set_parameter(&mut midi, setting).unwrap();
        midi.sent
    }

    fn contains_pair(sent: &[Vec<u8>], msb: u8, value: u8) -> bool {
        sent.windows(2).any(|window| {
            window[0] == [0xB0, msb, value >> 1] && window[1] == [0xB0, msb + 32, (value & 1) << 6]
        })
    }

    fn contains_nrpn(sent: &[Vec<u8>], msb: u8, lsb: u8, value: u8) -> bool {
        sent.windows(3).any(|window| {
            window[0] == [0xB0, 99, msb]
                && window[1] == [0xB0, 98, lsb]
                && window[2] == [0xB0, 6, value]
        })
    }
}
