//! What the device on a MIDI output holds because of the app: notes, pedals, wheels
//! and a running sequencer. Whatever cuts off the message that would end one of them
//! has to end it instead, or it stays for good.
//!
//! Kept apart by who holds it, so that one input can be cut off while the others and
//! the app play on. Channels are those the device was told, from 0.

/// The players there is room for from the start. More than these are remembered at
/// the cost of an allocation on the thread of a port.
const USUAL_PLAYERS: usize = 32;
const NOTE_OFF: u8 = 0x80;
const CENTRE: [u8; 2] = [0, 64];

/// Who has the device hold something: the app itself, or one of its inputs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Player(usize);

impl Player {
    pub const APP: Self = Self(0);

    pub fn input(index: usize) -> Self {
        Self(index + 1)
    }
}

/// What everyone holds.
pub(super) struct Players(Vec<State>);

#[derive(Clone, Default)]
struct State {
    held: Held,
    /// A bit for each note that was ended for the player. The note off of its key is
    /// still to come and has nothing to end.
    ended: u128,
}

impl State {
    fn take_notes(&mut self) -> [u128; 16] {
        let notes = std::mem::take(&mut self.held.notes);
        self.ended |= notes.iter().fold(0, |all, notes| all | notes);
        notes
    }
}

impl Default for Players {
    fn default() -> Self {
        Self(Vec::with_capacity(USUAL_PLAYERS))
    }
}

impl Players {
    /// Whether a message of `player` should reach the device. A note off that comes
    /// after its note was ended does not, nor one that would end nothing but the note
    /// of another player. One for a note that nobody is known to hold does.
    pub fn admit(&mut self, player: Player, message: &[u8]) -> bool {
        let Some((channel, note)) = ended_note(message) else {
            return true;
        };
        if self.holds_note(player, channel, note) {
            return true;
        }
        let key = 1 << note;
        if let Some(state) = self.0.get_mut(player.0)
            && state.ended & key != 0
        {
            state.ended &= !key;
            return false;
        }
        !self
            .0
            .iter()
            .any(|state| state.held.has_note(channel, note))
    }

    /// Follows a message that was sent for `player`.
    pub fn follow(&mut self, player: Player, message: &[u8]) {
        if self.0.len() <= player.0 {
            self.0.resize(player.0 + 1, State::default());
        }
        let state = &mut self.0[player.0];
        state.held.follow(message);
        if let [0x90..=0x9f, note @ 0..=127, _] = *message {
            state.ended &= !(1 << note);
        }
    }

    /// Whether `message` ends something that `player` holds.
    pub fn ends_for(&self, player: Player, message: &[u8]) -> bool {
        self.0.get(player.0).is_some_and(|state| {
            let mut after = state.held;
            after.follow(message);
            ends(message) && after != state.held
        })
    }

    pub fn holds_note(&self, player: Player, channel: u8, note: u8) -> bool {
        let state = self.0.get(player.0);
        state.is_some_and(|state| state.held.has_note(channel, note))
    }

    /// Forgets the notes, pedals and wheels of `player`, and returns those that no
    /// one else holds: what has to be ended.
    pub fn take_played(&mut self, player: Player) -> Held {
        let Some(state) = self.0.get_mut(player.0) else {
            return Held::default();
        };
        let notes = state.take_notes();
        let running = std::mem::take(&mut state.held.running);
        let mut taken = Held {
            notes,
            running: false,
            ..std::mem::take(&mut state.held)
        };
        state.held.running = running;
        for other in &self.0 {
            taken.remove(&other.held);
        }
        taken
    }

    /// Likewise, whether its Start is still to be stopped.
    pub fn take_running(&mut self, player: Player) -> Held {
        let state = self.0.get_mut(player.0);
        Held {
            running: state.is_some_and(|state| std::mem::take(&mut state.held.running)),
            ..Held::default()
        }
    }

    /// Forgets the notes, pedals and wheels of the inputs, and returns what the app
    /// does not hold.
    pub fn take_played_by_inputs(&mut self) -> Held {
        let mut taken = Held::default();
        for index in 1..self.0.len() {
            taken.add(&self.take_played(Player(index)));
        }
        taken
    }

    /// Forgets the notes of everyone and returns them.
    pub fn take_notes(&mut self) -> Held {
        let mut taken = Held::default();
        for state in &mut self.0 {
            taken.add(&Held {
                notes: state.take_notes(),
                ..Held::default()
            });
        }
        taken
    }

    /// Forgets all and returns it.
    pub fn take_all(&mut self) -> Held {
        let mut taken = self.take_notes();
        for state in &mut self.0 {
            taken.add(&std::mem::take(&mut state.held));
        }
        taken
    }

    /// For a device that is not there any more.
    pub fn forget(&mut self) {
        self.0.clear();
    }
}

/// Notes and controls that are not at rest.
#[derive(Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Held {
    /// For each channel a bit for each note.
    notes: [u128; 16],
    /// These have a bit for each channel.
    pedal: u16,
    modulation: u16,
    bend: u16,
    pressure: u16,
    /// Start or Continue was sent, and no Stop.
    running: bool,
}

impl Held {
    fn follow(&mut self, message: &[u8]) {
        if let Some((channel, note)) = ended_note(message) {
            self.notes[usize::from(channel)] &= !(1 << note);
            return;
        }
        match *message {
            [status @ 0x90..=0x9f, note @ 0..=127, _] => {
                self.notes[usize::from(status & 0x0f)] |= 1 << note;
            }
            [status @ 0xb0..=0xbf, 1, value] => set(&mut self.modulation, status, value != 0),
            [status @ 0xb0..=0xbf, 64, value] => set(&mut self.pedal, status, value != 0),
            // All sound or all notes off.
            [status @ 0xb0..=0xbf, 120 | 123, _] => self.notes[usize::from(status & 0x0f)] = 0,
            [status @ 0xe0..=0xef, low, high] => {
                set(&mut self.bend, status, [low, high] != CENTRE);
            }
            [status @ 0xa0..=0xaf, _, value] | [status @ 0xd0..=0xdf, value] => {
                set(&mut self.pressure, status, value != 0);
            }
            [0xfa | 0xfb] => self.running = true,
            [0xfc] => self.running = false,
            _ => {}
        }
    }

    fn has_note(&self, channel: u8, note: u8) -> bool {
        self.notes[usize::from(channel)] & (1 << note) != 0
    }

    fn add(&mut self, other: &Self) {
        for (notes, others) in self.notes.iter_mut().zip(&other.notes) {
            *notes |= others;
        }
        self.pedal |= other.pedal;
        self.modulation |= other.modulation;
        self.bend |= other.bend;
        self.pressure |= other.pressure;
        self.running |= other.running;
    }

    fn remove(&mut self, other: &Self) {
        for (notes, others) in self.notes.iter_mut().zip(&other.notes) {
            *notes &= !others;
        }
        self.pedal &= !other.pedal;
        self.modulation &= !other.modulation;
        self.bend &= !other.bend;
        self.pressure &= !other.pressure;
    }

    /// Gives `send` the messages that end all this: the note offs first, then pedals
    /// up and wheels at rest, then Stop.
    pub fn end(&self, mut send: impl FnMut(&[u8])) {
        for (channel, &notes) in (0..).zip(&self.notes) {
            for note in (0..128).filter(|note| notes & (1 << note) != 0) {
                send(&[NOTE_OFF | channel, note, 0]);
            }
        }
        for channel in 0..16 {
            let is_set = |channels: u16| channels & (1 << channel) != 0;
            if is_set(self.pedal) {
                send(&[0xb0 | channel, 64, 0]);
            }
            if is_set(self.modulation) {
                send(&[0xb0 | channel, 1, 0]);
            }
            if is_set(self.bend) {
                send(&[0xe0 | channel, CENTRE[0], CENTRE[1]]);
            }
            if is_set(self.pressure) {
                send(&[0xd0 | channel, 0]);
            }
        }
        if self.running {
            send(&[0xfc]);
        }
    }
}

/// Whether `message` does nothing but end a note or bring something to rest.
pub(super) fn ends(message: &[u8]) -> bool {
    ended_note(message).is_some()
        || matches!(
            *message,
            [0xb0..=0xbf, 1 | 64, 0]
                | [0xe0..=0xef, 0, 64]
                | [0xa0..=0xaf, _, 0]
                | [0xd0..=0xdf, 0]
                | [0xfc]
        )
}

/// The channel and the note that `message` ends.
fn ended_note(message: &[u8]) -> Option<(u8, u8)> {
    match *message {
        [status @ 0x80..=0x8f, note @ 0..=127, _] | [status @ 0x90..=0x9f, note @ 0..=127, 0] => {
            Some((status & 0x0f, note))
        }
        _ => None,
    }
}

fn set(channels: &mut u16, status: u8, moved: bool) {
    let channel = 1 << (status & 0x0f);
    if moved {
        *channels |= channel;
    } else {
        *channels &= !channel;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEYS: Player = Player(1);
    const PADS: Player = Player(2);

    #[test]
    fn a_message_ends_only_what_its_player_holds() {
        let mut players = Players::default();
        for (start, end) in [
            (&[0x90, 60, 100][..], &[0x80, 60, 0][..]),
            (&[0x90, 60, 100], &[0x90, 60, 0]),
            (&[0xb0, 64, 127], &[0xb0, 64, 0]),
            (&[0xb0, 1, 9], &[0xb0, 1, 0]),
            (&[0xe0, 1, 64], &[0xe0, 0, 64]),
            (&[0xd0, 5], &[0xd0, 0]),
            (&[0xfa], &[0xfc]),
        ] {
            assert!(!ends(start) && ends(end), "{end:x?}");
            players.follow(KEYS, start);
            assert!(!players.ends_for(KEYS, start));
            assert!(players.ends_for(KEYS, end), "{end:x?}");
            assert!(!players.ends_for(PADS, end));
            players.follow(KEYS, end);
            assert!(!players.ends_for(KEYS, end), "{end:x?}");
        }
    }

    #[test]
    fn what_was_ended_is_not_held() {
        let mut players = Players::default();
        for message in [
            &[0x90, 60, 100][..],
            &[0x90, 64, 100],
            &[0x90, 60, 0],
            &[0x80, 64, 9],
            &[0x90, 65, 100],
            &[0xb0, 123, 0],
            &[0xb0, 64, 127],
            &[0xb0, 64, 0],
            &[0xb0, 1, 9],
            &[0xb0, 1, 0],
            &[0xe0, 1, 64],
            &[0xe0, 0, 64],
            &[0xd0, 5],
            &[0xd0, 0],
            &[0xfa],
            &[0xfc],
        ] {
            players.follow(KEYS, message);
        }
        assert!(endings(&players.take_all()).is_empty());
    }

    #[test]
    fn all_that_is_held_is_ended_on_its_channel_and_once() {
        let mut players = Players::default();
        for message in [
            &[0x95, 64, 100][..],
            &[0x92, 60, 100],
            &[0x92, 60, 90],
            &[0xe2, 0, 0],
            &[0xb5, 64, 127],
            &[0xb5, 1, 3],
            &[0xa2, 60, 9],
            &[0xfb],
        ] {
            players.follow(KEYS, message);
        }
        players.follow(Player::APP, &[0x92, 60, 100]);
        let expected: [&[u8]; 7] = [
            &[0x82, 60, 0],
            &[0x85, 64, 0],
            &[0xe2, 0, 64],
            &[0xd2, 0],
            &[0xb5, 64, 0],
            &[0xb5, 1, 0],
            &[0xfc],
        ];
        assert_eq!(endings(&players.take_all()), expected);
        assert!(endings(&players.take_all()).is_empty());
    }

    #[test]
    fn a_player_that_is_cut_off_leaves_what_others_hold() {
        let mut players = Players::default();
        for note in [60, 62, 64] {
            players.follow(KEYS, &[0x90, note, 100]);
        }
        players.follow(Player::APP, &[0x90, 60, 100]);
        players.follow(PADS, &[0x90, 62, 100]);
        // Of another channel.
        players.follow(PADS, &[0x91, 64, 100]);
        for player in [KEYS, PADS] {
            players.follow(player, &[0xb0, 64, 127]);
        }
        assert_eq!(endings(&players.take_played(KEYS)), [[0x80, 64, 0]]);
        assert!(endings(&players.take_played(KEYS)).is_empty());
        assert_eq!(
            endings(&players.take_played_by_inputs()),
            [[0x80, 62, 0], [0x81, 64, 0], [0xb0, 64, 0]]
        );
        assert_eq!(endings(&players.take_all()), [[0x80, 60, 0]]);
    }

    #[test]
    fn the_clock_of_a_player_ends_apart_from_its_notes() {
        let mut players = Players::default();
        for message in [&[0xfa][..], &[0x90, 60, 100]] {
            players.follow(KEYS, message);
        }
        assert_eq!(endings(&players.take_played(KEYS)), [[0x80, 60, 0]]);
        assert_eq!(endings(&players.take_running(KEYS)), [[0xfc]]);
        assert!(endings(&players.take_running(KEYS)).is_empty());
        assert!(endings(&players.take_running(PADS)).is_empty());
    }

    #[test]
    fn notes_can_end_alone() {
        let mut players = Players::default();
        for message in [&[0xfa][..], &[0x90, 60, 100], &[0xb0, 64, 127]] {
            players.follow(KEYS, message);
        }
        players.follow(Player::APP, &[0x90, 61, 100]);
        let notes = endings(&players.take_notes());
        assert_eq!(notes, [[0x80, 60, 0], [0x80, 61, 0]]);
        assert_eq!(endings(&players.take_all()), [&[0xb0, 64, 0][..], &[0xfc]]);
    }

    #[test]
    fn a_late_note_off_ends_nothing() {
        let mut players = Players::default();
        let (on, off) = ([0x90, 60, 100], [0x80, 60, 0]);
        // It may be for a note from before the app.
        assert!(players.admit(KEYS, &off));
        players.follow(Player::APP, &on);
        assert!(!players.admit(KEYS, &off), "it is of another");
        assert!(players.admit(KEYS, &[0x81, 60, 0]));
        assert!(players.admit(KEYS, &on));
        players.follow(KEYS, &on);
        assert!(players.admit(KEYS, &off));

        // On whatever channel the key is by then, and once.
        players.take_all();
        assert!(!players.admit(KEYS, &[0x83, 60, 0]));
        assert!(players.admit(KEYS, &[0x83, 60, 0]));
        // Played again it is a note like any other.
        players.follow(KEYS, &on);
        players.take_played(KEYS);
        players.follow(KEYS, &on);
        assert!(players.admit(KEYS, &off));
    }

    fn endings(held: &Held) -> Vec<Vec<u8>> {
        let mut messages = Vec::new();
        held.end(|message| messages.push(message.to_vec()));
        messages
    }
}
