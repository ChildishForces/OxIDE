//! Builds the vendored tree-sitter-http parser (D-400, D-531): see
//! `grammar/http/README.md`.

fn main() {
    let dir = std::path::Path::new("grammar/http");
    cc::Build::new()
        .include(dir)
        .file(dir.join("parser.c"))
        .warnings(false)
        .compile("tree-sitter-http");
    println!("cargo:rerun-if-changed=grammar/http/parser.c");
}
