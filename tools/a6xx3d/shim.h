// SPDX-License-Identifier: MIT OR Apache-2.0
// The few types of Turnip (Mesa's Vulkan driver) that its state emitters touch, as plain recorders: a command stream that is an array, a device with the a630's properties
// and the two blit shaders, a command buffer with the state the emitters look at. The emitters themselves are Mesa's, extracted by extract.py.
#pragma once
#include <assert.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <stdbool.h>
#include <vector>
#include <map>
#include "util/macros.h"
#include "adreno_common.xml.h"
#include "util/bitscan.h"
#include "util/u_math.h"
#include "util/format/u_format.h"
#include "nir.h"
#include "nir_builder.h"
#include "ir3/ir3_compiler.h"
#include "ir3/ir3_shader.h"
#include "ir3/ir3_nir.h"
#include "freedreno_gpu_event.h"
#include "freedreno_dev_info.h"
#include "adreno_common.xml.h"
#include "adreno_pm4.xml.h"
#include "a6xx.xml.h"
#include "freedreno_pm4.h"

#define COND(bool, val) ((bool) ? (val) : 0)
#define CONDREG(reg, val) COND(VALIDREG(reg), (val))
#define VALIDREG(r) ((r) != regid(63, 0))

struct tu_bo { uint64_t iova; };
struct tu_device;
struct tu_cs {
   struct tu_device *device; uint32_t cond_stack_depth = 0;
   uint32_t *start, *cur, *reserved_end;
   std::vector<uint32_t> store;
   tu_cs() { store.resize(1 << 16); start = cur = store.data(); reserved_end = start + store.size(); }
   size_t len() const { return cur - start; }
};
static inline void tu_cs_reserve(struct tu_cs *, uint32_t) {}
static inline void tu_cs_emit(struct tu_cs *cs, uint32_t v) { *cs->cur++ = v; }
static inline void tu_cs_emit_array(struct tu_cs *cs, const uint32_t *v, uint32_t n) { memcpy(cs->cur, v, 4 * n); cs->cur += n; }
static inline void tu_cs_emit_pkt4(struct tu_cs *cs, uint16_t reg, uint16_t cnt) { tu_cs_emit(cs, pm4_pkt4_hdr(reg, cnt)); }
static inline void tu_cs_emit_pkt7(struct tu_cs *cs, uint8_t op, uint16_t cnt) { tu_cs_emit(cs, pm4_pkt7_hdr(op, cnt)); }
static inline void tu_cs_emit_wfi(struct tu_cs *cs) { tu_cs_emit_pkt7(cs, CP_WAIT_FOR_IDLE, 0); }
static inline void tu_cs_emit_qw(struct tu_cs *cs, uint64_t v) { tu_cs_emit(cs, (uint32_t)v); tu_cs_emit(cs, (uint32_t)(v >> 32)); }
static inline void tu_cs_emit_write_reg(struct tu_cs *cs, uint16_t reg, uint32_t v) { tu_cs_emit_pkt4(cs, reg, 1); tu_cs_emit(cs, v); }

#define fd_reg_pair tu_reg_value
#include "cs_macros.inc"   // tu_reg_value, a6xx-pack.xml.h and tu_cs_emit_regs: cut out of tu_cs.h by build.sh

#define MAX_VERTEX_ATTRIBS 32
#include <vulkan/vulkan_core.h>
// the parts of Mesa's Vulkan runtime that the blend emitter reads
struct vk_color_blend_attachment_state { bool blend_enable; uint8_t src_color_blend_factor, dst_color_blend_factor, color_blend_op, src_alpha_blend_factor, dst_alpha_blend_factor, alpha_blend_op, write_mask; };
struct vk_color_blend_state { bool logic_op_enable; uint8_t logic_op; uint32_t color_write_enables; uint8_t attachment_count; struct vk_color_blend_attachment_state attachments[8]; float blend_constants[4]; };
struct vk_color_attachment_location_state { uint8_t color_map[8]; };
#define MESA_VK_ATTACHMENT_UNUSED 0xff

enum global_shader {
   GLOBAL_SH_VS_BLIT, GLOBAL_SH_VS_CLEAR, GLOBAL_SH_FS_BLIT, GLOBAL_SH_FS_BLIT_ZSCALE, GLOBAL_SH_FS_COPY_MS, GLOBAL_SH_FS_COPY_MS_HALF,
   GLOBAL_SH_FS_CLEAR0, GLOBAL_SH_FS_CLEAR1, GLOBAL_SH_FS_CLEAR2, GLOBAL_SH_FS_CLEAR3, GLOBAL_SH_FS_CLEAR4, GLOBAL_SH_FS_CLEAR5, GLOBAL_SH_FS_CLEAR6, GLOBAL_SH_FS_CLEAR7,
   GLOBAL_SH_COUNT,
};
struct tu_pvtmem_config { uint64_t iova; uint32_t per_fiber_size, per_sp_size; bool per_wave; };
struct tu_cs_memory { uint32_t *map; uint64_t iova; };
struct tu_cache_state { uint32_t flush_bits, pending_flush_bits; };
struct tu_physical_device { const struct fd_dev_info *info; uint32_t gmem_size, ccu_offset_gmem, ccu_offset_bypass, ccu_depth_offset_bypass; uint32_t vpc_attr_buf_size_gmem, vpc_attr_buf_size_bypass, vpc_attr_buf_offset_gmem, vpc_attr_buf_offset_bypass; };
struct tu_device {
   const struct tu_physical_device *physical_device;
   struct ir3_compiler *compiler;
   struct ir3_shader_variant *global_shader_variants[GLOBAL_SH_COUNT];
   uint64_t global_shader_va[GLOBAL_SH_COUNT];
   struct tu_bo *global_bo; int cmdbuf_start_a725_quirk_entry;
   void *dbg_cmdbuf_stomp_cs, *dbg_renderpass_stomp_cs;
   struct { struct { struct tu_bo *bo; uint32_t offset, size; } ; } bin_preamble_entry_unused;
   struct { struct tu_bo *bo; uint32_t offset; uint32_t size; } bin_preamble_entry;
};
struct tu_cmd_buffer {
   struct tu_device *device;
   struct { bool pass; uint32_t ccu_state; uint32_t dirty; struct tu_cache_state cache; bool prim_generated_query_running_before_rp, predication_active; } state;
   struct tu_cs sub_cs; int vk;
   // where the blit constants went: iova -> the vec4s
   std::map<uint64_t, std::vector<uint32_t>> consts;
   uint64_t next_const = 0x9999000000000000ull;
};
static struct tu_cmd_buffer *g_cmd;
// (count units of `size` dwords, aligned to `size`; the address is a marker the generator finds again: 0x9999 in the high half, the allocation number in the low)
static inline VkResult tu_cs_alloc(struct tu_cs *, uint32_t count, uint32_t size, struct tu_cs_memory *mem) {
   uint64_t iova = g_cmd->next_const; g_cmd->next_const += 0x1000;
   auto &v = g_cmd->consts[iova]; v.resize(count * size);
   mem->map = v.data(); mem->iova = iova; return VK_SUCCESS;
}
static inline void vk_command_buffer_set_error(void *, VkResult) {}

struct tu6_global { uint8_t pad[0x100]; uint32_t seqno_dummy[4]; uint8_t pad2[0x100]; alignas(128) uint8_t bcolor_builtin[0x400]; };
#define gb_offset(member) offsetof(struct tu6_global, member)
#define global_iova(cmd, member) ((cmd)->device->global_bo->iova + gb_offset(member))
#define BITMASK_ENUM(x) uint32_t
#define TU_DEBUG(x) false
static inline void tu_cs_emit_call(struct tu_cs *, void *) { assert(!"a debug-only call"); }
static inline void tu_cs_emit_ib(struct tu_cs *, void *) { assert(!"a quirk-only call"); }
static inline void tu_cs_sanity_check(struct tu_cs *) {}
static inline uint64_t tu_cs_emit_data_nop(struct tu_cs *cs, const uint32_t *data, uint32_t size, uint32_t align) {
   tu_cs_emit_pkt7(cs, CP_NOP, size); tu_cs_emit_array(cs, data, size); return 0x6666000000000000ull; }
// (constants of A7XX-only branches: the code is compiled for both generations, only the A6XX one runs)
#define TU_TESS_FACTOR_SIZE (8 * 1024)
#define TU_TESS_PARAM_SIZE (128 * 1024)
#define A6XX_TEX_CONST_DWORDS 16
