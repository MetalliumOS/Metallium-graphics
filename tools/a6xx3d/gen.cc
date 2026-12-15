// SPDX-License-Identifier: MIT OR Apache-2.0
// Records the command words Turnip (Mesa 24.3.x) emits for one solid-colour rectangle drawn with the 3D pipeline on an Adreno 630: `tu6_init_hw`, then the blitter's `r3d_setup`,
// the clear value, the destination, the coordinates and the draw. See build.sh. Mesa's code is MIT-licensed (Copyright the Mesa contributors).
#include "shim.h"

extern "C" nir_shader *build_clear_vs(void);
extern "C" nir_shader *build_clear_fs(unsigned mrts);
extern "C" nir_shader *build_tri_vs(void);
extern "C" nir_shader *build_tri_fs(void);
extern "C" nir_shader *build_mesh_vs(void);
extern "C" nir_shader *build_meshtex_vs(void);

#define A6XX_CHIP A6XX
// helpers Turnip has elsewhere
static bool tu_pipe_format_is_float16(enum pipe_format) { return false; }
static uint32_t aspect_write_mask(enum pipe_format, VkImageAspectFlags) { return 0xf; }
enum a6xx_format blit_base_format_fixed() { return FMT6_8_8_8_8_UNORM; }
#define TU_CMD_DIRTY_DRAW_STATE 1
enum tu_stage_dummy { TU_DUMMY };

#include "util.inc"
#include "blitshaders.inc"
struct tu_native_format { enum a6xx_format fmt : 8; enum a3xx_color_swap swap : 8; };
// tu_formats.cc's table entry for PIPE_FORMAT_R8G8B8A8_UNORM, the only format used here: FMT6_8_8_8_8_UNORM, swap WZYX (the same as the render target's)
template <chip CHIP> static struct tu_native_format blit_format_texture(enum pipe_format, enum a6xx_tile_mode, bool) { return { FMT6_8_8_8_8_UNORM, WZYX }; }
static const VkOffset2D blt_no_coord = { ~0, ~0 };
namespace cmd {
#include "cmd.inc"
}
namespace pipeline {
#include "pipeline.inc"
}
namespace shader {
#include "shader.inc"
}
namespace blit {
using cmd::tu6_emit_flushes; using cmd::tu_emit_event_write; using cmd::tu_emit_raw_event_write; using cmd::tu_emit_cache_flush_ccu; using cmd::tu6_emit_window_scissor; using cmd::tu6_emit_msaa;
using pipeline::tu6_emit_xs_config; using pipeline::tu6_emit_vpc;
using shader::tu6_emit_xs; using shader::tu6_emit_vs; using shader::tu6_emit_hs; using shader::tu6_emit_ds; using shader::tu6_emit_gs; using shader::tu6_emit_fs;
#define blit_base_format blit_base_format_fixed_t
template <chip CHIP> static enum a6xx_format blit_base_format_fixed_t(enum pipe_format, bool, bool) { return FMT6_8_8_8_8_UNORM; }
#include "blit.inc"
#undef blit_base_format
}

namespace tri {
using blit::r3d_type; using blit::r3d_blit_param; using blit::fixup_dst_format; using blit::tu6_emit_blit_consts_load;
using blit::R3D_CLEAR; using blit::R3D_BLIT; using blit::R3D_COPY_HALF; using blit::R3D_Z_SCALE; using blit::R3D_DST_GMEM; using blit::R3D_COPY;
using cmd::tu6_emit_flushes; using cmd::tu_emit_event_write; using cmd::tu_emit_raw_event_write; using cmd::tu_emit_cache_flush_ccu; using cmd::tu6_emit_window_scissor; using cmd::tu6_emit_msaa;
using pipeline::tu6_emit_xs_config; using pipeline::tu6_emit_vpc;
using shader::tu6_emit_xs; using shader::tu6_emit_vs; using shader::tu6_emit_hs; using shader::tu6_emit_ds; using shader::tu6_emit_gs; using shader::tu6_emit_fs;
#define blit_base_format blit_base_format_fixed_t
template <chip CHIP> static enum a6xx_format blit_base_format_fixed_t(enum pipe_format, bool, bool) { return FMT6_8_8_8_8_UNORM; }
#include "tri.inc"
#undef blit_base_format
}

static struct ir3_shader_variant *compile(struct ir3_compiler *c, nir_shader *nir, unsigned consts) {
   nir->options = ir3_get_compiler_options(c);
   nir_assign_io_var_locations(nir, nir_var_shader_in, &nir->num_inputs, nir->info.stage);
   nir_assign_io_var_locations(nir, nir_var_shader_out, &nir->num_outputs, nir->info.stage);
   const struct ir3_shader_options options = { .num_reserved_user_consts = (consts + 7) & ~7u, .api_wavesize = IR3_SINGLE_OR_DOUBLE, .real_wavesize = IR3_SINGLE_OR_DOUBLE };
   ir3_finalize_nir(c, &options.nir_options, nir);
   struct ir3_shader *sh = ir3_shader_from_nir(c, nir, &options, NULL);
   struct ir3_shader_key key = {};
   bool created;
   return ir3_shader_get_variant(sh, &key, false, false, &created);
}

static void emit_bin(const char *name, struct ir3_shader_variant *v) {
   printf("SHADER %s dwords %u\n", name, v->info.sizedwords);
   uint32_t *bin = (uint32_t *)v->bin;
   for (unsigned i = 0; i < v->info.sizedwords; i += 8) { printf("  "); for (unsigned j = i; j < i + 8 && j < v->info.sizedwords; j++) printf("0x%08x,", bin[j]); printf("\n"); }
}

int main() {
   struct fd_dev_id id = { .gpu_id = 630 };
   const struct fd_dev_info *info = fd_dev_info_raw(&id);
   struct ir3_compiler_options opts = {0};
   struct ir3_compiler *c = ir3_compiler_create(NULL, &id, info, &opts);
   struct tu_physical_device pd = { info };
   // (tu_device.cc: the colour cache sits after the depth cache in sysmem mode, and at the end of GMEM in GMEM mode)
   pd.gmem_size = 0x100000; // what the kernel driver reports for an a630 (1 MiB); only the unused GMEM-mode offset depends on it
   uint32_t depth_cache_size = info->num_ccu * info->a6xx.sysmem_per_ccu_depth_cache_size;
   uint32_t color_cache_size = info->num_ccu * info->a6xx.sysmem_per_ccu_color_cache_size;
   uint32_t color_cache_size_gmem = color_cache_size / (1 << info->a6xx.gmem_ccu_color_cache_fraction);
   pd.ccu_depth_offset_bypass = 0;
   pd.ccu_offset_bypass = pd.ccu_depth_offset_bypass + depth_cache_size;
   pd.ccu_offset_gmem = pd.gmem_size - color_cache_size_gmem;
   fprintf(stderr, "a630: num_ccu %u depth cache %u color cache %u (gmem %u), gmem_size %u -> ccu_offset_bypass %#x ccu_offset_gmem %#x\n", info->num_ccu, depth_cache_size, color_cache_size, color_cache_size_gmem, pd.gmem_size, pd.ccu_offset_bypass, pd.ccu_offset_gmem);
   struct tu_device dev = {};
   dev.physical_device = &pd; dev.compiler = c;
   dev.global_shader_variants[GLOBAL_SH_VS_CLEAR] = compile(c, build_clear_vs(), 2);
   dev.global_shader_variants[GLOBAL_SH_FS_CLEAR1] = compile(c, build_clear_fs(1), 1);
   dev.global_shader_va[GLOBAL_SH_VS_CLEAR] = 0x1111000000000000ull;
   dev.global_shader_va[GLOBAL_SH_FS_CLEAR1] = 0x2222000000000000ull;
   dev.global_bo = new tu_bo{0x7777000000000000ull};
   dev.bin_preamble_entry.bo = new tu_bo{0x3333000000000000ull};
   struct tu_cmd_buffer cmd = {}; g_cmd = &cmd; cmd.device = &dev;
   struct tu_cs cs; cs.device = &dev;
   printf("# 24.3.x Turnip, a630: init_hw; r3d_setup; clear value; destination; coordinates; draw\n");
   cmd::tu6_init_hw<A6XX>(&cmd, &cs);
   size_t init_end = cs.len();
   blit::r3d_setup<A6XX>(&cmd, &cs, PIPE_FORMAT_R8G8B8A8_UNORM, PIPE_FORMAT_R8G8B8A8_UNORM, 1, 0, true, false, VK_SAMPLE_COUNT_1_BIT);
   size_t setup_end = cs.len();
   float color[4] = { 0.25f, 0.5f, 0.75f, 1.0f };
   blit::tu6_emit_blit_consts_load(&cmd, &cs, CP_LOAD_STATE6_FRAG, SB6_FS_SHADER, 0, color, 1);
   size_t color_end = cs.len();
   // r3d_dst for a linear RGBA8 buffer (the fields fdl6_view would give): unorm 8888, linear, swap as the 2D engine's output, no flags
   {
      uint32_t pitch = 0x1080, layer = 0x1000;
      tu_cs_emit_regs(&cs, A6XX_RB_MRT_BUF_INFO(0, .color_format = FMT6_8_8_8_8_UNORM, .color_tile_mode = TILE6_LINEAR, .color_swap = WZYX),
                      A6XX_RB_MRT_PITCH(0, pitch), A6XX_RB_MRT_ARRAY_PITCH(0, layer), A6XX_RB_MRT_BASE(0, .qword = 0x4444000000000000ull), A6XX_RB_MRT_BASE_GMEM(0));
      tu_cs_emit_pkt4(&cs, REG_A6XX_RB_MRT_FLAG_BUFFER(0), 3);
      tu_cs_emit_qw(&cs, 0); tu_cs_emit(&cs, 0);
      tu_cs_emit_regs(&cs, A6XX_GRAS_LRZ_MRT_BUF_INFO_0(.color_format = FMT6_8_8_8_8_UNORM));
      tu_cs_emit_regs(&cs, A6XX_RB_RENDER_CNTL(.flag_mrts = false));
      tu_cs_emit_regs(&cs, A7XX_GRAS_SU_RENDER_CNTL()); // (Turnip writes this on every generation, as r3d_dst does)
   }
   size_t dst_end = cs.len();
   const float coords[8] = { 100, 200, 0, 0, 300, 400, 0, 0 };
   blit::r3d_coords_raw(&cmd, &cs, coords);
   blit::r3d_run(&cmd, &cs);
   blit::r3d_teardown<A6XX>(&cmd, &cs);
   printf("SECTIONS init %zu setup %zu color %zu dst %zu total %zu\n", init_end, setup_end, color_end, dst_end, cs.len());
   printf("WORDS\n");
   for (size_t i = 0; i < cs.len(); i++) printf("%zu 0x%08x\n", i, cs.start[i]);
   // blend state (tu6_emit_blend) for one colour attachment, as the sections the driver appends after r3d_setup's
   struct { const char *name; uint8_t sc, dc, sa, da; } modes[] = {
      { "OVER", VK_BLEND_FACTOR_SRC_ALPHA, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA, VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA },
      { "PREMUL", VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA, VK_BLEND_FACTOR_ONE, VK_BLEND_FACTOR_ONE_MINUS_SRC_ALPHA },
   };
   for (auto &m : modes) {
      struct tu_cs b; b.device = &dev;
      struct vk_color_blend_state cb = {};
      cb.attachment_count = 1; cb.color_write_enables = 1;
      cb.attachments[0] = { true, m.sc, m.dc, VK_BLEND_OP_ADD, m.sa, m.da, VK_BLEND_OP_ADD, 0xf };
      struct vk_color_attachment_location_state cal = {};
      for (auto &x : cal.color_map) x = MESA_VK_ATTACHMENT_UNUSED;
      cal.color_map[0] = 0;
      pipeline::tu6_emit_blend<A6XX>(&b, &cb, &cal, false, false, 0xffff);
      printf("BLEND %s %zu\n", m.name, b.len());
      for (size_t i = 0; i < b.len(); i++) printf("  0x%08x\n", b.start[i]);
   }
   // ---- the same for a textured rectangle: the blitter's own shaders, a linear RGBA8 buffer as the source texture
   {
      struct tu_cmd_buffer c2 = {}; g_cmd = &c2; c2.device = &dev;
      dev.global_shader_variants[GLOBAL_SH_VS_BLIT] = compile(c, build_blit_vs_shader(), 3);
      dev.global_shader_variants[GLOBAL_SH_FS_BLIT] = compile(c, build_blit_fs_shader(false), 0);
      dev.global_shader_va[GLOBAL_SH_VS_BLIT] = 0x1111000000000000ull;
      dev.global_shader_va[GLOBAL_SH_FS_BLIT] = 0x2222000000000000ull;
      struct tu_cs s; s.device = &dev;
      cmd::tu6_init_hw<A6XX>(&c2, &s);
      size_t b_init = s.len();
      blit::r3d_setup<A6XX>(&c2, &s, PIPE_FORMAT_R8G8B8A8_UNORM, PIPE_FORMAT_R8G8B8A8_UNORM, 1, 0, false, false, VK_SAMPLE_COUNT_1_BIT);
      size_t b_setup = s.len();
      blit::r3d_src_buffer<A6XX>(&c2, &s, PIPE_FORMAT_R8G8B8A8_UNORM, 0x8888000000000000ull, 0x1080, 0x123, 0x45, PIPE_FORMAT_R8G8B8A8_UNORM);
      size_t b_src = s.len();
      {
         uint32_t pitch = 0x1080, layer = 0x1000;
         tu_cs_emit_regs(&s, A6XX_RB_MRT_BUF_INFO(0, .color_format = FMT6_8_8_8_8_UNORM, .color_tile_mode = TILE6_LINEAR, .color_swap = WZYX),
                         A6XX_RB_MRT_PITCH(0, pitch), A6XX_RB_MRT_ARRAY_PITCH(0, layer), A6XX_RB_MRT_BASE(0, .qword = 0x4444000000000000ull), A6XX_RB_MRT_BASE_GMEM(0));
         tu_cs_emit_pkt4(&s, REG_A6XX_RB_MRT_FLAG_BUFFER(0), 3);
         tu_cs_emit_qw(&s, 0); tu_cs_emit(&s, 0);
         tu_cs_emit_regs(&s, A6XX_GRAS_LRZ_MRT_BUF_INFO_0(.color_format = FMT6_8_8_8_8_UNORM));
         tu_cs_emit_regs(&s, A6XX_RB_RENDER_CNTL(.flag_mrts = false));
         tu_cs_emit_regs(&s, A7XX_GRAS_SU_RENDER_CNTL());
      }
      size_t b_dst = s.len();
      blit::r3d_coords(&c2, &s, VkOffset2D{100, 200}, VkOffset2D{10, 20}, VkExtent2D{200, 300});
      blit::r3d_run(&c2, &s);
      blit::r3d_teardown<A6XX>(&c2, &s);
      printf("BSECTIONS init %zu setup %zu src %zu dst %zu total %zu\n", b_init, b_setup, b_src, b_dst, s.len());
      printf("BWORDS\n");
      for (size_t i = 0; i < s.len(); i++) printf("%zu 0x%08x\n", i, s.start[i]);
      for (auto &kv : c2.consts) { printf("BCONST 0x%llx", (unsigned long long)kv.first); for (auto w : kv.second) printf(" 0x%08x", w); printf("\n"); }
      emit_bin("bvs", dev.global_shader_variants[GLOBAL_SH_VS_BLIT]);
      emit_bin("bfs", dev.global_shader_variants[GLOBAL_SH_FS_BLIT]);
      printf("TEXFIELDS w_shift %d h_shift %d pitch_shift %d\n", A6XX_TEX_CONST_1_WIDTH__SHIFT, A6XX_TEX_CONST_1_HEIGHT__SHIFT, A6XX_TEX_CONST_2_PITCH__SHIFT);
      printf("TEXFIELDS w_mask 0x%x h_mask 0x%x pitch_mask 0x%x\n", A6XX_TEX_CONST_1_WIDTH__MASK, A6XX_TEX_CONST_1_HEIGHT__MASK, A6XX_TEX_CONST_2_PITCH__MASK);
      g_cmd = &cmd;
   }
   // ---- a triangle: the blit state without the rectangle's varying overrides, three vertices from constants, TRIANGLELIST
   {
      struct tu_cmd_buffer c3 = {}; g_cmd = &c3; c3.device = &dev;
      dev.global_shader_variants[GLOBAL_SH_VS_BLIT] = compile(c, build_tri_vs(), 6);
      dev.global_shader_variants[GLOBAL_SH_FS_BLIT] = compile(c, build_tri_fs(), 0);
      struct tu_cs s; s.device = &dev;
      cmd::tu6_init_hw<A6XX>(&c3, &s);
      size_t t_init = s.len();
      tri::r3d_setup_tri<A6XX>(&c3, &s, PIPE_FORMAT_R8G8B8A8_UNORM, PIPE_FORMAT_R8G8B8A8_UNORM, 1, 0, false, false, VK_SAMPLE_COUNT_1_BIT);
      size_t t_setup = s.len();
      {
         uint32_t pitch = 0x1080, layer = 0x1000;
         tu_cs_emit_regs(&s, A6XX_RB_MRT_BUF_INFO(0, .color_format = FMT6_8_8_8_8_UNORM, .color_tile_mode = TILE6_LINEAR, .color_swap = WZYX),
                         A6XX_RB_MRT_PITCH(0, pitch), A6XX_RB_MRT_ARRAY_PITCH(0, layer), A6XX_RB_MRT_BASE(0, .qword = 0x4444000000000000ull), A6XX_RB_MRT_BASE_GMEM(0));
         tu_cs_emit_pkt4(&s, REG_A6XX_RB_MRT_FLAG_BUFFER(0), 3);
         tu_cs_emit_qw(&s, 0); tu_cs_emit(&s, 0);
         tu_cs_emit_regs(&s, A6XX_GRAS_LRZ_MRT_BUF_INFO_0(.color_format = FMT6_8_8_8_8_UNORM));
         tu_cs_emit_regs(&s, A6XX_RB_RENDER_CNTL(.flag_mrts = false));
         tu_cs_emit_regs(&s, A7XX_GRAS_SU_RENDER_CNTL());
      }
      size_t t_dst = s.len();
      const float verts[24] = { 10, 20, 0, 0, 1, 0, 0, 1,   110, 20, 0, 0, 0, 1, 0, 1,   10, 120, 0, 0, 0, 0, 1, 1 };
      blit::tu6_emit_blit_consts_load(&c3, &s, CP_LOAD_STATE6_GEOM, SB6_VS_SHADER, 0, verts, 6);
      // r3d_run with three vertices of a TRIANGLELIST
      tu_cs_emit_pkt7(&s, CP_DRAW_INDX_OFFSET, 3);
      tu_cs_emit(&s, CP_DRAW_INDX_OFFSET_0_PRIM_TYPE(DI_PT_TRILIST) | CP_DRAW_INDX_OFFSET_0_SOURCE_SELECT(DI_SRC_SEL_AUTO_INDEX) | CP_DRAW_INDX_OFFSET_0_VIS_CULL(IGNORE_VISIBILITY));
      tu_cs_emit(&s, 1);
      tu_cs_emit(&s, 3);
      blit::r3d_teardown<A6XX>(&c3, &s);
      printf("TSECTIONS init %zu setup %zu dst %zu total %zu\n", t_init, t_setup, t_dst, s.len());
      printf("TWORDS\n");
      for (size_t i = 0; i < s.len(); i++) printf("%zu 0x%08x\n", i, s.start[i]);
      emit_bin("tvs", dev.global_shader_variants[GLOBAL_SH_VS_BLIT]);
      emit_bin("tfs", dev.global_shader_variants[GLOBAL_SH_FS_BLIT]);
      g_cmd = &cmd;
   }
   // ---- a mesh: the triangle's setup with the vertex shader reading a vertex buffer (position f32x2 at 0, colour u8x4 at 8, stride 12)
   {
      struct tu_cmd_buffer c4 = {}; g_cmd = &c4; c4.device = &dev;
      dev.global_shader_variants[GLOBAL_SH_VS_BLIT] = compile(c, build_mesh_vs(), 1);
      dev.global_shader_variants[GLOBAL_SH_FS_BLIT] = compile(c, build_tri_fs(), 0);
      struct tu_cs s; s.device = &dev;
      cmd::tu6_init_hw<A6XX>(&c4, &s);
      size_t m_init = s.len();
      tri::r3d_setup_tri<A6XX>(&c4, &s, PIPE_FORMAT_R8G8B8A8_UNORM, PIPE_FORMAT_R8G8B8A8_UNORM, 1, 0, false, false, VK_SAMPLE_COUNT_1_BIT);
      // tu6_emit_vertex_input, for these two attributes
      tu_cs_emit_pkt4(&s, REG_A6XX_VFD_DECODE_INSTR(0), 4);
      tu_cs_emit(&s, A6XX_VFD_DECODE_INSTR(0, .idx = 0, .offset = 0, .instanced = false, .format = FMT6_32_32_FLOAT, .swap = WZYX, .unk30 = 1, ._float = true).value);
      tu_cs_emit(&s, A6XX_VFD_DECODE_STEP_RATE(0, 1).value);
      tu_cs_emit(&s, A6XX_VFD_DECODE_INSTR(0, .idx = 0, .offset = 8, .instanced = false, .format = FMT6_8_8_8_8_UNORM, .swap = WZYX, .unk30 = 1, ._float = true).value);
      tu_cs_emit(&s, A6XX_VFD_DECODE_STEP_RATE(0, 1).value);
      // tu6_emit_vertex_buffers / the stride: base, size and stride of binding 0
      tu_cs_emit_regs(&s, A6XX_VFD_FETCH_BASE(0, .qword = 0xAAAA000000000000ull), A6XX_VFD_FETCH_SIZE(0, 0x7e7e7e7e));
      tu_cs_emit_regs(&s, A6XX_VFD_FETCH_STRIDE(0, 0x7d7));
      size_t m_setup = s.len();
      {
         uint32_t pitch = 0x1080, layer = 0x1000;
         tu_cs_emit_regs(&s, A6XX_RB_MRT_BUF_INFO(0, .color_format = FMT6_8_8_8_8_UNORM, .color_tile_mode = TILE6_LINEAR, .color_swap = WZYX),
                         A6XX_RB_MRT_PITCH(0, pitch), A6XX_RB_MRT_ARRAY_PITCH(0, layer), A6XX_RB_MRT_BASE(0, .qword = 0x4444000000000000ull), A6XX_RB_MRT_BASE_GMEM(0));
         tu_cs_emit_pkt4(&s, REG_A6XX_RB_MRT_FLAG_BUFFER(0), 3);
         tu_cs_emit_qw(&s, 0); tu_cs_emit(&s, 0);
         tu_cs_emit_regs(&s, A6XX_GRAS_LRZ_MRT_BUF_INFO_0(.color_format = FMT6_8_8_8_8_UNORM));
         tu_cs_emit_regs(&s, A6XX_RB_RENDER_CNTL(.flag_mrts = false));
         tu_cs_emit_regs(&s, A7XX_GRAS_SU_RENDER_CNTL());
      }
      size_t m_dst = s.len();
      const float k[4] = { 1, 2, 3, 4 };
      blit::tu6_emit_blit_consts_load(&c4, &s, CP_LOAD_STATE6_GEOM, SB6_VS_SHADER, 0, k, 1);
      tu_cs_emit_pkt7(&s, CP_DRAW_INDX_OFFSET, 3);
      tu_cs_emit(&s, CP_DRAW_INDX_OFFSET_0_PRIM_TYPE(DI_PT_TRILIST) | CP_DRAW_INDX_OFFSET_0_SOURCE_SELECT(DI_SRC_SEL_AUTO_INDEX) | CP_DRAW_INDX_OFFSET_0_VIS_CULL(IGNORE_VISIBILITY));
      tu_cs_emit(&s, 1);
      tu_cs_emit(&s, 0x7c7c7c7c);
      blit::r3d_teardown<A6XX>(&c4, &s);
      printf("MSECTIONS init %zu setup %zu dst %zu total %zu\n", m_init, m_setup, m_dst, s.len());
      printf("MWORDS\n");
      for (size_t i = 0; i < s.len(); i++) printf("%zu 0x%08x\n", i, s.start[i]);
      emit_bin("mvs", dev.global_shader_variants[GLOBAL_SH_VS_BLIT]);
      g_cmd = &cmd;
   }
   // ---- a textured mesh: the blit's own fragment shader and source texture, a vertex shader reading position and texel coordinates (f32x2 each, stride 16)
   {
      struct tu_cmd_buffer c5 = {}; g_cmd = &c5; c5.device = &dev;
      dev.global_shader_variants[GLOBAL_SH_VS_BLIT] = compile(c, build_meshtex_vs(), 1);
      dev.global_shader_variants[GLOBAL_SH_FS_BLIT] = compile(c, build_blit_fs_shader(false), 0);
      struct tu_cs s; s.device = &dev;
      cmd::tu6_init_hw<A6XX>(&c5, &s);
      size_t x_init = s.len();
      tri::r3d_setup_tri<A6XX>(&c5, &s, PIPE_FORMAT_R8G8B8A8_UNORM, PIPE_FORMAT_R8G8B8A8_UNORM, 1, 0, false, false, VK_SAMPLE_COUNT_1_BIT);
      tu_cs_emit_pkt4(&s, REG_A6XX_VFD_DECODE_INSTR(0), 4);
      tu_cs_emit(&s, A6XX_VFD_DECODE_INSTR(0, .idx = 0, .offset = 0, .instanced = false, .format = FMT6_32_32_FLOAT, .swap = WZYX, .unk30 = 1, ._float = true).value);
      tu_cs_emit(&s, A6XX_VFD_DECODE_STEP_RATE(0, 1).value);
      tu_cs_emit(&s, A6XX_VFD_DECODE_INSTR(0, .idx = 0, .offset = 8, .instanced = false, .format = FMT6_32_32_FLOAT, .swap = WZYX, .unk30 = 1, ._float = true).value);
      tu_cs_emit(&s, A6XX_VFD_DECODE_STEP_RATE(0, 1).value);
      tu_cs_emit_regs(&s, A6XX_VFD_FETCH_BASE(0, .qword = 0xAAAA000000000000ull), A6XX_VFD_FETCH_SIZE(0, 0x7e7e7e7e));
      tu_cs_emit_regs(&s, A6XX_VFD_FETCH_STRIDE(0, 0x7d7));
      size_t x_setup = s.len();
      blit::r3d_src_buffer<A6XX>(&c5, &s, PIPE_FORMAT_R8G8B8A8_UNORM, 0x8888000000000000ull, 0x1080, 0x123, 0x45, PIPE_FORMAT_R8G8B8A8_UNORM);
      size_t x_src = s.len();
      {
         uint32_t pitch = 0x1080, layer = 0x1000;
         tu_cs_emit_regs(&s, A6XX_RB_MRT_BUF_INFO(0, .color_format = FMT6_8_8_8_8_UNORM, .color_tile_mode = TILE6_LINEAR, .color_swap = WZYX),
                         A6XX_RB_MRT_PITCH(0, pitch), A6XX_RB_MRT_ARRAY_PITCH(0, layer), A6XX_RB_MRT_BASE(0, .qword = 0x4444000000000000ull), A6XX_RB_MRT_BASE_GMEM(0));
         tu_cs_emit_pkt4(&s, REG_A6XX_RB_MRT_FLAG_BUFFER(0), 3);
         tu_cs_emit_qw(&s, 0); tu_cs_emit(&s, 0);
         tu_cs_emit_regs(&s, A6XX_GRAS_LRZ_MRT_BUF_INFO_0(.color_format = FMT6_8_8_8_8_UNORM));
         tu_cs_emit_regs(&s, A6XX_RB_RENDER_CNTL(.flag_mrts = false));
         tu_cs_emit_regs(&s, A7XX_GRAS_SU_RENDER_CNTL());
      }
      size_t x_dst = s.len();
      const float k[4] = { 1, 2, 3, 4 };
      blit::tu6_emit_blit_consts_load(&c5, &s, CP_LOAD_STATE6_GEOM, SB6_VS_SHADER, 0, k, 1);
      tu_cs_emit_pkt7(&s, CP_DRAW_INDX_OFFSET, 3);
      tu_cs_emit(&s, CP_DRAW_INDX_OFFSET_0_PRIM_TYPE(DI_PT_TRILIST) | CP_DRAW_INDX_OFFSET_0_SOURCE_SELECT(DI_SRC_SEL_AUTO_INDEX) | CP_DRAW_INDX_OFFSET_0_VIS_CULL(IGNORE_VISIBILITY));
      tu_cs_emit(&s, 1);
      tu_cs_emit(&s, 0x7c7c7c7c);
      blit::r3d_teardown<A6XX>(&c5, &s);
      printf("XSECTIONS init %zu setup %zu src %zu dst %zu total %zu\n", x_init, x_setup, x_src, x_dst, s.len());
      printf("XWORDS\n");
      for (size_t i = 0; i < s.len(); i++) printf("%zu 0x%08x\n", i, s.start[i]);
      emit_bin("xvs", dev.global_shader_variants[GLOBAL_SH_VS_BLIT]);
      // the sampler's first word with the linear filter (r3d_src_common makes the nearest one)
      printf("SAMPLIN 0x%08x\n", A6XX_TEX_SAMP_0_XY_MAG(tu6_tex_filter(VK_FILTER_LINEAR, false)) | A6XX_TEX_SAMP_0_XY_MIN(tu6_tex_filter(VK_FILTER_LINEAR, false)) | A6XX_TEX_SAMP_0_WRAP_S(A6XX_TEX_CLAMP_TO_EDGE) | A6XX_TEX_SAMP_0_WRAP_T(A6XX_TEX_CLAMP_TO_EDGE) | A6XX_TEX_SAMP_0_WRAP_R(A6XX_TEX_CLAMP_TO_EDGE) | 0x60000);
      g_cmd = &cmd;
   }
   for (auto &kv : cmd.consts) { printf("CONST 0x%llx", (unsigned long long)kv.first); for (auto w : kv.second) printf(" 0x%08x", w); printf("\n"); }
   emit_bin("vs", dev.global_shader_variants[GLOBAL_SH_VS_CLEAR]);
   emit_bin("fs", dev.global_shader_variants[GLOBAL_SH_FS_CLEAR1]);
   return 0;
}
