//! A device's own settings and how it is doing, as the device panel shows and
//! changes them.

use std::{thread, time::Duration};

use eframe::egui;

use noctum_protocol::{
    format::{Settings, Status},
    link::{Client, Port, device::Setting, host::describe},
};

/// How long a device takes to make a change.
const CHANGE: Duration = Duration::from_millis(300);
const OUTPUTS: [&str; 2] = ["Its own", "USB"];
const OVERSAMPLING: [&str; 3] = ["Off", "x2", "x4"];

/// What was read from a device.
#[derive(Debug, PartialEq)]
pub struct Read {
    pub settings: Settings,
    pub status: Status,
}

/// Reads them, after making `change` if there is one.
pub fn read<P: Port>(client: &mut Client<P>, change: Option<&Setting>) -> Result<Read, String> {
    client.hello().map_err(describe)?;
    if let Some(change) = change {
        client.set(change).map_err(describe)?;
        thread::sleep(CHANGE);
    }
    Ok(Read {
        settings: client.settings().map_err(describe)?,
        status: client.status().map_err(describe)?,
    })
}

/// The settings as they can be changed, and the status below them. Returns what
/// was changed.
pub fn show(ui: &mut egui::Ui, read: &Read, name: &mut String) -> Option<Setting> {
    let settings = &read.settings;
    let mut change = None;
    egui::Grid::new("device-settings")
        .num_columns(2)
        .show(ui, |ui| {
            ui.label("Name");
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(name).char_limit(32));
                if ui.button("Rename").clicked() {
                    change = Some(Setting::Name(name.clone()));
                }
            });
            ui.end_row();

            ui.label("Device number");
            let mut number = settings.r#device;
            let field = ui.add(
                egui::DragValue::new(&mut number)
                    .range(0..=126)
                    .update_while_editing(false),
            );
            if field.changed() && !field.dragged() || field.drag_stopped() {
                change = Some(Setting::Device(number as u8));
            }
            ui.end_row();

            let channels: Vec<String> = std::iter::once("All".into())
                .chain((1..=16).map(|channel| channel.to_string()))
                .collect();
            let channel = choice(ui, "MIDI channel", settings.r#channel, &channels);
            if let Some(channel) = channel {
                change = Some(Setting::Channel(channel));
            }

            ui.label("Multi mode");
            let mut multi = settings.r#multi_mode;
            if ui
                .checkbox(&mut multi, "A channel for each layer")
                .changed()
            {
                change = Some(Setting::MultiMode(multi));
            }
            ui.end_row();

            if let Some(output) = choice(ui, "Audio output", settings.r#output, &OUTPUTS) {
                change = Some(Setting::Output(output));
            }
            let chosen = settings.r#oversampling;
            if let Some(choice) = choice(ui, "Filter oversampling", chosen, &OVERSAMPLING) {
                change = Some(Setting::Oversampling(choice));
            }
        });
    ui.label(describe_status(&read.status));
    change
}

/// A row with a list, and what was picked from it.
fn choice(ui: &mut egui::Ui, label: &str, chosen: u32, options: &[impl AsRef<str>]) -> Option<u8> {
    let mut picked = chosen as usize;
    ui.label(label);
    egui::ComboBox::from_id_salt(label)
        .selected_text(options.get(picked).map_or("?", |option| option.as_ref()))
        .show_ui(ui, |ui| {
            for (index, option) in options.iter().enumerate() {
                ui.selectable_value(&mut picked, index, option.as_ref());
            }
        });
    ui.end_row();
    (picked != chosen as usize).then_some(picked as u8)
}

fn describe_status(status: &Status) -> String {
    let program = match status.r#program {
        0 => "no stored program".into(),
        program => format!("bank {} program {program}", status.r#bank),
    };
    let mut said = format!(
        "Firmware {}: load {}%, {} voices, {} overruns, {program}.",
        status.r#firmware.as_str(),
        status.r#load,
        status.r#voices,
        status.r#overruns,
    );
    if !status.r#error.is_empty() {
        said += &format!(" Last error: {}.", status.r#error.as_str());
    }
    said
}
