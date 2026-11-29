use super::*;
use crate::tooling::dotnet::Package;

fn projects() -> Vec<Project> {
    vec![
        Project {
            name: "App".into(),
            path: "/s/App/App.csproj".into(),
            frameworks: "net11.0".into(),
            kind: "program",
            packages: vec![Package {
                name: "Serilog".into(),
                version: "4.0.0".into(),
            }],
            references: vec!["/s/Lib/Lib.csproj".into()],
        },
        Project {
            name: "Lib".into(),
            path: "/s/Lib/Lib.csproj".into(),
            frameworks: "net8.0;net10.0".into(),
            kind: "library",
            packages: Vec::new(),
            references: Vec::new(),
        },
    ]
}

fn names(r: &Rows) -> Vec<String> {
    r.nodes.iter().skip(1).map(|n| n.name.to_string()).collect()
}

#[test]
fn projects_their_packages_and_references() {
    let r = rows(&projects(), "", "s");
    assert_eq!(
        names(&r),
        ["App", "Packages", "Serilog", "Projects", "Lib", "Lib"]
    );
    let detail = |i: usize| r.details[i].as_ref().map(|d| d[0].as_str());
    assert_eq!(detail(1), Some("program \u{b7} net11.0"));
    assert_eq!(detail(3), Some("4.0.0"));
    assert_eq!(detail(6), Some("library \u{b7} net8.0;net10.0"));
    assert_eq!(r.srcs[1], Some("/s/App/App.csproj".into()));
    assert_eq!(
        r.srcs[5],
        Some("/s/Lib/Lib.csproj".into()),
        "a reference opens its project"
    );
}

#[test]
fn the_filter_keeps_matches_and_their_project() {
    let r = rows(&projects(), "seri", "s");
    assert_eq!(names(&r), ["App", "Packages", "Serilog"]);
    let r = rows(&projects(), "lib", "s");
    assert_eq!(names(&r), ["App", "Projects", "Lib", "Lib"]);
    assert_eq!(rows(&projects(), "zzz", "s").nodes.len(), 1);
}

#[test]
fn the_window_follows_the_sync() {
    let mut tree = WidgetTree::new();
    let view = Rc::new(View::default());
    let host = content(&mut tree, view.clone());
    tree.set_root(host);
    let (list, note) = (view.tree.get().unwrap(), view.note.get().unwrap());
    *view.projects.borrow_mut() = Some(Err("dotnet couldn't be run".into()));
    view.dirty.set(true);
    sync(&mut tree, &view);
    assert!(tree.is_hidden(list));
    assert_eq!(
        tree.get_mut_quiet::<Label>(note).unwrap().text(),
        ".NET sync failed: dotnet couldn't be run"
    );
    *view.projects.borrow_mut() = Some(Ok(projects()));
    view.dirty.set(true);
    sync(&mut tree, &view);
    assert!(!tree.is_hidden(list) && tree.is_hidden(note));
    tree.set_focus(Some(list));
    tree.get_mut::<TreeView>(list).unwrap().select(1);
    tree.perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE);
    assert_eq!(*view.opens.borrow(), [PathBuf::from("/s/Lib/Lib.csproj")]);
}
