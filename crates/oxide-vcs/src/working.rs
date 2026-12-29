//! The current change ([`Repository::working_change`]), in a system whose
//! working files are always part of one (ADR 0028): nothing is committed,
//! a change is described and a new one started on it.
//!
//! In such a repository [`Revision::Current`] is the change before the
//! current one, so a status is the current change's files.
//! [`Repository::commit`], and [`PartialCommits`], split: what they're
//! given becomes a change of its own before the current one, which keeps
//! the rest and its description.
//!
//! [`Repository::working_change`]: crate::Repository::working_change
//! [`Repository::commit`]: crate::Repository::commit
//! [`PartialCommits`]: crate::PartialCommits
//! [`Revision::Current`]: crate::Revision::Current

use std::path::PathBuf;

/// The change the working files are in.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Change {
    /// Stays the same while the change is rewritten.
    pub id: String,
    /// No line end after the last line; empty when it has none yet.
    pub description: String,
    /// What it was started on: several for a merge.
    pub parents: Vec<Parent>,
}

/// A change another was started on.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Parent {
    /// A name [`Revision::Id`](crate::Revision::Id) takes.
    pub id: String,
    pub description: String,
    /// The system won't rewrite it: others may have it already.
    pub fixed: bool,
}

/// Some of the current change.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Part {
    /// Files (absolute) as they are on disk.
    pub whole: Vec<PathBuf>,
    /// Files with only some of their changes: the text each has with them.
    pub texts: Vec<(PathBuf, Vec<u8>)>,
}

impl Change {
    /// Its id, short enough to show.
    pub fn short_id(&self) -> &str {
        self.id.get(..8).unwrap_or(&self.id)
    }

    /// The change before this one, if this one can be squashed into it.
    pub fn squashes_into(&self) -> Result<&Parent, String> {
        match self.parents.as_slice() {
            [one] if !one.fixed => Ok(one),
            [_] => Err("The change before this one can't be rewritten".into()),
            [] => Err("There's no change before this one".into()),
            _ => Err("A merge can't be squashed: it has several changes before it".into()),
        }
    }
}

impl Parent {
    /// Its description once all of a change described as `other` is in it:
    /// its own, then the other's.
    pub fn described_with(&self, other: &str) -> String {
        match (self.description.trim_end(), other.trim_end()) {
            (own, "") => own.to_string(),
            ("", other) => other.to_string(),
            (own, other) if own == other => own.to_string(),
            (own, other) => format!("{own}\n\n{other}"),
        }
    }
}

/// What a system with a current change does with it. Never called on the UI
/// thread.
pub trait WorkingChange {
    fn current(&self) -> Result<Change, String>;

    /// Give the current change this description, in place of its own.
    fn describe(&self, description: &str) -> Result<(), String>;

    /// Give the current change this description, and start a new, empty one
    /// on it.
    fn start_new(&self, description: &str) -> Result<(), String>;

    /// Move `part` of the current change (`None`: all of it) into the one
    /// before it, which gets this description. What's left stays in the
    /// current change, with its own. The working files aren't touched.
    fn squash(&self, part: Option<&Part>, description: &str) -> Result<(), String>;
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn squashing() {
        let parent = |description: &str, fixed| Parent {
            id: "p".into(),
            description: description.into(),
            fixed,
        };
        let mut change = Change {
            id: "kkmpptxzrspx".into(),
            ..Default::default()
        };
        assert_eq!(change.short_id(), "kkmpptxz");
        assert!(change.squashes_into().is_err());
        change.parents = vec![parent("One", true)];
        assert!(change.squashes_into().unwrap_err().contains("rewritten"));
        change.parents = vec![parent("One", false)];
        let into = change.squashes_into().unwrap();
        assert_eq!(into.described_with("Two\n"), "One\n\nTwo");
        assert_eq!(into.described_with("One"), "One");
        assert_eq!(into.described_with(""), "One");
        assert_eq!(parent("", false).described_with("Two"), "Two");
        change.parents.push(parent("Three", false));
        assert!(change.squashes_into().unwrap_err().contains("merge"));
    }
}
