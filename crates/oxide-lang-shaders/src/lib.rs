//! Shaders (D-405): WGSL, GLSL and Metal, with
//! curated queries, functions and structs folding and as symbols, `//` and
//! `/* */` comments, and OxIDE's shader icon (IntelliJ has none). Their
//! live preview (D-552 to D-559) is `preview.rs`'s.
//!
//! - **WGSL** (tree-sitter-wgsl-bevy: WGSL plus Bevy's `#import`, so a
//!   Bevy project's shaders read too): OxIDE's own query (the grammar
//!   ships none).
//! - **GLSL** (tree-sitter-glsl, which extends C's grammar): its patterns,
//!   then C's query (`oxide_lang_c::C_HIGHLIGHTS`), as upstream's
//!   `inherits: c`.
//! - **Metal** (C++'s grammar: the Metal Shading Language is C++): Metal's
//!   qualifiers and `[[attributes]]`, then C++'s and C's queries.
//!
//! Servers (D-408), where they're installed (neither is on npm, so they
//! aren't fetched; a notification says how to install one that isn't):
//! wgsl-analyzer for WGSL (naga's diagnostics, types, completion) and
//! glsl_analyzer for GLSL. Metal has no language server (Xcode's checks
//! aren't one).

/// The documentation's screenshots of this crate's pages (D-1045).
#[path = "../docs/shots.rs"]
pub mod doc_shots;
mod glsl_es;
mod metal;
pub mod preview;

use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, GrammarContribution, Language, LanguageContributions,
    LanguageServer, repository_root, standard_semantic_capture,
};

const WGSL: &str = include_str!("../queries/wgsl.scm");
const GLSL: &str = include_str!("../queries/glsl.scm");
const METAL: &str = include_str!("../queries/metal.scm");

const WGSL_EXTENSIONS: &[&str] = &["wgsl"];
const GLSL_EXTENSIONS: &[&str] = &[
    "glsl", "vert", "frag", "geom", "comp", "tesc", "tese", "rgen", "rchit", "rmiss", "mesh",
    "task", "vs", "fs", "gs",
];
const METAL_EXTENSIONS: &[&str] = &["metal"];

pub struct Shaders;

impl Language for Shaders {
    fn id(&self) -> &'static str {
        "shaders"
    }

    fn name(&self) -> &'static str {
        "Shaders"
    }

    fn contributions(&self) -> LanguageContributions {
        let all: Vec<&str> = WGSL_EXTENSIONS
            .iter()
            .chain(GLSL_EXTENSIONS)
            .chain(METAL_EXTENSIONS)
            .copied()
            .collect();
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // New ▸ in the project view (D-426).
            new_files: vec![
                oxide_workbench::language::NewFileType {
                    title: "WGSL Shader",
                    extension: "wgsl",
                },
                oxide_workbench::language::NewFileType {
                    title: "GLSL Shader",
                    extension: "glsl",
                },
            ],
            grammars: vec![
                GrammarContribution {
                    names: vec!["wgsl"],
                    extensions: WGSL_EXTENSIONS.to_vec(),
                    make: Arc::new(wgsl),
                },
                GrammarContribution {
                    names: vec!["glsl", "vert", "frag"],
                    extensions: GLSL_EXTENSIONS.to_vec(),
                    make: Arc::new(glsl),
                },
                GrammarContribution {
                    names: vec!["metal", "msl"],
                    extensions: METAL_EXTENSIONS.to_vec(),
                    make: Arc::new(metal),
                },
            ],
            language_servers: vec![
                LanguageServer {
                    language_id: "wgsl",
                    extensions: WGSL_EXTENSIONS.to_vec(),
                    command: "wgsl-analyzer".into(),
                    args: Vec::new(),
                    npx_package: None,
                    document_languages: Vec::new(),
                    home_dirs: vec![".cargo/bin"],
                    program_for: None,
                    launch_for: None,
                    init_for: None,
                    install_hint: Some(
                        "install it from Settings ▸ Components, or cargo install --git https://github.com/wgsl-analyzer/wgsl-analyzer wgsl-analyzer",
                    ),
                    init_options: None,
                    settings: serde_json::json!({}),
                    on_start: None,
                    runtime_download: None,
                    watch_files: oxide_workbench::language::FileWatch::Own,
                    download: None,
                    env: Vec::new(),
                    reports_status: false,
                    root_for: repository_root,
                    semantic_capture: standard_semantic_capture,
                    consent: None,
                    companion: None,
                    settings_for: None,
                    icon: None,
                    completion_detail: None,
                    library_symbols: None,
                    wanted: None,
                },
                LanguageServer {
                    language_id: "glsl",
                    extensions: GLSL_EXTENSIONS.to_vec(),
                    command: "glsl_analyzer".into(),
                    args: Vec::new(),
                    npx_package: None,
                    document_languages: Vec::new(),
                    home_dirs: vec![".local/bin"],
                    program_for: None,
                    launch_for: None,
                    init_for: None,
                    install_hint: Some(
                        "install it from Settings ▸ Components, or download it from github.com/nolanderc/glsl_analyzer/releases and put it on your PATH",
                    ),
                    init_options: None,
                    settings: serde_json::json!({}),
                    on_start: None,
                    runtime_download: None,
                    watch_files: oxide_workbench::language::FileWatch::Own,
                    download: None,
                    env: Vec::new(),
                    reports_status: false,
                    root_for: repository_root,
                    semantic_capture: standard_semantic_capture,
                    consent: None,
                    companion: None,
                    settings_for: None,
                    icon: None,
                    completion_detail: None,
                    library_symbols: None,
                    wanted: None,
                },
            ],
            // Drawn live beside the editor (D-552 to D-555): vertex and
            // fragment shaders; GLSL's other stages aren't drawn.
            docs: vec![
                oxide_workbench::docs::page(
                    "shader-preview",
                    include_str!("../docs/shader-preview.md"),
                )
                .with_screenshots(crate::doc_shots::SCREENSHOTS),
            ],
            shader_previews: vec![oxide_workbench::language::ShaderPreviewContribution {
                extensions: ["wgsl", "glsl", "vert", "frag", "vs", "fs", "metal"].to_vec(),
                prepare: preview::prepare,
                // The header's info line (D-1112).
                info: Some(shader_info),
            }],
            comments: vec![CommentContribution {
                extensions: all.clone(),
                line: Some("//"),
                block: Some(("/*", "*/")),
                line_wrap: None,
            }],
            file_icons: vec![FileIcon {
                names: vec![],
                extensions: all,
                icon: oxide_render::Icon::from_svg(include_bytes!("../icons/shader.svg"))
                    .expect("bundled icon is valid SVG"),
            }],
            components: vec![
                oxide_workbench::components::Component {
                    id: "wgsl-analyzer",
                    name: "wgsl-analyzer",
                    description: "WGSL's language server",
                    language: "Shaders",
                    command: "wgsl-analyzer",
                    source: oxide_workbench::components::Source::GitHub {
                        repo: "wgsl-analyzer/wgsl-analyzer",
                        assets: vec![
                            oxide_workbench::components::Asset {
                                os: "macos",
                                arch: "aarch64",
                                name: "wgsl-analyzer-aarch64-apple-darwin.gz",
                                bin: "wgsl-analyzer",
                            },
                            oxide_workbench::components::Asset {
                                os: "macos",
                                arch: "x86_64",
                                name: "wgsl-analyzer-x86_64-apple-darwin.gz",
                                bin: "wgsl-analyzer",
                            },
                            oxide_workbench::components::Asset {
                                os: "linux",
                                arch: "x86_64",
                                name: "wgsl-analyzer-x86_64-unknown-linux-gnu.gz",
                                bin: "wgsl-analyzer",
                            },
                            oxide_workbench::components::Asset {
                                os: "linux",
                                arch: "aarch64",
                                name: "wgsl-analyzer-aarch64-unknown-linux-gnu.gz",
                                bin: "wgsl-analyzer",
                            },
                            oxide_workbench::components::Asset {
                                os: "windows",
                                arch: "x86_64",
                                name: "wgsl-analyzer-x86_64-pc-windows-msvc.zip",
                                bin: "wgsl-analyzer.exe",
                            },
                            oxide_workbench::components::Asset {
                                os: "windows",
                                arch: "aarch64",
                                name: "wgsl-analyzer-aarch64-pc-windows-msvc.zip",
                                bin: "wgsl-analyzer.exe",
                            },
                        ],
                    },
                    home: "https://github.com/wgsl-analyzer/wgsl-analyzer",
                    ..Default::default()
                },
                oxide_workbench::components::Component {
                    id: "glsl_analyzer",
                    name: "glsl_analyzer",
                    description: "GLSL's language server",
                    language: "Shaders",
                    command: "glsl_analyzer",
                    source: oxide_workbench::components::Source::GitHub {
                        repo: "nolanderc/glsl_analyzer",
                        assets: vec![
                            oxide_workbench::components::Asset {
                                os: "macos",
                                arch: "aarch64",
                                name: "aarch64-macos.zip",
                                bin: "bin/glsl_analyzer",
                            },
                            oxide_workbench::components::Asset {
                                os: "macos",
                                arch: "x86_64",
                                name: "x86_64-macos.zip",
                                bin: "bin/glsl_analyzer",
                            },
                            oxide_workbench::components::Asset {
                                os: "linux",
                                arch: "x86_64",
                                name: "x86_64-linux-musl.zip",
                                bin: "bin/glsl_analyzer",
                            },
                            oxide_workbench::components::Asset {
                                os: "linux",
                                arch: "aarch64",
                                name: "aarch64-linux-musl.zip",
                                bin: "bin/glsl_analyzer",
                            },
                            oxide_workbench::components::Asset {
                                os: "windows",
                                arch: "x86_64",
                                name: "x86_64-windows.zip",
                                bin: "bin/glsl_analyzer.exe",
                            },
                            oxide_workbench::components::Asset {
                                os: "windows",
                                arch: "aarch64",
                                name: "aarch64-windows.zip",
                                bin: "bin/glsl_analyzer.exe",
                            },
                        ],
                    },
                    home: "https://github.com/nolanderc/glsl_analyzer",
                    ..Default::default()
                },
            ],
            ..Default::default()
        }
    }
}

fn wgsl() -> Result<oxide_syntax::Grammar, String> {
    Ok(
        oxide_syntax::Grammar::new("WGSL", tree_sitter_wgsl_bevy::LANGUAGE.into(), WGSL)?
            .with_scopes(&["function_declaration", "struct_declaration"])
            .with_folds(&[], &["line_comment", "preproc_import"])
            .with_doc_comments(&["///"])
            .with_symbols(&[("function_declaration", "()"), ("struct_declaration", "")]),
    )
}

const C_SCOPES: &[&str] = &["function_definition", "struct_specifier"];
const C_SYMBOLS: &[(&str, &str)] = &[("function_definition", ""), ("struct_specifier", "")];

fn glsl() -> Result<oxide_syntax::Grammar, String> {
    let query = format!("{GLSL}\n{}", oxide_lang_c::C_HIGHLIGHTS);
    Ok(
        oxide_syntax::Grammar::new("GLSL", tree_sitter_glsl::LANGUAGE_GLSL.into(), &query)?
            .with_scopes(C_SCOPES)
            .with_folds(&[], &["comment"])
            .with_symbols(C_SYMBOLS),
    )
}

fn metal() -> Result<oxide_syntax::Grammar, String> {
    let query = format!(
        "{METAL}\n{}\n{}",
        oxide_lang_c::CPP_HIGHLIGHTS,
        oxide_lang_c::C_HIGHLIGHTS
    );
    Ok(
        oxide_syntax::Grammar::new("Metal", tree_sitter_cpp::LANGUAGE.into(), &query)?
            .with_scopes(C_SCOPES)
            .with_folds(&[], &["comment", "preproc_include"])
            .with_symbols(C_SYMBOLS),
    )
}

/// The shader preview header's part of the info line (D-1112): the
/// shading language, and the stage a GLSL file's extension names.
fn shader_info(path: &std::path::Path, _: &str) -> String {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_ascii_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "wgsl" => "WGSL".into(),
        "metal" => "Metal".into(),
        "vert" | "vs" => "GLSL \u{b7} vertex shader".into(),
        "frag" | "fs" => "GLSL \u{b7} fragment shader".into(),
        _ => "GLSL".into(),
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    use super::*;

    #[test]
    fn grammars_and_queries_load() {
        for g in Shaders.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }

    fn captures(g: oxide_syntax::Grammar, src: &str) -> Vec<(String, String)> {
        let rope = Rope::from_str(src);
        let doc = SyntaxDoc::new(Arc::new(g), &Languages::none(), &rope);
        let rows = doc.highlight_lines(&rope, 0..rope.len_lines());
        let names = doc.grammar().capture_names();
        rows.iter()
            .enumerate()
            .flat_map(|(r, spans)| {
                let line = rope.line(r).to_string();
                spans
                    .iter()
                    .map(|s| {
                        (
                            line[s.bytes.clone()].to_string(),
                            names[s.capture as usize].to_string(),
                        )
                    })
                    .collect::<Vec<_>>()
            })
            .collect()
    }

    fn cap<'a>(all: &'a [(String, String)], text: &str) -> Option<&'a str> {
        all.iter().find(|(t, _)| t == text).map(|(_, c)| c.as_str())
    }

    /// A fragment shader in each: what the queries colour.
    #[test]
    fn shaders_highlight() {
        let w = captures(
            wgsl().unwrap(),
            "struct Light { color: vec3<f32> }\n@fragment\nfn main(@location(0) uv: vec2<f32>) -> @location(0) vec4<f32> {\n    let c = Light(vec3(1.0));\n    return vec4<f32>(c.color, 1.0);\n}\n",
        );
        assert_eq!(cap(&w, "Light"), Some("type"), "{w:?}");
        assert_eq!(cap(&w, "main"), Some("function"), "{w:?}");
        assert_eq!(cap(&w, "@fragment"), Some("annotation"), "{w:?}");
        assert_eq!(cap(&w, "vec2"), Some("type"), "{w:?}");
        assert_eq!(cap(&w, "color"), Some("property"), "{w:?}");
        let g = captures(
            glsl().unwrap(),
            "#version 450\nlayout(location = 0) out vec4 color;\nuniform float time;\nvoid main() {\n    color = vec4(gl_FragCoord.xy, sin(time), 1.0);\n}\n",
        );
        assert_eq!(cap(&g, "uniform"), Some("keyword"), "{g:?}");
        assert_eq!(cap(&g, "gl_FragCoord"), Some("variable.builtin"), "{g:?}");
        assert_eq!(cap(&g, "main"), Some("function"), "{g:?}");
        let m = captures(
            metal().unwrap(),
            "#include <metal_stdlib>\nusing namespace metal;\nfragment float4 shade(VertexOut in [[stage_in]], device const float *data [[buffer(0)]]) {\n    return float4(in.color, data[0]);\n}\n",
        );
        assert_eq!(cap(&m, "fragment"), Some("keyword"), "{m:?}");
        assert_eq!(cap(&m, "device"), Some("keyword"), "{m:?}");
        assert_eq!(cap(&m, "stage_in"), Some("annotation"), "{m:?}");
        assert_eq!(cap(&m, "shade"), Some("function"), "{m:?}");
    }
}
