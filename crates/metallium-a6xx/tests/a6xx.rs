use metallium_a6xx::*;

/// A packet header field and its parity bit have an odd number of bits set between them.
fn odd_with(v: u32, bit: u32) -> bool {
    (v.count_ones() + bit) % 2 == 1
}

#[test]
fn pkt4_header_fields_and_parity() {
    for reg in [0u32, 1, 0x8C17, 0x8E04, 0xB4C0, 0xACC0, 0x3_FFFF] {
        for count in [0u32, 1, 2, 3, 4, 5, 0x7F] {
            let h = pkt4(reg, count);
            assert_eq!(h >> 28, 4, "type 4");
            assert_eq!(h & 0x7F, count);
            assert!(odd_with(count, h >> 7 & 1), "count parity");
            assert_eq!(h >> 8 & 0x3_FFFF, reg);
            assert!(odd_with(reg, h >> 27 & 1), "register parity");
        }
    }
}

#[test]
fn pkt7_header_fields_and_parity() {
    for opcode in 0..128u32 {
        for count in [0u32, 1, 2, 3, 4, 7, 0x3FFF] {
            let h = pkt7(opcode, count);
            assert_eq!(h >> 28, 7, "type 7");
            assert_eq!(h & 0x3FFF, count);
            assert!(odd_with(count, h >> 15 & 1), "count parity");
            assert_eq!(h >> 16 & 0x7F, opcode);
            assert!(odd_with(opcode, h >> 23 & 1), "opcode parity");
        }
    }
}

#[test]
fn headers_worked_out_by_hand() {
    // opcode 70 has three bits set (odd: parity bit 0), count 1 and 4 one bit each (odd: 0): 0x7046_0001 and 0x7046_0004 (what the phone's CP accepted for event writes)
    assert_eq!(pkt7(op::CP_EVENT_WRITE, 1), 0x7046_0001);
    assert_eq!(pkt7(op::CP_EVENT_WRITE, 4), 0x7046_0004);
    // CP_BLIT (44, three bits)
    assert_eq!(pkt7(op::CP_BLIT, 1), 0x702C_0001);
    // register 0x8C17 has seven bits set (odd: parity bit 27 is 0), count 4 has one (odd: 0): 0x408C_1704; register 0x8C00 has three (odd) and 0x8E07 five (odd); 0x8C01 two (even: bit 27 is 1)
    assert_eq!(pkt4(0x8C17, 4), 0x408C_1704);
    assert_eq!(pkt4(0x8C01, 1), 0x488C_0101);
}

fn scratch() -> Scratch {
    Scratch { addr: 0xC47A_C000 }
}

/// All the (register, values) writes of a command list, in order, and the type-7 packets.
type Writes = Vec<(u32, Vec<u32>)>;

fn parse(words: &[u32]) -> (Writes, Writes) {
    let (mut regs, mut pkts) = (vec![], vec![]);
    let mut i = 0;
    while i < words.len() {
        let h = words[i];
        match h >> 28 {
            4 => {
                let (n, reg) = ((h & 0x7F) as usize, h >> 8 & 0x3_FFFF);
                regs.push((reg, words[i + 1..i + 1 + n].to_vec()));
                i += 1 + n;
            }
            7 => {
                let (n, opc) = ((h & 0x3FFF) as usize, h >> 16 & 0x7F);
                pkts.push((opc, words[i + 1..i + 1 + n].to_vec()));
                i += 1 + n;
            }
            t => panic!("packet type {t} at {i}"),
        }
    }
    assert_eq!(i, words.len(), "the list ends on a packet boundary");
    (regs, pkts)
}

fn reg_of(regs: &[(u32, Vec<u32>)], reg: u32) -> &Vec<u32> {
    &regs
        .iter()
        .find(|r| r.0 == reg)
        .unwrap_or_else(|| panic!("register {reg:#x} not written"))
        .1
}

#[test]
fn fill_command_list() {
    let mut c = CmdBuf::<96>::new();
    let dst = Surface {
        addr: 0x1_C47A_D000,
        pitch: 8640,
    };
    fill(
        &mut c,
        &scratch(),
        7,
        &dst,
        Rect {
            x: 8,
            y: 4,
            w: 32,
            h: 16,
        },
        [0x11, 0x22, 0x33, 0xFF],
    )
    .unwrap();
    let (regs, pkts) = parse(c.words().unwrap());
    assert_eq!(
        reg_of(&regs, 0x8405),
        &vec![8 | 4 << 16, 39 | 19 << 16],
        "destination top-left and bottom-right"
    );
    assert_eq!(
        reg_of(&regs, 0x8C2C),
        &vec![0x11, 0x22, 0x33, 0xFF],
        "the solid colour"
    );
    assert_eq!(
        reg_of(&regs, 0x8C17),
        &vec![48, 0xC47A_D000, 1, 8640 >> 6],
        "format, 64-bit address, pitch in units of 64"
    );
    let cntl = 0xF << 20 | 48 << 8 | 16 << 24 | 1 << 7;
    assert_eq!(reg_of(&regs, 0x8C00), &vec![cntl]);
    assert_eq!(reg_of(&regs, 0x8400), &vec![cntl]);
    assert!(regs.iter().all(|r| r.0 != 0xB4C0), "a fill has no source");
    // one blit, between the two ECO writes, and the completion word is the last thing written
    assert_eq!(pkts.iter().filter(|p| p.0 == op::CP_BLIT).count(), 1);
    let blit = pkts.iter().find(|p| p.0 == op::CP_BLIT).unwrap();
    assert_eq!(blit.1, vec![3]);
    let last = pkts.last().unwrap();
    assert_eq!(last.0, op::CP_EVENT_WRITE);
    let at = 0xC47A_C000u64 + COMPLETION_OFFSET;
    assert_eq!(
        last.1,
        vec![event::CACHE_FLUSH_TS, at as u32, (at >> 32) as u32, 7]
    );
    // the colour cache is flushed before that
    assert!(pkts
        .iter()
        .any(|p| p.0 == op::CP_EVENT_WRITE && p.1[0] == event::PC_CCU_FLUSH_COLOR_TS));
    assert!(c.len() < 64);
}

#[test]
fn copy_command_list() {
    let mut c = CmdBuf::<96>::new();
    let dst = Surface {
        addr: 0xC400_0000,
        pitch: 8640,
    };
    let src = Surface {
        addr: 0xC500_0040,
        pitch: 8640,
    };
    copy(
        &mut c,
        &scratch(),
        9,
        &dst,
        Rect {
            x: 500,
            y: 0,
            w: 130,
            h: 31,
        },
        &src,
        (28, 0),
    )
    .unwrap();
    let (regs, pkts) = parse(c.words().unwrap());
    assert_eq!(
        reg_of(&regs, 0x8401),
        &vec![28 << 8, (28 + 129) << 8, 0, 30 << 8],
        "source rectangle"
    );
    assert_eq!(reg_of(&regs, 0x8405), &vec![500, 629 | 30 << 16]);
    assert_eq!(
        reg_of(&regs, 0xB4C0),
        &vec![
            48 | 1 << 20 | 1 << 22,
            2160 | 31 << 15,
            0xC500_0040,
            0,
            (8640 >> 6) << 9
        ],
        "source info, size, address, pitch"
    );
    assert_eq!(reg_of(&regs, 0x8C17)[1], 0xC400_0000);
    assert!(
        regs.iter().all(|r| r.0 != 0x8C2C),
        "a copy has no solid colour"
    );
    assert_eq!(
        reg_of(&regs, 0x8C00)[0] & 1 << 7,
        0,
        "the solid-colour bit is clear"
    );
    assert_eq!(
        pkts[0],
        (op::CP_EVENT_WRITE, vec![event::CACHE_INVALIDATE]),
        "the texture cache is invalidated first"
    );
    assert_eq!(pkts.iter().filter(|p| p.0 == op::CP_BLIT).count(), 1);
}

#[test]
fn bad_arguments_are_refused() {
    let good = Surface {
        addr: 0x1000,
        pitch: 4096,
    };
    let r = Rect {
        x: 0,
        y: 0,
        w: 4,
        h: 4,
    };
    let mut c = CmdBuf::<96>::new();
    assert_eq!(
        fill(
            &mut c,
            &scratch(),
            1,
            &Surface {
                pitch: 4320,
                ..good
            },
            r,
            [0; 4]
        ),
        Err(Error::Pitch)
    );
    assert_eq!(
        fill(
            &mut c,
            &scratch(),
            1,
            &Surface { pitch: 0, ..good },
            r,
            [0; 4]
        ),
        Err(Error::Pitch)
    );
    assert_eq!(
        fill(
            &mut c,
            &scratch(),
            1,
            &Surface {
                addr: 0x1020,
                ..good
            },
            r,
            [0; 4]
        ),
        Err(Error::Address)
    );
    assert_eq!(
        fill(&mut c, &scratch(), 1, &good, Rect { w: 0, ..r }, [0; 4]),
        Err(Error::Rect)
    );
    assert_eq!(
        fill(
            &mut c,
            &scratch(),
            1,
            &good,
            Rect {
                x: 0x3FFF,
                w: 2,
                ..r
            },
            [0; 4]
        ),
        Err(Error::Rect)
    );
    assert!(c.is_empty(), "nothing was written for a refused command");
    let mut small = CmdBuf::<8>::new();
    assert_eq!(
        fill(&mut small, &scratch(), 1, &good, r, [0; 4]),
        Err(Error::Overflow)
    );
    assert_eq!(small.words(), Err(Error::Overflow));
}

/// The address of pixel (column `x`, row `row`) of the buffer, and the same through a group.
#[test]
fn row_groups_address_exactly_the_rows_asked_for() {
    const BASE: u64 = 0xC175_7000;
    for stride in [4320u32, 4096, 4352] {
        for y in 0..140u32 {
            for h in 0..70u32 {
                let groups = row_groups(BASE, stride, y, h).unwrap();
                let mut seen = vec![0u32; h as usize];
                for gr in groups.iter().flatten() {
                    assert_eq!(
                        gr.surface.addr % 64,
                        0,
                        "address aligned (stride {stride}, y {y}, h {h})"
                    );
                    assert_eq!(gr.surface.pitch % 64, 0);
                    assert!(gr.x_off < 16);
                    for i in 0..gr.rows {
                        let row = gr.first_row + i * gr.row_step;
                        assert!(
                            row >= y && row < y + h,
                            "row {row} is inside {y}..{}",
                            y + h
                        );
                        seen[(row - y) as usize] += 1;
                        for x in [0u32, 1, 100, 1079] {
                            let via_group = gr.surface.addr
                                + i as u64 * gr.surface.pitch as u64
                                + (x + gr.x_off) as u64 * 4;
                            let direct = BASE + row as u64 * stride as u64 + x as u64 * 4;
                            assert_eq!(via_group, direct, "row {row}, column {x}");
                        }
                    }
                }
                assert!(
                    seen.iter().all(|&n| n == 1),
                    "every row once (stride {stride}, y {y}, h {h}): {seen:?}"
                );
            }
        }
    }
}

#[test]
fn row_groups_of_the_phone_screen() {
    // 4320-byte rows: two groups of pitch 8640; starting at row 101 the first group is 32 bytes past a boundary
    let g = row_groups(0xC175_7000, 4320, 101, 51).unwrap();
    let (a, b) = (g[0].unwrap(), g[1].unwrap());
    assert_eq!((a.surface.pitch, b.surface.pitch), (8640, 8640));
    assert_eq!((a.rows, b.rows), (26, 25));
    assert_eq!((a.first_row, b.first_row), (101, 102));
    assert_eq!(a.x_off, 8, "(101 * 4320) mod 64 is 32 bytes: 8 pixels");
    assert_eq!(b.x_off, 0);
    // a stride that is a multiple of 64 is one group; one that cannot be made one is refused
    let g = row_groups(0x1000, 4096, 3, 10).unwrap();
    assert!(g[1].is_none());
    assert_eq!(g[0].unwrap().surface.addr, 0x1000 + 3 * 4096);
    assert_eq!(row_groups(0x1000, 4321, 0, 4), Err(Error::Pitch));
    assert_eq!(row_groups(0x1000, 4320, 0, 0).unwrap(), [None, None]);
}

#[test]
fn ring_placement_never_leaves_the_pointer_at_the_end_or_pads_nothing() {
    assert_eq!(
        place(0, 8192, 61),
        Some(Place {
            pad: None,
            start: 0,
            wptr: 61
        })
    );
    // fits exactly up to the end: the pointer wraps to 0 and there is no padding
    assert_eq!(
        place(8192 - 61, 8192, 61),
        Some(Place {
            pad: None,
            start: 8192 - 61,
            wptr: 0
        })
    );
    // does not fit: the rest of the ring is padded, the list goes to the start
    assert_eq!(
        place(8192 - 60, 8192, 61),
        Some(Place {
            pad: Some((8192 - 60, 60)),
            start: 0,
            wptr: 61
        })
    );
    assert_eq!(
        place(8191, 8192, 2),
        Some(Place {
            pad: Some((8191, 1)),
            start: 0,
            wptr: 2
        })
    );
    // impossible requests
    assert_eq!(place(0, 8192, 0), None);
    assert_eq!(place(0, 8192, 8192), None);
    assert_eq!(place(8192, 8192, 1), None);
}

#[test]
fn ring_placement_over_many_lists_stays_inside_and_covers_every_dword() {
    let size = 512u32;
    let mut wptr = 0u32;
    let mut state = 12345u32;
    let mut written = vec![0u32; size as usize];
    for list in 1..=20_000u32 {
        state = state.wrapping_mul(1664525).wrapping_add(1013904223);
        let n = 1 + (state >> 16) % 100;
        let p = place(wptr, size, n).unwrap();
        assert!(p.wptr < size, "pointer {} after list {list}", p.wptr);
        if let Some((at, len)) = p.pad {
            assert!(
                len > 0 && at + len == size,
                "the padding ends at the end of the ring"
            );
            assert_eq!(at, wptr);
            for w in &mut written[at as usize..(at + len) as usize] {
                *w = list;
            }
        }
        assert!(p.start + n <= size);
        for w in &mut written[p.start as usize..(p.start + n) as usize] {
            *w = list;
        }
        wptr = p.wptr;
    }
    assert!(
        written.iter().all(|&w| w != 0),
        "every dword of the ring was written (by a list or by padding)"
    );
}

#[test]
fn nothing_unread_is_ever_written_over_when_lists_wait_for_room() {
    // a ring filled faster than it is read: lists of every size, the reader a few dwords at a time
    let size = 8192u32;
    let (mut rptr, mut wptr) = (0u32, 0u32);
    let mut unread = vec![false; size as usize];
    let read = |rptr: &mut u32, wptr: u32, unread: &mut Vec<bool>, n: u32| {
        for _ in 0..n {
            if *rptr == wptr {
                break;
            }
            unread[*rptr as usize] = false;
            *rptr = (*rptr + 1) % size;
        }
    };
    let mut waited = 0;
    for i in 0..20_000u32 {
        // (mostly a draw's list, now and then the short one that ends a batch)
        let n = if i % 37 == 0 { 15 } else { 380 + i % 60 };
        while !room(rptr, wptr, size, n) {
            read(&mut rptr, wptr, &mut unread, 13);
            waited += 1;
        }
        let at = place(wptr, size, n).unwrap();
        for d in at.pad.map_or(0..0, |(from, len)| from..from + len).chain(at.start..at.start + n) {
            assert!(!unread[d as usize], "list {i} written over dword {d} not yet read");
            unread[d as usize] = true;
        }
        wptr = at.wptr;
        read(&mut rptr, wptr, &mut unread, 100);
    }
    assert!(waited > 1000, "the ring was full often enough to test it");
}
