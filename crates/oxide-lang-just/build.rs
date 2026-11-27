//! Builds the vendored tree-sitter-just parser (D-400): its published
//! crate depends on another tree-sitter than ours, so its generated C
//! source lives here, built as grammar crates build theirs.

fn main() {
    let dir = std::path::Path::new("grammar");
    cc::Build::new()
        .std("c11")
        .include(dir)
        .file(dir.join("parser.c"))
        .file(dir.join("scanner.c"))
        .warnings(false)
        .compile("tree-sitter-just");
    for f in ["parser.c", "scanner.c"] {
        println!("cargo:rerun-if-changed=grammar/{f}");
    }
}
