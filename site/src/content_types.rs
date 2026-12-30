//! The shapes the site's pages are given: one definition for both sides.
//! ossido reads this file for the TypeScript types (`@ossido-labs/ossido/types`),
//! and the content crate (`crates/content`) compiles it as its own module.

use ossido::Type;

/// A page of the documentation, as a link.
#[Type]
#[derive(Clone, Debug, PartialEq)]
pub struct DocLink {
    pub id: String,
    pub title: String,
    pub summary: String,
}

/// A group of pages, for the sidebar.
#[Type]
#[derive(Clone, Debug, PartialEq)]
pub struct DocGroup {
    pub title: String,
    pub pages: Vec<DocLink>,
}

/// A `##` or `###` heading of a page.
#[Type]
#[derive(Clone, Debug, PartialEq)]
pub struct DocHeading {
    pub level: u8,
    pub text: String,
    pub anchor: String,
}

/// One section of a page, for the search box (`public/search-index.json`).
#[Type]
#[derive(Clone, Debug, PartialEq)]
pub struct SearchEntry {
    /// `/docs/page#anchor`.
    pub href: String,
    pub page: String,
    /// The section's heading (the page's title for its opening).
    pub heading: String,
    /// Its words, Markdown stripped.
    pub text: String,
}

/// The build offered for download (`content/release.json`).
#[Type]
#[derive(Clone, Debug, PartialEq)]
pub struct Release {
    /// `0.2.0`.
    pub version: String,
    /// The day it was published, `YYYY-MM-DD`.
    pub date: String,
    /// The disk image's file name.
    pub file: String,
    /// Where it's downloaded from: a path on this site (`/downloads/…`) or
    /// another host's URL.
    pub url: String,
    /// Bytes.
    pub size: u64,
    pub sha256: String,
    /// `14.0`.
    pub minimum_macos: String,
    /// `Apple Silicon`.
    pub architecture: String,
    /// `alpha`, `beta` or empty for a release.
    pub channel: String,
    /// Signed with a Developer ID, notarized, and the ticket stapled to the
    /// disk image (checked by `cargo xtask site pack`).
    pub notarized: bool,
}
