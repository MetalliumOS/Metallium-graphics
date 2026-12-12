//! Drawing into a buffer whose rows are not a multiple of 64 bytes apart.
//!
//! The 2D engine wants a surface's pitch in units of 64 bytes and ignores the low 6 bits of its address. A 1080-pixel RGBA8 screen has rows of 4320
//! bytes, which is 67.5 units: no surface describes it. Two of its rows are 8640 bytes, a multiple of 64. So the rectangle is drawn in two groups: the
//! rows `y, y+2, ...` as one surface of pitch 8640, and the rows `y+1, y+3, ...` as another. The second group (and the first, when `y` is odd) starts at an
//! address that is not a multiple of 64; the surface then starts at the address rounded down, and its x origin moves right by the difference in pixels.

use crate::{Error, Surface};

/// One group of rows of a buffer, as a surface for the 2D engine.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Group {
    /// The surface: its address is a multiple of 64 and its pitch is a multiple of 64.
    pub surface: Surface,
    /// Pixels to add to every x coordinate used on `surface`.
    pub x_off: u32,
    /// The row of the buffer the group starts at, and the distance between its rows (1 for a buffer with a good stride, 2 otherwise).
    pub first_row: u32,
    pub row_step: u32,
    /// How many rows the group has, counted from row 0 of `surface` (which is `first_row`).
    pub rows: u32,
}

/// Split rows `y..y + h` of a buffer of 4-byte pixels at `base` (rows `stride` bytes apart) into groups the 2D engine can draw. One group when `stride` is a
/// multiple of 64, two when twice it is; the group list has `None` in the unused places. `Error::Pitch` for any other stride.
pub fn row_groups(base: u64, stride: u32, y: u32, h: u32) -> Result<[Option<Group>; 2], Error> {
    let mut out = [None, None];
    if h == 0 {
        return Ok(out);
    }
    if stride.is_multiple_of(64) && stride != 0 {
        out[0] = Some(Group {
            surface: Surface {
                addr: base + y as u64 * stride as u64,
                pitch: stride,
            },
            x_off: 0,
            first_row: y,
            row_step: 1,
            rows: h,
        });
        return Ok(out);
    }
    if stride == 0 || !(2 * stride as u64).is_multiple_of(64) || 2 * stride as u64 > u32::MAX as u64
    {
        return Err(Error::Pitch);
    }
    for g in 0..2u32 {
        if h <= g {
            continue;
        }
        let at = base + (y + g) as u64 * stride as u64;
        let aligned = at & !63;
        out[g as usize] = Some(Group {
            surface: Surface {
                addr: aligned,
                pitch: 2 * stride,
            },
            x_off: ((at - aligned) / 4) as u32,
            first_row: y + g,
            row_step: 2,
            rows: (h - g).div_ceil(2),
        });
    }
    Ok(out)
}
