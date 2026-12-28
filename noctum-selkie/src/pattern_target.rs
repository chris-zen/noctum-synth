//! What the parameter rows of a pattern can move.

use noctum_core::{control::ModDestinationIndex, param::ParamIndex};

use crate::param::ParamId;

/// The parameters that a pattern can move, in the order of a menu: the macros, and
/// what sets the depth of the modulation and the effects. A step at full amount and
/// value moves one by 1, which takes a knob from one end to the other.
pub const PATTERN_TARGETS: [ParamId; 22] = [
    ParamId::ExciterColour,
    ParamId::ExciterShape,
    ParamId::ExciterContour,
    ParamId::ExciterLevel,
    ParamId::ResonatorStructure,
    ParamId::ResonatorBrightness,
    ParamId::ResonatorDamping,
    ParamId::ResonatorLevel,
    ParamId::PlayGlide,
    ParamId::PlayDamper,
    ParamId::LfoRate,
    ParamId::Lfo2Rate,
    ParamId::Mod1Amount,
    ParamId::Mod2Amount,
    ParamId::Mod3Amount,
    ParamId::Mod4Amount,
    ParamId::Mod5Amount,
    ParamId::Mod6Amount,
    ParamId::Mod7Amount,
    ParamId::Mod8Amount,
    ParamId::DelayMix,
    ParamId::ReverbMix,
];

/// The number of a target in a row and in a file: that of its parameter, which never
/// changes.
pub const fn pattern_target_index(id: ParamId) -> ModDestinationIndex {
    ModDestinationIndex(id as u8)
}

/// A bit for the number of each of [`PATTERN_TARGETS`]: a search of the list for
/// every row of a pattern takes kilobytes of the firmware's code.
const TARGET_BITS: u128 = {
    let mut bits = 0;
    let mut at = 0;
    while at < PATTERN_TARGETS.len() {
        bits |= 1 << pattern_target_index(PATTERN_TARGETS[at]).0;
        at += 1;
    }
    bits
};

/// The target of that number, or `None` for a parameter that patterns leave alone.
pub fn pattern_target(index: ModDestinationIndex) -> Option<ParamId> {
    let is_target = TARGET_BITS.checked_shr(u32::from(index.0))? & 1 != 0;
    is_target
        .then(|| ParamId::from_index(ParamIndex(u16::from(index.0))))
        .flatten()
}

#[cfg(test)]
mod tests {
    use crate::midi::KNOBS;

    use super::*;

    #[test]
    fn targets_keep_their_numbers_and_are_knobs_without_steps() {
        for id in PATTERN_TARGETS {
            assert_eq!(pattern_target(pattern_target_index(id)), Some(id));
            assert!(id as u16 <= u16::from(u8::MAX));
            let spec = id.spec();
            assert_eq!((spec.max, spec.choice_count()), (1.0, 0), "{id:?}");
        }
        assert!(KNOBS.iter().all(|id| PATTERN_TARGETS.contains(id)));
        assert_eq!(
            pattern_target(pattern_target_index(ParamId::ExciterEngine)),
            None
        );
    }
}
