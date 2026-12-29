//! Where a MIDI message goes: what the selected instrument hears of it, and what is
//! passed on to the hardware on its output.
//!
//! [`route`] decides both from the message, who sent it and the settings, and does
//! nothing else, so it can be asked on the thread of a port and tested without one.
//! What differs between instruments is in [`Listening`], which each gives of itself.

use noctum_core::midi::clock::MidiClockMode;

const CHANNEL_MASK: u8 = 0x0f;

/// Who sent a message.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sender {
    /// A keyboard, a controller, a computer: a port that is no synth's own input.
    Controller,
    /// The hardware of the selected instrument, by its own input.
    OwnSynth,
    /// The hardware of another instrument, by its own input.
    OtherSynth,
}

/// What the user chose for an input.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct InputSwitches {
    /// Its notes, wheels and controllers are heard.
    pub control: bool,
    /// Its programs are loaded: Bank Select, Program Change and SysEx.
    pub patches: bool,
    /// What it sends goes to the MIDI output too.
    pub forward: bool,
    /// It is the clock source.
    pub clock: bool,
    /// The channel it listens to, from 0, or every channel.
    pub channel: Option<u8>,
}

/// How an instrument takes MIDI.
#[derive(Clone, Copy)]
pub struct Listening {
    /// The channels of its parts, if it says itself which channels it plays from.
    /// Those of the inputs do not count then.
    pub parts: Option<PartChannels>,
    /// Whether a SysEx message is one that its hardware reads.
    pub is_own_sysex: fn(&[u8]) -> bool,
}

/// Channels next to each other, one for each part of an instrument. The one after
/// channel 16 is channel 1.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PartChannels {
    /// The channel of the first part, from 0.
    pub first: u8,
    pub count: u8,
}

impl PartChannels {
    fn part_on(self, channel: u8) -> Option<u8> {
        let part = channel.wrapping_sub(self.first) & CHANNEL_MASK;
        (part < self.count).then_some(part)
    }
}

/// What becomes of a message.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Route {
    /// What the selected instrument hears it as, if it does.
    pub heard: Option<Heard>,
    /// How it goes out on the MIDI output, if it does.
    pub sent: Option<Sent>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Heard {
    /// Timing Clock, Start, Continue or Stop.
    Clock,
    /// It chooses or brings a program: Bank Select, Program Change or SysEx.
    Patches,
    /// A note, a wheel, a pedal or another controller.
    Control,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Sent {
    AsItIs,
    /// A channel message, moved to this channel, from 0.
    OnChannel(u8),
}

/// Decides where `message` goes. `input` is where it came in, `instrument` the
/// selected one, `output_channel` the channel of its output, from 0; more parts than
/// one are sent on the channels after it.
pub fn route(
    message: &[u8],
    sender: Sender,
    input: InputSwitches,
    instrument: Listening,
    output_channel: u8,
    clock_mode: MidiClockMode,
) -> Route {
    // Sent back, a synth would play everything twice.
    let forward = input.forward && sender != Sender::OwnSynth;
    let other_synth = sender == Sender::OtherSynth;
    match message {
        [status @ 0x80..=0xef, ..] => {
            let channel = status & CHANNEL_MASK;
            let part = match instrument.parts {
                Some(parts) => parts.part_on(channel),
                None => {
                    let listens = input.channel.is_none_or(|wanted| wanted == channel);
                    listens.then_some(0)
                }
            };
            let Some(part) = part else {
                return Route::default();
            };
            // Its knobs and programs mean something else here.
            if other_synth && !is_playing(message) {
                return Route::default();
            }
            let heard = if chooses_program(message) {
                input.patches.then_some(Heard::Patches)
            } else {
                input.control.then_some(Heard::Control)
            };
            let channel = output_channel.wrapping_add(part) & CHANNEL_MASK;
            Route {
                heard,
                sent: forward.then_some(Sent::OnChannel(channel)),
            }
        }
        [0xf8 | 0xfa..=0xfc, ..] if input.clock => Route {
            heard: clock_mode.receives_clock().then_some(Heard::Clock),
            // As the master, the app sends a clock of its own.
            sent: (forward && clock_mode != MidiClockMode::Master).then_some(Sent::AsItIs),
        },
        [0xf8 | 0xfa..=0xfc, ..] => Route::default(),
        _ if other_synth => Route::default(),
        [0xf0, ..] => Route {
            heard: input.patches.then_some(Heard::Patches),
            sent: (forward && (instrument.is_own_sysex)(message)).then_some(Sent::AsItIs),
        },
        [0xf1..=0xff, ..] => Route {
            heard: None,
            sent: forward.then_some(Sent::AsItIs),
        },
        // Nothing, or the middle of a message whose beginning is not here.
        _ => Route::default(),
    }
}

/// Whether a channel message means the same to every instrument: a note, pitch bend,
/// pressure, the modulation wheel or the sustain pedal.
fn is_playing(message: &[u8]) -> bool {
    matches!(
        message,
        [0x80..=0xaf | 0xd0..=0xef, ..] | [0xb0..=0xbf, 1 | 64, _]
    )
}

/// Whether a channel message takes part in choosing a program: Bank Select, as CC 0
/// or CC 32, or Program Change.
fn chooses_program(message: &[u8]) -> bool {
    matches!(message, [0xb0..=0xbf, 0 | 32, _] | [0xc0..=0xcf, _])
}

/// A test for each row of the table in the user's guide, `docs/user/src/apps/desktop.md`.
/// Two made up synths stand for the instruments.
#[cfg(test)]
mod tests {
    use super::*;

    const NOTE: &[u8] = &[0x90, 60, 100];
    const ITS_SYSEX: &[u8] = &[0xf0, 0x11, 1, 2, 0xf7];
    const OTHER_SYSEX: &[u8] = &[0xf0, 0x22, 1, 2, 0xf7];
    const IDENTITY_REQUEST: &[u8] = &[0xf0, 0x7e, 0x7f, 6, 1, 0xf7];
    const CLOCK: [&[u8]; 4] = [&[0xf8], &[0xfa], &[0xfb], &[0xfc]];
    const NOWHERE: Route = Route {
        heard: None,
        sent: None,
    };

    #[test]
    fn a_forwarded_channel_message_moves_to_the_channel_of_the_output() {
        let setup = Setup {
            output_channel: 4,
            ..Setup::default()
        };
        for status in [0x80, 0x90, 0xa0, 0xb0, 0xe0] {
            for channel in 0..16 {
                let route = setup.route(&[status | channel, 7, 100]);
                assert_eq!(route, on_channel(Heard::Control, 4), "{status:x} {channel}");
            }
        }
        assert_eq!(setup.route(&[0xd9, 90]), on_channel(Heard::Control, 4));
        assert_eq!(setup.route(&[0xc9, 3]), on_channel(Heard::Patches, 4));

        // Control and Patches are about the app, not about what is passed on.
        let mut deaf = setup;
        (deaf.input.control, deaf.input.patches) = (false, false);
        for message in [NOTE, &[0xc9, 3]] {
            let route = deaf.route(message);
            assert_eq!(route.heard, None);
            assert_eq!(route.sent, Some(Sent::OnChannel(4)));
        }

        let mut kept = setup;
        kept.input.forward = false;
        assert_eq!(kept.route(NOTE), heard(Heard::Control));
    }

    #[test]
    fn a_parameter_in_several_messages_stays_together() {
        let setup = Setup {
            output_channel: 2,
            ..Setup::default()
        };
        // One number, then its values without the number again.
        let first = [[99, 0], [98, 20], [6, 1], [38, 126]];
        let more = [[6, 1], [38, 125], [38, 124], [96, 0], [97, 0]];
        for [controller, value] in first.into_iter().chain(more) {
            let route = setup.route(&[0xb0, controller, value]);
            assert_eq!(route, on_channel(Heard::Control, 2));
        }
    }

    #[test]
    fn each_part_goes_to_a_channel_of_its_own() {
        let mut setup = Setup {
            parts: Some(PartChannels { first: 2, count: 2 }),
            output_channel: 6,
            ..Setup::default()
        };
        // Whatever the channel of the input is.
        setup.input.channel = Some(0);
        assert_eq!(setup.route(&[0x92, 60, 100]), on_channel(Heard::Control, 6));
        assert_eq!(setup.route(&[0x93, 60, 100]), on_channel(Heard::Control, 7));
        assert_eq!(setup.route(&[0xc3, 1]), on_channel(Heard::Patches, 7));
        for channel in (0..16).filter(|channel| ![2, 3].contains(channel)) {
            assert_eq!(setup.route(&[0x90 | channel, 60, 100]), NOWHERE);
        }
    }

    #[test]
    fn channel_1_comes_after_channel_16() {
        let mut setup = Setup {
            parts: Some(PartChannels { first: 2, count: 2 }),
            output_channel: 15,
            ..Setup::default()
        };
        assert_eq!(setup.route(&[0x92, 60, 0]), on_channel(Heard::Control, 15));
        assert_eq!(setup.route(&[0x93, 60, 0]), on_channel(Heard::Control, 0));

        // On the way in too.
        setup.parts = Some(PartChannels {
            first: 15,
            count: 2,
        });
        setup.output_channel = 3;
        assert_eq!(setup.route(&[0x9f, 60, 0]), on_channel(Heard::Control, 3));
        assert_eq!(setup.route(&[0x90, 60, 0]), on_channel(Heard::Control, 4));
        assert_eq!(setup.route(&[0x91, 60, 0]), NOWHERE);
        assert_eq!(setup.route(&[0x9e, 60, 0]), NOWHERE);
    }

    #[test]
    fn a_channel_that_the_input_does_not_listen_to_goes_nowhere() {
        let mut setup = Setup::default();
        setup.input.channel = Some(9);
        assert_eq!(setup.route(&[0x99, 60, 1]), on_channel(Heard::Control, 0));
        for message in [NOTE, &[0xb8, 64, 0], &[0xc0, 1], &[0xda, 3], &[0xe0, 0, 64]] {
            assert_eq!(setup.route(message), NOWHERE);
        }
        // These are on no channel.
        assert_eq!(setup.route(ITS_SYSEX), as_it_is(Heard::Patches));
        assert_eq!(setup.route(CLOCK[0]), as_it_is(Heard::Clock));
    }

    #[test]
    fn only_sysex_of_the_instrument_itself_is_passed_on() {
        let mut setup = Setup::default();
        assert_eq!(setup.route(ITS_SYSEX), as_it_is(Heard::Patches));
        // What it makes of others is up to the instrument.
        assert_eq!(setup.route(OTHER_SYSEX), heard(Heard::Patches));
        assert_eq!(setup.route(IDENTITY_REQUEST), heard(Heard::Patches));
        setup.input.patches = false;
        assert_eq!(setup.route(ITS_SYSEX).heard, None);
        assert_eq!(setup.route(ITS_SYSEX).sent, Some(Sent::AsItIs));

        // The rest of one that came in pieces.
        assert_eq!(setup.route(&[1, 2, 0xf7]), NOWHERE);
        assert_eq!(setup.route(&[]), NOWHERE);
    }

    #[test]
    fn only_the_clock_source_is_followed_and_passed_on() {
        let mut setup = Setup::default();
        for tick in CLOCK {
            for (mode, expected) in [
                (MidiClockMode::Slave, as_it_is(Heard::Clock)),
                (
                    MidiClockMode::Off,
                    Route {
                        heard: None,
                        ..as_it_is(Heard::Clock)
                    },
                ),
                // The app makes the clock then.
                (MidiClockMode::Master, NOWHERE),
            ] {
                setup.clock_mode = mode;
                setup.input.clock = true;
                assert_eq!(setup.route(tick), expected, "{tick:x?} in {mode:?}");
                setup.input.clock = false;
                assert_eq!(setup.route(tick), NOWHERE);
            }
        }
        // Not the clock, and without a channel.
        for message in [&[0xfe][..], &[0xf2, 0, 0]] {
            let route = setup.route(message);
            assert_eq!((route.heard, route.sent), (None, Some(Sent::AsItIs)));
        }
    }

    #[test]
    fn what_the_synth_itself_sends_is_heard_and_never_sent_back() {
        let setup = Setup {
            sender: Sender::OwnSynth,
            ..Setup::default()
        };
        assert!(setup.input.forward);
        for (message, as_what) in [
            (NOTE, Heard::Control),
            (&[0xb0, 99, 1], Heard::Control),
            (&[0xc0, 1], Heard::Patches),
            (ITS_SYSEX, Heard::Patches),
            (CLOCK[0], Heard::Clock),
        ] {
            assert_eq!(setup.route(message), heard(as_what));
        }
        assert_eq!(setup.route(&[0xfe]), NOWHERE);
    }

    #[test]
    fn another_synth_plays_the_selected_one_and_changes_nothing_of_it() {
        let setup = Setup {
            sender: Sender::OtherSynth,
            output_channel: 2,
            ..Setup::default()
        };
        for message in [
            NOTE,
            &[0x80, 60, 0],
            &[0xa0, 60, 9],
            &[0xb0, 1, 9],
            &[0xb0, 64, 127],
            &[0xd0, 9],
            &[0xe0, 0, 70],
        ] {
            assert_eq!(setup.route(message), on_channel(Heard::Control, 2));
        }
        let parameter = [[99, 0], [98, 20], [6, 1], [38, 126], [38, 125]];
        for [controller, value] in parameter {
            assert_eq!(setup.route(&[0xb0, controller, value]), NOWHERE);
        }
        for message in [
            &[0xb0, 102, 9][..],
            &[0xb0, 7, 9],
            &[0xb0, 0, 1],
            &[0xc0, 1],
            ITS_SYSEX,
            OTHER_SYSEX,
            &[0xfe],
        ] {
            assert_eq!(setup.route(message), NOWHERE, "{message:x?}");
        }
        // It can be the clock source like any other.
        assert_eq!(setup.route(CLOCK[1]), as_it_is(Heard::Clock));
    }

    /// The first of the two synths is selected, and an input with everything on
    /// brings what the tests play.
    #[derive(Clone, Copy)]
    struct Setup {
        sender: Sender,
        input: InputSwitches,
        parts: Option<PartChannels>,
        output_channel: u8,
        clock_mode: MidiClockMode,
    }

    impl Default for Setup {
        fn default() -> Self {
            Self {
                sender: Sender::Controller,
                input: InputSwitches {
                    control: true,
                    patches: true,
                    forward: true,
                    clock: true,
                    channel: None,
                },
                parts: None,
                output_channel: 0,
                clock_mode: MidiClockMode::Slave,
            }
        }
    }

    impl Setup {
        fn route(&self, message: &[u8]) -> Route {
            let instrument = Listening {
                parts: self.parts,
                is_own_sysex: |message| message[1] == ITS_SYSEX[1],
            };
            route(
                message,
                self.sender,
                self.input,
                instrument,
                self.output_channel,
                self.clock_mode,
            )
        }
    }

    fn heard(as_what: Heard) -> Route {
        Route {
            heard: Some(as_what),
            sent: None,
        }
    }

    fn on_channel(as_what: Heard, channel: u8) -> Route {
        Route {
            heard: Some(as_what),
            sent: Some(Sent::OnChannel(channel)),
        }
    }

    fn as_it_is(as_what: Heard) -> Route {
        Route {
            heard: Some(as_what),
            sent: Some(Sent::AsItIs),
        }
    }
}
