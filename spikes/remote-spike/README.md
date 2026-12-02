# remote-spike

ADR 0023's frame-streaming spike (option A2): OxIDE runs headless where the code is (a Linux container here) and streams its frames to a thin window on the Mac, which sends its input back. Results: D-893.

## Pieces

- **`oxide_render::remote`**: a `Scene` encoded and decoded (layers of quads, glyph sprites and backdrops, and groups), plus the glyph pixels each frame added to the atlases (`TextSystem::encode_uploads` / `decode_uploads`). The client never rasterizes glyphs: it replays the server's uploads at the same texels.
- **`oxide_ui::remote`**: the messages. Input goes one way (resize, mouse, scroll, keys as keystrokes and text, IME text, menu actions, modifiers, a request for the whole frame). Frame headers go the other way (damage, blits, the last input included, paint time). Each message is a length and a body, over TCP.
- **The host's serve mode** (`OXIDE_SERVE=addr`, with `--snapshot out.png` so the app runs headless): it waits for one client, then runs the first window for it. It paints as a live window does (partial damage, scroll blits) and sends what changed, without rendering it. `OXIDE_SERVE_DEBUG=1` prints each frame's damage and contents.
- **`View::remote_key`**: winit's key events can't be made, so the server asks the keymap for the keystroke. If no action takes it, the text is typed.
- **This client:** a retained view that hands each frame's damage, blits, glyphs and scene to its own renderer.

## Running

```sh
# On the Mac
OXIDE_SERVE=127.0.0.1:7878 OXIDE_STATE_DIR=/tmp/state oxide <project> --snapshot /tmp/server.png &
remote-spike 127.0.0.1:7878

# In a Linux container (OxIDE built there; Xvfb and Mesa's software Vulkan for winit and wgpu)
OXIDE_SERVE=0.0.0.0:7878 xvfb-run -a oxide /work --snapshot /out/server.png    # in the container, port published
remote-spike 127.0.0.1:7879                                                      # on the Mac
```

The server's own PNG has no text: the serve loop takes the atlas's uploads to send them, so its own renderer never gets them.

`REMOTE_SCRIPT` drives the client and prints the numbers at the end. Its steps are `click`, `dclick`, `type`, `key`, `scroll:x,y,dy,count`, `action` and `wait`. The client can run headless too (`--snapshot`, with `OXIDE_SNAPSHOT_WAIT` long enough), for a locked screen. Headless, latency is timed to each frame's arrival; the client's own draw and present add up to a frame.

## Not covered

- Secondary windows (Settings, Find in Files), which aren't streamed.
- The native menu bar and its validation.
- The clipboard, file dialogs, drag and drop.
- IME marked text.
- The terminal's raw keys (`key_down`).
- Cursor shapes, the window title, accessibility.
- Surfaces (D-333), which are counted, not sent; none were drawn in these runs.
- More than one project window.
