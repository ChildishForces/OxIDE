//! Builds the vendored go.mod, go.sum and go.work parsers (D-400, D-410):
//! their crates depend on tree-sitter 0.20 (or have none), so their
//! generated C source lives here, built as grammar crates build theirs.

fn main() {
    for name in ["gomod", "gosum", "gowork"] {
        let dir = std::path::Path::new("grammar").join(name);
        cc::Build::new()
            .include(&dir)
            .file(dir.join("parser.c"))
            .warnings(false)
            .compile(&format!("tree-sitter-{name}"));
        println!("cargo:rerun-if-changed=grammar/{name}/parser.c");
    }
}
