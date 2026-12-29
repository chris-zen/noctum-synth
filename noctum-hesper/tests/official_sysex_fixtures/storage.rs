//! Official Rev2 factory programs round-tripped through patch storage.

use noctum_hesper::instrument::{
    LayerPatch, Patch, ProgramPatterns,
    midi::{PROGRAM_DATA_SYSEX_LEN, decode},
    patch_storage::{PATCH_RECORD_SIZE, PatchRecord},
    preset,
};

const FACTORY_BANK: &[u8] =
    include_bytes!("../../../reference/prophet-rev2/factory-programs/Rev2_Programs_v1.0.syx");

#[test]
fn all_factory_rev2_programs_round_trip_through_record() {
    assert_eq!(FACTORY_BANK.len() % PROGRAM_DATA_SYSEX_LEN, 0);
    for message in FACTORY_BANK.chunks_exact(PROGRAM_DATA_SYSEX_LEN) {
        let imported = decode::program_data(message).unwrap();
        let mut record = [0; PATCH_RECORD_SIZE];
        PatchRecord::encode(&imported.stored, &mut record).unwrap_or_else(|error| {
            panic!(
                "encode bank={} program={}: {error:?}",
                imported.bank, imported.program
            )
        });
        let decoded = PatchRecord::decode(&record).unwrap_or_else(|error| {
            panic!(
                "decode bank={} program={}: {error:?}",
                imported.bank, imported.program
            )
        });
        assert_patch_close(&imported.stored.layer_a, &decoded.layer_a);
        assert_patch_close(&imported.stored.layer_b, &decoded.layer_b);
        assert_eq!(imported.stored.sequences, decoded.sequences);
        assert_eq!(imported.stored.mode, decoded.mode);
        assert_eq!(imported.stored.split_point, decoded.split_point);
    }
}

#[test]
fn factory_rev2_program_round_trips_through_record() {
    let imported = decode::program_data(&FACTORY_BANK[..PROGRAM_DATA_SYSEX_LEN])
        .unwrap()
        .stored;
    let mut record = [0; PATCH_RECORD_SIZE];
    PatchRecord::encode(&imported, &mut record).unwrap();
    let decoded = PatchRecord::decode(&record).unwrap();
    assert_patch_close(&imported.layer_a, &decoded.layer_a);
    assert_patch_close(&imported.layer_b, &decoded.layer_b);
}

#[test]
fn all_factory_rev2_programs_come_back_from_the_preset_format() {
    for message in FACTORY_BANK.chunks_exact(PROGRAM_DATA_SYSEX_LEN) {
        let program = decode::program_data(message).unwrap().stored.into_program();
        let mut bytes = heapless::Vec::<u8, 65536>::new();
        preset::write(&program.patch, &program.patterns, &mut bytes).unwrap();
        let mut patch = Patch::default();
        let mut patterns = ProgramPatterns::default();
        let omissions = preset::read(&bytes, &mut patch, &mut patterns).unwrap();
        assert!(!omissions.any(), "{omissions:?}");
        assert_eq!(format!("{patch:?}"), format!("{:?}", program.patch));
        assert_eq!(patterns, program.patterns);
    }
}

fn assert_patch_close(expected: &LayerPatch, actual: &LayerPatch) {
    let mut actual_values = Vec::new();
    actual.for_each_param(|_, value| actual_values.push(value));
    let mut index = 0;
    expected.for_each_param(|_, value| {
        let tolerance = value.abs().max(1.0) * 0.001;
        assert!(
            (value - actual_values[index]).abs() <= tolerance,
            "{value} != {}",
            actual_values[index]
        );
        index += 1;
    });
    assert_eq!(expected.name, actual.name);
    assert_eq!(expected.unison_chord, actual.unison_chord);
    for (expected_slot, actual_slot) in expected
        .mod_matrix
        .free_slots
        .iter()
        .zip(actual.mod_matrix.free_slots.iter())
    {
        assert_eq!(expected_slot.enabled, actual_slot.enabled);
        assert_eq!(expected_slot.source, actual_slot.source);
        assert_eq!(expected_slot.destination, actual_slot.destination);
        let tolerance = expected_slot.amount.abs().max(1.0) * 0.001;
        assert!((expected_slot.amount - actual_slot.amount).abs() <= tolerance);
    }
    for (expected_slot, actual_slot) in expected
        .mod_matrix
        .dedicated
        .iter()
        .zip(actual.mod_matrix.dedicated.iter())
    {
        assert_eq!(expected_slot.enabled, actual_slot.enabled);
        assert_eq!(expected_slot.destination, actual_slot.destination);
        let tolerance = expected_slot.amount.abs().max(1.0) * 0.001;
        assert!((expected_slot.amount - actual_slot.amount).abs() <= tolerance);
    }
}
