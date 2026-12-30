//! Session send/despawn helpers.

use super::*;

pub(super) fn queue_send(
    sessions: &mut HashMap<u64, ConnSession>,
    conn_id: u64,
    payload: &[u8],
    outbound: &mut Vec<OutboundCmd>,
) {
    if let Some(session) = sessions.get_mut(&conn_id) {
        if let Some(framed) = session.frame_outbound(payload) {
            outbound.push(OutboundCmd::Send(conn_id, framed));
        }
    }
}

pub(super) fn queue_end(
    sessions: &mut HashMap<u64, ConnSession>,
    conn_id: u64,
    payload: Option<&[u8]>,
    outbound: &mut Vec<OutboundCmd>,
) {
    let framed = match (payload, sessions.get_mut(&conn_id)) {
        (Some(raw), Some(session)) => session.frame_outbound(raw),
        _ => None,
    };
    outbound.push(OutboundCmd::End(conn_id, framed));
}

pub(super) fn despawn_session_actor(
    state: &mut WorldState,
    store: &Arc<Mutex<WorldStore>>,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if !state.sessions.contains_key(&conn_id) {
        return;
    }
    // Leave the party / cancel an open trade / release an arena duel / exit festival / fishing / rift before the actor is torn down.
    if let Some(char_id) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
    {
        if let Ok(entity_id) = u32::try_from(char_id) {
            state.npc_world.saved_positions.remove(&entity_id);
        }
        super::seven_signs::on_festival_member_exit(state, char_id, outbound);
        super::quests::on_session_removed(state, char_id, outbound);
        let now_ms = state.wall_clock.now_ms();
        let _ = super::summon::clear_cubics_for_char(Some(store), state, char_id, true, now_ms);
    }
    super::fishing::cancel_fishing(state, conn_id, "", outbound);
    super::vehicles::on_session_removed(store, state, conn_id, outbound);
    super::rift::on_session_removed(state, conn_id);
    super::sepulchers::on_session_removed(state, conn_id);
    super::party::on_session_removed(state, conn_id, outbound);
    super::trade::on_session_removed(state, conn_id, outbound);
    super::arena::on_session_removed(state, conn_id, outbound);
    super::olympiad::on_session_removed(state, conn_id);
    let Some(session) = state.sessions.get_mut(&conn_id) else {
        return;
    };
    if session.phase != ConnPhase::InWorld {
        session.actor = None;
        session.target_id = None;
        session.party_id = None;
        session.pending_party_invite = None;
        session.outgoing_party_invite = None;
        session.pending_friend_invite = None;
        session.friend_ids.clear();
        session.blocked_ids.clear();
        session.all_block = false;
        session.recent_chat_ms.clear();
        session.hero_voice_next_ms = 0;
        session.pending_trade_request = None;
        session.outgoing_trade_request = None;
        session.active_trade = None;
        session.active_npc_talk = None;
        session.active_skill_trainer = None;
        session.active_admin_panel = false;
        session.gm_duty = false;
        session.active_npc_shop = None;
        session.active_npc_sell_shop = None;
        session.active_warehouse = None;
        session.active_multisell = None;
        session.manufacture_shop = None;
        session.viewed_manufacture_crafter = None;
        session.private_store = None;
        session.active_merchant_trade = None;
        session.quest_states.clear();
        session.quest_states_loaded = false;
        session.login_max_item_id = 0;
        session.known_actors.clear();
        session.known_bots.clear();
        session.known_npcs.clear();
        session.known_doors.clear();
        session.known_ch_doors.clear();
        session.known_goe_doors.clear();
        session.known_ground_items.clear();
        session.known_skills.clear();
        session.skill_reuse_until.clear();
        session.skill_reuse_duration_ms.clear();
        session.skill_reuse_level.clear();
        session.expertise_penalty = 0;
        session.auto_soulshots.clear();
        session.soulshot_loaded = false;
        session.soulshot_state = 0;
        session.spiritshot_loaded = false;
        session.blessed_spiritshot_loaded = false;
        session.walking = false;
        session.mount_npc_id = 0;
        session.mounted_pet_control_item_id = None;
        session.dwarven_recipes.clear();
        session.common_recipes.clear();
        session.player_approach = None;
        session.skill_approach = None;
        session.pickup_approach = None;
        session.active_enchant_item = None;
        session.effects.clear();
        session.next_effect_expiry_ms = None;
        session.pending_death_effect_recompute = false;
        session.charges = 0;
        session.charges_expire_at_ms = 0;
        session.elemental_seeds.clear();
        session.toggle_states.clear();
        session.cubics.clear();
        session.pending_resurrect = None;
        session.henna_symbols.clear();
        session.fishing = None;
        session.fishing_shot_charged = false;
        session.equipped_lure_item_id = None;
        session.in_rift = false;
        session.in_water = false;
        session.drown_at_ms = None;
        session.next_drown_tick_ms = None;
        session.env_swamp_move_mul = 1.0;
        session.env_mother_tree = None;
        session.env_damage_next_ms.clear();
        session.env_poison_next_ms.clear();
        session.env_instant_skill_next_ms.clear();
        session.pvp_flag_started_ms = 0;
        session.pvp_flag_until_ms = 0;
        session.pvp_flag_wire = 0;
        session.combat.reset();
        return;
    }

    let Some(actor) = session.actor.take() else {
        session.phase = ConnPhase::Lobby;
        return;
    };

    let char_id = actor.char_id;
    let entity_id = char_id as u32;
    let neighbors: Vec<i64> = session.known_actors.drain().collect();
    let offline_friends: Vec<i64> = session.friend_ids.drain().collect();
    session.pending_friend_invite = None;
    session.blocked_ids.clear();
    session.all_block = false;
    session.recent_chat_ms.clear();
    session.hero_voice_next_ms = 0;
    session.known_bots.clear();
    let now_ms = state.wall_clock.now_ms();
    let effects_json = super::effects::serialize_effects_json(&session.effects, now_ms);
    // Capture reuse deadlines while known_skills is still populated for the JS
    // {id, until, level, duration} rows; the maps are cleared just below.
    let cooldowns_json = super::skills_list::serialize_skill_cooldowns(session, now_ms);
    session.effects.clear();
    session.next_effect_expiry_ms = None;
    session.pending_death_effect_recompute = false;
    session.charges = 0;
    session.charges_expire_at_ms = 0;
    session.elemental_seeds.clear();
    session.toggle_states.clear();
    session.pending_resurrect = None;
    session.henna_symbols.clear();
    session.fishing = None;
    session.fishing_shot_charged = false;
    session.equipped_lure_item_id = None;
    session.in_rift = false;
    session.in_water = false;
    session.drown_at_ms = None;
    session.next_drown_tick_ms = None;
    session.env_swamp_move_mul = 1.0;
    session.env_mother_tree = None;
    session.env_damage_next_ms.clear();
    session.env_poison_next_ms.clear();
    session.env_instant_skill_next_ms.clear();
    session.pvp_flag_started_ms = 0;
    session.pvp_flag_until_ms = 0;
    session.pvp_flag_wire = 0;
    session.known_npcs.clear();
    session.known_doors.clear();
    session.known_ch_doors.clear();
    session.known_goe_doors.clear();
    session.known_ground_items.clear();
    session.known_skills.clear();
    session.skill_reuse_until.clear();
    session.skill_reuse_duration_ms.clear();
    session.skill_reuse_level.clear();
    session.expertise_penalty = 0;
    session.auto_soulshots.clear();
    session.soulshot_loaded = false;
    session.soulshot_state = 0;
    session.spiritshot_loaded = false;
    session.blessed_spiritshot_loaded = false;
    session.walking = false;
    session.mount_npc_id = 0;
    session.mounted_pet_control_item_id = None;
    session.dwarven_recipes.clear();
    session.common_recipes.clear();
    session.player_approach = None;
    session.skill_approach = None;
    session.pickup_approach = None;
    session.active_enchant_item = None;
    session.combat.reset();
    session.target_id = None;
    session.active_npc_talk = None;
    session.active_skill_trainer = None;
    session.active_admin_panel = false;
    session.gm_duty = false;
    session.active_npc_shop = None;
    session.active_npc_sell_shop = None;
    session.active_warehouse = None;
    session.active_multisell = None;
    session.private_store = None;
    session.manufacture_shop = None;
    session.viewed_manufacture_crafter = None;
    session.active_merchant_trade = None;
    session.quest_states.clear();
    session.quest_states_loaded = false;
    session.login_max_item_id = 0;
    session.phase = ConnPhase::Lobby;
    session.party_id = None;
    session.pending_party_invite = None;
    session.outgoing_party_invite = None;
    session.pending_ally_invite = None;
    session.pending_cc_invite = None;
    session.pending_trade_request = None;
    session.outgoing_trade_request = None;
    session.active_trade = None;
    session.cubics.clear();

    let live_state = state.hot_world.get_entity(entity_id).map(|snap| {
        (
            f64_to_i32(f64::from(snap.x)),
            f64_to_i32(f64::from(snap.y)),
            f64_to_i32(f64::from(snap.z)),
            f64::from(snap.hp),
            f64::from(snap.max_hp),
            f64::from(snap.mp),
            f64::from(snap.max_mp),
            f64::from(snap.cp),
        )
    });

    state.hot_world.remove_entity(entity_id);
    state.aoi_grid.remove(entity_id);
    super::summon::unsummon_for_owner_with_store(state, char_id, Some(store), outbound);
    if state.char_to_conn.get(&char_id).copied() == Some(conn_id) {
        state.char_to_conn.remove(&char_id);
    }
    state.last_committed_pos.remove(&char_id);
    super::private_store::clear_viewer_windows(state, char_id);

    if let Some((lx, ly, lz, hp, max_hp, mp, max_mp, cp)) = live_state {
        if let Ok(mut st) = store.lock() {
            let _ = st.record_location(char_id, lx, ly, lz, actor.head, false);
            let _ = st.record_vitals(char_id, hp, max_hp, mp, max_mp, cp, true);
            let _ = st.save_character_effects(char_id, &effects_json);
            let _ = st.save_character_skill_cooldowns(char_id, &cooldowns_json);
        }
    } else if let Ok(mut st) = store.lock() {
        let _ = st.save_character_effects(char_id, &effects_json);
        let _ = st.save_character_skill_cooldowns(char_id, &cooldowns_json);
    }

    let del_pkt = encode_delete_ob(char_id as i32);
    for other_char_id in neighbors {
        let Some(&other_conn_id) = state.char_to_conn.get(&other_char_id) else {
            continue;
        };
        if let Some(other) = state.sessions.get_mut(&other_conn_id) {
            if other.known_actors.remove(&char_id) {
                if let Some(framed) = other.frame_outbound(&del_pkt) {
                    outbound.push(OutboundCmd::Send(other_conn_id, framed));
                }
            }
        }
    }
    super::interaction::notify_online_friends_presence(
        store,
        state,
        conn_id,
        &actor.name,
        false,
        offline_friends,
        outbound,
    );
}
