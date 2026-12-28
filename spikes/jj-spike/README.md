# jj-spike

What an integration of [jj](https://github.com/jj-vcs/jj) could rely on (ADR 0028). It runs the `jj` program, checks how background reads, new files, splitting, undo, conflicts and pushing behave, and times each call on generated repositories.

## Running

It needs `jj` (0.48.0 was used), `git` and a Unix shell:

```sh
cargo run --release -p jj-spike -- "$(which jj)" /tmp/jj-run 1000 20000 100000
```

The second argument is a folder the spike makes and fills; it must not exist yet. The numbers are the repository sizes to time, in files; leave them out for the checks alone. jj's settings go in that folder too, not in yours, and it pushes only to a repository there.

Each check prints `yes` or `NO`; a `NO` means a newer jj behaves differently and the ADR needs another look.

## Results

In [ADR 0028](../../docs/adr/0028-jj.md), with what isn't known.
