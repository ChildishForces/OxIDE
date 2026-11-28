//! Builds the vendored, patched tree-sitter-rust parser (D-483): the
//! published grammar can't read the standard library's newer syntax
//! (`const trait`, `[const]` bounds, `safe fn`…), so its generated C lives
//! in `grammar/` with OxIDE's changes (`grammar/oxide.patch`). Its symbols
//! are renamed, so a binary may also link the upstream crate (a spike).

fn main() {
    let dir = std::path::Path::new("grammar");
    let mut build = cc::Build::new();
    build.std("c11").include(dir);
    for f in [
        "tree_sitter_rust",
        "tree_sitter_rust_external_scanner_create",
        "tree_sitter_rust_external_scanner_destroy",
        "tree_sitter_rust_external_scanner_scan",
        "tree_sitter_rust_external_scanner_serialize",
        "tree_sitter_rust_external_scanner_deserialize",
    ] {
        build.define(
            f,
            Some(
                f.replacen("tree_sitter_rust", "oxide_tree_sitter_rust", 1)
                    .as_str(),
            ),
        );
    }
    build
        .file(dir.join("parser.c"))
        .file(dir.join("scanner.c"))
        .warnings(false)
        .compile("oxide-tree-sitter-rust");
    for f in ["parser.c", "scanner.c"] {
        println!("cargo:rerun-if-changed=grammar/{f}");
    }
}
