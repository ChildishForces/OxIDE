//! The shader preview's language side (D-554, `docs/shader-preview-plan.md`):
//! a shader file's text turned into the WGSL [`Program`] the preview's
//! renderer draws, its uniforms found, or its errors where they are.
//!
//! - **WGSL** is parsed and checked by naga, and drawn as it is.
//! - **GLSL 450** (Vulkan-style) is read by naga and written out as WGSL. A
//!   vertex shader and its fragment shader are paired by name (`lit.vert`
//!   with `lit.frag`): either opens the pair.
//! - **The Book of Shaders' style** (GLSL ES: no `#version`, loose
//!   `uniform`s, `gl_FragColor`) is rewritten into GLSL 450 first: the
//!   uniforms gathered into a block, `gl_FragColor` an output, and
//!   `gl_FragCoord` measured from the bottom, as WebGL's is.
//! - **Uniforms** come from naga's module: every `var<uniform>` (a block in
//!   GLSL), its group, binding and size, and its fields' names, offsets and
//!   types, as naga lays them out.
//!
//! Metal is macOS's and comes later (S5).

use std::path::Path;

use oxide_render::shader_preview::{
    CompileError, Field, FieldKind, Program, Scalar, Stage, UniformBuffer,
};

/// A shader file as a preview's program, or why it can't be one.
pub fn prepare(path: &Path, text: &str) -> Result<Program, Vec<CompileError>> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "wgsl" => wgsl(text),
        "metal" => Err(vec![CompileError::general(
            "Metal shaders are previewed on macOS, with Metal's own compiler (coming next).",
        )]),
        _ => glsl(path, &ext, text),
    }
}

/// A WGSL module checked, its stages and uniforms found.
fn wgsl(text: &str) -> Result<Program, Vec<CompileError>> {
    let module = naga::front::wgsl::parse_str(text).map_err(|e| {
        let at = e
            .location(text)
            .map(|l| place(text, l))
            .unwrap_or((0, 0, 0));
        let label = e.labels().next().map(|(_, l)| l.to_string());
        vec![error(at, message(e.message(), label.as_deref()))]
    })?;
    validate(&module, text)?;
    from_module(&module, text, text, false)
}

/// The program for a checked module whose WGSL is `vertex_wgsl` and
/// `fragment_wgsl` (one file's, or a pair's).
fn from_module(
    module: &naga::Module,
    vertex_wgsl: &str,
    fragment_wgsl: &str,
    y_up: bool,
) -> Result<Program, Vec<CompileError>> {
    let entry = |stage| {
        module
            .entry_points
            .iter()
            .find(|e| e.stage == stage)
            .map(|e| e.name.clone())
    };
    let Some(fragment) = entry(naga::ShaderStage::Fragment) else {
        return Err(vec![CompileError::general(
            "No fragment stage: the preview draws a `@fragment` function.",
        )]);
    };
    let vertex = entry(naga::ShaderStage::Vertex).map(|entry| Stage {
        wgsl: vertex_wgsl.to_string(),
        entry,
    });
    let uniforms = uniforms(module);
    check_groups(&uniforms, vertex.is_some())?;
    Ok(Program {
        vertex,
        fragment: Stage {
            wgsl: fragment_wgsl.to_string(),
            entry: fragment,
        },
        uniforms,
        y_up,
    })
}

/// OxIDE's vertex stage uses bind group 3 (D-553): a fragment shader on its
/// own keeps to groups 0 to 2.
fn check_groups(uniforms: &[UniformBuffer], own_vertex: bool) -> Result<(), Vec<CompileError>> {
    let too_high: Vec<_> = uniforms
        .iter()
        .filter(|u| u.group > 3 || (u.group == 3 && !own_vertex))
        .map(|u| {
            CompileError::general(format!(
                "`{}` is in bind group {}: the preview's own vertex stage uses group 3, so a fragment shader's uniforms use groups 0 to 2.",
                u.name, u.group
            ))
        })
        .collect();
    if too_high.is_empty() {
        Ok(())
    } else {
        Err(too_high)
    }
}

fn validate(
    module: &naga::Module,
    text: &str,
) -> Result<naga::valid::ModuleInfo, Vec<CompileError>> {
    naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(module)
    .map_err(|e| {
        let at = e
            .location(text)
            .map(|l| place(text, l))
            .unwrap_or((0, 0, 0));
        let label = e.spans().next().map(|(_, l)| l.to_string());
        vec![error(at, message(&cause(e.as_inner()), label.as_deref()))]
    })
}

/// What went wrong, most specific last: naga's validation errors wrap
/// their causes ("Entry point fs_main at Fragment is invalid" over what
/// about it), and the cause is what helps.
fn cause(e: &dyn std::error::Error) -> String {
    let mut parts = vec![e.to_string()];
    let mut next = e.source();
    while let Some(s) = next {
        parts.push(s.to_string());
        next = s.source();
    }
    without_handles(&parts.join(": "))
}

/// naga's messages without its internal handles (`Some([2])`, `[1]`,
/// `naga::ir::Expression [2]`), which mean nothing to a reader.
fn without_handles(text: &str) -> String {
    let mut out = String::new();
    let mut rest = text;
    while !rest.is_empty() {
        let handle = ["Some([", "["]
            .iter()
            .filter_map(|open| {
                let i = rest.find(open)?;
                let after = &rest[i + open.len()..];
                let digits = after.chars().take_while(char::is_ascii_digit).count();
                let close = if open.starts_with("Some") { "])" } else { "]" };
                (digits > 0 && after[digits..].starts_with(close))
                    .then(|| (i, open.len() + digits + close.len()))
            })
            .min_by_key(|(i, _)| *i);
        match handle {
            Some((i, len)) => {
                out.push_str(rest[..i].trim_end_matches(' '));
                rest = &rest[i + len..];
            }
            None => {
                out.push_str(rest);
                break;
            }
        }
    }
    out.replace(": naga::ir::Expression", "")
        .replace("naga::ir::Expression", "")
        .trim_end_matches([':', ' '])
        .to_string()
}

/// "message: label", when the label adds something (not only a handle).
fn message(message: &str, label: Option<&str>) -> String {
    let label = label.filter(|l| !l.starts_with("naga::"));
    match label {
        Some(l) if !l.is_empty() && !message.contains(l) => format!("{message}: {l}"),
        _ => message.to_string(),
    }
}

fn error((line, column, length): (usize, usize, usize), message: String) -> CompileError {
    CompileError {
        line,
        column,
        length,
        message,
    }
}

/// naga's place (1-based line, 1-based byte column, byte length) as a
/// 0-based line and character column and length.
fn place(text: &str, l: naga::SourceLocation) -> (usize, usize, usize) {
    let line = l.line_number.saturating_sub(1) as usize;
    let line_text = text.lines().nth(line).unwrap_or("");
    let byte = (l.line_position.saturating_sub(1) as usize).min(line_text.len());
    let column = line_text[..floor_char(line_text, byte)].chars().count();
    let end = floor_char(line_text, (byte + l.length as usize).min(line_text.len()));
    let length = line_text[floor_char(line_text, byte)..end].chars().count();
    (line, column, length)
}

fn floor_char(s: &str, mut i: usize) -> usize {
    while i > 0 && !s.is_char_boundary(i) {
        i -= 1;
    }
    i
}

/// Every uniform buffer the module declares, as the renderer wants them.
fn uniforms(module: &naga::Module) -> Vec<UniformBuffer> {
    let mut layouter = naga::proc::Layouter::default();
    if layouter.update(module.to_ctx()).is_err() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for (_, var) in module.global_variables.iter() {
        let (naga::AddressSpace::Uniform, Some(binding)) = (var.space, &var.binding) else {
            continue;
        };
        let ty = &module.types[var.ty];
        let name = var
            .name
            .clone()
            .or_else(|| ty.name.clone())
            .unwrap_or_else(|| format!("uniforms{}", binding.binding));
        let fields = match &ty.inner {
            naga::TypeInner::Struct { members, .. } => members
                .iter()
                .filter_map(|m| {
                    Some(Field {
                        name: m.name.clone()?,
                        offset: m.offset,
                        kind: kind(&module.types[m.ty].inner)?,
                    })
                })
                .collect(),
            inner => kind(inner)
                .map(|kind| Field {
                    name: name.clone(),
                    offset: 0,
                    kind,
                })
                .into_iter()
                .collect(),
        };
        out.push(UniformBuffer {
            name,
            group: binding.group,
            binding: binding.binding,
            size: layouter[var.ty].size,
            fields,
        });
    }
    out
}

/// A field's type the panel can edit (32-bit numbers, vectors and float
/// matrices); others (arrays, nested structs) are left to their defaults.
fn kind(inner: &naga::TypeInner) -> Option<FieldKind> {
    let scalar = |s: &naga::Scalar| match (s.kind, s.width) {
        (naga::ScalarKind::Float, 4) => Some(Scalar::F32),
        (naga::ScalarKind::Sint, 4) => Some(Scalar::I32),
        (naga::ScalarKind::Uint, 4) => Some(Scalar::U32),
        _ => None,
    };
    match inner {
        naga::TypeInner::Scalar(s) => Some(FieldKind::Scalar(scalar(s)?)),
        naga::TypeInner::Vector { size, scalar: s } => {
            Some(FieldKind::Vector(*size as u8, scalar(s)?))
        }
        naga::TypeInner::Matrix {
            columns,
            rows,
            scalar: s,
        } if scalar(s) == Some(Scalar::F32) => Some(FieldKind::Matrix {
            columns: *columns as u8,
            rows: *rows as u8,
        }),
        _ => None,
    }
}

// ── GLSL ─────────────────────────────────────────────────────────────────

/// A GLSL file (and its pair) as WGSL.
fn glsl(path: &Path, ext: &str, text: &str) -> Result<Program, Vec<CompileError>> {
    let stage = match ext {
        "vert" | "vs" => naga::ShaderStage::Vertex,
        "frag" | "fs" => naga::ShaderStage::Fragment,
        "glsl" if text.contains("gl_Position") => naga::ShaderStage::Vertex,
        "glsl" => naga::ShaderStage::Fragment,
        other => {
            return Err(vec![CompileError::general(format!(
                "The preview draws vertex and fragment shaders; `.{other}` is another stage."
            ))]);
        }
    };
    let (this, y_up) = glsl_module(text, stage)?;
    // Its pair, by name: a vertex shader needs its fragment shader.
    let pair_ext = match stage {
        naga::ShaderStage::Vertex => ["frag", "fs"],
        _ => ["vert", "vs"],
    };
    let pair = pair_ext
        .iter()
        .map(|e| path.with_extension(e))
        .find(|p| p.is_file());
    let other = match &pair {
        Some(p) => {
            let src = std::fs::read_to_string(p)
                .map_err(|e| vec![CompileError::general(format!("{}: {e}", p.display()))])?;
            let other_stage = match stage {
                naga::ShaderStage::Vertex => naga::ShaderStage::Fragment,
                _ => naga::ShaderStage::Vertex,
            };
            let name = p.file_name().map(|n| n.to_string_lossy().to_string());
            let (m, _) = glsl_module(&src, other_stage).map_err(|errs| {
                errs.into_iter()
                    .map(|mut e| {
                        e.message = format!(
                            "{} (line {}): {}",
                            name.as_deref().unwrap_or("its pair"),
                            e.line + 1,
                            e.message
                        );
                        e.line = 0;
                        e.column = 0;
                        e.length = 0;
                        e
                    })
                    .collect::<Vec<_>>()
            })?;
            Some(m)
        }
        None if stage == naga::ShaderStage::Vertex => {
            return Err(vec![CompileError::general(format!(
                "A vertex shader is drawn with its fragment shader: put `{}` beside it.",
                path.with_extension("frag")
                    .file_name()
                    .map(|n| n.to_string_lossy().to_string())
                    .unwrap_or_default()
            ))]);
        }
        None => None,
    };
    let (vertex, fragment) = match stage {
        naga::ShaderStage::Vertex => (Some(this), other.expect("a pair")),
        _ => (other, this),
    };
    let fragment_wgsl = to_wgsl(&fragment)?;
    let mut program = from_module(&fragment, &fragment_wgsl, &fragment_wgsl, y_up)?;
    if let Some(v) = vertex {
        let entry = v
            .entry_points
            .iter()
            .find(|e| e.stage == naga::ShaderStage::Vertex)
            .map(|e| e.name.clone())
            .unwrap_or_else(|| "main".into());
        program.vertex = Some(Stage {
            wgsl: to_wgsl(&v)?,
            entry,
        });
        // Both stages' uniforms, one buffer per group and binding.
        for u in uniforms(&v) {
            match program
                .uniforms
                .iter()
                .find(|x| (x.group, x.binding) == (u.group, u.binding))
            {
                Some(x) if *x != u => {
                    return Err(vec![CompileError::general(format!(
                        "`{}` and `{}` share set {} binding {} but differ.",
                        x.name, u.name, u.group, u.binding
                    ))]);
                }
                Some(_) => {}
                None => program.uniforms.push(u),
            }
        }
    }
    Ok(program)
}

/// A GLSL stage as a checked naga module, and whether it was the Book of
/// Shaders' style (rewritten, its `y` up).
fn glsl_module(
    text: &str,
    stage: naga::ShaderStage,
) -> Result<(naga::Module, bool), Vec<CompileError>> {
    let es = !text.lines().any(|l| l.trim_start().starts_with("#version"));
    let (source, shift) = if es && stage == naga::ShaderStage::Fragment {
        book_of_shaders(text)
    } else {
        (text.to_string(), 0)
    };
    let back = |e: CompileError| CompileError {
        line: e.line.saturating_sub(shift),
        ..e
    };
    let module = naga::front::glsl::Frontend::default()
        .parse(&naga::front::glsl::Options::from(stage), &source)
        .map_err(|errs| {
            errs.errors
                .iter()
                .map(|e| {
                    let at = place(&source, e.meta.location(&source));
                    back(error(at, e.kind.to_string()))
                })
                .collect::<Vec<_>>()
        })?;
    validate(&module, &source).map_err(|v| v.into_iter().map(back).collect::<Vec<_>>())?;
    Ok((module, es))
}

fn to_wgsl(module: &naga::Module) -> Result<String, Vec<CompileError>> {
    let info = naga::valid::Validator::new(
        naga::valid::ValidationFlags::all(),
        naga::valid::Capabilities::all(),
    )
    .validate(module)
    .map_err(|e| vec![CompileError::general(e.as_inner().to_string())])?;
    naga::back::wgsl::write_string(module, &info, naga::back::wgsl::WriterFlags::empty())
        .map_err(|e| vec![CompileError::general(format!("as WGSL: {e}"))])
}

/// The Book of Shaders' GLSL ES as GLSL 450, and how many lines it put
/// before the shader's own (to put errors back where they were):
///
/// - `#version 450` first, then one line of declarations: the loose
///   `uniform`s gathered into a block (with `u_resolution`, which
///   `gl_FragCoord` needs, if the shader has none), the output for
///   `gl_FragColor`, and `oxide_frag_coord()`, `gl_FragCoord` from the
///   bottom;
/// - the shader's own lines after, each where it was: `precision`
///   statements and `#ifdef GL_ES … #endif` blocks blanked, loose uniforms
///   blanked (they're in the block), `gl_FragColor` and `gl_FragCoord`
///   renamed.
fn book_of_shaders(text: &str) -> (String, usize) {
    let mut fields = Vec::new();
    let mut body = Vec::new();
    let mut in_es = false;
    for line in text.lines() {
        let t = line.trim();
        if t.starts_with("#ifdef GL_ES") {
            in_es = true;
            body.push(String::new());
            continue;
        }
        if in_es {
            if t.starts_with("#endif") {
                in_es = false;
            }
            body.push(String::new());
            continue;
        }
        if t.starts_with("precision ") {
            body.push(String::new());
            continue;
        }
        if let Some(rest) = t.strip_prefix("uniform ")
            && !rest.contains('{')
            && !rest.contains("sampler")
        {
            // `uniform vec2 u_resolution;` (or with a precision first).
            let decl = rest
                .trim_end_matches(';')
                .split_whitespace()
                .filter(|w| !matches!(*w, "lowp" | "mediump" | "highp"))
                .collect::<Vec<_>>()
                .join(" ");
            fields.push(format!("{decl};"));
            body.push(String::new());
            continue;
        }
        body.push(
            line.replace("gl_FragColor", "oxide_frag_color")
                .replace("gl_FragCoord", "oxide_frag_coord()"),
        );
    }
    if !fields.iter().any(|f| f.ends_with(" u_resolution;")) {
        fields.push("vec2 u_resolution;".into());
    }
    let header = format!(
        "layout(set = 0, binding = 0) uniform OxideUniforms {{ {} }}; \
         layout(location = 0) out vec4 oxide_frag_color; \
         vec4 oxide_frag_coord() {{ return vec4(gl_FragCoord.x, u_resolution.y - gl_FragCoord.y, gl_FragCoord.z, gl_FragCoord.w); }}",
        fields.join(" ")
    );
    (format!("#version 450\n{header}\n{}\n", body.join("\n")), 2)
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn fixture(name: &str) -> (PathBuf, String) {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../fixtures/viewers/shaders")
            .join(name);
        let text = std::fs::read_to_string(&path).unwrap();
        (path, text)
    }

    fn program(name: &str) -> Program {
        let (path, text) = fixture(name);
        prepare(&path, &text).unwrap_or_else(|e| panic!("{name}: {e:?}"))
    }

    fn user_fields(p: &Program) -> Vec<(String, FieldKind)> {
        p.user_fields()
            .map(|(_, f)| (f.name.clone(), f.kind))
            .collect()
    }

    #[test]
    fn wgsl_fragment_alone() {
        let p = program("plasma.wgsl");
        assert!(p.vertex.is_none(), "OxIDE's vertex stage");
        assert_eq!(p.fragment.entry, "fs_main");
        assert!(p.animated(), "it reads time");
        let u = &p.uniforms[0];
        assert_eq!((u.name.as_str(), u.group, u.binding), ("params", 0, 0));
        assert_eq!(
            user_fields(&p),
            [
                ("speed".into(), FieldKind::Scalar(Scalar::F32)),
                ("scale".into(), FieldKind::Scalar(Scalar::F32)),
                ("tint".into(), FieldKind::Vector(3, Scalar::F32)),
            ]
        );
        // naga's layout: `resolution` after three floats, aligned to 8;
        // `tint` to 16.
        let at = |n: &str| u.fields.iter().find(|f| f.name == n).unwrap().offset;
        assert_eq!((at("resolution"), at("tint")), (16, 32));
        assert_eq!(u.size, 48);
    }

    #[test]
    fn wgsl_vertex_and_fragment() {
        let p = program("wave.wgsl");
        assert_eq!(p.vertex.as_ref().map(|v| v.entry.as_str()), Some("vs_main"));
        assert_eq!(
            user_fields(&p).into_iter().map(|f| f.0).collect::<Vec<_>>(),
            ["amplitude", "frequency", "light"]
        );
        let kinds = user_fields(&program("uniforms.wgsl"));
        assert!(kinds.contains(&("bands".into(), FieldKind::Scalar(Scalar::I32))));
        assert!(kinds.contains(&("seed".into(), FieldKind::Scalar(Scalar::U32))));
        assert!(kinds.contains(&("weights".into(), FieldKind::Vector(4, Scalar::F32))));
    }

    #[test]
    fn errors_are_placed() {
        let (path, text) = fixture("broken.wgsl");
        let errs = prepare(&path, &text).unwrap_err();
        let line = text
            .lines()
            .position(|l| l.contains("return vec3f"))
            .unwrap();
        assert_eq!(errs[0].line, line, "{errs:?}");
        eprintln!("BROKEN: {}", errs[0].message);
        assert!(!errs[0].message.contains("naga::"), "{}", errs[0].message);
        let errs = prepare(Path::new("x.wgsl"), "fn f() -> i32 { return 1.5 }").unwrap_err();
        assert_eq!(errs[0].line, 0, "{errs:?}");
        assert!(!errs[0].message.is_empty());
    }

    #[test]
    fn glsl_450_and_pairs() {
        let p = program("checker.frag");
        assert!(p.vertex.is_none());
        assert!(!p.y_up);
        assert_eq!(
            user_fields(&p).into_iter().map(|f| f.0).collect::<Vec<_>>(),
            ["cells", "tint"]
        );
        // Either file of a pair opens both, with both stages' uniforms.
        for name in ["lit.vert", "lit.frag"] {
            let p = program(name);
            assert!(p.vertex.is_some(), "{name}");
            let mut fields: Vec<_> = user_fields(&p).into_iter().map(|f| f.0).collect();
            fields.sort();
            assert_eq!(fields, ["albedo", "light_dir", "twist"], "{name}");
            assert_eq!(p.uniforms.len(), 2, "{name}");
        }
        let lone = prepare(
            Path::new("/nowhere/lone.vert"),
            "#version 450\nvoid main() { gl_Position = vec4(0.0); }",
        )
        .unwrap_err();
        assert!(lone[0].message.contains("lone.frag"), "{lone:?}");
    }

    #[test]
    fn book_of_shaders_is_rewritten() {
        let p = program("book-of-shaders.frag");
        assert!(p.y_up, "gl_FragCoord from the bottom");
        assert!(p.animated());
        assert_eq!(p.uniforms.len(), 1);
        let names: Vec<_> = p.uniforms[0]
            .fields
            .iter()
            .map(|f| f.name.clone())
            .collect();
        assert_eq!(names, ["u_resolution", "u_mouse", "u_time"]);
        assert_eq!(p.user_fields().count(), 0, "all three are built-ins");
        // An error is put back on the shader's own line.
        let text = "uniform float u_time;\nvoid main() {\n    gl_FragColor = vec4(u_tme);\n}\n";
        let errs = prepare(Path::new("e.frag"), text).unwrap_err();
        assert_eq!(errs[0].line, 2, "{errs:?}");
    }

    /// The renderer draws what this makes: each fixture's program
    /// compiles on the GPU.
    #[test]
    fn the_renderer_takes_every_fixture() {
        use oxide_render::shader_preview::{PreviewEvent, ShaderPreview};
        use std::sync::Arc;
        let preview = ShaderPreview::new(Arc::new(|| {}));
        let names = [
            "plasma.wgsl",
            "wave.wgsl",
            "uniforms.wgsl",
            "checker.frag",
            "lit.vert",
            "book-of-shaders.frag",
        ];
        for name in names {
            preview.set_program(program(name));
        }
        let mut done = Vec::new();
        for _ in 0..2000 {
            done.extend(preview.take_events());
            if done.len() == names.len() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        for (name, e) in names.iter().zip(&done) {
            assert_eq!(e, &PreviewEvent::Compiled(Ok(())), "{name}");
        }
        assert_eq!(done.len(), names.len());
    }
}
