//! Pins what a stored program means by a position or a choice.
//!
//! `golden/params-v1.txt` lists the parameters in the order of
//! [`PARAM_POSITIONS`], then the sources and destinations of the modulation
//! matrix. A failure here means that a saved program would change. Only new
//! lines at the end of a list, and new choices at the end of a line's choices,
//! may change the file.

use noctum_core::param::{ParamKind, ParamSpec};
use noctum_hesper::instrument::{
    DedicatedModSource, ModDestination, ModSource, PARAM_POSITIONS, ParamId,
};

const PARAM_LIST: &str = include_str!("golden/params-v1.txt");

/// The parameters that no program stores.
const NOT_STORED: [&str; 3] = ["vca_drive", "analog_drift", "program_volume"];

fn line(position: usize, spec: &ParamSpec, default: f32) -> String {
    let kind = match spec.kind {
        ParamKind::Continuous(unit) => format!("{unit:?}"),
        ParamKind::Toggle => "Toggle".to_owned(),
        ParamKind::Choice { count, label } => {
            let choices: Vec<_> = (0..count).map(label).collect();
            format!("Choice[{}]", choices.join("|"))
        }
    };
    format!(
        "{position}\t{}\t{kind}\t{}..{}\tdefault {default}",
        spec.key, spec.min, spec.max
    )
}

fn param_list() -> String {
    let mut lines: Vec<_> = PARAM_POSITIONS
        .iter()
        .enumerate()
        .map(|(position, id)| line(position, id.spec(), id.default_value()))
        .collect();
    lines.push("mod sources".to_owned());
    lines.extend(
        ModSource::ALL
            .iter()
            .map(|source| format!("{}\t{}", source.index(), source.name())),
    );
    lines.push("mod destinations".to_owned());
    lines.extend(
        ModDestination::ALL
            .iter()
            .map(|destination| format!("{}\t{}", destination.index(), destination.name())),
    );
    lines.push("dedicated mod sources".to_owned());
    lines.extend(
        DedicatedModSource::ALL
            .iter()
            .map(|source| format!("{}\t{}", source.index(), source.name())),
    );
    lines.join("\n") + "\n"
}

#[test]
fn positions_and_choices_are_those_that_were_frozen() {
    let now = param_list();
    for (now, frozen) in now.lines().zip(PARAM_LIST.lines()) {
        assert_eq!(now, frozen);
    }
    assert_eq!(now, PARAM_LIST);
}

#[test]
fn every_stored_parameter_has_one_position() {
    for id in ParamId::ALL {
        let positions = PARAM_POSITIONS.iter().filter(|&&other| other == id).count();
        let expected = usize::from(!NOT_STORED.contains(&id.spec().key));
        assert_eq!(positions, expected, "{}", id.spec().key);
    }
}
