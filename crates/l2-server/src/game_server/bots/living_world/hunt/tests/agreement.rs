use super::*;

fn sign(l: &mut LivingWorld, mode: &str, cursor: u32) {
    l.index_parties();
    for b in &mut l.bots {
        b.agreement = serde_json::from_value(json!({
            "mode":mode,"cursor":cursor,"partyId":b.party_id,
        }))
        .unwrap();
    }
}

fn cursor(b: &BotState) -> u32 {
    serde_json::to_value(&b.agreement).unwrap()["cursor"]
        .as_u64()
        .unwrap() as u32
}

#[test]
fn three_modes_spoil_and_bag_refusals_match_party_agreement_js() {
    let rows: Value = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-agreement.json"
    )))
    .unwrap();
    let mut l = team_at_level(&[9, 9, 9], 45);
    for (n, row) in rows.as_array().unwrap().iter().enumerate() {
        let full = row["full"].as_u64().unwrap();
        let start = row["cursor"].as_u64().unwrap() as u32;
        sign(&mut l, row["mode"].as_str().unwrap(), start);
        let ids = [1864, 1866, 1867];
        for (i, b) in l.bots.iter_mut().enumerate() {
            b.persona = None;
            let p = b.profile.as_mut().unwrap();
            p.kit.items.clear();
            p.max_load = if full & (1 << i) != 0 { 1. } else { 1_000_000. };
            let values = ids.map(|id| json!([id, 1, row["need"][i]]));
            b.extra_stats
                .insert("nativePurchase".into(), json!({"usefulness":values}));
        }
        let mut party: Vec<_> = l.bots.iter().map(|b| Fighter::new(b, 6000)).collect();
        rewards::ordinary(
            world(),
            &mut party,
            &[0, 1, 2],
            row["source"].as_u64().unwrap() as usize,
            ids.into_iter().map(gear_loot::roll).collect(),
            row["spoil"] == true,
            || row["roll"].as_f64().unwrap(),
        );
        let bags: Vec<Vec<_>> = party
            .iter()
            .map(|f| f.delta.drops.iter().map(|r| r.self_id).collect())
            .collect();
        assert_eq!(json!(bags), row["bags"], "case {n}: {row}");
        assert_eq!(
            3 - bags.iter().map(Vec::len).sum::<usize>(),
            row["refused"].as_u64().unwrap() as usize
        );
        assert_eq!(
            party[0].delta.fight.party_cursor.unwrap_or(start) as u64,
            row["next"].as_u64().unwrap(),
            "case {n}"
        );
    }
}

#[test]
fn the_second_reward_sees_the_first_and_no_longer_satisfies_the_same_need() {
    let mut l = team_at_level(&[9, 9, 9], 45);
    sign(&mut l, "need", 0);
    for (i, b) in l.bots.iter_mut().enumerate() {
        b.persona = None;
        b.profile.as_mut().unwrap().kit.items.clear();
        b.extra_stats.insert(
            "nativePurchase".into(),
            json!({"usefulness":[[1864,1,i+1]]}),
        );
    }
    let mut party: Vec<_> = l.bots.iter().map(|b| Fighter::new(b, 6000)).collect();
    rewards::ordinary(
        world(),
        &mut party,
        &[0, 1, 2],
        0,
        vec![gear_loot::roll(1864); 2],
        false,
        || 0.,
    );
    assert_eq!(
        party
            .iter()
            .map(|p| p.delta.drops.len())
            .collect::<Vec<_>>(),
        [0, 1, 1]
    );
    drop(party);
    let lead = l.bots[0].id;
    for _ in 0..2 {
        assert_eq!(
            l.agreed_pickup(world(), &[0, 1, 2], 1864, "Stem", 1, true, lead, false),
            Some(true)
        );
    }
    assert_eq!(
        l.bots.iter().map(|b| b.spare(1864)).collect::<Vec<_>>(),
        [0, 1, 1]
    );
}

#[test]
fn walking_members_miss_the_drop_but_keep_the_new_cursor_in_their_snapshot() {
    let mut l = team_at_level(&[9, 9, 9], 45);
    sign(&mut l, "turn", 1);
    let lead = l.bots[0].id;
    let prev = l.bots[2].spare(1864);
    assert_eq!(
        l.agreed_pickup(world(), &[0, 2], 1864, "Stem", 1, true, lead, false),
        Some(true)
    );
    assert_eq!(l.bots[2].spare(1864), prev + 1);
    for b in &l.bots {
        assert_eq!(cursor(b), 2);
    }
    let mut slots = vec![2];
    l.include_loot_rosters(&mut slots).unwrap();
    assert_eq!(slots, [2, 0, 1]);
    let rows = LivingWorld::encode_rows(&l.bots, &slots, 4000);
    assert_eq!(rows.len(), 3);
    for row in rows {
        let stats: Value = serde_json::from_str(&row.stats_json).unwrap();
        assert_eq!(stats["nativePartyAgreement"]["cursor"], 2);
    }
}
