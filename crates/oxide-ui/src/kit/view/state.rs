//! `@State` for components, with observation: reading state while a body
//! runs subscribes that component; setting it marks subscribers dirty.
//!
//! The store is thread-local: views live on the UI thread, and a `State`
//! handle is a `Copy` key into it, so closures can capture it freely.

use std::any::Any;
use std::cell::RefCell;
use std::marker::PhantomData;

use super::ComponentRecord;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Key {
    index: u32,
    generation: u32,
}

/// A live component instance.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct ComponentId(Key);

struct Slot {
    generation: u32,
    value: Option<Box<dyn Any>>,
    /// Components whose last render read this slot.
    readers: Vec<ComponentId>,
}

struct Comp {
    generation: u32,
    live: bool,
    record: Option<Box<dyn ComponentRecord>>,
    depth: u32,
    /// State slots created by `cx.state`, in call order.
    hooks: Vec<Key>,
    /// Slots read during the last render (to unsubscribe before the next).
    reads: Vec<Key>,
    dirty: bool,
    /// The tree it was built in ([`WidgetTree::uid`]): only that tree's
    /// flush renders it again (a secondary window's views; D-324).
    tree: u64,
}

#[derive(Default)]
struct Store {
    slots: Vec<Slot>,
    free_slots: Vec<u32>,
    comps: Vec<Comp>,
    free_comps: Vec<u32>,
    /// Components currently rendering (innermost last).
    rendering: Vec<ComponentId>,
    dirty: Vec<ComponentId>,
}

thread_local! {
    static STORE: RefCell<Store> = RefCell::new(Store::default());
}

impl Store {
    fn comp(&mut self, id: ComponentId) -> Option<&mut Comp> {
        self.comps
            .get_mut(id.0.index as usize)
            .filter(|c| c.live && c.generation == id.0.generation)
    }

    fn slot(&mut self, key: Key) -> Option<&mut Slot> {
        self.slots
            .get_mut(key.index as usize)
            .filter(|s| s.value.is_some() && s.generation == key.generation)
    }

    fn mark_dirty(&mut self, id: ComponentId) {
        if let Some(c) = self.comp(id)
            && !c.dirty
        {
            c.dirty = true;
            self.dirty.push(id);
        }
    }

    fn new_slot(&mut self, value: Box<dyn Any>) -> Key {
        let index = self.free_slots.pop().unwrap_or_else(|| {
            self.slots.push(Slot {
                generation: 0,
                value: None,
                readers: Vec::new(),
            });
            self.slots.len() as u32 - 1
        });
        let slot = &mut self.slots[index as usize];
        slot.generation = slot.generation.wrapping_add(1);
        slot.value = Some(value);
        slot.readers.clear();
        Key {
            index,
            generation: slot.generation,
        }
    }
}

pub(super) fn new_component(depth: u32, tree: u64) -> ComponentId {
    STORE.with_borrow_mut(|s| {
        let index = s.free_comps.pop().unwrap_or_else(|| {
            s.comps.push(Comp {
                generation: 0,
                live: false,
                record: None,
                depth: 0,
                hooks: Vec::new(),
                reads: Vec::new(),
                dirty: false,
                tree: 0,
            });
            s.comps.len() as u32 - 1
        });
        let c = &mut s.comps[index as usize];
        c.generation = c.generation.wrapping_add(1);
        c.live = true;
        c.depth = depth;
        c.tree = tree;
        c.dirty = false;
        c.hooks.clear();
        c.reads.clear();
        ComponentId(Key {
            index,
            generation: c.generation,
        })
    })
}

pub(super) fn drop_component(id: ComponentId) {
    STORE.with_borrow_mut(|s| {
        let Some(c) = s.comp(id) else { return };
        c.live = false;
        c.record = None;
        let hooks = std::mem::take(&mut c.hooks);
        let reads = std::mem::take(&mut c.reads);
        for k in reads {
            if let Some(slot) = s.slot(k) {
                slot.readers.retain(|&r| r != id);
            }
        }
        for k in hooks {
            if let Some(slot) = s.slot(k) {
                slot.value = None;
                slot.readers.clear();
                s.free_slots.push(k.index);
            }
        }
        s.free_comps.push(id.0.index);
    });
}

/// Start rendering `id`: forget what it read last time, and record reads
/// from now on.
pub(super) fn begin_render(id: ComponentId) {
    STORE.with_borrow_mut(|s| {
        let Some(c) = s.comp(id) else { return };
        c.dirty = false;
        let reads = std::mem::take(&mut c.reads);
        for k in reads {
            if let Some(slot) = s.slot(k) {
                slot.readers.retain(|&r| r != id);
            }
        }
        s.rendering.push(id);
    });
}

pub(super) fn end_render() {
    STORE.with_borrow_mut(|s| {
        s.rendering.pop();
    });
}

pub(super) fn set_record(id: ComponentId, record: Box<dyn ComponentRecord>) {
    STORE.with_borrow_mut(|s| {
        if let Some(c) = s.comp(id) {
            c.record = Some(record);
        }
    });
}

pub(super) fn take_record(id: ComponentId) -> Option<Box<dyn ComponentRecord>> {
    STORE.with_borrow_mut(|s| s.comp(id)?.record.take())
}

pub(super) fn is_dirty(id: ComponentId) -> bool {
    STORE.with_borrow_mut(|s| s.comp(id).is_some_and(|c| c.dirty))
}

pub(super) fn depth(id: ComponentId) -> u32 {
    STORE.with_borrow_mut(|s| s.comp(id).map_or(0, |c| c.depth))
}

/// Tree `tree`'s dirty components, outermost first; other trees' stay
/// dirty for theirs (D-324).
pub(super) fn take_dirty(tree: u64) -> Vec<ComponentId> {
    STORE.with_borrow_mut(|s| {
        let all = std::mem::take(&mut s.dirty);
        let (mut mine, others): (Vec<_>, Vec<_>) = all
            .into_iter()
            .partition(|&id| s.comp(id).is_none_or(|c| c.tree == tree));
        s.dirty = others;
        mine.sort_by_key(|&id| s.comp(id).map_or(u32::MAX, |c| c.depth));
        mine
    })
}

/// Whether any component is waiting to re-render.
pub fn has_dirty() -> bool {
    STORE.with_borrow(|s| !s.dirty.is_empty())
}

/// A component's state (SwiftUI's `@State`), also usable as a binding
/// (`toggle("Wrap", wrap)`). `Copy`: capture it in closures.
pub struct State<T> {
    key: Key,
    _t: PhantomData<fn() -> T>,
}

impl<T> Clone for State<T> {
    fn clone(&self) -> Self {
        *self
    }
}

impl<T> Copy for State<T> {}

impl<T> PartialEq for State<T> {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}

impl<T> std::fmt::Debug for State<T> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "State({}v{})", self.key.index, self.key.generation)
    }
}

impl<T: Clone + PartialEq + 'static> State<T> {
    /// The current value. While a body runs (or its views are built), this
    /// subscribes the component to changes.
    pub fn get(&self) -> T {
        self.with(T::clone)
    }

    pub fn with<R>(&self, f: impl FnOnce(&T) -> R) -> R {
        STORE.with_borrow_mut(|s| {
            let reader = s.rendering.last().copied();
            let key = self.key;
            let slot = s
                .slot(key)
                .expect("State used after its component was removed");
            if let Some(r) = reader
                && !slot.readers.contains(&r)
            {
                slot.readers.push(r);
                if let Some(c) = s.comp(r) {
                    c.reads.push(key);
                }
            }
            let slot = s.slot(key).unwrap();
            f(slot
                .value
                .as_ref()
                .unwrap()
                .downcast_ref::<T>()
                .expect("State type"))
        })
    }

    /// Replace the value; components that read it re-render at the next
    /// `flush` (after the current event). Setting an equal value does
    /// nothing. A stale handle (component gone) is ignored.
    pub fn set(&self, value: T) {
        STORE.with_borrow_mut(|s| {
            let Some(slot) = s.slot(self.key) else { return };
            let Some(v) = slot.value.as_mut().and_then(|v| v.downcast_mut::<T>()) else {
                return;
            };
            if *v == value {
                return;
            }
            *v = value;
            let readers = slot.readers.clone();
            for r in readers {
                s.mark_dirty(r);
            }
        });
    }

    pub fn update(&self, f: impl FnOnce(&mut T)) {
        let mut v = STORE.with_borrow_mut(|s| {
            s.slot(self.key)
                .and_then(|slot| slot.value.as_ref()?.downcast_ref::<T>().cloned())
        });
        if let Some(v) = v.as_mut() {
            f(v);
        }
        if let Some(v) = v {
            self.set(v);
        }
    }
}

/// Passed to `Component::body`: the component's identity and its state
/// hooks.
pub struct ViewCx {
    id: ComponentId,
    hook: usize,
}

impl ViewCx {
    pub(super) fn new(id: ComponentId) -> Self {
        Self { id, hook: 0 }
    }

    /// This component's `n`th piece of state, created by `init` on the
    /// first render. Call unconditionally, in the same order every time.
    pub fn state<T: Clone + PartialEq + 'static>(&mut self, init: impl FnOnce() -> T) -> State<T> {
        let n = self.hook;
        self.hook += 1;
        let existing =
            STORE.with_borrow_mut(|s| s.comp(self.id).and_then(|c| c.hooks.get(n).copied()));
        let key = match existing {
            Some(k) => k,
            None => {
                let value = init();
                STORE.with_borrow_mut(|s| {
                    let k = s.new_slot(Box::new(value));
                    if let Some(c) = s.comp(self.id) {
                        debug_assert_eq!(
                            c.hooks.len(),
                            n,
                            "state hooks must run in the same order"
                        );
                        c.hooks.push(k);
                    }
                    k
                })
            }
        };
        State {
            key,
            _t: PhantomData,
        }
    }
}
