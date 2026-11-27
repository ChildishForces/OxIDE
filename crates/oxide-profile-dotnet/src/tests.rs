use super::*;

/// `dotnet msbuild -getProperty … -getItem …` as the .NET 11 SDK prints it
/// (abridged: items carry more metadata).
const TESTS_JSON: &str = r#"{
  "Properties": {
    "TargetFramework": "net11.0",
    "TargetFrameworks": "",
    "OutputType": "Exe",
    "IsTestProject": "true",
    "AssemblyName": "App.Tests"
  },
  "Items": {
    "PackageReference": [
      { "Identity": "xunit", "Version": "2.9.3" },
      { "Identity": "Microsoft.NET.Test.Sdk", "Version": "" },
      { "Identity": "Moq", "Version": "", "VersionOverride": "4.20.0" }
    ],
    "PackageVersion": [
      { "Identity": "microsoft.net.test.sdk", "Version": "17.14.1" }
    ],
    "ProjectReference": [
      { "Identity": "..\\App\\App.csproj", "FullPath": "/s/App/App.csproj" }
    ]
  }
}"#;

#[test]
fn projects_as_msbuild_evaluates_them() {
    let p = parse_project(TESTS_JSON, Path::new("/s/App.Tests/App.Tests.csproj")).unwrap();
    assert_eq!(p.name, "App.Tests");
    assert_eq!(p.kind, "tests", "a test project, though it's an Exe");
    assert_eq!(p.frameworks, "net11.0");
    let versions: Vec<(&str, &str)> = p
        .packages
        .iter()
        .map(|k| (k.name.as_str(), k.version.as_str()))
        .collect();
    assert_eq!(
        versions,
        [
            ("Microsoft.NET.Test.Sdk", "17.14.1"),
            ("Moq", "4.20.0"),
            ("xunit", "2.9.3")
        ],
        "sorted; central and overridden versions"
    );
    assert_eq!(p.references, [PathBuf::from("/s/App/App.csproj")]);

    let lib = r#"{"Properties": {"TargetFramework": "", "TargetFrameworks": "net8.0;net10.0",
        "OutputType": "Library", "IsTestProject": "", "AssemblyName": ""},
        "Items": {"ProjectReference": [{"Identity": "..\\Core\\Core.csproj"}]}}"#;
    let p = parse_project(lib, Path::new("/s/Lib/Lib.csproj")).unwrap();
    assert_eq!(
        (p.name.as_str(), p.kind, p.frameworks.as_str()),
        ("Lib", "library", "net8.0;net10.0")
    );
    assert_eq!(p.references, [PathBuf::from("/s/Lib/../Core/Core.csproj")]);
    assert!(parse_project("not json", Path::new("/x.csproj")).is_err());
}

#[test]
fn a_solutions_projects() {
    let list = "Project(s)\n----------\nApp.Tests/App.Tests.csproj\nsrc\\App\\App.csproj\n";
    assert_eq!(
        parse_sln_list(list, Path::new("/s")),
        [
            PathBuf::from("/s/App.Tests/App.Tests.csproj"),
            PathBuf::from("/s/src/App/App.csproj")
        ]
    );
}

fn temp(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("oxide-dotnet-{name}-{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[test]
fn detects_solutions_and_projects() {
    let dir = temp("detect");
    assert!(!DotnetProfile.detect(&dir));
    let app = dir.join("App");
    std::fs::create_dir_all(&app).unwrap();
    std::fs::write(app.join("App.csproj"), "<Project/>").unwrap();
    assert!(DotnetProfile.detect(&app));
    assert_eq!(
        DotnetProfile.project_root(&app.join("Program.cs")),
        Some(app.clone())
    );
    std::fs::write(dir.join("Shop.slnx"), "<Solution/>").unwrap();
    assert!(DotnetProfile.detect(&dir));
    assert_eq!(
        DotnetProfile.project_root(&app.join("Program.cs")),
        Some(dir.clone()),
        "the solution's folder"
    );
    let c = DotnetProfile.activate(&dir);
    assert_eq!(c.tool_windows[0].title, ".NET");
    assert_eq!(c.excluded_dirs, ["bin", "obj"]);
    assert_eq!(
        c.actions.iter().map(|a| a.0.clone()).collect::<Vec<_>>(),
        [SYNC, RESTORE]
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// Project files count when they change from what the sync read; build
/// output's `.props` (NuGet's, in `obj`) and source files don't.
#[test]
fn only_real_project_changes_count() {
    let dir = temp("changes");
    let proj = dir.join("App.csproj");
    std::fs::write(&proj, "<Project/>").unwrap();
    let mut task = DotnetSync::new(dir.clone(), Rc::default());
    task.read
        .insert(proj.canonicalize().unwrap(), "<Project/>".into());
    assert!(!task.projects_changed(std::slice::from_ref(&proj)));
    assert!(!task.projects_changed(&[dir.join("Program.cs")]));
    std::fs::create_dir_all(dir.join("obj")).unwrap();
    let nuget = dir.join("obj/App.csproj.nuget.g.props");
    std::fs::write(&nuget, "<Project/>").unwrap();
    assert!(!task.projects_changed(&[nuget]));
    std::fs::write(&proj, "<Project Sdk=\"Microsoft.NET.Sdk\"/>").unwrap();
    assert!(task.projects_changed(std::slice::from_ref(&proj)));
    let props = dir.join("Directory.Packages.props");
    std::fs::write(&props, "<Project/>").unwrap();
    assert!(task.projects_changed(&[props]), "a new shared file");
    std::fs::remove_dir_all(dir).unwrap();
}
