//! The software renderer for `metallium-draw`: executes a command list on a `metallium-gfx` canvas, one command to one
//! canvas call, so the output is exactly what the same calls made directly would draw (the tests compare them word for word).
#![no_std]
extern crate alloc;

use alloc::vec::Vec;
use core::sync::atomic::{AtomicU32, Ordering};
use metallium_draw::{
    sane_alpha, sane_blur, sane_coord, sane_len, sane_pt, sane_radius, sane_rect, Cmd, CommandList,
    FaceId, ImageRef, Images, Measure, Rect as DRect,
};
use metallium_gfx::font;
use metallium_gfx::typeface::{self, Face};
use metallium_gfx::{Canvas, Rect};

pub mod emoji;

/// How large text is, in percent of its faces' own size (larger text for who reads with difficulty).
static TEXT_SCALE: AtomicU32 = AtomicU32::new(100);

/// Draw and measure proportional text at `percent` (100 to 150) of its size from now on, in this program.
pub fn set_text_scale(percent: u32) {
    TEXT_SCALE.store(percent.clamp(100, 150), Ordering::Relaxed);
}

pub fn text_scale() -> i32 {
    TEXT_SCALE.load(Ordering::Relaxed) as i32
}

/// A character of a line of text, and where its ink goes.
enum Piece<'a> {
    Glyph(&'a typeface::Glyph, char, DRect),
    Emoji(usize, DRect),
}

/// The pieces of `s` in `face` at `sc` percent, its line box's top left at (x, y).
fn pieces<'a>(face: &'a Face, x: i64, y: i32, sc: i32, s: &'a str) -> impl Iterator<Item = Piece<'a>> + 'a {
    let mut pen = x * 16;
    s.chars().filter_map(move |ch| {
        let at = ((pen + 8) >> 4) as i32;
        // (an emoji is a square as high as a capital and its accent, sitting on the baseline)
        if let Some(i) = emoji::index(ch) {
            let side = face.ascent * sc / 100;
            pen += (side + side / 10) as i64 * 16;
            return Some(Piece::Emoji(i, DRect::new(at, y + side * 12 / 100, side, side)));
        }
        // (a variation selector after an emoji says nothing of its own)
        if ch == '\u{FE0F}' {
            return None;
        }
        let (g, ch) = match face.glyph(ch) {
            Some(g) => (g, ch),
            None => (face.glyph('?')?, '?'),
        };
        pen += (g.adv as i32 * sc / 100) as i64;
        let r = DRect::new(
            at + (g.bx as i32 * sc).div_euclid(100),
            y + (g.by as i32 * sc).div_euclid(100),
            (g.w as i32 * sc + 99) / 100,
            (g.h as i32 * sc + 99) / 100,
        );
        Some(Piece::Glyph(g, ch, r))
    })
}

/// Draw a line of text: the font's own way where nothing differs from it, else glyph by glyph.
fn label(c: &mut Canvas<'_>, x: i32, y: i32, face: &Face, colour: u32, alpha: u32, s: &str) {
    let sc = text_scale();
    if sc == 100 && !s.chars().any(|ch| emoji::index(ch).is_some() || ch == '\u{FE0F}') {
        c.label(x, y, face, colour, alpha, s);
        return;
    }
    for p in pieces(face, x as i64, y, sc, s) {
        match p {
            Piece::Emoji(i, r) => emoji::draw(c, i, r.x, r.y, r.w, alpha),
            Piece::Glyph(g, _, r) if sc != 100 => scaled_glyph(c, face, g, r.x, r.y, sc, colour, alpha),
            // (the one glyph, at the pen's place)
            Piece::Glyph(g, ch, r) => {
                let mut buf = [0u8; 4];
                c.label(r.x - g.bx as i32, y, face, colour, alpha, ch.encode_utf8(&mut buf));
            }
        }
    }
}

fn rect(r: metallium_draw::Rect) -> Rect {
    let r = sane_rect(r);
    Rect::new(r.x, r.y, r.w, r.h)
}

/// The typeface a [`FaceId`] names.
pub fn face(id: FaceId) -> &'static Face {
    match id {
        FaceId::Caption => &typeface::CAPTION,
        FaceId::Body => &typeface::BODY,
        FaceId::Title => &typeface::TITLE,
        FaceId::Large => &typeface::LARGE,
        FaceId::Display => &typeface::DISPLAY,
        FaceId::Mono => &typeface::MONO,
    }
}

/// The name of one of the built-in faces (none for a face that is not one of them).
pub fn face_id(f: &Face) -> Option<FaceId> {
    [
        FaceId::Caption,
        FaceId::Body,
        FaceId::Title,
        FaceId::Large,
        FaceId::Display,
        FaceId::Mono,
    ]
    .into_iter()
    .find(|&id| core::ptr::eq(face(id), f))
}

/// How far the software renderer's text reaches: the glyph bitmaps' own rectangles, as `Canvas::label` places them (positions are clamped as `render` clamps
/// them).
pub struct SoftMeasure;

const FAR: i32 = 1 << 24;

impl Measure for SoftMeasure {
    fn label_bounds(&self, id: FaceId, x: i32, y: i32, s: &str) -> DRect {
        let (x, y) = (x.clamp(-FAR, FAR), y.clamp(-FAR, FAR));
        let mut r = DRect::default();
        let sc = text_scale();
        for p in pieces(face(id), x as i64, y, sc, s) {
            let ink = match p {
                Piece::Glyph(_, _, ink) | Piece::Emoji(_, ink) => ink,
            };
            if ink.w > 0 && ink.h > 0 {
                // (the smoothing of an enlarged glyph reaches one pixel round it)
                r = r.union(&if sc == 100 { ink } else { DRect::new(ink.x - 1, ink.y - 1, ink.w + 2, ink.h + 2) });
            }
        }
        r
    }

    fn mono_bounds(&self, x: i32, y: i32, percent: i32, s: &str) -> DRect {
        let (x, y) = (x.clamp(-FAR, FAR), y.clamp(-FAR, FAR));
        let sc = percent.clamp(100, 400);
        let face = &typeface::MONO;
        let cell = mono_cell(sc).0 as i64;
        let mut r = DRect::default();
        let mut pen = x as i64 * 16;
        for ch in s.chars() {
            let Some(g) = face.glyph(ch).or_else(|| face.glyph('?')) else {
                continue;
            };
            if g.w > 0 && g.h > 0 {
                let gx = (((pen + 8) >> 4) + (g.bx as i64 * sc as i64).div_euclid(100)) as i32;
                let gy = y + (g.by as i32 * sc).div_euclid(100);
                let (dw, dh) = ((g.w as i32 * sc + 99) / 100, (g.h as i32 * sc + 99) / 100);
                // (the smoothing reaches one pixel around the enlarged glyph)
                r = r.union(&DRect::new(gx - 1, gy - 1, dw + 2, dh + 2));
            }
            pen += cell * 16;
        }
        r
    }

    fn text_bounds(&self, x: i32, y: i32, scale: i32, s: &str) -> DRect {
        let scale = scale.clamp(1, 16);
        // (brought inside first: `y + 8` below would overflow for a position at the end of the range)
        let (x, y) = (x.clamp(-FAR, FAR), y.clamp(-FAR, FAR));
        if scale == 1 {
            return self.label_bounds(FaceId::Caption, x, y + 8 - typeface::CAPTION.ascent, s);
        }
        let w =
            (s.len() as i64 * font::ADVANCE as i64 * scale as i64).min(i32::MAX as i64 / 2) as i32;
        DRect::new(x, y, w, font::H * scale)
    }
}

/// The cell of the monospace face at `percent` of its size: its width and its line height.
pub fn mono_cell(percent: i32) -> (i32, i32) {
    let adv = typeface::MONO.glyph('M').map_or(134, |g| g.adv as i32);
    (
        ((adv * percent / 100 + 8) >> 4).max(1),
        (typeface::MONO.line_height() * percent / 100).max(1),
    )
}

/// Draw `s` in the monospace face at `percent` of its size (100 to 400) with the top left of its first cell at `(x, y)`: every glyph is enlarged smoothly (bilinear on its
/// coverage) and the pen moves by exactly one cell of [`mono_cell`], so a line stays on the grid. Returns the width drawn. Glyphs outside the canvas's clip are not drawn.
pub fn mono_label(
    c: &mut Canvas<'_>,
    x: i32,
    y: i32,
    percent: i32,
    colour: u32,
    alpha: u32,
    s: &str,
) -> i32 {
    let face = &typeface::MONO;
    let sc = percent.clamp(100, 400);
    let cell = mono_cell(sc).0 as i64;
    let mut pen = x as i64 * 16;
    for ch in s.chars() {
        let Some(g) = face.glyph(ch).or_else(|| face.glyph('?')) else {
            continue;
        };
        if g.w > 0 && g.h > 0 {
            let gx = (((pen + 8) >> 4) + (g.bx as i64 * sc as i64).div_euclid(100)) as i32;
            let gy = y + (g.by as i32 * sc).div_euclid(100);
            scaled_glyph(c, face, g, gx, gy, sc, colour, sane_alpha(alpha));
        }
        pen += cell * 16;
    }
    (((pen + 8) >> 4) - x as i64) as i32
}

/// Glyph `g` of `face` at `sc` percent with its ink's top left at (gx, gy), enlarged smoothly (bilinear on its coverage).
#[allow(clippy::too_many_arguments)]
fn scaled_glyph(c: &mut Canvas<'_>, face: &Face, g: &typeface::Glyph, gx: i32, gy: i32, sc: i32, colour: u32, alpha: u32) {
    let clip = c.clip();
    let cov = |sx: i32, sy: i32| -> i32 {
        if sx < 0 || sy < 0 || sx >= g.w as i32 || sy >= g.h as i32 {
            return 0;
        }
        let i = (sy * g.w as i32 + sx) as usize;
        let byte = face.data[g.off as usize + i / 2];
        (if i.is_multiple_of(2) { byte & 15 } else { byte >> 4 }) as i32 * 17
    };
    let (dw, dh) = ((g.w as i32 * sc + 99) / 100, (g.h as i32 * sc + 99) / 100);
    // (a glyph wholly outside the clip draws nothing: the cost of a long line is what is on the canvas)
    if !(gx + dw >= clip.x - 1 && gx <= clip.right() && gy + dh >= clip.y - 1 && gy <= clip.bottom()) {
        return;
    }
    for dy in -1..=dh {
        // the source row under this row's middle, in 1/256 pixels
        let fy = ((2 * dy + 1) * 100 * 128) / sc - 128;
        let (y0, ty) = (fy >> 8, fy & 255);
        for dx in -1..=dw {
            let fx = ((2 * dx + 1) * 100 * 128) / sc - 128;
            let (x0, tx) = (fx >> 8, fx & 255);
            let top = cov(x0, y0) * (256 - tx) + cov(x0 + 1, y0) * tx;
            let bottom = cov(x0, y0 + 1) * (256 - tx) + cov(x0 + 1, y0 + 1) * tx;
            let a = ((top * (256 - ty) + bottom * ty) >> 16) as u32;
            if a != 0 {
                c.fill_blend(Rect::new(gx + dx, gy + dy, 1, 1), colour, (a.min(255) * alpha + 127) / 255);
            }
        }
    }
}

/// What a run did, for tests and for the compositor's own statistics.
#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Stats {
    /// Commands executed.
    pub drawn: u32,
    /// Blits of an image id the renderer's `Images` did not know (nothing was drawn for them).
    pub missing_images: u32,
}

/// Draw `list` on `canvas`. The canvas's clip is the one the list starts under and is restored when the list ends, even if the
/// list leaves clips pushed.
pub fn render(list: &CommandList, images: &dyn Images, canvas: &mut Canvas<'_>) -> Stats {
    render_at(list, images, canvas, 0, 0)
}

/// [`render`] with the list's origin at `(ox, oy)` on the canvas: how a window's list, in the window's own coordinates, is drawn where the window is. Coordinates are brought inside
/// the limits first and moved after, so the offset (itself brought inside the limits) cannot be used to push a position out of range; the canvas's clip, which the
/// caller sets to the window's area, still bounds everything drawn.
pub fn render_at(
    list: &CommandList,
    images: &dyn Images,
    canvas: &mut Canvas<'_>,
    ox: i32,
    oy: i32,
) -> Stats {
    render_at_with(list, images, canvas, ox, oy, None)
}

/// [`render_at`] where each plain `Fill` is first offered to `fill_hook` as the rectangle on the canvas (already inside the canvas's current clip and
/// not empty) and its colour: when the hook returns true it did the fill (a GPU, say) and the soft renderer skips it. The compositor uses it for a
/// window that asked for its fills to go to the GPU.
pub fn render_at_with(
    list: &CommandList,
    images: &dyn Images,
    canvas: &mut Canvas<'_>,
    ox: i32,
    oy: i32,
    fill_hook: Option<&mut dyn FnMut(Rect, u32) -> bool>,
) -> Stats {
    render_at_hooks(list, images, canvas, ox, oy, fill_hook, None)
}

/// As [`render_at_with`], and `blend_hook` (rectangle, colour, alpha 0..=255) is offered every translucent fill (`Cmd::FillBlend`) first: true means the hook drew it, source over
/// destination with the alpha; false and the canvas draws it.
pub fn render_at_hooks(
    list: &CommandList,
    images: &dyn Images,
    canvas: &mut Canvas<'_>,
    ox: i32,
    oy: i32,
    mut fill_hook: Option<&mut dyn FnMut(Rect, u32) -> bool>,
    mut blend_hook: Option<&mut dyn FnMut(Rect, u32, u32) -> bool>,
) -> Stats {
    let (ox, oy) = (sane_coord(ox), sane_coord(oy));
    // (these shadow the plain conversions with the same names: every position below goes through them)
    let rect = |r: DRect| {
        let q = rect(r);
        Rect::new(q.x + ox, q.y + oy, q.w, q.h)
    };
    let sane_pt = |p| {
        let (x, y) = sane_pt(p);
        (x + ox * 16, y + oy * 16)
    };
    let base = canvas.clip();
    let mut stack: Vec<Rect> = Vec::new();
    let mut st = Stats::default();
    for &cmd in list.commands() {
        st.drawn += 1;
        match cmd {
            Cmd::PushClip(r) => {
                stack.push(canvas.clip());
                let c = canvas.clip().intersect(&rect(r));
                canvas.set_clip(c);
            }
            Cmd::PopClip => {
                if let Some(c) = stack.pop() {
                    canvas.set_clip(c);
                }
            }
            Cmd::Fill { r, color } => {
                let q = rect(r);
                let visible = q.intersect(&canvas.clip());
                if visible.is_empty() || !fill_hook.as_mut().is_some_and(|h| h(visible, color)) {
                    canvas.fill(q, color)
                }
            }
            Cmd::FillBlend { r, color, alpha } => {
                let q = rect(r);
                let (a, visible) = (sane_alpha(alpha), q.intersect(&canvas.clip()));
                if visible.is_empty() || !blend_hook.as_mut().is_some_and(|h| h(visible, color, a as u32)) {
                    canvas.fill_blend(q, color, a)
                }
            }
            Cmd::GradientV { r, top, bottom } => canvas.gradient_v(rect(r), top, bottom),
            Cmd::FillRound {
                r,
                radius,
                color,
                alpha,
            } => canvas.fill_round(rect(r), sane_radius(radius), color, sane_alpha(alpha)),
            Cmd::Shadow {
                r,
                radius,
                layers,
                strength,
                offset_y,
            } if !sane_rect(r).is_empty() => canvas.shadow(
                rect(r),
                sane_radius(radius),
                sane_blur(layers),
                sane_alpha(strength),
                sane_coord(offset_y),
            ),
            Cmd::ShadowColor {
                r,
                radius,
                blur,
                strength,
                offset_y,
                color,
            } if !sane_rect(r).is_empty() => canvas.shadow_color(
                rect(r),
                sane_radius(radius),
                sane_blur(blur),
                sane_alpha(strength),
                sane_coord(offset_y),
                color,
            ),
            // (a shadow of an empty rectangle is nothing: see `metallium_draw::shadow_bounds`)
            Cmd::Shadow { .. } | Cmd::ShadowColor { .. } => {}
            Cmd::Blit { image, x, y } => match images.image(image) {
                Some(ImageRef { px, w, h, stride }) => {
                    canvas.blit(px, w, h, stride, sane_coord(x) + ox, sane_coord(y) + oy)
                }
                None => st.missing_images += 1,
            },
            Cmd::BlitScaled {
                image,
                dst,
                radius,
                alpha,
            } => match images.image(image) {
                Some(ImageRef { px, w, h, stride }) => canvas.blit_scaled(
                    px,
                    w,
                    h,
                    stride,
                    rect(dst),
                    sane_radius(radius),
                    sane_alpha(alpha),
                ),
                None => st.missing_images += 1,
            },
            Cmd::Text {
                x,
                y,
                scale,
                color,
                alpha,
                text,
            } => {
                // (metallium-gfx's text adds a glyph's offset to x and y unchecked: a position this far out is off every canvas
                // anyway, so clamping it changes nothing that can be seen and keeps the sum inside i32)
                canvas.text(
                    x.clamp(-FAR, FAR) + ox,
                    y.clamp(-FAR, FAR) + oy,
                    scale.clamp(1, 16),
                    color,
                    sane_alpha(alpha),
                    list.text_of(text),
                );
            }
            Cmd::Mono {
                x,
                y,
                percent,
                color,
                alpha,
                text,
            } => {
                mono_label(
                    canvas,
                    x.clamp(-FAR, FAR) + ox,
                    y.clamp(-FAR, FAR) + oy,
                    percent,
                    color,
                    sane_alpha(alpha),
                    list.text_of(text),
                );
            }
            Cmd::Label {
                x,
                y,
                face: id,
                color,
                alpha,
                text,
            } => {
                label(
                    canvas,
                    x.clamp(-FAR, FAR) + ox,
                    y.clamp(-FAR, FAR) + oy,
                    face(id),
                    color,
                    sane_alpha(alpha),
                    list.text_of(text),
                );
            }
            Cmd::Poly { pts, color, alpha } => {
                // (a polygon's edges are worked out in i32 sixteenths: points past the limit are brought in, see `metallium_draw::POINT_LIMIT`)
                let p: Vec<_> = list.points_of(pts).iter().map(|&p| sane_pt(p)).collect();
                canvas.fill_poly(&p, color, sane_alpha(alpha))
            }
            Cmd::Line {
                a,
                b,
                width,
                color,
                alpha,
            } => canvas.line(
                sane_pt(a),
                sane_pt(b),
                sane_len(width),
                color,
                sane_alpha(alpha),
            ),
            Cmd::Disc { c, r, color, alpha } => {
                canvas.fill_disc(sane_pt(c), sane_len(r), color, sane_alpha(alpha))
            }
        }
    }
    canvas.set_clip(base);
    st
}

#[cfg(test)]
mod tests;
