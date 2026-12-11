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
