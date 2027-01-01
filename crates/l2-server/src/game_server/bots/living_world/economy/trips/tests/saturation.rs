use super::*;

#[test]
fn saturated_reviews_still_admit_new_kits_and_due_routes_and_rotate_debt() {
    let (_guard, _store, mut l, _) = new_hunter();
    let w = data();
    let first = &mut l.bots[0];
    first.adena = 0;
    first.kill_progress = 0.;
    first.phase = "cold".into();
    first.hunt = None;
    let template = first.clone();
    let now = 300_000;
    for n in 1..=322 {
        let mut b = template.clone();
        b.id += n;
        b.name = format!("Hunter{n}");
        match n {
            320 => b.next_review_ms = 0,
            321 => b.next_review_ms = now + 30_000,
            322 => {
                let goal = (b.loc_x + 800, b.loc_y, b.loc_z);
                march(&mut b, goal, now - 20_000);
            }
            _ => {}
        }
        l.add_bot(b);
    }
    l.service_hunters(w, now);
    assert_eq!(l.bots[319].next_review_ms, 1);
    assert!(l.bots[320].next_review_ms >= now);
    assert!(l.bots[321].shot_budget.current(&l.bots[321]));
    assert!(l.bots[322].errand.is_none());
    assert_eq!(l.bots[322].loc_x, template.loc_x + 800);
    assert!(l.work.supply_decisions <= 258);
    l.service_hunters(w, now + 1000);
    assert!(l.bots[319].next_review_ms > now);
}
