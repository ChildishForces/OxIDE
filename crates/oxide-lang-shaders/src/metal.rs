//! Metal shaders for the preview (D-556): compiled by macOS's own Metal
//! (the renderer hands the source to it as it is, a native program), so
//! here they're only read for what the preview needs:
//!
//! - **the entry points:** the first `fragment` function, and a `vertex`
//!   function if there is one; without one, OxIDE's is added to the source
//!   (`oxide_vertex`: the mesh's position, normal and uv at
//!   `[[attribute(0..2)]]`, its colour at `(3)`; out `uv` at
//!   `[[user(locn0)]]`, the normal at `(locn1)` and the colour at `(locn2)`), its matrices in a buffer after the shader's own;
//! - **the uniforms:** each entry point's `constant T &name [[buffer(n)]]`
//!   (or `constant T *name`), and struct `T`'s fields laid out by Metal's
//!   rules (a `float3` takes 16 bytes, a matrix columns of vectors).
//!
//! - **the textures and samplers:** each `texture2d<float> name
//!   [[texture(n)]]` and `sampler name [[sampler(n)]]` (D-1121);
//! - **the switches** it tests (`#ifdef NAME`), those turned on defined
//!   before its first line, then `#line 1`.
//!
//! Each buffer slot becomes binding `n` of group 0 (the renderer's layout
//! gives group 0's bindings slots in order), gaps filled with small empty
//! buffers, so slot `n` is what the shader reads. Textures and samplers
//! are counted apart, so theirs are bindings 500 + `n` and 700 + `n`. Off macOS, Metal isn't
//! there to compile them: the preview says so.

use std::collections::BTreeMap;

use oxide_render::shader_preview::{
    CompileError, Field, FieldKind, Program, Scalar, Stage, TextureSlot, UniformBuffer,
};

/// Texture slot `n` is group 0's binding `TEXTURE_BINDING + n`, sampler
/// slot `n` `SAMPLER_BINDING + n`: after the buffers, each kind in slot
/// order, as wgpu-hal's Metal backend counts each kind's slots in the
/// layout's order.
const TEXTURE_BINDING: u32 = 500;
const SAMPLER_BINDING: u32 = 700;
use regex::Regex;

/// A Metal file as a native program, or why not; `defines`: the switches
/// turned on (of those it tests, `crate::glsl_es::switches`), defined
/// before its first line, a `#line 1` after them so Metal's errors keep
/// their lines.
pub fn prepare(text: &str, defines: &[String]) -> Result<Program, Vec<CompileError>> {
    if !cfg!(target_os = "macos") {
        return Err(vec![CompileError::general(
            "Metal shaders are drawn with macOS's own Metal compiler: open this on a Mac to see it.",
        )]);
    }
    let code = without_comments(text);
    let entry = |stage: &str| {
        let re = Regex::new(&format!(r"\b{stage}\s+[\w:<>]+\s+(\w+)\s*\(")).unwrap();
        re.captures(&code)
            .map(|c| (c[1].to_string(), c.get(0).unwrap().end()))
    };
    let Some((fragment, fragment_at)) = entry("fragment") else {
        return Err(vec![CompileError::general(
            "No fragment function: the preview draws a `fragment` function.",
        )]);
    };
    let vertex = entry("vertex");
    // The buffers each entry point reads.
    let mut slots: BTreeMap<u32, (String, String)> = BTreeMap::new();
    let mut add = |at: usize| -> Result<(), Vec<CompileError>> {
        for (slot, ty, name) in buffers(&code, at) {
            match slots.get(&slot) {
                Some((t, _)) if *t != ty => {
                    return Err(vec![CompileError::general(format!(
                        "`[[buffer({slot})]]` is `{t}` in one function and `{ty}` in another."
                    ))]);
                }
                _ => {
                    slots.insert(slot, (ty, name));
                }
            }
        }
        Ok(())
    };
    add(fragment_at)?;
    if let Some((_, at)) = &vertex {
        add(*at)?;
    }
    // Its textures and samplers, by slot.
    let mut textures: BTreeMap<u32, String> = BTreeMap::new();
    let mut samplers: Vec<u32> = Vec::new();
    for at in std::iter::once(fragment_at).chain(vertex.as_ref().map(|v| v.1)) {
        let (t, s) = images(&code, at)?;
        for (slot, name) in t {
            textures.entry(slot).or_insert(name);
        }
        for slot in s {
            if !samplers.contains(&slot) {
                samplers.push(slot);
            }
        }
    }
    let structs = structs(&code);
    let mut uniforms = Vec::new();
    for (&slot, (ty, name)) in &slots {
        let (size, fields) = match structs.get(ty) {
            Some(members) => layout(members, &structs),
            None => match field_kind(ty) {
                // A lone number or vector: one field, named for the
                // parameter.
                Some((kind, size, _)) => (
                    size,
                    vec![Field {
                        name: name.clone(),
                        offset: 0,
                        kind,
                    }],
                ),
                None => (16, Vec::new()),
            },
        };
        uniforms.push(UniformBuffer {
            name: name.clone(),
            group: 0,
            binding: slot,
            size,
            fields,
        });
    }
    // Slots the shader skips: small empty buffers, so the layout's slots
    // are the shader's.
    let next = slots.keys().next_back().map_or(0, |n| n + 1);
    for slot in 0..next {
        if !slots.contains_key(&slot) {
            uniforms.push(UniformBuffer {
                name: format!("unused{slot}"),
                group: 0,
                binding: slot,
                size: 16,
                fields: Vec::new(),
            });
        }
    }
    let (source, vertex_entry) = match vertex {
        Some((name, _)) => (text.to_string(), name),
        None => {
            uniforms.push(UniformBuffer {
                name: "oxide_view".into(),
                group: 0,
                binding: next,
                size: 128,
                fields: vec![
                    Field {
                        name: "mvp".into(),
                        offset: 0,
                        kind: FieldKind::Matrix {
                            columns: 4,
                            rows: 4,
                        },
                    },
                    Field {
                        name: "model".into(),
                        offset: 64,
                        kind: FieldKind::Matrix {
                            columns: 4,
                            rows: 4,
                        },
                    },
                ],
            });
            (
                format!("{text}\n{}", oxide_vertex(next)),
                "oxide_vertex".to_string(),
            )
        }
    };
    uniforms.sort_by_key(|u| u.binding);
    let found = crate::glsl_es::switches(text);
    let mut prefix: String = found
        .iter()
        .filter(|s| defines.contains(s))
        .map(|s| format!("#define {s} 1\n"))
        .collect();
    if !prefix.is_empty() {
        prefix.push_str("#line 1\n");
    }
    let source = prefix + &source;
    Ok(Program {
        vertex: Some(Stage {
            source: source.clone(),
            entry: vertex_entry,
        }),
        fragment: Stage {
            source,
            entry: fragment,
        },
        uniforms,
        native: true,
        defines: found,
        // Every slot up to the last (a skipped one gets the sample
        // picture, nameless, so the panel has no row for it).
        textures: (0..textures.keys().next_back().map_or(0, |n| n + 1))
            .map(|slot| TextureSlot {
                name: textures.get(&slot).cloned().unwrap_or_default(),
                group: 0,
                binding: TEXTURE_BINDING + slot,
            })
            .collect(),
        samplers: (0..samplers.iter().max().map_or(0, |n| n + 1))
            .map(|slot| (0, SAMPLER_BINDING + slot))
            .collect(),
        ..Default::default()
    })
}

/// OxIDE's vertex function, its matrices at `[[buffer(slot)]]`.
fn oxide_vertex(slot: u32) -> String {
    format!(
        "\n// OxIDE's vertex function (the shader preview's, D-556).\n\
struct OxideVertexIn {{ float3 position [[attribute(0)]]; float3 normal [[attribute(1)]]; float2 uv [[attribute(2)]]; float3 color [[attribute(3)]]; }};\n\
struct OxideVertexOut {{ float4 position [[position]]; float2 uv [[user(locn0)]]; float3 normal [[user(locn1)]]; float3 color [[user(locn2)]]; }};\n\
struct OxideView {{ float4x4 mvp; float4x4 model; }};\n\
vertex OxideVertexOut oxide_vertex(OxideVertexIn in [[stage_in]], constant OxideView &oxide_view [[buffer({slot})]]) {{\n\
    OxideVertexOut out;\n\
    out.position = oxide_view.mvp * float4(in.position, 1.0);\n\
    out.uv = in.uv;\n\
    out.color = in.color;\n\
    out.normal = (oxide_view.model * float4(in.normal, 0.0)).xyz;\n\
    return out;\n\
}}\n"
    )
}

/// The text with its comments blanked (same length, so places hold).
pub(crate) fn without_comments(text: &str) -> String {
    let b = text.as_bytes();
    let mut out = String::with_capacity(text.len());
    let mut i = 0;
    while i < b.len() {
        if b[i..].starts_with(b"//") {
            while i < b.len() && b[i] != b'\n' {
                out.push(' ');
                i += 1;
            }
        } else if b[i..].starts_with(b"/*") {
            while i < b.len() && !b[i..].starts_with(b"*/") {
                out.push(if b[i] == b'\n' { '\n' } else { ' ' });
                i += 1;
            }
            if i < b.len() {
                out.push_str("  ");
                i += 2;
            }
        } else {
            let c = text[i..].chars().next().unwrap();
            out.push(c);
            i += c.len_utf8();
        }
    }
    out
}

/// The `constant` buffers in the parameter list that starts at `at` (just
/// after its `(`): slot, type, name.
fn buffers(code: &str, at: usize) -> Vec<(u32, String, String)> {
    let params = params(code, at);
    let re =
        Regex::new(r"constant\s+([\w:]+)\s*[&*]\s*(\w+)\s*\[\[\s*buffer\s*\(\s*(\d+)\s*\)\s*\]\]")
            .unwrap();
    re.captures_iter(params)
        .filter_map(|c| Some((c[3].parse().ok()?, c[1].to_string(), c[2].to_string())))
        .collect()
}

/// The textures and samplers in the parameter list that starts at `at`:
/// each `texture2d<float> name [[texture(n)]]` (or `half`) by slot, and
/// each `sampler name [[sampler(n)]]`'s slot. Other textures are errors:
/// the preview has only 2D pictures.
fn images(code: &str, at: usize) -> Result<Images, Vec<CompileError>> {
    let params = params(code, at);
    let texture =
        Regex::new(r"\b(\w+)\s*(?:<([^>]*)>)?\s+(\w+)\s*\[\[\s*texture\s*\(\s*(\d+)\s*\)\s*\]\]")
            .unwrap();
    let sampler = Regex::new(r"\bsampler\s+\w+\s*\[\[\s*sampler\s*\(\s*(\d+)\s*\)\s*\]\]").unwrap();
    let mut textures = Vec::new();
    for c in texture.captures_iter(params) {
        let args = c.get(2).map_or("", |m| m.as_str());
        let kind = args.split(',').next().unwrap_or("").trim();
        if &c[1] != "texture2d" || !matches!(kind, "float" | "half") {
            return Err(vec![CompileError::general(format!(
                "`{}` is a `{}`: the preview gives 2D float textures (`texture2d<float>`) only.",
                &c[3],
                c[0].split_whitespace().next().unwrap_or("")
            ))]);
        }
        textures.push((c[4].parse().unwrap_or(0), c[3].to_string()));
    }
    let samplers = sampler
        .captures_iter(params)
        .filter_map(|c| c[1].parse().ok())
        .collect();
    Ok((textures, samplers))
}

/// Textures by slot and name, and samplers' slots.
type Images = (Vec<(u32, String)>, Vec<u32>);

/// The parameter list that starts at `at` (just after its `(`).
fn params(code: &str, at: usize) -> &str {
    let mut depth = 1;
    let end = code[at..]
        .char_indices()
        .find(|&(_, c)| {
            match c {
                '(' => depth += 1,
                ')' => depth -= 1,
                _ => {}
            }
            depth == 0
        })
        .map_or(code.len(), |(i, _)| at + i);
    &code[at..end]
}

/// The structs: their members' types, names and array lengths, in order.
fn structs(code: &str) -> BTreeMap<String, Vec<(String, String, u32)>> {
    let re = Regex::new(r"struct\s+(\w+)\s*\{([^}]*)\}").unwrap();
    let member =
        Regex::new(r"^\s*([\w:]+)\s+(\w+)\s*(?:\[\s*(\d+)\s*\])?\s*(?:\[\[[^\]]*\]\])?\s*$")
            .unwrap();
    re.captures_iter(code)
        .map(|c| {
            let members = c[2]
                .split(';')
                .filter_map(|m| {
                    let m = member.captures(m)?;
                    let count = m.get(3).and_then(|n| n.as_str().parse().ok()).unwrap_or(0);
                    Some((m[1].to_string(), m[2].to_string(), count))
                })
                .collect();
            (c[1].to_string(), members)
        })
        .collect()
}

/// A Metal type's field kind, size and alignment (bytes), if the panel
/// can edit it.
fn field_kind(ty: &str) -> Option<(FieldKind, u32, u32)> {
    let ty = ty.trim_start_matches("metal::");
    let scalar = |s: &str| match s {
        "float" => Some(Scalar::F32),
        "int" => Some(Scalar::I32),
        "uint" => Some(Scalar::U32),
        _ => None,
    };
    if let Some(s) = scalar(ty) {
        return Some((FieldKind::Scalar(s), 4, 4));
    }
    if let Some(rest) = ty.strip_prefix("packed_") {
        let (base, n) = rest.split_at(rest.len() - 1);
        let n: u8 = n.parse().ok()?;
        let s = scalar(base)?;
        return Some((FieldKind::Vector(n, s), 4 * n as u32, 4));
    }
    if let Some((base, dims)) = ty.split_once(|c: char| c.is_ascii_digit()) {
        let digits = &ty[base.len()..];
        let _ = dims;
        if let Some((c, r)) = digits.split_once('x') {
            if base != "float" {
                return None;
            }
            let (columns, rows): (u8, u8) = (c.parse().ok()?, r.parse().ok()?);
            let col = if rows == 2 { 8 } else { 16 };
            return Some((
                FieldKind::Matrix { columns, rows },
                col * columns as u32,
                col,
            ));
        }
        let n: u8 = digits.parse().ok()?;
        let s = scalar(base)?;
        let (size, align) = match n {
            2 => (8, 8),
            3 | 4 => (16, 16),
            _ => return None,
        };
        return Some((FieldKind::Vector(n, s), size, align));
    }
    None
}

/// A struct's size and fields by Metal's layout: each member at its
/// alignment, the whole rounded up to the largest. Members the panel can't
/// edit (nested structs, arrays) still take their room.
fn layout(
    members: &[(String, String, u32)],
    structs: &BTreeMap<String, Vec<(String, String, u32)>>,
) -> (u32, Vec<Field>) {
    let mut at = 0u32;
    let mut max_align = 4u32;
    let mut fields = Vec::new();
    for (ty, name, count) in members {
        let (kind, size, align) = match field_kind(ty) {
            Some((k, s, a)) => (Some(k), s, a),
            None => match structs.get(ty) {
                Some(inner) => {
                    let (s, _) = layout(inner, structs);
                    (None, s, 16)
                }
                None => (None, 4, 4),
            },
        };
        max_align = max_align.max(align);
        at = at.next_multiple_of(align);
        let total = if *count > 0 {
            size.next_multiple_of(align) * count
        } else {
            size
        };
        if let (Some(kind), 0) = (kind, *count) {
            fields.push(Field {
                name: name.clone(),
                offset: at,
                kind,
            });
        }
        at += total;
    }
    (at.next_multiple_of(max_align), fields)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture(name: &str) -> String {
        std::fs::read_to_string(
            std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
                .join("../../fixtures/viewers/shaders")
                .join(name),
        )
        .unwrap()
    }

    #[test]
    fn metal_layouts() {
        assert_eq!(field_kind("float3").map(|k| (k.1, k.2)), Some((16, 16)));
        assert_eq!(
            field_kind("packed_float3").map(|k| (k.1, k.2)),
            Some((12, 4))
        );
        assert_eq!(field_kind("float4x4").map(|k| (k.1, k.2)), Some((64, 16)));
        assert_eq!(field_kind("float3x3").map(|k| (k.1, k.2)), Some((48, 16)));
        assert_eq!(field_kind("int2").map(|k| (k.1, k.2)), Some((8, 8)));
        let s = structs("struct P { float time; float rings; float3 tint; };");
        let (size, fields) = layout(&s["P"], &s);
        let at: Vec<_> = fields.iter().map(|f| (f.name.as_str(), f.offset)).collect();
        assert_eq!(at, [("time", 0), ("rings", 4), ("tint", 16)]);
        assert_eq!(size, 32);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn fragment_alone_gets_oxides_vertex() {
        let p = prepare(&fixture("rings.metal"), &[]).unwrap();
        assert!(p.native);
        assert_eq!(p.fragment.entry, "fragment_main");
        assert_eq!(p.vertex.as_ref().unwrap().entry, "oxide_vertex");
        assert!(
            p.fragment.source.contains("[[buffer(1)]]"),
            "after the shader's slot 0"
        );
        let names: Vec<_> = p
            .uniforms
            .iter()
            .map(|u| (u.name.as_str(), u.binding))
            .collect();
        assert_eq!(names, [("params", 0), ("oxide_view", 1)]);
        let user: Vec<_> = p.user_fields().map(|(_, f)| f.name.clone()).collect();
        assert_eq!(user, ["rings", "tint"]);
    }

    #[cfg(target_os = "macos")]
    #[test]
    fn vertex_and_fragment() {
        let p = prepare(&fixture("twist.metal"), &[]).unwrap();
        assert_eq!(p.vertex.as_ref().unwrap().entry, "vertex_main");
        assert_eq!(p.uniforms.len(), 1);
        let u = &p.uniforms[0];
        let at: Vec<_> = u
            .fields
            .iter()
            .map(|f| (f.name.as_str(), f.offset))
            .collect();
        assert_eq!(at, [("mvp", 0), ("time", 64), ("twist", 68)]);
        assert_eq!(u.size, 80);
        assert!(p.animated());
    }

    /// Both fixtures compile with macOS's Metal and draw.
    #[cfg(target_os = "macos")]
    #[test]
    fn metal_fixtures_compile_and_draw() {
        use oxide_render::shader_preview::{Mesh, PreviewEvent, ShaderPreview, View};
        use std::sync::Arc;
        let preview = ShaderPreview::new(Arc::new(|| {}));
        for name in ["rings.metal", "twist.metal"] {
            preview.set_program(prepare(&fixture(name), &[]).unwrap());
            preview.render(View {
                mesh: Mesh::Sphere,
                size: (64, 64),
                ..Default::default()
            });
            let mut events = Vec::new();
            for _ in 0..2000 {
                events.extend(preview.take_events());
                if events.len() >= 2 {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            assert_eq!(
                events.first(),
                Some(&PreviewEvent::Compiled(Ok(()))),
                "{name}: {events:?}"
            );
            assert!(
                matches!(
                    events.get(1),
                    Some(PreviewEvent::Frame {
                        width: 64,
                        height: 64
                    })
                ),
                "{name}: {events:?}"
            );
        }
        // A mistake is Metal's error, not a crash.
        let mut broken = prepare(&fixture("rings.metal"), &[]).unwrap();
        broken.fragment.source = broken
            .fragment
            .source
            .replace("params.rings", "params.nope");
        broken.vertex.as_mut().unwrap().source = broken.fragment.source.clone();
        preview.set_program(broken);
        let mut events = Vec::new();
        for _ in 0..2000 {
            events.extend(preview.take_events());
            if !events.is_empty() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert!(
            matches!(&events[0], PreviewEvent::Compiled(Err(e))
                if e[0].message.contains("nope") && e[0].line > 0),
            "{events:?}"
        );
        // A texture and a sampler at slots 1 (slot 0 skipped) and 0,
        // drawn with the sample picture.
        let text = "#include <metal_stdlib>\nusing namespace metal;\nstruct V { float4 p [[position]]; float2 uv [[user(locn0)]]; };\nfragment float4 frag(V in [[stage_in]], texture2d<float> pic [[texture(1)]], sampler smp [[sampler(0)]]) {\n    return pic.sample(smp, in.uv);\n}\n";
        let p = prepare(text, &[]).unwrap();
        let names: Vec<_> = p.textures.iter().map(|t| t.name.as_str()).collect();
        assert_eq!(names, ["", "pic"]);
        assert_eq!(p.samplers, [(0, SAMPLER_BINDING)]);
        preview.set_program(p);
        preview.render(View {
            size: (32, 32),
            ..Default::default()
        });
        let mut events = Vec::new();
        for _ in 0..2000 {
            events.extend(preview.take_events());
            if events.len() >= 2 || matches!(events.first(), Some(PreviewEvent::Compiled(Err(_)))) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(10));
        }
        assert_eq!(
            events.first(),
            Some(&PreviewEvent::Compiled(Ok(()))),
            "{events:?}"
        );
        assert!(
            matches!(events.get(1), Some(PreviewEvent::Frame { .. })),
            "{events:?}"
        );
        assert!(
            prepare(&text.replace("texture2d<float>", "texturecube<float>"), &[]).is_err(),
            "a cube texture"
        );
        // A switch: found, defined when on, Metal's errors still on the
        // shader's own lines (`#line 1` after the definitions).
        let text = "#include <metal_stdlib>\nusing namespace metal;\nfragment float4 frag() {\n#ifdef RED\n    return float4(1.0) + nope;\n#else\n    return float4(0.0, 0.0, 1.0, 1.0);\n#endif\n}\n";
        for (on, ok) in [(false, true), (true, false)] {
            let defines = if on { vec!["RED".to_string()] } else { vec![] };
            let p = prepare(text, &defines).unwrap();
            assert_eq!(p.defines, ["RED"]);
            preview.set_program(p);
            let mut events = Vec::new();
            for _ in 0..2000 {
                events.extend(preview.take_events());
                if !events.is_empty() {
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(10));
            }
            match &events[0] {
                PreviewEvent::Compiled(Ok(())) => assert!(ok, "RED on: {events:?}"),
                PreviewEvent::Compiled(Err(e)) => {
                    assert!(!ok, "RED off: {e:?}");
                    assert_eq!(e[0].line, 4, "{e:?}");
                }
                other => panic!("{other:?}"),
            }
        }
    }
}
