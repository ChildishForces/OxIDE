# ADR 0026: A mobile companion for agent sessions

- **Status:** accepted (maintainer, 2026-12-13; D-1797172190, D-1797193778, D-1797193779, D-1797193780). Each choice was the recommended option: direct connections first (1A), TLS 1.3 with pinned P-256 keys (2A), scoped devices with biometrics per act (3A), iOS first on a shared Rust core (4C). The app lives in this repository's `apps/` directory (`apps/ios/`). It ships through the App Store on the maintainer's developer account (maintainer, D-1797172324). Proposed in D-1797171926.
- **Builds on:**
  - ADR 0014 (coding agents over ACP: sessions, modes, permission cards, questions, the chat tab);
  - D-693, D-705, D-777, D-866, D-867 (the MCP server: loopback only, a token per client app, revocation that closes connections, request limits);
  - D-766, D-767 (`oxide-net` and rustls with `ring`, the one TLS stack);
  - D-887 (secrets in the system's store through `keyring`);
  - ADR 0023 (remote environments; its proposed `oxide-remote` helper is a different thing, so this crate is named `oxide-companion`).

## Context

Agent sessions run for minutes to hours, and most of that time the agent is waiting on the user: a permission card (Allow, Reject), a question form, or the end of a turn that needs the next prompt. Today the user has to be at the Mac to answer. The maintainer wants a phone app that:

- lists the open projects' agent sessions and their state (working, waiting for you, done, failed) (since D-1797446961: every recent project's, closed sessions too);
- shows a session's transcript as the chat tab does (messages, tool calls, diffs, the plan, usage);
- answers permission cards and questions, sends prompts, stops a turn, changes model and (safe) modes, and starts a session in a project.

**What makes this dangerous.** An agent session is remote code execution by design: whoever can send it a prompt or approve its tool calls can run commands as the user, read their source and secrets, and push to their repositories. A remote control for it is therefore a remote shell with extra steps, and has to be secured like one. Exposing it to a network turns OxIDE from a local app into a server. Everything below follows from that.

**Prior art, to read before building:** Claude Code's own Remote Control (a session driven from claude.ai or its app, through Anthropic's servers); Happy (an open-source mobile client for Claude Code that relays end-to-end encrypted traffic through its server); Tailscale and WireGuard (device keys, pairing out of band); Apple's Continuity and Signal's device linking (pairing by QR code, keys that never leave the device); Matrix's and Signal's short authentication strings.

## Threat model

What we defend against, and what we don't.

| # | Attacker | Can | Must not be able to |
|---|---|---|---|
| T1 | Anyone on the same network (café Wi-Fi, a compromised router, a hostile LAN device) | See, drop, replay, inject and redirect traffic; scan ports; impersonate OxIDE or the phone | Read anything, send any command, pair, or learn more than "a TLS service listens here" |
| T2 | Anyone on the internet (if a relay or port forward is used) | Same as T1, from anywhere; brute-force at scale | Same as T1; exhaust the host (bounded by limits) |
| T3 | The relay's operator, if there is one (us, or a third party) | See connection metadata (when, how much, which device IDs) | Read content or forge commands (end-to-end encryption and device keys) |
| T4 | Someone who sees the pairing QR code (shoulder surfing, a screen share, a recorded meeting) | Try to pair before the user does | Pair without the user approving the device on the Mac (and comparing a code) |
| T5 | A thief with the unlocked or locked phone | Open the app | Approve a tool call or send a prompt without the owner's biometrics; keep access once the device is revoked from the Mac |
| T6 | Another app or user on the Mac | Connect to the port; read files the user can read | Act as a paired device (keys in the Keychain, not in files); read another user's keys |
| T7 | Malicious content in a session (a prompt injection in a file or web page the agent read) | Put text, links and images in the transcript the phone shows | Load remote content on the phone, open a link without the user seeing its full URL, or approve anything by itself |
| T8 | A compromised dependency or build | Ship code into OxIDE or the app | Ship it unnoticed: dependencies audited and pinned, app and binaries signed (below) |

**Out of scope:** an attacker with the user's macOS account (they can drive OxIDE directly); a jailbroken phone with the app's key unlocked in memory; the agent itself being malicious (ADR 0014's permission model is the defense there, and this design never weakens it).

## Question 1: how the phone reaches the Mac

### A. Direct only: same network or the user's own VPN (recommended first)

OxIDE listens on a TCP port on the interfaces the user picks (Wi-Fi, a Tailscale/WireGuard interface), never on all of them by default. The phone connects directly. Away from home, it works through whatever VPN or overlay network the user already runs (Tailscale is the common case: it gives the phone a stable route to the Mac with its own device authentication underneath ours).

- **For:** no server of ours, no third party sees even metadata, nothing to host or pay for; the smallest attack surface; works today.
- **Against:** away from the LAN it needs the user's VPN; no push notifications (those need a server, Question 4).

### B. Through a relay we host, end-to-end encrypted

Both sides keep an outbound connection to a relay (WebSocket over TLS through `oxide-net`), which forwards opaque frames between paired devices. The device-to-device handshake (Question 2) runs inside, so the relay sees only ciphertext and device IDs.

- **For:** works from anywhere, through NATs and firewalls, with nothing to set up; the relay is also where push notifications would come from.
- **Against:** a hosted service: a domain, servers, uptime, abuse handling, a privacy policy, costs (the same blocker as Settings sync and S20's update host). Metadata (who connects when) is visible to us. A larger, internet-facing surface.

### C. Peer-to-peer with NAT traversal (iroh, QUIC)

`iroh` (Apache-2.0/MIT, pure Rust) dials a device by its public key, punches through NATs, and falls back to relays that see only encrypted QUIC.

- **For:** works from anywhere without a VPN; direct when it can be; relays are stateless and self-hostable.
- **Against:** a large, young dependency on the security path (its own handshake and key format, so the phone's key can't live in the Secure Enclave, Question 2); its default relays are a third party's (n0), so in practice it's B with someone else's servers unless we host our own.

**Recommendation: A now, designed so B can be added later without changing the protocol.** The handshake and the messages are end-to-end between the devices, so a relay would only carry bytes. Whether to host one is a decision with costs the maintainers should make on its own, together with push notifications.

## Question 2: the secure channel

Every option is **mutually authenticated with pinned keys exchanged at pairing**: no passwords, no certificate authorities, no trust on first use. Each paired phone has its own key pair; the Mac has one per installation.

### A. TLS 1.3 with pinned raw public keys, P-256, through rustls (recommended)

rustls (already OxIDE's TLS stack, D-766) in TLS 1.3 only, mutual authentication, each side's key pinned by its SPKI hash (raw public keys, RFC 7250, or self-signed certificates checked only by that hash). Cipher suites: TLS 1.3's AEADs only; key exchange X25519 or P-256 (forward secrecy on every connection).

- **For:** the most audited protocol and implementation available in Rust; no new cryptographic dependency on the Mac. **P-256 ECDSA is what the iPhone's Secure Enclave and Android's StrongBox can hold,** so the phone's private key can be made non-exportable and usable only after Face ID / Touch ID / fingerprint (rustls takes a custom signer, so the handshake's signature is made in the enclave). A stolen phone's key can't be copied off it.
- **Against:** TLS's configuration surface is larger than Noise's; pinned keys need a custom verifier (a small, well-tested piece of code that must reject everything else).

### B. The Noise protocol (`snow`), IK or XX with X25519

- **For:** a small, fixed protocol designed for exactly this (WireGuard uses Noise); simple to reason about; identical over a relay.
- **Against:** `snow` supports only Curve25519/448, which the Secure Enclave and StrongBox can't hold, so the phone's key would be a software key wrapped by the Keychain/Keystore: extractable from a compromised phone. `snow` hasn't had the audits rustls has.

### C. Passwords or tokens over TLS (as the MCP server's bearer tokens)

- **Against, and not recommended:** a token is a secret that can be copied, logged or phished; it doesn't bind to the device. Fine for loopback (D-777), wrong for a network.

**Recommendation: A.** Hardware-held phone keys are the single biggest protection against T5, and only P-256 gives them.

## Question 3: what the phone may do

### A. Scoped devices; dangerous acts need the owner's presence on the phone (recommended)

Each paired device gets **scopes**, chosen when it's approved on the Mac and changeable later (Settings ▸ Tools ▸ Mobile Devices):

| Scope | Allows | Default |
|---|---|---|
| `watch` | the session list, transcripts, diffs, the plan, usage | on |
| `answer` | answer permission cards (Allow once, Reject) and questions | on |
| `prompt` | send prompts, stop a turn, change the model, start a session in an open project (since D-1797940863: or a recent one, which opens) | on |
| `modes` | switch to modes that ask less (Accept Edits) | off |
| `always` | "Allow Always" answers | off |
| `projects` | which projects it sees: all recent (all open, until D-1797446961), or a list | all |

**Never from the phone, whatever its scopes:** Bypass, or any mode that isn't known to keep permission prompts, the IDE's tools, the terminal, file reads or writes beyond what the transcript already shows, run configurations, settings, pairing other devices, changing its own scopes. **Nor driving a session that's already in such a mode:** if the user set Bypass on the Mac, a phone's prompt or answer to that session is refused (`not_allowed`), because a prompt to it would run tools with no approvals. The bridge checks the session's mode **when it hands the act to the agent**, after any queueing, not when the phone signed it or from the mode picker, and the phone shows the session as not controllable while it's in that mode. **Which modes keep approvals is an allowlist in each agent's crate** (a field of `agents::AgentContribution`, D-690): the mode ids, as the agent reports them over ACP, that still ask before running tools. ACP's modes carry only an id, a name and a description, so nothing else can say. A mode the agent's crate doesn't list counts as skipping permissions, so a new or renamed mode fails closed until it's reviewed (D-1797201920). **Since D-1797413971** (maintainer) a phone with `answer` may allow or refuse what an agent asks OxIDE to do through the IDE's tools (run, build, debug, push, open a pull request), one dialog at a time, with all of it shown; it still can't start any of those itself. **Since D-1797419549** (maintainer) a phone with `watch` sees a picture of what a project's Preview window shows, and one with `prompt` may change it (another preview, the device, Light or Dark, Refresh), but not choose another file. **Since D-1797422522** (maintainer) one with `watch` is also shown the project's files that agents open in the editor, as they were then; it can't ask for any other.

**User presence:** every `answer`, `prompt`, `modes` and `always` act is signed by a second phone key that the enclave will use only after a fresh biometric check (iOS `.biometryCurrentSet`, Android `setUserAuthenticationRequired` with no timeout), over the act, the session, the request it answers and a nonce from the Mac. The Mac checks that signature as well as the channel. So even a hijacked channel or an unlocked, stolen phone can't approve anything, and adding a fingerprint to the phone invalidates the key (the device re-pairs). **Since D-1797295529** the iOS app signs acts with the biometric check it made at launch, which lasts until the app quits; the key is unchanged, and the Mac checks every act as before.

- **For:** the phone can do what it's for, and nothing that widens the agent's power beyond what the user grants one card at a time.
- **Against:** a Face ID glance per approval; the maintainers may find it too strict for prompts (it can be relaxed to "within the last N minutes" per device, off by default).

### B. Read-only first, actions later

- **For:** the smallest risk for a first release.
- **Against:** answering cards is the main reason to have the app; read-only lacks it.

### C. Everything the chat tab can do

- **Against, and not recommended:** includes Bypass and Allow Always; a stolen key is a remote shell.

**Recommendation: A.**

## Question 4: the app itself

### A. Native apps with a shared Rust core (recommended)

`oxide-companion-proto` (below) compiled for iOS and Android and bound through UniFFI (Mozilla, MPL-2.0); the UI in SwiftUI and Jetpack Compose. The protocol, the handshake verification, the message types and their validation are the same code on both ends, fuzzed once.

- **For:** one implementation of everything security-sensitive; native UI, notifications, biometrics and key storage; small apps.
- **Against:** two UI codebases (Swift and Kotlin) outside "all Rust"; they're not OxIDE itself, but the maintainers may want a rule for it.

### B. OxIDE's own UI kit ported to iOS and Android

- **For:** all Rust, one UI codebase, OxIDE's look.
- **Against:** the kit, host, IME and accessibility are verified on macOS only (ROADMAP's first open risk); a phone port is a large project before the first screen works.

### C. iOS only, SwiftUI, Rust core (A, one platform first)

- **For:** half the work; macOS-first users likely carry iPhones.
- **Against:** Android users wait.

**Recommendation: C, then A.** iOS first with the shared Rust core, so Android is a UI on the same core. **Where the app's code lives:** this repository's `apps/` directory, `apps/ios/` first (maintainer, D-1797193780). **Its distribution:** the App Store, on the maintainer's developer account (maintainer, D-1797172324).

**Push notifications** ("Claude needs your answer"), which need a server holding APNs/FCM credentials, belong with Question 1's B: they come only with a relay, and their payloads carry nothing but an encrypted blob the app decrypts with its device key (no project names, no prompts, no file names in Apple's or Google's hands).

## The design every option keeps

### Crates (platform crates: they name no agent or tool, D-070)

- **`oxide-companion-proto`:** the wire messages (serde types), their framing and versioning, size limits and validation, the pairing payload, the signed-act format and its verification. No I/O, no threads, `#![forbid(unsafe_code)]`. Shared with the app (Question 4).
- **`oxide-companion`:** the Mac's side. The listener and its connection threads (the UI thread never waits on it, as with language servers); pairing; the device registry; TLS with the pinned-key verifier; rate limits; the audit log. It knows sessions only as the projection the workbench gives it, and hands acts back as events: it never touches `oxide-acp` or the agents directly.
- **The workbench's `companion.rs`:** the bridge. It turns `Agents`' state into the projection (session list, transcript entries, pending cards), applies the phone's acts through the same paths the chat tab's buttons take (so ADR 0014's rules, Local History and Undo all hold), checks scopes again on its side, and draws the pairing dialog and the devices' settings page. `tests/profile_boundary.rs` keeps "claude" and other agents' names out of all three.

### Pairing

1. The user turns on **Settings ▸ Tools ▸ Mobile Devices** (off by default) and clicks **Pair a Device**. Only then does OxIDE listen, and only on the interfaces chosen there.
2. The dialog shows a QR code holding: the Mac's public key hash, the addresses and port, a **single-use 128-bit pairing secret**, and an expiry **two minutes** out. The secret is never written to disk; the dialog closing, the expiry, or one use ends it.
3. The phone scans it and connects. The Mac has no key pinned for it yet, so this is a **pairing connection**: while the dialog is open, the Mac accepts a P-256 client key it doesn't know, the phone still pins the Mac's key from the QR code, and the connection may carry nothing but the pairing exchange. The phone proves knowledge of the secret (the secret keys a MAC over the TLS exporter, RFC 5705, so it's bound to this connection and useless to replay) and sends its two public keys and its name. Any other message, a wrong proof, or the dialog closing ends the connection; no session, transcript or act reaches it before Approve.
4. **The Mac asks:** "Pair *My iPhone*?", with a **six-digit code** derived from both keys and the transcript, shown on both screens to compare (defeats T4: someone who scanned a screen-shared QR code gets a different code, and needs the user to click Approve). Scopes are chosen here.
5. The Mac stores the phone's public keys and scopes; its own private key is in the Keychain (`keyring`, D-887), never in a file. The phone stores the Mac's key hash and its own keys in the Secure Enclave.

Three wrong pairing attempts end the pairing window; there's no pairing without the dialog open.

### Connections

- **TLS 1.3 only**, mutual, pinned; anything else is closed before a byte of the protocol is read. The one exception is a pairing connection (above): only while the pairing dialog is open, only for the pairing exchange, and closed if it sends anything else. No HTTP, so browsers and DNS rebinding can't reach it.
- **Limits** (as D-705): a few devices connected at once; a frame at most 1 MB (a diff larger than that is sent in parts or truncated with a note); per-device rate limits on acts; handshakes from unknown keys throttled per address; a connection idle 5 minutes is closed (the app reconnects).
- **Revocation** from the Mac closes the device's connections at once (as D-777's tokens), and the phone erases its cache on its next contact. A phone that was offline or missed the notice would otherwise only see its handshake refused, which tells it nothing it can trust. So the Mac **keeps a revoked device's channel key** (its fingerprint) and accepts its handshake as a **revoked connection**. The phone has verified the Mac's pinned key by then, so it can trust what comes next. The Mac reads `Hello`, sends `Bye { reason: revoked }`, waits briefly for the phone's acknowledgment (`RevocationReceived`), and closes. Nothing else is read or sent: no session, transcript or act reaches a revoked connection.

  **On the phone**, the notice starts an erasure that survives being interrupted. The app first stores a revocation marker for that Mac, then erases its cached transcripts, then sends `RevocationReceived`. Only after that does it erase its keys for that Mac and the Mac's pin, and last it clears the marker. On every start, before it connects anywhere or shows anything cached, the app finishes any marked erasure. If it was stopped before acknowledging and still has its keys, it may first reconnect once to acknowledge. The cache goes first because it's what a revocation protects.

  **On the Mac**, a revoked device's page has three states: "Revocation pending" (revoked, no notice sent yet: the phone hasn't connected since), "Revocation sent" (the notice went out on a revoked connection, with its date and time; no acknowledgment came, so the phone may have stopped, or may have erased and lost the acknowledgment) and "Revocation received by the phone". None says the phone was wiped: an acknowledgment proves the app got the notice, not what it erased. "Sent" is a resting state, not an error: the phone erases its keys once it acknowledges, so it can't confirm again. The Mac **keeps the key until the user forgets the device**, so a phone that connects late is still told. Forgetting a device that's pending or sent warns that the phone can then only be cleared by the 30-day expiry below. As a backstop the app also expires a Mac's cached transcripts after 30 days without reaching it. It checks that before it shows anything cached, and erases them then, since an app that isn't running (a phone switched off) erases nothing. A thief who keeps the phone offline keeps what was cached (T5), which is why the cache is in protected storage and holds no more than the transcripts the user opened.
- **Auto-off:** listening stops after a chosen time without any device connecting (default 24 h, or "never"), and on the Mac's sleep if the user chooses.

### On the Mac

- **Notice:** a status bar indicator while a device is connected, and a notification when one connects from an address it hasn't used before.
- **Audit log:** every act from a phone (who, when, what, which session, allowed or refused) in `companion-audit.jsonl` in OxIDE's data folder, owner-only, rotated; shown in the devices page.
- **The chat tab shows remote acts** as the transcript's own entries ("Allowed from My iPhone"), so a user back at the Mac sees what happened.
- **Kept off by default** and never turned on by a setting imported from elsewhere (D-903's import skips it), or by an agent through the IDE's tools.

### On the phone

- **App lock:** biometrics to open the app, once per launch (D-1797295529); a privacy cover in the app switcher; screenshots allowed but not of the pairing screen.
- **Content is untrusted (T7):** Markdown is drawn without loading remote images or HTML; a link shows its full URL and asks before opening; code and diffs are text. Nothing in a transcript can trigger an act.
- **Cache:** the session list (names, agents, projects, states; D-1797446961) and opened sessions' transcripts kept only in the app's protected storage (iOS Data Protection Complete, Android's encrypted storage), erased on revocation (the revoked connection's notice, above) or sign-out, and after 30 days without reaching that Mac (checked before anything cached is shown; erasure needs the app to run).

### Engineering safeguards

- **The decoder is fuzzed** (`cargo fuzz` on every message type and the pairing payload) and property-tested; frames are parsed with explicit limits, never `read_to_end`.
- **No generic RPC:** the protocol is a closed set of messages, each mapped by hand to one action of the chat tab. Adding an act is a reviewed change to the proto crate, its scope table, and the audit log.
- **Supply chain:** `cargo deny` (licenses, advisories, duplicate and yanked crates) and `cargo audit` added to PR Checks for the whole workspace; the app's dependencies pinned and the build reproducible; the Mac app's signing as today (ADR 0024).
- **A security review before release:** an external review of the proto crate, the verifier and the pairing flow, and a threat-model check of the finished feature against the table above.

## Milestones (after the decisions)

1. `oxide-companion-proto`: messages, framing, pairing payload, signed acts; fuzz targets; a test client in Rust.
2. `oxide-companion`: listener, rustls with pinned keys, pairing with the code check, the device registry in the Keychain, limits, revocation, the audit log; tests that a wrong key, a replayed pairing secret, an expired QR code, a revoked device, an oversized frame and an unscoped act are each refused.
3. The workbench's bridge, read-only (`watch`): the projection, the devices page, the pairing dialog, the status bar indicator; user docs.
4. Acts: answers, prompts, stop, model and modes, each with its scope and signature check, and the transcript's remote-act entries.
5. The iOS app (Question 4) on the shared core: pairing by camera, Secure Enclave keys, the session list, a transcript, cards and the composer.
6. The security review; then Android, and the relay and notifications if Question 1's B is chosen.

## Risks and open questions

- **The phone's biometric key on every approval** proved too strict in daily use: the maintainer relaxed it to the launch's check (D-1797295529).
- **Sleeping Macs:** a sleeping Mac answers nothing. Keeping it awake while a session works (a power assertion, as `caffeinate`) is useful but drains a laptop; a setting, off by default.
- **ACP churn:** the projection depends on ADR 0014's session model, not on ACP's wire format, so the phone protocol survives ACP's changes.
- **The spike (D-1797173010):** `spikes/companion-spike` connects with rustls's RFC 7250 raw public keys both ways, the phone's signature made by a Secure Enclave key on macOS (median 5.7 ms a connection, 4.6 ms of it the enclave's signature). Two findings:
  - TLS session resumption must be off, or later connections skip the phone's signature and outlive a revocation.
  - On macOS, an unsigned binary can't make an enclave key with an access control, so the biometric-gated key is verified in the signed iOS app.
- **Not yet verified:** the same calls on an iPhone; the biometric-gated key and its prompt; UniFFI's handling of the async parts.
