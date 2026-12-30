//! A device's front panel in a window of its own: a copy of its screen, and
//! buttons that do what its encoders do.

use std::{
    sync::{Arc, Mutex, PoisonError, mpsc},
    thread,
    time::{Duration, Instant},
};

use eframe::egui;

use noctum_protocol::link::{
    Client, Port,
    host::{MidiPort, PORT_NAME, describe},
    screen::{Control, HEIGHT, PICTURE_BYTES, Picture, Took, WIDTH},
};

/// Within the time for which the screen is asked for.
const RENEW_EVERY: Duration = Duration::from_secs(2);
/// How long to wait for the screen before looking for what was pushed.
const LISTEN: Duration = Duration::from_millis(5);
/// How much larger than the screen the picture is shown.
const SCALE: f32 = 1.5;

/// The window's end of the thread that talks to the device. Dropping it ends
/// the thread.
pub struct FrontPanel {
    orders: mpsc::Sender<Control>,
    seen: Arc<Mutex<Seen>>,
    texture: Option<egui::TextureHandle>,
    shift: bool,
}

/// What the thread has of the device.
struct Seen {
    pixels: Vec<u8>,
    changed: bool,
    lost: Option<String>,
}

impl FrontPanel {
    pub fn open(ctx: &egui::Context) -> Self {
        let (orders, orders_in) = mpsc::channel();
        let seen = Arc::new(Mutex::new(Seen {
            pixels: vec![0; PICTURE_BYTES],
            changed: true,
            lost: None,
        }));
        let shown = Arc::clone(&seen);
        let ctx = ctx.clone();
        thread::spawn(move || {
            let result = MidiPort::open(PORT_NAME).and_then(|port| {
                let mut client = Client::new(port);
                if !client.hello().map_err(describe)?.r#screen {
                    return Err("This device has no front panel.".into());
                }
                mirror(client, &orders_in, |pixels| {
                    let mut seen = lock(&shown);
                    seen.pixels.copy_from_slice(pixels);
                    seen.changed = true;
                    ctx.request_repaint();
                });
                Ok(())
            });
            if let Err(error) = result {
                lock(&shown).lost = Some(error);
                ctx.request_repaint();
            }
        });
        Self {
            orders,
            seen,
            texture: None,
            shift: false,
        }
    }

    /// The window. `false` once it is closed.
    pub fn show(&mut self, ctx: &egui::Context) -> bool {
        let mut open = true;
        egui::Window::new("Front panel")
            .open(&mut open)
            .resizable(false)
            .show(ctx, |ui| self.contents(ui));
        open
    }

    fn contents(&mut self, ui: &mut egui::Ui) {
        let texture = self.texture(ui.ctx());
        if let Some(error) = &lock(&self.seen).lost {
            ui.label(error);
            return;
        }
        let size = egui::vec2(WIDTH as f32, HEIGHT as f32) * SCALE;
        ui.image((texture, size));
        ui.horizontal(|ui| {
            for encoder in 0..4 {
                ui.group(|ui| {
                    ui.vertical(|ui| {
                        ui.label(format!("Value {}", encoder + 1));
                        ui.horizontal(|ui| {
                            self.button(ui, "−", &[Control::ValueTurn(encoder, -1)]);
                            self.button(ui, "+", &[Control::ValueTurn(encoder, 1)]);
                        });
                        let push = [Control::ValuePress(encoder), Control::ValueRelease(encoder)];
                        self.button(ui, "Push", &push);
                    });
                });
            }
        });
        ui.horizontal(|ui| {
            ui.label("Control");
            self.button(ui, "−", &[Control::Turn(-1)]);
            self.button(ui, "+", &[Control::Turn(1)]);
            self.button(ui, "Push", &[Control::Press, Control::Release]);
            let hold = [Control::Press, Control::Hold, Control::Release];
            self.button(ui, "Long push", &hold);
            ui.separator();
            if ui.toggle_value(&mut self.shift, "Shift").changed() {
                let _ = self.orders.send(Control::Shift(self.shift));
            }
            self.button(ui, "Play / stop", &[Control::Transport]);
        });
    }

    fn button(&self, ui: &mut egui::Ui, text: &str, controls: &[Control]) {
        if ui.button(text).clicked() {
            for &control in controls {
                // A thread that is gone has said why.
                let _ = self.orders.send(control);
            }
        }
    }

    fn texture(&mut self, ctx: &egui::Context) -> egui::TextureId {
        let mut seen = lock(&self.seen);
        let changed = std::mem::take(&mut seen.changed);
        let image = || image_of(&seen.pixels);
        let options = egui::TextureOptions::NEAREST;
        match &mut self.texture {
            Some(texture) => {
                if changed {
                    texture.set(image(), options);
                }
                texture.id()
            }
            None => {
                let texture = ctx.load_texture("front-panel", image(), options);
                self.texture.insert(texture).id()
            }
        }
    }
}

/// Passes on what is pushed and shows the screen, until the window lets go.
fn mirror<P: Port>(
    mut client: Client<P>,
    orders: &mpsc::Receiver<Control>,
    mut show: impl FnMut(&[u8]),
) {
    let mut picture = Picture::default();
    client.watch(true);
    let mut asked = Instant::now();
    let mut lost = false;
    loop {
        loop {
            match orders.try_recv() {
                Ok(control) => client.input(control),
                Err(mpsc::TryRecvError::Empty) => break,
                Err(mpsc::TryRecvError::Disconnected) => return,
            }
        }
        if asked.elapsed() >= RENEW_EVERY {
            // The whole picture again if a piece of it went missing.
            client.watch(std::mem::take(&mut lost));
            asked = Instant::now();
        }
        if let Some(chunk) = client.screen(LISTEN) {
            match picture.take(&chunk) {
                Took::Part => {}
                Took::Band => show(picture.pixels()),
                Took::Lost => lost = true,
            }
        }
    }
}

fn image_of(pixels: &[u8]) -> egui::ColorImage {
    let rgb: Vec<u8> = pixels
        .chunks_exact(2)
        .flat_map(|pixel| rgb_of(u16::from_be_bytes([pixel[0], pixel[1]])))
        .collect();
    egui::ColorImage::from_rgb([WIDTH, HEIGHT], &rgb)
}

/// An RGB565 pixel in 8 bits a colour.
fn rgb_of(raw: u16) -> [u8; 3] {
    let widen = |value: u16, bits: u32| ((value << (8 - bits)) | (value >> (2 * bits - 8))) as u8;
    [
        widen(raw >> 11, 5),
        widen((raw >> 5) & 0x3F, 6),
        widen(raw & 0x1F, 5),
    ]
}

fn lock(seen: &Mutex<Seen>) -> std::sync::MutexGuard<'_, Seen> {
    seen.lock().unwrap_or_else(PoisonError::into_inner)
}

#[cfg(test)]
mod tests {
    use crate::front_panel::rgb_of;

    #[test]
    fn the_screen_s_colours_keep_their_extremes() {
        assert_eq!(rgb_of(0), [0, 0, 0]);
        assert_eq!(rgb_of(0xFFFF), [255, 255, 255]);
        assert_eq!(rgb_of(0xF800), [255, 0, 0]);
    }
}
