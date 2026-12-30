use super::*;

#[test]
fn records_in_order() {
    let mut l = CommandList::new();
    l.fill(Rect::new(0, 0, 4, 4), 0xFF0000).unwrap();
    l.text(1, 2, 1, 0xFFFFFF, 255, "hi").unwrap();
    l.poly(&[(0, 0), (16, 0), (0, 16)], 0x00FF00, 128).unwrap();
    assert_eq!(l.len(), 3);
    let Cmd::Text { text, .. } = l.commands()[1] else {
        panic!()
    };
    assert_eq!(l.text_of(text), "hi");
    let Cmd::Poly { pts, .. } = l.commands()[2] else {
        panic!()
    };
    assert_eq!(l.points_of(pts), &[(0, 0), (16, 0), (0, 16)]);
}

#[test]
fn command_limit() {
    let mut l = CommandList::with_limit(2, 1000);
    l.fill(Rect::default(), 0).unwrap();
    l.fill(Rect::default(), 0).unwrap();
    assert_eq!(l.fill(Rect::default(), 0), Err(Full::Commands));
    assert_eq!(l.len(), 2);
}

#[test]
fn data_limit_counts_text_and_points() {
    let mut l = CommandList::with_limit(100, 16);
    l.text(0, 0, 1, 0, 255, "0123456789").unwrap();
    assert_eq!(l.text(0, 0, 1, 0, 255, "0123456789"), Err(Full::Data));
    assert_eq!(l.poly(&[(0, 0), (1, 1), (2, 2)], 0, 255), Err(Full::Data)); // 24 bytes of points
    assert_eq!(l.len(), 1);
}

#[test]
fn failed_text_leaves_no_data() {
    let mut l = CommandList::with_limit(1, 100);
    l.fill(Rect::default(), 0).unwrap();
    assert_eq!(l.text(0, 0, 1, 0, 255, "abc"), Err(Full::Commands));
    l.clear();
    l.text(0, 0, 1, 0, 255, "x").unwrap();
    let Cmd::Text { text, .. } = l.commands()[0] else {
        panic!()
    };
    assert_eq!(text.start, 0);
}

#[test]
fn clip_balance() {
    let mut l = CommandList::new();
    l.pop_clip().unwrap(); // nothing to pop: not recorded
    assert!(l.is_empty());
    l.push_clip(Rect::new(0, 0, 1, 1)).unwrap();
    l.push_clip(Rect::new(0, 0, 1, 1)).unwrap();
    assert_eq!(l.open_clips(), 2);
    l.pop_clip().unwrap();
    assert_eq!(l.open_clips(), 1);
}

#[test]
fn bad_spans_give_nothing() {
    let l = CommandList::new();
    assert_eq!(l.text_of(Span { start: 5, len: 9 }), "");
    assert!(l
        .points_of(Span {
            start: u32::MAX,
            len: u32::MAX
        })
        .is_empty());
}

#[test]
fn unknown_image_ids() {
    assert!(NoImages.image(ImageId(7)).is_none());
}

struct Fixed;
impl Measure for Fixed {
    fn label_bounds(&self, _: FaceId, x: i32, y: i32, s: &str) -> Rect {
        Rect::new(x, y, 6 * s.len() as i32, 10)
    }
    fn text_bounds(&self, x: i32, y: i32, _: i32, s: &str) -> Rect {
        Rect::new(x, y, 6 * s.len() as i32, 9)
    }
    fn mono_bounds(&self, x: i32, y: i32, _: i32, s: &str) -> Rect {
        Rect::new(x, y, 8 * s.len() as i32, 16)
    }
}

#[test]
fn rect_arithmetic_does_not_overflow() {
    let big = Rect::new(i32::MIN, i32::MIN, i32::MAX, i32::MAX);
    let _ = big.inflate(i32::MAX);
    let _ = big.union(&Rect::new(i32::MAX - 1, 0, 100, 100));
    let _ = big.intersect(&big);
    assert!(Rect::new(0, 0, 0, 5).is_empty() && Rect::new(0, 0, -3, 5).is_empty());
    assert_eq!(
        Rect::new(0, 0, 4, 4).intersect(&Rect::new(2, 2, 4, 4)),
        Rect::new(2, 2, 2, 2)
    );
    assert!(Rect::new(0, 0, 2, 2)
        .intersect(&Rect::new(5, 5, 2, 2))
        .is_empty());
    assert_eq!(
        Rect::new(0, 0, 2, 2).union(&Rect::new(5, 5, 2, 2)),
        Rect::new(0, 0, 7, 7)
    );
    assert_eq!(
        Rect::new(0, 0, 0, 0).union(&Rect::new(5, 5, 2, 2)),
        Rect::new(5, 5, 2, 2)
    );
}

#[test]
fn damage_is_one_rectangle_per_drawing_command_cut_by_the_lists_clips() {
    let mut l = CommandList::new();
    l.fill(Rect::new(0, 0, 10, 10), 1).unwrap();
    l.push_clip(Rect::new(5, 5, 100, 100)).unwrap();
    l.fill(Rect::new(0, 0, 10, 10), 1).unwrap(); // cut to 5,5 5x5
    l.fill(Rect::new(0, 0, 4, 4), 1).unwrap(); // wholly outside the clip: no entry
    l.pop_clip().unwrap();
    l.fill(Rect::new(20, 20, 3, 3), 1).unwrap();
    let d = l.damage(&NoImages, &Fixed);
    assert_eq!(
        d,
        [
            Rect::new(0, 0, 10, 10),
            Rect::new(5, 5, 5, 5),
            Rect::new(20, 20, 3, 3)
        ]
    );
}

#[test]
fn damage_of_the_other_commands() {
    let mut l = CommandList::new();
    l.shadow(Rect::new(10, 10, 20, 20), 4, 3, 100, 5).unwrap();
    l.text(1, 2, 1, 0, 255, "ab").unwrap();
    l.label(1, 2, FaceId::Body, 0, 255, "abc").unwrap();
    l.blit(ImageId(9), 0, 0).unwrap(); // unknown: no entry
    l.disc((16 * 10, 16 * 10), 16 * 4, 0, 255).unwrap();
    let d = l.damage(&NoImages, &Fixed);
    assert_eq!(d.len(), 4);
    assert_eq!(d[0], Rect::new(7, 12, 26, 26));
    assert_eq!(d[1], Rect::new(1, 2, 12, 9));
    assert_eq!(d[2], Rect::new(1, 2, 18, 10));
    assert!(d[3].contains(10, 10) && d[3].contains(6, 10) && d[3].contains(14, 10));
}

/// Every id is a picture 8 by 8.
struct Eight;
impl Images for Eight {
    fn image(&self, _: ImageId) -> Option<ImageRef<'_>> {
        Some(ImageRef { px: &[0; 64], w: 8, h: 8, stride: 8 })
    }
}

#[test]
fn with_images_kept_a_small_change_over_a_picture_is_small() {
    use alloc::vec::Vec;
    let list = |w: i32| {
        let mut l = CommandList::new();
        l.blit_scaled(ImageId(1), Rect::new(0, 0, 8, 8), 0, 255).unwrap();
        l.fill(Rect::new(1, 1, w, 1), 0xFFFFFF).unwrap();
        l
    };
    let frame = |w| Frame::new(list(w), &Eight, &Fixed);
    let (a, b) = (frame(2), frame(3));
    let whole = Rect::new(0, 0, 8, 8);
    assert!(a.diff(&b).contains(&whole), "the picture is not trusted");
    let kept: Vec<Rect> = a.diff_images_kept(&b);
    assert_eq!(kept, [Rect::new(1, 1, 2, 1), Rect::new(1, 1, 3, 1)]);
    assert!(a.diff_images_kept(&frame(2)).is_empty());
}
