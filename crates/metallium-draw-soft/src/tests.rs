use super::*;
use alloc::vec;
use metallium_draw::wire::{self, WireError};
use metallium_draw::{FaceId, Frame, ImageId, ImageRef, NoImages, Rect as DRect};

const W: i32 = 64;
const H: i32 = 48;

struct One {
    px: Vec<u32>,
    w: i32,
    h: i32,
}
impl Images for One {
    fn image(&self, id: ImageId) -> Option<ImageRef<'_>> {
        (id.0 == 1).then_some(ImageRef {
            px: &self.px,
            w: self.w,
            h: self.h,
            stride: self.w,
        })
    }
}

fn pattern() -> One {
    let (w, h) = (20, 12);
    One {
        px: (0..w * h)
            .map(|i| (i as u32).wrapping_mul(2654435761) & 0xFF_FFFF)
            .collect(),
        w,
        h,
    }
}

fn background() -> Vec<u32> {
    (0..W * H)
        .map(|i| (i as u32).wrapping_mul(40503) & 0xFF_FFFF)
        .collect()
}

fn dr(x: i32, y: i32, w: i32, h: i32) -> DRect {
    DRect::new(x, y, w, h)
}

/// A scene touching every command, as a list and as the same calls on a canvas.
fn scene(l: &mut CommandList) {
    l.gradient_v(dr(0, 0, W, H), 0x102030, 0x806040).unwrap();
    l.shadow(dr(8, 8, 30, 20), 6, 5, 200, 3).unwrap();
    l.shadow_color(dr(10, 10, 30, 20), 6, 6, 180, 2, 0x203060)
        .unwrap();
    l.fill_round(dr(8, 8, 30, 20), 6, 0xE0E0F0, 255).unwrap();
    l.fill_blend(dr(20, 15, 40, 25), 0xFF0000, 100).unwrap();
    l.fill(dr(-5, -5, 10, 10), 0x00FF00).unwrap();
    l.push_clip(dr(30, 20, 25, 20)).unwrap();
    l.blit(ImageId(1), 28, 18).unwrap();
    l.blit_scaled(ImageId(1), dr(32, 22, 40, 30), 5, 200)
        .unwrap();
    l.text(33, 24, 1, 0xFFFFFF, 255, "Hi").unwrap();
    l.pop_clip().unwrap();
    l.poly(
        &[(16 * 5, 16 * 30), (16 * 25, 16 * 32), (16 * 12, 16 * 45)],
        0xFFFF00,
        220,
    )
    .unwrap();
    l.line((16 * 2, 16 * 2), (16 * 60, 16 * 40), 16 * 3, 0xFF00FF, 255)
        .unwrap();
    l.disc((16 * 50, 16 * 10), 16 * 6, 0x00FFFF, 180).unwrap();
    l.label(3, 30, FaceId::Body, 0xFFFFFF, 230, "Label")
        .unwrap();
}

fn direct(c: &mut Canvas<'_>, img: &One) {
    c.gradient_v(Rect::new(0, 0, W, H), 0x102030, 0x806040);
    c.shadow(Rect::new(8, 8, 30, 20), 6, 5, 200, 3);
    c.shadow_color(Rect::new(10, 10, 30, 20), 6, 6, 180, 2, 0x203060);
    c.fill_round(Rect::new(8, 8, 30, 20), 6, 0xE0E0F0, 255);
    c.fill_blend(Rect::new(20, 15, 40, 25), 0xFF0000, 100);
    c.fill(Rect::new(-5, -5, 10, 10), 0x00FF00);
    let old = c.clip();
    c.set_clip(old.intersect(&Rect::new(30, 20, 25, 20)));
    c.blit(&img.px, img.w, img.h, img.w, 28, 18);
    c.blit_scaled(
        &img.px,
        img.w,
        img.h,
        img.w,
        Rect::new(32, 22, 40, 30),
        5,
        200,
    );
    c.text(33, 24, 1, 0xFFFFFF, 255, "Hi");
    c.set_clip(old);
    c.fill_poly(
        &[(16 * 5, 16 * 30), (16 * 25, 16 * 32), (16 * 12, 16 * 45)],
        0xFFFF00,
        220,
    );
    c.line((16 * 2, 16 * 2), (16 * 60, 16 * 40), 16 * 3, 0xFF00FF, 255);
    c.fill_disc((16 * 50, 16 * 10), 16 * 6, 0x00FFFF, 180);
    c.label(
        3,
        30,
        &metallium_gfx::typeface::BODY,
        0xFFFFFF,
        230,
        "Label",
    );
}

#[test]
fn list_draws_what_the_same_calls_draw() {
    let img = pattern();
    let mut a = background();
    let mut b = background();
    direct(&mut Canvas::new(&mut a, W, H, W), &img);
    let mut l = CommandList::new();
    scene(&mut l);
    let st = render(&l, &img, &mut Canvas::new(&mut b, W, H, W));
    assert_eq!(a, b);
    assert_eq!(
        st,
        Stats {
            drawn: l.len() as u32,
            missing_images: 0
        }
    );
    assert_ne!(a, background());
}

#[test]
fn rendering_twice_is_the_same_as_rendering_once_after_a_clear() {
    let img = pattern();
    let mut l = CommandList::new();
    scene(&mut l);
    let mut a = background();
    let mut b = background();
    render(&l, &img, &mut Canvas::new(&mut a, W, H, W));
    render(&l, &img, &mut Canvas::new(&mut b, W, H, W));
    assert_eq!(a, b);
}

#[test]
fn unknown_image_draws_nothing_and_is_counted() {
    let mut l = CommandList::new();
    l.blit(ImageId(9), 0, 0).unwrap();
    l.blit_scaled(ImageId(9), dr(0, 0, 10, 10), 0, 255).unwrap();
    let mut px = background();
    let st = render(&l, &NoImages, &mut Canvas::new(&mut px, W, H, W));
    assert_eq!(px, background());
    assert_eq!(st.missing_images, 2);
}

#[test]
fn clip_limits_drawing_and_unbalanced_lists_do_not_leak() {
    let mut l = CommandList::new();
    l.push_clip(dr(10, 10, 5, 5)).unwrap();
    l.push_clip(dr(12, 12, 100, 100)).unwrap(); // nested: the intersection, 3 x 3
    l.fill(dr(0, 0, W, H), 0xABCDEF).unwrap();
    let mut px = vec![0u32; (W * H) as usize];
    let mut c = Canvas::new(&mut px, W, H, W);
    render(&l, &NoImages, &mut c);
    assert_eq!(c.clip(), Rect::new(0, 0, W, H)); // restored although two clips were left open
    let n = px.iter().filter(|&&p| p == 0xABCDEF).count();
    assert_eq!(n, 9);
}

#[test]
fn pop_restores_the_outer_clip() {
    let mut l = CommandList::new();
    l.push_clip(dr(0, 0, 4, 4)).unwrap();
    l.pop_clip().unwrap();
    l.fill(dr(0, 0, 8, 8), 1).unwrap();
    let mut px = vec![0u32; 64];
    render(&l, &NoImages, &mut Canvas::new(&mut px, 8, 8, 8));
    assert!(px.iter().all(|&p| p == 1));
}

#[test]
fn absurd_numbers_do_not_write_outside() {
    let mut l = CommandList::new();
    l.fill(dr(i32::MIN, i32::MIN, i32::MAX, i32::MAX), 1)
        .unwrap();
    l.fill_round(dr(-5, -5, i32::MAX, 10), i32::MAX, 2, 999)
        .unwrap();
    l.shadow(dr(0, 0, 8, 8), 4, 3, 255, i32::MAX / 2).unwrap();
    l.text(i32::MAX, i32::MIN, 1000, 0xFFFFFF, 999, "x")
        .unwrap();
    l.line((i32::MIN / 2, 0), (i32::MAX / 2, 99), 5, 3, 255)
        .unwrap();
    let mut px = vec![0u32; 64];
    render(&l, &NoImages, &mut Canvas::new(&mut px, 8, 8, 8)); // must not panic
}

#[test]
fn every_face_round_trips() {
    for id in [
        FaceId::Caption,
        FaceId::Body,
        FaceId::Title,
        FaceId::Large,
        FaceId::Display,
        FaceId::Mono,
    ] {
        assert_eq!(face_id(face(id)), Some(id));
    }
}

// ---------------------------------------------------------------------------------------------------------------
// damage: every pixel a command changes is inside the rectangles it reports
// ---------------------------------------------------------------------------------------------------------------
struct Rng(u64);
impl Rng {
    fn next(&mut self) -> u32 {
        self.0 = self
            .0
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        (self.0 >> 33) as u32
    }
    fn range(&mut self, lo: i32, hi: i32) -> i32 {
        lo + (self.next() % (hi - lo + 1) as u32) as i32
    }
    /// Mostly on the canvas, sometimes beside it, sometimes absurd.
    fn coord(&mut self, span: i32) -> i32 {
        match self.next() % 20 {
            0 => i32::MIN + self.range(0, 1000),
            1 => i32::MAX - self.range(0, 1000),
            2..=4 => self.range(-3 * span, 4 * span),
            _ => self.range(-8, span + 8),
        }
    }
    fn size(&mut self, span: i32) -> i32 {
        match self.next() % 20 {
            0 => i32::MAX,
            1 => -self.range(0, 20),
            _ => self.range(0, span),
        }
    }
    fn color(&mut self) -> u32 {
        self.next() & 0xFF_FFFF
    }
    fn alpha(&mut self) -> u32 {
        if self.next().is_multiple_of(4) {
            255
        } else {
            self.range(0, 300) as u32
        }
    }
}

const FACES: [FaceId; 6] = [
    FaceId::Caption,
    FaceId::Body,
    FaceId::Title,
    FaceId::Large,
    FaceId::Display,
    FaceId::Mono,
];
const WORDS: [&str; 6] = [
    "",
    "i",
    "Hello, world",
    "WWWWWWWW",
    "gjpqy_ ÿ€ ",
    "Settings and more",
];

fn random_command(r: &mut Rng, l: &mut CommandList) {
    let (cw, ch) = (W, H);
    let rect = |r: &mut Rng| dr(r.coord(cw), r.coord(ch), r.size(cw), r.size(ch));
    let pt = |r: &mut Rng| {
        (
            (r.coord(cw) / 2)
                .saturating_mul(16)
                .saturating_add(r.range(0, 15)),
            (r.coord(ch) / 2)
                .saturating_mul(16)
                .saturating_add(r.range(0, 15)),
        )
    };
    let _ = match r.next() % 15 {
        0 => l.fill(rect(r), r.color()),
        1 => l.fill_blend(rect(r), r.color(), r.alpha()),
        2 => l.gradient_v(rect(r), r.color(), r.color()),
        3 => {
            let (q, rad) = (rect(r), r.range(-3, 40));
            l.fill_round(q, rad, r.color(), r.alpha())
        }
        4 => {
            let (q, rad, n, s, off) = (
                rect(r),
                r.range(0, 12),
                r.range(-2, 9),
                r.alpha(),
                r.range(-6, 12),
            );
            l.shadow(q, rad, n, s, off)
        }
        5 => {
            let (q, rad, n, s, off, c) = (
                rect(r),
                r.range(0, 12),
                r.range(-2, 9),
                r.alpha(),
                r.range(-6, 12),
                r.color(),
            );
            l.shadow_color(q, rad, n, s, off, c)
        }
        6 => l.blit(ImageId(r.range(0, 2) as u32), r.coord(cw), r.coord(ch)),
        7 => {
            let (q, rad, a) = (rect(r), r.range(0, 12), r.alpha());
            l.blit_scaled(ImageId(r.range(0, 2) as u32), q, rad, a)
        }
        8 => {
            let (x, y, sc, c, a) = (
                r.coord(cw),
                r.coord(ch),
                r.range(-1, 20),
                r.color(),
                r.alpha(),
            );
            l.text(x, y, sc, c, a, WORDS[r.next() as usize % WORDS.len()])
        }
        9 => {
            let (x, y, c, a) = (r.coord(cw), r.coord(ch), r.color(), r.alpha());
            l.label(
                x,
                y,
                FACES[r.next() as usize % FACES.len()],
                c,
                a,
                WORDS[r.next() as usize % WORDS.len()],
            )
        }
        10 => {
            let n = r.range(0, 7) as usize;
            let pts: Vec<_> = (0..n).map(|_| pt(r)).collect();
            l.poly(&pts, r.color(), r.alpha())
        }
        11 => {
            let (a, b, w, c, al) = (pt(r), pt(r), r.range(-16, 16 * 12), r.color(), r.alpha());
            l.line(a, b, w, c, al)
        }
        12 => {
            let (c, rad, col, a) = (pt(r), r.range(-16, 16 * 30), r.color(), r.alpha());
            l.disc(c, rad, col, a)
        }
        13 => {
            let (x, y, pc, c, a) = (
                r.coord(cw),
                r.coord(ch),
                r.range(-50, 500),
                r.color(),
                r.alpha(),
            );
            l.mono(x, y, pc, c, a, WORDS[r.next() as usize % WORDS.len()])
        }
        _ => {
            if r.next().is_multiple_of(2) {
                let q = rect(r);
                l.push_clip(q)
            } else {
                l.pop_clip()
            }
        }
    };
}

#[test]
fn every_changed_pixel_is_inside_the_reported_damage() {
    let img = pattern();
    let mut r = Rng(0x5eed);
    let mut checked = 0;
    let mut changed_total = 0;
    for round in 0..3000 {
        let mut l = CommandList::new();
        let n = if round % 3 == 0 { 1 } else { r.range(2, 8) };
        for _ in 0..n {
            random_command(&mut r, &mut l);
        }
        // a canvas of noise, so that a pixel drawn the colour it already was cannot hide a missing rectangle: each run is compared with a run on another noise
        let noise = |seed: u32| -> Vec<u32> {
            (0..W * H)
                .map(|i| (i as u32 ^ seed).wrapping_mul(2654435761) >> 8 & 0xFF_FFFF)
                .collect()
        };
        let (mut a, mut b) = (noise(1), noise(0x9E3779B9));
        let (a0, b0) = (a.clone(), b.clone());
        render(&l, &img, &mut Canvas::new(&mut a, W, H, W));
        render(&l, &img, &mut Canvas::new(&mut b, W, H, W));
        let rects = l.damage(&img, &SoftMeasure);
        for y in 0..H {
            for x in 0..W {
                let i = (y * W + x) as usize;
                if a[i] != a0[i] || b[i] != b0[i] {
                    changed_total += 1;
                    assert!(rects.iter().any(|q| q.contains(x, y)), "round {round}: pixel ({x},{y}) changed but is in no rectangle; commands {:?}", l.commands());
                }
            }
        }
        checked += 1;
    }
    assert_eq!(checked, 3000);
    assert!(
        changed_total > 100_000,
        "the commands drew almost nothing ({changed_total} pixels): the test proves little"
    );
}

#[test]
fn damage_is_tight_enough_to_be_useful() {
    // a small label, a small fill and a small disc on a big canvas report small rectangles
    let mut l = CommandList::new();
    l.label(10, 10, FaceId::Body, 0xFFFFFF, 255, "Hi").unwrap();
    l.fill(dr(30, 30, 5, 5), 1).unwrap();
    l.disc((16 * 50, 16 * 20), 16 * 3, 1, 255).unwrap();
    let d = l.damage(&NoImages, &SoftMeasure);
    assert_eq!(d.len(), 3);
    for q in &d {
        assert!(q.w < 40 && q.h < 40, "{q:?}");
    }
}

#[test]
fn absurd_shadow_counts_are_brought_down_and_empty_shadows_draw_nothing() {
    let mut l = CommandList::new();
    l.shadow(dr(10, 10, 20, 20), 4, i32::MAX, 200, 0).unwrap(); // would be two billion layers
    l.shadow_color(dr(10, 10, 20, 20), 4, i32::MAX, 200, 0, 0x102030)
        .unwrap();
    let mut px = background();
    render(&l, &NoImages, &mut Canvas::new(&mut px, W, H, W)); // finishes
    assert_ne!(px, background());
    let mut l = CommandList::new();
    l.shadow(dr(10, 10, 0, 20), 4, 5, 200, 0).unwrap();
    l.shadow_color(dr(10, 10, -4, 20), 4, 5, 200, 0, 0).unwrap();
    let mut px = background();
    render(&l, &NoImages, &mut Canvas::new(&mut px, W, H, W));
    assert_eq!(px, background());
    assert!(l.damage(&NoImages, &SoftMeasure).is_empty());
}

#[test]
fn a_rectangle_wider_than_the_limit_still_covers_the_canvas() {
    // edges are clamped, not sizes: this one starts far left and ends far right, so it covers every pixel
    let mut l = CommandList::new();
    l.fill(dr(i32::MIN / 2, -5, i32::MAX, 1000), 0xABCDEF)
        .unwrap();
    let mut px = background();
    render(&l, &NoImages, &mut Canvas::new(&mut px, W, H, W));
    assert!(px.iter().all(|&p| p == 0xABCDEF));
    assert_eq!(l.damage(&NoImages, &SoftMeasure).len(), 1);
}

// ---------------------------------------------------------------------------------------------------------------
// frame diff: every pixel that differs between two frames is inside the rectangles the diff gives
// ---------------------------------------------------------------------------------------------------------------
fn list_of(seeds: &[u64]) -> CommandList {
    let mut l = CommandList::new();
    for &s in seeds {
        random_command(&mut Rng(s), &mut l);
    }
    l
}

fn noise_canvas() -> Vec<u32> {
    (0..W * H)
        .map(|i| (i as u32 ^ 7).wrapping_mul(2654435761) >> 8 & 0xFF_FFFF)
        .collect()
}

fn other_pattern() -> One {
    let mut p = pattern();
    for (i, px) in p.px.iter_mut().enumerate() {
        *px = px.wrapping_add(i as u32 * 977) & 0xFF_FFFF;
    }
    p
}

#[test]
fn every_pixel_that_differs_between_frames_is_inside_the_diff() {
    let (img_a, img_b) = (pattern(), other_pattern());
    let mut r = Rng(0xd1ff);
    let mut differing = 0usize;
    let mut empty_diffs = 0;
    for round in 0..4000 {
        let n = r.range(1, 9) as usize;
        let a: Vec<u64> = (0..n)
            .map(|_| r.next() as u64 | (r.next() as u64) << 32)
            .collect();
        let mut b = a.clone();
        for _ in 0..r.range(0, 3) {
            let fresh = r.next() as u64 | (r.next() as u64) << 32;
            match r.next() % 3 {
                0 if !b.is_empty() => {
                    let i = r.next() as usize % b.len();
                    b[i] = fresh;
                }
                1 => {
                    let i = r.next() as usize % (b.len() + 1);
                    b.insert(i, fresh);
                }
                _ if !b.is_empty() => {
                    let i = r.next() as usize % b.len();
                    b.remove(i);
                }
                _ => {}
            }
        }
        let (la, lb) = (list_of(&a), list_of(&b));
        // half the rounds also change the pixels of the images (the same ids): a blit is then different without its command being different
        let new_images: &One = if round % 2 == 0 { &img_a } else { &img_b };
        let (fa, fb) = (
            Frame::new(la.clone(), &img_a, &SoftMeasure),
            Frame::new(lb.clone(), new_images, &SoftMeasure),
        );
        let diff = fa.diff(&fb);
        let (mut pa, mut pb) = (noise_canvas(), noise_canvas());
        render(&la, &img_a, &mut Canvas::new(&mut pa, W, H, W));
        render(&lb, new_images, &mut Canvas::new(&mut pb, W, H, W));
        if diff.is_empty() {
            empty_diffs += 1;
        }
        for y in 0..H {
            for x in 0..W {
                let i = (y * W + x) as usize;
                if pa[i] != pb[i] {
                    differing += 1;
                    assert!(diff.iter().any(|q| q.contains(x, y)), "round {round}: pixel ({x},{y}) differs but is in no rectangle of the diff\\nold {:?}\\nnew {:?}", la.commands(), lb.commands());
                }
            }
        }
    }
    assert!(
        differing > 50_000,
        "the frames differed in only {differing} pixels: the test proves little"
    );
    assert!(
        empty_diffs > 100,
        "no round had an empty diff ({empty_diffs}): the shared parts are not being left out"
    );
}

#[test]
fn the_diff_of_a_small_change_is_small() {
    let (img, one) = (pattern(), pattern());
    let _ = &one;
    let build = |color: u32| {
        let mut l = CommandList::new();
        l.fill(dr(0, 0, W, H), 0x101010).unwrap();
        l.fill(dr(5, 5, 20, 10), 0x202020).unwrap();
        l.fill(dr(40, 30, 10, 8), color).unwrap();
        l.label(5, 20, FaceId::Body, 0xFFFFFF, 255, "Static")
            .unwrap();
        l.fill(dr(0, H - 4, W, 4), 0x303030).unwrap();
        Frame::new(l, &img, &SoftMeasure)
    };
    let (a, b) = (build(0x112233), build(0x445566));
    assert_eq!(
        a.diff(&a),
        Vec::<DRect>::new(),
        "the same frame twice: nothing to draw"
    );
    assert_eq!(
        a.diff(&b),
        [dr(40, 30, 10, 8), dr(40, 30, 10, 8)],
        "one fill changed: its own rectangle (old and new)"
    );
}

#[test]
fn clip_changes_make_everything_after_them_count() {
    let img = pattern();
    let frame = |clip: i32| {
        let mut l = CommandList::new();
        l.fill(dr(0, 44, 3, 3), 1).unwrap(); // shared, and nothing else touches it
        l.push_clip(dr(0, 0, clip, clip)).unwrap();
        l.fill(dr(0, 0, 60, 40), 2).unwrap();
        l.pop_clip().unwrap();
        l.fill(dr(50, 40, 10, 6), 3).unwrap(); // identical in both, but after a clip that differs
        Frame::new(l, &img, &SoftMeasure)
    };
    let d = frame(20).diff(&frame(30));
    assert!(d.iter().any(|q| q.contains(55, 43)), "{d:?}");
    assert!(d.iter().any(|q| q.contains(25, 25)));
    assert!(
        !d.iter().any(|q| q.contains(1, 45)),
        "the first fill is shared and was left out"
    );
}

#[test]
fn a_blit_is_always_in_the_diff() {
    let img = pattern();
    let build = || {
        let mut l = CommandList::new();
        l.fill(dr(0, 0, W, H), 1).unwrap();
        l.blit(ImageId(1), 10, 10).unwrap();
        Frame::new(l, &img, &SoftMeasure)
    };
    let (a, b) = (build(), build());
    let d = a.diff(&b);
    assert!(
        d.iter().any(|q| q.contains(12, 12)),
        "the image may have changed: {d:?}"
    );
    assert!(!d.iter().any(|q| q.contains(0, 0)));
}

/// Lists with no image commands (a message cannot carry them), from `n` seeds: each of one to eight random commands.
fn wire_lists(n: u64) -> Vec<CommandList> {
    let mut out = Vec::new();
    for seed in 0..n {
        let mut r = Rng(seed * 7919 + 1);
        let mut l = CommandList::new();
        for _ in 0..1 + r.next() % 8 {
            random_command(&mut r, &mut l);
        }
        if wire::encode(&l).is_ok() {
            out.push(l);
        }
    }
    out
}

fn draw_on_noise(l: &CommandList) -> Vec<u32> {
    let mut px = noise_canvas();
    render(l, &NoImages, &mut Canvas::new(&mut px, W, H, W));
    px
}

#[test]
fn a_list_survives_the_wire_and_draws_the_same() {
    let lists = wire_lists(4000);
    assert!(lists.len() > 2000, "{} lists without images", lists.len());
    for (k, l) in lists.iter().enumerate() {
        let bytes = wire::encode(l).unwrap();
        let back =
            wire::decode(&bytes, 16_384, 256 * 1024).unwrap_or_else(|e| panic!("list {k}: {e:?}"));
        assert!(
            l.same_commands(&back),
            "list {k}: the commands changed on the way"
        );
        assert_eq!(
            draw_on_noise(l),
            draw_on_noise(&back),
            "list {k}: different pixels"
        );
        assert_eq!(
            wire::encode(&back).unwrap(),
            bytes,
            "list {k}: encoding twice differs"
        );
    }
}

#[test]
fn a_message_cut_short_or_added_to_is_refused() {
    for l in wire_lists(300) {
        let bytes = wire::encode(&l).unwrap();
        for n in 0..bytes.len() {
            assert!(
                wire::decode(&bytes[..n], 16_384, 256 * 1024).is_err(),
                "{n} of {} bytes were taken",
                bytes.len()
            );
        }
        let mut more = bytes.clone();
        more.push(0);
        assert_eq!(
            wire::decode(&more, 16_384, 256 * 1024).err(),
            Some(WireError::Length)
        );
    }
}

#[test]
fn bytes_nobody_trusts_never_panic_and_what_is_taken_can_be_drawn() {
    let mut taken = 0;
    let mut refused = 0;
    let mut r = Rng(99);
    for l in wire_lists(600) {
        let bytes = wire::encode(&l).unwrap();
        for _ in 0..20 {
            let mut b = bytes.clone();
            for _ in 0..1 + r.next() % 4 {
                let at = r.next() as usize % b.len();
                b[at] = r.next() as u8;
            }
            match wire::decode(&b, 16_384, 256 * 1024) {
                Ok(l) => {
                    taken += 1;
                    // whatever was taken draws (absurd numbers included) without a panic, here and at an offset
                    draw_on_noise(&l);
                    let mut px = noise_canvas();
                    render_at(&l, &NoImages, &mut Canvas::new(&mut px, W, H, W), -5, 7);
                }
                Err(_) => refused += 1,
            }
        }
    }
    assert!(
        taken > 1000 && refused > 1000,
        "taken {taken}, refused {refused}"
    );
}

#[test]
fn a_message_that_claims_more_than_it_holds_costs_nothing() {
    // a polygon of four billion points, and 4 billion commands, in a message of a few bytes
    let mut m = vec![wire::VERSION];
    m.extend_from_slice(&1u32.to_le_bytes());
    m.push(11); // Poly
    m.extend_from_slice(&0u32.to_le_bytes());
    m.extend_from_slice(&255u32.to_le_bytes());
    m.extend_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(
        wire::decode(&m, 16_384, 256 * 1024).err(),
        Some(WireError::Length)
    );
    let mut m = vec![wire::VERSION];
    m.extend_from_slice(&u32::MAX.to_le_bytes());
    assert_eq!(
        wire::decode(&m, 16_384, 256 * 1024).err(),
        Some(WireError::Length)
    );
    // wrong version, unknown tag, unknown face, text that is not UTF-8
    assert_eq!(
        wire::decode(&[2, 0, 0, 0, 0], 10, 10).err(),
        Some(WireError::Version)
    );
    assert_eq!(
        wire::decode(&[1, 1, 0, 0, 0, 200], 10, 10).err(),
        Some(WireError::Tag(200))
    );
    assert_eq!(
        wire::decode(&[1, 1, 0, 0, 0, 17], 10, 10).err(),
        Some(WireError::Tag(17))
    );
    let mut text = vec![wire::VERSION, 1, 0, 0, 0, 9];
    text.extend_from_slice(&[0; 12]); // x, y, scale
    text.extend_from_slice(&[0; 8]); // colour, alpha
    text.extend_from_slice(&1u32.to_le_bytes());
    text.push(0xFF);
    assert_eq!(wire::decode(&text, 10, 10).err(), Some(WireError::Utf8));
    let mut face = vec![wire::VERSION, 1, 0, 0, 0, 10];
    face.extend_from_slice(&[0; 8]);
    face.push(9);
    face.extend_from_slice(&[0; 12]);
    assert_eq!(wire::decode(&face, 10, 10).err(), Some(WireError::Face(9)));
}

#[test]
fn a_message_past_the_list_limits_is_refused() {
    let mut l = CommandList::new();
    for i in 0..50 {
        l.fill(DRect::new(i, 0, 1, 1), 5).unwrap();
    }
    let bytes = wire::encode(&l).unwrap();
    assert!(wire::decode(&bytes, 50, 1000).is_ok());
    assert_eq!(
        wire::decode(&bytes, 49, 1000).err(),
        Some(WireError::Full(metallium_draw::Full::Commands))
    );
    let mut t = CommandList::new();
    t.label(0, 0, FaceId::Body, 1, 255, "0123456789").unwrap();
    let bytes = wire::encode(&t).unwrap();
    assert_eq!(
        wire::decode(&bytes, 10, 9).err(),
        Some(WireError::Full(metallium_draw::Full::Data))
    );
}

/// A list drawn at an offset on a bigger canvas, inside a clip, looks exactly as it does alone, and nothing outside the clip changes.
#[test]
fn a_list_drawn_at_an_offset_is_the_same_picture_and_stays_in_its_clip() {
    let (bw, bh, ox, oy) = (W + 40, H + 30, 17, 9);
    let mut checked = 0;
    for l in wire_lists(1500) {
        let alone = draw_on_noise(&l);
        let mut big: Vec<u32> = (0..bw * bh)
            .map(|i| (i as u32).wrapping_mul(40503) & 0xFF_FFFF)
            .collect();
        let before = big.clone();
        let mut c = Canvas::new(&mut big, bw, bh, bw);
        c.set_clip(Rect::new(ox, oy, W, H));
        // the window's own pixels are the noise the standalone run started from
        let noise = noise_canvas();
        for y in 0..H {
            for x in 0..W {
                c.fill(Rect::new(ox + x, oy + y, 1, 1), noise[(y * W + x) as usize]);
            }
        }
        render_at(&l, &NoImages, &mut c, ox, oy);
        c.set_clip(Rect::new(0, 0, bw, bh));
        for y in 0..bh {
            for x in 0..bw {
                let got = big[(y * bw + x) as usize];
                if (ox..ox + W).contains(&x) && (oy..oy + H).contains(&y) {
                    assert_eq!(
                        got,
                        alone[((y - oy) * W + (x - ox)) as usize],
                        "at ({x},{y}) inside the window"
                    );
                } else {
                    assert_eq!(
                        got,
                        before[(y * bw + x) as usize],
                        "at ({x},{y}) outside the window"
                    );
                }
            }
        }
        checked += 1;
    }
    assert!(checked > 700);
}

#[test]
fn monospace_text_is_what_the_direct_call_draws_and_stays_in_its_clip() {
    let words = ["Hello, grid", "0123456789 abc", "\u{e9}t\u{e9} ~ {}", ""];
    for (k, w) in words.iter().enumerate() {
        for pc in [100, 125, 150, 190, 400, 1000, -3] {
            let (x, y, a) = (3 + k as i32 * 2, 5 - k as i32, [255, 200, 90, 0][k]);
            let mut l = CommandList::new();
            l.mono(x, y, pc, 0xE0E0E0, a, w).unwrap();
            let mut listed = noise_canvas();
            render(&l, &NoImages, &mut Canvas::new(&mut listed, W, H, W));
            let mut direct = noise_canvas();
            mono_label(
                &mut Canvas::new(&mut direct, W, H, W),
                x,
                y,
                pc,
                0xE0E0E0,
                a,
                w,
            );
            assert_eq!(listed, direct, "{w:?} at {pc}%");
            // clipped: nothing outside the clip changes, and inside it the picture is the unclipped one
            let clip = Rect::new(10, 8, 30, 20);
            let mut c = noise_canvas();
            {
                let mut cv = Canvas::new(&mut c, W, H, W);
                cv.set_clip(clip);
                mono_label(&mut cv, x, y, pc, 0xE0E0E0, a, w);
            }
            let plain = noise_canvas();
            for yy in 0..H {
                for xx in 0..W {
                    let i = (yy * W + xx) as usize;
                    if clip.contains(xx, yy) {
                        assert_eq!(
                            c[i], direct[i],
                            "({xx},{yy}) inside the clip, {w:?} at {pc}%"
                        );
                    } else {
                        assert_eq!(c[i], plain[i], "({xx},{yy}) outside the clip");
                    }
                }
            }
        }
    }
}

#[test]
fn monospace_text_is_measured_where_it_is_drawn() {
    // every pixel it changes is inside what the list says it can touch
    for pc in [100, 125, 190, 400] {
        let mut l = CommandList::new();
        l.mono(7, 9, pc, 0xFFFFFF, 255, "Mg|j_ 12").unwrap();
        let bounds = l.damage(&NoImages, &SoftMeasure)[0];
        let mut after = noise_canvas();
        render(&l, &NoImages, &mut Canvas::new(&mut after, W, H, W));
        let before = noise_canvas();
        let mut changed = 0;
        for yy in 0..H {
            for xx in 0..W {
                if after[(yy * W + xx) as usize] != before[(yy * W + xx) as usize] {
                    changed += 1;
                    assert!(
                        bounds.contains(xx, yy),
                        "({xx},{yy}) changed outside {bounds:?} at {pc}%"
                    );
                }
            }
        }
        assert!(changed > 20, "something was drawn at {pc}%");
    }
}

#[test]
fn a_very_long_monospace_line_costs_what_is_on_the_canvas() {
    // 200 000 glyphs, almost all far to the right of a 64-pixel canvas: culled, so this is quick
    let long: alloc::string::String = core::iter::repeat_n('m', 200_000).collect();
    let mut l = CommandList::new();
    l.mono(-30, 4, 190, 0xFFFFFF, 255, &long).unwrap();
    let mut px = noise_canvas();
    let st = render(&l, &NoImages, &mut Canvas::new(&mut px, W, H, W));
    assert_eq!(st.drawn, 1);
    let bytes = wire::encode(&l).unwrap();
    assert_eq!(wire::decode(&bytes, 100, 1 << 20).unwrap().len(), 1);
}

#[test]
fn the_fill_hook_sees_each_fill_clipped_and_a_taken_fill_is_not_drawn_again() {
    let mut l = CommandList::new();
    l.fill(dr(0, 0, 10, 10), 0x111111).unwrap();
    l.push_clip(dr(2, 2, 4, 4)).unwrap();
    l.fill(dr(0, 0, 10, 10), 0x222222).unwrap(); // the hook sees 4x4 at (2, 2) (the clip), moved by the list's origin
    l.pop_clip().unwrap();
    l.fill(dr(100, 100, 5, 5), 0x333333).unwrap(); // wholly outside the canvas: the hook is not asked
    let mut seen = Vec::new();
    let mut px = vec![0u32; (W * H) as usize];
    let mut c = Canvas::new(&mut px, W, H, W);
    // the hook takes the first fill only (it "draws" it on the GPU: nothing appears in the pixels)
    let mut hook = |r: Rect, color: u32| {
        seen.push((r, color));
        color == 0x111111
    };
    render_at_with(&l, &NoImages, &mut c, 1, 1, Some(&mut hook));
    assert_eq!(
        seen,
        vec![
            (Rect::new(1, 1, 10, 10), 0x111111),
            (Rect::new(3, 3, 4, 4), 0x222222)
        ]
    );
    assert_eq!(px[(W + 1) as usize], 0); // taken: not drawn
    assert_eq!(px[(3 * W + 3) as usize], 0x222222); // refused: drawn by the soft renderer
    assert_eq!(px[(7 * W + 7) as usize], 0); // outside the clip
}

#[test]
fn blend_hook_gets_translucent_fills_and_can_take_or_refuse_them() {
    let mut l = CommandList::new();
    l.fill_blend(dr(2, 3, 10, 4), 0x00ff_0000, 128).unwrap();
    let mut seen = Vec::new();
    let mut take = |r: Rect, c: u32, a: u32| {
        seen.push((r, c, a));
        true
    };
    let mut px = background();
    render_at_hooks(&l, &NoImages, &mut Canvas::new(&mut px, W, H, W), 0, 0, None, Some(&mut take));
    assert_eq!(px, background(), "a hook that takes the fill leaves the canvas alone");
    assert_eq!(seen, vec![(Rect::new(2, 3, 10, 4), 0x00ff_0000, 128)]);
    let mut refuse = |_: Rect, _: u32, _: u32| false;
    let mut px = background();
    render_at_hooks(&l, &NoImages, &mut Canvas::new(&mut px, W, H, W), 0, 0, None, Some(&mut refuse));
    let mut plain = background();
    render(&l, &NoImages, &mut Canvas::new(&mut plain, W, H, W));
    assert_eq!(px, plain, "a hook that refuses it leaves the canvas to draw it");
}

#[test]
fn image_commands_survive_the_wire() {
    let mut l = CommandList::new();
    l.blit(ImageId(3), -4, 9).unwrap();
    l.blit_scaled(ImageId(4), dr(1, 2, 30, 40), 6, 128).unwrap();
    let back = metallium_draw::wire::decode(&metallium_draw::wire::encode(&l).unwrap(), 100, 1000).unwrap();
    assert_eq!(back.commands(), l.commands());
}
