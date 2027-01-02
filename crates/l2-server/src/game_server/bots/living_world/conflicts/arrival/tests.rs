use super::super::super::tests::cold_progress_bot;
use super::*;
use contest::{FeelingRaw, PersonaTraits, RelationAssess};

#[test]
fn both_directions_mutual_war_karma_mixed_visibility_and_seeded_crowds_match_js() {
    type Vector = (
        String,
        f64,
        u32,
        Option<i64>,
        Option<i64>,
        Option<String>,
        Option<String>,
    );
    let cases: Vec<Vector> = serde_json::from_str(include_str!(concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/bot-arrival.json"
    )))
    .unwrap();
    assert_eq!(cases.len(), 945);
    let mut l = LivingWorld::default();
    for k in 0..=55 {
        let mut b = cold_progress_bot(35, 35., 45., 30.);
        b.id = 2000400 + k;
        b.spot_id = "field".into();
        b.clan_id = if k == 0 { 10 } else { 20 };
        b.activity = "hunting".into();
        b.hp = 500.;
        b.party_id = None;
        b.karma = 0;
        if k > 0 {
            b.flag_for_attack(121000);
        }
        l.add_bot(b);
    }
    for (mode, aggression, step, actor, peer, reason, kind) in cases {
        let war = mode == "war";
        let row = |i: usize| {
            let mut v = state(&l.bots[i], war);
            v.phase = if mode == "cold" || mode == "mixed" && i > 0 {
                "cold"
            } else {
                "hot"
            }
            .into();
            v.karma = if mode == "red" { 50. } else { 0. };
            v.party_id = (mode == "party").then(|| "same".to_owned());
            if i > 0 && !war {
                v.remembered_ids = vec![2000400.]
            }
            v
        };
        let mut standing = (1..=if mode == "crowd" { 55 } else { 1 })
            .rev()
            .collect::<Vec<_>>();
        occupants(&mut standing, &l, "field", 2000400, step as f64);
        let peers = standing.into_iter().map(row).collect::<Vec<_>>();
        let result = contest::enemy_met_meet(
            &[row(0)],
            &peers,
            "field",
            120000.,
            step as f64,
            aggression,
            |_, _| war,
            |incoming, _, _, _| RelationAssess {
                ready: true,
                war_mutual: war,
                personal: (!war && !incoming).then_some(FeelingRaw {
                    affinity: -16.,
                    trust: -12.,
                    hostility: 36.,
                    fear: 1.,
                }),
                ..Default::default()
            },
            |_, _| PersonaTraits::default(),
            contest::tendency_roll,
        )
        .0;
        let id = |arr: bool, k: usize| {
            if arr {
                2000400
            } else {
                peers[k].character_id as i64
            }
        };
        let got = result.map(|e| {
            (
                id(e.holder_is_arriving, e.holder_idx),
                id(e.peer_is_arriving, e.peer_idx),
                e.reason,
                e.kind,
            )
        });
        let expected = actor.map(|a| {
            (
                a,
                peer.unwrap(),
                reason.as_deref().unwrap(),
                kind.as_deref().unwrap(),
            )
        });
        assert_eq!(got, expected, "{mode} aggression={aggression} step={step}");
    }
}
