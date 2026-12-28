use eframe::egui;

use noctum_hesper::instrument::LayerPatch;

use crate::{
    engine::{SynthEngineControl, create_synth_engine_bridge},
    ui::params::{amplifier::amplifier_module, aux_envelope, filter::filter_module},
};

const SCREEN: egui::Vec2 = egui::vec2(900.0, 600.0);
const ATTACK: &str = "120\u{a0}ms";
const RELEASE: &str = "140\u{a0}ms";
const SUSTAIN: &str = "0.55";

type Module = fn(&mut egui::Ui, &mut LayerPatch, &SynthEngineControl);
type Times = fn(&LayerPatch) -> [f32; 4];

const ENVELOPES: [(Module, Times); 3] = [
    (amplifier_module, |layer| {
        let amp = &layer.amplifier;
        [amp.eg_delay, amp.eg_attack, amp.eg_decay, amp.eg_release]
    }),
    (filter_module, |layer| {
        let filter = &layer.filter;
        [
            filter.eg_delay,
            filter.eg_attack,
            filter.eg_decay,
            filter.eg_release,
        ]
    }),
    (aux_envelope::auxiliary_envelope_module, |layer| {
        let aux = &layer.aux_envelope;
        [aux.delay, aux.attack, aux.decay, aux.release]
    }),
];

#[test]
fn envelope_times_can_be_typed() {
    for (module, times) in ENVELOPES {
        for index in 0..4 {
            let mut panel = Panel::new(module);
            // Four different readouts, so each one can be found by its text.
            let shown = ["110\u{a0}ms", "120\u{a0}ms", "130\u{a0}ms", "140\u{a0}ms"];
            panel.set_times([0.11, 0.12, 0.13, 0.14]);
            panel.frame(Vec::new());

            panel.click_text(shown[index]);
            panel.frame(vec![egui::Event::Text("2 s".into())]);
            panel.key(egui::Key::Enter, egui::Modifiers::NONE);

            assert_eq!(times(&panel.layer)[index], 2.0, "readout {}", shown[index]);
        }
    }
}

#[test]
fn a_click_without_typing_keeps_the_exact_time() {
    let mut panel = Panel::new(amplifier_module);
    panel.set_times([0.11, 0.1234567, 0.13, 0.14]);
    panel.frame(Vec::new());

    panel.click_text("123\u{a0}ms");
    panel.key(egui::Key::Enter, egui::Modifiers::NONE);

    assert_eq!(panel.layer.amplifier.eg_attack, 0.1234567);
}

#[test]
fn clicking_another_value_applies_the_typed_one() {
    // Attack to Release and back, since the two are drawn in that order, and
    // Sustain, whose readout is a plain number.
    for (from, to) in [
        (ATTACK, RELEASE),
        (RELEASE, ATTACK),
        (SUSTAIN, ATTACK),
        (ATTACK, SUSTAIN),
    ] {
        let mut panel = Panel::new(amplifier_module);
        panel.set_times([0.11, 0.12, 0.13, 0.14]);
        panel.layer.amplifier.eg_sustain = 0.55;
        panel.frame(Vec::new());

        panel.click_text(from);
        panel.frame(vec![egui::Event::Text("0.9".into())]);
        panel.click_text(to);

        let amp = &panel.layer.amplifier;
        let (typed, expected) = match from {
            ATTACK => (amp.eg_attack, 0.0009),
            RELEASE => (amp.eg_release, 0.0009),
            _ => (amp.eg_sustain, 0.9),
        };
        assert!((typed - expected).abs() < 1e-6, "{from} to {to}: {typed}");
    }
}

#[test]
fn text_left_in_a_closed_panel_is_not_applied_later() {
    let mut panel = Panel::new(amplifier_module);
    panel.set_times([0.11, 0.12, 0.13, 0.14]);
    panel.frame(Vec::new());
    panel.click_text(ATTACK);
    panel.frame(vec![egui::Event::Text("2 s".into())]);

    panel.module = filter_module;
    panel.frame(Vec::new());
    panel.frame(Vec::new());
    panel.module = amplifier_module;
    panel.frame(Vec::new());

    assert_eq!(panel.layer.amplifier.eg_attack, 0.12);
}

#[test]
fn a_second_click_places_the_cursor_instead_of_selecting_again() {
    let mut panel = Panel::new(amplifier_module);
    panel.set_times([0.11, 0.12, 0.13, 0.14]);
    panel.frame(Vec::new());

    panel.click_text(ATTACK);
    panel.click_text(ATTACK);
    panel.frame(vec![egui::Event::Text("0".into())]);
    panel.key(egui::Key::Enter, egui::Modifiers::NONE);

    // The digit went into `120 ms`, so it is not 0 ms.
    assert!(panel.layer.amplifier.eg_attack > 0.12);
}

/// One envelope module, driven frame by frame.
struct Panel {
    ctx: egui::Context,
    module: Module,
    layer: LayerPatch,
    control: SynthEngineControl,
    texts: Vec<(String, egui::Pos2)>,
    time: f64,
}

impl Panel {
    fn new(module: Module) -> Self {
        let (_audio, bridge) = create_synth_engine_bridge(1);
        Self {
            ctx: egui::Context::default(),
            module,
            layer: LayerPatch::default(),
            control: bridge.control,
            texts: Vec::new(),
            time: 0.0,
        }
    }

    fn set_times(&mut self, [delay, attack, decay, release]: [f32; 4]) {
        let amp = &mut self.layer.amplifier;
        (amp.eg_delay, amp.eg_attack, amp.eg_decay, amp.eg_release) =
            (delay, attack, decay, release);
        let filter = &mut self.layer.filter;
        (filter.eg_delay, filter.eg_attack) = (delay, attack);
        (filter.eg_decay, filter.eg_release) = (decay, release);
        let aux = &mut self.layer.aux_envelope;
        (aux.delay, aux.attack, aux.decay, aux.release) = (delay, attack, decay, release);
    }

    fn frame(&mut self, events: Vec<egui::Event>) {
        self.time += 0.35;
        let input = egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, SCREEN)),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let output = self.ctx.run_ui(input, |ui| {
            egui::CentralPanel::default().show_inside(ui, |ui| {
                (self.module)(ui, &mut self.layer, &self.control);
            });
        });
        self.texts = output
            .shapes
            .iter()
            .filter_map(|clipped| match &clipped.shape {
                egui::Shape::Text(text) => Some((
                    text.galley.text().to_owned(),
                    text.visual_bounding_rect().center(),
                )),
                _ => None,
            })
            .collect();
    }

    fn click_text(&mut self, text: &str) {
        let pos = self
            .texts
            .iter()
            .find(|(shown, _)| shown == text)
            .expect("readout drawn")
            .1;
        for pressed in [true, false] {
            self.frame(vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ]);
        }
        self.frame(Vec::new());
    }

    fn key(&mut self, key: egui::Key, modifiers: egui::Modifiers) {
        self.frame(vec![egui::Event::Key {
            key,
            physical_key: None,
            pressed: true,
            repeat: false,
            modifiers,
        }]);
        self.frame(Vec::new());
    }
}
