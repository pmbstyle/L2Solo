//! Ground item registry (`World.items`), `DropItem` (0x12), and `Action`-driven item pickup (`0x0d` / `0x12`).
//!
//! To prevent unbounded growth on long-running worlds, `GroundItemWorld` enforces
//! both `GROUND_ITEM_TTL_MS` (time-based decay for non-pet drops) and
//! `MAX_GROUND_ITEMS` (oldest-first capacity eviction), broadcasting `DeleteObject`
//! to viewers. Dropped pet collars (`pet_data.is_some()`) are exempt from TTL decay
//! and deferred during capacity eviction so pet state is not silently lost.

use std::collections::{HashMap, VecDeque};

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_console_text, encode_delete_ob, encode_move_to_location,
    encode_pickup_item, encode_spawn_item, encode_stop_move, ConsoleParam,
};
use l2_items_core::paperdoll::{
    can_pickup_merge_stack, check_drop_item_allowed, is_drop_restricted, is_valid_item_row_amount,
    pickup_capacity_refusal, plan_item_spawn, stacks_merge_compatible, PickupRefusal,
};
use l2_party_core::split_party_adena;

use crate::persistence::AddItemSpec;

use super::items::{item_is_wearable, refresh_actor_equipment_and_stats};
use super::*;

pub(super) const INITIAL_GROUND_ITEM_OBJECT_ID: u32 = 5_000_000;
pub(super) const MAX_GROUND_ITEMS: usize = 8192;
/// Wall-clock lifetime for non-pet ground drops in autonomous long-running worlds (10 min).
pub(super) const GROUND_ITEM_TTL_MS: u64 = 10 * 60 * 1000;
const GROUND_ITEM_TTL_SWEEP_INTERVAL_MS: u64 = 1000;

pub(super) const PICKUP_BASE_REACH: f64 = 36.0;
const PICKUP_APPROACH_SHORT_STOP: f64 = 20.0;

const CONSOLE_PICKUP_ADENA_AMOUNT: i32 = 28;
const CONSOLE_PICKUP_AMOUNT_OF: i32 = 29;
const CONSOLE_PICKUP_SINGLE: i32 = 30;
pub(super) const CONSOLE_INVENTORY_FULL: i32 = 129;
pub(super) const CONSOLE_LOAD_LIMIT_EXCEEDED: i32 = 422;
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
    pub spawned_at_ms: u64,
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
    last_ttl_sweep_ms: u64,
}

impl GroundItemWorld {
    pub(super) fn new() -> Self {
        Self {
            next_id: INITIAL_GROUND_ITEM_OBJECT_ID,
            items: HashMap::new(),
            order: VecDeque::new(),
            last_ttl_sweep_ms: 0,
        }
    }

    pub(super) fn clear(&mut self) {
        self.items.clear();
        self.order.clear();
        self.last_ttl_sweep_ms = 0;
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

    #[cfg(test)]
    pub(super) fn values(&self) -> impl Iterator<Item = &GroundItem> {
        self.items.values()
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
    #[cfg(test)]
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

    #[cfg(test)]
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
        self.spawn_with_pet_data_at(
            self_id, name, amount, enchant, stackable, mass, x, y, z, pet_data, 0,
        )
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn spawn_with_pet_data_at(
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
        spawned_at_ms: u64,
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
                spawned_at_ms,
                pet_data,
            },
        );
        self.order.push_back(id);
        (id, evicted)
    }

    /// Evicts non-pet ground items whose age meets or exceeds `ttl_ms`.
    /// Rate-limited to 1 Hz so idle ticks do zero queue scanning.
    pub(super) fn evict_expired(&mut self, now_ms: u64, ttl_ms: u64) -> Vec<u32> {
        if ttl_ms == 0 || self.items.is_empty() {
            return Vec::new();
        }
        if self.last_ttl_sweep_ms != 0
            && now_ms < self.last_ttl_sweep_ms.saturating_add(GROUND_ITEM_TTL_SWEEP_INTERVAL_MS)
        {
            return Vec::new();
        }
        self.last_ttl_sweep_ms = now_ms;
        let mut evicted = Vec::new();
        let mut deferred_pets = Vec::new();
        while let Some(oldest_id) = self.order.pop_front() {
            let Some(entry) = self.items.get(&oldest_id) else {
                continue;
            };
            if now_ms.saturating_sub(entry.spawned_at_ms) < ttl_ms {
                self.order.push_front(oldest_id);
                break;
            }
            if entry.pet_data.is_some() {
                deferred_pets.push(oldest_id);
                continue;
            }
            self.items.remove(&oldest_id);
            evicted.push(oldest_id);
        }
        for id in deferred_pets.into_iter().rev() {
            self.order.push_front(id);
        }
        evicted
    }

    pub(super) fn take(&mut self, id: u32) -> Option<GroundItem> {
        let item = self.items.remove(&id)?;
        // Picked-up objects used to stay in the eviction FIFO until the world
        // reached its live item cap. Amortize compaction, preserving FIFO order.
        if self.order.len() > self.items.len().saturating_mul(2) + 256 {
            self.order.retain(|id| self.items.contains_key(id));
        }
        Some(item)
    }
}

pub(super) fn delete_ground_item_for_viewers(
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
    let now_ms = state
        .sim
        .manual_now_ms
        .unwrap_or_else(|| state.wall_clock.now_ms());
    let (ground_id, evicted_id) = state.ground_items.spawn_with_pet_data_at(
        self_id, name, amount, enchant, stackable, mass, x, y, z, pet_data, now_ms,
    );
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
        if state
            .sessions
            .get(&viewer_conn)
            .is_some_and(|s| s.pending_appear.is_some())
        {
            continue;
        }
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

/// In-flight item delta used when checking multi-item atomic awards (e.g. Sweep).
#[derive(Clone, Copy, Debug)]
pub(super) struct ProjectedItemDelta {
    pub self_id: u32,
    pub amount: i64,
    pub enchant: i16,
    pub stackable: bool,
    pub mass: f64,
    pub has_pet_data: bool,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ResolvedLootTarget {
    pub conn_id: u64,
    pub char_id: i64,
    pub next_cursor: Option<(u64, usize)>,
}

pub(super) enum PartyLootPlan {
    Award(ResolvedLootTarget),
    Refused {
        notify_conn_id: u64,
        reason: PickupRefusal,
    },
}

#[allow(clippy::too_many_arguments)]
pub(super) fn actor_pickup_capacity_refusal(
    world_data: &LoadedWorldData,
    st: &WorldStore,
    recipient_char_id: i64,
    rec_race: i32,
    rec_expand_inv_level: i32,
    rec_max_load: f64,
    g_self_id: u32,
    g_enchant: i16,
    g_stackable: bool,
    g_mass: f64,
    g_amount: i64,
    g_has_pet_data: bool,
    pending: &[ProjectedItemDelta],
) -> Option<PickupRefusal> {
    let Some(ch) = st.character_by_id(recipient_char_id) else {
        return Some(PickupRefusal::Slots);
    };
    let mut slots: usize = 0;
    let mut load = 0.0f64;
    let mut held_stack = false;
    let mut held_existing_amount = 0i64;
    let mut stack_overflow = false;
    let mut seen_stacks: Vec<(u32, i16)> = Vec::new();
    let track_stacks = !pending.is_empty();
    for item in &ch.items {
        if item.amount <= 0 {
            continue;
        }
        let (it_stack, it_mass) = item_wire_props(world_data, item.self_id);
        if it_stack {
            slots = slots.saturating_add(1);
            let row_has_pet = st.item_has_pet_data(item.id).unwrap_or(true);
            if track_stacks && !row_has_pet {
                let key = (item.self_id, item.enchant);
                if !seen_stacks.contains(&key) {
                    seen_stacks.push(key);
                }
            }
            if g_stackable
                && stacks_merge_compatible(
                    item.self_id,
                    i32::from(item.enchant),
                    row_has_pet,
                    g_self_id,
                    i32::from(g_enchant),
                    g_has_pet_data,
                )
                && !held_stack
            {
                held_stack = true;
                held_existing_amount = item.amount;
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
    let mut pending_stack_amt = 0i64;
    for delta in pending {
        if delta.amount <= 0 {
            continue;
        }
        if delta.stackable {
            if stacks_merge_compatible(
                delta.self_id,
                i32::from(delta.enchant),
                delta.has_pet_data,
                g_self_id,
                i32::from(g_enchant),
                g_has_pet_data,
            ) && g_stackable
            {
                pending_stack_amt = pending_stack_amt.saturating_add(delta.amount);
                if !held_stack {
                    slots = slots.saturating_add(1);
                    held_stack = true;
                }
                if !delta.has_pet_data {
                    let key = (delta.self_id, delta.enchant);
                    if !seen_stacks.contains(&key) {
                        seen_stacks.push(key);
                    }
                }
            } else if delta.has_pet_data {
                slots = slots.saturating_add(1);
            } else {
                let key = (delta.self_id, delta.enchant);
                if !seen_stacks.contains(&key) {
                    seen_stacks.push(key);
                    slots = slots.saturating_add(1);
                }
            }
        } else {
            slots = slots.saturating_add(usize::try_from(delta.amount).unwrap_or(1));
        }
        if delta.mass > 0.0 {
            load += (delta.amount as f64) * delta.mass;
        }
    }
    if g_stackable {
        if !held_stack {
            if !can_pickup_merge_stack(0, g_amount) {
                stack_overflow = true;
            }
        } else if pending_stack_amt > 0
            && !can_pickup_merge_stack(held_existing_amount.saturating_add(pending_stack_amt), g_amount)
        {
            stack_overflow = true;
        }
    }
    if stack_overflow {
        return Some(PickupRefusal::Slots);
    }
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

/// Resolves the party loot recipient for a non-Adena ground pickup or spoil sweep.
///
/// In turn-based modes (`3` non-spoil, `4` all) and random modes (`1` non-spoil,
/// `2` all), full/overweight/stack-overflow members are skipped cleanly while
/// preserving roster order; Finder's Keepers (`0`) and spoil-excluded modes
/// (`1`/`3` with `is_spoil=true`) never reroute away from the picker/sweeper.
#[allow(clippy::too_many_arguments)]
pub(super) fn resolve_party_item_recipient(
    world_data: &LoadedWorldData,
    st: &WorldStore,
    state: &mut WorldState,
    picker_conn_id: u64,
    picker_char_id: i64,
    party_alloc: Option<&(u64, i32, Vec<i64>)>,
    is_spoil: bool,
    start_cursor: Option<usize>,
    item_self_id: u32,
    item_enchant: i16,
    item_stackable: bool,
    item_mass: f64,
    item_amount: i64,
    item_has_pet_data: bool,
    pending_by_char: &HashMap<i64, Vec<ProjectedItemDelta>>,
) -> PartyLootPlan {
    let online_actor = |st_world: &WorldState, char_id: i64| {
        let cid = *st_world.char_to_conn.get(&char_id)?;
        st_world
            .sessions
            .get(&cid)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| {
                s.actor
                    .as_ref()
                    .map(|a| (cid, a.char_id, a.race, a.expand_inventory_level, a.max_load))
            })
    };

    let Some((pid, dist, eligible)) = party_alloc.filter(|(_, _, e)| !e.is_empty()) else {
        let Some((cid, rchar, rrace, rexp, rmax)) = online_actor(state, picker_char_id) else {
            return PartyLootPlan::Refused {
                notify_conn_id: picker_conn_id,
                reason: PickupRefusal::Slots,
            };
        };
        let pending = pending_by_char.get(&rchar).map(Vec::as_slice).unwrap_or(&[]);
        return match actor_pickup_capacity_refusal(
            world_data,
            st,
            rchar,
            rrace,
            rexp,
            rmax,
            item_self_id,
            item_enchant,
            item_stackable,
            item_mass,
            item_amount,
            item_has_pet_data,
            pending,
        ) {
            None => PartyLootPlan::Award(ResolvedLootTarget {
                conn_id: cid,
                char_id: rchar,
                next_cursor: None,
            }),
            Some(reason) => PartyLootPlan::Refused {
                notify_conn_id: cid,
                reason,
            },
        };
    };

    let is_quest = world_data
        .static_world
        .get_item(item_self_id)
        .is_some_and(|t| t.is_quest());
    let distributes = l2_party_core::party_item_distributes(*dist, is_quest, is_spoil);
    if !distributes {
        let Some((cid, rchar, rrace, rexp, rmax)) = online_actor(state, picker_char_id) else {
            return PartyLootPlan::Refused {
                notify_conn_id: picker_conn_id,
                reason: PickupRefusal::Slots,
            };
        };
        let pending = pending_by_char.get(&rchar).map(Vec::as_slice).unwrap_or(&[]);
        return match actor_pickup_capacity_refusal(
            world_data,
            st,
            rchar,
            rrace,
            rexp,
            rmax,
            item_self_id,
            item_enchant,
            item_stackable,
            item_mass,
            item_amount,
            item_has_pet_data,
            pending,
        ) {
            None => PartyLootPlan::Award(ResolvedLootTarget {
                conn_id: cid,
                char_id: rchar,
                next_cursor: None,
            }),
            Some(reason) => PartyLootPlan::Refused {
                notify_conn_id: cid,
                reason,
            },
        };
    }

    let base_cursor = start_cursor.unwrap_or_else(|| state.sim.parties.party_loot_cursor(*pid));
    let base_roll = if matches!(*dist, 1 | 2) && eligible.len() > 1 {
        let raw = state.npc_world.rng.next_f64();
        let scaled = (raw.clamp(0.0, 1.0 - f64::EPSILON) * (eligible.len() as f64)).floor();
        scaled as usize
    } else {
        0
    };

    let mut first_refusal: Option<(u64, PickupRefusal)> = None;
    let mut selected_conn: Option<u64> = None;
    if let Some((rchar, next_cursor)) = l2_party_core::select_party_loot_target(
        *dist,
        is_spoil,
        eligible,
        base_cursor,
        base_roll,
        picker_char_id,
        |cand_char_id| {
            let Some((cid, rchar, rrace, rexp, rmax)) = online_actor(state, cand_char_id) else {
                return false;
            };
            let pending = pending_by_char.get(&rchar).map(Vec::as_slice).unwrap_or(&[]);
            match actor_pickup_capacity_refusal(
                world_data,
                st,
                rchar,
                rrace,
                rexp,
                rmax,
                item_self_id,
                item_enchant,
                item_stackable,
                item_mass,
                item_amount,
                item_has_pet_data,
                pending,
            ) {
                None => {
                    selected_conn = Some(cid);
                    true
                }
                Some(reason) => {
                    first_refusal.get_or_insert((cid, reason));
                    false
                }
            }
        },
    ) && let Some(conn_id) = selected_conn
    {
        return PartyLootPlan::Award(ResolvedLootTarget {
            conn_id,
            char_id: rchar,
            next_cursor: next_cursor.map(|c| (*pid, c)),
        });
    }

    let (notify_conn_id, reason) = first_refusal.unwrap_or((picker_conn_id, PickupRefusal::Slots));
    PartyLootPlan::Refused {
        notify_conn_id,
        reason,
    }
}

#[inline]
pub(super) fn item_wire_props(world_data: &LoadedWorldData, self_id: u32) -> (bool, f64) {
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
            let is_quest = self
                .world_data
                .static_world
                .get_item(item.self_id)
                .is_some_and(|t| t.is_quest());
            let restricted = is_drop_restricted(item.self_id)
                || is_quest
                || super::olympiad::is_hero_weapon_undroppable(item.self_id)
                || super::olympiad::is_hero_circlet(item.self_id);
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
        if state.sim.vehicles.boat_id_for_char(char_id) != 0 {
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.pickup_approach = None;
            }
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
    let now_ms = state
        .sim
        .manual_now_ms
        .unwrap_or_else(|| state.wall_clock.now_ms());
    let expired_ids = state.ground_items.evict_expired(now_ms, GROUND_ITEM_TTL_MS);
    for expired_id in expired_ids {
        delete_ground_item_for_viewers(state, expired_id, outbound);
    }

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

    let Some((g_self_id, g_amount, g_enchant, g_stackable, g_mass, gx, gy, gz, g_has_pet_data)) =
        state.ground_items.get(ground_id).map(|g| {
            (
                g.self_id,
                g.amount,
                g.enchant,
                g.stackable,
                g.mass,
                g.x,
                g.y,
                g.z,
                g.pet_data.is_some(),
            )
        })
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

    #[cfg(feature = "bots")]
    if super::bots::companion_loot::player_pickup(
        world_data, store, state, char_id, ground_id, outbound,
    ) {
        return;
    }

    // Resolve party loot recipient (`party.loot_allocation`) before claiming the
    // item so full/overweight members are skipped cleanly in random/turn modes
    // without consuming the drop or stranding the turn cursor.
    let party_alloc = super::party::eligible_party_loot_members(
        state,
        char_id,
        gx as f32,
        gy as f32,
        gz as f32,
    );
    // C4 party Adena distribution: regardless of the party's item loot mode,
    // picked-up Adena is split evenly across all eligible living party members
    // strictly within 3D `PARTY_REWARD_RADIUS` (remainder stays with the picker
    // when eligible so zero Adena is lost) without advancing `loot_cursor`.
    if g_self_id == ADENA_SELF_ID {
        if let Some((_pid, _dist, eligible)) = party_alloc.as_ref() {
            if eligible.len() > 1 {
                let mut candidates: Vec<(u64, i64, i32, i32, f64)> = eligible
                    .iter()
                    .filter_map(|&member_id| {
                        let &mconn = state.char_to_conn.get(&member_id)?;
                        state
                            .sessions
                            .get(&mconn)
                            .filter(|s| s.phase == ConnPhase::InWorld)
                            .and_then(|s| {
                                s.actor.as_ref().map(|a| {
                                    (mconn, a.char_id, a.race, a.expand_inventory_level, a.max_load)
                                })
                            })
                    })
                    .collect();
                if candidates.len() > 1 {
                    let g_name = state
                        .ground_items
                        .get(ground_id)
                        .map(|g| g.name.clone())
                        .unwrap_or_else(|| "Adena".to_string());
                    enum AdenaPickupError {
                        Refusal(PickupRefusal),
                        Persist,
                    }
                    let adena_result: Result<Vec<(u64, i64, i64)>, AdenaPickupError> = {
                        let Ok(mut st) = store.lock() else {
                            return;
                        };
                        let mut first_refusal: Option<PickupRefusal> = None;
                        let shares: Vec<(u64, i64, i64)> = loop {
                            if candidates.is_empty() {
                                break Vec::new();
                            }
                            let ids: Vec<i64> = candidates.iter().map(|c| c.1).collect();
                            let plan = split_party_adena(g_amount, &ids, char_id);
                            let mut blocked = None;
                            for (idx, &(_mconn, mchar, mrace, mexp_lv, mmax_load)) in
                                candidates.iter().enumerate()
                            {
                                let share = plan
                                    .iter()
                                    .find(|&&(id, _)| id == mchar)
                                    .map(|&(_, amt)| amt)
                                    .unwrap_or(0);
                                if share <= 0 {
                                    continue;
                                }
                                let Some(ch) = st.character_by_id(mchar) else {
                                    blocked = Some((idx, PickupRefusal::Slots));
                                    break;
                                };
                                let mut slots: usize = 0;
                                let mut load = 0.0f64;
                                let mut held_stack = false;
                                let mut stack_overflow = false;
                                for item in &ch.items {
                                    if item.amount <= 0 {
                                        continue;
                                    }
                                    let (it_stack, it_mass) =
                                        item_wire_props(world_data, item.self_id);
                                    if it_stack {
                                        slots = slots.saturating_add(1);
                                        let row_has_pet =
                                            st.item_has_pet_data(item.id).unwrap_or(true);
                                        if stacks_merge_compatible(
                                            item.self_id,
                                            i32::from(item.enchant),
                                            row_has_pet,
                                            ADENA_SELF_ID,
                                            0,
                                            false,
                                        ) && !held_stack
                                        {
                                            held_stack = true;
                                            if !can_pickup_merge_stack(item.amount, share) {
                                                stack_overflow = true;
                                            }
                                        }
                                    } else {
                                        slots = slots.saturating_add(
                                            usize::try_from(item.amount).unwrap_or(1),
                                        );
                                    }
                                    if it_mass > 0.0 {
                                        load += (item.amount as f64) * it_mass;
                                    }
                                }
                                if !held_stack && !can_pickup_merge_stack(0, share) {
                                    stack_overflow = true;
                                }
                                let refusal = if stack_overflow {
                                    Some(PickupRefusal::Slots)
                                } else {
                                    let limit = inventory_limit(mrace, mexp_lv).max(0) as usize;
                                    pickup_capacity_refusal(
                                        slots,
                                        load,
                                        limit,
                                        mmax_load,
                                        held_stack,
                                        true,
                                        g_mass,
                                        share,
                                    )
                                };
                                if let Some(r) = refusal {
                                    if mchar == char_id || first_refusal.is_none() {
                                        first_refusal = Some(r);
                                    }
                                    blocked = Some((idx, r));
                                    break;
                                }
                            }
                            if let Some((bad_idx, _)) = blocked {
                                candidates.remove(bad_idx);
                                continue;
                            }
                            break plan
                                .into_iter()
                                .filter_map(|(mchar, amt)| {
                                    let &(mconn, _, _, _, _) =
                                        candidates.iter().find(|c| c.1 == mchar)?;
                                    Some((mconn, mchar, amt))
                                })
                                .collect();
                        };
                        if shares.is_empty() {
                            Err(AdenaPickupError::Refusal(
                                first_refusal.unwrap_or(PickupRefusal::Slots),
                            ))
                        } else {
                            let batch: Vec<(i64, AddItemSpec)> = shares
                                .iter()
                                .map(|&(_mconn, mchar, share)| {
                                    (
                                        mchar,
                                        AddItemSpec {
                                            self_id: ADENA_SELF_ID,
                                            name: g_name.clone(),
                                            amount: share,
                                            enchant: 0,
                                            slot: 0,
                                            stackable: true,
                                        },
                                    )
                                })
                                .collect();
                            st.add_items_atomic(&batch)
                                .map(|()| {
                                    // Remove the ground item before releasing store.lock() so
                                    // DB award and world removal remain one critical section.
                                    let _ = state.ground_items.take(ground_id);
                                    shares
                                })
                                .map_err(|_| AdenaPickupError::Persist)
                        }
                    };
                    match adena_result {
                        Err(AdenaPickupError::Refusal(reason)) => {
                            let fail = encode_action_failed();
                            let msg_id = match reason {
                                PickupRefusal::Slots => CONSOLE_INVENTORY_FULL,
                                PickupRefusal::Weight => CONSOLE_LOAD_LIMIT_EXCEEDED,
                            };
                            let txt = encode_console_text(msg_id, &[]);
                            queue_send(&mut state.sessions, conn_id, &fail, outbound);
                            queue_send(&mut state.sessions, conn_id, &txt, outbound);
                            return;
                        }
                        Err(AdenaPickupError::Persist) => {
                            let fail = encode_action_failed();
                            queue_send(&mut state.sessions, conn_id, &fail, outbound);
                            return;
                        }
                        Ok(awarded) => {
                            let fail_clear = encode_action_failed();
                            queue_send(&mut state.sessions, conn_id, &fail_clear, outbound);
                            let px = f64_to_i32(f64::from(psnap.x));
                            let py = f64_to_i32(f64::from(psnap.y));
                            let pz = f64_to_i32(f64::from(psnap.z));
                            let stop_pkt = encode_stop_move(char_id as i32, px, py, pz, head);
                            broadcast_to_player_and_viewers(state, conn_id, &stop_pkt, outbound);
                            let pickup_pkt =
                                encode_pickup_item(char_id as i32, ground_id as i32, gx, gy, gz);
                            broadcast_to_player_and_viewers(state, conn_id, &pickup_pkt, outbound);
                            delete_ground_item_for_viewers(state, ground_id, outbound);
                            for (rconn, _rchar, rshare) in awarded {
                                refresh_actor_equipment_and_stats(
                                    world_data,
                                    store,
                                    state,
                                    rconn,
                                    true,
                                    false,
                                    true,
                                    outbound,
                                );
                                transmit_pickup_console_text(
                                    state,
                                    rconn,
                                    ADENA_SELF_ID,
                                    rshare,
                                    outbound,
                                );
                            }
                            return;
                        }
                    }
                }
            }
        }
    }

    enum PickupClaimOutcome {
        Refused {
            notify_conn_id: u64,
            reason: PickupRefusal,
        },
        Missing,
        PersistFailed,
        Awarded {
            recipient_conn_id: u64,
            commit_cursor: Option<(u64, usize)>,
            claimed: GroundItem,
        },
    }

    // Hold store.lock() across capacity check, DB award, and ground-item take
    // while still removing the drop ONLY after add_item_with_pet_data succeeds.
    let claim_outcome = {
        let Ok(mut st) = store.lock() else {
            return;
        };
        let target = if g_self_id == ADENA_SELF_ID {
            let refusal = actor_pickup_capacity_refusal(
                world_data,
                &st,
                char_id,
                race,
                expand_inv_level,
                max_load,
                g_self_id,
                g_enchant,
                g_stackable,
                g_mass,
                g_amount,
                g_has_pet_data,
                &[],
            );
            if let Some(reason) = refusal {
                Err((conn_id, reason))
            } else {
                Ok((conn_id, char_id, None))
            }
        } else {
            let empty_pending = HashMap::new();
            match resolve_party_item_recipient(
                world_data,
                &st,
                state,
                conn_id,
                char_id,
                party_alloc.as_ref(),
                false,
                None,
                g_self_id,
                g_enchant,
                g_stackable,
                g_mass,
                g_amount,
                g_has_pet_data,
                &empty_pending,
            ) {
                PartyLootPlan::Award(target) => {
                    Ok((target.conn_id, target.char_id, target.next_cursor))
                }
                PartyLootPlan::Refused {
                    notify_conn_id,
                    reason,
                } => Err((notify_conn_id, reason)),
            }
        };
        match target {
            Err((notify_conn_id, reason)) => PickupClaimOutcome::Refused {
                notify_conn_id,
                reason,
            },
            Ok((recipient_conn_id, recipient_char_id, commit_cursor)) => {
                let Some(claimed) = state.ground_items.get(ground_id).cloned() else {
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
                let add_res = st.add_item_with_pet_data(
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
                );
                if add_res.is_err() {
                    PickupClaimOutcome::PersistFailed
                } else if state.ground_items.take(ground_id).is_none() {
                    eprintln!(
                        "l2-server: ground item {ground_id} vanished after DB award for char {recipient_char_id}"
                    );
                    PickupClaimOutcome::Missing
                } else {
                    PickupClaimOutcome::Awarded {
                        recipient_conn_id,
                        commit_cursor,
                        claimed,
                    }
                }
            }
        }
    };

    let (recipient_conn_id, commit_cursor, claimed) = match claim_outcome {
        PickupClaimOutcome::Refused {
            notify_conn_id,
            reason,
        } => {
            let fail = encode_action_failed();
            let msg_id = match reason {
                PickupRefusal::Slots => CONSOLE_INVENTORY_FULL,
                PickupRefusal::Weight => CONSOLE_LOAD_LIMIT_EXCEEDED,
            };
            let txt = encode_console_text(msg_id, &[]);
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            queue_send(&mut state.sessions, notify_conn_id, &txt, outbound);
            return;
        }
        PickupClaimOutcome::Missing => return,
        PickupClaimOutcome::PersistFailed => {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        PickupClaimOutcome::Awarded {
            recipient_conn_id,
            commit_cursor,
            claimed,
        } => (recipient_conn_id, commit_cursor, claimed),
    };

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
        let mut wd = LoadedWorldData::minimal_builtin();
        wd.add_test_item_wire(crate::data_loader::ItemWireMeta {
            self_id: 1864,
            name: "Stem".to_string(),
            class1: 4,
            class2: 0,
            slot: 0,
            stackable: true,
            mass: 0.0,
            price: 1.0,
        });
        setup_drop_world_with_data(tag, Arc::new(wd))
    }

    fn setup_drop_world_with_data(
        tag: &str,
        world_data: Arc<LoadedWorldData>,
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
    fn continuous_pickup_keeps_the_eviction_queue_bounded_even_with_a_permanent_item() {
        let mut world = GroundItemWorld::new();
        let spawn = |w: &mut GroundItemWorld| w.spawn(57, "Adena".into(), 1, 0, true, 0., 0, 0, 0).0;
        let original = spawn(&mut world);
        for _ in 0..20_000 {
            let id = spawn(&mut world);
            assert!(world.take(id).is_some());
        }
        assert_eq!(world.len(), 1);
        assert_eq!(world.order.front(), Some(&original));
        assert!(world.order.len() <= 258);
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
                inventory: Vec::new(),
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

        // Positive control: two non-Adena pickups by ch1 in mode 3 alternate ch1 -> ch2 (cursor 0 -> 1 -> 2).
        let mut out = Vec::new();
        for _ in 0..2 {
            let (gid, _) =
                state
                    .ground_items
                    .spawn(1864, "Stem".to_string(), 100, 0, true, 0.0, x, y, z);
            state.sessions.get_mut(&1).unwrap().known_ground_items.insert(gid);
            out.clear();
            rt.on_action(&mut state, 1, gid as i32, &mut out);
        }
        assert_eq!(count_item(&store, ch1_id, 1864), 100);
        assert_eq!(count_item(&store, ch2_id, 1864), 100);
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
                .spawn(1864, "Stem".to_string(), 10, 0, true, 0.0, x, y, z);
        state.sessions.get_mut(&1).unwrap().known_ground_items.insert(gid_z);
        out.clear();
        rt.on_action(&mut state, 1, gid_z as i32, &mut out);
        assert_eq!(count_item(&store, ch1_id, 1864), 110);
        assert_eq!(count_item(&store, ch2_id, 1864), 100);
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
                .spawn(1864, "Stem".to_string(), 50, 0, true, 0.0, x, y, z);
        state.sessions.get_mut(&1).unwrap().known_ground_items.insert(gid_far);
        out.clear();
        rt.on_action(&mut state, 1, gid_far as i32, &mut out);
        assert_eq!(count_item(&store, ch1_id, 1864), 160);
        assert_eq!(count_item(&store, ch2_id, 1864), 100);
        assert_eq!(state.sim.parties.group_for_char(ch1_id).unwrap().1.loot_cursor, 4);

        // Negative control: Finder's Keepers (mode 0) keeps non-Adena loot on picker and leaves cursor unchanged.
        let _ = state
            .hot_world
            .set_position(ch2_id as u32, x as f32, y as f32, z as f32);
        state.sim.parties.groups_mut_for_test(pid, 0, 0);
        let (gid_fk, _) =
            state
                .ground_items
                .spawn(1864, "Stem".to_string(), 25, 0, true, 0.0, x, y, z);
        state.sessions.get_mut(&2).unwrap().known_ground_items.insert(gid_fk);
        out.clear();
        rt.on_action(&mut state, 2, gid_fk as i32, &mut out);
        assert_eq!(count_item(&store, ch2_id, 1864), 125);
        assert_eq!(state.sim.parties.group_for_char(ch1_id).unwrap().1.loot_cursor, 0);

        // C4 Adena even split: mode 0 and mode 3 both split evenly in strict 3D < 1500
        // without advancing `loot_cursor`; remainder stays with the picker; dZ>=1500 excludes.
        let (gid_a1, _) =
            state
                .ground_items
                .spawn(57, "Adena".to_string(), 100, 0, true, 0.0, x, y, z);
        state.sessions.get_mut(&1).unwrap().known_ground_items.insert(gid_a1);
        out.clear();
        rt.on_action(&mut state, 1, gid_a1 as i32, &mut out);
        assert_eq!(count_item(&store, ch1_id, 57), 50);
        assert_eq!(count_item(&store, ch2_id, 57), 50);
        assert_eq!(state.sim.parties.group_for_char(ch1_id).unwrap().1.loot_cursor, 0);

        state.sim.parties.groups_mut_for_test(pid, 3, 2);
        let (gid_a2, _) =
            state
                .ground_items
                .spawn(57, "Adena".to_string(), 101, 0, true, 0.0, x, y, z);
        state.sessions.get_mut(&2).unwrap().known_ground_items.insert(gid_a2);
        out.clear();
        rt.on_action(&mut state, 2, gid_a2 as i32, &mut out);
        assert_eq!(count_item(&store, ch1_id, 57), 100);
        assert_eq!(count_item(&store, ch2_id, 57), 101);
        assert_eq!(state.sim.parties.group_for_char(ch1_id).unwrap().1.loot_cursor, 2);

        let _ = state
            .hot_world
            .set_position(ch2_id as u32, x as f32, y as f32, (z + 1500) as f32);
        let (gid_a3, _) =
            state
                .ground_items
                .spawn(57, "Adena".to_string(), 100, 0, true, 0.0, x, y, z);
        state.sessions.get_mut(&1).unwrap().known_ground_items.insert(gid_a3);
        out.clear();
        rt.on_action(&mut state, 1, gid_a3 as i32, &mut out);
        assert_eq!(count_item(&store, ch1_id, 57), 200);
        assert_eq!(count_item(&store, ch2_id, 57), 101);
        assert_eq!(state.sim.parties.group_for_char(ch1_id).unwrap().1.loot_cursor, 2);

        // Full-inventory skip in By Turn (mode 3): fill ch2 to 80/80 slots while cursor = 1 (ch2's turn).
        // Pickup by ch1 must skip full ch2 and award the item to ch1 without ActionFailed (0x25).
        let _ = state
            .hot_world
            .set_position(ch2_id as u32, x as f32, y as f32, z as f32);
        {
            let mut st = store.lock().unwrap();
            for _ in 0..80 {
                st.add_item(
                    ch2_id,
                    AddItemSpec {
                        self_id: 1,
                        name: "Short Sword".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap();
            }
        }
        state.sim.parties.groups_mut_for_test(pid, 3, 1);
        let (gid_skip, _) =
            state
                .ground_items
                .spawn(1864, "Stem".to_string(), 7, 0, true, 0.0, x, y, z);
        state.sessions.get_mut(&1).unwrap().known_ground_items.insert(gid_skip);
        out.clear();
        rt.on_action(&mut state, 1, gid_skip as i32, &mut out);
        let skip_pkts = packets_for(&out);
        assert!(
            !state.ground_items.contains(gid_skip),
            "By Turn must pick up the ground item by skipping full ch2"
        );
        assert!(
            skip_pkts.iter().any(|(c, op, _)| *c == 1 && *op == 0x12),
            "ground item DeleteObject expected"
        );
        assert_eq!(count_item(&store, ch1_id, 1864), 167);
        assert_eq!(count_item(&store, ch2_id, 1864), 125);
        assert_eq!(state.sim.parties.group_for_char(ch1_id).unwrap().1.loot_cursor, 3);
    }

    #[test]
    fn party_adena_split_enforces_i32_cap_and_atomic_rollback() {
        let (_dir, store, rt, mut state, ch1_id, ch2_id, x, y, z) =
            setup_drop_world("party_adena_atomic");
        let _ = state
            .hot_world
            .set_position(ch2_id as u32, x as f32, y as f32, z as f32);
        let _pid = state.sim.parties.insert_test_party(
            ch1_id,
            0,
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

        // 1) Zero-I/O-fault cap regression: 2 * i32::MAX + 1 drop with both players at 0 Adena.
        // Neither share fits in i32::MAX when re-split; pickup MUST refuse cleanly and preserve
        // the full ground drop without destroying any Adena.
        let huge = i64::from(i32::MAX) * 2 + 1;
        let (gid_huge, _) =
            state
                .ground_items
                .spawn(57, "Adena".to_string(), huge, 0, true, 0.0, x, y, z);
        state
            .sessions
            .get_mut(&1)
            .unwrap()
            .known_ground_items
            .insert(gid_huge);
        let mut out = Vec::new();
        rt.on_action(&mut state, 1, gid_huge as i32, &mut out);
        assert_eq!(
            state.ground_items.get(gid_huge).map(|g| g.amount),
            Some(huge),
            "ground drop must remain intact when split shares exceed i32::MAX"
        );
        assert_eq!(count_item(&store, ch1_id, 57), 0);
        assert_eq!(count_item(&store, ch2_id, 57), 0);
        assert!(packets_for(&out).iter().any(|(c, op, _)| *c == 1 && *op == 0x25));
        let _ = state.ground_items.take(gid_huge);

        // 2) Atomicity rollback: valid ch1 award followed by missing character must roll back ch1.
        {
            let mut st = store.lock().unwrap();
            let spec = AddItemSpec {
                self_id: 57,
                name: "Adena".to_string(),
                amount: 50,
                enchant: 0,
                slot: 0,
                stackable: true,
            };
            let res = st.add_items_atomic(&[(ch1_id, spec.clone()), (999_999_999, spec)]);
            assert!(res.is_err(), "add_items_atomic must fail on missing recipient");
        }
        assert_eq!(
            count_item(&store, ch1_id, 57),
            0,
            "add_items_atomic must roll back earlier recipient writes on error"
        );

        // 3) Overflow exclusion: ch1 near i32::MAX cannot take 50 more; ch2 receives all 100.
        let near_cap = i64::from(i32::MAX) - 40;
        store
            .lock()
            .unwrap()
            .add_item_with_pet_data(
                ch1_id,
                AddItemSpec {
                    self_id: 57,
                    name: "Adena".to_string(),
                    amount: near_cap,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
                None,
            )
            .unwrap();
        let (gid_cap, _) =
            state
                .ground_items
                .spawn(57, "Adena".to_string(), 100, 0, true, 0.0, x, y, z);
        state
            .sessions
            .get_mut(&1)
            .unwrap()
            .known_ground_items
            .insert(gid_cap);
        out.clear();
        rt.on_action(&mut state, 1, gid_cap as i32, &mut out);
        assert!(!state.ground_items.contains(gid_cap));
        assert_eq!(count_item(&store, ch1_id, 57), near_cap);
        assert_eq!(count_item(&store, ch2_id, 57), 100);
    }

    #[test]
    fn quest_item_drop_refused_and_missing_actor_capacity_fails_closed() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data =
            Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real C4 data"));
        let (_dir, store, rt, mut state, ch1_id, _ch2_id, x, y, z) =
            setup_drop_world_with_data("quest_drop_and_cap", world_data);
        const WOLF_PELT_SELF_ID: u32 = 702;

        // Isolate the `is_quest` branch in `on_drop_item` (Wolf Pelt is not in static `is_drop_restricted`).
        assert!(
            rt.world_data
                .static_world
                .get_item(WOLF_PELT_SELF_ID)
                .is_some_and(|t| t.is_quest()),
            "Wolf Pelt (702) must be marked as a quest item in static world data"
        );
        assert!(!is_drop_restricted(WOLF_PELT_SELF_ID));
        assert!(l2_items_core::eligibility::is_droppable_item(
            WOLF_PELT_SELF_ID,
            false,
            true
        ));

        let (pelt_row_id, potion_row_id) = {
            let mut st = store.lock().unwrap();
            let added = st
                .add_item(
                    ch1_id,
                    AddItemSpec {
                        self_id: WOLF_PELT_SELF_ID,
                        name: "Wolf Pelt".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
            let pelt_id = added.iter().find(|i| i.self_id == WOLF_PELT_SELF_ID).unwrap().id;
            let ch = st.character_by_id(ch1_id).unwrap();
            let pot_id = ch.items.iter().find(|i| i.self_id == 1060).unwrap().id;
            (pelt_id, pot_id)
        };

        // Positive control: regular item drops cleanly at exact player coordinates (x, y, z).
        let mut out = Vec::new();
        rt.on_drop_item(&mut state, 1, potion_row_id as i32, 1, x, y, z, &mut out);
        assert!(
            packets_for(&out).iter().any(|(c, op, _)| *c == 1 && *op == 0x0b),
            "positive control potion drop at ({x},{y},{z}) must emit SpawnItem (0x0b)"
        );
        let spawned_before = state.ground_items.len();

        // Quest item drop at the exact same coordinates must be rejected with ActionFailed (0x25)
        // and leave both inventory and ground items untouched.
        out.clear();
        rt.on_drop_item(&mut state, 1, pelt_row_id as i32, 1, x, y, z, &mut out);
        let pkts = packets_for(&out);
        assert!(
            pkts.iter().any(|(c, op, _)| *c == 1 && *op == 0x25),
            "quest item drop at exact actor coords must emit ActionFailed (0x25)"
        );
        assert!(
            !pkts.iter().any(|(_, op, _)| matches!(*op, 0x0b | 0x0c)),
            "quest item drop must not spawn a ground item"
        );
        assert_eq!(state.ground_items.len(), spawned_before);
        {
            let st = store.lock().unwrap();
            let pelt_amt: i64 = st
                .character_by_id(ch1_id)
                .unwrap()
                .items
                .iter()
                .filter(|i| i.self_id == WOLF_PELT_SELF_ID)
                .map(|i| i.amount)
                .sum();
            assert_eq!(pelt_amt, 1);

            // Fail-closed capacity guard: missing character row must refuse (`Slots`), not return `None`.
            assert_eq!(
                actor_pickup_capacity_refusal(
                    &rt.world_data,
                    &st,
                    999_999_999,
                    0,
                    0,
                    69_000.0,
                    1864,
                    0,
                    true,
                    2.0,
                    1,
                    false,
                    &[],
                ),
                Some(PickupRefusal::Slots)
            );
            // Positive control: existing character with spare capacity returns `None`.
            assert_eq!(
                actor_pickup_capacity_refusal(
                    &rt.world_data,
                    &st,
                    ch1_id,
                    0,
                    0,
                    69_000.0,
                    1864,
                    0,
                    true,
                    2.0,
                    1,
                    false,
                    &[],
                ),
                None
            );
        }
    }

    #[test]
    fn quest_items_stay_with_picker_in_by_turn_and_random_all_party_modes() {
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data =
            Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real C4 data"));
        let (_dir, store, rt, mut state, ch1_id, ch2_id, _x, _y, _z) =
            setup_drop_world_with_data("quest_party_loot", world_data);
        let empty = HashMap::new();
        let st = store.lock().unwrap();
        // Negative control: non-quest item (1864 Stem) rotates to ch2 at cursor=1 in By Turn (3).
        let pid_turn = state.sim.parties.insert_test_party(
            ch1_id,
            3,
            &[(ch1_id, "HeadlessPick1"), (ch2_id, "HeadlessPick2")],
        );
        let alloc_turn = (pid_turn, 3i32, vec![ch1_id, ch2_id]);
        match resolve_party_item_recipient(
            &rt.world_data,
            &st,
            &mut state,
            1,
            ch1_id,
            Some(&alloc_turn),
            false,
            Some(1),
            1864,
            0,
            true,
            2.0,
            1,
            false,
            &empty,
        ) {
            PartyLootPlan::Award(t) => {
                assert_eq!(t.char_id, ch2_id, "non-quest item must rotate to ch2 at cursor=1");
                assert_eq!(t.next_cursor, Some((pid_turn, 2)));
            }
            PartyLootPlan::Refused { .. } => panic!("non-quest item pickup unexpectedly refused"),
        }
        // Positive controls: Wolf Pelt (702, is_quest=true) stays on picker ch1 in BOTH mode 3 and mode 2.
        // Pick a deterministic RNG seed whose first draw >= 0.5 so mode 2 selects ch2_id (index 1)
        // for a non-quest item, proving !is_quest is what keeps Wolf Pelt on ch1_id.
        let ch2_roll_seed = (1u64..10_000)
            .find(|&seed| l2_hot_combat_core::CombatRng::new(seed).next_f64() >= 0.5)
            .expect("deterministic seed selecting index 1");
        let pid_rand = state.sim.parties.insert_test_party(
            ch1_id,
            2,
            &[(ch1_id, "HeadlessPick1"), (ch2_id, "HeadlessPick2")],
        );
        let alloc_rand = (pid_rand, 2i32, vec![ch1_id, ch2_id]);
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(ch2_roll_seed);
        match resolve_party_item_recipient(
            &rt.world_data,
            &st,
            &mut state,
            1,
            ch1_id,
            Some(&alloc_rand),
            false,
            Some(0),
            1864,
            0,
            true,
            2.0,
            1,
            false,
            &empty,
        ) {
            PartyLootPlan::Award(t) => {
                assert_eq!(t.char_id, ch2_id, "non-quest item with pinned seed must roll to ch2 in mode 2");
            }
            PartyLootPlan::Refused { .. } => panic!("non-quest random-all pickup unexpectedly refused"),
        }
        for (pid, dist) in [(pid_turn, 3i32), (pid_rand, 2i32)] {
            let alloc = (pid, dist, vec![ch1_id, ch2_id]);
            if dist == 2 {
                state.npc_world.rng = l2_hot_combat_core::CombatRng::new(ch2_roll_seed);
            }
            match resolve_party_item_recipient(
                &rt.world_data,
                &st,
                &mut state,
                1,
                ch1_id,
                Some(&alloc),
                false,
                Some(1),
                702,
                0,
                true,
                0.0,
                1,
                false,
                &empty,
            ) {
                PartyLootPlan::Award(t) => {
                    assert_eq!(t.char_id, ch1_id, "quest item must stay on picker in mode {dist}");
                    assert_eq!(t.next_cursor, None, "quest item must not advance loot cursor in mode {dist}");
                }
                PartyLootPlan::Refused { .. } => panic!("quest item pickup unexpectedly refused"),
            }
        }
    }

    #[test]
    fn ground_item_ttl_evicts_expired_non_pet_and_exempts_pet_collars() {
        let (_dir, store, rt, mut state, _ch1_id, _ch2_id, x, y, z) =
            setup_drop_world("ttl_evict");
        let base_ms = GROUND_ITEM_TTL_MS + 100_000;
        state.sim.manual_now_ms = Some(base_ms + GROUND_ITEM_TTL_MS + 5_000);
        let pet_rec = crate::persistence::PetDataRecord {
            object_id: 42,
            npc_id: 12077,
            level: 15,
            exp: 0,
            sp: 0,
            hp: 100.0,
            mp: 50.0,
            fed: 100,
            dead: false,
            lost_exp: 0,
            name: "TtlWolf".to_string(),
            inventory: Vec::new(),
        };
        // Spawn expired pet collar AHEAD of expired plain drop to confirm deferral does not stall TTL eviction.
        let (old_pet, _) = state.ground_items.spawn_with_pet_data_at(
            2375,
            "Wolf Collar".to_string(),
            1,
            0,
            false,
            20.0,
            x,
            y,
            z,
            Some(pet_rec),
            base_ms,
        );
        let (old_plain, _) = state.ground_items.spawn_with_pet_data_at(
            1060,
            "Old Potion".to_string(),
            1,
            0,
            true,
            1.0,
            x,
            y,
            z,
            None,
            base_ms,
        );
        let (fresh_plain, _) = state.ground_items.spawn_with_pet_data_at(
            1060,
            "Fresh Potion".to_string(),
            1,
            0,
            true,
            1.0,
            x,
            y,
            z,
            None,
            base_ms + GROUND_ITEM_TTL_MS + 4_000,
        );
        for gid in [old_pet, old_plain, fresh_plain] {
            state.sessions.get_mut(&1).unwrap().known_ground_items.insert(gid);
        }

        let mut out = Vec::new();
        tick_ground_pickups(&rt.world_data, &store, &mut state, &HashSet::new(), &mut out);
        assert!(!state.ground_items.contains(old_plain), "expired non-pet item must decay");
        assert!(state.ground_items.contains(old_pet), "pet collar must be exempt from TTL decay");
        assert!(state.ground_items.contains(fresh_plain), "fresh item must stay on ground");
        assert!(!state.sessions[&1].known_ground_items.contains(&old_plain));
        assert!(state.sessions[&1].known_ground_items.contains(&old_pet));
        assert!(state.sessions[&1].known_ground_items.contains(&fresh_plain));
        let deleted_ids: Vec<i32> = packets_for(&out)
            .into_iter()
            .filter_map(|(c, op, body)| {
                if c != 1 || op != 0x12 {
                    return None;
                }
                let mut r = l2_c4_protocol::PacketReader::new(&body);
                r.read_d().ok()
            })
            .collect();
        assert_eq!(
            deleted_ids,
            vec![old_plain as i32],
            "TTL eviction must emit DeleteObject (0x12) only for expired non-pet item"
        );
    }

    #[test]
    fn execute_pickup_rolls_back_ground_item_on_persist_failure() {
        let (dir, store, rt, mut state, ch1_id, _ch2_id, x, y, z) =
            setup_drop_world("pickup_atomic");
        let (gid, _) = state.ground_items.spawn_with_pet_data_at(
            1060,
            "Healing Potion".to_string(),
            2,
            0,
            true,
            5.0,
            x,
            y,
            z,
            None,
            state.wall_clock.now_ms(),
        );
        state.sessions.get_mut(&1).unwrap().known_ground_items.insert(gid);
        let db_conn = rusqlite::Connection::open(dir.path.join("world.sqlite")).unwrap();
        db_conn
            .execute_batch(
                "CREATE TRIGGER fail_pickup_item BEFORE UPDATE ON items \
                 WHEN NEW.selfId = 1060 BEGIN SELECT RAISE(ABORT, 'disk fail'); END;",
            )
            .unwrap();
        let mut out = Vec::new();
        execute_pickup_now(&rt.world_data, &store, &mut state, 1, gid, &mut out);
        assert!(
            state.ground_items.contains(gid),
            "DB failure must preserve ground item"
        );
        assert!(packets_for(&out).iter().any(|(c, op, _)| *c == 1 && *op == 0x25));

        // Positive control: once trigger is dropped, pickup commits and removes ground item.
        db_conn.execute_batch("DROP TRIGGER fail_pickup_item;").unwrap();
        out.clear();
        execute_pickup_now(&rt.world_data, &store, &mut state, 1, gid, &mut out);
        assert!(!state.ground_items.contains(gid));
        let amount = store
            .lock()
            .unwrap()
            .character_by_id(ch1_id)
            .unwrap()
            .items
            .iter()
            .find(|i| i.self_id == 1060)
            .unwrap()
            .amount;
        assert_eq!(amount, 7);
    }
}
