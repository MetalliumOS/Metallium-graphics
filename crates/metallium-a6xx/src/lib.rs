//! Command streams for Qualcomm Adreno A6xx GPUs (the Adreno 630 of the Snapdragon 845 first).
//!
//! This crate builds the words a driver puts on the GPU's ringbuffer; it touches no hardware. The driver (which owns the ring, the memory
//! mappings and the cache maintenance) gives it GPU addresses and sends what it returns. Everything is `no_std`, allocation-free and tested on
//! the host.
//!
//! What it can do so far: the packet headers the command processor reads (`pkt4`, `pkt7`), a fixed-size command buffer ([`CmdBuf`]), the 2D
//! engine's solid fill and copy ([`fill`], [`copy`]), a rectangle drawn with the 3D pipeline ([`Pipeline3d`]), and the arithmetic for drawing into a buffer whose rows are not a multiple of 64 bytes
//! apart ([`row_groups`]).
//!
//! The register numbers, the order of the writes and the values come from Mesa's freedreno driver (MIT): see `PROVENANCE.md`.
#![no_std]

mod blit2d;
mod cmd;
mod r3d;
mod r3d_words;
mod ring;
mod rows;

pub use blit2d::{copy, fill, Scratch, COMPLETION_OFFSET};
pub use cmd::{event, op, pkt4, pkt7, CmdBuf};
pub use r3d::{shader_image, textured_vertex_words, texture_block, texture_block_filtered, vertex_words, Blend, Filter, Pipeline3d, Source, Target, Transform, Vertex, TEXTURED_VERTEX_BYTES, VERTEX_BYTES};
pub use ring::{place, room, Place};
pub use rows::{row_groups, Group};

/// A linear RGBA8 surface in GPU address space.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Surface {
    /// The address of the first row. The engine ignores its low 6 bits, so it must be a multiple of 64 (see [`row_groups`] for a buffer where it is not).
    pub addr: u64,
    /// Bytes from one row to the next: a multiple of 64.
    pub pitch: u32,
}

/// A rectangle of a surface, in pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// Why a command could not be built.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Error {
    /// The command buffer is full.
    Overflow,
    /// A surface's pitch is not a multiple of 64 bytes, or too large for the register.
    Pitch,
    /// A surface's address is not a multiple of 64 bytes.
    Address,
    /// An empty rectangle, or one too large for the engine's coordinate fields.
    Rect,
}
