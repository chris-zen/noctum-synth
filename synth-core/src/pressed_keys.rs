#[cfg(feature = "serde")]
use serde::{Deserialize, Serialize};

#[cfg_attr(feature = "serde", derive(Serialize, Deserialize))]
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum KeyMode {
    #[default]
    Low,
    LowRetrigger,
    High,
    HighRetrigger,
    Last,
    LastRetrigger,
}

impl KeyMode {
    pub const ALL: [Self; 6] = [
        Self::Low,
        Self::LowRetrigger,
        Self::High,
        Self::HighRetrigger,
        Self::Last,
        Self::LastRetrigger,
    ];

    pub fn from_index(index: usize) -> Self {
        Self::ALL.get(index).copied().unwrap_or_default()
    }

    pub fn index(self) -> usize {
        Self::ALL.iter().position(|m| *m == self).unwrap_or(0)
    }

    /// Whether every key restarts the envelopes, not only the first.
    pub const fn retriggers(self) -> bool {
        matches!(
            self,
            Self::LowRetrigger | Self::HighRetrigger | Self::LastRetrigger
        )
    }

    pub fn name(self) -> &'static str {
        match self {
            Self::Low => "Low Note",
            Self::LowRetrigger => "Low / Retrig",
            Self::High => "High Note",
            Self::HighRetrigger => "High / Retrig",
            Self::Last => "Last Note",
            Self::LastRetrigger => "Last / Retrig",
        }
    }
}

/// The keys currently held, with the velocity each was pressed at.
#[derive(Clone)]
pub struct PressedKeys {
    order: [u16; 128],
    len: usize,
}

impl Default for PressedKeys {
    fn default() -> Self {
        Self {
            order: [0; 128],
            len: 0,
        }
    }
}

impl PressedKeys {
    /// Presses a key.
    pub fn press(&mut self, note: u8, velocity: f32) {
        if note >= 128 {
            return;
        }
        self.release(note);
        let velocity = (velocity.clamp(0.0, 1.0) * 127.0 + 0.5) as u16;
        self.order[self.len] = u16::from(note) << 8 | velocity;
        self.len += 1;
    }

    /// Releases a key.
    pub fn release(&mut self, note: u8) {
        let Some(index) = self.order[..self.len]
            .iter()
            .position(|held| (*held >> 8) as u8 == note)
        else {
            return;
        };
        self.order.copy_within(index + 1..self.len, index);
        self.len -= 1;
    }

    /// Releases every key.
    pub fn clear(&mut self) {
        self.len = 0;
    }

    /// Whether no key is held.
    pub fn is_empty(&self) -> bool {
        self.len == 0
    }

    /// The note and velocity to play under `mode`, if any key is held.
    pub fn selected(&self, mode: KeyMode) -> Option<(u8, f32)> {
        let packed = match mode {
            KeyMode::Low | KeyMode::LowRetrigger => *self.order[..self.len]
                .iter()
                .min_by_key(|held| *held >> 8)?,
            KeyMode::High | KeyMode::HighRetrigger => *self.order[..self.len]
                .iter()
                .max_by_key(|held| *held >> 8)?,
            KeyMode::Last | KeyMode::LastRetrigger => *self.order[..self.len].last()?,
        };
        Some(((packed >> 8) as u8, f32::from(packed & 0x7f) / 127.0))
    }

    /// The held keys, oldest first.
    pub fn iter(&self) -> impl Iterator<Item = (u8, f32)> + '_ {
        self.order[..self.len]
            .iter()
            .copied()
            .map(|packed| ((packed >> 8) as u8, f32::from(packed & 0x7f) / 127.0))
    }
}
