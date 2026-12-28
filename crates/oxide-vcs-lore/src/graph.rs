//! The history. `lore history` follows only the first parent, so what was
//! merged in is asked for from each second parent. A revision never
//! changes: each is read once.

use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::path::Path;

use oxide_vcs::Commit;
use serde_json::Value;

use crate::cli::{self, Events};

/// A revision, and its number: one more than its parents' highest, so a
/// parent's is always lower.
#[derive(Clone, Debug)]
pub struct Node {
    pub commit: Commit,
    pub number: u64,
}

pub type Nodes = HashMap<String, Node>;

/// Revisions a command asks for from a place nothing is known of.
const PAGE: &str = "500";
/// And from where something was merged in: usually a few.
const MERGED: &str = "32";
/// Commands run at once.
pub const AT_ONCE: usize = 8;

/// Each revision in `events`: an `entry` event, and its `metadata` after
/// it.
pub fn nodes(events: &Events, entry: &str) -> Vec<Node> {
    let mut out: Vec<Node> = Vec::new();
    for event in &events.0 {
        let data = &event["data"];
        if event["tagName"] == entry {
            let Some(id) = cli::id(&data["revision"]) else {
                continue;
            };
            let parents = data["parent"].as_array();
            let parents = parents.into_iter().flatten().filter_map(cli::id);
            out.push(Node {
                number: data["revisionNumber"].as_u64().unwrap_or(0),
                commit: Commit {
                    id,
                    parents: parents.collect(),
                    ..Default::default()
                },
            });
        } else if event["tagName"] == "metadata"
            && let Some(node) = out.last_mut()
        {
            describe(&mut node.commit, data);
        }
    }
    out
}

/// One of a revision's facts.
fn describe(commit: &mut Commit, data: &Value) {
    let value = &data["value"]["data"];
    match data["key"].as_str() {
        Some("message") => {
            commit.message = value.as_str().unwrap_or("").to_string();
            commit.summary = commit.message.lines().next().unwrap_or("").to_string();
        }
        Some("timestamp") => {
            commit.time = value.as_i64().unwrap_or(0) / 1000;
            // It doesn't say the author's zone: the user's own.
            commit.offset = offset_at(commit.time);
        }
        Some("created-by") => {
            commit.author = value.as_str().unwrap_or("").to_string();
            if commit.author.contains('@') {
                commit.email = commit.author.clone();
            }
        }
        _ => {}
    }
}

/// The local zone's offset from UTC then, in seconds.
fn offset_at(time: i64) -> i32 {
    let at = jiff::Timestamp::from_second(time).unwrap_or_default();
    jiff::tz::TimeZone::system().to_offset(at).seconds()
}

/// The revisions reached from `tips` and not from `hide`, a child before
/// its parents, at most `limit`; or those to be read first.
fn walk(
    nodes: &Nodes,
    tips: &[String],
    hide: &[String],
    limit: usize,
) -> Result<Vec<String>, Vec<String>> {
    let mut hidden: HashSet<&str> = hide.iter().map(String::as_str).collect();
    let mut seen: HashSet<&str> = HashSet::new();
    let mut missing: Vec<String> = Vec::new();
    // Highest number first: all of a revision's children come before it, so
    // whether it's hidden is known when it's reached.
    let mut next: BinaryHeap<(u64, &str)> = BinaryHeap::new();
    // Those in `next` that aren't hidden: none, and it's over.
    let mut shown = 0;
    let mut out: Vec<String> = Vec::new();
    let starts = tips.iter().chain(hide).map(String::as_str);
    let mut reached: Vec<&str> = starts.collect();
    while out.len() < limit {
        for id in reached.drain(..) {
            if !seen.insert(id) {
                continue;
            }
            match nodes.get(id) {
                Some(node) => {
                    next.push((node.number, id));
                    shown += usize::from(!hidden.contains(id));
                }
                None => missing.push(id.to_string()),
            }
        }
        if shown == 0 {
            break;
        }
        let Some((_, id)) = next.pop() else { break };
        let hide = hidden.contains(id);
        if !hide {
            shown -= 1;
            out.push(id.to_string());
        }
        for parent in &nodes[id].commit.parents {
            if hide && hidden.insert(parent) && seen.contains(parent.as_str()) {
                // It was waiting to be shown.
                shown -= usize::from(nodes.contains_key(parent));
            }
            reached.push(parent);
        }
    }
    match missing.is_empty() {
        true => Ok(out),
        false => Err(missing),
    }
}

/// `ids` newest first, a child always before its parents.
fn by_time(nodes: &Nodes, ids: Vec<String>) -> Vec<Commit> {
    let mut children: HashMap<&str, usize> = ids.iter().map(|id| (id.as_str(), 0)).collect();
    for id in &ids {
        for parent in &nodes[id].commit.parents {
            if let Some(n) = children.get_mut(parent.as_str()) {
                *n += 1;
            }
        }
    }
    let key = |id: &str| {
        (
            nodes[id].commit.time,
            nodes[id].number,
            Reverse(id.to_string()),
        )
    };
    let mut ready: BinaryHeap<_> = children
        .iter()
        .filter(|(_, n)| **n == 0)
        .map(|(id, _)| key(id))
        .collect();
    let mut out = Vec::with_capacity(ids.len());
    while let Some((_, _, Reverse(id))) = ready.pop() {
        let commit = &nodes[&id].commit;
        for parent in &commit.parents {
            if let Some(n) = children.get_mut(parent.as_str()) {
                *n -= 1;
                if *n == 0 {
                    ready.push(key(parent));
                }
            }
        }
        out.push(commit.clone());
    }
    out
}

/// The commits reached from `tips` and not from `hide`, newest first, at
/// most `limit`: those not in `nodes` yet are read into it.
pub fn commits(
    root: &Path,
    nodes: &std::sync::Mutex<Nodes>,
    tips: &[String],
    hide: &[String],
    limit: usize,
) -> Result<Vec<Commit>, String> {
    let mut first = true;
    loop {
        let missing = {
            let known = nodes.lock().unwrap_or_else(|e| e.into_inner());
            match walk(&known, tips, hide, limit) {
                Ok(ids) => return Ok(by_time(&known, ids)),
                Err(missing) => missing,
            }
        };
        let count = if first { PAGE } else { MERGED };
        first = false;
        let read = at_once(&missing, |id| {
            let events = cli::run(root, &["history", count, "--revision", id])?;
            let read = self::nodes(&events, "revisionHistoryEntry");
            match read.iter().any(|n| n.commit.id == *id) {
                true => Ok(read),
                // Asked again, it would say the same.
                false => Err(format!("Lore has no revision {id}")),
            }
        });
        for some in read {
            let mut known = nodes.lock().unwrap_or_else(|e| e.into_inner());
            for node in some? {
                known.insert(node.commit.id.clone(), node);
            }
        }
    }
}

/// `f` of each item, several at once, in the items' order.
pub fn at_once<T: Sync, R: Send>(items: &[T], f: impl Fn(&T) -> R + Sync) -> Vec<R> {
    if items.len() < 2 {
        return items.iter().map(f).collect();
    }
    let size = items.len().div_ceil(AT_ONCE);
    std::thread::scope(|s| {
        let threads: Vec<_> = items
            .chunks(size)
            .map(|some| s.spawn(|| some.iter().map(&f).collect::<Vec<R>>()))
            .collect();
        let done = threads
            .into_iter()
            .flat_map(|t| t.join().expect("no panic"));
        done.collect()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Revisions as `(id, number, time, parents)`.
    fn known(of: &[(&str, u64, i64, &[&str])]) -> Nodes {
        let node = |&(id, number, time, parents): &(&str, u64, i64, &[&str])| {
            let commit = Commit {
                id: id.into(),
                parents: parents.iter().map(|p| p.to_string()).collect(),
                time,
                ..Default::default()
            };
            (id.to_string(), Node { commit, number })
        };
        of.iter().map(node).collect()
    }

    fn ids(of: &[&str]) -> Vec<String> {
        of.iter().map(|s| s.to_string()).collect()
    }

    #[test]
    fn merged_in_revisions_are_walked_too() {
        // a - b - m (merges c) ; d on c.
        let nodes = known(&[
            ("a", 1, 10, &[]),
            ("b", 2, 40, &["a"]),
            ("c", 2, 20, &["a"]),
            ("m", 3, 50, &["b", "c"]),
            ("d", 3, 30, &["c"]),
        ]);
        let all = walk(&nodes, &ids(&["m", "d"]), &[], 100).unwrap();
        let order: Vec<String> = by_time(&nodes, all).into_iter().map(|c| c.id).collect();
        assert_eq!(order, ["m", "b", "d", "c", "a"]);
        let only = |tips: &[&str], hide: &[&str]| {
            let mut found = walk(&nodes, &ids(tips), &ids(hide), 100).unwrap();
            found.sort();
            found
        };
        assert_eq!(only(&["m"], &["d"]), ["b", "m"]);
        assert_eq!(only(&["d"], &["m"]), ["d"]);
        assert_eq!(only(&["a"], &["m"]), [""; 0]);
        assert_eq!(only(&["m"], &["m"]), [""; 0]);
        assert_eq!(walk(&nodes, &ids(&["m"]), &[], 2).unwrap().len(), 2);
    }

    #[test]
    fn what_isnt_known_is_asked_for() {
        let nodes = known(&[("m", 3, 50, &["b", "c"])]);
        let missing = walk(&nodes, &ids(&["m", "x"]), &[], 100).unwrap_err();
        assert_eq!(missing, ["x", "b", "c"]);
        // Not past the limit.
        assert_eq!(walk(&nodes, &ids(&["m"]), &[], 0).unwrap(), [""; 0]);
    }

    #[test]
    fn revisions_as_lore_lists_them() {
        let events = Events::parse(
            r#"{"tagName":"revisionHistory","data":{"repository":"01"}}
{"tagName":"revisionHistoryEntry","data":{"revision":"e05a","revisionNumber":9,"parent":["63e0","0fc1"]}}
{"tagName":"metadata","data":{"key":"timestamp","value":{"tagName":"numeric","data":1798466961527}}}
{"tagName":"metadata","data":{"key":"message","value":{"tagName":"string","data":"Merged\n\nBody"}}}
{"tagName":"metadata","data":{"key":"created-by","value":{"tagName":"string","data":"b@example.test"}}}
{"tagName":"revisionHistoryEntry","data":{"revision":"b232","revisionNumber":1,"parent":["0000","0000"]}}"#,
        );
        let read = nodes(&events, "revisionHistoryEntry");
        assert_eq!(read.len(), 2);
        let merge = &read[0].commit;
        assert_eq!(merge.parents, ["63e0", "0fc1"]);
        assert_eq!(
            (merge.summary.as_str(), merge.time),
            ("Merged", 1_798_466_961)
        );
        assert_eq!(merge.email, "b@example.test");
        assert!(read[1].commit.parents.is_empty());
        assert_eq!(read[1].number, 1);
    }

    #[test]
    fn in_order_whatever_finishes_first() {
        let items: Vec<usize> = (0..37).collect();
        assert_eq!(
            at_once(&items, |i| i * 2),
            items.iter().map(|i| i * 2).collect::<Vec<_>>()
        );
    }
}
