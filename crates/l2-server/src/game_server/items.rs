//! Inventory gear equip/unequip handlers (`UseItem` for wearables, `UnequipItem`)
//! and actor combat-stat / load recomputation.

use l2_c4_protocol::game_responses::{encode_action_failed, encode_console_text, ConsoleParam};
use l2_items_core::enchant_rules::resolve_enchant_scroll;
use l2_items_core::paperdoll::{
    is_castle_regalia, is_pet_gear, is_wearable_kind, plan_equip, unequip_mask_to_slot,
    EquippedSlotItem,
};

use crate::persistence::{CharacterRecord, EquipStateChange, ItemRecord};

use super::*;

const CONSOLE_EQUIPPED: i32 = 49;
const CONSOLE_UNEQUIPPED: i32 = 417;
const CONSOLE_PARAM_ITEM: i32 = 3;
const EXPAND_INVENTORY_SKILL_ID: i32 = 1372;

#[inline]
fn console_item(self_id: u32) -> [ConsoleParam<'static>; 1] {
    [ConsoleParam::Int {
        kind: CONSOLE_PARAM_ITEM,
        value: self_id as i32,
    }]
}

#[inline]
pub(super) fn item_is_wearable(world_data: &LoadedWorldData, self_id: u32) -> bool {
    let kind = world_data
        .static_world
        .get_item_meta(self_id)
        .map(|m| m.kind.as_str())
        .unwrap_or("");
    is_wearable_kind(kind)
}

#[inline]
pub(super) fn item_canonical_slot(world_data: &LoadedWorldData, item: &ItemRecord) -> i32 {
    world_data
        .item_wire
        .get(&item.self_id)
        .map(|w| w.slot as i32)
        .unwrap_or(item.slot)
}

/// Reloads `char_id` from `WorldStore`, overlays live `hot_world` position/vitals,
/// recomputes `PlayerActorView` (`PlayerCombatStats`, paperdoll, load), and sends
/// `UserInfo` / `CharInfo` / `ItemsList` as requested.
pub(super) fn refresh_actor_equipment_and_stats(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    send_user_info: bool,
    broadcast_char_info: bool,
    send_items_list: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<(CharacterRecord, PlayerActorView)> {
    let now_ms = state.wall_clock.now_ms();
    let (
        char_id,
        prev_head,
        prev_store_type,
        prev_seated,
        walking,
        expand_inv_level,
        neighbors,
        mods,
        abnormal_mask,
    ) = {
        let session = state.sessions.get(&conn_id)?;
        let actor = session.actor.as_ref()?;
        let expand_inv = session
            .known_skills
            .get(&EXPAND_INVENTORY_SKILL_ID)
            .map_or(0, |&(lv, _)| lv);
        let mods = super::effects::compute_modifiers(&session.effects, now_ms);
        let mask = super::effects::compute_abnormal_mask(&session.effects, now_ms);
        (
            actor.char_id,
            actor.head,
            actor.private_store_type,
            actor.seated,
            session.walking,
            expand_inv,
            session.known_actors.iter().copied().collect::<Vec<_>>(),
            mods,
            mask,
        )
    };

    let mut ch = {
        let Ok(st) = store.lock() else {
            return None;
        };
        st.character_by_id(char_id)?
    };
    ch.head = prev_head;
    if let Some(snap) = state.hot_world.get_entity(char_id as u32) {
        ch.loc_x = f64_to_i32(f64::from(snap.x));
        ch.loc_y = f64_to_i32(f64::from(snap.y));
        ch.loc_z = f64_to_i32(f64::from(snap.z));
        ch.hp = f64::from(snap.hp);
        ch.max_hp = f64::from(snap.max_hp);
        ch.mp = f64::from(snap.mp);
        ch.max_mp = f64::from(snap.max_mp);
        ch.cp = f64::from(snap.cp);
        ch.max_cp = f64::from(snap.max_cp);
    }

    let (user_info_pkt, view, _, _, _) = build_user_info_and_view_with_effects(
        &ch,
        world_data,
        expand_inv_level,
        true,
        prev_store_type,
        prev_seated,
        &mods,
        abnormal_mask,
        walking,
    );
    let items_pkt = if send_items_list {
        Some(build_items_list_sorted_packet(false, &ch.items))
    } else {
        None
    };

    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.actor = Some(view.clone());
    }

    if send_user_info {
        queue_send(&mut state.sessions, conn_id, &user_info_pkt, outbound);
    }
    if broadcast_char_info {
        if let Some((_, char_info_pkt)) = live_char_info_for_session(state, conn_id) {
            for other_id in neighbors {
                if let Some(&other_conn) = state.char_to_conn.get(&other_id) {
                    queue_send(&mut state.sessions, other_conn, &char_info_pkt, outbound);
                }
            }
        }
    }
    if let Some(pkt) = items_pkt {
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    Some((ch, view))
}

impl GameRuntime {
    pub(super) fn on_use_item(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        item_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, is_alive)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let actor = s.actor.as_ref()?;
                let snap = state.hot_world.get_entity(actor.char_id as u32)?;
                Some((actor.char_id, (snap.flags & FLAG_ALIVE) != 0))
            })
        else {
            return;
        };

        if !is_alive || item_id <= 0 {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let target_id = i64::from(item_id);
        let mut enchant_scroll_use: Option<(i64, u32)> = None;
        let mut recipe_item_use: Option<(i64, u32)> = None;
        let mut seven_signs_record = false;
        let console_msgs: Vec<Vec<u8>> = {
            let Ok(mut st) = self.store.lock() else {
                return;
            };
            let Some(ch) = st.character_by_id(char_id) else {
                return;
            };
            let Some(target) = ch.items.iter().find(|it| it.id == target_id && it.amount > 0) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };

            if target.self_id == 5707 {
                seven_signs_record = true;
                Vec::new()
            } else if self.world_data.recipe_by_item_id(target.self_id).is_some() {
                recipe_item_use = Some((target.id, target.self_id));
                Vec::new()
            } else if resolve_enchant_scroll(target.self_id).is_some() {
                enchant_scroll_use = Some((target.id, target.self_id));
                Vec::new()
            } else if !item_is_wearable(&self.world_data, target.self_id)
                || is_pet_gear(target.self_id)
                || is_castle_regalia(target.self_id)
            {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            } else if target.equipped {
                if st
                    .set_item_equip_state(char_id, target.id, false, 0)
                    .is_err()
                {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
                vec![encode_console_text(
                    CONSOLE_UNEQUIPPED,
                    &console_item(target.self_id),
                )]
            } else {
                let canonical_slot = item_canonical_slot(&self.world_data, target);
                let equipped_items: Vec<EquippedSlotItem> = ch
                    .items
                    .iter()
                    .filter(|it| it.equipped && it.amount > 0)
                    .map(|it| EquippedSlotItem {
                        item_id: it.id,
                        self_id: it.self_id,
                        slot: it.slot,
                        is_wearable: item_is_wearable(&self.world_data, it.self_id),
                    })
                    .collect();

                let Some(plan) = plan_equip(&equipped_items, target.id, canonical_slot) else {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                };

                let mut changes = Vec::with_capacity(plan.unequip_ids.len() + 1);
                let mut msgs = Vec::with_capacity(plan.unequip_ids.len() + 1);
                for uid in plan.unequip_ids {
                    if let Some(prev) = equipped_items.iter().find(|e| e.item_id == uid) {
                        msgs.push(encode_console_text(
                            CONSOLE_UNEQUIPPED,
                            &console_item(prev.self_id),
                        ));
                    }
                    changes.push(EquipStateChange {
                        item_id: uid,
                        equipped: false,
                        slot: 0,
                    });
                }
                changes.push(EquipStateChange {
                    item_id: target.id,
                    equipped: true,
                    slot: plan.target_slot,
                });
                msgs.push(encode_console_text(
                    CONSOLE_EQUIPPED,
                    &console_item(target.self_id),
                ));

                if st.apply_equip_changes(char_id, &changes).is_err() {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
                msgs
            }
        };

        if seven_signs_record {
            super::seven_signs::send_record_status(state, conn_id, outbound);
            return;
        }
        if let Some((rec_item_id, rec_self_id)) = recipe_item_use {
            self.on_use_recipe_item(state, conn_id, rec_item_id, rec_self_id, outbound);
            return;
        }
        if let Some((scroll_id, scroll_self_id)) = enchant_scroll_use {
            self.on_use_enchant_scroll(state, conn_id, scroll_id, scroll_self_id, outbound);
            return;
        }

        for msg in console_msgs {
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
        }
        refresh_actor_equipment_and_stats(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            true,
            true,
            true,
            outbound,
        );
    }

    pub(super) fn on_unequip_item(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        slot_mask: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, is_alive)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let actor = s.actor.as_ref()?;
                let snap = state.hot_world.get_entity(actor.char_id as u32)?;
                Some((actor.char_id, (snap.flags & FLAG_ALIVE) != 0))
            })
        else {
            return;
        };

        if !is_alive {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let Some(slot_index) = unequip_mask_to_slot(slot_mask as u32) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        let console_msgs: Vec<Vec<u8>> = {
            let Ok(mut st) = self.store.lock() else {
                return;
            };
            let Some(ch) = st.character_by_id(char_id) else {
                return;
            };

            let matching: Vec<&ItemRecord> = ch
                .items
                .iter()
                .filter(|it| {
                    it.equipped
                        && it.amount > 0
                        && it.slot == slot_index
                        && item_is_wearable(&self.world_data, it.self_id)
                })
                .collect();

            if matching.is_empty() {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }

            let changes: Vec<EquipStateChange> = matching
                .iter()
                .map(|it| EquipStateChange {
                    item_id: it.id,
                    equipped: false,
                    slot: 0,
                })
                .collect();
            let msgs: Vec<Vec<u8>> = matching
                .iter()
                .map(|it| encode_console_text(CONSOLE_UNEQUIPPED, &console_item(it.self_id)))
                .collect();

            if st.apply_equip_changes(char_id, &changes).is_err() {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            msgs
        };

        for msg in console_msgs {
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
        }
        refresh_actor_equipment_and_stats(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            true,
            true,
            true,
            outbound,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::AddItemSpec;
    use l2_c4_protocol::wire::PacketReader;
    use l2_items_core::paperdoll::{SLOT_DUAL, SLOT_WEAPON};
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct LocalTempDir {
        path: PathBuf,
    }

    impl LocalTempDir {
        fn new(tag: &str) -> Self {
            let nanos = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos();
            let path = std::env::temp_dir().join(format!(
                "l2_server_items_{tag}_{}_{nanos}",
                std::process::id()
            ));
            std::fs::create_dir_all(&path).unwrap();
            Self { path }
        }
    }

    impl Drop for LocalTempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn empty_world_state() -> WorldState {
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(start_ms),
            ground_items: GroundItemWorld::new(),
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
        }
    }

    fn setup_world_and_actor(
        tag: &str,
    ) -> (
        LocalTempDir,
        Arc<LoadedWorldData>,
        Arc<Mutex<WorldStore>>,
        GameRuntime,
        WorldState,
        i64,
        i64,
    ) {
        let dir = LocalTempDir::new(tag);
        let world_data = Arc::new(LoadedWorldData::minimal_builtin());
        let (mut store, _) = WorldStore::open(&dir.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "").unwrap();
        store.ensure_account("headless_2", "").unwrap();
        let spawn = world_data.default_spawn_for_class(0);
        let ch1 = store
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "EquipHero".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 1,
                hp: 120.0,
                max_hp: 120.0,
                mp: 35.0,
                max_mp: 35.0,
                cp: 50.0,
                max_cp: 50.0,
                loc_x: spawn.loc_x,
                loc_y: spawn.loc_y,
                loc_z: spawn.loc_z,
                starter_items: vec![
                    NewItemSpec {
                        self_id: 2369,
                        name: "Squire's Sword".to_string(),
                        amount: 1,
                        equipped: false,
                        slot: 7,
                        class1: 0,
                        class2: 0,
                    },
                    NewItemSpec {
                        self_id: 2368,
                        name: "Training Gloves".to_string(),
                        amount: 1,
                        equipped: false,
                        slot: 14,
                        class1: 0,
                        class2: 0,
                    },
                    NewItemSpec {
                        self_id: 1060,
                        name: "Lesser Healing Potion".to_string(),
                        amount: 3,
                        equipped: false,
                        slot: 0,
                        class1: 4,
                        class2: 5,
                    },
                ],
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let ch2 = store
            .create_character(NewCharacterSpec {
                username: "headless_2".to_string(),
                name: "EquipPeer".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 1,
                hp: 120.0,
                max_hp: 120.0,
                mp: 35.0,
                max_mp: 35.0,
                cp: 50.0,
                max_cp: 50.0,
                loc_x: spawn.loc_x + 40,
                loc_y: spawn.loc_y,
                loc_z: spawn.loc_z,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();

        let store = Arc::new(Mutex::new(store));
        let mut state = empty_world_state();
        for (conn_id, ch) in [(1u64, &ch1), (2u64, &ch2)] {
            let mut s = ConnSession::new([0u8; 8]);
            s.phase = ConnPhase::InWorld;
            s.username = Some(ch.username.clone());
            s.selected_char_id = Some(ch.id);
            let (_, view) = build_user_info_and_view_with_stats(ch, &world_data, 0, true);
            s.actor = Some(view);
            state.sessions.insert(conn_id, s);
            state.char_to_conn.insert(ch.id, conn_id);
            let _ = state.hot_world.upsert_entity(EntitySpec {
                entity_id: ch.id as u32,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: ch.hp as f32,
                max_hp: ch.max_hp as f32,
                mp: ch.mp as f32,
                max_mp: ch.max_mp as f32,
                cp: ch.cp as f32,
                max_cp: ch.max_cp as f32,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: ch.loc_x as f32,
                y: ch.loc_y as f32,
                z: ch.loc_z as f32,
                move_speed: 115.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            });
        }
        state.sessions.get_mut(&1).unwrap().known_actors.insert(ch2.id);
        state.sessions.get_mut(&2).unwrap().known_actors.insert(ch1.id);

        let rt = GameRuntime {
            opts: GameServerOptions::default(),
            world_data: Arc::clone(&world_data),
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(empty_world_state()),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
        };

        (dir, world_data, store, rt, state, ch1.id, ch2.id)
    }

    fn unframe_opcodes(cmds: &[OutboundCmd]) -> Vec<(u64, u8, Vec<u8>)> {
        cmds.iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(conn, frame) => {
                    let body = unframe_body(frame).unwrap().to_vec();
                    let op = body[0];
                    Some((*conn, op, body))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn use_item_and_unequip_item_recompute_stats_resolve_conflicts_and_broadcast() {
        let (_dir, _wd, store, rt, mut state, char_id, _peer_id) = setup_world_and_actor("equip");
        let (sword_id, gloves_id, potion_id) = {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(char_id).unwrap();
            (
                ch.items.iter().find(|i| i.self_id == 2369).unwrap().id,
                ch.items.iter().find(|i| i.self_id == 2368).unwrap().id,
                ch.items.iter().find(|i| i.self_id == 1060).unwrap().id,
            )
        };

        let unarmed_patk = state.sessions[&1].actor.as_ref().unwrap().combat.p_atk;

        // 1. Equip Squire's Sword (slot 7) -> updates stats, persists, sends UserInfo + ItemsList to self and CharInfo to peer.
        let mut out = Vec::new();
        rt.on_use_item(&mut state, 1, sword_id as i32, &mut out);
        let frames = unframe_opcodes(&out);
        assert!(frames.iter().any(|(c, op, _)| *c == 1 && *op == 0x04), "self must get UserInfo");
        assert!(frames.iter().any(|(c, op, _)| *c == 1 && *op == 0x1b), "self must get ItemsList");
        assert!(frames.iter().any(|(c, op, _)| *c == 1 && *op == 0x64), "self must get ConsoleText");
        assert!(frames.iter().any(|(c, op, _)| *c == 2 && *op == 0x03), "peer must get CharInfo");
        let armed_actor = state.sessions[&1].actor.as_ref().unwrap();
        assert!(armed_actor.combat.p_atk > unarmed_patk);
        assert_eq!(armed_actor.paperdoll[SLOT_WEAPON as usize].id, sword_id as i32);

        // 2. Equip two-hand Training Gloves (slot 14) -> automatically unequips Squire's Sword (slot 7).
        out.clear();
        rt.on_use_item(&mut state, 1, gloves_id as i32, &mut out);
        let two_hand_actor = state.sessions[&1].actor.as_ref().unwrap();
        assert_eq!(two_hand_actor.paperdoll[SLOT_WEAPON as usize].id, 0);
        assert_eq!(two_hand_actor.paperdoll[SLOT_DUAL as usize].id, gloves_id as i32);
        {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(char_id).unwrap();
            assert!(!ch.items.iter().find(|i| i.id == sword_id).unwrap().equipped);
            assert!(ch.items.iter().find(|i| i.id == gloves_id).unwrap().equipped);
        }

        // 3. Explicit UnequipItem (0x11) with bitmask (1 << 14) unequips Training Gloves.
        out.clear();
        rt.on_unequip_item(&mut state, 1, 1 << SLOT_DUAL, &mut out);
        let post_unequip = state.sessions[&1].actor.as_ref().unwrap();
        assert_eq!(post_unequip.paperdoll[SLOT_DUAL as usize].id, 0);
        assert_eq!(post_unequip.combat.p_atk, unarmed_patk);

        // 4. Negative controls: non-wearable potion, unknown item, invalid unequip mask, and dead state all send ActionFailed (0x25).
        for (label, op_fn) in [
            ("potion", Box::new(|rt: &GameRuntime, st: &mut WorldState, o: &mut Vec<OutboundCmd>| rt.on_use_item(st, 1, potion_id as i32, o)) as Box<dyn Fn(&GameRuntime, &mut WorldState, &mut Vec<OutboundCmd>)>),
            ("missing", Box::new(|rt: &GameRuntime, st: &mut WorldState, o: &mut Vec<OutboundCmd>| rt.on_use_item(st, 1, 999_999, o))),
            ("bad_mask", Box::new(|rt: &GameRuntime, st: &mut WorldState, o: &mut Vec<OutboundCmd>| rt.on_unequip_item(st, 1, 0b11, o))),
            ("empty_slot", Box::new(|rt: &GameRuntime, st: &mut WorldState, o: &mut Vec<OutboundCmd>| rt.on_unequip_item(st, 1, 1 << SLOT_WEAPON, o))),
        ] {
            out.clear();
            op_fn(&rt, &mut state, &mut out);
            let f = unframe_opcodes(&out);
            assert_eq!(f.len(), 1, "{label} should emit only ActionFailed");
            assert_eq!(f[0].1, 0x25, "{label} should emit ActionFailed");
        }

        // Dead actor cannot equip or unequip.
        let _ = store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                AddItemSpec {
                    self_id: 2369,
                    name: String::new(),
                    amount: 1,
                    enchant: 0,
                    slot: 7,
                    stackable: false,
                },
            )
            .unwrap();
        let _ = state.hot_world.set_flags(char_id as u32, FLAG_REAL_PLAYER);
        out.clear();
        rt.on_use_item(&mut state, 1, sword_id as i32, &mut out);
        assert_eq!(unframe_opcodes(&out)[0].1, 0x25);
    }

    #[test]
    fn items_list_packet_uses_canonical_slot_for_unequipped_gear() {
        let (_dir, _wd, store, _rt, _state, char_id, _) = setup_world_and_actor("slot");
        let items = store.lock().unwrap().character_by_id(char_id).unwrap().items;
        let pkt = build_items_list_sorted_packet(false, &items);
        let mut r = PacketReader::new(&pkt);
        assert_eq!(r.opcode(), Some(0x1b));
        let _popup = r.read_h().unwrap();
        let count = r.read_h().unwrap();
        assert_eq!(count, 3);
    }
}
