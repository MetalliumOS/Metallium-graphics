//! The 2D engine: a solid fill and a copy, as Mesa's `fd6_clear_surface` and `emit_blit_texture` do them (`fd6_blitter.cc`), for RGBA8 linear surfaces.
//!
//! Both end with the same tail: the GPU's caches are flushed and a completion word is written, so that a driver that polls the word knows the pixels are in memory.

use crate::cmd::{event, op, pkt7, CmdBuf};
use crate::{Error, Rect, Surface};

/// `FMT6_8_8_8_8_UNORM` and `R2D_UNORM8`.
const FMT_8888_UNORM: u32 = 48;
const R2D_UNORM8: u32 = 16;
/// `BLIT_OP_SCALE`.
const BLIT_OP_SCALE: u32 = 3;

/// A page of GPU memory the commands use for their fences: two flush words and a completion word.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Scratch {
    /// The GPU address of the page (any address with 72 bytes after it that nothing else uses).
    pub addr: u64,
}

/// Where the completion word is, from [`Scratch::addr`]. Each operation ends by writing its `seq` there; a driver polls for it.
pub const COMPLETION_OFFSET: u64 = 64;
pub(crate) const CCU_FLUSH_OFFSET: u64 = 16;
pub(crate) const CACHE_FLUSH_OFFSET: u64 = 24;

fn check(dst: &Surface, r: &Rect) -> Result<(), Error> {
    if !dst.pitch.is_multiple_of(64) || dst.pitch == 0 || dst.pitch >> 6 > 0xFFFF {
        return Err(Error::Pitch);
    }
    if !dst.addr.is_multiple_of(64) {
        return Err(Error::Address);
    }
    // (GRAS_2D_DST_TL/BR have 14-bit coordinates)
    if r.w == 0 || r.h == 0 || r.x + r.w > 0x4000 || r.y + r.h > 0x4000 {
        return Err(Error::Rect);
    }
    Ok(())
}

/// The part of a 2D operation before its registers: invalidate (and for a copy, the texture cache), wait, set the colour cache layout.
fn prelude<const N: usize>(c: &mut CmdBuf<N>, copying: bool) {
    if copying {
        c.event(event::CACHE_INVALIDATE); // the texture cache must not hold the source's old contents
    }
    c.event(event::PC_CCU_INVALIDATE_COLOR);
    c.event(event::PC_CCU_INVALIDATE_DEPTH);
    c.wait_for_idle();
    c.reg(0x8E07, &[0x1000_0000]); // RB_CCU_CNTL: colour cache at 128 KiB, full size (the sysmem layout of 2 CCUs of 64 KiB)
}

/// The blit itself and what follows it.
fn tail<const N: usize>(c: &mut CmdBuf<N>, scratch: &Scratch, seq: u32) {
    c.event(event::LABEL);
    c.wait_for_idle();
    c.reg(0x8E04, &[0x0510_0000]); // RB_DBG_ECO_CNTL for blits (a630)
    c.put(pkt7(op::CP_BLIT, 1));
    c.put(BLIT_OP_SCALE);
    c.wait_for_idle();
    c.reg(0x8E04, &[0x0410_0000]); // back to the normal value
                                   // the engine wrote through the colour cache: flush it to memory, then the GPU's other caches; the last write says "done"
    c.event_ts(
        event::PC_CCU_FLUSH_COLOR_TS,
        scratch.addr + CCU_FLUSH_OFFSET,
        seq,
    );
    c.event_ts(
        event::CACHE_FLUSH_TS,
        scratch.addr + CACHE_FLUSH_OFFSET,
        seq,
    );
    c.event_ts(event::CACHE_FLUSH_TS, scratch.addr + COMPLETION_OFFSET, seq);
}

/// The destination registers and the common blit setup (`emit_blit_setup`, `emit_blit_dst`).
fn setup<const N: usize>(c: &mut CmdBuf<N>, solid: bool, dst: &Surface) {
    let blit_cntl =
        0xF << 20 | FMT_8888_UNORM << 8 | R2D_UNORM8 << 24 | if solid { 1 << 7 } else { 0 }; // mask, colour format, ifmt, solid colour
    c.reg(0x8C00, &[blit_cntl]); // RB_2D_BLIT_CNTL
    c.reg(0x8400, &[blit_cntl]); // GRAS_2D_BLIT_CNTL
    c.reg(0xACC0, &[1 | FMT_8888_UNORM << 3 | 0xF << 12]); // SP_2D_DST_FORMAT: normalised, format, write mask
    c.reg(0x8C01, &[0]); // RB_2D_UNKNOWN_8C01
    let _ = dst;
}

fn dst_regs<const N: usize>(c: &mut CmdBuf<N>, dst: &Surface) {
    // RB_2D_DST_INFO, RB_2D_DST (64 bit), RB_2D_DST_PITCH (in units of 64 bytes)
    c.reg(
        0x8C17,
        &[
            FMT_8888_UNORM,
            dst.addr as u32,
            (dst.addr >> 32) as u32,
            dst.pitch >> 6,
        ],
    );
}

fn dst_rect<const N: usize>(c: &mut CmdBuf<N>, r: &Rect) {
    c.reg(
        0x8405,
        &[r.x | r.y << 16, (r.x + r.w - 1) | (r.y + r.h - 1) << 16],
    ); // GRAS_2D_DST_TL, _BR
}

/// Fill `r` of `dst` with `rgba` (the bytes as they lie in memory). `seq` is written to `scratch`'s completion word when it is done.
pub fn fill<const N: usize>(
    c: &mut CmdBuf<N>,
    scratch: &Scratch,
    seq: u32,
    dst: &Surface,
    r: Rect,
    rgba: [u8; 4],
) -> Result<(), Error> {
    check(dst, &r)?;
    prelude(c, false);
    dst_rect(c, &r);
    c.reg(
        0x8C2C,
        &[
            rgba[0] as u32,
            rgba[1] as u32,
            rgba[2] as u32,
            rgba[3] as u32,
        ],
    ); // RB_2D_SRC_SOLID_C0..3
    setup(c, true, dst);
    dst_regs(c, dst);
    tail(c, scratch, seq);
    c.words().map(|_| ())
}

/// Copy the `r.w` x `r.h` pixels at `src_xy` of `src` to `r` of `dst`. The two surfaces must not overlap. The source has the destination's pitch (the engine
/// is told one width for it), which `src.pitch` must say.
pub fn copy<const N: usize>(
    c: &mut CmdBuf<N>,
    scratch: &Scratch,
    seq: u32,
    dst: &Surface,
    r: Rect,
    src: &Surface,
    (sx, sy): (u32, u32),
) -> Result<(), Error> {
    check(dst, &r)?;
    check(
        src,
        &Rect {
            x: sx,
            y: sy,
            w: r.w,
            h: r.h,
        },
    )?;
    prelude(c, true);
    dst_rect(c, &r);
    c.reg(
        0x8401,
        &[sx << 8, (sx + r.w - 1) << 8, sy << 8, (sy + r.h - 1) << 8],
    ); // GRAS_2D_SRC_TL_X, BR_X, TL_Y, BR_Y
    setup(c, false, dst);
    // SP_PS_2D_SRC_INFO (format, "unk20", "unk22"), _SIZE (width, height), _SRC (64 bit), _PITCH (in units of 64 bytes, from bit 9)
    c.reg(
        0xB4C0,
        &[
            FMT_8888_UNORM | 1 << 20 | 1 << 22,
            (src.pitch / 4) | ((sy + r.h) << 15),
            src.addr as u32,
            (src.addr >> 32) as u32,
            (src.pitch >> 6) << 9,
        ],
    );
    dst_regs(c, dst);
    tail(c, scratch, seq);
    c.words().map(|_| ())
}
