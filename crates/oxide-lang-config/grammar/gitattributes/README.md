# tree-sitter-gitattributes, vendored (D-400)

`parser.c` and `tree_sitter/parser.h` are tree-sitter-gitattributes
0.1.6's generated parser
([tree-sitter-grammars/tree-sitter-gitattributes](https://github.com/tree-sitter-grammars/tree-sitter-gitattributes)),
MIT (`LICENSE`), unmodified. Its crate depends on tree-sitter 0.20, which
can't be linked beside our 0.27, so `build.rs` builds the parser here.
