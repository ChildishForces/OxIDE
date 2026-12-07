//! The application menu bar, built from actions (ADR 0002, D-057).
//!
//! A [`MenuBar`] is a portable description: menus of [`Action`]s,
//! separators and a few standard system items. Titles come from the
//! [`ActionRegistry`] and shortcuts from the [`Keymap`], so a menu item, its
//! key equivalent and Find Action always agree. Choosing an item sends its
//! action along the responder chain, exactly like pressing its keys, and
//! items are enabled from `validate_action` (AppKit's `validateMenuItem:`).
//!
//! The native menu is [muda]: `NSMenu` on macOS, a window menu on Windows.
//! Linux (GTK, and KDE's global menu) comes with the Linux port; until then
//! there's no menu there and shortcuts still work through the keymap.

use super::{Action, ActionRegistry, Keymap, Keystroke, actions};

/// Standard items the OS implements itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SystemItem {
    About,
    Services,
    Hide,
    HideOthers,
    ShowAll,
    Quit,
    Minimize,
    Zoom,
    Fullscreen,
    BringAllToFront,
}

#[derive(Clone, Debug, PartialEq)]
pub enum MenuItem {
    Action(Action),
    Separator,
    Submenu(Menu),
    System(SystemItem),
}

/// What a menu is for, so the OS can treat it specially (macOS puts the
/// window list in the Window menu and a search field in Help).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum MenuRole {
    #[default]
    Normal,
    /// The application menu (macOS: the first menu, named after the app).
    App,
    Window,
    Help,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Menu {
    pub title: String,
    pub role: MenuRole,
    pub items: Vec<MenuItem>,
}

impl Menu {
    pub fn new(title: impl Into<String>, items: Vec<MenuItem>) -> Self {
        Self {
            title: title.into(),
            role: MenuRole::Normal,
            items,
        }
    }

    pub fn with_role(mut self, role: MenuRole) -> Self {
        self.role = role;
        self
    }

    fn collect_actions<'a>(&'a self, out: &mut Vec<&'a Action>) {
        for item in &self.items {
            match item {
                MenuItem::Action(a) => out.push(a),
                MenuItem::Submenu(m) => m.collect_actions(out),
                _ => {}
            }
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct MenuBar {
    pub menus: Vec<Menu>,
}

impl MenuBar {
    /// IntelliJ's main menu, for the actions implemented so far.
    pub fn standard(app_name: &str) -> Self {
        use MenuItem::{Action as A, Separator as Sep, System as Sys};
        use actions::*;
        Self {
            menus: vec![
                Menu::new(
                    app_name,
                    vec![
                        Sys(SystemItem::About),
                        Sep,
                        Sys(SystemItem::Services),
                        Sep,
                        Sys(SystemItem::Hide),
                        Sys(SystemItem::HideOthers),
                        Sys(SystemItem::ShowAll),
                        Sep,
                        // Our own, so a window can ask first (S19).
                        A(QUIT),
                    ],
                )
                .with_role(MenuRole::App),
                Menu::new("File", vec![A(SAVE_ALL)]),
                Menu::new(
                    "Edit",
                    vec![
                        A(UNDO),
                        A(REDO),
                        Sep,
                        A(CUT),
                        A(COPY),
                        A(PASTE),
                        MenuItem::Submenu(Menu::new(
                            "Paste Special",
                            vec![A(PASTE_FROM_HISTORY), A(PASTE_PLAIN)],
                        )),
                        Sep,
                        A(SELECT_ALL),
                        A(EXTEND_SELECTION),
                        A(SHRINK_SELECTION),
                        Sep,
                        MenuItem::Submenu(Menu::new(
                            "Multiple Carets",
                            vec![
                                A(ADD_NEXT_OCCURRENCE),
                                A(UNSELECT_OCCURRENCE),
                                A(SELECT_ALL_OCCURRENCES),
                                Sep,
                                A(CARETS_TO_LINE_ENDS),
                                A(CLONE_CARET_ABOVE),
                                A(CLONE_CARET_BELOW),
                                Sep,
                                A(COLUMN_MODE),
                            ],
                        )),
                        Sep,
                        A(DUPLICATE_LINE),
                        A(DELETE_LINE),
                        A(JOIN_LINES),
                        A(FILL_PARAGRAPH),
                        A(TOGGLE_CASE),
                        A(SORT_LINES),
                        A(REVERSE_LINES),
                        A(TRANSPOSE),
                        A(START_NEW_LINE_BEFORE),
                        Sep,
                        A(FIND),
                        A(REPLACE),
                        A(FIND_NEXT),
                        A(FIND_PREVIOUS),
                        A(FIND_WORD_AT_CARET),
                        A(FIND_IN_FILES),
                        A(REPLACE_IN_FILES),
                        Sep,
                        A(FIND_USAGES),
                        A(SHOW_USAGES),
                    ],
                ),
                Menu::new(
                    "View",
                    vec![
                        MenuItem::Submenu(Menu::new("Tool Windows", vec![A(PROJECT_TOOL_WINDOW)])),
                        Sep,
                        A(RECENT_FILES),
                        A(RECENT_LOCATIONS),
                        Sep,
                        A(QUICK_DOCUMENTATION),
                        A(QUICK_DEFINITION),
                        A(TYPE_INFO),
                        A(PARAMETER_INFO),
                        A(ERROR_DESCRIPTION),
                        Sep,
                        A(TOGGLE_RENDERED_DOC),
                        A(TOGGLE_ALL_RENDERED_DOCS),
                        Sep,
                        A(TOGGLE_SOFT_WRAP),
                        Sep,
                        A(INCREASE_FONT_SIZE),
                        A(DECREASE_FONT_SIZE),
                        A(RESET_FONT_SIZE),
                        Sep,
                        MenuItem::Submenu(Menu::new(
                            "Zoom IDE",
                            vec![A(ZOOM_IDE_IN), A(ZOOM_IDE_OUT), A(ZOOM_IDE_RESET)],
                        )),
                        Sep,
                        A(EXPAND_ALL),
                        A(COLLAPSE_ALL),
                        Sep,
                        Sys(SystemItem::Fullscreen),
                        Sep,
                        A(FLASH_REPAINTS),
                    ],
                ),
                Menu::new(
                    "Navigate",
                    vec![
                        A(NAVIGATE_BACK),
                        A(NAVIGATE_FORWARD),
                        A(LAST_EDIT_LOCATION),
                        A(NEXT_EDIT_LOCATION),
                        Sep,
                        A(GOTO_CLASS),
                        A(GOTO_FILE),
                        A(GOTO_SYMBOL),
                        A(FILE_STRUCTURE),
                        A(CALL_HIERARCHY),
                        Sep,
                        A(GOTO_DECLARATION),
                        A(GOTO_IMPLEMENTATION),
                        A(GOTO_TYPE_DECLARATION),
                        A(GOTO_SUPER_METHOD),
                        Sep,
                        A(NEXT_ERROR),
                        A(PREVIOUS_ERROR),
                        A(NEXT_CHANGE),
                        A(PREVIOUS_CHANGE),
                        Sep,
                        A(METHOD_DOWN),
                        A(METHOD_UP),
                        A(MATCH_BRACE),
                        A(CODE_BLOCK_START),
                        A(CODE_BLOCK_END),
                        Sep,
                        MenuItem::Submenu(Menu::new(
                            "Bookmarks",
                            vec![
                                A(TOGGLE_BOOKMARK),
                                A(TOGGLE_BOOKMARK_MNEMONIC),
                                A(EDIT_BOOKMARK),
                                A(BOOKMARK_OPEN_TABS),
                                Sep,
                                A(NEXT_BOOKMARK),
                                A(PREVIOUS_BOOKMARK),
                                A(SHOW_BOOKMARKS),
                            ],
                        )),
                        Sep,
                        A(SEARCH_EVERYWHERE),
                    ],
                ),
                Menu::new(
                    "Code",
                    vec![
                        A(SHOW_INTENTION_ACTIONS),
                        A(GENERATE),
                        Sep,
                        A(SURROUND_WITH),
                        A(UNWRAP),
                        Sep,
                        A(INSERT_LIVE_TEMPLATE),
                        A(SURROUND_WITH_LIVE_TEMPLATE),
                        Sep,
                        A(CODE_COMPLETION),
                        A(COMPLETE_STATEMENT),
                        Sep,
                        MenuItem::Submenu(Menu::new(
                            "Folding",
                            vec![
                                A(EXPAND_REGION),
                                A(COLLAPSE_REGION),
                                Sep,
                                A(EXPAND_RECURSIVELY),
                                A(COLLAPSE_RECURSIVELY),
                                Sep,
                                A(EXPAND_ALL_REGIONS),
                                A(COLLAPSE_ALL_REGIONS),
                                Sep,
                                MenuItem::Submenu(Menu::new(
                                    "Expand to Level",
                                    EXPAND_TO_LEVEL.iter().map(|a| A(a.clone())).collect(),
                                )),
                                MenuItem::Submenu(Menu::new(
                                    "Expand All to Level",
                                    EXPAND_ALL_TO_LEVEL.iter().map(|a| A(a.clone())).collect(),
                                )),
                                Sep,
                                A(EXPAND_DOC_COMMENTS),
                                A(COLLAPSE_DOC_COMMENTS),
                                Sep,
                                A(COLLAPSE_SELECTION),
                                A(GOTO_CUSTOM_REGION),
                            ],
                        )),
                        Sep,
                        A(REFORMAT_CODE),
                        A(REFORMAT_FILE),
                        A(AUTO_INDENT_LINES),
                        A(OPTIMIZE_IMPORTS),
                        Sep,
                        A(INSPECT_CODE),
                        A(CODE_CLEANUP),
                        A(SILENT_CLEANUP),
                        A(RUN_INSPECTION),
                        A(VIEW_OFFLINE_INSPECTIONS),
                        Sep,
                        A(COMMENT_LINE),
                        A(COMMENT_BLOCK),
                        Sep,
                        A(MOVE_STATEMENT_DOWN),
                        A(MOVE_STATEMENT_UP),
                        A(MOVE_LINE_DOWN),
                        A(MOVE_LINE_UP),
                        A(MOVE_ELEMENT_LEFT),
                        A(MOVE_ELEMENT_RIGHT),
                    ],
                ),
                Menu::new(
                    "Refactor",
                    vec![
                        A(REFACTOR_THIS),
                        Sep,
                        A(RENAME),
                        A(CHANGE_SIGNATURE),
                        A(MOVE),
                        Sep,
                        MenuItem::Submenu(Menu::new(
                            "Extract/Introduce",
                            vec![
                                A(EXTRACT_VARIABLE),
                                A(EXTRACT_CONSTANT),
                                A(INTRODUCE_PARAMETER),
                                A(EXTRACT_METHOD),
                            ],
                        )),
                        A(INLINE),
                    ],
                ),
                Menu::new(
                    "Window",
                    vec![
                        Sys(SystemItem::Minimize),
                        A(WINDOW_ZOOM),
                        Sep,
                        A(SPLIT_RIGHT),
                        A(SPLIT_DOWN),
                        A(UNSPLIT),
                        A(NEXT_SPLITTER),
                        Sep,
                        MenuItem::Submenu(Menu::new(
                            "Editor Tabs",
                            vec![A(REOPEN_CLOSED_TAB), A(PIN_TAB)],
                        )),
                        Sep,
                        A(SHOW_BACKGROUND_TASKS),
                        A(SHOW_LANGUAGE_SERVICES),
                        A(RESTART_LANGUAGE_SERVERS),
                        Sep,
                        Sys(SystemItem::BringAllToFront),
                    ],
                )
                .with_role(MenuRole::Window),
                Menu::new("Help", vec![A(FIND_ACTION)]).with_role(MenuRole::Help),
            ],
        }
    }

    /// Every action in the bar, in menu order.
    pub fn actions(&self) -> Vec<&Action> {
        let mut out = Vec::new();
        for m in &self.menus {
            m.collect_actions(&mut out);
        }
        out
    }
}

/// The shortcut a menu item shows and answers to: the action's first
/// keystroke that has Cmd or Ctrl. Plain keys (arrows, Backspace, Escape)
/// are never key equivalents: the menu would take them before the editor
/// and the input method see them. Nor is one that starts a two-stroke
/// shortcut: the window waits for its second stroke.
pub fn menu_keystroke(keymap: &Keymap, action: &Action) -> Option<Keystroke> {
    keymap
        .keystrokes_for(action)
        .into_iter()
        .find(|k| (k.cmd || k.ctrl) && !keymap.starts_chord(k))
}

/// What a menu item chosen by its key equivalent runs (D-851), in order:
/// the actions its keystroke is bound to ahead of the item's own (keys a
/// context takes first, `Keymap::bind_first`: ⌘K clears a terminal
/// session before it's Commit), then its own. The first that's handled
/// wins, as for keys the window gets. On macOS the menu bar takes a key
/// equivalent before the window sees the key, so this is how those keys
/// keep their order.
pub fn key_equivalent_actions(keymap: &Keymap, action: &Action) -> Vec<Action> {
    let mut out: Vec<Action> = menu_keystroke(keymap, action)
        .map(|k| {
            keymap
                .lookup(&k)
                .iter()
                .take_while(|a| *a != action)
                .cloned()
                .collect()
        })
        .unwrap_or_default();
    out.push(action.clone());
    out
}

/// A menu item's title: the registry's, or the action name as a fallback.
pub fn menu_title(registry: &ActionRegistry, action: &Action) -> String {
    registry
        .title(action)
        .map_or_else(|| action.to_string(), str::to_string)
}

#[cfg(any(target_os = "macos", target_os = "windows"))]
pub(crate) use native::NativeMenu;

#[cfg(any(target_os = "macos", target_os = "windows"))]
mod native {
    use muda::accelerator::{Key, KeyAccelerator, Modifiers, NamedKey};
    use muda::{IsMenuItem, PredefinedMenuItem, Submenu};

    use super::*;

    /// The installed native menu and the item for each action, so enabled
    /// states can be updated.
    pub(crate) struct NativeMenu {
        _menu: muda::Menu,
        items: Vec<(Action, muda::MenuItem, bool)>,
        /// Its Window and Help menus, made the system's again when it's
        /// activated (ADR 0022: the Window menu lists the app's windows).
        _roles: Vec<(MenuRole, Submenu)>,
        /// The Window menu's items when last tidied (D-1073): tidied again
        /// only when macOS has added some.
        #[cfg(target_os = "macos")]
        tidied: std::cell::Cell<isize>,
    }

    fn accelerator(k: &Keystroke) -> Option<KeyAccelerator> {
        let mut mods = Modifiers::empty();
        for (on, m) in [
            (k.cmd, Modifiers::META),
            (k.ctrl, Modifiers::CONTROL),
            (k.alt, Modifiers::ALT),
            (k.shift, Modifiers::SHIFT),
        ] {
            if on {
                mods |= m;
            }
        }
        let key = match k.key.as_str() {
            "up" => Key::Named(NamedKey::ArrowUp),
            "down" => Key::Named(NamedKey::ArrowDown),
            "left" => Key::Named(NamedKey::ArrowLeft),
            "right" => Key::Named(NamedKey::ArrowRight),
            "home" => Key::Named(NamedKey::Home),
            "end" => Key::Named(NamedKey::End),
            "pageup" => Key::Named(NamedKey::PageUp),
            "pagedown" => Key::Named(NamedKey::PageDown),
            "backspace" => Key::Named(NamedKey::Backspace),
            "delete" => Key::Named(NamedKey::Delete),
            "enter" => Key::Named(NamedKey::Enter),
            "tab" => Key::Named(NamedKey::Tab),
            "escape" => Key::Named(NamedKey::Escape),
            "space" => Key::Character(" ".into()),
            "f1" => Key::Named(NamedKey::F1),
            "f2" => Key::Named(NamedKey::F2),
            "f3" => Key::Named(NamedKey::F3),
            "f4" => Key::Named(NamedKey::F4),
            "f5" => Key::Named(NamedKey::F5),
            "f6" => Key::Named(NamedKey::F6),
            c if c.chars().count() == 1 => Key::Character(c.into()),
            _ => return None,
        };
        Some(KeyAccelerator::new(mods, key))
    }

    /// `menu` without an item that repeats one above it, or separators
    /// together or at either end (D-1073); window entries
    /// (`makeKeyAndOrderFront:`) are kept, as two windows can share a
    /// title.
    #[cfg(target_os = "macos")]
    fn tidy(menu: &objc2_app_kit::NSMenu) {
        let window_entry = objc2::sel!(makeKeyAndOrderFront:);
        let items: Vec<Row> = (0..menu.numberOfItems())
            .filter_map(|i| menu.itemAtIndex(i))
            .map(|item| {
                if item.isSeparatorItem() {
                    return Row::Separator;
                }
                let action = item.action();
                Row::Item {
                    title: item.title().to_string(),
                    action: action.map(|a| a.name().to_string_lossy().into_owned()),
                    submenu: item.hasSubmenu(),
                    window: action == Some(window_entry),
                }
            })
            .collect();
        // From the end, so the indexes still hold.
        for i in repeats(&items).into_iter().rev() {
            menu.removeItemAtIndex(i as isize);
        }
    }

    /// A menu's item, as `repeats` sees it.
    #[derive(Clone, Debug, PartialEq)]
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(super) enum Row {
        Separator,
        Item {
            title: String,
            action: Option<String>,
            submenu: bool,
            /// One of the open windows' entries.
            window: bool,
        },
    }

    /// The rows to remove, in order: an item the same as one above it
    /// (but a window's entry), a separator after another or at either end.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    pub(super) fn repeats(rows: &[Row]) -> Vec<usize> {
        let mut gone = Vec::new();
        let mut seen: Vec<&Row> = Vec::new();
        let mut after_separator = true;
        let mut last_kept_separator = None;
        for (i, row) in rows.iter().enumerate() {
            match row {
                Row::Separator if after_separator => gone.push(i),
                Row::Separator => {
                    after_separator = true;
                    last_kept_separator = Some(i);
                }
                Row::Item { window, .. } => {
                    if !*window && seen.contains(&row) {
                        gone.push(i);
                    } else {
                        seen.push(row);
                        after_separator = false;
                    }
                }
            }
        }
        // A separator left last.
        if after_separator && let Some(i) = last_kept_separator {
            gone.push(i);
            gone.sort_unstable();
        }
        gone
    }

    fn system(item: SystemItem) -> PredefinedMenuItem {
        match item {
            SystemItem::About => PredefinedMenuItem::about(None, None),
            SystemItem::Services => PredefinedMenuItem::services(None),
            SystemItem::Hide => PredefinedMenuItem::hide(None),
            SystemItem::HideOthers => PredefinedMenuItem::hide_others(None),
            SystemItem::ShowAll => PredefinedMenuItem::show_all(None),
            SystemItem::Quit => PredefinedMenuItem::quit(None),
            SystemItem::Minimize => PredefinedMenuItem::minimize(None),
            SystemItem::Zoom => PredefinedMenuItem::maximize(None),
            SystemItem::Fullscreen => PredefinedMenuItem::fullscreen(None),
            SystemItem::BringAllToFront => PredefinedMenuItem::bring_all_to_front(None),
        }
    }

    fn build(
        menu: &Menu,
        keymap: &Keymap,
        registry: &ActionRegistry,
        items: &mut Vec<(Action, muda::MenuItem, bool)>,
        roles: &mut Vec<(MenuRole, Submenu)>,
    ) -> Submenu {
        let sub = Submenu::new(crate::i18n::tr(&menu.title), true);
        for item in &menu.items {
            let appended = match item {
                MenuItem::Action(a) => {
                    // The id is the action name; the event handler maps back.
                    let mi =
                        muda::MenuItem::with_id(a.as_str(), menu_title(registry, a), true, None);
                    if let Some(acc) = menu_keystroke(keymap, a).as_ref().and_then(accelerator) {
                        let _ = mi.set_key_accelerator(Some(acc));
                    }
                    let r = sub.append(&mi);
                    items.push((a.clone(), mi, true));
                    r
                }
                MenuItem::Separator => sub.append(&PredefinedMenuItem::separator()),
                MenuItem::Submenu(m) => {
                    sub.append(&build(m, keymap, registry, items, roles) as &dyn IsMenuItem)
                }
                MenuItem::System(s) => sub.append(&system(*s)),
            };
            debug_assert!(appended.is_ok(), "menu append failed: {appended:?}");
        }
        // Made the system's Window and Help menus when the menu bar is the
        // app's (`activate`).
        if matches!(menu.role, MenuRole::Window | MenuRole::Help) {
            roles.push((menu.role, sub.clone()));
        }
        sub
    }

    impl NativeMenu {
        /// Build `bar` and, if `current` (its window has the keys), make
        /// it the app's menu bar; a window in the background builds its
        /// menu without taking the menu bar from the one in front
        /// (D-1072: every window's Recent Projects changes when one opens
        /// a project), and makes it the app's when it gets the keys
        /// (`activate`). `on_action` is called (on the UI thread, from
        /// AppKit's event dispatch) with the chosen item's action name.
        pub(crate) fn install(
            bar: &MenuBar,
            keymap: &Keymap,
            registry: &ActionRegistry,
            window: &winit::window::Window,
            current: bool,
            on_action: impl Fn(String) + Send + Sync + 'static,
        ) -> Self {
            let menu = muda::Menu::new();
            let mut items = Vec::new();
            let mut roles = Vec::new();
            for m in &bar.menus {
                #[cfg(not(target_os = "macos"))]
                if m.role == MenuRole::App {
                    continue; // macOS only; Windows puts About/Quit elsewhere
                }
                let _ = menu.append(&build(m, keymap, registry, &mut items, &mut roles));
            }
            muda::MenuEvent::set_event_handler(Some(move |e: muda::MenuEvent| on_action(e.id.0)));
            #[cfg(target_os = "macos")]
            let _ = window;
            #[cfg(target_os = "windows")]
            {
                use winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
                if let Ok(h) = window.window_handle()
                    && let RawWindowHandle::Win32(w) = h.as_raw()
                {
                    // SAFETY: the window outlives the menu (both live for the
                    // app's lifetime, owned by the host).
                    let _ = unsafe { menu.init_for_hwnd(w.hwnd.get()) };
                }
            }
            let installed = Self {
                _menu: menu,
                items,
                _roles: roles,
                #[cfg(target_os = "macos")]
                tidied: std::cell::Cell::new(-1),
            };
            if current {
                installed.activate();
            }
            installed
        }

        /// Make it the app's menu bar again: its window has the keys
        /// (ADR 0022: each top-level window has its own, validated by its
        /// view).
        pub(crate) fn activate(&self) {
            #[cfg(target_os = "macos")]
            {
                self._menu.init_for_nsapp();
                for (role, sub) in &self._roles {
                    match role {
                        MenuRole::Window => sub.set_as_windows_menu_for_nsapp(),
                        MenuRole::Help => sub.set_as_help_menu_for_nsapp(),
                        MenuRole::App | MenuRole::Normal => {}
                    }
                }
                self.tidy_window_menu();
            }
        }

        /// The Window menu without repeats (D-1073): macOS adds its own
        /// items (Fill, Center, Move & Resize, Full Screen Tile) to the
        /// menu each time it's made the app's Window menu, and a window's
        /// menu is made it again whenever the window gets the keys, so
        /// switching windows piled them up. An item like one above it (the
        /// same title, action and submenu) is removed, and separators
        /// left together or at the ends; the list of open windows macOS
        /// keeps at the bottom is left alone.
        #[cfg(target_os = "macos")]
        fn tidy_window_menu(&self) {
            use muda::ContextMenu;
            use objc2_app_kit::NSMenu;
            for (role, sub) in &self._roles {
                if *role != MenuRole::Window {
                    continue;
                }
                // SAFETY: muda's own `NSMenu` for the submenu, alive while
                // the submenu is (it's ours, held in `_roles`).
                let Some(menu) = (unsafe { (sub.ns_menu() as *const NSMenu).as_ref() }) else {
                    continue;
                };
                if menu.numberOfItems() != self.tidied.get() {
                    tidy(menu);
                    self.tidied.set(menu.numberOfItems());
                }
            }
        }

        /// Update enabled states; touches only items whose state changed.
        /// Returns how many changed.
        pub(crate) fn validate(&mut self, mut enabled: impl FnMut(&Action) -> bool) -> usize {
            // macOS may add its Window items when it next shows the menu,
            // not at once: looked at again here too (D-1073).
            #[cfg(target_os = "macos")]
            self.tidy_window_menu();
            let mut changed = 0;
            for (action, item, state) in &mut self.items {
                let now = enabled(action);
                if now != *state {
                    *state = now;
                    item.set_enabled(now);
                    changed += 1;
                }
            }
            changed
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        fn item(title: &str, action: &str) -> Row {
            Row::Item {
                title: title.into(),
                action: Some(action.into()),
                submenu: false,
                window: false,
            }
        }

        /// The Window menu after macOS added its items three times
        /// (D-1073): one set kept, the separators tidied, our items and
        /// two windows of the same title left.
        #[test]
        fn repeated_window_items_are_removed() {
            let tiling = || {
                vec![
                    item("Fill", "_zoomFill:"),
                    item("Center", "_zoomCenter:"),
                    Row::Separator,
                    Row::Item {
                        title: "Move & Resize".into(),
                        action: None,
                        submenu: true,
                        window: false,
                    },
                    Row::Separator,
                ]
            };
            let window = |t: &str| Row::Item {
                title: t.into(),
                action: Some("makeKeyAndOrderFront:".into()),
                submenu: false,
                window: true,
            };
            let mut rows = Vec::new();
            for _ in 0..3 {
                rows.extend(tiling());
            }
            rows.extend([
                item("Minimize", "performMiniaturize:"),
                item("Zoom", "performZoom:"),
                Row::Separator,
                window("oxide-site"),
                window("oxide-site"),
                Row::Separator,
            ]);
            let gone = repeats(&rows);
            let kept: Vec<&Row> = rows
                .iter()
                .enumerate()
                .filter(|(i, _)| !gone.contains(i))
                .map(|(_, r)| r)
                .collect();
            let mut want = tiling();
            want.extend([
                item("Minimize", "performMiniaturize:"),
                item("Zoom", "performZoom:"),
                Row::Separator,
                window("oxide-site"),
                window("oxide-site"),
            ]);
            assert_eq!(kept, want.iter().collect::<Vec<_>>());
            assert!(gone.windows(2).all(|w| w[0] < w[1]), "in order");
            // Nothing to do on a tidy menu.
            assert!(repeats(&want).is_empty());
        }

        #[test]
        fn keystrokes_become_logical_accelerators() {
            let k = Keystroke::parse("cmd+shift+z").unwrap();
            let a = accelerator(&k).unwrap();
            assert_eq!(
                a,
                KeyAccelerator::new(
                    Modifiers::META | Modifiers::SHIFT,
                    Key::Character("z".into())
                )
            );
            let k = Keystroke::parse("cmd+backspace").unwrap();
            assert_eq!(
                accelerator(&k).unwrap(),
                KeyAccelerator::new(Modifiers::META, Key::Named(NamedKey::Backspace))
            );
            assert_eq!(
                accelerator(&Keystroke::parse("cmd+=").unwrap()).unwrap(),
                KeyAccelerator::new(Modifiers::META, Key::Character("=".into()))
            );
        }
    }
}

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
pub(crate) struct NativeMenu;

#[cfg(not(any(target_os = "macos", target_os = "windows")))]
impl NativeMenu {
    pub(crate) fn install(
        _bar: &MenuBar,
        _keymap: &Keymap,
        _registry: &ActionRegistry,
        _window: &winit::window::Window,
        _current: bool,
        _on_action: impl Fn(String) + Send + Sync + 'static,
    ) -> Self {
        Self
    }

    pub(crate) fn validate(&mut self, _enabled: impl FnMut(&Action) -> bool) -> usize {
        0
    }

    pub(crate) fn activate(&self) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn standard_bar_titles_and_shortcuts_come_from_registry_and_keymap() {
        let bar = MenuBar::standard("OxIDE");
        let keymap = Keymap::default_macos();
        let registry = ActionRegistry::standard();
        let names: Vec<&str> = bar.menus.iter().map(|m| m.title.as_str()).collect();
        assert_eq!(
            names,
            [
                "OxIDE", "File", "Edit", "View", "Navigate", "Code", "Refactor", "Window", "Help"
            ]
        );
        for a in bar.actions() {
            assert!(registry.title(a).is_some(), "{a} has a title");
        }
        let shortcut = |a: &Action| menu_keystroke(&keymap, a).map(|k| k.display_mac());
        assert_eq!(shortcut(&actions::UNDO).as_deref(), Some("⌘Z"));
        assert_eq!(shortcut(&actions::REDO).as_deref(), Some("⇧⌘Z"));
        // ⌥ alone types characters on macOS, so ⌥↩ stays a keymap key,
        // not a menu key equivalent.
        assert_eq!(shortcut(&actions::SHOW_INTENTION_ACTIONS), None);
        assert!(
            keymap
                .keystrokes_for(&actions::SHOW_INTENTION_ACTIONS)
                .iter()
                .any(|k| k.display_mac() == "⌥↩")
        );
        assert_eq!(shortcut(&actions::DELETE_LINE).as_deref(), Some("⌘⌫"));
        assert_eq!(shortcut(&actions::FIND_ACTION).as_deref(), Some("⇧⌘A"));
        assert_eq!(shortcut(&actions::GOTO_FILE).as_deref(), Some("⇧⌘O"));
        assert_eq!(shortcut(&actions::GOTO_SYMBOL).as_deref(), Some("⌥⌘O"));
    }

    /// D-851: a menu item's key equivalent runs what its keys are bound
    /// to ahead of it first, then the item's own; a click only the item's.
    #[test]
    fn key_equivalents_keep_the_keymaps_order() {
        let mut keymap = Keymap::default_macos();
        let commit = Action::new("git.commit");
        let clear = Action::new("terminal.clear");
        keymap.bind("cmd+k", commit.clone());
        keymap.bind_first("cmd+k", clear.clone());
        assert_eq!(
            key_equivalent_actions(&keymap, &commit),
            [clear.clone(), commit.clone()]
        );
        // The first-bound action's own item: only itself.
        assert_eq!(key_equivalent_actions(&keymap, &clear), [clear]);
        // An action without a menu key: only itself.
        let none = Action::new("nothing.bound");
        assert_eq!(key_equivalent_actions(&keymap, &none), [none]);
    }

    #[test]
    fn plain_keys_are_never_key_equivalents() {
        let keymap = Keymap::default_macos();
        // Bound to Backspace / arrows / Escape only.
        for a in [actions::DELETE_BACKWARD, actions::MOVE_UP, actions::CANCEL] {
            assert_eq!(menu_keystroke(&keymap, &a), None, "{a}");
        }
        // cmd+left is used, not home.
        assert_eq!(
            menu_keystroke(&keymap, &actions::MOVE_TO_BEGINNING_OF_LINE),
            Keystroke::parse("cmd+left")
        );
    }
}
