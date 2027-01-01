use super::*;
use serde_json::json;
#[test]
fn reordering_and_repartitioning_do_not_orphan_a_hunters_history() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let w = LoadedWorldData::load_from_dir(&root).unwrap();
    let mut spots = build_spots(&w);
    let stable = spots
        .iter()
        .find(|s| s.key.starts_with("native_grid_") && s.key.contains(":catacomb_"))
        .unwrap();
    let key = stable.key.clone();
    let point = (stable.x, stable.y, stable.z);
    let stem = key.split_once(':').unwrap().0;
    let first = format!("{stem}_74562");
    let other = spots
        .iter()
        .find(|s| s.key.starts_with("native_grid_") && !s.key.contains(':'))
        .unwrap()
        .key
        .clone();
    let second = format!("{}_501", other.strip_suffix("_v2").unwrap());
    spots.reverse();
    let map = HuntingSpots::build(&spots, 78);
    assert_eq!(map.saved(&spots, &key).unwrap().key, key);
    let mut active = Some(first.clone());
    let mut row = json!({
        "nativeRound":{"spot":first,"roster":812},
        "spotMarks":[{"spotId":first,"reason":"contest_lost"}],
        "spotBackoffs":[{"spotId":first,"untilStep":214}],
        "partySpotRisk":{"partyId":"n","spotRisk":{"spotId":second,"windowWins":10}},
        "huntEfficiency":[{"spotId":first,"samples":11}],
        "earning":{"spotId":first,"command":true,"by":17},
        "custom":{"spotId":first},"chat":first,
        "stay":{"spotId":"native_grid_2147483647_1000_1000_19","kills":2},
    });
    let mut migration = Upgrade::default();
    let (changed, unknown) = migration.apply(
        &map,
        &spots,
        &mut active,
        point,
        row.as_object_mut().unwrap(),
    );
    assert_eq!((changed, unknown), (7, 1));
    assert_eq!(active.as_ref(), Some(&key));
    assert_eq!(row["nativeRound"]["spot"], key);
    assert_eq!(row["spotMarks"][0]["spotId"], key);
    assert_eq!(row["spotBackoffs"][0]["spotId"], key);
    assert_eq!(row["earning"]["spotId"], key);
    assert_eq!(row["earning"]["by"], 17);
    assert_eq!(row["huntEfficiency"][0]["spotId"], key);
    assert_eq!(row["huntEfficiency"][0]["samples"], 11);
    assert_eq!(row["partySpotRisk"]["spotRisk"]["spotId"], other);
    assert_eq!(row["partySpotRisk"]["spotRisk"]["windowWins"], 10);
    assert_eq!(row["chat"], first);
    assert_eq!(row["custom"]["spotId"], first);
    let initial = row.clone();
    assert_eq!(
        migration.apply(
            &map,
            &spots,
            &mut active,
            point,
            row.as_object_mut().unwrap()
        ),
        (0, 1)
    );
    assert_eq!(row, initial);
}

#[test]
fn absent_hunters_are_restored_to_the_room_of_the_original_spawn_record() {
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let w = LoadedWorldData::load_from_dir(&root).unwrap();
    let spots = build_spots(&w);
    let map = HuntingSpots::build(&spots, 78);
    let mut migration = Upgrade::for_world(&w);
    let mut saved = json!({"huntEfficiency":[]});
    let pos = (16910, 144679, -2900);
    let mut current = None;
    assert_eq!(
        migration.apply(
            &map,
            &spots,
            &mut current,
            pos,
            saved.as_object_mut().unwrap()
        ),
        (0, 0)
    );
    assert!(
        migration.previous.is_none(),
        "current worlds skip the old catalog"
    );
    for before in [
        "native_grid_249_21_22:f2_1592",
        "native_grid_231_3_18:f3_2225",
        "native_grid_198_7_25:f3_1446",
        "native_grid_1035_3_20:f1_2140",
        "native_grid_134_21_18_3205",
        "native_grid_1177_-3_13_1686",
        "native_grid_1004_29_-3:f2_877",
    ] {
        current = Some(before.into());
        let mut row = json!({"huntEfficiency":[{"spotId":before,"wins":9}]});
        let report = migration.apply(
            &map,
            &spots,
            &mut current,
            pos,
            row.as_object_mut().unwrap(),
        );
        assert_eq!(report, (2, 0), "{before}");
        let after = current.as_ref().unwrap();
        assert!(
            migration.previous.as_ref().unwrap().contains_key(old(before).unwrap()),
            "{before} resolved via an alias"
        );
        assert_eq!(row["huntEfficiency"][0]["spotId"], after.as_str());
        let s = map.saved(&spots, after).unwrap();
        assert_eq!(s.npc_id.to_string(), before.split('_').nth(2).unwrap());
        assert_ne!((s.x, s.y, s.z), pos);
    }
}
