//! The panel of a Noctum device on the other end of a MIDI port: send it the
//! live patch, fetch one from it, and back its programs up.
//!
//! What takes a while runs on a thread of its own, one action at a time. Live
//! edit keeps the app's patch and the device's edit buffer the same: each side
//! tells the other what it turns.

use std::{
    path::PathBuf,
    sync::mpsc,
    thread,
    time::{Duration, Instant},
};

use eframe::egui;

use noctum_protocol::link::{
    Change, Client, Place, Port,
    device::Setting,
    diff::{Diff, Param, diff},
    host::{self, MidiPort, PORT_NAME, describe},
};

use crate::device_settings;
use crate::front_panel::FrontPanel;
use crate::{settings::panel, theme};

/// How long a device takes to have another instrument play.
const SWITCH: Duration = Duration::from_millis(500);
/// How often the app's patch is looked at for what to tell the device.
const LOOK_EVERY: Duration = Duration::from_millis(30);
/// Within the time for which a subscription lasts.
const RENEW_EVERY: Duration = Duration::from_secs(2);
/// How long the link thread waits for a report before it looks for orders.
const LISTEN: Duration = Duration::from_millis(10);

/// What the panel knows of the instrument that the app shows.
#[derive(Debug, Clone, Copy)]
pub struct DeviceInstrument {
    /// Its number in the preset format.
    pub id: u8,
    /// Its banks on the device.
    pub banks: u8,
}

/// The app's side of the instrument that the panel is shown for.
pub trait DeviceHost {
    /// The live patch in the preset format.
    fn program(&self) -> Result<Vec<u8>, String>;

    /// Makes a program from the device the live patch.
    fn load(&mut self, program: &[u8]) -> Result<(), String>;

    /// Takes a value that the device turned.
    fn turn(&mut self, param: Param);
}

#[derive(Default)]
pub struct DevicePanel {
    live: Option<Live>,
    front: Option<FrontPanel>,
    /// The device's settings, once read, and its name as it is typed.
    settings: Option<device_settings::Read>,
    name: String,
    stored: bool,
    /// Both from 1.
    bank: u8,
    slot: u8,
    running: Option<mpsc::Receiver<Done>>,
    /// What waits for a yes.
    ask: Option<Job>,
    question: String,
    message: Option<Result<String, String>>,
}

impl DevicePanel {
    pub fn is_live(&self) -> bool {
        self.live.is_some()
    }

    /// Once a frame, with the instrument that is shown: takes what has come back
    /// from the device, and keeps live edit going.
    pub fn tick(&mut self, instrument: Option<DeviceInstrument>, host: &mut impl DeviceHost) {
        let id = instrument.map(|instrument| instrument.id);
        if let Some(done) = self.done() {
            match done {
                Done::Said(message) => self.message = Some(Ok(message)),
                Done::Failed(error) => self.message = Some(Err(error)),
                Done::Settings(read) => {
                    self.name = read.settings.r#name.as_str().into();
                    self.settings = Some(*read);
                }
                Done::Ask(question, job) => {
                    self.question = question;
                    self.ask = Some(job);
                }
                Done::Received(from, program) => {
                    self.message = Some(match id {
                        Some(id) if id == from => host
                            .load(&program)
                            .map(|()| "Fetched from the device.".into()),
                        _ => Err("Another instrument is selected now.".into()),
                    });
                }
            }
        }
        let Some(live) = &mut self.live else {
            return;
        };
        if id != Some(live.instrument) {
            self.live = None;
        } else if let Err(error) = live.tick(host) {
            self.live = None;
            self.message = Some(Err(error));
        }
    }

    /// The device's front panel, in its window, if it was asked for. It stays
    /// while the rest of the app is used.
    pub fn windows(&mut self, ctx: &egui::Context) {
        if self.front.as_mut().is_some_and(|front| !front.show(ctx)) {
            self.front = None;
        }
    }

    /// Says why something could not be done.
    pub fn failed(&mut self, error: String) {
        self.message = Some(Err(error));
    }

    fn done(&mut self) -> Option<Done> {
        let done = match self.running.as_ref()?.try_recv() {
            Ok(done) => done,
            Err(mpsc::TryRecvError::Empty) => return None,
            Err(mpsc::TryRecvError::Disconnected) => Done::Failed("the action broke off".into()),
        };
        self.running = None;
        Some(done)
    }

    /// `program` is the live patch in the preset format.
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        width: f32,
        instrument: DeviceInstrument,
        program: impl Fn() -> Result<Vec<u8>, String>,
    ) {
        self.bank = self.bank.clamp(1, instrument.banks);
        self.slot = self.slot.clamp(1, 128);
        panel(ui, width, "Noctum device", |ui, _| {
            let idle = self.running.is_none() && self.ask.is_none() && self.live.is_none();
            ui.add_enabled_ui(idle, |ui| {
                ui.horizontal(|ui| {
                    ui.radio_value(&mut self.stored, false, "Edit buffer");
                    ui.radio_value(&mut self.stored, true, "Stored program");
                    ui.add_enabled_ui(self.stored, |ui| {
                        ui.label("bank");
                        let banks = 1..=instrument.banks;
                        ui.add(egui::DragValue::new(&mut self.bank).range(banks));
                        ui.label("program");
                        ui.add(egui::DragValue::new(&mut self.slot).range(1..=128));
                    });
                });
                ui.horizontal(|ui| self.buttons(ui, instrument.id, &program));
            });
            self.live_row(ui, instrument.id, &program);
            if self.front.is_none() && ui.button("Show its front panel").clicked() {
                self.front = Some(FrontPanel::open(ui.ctx()));
            }
            self.settings_rows(ui);
            if self.ask.is_some() {
                self.confirmation(ui);
            }
            if self.running.is_some() {
                ui.horizontal(|ui| {
                    ui.spinner();
                    ui.label("Talking to the device…");
                });
            } else if let Some(message) = &self.message {
                match message {
                    Ok(said) => ui.label(said),
                    Err(error) => ui.colored_label(theme::unavailable(ui.visuals()), error),
                };
            }
            ui.add_space(8.0);
        });
    }

    fn buttons(
        &mut self,
        ui: &mut egui::Ui,
        instrument: u8,
        program: &impl Fn() -> Result<Vec<u8>, String>,
    ) {
        let place = if self.stored {
            Place::Stored {
                bank: self.bank - 1,
                slot: self.slot - 1,
            }
        } else {
            Place::EditBuffer
        };
        if ui.button("Send to device").clicked() {
            match program() {
                Ok(program) => self.start(
                    ui.ctx(),
                    Job::Send {
                        instrument,
                        place,
                        program,
                        replace: false,
                    },
                ),
                Err(error) => self.failed(error),
            }
        }
        if ui.button("Get from device").clicked() {
            self.start(ui.ctx(), Job::Get { instrument, place });
        }
        ui.separator();
        if ui.button("Back up all…").clicked()
            && let Some(directory) = rfd::FileDialog::new().pick_folder()
        {
            self.start(ui.ctx(), Job::Backup(directory));
        }
        if ui.button("Restore…").clicked()
            && let Some(directory) = rfd::FileDialog::new().pick_folder()
        {
            self.question = "Replace the device's programs with those of the backup?".into();
            self.ask = Some(Job::Restore(directory));
        }
    }

    fn settings_rows(&mut self, ui: &mut egui::Ui) {
        let idle = self.running.is_none() && self.ask.is_none() && self.live.is_none();
        ui.collapsing("Its settings", |ui| {
            ui.add_enabled_ui(idle, |ui| {
                if ui.button("Read").clicked() {
                    self.start(ui.ctx(), Job::Settings(None));
                }
                let change = self
                    .settings
                    .as_ref()
                    .and_then(|read| device_settings::show(ui, read, &mut self.name));
                if let Some(change) = change {
                    self.start(ui.ctx(), Job::Settings(Some(change)));
                }
            });
        });
    }

    fn live_row(
        &mut self,
        ui: &mut egui::Ui,
        instrument: u8,
        program: &impl Fn() -> Result<Vec<u8>, String>,
    ) {
        ui.horizontal(|ui| {
            if self.live.is_some() {
                ui.colored_label(theme::running(ui.visuals()), "Live edit is on");
                if ui.button("Stop").clicked() {
                    self.live = None;
                }
                return;
            }
            ui.label("Live edit, starting from");
            let idle = self.running.is_none() && self.ask.is_none();
            ui.add_enabled_ui(idle, |ui| {
                if ui.button("the app's sound").clicked() {
                    match program() {
                        Ok(program) => self.go_live(ui.ctx(), instrument, Some(program)),
                        Err(error) => self.failed(error),
                    }
                }
                if ui.button("the device's sound").clicked() {
                    self.go_live(ui.ctx(), instrument, None);
                }
            });
        });
    }

    fn go_live(&mut self, ctx: &egui::Context, instrument: u8, start: Option<Vec<u8>>) {
        let (orders, orders_in) = mpsc::channel();
        let (events_out, events) = mpsc::channel();
        let ctx = ctx.clone();
        let shadow = start.clone();
        thread::spawn(move || {
            let result = MidiPort::open(PORT_NAME).and_then(|port| {
                let link = LinkThread {
                    client: Client::new(port),
                    instrument,
                    orders: orders_in,
                    events: events_out.clone(),
                };
                link.run(start, || ctx.request_repaint())
            });
            if let Err(error) = result {
                let _ = events_out.send(Event::Lost(error));
                ctx.request_repaint();
            }
        });
        self.message = None;
        self.live = Some(Live {
            instrument,
            orders,
            events,
            shadow,
            looked: Instant::now(),
        });
    }

    fn confirmation(&mut self, ui: &mut egui::Ui) {
        ui.horizontal(|ui| {
            ui.label(&self.question);
            if ui.button("Replace").clicked()
                && let Some(job) = self.ask.take()
            {
                self.start(ui.ctx(), job);
            }
            if ui.button("Cancel").clicked() {
                self.ask = None;
            }
        });
    }

    fn start(&mut self, ctx: &egui::Context, job: Job) {
        let (sender, running) = mpsc::channel();
        let ctx = ctx.clone();
        thread::spawn(move || {
            let done = match MidiPort::open(PORT_NAME) {
                Ok(port) => job.run(&mut Client::new(port)),
                Err(error) => Done::Failed(error),
            };
            let _ = sender.send(done);
            ctx.request_repaint();
        });
        self.message = None;
        self.running = Some(running);
    }
}

/// The panel's end of live edit. Dropping it ends the thread.
struct Live {
    instrument: u8,
    orders: mpsc::Sender<Order>,
    events: mpsc::Receiver<Event>,
    /// The app's patch as the device knows it. `None` until the device's has
    /// come, when that is the one to start from.
    shadow: Option<Vec<u8>>,
    looked: Instant,
}

impl Live {
    fn tick(&mut self, host: &mut impl DeviceHost) -> Result<(), String> {
        let events: Vec<_> = self.events.try_iter().collect();
        // What the app turned goes first: what comes in replaces the shadow.
        if !events.is_empty() || self.looked.elapsed() >= LOOK_EVERY {
            self.looked = Instant::now();
            self.tell(host)?;
        }
        if events.is_empty() {
            return Ok(());
        }
        for event in events {
            match event {
                Event::Turned(param) => host.turn(param),
                Event::Program(program) => host.load(&program)?,
                Event::Lost(error) => return Err(error),
            }
        }
        self.shadow = Some(host.program()?);
        Ok(())
    }

    fn tell(&mut self, host: &impl DeviceHost) -> Result<(), String> {
        let Some(shadow) = &mut self.shadow else {
            return Ok(());
        };
        let program = host.program()?;
        let order = match diff(shadow, &program) {
            Diff::Same => return Ok(()),
            Diff::Params(params) => Order::Turn(params),
            Diff::Program => Order::Play(program.clone()),
        };
        *shadow = program;
        // A thread that is gone has said why.
        let _ = self.orders.send(order);
        Ok(())
    }
}

/// What the link thread is told to pass on.
enum Order {
    Turn(Vec<Param>),
    Play(Vec<u8>),
}

/// What the link thread heard.
#[derive(Debug, PartialEq)]
enum Event {
    Turned(Param),
    Program(Vec<u8>),
    Lost(String),
}

struct LinkThread<P: Port> {
    client: Client<P>,
    instrument: u8,
    orders: mpsc::Receiver<Order>,
    events: mpsc::Sender<Event>,
}

impl<P: Port> LinkThread<P> {
    /// Until the panel lets go. `start` is the program to have the device play,
    /// or `None` to take the device's.
    fn run(mut self, start: Option<Vec<u8>>, wake: impl Fn()) -> Result<(), String> {
        // The device plays the app's instrument from the start. One that is
        // switched over there later ends live edit.
        let capabilities = self.client.hello().map_err(describe)?;
        if capabilities.r#selected != u32::from(self.instrument) {
            self.client.select(self.instrument).map_err(describe)?;
            thread::sleep(SWITCH);
        }
        let mut revision = self.client.subscribe().map_err(describe)?;
        match start {
            Some(program) => self.play(&program)?,
            None => {
                self.fetch()?;
                wake();
            }
        }
        let mut renewed = Instant::now();
        loop {
            loop {
                match self.orders.try_recv() {
                    Ok(Order::Turn(params)) => {
                        for param in params {
                            self.client.edit(self.instrument, param);
                        }
                    }
                    Ok(Order::Play(program)) => self.play(&program)?,
                    Err(mpsc::TryRecvError::Empty) => break,
                    Err(mpsc::TryRecvError::Disconnected) => return Ok(()),
                }
            }
            // Whether a report was lost.
            let mut behind = false;
            if renewed.elapsed() >= RENEW_EVERY {
                renewed = Instant::now();
                let now = self.renew()?;
                behind = now != revision;
                revision = now;
            }
            let reports = self.client.reports(LISTEN);
            let heard = !reports.is_empty();
            for report in reports {
                behind |= report.revision != revision.wrapping_add(1);
                revision = report.revision;
                match report.change {
                    Change::Param(param) if report.instrument == self.instrument => {
                        let _ = self.events.send(Event::Turned(param));
                    }
                    _ => behind = true,
                }
            }
            if behind {
                self.fetch()?;
            }
            if heard || behind {
                wake();
            }
        }
    }

    /// Subscribes again, and says where the device's reports are.
    fn renew(&mut self) -> Result<u32, String> {
        let capabilities = self.client.hello().map_err(describe)?;
        if capabilities.r#selected != u32::from(self.instrument) {
            return Err("Live edit stopped: the device plays another instrument.".into());
        }
        self.client.subscribe().map_err(describe)
    }

    fn play(&mut self, program: &[u8]) -> Result<(), String> {
        self.client
            .put(self.instrument, Place::EditBuffer, program)
            .map_err(describe)
    }

    fn fetch(&mut self) -> Result<(), String> {
        let program = self
            .client
            .request(self.instrument, Place::EditBuffer)
            .map_err(describe)?;
        let _ = self.events.send(Event::Program(program));
        Ok(())
    }
}

#[derive(Debug, Clone, PartialEq)]
enum Job {
    /// Reads the device's settings, after a change if there is one.
    Settings(Option<Setting>),
    Send {
        instrument: u8,
        place: Place,
        program: Vec<u8>,
        /// Whether a stored program may be written over.
        replace: bool,
    },
    Get {
        instrument: u8,
        place: Place,
    },
    Backup(PathBuf),
    Restore(PathBuf),
}

impl Job {
    fn run(self, client: &mut Client<impl Port>) -> Done {
        self.talk(client).unwrap_or_else(Done::Failed)
    }

    fn talk(self, client: &mut Client<impl Port>) -> Result<Done, String> {
        let capabilities = client.hello().map_err(describe)?;
        match self {
            Self::Settings(change) => {
                let read = device_settings::read(client, change.as_ref())?;
                Ok(Done::Settings(Box::new(read)))
            }
            Self::Send {
                instrument,
                place,
                program,
                replace,
            } => {
                if let Place::Stored { bank, slot } = place
                    && !replace
                {
                    let slots = client.list(instrument, bank).map_err(describe)?;
                    if let Some((name, false)) = slots.get(usize::from(slot)) {
                        let question = format!("Replace {name} on the device?");
                        let job = Self::Send {
                            instrument,
                            place,
                            program,
                            replace: true,
                        };
                        return Ok(Done::Ask(question, job));
                    }
                }
                // The edit buffer is that of the instrument that plays.
                if place == Place::EditBuffer && capabilities.r#selected != u32::from(instrument) {
                    client.select(instrument).map_err(describe)?;
                    thread::sleep(SWITCH);
                }
                client.put(instrument, place, &program).map_err(describe)?;
                Ok(Done::Said("Sent to the device.".into()))
            }
            Self::Get { instrument, place } => {
                let program = client.request(instrument, place).map_err(describe)?;
                Ok(Done::Received(instrument, program))
            }
            Self::Backup(directory) => {
                let count = host::backup(client, &capabilities, &directory)?;
                Ok(Done::Said(format!("{count} programs backed up.")))
            }
            Self::Restore(directory) => {
                let count = host::restore(client, &directory)?;
                Ok(Done::Said(format!("{count} programs restored.")))
            }
        }
    }
}

#[derive(Debug, PartialEq)]
enum Done {
    Settings(Box<device_settings::Read>),
    Said(String),
    Failed(String),
    /// A yes is needed, and then this.
    Ask(String, Job),
    Received(u8, Vec<u8>),
}

#[cfg(test)]
mod tests {
    // A message has private fields, so it cannot be written as a literal.
    #![allow(clippy::field_reassign_with_default)]

    use std::collections::VecDeque;

    use noctum_core::sequencer::PatternBank;
    use noctum_protocol::{
        format::{Capabilities, Header, Hesper, Layer, Sound, Writer},
        link::{Code, Device, Server},
    };

    use super::*;

    /// A device with one stored program, as `(instrument, place, bytes)` of
    /// what it was sent.
    #[derive(Default)]
    struct Fake {
        selected: u32,
        written: Vec<(u8, Place, Vec<u8>)>,
    }

    impl Device for Fake {
        fn capabilities(&mut self) -> Capabilities {
            let mut capabilities = Capabilities::default();
            capabilities.r#selected = self.selected;
            capabilities
        }

        fn read(&mut self, _: u8, _: Place) -> Result<Vec<u8>, Code> {
            Ok(vec![1, 2, 3])
        }

        fn write(&mut self, instrument: u8, place: Place, program: &[u8]) -> Result<(), Code> {
            self.written.push((instrument, place, program.to_vec()));
            Ok(())
        }

        fn list(&mut self, _: u8, _: u8) -> Result<Vec<(String, bool)>, Code> {
            Ok(vec![("Lead".into(), false), (String::new(), true)])
        }

        fn store(&mut self, _: u8, _: u8, _: u8) -> Result<(), Code> {
            Err(Code::Unsupported)
        }

        fn delete(&mut self, _: u8, _: u8, _: u8) -> Result<(), Code> {
            Err(Code::Unsupported)
        }

        fn select(&mut self, instrument: u8) -> Result<(), Code> {
            self.selected = instrument.into();
            Ok(())
        }
    }

    struct Wire {
        server: Server,
        device: Fake,
        back: VecDeque<Vec<u8>>,
    }

    impl Port for Wire {
        fn send(&mut self, message: &[u8]) {
            let back = &mut self.back;
            self.server
                .handle(message, 0, &mut self.device, &mut |answer| {
                    back.push_back(answer.to_vec())
                });
        }

        fn receive(&mut self, _: Duration) -> Option<Vec<u8>> {
            self.back.pop_front()
        }
    }

    #[test]
    fn a_stored_program_is_replaced_only_after_a_yes() {
        let mut client = client();
        let send = |slot, replace| Job::Send {
            instrument: 1,
            place: Place::Stored { bank: 0, slot },
            program: vec![7],
            replace,
        };
        let asked = send(0, false).run(&mut client);
        assert_eq!(
            asked,
            Done::Ask("Replace Lead on the device?".into(), send(0, true))
        );
        assert!(client.port.device.written.is_empty());
        send(0, true).run(&mut client);
        send(1, false).run(&mut client);
        assert_eq!(client.port.device.written.len(), 2);
    }

    #[test]
    fn sending_the_edit_buffer_has_the_instrument_play() {
        let mut client = client();
        let job = Job::Send {
            instrument: 2,
            place: Place::EditBuffer,
            program: vec![7],
            replace: false,
        };
        assert_eq!(
            job.run(&mut client),
            Done::Said("Sent to the device.".into())
        );
        assert_eq!(client.port.device.selected, 2);
    }

    /// The app's patch as a list of values.
    struct Shown(Vec<f32>);

    impl DeviceHost for Shown {
        fn program(&self) -> Result<Vec<u8>, String> {
            Ok(program(&self.0))
        }

        fn load(&mut self, _: &[u8]) -> Result<(), String> {
            Ok(())
        }

        fn turn(&mut self, param: Param) {
            self.0[param.position as usize] = param.value;
        }
    }

    #[test]
    fn live_edit_tells_what_the_app_turns_and_not_what_the_device_did() {
        let (orders, told) = mpsc::channel();
        let (heard, events) = mpsc::channel();
        let mut host = Shown(vec![0.0, 0.0]);
        let mut live = Live {
            instrument: 1,
            orders,
            events,
            shadow: Some(program(&host.0)),
            looked: Instant::now(),
        };
        let turned = |position, value| Param {
            layer: 0,
            position,
            value,
        };
        // Both sides turn a knob in the same frame.
        host.0[0] = 0.5;
        heard.send(Event::Turned(turned(1, 0.25))).unwrap();
        live.tick(&mut host).unwrap();
        assert_eq!(host.0, [0.5, 0.25]);
        let orders: Vec<_> = told.try_iter().collect();
        assert!(matches!(&orders[..], [Order::Turn(params)] if params[..] == [turned(0, 0.5)]));
        thread::sleep(LOOK_EVERY);
        live.tick(&mut host).unwrap();
        assert!(told.try_recv().is_err());
    }

    fn program(values: &[f32]) -> Vec<u8> {
        let mut header = Header::default();
        header.r#instrument = 1;
        let mut bytes = Vec::new();
        let mut writer = Writer::new(&mut bytes, &header).unwrap();
        let mut sound = Hesper::default();
        for &value in values {
            sound.r#values.push(value).unwrap();
        }
        let mut layer = Layer::default();
        layer.r#sound = Some(Sound::Hesper(sound));
        writer.layer(&mut layer, &PatternBank::default()).unwrap();
        writer.finish().unwrap();
        bytes
    }

    fn client() -> Client<Wire> {
        Client::new(Wire {
            server: Server::new(0),
            device: Fake {
                selected: 1,
                ..Default::default()
            },
            back: VecDeque::new(),
        })
    }
}
