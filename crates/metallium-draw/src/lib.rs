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
}

/// A point in sixteenths of a pixel.
pub type Pt = (i32, i32);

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

    /// The text a list holds, for a renderer that wants to copy it (a wire form, a GPU glyph run).
    pub fn text_string(&self, s: Span) -> String {
        String::from(self.text_of(s))
    }
}

#[cfg(test)]
mod tests;
