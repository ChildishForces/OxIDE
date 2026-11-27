//! Builds the vendored Vue and Astro parsers (D-400, D-402): neither has a
//! crate that builds against our tree-sitter, so their generated C source
//! lives here, built as grammar crates build theirs.

fn main() {
    for name in ["vue", "astro"] {
        let dir = std::path::Path::new("grammar").join(name);
        cc::Build::new()
            .std("c11")
            .include(&dir)
            .file(dir.join("parser.c"))
            .file(dir.join("scanner.c"))
            .warnings(false)
            .compile(&format!("tree-sitter-{name}"));
        for f in ["parser.c", "scanner.c", "tag.h"] {
            println!("cargo:rerun-if-changed=grammar/{name}/{f}");
        }
    }
}
