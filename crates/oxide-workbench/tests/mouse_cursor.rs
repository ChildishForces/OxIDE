//! Only the widget tree sets a window's mouse cursor: a widget says which
//! it wants with `Widget::mouse_cursor`. One that set its own would leave it
//! behind when the mouse, or the widget, goes.

use std::path::Path;

fn sources(dir: &Path, out: &mut Vec<std::path::PathBuf>) {
    for e in std::fs::read_dir(dir).unwrap().flatten() {
        let p = e.path();
        if p.is_dir() {
            if p.file_name().is_none_or(|n| n != "target") {
                sources(&p, out);
            }
        } else if p.extension().is_some_and(|x| x == "rs") {
            out.push(p);
        }
    }
}

#[test]
fn only_the_widget_tree_sets_the_mouse_cursor() {
    // Tests run in their crate's folder.
    let crates = Path::new("..");
    let mut files = Vec::new();
    sources(crates, &mut files);
    let own = [
        "oxide-ui/src/kit/tree.rs",
        "oxide-workbench/tests/mouse_cursor.rs",
    ];
    let bad: Vec<_> = files
        .iter()
        .filter(|p| !own.iter().any(|o| p.ends_with(o)))
        .filter(|p| std::fs::read_to_string(p).is_ok_and(|s| s.contains(".set_cursor(")))
        .collect();
    assert!(files.len() > 100, "found the crates' sources");
    assert!(
        bad.is_empty(),
        "these set the window's cursor themselves (use `Widget::mouse_cursor`): {bad:?}"
    );
}
