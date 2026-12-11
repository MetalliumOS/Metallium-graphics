# Metallium-graphics

> Part of [Metallium-OS](https://github.com/MetalliumOS). To build the whole system from one clone: `git clone --recursive https://github.com/MetalliumOS/Metallium-OS`.

The graphics stack of Metallium-OS: everything between the display drivers and the toolkit that is not a driver and not a window manager. Licensed Apache-2.0 OR MIT.

**State: started 2026-12-11. One crate, used by the compositor.** See `docs/DESIGN.md` for what the stack is meant to be and in which order it gets there.

| Crate | What it is | State |
|---|---|---|
| `crates/metallium-swapchain` | Presenting frames with damage: which of two buffers to draw in, what to copy into it first, what to send the display driver (`GPU_FLIP`), and what to do when the driver was restarted. No system calls, host-tested. Extracted from Eclipse's `flip.rs` and `flip_frame`. | working, 8 tests; used by Eclipse's compositor (`eclipse-os`) since 2026-12-11 |

## Where things are today
* `metallium-gfx` (2D canvas, fonts, regions) is in `Metallium-kernel/libs`; every toolkit and the greeter depend on it by git revision. It moves here only when something is gained by it (`docs/DESIGN.md`, *Migration*).
* The display drivers (virtio-gpu 2D, the ROCK 3C's VOP2, the phone's MDP) and the display protocol (`proto::gpu`) stay in the OS and the board repositories: they are drivers.
* The compositor is Eclipse's (`Eclipse-shell`).

## Build and test
```sh
cargo test
```
