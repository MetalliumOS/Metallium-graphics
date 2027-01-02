// SPDX-License-Identifier: MIT OR Apache-2.0
//! Where a command list goes in the ring: the arithmetic of a write pointer that wraps.

/// Where `n` dwords go when the write pointer is at `wptr` in a ring of `size` dwords.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Place {
    /// The dwords from `pad.0` for `pad.1` dwords to fill with one NOP packet (and write back to memory) because the list does not fit before the end of the ring.
    pub pad: Option<(u32, u32)>,
    /// Where the list starts.
    pub start: u32,
    /// The write pointer after it: always below `size` (a list that ends exactly at the end leaves it at 0).
    pub wptr: u32,
}

/// Plan `n` dwords at `wptr`. None when the list can never fit (`n == 0` or `n >= size`) or `wptr` is outside the ring.
pub fn place(wptr: u32, size: u32, n: u32) -> Option<Place> {
    if n == 0 || n >= size || wptr >= size {
        return None;
    }
    let (pad, start) = if wptr + n > size {
        (Some((wptr, size - wptr)), 0)
    } else {
        (None, wptr)
    };
    let end = start + n;
    Some(Place {
        pad,
        start,
        wptr: if end == size { 0 } else { end },
    })
}

/// Whether `n` dwords may be put at `wptr` while the reader is at `rptr`: everything the list takes (with what is padded up to the ring's end, when it does not fit
/// there) has been read. One dword is always left free, so that a full ring does not look like an empty one. Every list waits for this: one written over dwords not
/// yet read hangs the GPU.
pub fn room(rptr: u32, wptr: u32, size: u32, n: u32) -> bool {
    let Some(p) = place(wptr, size, n) else { return false };
    let need = n + p.pad.map_or(0, |(_, len)| len);
    need <= (rptr + size - wptr - 1) % size
}
