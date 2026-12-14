//! Settings ▸ Plugins' side (D-381): listing, switching, removing and
//! installing plugins, for the workbench's `PluginManager`.
//!
//! A `.oxideplugin` file is a zip of a plugin's folder: `plugin.toml` at
//! its top, or in its one top folder. Installing unpacks it into a fresh
//! folder beside the installed ones, checks its manifest, then replaces
//! any installed plugin of its id. Paths that would leave the folder are
//! refused.

use std::io::Read;
use std::path::{Path, PathBuf};

use oxide_workbench::plugins_page::{PluginInfo, PluginManager};

use crate::{Plugin, State, discover, plugins_dir, search_dirs};

/// The data folder's plugins (and `OXIDE_PLUGIN_PATH`'s, listed but not
/// removable).
#[derive(Default)]
pub struct Manager {
    /// Where plugins are installed; `None`: the data folder's `plugins/`.
    pub dir: Option<PathBuf>,
    /// Leave plugins' icons unread: a start with `--disable-plugins`, which
    /// keeps clear of everything a plugin ships but still lists, turns on
    /// and removes them.
    pub no_icons: bool,
}

impl Manager {
    /// The plugins' rows, their icons read only if `icons`.
    fn rows(&self, icons: bool) -> Vec<PluginInfo> {
        let installed = self.installed_dir();
        let plugins = self.plugins();
        let name_of = |id: &str| {
            plugins
                .iter()
                .find(|p| p.id() == id)
                .and_then(|p| p.manifest.as_ref().ok())
                .map_or(id.to_string(), |m| m.name.clone())
        };
        plugins
            .iter()
            .map(|p| {
                let (name, version, description) = match &p.manifest {
                    Ok(m) => (m.name.clone(), m.version.clone(), m.description.clone()),
                    Err(_) => (p.id(), String::new(), String::new()),
                };
                let m = p.manifest.as_ref().ok();
                PluginInfo {
                    id: p.id(),
                    name,
                    version,
                    description,
                    vendor: m.and_then(|m| m.vendor.clone()),
                    homepage: m.and_then(|m| m.homepage.clone()),
                    license: m.and_then(|m| m.license.clone()),
                    icon: m
                        .and_then(|m| m.icon.as_ref())
                        .filter(|_| icons)
                        .and_then(|i| read_icon(&p.dir, i)),
                    contributes: summary(p),
                    error: p.manifest.as_ref().err().cloned().or(p.unavailable.clone()),
                    enabled: p.enabled,
                    requires_off: requires_off(&plugins, p).map(|ids| {
                        ids.into_iter()
                            .map(|id| {
                                let name = name_of(&id);
                                (id, name)
                            })
                            .collect()
                    }),
                    removable: installed.as_ref().is_some_and(|d| p.dir.starts_with(d)),
                    folder: p.dir.clone(),
                    installed: p.installed.clone(),
                }
            })
            .collect()
    }

    fn installed_dir(&self) -> Option<PathBuf> {
        self.dir.clone().or_else(plugins_dir)
    }

    fn dirs(&self) -> Vec<PathBuf> {
        match &self.dir {
            Some(d) => vec![d.clone()],
            None => search_dirs(),
        }
    }

    fn plugins(&self) -> Vec<Plugin> {
        discover(&self.dirs(), &State::load())
    }
}

/// What a plugin adds, in a line.
pub fn summary(p: &Plugin) -> String {
    let Ok(m) = &p.manifest else {
        return String::new();
    };
    let mut parts: Vec<String> = Vec::new();
    for l in &m.languages {
        parts.push(match &l.server {
            Some(s) => format!("{} language, with {}", l.name, s.command),
            None => format!("{} language", l.name),
        });
    }
    let n = |k: usize, one: &str, many: &str| {
        if k == 1 {
            format!("1 {one}")
        } else {
            format!("{k} {many}")
        }
    };
    if !m.inspections.is_empty() {
        parts.push(n(m.inspections.len(), "inspection", "inspections"));
    }
    if !m.actions.is_empty() {
        parts.push(n(m.actions.len(), "action", "actions"));
    }
    if !m.annotators.is_empty() {
        parts.push(n(m.annotators.len(), "annotator", "annotators"));
    }
    if !m.depends.is_empty() {
        parts.push(format!("requires {}", m.depends.join(", ")));
    }
    parts.join(" · ")
}

impl PluginManager for Manager {
    fn list(&self) -> Vec<PluginInfo> {
        self.rows(!self.no_icons)
    }

    fn status(&self) -> Vec<PluginInfo> {
        self.rows(false)
    }

    fn set_enabled(&self, id: &str, enabled: bool) -> Result<(), String> {
        let mut s = State::load();
        if enabled {
            // Its own switch only: what it requires is turned on by
            // `turn_on`, with the set its row showed (Settings checks it's
            // still that).
            s.disabled.remove(id);
        } else {
            s.disabled.insert(id.to_string());
        }
        s.save().map_err(|e| e.to_string())
    }

    fn would_clash(&self, ids: &[String]) -> bool {
        crate::would_clash(&self.plugins(), &ids.iter().cloned().collect())
    }

    fn turn_on(&self, ids: &[String]) -> Result<(), String> {
        let mut s = State::load();
        for id in ids {
            s.disabled.remove(id);
        }
        s.save().map_err(|e| e.to_string())
    }

    fn remove(&self, id: &str, still: &dyn Fn(&PluginInfo) -> bool) -> Result<(), String> {
        let installed = self.installed_dir().ok_or("no data folder")?;
        // The install asked about, checked as it is now: another window
        // may have replaced it.
        let info = self
            .status()
            .into_iter()
            .find(|p| p.id == id && p.folder.starts_with(&installed))
            .ok_or_else(|| format!("{id} isn't installed"))?;
        if !still(&info) {
            return Err(oxide_workbench::plugins_page::CHANGED.into());
        }
        // Moved aside first (one rename, out of discovery's sight), so a
        // replacement landing now isn't what's deleted; then checked again.
        // A folder of this removal's own: never one an earlier removal
        // left behind.
        let aside = kept_dir(&installed, id, "removing");
        std::fs::rename(&info.folder, &aside).map_err(|e| e.to_string())?;
        // What was moved is the install asked about only if it's that
        // install (its token) and says what its row said: the same id and
        // version, or, its manifest broken, still broken.
        // Its identity is of this manifest's text, read once: the row's
        // was of the text it showed.
        let text = std::fs::read_to_string(aside.join("plugin.toml")).unwrap_or_default();
        let moved = crate::Manifest::parse(&text);
        let same = install_identity(&aside, &text) == info.installed
            && match moved {
                Ok(m) => m.id == id && m.version == info.version,
                Err(_) => info.version.is_empty(),
            };
        if !same {
            return Err(put_back(&aside, &info.folder, &installed, id).map_or_else(
                |kept| kept,
                |()| oxide_workbench::plugins_page::CHANGED.into(),
            ));
        }
        if let Err(e) = std::fs::remove_dir_all(&aside) {
            // Part of it may be gone: what's left goes back where it was
            // (so it's listed, and Remove can be tried again), else is
            // kept and said where.
            return Err(match put_back(&aside, &info.folder, &installed, id) {
                Ok(()) => {
                    format!("couldn't delete all of it ({e}); what's left is back in its folder")
                }
                Err(kept) => format!("couldn't delete all of it ({e}); {kept}"),
            });
        }
        let _ = oxide_workbench::consent::forget(&format!("{id}@"));
        Ok(())
    }

    fn install(&self, file: &Path) -> Result<String, String> {
        let dir = self.installed_dir().ok_or("no data folder")?;
        // Whether what an update needs is installed is asked as it would
        // replace the copy, not before the archive was unpacked.
        install_into(&dir, file, &|id| {
            self.plugins().iter().any(|p| p.id() == id)
        })
    }
}

/// The file Install from Disk writes into each install, with a token no
/// other install has: what Remove checks it's removing.
pub(crate) const INSTALL_MARK: &str = ".oxide-install";

/// A token for one install: the process, the time and a count, so two
/// installs in one clock tick still differ.
fn new_install_token() -> String {
    static COUNT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
    let nanos = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_nanos());
    let n = COUNT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    format!("{}-{nanos}-{n}", std::process::id())
}

/// Which install the plugin in `dir` is, with `manifest` the text of its
/// `plugin.toml` as it was read (empty if it couldn't be): its install
/// token, else (one installed before tokens, or by hand) when its manifest
/// was written, and a hash of that text. The token and the text are two
/// reads, which a reinstall can come between; with the text in the
/// identity, a row pairing one install's token with another's manifest
/// matches no install whose manifest differs, so Remove refuses it.
pub(crate) fn install_identity(dir: &Path, manifest: &str) -> Option<String> {
    use std::hash::{Hash, Hasher};
    let which = match read_mark(&dir.join(INSTALL_MARK)) {
        Some(t) => t,
        None => {
            let t = std::fs::metadata(dir.join("plugin.toml"))
                .and_then(|m| m.modified())
                .ok()?;
            // Before 1970 too: the sign is kept, so no two times are the
            // same.
            match t.duration_since(std::time::UNIX_EPOCH) {
                Ok(d) => format!("written {}.{:09}", d.as_secs(), d.subsec_nanos()),
                Err(e) => {
                    let d = e.duration();
                    format!("written -{}.{:09}", d.as_secs(), d.subsec_nanos())
                }
            }
        }
    };
    // Compared only within this process (never saved), so std's hasher,
    // the same in every run of one build, is enough.
    let mut h = std::collections::hash_map::DefaultHasher::new();
    manifest.hash(&mut h);
    Some(format!("{which} {:016x}", h.finish()))
}

/// The longest install marker read: a token is far shorter.
const MARK_MAX: u64 = 128;

/// The install marker at `file`, if it's a regular file of short UTF-8
/// text: opened without waiting (a FIFO there can't hold the Plugins
/// page) and read no further than `MARK_MAX`.
fn read_mark(file: &Path) -> Option<String> {
    use std::io::Read;
    let f = crate::host::regular_file(file).ok()?;
    let mut bytes = Vec::new();
    f.take(MARK_MAX + 1).read_to_end(&mut bytes).ok()?;
    if bytes.len() as u64 > MARK_MAX {
        return None;
    }
    String::from_utf8(bytes).ok()
}

/// Whether `text` is a token `new_install_token` made.
fn is_install_token(text: &str) -> bool {
    let parts: Vec<&str> = text.split('-').collect();
    parts.len() == 3
        && parts
            .iter()
            .all(|p| !p.is_empty() && p.bytes().all(|b| b.is_ascii_digit()))
}

/// A folder of its own, hidden from discovery (`what`: why it's there):
/// unique, so nothing another removal left is reused or deleted. The id
/// is cut short so the name fits a file system's limit.
fn kept_dir(installed: &Path, id: &str, what: &str) -> PathBuf {
    // Cut by bytes, at a character's edge: 64 four-byte characters
    // would make a name over a file system's 255 bytes.
    let mut end = id.len().min(64);
    while !id.is_char_boundary(end) {
        end -= 1;
    }
    let short = &id[..end];
    installed.join(format!("{STAGING}{short}-{what}-{}", new_install_token()))
}

/// `aside` moved back to `folder`; if that can't be (the folder taken
/// meanwhile), to a folder of its own that nothing deletes. `Err` says
/// where it is then.
fn put_back(aside: &Path, folder: &Path, installed: &Path, id: &str) -> Result<(), String> {
    let Err(e) = std::fs::rename(aside, folder) else {
        return Ok(());
    };
    let kept = kept_dir(installed, id, "kept");
    match std::fs::rename(aside, &kept) {
        Ok(()) => Err(format!(
            "it couldn't be put back ({e}); it's kept in {}",
            kept.display()
        )),
        Err(e2) => Err(format!(
            "it couldn't be put back ({e}, {e2}); it's in {}",
            aside.display()
        )),
    }
}

/// Unpack `file` into `dir`/<its id>; returns its name. `installed`: whether
/// a plugin is installed, so an update needing one that isn't doesn't
/// replace the copy that loads.
pub fn install_into(
    dir: &Path,
    file: &Path,
    installed: &dyn Fn(&str) -> bool,
) -> Result<String, String> {
    std::fs::create_dir_all(dir).map_err(|e| e.to_string())?;
    let staging = dir.join(format!("{STAGING}{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&staging);
    let r = unpack(file, &staging).and_then(|root| {
        let text = std::fs::read_to_string(root.join("plugin.toml"))
            .map_err(|_| "no plugin.toml in it".to_string())?;
        let m = crate::Manifest::parse(&text).map_err(|e| format!("plugin.toml: {e}"))?;
        // Made for another OxIDE: refused before it replaces one that
        // works.
        if let Some(why) = m.incompatible_with(crate::manifest::oxide_version()) {
            return Err(format!("{}: {why}", m.name));
        }
        let target = dir.join(&m.id);
        // An update that couldn't load for want of a plugin: refused, and
        // the one installed stays (a first install goes in, and says what
        // it needs in Settings).
        if target.exists()
            && let Some(dep) = m.depends.iter().find(|d| !installed(d))
        {
            return Err(format!(
                "{} needs the plugin {dep}, which isn't installed; the version installed is kept",
                m.name
            ));
        }
        // This install's own token (one the archive brought, from a
        // plugin folder packed again, is replaced): what Remove checks
        // it's removing. Any other file of that name is the plugin's own,
        // and would be overwritten: the name is OxIDE's, so it's refused.
        let mark = root.join(INSTALL_MARK);
        if std::fs::symlink_metadata(&mark).is_ok()
            && !read_mark(&mark).is_some_and(|t| is_install_token(&t))
        {
            return Err(format!(
                "{}: it has a file named {INSTALL_MARK}, a name OxIDE keeps for itself",
                m.name
            ));
        }
        std::fs::write(root.join(INSTALL_MARK), new_install_token()).map_err(|e| e.to_string())?;
        if target.exists() {
            std::fs::remove_dir_all(&target).map_err(|e| e.to_string())?;
        }
        std::fs::rename(&root, &target).map_err(|e| e.to_string())?;
        Ok(m.name)
    });
    let _ = std::fs::remove_dir_all(&staging);
    r
}

/// Unpack the zip `file` into `into`; returns the plugin's folder (the
/// top, or its one top folder).
fn unpack(file: &Path, into: &Path) -> Result<PathBuf, String> {
    let f = std::fs::File::open(file).map_err(|e| e.to_string())?;
    let mut zip = zip::ZipArchive::new(f).map_err(|e| format!("not a plugin file: {e}"))?;
    for i in 0..zip.len() {
        let mut entry = zip.by_index(i).map_err(|e| e.to_string())?;
        let Some(rel) = entry.enclosed_name() else {
            let name = entry.name().map(|n| n.into_owned()).unwrap_or_default();
            return Err(format!("{name} would be outside the plugin"));
        };
        let out = into.join(rel);
        if entry.is_dir() {
            std::fs::create_dir_all(&out).map_err(|e| e.to_string())?;
            continue;
        }
        if let Some(p) = out.parent() {
            std::fs::create_dir_all(p).map_err(|e| e.to_string())?;
        }
        let mut bytes = Vec::new();
        entry.read_to_end(&mut bytes).map_err(|e| e.to_string())?;
        std::fs::write(&out, bytes).map_err(|e| e.to_string())?;
    }
    if into.join("plugin.toml").is_file() {
        return Ok(into.to_path_buf());
    }
    let tops: Vec<PathBuf> = std::fs::read_dir(into)
        .map_err(|e| e.to_string())?
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.file_name().is_some_and(|n| n != "__MACOSX"))
        .collect();
    match tops.as_slice() {
        [one] if one.join("plugin.toml").is_file() => Ok(one.clone()),
        _ => Err("no plugin.toml in it".into()),
    }
}

/// Where an install is unpacked, in the plugins folder, before it's
/// moved into place: `.installing-<pid>`. No plugin id starts so (an id
/// may start with a dot, but not with this), and discovery skips it.
pub(crate) const STAGING: &str = ".installing-";

/// The most an icon may be: far more than any toolbar-sized SVG needs.
const ICON_LIMIT: u64 = 256 * 1024;

/// A plugin's icon or an action's, `None` (the generic icon) unless it's a file inside the
/// plugin's folder once links are followed, and no bigger than `ICON_LIMIT`.
pub(crate) fn read_icon(dir: &Path, icon: &str) -> Option<Vec<u8>> {
    let folder = dir.canonicalize().ok()?;
    let path = dir.join(icon).canonicalize().ok()?;
    if !path.starts_with(&folder) || !path.metadata().ok()?.is_file() {
        return None;
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&path)
        .ok()?
        .take(ICON_LIMIT + 1)
        .read_to_end(&mut bytes)
        .ok()?;
    (bytes.len() as u64 <= ICON_LIMIT).then_some(bytes)
}

/// The turned-off plugins `p` requires (through chains of them), by id;
/// `None` when turning plugins on can't make it load: it, or one it
/// requires, is missing, made for another OxIDE, or broken (its component
/// too, though it's off and wasn't read), or once on, one of them would
/// make an inspection's or action's full id another plugin makes.
fn requires_off(plugins: &[crate::Plugin], p: &crate::Plugin) -> Option<Vec<String>> {
    let mut todo = vec![p.id()];
    let mut seen = std::collections::HashSet::new();
    while let Some(id) = todo.pop() {
        if !seen.insert(id.clone()) {
            continue;
        }
        let q = plugins.iter().find(|q| q.id() == id)?;
        if q.manifest.is_err() || (q.unavailable.is_some() && !q.by_dependency) {
            return None;
        }
        // One that's off had its code left unread: it must be a component
        // for turning it on to help (as discovery would find).
        if q.component.is_none()
            && let Ok(m) = &q.manifest
            && let Some(c) = &m.component
            && crate::host::ComponentBytes::check(&q.dir.join(c)).is_some()
        {
            return None;
        }
        todo.extend(q.depends().0.iter().cloned());
    }
    let off = crate::required_off(plugins, &p.id());
    // Turned on, none of them may clash with another's ids, or one that
    // loads: discovery would refuse one, so it wouldn't help.
    let on: std::collections::HashSet<String> =
        off.iter().cloned().chain(std::iter::once(p.id())).collect();
    (!crate::would_clash(plugins, &on)).then_some(off)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    fn zip_of(path: &Path, files: &[(&str, &str)]) {
        let f = std::fs::File::create(path).unwrap();
        let mut z = zip::ZipWriter::new(f);
        for (name, text) in files {
            z.start_file(*name, zip::write::SimpleFileOptions::default())
                .unwrap();
            z.write_all(text.as_bytes()).unwrap();
        }
        z.finish().unwrap();
    }

    const MANIFEST: &str = "id = \"demo\"\nname = \"Demo\"\nversion = \"1.0.0\"\n";

    /// An icon is read only from inside its plugin's folder, links
    /// followed, and only when it's icon-sized.
    #[cfg(unix)]
    #[test]
    fn an_icon_stays_in_its_folder() {
        let base = std::env::temp_dir().join(format!("oxide-icon-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let dir = base.join("demo");
        std::fs::create_dir_all(dir.join("art")).unwrap();
        std::fs::write(dir.join("art/icon.svg"), "<svg/>").unwrap();
        std::fs::write(base.join("secret.svg"), "secret").unwrap();
        std::os::unix::fs::symlink(base.join("secret.svg"), dir.join("link.svg")).unwrap();
        std::fs::write(dir.join("big.svg"), vec![b' '; ICON_LIMIT as usize + 1]).unwrap();
        assert_eq!(read_icon(&dir, "art/icon.svg").unwrap(), b"<svg/>");
        assert_eq!(read_icon(&dir, "link.svg"), None);
        assert_eq!(read_icon(&dir, "big.svg"), None);
        assert_eq!(read_icon(&dir, "missing.svg"), None);
        let _ = std::fs::remove_dir_all(&base);
    }

    /// The install marker: a token an archive brought (a plugin folder
    /// packed again) is replaced, a file of the plugin's own by that name
    /// is refused before it's overwritten, and one that isn't a short
    /// regular file (a FIFO) isn't waited on.
    #[test]
    fn the_install_marker_is_oxide_s() {
        let base = std::env::temp_dir().join(format!("oxide-mark-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let dir = base.join("plugins");
        let file = base.join("demo.oxideplugin");
        zip_of(&file, &[("plugin.toml", MANIFEST), (INSTALL_MARK, "1-2-3")]);
        install_into(&dir, &file, &|_| true).unwrap();
        let token = read_mark(&dir.join("demo").join(INSTALL_MARK)).unwrap();
        assert!(is_install_token(&token) && token != "1-2-3");
        zip_of(
            &file,
            &[
                (
                    "plugin.toml",
                    "id = \"demo\"\nname = \"Demo\"\nversion = \"2.0.0\"\ncomponent = \".oxide-install\"\n",
                ),
                (INSTALL_MARK, "\0asm the plugin's code"),
            ],
        );
        assert!(
            install_into(&dir, &file, &|_| true)
                .unwrap_err()
                .contains("keeps for itself")
        );
        assert_eq!(read_mark(&dir.join("demo").join(INSTALL_MARK)), Some(token));
        // Too long to be a marker: the manifest's time is used.
        std::fs::write(dir.join("demo").join(INSTALL_MARK), "9".repeat(200)).unwrap();
        assert!(
            install_identity(&dir.join("demo"), "")
                .unwrap()
                .starts_with("written ")
        );
        #[cfg(unix)]
        {
            let mark = dir.join("demo").join(INSTALL_MARK);
            std::fs::remove_file(&mark).unwrap();
            let c = std::ffi::CString::new(mark.to_str().unwrap()).unwrap();
            assert_eq!(unsafe { libc::mkfifo(c.as_ptr(), 0o600) }, 0);
            assert!(
                install_identity(&dir.join("demo"), "")
                    .unwrap()
                    .starts_with("written ")
            );
        }
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A plugin whose folder's name is long and in four-byte characters
    /// (a broken one, whose id is its folder's name) can still be removed:
    /// the folder it's moved aside to fits a file system's 255 bytes.
    #[test]
    fn a_long_id_s_removal_fits_a_name() {
        let dir = std::env::temp_dir().join(format!("oxide-long-id-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let id = "\u{1F600}".repeat(63);
        assert_eq!(id.len(), 252);
        let aside = kept_dir(&dir, &id, "removing");
        assert!(aside.file_name().unwrap().len() <= 255);
        let plugin = dir.join(&id);
        std::fs::create_dir_all(&plugin).unwrap();
        std::fs::write(plugin.join("plugin.toml"), "id = [").unwrap();
        let m = Manager {
            dir: Some(dir.clone()),
            ..Manager::default()
        };
        m.remove(&id, &|_| true).unwrap();
        assert!(!plugin.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// The identity a row carries is read with its manifest, at discovery,
    /// not when the page asks later.
    #[test]
    fn a_row_s_identity_is_read_with_its_manifest() {
        let dir = std::env::temp_dir().join(format!("oxide-row-id-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let plugin = dir.join("demo");
        std::fs::create_dir_all(&plugin).unwrap();
        std::fs::write(plugin.join("plugin.toml"), MANIFEST).unwrap();
        std::fs::write(plugin.join(INSTALL_MARK), "1-1-1").unwrap();
        let found = discover(std::slice::from_ref(&dir), &State::default());
        std::fs::write(plugin.join(INSTALL_MARK), "2-2-2").unwrap();
        assert!(found[0].installed.as_deref().unwrap().starts_with("1-1-1 "));
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A row that paired one install's token with another install's
    /// manifest (a reinstall between the two reads; same id and version,
    /// other text) isn't the install there now: Remove refuses it and
    /// leaves the plugin.
    #[test]
    fn a_row_mixing_two_installs_is_refused() {
        let dir = std::env::temp_dir().join(format!("oxide-row-mix-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let plugin = dir.join("demo");
        std::fs::create_dir_all(&plugin).unwrap();
        std::fs::write(plugin.join("plugin.toml"), MANIFEST).unwrap();
        std::fs::write(plugin.join(INSTALL_MARK), "1-1-1").unwrap();
        let other = format!("{MANIFEST}description = \"another build\"\n");
        let row = install_identity(&plugin, &other);
        assert_ne!(row, install_identity(&plugin, MANIFEST));
        let m = Manager {
            dir: Some(dir.clone()),
            ..Manager::default()
        };
        let err = m
            .remove("demo", &|p: &PluginInfo| p.installed == row)
            .unwrap_err();
        assert_eq!(err, oxide_workbench::plugins_page::CHANGED);
        assert!(plugin.join("plugin.toml").is_file());
        // The row of what's there is removed.
        let now = install_identity(&plugin, MANIFEST);
        m.remove("demo", &|p: &PluginInfo| p.installed == now)
            .unwrap();
        assert!(!plugin.exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// Manifest times before 1970 stay apart: a second either side of it
    /// isn't the same install.
    #[test]
    fn times_before_1970_tell_installs_apart() {
        let dir = std::env::temp_dir().join(format!("oxide-epoch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("plugin.toml"), MANIFEST).unwrap();
        let at = |t: std::time::SystemTime| {
            let f = std::fs::File::options()
                .write(true)
                .open(dir.join("plugin.toml"))
                .unwrap();
            f.set_modified(t).unwrap();
            install_identity(&dir, "").unwrap()
        };
        let s = std::time::Duration::from_secs;
        let e = std::time::UNIX_EPOCH;
        let ids = [at(e - s(2)), at(e - s(1)), at(e + s(1))];
        assert!(ids[0].starts_with("written -2.000000000 "));
        assert_ne!(ids[0], ids[1]);
        assert_ne!(ids[1], ids[2]);
        let _ = std::fs::remove_dir_all(&dir);
    }

    /// A plugin file installs (in a top folder or not), replaces an older
    /// install, and one that would write outside its folder is refused.
    #[test]
    fn plugin_files_install() {
        let base = std::env::temp_dir().join(format!("oxide-install-{}", line!()));
        let _ = std::fs::remove_dir_all(&base);
        std::fs::create_dir_all(&base).unwrap();
        let dir = base.join("plugins");
        let file = base.join("demo.oxideplugin");
        zip_of(
            &file,
            &[("demo/plugin.toml", MANIFEST), ("demo/readme.txt", "hi")],
        );
        assert_eq!(install_into(&dir, &file, &|_| true).unwrap(), "Demo");
        assert!(dir.join("demo/readme.txt").is_file());
        // Again, flat this time: replaces it.
        zip_of(&file, &[("plugin.toml", MANIFEST), ("new.txt", "x")]);
        install_into(&dir, &file, &|_| true).unwrap();
        assert!(dir.join("demo/new.txt").is_file());
        assert!(!dir.join("demo/readme.txt").exists());
        // Outside its folder.
        zip_of(&file, &[("plugin.toml", MANIFEST), ("../escape.txt", "x")]);
        assert!(
            install_into(&dir, &file, &|_| true)
                .unwrap_err()
                .contains("outside")
        );
        assert!(!dir.join("escape.txt").exists() && !base.join("escape.txt").exists());
        // Not a plugin.
        zip_of(&file, &[("other.txt", "x")]);
        assert!(
            install_into(&dir, &file, &|_| true)
                .unwrap_err()
                .contains("plugin.toml")
        );
        // Made for another OxIDE: refused, and the one installed stays.
        crate::manifest::set_oxide_version("0.2.5");
        let future = format!("{MANIFEST}oxide = \">=999\"\n");
        zip_of(&file, &[("plugin.toml", &future), ("future.txt", "x")]);
        assert!(
            install_into(&dir, &file, &|_| true)
                .unwrap_err()
                .contains("needs OxIDE >=999")
        );
        assert!(dir.join("demo/new.txt").is_file());
        // An update needing a plugin that isn't installed: refused, and
        // the one installed stays; with it installed, it goes in.
        let needs = format!("{MANIFEST}depends = [\"base\"]\n");
        zip_of(&file, &[("plugin.toml", &needs), ("needs.txt", "x")]);
        let none = |_: &str| false;
        assert!(
            install_into(&dir, &file, &none)
                .unwrap_err()
                .contains("needs the plugin base")
        );
        assert!(dir.join("demo/new.txt").is_file());
        install_into(&dir, &file, &|id| id == "base").unwrap();
        assert!(dir.join("demo/needs.txt").is_file());
        // One already there for another OxIDE (copied in): listed with
        // the reason, and not loaded.
        std::fs::create_dir_all(dir.join("old")).unwrap();
        std::fs::write(
            dir.join("old/plugin.toml"),
            "id = \"old\"\nname = \"Old\"\nversion = \"1\"\noxide = \"<0.1\"\n",
        )
        .unwrap();
        // An install cut short, unpacked but not moved into place: not
        // discovered, so it can't claim an id.
        std::fs::create_dir_all(dir.join(".installing-1")).unwrap();
        std::fs::create_dir_all(dir.join(".dotted")).unwrap();
        std::fs::write(
            dir.join(".dotted/plugin.toml"),
            "id = \".dotted\"\nname = \"D\"\nversion = \"1\"\n",
        )
        .unwrap();
        std::fs::write(dir.join(".installing-1/plugin.toml"), MANIFEST).unwrap();
        let found = discover(std::slice::from_ref(&dir), &State::default());
        let old = found.iter().find(|p| p.id() == "old").unwrap();
        assert!(!found.iter().any(|p| p.dir.ends_with(".installing-1")));
        // Another folder starting with a dot is a plugin like any (an id
        // may start with one).
        assert!(found.iter().any(|p| p.id() == ".dotted"), "{found:?}");
        std::fs::remove_dir_all(dir.join(".dotted")).unwrap();
        assert!(old.enabled && !old.active());
        let m = Manager {
            dir: Some(dir.clone()),
            ..Manager::default()
        };
        let row = m.list().into_iter().find(|p| p.id == "old").unwrap();
        assert!(row.error.unwrap().contains("needs OxIDE <0.1"));
        m.remove("old", &|_| true).unwrap();
        // Listed, removable, and removed.
        let m = Manager {
            dir: Some(dir.clone()),
            ..Manager::default()
        };
        let list = m.list();
        assert_eq!(list.len(), 1);
        assert!(list[0].removable);
        // Not the install asked about (another window replaced it): kept.
        assert_eq!(
            m.remove("demo", &|p| p.version == "9"),
            Err(oxide_workbench::plugins_page::CHANGED.into())
        );
        assert_eq!(m.list().len(), 1);
        m.remove("demo", &|p| p.version == list[0].version).unwrap();
        assert!(m.list().is_empty());
        // Nothing left aside.
        assert!(
            !std::fs::read_dir(&dir)
                .unwrap()
                .flatten()
                .any(|e| { e.file_name().to_string_lossy().ends_with("-removing") })
        );
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A plugin stopped only by a turned-off plugin it requires names it
    /// (turning it on is the remedy); one that can't load anyway, or that
    /// requires one that can't, doesn't.
    #[test]
    fn only_a_dependency_s_failure_names_what_to_turn_on() {
        let base = std::env::temp_dir().join(format!("oxide-off-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&base);
        let write = |id: &str, extra: &str| {
            std::fs::create_dir_all(base.join(id)).unwrap();
            std::fs::write(
                base.join(id).join("plugin.toml"),
                format!("id = \"{id}\"\nname = \"{id}\"\nversion = \"1\"\n{extra}"),
            )
            .unwrap();
        };
        write("base", "");
        write("child", "depends = [\"base\"]\n");
        write("future", "oxide = \">=999\"\ndepends = [\"base\"]\n");
        // On, but needing one made for another OxIDE that needs one off.
        write("over", "depends = [\"future\"]\n");
        // Off, so their code wasn't read: one's isn't there, one's is.
        write("broken", "component = \"missing.wasm\"\n");
        write("needs-broken", "depends = [\"broken\"]\n");
        write("coded", "component = \"code.wasm\"\n");
        std::fs::write(base.join("coded/code.wasm"), b"\0asm\x0d\x00\x01\x00").unwrap();
        write("needs-coded", "depends = [\"coded\"]\n");
        // Off, and once on, its inspection's full id would be one that
        // loads already: plugin.x.y.z.
        let inspecting = |inner: &str| {
            format!("component = \"code.wasm\"\n[[inspection]]\nid = \"{inner}\"\nname = \"N\"\n")
        };
        write("x.y", &inspecting("z"));
        write("x", &inspecting("y.z"));
        write("needs-x", "depends = [\"x\"]\n");
        for id in ["x.y", "x"] {
            std::fs::write(base.join(id).join("code.wasm"), b"\0asm\x0d\x00\x01\x00").unwrap();
        }
        crate::manifest::set_oxide_version("0.2.5");
        let state = State {
            disabled: ["base", "broken", "coded", "x"].map(String::from).into(),
        };
        let found = discover(std::slice::from_ref(&base), &state);
        let off = |id: &str| requires_off(&found, found.iter().find(|p| p.id() == id).unwrap());
        assert_eq!(off("child").unwrap(), ["base"]);
        assert_eq!(off("base").unwrap(), Vec::<String>::new());
        assert!(off("future").is_none());
        assert!(off("over").is_none());
        assert!(off("needs-broken").is_none(), "its requirement can't load");
        assert!(off("broken").is_none());
        assert_eq!(off("needs-coded").unwrap(), ["coded"]);
        assert!(off("x").is_none(), "its id would clash with x.y's");
        assert!(off("needs-x").is_none(), "what it requires would clash");
        let _ = std::fs::remove_dir_all(&base);
    }

    /// A same-version reinstall landing after Remove's check but before
    /// its move isn't deleted: the moved manifest's time is checked, and
    /// the install put back (D-1797206982).
    #[test]
    fn remove_puts_back_a_reinstall_it_wasn_t_asked_about() {
        let dir = std::env::temp_dir().join(format!("oxide-reinstall-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        let plugin = dir.join("demo");
        std::fs::create_dir_all(&plugin).unwrap();
        std::fs::write(plugin.join("plugin.toml"), MANIFEST).unwrap();
        let m = Manager {
            dir: Some(dir.clone()),
            ..Manager::default()
        };
        let reinstall = |_: &PluginInfo| {
            let f = std::fs::File::options()
                .write(true)
                .open(plugin.join("plugin.toml"))
                .unwrap();
            f.set_modified(std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1))
                .unwrap();
            true
        };
        assert_eq!(
            m.remove("demo", &reinstall).unwrap_err(),
            oxide_workbench::plugins_page::CHANGED
        );
        assert!(plugin.join("plugin.toml").is_file(), "put back");
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
        assert_eq!(left.len(), 1, "nothing left aside");
        // Installed by Install from Disk: its token tells installs apart
        // even within one clock tick.
        std::fs::write(plugin.join(INSTALL_MARK), "first").unwrap();
        let reinstall = |_: &PluginInfo| {
            std::fs::write(plugin.join(INSTALL_MARK), "second").unwrap();
            true
        };
        assert_eq!(
            m.remove("demo", &reinstall).unwrap_err(),
            oxide_workbench::plugins_page::CHANGED
        );
        assert_eq!(
            std::fs::read_to_string(plugin.join(INSTALL_MARK)).unwrap(),
            "second"
        );
        // One whose manifest is broken, unchanged, is removed.
        let broken = dir.join("oxide-broken-remove-test");
        std::fs::create_dir_all(&broken).unwrap();
        std::fs::write(broken.join("plugin.toml"), "id = [").unwrap();
        m.remove("oxide-broken-remove-test", &|_| true).unwrap();
        assert!(!broken.exists());
        let left: Vec<_> = std::fs::read_dir(&dir).unwrap().flatten().collect();
        assert_eq!(left.len(), 1, "nothing left aside");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn summaries() {
        let plugins = discover(&[PathBuf::from("../../plugins")], &State::default());
        let by = |id: &str| summary(plugins.iter().find(|p| p.id() == id).unwrap());
        assert_eq!(by("zig"), "Zig language, with zls");
        assert_eq!(by("text-tools"), "1 inspection · 4 actions");
        assert_eq!(by("rainbow-brackets"), "1 annotator");
    }
}
