//! The emoji text can hold: colour pictures of the ones the system's keyboard offers (from Noto Color Emoji, SIL Open Font License 1.1, OFL-NotoEmoji.txt;
//! made by tools/mkemoji.py). The fonts have no colour, so they are drawn apart. A program that only measures text does not carry the pictures.
use metallium_gfx::{Canvas, Rect};

/// Their characters, in the order of the pictures.
pub const EMOJI: &str = "😀😂🙂😉😊😍😘😎🤔😅😭😢😡😱😴🙄👍👎👏🙏💪👋❤🔥🎉✨⭐☀🌙🍕";
const SIDE: i32 = 48;
static PICTURES: &[u8] = include_bytes!("emoji.bin");

/// Which picture `c` has.
pub fn index(c: char) -> Option<usize> {
    // (nearly every character is below them all)
    if (c as u32) < 0x2600 {
        return None;
    }
    EMOJI.chars().position(|e| e == c)
}

/// Picture `i`, `side` pixels square, with its top left at (x, y).
pub(crate) fn draw(c: &mut Canvas<'_>, i: usize, x: i32, y: i32, side: i32, alpha: u32) {
    let clip = c.clip();
    let Some(px) = PICTURES.get(i * (SIDE * SIDE * 4) as usize..(i + 1) * (SIDE * SIDE * 4) as usize) else { return };
    for dy in (clip.y - y).max(0)..(clip.bottom() - y).min(side) {
        for dx in (clip.x - x).max(0)..(clip.right() - x).min(side) {
            // the average of what of the picture falls in this pixel, weighted by how solid it is
            let (x0, x1) = (dx * SIDE / side, ((dx + 1) * SIDE / side).max(dx * SIDE / side + 1));
            let (y0, y1) = (dy * SIDE / side, ((dy + 1) * SIDE / side).max(dy * SIDE / side + 1));
            let mut sum = [0u32; 4];
            for sy in y0..y1.min(SIDE) {
                for sx in x0..x1.min(SIDE) {
                    let p = &px[((sy * SIDE + sx) * 4) as usize..][..4];
                    for k in 0..3 {
                        sum[k] += p[k] as u32 * p[3] as u32;
                    }
                    sum[3] += p[3] as u32;
                }
            }
            if sum[3] == 0 {
                continue;
            }
            let colour = (sum[0] / sum[3]) << 16 | (sum[1] / sum[3]) << 8 | sum[2] / sum[3];
            let a = sum[3] / ((x1 - x0) * (y1 - y0)) as u32;
            c.fill_blend(Rect::new(x + dx, y + dy, 1, 1), colour, a.min(255) * alpha.min(255) / 255);
        }
    }
}
