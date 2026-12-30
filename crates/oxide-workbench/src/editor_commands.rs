//! Languages' editor commands (D-675 to D-677): actions in a language's
//! files with keys of their own, the floating toolbar over a selection
//! (Markdown's bold, italic, heading level, lists…), and the Insert
//! popup (Generate, ⌘N), with a table's size picker and forms for the
//! commands that ask first.

// Selections are lists of ranges: `vec![a..b]` is one selection.
#![allow(clippy::single_range_in_vec_init)]

use std::cell::{Cell, RefCell};
use std::path::Path;
use std::rc::Rc;

use oxide_editor::EditorView;
use oxide_render::{Quad, Rect, ShapedLine};
use oxide_ui::kit::taffy::{Dimension, Size, Style};
use oxide_ui::kit::view::{Component, State, View, ViewCx, ViewExt, label};
use oxide_ui::kit::widgets::{Dialog, ui_style};
use oxide_ui::kit::{
    AccessCx, Action, DrawCx, Event, EventCx, MeasureCx, OverlayOptions, Placement, Widget,
    WidgetId, WidgetTree, actions,
};
use oxide_ui::theme;

use crate::language::{
    CommandCx, CommandEdit, CommandRun, CommandsContribution, EditorCommand, FormField,
};

/// A command: its contribution and its index there.
pub type CommandId = (usize, usize);

/// What the toolbar was made for: the editor, its selection (chars) and
/// its text's version. Scrolling only moves it (D-683).
type ToolbarKey = (WidgetId, (usize, usize), u64);

/// The floating toolbar for a selection: its buttons (group and
/// command), its overlay while the selection's start is in view, and the
/// anchor it was put at.
struct Toolbar {
    key: ToolbarKey,
    items: Vec<(u8, CommandId)>,
    overlay: Option<WidgetId>,
    anchor: Rect,
}

/// Room around the toolbar's frame its shadow takes.
const BAR_SHADOW: f32 = 16.0;

/// A size picker's answer: rows and columns.
type GridChoice = Rc<Cell<Option<(usize, usize)>>>;

/// The editor commands, and what of them is showing.
#[derive(Default)]
pub struct EditorCommands {
    pub contribs: Vec<CommandsContribution>,
    /// The floating toolbar, while there's a selection to show it for.
    toolbar: Option<Toolbar>,
    clicked: Rc<Cell<Option<(usize, Rect)>>>,
    /// A table's size picker showing: its overlay, the choice, the command.
    grid: Option<(WidgetId, GridChoice, CommandId, WidgetId)>,
    /// A form showing: its dialog, the command and the editor.
    form: Option<(FormDialog, CommandId, WidgetId)>,
    /// Where a toolbar button that opens a menu was (its menu goes under
    /// it).
    pub menu_at: Option<Rect>,
    /// The widget with the focus, as of this frame (for validating
    /// commands, which is asked without the tree; D-683).
    pub focused: Option<WidgetId>,
}

impl EditorCommands {
    /// The command `action` is in files like `path`, if any.
    pub fn find(&self, action: &Action, path: &Path) -> Option<CommandId> {
        // The action first: every menu item asks on every event, and
        // working out a file's type goes through every language's names.
        if !self
            .contribs
            .iter()
            .any(|k| k.commands.iter().any(|c| c.action == *action))
        {
            return None;
        }
        let ext = crate::language::file_ext(path);
        let ext = ext.as_deref().unwrap_or("");
        self.contribs.iter().enumerate().find_map(|(c, k)| {
            if !k.extensions.contains(&ext) {
                return None;
            }
            k.commands
                .iter()
                .position(|cmd| cmd.action == *action)
                .map(|i| (c, i))
        })
    }

    /// The refactorings for files like `path` (S25): their actions and
    /// titles.
    pub fn refactorings(&self, path: &Path) -> Vec<(Action, &'static str)> {
        let ext = crate::language::file_ext(path);
        let ext = ext.as_deref().unwrap_or("");
        self.contribs
            .iter()
            .filter(|k| k.extensions.contains(&ext))
            .flat_map(|k| &k.commands)
            .filter(|c| c.menu == crate::language::CommandMenu::Refactor)
            .map(|c| (c.action.clone(), c.title))
            .collect()
    }

    pub fn get(&self, id: CommandId) -> &EditorCommand {
        &self.contribs[id.0].commands[id.1]
    }

    /// The commands for the Insert popup in files like `path`.
    pub fn inserts(&self, path: &Path) -> Vec<CommandId> {
        let ext = crate::language::file_ext(path);
        let ext = ext.as_deref().unwrap_or("");
        let mut out = Vec::new();
        for (c, k) in self.contribs.iter().enumerate() {
            if k.extensions.contains(&ext) {
                for (i, cmd) in k.commands.iter().enumerate() {
                    if cmd.insert {
                        out.push((c, i));
                    }
                }
            }
        }
        out
    }

    /// Every command, for keys and titles.
    pub fn all(&self) -> impl Iterator<Item = &EditorCommand> {
        self.contribs.iter().flat_map(|c| c.commands.iter())
    }

    /// Close the toolbar.
    pub fn close_toolbar(&mut self, tree: &mut WidgetTree) {
        if let Some(Toolbar {
            overlay: Some(o), ..
        }) = self.toolbar.take()
        {
            tree.close_overlay(o);
        }
    }

    /// Each frame: the toolbar over the active editor's selection, shown
    /// once the mouse lets go of it, hidden when it's gone (D-675). Cheap
    /// when nothing changed.
    pub fn sync_toolbar(
        &mut self,
        tree: &mut WidgetTree,
        active: Option<(WidgetId, &Path)>,
        settings: &crate::settings::Settings,
    ) -> Option<(usize, Rect)> {
        let clicked = self.clicked.take();
        let want = active.and_then(|(editor, path)| {
            let ext = crate::language::file_ext(path);
            let ext = ext.as_deref().unwrap_or("");
            let c = self
                .contribs
                .iter()
                .position(|k| k.extensions.contains(&ext))?;
            if self.contribs[c]
                .hide_toolbar
                .is_some_and(|key| settings.bool(key))
            {
                return None;
            }
            if tree.focused() != Some(editor) {
                return None;
            }
            let e = tree.get_mut_quiet::<EditorView>(editor)?;
            let r = e.buffer.sel.range();
            if r.is_empty() || e.buffer.has_extra_carets() || e.is_dragging() {
                return None;
            }
            Some((c, (editor, (r.start, r.end), e.buffer.version())))
        });
        let Some((c, key)) = want else {
            self.close_toolbar(tree);
            return clicked;
        };
        // A new selection or text: its buttons, from the commands that
        // apply there. The text is read only then, not as it scrolls.
        if self.toolbar.as_ref().is_none_or(|t| t.key != key) {
            self.close_toolbar(tree);
            let (editor, (start, end), _) = key;
            let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
                return clicked;
            };
            let text = e.buffer.text();
            let rope = e.buffer.rope().clone();
            let selection = rope.char_to_byte(start)..rope.char_to_byte(end);
            let cx = CommandCx {
                root: Path::new(""),
                path: Path::new(""),
                text: &text,
                selection,
                clipboard: None,
                settings,
            };
            let mut items: Vec<(u8, CommandId)> = self.contribs[c]
                .commands
                .iter()
                .enumerate()
                .filter_map(|(i, cmd)| {
                    let g = cmd.toolbar?;
                    cmd.applies.is_none_or(|f| f(&cx)).then_some((g, (c, i)))
                })
                .collect();
            items.sort_by_key(|(g, _)| *g);
            self.toolbar = Some(Toolbar {
                key,
                items,
                overlay: None,
                anchor: Rect::default(),
            });
        }
        let Some(bar) = self.toolbar.as_mut() else {
            return clicked;
        };
        if bar.items.is_empty() {
            return clicked;
        }
        // Over the selection's start while that's in view; hidden while
        // it's scrolled out (D-683).
        let (editor, (start, end), _) = key;
        let Some(e) = tree.get_mut_quiet::<EditorView>(editor) else {
            return clicked;
        };
        let anchor = e.char_rect(start.min(end));
        let view = tree.frame(editor);
        let visible = anchor.y >= view.y && anchor.y + anchor.h <= view.y + view.h;
        match (bar.overlay, visible) {
            (Some(o), false) => {
                tree.close_overlay(o);
                bar.overlay = None;
            }
            (Some(o), true) if anchor != bar.anchor => {
                // Moved: where it was and where it goes repainted.
                let before = tree.frame(o);
                let (dx, dy) = (anchor.x - bar.anchor.x, anchor.y - bar.anchor.y);
                tree.move_overlay(o, anchor);
                for r in [
                    before,
                    Rect::new(before.x + dx, before.y + dy, before.w, before.h),
                ] {
                    tree.invalidate(Rect::new(
                        r.x - BAR_SHADOW,
                        r.y - BAR_SHADOW,
                        r.w + 2.0 * BAR_SHADOW,
                        r.h + 2.0 * BAR_SHADOW,
                    ));
                }
                bar.anchor = anchor;
            }
            (None, true) => {
                let buttons: Vec<Button> = bar
                    .items
                    .iter()
                    .map(|(g, id)| {
                        let cmd = &self.contribs[id.0].commands[id.1];
                        let keys = cmd.keys.map(|k| {
                            oxide_ui::kit::Keystroke::parse(k)
                                .map(|k| k.display_mac())
                                .unwrap_or_default()
                        });
                        Button {
                            icon: cmd.icon.map(|f| f()),
                            title: match keys {
                                Some(k) if !k.is_empty() => format!("{} ({k})", cmd.title),
                                _ => cmd.title.to_string(),
                            },
                            group: *g,
                            menu: matches!(cmd.run, CommandRun::Choice(..)),
                        }
                    })
                    .collect();
                let widget = FloatingToolbar::new(buttons, self.clicked.clone());
                bar.overlay = Some(tree.show_overlay(
                    widget,
                    anchor,
                    OverlayOptions {
                        placement: Placement::Above,
                        gap: 6.0,
                        takes_keys_first: false,
                        dismiss_on_outside_click: false,
                        window: Default::default(),
                    },
                ));
                bar.anchor = anchor;
            }
            _ => {}
        }
        clicked
    }

    /// The command of toolbar button `i`.
    pub fn toolbar_command(&self, i: usize) -> Option<CommandId> {
        let t = self.toolbar.as_ref()?;
        t.overlay?;
        t.items.get(i).map(|(_, id)| *id)
    }

    /// Show the size picker for `id` at `anchor`.
    pub fn show_grid(
        &mut self,
        tree: &mut WidgetTree,
        id: CommandId,
        editor: WidgetId,
        anchor: Rect,
    ) {
        self.close_pickers(tree);
        let chosen: Rc<Cell<Option<(usize, usize)>>> = Rc::default();
        let overlay = tree.show_overlay(
            GridPicker::new(chosen.clone()),
            anchor,
            OverlayOptions {
                placement: Placement::Below,
                gap: 4.0,
                takes_keys_first: true,
                dismiss_on_outside_click: true,
                window: Default::default(),
            },
        );
        self.grid = Some((overlay, chosen, id, editor));
    }

    /// Show the form `id` asks for.
    pub fn show_form(
        &mut self,
        tree: &mut WidgetTree,
        id: CommandId,
        editor: WidgetId,
        title: &str,
        fields: Vec<FormField>,
    ) {
        self.close_pickers(tree);
        self.form = Some((FormDialog::show(tree, title, fields), id, editor));
    }

    fn close_pickers(&mut self, tree: &mut WidgetTree) {
        if let Some((o, ..)) = self.grid.take() {
            tree.close_overlay(o);
        }
        if let Some((mut f, ..)) = self.form.take() {
            f.close(tree);
        }
    }

    /// A size picked or a form filled since the last frame: the command,
    /// its editor, and the answer.
    pub fn take_answer(&mut self, tree: &mut WidgetTree) -> Option<(CommandId, WidgetId, Answer)> {
        if let Some((overlay, chosen, id, editor)) = &self.grid {
            if let Some((r, c)) = chosen.take() {
                let (overlay, id, editor) = (*overlay, *id, *editor);
                self.grid = None;
                tree.close_overlay(overlay);
                return Some((id, editor, Answer::Grid(r, c)));
            }
            if !tree.is_overlay(*overlay) {
                self.grid = None;
            }
        }
        if let Some((form, id, editor)) = &mut self.form {
            let (id, editor) = (*id, *editor);
            match form.sync(tree) {
                Some(Some(values)) => {
                    self.form = None;
                    return Some((id, editor, Answer::Form(values)));
                }
                Some(None) => self.form = None,
                None => {}
            }
        }
        None
    }
}

/// What a command asked for came back as.
pub enum Answer {
    Grid(usize, usize),
    Form(Vec<String>),
}

/// The edit `edit` (bytes of `text`, the editor's text) made in the
/// editor, as one undo step, and its selections set.
pub fn apply(tree: &mut WidgetTree, editor: WidgetId, text: &str, edit: CommandEdit) {
    let Some(e) = tree.get_mut::<EditorView>(editor) else {
        return;
    };
    if e.buffer.text() != text {
        return; // changed since
    }
    let rope = e.buffer.rope().clone();
    let to_char = |b: usize| rope.byte_to_char(b.min(rope.len_bytes()));
    let edits: Vec<(std::ops::Range<usize>, String)> = edit
        .edits
        .iter()
        .map(|(r, t)| (to_char(r.start)..to_char(r.end), t.clone()))
        .collect();
    let caret = e.buffer.caret();
    if !edits.is_empty() {
        e.buffer.apply_edits(edits, caret);
    }
    if !edit.selections.is_empty() {
        let after = e.buffer.rope().clone();
        let to_char = |b: usize| after.byte_to_char(b.min(after.len_bytes()));
        let sels: Vec<oxide_text::Selection> = edit
            .selections
            .iter()
            .map(|r| oxide_text::Selection {
                anchor: to_char(r.start),
                head: to_char(r.end),
            })
            .collect();
        e.set_selections(&sels);
    }
    let f = tree.frame(editor);
    tree.invalidate(f);
}

/// A line comment's marker at the start of `rest`: the language's token
/// and any more of its last character, then a `!` (`//`, `///`, `//!`;
/// `#`, `##`), as IntelliJ tells doc comments from plain ones.
fn comment_marker<'a>(rest: &'a str, token: &str) -> Option<&'a str> {
    if token.is_empty() || !rest.starts_with(token) {
        return None;
    }
    let last = token.chars().last()?;
    let mut end = token.len();
    end += rest[end..].chars().take_while(|c| *c == last).count() * last.len_utf8();
    if rest[end..].starts_with('!') {
        end += 1;
    }
    Some(&rest[..end])
}

/// Fill Paragraph (D-680, D-689) in a file whose language fills no way
/// of its own: the line comment around byte `at` (lines with the same
/// indent and the same marker, between blank ones), or in a plain-text
/// file (`plain`) the paragraph, joined and filled to `margin`. Code is
/// never touched, as in IntelliJ: the caret must be in a comment or
/// plain text. `None` when there's nothing to fill or it's filled.
pub fn fill_text(
    text: &str,
    at: usize,
    comment: Option<&str>,
    plain: bool,
    margin: usize,
) -> Option<(std::ops::Range<usize>, String)> {
    let lines: Vec<&str> = text.split('\n').collect();
    let line = text[..at.min(text.len())].matches('\n').count();
    // A line's prefix (indent, and the comment marker with its space),
    // its body, and whether it's a comment.
    let split = |l: &str| -> (String, String, bool) {
        let l = l.strip_suffix('\r').unwrap_or(l);
        let indent = l.len() - l.trim_start().len();
        let mut p = l[..indent].to_string();
        let mut rest = &l[indent..];
        let mut is_comment = false;
        if let Some(m) = comment.and_then(|c| comment_marker(rest, c)) {
            p.push_str(m);
            let r = &rest[m.len()..];
            let sp = r.len() - r.trim_start().len();
            p.push_str(&r[..sp]);
            rest = &r[sp..];
            is_comment = true;
        }
        (p, rest.trim_end().to_string(), is_comment)
    };
    let (prefix, body, is_comment) = split(lines.get(line)?);
    if body.is_empty() || !(is_comment || plain) {
        return None;
    }
    let same = |l: &str| {
        let (p, b, c) = split(l);
        p == prefix && c == is_comment && !b.is_empty()
    };
    let mut a = line;
    while a > 0 && same(lines[a - 1]) {
        a -= 1;
    }
    let mut b = line + 1;
    while b < lines.len() && same(lines[b]) {
        b += 1;
    }
    let words: Vec<String> = lines[a..b]
        .iter()
        .flat_map(|l| {
            split(l)
                .1
                .split_whitespace()
                .map(str::to_string)
                .collect::<Vec<_>>()
        })
        .collect();
    let mut out: Vec<String> = Vec::new();
    let mut cur = prefix.clone();
    let mut empty = true;
    for w in words {
        if !empty && cur.chars().count() + 1 + w.chars().count() > margin {
            out.push(std::mem::take(&mut cur));
            cur = prefix.clone();
            empty = true;
        }
        if !empty {
            cur.push(' ');
        }
        cur.push_str(&w);
        empty = false;
    }
    out.push(cur);
    let start: usize = lines[..a].iter().map(|l| l.len() + 1).sum();
    let end = start + lines[a..b].join("\n").trim_end_matches('\r').len();
    let filled = out.join("\n");
    (filled != text[start..end]).then_some((start..end, filled))
}

/// A toolbar button: its icon, title (and keys), group, and whether it
/// opens a menu.
pub(crate) struct Button {
    pub icon: Option<oxide_render::Icon>,
    pub title: String,
    pub group: u8,
    pub menu: bool,
}

const BTN: f32 = 26.0;
const BAR_PAD: f32 = 3.0;
const SEP: f32 = 9.0;

/// The floating toolbar (D-675): a row of icon buttons on a popup's
/// background, groups apart, as IntelliJ's over a Markdown selection
/// (and a table marker's, D-1095).
pub(crate) struct FloatingToolbar {
    buttons: Vec<Button>,
    hover: Option<usize>,
    clicked: Rc<Cell<Option<(usize, Rect)>>>,
    label: &'static str,
    /// Keys that close it, as a table marker's toolbar (shown taking keys
    /// first, passing them on): set on Escape, or on any key with `any`.
    closed_by_keys: Option<(Rc<Cell<bool>>, bool)>,
}

impl FloatingToolbar {
    pub(crate) fn new(buttons: Vec<Button>, clicked: Rc<Cell<Option<(usize, Rect)>>>) -> Self {
        Self {
            buttons,
            hover: None,
            clicked,
            label: "Formatting",
            closed_by_keys: None,
        }
    }

    /// Named `label` for accessibility, and closed (`closed` set) by
    /// Escape, or by any key with `any`.
    pub(crate) fn closed_by_keys(
        mut self,
        label: &'static str,
        closed: Rc<Cell<bool>>,
        any: bool,
    ) -> Self {
        self.label = label;
        self.closed_by_keys = Some((closed, any));
        self
    }

    /// Each button's rect inside `b`.
    fn rects(&self, b: Rect) -> Vec<Rect> {
        let mut x = b.x + BAR_PAD;
        let mut out = Vec::new();
        for (i, btn) in self.buttons.iter().enumerate() {
            if i > 0 && self.buttons[i - 1].group != btn.group {
                x += SEP;
            }
            let w =
                if btn.icon.is_none() { BTN * 1.6 } else { BTN } + if btn.menu { 8.0 } else { 0.0 };
            out.push(Rect::new(x, b.y + BAR_PAD, w, BTN));
            x += w;
        }
        out
    }

    fn width(&self) -> f32 {
        let r = self.rects(Rect::new(0.0, 0.0, 0.0, 0.0));
        r.last().map_or(0.0, |l| l.x + l.w) + BAR_PAD
    }

    fn at(&self, b: Rect, p: (f32, f32)) -> Option<usize> {
        self.rects(b)
            .iter()
            .position(|r| p.0 >= r.x && p.0 < r.x + r.w && p.1 >= r.y && p.1 < r.y + r.h)
    }
}

impl Widget for FloatingToolbar {
    fn style(&self) -> Style {
        Style {
            size: Size {
                width: Dimension::length(self.width()),
                height: Dimension::length(BTN + 2.0 * BAR_PAD),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        (self.width(), BTN + 2.0 * BAR_PAD)
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        cx.scene.quad(
            Quad::fill(Rect::new(b.x, b.y + 3.0, b.w, b.h), theme::SHADOW.get())
                .rounded(8.0)
                .blur(10.0),
        );
        cx.scene.quad(
            Quad::fill(b, theme::POPUP.get())
                .rounded(8.0)
                .border(1.0, theme::MENU_BORDER.get()),
        );
        let rects = self.rects(b);
        for (i, (btn, r)) in self.buttons.iter().zip(&rects).enumerate() {
            if i > 0 && self.buttons[i - 1].group != btn.group {
                cx.scene.quad(Quad::fill(
                    Rect::new(r.x - SEP / 2.0 - 0.5, r.y + 5.0, 1.0, r.h - 10.0),
                    theme::BORDER.get(),
                ));
            }
            if self.hover == Some(i) {
                cx.scene
                    .quad(Quad::fill(*r, theme::ICON_HOVER.get()).rounded(4.0));
            }
            let iy = ((r.y + (r.h - 16.0) / 2.0) * s).round() / s;
            match &btn.icon {
                Some(icon) => {
                    let ix = ((r.x + 5.0) * s).round() / s;
                    cx.text.paint_icon(cx.scene, icon, (ix, iy), 16.0, 1.0);
                }
                None => {
                    // A title instead (the heading level's "Text").
                    let shaped: ShapedLine = cx.text.shape_line(
                        "Aa",
                        &[],
                        theme::UI_TEXT.get(),
                        &ui_style(theme::UI_FONT_SIZE),
                        s,
                    );
                    let ty = ((r.y + (r.h - shaped.height / s) / 2.0) * s).round() / s;
                    cx.text.paint_line(cx.scene, &shaped, (r.x + 7.0, ty));
                }
            }
            if btn.menu {
                cx.text.paint_icon(
                    cx.scene,
                    oxide_ui::icons::chevron_down(),
                    (r.x + r.w - 13.0, iy + 2.0),
                    12.0,
                    0.7,
                );
            }
        }
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseMoved { pos } => {
                let h = self.at(cx.bounds(), *pos);
                if h != self.hover {
                    self.hover = h;
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseExited => {
                if self.hover.take().is_some() {
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseDown { pos, .. } => {
                if let Some(i) = self.at(cx.bounds(), *pos) {
                    let r = self.rects(cx.bounds())[i];
                    self.clicked.set(Some((i, r)));
                }
                true
            }
            // Passed on to the focus either way.
            Event::KeyDown(_) => {
                if let Some((closed, true)) = &self.closed_by_keys {
                    closed.set(true);
                }
                false
            }
            _ => false,
        }
    }

    fn perform(&mut self, _cx: &mut EventCx, action: &Action) -> bool {
        if let Some((closed, _)) = &self.closed_by_keys
            && *action == actions::CANCEL
        {
            closed.set(true);
        }
        false
    }

    fn tooltip(&self, _pos: (f32, f32)) -> Option<String> {
        // The button under the pointer (`hover` follows it).
        self.hover
            .and_then(|i| self.buttons.get(i))
            .map(|btn| btn.title.clone())
    }

    fn overdraw(&self) -> f32 {
        // The shadow: 3 px down, blurred 10 (D-689).
        BAR_SHADOW
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Toolbar);
        cx.node.set_label(self.label);
        // Each button, pressable (D-689).
        for (i, (btn, r)) in self.buttons.iter().zip(self.rects(cx.bounds)).enumerate() {
            let mut n = accesskit::Node::new(accesskit::Role::Button);
            n.set_label(btn.title.as_str());
            n.set_bounds(cx.rect(r));
            n.add_action(accesskit::Action::Click);
            if btn.menu {
                n.set_has_popup(accesskit::HasPopup::Menu);
            }
            cx.add_virtual_child(i as u32, n);
        }
    }

    fn accessibility_action(
        &mut self,
        cx: &mut EventCx,
        action: accesskit::Action,
        virtual_child: Option<u32>,
    ) -> bool {
        let Some(i) = virtual_child.map(|i| i as usize) else {
            return false;
        };
        if action != accesskit::Action::Click || i >= self.buttons.len() {
            return false;
        }
        let r = self.rects(cx.bounds())[i];
        self.clicked.set(Some((i, r)));
        true
    }

    oxide_ui::impl_as_any!();
}

/// The table size picker's grid (D-676), as IntelliJ's: up to this many
/// rows and columns, the size under the pointer highlighted.
const GRID_ROWS: usize = 8;
const GRID_COLS: usize = 8;
const CELL: f32 = 16.0;
const CELL_GAP: f32 = 3.0;
const GRID_PAD: f32 = 10.0;
const LABEL_H: f32 = 22.0;

/// A rows × columns picker: hover (or arrows) to size, click (or Enter)
/// to choose. Rows count the header.
struct GridPicker {
    size: (usize, usize),
    chosen: Rc<Cell<Option<(usize, usize)>>>,
}

impl GridPicker {
    fn new(chosen: Rc<Cell<Option<(usize, usize)>>>) -> Self {
        Self {
            size: (2, 2),
            chosen,
        }
    }

    fn dims() -> (f32, f32) {
        (
            2.0 * GRID_PAD + GRID_COLS as f32 * (CELL + CELL_GAP) - CELL_GAP,
            2.0 * GRID_PAD + GRID_ROWS as f32 * (CELL + CELL_GAP) - CELL_GAP + LABEL_H,
        )
    }

    fn cell_at(b: Rect, p: (f32, f32)) -> Option<(usize, usize)> {
        let x = p.0 - b.x - GRID_PAD;
        let y = p.1 - b.y - GRID_PAD;
        if x < 0.0 || y < 0.0 {
            return None;
        }
        let c = (x / (CELL + CELL_GAP)) as usize;
        let r = (y / (CELL + CELL_GAP)) as usize;
        (r < GRID_ROWS && c < GRID_COLS).then_some((r + 1, c + 1))
    }
}

impl Widget for GridPicker {
    fn style(&self) -> Style {
        let (w, h) = Self::dims();
        Style {
            size: Size {
                width: Dimension::length(w),
                height: Dimension::length(h),
            },
            ..Default::default()
        }
    }

    fn measure(&mut self, _cx: &mut MeasureCx, _w: Option<f32>) -> (f32, f32) {
        Self::dims()
    }

    fn draw(&mut self, cx: &mut DrawCx) {
        let b = cx.bounds();
        let s = cx.scale;
        cx.scene.quad(
            Quad::fill(Rect::new(b.x, b.y + 4.0, b.w, b.h), theme::SHADOW.get())
                .rounded(8.0)
                .blur(12.0),
        );
        cx.scene.quad(
            Quad::fill(b, theme::POPUP.get())
                .rounded(8.0)
                .border(1.0, theme::MENU_BORDER.get()),
        );
        for r in 0..GRID_ROWS {
            for c in 0..GRID_COLS {
                let rect = Rect::new(
                    b.x + GRID_PAD + c as f32 * (CELL + CELL_GAP),
                    b.y + GRID_PAD + r as f32 * (CELL + CELL_GAP),
                    CELL,
                    CELL,
                );
                let on = r < self.size.0 && c < self.size.1;
                let q = if on {
                    Quad::fill(rect, theme::ACCENT.get()).rounded(2.0)
                } else {
                    Quad::fill(rect, theme::POPUP.get())
                        .rounded(2.0)
                        .border(1.0, theme::BORDER.get())
                };
                cx.scene.quad(q);
            }
        }
        let text = format!("{} × {}", self.size.1, self.size.0);
        let shaped = cx.text.shape_line(
            &text,
            &[],
            theme::UI_TEXT_SECONDARY.get(),
            &ui_style(theme::UI_FONT_SIZE - 1.0),
            s,
        );
        let x = ((b.x + (b.w - shaped.width / s) / 2.0) * s).round() / s;
        let y = ((b.y + b.h - GRID_PAD - LABEL_H + 6.0) * s).round() / s;
        cx.text.paint_line(cx.scene, &shaped, (x, y));
    }

    fn event(&mut self, cx: &mut EventCx, event: &Event) -> bool {
        match event {
            Event::MouseMoved { pos } => {
                if let Some(sz) = Self::cell_at(cx.bounds(), *pos)
                    && sz != self.size
                {
                    self.size = sz;
                    cx.set_needs_display();
                }
                true
            }
            Event::MouseDown { pos, .. } => {
                if let Some(sz) = Self::cell_at(cx.bounds(), *pos) {
                    self.chosen.set(Some(sz));
                }
                true
            }
            _ => false,
        }
    }

    fn perform(&mut self, cx: &mut EventCx, action: &Action) -> bool {
        let (r, c) = self.size;
        self.size = if *action == actions::MOVE_DOWN {
            ((r + 1).min(GRID_ROWS), c)
        } else if *action == actions::MOVE_UP {
            (r.saturating_sub(1).max(1), c)
        } else if *action == actions::MOVE_RIGHT {
            (r, (c + 1).min(GRID_COLS))
        } else if *action == actions::MOVE_LEFT {
            (r, c.saturating_sub(1).max(1))
        } else if *action == actions::INSERT_NEWLINE {
            self.chosen.set(Some(self.size));
            return true;
        } else {
            return false;
        };
        cx.set_needs_display();
        true
    }

    fn validate(&self, action: &Action) -> bool {
        [
            actions::MOVE_UP,
            actions::MOVE_DOWN,
            actions::MOVE_LEFT,
            actions::MOVE_RIGHT,
            actions::INSERT_NEWLINE,
        ]
        .contains(action)
    }

    fn overdraw(&self) -> f32 {
        // The shadow: 4 px down, blurred 12 (D-689).
        16.0
    }

    fn accessibility(&mut self, cx: &mut AccessCx) {
        cx.node.set_role(accesskit::Role::Dialog);
        cx.node.set_label(format!(
            "Table size: {} columns, {} rows",
            self.size.1, self.size.0
        ));
    }

    oxide_ui::impl_as_any!();
}

/// A command's form (D-676): a field per value, a checkbox for a yes/no.
#[derive(Clone)]
struct Form {
    fields: Vec<FormField>,
    states: Rc<RefCell<Vec<Option<State<String>>>>>,
    toggles: Rc<RefCell<Vec<Option<State<bool>>>>>,
}

impl PartialEq for Form {
    fn eq(&self, o: &Self) -> bool {
        Rc::ptr_eq(&self.states, &o.states)
    }
}

impl Component for Form {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let mut rows = Vec::new();
        let mut states = Vec::new();
        let mut toggles = Vec::new();
        for f in &self.fields {
            let text = cx.state(|| f.value.clone());
            let on = cx.state(|| f.value == "true");
            states.push(Some(text));
            toggles.push(Some(on));
            if f.toggle {
                rows.push(oxide_ui::kit::view::toggle(f.label.to_string(), on).boxed());
            } else {
                rows.push(
                    oxide_ui::vstack![
                        label(f.label.to_string()).size(12.0).secondary(),
                        oxide_ui::kit::view::text_field("", text).width(392.0),
                    ]
                    .spacing(4.0)
                    .boxed(),
                );
            }
        }
        *self.states.borrow_mut() = states;
        *self.toggles.borrow_mut() = toggles;
        oxide_ui::kit::view::vstack(rows)
            .spacing(10.0)
            .padding(4.0)
            .frame(Some(400.0), None)
    }
}

/// A dialog holding a [`Form`].
pub struct FormDialog {
    overlay: WidgetId,
    choice: Rc<Cell<Option<usize>>>,
    form: Form,
    open: bool,
}

impl FormDialog {
    pub(crate) fn show(tree: &mut WidgetTree, title: &str, fields: Vec<FormField>) -> Self {
        let form = Form {
            fields,
            states: Rc::default(),
            toggles: Rc::default(),
        };
        let f = form.clone();
        let (overlay, choice) = Dialog::show_with(
            tree,
            title,
            &[],
            Some(Box::new(move |tree: &mut WidgetTree, body: WidgetId| {
                oxide_ui::kit::view::hosting(tree, body, f);
            })),
            &["OK", "Cancel"],
            0,
            1,
        );
        Self {
            overlay,
            choice,
            form,
            open: true,
        }
    }

    fn values(&self) -> Vec<String> {
        let states = self.form.states.borrow();
        let toggles = self.form.toggles.borrow();
        self.form
            .fields
            .iter()
            .enumerate()
            .map(|(i, f)| {
                if f.toggle {
                    toggles
                        .get(i)
                        .and_then(|t| *t)
                        .map_or(f.value.clone(), |t| t.get().to_string())
                } else {
                    states
                        .get(i)
                        .and_then(|t| *t)
                        .map_or(f.value.clone(), |t| t.get())
                }
            })
            .collect()
    }

    /// The values once OK'd (`Some(None)`: cancelled).
    pub(crate) fn sync(&mut self, tree: &mut WidgetTree) -> Option<Option<Vec<String>>> {
        let c = self.choice.take()?;
        self.close(tree);
        Some((c == 0).then(|| self.values()))
    }

    fn close(&mut self, tree: &mut WidgetTree) {
        if std::mem::take(&mut self.open) {
            tree.close_overlay(self.overlay);
        }
    }

    /// Values typed and OK pressed (tests).
    #[cfg(test)]
    pub fn answer_for_tests(&self, values: &[&str]) {
        for (i, v) in values.iter().enumerate() {
            if let Some(Some(t)) = self.form.states.borrow().get(i) {
                t.set(v.to_string());
            }
        }
        self.choice.set(Some(0));
    }
}

#[cfg(test)]
impl EditorCommands {
    pub fn form_for_tests(&self) -> Option<&FormDialog> {
        self.form.as_ref().map(|(f, ..)| f)
    }

    pub fn grid_for_tests(&self) -> Option<GridChoice> {
        self.grid.as_ref().map(|(_, c, ..)| c.clone())
    }

    pub fn toolbar_for_tests(&self) -> Option<Vec<CommandId>> {
        let t = self.toolbar.as_ref()?;
        t.overlay?;
        Some(t.items.iter().map(|(_, id)| *id).collect())
    }

    /// The toolbar's overlay, while it shows.
    pub fn toolbar_overlay_for_tests(&self) -> Option<WidgetId> {
        self.toolbar.as_ref()?.overlay
    }

    pub fn click_toolbar_for_tests(&self, i: usize) {
        self.clicked.set(Some((i, Rect::default())));
    }
}

impl crate::Workbench {
    /// What a command is given in `editor`: its text, the selection
    /// (bytes), and where the selection starts on screen.
    fn command_input(
        &self,
        tree: &mut WidgetTree,
        editor: WidgetId,
    ) -> Option<(String, std::ops::Range<usize>, Rect)> {
        let e = tree.get_mut_quiet::<EditorView>(editor)?;
        let text = e.buffer.text();
        let rope = e.buffer.rope().clone();
        let r = e.buffer.sel.range();
        let anchor = e.char_rect(r.start);
        Some((
            text,
            rope.char_to_byte(r.start)..rope.char_to_byte(r.end),
            anchor,
        ))
    }

    /// Whether command `id` applies at `editor`'s selection (its
    /// `applies`; D-684).
    pub(crate) fn command_applies(
        &self,
        tree: &mut WidgetTree,
        id: CommandId,
        editor: WidgetId,
    ) -> bool {
        let Some(applies) = self.commands.get(id).applies else {
            return true;
        };
        let path = self
            .editors
            .docs
            .iter()
            .find(|d| d.editor == editor)
            .map(|d| d.path.clone())
            .unwrap_or_default();
        let Some((text, selection, _)) = self.command_input(tree, editor) else {
            return false;
        };
        applies(&CommandCx {
            root: &self.root_dir,
            path: &path,
            text: &text,
            selection,
            clipboard: None,
            settings: &self.settings,
        })
    }

    /// Run a language's editor command in the active editor (D-675): at
    /// once, or after its picker, form or menu (`choice`: the menu's
    /// answer).
    pub(crate) fn run_editor_command(
        &mut self,
        tree: &mut WidgetTree,
        id: CommandId,
        choice: Option<usize>,
    ) {
        let Some(d) = self.editors.active() else {
            return;
        };
        let (editor, path) = (d.editor, d.path.clone());
        let Some((text, selection, anchor)) = self.command_input(tree, editor) else {
            return;
        };
        let menu_at = self.commands.menu_at.take();
        let cx = CommandCx {
            root: &self.root_dir,
            path: &path,
            text: &text,
            selection,
            clipboard: oxide_ui::clipboard::get(),
            settings: &self.settings,
        };
        let cmd = self.commands.get(id).clone();
        let edit = match cmd.run {
            CommandRun::Edit(f) => f(&cx),
            CommandRun::Notice(f) => {
                self.notice = Some(f(&cx));
                return;
            }
            CommandRun::Copy(f) => {
                match f(&cx) {
                    Ok((text, said)) => {
                        oxide_ui::clipboard::set(&text);
                        self.notice = Some(said);
                    }
                    Err(e) => self.notice = Some(e),
                }
                return;
            }
            // Share (S21): what and where, asked first.
            CommandRun::Share(share) => {
                let what = (share.what)(&cx);
                drop(cx);
                match what {
                    Ok(text) => self.ask_share(tree, share, text),
                    Err(e) => self.notice = Some(e),
                }
                return;
            }
            CommandRun::Fix(kind) => {
                drop(cx);
                self.start_format_run(tree, vec![editor], crate::FormatRun::fixing(kind));
                return;
            }
            CommandRun::Browse => {
                drop(cx);
                self.open_in_browser(tree, editor, &path);
                return;
            }
            CommandRun::BrowsePage(f) => {
                let page = f(&cx);
                drop(cx);
                match page {
                    Ok(page) => self.open_in_browser(tree, editor, &page),
                    Err(e) => self.notice = Some(e),
                }
                return;
            }
            CommandRun::Grid(_) => {
                self.commands.show_grid(tree, id, editor, anchor);
                return;
            }
            CommandRun::Form(title, fields, _) | CommandRun::FormFiles(title, fields, _) => {
                let fields = fields(&cx);
                self.commands.show_form(tree, id, editor, title, fields);
                return;
            }
            CommandRun::Choice(list, f) => match choice {
                Some(i) => f(&cx, i),
                None => {
                    use oxide_ui::kit::widgets::{MenuEntry, MenuRow};
                    let (titles, current) = list(&cx);
                    let mut acts = Vec::new();
                    let mut entries: Vec<MenuEntry> = Vec::new();
                    for (i, t) in titles.iter().enumerate() {
                        acts.push(crate::CtxAct::EditorCommand(id, Some(i)));
                        let title = if current == Some(i) {
                            format!("✓ {t}")
                        } else {
                            (*t).to_string()
                        };
                        entries.push(MenuRow::new(title, i).into());
                    }
                    let at = menu_at.map_or((anchor.x, anchor.y + anchor.h + 2.0), |r| {
                        (r.x, r.y + r.h + 2.0)
                    });
                    self.show_command_menu(tree, entries, acts, at);
                    return;
                }
            },
        };
        match edit {
            Some(edit) => {
                self.commands.close_toolbar(tree);
                apply(tree, editor, &text, edit);
            }
            None => self.notice = Some(format!("{} doesn't apply here", cmd.title)),
        }
    }

    fn show_command_menu(
        &mut self,
        tree: &mut WidgetTree,
        entries: Vec<oxide_ui::kit::widgets::MenuEntry>,
        acts: Vec<crate::CtxAct>,
        at: (f32, f32),
    ) {
        if let Some((m, ..)) = self.ctx_menu.take() {
            tree.close_overlay(m);
        }
        let chosen: Rc<Cell<Option<usize>>> = Rc::default();
        let menu = oxide_ui::kit::widgets::ContextMenu::new(entries, chosen.clone());
        let menu = oxide_ui::kit::widgets::ContextMenu::show_menu(tree, menu, at);
        self.ctx_menu = Some((menu, chosen, acts));
    }

    /// The Insert popup (D-676): Generate (⌘N) in a file whose language
    /// has things to insert, at the caret.
    pub(crate) fn show_insert_popup(&mut self, tree: &mut WidgetTree, path: &Path) {
        use oxide_ui::kit::widgets::{MenuEntry, MenuRow};
        let Some(d) = self.editors.active() else {
            return;
        };
        let editor = d.editor;
        let Some((_, _, anchor)) = self.command_input(tree, editor) else {
            return;
        };
        let mut acts = Vec::new();
        let mut entries: Vec<MenuEntry> = Vec::new();
        for (i, id) in self.commands.inserts(path).into_iter().enumerate() {
            let cmd = self.commands.get(id);
            let mut row = MenuRow::new(cmd.title, i);
            if let Some(icon) = cmd.icon {
                row = row.icon(&icon());
            }
            if let Some(k) = cmd
                .keys
                .and_then(oxide_ui::kit::Keystroke::parse)
                .map(|k| k.display_mac())
            {
                row = row.keys(k);
            }
            entries.push(row.into());
            acts.push(crate::CtxAct::EditorCommand(id, None));
        }
        self.show_command_menu(tree, entries, acts, (anchor.x, anchor.y + anchor.h + 2.0));
    }

    /// Fill Paragraph (D-680) for a file whose language has none of its
    /// own: the plain text or line comment around the caret, joined and
    /// filled to the right margin.
    pub(crate) fn fill_paragraph(&mut self, tree: &mut WidgetTree) {
        let Some(d) = self.editors.active() else {
            return;
        };
        let (editor, path) = (d.editor, d.path.clone());
        let Some((text, selection, _)) = self.command_input(tree, editor) else {
            return;
        };
        let tokens = crate::language::comment_tokens(&self.comments, &path);
        let margin = self.settings.int("editor.right_margin").max(10) as usize;
        // Plain text: a file no language reads (D-689).
        let plain = !self.syntax.has_grammar(&path);
        match fill_text(
            &text,
            selection.start,
            tokens.line.as_deref(),
            plain,
            margin,
        ) {
            Some((r, filled)) => {
                let caret = r.start + filled.len();
                apply(
                    tree,
                    editor,
                    &text,
                    CommandEdit {
                        edits: vec![(r, filled)],
                        selections: vec![caret..caret],
                    },
                );
            }
            None => self.notice = Some("Nothing to fill here: only comments and plain text".into()),
        }
    }

    /// Each frame (D-675): the floating toolbar kept over the selection,
    /// its clicks, and pickers' and forms' answers.
    pub(crate) fn sync_editor_commands(&mut self, tree: &mut WidgetTree) {
        self.commands.focused = tree.focused();
        if self.commands.contribs.is_empty() {
            return;
        }
        let active = self.editors.active().map(|d| (d.editor, d.path.clone()));
        let clicked = self.commands.sync_toolbar(
            tree,
            active.as_ref().map(|(e, p)| (*e, p.as_path())),
            &self.settings,
        );
        if let Some((i, rect)) = clicked
            && let Some(id) = self.commands.toolbar_command(i)
        {
            self.commands.menu_at = Some(rect);
            self.run_editor_command(tree, id, None);
        }
        // Configure Format's answer (S26): the file's table format.
        if let Some((form, path, format)) = &mut self.table_format
            && let Some(answer) = form.sync(tree)
        {
            let (path, format) = (path.clone(), *format);
            self.table_format = None;
            if let Some(values) = answer {
                let options = (format.options)(&values);
                self.set_table_options(&path, &options);
            }
        }
        if let Some((id, editor, answer)) = self.commands.take_answer(tree) {
            let path = self
                .editors
                .docs
                .iter()
                .find(|d| d.editor == editor)
                .map(|d| d.path.clone())
                .unwrap_or_default();
            let Some((text, selection, _)) = self.command_input(tree, editor) else {
                return;
            };
            let cx = CommandCx {
                root: &self.root_dir,
                path: &path,
                text: &text,
                selection,
                clipboard: oxide_ui::clipboard::get(),
                settings: &self.settings,
            };
            let edit = match (self.commands.get(id).run, answer) {
                (CommandRun::Grid(f), Answer::Grid(r, c)) => f(&cx, r, c),
                (CommandRun::Form(_, _, f), Answer::Form(v)) => f(&cx, &v),
                // New files first, none over one that's there (S25).
                (CommandRun::FormFiles(_, _, f), Answer::Form(v)) => match f(&cx, &v) {
                    Ok((edit, files)) => {
                        if let Some(f) = files.iter().find(|f| !f.replace && f.path.exists()) {
                            self.notice = Some(format!("{} exists already", f.path.display()));
                            return;
                        }
                        for f in &files {
                            if let Some(dir) = f.path.parent() {
                                let _ = std::fs::create_dir_all(dir);
                            }
                            if let Err(e) = std::fs::write(&f.path, &f.bytes) {
                                self.notice =
                                    Some(format!("Can't write {}: {e}", f.path.display()));
                                return;
                            }
                        }
                        // Said where, for a command that edits nothing.
                        if edit.edits.is_empty()
                            && let Some(f) = files.first()
                        {
                            self.notice = Some(format!("Saved {}", f.path.display()));
                        }
                        Some(edit)
                    }
                    Err(e) => {
                        self.notice = Some(e);
                        None
                    }
                },
                _ => None,
            };
            if let Some(edit) = edit {
                apply(tree, editor, &text, edit);
                tree.set_focus(Some(editor));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn fills_text_and_comments() {
        let t = "// one two\n// three four five\n\nx";
        let (r, s) = super::fill_text(t, 3, Some("//"), false, 14).unwrap();
        assert_eq!(&t[r], "// one two\n// three four five");
        assert_eq!(s, "// one two\n// three four\n// five");
        assert_eq!(
            super::fill_text("a b\nc", 0, None, true, 80).unwrap().1,
            "a b c"
        );
        assert_eq!(super::fill_text("\n", 0, None, true, 80), None);
    }

    /// Code is never filled, and doc comments keep their marker apart
    /// from plain ones (D-689).
    #[test]
    fn fill_never_touches_code() {
        let code = "fn main() {\n    let x = 1;\n    let y = 2;\n}\n";
        assert_eq!(super::fill_text(code, 20, Some("//"), false, 80), None);
        // JSON and other files without a line comment: nothing.
        assert_eq!(
            super::fill_text("{\n  \"a\": 1\n}", 3, None, false, 80),
            None
        );
        // Code after a comment isn't pulled in.
        let t = "// a b\nlet x = 1;\n";
        assert_eq!(super::fill_text(t, 0, Some("//"), false, 80), None);
        let t = "// a\n// b\nlet x = 1;\n";
        let (r, s) = super::fill_text(t, 0, Some("//"), false, 80).unwrap();
        assert_eq!((&t[r], s.as_str()), ("// a\n// b", "// a b"));
        // `///` and `//!` lines are their own paragraphs, marker kept.
        let t = "/// one\n/// two\n// three\n//! four\n";
        let (r, s) = super::fill_text(t, 0, Some("//"), false, 80).unwrap();
        assert_eq!((&t[r], s.as_str()), ("/// one\n/// two", "/// one two"));
        assert_eq!(super::fill_text(t, 18, Some("//"), false, 80), None);
        // `#` comments.
        let t = "## a\n## b\n# c\nx = 1\n";
        let (r, s) = super::fill_text(t, 0, Some("#"), false, 80).unwrap();
        assert_eq!((&t[r], s.as_str()), ("## a\n## b", "## a b"));
        assert_eq!(super::comment_marker("//! x", "//"), Some("//!"));
        assert_eq!(super::comment_marker("//// x", "//"), Some("////"));
        assert_eq!(super::comment_marker("/ x", "//"), None);
    }
}
