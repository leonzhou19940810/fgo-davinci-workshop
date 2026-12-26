use super::*;

/// A list page scrolled by `offset`, 新! labels in one of two phases.
fn page(offset: usize, blink: bool, thumb: usize) -> BondPage {
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("page.png");
    let mut data = vec![40u8; 960 * 540 * 3];
    for y in 140..540 {
        for x in 60..900 {
            let (cell, row) = (x / 16, (y + offset) / 6);
            let mut value = (cell * 7919 ^ row * 3571) % 200;
            if blink && row % 12 < 2 && cell % 5 < 2 {
                value = 200;
            }
            data[(y * 960 + x) * 3..][..3].fill(value as u8);
        }
    }
    for y in thumb..(thumb + 40).min(540) {
        data[(y * 960 + 924) * 3..][..36].fill(250);
    }
    let mut png = png::Encoder::new(std::fs::File::create(&path).unwrap(), 960, 540);
    png.set_color(png::ColorType::Rgb);
    png.set_depth(png::BitDepth::Eight);
    png.write_header().unwrap().write_image_data(&data).unwrap();
    party_page_signature(&path).unwrap()
}

#[test]
fn blinking_labels_do_not_hide_the_top_of_the_list() {
    let mut list = ListEnd::at(page(396, false, 158));
    assert!(!list.reached(page(198, true, 152), false).unwrap());
    assert!(!list.reached(page(0, false, 146), false).unwrap());
    assert!(list.reached(page(0, true, 146), false).unwrap());
}

#[test]
fn lost_swipes_in_the_middle_are_never_the_end() {
    for down in [false, true] {
        let mut list = ListEnd::at(page(396, false, 300));
        assert!(!list.reached(page(396, true, 300), down).unwrap());
        let (offset, thumb) = if down { (594, 306) } else { (198, 294) };
        assert!(!list.reached(page(offset, false, thumb), down).unwrap());
        assert!(!list.reached(page(offset, true, thumb), down).unwrap());
        assert!(list.reached(page(offset, false, thumb), down).is_err());
    }
}

#[test]
fn the_bottom_and_a_short_list_without_a_scroll_bar_end_the_search() {
    let mut list = ListEnd::at(page(396, false, 480));
    assert!(!list.reached(page(594, false, 488), true).unwrap());
    assert!(list.reached(page(594, true, 488), true).unwrap());
    let mut short = ListEnd::at(page(0, false, 540));
    assert!(!short.reached(page(0, true, 540), true).unwrap());
    assert!(short.reached(page(0, false, 540), true).unwrap());
}
