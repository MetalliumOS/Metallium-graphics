//! Renders a few glass panes over a busy backdrop and writes a PNG: `cargo run --release --example gallery -- out.png [variant]`.
//! The variants change the parameters so the effect of each can be seen: 0 all on, 1 no refraction, 2 no blur, 3 negative refraction.
use metallium_glass::{apply, Glass, Scratch};

const W: usize = 720;
const H: usize = 960;

fn mixc(a: u32, b: u32, t: u32) -> u32 {
    let m = |s: u32| ((a >> s & 255) * (255 - t) + (b >> s & 255) * t) / 255;
    m(16) << 16 | m(8) << 8 | m(0)
}

fn backdrop() -> Vec<u32> {
    let mut px = vec![0u32; W * H];
    for y in 0..H {
        for x in 0..W {
            let t = (x + y) * 255 / (W + H);
            px[y * W + x] = mixc(0x1B1464, 0xF2709C, t as u32);
        }
    }
    let disc = |px: &mut Vec<u32>, cx: i32, cy: i32, r: i32, c: u32| {
        for y in (cy - r).max(0)..(cy + r).min(H as i32) {
            for x in (cx - r).max(0)..(cx + r).min(W as i32) {
                if (x - cx) * (x - cx) + (y - cy) * (y - cy) < r * r {
                    px[y as usize * W + x as usize] = c;
                }
            }
        }
    };
    disc(&mut px, 150, 200, 110, 0xFFC857);
    disc(&mut px, 560, 330, 150, 0x2EC4B6);
    disc(&mut px, 300, 640, 130, 0xFF5D5D);
    disc(&mut px, 620, 800, 90, 0xFFFFFF);
    // text-like bars and a grid of fine lines: straight edges show the bending best
    for row in 0..14 {
        let y = 40 + row * 62;
        let len = 200 + (row * 53 % 300);
        for yy in y..y + 12 {
            for x in 40..40 + len as usize {
                if yy < H as i32 {
                    px[yy as usize * W + x] = 0xFFFFFF;
                }
            }
        }
    }
    for x in (0..W).step_by(24) {
        for y in 0..H {
            px[y * W + x] = 0x101040;
        }
    }
    px
}

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let out = args.get(1).map(String::as_str).unwrap_or("glass.png");
    let variant: u32 = args.get(2).and_then(|s| s.parse().ok()).unwrap_or(0);
    let mut g = Glass::default();
    match variant {
        1 => g.refract = 0,
        2 => g.blur = 0,
        3 => g.refract = -g.refract,
        _ => {}
    }
    let mut px = backdrop();
    let mut s = Scratch::new();
    let t0 = std::time::Instant::now();
    // a card, a pill, a round button, a bottom bar
    apply(&mut px, W, W, H, 60, 150, 600, 300, &Glass { radius: 48, ..g }, &mut s);
    apply(&mut px, W, W, H, 110, 520, 360, 96, &Glass { radius: 48, ..g }, &mut s);
    apply(&mut px, W, W, H, 520, 500, 120, 120, &Glass { radius: 60, ..g }, &mut s);
    apply(&mut px, W, W, H, 40, 800, 640, 120, &Glass { radius: 60, ..g }, &mut s);
    eprintln!("4 panes in {:?}", t0.elapsed());
    write_png(out, &px, W, H);
}

fn crc32(data: &[u8], mut c: u32) -> u32 {
    c = !c;
    for &b in data {
        c ^= b as u32;
        for _ in 0..8 {
            c = if c & 1 != 0 { 0xEDB88320 ^ (c >> 1) } else { c >> 1 };
        }
    }
    !c
}

fn chunk(out: &mut Vec<u8>, kind: &[u8; 4], data: &[u8]) {
    out.extend_from_slice(&(data.len() as u32).to_be_bytes());
    out.extend_from_slice(kind);
    out.extend_from_slice(data);
    let c = crc32(data, crc32(kind, 0));
    out.extend_from_slice(&c.to_be_bytes());
}

fn write_png(path: &str, px: &[u32], w: usize, h: usize) {
    let mut raw = Vec::with_capacity((w * 3 + 1) * h);
    for y in 0..h {
        raw.push(0);
        for x in 0..w {
            let p = px[y * w + x];
            raw.extend_from_slice(&[(p >> 16) as u8, (p >> 8) as u8, p as u8]);
        }
    }
    // zlib with stored blocks
    let mut z = vec![0x78, 0x01];
    let mut i = 0;
    while i < raw.len() {
        let n = (raw.len() - i).min(65535);
        z.push((i + n == raw.len()) as u8);
        z.extend_from_slice(&(n as u16).to_le_bytes());
        z.extend_from_slice(&(!(n as u16)).to_le_bytes());
        z.extend_from_slice(&raw[i..i + n]);
        i += n;
    }
    let (mut a, mut b) = (1u32, 0u32);
    for &v in &raw {
        a = (a + v as u32) % 65521;
        b = (b + a) % 65521;
    }
    z.extend_from_slice(&((b << 16) | a).to_be_bytes());
    let mut f = vec![0x89, b'P', b'N', b'G', 13, 10, 26, 10];
    let mut ihdr = Vec::new();
    ihdr.extend_from_slice(&(w as u32).to_be_bytes());
    ihdr.extend_from_slice(&(h as u32).to_be_bytes());
    ihdr.extend_from_slice(&[8, 2, 0, 0, 0]);
    chunk(&mut f, b"IHDR", &ihdr);
    chunk(&mut f, b"IDAT", &z);
    chunk(&mut f, b"IEND", &[]);
    std::fs::write(path, f).unwrap();
}
