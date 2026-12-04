//! Pandoc (S25, IntelliJ's Markdown export and import, which use it):
//! where Pandoc is installed, the Project view's **Export to Word (DOCX)**
//! on a Markdown file and **Import as Markdown** on a Word document, each
//! run on a worker, the result beside the original.

use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc::{Receiver, Sender, channel};

use oxide_ui::Waker;
use oxide_ui::kit::{Action, WidgetTree};
use oxide_workbench::profile::{BackgroundTask, Contributions, FileAction, LanguageProfile};

const EXPORT: &str = "pandoc.toDocx:";
const IMPORT: &str = "pandoc.fromDocx:";

/// Pandoc where it's installed: the `PATH`, then Homebrew's and the usual
/// places.
pub fn find() -> Option<PathBuf> {
    let exe = if cfg!(windows) {
        "pandoc.exe"
    } else {
        "pandoc"
    };
    let mut dirs: Vec<PathBuf> = std::env::var_os("PATH")
        .map(|p| std::env::split_paths(&p).collect())
        .unwrap_or_default();
    dirs.extend(
        ["/opt/homebrew/bin", "/usr/local/bin", "/usr/bin"]
            .iter()
            .map(PathBuf::from),
    );
    dirs.into_iter().map(|d| d.join(exe)).find(|p| p.is_file())
}

/// `input` converted by `pandoc` into `output` (formats by their endings;
/// Markdown as GitHub's, pictures from a Word file put beside the new
/// Markdown, in `media/`).
pub fn convert(pandoc: &Path, input: &Path, output: &Path) -> Result<(), String> {
    let dir = input.parent().unwrap_or(Path::new("."));
    let mut cmd = Command::new(pandoc);
    cmd.current_dir(dir).arg(input).arg("-o").arg(output);
    if output.extension().is_some_and(|e| e == "md") {
        cmd.args(["-t", "gfm", "--wrap=none"]);
        if let Some(out_dir) = output.parent() {
            cmd.arg(format!("--extract-media={}", out_dir.display()));
        }
    } else {
        cmd.args(["-f", "gfm"]);
        cmd.arg(format!("--resource-path={}", dir.display()));
    }
    let out = cmd
        .stdin(Stdio::null())
        .output()
        .map_err(|e| format!("can't start Pandoc: {e}"))?;
    if out.status.success() {
        Ok(())
    } else {
        let err = String::from_utf8_lossy(&out.stderr);
        Err(err
            .lines()
            .find(|l| !l.trim().is_empty())
            .unwrap_or("Pandoc failed")
            .to_string())
    }
}

/// The file a conversion makes: beside the input, with the other ending
/// (a free name if one's there).
pub fn output_for(input: &Path, ext: &str) -> PathBuf {
    let first = input.with_extension(ext);
    if !first.exists() {
        return first;
    }
    let stem = input
        .file_stem()
        .map(|s| s.to_string_lossy().into_owned())
        .unwrap_or_default();
    (1..)
        .map(|i| input.with_file_name(format!("{stem}-{i}.{ext}")))
        .find(|p| !p.exists())
        .expect("a free name")
}

pub struct PandocProfile;

impl LanguageProfile for PandocProfile {
    fn id(&self) -> &'static str {
        "pandoc"
    }

    fn name(&self) -> &'static str {
        "Pandoc"
    }

    fn detect(&self, _root: &Path) -> bool {
        find().is_some()
    }

    fn always(&self) -> bool {
        true
    }

    fn activate(&self, _root: &Path) -> Contributions {
        Contributions {
            file_actions: vec![
                FileAction {
                    names: vec!["*.md", "*.markdown"],
                    title: "Export to Word (DOCX)",
                    prefix: EXPORT,
                    submenu: None,
                    run: None,
                },
                FileAction {
                    names: vec!["*.docx"],
                    title: "Import as Markdown",
                    prefix: IMPORT,
                    submenu: None,
                    run: None,
                },
            ],
            tasks: vec![Box::new(Runs::default())],
            ..Default::default()
        }
    }
}

/// The conversions under way, and what's to say.
#[derive(Default)]
struct Runs {
    done: Option<(Sender<String>, Receiver<String>)>,
}

impl BackgroundTask for Runs {
    fn start(&mut self, _waker: Waker) {
        self.done = Some(channel());
    }

    fn poll(&mut self, _tree: &mut WidgetTree) -> Option<String> {
        let (_, rx) = self.done.as_ref()?;
        let mut last = None;
        while let Ok(m) = rx.try_recv() {
            last = Some(m);
        }
        last
    }

    fn perform(&mut self, action: &Action, waker: &Waker) -> bool {
        let a = action.as_str();
        let (input, ext) = if let Some(p) = a.strip_prefix(EXPORT) {
            (PathBuf::from(p), "docx")
        } else if let Some(p) = a.strip_prefix(IMPORT) {
            (PathBuf::from(p), "md")
        } else {
            return false;
        };
        let Some(tx) = self.done.as_ref().map(|(tx, _)| tx.clone()) else {
            return false;
        };
        let w = waker.clone();
        let _ = std::thread::Builder::new()
            .name("pandoc".into())
            .spawn(move || {
                let out = output_for(&input, ext);
                let said = match find() {
                    None => "Pandoc isn't installed".to_string(),
                    Some(pandoc) => match convert(&pandoc, &input, &out) {
                        Ok(()) => format!(
                            "Saved {}",
                            out.file_name().unwrap_or_default().to_string_lossy()
                        ),
                        Err(e) => format!("Pandoc: {e}"),
                    },
                };
                let _ = tx.send(said);
                w.wake();
            });
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stand-in for Pandoc (a script writing its arguments): both ways'
    /// command lines, and the free names.
    #[cfg(unix)]
    #[test]
    fn conversions() {
        use std::os::unix::fs::PermissionsExt;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("oxide-pandoc-{stamp}"));
        std::fs::create_dir_all(&dir).unwrap();
        let fake = dir.join("pandoc");
        std::fs::write(
            &fake,
            "#!/bin/sh\necho \"$@\" > args.txt\nwhile [ \"$1\" != \"-o\" ]; do shift; done\necho made > \"$2\"\n",
        )
        .unwrap();
        std::fs::set_permissions(&fake, std::fs::Permissions::from_mode(0o755)).unwrap();
        let md = dir.join("notes.md");
        std::fs::write(&md, "# Notes\n").unwrap();
        let docx = output_for(&md, "docx");
        assert_eq!(docx, dir.join("notes.docx"));
        convert(&fake, &md, &docx).unwrap();
        assert!(docx.is_file());
        let args = std::fs::read_to_string(dir.join("args.txt")).unwrap();
        assert!(
            args.contains("-f gfm") && args.contains("--resource-path="),
            "{args}"
        );
        // Back: a free name, GitHub's Markdown, media extracted.
        let back = output_for(&docx, "md");
        assert_eq!(back, dir.join("notes-1.md"));
        convert(&fake, &docx, &back).unwrap();
        let args = std::fs::read_to_string(dir.join("args.txt")).unwrap();
        assert!(
            args.contains("-t gfm") && args.contains("--extract-media="),
            "{args}"
        );
        // A failure says Pandoc's first line.
        let bad = dir.join("bad");
        std::fs::write(&bad, "#!/bin/sh\necho 'Unknown input format' >&2\nexit 2\n").unwrap();
        std::fs::set_permissions(&bad, std::fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(
            convert(&bad, &md, &docx).unwrap_err(),
            "Unknown input format"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
