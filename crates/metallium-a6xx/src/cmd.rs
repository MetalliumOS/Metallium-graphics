//! Packets and the command buffer.

use crate::Error;

/// Packet-7 opcodes (`adreno_pm4.xml`: `adreno_pm4_type3_packets`) this crate uses.
pub mod op {
    pub const CP_NOP: u32 = 16;
    pub const CP_WAIT_FOR_IDLE: u32 = 38;
    pub const CP_BLIT: u32 = 44;
    pub const CP_MEM_WRITE: u32 = 61;
    pub const CP_EVENT_WRITE: u32 = 70;
    pub const CP_SET_SECURE_MODE: u32 = 102;
    pub const CP_ME_INIT: u32 = 72;
}

/// Event types for `CP_EVENT_WRITE` (`vgt_event_type`).
pub mod event {
    pub const CACHE_FLUSH_TS: u32 = 4;
    pub const PC_CCU_INVALIDATE_DEPTH: u32 = 24;
    pub const PC_CCU_INVALIDATE_COLOR: u32 = 25;
    pub const PC_CCU_FLUSH_DEPTH_TS: u32 = 28;
    pub const PC_CCU_FLUSH_COLOR_TS: u32 = 29;
    pub const CACHE_INVALIDATE: u32 = 49;
    pub const LABEL: u32 = 63;
}

/// The parity bit of a packet header field: 1 when the field has an even number of bits set (so that the field and its bit together are odd).
fn parity(v: u32) -> u32 {
    !v.count_ones() & 1
}

/// The header of a packet that writes `count` consecutive registers from `reg` (the register is a dword offset).
pub fn pkt4(reg: u32, count: u32) -> u32 {
    0x4000_0000
        | (count & 0x7F)
        | parity(count & 0x7F) << 7
        | (reg & 0x3_FFFF) << 8
        | parity(reg & 0x3_FFFF) << 27
}

/// The header of a type-7 packet: `opcode` followed by `count` dwords.
pub fn pkt7(opcode: u32, count: u32) -> u32 {
    0x7000_0000
        | (count & 0x3FFF)
        | parity(count & 0x3FFF) << 15
        | (opcode & 0x7F) << 16
        | parity(opcode & 0x7F) << 23
}

/// A command buffer of at most `N` dwords.
#[derive(Clone, Debug)]
pub struct CmdBuf<const N: usize> {
    words: [u32; N],
    len: usize,
    overflowed: bool,
}

impl<const N: usize> Default for CmdBuf<N> {
    fn default() -> Self {
        CmdBuf::new()
    }
}

impl<const N: usize> CmdBuf<N> {
    pub const fn new() -> Self {
        CmdBuf {
            words: [0; N],
            len: 0,
            overflowed: false,
        }
    }

    /// Append one dword. Past the end nothing is stored and the buffer remembers: [`CmdBuf::words`] then fails.
    pub fn put(&mut self, v: u32) {
        match self.words.get_mut(self.len) {
            Some(slot) => {
                *slot = v;
                self.len += 1;
            }
            None => self.overflowed = true,
        }
    }

    /// Write `vals` to the registers from `reg` on.
    pub fn reg(&mut self, reg: u32, vals: &[u32]) {
        self.put(pkt4(reg, vals.len() as u32));
        for &v in vals {
            self.put(v);
        }
    }

    /// `CP_EVENT_WRITE` with no timestamp.
    pub fn event(&mut self, ev: u32) {
        self.put(pkt7(op::CP_EVENT_WRITE, 1));
        self.put(ev);
    }

    /// `CP_EVENT_WRITE` of an event that writes `value` at GPU address `at` when it completes (`CACHE_FLUSH_TS`, `PC_CCU_FLUSH_COLOR_TS`, ...).
    pub fn event_ts(&mut self, ev: u32, at: u64, value: u32) {
        self.put(pkt7(op::CP_EVENT_WRITE, 4));
        self.put(ev);
        self.put(at as u32);
        self.put((at >> 32) as u32);
        self.put(value);
    }

    /// Wait until the GPU is idle.
    pub fn wait_for_idle(&mut self) {
        self.put(pkt7(op::CP_WAIT_FOR_IDLE, 0));
    }

    /// The words so far, or `Error::Overflow` if more were put than fit.
    pub fn words(&self) -> Result<&[u32], Error> {
        if self.overflowed {
            Err(Error::Overflow)
        } else {
            Ok(&self.words[..self.len])
        }
    }

    pub fn len(&self) -> usize {
        self.len
    }

    pub fn is_empty(&self) -> bool {
        self.len == 0
    }
}
