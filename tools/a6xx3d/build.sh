#!/bin/bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Builds `r3dgen`: Turnip's own state emitters for a rectangle blit (`r3d_common`, `r3d_setup`, `tu6_init_hw`, the shader stage and varying state, ...), extracted by name from a
# Mesa 24.3.x source tree and compiled against a small shim (shim.h) that records the words instead of putting them in a command stream, with the two blit shaders compiled by
# ir3 (the compiler of the same tree). Nothing of Mesa is kept in this repository; run it after `tools/ir3asm/build.sh` (it uses that build).
#
#   MESA_SRC=<Mesa tree> OUT=<the folder given to ir3asm/build.sh> tools/a6xx3d/build.sh
#   $OUT/r3dgen > words.txt
set -e
HERE="$(cd "$(dirname "$0")" && pwd)"
: "${MESA_SRC:?}"; : "${OUT:?}"
MESA_SRC="$(cd "$MESA_SRC" && pwd)"; OUT="$(cd "$OUT" && pwd)"; B="$OUT/mesa"
ninja -C "$B" src/freedreno/registers/adreno/a6xx.xml.h src/freedreno/registers/adreno/adreno_pm4.xml.h src/freedreno/registers/adreno/adreno_common.xml.h \
    src/freedreno/registers/adreno/a6xx-pack.xml.h src/freedreno/registers/adreno/adreno-pm4-pack.xml.h >/dev/null
X="$HERE/extract.py"; G="$OUT/gen"; mkdir -p "$G"
python3 "$X" "$MESA_SRC" "$G/util.inc" "$HERE/funcs-util.txt"
python3 "$X" "$MESA_SRC" "$G/blitshaders.inc" "$HERE/funcs-blitshaders.txt"
python3 "$X" "$MESA_SRC" "$G/cmd.inc" "$HERE/funcs-cmd.txt"
python3 "$X" "$MESA_SRC" "$G/pipeline.inc" "$HERE/funcs-pipeline.txt"
python3 "$X" "$MESA_SRC" "$G/shader.inc" "$HERE/funcs-shader.txt"
python3 "$X" "$MESA_SRC" "$G/blit.inc" "$HERE/funcs-blit.txt"
python3 "$X" "$MESA_SRC" "$G/tri.inc" "$HERE/funcs-tri.txt"
# the register-pair machinery of tu_cs.h (struct tu_reg_value ... tu_cs_emit_regs), without the rest of that header
awk '/^\/\* Temporary struct for tracking a register state/{p=1} p{print} p&&/define tu_cs_emit_regs/{q=1} q&&/^   } while \(0\)/{exit}' "$MESA_SRC/src/freedreno/vulkan/tu_cs.h" > "$G/cs_macros.inc"
INC=$(cd "$B" && ninja -t commands src/freedreno/ir3/ir3_disasm.p/tests_disasm.c.o | tail -1 | grep -o "\-I[^ ]*" | tr '\n' ' ')
DEFS=$(cd "$B" && ninja -t commands src/freedreno/ir3/libfreedreno_ir3.a.p/ir3_assembler.c.o | tail -1 | grep -o "\-D[^ ]*\|'-D[^']*'" | tr -d "'" | tr '\n' ' ')
cd "$B"
# the two shader builders of ir3gen.c are C, with their main renamed and made visible
sed -e 's/^static nir_shader \*build/nir_shader *build/' -e 's/^int main(/int ir3gen_main(/' "$HERE/../ir3asm/ir3gen.c" > "$G/ir3gen_shaders.c"
cc -O1 -std=gnu11 -w $INC -I"$B/src/freedreno/ir3" -I"$MESA_SRC/src/freedreno/common" $DEFS -DHAVE_THRD_CREATE -c "$G/ir3gen_shaders.c" -o "$OUT/ir3gen_shaders.o"
c++ -O1 -std=gnu++17 -fpermissive -w $INC -I"$B/src/freedreno/ir3" -I"$B/src/freedreno/registers/adreno" -I"$MESA_SRC/src/freedreno/common" -I"$MESA_SRC/src/freedreno/registers" \
    -I"$MESA_SRC/src/freedreno/registers/adreno" -I"$MESA_SRC/src/compiler/nir" -I"$MESA_SRC/src" -I"$MESA_SRC/src/freedreno" -I"$HERE" -I"$G" $DEFS -DHAVE_THRD_CREATE \
    -c "$HERE/gen.cc" -o "$OUT/gen.o"
c++ -o "$OUT/r3dgen" "$OUT/gen.o" "$OUT/ir3gen_shaders.o" -Wl,--start-group src/freedreno/ir3/libfreedreno_ir3.a src/freedreno/isa/libir3encode.a src/util/libmesa_util.a \
     src/util/libmesa_util_sse41.a src/util/blake3/libblake3.a src/c11/impl/libmesa_util_c11.a src/compiler/nir/libnir.a src/compiler/libcompiler.a \
     src/freedreno/common/libfreedreno_common.a src/freedreno/isa/libir3decode.a src/compiler/isaspec/libisaspec.a -lz -pthread -lm -lzstd -Wl,--end-group
echo "built $OUT/r3dgen"
