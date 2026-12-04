//! JavaScript's and TypeScript's postfix templates (S25, IntelliJ's): an
//! expression then `.if`, `.for`, `.log`… (the platform's postfix
//! completion, `oxide_workbench::postfix`).

use oxide_workbench::postfix::{PostfixContribution, PostfixTemplate};

const fn t(
    key: &'static str,
    description: &'static str,
    template: &'static str,
) -> PostfixTemplate {
    PostfixTemplate {
        key,
        description,
        template,
    }
}

/// IntelliJ's JavaScript templates.
const COMMON: &[PostfixTemplate] = &[
    t("if", "if (expr) {}", "if ($expr) {\n\t$0\n}"),
    t("else", "if (!expr) {}", "if (!$expr) {\n\t$0\n}"),
    t("not", "!expr", "!$expr$0"),
    t(
        "notnull",
        "if (expr != null) {}",
        "if ($expr != null) {\n\t$0\n}",
    ),
    t(
        "null",
        "if (expr == null) {}",
        "if ($expr == null) {\n\t$0\n}",
    ),
    t(
        "undefined",
        "if (expr === undefined) {}",
        "if ($expr === undefined) {\n\t$0\n}",
    ),
    t("return", "return expr", "return $expr;$0"),
    t("log", "console.log(expr)", "console.log($expr);$0"),
    t("throw", "throw expr", "throw $expr;$0"),
    t("const", "const name = expr", "const ${1:name} = $expr;$0"),
    t("let", "let name = expr", "let ${1:name} = $expr;$0"),
    t("var", "var name = expr", "var ${1:name} = $expr;$0"),
    t(
        "for",
        "for (const item of expr) {}",
        "for (const ${1:item} of $expr) {\n\t$0\n}",
    ),
    t(
        "forof",
        "for (const item of expr) {}",
        "for (const ${1:item} of $expr) {\n\t$0\n}",
    ),
    t(
        "forin",
        "for (const key in expr) {}",
        "for (const ${1:key} in $expr) {\n\t$0\n}",
    ),
    t(
        "fori",
        "for (let i = 0; i < expr; i++) {}",
        "for (let ${1:i} = 0; ${1:i} < $expr; ${1:i}++) {\n\t$0\n}",
    ),
    t("while", "while (expr) {}", "while ($expr) {\n\t$0\n}"),
    t("await", "await expr", "await $expr$0"),
    t("par", "(expr)", "($expr)$0"),
    t("arg", "call(expr)", "${1:call}($expr)$0"),
    t("typeof", "typeof expr", "typeof $expr$0"),
    t(
        "instanceof",
        "expr instanceof Type",
        "$expr instanceof ${1:Type}$0",
    ),
    t("spread", "...expr", "...$expr$0"),
];

/// TypeScript's too.
const TYPESCRIPT: &[PostfixTemplate] = &[
    t("as", "expr as Type", "($expr as ${1:Type})$0"),
    t("cast", "<Type>expr", "(<${1:Type}>$expr)$0"),
];

pub fn contributions(js: &[&'static str], ts: &[&'static str]) -> Vec<PostfixContribution> {
    vec![
        PostfixContribution {
            extensions: js.to_vec(),
            templates: COMMON.to_vec(),
        },
        PostfixContribution {
            extensions: ts.to_vec(),
            templates: COMMON.iter().chain(TYPESCRIPT).copied().collect(),
        },
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn templates_expand() {
        let c = contributions(&["js"], &["ts"]);
        let ts = &c[1].templates;
        let t = "  const n = 1;\n  items.fo";
        let items = oxide_workbench::postfix::complete(ts, t, t.len()).unwrap();
        let labels: Vec<&str> = items.iter().map(|i| i.label.as_str()).collect();
        assert_eq!(labels, [".for", ".forof", ".forin", ".fori"]);
        assert_eq!(
            items[0].insert,
            "for (const ${1:item} of items) {\n  \t$0\n  }"
        );
        let t = "x.a";
        let items = oxide_workbench::postfix::complete(ts, t, t.len()).unwrap();
        assert_eq!(
            items.iter().map(|i| i.label.as_str()).collect::<Vec<_>>(),
            [".await", ".arg", ".as"]
        );
    }
}
