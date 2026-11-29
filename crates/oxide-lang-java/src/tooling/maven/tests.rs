use super::*;

/// `help:effective-pom` on a build of two modules (`core` with JUnit, `app`
/// on `core`), its folder rewritten to `/b`.
const EFFECTIVE: &str = include_str!("tests/effective-pom.xml");

#[test]
fn the_effective_pom() {
    let projects = parse_effective(EFFECTIVE, Path::new("/b")).unwrap();
    assert_eq!(
        projects
            .iter()
            .map(|p| p.artifact.as_str())
            .collect::<Vec<_>>(),
        ["shop-parent", "app", "core"],
        "the root first, then by folder"
    );
    let (root, app, core) = (&projects[0], &projects[1], &projects[2]);
    assert_eq!(root.packaging, "pom");
    assert_eq!(root.modules, ["core", "app"]);
    assert!(
        root.dependencies.is_empty(),
        "managed dependencies aren't its own"
    );
    assert_eq!(core.dir, Path::new("/b/core"));
    assert_eq!(core.group, "dev.oxide", "from its parent");
    assert_eq!(core.java.as_deref(), Some("17"), "inherited");
    assert_eq!(
        core.dependencies[0].label(),
        "org.junit.jupiter:junit-jupiter:5.11.4",
        "the managed version filled in"
    );
    assert_eq!(core.dependencies[0].scope, "test");
    assert_eq!(app.dependencies[0].label(), "dev.oxide:core:1.0");
    assert_eq!(app.dependencies[0].scope, "compile");
    let surefire = core
        .plugins
        .iter()
        .find(|p| p.artifact == "maven-surefire-plugin")
        .unwrap();
    assert_eq!(surefire.prefix, "surefire");
    assert_eq!(surefire.goals, ["test"], "its executions' goals");
    assert!(parse_effective("<html/>", Path::new("/b")).is_err());
    assert!(parse_effective("not xml", Path::new("/b")).is_err());
}

#[test]
fn prefixes_and_descriptors() {
    assert_eq!(prefix_of("maven-surefire-plugin"), "surefire");
    assert_eq!(prefix_of("spotless-maven-plugin"), "spotless");
    assert_eq!(prefix_of("exec"), "exec");
    let (prefix, goals) = parse_descriptor(
        "<plugin><name>x</name><goalPrefix>dependency</goalPrefix><mojos>\
         <mojo><goal>tree</goal></mojo><mojo><goal>analyze</goal></mojo></mojos></plugin>",
    )
    .unwrap();
    assert_eq!(prefix, "dependency");
    assert_eq!(goals, ["analyze", "tree"]);
}

#[test]
fn which_files_count() {
    for f in [
        "/b/pom.xml",
        "/b/core/pom.xml",
        "/b/.mvn/maven.config",
        "/b/.mvn/wrapper/maven-wrapper.properties",
    ] {
        assert!(is_build_file(Path::new(f)), "{f}");
    }
    assert!(!is_build_file(Path::new("/b/src/Cart.java")));
    assert!(!is_build_file(Path::new("/b/maven.config")));
}

#[test]
fn goals_run_on_their_module() {
    let projects = parse_effective(EFFECTIVE, Path::new("/b")).unwrap();
    assert_eq!(
        goal_args(Path::new("/b"), &projects[0], "install"),
        "install"
    );
    assert_eq!(
        goal_args(Path::new("/b"), &projects[2], "surefire:test"),
        "surefire:test -pl core -am"
    );
}

fn temp(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("oxide-maven-profile-{name}-{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A goal double-clicked runs as a Maven configuration in the build.
#[test]
fn detects_and_runs_goals() {
    let dir = temp("detect");
    assert!(!MavenProfile.detect(&dir));
    std::fs::write(dir.join("pom.xml"), "<project/>").unwrap();
    assert!(MavenProfile.detect(&dir));
    let c = MavenProfile.activate(&dir);
    assert_eq!(c.tool_windows[0].title, "Maven");
    assert_eq!(c.excluded_dirs, ["target"]);
    let view: Rc<window::View> = Rc::default();
    let mut task = MavenSync::new(dir.clone(), view.clone());
    view.runs
        .borrow_mut()
        .push(("core [test]".into(), "test -pl core -am".into()));
    let runs = task.take_runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].kind, "maven");
    assert_eq!(runs[0].name, "core [test]");
    assert_eq!(runs[0].values["args"], "test -pl core -am");
    assert!(task.take_runs().is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}
