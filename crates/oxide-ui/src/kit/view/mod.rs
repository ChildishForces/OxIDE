//! The declarative layer (ADR 0003): SwiftUI-style views over `kit`.
//!
//! A [`Component`]'s `body` is a function of its props and [`State`]. It
//! returns a tree of view *values* (`vstack![label(..), toggle(..)]`), which
//! are built once into ordinary kit widgets. When state that a body read
//! changes, only that component's body runs again, and the new view tree is
//! diffed against the previous one: unchanged values do nothing, changed
//! ones call the matching widget setter, which invalidates only that
//! widget. Structure (`Option`, `Vec`, `.boxed()`) inserts and removes
//! widgets.
//!
//! - **Observation decides which bodies re-run:** `State::get` during a
//!   component's body (or while its views are built) records a dependency.
//! - **The diff decides what changes:** `View::rebuild(prev)` compares
//!   fields and calls setters.
//! - **Identity is position** within the parent (as in SwiftUI); state
//!   lives with the component instance and is dropped with it.
//! - **State hooks are ordered:** call `cx.state(..)` unconditionally and
//!   in the same order on every run (like React hooks).
//!
//! Everything runs on the UI thread; the state store is thread-local.

mod elements;
mod state;

use std::any::Any;

pub use elements::*;
pub use state::{State, ViewCx, has_dirty};

use super::widgets::Panel;
use super::{Widget, WidgetId, WidgetTree};
use state::ComponentId;

/// Where views insert and update widgets: a cursor over a parent's
/// children. Each [`View`] occupies exactly one child slot.
pub struct BuildCx<'a> {
    pub tree: &'a mut WidgetTree,
    parent: WidgetId,
    index: usize,
    depth: u32,
}

impl<'a> BuildCx<'a> {
    fn new(tree: &'a mut WidgetTree, parent: WidgetId, index: usize, depth: u32) -> Self {
        Self {
            tree,
            parent,
            index,
            depth,
        }
    }

    /// Insert a widget at the cursor and step past it.
    pub fn insert(&mut self, widget: impl Widget) -> WidgetId {
        let id = self.tree.add(widget);
        self.tree.insert_at(self.parent, self.index, id);
        self.index += 1;
        id
    }

    /// The widget at the cursor.
    pub fn current(&self) -> Option<WidgetId> {
        self.tree.children(self.parent).get(self.index).copied()
    }

    /// Step past the widget at the cursor (it was updated in place).
    pub fn skip(&mut self) {
        self.index += 1;
    }

    /// Remove the widget at the cursor (and its subtree).
    pub fn delete_current(&mut self) {
        if let Some(id) = self.current() {
            self.tree.remove(id);
        }
    }

    /// Run `f` with a cursor at the start of `parent`'s children.
    pub fn children<R>(&mut self, parent: WidgetId, f: impl FnOnce(&mut BuildCx) -> R) -> R {
        let mut cx = BuildCx::new(self.tree, parent, 0, self.depth);
        f(&mut cx)
    }
}

/// A view value: builds one widget and later updates it from a newer value.
pub trait View: 'static {
    /// What the view keeps between rebuilds (typically its widget's id).
    type State: 'static;

    /// Insert exactly one widget at the cursor.
    fn build(&self, cx: &mut BuildCx) -> Self::State;

    /// Update the widget at the cursor from `prev` to `self` (calling only
    /// the setters for what differs), or replace it; then step past it.
    fn rebuild(&self, prev: &Self, state: &mut Self::State, cx: &mut BuildCx);

    /// Release what isn't a widget (components, state). The caller removes
    /// the widget subtree.
    fn teardown(&self, state: &mut Self::State);
}

/// Zero or more views in a row: a stack's children.
pub trait ViewSeq: 'static {
    type State: 'static;
    fn build(&self, cx: &mut BuildCx) -> Self::State;
    fn rebuild(&self, prev: &Self, state: &mut Self::State, cx: &mut BuildCx);
    /// Tear down and remove this sequence's widgets at the cursor.
    fn remove(&self, state: &mut Self::State, cx: &mut BuildCx);
    /// Tear down without removing widgets (their parent is being removed).
    fn release(&self, state: &mut Self::State);
}

impl<V: View> ViewSeq for V {
    type State = V::State;

    fn build(&self, cx: &mut BuildCx) -> Self::State {
        View::build(self, cx)
    }

    fn rebuild(&self, prev: &Self, state: &mut Self::State, cx: &mut BuildCx) {
        View::rebuild(self, prev, state, cx);
    }

    fn remove(&self, state: &mut Self::State, cx: &mut BuildCx) {
        self.teardown(state);
        cx.delete_current();
    }

    fn release(&self, state: &mut Self::State) {
        self.teardown(state);
    }
}

/// `cond.then(|| view)`: present or absent.
impl<V: View> ViewSeq for Option<V> {
    type State = Option<V::State>;

    fn build(&self, cx: &mut BuildCx) -> Self::State {
        self.as_ref().map(|v| View::build(v, cx))
    }

    fn rebuild(&self, prev: &Self, state: &mut Self::State, cx: &mut BuildCx) {
        match (self, prev, state.as_mut()) {
            (Some(v), Some(p), Some(s)) => View::rebuild(v, p, s, cx),
            (Some(v), _, _) => *state = Some(View::build(v, cx)),
            (None, Some(p), Some(s)) => {
                ViewSeq::remove(p, s, cx);
                *state = None;
            }
            (None, _, _) => {}
        }
    }

    fn remove(&self, state: &mut Self::State, cx: &mut BuildCx) {
        if let (Some(v), Some(s)) = (self, state.as_mut()) {
            ViewSeq::remove(v, s, cx);
        }
    }

    fn release(&self, state: &mut Self::State) {
        if let (Some(v), Some(s)) = (self, state.as_mut()) {
            v.teardown(s);
        }
    }
}

/// Lists, matched by position: the common prefix is rebuilt, the rest
/// inserted or removed at the end.
impl<V: View> ViewSeq for Vec<V> {
    type State = Vec<V::State>;

    fn build(&self, cx: &mut BuildCx) -> Self::State {
        self.iter().map(|v| View::build(v, cx)).collect()
    }

    fn rebuild(&self, prev: &Self, state: &mut Self::State, cx: &mut BuildCx) {
        let common = self.len().min(prev.len());
        for i in 0..common {
            View::rebuild(&self[i], &prev[i], &mut state[i], cx);
        }
        for (p, s) in prev[common..]
            .iter()
            .zip(state.drain(common..).collect::<Vec<_>>().iter_mut())
        {
            ViewSeq::remove(p, s, cx);
        }
        for v in &self[common..] {
            state.push(View::build(v, cx));
        }
    }

    fn remove(&self, state: &mut Self::State, cx: &mut BuildCx) {
        for (v, s) in self.iter().zip(state.iter_mut()) {
            ViewSeq::remove(v, s, cx);
        }
    }

    fn release(&self, state: &mut Self::State) {
        for (v, s) in self.iter().zip(state.iter_mut()) {
            v.teardown(s);
        }
    }
}

macro_rules! tuple_seq {
    ($($t:ident $i:tt),+) => {
        impl<$($t: ViewSeq),+> ViewSeq for ($($t,)+) {
            type State = ($($t::State,)+);

            fn build(&self, cx: &mut BuildCx) -> Self::State {
                ($(self.$i.build(cx),)+)
            }

            fn rebuild(&self, prev: &Self, state: &mut Self::State, cx: &mut BuildCx) {
                $(self.$i.rebuild(&prev.$i, &mut state.$i, cx);)+
            }

            fn remove(&self, state: &mut Self::State, cx: &mut BuildCx) {
                $(self.$i.remove(&mut state.$i, cx);)+
            }

            fn release(&self, state: &mut Self::State) {
                $(self.$i.release(&mut state.$i);)+
            }
        }
    };
}

impl ViewSeq for () {
    type State = ();
    fn build(&self, _cx: &mut BuildCx) {}
    fn rebuild(&self, _prev: &Self, _state: &mut (), _cx: &mut BuildCx) {}
    fn remove(&self, _state: &mut (), _cx: &mut BuildCx) {}
    fn release(&self, _state: &mut ()) {}
}

tuple_seq!(A 0);
tuple_seq!(A 0, B 1);
tuple_seq!(A 0, B 1, C 2);
tuple_seq!(A 0, B 1, C 2, D 3);
tuple_seq!(A 0, B 1, C 2, D 3, E 4);
tuple_seq!(A 0, B 1, C 2, D 3, E 4, F 5);
tuple_seq!(A 0, B 1, C 2, D 3, E 4, F 5, G 6);
tuple_seq!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7);
tuple_seq!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8);
tuple_seq!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9);
tuple_seq!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10);
tuple_seq!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10, L 11);
tuple_seq!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10, L 11, M 12);
tuple_seq!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10, L 11, M 12, N 13);
tuple_seq!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10, L 11, M 12, N 13, O 14);
tuple_seq!(A 0, B 1, C 2, D 3, E 4, F 5, G 6, H 7, I 8, J 9, K 10, L 11, M 12, N 13, O 14, P 15);

// ── Type erasure ────────────────────────────────────────────────────────

trait DynView {
    fn as_any(&self) -> &dyn Any;
    fn dyn_build(&self, cx: &mut BuildCx) -> Box<dyn Any>;
    fn dyn_rebuild(&self, prev: &dyn DynView, state: &mut Box<dyn Any>, cx: &mut BuildCx);
    fn dyn_teardown(&self, state: &mut Box<dyn Any>);
}

impl<V: View> DynView for V {
    fn as_any(&self) -> &dyn Any {
        self
    }

    fn dyn_build(&self, cx: &mut BuildCx) -> Box<dyn Any> {
        Box::new(self.build(cx))
    }

    fn dyn_rebuild(&self, prev: &dyn DynView, state: &mut Box<dyn Any>, cx: &mut BuildCx) {
        match (
            prev.as_any().downcast_ref::<V>(),
            state.downcast_mut::<V::State>(),
        ) {
            (Some(p), Some(s)) => self.rebuild(p, s, cx),
            _ => {
                // A different type: replace the widget in place.
                prev.dyn_teardown(state);
                cx.delete_current();
                *state = self.dyn_build(cx);
            }
        }
    }

    fn dyn_teardown(&self, state: &mut Box<dyn Any>) {
        if let Some(s) = state.downcast_mut::<V::State>() {
            self.teardown(s);
        }
    }
}

/// A view of any type (`view.boxed()`), for `if`/`else` or `match` arms of
/// different types. A changed type replaces the widget.
pub struct AnyView(Box<dyn DynView>);

impl View for AnyView {
    type State = Box<dyn Any>;

    fn build(&self, cx: &mut BuildCx) -> Self::State {
        self.0.dyn_build(cx)
    }

    fn rebuild(&self, prev: &Self, state: &mut Self::State, cx: &mut BuildCx) {
        self.0.dyn_rebuild(&*prev.0, state, cx);
    }

    fn teardown(&self, state: &mut Self::State) {
        self.0.dyn_teardown(state);
    }
}

// ── Components ──────────────────────────────────────────────────────────

/// A view with a body and state (a SwiftUI `View` struct). Its fields are
/// its props: the body re-runs when they change (`!=`) or when state it
/// read changes.
pub trait Component: Clone + PartialEq + 'static {
    fn body(&self, cx: &mut ViewCx) -> impl View;
}

/// What the store keeps for a live component.
trait ComponentRecord {
    /// Run the body again and diff it into the widgets at the cursor.
    fn rerender(&mut self, id: ComponentId, cx: &mut BuildCx);
    fn teardown(&mut self);
    /// The component's root widget.
    fn widget(&self) -> Option<WidgetId>;
    fn set_props(&mut self, props: &dyn Any);
}

struct Record<C: Component> {
    props: C,
    body: Box<dyn Any>,
    state: Box<dyn Any>,
    /// `teardown` for the body's (opaque) type, captured at build time.
    teardown: fn(&dyn Any, &mut Box<dyn Any>),
    widget: Option<WidgetId>,
}

fn teardown_erased<B: View>(body: &dyn Any, state: &mut Box<dyn Any>) {
    if let (Some(b), Some(s)) = (body.downcast_ref::<B>(), state.downcast_mut::<B::State>()) {
        b.teardown(s);
    }
}

fn teardown_fn<B: View>(_body: &B) -> fn(&dyn Any, &mut Box<dyn Any>) {
    teardown_erased::<B>
}

fn rebuild_body<B: View>(
    new: B,
    body: &mut Box<dyn Any>,
    state: &mut Box<dyn Any>,
    cx: &mut BuildCx,
) {
    let (Some(prev), Some(s)) = (body.downcast_ref::<B>(), state.downcast_mut::<B::State>()) else {
        unreachable!("a component's body type never changes");
    };
    new.rebuild(prev, s, cx);
    *body = Box::new(new);
}

impl<C: Component> ComponentRecord for Record<C> {
    fn rerender(&mut self, id: ComponentId, cx: &mut BuildCx) {
        let start = cx.index;
        state::begin_render(id);
        let mut vcx = ViewCx::new(id);
        let body = self.props.body(&mut vcx);
        let mut child = BuildCx::new(cx.tree, cx.parent, cx.index, cx.depth + 1);
        rebuild_body(body, &mut self.body, &mut self.state, &mut child);
        cx.index = child.index;
        state::end_render();
        self.widget = cx.tree.children(cx.parent).get(start).copied();
    }

    fn teardown(&mut self) {
        (self.teardown)(&*self.body, &mut self.state);
    }

    fn widget(&self) -> Option<WidgetId> {
        self.widget
    }

    fn set_props(&mut self, props: &dyn Any) {
        if let Some(p) = props.downcast_ref::<C>() {
            self.props = p.clone();
        }
    }
}

impl<C: Component> View for C {
    type State = ComponentId;

    fn build(&self, cx: &mut BuildCx) -> ComponentId {
        let id = state::new_component(cx.depth, cx.tree.uid());
        let start = cx.index;
        state::begin_render(id);
        let mut vcx = ViewCx::new(id);
        let body = self.body(&mut vcx);
        let mut child = BuildCx::new(cx.tree, cx.parent, cx.index, cx.depth + 1);
        let body_state = View::build(&body, &mut child);
        cx.index = child.index;
        state::end_render();
        let widget = cx.tree.children(cx.parent).get(start).copied();
        let record = Record {
            props: self.clone(),
            teardown: teardown_fn(&body),
            body: Box::new(body),
            state: Box::new(body_state),
            widget,
        };
        state::set_record(id, Box::new(record));
        id
    }

    fn rebuild(&self, prev: &Self, id: &mut ComponentId, cx: &mut BuildCx) {
        let changed = self != prev;
        if (changed || state::is_dirty(*id))
            && let Some(mut record) = state::take_record(*id)
        {
            if changed {
                record.set_props(self);
            }
            record.rerender(*id, cx);
            state::set_record(*id, record);
            return;
        }
        cx.skip();
    }

    fn teardown(&self, id: &mut ComponentId) {
        if let Some(mut record) = state::take_record(*id) {
            record.teardown();
        }
        state::drop_component(*id);
    }
}

// ── Hosting ─────────────────────────────────────────────────────────────

/// Embed a declarative view in an imperative tree (`NSHostingView`): adds a
/// container under `parent` and builds `root` into it. Returns the
/// container.
pub fn hosting<C: Component>(tree: &mut WidgetTree, parent: WidgetId, root: C) -> WidgetId {
    let host = tree.add_child(
        parent,
        Panel::new(taffy::Style {
            flex_direction: taffy::FlexDirection::Column,
            flex_grow: 1.0,
            ..Default::default()
        }),
    );
    let mut cx = BuildCx::new(tree, host, 0, 0);
    let _ = View::build(&root, &mut cx);
    host
}

/// A hosted view that can be taken down again (a settings page replaced
/// by another): its container and root component.
pub struct Hosted<C: Component> {
    pub host: WidgetId,
    root: C,
    id: ComponentId,
}

/// [`hosting`], keeping what's needed to remove it properly later.
pub fn host<C: Component>(tree: &mut WidgetTree, parent: WidgetId, root: C) -> Hosted<C> {
    let host = tree.add_child(
        parent,
        Panel::new(taffy::Style {
            flex_direction: taffy::FlexDirection::Column,
            flex_grow: 1.0,
            ..Default::default()
        }),
    );
    let mut cx = BuildCx::new(tree, host, 0, 0);
    let id = View::build(&root, &mut cx);
    Hosted { host, root, id }
}

impl<C: Component> Hosted<C> {
    /// Tear the view down (its components' state is dropped) and remove
    /// its widgets.
    pub fn remove(mut self, tree: &mut WidgetTree) {
        View::teardown(&self.root, &mut self.id);
        tree.remove(self.host);
    }
}

/// Re-render every component whose state changed, outermost first.
/// `KitWindow` calls this after each event; tests call it directly.
/// Returns how many bodies ran.
pub fn flush(tree: &mut WidgetTree) -> usize {
    if !has_dirty() {
        return 0;
    }
    let mut ran = 0;
    // State set while rendering (rare) is picked up by another pass.
    for _ in 0..8 {
        let dirty = state::take_dirty(tree.uid());
        if dirty.is_empty() {
            break;
        }
        for id in dirty {
            if !state::is_dirty(id) {
                continue; // an ancestor's re-render already did it
            }
            let Some(mut record) = state::take_record(id) else {
                continue;
            };
            let placed = record.widget().and_then(|w| {
                let parent = tree.parent(w)?;
                let index = tree.children(parent).iter().position(|&c| c == w)?;
                Some((parent, index))
            });
            if let Some((parent, index)) = placed {
                let mut cx = BuildCx::new(tree, parent, index, state::depth(id));
                record.rerender(id, &mut cx);
                ran += 1;
            }
            state::set_record(id, record);
        }
    }
    ran
}

#[cfg(test)]
mod tests;
