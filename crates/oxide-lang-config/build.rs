//! Builds the vendored tree-sitter-gitattributes parser (D-400): its
//! published crate depends on tree-sitter 0.20, so its generated C source
//! lives here, built as grammar crates build theirs.

fn main() {
    let dir = std::path::Path::new("grammar/gitattributes");
    cc::Build::new()
        .include(dir)
        .file(dir.join("parser.c"))
        .warnings(false)
        .compile("tree-sitter-gitattributes");
    println!("cargo:rerun-if-changed=grammar/gitattributes/parser.c");
}
