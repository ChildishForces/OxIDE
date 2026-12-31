# ADR 0030: The caret at rest is the compositor's

- **Status:** proposed (D-1798675579). The maintainer asked for it to be tried; approving the pull request accepts it.
- **Builds on:** native layers for previews (D-347), damage and the retained back buffer (D-047, D-060).

## Context

With a file open, OxIDE's process held about 740 MB on an Apple silicon Mac, whatever the project. About 390 MB of that was the GPU driver's, in 48 or 49 blocks of 8 MB.

They aren't OxIDE's textures or a leak. A program with nothing but Apple's Metal, drawing next to nothing, holds the same: 28 blocks for any render pass and 20 for any copy. The size of the window, how much is drawn, how many passes, and the command queue's length (64 to 4,096) made no difference. The driver lets them go a few seconds after the last frame, and one frame brings them all back.

A blinking caret is a frame every half second, so while the editor had the focus they were never let go.

## Options

- **A. The compositor blinks the caret once the window is at rest (chosen).** No frames, so the memory goes and so does the work of each frame. It's a second way of showing the caret, on macOS only.
- B. The compositor always has the caret. One way of showing it, but it would have to follow every key and every step of a scroll in step with our frames, or be seen to lag the text.
- C. Stop the blink after a while, as some desktops do. Simple, and turned down by the maintainer: the caret should keep blinking.
- D. Smaller or fewer frames. Measured: a render pass over a few pixels costs all 28 blocks.
- E. Leave it.

## Decision

A widget says what blinks (`DrawCx::caret`) and knows nothing more. The tree decides who shows it:

- **Over to the compositor** when nothing but the caret has been drawn for 2 seconds, and only in the blink's off phase, when neither shows it. The caret must have nothing drawn over it.
- **Back to us at any change at all.** `WidgetTree::invalidate` and `scroll_rect`, which every change goes through, take it back first. So while the compositor has it nothing in the window moves, and its layer never has to follow anything.
- **Taken back while it shows,** its layer goes in the same screen update as our frame (`presentsWithTransaction`, as in a live resize). Without that there was a frame with no caret (17 ms).
- **We still keep the time:** each half second the layer is hidden or shown, on the beat our frames would have used. An endless Core Animation could keep the window server drawing at the display's rate; that wasn't measured (the Mac was busy), so the way that can't was chosen.

It's public Core Animation (`CALayer`), not the private class previews need.

## What it costs

- Two ways of showing a caret. The pixel verifiers and snapshots see only ours. The rules for changing hands have unit tests; that the two look the same was checked with screen captures.
- The first frame after a rest gets the driver's memory again, and is presented with a transaction.

## What it doesn't cover

- **Working:** typing, scrolling or anything that animates holds the memory as before.
- **A terminal's block cursor** is drawn under its character, where a layer can't be. It blinks through frames. Its bar and underline cursors are covered.
- **Popups' own windows** (a search field in one) blink through frames.
- **Windows and Linux** blink through frames: whether their drivers do this isn't known.

## Revisit when

- Apple's driver stops holding memory between frames, or another Mac or macOS is found where it doesn't: only the saved work would be left to justify this.
- Something else in an idle window draws on a timer (a spinner that stays): it costs the same.
