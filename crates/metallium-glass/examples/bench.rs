//! Times one 600 x 300 pane with parts of the effect switched off: `cargo run --release --example bench`. (This machine's numbers, not the phone's.)
use metallium_glass::{apply, Glass, Scratch};

fn main() {
    let (w, h) = (720usize, 960usize);
    let mut px: Vec<u32> = (0..w * h).map(|i| (i as u32).wrapping_mul(2654435761) >> 8).collect();
    let none = Glass { radius: 48, blur: 0, tint: 0, tint_alpha: 0, refract: 0, edge: 0, dispersion: 0, specular: 0, clarity: 0 };
    let cases: [(&str, Glass); 7] = [
        ("shape only (sdf, antialiasing)", none),
        ("+ tint", Glass { tint_alpha: 40, ..none }),
        ("+ blur 14", Glass { blur: 14, ..none }),
        ("+ blur 40", Glass { blur: 40, ..none }),
        ("+ refraction (rim only)", Glass { refract: 22, edge: 26, clarity: 220, ..none }),
        ("+ specular", Glass { specular: 150, edge: 26, ..none }),
        ("all (defaults)", Glass::default()),
    ];
    let mut s = Scratch::new();
    for (name, g) in cases {
        apply(&mut px, w, w, h, 60, 150, 600, 300, &g, &mut s); // grow the buffers
        let n = 20;
        let t = std::time::Instant::now();
        for _ in 0..n {
            apply(&mut px, w, w, h, 60, 150, 600, 300, &g, &mut s);
        }
        println!("{name:34} {:>7.2} ms", t.elapsed().as_secs_f64() * 1000.0 / n as f64);
    }
}
