//! Renders demos of the Selkie instrument to WAV files.
//!
//! Without `--exciter`, `--resonator`, `--route`, `--set` or `--sweep` it writes the
//! demo set; with any of them it writes one phrase with the macros, routes and
//! settings given. With
//! `--factory` it writes a file for each factory patch, at the level it plays.

use std::{error::Error, fs, path::PathBuf, time::Instant};

use clap::{Parser, ValueEnum};

use noctum_core::{
    ControlMessage,
    control::{LayerTarget, TransportCommand},
    param::ParamKind,
    sequencer::{PatternBank, RowKind, RunMode},
};
use noctum_selkie::{
    ArpMode, ArpPatch, CONTROL_PERIOD, ClockDivision, DelayPatch, DelaySync, ExciterEngine,
    ExciterPatch, FACTORY_PATCHES, LfoPatch, LfoSyncDivision, LfoWaveform, MOD_SLOTS,
    ModDestination, ModEnvelopePatch, ModSlot, ModSource, PARAMS, ParamId, Patch, ResonatorEngine,
    ResonatorPatch, ReverbPatch, Synth, delay_memory_len,
};

const SAMPLE_RATE: u32 = 48_000;

/// MIDI note, seconds until the key is released, seconds until the next note.
const PHRASE: [(u8, f32, f32); 8] = [
    (36, 0.22, 0.25),
    (48, 0.22, 0.25),
    (43, 0.22, 0.25),
    (51, 0.22, 0.25),
    (55, 0.45, 0.5),
    (60, 0.22, 0.25),
    (67, 0.22, 0.25),
    (48, 1.2, 1.8),
];

#[derive(Parser)]
#[command(about = "Render demos of the Selkie exciter/resonator synth")]
struct Args {
    /// Where the WAV files go.
    #[arg(long, default_value = "target/selkie")]
    out: PathBuf,
    /// Render the factory patches into `factory/` under `--out`.
    #[arg(long, conflicts_with_all = ["exciter", "resonator", "route", "set", "sweep"])]
    factory: bool,
    /// Render four bars of each factory sequence into `sequences/` under `--out`.
    #[arg(long, conflicts_with_all = ["exciter", "resonator", "route", "set", "sweep", "factory"])]
    sequences: bool,
    /// Semitones by which the notes of the sequences move.
    #[arg(
        long,
        requires = "sequences",
        default_value_t = 0,
        allow_negative_numbers = true,
        value_parser = clap::value_parser!(i8).range(-48..=48)
    )]
    transpose: i8,
    #[arg(long)]
    exciter: Option<Exciter>,
    #[arg(long)]
    resonator: Option<Resonator>,
    #[arg(long, default_value_t = 0.7)]
    colour: f32,
    /// Defaults to 0 for a saw and 1 for the others.
    #[arg(long)]
    shape: Option<f32>,
    #[arg(long, default_value_t = 0.1)]
    contour: f32,
    #[arg(long, default_value_t = 0.0)]
    structure: f32,
    #[arg(long, default_value_t = 0.6)]
    brightness: f32,
    #[arg(long, default_value_t = 0.35)]
    damping: f32,
    /// A route as `source:destination:amount`, such as `lfo:pitch:0.2`; may
    /// be repeated. Names are those of the panel without spaces.
    #[arg(long, value_parser = route)]
    route: Vec<ModSlot>,
    /// Any parameter by its key, such as `saw_scrape=0.5` or `filter_mode=band`;
    /// may be repeated. It goes over the options above.
    #[arg(long, value_parser = setting)]
    set: Vec<(ParamId, f32)>,
    /// A parameter, by its key, that goes over its range while the phrase plays
    /// twice.
    #[arg(long, value_parser = parameter)]
    sweep: Option<ParamId>,
    /// LFO rate from 0 to 1 (0.05 to 30 Hz).
    #[arg(long, default_value_t = 0.7)]
    lfo_rate: f32,
    /// Mod wheel, 0 to 1.
    #[arg(long, default_value_t = 0.0)]
    mod_wheel: f32,
    /// Aftertouch, 0 to 1.
    #[arg(long, default_value_t = 0.0)]
    aftertouch: f32,
}

#[derive(Clone, Copy, ValueEnum)]
enum Exciter {
    Saw,
    Noise,
    Mallet,
    Fm,
    Wavetable,
    Additive,
}

#[derive(Clone, Copy, ValueEnum)]
enum Resonator {
    Dry,
    String,
    Modal,
    Filter,
    Comb,
    Tube,
}

fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse();
    fs::create_dir_all(&args.out)?;

    if args.factory {
        return render_factory(&args);
    }
    if args.sequences {
        return render_sequences(&args);
    }
    if args.exciter.is_some()
        || args.resonator.is_some()
        || args.sweep.is_some()
        || !(args.route.is_empty() && args.set.is_empty())
    {
        if args.route.len() > MOD_SLOTS {
            return Err(format!("at most {MOD_SLOTS} routes").into());
        }
        let mut modulation = [ModSlot::default(); MOD_SLOTS];
        modulation[..args.route.len()].copy_from_slice(&args.route);
        let mut patch = Patch {
            lfo: LfoPatch {
                rate: args.lfo_rate,
                ..LfoPatch::default()
            },
            modulation,
            exciter: ExciterPatch {
                engine: match args.exciter.unwrap_or(Exciter::Noise) {
                    Exciter::Saw => ExciterEngine::Saw,
                    Exciter::Noise => ExciterEngine::Noise,
                    Exciter::Mallet => ExciterEngine::Mallet,
                    Exciter::Fm => ExciterEngine::Fm,
                    Exciter::Wavetable => ExciterEngine::Wavetable,
                    Exciter::Additive => ExciterEngine::Additive,
                },
                colour: args.colour,
                shape: args.shape.unwrap_or(match args.exciter {
                    Some(Exciter::Saw) => 0.0,
                    _ => 1.0,
                }),
                contour: args.contour,
                ..ExciterPatch::default()
            },
            resonator: ResonatorPatch {
                engine: match args.resonator.unwrap_or(Resonator::String) {
                    Resonator::Dry => ResonatorEngine::Dry,
                    Resonator::String => ResonatorEngine::String,
                    Resonator::Modal => ResonatorEngine::Modal,
                    Resonator::Filter => ResonatorEngine::Filter,
                    Resonator::Comb => ResonatorEngine::Comb,
                    Resonator::Tube => ResonatorEngine::Tube,
                },
                structure: args.structure,
                brightness: args.brightness,
                damping: args.damping,
                ..ResonatorPatch::default()
            },
            ..Patch::default()
        };
        for &(id, value) in &args.set {
            patch.set_param(id, value);
        }
        let sweep = args.sweep.map(Sweep::Param);
        return write(&args, "custom", &[(String::from("custom"), patch, sweep)]);
    }

    for (name, sections) in demos() {
        write(&args, name, &sections)?;
    }
    report_cost();
    Ok(())
}

/// A name, a sound, and what moves from one end of its range to the other.
type Section = (String, Patch, Option<Sweep>);

#[derive(Clone, Copy)]
enum Sweep {
    Param(ParamId),
    ModWheel,
    Aftertouch,
    /// Nothing moves: held chords are played instead of the phrase, for the
    /// arpeggiator.
    Chords,
}

/// Each held for [`CHORD_SECONDS`].
const CHORDS: [[u8; 3]; 4] = [[48, 55, 63], [44, 51, 60], [51, 58, 67], [46, 53, 62]];
const CHORD_SECONDS: f32 = 2.0;
/// The longest that echoes and reverb are waited for after a section.
const MOST_TAIL_SECONDS: f32 = 8.0;

fn parameter(key: &str) -> Result<ParamId, String> {
    PARAMS
        .from_key(key)
        .and_then(|spec| ParamId::from_index(spec.index))
        .ok_or_else(|| format!("no parameter {key:?}"))
}

fn setting(text: &str) -> Result<(ParamId, f32), String> {
    let (key, value) = text.split_once('=').ok_or("a setting is key=value")?;
    let id = parameter(key)?;
    let named = match id.spec().kind {
        ParamKind::Choice { count, label } => {
            (0..count).find(|choice| label(*choice).eq_ignore_ascii_case(value))
        }
        _ => None,
    };
    let value = match named {
        Some(choice) => choice as f32,
        None => value.parse().map_err(|_| format!("no value {value:?}"))?,
    };
    Ok((id, value))
}

fn route(text: &str) -> Result<ModSlot, String> {
    let plain = |name: &str| name.replace([' ', '_', '-'], "").to_lowercase();
    let mut parts = text.split(':');
    let (Some(source), Some(destination), Some(amount), None) =
        (parts.next(), parts.next(), parts.next(), parts.next())
    else {
        return Err("a route is source:destination:amount".into());
    };
    let source = ModSource::ALL
        .into_iter()
        .find(|found| plain(found.name()) == plain(source))
        .ok_or_else(|| format!("no source {source:?}"))?;
    let destination = ModDestination::ALL
        .into_iter()
        .find(|found| plain(found.name()) == plain(destination))
        .ok_or_else(|| format!("no destination {destination:?}"))?;
    let amount = amount
        .parse()
        .map_err(|_| format!("no amount {amount:?}"))?;
    Ok(ModSlot {
        enabled: true,
        source,
        destination,
        amount,
    })
}

fn demos() -> Vec<(&'static str, Vec<Section>)> {
    use ExciterEngine::{Additive, Fm, Mallet, Noise, Saw, Wavetable};
    use ResonatorEngine::{Comb, Dry, Filter, Modal, String as Str, Tube};

    let patch =
        |exciter, resonator, [colour, shape, contour, structure, brightness, damping]: [f32; 6]| {
            Patch {
                exciter: ExciterPatch {
                    engine: exciter,
                    colour,
                    shape,
                    contour,
                    level: 1.0,
                    ..ExciterPatch::default()
                },
                resonator: ResonatorPatch {
                    engine: resonator,
                    structure,
                    brightness,
                    damping,
                    level: 1.0,
                    ..ResonatorPatch::default()
                },
                ..Patch::default()
            }
        };
    let section = |label: &str, patch| (label.to_string(), patch, None);
    let sweep = |label: &str, patch, id| (label.to_string(), patch, Some(Sweep::Param(id)));
    let played = |label: &str, patch, sweep| (label.to_string(), patch, sweep);
    // The routes, the LFO's wave and rate, and the envelope's attack and decay.
    let modulated = |mut patch: Patch,
                     routes: &[(ModSource, ModDestination, f32)],
                     (wave, rate): (LfoWaveform, f32),
                     (attack, decay): (f32, f32)| {
        for (slot, &(source, destination, amount)) in patch.modulation.iter_mut().zip(routes) {
            *slot = ModSlot {
                enabled: true,
                source,
                destination,
                amount,
            };
        }
        patch.lfo = LfoPatch {
            rate,
            wave,
            ..patch.lfo
        };
        patch.envelope = ModEnvelopePatch {
            attack,
            decay,
            ..patch.envelope
        };
        patch
    };

    // Mode, octaves, repeats and step.
    let arpeggiated = |mut patch: Patch, mode, range, repeats, divide| {
        patch.arp = ArpPatch {
            enabled: true,
            mode,
            range,
            repeats,
            ..ArpPatch::default()
        };
        patch.clock.divide = divide;
        patch
    };
    // Mix, time, sync, feedback and tone.
    let delayed = |mut patch: Patch, mix, time, sync, feedback, tone| {
        patch.delay = DelayPatch {
            mix,
            time,
            sync,
            feedback,
            tone,
        };
        patch
    };
    let reverberated = |mut patch: Patch, mix, decay, tone| {
        patch.reverb = ReverbPatch { mix, decay, tone };
        patch
    };
    // The routes, the LFO's wave and its length in steps. It runs on under the
    // notes, so that a cycle may span several.
    let synced = |patch: Patch, routes: &[(ModSource, ModDestination, f32)], wave, length| {
        let mut patch = modulated(patch, routes, (wave, 0.7), (0.0, 0.6));
        patch.lfo.key_sync = false;
        patch.lfo.clock_sync = true;
        patch.lfo.sync_division = length;
        patch
    };
    let pluck = patch(Noise, Str, [0.75, 1.0, 0.1, 0.0, 0.6, 0.3]);
    let bell = patch(Mallet, Modal, [0.6, 1.0, 0.1, 0.333, 0.6, 0.35]);

    vec![
        (
            "0-exciters-alone",
            vec![
                section("saw", patch(Saw, Dry, [0.7, 0.0, 0.8, 0.0, 0.0, 0.0])),
                section("noise", patch(Noise, Dry, [0.8, 1.0, 0.3, 0.0, 0.0, 0.0])),
            ],
        ),
        (
            "1-noise-string",
            vec![
                section("pluck", patch(Noise, Str, [0.75, 1.0, 0.1, 0.0, 0.6, 0.3])),
                section(
                    "muted pluck",
                    patch(Noise, Str, [0.5, 1.0, 0.1, 0.0, 0.4, 0.75]),
                ),
                section(
                    "stiff, piano-like",
                    patch(Noise, Str, [0.7, 1.0, 0.15, 0.7, 0.7, 0.25]),
                ),
                section(
                    "blown",
                    patch(Noise, Str, [0.55, 1.0, 0.85, 0.0, 0.55, 0.35]),
                ),
            ],
        ),
        (
            "2-saw-string",
            vec![
                section("pluck", patch(Saw, Str, [0.7, 0.0, 0.2, 0.0, 0.55, 0.3])),
                section("bowed", patch(Saw, Str, [0.5, 0.0, 0.9, 0.0, 0.6, 0.3])),
                section(
                    "bowed, stiff",
                    patch(Saw, Str, [0.6, 0.3, 0.9, 0.5, 0.7, 0.2]),
                ),
            ],
        ),
        (
            "3-noise-modal",
            vec![
                section(
                    "mallet on bar",
                    patch(Noise, Modal, [0.6, 1.0, 0.1, 0.333, 0.5, 0.3]),
                ),
                section(
                    "drum skin",
                    patch(Noise, Modal, [0.55, 1.0, 0.15, 0.667, 0.5, 0.55]),
                ),
                section(
                    "metal plate",
                    patch(Noise, Modal, [0.9, 1.0, 0.1, 1.0, 0.9, 0.2]),
                ),
                section(
                    "breath on glass",
                    patch(Noise, Modal, [0.6, 0.7, 0.9, 0.333, 0.6, 0.25]),
                ),
                section(
                    "dust on plate",
                    patch(Noise, Modal, [0.8, 0.1, 0.95, 1.0, 0.7, 0.3]),
                ),
            ],
        ),
        (
            "4-saw-modal",
            vec![
                section(
                    "struck string",
                    patch(Saw, Modal, [0.7, 0.0, 0.15, 0.0, 0.6, 0.3]),
                ),
                section(
                    "struck bar",
                    patch(Saw, Modal, [0.7, 0.0, 0.15, 0.333, 0.7, 0.3]),
                ),
                section(
                    "bowed plate",
                    patch(Saw, Modal, [0.7, 0.0, 0.9, 1.0, 0.7, 0.25]),
                ),
            ],
        ),
        (
            "5-macro-sweeps",
            vec![
                sweep(
                    "modal structure: string to plate",
                    patch(Noise, Modal, [0.7, 1.0, 0.1, 0.0, 0.7, 0.3]),
                    ParamId::ResonatorStructure,
                ),
                sweep(
                    "string brightness",
                    patch(Noise, Str, [0.8, 1.0, 0.1, 0.0, 0.0, 0.3]),
                    ParamId::ResonatorBrightness,
                ),
                sweep(
                    "string contour: pluck to bow",
                    patch(Saw, Str, [0.6, 0.0, 0.0, 0.0, 0.6, 0.3]),
                    ParamId::ExciterContour,
                ),
                sweep(
                    "string damping",
                    patch(Noise, Str, [0.7, 1.0, 0.1, 0.0, 0.6, 0.0]),
                    ParamId::ResonatorDamping,
                ),
            ],
        ),
        (
            "6-mallet",
            vec![
                section(
                    "soft mallet on bar",
                    patch(Mallet, Modal, [0.35, 1.0, 0.1, 0.333, 0.6, 0.3]),
                ),
                section(
                    "hard mallet on bar",
                    patch(Mallet, Modal, [0.95, 1.0, 0.1, 0.333, 0.6, 0.3]),
                ),
                section(
                    "hammered string",
                    patch(Mallet, Str, [0.7, 1.0, 0.1, 0.5, 0.7, 0.25]),
                ),
                section(
                    "bouncing on a skin",
                    patch(Mallet, Modal, [0.6, 1.0, 0.45, 0.667, 0.5, 0.5]),
                ),
                section(
                    "rolled plate",
                    patch(Mallet, Modal, [0.6, 1.0, 0.85, 1.0, 0.6, 0.25]),
                ),
                section(
                    "rough stick on glass",
                    patch(Mallet, Modal, [0.8, 0.0, 0.1, 0.333, 0.7, 0.3]),
                ),
                sweep(
                    "mallet hardness",
                    patch(Mallet, Modal, [0.0, 1.0, 0.1, 0.333, 0.7, 0.3]),
                    ParamId::ExciterColour,
                ),
                sweep(
                    "one blow to a roll",
                    patch(Mallet, Str, [0.6, 1.0, 0.0, 0.0, 0.6, 0.35]),
                    ParamId::ExciterContour,
                ),
            ],
        ),
        (
            "7-fm",
            vec![
                section("fm alone", patch(Fm, Dry, [0.6, 1.0, 0.8, 0.0, 0.0, 0.0])),
                section(
                    "plucked string",
                    patch(Fm, Str, [0.6, 1.0, 0.15, 0.0, 0.6, 0.3]),
                ),
                section(
                    "bowed string",
                    patch(Fm, Str, [0.5, 0.75, 0.9, 0.0, 0.6, 0.3]),
                ),
                section(
                    "struck bell",
                    patch(Fm, Modal, [0.7, 0.0, 0.15, 1.0, 0.8, 0.2]),
                ),
                section(
                    "hit bar",
                    patch(Fm, Modal, [0.6, 0.25, 0.15, 0.333, 0.6, 0.3]),
                ),
                sweep(
                    "index",
                    patch(Fm, Str, [0.0, 1.0, 0.9, 0.0, 0.7, 0.3]),
                    ParamId::ExciterColour,
                ),
                sweep(
                    "ratio",
                    patch(Fm, Dry, [0.6, 0.0, 0.9, 0.0, 0.0, 0.0]),
                    ParamId::ExciterShape,
                ),
            ],
        ),
        (
            "8-wavetable",
            vec![
                sweep(
                    "waves alone",
                    patch(Wavetable, Dry, [0.6, 0.0, 0.9, 0.0, 0.0, 0.0]),
                    ParamId::ExciterShape,
                ),
                sweep(
                    "waves bowing a string",
                    patch(Wavetable, Str, [0.6, 0.0, 0.9, 0.0, 0.6, 0.3]),
                    ParamId::ExciterShape,
                ),
                section(
                    "plucked vowel",
                    patch(Wavetable, Str, [0.7, 0.29, 0.15, 0.0, 0.6, 0.3]),
                ),
                section(
                    "glass on a bar",
                    patch(Wavetable, Modal, [0.7, 0.0, 0.15, 0.333, 0.7, 0.3]),
                ),
                section(
                    "bowed organ plate",
                    patch(Wavetable, Modal, [0.5, 0.57, 0.9, 1.0, 0.6, 0.3]),
                ),
            ],
        ),
        (
            "9-additive",
            vec![
                section(
                    "harmonic alone",
                    patch(Additive, Dry, [0.6, 1.0, 0.8, 0.0, 0.0, 0.0]),
                ),
                sweep(
                    "stretch alone",
                    patch(Additive, Dry, [0.6, 0.0, 0.9, 0.0, 0.0, 0.0]),
                    ParamId::ExciterShape,
                ),
                sweep(
                    "colour",
                    patch(Additive, Str, [0.0, 1.0, 0.9, 0.0, 0.7, 0.3]),
                    ParamId::ExciterColour,
                ),
                section(
                    "plucked string",
                    patch(Additive, Str, [0.7, 1.0, 0.15, 0.0, 0.6, 0.3]),
                ),
                section(
                    "stretched bell",
                    patch(Additive, Modal, [0.7, 0.2, 0.15, 1.0, 0.8, 0.2]),
                ),
                section(
                    "stretched into a string",
                    patch(Additive, Str, [0.7, 0.4, 0.8, 0.3, 0.7, 0.3]),
                ),
            ],
        ),
        (
            "10-filter",
            vec![
                section(
                    "struck, two resonances",
                    patch(Noise, Filter, [0.7, 1.0, 0.1, 0.4, 0.8, 0.35]),
                ),
                section(
                    "acid saw",
                    patch(Saw, Filter, [0.8, 0.0, 0.8, 0.35, 0.8, 0.3]),
                ),
                section(
                    "mallet on a filter",
                    patch(Mallet, Filter, [0.6, 1.0, 0.1, 0.3, 0.7, 0.4]),
                ),
                section(
                    "breath",
                    patch(Noise, Filter, [0.7, 1.0, 0.9, 0.5, 0.7, 0.3]),
                ),
                sweep(
                    "structure: second resonance over the harmonics",
                    patch(Saw, Filter, [0.8, 0.0, 0.9, 0.0, 0.9, 0.3]),
                    ParamId::ResonatorStructure,
                ),
                sweep(
                    "brightness",
                    patch(Saw, Filter, [0.8, 0.0, 0.9, 0.5, 0.0, 0.5]),
                    ParamId::ResonatorBrightness,
                ),
                sweep(
                    "damping: from a whistle to a plain lowpass",
                    patch(Wavetable, Filter, [0.7, 0.3, 0.9, 0.4, 0.8, 0.0]),
                    ParamId::ResonatorDamping,
                ),
            ],
        ),
        (
            "11-comb",
            vec![
                section("pluck", patch(Noise, Comb, [0.75, 1.0, 0.1, 0.0, 0.6, 0.3])),
                section(
                    "beating pair",
                    patch(Saw, Comb, [0.7, 0.0, 0.2, 0.25, 0.7, 0.2]),
                ),
                section(
                    "struck fifth",
                    patch(Mallet, Comb, [0.7, 1.0, 0.1, 0.75, 0.7, 0.3]),
                ),
                section(
                    "bowed octave",
                    patch(Saw, Comb, [0.6, 0.0, 0.9, 1.0, 0.7, 0.3]),
                ),
                section(
                    "blown minor third",
                    patch(Noise, Comb, [0.6, 1.0, 0.9, 0.5, 0.6, 0.3]),
                ),
                sweep(
                    "structure: unison to octave",
                    patch(Noise, Comb, [0.7, 1.0, 0.15, 0.0, 0.7, 0.25]),
                    ParamId::ResonatorStructure,
                ),
                sweep(
                    "damping",
                    patch(Fm, Comb, [0.5, 1.0, 0.2, 0.25, 0.7, 0.0]),
                    ParamId::ResonatorDamping,
                ),
            ],
        ),
        (
            "12-tube",
            vec![
                section("puff", patch(Noise, Tube, [0.7, 1.0, 0.1, 0.5, 0.6, 0.35])),
                section(
                    "blown, widening bore",
                    patch(Noise, Tube, [0.6, 1.0, 1.0, 0.0, 0.7, 0.3]),
                ),
                section(
                    "blown, straight bore",
                    patch(Noise, Tube, [0.6, 1.0, 1.0, 0.5, 0.7, 0.3]),
                ),
                section(
                    "blown, narrowing bore",
                    patch(Noise, Tube, [0.6, 1.0, 1.0, 1.0, 0.7, 0.3]),
                ),
                section(
                    "slapped",
                    patch(Mallet, Tube, [0.7, 1.0, 0.1, 0.5, 0.7, 0.5]),
                ),
                section(
                    "held saw",
                    patch(Saw, Tube, [0.6, 0.0, 0.9, 0.5, 0.7, 0.35]),
                ),
                sweep(
                    "structure: widening to narrowing",
                    patch(Wavetable, Tube, [0.7, 1.0, 0.2, 0.0, 0.7, 0.3]),
                    ParamId::ResonatorStructure,
                ),
                sweep(
                    "damping: from a tone to breath",
                    patch(Noise, Tube, [0.6, 1.0, 1.0, 0.0, 0.7, 0.0]),
                    ParamId::ResonatorDamping,
                ),
            ],
        ),
        ("13-modulation", {
            use ModDestination::{
                ExciterColour, ExciterContour, ExciterShape, Level, Pitch, ResonatorBrightness,
                ResonatorDamping, ResonatorStructure,
            };
            use ModSource::{Aftertouch, Envelope, Lfo, ModWheel};
            let calm = (LfoWaveform::Triangle, 0.72);
            let times = (0.0, 0.6);
            vec![
                section(
                    "vibrato",
                    modulated(
                        patch(Saw, Str, [0.5, 0.0, 0.9, 0.0, 0.6, 0.3]),
                        &[(Lfo, Pitch, 0.22)],
                        calm,
                        times,
                    ),
                ),
                section(
                    "envelope drops the pitch of a drum",
                    modulated(
                        patch(Mallet, Modal, [0.6, 1.0, 0.1, 0.667, 0.5, 0.5]),
                        &[(Envelope, Pitch, 0.75)],
                        calm,
                        (0.0, 0.45),
                    ),
                ),
                section(
                    "envelope closes colour and contour",
                    modulated(
                        patch(Fm, Str, [0.3, 1.0, 0.6, 0.0, 0.6, 0.3]),
                        &[
                            (Envelope, ExciterColour, 0.6),
                            (Envelope, ExciterShape, -0.4),
                        ],
                        calm,
                        (0.0, 0.7),
                    ),
                ),
                section(
                    "envelope swells the level",
                    modulated(
                        patch(Additive, Comb, [0.6, 1.0, 0.9, 0.25, 0.6, 0.3]),
                        &[(Envelope, Level, 1.0), (Envelope, ResonatorBrightness, 0.3)],
                        calm,
                        (0.65, 0.6),
                    ),
                ),
                section(
                    "LFO turns a plate over",
                    modulated(
                        patch(Noise, Modal, [0.6, 0.7, 0.9, 0.7, 0.6, 0.3]),
                        &[(Lfo, ResonatorStructure, 0.3)],
                        (LfoWaveform::Triangle, 0.45),
                        times,
                    ),
                ),
                section(
                    "random colour and damping",
                    modulated(
                        patch(Wavetable, Str, [0.5, 0.3, 0.9, 0.0, 0.6, 0.4]),
                        &[(Lfo, ExciterColour, 0.4), (Lfo, ResonatorDamping, 0.3)],
                        (LfoWaveform::SampleAndHold, 0.82),
                        times,
                    ),
                ),
                section(
                    "square tremolo",
                    modulated(
                        patch(Saw, Filter, [0.7, 0.0, 0.9, 0.35, 0.7, 0.3]),
                        &[(Lfo, Level, -0.8)],
                        (LfoWaveform::Square, 0.72),
                        times,
                    ),
                ),
                played(
                    "wheel opens brightness, colour and contour",
                    modulated(
                        patch(Saw, Str, [0.2, 0.0, 0.2, 0.0, 0.2, 0.3]),
                        &[
                            (ModWheel, ExciterColour, 0.6),
                            (ModWheel, ResonatorBrightness, 0.7),
                            (ModWheel, ExciterContour, 0.7),
                        ],
                        calm,
                        times,
                    ),
                    Some(Sweep::ModWheel),
                ),
                played(
                    "aftertouch blows a tube",
                    modulated(
                        patch(Noise, Tube, [0.3, 1.0, 1.0, 0.5, 0.4, 0.55]),
                        &[
                            (Aftertouch, ResonatorDamping, -0.4),
                            (Aftertouch, ResonatorBrightness, 0.4),
                            (Aftertouch, ExciterColour, 0.3),
                        ],
                        calm,
                        times,
                    ),
                    Some(Sweep::Aftertouch),
                ),
            ]
        }),
        ("14-arpeggio", {
            use ArpMode::{Assign, Random, Up, UpDown};
            use ClockDivision::{Eighth, EighthTriplet, Sixteenth};
            let chords = |label: &str, patch| played(label, patch, Some(Sweep::Chords));
            vec![
                chords(
                    "up over two octaves, plucked string, eighths",
                    arpeggiated(pluck, Up, 2, 1, Eighth),
                ),
                chords(
                    "up-down sixteenths, saw into the filter, dotted delay",
                    delayed(
                        arpeggiated(
                            patch(Saw, Filter, [0.6, 0.0, 0.2, 0.35, 0.6, 0.5]),
                            UpDown,
                            2,
                            1,
                            Sixteenth,
                        ),
                        0.4,
                        0.0,
                        DelaySync::EighthDotted,
                        0.45,
                        0.55,
                    ),
                ),
                chords(
                    "random bells, three octaves, reverb",
                    reverberated(arpeggiated(bell, Random, 3, 1, Eighth), 0.6, 0.55, 0.55),
                ),
                chords(
                    "as pressed, each twice, triplets, delay and reverb",
                    reverberated(
                        delayed(
                            arpeggiated(
                                patch(Fm, Str, [0.45, 1.0, 0.15, 0.0, 0.6, 0.4]),
                                Assign,
                                1,
                                2,
                                EighthTriplet,
                            ),
                            0.3,
                            0.0,
                            DelaySync::Quarter,
                            0.4,
                            0.5,
                        ),
                        0.3,
                        0.4,
                        0.5,
                    ),
                ),
            ]
        }),
        ("15-delay-reverb", {
            let off = DelaySync::Off;
            vec![
                section("dry", pluck),
                section("delay 320 ms", delayed(pluck, 0.5, 0.6, off, 0.4, 0.6)),
                section(
                    "short, dark echoes that build",
                    delayed(pluck, 0.6, 0.4, off, 0.8, 0.2),
                ),
                section(
                    "synced quarter triplets",
                    delayed(bell, 0.5, 0.0, DelaySync::HalfTriplet, 0.5, 0.7),
                ),
                section("small room", reverberated(pluck, 0.4, 0.15, 0.7)),
                section("hall", reverberated(bell, 0.6, 0.6, 0.55)),
                section("long and dark", reverberated(pluck, 0.8, 0.85, 0.25)),
                section(
                    "delay into reverb",
                    reverberated(delayed(bell, 0.4, 0.55, off, 0.5, 0.5), 0.5, 0.55, 0.5),
                ),
            ]
        }),
        ("16-lfo-sync", {
            use ClockDivision::{Eighth, Sixteenth};
            let chords = |label: &str, patch| played(label, patch, Some(Sweep::Chords));
            let run = arpeggiated(
                patch(Saw, Filter, [0.6, 0.0, 0.3, 0.2, 0.7, 0.4]),
                ArpMode::Up,
                2,
                1,
                Sixteenth,
            );
            let held = patch(Wavetable, Comb, [0.6, 0.6, 1.0, 0.25, 0.6, 0.5]);
            vec![
                chords(
                    "sixteenths, a triangle over a bar on Structure",
                    synced(
                        run,
                        &[(ModSource::Lfo, ModDestination::ResonatorStructure, 0.4)],
                        LfoWaveform::Triangle,
                        LfoSyncDivision::Steps16,
                    ),
                ),
                chords(
                    "the same with a new random value every step",
                    synced(
                        run,
                        &[(ModSource::Lfo, ModDestination::ResonatorStructure, 0.4)],
                        LfoWaveform::SampleAndHold,
                        LfoSyncDivision::Step1,
                    ),
                ),
                chords(
                    "held notes gated in eighths, dotted delay",
                    delayed(
                        synced(
                            arpeggiated(held, ArpMode::Assign, 1, 1, Eighth),
                            &[(ModSource::Lfo, ModDestination::Level, 1.0)],
                            LfoWaveform::Square,
                            LfoSyncDivision::Step1,
                        ),
                        0.35,
                        0.0,
                        DelaySync::EighthDotted,
                        0.4,
                        0.5,
                    ),
                ),
            ]
        }),
        ("17-engine-settings", {
            let with = |mut patch: Patch, settings: &[(ParamId, f32)]| {
                for &(id, value) in settings {
                    patch.set_param(id, value);
                }
                patch
            };
            let bowed = patch(Saw, Str, [0.6, 0.0, 0.9, 0.0, 0.6, 0.3]);
            let saw = patch(Saw, Filter, [0.8, 0.0, 0.9, 0.3, 0.8, 0.4]);
            let blown = patch(Noise, Tube, [0.6, 1.0, 1.0, 0.0, 0.7, 0.3]);
            let wave = patch(Wavetable, Dry, [0.6, 0.0, 0.9, 0.0, 0.0, 0.0]);
            let additive = patch(Additive, Str, [0.7, 1.0, 0.9, 0.0, 0.7, 0.3]);
            vec![
                sweep("bow noise", bowed, ParamId::SawScrape),
                sweep("saw width", saw, ParamId::SawWidth),
                sweep(
                    "noise density",
                    patch(Noise, Modal, [0.7, 1.0, 0.9, 0.333, 0.6, 0.3]),
                    ParamId::NoiseDensity,
                ),
                sweep("mallet weight", bell, ParamId::MalletWeight),
                sweep(
                    "FM fine",
                    patch(Fm, Str, [0.5, 1.0, 0.9, 0.0, 0.7, 0.3]),
                    ParamId::FmFine,
                ),
                sweep(
                    "FM feedback",
                    patch(Fm, Dry, [0.5, 1.0, 0.9, 0.0, 0.0, 0.0]),
                    ParamId::FmFeedback,
                ),
                sweep(
                    "wavetable bank Sweep, over Shape",
                    with(wave, &[(ParamId::WavetableBank, 1.0)]),
                    ParamId::ExciterShape,
                ),
                sweep(
                    "wavetable bank Sparse, over Shape",
                    with(wave, &[(ParamId::WavetableBank, 2.0)]),
                    ParamId::ExciterShape,
                ),
                sweep(
                    "wavetable detune",
                    with(wave, &[(ParamId::ExciterShape, 1.0)]),
                    ParamId::WavetableDetune,
                ),
                sweep("additive partials", additive, ParamId::AdditivePartials),
                sweep("additive odd/even", additive, ParamId::AdditiveOddEven),
                sweep("string strike", pluck, ParamId::StringStrike),
                sweep("string pickup", pluck, ParamId::StringPickup),
                sweep("modal strike", bell, ParamId::ModalStrike),
                sweep("modal pickup", bell, ParamId::ModalPickup),
                section("filter, low", saw),
                section("filter, band", with(saw, &[(ParamId::FilterMode, 1.0)])),
                section("filter, high", with(saw, &[(ParamId::FilterMode, 2.0)])),
                sweep("filter drive", saw, ParamId::FilterDrive),
                section(
                    "comb, negative",
                    with(
                        patch(Noise, Comb, [0.75, 1.0, 0.1, 0.0, 0.6, 0.3]),
                        &[(ParamId::CombPolarity, 1.0)],
                    ),
                ),
                sweep(
                    "comb tuning",
                    patch(Saw, Comb, [0.7, 0.0, 0.2, 0.75, 0.7, 0.3]),
                    ParamId::CombTuning,
                ),
                sweep("tube breath", blown, ParamId::TubeBreath),
                sweep("tube reed", blown, ParamId::TubeReed),
            ]
        }),
    ]
}

/// Plays the phrase once per section, or twice when a macro sweeps, into one
/// file, and prints where each section starts.
fn write(args: &Args, name: &str, sections: &[Section]) -> Result<(), Box<dyn Error>> {
    let mut samples = Vec::new();
    println!("{name}.wav");
    for (label, patch, sweep) in sections {
        let start = samples.len();
        render(args, &mut samples, *patch, *sweep);
        // Each section is levelled by itself, so their timbres compare.
        let section = &mut samples[start..];
        let peak = section.iter().fold(0.0_f32, |peak, s| peak.max(s.abs()));
        let gain = 0.7 / peak.max(1e-6);
        section.iter_mut().for_each(|s| *s *= gain);
        println!(
            "  {:>5.1} s  {label} (raw peak {peak:.2})",
            start as f32 / SAMPLE_RATE as f32
        );
    }
    write_wav(&args.out.join(format!("{name}.wav")), &samples)?;
    Ok(())
}

/// Each factory patch in a file of its own, not levelled, so that the patches
/// compare as they play. An arpeggio gets chords, the others the phrase.
fn render_factory(args: &Args) -> Result<(), Box<dyn Error>> {
    for factory in &FACTORY_PATCHES {
        let path = args
            .out
            .join("factory")
            .join(format!("{}.wav", factory.path));
        let mut samples = Vec::new();
        let chords = factory.patch.arp.enabled.then_some(Sweep::Chords);
        render(args, &mut samples, factory.patch, chords);
        fs::create_dir_all(path.parent().expect("under --out"))?;
        write_wav(&path, &samples)?;
        println!("{}", path.display());
    }
    Ok(())
}

/// Each factory patch playing its sequence for four bars. Those that keys start get
/// a chord held.
fn render_sequences(args: &Args) -> Result<(), Box<dyn Error>> {
    for factory in &FACTORY_PATCHES {
        let path = args
            .out
            .join("sequences")
            .join(format!("{}.wav", factory.path));
        let memory = vec![0.0; delay_memory_len(SAMPLE_RATE as f32)];
        let mut engine =
            Synth::<Vec<f32>, Box<PatternBank>>::with_patterns(SAMPLE_RATE as f32, memory)
                .map_err(|error| format!("delay memory: {error:?}"))?;
        engine.apply_patch(&factory.patch);
        let mut patterns = factory.program().patterns;
        for row in &mut patterns.selected_mut().rows {
            if let RowKind::Note { note, .. } = &mut row.settings.kind {
                *note = note.saturating_add_signed(args.transpose);
            }
        }
        engine.set_patterns(Some(Box::new(patterns)));
        let free = factory.sequence.run == RunMode::Free;
        if free {
            run(&mut engine, TransportCommand::Start);
        } else {
            for note in CHORDS[0] {
                engine.note_on(note, 0.9);
            }
        }
        let seconds = |time: f32| (time * SAMPLE_RATE as f32) as usize;
        let mut samples = vec![0.0; seconds(16.0 * 60.0 / factory.patch.clock.bpm)];
        engine.process_interleaved(&mut samples, 1);
        run(&mut engine, TransportCommand::Stop);
        for note in CHORDS[0] {
            engine.note_off(note);
        }
        let mut tail = 0;
        while engine.is_sounding() && tail < seconds(MOST_TAIL_SECONDS) {
            let mut block = vec![0.0; seconds(0.1)];
            engine.process_interleaved(&mut block, 1);
            tail += block.len();
            samples.extend_from_slice(&block);
        }
        fs::create_dir_all(path.parent().expect("under --out"))?;
        write_wav(&path, &samples)?;
        println!("{}", path.display());
    }
    Ok(())
}

fn run(engine: &mut Synth<Vec<f32>, Box<PatternBank>>, command: TransportCommand) {
    engine.handle_control(ControlMessage::RunSequencer {
        target: LayerTarget::Edit,
        command,
    });
}

fn render(args: &Args, samples: &mut Vec<f32>, patch: Patch, sweep: Option<Sweep>) {
    let seconds = |time: f32| (time * SAMPLE_RATE as f32) as usize;
    let repeats = match sweep {
        Some(Sweep::Chords) | None => 1,
        Some(_) => 2,
    };
    let total = repeats * PHRASE.iter().map(|n| seconds(n.2)).sum::<usize>();
    let mut engine = engine(&patch);
    engine.mod_wheel(args.mod_wheel);
    engine.pressure(args.aftertouch);
    let mut elapsed = 0;
    let mut play = |engine: &mut Synth<Vec<f32>>, mut frames: usize| {
        while frames > 0 {
            let position = elapsed as f32 / total as f32;
            match sweep {
                Some(Sweep::Param(id)) => {
                    let spec = id.spec();
                    engine.set_param(id, spec.min + position * (spec.max - spec.min));
                }
                Some(Sweep::ModWheel) => engine.mod_wheel(position),
                Some(Sweep::Aftertouch) => engine.pressure(position),
                Some(Sweep::Chords) | None => {}
            }
            let mut block = [0.0; CONTROL_PERIOD];
            let block = &mut block[..frames.min(CONTROL_PERIOD)];
            engine.process_interleaved(block, 1);
            samples.extend_from_slice(block);
            elapsed += block.len();
            frames -= block.len();
        }
    };

    if matches!(sweep, Some(Sweep::Chords)) {
        for chord in CHORDS {
            for note in chord {
                engine.note_on(note, 0.9);
            }
            play(&mut engine, seconds(CHORD_SECONDS));
            for note in chord {
                engine.note_off(note);
            }
        }
    } else {
        for &(note, held, length) in PHRASE.iter().cycle().take(repeats * PHRASE.len()) {
            engine.note_on(note, 0.9);
            play(&mut engine, seconds(held));
            engine.note_off(note);
            play(&mut engine, seconds(length) - seconds(held));
        }
    }
    // Let the last note ring out.
    play(&mut engine, seconds(0.8));
    // And the echoes and the reverb after it.
    if patch.delay.mix > 0.0 || patch.reverb.mix > 0.0 {
        let mut tail = 0;
        while engine.is_sounding() && tail < seconds(MOST_TAIL_SECONDS) {
            play(&mut engine, seconds(0.1));
            tail += seconds(0.1);
        }
    }
}

/// Host time per sample of each resonator, to compare them with each other. It says
/// nothing about cycles on the Daisy.
fn report_cost() {
    const FRAMES: usize = 2_000_000;
    for resonator in ResonatorEngine::ALL {
        let mut patch = Patch::default();
        patch.resonator.engine = resonator;
        patch.exciter.contour = 1.0;
        let mut engine = engine(&patch);
        engine.note_on(48, 1.0);
        let mut samples = vec![0.0; FRAMES];
        let start = Instant::now();
        engine.process_interleaved(&mut samples, 1);
        let nanos = start.elapsed().as_nanos() as f64 / FRAMES as f64;
        std::hint::black_box(samples);
        println!("host cost, noise into {resonator:?}: {nanos:.0} ns/sample");
    }
}

fn engine(patch: &Patch) -> Synth<Vec<f32>> {
    let sample_rate = SAMPLE_RATE as f32;
    let memory = vec![0.0; delay_memory_len(sample_rate)];
    let mut engine = Synth::new(sample_rate, memory).expect("the memory is long enough");
    engine.apply_patch(patch);
    engine
}

fn write_wav(path: &std::path::Path, samples: &[f32]) -> std::io::Result<()> {
    let data = samples.len() as u32 * 2;
    let mut bytes = Vec::with_capacity(44 + data as usize);
    bytes.extend(b"RIFF");
    bytes.extend((36 + data).to_le_bytes());
    bytes.extend(b"WAVEfmt ");
    bytes.extend(16_u32.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(1_u16.to_le_bytes());
    bytes.extend(SAMPLE_RATE.to_le_bytes());
    bytes.extend((SAMPLE_RATE * 2).to_le_bytes());
    bytes.extend(2_u16.to_le_bytes());
    bytes.extend(16_u16.to_le_bytes());
    bytes.extend(b"data");
    bytes.extend(data.to_le_bytes());
    for sample in samples {
        bytes.extend(((sample.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes());
    }
    fs::write(path, bytes)
}
