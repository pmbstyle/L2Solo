use super::*;
use crate::game_server::bots::{bot_visibility, living_world};
use l2_hot_world_core::EntitySpec;

pub(super) const CORPSE: motion::Point = (120000, 120000, -3000);
pub(super) fn hunter(runtime: &GameRuntime, state: &mut WorldState, dx: i32, idx: u64) -> i64 {
    let mut b = living_world::make_bot_with_class(
        &runtime.world_data,
        &[],
        &runtime.store,
        idx,
        "human",
        idx,
        Some(45),
        1000,
        78,
        Some(2),
        None,
        None,
    )
    .expect("human bot fixture");
    b.activity = "hunting".into();
    b.phase = "hot".into();
    b.merchant_title = None;
    (b.loc_x, b.loc_y, b.loc_z) = (CORPSE.0 + dx, CORPSE.1, CORPSE.2);
    let id = b.id;
    let spec = EntitySpec {
        entity_id: id as u32,
        flags: FLAG_ALIVE,
        hp: b.hp as f32,
        max_hp: b.max_hp as f32,
        mp: b.mp as f32,
        max_mp: b.max_mp as f32,
        cp: 0.,
        max_cp: 0.,
        hp_regen: 0.,
        mp_regen: 0.,
        cp_regen: 0.,
        x: b.loc_x as f32,
        y: b.loc_y as f32,
        z: b.loc_z as f32,
        move_speed: 120.,
        aggro_radius: 0.,
        aggro_eligible_at_ms: 0,
        lod_tier: 0,
    };
    state.hot_world.upsert_entity(spec).expect("register fixture entity");
    let view = bot_visibility::build_bot_view_no_store(&b, &runtime.world_data);
    let l = &mut state.sim.living;
    l.add_bot(b);
    l.bot_visibility.insert_test_tracked(id);
    l.bot_visibility.insert_test_view(id, view);
    l.bot_visibility.pve.insert(id, Default::default());
    id
}

#[test]
fn a_visible_shot_needs_a_paid_charge_and_uses_the_weapon_rank() {
    use l2_hot_combat_core::shots::ShotKind;
    let (_temp, runtime) = crate::game_server::teleport::tests::setup_runtime();
    let mut state = runtime.state.lock().unwrap();
    let id = hunter(&runtime, &mut state, 0, 72);
    let slot = state.sim.living.by_id[&id];
    let mut viewer = ConnSession::new([0; 8]);
    viewer.phase = ConnPhase::InWorld;
    viewer.known_bots.insert(id);
    state.sessions.insert(1, viewer);

    for kind in [ShotKind::Soulshot, ShotKind::Spiritshot, ShotKind::BlessedSpiritshot] {
        let bot = &mut state.sim.living.bots[slot];
        let ammo = &mut bot.profile.as_mut().unwrap().ammo;
        ammo.rank = "s";
        ammo.soul = 2;
        ammo.spirit = 2;
        let item = kind.self_id_for(ammo.rank);
        bot.bag.push(crate::persistence::AddItemSpec {
            self_id: item as u32,
            amount: 2,
            enchant: 0,
            name: String::new(),
            slot: 0,
            stackable: true,
        });
        let mut out = Vec::new();
        let loaded = bot.charge_attack(kind.is_spirit());
        assert_eq!(bot.spare(item as u32), 0);
        emit_bot_shot_charge(&mut state, slot, loaded, &mut out);
        let [OutboundCmd::Send(1, packet)] = out.as_slice() else {
            panic!("expected just one charge for {kind:?}");
        };
        let skill = crate::game_server::shots::shot_item_skill_id(item, kind);
        assert_eq!(packet[2], 0x48);
        assert_eq!(packet[3..7], (id as i32).to_le_bytes());
        assert_eq!(packet[7..11], (id as i32).to_le_bytes());
        assert_eq!(packet[11..15], skill.to_le_bytes());
        let empty = state.sim.living.bots[slot].charge_attack(kind.is_spirit());
        emit_bot_shot_charge(&mut state, slot, empty, &mut out);
        assert_eq!(out.len(), 1, "no flash with an empty bag");
    }
}

#[test]
fn joining_from_shopping_prompts_once_and_release_clears_pending_request() {
    use super::super::{activate_party_companion, release_party_companion, tick_party_companion_follow};
    let (_temp, runtime) = crate::game_server::teleport::tests::setup_runtime();
    let mut state = runtime.state.lock().unwrap();
    let id = hunter(&runtime, &mut state, 0, 73);
    let state = &mut *state;
    let living = &mut state.sim.living;
    let slot = living.by_id[&id];
    let mut prompt = |world: &mut living_world::LivingWorld, now| {
        tick_party_companion_follow(
            world, &mut state.geodata, id, now, 50,
            CORPSE.0 as f32, CORPSE.1 as f32, CORPSE.2 as f32, 10.,
        ).unwrap().prompt_errand
    };
    living.bots[slot].activity = "shopping".into();
    activate_party_companion(living, id, 1_000);
    assert_eq!(living.bots[slot].activity, "party_companion");
    assert!(prompt(living, 1_050));
    assert!(!prompt(living, 1_100));
    release_party_companion(living, id, 1_200);
    living.bots[slot].activity = "shopping".into();
    activate_party_companion(living, id, 1_300);
    release_party_companion(living, id, 1_310);
    activate_party_companion(living, id, 1_320);
    assert!(!prompt(living, 1_350));
}
