use super::*;

fn values(args: &str) -> Values {
    Values::from([
        ("command".to_string(), "dotnet".to_string()),
        ("args".to_string(), args.to_string()),
    ])
}

#[test]
fn names_nest_as_rider_shows_them() {
    assert_eq!(
        tree_name("App.Tests.OrderTests.Adds"),
        "App.Tests.OrderTests::Adds"
    );
    assert_eq!(
        tree_name("App.Tests.OrderTests.Positive(n: 2.5)"),
        "App.Tests.OrderTests::Positive::Positive(n: 2.5)"
    );
    assert_eq!(tree_name("Outer+Inner.M"), "Outer+Inner::M");
    assert_eq!(filter_term("A.B::M::M(n: 1)"), "FullyQualifiedName=A.B.M");
    assert_eq!(filter_term("A.B"), "FullyQualifiedName~A.B.");
}

#[test]
fn durations() {
    assert_eq!(duration("[4 ms]"), Some(0.004));
    assert_eq!(duration("[< 1 ms]"), Some(0.001));
    assert_eq!(duration("[2 m 3 s]"), Some(123.0));
    assert_eq!(duration("[soon]"), None);
}

/// `dotnet test`'s console logger, as the .NET 11 SDK prints it with
/// xUnit: results become events, a failure's details its output, and the
/// summary and everything else stays output.
#[test]
fn console_results_become_events() {
    let text = "  App -> /tmp/App/bin/Debug/net11.0/App.dll
[xUnit.net 00:00:00.08]     App.Tests.OrderTests.Fails [FAIL]
  Skipped App.Tests.OrderTests.Later [1 ms]
  Passed App.Tests.OrderTests.Adds [4 ms]
  Passed App.Tests.OrderTests.Positive(n: 2) [< 1 ms]
  Failed App.Tests.OrderTests.Fails [< 1 ms]
  Error Message:
   Assert.Equal() Failure: Values differ
Expected: 2
Actual:   3
  Stack Trace:
     at App.Tests.OrderTests.Fails() in /tmp/UnitTest1.cs:line 19

Test Run Failed.
Total tests: 4
";
    let mut out = dotnet_test();
    let mut events = Vec::new();
    let mut shown = Vec::new();
    for l in text.lines() {
        match out.line(l) {
            Some(e) => events.extend(e),
            None => shown.push(l),
        }
    }
    assert_eq!(
        shown.len(),
        3,
        "the build, xUnit's own line, the total: {shown:?}"
    );
    let names: Vec<String> = events
        .iter()
        .map(|e| match e {
            TestEvent::Passed { name, .. } => format!("pass {name}"),
            TestEvent::Failed { name, .. } => format!("fail {name}"),
            TestEvent::Ignored(n) => format!("skip {n}"),
            TestEvent::Output(o) => format!("out {}", o.trim()),
            _ => String::new(),
        })
        .collect();
    assert_eq!(
        names,
        [
            "skip App.Tests.OrderTests::Later",
            "pass App.Tests.OrderTests::Adds",
            "pass App.Tests.OrderTests::Positive::Positive(n: 2)",
            "fail App.Tests.OrderTests::Fails",
            "out Test Run Failed.",
        ]
    );
    let TestEvent::Failed { output, secs, .. } = &events[3] else {
        unreachable!()
    };
    assert!(
        output.contains("Expected: 2") && output.contains("line 19"),
        "{output}"
    );
    assert_eq!(*secs, Some(0.001));
}

#[test]
fn tests_get_the_console_logger_and_reruns_a_filter() {
    let c = config_type(None);
    let cfg = (c.command)(Path::new("/s"), &values("test")).unwrap();
    assert_eq!(cfg.args, ["test", "--logger", "console;verbosity=normal"]);
    let cfg = (c.command)(Path::new("/s"), &values("run -- x")).unwrap();
    assert_eq!(cfg.args, ["run", "--", "x"], "running isn't touched");
    let v = for_tests(
        &values("test --filter Category=Slow --no-build"),
        &[
            "A.B::M".to_string(),
            "A.B::P::P(n: 1)".to_string(),
            "A.C".to_string(),
        ],
    );
    assert_eq!(
        split_args(&v["args"]),
        [
            "test",
            "--filter",
            "FullyQualifiedName=A.B.M|FullyQualifiedName=A.B.P|FullyQualifiedName~A.C.",
            "--no-build"
        ]
    );
}

fn temp(name: &str) -> PathBuf {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("oxide-cs-run-{name}-{nanos}"));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

/// Runnables run in their project's folder; a file outside any project
/// is a file-based app.
#[test]
fn runnables_make_dotnet_commands() {
    let dir = temp("runnables");
    let tests = dir.join("Tests");
    std::fs::create_dir_all(&tests).unwrap();
    std::fs::write(tests.join("Tests.csproj"), "<Project/>").unwrap();
    let file = tests.join("OrderTests.cs");
    let r = |kind| Runnable { line: 0, kind };
    let t = run(
        &file,
        &r(RunnableKind::Test {
            path: vec!["App.Tests.OrderTests".into(), "Adds".into()],
        }),
    )
    .unwrap();
    assert_eq!(t.name, "Adds");
    assert_eq!(
        t.args,
        [
            "test",
            "--filter",
            "FullyQualifiedName=App.Tests.OrderTests.Adds"
        ]
    );
    assert_eq!(t.cwd, tests);
    let g = run(
        &file,
        &r(RunnableKind::TestGroup {
            path: vec!["App.Tests.OrderTests".into()],
        }),
    )
    .unwrap();
    assert_eq!(g.name, "OrderTests");
    let m = run(&file, &r(RunnableKind::Main)).unwrap();
    assert_eq!(
        (m.name.as_str(), m.args.as_slice()),
        ("dotnet run Tests", &["run".to_string()][..])
    );
    let script = dir.join("tool.cs");
    let s = run(&script, &r(RunnableKind::Main)).unwrap();
    assert_eq!(s.args, ["run", "tool.cs"]);
    assert_eq!(s.cwd, dir);
    std::fs::remove_dir_all(dir).unwrap();
}

/// Detection reads the projects: executables run, tests for the solution.
#[test]
fn detects_projects() {
    let dir = temp("detect");
    for (name, text) in [
        (
            "App/App.csproj",
            "<Project><PropertyGroup><OutputType>Exe</OutputType></PropertyGroup></Project>",
        ),
        ("Lib/Lib.csproj", "<Project/>"),
        (
            "App.Tests/App.Tests.csproj",
            r#"<Project><ItemGroup><PackageReference Include="xunit.v3" Version="3.0.0" /></ItemGroup></Project>"#,
        ),
    ] {
        let p = dir.join(name);
        std::fs::create_dir_all(p.parent().unwrap()).unwrap();
        std::fs::write(p, text).unwrap();
    }
    let names = |d: &Path| detect(d).into_iter().map(|(n, _)| n).collect::<Vec<_>>();
    assert_eq!(names(&dir), ["dotnet run App", "dotnet test App.Tests"]);
    std::fs::write(dir.join("Shop.sln"), "").unwrap();
    let found = detect(&dir);
    assert_eq!(found[1].0, "dotnet test");
    assert_eq!(found[1].1[CWD], "");
    assert_eq!(found[0].1[CWD], "App");
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn the_test_host_says_its_process() {
    assert_eq!(
        host_process("Process Id: 32795, Name: dotnet"),
        Some("32795".to_string())
    );
    assert_eq!(host_process("Host debugging is enabled."), None);
}

/// Debugging `run` builds what it would run (asking where it went) and
/// launches the assembly with the program's arguments; `test` runs
/// `dotnet test` with VSTest's host waiting, and attaches to it.
#[test]
fn debug_plans() {
    let root = Path::new("/s");
    let plan = debug(
        root,
        &values("run --project src/App -c Release -- --verbose x"),
    )
    .unwrap();
    let build = plan.build.as_ref().unwrap();
    assert_eq!(
        build.args,
        [
            "build",
            "src/App",
            "-c",
            "Release",
            "-getProperty:TargetPath"
        ]
    );
    assert!(plan.waits.is_none());
    let launch = (plan.launch)("\n/s/src/App/bin/Release/net11.0/App.dll\n").unwrap();
    assert_eq!(launch["program"], "/s/src/App/bin/Release/net11.0/App.dll");
    assert_eq!(launch["args"], serde_json::json!(["--verbose", "x"]));
    let plan = debug(root, &values("run")).unwrap();
    assert!((plan.launch)("").is_err(), "no program said");
    let plan = debug(root, &values("run tool.cs")).unwrap();
    assert_eq!(
        plan.build.as_ref().unwrap().args,
        ["build", "tool.cs", "-getProperty:TargetPath"]
    );

    let plan = debug(root, &values("test --filter FullyQualifiedName=A.B.M")).unwrap();
    let host = plan.build.as_ref().unwrap();
    assert_eq!(
        host.env,
        [("VSTEST_HOST_DEBUG".to_string(), "1".to_string())]
    );
    assert!(host.args.contains(&"console;verbosity=normal".to_string()));
    let ready = plan.waits.unwrap();
    assert_eq!(
        ready("Process Id: 4242, Name: dotnet").as_deref(),
        Some("4242")
    );
    let attach = (plan.launch)("4242").unwrap();
    assert_eq!(
        attach,
        serde_json::json!({ "request": "attach", "processId": 4242 })
    );
    assert!(debug(root, &values("build")).is_err());
}
