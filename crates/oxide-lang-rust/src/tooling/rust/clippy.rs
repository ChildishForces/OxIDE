//! Clippy's lints as inspections (D-710): the catalogue from
//! `clippy-lints.tsv` (`tools/rust-lints.py`, from `clippy-driver rustc -W
//! help`), under Rust ▸ Clippy ▸ its groups (style, complexity, perf…);
//! those allowed by default (pedantic, restriction, nursery…) start off.
//! The language's mapping and `#[allow]` serve them (`clippy::name`).

use oxide_workbench::inspections::{InspectionContribution, InspectionDef};

const LINTS: &str = include_str!("clippy-lints.tsv");

/// Clippy's lints whose fixes Code Cleanup applies (machine-applicable).
const CLEANUP: &[&str] = &[
    "clippy::needless_return",
    "clippy::redundant_field_names",
    "clippy::redundant_static_lifetimes",
    "clippy::needless_borrow",
    "clippy::len_zero",
    "clippy::useless_vec",
    "clippy::redundant_closure",
    "clippy::single_char_add_str",
    "clippy::clone_on_copy",
    "clippy::unused_unit",
    "clippy::let_and_return",
    "clippy::needless_borrows_for_generic_args",
    "clippy::redundant_pattern_matching",
    "clippy::manual_range_contains",
    "clippy::bool_comparison",
    "clippy::redundant_clone",
    "clippy::uninlined_format_args",
    "clippy::question_mark",
];

/// Clippy's lints: (tool, name, default, group, meaning).
pub fn lints() -> impl Iterator<Item = crate::inspections::Lint> {
    crate::inspections::parse_lints(LINTS)
}

fn catalogue() -> Vec<InspectionDef> {
    crate::inspections::lint_defs(lints(), "Clippy", CLEANUP)
}

/// The profile's inspection contribution: Clippy's catalogue.
pub fn contribution() -> InspectionContribution {
    InspectionContribution {
        extensions: vec!["rs"],
        catalogue: Some(catalogue),
        ..Default::default()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn clippys_lints_by_group_pedantic_ones_off() {
        let all = catalogue();
        let find = |id: &str| all.iter().find(|d| d.id == id).cloned().unwrap();
        let len = find("clippy::len_zero");
        assert_eq!(len.group, vec!["Rust", "Clippy", "Style"]);
        assert!(len.enabled && len.cleanup && len.as_reported);
        assert!(!find("clippy::unwrap_used").enabled);
        assert!(all.len() > 800);
        assert!(crate::inspections::is_lint("clippy::len_zero"));
    }
}
