//! Times the Chimera engine: every pair of an exciter and a body, with its delay
//! memory in DTCM and in SDRAM, then again with a delay and a reverb after it.
//! Results are cycles per sample, of the 10,000 there are at 48 kHz. See
//! PERFORMANCE.md.
//!
//! Chimera has no effects yet, so the delay and the reverb are the blocks of
//! synth-core, with their memory in SDRAM: a damped stereo delay, and the
//! reverb of the model.
#![no_std]
#![no_main]

use core::hint::black_box;

use cortex_m::peripheral::DWT;
use defmt_rtt as _;
use embassy_daisy::{Board, audio::BLOCK_LENGTH};
// For the start-up code that copies the audio code to ITCM.
use noctum_micro as _;
use panic_probe as _;
use static_cell::ConstStaticCell;
use synth_chimera::{
    BodyEngine, CONTROL_PERIOD, ExciterEngine, ParamId, Patch, SynthEngine, delay_memory_len,
};
use synth_core::{
    create_render_context,
    dsp::effects::{
        ReverbSettings, SelectableReverb, StereoFeedbackDelay, StereoFeedbackDelaySettings,
        crossfade,
    },
};

const SAMPLE_RATE_HZ: f32 = 48_000.0;
/// Room for [`delay_memory_len`] at this rate.
const MEMORY_SAMPLES: usize = 13_400;
const WARMUP_BLOCKS: usize = 128;
const MEASURED_BLOCKS: usize = 512;
/// One second for each side.
const ECHO_SAMPLES: usize = 2 * 48_000;
const REVERB_SAMPLES: usize = 48_000;
const EFFECT_MIX: f32 = 0.3;
/// Blocks in which a change of engine is over.
const FADE_BLOCKS: usize = 60;

type Engine<'a> = SynthEngine<&'a mut [f32]>;

/// A delay into a reverb, as the engine might have after its voice.
struct Effects<'a> {
    delay: StereoFeedbackDelay,
    reverb: SelectableReverb,
    delay_memory: &'a mut [f32],
    reverb_memory: &'a mut [f32],
}

impl Effects<'_> {
    fn process(&mut self, frames: &mut [f32]) {
        let echo = StereoFeedbackDelaySettings {
            delay_samples: 0.375 * SAMPLE_RATE_HZ,
            feedback: 0.4,
            saturation_drive: 1.0,
            damping_hz: Some(4_000.0),
            time_glide_hz: None,
        };
        let mut ctx = create_render_context!();
        for frame in frames.as_chunks_mut::<2>().0 {
            let (mut left, mut right) = (frame[0], frame[1]);
            if let Some((wet_left, wet_right)) =
                self.delay
                    .next(left, right, self.delay_memory, echo, SAMPLE_RATE_HZ)
            {
                left = crossfade(left, wet_left, EFFECT_MIX);
                right = crossfade(right, wet_right, EFFECT_MIX);
            }
            if let Some((wet_left, wet_right)) = self.reverb.next(
                left,
                right,
                self.reverb_memory,
                ReverbSettings::default(),
                SAMPLE_RATE_HZ,
                &mut ctx,
            ) {
                left = crossfade(left, wet_left, EFFECT_MIX);
                right = crossfade(right, wet_right, EFFECT_MIX);
            }
            frame[0] = left;
            frame[1] = right;
        }
    }
}

static DTCM_MEMORY: ConstStaticCell<[f32; MEMORY_SAMPLES]> =
    ConstStaticCell::new([0.0; MEMORY_SAMPLES]);

#[cortex_m_rt::entry]
fn main() -> ! {
    let mut core = cortex_m::Peripherals::take().expect("Cortex-M peripherals already initialized");
    core.DCB.enable_trace();
    core.DWT.enable_cycle_counter();
    core.SCB.enable_icache();
    let parts = Board::take().expect("Daisy board already initialized");
    let mut sdram = parts
        .sdram
        .init(&mut core.MPU, &mut core.SCB, &mut core.CPUID)
        .expect("SDRAM data/address-line test failed");
    let sdram_memory = sdram
        .allocate_f32(MEMORY_SAMPLES)
        .expect("SDRAM allocation failed");
    let echo_memory = sdram
        .allocate_f32(ECHO_SAMPLES)
        .expect("SDRAM allocation failed");
    let reverb_memory = sdram
        .allocate_f32(REVERB_SAMPLES)
        .expect("SDRAM allocation failed");
    let dtcm_memory = DTCM_MEMORY.take();
    defmt::info!(
        "Chimera benchmark engine_bytes={} delay_samples={} frames={}",
        size_of::<Engine<'static>>(),
        delay_memory_len(SAMPLE_RATE_HZ),
        BLOCK_LENGTH,
    );

    for (place, memory) in [
        ("dtcm", &mut dtcm_memory[..]),
        ("sdram", &mut *sdram_memory),
    ] {
        for exciter in ExciterEngine::ALL {
            for body in BodyEngine::ALL {
                run_case(place, memory, None, exciter, body);
            }
        }
    }
    let mut effects = Effects {
        delay: StereoFeedbackDelay::default(),
        reverb: SelectableReverb::new(noctum_micro::model::REVERB),
        delay_memory: echo_memory,
        reverb_memory,
    };
    measure_effects_alone(&mut effects);
    for exciter in ExciterEngine::ALL {
        for body in BodyEngine::ALL {
            run_case("sdram+fx", sdram_memory, Some(&mut effects), exciter, body);
        }
    }
    defmt::info!("Chimera benchmark complete");
    loop {
        cortex_m::asm::wfi();
    }
}

fn measure_effects_alone(effects: &mut Effects<'_>) {
    let mut total = 0_u64;
    let mut maximum = 0;
    // Past the delay time, so that its memory has sound.
    for block in 0..1_000 + MEASURED_BLOCKS {
        let mut frames: [f32; 2 * BLOCK_LENGTH] =
            core::array::from_fn(|index| (index as f32 / BLOCK_LENGTH as f32 - 1.0) * 0.4);
        let start = DWT::cycle_count();
        effects.process(black_box(&mut frames));
        let cycles = DWT::cycle_count().wrapping_sub(start);
        black_box(&frames);
        if block >= 1_000 {
            total += u64::from(cycles);
            maximum = maximum.max(cycles);
        }
    }
    defmt::info!(
        "case=effects-alone cycles_per_sample average={} max={}",
        (total / MEASURED_BLOCKS as u64) as u32 / BLOCK_LENGTH as u32,
        maximum / BLOCK_LENGTH as u32,
    );
}

fn run_case(
    place: &str,
    memory: &mut [f32],
    mut effects: Option<&mut Effects<'_>>,
    exciter: ExciterEngine,
    body: BodyEngine,
) {
    let mut engine =
        SynthEngine::new(SAMPLE_RATE_HZ, memory).expect("the rate and the memory are valid");
    let mut patch = Patch::default();
    patch.exciter.engine = exciter;
    patch.exciter.contour = 1.0;
    patch.body.engine = body;
    patch.body.structure = 0.5;
    engine.apply_patch(&patch);
    engine.note_on(48, 1.0);
    for _ in 0..WARMUP_BLOCKS {
        render(&mut engine, effects.as_deref_mut());
    }
    let held = measure(
        &mut engine,
        effects.as_deref_mut(),
        MEASURED_BLOCKS,
        |_, _| {},
    );
    // Every macro on its way: all coefficients are computed anew each period.
    let moving = measure(
        &mut engine,
        effects.as_deref_mut(),
        MEASURED_BLOCKS,
        move_macros,
    );
    let strikes = measure(
        &mut engine,
        effects.as_deref_mut(),
        MEASURED_BLOCKS,
        |engine, block| engine.note_on(36 + (block % 48) as u8, 1.0),
    );
    // Four notes within every block, as a chord from a sequencer.
    let chords = measure(
        &mut engine,
        effects.as_deref_mut(),
        MEASURED_BLOCKS,
        |engine, block| {
            for key in [0, 4, 7, 12] {
                engine.note_on(36 + key + (block % 48) as u8, 1.0);
            }
        },
    );
    // Both engines change, so two of each sound: to every other pair, with the
    // macros still and on their way.
    let mut change_max = 0;
    let mut change_moving_max = 0;
    for to_exciter in ExciterEngine::ALL {
        for to_body in BodyEngine::ALL {
            if to_exciter == exciter || to_body == body {
                continue;
            }
            let mut other = patch;
            other.exciter.engine = to_exciter;
            other.body.engine = to_body;
            for is_moving in [false, true] {
                engine.apply_patch(&patch);
                for _ in 0..FADE_BLOCKS {
                    render(&mut engine, effects.as_deref_mut());
                }
                engine.apply_patch(&other);
                let change = measure(
                    &mut engine,
                    effects.as_deref_mut(),
                    FADE_BLOCKS,
                    |engine, block| {
                        if is_moving {
                            move_macros(engine, block);
                        }
                    },
                );
                let maximum = if is_moving {
                    &mut change_moving_max
                } else {
                    &mut change_max
                };
                *maximum = change.maximum.max(*maximum);
            }
        }
    }
    defmt::info!(
        "case={}-{} memory={} cycles_per_sample held={} held_max={} moving={} moving_max={} strikes={} strikes_max={} chords_max={} change_max={} change_moving_max={}",
        exciter.name(),
        body.name(),
        place,
        held.average,
        held.maximum,
        moving.average,
        moving.maximum,
        strikes.average,
        strikes.maximum,
        chords.maximum,
        change_max,
        change_moving_max,
    );
}

/// Sends every macro from one end of its range to the other, and back.
fn move_macros(engine: &mut Engine<'_>, block: usize) {
    let position = (block / 8 % 2) as f32;
    for id in [
        ParamId::ExciterColour,
        ParamId::ExciterShape,
        ParamId::BodyStructure,
        ParamId::BodyBrightness,
        ParamId::BodyDamping,
    ] {
        engine.set_param(id, position);
    }
}

/// Cycles per sample, of all blocks and of the slowest.
struct Timing {
    average: u32,
    maximum: u32,
}

/// Times `control` and the rendering of a block together.
fn measure(
    engine: &mut Engine<'_>,
    mut effects: Option<&mut Effects<'_>>,
    blocks: usize,
    mut control: impl FnMut(&mut Engine<'_>, usize),
) -> Timing {
    let mut total = 0_u64;
    let mut maximum = 0;
    for block in 0..blocks {
        let start = DWT::cycle_count();
        control(engine, block);
        render(engine, effects.as_deref_mut());
        let cycles = DWT::cycle_count().wrapping_sub(start);
        total += u64::from(cycles);
        maximum = maximum.max(cycles);
    }
    let samples = BLOCK_LENGTH as u32;
    Timing {
        average: (total / blocks as u64) as u32 / samples,
        maximum: maximum / samples,
    }
}

fn render(engine: &mut Engine<'_>, effects: Option<&mut Effects<'_>>) {
    const {
        assert!(
            BLOCK_LENGTH == CONTROL_PERIOD,
            "one control update per block"
        )
    };
    let mut frames = [0.0; 2 * BLOCK_LENGTH];
    engine.process_interleaved(&mut frames, 2);
    if let Some(effects) = effects {
        effects.process(&mut frames);
    }
    black_box(&frames);
}
