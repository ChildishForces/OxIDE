# tree-sitter-just, vendored (D-400)

`parser.c`, `scanner.c` and `tree_sitter/*.h` are tree-sitter-just
0.2.0's generated parser and scanner
([casey/tree-sitter-just](https://github.com/casey/tree-sitter-just)),
unmodified. The repository's `LICENSE` is Apache-2.0 (kept here); the
crate's metadata says MIT. Its crate depends on tree-sitter 0.25, which
can't be linked beside our 0.27, so `build.rs` builds the parser here.
