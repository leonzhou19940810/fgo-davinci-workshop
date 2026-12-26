//! Resolve a snapshot instance, then record only what the CN enhancement page proves.
use super::*;
use crate::chaldea_account::{AccountSnapshot, AccountStore, CardKind};
use crate::commands::automation::cn_nav;
use crate::commands::catalog;
use crate::screen::ServantGridFaceMatch;
use scan::{at_rest, settled_page, swipe_page, BondScan};
use std::path::PathBuf;
use tauri::Listener;

const MANUAL: &str = "请改用「记录当前强化页的从者」。";
const NO_SNAPSHOT: &str = "还没有国服账号数据。请到「迦勒底同步」导入，也可以手动记录。";
const LIST: &str = "variants.servantSelect.detect";
const MAIN: &str = "variants.main.detect";

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EnhancementChoice {
    instance_id: String,
    servant_id: u32,
    name: String,
    class_name: String,
    level: Option<u64>,
    atk: Option<u64>,
    hp: Option<u64>,
    locked: Option<bool>,
    #[serde(skip)]
    variant_key: String,
}

#[derive(serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct EnhancementChoices {
    choices: Vec<EnhancementChoice>,
    snapshot_captured_at: Option<u64>,
    reason: Option<String>,
}

fn snapshot(app: &crate::ProfileApp) -> Result<Option<AccountSnapshot>, String> {
    if *app.state::<Mutex<Server>>().lock_or_recover() != Server::Cn {
        return Err("请先切换到国服。".into());
    }
    AccountStore::new(crate::paths::profile_data_dir(app)).snapshot()
}

// Keep Lv.120 copies for the identity check even though they cannot be picked.
fn roster(snapshot: Option<&AccountSnapshot>) -> Result<EnhancementChoices, String> {
    let Some(snapshot) = snapshot.filter(|s| s.server == Server::Cn) else {
        return Ok(EnhancementChoices {
            choices: vec![],
            snapshot_captured_at: None,
            reason: Some(NO_SNAPSHOT.into()),
        });
    };
    let catalog = catalog::selectable_servants_for_server(Server::Cn)?;
    let choices = snapshot
        .cards
        .iter()
        .filter(|c| c.kind == CardKind::Servant && !c.in_storage)
        .filter_map(|card| {
            let servant = catalog.iter().find(|s| s.atlas_id == card.svt_id)?;
            Some(EnhancementChoice {
                instance_id: card.instance_id.clone(),
                servant_id: servant.id,
                name: servant
                    .name_cn_server
                    .as_ref()
                    .unwrap_or(&servant.name_cn)
                    .clone(),
                class_name: servant.class.clone(),
                level: card.level,
                atk: card.atk,
                hp: card.hp,
                locked: card.locked,
                variant_key: servant.variant_key.clone(),
            })
        })
        .collect();
    Ok(EnhancementChoices {
        choices,
        snapshot_captured_at: Some(snapshot.source.captured_at),
        reason: None,
    })
}

impl EnhancementChoice {
    fn selectable(&self) -> bool {
        self.level.is_none_or(|lv| lv < 120)
    }

    fn stats(&self) -> Option<(u64, u64, u64)> {
        Some((self.level?, self.atk?, self.hp?))
    }
}

impl EnhancementChoices {
    fn listed(mut self) -> Self {
        self.choices.retain(EnhancementChoice::selectable);
        self
    }

    fn resolve(&self, instance_id: &str) -> Result<Pick<'_>, String> {
        let card = self
            .choices
            .iter()
            .find(|c| c.instance_id == instance_id && c.selectable())
            .ok_or_else(|| {
                self.reason
                    .clone()
                    .unwrap_or_else(|| "这张卡已不在可选列表中，请重新选择。".into())
            })?;
        let copies: Vec<_> = self
            .choices
            .iter()
            .filter(|c| c.servant_id == card.servant_id)
            .collect();
        let required = if copies.len() > 1 {
            let stats = card
                .stats()
                .ok_or_else(|| format!("同名卡的等级、攻击或生命缺失。{MANUAL}"))?;
            let mut seen = std::collections::HashSet::new();
            if copies
                .iter()
                .filter_map(|c| c.stats())
                .any(|s| !seen.insert(s))
            {
                return Err(format!(
                    "有多张「{}」的等级、攻击和生命相同，无法区分。{MANUAL}",
                    card.name
                ));
            }
            // A missing field cannot distinguish a second otherwise identical copy.
            if copies.iter().any(|c| {
                c.instance_id != instance_id
                    && c.level.is_none_or(|v| v == stats.0)
                    && c.atk.is_none_or(|v| v == stats.1)
                    && c.hp.is_none_or(|v| v == stats.2)
            }) {
                return Err(format!("同名卡的数值不全，无法区分。{MANUAL}"));
            }
            Some(stats)
        } else {
            None
        };
        Ok(Pick { card, required })
    }
}

struct Pick<'a> {
    card: &'a EnhancementChoice,
    required: Option<(u64, u64, u64)>,
}

impl Pick<'_> {
    fn matches_stats(&self, reading: &TargetReading) -> bool {
        self.required.is_none_or(|expected| {
            expected == (reading.level.current.into(), reading.attack, reading.hp)
        })
    }

    fn matches_name(&self, name: &str) -> bool {
        catalog::resolve_cn_servant_identity_name(name, &[self.card.servant_id])
            == Ok(self.card.servant_id)
    }
}

#[tauri::command]
pub(crate) async fn list_cn_enhancement_choices(
    app: crate::ProfileApp,
) -> Result<EnhancementChoices, String> {
    app.state::<DeviceOperationCoordinator>().require_idle()?;
    tauri::async_runtime::spawn_blocking(move || Ok(roster(snapshot(&app)?.as_ref())?.listed()))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
pub(crate) async fn pick_cn_ember_target(
    app: crate::ProfileApp,
    instance_id: String,
) -> Result<EmberTarget, String> {
    let (selection, lease) = MenuSelection::reserve(
        || MenuSelection::read(&app),
        || {
            app.state::<DeviceOperationCoordinator>()
                .reserve(DeviceOperation::NavigateMenus)
        },
    )?;
    let window = app.window().ok_or("当前账号窗口已关闭")?;
    let cancellation = lease.cancellation();
    let listener = window.listen("cancel-cn-ember-pick", move |_| cancellation.cancel());
    let result = tauri::async_runtime::spawn_blocking(move || {
        let roster = roster(snapshot(&app)?.as_ref())?;
        let pick = roster.resolve(&instance_id)?;
        let target = catalog::load_enhancement_target(&app, &pick.card.variant_key)?;
        lease.cancellation().check()?;
        // The same navigation as open_cn_servant_enhancement, retaining its lease
        // across arrival, all candidate reads and the final manual-format capture.
        navigate(
            app,
            selection.serial,
            lease,
            Destination::Servant,
            |cv, frame, device, cancel| {
                let game = Selector {
                    frame,
                    device,
                    cancel,
                    faces: &target.face_template_paths,
                };
                let recorded = game.pick(cv, &pick);
                cancel.check()?;
                recorded
            },
        )
    })
    .await;
    window.unlisten(listener);
    result.map_err(|e| e.to_string())?
}

// Scores fluctuate between frames and between copies. Traverse in screen order
// instead, excluding the part of the previous row that survived the swipe.
fn ordered_faces(matches: &[ServantGridFaceMatch]) -> Vec<Point> {
    let mut points: Vec<_> = matches
        .iter()
        .filter(|m| {
            m.found
                && m.score >= 0.90
                && (49. / 960. ..749. / 960.).contains(&m.x)
                && (136. / 540. ..536. / 540.).contains(&m.y)
        })
        .map(|m| Point::new(m.x, m.y))
        .collect();
    points.sort_by(|a, b| a.y.total_cmp(&b.y));
    let mut rest = points.as_mut_slice();
    while let Some(first) = rest.first() {
        let len = rest.partition_point(|p| p.y - first.y < 0.04);
        let (row, tail) = rest.split_at_mut(len);
        row.sort_by(|a, b| a.x.total_cmp(&b.x));
        rest = tail;
    }
    points
}

fn next_face(
    previous: &[Point],
    shift: usize,
    visible: &[Point],
    skip: &mut usize,
) -> Option<Point> {
    for &point in visible {
        if previous
            .iter()
            .any(|p| at_rest(Point::new(p.x, p.y - shift as f64 / 540.), point))
        {
            continue;
        }
        if *skip == 0 {
            return Some(point);
        }
        *skip -= 1;
    }
    None
}

/// Whether a card comes no later in the list than the one marked 卸除, whose button
/// lies on its lower half.
fn up_to_marked(face: &Point, mark: Point) -> bool {
    let below = mark.y - face.y;
    below >= 0.13 || (below >= 0. && face.x <= mark.x + 0.04)
}

#[derive(Clone, Copy, PartialEq)]
enum Search {
    /// Takes the servant wherever it first shows. For one with a single copy.
    OnSight,
    /// From the top in list order, passing over this many faces.
    FromTop(usize),
    /// On from the card that was just tried. The number is as above, in case the list
    /// does not show that card.
    Onward(usize),
}

struct Selector<'a> {
    frame: &'a Path,
    device: &'a adb::Adb,
    cancel: &'a OperationCancellation,
    faces: &'a [PathBuf],
}

impl Selector<'_> {
    fn tap(&self, cv: &mut SidecarClient, point: Point) -> Result<(), String> {
        let size = cn_nav::input_size_for_frame(self.device, self.frame)?;
        self.cancel.check()?;
        crate::touch::tap_humanized_with_cv(self.device, cv, size, point)
    }

    fn require_list(&self, cv: &mut SidecarClient) -> Result<(), String> {
        self.cancel.check()?;
        for key in ["detect", LIST] {
            if !cv
                .find_element_by_name(Some(self.frame), "ServantEnhancement", key)?
                .found
            {
                return Err("从者列表已变化，请重新选择。".into());
            }
        }
        Ok(())
    }

    fn open_list(&self, cv: &mut SidecarClient) -> Result<(), String> {
        // Navigation can arrive on a frozen stream frame without writing a PNG.
        // Menu reads the file header during construction.
        cn_nav::capture_fresh_frame(cv, self.device, self.frame, self.cancel)?;
        let mut m = Menu::new(cv, self.frame, self.device, self.cancel)?;
        if m.find("detect")?.is_none() {
            return Err("请回到国服从者强化页后重试。".into());
        }
        // The tray is hidden if the user has already opened the selector.
        if m.find(LIST)?.is_some() {
            m.follow("closeTargetList", MAIN)?;
        }
        if m.find("detect")?.is_none() || m.find(MAIN)?.is_none() {
            return Err("请回到国服从者强化页后重试。".into());
        }
        let selected = m.find("targetSelected")?;
        if m.cards("tray")?.empty != Some(20) {
            return Err("强化素材栏里已有素材，请先在游戏里点「清除」。".into());
        }
        if selected.is_some() {
            return m.follow("targetSelected", LIST);
        }
        self.tap(cv, Point::new(0.15, 0.53))?;
        Menu::new(cv, self.frame, self.device, self.cancel)?.wait(LIST, 6)?;
        Ok(())
    }

    fn faces(&self, cv: &mut SidecarClient) -> Result<Vec<Point>, String> {
        self.cancel.check()?;
        let hits = cv.find_cn_servant_faces(self.frame, self.faces, false)?;
        Ok(ordered_faces(&hits.matches))
    }

    // Reopening the selector can recenter it on the selected card. Recount
    // from the top rather than reusing coordinates from an earlier selection.
    fn select(&self, cv: &mut SidecarClient, search: Search) -> Result<bool, String> {
        let mut skip = match search {
            Search::OnSight => 0,
            Search::FromTop(tried) | Search::Onward(tried) => tried,
        };
        let mut resume = matches!(search, Search::Onward(_));
        let mut scan = BondScan::default();
        let mut previous = Vec::new();
        for _ in 0..400 {
            let page = settled_page(
                || {
                    cn_nav::capture_fresh_frame(cv, self.device, self.frame, self.cancel)?;
                    list_page_signature(self.frame)
                },
                || self.cancel.wait(Duration::from_millis(90)),
            )?;
            self.require_list(cv)?;
            let shift = if previous.is_empty() {
                0
            } else {
                scan.previous.as_ref().map_or(0, |p| p.shift_to(&page))
            };
            if scan
                .arrive(page)
                .map_err(|_| "从者列表未能翻页，请重试。")?
            {
                return Ok(false);
            }
            if std::mem::take(&mut resume) {
                if let Some(mark) = label(cv, self.frame, "卸除")? {
                    previous = self.faces(cv)?;
                    previous.retain(|face| up_to_marked(face, mark));
                    skip = 0;
                    scan.going_down = true;
                }
            }
            if scan.going_down || search == Search::OnSight {
                let visible = self.faces(cv)?;
                let mut remaining = skip;
                if let Some(first) = next_face(&previous, shift, &visible, &mut remaining) {
                    let selected = label(cv, self.frame, "卸除")?;
                    cn_nav::capture_fresh_frame(cv, self.device, self.frame, self.cancel)?;
                    self.require_list(cv)?;
                    let Some(point) = self.faces(cv)?.into_iter().find(|p| at_rest(first, *p))
                    else {
                        continue;
                    };
                    // Tapping the current card would remove it.
                    if selected.is_some_and(|p| {
                        (p.x - point.x).abs() < 0.04 && (0. ..0.13).contains(&(p.y - point.y))
                    }) {
                        Menu::new(cv, self.frame, self.device, self.cancel)?
                            .follow("closeTargetList", MAIN)?;
                    } else {
                        self.tap(cv, point)?;
                        let mut m = Menu::new(cv, self.frame, self.device, self.cancel)?;
                        if m.wait(MAIN, 3).is_err() {
                            m.refresh()?;
                            if m.find(LIST)?.is_some() {
                                m.tap(point)?;
                            }
                            m.wait(MAIN, 6)?;
                        }
                    }
                    Menu::new(cv, self.frame, self.device, self.cancel)?.clear_autofill(|| false)?;
                    return Ok(true);
                }
                skip = remaining;
                previous = visible;
            }
            swipe_page(cv, self.frame, self.device, self.cancel, scan.going_down)?;
        }
        Ok(false)
    }

    fn pick(&self, cv: &mut SidecarClient, pick: &Pick<'_>) -> Result<EmberTarget, String> {
        self.open_list(cv)?;
        show_large_cards(cv, self.frame, self.device, self.cancel)?;
        let mut search = match pick.required {
            None => Search::OnSight,
            Some(_) => Search::FromTop(0),
        };
        while self.select(cv, search)? {
            let reading = settled_target(cv, self.frame, self.device, self.cancel)?;
            if pick.matches_stats(&reading) {
                let target = capture_target(cv, self.frame, self.device, self.cancel, reading)?;
                if pick.matches_name(&target.servant) {
                    return Ok(target);
                }
            }
            search = match search {
                Search::OnSight => Search::FromTop(0),
                Search::FromTop(tried) | Search::Onward(tried) => Search::Onward(tried + 1),
            };
            self.open_list(cv)?;
        }
        Err(format!(
            "在当前列表里没找到与「{}」相符的卡。请核对筛选条件，等级已到最大的卡不能选。{MANUAL}",
            pick.card.name
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::chaldea_account::{CardCatalogEntry, ImportMetadata};
    use serde_json::json;

    fn account() -> AccountSnapshot {
        let temp = tempfile::tempdir().unwrap();
        let mut catalog = catalog::account_catalog(Server::Cn).unwrap();
        catalog.cards.insert(
            9707100,
            CardCatalogEntry {
                kind: CardKind::Ember,
                name: "种火".into(),
                collection_no: None,
            },
        );
        AccountStore::new(temp.path().into()).import_snapshot(
            &json!({"cache":{"replaced":{
                "userGame":[{"userId":"900001"}],
                "userSvt":[
                    {"id":"900719925474099312345","svtId":100100,"lv":90,"atk":4000,"hp":5000,"isLock":true},
                    {"id":"11","svtId":100100,"lv":119,"atk":4100,"hp":5000,"isLock":false},
                    {"id":"12","svtId":800100,"lv":120},
                    {"id":"13","svtId":9400010,"lv":1},
                    {"id":"14","svtId":9707100,"lv":1},
                    {"id":"15","svtId":9999999,"lv":1}
                ],
                "userSvtStorage":[{"id":"16","svtId":100100,"lv":90,"atk":4000,"hp":5000}]
            }}}).to_string(),
            Server::Cn, ImportMetadata { capture_id: "test".into(), captured_at: 1234 }, &catalog
        ).unwrap()
    }

    fn reading(current: u32, attack: u64, hp: u64) -> TargetReading {
        TargetReading {
            level: SelectedServantLevel {
                current,
                cap: 120,
                remaining: Some(123),
                name: None,
                ember_class: None,
            },
            portrait: vec![1; 360],
            attack,
            hp,
        }
    }

    #[test]
    fn lists_individual_bag_servants_by_atlas_mapping_with_no_inferred_level_cap() {
        let snapshot = account();
        let all = roster(Some(&snapshot)).unwrap();
        for id in ["12", "13", "14", "15", "16", "unknown"] {
            assert!(all.resolve(id).is_err());
        }
        let listed = all.listed();
        assert_eq!(listed.choices.len(), 2);
        let card = listed.choices.iter().find(|c| c.level == Some(90)).unwrap();
        assert_eq!(
            serde_json::to_value(card).unwrap(),
            json!({
                "instanceId":"900719925474099312345","servantId":2,"name":"阿尔托莉雅·潘德拉贡",
                "className":"Saber","level":90,"atk":4000,"hp":5000,"locked":true
            })
        );
        assert_eq!(listed.snapshot_captured_at, Some(1234));
        assert_eq!(
            listed
                .choices
                .iter()
                .find(|c| c.instance_id == "11")
                .unwrap()
                .locked,
            Some(false)
        );
    }

    #[test]
    fn no_cn_snapshot_is_an_empty_list_with_an_import_hint() {
        let mut jp = account();
        jp.server = Server::Jp;
        for snapshot in [None, Some(&jp)] {
            let list = roster(snapshot).unwrap().listed();
            assert!(list.choices.is_empty());
            assert!(list.snapshot_captured_at.is_none());
            assert!(list.reason.unwrap().contains("迦勒底同步"));
        }
    }

    #[test]
    fn only_one_in_bag_can_change_stats_but_not_identity() {
        let mut snapshot = account();
        snapshot.cards.retain(|c| c.instance_id != "11");
        let all = roster(Some(&snapshot)).unwrap();
        let pick = all.resolve("900719925474099312345").unwrap();
        assert!(pick.matches_name("阿尔托莉雅·潘德拉贡"));
        assert!(!pick.matches_name("玛修·基列莱特"));
        assert!(!pick.matches_name(""));
        assert!(pick.matches_stats(&reading(99, 4200, 5300)));
    }

    #[test]
    fn copies_require_all_three_numbers_even_if_the_other_copy_is_level_120() {
        let mut snapshot = account();
        for other_level in [119, 120] {
            snapshot
                .cards
                .iter_mut()
                .find(|c| c.instance_id == "11")
                .unwrap()
                .level = Some(other_level);
            let all = roster(Some(&snapshot)).unwrap();
            let pick = all.resolve("900719925474099312345").unwrap();
            assert!(!pick.matches_stats(&reading(91, 4000, 5000)));
            assert!(!pick.matches_stats(&reading(90, 4001, 5000)));
            assert!(!pick.matches_stats(&reading(90, 4000, 5001)));
            assert!(pick.matches_stats(&reading(90, 4000, 5000)));
        }
    }

    #[test]
    fn identical_or_missing_copy_stats_refuse_to_guess_even_with_different_locks() {
        let mut snapshot = account();
        for atk in [Some(4000), None] {
            let other = snapshot
                .cards
                .iter_mut()
                .find(|c| c.instance_id == "11")
                .unwrap();
            other.level = Some(90);
            other.atk = atk;
            let all = roster(Some(&snapshot)).unwrap();
            for instance in ["11", "900719925474099312345"] {
                assert!(all
                    .resolve(instance)
                    .err()
                    .unwrap()
                    .contains("记录当前强化页的从者"));
            }
        }
    }

    #[test]
    fn the_search_goes_on_after_the_card_that_was_tried() {
        // Large cards: the button is about 0.09 below the face, rows are 0.265 apart.
        let mark = Point::new(0.42, 0.60);
        let tried = |x, y| up_to_marked(&Point::new(x, y), mark);
        assert!(tried(0.42, 0.51));
        assert!(tried(0.12, 0.51) && tried(0.72, 0.245));
        assert!(!tried(0.57, 0.51) && !tried(0.12, 0.775) && !tried(0.42, 0.775));
    }

    #[test]
    fn search_uses_row_order_not_score_and_skips_tried_faces_and_scroll_overlap() {
        let face = |x, y, score, found| {
            serde_json::from_value(json!({
                "template":"face", "templatePath":"face", "found":found, "score":score, "x":x, "y":y
            }))
            .unwrap()
        };
        let page = ordered_faces(&[
            face(0.4, 0.40, 0.99, true),
            face(0.2, 0.401, 0.91, true),
            face(0.6, 0.80, 0.97, true),
            face(0.2, 0.80, 0.7, true),
            face(0.3, 0.80, 0.99, false),
            face(0.93, 0.89, 0.99, true),
        ]);
        assert_eq!(page.len(), 3);
        assert_eq!(
            next_face(&[], 0, &page, &mut 0),
            Some(Point::new(0.2, 0.401))
        );
        assert_eq!(
            next_face(&[], 0, &page, &mut 1),
            Some(Point::new(0.4, 0.40))
        );
        let mut skip = 3;
        assert_eq!(next_face(&[], 0, &page, &mut skip), None);
        let next = [Point::new(0.6, 0.40), Point::new(0.6, 0.71)];
        assert_eq!(next_face(&page, 216, &next, &mut skip), Some(next[1]));
        assert_eq!(next_face(&next, 0, &next, &mut skip), None);
    }
}
