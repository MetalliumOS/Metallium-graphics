// SPDX-License-Identifier: MIT OR Apache-2.0
// Assembles Adreno ir3 shader text (Mesa's assembler syntax) into raw instruction bytes; prints a disassembly to stderr.
#include <stdio.h>
#include <stdlib.h>
#include "ir3/ir3_assembler.h"
#include "ir3/ir3_compiler.h"
#include "ir3/ir3_shader.h"
#include "freedreno_dev_info.h"

int main(int argc, char **argv) {
   if (argc < 3) { fprintf(stderr, "usage: ir3asm in.s out.bin [gpu_id]\n"); return 2; }
   FILE *in = fopen(argv[1], "r");
   if (!in) { perror(argv[1]); return 1; }
   struct fd_dev_id id = { .gpu_id = argc > 3 ? atoi(argv[3]) : 630 };
   const struct fd_dev_info *info = fd_dev_info_raw(&id);
   if (!info) { fprintf(stderr, "no such gpu\n"); return 1; }
   struct ir3_compiler_options opts = {0};
   struct ir3_compiler *c = ir3_compiler_create(NULL, &id, info, &opts);
   struct ir3_kernel_info kinfo = {0};
   struct ir3_shader *sh = ir3_parse_asm(c, &kinfo, in);
   if (!sh) { fprintf(stderr, "assembler failed\n"); return 1; }
   struct ir3_shader_variant *v = sh->variants;
   unsigned sz = v->info.size;
   FILE *out = fopen(argv[2], "wb");
   fwrite(v->bin, 1, sz, out);
   fclose(out);
   fprintf(stderr, "%u bytes, %u instructions, regs: %d full %d half, max_reg %d\n", sz, v->info.instrs_count, v->info.max_reg + 1, v->info.max_half_reg + 1, v->info.max_reg);
   ir3_shader_disasm(v, (uint32_t *)v->bin, stderr);
   return 0;
}
