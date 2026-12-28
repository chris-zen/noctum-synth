//! Plays the firmware through its own MIDI decoder and checks what it does, so
//! that it can be tested with neither a MIDI cable nor ears.
//!
//! Everything runs as in the firmware proper but for the USB cable and the
//! codec, which gets silence: the audio task measures its output before that.
//! User patches go to a simulated flash in SDRAM that is as slow as the real one
//! at its slowest; the real one is only read, to show that it stays as it is.
//! The results go to the log. At the end the debug probe's runner is told to
//! exit, with an error if a check failed.

use core::cell::RefCell;
#[cfg(feature = "screen")]
use core::sync::atomic::Ordering;

use embassy_daisy::{
    qspi::QspiFlash,
    usb::midi::{Decoder, MidiEventHandler, MidiEventPacket},
};
use embassy_time::{Duration, Instant, Ticker, Timer};

#[cfg(feature = "screen")]
use synth_chimera::Patch;
use synth_chimera::{FACTORY_PATCHES, ParamId};
#[cfg(feature = "screen")]
use synth_panel::nav::Input;

#[cfg(feature = "screen")]
use crate::ui::{
    chimera::{FRAMES, WORST_FRAME_MICROS},
    encoders::InputQueue,
};
use crate::{
    chimera::{
        audio::MOST_CYCLES,
        meter::{Meter, Window, log},
        midi::{ChimeraMidiHandler, has_room},
        program::{Program, Programs},
        queue::EventQueue,
    },
    flash::{CHIMERA_REGION, Crc32, PAGE_SIZE, SECTOR_SIZE, SIZE_BYTES},
    indicator,
    midi::wait_for_room,
    stack,
};

/// Every factory patch is silent this soon after its keys are up.
const SILENCE_LIMIT: Duration = Duration::from_secs(30);
const QUIETEST_PEAK: f32 = 0.01;
/// Share of the stack that is to stay free, in percent.
const FREE_STACK_PERCENT: usize = 25;
/// "Arp/String Run".
const ARP_PROGRAM: u8 = 29;
/// "Mallet/Temple Bell", which rings for long.
const RINGING_PROGRAM: u8 = 20;
/// "Arp/Glass Steps", a modal resonator that the modulation keeps moving.
const HEAVY_PROGRAM: u8 = 30;
/// "Bass/Rubber Bass", a cheap one: FM into the filter.
const LIGHT_PROGRAM: u8 = 1;
/// More than there are sectors, so that the last ones have to erase.
const SAVES: u8 = 150;
const FLOOD_NOTES: u32 = 5_000;
const CHANGES: u32 = 500;
const CLOCK_BPM: f32 = 150.0;

pub struct SelfTest {
    decoder: Decoder<ChimeraMidiHandler, 16>,
    events: &'static EventQueue,
    programs: &'static Programs<'static>,
    meter: &'static Meter,
    chip: Option<&'static RefCell<QspiFlash>>,
    failures: u32,
}

impl SelfTest {
    pub fn new(
        events: &'static EventQueue,
        programs: &'static Programs<'static>,
        meter: &'static Meter,
        indicator: indicator::Sender<'static>,
        chip: Option<&'static RefCell<QspiFlash>>,
    ) -> Self {
        Self {
            decoder: Decoder::new(ChimeraMidiHandler::new(events, programs, indicator)),
            events,
            programs,
            meter,
            chip,
            failures: 0,
        }
    }

    pub async fn run(mut self, #[cfg(feature = "screen")] inputs: &'static InputQueue) -> ! {
        Timer::after_millis(200).await;
        let start = self.meter.take();
        self.check("audio runs", start.blocks > 200);
        self.check(
            "nothing sounds at the start",
            start.peak == 0.0 && !start.is_sounding,
        );
        self.check_stack("start");
        // From here on the mark is that of playing.
        cortex_m::interrupt::free(|_| stack::paint());

        self.check("the flash chip answers", self.chip.is_some());
        let flash_before = self.chip.map(checksum);
        if let Some(chip) = self.chip {
            log_region(chip);
        }
        self.factory_programs().await;
        self.sequences().await;
        self.storage().await;
        self.flood("flood", 0).await;
        // Keys that go up before they play must leave the arpeggiator nothing to
        // catch up on.
        self.flood("flood with arpeggiator", HEAVY_PROGRAM).await;
        self.changes().await;
        self.bursts().await;
        self.panic().await;
        self.clock().await;
        #[cfg(feature = "screen")]
        self.screen(inputs).await;

        self.check_stack("playing");
        let flash_after = self.chip.map(checksum);
        defmt::info!(
            "CRC of the whole flash: {:x} before, {:x} after",
            flash_before,
            flash_after
        );
        self.check("the flash is as before", flash_before == flash_after);
        if self.failures == 0 {
            defmt::info!("self-test passed");
        } else {
            defmt::error!("self-test FAILED: {} checks", self.failures);
        }
        // Lets the log out.
        Timer::after_millis(500).await;
        exit(self.failures == 0)
    }

    /// Every factory patch: a low note, a chord with the wheel and the pressure
    /// up, and silence after it.
    async fn factory_programs(&mut self) {
        for (program, factory) in (0..).zip(&FACTORY_PATCHES) {
            self.send(&[0xc0, program]).await;
            Timer::after_millis(50).await;
            self.meter.take();
            self.send(&[0x90, 36, 100]).await;
            Timer::after_millis(400).await;
            self.send(&[0x80, 36, 0]).await;
            for key in [48, 55, 60] {
                self.send(&[0x90, key, 127]).await;
            }
            self.send(&[0xb0, 1, 127]).await;
            self.send(&[0xd0, 100]).await;
            self.send(&[0xe0, 0, 100]).await;
            Timer::after_millis(800).await;
            let window = self.meter.take();
            for key in [48, 55, 60] {
                self.send(&[0x80, key, 0]).await;
            }
            self.send(&[0xb0, 121, 0]).await;
            let silent_after = self.wait_for_silence().await;
            log(factory.path, &window);
            self.check("in time", in_time(&window));
            self.check("finite", window.is_finite);
            self.check(
                "heard, and within full scale",
                (QUIETEST_PEAK..=1.0).contains(&window.peak),
            );
            self.check("silent after its keys", silent_after.is_some());
        }
    }

    /// Every factory patch's sequence, after a MIDI Start without a clock: each
    /// program takes over while the last one plays, with keys that transpose it
    /// or run its rows. Then silence after Stop.
    async fn sequences(&mut self) {
        self.send(&[0xfa]).await;
        for (program, factory) in (0..).zip(&FACTORY_PATCHES) {
            self.meter.take();
            self.send(&[0xc0, program]).await;
            for key in [48, 55, 63] {
                self.send(&[0x90, key, 127]).await;
            }
            Timer::after_secs(3).await;
            let window = self.meter.take();
            for key in [48, 55, 63] {
                self.send(&[0x80, key, 0]).await;
            }
            log(factory.path, &window);
            self.check("sequence: in time", in_time(&window));
            self.check(
                "sequence: finite, heard, and within full scale",
                window.is_finite && (QUIETEST_PEAK..=1.0).contains(&window.peak),
            );
        }
        self.send(&[0xfc]).await;
        let silent_after = self.wait_for_silence().await;
        self.check("sequence: silent after Stop", silent_after.is_some());
    }

    /// Saves under the heaviest sound, with knobs moving: no block is late, and
    /// what comes back is what was played.
    async fn storage(&mut self) {
        const SLOT: u8 = 3;
        self.send(&[0xc0, HEAVY_PROGRAM]).await;
        for key in [48, 55, 60] {
            self.send(&[0x90, key, 127]).await;
        }
        self.meter.take();
        let started = Instant::now();
        for count in 0..SAVES {
            self.send(&[0xb0, 70, count % 128]).await;
            self.send_store(count % 8).await;
        }
        self.wait_for_saves().await;
        let millis = started.elapsed().as_millis();
        let window = self.meter.take();
        log("saving", &window);
        defmt::info!("saving: {} patches in {} ms", SAVES, millis);
        self.check("saving: in time", in_time(&window));

        // The last one that went to the slot.
        let count = (0..SAVES).rev().find(|count| count % 8 == SLOT);
        let colour = count.map(|count| f32::from(count % 128) / 127.0);
        let stored = self.programs.patch(Program::User(SLOT));
        self.check(
            "saving: with the knob as it was",
            stored.map(|patch| patch.param(ParamId::ExciterColour)) == colour,
        );

        // Program changes to the user's bank, and a copy of what it plays.
        self.send(&[0xc0, 0]).await;
        self.send(&[0xb0, 0, 1]).await;
        self.send(&[0xc0, SLOT]).await;
        self.send_store(100).await;
        self.send(&[0xb0, 0, 0]).await;
        self.wait_for_saves().await;
        self.check(
            "saving: a user patch plays",
            stored.is_some() && self.programs.patch(Program::User(100)) == stored,
        );
        self.send(&[0xb0, 123, 0]).await;
        let silent_after = self.wait_for_silence().await;
        self.check("saving: silent after its keys", silent_after.is_some());
    }

    /// Notes and controllers as fast as they are taken, far more than the queue
    /// holds: none hangs.
    async fn flood(&mut self, name: &str, program: u8) {
        self.send(&[0xc0, program]).await;
        self.meter.take();
        let started = Instant::now();
        for count in 0..FLOOD_NOTES {
            let key = 30 + (count % 60) as u8;
            let value = (count % 128) as u8;
            self.send(&[0x90, key, 100]).await;
            self.send(&[0xe0, 0, value]).await;
            self.send(&[0xb0, 70 + (count % 10) as u8, value]).await;
            self.send(&[0x80, key, 0]).await;
        }
        let millis = started.elapsed().as_millis();
        let window = self.meter.take();
        self.send(&[0xb0, 121, 0]).await;
        let silent_after = self.wait_for_silence().await;
        log(name, &window);
        defmt::info!(
            "{=str}: {} MIDI messages in {} ms",
            name,
            4 * FLOOD_NOTES,
            millis
        );
        self.check("flood: in time", in_time(&window));
        self.check("flood: finite", window.is_finite);
        self.check("flood: no note hangs", silent_after.is_some());
    }

    /// Another program every 20 ms under held keys, with every knob moving: both
    /// engines of the voice run twice for most of the time.
    async fn changes(&mut self) {
        self.send(&[0x90, 48, 127]).await;
        self.meter.take();
        for count in 0..CHANGES {
            let program = (count * 7 % FACTORY_PATCHES.len() as u32) as u8;
            self.send(&[0xc0, program]).await;
            for step in 0..4 {
                let value = if step % 2 == 0 { 127 } else { 0 };
                for knob in 70..80 {
                    self.send(&[0xb0, knob, value]).await;
                }
                self.send(&[0x90, 36 + (count % 48) as u8, 127]).await;
                self.send(&[0x80, 36 + (count % 48) as u8, 0]).await;
                Timer::after_millis(5).await;
            }
        }
        let window = self.meter.take();
        self.send(&[0xb0, 123, 0]).await;
        let silent_after = self.wait_for_silence().await;
        log("changes", &window);
        self.check("changes: in time", in_time(&window));
        self.check("changes: finite", window.is_finite);
        self.check("changes: silent after its keys", silent_after.is_some());
    }

    /// After some seconds of a light program, three queues full of notes and knobs
    /// with changes to the heaviest program and to another one in them.
    async fn bursts(&mut self) {
        let mut worst = Window::EMPTY;
        for program in (0..FACTORY_PATCHES.len() as u8).filter(|program| *program != LIGHT_PROGRAM)
        {
            self.send(&[0xc0, LIGHT_PROGRAM]).await;
            self.send(&[0x90, 36, 127]).await;
            Timer::after_secs(4).await;
            self.meter.take();
            for count in 0..192 {
                match count {
                    48 => self.send(&[0xc0, HEAVY_PROGRAM]).await,
                    112 => self.send(&[0xc0, program]).await,
                    _ if count % 2 == 0 => self.send(&[0x90, 40 + count / 4, 127]).await,
                    _ => self.send(&[0xb0, 70 + count / 2 % 10, count % 128]).await,
                }
            }
            Timer::after_millis(100).await;
            let window = self.meter.take();
            defmt::info!(
                "burst to {}: {} cycles at worst",
                program,
                window.worst_cycles
            );
            worst.add(&window);
            self.send(&[0xb0, 120, 0]).await;
            self.send(&[0xb0, 121, 0]).await;
        }
        log("bursts", &worst);
        self.check("bursts: in time", in_time(&worst));
        self.check("bursts: finite", worst.is_finite);
    }

    /// All Sound Off cuts a note that the pedal holds.
    async fn panic(&mut self) {
        self.send(&[0xc0, RINGING_PROGRAM]).await;
        self.send(&[0xb0, 64, 127]).await;
        self.send(&[0x90, 48, 127]).await;
        self.send(&[0x80, 48, 0]).await;
        Timer::after_millis(200).await;
        self.meter.take();
        Timer::after_millis(50).await;
        let before = self.meter.take();
        self.send(&[0xb0, 120, 0]).await;
        self.send(&[0xb0, 121, 0]).await;
        Timer::after_millis(20).await;
        self.meter.take();
        Timer::after_millis(50).await;
        let after = self.meter.take();
        defmt::info!("panic: peak {} before, {} after", before.peak, after.peak);
        self.check(
            "panic: the pedal held the note",
            before.peak > QUIETEST_PEAK,
        );
        self.check(
            "panic: silent at once",
            after.peak == 0.0 && !after.is_sounding,
        );
    }

    /// An arpeggio takes the tempo of MIDI clock, and its own when that stops.
    async fn clock(&mut self) {
        self.send(&[0xc0, ARP_PROGRAM]).await;
        self.send(&[0x90, 48, 127]).await;
        Timer::after_millis(100).await;
        self.meter.take();
        Timer::after_millis(20).await;
        let own = self.meter.take().tempo_bpm;
        let mut ticks = Ticker::every(Duration::from_micros((60e6 / 24.0 / CLOCK_BPM) as u64));
        for _ in 0..150 {
            ticks.next().await;
            self.send(&[0xf8]).await;
        }
        let window = self.meter.take();
        Timer::after_millis(700).await;
        self.meter.take();
        Timer::after_millis(500).await;
        let alone = self.meter.take();
        self.send(&[0x80, 48, 0]).await;
        let silent_after = self.wait_for_silence().await;
        defmt::info!(
            "clock: {} BPM of its own, {} with a clock at {}, {} after it",
            own,
            window.tempo_bpm,
            CLOCK_BPM,
            alone.tempo_bpm
        );
        self.check(
            "clock: followed",
            (window.tempo_bpm - CLOCK_BPM).abs() < 1.0,
        );
        self.check("clock: let go", alone.tempo_bpm == own);
        self.check(
            "clock: the arpeggio goes on alone",
            alone.peak > QUIETEST_PEAK,
        );
        self.check("clock: silent after its keys", silent_after.is_some());
    }

    /// Walks the panel through every view and tab while the heaviest program
    /// plays, as the encoders would, and saves and starts over from it.
    #[cfg(feature = "screen")]
    async fn screen(&mut self, inputs: &InputQueue) {
        /// A slot nothing else here uses.
        const SLOT: u8 = 50;
        /// Rows of the list from the first factory patch to that slot.
        const ROWS_TO_SLOT: i8 = (FACTORY_PATCHES.len() + SLOT as usize) as i8;
        /// The factory patch that the panel loads.
        const LOADED: i8 = 7;

        self.send(&[0xc0, 0]).await;
        Timer::after_millis(200).await;
        self.meter.take();
        let frames = FRAMES.load(Ordering::Relaxed);
        self.check("screen: drawn at the start", frames > 0);

        // A knob of the panel reaches the sound: Exciter's second, then Save
        // into an empty slot.
        jump(inputs, 1).await;
        turn_to_first_tab(inputs).await;
        input(inputs, Input::ValueSpin(1, 20, 4)).await;
        jump(inputs, 0).await;
        input(inputs, Input::Turn(ROWS_TO_SLOT)).await;
        push(inputs, 1).await;
        push(inputs, 1).await;
        self.wait_for_saves().await;
        let saved = self.programs.patch(Program::User(SLOT));
        self.check(
            "screen: a knob turned and saved",
            saved.is_some_and(|patch| patch != FACTORY_PATCHES[0].patch),
        );
        // Init, and save that over the same slot.
        push(inputs, 2).await;
        push(inputs, 1).await;
        push(inputs, 1).await;
        self.wait_for_saves().await;
        let init = self.programs.patch(Program::User(SLOT));
        self.check("screen: init and saved", init == Some(Patch::DEFAULT));
        // Load a factory patch with a click, and save that to see that it plays.
        input(inputs, Input::Turn(LOADED - ROWS_TO_SLOT)).await;
        click(inputs).await;
        input(inputs, Input::Turn(ROWS_TO_SLOT - LOADED)).await;
        push(inputs, 1).await;
        push(inputs, 1).await;
        self.wait_for_saves().await;
        let loaded = self.programs.patch(Program::User(SLOT));
        self.check(
            "screen: a program loaded",
            loaded == Some(FACTORY_PATCHES[LOADED as usize].patch),
        );

        // The longest of the walk alone. A frame can still wait for an erase, as
        // the program for the next start is written.
        WORST_FRAME_MICROS.store(0, Ordering::Relaxed);
        for key in [48, 55, 60] {
            self.send(&[0x90, key, 127]).await;
        }
        for round in 0..3 {
            self.send(&[0xc0, HEAVY_PROGRAM]).await;
            // Every tab: its knobs both ways, its keys, and its list or More.
            jump(inputs, 1).await;
            turn_to_first_tab(inputs).await;
            for _tab in 0..10 {
                for column in 0..4 {
                    input(inputs, Input::ValueTurn(column, 3)).await;
                    input(inputs, Input::ValueTurn(column, -3)).await;
                }
                push(inputs, 0).await;
                input(inputs, Input::Turn(1)).await;
                push(inputs, 0).await;
                push(inputs, 1).await;
                for column in 0..4 {
                    input(inputs, Input::ValueTurn(column, 2)).await;
                }
                push(inputs, 1).await;
                input(inputs, Input::Turn(1)).await;
            }
            // The list of patches, down and up, then a load of where it stops.
            jump(inputs, 0).await;
            for _ in 0..30 {
                input(inputs, Input::Turn(if round % 2 == 0 { 1 } else { -1 })).await;
            }
            click(inputs).await;
            // The mod matrix: every route.
            jump(inputs, 2).await;
            for _ in 0..8 {
                input(inputs, Input::Turn(1)).await;
                input(inputs, Input::ValueTurn(2, 4)).await;
            }
            // The menu, over the busiest page.
            jump(inputs, 3).await;
            input(inputs, Input::Press).await;
            input(inputs, Input::Hold).await;
            input(inputs, Input::Release).await;
            input(inputs, Input::Turn(1)).await;
            input(inputs, Input::Turn(-1)).await;
            input(inputs, Input::Press).await;
            input(inputs, Input::Release).await;
        }
        let window = self.meter.take();
        let drawn = FRAMES.load(Ordering::Relaxed) - frames;
        for key in [48, 55, 60] {
            self.send(&[0x80, key, 0]).await;
        }
        self.send(&[0xb0, 120, 0]).await;
        self.send(&[0xb0, 121, 0]).await;
        log("screen", &window);
        defmt::info!(
            "screen: {} frames, the longest {} us",
            drawn,
            WORST_FRAME_MICROS.load(Ordering::Relaxed)
        );
        self.check("screen: drawing", drawn > 200);
        self.check("screen: in time", in_time(&window));
    }

    /// Sends one MIDI message the way the USB task does.
    async fn send(&mut self, message: &[u8]) {
        let mut packet = [message[0] >> 4, 0, 0, 0];
        for (byte, packed) in message.iter().zip(&mut packet[1..]) {
            *packed = *byte;
        }
        self.send_packet(packet).await;
    }

    /// Sends the SysEx message that stores the sound.
    async fn send_store(&mut self, slot: u8) {
        for packet in [
            [0x04, 0xf0, 0x7d, b'C'],
            [0x04, b'H', 0x01, slot],
            [0x05, 0xf7, 0, 0],
        ] {
            self.send_packet(packet).await;
        }
    }

    async fn send_packet(&mut self, packet: [u8; 4]) {
        let (events, programs) = (self.events, self.programs);
        let room = || has_room(&packet, events, programs);
        if !room() && !wait_for_room(&room).await {
            self.check("events are taken", false);
        }
        self.decoder.handle(MidiEventPacket::new(packet));
    }

    async fn wait_for_saves(&mut self) {
        while self.programs.unfinished_saves() > 0 {
            Timer::after_millis(1).await;
        }
    }

    /// Returns how long it took, or `None` if something still sounds.
    async fn wait_for_silence(&mut self) -> Option<Duration> {
        let started = Instant::now();
        while started.elapsed() < SILENCE_LIMIT {
            Timer::after_millis(50).await;
            let window = self.meter.take();
            if !window.is_sounding && window.peak == 0.0 {
                return Some(started.elapsed());
            }
        }
        // For the next check.
        self.send(&[0xb0, 120, 0]).await;
        None
    }

    fn check_stack(&mut self, when: &str) {
        let (size, peak) = (stack::size_bytes(), stack::peak_bytes());
        defmt::info!(
            "stack, {=str}: {} of {} bytes used, {} free",
            when,
            peak,
            size,
            size - peak
        );
        self.check(
            "stack to spare",
            (size - peak) * 100 >= size * FREE_STACK_PERCENT,
        );
    }

    fn check(&mut self, what: &str, passed: bool) {
        if !passed {
            defmt::error!("check failed: {=str}", what);
            self.failures += 1;
        }
    }
}

/// Puts one input where the encoders do, and leaves the screen time for it.
#[cfg(feature = "screen")]
async fn input(inputs: &InputQueue, input: Input) {
    inputs.send(input).await;
    Timer::after_millis(30).await;
}

/// The push of value encoder `column`.
#[cfg(feature = "screen")]
async fn push(inputs: &InputQueue, column: usize) {
    input(inputs, Input::ValuePress(column)).await;
    input(inputs, Input::ValueRelease(column)).await;
}

/// The push of the control encoder.
#[cfg(feature = "screen")]
async fn click(inputs: &InputQueue) {
    input(inputs, Input::Press).await;
    input(inputs, Input::Release).await;
}

/// Shift and the push of value encoder `column`: Patches, Parameters, Mod Matrix
/// and the MISC tab.
#[cfg(feature = "screen")]
async fn jump(inputs: &InputQueue, column: usize) {
    input(inputs, Input::Shift(true)).await;
    input(inputs, Input::ValuePress(column)).await;
    input(inputs, Input::Shift(false)).await;
}

#[cfg(feature = "screen")]
async fn turn_to_first_tab(inputs: &InputQueue) {
    input(inputs, Input::Turn(-20)).await;
}

/// CRC-32 of all 8 MiB.
fn checksum(chip: &RefCell<QspiFlash>) -> u32 {
    let mut crc = Crc32::new();
    let mut page = [0; PAGE_SIZE];
    for address in (0..SIZE_BYTES).step_by(PAGE_SIZE) {
        // The address is inside the chip.
        let _ = chip.borrow_mut().read(address, &mut page);
        crc.update(&page);
    }
    crc.finish()
}

/// How much of the region for user patches is empty in the real flash.
fn log_region(chip: &RefCell<QspiFlash>) {
    let (mut erased, mut used) = (0, 0);
    let mut page = [0; PAGE_SIZE];
    for sector in (CHIMERA_REGION.start..CHIMERA_REGION.end).step_by(SECTOR_SIZE) {
        let is_erased = (0..SECTOR_SIZE as u32).step_by(PAGE_SIZE).all(|offset| {
            chip.borrow_mut().read(sector + offset, &mut page).is_ok()
                && page.iter().all(|byte| *byte == 0xff)
        });
        if is_erased {
            erased += 1;
        } else {
            used += 1;
            defmt::info!("sector {:#x} starts with {=[u8]:02x}", sector, page[..16]);
        }
    }
    defmt::info!(
        "region for user patches: {} sectors erased, {} with data",
        erased,
        used
    );
}

/// Whether every block was in time, and within the audio task's share of it.
fn in_time(window: &Window) -> bool {
    window.blocks > 0 && window.xruns == 0 && window.worst_cycles <= MOST_CYCLES
}

/// Ends the run of a debug probe, by the semihosting call `SYS_EXIT`. Without
/// one it stays here.
fn exit(passed: bool) -> ! {
    const SYS_EXIT: u32 = 0x18;
    const APPLICATION_EXIT: u32 = 0x20026;
    const RUN_TIME_ERROR: u32 = 0x20023;
    let reason = if passed {
        APPLICATION_EXIT
    } else {
        RUN_TIME_ERROR
    };
    loop {
        if cortex_m::peripheral::DCB::is_debugger_attached() {
            // SAFETY: the debugger takes the call and touches no memory.
            unsafe {
                core::arch::asm!(
                    "bkpt 0xab",
                    inout("r0") SYS_EXIT => _,
                    in("r1") reason,
                    options(nostack)
                );
            }
        }
        cortex_m::asm::wfi();
    }
}
