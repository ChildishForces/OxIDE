//! The font viewer (D-545), after Font Book: a page of collapsible
//! sections, each drawn in the font itself through the text system (its
//! faces registered under private family names, so an installed font of
//! the same name never stands in):
//!
//! - **Preview:** the alphabet, both cases, and the digits, large;
//! - **Example:** "The quick brown fox…" at sizes from 12 to 72 px;
//! - **Repertoire:** every character the face has a glyph for, on tiles in
//!   a grid; only the rows a frame's damage touches are drawn.
//!
//! A collection (TTC) has a style picker in the toolbar.

use std::cell::Cell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use oxide_render::{Icon, Quad, Rect, ShapedLine, TextStyle};
use oxide_ui::kit::taffy::{Dimension, FlexDirection, LengthPercentage, Style};
use oxide_ui::kit::widgets::{Label, Panel, PopUpButton, Slider, scroll_view};
use oxide_ui::kit::{AccessCx, DrawCx, Event, EventCx, MeasureCx, Widget, WidgetId, WidgetTree};
use oxide_ui::theme;

use super::{bar_host, bytes_text, face_style};

/// One face of the file, as a font of its own, under a private family.
struct Face {
    family: String,
    /// Its name to show: "Inter Bold".
    name: String,
    weight: f32,
    bytes: Arc<Vec<u8>>,
    chars: Vec<char>,
    /// A variable font's axes and the values the sliders set (D-557).
    axes: Vec<oxide_render::FontAxis>,
    values: std::cell::RefCell<Vec<f32>>,
}

/// The file's faces and which is shown, shared by the page's parts.
struct Font {
    faces: Vec<Face>,
    current: Cell<usize>,
}

impl Font {
    fn face(&self) -> &Face {
        &self.faces[self.current.get().min(self.faces.len() - 1)]
    }

    /// The face's axes at the sliders' values, as CSS's
    /// `font-variation-settings` (empty for a static font).
    fn variations(&self) -> String {
        let face = self.face();
        let values = face.values.borrow();
        face.axes
            .iter()
            .zip(values.iter())
            .map(|(a, v)| format!("\"{}\" {v}", a.tag))
            .collect::<Vec<_>>()
            .join(", ")
    }

    /// Its style at `size`, the text system knowing the face.
    fn style(&self, text: &mut oxide_render::TextSystem, size: f32) -> TextStyle {
        let face = self.face();
        text.register_font(&face.family, face.bytes.clone());
        TextStyle {
            family: face.family.clone().into(),
            size,
            line_height: 1.25,
            cell_grid: false,
            weight: face.weight,
            ligatures: true,
        }
    }
}

/// The font tab for a file's bytes: its toolbar (the info line and, for a
/// collection, the style picker), then the sections.
pub(super) fn open(tree: &mut WidgetTree, data: &[u8], len: u64) -> Result<WidgetId, String> {
    static NEXT: AtomicU64 = AtomicU64::new(1);
    let file = NEXT.fetch_add(1, Ordering::Relaxed);
    let listed = oxide_render::font_faces(data);
    let faces: Vec<Face> = listed
        .iter()
        .enumerate()
        .filter_map(|(i, f)| {
            let bytes = oxide_render::font_face_bytes(data, i)?;
            let axes = oxide_render::font_axes(&bytes, 0);
            let values = std::cell::RefCell::new(axes.iter().map(|a| a.default).collect());
            Some(Face {
                axes,
                values,
                family: format!("OxideFontViewer{file}x{i}"),
                name: format!("{} {}", f.family, face_style(f)),
                weight: f.weight as f32,
                chars: oxide_render::font_characters(&bytes, 0)
                    .into_iter()
                    .filter(|&c| shows_ink(c))
                    .collect(),
                bytes: Arc::new(bytes),
            })
        })
        .collect();
    let Some(first) = listed.first() else {
        return Err("not a font this viewer can read".into());
    };
    if faces.is_empty() {
        return Err("not a font this viewer can read".into());
    }
    let info = if faces.len() == 1 {
        let variable = if faces[0].axes.is_empty() {
            String::new()
        } else {
            " \u{b7} variable".to_string()
        };
        format!("{}{variable} \u{b7} {}", faces[0].name, bytes_text(len))
    } else {
        format!(
            "{} \u{b7} {} styles \u{b7} {}",
            first.family,
            faces.len(),
            bytes_text(len)
        )
    };
    let names: Vec<String> = faces.iter().map(|f| f.name.clone()).collect();
    let font = Rc::new(Font {
        faces,
        current: Cell::new(0),
    });
    let (host, bar) = bar_host(tree, &info);
    let pad = LengthPercentage::length;
    let (_, doc) = scroll_view(
        tree,
        host,
        Style {
            flex_direction: FlexDirection::Column,
            padding: oxide_ui::kit::taffy::Rect {
                left: pad(24.0),
                right: pad(24.0),
                top: pad(8.0),
                bottom: pad(24.0),
            },
            ..Default::default()
        },
    );
    let preview = section(
        tree,
        doc,
        "Preview",
        FontLines::new(
            font.clone(),
            vec![
                (None, "ABCDEFGHIJKLMNOPQRSTUVWXYZ".into(), 40.0),
                (None, "abcdefghijklmnopqrstuvwxyz".into(), 40.0),
                (None, "1234567890".into(), 40.0),
            ],
            "Preview",
        ),
    );
    let fox = section(
        tree,
        doc,
        "Example",
        FontLines::new(
            font.clone(),
            SAMPLE_SIZES
                .iter()
                .map(|&s| (Some(format!("{s}")), SAMPLE.to_string(), s))
                .collect(),
            "Example",
        ),
    );
    let repertoire = section(tree, doc, "Repertoire", Repertoire::new(font.clone()));
    // A variable font's axes: a slider each, a group per face (D-557).
    let shown = [preview, fox, repertoire];
    let groups: Vec<WidgetId> = (0..font.faces.len())
        .map(|f| axis_sliders(tree, bar, &font, f, shown))
        .collect();
    // A collection: which style the page shows.
    if names.len() > 1 {
        let font = font.clone();
        tree.add_child(
            bar,
            PopUpButton::new(names, 0).small().on_change(move |cx, i| {
                font.current.set(i);
                for (f, g) in groups.iter().enumerate() {
                    cx.set_hidden(*g, f != i || font.faces[f].axes.is_empty());
                }
                // Its lines shaped again, its repertoire measured again.
                for id in [preview, fox] {
                    if let Some(w) = cx.widget_mut::<FontLines>(id) {
                        w.shaped.clear();
                    }
                }
                if let Some(w) = cx.widget_mut::<Repertoire>(repertoire) {
                    w.shaped.clear();
                }
                cx.set_needs_layout();
            }),
        );
    }
    Ok(host)
}

/// Whether a character draws something: not a space, a control or an
/// invisible format character (a tile of nothing says nothing).
fn shows_ink(c: char) -> bool {
    !c.is_whitespace()
        && !c.is_control()
        && !matches!(
            c,
            '\u{ad}' | '\u{34f}' | '\u{180e}' | '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}'
                | '\u{2060}'..='\u{206f}' | '\u{feff}' | '\u{fe00}'..='\u{fe0f}'
        )
}

/// Face `f`'s axis sliders in the toolbar: each axis's name, a slider over
/// its range and its value; moving one redraws the page (`shown`: the
/// sections). Hidden unless the face is the one shown. Returns the group.
fn axis_sliders(
    tree: &mut WidgetTree,
    bar: WidgetId,
    font: &Rc<Font>,
    f: usize,
    shown: [WidgetId; 3],
) -> WidgetId {
    let pad = LengthPercentage::length;
    let group = tree.add_child(
        bar,
        Panel::new(Style {
            flex_direction: FlexDirection::Row,
            flex_shrink: 0.0,
            align_items: oxide_ui::kit::taffy::AlignItems::CENTER,
            gap: oxide_ui::kit::taffy::Size {
                width: pad(6.0),
                height: pad(0.0),
            },
            margin: oxide_ui::kit::taffy::Rect {
                left: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                right: oxide_ui::kit::taffy::LengthPercentageAuto::length(8.0),
                top: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
                bottom: oxide_ui::kit::taffy::LengthPercentageAuto::length(0.0),
            },
            ..Default::default()
        }),
    );
    let face = &font.faces[f];
    for (a, axis) in face.axes.iter().enumerate() {
        tree.add_child(
            group,
            Label::new(axis.name.clone()).color(theme::TEXT_MUTED),
        );
        let format = {
            let fine = axis.max - axis.min <= 10.0;
            move |v: f32| {
                if fine {
                    format!("{v:.1}")
                } else {
                    format!("{}", v.round() as i64)
                }
            }
        };
        let value = tree.add(Label::new(format(axis.default)).with_style(Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::length(32.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }));
        let font = font.clone();
        tree.add_child(
            group,
            Slider::new(axis.min, axis.max, axis.default)
                .width(100.0)
                .labeled(axis.name.clone())
                .on_change(move |cx, v| {
                    if let Some(x) = font.faces[f].values.borrow_mut().get_mut(a) {
                        *x = v;
                    }
                    if let Some(l) = cx.widget_mut::<Label>(value) {
                        l.set_text(format(v));
                    }
                    for id in shown {
                        if let Some(w) = cx.widget_mut::<FontLines>(id) {
                            w.shaped.clear();
                        } else if let Some(w) = cx.widget_mut::<Repertoire>(id) {
                            w.shaped.clear();
                        }
                    }
                }),
        );
        tree.append(group, value);
    }
    tree.set_hidden(group, f != 0 || face.axes.is_empty());
    group
}

const SAMPLE: &str = "The quick brown fox jumps over the lazy dog";
const SAMPLE_SIZES: &[f32] = &[12.0, 18.0, 24.0, 36.0, 48.0, 72.0];

/// A section: its header (a click folds or opens it), then `body`.
/// Returns the body's id.
fn section<W: Widget>(tree: &mut WidgetTree, doc: WidgetId, title: &str, body: W) -> WidgetId {
    let header = tree.add_child(doc, SectionHeader::new(title));
    let body = tree.add_child(doc, body);
    if let Some(h) = tree.get_mut_quiet::<SectionHeader>(header) {
        h.body = Some(body);
    }
    body
}

/// A section's title, muted, with a chevron at the right: down while it's
/// open, right while it's folded.
struct SectionHeader {
    title: String,
    open: bool,
    body: Option<WidgetId>,
    shaped: Option<(f32, ShapedLine)>,
}

const HEADER_H: f32 = 40.0;

impl SectionHeader {
    fn new(title: &str) -> Self {
        Self {
            title: title.into(),
            open: true,
            body: None,
            shaped: None,
        }
    }
}

impl Widget for SectionHeader {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::length(HEADER_H),
            },
            ..Default::default()
        }
    }

    fn theme_changed(&mut self) {
        self.shaped = None;
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        if self.shaped.as_ref().is_none_or(|(sc, _)| *sc != s) {
            let mut style = oxide_ui::kit::widgets::ui_style(theme::UI_FONT_SIZE);
            style.weight = 600.0;
            let l = cx
                .text
                .shape_line(&self.title, &[], theme::TEXT_MUTED.get(), &style, s);
            self.shaped = Some((s, l));
        }
        let (_, l) = self.shaped.as_ref().unwrap();
        let y = ((b.y + (b.h - l.height / s) / 2.0) * s).round() / s;
        cx.text.paint_line(cx.scene, l, (b.x, y));
        let icon: &Icon = if self.open {
            oxide_ui::icons::chevron_down()
        } else {
            oxide_ui::icons::chevron_right()
        };
        cx.text.paint_icon(
            cx.scene,
            icon,
            (b.x + b.w - 16.0, b.y + (b.h - 16.0) / 2.0),
            16.0,
            0.7,
        );
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseDown { .. } => {
                self.open = !self.open;
                if let Some(body) = self.body {
                    cx.set_hidden(body, !self.open);
                }
                cx.set_needs_layout();
                cx.set_needs_display();
                cx.accessibility_changed();
                true
            }
            _ => false,
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Button);
        cx.node.set_label(self.title.as_str());
        cx.node.set_expanded(self.open);
    }

    oxide_ui::impl_as_any!();
}

/// Lines of text in the font, each with an optional label (its size) in
/// the UI's font before it. Lines wider than the view are cut at its edge.
struct FontLines {
    font: Rc<Font>,
    lines: Vec<(Option<String>, String, f32)>,
    label: &'static str,
    /// Each line (and its label), shaped at a scale.
    shaped: HashMap<usize, (f32, ShapedLine, Option<ShapedLine>)>,
}

/// The labels' column.
const LABEL_W: f32 = 40.0;

impl FontLines {
    fn new(font: Rc<Font>, lines: Vec<(Option<String>, String, f32)>, label: &'static str) -> Self {
        Self {
            font,
            lines,
            label,
            shaped: HashMap::new(),
        }
    }

    fn line_h(size: f32) -> f32 {
        (size * 1.25).ceil() + 6.0
    }
}

impl Widget for FontLines {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn theme_changed(&mut self) {
        self.shaped.clear();
    }

    fn measure(&mut self, _cx: &mut MeasureCx, width: Option<f32>) -> (f32, f32) {
        let h = self.lines.iter().map(|l| Self::line_h(l.2)).sum::<f32>() + 8.0;
        (width.unwrap_or(0.0), h)
    }

    fn clips_to_bounds(&self) -> bool {
        true
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let labels = self.lines.iter().any(|l| l.0.is_some());
        let x = if labels { b.x + LABEL_W } else { b.x };
        let mut y = b.y;
        for (i, (label, text, size)) in self.lines.iter().enumerate() {
            let h = Self::line_h(*size);
            let row = Rect::new(b.x, y, b.w, h);
            y += h;
            if !cx.scene.shows(row) {
                continue;
            }
            if self.shaped.get(&i).is_none_or(|e| e.0 != s) {
                let style = self.font.style(cx.text, *size);
                let line = cx.text.shape_line_varied(
                    text,
                    theme::TEXT.get(),
                    &style,
                    &self.font.variations(),
                    s,
                );
                let label = label.as_ref().map(|l| {
                    let style = oxide_ui::kit::widgets::ui_style(11.0);
                    cx.text
                        .shape_line(l, &[], theme::TEXT_MUTED.get(), &style, s)
                });
                self.shaped.insert(i, (s, line, label));
            }
            let (_, line, label) = &self.shaped[&i];
            let top = ((row.y + (h - line.height / s) / 2.0) * s).round() / s;
            cx.text.paint_line(cx.scene, line, (x, top));
            if let Some(l) = label {
                let ly = ((row.y + (h - l.height / s) / 2.0) * s).round() / s;
                cx.text.paint_line(cx.scene, l, (b.x, ly));
            }
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Group);
        cx.node.set_label(self.label);
    }

    oxide_ui::impl_as_any!();
}

/// Every character the face has, each on a tile, in rows as wide as the
/// view allows. Rows outside the frame's damage aren't drawn, so a font
/// with thousands of characters costs only what's on screen.
struct Repertoire {
    font: Rc<Font>,
    /// Each character's glyph, shaped at a scale (by the face shown).
    shaped: HashMap<char, (f32, ShapedLine)>,
}

const TILE: f32 = 56.0;
const TILE_GAP: f32 = 12.0;
const TILE_GLYPH: f32 = 26.0;

impl Repertoire {
    fn new(font: Rc<Font>) -> Self {
        Self {
            font,
            shaped: HashMap::new(),
        }
    }

    /// Tiles across `w`.
    fn columns(w: f32) -> usize {
        (((w + TILE_GAP) / (TILE + TILE_GAP)).floor() as usize).max(1)
    }

    fn height(&self, w: f32) -> f32 {
        let n = self.font.face().chars.len();
        let rows = n.div_ceil(Self::columns(w));
        (rows as f32 * (TILE + TILE_GAP)).max(0.0) + 4.0
    }
}

impl Widget for Repertoire {
    fn style(&self) -> Style {
        Style {
            flex_shrink: 0.0,
            size: oxide_ui::kit::taffy::Size {
                width: Dimension::percent(1.0),
                height: Dimension::auto(),
            },
            ..Default::default()
        }
    }

    fn theme_changed(&mut self) {
        self.shaped.clear();
    }

    fn measure(&mut self, _cx: &mut MeasureCx, width: Option<f32>) -> (f32, f32) {
        let w = width.unwrap_or(600.0);
        (w, self.height(w))
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        let cols = Self::columns(b.w);
        // Spread across the whole width, as Font Book's grid is.
        let pitch = if cols > 1 {
            (b.w - TILE) / (cols - 1) as f32
        } else {
            0.0
        };
        let font = self.font.clone();
        let chars = &font.face().chars;
        let mut style = None;
        let variations = font.variations();
        for (r, row) in chars.chunks(cols).enumerate() {
            let y = b.y + r as f32 * (TILE + TILE_GAP);
            if !cx.scene.shows(Rect::new(b.x, y, b.w, TILE)) {
                continue;
            }
            for (c, ch) in row.iter().enumerate() {
                let tile = Rect::new((b.x + c as f32 * pitch).round(), y, TILE, TILE);
                cx.scene.quad(
                    Quad::fill(tile, oxide_render::Color::TRANSPARENT)
                        .rounded(6.0)
                        .border(1.0, theme::BORDER.get()),
                );
                if self.shaped.get(ch).is_none_or(|e| e.0 != s) {
                    let st = style.get_or_insert_with(|| font.style(cx.text, TILE_GLYPH));
                    let line = cx.text.shape_line_varied(
                        &ch.to_string(),
                        theme::TEXT.get(),
                        st,
                        &variations,
                        s,
                    );
                    self.shaped.insert(*ch, (s, line));
                }
                let (_, l) = &self.shaped[ch];
                let x = ((tile.x + (TILE - l.width / s) / 2.0) * s).round() / s;
                let y = ((tile.y + (TILE - l.height / s) / 2.0) * s).round() / s;
                cx.text.paint_line(cx.scene, l, (x, y));
            }
        }
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Group);
        cx.node.set_label(format!(
            "Repertoire, {} characters",
            self.font.face().chars.len()
        ));
    }

    oxide_ui::impl_as_any!();
}

#[cfg(test)]
mod tests {
    use super::*;

    fn inter() -> Vec<u8> {
        include_bytes!("../../../oxide-render/fonts/Inter-Regular.ttf").to_vec()
    }

    /// A font's tab: the three sections, each with its header; Inter's
    /// repertoire has its letters, and nothing that has no glyph.
    #[test]
    fn a_font_has_its_sections_and_repertoire() {
        let mut tree = WidgetTree::new();
        let data = inter();
        let tab = open(&mut tree, &data, data.len() as u64).unwrap();
        tree.set_root(tab);
        tree.layout((900.0, 700.0), 1.0, &mut oxide_render::TextSystem::new());
        let mut titles = Vec::new();
        let mut stack = vec![tab];
        let mut repertoire = None;
        while let Some(id) = stack.pop() {
            if let Some(h) = tree.get_mut_quiet::<SectionHeader>(id) {
                titles.push(h.title.clone());
            }
            if tree.get_mut_quiet::<Repertoire>(id).is_some() {
                repertoire = Some(id);
            }
            stack.extend(tree.children(id).iter().rev());
        }
        assert_eq!(titles, ["Preview", "Example", "Repertoire"]);
        let r = tree
            .get_mut_quiet::<Repertoire>(repertoire.unwrap())
            .unwrap();
        let chars = &r.font.face().chars;
        assert!(chars.contains(&'A') && chars.contains(&'z') && chars.contains(&'é'));
        assert!(
            !chars.contains(&' ') && !chars.contains(&'\u{a0}'),
            "no blank tiles"
        );
        assert!(chars.len() > 500, "{}", chars.len());
        // Rows as wide as the view: 852 px of tiles at 68 px a column.
        assert_eq!(Repertoire::columns(852.0), 12);
    }

    /// A face of a collection comes out as a font of its own, with the
    /// same characters.
    #[test]
    fn a_collections_faces_come_out_whole() {
        let data = inter();
        assert_eq!(
            oxide_render::font_face_bytes(&data, 0).as_deref(),
            Some(&data[..])
        );
        assert!(oxide_render::font_face_bytes(&data, 1).is_none());
    }
}
