//! The 3D pipeline: a solid rectangle drawn as a two-vertex RECTLIST, the way Turnip's blitter (`r3d_*` in `tu_clear_blit.cc`) does it on an Adreno 630.
//!
//! The state is not typed in here: [`crate::r3d_words`] holds the words Mesa's own emitters produce (`tools/a6xx3d` compiles them against a recording shim and cuts the
//! result into sections, leaving the 64-bit addresses as holes). This module fills the holes, builds the two constant loads (inline instead of Turnip's indirect ones, so no
//! memory is needed for them) and ends with the cache flush and the completion word.
//!
//! What the driver provides, in GPU address space: a 128-byte aligned image of [`shader_image`] (the two shaders, 256 bytes), a page ([`Pipeline3d::global`], its offset 0x200
//! is the border-colour base: never read by these shaders but it must be a valid address) and the destination.

use crate::blit2d::{CACHE_FLUSH_OFFSET, CCU_FLUSH_OFFSET};
use crate::cmd::{event, op, pkt7, CmdBuf};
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

/// Where the shaders and the global page are.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Pipeline3d {
    /// The GPU address of the shader image ([`shader_image`]): a multiple of 128. The vertex shader is there, the fragment shader 128 bytes on.
    pub shaders: u64,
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

/// The two shaders' binaries (256 bytes): copy them to the address in [`Pipeline3d::shaders`].
pub fn shader_image() -> &'static [u32; 64] {
    &SHADERS
}

fn fill_holes<const N: usize>(words: &mut [u32], holes: &[(usize, Hole)], p: &Pipeline3d, dst: Option<u64>) {
    for &(i, h) in holes {
        // (the generator left an offset in the low word and zero in the high one)
        let off = words[i] as u64;
        let base = match h {
            Hole::Vs => p.shaders,
            Hole::Fs => p.shaders + 128,
            Hole::Global | Hole::GlobalSeqno => p.global,
            Hole::Dst => dst.unwrap_or(0),
            // an empty amble: Turnip's bin preamble belongs to its renderpass path, which this does not use
            Hole::Preamble => 0,
        };
        let a = if h == Hole::Preamble { 0 } else { base + off };
        words[i] = a as u32;
        words[i + 1] = (a >> 32) as u32;
    }
    let _ = N;
}

fn put_section<const N: usize, const M: usize>(c: &mut CmdBuf<N>, words: &[u32; M], holes: &[(usize, Hole)], p: &Pipeline3d, dst: Option<u64>) {
    let mut w = *words;
    fill_holes::<M>(&mut w, holes, p, dst);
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

fn check(dst: &Target, r: &Rect) -> Result<(), Error> {
    if dst.pitch == 0 || !dst.pitch.is_multiple_of(64) || dst.pitch >> 6 > 0xFFFF {
        return Err(Error::Pitch);
    }
    if !dst.addr.is_multiple_of(64) {
        return Err(Error::Address);
    }
    // (the vertex shader takes positions as floats; the window scissor Turnip sets is 0x3fff)
    if r.w == 0 || r.h == 0 || r.x + r.w > 0x3FFF || r.y + r.h > 0x3FFF || r.y + r.h > dst.height || dst.height == 0 {
        return Err(Error::Rect);
    }
    Ok(())
}

impl Pipeline3d {
    /// The static state of the 3D pipeline (`tu6_init_hw`): once at the start of a batch of 3D work, and again after anything else (the 2D engine) has touched the registers.
    pub fn init<const N: usize>(&self, c: &mut CmdBuf<N>) {
        put_section(c, &INIT, &INIT_HOLES, self, None);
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
        self.init(c);
        put_section(c, &SETUP, &SETUP_HOLES, self, None);
        // (the blend state is written after the setup's own, which had it off)
        match blend {
            Blend::None => {}
            Blend::Over => BLEND_OVER.iter().for_each(|&v| c.put(v)),
            Blend::Premultiplied => BLEND_PREMUL.iter().for_each(|&v| c.put(v)),
        }
        load_consts(c, CP_LOAD_STATE6_FRAG, SB6_FS_SHADER, &rgba.map(f32::to_bits));
        // the destination: the marker pitches (in units of 64 bytes) are replaced
        let mut d = DST;
        d[2] = dst.pitch >> 6;
        d[3] = (dst.pitch as u64 * dst.height as u64).div_ceil(4096) as u32 * (4096 >> 6);
        fill_holes::<17>(&mut d, &DST_HOLES, self, Some(dst.addr));
        for v in d {
            c.put(v);
        }
        // the two corners of the rectangle (destination x, y, source x, y; the source is not used)
        let (x0, y0, x1, y1) = (r.x as f32, r.y as f32, (r.x + r.w) as f32, (r.y + r.h) as f32);
        load_consts(c, CP_LOAD_STATE6_GEOM, SB6_VS_SHADER, &[x0.to_bits(), y0.to_bits(), 0, 0, x1.to_bits(), y1.to_bits(), 0, 0]);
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
        let _ = op::CP_NOP;
        c.words().map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    extern crate std;
    use super::*;
    use crate::cmd::pkt4;
    use std::vec::Vec;

    const P: Pipeline3d = Pipeline3d { shaders: 0x0000_0001_2345_6000, global: 0x0000_0002_0000_8000 };
    const SCRATCH: Scratch = Scratch { addr: 0x0000_0003_0000_1000 };
    const DST: Target = Target { addr: 0x0000_0004_8765_0000, pitch: 4352, height: 2340 };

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
        let at = INIT.len() + SETUP.len();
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
    fn the_shader_image_is_the_two_binaries() {
        let s = shader_image();
        assert_eq!(s[0], 0x2000_0000, "the vertex shader's first word (as ir3 compiled it)");
        assert_eq!(s[32 + 1], 0x202c_c000, "the fragment shader: the first move");
        assert!(s[11] == 0x0300_0000 && s[32 + 9] == 0x0300_0000, "each ends with an end instruction");
    }
}
