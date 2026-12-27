//! Draws a page without a window and compares what was painted with a record
//! on disk: every text with its rectangle and colour, and every frame, knob and
//! mark. A change of layout or colour fails the test.
//!
//! For the tests of the crates that draw, which switch on the feature
//! `test-support` in their dev-dependencies. [`check`] draws one case at the
//! narrowest and at a usual width, in both themes. Nothing drawn may come from
//! the machine: give the page fixed lists, times and folders.
//!
//! After an intended change, rewrite the records and review their diff:
//!
//! ```sh
//! UPDATE_LAYOUT_RECORDS=1 cargo test -p <crate> layout_record
//! ```

use std::{fmt::Write as _, fs, path::Path};

use eframe::egui::{
    self, Color32, Pos2, Rect, Shape,
    epaint::{ColorMode, PathStroke},
};

use crate::widgets::KNOB_SIZE;

/// The narrowest supported window, and a usual one.
const WIDTHS: [f32; 2] = [900.0, 1300.0];
/// Frames for row heights and animations to settle.
const SETTLE_FRAMES: usize = 4;
const UPDATE_VARIABLE: &str = "UPDATE_LAYOUT_RECORDS";
const SHOWN_DIFFERENCES: usize = 8;

/// Draws a case at every width and theme and compares each with its record in
/// `dir`. `height` is that of the window, and `draw` draws its frames.
pub fn check(dir: &Path, case: &str, height: f32, draw: impl Fn(&mut Screen)) {
    let mut failures = String::new();
    for width in WIDTHS {
        for (theme, dark) in [("dark", true), ("light", false)] {
            let mut screen = Screen::new(egui::vec2(width, height), dark);
            draw(&mut screen);
            let name = format!("{case}-{width}-{theme}.txt");
            if let Err(difference) = compare(dir, &name, &screen.record) {
                let _ = writeln!(failures, "{difference}");
            }
        }
    }
    assert!(
        failures.is_empty(),
        "{failures}\nIf the change is intended, run with {UPDATE_VARIABLE}=1 and review the diff."
    );
}

/// Compares `drawn`, any text, with the record `name` in `dir`, or writes it there.
pub fn compare(dir: &Path, name: &str, drawn: &str) -> Result<(), String> {
    let path = dir.join(name);
    if std::env::var_os(UPDATE_VARIABLE).is_some() {
        fs::create_dir_all(dir).unwrap();
        fs::write(path, drawn).unwrap();
        return Ok(());
    }
    let recorded = fs::read_to_string(&path).map_err(|err| format!("{name}: {err}"))?;
    if recorded == drawn {
        return Ok(());
    }
    let (old, new): (Vec<_>, Vec<_>) = (recorded.lines().collect(), drawn.lines().collect());
    let mut message = format!("{name}: {} lines recorded, {} drawn", old.len(), new.len());
    let differing = (0..old.len().max(new.len())).filter(|&line| old.get(line) != new.get(line));
    for line in differing.take(SHOWN_DIFFERENCES) {
        let shown = |lines: &[&str]| lines.get(line).copied().unwrap_or("(nothing)").to_owned();
        let _ = write!(
            message,
            "\n  line {}\n    recorded {}\n    drawn    {}",
            line + 1,
            shown(&old),
            shown(&new)
        );
    }
    Err(message)
}

/// A window that is not there, and what its last frame painted.
pub struct Screen {
    pub ctx: egui::Context,
    size: egui::Vec2,
    time: f64,
    record: String,
    texts: Vec<(String, Rect)>,
    knobs: Vec<Pos2>,
}

impl Screen {
    pub fn new(size: egui::Vec2, dark: bool) -> Self {
        let ctx = egui::Context::default();
        ctx.set_visuals(if dark {
            egui::Visuals::dark()
        } else {
            egui::Visuals::light()
        });
        Self {
            ctx,
            size,
            time: 0.0,
            record: String::new(),
            texts: Vec::new(),
            knobs: Vec::new(),
        }
    }

    /// Draws `page` until it has settled. It gets the whole window.
    pub fn settle(&mut self, mut page: impl FnMut(&mut egui::Ui)) {
        for _ in 0..SETTLE_FRAMES {
            self.frame(Vec::new(), &mut page);
        }
    }

    /// Clicks the last text reading `text`, then moves the pointer away.
    pub fn click(&mut self, text: &str, page: impl FnMut(&mut egui::Ui)) {
        let place = self.texts.iter().rfind(|(shown, _)| shown == text);
        self.click_place(text, place.map(|(_, area)| area.center()), page);
    }

    /// Clicks the first one: that of the bars, if the page has it too.
    pub fn click_first(&mut self, text: &str, page: impl FnMut(&mut egui::Ui)) {
        let place = self.texts.iter().find(|(shown, _)| shown == text);
        self.click_place(text, place.map(|(_, area)| area.center()), page);
    }

    fn click_place(
        &mut self,
        text: &str,
        place: Option<egui::Pos2>,
        mut page: impl FnMut(&mut egui::Ui),
    ) {
        let pos = place.unwrap_or_else(|| panic!("{text:?} is not drawn"));
        for pressed in [true, false] {
            let events = vec![
                egui::Event::PointerMoved(pos),
                egui::Event::PointerButton {
                    pos,
                    button: egui::PointerButton::Primary,
                    pressed,
                    modifiers: egui::Modifiers::NONE,
                },
            ];
            self.frame(events, &mut page);
        }
        self.frame(vec![egui::Event::PointerGone], &mut page);
        self.settle(page);
    }

    /// Every text of the last frame with the box around it.
    pub fn texts(&self) -> &[(String, Rect)] {
        &self.texts
    }

    /// The centre of every knob of the last frame that can be clicked, in the order
    /// they were drawn. The small knob of the master volume is not one of them.
    pub fn knobs(&self) -> &[Pos2] {
        &self.knobs
    }

    /// Clicks `button` at `pos` once, or twice as fast as a double click.
    pub fn click_at(
        &mut self,
        pos: Pos2,
        button: egui::PointerButton,
        times: usize,
        mut page: impl FnMut(&mut egui::Ui),
    ) {
        // What was clicked before is not the first click of this.
        self.frame(Vec::new(), &mut page);
        self.frame(vec![egui::Event::PointerMoved(pos)], &mut page);
        for pressed in [true, false].repeat(times) {
            let event = egui::Event::PointerButton {
                pos,
                button,
                pressed,
                modifiers: egui::Modifiers::NONE,
            };
            self.frame_after(0.05, vec![event], &mut page);
        }
        self.settle(page);
    }

    pub fn double_click(&mut self, pos: Pos2, page: impl FnMut(&mut egui::Ui)) {
        self.click_at(pos, egui::PointerButton::Primary, 2, page);
    }

    /// Presses the button at `from`, moves by `by` and lets go.
    pub fn drag(&mut self, from: Pos2, by: egui::Vec2, mut page: impl FnMut(&mut egui::Ui)) {
        let button = |pos, pressed| egui::Event::PointerButton {
            pos,
            button: egui::PointerButton::Primary,
            pressed,
            modifiers: egui::Modifiers::NONE,
        };
        self.frame(vec![egui::Event::PointerMoved(from)], &mut page);
        self.frame(vec![button(from, true)], &mut page);
        self.frame(vec![egui::Event::PointerMoved(from + by)], &mut page);
        self.frame(vec![button(from + by, false)], &mut page);
        self.settle(page);
    }

    /// Draws one frame with `events`, half a second after the last.
    pub fn frame(&mut self, events: Vec<egui::Event>, page: &mut impl FnMut(&mut egui::Ui)) {
        self.frame_after(0.5, events, page);
    }

    fn frame_after(
        &mut self,
        seconds: f64,
        events: Vec<egui::Event>,
        page: &mut impl FnMut(&mut egui::Ui),
    ) {
        self.time += seconds;
        let input = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(egui::Pos2::ZERO, self.size)),
            time: Some(self.time),
            events,
            ..Default::default()
        };
        let output = self.ctx.run_ui(input, |ui| page(ui));
        self.record.clear();
        self.texts.clear();
        self.knobs.clear();
        for clipped in &output.shapes {
            self.add(&clipped.shape, clipped.clip_rect);
        }
    }

    fn add(&mut self, shape: &Shape, clip: Rect) {
        let line = match shape {
            Shape::Noop => return,
            Shape::Vec(shapes) => {
                for shape in shapes {
                    self.add(shape, clip);
                }
                return;
            }
            Shape::Text(text) => {
                if text.galley.text().is_empty() {
                    return;
                }
                let area = text.galley.rect.translate(text.pos.to_vec2());
                self.texts.push((text.galley.text().to_owned(), area));
                let mut styles: Vec<String> = Vec::new();
                for section in &text.galley.job.sections {
                    let format = &section.format;
                    let mut color = text.override_text_color.unwrap_or(format.color);
                    if color == Color32::PLACEHOLDER {
                        color = text.fallback_color;
                    }
                    let style = format!(
                        "{}@{}{}",
                        hex(color.gamma_multiply(text.opacity_factor)),
                        number(format.font_id.size),
                        if format.font_id.family == egui::FontFamily::Monospace {
                            "mono"
                        } else {
                            ""
                        }
                    );
                    if !styles.contains(&style) {
                        styles.push(style);
                    }
                }
                format!(
                    "text {} {} {:?}",
                    rect(area),
                    styles.join(","),
                    text.galley.text()
                )
            }
            Shape::Rect(shape) => {
                if !visible(shape.fill, shape.stroke.width, shape.stroke.color)
                    && shape.brush.is_none()
                {
                    return;
                }
                format!(
                    "rect {} fill {} stroke {} {} {:?} round {:?}",
                    rect(shape.rect),
                    hex(shape.fill),
                    number(shape.stroke.width),
                    hex(shape.stroke.color),
                    shape.stroke_kind,
                    [
                        shape.corner_radius.nw,
                        shape.corner_radius.ne,
                        shape.corner_radius.sw,
                        shape.corner_radius.se
                    ],
                )
            }
            Shape::Circle(circle) => {
                // The outline of a knob's dial.
                let outline = circle.radius == KNOB_SIZE / 2.0 && circle.stroke.width > 0.0;
                if outline && clip.contains(circle.center) {
                    self.knobs.push(circle.center);
                }
                format!(
                    "circle {} {} r {} fill {} stroke {} {}",
                    number(circle.center.x),
                    number(circle.center.y),
                    number(circle.radius),
                    hex(circle.fill),
                    number(circle.stroke.width),
                    hex(circle.stroke.color),
                )
            }
            Shape::LineSegment { points, stroke } => format!(
                "line {} stroke {} {}",
                outline(points),
                number(stroke.width),
                hex(stroke.color)
            ),
            Shape::Path(path) => format!(
                "path {} closed {} fill {} {}",
                outline(&path.points),
                path.closed,
                hex(path.fill),
                path_stroke(&path.stroke)
            ),
            Shape::QuadraticBezier(curve) => format!(
                "quadratic {} fill {} {}",
                outline(&curve.points),
                hex(curve.fill),
                path_stroke(&curve.stroke)
            ),
            Shape::CubicBezier(curve) => format!(
                "cubic {} fill {} {}",
                outline(&curve.points),
                hex(curve.fill),
                path_stroke(&curve.stroke)
            ),
            Shape::Mesh(mesh) => {
                let points: Vec<_> = mesh.vertices.iter().map(|vertex| vertex.pos).collect();
                let mut colors: Vec<String> = Vec::new();
                for vertex in &mesh.vertices {
                    let color = hex(vertex.color);
                    if !colors.contains(&color) {
                        colors.push(color);
                    }
                }
                format!("mesh {} {}", outline(&points), colors.join(","))
            }
            other => panic!("a kind of shape the record does not know: {other:?}"),
        };
        self.record.push_str(&line);
        // Only where the clip cuts it, as a scroll area or a narrow column does.
        if !clip.contains_rect(shape.visual_bounding_rect()) {
            let _ = write!(self.record, " clip {}", rect(clip));
        }
        self.record.push('\n');
    }
}

fn visible(fill: Color32, stroke_width: f32, stroke: Color32) -> bool {
    fill != Color32::TRANSPARENT || (stroke_width > 0.0 && stroke != Color32::TRANSPARENT)
}

/// The box around the points, and their count, ends and mean, which move when
/// a knob turns or a mark changes.
fn outline(points: &[egui::Pos2]) -> String {
    let (Some(first), Some(last)) = (points.first(), points.last()) else {
        return "empty".to_owned();
    };
    let sum = points
        .iter()
        .fold(egui::Vec2::ZERO, |sum, point| sum + point.to_vec2());
    let mean = sum / points.len() as f32;
    format!(
        "{} n {} from {} {} to {} {} mean {} {}",
        rect(Rect::from_points(points)),
        points.len(),
        number(first.x),
        number(first.y),
        number(last.x),
        number(last.y),
        number(mean.x),
        number(mean.y),
    )
}

fn path_stroke(stroke: &PathStroke) -> String {
    let color = match &stroke.color {
        ColorMode::Solid(color) => hex(*color),
        ColorMode::UV(_) => "by position".to_owned(),
    };
    format!("stroke {} {color}", number(stroke.width))
}

fn rect(rect: Rect) -> String {
    format!(
        "[{} {} {} {}]",
        number(rect.min.x),
        number(rect.min.y),
        number(rect.width()),
        number(rect.height())
    )
}

fn number(value: f32) -> String {
    // Adding zero turns -0.0 into 0.0.
    format!("{:.1}", (value * 10.0).round() / 10.0 + 0.0)
}

fn hex(color: Color32) -> String {
    let [r, g, b, a] = color.to_array();
    format!("#{r:02x}{g:02x}{b:02x}{a:02x}")
}
