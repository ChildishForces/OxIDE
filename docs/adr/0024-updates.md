# ADR 0024: Updates: OxIDE's own updater, a signed feed on a host of ours, Stable and EAP

- **Status:** accepted (maintainer, 2026-12-09, D-1129). Each choice was the recommended option: OxIDE's own updater in Rust (A1), a static host of ours (B1), Stable and EAP channels (C1), full downloads first and patches after (D1).
- **Builds on:** D-375 (the signed, notarized app and DMG), D-1104 and D-1110 (CI builds the DMG when a release is published), D-1115 (a release's tag sets the version), D-1118 (release candidates), D-582 (updates and distribution are the last stage, S20), D-766 and D-767 (`oxide-net`, the one HTTP client).

## Context

S20 covers update checks, patch updates and What's New (D-582). How it works now:

- **Releases:** publishing a GitHub Release builds `OxIDE-<version>.dmg` on CI, signed with the Developer ID certificate (team `TRC45844K7`), notarized and stapled, and attaches it to the release. Release candidates (`0.3.0-rc.1`) are signed but not notarized, and are only kept as a run's artifact.
- **Size:** `OxIDE.app` is 189 MB and the DMG 98 MB (0.2.1, measured).
- **Updating:** users download a new DMG and copy the app over the old one. The read-me says there's no auto-update (D-375).

IntelliJ's behavior, which is the reference:

- it checks automatically, at start and once a day (Settings ▸ Appearance & Behavior ▸ System Settings ▸ Updates: a switch, the channel, Check Now, the last check, the current version);
- **Check for Updates…** is in the app menu on macOS;
- a notification says a new version is available. Its dialog shows the release notes and the download's size, and offers **Update and Restart**, **Ignore This Update** and **Remind Me Later**;
- a patch is downloaded when one exists for the installed build, else the whole IDE;
- after an update, **What's New** opens once in an editor tab.

## Choices

### A. How an update is installed

- **A1. OxIDE's own updater, in Rust (chosen).** It checks a feed through `oxide-net`, downloads, verifies, stages the new app beside the old one, and swaps them when OxIDE restarts. The UI is OxIDE's own, and the same code serves Windows and Linux when they come.
- A2. Sparkle 2: a proven macOS updater with delta updates. But it's an Objective-C framework (a C dependency needing its own decision), it's Mac-only, and its UI isn't OxIDE's.
- A3. Notify only: open the DMG's download in the browser. Not what IntelliJ does.

### B. Where the feed and downloads live

- **B1. A static host of ours (chosen):** object storage under a domain of the maintainer's. CI uploads each feed and archive there. Clients know only the feed's URL, so the storage behind it can move. Cloudflare R2 is recommended because it has no egress fees: each full update is about 100 MB a user.
- B2. GitHub Releases. The downloads must be public, so either the repository or a separate releases repository would have to be public.
- B3. The website (`oxide-site`). That would tie updates to the site's deployments.

### C. Channels

- **C1. Stable and EAP (chosen),** as JetBrains has them. EAP is the release candidates, so they must be notarized from now on (superseding that part of D-1118). The EAP feed also lists each stable release, so an EAP user never sits behind Stable.
- C2. Stable only. C3. Stable, EAP and nightly builds of `phase-5`.

### D. Download size

- **D1. Full downloads first, patches after (chosen).** The feed's format has room for patches from the start. CI adds patches from the last two or three versions as a later item in S20.
- D2. Patches from the start. D3. Full downloads only, ever.

## Design

### The feed

- **Where:** `https://<host>/updates/<channel>.json`, one file per channel (`stable`, `eap`), with its signature beside it (`<channel>.json.sig`). The host is compiled in. `OXIDE_UPDATE_FEED` overrides it for tests and verifiers.
- **What's in it:** the newest releases first, newest twenty kept. For each release:
  - `version` (semver, with a prerelease for EAP), the date;
  - `notes`: the release notes as Markdown;
  - `artifacts`: one per platform (`macos-aarch64`, later `windows-x86_64` and `linux-x86_64`). Each has `kind` (`full`, or `patch` with `from`), `url`, `size`, `sha256` and `min_os` (the oldest OS version it runs on; per artifact, as each platform has its own, D-1130).
- **Signature:** the feed is signed with Ed25519, using a key of OxIDE's. The public key is compiled into the app, and `ring` (already a dependency) verifies the signature. Each archive's SHA-256 is inside the signed feed, so the feed's signature covers every download.
- **Key rotation:** the app holds a list of public keys (`oxide_update::PUBLIC_KEYS`) and accepts a feed signed by any of them. A new key is added beside the old one for a release or more before the feeds are signed with it, then the old one is dropped (D-1130: simpler than a feed naming its next key, and as safe).

### Checking

- **What's compared:** a release's version is compared with the running app's (`semver`), on the selected channel. A downgrade is never offered. Switching from EAP to Stable waits for a stable release newer than the installed one.
- **When:**
  - at start, a minute after the first window draws, so the check never delays startup;
  - then every 24 hours while OxIDE runs;
  - **Check for Updates…** and **Check Now** check at once.
- **On a worker, through `oxide-net`:** the request is a plain GET. It sends no identifier, user name or project: only a generic User-Agent.
- **Offline mode and the switch:** with offline mode on, or the automatic check turned off, no check is made except one the user asks for.

### The UI (workbench, as IntelliJ's)

- **Settings ▸ Appearance & Behavior ▸ System Settings ▸ Updates:** **Check IDE updates for** (on, with the channel Stable or Early Access Program), **Check Now**, the last check's time and result, and the current version and build.
- **The menu:** **OxIDE ▸ Check for Updates…** on macOS (Help ▸ on Windows and Linux). **Help ▸ What's New in OxIDE**.
- **The notification:** "OxIDE 0.3.0 is available", with **Update…** and **Ignore This Update**.
- **The dialog:** the new version, its release notes (Markdown, through the documentation view), and the download's size, with:
  - **Update and Restart:** downloads with progress as a background task, then restarts;
  - **Download:** downloads now and installs at the next quit;
  - **Ignore This Update:** remembered until a newer one;
  - **Remind Me Later.**
- **After an update:** the first start opens **What's New in OxIDE 0.3.0** in an editor tab, once. Help ▸ What's New opens it again.

### Installing on macOS

1. **Download** into `~/Library/Caches/OxIDE/updates/<version>/`, resumable, then check the size and the SHA-256 against the signed feed.
2. **Archive:** the notarized and stapled `OxIDE.app`, as `.tar.gz`. The `tar` and `flate2` crates (both already dependencies, `flate2` on the pure-Rust `miniz_oxide`) unpack it, keeping symlinks and modes. Measured on 0.2.1 (D-1130): 77.4 MB (the DMG is 84.5 MB), packed in 3.4 s, unpacked in 0.5 s. Whether `.tar.xz` is worth its unpacking time gets measured with the installer.
3. **Stage:** unpack into a hidden folder beside the installed app (`/Applications/.OxIDE-update-<version>/`), on the same volume, so the swap is a rename.
4. **Verify the staged app:**
   - its code signature is valid (`SecStaticCodeCheckValidity`, through the Security framework's bindings);
   - it satisfies the requirement `anchor apple generic and certificate leaf[subject.OU] = "TRC45844K7"`;
   - its `CFBundleShortVersionString` is the feed's version.

   A file downloaded by OxIDE's own client gets no quarantine flag, so Gatekeeper won't check it at launch. This check takes Gatekeeper's place. Together with the feed's signature, it means that a stolen feed key alone, or a compromised host alone, can't install anything.
5. **Swap at quit:**
   - the running app quits normally, autosaving as it always does (D-076);
   - before exiting, it starts the staged app with `--finish-update <installed path> <pid>`;
   - the staged app waits for that process to exit, renames the old bundle to the staging folder, renames itself into the installed path, and relaunches from there with the projects that were open;
   - the old bundle is deleted on the next start;
   - if the rename fails, the old bundle is put back and the failure shown.
6. **When the app can't be swapped:**
   - its folder isn't writable (a standard user and `/Applications`);
   - it runs translocated, from the DMG or a quarantined Downloads folder;
   - it lives inside another bundle.

   In each case, the dialog says why and offers **Download** (the DMG in the browser) instead. An administrator prompt to swap anyway comes later, if testers need it.

### Patches (later in S20)

- **Making them:** CI diffs the new bundle against each of the last two or three releases (stored on the host), file by file: changed files as binary diffs (`qbsdiff`, MIT, or a measured alternative), plus added and removed files. A patch is an archive of those, listed in the feed as `kind = "patch"`, `from = "<version>"`.
- **Applying one:** the client applies it to a copy of the installed bundle, then verifies the result exactly as a full download (step 4). If anything fails, it falls back to the full archive.

### Release notes and publishing (CI)

- **Release notes:** `docs/releases/<version>.md`, written with each release. CI fails a release that has none. A release candidate uses its version's file, which may still be a draft.
- **`macos-dmg.yml`:** after notarizing, it also:
  - makes `OxIDE-<version>-macos-aarch64.tar.gz` from the stapled app (`cargo xtask app`'s `archive` step, D-1130, which unpacks it again and checks the copy's signature);
  - uploads it to the host;
  - adds the release to `stable.json` and `eap.json` (read from the host, the new release put first, the newest twenty kept);
  - signs both feeds and uploads them, the signature first, then the feed.
- **`macos-rc.yml`:** notarizes and publishes to `eap.json` only.
- **Adding and signing:** `cargo xtask feed add` adds a release's download to a feed, and `cargo xtask feed sign` signs it with the key in the `UPDATE_SIGNING_KEY` secret (D-1130).
- **The other secrets:** the storage's credentials.
- **The key:** made once by the maintainer (`cargo xtask update-key generate`), kept in their password manager and in the secret. Its public half goes into the source.

### Where the code lives

- **`oxide-update`, a new platform crate:** the feed's format, signature checking, version comparison (these three done, D-1130), downloading (through `oxide-net`), unpacking, staging, verifying, and the platform's swap behind `cfg` (a `platform` module, with no-ops elsewhere). It names no language or tool.
- **`oxide-workbench`:** the settings page, the actions, the notification, the dialog and the What's New tab.
- **`oxide-app`:** `--finish-update`, the relaunch, and deleting the old bundle.

## What's needed from the maintainer

- **The host:** the storage account and bucket, the domain (for example `updates.<site's domain>`), and credentials for CI.
- **The signing key:** made and stored by the maintainer, then set as a repository secret.

Building the feed, the checks and the UI can go ahead without these, testing against a local feed (`OXIDE_UPDATE_FEED`). Publishing waits for them.

## Revisit

- An administrator prompt to update an app in a folder the user can't write.
- Windows and Linux installs, with their ports and packaging (the roadmap's platform items).
- Plugin updates (the roadmap's Low item) could share the feed's format and signing.
