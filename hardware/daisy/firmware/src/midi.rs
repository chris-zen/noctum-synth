//! USB-MIDI transport and its application-facing event boundary.

use embassy_daisy::usb::{
    Builder, Config, EndpointError, Suspension,
    midi::{Decoder, MessageHandler, MidiClass, MidiEventHandler, MidiEventPacket},
};
use embassy_executor::{InterruptExecutor, SendSpawner};
use embassy_stm32::interrupt;

use noctum_hesper::instrument::midi::PROGRAM_DATA_SYSEX_LEN;
use noctum_hesper_panel::UiStatus as HesperStatus;
use noctum_panel::UiStatus;

use crate::{
    audio::{ControlQueue, PerformanceQueue},
    program::ProgramStorageQueue,
    program_queue::ProgramQueue,
    synth::SynthMidiHandler,
};

// Use the larger stored-program envelope even though the firmware currently
// applies only Program Edit Buffer dumps. This keeps transport assembly
// independent of the Rev2 command decoded at the application boundary.
const SYSEX_CAPACITY: usize = PROGRAM_DATA_SYSEX_LEN;

/// Temporary USB vendor ID used only for local development.
///
/// This identity is not globally assigned and must be replaced before any
/// firmware or hardware is distributed.
pub const DEVELOPMENT_VID: u16 = 0xc0de;

/// Temporary USB product ID used only for local development.
pub const DEVELOPMENT_PID: u16 = 0xcafe;

const MANUFACTURER: &str = "chris-zen";
const PRODUCT: &str = "Noctum (development)";
const CONTROL_BUFFER_SIZE: usize = 128;
/// Room every queue keeps before the reader decodes one more USB-MIDI event.
/// One event yields at most one control or performance command (two for safety),
/// one storage request, or one patch.
const EVENT_ROOM: usize = 2;
/// Longest wait for room before an event is decoded anyway (and may be dropped):
/// a liveness guard for a consumer that stopped, longer than a flash save.
const ROOM_WAIT_LIMIT_MS: u64 = 5_000;

static EXECUTOR: InterruptExecutor = InterruptExecutor::new();

/// What tells the computer one instrument from another. Constants, so that they
/// take no room in the task.
pub(crate) trait UsbIdentity {
    const PRODUCT_ID: u16;
    /// At most 63 characters, or [`CONTROL_BUFFER_SIZE`] is too small.
    const PRODUCT: &'static str;
}

struct HesperIdentity;

impl UsbIdentity for HesperIdentity {
    const PRODUCT_ID: u16 = DEVELOPMENT_PID;
    const PRODUCT: &'static str = PRODUCT;
}

pub fn spawn(
    resources: embassy_daisy::usb::UsbResources,
    controls: &'static ControlQueue,
    performance: &'static PerformanceQueue,
    programs: &'static ProgramQueue,
    storage: &'static ProgramStorageQueue,
    initial_bank: u8,
    indicator: crate::indicator::Sender<'static>,
    audio_buffer: &'static crate::usb_audio::UsbAudioBuffer,
    ui: &'static HesperStatus,
) -> Result<SendSpawner, embassy_executor::SpawnError> {
    let spawner = EXECUTOR.start(interrupt::I2C4_ER);
    spawner.spawn(run_task(
        resources,
        controls,
        performance,
        programs,
        storage,
        initial_bank,
        indicator,
        audio_buffer,
        ui,
    )?);
    Ok(spawner)
}

#[embassy_executor::task]
async fn run_task(
    resources: embassy_daisy::usb::UsbResources,
    controls: &'static ControlQueue,
    performance: &'static PerformanceQueue,
    programs: &'static ProgramQueue,
    storage: &'static ProgramStorageQueue,
    initial_bank: u8,
    indicator: crate::indicator::Sender<'static>,
    audio_buffer: &'static crate::usb_audio::UsbAudioBuffer,
    ui: &'static HesperStatus,
) -> ! {
    let handler = SynthMidiHandler::new(
        controls,
        performance,
        programs,
        indicator,
        storage,
        initial_bank,
        ui,
    );
    let room = |_: &MidiEventPacket| {
        performance.free() >= EVENT_ROOM
            && controls.free() >= EVENT_ROOM
            && storage.free_capacity() >= 1
            && programs.free_capacity() >= 1
    };
    run::<HesperIdentity, _>(resources, handler, room, audio_buffer, ui).await
}

/// Holds the USB OUT endpoint (the host sees NAKs) until every queue has room.
///
/// Returns `false` when the guard expired: the consumer is considered stalled
/// and later events are decoded without waiting until room appears again.
pub(crate) async fn wait_for_room(room: &impl Fn() -> bool) -> bool {
    use embassy_futures::select::{Either, select};
    use embassy_time::{Duration, Instant, Timer};

    let deadline = Instant::now() + Duration::from_millis(ROOM_WAIT_LIMIT_MS);
    while !room() {
        if let Either::Second(()) =
            select(crate::audio::QUEUE_SPACE.wait(), Timer::at(deadline)).await
        {
            return false;
        }
    }
    true
}

/// The USB device: MIDI in, each event passed to `handler` once there is `room`
/// for it, and the audio of `audio_buffer`.
pub(crate) async fn run<I, H>(
    resources: embassy_daisy::usb::UsbResources,
    handler: H,
    room: impl Fn(&MidiEventPacket) -> bool,
    audio_buffer: &'static crate::usb_audio::UsbAudioBuffer,
    ui: &'static UiStatus,
) -> !
where
    I: UsbIdentity,
    H: MessageHandler,
{
    use embassy_daisy::usb::audio::{
        AudioConfig, Channel, HostBinding, InputTerminalType, Microphone, SampleWidth,
        State as AudioState,
    };
    use embassy_futures::{
        join::join3,
        select::{Either, select},
    };

    let mut endpoint_out_buffer = [0u8; 256];
    let driver = resources.driver(&mut endpoint_out_buffer);

    let mut config = Config::new(DEVELOPMENT_VID, I::PRODUCT_ID);
    // Embassy enables interface association descriptors by default. The USB-IF
    // IAD convention requires this class triplet on the device descriptor;
    // MidiClass supplies the Audio/MIDI class values on its own interfaces.
    // Keep IAD mode for the separate MIDI and audio functions. Together they
    // consume Embassy USB's four default interface slots; another function
    // must raise the max_interface_count compile-time setting.
    config.device_class = 0xef;
    config.device_sub_class = 0x02;
    config.device_protocol = 0x01;
    config.manufacturer = Some(MANUFACTURER);
    config.product = Some(I::PRODUCT);
    config.serial_number = None;
    config.device_release = if cfg!(feature = "usb-audio-raw-test") {
        0x00f0
    } else {
        0x0025
    };
    config.max_power = 100;
    config.max_packet_size_0 = 64;

    let mut config_descriptor = [0u8; 512];
    let mut bos_descriptor = [0u8; 256];
    let mut msos_descriptor = [];
    // String descriptors are UTF-16LE with a two-byte header. Keep enough
    // room for the complete product string, not only an EP0 packet.
    let mut control_buffer = [0u8; CONTROL_BUFFER_SIZE];

    let suspension = Suspension::new();
    let mut suspension_handler = &suspension;

    // Class state must outlive the builder because the builder stores its
    // control handler until `build` transfers that handler into the device.
    let mut audio_state = AudioState::new();
    let audio_sample_rates = [crate::usb_audio::SAMPLE_RATE_HZ as u32];
    let audio_channels = [Channel::LeftFront, Channel::RightFront];
    let audio_config = AudioConfig::new(
        crate::usb_audio::MAX_PACKET_BYTES as u16,
        SampleWidth::Bits24,
        &audio_sample_rates,
        &audio_channels,
        InputTerminalType::LineConnector,
        if cfg!(feature = "usb-audio-raw-test") {
            HostBinding::VendorSpecific
        } else {
            HostBinding::AudioClass
        },
    );
    let mut builder = Builder::new(
        driver,
        config,
        &mut config_descriptor,
        &mut bos_descriptor,
        &mut msos_descriptor,
        &mut control_buffer,
    );
    builder.handler(&mut suspension_handler);
    let mut class = MidiClass::new(&mut builder, 1, 1, 64);
    let mut audio_stream = match audio_config {
        Ok(config) => Some(Microphone::new(&mut builder, &mut audio_state, config)),
        Err(error) => {
            crate::diagnostics::emit(crate::diagnostics::Event::UsbAudioConfigurationInvalid {
                reason: error.category(),
            });
            None
        }
    };
    let mut device = builder.build();

    let device_fut = device.run();
    let receive_fut = async {
        let mut decoder = Decoder::<_, SYSEX_CAPACITY>::new(handler);
        let mut packet = [0u8; 64];
        let mut consumer_stalled = false;
        loop {
            class.wait_connection().await;
            decoder.reset();
            suspension.forget();
            ui.set_midi_connected(true);
            crate::diagnostics::emit(crate::diagnostics::Event::UsbMidiConnected);

            loop {
                // What has arrived comes first: it was sent before the bus fell
                // silent.
                let read = select(class.read_packet(&mut packet), suspension.wait());
                let received = match read.await {
                    Either::First(received) => received,
                    Either::Second(()) => {
                        decoder.disconnected();
                        continue;
                    }
                };
                match received {
                    Ok(length) => {
                        ui.midi_activity();
                        let complete = length - length % 4;
                        for event in packet[..complete].chunks_exact(4) {
                            let event =
                                MidiEventPacket::new([event[0], event[1], event[2], event[3]]);
                            let room = || room(&event);
                            if room() {
                                consumer_stalled = false;
                            } else if !consumer_stalled && !wait_for_room(&room).await {
                                consumer_stalled = true;
                            }
                            decoder.handle(event);
                        }
                        let trailing = length - complete;
                        if trailing != 0 {
                            crate::diagnostics::emit(
                                crate::diagnostics::Event::UsbMidiTrailingBytes {
                                    count: trailing as u8,
                                },
                            );
                        }
                    }
                    Err(EndpointError::Disabled) => {
                        decoder.disconnected();
                        ui.set_midi_connected(false);
                        crate::diagnostics::emit(crate::diagnostics::Event::UsbMidiDisconnected);
                        break;
                    }
                    Err(EndpointError::BufferOverflow) => {
                        decoder.reset();
                        crate::diagnostics::emit(crate::diagnostics::Event::UsbMidiBufferOverflow);
                        break;
                    }
                }
            }
        }
    };

    let audio_fut = async {
        match audio_stream.as_mut() {
            Some(stream) => crate::usb_audio::run(stream, audio_buffer, ui).await,
            None => core::future::pending().await,
        }
    };
    join3(device_fut, receive_fut, audio_fut).await;
    unreachable!()
}

// I2C4 is not used by the Daisy BSP. Its error vector is reserved as a
// software-pended executor below deadline-critical audio but above thread-mode
// diagnostics and UI work.
#[allow(non_snake_case)]
#[unsafe(no_mangle)]
unsafe extern "C" fn I2C4_ER() {
    unsafe { EXECUTOR.on_interrupt() }
}

#[cfg(test)]
mod tests {
    use super::{CONTROL_BUFFER_SIZE, PRODUCT, SYSEX_CAPACITY};
    use embassy_daisy::usb::midi::{
        DecodeError, Decoder, MessageHandler, MidiEventHandler, MidiEventPacket, dispatch_events,
    };
    use noctum_hesper::instrument::midi::{PROGRAM_EDIT_BUFFER_SYSEX_LEN, encode};

    #[derive(Default)]
    struct Collector {
        events: std::vec::Vec<MidiEventPacket>,
    }

    impl MidiEventHandler for Collector {
        fn handle(&mut self, event: MidiEventPacket) {
            self.events.push(event);
        }
    }

    #[derive(Default)]
    struct DecodedCollector {
        messages: std::vec::Vec<(u8, std::vec::Vec<u8>)>,
        errors: std::vec::Vec<(u8, DecodeError)>,
    }

    impl MessageHandler for DecodedCollector {
        fn handle_message(&mut self, cable: u8, message: &[u8]) {
            self.messages.push((cable, message.to_vec()));
        }

        fn decode_error(&mut self, cable: u8, error: DecodeError) {
            self.errors.push((cable, error));
        }

        fn handle_sysex(&mut self, cable: u8, message: &[u8]) {
            self.messages.push((cable, message.to_vec()));
        }
    }

    #[test]
    fn event_exposes_header_and_midi_bytes() {
        let event = MidiEventPacket::new([0x19, 0x90, 60, 100]);
        assert_eq!(event.cable_number(), 1);
        assert_eq!(event.code_index_number(), 9);
        assert_eq!(event.midi_bytes(), [0x90, 60, 100]);
    }

    #[test]
    fn dispatches_complete_events_and_reports_trailing_bytes() {
        let mut collector = Collector::default();
        let trailing = dispatch_events(
            &[0x09, 0x90, 60, 100, 0x08, 0x80, 60, 0, 0xff],
            &mut collector,
        );
        assert_eq!(collector.events.len(), 2);
        assert_eq!(collector.events[0].as_bytes(), &[0x09, 0x90, 60, 100]);
        assert_eq!(collector.events[1].as_bytes(), &[0x08, 0x80, 60, 0]);
        assert_eq!(trailing, 1);
    }

    #[test]
    fn control_buffer_holds_longest_string_descriptor() {
        let descriptor_length = 2 + PRODUCT.encode_utf16().count() * 2;
        assert!(descriptor_length <= CONTROL_BUFFER_SIZE);
    }

    #[test]
    fn decoder_uses_cin_message_lengths() {
        let mut decoder = Decoder::<_, SYSEX_CAPACITY>::new(DecodedCollector::default());
        decoder.handle(MidiEventPacket::new([0x09, 0x90, 60, 100]));
        decoder.handle(MidiEventPacket::new([0x0c, 0xc0, 12, 0]));

        assert_eq!(
            decoder.handler().messages,
            [(0, std::vec![0x90, 60, 100]), (0, std::vec![0xc0, 12])]
        );
        assert!(decoder.handler().errors.is_empty());
    }

    #[test]
    fn decoder_reassembles_fragmented_sysex() {
        let mut decoder = Decoder::<_, SYSEX_CAPACITY>::new(DecodedCollector::default());
        decoder.handle(MidiEventPacket::new([0x04, 0xf0, 0x7e, 0x7f]));
        decoder.handle(MidiEventPacket::new([0x04, 0x06, 0x01, 0x02]));
        decoder.handle(MidiEventPacket::new([0x06, 0x03, 0xf7, 0]));

        assert_eq!(
            decoder.handler().messages,
            [(0, std::vec![0xf0, 0x7e, 0x7f, 0x06, 0x01, 0x02, 0x03, 0xf7])]
        );
        assert!(decoder.handler().errors.is_empty());
    }

    #[test]
    fn decoder_preserves_sysex_around_realtime_clock() {
        let mut decoder = Decoder::<_, SYSEX_CAPACITY>::new(DecodedCollector::default());
        decoder.handle(MidiEventPacket::new([0x04, 0xf0, 0x7e, 0x7f]));
        decoder.handle(MidiEventPacket::new([0x0f, 0xf8, 0, 0]));
        decoder.handle(MidiEventPacket::new([0x06, 0x01, 0xf7, 0]));

        assert_eq!(
            decoder.handler().messages,
            [
                (0, std::vec![0xf8]),
                (0, std::vec![0xf0, 0x7e, 0x7f, 0x01, 0xf7])
            ]
        );
        assert!(decoder.handler().errors.is_empty());
    }

    #[test]
    fn decoder_reassembles_full_rev2_edit_buffer() {
        let mut message = [0_u8; PROGRAM_EDIT_BUFFER_SYSEX_LEN];
        encode::program_edit_buffer(
            &noctum_hesper::instrument::StoredProgram::default(),
            &mut message,
        )
        .unwrap();
        let mut decoder = Decoder::<_, SYSEX_CAPACITY>::new(DecodedCollector::default());
        let complete = message.len() - 1;
        for chunk in message[..complete].chunks_exact(3) {
            decoder.handle(MidiEventPacket::new([0x04, chunk[0], chunk[1], chunk[2]]));
        }
        decoder.handle(MidiEventPacket::new([0x05, 0xf7, 0, 0]));

        assert_eq!(decoder.handler().messages, [(0, message.to_vec())]);
        assert!(decoder.handler().errors.is_empty());
    }

    #[test]
    fn decoder_waits_for_detached_f7_after_usb_end_marker() {
        let mut message = [0_u8; PROGRAM_EDIT_BUFFER_SYSEX_LEN];
        encode::program_edit_buffer(
            &noctum_hesper::instrument::StoredProgram::default(),
            &mut message,
        )
        .unwrap();
        let mut decoder = Decoder::<_, SYSEX_CAPACITY>::new(DecodedCollector::default());
        let chunks = message[..message.len() - 1].chunks_exact(3);
        let chunk_count = chunks.len();
        for (index, chunk) in chunks.enumerate() {
            let cin = if index + 1 == chunk_count { 0x07 } else { 0x04 };
            decoder.handle(MidiEventPacket::new([cin, chunk[0], chunk[1], chunk[2]]));
        }

        assert!(decoder.handler().messages.is_empty());
        assert!(decoder.handler().errors.is_empty());

        // The detached terminator completes the still-active assembly.
        decoder.handle(MidiEventPacket::new([0x0f, 0xf7, 0, 0]));

        assert_eq!(decoder.handler().messages, [(0, message.to_vec())]);
        assert!(decoder.handler().errors.is_empty());
    }

    #[test]
    fn decoder_keeps_single_cin_f_data_byte_in_active_sysex() {
        let mut message = [0_u8; PROGRAM_EDIT_BUFFER_SYSEX_LEN];
        encode::program_edit_buffer(
            &noctum_hesper::instrument::StoredProgram::default(),
            &mut message,
        )
        .unwrap();
        let mut decoder = Decoder::<_, SYSEX_CAPACITY>::new(DecodedCollector::default());

        decoder.handle(MidiEventPacket::new([
            0x04, message[0], message[1], message[2],
        ]));
        decoder.handle(MidiEventPacket::new([0x0f, message[3], 0, 0]));
        let chunks = message[4..].chunks_exact(3);
        let chunk_count = chunks.len();
        for (index, chunk) in chunks.enumerate() {
            let cin = if index + 1 == chunk_count { 0x07 } else { 0x04 };
            decoder.handle(MidiEventPacket::new([cin, chunk[0], chunk[1], chunk[2]]));
        }

        assert_eq!(decoder.handler().messages, [(0, message.to_vec())]);
        assert!(decoder.handler().errors.is_empty());
    }
}
