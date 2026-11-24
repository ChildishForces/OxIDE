//! The declarative layer's contract: one state change re-runs only the
//! bodies that read it, calls only the setters for what changed, and
//! repaints only those widgets.

use std::cell::Cell;

use oxide_render::{Rect, Scene, TextSystem};
use winit::event::{Ime, MouseButton};

use super::*;
use crate::kit::widgets::{Button, Label, TextField, Toggle};
use crate::kit::{Event, WidgetTree};
use crate::{hstack, vstack};

thread_local! {
    static COUNTER_RUNS: Cell<u32> = const { Cell::new(0) };
    static CHILD_RUNS: Cell<u32> = const { Cell::new(0) };
}

struct Harness {
    tree: WidgetTree,
    text: TextSystem,
    scene: Scene,
}

impl Harness {
    fn new(root: impl Component) -> (Self, WidgetId) {
        let mut tree = WidgetTree::new();
        let window = tree.add(Panel::new(taffy::Style {
            flex_direction: taffy::FlexDirection::Column,
            ..Default::default()
        }));
        tree.set_root(window);
        let host = hosting(&mut tree, window, root);
        let mut h = Self {
            tree,
            text: TextSystem::new(),
            scene: Scene::new(1.0),
        };
        h.paint();
        (h, host)
    }

    /// Lay out and paint; the rects repainted (`None` = everything).
    fn paint(&mut self) -> Option<Vec<Rect>> {
        self.tree.layout((600.0, 400.0), 1.0, &mut self.text);
        self.scene.clear(1.0);
        self.tree.paint(&mut self.scene, &mut self.text)
    }

    fn find<T: Widget>(&mut self, pred: impl Fn(&mut T) -> bool) -> Vec<WidgetId> {
        let mut out = Vec::new();
        let mut stack: Vec<WidgetId> = self.tree.root().into_iter().collect();
        while let Some(id) = stack.pop() {
            if self.tree.get_mut_quiet::<T>(id).is_some_and(&pred) {
                out.push(id);
            }
            stack.extend(self.tree.children(id).iter().rev());
        }
        out
    }

    fn label(&mut self, text: &str) -> Option<WidgetId> {
        self.find::<Label>(|l| l.text() == text).first().copied()
    }

    fn labels(&mut self) -> Vec<String> {
        let ids = self.find::<Label>(|_| true);
        ids.iter()
            .map(|&id| {
                self.tree
                    .get_mut_quiet::<Label>(id)
                    .unwrap()
                    .text()
                    .to_string()
            })
            .collect()
    }

    fn click(&mut self, id: WidgetId) {
        let f = self.tree.frame(id);
        let p = (f.x + 4.0, f.y + f.h / 2.0);
        self.tree.mouse_down(p, MouseButton::Left, 1);
        self.tree.mouse_up(p, MouseButton::Left);
    }
}

fn inside(r: &Rect, outer: &Rect) -> bool {
    r.x >= outer.x - 0.01
        && r.y >= outer.y - 0.01
        && r.x + r.w <= outer.x + outer.w + 0.01
        && r.y + r.h <= outer.y + outer.h + 0.01
}

fn union(a: Rect, b: Rect) -> Rect {
    let (x0, y0) = (a.x.min(b.x), a.y.min(b.y));
    let (x1, y1) = ((a.x + a.w).max(b.x + b.w), (a.y + a.h).max(b.y + b.h));
    Rect::new(x0, y0, x1 - x0, y1 - y0)
}

fn grow(r: Rect, m: f32) -> Rect {
    Rect::new(r.x - m, r.y - m, r.w + 2.0 * m, r.h + 2.0 * m)
}

// ── A counter ───────────────────────────────────────────────────────────

#[derive(Clone, PartialEq)]
struct Counter;

impl Component for Counter {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        COUNTER_RUNS.set(COUNTER_RUNS.get() + 1);
        let count = cx.state(|| 0);
        vstack![
            label("A fixed title"),
            hstack![
                button("Increment").on_click(move || count.update(|c| *c += 1)),
                label(format!("Count: {}", count.get())),
            ],
        ]
        .padding(16.0)
    }
}

#[test]
fn a_state_change_rerenders_once_and_repaints_only_what_changed() {
    let (mut h, _) = Harness::new(Counter);
    let runs = COUNTER_RUNS.get();
    let button = h.find::<Button>(|_| true)[0];
    let count = h.label("Count: 0").expect("initial label");
    let old_count = h.tree.frame(count);

    h.click(button);
    assert_eq!(flush(&mut h.tree), 1, "one body ran");
    assert_eq!(COUNTER_RUNS.get(), runs + 1);
    assert_eq!(h.label("Count: 1"), Some(count), "same widget, new text");

    // Damage: the label (its text changed) and the button (pressed state):
    // nothing else, in particular not the title or the window.
    // (Nearby rects may be merged into their union.)
    let title = h.label("A fixed title").unwrap();
    let title = h.tree.frame(title);
    let damage = h.paint().expect("partial");
    // The label repaints its old and new frames (its width changed).
    let label_area = union(old_count, h.tree.frame(count));
    let allowed = union(grow(label_area, 1.0), grow(h.tree.frame(button), 3.0));
    for r in &damage {
        assert!(inside(r, &allowed), "{r:?} outside {allowed:?}");
        assert!(r.y >= title.y + title.h, "the title isn't repainted: {r:?}");
    }

    // Nothing changed: nothing runs.
    assert_eq!(flush(&mut h.tree), 0);
    assert_eq!(h.paint(), Some(vec![]));
}

// ── Observation granularity ─────────────────────────────────────────────

#[derive(Clone, PartialEq)]
struct Child {
    title: String,
}

impl Component for Child {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        CHILD_RUNS.set(CHILD_RUNS.get() + 1);
        let on = cx.state(|| false);
        vstack![
            toggle(self.title.clone(), on),
            on.get().then(|| label("Child detail")),
        ]
    }
}

#[derive(Clone, PartialEq)]
struct Parent;

impl Component for Parent {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let name = cx.state(|| String::from("Ada"));
        let show = cx.state(|| true);
        vstack![
            text_field("Name", name),
            label(format!("Hello, {}", name.get())),
            toggle("Show child", show),
            show.get().then(|| Child {
                title: format!("Options for {}", name.get())
            }),
        ]
    }
}

#[test]
fn child_state_rerenders_only_the_child_and_conditionals_insert_and_remove() {
    let (mut h, _) = Harness::new(Parent);
    let child_runs = CHILD_RUNS.get();
    assert!(h.label("Child detail").is_none());

    // The child's own toggle: only the child's body runs.
    let child_toggle = h.find::<Toggle>(|_| true)[1];
    h.click(child_toggle);
    assert_eq!(flush(&mut h.tree), 1);
    assert_eq!(CHILD_RUNS.get(), child_runs + 1);
    assert!(
        h.label("Child detail").is_some(),
        "Option inserted the label"
    );
    // Damage stays within the child.
    h.paint();

    // Hide the child: its widgets and state go away.
    let show = h.find::<Toggle>(|_| true)[0];
    h.click(show);
    flush(&mut h.tree);
    assert!(h.label("Child detail").is_none());
    assert_eq!(h.find::<Toggle>(|_| true).len(), 1);

    // Show it again: fresh state (detail hidden).
    h.click(show);
    flush(&mut h.tree);
    assert_eq!(h.find::<Toggle>(|_| true).len(), 2);
    assert!(
        h.label("Child detail").is_none(),
        "state was dropped with the child"
    );
}

#[test]
fn a_binding_flows_from_typing_to_dependent_views_and_child_props() {
    let (mut h, _) = Harness::new(Parent);
    let field = h.find::<TextField>(|_| true)[0];
    h.tree.set_focus(Some(field));
    h.tree.key_event(&Event::Ime(Ime::Commit("!".into())));
    let child_runs = CHILD_RUNS.get();
    flush(&mut h.tree);
    assert!(h.label("Hello, Ada!").is_some(), "{:?}", h.labels());
    // The child's prop changed (title), so it re-ran too.
    assert_eq!(CHILD_RUNS.get(), child_runs + 1);
    assert!(h.find::<Toggle>(|_| true).len() == 2);
    // The field kept its own text (and caret): no setter call needed.
    assert_eq!(
        h.tree.get_mut_quiet::<TextField>(field).unwrap().text(),
        "Ada!"
    );
}

// ── Lists and type changes ──────────────────────────────────────────────

#[derive(Clone, PartialEq)]
struct Items;

impl Component for Items {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let n = cx.state(|| 2usize);
        let fancy = cx.state(|| false);
        vstack![
            button("Add").on_click(move || n.update(|n| *n += 1)),
            button("Remove").on_click(move || n.update(|n| *n = n.saturating_sub(1))),
            toggle("Fancy", fancy),
            (0..n.get())
                .map(|i| label(format!("Item {i}")))
                .collect::<Vec<_>>(),
            if fancy.get() {
                button("Fancy").boxed()
            } else {
                label("Plain").boxed()
            },
            label("End"),
        ]
    }
}

#[test]
fn lists_grow_and_shrink_and_boxed_views_swap_widgets() {
    let (mut h, _) = Harness::new(Items);
    let buttons = h.find::<Button>(|_| true);
    let (add, remove) = (buttons[0], buttons[1]);
    let order = |h: &mut Harness| h.labels();
    assert_eq!(order(&mut h), ["Item 0", "Item 1", "Plain", "End"]);

    h.click(add);
    flush(&mut h.tree);
    assert_eq!(
        order(&mut h),
        ["Item 0", "Item 1", "Item 2", "Plain", "End"]
    );

    h.click(remove);
    h.click(remove);
    flush(&mut h.tree);
    assert_eq!(order(&mut h), ["Item 0", "Plain", "End"]);

    let fancy = h.find::<Toggle>(|_| true)[0];
    h.click(fancy);
    flush(&mut h.tree);
    assert_eq!(order(&mut h), ["Item 0", "End"]);
    assert!(h.find::<Button>(|b| b.title() == "Fancy").len() == 1);
    // Layout and paint stay consistent after the structural changes.
    h.paint();
}

/// A count shown in a label, its state handed out.
#[derive(Clone, PartialEq)]
struct Shown(std::rc::Rc<std::cell::Cell<Option<State<u32>>>>);

impl Component for Shown {
    fn body(&self, cx: &mut ViewCx) -> impl View {
        let n = cx.state(|| 0u32);
        self.0.set(Some(n));
        label(format!("n = {}", n.get()))
    }
}

/// A view in another tree (a secondary window's) is left alone by this
/// tree's flush and re-renders in its own (D-324): before, the first
/// flush took it and dropped it, or rendered it into the wrong tree.
#[test]
fn views_rerender_in_their_own_tree() {
    let state: std::rc::Rc<std::cell::Cell<Option<State<u32>>>> = Default::default();
    let mut main = WidgetTree::new();
    let r = main.add(Panel::new(taffy::Style::default()));
    main.set_root(r);
    let mut other = WidgetTree::new();
    let r2 = other.add(Panel::new(taffy::Style::default()));
    other.set_root(r2);
    hosting(&mut other, r2, Shown(state.clone()));
    let n = state.get().unwrap();
    n.set(1);
    assert_eq!(flush(&mut main), 0, "not this tree's");
    assert_eq!(flush(&mut other), 1, "still dirty for its own");
    let mut labels = Vec::new();
    let mut stack = vec![r2];
    while let Some(id) = stack.pop() {
        if let Some(l) = other.get_mut_quiet::<Label>(id) {
            labels.push(l.text().to_string());
        }
        stack.extend(other.children(id).iter().copied());
    }
    assert_eq!(labels, ["n = 1"]);
}
