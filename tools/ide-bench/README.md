# IDE benchmarks

What measures the website's [benchmarks](https://oxide-ide.dev/benchmarks): an IDE launched on a
real project, everything it starts counted, until it's quiet and then for a minute at rest. macOS
only.

```sh
tools/ide-bench/prepare.sh 0.3.16 ~/ossido ~/video-vault   # projects, the release, its state
tools/ide-bench/oxide.sh                                   # OxIDE on every project
tools/ide-bench/export.py site/content/benchmarks.json     # medians, into the site
```

- **Leave the Mac alone while it runs**, its display on and unlocked. A run whose window lost the
  front, or whose display slept, is marked and `export.py` doesn't count it.
- Terminal needs Accessibility (System Events brings the window to the front).
- OxIDE is the release's own, in `/private/tmp/bench`, with a state folder of its own: the one you
  use, and its projects, aren't touched.
- `run.sh IDE PROJECT RUN [fresh|reopen]` is one launch, of any of the IDEs. The others need their
  copies of the projects trusted first, and OpenIDEA its app in `/private/tmp/bench`. Take turns
  between them, so none has a quieter machine.
- After an export, set the versions, installed sizes and dates in `site/src/lib/benchmarks.ts`, and
  read the page again: its headings say who came first.
