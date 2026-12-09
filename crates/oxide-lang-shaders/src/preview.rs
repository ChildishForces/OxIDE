//! The shader preview's language side (D-554, D-1121):
//! a shader file's text turned into the WGSL [`Program`] the preview's
//! renderer draws, its uniforms and textures found, or its errors where
//! they are.
//!
//! - **WGSL** is parsed and checked by naga, and drawn as it is.
//! - **GLSL 450** (Vulkan-style) is read by naga and written out as WGSL. A
//!   vertex shader and its fragment shader are paired by name (`lit.vert`
//!   with `lit.frag`): either opens the pair. A vertex shader with no
//!   fragment shader beside it is drawn with the preview's own
//!   ([`OXIDE_FRAGMENT`]).
//! - **GLSL ES 1.0** (WebGL's and Three.js's: no `#version`, loose
//!   `uniform`s, `attribute`, `varying`, `gl_FragColor`, `texture2D`) is
//!   rewritten into GLSL 450 first ([`es`]): the uniforms of both stages
//!   gathered into one block, attributes onto the mesh's by name, varyings
//!   paired by name, samplers split into a texture and a sampler,
//!   `gl_FragCoord` measured from the bottom, and Three.js's built-ins
//!   (`position`, `uv`, `projectionMatrix`, `modelViewMatrix`, …) declared
//!   where a shader uses them without declaring them.
//! - **Switches:** the names a shader tests with `#ifdef` (and doesn't
//!   define) are the program's `defines`; the ones turned on are defined
//!   before the shader's own lines.
//! - **Uniforms and textures** come from naga's module: every
//!   `var<uniform>` (a block in GLSL), its group, binding and size, and its
//!   fields' names, offsets and types, as naga lays them out; every 2D
//!   texture and sampler.
//!
//! - **Metal** is read for its entry points and uniforms and compiled by
//!   macOS's own Metal (`crate::metal`, D-556).

use std::path::Path;

use oxide_render::shader_preview::{
    CompileError, Field, FieldKind, OXIDE_FRAGMENT, Program, Scalar, Stage, TextureSlot,
    UniformBuffer,
};

/// A shader file as a preview's program, or why it can't be one; `defines`
/// are the switches turned on (of those a program found, `Program::defines`).
pub fn prepare(path: &Path, text: &str, defines: &[String]) -> Result<Program, Vec<CompileError>> {
    let ext = path
        .extension()
        .map(|e| e.to_string_lossy().to_lowercase())
        .unwrap_or_default();
    match ext.as_str() {
        "wgsl" => wgsl(text),
        "metal" => crate::metal::prepare(text, defines),
        _ => glsl(path, &ext, text, defines),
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
        source: text.to_string(),
        entry,
    });
    let mut program = Program {
        vertex,
        fragment: Stage {
            source: text.to_string(),
            entry: fragment,
        },
        ..Default::default()
    };
    add_resources(&mut program, &module)?;
    check_groups(&program)?;
    Ok(program)
}

/// A module's uniform buffers, textures and samplers added to `program`'s
/// (a pair's stages share theirs: one per group and binding, and two that
/// differ there are an error).
fn add_resources(program: &mut Program, module: &naga::Module) -> Result<(), Vec<CompileError>> {
    let clash = |a: &str, b: &str, group: u32, binding: u32| {
        vec![CompileError::general(format!(
            "`{a}` and `{b}` share set {group} binding {binding} but differ."
        ))]
    };
    for u in uniforms(module) {
        match program
            .uniforms
            .iter()
            .find(|x| (x.group, x.binding) == (u.group, u.binding))
        {
            Some(x) if *x != u => return Err(clash(&x.name, &u.name, u.group, u.binding)),
            Some(_) => {}
            None => program.uniforms.push(u),
        }
    }
    let (textures, samplers) = images(module)?;
    for t in textures {
        match program
            .textures
            .iter()
            .find(|x| (x.group, x.binding) == (t.group, t.binding))
        {
            Some(x) if *x != t => return Err(clash(&x.name, &t.name, t.group, t.binding)),
            Some(_) => {}
            None => program.textures.push(t),
        }
    }
    for s in samplers {
        if !program.samplers.contains(&s) {
            program.samplers.push(s);
        }
    }
    Ok(())
}

/// OxIDE's vertex stage uses bind group 3 (D-553): a fragment shader on its
/// own keeps to groups 0 to 2.
fn check_groups(program: &Program) -> Result<(), Vec<CompileError>> {
    let own_vertex = program.vertex.is_none();
    let bindings = program
        .uniforms
        .iter()
        .map(|u| (u.name.clone(), u.group))
        .chain(program.textures.iter().map(|t| (t.name.clone(), t.group)))
        .chain(
            program
                .samplers
                .iter()
                .map(|&(g, b)| (format!("sampler {b}"), g)),
        );
    let too_high: Vec<_> = bindings
        .filter(|&(_, group)| group > 3 || (group == 3 && own_vertex))
        .map(|(name, group)| {
            CompileError::general(format!(
                "`{name}` is in bind group {group}: the preview's own vertex stage uses group 3, so a fragment shader's uniforms use groups 0 to 2."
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

/// Textures, and samplers by group and binding.
type Images = (Vec<TextureSlot>, Vec<(u32, u32)>);

/// Every 2D texture and sampler the module declares: the textures by name,
/// the samplers by group and binding. Other kinds of texture (cubes,
/// arrays, depth, integers) and comparison samplers are errors: the preview
/// has only 2D pictures and one sampler.
fn images(module: &naga::Module) -> Result<Images, Vec<CompileError>> {
    let mut textures = Vec::new();
    let mut samplers = Vec::new();
    for (_, var) in module.global_variables.iter() {
        let (naga::AddressSpace::Handle, Some(binding)) = (var.space, &var.binding) else {
            continue;
        };
        let name = var
            .name
            .clone()
            .unwrap_or_else(|| format!("texture{}", binding.binding));
        match &module.types[var.ty].inner {
            naga::TypeInner::Image {
                dim: naga::ImageDimension::D2,
                arrayed: false,
                class:
                    naga::ImageClass::Sampled {
                        kind: naga::ScalarKind::Float,
                        multi: false,
                    },
            } => textures.push(TextureSlot {
                name,
                group: binding.group,
                binding: binding.binding,
            }),
            naga::TypeInner::Sampler { comparison: false } => {
                samplers.push((binding.group, binding.binding));
            }
            _ => {
                return Err(vec![CompileError::general(format!(
                    "`{name}`: the preview gives 2D float textures and their samplers only."
                ))]);
            }
        }
    }
    Ok((textures, samplers))
}

// ── GLSL ─────────────────────────────────────────────────────────────────

/// A GLSL file (and its pair) as WGSL.
fn glsl(
    path: &Path,
    ext: &str,
    text: &str,
    defines: &[String],
) -> Result<Program, Vec<CompileError>> {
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
    let vertex_first = stage == naga::ShaderStage::Vertex;
    // Its pair, by name: `lit.vert` with `lit.frag`.
    let pair_ext = if vertex_first {
        ["frag", "fs"]
    } else {
        ["vert", "vs"]
    };
    let pair = match pair_ext
        .iter()
        .map(|e| path.with_extension(e))
        .find(|p| p.is_file())
    {
        Some(p) => {
            let src = std::fs::read_to_string(&p)
                .map_err(|e| vec![CompileError::general(format!("{}: {e}", p.display()))])?;
            let name = p
                .file_name()
                .map_or_else(|| "its pair".into(), |n| n.to_string_lossy().to_string());
            Some((name, src))
        }
        None => None,
    };
    let pair_text = pair.as_ref().map(|(_, t)| t.as_str());
    let (vertex_text, fragment_text) = if vertex_first {
        (Some(text), pair_text)
    } else {
        (pair_text, Some(text))
    };
    // The pair's errors are put at this file's start, naming the pair.
    let in_pair = |errs: Vec<CompileError>| -> Vec<CompileError> {
        let name = pair.as_ref().map_or("its pair", |(n, _)| n.as_str());
        errs.into_iter()
            .map(|e| CompileError::general(format!("{name} (line {}): {}", e.line + 1, e.message)))
            .collect()
    };
    // The switches either stage tests; those turned on are defined in both.
    let mut found = Vec::new();
    for t in [vertex_text, fragment_text].into_iter().flatten() {
        for s in crate::glsl_es::switches(t) {
            if !found.contains(&s) {
                found.push(s);
            }
        }
    }
    let on: Vec<String> = found
        .iter()
        .filter(|s| defines.contains(s))
        .cloned()
        .collect();
    let shared = crate::glsl_es::Shared::new(vertex_text, fragment_text);
    let compile = |src: &str, st: naga::ShaderStage| {
        let this = (st == naga::ShaderStage::Vertex) == vertex_first;
        glsl_module(src, st, &shared, &on).map_err(|e| if this { e } else { in_pair(e) })
    };
    let vertex = vertex_text
        .map(|t| compile(t, naga::ShaderStage::Vertex))
        .transpose()?;
    let fragment = fragment_text
        .map(|t| compile(t, naga::ShaderStage::Fragment))
        .transpose()?;
    // GLSL ES's `y` runs up: its fragment shader's, or a lone vertex
    // shader's.
    let y_up = fragment_text
        .or(vertex_text)
        .is_some_and(crate::glsl_es::is_es);
    let mut program = Program {
        y_up,
        defines: found,
        ..Default::default()
    };
    match &fragment {
        Some(f) => {
            program.fragment = Stage {
                source: to_wgsl(f)?,
                entry: entry_name(f, naga::ShaderStage::Fragment),
            };
            add_resources(&mut program, f)?;
        }
        // A vertex shader alone: drawn with the preview's fragment stage.
        None => {
            program.fragment = Stage {
                source: OXIDE_FRAGMENT.to_string(),
                entry: "oxide_fragment".into(),
            };
        }
    }
    if let Some(v) = &vertex {
        program.vertex = Some(Stage {
            source: to_wgsl(v)?,
            entry: entry_name(v, naga::ShaderStage::Vertex),
        });
        add_resources(&mut program, v)?;
    }
    check_groups(&program)?;
    Ok(program)
}

fn entry_name(module: &naga::Module, stage: naga::ShaderStage) -> String {
    module
        .entry_points
        .iter()
        .find(|e| e.stage == stage)
        .map_or_else(|| "main".into(), |e| e.name.clone())
}

/// A GLSL stage as a checked naga module: GLSL ES rewritten into GLSL 450
/// first (`crate::glsl_es`), the switches turned on defined, and errors put
/// back on the shader's own lines.
fn glsl_module(
    text: &str,
    stage: naga::ShaderStage,
    shared: &crate::glsl_es::Shared,
    defines: &[String],
) -> Result<naga::Module, Vec<CompileError>> {
    let (source, inserted) = if crate::glsl_es::is_es(text) {
        crate::glsl_es::rewrite(text, stage == naga::ShaderStage::Vertex, shared, defines)?
    } else {
        crate::glsl_es::with_defines(text, defines)
    };
    let back = |e: CompileError| CompileError {
        line: inserted.back(e.line),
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
    Ok(module)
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
        prepare(&path, &text, &[]).unwrap_or_else(|e| panic!("{name}: {e:?}"))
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
        let errs = prepare(&path, &text, &[]).unwrap_err();
        let line = text
            .lines()
            .position(|l| l.contains("return vec3f"))
            .unwrap();
        assert_eq!(errs[0].line, line, "{errs:?}");
        eprintln!("BROKEN: {}", errs[0].message);
        assert!(!errs[0].message.contains("naga::"), "{}", errs[0].message);
        let errs = prepare(Path::new("x.wgsl"), "fn f() -> i32 { return 1.5 }", &[]).unwrap_err();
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
        // A vertex shader alone: the preview's fragment stage draws it.
        let lone = prepare(
            Path::new("/nowhere/lone.vert"),
            "#version 450\nvoid main() { gl_Position = vec4(0.0); }",
            &[],
        )
        .unwrap();
        assert!(lone.vertex.is_some());
        assert_eq!(lone.fragment.entry, "oxide_fragment");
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
        let errs = prepare(Path::new("e.frag"), text, &[]).unwrap_err();
        assert_eq!(errs[0].line, 2, "{errs:?}");
    }

    /// WebGL's GLSL ES pair: the attribute on the mesh's position, the
    /// varying in both stages, the sampler a texture, `u_res` and `u_dpr`
    /// built-ins, and `GRAIN` a switch, defined only when it's on.
    #[test]
    fn webgl_pairs_are_rewritten() {
        for name in ["webgl.vert", "webgl.frag"] {
            let p = program(name);
            assert!(p.y_up && p.vertex.is_some(), "{name}");
            assert_eq!(p.textures.len(), 1, "{name}");
            assert_eq!(p.textures[0].name, "u_img");
            assert_eq!(p.samplers.len(), 1);
            assert_eq!(p.defines, ["GRAIN"]);
            let fields: Vec<_> = user_fields(&p).into_iter().map(|f| f.0).collect();
            assert_eq!(fields, ["u_radius"], "{name}");
        }
        let (path, text) = fixture("webgl.frag");
        let off = prepare(&path, &text, &[]).unwrap();
        let on = prepare(&path, &text, &["GRAIN".into()]).unwrap();
        assert_ne!(off.fragment.source, on.fragment.source, "GRAIN defined");
        assert!(on.fragment.source.contains("sin("));
    }

    /// Three.js's built-ins declared where they're used, filled in by the
    /// preview; its uniforms in the panel.
    #[test]
    fn three_js_built_ins_are_declared() {
        let p = program("three.vert");
        let names: Vec<_> = p.uniforms[0]
            .fields
            .iter()
            .map(|f| f.name.clone())
            .collect();
        for n in [
            "projectionMatrix",
            "modelViewMatrix",
            "normalMatrix",
            "uTime",
        ] {
            assert!(names.iter().any(|x| x == n), "{n} in {names:?}");
        }
        assert!(p.animated());
        let fields: Vec<_> = user_fields(&p).into_iter().map(|f| f.0).collect();
        assert_eq!(fields, ["uColor", "uStripes"]);
    }

    /// GLSL ES's mistakes the preview can name, on their lines: an
    /// attribute the mesh hasn't, a varying only a vertex shader could
    /// give, a cube texture.
    #[test]
    fn glsl_es_errors_are_placed() {
        let err = |path: &str, text: &str| prepare(Path::new(path), text, &[]).unwrap_err();
        let e = err(
            "/nowhere/a.vert",
            "attribute vec3 position;\nattribute float a_weight;\nvoid main() { gl_Position = vec4(position * a_weight, 1.0); }",
        );
        assert_eq!(e[0].line, 1, "{e:?}");
        let e = err(
            "/nowhere/b.frag",
            "varying vec3 v_world;\nvoid main() { gl_FragColor = vec4(v_world, 1.0); }",
        );
        assert_eq!(e[0].line, 0, "{e:?}");
        assert!(e[0].message.contains("vertex shader"), "{e:?}");
        let e = err(
            "/nowhere/c.frag",
            "\nuniform samplerCube u_sky;\nvoid main() { gl_FragColor = vec4(1.0); }",
        );
        assert_eq!(e[0].line, 1, "{e:?}");
        // A lone fragment shader's `vUv` is the preview's `uv`, from the
        // bottom; a naga error after the inserted lines is on its own line.
        let ok = prepare(
            Path::new("/nowhere/d.frag"),
            "varying vec2 vUv;\nvoid main() { gl_FragColor = vec4(vUv, 0.0, 1.0); }",
            &[],
        )
        .unwrap();
        assert!(ok.vertex.is_none() && ok.y_up);
        let e = err(
            "/nowhere/e.frag",
            "#define X 1\nvoid main() {\n  gl_FragColor = vec4(nope);\n}",
        );
        assert_eq!(e[0].line, 2, "{e:?}");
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
            "webgl.vert",
            "three.frag",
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
