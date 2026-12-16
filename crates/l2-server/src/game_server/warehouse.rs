//! Player Personal Warehouse dialog, bypasses, and deposit/withdraw handlers
//! (`NpcTalk` warehouse greeting, `NpcBypasses/Warehouse.js`, `PersonalWarehouse.js`).

use std::collections::HashSet;
use std::fmt::Write as _;
use std::sync::OnceLock;

use l2_c4_protocol::economy_responses::{
    encode_ware_house_deposit_list, encode_ware_house_withdrawal_list, WAREHOUSE_ITEM_F64_STRIDE,
};
use l2_c4_protocol::game_responses::{encode_action_failed, encode_console_text};
use l2_items_core::paperdoll::is_castle_regalia;
use l2_quest_core::{mid_quest, registry::disabled_reason, scripted, second_prof};
use l2_world_data::ADENA_ITEM_ID;

use crate::data_loader::LoadedWorldData;
use crate::persistence::{
    ItemRecord, WarehouseError, WarehouseLineSpec, DEFAULT_PLAYER_WAREHOUSE_SLOTS,
    MAX_WAREHOUSE_LINES, WAREHOUSE_DEPOSIT_FEE_PER_SLOT,
};

use super::items::refresh_actor_equipment_and_stats;
use super::npc_dialog::send_npc_html;
use super::*;

const WAREHOUSE_INTERACTION_RADIUS: f64 = 300.0;
const ARENA_MANAGER_NPC_ID: u32 = 8225;
const SYSMSG_INVENTORY_FULL: i32 = 129;
const SYSMSG_NOT_ENOUGH_ADENA: i32 = 279;
const SYSMSG_WEIGHT_LIMIT: i32 = 422;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum WarehouseMode {
    Deposit,
    Withdraw,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ActiveWarehouse {
    pub mode: WarehouseMode,
}

/// Returns `true` when the NPC uses the generic warehouse greeting (`NpcTalk.js::WAREHOUSE_TITLE`).
#[inline]
pub(super) fn is_warehouse_npc_talk(npc_self_id: u32, title: &str) -> bool {
    if npc_self_id == ARENA_MANAGER_NPC_ID {
        return false;
    }
    title.eq_ignore_ascii_case("Warehouse Keeper")
        || title.eq_ignore_ascii_case("Warehouse Chief")
        || title.eq_ignore_ascii_case("Warehouse Freightman")
}

fn extra_quest_npcs() -> &'static HashSet<i32> {
    static NPCS: OnceLock<HashSet<i32>> = OnceLock::new();
    NPCS.get_or_init(|| {
        let mut set = HashSet::new();
        for id in scripted::all_ids() {
            if disabled_reason(id).is_none() {
                if let Some(m) = scripted::meta(id) {
                    set.extend(m.npcs.iter().copied());
                }
            }
        }
        for id in mid_quest::all_ids() {
            if disabled_reason(id).is_none() {
                if let Some(m) = mid_quest::meta(id) {
                    set.extend(m.npcs.iter().copied());
                }
            }
        }
        for id in second_prof::all_ids() {
            if disabled_reason(id).is_none() {
                if let Some(m) = second_prof::meta(id) {
                    set.extend(m.npcs.iter().copied());
                }
            }
        }
        set
    })
}

/// Sends the Personal Warehouse NPC greeting HTML + `ActionFailed` (`NpcTalk.js`).
pub(super) fn show_warehouse_talk(
    sessions: &mut HashMap<u64, ConnSession>,
    conn_id: u64,
    npc_object_id: u32,
    npc_self_id: u32,
    quest_link: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let show_quest = quest_link
        || i32::try_from(npc_self_id).is_ok_and(|id| extra_quest_npcs().contains(&id));
    let mut html = String::from(
        "<html><body><center><br>Personal Warehouse<br><br>\
         <a action=\"bypass -h warehouse deposit\">Deposit item</a><br>\
         <a action=\"bypass -h warehouse withdraw\">Withdraw item</a>",
    );
    if show_quest {
        let _ = write!(
            &mut html,
            "<br><a action=\"bypass -h html {npc_self_id}-quest\">Quest</a><br>"
        );
    }
    html.push_str("</center></body></html>");
    send_npc_html(sessions, conn_id, npc_object_id, &html, outbound);
}

#[inline]
fn total_adena_of(items: &[ItemRecord]) -> i64 {
    items
        .iter()
        .filter(|it| it.self_id == ADENA_ITEM_ID && !it.equipped && it.amount > 0)
        .map(|it| it.amount)
        .fold(0i64, i64::saturating_add)
}

/// Mirrors `WarehouseItemRules.js::canDeposit(item)`.
#[inline]
fn can_deposit_item(world_data: &LoadedWorldData, item: &ItemRecord) -> bool {
    if item.amount <= 0 || item.equipped || is_castle_regalia(item.self_id) || item.class2 == 3 {
        return false;
    }
    let is_quest = world_data
        .static_world
        .get_item_meta(item.self_id)
        .is_some_and(|m| m.kind == "Other.Quest");
    !is_quest
}

#[inline]
fn item_is_stackable(world_data: &LoadedWorldData, self_id: u32) -> bool {
    world_data
        .item_wire
        .get(&self_id)
        .is_some_and(|w| w.stackable)
}

fn pack_warehouse_rows(items: &[ItemRecord]) -> Vec<f64> {
    let mut rows = Vec::with_capacity(items.len() * WAREHOUSE_ITEM_F64_STRIDE);
    for it in items {
        rows.push(f64::from(it.class1));
        rows.push(it.id as f64);
        rows.push(f64::from(it.self_id));
        rows.push(it.amount as f64);
        rows.push(f64::from(it.class2));
        rows.push(item_body_part(it));
        rows.push(f64::from(it.enchant));
    }
    rows
}

fn sorted_deposit_items<'a>(
    world_data: &LoadedWorldData,
    items: &'a [ItemRecord],
    login_max_item_id: i64,
) -> Vec<&'a ItemRecord> {
    let mut out: Vec<&ItemRecord> = items
        .iter()
        .filter(|it| can_deposit_item(world_data, it))
        .collect();
    out.sort_by_key(|it| {
        if it.id <= login_max_item_id {
            (0u8, it.self_id, it.id)
        } else {
            (1u8, 0u32, it.id)
        }
    });
    out
}

/// Validates player state and distance to the active warehouse NPC (`PersonalWarehouse.js::isWarehouseNpc`).
fn is_warehouse_npc(state: &WorldState, conn_id: u64) -> bool {
    let Some((player_id, active_talk)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld || s.active_enchant_item.is_some() {
            return None;
        }
        let actor = s.actor.as_ref()?;
        if actor.private_store_type != 0 {
            return None;
        }
        Some((actor.char_id as u32, s.active_npc_talk.as_ref()?))
    }) else {
        return false;
    };
    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return false;
    };
    if (psnap.flags & FLAG_ALIVE) == 0 {
        return false;
    }
    let Some(npc) = state.npc_world.npcs.get(&active_talk.object_id) else {
        return false;
    };
    if npc.dead
        || npc.template.self_id != active_talk.self_id
        || !is_warehouse_npc_talk(npc.template.self_id, &npc.template.title)
    {
        return false;
    }
    let Some(nsnap) = state.hot_world.get_entity(active_talk.object_id) else {
        return false;
    };
    let dx = f64::from(psnap.x) - f64::from(nsnap.x);
    let dy = f64::from(psnap.y) - f64::from(nsnap.y);
    (dx * dx + dy * dy) <= (WAREHOUSE_INTERACTION_RADIUS * WAREHOUSE_INTERACTION_RADIUS)
}

/// Handles `bypass -h warehouse <deposit|withdraw>` (`NpcBypasses/Warehouse.js`).
pub(super) fn handle_bypass_warehouse(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    if !is_warehouse_npc(state, conn_id) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    let Some((char_id, username, login_max_item_id)) =
        state.sessions.get_mut(&conn_id).and_then(|s| {
            let actor = s.actor.as_ref()?;
            let username = s.username.clone()?;
            s.active_npc_shop = None;
            s.active_npc_sell_shop = None;
            Some((actor.char_id, username, s.login_max_item_id))
        })
    else {
        return;
    };

    let mode = parts.get(1).copied().unwrap_or("");
    match mode {
        "deposit" => {
            let (adena, items) = {
                let Ok(st) = runtime.store.lock() else {
                    return;
                };
                let Some(ch) = st.character_by_id(char_id) else {
                    return;
                };
                (total_adena_of(&ch.items), ch.items)
            };
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.active_warehouse = Some(ActiveWarehouse {
                    mode: WarehouseMode::Deposit,
                });
            }
            let deposit_items =
                sorted_deposit_items(&runtime.world_data, &items, login_max_item_id);
            let mut rows = Vec::with_capacity(deposit_items.len() * WAREHOUSE_ITEM_F64_STRIDE);
            for it in deposit_items {
                rows.push(f64::from(it.class1));
                rows.push(it.id as f64);
                rows.push(f64::from(it.self_id));
                rows.push(it.amount as f64);
                rows.push(f64::from(it.class2));
                rows.push(item_body_part(it));
                rows.push(f64::from(it.enchant));
            }
            let list_pkt = encode_ware_house_deposit_list(1, adena as i32, &rows);
            let fail_pkt = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &list_pkt, outbound);
            queue_send(&mut state.sessions, conn_id, &fail_pkt, outbound);
        }
        "withdraw" => {
            let (adena, wh_items) = {
                let Ok(st) = runtime.store.lock() else {
                    return;
                };
                let Some(ch) = st.character_by_id(char_id) else {
                    return;
                };
                let Ok(wh) = st.fetch_account_warehouse_items(char_id, &username) else {
                    if let Some(session) = state.sessions.get_mut(&conn_id) {
                        session.active_warehouse = None;
                    }
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                };
                (total_adena_of(&ch.items), wh)
            };
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.active_warehouse = Some(ActiveWarehouse {
                    mode: WarehouseMode::Withdraw,
                });
            }
            let rows = pack_warehouse_rows(&wh_items);
            let list_pkt = encode_ware_house_withdrawal_list(1, adena as i32, &rows);
            let fail_pkt = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &list_pkt, outbound);
            queue_send(&mut state.sessions, conn_id, &fail_pkt, outbound);
        }
        _ => {
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.active_warehouse = None;
            }
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        }
    }
}

impl GameRuntime {
    /// Handles `SendWareHouseDepositList` / `WarehouseDeposit` (opcode `0x31`).
    pub(super) fn on_warehouse_deposit(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        pairs_flat_opt: Option<Vec<i32>>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, username, active_wh)) = state.sessions.get(&conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = s.actor.as_ref()?;
            let username = s.username.as_ref()?.clone();
            Some((actor.char_id, username, s.active_warehouse))
        }) else {
            return;
        };

        let Some(pairs_flat) = pairs_flat_opt else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        if active_wh.map(|w| w.mode) != Some(WarehouseMode::Deposit)
            || !is_warehouse_npc(state, conn_id)
            || pairs_flat.len() % 2 != 0
            || pairs_flat.len() / 2 > MAX_WAREHOUSE_LINES
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let count = pairs_flat.len() / 2;
        let outcome: Result<(), WarehouseError> = {
            let Ok(mut st) = self.store.lock() else {
                return;
            };
            let Some(ch) = st.character_by_id(char_id) else {
                return;
            };

            let mut seen = HashSet::with_capacity(count);
            let mut lines = Vec::with_capacity(count);
            let mut valid = true;
            for pair in pairs_flat.chunks_exact(2) {
                let item_id = i64::from(pair[0]);
                let amount = i64::from(pair[1]);
                if item_id <= 0 || amount <= 0 || !seen.insert(item_id) {
                    valid = false;
                    break;
                }
                let Some(item) = ch.items.iter().find(|it| it.id == item_id) else {
                    valid = false;
                    break;
                };
                if !can_deposit_item(&self.world_data, item) || amount > item.amount {
                    valid = false;
                    break;
                }
                let stackable = item_is_stackable(&self.world_data, item.self_id);
                if !stackable && amount != 1 {
                    valid = false;
                    break;
                }
                lines.push(WarehouseLineSpec {
                    item_id,
                    self_id: item.self_id,
                    amount,
                    stackable,
                });
            }

            if !valid {
                Err(WarehouseError::InvalidTransfer)
            } else {
                st.warehouse_deposit_batch(
                    char_id,
                    &username,
                    &lines,
                    DEFAULT_PLAYER_WAREHOUSE_SLOTS,
                    WAREHOUSE_DEPOSIT_FEE_PER_SLOT,
                )
                .map(|_| ())
            }
        };

        match outcome {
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
            Err(WarehouseError::NotEnoughAdena) => {
                let msg = encode_console_text(SYSMSG_NOT_ENOUGH_ADENA, &[]);
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
            Err(_) => {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
        }
    }

    /// Handles `SendWareHouseWithDrawList` / `WarehouseWithdraw` (opcode `0x32`).
    pub(super) fn on_warehouse_withdraw(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        pairs_flat_opt: Option<Vec<i32>>,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, username, max_load, active_wh)) =
            state.sessions.get(&conn_id).and_then(|s| {
                if s.phase != ConnPhase::InWorld {
                    return None;
                }
                let actor = s.actor.as_ref()?;
                let username = s.username.as_ref()?.clone();
                Some((actor.char_id, username, actor.max_load, s.active_warehouse))
            })
        else {
            return;
        };

        let Some(pairs_flat) = pairs_flat_opt else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        if active_wh.map(|w| w.mode) != Some(WarehouseMode::Withdraw)
            || !is_warehouse_npc(state, conn_id)
            || pairs_flat.len() % 2 != 0
            || pairs_flat.len() / 2 > MAX_WAREHOUSE_LINES
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let count = pairs_flat.len() / 2;
        let outcome: Result<Vec<ItemRecord>, WarehouseError> = {
            let Ok(mut st) = self.store.lock() else {
                return;
            };
            let current_wh = st.fetch_account_warehouse_items(char_id, &username);
            match current_wh {
                Err(err) => Err(err),
                Ok(wh_items) => {
                    let mut seen = HashSet::with_capacity(count);
                    let mut lines = Vec::with_capacity(count);
                    let mut valid = true;
                    for pair in pairs_flat.chunks_exact(2) {
                        let item_id = i64::from(pair[0]);
                        let amount = i64::from(pair[1]);
                        if item_id <= 0 || amount <= 0 || !seen.insert(item_id) {
                            valid = false;
                            break;
                        }
                        let Some(item) = wh_items.iter().find(|it| it.id == item_id) else {
                            valid = false;
                            break;
                        };
                        if amount > item.amount {
                            valid = false;
                            break;
                        }
                        let stackable = item_is_stackable(&self.world_data, item.self_id);
                        if !stackable && amount != 1 {
                            valid = false;
                            break;
                        }
                        lines.push(WarehouseLineSpec {
                            item_id,
                            self_id: item.self_id,
                            amount,
                            stackable,
                        });
                    }
                    if !valid {
                        Err(WarehouseError::InvalidTransfer)
                    } else {
                        st.warehouse_withdraw_batch(char_id, &username, &lines, max_load)
                    }
                }
            }
        };

        match outcome {
            Ok(remaining_wh) => {
                let updated = refresh_actor_equipment_and_stats(
                    &self.world_data,
                    &self.store,
                    state,
                    conn_id,
                    false,
                    false,
                    false,
                    outbound,
                );
                if let Some((ch, view)) = updated {
                    let su_pkt = build_self_vitals_and_load_status_update(
                        ch.id as i32,
                        ch.hp,
                        ch.max_hp,
                        ch.mp,
                        ch.max_mp,
                        ch.cp,
                        ch.max_cp,
                        view.cur_load,
                        view.max_load,
                    );
                    let items_pkt = build_items_list_sorted_packet(false, &ch.items);
                    queue_send(&mut state.sessions, conn_id, &su_pkt, outbound);
                    queue_send(&mut state.sessions, conn_id, &items_pkt, outbound);
                    if state
                        .sessions
                        .get(&conn_id)
                        .is_some_and(|s| s.active_warehouse == active_wh)
                    {
                        let adena = total_adena_of(&ch.items);
                        let rows = pack_warehouse_rows(&remaining_wh);
                        let wh_pkt =
                            encode_ware_house_withdrawal_list(1, adena as i32, &rows);
                        queue_send(&mut state.sessions, conn_id, &wh_pkt, outbound);
                    }
                }
            }
            Err(WarehouseError::InventoryFull) => {
                let msg = encode_console_text(SYSMSG_INVENTORY_FULL, &[]);
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
            }
            Err(WarehouseError::WeightLimit) => {
                let msg = encode_console_text(SYSMSG_WEIGHT_LIMIT, &[]);
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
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
    use crate::persistence::AddItemSpec;
    use l2_c4_protocol::PacketReader;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};

    static WH_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    struct LocalTempDir {
        path: PathBuf,
    }

    impl LocalTempDir {
        fn new(tag: &str) -> Self {
            let seq = WH_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "l2_warehouse_test_{tag}_{}_{}",
                std::process::id(),
                seq
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }
    }

    impl Drop for LocalTempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn setup_wilford_runtime() -> (LocalTempDir, GameRuntime, u64, i64, u32) {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let temp = LocalTempDir::new("wilford");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "test").unwrap();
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
            world_data,
            store,
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(state),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
        };

        let mut st_lock = runtime.state.lock().unwrap();
        let wilford_tmpl = Arc::clone(
            runtime
                .world_data
                .npc_templates
                .get(&7005)
                .expect("Wilford 7005"),
        );
        let wilford_id = st_lock.npc_world.allocate_id();
        let wx = -82706;
        let wy = 244551;
        let wz = -3727;
        let _ = st_lock.hot_world.upsert_entity(EntitySpec {
            entity_id: wilford_id,
            flags: l2_hot_world_core::FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: wilford_tmpl.max_hp as f32,
            max_hp: wilford_tmpl.max_hp as f32,
            mp: wilford_tmpl.max_mp as f32,
            max_mp: wilford_tmpl.max_mp as f32,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: wx as f32,
            y: wy as f32,
            z: wz as f32,
            move_speed: 80.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        st_lock
            .aoi_grid
            .upsert(wilford_id, f64::from(wx), f64::from(wy));
        st_lock.npc_world.npcs.insert(
            wilford_id,
            NpcInstance {
                id: wilford_id,
                template: wilford_tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
            show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
            },
        );

        let char_id = {
            let mut st = runtime.store.lock().unwrap();
            let ch = st
                .create_character(NewCharacterSpec {
                    username: "headless_1".to_string(),
                    name: "WhWireHuman".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 5,
                    hp: 80.0,
                    max_hp: 80.0,
                    mp: 30.0,
                    max_mp: 30.0,
                    cp: 32.0,
                    max_cp: 32.0,
                    loc_x: wx + 25,
                    loc_y: wy,
                    loc_z: wz,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap();
            st.add_item(
                ch.id,
                AddItemSpec {
                    self_id: 57,
                    name: "Adena".to_string(),
                    amount: 5000,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            st.add_item(
                ch.id,
                AddItemSpec {
                    self_id: 1060,
                    name: "Lesser Healing Potion".to_string(),
                    amount: 5,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            ch.id
        };

        let (view, login_max_item_id) = {
            let st = runtime.store.lock().unwrap();
            let ch = st.character_by_id(char_id).unwrap();
            let max_id = ch.items.iter().map(|i| i.id).max().unwrap_or(0);
            let (_, view) = build_user_info_and_view_with_stats(&ch, &runtime.world_data, 0, true);
            (view, max_id)
        };
        let _ = st_lock.hot_world.upsert_entity(EntitySpec {
            entity_id: char_id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 80.0,
            max_hp: 80.0,
            mp: 30.0,
            max_mp: 30.0,
            cp: 32.0,
            max_cp: 32.0,
            hp_regen: 2.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: (wx + 25) as f32,
            y: wy as f32,
            z: wz as f32,
            move_speed: 115.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        let conn_id = 1u64;
        st_lock.char_to_conn.insert(char_id, conn_id);
        let mut sess = ConnSession::new([0u8; 8]);
        sess.phase = ConnPhase::InWorld;
        sess.username = Some("headless_1".to_string());
        sess.selected_char_id = Some(char_id);
        sess.login_max_item_id = login_max_item_id;
        sess.known_npcs.insert(wilford_id);
        sess.actor = Some(view);
        st_lock.sessions.insert(conn_id, sess);
        drop(st_lock);
        (temp, runtime, conn_id, char_id, wilford_id)
    }

    fn extract_packets(outbound: &[OutboundCmd]) -> Vec<Vec<u8>> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => unframe_body(frame).ok().map(|b| b.to_vec()),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn wilford_greeting_and_deposit_withdraw_roundtrip_work() {
        let (_temp, runtime, conn_id, char_id, wilford_id) = setup_wilford_runtime();
        let mut state = runtime.state.lock().unwrap();
        assert!(!is_warehouse_npc_talk(8225, "Warehouse Keeper"));
        assert!(is_warehouse_npc_talk(7005, "Warehouse Keeper"));

        let potion_id = runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .find(|i| i.self_id == 1060)
            .unwrap()
            .id;

        // Negative guard: deposit without active warehouse window -> ActionFailed.
        let mut bad_out = Vec::new();
        runtime.on_warehouse_deposit(
            &mut state,
            conn_id,
            Some(vec![potion_id as i32, 1]),
            &mut bad_out,
        );
        assert_eq!(
            extract_packets(&bad_out).iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x25]
        );

        // Talk to Wilford -> Personal Warehouse HTML + Quest link + ActionFailed.
        let mut talk_out = Vec::new();
        super::super::npc_dialog::on_npc_talk(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            conn_id,
            wilford_id,
            &mut talk_out,
        );
        let talk_pkts = extract_packets(&talk_out);
        assert_eq!(
            talk_pkts.iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x0f, 0x25]
        );
        let mut hr = PacketReader::new(&talk_pkts[0]);
        let _ = hr.read_d().unwrap();
        let html = hr.read_s().unwrap();
        assert!(html.contains("Personal Warehouse"));
        assert!(html.contains("bypass -h warehouse deposit"));
        assert!(html.contains("bypass -h html 7005-quest"));

        // Open deposit list -> WareHouseDepositList (0x41) + ActionFailed (0x25).
        let mut dep_open_out = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "warehouse deposit", &mut dep_open_out);
        let dep_open_pkts = extract_packets(&dep_open_out);
        assert_eq!(
            dep_open_pkts.iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x41, 0x25]
        );

        // Deposit 2 potions -> ItemsList (0x1b), Adena 5000 -> 4970.
        let mut dep_out = Vec::new();
        runtime.on_warehouse_deposit(
            &mut state,
            conn_id,
            Some(vec![potion_id as i32, 2]),
            &mut dep_out,
        );
        let dep_pkts = extract_packets(&dep_out);
        assert_eq!(
            dep_pkts.iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x1b]
        );

        // Open withdraw list -> WareHouseWithdrawalList (0x42) + ActionFailed (0x25).
        let mut wd_open_out = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "warehouse withdraw", &mut wd_open_out);
        let wd_open_pkts = extract_packets(&wd_open_out);
        assert_eq!(
            wd_open_pkts.iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x42, 0x25]
        );
        let mut wr = PacketReader::new(&wd_open_pkts[0]);
        assert_eq!(wr.read_h().unwrap(), 1);
        assert_eq!(wr.read_d().unwrap(), 4970);
        assert_eq!(wr.read_h().unwrap(), 1);
        let _c1 = wr.read_h().unwrap();
        let wh_obj_id = wr.read_d().unwrap();
        assert_eq!(wr.read_d().unwrap(), 1060);
        assert_eq!(wr.read_d().unwrap(), 2);

        // Withdraw 1 potion -> StatusUpdate (0x0e) + ItemsList (0x1b) + WareHouseWithdrawalList (0x42).
        let mut wd_out = Vec::new();
        runtime.on_warehouse_withdraw(&mut state, conn_id, Some(vec![wh_obj_id, 1]), &mut wd_out);
        let wd_pkts = extract_packets(&wd_out);
        assert_eq!(
            wd_pkts.iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x0e, 0x1b, 0x42]
        );

        // Positive controls: re-read inventory and warehouse row counts/amounts after final withdraw.
        let st = runtime.store.lock().unwrap();
        let ch_after = st.character_by_id(char_id).unwrap();
        let adena_after = ch_after
            .items
            .iter()
            .find(|i| i.self_id == 57)
            .unwrap()
            .amount;
        let potion_after = ch_after
            .items
            .iter()
            .find(|i| i.self_id == 1060)
            .unwrap()
            .amount;
        assert_eq!(ch_after.items.len(), 2);
        assert_eq!(adena_after, 4970);
        assert_eq!(potion_after, 4);
        let wh_after = st
            .fetch_account_warehouse_items(char_id, "headless_1")
            .unwrap();
        assert_eq!(wh_after.len(), 1);
        assert_eq!(wh_after[0].self_id, 1060);
        assert_eq!(wh_after[0].amount, 1);
    }

    #[test]
    fn warehouse_rejects_out_of_range_npc() {
        let (_temp, runtime, conn_id, char_id, wilford_id) = setup_wilford_runtime();
        let mut state = runtime.state.lock().unwrap();
        let mut talk_out = Vec::new();
        super::super::npc_dialog::on_npc_talk(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            conn_id,
            wilford_id,
            &mut talk_out,
        );
        let _ = state
            .hot_world
            .set_position(char_id as u32, -82000.0, 244551.0, -3727.0);

        let mut out = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "warehouse deposit", &mut out);
        assert_eq!(
            extract_packets(&out).iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x25]
        );
    }
}
