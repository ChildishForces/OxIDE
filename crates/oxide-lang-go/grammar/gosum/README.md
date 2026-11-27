# tree-sitter-go-sum, vendored (D-400)

`parser.c` and `tree_sitter/*.h` are the generated parser of
[tree-sitter-grammars/tree-sitter-go-sum](https://github.com/tree-sitter-grammars/tree-sitter-go-sum) at commit `27816eb6b7315746ae9fcf711e4e1396dc1cf237`, MIT (`LICENSE`),
unmodified. Its crate (if any) depends on tree-sitter 0.20, which can't be
linked beside our 0.27, so `build.rs` builds it here (D-400).
