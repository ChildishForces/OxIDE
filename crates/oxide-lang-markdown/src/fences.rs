//! Code blocks as fragments of their language (S25): Edit Code Fragment
//! opens one as a file of its language.

use oxide_workbench::language::Fragment;

/// A code block's language (its info string's first word) as a file
/// ending, and its name.
fn extension(lang: &str) -> Option<(&'static str, &'static str)> {
    Some(match lang {
        "rust" | "rs" => ("rs", "Rust"),
        "js" | "javascript" | "mjs" => ("js", "JavaScript"),
        "jsx" => ("jsx", "JSX"),
        "ts" | "typescript" => ("ts", "TypeScript"),
        "tsx" => ("tsx", "TSX"),
        "json" => ("json", "JSON"),
        "jsonc" | "json5" => ("jsonc", "JSON"),
        "yaml" | "yml" => ("yaml", "YAML"),
        "toml" => ("toml", "TOML"),
        "py" | "python" => ("py", "Python"),
        "sh" | "bash" | "shell" | "zsh" => ("sh", "Shell"),
        "html" => ("html", "HTML"),
        "xml" => ("xml", "XML"),
        "css" => ("css", "CSS"),
        "scss" => ("scss", "SCSS"),
        "less" => ("less", "LESS"),
        "sql" => ("sql", "SQL"),
        "go" | "golang" => ("go", "Go"),
        "c" => ("c", "C"),
        "cpp" | "c++" | "cxx" => ("cpp", "C++"),
        "java" => ("java", "Java"),
        "kotlin" | "kt" => ("kt", "Kotlin"),
        "swift" => ("swift", "Swift"),
        "ruby" | "rb" => ("rb", "Ruby"),
        "lua" => ("lua", "Lua"),
        "graphql" | "gql" => ("graphql", "GraphQL"),
        "proto" | "protobuf" => ("proto", "Protocol Buffers"),
        "cs" | "csharp" | "c#" => ("cs", "C#"),
        "groovy" => ("groovy", "Groovy"),
        "perl" | "pl" => ("pl", "Perl"),
        "powershell" | "ps1" | "pwsh" => ("ps1", "PowerShell"),
        "hcl" | "terraform" | "tf" => ("tf", "Terraform"),
        "nix" => ("nix", "Nix"),
        "wgsl" => ("wgsl", "WGSL"),
        "glsl" => ("glsl", "GLSL"),
        _ => return None,
    })
}

/// The document's fenced code blocks in languages OxIDE knows.
pub fn find(text: &str) -> Vec<Fragment> {
    let mut out = Vec::new();
    let mut lines = Vec::new();
    let mut at = 0;
    for l in text.split_inclusive('\n') {
        lines.push((at, l));
        at += l.len();
    }
    let mut i = 0;
    while i < lines.len() {
        let (start, line) = lines[i];
        let body = line.trim_end_matches(['\n', '\r']);
        let indent = body.len() - body.trim_start_matches(' ').len();
        let t = &body[indent..];
        let mark = t.chars().next().filter(|c| *c == '`' || *c == '~');
        let Some(mark) = mark else {
            i += 1;
            continue;
        };
        let n = t.chars().take_while(|c| *c == mark).count();
        if n < 3 {
            i += 1;
            continue;
        }
        let info = t[n..].trim();
        let lang = info
            .split([' ', ',', '{'])
            .next()
            .unwrap_or("")
            .to_ascii_lowercase();
        // Its end: a fence of the same mark, at least as long.
        let mut end = i + 1;
        while end < lines.len() {
            let e = lines[end].1.trim();
            if e.chars().take_while(|c| *c == mark).count() >= n && e.chars().all(|c| c == mark) {
                break;
            }
            end += 1;
        }
        let from = start + line.len();
        let to = lines.get(end).map_or(text.len(), |(s, _)| *s);
        if let Some((ext, name)) = extension(&lang) {
            out.push(Fragment {
                body: from..to.max(from),
                extension: ext.into(),
                language: name.into(),
                indent,
            });
        }
        i = end + 1;
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn code_blocks_found() {
        let t = "# A\n\n```rust\nfn main() {}\n```\n\n- item\n\n   ~~~ts {title}\n   let a = 1;\n   ~~~\n\n```\nplain\n```\n````md\n```js\nx\n```\n````\n";
        let f = find(t);
        assert_eq!(f.len(), 2, "{f:?}");
        assert_eq!(&t[f[0].body.clone()], "fn main() {}\n");
        assert_eq!((f[0].extension.as_str(), f[0].indent), ("rs", 0));
        assert_eq!(&t[f[1].body.clone()], "   let a = 1;\n");
        assert_eq!((f[1].language.as_str(), f[1].indent), ("TypeScript", 3));
    }
}
