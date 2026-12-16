//! Time `apply` on a card-sized pane over a photo-like picture, and write the result (so a change can be compared with the one before it):
//! `cargo run --release --example phone_bench -- out.raw [reference.raw]`
use metallium_glass::{apply, Glass, Scratch};
use std::time::Instant;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let (w, h) = (1080usize, 1400usize);
    let mut seed = 12345u32;
    let base: Vec<u32> = (0..w * h)
        .map(|i| {
            let (x, y) = ((i % w) as u32, (i / w) as u32);
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            let n = (seed >> 24) & 15;
            let r = (x * 255 / w as u32 + n).min(255);
            let g = (y * 255 / h as u32 + (x / 7 % 40)).min(255);
            let b = (((x + y) / 3) % 256 + n).min(255);
            r << 16 | g << 8 | b
        })
        .collect();
    let g = Glass { radius: 97, blur: 24, tint: 0xFFFFFF, tint_alpha: 30, refract: 20, edge: 24, dispersion: 70, specular: 150, clarity: 220 };
    let mut s = Scratch::new();
    let mut px = base.clone();
    let t = Instant::now();
    for _ in 0..20 {
        px.copy_from_slice(&base);
    }
    println!("(copying the picture back each run costs {} us)", t.elapsed().as_micros() / 20);
    let mut worst = 0u128;
    let mut total = 0u128;
    let runs = 20;
    for _ in 0..runs {
        px.copy_from_slice(&base);
        let t = Instant::now();
        apply(&mut px, w, w, h, 270, 600, 540, 390, &g, &mut s);
        let ns = t.elapsed().as_nanos();
        worst = worst.max(ns);
        total += ns;
    }
    println!("540 x 390 pane: {} us on average, {} us at worst ({} ns a pixel)", total / runs / 1000, worst / 1000, total / runs / (540 * 390));
    let bytes: Vec<u8> = px.iter().flat_map(|p| p.to_le_bytes()).collect();
    if std::env::var("BREAKDOWN").is_ok() {
        for (name, v) in [
            ("no dispersion", Glass { dispersion: 0, ..g }),
            ("no clarity", Glass { clarity: 0, ..g }),
            ("no refraction", Glass { refract: 0, ..g }),
            ("no specular", Glass { specular: 0, ..g }),
            ("rim effects all off", Glass { refract: 0, specular: 0, clarity: 0, dispersion: 0, ..g }),
            ("blur 0 too", Glass { refract: 0, specular: 0, clarity: 0, dispersion: 0, blur: 0, ..g }),
        ] {
            let t = Instant::now();
            for _ in 0..runs {
                px.copy_from_slice(&base);
                apply(&mut px, w, w, h, 270, 600, 540, 390, &v, &mut s);
            }
            println!("{name:22} {:>6} us", t.elapsed().as_micros() / runs);
        }
    }
    if let Some(out) = args.get(1) {
        std::fs::write(out, &bytes).unwrap();
    }
    if let Some(r) = args.get(2) {
        let reference = std::fs::read(r).unwrap();
        let mut max = 0i32;
        let mut differing = 0usize;
        for (a, b) in bytes.chunks(4).zip(reference.chunks(4)) {
            let d = (0..3).map(|k| (a[k] as i32 - b[k] as i32).abs()).max().unwrap();
            if d > 0 {
                differing += 1;
            }
            max = max.max(d);
        }
        println!("against the reference: {differing} pixels differ, by at most {max}");
    }
}
