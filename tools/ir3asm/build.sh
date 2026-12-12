#!/bin/bash
# SPDX-License-Identifier: MIT OR Apache-2.0
# Builds `ir3asm`: Mesa's assembler for Adreno shaders (ir3), as a small command line tool. It is a developer tool, not part of any image: the shaders it
# produces are kept in the repository as assembly source and as the binary it made from it.
#
#   MESA_SRC=<a Mesa 24.3.x source tree>  OUT=<a build folder>  tools/ir3asm/build.sh
#   $OUT/ir3asm shader.s shader.bin [gpu id, default 630]
#
# Needs meson, ninja, a C and C++ compiler, zlib and zstd headers, and a Python with the `mako` and `pyyaml` modules (PYTHON_BIN=<its bin folder>).
# Mesa is MIT-licensed and is not copied into this repository.
set -e
HERE="$(cd "$(dirname "$0")" && pwd)"
: "${MESA_SRC:?set MESA_SRC to a Mesa source tree}"
: "${OUT:?set OUT to a build folder}"
[ -n "${PYTHON_BIN:-}" ] && export PATH="$PYTHON_BIN:$PATH"
MESA_SRC="$(cd "$MESA_SRC" && pwd)"
mkdir -p "$OUT"; OUT="$(cd "$OUT" && pwd)"
# (HAVE_THRD_CREATE: use the C library's <threads.h>, which newer glibc declares in conflict with Mesa's own copy; the warning flag is for Mesa's emulation of it)
if [ ! -f "$OUT/build.ninja" ]; then
    meson setup "$OUT/mesa" "$MESA_SRC" -Dgallium-drivers= -Dvulkan-drivers= -Dtools=freedreno -Dllvm=disabled -Dglx=disabled -Degl=disabled -Dgbm=disabled \
        -Dplatforms= -Dgles1=disabled -Dgles2=disabled -Dopengl=false -Dvalgrind=disabled -Dlibunwind=disabled -Dbuild-tests=false \
        -Dc_args="-DHAVE_THRD_CREATE -Wno-error=incompatible-pointer-types -Wno-incompatible-pointer-types" -Dcpp_args="-DHAVE_THRD_CREATE"
    touch "$OUT/build.ninja"
fi
B="$OUT/mesa"
# ir3_disasm is built for its libraries: the ir3 assembler and encoder, the common freedreno code and the utilities it needs
ninja -C "$B" src/freedreno/ir3/ir3_disasm
INC=$(ninja -C "$B" -t commands src/freedreno/ir3/ir3_disasm.p/tests_disasm.c.o | tail -1 | grep -o "\-I[^ ]*" | tr '\n' ' ')
DEFS=$(ninja -C "$B" -t commands src/freedreno/ir3/libfreedreno_ir3.a.p/ir3_assembler.c.o | tail -1 | grep -o "\-D[^ ]*\|'-D[^']*'" | tr -d "'" | tr '\n' ' ')
( cd "$B" && cc -O1 -std=gnu11 -w $INC -I"$B/src/freedreno/ir3" -I"$MESA_SRC/src/freedreno/common" $DEFS -DHAVE_THRD_CREATE -c "$HERE/ir3asm.c" -o "$OUT/ir3asm.o" \
  && c++ -o "$OUT/ir3asm" "$OUT/ir3asm.o" -Wl,--start-group src/freedreno/ir3/libfreedreno_ir3.a src/freedreno/isa/libir3encode.a src/util/libmesa_util.a \
     src/util/libmesa_util_sse41.a src/util/blake3/libblake3.a src/c11/impl/libmesa_util_c11.a src/compiler/nir/libnir.a src/compiler/libcompiler.a \
     src/freedreno/common/libfreedreno_common.a src/freedreno/isa/libir3decode.a src/compiler/isaspec/libisaspec.a -lz -pthread -lm -lzstd -Wl,--end-group )
echo "built $OUT/ir3asm"
