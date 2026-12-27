use super::*;
use crate::commands::catalog::servants::ServantNameAlias;

fn servant(id: u32, atlas_id: u32, name: &str, aliases: &[&str]) -> ServantInfo {
    ServantInfo {
        id,
        atlas_id,
        servant_type: "normal".into(),
        variant_key: format!("{id}:1"),
        face_id: None,
        portrait_ids: Vec::new(),
        recognition_names_cn: vec![name.into()],
        recognition_names_jp: Vec::new(),
        recognition_names_tw: Vec::new(),
        recognition_np_names_cn: Vec::new(),
        recognition_np_names_jp: Vec::new(),
        recognition_np_names_tw: Vec::new(),
        name_cn: name.into(),
        name_cn_server: None,
        name_tw: None,
        name_jp: String::new(),
        name_en: String::new(),
        name_other: None,
        over_write_servant_names: aliases
            .iter()
            .enumerate()
            .map(|(i, name)| ServantNameAlias {
                ids: vec![i as u32 + 2],
                name_jp: None,
                name_cn: Some((*name).into()),
                name_tw: None,
            })
            .collect(),
        class: "Caster".into(),
        rarity: 5,
        noble_phantasm_name: None,
        noble_phantasm_card: None,
    }
}

fn aesc_and_morgan() -> Vec<ServantInfo> {
    vec![
        servant(385, 505300, "雨之魔女梣", &["救世主梣", "水妃摩根"]),
        servant(309, 704000, "摩根", &[]),
    ]
}

#[test]
fn cn_bond_identity_accepts_all_aesc_ascensions_and_observed_short_name() {
    // Mooncell No.385 lists all four names; the CN dreamfire preview shows
    // 梣 while the bond-up screen shows 水妃摩根.
    let index = cn_identity_names_from_servants(&aesc_and_morgan());
    let names = &index[&385];
    for name in ["雨之魔女梣", "救世主梣", "水妃摩根", "梣"] {
        assert!(names.iter().any(|n| n == name), "missing {name}");
        assert_eq!(
            resolve_cn_identity_name_in(&index, name, &[309, 385]).unwrap(),
            385
        );
    }
    assert_eq!(
        resolve_cn_identity_name_in(&index, "摩根", &[309, 385]).unwrap(),
        309
    );
    assert!(resolve_cn_identity_name_in(&index, "摩根", &[385]).is_err());
    assert!(resolve_cn_identity_name_in(&index, "水妃摩根", &[309]).is_err());
    assert!(!index[&309].iter().any(|n| n == "梣"));
}

#[test]
fn cn_bond_identity_does_not_expand_support_variant_names() {
    let servants = aesc_and_morgan();
    let index = cn_identity_names_from_servants(&servants);
    assert_eq!(
        localized_variant_names(&servants[0], Server::Cn),
        vec!["雨之魔女梣"]
    );
    assert!(index[&385].iter().any(|name| name == "梣"));
}

#[test]
fn cn_bond_identity_combines_catalog_variants_and_server_names_by_id_only() {
    let first = servant(42, 123400, "第一灵基", &["第二灵基"]);
    let mut third = servant(42, 123400, "第三灵基", &[]);
    third.variant_key = "42:2".into();
    third.name_cn_server = Some("国服第三灵基".into());
    let other = servant(43, 234500, "其他从者", &[]);
    let names = cn_identity_names_from_servants(&[first, third, other]);
    for name in ["第一灵基", "第二灵基", "第三灵基", "国服第三灵基"] {
        assert_eq!(
            resolve_cn_identity_name_in(&names, name, &[42, 43]).unwrap(),
            42
        );
    }
    assert!(resolve_cn_identity_name_in(&names, "其他从者", &[42]).is_err());
}

#[test]
fn cn_bond_identity_does_not_apply_supplement_to_missing_or_wrong_atlas_identity() {
    let wrong = cn_identity_names_from_servants(&[servant(385, 704000, "其他从者", &[])]);
    assert!(!wrong[&385].iter().any(|name| name == "梣"));
    assert!(!cn_identity_names_from_servants(&[]).contains_key(&385));
}

#[test]
fn cn_bond_identity_rejects_unknown_substrings_empty_scope_and_ambiguous_ids() {
    let names = HashMap::from([
        (1, vec!["女王".into(), "谜之女主角X".into()]),
        (2, vec!["女王".into(), "谜之女主角XX".into()]),
    ]);
    assert!(resolve_cn_identity_name_in(&names, "未知女王", &[1, 2]).is_err());
    assert!(resolve_cn_identity_name_in(&names, "女王", &[1, 2]).is_err());
    assert!(resolve_cn_identity_name_in(&names, "女王", &[]).is_err());
    assert!(resolve_cn_identity_name_in(&names, "", &[1]).is_err());
    assert!(resolve_cn_identity_name_in(&names, "女王", &[3]).is_err());
    assert_eq!(
        resolve_cn_identity_name_in(&names, "女王", &[1, 1]).unwrap(),
        1
    );
    assert_eq!(
        resolve_cn_identity_name_in(&names, "谜之女主角X", &[1, 2]).unwrap(),
        1
    );
    assert_eq!(
        resolve_cn_identity_name_in(&names, "谜之女主角ＸＸ", &[1, 2]).unwrap(),
        2
    );
}

#[test]
fn a_dash_read_as_a_character_still_names_the_same_servant() {
    let names = HashMap::from([
        (444, vec!["Ｕ－奥尔加玛丽".to_owned(), "奥尔加玛丽·阿尼姆斯菲亚".to_owned()]),
        (310, vec!["巴格斯特".to_owned(), "妖精骑士高文".to_owned()]),
        (391, vec!["ＵＤＫ－巴格斯特".to_owned(), "巴格斯特".to_owned()]),
        (72, vec!["一一".to_owned()]),
    ]);
    let find = |name: &str, ids: &[u32]| resolve_cn_identity_name_in(&names, name, ids);
    // Both ascension names of the servant that stopped a run on 2026-12-27.
    for name in ["U-奥尔加玛丽", "U－奥尔加玛丽", "U一奥尔加玛丽", "奥尔加玛丽·阿尼姆斯菲亚"] {
        assert_eq!(find(name, &[444, 310]), Ok(444), "{name}");
    }
    // Part of a name is still not enough, and equal names stay ambiguous.
    assert!(find("奥尔加玛丽", &[444]).is_err());
    assert!(find("一奥尔加玛丽", &[444]).is_err());
    assert!(find("巴格斯特", &[310, 391]).is_err());
    assert_eq!(find("UDK一巴格斯特", &[310, 391]), Ok(391));
}
