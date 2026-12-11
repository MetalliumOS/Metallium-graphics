//! Drawing as data. A [`CommandList`] says what a frame (or a part of one) looks like: fills, blends, rounded fills,
//! gradients, shadows, blits of images, text, polygons, lines, discs, and clip rectangles. It does not draw anything:
//! a renderer executes it (`metallium-draw-soft` on the CPU today; a GPU path could execute the same list later without
//! its callers changing).
//!
//! Rules that make a list safe to hand to any renderer, including one that runs commands described by an untrusted program:
//! * a list owns everything it names (text and polygon points are copied into it), and refers to pixels only by [`ImageId`];
//!   the renderer's [`Images`] says what an id is, and an id it does not know draws nothing;
//! * every number is a plain `i32` or `u32` and means something for any value (a negative size is an empty rectangle, an
//!   alpha above 255 is 255): there is nothing that can fail while recording, and a renderer clips whatever it is given;
//! * a list has a size limit ([`CommandList::with_limit`]) so a program cannot make the compositor record without end.
//!
//! Pixels are `0x00RRGGBB` words, alpha is 0..=255, points are in sixteenths of a pixel (as in `metallium-gfx`).
#![no_std]
extern crate alloc;

use alloc::string::String;
use alloc::vec::Vec;

#[derive(Clone, Copy, PartialEq, Eq, Debug, Default)]
pub struct Rect {
    pub x: i32,
    pub y: i32,
    pub w: i32,
    pub h: i32,
}

impl Rect {
    pub const fn new(x: i32, y: i32, w: i32, h: i32) -> Rect {
        Rect { x, y, w, h }
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
    pub fn right(&self) -> i32 {
        self.x.saturating_add(self.w)
    }
    pub fn bottom(&self) -> i32 {
        self.y.saturating_add(self.h)
    }
    /// The overlap of two rectangles (empty when they do not meet).
    pub fn intersect(&self, o: &Rect) -> Rect {
        if self.is_empty() || o.is_empty() {
            return Rect::default();
        }
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        let (r, b) = (self.right().min(o.right()), self.bottom().min(o.bottom()));
        if r <= x || b <= y {
            return Rect::default();
        }
        Rect::new(x, y, r - x, b - y)
    }
    /// The smallest rectangle holding both (an empty one adds nothing).
    pub fn union(&self, o: &Rect) -> Rect {
        if self.is_empty() {
            return *o;
        }
        if o.is_empty() {
            return *self;
        }
        let (x, y) = (self.x.min(o.x), self.y.min(o.y));
        let (r, b) = (self.right().max(o.right()), self.bottom().max(o.bottom()));
        Rect::new(x, y, r.saturating_sub(x), b.saturating_sub(y))
    }
    /// Grown by `d` on every side (shrunk when negative), without overflowing.
    pub fn inflate(&self, d: i32) -> Rect {
        let w = (self.w as i64 + 2 * d as i64).clamp(0, i32::MAX as i64) as i32;
        let h = (self.h as i64 + 2 * d as i64).clamp(0, i32::MAX as i64) as i32;
        Rect::new(self.x.saturating_sub(d), self.y.saturating_sub(d), w, h)
    }
    pub fn contains(&self, x: i32, y: i32) -> bool {
        x >= self.x && y >= self.y && x < self.right() && y < self.bottom()
    }
}

/// What a renderer knows that a list does not: how far text reaches (it depends on the typefaces).
pub trait Measure {
    /// The pixels a `Label` at `(x, y)` can touch.
    fn label_bounds(&self, face: FaceId, x: i32, y: i32, s: &str) -> Rect;
    /// The pixels a `Text` at `(x, y)` can touch.
    fn text_bounds(&self, x: i32, y: i32, scale: i32, s: &str) -> Rect;
}

/// A point in sixteenths of a pixel.
pub type Pt = (i32, i32);

/// Points, radii and widths (all in sixteenths of a pixel) are limited to this many before they are drawn or measured: about 8 million pixels, far past any
/// screen, and small enough that the arithmetic of drawing a line or a polygon cannot overflow. Renderers and [`CommandList::damage`] apply the same limit, so
/// what is measured is what is drawn.
pub const POINT_LIMIT: i32 = 1 << 27;

/// A point inside [`POINT_LIMIT`].
pub fn sane_pt(p: Pt) -> Pt {
    (
        p.0.clamp(-POINT_LIMIT, POINT_LIMIT),
        p.1.clamp(-POINT_LIMIT, POINT_LIMIT),
    )
}

/// A rectangle with both edges brought inside [`POINT_LIMIT`] pixels of the origin (as pixels, not sixteenths): what shows on any real canvas is unchanged,
/// and the arithmetic of drawing it cannot overflow.
pub fn sane_rect(r: Rect) -> Rect {
    const L: i64 = POINT_LIMIT as i64;
    if r.is_empty() {
        return Rect::default();
    }
    let (x0, y0) = ((r.x as i64).clamp(-L, L), (r.y as i64).clamp(-L, L));
    let (x1, y1) = (
        (r.x as i64 + r.w as i64).clamp(-L, L),
        (r.y as i64 + r.h as i64).clamp(-L, L),
    );
    Rect::new(x0 as i32, y0 as i32, (x1 - x0) as i32, (y1 - y0) as i32)
}

/// The most layers a shadow has and the most pixels of blur: more is brought down to this (each layer is a pass over the shadow's area, so an absurd count would
/// be a way to stall the compositor).
pub const MAX_BLUR: i32 = 64;

/// A layer or blur count inside `0..=MAX_BLUR`.
pub fn sane_blur(v: i32) -> i32 {
    v.clamp(0, MAX_BLUR)
}

/// A coordinate or offset (in pixels) inside [`POINT_LIMIT`].
pub fn sane_coord(v: i32) -> i32 {
    v.clamp(-POINT_LIMIT, POINT_LIMIT)
}

/// A radius or width inside `0..=POINT_LIMIT`.
pub fn sane_len(v: i32) -> i32 {
    v.clamp(0, POINT_LIMIT)
}

/// A name for a block of pixels that the renderer's [`Images`] resolves (a window's buffer, an icon, a wallpaper).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct ImageId(pub u32);

/// A block of opaque pixels: `w` x `h`, `stride` words a row.
#[derive(Clone, Copy)]
pub struct ImageRef<'a> {
    pub px: &'a [u32],
    pub w: i32,
    pub h: i32,
    pub stride: i32,
}

/// What a renderer asks for the pixels behind an [`ImageId`].
pub trait Images {
    fn image(&self, id: ImageId) -> Option<ImageRef<'_>>;
}

/// No images at all: every id is unknown.
pub struct NoImages;
impl Images for NoImages {
    fn image(&self, _: ImageId) -> Option<ImageRef<'_>> {
        None
    }
}

/// A typeface, by name: the proportional faces from smallest to largest, and the terminal's. What the faces look like is the
/// renderer's business (the software renderer rasterised them in `metallium-gfx`; a GPU path would have them as atlases).
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum FaceId {
    Caption,
    Body,
    Title,
    Large,
    Display,
    Mono,
}

/// A range of the list's own `bytes` or `points`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Span {
    pub start: u32,
    pub len: u32,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Cmd {
    /// Narrow the clip to its intersection with the rectangle; undone by the matching `PopClip`.
    PushClip(Rect),
    PopClip,
    Fill {
        r: Rect,
        color: u32,
    },
    FillBlend {
        r: Rect,
        color: u32,
        alpha: u32,
    },
    GradientV {
        r: Rect,
        top: u32,
        bottom: u32,
    },
    FillRound {
        r: Rect,
        radius: i32,
        color: u32,
        alpha: u32,
    },
    Shadow {
        r: Rect,
        radius: i32,
        layers: i32,
        strength: u32,
        offset_y: i32,
    },
    ShadowColor {
        r: Rect,
        radius: i32,
        blur: i32,
        strength: u32,
        offset_y: i32,
        color: u32,
    },
    /// An image copied (opaque, nearest) to `(x, y)` at its own size.
    Blit {
        image: ImageId,
        x: i32,
        y: i32,
    },
    /// An image scaled into `dst`, rounded corners and opacity.
    BlitScaled {
        image: ImageId,
        dst: Rect,
        radius: i32,
        alpha: u32,
    },
    /// Text at `(x, y)`; the string is `bytes[text]`, UTF-8.
    Text {
        x: i32,
        y: i32,
        scale: i32,
        color: u32,
        alpha: u32,
        text: Span,
    },
    /// Text in a typeface with its line box's top left at `(x, y)` (the toolkit's text; to centre or right-align, the caller measures
    /// with the face and gives the left edge).
    Label {
        x: i32,
        y: i32,
        face: FaceId,
        color: u32,
        alpha: u32,
        text: Span,
    },
    /// A polygon; its points are `points[pts]`.
    Poly {
        pts: Span,
        color: u32,
        alpha: u32,
    },
    Line {
        a: Pt,
        b: Pt,
        width: i32,
        color: u32,
        alpha: u32,
    },
    Disc {
        c: Pt,
        r: i32,
        color: u32,
        alpha: u32,
    },
}

/// What a shadow of `r` with `layers` layers (or pixels of blur) moved down by `offset_y` can touch: nothing for an empty rectangle.
pub fn shadow_bounds(r: Rect, layers: i32, offset_y: i32) -> Rect {
    let r = sane_rect(r);
    if r.is_empty() {
        return Rect::default();
    }
    Rect::new(r.x, r.y.saturating_add(sane_coord(offset_y)), r.w, r.h).inflate(sane_blur(layers))
}

/// The pixels around points given in sixteenths, grown by `pad` sixteenths and a pixel each way.
fn bbox16(pts: &[Pt], pad: i32) -> Rect {
    let Some(&(x0, y0)) = pts.first() else {
        return Rect::default();
    };
    let (mut lx, mut ly, mut hx, mut hy) = (x0 as i64, y0 as i64, x0 as i64, y0 as i64);
    for &p in pts {
        let (x, y) = sane_pt(p);
        lx = lx.min(x as i64);
        hx = hx.max(x as i64);
        ly = ly.min(y as i64);
        hy = hy.max(y as i64);
    }
    let pad = pad as i64;
    let (x, y) = ((lx - pad).div_euclid(16) - 1, (ly - pad).div_euclid(16) - 1);
    let (r, b) = ((hx + pad).div_euclid(16) + 2, (hy + pad).div_euclid(16) + 2);
    let c = |v: i64| v.clamp(i32::MIN as i64 / 2, i32::MAX as i64 / 2) as i32;
    Rect::new(c(x), c(y), c(r - x), c(b - y))
}

/// Why a command was not recorded.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Full {
    /// The list holds as many commands as its limit allows.
    Commands,
    /// The list's text and points would pass its limit.
    Data,
}

pub const DEFAULT_MAX_COMMANDS: usize = 16_384;
pub const DEFAULT_MAX_DATA: usize = 256 * 1024;

#[derive(Clone, Debug)]
pub struct CommandList {
    cmds: Vec<Cmd>,
    bytes: Vec<u8>,
    points: Vec<Pt>,
    max_commands: usize,
    max_data: usize,
    depth: u32,
}

impl Default for CommandList {
    fn default() -> Self {
        CommandList::new()
    }
}

impl CommandList {
    pub fn new() -> CommandList {
        CommandList::with_limit(DEFAULT_MAX_COMMANDS, DEFAULT_MAX_DATA)
    }

    /// A list that takes at most `max_commands` commands and `max_data` bytes of text and points (a point counts as 8).
    pub fn with_limit(max_commands: usize, max_data: usize) -> CommandList {
        CommandList {
            cmds: Vec::new(),
            bytes: Vec::new(),
            points: Vec::new(),
            max_commands,
            max_data,
            depth: 0,
        }
    }

    pub fn commands(&self) -> &[Cmd] {
        &self.cmds
    }
    pub fn len(&self) -> usize {
        self.cmds.len()
    }
    pub fn is_empty(&self) -> bool {
        self.cmds.is_empty()
    }
    pub fn clear(&mut self) {
        self.cmds.clear();
        self.bytes.clear();
        self.points.clear();
        self.depth = 0;
    }

    /// The text of a `Text` command.
    pub fn text_of(&self, s: Span) -> &str {
        let (a, n) = (s.start as usize, s.len as usize);
        self.bytes
            .get(a..a.saturating_add(n))
            .and_then(|b| core::str::from_utf8(b).ok())
            .unwrap_or("")
    }

    /// The points of a `Poly` command.
    pub fn points_of(&self, s: Span) -> &[Pt] {
        let (a, n) = (s.start as usize, s.len as usize);
        self.points.get(a..a.saturating_add(n)).unwrap_or(&[])
    }

    /// How many `PushClip`s are not yet popped. A renderer pops the rest at the end of the list, so an unbalanced list cannot
    /// leak a clip into what is drawn after it.
    pub fn open_clips(&self) -> u32 {
        self.depth
    }

    fn data_used(&self) -> usize {
        self.bytes.len() + self.points.len() * 8
    }

    fn push(&mut self, c: Cmd) -> Result<(), Full> {
        if self.cmds.len() >= self.max_commands {
            return Err(Full::Commands);
        }
        self.cmds.push(c);
        Ok(())
    }

    pub fn push_clip(&mut self, r: Rect) -> Result<(), Full> {
        self.push(Cmd::PushClip(r))?;
        self.depth += 1;
        Ok(())
    }
    /// A pop with nothing to pop is not recorded (and is not an error).
    pub fn pop_clip(&mut self) -> Result<(), Full> {
        if self.depth == 0 {
            return Ok(());
        }
        self.push(Cmd::PopClip)?;
        self.depth -= 1;
        Ok(())
    }
    pub fn fill(&mut self, r: Rect, color: u32) -> Result<(), Full> {
        self.push(Cmd::Fill { r, color })
    }
    pub fn fill_blend(&mut self, r: Rect, color: u32, alpha: u32) -> Result<(), Full> {
        self.push(Cmd::FillBlend { r, color, alpha })
    }
    pub fn gradient_v(&mut self, r: Rect, top: u32, bottom: u32) -> Result<(), Full> {
        self.push(Cmd::GradientV { r, top, bottom })
    }
    pub fn fill_round(&mut self, r: Rect, radius: i32, color: u32, alpha: u32) -> Result<(), Full> {
        self.push(Cmd::FillRound {
            r,
            radius,
            color,
            alpha,
        })
    }
    pub fn shadow(
        &mut self,
        r: Rect,
        radius: i32,
        layers: i32,
        strength: u32,
        offset_y: i32,
    ) -> Result<(), Full> {
        self.push(Cmd::Shadow {
            r,
            radius,
            layers,
            strength,
            offset_y,
        })
    }
    pub fn shadow_color(
        &mut self,
        r: Rect,
        radius: i32,
        blur: i32,
        strength: u32,
        offset_y: i32,
        color: u32,
    ) -> Result<(), Full> {
        self.push(Cmd::ShadowColor {
            r,
            radius,
            blur,
            strength,
            offset_y,
            color,
        })
    }
    pub fn blit(&mut self, image: ImageId, x: i32, y: i32) -> Result<(), Full> {
        self.push(Cmd::Blit { image, x, y })
    }
    pub fn blit_scaled(
        &mut self,
        image: ImageId,
        dst: Rect,
        radius: i32,
        alpha: u32,
    ) -> Result<(), Full> {
        self.push(Cmd::BlitScaled {
            image,
            dst,
            radius,
            alpha,
        })
    }
    pub fn text(
        &mut self,
        x: i32,
        y: i32,
        scale: i32,
        color: u32,
        alpha: u32,
        s: &str,
    ) -> Result<(), Full> {
        if self.cmds.len() >= self.max_commands {
            return Err(Full::Commands);
        }
        if self.data_used() + s.len() > self.max_data {
            return Err(Full::Data);
        }
        let start = self.bytes.len() as u32;
        self.bytes.extend_from_slice(s.as_bytes());
        self.push(Cmd::Text {
            x,
            y,
            scale,
            color,
            alpha,
            text: Span {
                start,
                len: s.len() as u32,
            },
        })
    }
    pub fn label(
        &mut self,
        x: i32,
        y: i32,
        face: FaceId,
        color: u32,
        alpha: u32,
        s: &str,
    ) -> Result<(), Full> {
        if self.cmds.len() >= self.max_commands {
            return Err(Full::Commands);
        }
        if self.data_used() + s.len() > self.max_data {
            return Err(Full::Data);
        }
        let start = self.bytes.len() as u32;
        self.bytes.extend_from_slice(s.as_bytes());
        self.push(Cmd::Label {
            x,
            y,
            face,
            color,
            alpha,
            text: Span {
                start,
                len: s.len() as u32,
            },
        })
    }
    pub fn poly(&mut self, pts: &[Pt], color: u32, alpha: u32) -> Result<(), Full> {
        if self.cmds.len() >= self.max_commands {
            return Err(Full::Commands);
        }
        if self.data_used() + pts.len() * 8 > self.max_data {
            return Err(Full::Data);
        }
        let start = self.points.len() as u32;
        self.points.extend_from_slice(pts);
        self.push(Cmd::Poly {
            pts: Span {
                start,
                len: pts.len() as u32,
            },
            color,
            alpha,
        })
    }
    pub fn line(&mut self, a: Pt, b: Pt, width: i32, color: u32, alpha: u32) -> Result<(), Full> {
        self.push(Cmd::Line {
            a,
            b,
            width,
            color,
            alpha,
        })
    }
    pub fn disc(&mut self, c: Pt, r: i32, color: u32, alpha: u32) -> Result<(), Full> {
        self.push(Cmd::Disc { c, r, color, alpha })
    }

    /// The rectangle each drawing command can change, in order (clip commands have none), with the list's own clips applied: a command inside a `PushClip` is
    /// cut to it. Conservative: every pixel a command changes is inside its rectangle, and a rectangle may be bigger than what is changed (anti-aliased edges, the
    /// reach of a glyph). Not applied: the canvas's own clip, the caller's to intersect with. A command that draws nothing (an empty rectangle, an unknown image)
    /// has no entry, so the result may be shorter than the list.
    pub fn damage(&self, images: &dyn Images, measure: &dyn Measure) -> Vec<Rect> {
        let mut out = Vec::new();
        let mut clips: Vec<Rect> = Vec::new();
        let unbounded = Rect::new(i32::MIN / 2, i32::MIN / 2, i32::MAX, i32::MAX);
        for &cmd in &self.cmds {
            let clip = clips.last().copied().unwrap_or(unbounded);
            let r = match cmd {
                Cmd::PushClip(r) => {
                    clips.push(clip.intersect(&r));
                    continue;
                }
                Cmd::PopClip => {
                    clips.pop();
                    continue;
                }
                Cmd::Fill { r, .. }
                | Cmd::FillBlend { r, .. }
                | Cmd::GradientV { r, .. }
                | Cmd::FillRound { r, .. } => sane_rect(r),
                // (a shadow of an empty rectangle is nothing: the canvas would grow it into a blob by its layers)
                Cmd::Shadow {
                    r,
                    layers,
                    offset_y,
                    ..
                } => shadow_bounds(r, layers, offset_y),
                Cmd::ShadowColor {
                    r, blur, offset_y, ..
                } => shadow_bounds(r, blur, offset_y),
                Cmd::Blit { image, x, y } => match images.image(image) {
                    Some(im) => Rect::new(sane_coord(x), sane_coord(y), im.w.min(im.stride), im.h),
                    None => continue,
                },
                Cmd::BlitScaled { image, dst, .. } => match images.image(image) {
                    Some(_) => sane_rect(dst),
                    None => continue,
                },
                Cmd::Text {
                    x, y, scale, text, ..
                } => measure.text_bounds(x, y, scale, self.text_of(text)),
                Cmd::Label {
                    x, y, face, text, ..
                } => measure.label_bounds(face, x, y, self.text_of(text)),
                // anti-aliased edges reach a pixel past the points: one more than that for safety
                Cmd::Poly { pts, .. } => bbox16(self.points_of(pts), 0),
                Cmd::Line { a, b, width, .. } => bbox16(&[a, b], sane_len(width) / 2 + 16),
                Cmd::Disc { c, r, .. } => bbox16(&[c], sane_len(r) + 16),
            };
            let r = r.intersect(&clip);
            if !r.is_empty() {
                out.push(r);
            }
        }
        out
    }

    /// The text a list holds, for a renderer that wants to copy it (a wire form, a GPU glyph run).
    pub fn text_string(&self, s: Span) -> String {
        String::from(self.text_of(s))
    }
}

#[cfg(test)]
mod tests;
