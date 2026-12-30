# The graphics stack: design

Decided 2026-12-11: **a 2D stack first.** Software rendering, no GPU needed, running on QEMU, the ROCK 3C and the phone as they are today, with an interface that a GPU path can sit behind later. 3D (a software rasteriser, then virtio-gpu 3D and the boards' own GPUs) is a later decision, taken when this layer is done.

## What there is
| Layer | Where | Notes |
|---|---|---|
| Display drivers | `Metallium-kernel/user/src/gpu.rs`, `MetalliumOS-rock3c`, `Metallium-fajita` | one framebuffer per tty plus a second one for tty 0; `GPU_FLUSH2`, `GPU_FLIP`, fences, async present (`proto::gpu`) |
| 2D canvas, regions, fonts | `Metallium-kernel/libs/metallium-gfx` | software, `no_std`, no `unsafe`, every primitive clipped |
| Presenting | `metallium-swapchain`, `metallium-surface` (this repository) | used by the window service and the kernel's console |
| Toolkit | `Eclipse-ui` (retired; the toolkit is Metallium-window-service's `metallium_window::ui`) | widgets, theme, animation |
| Compositor, window manager | `Metallium-window-service` (replaced `Eclipse-shell`, retired) | |

## What the stack is for
1. **One way to present a frame** whatever the board: the compositor and the console ask a `Surface` to be shown and do not know whether it is a flip, a copy, a fence or a bounce through the host.
2. **Damage as a first-class thing**: a frame says what it changed, and everything below sends only that (this is what `metallium-swapchain` already does for two buffers).
3. **A pixel-format and buffer description** shared by the drivers, the compositor and programs (`Xrgb8888` now; the phone's panel takes 24-bit, which its driver converts).
4. **Software drawing that is fast enough on a phone**: the canvas is the part every program uses, so its hot paths (fills, blits, blends, text) are the ones to measure on the real boards.
5. **A command interface a GPU can sit behind**: drawing as a list of commands (fill, blit, blend, glyph run) that the software renderer executes now, and a GPU path could execute later without the callers changing.

## Order of work
1. `metallium-swapchain` (done): the double-buffer bookkeeping, tested on the host.
2. (done 2026-12-11) Eclipse uses it: `flip_frame` is buffer calls and the driver call; Eclipse's own `flip.rs` is gone and its tests live here. Verified on the phone (desktop with the greeter, settings and files programs, touch, no refusal from the driver); not run in QEMU.
3. (done 2026-12-11) `metallium-surface`: the buffer description and the `Presenter` over the three present paths, with the fallbacks (a fence that does not come, a driver that does not flip, a restarted driver). Eclipse uses it; its frame code is `begin_frame`, draw, `end_frame`. The kernel's console presents through it too (`user/src/present.rs`).
4. (done 2026-12-11, first round: see `docs/PERFORMANCE.md`) Measure the canvas on the phone (the display driver's timing build already prints copy and kick times) and on QEMU; fix what shows up first. Possibly SIMD (`core::arch` NEON) behind a safe wrapper in this repository, which is where `unsafe` would have to be allowed (the workspace forbids it now).
5. (done 2026-12-11) The command list (`metallium-draw`) and its software renderer (`metallium-draw-soft`), tested to draw exactly what the same direct canvas calls draw; the toolkit's toggle, slider, header, form rows and text field, and the shell's navigation bar, recents view and start screen record into it, each with a pixel hash taken before the change. `CommandList::damage` gives the rectangle each command can change (tested: 3000 random lists, no changed pixel outside), and `Frame::diff` compares two frames (4000 random pairs, no differing pixel outside); the compositor's `redraw` damages only the diff of the home screen and recents view (a twin-compositor test: the incremental screen equals a full repaint at each of 155 steps, painting about a quarter of the pixels). The status bar and the action center record into it too. **Wire form** (`metallium_draw::wire`, 2026-12-11): a list as bytes (version byte, command count, then tagged commands; text and points inline), decoded strictly and through the recording calls so the list limits apply; images travel by number. In Eclipse's protocol (`LIST_BEGIN`/`LIST_CHUNK`/`LIST_COMMIT`, `Connection::commit_list`) a window can be drawn by a list alongside buffers: the compositor draws the list itself at the window's origin, clipped to the client area, and damages only `Frame::diff` of the old list and the new one; a buffer commit takes the window back to buffers. **Monospace text** (`Cmd::Mono`, wire tag 14, 2026-12-12): the terminal's face at a percentage of its size, drawn as before (every glyph smoothed, the pen one cell at a time) but only for glyphs inside the clip. Not yet: glyph runs for atlases, images in lists (programs have no way to name the compositor's), recents previews of list windows, (Files' folder pages, Settings, Welcome and the terminal use lists on a device; the greeter and the on-screen keyboard record into them and run them on the framebuffer). `Shadow`, `ShadowColor`, `BlitScaled` have no user in the system (the Metro look is flat), only the renderer's test.
6. Migration of `metallium-gfx` here, if wanted (below).

## Migration
`metallium-gfx` is a dependency of the desktop, the toolkit and the kernel's user image, each by git revision of Metallium-kernel, and the build scripts of the boards patch its path. Moving it changes all of those. It moves when step 4 or 5 needs to change it substantially, in one step with all of them updated; until then this repository depends on it by revision where it needs it, and does not copy it.

## Not in the first version
3D (since then `metallium-a6xx` builds Adreno 2D and 3D command words; submitting them is the board driver's job), a font rasteriser with outlines (the toolkit has its typeface), colour management, and anything that needs a kernel change.

## Decisions to take later
* Whether `unsafe` is allowed here for SIMD and for turning a mapped buffer into a slice (today callers do that and pass slices).
* When 3D comes (a software Vulkan-like API, or virtio-gpu 3D).
