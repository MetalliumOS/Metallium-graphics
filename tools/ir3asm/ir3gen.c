// SPDX-License-Identifier: MIT OR Apache-2.0
// Scratch tool, not built by build.sh yet: compiles Turnip's clear shaders with ir3 and prints binary and register assignments (see ../../docs notes).
// Builds Turnip's clear vertex shader and its 1-target clear fragment shader (tu_clear_blit.cc) as NIR, compiles them with ir3 the way Turnip does,
// and prints the binary and the register assignments the stage state needs.
#include <stdio.h>
#include <stdlib.h>
#include "ir3/ir3_compiler.h"
#include "ir3/ir3_shader.h"
#include "ir3/ir3_nir.h"
#include "nir_builder.h"
#include "freedreno_dev_info.h"

static nir_def *load_const(nir_builder *b, unsigned base, unsigned components) {
   return nir_load_const_ir3(b, components, 32, nir_imm_int(b, 0), .base = base);
}

static nir_shader *build_clear_vs(void) {
   nir_builder _b = nir_builder_init_simple_shader(MESA_SHADER_VERTEX, NULL, "blit vs");
   nir_builder *b = &_b;
   b->shader->info.internal = true;
   nir_variable *out_pos = nir_variable_create(b->shader, nir_var_shader_out, glsl_vec4_type(), "gl_Position");
   out_pos->data.location = VARYING_SLOT_POS;
   nir_def *vert0_pos = load_const(b, 0, 2);
   nir_def *vert1_pos = load_const(b, 4, 2);
   nir_def *depth = load_const(b, 2, 1);
   nir_def *vertex = nir_load_vertex_id(b);
   nir_def *pos = nir_bcsel(b, nir_i2b(b, vertex), vert1_pos, vert0_pos);
   pos = nir_vec4(b, nir_channel(b, pos, 0), nir_channel(b, pos, 1), depth, nir_imm_float(b, 1.0));
   nir_store_var(b, out_pos, pos, 0xf);
   nir_variable *out_layer = nir_variable_create(b->shader, nir_var_shader_out, glsl_uint_type(), "gl_Layer");
   out_layer->data.location = VARYING_SLOT_LAYER;
   nir_def *layer = load_const(b, 3, 1);
   nir_store_var(b, out_layer, layer, 1);
   return b->shader;
}

static nir_shader *build_clear_fs(unsigned mrts) {
   nir_builder _b = nir_builder_init_simple_shader(MESA_SHADER_FRAGMENT, NULL, "mrt%u clear fs", mrts);
   nir_builder *b = &_b;
   b->shader->info.internal = true;
   for (unsigned i = 0; i < mrts; i++) {
      nir_variable *out_color = nir_variable_create(b->shader, nir_var_shader_out, glsl_vec4_type(), "color");
      out_color->data.location = FRAG_RESULT_DATA0 + i;
      nir_def *color = load_const(b, 4 * i, 4);
      nir_store_var(b, out_color, color, 0xf);
   }
   return b->shader;
}

// A triangle with a colour at each vertex (not Turnip's): the vertex shader takes the three positions and colours from constants (vertex i: position at dword 8 i, colour at 8 i + 4)
// by vertex id and passes the colour on as a varying; the fragment shader writes the interpolated colour.
static nir_shader *build_tri_vs(void) {
   nir_builder _b = nir_builder_init_simple_shader(MESA_SHADER_VERTEX, NULL, "triangle vs");
   nir_builder *b = &_b;
   b->shader->info.internal = true;
   nir_variable *out_pos = nir_variable_create(b->shader, nir_var_shader_out, glsl_vec4_type(), "gl_Position");
   out_pos->data.location = VARYING_SLOT_POS;
   nir_variable *out_col = nir_variable_create(b->shader, nir_var_shader_out, glsl_vec4_type(), "color");
   out_col->data.location = VARYING_SLOT_VAR0;
   nir_def *vertex = nir_load_vertex_id(b);
   nir_def *is1 = nir_ieq_imm(b, vertex, 1);
   nir_def *is2 = nir_ieq_imm(b, vertex, 2);
   nir_def *xy = nir_bcsel(b, is2, load_const(b, 16, 2), nir_bcsel(b, is1, load_const(b, 8, 2), load_const(b, 0, 2)));
   nir_def *col = nir_bcsel(b, is2, load_const(b, 20, 4), nir_bcsel(b, is1, load_const(b, 12, 4), load_const(b, 4, 4)));
   nir_store_var(b, out_pos, nir_vec4(b, nir_channel(b, xy, 0), nir_channel(b, xy, 1), nir_imm_float(b, 0.0), nir_imm_float(b, 1.0)), 0xf);
   nir_store_var(b, out_col, col, 0xf);
   return b->shader;
}

// A mesh: the vertex shader takes a position (vec2, pixels) and a colour (vec4) from the vertex buffer and passes the colour on; its fragment shader is the triangle's.
static nir_shader *build_mesh_vs(void) {
   nir_builder _b = nir_builder_init_simple_shader(MESA_SHADER_VERTEX, NULL, "mesh vs");
   nir_builder *b = &_b;
   b->shader->info.internal = true;
   nir_variable *in_pos = nir_variable_create(b->shader, nir_var_shader_in, glsl_vec_type(2), "pos");
   in_pos->data.location = VERT_ATTRIB_GENERIC0;
   nir_variable *in_col = nir_variable_create(b->shader, nir_var_shader_in, glsl_vec4_type(), "color");
   in_col->data.location = VERT_ATTRIB_GENERIC1;
   nir_variable *out_pos = nir_variable_create(b->shader, nir_var_shader_out, glsl_vec4_type(), "gl_Position");
   out_pos->data.location = VARYING_SLOT_POS;
   nir_variable *out_col = nir_variable_create(b->shader, nir_var_shader_out, glsl_vec4_type(), "color");
   out_col->data.location = VARYING_SLOT_VAR0;
   // the position is moved and squeezed by three constants: x + c.x, y * c.y + c.z (a buffer whose rows are not a multiple of 64 bytes apart is drawn as two surfaces of every other row)
   nir_def *k = load_const(b, 0, 4);
   nir_def *xy = nir_load_var(b, in_pos);
   nir_def *x = nir_fadd(b, nir_channel(b, xy, 0), nir_channel(b, k, 0));
   nir_def *y = nir_fadd(b, nir_fmul(b, nir_channel(b, xy, 1), nir_channel(b, k, 1)), nir_channel(b, k, 2));
   nir_store_var(b, out_pos, nir_vec4(b, x, y, nir_imm_float(b, 0.0), nir_imm_float(b, 1.0)), 0xf);
   nir_store_var(b, out_col, nir_load_var(b, in_col), 0xf);
   return b->shader;
}

// A textured mesh: position (vec2) moved by the same three constants, and texture coordinates (vec2, in texels) passed on as the blit shaders' `coords` varying (a vec3, as Turnip's blit vertex shader writes it).
static nir_shader *build_meshtex_vs(void) {
   nir_builder _b = nir_builder_init_simple_shader(MESA_SHADER_VERTEX, NULL, "textured mesh vs");
   nir_builder *b = &_b;
   b->shader->info.internal = true;
   nir_variable *in_pos = nir_variable_create(b->shader, nir_var_shader_in, glsl_vec_type(2), "pos");
   in_pos->data.location = VERT_ATTRIB_GENERIC0;
   nir_variable *in_uv = nir_variable_create(b->shader, nir_var_shader_in, glsl_vec_type(2), "uv");
   in_uv->data.location = VERT_ATTRIB_GENERIC1;
   nir_variable *out_pos = nir_variable_create(b->shader, nir_var_shader_out, glsl_vec4_type(), "gl_Position");
   out_pos->data.location = VARYING_SLOT_POS;
   nir_variable *out_coords = nir_variable_create(b->shader, nir_var_shader_out, glsl_vec_type(3), "coords");
   out_coords->data.location = VARYING_SLOT_VAR0;
   nir_def *k = load_const(b, 0, 4);
   nir_def *xy = nir_load_var(b, in_pos);
   nir_def *x = nir_fadd(b, nir_channel(b, xy, 0), nir_channel(b, k, 0));
   nir_def *y = nir_fadd(b, nir_fmul(b, nir_channel(b, xy, 1), nir_channel(b, k, 1)), nir_channel(b, k, 2));
   nir_store_var(b, out_pos, nir_vec4(b, x, y, nir_imm_float(b, 0.0), nir_imm_float(b, 1.0)), 0xf);
   nir_def *uv = nir_load_var(b, in_uv);
   nir_store_var(b, out_coords, nir_vec3(b, nir_channel(b, uv, 0), nir_channel(b, uv, 1), nir_imm_float(b, 0.0)), 0x7);
   return b->shader;
}

static nir_shader *build_tri_fs(void) {
   nir_builder _b = nir_builder_init_simple_shader(MESA_SHADER_FRAGMENT, NULL, "triangle fs");
   nir_builder *b = &_b;
   b->shader->info.internal = true;
   nir_variable *in_col = nir_variable_create(b->shader, nir_var_shader_in, glsl_vec4_type(), "color");
   in_col->data.location = VARYING_SLOT_VAR0;
   nir_variable *out_color = nir_variable_create(b->shader, nir_var_shader_out, glsl_vec4_type(), "color0");
   out_color->data.location = FRAG_RESULT_DATA0;
   nir_store_var(b, out_color, nir_load_var(b, in_col), 0xf);
   return b->shader;
}

static void dump(struct ir3_compiler *c, nir_shader *nir, unsigned consts, const char *name) {
   nir->options = ir3_get_compiler_options(c);
   nir_assign_io_var_locations(nir, nir_var_shader_in, &nir->num_inputs, nir->info.stage);
   nir_assign_io_var_locations(nir, nir_var_shader_out, &nir->num_outputs, nir->info.stage);
   const struct ir3_shader_options options = {
      .num_reserved_user_consts = (consts + 7) & ~7u,
      .api_wavesize = IR3_SINGLE_OR_DOUBLE,
      .real_wavesize = IR3_SINGLE_OR_DOUBLE,
   };
   ir3_finalize_nir(c, &options.nir_options, nir);
   struct ir3_shader *sh = ir3_shader_from_nir(c, nir, &options, NULL);
   struct ir3_shader_key key = {};
   bool created;
   struct ir3_shader_variant *so = ir3_shader_get_variant(sh, &key, false, false, &created);
   printf("== %s\n", name);
   printf("sizedwords %u  info.size %u  instrlen %u  constlen %u  max_reg %d  max_half_reg %d  max_const %d  branchstack %u\n",
          so->info.sizedwords, so->info.size, so->instrlen, so->constlen, so->info.max_reg, so->info.max_half_reg, so->info.max_const, so->branchstack);
   printf("mergedregs %d  early_fragment_tests %d  double_threadsize %d  multi_dword_ldp_stp %d  max_waves %d\n", so->mergedregs, so->fs.early_fragment_tests, so->info.double_threadsize, so->info.multi_dword_ldp_stp, so->info.max_waves);
   printf("outputs_count %u:", so->outputs_count);
   for (unsigned i = 0; i < so->outputs_count; i++) printf(" [slot %u regid %u half %d]", so->outputs[i].slot, so->outputs[i].regid, so->outputs[i].half);
   printf("\ninputs_count %u total_in %u varying_in %u:", so->inputs_count, so->total_in, so->varying_in);
   for (unsigned i = 0; i < so->inputs_count; i++) printf(" [slot %u regid %u compmask %u inloc %u bary %d]", so->inputs[i].slot, so->inputs[i].regid, so->inputs[i].compmask, so->inputs[i].inloc, so->inputs[i].bary);
   printf("\nvertex_id regid %u  instance_id %u  primitive_id %u  \n", ir3_find_sysval_regid(so, SYSTEM_VALUE_VERTEX_ID), ir3_find_sysval_regid(so, SYSTEM_VALUE_INSTANCE_ID), ir3_find_sysval_regid(so, SYSTEM_VALUE_PRIMITIVE_ID));
   printf("fs: color regid %u, writes_pos %d\nbin:", ir3_find_output_regid(so, FRAG_RESULT_DATA0), so->writes_pos);
   uint32_t *bin = (uint32_t *)so->bin;
   for (unsigned i = 0; i < so->info.sizedwords; i++) printf("%s0x%08x", i % 8 ? " " : "\n  ", bin[i]);
   printf("\n");
}

int main(void) {
   struct fd_dev_id id = { .gpu_id = 630 };
   const struct fd_dev_info *info = fd_dev_info_raw(&id);
   struct ir3_compiler_options opts = {0};
   struct ir3_compiler *c = ir3_compiler_create(NULL, &id, info, &opts);
   dump(c, build_clear_vs(), 2, "clear vs");
   dump(c, build_clear_fs(1), 1, "clear fs (1 mrt)");
   return 0;
}
