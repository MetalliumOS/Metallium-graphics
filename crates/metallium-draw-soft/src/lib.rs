//! The software renderer for `metallium-draw`: executes a command list on a `metallium-gfx` canvas, one command to one
//! canvas call, so the output is exactly what the same calls made directly would draw (the tests compare them word for word).
#![no_std]
extern crate alloc;

use alloc::vec::Vec;
use metallium_draw::{
    sane_alpha, sane_blur, sane_coord, sane_len, sane_pt, sane_radius, sane_rect, Cmd, CommandList,
    FaceId, ImageRef, Images, Measure, Rect as DRect,
};
use metallium_gfx::font;
use metallium_gfx::typeface::{self, Face};
use metallium_gfx::{Canvas, Rect};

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
        let f = face(id);
        let mut pen = x as i64 * 16;
        let mut r = DRect::default();
        for ch in s.chars() {
            let Some(g) = f.glyph(ch).or_else(|| f.glyph('?')) else {
                continue;
            };
            if g.w > 0 && g.h > 0 {
                let gx = (((pen + 8) >> 4) + g.bx as i64) as i32;
                r = r.union(&DRect::new(gx, y + g.by as i32, g.w as i32, g.h as i32));
            }
            pen += g.adv as i64;
        }
        r
    }

    fn text_bounds(&self, x: i32, y: i32, scale: i32, s: &str) -> DRect {
        let scale = scale.clamp(1, 16);
        if scale == 1 {
            return self.label_bounds(FaceId::Caption, x, y + 8 - typeface::CAPTION.ascent, s);
        }
        let (x, y) = (x.clamp(-FAR, FAR), y.clamp(-FAR, FAR));
        let w =
            (s.len() as i64 * font::ADVANCE as i64 * scale as i64).min(i32::MAX as i64 / 2) as i32;
        DRect::new(x, y, w, font::H * scale)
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
            Cmd::Fill { r, color } => canvas.fill(rect(r), color),
            Cmd::FillBlend { r, color, alpha } => {
                canvas.fill_blend(rect(r), color, sane_alpha(alpha))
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
            Cmd::Label {
                x,
                y,
                face: id,
                color,
                alpha,
                text,
            } => {
                canvas.label(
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
