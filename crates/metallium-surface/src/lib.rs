//! A pixel buffer and its presentation.
//!
//! [`BufferDesc`] says what a buffer of pixels looks like (size, row length, format) and checks it, so that a compositor, a greeter and a console agree and
//! nobody indexes past the end. [`Presenter`] shows frames of such a buffer through the display driver and keeps the three ways the driver has of taking a
//! frame behind one interface:
//!
//! * **flush**: the driver is asked to copy rectangles (`GPU_FLUSH2`) and answers when it is done;
//! * **asynchronous flush**: with a fence the driver answers at once and raises the fence when the copy is done; the next frame waits for it first;
//! * **flip**: two buffers, drawn in turn; the driver copies what changed and shows the one just drawn (`GPU_FLIP`, bookkeeping in `metallium-swapchain`).
//!
//! The operation numbers and flags of the protocol are the caller's ([`Proto`], taken from the OS's `proto::gpu`), and the calls are the caller's too
//! ([`Transport`]), so this crate has no system calls and a test can play the driver.
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

use alloc::vec::Vec;
use metallium_swapchain::Swapchain;
pub use metallium_swapchain::{copy_rect, Rect};

/// How the words of a buffer are laid out. The OS's framebuffers are 32 bits a pixel, `0x00RRGGBB`.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Format {
    Xrgb8888,
}

/// What a buffer of pixels looks like: `width` x `height` pixels, `stride` words (pixels) from the start of one row to the next.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct BufferDesc {
    pub width: i32,
    pub height: i32,
    pub stride: i32,
    pub format: Format,
}

impl BufferDesc {
    /// A description, or `None` when it is not one a buffer can have: a side of zero or less, a row shorter than the picture's, or a size that overflows.
    pub fn new(width: i32, height: i32, stride: i32, format: Format) -> Option<BufferDesc> {
        if width <= 0 || height <= 0 || stride < width {
            return None;
        }
        let d = BufferDesc {
            width,
            height,
            stride,
            format,
        };
        d.words()?;
        Some(d)
    }

    /// How many words the buffer needs, or `None` if that does not fit in a `usize`.
    pub fn words(&self) -> Option<usize> {
        (self.stride as usize).checked_mul(self.height as usize)
    }

    /// Bytes a pixel takes.
    pub fn bytes_per_pixel(&self) -> usize {
        match self.format {
            Format::Xrgb8888 => 4,
        }
    }

    /// Whether `buf` is big enough for this description.
    pub fn fits(&self, buf: &[u32]) -> bool {
        self.words().is_some_and(|n| buf.len() >= n)
    }

    /// The whole picture as a rectangle.
    pub fn bounds(&self) -> Rect {
        Rect::new(0, 0, self.width, self.height)
    }

    /// `r` cut to the picture; `None` if nothing of it is inside.
    pub fn clip(&self, r: Rect) -> Option<Rect> {
        let (x0, y0, x1, y1) = (
            r.x.max(0),
            r.y.max(0),
            r.right().min(self.width),
            r.bottom().min(self.height),
        );
        (x0 < x1 && y0 < y1).then(|| Rect::new(x0, y0, x1 - x0, y1 - y0))
    }
}

/// The display protocol's words: a rectangle is four 16-bit fields in one word (x, y, w, h from the low end).
pub fn pack_rect(r: &Rect) -> u64 {
    (r.x as u64 & 0xFFFF)
        | (r.y as u64 & 0xFFFF) << 16
        | (r.w as u64 & 0xFFFF) << 32
        | (r.h as u64 & 0xFFFF) << 48
}

/// The inverse of [`pack_rect`] for what a rectangle on a screen can be (non-negative fields).
pub fn unpack_rect(v: u64) -> Rect {
    Rect::new(
        (v & 0xFFFF) as i32,
        (v >> 16 & 0xFFFF) as i32,
        (v >> 32 & 0xFFFF) as i32,
        (v >> 48) as i32,
    )
}

/// The numbers of the display protocol this crate needs, from the OS's `proto::gpu`.
#[derive(Clone, Copy, Debug)]
pub struct Proto {
    /// `GPU_FLUSH2`: w1 and w2 are two rectangles.
    pub flush2: u64,
    /// `GPU_FLIP`.
    pub flip: u64,
    /// `PRESENT_ASYNC`: the flag (in w0) that asks for an answer at once and the fence raised later.
    pub async_flag: u64,
    /// `BUFFER_SHIFT`: where in w0 the buffer a call names goes.
    pub buffer_shift: u32,
    /// `BACK_BUFFER`: the name of the second buffer of tty 0.
    pub back_buffer: u64,
}

/// What the presenter needs from the system.
pub trait Transport {
    /// A call to the display driver: `Some(reply)` if it was answered, `None` if the call itself failed.
    fn call(&mut self, words: [u64; 3]) -> Option<[u64; 3]>;
    /// Wait for `fence` to reach `value` (for as long as is reasonable): whether it did.
    fn fence_wait(&mut self, fence: u64, value: u64) -> bool;
    /// Give up the fence: the driver did not keep its promise.
    fn fence_close(&mut self, fence: u64);
}

/// What to do for a frame: where to draw and what to bring up to date first. Buffer 0 is the one every client of the screen knows, buffer 1 the second.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Frame {
    /// The buffer to draw in.
    pub draw: usize,
    /// The buffer on the screen, which `catch_up` is copied from (flip only).
    pub from: usize,
    /// Rectangles to copy from `from` to `draw` before drawing (flip only).
    pub catch_up: Vec<Rect>,
    /// Draw the whole picture (nothing in the buffer can be trusted: the first flip, or after a driver restart).
    pub everything: bool,
}

/// How a frame ended.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Outcome {
    /// The driver has the frame.
    Presented,
    /// The driver's generation was not the one named (it was restarted): start the same frame again with [`Presenter::begin_frame`], which says to draw everything.
    Redraw,
    /// The driver does not flip: presenting is by flush from now on, and the caller must redraw the whole picture (nothing was presented).
    FellBack,
}

/// Things worth a line in the log, taken with [`Presenter::take_notes`].
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum Note {
    /// A fence wait failed: presents are synchronous from now on.
    FenceAbandoned,
    /// The driver refused a flip (`None`: the call failed; `Some(reply word)`): one buffer from now on.
    FlipRefused(Option<u64>),
}

/// Shows frames through the display driver.
pub struct Presenter<T: Transport> {
    t: T,
    proto: Proto,
    desc: BufferDesc,
    /// The fence of asynchronous presents (0: none) and the number of the last frame the driver took and may still be copying (0: none).
    fence: u64,
    pending: u64,
    chain: Option<Swapchain>,
    retrying: bool,
    notes: Vec<Note>,
}

impl<T: Transport> Presenter<T> {
    /// A presenter for buffers described by `desc`. `fence` is the driver's fence for asynchronous presents (0 for none); `two` says that the second buffer
    /// exists and flips are to be tried.
    pub fn new(t: T, proto: Proto, desc: BufferDesc, fence: u64, two: bool) -> Presenter<T> {
        let chain = two.then(|| Swapchain::new(desc.width, desc.height, 0));
        Presenter {
            t,
            proto,
            desc,
            fence,
            pending: 0,
            chain,
            retrying: false,
            notes: Vec::new(),
        }
    }

    pub fn desc(&self) -> &BufferDesc {
        &self.desc
    }

    /// Whether frames are flipped between two buffers (it can end: [`Outcome::FellBack`]).
    pub fn flipping(&self) -> bool {
        self.chain.is_some()
    }

    /// Whether presents are asynchronous (it can end: [`Note::FenceAbandoned`]).
    pub fn asynchronous(&self) -> bool {
        self.fence != 0
    }

    pub fn take_notes(&mut self) -> Vec<Note> {
        core::mem::take(&mut self.notes)
    }

    pub fn transport(&mut self) -> &mut T {
        &mut self.t
    }

    /// Start a frame. With one buffer this first waits for the driver to be done with the frame before (it may still be reading the buffer).
    pub fn begin_frame(&mut self) -> Frame {
        match &self.chain {
            Some(c) => {
                let f = c.begin();
                Frame {
                    draw: f.draw,
                    from: f.from,
                    catch_up: f.catch_up.to_vec(),
                    everything: f.everything,
                }
            }
            None => {
                self.wait_for_frame();
                Frame {
                    draw: 0,
                    from: 0,
                    catch_up: Vec::new(),
                    everything: false,
                }
            }
        }
    }

    /// The frame is drawn: `changed` is what it changed. Presents it.
    pub fn end_frame(&mut self, changed: &[Rect]) -> Outcome {
        match self.chain.as_mut() {
            None => {
                self.flush(changed);
                Outcome::Presented
            }
            Some(c) => {
                let draw = c.begin().draw;
                let send = c.send_list(changed);
                let which = if draw == 0 { 0 } else { self.proto.back_buffer };
                let flag = if self.fence != 0 {
                    self.proto.async_flag
                } else {
                    0
                };
                let w0 = self.proto.flip
                    | which << self.proto.buffer_shift
                    | flag
                    | c.generation() << 32;
                let reply = self.t.call([
                    w0,
                    send.first().map_or(0, pack_rect),
                    send.get(1).map_or(0, pack_rect),
                ]);
                match reply {
                    Some(r) if r[0] == 0 => {
                        c.presented();
                        self.retrying = false;
                        Outcome::Presented
                    }
                    Some(r) if r[0] == 4 && !self.retrying => {
                        // the driver is another run of the driver (or had never been asked): its copy of the picture is gone
                        c.wrong_generation(r[1]);
                        self.retrying = true;
                        Outcome::Redraw
                    }
                    other => {
                        self.notes.push(Note::FlipRefused(other.map(|r| r[0])));
                        self.chain = None;
                        self.retrying = false;
                        Outcome::FellBack
                    }
                }
            }
        }
    }

    /// Present rectangles of buffer 0, two to a call. With a fence the driver answers once it has the rectangles and copies them while the caller goes on.
    fn flush(&mut self, rects: &[Rect]) {
        let flag = if self.fence != 0 {
            self.proto.async_flag
        } else {
            0
        };
        for pair in rects.chunks(2) {
            let r = self.t.call([
                self.proto.flush2 | flag,
                pack_rect(&pair[0]),
                pair.get(1).map_or(0, pack_rect),
            ]);
            if let Some(r) = r {
                if r[0] == 0 && r[1] != 0 {
                    self.pending = r[1]; // (a later frame's number is higher: waiting for it covers the earlier ones)
                }
            }
        }
    }

    fn wait_for_frame(&mut self) {
        if self.pending == 0 {
            return;
        }
        let ok = self.t.fence_wait(self.fence, self.pending);
        self.pending = 0;
        if !ok {
            self.t.fence_close(self.fence);
            self.fence = 0;
            self.notes.push(Note::FenceAbandoned);
        }
    }
}

#[cfg(test)]
mod tests;
