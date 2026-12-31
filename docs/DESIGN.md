# The graphics stack: design

**A 2D stack first** (decided 2026-12-11). Software rendering runs on QEMU and on real boards with no GPU needed; a board's display driver may draw the same things on its GPU (`metallium-a6xx`). A 3D interface for programs is a later decision.

## What there is
| Layer | Where | Notes |
|---|---|---|
| Display drivers | `Metallium-kernel/user/src/gpu.rs`, and each board's overlay | one framebuffer per tty plus a second one for tty 0; `GPU_FLUSH2`, `GPU_FLIP`, fences, async present (`proto::gpu`) |
| 2D canvas, regions, fonts | `Metallium-kernel/libs/metallium-gfx` | software, `no_std`, no `unsafe`, every primitive clipped |
| Presenting | `metallium-swapchain`, `metallium-surface` (this repository) | used by the window service and the kernel's screen and login code |
| Drawing as data | `metallium-draw`, `metallium-draw-soft` (this repository) | command lists and their software renderer |
| Glass, GPU command words | `metallium-glass`, `metallium-a6xx` (this repository) | the software pane effect; Adreno 2D and 3D words for a board's display driver |
| Toolkit | `metallium_window::ui` in `Metallium-window-service` | widgets, theme, animation |
| Compositor, window manager | `Metallium-window-service` | |

## What the stack is for
1. **One way to present a frame** whatever the board: the compositor and the console ask a `Surface` to be shown and do not know whether it is a flip, a copy, a fence or a bounce through the host.
2. **Damage as a first-class thing**: a frame says what it changed, and everything below sends only that (this is what `metallium-swapchain` already does for two buffers).
3. **A pixel-format and buffer description** shared by the drivers, the compositor and programs (`Xrgb8888` now; the phone's panel takes 24-bit, which its driver converts).
4. **Software drawing that is fast enough on a phone**: the canvas is the part every program uses, so its hot paths (fills, blits, blends, text) are the ones to measure on the real boards.
5. **A command interface a GPU can sit behind**: drawing as a list of commands (fill, blit, blend, glyph run) that the software renderer executes now, and a GPU path could execute later without the callers changing.

## The command list
`metallium-draw` is a list of drawing commands and `metallium-draw-soft` executes it on a canvas, tested to draw exactly what the same direct canvas calls draw. `CommandList::damage` gives the rectangle each command can change and `Frame::diff` compares two frames, so only what differs is drawn again. **Wire form** (`metallium_draw::wire`): a list as bytes (version byte, command count, then tagged commands; text and points inline), decoded strictly and through the recording calls so the list limits apply; images travel by number. A program sends its windows' lists to the window service this way. `Cmd::Mono` is the terminal's monospace face at a percentage of its size. Not yet: glyph runs for atlases.

How fast the canvas is: `docs/PERFORMANCE.md`.

## Migration
`metallium-gfx` is a dependency of the desktop, the toolkit and the kernel's user image, and the build scripts of the boards patch its path. Moving it changes all of those. It moves when it needs to change substantially, in one step with all of them updated; until then this repository depends on it by revision where it needs it, and does not copy it.

## Not here
A font rasteriser with outlines (the toolkit has its typeface), colour management, and anything that needs a kernel change. `metallium-a6xx` builds Adreno 2D and 3D command words; submitting them is the board driver's job.

## Decisions to take later
* Whether `unsafe` is allowed here for SIMD and for turning a mapped buffer into a slice (today callers do that and pass slices).
* A 3D interface for programs (a software Vulkan-like API, or virtio-gpu 3D).
