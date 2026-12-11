# Canvas performance (design step 4)

The benchmark is `make gfx-bench` in Metallium-kernel (`user/src/gfxbench.rs`, conductor mode `only=18`): each line is one `metallium-gfx` primitive on a 1080 x 2340 canvas (the phone's screen), the mean time of one call and the speed in megapixels a second. On the phone it runs from a build with `FAJITA_ONLY=18 FAJITA_SELFTEST=1` (see Metallium-fajita's `PORT-PLAN.md`); QEMU's CPU is emulated, so only the phone's numbers are real. A frame at 60 Hz has 16.7 ms.

## OnePlus 6T, 2026-12-11 (conductor on whichever core the scheduler gave it; runs vary by about 20 %)

| Primitive | Before (ms) | After (ms) | Change |
|---|---|---|---|
| `fill`, whole screen | 3.1 | 3.2 | (memory bound: about 800 Mpix/s) |
| `fill_blend` 50 %, whole screen | 38.4 | 17.3 | 2.2x |
| `fill_round` r=40 50 %, card | 12.6 | 5.4 | 2.3x |
| `shadow` r=24, card | 95.0 | 11.2 | 8.5x |
| `blit_scaled` 1:1, half screen | 11.9 | 1.0 | 12x |
| `blit_scaled` 1:1, round corners | 12.4 | 1.8 | 6.8x |
| `blit_scaled` down to 3/4, alpha 200 | 15.7 | 6.6 | 2.4x |
| `fill_poly` 800 x 800 quad | 2.0 | 0.09 | 23x |
| `fill_disc` r=200 | 0.11 | 0.07 | |
| a typical frame (gradient, three cards with shadows and text, a rounded blit) | not measured | 30.5 | |

The typical frame is still two frames' worth at 60 Hz when everything is redrawn; the compositor only redraws damaged rectangles, and the blend rows are now limited by memory traffic more than by arithmetic.

## What was changed (all exact: the output is bit for bit what it was)
* `blend`: red and blue in the two 16-bit lanes of one word, `fill_blend` and translucent spans two pixels at a time in a 64-bit word.
* `fill_round`: only the pixels within the radius of a side work out a coverage; the span between is one translucent row.
* `blit_scaled`: the source column of each destination column worked out once a call, not a division a pixel; the identical-size, opaque case is a row copy.
* `shadow`, `shadow_color`: a row that runs straight across all the layers is one pass through tables that compose the layers' steps (each with `blend`'s own rounding); rows that cross a corner are drawn layer by layer as before.
* `fill_poly`: scanline: the edges a sample row crosses cut it into spans and the samples of a span are counted into their pixels (the same 4 x 4 samples and even-odd rule as before).

The tests keep the per-pixel definitions as the reference (`libs/metallium-gfx/src/tests.rs`): hundreds of random rectangles, radii, clips, alphas and polygons, compared word for word.

## Not done, and what is left
* `blend` of a scaled blit (`blit_scaled` down to 3/4 with alpha) is still a blend a pixel with a source lookup: 55 Mpix/s.
* Everything is memory bound on a little core at about 1.6 GB/s for a whole-screen pass: the way to a faster desktop is fewer pixels touched (damage, windows that are opaque are not blended), not faster loops. That is what step 3's presenter and the compositor's damage tracking are for.
* NEON through `core::arch` would need `unsafe` in this workspace (it forbids it now) and is worth trying only for the blend rows.
* `fill_disc`, `line` and text are cheap enough (under 0.1 ms for typical sizes).
