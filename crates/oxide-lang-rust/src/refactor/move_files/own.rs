//! OxIDE's own tests of moving files, beyond intellij-rust's.

use super::harness::{check_cant_move, check_exact, check_product};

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
