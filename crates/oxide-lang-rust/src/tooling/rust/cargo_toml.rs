//! Cargo.toml as RustRover has it (D-720 to D-722):
//!
//! - **Completion:** crate names (crates.io's search), versions (the
//!   index, newest first, yanked last), a dependency's features (those of
//!   the version its requirement picks), local paths, and `[features]`'
//!   values (the package's features, `dep:` for optional dependencies, a
//!   dependency's `name/feature`).
//! - **Version hints:** beside each registry dependency, the version
//!   Cargo.lock locks, and the newest when it's newer.
//! - **Inspections** with their fixes: an unknown crate (change to one
//!   the search finds), a requirement no version meets or that doesn't
//!   parse (change to the newest), an outdated one (update), an unknown
//!   feature (change to the closest), cyclic features (remove the step
//!   closing the cycle), an unused dependency (remove it).
//! - **Go to Declaration:** a path dependency to its Cargo.toml, a
//!   registry one to its downloaded source's, a feature to where it's
//!   declared (here, or in the dependency's manifest).
//!
//! crates.io answers come through [`crates_io::Client`]; what isn't known
//! yet is left out and the file is looked at again when it comes.

use std::collections::{HashMap, HashSet};
use std::ops::Range;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use oxide_workbench::inspections::{
    Fix, FixAction, Found, InspectionContribution, InspectionDef, Level, LocalRequest,
};
use oxide_workbench::profile::{CompletionSource, DefinitionSource, SourceItem};

use super::crates_io::{Client, Crate, Lookup};
use super::manifest::{self, Entry, Manifest, Spot};
use super::semver::{Req, Version};

/// How long completion waits for crates.io.
const WAIT: Duration = Duration::from_secs(4);

pub const UNKNOWN_CRATE: &str = "cargo-unknown-crate";
pub const NO_VERSION: &str = "cargo-no-matching-version";
pub const OUTDATED: &str = "cargo-outdated-dependency";
pub const UNKNOWN_FEATURE: &str = "cargo-unknown-feature";
pub const CYCLIC: &str = "cargo-cyclic-features";
pub const UNUSED: &str = "cargo-unused-dependency";

fn catalogue() -> Vec<InspectionDef> {
    let def = |id: &str, title: &str, level: Level, description: &str| InspectionDef {
        description: description.into(),
        level,
        ..InspectionDef::new(id, title, &["Rust", "Cargo.toml"])
    };
    vec![
        def(
            UNKNOWN_CRATE,
            "Unknown crate",
            Level::Error,
            "A dependency crates.io has no crate of that name for.",
        ),
        def(
            NO_VERSION,
            "No matching version",
            Level::Error,
            "A dependency's version requirement that no published version meets, or that isn't a requirement Cargo reads.",
        ),
        def(
            OUTDATED,
            "Outdated dependency",
            Level::WeakWarning,
            "A dependency whose requirement doesn't allow its newest version.",
        ),
        def(
            UNKNOWN_FEATURE,
            "Unknown feature",
            Level::Error,
            "A feature the dependency (or this package) doesn't have.",
        ),
        def(
            CYCLIC,
            "Cyclic features",
            Level::Error,
            "Features that turn each other on in a cycle.",
        ),
        def(
            UNUSED,
            "Unused dependency",
            Level::WeakWarning,
            "A dependency no source of the package names (crates that only link a native library, `-sys`, and procedural macro crates aren't checked).",
        ),
    ]
}

/// What Cargo.toml's helpers need beside the text: crates.io, the lock
/// file's pins, and the package's sources (for unused dependencies).
pub struct Context {
    pub client: &'static Client,
    /// The Cargo.lock beside the manifest or above it.
    pub locked: Vec<(String, String)>,
    pub dir: PathBuf,
}

impl Context {
    fn for_manifest(path: &Path, client: &'static Client) -> Self {
        let dir = path.parent().unwrap_or(Path::new("")).to_path_buf();
        let locked = dir
            .ancestors()
            .map(|d| d.join("Cargo.lock"))
            .find(|p| p.is_file())
            .and_then(|p| std::fs::read_to_string(p).ok())
            .map(|t| manifest::locked(&t))
            .unwrap_or_default();
        Self {
            client,
            locked,
            dir,
        }
    }

    /// The version Cargo.lock pins for a dependency (of those its
    /// requirement allows, the newest).
    fn locked_for(&self, e: &Entry) -> Option<String> {
        let req = e.str("version").and_then(|(v, _)| Req::parse(v));
        self.locked
            .iter()
            .filter(|(n, _)| n == e.package())
            .filter_map(|(_, v)| Version::parse(v).map(|p| (p, v)))
            .filter(|(p, _)| req.as_ref().is_none_or(|r| r.matches(p)))
            .max_by(|a, b| a.0.cmp(&b.0))
            .map(|(_, v)| v.clone())
    }
}

// ── Hints ───────────────────────────────────────────────────────────────

/// The version hints (byte, label): locked, and the newest when newer.
pub fn hints(
    text: &str,
    cx: &Context,
    wake: Option<super::crates_io::Wake>,
) -> Vec<(usize, String)> {
    let m = manifest::parse(text);
    let mut out = Vec::new();
    for e in &m.dependencies {
        if !e.is_registry() || e.str("version").is_none() {
            continue;
        }
        let locked = cx.locked_for(e);
        let latest = match cx.client.crate_info(e.package(), wake.clone()) {
            Lookup::Ready(Some(c)) => c.latest().map(|p| p.num.clone()),
            _ => None,
        };
        let newer = |l: &str| match (&locked, Version::parse(l)) {
            (Some(k), Some(lv)) => Version::parse(k).is_some_and(|k| lv > k),
            (None, Some(_)) => true,
            _ => false,
        };
        let label = match (&locked, latest.as_deref()) {
            (Some(k), Some(l)) if newer(l) => format!("{k} (latest {l})"),
            (Some(k), _) => k.clone(),
            (None, Some(l)) => format!("latest {l}"),
            (None, None) => continue,
        };
        out.push((e.end, label));
    }
    out
}

// ── Completion ──────────────────────────────────────────────────────────

fn item(label: &str, insert: &str, replace: Range<usize>, rank: usize) -> SourceItem {
    SourceItem {
        label: label.into(),
        insert: insert.into(),
        replace,
        sort: format!("{rank:05}"),
        ..Default::default()
    }
}

/// Completion at byte `at`, or `None` where Cargo.toml has none to give.
pub fn complete(text: &str, at: usize, cx: &Context) -> Option<Vec<SourceItem>> {
    let m = manifest::parse(text);
    let spot = manifest::spot(&m, at)?;
    let typed = |r: &Range<usize>| text[r.start..at.min(r.end).max(r.start)].to_string();
    match spot {
        Spot::DependencyName { entry, span } => {
            let e = &m.dependencies[entry];
            let query = typed(&span);
            if query.is_empty() {
                return None;
            }
            let Lookup::Ready(found) = cx.client.search_wait(&query, WAIT) else {
                return Some(Vec::new());
            };
            // A new line gets the version too.
            let bare = e.fields.is_empty() && e.span.start == e.key_span.start;
            Some(
                found
                    .iter()
                    .enumerate()
                    .map(|(i, f)| {
                        let insert = if bare && !f.version.is_empty() {
                            format!("{} = \"{}\"", f.name, f.version)
                        } else {
                            f.name.clone()
                        };
                        SourceItem {
                            detail: f.version.clone(),
                            documentation: (!f.description.is_empty())
                                .then(|| f.description.clone()),
                            kind: Some(9),
                            ..item(&f.name, &insert, span.clone(), i)
                        }
                    })
                    .collect(),
            )
        }
        Spot::Version { entry, span } => {
            let e = &m.dependencies[entry];
            if !e.is_registry() {
                return Some(Vec::new());
            }
            let Lookup::Ready(Some(c)) = cx.client.crate_wait(e.package(), WAIT) else {
                return Some(Vec::new());
            };
            Some(
                c.newest_first()
                    .iter()
                    .take(100)
                    .enumerate()
                    .map(|(i, p)| SourceItem {
                        detail: if p.yanked {
                            "yanked".into()
                        } else {
                            String::new()
                        },
                        kind: Some(12),
                        preselect: i == 0,
                        ..item(&p.num, &p.num, span.clone(), i)
                    })
                    .collect(),
            )
        }
        Spot::DependencyFeature { entry, span } => {
            let e = &m.dependencies[entry];
            let have: Vec<&str> = e
                .array("features")
                .iter()
                .map(|(s, _)| s.as_str())
                .collect();
            let features = dependency_features(e, cx)?;
            Some(
                features
                    .iter()
                    .filter(|f| !have.contains(&f.as_str()) || typed(&span) == **f)
                    .enumerate()
                    .map(|(i, f)| SourceItem {
                        kind: Some(20),
                        ..item(f, f, span.clone(), i)
                    })
                    .collect(),
            )
        }
        Spot::Path { span, .. } => Some(path_items(&cx.dir, &typed(&span), span.start)),
        Spot::FeatureValue { feature, span } => {
            let own = &m.features[feature].key;
            let typed = typed(&span);
            if let Some((dep, _)) = typed.split_once('/') {
                let dep = dep.trim_end_matches('?');
                let e = m.dependencies.iter().find(|e| e.key == dep)?;
                let start = span.start + typed.find('/').unwrap_or(0) + 1;
                let features = dependency_features(e, cx).unwrap_or_default();
                return Some(
                    features
                        .iter()
                        .enumerate()
                        .map(|(i, f)| SourceItem {
                            kind: Some(20),
                            ..item(f, f, start..span.end, i)
                        })
                        .collect(),
                );
            }
            let mut names: Vec<(String, u32)> = m
                .features
                .iter()
                .filter(|f| f.key != *own)
                .map(|f| (f.key.clone(), 20))
                .collect();
            for e in m.dependencies.iter().filter(|e| e.bool("optional")) {
                names.push((format!("dep:{}", e.key), 9));
            }
            for e in m.dependencies.iter().filter(|e| !e.table.contains("dev")) {
                names.push((format!("{}/", e.key), 9));
            }
            Some(
                names
                    .into_iter()
                    .enumerate()
                    .map(|(i, (n, kind))| SourceItem {
                        kind: Some(kind),
                        ..item(&n, &n, span.clone(), i)
                    })
                    .collect(),
            )
        }
        Spot::FeatureName { .. } => None,
    }
}

/// A dependency's features: a path dependency's from its manifest, a
/// registry one's from the version its requirement picks (waiting for
/// crates.io).
fn dependency_features(e: &Entry, cx: &Context) -> Option<Vec<String>> {
    if let Some((p, _)) = e.str("path") {
        let text = std::fs::read_to_string(cx.dir.join(p).join("Cargo.toml")).ok()?;
        let m = manifest::parse(&text);
        let mut out: Vec<String> = m.features.iter().map(|f| f.key.clone()).collect();
        out.extend(
            m.dependencies
                .iter()
                .filter(|d| d.bool("optional"))
                .map(|d| d.key.clone()),
        );
        return Some(out);
    }
    if !e.is_registry() {
        return None;
    }
    let Lookup::Ready(Some(c)) = cx.client.crate_wait(e.package(), WAIT) else {
        return Some(Vec::new());
    };
    Some(
        picked(&c, e)
            .map(|p| p.features.clone())
            .unwrap_or_default(),
    )
}

/// The published version a dependency's requirement picks (the newest
/// when it has none or none fits).
fn picked<'a>(c: &'a Crate, e: &Entry) -> Option<&'a super::crates_io::Published> {
    e.str("version")
        .and_then(|(v, _)| c.matching(v))
        .or_else(|| c.latest())
}

/// Folders under the manifest's for a `path = "…"` being typed: those
/// with a Cargo.toml first.
fn path_items(dir: &Path, typed: &str, start: usize) -> Vec<SourceItem> {
    let (base, _) = typed.rsplit_once('/').unwrap_or(("", typed));
    let from = start + if base.is_empty() { 0 } else { base.len() + 1 };
    let folder = dir.join(if base.is_empty() { "." } else { base });
    let Ok(entries) = std::fs::read_dir(&folder) else {
        return Vec::new();
    };
    let mut names: Vec<(bool, String)> = entries
        .flatten()
        .filter(|e| e.path().is_dir())
        .filter_map(|e| {
            let n = e.file_name().to_string_lossy().into_owned();
            (!n.starts_with('.') && n != "target")
                .then(|| (e.path().join("Cargo.toml").is_file(), n))
        })
        .collect();
    if base.is_empty() || base.ends_with("..") {
        names.push((false, "..".into()));
    }
    names.sort_by(|a, b| b.0.cmp(&a.0).then(a.1.cmp(&b.1)));
    names
        .into_iter()
        .enumerate()
        .map(|(i, (krate, n))| SourceItem {
            detail: if krate { "crate".into() } else { String::new() },
            kind: Some(19),
            ..item(&n, &n, from..start + typed.len(), i)
        })
        .collect()
}

// ── Inspections ─────────────────────────────────────────────────────────

/// Damerau–Levenshtein distance (for the closest names).
fn distance(a: &str, b: &str) -> usize {
    let (a, b): (Vec<char>, Vec<char>) = (a.chars().collect(), b.chars().collect());
    let mut d = vec![vec![0usize; b.len() + 1]; a.len() + 1];
    for (i, row) in d.iter_mut().enumerate() {
        row[0] = i;
    }
    for (j, cell) in d[0].iter_mut().enumerate() {
        *cell = j;
    }
    for i in 1..=a.len() {
        for j in 1..=b.len() {
            let cost = usize::from(a[i - 1] != b[j - 1]);
            d[i][j] = (d[i - 1][j] + 1)
                .min(d[i][j - 1] + 1)
                .min(d[i - 1][j - 1] + cost);
            if i > 1 && j > 1 && a[i - 1] == b[j - 2] && a[i - 2] == b[j - 1] {
                d[i][j] = d[i][j].min(d[i - 2][j - 2] + 1);
            }
        }
    }
    d[a.len()][b.len()]
}

/// Up to three of `names` closest to `name` (within a third of its
/// length).
fn closest<'a>(name: &str, names: impl Iterator<Item = &'a str>) -> Vec<&'a str> {
    let most = (name.chars().count() / 3).max(1);
    let mut v: Vec<(usize, &str)> = names
        .map(|n| (distance(name, n), n))
        .filter(|(d, n)| *d <= most && *n != name)
        .collect();
    v.sort();
    v.into_iter().take(3).map(|(_, n)| n).collect()
}

fn change_to(range: Range<usize>, to: &str) -> Fix {
    Fix {
        title: format!("Change to '{to}'"),
        action: FixAction::Edits(vec![(range, to.to_string())]),
    }
}

/// Cargo.toml's problems.
pub fn inspect(
    text: &str,
    cx: &Context,
    enabled: &dyn Fn(&str) -> bool,
    wake: Option<super::crates_io::Wake>,
) -> Vec<Found> {
    let m = manifest::parse(text);
    let mut out = Vec::new();
    for e in &m.dependencies {
        // A name still being typed has nothing to check yet.
        if !e.fields.is_empty() && e.is_registry() {
            registry_problems(e, cx, enabled, wake.clone(), &mut out);
        }
    }
    if enabled(UNKNOWN_FEATURE) {
        own_feature_problems(&m, &mut out);
    }
    if enabled(CYCLIC) {
        cycles(&m, &mut out);
    }
    if enabled(UNUSED) && m.package.is_some() {
        unused(&m, cx, &mut out);
    }
    out
}

fn registry_problems(
    e: &Entry,
    cx: &Context,
    enabled: &dyn Fn(&str) -> bool,
    wake: Option<super::crates_io::Wake>,
    out: &mut Vec<Found>,
) {
    let c = match cx.client.crate_info(e.package(), wake.clone()) {
        Lookup::Ready(c) => c,
        _ => return,
    };
    let Some(c) = c else {
        if enabled(UNKNOWN_CRATE) {
            // Names the search finds, for the fixes (once it answers).
            let fixes = match cx.client.search(e.package(), wake) {
                Lookup::Ready(found) => {
                    let names: Vec<&str> = found.iter().map(|f| f.name.as_str()).collect();
                    let mut near = closest(e.package(), names.iter().copied());
                    if near.is_empty() {
                        near = names.into_iter().take(3).collect();
                    }
                    let key = if e.str("package").is_some() {
                        e.str("package")
                            .map(|(_, r)| r)
                            .unwrap_or(e.key_span.clone())
                    } else {
                        e.key_span.clone()
                    };
                    near.into_iter()
                        .map(|n| change_to(key.clone(), n))
                        .collect()
                }
                _ => Vec::new(),
            };
            out.push(Found {
                range: e.key_span.clone(),
                id: UNKNOWN_CRATE.into(),
                message: format!("Crate '{}' isn't on crates.io", e.package()),
                fixes,
            });
        }
        return;
    };
    let latest = c.latest().map(|p| p.num.clone());
    if let Some((req, range)) = e.str("version") {
        let update = |title: &str| -> Vec<Fix> {
            latest
                .iter()
                .map(|l| Fix {
                    title: format!("{title} {l}"),
                    action: FixAction::Edits(vec![(range.clone(), l.clone())]),
                })
                .collect()
        };
        match Req::parse(req) {
            None if enabled(NO_VERSION) => out.push(Found {
                range: range.clone(),
                id: NO_VERSION.into(),
                message: format!("'{req}' isn't a version requirement"),
                fixes: update("Change to"),
            }),
            Some(_) if c.matching(req).is_none() && enabled(NO_VERSION) => out.push(Found {
                range: range.clone(),
                id: NO_VERSION.into(),
                message: format!("No version of '{}' matches '{req}'", c.name),
                fixes: update("Change to"),
            }),
            Some(r) if enabled(OUTDATED) => {
                if let Some(l) = c.latest().and_then(|p| p.version.clone())
                    && !r.matches(&l)
                    && c.matching(req)
                        .and_then(|p| p.version.clone())
                        .is_some_and(|m| m < l)
                {
                    out.push(Found {
                        range: range.clone(),
                        id: OUTDATED.into(),
                        message: format!(
                            "A newer version of '{}' is available: {}",
                            c.name,
                            l_num(&l)
                        ),
                        fixes: update("Update to"),
                    });
                }
            }
            _ => {}
        }
    }
    if enabled(UNKNOWN_FEATURE)
        && let Some(p) = picked(&c, e)
    {
        for (f, r) in e.array("features") {
            if f.is_empty() || p.features.contains(f) {
                continue;
            }
            let near = closest(f, p.features.iter().map(String::as_str));
            out.push(Found {
                range: r.clone(),
                id: UNKNOWN_FEATURE.into(),
                message: format!("'{}' {} has no feature '{f}'", c.name, p.num),
                fixes: near.into_iter().map(|n| change_to(r.clone(), n)).collect(),
            });
        }
    }
}

fn l_num(v: &Version) -> String {
    if v.pre.is_empty() {
        format!("{}.{}.{}", v.major, v.minor, v.patch)
    } else {
        format!("{}.{}.{}-{}", v.major, v.minor, v.patch, v.pre)
    }
}

/// `[features]` values naming nothing: a feature of this package, an
/// optional dependency (`dep:` or bare), or a dependency's feature
/// (`dep/feature`, checked for the dependency's existence).
fn own_feature_problems(m: &Manifest, out: &mut Vec<Found>) {
    let features: Vec<&str> = m.features.iter().map(|f| f.key.as_str()).collect();
    let optional: Vec<&str> = m
        .dependencies
        .iter()
        .filter(|e| e.bool("optional"))
        .map(|e| e.key.as_str())
        .collect();
    let deps: Vec<&str> = m.dependencies.iter().map(|e| e.key.as_str()).collect();
    for f in &m.features {
        for (v, r) in f.array("value") {
            let (bad, pool): (bool, Vec<&str>) = if let Some(d) = v.strip_prefix("dep:") {
                (!optional.contains(&d), optional.clone())
            } else if let Some((d, _)) = v.split_once('/') {
                let d = d.trim_end_matches('?');
                (!deps.contains(&d), deps.clone())
            } else {
                (
                    !features.contains(&v.as_str()) && !optional.contains(&v.as_str()),
                    features.iter().chain(&optional).copied().collect(),
                )
            };
            if !bad || v.is_empty() {
                continue;
            }
            let name = v.strip_prefix("dep:").unwrap_or(v);
            let name = name.split('/').next().unwrap_or(name).trim_end_matches('?');
            let prefix = if v.starts_with("dep:") { "dep:" } else { "" };
            let rest = v.find('/').map_or("", |i| &v[i..]);
            out.push(Found {
                range: r.clone(),
                id: UNKNOWN_FEATURE.into(),
                message: if v.starts_with("dep:") {
                    format!("'{name}' isn't an optional dependency")
                } else if rest.is_empty() {
                    format!("No feature or optional dependency '{v}'")
                } else {
                    format!("No dependency '{name}'")
                },
                fixes: closest(name, pool.into_iter())
                    .into_iter()
                    .map(|n| change_to(r.clone(), &format!("{prefix}{n}{rest}")))
                    .collect(),
            });
        }
    }
}

/// Features that turn each other on in a cycle: each step of it marked,
/// with a fix removing the step that closes it.
fn cycles(m: &Manifest, out: &mut Vec<Found>) {
    let index: HashMap<&str, usize> = m
        .features
        .iter()
        .enumerate()
        .map(|(i, f)| (f.key.as_str(), i))
        .collect();
    let edges = |i: usize| -> Vec<(usize, Range<usize>)> {
        m.features[i]
            .array("value")
            .iter()
            .filter_map(|(v, r)| index.get(v.as_str()).map(|&j| (j, r.clone())))
            .collect()
    };
    let mut reported: HashSet<usize> = HashSet::new();
    for start in 0..m.features.len() {
        // Depth-first from `start`, looking for a way back to it.
        let mut stack = vec![(start, vec![start])];
        let mut seen = HashSet::new();
        while let Some((at, path)) = stack.pop() {
            for (next, r) in edges(at) {
                if next == start {
                    if reported.insert(start) {
                        let names: Vec<&str> = path
                            .iter()
                            .chain(std::iter::once(&start))
                            .map(|&i| m.features[i].key.as_str())
                            .collect();
                        let entry = &m.features[at];
                        let fix = removal(entry, &r);
                        out.push(Found {
                            range: m.features[start].key_span.clone(),
                            id: CYCLIC.into(),
                            message: format!("Cyclic features: {}", names.join(" → ")),
                            fixes: fix
                                .map(|edit| Fix {
                                    title: format!(
                                        "Remove '{}' from '{}'",
                                        m.features[start].key, entry.key
                                    ),
                                    action: FixAction::Edits(vec![edit]),
                                })
                                .into_iter()
                                .collect(),
                        });
                    }
                } else if seen.insert(next) {
                    let mut p = path.clone();
                    p.push(next);
                    stack.push((next, p));
                }
            }
        }
    }
}

/// The edit removing a string from an array (its quotes and a comma).
fn removal(entry: &Entry, r: &Range<usize>) -> Option<(Range<usize>, String)> {
    let items = entry.array("value");
    let i = items.iter().position(|(_, x)| x == r)?;
    // From the end of the one before (or the string's quote) to the end of
    // this one's quote, or to the start of the next.
    let range = if i > 0 {
        items[i - 1].1.end + 1..r.end + 1
    } else if let Some(next) = items.get(1) {
        r.start - 1..next.1.start - 1
    } else {
        r.start - 1..r.end + 1
    };
    Some((range, String::new()))
}

/// The package's sources' words (identifiers), kept a little while.
fn source_words(dir: &Path) -> Arc<HashSet<String>> {
    type Cache = Mutex<HashMap<PathBuf, (Instant, Arc<HashSet<String>>)>>;
    static CACHE: std::sync::OnceLock<Cache> = std::sync::OnceLock::new();
    let cache = CACHE.get_or_init(Mutex::default);
    if let Some((t, w)) = cache.lock().ok().and_then(|c| c.get(dir).cloned())
        && t.elapsed() < Duration::from_secs(10)
    {
        return w;
    }
    let mut words = HashSet::new();
    let mut stack = vec![dir.to_path_buf()];
    let mut files = 0;
    while let Some(d) = stack.pop() {
        let Ok(entries) = std::fs::read_dir(&d) else {
            continue;
        };
        for e in entries.flatten() {
            let p = e.path();
            let name = e.file_name().to_string_lossy().into_owned();
            if p.is_dir() {
                // Not the build's output, hidden folders or other packages.
                if name != "target" && !name.starts_with('.') && !p.join("Cargo.toml").is_file() {
                    stack.push(p);
                }
            } else if name.ends_with(".rs") && files < 5000 {
                files += 1;
                if let Ok(text) = std::fs::read_to_string(&p) {
                    for w in text.split(|c: char| !(c.is_alphanumeric() || c == '_')) {
                        if !w.is_empty() && !words.contains(w) {
                            words.insert(w.to_string());
                        }
                    }
                }
            }
        }
    }
    let words = Arc::new(words);
    if let Ok(mut c) = cache.lock() {
        c.insert(dir.to_path_buf(), (Instant::now(), words.clone()));
    }
    words
}

/// The name a dependency goes by in its dependents' sources: its key
/// when it's renamed (`package = …`), else its library's name from its
/// own manifest (`md-5`'s is `md5`), else (no `[lib] name`) its package
/// name with `-` as `_`. `None` when its manifest isn't there to read
/// (not downloaded yet): not known, so not judged (D-728).
fn code_name(e: &Entry, cx: &Context) -> Option<String> {
    if e.str("package").is_some() {
        return Some(e.key.replace('-', "_"));
    }
    let manifest = std::fs::read_to_string(dependency_manifest(e, cx)?).ok()?;
    Some(
        manifest::lib_name(&manifest)
            .unwrap_or_else(|| e.package().to_string())
            .replace('-', "_"),
    )
}

/// Dependencies no source names (by the name they go by there), nor a
/// feature (`dep:name`, `name/…`); `-sys` and macro crates left out, and
/// those whose name there isn't known.
fn unused(m: &Manifest, cx: &Context, out: &mut Vec<Found>) {
    let words = source_words(&cx.dir);
    if words.is_empty() {
        return;
    }
    let in_features = |k: &str| {
        m.features.iter().any(|f| {
            f.array("value").iter().any(|(v, _)| {
                v == k
                    || v.strip_prefix("dep:") == Some(k)
                    || v.split_once('/')
                        .is_some_and(|(d, _)| d.trim_end_matches('?') == k)
            })
        })
    };
    for e in &m.dependencies {
        if e.table.starts_with("workspace") || e.fields.is_empty() {
            continue;
        }
        let key = e.key.replace('-', "_");
        let skip = key.ends_with("_sys")
            || key.contains("derive")
            || key.contains("macro")
            || key.ends_with("_impl");
        if skip || words.contains(&key) || in_features(&e.key) {
            continue;
        }
        let Some(name) = code_name(e, cx) else {
            continue;
        };
        if words.contains(&name) {
            continue;
        }
        out.push(Found {
            range: e.key_span.clone(),
            id: UNUSED.into(),
            message: format!("Dependency '{}' isn't used", e.key),
            fixes: vec![Fix {
                title: "Remove dependency".into(),
                action: FixAction::Edits(vec![(e.span.clone(), String::new())]),
            }],
        });
    }
}

// ── Go to Declaration ───────────────────────────────────────────────────

/// Where Cargo keeps a downloaded crate's source (its Cargo.toml).
fn registry_manifest(name: &str, version: &str) -> Option<PathBuf> {
    let home = std::env::var_os("CARGO_HOME")
        .map(PathBuf::from)
        .or_else(|| std::env::var_os("HOME").map(|h| PathBuf::from(h).join(".cargo")))?;
    let src = home.join("registry").join("src");
    std::fs::read_dir(src)
        .ok()?
        .flatten()
        .map(|d| {
            d.path()
                .join(format!("{name}-{version}"))
                .join("Cargo.toml")
        })
        .find(|p| p.is_file())
}

/// A dependency's own manifest: a path one's, else the downloaded source
/// of the version Cargo.lock pins.
fn dependency_manifest(e: &Entry, cx: &Context) -> Option<PathBuf> {
    if let Some((p, _)) = e.str("path") {
        let m = cx.dir.join(p).join("Cargo.toml");
        return m.is_file().then_some(m);
    }
    registry_manifest(e.package(), &cx.locked_for(e)?)
}

/// A feature's line in a manifest (0-based), else its first line.
fn feature_line(path: &Path, feature: &str) -> usize {
    let Ok(text) = std::fs::read_to_string(path) else {
        return 0;
    };
    let m = manifest::parse(&text);
    m.features
        .iter()
        .find(|f| f.key == feature)
        .map_or(0, |f| text[..f.key_span.start].matches('\n').count())
}

fn line_of(text: &str, at: usize) -> usize {
    text[..at.min(text.len())].matches('\n').count()
}

/// Where Go to Declaration goes from byte `at`.
pub fn definition(
    path: &Path,
    text: &str,
    at: usize,
    cx: &Context,
) -> Option<(PathBuf, usize, usize)> {
    let m = manifest::parse(text);
    match manifest::spot(&m, at)? {
        Spot::Path { entry, .. }
        | Spot::DependencyName { entry, .. }
        | Spot::Version { entry, .. } => {
            Some((dependency_manifest(&m.dependencies[entry], cx)?, 0, 0))
        }
        Spot::DependencyFeature { entry, span } => {
            let target = dependency_manifest(&m.dependencies[entry], cx)?;
            let line = feature_line(&target, &text[span]);
            Some((target, line, 0))
        }
        Spot::FeatureValue { span, .. } => {
            let v = &text[span];
            let bare = v.strip_prefix("dep:").unwrap_or(v);
            if let Some((d, f)) = bare.split_once('/') {
                let e = m
                    .dependencies
                    .iter()
                    .find(|e| e.key == d.trim_end_matches('?'))?;
                let target = dependency_manifest(e, cx)?;
                let line = feature_line(&target, f);
                return Some((target, line, 0));
            }
            if let Some(f) = m.features.iter().find(|f| f.key == bare) {
                return Some((path.to_path_buf(), line_of(text, f.key_span.start), 0));
            }
            let e = m.dependencies.iter().find(|e| e.key == bare)?;
            Some((path.to_path_buf(), line_of(text, e.key_span.start), 0))
        }
        Spot::FeatureName { .. } => None,
    }
}

// ── The contributions ───────────────────────────────────────────────────

/// Cargo.toml's inspections and version hints.
/// docs.rs for each registry dependency of a `Cargo.toml` (S19,
/// RustRover's gutter icon): its documentation at the version it asks for.
pub fn doc_links(
    path: &Path,
    text: &str,
    _root: &Path,
) -> Vec<oxide_workbench::language::GutterLink> {
    use oxide_workbench::language::{GutterLink, GutterLinkIcon, GutterTarget};
    if path.file_name().is_none_or(|n| n != "Cargo.toml") {
        return Vec::new();
    }
    let m = super::manifest::parse(text);
    m.dependencies
        .iter()
        .filter(|e| e.is_registry() && super::manifest::is_dependency_table(&e.table))
        .map(|e| {
            let name = e.package();
            let version: String = e
                .str("version")
                .map(|(v, _)| {
                    v.trim_start_matches(['^', '~', '=', '>', '<', ' '])
                        .to_string()
                })
                .filter(|v| !v.is_empty() && !v.contains(['*', ',']))
                .unwrap_or_else(|| "latest".into());
            GutterLink {
                line: line_of(text, e.key_span.start),
                icon: GutterLinkIcon::Docs,
                tip: format!("{name} on docs.rs"),
                target: GutterTarget::Url(format!("https://docs.rs/{name}/{version}")),
            }
        })
        .collect()
}

pub fn gutter_links() -> oxide_workbench::language::GutterLinksContribution {
    oxide_workbench::language::GutterLinksContribution {
        extensions: vec!["toml"],
        find: doc_links,
    }
}

#[cfg(test)]
mod doc_link_tests {
    use super::*;

    /// docs.rs beside registry dependencies (S19), at their version.
    #[test]
    fn dependencies_link_to_docs_rs() {
        let text = "[package]\nname = \"a\"\n\n[dependencies]\nserde = \"^1.0.200\"\nlocal = { path = \"../local\" }\njson = { package = \"serde_json\", version = \"1\" }\nany = \"*\"\n";
        let links = doc_links(Path::new("/p/Cargo.toml"), text, Path::new("/p"));
        let got: Vec<(usize, String)> = links
            .iter()
            .map(|l| match &l.target {
                oxide_workbench::language::GutterTarget::Url(u) => (l.line, u.clone()),
                _ => panic!(),
            })
            .collect();
        assert_eq!(
            got,
            [
                (4, "https://docs.rs/serde/1.0.200".to_string()),
                (6, "https://docs.rs/serde_json/1".to_string()),
                (7, "https://docs.rs/any/latest".to_string()),
            ]
        );
        assert!(doc_links(Path::new("/p/other.toml"), text, Path::new("/p")).is_empty());
    }
}

pub fn inspections() -> InspectionContribution {
    InspectionContribution {
        names: vec!["Cargo.toml"],
        catalogue: Some(catalogue),
        local: Some((
            "Cargo.toml",
            Arc::new(|req: &LocalRequest| {
                let cx = Context::for_manifest(req.path, Client::shared());
                inspect(req.text, &cx, req.enabled, Some(req.wake.clone()))
            }),
        )),
        hints: Some(Arc::new(|req: &LocalRequest| {
            let cx = Context::for_manifest(req.path, Client::shared());
            hints(req.text, &cx, Some(req.wake.clone()))
        })),
        ..Default::default()
    }
}

/// Cargo.toml's completion.
pub fn completion() -> CompletionSource {
    CompletionSource {
        names: vec!["Cargo.toml"],
        extensions: Vec::new(),
        complete: Arc::new(|path, text, at| {
            complete(text, at, &Context::for_manifest(path, Client::shared()))
        }),
        adds: false,
    }
}

/// Cargo.toml's Go to Declaration.
pub fn definitions() -> DefinitionSource {
    DefinitionSource {
        names: vec!["Cargo.toml"],
        extensions: Vec::new(),
        find: Arc::new(|path, text, at| {
            definition(
                path,
                text,
                at,
                &Context::for_manifest(path, Client::shared()),
            )
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tooling::rust::crates_io::tests::{SERDE, fake};

    fn cx(client: &'static Client, dir: &Path) -> Context {
        Context {
            client,
            locked: vec![("serde".into(), "1.0.100".into())],
            dir: dir.to_path_buf(),
        }
    }

    fn client() -> &'static Client {
        fake(vec![
            ("se/rd/serde", SERDE),
            (
                "crates?q=serdo&per_page=20",
                r#"{"crates":[{"name":"serde","max_version":"1.0.219"},{"name":"serde_json","max_version":"1.0.1"}]}"#,
            ),
            (
                "crates?q=ser&per_page=20",
                r#"{"crates":[{"name":"serde","max_version":"1.0.219","description":"A serialization framework"}]}"#,
            ),
        ])
    }

    /// Ask until crates.io (the fake) has answered.
    fn settled<T>(f: impl Fn() -> T, done: impl Fn(&T) -> bool) -> T {
        for _ in 0..200 {
            let v = f();
            if done(&v) {
                return v;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        f()
    }

    #[test]
    fn hints_show_the_locked_and_the_newest() {
        let c = client();
        let text = "[dependencies]\nserde = \"1.0\"\nlocal = { path = \"x\" }\n";
        let cx = cx(c, Path::new("/nowhere"));
        let h = settled(
            || hints(text, &cx, None),
            |h| h.first().is_some_and(|x| x.1.contains("latest")),
        );
        assert_eq!(
            h,
            [(
                text.find("\"1.0\"").unwrap() + 5,
                "1.0.100 (latest 1.0.219)".to_string()
            )]
        );
    }

    #[test]
    fn completes_names_versions_and_features() {
        let c = client();
        let dir = std::env::temp_dir().join(format!("oxide-cargo-toml-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("crates/core")).unwrap();
        std::fs::write(
            dir.join("crates/core/Cargo.toml"),
            "[package]\nname = \"core\"\n[features]\nfast = []\n",
        )
        .unwrap();
        let cx = cx(c, &dir);
        // A name being typed: the search's, with the version.
        let text = "[dependencies]\nser";
        let items = complete(text, text.len(), &cx).unwrap();
        assert_eq!(items[0].insert, "serde = \"1.0.219\"");
        assert_eq!(
            items[0].documentation.as_deref(),
            Some("A serialization framework")
        );
        // A version: newest first, yanked last.
        let text = "[dependencies]\nserde = \"1.\"\n";
        let at = text.find("1.").unwrap() + 2;
        let items = complete(text, at, &cx).unwrap();
        let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["2.0.0-alpha.1", "1.0.219", "1.0.100", "1.0.220"]);
        assert_eq!(
            items[0].replace,
            text.find("1.").unwrap()..text.find("1.").unwrap() + 2
        );
        // Features of the version picked, those listed left out.
        let text = "[dependencies]\nserde = { version = \"1\", features = [\"derive\", \"\"] }\n";
        let at = text.find("\"\"").unwrap() + 1;
        let items = complete(text, at, &cx).unwrap();
        let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, ["rc", "serde_derive", "std"]);
        // Paths: folders, crates first.
        let text = "[dependencies]\ncore = { path = \"crates/\" }\n";
        let at = text.find("crates/").unwrap() + 7;
        let items = complete(text, at, &cx).unwrap();
        assert_eq!(items[0].label, "core");
        assert_eq!(items[0].detail, "crate");
        // `[features]`: the package's, `dep:` and `name/`; then a path
        // dependency's own.
        let text = "[dependencies]\ncore = { path = \"crates/core\", optional = true }\n[features]\na = []\nb = [\"\"]\n";
        let at = text.rfind("\"\"").unwrap() + 1;
        let labels: Vec<String> = complete(text, at, &cx)
            .unwrap()
            .into_iter()
            .map(|i| i.label)
            .collect();
        assert_eq!(labels, ["a", "dep:core", "core/"]);
        let text =
            "[dependencies]\ncore = { path = \"crates/core\" }\n[features]\nb = [\"core/\"]\n";
        let at = text.find("core/").unwrap() + 5;
        let items = complete(text, at, &cx).unwrap();
        assert_eq!(items[0].label, "fast");
        assert_eq!(&text[items[0].replace.clone()], "");
        // Nowhere it completes.
        assert!(complete("[package]\nname = \"x\"\n", 12, &cx).is_none());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn inspections_with_their_fixes() {
        let c = client();
        let dir = std::env::temp_dir().join(format!("oxide-cargo-insp-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("src")).unwrap();
        std::fs::write(
            dir.join("src/main.rs"),
            "use serde::Serialize;\nfn main() { serdo::x(); old::y(); md5::compute(); }\n",
        )
        .unwrap();
        // Path dependencies' own manifests: one whose library is named
        // apart from its package (D-728).
        for (d, m) in [
            ("x", "[package]\nname = \"unused-thing\"\n"),
            ("m", "[package]\nname = \"md-5\"\n\n[lib]\nname = \"md5\"\n"),
        ] {
            std::fs::create_dir_all(dir.join(d)).unwrap();
            std::fs::write(dir.join(d).join("Cargo.toml"), m).unwrap();
        }
        let cx = cx(c, &dir);
        let text = "[package]\nname = \"app\"\n\n[dependencies]\nserde = { version = \"0.9\", features = [\"rcc\"] }\nserdo = \"1\"\nold = \"1.0.100\"\nunused-thing = { path = \"x\" }\nmd-5 = { path = \"m\" }\nrust-ini = \"0.21\"\n\n[features]\na = [\"b\"]\nb = [\"c\", \"a\"]\nc = [\"nope\"]\n";
        let text = text.replace(
            "old = \"1.0.100\"",
            "serde2 = { package = \"serde\", version = \"=1.0.100\" }",
        );
        let all = |_: &str| true;
        let found = settled(
            || inspect(&text, &cx, &all, None),
            |f| {
                f.iter()
                    .any(|x| x.id == UNKNOWN_CRATE && !x.fixes.is_empty())
            },
        );
        let ids: Vec<(&str, &str)> = found
            .iter()
            .map(|f| (f.id.as_str(), &text[f.range.clone()]))
            .collect();
        assert!(ids.contains(&(NO_VERSION, "0.9")), "{ids:?}");
        assert!(ids.contains(&(UNKNOWN_CRATE, "serdo")), "{ids:?}");
        assert!(ids.contains(&(OUTDATED, "=1.0.100")), "{ids:?}");
        assert!(ids.contains(&(UNKNOWN_FEATURE, "nope")), "{ids:?}");
        assert!(ids.contains(&(CYCLIC, "a")), "{ids:?}");
        assert!(ids.contains(&(UNUSED, "unused-thing")), "{ids:?}");
        assert!(
            !ids.iter()
                .any(|(id, s)| *id == UNUSED && (*s == "serde" || *s == "serdo"))
        );
        // `md-5` is used as `md5`; `rust-ini`'s library name isn't known
        // (not downloaded): not judged (D-728).
        assert!(
            !ids.iter()
                .any(|(id, s)| *id == UNUSED && (*s == "md-5" || *s == "rust-ini")),
            "{ids:?}"
        );
        let fix = |id: &str| found.iter().find(|f| f.id == id).unwrap().fixes.clone();
        let edit = |f: &Fix| match &f.action {
            FixAction::Edits(e) => e[0].clone(),
            _ => panic!(),
        };
        assert_eq!(fix(UNKNOWN_CRATE)[0].title, "Change to 'serde'");
        assert_eq!(edit(&fix(NO_VERSION)[0]).1, "1.0.219");
        assert_eq!(fix(OUTDATED)[0].title, "Update to 1.0.219");
        // The cycle's fix removes the step back.
        let f = found.iter().find(|f| f.id == CYCLIC).unwrap();
        let (r, with) = edit(&f.fixes[0]);
        let mut fixed = text.clone();
        fixed.replace_range(r, &with);
        assert!(fixed.contains("b = [\"c\"]"), "{fixed}");
        // The unused one's removes its line.
        let unused = found
            .iter()
            .find(|f| f.id == UNUSED && &text[f.range.clone()] == "unused-thing")
            .unwrap();
        let (r, _) = edit(&unused.fixes[0]);
        assert_eq!(&text[r], "unused-thing = { path = \"x\" }\n");
        // Off in the profile: not looked for.
        let none = inspect(&text, &cx, &|id| id != UNUSED, None);
        assert!(!none.iter().any(|f| f.id == UNUSED));
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn features_go_to_their_declarations() {
        let c = client();
        let dir = std::env::temp_dir().join(format!("oxide-cargo-def-{}", std::process::id()));
        std::fs::create_dir_all(dir.join("core")).unwrap();
        std::fs::write(
            dir.join("core/Cargo.toml"),
            "[package]\nname = \"core\"\n\n[features]\nfast = []\n",
        )
        .unwrap();
        let cx = cx(c, &dir);
        let me = dir.join("Cargo.toml");
        let text = "[dependencies]\ncore = { path = \"core\", features = [\"fast\"] }\n[features]\nx = [\"core/fast\", \"y\"]\ny = []\n";
        let at = |s: &str| text.find(s).unwrap() + 1;
        assert_eq!(
            definition(&me, text, at("core\","), &cx),
            Some((dir.join("core/Cargo.toml"), 0, 0))
        );
        assert_eq!(
            definition(&me, text, at("fast\"]"), &cx),
            Some((dir.join("core/Cargo.toml"), 4, 0))
        );
        assert_eq!(
            definition(&me, text, at("core/fast"), &cx),
            Some((dir.join("core/Cargo.toml"), 4, 0))
        );
        assert_eq!(
            definition(&me, text, text.find("\"y\"").unwrap() + 1, &cx),
            Some((me.clone(), 4, 0))
        );
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// D-728: a dependency named with letters outside ASCII (the
    /// review's `café`) is neither looked up nor a panic.
    #[test]
    fn names_outside_ascii_dont_panic() {
        let c = fake(vec![]);
        let cx = Context {
            client: c,
            locked: vec![],
            dir: PathBuf::from("/nowhere"),
        };
        for text in [
            "[dependencies]\n\"café\" = \"1\"\n",
            "[dependencies]\n\"éa\" = \"1\"\n",
        ] {
            let found = inspect(text, &cx, &|_| true, None);
            assert!(found.iter().any(|f| f.id == UNKNOWN_CRATE), "{text}");
            assert!(hints(text, &cx, None).is_empty());
            for at in 0..text.len() {
                if text.is_char_boundary(at) {
                    let _ = complete(text, at, &cx);
                }
            }
        }
    }

    #[test]
    fn closest_names() {
        assert_eq!(
            closest("serdo", ["serde", "tokio", "serd"].into_iter()),
            ["serd", "serde"]
        );
        assert_eq!(distance("ab", "ba"), 1);
    }
}
