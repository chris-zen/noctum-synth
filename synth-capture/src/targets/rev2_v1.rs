use crate::{
    domain::{
        DurationSecs, LfoDestination, LfoId, MidiChannel, MidiNote, MidiVelocity, OscillatorId,
        OscillatorWaveform, ParameterSetting, UnitInterval,
    },
    midi::MidiTransport,
    project::sha256_bytes,
    protocols::TargetCapabilities,
    targets::{
        AudioRequirements, SettlePolicy, SynthTarget, TargetDescriptor, TargetError,
        bipolar_to_raw, fingerprint_nrpn_mapping_table, note_off_status, note_on_status, send_cc,
        send_nrpn, unit_to_raw,
    },
};

pub const TARGET_ID: &str = "rev2-v1";
pub const TARGET_REVISION: &str = "rev2-midi-v1";
pub const ADAPTER_REVISION: &str = "3";

const LAYER_B_NRPN_OFFSET: u16 = 2048;

// Complete deterministic voice state for a single-oscillator capture. These
// are Layer A addresses; reset() sends the same values to Layer B using the
// Rev2's documented +2048 offset. Sequence contents need not be erased because
// both sequencers and the arpeggiator are explicitly stopped/disabled.
const LAYER_RESET_VALUES: &[(u16, u16)] = &[
    // Oscillators and mixer.
    (0, 24),
    (1, 50),
    (2, 1),
    (3, 0),
    (4, 1),
    (5, 24),
    (6, 50),
    (7, 0),
    (8, 0),
    (9, 1),
    (10, 0),
    (11, 0),
    (12, 0),
    (13, 0),
    (14, 0),
    // Filter and filter envelope.
    (15, 164),
    (16, 0),
    (17, 0),
    (18, 0),
    (19, 1),
    (20, 127),
    (21, 0),
    (22, 0),
    (23, 0),
    (24, 0),
    (25, 0),
    (26, 0),
    // Amplifier.
    (28, 0),
    (29, 110),
    (30, 127),
    (31, 0),
    (32, 0),
    (33, 0),
    (34, 0),
    (35, 127),
    (36, 0),
    // LFOs 1-4: rate, waveform, depth, destination, clock sync.
    (37, 0),
    (38, 0),
    (39, 0),
    (40, 0),
    (41, 0),
    (42, 0),
    (43, 0),
    (44, 0),
    (45, 0),
    (46, 0),
    (47, 0),
    (48, 0),
    (49, 0),
    (50, 0),
    (51, 0),
    (52, 0),
    (53, 0),
    (54, 0),
    (55, 0),
    (56, 0),
    // Auxiliary envelope: destination off, bipolar amount centred, no timing.
    (57, 0),
    (58, 127),
    (59, 0),
    (60, 0),
    (61, 0),
    (62, 0),
    (63, 0),
    (64, 0),
    // Eight free modulation slots: source off, amount centred, destination off.
    (65, 0),
    (66, 127),
    (67, 0),
    (68, 0),
    (69, 127),
    (70, 0),
    (71, 0),
    (72, 127),
    (73, 0),
    (74, 0),
    (75, 127),
    (76, 0),
    (77, 0),
    (78, 127),
    (79, 0),
    (80, 0),
    (81, 127),
    (82, 0),
    (83, 0),
    (84, 127),
    (85, 0),
    (86, 0),
    (87, 127),
    (88, 0),
    // Remaining oscillator/LFO state.
    (97, 0),
    (99, 1),
    (100, 0),
    (102, 50),
    (103, 50),
    (104, 1),
    (105, 1),
    (106, 1),
    (107, 1),
    (108, 1),
    (110, 0),
    (111, 0),
    // Dedicated modulation slots: amount centred, destination off.
    (116, 127),
    (117, 0),
    (118, 127),
    (119, 0),
    (120, 127),
    (121, 0),
    (122, 127),
    (123, 0),
    (124, 127),
    (125, 0),
    // Effects, unison, arpeggiator, and sequencer controls.
    (153, 0),
    (154, 0),
    (155, 0),
    (156, 0),
    (157, 0),
    (158, 0),
    (167, 0),
    (168, 0),
    (169, 0),
    (170, 0),
    (172, 0),
    (173, 0),
    (174, 0),
    (175, 0),
    (177, 0),
    (178, 0),
    (179, 120),
    (180, 0),
    (181, 0),
    (182, 0),
    (183, 0),
    (184, 0),
    (185, 0),
    (186, 0),
    (187, 0),
];

const MAPPING_ROWS: &[(u16, &str, u16, u16)] = &[
    (0, "osc1_frequency", 120, 24),
    (1, "osc1_fine_tune", 100, 50),
    (2, "osc1_shape", 4, 1),
    (4, "osc1_keyboard", 1, 1),
    (10, "hard_sync", 1, 0),
    (12, "oscillator_slop", 127, 0),
    (13, "oscillator_mix", 127, 0),
    (14, "noise_level", 127, 0),
    (15, "filter_cutoff", 164, 164),
    (16, "filter_resonance", 127, 0),
    (17, "filter_key_track", 127, 0),
    (20, "filter_envelope_amount", 254, 127),
    (23, "filter_attack", 127, 0),
    (24, "filter_decay", 127, 0),
    (25, "filter_sustain", 127, 0),
    (26, "filter_release", 127, 0),
    (29, "program_volume", 127, 110),
    (30, "amp_envelope_amount", 127, 127),
    (33, "amp_attack", 127, 0),
    (34, "amp_decay", 127, 0),
    (35, "amp_sustain", 127, 127),
    (36, "amp_release", 127, 0),
    (37, "lfo1_rate", 150, 0),
    (38, "lfo1_waveform", 4, 0),
    (39, "lfo1_depth", 127, 0),
    (40, "lfo1_destination", 52, 0),
    (41, "lfo1_clock_sync", 1, 0),
    (99, "osc1_note_reset", 1, 1),
    (102, "osc1_shape_mod", 99, 50),
    (105, "lfo1_key_sync", 1, 1),
    (110, "sub_osc_level", 127, 0),
    (111, "glide_enabled", 1, 0),
    (153, "effect_enabled", 1, 0),
    (163, "layer_mode", 2, 0),
    (168, "unison_enabled", 1, 0),
    (172, "arp_enabled", 1, 0),
    (180, "sequencer_running", 1, 0),
    (4190, "edit_layer", 1, 0),
];

pub struct Rev2V1 {
    channel: MidiChannel,
}

impl Rev2V1 {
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
}

pub fn descriptor() -> TargetDescriptor {
    let control_fingerprint = fingerprint_nrpn_mapping_table(MAPPING_ROWS);
    let mut reset_contract = format!(
        "controls={control_fingerprint}\nlayers=0,2048\nmaster_cc7=110\nperformance=cc1:0,cc2:0,cc4:0,cc11:127,channel_pressure:0,pitch_bend:8192"
    );
    for (number, value) in LAYER_RESET_VALUES {
        reset_contract.push_str(&format!("\n{number}={value}"));
    }
    TargetDescriptor {
        id: TARGET_ID.to_string(),
        revision: TARGET_REVISION.to_string(),
        adapter_revision: ADAPTER_REVISION.to_string(),
        mapping_fingerprint: sha256_bytes(reset_contract.as_bytes()),
    }
}

impl SynthTarget for Rev2V1 {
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

    fn reset(&mut self, midi: &mut dyn MidiTransport) -> Result<(), TargetError> {
        self.panic(midi)?;

        // Clear live performance sources as well as their patch routings. A
        // held pitch wheel or controller value otherwise survives program
        // changes and can invalidate pitch/amplitude measurements.
        send_cc(midi, self.channel, 1, 0)?; // modulation wheel
        send_cc(midi, self.channel, 2, 0)?; // breath
        send_cc(midi, self.channel, 4, 0)?; // foot controller
        send_cc(midi, self.channel, 7, 110)?; // stable nominal master level
        send_cc(midi, self.channel, 11, 127)?; // expression unity
        midi.send(&[0xD0 | (self.channel.get() - 1), 0])?; // channel pressure
        midi.send(&[0xE0 | (self.channel.get() - 1), 0, 64])?; // pitch bend centre

        // Program-global topology first, then every live voice control on both
        // layers. Explicit +2048 addressing does not depend on the currently
        // selected edit layer.
        send_nrpn(midi, self.channel, 163, 0)?; // Normal (not Stack/Split)
        send_nrpn(midi, self.channel, 171, 60)?; // deterministic split point
        for layer_offset in [0, LAYER_B_NRPN_OFFSET] {
            for &(number, value) in LAYER_RESET_VALUES {
                send_nrpn(midi, self.channel, number + layer_offset, value)?;
            }
        }
        send_nrpn(midi, self.channel, 4190, 0)?; // leave Layer A selected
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
            } => self.nrpn(midi, "osc1_shape_mod", unit_to_raw(*normalized, 100)),
            ParameterSetting::OscillatorLevel {
                oscillator: OscillatorId::One,
                ..
            } => Ok(()),
            ParameterSetting::OscillatorTuneSemitones {
                oscillator: OscillatorId::One,
                semitones,
            } => self.nrpn(
                midi,
                "osc1_frequency",
                (24i16 + *semitones).clamp(0, 120) as u16,
            ),
            ParameterSetting::OscillatorFineTune {
                oscillator: OscillatorId::One,
                normalized,
            } => self.nrpn(midi, "osc1_fine_tune", bipolar_to_raw(*normalized, 100)),
            ParameterSetting::OscillatorKeyboardTracking {
                oscillator: OscillatorId::One,
                enabled,
            } => self.nrpn(midi, "osc1_keyboard", u16::from(*enabled)),
            ParameterSetting::NoiseLevel(value) => {
                self.nrpn(midi, "noise_level", unit_to_raw(*value, 127))
            }
            ParameterSetting::FilterCutoffNormalized(value) => {
                self.nrpn(midi, "filter_cutoff", unit_to_raw(*value, 164))
            }
            ParameterSetting::FilterResonance(value) => {
                self.nrpn(midi, "filter_resonance", unit_to_raw(*value, 127))
            }
            ParameterSetting::FilterEnvelopeAmount(value) => {
                self.nrpn(midi, "filter_envelope_amount", bipolar_to_raw(*value, 254))
            }
            ParameterSetting::AmplifierEnvelope(envelope) => {
                self.nrpn(midi, "amp_attack", unit_to_raw(envelope.attack, 127))?;
                self.nrpn(midi, "amp_decay", unit_to_raw(envelope.decay, 127))?;
                self.nrpn(midi, "amp_sustain", unit_to_raw(envelope.sustain, 127))?;
                self.nrpn(midi, "amp_release", unit_to_raw(envelope.release, 127))
            }
            ParameterSetting::FilterEnvelope(envelope) => {
                self.nrpn(midi, "filter_attack", unit_to_raw(envelope.attack, 127))?;
                self.nrpn(midi, "filter_decay", unit_to_raw(envelope.decay, 127))?;
                self.nrpn(midi, "filter_sustain", unit_to_raw(envelope.sustain, 127))?;
                self.nrpn(midi, "filter_release", unit_to_raw(envelope.release, 127))
            }
            ParameterSetting::UnisonEnabled(enabled) => {
                self.nrpn(midi, "unison_enabled", u16::from(*enabled))
            }
            ParameterSetting::OscillatorSyncEnabled(enabled) => {
                self.nrpn(midi, "hard_sync", u16::from(*enabled))
            }
            ParameterSetting::VoiceDispersion(value) => {
                self.nrpn(midi, "oscillator_slop", unit_to_raw(*value, 127))
            }
            ParameterSetting::MasterLevel(value) => {
                send_cc(midi, self.channel, 7, unit_to_raw(*value, 127) as u8)
            }
            ParameterSetting::LfoRate {
                lfo: LfoId::One,
                normalized,
            } => self.nrpn(midi, "lfo1_rate", unit_to_raw(*normalized, 150)),
            ParameterSetting::LfoDepth {
                lfo: LfoId::One,
                normalized,
            } => self.nrpn(midi, "lfo1_depth", unit_to_raw(*normalized, 127)),
            ParameterSetting::LfoDestination {
                lfo: LfoId::One,
                destination,
            } => {
                let raw = match destination {
                    LfoDestination::Off => 0,
                    LfoDestination::Pitch => 3,
                    LfoDestination::FilterCutoff => 9,
                    LfoDestination::PulseWidth => 8,
                };
                self.nrpn(midi, "lfo1_destination", raw)
            }
            _ => Err(TargetError::UnsupportedParameter(
                "parameter unsupported by rev2-v1",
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
        .ok_or_else(|| TargetError::Message(format!("missing Rev2 mapping for {semantic}")))
}

fn waveform_raw(waveform: OscillatorWaveform) -> u16 {
    match waveform {
        OscillatorWaveform::Saw => 1,
        OscillatorWaveform::Triangle => 3,
        OscillatorWaveform::Pulse => 4,
    }
}

pub fn native_value(setting: &ParameterSetting) -> Option<u16> {
    match setting {
        ParameterSetting::OscillatorPulseWidth { normalized, .. } => {
            Some(unit_to_raw(*normalized, 100))
        }
        ParameterSetting::OscillatorTuneSemitones { semitones, .. } => {
            Some((24i16 + *semitones).clamp(0, 120) as u16)
        }
        ParameterSetting::OscillatorFineTune { normalized, .. } => {
            Some(bipolar_to_raw(*normalized, 100))
        }
        ParameterSetting::NoiseLevel(value) | ParameterSetting::FilterResonance(value) => {
            Some(unit_to_raw(*value, 127))
        }
        ParameterSetting::FilterCutoffNormalized(value) => Some(unit_to_raw(*value, 164)),
        ParameterSetting::FilterEnvelopeAmount(value) => Some(bipolar_to_raw(*value, 254)),
        ParameterSetting::LfoRate { normalized, .. } => Some(unit_to_raw(*normalized, 150)),
        ParameterSetting::LfoDepth { normalized, .. } => Some(unit_to_raw(*normalized, 127)),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use crate::{
        domain::{MidiChannel, OscillatorId, OscillatorWaveform, ParameterSetting},
        midi::FakeMidiTransport,
        targets::{SynthTarget, rev2_v1::Rev2V1},
    };

    #[test]
    fn sends_complete_nrpn_sequence_for_waveform() {
        let mut target = Rev2V1::new(MidiChannel::try_new(1).unwrap());
        let mut midi = FakeMidiTransport::default();
        target
            .set_parameter(
                &mut midi,
                &ParameterSetting::OscillatorWaveform {
                    oscillator: OscillatorId::One,
                    waveform: OscillatorWaveform::Pulse,
                },
            )
            .unwrap();
        assert_eq!(
            midi.sent,
            vec![
                vec![0xb0, 99, 0],
                vec![0xb0, 98, 2],
                vec![0xb0, 6, 0],
                vec![0xb0, 38, 4]
            ]
        );
    }

    #[test]
    fn zero_coarse_tune_sends_rev2_c2_home() {
        let mut target = Rev2V1::new(MidiChannel::try_new(1).unwrap());
        let mut midi = FakeMidiTransport::default();
        let setting = ParameterSetting::OscillatorTuneSemitones {
            oscillator: OscillatorId::One,
            semitones: 0,
        };

        target.set_parameter(&mut midi, &setting).unwrap();

        assert_eq!(
            midi.sent,
            vec![
                vec![0xb0, 99, 0],
                vec![0xb0, 98, 0],
                vec![0xb0, 6, 0],
                vec![0xb0, 38, 24]
            ]
        );
        assert_eq!(super::native_value(&setting), Some(24));
    }

    #[test]
    fn reset_writes_complete_deterministic_state_to_both_layers() {
        let mut target = Rev2V1::new(MidiChannel::try_new(1).unwrap());
        let mut midi = FakeMidiTransport::default();

        target.reset(&mut midi).unwrap();

        let writes = nrpn_writes(&midi.sent);
        assert_eq!(writes.len(), super::LAYER_RESET_VALUES.len() * 2 + 3);
        let mut by_number = BTreeMap::new();
        for (number, value) in writes {
            assert_eq!(
                by_number.insert(number, value),
                None,
                "duplicate NRPN {number}"
            );
        }

        assert_eq!(by_number.get(&163), Some(&0));
        assert_eq!(by_number.get(&171), Some(&60));
        assert_eq!(by_number.get(&4190), Some(&0));
        for &(number, value) in super::LAYER_RESET_VALUES {
            assert_eq!(
                by_number.get(&number),
                Some(&value),
                "Layer A NRPN {number}"
            );
            assert_eq!(
                by_number.get(&(number + super::LAYER_B_NRPN_OFFSET)),
                Some(&value),
                "Layer B NRPN {number}"
            );
        }
        assert_eq!(midi.flushed, 2);
    }

    #[test]
    fn reset_clears_every_preset_state_that_can_contaminate_pitch_or_level() {
        let values: BTreeMap<_, _> = super::LAYER_RESET_VALUES.iter().copied().collect();

        // Oscillator 2 is fully neutral/off, including the fine tune that was
        // inherited from factory program 001 during the failed live doctor.
        for (number, value) in [(5, 24), (6, 50), (7, 0), (8, 0), (9, 1), (103, 50)] {
            assert_eq!(values.get(&number), Some(&value));
        }
        // Filter FM, velocity sensitivities, and pan spread are disabled.
        for number in [18, 21, 28, 31] {
            assert_eq!(values.get(&number), Some(&0));
        }
        // All four LFO depths/destinations are off.
        for number in [39, 40, 44, 45, 49, 50, 54, 55] {
            assert_eq!(values.get(&number), Some(&0));
        }
        // Every free-mod source/destination and dedicated-mod destination is off.
        for slot_start in (65..=86).step_by(3) {
            assert_eq!(values.get(&slot_start), Some(&0));
            assert_eq!(values.get(&(slot_start + 1)), Some(&127));
            assert_eq!(values.get(&(slot_start + 2)), Some(&0));
        }
        for slot_start in (116..=124).step_by(2) {
            assert_eq!(values.get(&slot_start), Some(&127));
            assert_eq!(values.get(&(slot_start + 1)), Some(&0));
        }
    }

    fn nrpn_writes(messages: &[Vec<u8>]) -> Vec<(u16, u16)> {
        messages
            .windows(4)
            .filter_map(|window| {
                let [a, b, c, d] = window else { return None };
                if a.len() == 3
                    && b.len() == 3
                    && c.len() == 3
                    && d.len() == 3
                    && a[1] == 99
                    && b[1] == 98
                    && c[1] == 6
                    && d[1] == 38
                {
                    Some((
                        (u16::from(a[2]) << 7) | u16::from(b[2]),
                        (u16::from(c[2]) << 7) | u16::from(d[2]),
                    ))
                } else {
                    None
                }
            })
            .collect()
    }
}
