use std::cell::RefCell;
use std::rc::Rc;

use super::*;
use crate::kit::widgets::Panel;
use crate::kit::{WidgetTree, actions};

type Seen = Rc<RefCell<Vec<Vec<String>>>>;

fn strings(v: &[&str]) -> Vec<String> {
    v.iter().map(|s| s.to_string()).collect()
}

fn open(items: &[&str], kind: ListItems) -> (WidgetTree, WidgetId, Seen) {
    let mut tree = WidgetTree::new();
    let root = tree.add(Panel::new(taffy::Style {
        flex_direction: taffy::FlexDirection::Column,
        size: taffy::Size {
            width: Dimension::percent(1.0),
            height: Dimension::percent(1.0),
        },
        ..Default::default()
    }));
    tree.set_root(root);
    let seen: Seen = Rc::default();
    let s = seen.clone();
    let id = tree.add_child(
        root,
        ListEditor::new(strings(items), kind)
            .labeled("Trusted locations")
            .on_change(move |v| s.borrow_mut().push(v.to_vec())),
    );
    tree.set_focus(Some(id));
    layout(&mut tree);
    (tree, id, seen)
}

fn layout(tree: &mut WidgetTree) {
    let mut text = oxide_render::TextSystem::new();
    tree.layout((600.0, 800.0), 1.0, &mut text);
}

fn list(tree: &mut WidgetTree, id: WidgetId) -> &mut ListEditor {
    tree.get_mut_quiet::<ListEditor>(id).unwrap()
}

fn items(tree: &mut WidgetTree, id: WidgetId) -> Vec<String> {
    list(tree, id).items().to_vec()
}

fn typed(tree: &mut WidgetTree, text: &str) {
    tree.key_event(&Event::Ime(winit::event::Ime::Commit(text.into())));
}

#[test]
fn arrows_select_and_delete_removes_the_selected_rows() {
    let (mut tree, id, seen) = open(&["a", "b", "c", "d"], ListItems::Text);
    tree.perform_action(&actions::MOVE_DOWN);
    assert_eq!(list(&mut tree, id).selected(), [0]);
    tree.perform_action(&actions::MOVE_DOWN);
    tree.perform_action(&actions::MOVE_DOWN_SEL);
    assert_eq!(list(&mut tree, id).selected(), [1, 2]);
    tree.perform_action(&actions::DELETE_BACKWARD);
    assert_eq!(items(&mut tree, id), ["a", "d"]);
    assert_eq!(seen.borrow().last().unwrap(), &strings(&["a", "d"]));
    // The row after them is selected; ⌦ removes it too.
    assert_eq!(list(&mut tree, id).selected(), [1]);
    tree.perform_action(&actions::DELETE_FORWARD);
    assert_eq!(items(&mut tree, id), ["a"]);
    assert_eq!(list(&mut tree, id).selected(), [0]);
    tree.perform_action(&actions::SELECT_ALL);
    tree.perform_action(&actions::DELETE_BACKWARD);
    assert!(items(&mut tree, id).is_empty());
    // Nothing selected: Delete isn't taken.
    assert!(!list(&mut tree, id).validate(&actions::DELETE_BACKWARD));
}

#[test]
fn adding_a_folder_asks_the_panel_and_keeps_rows_unique() {
    let (mut tree, id, seen) = open(&["/opt/x"], ListItems::Folders);
    let home = std::path::PathBuf::from(std::env::var("HOME").unwrap());
    crate::kit::answer_next_folder_choice(Some(home.join("dev")));
    tree.perform_action(&actions::GENERATE);
    // The answer comes with the next frame.
    assert_eq!(items(&mut tree, id), ["/opt/x"]);
    tree.update(0.0);
    layout(&mut tree);
    assert_eq!(items(&mut tree, id), ["/opt/x", "~/dev"]);
    assert_eq!(list(&mut tree, id).selected(), [1]);
    assert_eq!(seen.borrow().len(), 1);
    // The same folder again: selected, not added.
    tree.perform_action(&actions::MOVE_UP);
    crate::kit::answer_next_folder_choice(Some(home.join("dev")));
    tree.perform_action(&actions::GENERATE);
    tree.update(0.0);
    assert_eq!(items(&mut tree, id), ["/opt/x", "~/dev"]);
    assert_eq!(list(&mut tree, id).selected(), [1]);
    assert_eq!(seen.borrow().len(), 1);
    // Cancelled: nothing.
    tree.perform_action(&actions::GENERATE);
    tree.update(0.0);
    assert_eq!(items(&mut tree, id), ["/opt/x", "~/dev"]);
}

#[test]
fn rows_are_edited_in_place() {
    let (mut tree, id, seen) = open(&["~/dev", "/opt/x"], ListItems::Folders);
    tree.perform_action(&actions::MOVE_DOWN);
    tree.perform_action(&actions::INSERT_NEWLINE);
    assert!(list(&mut tree, id).is_editing());
    assert_eq!(tree.overlays().len(), 1);
    // Everything selected: typing replaces it.
    typed(&mut tree, "~/work");
    tree.perform_action(&actions::INSERT_NEWLINE);
    tree.update(0.0);
    assert!(tree.overlays().is_empty());
    assert_eq!(items(&mut tree, id), ["~/work", "/opt/x"]);
    assert_eq!(tree.focused(), Some(id), "focus back on the list");
    assert_eq!(seen.borrow().len(), 1);
    // Emptied: kept as it was. Escape: unchanged.
    tree.perform_action(&actions::INSERT_NEWLINE);
    tree.perform_action(&actions::DELETE_BACKWARD);
    tree.perform_action(&actions::INSERT_NEWLINE);
    tree.update(0.0);
    tree.perform_action(&actions::INSERT_NEWLINE);
    typed(&mut tree, "nope");
    tree.perform_action(&actions::CANCEL);
    tree.update(0.0);
    assert_eq!(items(&mut tree, id), ["~/work", "/opt/x"]);
    // Another row's text: not taken.
    tree.perform_action(&actions::INSERT_NEWLINE);
    typed(&mut tree, "/opt/x");
    tree.perform_action(&actions::INSERT_NEWLINE);
    tree.update(0.0);
    assert_eq!(items(&mut tree, id), ["~/work", "/opt/x"]);
    assert_eq!(seen.borrow().len(), 1);
}

#[test]
fn text_rows_are_added_by_typing_and_dropped_when_left_empty() {
    let (mut tree, id, seen) = open(&[], ListItems::Text);
    tree.perform_action(&actions::GENERATE);
    assert_eq!(items(&mut tree, id), [""]);
    typed(&mut tree, "--verbose");
    tree.perform_action(&actions::INSERT_NEWLINE);
    tree.update(0.0);
    assert_eq!(items(&mut tree, id), ["--verbose"]);
    assert_eq!(seen.borrow().as_slice(), [strings(&["--verbose"])]);
    // Added, then cancelled: gone again, and told nothing.
    tree.perform_action(&actions::GENERATE);
    tree.perform_action(&actions::CANCEL);
    tree.update(0.0);
    layout(&mut tree);
    assert_eq!(items(&mut tree, id), ["--verbose"]);
    assert_eq!(seen.borrow().len(), 2, "the empty row's removal is told");
}

#[test]
fn the_toolbar_adds_removes_and_moves() {
    let (mut tree, id, _) = open(&["a", "b", "c"], ListItems::Text);
    let b = tree.frame(id);
    // Click the second row, then −.
    let r = ListEditor::row_rect(b, 1);
    tree.mouse_down((r.x + 20.0, r.y + 5.0), winit::event::MouseButton::Left, 1);
    tree.mouse_up((r.x + 20.0, r.y + 5.0), winit::event::MouseButton::Left);
    assert_eq!(list(&mut tree, id).selected(), [1]);
    let minus = ListEditor::tool_rect(b, 1);
    tree.mouse_down(
        (minus.x + 5.0, minus.y + 5.0),
        winit::event::MouseButton::Left,
        1,
    );
    tree.mouse_up(
        (minus.x + 5.0, minus.y + 5.0),
        winit::event::MouseButton::Left,
    );
    assert_eq!(items(&mut tree, id), ["a", "c"]);
    // ⌘-click adds a row to the selection; ⇧-click makes a range.
    let r0 = ListEditor::row_rect(b, 0);
    tree.mouse_down(
        (r0.x + 20.0, r0.y + 5.0),
        winit::event::MouseButton::Left,
        1,
    );
    tree.mouse_up((r0.x + 20.0, r0.y + 5.0), winit::event::MouseButton::Left);
    tree.set_modifiers(winit::keyboard::ModifiersState::SUPER);
    let r1 = ListEditor::row_rect(b, 1);
    tree.mouse_down(
        (r1.x + 20.0, r1.y + 5.0),
        winit::event::MouseButton::Left,
        1,
    );
    tree.mouse_up((r1.x + 20.0, r1.y + 5.0), winit::event::MouseButton::Left);
    tree.set_modifiers(winit::keyboard::ModifiersState::empty());
    assert_eq!(list(&mut tree, id).selected(), [0, 1]);
    // Move Up and Down, when the order matters.
    let (mut tree, id, seen) = open(&["a", "b", "c"], ListItems::Text);
    list(&mut tree, id).reorder = true;
    list(&mut tree, id).select_rows(&[1]);
    let down = ListEditor::tool_rect(tree.frame(id), 4);
    tree.mouse_down(
        (down.x + 5.0, down.y + 5.0),
        winit::event::MouseButton::Left,
        1,
    );
    tree.mouse_up(
        (down.x + 5.0, down.y + 5.0),
        winit::event::MouseButton::Left,
    );
    assert_eq!(items(&mut tree, id), ["a", "c", "b"]);
    assert_eq!(list(&mut tree, id).selected(), [2]);
    assert_eq!(seen.borrow().len(), 1);
}

#[test]
fn it_grows_with_its_rows() {
    let (mut tree, id, _) = open(&["a"], ListItems::Text);
    let h = tree.frame(id).h;
    assert_eq!(h, list(&mut tree, id).height_for(1));
    list(&mut tree, id).select_rows(&[0]);
    for i in 0..6 {
        tree.perform_action(&actions::GENERATE);
        typed(&mut tree, &format!("row {i}"));
        tree.perform_action(&actions::INSERT_NEWLINE);
        tree.update(0.0);
        layout(&mut tree);
    }
    assert_eq!(items(&mut tree, id).len(), 7);
    assert_eq!(
        tree.frame(id).h,
        h + 3.0 * ROW_H,
        "four rows at least, then one more each"
    );
}

#[test]
fn accessibility_has_a_toolbar_and_a_list_of_rows() {
    let (mut tree, id, _) = open(&["~/dev", "/opt/x"], ListItems::Folders);
    list(&mut tree, id).select_rows(&[1]);
    let update = tree.accessibility("Settings");
    let node = |nid: accesskit::NodeId| {
        update
            .nodes
            .iter()
            .find(|(i, _)| *i == nid)
            .map(|(_, n)| n.clone())
            .unwrap()
    };
    let group = node(id.node_id());
    assert_eq!(group.role(), accesskit::Role::Group);
    assert_eq!(group.label(), Some("Trusted locations"));
    let kids: Vec<accesskit::Role> = group.children().iter().map(|&c| node(c).role()).collect();
    assert_eq!(kids, [accesskit::Role::Toolbar, accesskit::Role::ListBox]);
    let bar = node(group.children()[0]);
    let names: Vec<String> = bar
        .children()
        .iter()
        .map(|&c| node(c).label().unwrap_or("").to_string())
        .collect();
    assert_eq!(names, ["Add", "Remove", "Edit"]);
    let listbox = node(group.children()[1]);
    let rows: Vec<(String, Option<bool>)> = listbox
        .children()
        .iter()
        .map(|&c| {
            let n = node(c);
            (n.label().unwrap_or("").to_string(), n.is_selected())
        })
        .collect();
    assert_eq!(
        rows,
        [
            ("~/dev".to_string(), Some(false)),
            ("/opt/x".to_string(), Some(true))
        ]
    );
    // Its Remove button, pressed by assistive technology.
    let remove = bar.children()[1];
    tree.accessibility_action(&accesskit::ActionRequest {
        action: accesskit::Action::Click,
        target_tree: accesskit::TreeId::ROOT,
        target_node: remove,
        data: None,
    });
    assert_eq!(items(&mut tree, id), ["~/dev"]);
}
