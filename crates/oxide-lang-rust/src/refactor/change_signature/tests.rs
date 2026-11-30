//! intellij-rust's `RsChangeSignatureTest` (MIT), ported: the same code
//! before and after, the same configuration changes. Where the plugin
//! resolved names itself, the harness here plays the language server: a
//! usage is an identifier naming the function (not another item's name),
//! an implementation is a trait impl's method of that name, and code under
//! `#[cfg(not(intellij_rust))]` is inactive (the tests' mock cfg).
//!
//! The plugin's tests importing a parameter's or return type's
//! type picked from another module (the plugin's type fields resolved
//! completions; OxIDE's are text, and auto-import adds what's unresolved).

use super::*;
use oxide_workbench::language::SignatureChange;

/// Lines without their common indentation, the first and last blank
/// ones dropped (Kotlin's `trimIndent`).
fn dedent(s: &str) -> String {
    let lines: Vec<&str> = s.lines().collect();
    let start = lines.iter().position(|l| !l.trim().is_empty()).unwrap_or(0);
    let end = lines
        .iter()
        .rposition(|l| !l.trim().is_empty())
        .map_or(0, |i| i + 1);
    let lines = &lines[start..end];
    let indent = lines
        .iter()
        .filter(|l| !l.trim().is_empty())
        .map(|l| l.len() - l.trim_start().len())
        .min()
        .unwrap_or(0);
    let mut out: Vec<String> = lines
        .iter()
        .map(|l| {
            if l.len() >= indent {
                l[indent..].to_string()
            } else {
                String::new()
            }
        })
        .collect();
    out.push(String::new());
    out.join("\n")
}

struct Case {
    _dir: PathBuf,
    path: PathBuf,
    text: String,
    at: usize,
}

fn case(src: &str) -> Case {
    use std::sync::atomic::{AtomicUsize, Ordering};
    static N: AtomicUsize = AtomicUsize::new(0);
    let dir = std::env::temp_dir().join(format!(
        "oxide-cs-{:?}-{}",
        std::thread::current().id(),
        N.fetch_add(1, Ordering::Relaxed)
    ));
    std::fs::create_dir_all(dir.join("src")).unwrap();
    std::fs::write(
        dir.join("Cargo.toml"),
        "[package]\nname = \"test-package\"\n",
    )
    .unwrap();
    let mut text = dedent(src);
    let at = text.find("/*caret*/").expect("a caret");
    text = text.replacen("/*caret*/", "", 1);
    let path = dir.join("src/main.rs");
    std::fs::write(&path, &text).unwrap();
    Case {
        _dir: dir,
        path,
        text,
        at,
    }
}

/// The function: at the caret, or a call's callee by name; an
/// implementation's trait method (Yes).
fn function(text: &str, at: usize) -> Result<usize, String> {
    let caret = || "The caret should be positioned at a function or method".to_string();
    let at = match target(text, at).ok_or_else(caret)? {
        SigTarget::Function(n) => n,
        SigTarget::Call(c) => {
            let tree = parse(text).unwrap();
            let name = tree.root_node().descendant_for_byte_range(c, c).unwrap();
            let name = txt(text, name).to_string();
            declarations(text, &name)
                .first()
                .copied()
                .ok_or_else(caret)?
        }
    };
    let info = read(text, at).ok_or_else(caret)?;
    if info.implements.is_some() {
        let tree = parse(text).unwrap();
        for d in declarations(text, &info.config.name) {
            let f = function_at(&tree, d).unwrap();
            if f.parent()
                .and_then(|l| l.parent())
                .is_some_and(|o| o.kind() == "trait_item")
            {
                return Ok(d);
            }
        }
    }
    Ok(at)
}

/// The names' bytes of the functions called `name`.
fn declarations(text: &str, name: &str) -> Vec<usize> {
    let tree = parse(text).unwrap();
    let mut out = Vec::new();
    let mut stack = vec![tree.root_node()];
    while let Some(n) = stack.pop() {
        if is_fn(&n)
            && let Some(nm) = n.child_by_field_name("name")
            && txt(text, nm) == name
        {
            out.push(nm.start_byte());
        }
        let mut c = n.walk();
        stack.extend(n.children(&mut c));
    }
    out.sort();
    out
}

/// The usages of `name`: identifiers naming it that aren't items' own
/// names.
fn usages(text: &str, name: &str) -> Vec<Range<usize>> {
    let tree = parse(text).unwrap();
    let mut out = Vec::new();
    let mut stack = vec![tree.root_node()];
    while let Some(n) = stack.pop() {
        if matches!(n.kind(), "identifier" | "field_identifier") && txt(text, n) == name {
            let own_name = n.parent().is_some_and(|p| {
                p.kind().ends_with("_item") && p.child_by_field_name("name") == Some(n)
                    || p.kind() == "function_signature_item"
            });
            if !own_name {
                out.push(n.byte_range());
            }
        }
        let mut c = n.walk();
        stack.extend(n.children(&mut c));
    }
    out.sort_by_key(|r| r.start);
    out
}

/// A trait method's implementations: trait impls' methods of its name.
fn implementations(text: &str, name: &str, at: usize) -> Vec<usize> {
    let tree = parse(text).unwrap();
    declarations(text, name)
        .into_iter()
        .filter(|d| *d != at)
        .filter(|d| {
            function_at(&tree, *d)
                .and_then(|f| f.parent())
                .and_then(|l| l.parent())
                .is_some_and(|o| {
                    o.kind() == "impl_item" && o.child_by_field_name("trait").is_some()
                })
        })
        .collect()
}

/// Items under `#[cfg(not(intellij_rust))]`.
fn inactive(text: &str) -> Vec<Range<usize>> {
    let tree = parse(text).unwrap();
    let mut out = Vec::new();
    let mut stack = vec![tree.root_node()];
    while let Some(n) = stack.pop() {
        if n.kind() == "attribute_item"
            && txt(text, n).contains("cfg(not(intellij_rust))")
            && let Some(next) = n.next_named_sibling()
        {
            out.push(n.start_byte()..next.end_byte());
        }
        let mut c = n.walk();
        stack.extend(n.children(&mut c));
    }
    out
}

/// The change for `src` with the dialog left as `modify` makes it.
fn change_of(
    src: &str,
    modify: impl FnOnce(&mut SignatureConfig),
) -> Result<(Case, SignatureChange), String> {
    let c = case(src);
    let at = function(&c.text, c.at)?;
    let info = read(&c.text, at).unwrap();
    // RustRover's refusal of a disabled parameter.
    let off = inactive(&c.text);
    if info
        .cfg_params
        .iter()
        .any(|a| off.iter().any(|r| r.start <= a.start && a.end <= r.end))
    {
        return Err("Cannot perform refactoring.\nCannot change signature of function with cfg-disabled parameters".into());
    }
    let before = info.config.clone();
    let mut after = before.clone();
    modify(&mut after);
    let name = before.name.clone();
    let impls = if info.in_trait {
        implementations(&c.text, &name, at)
    } else {
        Vec::new()
    };
    let ch = SignatureChange {
        function: (c.path.clone(), c.text.clone(), at),
        impls: impls
            .into_iter()
            .map(|a| (c.path.clone(), c.text.clone(), a))
            .collect(),
        usages: usages(&c.text, &name)
            .into_iter()
            .map(|r| (c.path.clone(), c.text.clone(), r))
            .collect(),
        before,
        after,
        inactive: off.into_iter().map(|r| (c.path.clone(), r)).collect(),
    };
    Ok((c, ch))
}

fn check(before: &str, after: &str, modify: impl FnOnce(&mut SignatureConfig)) {
    let (c, ch) = change_of(before, modify).expect("no error");
    assert!(conflicts(&ch).is_empty(), "conflicts: {:?}", conflicts(&ch));
    let out = change(&ch)
        .into_iter()
        .find(|(p, _)| *p == c.path)
        .map_or(c.text.clone(), |(_, t)| t);
    let expected = dedent(after).replace("/*caret*/", "");
    assert_eq!(
        out, expected,
        "\n--- got ---\n{out}\n--- expected ---\n{expected}"
    );
}

fn check_conflicts(before: &str, expected: &[&str], modify: impl FnOnce(&mut SignatureConfig)) {
    let (_, ch) = change_of(before, modify).expect("no error");
    assert_eq!(conflicts(&ch), expected);
}

fn check_error(before: &str, message: &str) {
    match change_of(before, |_| {}) {
        Err(e) => assert_eq!(e, message),
        Ok(_) => panic!("no error, expected {message}"),
    }
}

fn param(pattern: &str, ty: &str) -> SigParam {
    SigParam {
        origin: None,
        pattern: pattern.into(),
        ty: ty.into(),
        default: String::new(),
    }
}

fn param_default(pattern: &str, ty: &str, default: &str) -> SigParam {
    SigParam {
        default: default.into(),
        ..param(pattern, ty)
    }
}

fn swap(c: &mut SignatureConfig, a: usize, b: usize) {
    c.params.swap(a, b);
}

#[test]
fn unavailable_if_a_parameter_is_cfg_disabled() {
    check_error(
        "fn foo/*caret*/(#[cfg(not(intellij_rust))] a: u32) {}",
        "Cannot perform refactoring.\nCannot change signature of function with cfg-disabled parameters",
    );
}

#[test]
fn unavailable_inside_function() {
    check_error(
        r#"
        fn foo() {
            let a/*caret*/ = 5;
        }
        "#,
        "The caret should be positioned at a function or method",
    );
}

#[test]
fn unavailable_on_unresolved_function_call() {
    check_error(
        r#"
        fn bar(a: u32) {}
        fn baz() {
            bar(foo(/*caret*/));
        }
        "#,
        "The caret should be positioned at a function or method",
    );
}

#[test]
fn available_if_a_parameter_is_cfg_enabled() {
    check(
        "fn foo/*caret*/(#[cfg(intellij_rust)] a: u32) {}",
        "fn bar(#[cfg(intellij_rust)] a: u32) {}",
        |c| c.name = "bar".into(),
    );
}

#[test]
fn do_not_change_anything() {
    let code = r#"
        async unsafe fn foo/*caret*/(a: u32, b: bool) -> u32 { 0 }
        fn bar() {
            unsafe { foo(1, true); }
        }
    "#;
    check(code, code, |_| {});
}

#[test]
fn do_not_change_anything_2() {
    let code = r#"
        mod inner {
            pub struct Struct {}
        }

        fn func/*caret*/(a: inner::Struct) {}
    "#;
    check(code, code, |_| {});
}

#[test]
fn rename_function_reference() {
    check(
        r#"
        fn foo/*caret*/() {}
        fn id<T>(t: T) {}

        fn baz() {
            id(foo)
        }
        "#,
        r#"
        fn bar() {}
        fn id<T>(t: T) {}

        fn baz() {
            id(bar)
        }
        "#,
        |c| c.name = "bar".into(),
    );
}

#[test]
fn rename_function_import() {
    check(
        r#"
        mod bar {
            pub fn foo/*caret*/() {}
        }
        use bar::{foo};
        "#,
        r#"
        mod bar {
            pub fn baz() {}
        }
        use bar::{baz};
        "#,
        |c| c.name = "baz".into(),
    );
}

#[test]
fn rename_function() {
    check("fn foo/*caret*/() {}", "fn bar() {}", |c| {
        c.name = "bar".into()
    });
}

#[test]
fn rename_function_change_usage() {
    check(
        r#"
        fn foo/*caret*/() {}
        fn test() {
            foo()
        }
        "#,
        r#"
        fn bar() {}
        fn test() {
            bar()
        }
        "#,
        |c| c.name = "bar".into(),
    );
}

#[test]
fn rename_function_change_complex_path_usage() {
    check(
        r#"
        mod inner {
            pub fn foo/*caret*/() {}
        }
        fn test() {
            inner::foo()
        }
        "#,
        r#"
        mod inner {
            pub fn bar() {}
        }
        fn test() {
            inner::bar()
        }
        "#,
        |c| c.name = "bar".into(),
    );
}

#[test]
fn rename_method_change_usage() {
    check(
        r#"
        struct S;
        impl S {
            fn foo/*caret*/(&self) {}
        }

        fn test(s: S) {
            s.foo();
        }
        "#,
        r#"
        struct S;
        impl S {
            fn bar(&self) {}
        }

        fn test(s: S) {
            s.bar();
        }
        "#,
        |c| c.name = "bar".into(),
    );
}

#[test]
fn change_visibility() {
    check("pub fn foo/*caret*/() {}", "pub(crate) fn foo() {}", |c| {
        c.visibility = "pub(crate)".into()
    });
}

#[test]
fn remove_visibility() {
    check("pub fn foo/*caret*/() {}", "fn foo() {}", |c| {
        c.visibility = String::new()
    });
}

#[test]
fn add_visibility_with_attribute() {
    check(
        "#[attr]\nfn foo/*caret*/() {}",
        "#[attr]\npub fn foo() {}",
        |c| c.visibility = "pub".into(),
    );
}

#[test]
fn add_visibility_with_comment() {
    check(
        "// comment\nfn foo/*caret*/() {}",
        "// comment\npub fn foo() {}",
        |c| c.visibility = "pub".into(),
    );
}

#[test]
fn add_visibility_with_attribute_and_comment() {
    check(
        "// comment\n#[attr]\nfn foo/*caret*/() {}",
        "// comment\n#[attr]\npub fn foo() {}",
        |c| c.visibility = "pub".into(),
    );
}

#[test]
fn change_return_type() {
    check(
        "fn foo/*caret*/() -> i32 { 0 }",
        "fn foo() -> u32 { 0 }",
        |c| c.ret = "u32".into(),
    );
}

#[test]
fn change_return_type_lifetime() {
    check(
        "fn foo<'a, 'b>/*caret*/(a: &'a u32, b: &'b u32) -> &'a i32 { 0 }",
        "fn foo<'a, 'b>(a: &'a u32, b: &'b u32) -> &'b i32 { 0 }",
        |c| c.ret = "&'b i32".into(),
    );
}

#[test]
fn add_return_type() {
    check("fn foo/*caret*/() {}", "fn foo() -> u32 {}", |c| {
        c.ret = "u32".into()
    });
}

#[test]
fn add_return_type_with_lifetime() {
    check(
        "fn foo/*caret*/<'a>(a: &'a u32) { a }",
        "fn foo<'a>(a: &'a u32) -> &'a u32 { a }",
        |c| c.ret = "&'a u32".into(),
    );
}

#[test]
fn add_return_type_with_default_type_arguments() {
    check(
        "struct S<T, R=u32>(T, R);\nfn foo/*caret*/(s: S<bool>) { unimplemented!() }",
        "struct S<T, R=u32>(T, R);\nfn foo(s: S<bool>) -> S<bool> { unimplemented!() }",
        |c| c.ret = "S<bool>".into(),
    );
}

#[test]
fn remove_return_type() {
    check("fn foo/*caret*/() -> u32 { 0 }", "fn foo() { 0 }", |c| {
        c.ret = "()".into()
    });
}

#[test]
fn remove_return_type_without_block() {
    check(
        r#"
        trait Trait {
            fn foo/*caret*/() -> i32;
        }
        "#,
        r#"
        trait Trait {
            fn foo() -> u32;
        }
        "#,
        |c| c.ret = "u32".into(),
    );
}

#[test]
fn remove_only_parameter() {
    check(
        r#"
        fn foo/*caret*/(a: u32) {
            let c = a;
        }
        fn bar() {
            foo(0);
        }
        "#,
        r#"
        fn foo() {
            let c = a;
        }
        fn bar() {
            foo();
        }
        "#,
        |c| {
            c.params.remove(0);
        },
    );
}

#[test]
fn remove_first_parameter() {
    check(
        r#"
        fn foo/*caret*/(a: u32, b: u32) {
            let c = a;
        }
        fn bar() {
            foo(0, 1);
        }
        "#,
        r#"
        fn foo(b: u32) {
            let c = a;
        }
        fn bar() {
            foo(1);
        }
        "#,
        |c| {
            c.params.remove(0);
        },
    );
}

#[test]
fn remove_middle_parameter() {
    check(
        r#"
        fn foo/*caret*/(a: u32, b: u32, c: u32) {
            let c = a;
        }
        fn bar() {
            foo(0, 1, 2);
        }
        "#,
        r#"
        fn foo(a: u32, c: u32) {
            let c = a;
        }
        fn bar() {
            foo(0, 2);
        }
        "#,
        |c| {
            c.params.remove(1);
        },
    );
}

#[test]
fn remove_last_parameter() {
    check(
        r#"
        fn foo/*caret*/(a: u32, b: u32) {}
        fn bar() {
            foo(0, 1);
        }
        "#,
        r#"
        fn foo(a: u32) {}
        fn bar() {
            foo(0);
        }
        "#,
        |c| {
            c.params.pop();
        },
    );
}

#[test]
fn remove_last_parameter_multiline() {
    check(
        r#"
        fn foo/*caret*/(
            a: u32,
            b: u32,
        ) {}
        fn bar() {
            foo(
                0,
                1
            );
        }
        "#,
        r#"
        fn foo(a: u32) {}
        fn bar() {
            foo(0);
        }
        "#,
        |c| {
            c.params.pop();
        },
    );
}

#[test]
fn remove_last_method_parameter_multiline() {
    check(
        r#"
        struct S;
        impl S {
            fn foo/*caret*/(
                &self,
                a: u32,
            ) {}
        }
        fn bar(s: S) {
            s.foo(
                0,
            );
        }
        "#,
        r#"
        struct S;
        impl S {
            fn foo(&self) {}
        }
        fn bar(s: S) {
            s.foo();
        }
        "#,
        |c| {
            c.params.pop();
        },
    );
}

#[test]
fn remove_parameter_trailing_comma() {
    check(
        "fn foo/*caret*/(a: u32, b: u32,) {}",
        "fn foo(a: u32) {}",
        |c| {
            c.params.pop();
        },
    );
}

#[test]
fn remove_method_parameter_trailing_comma() {
    check(
        "struct S;\nimpl S {\n    fn foo/*caret*/(&self, a: u32, b: u32,) {}\n}",
        "struct S;\nimpl S {\n    fn foo(&self, a: u32) {}\n}",
        |c| {
            c.params.pop();
        },
    );
}

#[test]
fn remove_last_parameter_trailing_comma() {
    check("fn foo/*caret*/(a: u32,) {}", "fn foo() {}", |c| {
        c.params.clear()
    });
}

#[test]
fn remove_last_method_parameter_trailing_comma() {
    check(
        "struct S;\nimpl S {\n    fn foo/*caret*/(&self, a: u32,) {}\n}",
        "struct S;\nimpl S {\n    fn foo(&self) {}\n}",
        |c| c.params.clear(),
    );
}

#[test]
fn add_only_parameter() {
    check(
        "fn foo/*caret*/() {}\nfn bar() {\n    foo();\n}",
        "fn foo(a: u32) {}\nfn bar() {\n    foo();\n}",
        |c| c.params.push(param("a", "u32")),
    );
}

#[test]
fn add_last_parameter() {
    check(
        "fn foo/*caret*/(a: u32) {}\nfn bar() {\n    foo(0);\n}",
        "fn foo(a: u32, b: u32) {}\nfn bar() {\n    foo(0, );\n}",
        |c| c.params.push(param("b", "u32")),
    );
}

#[test]
fn add_parameter_in_the_middle_multiline() {
    check(
        r#"
        fn foo/*caret*/(
            a: u32,
            c: u32,
        ) {}
        fn bar() {
            foo(
                0,
                1,
            );
        }
        "#,
        r#"
        fn foo(
            a: u32,
            b: u32,
            c: u32,
        ) {}
        fn bar() {
            foo(
                0,
                ,
                1,
            );
        }
        "#,
        |c| c.params.insert(1, param("b", "u32")),
    );
}

#[test]
fn add_multiple_parameters() {
    check(
        "fn foo/*caret*/(a: u32) {}\nfn bar() {\n    foo(0);\n}",
        "fn foo(a: u32, b: u32, c: u32) {}\nfn bar() {\n    foo(0, , );\n}",
        |c| {
            c.params.push(param("b", "u32"));
            c.params.push(param("c", "u32"));
        },
    );
}

#[test]
fn add_parameter_with_lifetime() {
    check(
        "fn foo/*caret*/<'a>(a: &'a u32) {}",
        "fn foo<'a>(a: &'a u32, b: &'a u32) {}",
        |c| c.params.push(param("b", "&'a u32")),
    );
}

#[test]
fn add_parameter_with_default_type_arguments() {
    check(
        "struct S<T, R=u32>(T, R);\nfn foo/*caret*/(a: S<bool>) { unimplemented!() }",
        "struct S<T, R=u32>(T, R);\nfn foo(a: S<bool>, b: S<bool>) { unimplemented!() }",
        |c| c.params.push(param("b", "S<bool>")),
    );
}

#[test]
fn add_parameter_to_method() {
    check(
        "struct S;\nimpl S {\n    fn foo/*caret*/(&self) {}\n}\nfn bar(s: S) {\n    s.foo();\n}",
        "struct S;\nimpl S {\n    fn foo(&self, a: u32) {}\n}\nfn bar(s: S) {\n    s.foo();\n}",
        |c| c.params.push(param("a", "u32")),
    );
}

#[test]
fn add_only_parameter_with_default_value() {
    check(
        "fn foo/*caret*/() {}\nfn bar() {\n    foo();\n}",
        "fn foo(a: u32) {}\nfn bar() {\n    foo(10);\n}",
        |c| c.params.push(param_default("a", "u32", "10")),
    );
}

#[test]
fn add_last_parameter_with_default_value() {
    check(
        "fn foo/*caret*/(a: u32) {}\nfn bar() {\n    foo(0);\n}",
        "fn foo(a: u32, b: u32) {}\nfn bar() {\n    foo(0, 10);\n}",
        |c| c.params.push(param_default("b", "u32", "10")),
    );
}

// The plugin's type-import tests (D-648). Its fields hold a type
// resolved where it was picked (`referToType`); OxIDE's hold text: a name
// that resolves to one type in the crate is imported as written, and one
// picked from the type field's completion is recorded in `imports`.

#[test]
fn import_return_type_in_different_module() {
    check(
        r#"
        mod foo {
            pub struct S;
        }
        mod bar {
            fn baz/*caret*/() {}
        }
        "#,
        r#"
        mod foo {
            pub struct S;
        }
        mod bar {
            use crate::foo::S;

            fn baz() -> S {}
        }
        "#,
        |c| c.ret = "S".into(),
    );
}

#[test]
fn dont_import_return_type_when_used_absolute_path() {
    check(
        r#"
        mod foo {
            pub struct S;
        }
        mod bar {
            fn func/*caret*/() {}
        }
        "#,
        r#"
        mod foo {
            pub struct S;
        }
        mod bar {
            fn func() -> crate::foo::S {}
        }
        "#,
        |c| c.ret = "crate::foo::S".into(),
    );
}

#[test]
fn import_new_parameter_type_in_different_module() {
    check(
        r#"
        mod foo {
            pub struct S;
        }
        mod bar {
            fn baz/*caret*/() {}
        }
        "#,
        r#"
        mod foo {
            pub struct S;
        }
        mod bar {
            use crate::foo::S;

            fn baz(s: S) {}
        }
        "#,
        |c| c.params.push(param("s", "S")),
    );
}

#[test]
fn import_changed_parameter_type_in_different_module() {
    check(
        r#"
        mod foo {
            pub struct S;
        }
        mod bar {
            fn baz/*caret*/(s: u32) {}
        }
        "#,
        r#"
        mod foo {
            pub struct S;
        }
        mod bar {
            use crate::foo::S;

            fn baz(s: S) {}
        }
        "#,
        |c| c.params[0].ty = "S".into(),
    );
}

#[test]
fn do_not_import_default_type_arguments() {
    // `Vec` picked from the field's list: foo's, not the prelude's.
    check(
        r#"
        mod foo {
            pub struct S;
            pub struct Vec<T = S>(T);

            fn bar(t: Vec) {}
        }

        fn bar/*caret*/() {}
        "#,
        r#"
        use crate::foo::Vec;

        mod foo {
            pub struct S;
            pub struct Vec<T = S>(T);

            fn bar(t: Vec) {}
        }

        fn bar(a: Vec) -> Vec {}
        "#,
        |c| {
            c.params.push(param("a", "Vec"));
            c.ret = "Vec".into();
            c.imports.push("crate::foo::Vec".into());
        },
    );
}

#[test]
fn import_aliased_type() {
    check(
        r#"
        mod foo {
            pub struct S;
            pub type Foo = S;

            fn bar(t: Foo) {}
        }

        fn bar/*caret*/() {}
        "#,
        r#"
        use crate::foo::Foo;

        mod foo {
            pub struct S;
            pub type Foo = S;

            fn bar(t: Foo) {}
        }

        fn bar(a: Foo) -> Foo {}
        "#,
        |c| {
            c.params.push(param("a", "Foo"));
            c.ret = "Foo".into();
        },
    );
}

/// The type fields' completion (D-648): primitives and the prelude's
/// types, those in scope (no path), and the crate's others by the path
/// they'd be imported by; by the start of their names, any case.
#[test]
fn type_fields_complete_types_with_their_imports() {
    let c = case(
        r#"
        mod foo {
            pub struct Spam;
            struct Hidden;
        }
        mod bar {
            pub enum Span {}
            fn f/*caret*/() {}
        }
        "#,
    );
    let at = function(&c.text, c.at).unwrap();
    let got = |prefix: &str| -> Vec<(String, Option<String>)> {
        type_candidates(&c.path, &c.text, at, prefix)
            .into_iter()
            .map(|t| (t.name, t.path))
            .collect()
    };
    assert_eq!(
        got("sp"),
        [
            ("Spam".to_string(), Some("crate::foo::Spam".to_string())),
            ("Span".to_string(), None),
        ]
    );
    assert_eq!(got("u3"), [("u32".to_string(), None)]);
    assert!(got("Vec").iter().any(|t| t.0 == "Vec" && t.1.is_none()));
    assert!(got("Hid").is_empty(), "private elsewhere: not offered");
}

#[test]
fn ambiguous_name_isnt_imported_unless_picked() {
    // Two `S`s and nothing picked: left for the language server's quick
    // fix, as a name the field didn't resolve.
    check(
        r#"
        mod a {
            pub struct S;
        }
        mod b {
            pub struct S;
        }
        fn f/*caret*/() {}
        "#,
        r#"
        mod a {
            pub struct S;
        }
        mod b {
            pub struct S;
        }
        fn f() -> S {}
        "#,
        |c| c.ret = "S".into(),
    );
}

#[test]
fn import_default_value_type() {
    check(
        r#"
        mod foo {
            pub struct S(u32);
            pub fn bar/*caret*/(a: u32) {}
        }

        fn baz() {
            foo::bar(0);
        }
        "#,
        r#"
        use crate::foo::S;

        mod foo {
            pub struct S(u32);
            pub fn bar(a: u32, b: S) {}
        }

        fn baz() {
            foo::bar(0, S(1));
        }
        "#,
        |c| c.params.push(param_default("b", "S", "S(1)")),
    );
}

#[test]
fn dont_import_default_value_type_from_current_module() {
    check(
        r#"
        mod foo {
            pub fn bar/*caret*/() {}
        }

        const S: i32 = 0;
        fn baz() {
            foo::bar();
        }
        "#,
        r#"
        mod foo {
            pub fn bar(a: i32) {}
        }

        const S: i32 = 0;
        fn baz() {
            foo::bar(S);
        }
        "#,
        |c| c.params.push(param_default("a", "i32", "S")),
    );
}

#[test]
fn import_default_value_type_inside_path() {
    check(
        r#"
        mod foo {
            pub enum Option<T> {
                Some(T),
                None
            }

            pub struct S1<T>(pub Option<T>);
            pub struct S2;
            pub fn bar/*caret*/(a: u32) {}
        }

        fn baz() {
            foo::bar(0);
        }
        "#,
        r#"
        use crate::foo::{Option, S1, S2};

        mod foo {
            pub enum Option<T> {
                Some(T),
                None
            }

            pub struct S1<T>(pub Option<T>);
            pub struct S2;
            pub fn bar(a: u32, b: S1<S2>) {}
        }

        fn baz() {
            foo::bar(0, S1::<S2>(Option::None));
        }
        "#,
        |c| {
            c.params
                .push(param_default("b", "S1<S2>", "S1::<S2>(Option::None)"))
        },
    );
}

#[test]
fn swap_parameters() {
    check(
        "fn foo/*caret*/(a: u32, b: u32) {}\nfn bar() {\n    foo(0, 1);\n}",
        "fn foo(b: u32, a: u32) {}\nfn bar() {\n    foo(1, 0);\n}",
        |c| swap(c, 0, 1),
    );
}

#[test]
fn swap_method_parameters() {
    check(
        "struct S;\nimpl S {\n    fn foo/*caret*/(&self, a: u32, b: u32) {}\n}\nfn bar(s: S) {\n    s.foo(0, 1);\n}",
        "struct S;\nimpl S {\n    fn foo(&self, b: u32, a: u32) {}\n}\nfn bar(s: S) {\n    s.foo(1, 0);\n}",
        |c| swap(c, 0, 1),
    );
}

#[test]
fn remove_only_method_parameter() {
    check(
        "struct S;\nimpl S {\n    fn foo/*caret*/(&self, a: u32) {}\n}\nfn bar(s: S) {\n    S::foo(&s, 0);\n}",
        "struct S;\nimpl S {\n    fn foo(&self) {}\n}\nfn bar(s: S) {\n    S::foo(&s);\n}",
        |c| c.params.clear(),
    );
}

#[test]
fn swap_method_parameters_ufcs() {
    check(
        "struct S;\nimpl S {\n    fn foo/*caret*/(&self, a: u32, b: u32) {}\n}\nfn bar(s: S) {\n    S::foo(&s, 0, 1);\n}",
        "struct S;\nimpl S {\n    fn foo(&self, b: u32, a: u32) {}\n}\nfn bar(s: S) {\n    S::foo(&s, 1, 0);\n}",
        |c| swap(c, 0, 1),
    );
}

#[test]
fn add_method_parameter_ufcs() {
    check(
        "struct S;\nimpl S {\n    fn foo/*caret*/(&self) {}\n}\nfn bar(s: S) {\n    S::foo(&s);\n}",
        "struct S;\nimpl S {\n    fn foo(&self, a: u32) {}\n}\nfn bar(s: S) {\n    S::foo(&s, );\n}",
        |c| c.params.push(param("a", "u32")),
    );
}

#[test]
fn delete_method_parameter_ufcs() {
    check(
        "struct S;\nimpl S {\n    fn foo/*caret*/(&self, a: u32, b: u32) {}\n}\nfn bar(s: S) {\n    S::foo(&s, 0, 1);\n}",
        "struct S;\nimpl S {\n    fn foo(&self, b: u32) {}\n}\nfn bar(s: S) {\n    S::foo(&s, 1);\n}",
        |c| {
            c.params.remove(0);
        },
    );
}

#[test]
fn swap_parameters_with_comments() {
    check(
        "fn foo/*caret*/( /*a0*/ a /*a1*/ : u32 /*a2*/ , /*b0*/ b: u32 /*b1*/ ) {}\nfn bar() {\n    foo(0, 1);\n}",
        "fn foo(/*b0*/ b: u32 /*b1*/, /*a0*/ a /*a1*/ : u32 /*a2*/) {}\nfn bar() {\n    foo(1, 0);\n}",
        |c| swap(c, 0, 1),
    );
}

#[test]
fn swap_arguments_with_comments() {
    check(
        "fn foo/*caret*/(a: u32, b: u32) {}\nfn bar() {\n    foo( /*a0*/ 0 /*a1*/  /*a2*/ , /*b0*/ 1 /*b1*/ );\n}",
        "fn foo(b: u32, a: u32) {}\nfn bar() {\n    foo(/*b0*/ 1 /*b1*/, /*a0*/ 0 /*a1*/  /*a2*/);\n}",
        |c| swap(c, 0, 1),
    );
}

#[test]
fn multiple_move() {
    check(
        "fn foo/*caret*/(a: u32, b: u32, c: u32) {}\nfn bar() {\n    foo(0, 1, 2);\n}",
        "fn foo(b: u32, c: u32, a: u32) {}\nfn bar() {\n    foo(1, 2, 0);\n}",
        |c| {
            swap(c, 0, 1);
            swap(c, 1, 2);
        },
    );
}

#[test]
fn swap_back() {
    let code = "fn foo/*caret*/(a: u32, b: u32, c: u32) {}\nfn bar() {\n    foo(0, 1, 2);\n}";
    check(code, code, |c| {
        swap(c, 0, 1);
        swap(c, 1, 0);
    });
}

#[test]
fn move_and_add_parameter() {
    check(
        "fn foo/*caret*/(a: u32, b: u32) {}\nfn bar() {\n    foo(0, 1);\n}",
        "fn foo(b: u32, a: u32) {}\nfn bar() {\n    foo(1, );\n}",
        |c| {
            c.params[0] = c.params[1].clone();
            c.params[1] = param("a", "u32");
        },
    );
}

#[test]
fn rename_parameter_ident_with_ident() {
    check(
        "fn foo/*caret*/(a: u32) {\n    let _ = a;\n    let _ = a + 1;\n}",
        "fn foo(b: u32) {\n    let _ = b;\n    let _ = b + 1;\n}",
        |c| c.params[0].pattern = "b".into(),
    );
}

#[test]
fn rename_parameter_complex_pat_with_ident() {
    check(
        "fn foo/*caret*/((a, b): (u32, u32)) {\n    let _ = a;\n}",
        "fn foo(x: (u32, u32)) {\n    let _ = a;\n}",
        |c| c.params[0].pattern = "x".into(),
    );
}

#[test]
fn rename_parameter_ident_with_complex_pat() {
    check(
        "fn foo/*caret*/(a: (u32, u32)) {\n    let _ = a;\n}",
        "fn foo((x, y): (u32, u32)) {\n    let _ = a;\n}",
        |c| c.params[0].pattern = "(x, y)".into(),
    );
}

#[test]
fn change_parameter_type() {
    check("fn foo/*caret*/(a: u32) {}", "fn foo(a: i32) {}", |c| {
        c.params[0].ty = "i32".into()
    });
}

#[test]
fn wrong_argument_count() {
    check(
        "fn foo/*caret*/(a: u32) {}\nfn bar() {\n    foo(1, 2, 3)\n}",
        "fn foo() {}\nfn bar() {\n    foo(1, 2, 3)\n}",
        |c| c.params.clear(),
    );
}

#[test]
fn add_async() {
    check(
        "fn foo/*caret*/(a: u32) {}",
        "async fn foo(a: u32) {}",
        |c| c.is_async = true,
    );
}

#[test]
fn remove_async() {
    check(
        "async fn foo/*caret*/(a: u32) {}",
        "fn foo(a: u32) {}",
        |c| c.is_async = false,
    );
}

#[test]
fn add_unsafe() {
    check(
        "fn foo/*caret*/(a: u32) {}",
        "unsafe fn foo(a: u32) {}",
        |c| c.is_unsafe = true,
    );
}

#[test]
fn remove_unsafe() {
    check(
        "unsafe fn foo/*caret*/(a: u32) {}",
        "fn foo(a: u32) {}",
        |c| c.is_unsafe = false,
    );
}

#[test]
fn add_async_unsafe_and_visibility() {
    check(
        "fn foo/*caret*/(a: u32) {}",
        "pub async unsafe fn foo(a: u32) {}",
        |c| {
            c.is_async = true;
            c.is_unsafe = true;
            c.visibility = "pub".into();
        },
    );
}

/// OxIDE's change from the plugin: `unsafe` before `extern`, so the result
/// is Rust (the plugin wrote `extern "C" unsafe fn`).
#[test]
fn add_unsafe_to_extern_fn() {
    check(
        "extern \"C\" fn foo/*caret*/() {}",
        "unsafe extern \"C\" fn foo() {}",
        |c| c.is_unsafe = true,
    );
}

#[test]
fn name_conflict_module() {
    check_conflicts(
        "fn foo/*caret*/() {}\nfn bar() {}",
        &["The name bar conflicts with an existing item in main.rs (in test_package)"],
        |c| c.name = "bar".into(),
    );
}

#[test]
fn name_conflict_impl() {
    check_conflicts(
        "struct S;\n\nimpl S {\n    fn foo/*caret*/() {}\n    fn bar() {}\n}",
        &["The name bar conflicts with an existing item in impl S (in test_package)"],
        |c| c.name = "bar".into(),
    );
}

#[test]
fn name_conflict_trait() {
    check_conflicts(
        "struct S;\ntrait Trait {\n    fn foo/*caret*/();\n    fn bar();\n}",
        &["The name bar conflicts with an existing item in Trait (in test_package)"],
        |c| c.name = "bar".into(),
    );
}

#[test]
fn name_conflict_extern() {
    check_conflicts(
        "extern \"C\" {\n    fn foo/*caret*/();\n    fn bar();\n}",
        &["The name bar conflicts with an existing item in main.rs (in test_package)"],
        |c| c.name = "bar".into(),
    );
}

#[test]
fn visibility_conflict_function_call() {
    check_conflicts(
        "mod foo {\n    pub fn bar/*caret*/() {}\n}\nfn baz() {\n    foo::bar();\n}",
        &["The function will not be visible from test_package after the refactoring"],
        |c| c.visibility = String::new(),
    );
}

#[test]
fn visibility_conflict_method_call() {
    check_conflicts(
        r#"
        mod foo {
            pub struct S;
            impl S {
                pub fn bar/*caret*/(&self) {}
            }
        }
        mod foo2 {
            fn baz(s: super::foo::S) {
                s.bar();
            }
        }
        "#,
        &["The function will not be visible from test_package::foo2 after the refactoring"],
        |c| c.visibility = String::new(),
    );
}

#[test]
fn no_visibility_conflict_module() {
    let code = "mod foo {}\nfn foo/*caret*/() {}";
    check(code, code, |_| {});
}

#[test]
fn no_visibility_conflict_disabled_function() {
    check(
        "fn bar/*caret*/() {}\n\n#[cfg(not(intellij_rust))]\nfn foo() {}",
        "fn foo() {}\n\n#[cfg(not(intellij_rust))]\nfn foo() {}",
        |c| c.name = "foo".into(),
    );
}

#[test]
fn no_visibility_conflict_restricted_mod() {
    check(
        r#"
        mod foo2 {
            mod foo {
                fn bar/*caret*/() {}
            }
            fn baz() {
                foo::bar();
            }
        }
        "#,
        r#"
        mod foo2 {
            mod foo {
                pub(in super) fn bar() {}
            }
            fn baz() {
                foo::bar();
            }
        }
        "#,
        |c| c.visibility = "pub(in super)".into(),
    );
}

const OVERRIDDEN_BEFORE: &str = r#"
    trait Trait {
        fn foo/*trait*/(&self);
    }

    struct S;
    impl Trait for S {
        fn foo/*impl*/(&self) {}
    }

    fn bar1(t: &dyn Trait) {
        t.foo();
    }
    fn bar2(s: S) {
        s.foo();
    }
    fn bar3<T: Trait>(t: &T) {
        t.foo();
    }
"#;

const OVERRIDDEN_AFTER: &str = r#"
    trait Trait {
        fn bar(&self) -> u32;
    }

    struct S;
    impl Trait for S {
        fn bar(&self) -> u32 {}
    }

    fn bar1(t: &dyn Trait) {
        t.bar();
    }
    fn bar2(s: S) {
        s.bar();
    }
    fn bar3<T: Trait>(t: &T) {
        t.bar();
    }
"#;

#[test]
fn change_overridden_methods_and_usages_when_invoked_on_trait() {
    check(
        &OVERRIDDEN_BEFORE
            .replace("/*trait*/", "/*caret*/")
            .replace("/*impl*/", ""),
        OVERRIDDEN_AFTER,
        |c| {
            c.name = "bar".into();
            c.ret = "u32".into();
        },
    );
}

#[test]
fn change_overridden_methods_and_usages_when_invoked_on_impl() {
    check(
        &OVERRIDDEN_BEFORE
            .replace("/*impl*/", "/*caret*/")
            .replace("/*trait*/", ""),
        OVERRIDDEN_AFTER,
        |c| {
            c.name = "bar".into();
            c.ret = "u32".into();
        },
    );
}

#[test]
fn change_called_function() {
    check(
        "fn foo() {}\nfn baz() {\n    foo/*caret*/();\n}",
        "fn foo2() {}\nfn baz() {\n    foo2();\n}",
        |c| c.name = "foo2".into(),
    );
}

#[test]
fn change_nested_called_function() {
    check(
        "fn foo() -> u32 { 0 }\nfn bar(a: u32) {}\nfn baz() {\n    bar(foo(/*caret*/));\n}",
        "fn foo2() -> u32 { 0 }\nfn bar(a: u32) {}\nfn baz() {\n    bar(foo2());\n}",
        |c| c.name = "foo2".into(),
    );
}

#[test]
fn change_called_method() {
    check(
        "struct S;\nimpl S {\n    fn foo(&self) {}\n}\nfn baz(s: S) {\n    s.foo/*caret*/();\n}",
        "struct S;\nimpl S {\n    fn foo2(&self) {}\n}\nfn baz(s: S) {\n    s.foo2();\n}",
        |c| c.name = "foo2".into(),
    );
}

#[test]
fn add_self_parameter_to_function() {
    // The dialog refuses a `self` row; past it, nothing goes in its place.
    let (_, ch) = change_of("fn foo/*caret*/(a: u32) {}", |c| {
        c.params.push(param("self", "u32"))
    })
    .unwrap();
    assert_eq!(
        validate(&ch.after),
        Some("Parameter 1 has invalid pattern".to_string())
    );
}

// ── The dialog's checks, verbatim ─────────────────────────────────────────

#[test]
fn checks_name_types_visibility_patterns_and_values() {
    let ok = SignatureConfig {
        name: "foo".into(),
        params: vec![SigParam {
            origin: Some(0),
            pattern: "a".into(),
            ty: "u32".into(),
            default: String::new(),
        }],
        ..Default::default()
    };
    assert_eq!(validate(&ok), None);
    let with = |f: fn(&mut SignatureConfig)| {
        let mut c = ok.clone();
        f(&mut c);
        validate(&c)
    };
    assert_eq!(
        with(|c| c.name = "fn".into()).as_deref(),
        Some("Function name must be a valid Rust identifier")
    );
    assert_eq!(
        with(|c| c.ret = "u32 +".into()).as_deref(),
        Some("Function return type must be a valid Rust type")
    );
    assert_eq!(
        with(|c| c.visibility = "public".into()).as_deref(),
        Some("Function visibility must be a valid visibility specifier")
    );
    assert_eq!(with(|c| c.visibility = "pub(in crate::a)".into()), None);
    assert_eq!(
        with(|c| c.params[0].pattern = "1 +".into()).as_deref(),
        Some("Parameter 0 has invalid pattern")
    );
    assert_eq!(with(|c| c.params[0].pattern = "(x, mut y)".into()), None);
    assert_eq!(
        with(|c| c.params[0].ty = String::new()).as_deref(),
        Some("Please enter type for parameter 0")
    );
    assert_eq!(
        with(|c| c.params[0].ty = "Vec<".into()).as_deref(),
        Some("Type entered for parameter 0 is invalid")
    );
    assert_eq!(
        with(|c| c.params[0].default = "1 +".into()).as_deref(),
        Some("Default value entered for parameter 0 is invalid")
    );
}

#[test]
fn the_signature_preview() {
    let src = "pub fn foo<'a, T: Clone, const N: usize>(&self, a: &'a T) -> T where T: Copy, 'a: 'a { a }";
    let info = read(src, src.find("foo").unwrap()).unwrap();
    let mut c = info.config.clone();
    c.is_async = true;
    c.params.push(param("b", "u8"));
    assert_eq!(
        signature(&info, &c),
        "pub async fn foo<T: Clone>(&self, a: &'a T, b: u8) -> T where T: Copy"
    );
    c.ret = "()".into();
    assert!(signature(&info, &c).ends_with("b: u8) where T: Copy"));
}

#[test]
fn targets_and_what_the_dialog_starts_with() {
    let src = "struct S;\ntrait T { fn m(&self); }\nimpl T for S {\n    #[inline]\n    fn m(&self) {}\n}\nfn f(x: u8) {\n    f(1);\n}";
    let impl_m = src.rfind("fn m").unwrap() + 3;
    let info = read(src, impl_m).unwrap();
    assert_eq!(info.implements.as_deref(), Some("T"));
    assert!(!info.allows_visibility && !info.in_trait);
    assert!(read(src, src.find("fn m").unwrap() + 3).unwrap().in_trait);
    // On an attribute: its function.
    assert_eq!(
        target(src, src.find("inline").unwrap()),
        Some(SigTarget::Function(impl_m))
    );
    // In a call in a body: the call; elsewhere in a body: nothing.
    let call = src.rfind("f(1)").unwrap();
    assert_eq!(target(src, call + 2), Some(SigTarget::Call(call)));
    assert_eq!(target(src, src.find("{}").unwrap() + 1), None);
}

/// A renamed parameter's uses follow; a shadowing binding and what it
/// covers don't (the plugin renamed by resolve).
#[test]
fn renames_respect_shadowing() {
    check(
        "fn foo/*caret*/(a: u32) {\n    let b = a;\n    let a = 2;\n    let c = a;\n    let f = |a: u8| a;\n    S { a };\n    println!(\"{}\", a);\n}",
        "fn foo(x: u32) {\n    let b = x;\n    let a = 2;\n    let c = a;\n    let f = |a: u8| a;\n    S { a };\n    println!(\"{}\", a);\n}",
        |c| c.params[0].pattern = "x".into(),
    );
    check(
        "fn foo/*caret*/(a: u32) {\n    S { a };\n    println!(\"{}\", a);\n    if let Some(a) = None { a } else { a }\n}",
        "fn foo(x: u32) {\n    S { a: x };\n    println!(\"{}\", x);\n    if let Some(a) = None { a } else { x }\n}",
        |c| c.params[0].pattern = "x".into(),
    );
}

/// Calls in macros' arguments (rust-analyzer finds them; tree-sitter
/// sees tokens): reordered all the same, by a path or a receiver too.
#[test]
fn calls_in_macro_arguments() {
    check(
        "fn foo/*caret*/(a: u32, b: u32) -> u32 { a }\nfn bar() {\n    println!(\"{}\", foo(0, 1));\n    assert_eq!(foo(\n        2,\n        3,\n    ), 2);\n}",
        "fn foo(b: u32, a: u32) -> u32 { a }\nfn bar() {\n    println!(\"{}\", foo(1, 0));\n    assert_eq!(foo(\n        3,\n        2,\n    ), 2);\n}",
        |c| swap(c, 0, 1),
    );
    check(
        "struct S;\nimpl S {\n    fn foo/*caret*/(&self, a: u32, b: u32) {}\n}\nfn bar(s: S) {\n    dbg!(s.foo(0, 1), S::foo(&s, 2, 3));\n}",
        "struct S;\nimpl S {\n    fn foo(&self, b: u32) {}\n}\nfn bar(s: S) {\n    dbg!(s.foo(1), S::foo(&s, 3));\n}",
        |c| {
            c.params.remove(0);
        },
    );
}
