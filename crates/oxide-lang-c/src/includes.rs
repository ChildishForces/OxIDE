//! Add #include for C++ standard library names (D-511), which clangd
//! doesn't offer here (D-504): `std::vector` at the caret, its header not
//! included yet → `#include <vector>` after the file's last include (or
//! after a header guard or `#pragma once`, else at the top). CLion's "Add
//! #include".

use std::ops::Range;

use oxide_workbench::language::Intention;

/// `std::` names and their headers.
const HEADERS: &[(&str, &str)] = &[
    ("vector", "vector"),
    ("string", "string"),
    ("string_view", "string_view"),
    ("map", "map"),
    ("multimap", "map"),
    ("set", "set"),
    ("multiset", "set"),
    ("unordered_map", "unordered_map"),
    ("unordered_set", "unordered_set"),
    ("array", "array"),
    ("deque", "deque"),
    ("list", "list"),
    ("forward_list", "forward_list"),
    ("queue", "queue"),
    ("priority_queue", "queue"),
    ("stack", "stack"),
    ("pair", "utility"),
    ("move", "utility"),
    ("swap", "utility"),
    ("forward", "utility"),
    ("tuple", "tuple"),
    ("get", "tuple"),
    ("optional", "optional"),
    ("nullopt", "optional"),
    ("variant", "variant"),
    ("visit", "variant"),
    ("any", "any"),
    ("unique_ptr", "memory"),
    ("shared_ptr", "memory"),
    ("weak_ptr", "memory"),
    ("make_unique", "memory"),
    ("make_shared", "memory"),
    ("function", "functional"),
    ("bind", "functional"),
    ("hash", "functional"),
    ("sort", "algorithm"),
    ("find", "algorithm"),
    ("find_if", "algorithm"),
    ("min", "algorithm"),
    ("max", "algorithm"),
    ("reverse", "algorithm"),
    ("transform", "algorithm"),
    ("count", "algorithm"),
    ("copy", "algorithm"),
    ("accumulate", "numeric"),
    ("iota", "numeric"),
    ("cout", "iostream"),
    ("cin", "iostream"),
    ("cerr", "iostream"),
    ("endl", "iostream"),
    ("ifstream", "fstream"),
    ("ofstream", "fstream"),
    ("stringstream", "sstream"),
    ("ostringstream", "sstream"),
    ("istringstream", "sstream"),
    ("thread", "thread"),
    ("mutex", "mutex"),
    ("lock_guard", "mutex"),
    ("unique_lock", "mutex"),
    ("atomic", "atomic"),
    ("condition_variable", "condition_variable"),
    ("chrono", "chrono"),
    ("size_t", "cstddef"),
    ("uint8_t", "cstdint"),
    ("int64_t", "cstdint"),
    ("uint64_t", "cstdint"),
    ("int32_t", "cstdint"),
    ("uint32_t", "cstdint"),
    ("runtime_error", "stdexcept"),
    ("invalid_argument", "stdexcept"),
    ("exception", "exception"),
    ("filesystem", "filesystem"),
    ("regex", "regex"),
    ("span", "span"),
    ("format", "format"),
    ("print", "print"),
    ("ranges", "ranges"),
    ("numeric_limits", "limits"),
    ("initializer_list", "initializer_list"),
];

fn is_word(c: char) -> bool {
    c.is_alphanumeric() || c == '_'
}

/// Where a new include goes: after the last `#include` line, else after a
/// header guard's `#define` or `#pragma once`, else at the start.
fn insert_at(text: &str) -> usize {
    let mut last_include = None;
    let mut guard = None;
    let mut pos = 0;
    for line in text.split_inclusive('\n') {
        let t = line.trim_start();
        if t.starts_with("#include") {
            last_include = Some(pos + line.len());
        } else if guard.is_none() && (t.starts_with("#pragma once") || t.starts_with("#define")) {
            guard = Some(pos + line.len());
        }
        pos += line.len();
    }
    last_include.or(guard).unwrap_or(0)
}

/// "Add #include" at `at`: the `std::` name there, if its header isn't
/// included.
pub fn find(text: &str, at: Range<usize>) -> Vec<Intention> {
    let at = at.start.min(text.len());
    let start = text[..at].rfind(|c: char| !is_word(c)).map_or(0, |i| i + 1);
    let end = text[at..]
        .find(|c: char| !is_word(c))
        .map_or(text.len(), |i| at + i);
    let name = &text[start..end];
    if !text[..start].ends_with("std::") {
        return Vec::new();
    }
    let Some((_, header)) = HEADERS.iter().find(|(n, _)| *n == name) else {
        return Vec::new();
    };
    let line = format!("#include <{header}>");
    if text
        .lines()
        .any(|l| l.trim().replace(' ', "") == line.replace(' ', ""))
    {
        return Vec::new();
    }
    let i = insert_at(text);
    vec![Intention {
        id: "add-include",
        title: format!("Add #include <{header}>"),
        edits: vec![(i..i, format!("{line}\n"))],
        caret: None,
    }]
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxide_workbench::intentions_query::apply;

    #[test]
    fn std_names_get_their_header() {
        let text = "#include <string>\n\nint main() {\n  std::vector<int> v;\n}\n";
        let at = text.find("vector").unwrap() + 2;
        let found = find(text, at..at);
        assert_eq!(found[0].title, "Add #include <vector>");
        assert_eq!(
            apply(text, &found[0].edits),
            "#include <string>\n#include <vector>\n\nint main() {\n  std::vector<int> v;\n}\n"
        );
        let at = text.find("vector").unwrap();
        let t2 = text.replace("<string>", "<vector>");
        assert!(find(&t2, at..at).is_empty(), "included already");
        assert!(find("int vector;", 5..5).is_empty(), "not std::");
        let guarded = "#ifndef A_H\n#define A_H\nstd::string s;\n#endif\n";
        let at = guarded.find("string").unwrap();
        assert_eq!(
            apply(guarded, &find(guarded, at..at)[0].edits),
            "#ifndef A_H\n#define A_H\n#include <string>\nstd::string s;\n#endif\n"
        );
    }
}
