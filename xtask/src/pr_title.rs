//! `cargo xtask pr-title TITLE`: checks that a pull request's title is a
//! Conventional Commit's header (D-1153), `type(scope)!: description`, as
//! the PR Title workflow does on every pull request. Release notes are made
//! from the titles (D-1145), and the type groups them.

use crate::Result;

/// The types a title may start with: Conventional Commits' own `feat` and
/// `fix`, and the Angular convention's others.
pub const TYPES: &[&str] = &[
    "feat", "fix", "docs", "style", "refactor", "perf", "test", "build", "ci", "chore", "revert",
];

/// `pr-title TITLE`.
pub fn run(args: &[String]) -> Result {
    let [title] = args else {
        return Err("pr-title takes the title: cargo xtask pr-title \"feat: …\"".into());
    };
    check(title)?;
    println!("{title:?} is a Conventional Commit's header");
    Ok(())
}

/// Whether `title` is `type(scope)!: description`, the scope and `!`
/// optional; says what's wrong if not.
pub fn check(title: &str) -> Result {
    let usage = || {
        format!(
            "the pull request's title {title:?} isn't a Conventional Commit's header: write \
             `type: what a user gets` or `type(scope): …` (`!` before the colon for a breaking \
             change), the type one of {}",
            TYPES.join(", ")
        )
    };
    let (head, description) = title.split_once(": ").ok_or_else(usage)?;
    let head = head.strip_suffix('!').unwrap_or(head);
    let kind = match head.split_once('(') {
        Some((kind, scope)) => {
            let scope = scope.strip_suffix(')').ok_or_else(usage)?;
            let valid = |c: char| c.is_ascii_alphanumeric() || matches!(c, '-' | '_' | '/' | '.');
            if scope.is_empty() || !scope.chars().all(valid) {
                return Err(format!(
                    "{}; the scope {scope:?} should be a word such as `editor` or `lang-rust`",
                    usage()
                ));
            }
            kind
        }
        None => head,
    };
    if !TYPES.contains(&kind) {
        return Err(if TYPES.contains(&kind.to_ascii_lowercase().as_str()) {
            format!("{}; the type is written in lower case", usage())
        } else {
            usage()
        });
    }
    if description.trim().is_empty() || description.starts_with(char::is_whitespace) {
        return Err(format!(
            "{}; the description after `: ` is missing",
            usage()
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::check;

    #[test]
    fn conventional_headers_pass() {
        for title in [
            "feat: the Pull Requests list shows each one's author",
            "fix(editor): the caret no longer jumps on undo",
            "feat(lang-rust)!: Cargo's run configurations take features",
            "chore!: drop the old settings key",
            "ci: check pull requests' formatting, lints, tests and titles",
            "docs(workbench.md): describe the frame",
        ] {
            assert_eq!(check(title), Ok(()), "{title}");
        }
    }

    #[test]
    fn other_titles_fail() {
        for title in [
            "The Pull Requests list shows rounded rows",
            "feature: something",
            "Feat: something",
            "feat:something",
            "feat: ",
            "feat:  two spaces",
            "feat(): empty scope",
            "feat(two words): spaces in the scope",
            "feat(editor: unclosed scope",
            "fix!!: twice",
            "",
        ] {
            assert!(check(title).is_err(), "{title:?} passed");
        }
    }

    #[test]
    fn a_capitalized_type_says_so() {
        assert!(check("Fix: x").unwrap_err().contains("lower case"));
    }
}
