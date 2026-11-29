use super::*;

/// The init script's line as the .NET 11-era Gradle 9.9 prints it (abridged).
const MODEL: &str = r#"Some other output
##oxide-model {"gradleVersion":"9.9.1","root":"/b","projects":[{"path":":app","name":"app","dir":"/b/app","plugins":["java","application"],"mainClass":"demo.App","toolchain":17,"sourceSets":[{"name":"main","java":["/b/app/src/main/java"],"kotlin":[],"resources":["/b/app/src/main/resources"]}],"dependencies":[{"configuration":"implementation","group":"com.google.guava","name":"guava","version":"33.5.0-jre","project":null},{"configuration":"implementation","group":null,"name":"core","version":null,"project":":libs:core"}],"tasks":[{"name":"test","group":"verification","description":null},{"name":"build","group":"build","description":null},{"name":"prepareKotlinBuildScriptModel","group":null,"description":null}]},{"path":":","name":"demo","dir":"/b","plugins":[],"mainClass":null,"toolchain":null,"sourceSets":[],"dependencies":[],"tasks":[{"name":"help","group":"help","description":null}]}]}"#;

#[test]
fn the_model() {
    let projects = parse_model(MODEL).unwrap();
    assert_eq!(
        projects.iter().map(|p| p.path.as_str()).collect::<Vec<_>>(),
        [":", ":app"],
        "the root first"
    );
    let app = &projects[1];
    assert_eq!(app.toolchain, Some(17));
    assert_eq!(app.main_class.as_deref(), Some("demo.App"));
    assert_eq!(app.source_sets[0].dirs.len(), 2);
    assert_eq!(
        app.dependencies[0].label(),
        "com.google.guava:guava:33.5.0-jre"
    );
    assert_eq!(app.dependencies[1].label(), "project :libs:core");
    assert_eq!(
        app.tasks
            .iter()
            .map(|t| t.name.as_str())
            .collect::<Vec<_>>(),
        ["build", "prepareKotlinBuildScriptModel", "test"],
        "sorted"
    );
    assert!(parse_model("BUILD FAILED").is_err());
}

#[test]
fn which_files_count() {
    for f in [
        "build.gradle.kts",
        "settings.gradle",
        "gradle.properties",
        "libs.versions.toml",
        "gradle-wrapper.properties",
    ] {
        assert!(is_build_file(Path::new(f)), "{f}");
    }
    assert!(!is_build_file(Path::new("App.java")));
}

fn temp(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("oxide-gradle-profile-{name}-{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// A task double-clicked runs as a Gradle configuration in the build.
#[test]
fn detects_and_runs_tasks() {
    let dir = temp("detect");
    assert!(!GradleProfile.detect(&dir));
    std::fs::write(dir.join("settings.gradle.kts"), "").unwrap();
    assert!(GradleProfile.detect(&dir));
    let c = GradleProfile.activate(&dir);
    assert_eq!(c.tool_windows[0].title, "Gradle");
    assert_eq!(c.excluded_dirs, ["build", ".gradle", ".kotlin"]);
    let view: Rc<window::View> = Rc::default();
    let mut task = GradleSync::new(dir.clone(), view.clone());
    view.runs.borrow_mut().push(":app:test".into());
    let runs = task.take_runs();
    assert_eq!(runs.len(), 1);
    assert_eq!(runs[0].kind, "gradle");
    assert_eq!(runs[0].name, ":app:test");
    assert_eq!(runs[0].values["args"], ":app:test");
    assert!(task.take_runs().is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}
