//! A device's own settings, and how it is doing.

use alloc::string::String;

/// One setting, as a host changes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Setting {
    /// The number that the device answers to, 0 to 126.
    Device(u8),
    Name(String),
    /// The MIDI channel from 1, or 0 for all of them.
    Channel(u8),
    MultiMode(bool),
    /// 0 the board's own audio output, 1 USB.
    Output(u8),
    /// 0 off, 1 twice, 2 four times.
    Oversampling(u8),
}

impl Setting {
    pub(crate) fn numbers(&self) -> (u32, u32, &str) {
        match self {
            Self::Device(number) => (1, (*number).into(), ""),
            Self::Name(name) => (2, 0, name),
            Self::Channel(channel) => (3, (*channel).into(), ""),
            Self::MultiMode(on) => (4, (*on).into(), ""),
            Self::Output(output) => (5, (*output).into(), ""),
            Self::Oversampling(choice) => (6, (*choice).into(), ""),
        }
    }

    /// `None` for a setting of a later build and for a value out of range.
    pub(crate) fn from_numbers(setting: u32, value: u32, text: &str) -> Option<Self> {
        let value = u8::try_from(value).ok();
        let up_to = |most| value.filter(|&value| value <= most);
        Some(match setting {
            1 => Self::Device(up_to(126)?),
            2 => Self::Name(text.into()),
            3 => Self::Channel(up_to(16)?),
            4 => Self::MultiMode(up_to(1)? == 1),
            5 => Self::Output(up_to(1)?),
            6 => Self::Oversampling(up_to(2)?),
            _ => return None,
        })
    }
}
