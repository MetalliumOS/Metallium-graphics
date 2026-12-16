use super::*;
use std::vec;

const W: usize = 120;
const H: usize = 90;

fn flat(c: u32) -> Vec<u32> {
    vec![c; W * H]
}

/// A picture with structure: vertical stripes of two colours and a diagonal ramp, so blur and displacement have something to change.
fn busy() -> Vec<u32> {
    (0..W * H)
        .map(|i| {
            let (x, y) = (i % W, i / W);
            let stripe = if (x / 6) % 2 == 0 { 0xE04030 } else { 0x2050D0 };
            mix(stripe, 0x30C070, ((x + y) * 255 / (W + H)) as u32 / 2)
        })
        .collect()
}

fn plain(radius: i32) -> Glass {
    Glass { radius, blur: 0, tint: 0, tint_alpha: 0, refract: 0, edge: 0, dispersion: 0, specular: 0, clarity: 0 }
}

fn run(px: &mut [u32], x: i32, y: i32, w: i32, h: i32, g: &Glass) {
    apply(px, W, W, H, x, y, w, h, g, &mut Scratch::new());
}

#[test]
fn nothing_changes_outside_the_shape() {
    let before = busy();
    let mut px = before.clone();
    run(&mut px, 30, 20, 60, 40, &Glass { radius: 12, ..Glass::default() });
    for yy in 0..H {
        for xx in 0..W {
            let inside = (30..90).contains(&xx) && (20..60).contains(&yy);
            if !inside {
                assert_eq!(px[yy * W + xx], before[yy * W + xx], "pixel {xx},{yy} outside the rectangle changed");
            }
        }
    }
    // a corner of the rectangle is cut away by the radius: the very corner pixel stays as it was
    assert_eq!(px[20 * W + 30], before[20 * W + 30]);
    assert_eq!(px[59 * W + 89], before[59 * W + 89]);
    // and the middle did change
    assert_ne!(px[40 * W + 60], before[40 * W + 60]);
}

#[test]
fn plain_glass_over_a_flat_picture_is_that_picture_with_the_tint() {
    let mut px = flat(0x204060);
    run(&mut px, 20, 20, 80, 50, &Glass { tint: 0xFFFFFF, tint_alpha: 100, ..plain(10) });
    assert_eq!(px[45 * W + 60], mix(0x204060, 0xFFFFFF, 100));
    // blur and displacement of a flat picture change nothing but the tint
    let mut a = flat(0x204060);
    run(&mut a, 20, 20, 80, 50, &Glass { blur: 20, refract: 12, edge: 16, dispersion: 100, tint: 0xFFFFFF, tint_alpha: 100, ..plain(10) });
    assert_eq!(a[45 * W + 60], mix(0x204060, 0xFFFFFF, 100));
    assert_eq!(a[30 * W + 25], mix(0x204060, 0xFFFFFF, 100)); // inside the rim band too
}

#[test]
fn blur_softens_an_edge_and_keeps_the_average() {
    // left half black, right half white
    let mut px: Vec<u32> = (0..W * H).map(|i| if i % W < W / 2 { 0 } else { 0xFFFFFF }).collect();
    let before = px.clone();
    run(&mut px, 10, 10, 100, 70, &Glass { blur: 8, ..plain(0) });
    let at = |p: &Vec<u32>, x: usize| (p[40 * W + x] & 255) as i32;
    assert_eq!(at(&before, W / 2 - 1), 0);
    // across the old edge the values now ramp
    let mid = at(&px, W / 2 - 1);
    assert!(mid > 20 && mid < 235, "the edge was not softened: {mid}");
    let (l, r) = (at(&px, W / 2 - 12), at(&px, W / 2 + 11));
    assert!(l < mid && mid < r, "not monotonic: {l} {mid} {r}");
    // symmetric about the edge: the two sides' values add up to white
    assert!((at(&px, W / 2 - 3) + at(&px, W / 2 + 2) - 255).abs() <= 2);
}

#[test]
fn blur_of_zero_is_a_copy() {
    let before = busy();
    let mut px = before.clone();
    run(&mut px, 10, 10, 100, 70, &plain(8));
    assert_eq!(px[40 * W + 60], before[40 * W + 60]);
}

#[test]
fn refraction_changes_the_rim_and_not_the_inside() {
    let before = busy();
    let mut sharp = before.clone();
    let mut bent = before.clone();
    let base = Glass { blur: 0, ..plain(10) };
    run(&mut sharp, 20, 15, 80, 60, &base);
    run(&mut bent, 20, 15, 80, 60, &Glass { refract: 10, edge: 14, ..base });
    // inside the band the pictures differ somewhere on the rim ...
    let mut rim_changed = 0;
    for xx in 20..100 {
        if sharp[16 * W + xx] != bent[16 * W + xx] {
            rim_changed += 1;
        }
    }
    assert!(rim_changed > 20, "the top rim did not change ({rim_changed} pixels)");
    // ... and deeper than the band they are the same
    for yy in 32..58 {
        for xx in 36..84 {
            assert_eq!(sharp[yy * W + xx], bent[yy * W + xx], "pixel {xx},{yy} is deeper than the band and changed");
        }
    }
}

#[test]
fn positive_and_negative_refraction_differ() {
    let mut a = busy();
    let mut b = busy();
    let base = Glass { blur: 0, ..plain(10) };
    run(&mut a, 20, 15, 80, 60, &Glass { refract: 10, edge: 14, ..base });
    run(&mut b, 20, 15, 80, 60, &Glass { refract: -10, edge: 14, ..base });
    assert_ne!(a, b);
}

#[test]
fn dispersion_splits_the_channels() {
    let g = Glass { refract: 12, edge: 16, ..plain(10) };
    let mut no = busy();
    let mut yes = busy();
    run(&mut no, 20, 15, 80, 60, &g);
    run(&mut yes, 20, 15, 80, 60, &Glass { dispersion: 200, ..g });
    // without dispersion the channels of a grey backdrop would stay equal; with it they come apart on a coloured one: just check the pictures differ
    assert_ne!(no, yes);
    // and on a grey ramp, dispersion makes red and blue differ at the rim
    let mut ramp: Vec<u32> = (0..W * H).map(|i| { let v = (i % W * 2) as i32; pack(v, v, v) }).collect();
    run(&mut ramp, 20, 15, 80, 60, &Glass { dispersion: 200, ..g });
    let p = ramp[40 * W + 21];
    assert_ne!((p >> 16) & 255, p & 255, "red and blue are equal at the rim: {p:06x}");
}

#[test]
fn specular_brightens_the_lit_rim_more() {
    let mut px = flat(0x303030);
    run(&mut px, 20, 15, 80, 60, &Glass { specular: 255, edge: 12, ..plain(12) });
    let lum = |x: usize, y: usize| (px[y * W + x] & 255) as i32;
    let top_left = lum(45, 15 + 1); // top rim, facing the light
    let bottom = lum(45, 15 + 58); // bottom rim, facing away
    let centre = lum(60, 45);
    assert!(top_left > centre + 40, "no highlight at the top: {top_left} vs {centre}");
    assert!(bottom > centre && bottom < top_left, "the far rim should be fainter: {bottom}");
    assert_eq!(centre, 0x30);
}

#[test]
fn the_edge_is_antialiased() {
    // a circle: the number of distinct coverage values on its rim is more than two
    let before = flat(0);
    let mut px = before.clone();
    run(&mut px, 30, 15, 60, 60, &Glass { tint: 0xFFFFFF, tint_alpha: 255, ..plain(30) });
    let mut levels = std::collections::BTreeSet::new();
    for v in &px {
        levels.insert(v & 255);
    }
    assert!(levels.len() > 6, "a hard-edged circle: {} levels", levels.len());
    assert_eq!(px[45 * W + 60], 0xFFFFFF);
    assert_eq!(px[15 * W + 30], 0);
}

#[test]
fn a_rectangle_off_the_buffer_is_clipped_and_harmless() {
    for (x, y, w, h) in [(-50, -40, 100, 80), (90, 60, 100, 100), (-500, -500, 10, 10), (500, 500, 10, 10), (0, 0, 0, 5), (5, 5, -3, 4), (-20, 10, 200, 20)] {
        let mut px = busy();
        run(&mut px, x, y, w, h, &Glass::default());
    }
    // a buffer shorter than it claims does nothing
    let mut small = vec![0u32; 10];
    apply(&mut small, W, W, H, 0, 0, 50, 50, &Glass::default(), &mut Scratch::new());
    assert!(small.iter().all(|&p| p == 0));
}

#[test]
fn absurd_numbers_are_brought_inside_limits() {
    let mut px = busy();
    run(&mut px, 10, 10, 100, 70, &Glass { radius: i32::MAX, blur: i32::MAX, tint: u32::MAX, tint_alpha: u32::MAX, refract: i32::MIN, edge: i32::MAX, dispersion: u32::MAX, specular: u32::MAX, clarity: u32::MAX });
    run(&mut px, i32::MIN, i32::MIN, i32::MAX, i32::MAX, &Glass::default());
    run(&mut px, i32::MAX, i32::MAX, i32::MAX, i32::MAX, &Glass::default());
}

#[test]
fn random_panes_never_panic_and_never_touch_outside_their_rectangle() {
    let mut seed = 0x1234_5678_9abc_def0u64;
    let mut next = move || {
        seed ^= seed << 13;
        seed ^= seed >> 7;
        seed ^= seed << 17;
        seed
    };
    let mut scratch = Scratch::new();
    for _ in 0..400 {
        let (x, y) = ((next() % 160) as i32 - 20, (next() % 130) as i32 - 20);
        let (w, h) = ((next() % 100) as i32 + 1, (next() % 80) as i32 + 1);
        let g = Glass {
            radius: (next() % 50) as i32,
            blur: (next() % 20) as i32,
            tint: next() as u32 & 0xFFFFFF,
            tint_alpha: (next() % 256) as u32,
            refract: (next() % 41) as i32 - 20,
            edge: (next() % 30) as i32,
            dispersion: (next() % 256) as u32,
            specular: (next() % 256) as u32,
            clarity: (next() % 256) as u32,
        };
        let before = busy();
        let mut px = before.clone();
        apply(&mut px, W, W, H, x, y, w, h, &g, &mut scratch);
        for yy in 0..H as i32 {
            for xx in 0..W as i32 {
                if !(x..x + w).contains(&xx) || !(y..y + h).contains(&yy) {
                    assert_eq!(px[yy as usize * W + xx as usize], before[yy as usize * W + xx as usize], "{x},{y} {w}x{h}: pixel {xx},{yy} outside changed ({g:?})");
                }
            }
        }
    }
}

#[test]
fn the_same_input_gives_the_same_picture() {
    let g = Glass::default();
    let (mut a, mut b) = (busy(), busy());
    run(&mut a, 15, 12, 90, 60, &g);
    run(&mut b, 15, 12, 90, 60, &g);
    assert_eq!(a, b);
}

#[test]
fn a_stride_wider_than_the_width_is_respected() {
    // 4 spare words at the end of each row must not be read or written
    let stride = W + 4;
    let mut px: Vec<u32> = (0..stride * H).map(|i| if i % stride >= W { 0xDEADBE } else { 0x808080 }).collect();
    apply(&mut px, stride, W, H, 10, 10, 100, 60, &Glass::default(), &mut Scratch::new());
    for yy in 0..H {
        for xx in W..stride {
            assert_eq!(px[yy * stride + xx], 0xDEADBE);
        }
    }
}

#[test]
fn clarity_shows_the_sharp_picture_at_the_rim_and_not_inside() {
    let before = busy();
    let base = Glass { blur: 10, edge: 14, refract: 0, ..plain(10) };
    let (mut frosted, mut clear) = (before.clone(), before.clone());
    run(&mut frosted, 20, 15, 80, 60, &Glass { clarity: 0, ..base });
    run(&mut clear, 20, 15, 80, 60, &Glass { clarity: 255, ..base });
    // at the rim the clear one is the original picture (sharp stripes), the frosted one is not
    let rim = 16 * W + 60;
    let dist = |a: u32, b: u32| (0..3).map(|k| ((a >> (8 * k) & 255) as i32 - (b >> (8 * k) & 255) as i32).abs()).sum::<i32>();
    assert!(dist(clear[rim], before[rim]) * 3 < dist(frosted[rim], before[rim]), "clear {} frosted {}", dist(clear[rim], before[rim]), dist(frosted[rim], before[rim]));
    // deeper than the band both are the same
    assert_eq!(frosted[45 * W + 60], clear[45 * W + 60]);
}

#[test]
fn isqrt_is_the_floor_of_the_square_root() {
    for n in (0u64..200_000).chain([u32::MAX as u64 - 1, u32::MAX as u64, 1 << 32, (1 << 32) + 1, 1 << 40, (1 << 40) - 1, 123_456_789_012]) {
        let r = isqrt(n);
        assert!(r * r <= n && (r + 1) * (r + 1) > n, "{n}: {r}");
    }
}
