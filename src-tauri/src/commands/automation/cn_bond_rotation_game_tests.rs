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

#[test]
fn a_different_party_is_reported_seat_by_seat() {
    use crate::runner::{TeamCheckIssue, TeamCheckKind};
    let issue = |slot_index, kind, name: &str| TeamCheckIssue {
        slot_index: Some(slot_index),
        kind,
        grand_ce_slot: None,
        expected_name: name.into(),
        reason: "未匹配到预期对象".into(),
    };
    assert_eq!(
        differing_seats(&[
            issue(4, TeamCheckKind::Servant, "芦屋道满"),
            issue(5, TeamCheckKind::CraftEssence, "迦勒底午餐时光"),
        ]),
        "第 5 位的从者应为「芦屋道满」，第 6 位的礼装应为「迦勒底午餐时光」"
    );
}

#[test]
fn a_softer_gauge_reading_is_used_only_for_the_seats_own_card() {
    // Seat 6 on 2026-12-27 17:44. The label was misread the same way each time.
    let row = |text: &str, confidence, x: f64, y: f64| OcrFragment {
        text: text.into(),
        region: rect(x - 0.03, y - 0.01, 0.06, 0.02),
        ocr_confidence: confidence,
    };
    let rows = [row("拿绊等级10/10", 0.90, 0.594, 0.645), row("卸除", 1.0, 0.576, 0.826)];
    assert!(cards(&rows).is_empty());
    let read = cards_above(&rows, 0.80);
    assert_eq!(read.len(), 1);
    assert!(read[0].selected);
    assert_eq!((read[0].bond.level, read[0].bond.cap), (10, 10));
    assert_eq!(cards(&[row("拿绊等级10/10", 0.947, 0.594, 0.645)]).len(), 1);
    assert!(parse_gauge("从者牵绊等级10/10").is_none());
    // A gauge that does not parse stays unread, however soft the limit.
    assert!(cards_above(&[row("牵绊等级1O/10", 0.99, 0.594, 0.645)], 0.80).is_empty());
}

/// Walks a list of `rows` rows opened at `at`, and returns the offsets handed out
/// with the number of swipes made. `None` for the scroll bar of a short list.
fn walk(at: usize, last: usize, down: bool, stop: impl Fn(usize) -> bool) -> (Vec<usize>, usize) {
    const STEP: usize = 198;
    let shot = |offset: usize, n: usize| {
        page(offset, n % 2 == 0, 146 + offset * 354 / last)
    };
    let (mut now, mut swipes) = (at, 0);
    let mut walk = ListWalk::new(shot(at, 0), down);
    let mut seen = vec![at];
    while let Some(_page) = walk
        .next(&mut |down, _| {
            swipes += 1;
            now = if down { (now + STEP).min(last) } else { now.saturating_sub(STEP) };
            Ok(shot(now, swipes))
        })
        .unwrap()
    {
        seen.push(now);
        if stop(now) {
            break;
        }
    }
    (seen, swipes)
}

#[test]
fn a_candidate_below_the_own_card_is_reached_without_going_to_the_top_first() {
    let (seen, swipes) = walk(1188, 5940, true, |at| at >= 1188 + 3 * 198);
    assert_eq!(seen, [1188, 1386, 1584, 1782]);
    assert_eq!(swipes, 3);
}

#[test]
fn a_full_walk_covers_the_list_once_in_either_order() {
    for down in [true, false] {
        for at in [0, 990, 1188, 3960] {
            let (seen, swipes) = walk(at, 3960, down, |_| false);
            let mut rows: Vec<_> = seen.clone();
            rows.sort_unstable();
            rows.dedup();
            // Nothing between the ends is left out, wherever the list was opened.
            assert_eq!((rows[0], *rows.last().unwrap()), (0, 3960), "{at} {down}");
            assert!(rows.windows(2).all(|w| w[1] - w[0] <= 198), "{at} {down}: {rows:?}");
            assert!(seen.len() <= rows.len() + 3, "{at} {down}: {seen:?}");
            assert!(swipes <= 2 * 20 + 4, "{at} {down}: {swipes}");
        }
    }
}

#[test]
fn a_lost_swipe_stops_the_walk_instead_of_skipping_a_page() {
    let mut walk = ListWalk::new(page(1188, false, 250), true);
    let mut stuck = |_: bool, _: &BondPage| Ok(page(1188, true, 250));
    // The first page is offered again. A second one in the same place is an error.
    assert!(walk.next(&mut stuck).unwrap().is_some());
    assert!(walk.next(&mut stuck).is_err());
}

#[test]
fn servants_swapped_out_for_a_full_bond_are_looked_for_last() {
    let ids = [367, 320, 158, 76].map(|id| (id, None));
    let order: Vec<_> = retired_last(ids.into_iter(), &BTreeSet::from([367, 76]))
        .map(|(id, _)| id)
        .collect();
    assert_eq!(order, [320, 158, 367, 76]);
}

#[test]
fn a_list_that_never_ends_stops_after_the_limit_however_often_it_is_asked() {
    let mut walk = ListWalk::new(page(0, false, 300), true);
    let mut swipes = 0;
    let stopped = loop {
        let mut turn = |_: bool, _: &BondPage| {
            swipes += 1;
            Ok(page(swipes % 7 * 198, swipes % 2 == 0, 250 + swipes % 7 * 10))
        };
        match walk.next(&mut turn) {
            Ok(Some(_)) => {}
            other => break other,
        }
    };
    assert!(stopped.is_err());
    assert_eq!(swipes, MAX_PAGES);
}
