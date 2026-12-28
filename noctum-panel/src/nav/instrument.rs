//! What an instrument tells the shell about itself.

use noctum_core::param::{ParamIndex, ParamSpec};

#[cfg(feature = "models")]
use crate::nav::page::Knobs;
use crate::{
    draw::canvas::Paint,
    nav::{
        action::Actions,
        column::Cell,
        format::{self, Text},
        input::Turn,
        page::Pages,
        patches::ProgramList,
        values::Values,
    },
    widgets::{COLUMNS, column::Column},
};

/// An instrument's panel: its pages as data, and code for what is not data.
///
/// The [`Nav`](crate::nav::Nav) keeps the values, the open view, the menu and the
/// patch browser. What the instrument keeps is its own state beside them. The
/// methods with a body are for what not every instrument has.
pub trait InstrumentUi: Sized {
    /// The knobs that are code.
    type Special: Copy + 'static;
    /// The pictures as the pages name them, and as drawn from the values.
    type Picture: Copy + 'static;
    type Graph: Paint + Copy;
    /// The views beside patches, parameters and settings, and what they draw.
    type OwnView: Copy + Eq + 'static;
    type Screen<'a>: Paint + Copy
    where
        Self: 'a;
    /// Room for the words of an own view.
    type Room<'a>: Default
    where
        Self: 'a;
    /// What the audio task copies for the screen.
    type Snapshot;

    const PAGES: Pages<Self::Special, Self::Picture>;
    const PROGRAMS: &'static ProgramList;
    /// Where shift and a push of each value encoder go.
    const SHORTCUTS: [Option<Shortcut<Self::OwnView>>; COLUMNS];

    /// The menu. `settings` says whether the project has pages of them.
    fn views(&self, settings: bool) -> ViewList<Self::OwnView>;

    /// Takes what the synth now plays.
    fn sync(&mut self, snapshot: &Self::Snapshot, values: &mut Values);

    fn graph(&self, picture: Self::Picture, values: &Values) -> Self::Graph;

    fn screen<'a>(
        &'a self,
        view: Self::OwnView,
        values: &'a Values,
        cells: &'a mut [Cell; COLUMNS],
        room: &'a mut Self::Room<'a>,
    ) -> Self::Screen<'a>;

    /// The column of a special knob. A list has up to `rows` rows.
    fn column<'a>(
        &self,
        special: Self::Special,
        label: &'static str,
        values: &Values,
        rows: usize,
        cell: &'a mut Cell,
    ) -> Column<'a>;

    fn turn_special(&mut self, special: Self::Special, turn: Turn, edit: &mut Edit<'_>);

    /// Whether the switch of `id` makes sense now.
    fn key_is_shown(&self, _id: ParamIndex, _values: &Values) -> bool {
        true
    }

    /// Writes the value under the knob of a parameter.
    fn format(&self, text: &mut Text, spec: &ParamSpec, value: f32) {
        format::parameter(text, spec, value);
    }

    /// The knobs that a page has instead while its [`Key::More`] is on: the
    /// settings of the model that the values say is chosen. `None` for a model
    /// without any, which then has no such key.
    ///
    /// [`Key::More`]: crate::nav::page::Key::More
    #[cfg(feature = "models")]
    fn more(&self, _tab: usize, _values: &Values) -> Option<&'static Knobs<Self::Special>> {
        None
    }

    /// Whether the key [`Key::Custom`] of `id` is lit.
    ///
    /// [`Key::Custom`]: crate::nav::page::Key::Custom
    #[cfg(feature = "models")]
    fn custom_is_on(&self, _id: ParamIndex, _values: &Values) -> bool {
        false
    }

    /// The key [`Key::Custom`] of `id` was pushed.
    ///
    /// [`Key::Custom`]: crate::nav::page::Key::Custom
    #[cfg(feature = "models")]
    fn push_custom(&mut self, _id: ParamIndex, _edit: &mut Edit<'_>) {}

    /// The control encoder turned in an own view. Returns whether the screen may
    /// have changed, as the next two do.
    fn turn_view(&mut self, _view: Self::OwnView, _detents: i8) -> bool {
        false
    }

    fn turn_value(
        &mut self,
        _view: Self::OwnView,
        _column: usize,
        _turn: Turn,
        _edit: &mut Edit<'_>,
    ) -> bool {
        false
    }

    fn push_value(&mut self, _view: Self::OwnView, _column: usize, _edit: &mut Edit<'_>) -> bool {
        false
    }

    /// The control encoder was clicked with shift held. Returns whether the
    /// screen may have changed.
    fn shifted_click(&mut self, _edit: &mut Edit<'_>) -> bool {
        false
    }

    /// A value encoder turned with shift held, in any view. Returns whether that
    /// did something of its own, instead of turning the knob.
    fn shifted_turn(&mut self, _column: usize, _detents: i8, _edit: &mut Edit<'_>) -> bool {
        false
    }

    /// Whether the patches view offers Play also without the program actions,
    /// for a host that does not store programs.
    const PLAYS_WITHOUT_ACTIONS: bool = false;

    /// Whether the sequencer runs; `None` for an instrument without one, whose
    /// patches then have no Play.
    fn is_playing(&self) -> Option<bool> {
        None
    }

    /// Starts the sequencer or stops it. Returns whether there is one.
    fn toggle_transport(&mut self, _edit: &mut Edit<'_>) -> bool {
        false
    }

    /// The layer the encoders change, for the status bar.
    fn layer_mark(&self) -> Option<char> {
        None
    }

    /// The gain to warn of in the status bar for this Master Volume, if it is so
    /// low that the synth seems silent.
    fn quiet_volume(_gain: f32) -> Option<f32> {
        None
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ViewId<V> {
    Patches,
    Parameters,
    #[cfg(feature = "settings")]
    Settings,
    Own(V),
}

/// The entries of the menu.
pub struct ViewList<V: 'static> {
    pub(crate) names: &'static [&'static str],
    pub(crate) views: &'static [ViewId<V>],
}

impl<V> ViewList<V> {
    pub const fn new<const N: usize>(
        names: &'static [&'static str; N],
        views: &'static [ViewId<V>; N],
    ) -> Self {
        Self { names, views }
    }
}

#[derive(Clone, Copy)]
pub struct Shortcut<V> {
    pub view: ViewId<V>,
    /// The page to open, or the one that was.
    pub tab: Option<usize>,
}

impl<V> Shortcut<V> {
    pub const fn to(view: ViewId<V>) -> Option<Self> {
        Some(Self { view, tab: None })
    }
}

/// What an input may change beside the instrument's own state.
pub struct Edit<'a> {
    pub values: &'a mut Values,
    pub actions: &'a mut Actions,
}
