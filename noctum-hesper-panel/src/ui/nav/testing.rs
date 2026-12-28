//! The shell with Hesper in it, under the names the tests of this module use.

use core::ops::{Deref, DerefMut};

use noctum_panel::nav;

use crate::ui::{
    nav::{HesperUi, Instrument, OwnView, init_values},
    pattern::Playback,
};

pub(crate) struct Nav(nav::Nav<HesperUi>);

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(crate) enum ViewId {
    Patches,
    Layers,
    Parameters,
    Modulation,
    Sequencer,
    Settings,
}

impl Nav {
    pub(crate) fn new(instrument: Instrument) -> Self {
        Self(nav::Nav::new(HesperUi::new(instrument), init_values()))
    }

    pub(crate) fn view(&self) -> ViewId {
        match self.0.view() {
            nav::ViewId::Patches => ViewId::Patches,
            nav::ViewId::Parameters => ViewId::Parameters,
            nav::ViewId::Own(OwnView::Layers) => ViewId::Layers,
            nav::ViewId::Own(OwnView::Modulation) => ViewId::Modulation,
            nav::ViewId::Own(OwnView::Sequencer) => ViewId::Sequencer,
            // The settings, if the shell has them: another crate of the same build
            // may turn them on.
            #[allow(unreachable_patterns)]
            _ => ViewId::Settings,
        }
    }

    pub(crate) fn set_playback(&mut self, playback: Playback) -> bool {
        self.ui_mut().set_playback(playback)
    }

    pub(crate) fn set_master_volume(&mut self, gain: f32) -> bool {
        self.ui_mut().set_master_volume(gain)
    }

    pub(crate) fn set_midi_channel(&mut self, channel: Option<usize>) -> bool {
        self.ui_mut().set_midi_channel(channel)
    }
}

impl Deref for Nav {
    type Target = nav::Nav<HesperUi>;

    fn deref(&self) -> &Self::Target {
        &self.0
    }
}

impl DerefMut for Nav {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.0
    }
}
