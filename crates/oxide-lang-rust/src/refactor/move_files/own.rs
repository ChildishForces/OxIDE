//! OxIDE's own tests of moving files, beyond intellij-rust's.

use super::harness::{check_cant_move, check_cant_move_in, check_exact, check_product};

/// As RustRover runs (the unused import inspection on): the old parent
/// loses the import the move left unused (its use made the declaration
/// `pub` first); the moved file keeps its own unused one, as the move
/// didn't touch it.
#[test]
fn unused_imports_where_the_move_touched_them() {
    check_product(
        &["mod1/foo.rs"],
        "mod2",
        r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        use foo::func;
        mod foo;
        pub fn g() {}
    //- mod2/mod.rs
    //- mod1/foo.rs
        use std::fmt::Write;

        pub fn func() {}
    "#,
        r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        pub fn g() {}
    //- mod2/mod.rs
        pub mod foo;
    //- mod2/foo.rs
        use std::fmt::Write;

        pub fn func() {}
    "#,
    );
}

/// A file goes back out as it was: no line break added at its end, a
/// raw string's lines untouched, a submodule's file too.
#[test]
fn texts_kept_exactly() {
    check_exact(
        &["a/foo.rs"],
        "b",
        &[
            ("main.rs", "mod a;\nmod b;\n"),
            ("a/mod.rs", "mod foo;\n"),
            ("b/mod.rs", ""),
            (
                "a/foo.rs",
                "mod inner;\nconst S: &str = r\"x\n  y\nz\";\n\n    \nfn f() {}",
            ),
            ("a/foo/inner.rs", "pub fn i() {}\n"),
        ],
        &[
            ("a/mod.rs", ""),
            ("b/mod.rs", "mod foo;\n"),
            (
                "b/foo.rs",
                "mod inner;\nconst S: &str = r\"x\n  y\nz\";\n\n    \nfn f() {}",
            ),
            ("b/foo/inner.rs", "pub fn i() {}\n"),
        ],
    );
}

/// A module declared with `#[path]` isn't moved as a module (the
/// plugin's `canBeMoved`): it moves as any file does.
#[test]
fn path_attribute_is_a_plain_move() {
    check_cant_move(
        &["other.rs"],
        "mod2",
        r#"
    //- main.rs
        #[path = "other.rs"]
        mod foo;
        mod mod2;
    //- mod2/mod.rs
    //- other.rs
        pub fn func() {}
    "#,
    );
}

/// A 2015 edition package's modules aren't moved as modules (the plugin's
/// `canBeMoved`, `isAtLeastEdition2018`; D-649): they move as any file.
/// No `edition` at all is 2015, as Cargo has it.
#[test]
fn edition_2015_is_a_plain_move() {
    let before = r#"
    //- main.rs
        mod mod1;
        mod mod2;
    //- mod1/mod.rs
        mod foo;
    //- mod2/mod.rs
    //- mod1/foo.rs
        pub fn func() {}
    "#;
    for manifest in [
        "[package]\nname = \"p\"\nedition = \"2015\"\n",
        "[package]\nname = \"p\"\n",
    ] {
        check_cant_move_in(Some(manifest), &["mod1/foo.rs"], "mod2", before);
    }
}

/// The edition read as Cargo does (D-649): the package's, the
/// workspace's when it inherits it, else 2015.
#[test]
fn editions_are_read_as_cargo_does() {
    let dir = std::env::temp_dir().join(format!(
        "oxide-ed-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("member")).unwrap();
    std::fs::write(
        dir.join("Cargo.toml"),
        "[workspace]\nmembers = [\"member\"]\n\n[workspace.package]\nedition = \"2024\"\n",
    )
    .unwrap();
    let ed = |m: &str| {
        std::fs::write(dir.join("member/Cargo.toml"), m).unwrap();
        crate::refactor::model::package_edition(&dir.join("member"))
    };
    assert_eq!(
        ed("[package]\nname = \"m\"\nedition.workspace = true\n"),
        2024
    );
    assert_eq!(
        ed("[package]\nname = \"m\"\nedition = { workspace = true }\n"),
        2024
    );
    assert_eq!(ed("[package]\nname = \"m\"\nedition = \"2018\"\n"), 2018);
    assert_eq!(ed("[package]\nname = \"m\"\n"), 2015);
    let _ = std::fs::remove_dir_all(&dir);
}

/// File references follow the move (D-649), as IntelliJ's file move keeps
/// intellij-rust's `#[path]` and `include*!` references: in the moved
/// file, each still names the file it named (relative to its new folder);
/// another file's naming the moved one names it where it went.
#[test]
fn file_references_follow() {
    check_product(
        &["mod1/foo.rs"],
        "mod2",
        r#"
    //- main.rs
        mod mod1;
        mod mod2;
        const SRC: &str = include_str!("mod1/foo.rs");
    //- mod1/mod.rs
        mod foo;
    //- mod2/mod.rs
    //- mod1/foo.rs
        #[path = "helper.rs"]
        mod helper;
        const DATA: &str = include_str!("data.txt");
        const SAME: &str = include_str!("../main.rs");
    //- mod1/helper.rs
        pub fn h() {}
    //- mod1/data.txt
        x
    "#,
        r#"
    //- main.rs
        mod mod1;
        mod mod2;
        const SRC: &str = include_str!("mod2/foo.rs");
    //- mod1/mod.rs
    //- mod2/mod.rs
        mod foo;
    //- mod2/foo.rs
        #[path = "../mod1/helper.rs"]
        mod helper;
        const DATA: &str = include_str!("../mod1/data.txt");
        const SAME: &str = include_str!("../main.rs");
    //- mod1/helper.rs
        pub fn h() {}
    //- mod1/data.txt
        x
    "#,
    );
}

/// Any other move (D-649): a data file moved as any file is, the
/// package's `include_str!` naming it follows; a `#[path]`-declared
/// module's file moved, its declaration follows.
#[test]
fn file_references_follow_a_plain_move() {
    let dir = std::env::temp_dir().join(format!(
        "oxide-fr-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(dir.join("src/data")).unwrap();
    std::fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"p\"\nedition = \"2021\"\n",
    )
    .unwrap();
    std::fs::write(
        dir.join("src/main.rs"),
        "#[path = \"other.rs\"]\nmod foo;\nconst A: &str = include_str!(\"data/a.txt\");\n",
    )
    .unwrap();
    std::fs::write(dir.join("src/data/a.txt"), "x").unwrap();
    std::fs::write(dir.join("src/other.rs"), "").unwrap();
    let read = |p: &std::path::Path| std::fs::read_to_string(p).ok();
    let src = dir.join("src");
    let out = super::file_refs_after(
        &[
            (src.join("data/a.txt"), src.join("b.txt")),
            (src.join("other.rs"), src.join("data/other.rs")),
        ],
        &read,
    );
    assert_eq!(
        out,
        [(
            src.join("main.rs"),
            "#[path = \"data/other.rs\"]\nmod foo;\nconst A: &str = include_str!(\"b.txt\");\n"
                .to_string()
        )]
    );
    let _ = std::fs::remove_dir_all(&dir);
}
