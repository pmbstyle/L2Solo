//! Player Multi-Sell / Luxury Shop / Dual-Sword Forging handler
//! (`bypass -h multisell <listId>` + `MultiSellChoose` opcode `0xa7`).

use l2_c4_protocol::economy_responses::{encode_multi_sell_list, MULTISELL_ENTRY_I32_STRIDE};
use l2_c4_protocol::game_responses::encode_action_failed;
use l2_items_core::multisell;

use super::items::refresh_actor_equipment_and_stats;
use super::*;

const MULTISELL_PAGE_SIZE: usize = 40;
const MULTISELL_MAX_AMOUNT: i32 = 5000;
const MULTISELL_INTERACT_RANGE: f64 = 200.0;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ActiveMultiSell {
    pub list_id: u32,
    pub npc_object_id: u32,
    pub char_id: i64,
}

fn nearby_multisell_npc(state: &WorldState, conn_id: u64) -> Option<(u32, u32, i64)> {
    let (player_id, char_id, active_talk) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld
            || s.active_enchant_item.is_some()
            || s.active_trade.is_some()
        {
            return None;
        }
        let actor = s.actor.as_ref()?;
        if actor.private_store_type != 0 {
            return None;
        }
        Some((actor.char_id as u32, actor.char_id, s.active_npc_talk.as_ref()?))
    })?;
    let psnap = state.hot_world.get_entity(player_id)?;
    if (psnap.flags & FLAG_ALIVE) == 0 {
        return None;
    }
    let npc = state.npc_world.npcs.get(&active_talk.object_id)?;
    if npc.dead || npc.template.self_id != active_talk.self_id {
        return None;
    }
    if multisell::fetch_for_npc(npc.template.self_id).is_empty() {
        return None;
    }
    let nsnap = state.hot_world.get_entity(active_talk.object_id)?;
    let dx = f64::from(psnap.x) - f64::from(nsnap.x);
    let dy = f64::from(psnap.y) - f64::from(nsnap.y);
    let dz = (f64::from(psnap.z) - f64::from(nsnap.z)).abs();
    if dx * dx + dy * dy > MULTISELL_INTERACT_RANGE * MULTISELL_INTERACT_RANGE
        || dz > MULTISELL_INTERACT_RANGE
    {
        return None;
    }
    Some((active_talk.object_id, active_talk.self_id, char_id))
}

fn item_class2(world_data: &LoadedWorldData, self_id: u32) -> i32 {
    world_data
        .item_wire
        .get(&self_id)
        .map_or(0, |w| i32::from(w.class2))
}

fn item_body_part_wire(world_data: &LoadedWorldData, self_id: u32) -> i32 {
    world_data.item_wire.get(&self_id).map_or(0, |w| {
        let wearable = w.class1 == 0 || w.class1 == 1;
        if !wearable || w.slot >= 31 {
            0
        } else {
            (1u32 << w.slot) as i32
        }
    })
}

/// Handles `bypass -h multisell <listId>`.
pub(super) fn handle_bypass_multisell(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(list_id) = parts.get(1).and_then(|s| s.parse::<u32>().ok()) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let rows = multisell::fetch_for_npc(list_id);
    let Some((npc_obj_id, npc_self_id, char_id)) = nearby_multisell_npc(state, conn_id) else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    if rows.is_empty() || list_id != npc_self_id {
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.active_multisell = None;
        }
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    if let Some(s) = state.sessions.get_mut(&conn_id) {
        s.active_npc_shop = None;
        s.active_npc_sell_shop = None;
        s.active_warehouse = None;
        s.active_multisell = Some(ActiveMultiSell {
            list_id,
            npc_object_id: npc_obj_id,
            char_id,
        });
    }

    let chunks = rows.chunks(MULTISELL_PAGE_SIZE);
    let total_pages = chunks.len();
    for (page_idx, page_rows) in chunks.enumerate() {
        let mut entries = Vec::with_capacity(page_rows.len() * MULTISELL_ENTRY_I32_STRIDE);
        let mut ingredients = Vec::new();
        for (offset, row) in page_rows.iter().enumerate() {
            let entry_idx = page_idx * MULTISELL_PAGE_SIZE + offset + 1;
            let entry_id = (entry_idx as i32).saturating_mul(100_000);
            let prod_id = row.result.self_id;
            entries.extend_from_slice(&[
                entry_id,
                prod_id as i32,
                item_body_part_wire(&runtime.world_data, prod_id),
                item_class2(&runtime.world_data, prod_id),
                row.result.amount.clamp(1, i64::from(i32::MAX)) as i32,
                row.required.len() as i32,
            ]);
            for req in &row.required {
                ingredients.extend_from_slice(&[
                    req.self_id as i32,
                    item_class2(&runtime.world_data, req.self_id),
                    req.amount.clamp(1, i64::from(i32::MAX)) as i32,
                ]);
            }
        }
        let finished = page_idx + 1 >= total_pages;
        let pkt = encode_multi_sell_list(
            list_id as i32,
            (page_idx + 1) as i32,
            finished,
            MULTISELL_PAGE_SIZE as i32,
            &entries,
            &ingredients,
        );
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }
    let fail = encode_action_failed();
    queue_send(&mut state.sessions, conn_id, &fail, outbound);
}

impl GameRuntime {
    /// Handles `MultiSellChoose` (`0xa7`).
    pub(super) fn on_multi_sell_choose(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        list_id: i32,
        entry_id: i32,
        amount: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(ctx) = state.sessions.get(&conn_id).and_then(|s| s.active_multisell) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let Some((npc_obj_id, npc_self_id, char_id)) = nearby_multisell_npc(state, conn_id) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        if amount < 1
            || amount > MULTISELL_MAX_AMOUNT
            || list_id <= 0
            || list_id as u32 != ctx.list_id
            || ctx.list_id != npc_self_id
            || ctx.npc_object_id != npc_obj_id
            || ctx.char_id != char_id
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let Some(recipe) = multisell::resolve_entry(ctx.list_id, entry_id) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let max_load = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref())
            .map_or(0.0, |a| a.max_load);
        let require_zero_enchant = multisell::is_dual_sword_smith(ctx.list_id);

        let locked_ids: std::collections::HashSet<i64> = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            st.character_by_id(char_id)
                .map(|ch| {
                    ch.items
                        .iter()
                        .filter(|it| {
                            super::summon::is_pet_control_item_locked(state, &st, char_id, it.id)
                        })
                        .map(|it| it.id)
                        .collect()
                })
                .unwrap_or_default()
        };

        let result = {
            let Ok(mut st) = self.store.lock() else {
                return;
            };
            let required: Vec<(u32, i64)> = recipe
                .required
                .iter()
                .filter_map(|r| {
                    r.amount
                        .checked_mul(i64::from(amount))
                        .map(|tot| (r.self_id, tot))
                })
                .collect();
            let prod_amt = recipe.result.amount.checked_mul(i64::from(amount));
            if required.len() != recipe.required.len() || prod_amt.is_none() {
                Err(crate::persistence::WarehouseError::InvalidTransfer)
            } else {
                st.exchange_multisell_atomic(
                    char_id,
                    &required,
                    recipe.result.self_id,
                    prod_amt.unwrap_or(0),
                    max_load,
                    require_zero_enchant,
                    &locked_ids,
                )
            }
        };

        match result {
            Ok(()) => {
                refresh_actor_equipment_and_stats(
                    &self.world_data,
                    &self.store,
                    state,
                    conn_id,
                    false,
                    false,
                    true,
                    outbound,
                );
            }
            Err(_) => {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::{AddItemSpec, NewCharacterSpec};
    use std::sync::atomic::{AtomicU64, Ordering};

    static MS_SEQ: AtomicU64 = AtomicU64::new(1);

    #[test]
    fn galladucci_luxury_exchange_conserves_crystals_and_rejects_shortfall() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let seq = MS_SEQ.fetch_add(1, Ordering::Relaxed);
        let dir = std::env::temp_dir().join(format!("l2_ms_test_{}_{seq}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let (mut store, _) = WorldStore::open(&dir.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "test").unwrap();
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "LuxuryBuyer".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 40,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 200.0,
                max_cp: 200.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .unwrap();
        store
            .add_item(
                ch.id,
                AddItemSpec {
                    self_id: multisell::CRYSTAL_C_ID,
                    name: "Crystal: C-Grade".to_string(),
                    amount: 573,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        store
            .add_item(
                ch.id,
                AddItemSpec {
                    self_id: multisell::CRYSTAL_D_ID,
                    name: "Crystal: D-Grade".to_string(),
                    amount: 2865,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let state = WorldState {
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
        let runtime = GameRuntime {
            opts: GameServerOptions::default(),
            world_data: Arc::clone(&world_data),
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        let mut state = runtime.state.lock().unwrap();
        let npc_oid = state.npc_world.allocate_id();
        let tmpl = Arc::clone(world_data.npc_templates.get(&7097).expect("7097"));
        state.hot_world.upsert_entity(EntitySpec {
            entity_id: ch.id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 500.0,
            max_hp: 500.0,
            mp: 200.0,
            max_mp: 200.0,
            cp: 200.0,
            max_cp: 200.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: 0.0,
            y: 0.0,
            z: 0.0,
            move_speed: 120.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        }).unwrap();
        state.hot_world.upsert_entity(EntitySpec {
            entity_id: npc_oid,
            flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: 100.0,
            max_hp: 100.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: 10.0,
            y: 0.0,
            z: 0.0,
            move_speed: 80.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        }).unwrap();
        state.npc_world.npcs.insert(
            npc_oid,
            NpcInstance {
                id: npc_oid,
                template: tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 10,
                home_y: 0,
                home_z: 0,
            },
        );
        let (_, view) = {
            let st = store.lock().unwrap();
            let ch_now = st.character_by_id(ch.id).unwrap();
            build_user_info_and_view_with_stats(&ch_now, &world_data, 0, true)
        };
        let mut s = ConnSession::new([0u8; 8]);
        s.phase = ConnPhase::InWorld;
        s.username = Some("headless_1".to_string());
        s.selected_char_id = Some(ch.id);
        s.actor = Some(view);
        s.active_npc_talk = Some(ActiveNpcTalk {
            self_id: 7097,
            object_id: npc_oid,
            name: "Galladucci".to_string(),
            title: String::new(),
        });
        state.char_to_conn.insert(ch.id, 1);
        state.sessions.insert(1, s);

        let mut out = Vec::new();
        handle_bypass_multisell(&runtime, &mut state, 1, &["multisell", "7097"], &mut out);
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0xd0)));

        // Positive control: exact crystals buy Flamberge (71).
        out.clear();
        runtime.on_multi_sell_choose(&mut state, 1, 7097, 100_000, 1, &mut out);
        {
            let st = store.lock().unwrap();
            let after = st.character_by_id(ch.id).unwrap();
            assert!(after.items.iter().any(|i| i.self_id == 71), "Flamberge granted");
            assert!(!after.items.iter().any(|i| i.self_id == multisell::CRYSTAL_C_ID), "C crystals consumed");
            assert!(!after.items.iter().any(|i| i.self_id == multisell::CRYSTAL_D_ID), "D crystals consumed");
        }

        // Negative control: second purchase fails cleanly with ActionFailed (0x25) and zero crystal balance.
        out.clear();
        runtime.on_multi_sell_choose(&mut state, 1, 7097, 100_000, 1, &mut out);
        assert!(out.iter().any(|c| matches!(c, OutboundCmd::Send(1, f) if f.len() >= 3 && f[2] == 0x25)));
        assert_eq!(
            store.lock().unwrap().character_by_id(ch.id).unwrap().items.iter().filter(|i| i.self_id == 71).count(),
            1,
            "second purchase without crystals must fail"
        );
        let _ = std::fs::remove_dir_all(&dir);
    }
}
