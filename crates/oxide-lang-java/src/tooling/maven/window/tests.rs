use super::*;
use crate::tooling::maven::{Dependency, Plugin};
use std::path::Path;

fn projects() -> Vec<MavenProject> {
    vec![
        MavenProject {
            artifact: "shop-parent".into(),
            group: "dev.oxide".into(),
            packaging: "pom".into(),
            dir: "/b".into(),
            ..Default::default()
        },
        MavenProject {
            artifact: "core".into(),
            group: "dev.oxide".into(),
            packaging: "jar".into(),
            java: Some("17".into()),
            dir: "/b/core".into(),
            plugins: vec![Plugin {
                group: "org.apache.maven.plugins".into(),
                artifact: "maven-surefire-plugin".into(),
                version: Some("3.5.4".into()),
                prefix: "surefire".into(),
                goals: vec!["help".into(), "test".into()],
            }],
            dependencies: vec![Dependency {
                group: "org.junit.jupiter".into(),
                artifact: "junit-jupiter".into(),
                version: Some("5.11.4".into()),
                scope: "test".into(),
            }],
            ..Default::default()
        },
        MavenProject {
            artifact: "app".into(),
            group: "dev.oxide".into(),
            packaging: "jar".into(),
            dir: "/b/app".into(),
            dependencies: vec![Dependency {
                group: "dev.oxide".into(),
                artifact: "core".into(),
                version: Some("1.0".into()),
                scope: "compile".into(),
            }],
            ..Default::default()
        },
    ]
}

fn names(r: &Rows) -> Vec<String> {
    r.nodes.iter().skip(1).map(|n| n.name.to_string()).collect()
}

#[test]
fn modules_lifecycle_plugins_and_dependencies() {
    let r = rows(&projects(), "", Path::new("/b"));
    let n = names(&r);
    let core = n.iter().position(|x| x == "core").unwrap();
    assert_eq!(n[0], "shop-parent");
    assert_eq!(n[1], "Lifecycle");
    assert_eq!(&n[2..11], LIFECYCLE);
    assert_eq!(
        &n[core..core + 16],
        [
            "core",
            "Lifecycle",
            "clean",
            "validate",
            "compile",
            "test",
            "package",
            "verify",
            "install",
            "site",
            "deploy",
            "Plugins",
            "surefire",
            "surefire:help",
            "surefire:test",
            "Dependencies",
        ]
    );
    let detail = |i: usize| r.details[i].as_ref().map(|d| d[0].as_str());
    // Node ids are one past the names' indexes (the hidden root).
    assert_eq!(detail(core + 1), Some("jar \u{b7} java 17"));
    assert_eq!(detail(1), Some("pom"));
    assert_eq!(
        r.goals[core + 1 + 5],
        Some(("core [test]".into(), "test -pl core -am".into()))
    );
    assert_eq!(
        r.goals[3],
        Some(("shop-parent [clean]".into(), "clean".into())),
        "the root's runs in the build"
    );
    assert_eq!(
        r.goals[core + 1 + 14],
        Some((
            "core [surefire:test]".into(),
            "surefire:test -pl core -am".into()
        ))
    );
    let app_dep = n.iter().position(|x| x == "dev.oxide:core:1.0").unwrap();
    assert_eq!(
        r.srcs[app_dep + 1],
        Some("/b/core/pom.xml".into()),
        "a module dependency opens its POM"
    );
    assert_eq!(r.srcs[core + 1], Some("/b/core/pom.xml".into()));
}

#[test]
fn the_filter_and_running_a_goal() {
    let r = rows(&projects(), "surefire:t", Path::new("/b"));
    assert_eq!(names(&r), ["core", "Plugins", "surefire", "surefire:test"]);
    let mut tree = WidgetTree::new();
    let view = Rc::new(View::default());
    let host = content(&mut tree, view.clone());
    tree.set_root(host);
    *view.root.borrow_mut() = "/b".into();
    *view.projects.borrow_mut() = Some(Ok(projects()));
    *view.query.borrow_mut() = "surefire:t".into();
    view.dirty.set(true);
    sync(&mut tree, &view);
    let list = view.tree.get().unwrap();
    tree.set_focus(Some(list));
    tree.get_mut::<TreeView>(list).unwrap().select(3);
    tree.perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE);
    assert_eq!(
        *view.runs.borrow(),
        [(
            "core [surefire:test]".to_string(),
            "surefire:test -pl core -am".to_string()
        )]
    );
    assert!(view.opens.borrow().is_empty());
}
