//! The Settings page: the settings of the app, then those of the instrument.

use eframe::egui;

use noctum_desktop_core::{
    device::DevicePanel,
    host::{HostState, InstrumentInfo},
    settings::{
        AudioDevices, McpState, MidiPorts, MidiState, apply_button, audio_panel, general_panel,
        mcp_panel, midi_panel,
    },
};

use crate::{instrument::Instrument, mcp::McpServer, midi::MidiInputs};

/// Page height outside the lists, used until the first frame has been measured.
const ESTIMATED_PAGE_OVERHEAD: f32 = 560.0;
/// The lists stop shrinking here, and the page scrolls instead.
const MIN_LIST_HEIGHT: f32 = 64.0;
const PANEL_SPACING: f32 = 12.0;

/// Draws the page and does what it asks for, except for a new audio session:
/// that waits in [`HostState::restart_audio`].
pub fn show(
    ui: &mut egui::Ui,
    instrument: &mut Instrument,
    midi_inputs: &mut MidiInputs,
    mcp: &mut McpServer,
    device: &mut DevicePanel,
    host: &mut HostState,
) {
    let previous_midi = host.desktop.midi.clone();
    let connected_inputs = midi_inputs.connected(&previous_midi);
    let shown = Shown {
        midi: instrument.midi_state(),
        midi_ports: MidiPorts::query(connected_inputs),
        audio: AudioDevices::query(&host.desktop),
        mcp: mcp.state(&host.desktop.mcp),
        instrument_waits: instrument.audio_pending(),
    };
    let asked = page(ui, instrument.info(), host, &shown, |ui, list_height| {
        instrument.settings_tab(ui, list_height);
        if let Some(on_device) = instrument.device() {
            ui.add_space(PANEL_SPACING);
            let width = ui.available_width();
            device.show(ui, width, on_device, || instrument.device_program());
        }
    });

    if asked.connect_midi_output {
        instrument.connect_midi_output(host);
    }
    let changes = midi_inputs.follow(&host.desktop.midi, instrument.kind());
    instrument.midi_inputs_changed(&changes);
    instrument.follow_midi_settings(host, &previous_midi);
    if asked.apply_mcp {
        mcp.apply(&host.desktop.mcp, ui.ctx());
        host.desktop.save();
    }
}

/// What the page shows and does not change.
pub(crate) struct Shown {
    pub midi: MidiState,
    pub midi_ports: MidiPorts,
    pub audio: AudioDevices,
    pub mcp: McpState,
    /// A setting of the instrument needs a new audio session.
    pub instrument_waits: bool,
}

/// What has to be done after the page was drawn.
#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Asked {
    pub connect_midi_output: bool,
    pub apply_mcp: bool,
}

/// `own` draws the instrument's part, with lists of the height it gets.
pub(crate) fn page(
    ui: &mut egui::Ui,
    info: &InstrumentInfo,
    host: &mut HostState,
    shown: &Shown,
    own: impl FnOnce(&mut egui::Ui, f32),
) -> Asked {
    let overhead_id = egui::Id::new("settings_page_overhead");
    let measured_overhead = ui.data(|data| data.get_temp::<f32>(overhead_id));
    let list_heights = ListHeights::new(ui, measured_overhead);

    let scroll = egui::ScrollArea::vertical()
        .id_salt("settings_scroll")
        .show(ui, |ui| {
            let width = ui.available_width();
            let connect_midi_output = midi_panel(
                ui,
                width,
                &mut host.desktop.midi,
                info.folder,
                &shown.midi_ports,
                &shown.midi,
                list_heights.midi,
            );
            ui.add_space(PANEL_SPACING);

            audio_panel(
                ui,
                width,
                host,
                &shown.audio,
                shown.instrument_waits,
                list_heights.audio,
            );
            ui.add_space(PANEL_SPACING);

            let apply_mcp = mcp_panel(ui, width, &mut host.desktop.mcp, &shown.mcp);
            ui.add_space(PANEL_SPACING);

            general_panel(ui, width, &mut host.desktop);
            ui.add_space(PANEL_SPACING);

            instrument_heading(ui, info.name, shown.instrument_waits, host);
            own(ui, list_heights.instrument);
            Asked {
                connect_midi_output,
                apply_mcp,
            }
        });

    // Everything on the page except the lists, as laid out this frame. The next
    // frame sizes the lists to what is left of the window.
    let overhead = scroll.content_size.y - list_heights.total();
    if measured_overhead.is_none_or(|previous| (previous - overhead).abs() > 0.5) {
        ui.data_mut(|data| data.insert_temp(overhead_id, overhead));
        ui.ctx().request_repaint();
    }
    scroll.inner
}

/// List heights that make the panels fill the window.
struct ListHeights {
    midi: f32,
    audio: f32,
    /// Of the instrument, whose lists sit side by side.
    instrument: f32,
}

impl ListHeights {
    /// The audio panel lists the most devices, so it takes the largest share.
    const AUDIO_WEIGHT: f32 = 2.0;
    const WEIGHT_SUM: f32 = Self::AUDIO_WEIGHT + 2.0;

    /// `overhead` is the page height outside the lists measured on the previous
    /// frame; the first frame estimates it.
    fn new(ui: &egui::Ui, overhead: Option<f32>) -> Self {
        let overhead = overhead.unwrap_or(ESTIMATED_PAGE_OVERHEAD);
        Self::split(ui.available_height() - overhead)
    }

    /// The height the lists take on the page.
    fn total(&self) -> f32 {
        self.midi + self.audio + self.instrument
    }

    /// Shares the height left for lists out between the panels.
    fn split(lists_height: f32) -> Self {
        let unit = lists_height.max(0.0).floor() / Self::WEIGHT_SUM;
        let list = |weight: f32| (unit * weight).max(MIN_LIST_HEIGHT);
        Self {
            midi: list(1.0),
            audio: list(Self::AUDIO_WEIGHT),
            instrument: list(1.0),
        }
    }
}

/// Begins the part of the page that is the instrument's. While one of its settings
/// waits for a new session (`waiting`), it can be applied from here too.
fn instrument_heading(ui: &mut egui::Ui, name: &str, waiting: bool, host: &mut HostState) {
    ui.horizontal(|ui| {
        ui.label(egui::RichText::new(name).heading().strong());
        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
            if waiting {
                host.restart_audio |= apply_button(ui, true, host.audio.applying);
            }
        });
    });
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn window_height_is_shared_by_the_lists() {
        let lists = ListHeights::split(400.0);
        assert_eq!(
            (lists.midi, lists.audio, lists.instrument),
            (100.0, 200.0, 100.0)
        );

        let small = ListHeights::split(-30.0);
        assert_eq!(
            (small.midi, small.audio, small.instrument),
            (MIN_LIST_HEIGHT, MIN_LIST_HEIGHT, MIN_LIST_HEIGHT)
        );
    }
}
