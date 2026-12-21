#!/usr/bin/env python3
"""Makes the viewers fixture's files (D-538). Python's standard library,
plus macOS's `sips` (JPEG, GIF, BMP, ICO, JPEG 2000), `iconutil` (ICNS), `cwebp` (WebP, Homebrew's
`webp`) and `godot` (its packs). Run from anywhere: `python3 fixtures/viewers/generate.py`."""

import datetime
import io
import math
import os
import plistlib
import shutil
import struct
import subprocess
import tarfile
import tempfile
import zipfile
import zlib

HERE = os.path.dirname(os.path.abspath(__file__))
REPO = os.path.dirname(os.path.dirname(HERE))


def out(*parts):
    p = os.path.join(HERE, *parts)
    os.makedirs(os.path.dirname(p), exist_ok=True)
    return p


# ── Images ──────────────────────────────────────────────────────────────


def png(path, w, h, pixel, alpha=True):
    """A PNG from `pixel(x, y) -> (r, g, b, a)`."""
    channels = 4 if alpha else 3
    rows = bytearray()
    for y in range(h):
        rows.append(0)
        for x in range(w):
            rows.extend(pixel(x, y)[:channels])

    def chunk(kind, data):
        c = kind + data
        return struct.pack(">I", len(data)) + c + struct.pack(">I", zlib.crc32(c))

    ihdr = struct.pack(">IIBBBBB", w, h, 8, 6 if alpha else 2, 0, 0, 0)
    data = b"\x89PNG\r\n\x1a\n" + chunk(b"IHDR", ihdr)
    data += chunk(b"IDAT", zlib.compress(bytes(rows), 9)) + chunk(b"IEND", b"")
    with open(path, "wb") as f:
        f.write(data)


def ring(w, h):
    """A colour wheel ring, transparent around and inside it (the
    checkerboard shows through), soft at its edges."""
    cx, cy, r = w / 2, h / 2, min(w, h) / 2

    def px(x, y):
        dx, dy = x + 0.5 - cx, y + 0.5 - cy
        d = math.hypot(dx, dy) / r
        hue = (math.atan2(dy, dx) / math.tau) % 1.0
        rgb = [int(255 * (0.5 + 0.5 * math.cos(math.tau * (hue - k / 3)))) for k in range(3)]
        a = max(0.0, min(1.0, (1.0 - d) * 20)) * max(0.0, min(1.0, (d - 0.45) * 20))
        return (*rgb, int(255 * a))

    return px


def gradient(w, h):
    """Opaque: a diagonal gradient with a grid every 100 px (to see the
    zoom and the scrolling), and a 1 px border."""

    def px(x, y):
        if x in (0, w - 1) or y in (0, h - 1):
            return (255, 255, 255, 255)
        if x % 100 == 0 or y % 100 == 0:
            return (40, 40, 40, 255)
        return (int(255 * x / w), int(255 * y / h), 160, 255)

    return px


def half_transparent(x, y):
    """Translucent stripes over nothing."""
    a = 64 if (x // 8) % 2 else 192
    return (220, 60, 60, a)


def images():
    png(out("images", "ring-transparent.png"), 256, 256, ring(256, 256))
    png(out("images", "huge-4000x3000.png"), 4000, 3000, gradient(4000, 3000), alpha=False)
    png(out("images", "photo-sized-1200x800.png"), 1200, 800, gradient(1200, 800), alpha=False)
    png(out("images", "tiny-16x16.png"), 16, 16, ring(16, 16))
    png(out("images", "one-pixel.png"), 1, 1, lambda x, y: (0, 200, 120, 255))
    png(out("images", "tall-200x3000.png"), 200, 3000, gradient(200, 3000), alpha=False)
    png(out("images", "translucent-stripes.png"), 320, 200, half_transparent)
    src = out("images", "photo-sized-1200x800.png")
    # BMP is uncompressed: a smaller one (1200x800 would be 2.9 MB).
    png(out("images", "small-400x300.png"), 400, 300, gradient(400, 300), alpha=False)
    subprocess.run(
        ["sips", "-s", "format", "bmp", out("images", "small-400x300.png"), "--out", out("images", "small.bmp")],
        check=True,
        capture_output=True,
    )
    for fmt, ext in [("jpeg", "jpg"), ("gif", "gif")]:
        subprocess.run(
            ["sips", "-s", "format", fmt, src, "--out", out("images", f"photo-sized.{ext}")],
            check=True,
            capture_output=True,
        )
    shutil.copy(out("images", "photo-sized.jpg"), out("images", "UPPER-CASE.JPEG"))
    subprocess.run(
        ["sips", "-s", "format", "ico", out("images", "ring-transparent.png"), "--out", out("images", "icon.ico")],
        check=True,
        capture_output=True,
    )
    subprocess.run(
        ["cwebp", "-quiet", "-q", "85", "-alpha_q", "100", out("images", "ring-transparent.png"), "-o", out("images", "ring.webp")],
        check=True,
    )
    # Broken: a PNG's signature and then nothing that decodes.
    with open(out("images", "broken.png"), "wb") as f:
        f.write(b"\x89PNG\r\n\x1a\n" + b"not really an image\n" * 4)
    # Not an image at all, by its name.
    with open(out("images", "empty.png"), "wb") as f:
        pass


def rows(size, pixel):
    return [pixel(x, y) for y in range(size) for x in range(size)]


def icns_entry(kind, data):
    return kind + struct.pack(">I", len(data) + 8) + data


def packed(plane):
    """Apple's run-length packing of one channel."""
    data, i, n = bytearray(), 0, len(plane)
    literal = bytearray()

    def flush():
        while literal:
            data.append(min(len(literal), 128) - 1)
            data.extend(literal[:128])
            del literal[:128]

    while i < n:
        k = 1
        while i + k < n and k < 130 and plane[i + k] == plane[i]:
            k += 1
        if k >= 3:
            flush()
            data.extend([k + 125, plane[i]])
        else:
            literal.extend(plane[i : i + k])
        i += k
    flush()
    return bytes(data)


def bits(flags):
    return bytes(sum(f << (7 - i) for i, f in enumerate(flags[k : k + 8])) for k in range(0, len(flags), 8))


def classic(size, names):
    """The 1, 4 and 8-bit icons of a size: a red ring with a black edge."""
    px = rows(size, ring(size, size))
    shown = [int(p[3] > 127) for p in px]
    dark = [int(s and p[0] < 128) for s, p in zip(shown, px)]
    four = [15 if d else 3 if s else 0 for d, s in zip(dark, shown)]
    eight = [255 if d else 35 if s else 0 for d, s in zip(dark, shown)]
    return [
        icns_entry(names[0], bits(dark) + bits(shown)),
        icns_entry(names[1], bytes(four[i] << 4 | four[i + 1] for i in range(0, len(four), 2))),
        icns_entry(names[2], bytes(eight)),
    ]


def icons():
    """Apple icon files: iconutil's, and one with every way a picture is
    stored (OxIDE reads each itself)."""
    with tempfile.TemporaryDirectory() as tmp:
        iconset = os.path.join(tmp, "icon.iconset")
        os.mkdir(iconset)
        for size in (16, 32, 128, 256):
            for scale in (1, 2):
                n = size * scale
                name = f"icon_{size}x{size}{'@2x' if scale == 2 else ''}.png"
                png(os.path.join(iconset, name), n, n, ring(n, n))
        subprocess.run(["iconutil", "-c", "icns", iconset, "-o", out("images", "icon.icns")], check=True)

        def file(size):
            p = os.path.join(tmp, f"{size}.png")
            png(p, size, size, ring(size, size))
            return p

        def read(p):
            with open(p, "rb") as f:
                return f.read()

        jp2 = os.path.join(tmp, "256.jp2")
        subprocess.run(
            ["sips", "-s", "format", "jp2", file(256), "--out", jp2], check=True, capture_output=True
        )
        parts = [icns_entry(b"ic08", read(jp2)), icns_entry(b"ic12", read(file(64)))]
        for size, kind, mask, head in [(128, b"it32", b"t8mk", bytes(4)), (48, b"ih32", b"h8mk", b"")]:
            px = rows(size, ring(size, size))
            parts.append(icns_entry(kind, head + b"".join(packed([p[c] for p in px]) for c in range(3))))
            parts.append(icns_entry(mask, bytes(p[3] for p in px)))
        px = [(p[3], *(p[c] * p[3] // 255 for c in range(3))) for p in rows(32, ring(32, 32))]
        parts.append(icns_entry(b"ic05", b"ARGB" + b"".join(packed([p[c] for p in px]) for c in range(4))))
        parts += classic(16, (b"ics#", b"ics4", b"ics8"))
        # The dark look: an icon file of its own inside.
        parts.append(icns_entry(b"\xfd\xd9\x2f\xa8", icns_entry(b"ic11", read(file(32))) + icns_entry(b"ic07", read(file(128)))))
        with open(out("images", "icon-every-kind.icns"), "wb") as f:
            f.write(icns_entry(b"icns", b"".join(parts)))
        with open(out("images", "broken.icns"), "wb") as f:
            f.write(icns_entry(b"icns", icns_entry(b"ic07", b"not really an image\n" * 4)))


# ── SVG (opens as XML with its picture beside it) ───────────────────────

SVG_LOGO = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 200 200" width="200" height="200">
  <defs>
    <linearGradient id="g" x1="0" y1="0" x2="1" y2="1">
      <stop offset="0" stop-color="#ff7a59"/>
      <stop offset="1" stop-color="#7a5cff"/>
    </linearGradient>
  </defs>
  <circle cx="100" cy="100" r="90" fill="url(#g)"/>
  <path d="M60 110 L90 140 L145 70" fill="none" stroke="white" stroke-width="14"
        stroke-linecap="round" stroke-linejoin="round"/>
</svg>
"""

SVG_DIAGRAM = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 480 220" width="480" height="220"
     font-family="sans-serif" font-size="14">
  <rect width="480" height="220" fill="none"/>
  <g stroke="#888" stroke-width="2" fill="none">
    <path d="M150 70 H230"/>
    <path d="M330 70 H400 V140"/>
  </g>
  <g>
    <rect x="30" y="40" width="120" height="60" rx="10" fill="#2d6cdf"/>
    <text x="90" y="75" fill="white" text-anchor="middle">Editor</text>
    <rect x="230" y="40" width="100" height="60" rx="10" fill="#2fa36b"/>
    <text x="280" y="75" fill="white" text-anchor="middle">Server</text>
    <rect x="340" y="140" width="120" height="60" rx="10" fill="#d9822b" opacity="0.8"/>
    <text x="400" y="175" fill="white" text-anchor="middle">Diagnostics</text>
  </g>
</svg>
"""

SVG_BROKEN = """<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 100 100">
  <circle cx="50" cy="50" r="40" fill="teal">
  <!-- the circle is unclosed: what does the preview do with an error? -->
</svg>
"""


def svgs():
    for name, text in [("logo.svg", SVG_LOGO), ("diagram.svg", SVG_DIAGRAM), ("broken.svg", SVG_BROKEN)]:
        with open(out("svg", name), "w") as f:
            f.write(text)


# ── Property lists ──────────────────────────────────────────────────────


def plists():
    """Apple's property lists: the same values in XML and in binary."""
    values = {
        "CFBundleName": "Fixture",
        "CFBundleIdentifier": "com.example.fixture",
        "CFBundleVersion": "42",
        "LSMinimumSystemVersion": "13.0",
        "NSHighResolutionCapable": True,
        "NSHumanReadableCopyright": "Copyright \u00a9 2026 A & B",
        "CFBundleDocumentTypes": [
            {"CFBundleTypeName": "Notes", "CFBundleTypeExtensions": ["note", "txt"], "LSHandlerRank": "Owner"},
            {"CFBundleTypeName": "Pictures", "CFBundleTypeExtensions": ["png"], "LSHandlerRank": "Alternate"},
        ],
        "Settings": {
            "Ratio": 0.75,
            "Retries": 3,
            "Offset": -12,
            "LastOpened": datetime.datetime(2026, 1, 31, 9, 30),
            "Bookmark": bytes(range(64)),
            "Empty": {},
        },
    }
    for name, fmt in [("Info.plist", plistlib.FMT_XML), ("binary.plist", plistlib.FMT_BINARY)]:
        with open(out("plists", name), "wb") as f:
            plistlib.dump(values, f, fmt=fmt, sort_keys=False)
    # Cut short: the hex view.
    with open(out("plists", "binary.plist"), "rb") as f:
        whole = f.read()
    with open(out("plists", "broken.plist"), "wb") as f:
        f.write(whole[:200])


# ── Fonts (Inter, OFL: see fonts/LICENSE.txt) ───────────────────────────

FONTS = os.path.join(REPO, "crates", "oxide-render", "fonts")


def ttc(path, faces):
    """A TrueType collection of `faces` (TTF files): a `ttcf` header, then
    each font with its tables' offsets moved to where they now are."""
    fonts = [open(f, "rb").read() for f in faces]
    head = 12 + 4 * len(fonts)
    body, offsets = bytearray(), []
    for data in fonts:
        base = head + len(body)
        offsets.append(base)
        n = struct.unpack(">H", data[4:6])[0]
        d = bytearray(data)
        for i in range(n):
            at = 12 + 16 * i + 8
            off = struct.unpack(">I", d[at : at + 4])[0]
            d[at : at + 4] = struct.pack(">I", off + base)
        body += d
        body += b"\0" * (-len(body) % 4)
    with open(path, "wb") as f:
        f.write(b"ttcf" + struct.pack(">HHI", 1, 0, len(fonts)))
        f.write(b"".join(struct.pack(">I", o) for o in offsets))
        f.write(body)


def fonts():
    for name in ["Inter-Regular.ttf", "Inter-Bold.ttf"]:
        shutil.copy(os.path.join(FONTS, name), out("fonts", name))
    shutil.copy(os.path.join(FONTS, "LICENSE.txt"), out("fonts", "LICENSE.txt"))
    ttc(out("fonts", "Inter-Family.ttc"), [os.path.join(FONTS, f) for f in ["Inter-Regular.ttf", "Inter-Medium.ttf", "Inter-Bold.ttf"]])
    with open(out("fonts", "broken.ttf"), "wb") as f:
        f.write(b"\0\1\0\0" + b"\xff" * 60)


# ── Archives ────────────────────────────────────────────────────────────

TREE = {
    "README.md": b"# Sample\n\nAn archive to look inside.\n",
    "src/main.rs": b'fn main() {\n    println!("hello");\n}\n',
    "src/lib/util.rs": b"pub fn add(a: i32, b: i32) -> i32 { a + b }\n",
    "src/lib/deep/er/still/file.txt": b"nested five folders down\n",
    "assets/logo.svg": SVG_LOGO.encode(),
    "data/big.bin": bytes((i * 7) % 256 for i in range(300_000)),
    "data/ünicøde 名前.txt": b"a name in three scripts\n",
    "empty/": None,
}


def zips():
    def write_zip(path, tree):
        with zipfile.ZipFile(path, "w", zipfile.ZIP_DEFLATED) as z:
            for name, data in tree.items():
                if data is None:
                    z.writestr(zipfile.ZipInfo(name), b"")
                else:
                    z.writestr(name, data)

    write_zip(out("archives", "sample.zip"), TREE)
    write_zip(
        out("archives", "app.jar"),
        {
            "META-INF/MANIFEST.MF": b"Manifest-Version: 1.0\nMain-Class: app.Main\n",
            "app/Main.class": b"\xca\xfe\xba\xbe" + bytes(200),
            "app/util/Strings.class": b"\xca\xfe\xba\xbe" + bytes(120),
            "app/resources/messages.properties": b"hello=Hello\n",
        },
    )
    write_zip(
        out("archives", "sample_pkg-1.0-py3-none-any.whl"),
        {
            "sample_pkg/__init__.py": b"__version__ = '1.0'\n",
            "sample_pkg-1.0.dist-info/METADATA": b"Name: sample-pkg\nVersion: 1.0\n",
            "sample_pkg-1.0.dist-info/RECORD": b"",
        },
    )
    write_zip(
        out("archives", "book.epub"),
        {
            "mimetype": b"application/epub+zip",
            "META-INF/container.xml": b"<container/>",
            "OEBPS/chapter1.xhtml": b"<html><body><p>One</p></body></html>",
        },
    )
    write_zip(out("archives", "empty.zip"), {})
    # Many entries: a long tree.
    write_zip(
        out("archives", "many-entries.zip"),
        {f"dir{d:02}/file{f:03}.txt": f"{d}/{f}\n".encode() for d in range(20) for f in range(50)},
    )
    with open(out("archives", "broken.zip"), "wb") as f:
        f.write(b"PK\3\4" + b"truncated" * 10)

    def write_tar(path, mode):
        with tarfile.open(path, mode) as t:
            for name, data in TREE.items():
                info = tarfile.TarInfo(name.rstrip("/"))
                if data is None:
                    info.type = tarfile.DIRTYPE
                    t.addfile(info)
                else:
                    info.size = len(data)
                    t.addfile(info, io.BytesIO(data))

    write_tar(out("archives", "sample.tar"), "w")
    write_tar(out("archives", "sample.tar.gz"), "w:gz")
    write_tar(out("archives", "sample.tgz"), "w:gz")


# ── Binary files (the hex view) ─────────────────────────────────────────


PACKS = """extends SceneTree
func _init():
	var key := "00112233445566778899aabbccddeeff".repeat(2)
	for encrypted in [false, true]:
		var p := PCKPacker.new()
		p.pck_start(OS.get_cmdline_user_args()[0 if not encrypted else 1], 32, key, encrypted)
		p.add_file("res://project.binary", "res://a.txt")
		p.add_file("res://icon.svg", "res://icon.svg")
		p.add_file("res://scenes/main.tscn.remap", "res://a.txt")
		p.add_file("res://scenes/levels/h\u00e9ros-1.scn", "res://a.txt")
		p.add_file("res://scripts/player.gdc", "res://a.txt", true)
		p.add_file("res://assets/music/theme.oggvorbisstr", "res://icon.svg")
		p.add_file_removal("res://scenes/old.tscn")
		p.flush()
	quit()
"""


def packs():
    """Godot's packs, written by the engine itself (`godot`, 4.8): one with
    an encrypted file and one a patch removes, one whose list is encrypted."""
    with tempfile.TemporaryDirectory() as tmp:
        for name, text in [
            ("project.godot", "config_version=5\n"),
            ("a.txt", "just some text\n"),
            ("icon.svg", SVG_LOGO),
            ("pack.gd", PACKS),
        ]:
            with open(os.path.join(tmp, name), "w", encoding="utf-8") as f:
                f.write(text)
        made = [out("archives", "game.pck"), out("archives", "encrypted-list.pck")]
        subprocess.run(
            ["godot", "--headless", "--path", tmp, "-s", "pack.gd", "--", *made], check=True, capture_output=True
        )


def binaries():
    with open(out("binary", "every-byte.bin"), "wb") as f:
        f.write(bytes(range(256)) * 4)
    with open(out("binary", "mixed.dat"), "wb") as f:
        f.write(b"HEADER v1\0\0\0" + struct.pack("<IIf", 42, 0xDEADBEEF, 3.14) + b"\0" * 7 + b"some ASCII among the bytes\n\0\xff\xfe")
    # No extension: binary by content.
    with open(out("binary", "no-extension"), "wb") as f:
        f.write(b"\x7fELF\2\1\1\0" + bytes(56) + b"pretend executable\0" * 8)
    # Over the hex view's limit (4 MiB): shows the first 4 MiB.
    with open(out("binary", "over-4mib.bin"), "wb") as f:
        block = bytes((i * 31) % 256 for i in range(4096))
        f.write(block * (4 * 256 + 64))
    # Text that happens to have an unusual extension: should open as text.
    with open(out("binary", "actually-text.bin"), "w") as f:
        f.write("This is plain text in a .bin file.\nIt should open in the text editor.\n")


if __name__ == "__main__":
    images()
    icons()
    svgs()
    plists()
    fonts()
    zips()
    packs()
    binaries()
    print("made", sum(len(f) for _, _, f in os.walk(HERE)), "files in", HERE)
