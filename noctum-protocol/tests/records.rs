//! The records themselves, with a reader that takes any instrument.

use noctum_core::sequencer::{
    Direction, MAX_STEPS, NoteStep, NoteValue, ParamStep, Pattern, PatternBank, PatternRow,
    Percent, RateFeel, RowKind, RowSettings, ScaleKind, StepLength, StepOffset, Swing,
};
use noctum_protocol::format::{Decoder, Error, Header, Layer, Omissions, Target, Writer, read};

#[derive(Default)]
struct Banks(Vec<PatternBank>);

impl Target for Banks {
    fn header(&mut self, _header: &Header) -> Result<(), Error> {
        Ok(())
    }

    fn layer(
        &mut self,
        _index: usize,
        _layer: &Layer,
        _omissions: &mut Omissions,
    ) -> Result<bool, Error> {
        self.0.push(PatternBank::default());
        Ok(true)
    }

    fn patterns(&mut self, index: usize) -> Option<&mut PatternBank> {
        self.0.get_mut(index)
    }
}

fn encode(bank: &PatternBank) -> Vec<u8> {
    let mut bytes = Vec::new();
    let mut writer = Writer::new(&mut bytes, &Header::default()).unwrap();
    writer.layer(&mut Layer::default(), bank).unwrap();
    writer.finish().unwrap();
    bytes
}

fn bank_of(row: PatternRow) -> PatternBank {
    let mut pattern = Pattern::default();
    pattern.rows.push(row).unwrap();
    PatternBank::from(pattern)
}

/// Every value that a step can hold, on the longest rows.
#[test]
fn every_value_of_a_step_comes_back() {
    let mut banks = Vec::new();
    for start in (0..=u16::MAX).step_by(MAX_STEPS) {
        let value = |index: usize| start.wrapping_add(index as u16);
        let mut row = PatternRow::new(RowSettings {
            step_count: MAX_STEPS as u8,
            swing: Swing::from_percent(50.0 + f32::from(start % 301) / 12.0),
            ..RowSettings::for_note(60)
        });
        for (index, step) in row.note_steps_mut().iter_mut().enumerate() {
            *step = NoteStep {
                on: true,
                length: StepLength::from_steps(f32::from(value(index)) / 256.0),
                offset: StepOffset::from_percent(f32::from(value(index) as i8) * 100.0 / 254.0),
                ..NoteStep::default()
            };
        }
        banks.push(bank_of(row));

        let mut row = PatternRow::new(RowSettings {
            kind: RowKind::Param(Default::default()),
            step_count: MAX_STEPS as u8,
            ..RowSettings::default()
        });
        for (index, step) in row.param_steps_mut().iter_mut().enumerate() {
            *step = ParamStep {
                on: true,
                value: Percent::from_percent(f32::from(value(index) as i16) / 125.0),
                ..ParamStep::default()
            };
        }
        banks.push(bank_of(row));
    }
    for bank in banks {
        let mut read_back = Banks::default();
        let omissions = read(&encode(&bank), &mut read_back).unwrap();
        assert_eq!(omissions, Omissions::default());
        assert!(read_back.0[0] == bank);
    }
}

#[test]
fn a_program_reads_in_pieces_of_any_size() {
    let mut row = PatternRow::new(RowSettings::for_note(40));
    row.note_steps_mut()[MAX_STEPS - 1].on = true;
    let bank = bank_of(row);
    let bytes = encode(&bank);
    for size in [1, 2, 3, 7, 100] {
        let mut decoder = Decoder::new();
        let mut read_back = Banks::default();
        for piece in bytes.chunks(size) {
            decoder.push(piece, &mut read_back).unwrap();
        }
        assert_eq!(decoder.finish(), Ok(Omissions::default()), "{size}");
        assert!(read_back.0[0] == bank, "{size}");
    }
}

#[test]
fn a_program_that_is_not_as_written_is_refused() {
    let bytes = encode(&PatternBank::default());
    let refused = |bytes: &[u8]| read(bytes, &mut Banks::default()).unwrap_err();
    for length in 0..bytes.len() {
        assert_eq!(refused(&bytes[..length]), Error::Truncated, "{length}");
    }
    let changed = |at: usize, value: u8| {
        let mut bytes = bytes.clone();
        bytes[at] = value;
        refused(&bytes)
    };
    assert_eq!(changed(0, b'X'), Error::NotAProgram);
    assert_eq!(changed(4, 2), Error::Unsupported);
    assert_eq!(
        changed(bytes.len() - 1, bytes[bytes.len() - 1] ^ 1),
        Error::Crc
    );
    let mut longer = bytes.clone();
    longer.push(0);
    assert_eq!(refused(&longer), Error::Damaged);
}

/// A record holds a choice of the sequencer as its place in these lists, so
/// only new entries at their ends may change them.
#[test]
fn the_choices_of_the_sequencer_keep_their_places() {
    assert_eq!(
        format!("{:?}", Direction::ALL),
        "[Forward, Backward, BackAndForth, Random, RandomWalk]"
    );
    assert_eq!(
        format!("{:?}", NoteValue::ALL),
        "[Whole, Half, Quarter, Eighth, Sixteenth, ThirtySecond, SixtyFourth]"
    );
    assert_eq!(
        format!("{:?}", RateFeel::ALL),
        "[Straight, Triplet, Dotted]"
    );
    assert_eq!(
        format!("{:?}", ScaleKind::ALL),
        "[Major, Minor, HarmonicMinor, MelodicMinor, Dorian, Phrygian, Lydian, Mixolydian, \
         Locrian, MajorPentatonic, MinorPentatonic, Blues, WholeTone, HalfWhole, WholeHalf]"
    );
}
