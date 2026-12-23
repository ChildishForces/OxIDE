//! Which mouse cursor the kit's widgets ask for: the I-beam over text to
//! select or type in, the pointing hand over links, the arrow over buttons.

use oxide_render::{Rect, Scene, TextSystem};
use oxide_ui::kit::taffy::{FlexDirection, Style};
use oxide_ui::kit::widgets::{Button, DocPopup, Link, Panel, SearchField, TextField};
use oxide_ui::kit::{WidgetId, WidgetTree};
use winit::window::CursorIcon;

fn window() -> (WidgetTree, WidgetId) {
    let mut tree = WidgetTree::new();
    let root = tree.add(Panel::new(Style {
        flex_direction: FlexDirection::Column,
        ..Default::default()
    }));
    tree.set_root(root);
    (tree, root)
}

fn frame(tree: &mut WidgetTree) {
    let mut text = TextSystem::new();
    tree.layout((400.0, 600.0), 1.0, &mut text);
    tree.paint(&mut Scene::new(1.0), &mut text);
}

fn at(tree: &mut WidgetTree, x: f32, y: f32) -> CursorIcon {
    tree.mouse_moved((x, y));
    tree.mouse_cursor()
}

fn middle(r: Rect) -> (f32, f32) {
    (r.x + r.w / 2.0, r.y + r.h / 2.0)
}

fn over(tree: &mut WidgetTree, id: WidgetId) -> CursorIcon {
    let (x, y) = middle(tree.frame(id));
    at(tree, x, y)
}

#[test]
fn inputs_links_and_buttons_have_their_cursors() {
    let (mut tree, root) = window();
    let field = tree.add_child(root, TextField::new("Name"));
    let number = tree.add_child(root, TextField::number(1.0, 1.0));
    let search = tree.add_child(root, SearchField::new("Search"));
    let link = tree.add_child(root, Link::new("Learn more"));
    let button = tree.add_child(root, Button::new("OK"));
    frame(&mut tree);
    assert_eq!(over(&mut tree, field), CursorIcon::Text);
    assert_eq!(over(&mut tree, search), CursorIcon::Text);
    let l = tree.frame(link);
    assert_eq!(
        at(&mut tree, l.x + 4.0, l.y + l.h / 2.0),
        CursorIcon::Pointer
    );
    assert_eq!(over(&mut tree, button), CursorIcon::Default);
    // A number's stepper scrubs up and down; its text is text.
    let n = tree.frame(number);
    let y = n.y + n.h / 2.0;
    assert_eq!(at(&mut tree, n.x + 10.0, y), CursorIcon::Text);
    assert_eq!(at(&mut tree, n.x + n.w - 4.0, y), CursorIcon::NsResize);
}

#[test]
fn documents_have_the_i_beam_over_text_and_the_hand_over_links() {
    let (mut tree, root) = window();
    let doc = DocPopup::embedded(
        "Words to select\n\n[a link](https://example.com)\n\n| A | B |\n|---|---|\n| 1 | 2 |\n",
        None,
    )
    .on_link(|_| {});
    let doc = tree.add_child(root, doc);
    frame(&mut tree);
    let b = tree.frame(doc);
    // Down its left edge: text, then the link, then the table.
    let mut seen = Vec::new();
    let mut y = b.y + 1.0;
    while y < b.y + b.h {
        let c = at(&mut tree, b.x + 6.0, y);
        if seen.last() != Some(&c) {
            seen.push(c);
        }
        y += 1.0;
    }
    assert_eq!(
        seen,
        [
            CursorIcon::Text,
            CursorIcon::Pointer,
            CursorIcon::Text,
            CursorIcon::Default
        ]
    );
}
