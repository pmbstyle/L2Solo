//! Recipe book registration (`UseItem` on recipe scrolls), `RecipeBookOpen` (`0xac`),
//! `RecipeItemMakeInfo` (`0xae`), and `RecipeItemMakeSelf` (`0xaf`).

use std::collections::HashMap;

use l2_c4_protocol::economy_responses::{encode_recipe_book_item_list, encode_recipe_item_make_info};
use l2_c4_protocol::game_responses::encode_action_failed;
use l2_c4_protocol::wire::js_num_to_wire_i32;
use l2_items_core::recipe_items::RecipeItemAmount;

use crate::persistence::{AddItemSpec, ItemRecord};

use super::enter_world::common_craft_level;
use super::items::refresh_actor_equipment_and_stats;
use super::*;

const CREATE_ITEM_SKILL_ID: i32 = 172;
const CREATE_COMMON_ITEM_SKILL_ID: i32 = 1320;
const EXPAND_INVENTORY_SKILL_ID: i32 = 1372;

#[inline]
fn has_recipe(session: &ConnSession, recipe_id: i32) -> bool {
    session.dwarven_recipes.contains(&recipe_id) || session.common_recipes.contains(&recipe_id)
}

fn craft_level_for(
    world_data: &LoadedWorldData,
    session: &ConnSession,
    actor: &PlayerActorView,
    dwarven: bool,
) -> i32 {
    if dwarven {
        if let Some(&(lv, _)) = session.known_skills.get(&CREATE_ITEM_SKILL_ID) {
            return lv;
        }
        if world_data
            .class_motion
            .get(&(actor.class_id as u32))
            .is_some_and(|m| m.is_crafter)
        {
            return 1;
        }
        0
    } else {
        if let Some(&(lv, _)) = session.known_skills.get(&CREATE_COMMON_ITEM_SKILL_ID) {
            return lv;
        }
        common_craft_level(actor.level)
    }
}

fn build_material_plan(
    world_data: &LoadedWorldData,
    items: &[ItemRecord],
    materials: &[RecipeItemAmount],
) -> Option<(Vec<(i64, u32, i64)>, f64)> {
    let mut required_order: Vec<u32> = Vec::new();
    let mut required: HashMap<u32, i64> = HashMap::new();
    for mat in materials {
        if mat.self_id <= 0 || mat.amount <= 0 {
            return None;
        }
        let sid = mat.self_id as u32;
        if !required.contains_key(&sid) {
            required_order.push(sid);
        }
        let entry = required.entry(sid).or_insert(0);
        *entry = entry.checked_add(i64::from(mat.amount))?;
    }

    let mut plan = Vec::new();
    let mut consumed_load = 0.0f64;
    for sid in required_order {
        let mut left = required[&sid];
        let mass = world_data
            .item_wire
            .get(&sid)
            .map(|w| w.mass)
            .filter(|m| m.is_finite() && *m > 0.0)
            .unwrap_or(0.0);
        let mut candidates: Vec<&ItemRecord> = items
            .iter()
            .filter(|it| it.self_id == sid && !it.equipped && it.amount > 0)
            .collect();
        candidates.sort_by_key(|it| it.id);
        for item in candidates {
            if left <= 0 {
                break;
            }
            let take = left.min(item.amount);
            if take > 0 {
                plan.push((item.id, sid, take));
                consumed_load += mass * (take as f64);
                left -= take;
            }
        }
        if left > 0 {
            return None;
        }
    }
    Some((plan, consumed_load))
}

#[allow(clippy::too_many_arguments)]
fn check_craft_limits(
    items: &[ItemRecord],
    consumed: &[(i64, u32, i64)],
    consumed_load: f64,
    product_self_id: u32,
    product_count: i64,
    product_stackable: bool,
    product_mass: f64,
    inv_limit: i32,
    current_load: f64,
    max_load: f64,
) -> bool {
    if product_count <= 0 || product_count > i64::from(i32::MAX) {
        return false;
    }
    if !product_stackable && product_count > 148 {
        return false;
    }

    let mut consumed_by_id: HashMap<i64, i64> = HashMap::with_capacity(consumed.len());
    for &(row_id, _, amt) in consumed {
        *consumed_by_id.entry(row_id).or_insert(0) += amt;
    }

    let mut active_items = 0isize;
    let mut freed_slots = 0isize;
    let mut lowest_product_id = i64::MAX;
    let mut existing_product_amount = 0i64;
    let mut has_remaining_product_stack = false;

    for entry in items {
        if entry.amount <= 0 {
            continue;
        }
        active_items += 1;
        let remaining = entry.amount - consumed_by_id.get(&entry.id).copied().unwrap_or(0);
        if remaining <= 0 {
            freed_slots += 1;
            continue;
        }
        if product_stackable
            && entry.self_id == product_self_id
            && entry.enchant == 0
            && entry.id < lowest_product_id
        {
            lowest_product_id = entry.id;
            existing_product_amount = remaining;
            has_remaining_product_stack = true;
        }
    }

    let Some(projected) = existing_product_amount.checked_add(product_count) else {
        return false;
    };
    if projected <= 0 || projected > i64::from(i32::MAX) {
        return false;
    }

    let needed_slots = if has_remaining_product_stack {
        0isize
    } else if product_stackable {
        1isize
    } else {
        product_count as isize
    };
    let net_added = needed_slots - freed_slots;
    if net_added > 0 && active_items + net_added > inv_limit as isize {
        return false;
    }

    if max_load.is_finite() && max_load > 0.0 {
        let safe_mass = if product_mass.is_finite() && product_mass > 0.0 {
            product_mass
        } else {
            0.0
        };
        let delta_load = (safe_mass * (product_count as f64)) - consumed_load;
        if delta_load > 0.0 && current_load + delta_load > max_load {
            return false;
        }
    }

    true
}

fn send_make_info_packet(
    state: &mut WorldState,
    conn_id: u64,
    recipe_id: i32,
    dwarven: bool,
    mp: f64,
    max_mp: f64,
    status: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let pkt = encode_recipe_item_make_info(
        recipe_id,
        dwarven,
        js_num_to_wire_i32(mp.max(0.0)),
        js_num_to_wire_i32(max_mp.max(0.0)),
        status,
    );
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

impl GameRuntime {
    pub(super) fn on_use_recipe_item(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        item_id: i64,
        self_id: u32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(recipe) = self.world_data.recipe_by_item_id(self_id).cloned() else {
            return;
        };
        let dwarven = recipe.recipe_type == "dwarven";

        let Some((char_id, should_register)) = state.sessions.get(&conn_id).and_then(|s| {
            let actor = s.actor.as_ref()?;
            let already = has_recipe(s, recipe.recipe_id);
            let level_ok = craft_level_for(&self.world_data, s, actor, dwarven) >= recipe.level;
            Some((actor.char_id, !already && level_ok))
        }) else {
            return;
        };

        if should_register {
            let persisted = {
                let Ok(mut st) = self.store.lock() else {
                    return;
                };
                st.register_recipe_from_item(char_id, item_id, recipe.recipe_id, recipe.recipe_type)
                    .is_ok()
            };
            if persisted {
                if let Some(session) = state.sessions.get_mut(&conn_id) {
                    let book = if dwarven {
                        &mut session.dwarven_recipes
                    } else {
                        &mut session.common_recipes
                    };
                    if !book.contains(&recipe.recipe_id) {
                        book.push(recipe.recipe_id);
                    }
                }
            }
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

    pub(super) fn on_recipe_book_open(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        dwarven: bool,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((craft_level, max_mp, recipe_ids)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let actor = s.actor.as_ref()?;
                let snap = state.hot_world.get_entity(actor.char_id as u32)?;
                let level = craft_level_for(&self.world_data, s, actor, dwarven);
                let ids = if dwarven {
                    s.dwarven_recipes.clone()
                } else {
                    s.common_recipes.clone()
                };
                Some((level, f64::from(snap.max_mp), ids))
            })
        else {
            return;
        };

        if craft_level <= 0 {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let pkt = encode_recipe_book_item_list(
            dwarven,
            js_num_to_wire_i32(max_mp.max(0.0)),
            &recipe_ids,
        );
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    pub(super) fn on_recipe_item_make_info(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        recipe_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((dwarven, known, mp, max_mp)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let actor = s.actor.as_ref()?;
                let snap = state.hot_world.get_entity(actor.char_id as u32)?;
                let recipe = self.world_data.recipe_by_id(recipe_id)?;
                Some((
                    recipe.recipe_type == "dwarven",
                    has_recipe(s, recipe.recipe_id),
                    f64::from(snap.mp),
                    f64::from(snap.max_mp),
                ))
            })
        else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        if !known {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        send_make_info_packet(state, conn_id, recipe_id, dwarven, mp, max_mp, -1, outbound);
    }

    pub(super) fn on_recipe_item_make_self(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        recipe_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(recipe) = self.world_data.recipe_by_id(recipe_id).cloned() else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let dwarven = recipe.recipe_type == "dwarven";

        let Some((
            char_id,
            race,
            expand_inv_level,
            cur_load,
            max_load,
            can_craft,
            hp,
            max_hp,
            mp,
            max_mp,
            cp,
            max_cp,
        )) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let actor = s.actor.as_ref()?;
                let snap = state.hot_world.get_entity(actor.char_id as u32)?;
                let alive = (snap.flags & FLAG_ALIVE) != 0;
                let in_combat = (snap.flags & FLAG_COMBAT) != 0;
                let busy = s.active_enchant_item.is_some()
                    || s.combat.is_active()
                    || s.skill_approach.is_some()
                    || in_combat;
                let level_ok = craft_level_for(&self.world_data, s, actor, dwarven) >= recipe.level;
                let known = has_recipe(s, recipe.recipe_id);
                let can_craft = alive && !busy && known && level_ok;
                let expand_lv = s
                    .known_skills
                    .get(&EXPAND_INVENTORY_SKILL_ID)
                    .map_or(0, |&(lv, _)| lv);
                Some((
                    actor.char_id,
                    actor.race,
                    expand_lv,
                    actor.cur_load,
                    actor.max_load,
                    can_craft,
                    f64::from(snap.hp),
                    f64::from(snap.max_hp),
                    f64::from(snap.mp),
                    f64::from(snap.max_mp),
                    f64::from(snap.cp),
                    f64::from(snap.max_cp),
                ))
            })
        else {
            return;
        };

        if !can_craft {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let fail_with_info = |state: &mut WorldState, outbound: &mut Vec<OutboundCmd>| {
            send_make_info_packet(state, conn_id, recipe.recipe_id, dwarven, mp, max_mp, 0, outbound);
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        };

        let Some(product_wire) = u32::try_from(recipe.product_id)
            .ok()
            .and_then(|pid| self.world_data.item_wire.get(&pid))
        else {
            fail_with_info(state, outbound);
            return;
        };

        let mp_cost = f64::from(recipe.mp_cost.max(0));
        if mp < mp_cost {
            fail_with_info(state, outbound);
            return;
        }
        let next_mp = (mp - mp_cost).max(0.0);
        let inv_limit = inventory_limit(race, expand_inv_level);
        let rolled_unit = state.npc_world.rng.next_f64();
        let success =
            recipe.success_rate >= 100 || (rolled_unit * 100.0) < f64::from(recipe.success_rate);

        let product_spec = AddItemSpec {
            self_id: product_wire.self_id,
            name: product_wire.name.clone(),
            amount: i64::from(recipe.product_count),
            enchant: 0,
            slot: product_wire.slot as i32,
            stackable: product_wire.stackable,
        };

        let persisted = {
            let Ok(mut st) = self.store.lock() else {
                fail_with_info(state, outbound);
                return;
            };
            let Some(ch) = st.character_by_id(char_id) else {
                fail_with_info(state, outbound);
                return;
            };
            let Some((consumed, consumed_load)) =
                build_material_plan(&self.world_data, &ch.items, &recipe.materials)
            else {
                drop(st);
                fail_with_info(state, outbound);
                return;
            };
            if !check_craft_limits(
                &ch.items,
                &consumed,
                consumed_load,
                product_wire.self_id,
                i64::from(recipe.product_count),
                product_wire.stackable,
                product_wire.mass,
                inv_limit,
                cur_load,
                max_load,
            ) {
                drop(st);
                fail_with_info(state, outbound);
                return;
            }
            st.craft_items(
                char_id,
                &consumed,
                if success { Some(&product_spec) } else { None },
                next_mp,
                inv_limit,
            )
            .is_ok()
        };

        if !persisted {
            fail_with_info(state, outbound);
            return;
        }

        let _ = state.hot_world.set_vitals(
            char_id as u32,
            hp as f32,
            max_hp as f32,
            next_mp as f32,
            max_mp as f32,
            cp as f32,
            max_cp as f32,
        );

        let refreshed = refresh_actor_equipment_and_stats(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            false,
            false,
            false,
            outbound,
        );
        if let Some((ch, view)) = refreshed {
            let status_pkt = build_self_vitals_and_load_status_update(
                char_id as i32,
                hp,
                max_hp,
                next_mp,
                max_mp,
                cp,
                max_cp,
                view.cur_load,
                view.max_load,
            );
            queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);
            let items_pkt = build_items_list_sorted_packet(false, &ch.items);
            queue_send(&mut state.sessions, conn_id, &items_pkt, outbound);
        }

        send_make_info_packet(
            state,
            conn_id,
            recipe.recipe_id,
            dwarven,
            next_mp,
            max_mp,
            i32::from(success),
            outbound,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use l2_c4_protocol::wire::PacketReader;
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
                "l2_server_craft_{tag}_{}_{nanos}",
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

    fn empty_world_state(seed: u64) -> WorldState {
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(seed),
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

    fn setup_crafter(
        tag: &str,
        level: i32,
        with_create_item: bool,
    ) -> (
        LocalTempDir,
        Arc<LoadedWorldData>,
        Arc<Mutex<WorldStore>>,
        GameRuntime,
        WorldState,
        i64,
    ) {
        let dir = LocalTempDir::new(tag);
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).unwrap());
        let (mut store, _) = WorldStore::open(&dir.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_2", "").unwrap();
        let spawn = world_data.default_spawn_for_class(53);
        let (_, max_mp, max_cp) = world_data.vitals_for(53, level as u32);
        let skills = if with_create_item {
            vec![NewSkillSpec {
                self_id: 172,
                name: "Create Item".to_string(),
                passive: true,
                level: 1,
            }]
        } else {
            Vec::new()
        };
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_2".to_string(),
                name: "CraftDwarf".to_string(),
                class_id: 53,
                race: 4,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level,
                hp: 200.0,
                max_hp: 200.0,
                mp: max_mp,
                max_mp,
                cp: max_cp,
                max_cp,
                loc_x: spawn.loc_x,
                loc_y: spawn.loc_y,
                loc_z: spawn.loc_z,
                starter_items: Vec::new(),
                starter_skills: skills,
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        store
            .add_item(
                ch.id,
                AddItemSpec {
                    self_id: 1666,
                    name: "Recipe: Wooden Arrow".to_string(),
                    amount: 1,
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
                    self_id: 1864,
                    name: "Stem".to_string(),
                    amount: 4,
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
                    self_id: 1869,
                    name: "Iron Ore".to_string(),
                    amount: 2,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();

        let refreshed = store.character_by_id(ch.id).unwrap();
        let store = Arc::new(Mutex::new(store));
        let mut state = empty_world_state(17);
        let mut s = ConnSession::new([0u8; 8]);
        s.phase = ConnPhase::InWorld;
        s.username = Some(refreshed.username.clone());
        s.selected_char_id = Some(refreshed.id);
        if with_create_item {
            s.known_skills.insert(172, (1, true));
        }
        let (_, view) = build_user_info_and_view_with_stats(&refreshed, &world_data, 0, true);
        s.actor = Some(view);
        state.sessions.insert(1, s);
        state.char_to_conn.insert(refreshed.id, 1);
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: refreshed.id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 200.0,
            max_hp: 200.0,
            mp: max_mp as f32,
            max_mp: max_mp as f32,
            cp: max_cp as f32,
            max_cp: max_cp as f32,
            hp_regen: 2.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: refreshed.loc_x as f32,
            y: refreshed.loc_y as f32,
            z: refreshed.loc_z as f32,
            move_speed: 115.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });

        let rt = GameRuntime {
            opts: GameServerOptions::default(),
            world_data: Arc::clone(&world_data),
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(empty_world_state(17)),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
        };

        (dir, world_data, store, rt, state, refreshed.id)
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
    fn recipe_register_book_preview_craft_and_negative_guards() {
        let (_dir, _wd, store, rt, mut state, char_id) = setup_crafter("main", 10, true);
        let rec_item_id = store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .find(|i| i.self_id == 1666)
            .unwrap()
            .id;

        // 1. Register recipe 1 via UseItem -> consumes recipe scroll and persists recipe.
        let mut out = Vec::new();
        rt.on_use_item(&mut state, 1, rec_item_id as i32, &mut out);
        assert_eq!(state.sessions[&1].dwarven_recipes, vec![1]);
        assert!(store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .all(|i| i.self_id != 1666));

        // 2. Open Dwarven Recipe Book -> RecipeBookItemList (0xd6) with recipe 1 and maxMp=106.
        out.clear();
        rt.on_recipe_book_open(&mut state, 1, true, &mut out);
        let frames = unframe_opcodes(&out);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].1, 0xd6);
        let mut r = PacketReader::new(&frames[0].2);
        assert_eq!(r.read_d().unwrap(), 0); // dwarven
        assert_eq!(r.read_d().unwrap(), 106);
        assert_eq!(r.read_d().unwrap(), 1);
        assert_eq!(r.read_d().unwrap(), 1);

        // 3. Preview RecipeItemMakeInfo (0xae) -> 0xd7 with status=-1.
        out.clear();
        rt.on_recipe_item_make_info(&mut state, 1, 1, &mut out);
        let frames = unframe_opcodes(&out);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].1, 0xd7);
        let mut mr = PacketReader::new(&frames[0].2);
        assert_eq!(mr.read_d().unwrap(), 1);
        assert_eq!(mr.read_d().unwrap(), 0);
        assert_eq!(mr.read_d().unwrap(), 106);
        assert_eq!(mr.read_d().unwrap(), 106);
        assert_eq!(mr.read_d().unwrap(), -1);

        // 4. Craft Wooden Arrow -> consumes Stem & Iron Ore, deducts 30 MP, awards 500 Wooden Arrows, sends StatusUpdate + ItemsList + RecipeItemMakeInfo(status=1).
        out.clear();
        rt.on_recipe_item_make_self(&mut state, 1, 1, &mut out);
        let frames = unframe_opcodes(&out);
        assert!(frames.iter().any(|(_, op, _)| *op == 0x0e));
        assert!(frames.iter().any(|(_, op, _)| *op == 0x1b));
        let done = frames.iter().find(|(_, op, _)| *op == 0xd7).unwrap();
        let mut dr = PacketReader::new(&done.2);
        assert_eq!(dr.read_d().unwrap(), 1);
        assert_eq!(dr.read_d().unwrap(), 0);
        assert_eq!(dr.read_d().unwrap(), 76);
        assert_eq!(dr.read_d().unwrap(), 106);
        assert_eq!(dr.read_d().unwrap(), 1);

        let ch_after = store.lock().unwrap().character_by_id(char_id).unwrap();
        assert_eq!(
            ch_after.items.iter().find(|i| i.self_id == 17).unwrap().amount,
            500
        );
        assert!(ch_after
            .items
            .iter()
            .all(|i| i.self_id != 1864 && i.self_id != 1869));

        // 5. Negative guard: second craft with 0 materials fails with status=0 + ActionFailed and produces no extra arrows.
        out.clear();
        rt.on_recipe_item_make_self(&mut state, 1, 1, &mut out);
        let frames = unframe_opcodes(&out);
        assert!(frames.iter().any(|(_, op, _)| *op == 0x25));
        assert_eq!(
            store
                .lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.self_id == 17)
                .unwrap()
                .amount,
            500
        );
    }

    #[test]
    fn recipe_book_and_craft_reject_missing_skill_or_low_mp() {
        let (_dir, _wd, store, rt, mut state, char_id) = setup_crafter("guards", 1, false);
        // Non-crafter class without skill 172 and level 1 without skill 1320 cannot open common book.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().class_id = 0;
        let mut out = Vec::new();
        rt.on_recipe_book_open(&mut state, 1, true, &mut out);
        assert_eq!(unframe_opcodes(&out)[0].1, 0x25);
        out.clear();
        rt.on_recipe_book_open(&mut state, 1, false, &mut out);
        assert_eq!(unframe_opcodes(&out)[0].1, 0x25);

        // Restore dwarf crafter and give recipe 1, but drain MP below 30 -> craft must reject without consuming mats.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().class_id = 53;
        state.sessions.get_mut(&1).unwrap().dwarven_recipes.push(1);
        store
            .lock()
            .unwrap()
            .set_character_recipe(char_id, 1, "dwarven")
            .unwrap();
        let snap = state.hot_world.get_entity(char_id as u32).unwrap();
        let _ = state.hot_world.set_vitals(
            char_id as u32,
            snap.hp,
            snap.max_hp,
            10.0,
            snap.max_mp,
            snap.cp,
            snap.max_cp,
        );
        out.clear();
        rt.on_recipe_item_make_self(&mut state, 1, 1, &mut out);
        let frames = unframe_opcodes(&out);
        assert!(frames.iter().any(|(_, op, _)| *op == 0x25));
        assert_eq!(
            store
                .lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.self_id == 1864)
                .unwrap()
                .amount,
            4
        );
    }

    const GOLDEN_CRAFT_JSON: &str =
        include_str!("../../tests/fixtures/craft_manufacture_golden.json");

    fn craft_golden_entry(label: &str) -> (usize, String) {
        let root = crate::json::parse_json(GOLDEN_CRAFT_JSON).expect("parse craft golden");
        let arr = root.as_array().expect("craft golden array");
        let entry = arr
            .iter()
            .find(|e| e.get("label").and_then(|v| v.as_str()) == Some(label))
            .unwrap_or_else(|| panic!("missing golden label {label}"));
        let byte_len = entry
            .get("byteLen")
            .and_then(|v| v.as_i64())
            .expect("golden byteLen") as usize;
        let canonical_hex = entry
            .get("canonicalHex")
            .and_then(|v| v.as_str())
            .expect("golden canonicalHex")
            .to_string();
        (byte_len, canonical_hex)
    }

    fn assert_matches_craft_golden(label: &str, name: &str, raw: &[u8]) {
        let (exp_len, exp_hex) = craft_golden_entry(label);
        assert_eq!(raw.len(), exp_len, "{label}: byte length mismatch");
        assert_eq!(
            super::super::tests::canonicalize_packet_hex(name, raw),
            exp_hex,
            "{label}: canonicalHex mismatch"
        );
    }

    #[test]
    fn craft_packets_match_golden_byte_for_byte() {
        let book = encode_recipe_book_item_list(true, 106, &[1]);
        assert_matches_craft_golden("craft.RecipeBookItemList", "RecipeBookItemList", &book);

        let preview = encode_recipe_item_make_info(1, true, 106, 106, -1);
        assert_matches_craft_golden("craft.RecipeItemMakeInfo.preview", "RecipeItemMakeInfo", &preview);

        let success = encode_recipe_item_make_info(1, true, 76, 106, 1);
        assert_matches_craft_golden("craft.RecipeItemMakeInfo.success", "RecipeItemMakeInfo", &success);

        // Negative controls: different recipe ID, MP, or status must NOT match golden.
        let (_, exp_book_hex) = craft_golden_entry("craft.RecipeBookItemList");
        assert_ne!(
            super::super::tests::canonicalize_packet_hex(
                "RecipeBookItemList",
                &encode_recipe_book_item_list(true, 106, &[2]),
            ),
            exp_book_hex
        );
        let (_, exp_prev_hex) = craft_golden_entry("craft.RecipeItemMakeInfo.preview");
        assert_ne!(
            super::super::tests::canonicalize_packet_hex(
                "RecipeItemMakeInfo",
                &encode_recipe_item_make_info(1, true, 105, 106, -1),
            ),
            exp_prev_hex
        );
        let (_, exp_ok_hex) = craft_golden_entry("craft.RecipeItemMakeInfo.success");
        assert_ne!(
            super::super::tests::canonicalize_packet_hex(
                "RecipeItemMakeInfo",
                &encode_recipe_item_make_info(1, true, 76, 106, 0),
            ),
            exp_ok_hex
        );
    }

    #[test]
    fn live_craft_manufacture_flow_matches_golden_over_tcp() {
        use super::super::tests::{
            send_auth_login, send_char_selected, send_create_char, send_enter_world, send_logout,
            send_protocol_version, RawClient, TempDirGuard,
        };
        use l2_c4_protocol::wire::PacketWriter;

        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data =
            Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir"));
        let temp = TempDirGuard::new("craft_tcp");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        let store = Arc::new(Mutex::new(store));
        let admissions = SessionAdmissionBook::new();

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        };
        let mut server = GameServer::start(
            opts,
            Arc::clone(&world_data),
            Arc::clone(&store),
            admissions,
        )
        .unwrap();
        let port = server.local_port();

        // Create base dwarven fighter (`headless_2`).
        let mut c2 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c2, 656);
        assert_eq!(c2.recv_packet()[0], 0x00);
        send_auth_login(&mut c2, "headless_2", 0, 0);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_create_char(&mut c2, "WireDwarfC", 4, 0, 53);
        assert_eq!(c2.recv_packet()[0], 0x19);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_logout(&mut c2);
        assert_eq!(c2.recv_until_opcode(0x7e)[0], 0x7e);

        // Seed level=10, mp=200, Create Item (172) lv1, Recipe: Wooden Arrow (1666), Stem (1864 x 4), Iron Ore (1869 x 2).
        let dwarf_id = {
            let mut st = store.lock().unwrap();
            let d = st.character_by_name("WireDwarfC").unwrap();
            st.record_experience(d.id, 10, 0, 0, true).unwrap();
            st.record_vitals(d.id, 200.0, 200.0, 200.0, 200.0, 200.0, true)
                .unwrap();
            st.upsert_skills(
                d.id,
                &[NewSkillSpec {
                    self_id: 172,
                    name: "Create Item".to_string(),
                    passive: true,
                    level: 1,
                }],
            )
            .unwrap();
            st.add_item(
                d.id,
                AddItemSpec {
                    self_id: 1666,
                    name: "Recipe: Wooden Arrow".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            st.add_item(
                d.id,
                AddItemSpec {
                    self_id: 1864,
                    name: "Stem".to_string(),
                    amount: 4,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            st.add_item(
                d.id,
                AddItemSpec {
                    self_id: 1869,
                    name: "Iron Ore".to_string(),
                    amount: 2,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            d.id
        };

        let parse_items = |pkt: &[u8]| -> Vec<(i32, i32, i32)> {
            let mut ir = PacketReader::new(pkt);
            let _popup = ir.read_h().unwrap();
            let count = ir.read_h().unwrap() as usize;
            let mut out = Vec::with_capacity(count);
            for _ in 0..count {
                let _c1 = ir.read_h().unwrap();
                let obj_id = ir.read_d().unwrap();
                let self_id = ir.read_d().unwrap();
                let amount = ir.read_d().unwrap();
                let _c2 = ir.read_h().unwrap();
                let _unk1 = ir.read_h().unwrap();
                let _equipped = ir.read_h().unwrap();
                let _body_part = ir.read_d().unwrap();
                let _enchant = ir.read_h().unwrap();
                let _unk2 = ir.read_h().unwrap();
                out.push((obj_id, self_id, amount));
            }
            out
        };

        let mut c2 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c2, 656);
        assert_eq!(c2.recv_packet()[0], 0x00);
        send_auth_login(&mut c2, "headless_2", 0, 0);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_char_selected(&mut c2, 0);
        assert_eq!(c2.recv_packet()[0], 0x15);
        send_enter_world(&mut c2);
        assert_eq!(c2.recv_packet()[0], 0x04);
        let il_pkt = c2.recv_packet();
        assert_eq!(il_pkt[0], 0x1b);
        let items0 = parse_items(&il_pkt);
        let arrows_before: i32 = items0.iter().filter(|it| it.1 == 17).map(|it| it.2).sum();
        let rec_item = items0
            .iter()
            .find(|it| it.1 == 1666)
            .copied()
            .expect("Recipe: Wooden Arrow (1666)");

        // 1. Register recipe via UseItem (0x14) and wait for ItemsList refresh.
        let mut use_w = PacketWriter::new(0x14);
        use_w.write_d(rec_item.0);
        c2.send_packet(use_w.finish(false));
        let _ = c2.recv_until_opcode(0x1b);

        // 2. Open Dwarven Recipe Book (0xac, 0) -> RecipeBookItemList (0xd6) matching golden.
        let mut book_w = PacketWriter::new(0xac);
        book_w.write_d(0);
        c2.send_packet(book_w.finish(false));
        let book_pkt = c2.recv_until_opcode(0xd6);
        assert_matches_craft_golden("craft.RecipeBookItemList", "RecipeBookItemList", &book_pkt);

        // 3. Request RecipeItemMakeInfo (0xae, 1) -> RecipeItemMakeInfo (0xd7) preview matching golden.
        let mut info_w = PacketWriter::new(0xae);
        info_w.write_d(1);
        c2.send_packet(info_w.finish(false));
        let info_pkt = c2.recv_until_opcode(0xd7);
        assert_matches_craft_golden("craft.RecipeItemMakeInfo.preview", "RecipeItemMakeInfo", &info_pkt);

        // 4. Craft Wooden Arrow (0xaf, 1) -> RecipeItemMakeInfo (0xd7) success matching golden.
        let mut craft_w = PacketWriter::new(0xaf);
        craft_w.write_d(1);
        c2.send_packet(craft_w.finish(false));
        let done_pkt = c2.recv_until_opcode(0xd7);
        assert_matches_craft_golden("craft.RecipeItemMakeInfo.success", "RecipeItemMakeInfo", &done_pkt);

        c2.send_packet(PacketWriter::new(0x0f).finish(false));
        let items_after = parse_items(&c2.recv_until_opcode(0x1b));
        let arrows_after: i32 = items_after
            .iter()
            .filter(|it| it.1 == 17)
            .map(|it| it.2)
            .sum();
        assert_eq!(arrows_after, arrows_before + 500);
        assert_eq!(
            items_after
                .iter()
                .filter(|it| it.1 == 1864 || it.1 == 1869)
                .count(),
            0
        );

        // 5. Negative guard: 2nd craft with 0 materials must fail cleanly and produce no extra arrows.
        let mut no_mats_w = PacketWriter::new(0xaf);
        no_mats_w.write_d(1);
        c2.send_packet(no_mats_w.finish(false));
        assert_eq!(c2.recv_until_opcode(0x25)[0], 0x25);

        c2.send_packet(PacketWriter::new(0x0f).finish(false));
        let items_after2 = parse_items(&c2.recv_until_opcode(0x1b));
        let arrows_after2: i32 = items_after2
            .iter()
            .filter(|it| it.1 == 17)
            .map(|it| it.2)
            .sum();
        assert_eq!(arrows_after2, arrows_before + 500);
        assert_eq!(
            store
                .lock()
                .unwrap()
                .character_by_id(dwarf_id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.self_id == 17)
                .unwrap()
                .amount,
            500
        );

        send_logout(&mut c2);
        let _ = c2.recv_until_opcode(0x7e);
        server.close();
    }
}
