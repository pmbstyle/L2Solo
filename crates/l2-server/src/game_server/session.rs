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
    #[cfg(feature = "bots")]
    {
        // The socket may re-enter with this same character. Outstanding
        // movement, dialogue and price commitments belonged to the old body.
        session.bot_dialogue = Default::default();
        session.companion_offer = None;
        session.buff_offer = None;
    }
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
        session.crystal_offer = None;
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
        session.teleport_pending_until_ms = 0;
        session.pending_appear = None;
        session.awaiting_initial_appear = false;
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
    session.teleport_pending_until_ms = 0;
    let detached_summon = session.pending_appear.take().and_then(|p| p.moved_summon);
    session.awaiting_initial_appear = false;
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
    session.crystal_offer = None;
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
    super::summon::restore_detached_summon_for_despawn(state, char_id, detached_summon);
    super::summon::unsummon_for_owner_with_store(state, char_id, Some(store), outbound);
    if state.char_to_conn.get(&char_id).copied() == Some(conn_id) {
        state.char_to_conn.remove(&char_id);
    }
    state.last_committed_pos.remove(&char_id);
    super::private_store::clear_viewer_windows(state, char_id);

    match store.lock() {
        Ok(mut st) => {
            if let Some((lx, ly, lz, hp, max_hp, mp, max_mp, cp)) = live_state {
                if let Err(err) = st.record_location(char_id, lx, ly, lz, actor.head, false) {
                    eprintln!("l2-server: despawn record_location failed for char {char_id}: {err}");
                }
                if let Err(err) = st.record_vitals(char_id, hp, max_hp, mp, max_mp, cp, false) {
                    eprintln!("l2-server: despawn record_vitals failed for char {char_id}: {err}");
                }
            }
            // Flush pending hot WAL unconditionally even when the entity is absent
            // from hot_world so disconnect/reconnect never drops queued mutations.
            if let Err(err) = st.flush_hot_wal() {
                eprintln!("l2-server: despawn flush_hot_wal failed for char {char_id}: {err}");
            }
            if let Err(err) = st.save_character_effects(char_id, &effects_json) {
                eprintln!("l2-server: despawn save_character_effects failed for char {char_id}: {err}");
            }
            if let Err(err) = st.save_character_skill_cooldowns(char_id, &cooldowns_json) {
                eprintln!(
                    "l2-server: despawn save_character_skill_cooldowns failed for char {char_id}: {err}"
                );
            }
        }
        Err(_) => {
            eprintln!("l2-server: store lock poisoned during despawn_session_actor for char {char_id}");
        }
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::AddItemSpec;
    use std::time::{SystemTime, UNIX_EPOCH};

    #[test]
    fn despawn_flushes_hot_wal_with_and_without_live_hot_world_entity() {
        let dir = std::env::temp_dir().join(format!(
            "l2_despawn_flush_{}_{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir_all(&dir).unwrap();
        let db_path = dir.join("test.sqlite");
        let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).unwrap());
        let (mut store, _) = WorldStore::open(&db_path).unwrap();
        store.ensure_account("headless_1", "pw").unwrap();
        let mk_spec = |name: &str| crate::persistence::NewCharacterSpec {
            username: "headless_1".to_string(),
            name: name.to_string(),
            class_id: 0,
            race: 0,
            sex: 0,
            face: 0,
            hair: 0,
            hair_color: 0,
            level: 1,
            hp: 400.0,
            max_hp: 400.0,
            mp: 150.0,
            max_mp: 150.0,
            cp: 90.0,
            max_cp: 90.0,
            loc_x: 0,
            loc_y: 0,
            loc_z: 0,
            starter_items: vec![],
            starter_skills: vec![],
            starter_shortcuts: vec![],
        };
        let ch_absent = store.create_character(mk_spec("AbsentHero")).unwrap();
        let ch_live = store.create_character(mk_spec("LiveHero")).unwrap();
        let item_absent = store
            .add_item(
                ch_absent.id,
                AddItemSpec {
                    self_id: 1060,
                    name: "Healing Potion".to_string(),
                    amount: 10,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap()[0]
            .id;
        let item_live = store
            .add_item(
                ch_live.id,
                AddItemSpec {
                    self_id: 1060,
                    name: "Healing Potion".to_string(),
                    amount: 10,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap()[0]
            .id;

        // Queue unflushed hot WAL updates for both characters.
        store.record_item_amount(ch_absent.id, item_absent, 4, false).unwrap();
        store.record_item_amount(ch_live.id, item_live, 2, false).unwrap();

        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(start_ms),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };

        // Case 1: entity absent from hot_world (live_state == None).
        let (_, view_absent) = build_user_info_and_view_with_stats(&ch_absent, &world_data, 0, true);
        let mut s1 = ConnSession::new([0u8; 8]);
        s1.phase = ConnPhase::InWorld;
        s1.actor = Some(view_absent);
        state.sessions.insert(1, s1);
        state.char_to_conn.insert(ch_absent.id, 1);
        let mut out = Vec::new();
        despawn_session_actor(&mut state, &store, 1, &mut out);

        let reader = rusqlite::Connection::open(&db_path).unwrap();
        let absent_amt: i64 = reader
            .query_row("SELECT amount FROM items WHERE id = ?1", [item_absent], |r| r.get(0))
            .unwrap();
        assert_eq!(absent_amt, 4, "despawn without hot_world entity must still flush hot WAL");

        // Case 2 (positive control): entity present in hot_world flushes vitals, location, and WAL.
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: ch_live.id as u32,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 155.0,
                max_hp: 400.0,
                mp: 33.0,
                max_mp: 150.0,
                cp: 22.0,
                max_cp: 90.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: 11_111.0,
                y: 22_222.0,
                z: -1_000.0,
                move_speed: 115.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        let (_, view_live) = build_user_info_and_view_with_stats(&ch_live, &world_data, 0, true);
        let mut s2 = ConnSession::new([0u8; 8]);
        s2.phase = ConnPhase::InWorld;
        s2.actor = Some(view_live);
        state.sessions.insert(2, s2);
        state.char_to_conn.insert(ch_live.id, 2);
        despawn_session_actor(&mut state, &store, 2, &mut out);

        let live_amt: i64 = reader
            .query_row("SELECT amount FROM items WHERE id = ?1", [item_live], |r| r.get(0))
            .unwrap();
        assert_eq!(live_amt, 2);
        let (hp, mp, cp, lx, ly): (f64, f64, f64, i32, i32) = reader
            .query_row(
                "SELECT hp, mp, cp, locX, locY FROM characters WHERE id = ?1",
                [ch_live.id],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)),
            )
            .unwrap();
        assert!((hp - 155.0).abs() < 1e-3 && (mp - 33.0).abs() < 1e-3 && (cp - 22.0).abs() < 1e-3);
        assert_eq!((lx, ly), (11_111, 22_222));

        let _ = std::fs::remove_dir_all(&dir);
    }
}
