//! Claude Code as a coding agent (ADR 0014): run through its ACP adapter,
//! `@agentclientprotocol/claude-agent-acp`, which drives Claude Code with
//! the user's own sign-in. An installed `claude-agent-acp` is used if
//! there is one, else `npx` fetches and runs the adapter.
//!
//! An app opened from the Finder doesn't get the shell's `PATH`, so the
//! programs are also looked for where Node is usually installed (nvm,
//! Homebrew), and the adapter gets the folder found on its `PATH`.

use std::path::{Path, PathBuf};

use oxide_acp::AgentCommand;
use oxide_workbench::agents::AgentContribution;

/// The adapter's npm package.
pub const ADAPTER: &str = "@agentclientprotocol/claude-agent-acp";

/// Claude Code, if it can start (else why not).
pub fn agent() -> AgentContribution {
    AgentContribution {
        id: "claude",
        name: "Claude Code".into(),
        icon: oxide_render::Icon::from_svg(include_bytes!("../icons/agent.svg")),
        command: command(&search_dirs()),
    }
}

/// How to start the adapter from what's in `dirs`.
pub fn command(dirs: &[PathBuf]) -> Result<AgentCommand, String> {
    let find = |name: &str| dirs.iter().map(|d| d.join(name)).find(|p| p.is_file());
    let path_env = |bin: &Path| {
        let dir = bin.parent().map(Path::to_path_buf).unwrap_or_default();
        let rest = std::env::var("PATH").unwrap_or_default();
        vec![("PATH".to_string(), format!("{}:{rest}", dir.display()))]
    };
    if let Some(bin) = find("claude-agent-acp") {
        return Ok(AgentCommand {
            program: bin.display().to_string(),
            args: Vec::new(),
            env: path_env(&bin),
        });
    }
    match find("npx") {
        Some(npx) => Ok(AgentCommand {
            program: npx.display().to_string(),
            args: vec!["-y".into(), ADAPTER.into()],
            env: path_env(&npx),
        }),
        None => Err("needs Node.js (npx) to run its ACP adapter".into()),
    }
}

/// Where to look: `PATH`, then Homebrew's and nvm's folders (the newest
/// Node first).
fn search_dirs() -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    dirs.extend(["/opt/homebrew/bin", "/usr/local/bin"].map(PathBuf::from));
    if let Some(home) = std::env::var_os("HOME") {
        let nvm = Path::new(&home).join(".nvm/versions/node");
        let mut versions: Vec<PathBuf> = std::fs::read_dir(&nvm)
            .into_iter()
            .flatten()
            .flatten()
            .map(|e| e.path().join("bin"))
            .collect();
        versions.sort();
        dirs.extend(versions.into_iter().rev());
    }
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;

    /// An installed adapter first, else `npx` running it, else why not;
    /// the folder found goes on its `PATH`.
    #[test]
    fn finds_the_adapter_or_npx() {
        let dir = std::env::temp_dir().join(format!("oxide-claude-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        assert!(command(std::slice::from_ref(&dir)).is_err());
        std::fs::write(dir.join("npx"), "").unwrap();
        let c = command(std::slice::from_ref(&dir)).unwrap();
        assert!(c.program.ends_with("npx"));
        assert_eq!(c.args, ["-y", ADAPTER]);
        assert!(c.env[0].1.starts_with(&dir.display().to_string()));
        std::fs::write(dir.join("claude-agent-acp"), "").unwrap();
        let c = command(std::slice::from_ref(&dir)).unwrap();
        assert!(c.program.ends_with("claude-agent-acp") && c.args.is_empty());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
