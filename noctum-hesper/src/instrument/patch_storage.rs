//! Compact, versioned patch records for non-volatile program storage.

use crate::instrument::{
    AmpParam, ArpParam, AuxEnvParam, EffectParam, EnvId, EnvParam, FilterParam, GatedDestination,
    GatedSequencerMode, GatedStep, HesperParam, LayerMode, LayerParam, LayerPatch, LayerSequence,
    LfoParam, LfoSlot, MAX_SPLIT_POINT, OscParam, OscSlot, ParamId, Patch, PolyNote, PolyVelocity,
    ProgramSequences, SequencerType, SourceParam, StoredProgram, VoiceParam,
    patch::{
        CHORD_MEMORY_CAPACITY, DedicatedModSource, MOD_MATRIX_FREE_SLOT_COUNT, ModDestination,
        ModSource, PATCH_NAME_CAPACITY,
    },
    sequencer::model::{GATED_STEP_COUNT, GATED_TRACK_COUNT, POLY_LANE_COUNT, POLY_STEP_COUNT},
};

pub const PATCH_RECORD_SIZE: usize = 3072;

const MAGIC: [u8; 4] = *b"ASPG";
const VERSION: u8 = 4;
const HEADER_LEN: usize = 12;
/// Parameter order written by this build.
const PARAM_IDS: &[ParamId] = &PARAM_IDS_V3;
const PARAM_COUNT: usize = PARAM_IDS.len() + SEQUENCER_SETTINGS;
/// The sequencer type and the gated mode, which are stored among the parameters
/// because they were ones.
const SEQUENCER_SETTINGS: usize = 2;
/// How many parameters are stored before the sequencer settings.
const PARAMS_BEFORE_SEQUENCER: usize = 105;
const SEQUENCE_PAYLOAD_LEN: usize =
    GATED_TRACK_COUNT * (1 + GATED_STEP_COUNT) + POLY_STEP_COUNT * POLY_LANE_COUNT * 2;
const LAYER_PAYLOAD_LEN: usize = layer_payload_len(VERSION, PARAM_COUNT);
const PAYLOAD_LEN: usize = payload_len(VERSION, PARAM_COUNT);

/// Bytes one layer takes in a record of `version` that stores `param_count`
/// parameters, the sequencer settings included. Version 4 added the polyphonic sequence length.
const fn layer_payload_len(version: u8, param_count: usize) -> usize {
    param_count * 2
        + MOD_MATRIX_FREE_SLOT_COUNT * 5
        + DedicatedModSource::COUNT * 4
        + 1
        + PATCH_NAME_CAPACITY
        + 1
        + CHORD_MEMORY_CAPACITY
        + SEQUENCE_PAYLOAD_LEN
        + if version >= 4 { 2 } else { 0 }
}

const fn payload_len(version: u8, param_count: usize) -> usize {
    2 + layer_payload_len(version, param_count) * 2
}

/// Parameter order of a record version, or `None` for a version this build
/// cannot read.
///
/// A record stores its parameters by position, so each version's list is
/// frozen once records of that version exist. To store a new parameter, add a
/// version with its own list (the old one plus the new id) and point
/// [`PARAM_IDS`] at it; older records then still load, and the parameters they
/// lack keep their defaults.
const fn param_ids(version: u8) -> Option<&'static [ParamId]> {
    match version {
        2..=4 => Some(&PARAM_IDS_V3),
        _ => None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PatchRecordError {
    InvalidMagic,
    UnsupportedVersion,
    InvalidLength,
    ChecksumMismatch,
    InvalidPayload,
    NonFiniteValue,
    ValueOutOfRange,
    CodecDrift,
}

pub struct PatchRecord;

impl PatchRecord {
    /// Encode one complete two-layer program into a flash slot. Unused bytes remain erased.
    pub fn encode(
        program: &StoredProgram,
        output: &mut [u8; PATCH_RECORD_SIZE],
    ) -> Result<(), PatchRecordError> {
        output.fill(0xff);
        output[..4].copy_from_slice(&MAGIC);
        output[4] = VERSION;
        output[5] = PARAM_COUNT as u8;
        output[6..8].copy_from_slice(&(PAYLOAD_LEN as u16).to_le_bytes());
        let StoredProgram { patch, sequences } = program;
        if patch.split_point > MAX_SPLIT_POINT {
            return Err(PatchRecordError::ValueOutOfRange);
        }

        let payload = &mut output[HEADER_LEN..HEADER_LEN + PAYLOAD_LEN];
        let mut cursor = Writer::new(payload);
        cursor.u8(match patch.mode {
            LayerMode::Normal => 0,
            LayerMode::Stack => 1,
            LayerMode::Split => 2,
        });
        cursor.u8(patch.split_point);
        encode_layer(&patch.layer_a, &sequences.layer_a, &mut cursor)?;
        encode_layer(&patch.layer_b, &sequences.layer_b, &mut cursor)?;
        if cursor.position() != PAYLOAD_LEN {
            return Err(PatchRecordError::CodecDrift);
        }

        let checksum = crc32(payload);
        output[8..12].copy_from_slice(&checksum.to_le_bytes());
        Ok(())
    }

    /// Decode one flash slot. A completely erased slot is the default program.
    pub fn decode(input: &[u8; PATCH_RECORD_SIZE]) -> Result<StoredProgram, PatchRecordError> {
        if Self::is_erased(input) {
            return Ok(StoredProgram::default());
        }
        if input[..4] != MAGIC {
            return Err(PatchRecordError::InvalidMagic);
        }
        let version = input[4];
        let Some(ids) = param_ids(version) else {
            return Err(PatchRecordError::UnsupportedVersion);
        };
        let param_count = usize::from(input[5]);
        if param_count != ids.len() + SEQUENCER_SETTINGS {
            return Err(PatchRecordError::CodecDrift);
        }
        let expected_len = payload_len(version, param_count);
        let payload_len = usize::from(u16::from_le_bytes([input[6], input[7]]));
        if payload_len != expected_len || HEADER_LEN + payload_len > PATCH_RECORD_SIZE {
            return Err(PatchRecordError::InvalidLength);
        }
        let payload = &input[HEADER_LEN..HEADER_LEN + payload_len];
        let expected = u32::from_le_bytes([input[8], input[9], input[10], input[11]]);
        if crc32(payload) != expected {
            return Err(PatchRecordError::ChecksumMismatch);
        }

        let mut cursor = Reader::new(payload);
        let mode = match cursor.u8()? {
            0 => LayerMode::Normal,
            1 => LayerMode::Stack,
            2 => LayerMode::Split,
            _ => return Err(PatchRecordError::InvalidPayload),
        };
        let split_point = cursor.u8()?;
        if split_point > MAX_SPLIT_POINT {
            return Err(PatchRecordError::InvalidPayload);
        }
        let (layer_a, sequence_a) = decode_layer(&mut cursor, version, ids)?;
        let (layer_b, sequence_b) = decode_layer(&mut cursor, version, ids)?;
        if cursor.position() != expected_len {
            return Err(PatchRecordError::InvalidLength);
        }
        Ok(StoredProgram {
            patch: Patch::new(layer_a, layer_b, mode, split_point),
            sequences: ProgramSequences {
                layer_a: sequence_a,
                layer_b: sequence_b,
            },
        })
    }

    pub fn is_erased(input: &[u8; PATCH_RECORD_SIZE]) -> bool {
        input.iter().all(|byte| *byte == 0xff)
    }
}

/// Converts a stored value to the current scale of its parameter.
///
/// Version 2 stored Shape Mod on `0.0..=1.0`; it now ends at `0.99`. The
/// conversion runs before the value enters the patch, where it is limited to
/// the current range.
fn migrate_value(version: u8, id: ParamId, value: f32) -> f32 {
    const SHAPE_MOD_V2_SCALE: f32 = 99.0 / 100.0;
    match (version, id) {
        (
            2,
            ParamId::Source(SourceParam::Hesper(HesperParam::Osc(OscSlot::Osc1, OscParam::Shape)))
            | ParamId::Source(SourceParam::Hesper(HesperParam::Osc(OscSlot::Osc2, OscParam::Shape))),
        ) => value * SHAPE_MOD_V2_SCALE,
        _ => value,
    }
}

fn encode_layer(
    patch: &LayerPatch,
    sequence: &LayerSequence,
    cursor: &mut Writer<'_>,
) -> Result<(), PatchRecordError> {
    let start = cursor.position();
    let mut index = 0;
    let mut error = None;
    patch.for_each_param(|id, value| {
        if error.is_some() {
            return;
        }
        if PARAM_IDS.get(index) != Some(&id) {
            error = Some(PatchRecordError::CodecDrift);
            return;
        }
        if index == PARAMS_BEFORE_SEQUENCER {
            // Small whole numbers always fit.
            for setting in [sequence.sequencer_type.index(), sequence.gated_mode.index()] {
                cursor.u16(f32_to_f16(setting as f32));
            }
        }
        match encode_value(value) {
            Ok(value) => cursor.u16(value),
            Err(value_error) => {
                error = Some(value_error);
                return;
            }
        }
        index += 1;
    });
    if let Some(error) = error {
        return Err(error);
    }
    if index != PARAM_IDS.len() {
        return Err(PatchRecordError::CodecDrift);
    }

    for slot in patch.mod_matrix.free_slots {
        cursor.u8(u8::from(slot.enabled));
        cursor.u8(slot.source.index() as u8);
        cursor.u8(slot.destination.index() as u8);
        cursor.u16(encode_value(slot.amount)?);
    }
    for slot in patch.mod_matrix.dedicated {
        cursor.u8(u8::from(slot.enabled));
        cursor.u8(slot.destination.index() as u8);
        cursor.u16(encode_value(slot.amount)?);
    }

    let name = patch.name.as_bytes();
    cursor.u8(name.len() as u8);
    cursor.bytes(name);
    cursor.zeroes(PATCH_NAME_CAPACITY - name.len());
    let chord = patch.unison_chord.intervals();
    cursor.u8(chord.len() as u8);
    cursor.bytes(chord);
    cursor.zeroes(CHORD_MEMORY_CAPACITY - chord.len());

    for track in sequence.gated.tracks {
        cursor.u8(track.destination.rev2_raw() as u8);
        for step in track.steps {
            cursor.u8(step.rev2_raw() as u8);
        }
    }
    for step in sequence.poly.steps {
        for lane in step.lanes {
            cursor.u8(lane.note.rev2_raw() as u8);
            cursor.u8(lane.velocity.rev2_raw() as u8);
        }
    }
    cursor.u8(sequence.poly_length);
    cursor.u8(sequence.gated_length);
    if cursor.position() - start != LAYER_PAYLOAD_LEN {
        return Err(PatchRecordError::CodecDrift);
    }
    Ok(())
}

fn decode_layer(
    cursor: &mut Reader<'_>,
    version: u8,
    ids: &[ParamId],
) -> Result<(LayerPatch, LayerSequence), PatchRecordError> {
    let start = cursor.position();
    let mut patch = LayerPatch::default();
    let mut sequence = LayerSequence::default();
    for (index, id) in ids.iter().copied().enumerate() {
        if index == PARAMS_BEFORE_SEQUENCER {
            sequence.sequencer_type = SequencerType::from_index(cursor.finite()? as usize);
            sequence.gated_mode = GatedSequencerMode::from_index(cursor.finite()? as usize);
        }
        let value = cursor.finite()?;
        patch.set_param(id, migrate_value(version, id, value));
    }
    for slot in &mut patch.mod_matrix.free_slots {
        slot.enabled = cursor.u8()? != 0;
        let source = usize::from(cursor.u8()?);
        let destination = usize::from(cursor.u8()?);
        if source >= ModSource::ALL.len() || destination >= ModDestination::COUNT {
            return Err(PatchRecordError::InvalidPayload);
        }
        slot.source = ModSource::from_index(source);
        slot.destination = ModDestination::from_index(destination);
        slot.amount = cursor.finite()?;
    }
    for slot in &mut patch.mod_matrix.dedicated {
        slot.enabled = cursor.u8()? != 0;
        let destination = usize::from(cursor.u8()?);
        if destination >= ModDestination::COUNT {
            return Err(PatchRecordError::InvalidPayload);
        }
        slot.destination = ModDestination::from_index(destination);
        slot.amount = cursor.finite()?;
    }

    let name_len = usize::from(cursor.u8()?);
    if name_len > PATCH_NAME_CAPACITY {
        return Err(PatchRecordError::InvalidPayload);
    }
    let name_bytes = cursor.bytes(PATCH_NAME_CAPACITY)?;
    let name = core::str::from_utf8(&name_bytes[..name_len])
        .map_err(|_| PatchRecordError::InvalidPayload)?;
    patch
        .name
        .push_str(name)
        .map_err(|_| PatchRecordError::InvalidPayload)?;

    let chord_len = usize::from(cursor.u8()?);
    if chord_len > CHORD_MEMORY_CAPACITY {
        return Err(PatchRecordError::InvalidPayload);
    }
    let chord = cursor.bytes(CHORD_MEMORY_CAPACITY)?;
    patch.unison_chord = crate::instrument::ChordMemory::from_intervals(&chord[..chord_len]);

    for track in &mut sequence.gated.tracks {
        track.destination = GatedDestination::from_rev2_raw(u16::from(cursor.u8()?));
        for step in &mut track.steps {
            *step = GatedStep::from_rev2_raw(u16::from(cursor.u8()?));
        }
    }
    for step in &mut sequence.poly.steps {
        for lane in &mut step.lanes {
            lane.note = PolyNote::from_rev2_raw(u16::from(cursor.u8()?));
            lane.velocity = PolyVelocity::from_rev2_raw(u16::from(cursor.u8()?));
        }
    }
    sequence.poly_length = if version >= 4 {
        let length = cursor.u8()?;
        if length == 0 || usize::from(length) > POLY_STEP_COUNT {
            return Err(PatchRecordError::InvalidPayload);
        }
        length
    } else {
        sequence.poly.implied_length()
    };
    sequence.gated_length = if version >= 4 {
        let length = cursor.u8()?;
        if length == 0 || usize::from(length) > GATED_STEP_COUNT {
            return Err(PatchRecordError::InvalidPayload);
        }
        length
    } else {
        sequence.gated.implied_length()
    };
    if cursor.position() - start != layer_payload_len(version, ids.len() + SEQUENCER_SETTINGS) {
        return Err(PatchRecordError::InvalidLength);
    }
    Ok((patch, sequence))
}

struct Writer<'a> {
    bytes: &'a mut [u8],
    position: usize,
}

impl<'a> Writer<'a> {
    fn new(bytes: &'a mut [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    fn u8(&mut self, value: u8) {
        self.bytes[self.position] = value;
        self.position += 1;
    }

    fn u16(&mut self, value: u16) {
        self.bytes[self.position..self.position + 2].copy_from_slice(&value.to_le_bytes());
        self.position += 2;
    }

    fn bytes(&mut self, value: &[u8]) {
        self.bytes[self.position..self.position + value.len()].copy_from_slice(value);
        self.position += value.len();
    }

    fn zeroes(&mut self, count: usize) {
        self.bytes[self.position..self.position + count].fill(0);
        self.position += count;
    }

    fn position(&self) -> usize {
        self.position
    }
}

struct Reader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> Reader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    fn u8(&mut self) -> Result<u8, PatchRecordError> {
        let value = *self
            .bytes
            .get(self.position)
            .ok_or(PatchRecordError::InvalidLength)?;
        self.position += 1;
        Ok(value)
    }

    fn u16(&mut self) -> Result<u16, PatchRecordError> {
        let bytes = self.bytes(2)?;
        Ok(u16::from_le_bytes([bytes[0], bytes[1]]))
    }

    /// The next number of 16 bits.
    fn finite(&mut self) -> Result<f32, PatchRecordError> {
        let value = f16_to_f32(self.u16()?);
        if value.is_finite() {
            Ok(value)
        } else {
            Err(PatchRecordError::NonFiniteValue)
        }
    }

    fn bytes(&mut self, count: usize) -> Result<&'a [u8], PatchRecordError> {
        let end = self
            .position
            .checked_add(count)
            .ok_or(PatchRecordError::InvalidLength)?;
        let value = self
            .bytes
            .get(self.position..end)
            .ok_or(PatchRecordError::InvalidLength)?;
        self.position = end;
        Ok(value)
    }

    fn position(&self) -> usize {
        self.position
    }
}

fn f32_to_f16(value: f32) -> u16 {
    let bits = value.to_bits();
    let sign = ((bits >> 16) & 0x8000) as u16;
    let exponent = ((bits >> 23) & 0xff) as i32 - 127 + 15;
    let mantissa = bits & 0x007f_ffff;

    if exponent <= 0 {
        if exponent < -10 {
            return sign;
        }
        let mantissa = mantissa | 0x0080_0000;
        let shift = (14 - exponent) as u32;
        let mut half = (mantissa >> shift) as u16;
        let remainder_mask = (1_u32 << shift) - 1;
        let remainder = mantissa & remainder_mask;
        let halfway = 1_u32 << (shift - 1);
        if remainder > halfway || (remainder == halfway && half & 1 != 0) {
            half = half.wrapping_add(1);
        }
        return sign | half;
    }
    if exponent >= 31 {
        return sign | 0x7c00;
    }

    let mut half = sign | ((exponent as u16) << 10) | ((mantissa >> 13) as u16);
    let remainder = mantissa & 0x1fff;
    if remainder > 0x1000 || (remainder == 0x1000 && half & 1 != 0) {
        half = half.wrapping_add(1);
    }
    half
}

fn encode_value(value: f32) -> Result<u16, PatchRecordError> {
    if !value.is_finite() {
        return Err(PatchRecordError::NonFiniteValue);
    }
    let encoded = f32_to_f16(value);
    if encoded & 0x7c00 == 0x7c00 {
        Err(PatchRecordError::ValueOutOfRange)
    } else {
        Ok(encoded)
    }
}

fn f16_to_f32(value: u16) -> f32 {
    let sign = (u32::from(value & 0x8000)) << 16;
    let exponent = u32::from((value >> 10) & 0x1f);
    let mantissa = u32::from(value & 0x03ff);
    let bits = match exponent {
        0 if mantissa == 0 => sign,
        0 => {
            let leading = mantissa.leading_zeros() - 22;
            let normalized = (mantissa << (leading + 1)) & 0x03ff;
            let exponent = 127 - 15 - leading;
            sign | (exponent << 23) | (normalized << 13)
        }
        31 => sign | 0x7f80_0000 | (mantissa << 13),
        _ => sign | ((exponent + 112) << 23) | (mantissa << 13),
    };
    f32::from_bits(bits)
}

pub fn crc32(bytes: &[u8]) -> u32 {
    let mut crc = 0xffff_ffff_u32;
    for byte in bytes {
        crc ^= u32::from(*byte);
        for _ in 0..8 {
            crc = (crc >> 1) ^ (0xedb8_8320_u32 & (0_u32.wrapping_sub(crc & 1)));
        }
    }
    !crc
}

/// Parameter order of record versions 2 and 3. Frozen: see [`param_ids`].
const PARAM_IDS_V3: [ParamId; 107] = [
    ParamId::hesper_osc(OscSlot::Osc1, OscParam::Waveform),
    ParamId::hesper_osc(OscSlot::Osc1, OscParam::Enabled),
    ParamId::hesper_osc(OscSlot::Osc1, OscParam::Pitch),
    ParamId::hesper_osc(OscSlot::Osc1, OscParam::FineTune),
    ParamId::hesper_osc(OscSlot::Osc1, OscParam::Shape),
    ParamId::hesper_osc(OscSlot::Osc1, OscParam::Level),
    ParamId::hesper_osc(OscSlot::Osc1, OscParam::NoteReset),
    ParamId::hesper_osc(OscSlot::Osc1, OscParam::KeyTrack),
    ParamId::hesper_osc(OscSlot::Osc1, OscParam::Glide),
    ParamId::hesper_osc(OscSlot::Osc2, OscParam::Waveform),
    ParamId::hesper_osc(OscSlot::Osc2, OscParam::Enabled),
    ParamId::hesper_osc(OscSlot::Osc2, OscParam::Pitch),
    ParamId::hesper_osc(OscSlot::Osc2, OscParam::FineTune),
    ParamId::hesper_osc(OscSlot::Osc2, OscParam::Shape),
    ParamId::hesper_osc(OscSlot::Osc2, OscParam::Level),
    ParamId::hesper_osc(OscSlot::Osc2, OscParam::NoteReset),
    ParamId::hesper_osc(OscSlot::Osc2, OscParam::KeyTrack),
    ParamId::hesper_osc(OscSlot::Osc2, OscParam::Glide),
    ParamId::hesper(HesperParam::Mix),
    ParamId::hesper(HesperParam::SubLevel),
    ParamId::hesper(HesperParam::NoiseLevel),
    ParamId::hesper(HesperParam::HardSync),
    ParamId::hesper(HesperParam::Slop),
    ParamId::Voice(VoiceParam::GlideMode),
    ParamId::Voice(VoiceParam::GlideEnabled),
    ParamId::Voice(VoiceParam::PitchBendRange),
    ParamId::Voice(VoiceParam::KeyMode),
    ParamId::Voice(VoiceParam::UnisonEnabled),
    ParamId::Voice(VoiceParam::UnisonMode),
    ParamId::Voice(VoiceParam::UnisonDetune),
    ParamId::Layer(LayerParam::Bpm),
    ParamId::Layer(LayerParam::ClockDivide),
    ParamId::Filter(FilterParam::Cutoff),
    ParamId::Filter(FilterParam::Resonance),
    ParamId::Filter(FilterParam::Poles),
    ParamId::Filter(FilterParam::KeyTrack),
    ParamId::Env(EnvId::Filter, EnvParam::Amount),
    ParamId::Env(EnvId::Filter, EnvParam::Velocity),
    ParamId::Filter(FilterParam::AudioMod),
    ParamId::Env(EnvId::Filter, EnvParam::Delay),
    ParamId::Env(EnvId::Filter, EnvParam::Attack),
    ParamId::Env(EnvId::Filter, EnvParam::Decay),
    ParamId::Env(EnvId::Filter, EnvParam::Sustain),
    ParamId::Env(EnvId::Filter, EnvParam::Release),
    ParamId::Amp(AmpParam::PanSpread),
    ParamId::Amp(AmpParam::PanModMode),
    ParamId::Amp(AmpParam::Level),
    ParamId::Env(EnvId::Amp, EnvParam::Amount),
    ParamId::Env(EnvId::Amp, EnvParam::Velocity),
    ParamId::Env(EnvId::Amp, EnvParam::Delay),
    ParamId::Env(EnvId::Amp, EnvParam::Attack),
    ParamId::Env(EnvId::Amp, EnvParam::Decay),
    ParamId::Env(EnvId::Amp, EnvParam::Sustain),
    ParamId::Env(EnvId::Amp, EnvParam::Release),
    ParamId::AuxEnv(AuxEnvParam::Destination),
    ParamId::Env(EnvId::Aux, EnvParam::Amount),
    ParamId::Env(EnvId::Aux, EnvParam::Velocity),
    ParamId::Env(EnvId::Aux, EnvParam::Delay),
    ParamId::Env(EnvId::Aux, EnvParam::Attack),
    ParamId::Env(EnvId::Aux, EnvParam::Decay),
    ParamId::Env(EnvId::Aux, EnvParam::Sustain),
    ParamId::Env(EnvId::Aux, EnvParam::Release),
    ParamId::AuxEnv(AuxEnvParam::Loop),
    ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Rate),
    ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Depth),
    ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Waveform),
    ParamId::Lfo(LfoSlot::Lfo1, LfoParam::Destination),
    ParamId::Lfo(LfoSlot::Lfo1, LfoParam::ClockSync),
    ParamId::Lfo(LfoSlot::Lfo1, LfoParam::SyncDivision),
    ParamId::Lfo(LfoSlot::Lfo1, LfoParam::KeySync),
    ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Rate),
    ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Depth),
    ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Waveform),
    ParamId::Lfo(LfoSlot::Lfo2, LfoParam::Destination),
    ParamId::Lfo(LfoSlot::Lfo2, LfoParam::ClockSync),
    ParamId::Lfo(LfoSlot::Lfo2, LfoParam::SyncDivision),
    ParamId::Lfo(LfoSlot::Lfo2, LfoParam::KeySync),
    ParamId::Lfo(LfoSlot::Lfo3, LfoParam::Rate),
    ParamId::Lfo(LfoSlot::Lfo3, LfoParam::Depth),
    ParamId::Lfo(LfoSlot::Lfo3, LfoParam::Waveform),
    ParamId::Lfo(LfoSlot::Lfo3, LfoParam::Destination),
    ParamId::Lfo(LfoSlot::Lfo3, LfoParam::ClockSync),
    ParamId::Lfo(LfoSlot::Lfo3, LfoParam::SyncDivision),
    ParamId::Lfo(LfoSlot::Lfo3, LfoParam::KeySync),
    ParamId::Lfo(LfoSlot::Lfo4, LfoParam::Rate),
    ParamId::Lfo(LfoSlot::Lfo4, LfoParam::Depth),
    ParamId::Lfo(LfoSlot::Lfo4, LfoParam::Waveform),
    ParamId::Lfo(LfoSlot::Lfo4, LfoParam::Destination),
    ParamId::Lfo(LfoSlot::Lfo4, LfoParam::ClockSync),
    ParamId::Lfo(LfoSlot::Lfo4, LfoParam::SyncDivision),
    ParamId::Lfo(LfoSlot::Lfo4, LfoParam::KeySync),
    ParamId::Effect(EffectParam::Enabled),
    ParamId::Effect(EffectParam::Type),
    ParamId::Effect(EffectParam::Mix),
    ParamId::Effect(EffectParam::ClockSync),
    ParamId::Effect(EffectParam::Param1),
    ParamId::Effect(EffectParam::Param2),
    ParamId::Arp(ArpParam::Enabled),
    ParamId::Arp(ArpParam::Mode),
    ParamId::Arp(ArpParam::Range),
    ParamId::Arp(ArpParam::Repeats),
    ParamId::Arp(ArpParam::Relatch),
    ParamId::Arp(ArpParam::Hold),
    ParamId::Arp(ArpParam::BeatSync),
    ParamId::Arp(ArpParam::SustainMode),
    ParamId::Layer(LayerParam::ProgramVolume),
    ParamId::Voice(VoiceParam::AnalogDrift),
];

#[cfg(test)]
mod tests {
    use super::*;
    use crate::instrument::{DedicatedModSlot, LayerId, ModMatrixSlot};
    use rand_core::{Rng, SeedableRng};
    use rand_pcg::Pcg32;

    fn assert_close(expected: f32, actual: f32) {
        let tolerance = expected.abs().max(1.0) * 0.001;
        assert!(
            (expected - actual).abs() <= tolerance,
            "{expected} != {actual}"
        );
    }

    fn random_unit(rng: &mut impl Rng) -> f32 {
        rng.next_u32() as f32 / u32::MAX as f32
    }

    fn assert_patch_close(expected: &LayerPatch, actual: &LayerPatch) {
        let mut actual_values = [0.0; PARAM_IDS.len()];
        let mut count = 0;
        actual.for_each_param(|_, value| {
            actual_values[count] = value;
            count += 1;
        });
        let mut count = 0;
        expected.for_each_param(|_, value| {
            assert_close(value, actual_values[count]);
            count += 1;
        });
        assert_eq!(expected.name, actual.name);
        assert_eq!(expected.unison_chord, actual.unison_chord);
        for (expected, actual) in expected
            .mod_matrix
            .free_slots
            .iter()
            .zip(actual.mod_matrix.free_slots.iter())
        {
            assert_eq!(expected.enabled, actual.enabled);
            assert_eq!(expected.source, actual.source);
            assert_eq!(expected.destination, actual.destination);
            assert_close(expected.amount, actual.amount);
        }
        for (expected, actual) in expected
            .mod_matrix
            .dedicated
            .iter()
            .zip(actual.mod_matrix.dedicated.iter())
        {
            assert_eq!(expected.enabled, actual.enabled);
            assert_eq!(expected.destination, actual.destination);
            assert_close(expected.amount, actual.amount);
        }
    }

    #[test]
    fn default_patch_round_trips() {
        let mut record = [0; PATCH_RECORD_SIZE];
        let patch = StoredProgram::default();
        PatchRecord::encode(&patch, &mut record).unwrap();
        let decoded = PatchRecord::decode(&record).unwrap();
        assert_patch_close(&patch.layer_a, &decoded.layer_a);
        assert_patch_close(&patch.layer_b, &decoded.layer_b);
        assert_eq!(patch.mode, decoded.mode);
        assert_eq!(patch.split_point, decoded.split_point);
        assert!(
            record[HEADER_LEN + PAYLOAD_LEN..]
                .iter()
                .all(|byte| *byte == 0xff)
        );
    }

    #[test]
    fn version_2_record_migrates_shape_mod_onto_percent_scale() {
        let mut old_patch = StoredProgram::default();
        old_patch.layer_a.osc1.shape_mod = 50.0 / 99.0;
        old_patch.layer_a.osc2.shape_mod = 1.0;
        let mut record = [0; PATCH_RECORD_SIZE];
        PatchRecord::encode(&old_patch, &mut record).unwrap();
        downgrade(&mut record, 2);

        let decoded = PatchRecord::decode(&record).unwrap();
        assert_close(0.5, decoded.layer_a.osc1.shape_mod);
        assert_close(0.99, decoded.layer_a.osc2.shape_mod);
    }

    #[test]
    fn version_3_record_takes_the_sequence_length_from_its_steps() {
        let mut old_patch = StoredProgram::default();
        for step in &mut old_patch.sequences.layer_b.poly.steps[..5] {
            step.lanes[0].velocity = PolyVelocity::Rest;
        }
        let mut record = [0; PATCH_RECORD_SIZE];
        PatchRecord::encode(&old_patch, &mut record).unwrap();
        downgrade(&mut record, 3);

        let decoded = PatchRecord::decode(&record).unwrap();
        assert_eq!(decoded.sequences.layer_a.poly_length, 16);
        assert_eq!(decoded.sequences.layer_b.poly_length, 5);
        assert_eq!(
            decoded.sequences.layer_b.poly,
            old_patch.sequences.layer_b.poly
        );
    }

    #[test]
    fn populated_patch_round_trips() {
        let mut patch = StoredProgram::from(Patch {
            mode: LayerMode::Split,
            split_point: 72,
            ..Patch::default()
        });
        patch.layer_a.name.push_str("Storage test A").unwrap();
        patch.layer_b.name.push_str("Storage test B").unwrap();
        patch.layer_a.unison_chord = crate::instrument::ChordMemory::from_intervals(&[0, 3, 7, 12]);
        patch.layer_a.filter.cutoff = 4321.25;
        patch.layer_b.filter.cutoff = 8765.0;
        patch.layer_a.osc1.fine_tune = -17.75;
        patch.layer_b.lfos[2].rate_hz = 13.125;
        patch.sequences.layer_a.sequencer_type = crate::instrument::SequencerType::Polyphonic;
        patch.sequences.layer_a.gated_mode = crate::instrument::GatedSequencerMode::KeyStep;
        patch.sequences.layer_a.gated.tracks[1].destination =
            crate::instrument::GatedDestination::Slew;
        patch.sequences.layer_a.gated.tracks[0].steps[15] = crate::instrument::GatedStep::Rest;
        patch.sequences.layer_a.poly_length = 12;
        patch.sequences.layer_b.poly_length = 64;
        patch.sequences.layer_a.gated_length = 5;
        patch.sequences.layer_a.poly.steps[63].lanes[5] = crate::instrument::PolyLaneStep {
            note: crate::instrument::PolyNote::Tie,
            velocity: crate::instrument::PolyVelocity::Velocity(127),
        };
        patch.layer_a.mod_matrix.free_slots[3] = ModMatrixSlot {
            enabled: true,
            source: ModSource::Velocity,
            destination: ModDestination::FilterCutoff,
            amount: -0.625,
        };
        patch.layer_b.mod_matrix.dedicated[1] = DedicatedModSlot {
            enabled: true,
            destination: ModDestination::FxMix,
            amount: 0.375,
        };
        let mut record = [0; PATCH_RECORD_SIZE];
        PatchRecord::encode(&patch, &mut record).unwrap();
        let decoded = PatchRecord::decode(&record).unwrap();
        assert_patch_close(&patch.layer_a, &decoded.layer_a);
        assert_patch_close(&patch.layer_b, &decoded.layer_b);
        assert_eq!(patch.sequences, decoded.sequences);
        assert_eq!(decoded.mode, LayerMode::Split);
        assert_eq!(decoded.split_point, 72);
    }

    #[test]
    fn randomized_patches_round_trip() {
        let mut rng = Pcg32::seed_from_u64(0x5eed_f1a5_1234_5678);
        for _ in 0..128 {
            let mut patch = StoredProgram::default();
            for layer in [LayerId::A, LayerId::B] {
                let layer = patch.layer_mut(layer);
                for id in PARAM_IDS.iter().copied() {
                    layer.set_param(id, random_unit(&mut rng) * 510.0 - 10.0);
                }
                for slot in &mut layer.mod_matrix.free_slots {
                    slot.enabled = rng.next_u32() & 1 != 0;
                    slot.source =
                        ModSource::from_index(rng.next_u32() as usize % ModSource::ALL.len());
                    slot.destination =
                        ModDestination::from_index(rng.next_u32() as usize % ModDestination::COUNT);
                    slot.amount = random_unit(&mut rng) * 2.0 - 1.0;
                }
                for slot in &mut layer.mod_matrix.dedicated {
                    slot.enabled = rng.next_u32() & 1 != 0;
                    slot.destination =
                        ModDestination::from_index(rng.next_u32() as usize % ModDestination::COUNT);
                    slot.amount = random_unit(&mut rng) * 2.0 - 1.0;
                }
            }
            patch.mode = match rng.next_u32() % 3 {
                0 => LayerMode::Normal,
                1 => LayerMode::Stack,
                _ => LayerMode::Split,
            };
            patch.split_point = (rng.next_u32() % 121) as u8;
            let mut record = [0; PATCH_RECORD_SIZE];
            PatchRecord::encode(&patch, &mut record).unwrap();
            let decoded = PatchRecord::decode(&record).unwrap();
            assert_patch_close(&patch.layer_a, &decoded.layer_a);
            assert_patch_close(&patch.layer_b, &decoded.layer_b);
            assert_eq!(patch.mode, decoded.mode);
            assert_eq!(patch.split_point, decoded.split_point);
        }
    }

    #[test]
    fn erased_slot_is_default_patch() {
        let erased = [0xff; PATCH_RECORD_SIZE];
        let mut encoded_default = [0; PATCH_RECORD_SIZE];
        PatchRecord::encode(&StoredProgram::default(), &mut encoded_default).unwrap();
        let encoded = PatchRecord::decode(&encoded_default).unwrap();
        let erased = PatchRecord::decode(&erased).unwrap();
        assert_patch_close(&encoded.layer_a, &erased.layer_a);
        assert_patch_close(&encoded.layer_b, &erased.layer_b);
    }

    #[test]
    fn corruption_and_versions_are_rejected() {
        let mut record = [0; PATCH_RECORD_SIZE];
        PatchRecord::encode(&StoredProgram::default(), &mut record).unwrap();
        record[HEADER_LEN + 7] ^= 1;
        assert!(matches!(
            PatchRecord::decode(&record),
            Err(PatchRecordError::ChecksumMismatch)
        ));
        PatchRecord::encode(&StoredProgram::default(), &mut record).unwrap();
        record[4] += 1;
        assert!(matches!(
            PatchRecord::decode(&record),
            Err(PatchRecordError::UnsupportedVersion)
        ));

        PatchRecord::encode(&StoredProgram::default(), &mut record).unwrap();
        record[5] = record[5].wrapping_add(1);
        assert!(matches!(
            PatchRecord::decode(&record),
            Err(PatchRecordError::CodecDrift)
        ));

        PatchRecord::encode(&StoredProgram::default(), &mut record).unwrap();
        record[6..8].copy_from_slice(&0_u16.to_le_bytes());
        assert!(matches!(
            PatchRecord::decode(&record),
            Err(PatchRecordError::InvalidLength)
        ));

        PatchRecord::encode(&StoredProgram::default(), &mut record).unwrap();
        record[HEADER_LEN] = 3;
        let checksum = crc32(&record[HEADER_LEN..HEADER_LEN + PAYLOAD_LEN]);
        record[8..12].copy_from_slice(&checksum.to_le_bytes());
        assert!(matches!(
            PatchRecord::decode(&record),
            Err(PatchRecordError::InvalidPayload)
        ));
    }

    #[test]
    fn values_outside_binary16_range_are_rejected_before_storage() {
        let mut patch = StoredProgram::default();
        patch.layer_b.filter.cutoff = f32::MAX;
        let mut record = [0; PATCH_RECORD_SIZE];
        assert_eq!(
            PatchRecord::encode(&patch, &mut record),
            Err(PatchRecordError::ValueOutOfRange)
        );
    }

    #[test]
    fn binary16_handles_storage_value_range() {
        for value in [0.0, -0.0, 0.0005, 0.022, 0.25, 1.0, 120.0, 500.0, 20_000.0] {
            assert_close(value, f16_to_f32(f32_to_f16(value)));
        }
    }

    #[test]
    fn crc32_matches_standard_vector() {
        assert_eq!(crc32(b"123456789"), 0xcbf4_3926);
    }

    /// Rewrites a current record as an older `version`, which stored no
    /// sequence length.
    fn downgrade(record: &mut [u8; PATCH_RECORD_SIZE], version: u8) {
        let layer_len = layer_payload_len(version, PARAM_COUNT);
        let first = HEADER_LEN + 2;
        record.copy_within(
            first + LAYER_PAYLOAD_LEN..first + LAYER_PAYLOAD_LEN + layer_len,
            first + layer_len,
        );
        let len = payload_len(version, PARAM_COUNT);
        record[HEADER_LEN + len..HEADER_LEN + PAYLOAD_LEN].fill(0xff);
        record[4] = version;
        record[6..8].copy_from_slice(&(len as u16).to_le_bytes());
        let checksum = crc32(&record[HEADER_LEN..HEADER_LEN + len]);
        record[8..12].copy_from_slice(&checksum.to_le_bytes());
    }
}
