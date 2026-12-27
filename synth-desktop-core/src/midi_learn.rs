//! MIDI learn: which controller turns which knob, and the menu of a knob where the
//! user sets it.
//!
//! An instrument keeps a [`CcMap`] and the parameter that waits for a controller,
//! and calls [`knob_menu`] on each control that a controller can turn.

use std::collections::BTreeMap;

use eframe::egui;
use serde::{Deserialize, Serialize};

const MENU_WIDTH: f32 = 220.0;

/// The controller of each knob, by the key of the knob's parameter. A controller
/// turns one knob.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CcMap(BTreeMap<String, u8>);

impl CcMap {
    pub fn controller(&self, key: &str) -> Option<u8> {
        self.0.get(key).copied()
    }

    /// The knob that `controller` turns.
    pub fn key_of(&self, controller: u8) -> Option<&str> {
        let knob = self.0.iter().find(|(_, taken)| **taken == controller);
        knob.map(|(key, _)| key.as_str())
    }

    /// Gives `controller` to `key`, taking it from any other knob.
    pub fn assign(&mut self, key: &str, controller: u8) {
        self.0.retain(|_, taken| *taken != controller);
        self.0.insert(key.to_owned(), controller);
    }

    pub fn forget(&mut self, key: &str) {
        self.0.remove(key);
    }

    /// Keeps the controllers that `keep` says yes to.
    pub fn retain(&mut self, keep: impl Fn(u8) -> bool) {
        self.0.retain(|_, controller| keep(*controller));
    }
}

impl FromIterator<(String, u8)> for CcMap {
    fn from_iter<I: IntoIterator<Item = (String, u8)>>(knobs: I) -> Self {
        Self(knobs.into_iter().collect())
    }
}

/// Whether the app takes `controller` as Bank Select, so that no knob hears it.
pub const fn is_bank_select(controller: u8) -> bool {
    matches!(controller, 0 | 32)
}

/// What the menu of a knob shows of MIDI learn.
#[derive(Debug, Clone, Copy)]
pub struct Learning {
    pub controller: Option<u8>,
    /// The knob waits for a controller to move.
    pub waiting: bool,
    /// Whether a controller has a fixed meaning for the instrument.
    pub reserved: fn(u8) -> bool,
}

/// What the user chose in the menu of a knob.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum KnobAction {
    /// Back to the default of the parameter.
    Reset,
    /// The next controller that moves is to turn this knob.
    Learn,
    CancelLearn,
    /// No controller is to turn this knob.
    Forget,
}

/// The menu that a right click on `control` opens. A control that waits for a
/// controller is framed.
pub fn knob_menu(
    ui: &egui::Ui,
    control: &egui::Response,
    learning: Learning,
) -> Option<KnobAction> {
    if learning.waiting {
        // No taller than it is wide: under a dial lies its label.
        let mut frame = control.rect;
        frame.set_height(frame.height().min(frame.width()));
        let selection = ui.visuals().selection.bg_fill;
        ui.painter().rect_stroke(
            frame,
            4.0,
            egui::Stroke::new(1.5_f32, selection),
            egui::StrokeKind::Outside,
        );
    }
    let mut chosen = None;
    control.context_menu(|ui| {
        ui.set_max_width(MENU_WIDTH);
        let mut item = |ui: &mut egui::Ui, label: &str, action: KnobAction| {
            if ui.button(label).clicked() {
                chosen = Some(action);
                ui.close();
            }
        };
        item(ui, "Reset", KnobAction::Reset);
        ui.separator();
        if learning.waiting {
            note(ui, "Turn a knob of your controller.");
            item(ui, "Stop Learning", KnobAction::CancelLearn);
        } else {
            item(ui, "MIDI Learn", KnobAction::Learn);
        }
        if let Some(controller) = learning.controller {
            item(ui, &format!("Forget CC {controller}"), KnobAction::Forget);
        }
        ui.separator();
        note(ui, &not_learnable(learning.reserved));
    });
    chosen
}

/// Weak text of the menu, not stretched to its width as its buttons are.
fn note(ui: &mut egui::Ui, text: &str) {
    ui.vertical(|ui| ui.weak(text));
}

/// Says which controllers no knob can learn.
fn not_learnable(reserved: fn(u8) -> bool) -> String {
    let mut runs: Vec<(u8, u8)> = Vec::new();
    for controller in (0..=127).filter(|&cc| reserved(cc) && !is_bank_select(cc)) {
        match runs.last_mut() {
            Some((_, last)) if *last + 1 == controller => *last = controller,
            _ => runs.push((controller, controller)),
        }
    }
    let banks = "CC 0 and 32 select banks";
    if runs.is_empty() {
        return format!("{banks} and cannot be learnt.");
    }
    let fixed: Vec<_> = runs
        .into_iter()
        .map(|(first, last)| {
            if first == last {
                first.to_string()
            } else {
                format!("{first}–{last}")
            }
        })
        .collect();
    format!(
        "CC {} have fixed meanings and {banks}: none can be learnt.",
        fixed.join(", ")
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_controller_turns_one_knob() {
        let mut map: CcMap = [("colour".to_owned(), 70), ("shape".to_owned(), 71)]
            .into_iter()
            .collect();
        map.assign("damping", 70);
        assert_eq!(map.controller("damping"), Some(70));
        assert_eq!(map.controller("colour"), None);
        assert_eq!(map.key_of(70), Some("damping"));
        map.forget("damping");
        assert_eq!(map.key_of(70), None);
        let saved = serde_json::to_string(&map).unwrap();
        assert_eq!(saved, r#"{"shape":71}"#);
    }

    #[test]
    fn the_menu_says_what_cannot_be_learnt() {
        assert_eq!(
            not_learnable(|cc| matches!(cc, 1 | 7 | 64 | 68 | 120..=127)),
            "CC 1, 7, 64, 68, 120–127 have fixed meanings and CC 0 and 32 select banks: \
             none can be learnt."
        );
        assert_eq!(
            not_learnable(|_| false),
            "CC 0 and 32 select banks and cannot be learnt."
        );
    }
}
