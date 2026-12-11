use super::*;
use alloc::collections::VecDeque;

const P: Proto = Proto {
    flush2: 7,
    flip: 40,
    async_flag: 1 << 16,
    buffer_shift: 8,
    back_buffer: 12,
};

/// A driver that answers from a script and records what it was asked.
#[derive(Default)]
struct Mock {
    replies: VecDeque<Option<[u64; 3]>>,
    calls: Vec<[u64; 3]>,
    waits: Vec<(u64, u64)>,
    wait_ok: bool,
    closed: Vec<u64>,
}

impl Mock {
    fn scripted(replies: impl IntoIterator<Item = Option<[u64; 3]>>, wait_ok: bool) -> Mock {
        Mock {
            replies: replies.into_iter().collect(),
            wait_ok,
            ..Mock::default()
        }
    }
}

impl Transport for Mock {
    fn call(&mut self, words: [u64; 3]) -> Option<[u64; 3]> {
        self.calls.push(words);
        self.replies.pop_front().unwrap_or(Some([0, 0, 0]))
    }
    fn fence_wait(&mut self, fence: u64, value: u64) -> bool {
        self.waits.push((fence, value));
        self.wait_ok
    }
    fn fence_close(&mut self, fence: u64) {
        self.closed.push(fence);
    }
}

fn desc() -> BufferDesc {
    BufferDesc::new(100, 50, 100, Format::Xrgb8888).unwrap()
}

#[test]
fn a_description_is_checked() {
    assert!(BufferDesc::new(0, 10, 10, Format::Xrgb8888).is_none());
    assert!(BufferDesc::new(10, -1, 10, Format::Xrgb8888).is_none());
    assert!(
        BufferDesc::new(10, 10, 9, Format::Xrgb8888).is_none(),
        "a row shorter than the picture"
    );
    let d = BufferDesc::new(10, 4, 12, Format::Xrgb8888).unwrap();
    assert_eq!(d.words(), Some(48));
    assert!(d.fits(&[0u32; 48]) && !d.fits(&[0u32; 47]));
    assert_eq!(d.bytes_per_pixel(), 4);
    assert_eq!(d.clip(Rect::new(8, 2, 10, 10)), Some(Rect::new(8, 2, 2, 2)));
    assert_eq!(d.clip(Rect::new(10, 0, 5, 5)), None);
    assert_eq!(d.clip(Rect::new(-3, -3, 2, 2)), None);
    // a description whose size does not fit in a usize is refused rather than wrapped
    assert!(
        BufferDesc::new(i32::MAX, i32::MAX, i32::MAX, Format::Xrgb8888).is_some()
            == (usize::BITS >= 64)
    );
}

#[test]
fn rectangles_survive_the_wire() {
    let r = Rect::new(12, 700, 1080, 33);
    assert_eq!(unpack_rect(pack_rect(&r)), r);
    assert_eq!(pack_rect(&Rect::default()), 0);
}

#[test]
fn flush_sends_two_rectangles_a_call() {
    let mut p = Presenter::new(Mock::default(), P, desc(), 0, false);
    assert_eq!(
        p.begin_frame(),
        Frame {
            draw: 0,
            from: 0,
            catch_up: Vec::new(),
            everything: false
        }
    );
    let rs = [
        Rect::new(0, 0, 5, 5),
        Rect::new(10, 10, 5, 5),
        Rect::new(20, 20, 5, 5),
    ];
    assert_eq!(p.end_frame(&rs), Outcome::Presented);
    let c = &p.transport().calls;
    assert_eq!(c.len(), 2);
    assert_eq!(c[0], [7, pack_rect(&rs[0]), pack_rect(&rs[1])]);
    assert_eq!(c[1], [7, pack_rect(&rs[2]), 0]);
    assert!(p.take_notes().is_empty());
}

#[test]
fn an_async_flush_waits_for_the_last_frame_before_the_next_one() {
    let m = Mock::scripted([Some([0, 1, 0]), Some([0, 2, 0])], true);
    let mut p = Presenter::new(m, P, desc(), 9, false);
    assert!(p.asynchronous());
    let _ = p.begin_frame();
    p.end_frame(&[
        Rect::new(0, 0, 5, 5),
        Rect::new(10, 10, 5, 5),
        Rect::new(20, 20, 5, 5),
    ]);
    assert!(p.transport().calls.iter().all(|c| c[0] == 7 | (1 << 16)));
    assert!(
        p.transport().waits.is_empty(),
        "nothing is waited for while the driver copies"
    );
    let _ = p.begin_frame();
    assert_eq!(
        p.transport().waits,
        [(9, 2)],
        "the later frame's number covers the earlier"
    );
    let _ = p.begin_frame();
    assert_eq!(p.transport().waits.len(), 1, "once");
}

#[test]
fn a_fence_that_never_comes_makes_presents_synchronous() {
    let m = Mock::scripted([Some([0, 1, 0])], false);
    let mut p = Presenter::new(m, P, desc(), 9, false);
    let _ = p.begin_frame();
    p.end_frame(&[Rect::new(0, 0, 5, 5)]);
    let _ = p.begin_frame();
    assert_eq!(p.transport().closed, [9]);
    assert!(!p.asynchronous());
    assert_eq!(p.take_notes(), [Note::FenceAbandoned]);
    p.end_frame(&[Rect::new(0, 0, 5, 5)]);
    assert_eq!(
        p.transport().calls.last().unwrap()[0],
        7,
        "no async flag any more"
    );
}

#[test]
fn flipping_names_the_buffer_the_generation_and_the_damage() {
    let mut p = Presenter::new(Mock::default(), P, desc(), 0, true);
    assert!(p.flipping());
    let f = p.begin_frame();
    assert!(f.everything && f.draw == 1 && f.catch_up.is_empty());
    assert_eq!(p.end_frame(&[Rect::new(1, 1, 2, 2)]), Outcome::Presented);
    // the first frame goes to the second buffer, whole screen
    assert_eq!(
        p.transport().calls[0],
        [40 | 12 << 8, pack_rect(&Rect::new(0, 0, 100, 50)), 0]
    );
    let f = p.begin_frame();
    assert_eq!((f.draw, f.from, f.everything), (0, 1, false));
    assert_eq!(f.catch_up, [Rect::new(1, 1, 2, 2)]);
    p.end_frame(&[Rect::new(50, 20, 4, 4)]);
    let c = p.transport().calls[1];
    assert_eq!(c[0], 40, "buffer 0 is named by nothing");
    assert_eq!(c[1], pack_rect(&Rect::new(1, 1, 2, 2)));
    assert_eq!(c[2], pack_rect(&Rect::new(50, 20, 4, 4)));
}

#[test]
fn a_restarted_driver_makes_the_frame_start_over_once() {
    let m = Mock::scripted([Some([4, 777, 0]), Some([0, 0, 0])], false);
    let mut p = Presenter::new(m, P, desc(), 0, true);
    let _ = p.begin_frame();
    assert_eq!(p.end_frame(&[Rect::new(0, 0, 3, 3)]), Outcome::Redraw);
    let f = p.begin_frame();
    assert!(f.everything && f.draw == 1, "the same buffer, drawn whole");
    assert_eq!(p.end_frame(&[]), Outcome::Presented);
    assert_eq!(
        p.transport().calls[1][0] >> 32,
        777,
        "now with the driver's own generation"
    );
    assert!(p.take_notes().is_empty());
}

#[test]
fn a_second_wrong_generation_in_a_row_is_a_refusal() {
    let m = Mock::scripted([Some([4, 1, 0]), Some([4, 2, 0])], false);
    let mut p = Presenter::new(m, P, desc(), 0, true);
    let _ = p.begin_frame();
    assert_eq!(p.end_frame(&[]), Outcome::Redraw);
    let _ = p.begin_frame();
    assert_eq!(p.end_frame(&[]), Outcome::FellBack);
    assert!(!p.flipping());
    assert_eq!(p.take_notes(), [Note::FlipRefused(Some(4))]);
}

#[test]
fn a_driver_that_does_not_flip_sends_the_presenter_back_to_one_buffer() {
    for reply in [Some([1, 0, 0]), Some([2, 0, 0]), None] {
        let m = Mock::scripted([reply], false);
        let mut p = Presenter::new(m, P, desc(), 0, true);
        let _ = p.begin_frame();
        assert_eq!(p.end_frame(&[Rect::new(0, 0, 3, 3)]), Outcome::FellBack);
        assert!(!p.flipping());
        assert_eq!(p.take_notes(), [Note::FlipRefused(reply.map(|r| r[0]))]);
        // from here on presents are flushes of buffer 0
        assert_eq!(
            p.begin_frame(),
            Frame {
                draw: 0,
                from: 0,
                catch_up: Vec::new(),
                everything: false
            }
        );
        p.end_frame(&[Rect::new(0, 0, 3, 3)]);
        assert_eq!(p.transport().calls.last().unwrap()[0], 7);
    }
}
