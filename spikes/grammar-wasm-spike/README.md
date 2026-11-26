# grammar-wasm-spike

Would language support delivered as plugins slow the editor down? The one
hot path a plugin language would own is its tree-sitter grammar (D-373).
This compares the same grammars compiled natively and to WASM, loaded with
tree-sitter's `wasm` feature (wasmtime 48, as Zed's extensions do), on the
same files.

It's its own Cargo workspace (excluded from the main one): there, Cargo
would turn tree-sitter's `wasm` feature on for the product too. It needs
Rust 1.97+ (wasmtime).

## Running

Build the WASM grammars with the tree-sitter CLI (`npm i tree-sitter-cli@0.27`
in a scratch folder; `tree-sitter build --wasm` downloads a WASI SDK and
wasm-opt into `~/.cache/tree-sitter`):

```sh
cd <tree-sitter-rust-0.24.2> && tree-sitter build --wasm -o /tmp/rust.wasm .
cd <tree-sitter-typescript-0.23.2>/typescript && tree-sitter build --wasm -o /tmp/ts.wasm .
cd spikes/grammar-wasm-spike && cargo build --release
../../target/release/grammar-wasm-spike /tmp/rust.wasm /tmp/ts.wasm <files…>
```

Per file: a full parse (opening it), a reparse after a one-character edit
in its middle (typing; insert and delete alternately), and the highlight
query over the whole tree. The trees and the captures are checked equal.

## Results (M4 Max, 2026-11-26, two runs)

| File | Lines | Open: native | Open: WASM | × | Type: native | Type: WASM | × | Query: both |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| toggle.rs | 201 | 0.35 ms | 0.63–0.68 ms | 1.8–2.0× | 0.008 ms | 0.010–0.011 ms | 1.3–1.4× | 0.25 ms |
| tabs.rs | 1,388 | 2.9 ms | 5.0–5.2 ms | 1.7–1.8× | 0.03 ms | 0.035 ms | 1.1× | 2.0 ms |
| oxide-workbench lib.rs | 12,728 | 28 ms | 48–51 ms | 1.7–1.8× | 0.16 ms | 0.17 ms | 1.0–1.1× | 19.6 ms |
| typebox guard type.d.ts | 152 | 0.27 ms | 0.56–0.72 ms | 2.1–2.7× | 0.02 ms | 0.022 ms | 1.0–1.1× | 0.15 ms |
| @types/babel__traverse | 1,506 | 3.4 ms | 6.8–7.9 ms | 2.0–2.3× | 0.73 ms | 1.2–1.3 ms | 1.7–1.8× | 1.95 ms |
| TypeScript lib.dom.d.ts | 39,429 | 35 ms | 78–84 ms | 2.2–2.4× | 0.54 ms | 0.55 ms | 1.0× | 16.5 ms |

Loading a grammar: 18–32 ms each in WASM (compiling 1.1–1.4 MB of WASM),
0 native. Not measured: memory, and caching compiled modules on disk
(tree-sitter's API compiles each time).
