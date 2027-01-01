use super::super::ground::{Ground, qualifying_grade};
use super::*;

#[test]
fn the_js_catalogue_and_its_level_and_equipment_boundaries() {
    let f: serde_json::Value = serde_json::from_str(include_str!(
        "../../../../../tests/fixtures/bot-grounds.json"
    ))
    .unwrap();
    let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let areas = Areas::build(&crate::data_loader::load_npc_spawns(&root).unwrap());
    let positions = f["points"].as_array().unwrap();
    assert_eq!(positions.len(), 423);
    for row in positions {
        let at = |i: usize| row[i].as_i64().unwrap() as i32;
        assert_eq!(areas.resolve(at(0), at(1), at(2)), row[3].as_str(), "{row}");
    }
    let rows = f["readiness"].as_array().unwrap();
    assert_eq!(rows.len(), 500);
    for r in rows {
        let int = |i: usize| r[i].as_i64().unwrap() as i32;
        let ground = match r[0].as_str().unwrap() {
            "tag" => Ground::from_tags("Fields", int(1), int(2), &["catacomb".into()]),
            id => Ground::for_area(id, int(1), int(2)),
        };
        let grade = qualifying_grade(
            std::iter::once((true, 7, int(4) as u8)).chain(
                [6, 8, 9, 10, 11]
                    .into_iter()
                    .take(int(6) as usize)
                    .map(|slot| (false, slot, int(5) as u8)),
            ),
        );
        assert_eq!(
            ground.ready(int(3), r[7].as_bool().unwrap(), "human", grade),
            r[8].as_bool().unwrap(),
            "{r}"
        );
    }
}
#[test]
fn starter_regions_and_the_first_weapon_do_not_leak_between_hunters() {
    let h = Ground::for_area("elven_ruins", 10, 19);
    let d = Ground::for_area("mithril_mines", 13, 21);
    assert!(h.ready(20, false, "human", 0));
    assert!(!h.ready(20, true, "dwarf", 5));
    assert!(!d.ready(20, false, "human", 5));
    assert!(d.ready(21, false, "human", 0));
    assert_eq!(
        qualifying_grade([
            (false, 14, 2),
            (true, 7, 5),
            (false, 1, 5),
            (false, 6, 5),
            (false, 8, 5),
            (false, 11, 4),
            (false, 15, 5)
        ]),
        2
    );
    assert_eq!(
        qualifying_grade([
            (true, 7, 5),
            (false, 6, 5),
            (false, 8, 5),
            (false, 11, 4),
            (false, 15, 5)
        ]),
        4
    );
    assert_eq!(
        qualifying_grade([
            (true, 7, 5),
            (false, 6, 5),
            (false, 8, 5),
            (false, 15, 5),
            (false, 1, 5)
        ]),
        0
    );
}
