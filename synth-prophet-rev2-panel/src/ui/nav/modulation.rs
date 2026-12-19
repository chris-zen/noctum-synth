//! The mod matrix of the edit layer: the cursor, and what the encoders change
//! in the route under it.

use synth_prophet::rev2::{
    ControlMessage, DedicatedModSource, LayerTarget, MOD_MATRIX_FREE_SLOT_COUNT, ModDestination,
    ModMatrix, ModMatrixSlot, ModRoute, ModSource, ModulationParam,
};

use crate::ui::{
    draw::math::round,
    nav::{format, format::Text, input::Turn, names, parameters::stepped},
    views::modulation::{Modulation, RouteRow, VISIBLE_ROUTES},
    widgets::column::list_top,
};

/// The free slots, then the routes of the fixed sources.
pub(crate) const ROUTES: usize = MOD_MATRIX_FREE_SLOT_COUNT + DedicatedModSource::COUNT;

pub(crate) type RouteRows<'a> = [RouteRow<'a>; VISIBLE_ROUTES];
pub(crate) type Amounts = [Text; VISIBLE_ROUTES];

pub(crate) const NO_ROUTES: RouteRows<'static> = [RouteRow {
    number: None,
    source: "",
    destination: "",
    amount: 0.0,
    text: "",
    enabled: false,
}; VISIBLE_ROUTES];

#[derive(Default)]
pub(crate) struct ModRoutes {
    matrix: ModMatrix,
    cursor: usize,
}

impl ModRoutes {
    pub(crate) fn sync(&mut self, matrix: &ModMatrix) {
        self.matrix = matrix.clone();
    }

    pub(crate) fn turn_cursor(&mut self, detents: i8) {
        self.cursor = stepped(self.cursor, detents, ROUTES);
    }

    /// Changes what `column` shows of the route under the cursor, and says what
    /// the synth has to do.
    pub(crate) fn turn(&mut self, column: usize, turn: Turn) -> Option<ControlMessage> {
        let detents = turn.detents;
        let route = route(self.cursor);
        let slot = self.slot(self.cursor);
        let parameter = match column {
            0 if matches!(route, ModRoute::Free(_)) => {
                let at = stepped(slot.source.index(), detents, ModSource::ALL.len());
                let source = ModSource::from_index(at);
                (source != slot.source).then_some(ModulationParam::Source(source))
            }
            1 => {
                let at = stepped(slot.destination.index(), detents, ModDestination::COUNT);
                let destination = ModDestination::from_index(at);
                (destination != slot.destination)
                    .then_some(ModulationParam::Destination(destination))
            }
            2 => {
                let percent = round(slot.amount * 100.0);
                let turned = (percent + i32::from(turn.wide_steps())).clamp(-100, 100);
                (turned != percent).then_some(ModulationParam::Amount(turned as f32 / 100.0))
            }
            _ => None,
        }?;
        self.matrix.set_param(route, parameter);
        Some(ControlMessage::SetModulationParam {
            target: LayerTarget::Edit,
            route,
            parameter,
        })
    }

    /// The first column switches the route on and off, the last clears it.
    pub(crate) fn push(&mut self, column: usize) -> Option<ControlMessage> {
        let slot = self.slot(self.cursor);
        let empty = slot.source == ModSource::Off || slot.destination == ModDestination::Off;
        let new = match column {
            // A route with an end missing has nothing to switch on.
            0 if slot.enabled || !empty => ModMatrixSlot {
                enabled: !slot.enabled,
                ..slot
            },
            3 => {
                let mut cleared = ModMatrixSlot::default();
                if let ModRoute::Dedicated(source) = route(self.cursor) {
                    cleared.source = source.source();
                }
                cleared
            }
            _ => return None,
        };
        let route = route(self.cursor);
        self.matrix
            .set(route, new.enabled, new.source, new.destination, new.amount);
        Some(ControlMessage::SetModulation {
            target: LayerTarget::Edit,
            route,
            enabled: new.enabled,
            source: new.source,
            destination: new.destination,
            amount: new.amount,
        })
    }

    pub(crate) fn view<'a>(
        &self,
        rows: &'a mut RouteRows<'a>,
        amounts: &'a mut Amounts,
    ) -> Modulation<'a> {
        let top = list_top(self.cursor, ROUTES, VISIBLE_ROUTES);
        for (n, text) in amounts.iter_mut().enumerate() {
            text.clear();
            format::signed(text, round(self.slot(top + n).amount * 100.0), " %");
        }
        for (n, (row, text)) in rows.iter_mut().zip(amounts).enumerate() {
            let at = top + n;
            let slot = self.slot(at);
            *row = RouteRow {
                number: (at < MOD_MATRIX_FREE_SLOT_COUNT).then(|| at as u8 + 1),
                source: match route(at) {
                    ModRoute::Free(_) => names::source(slot.source),
                    ModRoute::Dedicated(source) => names::dedicated(source),
                },
                destination: names::DESTINATIONS[slot.destination.index()],
                amount: slot.amount,
                text,
                enabled: slot.enabled,
            };
        }
        Modulation {
            rows,
            top,
            cursor: self.cursor,
            total: ROUTES,
        }
    }

    /// The route on row `row`, with the source of a fixed one filled in.
    fn slot(&self, row: usize) -> ModMatrixSlot {
        match route(row) {
            ModRoute::Free(index) => self.matrix.free_slots[index],
            ModRoute::Dedicated(source) => {
                let slot = self.matrix.dedicated[source.index()];
                ModMatrixSlot {
                    enabled: slot.enabled,
                    source: source.source(),
                    destination: slot.destination,
                    amount: slot.amount,
                }
            }
        }
    }
}

/// The route on row `row`, which is below [`ROUTES`].
fn route(row: usize) -> ModRoute {
    match row.checked_sub(MOD_MATRIX_FREE_SLOT_COUNT) {
        None => ModRoute::Free(row),
        Some(fixed) => ModRoute::Dedicated(DedicatedModSource::ALL[fixed]),
    }
}
