# Security policy

## Supported versions

OxIDE is in alpha. Security fixes go into `main` and the next release; older releases aren't patched. Use the latest release (Help ▸ Check for Updates once updates ship) or a build of `main`.

## Reporting a vulnerability

**Please don't open a public issue, discussion or pull request for a vulnerability.** Report it privately through GitHub instead:

1. Go to [OxIDE's private report form](https://github.com/ChildishForces/OxIDE/security/advisories/new) (the repository's **Security** tab ▸ **Report a vulnerability**).
2. Say what's affected (the OxIDE version or commit, macOS version), how to reproduce it, and what an attacker could do with it. A proof of concept helps.

Only the maintainers can see the report. We aim to:

- acknowledge it within **5 working days**;
- tell you whether we accept it, and our plan, within **14 days**;
- fix accepted issues in the next release, and publish a GitHub security advisory crediting you (unless you'd rather not be named) once the fix is out.

Please give us a reasonable time to fix it before you disclose it publicly.

## What's in scope

OxIDE runs code by design: build tools, language servers, debuggers, run configurations, terminals, coding agents and plugins. Those running is not a vulnerability by itself. These are:

- code running, or files changing, **without the user's consent**: for example, opening an untrusted project running something before the user trusts it (see Project Security in the documentation);
- a **plugin escaping its sandbox** (plugins are WASM components without filesystem or network access; see `docs/plugins.md`);
- secrets leaking: tokens, passwords or keys OxIDE keeps (in the keychain) or sends, appearing in logs, diagnostic bundles, crash reports or requests to the wrong host;
- the MCP server or other local endpoints accepting requests from clients that aren't authorized;
- **updates** accepted without a valid signature, or downgraded (ADR 0024);
- memory-safety bugs in OxIDE's own code (its `unsafe` blocks, the vendored C parsers).

Vulnerabilities in a dependency should go to that project first; tell us too if OxIDE needs to update or work around it.
