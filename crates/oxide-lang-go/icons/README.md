# Icons

`go.svg`: OxIDE's own (D-410), in IntelliJ's New UI file-type style (a
rounded square with a 1 px outline): Go's blue (`#00ADD8`) with the speed
lines of Go's logo. IntelliJ Community has no Go icon (GoLand's is
GoLand's), and the gopher isn't used.


## From the go tooling (ADR 0021)

# Icons

`goModules.svg`: OxIDE's own (D-418), the Go Modules tool window's stripe
icon in IntelliJ's New UI tool-window style (16 px, a 1 px `#CED0D6`
outline): a module's box with two of Go's speed lines. GoLand's own icons
are GoLand's and aren't used.

## From OpenIDEA (D-1128)

`goMod.svg` (go.mod), `goWork.svg` (go.work) and `lock.svg` (go.sum, go.work.sum): OpenIDEA's file-type icons, from
[`src/ui/openidea/fileTypes`](https://github.com/l0ng-ai/openidea/tree/main/src/ui/openidea/fileTypes)
at commit `edda9621897375c78131f50f4facaa5a90ff7b80`, OpenIDEA's own drawings
in IntelliJ's New UI style; they reuse the page outline of IntelliJ's expui `fileTypes/h.svg`, as OpenIDEA modified it. Apache License 2.0 (`LICENSE-openidea.txt`, with
OpenIDEA's `NOTICE-openidea.txt`). **Modified:** renamed (the `_dark`
suffix dropped; each file is the dark variant); contents unchanged.

`goTest.svg` (`*_test.go`): `go.svg` with the test badge of OpenIDEA's
`goTest` (a scaled copy of IntelliJ's Apache-2.0 expui `nodes/test.svg`,
as OpenIDEA made it) over its lower right. OpenIDEA's own `goTest` is a
gopher, which OxIDE doesn't use (D-410, D-1128).
