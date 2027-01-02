//! The 3D pipeline: a solid rectangle drawn as a two-vertex RECTLIST, the way Turnip's blitter (`r3d_*` in `tu_clear_blit.cc`) does it on an Adreno 630.
//!
//! The state is not typed in here: [`crate::r3d_words`] holds the words Mesa's own emitters produce (`tools/a6xx3d` compiles them against a recording shim and cuts the
//! result into sections, leaving the 64-bit addresses as holes). This module fills the holes, builds the two constant loads (inline instead of Turnip's indirect ones, so no
//! memory is needed for them) and ends with the cache flush and the completion word.
//!
//! What the driver provides, in GPU address space: a 128-byte aligned image of [`shader_image`] (the two shaders, 256 bytes), a page ([`Pipeline3d::global`], its offset 0x200
//! is the border-colour base: never read by these shaders but it must be a valid address) and the destination.

use crate::blit2d::{CACHE_FLUSH_OFFSET, CCU_FLUSH_OFFSET};
use crate::cmd::{event, pkt4, pkt7, CmdBuf};
use crate::r3d_words::*;
use crate::{Error, Rect, Scratch, COMPLETION_OFFSET};

/// `CP_LOAD_STATE6_GEOM` / `_FRAG`.
const CP_LOAD_STATE6_GEOM: u32 = 50;
const CP_LOAD_STATE6_FRAG: u32 = 52;
/// `ST6_CONSTANTS`, `SS6_DIRECT`, `SB6_VS_SHADER`, `SB6_FS_SHADER` (cross-checked against Turnip's own words by the tests).
const ST6_CONSTANTS: u32 = 1;
const SB6_VS_SHADER: u32 = 8;
const SB6_FS_SHADER: u32 = 12;
#[cfg(test)]
const CP_SET_AMBLE: u32 = 85;

/// Where the shaders, the global page and the texture block are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pipeline3d {
    /// The GPU address of the shader image ([`shader_image`], 1024 bytes): a multiple of 128.
    pub shaders: u64,
    /// Whether every operation starts with the static state ([`Pipeline3d::init`]). Off, the caller has emitted it once and nothing (the 2D engine, another client's commands) has touched the registers since.
    pub with_init: bool,
    /// The GPU address of 80 bytes the driver fills with [`texture_block`] before a [`Pipeline3d::blit_rect`]: a multiple of 64.
    pub texture: u64,
    /// The GPU address of a page the pipeline's static state points at (the border-colour table): a multiple of 128, at least 0x600 bytes of valid memory.
    pub global: u64,
}

/// How the rectangle's colour combines with what is already in the target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Blend {
    /// The colour replaces the target's.
    None,
    /// Straight alpha: `src * a + dst * (1 - a)`.
    Over,
    /// Premultiplied alpha: `src + dst * (1 - a)`.
    Premultiplied,
    /// The source scaled by a constant, the target's pixels dropped: `src * k / 255`, alpha too (a premultiplied picture faded by `k`, drawn into an empty
    /// picture first; that one is then drawn [`Premultiplied`](Self::Premultiplied)).
    Scaled(u8),
}

/// A linear RGBA8 render target.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Target {
    /// Address of the first row: a multiple of 64.
    pub addr: u64,
    /// Bytes from one row to the next: a multiple of 64.
    pub pitch: u32,
    /// Rows.
    pub height: u32,
}

/// A corner of a triangle: a position in target pixels (the origin is the target's first pixel, y down) and a colour (floats 0..1) that is interpolated across the triangle.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Vertex {
    pub x: f32,
    pub y: f32,
    pub rgba: [f32; 4],
}

/// Bytes of one vertex of a mesh in memory ([`vertex_words`]).
pub const VERTEX_BYTES: u32 = 12;

/// A vertex as the mesh pipeline reads it from the vertex buffer: x and y as floats (4 bytes each), then red, green, blue and alpha as one byte each (colour 0..1 scaled to 0..255).
pub fn vertex_words(v: &Vertex) -> [u32; 3] {
    let b = |f: f32| (f.clamp(0.0, 1.0) * 255.0 + 0.5) as u32;
    [v.x.to_bits(), v.y.to_bits(), b(v.rgba[0]) | b(v.rgba[1]) << 8 | b(v.rgba[2]) << 16 | b(v.rgba[3]) << 24]
}

/// Bytes of one vertex of a textured mesh in memory ([`textured_vertex_words`]).
pub const TEXTURED_VERTEX_BYTES: u32 = 16;

/// A vertex of a textured mesh: the position (as for [`vertex_words`]) and the place in the source image it takes its colour from, in texels (0 is the left or top edge of the first texel).
pub fn textured_vertex_words(x: f32, y: f32, u: f32, v: f32) -> [u32; 4] {
    [x.to_bits(), y.to_bits(), u.to_bits(), v.to_bits()]
}

/// How a texture is sampled between texel centres.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Filter {
    /// The nearest texel: exact copies and pixel art.
    Nearest,
    /// A mix of the four nearest (the texels' centres are half a texel in from their edges).
    Linear,
}

/// How a mesh's positions are moved before they are drawn: `x + x_add`, `y * y_mul + y_add`. The identity is `{0, 1, 0}`; a display buffer whose rows are not 64 bytes apart is drawn as two
/// surfaces of every other row, each with `y_mul` 0.5 and the `y_add` that keeps the pixel centres on the buffer's rows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Transform {
    pub x_add: f32,
    pub y_mul: f32,
    pub y_add: f32,
}

/// A linear RGBA8 image used as a texture: the source of a [`Pipeline3d::blit_rect`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Source {
    /// Address of the first row: a multiple of 64.
    pub addr: u64,
    /// Bytes from one row to the next: a multiple of 64.
    pub pitch: u32,
    pub width: u32,
    pub height: u32,
}

/// The eight shaders' binaries (1024 bytes): copy them to the address in [`Pipeline3d::shaders`].
pub fn shader_image() -> &'static [u32; 256] {
    &SHADERS
}

/// The texture descriptor and the sampler for `src` (20 words = 80 bytes): the words Turnip's `r3d_src_buffer` builds (RGBA8 unorm, nearest filter, clamped, unnormalised
/// coordinates). The driver copies them to the address in [`Pipeline3d::texture`] before the blit.
pub fn texture_block(src: &Source) -> [u32; 20] {
    texture_block_filtered(src, Filter::Nearest)
}

/// [`texture_block`] with the sampler's filter chosen.
pub fn texture_block_filtered(src: &Source, filter: Filter) -> [u32; 20] {
    let mut t = [0u32; 20];
    t.copy_from_slice(&TEXTURE[..20]);
    t[1] = t[1] & !(TEX_WIDTH.1 | TEX_HEIGHT.1) | (src.width << TEX_WIDTH.0) & TEX_WIDTH.1 | (src.height << TEX_HEIGHT.0) & TEX_HEIGHT.1;
    t[2] = t[2] & !TEX_PITCH.1 | (src.pitch << TEX_PITCH.0) & TEX_PITCH.1;
    t[4] = src.addr as u32;
    t[5] = (src.addr >> 32) as u32;
    if filter == Filter::Linear {
        t[16] = SAMPLER_LINEAR;
    }
    t
}

#[derive(Clone, Copy)]
enum Shaders {
    Clear,
    Blit,
    Triangle,
    Mesh,
    TexMesh,
}

struct Bases {
    vs: u64,
    fs: u64,
    global: u64,
    dst: u64,
    tex: u64,
    verts: u64,
}

fn fill_holes(words: &mut [u32], holes: &[(usize, Hole)], b: &Bases) {
    for &(i, h) in holes {
        // (the generator left an offset in the low word and zero in the high one)
        let off = words[i] as u64;
        let base = match h {
            Hole::Vs => b.vs,
            Hole::Fs => b.fs,
            Hole::Global | Hole::GlobalSeqno => b.global,
            Hole::Dst => b.dst,
            Hole::Tex => b.tex,
            Hole::Verts => b.verts,
            // an empty amble: Turnip's bin preamble belongs to its renderpass path, which this does not use
            Hole::Preamble => 0,
            Hole::Src => unreachable!("the source address is only in the texture block"),
        };
        let a = if h == Hole::Preamble { 0 } else { base + off };
        words[i] = a as u32;
        words[i + 1] = (a >> 32) as u32;
    }
}

fn put_section<const N: usize, const M: usize>(c: &mut CmdBuf<N>, words: &[u32; M], holes: &[(usize, Hole)], b: &Bases) {
    let mut w = *words;
    fill_holes(&mut w, holes, b);
    for v in w {
        c.put(v);
    }
}

/// A constant load with the data inline: `units` vec4s at constant `0` of the vertex or fragment shader.
fn load_consts<const N: usize>(c: &mut CmdBuf<N>, opcode: u32, block: u32, data: &[u32]) {
    let units = (data.len() / 4) as u32;
    c.put(pkt7(opcode, 3 + data.len() as u32));
    // CP_LOAD_STATE6_0: dst offset 0 (bits 0-13), state type (14-15), state source SS6_DIRECT = 0 (16-17), state block (18-21), number of units (22-)
    c.put(ST6_CONSTANTS << 14 | block << 18 | units << 22);
    c.put(0); // no external address
    c.put(0);
    for &d in data {
        c.put(d);
    }
}

/// `RB_MRT0_BLEND_CONTROL` for [`Blend::Scaled`]: RGB source factor CONSTANT_ALPHA (bits 0-4), opcode ADD, destination factor ZERO (bits 8-12), and the same for alpha
/// (bits 16-20, 24-28).
const BLEND_SCALED_CONTROL: u32 = 14 | 14 << 16;
/// The blend constant's alpha (`RB_BLEND_ALPHA_F32`, a float).
const RB_BLEND_ALPHA_F32: u32 = 0x8863;

fn put_blend<const N: usize>(c: &mut CmdBuf<N>, blend: Blend) {
    // (the blend state is written after the setup's own, which had it off)
    match blend {
        Blend::None => {}
        Blend::Over => BLEND_OVER.iter().for_each(|&v| c.put(v)),
        Blend::Premultiplied => BLEND_PREMUL.iter().for_each(|&v| c.put(v)),
        Blend::Scaled(k) => {
            // (Turnip's premultiplied state, its last word the blend control: colour and alpha both CONSTANT_ALPHA (14) times the source plus ZERO times the target;
            // the constant in RB_BLEND_ALPHA_F32)
            let n = BLEND_PREMUL.len();
            BLEND_PREMUL[..n - 1].iter().for_each(|&v| c.put(v));
            c.put(BLEND_SCALED_CONTROL);
            c.put(pkt4(RB_BLEND_ALPHA_F32, 1));
            c.put((k as f32 / 255.0).to_bits());
        }
    }
}

/// The destination: the marker pitches (in units of 64 bytes) are replaced.
fn put_dst<const N: usize>(c: &mut CmdBuf<N>, dst: &Target, b: &Bases) {
    let mut d = DST;
    d[2] = dst.pitch >> 6;
    d[3] = (dst.pitch as u64 * dst.height as u64).div_ceil(4096) as u32 * (4096 >> 6);
    fill_holes(&mut d, &DST_HOLES, b);
    for v in d {
        c.put(v);
    }
}

fn finish<const N: usize>(c: &mut CmdBuf<N>, scratch: &Scratch, seq: u32) -> Result<(), Error> {
    for v in DRAW {
        c.put(v);
    }
    for v in TEARDOWN {
        c.put(v);
    }
    // the target was written through the colour cache: flush it to memory, then the GPU's other caches; the last write says "done"
    c.event_ts(event::PC_CCU_FLUSH_COLOR_TS, scratch.addr + CCU_FLUSH_OFFSET, seq);
    c.event_ts(event::CACHE_FLUSH_TS, scratch.addr + CACHE_FLUSH_OFFSET, seq);
    c.event_ts(event::CACHE_FLUSH_TS, scratch.addr + COMPLETION_OFFSET, seq);
    c.words().map(|_| ())
}

fn check_target(dst: &Target) -> Result<(), Error> {
    if dst.pitch == 0 || !dst.pitch.is_multiple_of(64) || dst.pitch >> 6 > 0xFFFF {
        return Err(Error::Pitch);
    }
    if !dst.addr.is_multiple_of(64) {
        return Err(Error::Address);
    }
    if dst.height == 0 {
        return Err(Error::Rect);
    }
    Ok(())
}

fn check(dst: &Target, r: &Rect) -> Result<(), Error> {
    check_target(dst)?;
    // (the vertex shader takes positions as floats; the window scissor Turnip sets is 0x3fff)
    if r.w == 0 || r.h == 0 || r.x + r.w > 0x3FFF || r.y + r.h > 0x3FFF || r.y + r.h > dst.height || dst.height == 0 {
        return Err(Error::Rect);
    }
    Ok(())
}

impl Pipeline3d {
    fn bases(&self, shaders: Shaders, dst: u64) -> Bases {
        // (the shader image: clear vs, fs; blit vs, fs; triangle vs, fs; mesh vs, which shares the triangle's fs; textured mesh vs, which shares the blit's fs)
        let (vs, fs) = match shaders {
            Shaders::Clear => (0, 1),
            Shaders::Blit => (2, 3),
            Shaders::Triangle => (4, 5),
            Shaders::Mesh => (6, 5),
            Shaders::TexMesh => (7, 3),
        };
        Bases { vs: self.shaders + 128 * vs, fs: self.shaders + 128 * fs, global: self.global, dst, tex: self.texture, verts: 0 }
    }

    /// The static state of the 3D pipeline (`tu6_init_hw`): once at the start of a batch of 3D work, and again after anything else (the 2D engine) has touched the registers.
    pub fn init<const N: usize>(&self, c: &mut CmdBuf<N>) {
        put_section(c, &INIT, &INIT_HOLES, &self.bases(Shaders::Clear, 0));
    }

    fn start<const N: usize>(&self, c: &mut CmdBuf<N>) {
        // The colour cache keeps lines of the targets drawn before (each list flushes it at its end, which writes them back but keeps them): drawing into another picture
        // without dropping them lost some of its lines, while old pixels landed there instead (whole rows of a 32 x 48 blur level stayed as they were, measured on the
        // phone). The 2D path's prelude drops them the same way.
        c.event(event::PC_CCU_INVALIDATE_COLOR);
        c.event(event::PC_CCU_INVALIDATE_DEPTH);
        self.state(c);
    }

    fn state<const N: usize>(&self, c: &mut CmdBuf<N>) {
        if self.with_init {
            self.init(c);
        }
    }

    /// Fill `r` of `dst` with `rgba` (floats 0..1, converted by the pipeline to the target's 8-bit unorm). Everything from the state to the cache flush; `seq` is written to
    /// `scratch`'s completion word when the pixels are in memory.
    pub fn fill_rect<const N: usize>(&self, c: &mut CmdBuf<N>, scratch: &Scratch, seq: u32, dst: &Target, r: Rect, rgba: [f32; 4]) -> Result<(), Error> {
        self.fill_rect_blend(c, scratch, seq, dst, r, rgba, Blend::None)
    }

    /// [`Pipeline3d::fill_rect`] combining the colour with the target's by `blend` (the alpha is `rgba[3]`; the target is read, so its cache lines must be coherent with the GPU).
    #[allow(clippy::too_many_arguments)]
    pub fn fill_rect_blend<const N: usize>(&self, c: &mut CmdBuf<N>, scratch: &Scratch, seq: u32, dst: &Target, r: Rect, rgba: [f32; 4], blend: Blend) -> Result<(), Error> {
        check(dst, &r)?;
        self.start(c);
        let b = self.bases(Shaders::Clear, dst.addr);
        put_section(c, &SETUP, &SETUP_HOLES, &b);
        put_blend(c, blend);
        load_consts(c, CP_LOAD_STATE6_FRAG, SB6_FS_SHADER, &rgba.map(f32::to_bits));
        // the destination: the marker pitches (in units of 64 bytes) are replaced
        put_dst(c, dst, &b);
        // the two corners of the rectangle (destination x, y, source x, y; the source is not used)
        let (x0, y0, x1, y1) = (r.x as f32, r.y as f32, (r.x + r.w) as f32, (r.y + r.h) as f32);
        load_consts(c, CP_LOAD_STATE6_GEOM, SB6_VS_SHADER, &[x0.to_bits(), y0.to_bits(), 0, 0, x1.to_bits(), y1.to_bits(), 0, 0]);
        finish(c, scratch, seq)
    }

    /// Draw the triangle `v` into `dst`, colours interpolated between its corners, combined with what is in `dst` by `blend` (the interpolated alpha). Positions are in pixels of
    /// `dst`; a pixel is covered by the usual rules (its centre inside; top-left edges owned). Both orientations are drawn.
    pub fn triangle<const N: usize>(&self, c: &mut CmdBuf<N>, scratch: &Scratch, seq: u32, dst: &Target, v: &[Vertex; 3], blend: Blend) -> Result<(), Error> {
        check_target(dst)?;
        for p in v {
            // (the window scissor Turnip sets is 0x3fff pixels; a NaN fails both comparisons)
            if !(p.x >= 0.0 && p.x <= 16383.0 && p.y >= 0.0 && p.y <= dst.height.min(16383) as f32) {
                return Err(Error::Rect);
            }
        }
        self.start(c);
        let b = self.bases(Shaders::Triangle, dst.addr);
        put_section(c, &SETUP_TRI, &SETUP_TRI_HOLES, &b);
        put_blend(c, blend);
        put_dst(c, dst, &b);
        let mut k = [0u32; 24];
        for (i, p) in v.iter().enumerate() {
            k[8 * i] = p.x.to_bits();
            k[8 * i + 1] = p.y.to_bits();
            for j in 0..4 {
                k[8 * i + 4 + j] = p.rgba[j].to_bits();
            }
        }
        load_consts(c, CP_LOAD_STATE6_GEOM, SB6_VS_SHADER, &k);
        for w in DRAW_TRI {
            c.put(w);
        }
        for w in TEARDOWN {
            c.put(w);
        }
        c.event_ts(event::PC_CCU_FLUSH_COLOR_TS, scratch.addr + CCU_FLUSH_OFFSET, seq);
        c.event_ts(event::CACHE_FLUSH_TS, scratch.addr + CACHE_FLUSH_OFFSET, seq);
        c.event_ts(event::CACHE_FLUSH_TS, scratch.addr + COMPLETION_OFFSET, seq);
        c.words().map(|_| ())
    }

    /// Before the first [`mesh_draw`](Self::mesh_draw) or [`textured_mesh_draw`](Self::textured_mesh_draw) of a batch into one target: wait for what was drawn
    /// before and drop what the colour caches hold of it.
    pub fn begin<const N: usize>(&self, c: &mut CmdBuf<N>) {
        c.wait_for_idle();
        c.event(event::PC_CCU_INVALIDATE_COLOR);
        c.event(event::PC_CCU_INVALIDATE_DEPTH);
    }

    /// After a batch's last draw: the colour cache goes to memory, and the completion word is written (`seq`), which the driver waits for.
    pub fn end<const N: usize>(c: &mut CmdBuf<N>, scratch: &Scratch, seq: u32) {
        c.event_ts(event::PC_CCU_FLUSH_COLOR_TS, scratch.addr + CCU_FLUSH_OFFSET, seq);
        c.event_ts(event::CACHE_FLUSH_TS, scratch.addr + CACHE_FLUSH_OFFSET, seq);
        c.event_ts(event::CACHE_FLUSH_TS, scratch.addr + COMPLETION_OFFSET, seq);
    }

    /// Draw `count` vertices (a multiple of 3) of a triangle list that the GPU reads from `verts` (each [`VERTEX_BYTES`] bytes, see [`vertex_words`]; a multiple of 4 as an address) into `dst`,
    /// colours interpolated between the corners, combined with what is in `dst` by `blend`. The positions go through `t` first. Nothing outside `clip` (in `dst`'s pixels) is written, however wrong
    /// the vertices are. The vertex data must be in memory the GPU reads coherently (the driver cleans it before).
    #[allow(clippy::too_many_arguments)]
    pub fn mesh<const N: usize>(&self, c: &mut CmdBuf<N>, scratch: &Scratch, seq: u32, dst: &Target, clip: Rect, verts: u64, count: u32, t: Transform, blend: Blend) -> Result<(), Error> {
        Self::check_mesh(dst, clip, verts, count, t)?;
        self.start(c);
        self.mesh_body(c, dst, clip, verts, count, t, blend);
        Self::end(c, scratch, seq);
        c.words().map(|_| ())
    }

    /// [`mesh`](Self::mesh) as one draw of a batch ([`begin`](Self::begin), draws into the same target, [`end`](Self::end)): nothing is flushed or waited for.
    #[allow(clippy::too_many_arguments)]
    pub fn mesh_draw<const N: usize>(&self, c: &mut CmdBuf<N>, dst: &Target, clip: Rect, verts: u64, count: u32, t: Transform, blend: Blend) -> Result<(), Error> {
        Self::check_mesh(dst, clip, verts, count, t)?;
        self.state(c);
        self.mesh_body(c, dst, clip, verts, count, t, blend);
        c.wait_for_idle();
        c.words().map(|_| ())
    }

    fn check_mesh(dst: &Target, clip: Rect, verts: u64, count: u32, t: Transform) -> Result<(), Error> {
        check_target(dst)?;
        let width = (dst.pitch / 4).min(0x4000);
        if clip.w == 0 || clip.h == 0 || clip.x + clip.w > width || clip.y + clip.h > dst.height.min(0x4000) {
            return Err(Error::Rect);
        }
        if !verts.is_multiple_of(4) {
            return Err(Error::Address);
        }
        if count == 0 || !count.is_multiple_of(3) || count > 0xFFFF || ![t.x_add, t.y_mul, t.y_add].iter().all(|v| v.is_finite()) {
            return Err(Error::Rect);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn mesh_body<const N: usize>(&self, c: &mut CmdBuf<N>, dst: &Target, clip: Rect, verts: u64, count: u32, t: Transform, blend: Blend) {
        let mut b = self.bases(Shaders::Mesh, dst.addr);
        b.verts = verts;
        let mut w = SETUP_MESH;
        fill_holes(&mut w, &SETUP_MESH_HOLES, &b);
        w[MESH_SIZE_AT] = count * VERTEX_BYTES;
        w[MESH_STRIDE_AT] = VERTEX_BYTES;
        for v in w {
            c.put(v);
        }
        put_blend(c, blend);
        // the window scissor: GRAS_SC_WINDOW_SCISSOR_TL and BR (the setup left it at the largest)
        c.put(pkt4(0x80f0, 2));
        c.put(clip.x | clip.y << 16);
        c.put((clip.x + clip.w - 1) | (clip.y + clip.h - 1) << 16);
        put_dst(c, dst, &b);
        load_consts(c, CP_LOAD_STATE6_GEOM, SB6_VS_SHADER, &[t.x_add.to_bits(), t.y_mul.to_bits(), t.y_add.to_bits(), 0]);
        let mut d = DRAW_MESH;
        d[3] = count;
        for v in d {
            c.put(v);
        }
        for v in TEARDOWN {
            c.put(v);
        }
    }

    /// [`Pipeline3d::mesh`] with a texture: each vertex ([`TEXTURED_VERTEX_BYTES`] bytes, [`textured_vertex_words`]) has a place in `src` and the pixels take the (interpolated) texel there, combined with `dst`
    /// by `blend`. The driver must have written [`texture_block_filtered`] of `src` to [`Pipeline3d::texture`]. Places outside the image take the nearest edge texel.
    #[allow(clippy::too_many_arguments)]
    pub fn textured_mesh<const N: usize>(&self, c: &mut CmdBuf<N>, scratch: &Scratch, seq: u32, dst: &Target, clip: Rect, verts: u64, count: u32, src: &Source, t: Transform, blend: Blend) -> Result<(), Error> {
        Self::check_textured(dst, clip, verts, count, src, t)?;
        self.start(c);
        self.textured_body(c, dst, clip, verts, count, t, blend);
        Self::end(c, scratch, seq);
        c.words().map(|_| ())
    }

    /// [`textured_mesh`](Self::textured_mesh) as one draw of a batch (see [`mesh_draw`](Self::mesh_draw)). Each draw of a batch needs its own
    /// [`texture`](Self::texture) block: the GPU reads it when it draws.
    #[allow(clippy::too_many_arguments)]
    pub fn textured_mesh_draw<const N: usize>(&self, c: &mut CmdBuf<N>, dst: &Target, clip: Rect, verts: u64, count: u32, src: &Source, t: Transform, blend: Blend) -> Result<(), Error> {
        Self::check_textured(dst, clip, verts, count, src, t)?;
        self.state(c);
        self.textured_body(c, dst, clip, verts, count, t, blend);
        c.wait_for_idle();
        c.words().map(|_| ())
    }

    fn check_textured(dst: &Target, clip: Rect, verts: u64, count: u32, src: &Source, t: Transform) -> Result<(), Error> {
        check_target(dst)?;
        let width = (dst.pitch / 4).min(0x4000);
        if clip.w == 0 || clip.h == 0 || clip.x + clip.w > width || clip.y + clip.h > dst.height.min(0x4000) {
            return Err(Error::Rect);
        }
        if !verts.is_multiple_of(4) || src.pitch == 0 || !src.pitch.is_multiple_of(64) || !src.addr.is_multiple_of(64) {
            return Err(if verts.is_multiple_of(4) && src.addr.is_multiple_of(64) { Error::Pitch } else { Error::Address });
        }
        if src.width == 0 || src.height == 0 || src.width > 0x3FFF || src.height > 0x3FFF {
            return Err(Error::Rect);
        }
        if count == 0 || !count.is_multiple_of(3) || count > 0xFFFF || ![t.x_add, t.y_mul, t.y_add].iter().all(|v| v.is_finite()) {
            return Err(Error::Rect);
        }
        Ok(())
    }

    #[allow(clippy::too_many_arguments)]
    fn textured_body<const N: usize>(&self, c: &mut CmdBuf<N>, dst: &Target, clip: Rect, verts: u64, count: u32, t: Transform, blend: Blend) {
        // the texture cache must not hold what the source used to be: the CPU rewrites the pictures this samples (the screen buffer) between draws
        c.event(event::CACHE_INVALIDATE);
        let mut b = self.bases(Shaders::TexMesh, dst.addr);
        b.verts = verts;
        let mut w = SETUP_TEXMESH;
        fill_holes(&mut w, &SETUP_TEXMESH_HOLES, &b);
        w[TEXMESH_SIZE_AT] = count * TEXTURED_VERTEX_BYTES;
        w[TEXMESH_STRIDE_AT] = TEXTURED_VERTEX_BYTES;
        for v in w {
            c.put(v);
        }
        put_blend(c, blend);
        c.put(pkt4(0x80f0, 2));
        c.put(clip.x | clip.y << 16);
        c.put((clip.x + clip.w - 1) | (clip.y + clip.h - 1) << 16);
        put_section(c, &SRC, &SRC_HOLES, &b);
        put_dst(c, dst, &b);
        load_consts(c, CP_LOAD_STATE6_GEOM, SB6_VS_SHADER, &[t.x_add.to_bits(), t.y_mul.to_bits(), t.y_add.to_bits(), 0]);
        let mut d = DRAW_TEXMESH;
        d[3] = count;
        for v in d {
            c.put(v);
        }
        for v in TEARDOWN {
            c.put(v);
        }
    }

    /// Copy the `r.w` x `r.h` pixels at `src_xy` of `src` to `r` of `dst` by drawing a textured rectangle (the source is sampled with nearest filtering, so this is a copy), combined with
    /// what is in `dst` by `blend` (the pixels' own alpha). The driver must have written [`texture_block`] of `src` to [`Pipeline3d::texture`]; both images must be flushed to memory.
    #[allow(clippy::too_many_arguments)]
    pub fn blit_rect<const N: usize>(&self, c: &mut CmdBuf<N>, scratch: &Scratch, seq: u32, dst: &Target, r: Rect, src: &Source, src_xy: (u32, u32), blend: Blend) -> Result<(), Error> {
        check(dst, &r)?;
        if src.pitch == 0 || !src.pitch.is_multiple_of(64) || !src.addr.is_multiple_of(64) {
            return Err(if src.addr.is_multiple_of(64) { Error::Pitch } else { Error::Address });
        }
        if src_xy.0 + r.w > src.width || src_xy.1 + r.h > src.height || src.width > 0x3FFF || src.height > 0x3FFF {
            return Err(Error::Rect);
        }
        self.start(c);
        c.event(event::CACHE_INVALIDATE);
        let b = self.bases(Shaders::Blit, dst.addr);
        put_section(c, &SETUP_BLIT, &SETUP_BLIT_HOLES, &b);
        put_blend(c, blend);
        put_section(c, &SRC, &SRC_HOLES, &b);
        put_dst(c, dst, &b);
        // destination corner and source corner of each of the two vertices (`r3d_coords`)
        let f = |v: u32| (v as f32).to_bits();
        load_consts(c, CP_LOAD_STATE6_GEOM, SB6_VS_SHADER, &[f(r.x), f(r.y), f(src_xy.0), f(src_xy.1), f(r.x + r.w), f(r.y + r.h), f(src_xy.0 + r.w), f(src_xy.1 + r.h)]);
        finish(c, scratch, seq)
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::cmd::pkt4;
    use std::vec::Vec;

    const P: Pipeline3d = Pipeline3d { shaders: 0x0000_0001_2345_6000, texture: 0x0000_0005_0000_0a00, with_init: true, global: 0x0000_0002_0000_8000 };
    const SCRATCH: Scratch = Scratch { addr: 0x0000_0003_0000_1000 };
    const DST: Target = Target { addr: 0x0000_0004_8765_0000, pitch: 4352, height: 2340 };

    /// The two events every 3D operation starts with (2 words each): the colour and depth caches dropped.
    const PRE: usize = 4;

    fn stream(r: Rect, rgba: [f32; 4]) -> Words {
        let mut c: CmdBuf<1024> = CmdBuf::new();
        P.fill_rect(&mut c, &SCRATCH, 7, &DST, r, rgba).unwrap();
        Words(c.words().unwrap().to_vec())
    }
    struct Words(Vec<u32>);
    const R: Rect = Rect { x: 100, y: 200, w: 200, h: 300 };

    /// All the places where the 64-bit value `a` sits as a (low, high) pair.
    fn at(w: &[u32], a: u64) -> usize {
        w.windows(2).filter(|p| p[0] as u64 | (p[1] as u64) << 32 == a).count()
    }

    #[test]
    fn the_direct_constant_loads_are_turnips_indirect_ones_with_the_source_changed() {
        // Turnip's words: header (opcode 52 / 50, three words), CP_LOAD_STATE6_0 with source SS6_INDIRECT (2 << 16), the address
        assert_eq!(FRAG_CONST_PKT[0] >> 16 & 0x7F, CP_LOAD_STATE6_FRAG);
        assert_eq!(GEOM_CONST_PKT[0] >> 16 & 0x7F, CP_LOAD_STATE6_GEOM);
        let w = stream(R, [0.25, 0.5, 0.75, 1.0]).0;
        let at_frag = w.iter().position(|&v| v == pkt7(CP_LOAD_STATE6_FRAG, 3 + 4)).unwrap();
        assert_eq!(w[at_frag + 1], FRAG_CONST_PKT[1] & !(3 << 16), "same destination, type, block and unit count as Turnip's, source direct");
        assert_eq!(FRAG_CONST_PKT[1] >> 16 & 3, 2, "Turnip's is indirect");
        assert_eq!(&w[at_frag + 2..at_frag + 4], &[0, 0]);
        assert_eq!(&w[at_frag + 4..at_frag + 8], &[0.25f32.to_bits(), 0.5f32.to_bits(), 0.75f32.to_bits(), 1.0f32.to_bits()]);
        let at_geom = w.iter().position(|&v| v == pkt7(CP_LOAD_STATE6_GEOM, 3 + 8)).unwrap();
        assert_eq!(w[at_geom + 1], GEOM_CONST_PKT[1] & !(3 << 16));
        assert_eq!(&w[at_geom + 4..at_geom + 12], &[100f32.to_bits(), 200f32.to_bits(), 0, 0, 300f32.to_bits(), 500f32.to_bits(), 0, 0]);
    }

    #[test]
    fn every_address_is_in_its_place_and_no_marker_is_left() {
        let w = stream(R, [0.0; 4]).0;
        assert_eq!(at(&w, P.shaders), 2, "vertex shader: the stage's address and its preload");
        assert_eq!(at(&w, P.shaders + 128), 2, "fragment shader");
        assert_eq!(at(&w, DST.addr), 1, "the target");
        let g = w.iter().filter(|&&v| v >> 16 == 0x7777).count() + w.iter().filter(|&&v| v >> 16 == 0x1111 || v >> 16 == 0x2222 || v >> 16 == 0x3333 || v >> 16 == 0x4444).count();
        assert_eq!(g, 0, "no marker address is left in the stream");
        // the two border-colour bases, at the offset the generator gave them
        let bc = P.global + INIT[INIT_HOLES[0].0] as u64;
        assert_eq!(at(&w, bc), 2);
        assert_eq!(bc % 128, 0, "aligned as the hardware wants");
        // the empty bin-preamble amble: CP_SET_AMBLE (3 words) with a zero address
        let amble = w.windows(4).position(|p| p[0] == pkt7(CP_SET_AMBLE, 3)).unwrap();
        assert_eq!(&w[amble + 1..amble + 3], &[0, 0]);
    }

    #[test]
    fn the_target_registers_carry_the_pitches_in_units_of_64_bytes() {
        let w = stream(R, [0.0; 4]).0;
        let h = pkt4(0x8822, 6); // RB_MRT_BUF_INFO .. RB_MRT_BASE_GMEM
        let i = w.iter().position(|&v| v == h).unwrap();
        assert_eq!(w[i + 1], 0x30, "unorm 8888, linear, no swap");
        assert_eq!(w[i + 2], 4352 / 64);
        assert_eq!(w[i + 3], (4352u64 * 2340).div_ceil(4096) as u32 * 64);
        assert_eq!(w[i + 4] as u64 | (w[i + 5] as u64) << 32, DST.addr);
    }

    #[test]
    fn every_operation_starts_by_dropping_the_colour_cache() {
        let ev = |e: u32| [pkt7(crate::cmd::op::CP_EVENT_WRITE, 1), e];
        let first: [u32; PRE] = [ev(event::PC_CCU_INVALIDATE_COLOR), ev(event::PC_CCU_INVALIDATE_DEPTH)].concat().try_into().unwrap();
        let fill = stream(R, [0.0; 4]).0;
        let tri = tri(&TRI, Blend::None).unwrap();
        let mesh = mesh(0x1000_0040, 3, CLIP, IDENT, Blend::None).unwrap();
        let tex = textured(3, &SRC, Blend::None).unwrap();
        let blit = blit((0, 0), Blend::None);
        for w in [&fill, &tri, &mesh, &tex, &blit] {
            assert_eq!(&w[..PRE], &first);
            assert_eq!(w[PRE], INIT[0], "then the static state");
        }
    }

    #[test]
    fn the_stream_ends_with_the_draw_the_teardown_and_the_flushes() {
        let w = stream(R, [0.0; 4]).0;
        let n = w.len();
        // three event writes with a timestamp (5 words each) after the teardown
        assert_eq!(&w[n - 15 - TEARDOWN.len()..n - 15], &TEARDOWN);
        assert_eq!(&w[n - 15 - TEARDOWN.len() - DRAW.len()..n - 15 - TEARDOWN.len()], &DRAW);
        assert_eq!(w[n - 1], 7, "the sequence number is the last word");
        assert_eq!(w[n - 15 + 1], event::PC_CCU_FLUSH_COLOR_TS);
        // (the completion word is where the 2D path's is)
        assert_eq!(w[n - 3] as u64 | (w[n - 2] as u64) << 32, SCRATCH.addr + COMPLETION_OFFSET);
    }

    #[test]
    fn bad_targets_and_rectangles_are_refused() {
        let mut c: CmdBuf<1024> = CmdBuf::new();
        let ok = |d: &Target, r: Rect| Pipeline3d::fill_rect(&P, &mut CmdBuf::<1024>::new(), &SCRATCH, 1, d, r, [0.0; 4]);
        assert_eq!(ok(&Target { pitch: 4353, ..DST }, R), Err(Error::Pitch));
        assert_eq!(ok(&Target { pitch: 0, ..DST }, R), Err(Error::Pitch));
        assert_eq!(ok(&Target { addr: DST.addr + 32, ..DST }, R), Err(Error::Address));
        assert_eq!(ok(&DST, Rect { w: 0, ..R }), Err(Error::Rect));
        assert_eq!(ok(&DST, Rect { y: 2300, h: 100, ..R }), Err(Error::Rect), "past the last row");
        assert_eq!(ok(&DST, Rect { x: 0x3000, w: 0x2000, ..R }), Err(Error::Rect), "past the scissor");
        assert_eq!(ok(&DST, R), Ok(()));
        // a command buffer that is too small says so
        let mut small: CmdBuf<100> = CmdBuf::new();
        assert_eq!(P.fill_rect(&mut small, &SCRATCH, 1, &DST, R, [0.0; 4]), Err(Error::Overflow));
        let _ = &mut c;
    }

    #[test]
    fn blending_appends_turnips_blend_state_after_the_setup() {
        let mk = |b| {
            let mut c: CmdBuf<1024> = CmdBuf::new();
            P.fill_rect_blend(&mut c, &SCRATCH, 7, &DST, R, [0.0; 4], b).unwrap();
            c.words().unwrap().to_vec()
        };
        let none = mk(Blend::None);
        let over = mk(Blend::Over);
        let pre = mk(Blend::Premultiplied);
        assert_eq!(over.len(), none.len() + BLEND_OVER.len());
        assert_eq!(pre.len(), none.len() + BLEND_PREMUL.len());
        let at = PRE + INIT.len() + SETUP.len();
        assert_eq!(&over[at..at + BLEND_OVER.len()], &BLEND_OVER);
        assert_eq!(&over[..at], &none[..at]);
        assert_eq!(&over[at + BLEND_OVER.len()..], &none[at..], "the rest is unchanged");
        assert_ne!(BLEND_OVER, BLEND_PREMUL);
        // SP_BLEND_CNTL (0xa989) says blend is enabled for target 0
        let h = pkt4(0xA989, 1);
        let i = over.iter().rposition(|&v| v == h).unwrap();
        assert_eq!(over[i + 1] & 1, 1);
    }

    #[test]
    fn scaled_blending_is_premultiplied_with_a_constant_factor_and_no_target() {
        let mk = |b| {
            let mut c: CmdBuf<1024> = CmdBuf::new();
            P.fill_rect_blend(&mut c, &SCRATCH, 7, &DST, R, [0.0; 4], b).unwrap();
            c.words().unwrap().to_vec()
        };
        let pre = mk(Blend::Premultiplied);
        let half = mk(Blend::Scaled(51));
        let at = PRE + INIT.len() + SETUP.len();
        let n = BLEND_PREMUL.len();
        assert_eq!(&half[at..at + n - 1], &BLEND_PREMUL[..n - 1], "Turnip's state, the control word last");
        assert_eq!(BLEND_PREMUL[n - 3], pkt4(0x8820, 2), "the control word is RB_MRT0_BLEND_CONTROL");
        assert_eq!(half[at + n - 1], 0x000E_000E, "CONSTANT_ALPHA x source + ZERO x target, colour and alpha");
        assert_eq!(half[at + n], pkt4(0x8863, 1));
        assert_eq!(f32::from_bits(half[at + n + 1]), 0.2);
        assert_eq!(&half[at + n + 2..], &pre[at + n..], "the rest is unchanged");
    }

    const SRC: Source = Source { addr: 0x0000_0006_4000_0040, pitch: 1024, width: 256, height: 512 };

    fn blit(src_xy: (u32, u32), blend: Blend) -> Vec<u32> {
        let mut c: CmdBuf<1024> = CmdBuf::new();
        P.blit_rect(&mut c, &SCRATCH, 9, &DST, R, &SRC, src_xy, blend).unwrap();
        c.words().unwrap().to_vec()
    }

    #[test]
    fn the_texture_block_carries_the_size_pitch_and_address() {
        let t = texture_block(&SRC);
        assert_eq!(t[1] & TEX_WIDTH.1, 256 << TEX_WIDTH.0);
        assert_eq!(t[1] >> TEX_HEIGHT.0 & 0x3FFF, 512);
        assert_eq!(t[2] & TEX_PITCH.1, 1024 << TEX_PITCH.0);
        assert_eq!(t[2] >> 29, TEXTURE[2] >> 29, "the texture type (2D) is Turnip's");
        assert_eq!(t[4] as u64 | (t[5] as u64) << 32, SRC.addr);
        assert_eq!(t[0], TEXTURE[0], "format, swap and swizzle are Turnip's");
        assert_eq!(&t[16..], &TEXTURE[16..20], "the sampler is Turnip's");
        // a different source changes only those words
        let u = texture_block(&Source { width: 100, ..SRC });
        assert_eq!(u[1] >> TEX_HEIGHT.0 & 0x3FFF, 512);
        assert_eq!(u[1] & TEX_WIDTH.1, 100);
    }

    #[test]
    fn a_blit_has_the_blit_shaders_the_texture_addresses_and_the_corners() {
        let w = blit((10, 20), Blend::None);
        assert_eq!(at(&w, P.shaders + 256), 2, "blit vertex shader");
        assert_eq!(at(&w, P.shaders + 384), 2, "blit fragment shader");
        assert_eq!(at(&w, P.shaders), 0, "not the clear shaders");
        assert_eq!(at(&w, P.texture), 2, "the texture constant: the load and the register");
        assert_eq!(at(&w, P.texture + 64), 2, "the sampler");
        assert_eq!(at(&w, DST.addr), 1);
        assert_eq!(w.iter().filter(|&&v| matches!(v >> 16, 0x1111 | 0x2222 | 0x3333 | 0x4444 | 0x7777 | 0x8888 | 0x9999)).count(), 0, "no marker is left");
        // the corners: destination x, y, source x, y, then the far corner
        let h = pkt7(CP_LOAD_STATE6_GEOM, 3 + 8);
        let i = w.iter().position(|&v| v == h).unwrap();
        assert_eq!(w[i + 1], BLIT_COORDS_PKT[1] & !(3 << 16));
        let f = |v: u32| (v as f32).to_bits();
        assert_eq!(&w[i + 4..i + 12], &[f(100), f(200), f(10), f(20), f(300), f(500), f(210), f(320)]);
        // the blend state goes after the setup, as in the fill
        let o = blit((10, 20), Blend::Over);
        assert_eq!(o.len(), w.len() + BLEND_OVER.len());
        let at_b = PRE + INIT.len() + 2 + SETUP_BLIT.len();
        assert_eq!(&o[at_b..at_b + BLEND_OVER.len()], &BLEND_OVER);
    }

    #[test]
    fn a_blit_refuses_what_does_not_fit() {
        let go = |s: Source, xy: (u32, u32)| P.blit_rect(&mut CmdBuf::<1024>::new(), &SCRATCH, 1, &DST, R, &s, xy, Blend::None);
        assert_eq!(go(SRC, (0, 0)), Ok(()));
        assert_eq!(go(SRC, (100, 0)), Err(Error::Rect), "200 pixels from x 100 do not fit in 256");
        assert_eq!(go(SRC, (0, 300)), Err(Error::Rect), "300 rows from y 300 do not fit in 512");
        assert_eq!(go(Source { pitch: 1000, ..SRC }, (0, 0)), Err(Error::Pitch));
        assert_eq!(go(Source { addr: SRC.addr + 8, ..SRC }, (0, 0)), Err(Error::Address));
    }

    const TRI: [Vertex; 3] = [
        Vertex { x: 66.0, y: 2.0, rgba: [1.0, 0.0, 0.0, 1.0] },
        Vertex { x: 126.0, y: 2.0, rgba: [0.0, 1.0, 0.0, 1.0] },
        Vertex { x: 66.0, y: 22.0, rgba: [0.0, 0.0, 1.0, 0.5] },
    ];

    fn tri(v: &[Vertex; 3], blend: Blend) -> Result<Vec<u32>, Error> {
        let mut c: CmdBuf<1024> = CmdBuf::new();
        P.triangle(&mut c, &SCRATCH, 5, &DST, v, blend)?;
        Ok(c.words().unwrap().to_vec())
    }

    #[test]
    fn a_triangle_has_its_shaders_its_vertices_and_a_three_vertex_trilist() {
        let w = tri(&TRI, Blend::None).unwrap();
        assert_eq!(at(&w, P.shaders + 512), 2, "triangle vertex shader");
        assert_eq!(at(&w, P.shaders + 640), 2, "triangle fragment shader");
        assert_eq!(at(&w, DST.addr), 1);
        assert_eq!(w.iter().filter(|&&v| matches!(v >> 16, 0x1111 | 0x2222 | 0x3333 | 0x4444 | 0x7777 | 0x8888 | 0x9999)).count(), 0, "no marker is left");
        // six vec4 of constants, inline: Turnip's header with the source changed
        let i = w.iter().position(|&v| v == pkt7(CP_LOAD_STATE6_GEOM, 3 + 24)).unwrap();
        assert_eq!(w[i + 1], TRI_CONST_PKT[1] & !(3 << 16));
        let f = |v: f32| v.to_bits();
        assert_eq!(&w[i + 4..i + 12], &[f(66.0), f(2.0), 0, 0, f(1.0), f(0.0), f(0.0), f(1.0)]);
        assert_eq!(&w[i + 12..i + 20], &[f(126.0), f(2.0), 0, 0, f(0.0), f(1.0), f(0.0), f(1.0)]);
        assert_eq!(&w[i + 20..i + 28], &[f(66.0), f(22.0), 0, 0, f(0.0), f(0.0), f(1.0), f(0.5)]);
        // the draw: TRILIST (4) instead of RECTLIST (8), three vertices
        let d = w.iter().position(|&v| v == DRAW_TRI[0]).unwrap();
        assert_eq!(&w[d..d + 4], &DRAW_TRI);
        assert_eq!(DRAW_TRI[1] & 0x3f, 4);
        assert_eq!(DRAW_TRI[3], 3);
        assert_eq!(DRAW[1] & 0x3f, 8);
        assert_eq!(&w[d + 4..d + 6], &TEARDOWN);
        // blending is the same words as for the rectangle, after the setup
        let o = tri(&TRI, Blend::Over).unwrap();
        let at_b = PRE + INIT.len() + SETUP_TRI.len();
        assert_eq!(&o[at_b..at_b + BLEND_OVER.len()], &BLEND_OVER);
    }

    #[test]
    fn a_triangle_refuses_what_is_not_on_the_target() {
        let mut v = TRI;
        assert!(tri(&v, Blend::None).is_ok());
        v[1].x = f32::NAN;
        assert_eq!(tri(&v, Blend::None), Err(Error::Rect));
        v = TRI;
        v[2].y = 2341.0;
        assert_eq!(tri(&v, Blend::None), Err(Error::Rect), "below the last row");
        v = TRI;
        v[0].x = -1.0;
        assert_eq!(tri(&v, Blend::None), Err(Error::Rect));
        v = TRI;
        v[0].x = 20000.0;
        assert_eq!(tri(&v, Blend::None), Err(Error::Rect));
    }

    const CLIP: Rect = Rect { x: 10, y: 20, w: 100, h: 200 };
    const IDENT: Transform = Transform { x_add: 0.0, y_mul: 1.0, y_add: 0.0 };

    fn mesh(verts: u64, count: u32, clip: Rect, t: Transform, blend: Blend) -> Result<Vec<u32>, Error> {
        let mut c: CmdBuf<1024> = CmdBuf::new();
        P.mesh(&mut c, &SCRATCH, 5, &DST, clip, verts, count, t, blend)?;
        Ok(c.words().unwrap().to_vec())
    }

    #[test]
    fn a_vertex_is_twelve_bytes_position_then_colour() {
        let v = Vertex { x: 1.5, y: -2.0, rgba: [1.0, 0.5, 0.0, 2.0] };
        assert_eq!(vertex_words(&v), [1.5f32.to_bits(), (-2.0f32).to_bits(), 0xFF | 0x80 << 8 | 0xFF << 24]);
        assert_eq!(VERTEX_BYTES, 12);
    }

    #[test]
    fn a_mesh_has_the_vertex_buffer_the_scissor_the_transform_and_the_count() {
        let w = mesh(0x0000_0007_1000_0040, 30, CLIP, Transform { x_add: 3.0, y_mul: 0.5, y_add: 0.25 }, Blend::None).unwrap();
        assert_eq!(at(&w, 0x0000_0007_1000_0040), 1, "the vertex buffer's address, once");
        let i = PRE + INIT.len() + MESH_SIZE_AT;
        assert_eq!(w[i], 360, "30 vertices of 12 bytes");
        assert_eq!(w[PRE + INIT.len() + MESH_STRIDE_AT], 12);
        assert_eq!(at(&w, P.shaders + 128 * 6), 2, "the mesh vertex shader");
        assert_eq!(at(&w, P.shaders + 128 * 5), 2, "the triangle's fragment shader");
        // the scissor is after the setup and has the clip's corners
        let k = w.iter().rposition(|&v| v == pkt4(0x80f0, 2)).unwrap();
        assert_eq!(&w[k + 1..k + 3], &[10 | 20 << 16, 109 | 219 << 16]);
        // one vec4 of constants, then the draw of 30 vertices
        let c = w.iter().position(|&v| v == pkt7(CP_LOAD_STATE6_GEOM, 3 + 4)).unwrap();
        assert_eq!(&w[c + 4..c + 8], &[3.0f32.to_bits(), 0.5f32.to_bits(), 0.25f32.to_bits(), 0]);
        assert_eq!(&w[c + 8..c + 12], &[DRAW_MESH[0], DRAW_MESH[1], DRAW_MESH[2], 30]);
        assert_eq!(&w[c + 12..c + 14], &TEARDOWN);
        assert_eq!(w.iter().filter(|&&v| matches!(v >> 16, 0x1111 | 0x2222 | 0x3333 | 0x4444 | 0x7777 | 0x8888 | 0x9999 | 0xAAAA)).count(), 0, "no marker is left");
        assert_eq!(DRAW_MESH[1], DRAW_TRI[1], "a triangle list, as for the triangle");
        // blending is the same words as for the rectangle
        let o = mesh(0x1000_0040, 3, CLIP, IDENT, Blend::Over).unwrap();
        let at_b = PRE + INIT.len() + SETUP_MESH.len();
        assert_eq!(&o[at_b..at_b + BLEND_OVER.len()], &BLEND_OVER);
    }

    #[test]
    fn a_mesh_refuses_what_cannot_be_drawn_safely() {
        assert!(mesh(0x1000_0040, 3, CLIP, IDENT, Blend::None).is_ok());
        assert_eq!(mesh(0x1000_0042, 3, CLIP, IDENT, Blend::None), Err(Error::Address));
        assert_eq!(mesh(0x1000_0040, 4, CLIP, IDENT, Blend::None), Err(Error::Rect), "not a multiple of three");
        assert_eq!(mesh(0x1000_0040, 0, CLIP, IDENT, Blend::None), Err(Error::Rect));
        assert_eq!(mesh(0x1000_0040, 0x10002, CLIP, IDENT, Blend::None), Err(Error::Rect), "more than 65535");
        // the clip must be inside the target (4352-byte rows of 1088 pixels, 2340 rows)
        assert_eq!(mesh(0x1000_0040, 3, Rect { x: 1050, y: 0, w: 100, h: 10 }, IDENT, Blend::None), Err(Error::Rect));
        assert_eq!(mesh(0x1000_0040, 3, Rect { x: 0, y: 2335, w: 10, h: 10 }, IDENT, Blend::None), Err(Error::Rect));
        assert_eq!(mesh(0x1000_0040, 3, Rect { x: 0, y: 0, w: 0, h: 10 }, IDENT, Blend::None), Err(Error::Rect));
        assert_eq!(mesh(0x1000_0040, 3, CLIP, Transform { x_add: f32::NAN, y_mul: 1.0, y_add: 0.0 }, Blend::None), Err(Error::Rect));
    }

    fn textured(count: u32, src: &Source, blend: Blend) -> Result<Vec<u32>, Error> {
        let mut c: CmdBuf<1024> = CmdBuf::new();
        P.textured_mesh(&mut c, &SCRATCH, 5, &DST, CLIP, 0x0000_0007_1000_0040, count, src, IDENT, blend)?;
        Ok(c.words().unwrap().to_vec())
    }

    #[test]
    fn a_textured_mesh_has_the_blit_fragment_shader_the_texture_and_a_16_byte_vertex() {
        let w = textured(12, &SRC, Blend::None).unwrap();
        assert_eq!(at(&w, P.shaders + 128 * 7), 2, "the textured mesh vertex shader");
        assert_eq!(at(&w, P.shaders + 128 * 3), 2, "the blit fragment shader");
        assert_eq!(at(&w, P.texture), 2);
        assert_eq!(at(&w, P.texture + 64), 2);
        assert_eq!(at(&w, 0x0000_0007_1000_0040), 1);
        assert_eq!(w[PRE + INIT.len() + 2 + TEXMESH_SIZE_AT], 192, "12 vertices of 16 bytes");
        assert_eq!(w[PRE + INIT.len() + 2 + TEXMESH_STRIDE_AT], 16);
        assert_eq!(w.iter().filter(|&&v| matches!(v >> 16, 0x1111 | 0x2222 | 0x3333 | 0x4444 | 0x7777 | 0x8888 | 0x9999 | 0xAAAA)).count(), 0, "no marker is left");
        assert!(w.windows(4).any(|x| x == [DRAW_TEXMESH[0], DRAW_TEXMESH[1], DRAW_TEXMESH[2], 12]));
        assert_eq!(textured_vertex_words(1.0, 2.0, 3.0, 4.0), [1.0f32.to_bits(), 2.0f32.to_bits(), 3.0f32.to_bits(), 4.0f32.to_bits()]);
    }

    #[test]
    fn the_linear_filter_changes_only_the_samplers_first_word() {
        let n = texture_block_filtered(&SRC, Filter::Nearest);
        let l = texture_block_filtered(&SRC, Filter::Linear);
        assert_eq!(n, texture_block(&SRC));
        assert_eq!(&n[..16], &l[..16]);
        assert_eq!(&n[17..], &l[17..]);
        assert_ne!(n[16], l[16]);
        assert_eq!(l[16], SAMPLER_LINEAR);
        assert_eq!(n[16] & !0xF, l[16] & !0xF, "only the filter bits differ");
    }

    #[test]
    fn a_textured_mesh_refuses_what_cannot_be_drawn_safely() {
        assert!(textured(3, &SRC, Blend::None).is_ok());
        assert_eq!(textured(4, &SRC, Blend::None), Err(Error::Rect));
        assert_eq!(textured(3, &Source { pitch: 1000, ..SRC }, Blend::None), Err(Error::Pitch));
        assert_eq!(textured(3, &Source { addr: SRC.addr + 4, ..SRC }, Blend::None), Err(Error::Address));
        assert_eq!(textured(3, &Source { width: 0, ..SRC }, Blend::None), Err(Error::Rect));
        assert_eq!(textured(3, &Source { height: 0x4000, ..SRC }, Blend::None), Err(Error::Rect));
    }

    #[test]
    fn the_shader_image_is_the_two_binaries() {
        let s = shader_image();
        assert_eq!(s[0], 0x2000_0000, "the vertex shader's first word (as ir3 compiled it)");
        assert_eq!(s[32 + 1], 0x202c_c000, "the fragment shader: the first move");
        assert!(s[11] == 0x0300_0000 && s[32 + 9] == 0x0300_0000, "each ends with an end instruction");
    }
}
