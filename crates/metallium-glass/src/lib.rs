//! Liquid glass: what a translucent, curved pane does to what is behind it.
//!
//! [`apply`] takes a pixel buffer that already holds the picture *behind* the pane, and a rounded rectangle, and rewrites the pixels of the
//! rectangle as seen through glass:
//!
//! 1. **Backdrop blur**: the picture behind, blurred (three box passes, close to a Gaussian of `blur` pixels).
//! 2. **Refraction**: in a band `edge` pixels wide along the rim the picture is taken from a displaced place, along the shape's normal, by up to
//!    `refract` pixels (strongest at the very rim, easing to nothing inside), so straight lines bend where they meet the edge. `dispersion`
//!    spreads the red, green and blue channels over slightly different displacements (a colour fringe).
//! 3. **Tint**: a colour laid over the result.
//! 4. **Specular edge**: a bright line at the rim, strongest where the rim faces the light (up and to the left) with a fainter one on the far side.
//!
//! The shape's edge is anti-aliased from a signed distance field, so pixels outside the shape are never changed except by that half-pixel of
//! coverage. Everything is integer arithmetic (no floating point, no `std`), and every argument is brought inside limits first: a rectangle off the
//! buffer, absurd radii or a buffer shorter than it claims change nothing and never panic.
//!
//! Which picture is "behind" is the caller's business: a compositor draws everything below the pane first, then calls this. A program cannot see
//! other windows, so this runs in the compositor, on regions a program has marked as glass.
#![no_std]
extern crate alloc;
#[cfg(test)]
extern crate std;

use alloc::vec::Vec;

/// The most pixels of blur (the sigma of the Gaussian it approximates) and the widest rim band or displacement.
pub const MAX_BLUR: i32 = 64;
pub const MAX_EDGE: i32 = 64;
pub const MAX_REFRACT: i32 = 64;

/// Sub-pixel units: positions inside the shape are kept in 1/16 pixel.
const SUB: i32 = 16;

/// How a pane looks. All fields are clamped by [`apply`]; the defaults are a soft, bright pane.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub struct Glass {
    /// Corner radius in pixels (at most half of the shorter side).
    pub radius: i32,
    /// Blur of the backdrop in pixels (0 = sharp).
    pub blur: i32,
    /// Tint colour `0xRRGGBB` and how much of it covers the result (0..=255).
    pub tint: u32,
    pub tint_alpha: u32,
    /// Displacement at the rim in pixels: positive takes the picture from further in (the rim looks bulged), negative from outside it.
    pub refract: i32,
    /// Width of the refractive band along the rim in pixels.
    pub edge: i32,
    /// How far apart the three colour channels are pulled, 0..=255 (255: the red and blue displacements differ by the whole displacement).
    pub dispersion: u32,
    /// Strength of the bright rim line, 0..=255.
    pub specular: u32,
    /// How much of the unblurred picture shows at the very rim, 0..=255 (fading to the blurred one over the band): a sharp, bent rim around a frosted
    /// middle is what makes the pane look like a thick piece of glass.
    pub clarity: u32,
}

impl Default for Glass {
    fn default() -> Self {
        Glass { radius: 24, blur: 14, tint: 0xFFFFFF, tint_alpha: 30, refract: 22, edge: 26, dispersion: 40, specular: 150, clarity: 220 }
    }
}

/// Buffers `apply` works in, kept between calls so a frame allocates nothing once they have grown to the largest pane.
#[derive(Default)]
pub struct Scratch {
    src: Vec<u32>,
    tmp: Vec<u32>,
    sums: Vec<i32>,
    tinted: Vec<u32>,
}

impl Scratch {
    pub fn new() -> Self {
        Self::default()
    }
}

#[inline]
fn ch(p: u32) -> (i32, i32, i32) {
    (((p >> 16) & 255) as i32, ((p >> 8) & 255) as i32, (p & 255) as i32)
}

#[inline]
fn pack(r: i32, g: i32, b: i32) -> u32 {
    ((r.clamp(0, 255) as u32) << 16) | ((g.clamp(0, 255) as u32) << 8) | b.clamp(0, 255) as u32
}

/// `a` mixed with `b`, `t` of 255 being all `b` (the division by 255 is a multiply and shifts, exact for these ranges).
#[inline]
fn mix(a: u32, b: u32, t: u32) -> u32 {
    let t = t.min(255);
    let u = 255 - t;
    let one = |sh: u32| -> u32 {
        let v = ((a >> sh) & 255) * u + ((b >> sh) & 255) * t + 128;
        (v + (v >> 8)) >> 8
    };
    (one(16) << 16) | (one(8) << 8) | one(0)
}

/// Integer square root.
fn isqrt(n: u64) -> u64 {
    if n < 2 {
        return n;
    }
    // Newton from a first guess that is never below the root (a power of two just above it): a few steps, and 32-bit divisions when the number allows (they are much cheaper on a phone)
    let bits = 64 - n.leading_zeros();
    let mut x = 1u64 << ((bits + 1) / 2);
    if n <= u32::MAX as u64 {
        let (n32, mut x32) = (n as u32, x as u32);
        loop {
            let y = (x32 + n32 / x32) / 2;
            if y >= x32 {
                return x32 as u64;
            }
            x32 = y;
        }
    }
    loop {
        let y = (x + n / x) / 2;
        if y >= x {
            return x;
        }
        x = y;
    }
}

/// One horizontal box-blur pass of radius `rho` over a `w` x `h` picture, edges clamped.
fn box_h(src: &[u32], dst: &mut [u32], w: usize, h: usize, rho: usize) {
    let n = (2 * rho + 1) as i32;
    for y in 0..h {
        let row = &src[y * w..(y + 1) * w];
        let out = &mut dst[y * w..(y + 1) * w];
        let (mut sr, mut sg, mut sb) = (0, 0, 0);
        for k in 0..=2 * rho {
            let (r, g, b) = ch(row[k.saturating_sub(rho).min(w - 1)]);
            sr += r;
            sg += g;
            sb += b;
        }
        for x in 0..w {
            out[x] = pack((sr + n / 2) / n, (sg + n / 2) / n, (sb + n / 2) / n);
            let add = ch(row[(x + rho + 1).min(w - 1)]);
            let sub = ch(row[x.saturating_sub(rho)]);
            sr += add.0 - sub.0;
            sg += add.1 - sub.1;
            sb += add.2 - sub.2;
        }
    }
}

/// One vertical box-blur pass (a running sum per column, so the picture is read row by row).
fn box_v(src: &[u32], dst: &mut [u32], sums: &mut Vec<i32>, w: usize, h: usize, rho: usize) {
    let n = (2 * rho + 1) as i32;
    sums.clear();
    sums.resize(3 * w, 0);
    for k in 0..=2 * rho {
        let y = k.saturating_sub(rho).min(h - 1);
        for x in 0..w {
            let (r, g, b) = ch(src[y * w + x]);
            sums[3 * x] += r;
            sums[3 * x + 1] += g;
            sums[3 * x + 2] += b;
        }
    }
    for y in 0..h {
        for x in 0..w {
            dst[y * w + x] = pack((sums[3 * x] + n / 2) / n, (sums[3 * x + 1] + n / 2) / n, (sums[3 * x + 2] + n / 2) / n);
        }
        let (ya, ys) = ((y + rho + 1).min(h - 1), y.saturating_sub(rho));
        for x in 0..w {
            let (a, s) = (ch(src[ya * w + x]), ch(src[ys * w + x]));
            sums[3 * x] += a.0 - s.0;
            sums[3 * x + 1] += a.1 - s.1;
            sums[3 * x + 2] += a.2 - s.2;
        }
    }
}

/// Bilinear sample of a picture at a position in 1/16 pixel (pixel centres at 8), edges clamped; one channel (0 red, 1 green, 2 blue).
#[inline]
fn sample(img: &[u32], w: usize, h: usize, x16: i32, y16: i32, c: u32) -> i32 {
    let (fx, fy) = (x16 - 8, y16 - 8); // continuous position of the sample point in pixel-corner units
    let (x0, y0) = (fx >> 4, fy >> 4);
    let (tx, ty) = (fx & (SUB - 1), fy & (SUB - 1));
    let (xa, xb) = (x0.clamp(0, w as i32 - 1) as usize, (x0 + 1).clamp(0, w as i32 - 1) as usize);
    let (ya, yb) = (y0.clamp(0, h as i32 - 1) as usize * w, (y0 + 1).clamp(0, h as i32 - 1) as usize * w);
    let sh = 16 - 8 * c;
    let at = |i: usize| ((img[i] >> sh) & 255) as i32;
    let top = at(ya + xa) * (SUB - tx) + at(ya + xb) * tx;
    let bot = at(yb + xa) * (SUB - tx) + at(yb + xb) * tx;
    (top * (SUB - ty) + bot * ty + SUB * SUB / 2) >> 8
}

/// Bilinear sample of all three channels at once for a pixel in the middle of the pane, exactly as `sample_rgb`: red and blue share one multiply (two 16-bit lanes).
#[inline]
fn bilerp(p00: u32, p10: u32, p01: u32, p11: u32, tx: u32, ty: u32) -> u32 {
    const M: u32 = 0x00FF_00FF;
    let top = (p00 & M) * (16 - tx) + (p10 & M) * tx;
    let bot = (p01 & M) * (16 - tx) + (p11 & M) * tx;
    let rb = ((top * (16 - ty) + bot * ty + 0x0080_0080) >> 8) & M;
    let gt = ((p00 >> 8) & 255) * (16 - tx) + ((p10 >> 8) & 255) * tx;
    let gb = ((p01 >> 8) & 255) * (16 - tx) + ((p11 >> 8) & 255) * tx;
    let g = (gt * (16 - ty) + gb * ty + 128) >> 8;
    rb | (g << 8)
}

/// Bilinear sample of all three channels at once (one set of weights and four reads).
fn sample_rgb(img: &[u32], w: usize, h: usize, x16: i32, y16: i32) -> u32 {
    let (fx, fy) = (x16 - 8, y16 - 8);
    let (x0, y0) = (fx >> 4, fy >> 4);
    let (tx, ty) = (fx & (SUB - 1), fy & (SUB - 1));
    let (xa, xb) = (x0.clamp(0, w as i32 - 1) as usize, (x0 + 1).clamp(0, w as i32 - 1) as usize);
    let (ya, yb) = (y0.clamp(0, h as i32 - 1) as usize, (y0 + 1).clamp(0, h as i32 - 1) as usize);
    let (p00, p10, p01, p11) = (img[ya * w + xa], img[ya * w + xb], img[yb * w + xa], img[yb * w + xb]);
    let (w00, w10, w01, w11) = ((SUB - tx) * (SUB - ty), tx * (SUB - ty), (SUB - tx) * ty, tx * ty);
    let one = |sh: u32| -> u32 { ((((p00 >> sh) & 255) as i32 * w00 + ((p10 >> sh) & 255) as i32 * w10 + ((p01 >> sh) & 255) as i32 * w01 + ((p11 >> sh) & 255) as i32 * w11 + SUB * SUB / 2) / (SUB * SUB)) as u32 };
    (one(16) << 16) | (one(8) << 8) | one(0)
}

/// Rewrite the rectangle `(x, y, w, h)` of `px` (`stride` words per row, `width` x `height` pixels of it used) as seen through the glass `g`.
/// `px` holds the picture behind the pane; pixels outside the shape stay as they were.
#[allow(clippy::too_many_arguments)]
pub fn apply(px: &mut [u32], stride: usize, width: usize, height: usize, x: i32, y: i32, w: i32, h: i32, g: &Glass, s: &mut Scratch) {
    if width == 0 || height == 0 || stride < width || w <= 0 || h <= 0 || px.len() < (height - 1) * stride + width {
        return;
    }
    let (blur, edge, refract) = (g.blur.clamp(0, MAX_BLUR), g.edge.clamp(0, MAX_EDGE), g.refract.clamp(-MAX_REFRACT, MAX_REFRACT));
    let (w, h) = (w.min(1 << 14), h.min(1 << 14));
    let radius = g.radius.clamp(0, w.min(h) / 2);
    // the part of the rectangle that is on the buffer
    let (vx0, vy0) = (x.max(0), y.max(0));
    let (vx1, vy1) = ((x as i64 + w as i64).min(width as i64) as i32, (y as i64 + h as i64).min(height as i64) as i32);
    if vx0 >= vx1 || vy0 >= vy1 {
        return;
    }
    // what is read: the visible part, a margin for the blur's reach (3 box passes) and for the displacement
    let pad = 3 * blur + refract.abs() + 2;
    let (rx0, ry0) = ((vx0 - pad).max(0), (vy0 - pad).max(0));
    let (rx1, ry1) = ((vx1 + pad).min(width as i32), (vy1 + pad).min(height as i32));
    let (rw, rh) = ((rx1 - rx0) as usize, (ry1 - ry0) as usize);
    s.src.clear();
    for yy in ry0..ry1 {
        let o = yy as usize * stride;
        s.src.extend_from_slice(&px[o + rx0 as usize..o + rx1 as usize]);
    }
    // the blurred backdrop. A wide blur is done on a smaller copy (every `f` pixels averaged into one) and read back bilinearly: the blur hides what
    // the averaging loses, and it is `f` squared times fewer pixels to blur.
    let f: usize = if blur >= 24 { 4 } else if blur >= 8 { 2 } else { 1 };
    let (lw, lh) = ((rw + f - 1) / f, (rh + f - 1) / f);
    let mut blurred = alloc::vec::Vec::new();
    core::mem::swap(&mut blurred, &mut s.tmp);
    blurred.clear();
    if f == 1 {
        blurred.extend_from_slice(&s.src);
    } else {
        for ly in 0..lh {
            for lx in 0..lw {
                let (mut r, mut g2, mut b2, mut n) = (0u32, 0u32, 0u32, 0u32);
                for yy in ly * f..((ly + 1) * f).min(rh) {
                    for xx in lx * f..((lx + 1) * f).min(rw) {
                        let p = s.src[yy * rw + xx];
                        r += (p >> 16) & 255;
                        g2 += (p >> 8) & 255;
                        b2 += p & 255;
                        n += 1;
                    }
                }
                blurred.push(((r / n) << 16) | ((g2 / n) << 8) | (b2 / n));
            }
        }
    }
    if blur > 0 {
        let rho = (blur as usize + f / 2) / f;
        let mut other = alloc::vec::Vec::with_capacity(lw * lh);
        other.resize(lw * lh, 0u32);
        for _ in 0..3 {
            box_h(&blurred, &mut other, lw, lh, rho.max(1));
            box_v(&other, &mut blurred, &mut s.sums, lw, lh, rho.max(1));
        }
    }
    // the middle of the pane is the blurred picture with the tint over it, and the tint can be laid on the small copy: a bilinear sample of tinted pixels is the tinted sample
    let mut tinted = core::mem::take(&mut s.tinted);
    tinted.clear();
    if g.tint_alpha > 0 {
        tinted.extend(blurred.iter().map(|&p| mix(p, g.tint, g.tint_alpha)));
    } else {
        tinted.extend_from_slice(&blurred);
    }
    let fshift = f.trailing_zeros();
    // the shape, in 1/16 pixel, centred on the rectangle
    let (hw, hh) = (w * SUB / 2, h * SUB / 2);
    let (cx, cy) = (x * SUB + hw, y * SUB + hh);
    let r16 = radius * SUB;
    let edge16 = edge * SUB;
    let refract16 = refract * SUB;
    let disp = g.dispersion.min(255) as i32;
    let spec_w = (edge16 / 3).max(2 * SUB); // the bright line's width
    // (reciprocals, so that the band's position is a multiply and not a division for every pixel of the rim)
    let inv_edge = if edge16 > 0 { (256 << 16) / edge16 } else { 0 };
    let inv_spec = (256 << 16) / spec_w;
    // where the pixel is plainly the middle of the pane: deeper than the rim band and the bright line. That is the pane shrunk by `band` on every side (its corners are rounder
    // or squarer by the same amount), and a row of it is a span found with one square root
    let band = edge16.max(spec_w) + SUB;
    let (iw, ih, ir) = (hw - band, hh - band, (r16 - band).max(0));
    for yy in vy0..vy1 {
        let row = yy as usize * stride;
        let py16_row = yy * SUB + SUB / 2;
        let (mid0, mid1) = if iw > 0 && ih > 0 && (py16_row - cy).abs() <= ih {
            let ady = (py16_row - cy).abs();
            let straight = ih - ir; // rows up to here have the full width
            let xlim = if ady <= straight {
                iw
            } else {
                let dyc = (ady - straight) as u64;
                iw - ir + isqrt((ir as u64 * ir as u64).saturating_sub(dyc * dyc)) as i32
            };
            let lo = (cx - xlim - SUB / 2 + SUB - 1).div_euclid(SUB);
            let hi = (cx + xlim - SUB / 2).div_euclid(SUB) + 1;
            (lo.max(vx0), hi.min(vx1))
        } else {
            (0, 0)
        };
        let mut xx = vx0 - 1;
        while xx + 1 < vx1 {
            xx += 1;
            if xx == mid0 && mid0 < mid1 {
                // the middle: bilinear samples of the tinted small picture, nothing else
                let by = yy - ry0;
                let sy = ((by * SUB + SUB / 2) >> fshift) - SUB / 2;
                let (y0, ty) = (sy.div_euclid(SUB), sy.rem_euclid(SUB) as u32);
                let (ya, yb) = (y0.clamp(0, lh as i32 - 1) as usize, (y0 + 1).clamp(0, lh as i32 - 1) as usize);
                let (ra, rb) = (&tinted[ya * lw..(ya + 1) * lw], &tinted[yb * lw..(yb + 1) * lw]);
                for x2 in mid0..mid1 {
                    let bx = x2 - rx0;
                    let sx = ((bx * SUB + SUB / 2) >> fshift) - SUB / 2;
                    let (x0, tx) = (sx.div_euclid(SUB), sx.rem_euclid(SUB) as u32);
                    let (xa, xb) = (x0.clamp(0, lw as i32 - 1) as usize, (x0 + 1).clamp(0, lw as i32 - 1) as usize);
                    px[row + x2 as usize] = bilerp(ra[xa], ra[xb], rb[xa], rb[xb], tx, ty);
                }
                xx = mid1 - 1;
                continue;
            }
            let (px16, py16) = (xx * SUB + SUB / 2, py16_row);
            let (dx, dy) = (px16 - cx, py16 - cy);
            let (qx, qy) = (dx.abs() - (hw - r16), dy.abs() - (hh - r16));
            let (d, nx, ny) = if qx > 0 && qy > 0 {
                let len = isqrt((qx as u64) * (qx as u64) + (qy as u64) * (qy as u64)).max(1) as i32;
                (len - r16, dx.signum() * qx * 256 / len, dy.signum() * qy * 256 / len)
            } else if qx > qy {
                (qx - r16, dx.signum() * 256, 0)
            } else {
                (qy - r16, 0, dy.signum() * 256)
            };
            // coverage of the pixel by the shape (an edge half a pixel wide each way)
            let cov = ((SUB / 2 - d) * 255 / SUB).clamp(0, 255) as u32;
            if cov == 0 {
                continue;
            }
            let t = (-d).max(0); // depth inside the rim, 1/16 pixel
            // the displacement along the inward normal, easing to nothing at the band's inner side
            let m = if edge16 > 0 && t < edge16 {
                let u = ((edge16 - t) * inv_edge) >> 16; // 256 at the rim, 0 inside
                refract16 * (u * u >> 8) / 256
            } else {
                0
            };
            let (bx, by) = (xx - rx0, yy - ry0);
            // the band along the rim: 256 at the rim, 0 at its inner side; there the picture is the sharp one, more or less
            let u = if edge16 > 0 && t < edge16 { ((edge16 - t) * inv_edge) >> 16 } else { 0 };
            let sharp = (g.clarity.min(255) as i32 * u * u / (256 * 256)) as u32; // eases in: mostly at the rim
            let fi = fshift;
            let mut out = if m == 0 && sharp == 0 {
                if f == 1 {
                    blurred[by as usize * rw + bx as usize]
                } else {
                    let (sx, sy) = (bx * SUB + SUB / 2, by * SUB + SUB / 2);
                    sample_rgb(&blurred, lw, lh, sx >> fi, sy >> fi)
                }
            } else if disp == 0 || m == 0 {
                // all channels from the same place: one lookup of each picture
                let (sx, sy) = ((xx - rx0) * SUB + SUB / 2 - nx * m / 256, (yy - ry0) * SUB + SUB / 2 - ny * m / 256);
                let soft = sample_rgb(&blurred, lw, lh, sx >> fi, sy >> fi);
                if sharp == 0 { soft } else { mix(soft, sample_rgb(&s.src, rw, rh, sx, sy), sharp) }
            } else {
                let mut c = [0i32; 3];
                for (k, v) in c.iter_mut().enumerate() {
                    // red is pulled a little less, blue a little more (or the other way round for a negative displacement)
                    let f = 256 + (k as i32 - 1) * disp;
                    let mm = m * f / 256;
                    let sx = (xx - rx0) * SUB + SUB / 2 - nx * mm / 256;
                    let sy = (yy - ry0) * SUB + SUB / 2 - ny * mm / 256;
                    let soft = sample(&blurred, lw, lh, sx >> fi, sy >> fi, k as u32);
                    *v = if sharp == 0 { soft } else { soft + ((sample(&s.src, rw, rh, sx, sy, k as u32) - soft) * sharp as i32 + 127) / 255 };
                }
                pack(c[0], c[1], c[2])
            };
            if g.tint_alpha > 0 {
                out = mix(out, g.tint, g.tint_alpha);
            }
            // the bright line at the rim: strong where the rim faces up and to the left, fainter where it faces down and to the right
            if g.specular > 0 && t < spec_w {
                let facing = -(nx + ny) * 181 / 256; // outward normal . (-0.707, -0.707), -256..256
                let lit = if facing > 0 { facing } else { -facing / 3 };
                let falloff = ((spec_w - t) * inv_spec) >> 16;
                let a = (g.specular.min(255) as i32 * lit * (falloff * falloff >> 8) / (256 * 256)).clamp(0, 255) as u32;
                out = mix(out, 0xFFFFFF, a);
            }
            let o = row + xx as usize;
            px[o] = if cov == 255 { out } else { mix(px[o], out, cov) };
        }
    }
    // give the buffers back for the next call
    s.tmp = blurred;
    s.tinted = tinted;
}

#[cfg(test)]
mod tests;
