use eframe::egui;

use noctum_desktop_core::{
    computer_keyboard::{ComputerKeyboard, OCTAVES, VELOCITY_STEPS, velocity},
    widgets::segmented::{segment, segmented},
};

const OCTAVE_WIDTH: f32 = 34.0;
const VELOCITY_WIDTH: f32 = 56.0;

const NOTE_KEYS: &str = "Play from the computer keyboard (key names on a US layout)\n\
     White keys: A S D F G H J K L ;\n\
     Black keys: W E T Y U O P\n\
     Octave down / up: Z / X\n\
     Velocity down / up: C / V";
const PAD_KEYS: &str = "Play from the computer keyboard (key names on a US layout)\n\
     Voices 1 to 8: A S D F G H J K\n\
     Velocity down / up: C / V";

/// Segmented control for the computer keyboard: on/off, octave and velocity. Pads have
/// no octave.
pub fn keyboard_selector(ui: &mut egui::Ui, keyboard: &mut ComputerKeyboard) {
    segmented(ui, |ui| {
        let height = ui.spacing().interact_size.y;
        let pads = keyboard.plays_pads();
        let count = if pads { 2 } else { 3 };

        let keys = egui::Button::selectable(keyboard.enabled, "Keys");
        if ui
            .add(segment(ui, keys, 0, count))
            .on_hover_text(if pads { PAD_KEYS } else { NOTE_KEYS })
            .clicked()
        {
            keyboard.enabled = !keyboard.enabled;
        }

        if !pads {
            let octave = egui::Button::selectable(false, octave_label(keyboard.octave));
            let octave = ui.add_sized(
                egui::vec2(OCTAVE_WIDTH, height),
                segment(ui, octave, 1, count),
            );
            egui::Popup::menu(&octave).show(|ui| {
                for choice in OCTAVES {
                    ui.selectable_value(&mut keyboard.octave, choice, octave_label(choice));
                }
            });
            octave.on_hover_text("Note of the A key");
        }

        let label = format!("Vel {}", velocity_label(keyboard.velocity_step));
        let velocity_button = egui::Button::selectable(false, label);
        let velocity_button = ui.add_sized(
            egui::vec2(VELOCITY_WIDTH, height),
            segment(ui, velocity_button, count - 1, count),
        );
        egui::Popup::menu(&velocity_button).show(|ui| {
            for choice in VELOCITY_STEPS.rev() {
                ui.selectable_value(&mut keyboard.velocity_step, choice, velocity_label(choice));
            }
        });
        velocity_button.on_hover_text("Velocity of the keyboard notes");
    });
}

fn octave_label(octave: i8) -> String {
    format!("C{octave}")
}

fn velocity_label(step: u8) -> String {
    format!("{:.1}", velocity(step))
}
