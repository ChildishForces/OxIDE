# lore-spike

What an integration of [Lore](https://github.com/EpicGames/lore), Epic Games' version control system, could rely on (ADR 0027). It runs the `lore` program with `--json`, checks how status, staging, committing, conflicts, locks and notifications behave, and times each call on generated repositories.

## Running

It needs `lore` and a `loreserver` (both in [Lore's releases](https://github.com/EpicGames/lore/releases); 0.16.0 was used). **The server's defaults listen on every network interface with no sign-in**, so give it a config folder whose `default.toml` keeps it to this machine:

```toml
[server.quic]
host = "127.0.0.1"
[server.grpc]
host = "127.0.0.1"
[server.http]
host = "127.0.0.1"
[immutable_store.local]
path = "/tmp/lore-store"
[mutable_store.local]
path = "/tmp/lore-store"
```

```sh
loreserver --config <that folder> &
cargo run --release -p lore-spike -- "$(which lore)" lore://127.0.0.1:41337 /tmp/lore-run 1000 20000 100000
```

The third argument is a folder the spike makes and fills; it must not exist yet. The numbers are the repository sizes to time, in files; leave them out for the checks alone. Lore's settings go in that folder too (`HOME`), not in yours.

Each check prints `yes` or `NO`; a `NO` means a newer Lore behaves differently and the ADR needs another look.

## Results

In [ADR 0027](../../docs/adr/0027-version-control-providers.md), with what was checked by hand and what isn't known.
