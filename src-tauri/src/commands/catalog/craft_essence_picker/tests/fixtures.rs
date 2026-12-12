// Fixtures: kept in the parent test module to preserve test names and access.

fn texts(data: &CraftEssencePickerData, id: u32) -> Vec<&str> {
    data.bonus_details
        .get(&id)
        .into_iter()
        .flatten()
        .map(|d| d.text.as_str())
        .collect()
}

fn fixture() -> (tempfile::TempDir, Source) {
    let temp = tempfile::tempdir().unwrap();
    let ces = temp.path().join("ces");
    let summaries = temp.path().join("summaries");
    fs::create_dir_all(&ces).unwrap();
    fs::create_dir_all(&summaries).unwrap();
    fs::write(summaries.join("craft_essences.json"), "[]").unwrap();
    fs::write(
        summaries.join("events.json"),
        json!({"events": [
            {"id":1,"JP":{"startedAt":0,"endedAt":100,"finishedAt":999}},
            {"id":2,"JP":{"startedAt":100,"endedAt":110}},
            {"id":3,"JP":{"startedAt":110,"endedAt":120}},
            {"id":4,"CN":{"startedAt":100,"endedAt":110}}
        ]})
        .to_string(),
    )
    .unwrap();
    let icons = temp.path().join("icons/items");
    fs::create_dir_all(&icons).unwrap();
    for file in ["1.png", "2.png", "3.png"] {
        fs::write(icons.join(file), "test image").unwrap();
    }
    fs::write(
        summaries.join("event_items.json"),
        json!({"items":[
            {"name":"武藏乌冬", "nameCN":null, "icon":"icons/items/1.png"},
            {"name":"复刻道具", "nameCN":null, "icon":"icons/items/2.png"},
            {"name":"CN item", "nameCN":"国服道具", "icon":"icons/items/3.png"}
        ]})
        .to_string(),
    )
    .unwrap();
    let source = Source {
        ces: Some(ces),
        icons: Some(icons),
        version: Some(1),
        summaries: Some(summaries),
    };
    write_ce(
        &source,
        9001,
        json!({"eventBonuses":[
        {"eventId":1,"type":"dropCount","flat":1,"group":{"icon":"https://static.atlasacademy.io/JP/Items/1.png"}},
        {"eventId":2,"type":"dropCount","flat":1,"group":{"icon":"https://static.atlasacademy.io/JP/Items/1.png"}},
        {"eventId":2,"type":"dropCount","flat":2,"limitBreak":4,"group":{"icon":"https://static.atlasacademy.io/JP/Items/1.png"}},
        {"eventId":3,"type":"dropCount","flat":1,"group":{"icon":"https://static.atlasacademy.io/JP/Items/2.png"}}
    ], "bondBonuses":[{"detail":"牵绊 +5%", "values":[{"percent":5}]}]}),
    );
    write_ce(
        &source,
        9002,
        json!({"eventBonuses":[{"eventId":2,"type":"damage","percent":100}]}),
    );
    write_ce(
        &source,
        9003,
        json!({"bondBonuses":[{"detail":"有条件牵绊 +8%", "values":[{"percent":8}]}]}),
    );
    write_ce(&source, 9004, json!({"bondEquipOwner":100100}));
    (temp, source)
}

fn write_ce(source: &Source, id: u32, extra: serde_json::Value) {
    write_region(source, id, Server::Jp, extra);
}

fn write_region(source: &Source, id: u32, server: Server, extra: serde_json::Value) {
    let path = source
        .summaries
        .as_ref()
        .unwrap()
        .join("craft_essences.json");
    let mut ces: Vec<serde_json::Value> = read_json(&path).unwrap();
    let pos = ces.iter().position(|ce| ce["collectionNo"] == id).unwrap_or_else(|| {
        ces.push(json!({"collectionNo":id,"name":format!("礼装 {id}"),"rarity":5,"flag":"normal","regions":{}}));
        ces.len() - 1
    });
    let ce = &mut ces[pos];
    for key in ["name", "rarity", "flag", "flags"] {
        if let Some(value) = extra.get(key) {
            ce[key] = value.clone();
        }
    }
    ce["regions"][server.to_string()] = extra;
    fs::write(path, serde_json::to_vec(&ces).unwrap()).unwrap();
}

fn write_detail(source: &Source, id: u32, server: Server, detail: serde_json::Value) -> PathBuf {
    let dir = source.ces.as_ref().unwrap().join(id.to_string());
    fs::create_dir_all(&dir).unwrap();
    let path = dir.join(match server {
        Server::Jp => "craft-essence.json",
        Server::Cn => "craft-essence-cn.json",
        Server::Tw => panic!("this fixture only writes the shared JP/CN details"),
    });
    fs::write(&path, detail.to_string()).unwrap();
    path
}
