# Viewers fixture

A project to try OxIDE's viewers on (D-532, D-538): open this folder and open each file. Every file is made by `generate.py` (Python's standard library, macOS's `sips`, Homebrew's `cwebp`); run it again to remake them.

| Folder | What to try |
|---|---|
| `images/` | **Transparency** (the checkerboard): `ring-transparent.png`, `translucent-stripes.png`, `ring.webp`, `icon.ico`. **Fit vs 1:1:** `huge-4000x3000.png` and `tall-200x3000.png` are fitted, and scroll once zoomed in (a grid every 100 px); `tiny-16x16.png` and `one-pixel.png` show at 1:1, then zoom in. **Every format:** PNG, `photo-sized.jpg`, `UPPER-CASE.JPEG` (the extension's case), `photo-sized.gif`, `small.bmp`, ICO, WebP. **Errors:** `broken.png` (a PNG's signature, then junk), `empty.png` (0 bytes) |
| `svg/` | SVG opens as XML with its picture beside it: `logo.svg` (a gradient, strokes), `diagram.svg` (text, opacity), `broken.svg` (an unclosed element) |
| `fonts/` | `Inter-Regular.ttf`, `Inter-Bold.ttf`; `Inter-Family.ttc`, a collection of three faces (Regular, Medium, Bold); `broken.ttf`. Inter is under the SIL Open Font License (`fonts/LICENSE.txt`), copied from `crates/oxide-render/fonts` |
| `archives/` | `sample.zip`, `sample.tar`, `sample.tar.gz`, `sample.tgz`: the same tree (folders five deep, an empty folder, a 293 KB entry, a name in three scripts). Zip's kin by extension: `app.jar`, `sample_pkg-1.0-py3-none-any.whl`, `book.epub`. `many-entries.zip` (1,000 files in 20 folders), `empty.zip`, `broken.zip` |
| `binary/` | The hex view: `every-byte.bin` (0x00 to 0xFF, four times), `mixed.dat` (a header, numbers, ASCII), `no-extension` (binary by its content), `over-4mib.bin` (4.25 MiB, over the view's 4 MiB limit). `actually-text.bin` is text, and should open in the text editor |

Not covered: an OpenType font with CFF outlines (`.otf`); the only fonts in the repo are TrueType.
