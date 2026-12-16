//! Feature-gated generated measured bank assets compiled into the desktop binary.

mod monologue;
mod prophet5;

use crate::dsp::MeasuredBank;

use super::MeasuredBankId;

pub use monologue::MONOLOGUE_MEASURED_PROFILE;
pub use prophet5::PROPHET5_MEASURED_PROFILE;

const MONOLOGUE_SAMPLE_COUNT: usize = MONOLOGUE_MEASURED_PROFILE.sample_count;
const PROPHET5_SAMPLE_COUNT: usize = PROPHET5_MEASURED_PROFILE.sample_count;

static MONOLOGUE_BYTES: AlignedBytes<{ MONOLOGUE_SAMPLE_COUNT * 4 }> =
    AlignedBytes(*include_bytes!("monologue.f32le"));

static PROPHET5_BYTES: AlignedBytes<{ PROPHET5_SAMPLE_COUNT * 4 }> =
    AlignedBytes(*include_bytes!("prophet5.f32le"));

pub(super) fn bank(id: MeasuredBankId) -> MeasuredBank {
    match id {
        MeasuredBankId::Monologue => {
            MeasuredBank::from_compiled(samples(&MONOLOGUE_BYTES), &MONOLOGUE_MEASURED_PROFILE)
        }
        MeasuredBankId::Prophet5 => {
            MeasuredBank::from_compiled(samples(&PROPHET5_BYTES), &PROPHET5_MEASURED_PROFILE)
        }
    }
}

#[repr(C, align(4))]
struct AlignedBytes<const BYTES: usize>([u8; BYTES]);

fn samples<const BYTES: usize>(bytes: &'static AlignedBytes<BYTES>) -> &'static [f32] {
    const _: () = assert!(cfg!(target_endian = "little"));
    assert!(BYTES.is_multiple_of(core::mem::size_of::<f32>()));
    // AlignedBytes guarantees f32 alignment; every f32 bit pattern is valid.
    unsafe {
        core::slice::from_raw_parts(
            bytes.0.as_ptr().cast::<f32>(),
            BYTES / core::mem::size_of::<f32>(),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn compiled_assets_match_their_generated_profiles() {
        for id in MeasuredBankId::ALL.iter().map(|(_, id)| *id) {
            let compiled = bank(id);
            let validated = MeasuredBank::new(
                match id {
                    MeasuredBankId::Monologue => samples(&MONOLOGUE_BYTES),
                    MeasuredBankId::Prophet5 => samples(&PROPHET5_BYTES),
                },
                compiled.profile(),
            )
            .expect("compiled samples must match their generated profile");
            assert_eq!(validated.report(), compiled.report());
        }
    }
}
