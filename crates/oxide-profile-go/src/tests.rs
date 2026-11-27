use super::*;

/// `go mod edit -json`'s output as Go 1.23 prints it (abridged).
const MOD: &str = r#"{
  "Module": {"Path": "example.com/app"},
  "Go": "1.23",
  "Require": [
    {"Path": "github.com/google/uuid", "Version": "v1.6.0"},
    {"Path": "golang.org/x/text", "Version": "v0.3.0", "Indirect": true},
    {"Path": "example.com/lib", "Version": "v1.0.0"}
  ],
  "Exclude": null,
  "Replace": [
    {"Old": {"Path": "example.com/lib"}, "New": {"Path": "../lib"}},
    {"Old": {"Path": "golang.org/x/text", "Version": "v0.2.0"},
     "New": {"Path": "example.com/text", "Version": "v0.2.1"}}
  ],
  "Retract": null
}"#;

#[test]
fn go_mod_requirements_and_replacements() {
    let m = parse_mod(MOD, Path::new("/w/app")).unwrap();
    assert_eq!(m.path, "example.com/app");
    assert_eq!(m.go, "1.23");
    assert_eq!(m.dir, Path::new("/w/app"));
    let r = &m.requires;
    assert_eq!(r.len(), 3);
    assert_eq!((r[0].version.as_str(), r[0].indirect), ("v1.6.0", false));
    assert!(r[1].indirect);
    assert_eq!(r[1].replace, None, "another version is replaced");
    assert_eq!(r[2].replace.as_deref(), Some("../lib"), "every version is");
    assert!(parse_mod("not json", Path::new("/")).is_err());
}

#[test]
fn a_workspace_uses_its_modules() {
    let json =
        r#"{"Go": "1.23", "Use": [{"DiskPath": "./app"}, {"DiskPath": "./lib"}], "Replace": null}"#;
    assert_eq!(parse_work(json).unwrap(), ["./app", "./lib"]);
    assert!(parse_work(r#"{"Go": "1.23"}"#).unwrap().is_empty());
}

/// `go list -json` objects, one after another, into their modules: by the
/// module `go list` names, else by folder; sorted by import path.
#[test]
fn packages_go_into_their_modules() {
    let list = r#"{
  "Dir": "/w/app", "ImportPath": "example.com/app", "Name": "main",
  "Module": {"Path": "example.com/app", "Dir": "/w/app"},
  "GoFiles": ["main.go"]
}
{
  "Dir": "/w/lib/text", "ImportPath": "example.com/lib/text", "Name": "text",
  "Module": {"Path": "example.com/lib", "Dir": "/w/lib"},
  "XTestGoFiles": ["text_test.go"]
}
{
  "Dir": "/w/app/broken", "ImportPath": "example.com/app/broken",
  "Error": {"Err": "no Go files in /w/app/broken"}
}
{
  "Dir": "/w/lib", "ImportPath": "example.com/lib", "Name": "lib",
  "Module": {"Path": "example.com/lib", "Dir": "/w/lib"},
  "GoFiles": ["lib.go"], "TestGoFiles": ["lib_test.go"]
}
{
  "ImportPath": "./tools/...",
  "Error": {"Err": "pattern ./tools/...: directory prefix tools does not contain main module"}
}"#;
    let packages = parse_packages(list);
    assert_eq!(
        packages.len(),
        4,
        "a pattern that matched nothing isn't one"
    );
    let mut modules = vec![
        Module {
            path: "example.com/app".into(),
            dir: "/w/app".into(),
            ..Default::default()
        },
        Module {
            path: "example.com/lib".into(),
            dir: "/w/lib".into(),
            ..Default::default()
        },
    ];
    assign(&mut modules, packages);
    fn paths(m: &Module) -> Vec<&str> {
        m.packages.iter().map(|p| p.import_path.as_str()).collect()
    }
    assert_eq!(
        paths(&modules[0]),
        ["example.com/app", "example.com/app/broken"]
    );
    assert_eq!(
        paths(&modules[1]),
        ["example.com/lib", "example.com/lib/text"]
    );
    let app = &modules[0].packages[0];
    assert_eq!(app.file, Some("/w/app/main.go".into()));
    assert!(!app.tests);
    let broken = &modules[0].packages[1];
    assert!(broken.error.as_deref().unwrap().starts_with("no Go files"));
    let text = &modules[1].packages[1];
    assert!(text.tests, "external tests count");
    assert_eq!(text.file, Some("/w/lib/text/text_test.go".into()));
}

#[test]
fn testdata_is_test_resources() {
    use oxide_ui::tree::FolderKind;
    assert_eq!(
        folder_kind("testdata", &["a_test.go"]),
        Some(FolderKind::TestResources)
    );
    assert_eq!(folder_kind("internal", &[]), None);
}

fn temp(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("oxide-go-{name}-{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn detects_modules_and_workspaces() {
    let dir = temp("detect");
    assert!(!GoProfile.detect(&dir));
    std::fs::write(dir.join("go.work"), "go 1.23\n").unwrap();
    assert!(GoProfile.detect(&dir));
    let module = dir.join("app");
    std::fs::create_dir_all(module.join("cmd")).unwrap();
    std::fs::write(module.join("go.mod"), "module example.com/app\n").unwrap();
    assert!(GoProfile.detect(&module));
    assert_eq!(
        GoProfile.project_root(&module.join("cmd/main.go")),
        Some(dir.clone()),
        "the workspace, not the module"
    );
    let c = GoProfile.activate(&dir);
    assert_eq!(c.tool_windows.len(), 1);
    assert_eq!(c.tool_windows[0].title, "Go Modules");
    let actions: Vec<_> = c.actions.iter().map(|a| a.0.clone()).collect();
    assert_eq!(actions, [SYNC, TIDY, DOWNLOAD]);
    assert_eq!(c.tasks.len(), 1);
    std::fs::remove_dir_all(dir).unwrap();
}

/// A save that leaves `go.mod` as the last sync read it doesn't sync
/// again; a real change, or a new module's, does; `go.sum` never does.
#[test]
fn only_real_manifest_changes_count() {
    let dir = temp("changes");
    let go_mod = dir.join("go.mod");
    std::fs::write(&go_mod, "module example.com/app\n").unwrap();
    let mut task = GoSync::new(dir.clone(), Rc::default());
    task.manifests.insert(
        go_mod.canonicalize().unwrap(),
        "module example.com/app\n".into(),
    );
    assert!(!task.manifests_changed(std::slice::from_ref(&go_mod)));
    assert!(!task.manifests_changed(&[dir.join("go.sum")]));
    std::fs::write(&go_mod, "module example.com/app\n\ngo 1.23\n").unwrap();
    assert!(task.manifests_changed(std::slice::from_ref(&go_mod)));
    let other = dir.join("lib/go.mod");
    std::fs::create_dir_all(dir.join("lib")).unwrap();
    std::fs::write(&other, "module example.com/lib\n").unwrap();
    assert!(task.manifests_changed(&[other]));
    assert!(
        !task.manifests_changed(&[PathBuf::from("/elsewhere/go.mod")]),
        "outside the project"
    );
    std::fs::remove_dir_all(dir).unwrap();
}
