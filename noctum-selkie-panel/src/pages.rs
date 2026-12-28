//! The parameter pages: what each value encoder changes when it is turned and
//! when it is pushed.

use noctum_panel::{
    nav::{
        page::{
            Control, Key, Knobs, Page, custom, knob, page, param, pick, special, switch, tab_names,
        },
        values::Values,
    },
    views::menu::PICKS,
    widgets::COLUMNS,
};
use noctum_selkie::{ExciterEngine, ModDestination, ParamId, ResonatorEngine};

use crate::{graph::Picture, knobs::Special};

const PAGE_COUNT: usize = 12;
/// Where shift and the fourth value encoder go.
pub(crate) const MISC_TAB: usize = PAGE_COUNT - 1;
const EXCITER_TAB: usize = 0;
const RESONATOR_TAB: usize = 1;

/// The list of models is drawn as the menu is, which does not scroll.
const _: () = assert!(ExciterEngine::ALL.len() <= PICKS && ResonatorEngine::ALL.len() <= PICKS);

pub(crate) const PAGES: [Page<Special, Picture>; PAGE_COUNT] = [
    Page {
        keys: model_keys(ParamId::ExciterEngine),
        picture: Some(Picture::Exciter),
        ..page(
            "EXCITER",
            0,
            [
                macro_knob(
                    "Colour",
                    ParamId::ExciterColour,
                    Some(ModDestination::ExciterColour),
                ),
                macro_knob(
                    "Shape",
                    ParamId::ExciterShape,
                    Some(ModDestination::ExciterShape),
                ),
                macro_knob(
                    "Contour",
                    ParamId::ExciterContour,
                    Some(ModDestination::ExciterContour),
                ),
                macro_knob("Level", ParamId::ExciterLevel, None),
            ],
        )
    },
    Page {
        keys: model_keys(ParamId::ResonatorEngine),
        picture: Some(Picture::Resonator),
        ..page(
            "RESONATOR",
            0,
            [
                macro_knob(
                    "Structure",
                    ParamId::ResonatorStructure,
                    Some(ModDestination::ResonatorStructure),
                ),
                macro_knob(
                    "Brightness",
                    ParamId::ResonatorBrightness,
                    Some(ModDestination::ResonatorBrightness),
                ),
                macro_knob(
                    "Damping",
                    ParamId::ResonatorDamping,
                    Some(ModDestination::ResonatorDamping),
                ),
                macro_knob(
                    "Level",
                    ParamId::ResonatorLevel,
                    Some(ModDestination::Level),
                ),
            ],
        )
    },
    Page {
        keys: [
            switch("Legato", ParamId::PlayLegato.index()),
            switch("Arp", ParamId::ArpEnabled.index()),
            None,
            None,
        ],
        ..page(
            "PLAY",
            0,
            [
                param("Glide", ParamId::PlayGlide.index()),
                param("Damper", ParamId::PlayDamper.index()),
                None,
                None,
            ],
        )
    },
    Page {
        picture: Some(Picture::Envelope),
        ..page(
            "ENV",
            1,
            [
                param("Attack", ParamId::EnvelopeAttack.index()),
                param("Decay", ParamId::EnvelopeDecay.index()),
                param("Sustain", ParamId::EnvelopeSustain.index()),
                param("Release", ParamId::EnvelopeRelease.index()),
            ],
        )
    },
    Page {
        keys: [
            switch("Retrig", ParamId::LfoRetrigger.index()),
            switch("Clk Sync", ParamId::LfoClockSync.index()),
            switch("On", ParamId::LfoEnabled.index()),
            None,
        ],
        picture: Some(Picture::Lfo),
        ..page(
            "LFO",
            1,
            [
                value("Wave", ParamId::LfoWave),
                special("Rate", Special::LfoRate),
                None,
                None,
            ],
        )
    },
    Page {
        picture: Some(Picture::Envelope2),
        ..page(
            "ENV 2",
            1,
            [
                param("Attack", ParamId::Envelope2Attack.index()),
                param("Decay", ParamId::Envelope2Decay.index()),
                param("Sustain", ParamId::Envelope2Sustain.index()),
                param("Release", ParamId::Envelope2Release.index()),
            ],
        )
    },
    Page {
        keys: [
            switch("Retrig", ParamId::Lfo2Retrigger.index()),
            switch("Clk Sync", ParamId::Lfo2ClockSync.index()),
            switch("On", ParamId::Lfo2Enabled.index()),
            None,
        ],
        picture: Some(Picture::Lfo2),
        ..page(
            "LFO 2",
            1,
            [
                value("Wave", ParamId::Lfo2Wave),
                special("Rate", Special::Lfo2Rate),
                None,
                None,
            ],
        )
    },
    Page {
        keys: [
            switch("On", ParamId::ArpEnabled.index()),
            switch("Hold", ParamId::ArpHold.index()),
            switch("Relatch", ParamId::ArpRelatch.index()),
            None,
        ],
        ..page(
            "ARP",
            2,
            [
                param("Mode", ParamId::ArpMode.index()),
                value("Range", ParamId::ArpRange),
                value("Repeats", ParamId::ArpRepeats),
                None,
            ],
        )
    },
    page(
        "CLOCK",
        2,
        [
            param("BPM", ParamId::Bpm.index()),
            param("Division", ParamId::ClockDivide.index()),
            special("Source", Special::ClockSource),
            None,
        ],
    ),
    Page {
        keys: [
            None,
            custom("Clk Sync", ParamId::DelaySync.index()),
            None,
            None,
        ],
        ..page(
            "DELAY",
            3,
            [
                param("Mix", ParamId::DelayMix.index()),
                special("Time", Special::DelayTime),
                param("Feedback", ParamId::DelayFeedback.index()),
                param("Tone", ParamId::DelayTone.index()),
            ],
        )
    },
    page(
        "REVERB",
        3,
        [
            param("Mix", ParamId::ReverbMix.index()),
            param("Decay", ParamId::ReverbDecay.index()),
            param("Tone", ParamId::ReverbTone.index()),
            None,
        ],
    ),
    page(
        "MISC",
        4,
        [
            special("MIDI Ch", Special::MidiChannel),
            special("Master", Special::MasterVolume),
            None,
            None,
        ],
    ),
];

pub(crate) const TABS: [&str; PAGE_COUNT] = tab_names(&PAGES);

const SAW: Knobs<Special> = [
    param("Scrape", ParamId::SawScrape.index()),
    param("Width", ParamId::SawWidth.index()),
    None,
    None,
];
const NOISE: Knobs<Special> = [
    param("Density", ParamId::NoiseDensity.index()),
    None,
    None,
    None,
];
const MALLET: Knobs<Special> = [
    param("Weight", ParamId::MalletWeight.index()),
    None,
    None,
    None,
];
const FM: Knobs<Special> = [
    param("Fine", ParamId::FmFine.index()),
    param("Feedback", ParamId::FmFeedback.index()),
    None,
    None,
];
const WAVETABLE: Knobs<Special> = [
    value("Bank", ParamId::WavetableBank),
    param("Detune", ParamId::WavetableDetune.index()),
    None,
    None,
];
const ADDITIVE: Knobs<Special> = [
    param("Partials", ParamId::AdditivePartials.index()),
    param("Odd/Even", ParamId::AdditiveOddEven.index()),
    None,
    None,
];
const STRING: Knobs<Special> = [
    param("Strike", ParamId::StringStrike.index()),
    param("Pickup", ParamId::StringPickup.index()),
    None,
    None,
];
const MODAL: Knobs<Special> = [
    param("Strike", ParamId::ModalStrike.index()),
    param("Pickup", ParamId::ModalPickup.index()),
    None,
    None,
];
const FILTER: Knobs<Special> = [
    value("Mode", ParamId::FilterMode),
    param("Drive", ParamId::FilterDrive.index()),
    None,
    None,
];
const COMB: Knobs<Special> = [
    value("Polarity", ParamId::CombPolarity),
    param("Tuning", ParamId::CombTuning.index()),
    None,
    None,
];
const TUBE: Knobs<Special> = [
    param("Breath", ParamId::TubeBreath.index()),
    param("Reed", ParamId::TubeReed.index()),
    None,
    None,
];

/// The knobs that More gives the page of `tab`: those of the model chosen.
pub(crate) fn settings_of_model(tab: usize, values: &Values) -> Option<&'static Knobs<Special>> {
    match tab {
        EXCITER_TAB => {
            let engine = *ExciterEngine::ALL.get(values.choice(ParamId::ExciterEngine))?;
            Some(match engine {
                ExciterEngine::Saw => &SAW,
                ExciterEngine::Noise => &NOISE,
                ExciterEngine::Mallet => &MALLET,
                ExciterEngine::Fm => &FM,
                ExciterEngine::Wavetable => &WAVETABLE,
                ExciterEngine::Additive => &ADDITIVE,
            })
        }
        RESONATOR_TAB => {
            let engine = *ResonatorEngine::ALL.get(values.choice(ParamId::ResonatorEngine))?;
            match engine {
                ResonatorEngine::Dry => None,
                ResonatorEngine::String => Some(&STRING),
                ResonatorEngine::Modal => Some(&MODAL),
                ResonatorEngine::Filter => Some(&FILTER),
                ResonatorEngine::Comb => Some(&COMB),
                ResonatorEngine::Tube => Some(&TUBE),
            }
        }
        _ => None,
    }
}

/// Model and More, under the first two encoders.
const fn model_keys(engine: ParamId) -> [Option<Key>; COLUMNS] {
    [
        pick("Model", engine.index()),
        Some(Key::More { label: "More" }),
        None,
        None,
    ]
}

const fn macro_knob(
    label: &'static str,
    id: ParamId,
    destination: Option<ModDestination>,
) -> Option<noctum_panel::nav::page::Knob<Special>> {
    knob(
        label,
        Control::Special(Special::Macro(id.index(), destination)),
    )
}

/// A choice alone and big.
const fn value(label: &'static str, id: ParamId) -> Option<noctum_panel::nav::page::Knob<Special>> {
    special(label, Special::Value(id.index()))
}

#[cfg(test)]
mod tests {
    use noctum_panel::nav::page::{Control, Key, Knobs};
    use noctum_selkie::ParamId;

    use crate::{
        knobs::Special,
        pages::{
            ADDITIVE, COMB, FILTER, FM, MALLET, MODAL, NOISE, PAGES, SAW, STRING, TUBE, WAVETABLE,
        },
    };

    #[test]
    fn every_parameter_can_be_reached() {
        let settings = [
            SAW, NOISE, MALLET, FM, WAVETABLE, ADDITIVE, STRING, MODAL, FILTER, COMB, TUBE,
        ];
        let knobs: [&Knobs<Special>; 23] = core::array::from_fn(|at| match PAGES.get(at) {
            Some(page) => &page.knobs,
            None => &settings[at - PAGES.len()],
        });
        for id in ParamId::ALL {
            let index = id.index();
            let turned = knobs
                .iter()
                .copied()
                .flatten()
                .flatten()
                .any(|knob| match knob.control {
                    Control::Param(param) => param == index,
                    Control::Special(Special::Macro(param, _) | Special::Value(param)) => {
                        param == index
                    }
                    Control::Special(Special::LfoRate) => {
                        matches!(id, ParamId::LfoRate | ParamId::LfoSyncDivision)
                    }
                    Control::Special(Special::Lfo2Rate) => {
                        matches!(id, ParamId::Lfo2Rate | ParamId::Lfo2SyncDivision)
                    }
                    Control::Special(Special::DelayTime) => {
                        matches!(id, ParamId::DelayTime | ParamId::DelaySync)
                    }
                    _ => false,
                });
            let pushed = PAGES.iter().flat_map(|page| page.keys).any(|key| {
                matches!(
                    key,
                    Some(Key::Switch { id, .. } | Key::Pick { id, .. } | Key::Custom { id, .. })
                        if id == index
                )
            });
            // The matrix has a view of its own.
            let routed = id.spec().group == "modulation";
            // This panel is the Daisy's, which has one voice: these do nothing there.
            let needs_voices = matches!(
                id,
                ParamId::PlayMode
                    | ParamId::UnisonVoices
                    | ParamId::UnisonDetune
                    | ParamId::VoiceSpread
            );
            assert!(turned || pushed || routed || needs_voices, "{id:?}");
        }
    }
}
