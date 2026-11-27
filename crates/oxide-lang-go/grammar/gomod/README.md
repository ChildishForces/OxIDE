# tree-sitter-go-mod, vendored (D-400)

`parser.c` and `tree_sitter/*.h` are the generated parser of
[camdencheek/tree-sitter-go-mod](https://github.com/camdencheek/tree-sitter-go-mod) at commit `2e886870578eeba1927a2dc4bd2e2b3f598c5f9a`, MIT (`LICENSE`),
unmodified. Its crate (if any) depends on tree-sitter 0.20, which can't be
linked beside our 0.27, so `build.rs` builds it here (D-400).
