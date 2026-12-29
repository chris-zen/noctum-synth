//! The patterns of a layer: choosing and naming one, putting them in order, and
//! adding, copying and removing them.

use eframe::egui::{self, CursorIcon, Rect, Sense, pos2, vec2};

use noctum_core::sequencer::{
    BankEdit, MAX_PATTERNS, Pattern, PatternBank, PatternEdit, PatternName, PatternPosition,
    RowSettings,
};

use crate::{
    icons::{ICON_WIDTH, Icon, icon_button},
    sequencer::SequencerHost,
    theme,
    widgets::segmented::segment,
};

const PATTERN_WIDTH: f32 = 36.0;
const NAME_WIDTH: f32 = 180.0;

/// The patterns of a layer, with what an edit of them needs.
pub(super) struct BankEditor<'a, H> {
    pub host: &'a mut H,
    pub layer: usize,
}

impl<H: SequencerHost> BankEditor<'_, H> {
    pub fn bank(&self) -> &PatternBank {
        self.host.bank(self.layer)
    }

    pub fn apply(&mut self, edit: BankEdit) {
        if self.host.bank_mut(self.layer).apply(edit) {
            self.host.send_edit(self.layer, edit);
        }
    }

    pub fn select(&mut self, pattern: u8, now: bool) {
        if now || pattern != self.bank().selected_index() {
            self.apply(BankEdit::Select { pattern, now });
        }
    }

    /// Adds a pattern at the end, which has the rows of the drums if there are any.
    pub fn add(&mut self, pattern: u8) {
        self.apply(BankEdit::Insert { pattern });
        for (row, drum) in (0..).zip(self.host.drums()) {
            let settings = RowSettings::for_drum(drum.note);
            self.apply(BankEdit::Pattern {
                pattern,
                edit: PatternEdit::InsertRow { row, settings },
            });
        }
    }

    /// Puts a copy of `pattern` after the selected one and selects it. Returns
    /// whether everything has to be sent again for it.
    fn paste(&mut self, pattern: &Pattern) -> bool {
        let bank = self.host.bank_mut(self.layer);
        let before = bank.clone();
        let place = bank.selected_index() + 1;
        if !bank.apply(BankEdit::Insert { pattern: place }) {
            return false;
        }
        if let Some(empty) = bank.get_mut(place) {
            *empty = pattern.clone();
        }
        bank.apply(BankEdit::Select {
            pattern: place,
            now: false,
        });
        !self.host.send_change(self.layer, &before)
    }
}

/// Shows the buttons for the selected pattern, and the patterns. Returns whether
/// everything has to be sent again for what changed.
pub(super) fn show(
    ui: &mut egui::Ui,
    patterns: &mut BankEditor<'_, impl SequencerHost>,
    copied: &mut Option<Pattern>,
    position: Option<PatternPosition>,
) -> bool {
    let reload = ui.horizontal(|ui| {
        let reload = pattern_icons(ui, patterns, copied);
        ui.separator();
        reload
    });
    ui.horizontal_wrapped(|ui| pattern_tiles(ui, patterns, position));
    reload.inner
}

fn pattern_tiles(
    ui: &mut egui::Ui,
    patterns: &mut BankEditor<'_, impl SequencerHost>,
    position: Option<PatternPosition>,
) {
    let selected = patterns.bank().selected_index();
    let playing = position.map(|position| position.pattern);
    let mut tiles = Vec::with_capacity(patterns.bank().patterns().len());
    let mut dragged = None;
    let mut dropped = None;
    let mut chosen = None;
    let count = patterns.bank().patterns().len();
    let spacing = ui.spacing().item_spacing;
    ui.spacing_mut().item_spacing.x = 1.0;
    for pattern in 0..count as u8 {
        let PatternMarks { text, waits } = PatternMarks::new(patterns, pattern, playing);
        let tile = egui::Button::selectable(pattern == selected, text)
            .min_size(vec2(PATTERN_WIDTH, 0.0))
            .sense(Sense::click_and_drag());
        let help = pattern_help(waits);
        let tile = segment(ui, tile, pattern.into(), count);
        let response = ui.add(tile).on_hover_text(help);
        tiles.push(response.rect);
        if response.clicked() {
            chosen = Some((pattern, waits));
        }
        if response.dragged() {
            dragged = Some(pattern);
        }
        if response.drag_stopped() {
            dropped = Some(pattern);
        }
    }
    ui.spacing_mut().item_spacing = spacing;
    ui.add_space(spacing.x);
    let full = patterns.bank().is_full();
    let add = ui
        .add_enabled(
            !full,
            egui::Button::new("+").min_size(vec2(ICON_WIDTH, 0.0)),
        )
        .on_hover_text("Add an empty pattern")
        .on_disabled_hover_text(format!("A layer has up to {MAX_PATTERNS} patterns"));

    let pointer = ui.ctx().pointer_interact_pos();
    if let (Some(_), Some(pointer)) = (dragged, pointer) {
        ui.ctx().set_cursor_icon(CursorIcon::Grabbing);
        let mark = gap_mark(&tiles, gap_at(&tiles, pointer));
        ui.painter()
            .rect_filled(mark, 1.0, theme::drop_mark(ui.visuals()));
    }
    if let (Some(pattern), Some(pointer)) = (dropped, pointer) {
        let gap = gap_at(&tiles, pointer) as u8;
        // Its own place is empty once it is taken away.
        let to = gap - u8::from(gap > pattern);
        if to != pattern {
            patterns.apply(BankEdit::Move { pattern, to });
        }
    } else if let Some((pattern, now)) = chosen {
        patterns.select(pattern, now);
    } else if add.clicked() {
        let pattern = patterns.bank().patterns().len() as u8;
        patterns.add(pattern);
        patterns.select(pattern, false);
    }
}

/// The place between the tiles that is nearest to `pointer`: before the tile of
/// that index, or after the last one.
fn gap_at(tiles: &[Rect], pointer: egui::Pos2) -> usize {
    let distance = |rect: &Rect| {
        // Another line counts more than any distance along the line.
        let lines = (pointer.y - rect.center().y).abs() / rect.height();
        (lines.round(), (pointer.x - rect.center().x).abs())
    };
    let nearest = tiles.iter().enumerate().min_by(|(_, a), (_, b)| {
        let ((a_line, a), (b_line, b)) = (distance(a), distance(b));
        a_line.total_cmp(&b_line).then(a.total_cmp(&b))
    });
    nearest.map_or(0, |(index, rect)| {
        index + usize::from(pointer.x > rect.center().x)
    })
}

fn gap_mark(tiles: &[Rect], gap: usize) -> Rect {
    let (x, tile) = match tiles.get(gap) {
        Some(tile) => (tile.left() - 4.0, tile),
        None => match tiles.last() {
            Some(tile) => (tile.right() + 4.0, tile),
            None => return Rect::NOTHING,
        },
    };
    Rect::from_center_size(pos2(x, tile.center().y), vec2(3.0, tile.height()))
}

/// Rename, copy, paste, duplicate and remove, for the selected pattern.
fn pattern_icons(
    ui: &mut egui::Ui,
    patterns: &mut BankEditor<'_, impl SequencerHost>,
    copied: &mut Option<Pattern>,
) -> bool {
    let full = patterns.bank().is_full();
    let no_room = format!("A layer has up to {MAX_PATTERNS} patterns");
    let selected = patterns.bank().selected_index();
    let mut reload = false;

    let rename = icon_button(ui, Icon::Rename, true).on_hover_text("Name the pattern");
    egui::Popup::menu(&rename)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            if name_field(ui, patterns, rename.clicked()) {
                ui.close();
            }
        });
    if icon_button(ui, Icon::Copy, true)
        .on_hover_text("Copy the pattern, for this layer, the other one or another patch")
        .clicked()
    {
        *copied = Some(patterns.bank().selected().clone());
    }
    let paste = icon_button(ui, Icon::Paste, copied.is_some() && !full)
        .on_hover_text("Paste the copied pattern after this one")
        .on_disabled_hover_text(if full {
            &no_room
        } else {
            "Copy a pattern first"
        });
    if let Some(pattern) = copied.as_ref().filter(|_| paste.clicked()) {
        reload = patterns.paste(pattern);
    }
    if icon_button(ui, Icon::Duplicate, !full)
        .on_hover_text("Duplicate the pattern")
        .on_disabled_hover_text(&no_room)
        .clicked()
    {
        patterns.apply(BankEdit::Duplicate { pattern: selected });
        patterns.select(selected + 1, false);
    }

    let several = patterns.bank().patterns().len() > 1;
    let remove = icon_button(ui, Icon::Remove, several)
        .on_hover_text("Remove the pattern")
        .on_disabled_hover_text("A layer has at least one pattern");
    egui::Popup::menu(&remove)
        .close_behavior(egui::PopupCloseBehavior::CloseOnClickOutside)
        .show(|ui| {
            let pattern = patterns.bank().selected_index();
            let rows = match patterns.bank().selected().rows.len() {
                0 => "It is empty".to_owned(),
                1 => "It has 1 row".to_owned(),
                rows => format!("It has {rows} rows"),
            };
            // A menu leaves the frame of its buttons out.
            let fill = ui.visuals().widgets.open.weak_bg_fill;
            let framed = |name| egui::Button::new(name).fill(fill);
            ui.strong("Remove the selected pattern?");
            ui.label(rows);
            ui.horizontal(|ui| {
                if ui.add(framed("Remove")).clicked() {
                    patterns.apply(BankEdit::Remove { pattern });
                    ui.close();
                }
                if ui.add(framed("Cancel")).clicked() {
                    ui.close();
                }
            });
        });
    reload
}

/// The name of the selected pattern to edit, with the keyboard on it if `focus`.
/// Returns whether the user is done.
fn name_field(
    ui: &mut egui::Ui,
    patterns: &mut BankEditor<'_, impl SequencerHost>,
    focus: bool,
) -> bool {
    let selected = patterns.bank().selected();
    let mut name = selected.name.as_str().to_owned();
    let field = egui::TextEdit::singleline(&mut name)
        .hint_text(patterns.host.unnamed_pattern(selected))
        .desired_width(NAME_WIDTH);
    let response = ui.add(field);
    if focus {
        response.request_focus();
    }
    if response.changed() {
        let pattern = patterns.bank().selected_index();
        for part in PatternName::new(&name).parts() {
            let edit = PatternEdit::SetNamePart(part);
            patterns.apply(BankEdit::Pattern { pattern, edit });
        }
    }
    response.lost_focus() && ui.input(|input| input.key_pressed(egui::Key::Enter))
}

/// How a pattern reads where one is chosen: its name, with `▶` while it plays
/// and `…` while it waits to.
pub(super) struct PatternMarks {
    pub text: String,
    pub waits: bool,
}

impl PatternMarks {
    pub fn new(
        patterns: &BankEditor<'_, impl SequencerHost>,
        pattern: u8,
        playing: Option<u8>,
    ) -> Self {
        let selected = patterns.bank().selected_index();
        let shown = &patterns.bank().patterns()[usize::from(pattern)];
        let mut text = pattern_name(patterns.host, shown).to_owned();
        if playing == Some(pattern) {
            text.push_str(" ▶");
        }
        let waits = pattern == selected && playing.is_some_and(|playing| playing != selected);
        if waits {
            text.push_str(" …");
        }
        Self { text, waits }
    }
}

/// The hover text of a pattern that can be chosen.
pub(super) fn pattern_help(waits: bool) -> &'static str {
    if waits {
        "Waits for the end of the loop, or for a key if each plays a step. Click again to play \
         it now"
    } else {
        "Click to edit and play it, once the loop of the current one ends"
    }
}

/// The name that the user gave a pattern, or else the instrument's for it.
pub(super) fn pattern_name<'a>(host: &impl SequencerHost, pattern: &'a Pattern) -> &'a str {
    let name = pattern.name.as_str().trim();
    if name.is_empty() {
        host.unnamed_pattern(pattern)
    } else {
        name
    }
}

#[cfg(test)]
mod tests {
    use noctum_core::sequencer::RowSettings;

    use crate::sequencer::test_host::FakeHost;

    use super::*;

    #[test]
    fn a_pattern_without_a_name_has_the_one_the_instrument_gives_it() {
        let host = FakeHost::default();
        let name = |pattern: &Pattern| pattern_name(&host, pattern).to_owned();
        assert_eq!(name(&with_rows(0)), "Empty");
        let mut pattern = with_rows(1);
        assert_eq!(name(&pattern), "Pattern");
        pattern.name = PatternName::new(" Bass ");
        assert_eq!(name(&pattern), "Bass");
        pattern.name = PatternName::new("  ");
        assert_eq!(name(&pattern), "Pattern");
    }

    #[test]
    fn a_pattern_drops_at_the_nearest_gap_of_the_line_under_the_pointer() {
        let tile = |x: f32, y: f32| Rect::from_min_size(pos2(x, y), vec2(40.0, 20.0));
        let tiles = [tile(0.0, 0.0), tile(50.0, 0.0), tile(0.0, 26.0)];
        for (x, y, gap) in [
            (-5.0, 10.0, 0),
            (30.0, 10.0, 1),
            (60.0, 10.0, 1),
            (300.0, 10.0, 2),
            (5.0, 40.0, 2),
            (300.0, 40.0, 3),
        ] {
            assert_eq!(gap_at(&tiles, pos2(x, y)), gap, "{x} {y}");
        }
    }

    #[test]
    fn a_pasted_pattern_follows_the_selected_one_here_and_in_what_plays() {
        let mut host = host_with_two_patterns();
        let mut copied = with_rows(3);
        copied.name = PatternName::new("Bass");
        let mut editor = BankEditor {
            host: &mut host,
            layer: 0,
        };
        assert!(!editor.paste(&copied));
        let bank = &host.banks[0];
        let rows: Vec<_> = bank.patterns().iter().map(|it| it.rows.len()).collect();
        assert_eq!((rows, bank.selected_index()), (vec![1, 3, 2], 1));
        assert_eq!(bank.selected().name, copied.name);
        assert_eq!(&host.played[0], bank);
    }

    #[test]
    fn a_paste_too_large_for_edits_asks_for_everything_to_be_sent_again() {
        let mut host = host_with_two_patterns();
        host.refuses_changes = true;
        let played = host.played[0].clone();
        let mut editor = BankEditor {
            host: &mut host,
            layer: 0,
        };
        assert!(editor.paste(&with_rows(3)));
        assert_eq!(host.played[0], played);
        assert_eq!(host.banks[0].patterns().len(), 3);
    }

    fn host_with_two_patterns() -> FakeHost {
        let mut host = FakeHost::default();
        host.banks[0] = PatternBank::from_patterns([with_rows(1), with_rows(2)], 0);
        host.played = host.banks.clone();
        host
    }

    fn with_rows(count: u8) -> Pattern {
        let mut pattern = Pattern::default();
        for row in 0..count {
            pattern.apply(PatternEdit::InsertRow {
                row,
                settings: RowSettings::for_note(36 + row),
            });
        }
        pattern
    }
}
