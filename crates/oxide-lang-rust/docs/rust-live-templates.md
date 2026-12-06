---
id: rust-live-templates
title: Rust live templates
group: Languages
order: 92
summary: The Rust live templates (p, pd, fmt, tfn, tmod, for, impl and the rest), where each applies, and the Rust functions templates can use.
---
Rust comes with intellij-rust's live templates, the ones RustRover has, and a few of OxIDE's own. Type an abbreviation and press Tab, or press {{action:editor.insertLiveTemplate}} to choose one. How templates work in general is in [Live templates](doc:live-templates).

## Where they apply

Each template applies in some kinds of place, which you can change in **Settings ▸ Editor ▸ Live Templates**:

- **Statement:** at the start of a statement in a function body, such as `p`, `pd` and `for`.
- **Expression:** anywhere an expression can go in a function body, such as `fmt` and `ifl`. Not after `.` or `::`.
- **Module:** at the top level of a file or an inline `mod`, such as `tfn`, `tmod`, `main` and `impl`.
- **Item:** inside an `impl` or `trait` body.
- **Structure:** inside a `struct`, such as `f` and `pf`.
- **Attribute:** inside `#[…]`.

None apply in comments or string literals.

## The templates

| Abbreviation | Inserts | Where |
|---|---|---|
| `p`, `pr` | `println!("…");`, `print!("…");` | Statement |
| `pd`, `ppd` | `eprintln!("x = {:?}", x);`: type the expression and its label follows (`{:#?}` for `ppd`) | Statement |
| `fmt` | `format!("…");` | Expression |
| `wrt`, `wrtn` | `write!(buffer, "…");`, `writeln!(buffer, "…");` | Statement |
| `a`, `ae` | `assert!(…);`, `assert_eq!(left, right);` | Statement |
| `loop` | `loop { … }` | Expression |
| `while`, `whilel`, `whilels` | `while … { }`, `while let … = … { }`, `while let Some(…) = … { }` | Statement |
| `for`, `iter` | `for item in items { }`: the element's name follows the collection's | Statement |
| `fori` | `for i in 0..… { }`, with an index name not used yet | Statement |
| `if`, `else`, `match` | `if … { }`, `else { }`, `match … { }` | Expression |
| `ifl`, `ifls` | `if let … = … { }`, `if let Some(…) = … { }` | Expression |
| `closure` | `\|x\| x` | Expression |
| `tfn`, `bfn` | a `#[test]` function, a `#[bench]` function | Module |
| `tmod` | `#[cfg(test)] mod tests { use super::*; }` | Module |
| `main` | `fn main() { }` | Module |
| `impl`, `implt` | `impl … { }`, `impl … for … { }` | Module |
| `st`, `en`, `tr` | `struct … { }`, `enum … { }`, `trait … { }` | Module |
| `macro` | `macro_rules! … { (…) => {…}; }` | Module, Statement |
| `f`, `pf` | a field, a `pub` field | Structure |
| `dbg` | `dbg!(…)` around the selection, with {{action:editor.surroundWithLiveTemplate}} | Expression |

![The tfn template expanded: a #[test] function, its name typed into the first placeholder](screenshot:rust-test-template)

## Rust's functions

Besides the functions every language has, Rust's templates can use:

| Function | Gives |
|---|---|
| `rustSuggestIndexName()` | the first of `i`, `j`, `k`… not already used in the function |
| `rustCollectionElementName(COLLECTION)` | an element's name from the collection's: `items` gives `item`, `self.entries.iter()` gives `entry` |
