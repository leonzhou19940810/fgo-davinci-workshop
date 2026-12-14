//! Small, read-only resource projection of the current profile's login snapshot.
//! IDs follow the installed Atlas CN/JP item metadata, never localized names.
use super::{AccountItem, MasterInfo, SyncSource};
use crate::Server;
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) enum ResourceSnapshotStatus {
    Available,
    NotSynced,
    ServerMismatch,
}

#[derive(Clone, Debug, Default, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ResourceQuantities {
    pub gold: Option<u64>,
    pub silver: Option<u64>,
    pub blue: Option<u64>,
    pub copper: Option<u64>,
    pub saint_quartz: Option<u64>,
    pub storm_pods: Option<u64>,
    pub mana_prisms: Option<u64>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct AccountResourceCounts {
    pub status: ResourceSnapshotStatus,
    /// The requested/current profile server, never another profile's identity.
    pub server: Server,
    /// Epoch milliseconds. These describe saved snapshots, not live balances.
    pub captured_at: Option<u64>,
    pub synced_at: Option<u64>,
    pub items_captured_at: Option<u64>,
    pub master_captured_at: Option<u64>,
    pub counts: ResourceQuantities,
}

impl AccountResourceCounts {
    pub(super) fn unavailable(server: Server, status: ResourceSnapshotStatus) -> Self {
        Self {
            status,
            server,
            captured_at: None,
            synced_at: None,
            items_captured_at: None,
            master_captured_at: None,
            counts: ResourceQuantities::default(),
        }
    }

    pub(super) fn from_snapshot(
        server: Server,
        source: &SyncSource,
        items_captured_at: Option<u64>,
        master_captured_at: Option<u64>,
        master: &MasterInfo,
        items: &[AccountItem],
    ) -> Self {
        let quantity = |id| {
            // A missing row is unknown, even in a complete table. Never invent 0.
            items
                .iter()
                .find(|item| item.item_id == id)
                .and_then(|item| item.quantity)
        };
        // userGame.stone is the total; freeStone + chargeStone are its parts.
        // Item IDs 11/16 are fragments and must not be counted as quartz.
        // Partial imports merge fields. If only the total or only its parts were
        // updated, disagreement means unknown rather than choosing a stale side.
        let saint_quartz = match (master.free_stone, master.paid_stone) {
            (Some(free), Some(paid)) => free
                .checked_add(paid)
                .filter(|sum| master.stone.is_none_or(|total| *sum == total)),
            _ => master.stone,
        };
        Self {
            status: ResourceSnapshotStatus::Available,
            server,
            captured_at: Some(source.captured_at),
            synced_at: Some(source.synced_at),
            items_captured_at,
            master_captured_at,
            counts: ResourceQuantities {
                gold: quantity(100),
                silver: quantity(101),
                blue: quantity(104),
                copper: quantity(102),
                saint_quartz,
                storm_pods: quantity(49),
                mana_prisms: master.mana,
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn project(master: MasterInfo, items: Vec<AccountItem>) -> AccountResourceCounts {
        AccountResourceCounts::from_snapshot(
            Server::Cn,
            &SyncSource {
                capture_id: "synthetic".into(),
                captured_at: 2000,
                synced_at: 2100,
                captured_at_trusted: true,
            },
            Some(1000),
            Some(2000),
            &master,
            &items,
        )
    }
    fn item(id: u32, count: Option<u64>) -> AccountItem {
        AccountItem {
            item_id: id,
            name: Some("任意名称不参与匹配".into()),
            quantity: count,
        }
    }

    #[test]
    fn standard_ids_keep_zero_distinct_from_missing_or_unknown() {
        let view = project(
            MasterInfo::default(),
            vec![
                item(100, Some(7)),
                item(101, Some(0)),
                item(104, Some(9)),
                item(102, None),
                item(49, Some(4)),
                item(9999, Some(50)),
            ],
        );
        assert_eq!(view.counts.gold, Some(7));
        assert_eq!(view.counts.silver, Some(0));
        assert_eq!(view.counts.blue, Some(9));
        assert_eq!(view.counts.copper, None);
        assert_eq!(view.counts.storm_pods, Some(4));
        assert_eq!(view.counts.saint_quartz, None);
        assert_eq!(view.counts.mana_prisms, None);
        assert_eq!(project(MasterInfo::default(), vec![]).counts.gold, None);
    }

    #[test]
    fn quartz_parts_are_not_added_to_total_or_fragments() {
        let view = project(
            MasterInfo {
                free_stone: Some(12),
                paid_stone: Some(3),
                stone: Some(15),
                mana: Some(80),
                ..Default::default()
            },
            vec![item(11, Some(90)), item(16, Some(60)), item(2, Some(15))],
        );
        assert_eq!(view.counts.saint_quartz, Some(15));
        assert_eq!(view.counts.mana_prisms, Some(80));
    }

    #[test]
    fn quartz_total_can_be_used_without_complete_parts_but_partial_parts_are_unknown() {
        assert_eq!(
            project(
                MasterInfo {
                    stone: Some(0),
                    ..Default::default()
                },
                vec![]
            )
            .counts
            .saint_quartz,
            Some(0)
        );
        assert_eq!(
            project(
                MasterInfo {
                    free_stone: Some(3),
                    ..Default::default()
                },
                vec![]
            )
            .counts
            .saint_quartz,
            None
        );
        assert_eq!(
            project(
                MasterInfo {
                    free_stone: Some(u64::MAX),
                    paid_stone: Some(1),
                    ..Default::default()
                },
                vec![]
            )
            .counts
            .saint_quartz,
            None
        );
    }

    #[test]
    fn timestamps_are_retained_without_relabeling_old_items_as_new() {
        let view = project(MasterInfo::default(), vec![]);
        assert_eq!(view.captured_at, Some(2000));
        assert_eq!(view.synced_at, Some(2100));
        assert_eq!(view.items_captured_at, Some(1000));
        assert_eq!(view.master_captured_at, Some(2000));
        let json = serde_json::to_value(view).unwrap();
        assert_eq!(json["status"], "available");
        assert!(json["counts"]["saintQuartz"].is_null());
        assert!(json.get("accountId").is_none());
        assert!(json.get("captureId").is_none());
    }
}
