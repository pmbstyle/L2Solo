//! Enchant scroll activation (`UseItem` -> `ChooseInventoryItem`) and
//! `EnchantItem` (`0x58`) execution (`EnchantResult` + DB persistence + stat refresh).

use l2_c4_protocol::game_responses::{
    encode_choose_inventory_item, encode_console_text, encode_enchant_result, ConsoleParam,
};
use l2_c4_rules_core::is_magic_weapon;
use l2_economy_verified::apply_enchant;
use l2_items_core::enchant_rules::{
    break_crystal_yield, crystal_id_for_grade, enchant_category, enchant_chance,
    enchant_skill_crystal_spec, is_safe_enchant, max_enchant_for, resolve_enchant_scroll,
    valid_enchant_target, valid_target_item_crystal_type, EnchantCategory, EnchantConfig,
    EnchantScrollType,
};

use crate::persistence::{EnchantPersistAction, ItemRecord};

use super::items::refresh_actor_equipment_and_stats;
use super::actor_stats::rules_weapon_kind_id;
use super::*;

const CONSOLE_ENCHANT_SUCCESS: i32 = 62;
const CONSOLE_ENCHANT_SUCCESS_PLUS: i32 = 63;
const CONSOLE_ENCHANT_BREAK: i32 = 64;
const CONSOLE_ENCHANT_BREAK_PLUS: i32 = 65;
const CONSOLE_ENCHANT_BLESSED_FAIL: i32 = 1517;
const CONSOLE_EARNED_AMOUNT_OF: i32 = 53;
const CONSOLE_PARAM_NUMBER: i32 = 1;
const CONSOLE_PARAM_ITEM: i32 = 3;

const ENCHANT_RESULT_SUCCESS: i32 = 0;
const ENCHANT_RESULT_BREAK: i32 = 1;
const ENCHANT_RESULT_CANCEL_OR_FAIL: i32 = 2;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct ActiveEnchantItem {
    pub item_id: i64,
    pub self_id: u32,
}

#[inline]
fn send_enchant_break_packets(
    sessions: &mut HashMap<u64, ConnSession>,
    conn_id: u64,
    target_self_id: u32,
    old_level: i32,
    crystal_id: u32,
    crystal_amount: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let break_msg = if old_level > 0 {
        encode_console_text(
            CONSOLE_ENCHANT_BREAK_PLUS,
            &[
                ConsoleParam::Int {
                    kind: CONSOLE_PARAM_NUMBER,
                    value: old_level,
                },
                ConsoleParam::Int {
                    kind: CONSOLE_PARAM_ITEM,
                    value: target_self_id as i32,
                },
            ],
        )
    } else {
        encode_console_text(
            CONSOLE_ENCHANT_BREAK,
            &[ConsoleParam::Int {
                kind: CONSOLE_PARAM_ITEM,
                value: target_self_id as i32,
            }],
        )
    };
    queue_send(sessions, conn_id, &break_msg, outbound);
    if crystal_amount > 0 {
        let crystal_msg = encode_console_text(
            CONSOLE_EARNED_AMOUNT_OF,
            &[
                ConsoleParam::Int {
                    kind: CONSOLE_PARAM_ITEM,
                    value: crystal_id as i32,
                },
                ConsoleParam::Int {
                    kind: CONSOLE_PARAM_NUMBER,
                    value: crystal_amount,
                },
            ],
        );
        queue_send(sessions, conn_id, &crystal_msg, outbound);
    }
    let res = encode_enchant_result(ENCHANT_RESULT_BREAK);
    queue_send(sessions, conn_id, &res, outbound);
}

#[inline]
fn send_enchant_failure(state: &mut WorldState, conn_id: u64, outbound: &mut Vec<OutboundCmd>) {
    let pkt = encode_enchant_result(ENCHANT_RESULT_CANCEL_OR_FAIL);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

#[derive(Debug)]
pub(super) struct EnchantPlan<'a> {
    pub scroll: &'a ItemRecord,
    pub target: &'a ItemRecord,
    pub category: EnchantCategory,
    pub grade: String,
    pub is_full_body: bool,
    pub is_safe: bool,
    pub chance: f64,
    pub max_level: i32,
    pub blessed: bool,
    pub fallback: Option<crate::persistence::WeaponFallback<'a>>,
}

pub(super) enum EnchantExecOutcome {
    Success {
        target_self_id: u32,
        old_level: i32,
    },
    BlessedFail,
    Break {
        target_self_id: u32,
        old_level: i32,
        crystal_id: u32,
        crystal_amount: i32,
    },
}
/// A resolved roll can cross the persistence queue without retaining the
/// world or the character. Object and paperdoll checks stay in SQLite.
pub(super) struct PreparedEnchant {
    scroll: (i64, u32),
    target: (i64, u32, i16, bool),
    action: EnchantPersistAction,
    outcome: EnchantExecOutcome,
    fallback: Option<(Vec<ItemRecord>, Vec<crate::persistence::EquipStateChange>)>,
}

impl PreparedEnchant {
    pub fn commit(
        self,
        st: &mut crate::persistence::WorldStore,
        char_id: i64,
    ) -> std::io::Result<EnchantExecOutcome> {
        let (scroll_id, scroll_self_id) = self.scroll;
        let (target_id, target_self_id, level, worn) = self.target;
        let (reviewed, changes) = self.fallback.unzip();
        st.enchant_with_fallback(
            char_id,
            scroll_id,
            scroll_self_id,
            target_id,
            target_self_id,
            level,
            Some(worn),
            self.action,
            reviewed.as_deref().zip(changes).map(|(reviewed, changes)| {
                crate::persistence::WeaponFallback { reviewed, changes }
            }),
        )?;
        Ok(self.outcome)
    }
}

impl EnchantPlan<'_> {
    /// The C4 client and autonomous characters consume the exact objects
    /// selected by the validator and share the same failure and payout rules.
    pub fn commit(
        self,
        world_data: &LoadedWorldData,
        st: &mut crate::persistence::WorldStore,
        char_id: i64,
        rolled_unit: f64,
    ) -> std::io::Result<EnchantExecOutcome> {
        self.prepare(world_data, rolled_unit)?.commit(st, char_id)
    }

    pub fn prepare(
        self,
        world_data: &LoadedWorldData,
        rolled_unit: f64,
    ) -> std::io::Result<PreparedEnchant> {
        let Self {
            scroll,
            target,
            category,
            grade,
            is_full_body,
            is_safe,
            chance,
            max_level,
            blessed,
            fallback,
        } = self;
        let old_level = i32::from(target.enchant.max(0));
        let rolled_success = (rolled_unit * 100.0) < chance;
        let safe_arg = if is_safe { (old_level + 1) as u16 } else { 0 };
        let Some(step) = apply_enchant(
            old_level as u16,
            safe_arg,
            max_level as u16,
            rolled_success,
            blessed,
        ) else {
            return Err(std::io::Error::other("invalid enchant step"));
        };

        let scroll_id = scroll.id;
        let scroll_self_id = scroll.self_id;
        let target_item_id = target.id;
        let target_self_id = target.self_id;
        let target_expected_enchant = target.enchant;

        let (action, exec_outcome) = if step.broken {
            let crystal_id = crystal_id_for_grade(&grade).unwrap_or(1458);
            let base_crystals = world_data
                .static_world
                .get_item(target_self_id)
                .map(|it| it.cristals)
                .unwrap_or(0);
            let crystal_amount = break_crystal_yield(
                base_crystals,
                &grade,
                category == EnchantCategory::Weapon,
                is_full_body,
                old_level,
            );
            let crystal_name = world_data
                .item_wire
                .get(&crystal_id)
                .map(|w| w.name.clone())
                .unwrap_or_default();
            (
                EnchantPersistAction::BreakToCrystals {
                    crystal_self_id: crystal_id,
                    crystal_name,
                    crystal_amount: i64::from(crystal_amount),
                },
                EnchantExecOutcome::Break {
                    target_self_id,
                    old_level,
                    crystal_id,
                    crystal_amount,
                },
            )
        } else if i32::from(step.level) > old_level {
            (
                EnchantPersistAction::SetEnchant(step.level as i16),
                EnchantExecOutcome::Success {
                    target_self_id,
                    old_level,
                },
            )
        } else {
            (
                EnchantPersistAction::SetEnchant(0),
                EnchantExecOutcome::BlessedFail,
            )
        };

        Ok(PreparedEnchant {
            scroll: (scroll_id, scroll_self_id),
            target: (target_item_id, target_self_id, target_expected_enchant, target.equipped),
            action,
            outcome: exec_outcome,
            fallback: fallback.map(|f| {
                let reviewed = crate::persistence::reviewed_equipment(f.reviewed, &f.changes);
                (reviewed, f.changes)
            }),
        })
    }
}
/// Checks `target_item_crystal_type` for an enchant scroll skill ID when the
/// skill has a verified `(grade, target)` binding (`2006`/`2007`, `2015..=2022`, `2026..=2030`).
pub(super) fn validate_enchant_skill_crystal_type(
    skill_id: i32,
    category: EnchantCategory,
    item_grade: &str,
) -> bool {
    let Some((req_grade, req_target)) = enchant_skill_crystal_spec(skill_id) else {
        return true;
    };
    valid_target_item_crystal_type(Some(category.as_str()), Some(req_target), item_grade, req_grade)
}

/// Maps verified enchant scroll item IDs (`729..=960`, `6569..=6577`) to their
/// corresponding enchant skill IDs (`2006..=2030`) for crystal-grade checks.
fn enchant_skill_id_for_scroll_item(scroll_self_id: u32) -> Option<i32> {
    match scroll_self_id {
        729 => Some(2006),  // A weapon
        730 => Some(2007),  // A armor
        947 => Some(2015),  // B weapon
        948 => Some(2016),  // B armor
        951 => Some(2017),  // C weapon
        952 => Some(2018),  // C armor
        955 => Some(2019),  // D weapon
        956 => Some(2020),  // D armor
        959 => Some(2021),  // S weapon
        960 => Some(2022),  // S armor
        6577 => Some(2026), // Blessed S weapon
        6569 => Some(2027), // Blessed A weapon
        6571 => Some(2028), // Blessed B weapon
        6573 => Some(2029), // Blessed C weapon
        6575 => Some(2030), // Blessed D weapon
        _ => None,
    }
}

pub(super) fn validate_enchant_plan<'a>(
    world_data: &LoadedWorldData,
    config: &EnchantConfig,
    items: &'a [ItemRecord],
    active: ActiveEnchantItem,
    target_object_id: i64,
) -> Option<EnchantPlan<'a>> {
    let scroll = items
        .iter()
        .find(|it| it.id == active.item_id && it.self_id == active.self_id && it.amount >= 1)?;
    let target = items
        .iter()
        .find(|it| it.id == target_object_id && it.amount > 0)?;
    validate_pair(world_data, config, scroll, target)
}

pub(super) fn validate_pair<'a>(
    world_data: &LoadedWorldData,
    config: &EnchantConfig,
    scroll: &'a ItemRecord,
    target: &'a ItemRecord,
) -> Option<EnchantPlan<'a>> {
    if scroll.id == target.id
        || scroll.amount <= 0
        || target.amount != 1
        || super::olympiad::is_hero_weapon_unenchantable(target.self_id)
        || super::olympiad::is_hero_circlet(target.self_id)
        || super::olympiad::is_noblesse_tiara(target.self_id)
    {
        return None;
    }
    let scroll_rule = resolve_enchant_scroll(scroll.self_id)?;

    let tmpl = world_data.static_world.get_item(target.self_id)?;
    let meta = world_data.static_world.get_item_meta(target.self_id)?;
    let category = enchant_category(&meta.kind)?;
    let grade = if meta.rank.trim().is_empty() {
        "NONE".to_string()
    } else {
        meta.rank.trim().to_ascii_uppercase()
    };
    let amount_i32 = target.amount.clamp(0, i64::from(i32::MAX)) as i32;
    if !valid_enchant_target(
        Some(category.as_str()),
        Some(scroll_rule.target.as_str()),
        &grade,
        scroll_rule.grade,
        target.self_id as i32,
        amount_i32,
    ) {
        return None;
    }
    if let Some(enchant_skill_id) = enchant_skill_id_for_scroll_item(scroll.self_id) {
        if !validate_enchant_skill_crystal_type(enchant_skill_id, category, &grade) {
            return None;
        }
    }

    let old_level = i32::from(target.enchant.max(0));
    let max_level = max_enchant_for(category, config);
    if old_level >= max_level {
        return None;
    }

    // Use the item's canonical paperdoll slot so unequipped full-body armor (DB slot 0)
    // still receives the C4 safe_max_full (+4) threshold.
    let canonical_slot = super::items::item_canonical_slot(world_data, target);
    let is_safe = is_safe_enchant(
        Some(category.as_str()),
        canonical_slot,
        old_level,
        config.safe_max,
        config.safe_max_full,
    );
    let is_magic = category == EnchantCategory::Weapon
        && is_magic_weapon(
            target.self_id,
            rules_weapon_kind_id(&meta.kind),
            tmpl.p_atk,
            tmpl.m_atk,
        );
    let grade_id = match grade.as_str() {
        "D" => 1,
        "C" => 2,
        "B" => 3,
        "A" => 4,
        "S" => 5,
        _ => 0,
    };
    let is_full_body = category == EnchantCategory::Armor && canonical_slot == 15;
    let chance = if is_safe {
        100.0
    } else {
        enchant_chance(
            category,
            scroll_rule.scroll_type,
            is_magic,
            grade_id,
            is_full_body,
            old_level,
            config,
        )
    };
    let blessed = scroll_rule.scroll_type == EnchantScrollType::Blessed;

    Some(EnchantPlan {
        scroll,
        target,
        category,
        grade,
        is_full_body,
        is_safe,
        chance,
        max_level,
        blessed,
        fallback: None,
    })
}

impl GameRuntime {
    pub(super) fn on_use_enchant_scroll(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        item_id: i64,
        self_id: u32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(session) = state.sessions.get_mut(&conn_id) else {
            return;
        };
        if session.combat.active_cast.is_some()
            || session.skill_approach.is_some()
            || session.active_trade.is_some()
            || session.private_store.is_some()
            || session.actor.as_ref().is_some_and(|a| a.private_store_type != 0)
        {
            return;
        }
        session.active_enchant_item = Some(ActiveEnchantItem { item_id, self_id });
        let choose = encode_choose_inventory_item(self_id as i32);
        queue_send(&mut state.sessions, conn_id, &choose, outbound);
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

    pub(super) fn on_enchant_item(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        object_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let enchant_cfg = state.sim.config.enchant.clone();
        self.on_enchant_item_with_config(
            state,
            conn_id,
            object_id,
            &enchant_cfg,
            outbound,
        );
    }

    pub(super) fn on_enchant_item_with_config(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        object_id: i32,
        enchant_config: &EnchantConfig,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some((char_id, is_alive, is_busy, active)) = state.sessions.get_mut(&conn_id).and_then(|s| {
            let active = s.active_enchant_item.take();
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = s.actor.as_ref()?;
            let snap = state.hot_world.get_entity(actor.char_id as u32)?;
            let alive = (snap.flags & FLAG_ALIVE) != 0;
            let busy = s.combat.active_cast.is_some()
                || s.combat.pending_hit.is_some()
                || s.skill_approach.is_some()
                || s.active_trade.is_some()
                || s.private_store.is_some()
                || actor.private_store_type != 0;
            Some((actor.char_id, alive, busy, active))
        }) else {
            return;
        };

        let Some(active) = active else {
            send_enchant_failure(state, conn_id, outbound);
            return;
        };
        if !is_alive || is_busy || object_id <= 0 {
            send_enchant_failure(state, conn_id, outbound);
            return;
        }

        let target_id = i64::from(object_id);
        let rolled_unit = state.npc_world.rng.next_f64();

        let outcome = {
            let Ok(mut st) = self.store.lock() else {
                send_enchant_failure(state, conn_id, outbound);
                return;
            };
            let Some(ch) = st.character_by_id(char_id) else {
                send_enchant_failure(state, conn_id, outbound);
                return;
            };
            let Some(plan) =
                validate_enchant_plan(
                    &self.world_data,
                    enchant_config,
                    &ch.items,
                    active,
                    target_id,
                )
            else {
                send_enchant_failure(state, conn_id, outbound);
                return;
            };

            let Some(exec_outcome) = plan.commit(&self.world_data, &mut st, char_id, rolled_unit).ok() else {
                send_enchant_failure(state, conn_id, outbound);
                return;
            };
            exec_outcome
        };

        match outcome {
            EnchantExecOutcome::Success {
                target_self_id,
                old_level,
            } => {
                let msg = if old_level > 0 {
                    encode_console_text(
                        CONSOLE_ENCHANT_SUCCESS_PLUS,
                        &[
                            ConsoleParam::Int {
                                kind: CONSOLE_PARAM_NUMBER,
                                value: old_level,
                            },
                            ConsoleParam::Int {
                                kind: CONSOLE_PARAM_ITEM,
                                value: target_self_id as i32,
                            },
                        ],
                    )
                } else {
                    encode_console_text(
                        CONSOLE_ENCHANT_SUCCESS,
                        &[ConsoleParam::Int {
                            kind: CONSOLE_PARAM_ITEM,
                            value: target_self_id as i32,
                        }],
                    )
                };
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
                let res = encode_enchant_result(ENCHANT_RESULT_SUCCESS);
                queue_send(&mut state.sessions, conn_id, &res, outbound);
            }
            EnchantExecOutcome::BlessedFail => {
                let msg = encode_console_text(CONSOLE_ENCHANT_BLESSED_FAIL, &[]);
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
                let res = encode_enchant_result(ENCHANT_RESULT_CANCEL_OR_FAIL);
                queue_send(&mut state.sessions, conn_id, &res, outbound);
            }
            EnchantExecOutcome::Break {
                target_self_id,
                old_level,
                crystal_id,
                crystal_amount,
            } => {
                send_enchant_break_packets(
                    &mut state.sessions,
                    conn_id,
                    target_self_id,
                    old_level,
                    crystal_id,
                    crystal_amount,
                    outbound,
                );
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
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::AddItemSpec;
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
                "l2_server_enchant_{tag}_{}_{nanos}",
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

    fn setup_enchant_runtime(
        tag: &str,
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
        store.ensure_account("headless_1", "").unwrap();
        let spawn = world_data.default_spawn_for_class(0);
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "EnchantHero".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 20,
                hp: 300.0,
                max_hp: 300.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 100.0,
                max_cp: 100.0,
                loc_x: spawn.loc_x,
                loc_y: spawn.loc_y,
                loc_z: spawn.loc_z,
                starter_items: vec![NewItemSpec {
                    self_id: 2369,
                    name: "Squire's Sword".to_string(),
                    amount: 1,
                    equipped: false,
                    slot: 7,
                    class1: 0,
                    class2: 0,
                }],
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        store
            .add_item(
                ch.id,
                AddItemSpec {
                    self_id: 129,
                    name: "Sword of Revolution".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 7,
                    stackable: false,
                },
            )
            .unwrap();
        store
            .add_item(
                ch.id,
                AddItemSpec {
                    self_id: 955,
                    name: "Scroll: Enchant Weapon (Grade D)".to_string(),
                    amount: 3,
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
                    self_id: 6575,
                    name: "Blessed Scroll: Enchant Weapon (Grade D)".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();

        let refreshed = store.character_by_id(ch.id).unwrap();
        let store = Arc::new(Mutex::new(store));
        let mut state = empty_world_state(42);
        let mut s = ConnSession::new([0u8; 8]);
        s.phase = ConnPhase::InWorld;
        s.username = Some(refreshed.username.clone());
        s.selected_char_id = Some(refreshed.id);
        let (_, view) = build_user_info_and_view_with_stats(&refreshed, &world_data, 0, true);
        s.actor = Some(view);
        state.sessions.insert(1, s);
        state.char_to_conn.insert(refreshed.id, 1);
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: refreshed.id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 300.0,
            max_hp: 300.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 100.0,
            max_cp: 100.0,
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
            state: Mutex::new(empty_world_state(42)),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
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
    fn enchant_mismatch_safe_success_equipped_stats_blessed_fail_and_break() {
        let cfg = EnchantConfig {
            weapon_chance: 0.0,
            blessed_weapon_chance: 0.0,
            ..EnchantConfig::default()
        };
        let (_dir, _wd, store, rt, mut state, char_id) = setup_enchant_runtime("flow");
        let (ng_id, sword_id, scroll_id, blessed_id) = {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(char_id).unwrap();
            (
                ch.items.iter().find(|i| i.self_id == 2369).unwrap().id,
                ch.items.iter().find(|i| i.self_id == 129).unwrap().id,
                ch.items.iter().find(|i| i.self_id == 955).unwrap().id,
                ch.items.iter().find(|i| i.self_id == 6575).unwrap().id,
            )
        };

        // 1. Negative grade mismatch: D-grade scroll on NG sword -> EnchantResult(2), scroll NOT consumed.
        let mut out = Vec::new();
        rt.on_use_item(&mut state, 1, scroll_id as i32, &mut out);
        let frames = unframe_opcodes(&out);
        let choose = frames.iter().find(|(_, op, _)| *op == 0x6f).unwrap();
        assert_eq!(
            i32::from_le_bytes(choose.2[1..5].try_into().unwrap()),
            955
        );
        out.clear();
        rt.on_enchant_item_with_config(&mut state, 1, ng_id as i32, &cfg, &mut out);
        let frames = unframe_opcodes(&out);
        assert_eq!(frames.len(), 1);
        assert_eq!(frames[0].1, 0x81);
        assert_eq!(i32::from_le_bytes(frames[0].2[1..5].try_into().unwrap()), 2);
        assert_eq!(
            store
                .lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.id == scroll_id)
                .unwrap()
                .amount,
            3
        );

        // 2. Equip Sword of Revolution (129), then safe enchant +0 -> +1 -> +2 -> +3 -> +4 (weapon glow & stats update).
        out.clear();
        rt.on_use_item(&mut state, 1, sword_id as i32, &mut out);
        let base_patk = state.sessions[&1].actor.as_ref().unwrap().combat.p_atk;

        for expected_ench in 1..=3 {
            out.clear();
            rt.on_use_item(&mut state, 1, scroll_id as i32, &mut out);
            assert!(unframe_opcodes(&out).iter().any(|(_, op, _)| *op == 0x6f));
            out.clear();
            rt.on_enchant_item_with_config(&mut state, 1, sword_id as i32, &cfg, &mut out);
            let frames = unframe_opcodes(&out);
            let res = frames.iter().find(|(_, op, _)| *op == 0x81).unwrap();
            assert_eq!(i32::from_le_bytes(res.2[1..5].try_into().unwrap()), 0);
            assert!(frames.iter().any(|(_, op, _)| *op == 0x04));
            assert!(frames.iter().any(|(_, op, _)| *op == 0x1b));
            let ch = store.lock().unwrap().character_by_id(char_id).unwrap();
            assert_eq!(
                ch.items.iter().find(|i| i.id == sword_id).unwrap().enchant,
                expected_ench
            );
        }
        let plus3_patk = state.sessions[&1].actor.as_ref().unwrap().combat.p_atk;
        assert!(plus3_patk > base_patk, "enchanted weapon must raise live P.Atk");

        // 3. Above safeMax (at +3), blessed scroll with 0% chance resets enchant to 0 without breaking.
        out.clear();
        rt.on_use_item(&mut state, 1, blessed_id as i32, &mut out);
        out.clear();
        rt.on_enchant_item_with_config(&mut state, 1, sword_id as i32, &cfg, &mut out);
        let frames = unframe_opcodes(&out);
        let res = frames.iter().find(|(_, op, _)| *op == 0x81).unwrap();
        assert_eq!(i32::from_le_bytes(res.2[1..5].try_into().unwrap()), 2);
        let ch = store.lock().unwrap().character_by_id(char_id).unwrap();
        assert_eq!(ch.items.iter().find(|i| i.id == sword_id).unwrap().enchant, 0);

        // 4. Set enchant to +3 and use normal scroll with 0% chance -> breaks into D-grade crystals (1458).
        store
            .lock()
            .unwrap()
            .set_item_enchant(char_id, sword_id, 3)
            .unwrap();
        store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                AddItemSpec {
                    self_id: 955,
                    name: String::new(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        let fresh_scroll_id = store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .find(|i| i.self_id == 955)
            .unwrap()
            .id;

        out.clear();
        rt.on_use_item(&mut state, 1, fresh_scroll_id as i32, &mut out);
        out.clear();
        rt.on_enchant_item_with_config(&mut state, 1, sword_id as i32, &cfg, &mut out);
        let frames = unframe_opcodes(&out);
        let res = frames.iter().find(|(_, op, _)| *op == 0x81).unwrap();
        assert_eq!(i32::from_le_bytes(res.2[1..5].try_into().unwrap()), 1);
        let ch = store.lock().unwrap().character_by_id(char_id).unwrap();
        assert!(ch.items.iter().all(|i| i.id != sword_id));
        let crystals = ch.items.iter().find(|i| i.self_id == 1458).unwrap();
        assert!(crystals.amount > 0);
        assert_eq!(
            state.sessions[&1]
                .actor
                .as_ref()
                .unwrap()
                .paperdoll[7]
                .id,
            0
        );
    }

    const GOLDEN_ENCHANT_JSON: &str =
        include_str!("../../tests/fixtures/enchant_golden.json");

    fn enchant_golden_entry(label: &str) -> (usize, String) {
        let root = crate::json::parse_json(GOLDEN_ENCHANT_JSON).expect("parse enchant golden");
        let arr = root.as_array().expect("enchant golden array");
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

    fn assert_matches_enchant_golden(label: &str, name: &str, raw: &[u8]) {
        let (exp_len, exp_hex) = enchant_golden_entry(label);
        assert_eq!(raw.len(), exp_len, "{label}: byte length mismatch");
        assert_eq!(
            super::super::tests::canonicalize_packet_hex(name, raw),
            exp_hex,
            "{label}: canonicalHex mismatch"
        );
    }

    #[test]
    fn enchant_packets_match_golden_byte_for_byte() {
        let choose = encode_choose_inventory_item(955);
        assert_matches_enchant_golden("enchant.ChooseInventoryItem", "ChooseInventoryItem", &choose);

        let success = encode_enchant_result(0);
        assert_matches_enchant_golden("enchant.EnchantResult.success", "EnchantResult", &success);

        // Negative controls: different scroll selfId or result code must NOT match golden.
        let (_, exp_choose_hex) = enchant_golden_entry("enchant.ChooseInventoryItem");
        assert_ne!(
            super::super::tests::canonicalize_packet_hex(
                "ChooseInventoryItem",
                &encode_choose_inventory_item(956),
            ),
            exp_choose_hex
        );
        let (_, exp_res_hex) = enchant_golden_entry("enchant.EnchantResult.success");
        assert_ne!(
            super::super::tests::canonicalize_packet_hex("EnchantResult", &encode_enchant_result(2)),
            exp_res_hex
        );
    }

    #[test]
    fn live_enchant_flow_matches_golden_over_tcp() {
        use super::super::tests::{
            send_auth_login, send_char_selected, send_create_char, send_enter_world, send_logout,
            send_protocol_version, RawClient, TempDirGuard,
        };
        use l2_c4_protocol::wire::{PacketReader, PacketWriter};

        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data =
            Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir"));
        let temp = TempDirGuard::new("enchant_tcp");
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

        // Create base human fighter (`headless_1`).
        let mut c1 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c1, 656);
        assert_eq!(c1.recv_packet()[0], 0x00);
        send_auth_login(&mut c1, "headless_1", 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_create_char(&mut c1, "WireEnch1", 0, 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x19);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_logout(&mut c1);
        assert_eq!(c1.recv_until_opcode(0x7e)[0], 0x7e);

        // Seed Sword of Revolution (129) + Scroll: Enchant Weapon Grade D (955 x 2).
        let human_id = {
            let mut st = store.lock().unwrap();
            let h = st.character_by_name("WireEnch1").unwrap();
            st.add_item(
                h.id,
                AddItemSpec {
                    self_id: 129,
                    name: "Sword of Revolution".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 7,
                    stackable: false,
                },
            )
            .unwrap();
            st.add_item(
                h.id,
                AddItemSpec {
                    self_id: 955,
                    name: "Scroll: Enchant Weapon (Grade D)".to_string(),
                    amount: 2,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            h.id
        };

        let parse_items = |pkt: &[u8]| -> Vec<(i32, i32, i32, i16)> {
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
                let enchant = ir.read_h().unwrap();
                let _unk2 = ir.read_h().unwrap();
                out.push((obj_id, self_id, amount, enchant));
            }
            out
        };

        let mut c1 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c1, 656);
        assert_eq!(c1.recv_packet()[0], 0x00);
        send_auth_login(&mut c1, "headless_1", 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_char_selected(&mut c1, 0);
        assert_eq!(c1.recv_packet()[0], 0x15);
        send_enter_world(&mut c1);
        assert_eq!(c1.recv_packet()[0], 0x04);
        let il_pkt = c1.recv_packet();
        assert_eq!(il_pkt[0], 0x1b);
        let items0 = parse_items(&il_pkt);
        let sword = items0
            .iter()
            .find(|it| it.1 == 129 && it.3 == 0)
            .copied()
            .expect("Sword of Revolution");
        let scroll = items0
            .iter()
            .find(|it| it.1 == 955 && it.2 >= 2)
            .copied()
            .expect("D-grade weapon scroll");
        let ng_item = items0
            .iter()
            .find(|it| it.1 != 129 && it.1 != 955 && it.1 != 57 && it.1 != 1060)
            .copied()
            .expect("NG starter item");

        let send_use_item = |client: &mut RawClient, obj_id: i32| {
            let mut w = PacketWriter::new(0x14);
            w.write_d(obj_id).write_d(0);
            client.send_packet(w.finish(false));
        };
        let send_enchant_item = |client: &mut RawClient, obj_id: i32| {
            let mut w = PacketWriter::new(0x58);
            w.write_d(obj_id);
            client.send_packet(w.finish(false));
        };

        // Negative grade mismatch: NG starter item with D-grade scroll -> EnchantResult(2), scroll NOT consumed.
        send_use_item(&mut c1, scroll.0);
        let choose_bad = c1.recv_until_opcode(0x6f);
        assert_matches_enchant_golden("enchant.ChooseInventoryItem", "ChooseInventoryItem", &choose_bad);
        send_enchant_item(&mut c1, ng_item.0);
        let bad_res = c1.recv_until_opcode(0x81);
        assert_eq!(PacketReader::new(&bad_res).read_d().unwrap(), 2);

        c1.send_packet(PacketWriter::new(0x0f).finish(false));
        let il_after_bad = parse_items(&c1.recv_until_opcode(0x1b));
        assert_eq!(
            il_after_bad
                .iter()
                .filter(|it| it.1 == 955)
                .map(|it| it.2)
                .sum::<i32>(),
            scroll.2
        );

        // Positive safe +0 -> +1 enchant: matches golden ChooseInventoryItem + EnchantResult(0).
        send_use_item(&mut c1, scroll.0);
        let choose_ok = c1.recv_until_opcode(0x6f);
        assert_matches_enchant_golden("enchant.ChooseInventoryItem", "ChooseInventoryItem", &choose_ok);
        send_enchant_item(&mut c1, sword.0);
        let res_ok = c1.recv_until_opcode(0x81);
        assert_matches_enchant_golden("enchant.EnchantResult.success", "EnchantResult", &res_ok);

        c1.send_packet(PacketWriter::new(0x0f).finish(false));
        let il_after_ok = parse_items(&c1.recv_until_opcode(0x1b));
        let enchanted = il_after_ok
            .iter()
            .find(|it| it.0 == sword.0)
            .copied()
            .expect("enchanted sword");
        assert_eq!(enchanted.3, 1);
        assert_eq!(
            il_after_ok
                .iter()
                .filter(|it| it.1 == 955)
                .map(|it| it.2)
                .sum::<i32>(),
            scroll.2 - 1
        );

        let db_char = store.lock().unwrap().character_by_id(human_id).unwrap();
        assert_eq!(
            db_char
                .items
                .iter()
                .find(|i| i.id == i64::from(sword.0))
                .unwrap()
                .enchant,
            1
        );

        send_logout(&mut c1);
        let _ = c1.recv_until_opcode(0x7e);
        server.close();
    }

    #[test]
    fn enchant_blocked_during_active_trade_and_private_store() {
        let dir = LocalTempDir::new("enchant_state_guards");
        let db = dir.path.join("world.sqlite");
        let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).unwrap());
        let (mut st, _) = WorldStore::open(&db).unwrap();
        st.set_world_data(Arc::clone(&world_data));
        st.ensure_account("headless_eg", "").unwrap();
        let spawn = world_data.default_spawn_for_class(0);
        let ch = st
            .create_character(NewCharacterSpec {
                username: "headless_eg".to_string(),
                name: "EnchantGuard".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 1,
                hp: 100.0,
                max_hp: 100.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 50.0,
                max_cp: 50.0,
                loc_x: spawn.loc_x,
                loc_y: spawn.loc_y,
                loc_z: spawn.loc_z,
                starter_items: vec![
                    NewItemSpec {
                        self_id: 955,
                        name: "Scroll: Enchant Weapon (D)".to_string(),
                        amount: 2,
                        equipped: false,
                        slot: 0,
                        class1: 4,
                        class2: 5,
                    },
                    NewItemSpec {
                        self_id: 129,
                        name: "Sword of Revolution".to_string(),
                        amount: 1,
                        equipped: false,
                        slot: 7,
                        class1: 0,
                        class2: 0,
                    },
                ],
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let char_id = ch.id;
        let scroll_id = ch.items.iter().find(|i| i.self_id == 955).unwrap().id;
        let sword_id = ch.items.iter().find(|i| i.self_id == 129).unwrap().id;
        let store = Arc::new(Mutex::new(st));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let make_state = || WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(start_ms),
            ground_items: super::ground_items::GroundItemWorld::new(),
            geodata: super::geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock: wall_clock.clone(),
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
        let rt = GameRuntime {
            opts: GameServerOptions::default(),
            world_data: Arc::clone(&world_data),
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(make_state()),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        let mut state = make_state();
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        let (_, view) = build_user_info_and_view_with_stats(&ch, &world_data, 0, true);
        session.actor = Some(view);
        session.active_trade = Some(super::trade::ActiveTrade {
            partner_char_id: char_id + 1,
            items: Vec::new(),
            confirmed: false,
        });
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: char_id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 100.0,
            max_hp: 100.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 50.0,
            max_cp: 50.0,
            hp_regen: 2.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: spawn.loc_x as f32,
            y: spawn.loc_y as f32,
            z: spawn.loc_z as f32,
            move_speed: 115.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.sessions.insert(1, session);
        state.char_to_conn.insert(char_id, 1);

        // Negative control 1: active trade blocks scroll activation.
        let mut out = Vec::new();
        rt.on_use_enchant_scroll(&mut state, 1, scroll_id, 955, &mut out);
        assert!(state.sessions[&1].active_enchant_item.is_none());

        // Negative control 2: private store blocks scroll activation.
        state.sessions.get_mut(&1).unwrap().active_trade = None;
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().private_store_type = 1;
        out.clear();
        rt.on_use_enchant_scroll(&mut state, 1, scroll_id, 955, &mut out);
        assert!(state.sessions[&1].active_enchant_item.is_none());

        // Negative control 3: active trade blocks on_enchant_item even if scroll was already active.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().private_store_type = 0;
        state.sessions.get_mut(&1).unwrap().active_enchant_item = Some(ActiveEnchantItem {
            item_id: scroll_id,
            self_id: 955,
        });
        state.sessions.get_mut(&1).unwrap().active_trade = Some(super::trade::ActiveTrade {
            partner_char_id: char_id + 1,
            items: Vec::new(),
            confirmed: false,
        });
        out.clear();
        rt.on_enchant_item(&mut state, 1, sword_id as i32, &mut out);
        assert!(state.sessions[&1].active_enchant_item.is_none());
        assert_eq!(
            store
                .lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.id == sword_id)
                .unwrap()
                .enchant,
            0
        );

        // Negative control 4: session.private_store alone blocks scroll activation.
        state.sessions.get_mut(&1).unwrap().active_trade = None;
        state.sessions.get_mut(&1).unwrap().private_store =
            Some(super::private_store::PlayerPrivateStore {
                store_type: 1,
                package_sale: false,
                title: String::new(),
                items: Vec::new(),
                buy_items: Vec::new(),
                revision: 0,
            });
        out.clear();
        rt.on_use_enchant_scroll(&mut state, 1, scroll_id, 955, &mut out);
        assert!(state.sessions[&1].active_enchant_item.is_none());

        // Positive control: idle actor can activate and complete safe enchant.
        state.sessions.get_mut(&1).unwrap().private_store = None;
        out.clear();
        rt.on_use_enchant_scroll(&mut state, 1, scroll_id, 955, &mut out);
        assert!(state.sessions[&1].active_enchant_item.is_some());
        rt.on_enchant_item(&mut state, 1, sword_id as i32, &mut out);
        assert_eq!(
            store
                .lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.id == sword_id)
                .unwrap()
                .enchant,
            1
        );

        // Runtime config enforcement: max_weapon = 1 on state.sim.config.enchant blocks +1 -> +2.
        state.sim.config.enchant.max_weapon = 1;
        out.clear();
        rt.on_use_enchant_scroll(&mut state, 1, scroll_id, 955, &mut out);
        assert!(
            state.sessions[&1].active_enchant_item.is_some(),
            "scroll activates before target max check"
        );
        rt.on_enchant_item(&mut state, 1, sword_id as i32, &mut out);
        assert_eq!(
            store
                .lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .find(|i| i.id == sword_id)
                .unwrap()
                .enchant,
            1,
            "on_enchant_item must honor state.sim.config.enchant.max_weapon"
        );
    }

    #[test]
    fn validate_enchant_plan_treats_unequipped_full_body_armor_as_safe_plus_four() {
        let (_dir, runtime) = super::super::teleport::tests::setup_runtime();
        let (char_id, armor_id, scroll_id) = {
            let mut st = runtime.store.lock().unwrap();
            let _ = st.ensure_account("headless_safe4", "");
            let ch = st
                .create_character(crate::persistence::NewCharacterSpec {
                    username: "headless_safe4".to_string(),
                    name: "HeadlessSafe4".to_string(),
                    race: 0,
                    class_id: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 1,
                    loc_x: 0,
                    loc_y: 0,
                    loc_z: 0,
                    hp: 100.0,
                    max_hp: 100.0,
                    mp: 100.0,
                    max_mp: 100.0,
                    cp: 50.0,
                    max_cp: 50.0,
                    starter_items: Vec::new(),
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .unwrap();
            let a = st
                .add_item(
                    ch.id,
                    crate::persistence::AddItemSpec {
                        self_id: 396, // Salamander Skin Mail (D, full-body slot=15)
                        name: "Salamander Skin Mail".to_string(),
                        amount: 1,
                        enchant: 3,
                        slot: 0, // unequipped in DB
                        stackable: false,
                    },
                )
                .unwrap()
                .into_iter()
                .find(|it| it.self_id == 396)
                .unwrap()
                .id;
            let s = st
                .add_item(
                    ch.id,
                    crate::persistence::AddItemSpec {
                        self_id: 956, // Scroll: Enchant Armor (D)
                        name: "Scroll: Enchant Armor (Grade D)".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap()
                .into_iter()
                .find(|it| it.self_id == 956)
                .unwrap()
                .id;
            (ch.id, a, s)
        };
        let ch = runtime.store.lock().unwrap().character_by_id(char_id).unwrap();
        let mut cfg = EnchantConfig::default();
        cfg.armor_chance = 0.0;
        let plan = validate_enchant_plan(
            &runtime.world_data,
            &cfg,
            &ch.items,
            ActiveEnchantItem {
                item_id: scroll_id,
                self_id: 956,
            },
            armor_id,
        )
        .expect("full-body armor +3 -> +4 plan");
        assert!(plan.is_safe, "unequipped full-body armor (slot 0, canonical 15) must stay safe at +3 -> +4");
        assert_eq!(plan.chance, 100.0, "safe enchant chance must be 100% even when armor_chance=0");
    }

    #[test]
    fn enchant_break_suppresses_earned_message_when_crystal_yield_is_zero() {
        let mut sessions = HashMap::new();
        sessions.insert(1, ConnSession::new([0u8; 8]));

        let mut zero_out = Vec::new();
        send_enchant_break_packets(&mut sessions, 1, 129, 3, 1458, 0, &mut zero_out);
        let zero_frames = unframe_opcodes(&zero_out);
        assert_eq!(zero_frames.len(), 2);
        assert_eq!(zero_frames[0].1, 0x64);
        assert_eq!(
            i32::from_le_bytes(zero_frames[0].2[1..5].try_into().unwrap()),
            CONSOLE_ENCHANT_BREAK_PLUS
        );
        assert_eq!(zero_frames[1].1, 0x81);
        assert_eq!(
            i32::from_le_bytes(zero_frames[1].2[1..5].try_into().unwrap()),
            ENCHANT_RESULT_BREAK
        );

        let mut pos_out = Vec::new();
        send_enchant_break_packets(&mut sessions, 1, 129, 3, 1458, 50, &mut pos_out);
        let pos_frames = unframe_opcodes(&pos_out);
        assert_eq!(pos_frames.len(), 3);
        assert_eq!(pos_frames[1].1, 0x64);
        assert_eq!(
            i32::from_le_bytes(pos_frames[1].2[1..5].try_into().unwrap()),
            CONSOLE_EARNED_AMOUNT_OF
        );
        assert_eq!(pos_frames[2].1, 0x81);
    }
}
