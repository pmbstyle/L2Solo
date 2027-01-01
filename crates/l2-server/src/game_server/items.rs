//! Inventory gear equip/unequip handlers (`UseItem` for wearables, `UnequipItem`)
//! and actor combat-stat / load recomputation.

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_console_text, encode_skill_started, encode_speak, ConsoleParam,
};
use l2_hot_combat_core::shots::ShotKind;
use l2_items_core::enchant_rules::resolve_enchant_scroll;
use l2_items_core::paperdoll::{
    is_castle_regalia, is_pet_gear, is_wearable_kind, plan_equip_with_last_slot,
    unequip_mask_to_slot, EquippedSlotItem, SLOT_EAR_L, SLOT_EAR_R, SLOT_FINGER_L, SLOT_FINGER_R,
};
use l2_skills_core::skill_rules::resolve_rule;

use crate::persistence::{CharacterRecord, EquipStateChange, ItemRecord};

use super::*;

const CONSOLE_EQUIPPED: i32 = 49;
const CONSOLE_UNEQUIPPED: i32 = 417;
const CONSOLE_OBTAINED_ADENA: i32 = 28;
const CONSOLE_OBTAINED_AMOUNT: i32 = 29;
const CONSOLE_OBTAINED_SINGLE: i32 = 30;
const CONSOLE_INVENTORY_FULL: i32 = 129;
const CONSOLE_LOAD_LIMIT_EXCEEDED: i32 = 422;
const CONSOLE_PARAM_NUMBER: i32 = 1;
const CONSOLE_PARAM_ITEM: i32 = 3;
const CHAT_SYSTEM: i32 = 10;
const EXPAND_INVENTORY_SKILL_ID: i32 = 1372;

#[inline]
fn console_item(self_id: u32) -> [ConsoleParam<'static>; 1] {
    [ConsoleParam::Int {
        kind: CONSOLE_PARAM_ITEM,
        value: self_id as i32,
    }]
}

pub const LORDS_CROWN_ITEM_ID: u32 = 6841;

/// Maps a C4 castle circlet item ID (`6834..=6840`) to its castle ID (`1..=7`),
/// matching `data/World/c4_castle_services.json` and `data/Items/Others/c4_castle_services.json`.
pub const fn castle_circlet_castle_id(self_id: u32) -> Option<u32> {
    match self_id {
        6838 => Some(1), // Circlet of Gludio
        6835 => Some(2), // Circlet of Dion
        6839 => Some(3), // Circlet of Giran
        6837 => Some(4), // Circlet of Oren
        6840 => Some(5), // Circlet of Aden
        6834 => Some(6), // Circlet of Innadril
        6836 => Some(7), // Circlet of Goddard
        _ => None,
    }
}

/// Real production castle-regalia equip eligibility rule used by `on_use_item`.
/// - Non-regalia items (outside `6834..=6841`) return `true`.
/// - Castle circlets (`6834..=6840`) require membership in the clan owning that castle.
/// - The Lord's Crown (`6841`) requires being the clan leader of a clan owning a castle.
pub fn castle_regalia_equip_allowed(
    self_id: u32,
    owned_castle_id: Option<u32>,
    is_clan_leader: bool,
) -> bool {
    if !is_castle_regalia(self_id) {
        return true;
    }
    let Some(castle_id) = owned_castle_id.filter(|&id| id > 0) else {
        return false;
    };
    if self_id == LORDS_CROWN_ITEM_ID {
        return is_clan_leader;
    }
    castle_circlet_castle_id(self_id) == Some(castle_id)
}

/// Checks whether `char_id` in `clan_id` may equip `self_id` under live castle
/// ownership and SQLite clan leadership state.
pub(super) fn can_equip_castle_regalia(
    state: &WorldState,
    store: &WorldStore,
    char_id: i64,
    clan_id: i64,
    self_id: u32,
) -> bool {
    if !is_castle_regalia(self_id) {
        return true;
    }
    if clan_id <= 0 {
        return false;
    }
    let Some(clan) = store.clan_by_id(clan_id) else {
        return false;
    };
    let owned_castle_id = match castle_circlet_castle_id(self_id) {
        Some(target_castle_id) => super::siege::is_castle_owner(state, target_castle_id, clan_id)
            .then_some(target_castle_id),
        None => u32::try_from(super::siege::castle_owner_id_for_clan(state, clan_id))
            .ok()
            .filter(|&id| id > 0),
    };
    castle_regalia_equip_allowed(self_id, owned_castle_id, clan.leader_id == char_id)
}

/// Unequips any equipped castle regalia (`6834..=6841`) that `char_id` is no
/// longer eligible to wear under live castle ownership and SQLite clan
/// leadership. When `char_id` is online in-world, emits `CONSOLE_UNEQUIPPED`
/// and refreshes `UserInfo (0x04)`, `CharInfo (0x03)`, and `ItemsList (0x1b)`.
/// Callers in `ConnPhase::Lobby` (e.g. `enter_world`) receive the stripped item
/// IDs with SQLite already updated and no premature in-world packets.
pub(super) fn revalidate_actor_castle_regalia(
    state: &mut WorldState,
    store: &Arc<Mutex<WorldStore>>,
    world_data: &LoadedWorldData,
    conn_id_opt: Option<u64>,
    char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) -> Vec<u32> {
    let removed_self_ids = {
        let Ok(mut st) = store.lock() else {
            eprintln!(
                "l2-server: store lock poisoned while revalidating castle regalia for char {char_id}"
            );
            return Vec::new();
        };
        let Some(ch) = st.character_by_id(char_id) else {
            return Vec::new();
        };
        let mut changes = Vec::new();
        let mut removed = Vec::new();
        for it in &ch.items {
            if !it.equipped || it.amount <= 0 || !is_castle_regalia(it.self_id) {
                continue;
            }
            if !can_equip_castle_regalia(state, &st, char_id, ch.clan_id, it.self_id) {
                changes.push(EquipStateChange {
                    item_id: it.id,
                    equipped: false,
                    slot: 0,
                });
                removed.push(it.self_id);
            }
        }
        if changes.is_empty() {
            return Vec::new();
        }
        if let Err(err) = st.apply_equip_changes(char_id, &changes) {
            eprintln!(
                "l2-server: failed to strip ineligible castle regalia for char {char_id}: {err}"
            );
            return Vec::new();
        }
        removed
    };

    let target_conn = conn_id_opt.or_else(|| state.char_to_conn.get(&char_id).copied());
    if let Some(conn_id) = target_conn {
        let in_world = state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.phase == ConnPhase::InWorld && s.actor.is_some());
        if in_world {
            for self_id in &removed_self_ids {
                let msg = encode_console_text(CONSOLE_UNEQUIPPED, &console_item(*self_id));
                queue_send(&mut state.sessions, conn_id, &msg, outbound);
            }
            refresh_actor_equipment_and_stats(
                world_data,
                store,
                state,
                conn_id,
                true,
                true,
                true,
                outbound,
            );
        }
    }
    removed_self_ids
}

/// Unequips castle regalia no longer owned by `clan_id` (the circlet for
/// `castle_id`, plus The Lord's Crown when `clan_id` owns no other castle)
/// across all offline and online clan members, notifying online members and
/// refreshing `UserInfo (0x04)`, `CharInfo (0x03)`, and `ItemsList (0x1b)`.
/// Returns the count of updated characters.
pub(super) fn unequip_castle_regalia_for_castle_loss(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    castle_id: u32,
    clan_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) -> usize {
    if clan_id <= 0 {
        return 0;
    }
    let member_ids: Vec<i64> = {
        let Ok(st) = store.lock() else {
            eprintln!(
                "l2-server: store lock poisoned while unequipping castle {castle_id} regalia for clan {clan_id}"
            );
            return 0;
        };
        st.fetch_clan_members(clan_id)
            .into_iter()
            .map(|m| m.id)
            .collect()
    };
    let mut updated_count = 0usize;
    for member_id in member_ids {
        if !revalidate_actor_castle_regalia(state, store, world_data, None, member_id, outbound)
            .is_empty()
        {
            updated_count += 1;
        }
    }
    updated_count
}

/// Exercises the real `GameRuntime::on_use_item` castle-regalia gating path
/// against an isolated temp `WorldStore` and `WorldState` (used by C4
/// conformance for `siege.castle_services_and_recovery`).
pub fn probe_castle_regalia_use_item(
    world_data: Arc<LoadedWorldData>,
    item_ids: &[u32],
    owner_member: bool,
    lord: bool,
) -> Result<bool, String> {
    if item_ids.is_empty() {
        return Err("probe_castle_regalia_use_item requires at least one item id".to_string());
    }
    let (_dir, rt) = new_isolated_probe_runtime(Arc::clone(&world_data), "regalia-probe")?;
    let mut state = rt
        .state
        .lock()
        .map_err(|_| "runtime state lock poisoned".to_string())?;
    let mk_char = |st: &mut WorldStore, user: &str, name: &str| -> Result<i64, String> {
        st.ensure_account(user, "test")
            .map_err(|e| format!("ensure_account({user}) failed: {e}"))?;
        let spawn = rt.world_data.default_spawn_for_class(0);
        st.create_character(NewCharacterSpec {
            username: user.to_string(),
            name: name.to_string(),
            class_id: 0,
            race: 0,
            sex: 0,
            face: 0,
            hair: 0,
            hair_color: 0,
            level: 40,
            hp: 500.0,
            max_hp: 500.0,
            mp: 400.0,
            max_mp: 400.0,
            cp: 50.0,
            max_cp: 50.0,
            loc_x: spawn.loc_x,
            loc_y: spawn.loc_y,
            loc_z: spawn.loc_z,
            starter_items: Vec::new(),
            starter_skills: Vec::new(),
            starter_shortcuts: Vec::new(),
        })
        .map(|c| c.id)
        .map_err(|e| format!("create_character({name}) failed: {e:?}"))
    };
    let (leader_id, member_id, outsider_id, owner_clan_id) = {
        let mut st = rt
            .store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?;
        let leader = mk_char(&mut st, "headless_1", "RegLead")?;
        let member = mk_char(&mut st, "headless_2", "RegMember")?;
        let outsider = mk_char(&mut st, "headless_3", "RegOutsider")?;
        let owner_clan = st
            .create_clan("RegOwners", leader)
            .map_err(|e| format!("create_clan failed: {e}"))?;
        if !st
            .add_clan_member(member, owner_clan.id, 0)
            .map_err(|e| format!("add_clan_member failed: {e}"))?
        {
            return Err("add_clan_member returned false".to_string());
        }
        let _other_clan = st
            .create_clan("RegOthers", outsider)
            .map_err(|e| format!("create_clan(other) failed: {e}"))?;
        (leader, member, outsider, owner_clan.id)
    };
    let (actor_conn, actor_char_id) = match (owner_member, lord) {
        (true, true) => (1u64, leader_id),
        (true, false) => (2u64, member_id),
        (false, _) => (3u64, outsider_id),
    };
    attach_probe_player(&rt, &mut state, actor_conn, actor_char_id)?;

    let make_castle = |id: u32, owner: Option<i64>| super::siege::CastleState {
        id,
        name: format!("Castle{id}"),
        starts_at: 0,
        ends_at: 0,
        active: false,
        owner_clan_id: owner,
        attacker_clan_id: None,
        tax_percent: 0,
        treasury: 0,
        registrations: Vec::new(),
        score: 0.0,
        herald_x: 0,
        herald_y: 0,
        herald_z: 0,
        interval_ms: 86_400_000,
        lead_ms: 3_600_000,
        duration_ms: 7_200_000,
        route: None,
        route_requested: false,
    };

    let saw_action_failed = |cmds: &[OutboundCmd]| -> bool {
        cmds.iter().any(|cmd| match cmd {
            OutboundCmd::Send(cid, frame) if *cid == actor_conn => {
                unframe_body(frame).is_ok_and(|b| b.first() == Some(&0x25))
            }
            _ => false,
        })
    };

    let mut verdict: Option<bool> = None;
    for &self_id in item_ids {
        let target_castle_id = castle_circlet_castle_id(self_id).unwrap_or(1);
        state.sim.sieges = vec![make_castle(target_castle_id, Some(owner_clan_id))];
        let (obj_id, name, slot) = {
            let mut st = rt
                .store
                .lock()
                .map_err(|_| "store lock poisoned".to_string())?;
            let meta = rt.world_data.static_world.get_item_meta(self_id);
            let wire = rt.world_data.item_wire.get(&self_id);
            let name = meta
                .map(|m| m.name.clone())
                .unwrap_or_else(|| format!("Regalia{self_id}"));
            let slot = wire.map(|w| w.slot as i32).unwrap_or(0);
            let added = st
                .add_item(
                    actor_char_id,
                    crate::persistence::AddItemSpec {
                        self_id,
                        name: name.clone(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .map_err(|e| format!("add_item({self_id}) failed: {e}"))?;
            let obj_id = added
                .first()
                .map(|it| it.id)
                .ok_or_else(|| format!("add_item({self_id}) returned no row"))?;
            (obj_id, name, slot)
        };
        let mut out = Vec::new();
        rt.on_use_item(&mut state, actor_conn, obj_id as i32, &mut out);
        let equipped = rt
            .store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .character_by_id(actor_char_id)
            .and_then(|c| c.items.into_iter().find(|it| it.id == obj_id))
            .map(|it| it.equipped)
            .ok_or_else(|| format!("item {self_id} ({name}) missing after on_use_item"))?;
        if !equipped {
            if !saw_action_failed(&out) {
                return Err(format!(
                    "on_use_item denied {self_id} without ActionFailed (0x25)"
                ));
            }
        } else {
            // Unequip via real handler before checking wrong-castle or next item.
            out.clear();
            rt.on_use_item(&mut state, actor_conn, obj_id as i32, &mut out);
            let still_equipped = rt
                .store
                .lock()
                .map_err(|_| "store lock poisoned".to_string())?
                .character_by_id(actor_char_id)
                .and_then(|c| c.items.into_iter().find(|it| it.id == obj_id))
                .is_some_and(|it| it.equipped);
            if still_equipped {
                return Err(format!(
                    "on_use_item failed to unequip {self_id} (slot={slot})"
                ));
            }
        }
        if owner_member && castle_circlet_castle_id(self_id).is_some() {
            let wrong_cid = if target_castle_id == 7 {
                1
            } else {
                target_castle_id + 1
            };
            state.sim.sieges = vec![make_castle(wrong_cid, Some(owner_clan_id))];
            out.clear();
            rt.on_use_item(&mut state, actor_conn, obj_id as i32, &mut out);
            let wrong_equipped = rt
                .store
                .lock()
                .map_err(|_| "store lock poisoned".to_string())?
                .character_by_id(actor_char_id)
                .and_then(|c| c.items.into_iter().find(|it| it.id == obj_id))
                .is_some_and(|it| it.equipped);
            if wrong_equipped {
                return Err(format!(
                    "on_use_item allowed circlet {self_id} when owning wrong castle {wrong_cid}"
                ));
            }
            if !saw_action_failed(&out) {
                return Err(format!(
                    "on_use_item denied wrong-castle circlet {self_id} (castle {wrong_cid}) without ActionFailed (0x25)"
                ));
            }
        }
        match verdict {
            None => verdict = Some(equipped),
            Some(prev) if prev == equipped => {}
            Some(prev) => {
                return Err(format!(
                    "on_use_item disagreed on {self_id}: got={equipped} prev={prev}"
                ));
            }
        }
    }
    Ok(verdict.unwrap_or(false))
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
        pvp_flag,
        effects,
        moving,
        prev_weight_penalty,
        prev_armor_set_ids,
    ) = {
        let session = state.sessions.get(&conn_id)?;
        let actor = session.actor.as_ref()?;
        let expand_inv = crate::warehouse_limits::effective_expand_inventory_level(
            session
                .known_skills
                .get(&EXPAND_INVENTORY_SKILL_ID)
                .map_or(0, |&(lv, _)| lv),
            session
                .known_skills
                .get(&crate::warehouse_limits::EXTRA_INVENTORY_SKILL_ID)
                .map_or(0, |&(lv, _)| lv),
        );
        let mut mods = super::effects::compute_modifiers(&session.effects, now_ms);
        super::movement::apply_env_zone_mods(
            &mut mods,
            session.env_swamp_move_mul,
            session.env_mother_tree.map(|(_, hp, mp, _)| (hp, mp)),
        );
        let mask = super::effects::compute_abnormal_mask(&session.effects, now_ms);
        let pvp_flag = super::pvp::session_pvp_flag_wire(session, now_ms);
        let moving = state
            .hot_world
            .get_entity(actor.char_id as u32)
            .is_some_and(|snap| (snap.flags & FLAG_MOVING) != 0);
        let effects = session.effects.clone();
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
            pvp_flag,
            effects,
            moving,
            actor.weight_penalty,
            {
                let mut equipped_ids = Vec::new();
                for slot in &actor.paperdoll {
                    if slot.self_id != 0 && !equipped_ids.contains(&slot.self_id) {
                        equipped_ids.push(slot.self_id);
                    }
                }
                super::skills_list::active_armor_set_skill_ids(&equipped_ids)
            },
        )
    };

    let (mut ch, armor_set_skills_pkt) = {
        let Ok(st) = store.lock() else {
            return None;
        };
        let ch = st.character_by_id(char_id)?;
        let after_armor_set_ids = super::skills_list::armor_set_skill_ids_for_items(&ch.items);
        let pkt = if after_armor_set_ids != prev_armor_set_ids {
            let learned = st.skills_for_character(char_id);
            Some(super::skills_list::build_skills_list_packet(
                &learned,
                &after_armor_set_ids,
            ))
        } else {
            None
        };
        (ch, pkt)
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
    let siege_relation = state
        .hot_world
        .get_entity(char_id as u32)
        .map(|snap| {
            super::siege::relation_bits(
                state,
                ch.clan_id,
                f64::from(snap.x),
                f64::from(snap.y),
                f64::from(snap.z),
                None,
            )
        })
        .unwrap_or(0);
    let (is_noble, is_hero) = super::olympiad::actor_noble_hero_flags(state, ch.id);
    let cubics = super::summon::active_cubic_ids(state, conn_id);
    let stat_ctx = PlayerStatContext {
        expand_inventory_level: expand_inv_level,
        use_computed_stats: true,
        private_store_type: prev_store_type,
        seated: prev_seated,
        walking,
        moving,
        mods: &mods,
        abnormal_mask,
        effects: &effects,
        now_ms,
        pvp_flag,
        siege_relation,
        is_noble,
        is_hero,
        is_night: state.npc_world.last_is_night,
        mount_npc_id: state.sessions.get(&conn_id).map_or(0, |s| s.mount_npc_id),
        cubics: &cubics,
    };
    let is_pending_appear = state
        .sessions
        .get(&conn_id)
        .is_some_and(|s| s.pending_appear.is_some());
    let (user_info_pkt, view, max_hp, max_mp, max_cp) =
        build_user_info_and_view_with_context(&ch, world_data, &stat_ctx);
    if !is_pending_appear {
        super::sync_etc_status_flags(world_data, state, conn_id, &ch, view.weight_penalty, outbound);
    }
    // C4 Weight Penalty Lv3+ (skill 4270 magicMute/physicalMute): crossing 80%
    // interrupts an in-flight cast (JS EffectRestrictions.interruptOnApply).
    if super::stat_sources::weight_penalty_blocks_combat(view.weight_penalty) {
        let _ = super::skills::interrupt_player_cast(state, conn_id, outbound);
    }
    // C4 Weight Penalty Lv4 (immobile): a load change that crosses 100% stops
    // an active move immediately and tells the client via StopMove.
    if super::stat_sources::weight_penalty_blocks_move(view.weight_penalty) {
        if let Some(snap) = state.hot_world.get_entity(char_id as u32) {
            if (snap.flags & FLAG_MOVING) != 0 {
                let _ = state.hot_world.stop_movement(char_id as u32);
                let stop_pkt = encode_stop_move(
                    char_id as i32,
                    f64_to_i32(f64::from(snap.x)),
                    f64_to_i32(f64::from(snap.y)),
                    f64_to_i32(f64::from(snap.z)),
                    prev_head,
                );
                broadcast_to_player_and_viewers(state, conn_id, &stop_pkt, outbound);
            }
        }
    } else if let Some(snap) = state.hot_world.get_entity(char_id as u32) {
        // Load/equipment changes alter the active run/walk speed: update the
        // current movement leg's destination speed so the client and hot-world
        // interpolation do not keep the stale speed until arrival.
        if (snap.flags & FLAG_MOVING) != 0 {
            let speed = if walking {
                view.walk_speed
            } else {
                view.run_speed
            };
            let _ = state.hot_world.set_destination(
                char_id as u32,
                snap.dest_x,
                snap.dest_y,
                snap.dest_z,
                speed as f32,
            );
        }
    }
    let items_pkt = if send_items_list {
        Some(build_items_list_sorted_packet(false, &ch.items))
    } else {
        None
    };

    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.actor = Some(view.clone());
    }
    // Keep the hot-world caps in sync with the effective stats (armor sets,
    // passives and item skills can change max HP/MP/CP) while preserving the
    // current vitals clamped to the new maxima, as the effect refresh path does.
    let entity_id = char_id as u32;
    if let Some(snap) = state.hot_world.get_entity(entity_id) {
        let is_alive = (snap.flags & FLAG_ALIVE) != 0;
        let clamped_hp = if is_alive {
            f64::from(snap.hp).min(max_hp)
        } else {
            0.0
        };
        let clamped_mp = f64::from(snap.mp).min(max_mp);
        let clamped_cp = f64::from(snap.cp).min(max_cp);
        let _ = state.hot_world.set_vitals(
            entity_id,
            clamped_hp as f32,
            max_hp as f32,
            clamped_mp as f32,
            max_mp as f32,
            clamped_cp as f32,
            max_cp as f32,
        );
        let (ch_hp_regen, ch_mp_regen) = super::clan_hall::scaled_regen_with_clan_hall(
            world_data,
            store,
            state,
            char_id,
            view.clan_id,
            view.hp_regen_per_s,
            view.mp_regen_per_s,
        );
        super::effects::set_player_regen_gated_at(
            state,
            entity_id,
            now_ms,
            ch_hp_regen,
            ch_mp_regen,
            view.cp_regen_per_s,
        );
    }

    if is_pending_appear {
        if armor_set_skills_pkt.is_some() {
            if let Some(pending) = state
                .sessions
                .get_mut(&conn_id)
                .and_then(|s| s.pending_appear.as_mut())
            {
                pending.needs_skills_list = true;
            }
        }
    } else {
        if let Some(pkt) = armor_set_skills_pkt {
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        }
        if send_user_info || view.weight_penalty != prev_weight_penalty {
            let boat_id = state.sim.vehicles.boat_id_for_char(char_id);
            let mut patched_ui = user_info_pkt;
            if boat_id != 0 {
                super::vehicles::patch_entity_boat_id(&mut patched_ui, boat_id);
            }
            queue_send(&mut state.sessions, conn_id, &patched_ui, outbound);
        }
        if broadcast_char_info {
            if let Some((_, char_info_pkt)) = live_char_info_for_session(state, conn_id) {
                for other_id in neighbors {
                    if let Some(&other_conn) = state.char_to_conn.get(&other_id) {
                        if state
                            .sessions
                            .get(&other_conn)
                            .is_some_and(|s| s.pending_appear.is_some())
                        {
                            continue;
                        }
                        queue_send(&mut state.sessions, other_conn, &char_info_pkt, outbound);
                    }
                }
            }
        }
    }
    if let Some(pkt) = items_pkt {
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }

    // ToggleSkills.syncEquipment runs from the JS equipment/stat refresh: drop
    // toggles whose weapon/shield requirement no longer holds after a swap.
    super::toggle_skills::sync_toggle_equipment(world_data, store, state, conn_id, outbound);

    Some((ch, view))
}

/// A player HP change that may flip an HP-percent conditional stat
/// (Rsk. Evasion/Haste, Final Frenzy, ...). Mirrors JS `CalculateStats.refresh`
/// on vitals updates (`Actor.statusUpdateVitals`).
#[derive(Clone, Copy, Debug)]
pub(super) struct HpRefreshChange {
    pub old_hp: f64,
    pub new_hp: f64,
    /// True on the regen path, which does not otherwise emit a StatusUpdate.
    pub send_status_update: bool,
}

/// Rebuilds `PlayerActorView` when a player HP change crosses one of the
/// actor's HP-percent stat thresholds so `session.actor.combat` stays live.
/// Sends UserInfo only when the stats really changed, plus an optional self
/// StatusUpdate (regen path). Returns true when the view was rebuilt.
pub(super) fn refresh_player_conditional_stats_after_hp_change(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    change: HpRefreshChange,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    refresh_player_conditional_stats_after_hp_change_with_emit(
        world_data,
        store,
        state,
        conn_id,
        change,
        true,
        outbound,
    )
}

pub(super) fn refresh_player_conditional_stats_after_hp_change_with_emit(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    change: HpRefreshChange,
    emit_packets: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let now_ms = state.wall_clock.now_ms();
    let Some((
        char_id,
        thresholds,
        effective_max_hp,
        prev_head,
        prev_store_type,
        prev_seated,
        prev_walking,
        expand_inv_level,
        mods,
        abnormal_mask,
        pvp_flag,
        effects,
        moving,
        mount_npc_id,
    )) = state.sessions.get(&conn_id).and_then(|session| {
        let actor = session.actor.as_ref()?;
        if actor.hp_condition_thresholds.is_empty() {
            return None;
        }
        let snap = state.hot_world.get_entity(actor.char_id as u32)?;
        if (snap.flags & FLAG_ALIVE) == 0 {
            return None;
        }
        let max_hp = f64::from(snap.max_hp);
        if max_hp <= 0.0 {
            return None;
        }
        let expand_inv = crate::warehouse_limits::effective_expand_inventory_level(
            session
                .known_skills
                .get(&EXPAND_INVENTORY_SKILL_ID)
                .map_or(0, |&(lv, _)| lv),
            session
                .known_skills
                .get(&crate::warehouse_limits::EXTRA_INVENTORY_SKILL_ID)
                .map_or(0, |&(lv, _)| lv),
        );
        let mut mods = super::effects::compute_modifiers(&session.effects, now_ms);
        super::movement::apply_env_zone_mods(
            &mut mods,
            session.env_swamp_move_mul,
            session.env_mother_tree.map(|(_, hp, mp, _)| (hp, mp)),
        );
        let mask = super::effects::compute_abnormal_mask(&session.effects, now_ms);
        let pvp_flag = super::pvp::session_pvp_flag_wire(session, now_ms);
        let moving = (snap.flags & FLAG_MOVING) != 0;
        let effects = session.effects.clone();
        Some((
            actor.char_id,
            actor.hp_condition_thresholds.clone(),
            max_hp,
            actor.head,
            actor.private_store_type,
            actor.seated,
            session.walking,
            expand_inv,
            mods,
            mask,
            pvp_flag,
            effects,
            moving,
            session.mount_npc_id,
        ))
    })
    else {
        return false;
    };
    let crossed = thresholds.iter().any(|&threshold| {
        super::stat_sources::hp_condition_holds(change.old_hp, effective_max_hp, threshold)
            != super::stat_sources::hp_condition_holds(
                change.new_hp,
                effective_max_hp,
                threshold,
            )
    });
    if !crossed {
        return false;
    }

    let mut ch = {
        let Ok(st) = store.lock() else {
            return false;
        };
        match st.character_by_id(char_id) {
            Some(ch) => ch,
            None => return false,
        }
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

    let siege_relation = state
        .hot_world
        .get_entity(char_id as u32)
        .map(|snap| {
            super::siege::relation_bits(
                state,
                ch.clan_id,
                f64::from(snap.x),
                f64::from(snap.y),
                f64::from(snap.z),
                None,
            )
        })
        .unwrap_or(0);
    let (is_noble, is_hero) = super::olympiad::actor_noble_hero_flags(state, ch.id);
    let cubics = super::summon::active_cubic_ids(state, conn_id);
    let stat_ctx = PlayerStatContext {
        expand_inventory_level: expand_inv_level,
        use_computed_stats: true,
        private_store_type: prev_store_type,
        seated: prev_seated,
        walking: prev_walking,
        moving,
        mods: &mods,
        abnormal_mask,
        effects: &effects,
        now_ms,
        pvp_flag,
        siege_relation,
        is_noble,
        is_hero,
        is_night: state.npc_world.last_is_night,
        mount_npc_id,
        cubics: &cubics,
    };
    let is_pending_appear = state
        .sessions
        .get(&conn_id)
        .is_some_and(|s| s.pending_appear.is_some());
    let (user_info_pkt, view, max_hp, max_mp, max_cp) =
        build_user_info_and_view_with_context(&ch, world_data, &stat_ctx);
    if emit_packets && !is_pending_appear {
        super::sync_etc_status_flags(world_data, state, conn_id, &ch, view.weight_penalty, outbound);
    }
    let (clamped_hp, clamped_mp, clamped_cp) = state
        .hot_world
        .get_entity(char_id as u32)
        .map(|snap| {
            let alive = (snap.flags & FLAG_ALIVE) != 0;
            (
                if alive {
                    f64::from(snap.hp).min(max_hp)
                } else {
                    0.0
                },
                f64::from(snap.mp).min(max_mp),
                f64::from(snap.cp).min(max_cp),
            )
        })
        .unwrap_or((0.0, 0.0, 0.0));
    let _ = state.hot_world.set_vitals(
        char_id as u32,
        clamped_hp as f32,
        max_hp as f32,
        clamped_mp as f32,
        max_mp as f32,
        clamped_cp as f32,
        max_cp as f32,
    );
    let (ch_hp_regen, ch_mp_regen) = super::clan_hall::scaled_regen_with_clan_hall(
        world_data,
        store,
        state,
        char_id,
        view.clan_id,
        view.hp_regen_per_s,
        view.mp_regen_per_s,
    );
    super::effects::set_player_regen_gated_at(
        state,
        char_id as u32,
        now_ms,
        ch_hp_regen,
        ch_mp_regen,
        view.cp_regen_per_s,
    );
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.actor = Some(view.clone());
    }
    if emit_packets && !is_pending_appear {
        if change.send_status_update {
            let status_pkt = build_self_vitals_and_load_status_update(
                char_id as i32,
                clamped_hp,
                max_hp,
                clamped_mp,
                max_mp,
                clamped_cp,
                max_cp,
                view.cur_load,
                view.max_load,
            );
            queue_send(&mut state.sessions, conn_id, &status_pkt, outbound);
        }
        let boat_id = state.sim.vehicles.boat_id_for_char(char_id);
        let mut patched_ui = user_info_pkt;
        if boat_id != 0 {
            super::vehicles::patch_entity_boat_id(&mut patched_ui, boat_id);
        }
        queue_send(&mut state.sessions, conn_id, &patched_ui, outbound);
    }
    true
}

/// Runs the HP-percent conditional refresh for players whose regen step
/// Runs the HP-percent conditional refresh for players whose regen step
/// changed HP (`tick_step` after `hot_world.step_vitals`). Returns how many
/// actor views were rebuilt.
pub(super) fn refresh_players_after_vitals_step(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    tracked: &[(u64, i64, f32)],
    outbound: &mut Vec<OutboundCmd>,
) -> usize {
    let mut rebuilt = 0;
    for &(conn_id, char_id, old_hp) in tracked {
        let Some(snap) = state.hot_world.get_entity(char_id as u32) else {
            continue;
        };
        if (snap.hp - old_hp).abs() <= f32::EPSILON {
            continue;
        }
        if refresh_player_conditional_stats_after_hp_change(
            world_data,
            store,
            state,
            conn_id,
            HpRefreshChange {
                old_hp: f64::from(old_hp),
                new_hp: f64::from(snap.hp),
                send_status_update: true,
            },
            outbound,
        ) {
            rebuilt += 1;
        }
    }
    rebuilt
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
        let mut extractable_item_use: Option<(i64, u32)> = None;
        let mut shot_item_use: Option<u32> = None;
        let mut beast_shot_item_use: Option<u32> = None;
        let mut pet_control_item_use: Option<(i64, u32)> = None;
        let mut seed_item_use: Option<u32> = None;
        let mut consumable_skill_use: Option<(i64, l2_items_core::item_skills::ItemSkillDef)> = None;
        let mut fishing_item_self_id: Option<u32> = None;
        let mut seven_signs_record = false;
        let (last_ring_slot, last_earring_slot) = state
            .sessions
            .get(&conn_id)
            .map(|s| (s.last_ring_slot, s.last_earring_slot))
            .unwrap_or((None, None));
        let mut equipped_paired_slot: Option<i32> = None;
        let mut unequipped_paired_slot: Option<i32> = None;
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

            if !target.equipped
                && super::olympiad::is_in_active_olympiad_match(state, char_id)
                && l2_siege_core::olympiad::is_olympiad_forbidden_item(target.self_id)
            {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            if target.self_id == 5707 {
                seven_signs_record = true;
                Vec::new()
            } else if self.world_data.recipe_by_item_id(target.self_id).is_some() {
                recipe_item_use = Some((target.id, target.self_id));
                Vec::new()
            } else if self
                .world_data
                .extractable_by_item_id(target.self_id)
                .is_some()
            {
                extractable_item_use = Some((target.id, target.self_id));
                Vec::new()
            } else if resolve_enchant_scroll(target.self_id).is_some() {
                enchant_scroll_use = Some((target.id, target.self_id));
                Vec::new()
            } else if i32::try_from(target.self_id)
                .ok()
                .is_some_and(|id| {
                    l2_items_core::fishing::is_fishing_lure(id)
                        || l2_items_core::fishing::fishing_shot_grade(id).is_some()
                })
            {
                fishing_item_self_id = Some(target.self_id);
                Vec::new()
            } else if i32::try_from(target.self_id)
                .ok()
                .and_then(ShotKind::from_item_id)
                .is_some()
            {
                // C4 Backpack.useItem: shots are loaded from the hotbar or by
                // manual UseItem; the compatibility/loaded/cost checks run in
                // `shots::try_load_shot`.
                shot_item_use = Some(target.self_id);
                Vec::new()
            } else if i32::try_from(target.self_id)
                .ok()
                .and_then(ShotKind::from_beast_item_id)
                .is_some()
            {
                beast_shot_item_use = Some(target.self_id);
                Vec::new()
            } else if let Some(pet_npc_id) = i32::try_from(target.self_id)
                .ok()
                .and_then(l2_items_core::item_skills::resolve)
                .filter(|d| d.handler == Some("SummonItems") && d.summon_type == Some(1))
                .and_then(|d| d.npc_id)
                .and_then(|id| u32::try_from(id).ok())
            {
                pet_control_item_use = Some((target.id, pet_npc_id));
                Vec::new()
            } else if i32::try_from(target.self_id)
                .ok()
                .and_then(l2_siege_core::manor::seed_by_id)
                .is_some()
            {
                seed_item_use = Some(target.self_id);
                Vec::new()
            } else if let Some(item_skill) = i32::try_from(target.self_id)
                .ok()
                .and_then(l2_items_core::item_skills::resolve)
                .filter(|d| {
                    (d.handler.is_none()
                        && matches!(d.teleport, None | Some("skillCoords"))
                        && d.food_for.is_empty())
                        || (d.handler == Some("SummonItems") && d.summon_type == Some(0))
                })
            {
                consumable_skill_use = Some((target.id, item_skill));
                Vec::new()
            } else if !item_is_wearable(&self.world_data, target.self_id)
                || is_pet_gear(target.self_id)
                || (!target.equipped
                    && !can_equip_castle_regalia(
                        state,
                        &st,
                        char_id,
                        ch.clan_id,
                        target.self_id,
                    ))
                || (l2_siege_core::olympiad::is_hero_weapon_id(i64::from(target.self_id))
                    && !super::olympiad::is_active_hero(state, char_id))
                || (super::olympiad::is_hero_circlet(target.self_id)
                    && !super::olympiad::is_active_hero(state, char_id))
                || (super::olympiad::is_noblesse_tiara(target.self_id)
                    && !super::olympiad::is_noblesse(state, char_id))
            {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            } else if target.equipped {
                let prev_slot = target.slot;
                if st
                    .set_item_equip_state(char_id, target.id, false, 0)
                    .is_err()
                {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
                if matches!(prev_slot, SLOT_FINGER_R | SLOT_FINGER_L | SLOT_EAR_R | SLOT_EAR_L) {
                    unequipped_paired_slot = Some(prev_slot);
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
                let last_paired = match canonical_slot {
                    SLOT_FINGER_R | SLOT_FINGER_L => last_ring_slot,
                    SLOT_EAR_R | SLOT_EAR_L => last_earring_slot,
                    _ => None,
                };

                let Some(plan) =
                    plan_equip_with_last_slot(&equipped_items, target.id, canonical_slot, last_paired)
                else {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                };
                if matches!(
                    plan.target_slot,
                    SLOT_FINGER_R | SLOT_FINGER_L | SLOT_EAR_R | SLOT_EAR_L
                ) {
                    equipped_paired_slot = Some(plan.target_slot);
                }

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
            super::seven_signs::send_record_status(&self.store, state, conn_id, outbound);
            return;
        }
        if let Some(fish_self_id) = fishing_item_self_id {
            let changed = super::fishing::try_use_fishing_item(
                &self.world_data,
                &self.store,
                state,
                conn_id,
                char_id,
                fish_self_id,
                outbound,
            );
            if changed {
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
            return;
        }
        if let Some(shot_self_id) = beast_shot_item_use {
            if let Ok(item_id_i32) = i32::try_from(shot_self_id) {
                let outcome = super::shots::try_load_beast_shot(
                    &self.world_data,
                    &self.store,
                    state,
                    conn_id,
                    item_id_i32,
                    outbound,
                );
                if !outcome.is_some_and(|o| o.charged) {
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                }
            }
            return;
        }
        if let Some((control_item_id, pet_npc_id)) = pet_control_item_use {
            let now_ms = state.wall_clock.now_ms();
            let aoi_radius = state.npc_world.aoi_radius;
            super::summon::on_use_pet_control_item(
                &self.world_data,
                &self.store,
                state,
                conn_id,
                char_id,
                control_item_id,
                pet_npc_id,
                now_ms,
                aoi_radius,
                outbound,
            );
            return;
        }
        if let Some((rec_item_id, rec_self_id)) = recipe_item_use {
            self.on_use_recipe_item(state, conn_id, rec_item_id, rec_self_id, outbound);
            return;
        }
        if let Some((ext_item_id, ext_self_id)) = extractable_item_use {
            self.on_use_extractable_item(state, conn_id, ext_item_id, ext_self_id, outbound);
            return;
        }
        if let Some((scroll_id, scroll_self_id)) = enchant_scroll_use {
            self.on_use_enchant_scroll(state, conn_id, scroll_id, scroll_self_id, outbound);
            return;
        }
        if let Some(seed_self_id) = seed_item_use {
            super::manor::on_use_seed_item(
                &self.world_data,
                &self.store,
                state,
                conn_id,
                seed_self_id,
                outbound,
            );
            return;
        }
        if let Some((item_obj_id, item_skill)) = consumable_skill_use {
            self.on_use_consumable_skill_item(
                state,
                conn_id,
                char_id,
                item_obj_id,
                item_skill,
                outbound,
            );
            return;
        }
        if let Some(shot_self_id) = shot_item_use {
            let player_id = state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.actor.as_ref().map(|a| a.char_id as u32))
                .unwrap_or(0);
            if let Some(outcome) = super::shots::try_load_shot(
                &self.world_data,
                &self.store,
                state,
                conn_id,
                i32::try_from(shot_self_id).unwrap_or(0),
                outbound,
            ) {
                if outcome.charged {
                    super::shots::broadcast_shot_charge(
                        state,
                        conn_id,
                        player_id,
                        outcome.skill_id,
                        outbound,
                    );
                }
            }
            // JS Request/UseItem wrapper refreshes UserInfo, peer CharInfo and
            // ItemsList whether or not the shot loaded (already loaded, wrong
            // grade or insufficient stack are silent no-ops, not ActionFailed).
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
            return;
        }

        if let Some(slot) = equipped_paired_slot {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                match slot {
                    SLOT_FINGER_R | SLOT_FINGER_L => s.last_ring_slot = Some(slot),
                    SLOT_EAR_R | SLOT_EAR_L => s.last_earring_slot = Some(slot),
                    _ => {}
                }
            }
        } else if let Some(slot) = unequipped_paired_slot {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                match slot {
                    SLOT_FINGER_R | SLOT_FINGER_L if s.last_ring_slot == Some(slot) => {
                        s.last_ring_slot = None;
                    }
                    SLOT_EAR_R | SLOT_EAR_L if s.last_earring_slot == Some(slot) => {
                        s.last_earring_slot = None;
                    }
                    _ => {}
                }
            }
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

    /// Executes a self-consumable item skill (healing/HoT, mana/ManaHoT, CP potion,
    /// buff potion, cleanse, dummy) wired through `l2_items_core::item_skills::resolve`.
    fn on_use_consumable_skill_item(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        item_obj_id: i64,
        item_skill: l2_items_core::item_skills::ItemSkillDef,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Ok(skill_id) = u32::try_from(item_skill.skill_id) else {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        let Some(def) = self.world_data.skill_def(skill_id) else {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        let Some(level_def) = def.resolve_level_def(item_skill.level) else {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        let semantic = resolve_rule(
            item_skill.skill_id,
            level_def.level,
            &def.name,
            level_def.power,
            f64::from(def.buff),
            def.spell,
            f64::from(def.distance),
        );
        if super::skill_requirements::reject_item_skill_cond_if_unmet(
            &self.world_data,
            &self.store,
            state,
            conn_id,
            item_skill.skill_id,
            level_def.level,
            outbound,
        ) {
            return;
        }
        if semantic.skill_type == "harvest" {
            super::skills::handle_harvester_item_use(
                &self.world_data,
                &self.store,
                state,
                conn_id,
                char_id,
                &item_skill,
                &semantic,
                outbound,
            );
            return;
        }
        if semantic.skill_type == "resurrect" {
            super::skills::handle_resurrection_item_use(
                &self.world_data,
                &self.store,
                state,
                conn_id,
                char_id,
                item_obj_id,
                &item_skill,
                &semantic,
                outbound,
            );
            return;
        }
        if semantic.skill_type == "recall" {
            let mut consumed_items: Option<Vec<crate::persistence::ItemRecord>> = None;
            let started = super::skills::start_recall_cast(
                &self.world_data,
                &self.store,
                state,
                conn_id,
                skill_id,
                level_def.level,
                || {
                    if !item_skill.consume {
                        return true;
                    }
                    let ok = self.store.lock().ok().and_then(|mut st| {
                        st.consume_item(char_id, item_obj_id, 1, true).ok()?;
                        st.character_by_id(char_id).map(|ch| ch.items)
                    });
                    if let Some(items) = ok {
                        consumed_items = Some(items);
                        true
                    } else {
                        false
                    }
                },
                outbound,
            );
            if let Some(items) = consumed_items {
                let list_pkt = build_items_list_sorted_packet(false, &items);
                queue_send(&mut state.sessions, conn_id, &list_pkt, outbound);
            }
            if !started {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            }
            return;
        }
        if l2_skills_core::lifecycle::summon_npc_spec(skill_id).is_some() {
            let Ok(player_id) = u32::try_from(char_id) else {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            };
            let alive = state
                .hot_world
                .get_entity(player_id)
                .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
            if !alive
                || !super::skills::can_apply_skill_summon_npc(
                    &self.world_data,
                    state,
                    player_id,
                    skill_id,
                )
            {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            }
            let after_items = if item_skill.consume {
                let consumed = self.store.lock().ok().and_then(|mut st| {
                    st.consume_item(char_id, item_obj_id, 1, true).ok()?;
                    st.character_by_id(char_id).map(|ch| ch.items)
                });
                let Some(items) = consumed else {
                    queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                    return;
                };
                Some(items)
            } else {
                None
            };
            let _ = super::skills::apply_skill_summon_npc(
                &self.world_data,
                state,
                player_id,
                skill_id,
                outbound,
            );
            if let Some(items) = after_items {
                let list_pkt = build_items_list_sorted_packet(false, &items);
                queue_send(&mut state.sessions, conn_id, &list_pkt, outbound);
            }
            return;
        }
        // Self-consumable dispatch must never apply enemy-targeted debuffs onto the user.
        if semantic.target == "enemy" && semantic.effect_type.as_deref() == Some("debuff") {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
        if !matches!(
            semantic.skill_type.as_str(),
            "combatPointHeal"
                | "manaHeal"
                | "manaHealPercent"
                | "healStatic"
                | "heal"
                | "hot"
                | "manaHot"
                | "effect"
                | "cleanse"
                | "giveSp"
                | "cosmeticFaceLift"
                | "cosmeticHairColor"
                | "cosmeticHairStyle"
                | "dummy"
        ) {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
        // Charm of Luck (2168) enforces per-grade inclusive level brackets before consumption.
        if skill_id == 2168 {
            let char_level = state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.actor.as_ref().map(|a| a.level))
                .unwrap_or(0);
            if !l2_skills_core::lifecycle::charm_of_luck_covers_level(level_def.level, char_level) {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            }
        }
        // Validate cosmetic appearance value and gender restrictions before
        // consuming the potion so invalid uses never destroy the item.
        let cosmetic_update: Option<(Option<i32>, Option<i32>, Option<i32>)> =
            match semantic.skill_type.as_str() {
                "cosmeticFaceLift" | "cosmeticHairColor" | "cosmeticHairStyle" => {
                    let Some(raw_val) = semantic
                        .cosmetic_value
                        .filter(|v| v.is_finite() && *v >= 0.0)
                    else {
                        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                        return;
                    };
                    let val = raw_val.round() as i32;
                    let sex = self
                        .store
                        .lock()
                        .ok()
                        .and_then(|st| st.character_by_id(char_id).map(|ch| ch.sex));
                    let Some(sex) = sex else {
                        queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                        return;
                    };
                    match semantic.skill_type.as_str() {
                        "cosmeticFaceLift" if (0..=2).contains(&val) => {
                            Some((Some(val), None, None))
                        }
                        "cosmeticHairColor" if (0..=3).contains(&val) => {
                            Some((None, None, Some(val)))
                        }
                        "cosmeticHairStyle" => {
                            if let Some(req_sex) =
                                l2_skills_core::lifecycle::required_sex_for_skill(skill_id as i32)
                            {
                                if !l2_skills_core::lifecycle::check_sex_satisfied(req_sex, sex) {
                                    queue_send(
                                        &mut state.sessions,
                                        conn_id,
                                        &encode_action_failed(),
                                        outbound,
                                    );
                                    return;
                                }
                            }
                            let max_hair = if sex == 0 { 4 } else { 6 };
                            if (0..=max_hair).contains(&val) {
                                Some((None, Some(val), None))
                            } else {
                                queue_send(
                                    &mut state.sessions,
                                    conn_id,
                                    &encode_action_failed(),
                                    outbound,
                                );
                                return;
                            }
                        }
                        _ => {
                            queue_send(
                                &mut state.sessions,
                                conn_id,
                                &encode_action_failed(),
                                outbound,
                            );
                            return;
                        }
                    }
                }
                _ => None,
            };
        let now_ms = state.wall_clock.now_ms();
        let blocked = state.sessions.get(&conn_id).is_some_and(|s| {
            let imp = super::effects::player_impairments(s, now_ms);
            !l2_hot_combat_core::can_use_basic_action(&imp)
                || s.skill_reuse_until
                    .get(&skill_id)
                    .is_some_and(|&until| now_ms < until)
        });
        if blocked {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }

        let player_id = char_id as u32;
        // Pre-build effect for buff/HoT consumables before consuming the item
        // so an unbuildable effect never eats a potion.
        let prepared_effect = match semantic.skill_type.as_str() {
            "hot" | "manaHot" | "effect" => {
                let mut duration_ms = semantic
                    .duration_ms
                    .unwrap_or(f64::from(def.buff))
                    .round()
                    .max(0.0) as u64;
                if duration_ms == 0 {
                    if let Some(tick) = semantic.hot.as_ref().or(semantic.mana_hot.as_ref()) {
                        let interval = if tick.interval_ms > 0 {
                            tick.interval_ms as u64
                        } else {
                            super::effects::HOT_DEFAULT_INTERVAL_MS
                        };
                        duration_ms = interval.saturating_mul(tick.count.max(1) as u64).max(15_000);
                    } else {
                        duration_ms = 1_200_000;
                    }
                }
                let Some(mut effect) = super::effects::build_effect_from_semantic(
                    skill_id,
                    level_def.level,
                    &def.name,
                    duration_ms,
                    &semantic,
                    now_ms,
                ) else {
                    queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                    return;
                };
                effect.source_id = player_id;
                Some(effect)
            }
            _ => None,
        };
        // Persist SP scroll and cosmetic potion mutations BEFORE consuming the item
        // so a DB error never destroys the consumable.
        let mut pre_persisted_sp: Option<(i64, i64)> = None;
        let mut pre_persisted_cosmetic = false;
        let mut consumed_with_pre_persist = false;
        if semantic.skill_type == "giveSp" {
            let sp_power = semantic.power.unwrap_or(level_def.power);
            let res = self.store.lock().map_err(|_| ()).and_then(|mut st| {
                let (gained, after) =
                    match st.consume_item_and_grant_sp(char_id, item_obj_id, item_skill.consume, sp_power) {
                        Ok(pair) => pair,
                        Err(err) => {
                            eprintln!(
                                "l2-server: atomic giveSp failed for char {char_id}: {err}"
                            );
                            return Err(());
                        }
                    };
                let updated_items = if item_skill.consume {
                    st.character_by_id(char_id).map(|c| c.items)
                } else {
                    None
                };
                Ok((gained, after, updated_items))
            });
            let Ok((gained, after, updated_items)) = res else {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            };
            if let Some(items) = updated_items {
                let list_pkt = build_items_list_sorted_packet(false, &items);
                queue_send(&mut state.sessions, conn_id, &list_pkt, outbound);
            }
            pre_persisted_sp = Some((gained, after));
            consumed_with_pre_persist = true;
        } else if matches!(
            semantic.skill_type.as_str(),
            "cosmeticFaceLift" | "cosmeticHairColor" | "cosmeticHairStyle"
        ) {
            let Some((face, hair, hair_color)) = cosmetic_update else {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            };
            let res = self.store.lock().map_err(|_| ()).and_then(|mut st| {
                if let Err(err) = st.consume_item_and_update_appearance(
                    char_id,
                    item_obj_id,
                    item_skill.consume,
                    face,
                    hair,
                    hair_color,
                ) {
                    eprintln!(
                        "l2-server: atomic cosmetic update failed for char {char_id}: {err}"
                    );
                    return Err(());
                }
                let updated_items = if item_skill.consume {
                    st.character_by_id(char_id).map(|c| c.items)
                } else {
                    None
                };
                Ok(updated_items)
            });
            let Ok(updated_items) = res else {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            };
            if let Some(items) = updated_items {
                let list_pkt = build_items_list_sorted_packet(false, &items);
                queue_send(&mut state.sessions, conn_id, &list_pkt, outbound);
            }
            pre_persisted_cosmetic = true;
            consumed_with_pre_persist = true;
        }
        if item_skill.consume && !consumed_with_pre_persist {
            let updated_items = self.store.lock().ok().and_then(|mut st| {
                st.consume_item(char_id, item_obj_id, 1, true).ok()?;
                st.character_by_id(char_id).map(|ch| ch.items)
            });
            let Some(items) = updated_items else {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            };
            let list_pkt = build_items_list_sorted_packet(false, &items);
            queue_send(&mut state.sessions, conn_id, &list_pkt, outbound);
        }

        let reuse_ms = semantic
            .reuse_time
            .or_else(|| level_def.reuse.map(f64::from))
            .unwrap_or(f64::from(def.reuse))
            .round()
            .max(0.0) as u64;
        if reuse_ms > 0 {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                s.skill_reuse_until
                    .insert(skill_id, now_ms.saturating_add(reuse_ms));
                s.skill_reuse_duration_ms.insert(skill_id, reuse_ms);
                s.skill_reuse_level.insert(skill_id, level_def.level);
            }
        }

        let (px, py, pz) = state
            .hot_world
            .get_entity(player_id)
            .map(|snap| {
                (
                    f64_to_i32(f64::from(snap.x)),
                    f64_to_i32(f64::from(snap.y)),
                    f64_to_i32(f64::from(snap.z)),
                )
            })
            .unwrap_or((0, 0, 0));
        let msu = encode_skill_started(
            player_id as i32,
            player_id as i32,
            skill_id as i32,
            level_def.level,
            0,
            reuse_ms.min(i32::MAX as u64) as i32,
            px,
            py,
            pz,
        );
        broadcast_to_player_and_viewers(state, conn_id, &msu, outbound);

        match semantic.skill_type.as_str() {
            "combatPointHeal" => {
                let amount = semantic.power.unwrap_or(level_def.power).max(0.0) as f32;
                if let Some(snap) = state.hot_world.get_entity(player_id) {
                    let new_cp = (snap.cp + amount).min(snap.max_cp);
                    let _ = state.hot_world.set_vitals(
                        player_id,
                        snap.hp,
                        snap.max_hp,
                        snap.mp,
                        snap.max_mp,
                        new_cp,
                        snap.max_cp,
                    );
                    if super::progression::is_pending_appear(state, conn_id) {
                        super::progression::mark_pending_status_update(state, conn_id, true);
                    } else {
                        let status = build_vitals_status_update(
                            player_id as i32,
                            f64::from(snap.hp),
                            f64::from(snap.max_hp),
                            f64::from(snap.mp),
                            f64::from(snap.max_mp),
                            f64::from(new_cp),
                            f64::from(snap.max_cp),
                        );
                        queue_send(&mut state.sessions, conn_id, &status, outbound);
                    }
                }
            }
            "manaHeal" | "manaHealPercent" => {
                if let Some(snap) = state.hot_world.get_entity(player_id) {
                    let amount = if semantic.skill_type == "manaHealPercent" {
                        let pct = semantic
                            .mana_heal_percent
                            .or(semantic.mana_power)
                            .or(semantic.power)
                            .unwrap_or(level_def.power);
                        f64::from(snap.max_mp) * (pct / 100.0)
                    } else {
                        semantic
                            .mana_power
                            .or(semantic.power)
                            .unwrap_or(level_def.power)
                    }
                    .max(0.0) as f32;
                    let new_mp = (snap.mp + amount).min(snap.max_mp);
                    let _ = state.hot_world.set_vitals(
                        player_id,
                        snap.hp,
                        snap.max_hp,
                        new_mp,
                        snap.max_mp,
                        snap.cp,
                        snap.max_cp,
                    );
                    if super::progression::is_pending_appear(state, conn_id) {
                        super::progression::mark_pending_status_update(state, conn_id, true);
                    } else {
                        let status = build_vitals_status_update(
                            player_id as i32,
                            f64::from(snap.hp),
                            f64::from(snap.max_hp),
                            f64::from(new_mp),
                            f64::from(snap.max_mp),
                            f64::from(snap.cp),
                            f64::from(snap.max_cp),
                        );
                        queue_send(&mut state.sessions, conn_id, &status, outbound);
                    }
                }
            }
            "healStatic" | "heal" => {
                if let Some(snap) = state.hot_world.get_entity(player_id) {
                    let base = semantic
                        .heal_power
                        .or(semantic.power)
                        .unwrap_or(level_def.power)
                        .max(0.0);
                    let amount = base as f32;
                    let new_hp = (snap.hp + amount).min(snap.max_hp);
                    let _ = state.hot_world.set_vitals(
                        player_id,
                        new_hp,
                        snap.max_hp,
                        snap.mp,
                        snap.max_mp,
                        snap.cp,
                        snap.max_cp,
                    );
                    if super::progression::is_pending_appear(state, conn_id) {
                        super::progression::mark_pending_status_update(state, conn_id, true);
                    } else {
                        let status = build_vitals_status_update(
                            player_id as i32,
                            f64::from(new_hp),
                            f64::from(snap.max_hp),
                            f64::from(snap.mp),
                            f64::from(snap.max_mp),
                            f64::from(snap.cp),
                            f64::from(snap.max_cp),
                        );
                        queue_send(&mut state.sessions, conn_id, &status, outbound);
                    }
                    refresh_player_conditional_stats_after_hp_change(
                        &self.world_data,
                        &self.store,
                        state,
                        conn_id,
                        HpRefreshChange {
                            old_hp: f64::from(snap.hp),
                            new_hp: f64::from(new_hp),
                            send_status_update: false,
                        },
                        outbound,
                    );
                }
            }
            "hot" | "manaHot" | "effect" => {
                if let Some(effect) = prepared_effect {
                    let new_has_stats = effect.has_stats();
                    let mut next_seq = state.npc_world.next_effect_seq;
                    let removed = state.sessions.get_mut(&conn_id).and_then(|s| {
                        let res = super::effects::apply_to_store(
                            &mut s.effects,
                            &mut next_seq,
                            effect,
                            now_ms,
                        );
                        if res.is_some() {
                            s.next_effect_expiry_ms = super::effects::next_expiry_ms(&s.effects);
                        }
                        res
                    });
                    state.npc_world.next_effect_seq = next_seq;
                    if let Some(removed_list) = removed {
                        let recompute = new_has_stats || removed_list.iter().any(|e| e.has_stats());
                        super::effects::refresh_player_after_effect_change(
                            &self.world_data,
                            &self.store,
                            state,
                            conn_id,
                            now_ms,
                            recompute,
                            outbound,
                        );
                    }
                }
            }
            "cleanse" => {
                let mut removed_any = false;
                let mut recompute = false;
                if let Some(s) = state.sessions.get_mut(&conn_id) {
                    if !semantic.cleanse.is_empty() {
                        s.effects.retain(|e| {
                            let drop = semantic.cleanse.iter().any(|entry| {
                                l2_skills_core::lifecycle::cleanse_matches(
                                    &e.key,
                                    &e.category,
                                    e.id as i32,
                                    i32::try_from(super::effects::effect_slot_level(
                                        &self.world_data,
                                        e,
                                    ))
                                    .unwrap_or(i32::MAX),
                                    entry.category,
                                    entry.skill_id,
                                    entry.max_level,
                                )
                            });
                            if drop {
                                removed_any = true;
                                recompute |= e.has_stats();
                            }
                            !drop
                        });
                        if removed_any {
                            super::effects::sync_elemental_seeds_with_effects(
                                &mut s.elemental_seeds,
                                &s.effects,
                                now_ms,
                            );
                        }
                    } else if let Some(negate_stats) = semantic.negate_stats {
                        let entries: Vec<l2_skills_core::lifecycle::CleanEffectEntry<'_>> = s
                            .effects
                            .iter()
                            .map(|e| l2_skills_core::lifecycle::CleanEffectEntry {
                                key: e.key.as_str(),
                                category: e.category.as_str(),
                                stack_family: e.stack_family.as_deref(),
                                kind_type: "",
                                level: super::effects::effect_slot_level(&self.world_data, e),
                                magic_level: 0,
                                dispellable: e.dispellable,
                                debuff: e.kind == l2_hot_combat_core::effects::EffectKind::Debuff,
                            })
                            .collect();
                        let drop_keys: HashSet<String> =
                            l2_skills_core::lifecycle::select_negate_effects(
                                &entries,
                                negate_stats,
                                semantic.negate_power.unwrap_or(9.0) as i64,
                                true,
                            )
                            .removed
                            .into_iter()
                            .map(str::to_string)
                            .collect();
                        if !drop_keys.is_empty() {
                            s.effects.retain(|e| {
                                let drop = drop_keys.contains(&e.key);
                                if drop {
                                    removed_any = true;
                                    recompute |= e.has_stats();
                                }
                                !drop
                            });
                            if removed_any {
                                super::effects::sync_elemental_seeds_with_effects(
                                    &mut s.elemental_seeds,
                                    &s.effects,
                                    now_ms,
                                );
                            }
                        }
                    }
                    if removed_any {
                        s.next_effect_expiry_ms = super::effects::next_expiry_ms(&s.effects);
                    }
                }
                if removed_any {
                    super::effects::refresh_player_after_effect_change(
                        &self.world_data,
                        &self.store,
                        state,
                        conn_id,
                        now_ms,
                        recompute,
                        outbound,
                    );
                }
            }
            "giveSp" => {
                if let Some((gained, after)) = pre_persisted_sp {
                    let text = format!("Your SP has increased by {gained}. (SP: {after})");
                    let msg = encode_console_text(
                        614,
                        &[ConsoleParam::Text(&text), ConsoleParam::Text("")],
                    );
                    queue_send(&mut state.sessions, conn_id, &msg, outbound);
                    refresh_actor_equipment_and_stats(
                        &self.world_data,
                        &self.store,
                        state,
                        conn_id,
                        true,
                        false,
                        false,
                        outbound,
                    );
                }
            }
            "cosmeticFaceLift" | "cosmeticHairColor" | "cosmeticHairStyle" => {
                if pre_persisted_cosmetic {
                    refresh_actor_equipment_and_stats(
                        &self.world_data,
                        &self.store,
                        state,
                        conn_id,
                        true,
                        true,
                        false,
                        outbound,
                    );
                }
            }
            "dummy" => {}
            _ => {}
        }
    }

    fn on_use_extractable_item(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        item_obj_id: i64,
        item_self_id: u32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(entry) = self.world_data.extractable_by_item_id(item_self_id) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let Some((char_id, expand_inv_level, max_load, busy)) =
            state.sessions.get(&conn_id).and_then(|s| {
                let actor = s.actor.as_ref()?;
                let busy = actor.private_store_type != 0
                    || s.active_trade.is_some()
                    || s.active_merchant_trade.is_some()
                    || s.active_enchant_item.is_some();
                Some((
                    actor.char_id,
                    actor.expand_inventory_level,
                    actor.max_load,
                    busy,
                ))
            })
        else {
            return;
        };
        if busy {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let (race, items) = {
            let Ok(st) = self.store.lock() else {
                return;
            };
            let Some(ch) = st.character_by_id(char_id) else {
                return;
            };
            (ch.race, ch.items)
        };

        let slot_limit = inventory_limit(race, expand_inv_level).max(0) as usize;
        let mut current_load = 0.0f64;
        let slot_rows: Vec<l2_items_core::shop_rules::InventorySlotItem> = items
            .iter()
            .filter(|it| it.amount > 0)
            .map(|it| {
                let wire = self.world_data.item_wire.get(&it.self_id);
                let stackable = wire.is_some_and(|w| w.stackable);
                if let Some(w) = wire {
                    if w.mass.is_finite() && w.mass > 0.0 {
                        current_load += (it.amount as f64) * w.mass;
                    }
                }
                l2_items_core::shop_rules::InventorySlotItem {
                    self_id: it.self_id,
                    stackable,
                    amount: it.amount,
                    equipped: it.equipped,
                }
            })
            .collect();
        let summary = l2_items_core::shop_rules::account_inventory_slots(&slot_rows);
        let base_used_slots = summary
            .stack_kinds
            .saturating_add(summary.non_stack_slots);
        let base_seen_stack_ids: HashSet<u32> = items
            .iter()
            .filter(|it| {
                it.amount > 0
                    && it.enchant == 0
                    && self
                        .world_data
                        .item_wire
                        .get(&it.self_id)
                        .is_some_and(|w| w.stackable)
            })
            .map(|it| it.self_id)
            .collect();

        // Worst-case pre-roll slot and weight check across all candidate product
        // groups so a full or overweight inventory cannot roll-filter drops.
        let mut worst_slots = base_used_slots;
        let mut worst_mass = 0.0f64;
        for group in &entry.products {
            let mut group_slots = base_used_slots;
            let mut group_seen = base_seen_stack_ids.clone();
            let mut group_mass = 0.0f64;
            let candidates = group.single.into_iter().chain(group.items.iter().copied());
            for product in candidates {
                if product.self_id <= 0 || product.amount <= 0 {
                    continue;
                }
                let product_id = product.self_id as u32;
                let amount = i64::from(product.amount);
                let wire = self.world_data.item_wire.get(&product_id);
                let stackable = wire.is_some_and(|w| w.stackable);
                if let Some(w) = wire {
                    if w.mass.is_finite() && w.mass > 0.0 {
                        group_mass += (amount as f64) * w.mass;
                    }
                }
                if stackable {
                    if group_seen.insert(product_id) {
                        group_slots = group_slots.saturating_add(1);
                    }
                } else {
                    group_slots = group_slots.saturating_add(amount.max(0) as usize);
                }
            }
            worst_slots = worst_slots.max(group_slots);
            worst_mass = worst_mass.max(group_mass);
        }
        if worst_slots > slot_limit {
            let full_msg = encode_console_text(CONSOLE_INVENTORY_FULL, &[]);
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &full_msg, outbound);
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if max_load.is_finite() && max_load > 0.0 && current_load + worst_mass > max_load {
            let weight_msg = encode_console_text(CONSOLE_LOAD_LIMIT_EXCEEDED, &[]);
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &weight_msg, outbound);
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        let rng_val = state.npc_world.rng.next_f64();
        let rolled = l2_items_core::extractable_items::roll_products(&entry.products, rng_val);
        let container_stackable = self
            .world_data
            .item_wire
            .get(&item_self_id)
            .is_some_and(|w| w.stackable);

        let mut give_specs = Vec::with_capacity(rolled.len());
        for product in &rolled {
            let product_id = product.self_id as u32;
            let amount = i64::from(product.amount);
            let wire = self.world_data.item_wire.get(&product_id);
            let stackable = wire.is_some_and(|w| w.stackable);
            let name = wire.map(|w| w.name.clone()).unwrap_or_default();
            give_specs.push(crate::persistence::AddItemSpec {
                self_id: product_id,
                name,
                amount,
                enchant: 0,
                slot: 0,
                stackable,
            });
        }

        let committed = self
            .store
            .lock()
            .ok()
            .and_then(|mut st| {
                st.open_extractable_item(char_id, item_obj_id, container_stackable, &give_specs)
                    .ok()
            })
            .is_some();
        if !committed {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }

        if rolled.is_empty() {
            let msg = encode_speak(
                char_id as i32,
                CHAT_SYSTEM,
                "",
                "There was nothing found inside.",
            );
            queue_send(&mut state.sessions, conn_id, &msg, outbound);
        } else {
            for product in &rolled {
                let product_id = product.self_id as u32;
                let amount = product.amount;
                let pkt = if product_id == l2_world_data::ADENA_ITEM_ID {
                    encode_console_text(
                        CONSOLE_OBTAINED_ADENA,
                        &[ConsoleParam::Int {
                            kind: CONSOLE_PARAM_NUMBER,
                            value: amount,
                        }],
                    )
                } else if amount > 1 {
                    encode_console_text(
                        CONSOLE_OBTAINED_AMOUNT,
                        &[
                            ConsoleParam::Int {
                                kind: CONSOLE_PARAM_ITEM,
                                value: product_id as i32,
                            },
                            ConsoleParam::Int {
                                kind: CONSOLE_PARAM_NUMBER,
                                value: amount,
                            },
                        ],
                    )
                } else {
                    encode_console_text(CONSOLE_OBTAINED_SINGLE, &console_item(product_id))
                };
                queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            }
        }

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

        let unequipped_paired_slot: Option<i32> =
            matches!(slot_index, SLOT_FINGER_R | SLOT_FINGER_L | SLOT_EAR_R | SLOT_EAR_L)
                .then_some(slot_index);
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

        if let Some(slot) = unequipped_paired_slot {
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                match slot {
                    SLOT_FINGER_R | SLOT_FINGER_L if s.last_ring_slot == Some(slot) => {
                        s.last_ring_slot = None;
                    }
                    SLOT_EAR_R | SLOT_EAR_L if s.last_earring_slot == Some(slot) => {
                        s.last_earring_slot = None;
                    }
                    _ => {}
                }
            }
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
}

const SKILL_CRYSTALLIZE_ID: i32 = 248;

fn crystallize_grade_spec(rank: &str) -> Option<(&'static str, i32, u32)> {
    match rank.trim().to_ascii_lowercase().as_str() {
        "d" => Some(("D", 1, 1458)),
        "c" => Some(("C", 2, 1459)),
        "b" => Some(("B", 3, 1460)),
        "a" => Some(("A", 4, 1461)),
        "s" => Some(("S", 5, 1462)),
        _ => None,
    }
}

/// Handles `CrystallizeItem` (`0x72`): validates Crystallize skill (`248`) level,
/// item wearability/grade/enchant/ownership/busy guards, computes crystal yield via
/// `l2_items_core::enchant_rules::crystal_count`, and atomically replaces the item
/// with crystals inside a single `IMMEDIATE` SQLite transaction.
pub(super) fn handle_crystallize_item(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    object_id: i32,
    count: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let now_ms = state.wall_clock.now_ms();
    let Some((char_id, crystallize_level, allowed)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        let actor_id = u32::try_from(actor.char_id).ok()?;
        let snap = state.hot_world.get_entity(actor_id)?;
        let alive = (snap.flags & FLAG_ALIVE) != 0;
        let in_combat = (snap.flags & FLAG_COMBAT) != 0;
        let busy = actor.private_store_type != 0
            || s.active_trade.is_some()
            || s.active_merchant_trade.is_some()
            || s.active_enchant_item.is_some()
            || s.combat.active_cast.is_some()
            || s.combat.swing_end_ms > now_ms
            || in_combat;
        let skill_lv = s
            .known_skills
            .get(&SKILL_CRYSTALLIZE_ID)
            .map_or(0, |&(lv, _)| lv);
        Some((actor.char_id, skill_lv, alive && !busy))
    }) else {
        return;
    };

    if !allowed || count != 1 || object_id <= 0 {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    let source_id = i64::from(object_id);
    let crystallized = {
        let Ok(mut st) = store.lock() else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let plan = (|| -> Option<(u32, i32, u32, String, i64)> {
            let ch = st.character_by_id(char_id)?;
            let item = ch.items.iter().find(|it| it.id == source_id)?;
            if item.amount != 1 || item.equipped {
                return None;
            }
            if super::summon::is_pet_control_item_locked(state, &st, char_id, item.id) {
                return None;
            }
            if l2_siege_core::olympiad::is_hero_weapon_id(i64::from(item.self_id))
                || super::olympiad::is_hero_circlet(item.self_id)
                || super::olympiad::is_noblesse_tiara(item.self_id)
                || l2_items_core::enchant_rules::is_fishing_rod(item.self_id as i32)
            {
                return None;
            }
            let tmpl = world_data.static_world.get_item(item.self_id)?;
            let meta = world_data.static_world.get_item_meta(item.self_id)?;
            if !is_wearable_kind(&meta.kind) {
                return None;
            }
            let (grade_upper, required_lv, crystal_id) = crystallize_grade_spec(&meta.rank)?;
            if crystallize_level < required_lv {
                return None;
            }
            let base_crystals = i32::try_from(tmpl.cristals).ok()?;
            let is_weapon = meta.kind.starts_with("Weapon.");
            let crystal_amount = l2_items_core::enchant_rules::crystal_count(
                base_crystals,
                grade_upper,
                is_weapon,
                i32::from(item.enchant),
            );
            if crystal_amount <= 0 {
                return None;
            }
            let crystal_name = world_data
                .item_wire
                .get(&crystal_id)
                .map(|w| w.name.clone())
                .unwrap_or_default();
            Some((
                item.self_id,
                i32::from(item.enchant),
                crystal_id,
                crystal_name,
                i64::from(crystal_amount),
            ))
        })();
        let Some((source_self_id, expected_enchant, crystal_id, crystal_name, crystal_amount)) =
            plan
        else {
            drop(st);
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        st.crystallize_inventory_item(
            char_id,
            source_id,
            source_self_id,
            expected_enchant,
            crystal_id,
            &crystal_name,
            crystal_amount,
        )
        .is_ok()
    };

    if !crystallized {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    refresh_actor_equipment_and_stats(
        world_data, store, state, conn_id, true, false, true, outbound,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persistence::{AddItemSpec, NewCharacterSpec, NewItemSpec, NewSkillSpec};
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
            perf: Default::default(),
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
        let (sword_id, gloves_id) = {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(char_id).unwrap();
            (
                ch.items.iter().find(|i| i.self_id == 2369).unwrap().id,
                ch.items.iter().find(|i| i.self_id == 2368).unwrap().id,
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

        // 4. Negative controls: non-consumable Adena (57), unknown item, invalid unequip mask, and empty slot all send ActionFailed (0x25).
        let adena_id = store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                AddItemSpec {
                    self_id: 57,
                    name: "Adena".to_string(),
                    amount: 10,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap()
            .into_iter()
            .find(|it| it.self_id == 57)
            .unwrap()
            .id;
        for (label, op_fn) in [
            ("non_consumable_adena", Box::new(|rt: &GameRuntime, st: &mut WorldState, o: &mut Vec<OutboundCmd>| rt.on_use_item(st, 1, adena_id as i32, o)) as Box<dyn Fn(&GameRuntime, &mut WorldState, &mut Vec<OutboundCmd>)>),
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

    fn user_info_stats(body: &[u8]) -> [i32; 9] {
        // opcode(1) + x/y/z/boat/actor(20) + name(u16z) + 16 ints +
        // load/maxLoad/magic(12) + 32 paperdoll ints, then collective stats.
        let mut off = 21usize;
        while off + 1 < body.len() && !(body[off] == 0 && body[off + 1] == 0) {
            off += 2;
        }
        off += 2 + 16 * 4 + 12 + 32 * 4;
        let read = |at: usize| -> i32 {
            i32::from_le_bytes([body[at], body[at + 1], body[at + 2], body[at + 3]])
        };
        [
            read(off),
            read(off + 4),
            read(off + 8),
            read(off + 12),
            read(off + 16),
            read(off + 20),
            read(off + 24),
            read(off + 28),
            read(off + 36),
        ]
    }

    fn last_user_info_stats(out: &[OutboundCmd]) -> [i32; 9] {
        let body = last_user_info_body(out);
        user_info_stats(&body)
    }

    fn last_user_info_body(out: &[OutboundCmd]) -> Vec<u8> {
        unframe_opcodes(out)
            .into_iter()
            .rev()
            .find(|(conn, op, _)| *conn == 1 && *op == 0x04)
            .map(|(_, _, body)| body)
            .expect("UserInfo 0x04")
    }

    /// `(maxHp, maxMp)` from a UserInfo body (ints 11 and 13 after the name).
    fn user_info_max_vitals(body: &[u8]) -> (i32, i32) {
        let mut off = 21usize;
        while off + 1 < body.len() && !(body[off] == 0 && body[off + 1] == 0) {
            off += 2;
        }
        off += 2;
        let read = |at: usize| -> i32 {
            i32::from_le_bytes([body[at], body[at + 1], body[at + 2], body[at + 3]])
        };
        (read(off + 11 * 4), read(off + 13 * 4))
    }

    /// `pvp_flag` from a UserInfo body (ints[62], after the paperdoll block).
    fn user_info_pvp_flag(body: &[u8]) -> i32 {
        let mut off = 21usize;
        while off + 1 < body.len() && !(body[off] == 0 && body[off + 1] == 0) {
            off += 2;
        }
        off += 2 + 16 * 4 + 12 + 32 * 4 + 10 * 4;
        i32::from_le_bytes([body[off], body[off + 1], body[off + 2], body[off + 3]])
    }

    fn assert_hot_caps_match_user_info(state: &WorldState, char_id: i64, body: &[u8], label: &str) {
        let snap = state
            .hot_world
            .get_entity(char_id as u32)
            .expect("hot_world entity");
        let (ui_max_hp, ui_max_mp) = user_info_max_vitals(body);
        assert!(
            (f64::from(snap.max_hp).trunc() as i32 - ui_max_hp).abs() <= 1,
            "{label}: hot maxHp {} vs UserInfo {}",
            snap.max_hp,
            ui_max_hp
        );
        assert!(
            (f64::from(snap.max_mp).trunc() as i32 - ui_max_mp).abs() <= 1,
            "{label}: hot maxMp {} vs UserInfo {}",
            snap.max_mp,
            ui_max_mp
        );
    }

    fn real_data_actor(
        tag: &str,
        starter_items: Vec<NewItemSpec>,
        starter_skills: Vec<NewSkillSpec>,
        hp: f64,
    ) -> (LocalTempDir, Arc<Mutex<WorldStore>>, GameRuntime, WorldState, i64) {
        let dir = LocalTempDir::new(tag);
        let data_dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("real data"));
        let (mut store, _) = WorldStore::open(&dir.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "").unwrap();
        let spawn = world_data.default_spawn_for_class(0);
        let created = store
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "GearProbe".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 60,
                hp,
                max_hp: hp,
                mp: 400.0,
                max_mp: 400.0,
                cp: 50.0,
                max_cp: 50.0,
                loc_x: spawn.loc_x,
                loc_y: spawn.loc_y,
                loc_z: spawn.loc_z,
                starter_items,
                starter_skills,
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let store = Arc::new(Mutex::new(store));
        let ch = store.lock().unwrap().character_by_id(created.id).unwrap();
        let mut state = empty_world_state();
        let mut s = ConnSession::new([0u8; 8]);
        s.phase = ConnPhase::InWorld;
        s.username = Some(ch.username.clone());
        s.selected_char_id = Some(ch.id);
        let (_, view, max_hp, max_mp, max_cp) = build_user_info_and_view_with_effects(
            &ch,
            &world_data,
            0,
            true,
            0,
            false,
            &l2_hot_combat_core::EffectStatModifiers::default(),
            0,
            false,
        );
        s.actor = Some(view);
        state.sessions.insert(1, s);
        state.char_to_conn.insert(ch.id, 1);
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: ch.id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: ch.hp.min(max_hp) as f32,
            max_hp: max_hp as f32,
            mp: ch.mp.min(max_mp) as f32,
            max_mp: max_mp as f32,
            cp: ch.cp.min(max_cp) as f32,
            max_cp: max_cp as f32,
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
        let rt = GameRuntime {
            opts: GameServerOptions::default(),
            world_data,
            store: Arc::clone(&store),
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(empty_world_state()),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
            perf: Default::default(),
        };
        (dir, store, rt, state, ch.id)
    }

    /// Live equip/unequip handler flow: UserInfo 0x04 must reflect passive
    /// weapon-kind requirements, armor-set activation/breakage, and stay stable
    /// when the set is restored. Negative controls: wrong weapon kind (Dagger)
    /// loses Sword/Blunt Mastery; active Might in the skills table adds nothing.
    #[test]
    fn equip_refresh_applies_passives_and_armor_sets_in_user_info() {
        let item = |self_id: u32, slot: i32| NewItemSpec {
            self_id,
            name: String::new(),
            amount: 1,
            equipped: false,
            slot,
            class1: 0,
            class2: 0,
        };
        let skill = |self_id: u32, level: i32, passive: bool| NewSkillSpec {
            self_id,
            name: String::new(),
            passive,
            level,
        };
        let (_dir, store, rt, mut state, char_id) = real_data_actor(
            "real-equip",
            vec![
                item(2369, 7),  // Squire's Sword (Weapon.Sword)
                item(10, 7),    // Dagger (Weapon.Knife)
                item(2406, 15), // Avadon Robe
                item(2415, 6),  // Avadon Circlet
                item(5716, 9),  // Avadon Gloves - Robe
                item(5732, 12), // Avadon Boots - Robe
            ],
            vec![
                skill(217, 8, true),   // Sword/Blunt Mastery: pAtkAdd 11.1 with sword
                skill(239, 3, true),   // Expertise D: B-grade set has no penalty
                skill(1068, 1, false), // active Might must not apply as a passive
            ],
            1200.0,
        );
        let ids = {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(char_id).unwrap();
            let id_of = |self_id: u32| ch.items.iter().find(|i| i.self_id == self_id).unwrap().id;
            (
                id_of(2369),
                id_of(10),
                id_of(2406),
                id_of(2415),
                id_of(5716),
                id_of(5732),
            )
        };
        let mut out = Vec::new();

        // Sword: passive 217 applies via weaponKinds -> base 11 + 11.1 = 22.1 -> 22.
        rt.on_use_item(&mut state, 1, ids.0 as i32, &mut out);
        let sword = last_user_info_stats(&out);
        assert_eq!(sword[0], 22, "Squire's Sword + Sword/Blunt Mastery lvl 8");
        assert_eq!(sword[2], 119, "unarmored pDef");
        assert_eq!(sword[7], 213, "unarmored cast speed");
        let sword_body = last_user_info_body(&out);
        assert_hot_caps_match_user_info(&state, char_id, &sword_body, "sword");
        let sword_max_mp = f64::from(state.hot_world.get_entity(char_id as u32).unwrap().max_mp);

        // Dagger (wrong weapon kind): 217 drops, active Might stays out -> base 9.
        out.clear();
        rt.on_use_item(&mut state, 1, ids.1 as i32, &mut out);
        let dagger = last_user_info_stats(&out);
        assert_eq!(dagger[0], 9, "Dagger without Sword/Blunt Mastery");
        assert!(dagger[0] < sword[0]);
        assert_eq!(dagger[2], sword[2], "armor unchanged by weapon kind");
        assert_hot_caps_match_user_info(&state, char_id, &last_user_info_body(&out), "dagger");

        // Robe only: no set bonus yet.
        out.clear();
        rt.on_use_item(&mut state, 1, ids.2 as i32, &mut out);
        let robe = last_user_info_stats(&out);
        assert_eq!(robe[2], 235);
        assert_eq!(robe[7], 213);
        // The Avadon Robe adds 561 armor Max MP: hot_world max MP must follow the
        // effective cap, not keep the pre-equip value.
        let robe_body = last_user_info_body(&out);
        assert_hot_caps_match_user_info(&state, char_id, &robe_body, "robe");
        let robe_max_mp = f64::from(state.hot_world.get_entity(char_id as u32).unwrap().max_mp);
        assert!(
            robe_max_mp > sword_max_mp + 500.0,
            "hot maxMp should grow with armor Max MP: {sword_max_mp} -> {robe_max_mp}"
        );

        // Circlet + gloves: still one piece short (boots).
        out.clear();
        rt.on_use_item(&mut state, 1, ids.3 as i32, &mut out);
        out.clear();
        rt.on_use_item(&mut state, 1, ids.4 as i32, &mut out);
        let three_pieces = last_user_info_stats(&out);
        assert_eq!(three_pieces[2], 359);
        assert_eq!(three_pieces[7], 213, "set inactive with three pieces");

        // Boots complete the Avadon Robe Set: pDef *1.0547, castSpd *1.15.
        out.clear();
        rt.on_use_item(&mut state, 1, ids.5 as i32, &mut out);
        let full_set = last_user_info_stats(&out);
        assert_eq!(full_set[2], 432, "pDef with Avadon Robe Set");
        assert_eq!(full_set[7], 245, "castSpd with Avadon Robe Set");
        assert!(full_set[2] > three_pieces[2]);
        assert_eq!(full_set[0], 9, "weapon stats unchanged by armor set");
        assert_hot_caps_match_user_info(&state, char_id, &last_user_info_body(&out), "full set");

        // Unequip circlet (slot 6): set breaks immediately in the UserInfo refresh.
        out.clear();
        rt.on_unequip_item(&mut state, 1, 1 << 6, &mut out);
        let broken = last_user_info_stats(&out);
        assert_eq!(broken[2], 335, "pDef after set breaks");
        assert_eq!(broken[7], 213, "castSpd after set breaks");
        assert!(broken[2] < full_set[2]);
        assert_hot_caps_match_user_info(&state, char_id, &last_user_info_body(&out), "broken set");

        // Re-equip circlet: the set bonus returns.
        out.clear();
        rt.on_use_item(&mut state, 1, ids.3 as i32, &mut out);
        let restored = last_user_info_stats(&out);
        assert_eq!(restored[2], 432);
        assert_eq!(restored[7], 245);
    }

    fn status_attr_ids(body: &[u8]) -> Vec<i32> {
        let count = i32::from_le_bytes([body[5], body[6], body[7], body[8]]).max(0) as usize;
        (0..count)
            .map(|i| {
                let at = 9 + i * 8;
                i32::from_le_bytes([body[at], body[at + 1], body[at + 2], body[at + 3]])
            })
            .collect()
    }

    fn opcodes_of(out: &[OutboundCmd]) -> Vec<u8> {
        unframe_opcodes(out).into_iter().map(|(_, op, _)| op).collect()
    }

    fn actor_combat(state: &WorldState) -> l2_hot_combat_core::PlayerCombatStats {
        state
            .sessions
            .get(&1)
            .and_then(|session| session.actor.as_ref())
            .expect("actor")
            .combat
    }

    /// Equipping armor that raises max HP moves the HP-percent base for
    /// Rsk. Evasion (4808 SA passive 3030, <= 60%). At 1100 HP the same actor
    /// reads 69.6% without the set and 58.7% with the Avadon Heavy Set (+294).
    #[test]
    fn equip_armor_set_raising_max_hp_flips_hp_conditional_stats() {
        let item = |self_id: u32, slot: i32| NewItemSpec {
            self_id,
            name: String::new(),
            amount: 1,
            equipped: false,
            slot,
            class1: 0,
            class2: 0,
        };
        let (_dir, store, rt, mut state, char_id) = real_data_actor(
            "maxhp-equip",
            vec![
                NewItemSpec {
                    self_id: 4808,
                    name: String::new(),
                    amount: 1,
                    equipped: true,
                    slot: 14,
                    class1: 0,
                    class2: 0,
                },
                item(2376, 10),
                item(2379, 11),
                item(2415, 6),
                item(5714, 9),
                item(5730, 12),
            ],
            vec![NewSkillSpec {
                self_id: 239,
                name: String::new(),
                passive: true,
                level: 4,
            }],
            1100.0,
        );
        let ids = {
            let st = store.lock().unwrap();
            let ch = st.character_by_id(char_id).unwrap();
            let id_of = |self_id: u32| ch.items.iter().find(|i| i.self_id == self_id).unwrap().id;
            [id_of(2376), id_of(2379), id_of(2415), id_of(5714), id_of(5730)]
        };
        let base_evasion = actor_combat(&state).evasion;
        let mut out = Vec::new();
        // Four of five set pieces: set inactive -> 1100 / 1580.632 = 69.6% -> no Rsk.
        for &id in &ids[..4] {
            out.clear();
            rt.on_use_item(&mut state, 1, id as i32, &mut out);
        }
        let four = last_user_info_stats(&out);
        assert_eq!(four[3] as f64, base_evasion, "partial set must not apply Rsk");
        // Boots complete the Avadon Heavy Set: maxHp 1874.632 -> 58.7% -> Rsk +5.87.
        out.clear();
        rt.on_use_item(&mut state, 1, ids[4] as i32, &mut out);
        let full = last_user_info_stats(&out);
        let full_evasion = actor_combat(&state).evasion;
        let delta = full_evasion - base_evasion;
        assert!(
            (5.0..=6.0).contains(&delta),
            "Rsk Evasion should add ~5.87, got delta {delta}"
        );
        assert_eq!(full[3] as f64, full_evasion, "UserInfo matches live combat stats");
        let snap = state.hot_world.get_entity(char_id as u32).unwrap();
        assert!((f64::from(snap.max_hp) - 1874.632).abs() < 0.01);
        assert!((f64::from(snap.hp) - 1100.0).abs() < 0.01);
        // Break the set (unequip boots slot 12): maxHp back to 1580.632 -> Rsk off.
        out.clear();
        rt.on_unequip_item(&mut state, 1, 1 << 12, &mut out);
        let broken = last_user_info_stats(&out);
        assert!((actor_combat(&state).evasion - base_evasion).abs() < 1e-9);
        assert_eq!(broken[3] as f64, base_evasion);
    }

    /// HP crossing <=60% (Rsk. Evasion) and <=30% (Final Frenzy) must rebuild
    /// live combat stats from the damage path and from regen; non-crossing hits
    /// only send StatusUpdate. Uses the real damage entry point and the same
    /// regen refresh helper that tick_step calls after step_vitals.
    #[test]
    fn hp_threshold_crossings_refresh_combat_stats_and_user_info() {
        let (_dir, store, rt, mut state, char_id) = real_data_actor(
            "hp-thresholds",
            vec![NewItemSpec {
                self_id: 4808,
                name: String::new(),
                amount: 1,
                equipped: true,
                slot: 14,
                class1: 0,
                class2: 0,
            }],
            vec![
                NewSkillSpec {
                    self_id: 239,
                    name: String::new(),
                    passive: true,
                    level: 4,
                },
                NewSkillSpec {
                    self_id: 290,
                    name: String::new(),
                    passive: true,
                    level: 14,
                },
            ],
            1500.0,
        );
        let base = actor_combat(&state);
        let base_p_atk = base.p_atk;
        let base_evasion = base.evasion;
        let max_hp = f64::from(state.hot_world.get_entity(char_id as u32).unwrap().max_hp);
        assert!((max_hp - 1580.632).abs() < 0.01);
        let now_ms = state.wall_clock.now_ms();
        let mut out = Vec::new();

        // Non-crossing damage (1500 -> 1490): StatusUpdate only, no UserInfo.
        let dealt = crate::game_server::combat::apply_damage_with_stats(
            &rt.world_data,
            &store,
            &mut state,
            char_id as u32,
            char_id as u32,
            10,
            now_ms,
            &mut out,
        );
        assert_eq!(dealt, 10);
        assert_eq!(opcodes_of(&out), vec![0x0e], "non-crossing hit: StatusUpdate only");

        // Cross 60% down (1490 -> 900, 56.9%): Rsk. Evasion becomes active.
        out.clear();
        crate::game_server::combat::apply_damage_with_stats(
            &rt.world_data,
            &store,
            &mut state,
            char_id as u32,
            char_id as u32,
            590,
            now_ms,
            &mut out,
        );
        assert_eq!(opcodes_of(&out), vec![0x0e, 0x04], "60% crossing: StatusUpdate + UserInfo");
        let at_900 = actor_combat(&state);
        let rsk_delta = at_900.evasion - base_evasion;
        assert!((5.0..=6.0).contains(&rsk_delta), "Rsk Evasion delta {rsk_delta}");
        assert!((at_900.p_atk - base_p_atk).abs() < 1e-6, "30% block still off at 56.9%");

        // Cross 30% down (900 -> 400, 25.3%): Final Frenzy pAtkAdd 129.3.
        out.clear();
        crate::game_server::combat::apply_damage_with_stats(
            &rt.world_data,
            &store,
            &mut state,
            char_id as u32,
            char_id as u32,
            500,
            now_ms,
            &mut out,
        );
        assert_eq!(opcodes_of(&out), vec![0x0e, 0x04]);
        let at_400 = actor_combat(&state);
        assert!(
            (at_400.p_atk - base_p_atk - 129.3).abs() < 1e-6,
            "Final Frenzy pAtkAdd 129.3, got {}",
            at_400.p_atk - base_p_atk
        );
        assert!((5.0..=6.0).contains(&(at_400.evasion - base_evasion)));

        // Regen across 30% upward over 10s drops Final Frenzy, keeps Rsk. Evasion
        // (<60%) and emits self StatusUpdate (with load attrs) + UserInfo.
        // C4 parity: class 0 level 60 HP tick = 7.4*1.49*1.58 = 17.42108 / 3 s,
        // idle x1.1 -> 6.387729 hp/s, so 470 -> 533.877 over 10 s.
        let snap = state.hot_world.get_entity(char_id as u32).unwrap();
        let _ = state.hot_world.set_vitals(
            char_id as u32,
            470.0,
            snap.max_hp,
            snap.mp,
            snap.max_mp,
            snap.cp,
            snap.max_cp,
        );
        let tracked = vec![(1u64, char_id, 470.0f32)];
        out.clear();
        let _ = state.hot_world.step_vitals(10.0, false);
        let rebuilt = refresh_players_after_vitals_step(
            &rt.world_data,
            &store,
            &mut state,
            &tracked,
            &mut out,
        );
        assert_eq!(rebuilt, 1);
        let snap_490 = state.hot_world.get_entity(char_id as u32).unwrap();
        let expected_hp = 470.0 + 10.0 * (7.4 * 1.49 * 1.58 / 3.0) * 1.1;
        assert!(
            (f64::from(snap_490.hp) - expected_hp).abs() < 0.05,
            "regen across 30%: expected {expected_hp}, got {}",
            snap_490.hp
        );
        let at_490 = actor_combat(&state);
        assert!(
            (at_490.p_atk - base_p_atk).abs() < 1e-6,
            "Final Frenzy drops after regen crosses 30% up"
        );
        assert!((5.0..=6.0).contains(&(at_490.evasion - base_evasion)));
        assert_eq!(opcodes_of(&out), vec![0x0e, 0x04], "regen crossing: StatusUpdate + UserInfo");
        let status_body = unframe_opcodes(&out)
            .into_iter()
            .find(|(_, op, _)| *op == 0x0e)
            .map(|(_, _, body)| body)
            .expect("StatusUpdate");
        assert_eq!(
            status_attr_ids(&status_body),
            vec![0x09, 0x0a, 0x0b, 0x0c, 0x21, 0x22, 0x0e, 0x0f],
            "self status update carries vitals plus load"
        );

        // Cross 60% upward (900 -> 1020, 64.5%) via the heal/damage refresh path:
        // Rsk. Evasion drops and only UserInfo is emitted (caller already sent StatusUpdate).
        let snap = state.hot_world.get_entity(char_id as u32).unwrap();
        let _ = state.hot_world.set_vitals(
            char_id as u32,
            1020.0,
            snap.max_hp,
            snap.mp,
            snap.max_mp,
            snap.cp,
            snap.max_cp,
        );
        out.clear();
        let rebuilt = refresh_player_conditional_stats_after_hp_change(
            &rt.world_data,
            &store,
            &mut state,
            1,
            HpRefreshChange {
                old_hp: 900.0,
                new_hp: 1020.0,
                send_status_update: false,
            },
            &mut out,
        );
        assert!(rebuilt);
        let at_1020 = actor_combat(&state);
        assert!((at_1020.evasion - base_evasion).abs() < 1e-6, "Rsk drops above 60%");
        assert!((at_1020.p_atk - base_p_atk).abs() < 1e-6);
        assert_eq!(opcodes_of(&out), vec![0x04], "caller-sends-status path: UserInfo only");
    }

    /// An HP-threshold conditional-stat refresh rebuilds UserInfo + the cached
    /// actor view; it must preserve an active 15 s PvP flag instead of resetting
    /// `pvp_flag` to 0 while `pvp_flag_until_ms` is still in the future.
    #[test]
    fn hp_threshold_refresh_preserves_active_pvp_flag() {
        let (_dir, store, rt, mut state, char_id) = real_data_actor(
            "hp-thresholds-pvp",
            vec![NewItemSpec {
                self_id: 4808,
                name: String::new(),
                amount: 1,
                equipped: true,
                slot: 14,
                class1: 0,
                class2: 0,
            }],
            vec![NewSkillSpec {
                self_id: 239,
                name: String::new(),
                passive: true,
                level: 4,
            }],
            1500.0,
        );
        let now_ms = state.wall_clock.now_ms();
        {
            let session = state.sessions.get_mut(&1).expect("session");
            session.pvp_flag_until_ms = now_ms + 15_000;
            session
                .actor
                .as_mut()
                .expect("actor")
                .pvp_flag = 1;
        }
        let mut out = Vec::new();
        let dealt = crate::game_server::combat::apply_damage_with_stats(
            &rt.world_data,
            &store,
            &mut state,
            char_id as u32,
            char_id as u32,
            590,
            now_ms,
            &mut out,
        );
        assert_eq!(dealt, 590);
        assert_eq!(
            opcodes_of(&out),
            vec![0x0e, 0x04],
            "crossing <=60% while flagged: StatusUpdate + UserInfo"
        );
        let body = last_user_info_body(&out);
        assert_eq!(
            user_info_pvp_flag(&body),
            1,
            "HP-threshold rebuild must keep pvp_flag=1 in UserInfo"
        );
        assert_eq!(
            state.sessions.get(&1).unwrap().actor.as_ref().unwrap().pvp_flag,
            1,
            "cached actor view must keep pvp_flag=1"
        );
        assert!(
            state
                .sessions
                .get(&1)
                .unwrap()
                .pvp_flag_until_ms
                > now_ms,
            "flag timer stays active"
        );

        // Negative control: the same crossing without an active flag emits pvp_flag=0.
        let (_dir2, store2, rt2, mut state2, char_id2) = real_data_actor(
            "hp-thresholds-pvp-off",
            vec![NewItemSpec {
                self_id: 4808,
                name: String::new(),
                amount: 1,
                equipped: true,
                slot: 14,
                class1: 0,
                class2: 0,
            }],
            vec![NewSkillSpec {
                self_id: 239,
                name: String::new(),
                passive: true,
                level: 4,
            }],
            1500.0,
        );
        let now2 = state2.wall_clock.now_ms();
        let mut out2 = Vec::new();
        crate::game_server::combat::apply_damage_with_stats(
            &rt2.world_data,
            &store2,
            &mut state2,
            char_id2 as u32,
            char_id2 as u32,
            590,
            now2,
            &mut out2,
        );
        assert_eq!(opcodes_of(&out2), vec![0x0e, 0x04]);
        assert_eq!(
            user_info_pvp_flag(&last_user_info_body(&out2)),
            0,
            "unflagged crossing emits pvp_flag=0"
        );
    }

    #[test]
    fn extractable_item_consumes_container_and_grants_product_or_empty() {
        // Real data contains 5134 -> 1835,300,100 (Compressed Soulshot Package: No-grade).
        let (_dir, store, rt, mut state, char_id) = real_data_actor(
            "extractable-positive",
            vec![NewItemSpec {
                self_id: 5134,
                name: String::new(),
                amount: 2,
                equipped: false,
                slot: 0,
                class1: 0,
                class2: 0,
            }],
            Vec::new(),
            500.0,
        );
        let box_obj_id = store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .find(|it| it.self_id == 5134)
            .unwrap()
            .id as i32;
        let mut out = Vec::new();
        rt.on_use_item(&mut state, 1, box_obj_id, &mut out);
        assert!(!opcodes_of(&out).contains(&0x25), "should not send ActionFailed");
        let items = store.lock().unwrap().character_by_id(char_id).unwrap().items;
        assert_eq!(
            items.iter().filter(|it| it.self_id == 5134).map(|it| it.amount).sum::<i64>(),
            1,
            "should consume 1 container"
        );
        assert_eq!(
            items.iter().filter(|it| it.self_id == 1835).map(|it| it.amount).sum::<i64>(),
            300,
            "should grant 300 Soulshots"
        );

        // Positive control for empty roll (-1,0,100): consumes 1 cleanly, grants nothing, no crash.
        let (_dir2, store2, mut rt2, mut state2, char_id2) = real_data_actor(
            "extractable-empty",
            vec![NewItemSpec {
                self_id: 6411,
                name: "Test Fish".to_string(),
                amount: 1,
                equipped: false,
                slot: 0,
                class1: 4,
                class2: 0,
            }],
            Vec::new(),
            500.0,
        );
        let mut wd_empty = LoadedWorldData::minimal_builtin();
        wd_empty.extractable_items.insert(
            6411,
            l2_items_core::extractable_items::parse_extractable_csv("6411;-1,0,100\n")
                .into_iter()
                .next()
                .unwrap(),
        );
        rt2.world_data = Arc::new(wd_empty);
        let fish_obj_id = store2
            .lock()
            .unwrap()
            .character_by_id(char_id2)
            .unwrap()
            .items
            .iter()
            .find(|it| it.self_id == 6411)
            .unwrap()
            .id as i32;
        let mut out2 = Vec::new();
        rt2.on_use_item(&mut state2, 1, fish_obj_id, &mut out2);
        assert!(!opcodes_of(&out2).contains(&0x25));
        let items2 = store2.lock().unwrap().character_by_id(char_id2).unwrap().items;
        assert_eq!(items2.iter().filter(|it| it.self_id == 6411).count(), 0);

        // Negative control: unknown non-wearable item (Adena 57) fails without consuming.
        let (_dir3, store3, rt3, mut state3, char_id3) = real_data_actor(
            "extractable-negative",
            vec![NewItemSpec {
                self_id: 57,
                name: "Adena".to_string(),
                amount: 50,
                equipped: false,
                slot: 0,
                class1: 4,
                class2: 4,
            }],
            Vec::new(),
            500.0,
        );
        let adena_obj_id = store3
            .lock()
            .unwrap()
            .character_by_id(char_id3)
            .unwrap()
            .items[0]
            .id as i32;
        let mut out3 = Vec::new();
        rt3.on_use_item(&mut state3, 1, adena_obj_id, &mut out3);
        assert!(opcodes_of(&out3).contains(&0x25), "unknown item must send ActionFailed");
        assert_eq!(
            store3.lock().unwrap().character_by_id(char_id3).unwrap().items[0].amount,
            50
        );

        // Negative controls on real extractable 5134: busy, overweight, and full-inventory
        // must all reject BEFORE consuming or rolling.
        let (_dir4, store4, rt4, mut state4, char_id4) = real_data_actor(
            "extractable-guards",
            vec![NewItemSpec {
                self_id: 5134,
                name: String::new(),
                amount: 1,
                equipped: false,
                slot: 0,
                class1: 0,
                class2: 0,
            }],
            Vec::new(),
            500.0,
        );
        let box4_id = store4
            .lock()
            .unwrap()
            .character_by_id(char_id4)
            .unwrap()
            .items[0]
            .id as i32;
        // Busy (active private store)
        state4.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().private_store_type = 1;
        let mut out4 = Vec::new();
        rt4.on_use_item(&mut state4, 1, box4_id, &mut out4);
        assert!(opcodes_of(&out4).contains(&0x25));
        assert_eq!(store4.lock().unwrap().character_by_id(char_id4).unwrap().items[0].amount, 1);
        state4.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().private_store_type = 0;
        // Overweight (max_load smaller than 300 Soulshots)
        state4.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().max_load = 1.0;
        out4.clear();
        rt4.on_use_item(&mut state4, 1, box4_id, &mut out4);
        assert!(opcodes_of(&out4).contains(&0x25));
        assert_eq!(store4.lock().unwrap().character_by_id(char_id4).unwrap().items[0].amount, 1);
        state4.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().max_load = 999_999.0;
        // Full inventory (80 non-stackable slots used for race 0)
        {
            let mut st = store4.lock().unwrap();
            for _ in 0..80 {
                st.add_item(
                    char_id4,
                    crate::persistence::AddItemSpec {
                        self_id: 2369,
                        name: "Squire's Sword".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap();
            }
        }
        out4.clear();
        rt4.on_use_item(&mut state4, 1, box4_id, &mut out4);
        assert!(opcodes_of(&out4).contains(&0x25));
        assert_eq!(
            store4
                .lock()
                .unwrap()
                .character_by_id(char_id4)
                .unwrap()
                .items
                .iter()
                .filter(|it| it.self_id == 5134)
                .map(|it| it.amount)
                .sum::<i64>(),
            1
        );
    }

    #[test]
    fn consumable_potions_cp_mana_hp_and_paired_ring_swap() {
        let (_dir, store, rt, mut state, char_id) = real_data_actor(
            "potions-and-rings",
            Vec::new(),
            Vec::new(),
            500.0,
        );
        let (hp_pot, unlinked_pots, cp_pot, r1, r2, r3, antidote) = {
            let mut st = store.lock().unwrap();
            let add = |st: &mut WorldStore, sid: u32, name: &str, amount: i64, stack: bool| -> i64 {
                st.add_item(
                    char_id,
                    AddItemSpec {
                        self_id: sid,
                        name: name.to_string(),
                        amount,
                        enchant: 0,
                        slot: 0,
                        stackable: stack,
                    },
                )
                .unwrap()
                .into_iter()
                .find(|it| it.self_id == sid)
                .unwrap()
                .id
            };
            let hp = add(&mut st, 1061, "Healing Potion", 2, true);
            let unlinked = vec![
                (65_u32, add(&mut st, 65, "Red Potion", 2, true)),
                (725_u32, add(&mut st, 725, "Healing Drug", 2, true)),
                (726_u32, add(&mut st, 726, "Mana Drug", 2, true)),
                (727_u32, add(&mut st, 727, "Healing Potion", 2, true)),
                (728_u32, add(&mut st, 728, "Mana Potion", 2, true)),
                (1062_u32, add(&mut st, 1062, "Haste Potion", 2, true)),
            ];
            let cp = add(&mut st, 5591, "CP Potion", 2, true);
            let r1 = add(&mut st, 116, "Ring of Magic", 1, false);
            let r2 = add(&mut st, 875, "Ring of Knowledge", 1, false);
            let r3 = add(&mut st, 876, "Ring of Anguish", 1, false);
            let antidote = add(&mut st, 1831, "Antidote", 2, true);
            (hp, unlinked, cp, r1, r2, r3, antidote)
        };
        let pid = char_id as u32;
        let _ = state.hot_world.set_vitals(pid, 100.0, 500.0, 50.0, 500.0, 10.0, 300.0);

        // HP Potion (1061 -> skill 2032 HoT: 5x3s @ 24 HP, 0ms reuse, 15s duration).
        let now_before_hp = state.wall_clock.now_ms();
        let mut out = Vec::new();
        rt.on_use_item(&mut state, 1, hp_pot as i32, &mut out);
        assert!(opcodes_of(&out).contains(&0x48), "1061 must emit MagicSkillUse 0x48");
        let hot_eff = state.sessions[&1]
            .effects
            .iter()
            .find(|e| e.id == 2032)
            .expect("1061 must attach HoT effect 2032");
        let hot_dur = hot_eff
            .expires_at_ms
            .expect("2032 must set expires_at_ms")
            .saturating_sub(now_before_hp);
        assert!(
            (14_500..=15_500).contains(&hot_dur),
            "2032 canonical duration must be ~15000ms, got {hot_dur}ms"
        );
        let hot_tick = hot_eff.hot.as_ref().expect("2032 must carry HoT ticker");
        assert_eq!(hot_tick.interval_ms, 3000, "2032 canonical interval must be 3000ms");
        assert_eq!(hot_tick.remaining, 5, "2032 canonical tick count must be 5");
        assert!((hot_tick.amount - 24.0).abs() < 1e-6, "2032 canonical tick amount must be 24 HP");
        assert!(!state.sessions[&1].skill_reuse_until.contains_key(&2032), "2032 must have 0ms reuse");
        let hot_expiry = state.sessions[&1]
            .next_effect_expiry_ms
            .expect("1061 HoT must schedule next_effect_expiry_ms");
        assert_eq!(
            store.lock().unwrap().character_by_id(char_id).unwrap().items.iter().find(|i| i.id == hp_pot).unwrap().amount,
            1
        );
        // Verify tick_effects actually expires the consumable HoT once past expiry.
        out.clear();
        super::effects::tick_effects(&rt.world_data, &rt.store, &mut state, hot_expiry + 1, false, &mut out);
        assert!(
            state.sessions[&1].effects.iter().all(|e| e.id != 2032),
            "1061 HoT effect 2032 must expire cleanly via tick_effects"
        );
        assert!(
            state.sessions[&1].next_effect_expiry_ms.is_none(),
            "next_effect_expiry_ms must clear when last consumable effect expires"
        );

        // Antidote (1831 -> skill 2042) cleanses an active poison effect and updates expiry.
        let now_ms = state.wall_clock.now_ms();
        {
            let s = state.sessions.get_mut(&1).unwrap();
            s.effects.push(super::effects::ActiveEffect {
                key: "poison".to_string(),
                id: 4082,
                level: 1,
                name: "Poison".to_string(),
                kind: l2_hot_combat_core::effects::EffectKind::Debuff,
                category: "poison".to_string(),
                stack_family: Some("poison".to_string()),
                stack_order: 1.0,
                dispellable: true,
                toggle: false,
                stats: Vec::new(),
                conditional_stats: Vec::new(),
                bool_stats: Vec::new(),
                dot: None,
                hot: None,
                mana_dot: None,
                mana_hot: None,
                source_id: 0,
                source_playable: false,
                expires_at_ms: Some(now_ms + 30_000),
                sequence: 9999,
            });
            s.next_effect_expiry_ms = super::effects::next_expiry_ms(&s.effects);
        }
        out.clear();
        rt.on_use_item(&mut state, 1, antidote as i32, &mut out);
        assert!(opcodes_of(&out).contains(&0x48), "1831 Antidote must emit MagicSkillUse 0x48");
        assert!(
            state.sessions[&1].effects.iter().all(|e| e.category != "poison"),
            "1831 Antidote must cleanse active poison effect"
        );
        assert!(
            state.sessions[&1].next_effect_expiry_ms.is_none(),
            "next_effect_expiry_ms must clear after Antidote removes the only timed effect"
        );

        // Canonical C4 legacy potions (65, 725, 726, 727, 728, 1062) have no item_skill:
        // using them emits ActionFailed (0x25), preserves MP/effects, and consumes 0 items.
        for (self_id, obj_id) in unlinked_pots {
            out.clear();
            rt.on_use_item(&mut state, 1, obj_id as i32, &mut out);
            assert!(
                opcodes_of(&out).contains(&0x25),
                "unlinked item {self_id} must emit ActionFailed 0x25"
            );
            assert!(
                !opcodes_of(&out).contains(&0x48),
                "unlinked item {self_id} must not emit MagicSkillUse 0x48"
            );
            assert_eq!(
                store.lock().unwrap().character_by_id(char_id).unwrap().items.iter().find(|i| i.id == obj_id).unwrap().amount,
                2,
                "unlinked item {self_id} must not be consumed"
            );
        }
        assert!(
            (state.hot_world.get_entity(pid).unwrap().mp - 50.0).abs() < 0.01,
            "unlinked items must not alter MP"
        );
        assert!(
            state.sessions[&1].effects.is_empty(),
            "unlinked items must not attach effects"
        );

        // CP Potion (5591 -> skill 2166 instant +50 CP): consumes 1, restores CP.
        out.clear();
        rt.on_use_item(&mut state, 1, cp_pot as i32, &mut out);
        assert!(opcodes_of(&out).contains(&0x48), "5591 must emit MagicSkillUse 0x48");
        assert!(opcodes_of(&out).contains(&0x0e), "5591 must emit StatusUpdate 0x0e");
        assert!((state.hot_world.get_entity(pid).unwrap().cp - 60.0).abs() < 0.5);
        assert_eq!(
            store.lock().unwrap().character_by_id(char_id).unwrap().items.iter().find(|i| i.id == cp_pot).unwrap().amount,
            1
        );

        // Paired 3-ring swap alternates R <-> L instead of overwriting the same slot.
        for ring in [r1, r2, r3] {
            out.clear();
            rt.on_use_item(&mut state, 1, ring as i32, &mut out);
        }
        let eq_after_r3 = |st: &WorldStore| -> Vec<u32> {
            let mut ids: Vec<u32> = st
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .filter(|i| i.equipped && matches!(i.slot, SLOT_FINGER_R | SLOT_FINGER_L))
                .map(|i| i.self_id)
                .collect();
            ids.sort_unstable();
            ids
        };
        assert_eq!(eq_after_r3(&store.lock().unwrap()), vec![875, 876]);
        out.clear();
        rt.on_use_item(&mut state, 1, r1 as i32, &mut out);
        assert_eq!(
            eq_after_r3(&store.lock().unwrap()),
            vec![116, 876],
            "re-equipping r1 must alternate slots and displace r2 (875), keeping r3 (876)"
        );
    }

    #[test]
    fn consumable_cleanse_filters_by_abnormal_slot_level_not_raw_level() {
        let (_dir, store, rt, mut state, char_id) = real_data_actor(
            "bandage-slot-level",
            Vec::new(),
            Vec::new(),
            500.0,
        );
        let bandage = store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                AddItemSpec {
                    self_id: 1833,
                    name: "Bandage".to_string(),
                    amount: 1,
                    slot: 0,
                    enchant: 0,
                    stackable: true,
                },
            )
            .unwrap()
            .into_iter()
            .find(|it| it.self_id == 1833)
            .unwrap()
            .id;
        let now_ms = state.wall_clock.now_ms();
        let mk_bleed = |id: u32, level: i32, key: &str, seq: u64| super::effects::ActiveEffect {
            key: key.to_string(),
            id,
            level,
            name: key.to_string(),
            kind: l2_hot_combat_core::effects::EffectKind::Debuff,
            category: "bleed".to_string(),
            stack_family: Some(key.to_string()),
            stack_order: 1.0,
            dispellable: true,
            toggle: false,
            stats: Vec::new(),
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: 0,
            source_playable: false,
            expires_at_ms: Some(now_ms + 20_000),
            sequence: seq,
        };
        {
            let s = state.sessions.get_mut(&1).unwrap();
            // Sting lv13 (max 49) -> abnormal slot level 3 (cured by Bandage max 3).
            s.effects.push(mk_bleed(223, 13, "sting_13", 101));
            // Bleed lv6 (max 6) -> abnormal slot level 6 (kept by Bandage max 3).
            s.effects.push(mk_bleed(96, 6, "bleed_6", 102));
            s.next_effect_expiry_ms = super::effects::next_expiry_ms(&s.effects);
        }
        let mut out = Vec::new();
        rt.on_use_item(&mut state, 1, bandage as i32, &mut out);
        assert!(
            state.sessions[&1].effects.iter().all(|e| e.key != "sting_13"),
            "Bandage (2044, max slot 3) must cure Sting lv13 (slot level 3)"
        );
        assert!(
            state.sessions[&1].effects.iter().any(|e| e.key == "bleed_6"),
            "Bandage (2044, max slot 3) must keep Bleed lv6 (slot level 6)"
        );
    }

    #[test]
    fn consumable_skill_refuses_enemy_debuff_and_allows_self_buff() {
        let (_dir, store, rt, mut state, char_id) = real_data_actor(
            "no-self-debuff",
            Vec::new(),
            Vec::new(),
            500.0,
        );
        let escape_pot = store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                AddItemSpec {
                    self_id: 4677,
                    name: "Potion of Critical Escape".to_string(),
                    amount: 1,
                    slot: 0,
                    enchant: 0,
                    stackable: true,
                },
            )
            .unwrap()
            .into_iter()
            .find(|it| it.self_id == 4677)
            .unwrap()
            .id;
        let haste_pot = store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                AddItemSpec {
                    self_id: 1374,
                    name: "Greater Haste Potion".to_string(),
                    amount: 1,
                    slot: 0,
                    enchant: 0,
                    stackable: true,
                },
            )
            .unwrap()
            .into_iter()
            .find(|it| it.self_id == 1374)
            .unwrap()
            .id;
        // Negative control: enemy-targeted debuff skill 2074 must fail without consuming item or debuffing self.
        let mut out = Vec::new();
        rt.on_use_consumable_skill_item(
            &mut state,
            1,
            char_id,
            escape_pot,
            l2_items_core::item_skills::ItemSkillDef {
                self_id: 4677,
                skill_id: 2074,
                level: 1,
                consume: true,
                handler: None,
                food_for: &[],
                teleport: None,
                npc_id: None,
                summon_type: None,
                grade: None,
            },
            &mut out,
        );
        assert!(
            state.sessions[&1].effects.is_empty(),
            "enemy debuff 2074 must never apply onto player"
        );
        assert_eq!(
            store
                .lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .find(|it| it.id == escape_pot)
                .map(|it| it.amount),
            Some(1),
            "rejected enemy debuff must not consume item 4677"
        );
        // Positive control: Greater Haste Potion (1374 -> 2034) still consumes and buffs self.
        let mut out_ok = Vec::new();
        rt.on_use_item(&mut state, 1, haste_pot as i32, &mut out_ok);
        assert!(
            state.sessions[&1].effects.iter().any(|e| e.id == 2034),
            "self buff potion 1374 (2034) must still apply onto player"
        );
        assert!(
            store
                .lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .all(|it| it.id != haste_pot || it.amount == 0),
            "self buff potion 1374 must be consumed"
        );

        // Live item-skill operate_cond gates (2213 op_alignment, 2177 op_home, 2168 check_level)
        // must reject BEFORE consuming the item.
        let scroll_2213 = store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                AddItemSpec {
                    self_id: 7117,
                    name: "Scroll of Escape: Talking Island".to_string(),
                    amount: 1,
                    slot: 0,
                    enchant: 0,
                    stackable: true,
                },
            )
            .unwrap()
            .into_iter()
            .find(|it| it.self_id == 7117)
            .unwrap()
            .id;
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 500;
        let mut out_2213 = Vec::new();
        rt.on_use_consumable_skill_item(
            &mut state,
            1,
            char_id,
            scroll_2213,
            l2_items_core::item_skills::ItemSkillDef {
                self_id: 7117,
                skill_id: 2213,
                level: 1,
                consume: true,
                handler: None,
                food_for: &[],
                teleport: None,
                npc_id: None,
                summon_type: None,
                grade: None,
            },
            &mut out_2213,
        );
        assert_eq!(
            store
                .lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .find(|it| it.id == scroll_2213)
                .map(|it| it.amount),
            Some(1),
            "chaotic actor must not consume town escape scroll 7117 (2213)"
        );

        // Positive + negative controls for op_alignment (2213), op_home (2177/2178),
        // check_level (2168), op_use_firecracker (2025), and op_wyvern (4289) via real dispatch.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = 25;
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 0;
        let mut out_cond = Vec::new();
        assert!(!super::skill_requirements::reject_item_skill_cond_if_unmet(
            &rt.world_data, &rt.store, &mut state, 1, 2213, 1, &mut out_cond
        ));
        assert!(super::skill_requirements::reject_item_skill_cond_if_unmet(
            &rt.world_data, &rt.store, &mut state, 1, 2177, 1, &mut out_cond
        ));
        assert!(super::skill_requirements::reject_item_skill_cond_if_unmet(
            &rt.world_data, &rt.store, &mut state, 1, 2178, 1, &mut out_cond
        ));
        assert!(super::skill_requirements::reject_item_skill_cond_if_unmet(
            &rt.world_data, &rt.store, &mut state, 1, 2168, 1, &mut out_cond
        ));
        assert!(!super::skill_requirements::reject_item_skill_cond_if_unmet(
            &rt.world_data, &rt.store, &mut state, 1, 2168, 2, &mut out_cond
        ));
        assert!(!super::skill_requirements::reject_item_skill_cond_if_unmet(
            &rt.world_data, &rt.store, &mut state, 1, 2025, 1, &mut out_cond
        ));
        // Real Raid Blessing (5703 -> 2168 lv1) item use on lv25 actor must NOT consume item.
        let charm_ng = store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                AddItemSpec {
                    self_id: 5703,
                    name: "Charm of Luck".to_string(),
                    amount: 1,
                    slot: 0,
                    enchant: 0,
                    stackable: true,
                },
            )
            .unwrap()
            .into_iter()
            .find(|it| it.self_id == 5703)
            .unwrap()
            .id;
        rt.on_use_consumable_skill_item(
            &mut state,
            1,
            char_id,
            charm_ng,
            l2_items_core::item_skills::ItemSkillDef {
                self_id: 5703,
                skill_id: 2168,
                level: 1,
                consume: true,
                handler: None,
                food_for: &[],
                teleport: None,
                npc_id: None,
                summon_type: None,
                grade: None,
            },
            &mut out_cond,
        );
        assert_eq!(
            store
                .lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .find(|it| it.id == charm_ng)
                .map(|it| it.amount),
            Some(1),
            "lv25 actor must not consume lv1-19 Charm of Luck (2168:1)"
        );
        // Real op_wyvern (4289) via active_skill_requirement_failure.
        state.sessions.get_mut(&1).unwrap().known_skills.insert(4289, (1, false));
        assert_eq!(
            super::skill_requirements::active_skill_requirement_failure(
                &rt.world_data, &rt.store, &mut state, 1, 4289
            )
            .as_deref(),
            Some("Can only be used while riding a wyvern.")
        );
        state.sessions.get_mut(&1).unwrap().mount_npc_id = l2_siege_core::rules::WYVERN_NPC_ID;
        assert_eq!(
            super::skill_requirements::active_skill_requirement_failure(
                &rt.world_data, &rt.store, &mut state, 1, 4289
            ),
            None
        );

        // Positive controls for op_home (2177 clan hall, 2178 castle).
        let clan_id = store
            .lock()
            .unwrap()
            .create_clan("HomeTestClan", char_id)
            .unwrap()
            .id;
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = clan_id;
        store
            .lock()
            .unwrap()
            .upsert_clan_hall(&crate::persistence::ClanHallRow {
                hall_id: 21,
                owner_clan_id: clan_id,
                state: 2,
                auction_end_at: 0,
                minimum_bid: 0,
                deposit: 0,
                rent_due_at: 0,
                cost_fail: 0,
                auto_sell_flag: false,
                auto_sell_at: 0,
                last_cancel_at: 0,
                round: 0,
                door_open: false,
                hp_level: 0,
                mp_level: 0,
                exp_level: 0,
                support_level: 0,
                teleport_level: 0,
                item_level: 0,
                service_due_at: 0,
                next_rent_retry_at: 0,
            })
            .expect("seed owned clan hall for 2177 positive control");
        assert!(
            !super::skill_requirements::reject_item_skill_cond_if_unmet(
                &rt.world_data, &rt.store, &mut state, 1, 2177, 1, &mut out_cond
            ),
            "clan owning clan hall 21 must pass op_home (2177)"
        );
        let now_ms = state.epoch_now_ms();
        super::siege::ensure_castles_initialized(&mut state.sim, &store, now_ms);
        state.sim.sieges[0].owner_clan_id = Some(clan_id);
        assert!(
            !super::skill_requirements::reject_item_skill_cond_if_unmet(
                &rt.world_data, &rt.store, &mut state, 1, 2178, 1, &mut out_cond
            ),
            "clan owning castle must pass op_home (2178)"
        );

        // Regression for check_level (2168:1 self-target): must check actor level, NOT session.target_id.
        let spawn_xyz = {
            let s = state.hot_world.get_entity(char_id as u32).unwrap();
            (s.x as i32, s.y as i32, s.z as i32)
        };
        let make_npc = |st: &mut WorldState, lv: i32| -> u32 {
            let oid = st.npc_world.allocate_id();
            let mut tmpl = rt
                .world_data
                .npc_templates
                .values()
                .next()
                .expect("loaded npc template")
                .as_ref()
                .clone();
            tmpl.level = lv;
            st.npc_world.npcs.insert(
                oid,
                super::npc_world::NpcInstance {
                    id: oid,
                    template: Arc::new(tmpl),
                    blueprint: None,
                    head: 0,
                    dead: false,
                    state_run: false,
                    state_attack: false,
                    show_summon_animation: false,
                    combat: None,
                    spoil: None,
                    sown: None,
                    home_x: spawn_xyz.0,
                    home_y: spawn_xyz.1,
                    home_z: spawn_xyz.2,
                },
            );
            oid
        };
        let mob_lv10 = make_npc(&mut state, 10);
        let mob_lv50 = make_npc(&mut state, 50);
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = 70;
        state.sessions.get_mut(&1).unwrap().target_id = Some(mob_lv10 as i32);
        assert!(
            super::skill_requirements::reject_item_skill_cond_if_unmet(
                &rt.world_data, &rt.store, &mut state, 1, 2168, 1, &mut out_cond
            ),
            "lv70 actor targeting lv10 mob must still be rejected on self-targeted 2168:1"
        );
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().level = 10;
        state.sessions.get_mut(&1).unwrap().target_id = Some(mob_lv50 as i32);
        assert!(
            !super::skill_requirements::reject_item_skill_cond_if_unmet(
                &rt.world_data, &rt.store, &mut state, 1, 2168, 1, &mut out_cond
            ),
            "lv10 actor targeting lv50 mob must still be allowed on self-targeted 2168:1"
        );

        // Negative control for op_use_firecracker (2025): loaded multilayer ceiling blocks
        // on_use_consumable_skill_item and preserves the Large Firecracker (6407).
        let rx = l2_geodata_core::region_x_of(spawn_xyz.0);
        let ry = l2_geodata_core::region_y_of(spawn_xyz.1);
        let floor_z = ((spawn_xyz.2 / 8) * 8) as i16;
        let ceil_z = floor_z.saturating_add(160);
        let mut cell = vec![2u8];
        for _ in 0..64 {
            cell.push(2u8);
            for z in [floor_z, ceil_z] {
                let raw = ((((z / 8) as i16) << 4) as u16 & 0xFFF0) | 0x000F;
                cell.extend_from_slice(&raw.to_le_bytes());
            }
        }
        state
            .geodata
            .register_test_region(rx, ry, vec![0i32; 65536], cell)
            .expect("register ceiling test region");
        let firecracker = store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                AddItemSpec {
                    self_id: 6407,
                    name: "Large Firecracker".to_string(),
                    amount: 1,
                    slot: 0,
                    enchant: 0,
                    stackable: true,
                },
            )
            .unwrap()
            .into_iter()
            .find(|it| it.self_id == 6407)
            .unwrap()
            .id;
        let mut out_fc = Vec::new();
        rt.on_use_consumable_skill_item(
            &mut state,
            1,
            char_id,
            firecracker,
            l2_items_core::item_skills::ItemSkillDef {
                self_id: 6407,
                skill_id: 2025,
                level: 1,
                consume: true,
                handler: None,
                food_for: &[],
                teleport: None,
                npc_id: None,
                summon_type: None,
                grade: None,
            },
            &mut out_fc,
        );
        assert_eq!(
            store
                .lock()
                .unwrap()
                .character_by_id(char_id)
                .unwrap()
                .items
                .iter()
                .find(|it| it.id == firecracker)
                .map(|it| it.amount),
            Some(1),
            "indoor ceiling within 300u must reject firecracker 6407 (2025) without consuming it"
        );
    }

    #[test]
    fn cosmetic_potions_and_sp_scroll_update_persisted_character_state() {
        let decode_user_info_appearance = |pkt: &[u8]| -> (i32, i32, i32) {
            let mut r = l2_c4_protocol::wire::PacketReader::new(&pkt[2..]);
            for _ in 0..5 {
                let _ = r.read_d().unwrap();
            }
            let _name = r.read_s().unwrap();
            // race..max_load + 0x28 + paperdoll(16) + paperdoll_oid(16) + p_atk..karma(12) + speeds(8) = 71 ints
            for _ in 0..71 {
                let _ = r.read_d().unwrap();
            }
            // move_mult, atk_spd_mult, radius, size
            for _ in 0..4 {
                let _ = r.read_f().unwrap();
            }
            let hair = r.read_d().unwrap();
            let hair_color = r.read_d().unwrap();
            let face = r.read_d().unwrap();
            (face, hair, hair_color)
        };
        let (_dir, store, rt, mut state, char_id) =
            real_data_actor("cosmetic-sp", Vec::new(), Vec::new(), 500.0);
        // Set initial appearance (male sex=0, face=2, hair=1, hair_color=2).
        store
            .lock()
            .unwrap()
            .update_character_appearance(char_id, Some(2), Some(1), Some(2))
            .unwrap();
        let add_item = |target_char: i64, self_id: u32| -> i64 {
            store
                .lock()
                .unwrap()
                .add_item(
                    target_char,
                    AddItemSpec {
                        self_id,
                        name: format!("Item {self_id}"),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap()
                .into_iter()
                .find(|it| it.self_id == self_id)
                .unwrap()
                .id
        };
        let face_item = add_item(char_id, 5235);
        let color_item = add_item(char_id, 5238);
        let hair_ok_item = add_item(char_id, 5242);
        let hair_female_item = add_item(char_id, 5247);
        let sp_item = add_item(char_id, 5593);

        let mut out = Vec::new();
        // Negative control via real on_use_item: female-only hair style 5 (item 5247) rejected on male char.
        rt.on_use_item(&mut state, 1, hair_female_item as i32, &mut out);
        assert_eq!(store.lock().unwrap().character_by_id(char_id).unwrap().hair, 1);
        assert!(store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .any(|it| it.id == hair_female_item && it.amount == 1));

        // Positive controls via real on_use_item: face=0, hair_color=0, hair=0 persist and appear in UserInfo.
        for obj_id in [face_item, color_item, hair_ok_item] {
            out.clear();
            rt.on_use_item(&mut state, 1, obj_id as i32, &mut out);
        }
        let after = store.lock().unwrap().character_by_id(char_id).unwrap();
        assert_eq!((after.face, after.hair, after.hair_color), (0, 0, 0));
        let ui_pkt = out
            .iter()
            .rev()
            .find_map(|c| match c {
                OutboundCmd::Send(1, b) if b.len() > 2 && b[2] == 0x04 => Some(b),
                _ => None,
            })
            .expect("UserInfo emitted after cosmetic use");
        assert_eq!(decode_user_info_appearance(ui_pkt), (0, 0, 0));

        // Female positive controls: hair styles 5 (5247) and 6 (5248) succeed for sex == 1.
        let female_id = {
            let mut st = store.lock().unwrap();
            let spawn = rt.world_data.default_spawn_for_class(0);
            st.create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "FemaleHair".to_string(),
                class_id: 0,
                race: 0,
                sex: 1,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 60,
                hp: 500.0,
                max_hp: 500.0,
                mp: 400.0,
                max_mp: 400.0,
                cp: 50.0,
                max_cp: 50.0,
                loc_x: spawn.loc_x,
                loc_y: spawn.loc_y,
                loc_z: spawn.loc_z,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap()
            .id
        };
        let f_ch = store.lock().unwrap().character_by_id(female_id).unwrap();
        let mut fs = ConnSession::new([0u8; 8]);
        fs.phase = ConnPhase::InWorld;
        fs.username = Some(f_ch.username.clone());
        fs.selected_char_id = Some(f_ch.id);
        let (_, f_view, f_mhp, f_mmp, f_mcp) = build_user_info_and_view_with_effects(
            &f_ch,
            &rt.world_data,
            0,
            true,
            0,
            false,
            &l2_hot_combat_core::EffectStatModifiers::default(),
            0,
            false,
        );
        fs.actor = Some(f_view);
        state.sessions.insert(2, fs);
        state.char_to_conn.insert(female_id, 2);
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: female_id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: f_mhp as f32,
            max_hp: f_mhp as f32,
            mp: f_mmp as f32,
            max_mp: f_mmp as f32,
            cp: f_mcp as f32,
            max_cp: f_mcp as f32,
            hp_regen: 2.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: f_ch.loc_x as f32,
            y: f_ch.loc_y as f32,
            z: f_ch.loc_z as f32,
            move_speed: 115.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        let f_hair5 = add_item(female_id, 5247);
        let f_hair6 = add_item(female_id, 5248);
        for (obj_id, want_hair) in [(f_hair5, 5), (f_hair6, 6)] {
            out.clear();
            rt.on_use_item(&mut state, 2, obj_id as i32, &mut out);
            assert_eq!(store.lock().unwrap().character_by_id(female_id).unwrap().hair, want_hair);
            let f_ui = out
                .iter()
                .rev()
                .find_map(|c| match c {
                    OutboundCmd::Send(2, b) if b.len() > 2 && b[2] == 0x04 => Some(b),
                    _ => None,
                })
                .expect("female UserInfo emitted");
            assert_eq!(decode_user_info_appearance(f_ui).1, want_hair);
        }

        // SP scroll (5593 -> 2167 power 500) via real on_use_item grants +500 SP and consumes item.
        let sp_before = after.sp;
        out.clear();
        rt.on_use_item(&mut state, 1, sp_item as i32, &mut out);
        let after_sp = store.lock().unwrap().character_by_id(char_id).unwrap();
        assert_eq!(after_sp.sp, sp_before + 500);
        assert!(after_sp.items.iter().all(|it| it.id != sp_item || it.amount == 0));

        // Direct atomic transaction rollback controls: missing item_id rolls back cleanly.
        let sp_before_fail = after_sp.sp;
        let sp_fail_res = store
            .lock()
            .unwrap()
            .consume_item_and_grant_sp(char_id, 999_999_999, true, 500.0);
        assert!(sp_fail_res.is_err(), "missing SP scroll must fail atomically");
        assert_eq!(
            store.lock().unwrap().character_by_id(char_id).unwrap().sp,
            sp_before_fail,
            "failed SP scroll tx must roll back SP"
        );
        let app_before_fail = {
            let c = store.lock().unwrap().character_by_id(char_id).unwrap();
            (c.face, c.hair, c.hair_color)
        };
        let app_fail_res = store
            .lock()
            .unwrap()
            .consume_item_and_update_appearance(char_id, 999_999_999, true, Some(2), Some(3), Some(1));
        assert!(app_fail_res.is_err(), "missing cosmetic potion must fail atomically");
        let app_after_fail = {
            let c = store.lock().unwrap().character_by_id(char_id).unwrap();
            (c.face, c.hair, c.hair_color)
        };
        assert_eq!(app_after_fail, app_before_fail, "failed cosmetic tx must roll back appearance");

        // Negative control: Charm of Luck No-Grade (5703 -> 2168:1, lv 1..=19) rejected on lv 60 player.
        let charm_ng = add_item(char_id, 5703);
        out.clear();
        rt.on_use_item(&mut state, 1, charm_ng as i32, &mut out);
        assert!(store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .any(|it| it.id == charm_ng && it.amount == 1));
    }

    #[test]
    fn scroll_teleport_via_on_use_item_moves_player_to_exact_coords() {
        let (_dir, store, rt, mut state, char_id) =
            real_data_actor("scroll-tp", Vec::new(), Vec::new(), 500.0);
        let scroll_giran = store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                AddItemSpec {
                    self_id: 7126, // Scroll of Escape: Giran (2213:10)
                    name: "Scroll of Escape: Giran".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap()
            .into_iter()
            .find(|it| it.self_id == 7126)
            .unwrap()
            .id;

        // Negative control: seated player cannot use Escape Scroll and keeps the item.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().seated = true;
        let mut out = Vec::new();
        rt.on_use_item(&mut state, 1, scroll_giran as i32, &mut out);
        assert!(state.sessions[&1].combat.active_cast.is_none());
        assert!(store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .any(|it| it.id == scroll_giran && it.amount == 1));

        // Positive control: standing player casts 2213:10 via UseItem -> lands at Giran coords.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().seated = false;
        out.clear();
        rt.on_use_item(&mut state, 1, scroll_giran as i32, &mut out);
        let land_at = state.sessions[&1]
            .combat
            .active_cast
            .as_ref()
            .expect("UseItem must start recall cast for skillCoords scroll 7126")
            .land_at_ms;
        super::super::combat::tick_combat(&rt.world_data, &rt.store, &mut state, land_at, &mut out);
        let snap = state.hot_world.get_entity(char_id as u32).unwrap();
        assert_eq!(
            (snap.x.round() as i32, snap.y.round() as i32, snap.z.round() as i32),
            (83_378, 147_999, -3_400)
        );
        assert!(store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .all(|it| it.id != scroll_giran || it.amount == 0));
    }

    #[test]
    fn enter_world_applies_extra_inventory_332_without_1372() {
        let (_dir, store, rt, mut state, char_id) = real_data_actor(
            "enter-332",
            Vec::new(),
            vec![NewSkillSpec {
                self_id: crate::warehouse_limits::EXTRA_INVENTORY_SKILL_ID as u32,
                name: "Extra Inventory".to_string(),
                level: 1,
                passive: true,
            }],
            500.0,
        );
        // Reset session to pre-EnterWorld state and invoke real on_enter_world.
        let ch = store.lock().unwrap().character_by_id(char_id).unwrap();
        let mut s = ConnSession::new([0u8; 8]);
        s.phase = ConnPhase::Lobby;
        s.username = Some(ch.username.clone());
        s.selected_char_id = Some(ch.id);
        state.sessions.insert(1, s);
        let mut out = Vec::new();
        rt.on_enter_world(&mut state, 1, &mut out);
        assert_eq!(
            state.sessions[&1].actor.as_ref().unwrap().expand_inventory_level,
            1
        );
        let storage_pkt = out
            .iter()
            .find_map(|c| match c {
                OutboundCmd::Send(1, b)
                    if b.len() >= 9 && b[2] == 0xfe && b[3] == 0x2e && b[4] == 0x00 =>
                {
                    Some(b)
                }
                _ => None,
            })
            .expect("ExStorageMaxCount packet");
        let mut r = l2_c4_protocol::wire::PacketReader::new_from_offset(&storage_pkt[5..], 0);
        let inv_limit = r.read_d().unwrap();
        assert_eq!(inv_limit, 86);
    }

    fn test_castle_state(id: u32, name: &str, owner_clan_id: Option<i64>) -> super::super::siege::CastleState {
        super::super::siege::CastleState {
            id,
            name: name.to_string(),
            starts_at: 0,
            ends_at: 0,
            active: false,
            owner_clan_id,
            attacker_clan_id: None,
            tax_percent: 0,
            treasury: 0,
            registrations: Vec::new(),
            score: 0.0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            interval_ms: 86_400_000,
            lead_ms: 3_600_000,
            duration_ms: 7_200_000,
            route: None,
            route_requested: false,
        }
    }

    #[test]
    fn castle_regalia_id_boundaries_and_rule_match_c4() {
        // Outside 6834..=6841 (non-regalia): always allowed.
        assert_eq!(castle_circlet_castle_id(6833), None);
        assert_eq!(castle_circlet_castle_id(6842), None);
        assert!(castle_regalia_equip_allowed(6833, None, false));
        assert!(castle_regalia_equip_allowed(6842, None, false));

        // Exact circlet -> castle mapping (6834..=6840).
        let mapping = [
            (6838, 1), // Gludio
            (6835, 2), // Dion
            (6839, 3), // Giran
            (6837, 4), // Oren
            (6840, 5), // Aden
            (6834, 6), // Innadril
            (6836, 7), // Goddard
        ];
        for (item_id, castle_id) in mapping {
            assert_eq!(castle_circlet_castle_id(item_id), Some(castle_id));
            assert!(!castle_regalia_equip_allowed(item_id, None, false));
            assert!(!castle_regalia_equip_allowed(item_id, Some(0), true));
            assert!(castle_regalia_equip_allowed(item_id, Some(castle_id), false));
            let wrong = if castle_id == 7 { 1 } else { castle_id + 1 };
            assert!(!castle_regalia_equip_allowed(item_id, Some(wrong), true));
        }

        // Lord's Crown (6841): leader of owning clan only.
        assert_eq!(castle_circlet_castle_id(LORDS_CROWN_ITEM_ID), None);
        assert!(!castle_regalia_equip_allowed(LORDS_CROWN_ITEM_ID, None, true));
        assert!(!castle_regalia_equip_allowed(LORDS_CROWN_ITEM_ID, Some(0), true));
        assert!(!castle_regalia_equip_allowed(LORDS_CROWN_ITEM_ID, Some(1), false));
        assert!(castle_regalia_equip_allowed(LORDS_CROWN_ITEM_ID, Some(1), true));
    }

    #[test]
    fn castle_regalia_equip_unequip_and_castle_loss_enforce_ownership() {
        let mk_item = |self_id: u32, name: &str| NewItemSpec {
            self_id,
            name: name.to_string(),
            amount: 1,
            equipped: false,
            slot: 16,
            class1: 1,
            class2: 1,
        };
        let (_dir, store, rt, mut state, leader_id) = real_data_actor(
            "castle-regalia",
            vec![
                mk_item(6838, "Circlet of Gludio"),
                mk_item(6839, "Circlet of Giran"),
                mk_item(6841, "The Lord's Crown"),
            ],
            Vec::new(),
            500.0,
        );
        let (member_id, other_leader_id, clan_a_id, clan_b_id) = {
            let mut st = store.lock().unwrap();
            let spawn = rt.world_data.default_spawn_for_class(0);
            st.ensure_account("headless_2", "").unwrap();
            st.ensure_account("headless_3", "").unwrap();
            let mk_char = |user: &str, name: &str| NewCharacterSpec {
                username: user.to_string(),
                name: name.to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 40,
                hp: 500.0,
                max_hp: 500.0,
                mp: 400.0,
                max_mp: 400.0,
                cp: 50.0,
                max_cp: 50.0,
                loc_x: spawn.loc_x,
                loc_y: spawn.loc_y,
                loc_z: spawn.loc_z,
                starter_items: vec![
                    mk_item(6838, "Circlet of Gludio"),
                    mk_item(6839, "Circlet of Giran"),
                    mk_item(6841, "The Lord's Crown"),
                ],
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            };
            let member = st.create_character(mk_char("headless_2", "ClanMember")).unwrap();
            let other = st.create_character(mk_char("headless_3", "OtherLord")).unwrap();
            let clan_a = st.create_clan("GludioHolders", leader_id).unwrap();
            assert_eq!(st.add_clan_member(member.id, clan_a.id, 0).unwrap(), true);
            let clan_b = st.create_clan("NoCastleClan", other.id).unwrap();
            (member.id, other.id, clan_a.id, clan_b.id)
        };
        let attach_session = |state: &mut WorldState, conn_id: u64, cid: i64| {
            let ch = store.lock().unwrap().character_by_id(cid).unwrap();
            let mut s = ConnSession::new([0u8; 8]);
            s.phase = ConnPhase::InWorld;
            s.username = Some(ch.username.clone());
            s.selected_char_id = Some(ch.id);
            let (_, view, max_hp, max_mp, max_cp) = build_user_info_and_view_with_effects(
                &ch,
                &rt.world_data,
                0,
                true,
                0,
                false,
                &l2_hot_combat_core::EffectStatModifiers::default(),
                0,
                false,
            );
            s.actor = Some(view);
            state.sessions.insert(conn_id, s);
            state.char_to_conn.insert(ch.id, conn_id);
            let _ = state.hot_world.upsert_entity(EntitySpec {
                entity_id: ch.id as u32,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: max_hp as f32,
                max_hp: max_hp as f32,
                mp: max_mp as f32,
                max_mp: max_mp as f32,
                cp: max_cp as f32,
                max_cp: max_cp as f32,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: ch.loc_x as f32,
                y: ch.loc_y as f32,
                z: ch.loc_z as f32,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            });
        };
        attach_session(&mut state, 2, member_id);
        attach_session(&mut state, 3, other_leader_id);

        let item_id = |cid: i64, self_id: u32| -> i64 {
            store
                .lock()
                .unwrap()
                .character_by_id(cid)
                .unwrap()
                .items
                .into_iter()
                .find(|it| it.self_id == self_id)
                .unwrap()
                .id
        };
        let is_equipped = |cid: i64, self_id: u32| -> bool {
            store
                .lock()
                .unwrap()
                .character_by_id(cid)
                .unwrap()
                .items
                .into_iter()
                .find(|it| it.self_id == self_id)
                .unwrap()
                .equipped
        };

        state.sim.sieges.push(test_castle_state(1, "Gludio", Some(clan_a_id)));
        state.sim.sieges.push(test_castle_state(3, "Giran", None));

        let mut out = Vec::new();
        // Non-owner clan leader (owns no castle) refused circlet and Lord's Crown.
        rt.on_use_item(&mut state, 3, item_id(other_leader_id, 6838) as i32, &mut out);
        assert!(!is_equipped(other_leader_id, 6838));
        rt.on_use_item(&mut state, 3, item_id(other_leader_id, 6841) as i32, &mut out);
        assert!(!is_equipped(other_leader_id, 6841));
        assert!(unframe_opcodes(&out).iter().all(|(c, op, _)| *c != 3 || *op == 0x25));

        // Clanless check via production helper.
        assert!(!can_equip_castle_regalia(&state, &store.lock().unwrap(), leader_id, 0, 6838));
        assert!(!can_equip_castle_regalia(&state, &store.lock().unwrap(), leader_id, 0, 6841));
        assert!(!can_equip_castle_regalia(&state, &store.lock().unwrap(), other_leader_id, clan_b_id, 6838));

        // Owning clan non-leader member: refused Lord's Crown & wrong-castle circlet, allowed Gludio circlet.
        out.clear();
        rt.on_use_item(&mut state, 2, item_id(member_id, 6841) as i32, &mut out);
        assert!(!is_equipped(member_id, 6841));
        rt.on_use_item(&mut state, 2, item_id(member_id, 6839) as i32, &mut out);
        assert!(!is_equipped(member_id, 6839));
        out.clear();
        rt.on_use_item(&mut state, 2, item_id(member_id, 6838) as i32, &mut out);
        assert!(is_equipped(member_id, 6838));

        // Castle Lord (leader of owning clan): allowed Lord's Crown (and Gludio circlet).
        out.clear();
        rt.on_use_item(&mut state, 1, item_id(leader_id, 6841) as i32, &mut out);
        assert!(is_equipped(leader_id, 6841));

        // Give clan_b Giran (3) and equip Giran circlet on other_leader to ensure Gludio loss never strips Giran.
        state.sim.sieges[1].owner_clan_id = Some(clan_b_id);
        out.clear();
        rt.on_use_item(&mut state, 3, item_id(other_leader_id, 6839) as i32, &mut out);
        assert!(is_equipped(other_leader_id, 6839));

        // Castle-loss unequip helper always refreshes equipment/stats and emits
        // UserInfo (0x04), CharInfo (0x03) to neighbors, and ItemsList (0x1b).
        let spectator_id = {
            let mut st = store.lock().unwrap();
            st.ensure_account("headless_4", "").unwrap();
            let spawn = rt.world_data.default_spawn_for_class(0);
            st.create_character(NewCharacterSpec {
                username: "headless_4".to_string(),
                name: "RegSpectator".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 40,
                hp: 500.0,
                max_hp: 500.0,
                mp: 400.0,
                max_mp: 400.0,
                cp: 50.0,
                max_cp: 50.0,
                loc_x: spawn.loc_x,
                loc_y: spawn.loc_y,
                loc_z: spawn.loc_z,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap()
            .id
        };
        attach_session(&mut state, 4, spectator_id);
        state.sessions.get_mut(&1).unwrap().known_actors.insert(spectator_id);
        state.sessions.get_mut(&2).unwrap().known_actors.insert(spectator_id);

        state.sim.sieges[0].owner_clan_id = Some(clan_b_id);
        out.clear();
        let removed = unequip_castle_regalia_for_castle_loss(
            &rt.world_data,
            &store,
            &mut state,
            1,
            clan_a_id,
            &mut out,
        );
        assert_eq!(removed, 2);
        assert!(!is_equipped(leader_id, 6841));
        assert!(!is_equipped(member_id, 6838));
        assert!(is_equipped(other_leader_id, 6839));
        let loss_frames = unframe_opcodes(&out);
        assert!(loss_frames.iter().any(|(c, op, _)| *c == 1 && *op == 0x04), "leader must receive UserInfo (0x04)");
        assert!(loss_frames.iter().any(|(c, op, _)| *c == 2 && *op == 0x04), "member must receive UserInfo (0x04)");
        assert!(loss_frames.iter().any(|(c, op, _)| *c == 4 && *op == 0x03), "neighbor must receive CharInfo (0x03)");
        assert!(loss_frames.iter().any(|(c, op, _)| *c == 1 && *op == 0x1b), "leader must receive ItemsList (0x1b)");
        assert!(loss_frames.iter().any(|(c, op, _)| *c == 2 && *op == 0x1b), "member must receive ItemsList (0x1b)");
        assert!(state.sessions[&1].actor.as_ref().unwrap().paperdoll.iter().all(|s| s.self_id != 6841));
        assert!(state.sessions[&2].actor.as_ref().unwrap().paperdoll.iter().all(|s| s.self_id != 6838));

        // Re-equip while owned, lose castle, then verify manual unequip via on_use_item still succeeds;
        // also verify unequip helper handles offline members and login revalidation strips stale regalia.
        state.sim.sieges[0].owner_clan_id = Some(clan_a_id);
        rt.on_use_item(&mut state, 1, item_id(leader_id, 6841) as i32, &mut out);
        assert!(is_equipped(leader_id, 6841));
        state.sim.sieges[0].owner_clan_id = None;
        rt.on_use_item(&mut state, 1, item_id(leader_id, 6841) as i32, &mut out);
        assert!(!is_equipped(leader_id, 6841));

        // Offline clan-leader transfer while wearing Crown: enter_world strips Crown on login.
        state.sim.sieges[0].owner_clan_id = Some(clan_a_id);
        rt.on_use_item(&mut state, 1, item_id(leader_id, 6841) as i32, &mut out);
        assert!(is_equipped(leader_id, 6841));
        state.char_to_conn.remove(&leader_id);
        state.sessions.remove(&1);
        store
            .lock()
            .unwrap()
            .transfer_clan_leader_atomic(clan_a_id, leader_id, member_id)
            .unwrap()
            .expect("offline leader transfer succeeds");
        let mut lobby = ConnSession::new([0u8; 8]);
        lobby.phase = ConnPhase::Lobby;
        lobby.username = Some("headless_1".to_string());
        lobby.selected_char_id = Some(leader_id);
        state.sessions.insert(10, lobby);
        out.clear();
        rt.on_enter_world(&mut state, 10, &mut out);
        assert!(!is_equipped(leader_id, 6841), "enter_world must strip Crown after offline leader transfer");

        // Offline member before castle loss: stripped by unequip_castle_regalia_for_castle_loss.
        rt.on_use_item(&mut state, 2, item_id(member_id, 6838) as i32, &mut out);
        assert!(is_equipped(member_id, 6838));
        state.char_to_conn.remove(&member_id);
        state.sessions.remove(&2);
        state.sim.sieges[0].owner_clan_id = None;
        out.clear();
        assert_eq!(
            unequip_castle_regalia_for_castle_loss(
                &rt.world_data,
                &store,
                &mut state,
                1,
                clan_a_id,
                &mut out
            ),
            1
        );
        assert!(!is_equipped(member_id, 6838));
    }
}
