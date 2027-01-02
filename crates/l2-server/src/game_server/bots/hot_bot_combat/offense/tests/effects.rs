use super::*;
use l2_hot_combat_core::CombatRng;

#[test]
fn stun_shot_uses_one_arrow_and_one_roll_at_release_and_expires_on_the_npc_clock() {
    let (_dir, rt) = setup_runtime();
    let w = &rt.world_data;
    let mut s = rt.state.lock().unwrap();
    let mut bot = make_bot_with_class(
        w,
        &[],
        &rt.store,
        48,
        "human",
        48,
        Some(64),
        1000,
        78,
        Some(9),
        None,
        None,
    )
    .unwrap();
    let id = bot.id;
    let p = bot.profile.as_ref().unwrap();
    let shot = *p
        .tactics
        .attacks
        .iter()
        .find(|a| a.skill.skill_id == 101)
        .unwrap();
    assert!(shot.debuff);
    let arrow = p.ammo.arrow;
    bot.bag.push(crate::persistence::AddItemSpec {
        self_id: arrow,
        amount: 2,
        slot: 0,
        name: String::new(),
        stackable: true,
        enchant: 0,
    });
    let before = bot.spare(arrow);
    let (slot, mob) = put(w, &mut s, bot);
    assert!(
        s.hot_world
            .set_vitals(mob, 1.0e7, 1.0e7, 200., 200., 0., 0.)
    );
    let snap = s.hot_world.get_entity(id as u32).unwrap();
    begin(
        w,
        &rt.store,
        &mut s,
        slot,
        mob,
        shot,
        &snap,
        1000,
        &mut vec![],
    );
    assert_eq!(s.sim.living.work.hot_debuff_rolls, 0);
    let cast = s.sim.living.bot_visibility.pve[&id].pending_skill.unwrap();
    let seed = (1..2_000_000)
        .find(|&n| {
            let mut r = CombatRng::new(n);
            r.next_f64();
            r.next_f64() < 0.02 && r.next_f64() < 0.02
        })
        .unwrap();
    s.npc_world.rng = CombatRng::new(seed);
    let wall = 800_000;
    for _ in 0..2 {
        land(
            w,
            &rt.store,
            &mut s,
            id,
            id as u32,
            cast,
            64,
            cast.land_at_ms,
            wall,
            &mut vec![],
        );
    }
    assert_eq!(s.sim.living.work.hot_debuff_rolls, 1);
    assert_eq!(s.sim.living.work.hot_debuffs, 1);
    assert_eq!(s.sim.living.bots[slot].spare(arrow), before - 1);
    let effects = &s.npc_world.npc_effects[&mob];
    assert_eq!(effects.len(), 1);
    let stun = &effects[0];
    assert_eq!(stun.key, "stun");
    assert_eq!(stun.id, 101);
    assert_eq!(stun.source_id, id as u32);
    assert_eq!(stun.expires_at_ms, Some(wall + 9000));
}
