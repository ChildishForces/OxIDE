//! The Anchor run configuration (S26, RustRover's Anchor build and test
//! configurations): `anchor build`, `test`, `deploy`, `localnet`, `keys
//! sync`, `idl build`, `clean` or a script of `[scripts]`, against a
//! cluster when one is chosen; and a Surfpool localnet (`surfpool
//! start`, Solana's local network that forks mainnet's accounts as
//! they're used). A project with an `Anchor.toml` gets Anchor Build and
//! Anchor Test.

use std::path::Path;

use oxide_workbench::profile::RunConfig;
use oxide_workbench::run_configs::{ConfigField, ConfigType, FieldKind, Values};

pub const KIND: &str = "anchor";
const COMMAND: &str = "command";
const CLUSTER: &str = "cluster";
const SCRIPT: &str = "script";
const ARGS: &str = "args";
const CWD: &str = "cwd";

const COMMANDS: &[(&str, &str)] = &[
    ("build", "build"),
    ("test", "test"),
    ("deploy", "deploy"),
    ("localnet", "localnet"),
    ("keys sync", "keys sync"),
    ("idl build", "idl build"),
    ("clean", "clean"),
    ("run", "run (a script of [scripts])"),
    ("surfpool", "Surfpool localnet"),
];

/// Words of an argument line (quotes keep spaces).
fn words(s: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut q: Option<char> = None;
    let mut has = false;
    for c in s.chars() {
        match (q, c) {
            (None, '"' | '\'') => {
                q = Some(c);
                has = true;
            }
            (Some(x), c) if c == x => q = None,
            (None, c) if c.is_whitespace() => {
                if has {
                    out.push(std::mem::take(&mut cur));
                    has = false;
                }
            }
            (_, c) => {
                cur.push(c);
                has = true;
            }
        }
    }
    if has {
        out.push(cur);
    }
    out
}

/// The program and its arguments.
pub fn command_line(v: &Values) -> Result<(String, Vec<String>), String> {
    let get = |k: &str| v.get(k).map(|s| s.trim().to_string()).unwrap_or_default();
    let cmd = get(COMMAND);
    let cmd = if cmd.is_empty() {
        "build".to_string()
    } else {
        cmd
    };
    if cmd == "surfpool" {
        let mut args = vec!["start".to_string()];
        args.extend(words(&get(ARGS)));
        return Ok(("surfpool".into(), args));
    }
    let mut args: Vec<String> = cmd.split(' ').map(str::to_string).collect();
    if cmd == "run" {
        let s = get(SCRIPT);
        if s.is_empty() {
            return Err("Name the script of Anchor.toml's [scripts] to run".into());
        }
        args.push(s);
    }
    let cluster = get(CLUSTER);
    if !cluster.is_empty() && matches!(cmd.as_str(), "test" | "deploy" | "run" | "idl build") {
        args.push("--provider.cluster".into());
        args.push(cluster);
    }
    args.extend(words(&get(ARGS)));
    Ok(("anchor".into(), args))
}

fn command(root: &Path, v: &Values) -> Result<RunConfig, String> {
    let (program, args) = command_line(v)?;
    let cwd = v
        .get(CWD)
        .map(|s| s.trim())
        .filter(|s| !s.is_empty())
        .map_or_else(|| root.to_path_buf(), |s| root.join(s));
    Ok(RunConfig {
        name: format!("{program} {}", args.join(" ")),
        program,
        args,
        cwd,
        env: Vec::new(),
        ..Default::default()
    })
}

fn detect(root: &Path) -> Vec<(String, Values)> {
    if !root.join("Anchor.toml").is_file() {
        return Vec::new();
    }
    ["build", "test"]
        .into_iter()
        .map(|c| {
            (
                format!("Anchor {}{}", c[..1].to_uppercase(), &c[1..]),
                Values::from([(COMMAND.to_string(), c.to_string())]),
            )
        })
        .collect()
}

pub fn anchor_type(icon: Option<oxide_render::Icon>) -> ConfigType {
    let text = |key, title, placeholder, help| ConfigField {
        key,
        title,
        kind: FieldKind::Text,
        default: "",
        placeholder,
        help,
    };
    ConfigType {
        id: KIND,
        name: "Anchor",
        icon,
        fields: vec![
            ConfigField {
                key: COMMAND,
                title: "Command",
                kind: FieldKind::Choice(COMMANDS.to_vec()),
                default: "build",
                placeholder: "",
                help: "What anchor runs; Surfpool starts a local network instead (surfpool start).",
            },
            text(
                CLUSTER,
                "Cluster",
                "Anchor.toml's",
                "localnet, devnet, testnet, mainnet or an RPC URL: for test, deploy, run and idl build",
            ),
            text(
                SCRIPT,
                "Script",
                "",
                "For run: a name from Anchor.toml's [scripts]",
            ),
            text(
                ARGS,
                "Arguments",
                "",
                "More arguments (anchor test --skip-local-validator, surfpool start --rpc-url …)",
            ),
            text(
                CWD,
                "Working directory",
                "The project's folder",
                "Relative to the project",
            ),
        ],
        command: Box::new(command),
        debug: None,
        runnables: None,
        upgrade: None,
        detect: Some(detect),
        tests: None,
        for_tests: None,
        test_id: None,
        destination: None,
        build: None,
        coverage: None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn v(pairs: &[(&str, &str)]) -> Values {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.to_string()))
            .collect()
    }

    #[test]
    fn command_lines() {
        assert_eq!(
            command_line(&v(&[])).unwrap(),
            ("anchor".into(), vec!["build".into()])
        );
        assert_eq!(
            command_line(&v(&[
                (COMMAND, "test"),
                (CLUSTER, "devnet"),
                (ARGS, "--skip-local-validator")
            ]))
            .unwrap()
            .1,
            [
                "test",
                "--provider.cluster",
                "devnet",
                "--skip-local-validator"
            ]
        );
        assert_eq!(
            command_line(&v(&[(COMMAND, "keys sync"), (CLUSTER, "devnet")]))
                .unwrap()
                .1,
            ["keys", "sync"]
        );
        assert_eq!(
            command_line(&v(&[
                (COMMAND, "surfpool"),
                (ARGS, "--rpc-url 'https://x'")
            ]))
            .unwrap(),
            (
                "surfpool".into(),
                vec!["start".into(), "--rpc-url".into(), "https://x".into()]
            )
        );
        assert!(command_line(&v(&[(COMMAND, "run")])).is_err());
        assert_eq!(
            command_line(&v(&[(COMMAND, "run"), (SCRIPT, "seed")]))
                .unwrap()
                .1,
            ["run", "seed"]
        );
    }

    #[test]
    fn detected_in_anchor_projects() {
        let dir = std::env::temp_dir().join(format!(
            "oxide-anchor-run-{}",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        assert!(detect(&dir).is_empty());
        std::fs::write(dir.join("Anchor.toml"), "").unwrap();
        let names: Vec<String> = detect(&dir).into_iter().map(|(n, _)| n).collect();
        assert_eq!(names, ["Anchor Build", "Anchor Test"]);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
