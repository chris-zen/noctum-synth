use crate::{
    domain::{
        DurationSecs, LfoDestination, LfoId, MidiChannel, MidiNote, MidiVelocity, OscillatorId,
        OscillatorWaveform, ParameterSetting, UnitInterval,
    },
    midi::MidiTransport,
    protocols::TargetCapabilities,
    targets::{
        AudioRequirements, OperatorSetupStep, SettlePolicy, SynthTarget, TargetDescriptor,
        TargetError, bipolar_to_raw, fingerprint_nrpn_mapping_table, note_off_status,
        note_on_status, send_cc, send_nrpn, unit_to_raw,
    },
};

pub const TARGET_ID: &str = "pro2-v1";
pub const TARGET_REVISION: &str = "dsi-pro2-manual-1.2";
pub const ADAPTER_REVISION: &str = "1";

const MAPPING_ROWS: &[(u16, &str, u16, u16)] = &[
    (0, "osc1_pitch", 120, 60),
    (1, "osc1_fine_tune", 100, 50),
    (2, "osc1_level", 127, 127),
    (3, "osc1_shape", 32, 1),
    (4, "osc1_shape_mod", 127, 64),
    (9, "osc1_slop", 127, 0),
    (11, "osc1_sync", 1, 0),
    (12, "osc1_key_follow", 1, 1),
    (13, "osc1_wave_reset", 1, 1),
    (20, "osc2_level", 127, 0),
    (21, "osc2_shape", 32, 0),
    (38, "osc3_level", 127, 0),
    (39, "osc3_shape", 32, 0),
    (56, "osc4_level", 127, 0),
    (57, "osc4_shape", 19, 0),
    (72, "osc1_sub_octave", 127, 0),
    (74, "glide", 1, 0),
    (80, "air", 127, 0),
    (81, "girth", 127, 0),
    (82, "hack", 127, 0),
    (83, "decimate", 127, 0),
    (84, "drive", 127, 0),
    (90, "filter1_frequency", 164, 164),
    (91, "filter1_resonance", 127, 0),
    (92, "filter1_key_amount", 127, 0),
    (93, "filter1_boost", 127, 0),
    (94, "filter2_frequency", 127, 127),
    (95, "filter2_resonance", 127, 0),
    (96, "filter2_key_amount", 127, 0),
    (97, "filter2_mode", 127, 0),
    (98, "filter2_bandpass", 127, 0),
    (99, "filter_selection", 3, 0),
    (100, "filter_routing", 127, 0),
    (105, "feedback_amount", 254, 127),
    (107, "voice_volume", 127, 127),
    (109, "distortion_amount", 127, 0),
    (111, "vca_envelope_amount", 127, 127),
    (112, "vca_velocity", 127, 0),
    (113, "vca_delay", 127, 0),
    (114, "vca_attack", 127, 0),
    (115, "vca_decay", 127, 0),
    (116, "vca_sustain", 127, 127),
    (117, "vca_release", 127, 0),
    (118, "vca_repeat", 1, 0),
    (122, "filter1_envelope_amount", 254, 127),
    (123, "filter1_velocity", 127, 0),
    (124, "filter1_delay", 127, 0),
    (125, "filter1_attack", 127, 0),
    (126, "filter1_decay", 127, 0),
    (127, "filter1_sustain", 127, 0),
    (128, "filter1_release", 127, 0),
    (129, "filter1_repeat", 1, 0),
    (166, "lfo1_frequency", 255, 0),
    (168, "lfo1_sync", 1, 0),
    (169, "lfo1_shape", 7, 0),
    (170, "lfo1_amount", 127, 0),
    (171, "lfo1_slew", 127, 0),
    (172, "lfo1_phase", 127, 0),
    (173, "lfo1_wave_reset", 1, 1),
    (174, "lfo1_destination", 142, 0),
    (209, "delay1_amount", 127, 0),
    (219, "delay2_amount", 127, 0),
    (229, "delay3_amount", 127, 0),
    (239, "delay4_amount", 127, 0),
    (320, "arpeggiator", 1, 0),
    (331, "sequencer", 1, 0),
];

pub struct Pro2V1 {
    channel: MidiChannel,
}

impl Pro2V1 {
    pub fn new(channel: MidiChannel) -> Self {
        Self { channel }
    }

    fn nrpn(
        &self,
        midi: &mut dyn MidiTransport,
        semantic: &str,
        value: u16,
    ) -> Result<(), TargetError> {
        let (number, _, maximum, _) = mapping(semantic)?;
        send_nrpn(midi, self.channel, number, value.min(maximum))
    }

    fn neutral(&self, midi: &mut dyn MidiTransport, semantic: &str) -> Result<(), TargetError> {
        let (number, _, _, neutral) = mapping(semantic)?;
        send_nrpn(midi, self.channel, number, neutral)
    }
}

pub fn descriptor() -> TargetDescriptor {
    TargetDescriptor {
        id: TARGET_ID.to_string(),
        revision: TARGET_REVISION.to_string(),
        adapter_revision: ADAPTER_REVISION.to_string(),
        mapping_fingerprint: fingerprint_nrpn_mapping_table(MAPPING_ROWS),
    }
}

impl SynthTarget for Pro2V1 {
    fn descriptor(&self) -> TargetDescriptor {
        descriptor()
    }

    fn capabilities(&self) -> TargetCapabilities {
        TargetCapabilities {
            oscillators: vec![OscillatorId::One],
            waveforms: vec![
                OscillatorWaveform::Saw,
                OscillatorWaveform::Triangle,
                OscillatorWaveform::Pulse,
            ],
            min_midi_note: MidiNote::try_new(0).expect("valid"),
            max_midi_note: MidiNote::try_new(127).expect("valid"),
            supports_silence: true,
            pitch_control: true,
            pulse_width_sweep: Some((
                UnitInterval::try_new(0.0).expect("valid"),
                UnitInterval::try_new(1.0).expect("valid"),
            )),
            filter_control: true,
            amplifier_envelope_control: true,
            filter_envelope_control: true,
            lfo_control: true,
        }
    }

    fn audio_requirements(&self) -> AudioRequirements {
        AudioRequirements {
            required_sample_rate_hz: Some(96_000),
            require_native_float32: true,
        }
    }

    fn operator_setup_steps(&self) -> Vec<OperatorSetupStep> {
        vec![OperatorSetupStep {
            id: "pro2_global_midi_receive_nrpn".to_string(),
            title: "Set Global MIDI Parameter Receive to NRPN".to_string(),
            instructions: "The Pro 2 manual marks global parameter 1030 as ignored on receive, so this global must be set from the panel. Confirm the unit is a DSI Pro 2 and record serial and firmware before continuing.".to_string(),
        }]
    }

    fn reset(&mut self, midi: &mut dyn MidiTransport) -> Result<(), TargetError> {
        self.panic(midi)?;
        for semantic in [
            "osc1_pitch",
            "osc1_fine_tune",
            "osc1_level",
            "osc1_shape",
            "osc1_shape_mod",
            "osc1_slop",
            "osc1_sync",
            "osc1_key_follow",
            "osc1_wave_reset",
            "osc2_level",
            "osc2_shape",
            "osc3_level",
            "osc3_shape",
            "osc4_level",
            "osc4_shape",
            "osc1_sub_octave",
            "glide",
            "air",
            "girth",
            "hack",
            "decimate",
            "drive",
            "filter1_frequency",
            "filter1_resonance",
            "filter1_key_amount",
            "filter1_boost",
            "filter2_frequency",
            "filter2_resonance",
            "filter2_key_amount",
            "filter2_mode",
            "filter2_bandpass",
            "filter_selection",
            "filter_routing",
            "feedback_amount",
            "voice_volume",
            "distortion_amount",
            "vca_envelope_amount",
            "vca_velocity",
            "vca_delay",
            "vca_attack",
            "vca_decay",
            "vca_sustain",
            "vca_release",
            "vca_repeat",
            "filter1_envelope_amount",
            "filter1_velocity",
            "filter1_delay",
            "filter1_attack",
            "filter1_decay",
            "filter1_sustain",
            "filter1_release",
            "filter1_repeat",
            "lfo1_frequency",
            "lfo1_sync",
            "lfo1_shape",
            "lfo1_amount",
            "lfo1_slew",
            "lfo1_phase",
            "lfo1_wave_reset",
            "lfo1_destination",
            "delay1_amount",
            "delay2_amount",
            "delay3_amount",
            "delay4_amount",
            "arpeggiator",
            "sequencer",
        ] {
            self.neutral(midi, semantic)?;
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
                oscillator: OscillatorId::One,
                waveform,
            } => self.nrpn(midi, "osc1_shape", waveform_raw(*waveform)),
            ParameterSetting::OscillatorPulseWidth {
                oscillator: OscillatorId::One,
                normalized,
            } => self.nrpn(midi, "osc1_shape_mod", unit_to_raw(*normalized, 127)),
            ParameterSetting::OscillatorLevel {
                oscillator: OscillatorId::One,
                normalized,
            } => self.nrpn(midi, "osc1_level", unit_to_raw(*normalized, 127)),
            ParameterSetting::OscillatorTuneSemitones {
                oscillator: OscillatorId::One,
                semitones,
            } => self.nrpn(
                midi,
                "osc1_pitch",
                (60i16 + *semitones).clamp(0, 120) as u16,
            ),
            ParameterSetting::OscillatorFineTune {
                oscillator: OscillatorId::One,
                normalized,
            } => self.nrpn(midi, "osc1_fine_tune", bipolar_to_raw(*normalized, 100)),
            ParameterSetting::OscillatorKeyboardTracking {
                oscillator: OscillatorId::One,
                enabled,
            } => self.nrpn(midi, "osc1_key_follow", u16::from(*enabled)),
            ParameterSetting::NoiseLevel(value) => {
                self.nrpn(midi, "osc1_shape", 31)?;
                self.nrpn(midi, "osc1_level", unit_to_raw(*value, 127))
            }
            ParameterSetting::FilterCutoffNormalized(value) => {
                self.nrpn(midi, "filter1_frequency", unit_to_raw(*value, 164))
            }
            ParameterSetting::FilterResonance(value) => {
                self.nrpn(midi, "filter1_resonance", unit_to_raw(*value, 127))
            }
            ParameterSetting::FilterEnvelopeAmount(value) => {
                self.nrpn(midi, "filter1_envelope_amount", bipolar_to_raw(*value, 254))
            }
            ParameterSetting::AmplifierEnvelope(envelope) => {
                self.nrpn(midi, "vca_attack", unit_to_raw(envelope.attack, 127))?;
                self.nrpn(midi, "vca_decay", unit_to_raw(envelope.decay, 127))?;
                self.nrpn(midi, "vca_sustain", unit_to_raw(envelope.sustain, 127))?;
                self.nrpn(midi, "vca_release", unit_to_raw(envelope.release, 127))
            }
            ParameterSetting::FilterEnvelope(envelope) => {
                self.nrpn(midi, "filter1_attack", unit_to_raw(envelope.attack, 127))?;
                self.nrpn(midi, "filter1_decay", unit_to_raw(envelope.decay, 127))?;
                self.nrpn(midi, "filter1_sustain", unit_to_raw(envelope.sustain, 127))?;
                self.nrpn(midi, "filter1_release", unit_to_raw(envelope.release, 127))
            }
            ParameterSetting::OscillatorSyncEnabled(enabled) => {
                self.nrpn(midi, "osc1_sync", u16::from(*enabled))
            }
            ParameterSetting::VoiceDispersion(value) => {
                self.nrpn(midi, "osc1_slop", unit_to_raw(*value, 127))
            }
            ParameterSetting::MasterLevel(value) => {
                send_cc(midi, self.channel, 7, unit_to_raw(*value, 127) as u8)
            }
            ParameterSetting::LfoRate {
                lfo: LfoId::One,
                normalized,
            } => self.nrpn(midi, "lfo1_frequency", unit_to_raw(*normalized, 255)),
            ParameterSetting::LfoDepth {
                lfo: LfoId::One,
                normalized,
            } => self.nrpn(midi, "lfo1_amount", unit_to_raw(*normalized, 127)),
            ParameterSetting::LfoDestination {
                lfo: LfoId::One,
                destination,
            } => {
                let raw = match destination {
                    LfoDestination::Off => 0,
                    LfoDestination::Pitch => 5,
                    LfoDestination::FilterCutoff | LfoDestination::PulseWidth => {
                        return Err(TargetError::UnsupportedParameter(
                            "only the manual-confirmed Osc All Freq LFO destination is used by pro2-v1",
                        ));
                    }
                };
                self.nrpn(midi, "lfo1_destination", raw)
            }
            _ => Err(TargetError::UnsupportedParameter(
                "parameter unsupported by pro2-v1",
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
        send_cc(midi, self.channel, 123, 0)?;
        send_cc(midi, self.channel, 64, 0)?;
        midi.flush()?;
        Ok(())
    }

    fn prepare_session(&mut self, midi: &mut dyn MidiTransport) -> Result<(), TargetError> {
        self.panic(midi)?;
        for note in 0u8..=127 {
            midi.send(&[note_off_status(self.channel), note, 0])?;
        }
        send_cc(midi, self.channel, 100, 127)?;
        send_cc(midi, self.channel, 101, 127)?;
        midi.flush()?;
        Ok(())
    }

    fn settle_policy(&self) -> SettlePolicy {
        SettlePolicy {
            reset_settle: DurationSecs::try_new(0.250).expect("valid"),
            parameter_settle: DurationSecs::try_new(0.050).expect("valid"),
        }
    }
}

fn mapping(semantic: &str) -> Result<(u16, &'static str, u16, u16), TargetError> {
    MAPPING_ROWS
        .iter()
        .copied()
        .find(|(_, name, _, _)| *name == semantic)
        .ok_or_else(|| TargetError::Message(format!("missing Pro 2 mapping for {semantic}")))
}

fn waveform_raw(waveform: OscillatorWaveform) -> u16 {
    match waveform {
        OscillatorWaveform::Saw => 1,
        OscillatorWaveform::Triangle => 4,
        OscillatorWaveform::Pulse => 3,
    }
}

pub fn native_value(setting: &ParameterSetting) -> Option<u16> {
    match setting {
        ParameterSetting::OscillatorPulseWidth { normalized, .. } => {
            Some(unit_to_raw(*normalized, 127))
        }
        ParameterSetting::OscillatorTuneSemitones { semitones, .. } => {
            Some((60i16 + *semitones).clamp(0, 120) as u16)
        }
        ParameterSetting::OscillatorFineTune { normalized, .. } => {
            Some(bipolar_to_raw(*normalized, 100))
        }
        ParameterSetting::NoiseLevel(value) | ParameterSetting::FilterResonance(value) => {
            Some(unit_to_raw(*value, 127))
        }
        ParameterSetting::FilterCutoffNormalized(value) => Some(unit_to_raw(*value, 164)),
        ParameterSetting::FilterEnvelopeAmount(value) => Some(bipolar_to_raw(*value, 254)),
        ParameterSetting::LfoRate { normalized, .. } => Some(unit_to_raw(*normalized, 255)),
        ParameterSetting::LfoDepth { normalized, .. } => Some(unit_to_raw(*normalized, 127)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        domain::{MidiChannel, OscillatorId, OscillatorWaveform, ParameterSetting},
        midi::FakeMidiTransport,
        targets::{SynthTarget, pro2_v1::Pro2V1},
    };

    #[test]
    fn uses_pro2_shape_map_not_rev2_shape_map() {
        let mut target = Pro2V1::new(MidiChannel::try_new(1).unwrap());
        let mut midi = FakeMidiTransport::default();
        target
            .set_parameter(
                &mut midi,
                &ParameterSetting::OscillatorWaveform {
                    oscillator: OscillatorId::One,
                    waveform: OscillatorWaveform::Triangle,
                },
            )
            .unwrap();
        assert_eq!(midi.sent.last().unwrap(), &vec![0xb0, 38, 4]);
    }

    #[test]
    fn exposes_only_manual_backed_operator_setup() {
        let target = Pro2V1::new(MidiChannel::try_new(1).unwrap());
        let steps = target.operator_setup_steps();
        assert_eq!(steps.len(), 1);
        assert!(steps[0].instructions.contains("1030"));
    }
}
