//! The language's tooling (ADR 0021): what were its profiles, each turning
//! on when it detects its project.

pub mod rust;
/// Cargo's and rustup's commands for the Terminal's completion (S12):
/// the tools' own words, so here with the tooling, though always on.
pub mod shell;
