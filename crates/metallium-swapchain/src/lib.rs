//! Presenting frames with damage (`GPU_FLIP` of the display protocol, `docs/DRIVER-PLAN.md` stage 7c in Metallium-kernel).
//!
//! A compositor with two buffers draws each frame in the one that is not on the screen. That buffer is a frame behind, so before drawing, what the
//! last frame changed is copied into it from the buffer on the screen; and the driver's copy of it is a frame behind too, so what is sent is what the
//! last frame *and* this one changed. When the driver has been restarted its copy is gone: the next frame draws everything and sends everything.
//!
//! [`Swapchain`] holds that bookkeeping and nothing else: no buffers, no system calls. A caller does
//!
//! 1. `let f = chain.begin();` then copies `f.catch_up` from buffer `f.from` to buffer `f.draw` (see [`copy_rect`]), or, if `f.everything`, draws the whole picture;
//! 2. draws the frame into buffer `f.draw` and notes the rectangles it changed;
//! 3. `let send = chain.send_list(&changed);` and presents buffer `f.draw` with those rectangles, naming the generation ([`Swapchain::generation`]);
//! 4. reports the driver's answer: [`Swapchain::presented`], [`Swapchain::wrong_generation`] (then starts over at step 1 for the same frame) or [`Swapchain::refused`].
#![no_std]
#![forbid(unsafe_code)]
extern crate alloc;

use alloc::vec::Vec;

/// A rectangle in pixels. A width or height of zero or less is empty.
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
    pub fn right(&self) -> i32 {
        self.x.saturating_add(self.w)
    }
    pub fn bottom(&self) -> i32 {
        self.y.saturating_add(self.h)
    }
    pub fn is_empty(&self) -> bool {
        self.w <= 0 || self.h <= 0
    }
    pub fn overlaps(&self, o: &Rect) -> bool {
        !self.is_empty()
            && !o.is_empty()
            && self.x < o.right()
            && o.x < self.right()
            && self.y < o.bottom()
            && o.y < self.bottom()
    }
    pub fn contains_rect(&self, o: &Rect) -> bool {
        !o.is_empty()
            && o.x >= self.x
            && o.y >= self.y
            && o.right() <= self.right()
            && o.bottom() <= self.bottom()
    }
}

/// Copy rectangle `r` (clipped to `w` x `h`) of `src` to the same place in `dst`; both are `stride` words a row.
pub fn copy_rect(src: &[u32], dst: &mut [u32], stride: i32, w: i32, h: i32, r: Rect) {
    let (x0, y0, x1, y1) = (r.x.max(0), r.y.max(0), r.right().min(w), r.bottom().min(h));
    if x0 >= x1 || y0 >= y1 || stride < w {
        return;
    }
    for y in y0..y1 {
        let row = (y * stride) as usize;
        let (a, b) = (row + x0 as usize, row + x1 as usize);
        if b > src.len() || b > dst.len() {
            return; // (a buffer too small for the screen: copy nothing rather than panic in the compositor)
        }
        dst[a..b].copy_from_slice(&src[a..b]);
    }
}

/// The smallest rectangle holding all of `rs` (empty rectangles ignored); `None` when there is nothing.
pub fn bounds(rs: &[Rect]) -> Option<Rect> {
    let mut it = rs.iter().filter(|r| !r.is_empty());
    let first = it.next()?;
    let (mut x0, mut y0, mut x1, mut y1) = (first.x, first.y, first.right(), first.bottom());
    for r in it {
        (x0, y0, x1, y1) = (
            x0.min(r.x),
            y0.min(r.y),
            x1.max(r.right()),
            y1.max(r.bottom()),
        );
    }
    Some(Rect::new(x0, y0, x1 - x0, y1 - y0))
}

/// Merge `rs` down to at most `max` rectangles that together cover every input: rectangles that overlap become their bounding box, and if more than `max`
/// remain, one bounding box. (`max` of 0 is treated as 1.)
pub fn coalesce(rs: &[Rect], max: usize) -> Vec<Rect> {
    let mut all: Vec<Rect> = rs.iter().copied().filter(|r| !r.is_empty()).collect();
    'again: loop {
        for i in 0..all.len() {
            for j in i + 1..all.len() {
                if all[i].overlaps(&all[j]) {
                    let b = bounds(&[all[i], all[j]]).unwrap_or_default();
                    all[i] = b;
                    all.swap_remove(j);
                    continue 'again;
                }
            }
        }
        break;
    }
    if all.len() > max.max(1) {
        return bounds(&all).into_iter().collect();
    }
    all
}

/// What the driver takes in one call: two rectangles.
pub const MAX_SEND: usize = 2;

/// What to do for one frame (see the crate's description).
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct Frame<'a> {
    /// The buffer to draw in (0 or 1).
    pub draw: usize,
    /// The buffer on the screen, which `catch_up` is copied from.
    pub from: usize,
    /// What the last frame changed: copy it from `from` to `draw` before drawing. Empty when `everything`.
    pub catch_up: &'a [Rect],
    /// Draw the whole picture: nothing in the buffer can be trusted (the first frame, or after a driver restart), and nothing needs copying.
    pub everything: bool,
}

/// The bookkeeping of two scanout buffers.
#[derive(Debug)]
pub struct Swapchain {
    front: usize,
    synced: bool,
    last: Vec<Rect>,
    generation: u64,
    screen: (i32, i32),
    /// What was drawn in the frame being presented (kept so a retry after a wrong generation can send the whole screen).
    pending: Vec<Rect>,
}

impl Swapchain {
    /// A swapchain for a `w` x `h` screen, with the driver generation the caller starts with (0 when it has never asked: the driver answers with its own).
    pub fn new(w: i32, h: i32, generation: u64) -> Swapchain {
        Swapchain {
            front: 0,
            synced: false,
            last: Vec::new(),
            generation,
            screen: (w, h),
            pending: Vec::new(),
        }
    }

    pub fn generation(&self) -> u64 {
        self.generation
    }

    /// The buffer on the screen.
    pub fn front(&self) -> usize {
        self.front
    }

    /// Whether the next frame can be drawn on top of the buffer's old picture (false: it must be drawn whole).
    pub fn synced(&self) -> bool {
        self.synced
    }

    /// Start a frame.
    pub fn begin(&self) -> Frame<'_> {
        Frame {
            draw: 1 - self.front,
            from: self.front,
            catch_up: if self.synced { &self.last } else { &[] },
            everything: !self.synced,
        }
    }

    /// The rectangles to send for a frame that changed `changed`: the whole screen when not synced, else what the last frame and this one changed, as at most
    /// [`MAX_SEND`] rectangles clipped to the screen.
    pub fn send_list(&mut self, changed: &[Rect]) -> Vec<Rect> {
        let screen = Rect::new(0, 0, self.screen.0, self.screen.1);
        self.pending = changed.iter().copied().filter(|r| !r.is_empty()).collect();
        if !self.synced {
            return alloc::vec![screen];
        }
        let both: Vec<Rect> = self
            .last
            .iter()
            .chain(self.pending.iter())
            .copied()
            .collect();
        let mut out = coalesce(&both, MAX_SEND);
        for r in out.iter_mut() {
            let (x0, y0, x1, y1) = (
                r.x.max(0),
                r.y.max(0),
                r.right().min(screen.w),
                r.bottom().min(screen.h),
            );
            *r = Rect::new(x0, y0, x1 - x0, y1 - y0);
        }
        out.retain(|r| !r.is_empty());
        out
    }

    /// The driver took the frame: the buffer drawn in is on the screen.
    pub fn presented(&mut self) {
        self.front = 1 - self.front;
        self.synced = true;
        self.last = core::mem::take(&mut self.pending);
    }

    /// The driver answered that the generation is not its own: it was restarted (or has never been asked), its copy of the picture is gone. Adopt its generation;
    /// the caller starts the same frame over ([`Swapchain::begin`] now says to draw everything, into the same buffer).
    pub fn wrong_generation(&mut self, driver_generation: u64) {
        self.generation = driver_generation;
        self.synced = false;
        self.pending.clear();
    }

    /// The driver does not flip (or this task may not): the caller goes back to presenting one buffer, and draws everything again.
    pub fn refused(&mut self) {
        self.synced = false;
        self.pending.clear();
        self.last.clear();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn copy_stays_inside_the_rectangle_and_the_screen() {
        let src: Vec<u32> = (0..16).collect(); // 4 x 4
        let mut dst = alloc::vec![0u32; 16];
        copy_rect(&src, &mut dst, 4, 4, 4, Rect::new(1, 1, 2, 2));
        assert_eq!(dst, [0, 0, 0, 0, 0, 5, 6, 0, 0, 9, 10, 0, 0, 0, 0, 0]);
        let mut dst = alloc::vec![0u32; 16];
        copy_rect(&src, &mut dst, 4, 4, 4, Rect::new(3, 3, 5, 5));
        assert_eq!(dst[15], 15);
        assert_eq!(dst.iter().filter(|&&v| v != 0).count(), 1);
        copy_rect(&src, &mut dst, 4, 4, 4, Rect::new(9, 9, 2, 2));
        copy_rect(&src, &mut dst, 4, 4, 4, Rect::new(-5, -5, 2, 2));
    }

    #[test]
    fn copy_into_a_buffer_that_is_too_small_does_nothing() {
        let src = alloc::vec![7u32; 4];
        let mut dst = alloc::vec![0u32; 4];
        copy_rect(&src, &mut dst, 4, 4, 4, Rect::new(0, 0, 4, 4));
        assert_eq!(dst[0], 7); // the first row fits
        let mut dst = alloc::vec![0u32; 4];
        copy_rect(&src, &mut dst, 4, 4, 4, Rect::new(0, 1, 4, 3));
        assert_eq!(dst, [0, 0, 0, 0]);
    }

    #[test]
    fn coalesce_covers_every_input_in_few_rectangles() {
        let (a, b, c) = (
            Rect::new(0, 0, 10, 10),
            Rect::new(100, 100, 5, 5),
            Rect::new(300, 0, 4, 4),
        );
        assert_eq!(coalesce(&[a, b], 2), [a, b]);
        assert_eq!(coalesce(&[], 2), []);
        assert_eq!(
            coalesce(&[a, Rect::new(5, 5, 10, 10)], 2),
            [Rect::new(0, 0, 15, 15)]
        );
        let all = coalesce(&[a, b, c], 2);
        assert_eq!(all, [Rect::new(0, 0, 304, 105)]);
        for r in [a, b, c] {
            assert!(all.iter().any(|o| o.contains_rect(&r)));
        }
        assert_eq!(coalesce(&[Rect::new(0, 0, 0, 5), a], 0), [a]);
    }

    #[test]
    fn the_first_frame_draws_and_sends_everything() {
        let mut c = Swapchain::new(100, 50, 0);
        let f = c.begin();
        assert!(f.everything && f.catch_up.is_empty() && f.draw == 1 && f.from == 0);
        assert_eq!(
            c.send_list(&[Rect::new(1, 1, 2, 2)]),
            [Rect::new(0, 0, 100, 50)]
        );
        c.presented();
        assert!(c.synced() && c.front() == 1);
    }

    #[test]
    fn later_frames_catch_up_and_send_both_frames_damage() {
        let mut c = Swapchain::new(100, 50, 7);
        let _ = c.send_list(&[Rect::new(0, 0, 10, 10)]);
        c.presented(); // frame 1 changed (0,0,10,10), buffer 1 on the screen
        let f = c.begin();
        assert_eq!((f.draw, f.from, f.everything), (0, 1, false));
        assert_eq!(f.catch_up, [Rect::new(0, 0, 10, 10)]);
        let send = c.send_list(&[Rect::new(60, 20, 5, 5)]);
        assert_eq!(send, [Rect::new(0, 0, 10, 10), Rect::new(60, 20, 5, 5)]);
        c.presented();
        assert_eq!(c.front(), 0);
        assert_eq!(c.begin().catch_up, [Rect::new(60, 20, 5, 5)]);
    }

    #[test]
    fn what_is_sent_is_clipped_to_the_screen() {
        let mut c = Swapchain::new(100, 50, 1);
        let _ = c.send_list(&[]);
        c.presented();
        let send = c.send_list(&[Rect::new(90, 40, 50, 50), Rect::new(-5, -5, 10, 10)]);
        assert!(send.len() <= MAX_SEND);
        for r in &send {
            assert!(r.x >= 0 && r.y >= 0 && r.right() <= 100 && r.bottom() <= 50);
        }
    }

    #[test]
    fn a_restarted_driver_makes_the_frame_start_over_whole() {
        let mut c = Swapchain::new(100, 50, 5);
        let _ = c.send_list(&[Rect::new(0, 0, 10, 10)]);
        c.presented();
        assert!(c.synced());
        // the driver says: not my generation
        let _ = c.send_list(&[Rect::new(1, 1, 1, 1)]);
        c.wrong_generation(9);
        assert_eq!(c.generation(), 9);
        let f = c.begin();
        assert!(f.everything && f.draw == 0, "the same buffer, drawn whole");
        assert_eq!(c.send_list(&[]), [Rect::new(0, 0, 100, 50)]);
        c.presented();
        assert!(c.synced());
        assert!(c.begin().catch_up.is_empty() || c.begin().catch_up.len() <= 1);
    }

    #[test]
    fn a_refusal_forgets_everything() {
        let mut c = Swapchain::new(100, 50, 5);
        let _ = c.send_list(&[Rect::new(0, 0, 10, 10)]);
        c.presented();
        c.refused();
        assert!(!c.synced() && c.begin().everything && c.begin().catch_up.is_empty());
    }
}
