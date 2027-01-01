use super::*;
use crate::{game_server::bots::loot::Bag, persistence::AddItemSpec};

#[test]
fn double_shot_takes_one_matching_arrow_only_on_a_valid_release() {
    let (_dir, rt) = setup_runtime();
    let w = &rt.world_data;
    let mut state = rt.state.lock().unwrap();
    for (step, is_far, missing) in [(0, false, true), (1, true, false), (2, false, false)] {
        let mut b = make_bot_with_class(
            w,
            &[],
            &rt.store,
            92 + step,
            "human",
            92 + step,
            Some(64),
            1000,
            78,
            Some(9),
            None,
            None,
        )
        .unwrap();
        let p = b.profile.as_mut().unwrap();
        let arrow = p.ammo.arrow;
        assert!(arrow != 0);
        let s = *p
            .tactics
            .attacks
            .iter()
            .find(|k| k.skill.skill_id == 19)
            .unwrap();
        assert!(s.conditions.arrow);
        p.kit.items.retain(|i| i.self_id != arrow);
        b.bag = Bag::default();
        let give = |id| AddItemSpec {
            self_id: id,
            amount: 1,
            slot: 0,
            name: String::new(),
            stackable: true,
            enchant: 0,
        };
        let wrong = if arrow == 1341 { 1342 } else { 1341 };
        b.bag.push(give(wrong));
        assert!(!s.forecast(&b, b.hp, b.mp));
        b.bag.push(give(arrow));
        assert!(s.forecast(&b, b.hp, b.mp));
        let mut spent = Bag::default();
        assert!(s.conditions.pay(&b, &mut spent, false));
        assert!(!s.conditions.stocked(&b, Some(&spent)));
        assert!(!s.conditions.pay(&b, &mut spent, false));
        assert_eq!(spent.amount(arrow), -1);
        let id = b.id;
        let before = b.mp;
        let (slot, mob) = put(w, &mut state, b);
        let hp = state.hot_world.get_entity(mob).unwrap().hp;
        let origin = state.hot_world.get_entity(id as u32).unwrap();
        let used = state.sim.living.work.arrows_used;
        begin(
            w,
            &rt.store,
            &mut state,
            slot,
            mob,
            s,
            &origin,
            1500,
            &mut vec![],
        );
        let cast = state.sim.living.bot_visibility.pve[&id]
            .pending_skill
            .unwrap();
        assert_eq!(state.sim.living.bots[slot].spare(arrow), 1);
        if is_far {
            state.hot_world.set_position(mob, 125000., 120000., -3000.);
        }
        if missing {
            state.sim.living.bots[slot].spend_bag(spent);
        }
        for _ in 0..2 {
            land(
                w,
                &rt.store,
                &mut state,
                id,
                id as u32,
                cast,
                64,
                cast.land_at_ms,
                cast.land_at_ms,
                &mut vec![],
            );
        }
        let b = &state.sim.living.bots[slot];
        assert!((before - b.mp - s.skill.mp_cost).abs() < 0.001);
        assert_eq!(b.spare(wrong), 1);
        assert_eq!(b.spare(arrow), i64::from(is_far));
        assert_eq!(
            state.sim.living.work.arrows_used - used,
            u64::from(!missing && !is_far)
        );
        assert_eq!(
            state.hot_world.get_entity(mob).unwrap().hp < hp,
            !is_far && !missing
        );
    }
}
