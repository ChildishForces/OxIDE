use std::sync::Arc;

use oxide_syntax::{Languages, Rope, SyntaxDoc};

use super::*;

const SAMPLE: &str = r#"using System;
using System.Collections.Generic;

namespace Shop.Orders;

/// An order.
[Serializable]
public sealed class Order<T> : IComparable<Order<T>> where T : notnull
{
    public const int MAX_ITEMS = 10;
    private readonly List<T> _items = new();

    public string Name { get; init; } = "";

    public Order(string name) => Name = name;

    public int CompareTo(Order<T>? other)
    {
        var count = _items.Count;
        Console.WriteLine($"{Name}: {count} items");
        return string.Compare(Name, other?.Name, StringComparison.Ordinal);
    }
}

public enum Status { Open, Closed }
"#;

fn doc() -> (Rope, SyntaxDoc) {
    let rope = Rope::from_str(SAMPLE);
    let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
    (rope, doc)
}

#[test]
fn grammar_and_queries_load() {
    for g in CSharp.contributions().grammars {
        (g.make)().expect("grammar and queries load");
    }
}

/// Types and their members are symbols (a file-scoped namespace isn't).
#[test]
fn types_and_members_are_symbols() {
    let (rope, doc) = doc();
    assert!(!doc.tree().unwrap().root_node().has_error());
    let labels = |parent| {
        doc.symbol_children(&rope, parent)
            .into_iter()
            .map(|s| (s.label, s.start))
            .collect::<Vec<_>>()
    };
    let inside = labels(None);
    let names: Vec<&str> = inside.iter().map(|(l, _)| l.as_str()).collect();
    assert_eq!(names, ["Order", "Status"], "{inside:?}");
    let members = labels(Some(inside[0].1));
    let names: Vec<&str> = members.iter().map(|(l, _)| l.as_str()).collect();
    assert_eq!(names, ["Name", "Order()", "CompareTo()"], "{members:?}");
}

/// What the curated query colours (first-match), each word's first place.
#[test]
fn highlights() {
    let (rope, doc) = doc();
    let mut all = Vec::new();
    for (row, spans) in doc
        .highlight_lines(&rope, 0..rope.len_lines())
        .iter()
        .enumerate()
    {
        let line = rope.line(row).to_string();
        for s in spans {
            all.push((
                line[s.bytes.clone()].to_string(),
                doc.grammar().capture_names()[s.capture as usize].to_string(),
            ));
        }
    }
    let cap = |t: &str| all.iter().find(|(x, _)| x == t).map(|(_, c)| c.as_str());
    assert_eq!(
        cap("/// An order."),
        Some("comment.documentation"),
        "{all:?}"
    );
    assert_eq!(cap("Serializable"), Some("annotation"), "{all:?}");
    assert_eq!(cap("public"), Some("keyword"), "{all:?}");
    assert_eq!(cap("Order"), Some("type"), "{all:?}");
    assert_eq!(cap("T"), Some("type.parameter"), "{all:?}");
    assert_eq!(cap("IComparable"), Some("type"), "{all:?}");
    assert_eq!(cap("MAX_ITEMS"), Some("field"), "a constant field: {all:?}");
    assert_eq!(cap("_items"), Some("field"), "{all:?}");
    assert_eq!(cap("Name"), Some("property"), "{all:?}");
    assert_eq!(cap("init"), Some("keyword"), "{all:?}");
    assert_eq!(cap("CompareTo"), Some("function"), "{all:?}");
    assert_eq!(cap("var"), Some("keyword"), "{all:?}");
    assert_eq!(cap("WriteLine"), Some("function"), "{all:?}");
    assert_eq!(
        cap("{"),
        Some("punctuation.special"),
        "an interpolation's: {all:?}"
    );
    assert_eq!(cap("int"), Some("keyword"), "{all:?}");
    assert_eq!(cap("Open"), Some("constant"), "{all:?}");
    assert_eq!(cap("name"), Some("variable.parameter"), "{all:?}");
}

/// Roots: the nearest solution's folder, else project's; Roslyn's server
/// is sent the solution, else the projects (build output skipped).
#[test]
fn roots_and_what_the_server_opens() {
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap()
        .as_nanos();
    let dir = std::env::temp_dir().join(format!("oxide-cs-{nanos}"));
    let app = dir.join("src/App");
    std::fs::create_dir_all(app.join("obj")).unwrap();
    std::fs::write(app.join("App.csproj"), "<Project/>").unwrap();
    std::fs::write(app.join("obj/Stale.csproj"), "<Project/>").unwrap();
    std::fs::write(app.join("Program.cs"), "").unwrap();
    assert_eq!(dotnet_root(&app.join("Program.cs")), Some(app.clone()));
    let open = open_at(&dir);
    assert_eq!(open.len(), 1);
    assert_eq!(open[0].0, "project/open");
    let projects = open[0].1["projects"].as_array().unwrap();
    assert_eq!(projects.len(), 1, "obj skipped: {projects:?}");
    assert!(
        projects[0]
            .as_str()
            .unwrap()
            .ends_with("src/App/App.csproj")
    );
    std::fs::write(dir.join("Shop.slnx"), "<Solution/>").unwrap();
    assert_eq!(dotnet_root(&app.join("Program.cs")), Some(dir.clone()));
    let open = open_at(&dir);
    assert_eq!(open[0].0, "solution/open");
    assert!(
        open[0].1["solution"]
            .as_str()
            .unwrap()
            .ends_with("Shop.slnx")
    );
    std::fs::remove_dir_all(dir).unwrap();
}

/// What the gutter runs: `static Main`, top-level statements, test
/// methods by their attributes (any framework) and their classes, with
/// the class's full name.
#[test]
fn runnables() {
    let text = r#"namespace App.Tests
{
    public class OrderTests
    {
        [Fact]
        public void Adds() { }

        [Xunit.Theory, InlineData(1)]
        public void Positive(int n) { }

        public void Helper() { }

        public class Nested
        {
            [TestMethod]
            public void Inner() { }
        }
    }

    static class Program
    {
        static void Main(string[] args) { }
    }
}
"#;
    let found = runnables::find(Path::new("/p/OrderTests.cs"), text);
    let got: Vec<(usize, String)> = found
        .iter()
        .map(|r| {
            (
                r.line,
                match &r.kind {
                    oxide_workbench::language::RunnableKind::Main => "main".to_string(),
                    oxide_workbench::language::RunnableKind::Command { command } => command.clone(),
                    oxide_workbench::language::RunnableKind::Entry { name } => name.clone(),
                    oxide_workbench::language::RunnableKind::Test { path } => path.join("::"),
                    oxide_workbench::language::RunnableKind::TestGroup { path } => {
                        format!("group {}", path.join("::"))
                    }
                },
            )
        })
        .collect();
    assert_eq!(
        got,
        [
            (2, "group App.Tests.OrderTests".to_string()),
            (4, "App.Tests.OrderTests::Adds".to_string()),
            (7, "App.Tests.OrderTests::Positive".to_string()),
            (12, "group App.Tests.OrderTests+Nested".to_string()),
            (14, "App.Tests.OrderTests+Nested::Inner".to_string()),
            (21, "main".to_string()),
        ]
    );
    // Top-level statements and a file-scoped namespace.
    let top = runnables::find(
        Path::new("/p/Program.cs"),
        "using System;\n\nConsole.WriteLine(1);\n",
    );
    assert_eq!(top.len(), 1);
    assert_eq!(top[0].line, 2);
    let scoped = runnables::find(
        Path::new("/p/T.cs"),
        "namespace A.B;\n\npublic class T\n{\n    [Test]\n    public void X() { }\n}\n",
    );
    assert!(matches!(
        &scoped[1].kind,
        oxide_workbench::language::RunnableKind::Test { path } if path.join("::") == "A.B.T::X"
    ));
}
