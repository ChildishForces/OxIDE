//! `Anchor.toml` (S26, RustRover's Anchor support): completion of its
//! sections, keys and values (clusters, package managers, the project's
//! programs with their keypairs' IDs), and inspections: a program ID that
//! isn't an address, one that isn't its keypair's (fixed by Sync Anchor
//! Keys), a program the workspace doesn't have, an unknown cluster, a
//! wallet file that isn't there.

use std::ops::Range;
use std::path::Path;
use std::sync::Arc;

use oxide_workbench::inspections::{
    Fix, FixAction, Found, InspectionContribution, InspectionDef, Level, LocalRequest,
};
use oxide_workbench::profile::{CompletionSource, SourceItem};

use super::keys;

/// Sections and their keys, with what each is.
/// A section: its name, what it is, and its keys with what each is.
pub type Section = (
    &'static str,
    &'static str,
    &'static [(&'static str, &'static str)],
);

pub const SECTIONS: &[Section] = &[
    (
        "toolchain",
        "Versions of the tools",
        &[
            (
                "anchor_version",
                "The Anchor CLI version (`avm` installs it)",
            ),
            ("solana_version", "The Solana (Agave) CLI version"),
            ("package_manager", "npm, yarn, pnpm or bun"),
        ],
    ),
    (
        "features",
        "Anchor's features",
        &[
            (
                "resolution",
                "Resolve accounts in the IDL (true by default)",
            ),
            (
                "skip-lint",
                "Skip the safety checks of `/// CHECK:` comments",
            ),
            ("seeds", "Put PDA seeds in the IDL"),
        ],
    ),
    (
        "registry",
        "The verifiable build registry",
        &[("url", "The registry's address")],
    ),
    (
        "provider",
        "The cluster and wallet",
        &[
            (
                "cluster",
                "localnet, devnet, testnet, mainnet or an RPC URL",
            ),
            (
                "wallet",
                "The keypair file that pays (~/.config/solana/id.json)",
            ),
        ],
    ),
    (
        "scripts",
        "Commands `anchor run` runs",
        &[("test", "What `anchor test` runs")],
    ),
    (
        "workspace",
        "The programs in the workspace",
        &[
            ("members", "Program folders (programs/*)"),
            ("exclude", "Program folders left out"),
            ("types", "Where the IDL's TypeScript types go"),
        ],
    ),
    (
        "hooks",
        "Commands around Anchor's",
        &[
            ("pre-build", ""),
            ("post-build", ""),
            ("pre-test", ""),
            ("post-test", ""),
            ("pre-deploy", ""),
            ("post-deploy", ""),
        ],
    ),
    (
        "test",
        "anchor test's validator",
        &[
            ("startup_wait", "Milliseconds to wait for the validator"),
            ("shutdown_wait", "Milliseconds to wait for it to stop"),
            ("upgradeable", "Deploy the programs as upgradeable"),
        ],
    ),
    (
        "test.validator",
        "The test validator's options",
        &[
            ("url", "A cluster to clone accounts from"),
            ("bind_address", "The address it listens on"),
            ("rpc_port", "Its RPC port (8899)"),
            ("ledger", "Its ledger folder"),
            ("warp_slot", "Start at this slot"),
            ("slots_per_epoch", "Slots in an epoch"),
            ("ticks_per_slot", ""),
            ("gossip_port", ""),
            ("dynamic_port_range", ""),
            ("faucet_port", ""),
            ("faucet_sol", ""),
            ("limit_ledger_size", ""),
        ],
    ),
    ("programs.localnet", "Program IDs on localnet", &[]),
    ("programs.devnet", "Program IDs on devnet", &[]),
    ("programs.testnet", "Program IDs on testnet", &[]),
    ("programs.mainnet", "Program IDs on mainnet", &[]),
];

pub const CLUSTERS: &[&str] = &[
    "localnet",
    "devnet",
    "testnet",
    "mainnet",
    "mainnet-beta",
    "debug",
];

/// A line of the file: its section, key and value's range (inside quotes
/// for a string).
#[derive(Debug, PartialEq)]
pub struct Entry {
    pub section: String,
    pub key: String,
    pub key_range: Range<usize>,
    pub value: String,
    pub value_range: Range<usize>,
}

/// The file's `key = value` lines.
pub fn entries(text: &str) -> Vec<Entry> {
    let mut out = Vec::new();
    let mut section = String::new();
    let mut at = 0;
    for line in text.split_inclusive('\n') {
        let start = at;
        at += line.len();
        let t = line.trim();
        if t.starts_with('[') {
            section = t.trim_matches(|c| c == '[' || c == ']').trim().to_string();
            continue;
        }
        if t.starts_with('#') || t.is_empty() {
            continue;
        }
        let Some(eq) = line.find('=') else { continue };
        let key = line[..eq].trim();
        let ks = start + line.find(key).unwrap_or(0);
        let raw = line[eq + 1..].split(" #").next().unwrap_or("").trim_end();
        let lead = line[eq + 1..].len() - line[eq + 1..].trim_start().len();
        let vs = start + eq + 1 + lead;
        let raw = raw.trim_start();
        let (value, range) = if raw.starts_with('"') && raw[1..].contains('"') {
            let end = raw[1..].find('"').unwrap_or(0);
            (raw[1..1 + end].to_string(), vs + 1..vs + 1 + end)
        } else {
            (raw.to_string(), vs..vs + raw.len())
        };
        out.push(Entry {
            section: section.clone(),
            key: key.trim_matches('"').to_string(),
            key_range: ks..ks + key.len(),
            value,
            value_range: range,
        });
    }
    out
}

fn item(label: &str, detail: &str, insert: String, replace: Range<usize>, kind: u32) -> SourceItem {
    SourceItem {
        label: label.to_string(),
        detail: detail.to_string(),
        insert,
        replace,
        kind: Some(kind),
        ..Default::default()
    }
}

/// Completion at byte `at` of `Anchor.toml` (`root`: the project).
pub fn complete(root: &Path, text: &str, at: usize) -> Option<Vec<SourceItem>> {
    let ls = text[..at].rfind('\n').map_or(0, |i| i + 1);
    let before = &text[ls..at];
    let section = text[..ls]
        .lines()
        .rev()
        .find(|l| l.trim_start().starts_with('['))
        .map(|l| {
            l.trim()
                .trim_matches(|c| c == '[' || c == ']')
                .trim()
                .to_string()
        })
        .unwrap_or_default();
    // A section's header.
    if let Some(typed) = before.trim_start().strip_prefix('[') {
        let typed = typed.trim_start_matches('[');
        let start = at - typed.len();
        return Some(
            SECTIONS
                .iter()
                .map(|(s, d, _)| item(s, d, s.to_string(), start..at, 22))
                .collect(),
        );
    }
    match before.split_once('=') {
        // A key.
        None => {
            let typed = before.trim_start();
            let start = at - typed.len();
            if section.starts_with("programs.") {
                return Some(
                    keys::programs(root)
                        .into_iter()
                        .map(|(name, _)| {
                            let id = std::fs::read_to_string(keys::keypair_path(root, &name))
                                .ok()
                                .and_then(|j| keys::keypair_address(&j));
                            let detail = id.clone().unwrap_or_else(|| "not built yet".into());
                            let insert = format!("{name} = \"{}\"", id.unwrap_or_default());
                            item(&name, &detail, insert, start..at, 6)
                        })
                        .collect(),
                );
            }
            let (_, _, ks) = SECTIONS.iter().find(|(s, _, _)| *s == section)?;
            Some(
                ks.iter()
                    .map(|(k, d)| item(k, d, format!("{k} = "), start..at, 10))
                    .collect(),
            )
        }
        // A value.
        Some((key, value)) => {
            let key = key.trim();
            let typed = value.trim_start().trim_start_matches('"');
            let start = at - typed.len();
            let quoted = value.trim_start().starts_with('"');
            let wrap = |v: &str| {
                if quoted {
                    v.to_string()
                } else {
                    format!("\"{v}\"")
                }
            };
            let values: Vec<(&str, &str)> = match (section.as_str(), key) {
                ("provider", "cluster") => CLUSTERS.iter().map(|c| (*c, "")).collect(),
                ("provider", "wallet") => {
                    vec![("~/.config/solana/id.json", "The Solana CLI's keypair")]
                }
                ("toolchain", "package_manager") => {
                    vec![("npm", ""), ("yarn", ""), ("pnpm", ""), ("bun", "")]
                }
                ("features", _) | ("test", "upgradeable") => {
                    return Some(vec![
                        item("true", "", "true".into(), start..at, 12),
                        item("false", "", "false".into(), start..at, 12),
                    ]);
                }
                _ => return None,
            };
            Some(
                values
                    .into_iter()
                    .map(|(v, d)| item(v, d, wrap(v), start..at, 12))
                    .collect(),
            )
        }
    }
}

pub fn completion() -> CompletionSource {
    CompletionSource {
        names: vec!["Anchor.toml"],
        extensions: Vec::new(),
        complete: Arc::new(|path, text, at| {
            let root = path.parent()?;
            complete(root, text, at)
        }),
        adds: false,
    }
}

pub const BAD_ID: &str = "AnchorInvalidProgramId";
pub const KEY_MISMATCH: &str = "AnchorProgramIdMismatch";
pub const UNKNOWN_PROGRAM: &str = "AnchorUnknownProgram";
pub const UNKNOWN_CLUSTER: &str = "AnchorUnknownCluster";
pub const NO_WALLET: &str = "AnchorMissingWallet";

fn catalogue() -> Vec<InspectionDef> {
    let def = |id: &str, title: &str, level: Level, description: &str| InspectionDef {
        description: description.into(),
        level,
        ..InspectionDef::new(id, title, &["Rust", "Anchor"])
    };
    vec![
        def(
            BAD_ID,
            "Invalid program ID",
            Level::Error,
            "A program ID in Anchor.toml that isn't a Solana address (base58 of 32 bytes).",
        ),
        def(
            KEY_MISMATCH,
            "Program ID differs from its keypair",
            Level::Warning,
            "A program ID in Anchor.toml (or its declare_id!) that isn't the address of the program's keypair in target/deploy: deploying would fail. Sync Anchor Keys fixes it.",
        ),
        def(
            UNKNOWN_PROGRAM,
            "Unknown program",
            Level::Warning,
            "A program named in Anchor.toml that the workspace's programs/ folder doesn't have.",
        ),
        def(
            UNKNOWN_CLUSTER,
            "Unknown cluster",
            Level::Warning,
            "A provider cluster that isn't one of Solana's (localnet, devnet, testnet, mainnet) or an RPC URL.",
        ),
        def(
            NO_WALLET,
            "Missing wallet file",
            Level::Warning,
            "The provider's wallet keypair file isn't there: transactions can't be signed.",
        ),
    ]
}

fn expand_home(p: &str) -> std::path::PathBuf {
    match p.strip_prefix("~/") {
        Some(rest) => std::env::var_os("HOME")
            .map(std::path::PathBuf::from)
            .unwrap_or_default()
            .join(rest),
        None => std::path::PathBuf::from(p),
    }
}

/// The wallet's path as `Anchor.toml` gives it (`~` expanded; relative to
/// the project).
pub fn wallet_path(root: &Path, value: &str) -> std::path::PathBuf {
    let p = expand_home(value);
    if p.is_absolute() { p } else { root.join(p) }
}

/// The inspections over `Anchor.toml`'s text.
pub fn inspect(root: &Path, text: &str, enabled: &dyn Fn(&str) -> bool) -> Vec<Found> {
    let mut out = Vec::new();
    let programs = keys::programs(root);
    let sync_fix = || {
        let root = root.to_path_buf();
        Fix {
            title: "Sync Anchor Keys".into(),
            action: FixAction::Run(Arc::new(move || {
                if let Ok(changes) = keys::sync(&root) {
                    for (p, t) in changes {
                        let _ = std::fs::write(p, t);
                    }
                }
            })),
        }
    };
    for e in entries(text) {
        if let Some(_cluster) = e.section.strip_prefix("programs.") {
            if !programs.is_empty()
                && !programs.iter().any(|(n, _)| *n == e.key)
                && enabled(UNKNOWN_PROGRAM)
            {
                out.push(Found {
                    range: e.key_range.clone(),
                    id: UNKNOWN_PROGRAM.into(),
                    message: format!("There's no program '{}' in programs/", e.key),
                    fixes: Vec::new(),
                });
            }
            if !keys::is_address(&e.value) {
                if enabled(BAD_ID) {
                    out.push(Found {
                        range: e.value_range.clone(),
                        id: BAD_ID.into(),
                        message: "Not a Solana address (base58 of 32 bytes)".into(),
                        fixes: Vec::new(),
                    });
                }
                continue;
            }
            let kp = std::fs::read_to_string(keys::keypair_path(root, &e.key))
                .ok()
                .and_then(|j| keys::keypair_address(&j));
            if let Some(kp) = kp
                && kp != e.value
                && enabled(KEY_MISMATCH)
            {
                out.push(Found {
                    range: e.value_range.clone(),
                    id: KEY_MISMATCH.into(),
                    message: format!("The program's keypair is {kp}"),
                    fixes: vec![
                        Fix {
                            title: format!("Use {kp}"),
                            action: FixAction::Edits(vec![(e.value_range.clone(), kp.clone())]),
                        },
                        sync_fix(),
                    ],
                });
            }
        } else if e.section == "provider" && e.key == "cluster" {
            let v = e.value.to_ascii_lowercase();
            if !CLUSTERS.contains(&v.as_str())
                && !v.starts_with("http://")
                && !v.starts_with("https://")
                && enabled(UNKNOWN_CLUSTER)
            {
                out.push(Found {
                    range: e.value_range.clone(),
                    id: UNKNOWN_CLUSTER.into(),
                    message: format!(
                        "'{}' isn't a cluster: localnet, devnet, testnet, mainnet or an RPC URL",
                        e.value
                    ),
                    fixes: Vec::new(),
                });
            }
        } else if e.section == "provider"
            && e.key == "wallet"
            && !e.value.is_empty()
            && !wallet_path(root, &e.value).is_file()
            && enabled(NO_WALLET)
        {
            out.push(Found {
                range: e.value_range.clone(),
                id: NO_WALLET.into(),
                message: "There's no keypair file here (solana-keygen new makes one)".into(),
                fixes: Vec::new(),
            });
        }
    }
    out
}

/// `declare_id!` in a program's `lib.rs` that isn't its keypair's.
pub fn inspect_declare_id(
    root: &Path,
    path: &Path,
    text: &str,
    enabled: &dyn Fn(&str) -> bool,
) -> Vec<Found> {
    if !enabled(KEY_MISMATCH) {
        return Vec::new();
    }
    let Some(r) = keys::declared_id(text) else {
        return Vec::new();
    };
    let Some((name, _)) = keys::programs(root)
        .into_iter()
        .find(|(_, dir)| path.starts_with(dir))
    else {
        return Vec::new();
    };
    let Some(kp) = std::fs::read_to_string(keys::keypair_path(root, &name))
        .ok()
        .and_then(|j| keys::keypair_address(&j))
    else {
        return Vec::new();
    };
    if text[r.clone()] == kp {
        return Vec::new();
    }
    vec![Found {
        range: r.clone(),
        id: KEY_MISMATCH.into(),
        message: format!("The program's keypair is {kp}"),
        fixes: vec![Fix {
            title: format!("Use {kp}"),
            action: FixAction::Edits(vec![(r, kp)]),
        }],
    }]
}

pub fn inspections() -> Vec<InspectionContribution> {
    vec![
        InspectionContribution {
            names: vec!["Anchor.toml"],
            catalogue: Some(catalogue),
            local: Some((
                "Anchor",
                Arc::new(|req: &LocalRequest| inspect(req.root, req.text, req.enabled)),
            )),
            ..Default::default()
        },
        InspectionContribution {
            extensions: vec!["rs"],
            // `declare_id!` only: `Anchor.toml`'s catalogue declares it.
            reports: vec![KEY_MISMATCH],
            local: Some((
                "Anchor",
                Arc::new(|req: &LocalRequest| {
                    if !req.root.join("Anchor.toml").is_file() || !req.text.contains("declare_id!")
                    {
                        return Vec::new();
                    }
                    inspect_declare_id(req.root, req.path, req.text, req.enabled)
                }),
            )),
            ..Default::default()
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project() -> std::path::PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "oxide-anchor-toml-{}-{:?}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos(),
            std::thread::current().id()
        ));
        std::fs::create_dir_all(dir.join("programs/counter/src")).unwrap();
        std::fs::create_dir_all(dir.join("target/deploy")).unwrap();
        std::fs::write(
            dir.join("programs/counter/Cargo.toml"),
            "[package]\nname = \"counter\"\n",
        )
        .unwrap();
        let mut kp = vec![1u8; 32];
        kp.extend([0u8; 31]);
        kp.push(1);
        std::fs::write(
            dir.join("target/deploy/counter-keypair.json"),
            serde_json::to_string(&kp).unwrap(),
        )
        .unwrap();
        dir
    }

    #[test]
    fn completes_sections_keys_values_and_programs() {
        let dir = project();
        let labels = |text: &str| -> Vec<String> {
            complete(&dir, text, text.len())
                .unwrap_or_default()
                .into_iter()
                .map(|i| i.label)
                .collect()
        };
        assert!(labels("[prov").contains(&"provider".to_string()));
        assert!(labels("[provider]\ncl").contains(&"cluster".to_string()));
        assert!(labels("[provider]\ncluster = \"de").contains(&"devnet".to_string()));
        assert_eq!(labels("[features]\nseeds = "), ["true", "false"]);
        let items = complete(&dir, "[programs.localnet]\nco", 21).unwrap();
        assert_eq!(items[0].label, "counter");
        assert_eq!(
            items[0].insert,
            "counter = \"11111111111111111111111111111112\""
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn inspections_find_problems() {
        let dir = project();
        let text = "[programs.localnet]\ncounter = \"Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS\"\nother = \"nope!\"\n\n[provider]\ncluster = \"moon\"\nwallet = \"missing.json\"\n";
        let found = inspect(&dir, text, &|_| true);
        let ids: Vec<&str> = found.iter().map(|f| f.id.as_str()).collect();
        assert_eq!(
            ids,
            [
                KEY_MISMATCH,
                UNKNOWN_PROGRAM,
                BAD_ID,
                UNKNOWN_CLUSTER,
                NO_WALLET
            ]
        );
        assert_eq!(
            &text[found[0].range.clone()],
            "Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS"
        );
        assert_eq!(found[0].fixes.len(), 2);
        // declare_id! too.
        let lib = dir.join("programs/counter/src/lib.rs");
        let src = "declare_id!(\"Fg6PaFpoGXkYsidMpWTK6W2BeZ7FEfcYkg476zPFsLnS\");\n";
        let f = inspect_declare_id(&dir, &lib, src, &|_| true);
        assert_eq!(f.len(), 1);
        assert!(
            inspect_declare_id(
                &dir,
                &lib,
                "declare_id!(\"11111111111111111111111111111112\");",
                &|_| true
            )
            .is_empty()
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
