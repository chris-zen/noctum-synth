//! A page of parameters: tabs on top, four columns, an optional graph and four
//! switches.

use embedded_graphics::{pixelcolor::Rgb565, prelude::*};

use crate::{
    draw::canvas::{Canvas, Paint},
    widgets::{
        COLUMNS,
        chrome::bottom_rule,
        column::{Column, LONG_LIST, SHORT_LIST},
        switch::{Toggle, toggles},
        tabs::Tabs,
    },
};

/// The room for a graph, from this row on and this high.
pub const GRAPH_Y: i32 = 166;
pub const GRAPH_HEIGHT: i32 = 38;

#[derive(Clone, Copy, Debug)]
pub struct Parameters<'a, G> {
    pub tabs: &'a [&'a str],
    pub tab: usize,
    pub columns: [Option<Column<'a>>; COLUMNS],
    pub toggles: [Option<Toggle<'a>>; COLUMNS],
    pub graph: Option<G>,
}

impl<G: Paint> Parameters<'_, G> {
    pub fn draw<D>(&self, canvas: &mut Canvas<'_, D>)
    where
        D: DrawTarget<Color = Rgb565>,
    {
        let tabs = Tabs {
            names: self.tabs,
            open: self.tab,
        };
        tabs.draw(canvas);
        let rows = match self.graph {
            Some(_) => SHORT_LIST,
            None => LONG_LIST,
        };
        for (index, column) in self.columns.iter().enumerate() {
            if let Some(column) = column {
                column.draw(canvas, index, rows);
            }
        }
        toggles(canvas, &self.toggles);
        if let Some(graph) = &self.graph {
            graph.paint(canvas);
        }
        bottom_rule(canvas);
    }
}
