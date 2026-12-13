//! Renders Noctum Micro screens to PNG files, without the hardware.

use std::path::PathBuf;

use clap::Parser;
use embedded_graphics::{pixelcolor::Rgb565, prelude::*};
use embedded_graphics_simulator::{OutputSettingsBuilder, SimulatorDisplay};

use synth_micro_ui::{MidiLink, SCREEN_HEIGHT, SCREEN_WIDTH, StatusBar};

#[derive(Parser)]
struct Args {
    /// Folder for the PNG files.
    #[arg(default_value = "target/micro-ui")]
    out: PathBuf,
    /// Screen pixels per panel pixel.
    #[arg(long, default_value_t = 3)]
    scale: u32,
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let args = Args::parse();
    std::fs::create_dir_all(&args.out)?;
    let settings = OutputSettingsBuilder::new().scale(args.scale).build();

    let status = |levels, load, audio, midi, voices| StatusBar {
        title: "Micro 6",
        levels,
        load,
        audio,
        midi,
        voices,
        voice_capacity: 6,
    };
    for (name, bar) in [
        (
            "status-idle",
            status([0, 0], 18, false, MidiLink::Disconnected, 0),
        ),
        (
            "status-connected",
            status([0, 0], 24, false, MidiLink::Connected, 0),
        ),
        (
            "status-playing",
            status([13, 11], 83, true, MidiLink::Activity, 4),
        ),
        (
            "status-over",
            status([16, 15], 97, true, MidiLink::Connected, 6),
        ),
    ] {
        let mut display = SimulatorDisplay::<Rgb565>::new(Size::new(SCREEN_WIDTH, SCREEN_HEIGHT));
        bar.draw(&mut display)?;
        let path = args.out.join(format!("{name}.png"));
        display.to_rgb_output_image(&settings).save_png(&path)?;
        println!("{}", path.display());
    }
    Ok(())
}
