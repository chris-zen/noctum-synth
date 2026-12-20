//! Pages of settings that a project describes as data, for settings that belong
//! to a product and not to the instrument: an audio output, a MIDI port.
//!
//! The project hands the panel a list of [`PageSpec`]s. The panel draws each
//! page like a page of parameters, with tabs on top and one item above each
//! value encoder, and says what the encoders did as [`SettingChange`]s. Which
//! choices there are, which is chosen and what the texts say are the project's to
//! tell the panel, with the `set_` methods of [`Panel`](crate::Panel).

/// Pages a project can have.
pub const MAX_PAGES: usize = 6;
/// Options of one choice.
pub const MAX_CHOICES: usize = 20;
/// Longest option the panel keeps; more is cut off.
pub const NAME_LEN: usize = 20;
/// Longest text of an [`ItemKind::Info`].
pub const TEXT_LEN: usize = 128;
/// Lines of an [`ItemKind::Info`] the panel draws.
pub const TEXT_LINES: usize = 8;
/// Largest QR code, in modules a side (version 8).
pub const QR_MAX_SIZE: usize = 49;
/// Bytes of a QR code's modules, row by row, most significant bit first.
pub const QR_BYTES: usize = (QR_MAX_SIZE * QR_MAX_SIZE).div_ceil(8);

/// One tab: up to four items, the first above the first value encoder.
#[derive(Clone, Copy, Debug)]
pub struct PageSpec {
    pub title: &'static str,
    pub items: &'static [ItemSpec],
}

#[derive(Clone, Copy, Debug)]
pub struct ItemSpec {
    /// Above the column; keep it short.
    pub label: &'static str,
    pub kind: ItemKind,
}

#[derive(Clone, Copy, Debug)]
pub enum ItemKind {
    /// A list. Turning the encoder moves through it. The `options` are what is
    /// shown until the project gives others.
    Choice {
        options: &'static [&'static str],
        apply: Apply,
    },
    /// A choice shown as one value in big letters, which turning the encoder
    /// changes: for channels and switches, where a list of every option says
    /// little. Works like [`ItemKind::Choice`] otherwise.
    Value {
        options: &'static [&'static str],
        apply: Apply,
    },
    /// Words the project sets, such as an address. Nothing to change.
    ///
    /// Lines are split by `\n`, up to [`TEXT_LINES`]. A line that starts with
    /// `*` is drawn bold and bright, for the value the player must read; the
    /// others are dim captions. The text is centred over `span` columns, and the
    /// items of the columns it covers are left out.
    Info { span: u8 },
    /// A button: pushing the encoder asks for something to be done. With
    /// `confirm` the first push opens a dialog saying that, under the button's
    /// name, and pushing the second encoder does it; anything else cancels.
    Action {
        button: &'static str,
        confirm: Option<&'static str>,
    },
    /// A QR code from the column of the item to the right edge, under the
    /// label. Give it as the last item of a page, and leave the columns it
    /// covers without items. Nothing is drawn until the project gives a code.
    Qr,
}

/// When a change of choice reaches the project.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Apply {
    /// As the encoder turns: for changes that are cheap and safe to try.
    Now,
    /// Not until the Apply button is pushed (the control encoder): for changes
    /// that cost something, such as opening another device.
    OnApply,
}

/// What an item asks of the project.
#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct SettingChange {
    /// Which page and item, as in the specification.
    pub page: u8,
    pub item: u8,
    /// The option chosen, from 0; 1 for an action.
    pub value: u8,
}
