//! Rust's diagrams (S21: Show Diagram), from the last Cargo sync:
//!
//! - **Package Dependencies:** the workspace's packages in a box, what
//!   each depends on (another member, or a crate from elsewhere with the
//!   version Cargo.lock has), dev and build dependencies as dotted lines.
//! - **Modules of a package:** the modules of the package the active file
//!   is in (its library, else its first binary), each inside its parent,
//!   with arrows for the modules each one uses (`crate::…` paths).

use std::path::Path;

use oxide_workbench::diagrams::{DiagramKind, Edge, EdgeKind, Graph, Group, Node, NodeKind};

use super::Package;

pub const DEPENDENCIES: &str = "rust-package-dependencies";
const MODULES: &str = "rust-modules:";

/// The package `file` is in: the member whose folder holds it, deepest.
fn package_of<'a>(packages: &'a [Package], file: &Path) -> Option<&'a Package> {
    packages
        .iter()
        .filter(|p| p.manifest.parent().is_some_and(|d| file.starts_with(d)))
        .max_by_key(|p| p.manifest.components().count())
}

pub fn kinds(packages: &[Package], file: Option<&Path>) -> Vec<DiagramKind> {
    if packages.is_empty() {
        return Vec::new();
    }
    let mut out = vec![DiagramKind {
        id: DEPENDENCIES.into(),
        title: "Package Dependencies".into(),
    }];
    let pkg = file.and_then(|f| package_of(packages, f)).or_else(|| {
        // Not in one: the only one, if there's one.
        (packages.len() == 1).then(|| &packages[0])
    });
    if let Some(p) = pkg.filter(|p| crate_root(p).is_some()) {
        out.push(DiagramKind {
            id: format!("{MODULES}{}", p.name),
            title: format!("Modules of {}", p.name),
        });
    }
    out
}

/// The package's library's root file, else its first binary's.
fn crate_root(p: &Package) -> Option<&Path> {
    p.targets
        .iter()
        .find(|t| t.kind == "lib" || t.kind == "proc-macro")
        .or_else(|| p.targets.iter().find(|t| t.kind == "bin"))
        .map(|t| t.src.as_path())
}

pub fn graph(id: &str, packages: &[Package], file: Option<&Path>) -> Result<Graph, String> {
    if id == DEPENDENCIES {
        return Ok(dependencies(packages, file));
    }
    let name = id.strip_prefix(MODULES).ok_or("no such diagram")?;
    let p = packages
        .iter()
        .find(|p| p.name == name)
        .ok_or_else(|| format!("{name} isn't in the workspace any more"))?;
    let root = crate_root(p).ok_or_else(|| format!("{name} has no library or binary"))?;
    Ok(modules(&p.name, root, file))
}

fn dependencies(packages: &[Package], file: Option<&Path>) -> Graph {
    let focus = file
        .and_then(|f| package_of(packages, f))
        .map(|p| p.name.clone());
    let mut g = Graph {
        title: "Package Dependencies".into(),
        groups: vec![Group {
            id: "ws".into(),
            label: "Workspace".into(),
        }],
        ..Default::default()
    };
    for p in packages {
        g.nodes.push(Node {
            id: format!("ws:{}", p.name),
            label: p.name.clone(),
            detail: (!p.version.is_empty()).then(|| p.version.clone()),
            kind: if focus.as_deref() == Some(p.name.as_str()) {
                NodeKind::Focus
            } else {
                NodeKind::Own
            },
            group: Some("ws".into()),
            file: Some(p.manifest.clone()),
        });
    }
    for p in packages {
        for d in &p.deps {
            let member = packages.iter().find(|m| {
                m.name == d.name
                    && d.path
                        .as_ref()
                        .is_none_or(|dp| m.manifest.parent() == Some(dp.as_path()))
            });
            let to = match member {
                Some(m) => format!("ws:{}", m.name),
                None => {
                    let id = format!("ext:{}", d.name);
                    if !g.nodes.iter().any(|n| n.id == id) {
                        g.nodes.push(Node {
                            id: id.clone(),
                            label: d.name.clone(),
                            detail: d.version.clone().or_else(|| Some(d.req.clone())),
                            kind: NodeKind::External,
                            ..Default::default()
                        });
                    }
                    id
                }
            };
            let mut label: Vec<&str> = Vec::new();
            if !d.kind.is_empty() {
                label.push(&d.kind);
            }
            if d.optional {
                label.push("optional");
            }
            g.edges.push(Edge {
                from: format!("ws:{}", p.name),
                to,
                label: (!label.is_empty()).then(|| label.join(", ")),
                kind: if d.kind.is_empty() {
                    EdgeKind::Uses
                } else {
                    EdgeKind::Weak
                },
            });
        }
    }
    // A library only for tests or building: weak, with its edges.
    let strong: std::collections::HashSet<String> = g
        .edges
        .iter()
        .filter(|e| e.kind != EdgeKind::Weak)
        .map(|e| e.to.clone())
        .collect();
    for n in &mut g.nodes {
        if n.kind == NodeKind::External && !strong.contains(&n.id) {
            n.kind = NodeKind::Weak;
        }
    }
    g
}

fn modules(name: &str, root: &Path, file: Option<&Path>) -> Graph {
    let all = crate::modules::modules(root);
    let id = |p: &[String]| {
        if p.is_empty() {
            "crate".to_string()
        } else {
            format!("m:{}", p.join("::"))
        }
    };
    let mut g = Graph {
        title: format!("Modules of {name}"),
        ..Default::default()
    };
    // The module the active file is: the deepest one of its file.
    let focus = file.and_then(|f| {
        all.iter()
            .filter(|m| m.file == f)
            .min_by_key(|m| m.path.len())
            .map(|m| m.path.clone())
    });
    for m in &all {
        g.nodes.push(Node {
            id: id(&m.path),
            label: m.path.last().cloned().unwrap_or_else(|| name.to_string()),
            detail: None,
            kind: if focus.as_ref() == Some(&m.path) {
                NodeKind::Focus
            } else if m.test {
                NodeKind::Weak
            } else {
                NodeKind::Own
            },
            group: None,
            file: Some(m.file.clone()),
        });
        if let Some((_, parent)) = m.path.split_last() {
            g.edges.push(Edge {
                from: id(parent),
                to: id(&m.path),
                label: None,
                kind: EdgeKind::Contains,
            });
        }
        for d in crate::modules::dependencies(&all, m) {
            g.edges.push(Edge {
                from: id(&m.path),
                to: id(&d),
                label: None,
                kind: if m.test {
                    EdgeKind::Weak
                } else {
                    EdgeKind::Uses
                },
            });
        }
    }
    g
}

#[cfg(test)]
mod tests {
    use super::super::{Dependency, Target};
    use super::*;
    use std::path::PathBuf;

    fn dep(name: &str, kind: &str, path: Option<&Path>) -> Dependency {
        Dependency {
            name: name.into(),
            req: "^1".into(),
            kind: kind.into(),
            optional: false,
            path: path.map(Path::to_path_buf),
            version: Some("1.0.2".into()),
        }
    }

    fn pkg(dir: &Path, name: &str, deps: Vec<Dependency>) -> Package {
        Package {
            name: name.into(),
            version: "0.1.0".into(),
            manifest: dir.join(name).join("Cargo.toml"),
            targets: vec![Target {
                kind: "lib".into(),
                name: name.into(),
                src: dir.join(name).join("src/lib.rs"),
                required_features: Vec::new(),
            }],
            deps,
            features: Vec::new(),
        }
    }

    #[test]
    fn package_dependencies() {
        let dir = PathBuf::from("/w");
        let ps = vec![
            pkg(
                &dir,
                "app",
                vec![
                    dep("core", "", Some(&dir.join("core"))),
                    dep("serde", "", None),
                    dep("proptest", "dev", None),
                ],
            ),
            pkg(&dir, "core", vec![dep("serde", "", None)]),
        ];
        let file = dir.join("core/src/lib.rs");
        let k = kinds(&ps, Some(&file));
        assert_eq!(k.len(), 2);
        assert_eq!(k[1].title, "Modules of core");
        let g = graph(DEPENDENCIES, &ps, Some(&file)).unwrap();
        let kind = |id: &str| g.nodes.iter().find(|n| n.id == id).unwrap().kind;
        assert_eq!(kind("ws:core"), NodeKind::Focus);
        assert_eq!(kind("ws:app"), NodeKind::Own);
        assert_eq!(kind("ext:serde"), NodeKind::External);
        assert_eq!(kind("ext:proptest"), NodeKind::Weak);
        assert!(
            g.edges
                .iter()
                .any(|e| e.from == "ws:app" && e.to == "ws:core")
        );
        assert_eq!(g.edges.iter().filter(|e| e.to == "ext:serde").count(), 2);
        let dev = g.edges.iter().find(|e| e.to == "ext:proptest").unwrap();
        assert_eq!(
            (dev.kind, dev.label.as_deref()),
            (EdgeKind::Weak, Some("dev"))
        );
        assert!(kinds(&[], None).is_empty());
    }

    #[test]
    fn a_packages_modules() {
        let dir = std::env::temp_dir().join(format!("oxide-rs-diagrams-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("core/src")).unwrap();
        std::fs::write(dir.join("core/src/lib.rs"), "mod a;\nmod b;\n").unwrap();
        std::fs::write(dir.join("core/src/a.rs"), "use crate::b::X;\n").unwrap();
        std::fs::write(dir.join("core/src/b.rs"), "pub struct X;\n").unwrap();
        let ps = vec![pkg(&dir, "core", Vec::new())];
        let id = &kinds(&ps, None)[1].id;
        let g = graph(id, &ps, Some(&dir.join("core/src/a.rs"))).unwrap();
        let ids: Vec<&str> = g.nodes.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(ids, ["crate", "m:a", "m:b"]);
        assert_eq!(g.nodes[1].kind, NodeKind::Focus);
        assert!(
            g.edges
                .iter()
                .any(|e| e.from == "m:a" && e.to == "m:b" && e.kind == EdgeKind::Uses)
        );
        assert!(
            g.edges
                .iter()
                .any(|e| e.from == "crate" && e.to == "m:a" && e.kind == EdgeKind::Contains)
        );
        assert!(graph("rust-modules:gone", &ps, None).is_err());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
