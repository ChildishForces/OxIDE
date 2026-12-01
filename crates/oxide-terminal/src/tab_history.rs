//! A terminal tab's own command history (D-861), as IntelliJ keeps one per
//! tab: the shell reads it when the tab is restored, so ↑ recalls that
//! tab's commands, and adds each command to it as it runs.
//!
//! The shells are bash, zsh and fish. Each starts through a small script of
//! OxIDE's (`shell/`, written to a folder the caller gives) that reads the
//! user's own startup files first, as the shell would have, then points the
//! history at the tab's file: bash through `--rcfile` (IntelliJ's way in),
//! zsh through `ZDOTDIR` (IntelliJ's too), fish through `--init-command`.
//! The shell's own history file keeps getting every command (IntelliJ's
//! bash cuts a closed tab's commands off from it). Other shells (`sh`,
//! PowerShell, `cmd`) keep their own history only, as in IntelliJ.

use std::path::{Path, PathBuf};

/// A tab's own command history: the file it's kept in, and the folder
/// OxIDE's shell scripts are written to (the user's own, never shared with
/// another user: the shell runs what's there).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TabHistory {
    pub file: PathBuf,
    pub scripts: PathBuf,
}

/// Environment variables, as `Session::spawn_program` takes them.
type Env = Vec<(String, String)>;

/// Which way a shell is given its tab's history.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    Bash,
    Zsh,
    Fish,
}

/// The scripts, by their path under the scripts folder.
const SCRIPTS: &[(&str, &str)] = &[
    ("bash/oxide.bash", include_str!("../shell/bash/oxide.bash")),
    ("zsh/.zshenv", include_str!("../shell/zsh/.zshenv")),
    ("zsh/.zprofile", include_str!("../shell/zsh/.zprofile")),
    ("zsh/.zshrc", include_str!("../shell/zsh/.zshrc")),
    (
        "zsh/source-original.zsh",
        include_str!("../shell/zsh/source-original.zsh"),
    ),
    ("fish/oxide.fish", include_str!("../shell/fish/oxide.fish")),
];

fn kind(shell: &str) -> Option<Kind> {
    if !cfg!(unix) {
        return None;
    }
    match crate::shell_name(shell).as_str() {
        "bash" => Some(Kind::Bash),
        "zsh" => Some(Kind::Zsh),
        "fish" => Some(Kind::Fish),
        _ => None,
    }
}

/// Whether `shell` (a path or a name) keeps a tab's own history: bash, zsh
/// and fish, on Unix.
pub fn keeps_tab_history(shell: &str) -> bool {
    kind(shell).is_some()
}

/// Write the scripts into `dir` (only those that differ), its folders the
/// user's alone.
fn write_scripts(dir: &Path) -> std::io::Result<()> {
    for (name, text) in SCRIPTS {
        let path = dir.join(name);
        if std::fs::read_to_string(&path).is_ok_and(|t| t == *text) {
            continue;
        }
        if let Some(parent) = path.parent() {
            let mut b = std::fs::DirBuilder::new();
            b.recursive(true);
            #[cfg(unix)]
            std::os::unix::fs::DirBuilderExt::mode(&mut b, 0o700);
            b.create(parent)?;
        }
        // Written aside and renamed: a shell starting meanwhile never
        // reads half a script.
        let tmp = path.with_extension(format!("tmp-{}", std::process::id()));
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, &path)?;
    }
    Ok(())
}

/// A word for fish, single-quoted.
fn fish_quote(s: &str) -> String {
    format!("'{}'", s.replace('\\', "\\\\").replace('\'', "\\'"))
}

/// `shell`'s arguments and environment (added to `env`) to keep its tab's
/// history in `history`; `None` when it keeps none (another shell) or the
/// scripts can't be written (it starts as it would have).
pub(crate) fn launch(
    shell: &str,
    args: &[String],
    env: &[(String, String)],
    history: &TabHistory,
) -> Option<(Vec<String>, Env)> {
    let kind = kind(shell)?;
    if let Err(e) = write_scripts(&history.scripts) {
        eprintln!(
            "terminal: can't write the shell scripts to {}: {e}",
            history.scripts.display()
        );
        return None;
    }
    let file = history.file.to_string_lossy().into_owned();
    let mut env = env.to_vec();
    env.push(("OXIDE_COMMAND_HISTFILE".into(), file));
    let mut args = args.to_vec();
    match kind {
        Kind::Bash => {
            // A login shell doesn't read `--rcfile`: the script reads what
            // a login shell would, told through the environment.
            let n = args.len();
            args.retain(|a| a != "-l" && a != "--login");
            if args.len() != n {
                env.push(("OXIDE_LOGIN_SHELL".into(), "1".into()));
            }
            let rc = history.scripts.join("bash/oxide.bash");
            args.splice(
                0..0,
                ["--rcfile".to_string(), rc.to_string_lossy().into_owned()],
            );
        }
        Kind::Zsh => {
            // The user's own ZDOTDIR (the settings' environment first),
            // read by the scripts and given back.
            let original = env
                .iter()
                .rev()
                .find(|(k, _)| k == "ZDOTDIR")
                .map(|(_, v)| v.clone())
                .or_else(|| std::env::var("ZDOTDIR").ok())
                .filter(|v| !v.is_empty());
            env.retain(|(k, _)| k != "ZDOTDIR");
            if let Some(o) = original {
                env.push(("OXIDE_ORIGINAL_ZDOTDIR".into(), o));
            }
            let dir = history.scripts.join("zsh");
            env.push(("ZDOTDIR".into(), dir.to_string_lossy().into_owned()));
        }
        Kind::Fish => {
            let script = history.scripts.join("fish/oxide.fish");
            args.push(format!(
                "--init-command=source {}",
                fish_quote(&script.to_string_lossy())
            ));
        }
    }
    Some((args, env))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn shells_that_keep_a_tabs_history() {
        assert_eq!(keeps_tab_history("/bin/bash"), cfg!(unix));
        assert_eq!(keeps_tab_history("/bin/zsh"), cfg!(unix));
        assert_eq!(keeps_tab_history("/opt/homebrew/bin/fish"), cfg!(unix));
        assert!(!keeps_tab_history("/bin/sh"));
        assert!(!keeps_tab_history("powershell.exe"));
        assert!(!keeps_tab_history("cmd.exe"));
    }

    #[test]
    fn fish_words_are_quoted() {
        assert_eq!(fish_quote("/a b/it's\\x.fish"), "'/a b/it\\'s\\\\x.fish'");
    }

    #[cfg(unix)]
    #[test]
    fn each_shell_is_started_with_its_script() {
        let dir = std::env::temp_dir().join(format!("oxide-tab-history-{}", std::process::id()));
        let h = TabHistory {
            file: dir.join("history-1"),
            scripts: dir.join("shell"),
        };
        let env = vec![("ZDOTDIR".to_string(), "/z".to_string())];
        let login = vec!["-l".to_string()];
        let (args, e) = launch("/bin/bash", &login, &env, &h).unwrap();
        assert_eq!(args[0], "--rcfile");
        assert!(args[1].ends_with("bash/oxide.bash"));
        assert!(
            !args.contains(&"-l".to_string()),
            "a login shell skips --rcfile"
        );
        assert!(e.contains(&("OXIDE_LOGIN_SHELL".into(), "1".into())));
        assert!(
            e.iter()
                .any(|(k, v)| k == "OXIDE_COMMAND_HISTFILE" && v.ends_with("history-1"))
        );
        let (args, e) = launch("/bin/zsh", &login, &env, &h).unwrap();
        assert_eq!(args, login);
        assert!(e.contains(&("OXIDE_ORIGINAL_ZDOTDIR".into(), "/z".into())));
        let zdotdir: Vec<&String> = e
            .iter()
            .filter(|(k, _)| k == "ZDOTDIR")
            .map(|(_, v)| v)
            .collect();
        assert_eq!(zdotdir.len(), 1);
        assert!(zdotdir[0].ends_with("zsh"));
        let (args, _) = launch("fish", &login, &[], &h).unwrap();
        assert!(args[1].starts_with("--init-command=source '") && args[1].ends_with("oxide.fish'"));
        assert!(launch("/bin/sh", &login, &env, &h).is_none());
        for (name, text) in SCRIPTS {
            assert_eq!(
                std::fs::read_to_string(h.scripts.join(name)).unwrap(),
                *text
            );
        }
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The shell at `path` if it's installed (fish also from
    /// `OXIDE_TEST_FISH`).
    #[cfg(unix)]
    fn installed(name: &str) -> Option<String> {
        if name == "fish"
            && let Ok(p) = std::env::var("OXIDE_TEST_FISH")
        {
            return Some(p);
        }
        std::env::var("PATH")
            .unwrap_or_default()
            .split(':')
            .chain(["/bin", "/usr/bin", "/opt/homebrew/bin", "/usr/local/bin"])
            .map(|d| Path::new(d).join(name))
            .find(|p| p.is_file())
            .map(|p| p.to_string_lossy().into_owned())
    }

    /// Wait up to 15 s for `f`, draining the session's events.
    #[cfg(unix)]
    fn wait(s: &mut crate::Session, f: impl Fn(&crate::Session) -> bool) -> bool {
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(15);
        while std::time::Instant::now() < deadline {
            s.drain();
            if f(s) {
                return true;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        false
    }

    /// D-861 with a real shell (skipped when it isn't installed), all of it
    /// in a scratch home (`HOME`, `ZDOTDIR`, the XDG folders and the
    /// shared history file there): a command run in a tab is written to
    /// its file; another tab's command goes to its own; the first tab,
    /// started again, recalls its command with ↑, not the other's; the
    /// shell's own history file got both.
    #[cfg(unix)]
    fn round_trip(name: &str) {
        let Some(shell) = installed(name) else {
            eprintln!("{name} isn't installed: skipped");
            return;
        };
        let dir =
            std::env::temp_dir().join(format!("oxide-tab-history-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let home = dir.join("home");
        std::fs::create_dir_all(&home).unwrap();
        // zsh saves nothing unless told to (Linux has no /etc/zshrc).
        std::fs::write(home.join(".zshrc"), "HISTSIZE=1000\nSAVEHIST=1000\n").unwrap();
        let shared = match name {
            "fish" => home.join(".local/share/fish/fish_history"),
            "zsh" => home.join(".zsh_history"),
            _ => home.join(".bash_history"),
        };
        let h = |s: &str| s.to_string();
        let env = vec![
            (h("HOME"), home.to_string_lossy().into_owned()),
            (h("ZDOTDIR"), home.to_string_lossy().into_owned()),
            (h("HISTFILE"), shared.to_string_lossy().into_owned()),
            (
                h("XDG_DATA_HOME"),
                home.join(".local/share").to_string_lossy().into_owned(),
            ),
            (
                h("XDG_CONFIG_HOME"),
                home.join(".config").to_string_lossy().into_owned(),
            ),
            (h("PS1"), h("$ ")),
        ];
        // A space in the path, as in macOS's data folder.
        let tab = |n: &str| TabHistory {
            file: dir.join("Application Support").join(n),
            scripts: dir.join("Application Support/shell"),
        };
        std::fs::create_dir_all(dir.join("Application Support")).unwrap();
        let run = |history: &TabHistory, input: &[&str], seen: &str| -> String {
            let mut s = crate::Session::spawn_shell_keeping(
                &home,
                Some(&shell),
                &env,
                Some(history),
                std::sync::Arc::new(|| {}),
            )
            .expect("spawn");
            // The prompt drawn: the line editor is reading.
            assert!(
                wait(&mut s, |s| !s.text().trim().is_empty()),
                "{name}: no prompt"
            );
            std::thread::sleep(std::time::Duration::from_millis(300));
            for i in input {
                s.write(i.as_bytes().to_vec());
            }
            let found = wait(&mut s, |s| s.text().lines().any(|l| l.trim() == seen));
            let text = s.text();
            assert!(found, "{name}: {seen} not printed:\n{text}");
            // The prompt after it: the command is in the tab's file.
            let file = history.file.clone();
            let wanted = format!("echo {seen}");
            assert!(
                wait(&mut s, |_| std::fs::read_to_string(&file).is_ok_and(|t| t
                    .contains(&wanted)
                    || t.contains(&format!("'{wanted}'")))),
                "{name}: not in the tab's file"
            );
            drop(s);
            text
        };
        let (first, other) = (tab("history-1"), tab("history-2"));
        run(&first, &["echo oxide-first\r"], "oxide-first");
        run(&other, &["echo oxide-other\r"], "oxide-other");
        // Started again: ↑ is the tab's last command, not the other tab's.
        run(&first, &["\x1b[A", "\r"], "oxide-first");
        let own = std::fs::read_to_string(&first.file).unwrap();
        assert!(!own.contains("oxide-other"), "{name}: {own}");
        // The hang-up's own save, after the drop.
        let both = |t: &String| t.contains("oxide-first") && t.contains("oxide-other");
        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(5);
        let mut text = String::new();
        while std::time::Instant::now() < deadline {
            text = std::fs::read_to_string(&shared).unwrap_or_default();
            if both(&text) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        assert!(both(&text), "{name}: the shell's own file: {text}");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_bash_tab_keeps_its_own_history() {
        round_trip("bash");
    }

    #[cfg(unix)]
    #[test]
    fn a_zsh_tab_keeps_its_own_history() {
        round_trip("zsh");
    }

    #[cfg(unix)]
    #[test]
    fn a_fish_tab_keeps_its_own_history() {
        round_trip("fish");
    }
}
