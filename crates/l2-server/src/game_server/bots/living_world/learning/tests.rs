use super::super::{checkpoint, tests::cold_progress_bot};
use super::*;

fn hunter() -> BotState {
    cold_progress_bot(30, 30., 100., 10.)
}
fn slice(ms: i64, exp: i64, adena: i64, cost: f64) -> Slice {
    Slice {
        ms,
        exp,
        adena,
        cost,
        stamp: 17,
        done: true,
        wins: 1,
        ..Slice::default()
    }
}
fn saved(b: &BotState, now: i64) -> Value {
    serde_json::from_str(&checkpoint::stats::encode(b, now)).unwrap()
}

#[test]
fn js_personal_samples_mix_net_profit_but_exclude_offline_and_visible_time() {
    // BotHuntEfficiency.record at the pinned JS revision. The three
    // complete rounds cost 60 (including a single buff sale), 10 and 2.
    let mut b = hunter();
    let r = RateProfile::default();
    b.paid_for_buffs(35, 29, 2_000);
    slice(3000, 300, 100, 25.).apply(&mut b, 8., &r, 5000);
    slice(5000, 120, 90, 10.).apply(&mut b, 64., &r, 10000);
    assert!(b.measured_income(10000).is_none());
    slice(6000, 250, 32, 2.).apply(&mut b, 30., &r, 16000);
    let j = b.learning.as_ref().unwrap();
    let row = &j.rows[0];
    assert_eq!(row.signature, "net-income-v3:0:30:solo:1:1:1:1");
    assert_eq!(
        (row.exp, row.cycle_ms, row.adena, row.loot, row.costs),
        (253.75, 4125., 81.125, 24., 36.125)
    );
    let share = rules::on_spot_share(j.clock.on_spot, j.clock.total);
    assert!(share > 0. && share < 1.);
    let income = b.measured_income(16000).unwrap();
    assert!((income.per_hour - 60218.181818181816 * share).abs() < 1e-6);
    assert_eq!(income.per_kill, 69.);
    assert_eq!(b.preferences(16000), vec![(b.spot_id.clone(), 15.)]);
    assert!(
        b.measured_income(16000 + rules::MAX_AGE_MS as i64)
            .is_none()
    );
    b.level = 31;
    assert!(b.measured_income(16000).is_none());
    b.level = 30;
    let total = j.clock.total;
    let mut json = saved(&b, 16000);
    assert_eq!(json["huntEfficiency"][0]["source"], "cold_round");
    assert_eq!(json["stay"]["kills"], 3.);
    b.learning = Journal::restore(json.as_object_mut().unwrap(), 60000, 0);
    b.resume_learning(&r);
    assert_eq!(b.measured_income(60000).unwrap().per_kill, 69.);
    slice(2000, 300, 100, 0.).apply(&mut b, 0., &r, 63000);
    assert_eq!(b.learning.as_ref().unwrap().clock.total, total);
    assert_eq!(b.learning.as_ref().unwrap().rows[0].samples, 4.);
    b.learning.as_mut().unwrap().pause();
    slice(2000, 300, 100, 1.).apply(&mut b, 0., &r, 70000);
    assert_eq!(b.learning.as_ref().unwrap().clock.total, total);
}

#[test]
fn partial_fights_resume_once_and_new_rosters_do_not_reuse_other_parties() {
    let mut b = hunter();
    let r = RateProfile::default();
    let mut early = slice(2000, 0, 0, 4.);
    early.done = false;
    early.wins = 0;
    early.apply(&mut b, 0., &r, 2000);
    let mut json = saved(&b, 2000);
    assert!(json.get("huntEfficiency").is_none());
    b.learning = Journal::restore(json.as_object_mut().unwrap(), 50000, 0);
    slice(3500, 100, 50, 6.).apply(&mut b, 5., &r, 53500);
    let row = &b.learning.as_ref().unwrap().rows[0];
    assert_eq!((row.cycle_ms, row.costs, row.samples), (5500., 10., 1.));
    b.party_id = Some("party".into());
    for (n, ids) in ["1,2", "1,2", "1,2", "1,3"].into_iter().enumerate() {
        let mut sample = slice(3000, 300, 120, 8.);
        sample.roster = Some(ids.into());
        sample.apply(&mut b, 3., &r, 60000 + n as i64 * 3000);
        assert_eq!(b.measured_income(60000 + n as i64 * 3000).is_some(), n == 2);
    }
    let j = b.learning.as_ref().unwrap();
    assert!(j.stay.is_none());
    assert_eq!(j.rows.len(), 2);
    assert_eq!(j.rows[0].party_roster.as_deref(), Some("1,3"));
    assert_eq!(j.rows[0].samples, 1.);
    assert!(j.rows[1].party_roster.is_none());
}

#[test]
fn history_is_bounded_rejects_future_rows_and_forgets_a_different_rate() {
    let mut b = hunter();
    let r = RateProfile::default();
    for i in 1..=15 {
        b.spot_id = format!("spot_{i}");
        slice(1000, 50, 25, 2.).apply(&mut b, 2., &r, 1000 * i);
    }
    let mut json = saved(&b, 15000);
    assert_eq!(json["huntEfficiency"].as_array().unwrap().len(), 8);
    json["huntEfficiency"][0]["at"] = 50000.into();
    json["huntEfficiency"][1]["signature"] = "gross".into();
    b.learning = Journal::restore(json.as_object_mut().unwrap(), 14000, 1000);
    let rows = &b.learning.as_ref().unwrap().rows;
    assert_eq!(rows.len(), 6);
    assert_eq!(rows[0].at, 12000.);
    slice(1000, 50, 25, 2.).apply(&mut b, 2., &RateProfile { drop: 5., ..r }, 16000);
    assert_eq!(b.learning.as_ref().unwrap().rows.len(), 1);
}

#[test]
fn lethal_release_at_the_slice_boundary_closes_only_its_own_pending_round() {
    let mut b = hunter();
    let r = RateProfile::default();
    let mut pending = slice(3200, 0, 0, 8.);
    pending.done = false;
    pending.wins = 0;
    pending.apply(&mut b, 0., &r, 3200);
    slice(0, 140, 90, 1.).apply(&mut b, 1., &r, 3201);
    let row = &b.learning.as_ref().unwrap().rows[0];
    assert_eq!(
        (row.samples, row.cycle_ms, row.costs, row.exp),
        (1., 3200., 9., 140.)
    );
    slice(0, 140, 90, 1.).apply(&mut b, 1., &r, 3201);
    assert_eq!(b.learning.as_ref().unwrap().rows[0].samples, 1.);
}

#[test]
fn only_a_solo_cold_rest_can_reopen_a_disappointing_stay() {
    let mut b = hunter();
    b.phase = "cold".into();
    let rates = RateProfile::default();
    b.extra_stats.insert(
        "earning".into(),
        json!({"spotId":b.spot_id,"expected":1000000}),
    );
    for i in 1..50 {
        slice(1000, 100, 1, 0.).apply(&mut b, 0., &rates, i * 1000);
    }
    assert!(!b.judge_stay(49_000));
    slice(1000, 100, 1, 0.).apply(&mut b, 0., &rates, 50_000);
    b.extra_stats.get_mut("earning").unwrap()["command"] = json!(true);
    assert!(!b.judge_stay(50_000));
    b.extra_stats.get_mut("earning").unwrap()["command"] = json!(false);
    b.party_id = Some("team".into());
    assert!(!b.judge_stay(50_000));
    b.party_id = None;
    b.phase = "hot".into();
    assert!(!b.judge_stay(50_000));
    b.phase = "cold".into();
    assert!(b.judge_stay(50_000));
    assert!(!b.judge_stay(51_000));
    let resume = saved(&b, 52_000);
    assert_eq!(resume["stay"]["judged"], true);
    assert_eq!(resume["nativeReconsider"], true);
    b.learning = Journal::restore(&mut resume.as_object().unwrap().clone(), 53_000, 0);
    assert!(!b.judge_stay(53_000));
}

#[test]
fn scaled_time_rewind_rebases_purchase_and_solo_evaluation_without_a_journal() {
    let mut stats = json!({"earning":{"spotId":"forest","at":8990,"expected":150},
        "nativePurchase":{"at":7990,"gap":112}})
    .as_object()
    .unwrap()
    .clone();
    assert!(Journal::restore(&mut stats, 5000, 4000).is_none());
    assert_eq!(stats["earning"]["at"], 4990);
    assert_eq!(stats["earning"]["expected"], 150);
    assert_eq!(stats["nativePurchase"]["at"], 3990);
}

#[test]
fn party_comparison_needs_both_samples_and_the_current_roster_and_build() {
    let mut b = hunter();
    let r = RateProfile::default();
    let next = Some(b.exp as f64 + 1_000_000.);
    let key = b.spot_id.clone();
    for n in 1..=3 {
        slice(3000, 3000, 100, 25.).apply(&mut b, 0., &r, n * 3000);
    }
    b.party_id = Some("native_party_21".into());
    for n in 1..=3 {
        let mut s = slice(6000, 125, 100, 25.);
        s.roster = Some("1,3,7".into());
        let now = 9000 + 6000 * n;
        s.apply(&mut b, 0., &r, now);
        assert_eq!(b.party_sample_ready(), n == 3);
        assert_eq!(
            b.party_evidence(now, &[7, 1, 3], 78, next).as_ref(),
            (n == 3).then_some(&key)
        );
    }
    assert!(b.party_evidence(27_000, &[7, 1, 4], 78, next).is_none());
    assert!(b.party_evidence(26_999, &[7, 1, 3], 78, next).is_none());
    assert!(
        b.party_evidence(27_000 + rules::MAX_AGE_MS as i64, &[7, 1, 3], 78, next)
            .is_none()
    );
    b.level += 1;
    assert!(b.party_evidence(27_000, &[7, 1, 3], 78, next).is_none());
}
