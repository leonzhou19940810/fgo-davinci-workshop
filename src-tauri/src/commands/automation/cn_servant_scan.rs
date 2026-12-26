//! Shared pagination and motion checks for the CN servant selectors.
use super::{adb, BondPage, OperationCancellation, Path, Point, SidecarClient};
use crate::commands::automation::cn_nav;
use std::time::Duration;

/// Goes to the top of the list, then down to its end.
#[derive(Default)]
pub(crate) struct BondScan {
    pub(crate) going_down: bool,
    pub(super) previous: Option<BondPage>,
    stationary: u8,
    seen_thumb: bool,
}

impl BondScan {
    /// True once the end was reached after starting from the top. A missed swipe
    /// in the middle of a long list is not an end. Without a rail (short list),
    /// the list has to stand still twice.
    pub(crate) fn arrive(&mut self, page: BondPage) -> Result<bool, String> {
        self.seen_thumb |= page.has_thumb();
        let Some(prior) = self.previous.replace(page) else {
            return Ok(false);
        };
        let current = self.previous.as_ref().unwrap();
        if prior.moved(current, self.going_down) {
            self.stationary = 0;
            return Ok(false);
        }
        self.stationary += 1;
        if !current.at_edge(self.going_down) {
            if self.stationary < 2 {
                return Ok(false);
            }
            if self.seen_thumb {
                return Err("梦火列表未到边界且滑动未生效，请核对画面后重试".into());
            }
        }
        self.stationary = 0;
        Ok(std::mem::replace(&mut self.going_down, true))
    }
}

/// The button at the lower left cycles through three card sizes and returns the
/// list to its top. Large cards are read most reliably. An unreadable button or
/// one that does not react is no reason to stop here. `tiles` takes a new frame each
/// time: a list that is still fading in shows no readable button yet.
pub(crate) const CARD_SIZE_BUTTON: Point = Point::new(44. / 1920., 1014. / 1080.);

pub(crate) fn at_rest(first: Point, now: Point) -> bool {
    (first.x - now.x).abs() <= 0.004 && (first.y - now.y).abs() <= 0.004
}

pub(crate) fn use_large_cards<C>(
    game: &mut C,
    mut tiles: impl FnMut(&mut C) -> Result<Option<usize>, String>,
    mut press: impl FnMut(&mut C) -> Result<(), String>,
    mut wait: impl FnMut(),
) -> Result<(), String> {
    for _ in 0..3 {
        let mut size = tiles(game)?;
        for _ in 0..5 {
            if size.is_some() {
                break;
            }
            wait();
            size = tiles(game)?;
        }
        // The search that follows takes its own frame and reports a lost page,
        // so a failed tap only means that the size stays as it is.
        if !matches!(size, Some(3 | 4)) || press(game).is_err() {
            break;
        }
    }
    Ok(())
}

/// Pulled past either end, the list springs back for about 0.6 seconds. A page
/// read meanwhile makes the next one appear to move against the swipe.
pub(crate) fn settled_page(
    mut read: impl FnMut() -> Result<BondPage, String>,
    mut wait: impl FnMut(),
) -> Result<BondPage, String> {
    let mut page = read()?;
    for _ in 0..12 {
        wait();
        let next = read()?;
        let settled = page.same_position(&next);
        page = next;
        if settled {
            break;
        }
    }
    Ok(page)
}

pub(crate) fn swipe_page(
    cv: &mut SidecarClient,
    frame: &Path,
    device: &adb::Adb,
    cancel: &OperationCancellation,
    going_down: bool,
) -> Result<(), String> {
    let (w, h) = cn_nav::input_size_for_frame(device, frame)?;
    cancel.check()?;
    // 227 px on a 540 px viewport leaves 173 px overlap.
    // Hold before lift to avoid inertial flings, then get a
    // fresh frame. No second 450 ms sleep or blind scroll.
    let top = Point::new(0.45, 0.36).to_physical(w, h);
    let bottom = Point::new(0.45, 0.78).to_physical(w, h);
    let (from, to) = if going_down {
        (bottom, top)
    } else {
        (top, bottom)
    };
    crate::touch::swipe_settled_with_cv(device, cv, (w, h), from, to, 300, 240)?;
    cancel.wait(Duration::from_millis(160));
    Ok(())
}
