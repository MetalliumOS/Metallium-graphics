# Metallium-graphics

> Part of [Metallium-OS](https://github.com/MetalliumOS). To build the whole system from one clone: `git clone --recursive https://github.com/MetalliumOS/Metallium-OS`.

The graphics stack of Metallium-OS: everything between the display drivers and the toolkit that is not a driver and not a window manager. Licensed Apache-2.0 OR MIT.

**State: started 2026-12-11. Four crates; two used by the compositor.** See `docs/DESIGN.md` for what the stack is meant to be and in which order it gets there.

| Crate | What it is | State |
|---|---|---|
| `crates/metallium-surface` | A pixel buffer's description (size, row length, format, checked) and the `Presenter`: one interface over the driver's three ways of taking a frame (flush, asynchronous flush with a fence, flip between two buffers), with the fallbacks between them. The protocol numbers and the calls are the caller's (`Proto`, `Transport`), so a test plays the driver. | working, 9 tests; used by Eclipse's compositor |
| `crates/metallium-swapchain` | Presenting frames with damage: which of two buffers to draw in, what to copy into it first, what to send the display driver (`GPU_FLIP`), and what to do when the driver was restarted. No system calls, host-tested. Extracted from Eclipse's `flip.rs` and `flip_frame`. | working, 8 tests; used by Eclipse's compositor (`eclipse-os`) since 2026-12-11 |
| `crates/metallium-draw` | Drawing as data: a `CommandList` of fills, blends, rounded fills, gradients, shadows, blits (by `ImageId`), text (a typeface's, or the monospace face at a percentage of its size), polygons, lines, discs and clips, with limits on size, `damage`: the rectangle each command can change (conservative, cut by the list's own clips), `Frame::diff`: what to draw again when one frame replaces another, and `wire`: a list as bytes for a program to send (strict `decode` of untrusted bytes, no images in version 1). Describes, never draws. | working, 10 tests; used by Eclipse's toolkit and shell (toggle, slider, header, form rows, text field, nav bar, recents view, start screen, status bar, action center), by the compositor's damage, and for windows that program draw with lists |
| `crates/metallium-draw-soft` | Executes a command list on a `metallium-gfx` canvas, one command to one canvas call, and the measure of how far its text reaches. `render_at` draws a list at an origin (a window's list where the window is). Brings absurd numbers (huge rectangles, points, radii, opacities, shadow counts, text scales) inside limits first. | working, 25 tests: output equals the same direct calls word for word; 3000 random lists, every changed pixel inside the damage; 4000 random frame pairs, every differing pixel inside the diff; 4000 lists through the wire and back, same pixels; every cut-off message refused; corrupted messages never panic; a list at an offset is the same picture and stays in its clip; monospace text equals the direct call, stays in its clip and is measured where it is drawn |
| `metallium-a6xx` | Command streams for Qualcomm Adreno A6xx GPUs: the packet headers, a command buffer, the 2D engine's solid fill and copy, and the arithmetic for drawing into a buffer whose rows are not a multiple of 64 bytes apart (the phone screen's). Touches no hardware: a board's driver gives it GPU addresses and puts what it returns on its ring. Register numbers from Mesa (MIT) | working, 8 tests: header parity against its definition and hand-worked values; the fill and copy lists field by field; bad arguments refused and nothing written; every row grouping of three strides, 140 start rows and 70 heights addresses each pixel it should exactly once. Run on a OnePlus 6T: the same pixels as the driver's own code it replaced |

## Where things are today
* `metallium-gfx` (2D canvas, fonts, regions) is in `Metallium-kernel/libs`; every toolkit and the greeter depend on it by git revision. It moves here only when something is gained by it (`docs/DESIGN.md`, *Migration*).
* The display drivers (virtio-gpu 2D, the ROCK 3C's VOP2, the phone's MDP) and the display protocol (`proto::gpu`) stay in the OS and the board repositories: they are drivers.
* The compositor is Eclipse's (`Eclipse-shell`).

## Build and test
```sh
cargo test
```
