use super::*;
use alloc::vec;
use metallium_draw::{FaceId, ImageId, ImageRef, NoImages, Rect as DRect};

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
