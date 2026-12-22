//! Ground item registry (`World.items`), `DropItem` (0x12), and `Action`-driven item pickup (`0x0d` / `0x12`).
//!
//! JS `World.items` has no time-based despawn timer (ground items persist until picked up).
//! To prevent unbounded growth on long-running worlds, `GroundItemWorld` enforces
//! `MAX_GROUND_ITEMS` by evicting the oldest entry when full and broadcasting `DeleteObject`.

use std::collections::{HashMap, VecDeque};

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_console_text, encode_delete_ob, encode_move_to_location,
    encode_pickup_item, encode_spawn_item, encode_stop_move, ConsoleParam,
};
use l2_items_core::paperdoll::{
    can_pickup_merge_stack, check_drop_item_allowed, is_drop_restricted, is_valid_item_row_amount,
    pickup_capacity_refusal, plan_item_spawn, stacks_merge_compatible, PickupRefusal,
};
use l2_party_core::PARTY_REWARD_RADIUS;

use crate::persistence::AddItemSpec;

use super::items::{item_is_wearable, refresh_actor_equipment_and_stats};
use super::*;

pub(super) const INITIAL_GROUND_ITEM_OBJECT_ID: u32 = 5_000_000;
pub(super) const MAX_GROUND_ITEMS: usize = 8192;

const PICKUP_BASE_REACH: f64 = 36.0;
const PICKUP_APPROACH_SHORT_STOP: f64 = 20.0;

const CONSOLE_PICKUP_ADENA_AMOUNT: i32 = 28;
const CONSOLE_PICKUP_AMOUNT_OF: i32 = 29;
const CONSOLE_PICKUP_SINGLE: i32 = 30;
const CONSOLE_INVENTORY_FULL: i32 = 129;
const CONSOLE_LOAD_LIMIT_EXCEEDED: i32 = 422;
const CONSOLE_PARAM_NUMBER: i32 = 1;
const CONSOLE_PARAM_ITEM: i32 = 3;
const ADENA_SELF_ID: u32 = 57;

#[derive(Clone, Debug)]
pub(super) struct GroundItem {
    pub id: u32,
    pub self_id: u32,
    pub name: String,
    pub amount: i64,
    pub enchant: i16,
    pub stackable: bool,
    pub mass: f64,
    pub x: i32,
    pub y: i32,
    pub z: i32,
    pub pet_data: Option<crate::persistence::PetDataRecord>,
}

impl GroundItem {
    pub(super) fn spawn_packet(&self) -> Vec<u8> {
        encode_spawn_item(
            self.id as i32,
            self.self_id as i32,
            self.x,
            self.y,
            self.z,
            i32::from(self.stackable),
            self.amount.clamp(0, i64::from(i32::MAX)) as i32,
        )
    }
}

pub(super) struct GroundItemWorld {
    next_id: u32,
    items: HashMap<u32, GroundItem>,
    order: VecDeque<u32>,
}

impl GroundItemWorld {
    pub(super) fn new() -> Self {
        Self {
            next_id: INITIAL_GROUND_ITEM_OBJECT_ID,
            items: HashMap::new(),
            order: VecDeque::new(),
        }
    }

    pub(super) fn clear(&mut self) {
        self.items.clear();
        self.order.clear();
    }

    #[inline]
    pub(super) fn contains(&self, id: u32) -> bool {
        self.items.contains_key(&id)
    }

    #[inline]
    pub(super) fn get(&self, id: u32) -> Option<&GroundItem> {
        self.items.get(&id)
    }

    #[cfg(test)]
    #[inline]
    pub(super) fn len(&self) -> usize {
        self.items.len()
    }

    fn alloc_id(&mut self) -> u32 {
        loop {
            let id = self.next_id;
            self.next_id = if self.next_id >= i32::MAX as u32 {
                INITIAL_GROUND_ITEM_OBJECT_ID
            } else {
                self.next_id + 1
            };
            if !self.items.contains_key(&id) {
                return id;
            }
        }
    }

    /// Inserts a new ground item, returning `(spawned_id, optional_evicted_id)`.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn spawn(
        &mut self,
        self_id: u32,
        name: String,
        amount: i64,
        enchant: i16,
        stackable: bool,
        mass: f64,
        x: i32,
        y: i32,
        z: i32,
    ) -> (u32, Option<u32>) {
        self.spawn_with_pet_data(self_id, name, amount, enchant, stackable, mass, x, y, z, None)
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn spawn_with_pet_data(
        &mut self,
        self_id: u32,
        name: String,
        amount: i64,
        enchant: i16,
        stackable: bool,
        mass: f64,
        x: i32,
        y: i32,
        z: i32,
        pet_data: Option<crate::persistence::PetDataRecord>,
    ) -> (u32, Option<u32>) {
        let mut evicted = None;
        if self.items.len() >= MAX_GROUND_ITEMS {
            // Prefer evicting non-pet items so dropped pet collars never lose pet_data.
            let mut deferred = Vec::new();
            while let Some(oldest_id) = self.order.pop_front() {
                if let Some(entry) = self.items.get(&oldest_id) {
                    if entry.pet_data.is_some() {
                        deferred.push(oldest_id);
                        continue;
                    }
                    self.items.remove(&oldest_id);
                    evicted = Some(oldest_id);
                    break;
                }
            }
            for id in deferred.into_iter().rev() {
                self.order.push_front(id);
            }
            if evicted.is_none() {
                while let Some(oldest_id) = self.order.pop_front() {
                    if self.items.remove(&oldest_id).is_some() {
                        evicted = Some(oldest_id);
                        break;
                    }
                }
            }
        }
        let id = self.alloc_id();
        self.items.insert(
            id,
            GroundItem {
                id,
                self_id,
                name,
                amount,
                enchant,
                stackable,
                mass,
                x,
                y,
                z,
                pet_data,
            },
        );
        self.order.push_back(id);
        (id, evicted)
    }

    pub(super) fn take(&mut self, id: u32) -> Option<GroundItem> {
        self.items.remove(&id)
    }
}

fn delete_ground_item_for_viewers(
    state: &mut WorldState,
    ground_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    state.aoi_grid.remove(ground_id);
    let del_pkt = encode_delete_ob(ground_id as i32);
    for (&cid, session) in state.sessions.iter_mut() {
        if session.phase != ConnPhase::InWorld {
            continue;
        }
        if session.known_ground_items.remove(&ground_id) {
            if let Some(framed) = session.frame_outbound(&del_pkt) {
                outbound.push(OutboundCmd::Send(cid, framed));
            }
        }
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_ground_item_and_notify(
    state: &mut WorldState,
    source_conn_id: Option<u64>,
    aoi_radius: f64,
    self_id: u32,
    name: String,
    amount: i64,
    enchant: i16,
    stackable: bool,
    mass: f64,
    x: i32,
    y: i32,
    z: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> u32 {
    spawn_ground_item_and_notify_with_pet(
        state,
        source_conn_id,
        aoi_radius,
        self_id,
        name,
        amount,
        enchant,
        stackable,
        mass,
        x,
        y,
        z,
        None,
        outbound,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn spawn_ground_item_and_notify_with_pet(
    state: &mut WorldState,
    source_conn_id: Option<u64>,
    aoi_radius: f64,
    self_id: u32,
    name: String,
    amount: i64,
    enchant: i16,
    stackable: bool,
    mass: f64,
    x: i32,
    y: i32,
    z: i32,
    pet_data: Option<crate::persistence::PetDataRecord>,
    outbound: &mut Vec<OutboundCmd>,
) -> u32 {
    let (ground_id, evicted_id) = state
        .ground_items
        .spawn_with_pet_data(self_id, name, amount, enchant, stackable, mass, x, y, z, pet_data);
    if let Some(evicted) = evicted_id {
        delete_ground_item_for_viewers(state, evicted, outbound);
    }

    state
        .aoi_grid
        .upsert(ground_id, f64::from(x), f64::from(y));
    let spawn_pkt = state
        .ground_items
        .get(ground_id)
        .expect("just inserted ground item")
        .spawn_packet();

    let radius_sq = aoi_radius * aoi_radius;
    state.aoi_scratch_ids.clear();
    for (&char_id, &cid) in &state.char_to_conn {
        let is_source = source_conn_id == Some(cid);
        let in_view = state.hot_world.get_entity(char_id as u32).is_some_and(|psnap| {
            let dx = f64::from(psnap.x) - f64::from(x);
            let dy = f64::from(psnap.y) - f64::from(y);
            dx * dx + dy * dy <= radius_sq
        });
        if is_source || in_view {
            state.aoi_scratch_ids.push(char_id as u32);
        }
    }

    for i in 0..state.aoi_scratch_ids.len() {
        let cid = i64::from(state.aoi_scratch_ids[i]);
        let Some(&viewer_conn) = state.char_to_conn.get(&cid) else {
            continue;
        };
        queue_send(&mut state.sessions, viewer_conn, &spawn_pkt, outbound);
        if let Some(session) = state.sessions.get_mut(&viewer_conn) {
            session.known_ground_items.insert(ground_id);
        }
    }

    ground_id
}

pub(super) fn transmit_pickup_console_text(
    state: &mut WorldState,
    conn_id: u64,
    self_id: u32,
    amount: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let clamped_amount = amount.clamp(0, i64::from(i32::MAX)) as i32;
    let pkt = if amount > 1 {
        if self_id == ADENA_SELF_ID {
            encode_console_text(
                CONSOLE_PICKUP_ADENA_AMOUNT,
                &[ConsoleParam::Int {
                    kind: CONSOLE_PARAM_NUMBER,
                    value: clamped_amount,
                }],
            )
        } else {
            encode_console_text(
                CONSOLE_PICKUP_AMOUNT_OF,
                &[
                    ConsoleParam::Int {
                        kind: CONSOLE_PARAM_ITEM,
                        value: self_id as i32,
                    },
                    ConsoleParam::Int {
                        kind: CONSOLE_PARAM_NUMBER,
                        value: clamped_amount,
                    },
                ],
            )
        }
    } else {
        encode_console_text(
            CONSOLE_PICKUP_SINGLE,
            &[ConsoleParam::Int {
                kind: CONSOLE_PARAM_ITEM,
                value: self_id as i32,
            }],
        )
    };
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

#[inline]
fn item_wire_props(world_data: &LoadedWorldData, self_id: u32) -> (bool, f64) {
    world_data
        .item_wire
        .get(&self_id)
        .map(|w| (w.stackable, w.mass.max(0.0)))
        .unwrap_or((self_id == ADENA_SELF_ID, 0.0))
}

fn send_self_load_status_update(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, cur_load, max_load)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .map(|a| (a.char_id, a.cur_load, a.max_load))
    else {
        return;
    };
    let Some(snap) = state.hot_world.get_entity(char_id as u32) else {
        return;
    };
    let pkt = build_self_vitals_and_load_status_update(
        char_id as i32,
        f64::from(snap.hp),
        f64::from(snap.max_hp),
        f64::from(snap.mp),
        f64::from(snap.max_mp),
        f64::from(snap.cp),
        f64::from(snap.max_cp),
        cur_load,
        max_load,
    );
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

impl GameRuntime {
    #[allow(clippy::too_many_arguments)]
    pub(super) fn on_drop_item(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        item_id: i32,
        count: i32,
        loc_x: i32,
        loc_y: i32,
        loc_z: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, is_alive, actor_x, actor_y, actor_z)) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let actor = s.actor.as_ref()?;
                let snap = state.hot_world.get_entity(actor.char_id as u32)?;
                Some((
                    actor.char_id,
                    (snap.flags & FLAG_ALIVE) != 0,
                    f64::from(snap.x),
                    f64::from(snap.y),
                    f64::from(snap.z),
                ))
            })
        else {
            return;
        };

        if !is_alive
            || item_id <= 0
            || count < 1
            || !coords_within_world_bounds(loc_x, loc_y, loc_z)
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let dx = f64::from(loc_x) - actor_x;
        let dy = f64::from(loc_y) - actor_y;
        let dz = f64::from(loc_z) - actor_z;

        let dropped_info: (u32, String, i16, bool, f64, bool, Option<crate::persistence::PetDataRecord>) = {
            let Ok(mut st) = self.store.lock() else {
                return;
            };
            let pet_locked =
                super::summon::is_pet_control_item_locked(state, &st, char_id, i64::from(item_id));
            let Some(ch) = st.character_by_id(char_id) else {
                return;
            };
            let Some(item) = ch
                .items
                .iter()
                .find(|it| it.id == i64::from(item_id) && it.amount > 0)
            else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };

            let (stackable, mass) = item_wire_props(&self.world_data, item.self_id);
            let amount_req = i64::from(count);
            let restricted = is_drop_restricted(item.self_id)
                || super::olympiad::is_hero_weapon_undroppable(item.self_id);
            if check_drop_item_allowed(
                is_alive,
                amount_req,
                item.amount,
                stackable,
                dx,
                dy,
                dz,
                restricted,
                pet_locked,
            )
            .is_err()
                || !l2_items_core::eligibility::is_droppable_item(item.self_id, pet_locked, true)
                || !is_valid_item_row_amount(stackable, amount_req)
            {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }

            let spawn_plan = plan_item_spawn(stackable, amount_req, i32::from(item.enchant));
            let self_id = item.self_id;
            let item_name = item.name.clone();
            let enchant = spawn_plan.dropped_enchant as i16;
            let was_equipped = item.equipped;
            let Ok((_, saved_pet)) =
                st.consume_item_taking_pet_data(char_id, item.id, amount_req, stackable)
            else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            (self_id, item_name, enchant, stackable, mass, was_equipped, saved_pet)
        };

        let (self_id, item_name, enchant, stackable, mass, was_equipped, saved_pet) = dropped_info;
        refresh_actor_equipment_and_stats(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            was_equipped,
            was_equipped,
            true,
            outbound,
        );
        send_self_load_status_update(state, conn_id, outbound);

        spawn_ground_item_and_notify_with_pet(
            state,
            Some(conn_id),
            self.opts.aoi_radius,
            self_id,
            item_name,
            i64::from(count),
            enchant,
            stackable,
            mass,
            loc_x,
            loc_y,
            loc_z,
            saved_pet,
            outbound,
        );
    }

    pub(super) fn on_pickup_request(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        ground_id: u32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let now_ms = state.wall_clock.now_ms();
        let Some((
            char_id,
            player_radius,
            run_speed,
            walk_speed,
            walking,
            prev_head,
            is_alive,
            is_blocked,
            already_picking,
        )) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                let actor = s.actor.as_ref()?;
                let snap = state.hot_world.get_entity(actor.char_id as u32)?;
                let blocked = s.combat.active_cast.is_some() || s.combat.swing_end_ms > now_ms;
                Some((
                    actor.char_id,
                    actor.radius,
                    actor.run_speed,
                    actor.walk_speed,
                    s.walking,
                    actor.head,
                    (snap.flags & FLAG_ALIVE) != 0,
                    blocked,
                    s.pickup_approach == Some(ground_id),
                ))
            })
        else {
            return;
        };

        if !is_alive || is_blocked {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if already_picking {
            return;
        }

        let Some((ix, iy, iz)) = state
            .ground_items
            .get(ground_id)
            .map(|g| (g.x, g.y, g.z))
        else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };

        cancel_player_attack_and_approach(state, conn_id);

        let player_id = char_id as u32;
        let Some(psnap) = state.hot_world.get_entity(player_id) else {
            return;
        };
        let px = f64::from(psnap.x);
        let py = f64::from(psnap.y);
        let pz = f64::from(psnap.z);

        let dx = f64::from(ix) - px;
        let dy = f64::from(iy) - py;
        let dist = (dx * dx + dy * dy).sqrt();
        let reach = PICKUP_BASE_REACH + player_radius.max(0.0);

        if dist <= reach {
            execute_pickup_now(&self.world_data, &self.store, state, conn_id, ground_id, outbound);
            return;
        }

        let ratio = (dist - PICKUP_APPROACH_SHORT_STOP).max(0.0) / dist;
        let stop_x = (px + dx * ratio).round() as i32;
        let stop_y = (py + dy * ratio).round() as i32;
        let new_head = compute_l2_heading(dx, dy, prev_head);

        if let Some(session) = state.sessions.get_mut(&conn_id) {
            if let Some(actor) = session.actor.as_mut() {
                actor.head = new_head;
            }
            session.pickup_approach = Some(ground_id);
        }

        let _ = state.hot_world.set_destination(
            player_id,
            stop_x as f32,
            stop_y as f32,
            iz as f32,
            if walking { walk_speed } else { run_speed } as f32,
        );
        let move_pkt = encode_move_to_location(
            char_id as i32,
            stop_x,
            stop_y,
            iz,
            f64_to_i32(px),
            f64_to_i32(py),
            f64_to_i32(pz),
        );
        broadcast_to_player_and_viewers(state, conn_id, &move_pkt, outbound);
    }
}

pub(super) fn tick_ground_pickups(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    arrived_set: &HashSet<u32>,
    outbound: &mut Vec<OutboundCmd>,
) {
    let pending: Vec<(u64, u32, f64, bool)> = state
        .sessions
        .iter()
        .filter_map(|(&cid, s)| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let ground_id = s.pickup_approach?;
            let actor = s.actor.as_ref()?;
            let snap = state.hot_world.get_entity(actor.char_id as u32)?;
            let alive = (snap.flags & FLAG_ALIVE) != 0;
            let reach = PICKUP_BASE_REACH + actor.radius.max(0.0);
            Some((cid, ground_id, reach, alive))
        })
        .collect();

    for (conn_id, ground_id, reach, alive) in pending {
        if !alive {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.pickup_approach = None;
            }
            continue;
        }
        let Some((ix, iy)) = state.ground_items.get(ground_id).map(|g| (g.x, g.y)) else {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.pickup_approach = None;
                s.known_ground_items.remove(&ground_id);
            }
            let fail = encode_action_failed();
            let del = encode_delete_ob(ground_id as i32);
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            queue_send(&mut state.sessions, conn_id, &del, outbound);
            continue;
        };
        let Some(player_id) = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref().map(|a| a.char_id as u32))
        else {
            continue;
        };
        let Some(psnap) = state.hot_world.get_entity(player_id) else {
            continue;
        };
        let dx = f64::from(ix) - f64::from(psnap.x);
        let dy = f64::from(iy) - f64::from(psnap.y);
        if (dx * dx + dy * dy).sqrt() <= reach || arrived_set.contains(&player_id) {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.pickup_approach = None;
            }
            let _ = state.hot_world.stop_movement(player_id);
            execute_pickup_now(world_data, store, state, conn_id, ground_id, outbound);
        }
    }
}

fn execute_pickup_now(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    ground_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, race, head, expand_inv_level, max_load)) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
        .and_then(|s| {
            s.actor.as_ref().map(|a| {
                (
                    a.char_id,
                    a.race,
                    a.head,
                    a.expand_inventory_level,
                    a.max_load,
                )
            })
        })
    else {
        return;
    };

    let Some(psnap) = state.hot_world.get_entity(char_id as u32) else {
        return;
    };
    if (psnap.flags & FLAG_ALIVE) == 0 {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    let Some((g_self_id, g_amount, g_stackable, g_mass, gx, gy, gz, g_has_pet_data)) = state
        .ground_items
        .get(ground_id)
        .map(|g| (g.self_id, g.amount, g.stackable, g.mass, g.x, g.y, g.z, g.pet_data.is_some()))
    else {
        let fail = encode_action_failed();
        let del = encode_delete_ob(ground_id as i32);
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        queue_send(&mut state.sessions, conn_id, &del, outbound);
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.known_ground_items.remove(&ground_id);
        }
        return;
    };

    // Resolve party loot recipient (`party.loot_allocation`) before checking
    // capacity or claiming the item so a full inventory never consumes the drop
    // or advances the turn cursor.
    let party_alloc = state.sim.parties.group_for_char(char_id).and_then(|(pid, group)| {
        if group.roster.len() <= 1 {
            return None;
        }
        let dist = group.roster.distribution();
        let mut eligible = Vec::with_capacity(group.roster.len());
        for &member_id in group.roster.members() {
            let Some(&mconn) = state.char_to_conn.get(&member_id) else {
                continue;
            };
            let online = state
                .sessions
                .get(&mconn)
                .is_some_and(|s| s.phase == ConnPhase::InWorld && s.actor.is_some());
            if !online {
                continue;
            }
            let Some(msnap) = state.hot_world.get_entity(member_id as u32) else {
                continue;
            };
            if (msnap.flags & FLAG_ALIVE) == 0 {
                continue;
            }
            let dx = f64::from(msnap.x) - f64::from(gx);
            let dy = f64::from(msnap.y) - f64::from(gy);
            let dz = f64::from(msnap.z) - f64::from(gz);
            if dx * dx + dy * dy + dz * dz < PARTY_REWARD_RADIUS * PARTY_REWARD_RADIUS {
                eligible.push(member_id);
            }
        }
        Some((pid, dist, eligible))
    });
    let (recipient_conn_id, recipient_char_id, rec_race, rec_expand_inv_level, rec_max_load, commit_cursor) =
        if let Some((pid, dist, eligible)) = party_alloc {
            let roll = if matches!(dist, 1 | 2) && eligible.len() > 1 {
                let raw = state.npc_world.rng.next_f64();
                let scaled = (raw.clamp(0.0, 1.0 - f64::EPSILON) * (eligible.len() as f64)).floor();
                scaled as usize
            } else {
                0
            };
            let (cand_char_id, next_cursor) =
                state
                    .sim
                    .parties
                    .preview_party_loot(pid, false, &eligible, roll, char_id);
            let cand_conn = state
                .char_to_conn
                .get(&cand_char_id)
                .copied()
                .and_then(|cid| {
                    state
                        .sessions
                        .get(&cid)
                        .filter(|s| s.phase == ConnPhase::InWorld)
                        .and_then(|s| s.actor.as_ref().map(|a| (cid, a.char_id, a.race, a.expand_inventory_level, a.max_load)))
                });
            match cand_conn {
                Some((rc, rchar, rrace, rexp, rmax)) => {
                    (rc, rchar, rrace, rexp, rmax, Some((pid, next_cursor)))
                }
                None => (conn_id, char_id, race, expand_inv_level, max_load, None),
            }
        } else {
            (conn_id, char_id, race, expand_inv_level, max_load, None)
        };

    // Capacity check matching PickupCapacity.js before claiming the ground item.
    let refusal = {
        let Ok(st) = store.lock() else {
            return;
        };
        let Some(ch) = st.character_by_id(recipient_char_id) else {
            return;
        };
        // Check `pet_data` directly when present in persistence so pickup
        // never merges a pet-bearing row with a regular stack (`TON14/L2Solo#337`).
        let mut slots: usize = 0;
        let mut load = 0.0f64;
        let mut held_stack = false;
        let mut stack_overflow = false;
        for item in &ch.items {
            if item.amount <= 0 {
                continue;
            }
            let (it_stack, it_mass) = item_wire_props(world_data, item.self_id);
            if it_stack {
                slots = slots.saturating_add(1);
                let row_has_pet = st.item_has_pet_data(item.id).unwrap_or(true);
                if g_stackable
                    && stacks_merge_compatible(
                        item.self_id,
                        i32::from(item.enchant),
                        row_has_pet,
                        g_self_id,
                        0,
                        g_has_pet_data,
                    )
                    && !held_stack
                {
                    held_stack = true;
                    if !can_pickup_merge_stack(item.amount, g_amount) {
                        stack_overflow = true;
                    }
                }
            } else {
                slots = slots.saturating_add(usize::try_from(item.amount).unwrap_or(1));
            }
            if it_mass > 0.0 {
                load += (item.amount as f64) * it_mass;
            }
        }
        if stack_overflow {
            Some(PickupRefusal::Slots)
        } else {
            let limit = inventory_limit(rec_race, rec_expand_inv_level).max(0) as usize;
            pickup_capacity_refusal(
                slots,
                load,
                limit,
                rec_max_load,
                held_stack,
                g_stackable,
                g_mass,
                g_amount,
            )
        }
    };

    if let Some(reason) = refusal {
        let fail = encode_action_failed();
        let msg_id = match reason {
            PickupRefusal::Slots => CONSOLE_INVENTORY_FULL,
            PickupRefusal::Weight => CONSOLE_LOAD_LIMIT_EXCEEDED,
        };
        let txt = encode_console_text(msg_id, &[]);
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        queue_send(&mut state.sessions, recipient_conn_id, &txt, outbound);
        return;
    }

    // Persist award BEFORE deleting the ground item or broadcasting pickup so
    // any DB error / stack overflow never destroys the drop (`TON14/L2Solo#338`).
    let Some(claimed) = state.ground_items.get(ground_id).cloned() else {
        return;
    };
    let add_res = {
        let Ok(mut st) = store.lock() else {
            return;
        };
        let slot = if item_is_wearable(world_data, claimed.self_id) {
            world_data
                .item_wire
                .get(&claimed.self_id)
                .map(|w| w.slot as i32)
                .unwrap_or(0)
        } else {
            0
        };
        st.add_item_with_pet_data(
            recipient_char_id,
            AddItemSpec {
                self_id: claimed.self_id,
                name: claimed.name.clone(),
                amount: claimed.amount,
                enchant: claimed.enchant,
                slot,
                stackable: claimed.stackable,
            },
            claimed.pet_data.as_ref(),
        )
    };
    if add_res.is_err() {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    // C4 clears pending Action before pickup animation (`PickupExec.js`).
    let fail_clear = encode_action_failed();
    queue_send(&mut state.sessions, conn_id, &fail_clear, outbound);

    let px = f64_to_i32(f64::from(psnap.x));
    let py = f64_to_i32(f64::from(psnap.y));
    let pz = f64_to_i32(f64::from(psnap.z));
    let stop_pkt = encode_stop_move(char_id as i32, px, py, pz, head);
    broadcast_to_player_and_viewers(state, conn_id, &stop_pkt, outbound);

    let pickup_pkt = encode_pickup_item(char_id as i32, ground_id as i32, gx, gy, gz);
    broadcast_to_player_and_viewers(state, conn_id, &pickup_pkt, outbound);

    let _ = state.ground_items.take(ground_id);
    delete_ground_item_for_viewers(state, ground_id, outbound);
    if let Some((pid, next_cursor)) = commit_cursor {
        state.sim.parties.commit_party_loot_cursor(pid, next_cursor);
    }

    refresh_actor_equipment_and_stats(
        world_data,
        store,
        state,
        recipient_conn_id,
        true,
        false,
        true,
        outbound,
    );
    transmit_pickup_console_text(
        state,
        recipient_conn_id,
        claimed.self_id,
        claimed.amount,
        outbound,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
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
                "l2_server_ground_{tag}_{}_{nanos}",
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
        }
    }

    fn setup_drop_world(
        tag: &str,
    ) -> (
        LocalTempDir,
        Arc<Mutex<WorldStore>>,
        GameRuntime,
        WorldState,
        i64,
        i64,
        i32,
        i32,
        i32,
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
                name: "DropHero".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 1,
                hp: 50.0,
                max_hp: 126.4,
                mp: 25.0,
                max_mp: 38.4,
                cp: 50.56,
                max_cp: 50.56,
                loc_x: spawn.loc_x,
                loc_y: spawn.loc_y,
                loc_z: spawn.loc_z,
                starter_items: vec![
                    NewItemSpec {
                        self_id: 1060,
                        name: "Lesser Healing Potion".to_string(),
                        amount: 5,
                        equipped: false,
                        slot: 0,
                        class1: 4,
                        class2: 5,
                    },
                    NewItemSpec {
                        self_id: 5789,
                        name: "Beginner Soulshot".to_string(),
                        amount: 100,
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
                name: "DropPeer".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 1,
                hp: 50.0,
                max_hp: 126.4,
                mp: 25.0,
                max_mp: 38.4,
                cp: 50.56,
                max_cp: 50.56,
                loc_x: spawn.loc_x + 50,
                loc_y: spawn.loc_y,
                loc_z: spawn.loc_z,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();

        let store = Arc::new(Mutex::new(store));
        let mut state = empty_world_state();
        for (cid, ch) in [(1u64, &ch1), (2u64, &ch2)] {
            let mut s = ConnSession::new([0u8; 8]);
            s.phase = ConnPhase::InWorld;
            s.username = Some(ch.username.clone());
            s.selected_char_id = Some(ch.id);
            let (_, view) = build_user_info_and_view_with_stats(ch, &world_data, 0, true);
            s.actor = Some(view);
            state.sessions.insert(cid, s);
            state.char_to_conn.insert(ch.id, cid);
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
            state
                .aoi_grid
                .upsert(ch.id as u32, f64::from(ch.loc_x), f64::from(ch.loc_y));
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
            perf: Default::default(),
        };

        (
            dir,
            store,
            rt,
            state,
            ch1.id,
            ch2.id,
            spawn.loc_x,
            spawn.loc_y,
            spawn.loc_z,
        )
    }

    fn packets_for(cmds: &[OutboundCmd]) -> Vec<(u64, u8, Vec<u8>)> {
        cmds.iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(cid, frame) => {
                    let body = unframe_body(frame).ok()?.to_vec();
                    Some((*cid, body[0], body))
                }
                _ => None,
            })
            .collect()
    }

    #[test]
    fn ground_item_world_is_bounded_and_evicts_oldest() {
        let mut world = GroundItemWorld::new();
        let mut first_id = 0u32;
        for i in 0..MAX_GROUND_ITEMS {
            let (id, evicted) = world.spawn(
                57,
                "Adena".to_string(),
                100,
                0,
                true,
                0.0,
                i as i32,
                0,
                0,
            );
            if i == 0 {
                first_id = id;
            }
            assert_eq!(evicted, None);
        }
        assert_eq!(world.len(), MAX_GROUND_ITEMS);

        let (overflow_id, evicted) =
            world.spawn(57, "Adena".to_string(), 100, 0, true, 0.0, 9999, 0, 0);
        assert_eq!(evicted, Some(first_id));
        assert!(!world.contains(first_id));
        assert!(world.contains(overflow_id));
        assert_eq!(world.len(), MAX_GROUND_ITEMS);

        let taken = world.take(overflow_id).unwrap();
        assert_eq!(taken.amount, 100);
        assert!(!world.contains(overflow_id));
    }

    #[test]
    fn drop_and_pickup_update_inventory_load_aoi_and_respect_guards() {
        let (_dir, store, rt, mut state, ch1_id, _ch2_id, x, y, z) = setup_drop_world("drop_pick");
        let (potion_id, restricted_id) = {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(ch1_id).unwrap();
            (
                ch.items.iter().find(|i| i.self_id == 1060).unwrap().id,
                ch.items.iter().find(|i| i.self_id == 5789).unwrap().id,
            )
        };

        // Negative guards: bogus item, count=0, out-of-range drop, restricted beginner shot.
        let mut out = Vec::new();
        rt.on_drop_item(&mut state, 1, 999_999, 1, x, y, z, &mut out);
        assert_eq!(packets_for(&out)[0].1, 0x25);
        out.clear();
        rt.on_drop_item(&mut state, 1, potion_id as i32, 0, x, y, z, &mut out);
        assert_eq!(packets_for(&out)[0].1, 0x25);
        out.clear();
        rt.on_drop_item(&mut state, 1, potion_id as i32, 1, x + 500, y, z, &mut out);
        assert_eq!(packets_for(&out)[0].1, 0x25);
        out.clear();
        rt.on_drop_item(&mut state, 1, restricted_id as i32, 1, x, y, z, &mut out);
        assert_eq!(packets_for(&out)[0].1, 0x25);

        // Positive drop of 1 potion -> SpawnItem (0x0b) to both self & peer, StatusUpdate (0x0e) with curLoad, ItemsList (0x1b).
        out.clear();
        rt.on_drop_item(&mut state, 1, potion_id as i32, 1, x, y, z, &mut out);
        let pkts = packets_for(&out);
        assert!(pkts.iter().any(|(c, op, _)| *c == 1 && *op == 0x0b));
        assert!(pkts.iter().any(|(c, op, _)| *c == 2 && *op == 0x0b));
        assert!(pkts.iter().any(|(c, op, _)| *c == 1 && *op == 0x0e));
        assert!(pkts.iter().any(|(c, op, _)| *c == 1 && *op == 0x1b));
        let ground_id = *state.sessions[&1].known_ground_items.iter().next().unwrap();

        // Pickup from out-of-reach starts approach, then tick arrival completes pickup.
        let (far_ground, _) = state.ground_items.spawn(
            1060,
            "Lesser Healing Potion".to_string(),
            2,
            0,
            true,
            5.0,
            x + 100,
            y,
            z,
        );
        state.sessions.get_mut(&1).unwrap().known_ground_items.insert(far_ground);
        out.clear();
        rt.on_action(&mut state, 1, far_ground as i32, &mut out);
        assert_eq!(state.sessions[&1].pickup_approach, Some(far_ground));
        assert!(packets_for(&out).iter().any(|(c, op, _)| *c == 1 && *op == 0x01));

        // Simulate arrival in tick_ground_pickups.
        let _ = state.hot_world.set_position(ch1_id as u32, (x + 80) as f32, y as f32, z as f32);
        out.clear();
        tick_ground_pickups(&rt.world_data, &store, &mut state, &HashSet::new(), &mut out);
        let pick_pkts = packets_for(&out);
        assert!(pick_pkts.iter().any(|(c, op, _)| *c == 1 && *op == 0x0d));
        assert!(pick_pkts.iter().any(|(c, op, _)| *c == 1 && *op == 0x12));
        assert!(!state.ground_items.contains(far_ground));

        // Immediate pickup of the first dropped potion -> count conserved (5 - 1 + 2 + 1 = 7).
        let _ = state.hot_world.set_position(ch1_id as u32, x as f32, y as f32, z as f32);
        out.clear();
        rt.on_action(&mut state, 1, ground_id as i32, &mut out);
        let imm_pkts = packets_for(&out);
        assert!(imm_pkts.iter().any(|(c, op, _)| *c == 1 && *op == 0x0d));
        assert!(imm_pkts.iter().any(|(c, op, _)| *c == 2 && *op == 0x12));
        assert_eq!(
            store
                .lock()
                .unwrap()
                .character_by_id(ch1_id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.self_id == 1060)
                .unwrap()
                .amount,
            7
        );

        // Weight-limit refusal leaves ground item intact and emits ConsoleText(422).
        let (heavy_id, _) = state.ground_items.spawn(
            2369,
            "Squire's Sword".to_string(),
            1,
            0,
            false,
            200_000.0,
            x,
            y,
            z,
        );
        state.sessions.get_mut(&1).unwrap().known_ground_items.insert(heavy_id);
        out.clear();
        rt.on_action(&mut state, 1, heavy_id as i32, &mut out);
        let heavy_pkts = packets_for(&out);
        assert!(heavy_pkts.iter().any(|(c, op, _)| *c == 1 && *op == 0x25));
        assert!(heavy_pkts.iter().any(|(c, op, _)| *c == 1 && *op == 0x64));
        assert!(state.ground_items.contains(heavy_id));

        // Stack overflow refusal at MAX_STACK leaves ground item intact (TON14/L2Solo#338).
        {
            let mut st = store.lock().unwrap();
            let _ = st.add_item(
                ch1_id,
                AddItemSpec {
                    self_id: 1060,
                    name: "Healing Potion".to_string(),
                    amount: i64::from(i32::MAX) - 10,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            );
        }
        let (overflow_id, _) = state.ground_items.spawn(
            1060,
            "Healing Potion".to_string(),
            20,
            0,
            true,
            5.0,
            x,
            y,
            z,
        );
        state.sessions.get_mut(&1).unwrap().known_ground_items.insert(overflow_id);
        out.clear();
        rt.on_action(&mut state, 1, overflow_id as i32, &mut out);
        assert!(
            state.ground_items.contains(overflow_id),
            "stack overflow pickup must not destroy ground item"
        );
        let ov_pkts = packets_for(&out);
        assert!(ov_pkts.iter().any(|(c, op, _)| *c == 1 && *op == 0x25));
    }

    #[test]
    fn pet_collar_drop_and_pickup_preserves_metadata_and_blocks_dead_pet() {
        let (_dir, store, rt, mut state, ch1_id, _ch2_id, x, y, z) =
            setup_drop_world("pet_collar_meta");
        let collar_id = {
            let mut st = store.lock().unwrap();
            let created = st
                .add_item(
                    ch1_id,
                    AddItemSpec {
                        self_id: 2375,
                        name: "Wolf Collar".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap();
            let cid = created[0].id;
            st.save_pet_data(&crate::persistence::PetDataRecord {
                object_id: cid,
                npc_id: 12077,
                level: 25,
                exp: 12345,
                sp: 0,
                hp: 300.0,
                mp: 50.0,
                fed: 800,
                dead: true,
                lost_exp: 0,
                name: "DeadWolf".to_string(),
            })
            .unwrap();
            cid
        };

        // Negative control: dead pet collar is pet-locked and cannot be dropped.
        let mut out = Vec::new();
        rt.on_drop_item(&mut state, 1, collar_id as i32, 1, x, y, z, &mut out);
        assert!(packets_for(&out).iter().any(|(c, op, _)| *c == 1 && *op == 0x25));
        assert!(store
            .lock()
            .unwrap()
            .character_by_id(ch1_id)
            .unwrap()
            .items
            .iter()
            .any(|i| i.id == collar_id));

        // Positive control: alive pet collar can be dropped and picked up preserving pet_data.
        {
            let mut st = store.lock().unwrap();
            let mut rec = st.load_pet_data(collar_id).unwrap().unwrap();
            rec.dead = false;
            rec.name = "AliveWolf".to_string();
            st.save_pet_data(&rec).unwrap();
        }
        out.clear();
        rt.on_drop_item(&mut state, 1, collar_id as i32, 1, x, y, z, &mut out);
        let spawned = state
            .ground_items
            .items
            .values()
            .find(|g| g.self_id == 2375)
            .map(|g| g.id)
            .expect("collar dropped to ground");
        assert!(store.lock().unwrap().load_pet_data(collar_id).unwrap().is_none());

        out.clear();
        rt.on_action(&mut state, 1, spawned as i32, &mut out);
        assert!(!state.ground_items.contains(spawned));
        let new_collar_id = store
            .lock()
            .unwrap()
            .character_by_id(ch1_id)
            .unwrap()
            .items
            .iter()
            .find(|i| i.self_id == 2375)
            .expect("collar picked up")
            .id;
        let preserved = store
            .lock()
            .unwrap()
            .load_pet_data(new_collar_id)
            .unwrap()
            .expect("pet_data preserved on new item id");
        assert_eq!(preserved.name, "AliveWolf");
        assert_eq!(preserved.level, 25);
        assert_eq!(preserved.exp, 12345);

        // Positive/negative control for atomic persistence helpers and eviction preference.
        let mut world = GroundItemWorld::new();
        let (pet_g, _) = world.spawn_with_pet_data(
            2375,
            "Wolf Collar".to_string(),
            1,
            0,
            false,
            20.0,
            0,
            0,
            0,
            Some(preserved.clone()),
        );
        let (plain_g, _) = world.spawn(1060, "Potion".to_string(), 1, 0, true, 1.0, 0, 0, 0);
        for _ in 2..MAX_GROUND_ITEMS {
            let _ = world.spawn(1060, "Potion".to_string(), 1, 0, true, 1.0, 0, 0, 0);
        }
        let (_, evicted) = world.spawn(1060, "Potion".to_string(), 1, 0, true, 1.0, 0, 0, 0);
        assert_eq!(evicted, Some(plain_g), "eviction must skip pet-bearing collar");
        assert!(world.contains(pet_g));
        assert!(store.lock().unwrap().item_has_pet_data(new_collar_id).unwrap());

        // Atomic add_item_with_pet_data rolls back on missing character without leaving orphan pet_data.
        let before_err = store.lock().unwrap().add_item_with_pet_data(
            999_999,
            AddItemSpec {
                self_id: 2375,
                name: "Wolf Collar".to_string(),
                amount: 1,
                enchant: 0,
                slot: 0,
                stackable: false,
            },
            Some(&preserved),
        );
        assert!(before_err.is_err());

        // Shop sell-list filters dead pet collar while keeping alive collar sellable.
        {
            let mut st = store.lock().unwrap();
            let mut rec = st.load_pet_data(new_collar_id).unwrap().unwrap();
            rec.dead = true;
            st.save_pet_data(&rec).unwrap();
            let ch = st.character_by_id(ch1_id).unwrap();
            let (_, dead_map) = super::shop::build_sell_rows_and_map(
                &rt.world_data,
                &state,
                &st,
                ch1_id,
                &ch.items,
                0,
            );
            assert!(!dead_map.contains_key(&new_collar_id));
            rec.dead = false;
            st.save_pet_data(&rec).unwrap();
            let (_, alive_map) = super::shop::build_sell_rows_and_map(
                &rt.world_data,
                &state,
                &st,
                ch1_id,
                &ch.items,
                0,
            );
            assert!(alive_map.contains_key(&new_collar_id));
        }

        // Trade settlement blocks dead pet collar (negative) and allows alive collar (positive).
        {
            let mut st = store.lock().unwrap();
            let mut rec = st.load_pet_data(new_collar_id).unwrap().unwrap();
            rec.dead = true;
            st.save_pet_data(&rec).unwrap();
            assert!(super::summon::is_pet_control_item_locked(
                &state,
                &st,
                ch1_id,
                new_collar_id
            ));
            rec.dead = false;
            st.save_pet_data(&rec).unwrap();
            assert!(!super::summon::is_pet_control_item_locked(
                &state,
                &st,
                ch1_id,
                new_collar_id
            ));
        }
    }

    #[test]
    fn party_loot_allocation_alternates_by_turn_and_guards_capacity_and_range() {
        let (_dir, store, rt, mut state, ch1_id, ch2_id, x, y, z) =
            setup_drop_world("party_loot");
        // Place both party members at the drop location and form a By Turn (mode 3) party.
        let _ = state
            .hot_world
            .set_position(ch2_id as u32, x as f32, y as f32, z as f32);
        let pid = state.sim.parties.insert_test_party(
            ch1_id,
            3,
            &[(ch1_id, "Alpha"), (ch2_id, "Beta")],
        );

        let count_item = |st: &Arc<Mutex<WorldStore>>, char_id: i64, self_id: u32| -> i64 {
            st.lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .filter(|i| i.self_id == self_id)
                .map(|i| i.amount)
                .sum()
        };

        // Positive control: two pickups by ch1 in mode 3 alternate ch1 -> ch2 (cursor 0 -> 1 -> 2).
        let mut out = Vec::new();
        for _ in 0..2 {
            let (gid, _) =
                state
                    .ground_items
                    .spawn(57, "Adena".to_string(), 100, 0, true, 0.0, x, y, z);
            state.sessions.get_mut(&1).unwrap().known_ground_items.insert(gid);
            out.clear();
            rt.on_action(&mut state, 1, gid as i32, &mut out);
        }
        assert_eq!(count_item(&store, ch1_id, 57), 100);
        assert_eq!(count_item(&store, ch2_id, 57), 100);
        assert_eq!(state.sim.parties.group_for_char(ch1_id).unwrap().1.loot_cursor, 2);

        // Capacity refusal on next turn recipient (ch1) must not consume ground item or advance cursor.
        let (heavy_id, _) = state.ground_items.spawn(
            2369,
            "Squire's Sword".to_string(),
            1,
            0,
            false,
            200_000.0,
            x,
            y,
            z,
        );
        state.sessions.get_mut(&1).unwrap().known_ground_items.insert(heavy_id);
        out.clear();
        rt.on_action(&mut state, 1, heavy_id as i32, &mut out);
        assert!(state.ground_items.contains(heavy_id));
        assert_eq!(state.sim.parties.group_for_char(ch1_id).unwrap().1.loot_cursor, 2);

        // Cross-member capacity refusal: ch2 picks up when cursor points at ch1 (overweight).
        // Picker (ch2) receives ActionFailed (0x25); recipient (ch1) receives ConsoleText (0x64).
        state.sessions.get_mut(&2).unwrap().known_ground_items.insert(heavy_id);
        out.clear();
        rt.on_action(&mut state, 2, heavy_id as i32, &mut out);
        let cross_pkts = packets_for(&out);
        assert!(cross_pkts.iter().any(|(c, op, _)| *c == 2 && *op == 0x25));
        assert!(cross_pkts.iter().any(|(c, op, _)| *c == 1 && *op == 0x64));
        assert!(state.ground_items.contains(heavy_id));
        assert_eq!(state.sim.parties.group_for_char(ch1_id).unwrap().1.loot_cursor, 2);

        // Vertically out-of-range member (ch2 at z + 2000) is excluded by 3-D radius check.
        // Force an odd cursor (3) so ch2 would receive the drop if dz were ignored.
        state.sim.parties.groups_mut_for_test(pid, 3, 3);
        let _ = state
            .hot_world
            .set_position(ch2_id as u32, x as f32, y as f32, (z + 2000) as f32);
        let (gid_z, _) =
            state
                .ground_items
                .spawn(57, "Adena".to_string(), 10, 0, true, 0.0, x, y, z);
        state.sessions.get_mut(&1).unwrap().known_ground_items.insert(gid_z);
        out.clear();
        rt.on_action(&mut state, 1, gid_z as i32, &mut out);
        assert_eq!(count_item(&store, ch1_id, 57), 110);
        assert_eq!(count_item(&store, ch2_id, 57), 100);
        assert_eq!(state.sim.parties.group_for_char(ch1_id).unwrap().1.loot_cursor, 4);

        // Horizontally out-of-range member (ch2) is excluded from eligible recipients; ch1 gets the drop.
        // Reset to odd cursor (3) so ch2 would receive the drop if horizontal range were ignored.
        state.sim.parties.groups_mut_for_test(pid, 3, 3);
        let _ = state
            .hot_world
            .set_position(ch2_id as u32, (x + 5000) as f32, y as f32, z as f32);
        let (gid_far, _) =
            state
                .ground_items
                .spawn(57, "Adena".to_string(), 50, 0, true, 0.0, x, y, z);
        state.sessions.get_mut(&1).unwrap().known_ground_items.insert(gid_far);
        out.clear();
        rt.on_action(&mut state, 1, gid_far as i32, &mut out);
        assert_eq!(count_item(&store, ch1_id, 57), 160);
        assert_eq!(count_item(&store, ch2_id, 57), 100);
        assert_eq!(state.sim.parties.group_for_char(ch1_id).unwrap().1.loot_cursor, 4);

        // Negative control: Finder's Keepers (mode 0) keeps loot on picker and leaves cursor unchanged.
        let _ = state
            .hot_world
            .set_position(ch2_id as u32, x as f32, y as f32, z as f32);
        state.sim.parties.groups_mut_for_test(pid, 0, 0);
        let (gid_fk, _) =
            state
                .ground_items
                .spawn(57, "Adena".to_string(), 25, 0, true, 0.0, x, y, z);
        state.sessions.get_mut(&2).unwrap().known_ground_items.insert(gid_fk);
        out.clear();
        rt.on_action(&mut state, 2, gid_fk as i32, &mut out);
        assert_eq!(count_item(&store, ch2_id, 57), 125);
        assert_eq!(state.sim.parties.group_for_char(ch1_id).unwrap().1.loot_cursor, 0);
    }
}
