# Provenance

Everything in this repository is written from scratch for MetalliumOS. The first crate (`metallium-swapchain`) is extracted from code of the same author in Eclipse-shell (a retired desktop of the project, its repository since removed) (`crates/eclipse-os/src/flip.rs` and `flip_frame`, Apache-2.0 OR MIT), generalised and given its own tests.

## `metallium-a6xx`

Command streams for Adreno A6xx GPUs. The packet header formats, the 2D engine's registers (`RB_2D_*`, `GRAS_2D_*`, `SP_2D_DST_FORMAT`, `SP_PS_2D_SRC_*`, `RB_CCU_CNTL`, `RB_DBG_ECO_CNTL`), the order in which a solid fill and a copy write them, the event numbers and the Adreno 630's values for them come from [Mesa](https://www.mesa3d.org/) 24.3.4 (MIT): `src/freedreno/registers/adreno/{a6xx,adreno_pm4}.xml` (the register and packet definitions), `src/gallium/drivers/freedreno/a6xx/fd6_blitter.cc` (`fd6_clear_surface`, `emit_blit_setup`, `emit_blit_dst`, `emit_blit_src`, `emit_blit_texture`, `emit_blit_fini`), `fd6_emit.cc` (`fd6_emit_ccu_cntl`) and `src/freedreno/common/freedreno_devices.py` (the a630 entry). The parity rule of the headers was confirmed on a OnePlus 6T. Mesa's licence notice: Copyright (C) the Mesa contributors, MIT licence, <https://docs.mesa3d.org/license.html>.

`src/r3d_words.rs` (the 3D pipeline: rectangles drawn as a two-vertex RECTLIST, textured ones, triangles, meshes and blend state) is *generated*: `tools/a6xx3d` runs Mesa 24.3.4's Turnip state emitters (`tu_cmd_buffer.cc`: `tu6_init_hw`, `tu6_init_static_regs`, `tu_emit_cache_flush_ccu`; `tu_clear_blit.cc`: `r3d_common`, `r3d_setup`; `tu_shader.cc` and `tu_pipeline.cc`: the stage, varying and fragment input/output state; `tu_device.cc`: the colour-cache offsets), compiled against a recording shim, and the two blitter shaders compiled by Mesa's ir3 compiler. The words in that file are Mesa's output (MIT; Copyright the Mesa contributors); the generator and shim are ours and keep none of Mesa's source.

What is not here: anything from the Linux kernel driver or from Qualcomm's firmware. Starting the GPU (power, firmware, memory protection) is a board's job and lives in that board's repository (Metallium-fajita, GPL-2.0-only); this crate only builds the words a driver puts on a ring it already has.

`tools/ir3asm` builds Mesa's shader assembler on demand and copies none of it.
