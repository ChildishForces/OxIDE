//! The Branches popup's rows (D-318), as OpenIDEA's `buildBranchRows`:
//! what's shown for the branches and the query, in order, with the
//! matched characters; which row to select; and what's remembered
//! (favorites, recent branches, the popup's options and expansion).

use std::collections::{BTreeMap, HashSet};
use std::ops::Range;

use oxide_vcs::Branches;
use oxide_vcs::Operation;
use serde_json::{Value, json};

/// Recent branches shown at most (OpenIDEA's `MAX_RECENT`), and kept.
pub const MAX_RECENT: usize = 5;
pub const KEEP_RECENT: usize = 20;

/// What an action row does.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Act {
    ResolveConflicts,
    Continue(Operation),
    SkipCommit,
    Abort(Operation),
    UpdateProject,
    Commit,
    Push,
    IncomingOutgoing,
    NewBranch,
    CheckoutRevision,
}

/// The tree's groups.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Group {
    Recent,
    Local,
    Remote,
    Tags,
}

impl Group {
    pub fn title(self) -> &'static str {
        match self {
            Group::Recent => "Recent",
            Group::Local => "Local",
            Group::Remote => "Remote",
            Group::Tags => "Tags",
        }
    }

    fn key(self) -> &'static str {
        match self {
            Group::Recent => "recent",
            Group::Local => "local",
            Group::Remote => "remote",
            Group::Tags => "tags",
        }
    }
}

/// A row's icon in the action column.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ActIcon {
    Star,
    Diff,
    Trash,
    Warning,
    More,
    Pull,
    Commit,
    Push,
    History,
    Plus,
    Branch,
}

#[derive(Clone, Debug, PartialEq)]
pub enum RowKind {
    Action {
        act: Act,
        label: &'static str,
        icon: ActIcon,
        keys: &'static str,
    },
    /// A 9 px line between sections.
    Separator,
    Group {
        group: Group,
        expanded: bool,
    },
    Folder {
        key: String,
        label: String,
        depth: u16,
        expanded: bool,
    },
    Branch {
        /// The whole name (`origin/feat/x`).
        name: String,
        /// What shows (the part after its folders).
        label: String,
        depth: u16,
        remote: bool,
        current: bool,
        favorite: bool,
        ahead: u32,
        behind: u32,
        upstream: Option<String>,
        /// Which group it's in (Recent rows are local branches too).
        group: Group,
    },
    Tag {
        name: String,
    },
}

/// A row: what it is, and the label's matched bytes.
#[derive(Clone, Debug, PartialEq)]
pub struct Row {
    pub kind: RowKind,
    pub matched: Vec<Range<usize>>,
}

impl Row {
    fn new(kind: RowKind) -> Self {
        Self {
            kind,
            matched: Vec::new(),
        }
    }

    /// Rows that can be selected: all but separators.
    pub fn selectable(&self) -> bool {
        !matches!(self.kind, RowKind::Separator)
    }

    /// The text drawn for it.
    pub fn label(&self) -> &str {
        match &self.kind {
            RowKind::Action { label, .. } => label,
            RowKind::Separator => "",
            RowKind::Group { group, .. } => group.title(),
            RowKind::Folder { label, .. } | RowKind::Branch { label, .. } => label,
            RowKind::Tag { name } => name,
        }
    }

    pub fn depth(&self) -> u16 {
        match &self.kind {
            RowKind::Folder { depth, .. } | RowKind::Branch { depth, .. } => *depth,
            RowKind::Tag { .. } => 1,
            _ => 0,
        }
    }
}

/// The popup's options (its ⚙ menu), and what's remembered per project.
#[derive(Clone, Debug, PartialEq)]
pub struct Memory {
    pub group_by_prefix: bool,
    pub show_recent: bool,
    pub show_tags: bool,
    /// `None`: never edited, `main` and `master` (local and remote) are
    /// favorites.
    pub favorites: Option<Vec<String>>,
    /// Newest first.
    pub recent: Vec<String>,
    /// Groups and folders opened or closed by hand (`group:local`,
    /// `folder:local:feat/ui`).
    pub expanded: BTreeMap<String, bool>,
    /// The popup's size, once resized.
    pub size: Option<(f32, f32)>,
}

impl Default for Memory {
    fn default() -> Self {
        Self {
            group_by_prefix: true,
            show_recent: true,
            show_tags: true,
            favorites: None,
            recent: Vec::new(),
            expanded: BTreeMap::new(),
            size: None,
        }
    }
}

/// The default favorites: `main` and `master`, local or on any remote.
fn default_favorite(name: &str, remote: bool) -> bool {
    let tail = if remote {
        name.split_once('/').map_or(name, |(_, t)| t)
    } else {
        name
    };
    tail == "main" || tail == "master"
}

impl Memory {
    pub fn is_favorite(&self, name: &str, remote: bool) -> bool {
        match &self.favorites {
            Some(f) => f.iter().any(|x| x == name),
            None => default_favorite(name, remote),
        }
    }

    /// Star or unstar `name`. The first edit starts from the defaults the
    /// branches have.
    pub fn toggle_favorite(&mut self, name: &str, branches: &Branches) {
        let mut f = self.favorites.take().unwrap_or_else(|| {
            branches
                .refs
                .iter()
                .filter(|r| default_favorite(&r.name, r.remote))
                .map(|r| r.name.clone())
                .collect()
        });
        match f.iter().position(|x| x == name) {
            Some(i) => {
                f.remove(i);
            }
            None => f.push(name.to_string()),
        }
        self.favorites = Some(f);
    }

    /// `name` checked out (or left): first in the recent list.
    pub fn push_recent(&mut self, name: &str) {
        self.recent.retain(|r| r != name);
        self.recent.insert(0, name.to_string());
        self.recent.truncate(KEEP_RECENT);
    }

    pub fn to_json(&self) -> Value {
        json!({
            "group_by_prefix": self.group_by_prefix,
            "show_recent": self.show_recent,
            "show_tags": self.show_tags,
            "favorites": self.favorites,
            "recent": self.recent,
            "expanded": self.expanded,
            "size": self.size.map(|(w, h)| [w, h]),
        })
    }

    pub fn from_json(v: &Value) -> Self {
        let d = Self::default();
        let flag = |k: &str, or: bool| v[k].as_bool().unwrap_or(or);
        let strings = |x: &Value| -> Option<Vec<String>> {
            x.as_array().map(|a| {
                a.iter()
                    .filter_map(|s| s.as_str().map(str::to_string))
                    .collect()
            })
        };
        Self {
            group_by_prefix: flag("group_by_prefix", d.group_by_prefix),
            show_recent: flag("show_recent", d.show_recent),
            show_tags: flag("show_tags", d.show_tags),
            favorites: strings(&v["favorites"]),
            recent: strings(&v["recent"]).unwrap_or_default(),
            expanded: v["expanded"]
                .as_object()
                .map(|o| {
                    o.iter()
                        .filter_map(|(k, b)| Some((k.clone(), b.as_bool()?)))
                        .collect()
                })
                .unwrap_or_default(),
            size: v["size"]
                .as_array()
                .and_then(|a| Some((a.first()?.as_f64()? as f32, a.get(1)?.as_f64()? as f32))),
        }
    }
}

/// Is `i` (a char index of `chars`) the start of a word: the first char,
/// after a separator, or a lower-to-upper camel boundary?
fn word_start(chars: &[char], i: usize) -> bool {
    if i == 0 {
        return true;
    }
    let p = chars[i - 1];
    if p.is_whitespace() || matches!(p, '_' | '-' | '.' | '/' | '\\' | ':') {
        return true;
    }
    p.is_lowercase() && chars[i].is_uppercase()
}

/// Where `query` matches `text` (OpenIDEA's `wordMatch`), as byte ranges:
/// a substring (any case) first, else each query character at a word
/// start or right after the one before it.
pub fn word_match(text: &str, query: &str) -> Option<Vec<Range<usize>>> {
    if query.is_empty() {
        return Some(Vec::new());
    }
    let lower: Vec<char> = text.chars().flat_map(char::to_lowercase).collect();
    let chars: Vec<char> = text.chars().collect();
    let q: Vec<char> = query.chars().flat_map(char::to_lowercase).collect();
    let bytes: Vec<usize> = text
        .char_indices()
        .map(|(b, _)| b)
        .chain([text.len()])
        .collect();
    // Lowercasing that changes the length: match on the original then.
    let same = lower.len() == chars.len();
    let at = |i: usize| if same { lower[i] } else { chars[i] };
    let n = chars.len();
    // A substring.
    if q.len() <= n {
        for s in 0..=n - q.len() {
            if (0..q.len()).all(|k| at(s + k) == q[k]) {
                return Some(std::iter::once(bytes[s]..bytes[s + q.len()]).collect());
            }
        }
    }
    // Word starts, each continued as far as it goes.
    #[allow(clippy::too_many_arguments)]
    fn go(
        q: &[char],
        qi: usize,
        from: usize,
        prev: Option<usize>,
        n: usize,
        at: &dyn Fn(usize) -> char,
        starts: &dyn Fn(usize) -> bool,
        out: &mut Vec<usize>,
    ) -> bool {
        if qi == q.len() {
            return true;
        }
        for t in from..n {
            let continues = prev == Some(t.wrapping_sub(1)) && t > 0;
            if at(t) == q[qi] && (continues || starts(t)) {
                out.push(t);
                if go(q, qi + 1, t + 1, Some(t), n, at, starts, out) {
                    return true;
                }
                out.pop();
            }
        }
        false
    }
    let mut hits = Vec::new();
    let starts = |i: usize| word_start(&chars, i);
    if !go(&q, 0, 0, None, n, &at, &starts, &mut hits) {
        return None;
    }
    // Runs of characters as byte ranges.
    let mut out: Vec<Range<usize>> = Vec::new();
    for i in hits {
        match out.last_mut() {
            Some(r) if r.end == bytes[i] => r.end = bytes[i + 1],
            _ => out.push(bytes[i]..bytes[i + 1]),
        }
    }
    Some(out)
}

/// Ordered as JavaScript's `localeCompare` roughly does: case set aside,
/// then as is.
fn locale_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    a.to_lowercase()
        .cmp(&b.to_lowercase())
        .then_with(|| a.cmp(b))
}

/// What the popup is built from.
pub struct Input<'a> {
    pub branches: &'a Branches,
    pub memory: &'a Memory,
    pub query: &'a str,
    /// Files are in conflict.
    pub conflicts: bool,
}

/// Whether a group or folder is open: as the user left it, else
/// OpenIDEA's defaults.
fn expanded(m: &Memory, key: &str, default: bool) -> bool {
    m.expanded.get(key).copied().unwrap_or(default)
}

/// A branch to place: its whole name, what's split into folders, and
/// whether it's pinned (current or a favorite).
struct Item<'a> {
    name: &'a str,
    split: &'a str,
    pinned: bool,
    current: bool,
    favorite: bool,
    r: Option<&'a oxide_vcs::BranchRef>,
}

/// A branch to place and its matched bytes.
type Placed<'a, 'b> = (&'b Item<'a>, &'b Vec<Range<usize>>);

/// The first `/` worth a folder in `s`: neither first nor last.
fn folder_split(s: &str) -> Option<(&str, &str)> {
    let i = s.find('/')?;
    (i > 0 && i + 1 < s.len()).then(|| (&s[..i], &s[i + 1..]))
}

/// The rows of the popup.
pub fn rows(input: &Input) -> Vec<Row> {
    let (b, m, q) = (input.branches, input.memory, input.query.trim());
    let searching = !q.is_empty();
    let mut out: Vec<Row> = Vec::new();
    let action = |act, label: &'static str, icon, keys: &'static str| -> Option<Row> {
        let matched = word_match(label, q)?;
        Some(Row {
            kind: RowKind::Action {
                act,
                label,
                icon,
                keys,
            },
            matched,
        })
    };
    // An operation stopped part way, first.
    let mut ops: Vec<Row> = Vec::new();
    if input.conflicts {
        ops.extend(action(
            Act::ResolveConflicts,
            "Resolve Conflicts…",
            ActIcon::Warning,
            "",
        ));
    }
    match b.operation {
        Some(Operation::Rebase) => {
            ops.extend(action(
                Act::Continue(Operation::Rebase),
                "Continue Rebase",
                ActIcon::More,
                "",
            ));
            ops.extend(action(Act::SkipCommit, "Skip Commit", ActIcon::More, ""));
            ops.extend(action(
                Act::Abort(Operation::Rebase),
                "Abort Rebase",
                ActIcon::More,
                "",
            ));
        }
        Some(Operation::Merge) => {
            ops.extend(action(
                Act::Abort(Operation::Merge),
                "Abort Merge",
                ActIcon::More,
                "",
            ));
        }
        Some(Operation::CherryPick) => {
            ops.extend(action(
                Act::Continue(Operation::CherryPick),
                "Continue Cherry-Pick",
                ActIcon::More,
                "",
            ));
            ops.extend(action(
                Act::Abort(Operation::CherryPick),
                "Abort Cherry-Pick",
                ActIcon::More,
                "",
            ));
        }
        Some(Operation::Revert) => {
            ops.extend(action(
                Act::Continue(Operation::Revert),
                "Continue Revert",
                ActIcon::More,
                "",
            ));
            ops.extend(action(
                Act::Abort(Operation::Revert),
                "Abort Revert",
                ActIcon::More,
                "",
            ));
        }
        Some(Operation::Am) | None => {}
    }
    let sync: Vec<Row> = [
        action(Act::UpdateProject, "Update Project…", ActIcon::Pull, "⌘T"),
        action(Act::Commit, "Commit…", ActIcon::Commit, "⌘K"),
        action(Act::Push, "Push…", ActIcon::Push, "⇧⌘K"),
        action(
            Act::IncomingOutgoing,
            "Incoming and Outgoing Commits…",
            ActIcon::History,
            "",
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    let branch_acts: Vec<Row> = [
        action(Act::NewBranch, "New Branch…", ActIcon::Plus, "⌥⌘N"),
        action(
            Act::CheckoutRevision,
            "Checkout Tag or Revision…",
            ActIcon::Branch,
            "",
        ),
    ]
    .into_iter()
    .flatten()
    .collect();
    // Groups of actions, a separator between (none while searching).
    for g in [ops, sync, branch_acts] {
        if g.is_empty() {
            continue;
        }
        if !out.is_empty() && !searching {
            out.push(Row::new(RowKind::Separator));
        }
        out.extend(g);
    }
    let had_actions = !out.is_empty();
    // The tree.
    let current = b.current.as_deref();
    let fav = |name: &str, remote: bool| m.is_favorite(name, remote);
    let ordered = |remote: bool| -> Vec<&oxide_vcs::BranchRef> {
        let mut v: Vec<&oxide_vcs::BranchRef> =
            b.refs.iter().filter(|r| r.remote == remote).collect();
        v.sort_by(|a, c| {
            let rank = |r: &oxide_vcs::BranchRef| {
                if !r.remote && Some(r.name.as_str()) == current {
                    0
                } else if fav(&r.name, r.remote) {
                    1
                } else {
                    2
                }
            };
            rank(a)
                .cmp(&rank(c))
                .then_with(|| locale_cmp(&a.name, &c.name))
        });
        v
    };
    let local = ordered(false);
    let remote = ordered(true);
    let recent: Vec<&oxide_vcs::BranchRef> = if searching || !m.show_recent {
        Vec::new()
    } else {
        m.recent
            .iter()
            .filter(|n| Some(n.as_str()) != current)
            .filter_map(|n| local.iter().find(|r| r.name == **n).copied())
            .take(MAX_RECENT)
            .collect()
    };
    let mut tree: Vec<Row> = Vec::new();
    let recent_rows = !recent.is_empty();
    for group in [Group::Recent, Group::Local, Group::Remote, Group::Tags] {
        let items: Vec<Item> = match group {
            Group::Recent => recent
                .iter()
                .map(|r| Item {
                    name: &r.name,
                    split: &r.name,
                    pinned: false,
                    current: false,
                    favorite: fav(&r.name, false),
                    r: Some(r),
                })
                .collect(),
            Group::Local | Group::Remote => (if group == Group::Local {
                &local
            } else {
                &remote
            })
            .iter()
            .map(|r| {
                let is_current = !r.remote && Some(r.name.as_str()) == current;
                let f = fav(&r.name, r.remote);
                Item {
                    name: &r.name,
                    split: &r.name,
                    pinned: is_current || f,
                    current: is_current,
                    favorite: f,
                    r: Some(r),
                }
            })
            .collect(),
            Group::Tags => {
                if !m.show_tags {
                    Vec::new()
                } else {
                    let mut t: Vec<&String> = b.tags.iter().collect();
                    t.sort_by(|a, c| natural_cmp(c, a));
                    t.into_iter()
                        .map(|t| Item {
                            name: t,
                            split: t,
                            pinned: false,
                            current: false,
                            favorite: false,
                            r: None,
                        })
                        .collect()
                }
            }
        };
        // Only what matches, while searching.
        let items: Vec<(Item, Vec<Range<usize>>)> = items
            .into_iter()
            .filter_map(|i| word_match(i.name, q).map(|h| (i, h)))
            .collect();
        if items.is_empty() {
            continue;
        }
        let default = match group {
            Group::Recent => true,
            Group::Local => !recent_rows,
            Group::Remote | Group::Tags => false,
        };
        let open = searching || expanded(m, &format!("group:{}", group.key()), default);
        tree.push(Row::new(RowKind::Group {
            group,
            expanded: open,
        }));
        if !open {
            continue;
        }
        if group == Group::Tags {
            for (i, h) in items {
                tree.push(Row {
                    kind: RowKind::Tag {
                        name: i.name.to_string(),
                    },
                    matched: h,
                });
            }
            continue;
        }
        let refs: Vec<(&Item, &Vec<Range<usize>>)> = items.iter().map(|(i, h)| (i, h)).collect();
        place(&mut tree, m, group, &refs, 1, "", 0, searching);
    }
    if had_actions && !tree.is_empty() {
        out.push(Row::new(RowKind::Separator));
    }
    out.extend(tree);
    out
}

/// Numbers compared as numbers (`v10` after `v9`), the rest as text.
fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let chunks = |s: &str| -> Vec<(bool, String)> {
        let mut out: Vec<(bool, String)> = Vec::new();
        for c in s.chars() {
            let d = c.is_ascii_digit();
            match out.last_mut() {
                Some((kd, t)) if *kd == d => t.push(c),
                _ => out.push((d, c.to_string())),
            }
        }
        out
    };
    let (x, y) = (chunks(a), chunks(b));
    for (p, q) in x.iter().zip(&y) {
        let o = match (p.0, q.0) {
            (true, true) => {
                let (m, n) = (p.1.trim_start_matches('0'), q.1.trim_start_matches('0'));
                m.len().cmp(&n.len()).then_with(|| m.cmp(n))
            }
            _ => locale_cmp(&p.1, &q.1),
        };
        if o != std::cmp::Ordering::Equal {
            return o;
        }
    }
    x.len().cmp(&y.len())
}

/// Place `items` (each with the rest of its name to split, from byte
/// `skip` on) at `depth` under `prefix`: pinned leaves, then folders
/// (sorted), then the other leaves.
#[allow(clippy::too_many_arguments)]
fn place(
    out: &mut Vec<Row>,
    m: &Memory,
    group: Group,
    items: &[(&Item, &Vec<Range<usize>>)],
    depth: u16,
    prefix: &str,
    skip: usize,
    searching: bool,
) {
    let mut leaves_pinned = Vec::new();
    let mut leaves = Vec::new();
    let mut folders: BTreeMap<String, Vec<Placed>> = BTreeMap::new();
    let mut folder_order: Vec<String> = Vec::new();
    for &(i, h) in items {
        let rest = &i.split[skip..];
        match folder_split(rest).filter(|_| m.group_by_prefix) {
            Some((head, _)) => {
                if !folders.contains_key(head) {
                    folder_order.push(head.to_string());
                }
                folders.entry(head.to_string()).or_default().push((i, h));
            }
            None if i.pinned => leaves_pinned.push((i, h)),
            None => leaves.push((i, h)),
        }
    }
    let leaf = |out: &mut Vec<Row>, i: &Item, h: &Vec<Range<usize>>| {
        let r = i.r;
        let label = &i.split[skip..];
        // The matched bytes, moved onto what shows (those in folders
        // aren't lit).
        let matched = h
            .iter()
            .filter(|x| x.end > skip)
            .map(|x| x.start.max(skip) - skip..x.end - skip)
            .collect();
        out.push(Row {
            kind: RowKind::Branch {
                name: i.name.to_string(),
                label: label.to_string(),
                depth,
                remote: r.is_some_and(|r| r.remote),
                current: i.current,
                favorite: i.favorite,
                ahead: r.map_or(0, |r| r.ahead),
                behind: r.map_or(0, |r| r.behind),
                upstream: r.and_then(|r| r.upstream.clone()),
                group,
            },
            matched,
        });
    };
    for (i, h) in leaves_pinned {
        leaf(out, i, h);
    }
    folder_order.sort_by(|a, b| locale_cmp(a, b));
    for name in folder_order {
        let path = if prefix.is_empty() {
            name.clone()
        } else {
            format!("{prefix}/{name}")
        };
        let key = format!("folder:{}:{path}", group.key());
        let kids = &folders[&name];
        let holds_current = kids.iter().any(|(i, _)| i.current);
        let default =
            group == Group::Recent || (group == Group::Remote && depth == 1) || holds_current;
        let open = searching || expanded(m, &key, default);
        out.push(Row::new(RowKind::Folder {
            key,
            label: name.clone(),
            depth,
            expanded: open,
        }));
        if open {
            place(
                out,
                m,
                group,
                kids,
                depth + 1,
                &path,
                skip + name.len() + 1,
                searching,
            );
        }
    }
    for (i, h) in leaves {
        leaf(out, i, h);
    }
}

/// The row to select for `query` (OpenIDEA's `preferredBranchRow`): the
/// best match in the most important kind of row that has one (actions,
/// then recent, local, remote branches, then tags); with no query, the
/// first row that can be.
pub fn preferred(rows: &[Row], query: &str) -> Option<usize> {
    let q = query.trim();
    let first = rows.iter().position(Row::selectable);
    if q.is_empty() {
        return first;
    }
    let rank = |r: &Row| match &r.kind {
        RowKind::Action { .. } => Some(0),
        RowKind::Branch { group, .. } => Some(match group {
            Group::Recent => 1,
            Group::Local => 2,
            _ => 3,
        }),
        RowKind::Tag { .. } => Some(4),
        _ => None,
    };
    let full = |r: &Row| -> String {
        match &r.kind {
            RowKind::Branch { name, .. } => name.clone(),
            _ => r.label().to_string(),
        }
    };
    let mut best: Option<(i32, f32, usize)> = None;
    for (i, r) in rows.iter().enumerate() {
        let Some(k) = rank(r) else { continue };
        let name = full(r);
        let Some(hits) = word_match(&name, q) else {
            continue;
        };
        let start = hits.first().map_or(0, |h| h.start);
        let end = hits.last().map_or(0, |h| h.end);
        let last_seg = name.rfind('/').map_or(0, |i| i + 1);
        let chars: Vec<char> = name.chars().collect();
        let ci = name[..start].chars().count();
        let mut degree = 0.0f32;
        if start == last_seg {
            degree += 4.0;
        }
        if word_start(&chars, ci) {
            degree += 2.0;
        }
        if end == name.len() {
            degree += 1.0;
        }
        degree -= (start as f32 - last_seg as f32).abs() / (name.len() as f32 + 1.0);
        let better = match best {
            None => true,
            Some((bk, bd, _)) => k < bk || (k == bk && degree > bd),
        };
        if better {
            best = Some((k, degree, i));
        }
    }
    best.map(|b| b.2).or(first)
}

/// The keys of every group and folder open in `rows` (to keep them so).
pub fn toggle_key(row: &Row) -> Option<(String, bool)> {
    match &row.kind {
        RowKind::Group { group, expanded } => Some((format!("group:{}", group.key()), *expanded)),
        RowKind::Folder { key, expanded, .. } => Some((key.clone(), *expanded)),
        _ => None,
    }
}

/// The folders of local branches (`feat/`, `feat/ui/`), shallowest first,
/// then by name: a new branch's name suggestions.
pub fn prefixes(b: &Branches) -> Vec<String> {
    let mut set: HashSet<String> = HashSet::new();
    for r in b.refs.iter().filter(|r| !r.remote) {
        let mut at = 0;
        while let Some(i) = r.name[at..].find('/') {
            set.insert(r.name[..at + i + 1].to_string());
            at += i + 1;
        }
    }
    let mut v: Vec<String> = set.into_iter().collect();
    v.sort_by(|a, b| {
        a.matches('/')
            .count()
            .cmp(&b.matches('/').count())
            .then_with(|| locale_cmp(a, b))
    });
    v
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_vcs::BranchRef;

    fn local(name: &str) -> BranchRef {
        BranchRef {
            name: name.into(),
            commit: "c".into(),
            ..Default::default()
        }
    }

    fn remote(name: &str) -> BranchRef {
        BranchRef {
            remote: true,
            ..local(name)
        }
    }

    fn branches() -> Branches {
        Branches {
            current: Some("feat/ui/menu".into()),
            refs: vec![
                local("main"),
                local("feat/login"),
                local("feat/ui/menu"),
                local("zeta"),
                local("alpha"),
                remote("origin/main"),
                remote("origin/feat/login"),
            ],
            tags: vec!["v1.9".into(), "v1.10".into(), "v1.2".into()],
            ..Default::default()
        }
    }

    /// Each row as text, indented by depth, for comparing.
    fn shape(rows: &[Row]) -> Vec<String> {
        rows.iter()
            .map(|r| {
                let pad = "  ".repeat(r.depth() as usize);
                match &r.kind {
                    RowKind::Separator => "---".into(),
                    RowKind::Group { expanded, .. } => {
                        format!("{}{}", if *expanded { "v " } else { "> " }, r.label())
                    }
                    RowKind::Folder { expanded, .. } => {
                        format!("{pad}{}{}/", if *expanded { "v " } else { "> " }, r.label())
                    }
                    RowKind::Branch {
                        current, favorite, ..
                    } => format!(
                        "{pad}{}{}{}",
                        r.label(),
                        if *current { " (current)" } else { "" },
                        if *favorite { " *" } else { "" }
                    ),
                    _ => format!("{pad}{}", r.label()),
                }
            })
            .collect()
    }

    #[test]
    fn rows_in_openideas_order() {
        let b = branches();
        let m = Memory::default();
        let rows = rows(&Input {
            branches: &b,
            memory: &m,
            query: "",
            conflicts: false,
        });
        assert_eq!(
            shape(&rows),
            [
                "Update Project…",
                "Commit…",
                "Push…",
                "Incoming and Outgoing Commits…",
                "---",
                "New Branch…",
                "Checkout Tag or Revision…",
                "---",
                // No recent branches: Local open.
                "v Local",
                // Pinned first (main, a default favorite), then folders,
                // then the rest; the folder holding the current branch
                // open, the others closed.
                "  main *",
                "  v feat/",
                "    v ui/",
                "      menu (current)",
                "    login",
                "  alpha",
                "  zeta",
                "> Remote",
                "> Tags",
            ]
        );
        // `feat/ui` holds the current branch: open by default.
        let m = Memory::default();
        let mut open = m.clone();
        open.expanded.insert("folder:local:feat/ui".into(), true);
        open.expanded.insert("group:remote".into(), true);
        open.expanded.insert("group:tags".into(), true);
        let rows2 = rows_of(&b, &open, "");
        let s = shape(&rows2);
        assert!(s.contains(&"      menu (current)".to_string()), "{s:?}");
        // Remote: `origin` open (a remote), main pinned in it.
        let at = s.iter().position(|x| x == "v Remote").unwrap();
        assert_eq!(
            &s[at + 1..at + 6],
            [
                "  v origin/",
                "    main *",
                "    > feat/",
                "v Tags",
                "  v1.10"
            ]
        );
        assert_eq!(s.last().unwrap(), "  v1.2", "tags newest first");
    }

    fn rows_of(b: &Branches, m: &Memory, q: &str) -> Vec<Row> {
        rows(&Input {
            branches: b,
            memory: m,
            query: q,
            conflicts: false,
        })
    }

    #[test]
    fn recent_branches_and_an_operation() {
        let mut b = branches();
        let mut m = Memory::default();
        m.push_recent("zeta");
        m.push_recent("gone");
        m.push_recent("feat/ui/menu");
        b.operation = Some(Operation::Rebase);
        let rows = rows(&Input {
            branches: &b,
            memory: &m,
            query: "",
            conflicts: true,
        });
        let s = shape(&rows);
        assert_eq!(
            &s[..5],
            [
                "Resolve Conflicts…",
                "Continue Rebase",
                "Skip Commit",
                "Abort Rebase",
                "---"
            ]
        );
        // Recent: what still exists and isn't current; Local closed then.
        let at = s.iter().position(|x| x == "v Recent").unwrap();
        assert_eq!(&s[at + 1..at + 3], ["  zeta", "> Local"]);
    }

    #[test]
    fn searching_filters_opens_and_lights_matches() {
        let b = branches();
        let m = Memory::default();
        let rows = rows_of(&b, &m, "login");
        let s = shape(&rows);
        assert_eq!(
            s,
            [
                "v Local",
                "  v feat/",
                "    login",
                "v Remote",
                "  v origin/",
                "    v feat/",
                "      login"
            ]
        );
        // The match moved onto the label shown.
        assert_eq!(rows[2].matched.first(), Some(&(0..5)));
        // Actions too, without separators; an action wins the selection.
        let rows = rows_of(&b, &m, "push");
        assert_eq!(shape(&rows), ["Push…"]);
        let rows = rows_of(&b, &m, "ne");
        assert_eq!(preferred(&rows, "ne"), Some(0));
        assert_eq!(rows[0].label(), "New Branch…");
        // A branch: the local one before the remote one.
        let rows = rows_of(&b, &m, "fl");
        let at = preferred(&rows, "fl").unwrap();
        assert!(matches!(&rows[at].kind, RowKind::Branch { name, .. } if name == "feat/login"));
    }

    #[test]
    fn words_match_at_their_starts() {
        assert_eq!(
            word_match("feat/login", "LOG").unwrap().first(),
            Some(&(5..8))
        );
        assert_eq!(word_match("feat/login", "fl"), Some(vec![0..1, 5..6]));
        assert_eq!(
            word_match("fixLeakyPipe", "flp"),
            Some(vec![0..1, 3..4, 8..9])
        );
        assert_eq!(word_match("feat/login", "ft"), None, "t isn't a word start");
        assert_eq!(word_match("main", ""), Some(vec![]));
    }

    #[test]
    fn favorites_and_memory_round_trip() {
        let b = branches();
        let mut m = Memory::default();
        assert!(m.is_favorite("main", false) && m.is_favorite("origin/main", true));
        m.toggle_favorite("zeta", &b);
        assert_eq!(
            m.favorites.as_deref(),
            Some(&["main".to_string(), "origin/main".into(), "zeta".into()][..])
        );
        m.toggle_favorite("main", &b);
        assert!(!m.is_favorite("main", false));
        m.expanded.insert("group:remote".into(), true);
        m.size = Some((400.0, 300.0));
        for i in 0..25 {
            m.push_recent(&format!("b{i}"));
        }
        assert_eq!(m.recent.len(), KEEP_RECENT);
        assert_eq!(Memory::from_json(&m.to_json()), m);
        assert_eq!(Memory::from_json(&Value::Null), Memory::default());
        assert_eq!(prefixes(&b), ["feat/", "feat/ui/"]);
    }
}

/// What a branch's or tag's submenu item does (D-318).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Op {
    /// A local or remote branch, or a tag (`remote` false then).
    Checkout {
        name: String,
        remote: bool,
        tag: bool,
    },
    NewBranchFrom(String),
    CheckoutAndRebase {
        name: String,
        remote: bool,
    },
    Compare(String),
    DiffWorkingTree(String),
    ShowHistory(String),
    /// Rebase the current branch onto it.
    RebaseOnto(String),
    /// Merge it into the current branch.
    Merge(String),
    /// Pull it into the current branch, rebasing or merging.
    Pull {
        name: String,
        rebase: bool,
    },
    /// The current branch: Update Project; another: fast-forward it.
    Update {
        name: String,
        current: bool,
    },
    Push(String),
    Rename(String),
    Favorite {
        name: String,
    },
    Delete {
        name: String,
        remote: bool,
    },
    PushTag {
        tag: String,
        remote: String,
    },
    DeleteTag(String),
    /// S19, IntelliJ's: check a local branch out and update it from its
    /// upstream; a worktree for it; its name on the clipboard.
    CheckoutAndUpdate(String),
    NewWorktree(String),
    CopyName(String),
}

/// A submenu row: its title, icon, whether it can be chosen, whether it's
/// destructive, and what it does; or a separator.
#[derive(Clone, Debug, PartialEq)]
pub enum MenuItem {
    Item {
        title: String,
        icon: Option<ActIcon>,
        enabled: bool,
        danger: bool,
        op: Op,
    },
    Separator,
}

fn item(title: impl Into<String>, icon: Option<ActIcon>, op: Op) -> MenuItem {
    MenuItem::Item {
        title: title.into(),
        icon,
        enabled: true,
        danger: false,
        op,
    }
}

/// The remotes the branches show (`origin`, from `origin/main`).
pub fn remotes(b: &Branches) -> Vec<String> {
    let mut r: Vec<String> = b
        .refs
        .iter()
        .filter(|r| r.remote)
        .filter_map(|r| r.name.split_once('/').map(|(a, _)| a.to_string()))
        .collect();
    r.sort();
    r.dedup();
    r
}

/// What a repository's system can do with its branches and tags.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Offers {
    /// What only Git does.
    pub git: bool,
    pub renames: bool,
    pub tags: bool,
    /// Its changes can be made patches.
    pub patches: bool,
    /// It records what's done, to take it back.
    pub operations: bool,
}

impl Offers {
    pub const ALL: Offers = Offers {
        git: true,
        renames: true,
        tags: true,
        patches: true,
        operations: false,
    };
}

impl Default for Offers {
    fn default() -> Self {
        Self::ALL
    }
}

/// [`menu`], without what the system can't do.
pub fn menu_for(can: Offers, row: &RowKind, b: &Branches, memory: &Memory) -> Vec<MenuItem> {
    let hidden = |item: &MenuItem| match item {
        MenuItem::Item {
            op: Op::Rename(_), ..
        } => !can.renames,
        MenuItem::Item {
            op: Op::DeleteTag(_),
            ..
        } => !can.tags,
        MenuItem::Item { op, .. } if !can.git => matches!(
            op,
            Op::CheckoutAndRebase { .. }
                | Op::RebaseOnto(_)
                | Op::Merge(_)
                | Op::Pull { .. }
                | Op::PushTag { .. }
                | Op::NewWorktree(_)
        ),
        _ => false,
    };
    let separator = |item: &MenuItem| *item == MenuItem::Separator;
    let items = menu(row, b, memory);
    crate::vcs_features::kept(items, separator, |i| !hidden(i))
}

/// A branch row's or tag row's submenu (OpenIDEA's `branchMenu` and
/// `tagMenu`), in order; doubled and end separators left out.
pub fn menu(row: &RowKind, b: &Branches, memory: &Memory) -> Vec<MenuItem> {
    let cur = b.current.as_deref();
    let shown_cur = cur.unwrap_or("HEAD");
    let mut out = Vec::new();
    let fav_item = |name: &str, remote: bool| {
        let title = if memory.is_favorite(name, remote) {
            "Remove from Favorites"
        } else {
            "Add to Favorites"
        };
        item(
            title,
            Some(ActIcon::Star),
            Op::Favorite {
                name: name.to_string(),
            },
        )
    };
    match row {
        RowKind::Branch {
            name,
            remote,
            current: true,
            ..
        } => {
            let _ = remote;
            out.push(item(
                format!("New Branch from '{name}'…"),
                Some(ActIcon::Branch),
                Op::NewBranchFrom(name.clone()),
            ));
            out.push(MenuItem::Separator);
            out.push(item(
                "Update",
                Some(ActIcon::Pull),
                Op::Update {
                    name: name.clone(),
                    current: true,
                },
            ));
            out.push(item("Push…", Some(ActIcon::Push), Op::Push(name.clone())));
            out.push(MenuItem::Separator);
            out.push(item("Rename…", None, Op::Rename(name.clone())));
            out.push(fav_item(name, false));
            out.push(item(
                "Show History",
                Some(ActIcon::History),
                Op::ShowHistory(name.clone()),
            ));
            out.push(item("Copy Branch Name", None, Op::CopyName(name.clone())));
        }
        RowKind::Branch {
            name,
            remote,
            upstream,
            ..
        } => {
            let remote = *remote;
            out.push(item(
                "Checkout",
                None,
                Op::Checkout {
                    name: name.clone(),
                    remote,
                    tag: false,
                },
            ));
            // A local branch that tracks one (S19).
            if !remote && upstream.is_some() {
                out.push(item(
                    "Checkout and Update",
                    None,
                    Op::CheckoutAndUpdate(name.clone()),
                ));
            }
            out.push(item(
                format!("New Branch from '{name}'…"),
                Some(ActIcon::Branch),
                Op::NewBranchFrom(name.clone()),
            ));
            if let Some(c) = cur {
                out.push(item(
                    format!("Checkout and Rebase onto '{c}'"),
                    None,
                    Op::CheckoutAndRebase {
                        name: name.clone(),
                        remote,
                    },
                ));
            }
            out.push(MenuItem::Separator);
            out.push(item(
                format!("Compare with '{shown_cur}'"),
                Some(ActIcon::Diff),
                Op::Compare(name.clone()),
            ));
            out.push(item(
                "Show Diff with Working Tree",
                None,
                Op::DiffWorkingTree(name.clone()),
            ));
            out.push(item(
                "Show History",
                Some(ActIcon::History),
                Op::ShowHistory(name.clone()),
            ));
            out.push(MenuItem::Separator);
            out.push(item(
                format!("Rebase '{shown_cur}' onto '{name}'"),
                None,
                Op::RebaseOnto(name.clone()),
            ));
            out.push(item(
                format!("Merge '{name}' into '{shown_cur}'"),
                None,
                Op::Merge(name.clone()),
            ));
            if remote {
                out.push(item(
                    format!("Pull into '{shown_cur}' Using Rebase"),
                    None,
                    Op::Pull {
                        name: name.clone(),
                        rebase: true,
                    },
                ));
                out.push(item(
                    format!("Pull into '{shown_cur}' Using Merge"),
                    None,
                    Op::Pull {
                        name: name.clone(),
                        rebase: false,
                    },
                ));
            } else {
                out.push(MenuItem::Separator);
                out.push(MenuItem::Item {
                    title: "Update".into(),
                    icon: Some(ActIcon::Pull),
                    enabled: upstream.is_some(),
                    danger: false,
                    op: Op::Update {
                        name: name.clone(),
                        current: false,
                    },
                });
                out.push(item("Push…", Some(ActIcon::Push), Op::Push(name.clone())));
                out.push(MenuItem::Separator);
                out.push(item("Rename…", None, Op::Rename(name.clone())));
            }
            if remote {
                out.push(MenuItem::Separator);
            }
            out.push(fav_item(name, remote));
            out.push(item("New Worktree…", None, Op::NewWorktree(name.clone())));
            out.push(item("Copy Branch Name", None, Op::CopyName(name.clone())));
            out.push(MenuItem::Item {
                title: "Delete".into(),
                icon: Some(ActIcon::Trash),
                enabled: true,
                danger: true,
                op: Op::Delete {
                    name: name.clone(),
                    remote,
                },
            });
        }
        RowKind::Tag { name } => {
            out.push(item(
                "Checkout",
                None,
                Op::Checkout {
                    name: name.clone(),
                    remote: false,
                    tag: true,
                },
            ));
            out.push(item(
                format!("New Branch from '{name}'…"),
                Some(ActIcon::Branch),
                Op::NewBranchFrom(name.clone()),
            ));
            out.push(MenuItem::Separator);
            out.push(item(
                "Compare with Current",
                Some(ActIcon::Diff),
                Op::Compare(name.clone()),
            ));
            out.push(item(
                "Show Diff with Working Tree",
                None,
                Op::DiffWorkingTree(name.clone()),
            ));
            out.push(item(
                "Show History",
                Some(ActIcon::History),
                Op::ShowHistory(name.clone()),
            ));
            out.push(MenuItem::Separator);
            for r in remotes(b) {
                out.push(item(
                    format!("Push to {r}"),
                    Some(ActIcon::Push),
                    Op::PushTag {
                        tag: name.clone(),
                        remote: r,
                    },
                ));
            }
            out.push(MenuItem::Separator);
            out.push(MenuItem::Item {
                title: "Delete".into(),
                icon: Some(ActIcon::Trash),
                enabled: true,
                danger: true,
                op: Op::DeleteTag(name.clone()),
            });
        }
        _ => {}
    }
    // No leading, trailing or doubled separators.
    let mut clean: Vec<MenuItem> = Vec::new();
    for i in out {
        if i == MenuItem::Separator && clean.last().is_none_or(|l| *l == MenuItem::Separator) {
            continue;
        }
        clean.push(i);
    }
    if clean.last() == Some(&MenuItem::Separator) {
        clean.pop();
    }
    clean
}

#[cfg(test)]
mod menu_tests {
    use super::*;
    use oxide_vcs::BranchRef;

    fn titles(m: &[MenuItem]) -> Vec<String> {
        m.iter()
            .map(|i| match i {
                MenuItem::Separator => "---".into(),
                MenuItem::Item {
                    title,
                    enabled,
                    danger,
                    ..
                } => format!(
                    "{title}{}{}",
                    if *enabled { "" } else { " (disabled)" },
                    if *danger { " !" } else { "" }
                ),
            })
            .collect()
    }

    fn branch(name: &str, remote: bool, current: bool, upstream: Option<&str>) -> RowKind {
        RowKind::Branch {
            name: name.into(),
            label: name.into(),
            depth: 1,
            remote,
            current,
            favorite: false,
            ahead: 0,
            behind: 0,
            upstream: upstream.map(str::to_string),
            group: Group::Local,
        }
    }

    /// OpenIDEA's submenus, item for item.
    /// Another system's branch: nothing only Git does, no separator left
    /// over.
    #[test]
    fn a_shared_submenu() {
        let row = branch("dev", false, false, Some("origin/dev"));
        let b = Branches {
            current: Some("main".into()),
            ..Default::default()
        };
        let m = Memory::default();
        let none = Offers {
            git: false,
            renames: false,
            tags: false,
            patches: false,
            operations: false,
        };
        let renames = Offers {
            renames: true,
            ..none
        };
        let more = titles(&menu_for(renames, &row, &b, &m));
        assert!(more.contains(&"Rename…".to_string()), "{more:?}");
        assert_eq!(menu_for(Offers::ALL, &row, &b, &m), menu(&row, &b, &m));
        assert_eq!(
            titles(&menu_for(none, &row, &b, &m)),
            [
                "Checkout",
                "Checkout and Update",
                "New Branch from 'dev'…",
                "---",
                "Compare with 'main'",
                "Show Diff with Working Tree",
                "Show History",
                "---",
                "Update",
                "Push…",
                "---",
                "Add to Favorites",
                "Copy Branch Name",
                "Delete !",
            ]
        );
    }

    #[test]
    fn submenus_in_openideas_order() {
        let b = Branches {
            current: Some("main".into()),
            refs: vec![BranchRef {
                name: "origin/x".into(),
                remote: true,
                ..Default::default()
            }],
            ..Default::default()
        };
        let m = Memory::default();
        assert_eq!(
            titles(&menu(&branch("main", false, true, None), &b, &m)),
            [
                "New Branch from 'main'…",
                "---",
                "Update",
                "Push…",
                "---",
                "Rename…",
                "Remove from Favorites",
                "Show History",
                "Copy Branch Name"
            ]
        );
        assert_eq!(
            titles(&menu(&branch("dev", false, false, None), &b, &m)),
            [
                "Checkout",
                "New Branch from 'dev'…",
                "Checkout and Rebase onto 'main'",
                "---",
                "Compare with 'main'",
                "Show Diff with Working Tree",
                "Show History",
                "---",
                "Rebase 'main' onto 'dev'",
                "Merge 'dev' into 'main'",
                "---",
                "Update (disabled)",
                "Push…",
                "---",
                "Rename…",
                "Add to Favorites",
                "New Worktree…",
                "Copy Branch Name",
                "Delete !"
            ]
        );
        assert_eq!(
            titles(&menu(&branch("origin/x", true, false, None), &b, &m)),
            [
                "Checkout",
                "New Branch from 'origin/x'…",
                "Checkout and Rebase onto 'main'",
                "---",
                "Compare with 'main'",
                "Show Diff with Working Tree",
                "Show History",
                "---",
                "Rebase 'main' onto 'origin/x'",
                "Merge 'origin/x' into 'main'",
                "Pull into 'main' Using Rebase",
                "Pull into 'main' Using Merge",
                "---",
                "Add to Favorites",
                "New Worktree…",
                "Copy Branch Name",
                "Delete !"
            ]
        );
        assert_eq!(
            titles(&menu(&RowKind::Tag { name: "v1".into() }, &b, &m)),
            [
                "Checkout",
                "New Branch from 'v1'…",
                "---",
                "Compare with Current",
                "Show Diff with Working Tree",
                "Show History",
                "---",
                "Push to origin",
                "---",
                "Delete !"
            ]
        );
        // Detached: no Checkout and Rebase; "HEAD" in the titles.
        let mut d = b.clone();
        d.current = None;
        let t = titles(&menu(
            &branch("dev", false, false, Some("origin/dev")),
            &d,
            &m,
        ));
        assert_eq!(t[1], "Checkout and Update", "it tracks one (S19)");
        assert_eq!(t[3], "---");
        assert!(t.contains(&"Merge 'dev' into 'HEAD'".to_string()));
        assert!(
            t.contains(&"Update".to_string()),
            "enabled with an upstream"
        );
    }
}

/// What's wrong with `name` as a new branch's name (OpenIDEA's, after
/// `git check-ref-format --branch`), if anything; `existing` are the
/// local branches (an existing name is wrong unless it's overwritten).
pub fn name_error(name: &str, existing: &[String], overwrite: bool) -> Option<String> {
    if name.is_empty() {
        return Some("Branch name must not be empty".into());
    }
    if name
        .chars()
        .any(|c| c.is_whitespace() || c.is_control() || "~^:?*[\\".contains(c))
    {
        return Some("Branch name contains invalid characters".into());
    }
    let bad = name.starts_with('-')
        || name.starts_with('/')
        || name.ends_with('/')
        || name.ends_with('.')
        || name.ends_with(".lock")
        || name.contains("..")
        || name.contains("//")
        || name.contains("@{")
        || name == "@";
    if bad {
        return Some("Invalid branch name".into());
    }
    if !overwrite && existing.iter().any(|e| e == name) {
        return Some(format!("Branch '{name}' already exists"));
    }
    None
}

/// `name` as it's typed, cleaned (IntelliJ's `cleanUpBranchNameOnTyping`):
/// runs of spaces and control characters become `-`; a leading `.`, `-`
/// or `/`, the characters git refuses, `@{`, doubled `/` and `.`, and a
/// `.` before `/` go; until nothing changes.
pub fn clean_name(name: &str) -> String {
    let mut s = name.to_string();
    loop {
        let mut out = String::with_capacity(s.len());
        let mut run = false;
        for c in s.chars() {
            if c == ' ' || c.is_control() {
                if !run {
                    out.push('-');
                }
                run = true;
                continue;
            }
            run = false;
            if "~:^?*\"[\\".contains(c) {
                continue;
            }
            out.push(c);
        }
        let mut t = out;
        for (a, b) in [
            ("@{", ""),
            ("//", "/"),
            ("..", "."),
            ("./", "/"),
            ("/.", "/"),
        ] {
            t = t.replace(a, b);
        }
        let t = t.trim_start_matches(['.', '-', '/']).to_string();
        if t == s {
            return t;
        }
        s = t;
    }
}

#[cfg(test)]
mod name_tests {
    use super::*;

    #[test]
    fn names_are_checked_and_cleaned_as_typed() {
        let existing = vec!["main".to_string()];
        assert_eq!(
            name_error("", &existing, false).as_deref(),
            Some("Branch name must not be empty")
        );
        assert_eq!(
            name_error("a b", &existing, false).as_deref(),
            Some("Branch name contains invalid characters")
        );
        for bad in ["-x", "x/", "x.lock", "a..b", "@"] {
            assert_eq!(
                name_error(bad, &existing, false).as_deref(),
                Some("Invalid branch name"),
                "{bad}"
            );
        }
        assert_eq!(
            name_error("main", &existing, false).as_deref(),
            Some("Branch 'main' already exists")
        );
        assert_eq!(name_error("main", &existing, true), None, "overwritten");
        assert_eq!(name_error("feat/x", &existing, false), None);
        assert_eq!(clean_name("my new  branch"), "my-new-branch");
        assert_eq!(clean_name("./-feat//x..y~z"), "feat/x.yz");
        assert_eq!(clean_name("feat/.x"), "feat/x");
    }
}
