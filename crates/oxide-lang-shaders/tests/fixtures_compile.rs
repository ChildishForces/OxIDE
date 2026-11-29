//! The preview's fixtures (`fixtures/viewers/shaders`, D-552) compile with
//! naga as they are: WGSL, and Vulkan-style GLSL 450 (the Book of Shaders
//! style is rewritten first, and Metal is macOS's, so neither is here).

use std::path::PathBuf;

fn fixture(name: &str) -> String {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../fixtures/viewers/shaders");
    std::fs::read_to_string(dir.join(name)).unwrap()
}

fn validate(module: &naga::Module) -> Result<(), String> {
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(module)
    .map(|_| ())
    .map_err(|e| format!("{e:?}"))
}

#[test]
fn wgsl_fixtures_compile() {
    for name in ["plasma.wgsl", "wave.wgsl", "uniforms.wgsl"] {
        let m = naga::front::wgsl::parse_str(&fixture(name))
            .unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&fixture(name))));
        validate(&m).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
    let broken = naga::front::wgsl::parse_str(&fixture("broken.wgsl"))
        .map_err(|e| e.to_string())
        .and_then(|m| validate(&m));
    assert!(broken.is_err(), "broken.wgsl is broken");
}

#[test]
fn glsl_fixtures_compile() {
    for (name, stage) in [
        ("checker.frag", naga::ShaderStage::Fragment),
        ("lit.vert", naga::ShaderStage::Vertex),
        ("lit.frag", naga::ShaderStage::Fragment),
    ] {
        let src = fixture(name);
        let m = naga::front::glsl::Frontend::default()
            .parse(&naga::front::glsl::Options::from(stage), &src)
            .unwrap_or_else(|e| panic!("{name}: {}", e.emit_to_string(&src)));
        validate(&m).unwrap_or_else(|e| panic!("{name}: {e}"));
    }
}
