//! The mod matrix: the cursor, and what the encoders change in the route under
//! it.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use noctum_panel::{
    draw::{
        canvas::{Canvas, Paint},
        math::round,
    },
    nav::{
        format::{self, Text},
        input::Turn,
        stepped,
        values::Values,
    },
    views::routes::{NO_ROUTES, RouteRow, RouteRows, Routes, VISIBLE_ROUTES},
    widgets::switch::Toggle,
};
use noctum_selkie::{MOD_ENABLED_PARAMS, MOD_SLOT_PARAMS, MOD_SLOTS, ModDestination, ModSource};

/// All routes are on the screen at once.
const _: () = assert!(MOD_SLOTS <= VISIBLE_ROUTES);

const CLEAR: Toggle<'static> = Toggle {
    label: "Clear",
    on: false,
};

/// Room for the rows and words of the matrix.
pub struct Room<'a> {
    rows: RouteRows<'a>,
    amounts: [Text; MOD_SLOTS],
}

impl Default for Room<'_> {
    fn default() -> Self {
        Self {
            rows: NO_ROUTES,
            amounts: Default::default(),
        }
    }
}

/// The view of the mod matrix.
#[derive(Clone, Copy, Debug)]
pub struct MatrixScreen<'a>(pub Routes<'a>);

impl Paint for MatrixScreen<'_> {
    fn paint<D>(&self, canvas: &mut Canvas<'_, D>)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        self.0.draw(canvas);
    }
}

#[derive(Default)]
pub(crate) struct Matrix {
    cursor: usize,
}

impl Matrix {
    pub(crate) fn turn_cursor(&mut self, detents: i8) {
        self.cursor = stepped(self.cursor, detents, MOD_SLOTS);
    }

    /// The first three encoders change the source, the destination and the
    /// amount. Returns whether `column` is one of them.
    pub(crate) fn turn(&mut self, column: usize, turn: Turn, values: &mut Values) -> bool {
        let route = MOD_SLOT_PARAMS[self.cursor];
        match route.get(column) {
            Some(&id) => {
                values.turn(id, turn);
                true
            }
            None => false,
        }
    }

    /// The first push switches the route on or off, the fourth clears it.
    pub(crate) fn push(&mut self, column: usize, values: &mut Values) -> bool {
        let enabled = MOD_ENABLED_PARAMS[self.cursor];
        match column {
            0 => {
                let on = values.get(enabled) >= 0.5;
                values.set(enabled, if on { 0.0 } else { 1.0 });
            }
            3 => {
                for id in MOD_SLOT_PARAMS[self.cursor] {
                    // Off, the first destination and no amount.
                    values.set(id, 0.0);
                }
                values.set(enabled, 1.0);
            }
            _ => return false,
        }
        true
    }

    pub(crate) fn view<'a>(&self, values: &Values, room: &'a mut Room<'a>) -> MatrixScreen<'a> {
        let Room { rows, amounts } = room;
        for (&[_, _, amount], text) in MOD_SLOT_PARAMS.iter().zip(amounts.iter_mut()) {
            text.clear();
            format::signed(text, round(values.get(amount) * 100.0), " %");
        }
        let routes = MOD_SLOT_PARAMS.iter().zip(amounts);
        for (n, (row, (&[source, destination, amount], text))) in
            rows.iter_mut().zip(routes).enumerate()
        {
            let source = ModSource::ALL.get(values.choice(source));
            let destination = ModDestination::ALL.get(values.choice(destination));
            *row = RouteRow {
                number: Some(n as u8 + 1),
                source: source.map_or("", |it| it.name()),
                destination: destination.map_or("", |it| it.name()),
                amount: values.get(amount),
                text,
                enabled: source != Some(&ModSource::Off)
                    && values.get(MOD_ENABLED_PARAMS[n]) >= 0.5,
            };
        }
        MatrixScreen(Routes {
            title: "MOD MATRIX",
            rows: &rows[..MOD_SLOTS],
            top: 0,
            cursor: self.cursor,
            total: MOD_SLOTS,
            toggles: [
                Some(Toggle {
                    label: "On",
                    on: values.get(MOD_ENABLED_PARAMS[self.cursor]) >= 0.5,
                }),
                None,
                None,
                Some(CLEAR),
            ],
        })
    }
}
