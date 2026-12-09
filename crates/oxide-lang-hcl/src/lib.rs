//! HCL, Terraform and OpenTofu (D-424):
//! tree-sitter-hcl with our own query (`queries/`) in the colours of
//! IntelliJ's HCL support; blocks fold, show as sticky headers and are
//! symbols by their header (`resource "aws_instance" "web"`); `#`, `//`
//! and `/* */` comments; our own icons. Terraform's files (`.tf`,
//! `.tfvars`, OpenTofu's `.tofu`) and other HCL (`.hcl`, Packer's and
//! Nomad's, `.terraformrc`). terraform-ls (`terraform-ls serve`) is the
//! language server for `.tf` and `.tfvars` when installed (it isn't on
//! npm: a notification says how to get it).

use std::sync::Arc;

use oxide_workbench::language::{
    CommentContribution, FileIcon, FileTypeContribution, GrammarContribution, Language,
    LanguageContributions, LanguageServer, repository_root, standard_semantic_capture,
};

const HIGHLIGHTS: &str = include_str!("../queries/highlights.scm");
/// Terraform's own files.
const TERRAFORM: &[&str] = &["tf", "tfvars", "tofu"];
/// Every extension the grammar reads.
const ALL: &[&str] = &["tf", "tfvars", "tofu", "hcl", "nomad"];

fn icon(svg: &[u8]) -> oxide_render::Icon {
    oxide_render::Icon::from_svg(svg).expect("bundled icon is valid SVG")
}

pub struct Hcl;

impl Language for Hcl {
    fn id(&self) -> &'static str {
        "hcl"
    }

    fn name(&self) -> &'static str {
        "HCL and Terraform"
    }

    fn contributions(&self) -> LanguageContributions {
        LanguageContributions {
            // Its words for the spellchecker and the Grammar inspection (D-723).
            dictionary: vec![include_str!("dictionary.dic")],
            // New ▸ in the project view (D-426).
            new_files: vec![oxide_workbench::language::NewFileType {
                title: "Terraform File",
                extension: "tf",
            }],
            grammars: vec![GrammarContribution {
                names: vec!["hcl", "terraform", "tf", "opentofu", "tofu"],
                extensions: ALL.to_vec(),
                make: Arc::new(grammar),
            }],
            file_types: vec![FileTypeContribution {
                extension: "hcl",
                names: vec![".terraformrc", "terraform.rc"],
                interpreters: Vec::new(),
            }],
            language_servers: vec![LanguageServer {
                language_id: "terraform",
                extensions: vec!["tf", "tfvars"],
                command: "terraform-ls".into(),
                args: vec!["serve"],
                npx_package: None,
                document_languages: vec![("tfvars", "terraform-vars")],
                home_dirs: Vec::new(),
                program_for: None,
                launch_for: None,
                init_for: None,
                install_hint: Some(
                    "install it from Settings ▸ Components, or brew install hashicorp/tap/terraform-ls (or download it from releases.hashicorp.com/terraform-ls and put it on your PATH)",
                ),
                init_options: None,
                settings: serde_json::Value::Null,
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
            }],
            comments: vec![CommentContribution {
                extensions: ALL.to_vec(),
                line: Some("#"),
                block: Some(("/*", "*/")),
                line_wrap: None,
            }],
            file_icons: vec![
                FileIcon {
                    names: vec![".terraform.lock.hcl"],
                    extensions: TERRAFORM.to_vec(),
                    icon: icon(include_bytes!("../icons/terraform.svg")),
                },
                FileIcon {
                    names: vec![".terraformrc", "terraform.rc"],
                    extensions: vec!["hcl", "nomad"],
                    icon: icon(include_bytes!("../icons/hcl.svg")),
                },
            ],
            components: vec![oxide_workbench::components::Component {
                id: "terraform-ls",
                name: "terraform-ls",
                description: "Terraform's language server",
                language: "HCL",
                command: "terraform-ls",
                source: oxide_workbench::components::Source::HashiCorp {
                    product: "terraform-ls",
                },
                home: "https://github.com/hashicorp/terraform-ls",
                ..Default::default()
            }],
            ..Default::default()
        }
    }
}

fn grammar() -> Result<oxide_syntax::Grammar, String> {
    Ok(
        oxide_syntax::Grammar::new("HCL", tree_sitter_hcl::LANGUAGE.into(), HIGHLIGHTS)?
            .with_scopes(&["block"])
            .with_folds(
                &["object", "tuple", "heredoc_template", "function_call"],
                &["comment"],
            )
            .with_symbols(&[("block", "")]),
    )
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use oxide_syntax::{Languages, Rope, SyntaxDoc};

    use super::*;

    #[test]
    fn grammar_and_queries_load() {
        for g in Hcl.contributions().grammars {
            (g.make)().expect("grammar and queries load");
        }
    }

    const MAIN_TF: &str = r#"# A server.
variable "region" {
  type    = string
  default = "eu-west-1"
}

resource "aws_instance" "web" {
  ami   = data.aws_ami.ubuntu.id
  count = var.enabled ? 1 : 0
  tags = {
    Name = "web-${var.region}"
  }
  user_data = file("${path.module}/init.sh")
}
"#;

    /// Blocks are symbols by their header.
    #[test]
    fn blocks_are_symbols() {
        let rope = Rope::from_str(MAIN_TF);
        let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
        assert!(!doc.tree().unwrap().root_node().has_error());
        let top: Vec<String> = doc
            .symbol_children(&rope, None)
            .into_iter()
            .map(|s| s.label)
            .collect();
        assert_eq!(
            top,
            [r#"variable "region""#, r#"resource "aws_instance" "web""#]
        );
    }

    /// What the query colours (first-match), each word's first place.
    #[test]
    fn highlights() {
        let rope = Rope::from_str(MAIN_TF);
        let doc = SyntaxDoc::new(Arc::new(grammar().unwrap()), &Languages::none(), &rope);
        let rows = rope.len_lines();
        let mut all = Vec::new();
        for (row, spans) in doc.highlight_lines(&rope, 0..rows).iter().enumerate() {
            let line = rope.line(row).to_string();
            for s in spans {
                all.push((
                    line[s.bytes.clone()].to_string(),
                    doc.grammar().capture_names()[s.capture as usize].to_string(),
                ));
            }
        }
        let cap = |t: &str| all.iter().find(|(x, _)| x == t).map(|(_, c)| c.as_str());
        assert_eq!(cap("# A server."), Some("comment"), "{all:?}");
        assert_eq!(cap("variable"), Some("keyword"), "{all:?}");
        assert_eq!(cap("\"region\""), Some("string"), "the label: {all:?}");
        assert_eq!(cap("type"), Some("property"), "{all:?}");
        assert_eq!(cap("data"), Some("keyword"), "{all:?}");
        assert_eq!(cap("aws_ami"), Some("property"), "{all:?}");
        assert_eq!(cap("Name"), Some("property"), "an object's key: {all:?}");
        assert_eq!(cap("${"), Some("punctuation.special"), "{all:?}");
        assert_eq!(cap("file"), Some("function"), "{all:?}");
        assert_eq!(cap("1"), Some("number"), "{all:?}");
        assert_eq!(cap("\"web-"), Some("string"), "{all:?}");
        assert_eq!(cap("region"), Some("property"), "interpolated: {all:?}");
    }
}
