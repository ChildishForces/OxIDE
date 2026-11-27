# tree-sitter-go-work, vendored (D-400)

`parser.c` and `tree_sitter/*.h` are the generated parser of
[omertuc/tree-sitter-go-work](https://github.com/omertuc/tree-sitter-go-work) at commit `949a8a470559543857a62102c84700d291fc984c`, MIT (`LICENSE`),
unmodified. Its crate (if any) depends on tree-sitter 0.20, which can't be
linked beside our 0.27, so `build.rs` builds it here (D-400).
