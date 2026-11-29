use super::*;
use crate::tooling::gradle::{Dependency, SourceSet, Task};

fn projects() -> Vec<GradleProject> {
    let t = |name: &str, group: Option<&str>| Task {
        name: name.into(),
        group: group.map(str::to_string),
    };
    vec![
        GradleProject {
            path: ":".into(),
            name: "demo".into(),
            dir: "/b".into(),
            tasks: vec![t("help", Some("help"))],
            ..Default::default()
        },
        GradleProject {
            path: ":app".into(),
            name: "app".into(),
            dir: "/b/app".into(),
            build_file: Some("/b/app/build.gradle.kts".into()),
            plugins: vec!["java".into(), "application".into()],
            toolchain: Some(17),
            source_sets: vec![SourceSet {
                name: "main".into(),
                dirs: vec!["/b/app/src/main/java".into()],
            }],
            dependencies: vec![Dependency {
                configuration: "implementation".into(),
                group: Some("com.google.guava".into()),
                name: "guava".into(),
                version: Some("33.5.0-jre".into()),
                project: None,
            }],
            tasks: vec![
                t("build", Some("build")),
                t("test", Some("verification")),
                t("prepare", None),
            ],
            ..Default::default()
        },
    ]
}

fn names(r: &Rows) -> Vec<String> {
    r.nodes.iter().skip(1).map(|n| n.name.to_string()).collect()
}

#[test]
fn projects_tasks_dependencies_and_source_sets() {
    let r = rows(&projects(), "", "b");
    assert_eq!(
        names(&r),
        [
            "demo",
            "Tasks",
            "help",
            "help",
            ":app",
            "Tasks",
            "build",
            "build",
            "verification",
            "test",
            "other",
            "prepare",
            "Dependencies",
            "com.google.guava:guava:33.5.0-jre",
            "Source Sets",
            "main",
            "src/main/java",
        ]
    );
    let detail = |i: usize| r.details[i].as_ref().map(|d| d[0].as_str());
    assert_eq!(detail(5), Some("application \u{b7} java 17"));
    assert_eq!(r.tasks[10].as_deref(), Some(":app:test"), "a task's path");
    assert_eq!(r.tasks[4].as_deref(), Some(":help"), "the root's");
    assert_eq!(detail(14), Some("implementation"));
    assert_eq!(r.srcs[5], Some("/b/app/build.gradle.kts".into()));
}

#[test]
fn the_filter_and_running_a_task() {
    let r = rows(&projects(), "test", "b");
    assert_eq!(names(&r), [":app", "Tasks", "verification", "test"]);
    let mut tree = WidgetTree::new();
    let view = Rc::new(View::default());
    let host = content(&mut tree, view.clone());
    tree.set_root(host);
    *view.projects.borrow_mut() = Some(Ok(projects()));
    *view.query.borrow_mut() = "test".into();
    view.dirty.set(true);
    sync(&mut tree, &view);
    let list = view.tree.get().unwrap();
    tree.set_focus(Some(list));
    tree.get_mut::<TreeView>(list).unwrap().select(3);
    tree.perform_action(&oxide_ui::kit::actions::INSERT_NEWLINE);
    assert_eq!(*view.runs.borrow(), [":app:test".to_string()]);
    assert!(view.opens.borrow().is_empty());
}
