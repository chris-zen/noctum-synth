//! Where the encoders are wired on the Orange Pi's 40-pin header.
//!
//! The map is the carrier PCB's (`hardware/orange-pi/kicad/docs/plan.md`):
//! four value encoders, then the control encoder, each as A, B and push. A
//! closed contact reads low, and every line gets a pull-up.

use noctum_hesper_panel::encoders::PINS;

use crate::devices::gpio::parse_line;

/// SoC pin of A, B and push for value encoders 1 to 4 and the control encoder,
/// in the order [`Decoder::sample`](noctum_hesper_panel::encoders::Decoder::sample)
/// takes them.
pub const ENCODER_PINS: [&str; PINS] = [
    // Value 1: header 38, 37, 36.
    "PI4", "PI16", "PC12", // Value 2: header 31, 33, 32.
    "PI15", "PI12", "PI11", // Value 3: header 27, 29, 28.
    "PI10", "PI0", "PI9", // Value 4: header 21, 26, 16.
    "PH8", "PH9", "PI14", // Control: header 3, 5, 7.
    "PI8", "PI7", "PI13",
];

/// The line offset of each of [`ENCODER_PINS`] on the pin controller.
pub fn encoder_lines() -> [u32; PINS] {
    ENCODER_PINS.map(|name| parse_line(name).expect("the pin table holds valid names"))
}

#[cfg(test)]
mod tests {
    use crate::panel::pins::{ENCODER_PINS, encoder_lines};

    #[test]
    fn every_pin_is_distinct_and_parses() {
        let mut lines = encoder_lines().to_vec();
        lines.sort_unstable();
        lines.dedup();
        assert_eq!(lines.len(), ENCODER_PINS.len());
    }

    #[test]
    fn no_encoder_uses_the_screen_the_console_or_midi_pins() {
        // Screen: PH4 DC, PH5 CS, PH6 SCK, PH7 MOSI, PI6 RESET. Console PH0, PH1.
        // DIN MIDI PH2, PH3. DAC PI1, PI2, PI3. Shift key PI5.
        let taken = [
            "PH0", "PH1", "PH2", "PH3", "PH4", "PH5", "PH6", "PH7", "PI1", "PI2", "PI3", "PI5",
            "PI6",
        ];
        for pin in ENCODER_PINS {
            assert!(!taken.contains(&pin), "{pin} is used by something else");
        }
    }

    #[test]
    fn the_first_line_is_port_i_pin_4() {
        assert_eq!(encoder_lines()[0], 8 * 32 + 4);
    }
}
