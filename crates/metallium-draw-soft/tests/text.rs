//! Accented letters, emoji and larger text: they draw, and inside the bounds that are measured for them. (A file of its own: the text scale is the program's.)
use metallium_draw::{CommandList, FaceId, Measure, Rect};
use metallium_draw_soft::{emoji, render, set_text_scale, SoftMeasure};
use metallium_gfx::Canvas;

struct NoImages;
impl metallium_draw::Images for NoImages {
    fn image(&self, _: metallium_draw::ImageId) -> Option<metallium_draw::ImageRef<'_>> {
        None
    }
}

fn drawn(text: &str) -> (Rect, Vec<u32>) {
    const W: usize = 600;
    let mut px = vec![0u32; W * 120];
    let mut list = CommandList::new();
    list.label(10, 10, FaceId::Body, 0xFFFFFF, 255, text).unwrap();
    {
        let mut canvas = Canvas::new(&mut px, W as i32, 120, W as i32);
        render(&list, &NoImages, &mut canvas);
    }
    let bounds = SoftMeasure.label_bounds(FaceId::Body, 10, 10, text);
    for (i, &p) in px.iter().enumerate() {
        let (x, y) = ((i % W) as i32, (i / W) as i32);
        assert!(p == 0 || bounds.contains(x, y), "{text}: ({x}, {y}) is outside {bounds:?}");
    }
    (bounds, px)
}

#[test]
fn accents_emoji_and_larger_text_draw_inside_their_bounds() {
    let (plain, _) = drawn("Hello");
    for c in "àçéñöüß€¿ÉÖ".chars() {
        assert!(drawn(&c.to_string()).1.iter().any(|&p| p != 0), "{c}");
        assert_ne!(drawn(&c.to_string()).1, drawn("?").1, "{c} has a glyph of its own");
    }
    for c in emoji::EMOJI.chars() {
        let (b, px) = drawn(&c.to_string());
        assert!(b.w > 20 && px.iter().any(|&p| p != 0), "{c}");
    }
    let (_, colour) = drawn("🔥");
    assert!(colour.iter().any(|&p| (p >> 16 & 255) > 150 && (p & 255) < 100), "in colour");
    set_text_scale(125);
    let (big, _) = drawn("Hello");
    assert!(big.w > plain.w * 6 / 5 && big.h > plain.h, "{plain:?} {big:?}");
    drawn("héllo 🙂");
}
