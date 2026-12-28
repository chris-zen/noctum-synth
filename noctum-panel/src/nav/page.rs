//! The parameter pages as data: what each value encoder changes when it is
//! turned and when it is pushed.

use noctum_core::param::ParamIndex;

use crate::{draw::waveform::Waveform, widgets::COLUMNS};

/// `S` names the controls that are the instrument's own code, and `P` its
/// pictures.
pub struct Pages<S: 'static, P: 'static> {
    pub pages: &'static [Page<S, P>],
    /// From [`tab_names`].
    pub tabs: &'static [&'static str],
}

#[derive(Clone, Copy)]
pub struct Page<S: 'static, P: 'static> {
    pub tab: &'static str,
    /// Neighbours with the same number belong together: the control encoder
    /// jumps from one such group to the next when it is turned while pushed.
    pub section: u8,
    pub knobs: Knobs<S>,
    pub keys: [Option<Key>; COLUMNS],
    /// The picture under the columns.
    pub picture: Option<P>,
}

pub type Knobs<S> = [Option<Knob<S>>; COLUMNS];

#[derive(Clone, Copy)]
pub struct Knob<S: 'static> {
    pub label: &'static str,
    pub control: Control<S>,
}

/// What the column above a value encoder shows, and its turns change.
#[derive(Clone, Copy)]
pub enum Control<S: 'static> {
    /// As its spec says: a knob for a number, a list for a choice.
    Param(ParamIndex),
    /// A choice whose names in the spec do not fit a column.
    Named(ParamIndex, &'static [&'static str]),
    /// A waveform, drawn as well as named.
    Wave(ParamIndex, &'static [(Waveform, &'static str)]),
    /// The instrument's own code.
    Special(S),
}

/// What a push of a value encoder does.
#[derive(Clone, Copy)]
pub enum Key {
    /// Flips a parameter. Without a label it reads "On" or "Off".
    Switch {
        label: Option<&'static str>,
        id: ParamIndex,
    },
    /// Gives the page the knobs of
    /// [`InstrumentUi::more`](crate::nav::instrument::InstrumentUi::more), and
    /// takes them away again.
    #[cfg(feature = "models")]
    More { label: &'static str },
    /// Opens the list of the choices of `id` over the page, where each turn of
    /// the control encoder is chosen at once. A click of the control encoder does
    /// the same, and shift with a turn of the first value encoder steps the
    /// choice without the list. At most [`PICKS`](crate::views::menu::PICKS)
    /// choices.
    #[cfg(feature = "models")]
    Pick { label: &'static str, id: ParamIndex },
    /// A switch that the instrument carries out itself: see
    /// [`InstrumentUi::push_custom`](crate::nav::instrument::InstrumentUi::push_custom).
    #[cfg(feature = "models")]
    Custom { label: &'static str, id: ParamIndex },
}

/// A page without keys and picture; `..page(..)` fills in the rest of one that
/// has them.
pub const fn page<S: Copy, P: Copy>(tab: &'static str, section: u8, knobs: Knobs<S>) -> Page<S, P> {
    Page {
        tab,
        section,
        knobs,
        keys: [None; COLUMNS],
        picture: None,
    }
}

pub const fn knob<S>(label: &'static str, control: Control<S>) -> Option<Knob<S>> {
    Some(Knob { label, control })
}

pub const fn param<S>(label: &'static str, id: ParamIndex) -> Option<Knob<S>> {
    Some(Knob {
        label,
        control: Control::Param(id),
    })
}

pub const fn special<S>(label: &'static str, special: S) -> Option<Knob<S>> {
    Some(Knob {
        label,
        control: Control::Special(special),
    })
}

pub const fn switch(label: &'static str, id: ParamIndex) -> Option<Key> {
    Some(Key::Switch {
        label: Some(label),
        id,
    })
}

/// The switch of the whole page: "On" or "Off".
pub const fn power(id: ParamIndex) -> Option<Key> {
    Some(Key::Switch { label: None, id })
}

#[cfg(feature = "models")]
pub const fn pick(label: &'static str, id: ParamIndex) -> Option<Key> {
    Some(Key::Pick { label, id })
}

#[cfg(feature = "models")]
pub const fn custom(label: &'static str, id: ParamIndex) -> Option<Key> {
    Some(Key::Custom { label, id })
}

pub const fn tab_names<S, P, const N: usize>(pages: &[Page<S, P>; N]) -> [&'static str; N] {
    let mut names = [""; N];
    let mut index = 0;
    while index < N {
        names[index] = pages[index].tab;
        index += 1;
    }
    names
}

impl<S, P> Pages<S, P> {
    /// The first tab of the section after that of `tab`, or the first of all.
    #[inline(never)]
    pub fn next_section(&self, tab: usize) -> usize {
        let section = self.pages[tab].section;
        (tab + 1..self.pages.len())
            .find(|&next| self.pages[next].section != section)
            .unwrap_or(0)
    }

    /// The first tab of the section of `tab`, or of the one before if that is
    /// `tab` itself. The first tab goes back to the last section.
    #[inline(never)]
    pub fn previous_section(&self, tab: usize) -> usize {
        let first = self.first_of_section(tab);
        if first < tab {
            first
        } else {
            let count = self.pages.len();
            self.first_of_section((tab + count - 1) % count)
        }
    }

    #[inline(never)]
    fn first_of_section(&self, tab: usize) -> usize {
        let section = self.pages[tab].section;
        (0..=tab)
            .rev()
            .take_while(|&before| self.pages[before].section == section)
            .last()
            .unwrap_or(tab)
    }
}

#[cfg(test)]
mod tests {
    use crate::{
        nav::page::{Page, Pages, page, tab_names},
        widgets::COLUMNS,
    };

    const PAGES: [Page<(), ()>; 5] = [
        page("A", 0, [None; COLUMNS]),
        page("A+", 0, [None; COLUMNS]),
        page("B", 1, [None; COLUMNS]),
        page("C", 2, [None; COLUMNS]),
        page("C+", 2, [None; COLUMNS]),
    ];
    const ALL: Pages<(), ()> = Pages {
        pages: &PAGES,
        tabs: &tab_names(&PAGES),
    };

    #[test]
    fn sections_are_stepped_to_their_first_page_and_wrap() {
        assert_eq!(ALL.tabs, ["A", "A+", "B", "C", "C+"]);
        let next = [0, 1, 2, 3, 4].map(|tab| ALL.next_section(tab));
        assert_eq!(next, [2, 2, 3, 0, 0]);
        let previous = [0, 1, 2, 3, 4].map(|tab| ALL.previous_section(tab));
        assert_eq!(previous, [3, 0, 0, 2, 3]);
    }
}
