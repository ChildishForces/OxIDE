# tree-sitter-rust, patched and vendored (D-483)

`parser.c`, `scanner.c` and `tree_sitter/*.h` are generated from
tree-sitter-rust 0.24.2's grammar
([tree-sitter/tree-sitter-rust](https://github.com/tree-sitter/tree-sitter-rust),
MIT, `LICENSE` kept here) **with OxIDE's changes**: `grammar.js` here is the
modified grammar, and `oxide.patch` is the change against 0.24.2's.
`scanner.c` and the headers are unmodified.

**Modified** for syntax the standard library uses and 0.24.2 can't read:

- `const trait`, `const unsafe trait`, `const impl`;
- const bounds: `[const] Trait`, `const Trait`, `~const Trait` (in bounds,
  `impl …` types and after `+`);
- `const |x| …` closures;
- `safe fn` and `safe static` in `extern` blocks (a keyword only there, so
  `safe` stays an identifier elsewhere), and `unsafe static`;
- `super let`;
- `final fn` and `macro` items (declarative macros 2.0), both reserved words.

Left out on purpose: `auto trait` (`auto` isn't reserved; as a keyword it
broke code using `auto` as a name) and `impl(self)` restrictions.

**Regenerating** (tree-sitter CLI 0.27.2, our runtime's version):

```sh
cp grammar.js tree-sitter.json "$tmp" && cd "$tmp"
tree-sitter generate grammar.js -o .
cp parser.c "$OLDPWD"   # its grammar.json and node-types.json aren't kept
```

(`tree-sitter.json` gives the parser its version, 0.24.2.)

Then check, as D-483 did, that no file the old parser read without
errors now has them (the standard library's sources, this workspace,
`~/.cargo/registry/src`).

`build.rs` renames the parser's symbols (`oxide_tree_sitter_rust…`), so a
binary may also link the upstream crate.
