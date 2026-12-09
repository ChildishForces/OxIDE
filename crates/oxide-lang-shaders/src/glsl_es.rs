//! GLSL ES 1.0, WebGL's and Three.js's, rewritten into the GLSL 450 that
//! naga reads (D-554, D-1121), each of the shader's lines where it was so
//! errors land on them:
//!
//! - **First:** `#version 450`, the switches turned on (`#define NAME 1`),
//!   and one line of declarations: the loose `uniform`s of both stages
//!   gathered into one block (the same in each, with `u_resolution`, which
//!   `gl_FragCoord` needs, if neither has it), `gl_FragColor`'s output and
//!   `oxide_frag_coord()` (`gl_FragCoord` from the bottom, as WebGL's), and
//!   Three.js's built-ins a stage uses without declaring them.
//! - **Attributes** go onto the mesh's by name: a position (`position`,
//!   `a_pos`, `aVertexPosition`) at location 0, a normal at 1, texture
//!   coordinates (`uv`, `a_texcoord`) at 2, a colour at 3.
//! - **Varyings** get a location by name, the same in both stages: `uv`,
//!   `normal` and `color` (`vUv`, `v_normal`, `v_color`) at 0, 1 and 2,
//!   where the preview's own vertex stage gives them, others after.
//! - **Samplers** (`uniform sampler2D`) become a texture and a sampler, and
//!   `texture2D(s, uv)` samples them at level 0 (as `textureLod`, which
//!   naga allows anywhere, a loop that `break`s included; the preview's
//!   pictures have one level).
//! - **Blanked:** `precision` lines, `#ifdef GL_ES … #endif`, `#version 100`,
//!   the loose uniforms (they're in the block), and comments.

use std::collections::{HashMap, HashSet};

use oxide_render::shader_preview::CompileError;
use regex::Regex;

use crate::metal::without_comments;

/// Lines put before or among a shader's own: where and how many, to put an
/// error's line back on the shader's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Inserted {
    pub at: usize,
    pub n: usize,
}

impl Inserted {
    /// The shader's line for a line of the rewritten source.
    pub fn back(self, line: usize) -> usize {
        if line < self.at {
            line
        } else if line < self.at + self.n {
            self.at.saturating_sub(1)
        } else {
            line - self.n
        }
    }
}

/// Whether a GLSL source is GLSL ES 1.0 (no `#version`, or `#version 100`).
pub fn is_es(text: &str) -> bool {
    match version_line(text) {
        None => true,
        Some(i) => text
            .lines()
            .nth(i)
            .is_some_and(|l| l.trim().trim_start_matches("#version").trim() == "100"),
    }
}

/// The `#version` line's index, if there is one.
pub fn version_line(text: &str) -> Option<usize> {
    without_comments(text)
        .lines()
        .position(|l| l.trim_start().starts_with("#version"))
}

/// The names a source tests (`#ifdef NAME`, `#ifndef NAME`, `defined(NAME)`)
/// and doesn't define itself, in order: the switches the preview offers.
/// The platform's (`GL_ES`, `GL_…` extensions, `__…`) aren't.
pub fn switches(text: &str) -> Vec<String> {
    let code = without_comments(text);
    let mut defined = HashSet::new();
    let mut tested: Vec<String> = Vec::new();
    let ident = |s: &str| -> Option<String> {
        let s = s.trim_start();
        let n: String = s
            .chars()
            .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
            .collect();
        (!n.is_empty() && !n.starts_with(|c: char| c.is_ascii_digit())).then_some(n)
    };
    for line in code.lines() {
        let Some(rest) = line.trim_start().strip_prefix('#') else {
            continue;
        };
        let rest = rest.trim_start();
        let word: String = rest.chars().take_while(char::is_ascii_alphabetic).collect();
        let after = &rest[word.len()..];
        match word.as_str() {
            "define" => defined.extend(ident(after)),
            "ifdef" | "ifndef" => tested.extend(ident(after)),
            "if" | "elif" => {
                let mut s = after;
                while let Some(i) = s.find("defined") {
                    s = &s[i + "defined".len()..];
                    let arg = s.trim_start().trim_start_matches('(');
                    tested.extend(ident(arg));
                }
            }
            _ => {}
        }
    }
    let mut seen = HashSet::new();
    tested
        .into_iter()
        .filter(|n| {
            !defined.contains(n)
                && !n.starts_with("GL_")
                && !n.starts_with("__")
                && seen.insert(n.clone())
        })
        .collect()
}

/// Three.js's uniforms (its `ShaderMaterial` declares them before a
/// shader's own): name, type, and whether a fragment shader gets it too.
const THREE_UNIFORMS: [(&str, &str, bool); 6] = [
    ("modelMatrix", "mat4", false),
    ("modelViewMatrix", "mat4", false),
    ("projectionMatrix", "mat4", false),
    ("viewMatrix", "mat4", true),
    ("normalMatrix", "mat3", false),
    ("cameraPosition", "vec3", true),
];

/// Three.js's attributes: name, type, the mesh's location.
const THREE_ATTRIBUTES: [(&str, &str, u32); 4] = [
    ("position", "vec3", 0),
    ("normal", "vec3", 1),
    ("uv", "vec2", 2),
    ("color", "vec3", 3),
];

/// What a pair's stages share, so they link: the uniform block, the
/// samplers' bindings and the varyings' locations.
pub struct Shared {
    /// The block's fields in order: name, declaration (`vec2 u_res`).
    fields: Vec<(String, String)>,
    /// The samplers by name: binding `1 + 2i` its texture, `2 + 2i` its
    /// sampler.
    samplers: Vec<String>,
    varyings: HashMap<String, u32>,
    /// Whether there's a vertex shader (else the preview's gives `uv`,
    /// `normal` and `color`).
    has_vertex: bool,
}

/// A declaration line: its qualifier (`uniform`, `attribute`, `varying`),
/// type and names (with any array size: `w[4]`).
struct Decl {
    qualifier: String,
    ty: String,
    names: Vec<String>,
}

fn decl(code_line: &str) -> Option<Decl> {
    let t = code_line.trim().strip_suffix(';')?.trim();
    if t.contains('{') || t.contains('(') || t.contains('=') {
        return None;
    }
    let mut words = t.split_whitespace().peekable();
    if words.peek() == Some(&"invariant") {
        words.next();
    }
    let qualifier = words.next()?;
    if !matches!(qualifier, "uniform" | "attribute" | "varying") {
        return None;
    }
    let ty = words.find(|w| !matches!(*w, "lowp" | "mediump" | "highp"))?;
    let names: Vec<String> = words
        .collect::<Vec<_>>()
        .join(" ")
        .split(',')
        .map(|n| n.split_whitespace().collect::<String>())
        .filter(|n| !n.is_empty())
        .collect();
    (!names.is_empty()).then(|| Decl {
        qualifier: qualifier.to_string(),
        ty: ty.to_string(),
        names,
    })
}

/// A name without its array size (`w[4]` → `w`).
fn base(name: &str) -> &str {
    name.split('[').next().unwrap_or(name).trim()
}

/// A name lowercased without its role's prefix (`a_`, `v_`, `in_`, `attr_`,
/// or `a`/`v` before a capital: `aPosition`, `vUv`) or underscores.
fn bare(name: &str) -> String {
    let n = base(name);
    let n = ["a_", "v_", "in_", "attr_", "out_"]
        .iter()
        .find_map(|p| n.strip_prefix(p))
        .or_else(|| {
            let mut c = n.chars();
            match (c.next(), c.next()) {
                (Some('a' | 'v'), Some(x)) if x.is_ascii_uppercase() => Some(&n[1..]),
                _ => None,
            }
        })
        .unwrap_or(n);
    n.chars()
        .filter(|c| *c != '_')
        .flat_map(char::to_lowercase)
        .collect()
}

/// The mesh's location for an attribute, by its name.
fn attribute_location(name: &str) -> Option<u32> {
    let k = bare(name);
    if k.contains("pos") {
        Some(0)
    } else if k.contains("normal") || k == "norm" {
        Some(1)
    } else if k.contains("uv") || k.contains("texcoord") || k == "st" {
        Some(2)
    } else if k.contains("color") || k.contains("colour") {
        Some(3)
    } else {
        None
    }
}

/// A varying the preview's own vertex stage gives, by its name: its
/// location and type.
fn known_varying(name: &str) -> Option<(u32, &'static str)> {
    let k = bare(name);
    if k.contains("uv") || k.contains("texcoord") {
        Some((0, "vec2"))
    } else if k.contains("normal") {
        Some((1, "vec3"))
    } else if k.contains("color") || k.contains("colour") {
        Some((2, "vec3"))
    } else {
        None
    }
}

/// The identifiers a source uses (not members: `.uv` isn't `uv`).
fn used(code: &str) -> HashSet<String> {
    let mut out = HashSet::new();
    let b = code.as_bytes();
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c.is_ascii_alphabetic() || c == b'_' {
            let start = i;
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'_') {
                i += 1;
            }
            let member = code[..start].trim_end().ends_with('.');
            if !member {
                out.insert(code[start..i].to_string());
            }
        } else if c.is_ascii_digit() {
            while i < b.len() && (b[i].is_ascii_alphanumeric() || b[i] == b'.') {
                i += 1;
            }
        } else {
            i += 1;
        }
    }
    out
}

/// Whether a source declares `name` itself (a variable, parameter, uniform
/// or attribute of a built-in type).
fn declares(code: &str, name: &str) -> bool {
    let re = Regex::new(&format!(
        r"\b(?:float|int|bool|[ib]?vec[234]|mat[234]|sampler\w*)\s+(?:\w+\s*(?:\[[^\]]*\])?\s*,\s*)*{}\b",
        regex::escape(name)
    ))
    .expect("a valid pattern");
    re.is_match(code)
}

/// Three.js's uniforms `stage` uses and doesn't declare.
fn three_uniforms(code: &str, vertex: bool) -> Vec<(&'static str, &'static str)> {
    let names = used(code);
    THREE_UNIFORMS
        .iter()
        .filter(|(n, _, fragment)| {
            (vertex || *fragment) && names.contains(*n) && !declares(code, n)
        })
        .map(|&(n, t, _)| (n, t))
        .collect()
}

impl Shared {
    /// From the stages' sources (either may be missing, or not GLSL ES:
    /// only GLSL ES ones are read).
    pub fn new(vertex: Option<&str>, fragment: Option<&str>) -> Self {
        let mut fields: Vec<(String, String)> = Vec::new();
        let mut samplers: Vec<String> = Vec::new();
        let mut varying_names: Vec<String> = Vec::new();
        let stages = [(vertex, true), (fragment, false)];
        for (text, is_vertex) in stages {
            let Some(text) = text.filter(|t| is_es(t)) else {
                continue;
            };
            let code = without_comments(text);
            for d in code.lines().filter_map(decl) {
                for name in &d.names {
                    match d.qualifier.as_str() {
                        "uniform" if d.ty.starts_with("sampler") => {
                            if !samplers.iter().any(|s| s == base(name)) {
                                samplers.push(base(name).to_string());
                            }
                        }
                        "uniform" => {
                            if !fields.iter().any(|(n, _)| n == base(name)) {
                                fields.push((base(name).to_string(), format!("{} {name}", d.ty)));
                            }
                        }
                        "varying" if !varying_names.iter().any(|v| v == base(name)) => {
                            varying_names.push(base(name).to_string());
                        }
                        _ => {}
                    }
                }
            }
            for (n, t) in three_uniforms(&code, is_vertex) {
                if !fields.iter().any(|(f, _)| f == n) {
                    fields.push((n.to_string(), format!("{t} {n}")));
                }
            }
        }
        if !fields.iter().any(|(n, _)| n == "u_resolution") {
            fields.push(("u_resolution".into(), "vec2 u_resolution".into()));
        }
        // Varyings: the known ones where the preview's vertex stage puts
        // them, the rest after.
        let mut varyings = HashMap::new();
        let mut taken = HashSet::new();
        for v in &varying_names {
            if let Some((at, _)) = known_varying(v)
                && taken.insert(at)
            {
                varyings.insert(v.clone(), at);
            }
        }
        let mut next = 3;
        for v in &varying_names {
            if !varyings.contains_key(v) {
                while taken.contains(&next) {
                    next += 1;
                }
                taken.insert(next);
                varyings.insert(v.clone(), next);
            }
        }
        Self {
            fields,
            samplers,
            varyings,
            has_vertex: vertex.is_some(),
        }
    }

    fn sampler_binding(&self, name: &str) -> Option<u32> {
        self.samplers
            .iter()
            .position(|s| s == name)
            .map(|i| 1 + 2 * i as u32)
    }
}

/// A GLSL ES stage as GLSL 450, and the lines put before its own; or its
/// errors on its lines (an attribute the mesh hasn't, a varying nothing
/// gives, a cube texture).
pub fn rewrite(
    text: &str,
    vertex: bool,
    shared: &Shared,
    defines: &[String],
) -> Result<(String, Inserted), Vec<CompileError>> {
    let code = without_comments(text);
    let mut errors = Vec::new();
    let mut body: Vec<String> = Vec::new();
    let mut in_es = false;
    let mut attributes: HashSet<u32> = HashSet::new();
    for (i, line) in code.lines().enumerate() {
        let t = line.trim();
        let mut err = |msg: String| {
            let column = line.len() - line.trim_start().len();
            errors.push(CompileError {
                line: i,
                column,
                length: t.chars().count(),
                message: msg,
            });
        };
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
        if t.starts_with("precision ") || t.starts_with("#version") {
            body.push(String::new());
            continue;
        }
        if let Some(d) = decl(t) {
            let mut out = String::new();
            for name in &d.names {
                let n = base(name);
                match d.qualifier.as_str() {
                    "uniform" if d.ty == "sampler2D" => {
                        let b = shared.sampler_binding(n).unwrap_or(1);
                        out.push_str(&format!(
                            "layout(set = 0, binding = {b}) uniform texture2D {n}; layout(set = 0, binding = {}) uniform sampler oxide_sampler_{n}; ",
                            b + 1
                        ));
                    }
                    "uniform" if d.ty.starts_with("sampler") => err(format!(
                        "`{n}` is a `{}`: the preview gives 2D textures (`sampler2D`) only.",
                        d.ty
                    )),
                    "uniform" => {}
                    "attribute" if !vertex => {
                        err("An `attribute` is a vertex shader's.".into());
                    }
                    "attribute" => match attribute_location(n) {
                        Some(at) if attributes.insert(at) => {
                            out.push_str(&format!("layout(location = {at}) in {} {name}; ", d.ty))
                        }
                        Some(_) => err(format!(
                            "`{n}` is the mesh's {} too: each of its attributes is read once.",
                            ["position", "normal", "uv", "color"]
                                [attribute_location(n).unwrap_or(0) as usize]
                        )),
                        None => err(format!(
                            "The preview's meshes have a position, a normal, a uv and a color: name `{n}` after the one it reads (`position`, `a_normal`, `aUv`, `a_color`)."
                        )),
                    },
                    _ => {
                        let Some(&at) = shared.varyings.get(n) else {
                            continue;
                        };
                        if !vertex && !shared.has_vertex {
                            match known_varying(n) {
                                Some((_, ty)) if ty != d.ty => {
                                    err(format!(
                                        "The preview's own vertex stage gives `{n}` as a `{ty}`, not a `{}`.",
                                        d.ty
                                    ));
                                    continue;
                                }
                                Some(_) => {}
                                None => {
                                    err(format!(
                                        "`{n}` comes from a vertex shader: the preview's own gives `uv` (a `vec2`), `normal` and `color` (`vec3`s). Put the vertex shader beside this one, with its name."
                                    ));
                                    continue;
                                }
                            }
                        }
                        let dir = if vertex { "out" } else { "in" };
                        out.push_str(&format!("layout(location = {at}) {dir} {} {name}; ", d.ty));
                    }
                }
            }
            body.push(out.trim_end().to_string());
            continue;
        }
        if vertex {
            body.push(line.to_string());
        } else {
            body.push(
                line.replace("gl_FragData[0]", "oxide_frag_color")
                    .replace("gl_FragColor", "oxide_frag_color")
                    .replace("gl_FragCoord", "oxide_frag_coord()"),
            );
        }
    }
    if !errors.is_empty() {
        return Err(errors);
    }
    let body = texture_calls(&body.join("\n"), &shared.samplers);
    // The header: the block, then the stage's own.
    let block: Vec<String> = shared.fields.iter().map(|(_, d)| format!("{d};")).collect();
    let mut header = format!(
        "layout(set = 0, binding = 0) uniform OxideUniforms {{ {} }};",
        block.join(" ")
    );
    if vertex {
        let names = used(&code);
        for (n, t, at) in THREE_ATTRIBUTES {
            if names.contains(n) && !declares(&code, n) && attributes.insert(at) {
                header.push_str(&format!(" layout(location = {at}) in {t} {n};"));
            }
        }
    } else {
        header.push_str(
            " layout(location = 0) out vec4 oxide_frag_color; \
             vec4 oxide_frag_coord() { return vec4(gl_FragCoord.x, u_resolution.y - gl_FragCoord.y, gl_FragCoord.z, gl_FragCoord.w); }",
        );
    }
    let mut out = String::from("#version 450\n");
    for d in defines {
        out.push_str(&format!("#define {d} 1\n"));
    }
    out.push_str(&header);
    out.push('\n');
    out.push_str(&body);
    out.push('\n');
    Ok((
        out,
        Inserted {
            at: 0,
            n: 2 + defines.len(),
        },
    ))
}

/// A GLSL 450 source with the switches turned on defined after its
/// `#version` line.
pub fn with_defines(text: &str, defines: &[String]) -> (String, Inserted) {
    if defines.is_empty() {
        return (text.to_string(), Inserted::default());
    }
    let at = version_line(text).map_or(0, |v| v + 1);
    let mut lines: Vec<String> = text.lines().map(str::to_string).collect();
    let defs = defines.iter().map(|d| format!("#define {d} 1"));
    lines.splice(at.min(lines.len())..at.min(lines.len()), defs);
    (
        lines.join("\n") + "\n",
        Inserted {
            at,
            n: defines.len(),
        },
    )
}

/// `texture2D(s, uv)` (and `texture2DLod`, `texture2DLodEXT`) on a sampler
/// of `samplers` as `textureLod(sampler2D(s, oxide_sampler_s), uv, lod)`:
/// level 0 unless one's given (a bias is dropped: the preview's pictures
/// have one level). Its arguments keep their text and lines.
fn texture_calls(body: &str, samplers: &[String]) -> String {
    let mut out = String::with_capacity(body.len());
    let mut rest = body;
    while let Some(i) = rest.find("texture2D") {
        let before_ok = rest[..i]
            .chars()
            .last()
            .is_none_or(|c| !(c.is_ascii_alphanumeric() || c == '_'));
        let name_len = ["texture2DLodEXT", "texture2DLod", "texture2D"]
            .iter()
            .find(|n| rest[i..].starts_with(*n))
            .map_or(0, |n| n.len());
        let after = &rest[i + name_len..];
        let open = after.len() - after.trim_start().len();
        let call = before_ok
            && after[open..].starts_with('(')
            && !after
                .chars()
                .next()
                .is_some_and(|c| c.is_ascii_alphanumeric() || c == '_');
        let parsed = call
            .then(|| arguments(&after[open + 1..]))
            .flatten()
            .filter(|(args, _)| args.len() >= 2 && samplers.iter().any(|s| s == args[0].trim()));
        let Some((args, used_len)) = parsed else {
            out.push_str(&rest[..i + name_len.max(1)]);
            rest = &rest[i + name_len.max(1)..];
            continue;
        };
        out.push_str(&rest[..i]);
        let s = args[0].trim();
        let lod = if name_len > "texture2D".len() {
            args.get(2)
                .map_or("0.0".to_string(), |a| a.trim().to_string())
        } else {
            "0.0".to_string()
        };
        out.push_str(&format!(
            "textureLod(sampler2D({s}, oxide_sampler_{s}),{}, {lod})",
            args[1]
        ));
        // Lines in what was dropped (the sampler's own, a bias) kept.
        let dropped: usize = args[0].matches('\n').count()
            + if name_len > "texture2D".len() {
                0
            } else {
                args.iter().skip(2).map(|a| a.matches('\n').count()).sum()
            };
        out.push_str(&"\n".repeat(dropped));
        rest = &after[open + 1 + used_len..];
    }
    out.push_str(rest);
    out
}

/// A call's arguments from just after its `(`: each argument's text, and
/// how far its `)` is (past it). Commas inside brackets aren't splits.
fn arguments(s: &str) -> Option<(Vec<String>, usize)> {
    let mut depth = 0;
    let mut args = Vec::new();
    let mut start = 0;
    for (i, c) in s.char_indices() {
        match c {
            '(' | '[' => depth += 1,
            ')' if depth == 0 => {
                args.push(s[start..i].to_string());
                return Some((args, i + 1));
            }
            ')' | ']' => depth -= 1,
            ',' if depth == 0 => {
                args.push(s[start..i].to_string());
                start = i + 1;
            }
            _ => {}
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn switches_are_tested_names_not_defined() {
        let text = "#define TAPS 12\n#ifdef FINAL\n#endif\n#if defined(GLOW) && TAPS > 2\n#endif\n#ifdef GL_ES\n#endif\n#ifndef TAPS\n#endif\n// #ifdef NOT_CODE\n#ifdef FINAL\n#endif\n";
        assert_eq!(switches(text), ["FINAL", "GLOW"]);
    }

    #[test]
    fn names_and_places() {
        for (n, at) in [
            ("a_pos", Some(0)),
            ("position", Some(0)),
            ("aVertexPosition", Some(0)),
            ("a_normal", Some(1)),
            ("uv", Some(2)),
            ("a_texcoord", Some(2)),
            ("a_color", Some(3)),
            ("a_weight", None),
        ] {
            assert_eq!(attribute_location(n), at, "{n}");
        }
        assert_eq!(known_varying("vUv"), Some((0, "vec2")));
        assert_eq!(known_varying("v_normal"), Some((1, "vec3")));
        assert_eq!(known_varying("v_color"), Some((2, "vec3")));
        assert_eq!(known_varying("v_world"), None);
    }

    #[test]
    fn texture_calls_become_texture_lod() {
        let s = vec!["u_src".to_string()];
        assert_eq!(
            texture_calls("a = texture2D(u_src, uv + o) * 0.4;", &s),
            "a = textureLod(sampler2D(u_src, oxide_sampler_u_src), uv + o, 0.0) * 0.4;"
        );
        assert_eq!(
            texture_calls("texture2D(u_src, f(a, b), 1.0)", &s),
            "textureLod(sampler2D(u_src, oxide_sampler_u_src), f(a, b), 0.0)"
        );
        assert_eq!(
            texture_calls("texture2DLodEXT(u_src, uv, 2.0)", &s),
            "textureLod(sampler2D(u_src, oxide_sampler_u_src), uv, 2.0)"
        );
        // Not a sampler it knows, or not a call: as it was.
        assert_eq!(
            texture_calls("texture2D(other, uv)", &s),
            "texture2D(other, uv)"
        );
        assert_eq!(
            texture_calls("my_texture2D(u_src, uv)", &s),
            "my_texture2D(u_src, uv)"
        );
        // Lines kept.
        let t = texture_calls("texture2D(u_src,\n  uv)", &s);
        assert_eq!(t.matches('\n').count(), 1, "{t}");
    }

    #[test]
    fn inserted_lines_map_back() {
        let i = Inserted { at: 1, n: 2 };
        assert_eq!((i.back(0), i.back(1), i.back(2), i.back(3)), (0, 0, 0, 1));
        let es = Inserted { at: 0, n: 2 };
        assert_eq!((es.back(0), es.back(2), es.back(5)), (0, 0, 3));
    }
}
