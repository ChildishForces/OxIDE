use super::*;

fn modules() -> Vec<Module> {
    let p = |path: &str, name: &str, tests: bool| Package {
        import_path: path.into(),
        name: name.into(),
        dir: PathBuf::from("/w").join(path.rsplit('/').next().unwrap()),
        file: Some(format!("/w/{name}.go").into()),
        tests,
        error: None,
    };
    let r = |path: &str, version: &str, indirect: bool| Require {
        path: path.into(),
        version: version.into(),
        indirect,
        replace: None,
    };
    vec![Module {
        path: "example.com/app".into(),
        dir: "/w".into(),
        go: "1.23".into(),
        packages: vec![
            p("example.com/app", "main", false),
            p("example.com/app/greet", "greet", true),
            p("example.com/app/internal/v2", "store", false),
        ],
        requires: vec![
            r("github.com/google/uuid", "v1.6.0", false),
            Require {
                replace: Some("../text".into()),
                ..r("golang.org/x/text", "v0.3.0", true)
            },
        ],
    }]
}

fn names(r: &Rows) -> Vec<String> {
    r.nodes.iter().skip(1).map(|n| n.name.to_string()).collect()
}

/// The module (its Go version), its packages by their paths within it
/// (the root one by the module's last part), then its requirements.
#[test]
fn every_module_package_and_requirement_unfiltered() {
    let r = rows(&modules(), "", "w");
    assert_eq!(
        names(&r),
        [
            "example.com/app",
            "app",
            "greet",
            "internal/v2",
            "Dependencies",
            "github.com/google/uuid",
            "golang.org/x/text",
        ]
    );
    let detail = |i: usize| r.details[i].as_ref().map(|d| d[0].as_str());
    assert_eq!(detail(1), Some("go 1.23"));
    assert_eq!(detail(2), Some("command"));
    assert_eq!(detail(3), Some("package \u{b7} tests"));
    assert_eq!(
        detail(4),
        Some("package store"),
        "named apart from its folder"
    );
    assert_eq!(detail(5), Some("2"));
    assert_eq!(detail(6), Some("v1.6.0"));
    assert_eq!(detail(7), Some("v0.3.0 \u{b7} indirect \u{2192} ../text"));
    assert_eq!(r.srcs[1], Some("/w/go.mod".into()));
    assert_eq!(r.srcs[3], Some("/w/greet.go".into()));
    assert_eq!(r.srcs[6], None);
    assert_eq!(r.nodes[5].children, [6, 7]);
}

#[test]
fn the_filter_keeps_matches_and_their_module() {
    let r = rows(&modules(), "GREET", "w");
    assert_eq!(names(&r), ["example.com/app", "greet"]);
    assert_eq!(r.spans[2].as_ref().unwrap()[0].0, 0..5);
    let r = rows(&modules(), "uuid", "w");
    assert_eq!(
        names(&r),
        ["example.com/app", "Dependencies", "github.com/google/uuid"]
    );
    assert_eq!(rows(&modules(), "nothing", "w").nodes.len(), 1);
}

/// The note says why there's no tree; Enter on a package asks for its file.
#[test]
fn the_window_follows_the_sync() {
    let mut tree = WidgetTree::new();
    let view = Rc::new(View::default());
    let host = content(&mut tree, view.clone());
    tree.set_root(host);
    let list = view.tree.get().unwrap();
    let note = view.note.get().unwrap();
    *view.modules.borrow_mut() = Some(Err("go.mod couldn't be read".into()));
    view.dirty.set(true);
    sync(&mut tree, &view);
    assert!(tree.is_hidden(list));
    assert_eq!(
        tree.get_mut_quiet::<Label>(note).unwrap().text(),
        "Go sync failed: go.mod couldn't be read"
    );
    *view.modules.borrow_mut() = Some(Ok(modules()));
    view.dirty.set(true);
    sync(&mut tree, &view);
    assert!(!tree.is_hidden(list) && tree.is_hidden(note));
    tree.get_mut::<TreeView>(list)
        .unwrap()
        .set_expanded(0, true);
    tree.set_focus(Some(list));
    tree.get_mut::<TreeView>(list).unwrap().select(2);
    tree.perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE);
    assert_eq!(*view.opens.borrow(), [PathBuf::from("/w/greet.go")]);
}
