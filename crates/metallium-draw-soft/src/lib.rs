//! The software renderer for `metallium-draw`: executes a command list on a `metallium-gfx` canvas, one command to one
//! canvas call, so the output is exactly what the same calls made directly would draw (the tests compare them word for word).
#![no_std]
extern crate alloc;

use alloc::vec::Vec;
use metallium_draw::{Cmd, CommandList, FaceId, ImageRef, Images};
use metallium_gfx::typeface::{self, Face};
use metallium_gfx::{Canvas, Rect};

fn rect(r: metallium_draw::Rect) -> Rect {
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
            Cmd::FillBlend { r, color, alpha } => canvas.fill_blend(rect(r), color, alpha),
            Cmd::GradientV { r, top, bottom } => canvas.gradient_v(rect(r), top, bottom),
            Cmd::FillRound {
                r,
                radius,
                color,
                alpha,
            } => canvas.fill_round(rect(r), radius, color, alpha),
            Cmd::Shadow {
                r,
                radius,
                layers,
                strength,
                offset_y,
            } => canvas.shadow(rect(r), radius, layers, strength, offset_y),
            Cmd::ShadowColor {
                r,
                radius,
                blur,
                strength,
                offset_y,
                color,
            } => canvas.shadow_color(rect(r), radius, blur, strength, offset_y, color),
            Cmd::Blit { image, x, y } => match images.image(image) {
                Some(ImageRef { px, w, h, stride }) => canvas.blit(px, w, h, stride, x, y),
                None => st.missing_images += 1,
            },
            Cmd::BlitScaled {
                image,
                dst,
                radius,
                alpha,
            } => match images.image(image) {
                Some(ImageRef { px, w, h, stride }) => {
                    canvas.blit_scaled(px, w, h, stride, rect(dst), radius, alpha)
                }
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
                const FAR: i32 = 1 << 24;
                canvas.text(
                    x.clamp(-FAR, FAR),
                    y.clamp(-FAR, FAR),
                    scale,
                    color,
                    alpha,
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
                const FAR: i32 = 1 << 24; // (as for `Text`)
                canvas.label(
                    x.clamp(-FAR, FAR),
                    y.clamp(-FAR, FAR),
                    face(id),
                    color,
                    alpha,
                    list.text_of(text),
                );
            }
            Cmd::Poly { pts, color, alpha } => canvas.fill_poly(list.points_of(pts), color, alpha),
            Cmd::Line {
                a,
                b,
                width,
                color,
                alpha,
            } => canvas.line(a, b, width, color, alpha),
            Cmd::Disc { c, r, color, alpha } => canvas.fill_disc(c, r, color, alpha),
        }
    }
    canvas.set_clip(base);
    st
}

#[cfg(test)]
mod tests;
