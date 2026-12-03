//! Test History (S22), as IntelliJ's: each finished test run kept (its
//! results, outputs and console) in the project's data folder, the last
//! ten; the Run window's test toolbar lists them, and one chosen opens
//! in a tab of its own, as it ended.

use std::path::{Path, PathBuf};

use serde_json::json;

use crate::test_runner::TestTree;

/// How many runs are kept (IntelliJ's ten).
pub const KEEP: usize = 10;
/// The most of a run's console kept (its end).
const OUTPUT_MAX: usize = 1 << 20;

/// A saved run, as listed.
#[derive(Clone, Debug, PartialEq)]
pub struct Entry {
    pub path: PathBuf,
    pub config: String,
    /// When it ended (seconds since 1970).
    pub time: i64,
    pub passed: usize,
    pub failed: usize,
    pub ignored: usize,
}

impl Entry {
    /// Its row: the configuration, when, and how it went.
    pub fn title(&self, now: i64) -> String {
        let when = oxide_git::when(self.time, oxide_ui::local_utc_offset(), now);
        let how = if self.failed > 0 {
            format!("{} failed, {} passed", self.failed, self.passed)
        } else {
            format!("{} passed", self.passed)
        };
        format!("{} · {when} · {how}", self.config)
    }
}

fn folder(project: &Path) -> Option<PathBuf> {
    crate::state::project_dir(project).map(|d| d.join("test-history"))
}

fn now_millis() -> u128 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_millis())
}

/// Keep a finished run of configuration `config`; the oldest beyond
/// [`KEEP`] go.
pub fn save(project: &Path, config: &str, tree: &TestTree, output: &str) -> std::io::Result<()> {
    let Some(dir) = folder(project) else {
        return Ok(());
    };
    save_in(&dir, config, tree, output, now_millis())
}

fn save_in(
    dir: &Path,
    config: &str,
    tree: &TestTree,
    output: &str,
    millis: u128,
) -> std::io::Result<()> {
    std::fs::create_dir_all(dir)?;
    let c = tree.counts();
    let mut start = output.len().saturating_sub(OUTPUT_MAX);
    while !output.is_char_boundary(start) {
        start += 1;
    }
    let v = json!({
        "config": config,
        "time": (millis / 1000) as i64,
        "passed": c.passed,
        "failed": c.failed,
        "ignored": c.ignored,
        "tree": tree.to_json(),
        "output": &output[start..],
    });
    std::fs::write(dir.join(format!("{millis:020}.json")), v.to_string())?;
    let mut files = runs(dir);
    files.sort();
    let excess = files.len().saturating_sub(KEEP);
    for f in files.into_iter().take(excess) {
        let _ = std::fs::remove_file(f);
    }
    Ok(())
}

fn runs(dir: &Path) -> Vec<PathBuf> {
    std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .filter_map(Result::ok)
        .map(|e| e.path())
        .filter(|p| p.extension().is_some_and(|x| x == "json"))
        .collect()
}

/// The runs kept, the newest first.
pub fn list(project: &Path) -> Vec<Entry> {
    folder(project).map_or_else(Vec::new, |d| list_in(&d))
}

fn list_in(dir: &Path) -> Vec<Entry> {
    let mut files = runs(dir);
    files.sort();
    files.reverse();
    files
        .into_iter()
        .filter_map(|path| {
            let v: serde_json::Value =
                serde_json::from_str(&std::fs::read_to_string(&path).ok()?).ok()?;
            let n = |k: &str| v[k].as_u64().unwrap_or(0) as usize;
            Some(Entry {
                config: v["config"].as_str()?.to_string(),
                time: v["time"].as_i64().unwrap_or(0),
                passed: n("passed"),
                failed: n("failed"),
                ignored: n("ignored"),
                path,
            })
        })
        .collect()
}

/// A kept run: its results and console.
pub fn load(path: &Path) -> Option<(TestTree, String)> {
    let v: serde_json::Value = serde_json::from_str(&std::fs::read_to_string(path).ok()?).ok()?;
    let tree = TestTree::from_json(&v["tree"])?;
    Some((tree, v["output"].as_str().unwrap_or_default().to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::test_runner::TestEvent;

    #[test]
    fn runs_are_kept_listed_and_read_back() {
        let dir = std::env::temp_dir().join(format!("oxide-test-history-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let mut tree = TestTree::default();
        tree.event(TestEvent::Started("a::works".into()));
        tree.event(TestEvent::Passed {
            name: "a::works".into(),
            secs: Some(0.5),
            output: String::new(),
        });
        tree.event(TestEvent::Started("a::breaks".into()));
        tree.event(TestEvent::Failed {
            name: "a::breaks".into(),
            secs: None,
            output: "assertion failed\n".into(),
        });
        tree.finish_with(Some(101));
        for i in 0..12u128 {
            save_in(
                &dir,
                &format!("Tests {i}"),
                &tree,
                "the console\n",
                1_000_000 + i,
            )
            .unwrap();
        }
        let all = list_in(&dir);
        assert_eq!(all.len(), KEEP, "the oldest went");
        assert_eq!(all[0].config, "Tests 11", "newest first");
        assert_eq!((all[0].passed, all[0].failed), (1, 1));
        let (back, output) = load(&all[0].path).unwrap();
        assert_eq!(output, "the console\n");
        assert!(back.finished);
        assert_eq!(back.counts(), tree.counts());
        assert_eq!(back.failed(), tree.failed());
        let breaks = back.nodes.iter().find(|n| n.full == "a::breaks").unwrap();
        assert_eq!(breaks.output, "assertion failed\n");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
