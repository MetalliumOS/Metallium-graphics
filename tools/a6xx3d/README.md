# a6xx3d

Makes `crates/metallium-a6xx/src/r3d_words.rs`: the command words Mesa's Turnip driver emits for drawing with the Adreno 630's 3D pipeline: a solid rectangle, blend state, a textured rectangle, a triangle and meshes.

Nothing of Mesa is stored here. `build.sh` takes Mesa 24.3.x source tree and
1. pulls the named functions (`funcs-*.txt`: `tu6_init_hw`, `r3d_common`, `r3d_setup`, `tu6_emit_xs`, `tu6_emit_vpc`, `tu6_emit_fs_inputs`, ...) out of `src/freedreno/vulkan/*.cc` with `extract.py`,
2. compiles them (`gen.cc`) against `shim.h`, a few dozen lines that stand in for Turnip's command stream, device and command buffer and *record* the words,
3. compiles the two blitter shaders with Mesa's own ir3 compiler (`../ir3asm/ir3gen.c`), so the shader state (register footprints, output registers) comes from the real compiler.

```
MESA_SRC=<Mesa 24.3.4 tree> OUT=<folder given to ir3asm/build.sh> tools/a6xx3d/build.sh
$OUT/r3dgen > words.txt                    # the sections, the words, the shaders
python3 tools/a6xx3d/decode.py words.txt $OUT/mesa/src/freedreno/registers/adreno     # a listing with register names
python3 tools/a6xx3d/gen_rust.py words.txt crates/metallium-a6xx/src/r3d_words.rs
```

The addresses (the shaders, the render target, the page the static state points at) are marker values in the recording; `gen_rust.py` finds them and writes them as holes the driver fills in.
What is not taken from Turnip: its renderpass state (`CP_SET_AMBLE` of the bin preamble is left empty), and the indirect constant loads (the Rust side sends the constants inline).
Python needs `mako`, `packaging` and `pyyaml` (Mesa's build) in the venv `ir3asm/build.sh` runs with.
