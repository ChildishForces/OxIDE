# Test fixtures

- `text_tools_1_0.wasm`: the Text Tools example plugin (`plugins/text-tools`)
  as built against `oxide:plugin@1.0.0` (commit d5741098, D-380), before it
  took the world `inspector` (1.3). The host's tests load it to prove a 1.0
  component still links and inspects. Apache-2.0, as the repository.
