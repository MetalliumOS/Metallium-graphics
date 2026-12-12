# ir3asm

A command line assembler for Adreno (A6xx) shaders, made from Mesa's own assembler and encoder (`src/freedreno/ir3`, MIT). Nothing of Mesa is copied here: `build.sh` builds it from a Mesa source tree you point it at, and `ir3asm.c` is the sixty lines that call it.

```
MESA_SRC=~/mesa-24.3.4 OUT=/tmp/ir3 PYTHON_BIN=~/venv/bin tools/ir3asm/build.sh
/tmp/ir3/ir3asm shader.s shader.bin        # prints the disassembly and register counts to stderr
```

Mesa's assembler builds a *compute* shader around the text. For a vertex or fragment shader only the instruction bytes are used: the driver sets the stage's registers (register counts, inputs and outputs) itself.
