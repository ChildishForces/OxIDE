//! Where a document's schemas are (S25, IntelliJ's Schemas and DTDs): its
//! `xsi:schemaLocation`, `xsi:noNamespaceSchemaLocation` and DOCTYPE,
//! read from beside it, from a mapping (Settings ▸ Languages & Frameworks
//! ▸ Schemas and DTDs), or from a copy OxIDE fetched (Fetch External
//! Resource); one you chose to ignore isn't looked for.

use std::ops::Range;
use std::path::{Path, PathBuf};
use std::time::Duration;

use crate::dom::{self, Doc};
use crate::schema::{self, Schema};

/// The settings' mappings (`uri = path` a line) and the folder kept for
/// fetched resources and the ignored list.
#[derive(Clone, Debug, Default)]
pub struct Resources {
    pub mappings: Vec<(String, PathBuf)>,
    pub folder: Option<PathBuf>,
}

/// A schema reference in a document that couldn't be read, and what
/// might be done.
#[derive(Clone, Debug, PartialEq)]
pub struct Missing {
    pub range: Range<usize>,
    pub uri: String,
    /// A web address not fetched yet (Fetch, Ignore).
    pub fetchable: bool,
    pub message: String,
}

pub fn is_web(uri: &str) -> bool {
    uri.starts_with("http://") || uri.starts_with("https://")
}

impl Resources {
    /// Mappings from the setting's lines.
    pub fn from_setting(text: &str, folder: Option<PathBuf>) -> Self {
        let mappings = text
            .lines()
            .filter_map(|l| {
                let (u, p) = l.split_once('=')?;
                let (u, p) = (u.trim(), p.trim());
                (!u.is_empty() && !p.is_empty()).then(|| (u.to_string(), PathBuf::from(p)))
            })
            .collect();
        Self { mappings, folder }
    }

    /// A fetched resource's file.
    pub fn fetched_path(&self, uri: &str) -> Option<PathBuf> {
        let name: String = uri
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '.' || c == '-' {
                    c
                } else {
                    '_'
                }
            })
            .collect();
        Some(self.folder.as_ref()?.join(name))
    }

    fn ignored_file(&self) -> Option<PathBuf> {
        Some(self.folder.as_ref()?.join("ignored.txt"))
    }

    pub fn ignored(&self) -> Vec<String> {
        self.ignored_file()
            .and_then(|f| std::fs::read_to_string(f).ok())
            .map(|t| t.lines().map(str::to_string).collect())
            .unwrap_or_default()
    }

    /// Ignore External Resource.
    pub fn ignore(&self, uri: &str) -> Result<(), String> {
        let f = self
            .ignored_file()
            .ok_or("no folder for OxIDE's resources")?;
        let mut list = self.ignored();
        if !list.iter().any(|u| u == uri) {
            list.push(uri.to_string());
        }
        if let Some(d) = f.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(f, list.join("\n") + "\n").map_err(|e| e.to_string())
    }

    /// Fetch External Resource: the address read and kept, and the
    /// resources it includes or imports by relative address.
    pub fn fetch(&self, uri: &str) -> Result<PathBuf, String> {
        let path = self
            .fetched_path(uri)
            .ok_or("no folder for OxIDE's resources")?;
        let r = oxide_net::Request::get(uri)
            .timeout(Some(Duration::from_secs(30)))
            .send()
            .map_err(|e| e.to_string())?;
        if r.status != 200 {
            return Err(format!("{uri}: HTTP {}", r.status));
        }
        if let Some(d) = path.parent() {
            std::fs::create_dir_all(d).map_err(|e| e.to_string())?;
        }
        std::fs::write(&path, &r.body).map_err(|e| e.to_string())?;
        // Noted, so what it includes by relative address is found.
        if let Some(index) = self.folder.as_ref().map(|f| f.join("index.txt")) {
            let mut all = std::fs::read_to_string(&index).unwrap_or_default();
            let name = path.file_name().unwrap_or_default().to_string_lossy();
            if !all.lines().any(|l| l.split('\t').next() == Some(&*name)) {
                all.push_str(&format!("{name}\t{uri}\n"));
                let _ = std::fs::write(&index, all);
            }
        }
        // What it includes, beside it on the web.
        let text = String::from_utf8_lossy(&r.body).into_owned();
        let doc = dom::parse(&text);
        for n in &doc.nodes {
            if matches!(n.local(), "include" | "import")
                && let Some(loc) = n.attr("schemaLocation")
            {
                let abs = join_web(uri, &loc.value);
                if self.fetched_path(&abs).is_some_and(|p| !p.exists()) {
                    let _ = self.fetch(&abs);
                }
            }
        }
        Ok(path)
    }

    /// Where `uri` (as a document wrote it, from `from`) is read from:
    /// its file, or why not.
    pub fn locate(&self, uri: &str, from: &Path) -> Result<PathBuf, Missing> {
        if let Some((_, p)) = self.mappings.iter().find(|(u, _)| u == uri) {
            return Ok(p.clone());
        }
        let missing = |fetchable: bool, message: String| Missing {
            range: 0..0,
            uri: uri.to_string(),
            fetchable,
            message,
        };
        if is_web(uri) {
            if self.ignored().iter().any(|u| u == uri) {
                return Err(missing(false, String::new()));
            }
            return match self.fetched_path(uri) {
                Some(p) if p.is_file() => Ok(p),
                _ => Err(missing(
                    true,
                    format!("External resource {uri} isn't fetched"),
                )),
            };
        }
        let path = uri.strip_prefix("file://").unwrap_or(uri);
        let p = if Path::new(path).is_absolute() {
            PathBuf::from(path)
        } else {
            from.parent().unwrap_or(Path::new(".")).join(path)
        };
        if p.is_file() {
            Ok(p)
        } else {
            Err(missing(false, format!("Can't find {uri}")))
        }
    }

    /// How a schema reads what it includes: from beside it (a fetched one
    /// from beside its address).
    pub fn reader(&self) -> impl Fn(&str, &Path) -> Option<(PathBuf, String)> + '_ {
        move |loc: &str, from: &Path| {
            let path = if is_web(loc) {
                self.locate(loc, from).ok()?
            } else {
                let p = from.parent()?.join(loc);
                if p.is_file() {
                    p
                } else {
                    // A fetched schema's relative include: fetched too.
                    let origin = self.origin_of(from)?;
                    self.locate(&join_web(&origin, loc), from).ok()?
                }
            };
            let t = std::fs::read_to_string(&path).ok()?;
            Some((path, t))
        }
    }

    /// The address a fetched file came from.
    fn origin_of(&self, file: &Path) -> Option<String> {
        let folder = self.folder.as_ref()?;
        if !file.starts_with(folder) {
            return None;
        }
        let name = file.file_name()?.to_string_lossy().into_owned();
        std::fs::read_to_string(folder.join("index.txt"))
            .ok()?
            .lines()
            .find_map(|l| {
                let (n, u) = l.split_once('\t')?;
                (n == name).then(|| u.to_string())
            })
    }
}

/// `rel` from the web address `base`.
pub fn join_web(base: &str, rel: &str) -> String {
    if is_web(rel) {
        return rel.to_string();
    }
    match base.rfind('/') {
        Some(i) => format!("{}/{rel}", &base[..i]),
        None => rel.to_string(),
    }
}

/// The schemas a document names, read: the model (all of them together),
/// and those that couldn't be read. `None`: it names none.
pub fn schema_for(
    doc: &Doc,
    text: &str,
    path: &Path,
    res: &Resources,
) -> (Option<Schema>, Vec<Missing>) {
    let mut found: Vec<(String, Range<usize>, bool)> = Vec::new();
    if let Some(root) = doc.root() {
        let node = &doc.nodes[root];
        for a in &node.attrs {
            match dom::local(&a.name) {
                "noNamespaceSchemaLocation" if a.name.contains(':') => {
                    found.push((a.value.trim().to_string(), a.value_range.clone(), false));
                }
                "schemaLocation" if a.name.contains(':') => {
                    // Pairs: namespace, location.
                    let mut at = a.value_range.start;
                    let words: Vec<(usize, &str)> = a
                        .value
                        .split_whitespace()
                        .map(|w| {
                            let i = text[at..].find(w).map_or(at, |i| at + i);
                            at = i + w.len();
                            (i, w)
                        })
                        .collect();
                    for pair in words.chunks(2) {
                        if let [_, (i, loc)] = pair {
                            found.push((loc.to_string(), *i..*i + loc.len(), false));
                        }
                    }
                }
                _ => {}
            }
        }
    }
    if let Some(dt) = &doc.doctype
        && let Some((sys, r)) = &dt.system
    {
        found.push((sys.clone(), r.clone(), true));
    }
    let internal = doc.doctype.as_ref().and_then(|d| d.subset.clone());
    if found.is_empty() && internal.is_none() {
        return (None, Vec::new());
    }
    let mut s = Schema::default();
    let mut missing = Vec::new();
    let mut seen = Vec::new();
    let read = res.reader();
    for (uri, range, dtd) in found {
        match res.locate(&uri, path) {
            Ok(file) => match std::fs::read_to_string(&file) {
                Ok(t) if dtd => schema::read_dtd(&t, &file, &mut s),
                Ok(t) => schema::read_xsd(&t, &file, &read, &mut seen, &mut s),
                Err(e) => missing.push(Missing {
                    range,
                    uri: uri.clone(),
                    fetchable: false,
                    message: format!("Can't read {uri}: {e}"),
                }),
            },
            Err(mut m) => {
                if !m.message.is_empty() {
                    m.range = range;
                    missing.push(m);
                }
            }
        }
    }
    if let Some((subset, _)) = internal {
        schema::read_dtd(&subset, path, &mut s);
    }
    let empty = s.elements.is_empty();
    ((!empty).then_some(s), missing)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn schemas_found() {
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let dir = std::env::temp_dir().join(format!("oxide-xml-res-{stamp}"));
        std::fs::create_dir_all(dir.join("cache")).unwrap();
        std::fs::write(dir.join("shop.xsd"), crate::schema::tests_xsd()).unwrap();
        let res = Resources::from_setting("", Some(dir.join("cache")));
        let doc_path = dir.join("a.xml");
        let t = "<shop xmlns:xsi=\"http://www.w3.org/2001/XMLSchema-instance\" xsi:noNamespaceSchemaLocation=\"shop.xsd\"/>";
        let (s, missing) = schema_for(&dom::parse(t), t, &doc_path, &res);
        assert!(missing.is_empty());
        assert!(s.unwrap().element("shop").is_some());
        // A web one: not fetched; ignored, not said.
        let t =
            "<shop xmlns:xsi=\"x\" xsi:schemaLocation=\"urn:shop https://example.com/shop.xsd\"/>";
        let (_, missing) = schema_for(&dom::parse(t), t, &doc_path, &res);
        assert_eq!(missing.len(), 1);
        assert!(missing[0].fetchable);
        assert_eq!(&t[missing[0].range.clone()], "https://example.com/shop.xsd");
        res.ignore("https://example.com/shop.xsd").unwrap();
        let (_, missing) = schema_for(&dom::parse(t), t, &doc_path, &res);
        assert!(missing.is_empty());
        // Mapped to a local file.
        let mapped = Resources::from_setting(
            &format!(
                "https://example.com/shop.xsd = {}",
                dir.join("shop.xsd").display()
            ),
            Some(dir.join("cache2")),
        );
        let (s, missing) = schema_for(&dom::parse(t), t, &doc_path, &mapped);
        assert!(missing.is_empty() && s.is_some());
        // A DOCTYPE's internal subset.
        let t = "<!DOCTYPE a [<!ELEMENT a (b)><!ELEMENT b EMPTY>]><a><b/></a>";
        let (s, _) = schema_for(&dom::parse(t), t, &doc_path, &res);
        assert!(s.unwrap().element("b").is_some());
        assert_eq!(
            join_web("https://x.org/a/s.xsd", "t.xsd"),
            "https://x.org/a/t.xsd"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
