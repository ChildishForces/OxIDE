//! Notifications as they arrive (D-1085): each the Notifications window
//! keeps (D-326) also shown as a toast at the bottom right of the main
//! area, by the kit's [`Toaster`] (D-1086: how they stack, move and go is
//! the kit's). Their links are queued as the window's are. None show
//! while that window is open, where they're listed anyway; those up go.

use std::cell::RefCell;
use std::rc::Rc;

use oxide_render::Rect;
use oxide_ui::kit::WidgetTree;
use oxide_ui::kit::widgets::{Toast, ToastLevel, Toaster};

use crate::notifications::{Level, Notification, Store};

/// How many shown toasts' keys are kept, for their links (more than can
/// be showing).
const KEYS: usize = 64;

/// The workbench's side: which notifications it has shown, and the
/// toaster showing them.
pub struct Toasts {
    toaster: Toaster,
    store: Rc<RefCell<Store>>,
    /// The newest notification seen (shown or not).
    seen: u64,
    /// The keys of those shown, by id: a link clicked is queued by key.
    keys: Vec<(u64, String)>,
    /// Off in tests and screenshots, unless asked for.
    enabled: bool,
}

impl Toasts {
    pub fn new(store: Rc<RefCell<Store>>) -> Self {
        let screenshot = std::env::var_os("OXIDE_SNAPSHOT_WAIT").is_some()
            && std::env::var_os("OXIDE_SNAPSHOT_TOASTS").is_none();
        Self {
            toaster: Toaster::new(),
            store,
            seen: 0,
            keys: Vec::new(),
            enabled: !cfg!(test) && !screenshot,
        }
    }

    #[cfg(test)]
    pub fn enable(&mut self) {
        self.enabled = true;
    }

    /// Each frame: notifications new since the last frame shown (none
    /// while the Notifications window is `listed`) at `area`'s bottom
    /// right, and their links clicked queued.
    pub fn run(&mut self, tree: &mut WidgetTree, area: Rect, listed: bool) {
        let fresh: Vec<Notification> = {
            let store = self.store.borrow();
            let fresh = store
                .items
                .iter()
                .take_while(|n| n.id > self.seen)
                .cloned()
                .collect();
            if let Some(n) = store.items.first() {
                self.seen = self.seen.max(n.id);
            }
            fresh
        };
        if !self.enabled {
            return;
        }
        for (id, link) in self.toaster.take_clicked() {
            if let Some((_, key)) = self.keys.iter().find(|(i, _)| *i == id) {
                self.store.borrow_mut().clicked.push((key.clone(), link));
            }
        }
        if listed {
            self.toaster.dismiss_all();
        } else {
            // Oldest first.
            for n in fresh.into_iter().rev() {
                self.keys.push((n.id, n.key.clone()));
                self.toaster.push(toast(n));
            }
            let over = self.keys.len().saturating_sub(KEYS);
            self.keys.drain(..over);
        }
        self.toaster.run(tree, area);
    }

    #[cfg(test)]
    fn toaster(&self) -> &Toaster {
        &self.toaster
    }
}

fn toast(n: Notification) -> Toast {
    let level = match n.level {
        Level::Info => ToastLevel::Info,
        Level::Warning => ToastLevel::Warning,
        Level::Error => ToastLevel::Error,
    };
    Toast {
        id: n.id,
        level,
        title: n.title,
        body: n.body,
        actions: n.actions,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_workbench_shows_each_notification_once() {
        let store: Rc<RefCell<Store>> = Rc::default();
        let mut t = Toasts::new(store.clone());
        store.borrow_mut().notify(Level::Info, "before", "", 0);
        let mut tree = WidgetTree::new();
        let area = Rect::new(0.0, 0.0, 1000.0, 700.0);
        // Off (tests): seen, not shown.
        t.run(&mut tree, area, false);
        assert!(t.toaster().overlay().is_none());
        t.enable();
        store.borrow_mut().notify(Level::Info, "Pushed", "", 0);
        t.run(&mut tree, area, false);
        let o = t.toaster().overlay().expect("shown");
        assert_eq!(t.toaster().pending(), 1, "only the new one");
        // While the Notifications window shows: none.
        store.borrow_mut().notify(Level::Info, "Fetched", "", 0);
        t.run(&mut tree, area, true);
        assert_eq!(t.toaster().pending(), 1);
        assert!(tree.is_overlay(o));
    }
}
