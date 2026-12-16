//! A command list as bytes, for a program to send to the compositor.
//!
//! The form is flat and little-endian: a version byte, the number of commands (`u32`), then each command as a tag byte and its fields (`i32` and `u32` words;
//! text as a `u32` length and the UTF-8 bytes; a polygon as a `u32` count and its points). Text and points travel inside their command, so the form does not depend
//! on how a list keeps them.
//!
//! [`decode`] is for bytes nobody trusts. It reads strictly (an unknown tag or face, a cut-off or over-long message, text that is not UTF-8 are all errors) and builds the
//! list through the ordinary recording calls, so the list's own limits on commands and data apply, and nothing is allocated before it is read. Whatever it accepts is a
//! list the renderers already take as it is (their own limits on coordinates apply when it is drawn).
//!
//! Images travel by number only: a list names an [`ImageId`] and the compositor decides what that is (the window service lets a program upload images for its own
//! window under numbers it picks; a list that names one the compositor does not have draws nothing for it).
use crate::{Cmd, CommandList, FaceId, Full, ImageId, Pt, Rect};
use alloc::vec::Vec;

/// The version byte at the start of a message.
pub const VERSION: u8 = 1;

/// Why a message was refused.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum WireError {
    /// Not version 1.
    Version,
    /// The message ends inside a command, or has bytes after the last one.
    Length,
    /// A tag that is not a command (or is an image command, which version 1 does not carry).
    Tag(u8),
    /// A face that is not one of the built-in ones.
    Face(u8),
    /// Text that is not UTF-8.
    Utf8,
    /// The list would pass its limits.
    Full(Full),
    /// (Unused since images travel by number; kept so matches written against version 1 still compile.)
    Image,
}

const T_PUSH_CLIP: u8 = 1;
const T_POP_CLIP: u8 = 2;
const T_FILL: u8 = 3;
const T_FILL_BLEND: u8 = 4;
const T_GRADIENT: u8 = 5;
const T_FILL_ROUND: u8 = 6;
const T_SHADOW: u8 = 7;
const T_SHADOW_COLOR: u8 = 8;
const T_TEXT: u8 = 9;
const T_LABEL: u8 = 10;
const T_POLY: u8 = 11;
const T_LINE: u8 = 12;
const T_DISC: u8 = 13;
const T_MONO: u8 = 14;
const T_BLIT: u8 = 15;
const T_BLIT_SCALED: u8 = 16;

fn face_byte(f: FaceId) -> u8 {
    match f {
        FaceId::Caption => 0,
        FaceId::Body => 1,
        FaceId::Title => 2,
        FaceId::Large => 3,
        FaceId::Display => 4,
        FaceId::Mono => 5,
    }
}

fn byte_face(b: u8) -> Option<FaceId> {
    Some(match b {
        0 => FaceId::Caption,
        1 => FaceId::Body,
        2 => FaceId::Title,
        3 => FaceId::Large,
        4 => FaceId::Display,
        5 => FaceId::Mono,
        _ => return None,
    })
}

struct Out(Vec<u8>);

impl Out {
    fn i(&mut self, v: i32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn u(&mut self, v: u32) {
        self.0.extend_from_slice(&v.to_le_bytes());
    }
    fn r(&mut self, r: Rect) {
        for v in [r.x, r.y, r.w, r.h] {
            self.i(v);
        }
    }
    fn p(&mut self, p: Pt) {
        self.i(p.0);
        self.i(p.1);
    }
}

/// `list` as a message.
pub fn encode(list: &CommandList) -> Result<Vec<u8>, WireError> {
    let mut o = Out(Vec::new());
    o.0.push(VERSION);
    o.u(list.len() as u32);
    for &cmd in list.commands() {
        match cmd {
            Cmd::PushClip(r) => {
                o.0.push(T_PUSH_CLIP);
                o.r(r);
            }
            Cmd::PopClip => o.0.push(T_POP_CLIP),
            Cmd::Fill { r, color } => {
                o.0.push(T_FILL);
                o.r(r);
                o.u(color);
            }
            Cmd::FillBlend { r, color, alpha } => {
                o.0.push(T_FILL_BLEND);
                o.r(r);
                o.u(color);
                o.u(alpha);
            }
            Cmd::GradientV { r, top, bottom } => {
                o.0.push(T_GRADIENT);
                o.r(r);
                o.u(top);
                o.u(bottom);
            }
            Cmd::FillRound {
                r,
                radius,
                color,
                alpha,
            } => {
                o.0.push(T_FILL_ROUND);
                o.r(r);
                o.i(radius);
                o.u(color);
                o.u(alpha);
            }
            Cmd::Shadow {
                r,
                radius,
                layers,
                strength,
                offset_y,
            } => {
                o.0.push(T_SHADOW);
                o.r(r);
                o.i(radius);
                o.i(layers);
                o.u(strength);
                o.i(offset_y);
            }
            Cmd::ShadowColor {
                r,
                radius,
                blur,
                strength,
                offset_y,
                color,
            } => {
                o.0.push(T_SHADOW_COLOR);
                o.r(r);
                o.i(radius);
                o.i(blur);
                o.u(strength);
                o.i(offset_y);
                o.u(color);
            }
            Cmd::Blit { image, x, y } => {
                o.0.push(T_BLIT);
                o.u(image.0);
                o.i(x);
                o.i(y);
            }
            Cmd::BlitScaled { image, dst, radius, alpha } => {
                o.0.push(T_BLIT_SCALED);
                o.u(image.0);
                o.r(dst);
                o.i(radius);
                o.u(alpha);
            }
            Cmd::Text {
                x,
                y,
                scale,
                color,
                alpha,
                text,
            } => {
                o.0.push(T_TEXT);
                o.i(x);
                o.i(y);
                o.i(scale);
                o.u(color);
                o.u(alpha);
                let s = list.text_of(text);
                o.u(s.len() as u32);
                o.0.extend_from_slice(s.as_bytes());
            }
            Cmd::Mono {
                x,
                y,
                percent,
                color,
                alpha,
                text,
            } => {
                o.0.push(T_MONO);
                o.i(x);
                o.i(y);
                o.i(percent);
                o.u(color);
                o.u(alpha);
                let s = list.text_of(text);
                o.u(s.len() as u32);
                o.0.extend_from_slice(s.as_bytes());
            }
            Cmd::Label {
                x,
                y,
                face,
                color,
                alpha,
                text,
            } => {
                o.0.push(T_LABEL);
                o.i(x);
                o.i(y);
                o.0.push(face_byte(face));
                o.u(color);
                o.u(alpha);
                let s = list.text_of(text);
                o.u(s.len() as u32);
                o.0.extend_from_slice(s.as_bytes());
            }
            Cmd::Poly { pts, color, alpha } => {
                o.0.push(T_POLY);
                o.u(color);
                o.u(alpha);
                let p = list.points_of(pts);
                o.u(p.len() as u32);
                for &q in p {
                    o.p(q);
                }
            }
            Cmd::Line {
                a,
                b,
                width,
                color,
                alpha,
            } => {
                o.0.push(T_LINE);
                o.p(a);
                o.p(b);
                o.i(width);
                o.u(color);
                o.u(alpha);
            }
            Cmd::Disc { c, r, color, alpha } => {
                o.0.push(T_DISC);
                o.p(c);
                o.i(r);
                o.u(color);
                o.u(alpha);
            }
        }
    }
    Ok(o.0)
}

struct In<'a>(&'a [u8]);

impl In<'_> {
    fn bytes(&mut self, n: usize) -> Result<&[u8], WireError> {
        if self.0.len() < n {
            return Err(WireError::Length);
        }
        let (a, b) = self.0.split_at(n);
        self.0 = b;
        Ok(a)
    }
    fn byte(&mut self) -> Result<u8, WireError> {
        Ok(self.bytes(1)?[0])
    }
    fn u(&mut self) -> Result<u32, WireError> {
        let b = self.bytes(4)?;
        Ok(u32::from_le_bytes([b[0], b[1], b[2], b[3]]))
    }
    fn i(&mut self) -> Result<i32, WireError> {
        Ok(self.u()? as i32)
    }
    fn r(&mut self) -> Result<Rect, WireError> {
        Ok(Rect::new(self.i()?, self.i()?, self.i()?, self.i()?))
    }
    fn p(&mut self) -> Result<Pt, WireError> {
        Ok((self.i()?, self.i()?))
    }
    fn text(&mut self) -> Result<&str, WireError> {
        let n = self.u()? as usize;
        core::str::from_utf8(self.bytes(n)?).map_err(|_| WireError::Utf8)
    }
}

/// The list a message holds, built within `max_commands` commands and `max_data` bytes of text and points (see [`CommandList::with_limit`]).
pub fn decode(
    bytes: &[u8],
    max_commands: usize,
    max_data: usize,
) -> Result<CommandList, WireError> {
    let mut i = In(bytes);
    if i.byte()? != VERSION {
        return Err(WireError::Version);
    }
    let n = i.u()? as usize;
    let mut l = CommandList::with_limit(max_commands, max_data);
    for _ in 0..n {
        let tag = i.byte()?;
        let done = match tag {
            T_PUSH_CLIP => l.push_clip(i.r()?),
            T_POP_CLIP => l.pop_clip(),
            T_FILL => l.fill(i.r()?, i.u()?),
            T_BLIT => l.blit(ImageId(i.u()?), i.i()?, i.i()?),
            T_BLIT_SCALED => l.blit_scaled(ImageId(i.u()?), i.r()?, i.i()?, i.u()?),
            T_FILL_BLEND => l.fill_blend(i.r()?, i.u()?, i.u()?),
            T_GRADIENT => l.gradient_v(i.r()?, i.u()?, i.u()?),
            T_FILL_ROUND => l.fill_round(i.r()?, i.i()?, i.u()?, i.u()?),
            T_SHADOW => l.shadow(i.r()?, i.i()?, i.i()?, i.u()?, i.i()?),
            T_SHADOW_COLOR => l.shadow_color(i.r()?, i.i()?, i.i()?, i.u()?, i.i()?, i.u()?),
            T_TEXT => {
                let (x, y, scale, color, alpha) = (i.i()?, i.i()?, i.i()?, i.u()?, i.u()?);
                l.text(x, y, scale, color, alpha, i.text()?)
            }
            T_MONO => {
                let (x, y, percent, color, alpha) = (i.i()?, i.i()?, i.i()?, i.u()?, i.u()?);
                l.mono(x, y, percent, color, alpha, i.text()?)
            }
            T_LABEL => {
                let (x, y) = (i.i()?, i.i()?);
                let fb = i.byte()?;
                let face = byte_face(fb).ok_or(WireError::Face(fb))?;
                let (color, alpha) = (i.u()?, i.u()?);
                l.label(x, y, face, color, alpha, i.text()?)
            }
            T_POLY => {
                let (color, alpha) = (i.u()?, i.u()?);
                let count = i.u()? as usize;
                // (each point is eight bytes: a count the rest of the message cannot hold is a cut-off message, found before anything is built)
                if count > i.0.len() / 8 {
                    return Err(WireError::Length);
                }
                let mut pts = Vec::with_capacity(count);
                for _ in 0..count {
                    pts.push(i.p()?);
                }
                l.poly(&pts, color, alpha)
            }
            T_LINE => l.line(i.p()?, i.p()?, i.i()?, i.u()?, i.u()?),
            T_DISC => l.disc(i.p()?, i.i()?, i.u()?, i.u()?),
            t => return Err(WireError::Tag(t)),
        };
        done.map_err(WireError::Full)?;
    }
    if !i.0.is_empty() {
        return Err(WireError::Length);
    }
    Ok(l)
}
