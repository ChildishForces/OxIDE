//! Declarative wrappers for kit widgets: `label`, `button`, `toggle`,
//! `text_field`, `picker`, `list_editor`, stacks, `spacer`, `divider`,
//! `embed`, and modifiers
//! (`.padding`, `.frame`, `.background`, `.grow`, `.boxed`).
//!
//! Each `rebuild` compares the new value with the previous one and calls
//! only the setters for what changed. Text and size changes go through
//! `tree.get_mut` (the widget's frame + relayout); a toggle's value
//! repaints only its box.

use std::rc::Rc;

use taffy::{AlignItems, Dimension, FlexDirection, LengthPercentage, Style};

use super::{AnyView, BuildCx, State, View, ViewSeq};
use crate::kit::widgets::{
    Button, GlassShape, Label, ListEditor, ListItems, Panel, PopUpButton, TextField, Toggle,
};
use crate::kit::{Action, Widget, WidgetId};
use crate::theme::{self, Paint};

// ── label ───────────────────────────────────────────────────────────────

#[derive(Clone, PartialEq)]
pub struct LabelView {
    text: String,
    color: Paint,
    size: f32,
    width: Option<f32>,
    bold: bool,
    mono: bool,
    wrap: bool,
}

/// Static text.
pub fn label(text: impl Into<String>) -> LabelView {
    LabelView {
        text: crate::i18n::tr_owned(text.into()),
        color: theme::TEXT.into(),
        size: theme::UI_FONT_SIZE,
        width: None,
        bold: false,
        mono: false,
        wrap: false,
    }
}

impl LabelView {
    pub fn color(mut self, c: impl Into<Paint>) -> Self {
        self.color = c.into();
        self
    }

    pub fn size(mut self, size: f32) -> Self {
        self.size = size;
        self
    }

    /// Secondary text (`.foregroundStyle(.secondary)`).
    pub fn secondary(self) -> Self {
        self.color(theme::TEXT_MUTED)
    }

    /// Semibold, e.g. a form's section heading.
    pub fn bold(mut self) -> Self {
        self.bold = true;
        self
    }

    /// The monospace font, e.g. a command line.
    pub fn mono(mut self) -> Self {
        self.mono = true;
        self
    }

    /// Wrap onto more lines where there isn't room for it on one
    /// (`Label::wrap`): a sentence, an error, anything naming a file or a
    /// branch in a form of a fixed width. In an `hstack`, which is as wide
    /// as its content, give it a width too (`.wrap().frame(..)`).
    pub fn wrap(mut self) -> Self {
        self.wrap = true;
        self
    }

    fn widget(&self) -> Label {
        let l = Label::new(self.text.clone())
            .color(self.color)
            .size(self.size)
            .with_style(label_style(self.width))
            .text_style(self.text_style());
        if self.wrap { l.wrap(f32::INFINITY) } else { l }
    }

    fn text_style(&self) -> oxide_render::TextStyle {
        let mut s = crate::kit::widgets::ui_style(self.size);
        if self.mono {
            s.family = std::borrow::Cow::Borrowed(theme::MONO_FONT);
        }
        if self.bold {
            s.weight = 600.0;
        }
        s
    }

    /// A fixed width (`.frame(width:)`), e.g. to line up a form's labels.
    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }
}

/// A label's layout for a fixed width (or none).
fn label_style(width: Option<f32>) -> Style {
    match width {
        Some(w) => Style {
            flex_shrink: 0.0,
            size: taffy::Size {
                width: Dimension::length(w),
                height: Dimension::auto(),
            },
            ..Default::default()
        },
        None => Style::default(),
    }
}

impl View for LabelView {
    type State = WidgetId;

    fn build(&self, cx: &mut BuildCx) -> WidgetId {
        cx.insert(self.widget())
    }

    fn rebuild(&self, prev: &Self, id: &mut WidgetId, cx: &mut BuildCx) {
        if self.wrap != prev.wrap {
            if let Some(l) = cx.tree.get_mut::<Label>(*id) {
                *l = self.widget();
            }
        } else if self != prev
            && let Some(l) = cx.tree.get_mut::<Label>(*id)
        {
            l.set_text(self.text.clone());
            l.set_color(self.color);
            l.set_size(self.size);
            l.set_text_style(self.text_style());
            if self.width != prev.width {
                l.style = self.widget().style;
            }
        }
        cx.skip();
    }

    fn teardown(&self, _id: &mut WidgetId) {}
}

// ── button ──────────────────────────────────────────────────────────────

pub struct ButtonView {
    title: String,
    default: bool,
    compact: bool,
    glass: Option<GlassShape>,
    on_click: Option<Rc<dyn Fn()>>,
    action: Option<Action>,
}

/// A push button. Give it `.on_click(..)` or `.action(..)` (sent along the
/// responder chain, ADR 0002).
pub fn button(title: impl Into<String>) -> ButtonView {
    ButtonView {
        title: crate::i18n::tr_owned(title.into()),
        default: false,
        compact: false,
        glass: None,
        on_click: None,
        action: None,
    }
}

impl ButtonView {
    pub fn on_click(mut self, f: impl Fn() + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }

    pub fn action(mut self, action: Action) -> Self {
        self.action = Some(action);
        self
    }

    /// The default button (blue, like a dialog's OK).
    pub fn default_button(mut self) -> Self {
        self.default = true;
        self
    }

    /// As wide as its title (`ButtonSize::Compact`): a field's `+` or `…`
    /// beside it (D-818). Set when built.
    pub fn compact(mut self) -> Self {
        self.compact = true;
        self
    }

    /// A capsule of glass (`Button::glass`), for a button over content.
    /// Set when built.
    pub fn glass(self) -> Self {
        self.glass_shaped(GlassShape::Capsule)
    }

    /// Glass of this shape (`Button::glass_shaped`). Set when built.
    pub fn glass_shaped(mut self, shape: GlassShape) -> Self {
        self.glass = Some(shape);
        self
    }

    fn install(&self, b: &mut Button) {
        let (f, action) = (self.on_click.clone(), self.action.clone());
        b.set_on_click(move |cx| {
            if let Some(f) = &f {
                f();
            }
            if let Some(a) = &action {
                cx.dispatch_action(a.clone());
            }
        });
    }
}

impl View for ButtonView {
    type State = WidgetId;

    fn build(&self, cx: &mut BuildCx) -> WidgetId {
        let mut b = Button::new(self.title.clone());
        if self.compact {
            b = b.size(crate::kit::widgets::ButtonSize::Compact);
        }
        if let Some(shape) = self.glass {
            b = b.glass_shaped(shape);
        }
        b.default = self.default;
        self.install(&mut b);
        cx.insert(b)
    }

    fn rebuild(&self, prev: &Self, id: &mut WidgetId, cx: &mut BuildCx) {
        if (self.title.as_str(), self.default) != (prev.title.as_str(), prev.default)
            && let Some(b) = cx.tree.get_mut::<Button>(*id)
        {
            b.set_title(self.title.clone());
            b.default = self.default;
        }
        // Closures can't be compared: always take the new ones (no repaint).
        if let Some(b) = cx.tree.get_mut_quiet::<Button>(*id) {
            self.install(b);
        }
        cx.skip();
    }

    fn teardown(&self, _id: &mut WidgetId) {}
}

// ── toggle ──────────────────────────────────────────────────────────────

#[derive(Clone, PartialEq)]
pub struct ToggleView {
    title: String,
    value: State<bool>,
}

/// A checkbox bound to `value` (SwiftUI's `Toggle(isOn: $value)`).
pub fn toggle(title: impl Into<String>, value: State<bool>) -> ToggleView {
    ToggleView {
        title: crate::i18n::tr_owned(title.into()),
        value,
    }
}

impl View for ToggleView {
    type State = WidgetId;

    fn build(&self, cx: &mut BuildCx) -> WidgetId {
        let value = self.value;
        cx.insert(
            Toggle::new(self.title.clone(), value.get()).on_change(move |_, on| value.set(on)),
        )
    }

    fn rebuild(&self, prev: &Self, id: &mut WidgetId, cx: &mut BuildCx) {
        if self.title != prev.title
            && let Some(t) = cx.tree.get_mut::<Toggle>(*id)
        {
            t.set_title(self.title.clone());
        }
        let on = self.value.get();
        let value = self.value;
        if let Some(t) = cx.tree.get_mut_quiet::<Toggle>(*id) {
            let changed = t.is_on() != on;
            t.set_on(on);
            if self.value != prev.value {
                t.set_on_change(move |_, on| value.set(on));
            }
            if changed {
                let r = Toggle::box_rect(cx.tree.frame(*id));
                cx.tree.invalidate(r);
            }
        }
        cx.skip();
    }

    fn teardown(&self, _id: &mut WidgetId) {}
}

// ── disclosure ──────────────────────────────────────────────────────────

/// A disclosure header bound to `open` (D-1061): its chevron, title and
/// muted detail. Usually inside [`disclosure_section`].
#[derive(Clone, PartialEq)]
pub struct DisclosureView {
    title: String,
    placeholder: String,
    detail: String,
    open: State<bool>,
}

/// A section's header that opens and closes it (SwiftUI's
/// `DisclosureGroup` label), bound to `open`.
pub fn disclosure(title: impl Into<String>, open: State<bool>) -> DisclosureView {
    DisclosureView {
        title: title.into(),
        placeholder: String::new(),
        detail: String::new(),
        open,
    }
}

impl DisclosureView {
    /// Muted text after the title: a summary of what's inside.
    pub fn detail(mut self, detail: impl Into<String>) -> Self {
        self.detail = detail.into();
        self
    }

    /// Shown, muted, while the title is empty.
    pub fn placeholder(mut self, text: impl Into<String>) -> Self {
        self.placeholder = text.into();
        self
    }
}

impl View for DisclosureView {
    type State = WidgetId;

    fn build(&self, cx: &mut BuildCx) -> WidgetId {
        let open = self.open;
        cx.insert(
            crate::kit::widgets::Disclosure::new(self.title.clone(), open.get())
                .placeholder(self.placeholder.clone())
                .detail(self.detail.clone())
                .on_toggle(move |_, o| open.set(o)),
        )
    }

    fn rebuild(&self, prev: &Self, id: &mut WidgetId, cx: &mut BuildCx) {
        let open = self.open.get();
        let state = self.open;
        let mut repaint = false;
        if let Some(d) = cx
            .tree
            .get_mut_quiet::<crate::kit::widgets::Disclosure>(*id)
        {
            if self.title != prev.title {
                d.set_title(self.title.clone());
                repaint = true;
            }
            if self.placeholder != prev.placeholder {
                d.set_placeholder(self.placeholder.clone());
                repaint = true;
            }
            if self.detail != prev.detail {
                d.set_detail(self.detail.clone());
                repaint = true;
            }
            if d.is_open() != open {
                d.set_open(open);
                repaint = true;
            }
            if self.open != prev.open {
                d.set_on_toggle(move |_, o| state.set(o));
            }
        }
        if repaint {
            let f = cx.tree.frame(*id);
            cx.tree.invalidate(f);
        }
        cx.skip();
    }

    fn teardown(&self, _id: &mut WidgetId) {}
}

/// A section of an accordion (D-1061): its header (a [`disclosure`], then
/// `accessories` such as buttons, at its right) over `content` while
/// open, in a rounded box `width` wide. Sections open and close on their
/// own; put them in a `vstack` for an accordion, or a [`reorder_stack`]
/// with `handle` (a [`drag_handle`] before the chevron, its label) to
/// reorder them by dragging (D-1062).
pub fn disclosure_section(
    handle: Option<String>,
    header: DisclosureView,
    accessories: Vec<AnyView>,
    content: Option<AnyView>,
    width: f32,
) -> AnyView {
    let mut head: Vec<AnyView> = Vec::new();
    if let Some(label) = handle {
        head.push(drag_handle(label).boxed());
    }
    head.push(header.boxed());
    if !accessories.is_empty() {
        head.push(hstack(accessories).spacing(4.0).boxed());
    }
    let mut rows: Vec<AnyView> = vec![
        hstack(head)
            .spacing(4.0)
            .frame(Some(width - 2.0 * SECTION_PAD), None)
            .boxed(),
    ];
    if let Some(c) = content {
        rows.push(c.padding(SECTION_PAD).boxed());
    }
    vstack(rows)
        .spacing(0.0)
        .padding(SECTION_PAD)
        .frame(Some(width), None)
        .background(theme::FILL_CONTROL)
        .rounded(6.0)
        .boxed()
}

/// Inside a section's box, around its header and content.
const SECTION_PAD: f32 = 4.0;

// ── reordering ──────────────────────────────────────────────────────────

/// A column whose items a [`drag_handle`] in each reorders (D-1062):
/// `on_move(from, to)` on a drop (or ↑/↓ on a focused handle); the owner
/// moves its items.
pub struct ReorderStackView<S> {
    spacing: f32,
    children: S,
    on_move: Rc<dyn Fn(usize, usize)>,
}

/// Items top to bottom, `spacing` apart, reordered by their handles.
pub fn reorder_stack<S: ViewSeq>(
    children: S,
    spacing: f32,
    on_move: impl Fn(usize, usize) + 'static,
) -> ReorderStackView<S> {
    ReorderStackView {
        spacing,
        children,
        on_move: Rc::new(on_move),
    }
}

impl<S: ViewSeq> View for ReorderStackView<S> {
    type State = (WidgetId, S::State);

    fn build(&self, cx: &mut BuildCx) -> Self::State {
        let f = self.on_move.clone();
        let id = cx.insert(
            crate::kit::widgets::ReorderStack::new(self.spacing).on_move(move |a, b| f(a, b)),
        );
        let children = cx.children(id, |cx| self.children.build(cx));
        (id, children)
    }

    fn rebuild(&self, prev: &Self, (id, children): &mut Self::State, cx: &mut BuildCx) {
        let f = self.on_move.clone();
        if self.spacing != prev.spacing
            && let Some(s) = cx.tree.get_mut::<crate::kit::widgets::ReorderStack>(*id)
        {
            s.set_gap(self.spacing);
        }
        if let Some(s) = cx
            .tree
            .get_mut_quiet::<crate::kit::widgets::ReorderStack>(*id)
        {
            s.set_on_move(move |a, b| f(a, b));
        }
        let id = *id;
        cx.children(id, |cx| self.children.rebuild(&prev.children, children, cx));
        cx.skip();
    }

    fn teardown(&self, (_, children): &mut Self::State) {
        self.children.release(children);
    }
}

/// A grip that drags its item in the [`reorder_stack`] around it
/// (D-1062), `label` for assistive technology.
#[derive(Clone, PartialEq)]
pub struct DragHandleView {
    label: String,
}

pub fn drag_handle(label: impl Into<String>) -> DragHandleView {
    DragHandleView {
        label: label.into(),
    }
}

impl View for DragHandleView {
    type State = WidgetId;

    fn build(&self, cx: &mut BuildCx) -> WidgetId {
        cx.insert(crate::kit::widgets::DragHandle::new(self.label.clone()))
    }

    fn rebuild(&self, prev: &Self, id: &mut WidgetId, cx: &mut BuildCx) {
        if self.label != prev.label
            && let Some(h) = cx
                .tree
                .get_mut_quiet::<crate::kit::widgets::DragHandle>(*id)
        {
            h.set_label(self.label.clone());
        }
        cx.skip();
    }

    fn teardown(&self, _id: &mut WidgetId) {}
}

// ── icon button ─────────────────────────────────────────────────────────

/// A toolbar-style button that's only an icon (D-1062: a section's
/// trash can), its tooltip saying what it does.
pub struct IconButtonView {
    icon: oxide_render::Icon,
    tooltip: String,
    on_click: Option<Rc<dyn Fn()>>,
}

pub fn icon_button(icon: &oxide_render::Icon, tooltip: impl Into<String>) -> IconButtonView {
    IconButtonView {
        icon: icon.clone(),
        tooltip: crate::i18n::tr_owned(tooltip.into()),
        on_click: None,
    }
}

impl IconButtonView {
    pub fn on_click(mut self, f: impl Fn() + 'static) -> Self {
        self.on_click = Some(Rc::new(f));
        self
    }

    fn handler(&self) -> impl FnMut(&mut crate::kit::EventCx, usize) + 'static {
        let f = self.on_click.clone();
        move |_, _| {
            if let Some(f) = &f {
                f();
            }
        }
    }
}

impl View for IconButtonView {
    type State = WidgetId;

    fn build(&self, cx: &mut BuildCx) -> WidgetId {
        cx.insert(
            crate::kit::widgets::IconBar::new(vec![(self.icon.clone(), self.tooltip.clone())])
                .on_click(self.handler()),
        )
    }

    fn rebuild(&self, prev: &Self, id: &mut WidgetId, cx: &mut BuildCx) {
        if let Some(b) = cx.tree.get_mut_quiet::<crate::kit::widgets::IconBar>(*id) {
            if self.icon != prev.icon || self.tooltip != prev.tooltip {
                let r = b.set_icon(0, self.icon.clone(), &self.tooltip);
                if let Some(r) = r {
                    cx.tree.invalidate(r);
                }
            }
            // Closures can't be compared: always take the new one.
            if let Some(b) = cx.tree.get_mut_quiet::<crate::kit::widgets::IconBar>(*id) {
                b.set_on_click(self.handler());
            }
        }
        cx.skip();
    }

    fn teardown(&self, _id: &mut WidgetId) {}
}

// ── text field ──────────────────────────────────────────────────────────

#[derive(Clone, PartialEq)]
pub struct TextFieldView {
    placeholder: String,
    text: State<String>,
    width: Option<f32>,
    completions: Option<FieldCompletions>,
    /// Built secure (D-819); not changed by a rebuild.
    secure: bool,
}

/// A field's completions (D-648), the same when they're the same `Rc`.
#[derive(Clone)]
struct FieldCompletions(crate::kit::widgets::Completions);

impl PartialEq for FieldCompletions {
    fn eq(&self, o: &Self) -> bool {
        std::rc::Rc::ptr_eq(&self.0, &o.0)
    }
}

/// A single-line text field bound to `text`.
pub fn text_field(placeholder: impl Into<String>, text: State<String>) -> TextFieldView {
    TextFieldView {
        placeholder: placeholder.into(),
        text,
        width: None,
        completions: None,
        secure: false,
    }
}

impl TextFieldView {
    /// A password's field (D-819; `TextField::secure`).
    pub fn secure(mut self) -> Self {
        self.secure = true;
        self
    }

    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }

    /// Complete the word before the caret (D-648; `TextField::completions`).
    pub fn completions(mut self, f: crate::kit::widgets::Completions) -> Self {
        self.completions = Some(FieldCompletions(f));
        self
    }
}

impl View for TextFieldView {
    type State = WidgetId;

    fn build(&self, cx: &mut BuildCx) -> WidgetId {
        let text = self.text;
        let mut f =
            TextField::new(self.placeholder.clone()).on_change(move |_, t| text.set(t.to_string()));
        if let Some(w) = self.width {
            f = f.width(w);
        }
        if let Some(c) = &self.completions {
            f = f.completions(c.0.clone());
        }
        if self.secure {
            f = f.secure();
        }
        f.set_text(text.get());
        cx.insert(f)
    }

    fn rebuild(&self, prev: &Self, id: &mut WidgetId, cx: &mut BuildCx) {
        let value = self.text.get();
        let differs = cx
            .tree
            .get_mut_quiet::<TextField>(*id)
            .is_some_and(|f| f.text() != value);
        // Typing already updated the field; only outside changes repaint it.
        if (differs || self.placeholder != prev.placeholder || self.width != prev.width)
            && let Some(f) = cx.tree.get_mut::<TextField>(*id)
        {
            f.set_text(value);
            f.placeholder = self.placeholder.clone();
            f.set_width(self.width);
        }
        if self.text != prev.text {
            let text = self.text;
            if let Some(f) = cx.tree.get_mut_quiet::<TextField>(*id) {
                f.set_on_change(move |_, t| text.set(t.to_string()));
            }
        }
        if self.completions != prev.completions
            && let Some(f) = cx.tree.get_mut_quiet::<TextField>(*id)
        {
            f.set_completions(self.completions.as_ref().map(|c| c.0.clone()));
        }
        cx.skip();
    }

    fn teardown(&self, _id: &mut WidgetId) {}
}

// ── stacks ──────────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Alignment {
    Leading,
    Center,
    Trailing,
    Stretch,
}

pub struct Stack<S> {
    direction: FlexDirection,
    spacing: f32,
    alignment: Alignment,
    children: S,
}

/// Children top to bottom, 8 px apart, leading-aligned (IDE forms are;
/// SwiftUI centers). Prefer the `vstack![..]` macro.
pub fn vstack<S: ViewSeq>(children: S) -> Stack<S> {
    Stack {
        direction: FlexDirection::Column,
        spacing: 8.0,
        alignment: Alignment::Leading,
        children,
    }
}

/// Children left to right, 8 px apart, centered vertically. Prefer the
/// `hstack![..]` macro.
pub fn hstack<S: ViewSeq>(children: S) -> Stack<S> {
    Stack {
        direction: FlexDirection::Row,
        spacing: 8.0,
        alignment: Alignment::Center,
        children,
    }
}

impl<S> Stack<S> {
    pub fn spacing(mut self, px: f32) -> Self {
        self.spacing = px;
        self
    }

    pub fn alignment(mut self, a: Alignment) -> Self {
        self.alignment = a;
        self
    }

    fn style(&self) -> Style {
        let gap = LengthPercentage::length(self.spacing);
        Style {
            flex_direction: self.direction,
            gap: taffy::Size {
                width: gap,
                height: gap,
            },
            align_items: match self.alignment {
                Alignment::Leading => AlignItems::FLEX_START,
                Alignment::Center => AlignItems::CENTER,
                Alignment::Trailing => AlignItems::FLEX_END,
                Alignment::Stretch => AlignItems::STRETCH,
            },
            flex_shrink: 0.0,
            ..Default::default()
        }
    }
}

impl<S: ViewSeq> View for Stack<S> {
    type State = (WidgetId, S::State);

    fn build(&self, cx: &mut BuildCx) -> Self::State {
        let id = cx.insert(Panel::new(self.style()));
        let children = cx.children(id, |cx| self.children.build(cx));
        (id, children)
    }

    fn rebuild(&self, prev: &Self, (id, children): &mut Self::State, cx: &mut BuildCx) {
        if (self.direction, self.spacing, self.alignment)
            != (prev.direction, prev.spacing, prev.alignment)
            && let Some(p) = cx.tree.get_mut::<Panel>(*id)
        {
            p.style = self.style();
        }
        let id = *id;
        cx.children(id, |cx| self.children.rebuild(&prev.children, children, cx));
        cx.skip();
    }

    fn teardown(&self, (_, children): &mut Self::State) {
        // The caller removes the widget subtree; release what's inside it.
        self.children.release(children);
    }
}

// ── spacer, divider ─────────────────────────────────────────────────────

/// Takes up the free space in a stack (SwiftUI's `Spacer`).
#[derive(Clone, Copy, PartialEq)]
pub struct Spacer;

pub fn spacer() -> Spacer {
    Spacer
}

impl View for Spacer {
    type State = WidgetId;

    fn build(&self, cx: &mut BuildCx) -> WidgetId {
        cx.insert(Panel::new(Style {
            flex_grow: 1.0,
            ..Default::default()
        }))
    }

    fn rebuild(&self, _prev: &Self, _id: &mut WidgetId, cx: &mut BuildCx) {
        cx.skip();
    }

    fn teardown(&self, _id: &mut WidgetId) {}
}

/// A 1 px separator line across the stack.
#[derive(Clone, Copy, PartialEq)]
pub struct Divider;

pub fn divider() -> Divider {
    Divider
}

impl View for Divider {
    type State = WidgetId;

    fn build(&self, cx: &mut BuildCx) -> WidgetId {
        cx.insert(
            Panel::new(Style {
                size: taffy::Size {
                    width: Dimension::percent(1.0),
                    height: Dimension::length(1.0),
                },
                flex_shrink: 0.0,
                ..Default::default()
            })
            .background(theme::BORDER),
        )
    }

    fn rebuild(&self, _prev: &Self, _id: &mut WidgetId, cx: &mut BuildCx) {
        cx.skip();
    }

    fn teardown(&self, _id: &mut WidgetId) {}
}

// ── embedding imperative widgets ────────────────────────────────────────

pub struct Embed<W, F> {
    make: F,
    _w: std::marker::PhantomData<fn() -> W>,
}

/// An imperative kit widget inside a declarative view: `make` runs once,
/// when the view is first built; later rebuilds leave the widget alone.
pub fn embed<W: Widget, F: Fn() -> W + 'static>(make: F) -> Embed<W, F> {
    Embed {
        make,
        _w: std::marker::PhantomData,
    }
}

impl<W: Widget, F: Fn() -> W + 'static> View for Embed<W, F> {
    type State = WidgetId;

    fn build(&self, cx: &mut BuildCx) -> WidgetId {
        cx.insert((self.make)())
    }

    fn rebuild(&self, _prev: &Self, _id: &mut WidgetId, cx: &mut BuildCx) {
        cx.skip();
    }

    fn teardown(&self, _id: &mut WidgetId) {}
}

// ── picker ──────────────────────────────────────────────────────────────

/// A pop-up button bound to `value`: the options are (value, title).
#[derive(Clone, PartialEq)]
pub struct PickerView {
    options: Vec<(String, String)>,
    value: State<String>,
    width: Option<f32>,
    fonts: Vec<Option<String>>,
}

/// A choice from a list, as a pop-up button (`Picker` with the menu
/// style); a value not in `options` shows the first.
pub fn picker(options: Vec<(String, String)>, value: State<String>) -> PickerView {
    PickerView {
        options,
        value,
        width: None,
        fonts: Vec::new(),
    }
}

impl PickerView {
    /// Each option's row in the list drawn in its own font (a font
    /// picker's, D-1143): per option, a family, or `None` for the UI's.
    pub fn fonts(mut self, fonts: Vec<Option<String>>) -> Self {
        self.fonts = fonts;
        self
    }

    pub fn width(mut self, w: f32) -> Self {
        self.width = Some(w);
        self
    }

    fn index(&self) -> usize {
        let v = self.value.get();
        self.options.iter().position(|(o, _)| *o == v).unwrap_or(0)
    }
}

impl View for PickerView {
    type State = WidgetId;

    fn build(&self, cx: &mut BuildCx) -> WidgetId {
        let (value, values) = (
            self.value,
            self.options
                .iter()
                .map(|(v, _)| v.clone())
                .collect::<Vec<_>>(),
        );
        let mut p = PopUpButton::new(
            self.options.iter().map(|(_, t)| t.clone()).collect(),
            self.index(),
        )
        .on_change(move |_, i| {
            if let Some(v) = values.get(i) {
                value.set(v.clone());
            }
        });
        if let Some(w) = self.width {
            p = p.width(w);
        }
        cx.insert(p.fonts(self.fonts.clone()))
    }

    fn rebuild(&self, prev: &Self, id: &mut WidgetId, cx: &mut BuildCx) {
        let i = self.index();
        let differs = cx
            .tree
            .get_mut_quiet::<PopUpButton>(*id)
            .is_some_and(|p| p.selected() != i);
        if (differs || self.options != prev.options)
            && let Some(p) = cx.tree.get_mut::<PopUpButton>(*id)
        {
            if self.options != prev.options {
                p.set_options(self.options.iter().map(|(_, t)| t.clone()).collect());
            }
            p.set_selected(i);
        }
        if self.fonts != prev.fonts
            && let Some(p) = cx.tree.get_mut_quiet::<PopUpButton>(*id)
        {
            p.set_fonts(self.fonts.clone());
        }
        cx.skip();
    }

    fn teardown(&self, _id: &mut WidgetId) {}
}

// ── list editor ─────────────────────────────────────────────────────────

/// A list of strings bound to `items`, edited with + and − (D-782).
#[derive(Clone, PartialEq)]
pub struct ListEditorView {
    items: State<Vec<String>>,
    kind: ListItems,
    label: String,
    empty: String,
    min_rows: usize,
    reorderable: bool,
}

/// A list of folders or text bound to `items`: rows under a toolbar that
/// adds, removes and edits them (`ListEditor`, IntelliJ's list with + and
/// −).
pub fn list_editor(items: State<Vec<String>>, kind: ListItems) -> ListEditorView {
    ListEditorView {
        items,
        kind,
        label: String::new(),
        empty: "Nothing added".into(),
        min_rows: 4,
        reorderable: false,
    }
}

impl ListEditorView {
    /// What it's called (for accessibility).
    pub fn label(mut self, label: impl Into<String>) -> Self {
        self.label = label.into();
        self
    }

    /// What it shows without rows.
    pub fn empty_text(mut self, text: impl Into<String>) -> Self {
        self.empty = text.into();
        self
    }

    /// At least this many rows tall.
    pub fn min_rows(mut self, rows: usize) -> Self {
        self.min_rows = rows;
        self
    }

    /// The order matters: Move Up and Move Down.
    pub fn reorderable(mut self) -> Self {
        self.reorderable = true;
        self
    }
}

impl View for ListEditorView {
    type State = WidgetId;

    fn build(&self, cx: &mut BuildCx) -> WidgetId {
        let items = self.items;
        let mut l = ListEditor::new(items.get(), self.kind)
            .labeled(self.label.clone())
            .empty_text(self.empty.clone())
            .min_rows(self.min_rows)
            .on_change(move |v| items.set(v.to_vec()));
        l.set_reorderable(self.reorderable);
        cx.insert(l)
    }

    fn rebuild(&self, prev: &Self, id: &mut WidgetId, cx: &mut BuildCx) {
        let value = self.items.get();
        // Changes made in the list are in it already; only others (Reset,
        // the owner's) reach it, measured again.
        let differs = cx
            .tree
            .get_mut_quiet::<ListEditor>(*id)
            .is_some_and(|l| l.items() != value.as_slice());
        if (differs
            || self.kind != prev.kind
            || self.label != prev.label
            || self.empty != prev.empty
            || self.min_rows != prev.min_rows
            || self.reorderable != prev.reorderable)
            && let Some(l) = cx.tree.get_mut::<ListEditor>(*id)
        {
            l.set_reorderable(self.reorderable);
            l.set_items(value);
            l.set_kind(self.kind);
            l.set_label(self.label.clone());
            l.set_empty_text(self.empty.clone());
            l.set_min_rows(self.min_rows);
        }
        if self.items != prev.items {
            let items = self.items;
            if let Some(l) = cx.tree.get_mut_quiet::<ListEditor>(*id) {
                l.set_on_change(move |v| items.set(v.to_vec()));
            }
        }
        cx.skip();
    }

    fn teardown(&self, _id: &mut WidgetId) {}
}

// ── modifiers ───────────────────────────────────────────────────────────

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub struct Frame {
    padding: f32,
    width: Option<f32>,
    height: Option<f32>,
    grow: bool,
    background: Option<Paint>,
    radius: f32,
}

/// A view wrapped in a container with padding, size, grow or background.
pub struct Modified<V> {
    inner: V,
    frame: Frame,
}

impl Frame {
    fn style(&self) -> Style {
        let p = LengthPercentage::length(self.padding);
        let len = |v: Option<f32>| v.map_or(Dimension::auto(), Dimension::length);
        Style {
            flex_direction: FlexDirection::Column,
            padding: taffy::Rect {
                left: p,
                right: p,
                top: p,
                bottom: p,
            },
            size: taffy::Size {
                width: len(self.width),
                height: len(self.height),
            },
            flex_grow: if self.grow { 1.0 } else { 0.0 },
            flex_shrink: 0.0,
            ..Default::default()
        }
    }

    fn panel(&self) -> Panel {
        let mut p = Panel::new(self.style()).rounded(self.radius);
        p.background = self.background;
        p
    }
}

/// Modifiers for every view (`.padding(16.0)`, `.frame(..)`, `.boxed()`).
pub trait ViewExt: View + Sized {
    fn padding(self, px: f32) -> Modified<Self> {
        Modified {
            inner: self,
            frame: Frame {
                padding: px,
                ..Default::default()
            },
        }
    }

    fn frame(self, width: Option<f32>, height: Option<f32>) -> Modified<Self> {
        Modified {
            inner: self,
            frame: Frame {
                width,
                height,
                ..Default::default()
            },
        }
    }

    /// Fill the free space along the parent stack's axis.
    fn grow(self) -> Modified<Self> {
        Modified {
            inner: self,
            frame: Frame {
                grow: true,
                ..Default::default()
            },
        }
    }

    fn background(self, c: impl Into<Paint>) -> Modified<Self> {
        Modified {
            inner: self,
            frame: Frame {
                background: Some(c.into()),
                ..Default::default()
            },
        }
    }

    /// Erase the type, e.g. for `if`/`else` arms of different types.
    fn boxed(self) -> AnyView {
        AnyView(Box::new(self))
    }
}

impl<V: View> ViewExt for V {}

impl<V> Modified<V> {
    pub fn padding(mut self, px: f32) -> Self {
        self.frame.padding = px;
        self
    }

    pub fn frame(mut self, width: Option<f32>, height: Option<f32>) -> Self {
        self.frame.width = width;
        self.frame.height = height;
        self
    }

    pub fn grow(mut self) -> Self {
        self.frame.grow = true;
        self
    }

    pub fn background(mut self, c: impl Into<Paint>) -> Self {
        self.frame.background = Some(c.into());
        self
    }

    pub fn rounded(mut self, r: f32) -> Self {
        self.frame.radius = r;
        self
    }
}

impl<V: View> View for Modified<V> {
    type State = (WidgetId, V::State);

    fn build(&self, cx: &mut BuildCx) -> Self::State {
        let id = cx.insert(self.frame.panel());
        let inner = cx.children(id, |cx| self.inner.build(cx));
        (id, inner)
    }

    fn rebuild(&self, prev: &Self, (id, inner): &mut Self::State, cx: &mut BuildCx) {
        if self.frame != prev.frame
            && let Some(p) = cx.tree.get_mut::<Panel>(*id)
        {
            *p = self.frame.panel();
        }
        let id = *id;
        cx.children(id, |cx| self.inner.rebuild(&prev.inner, inner, cx));
        cx.skip();
    }

    fn teardown(&self, (_, inner): &mut Self::State) {
        self.inner.teardown(inner);
    }
}

/// `vstack![a, b, c]`: children top to bottom (see [`vstack`]).
#[macro_export]
macro_rules! vstack {
    ($($child:expr),* $(,)?) => {
        $crate::kit::view::vstack(($($child,)*))
    };
}

/// `hstack![a, b, c]`: children left to right (see [`hstack`]).
#[macro_export]
macro_rules! hstack {
    ($($child:expr),* $(,)?) => {
        $crate::kit::view::hstack(($($child,)*))
    };
}
