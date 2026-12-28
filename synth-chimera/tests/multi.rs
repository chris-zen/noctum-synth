//! Setups of several timbres in patch files.

#![cfg(feature = "serde")]

use synth_chimera::{Multi, ParamId, PatchFile, ResonatorEngine, TIMBRES_SCHEMA_VERSION, Zone};

const PATCH: &str = include_str!("golden/patch-v1.chimera");

fn save(multi: &Multi) -> String {
    serde_json::to_string(&PatchFile::from(multi)).unwrap()
}

fn read(json: &str) -> Option<Multi> {
    serde_json::from_str::<PatchFile>(json).ok()?.into_multi()
}

#[test]
fn one_timbre_everywhere_keeps_the_old_form() {
    let multi = read(PATCH).unwrap();
    assert_eq!(multi.count(), 1);
    assert_eq!(
        serde_json::to_string_pretty(&PatchFile::from(&multi)).unwrap(),
        PATCH.trim_end()
    );
}

#[test]
fn timbres_and_zones_load_back() {
    for count in [1, 2, 4] {
        let mut multi = Multi::default();
        multi.set_count(count);
        for index in 0..count {
            multi.set_param(index, ParamId::ResonatorDamping, 0.1 * index as f32);
            multi.layer_mut(index).zone = Zone {
                low: 12 * index as u8,
                high: 100,
                channel: index as u8 + 1,
                level: 0.5,
                pan: -0.25,
                transpose: -12,
            };
        }
        multi.layer_mut(count - 1).program.resonator.engine = ResonatorEngine::Modal;
        multi.set_param(count - 1, ParamId::Bpm, 97.0);

        let saved = save(&multi);
        let file: serde_json::Value = serde_json::from_str(&saved).unwrap();
        assert_eq!(file["schema_version"], TIMBRES_SCHEMA_VERSION);
        let loaded = read(&saved).unwrap();
        assert_eq!(loaded, multi);
        assert!(loaded.layers().iter().all(|l| l.program.clock.bpm == 97.0));
        // What reads a single sound gets the first.
        let file: PatchFile = serde_json::from_str(&saved).unwrap();
        assert_eq!(file.into_program().unwrap(), multi.layer(0).program);
    }
}

#[test]
fn what_no_build_wrote_is_refused_or_brought_into_range() {
    let five = r#"{"schema_version": 3, "timbres": [{"schema_version": 1}, {"schema_version": 1},
        {"schema_version": 1}, {"schema_version": 1}]}"#;
    assert_eq!(read(five), None);
    assert_eq!(
        read(r#"{"schema_version": 3, "timbres": [{"schema_version": 9}]}"#),
        None
    );
    let three = r#"{"schema_version": 3, "zone": {"level": 9.0, "channel": 40},
        "timbres": [{"schema_version": 1}, {"schema_version": 1}]}"#;
    let multi = read(three).unwrap();
    assert_eq!(multi.count(), 4);
    assert_eq!(
        (multi.layer(0).zone.level, multi.layer(0).zone.channel),
        (1.0, 0)
    );
}
