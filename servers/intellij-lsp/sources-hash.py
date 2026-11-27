"""The hash of the plugin's sources (D-463): SHA-256 over each file under
src/, in path order, as `<relative path>\n<contents>`. oxide-lang-java's
test computes the same to know dist/oxide-lsp.jar is current."""
import hashlib, os, sys

root = os.path.join(sys.argv[1], "src")
h = hashlib.sha256()
files = []
for d, _, names in os.walk(root):
    for n in names:
        files.append(os.path.relpath(os.path.join(d, n), root).replace(os.sep, "/"))
for rel in sorted(files):
    h.update(rel.encode() + b"\n")
    with open(os.path.join(root, rel), "rb") as f:
        h.update(f.read())
print(h.hexdigest())
