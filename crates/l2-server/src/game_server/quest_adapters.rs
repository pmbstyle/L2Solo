//! Native host adapters for the non-declarative C4 quest families in `l2-quest-core`:
//! - `scripted` (66 active starter, traveler, pet-ticket, formal-wear, and 1st-profession quests)
//! - `mid_quest` (17 active mid/high quests including Q350, Q419 Wolf Quiz, Q422 Sin Eater, Q635 Rift)
//! - `second_prof` (25 active 2nd-profession trials Q211-Q233 plus Q420/Q421 Little Wing)
//! - `recipe_contract` (7 active high-grade recipe field contracts Q1007-Q1013)
//! - `third_profession` (Q1001 Third Profession Field Trial)

use std::collections::BTreeMap;
use std::sync::{Arc, Mutex, OnceLock};

use l2_c4_protocol::game_responses::{encode_play_sound, encode_radar_control};
use l2_quest_core::declarative::{ActorContext, QuestOutcome, QuestStatus, QuestStepSpec};
use l2_quest_core::json::{parse_json, JsonValue};
use l2_quest_core::mid_quest::{self, MidEventNpcs, MidQuestAction, MidQuestContext, MidQuestMeta};
use l2_quest_core::recipe_contract::{
    self, ContractContext, ContractDef, ContractHunt, ContractPool, NextContractRef,
};
use l2_quest_core::recipe_quests_a;
use l2_quest_core::recipe_quests_s::{self, RecipeQuestSMeta};
use l2_quest_core::registry::disabled_reason;
use l2_quest_core::scripted::{self, QuestAction, ScriptedContext, ScriptedMeta, TakeFail};
use l2_quest_core::second_prof::{self, SecondProfAction, SecondProfContext, SecondProfMeta};
use l2_quest_core::third_profession::{self, TrialContext, TrialEventOutcome};
use l2_world_data::ADENA_ITEM_ID;

use crate::data_loader::LoadedWorldData;
use crate::persistence::{
    AddItemSpec, CharacterQuestRecord, NoblesseGrantSpec, PetDataRecord, QuestStepExtras,
    WorldStore,
};

use super::admin::{refresh_character_class_skills, TEMPLE_PRIEST_IDS};
use super::npc_world::{clear_quest_spawns_for_owner, spawn_quest_npc};
use super::olympiad;
use super::quests::{
    apply_step_and_notify, apply_step_with_extras_and_notify, build_actor_context,
    effective_quest_adena_rate, quest_cond, quest_record, QuestHandler, WorldNameLookup,
    MAX_RETALK_DEPTH,
};
use super::summon::{persist_pet_state, unsummon_by_id_with_store};
use super::teleport::teleport_to_with_deps;
use super::{queue_send, GameRuntime, OutboundCmd, WorldState};

const DEFAULT_QUEST_SPAWN_DESPAWN_MS: u64 = 600_000;
const WOLF_COLLAR_ITEM_ID: u32 = 2375;
const WOLF_NPC_ID: u32 = 12077;
const HATCHLING_TO_STRIDER: &[(u32, u32, u32)] = &[
    // (hatchling_item, strider_bugle, strider_npc)
    (3500, 4422, 12526),
    (3501, 4423, 12527),
    (3502, 4424, 12528),
];
const HATCHLING_NPC_IDS: &[u32] = &[12311, 12312, 12313];
const RECIPE_QUEST_CATALOG_JSON: &str =
    include_str!("../../../../data/Recipes/c4_high_grade_recipe_quests.json");

#[derive(Clone, Copy, Debug)]
pub(super) struct QuestHookTarget {
    pub npc_object_id: Option<u32>,
    pub source_id: Option<u32>,
    pub damage: i32,
    pub skill_id: i32,
    pub is_party_credit: bool,
}

impl QuestHookTarget {
    pub(super) const fn none() -> Self {
        Self {
            npc_object_id: None,
            source_id: None,
            damage: 0,
            skill_id: 0,
            is_party_credit: false,
        }
    }
}

pub(super) fn build_family_handlers() -> Vec<Box<dyn QuestHandler>> {
    let mut handlers: Vec<Box<dyn QuestHandler>> = Vec::new();
    for id in scripted::all_ids() {
        if disabled_reason(id).is_some() {
            continue;
        }
        if let Some(h) = ScriptedQuestHandler::new(id) {
            handlers.push(Box::new(h));
        }
    }
    for id in mid_quest::all_ids() {
        if disabled_reason(id).is_some() {
            continue;
        }
        if let Some(h) = MidQuestHandler::new(id) {
            handlers.push(Box::new(h));
        }
    }
    for id in second_prof::all_ids() {
        if disabled_reason(id).is_some() {
            continue;
        }
        if let Some(h) = SecondProfQuestHandler::new(id) {
            handlers.push(Box::new(h));
        }
    }
    for &id in recipe_quests_a::IDS {
        if disabled_reason(id).is_some() {
            continue;
        }
        if let Some(h) = RecipeQuestAHandler::new(id) {
            handlers.push(Box::new(h));
        }
    }
    for def in recipe_contract_defs() {
        if disabled_reason(def.id).is_some() {
            continue;
        }
        handlers.push(Box::new(RecipeContractHandler::new(def.clone())));
    }
    for id in recipe_quests_s::all_ids() {
        if disabled_reason(*id).is_some() {
            continue;
        }
        if let Some(h) = RecipeQuestSHandler::new(*id) {
            handlers.push(Box::new(h));
        }
    }
    if disabled_reason(third_profession::QUEST_ID).is_none() {
        handlers.push(Box::new(ThirdProfessionHandler::new()));
    }
    handlers
}

fn parse_int_vars(vars: &BTreeMap<String, String>) -> BTreeMap<String, i32> {
    let mut out = BTreeMap::new();
    for (k, v) in vars {
        if let Ok(n) = v.trim().parse::<f64>() {
            if n.is_finite() {
                out.insert(k.clone(), n as i32);
            }
        }
    }
    out
}

fn parse_kills_u32(raw: Option<&str>) -> Vec<u32> {
    let Some(s) = raw else {
        return Vec::new();
    };
    let trimmed = s.trim();
    let inner = trimmed
        .strip_prefix('[')
        .and_then(|t| t.strip_suffix(']'))
        .unwrap_or(trimmed);
    if inner.trim().is_empty() {
        return Vec::new();
    }
    inner
        .split(',')
        .map(|part| part.trim().parse::<u32>().unwrap_or(0))
        .collect()
}

fn equipped_weapon_self_id(
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    conn_id: u64,
    char_id: i64,
) -> i32 {
    if let Some(wid) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .map(|a| a.equipped_weapon_self_id())
    {
        return wid as i32;
    }
    let Ok(st) = store.lock() else {
        return 0;
    };
    let Some(ch) = st.character_by_id(char_id) else {
        return 0;
    };
    // Match `PlayerActorView::equipped_weapon_self_id`: right-hand or two-handed slot.
    ch.items
        .iter()
        .find(|it| it.equipped && it.amount > 0 && (it.slot == 128 || it.slot == 16384))
        .map(|it| it.self_id as i32)
        .unwrap_or(0)
}

fn actor_pk_count(store: &Arc<Mutex<WorldStore>>, char_id: i64) -> i32 {
    store
        .lock()
        .ok()
        .and_then(|st| st.character_by_id(char_id).map(|c| c.pk))
        .unwrap_or(0)
}

fn actor_coords(state: &WorldState, char_id: i64) -> [i32; 3] {
    state
        .hot_world
        .get_entity(char_id as u32)
        .map(|s| [s.x as i32, s.y as i32, s.z as i32])
        .unwrap_or([0, 0, 0])
}

fn find_nearby_talk_npc_coords(state: &WorldState, conn_id: u64, fallback_char_id: i64) -> [i32; 3] {
    if let Some(talk) = state.sessions.get(&conn_id).and_then(|s| s.active_npc_talk.as_ref()) {
        if let Some(snap) = state.hot_world.get_entity(talk.object_id) {
            return [snap.x as i32, snap.y as i32, snap.z as i32];
        }
    }
    actor_coords(state, fallback_char_id)
}

fn sin_eater_status(store: &Arc<Mutex<WorldStore>>, state: &WorldState, char_id: i64) -> (i32, bool) {
    if let Some(sid) = state.npc_world.active_summon_for_owner(char_id) {
        if let (Some(s), Some(npc)) = (
            state.npc_world.summons.get(&sid),
            state.npc_world.npcs.get(&sid),
        ) {
            if npc.template.self_id == 12564 && !s.pet_dead {
                return (s.pet_level, true);
            }
        }
    }
    let Ok(st) = store.lock() else {
        return (0, false);
    };
    let Some(ch) = st.character_by_id(char_id) else {
        return (0, false);
    };
    for it in &ch.items {
        if it.self_id == 4425 && it.amount > 0 {
            if let Ok(Some(pd)) = st.load_pet_data(it.id) {
                return (pd.level, false);
            }
        }
    }
    (0, false)
}

fn hatchling_status(
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    char_id: i64,
    owner_coords: [i32; 3],
) -> (bool, i64) {
    let Some(sid) = state.npc_world.active_summon_for_owner(char_id) else {
        return (false, 0);
    };
    let (Some(summon), Some(npc)) = (
        state.npc_world.summons.get(&sid),
        state.npc_world.npcs.get(&sid),
    ) else {
        return (false, 0);
    };
    if !summon.is_pet
        || summon.pet_dead
        || summon.pet_level < 55
        || !HATCHLING_NPC_IDS.contains(&npc.template.self_id)
    {
        return (false, 0);
    }
    let Some(ctrl_id) = summon.control_item_id else {
        return (false, 0);
    };
    let dist_ok = state.hot_world.get_entity(sid).is_some_and(|s| {
        let dx = f64::from(s.x as i32 - owner_coords[0]);
        let dy = f64::from(s.y as i32 - owner_coords[1]);
        dx * dx + dy * dy <= 600.0 * 600.0
    });
    if !dist_ok {
        return (false, ctrl_id);
    }
    let has_item = store
        .lock()
        .ok()
        .and_then(|st| {
            st.character_by_id(char_id).map(|ch| {
                ch.items
                    .iter()
                    .any(|it| it.id == ctrl_id && it.amount > 0 && (3500..=3502).contains(&it.self_id))
            })
        })
        .unwrap_or(false);
    (has_item, ctrl_id)
}

fn step_with_vars(
    status: QuestStatus,
    variables: BTreeMap<String, String>,
    takes: Vec<(i32, i64)>,
    gives: Vec<(i32, i64)>,
    exp: i64,
    sp: i64,
) -> QuestStepSpec {
    QuestStepSpec {
        takes,
        gives,
        exp,
        sp,
        status,
        variables,
        beginner_received: None,
    }
}

fn actor_or_class_max_load(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    conn_id: u64,
    char_id: i64,
) -> f64 {
    if let Some(load) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.max_load))
        .filter(|l| l.is_finite() && *l > 0.0)
    {
        return load;
    }
    let class_id = store
        .lock()
        .ok()
        .and_then(|st| st.character_by_id(char_id).map(|c| c.class_id))
        .unwrap_or(0);
    world_data.max_load_for(class_id.max(0) as u32)
}

fn unequipped_count(store: &Arc<Mutex<WorldStore>>, char_id: i64, item_id: i32) -> i64 {
    let Ok(st) = store.lock() else {
        return 0;
    };
    let Some(ch) = st.character_by_id(char_id) else {
        return 0;
    };
    ch.items
        .iter()
        .filter(|it| !it.equipped && it.amount > 0 && it.self_id as i32 == item_id)
        .map(|it| it.amount)
        .sum()
}

fn apply_direct_step_silent(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    quest_id: i32,
    takes: &[(i32, i64)],
    gives: &[(i32, i64)],
    next_status: QuestStatus,
    next_vars: BTreeMap<String, String>,
    exp: i64,
    sp: i64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let expected = state
        .sessions
        .get(&conn_id)
        .and_then(|s| quest_record(&s.quest_states, quest_id).cloned());
    let step = step_with_vars(next_status, next_vars, takes.to_vec(), gives.to_vec(), exp, sp);
    apply_step_and_notify(
        world_data,
        store,
        state,
        conn_id,
        char_id,
        quest_id,
        expected.as_ref(),
        &step,
        None,
        outbound,
    )
}

fn scale_adena_with_rate(base: i64, rate: f64) -> i64 {
    let safe_rate = if rate.is_finite() && rate >= 0.0 {
        rate
    } else {
        1.0
    };
    let raw = ((base.max(0) as f64) * safe_rate).floor();
    if !raw.is_finite() || raw <= 0.0 {
        0
    } else {
        raw.min(i64::MAX as f64) as i64
    }
}

/// Resolves the `(item_id, amount)` grant for scripted item/adena reward actions.
/// `QuestAction::GiveItem` is strictly unscaled regardless of server rate;
/// `QuestAction::RewardAdena` scales with `state_adena_rate`.
pub fn resolve_quest_action_item_give(
    action: &QuestAction,
    state_adena_rate: f64,
) -> Option<(i32, i64)> {
    match *action {
        QuestAction::GiveItem { item_id, amount } if amount > 0 => Some((item_id, amount)),
        QuestAction::RewardAdena(amount) => {
            let scaled = scale_adena_with_rate(amount, state_adena_rate);
            (scaled > 0).then_some((ADENA_ITEM_ID as i32, scaled))
        }
        _ => None,
    }
}

fn send_radar(
    state: &mut WorldState,
    conn_id: u64,
    show: bool,
    x: i32,
    y: i32,
    z: i32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let pkt = encode_radar_control(if show { 0 } else { 1 }, 1, x, y, z);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

fn send_sound(
    state: &mut WorldState,
    conn_id: u64,
    sound: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let pkt = encode_play_sound(sound);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
}

// =========================================================================
// 1. ScriptedQuestHandler (66 active quests)
// =========================================================================

struct ScriptedQuestHandler {
    id: i32,
    meta: ScriptedMeta,
}

impl ScriptedQuestHandler {
    fn new(id: i32) -> Option<Self> {
        let meta = scripted::meta(id)?;
        Some(Self { id, meta })
    }

    fn build_context(
        &self,
        store: &Arc<Mutex<WorldStore>>,
        state: &WorldState,
        conn_id: u64,
        char_id: i64,
        row: Option<&CharacterQuestRecord>,
        hook: QuestHookTarget,
    ) -> Option<ScriptedContext> {
        let base = build_actor_context(
            store,
            char_id,
            row,
            effective_quest_adena_rate(&state.sim.config.general),
        )?;
        let formal_cond = if self.meta.needs_formal_cond {
            state
                .sessions
                .get(&conn_id)
                .and_then(|s| quest_record(&s.quest_states, 37))
                .map(quest_cond)
                .unwrap_or(0)
        } else {
            0
        };
        let equipped_weapon_id = if self.meta.needs_equipped_weapon {
            equipped_weapon_self_id(store, state, conn_id, char_id)
        } else {
            0
        };
        let npc_is_spoil = hook
            .npc_object_id
            .and_then(|oid| state.npc_world.npcs.get(&oid))
            .is_some_and(|n| n.spoil.is_some_and(|sp| sp.spoiled && !sp.swept));
        Some(ScriptedContext {
            status: base.status,
            level: base.level,
            race: base.race,
            class_id: base.class_id,
            equipped_weapon_id,
            formal_cond,
            npc_is_spoil,
            variables: parse_int_vars(&base.variables),
            item_counts: base.item_counts,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_outcome(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        outcome: scripted::ScriptedOutcome,
        outbound: &mut Vec<OutboundCmd>,
    ) -> Option<String> {
        self.execute_outcome_with_status(
            world_data, store, state, conn_id, char_id, outcome, outbound,
        )
        .1
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_outcome_with_status(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        outcome: scripted::ScriptedOutcome,
        outbound: &mut Vec<OutboundCmd>,
    ) -> (bool, Option<String>) {
        let mut cur_row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
        let mut status = cur_row
            .as_ref()
            .map(|r| QuestStatus::parse(&r.state))
            .unwrap_or(QuestStatus::Created);
        let mut vars = cur_row
            .as_ref()
            .map(|r| r.variables.clone())
            .unwrap_or_default();
        let mut takes: Vec<(i32, i64)> = Vec::new();
        let mut gives: Vec<(i32, i64)> = Vec::new();
        let mut total_exp: i64 = 0;
        let mut total_sp: i64 = 0;
        let mut sounds: Vec<&'static str> = Vec::new();
        let mut pending_spawns: Vec<i32> = Vec::new();
        let mut pending_radars: Vec<(bool, i32, i32, i32)> = Vec::new();
        let mut state_dirty = false;
        let mut promote_req: Option<(i32, Option<String>, String)> = None;
        let mut aborted_html: Option<String> = None;

        for action in outcome.actions {
            match action {
                QuestAction::SetState(st) => {
                    status = st;
                    state_dirty = true;
                }
                QuestAction::SetVar { key, value } => {
                    vars.insert(key.to_string(), value.to_string());
                    state_dirty = true;
                }
                QuestAction::TakeItem {
                    item_id,
                    amount,
                    explicit_amount,
                    on_fail,
                } => {
                    let already_taken: i64 = takes
                        .iter()
                        .filter(|&&(id, _)| id == item_id)
                        .map(|&(_, a)| a)
                        .sum();
                    let held = unequipped_count(store, char_id, item_id).saturating_sub(already_taken);
                    let wanted = if explicit_amount && amount == -1 {
                        held
                    } else {
                        amount.max(0)
                    };
                    if wanted == 0 && !explicit_amount {
                        continue;
                    }
                    if explicit_amount && amount == -1 {
                        if held > 0 {
                            takes.push((item_id, held));
                            state_dirty = true;
                        }
                        continue;
                    }
                    if held < wanted {
                        match on_fail {
                            TakeFail::Ignore => {}
                            TakeFail::AbortNone => return (false, None),
                            TakeFail::AbortHtml(h) => {
                                aborted_html = Some(h);
                                break;
                            }
                        }
                    } else if wanted > 0 {
                        takes.push((item_id, wanted));
                        state_dirty = true;
                    }
                }
                act @ (QuestAction::GiveItem { .. } | QuestAction::RewardAdena(_)) => {
                    let rate = effective_quest_adena_rate(&state.sim.config.general);
                    if let Some(grant) = resolve_quest_action_item_give(&act, rate) {
                        gives.push(grant);
                        state_dirty = true;
                    }
                }
                QuestAction::RewardExpSp { exp, sp } => {
                    total_exp = total_exp.saturating_add(exp);
                    total_sp = total_sp.saturating_add(sp);
                    state_dirty = true;
                }
                QuestAction::PlaySound(s) => sounds.push(s),
                QuestAction::Exit { repeatable } => {
                    if repeatable {
                        status = QuestStatus::Created;
                        vars.clear();
                    } else {
                        status = QuestStatus::Completed;
                        vars.clear();
                    }
                    state_dirty = true;
                }
                QuestAction::AddSpawn(npc_id) => pending_spawns.push(npc_id),
                QuestAction::AddRadar { x, y, z } => pending_radars.push((true, x, y, z)),
                QuestAction::RemoveRadar { x, y, z } => pending_radars.push((false, x, y, z)),
                QuestAction::Abandon { quest_items } => {
                    for qid in quest_items {
                        let already_taken: i64 = takes
                            .iter()
                            .filter(|&&(id, _)| id == qid)
                            .map(|&(_, a)| a)
                            .sum();
                        let held = unequipped_count(store, char_id, qid)
                            .saturating_sub(already_taken);
                        if held > 0 {
                            takes.push((qid, held));
                        }
                    }
                    status = QuestStatus::Created;
                    vars.clear();
                    state_dirty = true;
                }
                QuestAction::AwardFirstProfession {
                    target_class_id,
                    fail_level_html,
                    fail_other_html,
                } => {
                    promote_req = Some((target_class_id, fail_level_html, fail_other_html));
                }
            }
        }

        if let Some(h) = aborted_html {
            return (false, Some(h));
        }

        // Validate 1st-profession eligibility BEFORE mutating quest state so
        // under-level or ineligible characters keep their quest items intact.
        let mut validated_promotion: Option<(i32, String)> = None;
        if let Some((target_class_id, fail_level_html, fail_other_html)) = promote_req {
            let (cur_class, cur_level) = store
                .lock()
                .ok()
                .and_then(|st| st.character_by_id(char_id).map(|c| (c.class_id, c.level)))
                .unwrap_or((-1, 0));
            let elig = l2_quest_core::runtime_rules::evaluate_first_profession_transfer(
                i64::from(cur_class),
                i64::from(target_class_id),
                cur_level,
                true,
                true,
            );
            if cur_level < l2_quest_core::runtime_rules::FIRST_PROFESSION_MIN_LEVEL {
                if let Some(tpl) = fail_level_html {
                    return (
                        false,
                        Some(tpl.replace(
                            "{level}",
                            &l2_quest_core::runtime_rules::FIRST_PROFESSION_MIN_LEVEL.to_string(),
                        )),
                    );
                }
                return (false, Some(fail_other_html));
            }
            if !elig.transferred {
                return (false, Some(fail_other_html));
            }
            validated_promotion = Some((target_class_id, fail_other_html));
            state_dirty = true;
        }

        if state_dirty {
            let step = step_with_vars(status, vars, takes, gives, total_exp, total_sp);
            let extras = QuestStepExtras {
                promote_class_to: validated_promotion.as_ref().map(|(cid, _)| *cid),
                ..Default::default()
            };
            if apply_step_with_extras_and_notify(
                world_data,
                store,
                state,
                conn_id,
                char_id,
                self.id,
                cur_row.as_ref(),
                &step,
                &extras,
                sounds.first().copied(),
                outbound,
            )
            .is_err()
            {
                let fail_html = validated_promotion.map(|(_, h)| h);
                return (false, fail_html);
            }
            for s in sounds.into_iter().skip(1) {
                send_sound(state, conn_id, s, outbound);
            }
            cur_row = state
                .sessions
                .get(&conn_id)
                .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
            let _ = cur_row;
        } else {
            for s in sounds {
                send_sound(state, conn_id, s, outbound);
            }
        }

        for (show, x, y, z) in pending_radars {
            send_radar(state, conn_id, show, x, y, z, outbound);
        }
        if !pending_spawns.is_empty() {
            let coords = find_nearby_talk_npc_coords(state, conn_id, char_id);
            for tid in pending_spawns {
                if let Ok(uid) = u32::try_from(tid) {
                    let _ = spawn_quest_npc(
                        world_data,
                        state,
                        char_id,
                        self.id,
                        uid,
                        coords[0] + 40,
                        coords[1],
                        coords[2],
                        DEFAULT_QUEST_SPAWN_DESPAWN_MS,
                        outbound,
                    );
                }
            }
        }

        (true, outcome.html)
    }
}

impl QuestHandler for ScriptedQuestHandler {
    fn id(&self) -> i32 {
        self.id
    }
    fn name(&self) -> &str {
        self.meta.name
    }
    fn npcs(&self) -> &[i32] {
        self.meta.npcs
    }
    fn start_npcs(&self) -> &[i32] {
        self.meta.start_npcs
    }
    fn kill_npcs(&self) -> &[i32] {
        self.meta.kill_npcs
    }
    fn client_condition_override(
        &self,
        _ctx: &ActorContext,
        row: &CharacterQuestRecord,
    ) -> Option<i32> {
        let cond = quest_cond(row);
        match self.id {
            408 => Some(1),
            _ => {
                let _ = cond;
                None
            }
        }
    }
    fn can_talk(&self, ctx: &ActorContext, _npc_id: i32) -> bool {
        let sctx = ScriptedContext {
            status: ctx.status,
            level: ctx.level,
            race: ctx.race,
            class_id: ctx.class_id,
            variables: parse_int_vars(&ctx.variables),
            item_counts: ctx.item_counts.clone(),
            ..Default::default()
        };
        scripted::can_talk(self.id, &sctx)
    }
    fn event_permits_npc(&self, event: &str, npc_id: i32) -> bool {
        scripted::event_npc(self.id, event) == Some(npc_id)
    }
    fn on_talk(
        &self,
        _ctx: &ActorContext,
        _npc_id: i32,
        _names: &WorldNameLookup<'_>,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        QuestOutcome::None
    }
    fn on_event(
        &self,
        _ctx: &ActorContext,
        _event: &str,
        _names: &WorldNameLookup<'_>,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        QuestOutcome::None
    }
    fn on_kill(
        &self,
        _ctx: &ActorContext,
        _npc_id: i32,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        QuestOutcome::None
    }
    fn on_abort(&self, _ctx: &ActorContext) -> QuestStepSpec {
        step_with_vars(QuestStatus::Created, BTreeMap::new(), vec![], vec![], 0, 0)
    }
    fn run_talk(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        npc_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) -> Option<Option<String>> {
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
        let sctx = self.build_context(store, state, conn_id, char_id, row.as_ref(), QuestHookTarget::none())?;
        let mut rng = || state.npc_world.rng.next_f64();
        let outcome = scripted::on_talk(self.id, &sctx, npc_id, &mut rng);
        Some(self.execute_outcome(world_data, store, state, conn_id, char_id, outcome, outbound))
    }
    fn run_event(
        &self,
        runtime: &GameRuntime,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        _npc_id: i32,
        event: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) -> Option<Option<String>> {
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
        let sctx = self.build_context(
            &runtime.store,
            state,
            conn_id,
            char_id,
            row.as_ref(),
            QuestHookTarget::none(),
        )?;
        let mut rng = || state.npc_world.rng.next_f64();
        let outcome = scripted::on_event(self.id, &sctx, event, &mut rng);
        Some(self.execute_outcome(
            &runtime.world_data,
            &runtime.store,
            state,
            conn_id,
            char_id,
            outcome,
            outbound,
        ))
    }
    fn run_kill(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        npc_id: i32,
        hook: QuestHookTarget,
        outbound: &mut Vec<OutboundCmd>,
    ) -> bool {
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
        if let Some(sctx) = self.build_context(store, state, conn_id, char_id, row.as_ref(), hook) {
            let mut rng = || state.npc_world.rng.next_f64();
            let outcome = scripted::on_kill(self.id, &sctx, npc_id, &mut rng);
            let _ = self.execute_outcome(world_data, store, state, conn_id, char_id, outcome, outbound);
        }
        true
    }
    fn run_abort(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        outbound: &mut Vec<OutboundCmd>,
    ) -> Option<bool> {
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
        let sctx = self.build_context(store, state, conn_id, char_id, row.as_ref(), QuestHookTarget::none())?;
        let outcome = scripted::on_abort(self.id, &sctx);
        if outcome.actions.is_empty() {
            let takes: Vec<(i32, i64)> = self
                .meta
                .quest_items
                .iter()
                .filter_map(|&qid| {
                    let h = unequipped_count(store, char_id, qid);
                    (h > 0).then_some((qid, h))
                })
                .collect();
            let ok = apply_direct_step_silent(
                world_data,
                store,
                state,
                conn_id,
                char_id,
                self.id,
                &takes,
                &[],
                QuestStatus::Created,
                BTreeMap::new(),
                0,
                0,
                outbound,
            );
            if ok {
                clear_quest_spawns_for_owner(state, char_id, Some(self.id), None, outbound);
            }
            return Some(ok);
        }
        let (ok, _) =
            self.execute_outcome_with_status(world_data, store, state, conn_id, char_id, outcome, outbound);
        if ok {
            clear_quest_spawns_for_owner(state, char_id, Some(self.id), None, outbound);
        }
        Some(ok)
    }
}

// =========================================================================
// 2. MidQuestHandler (145 active quests)
// =========================================================================

struct MidQuestHandler {
    id: i32,
    meta: MidQuestMeta,
}

impl MidQuestHandler {
    fn new(id: i32) -> Option<Self> {
        let meta = mid_quest::meta(id)?;
        Some(Self { id, meta })
    }

    fn build_context(
        &self,
        store: &Arc<Mutex<WorldStore>>,
        state: &WorldState,
        conn_id: u64,
        char_id: i64,
        row: Option<&CharacterQuestRecord>,
        kill_npc_level: i32,
    ) -> Option<MidQuestContext> {
        let base = build_actor_context(
            store,
            char_id,
            row,
            effective_quest_adena_rate(&state.sim.config.general),
        )?;
        let pk_count = if self.meta.needs_pk_and_sin_eater {
            actor_pk_count(store, char_id)
        } else {
            0
        };
        let (sin_eater_level, sin_eater_summoned) = if self.meta.needs_pk_and_sin_eater {
            sin_eater_status(store, state, char_id)
        } else {
            (0, false)
        };
        let active_quest_count = if self.meta.needs_active_quest_count {
            state
                .sessions
                .get(&conn_id)
                .map(|s| s.quest_states.iter().filter(|r| r.state == "started").count() as i32)
                .unwrap_or(0)
        } else {
            0
        };
        let active_npc_talk_id = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.active_npc_talk.as_ref().map(|t| t.self_id as i32))
            .unwrap_or(0);
        let owned_spawns = if self.meta.needs_owned_spawns {
            state.npc_world.owned_quest_spawn_templates(char_id, self.id)
        } else {
            Vec::new()
        };
        let is_subclass = store
            .lock()
            .map(|st| st.active_subclass_index(char_id) != 0)
            .unwrap_or_else(|e| {
                eprintln!("l2-server: warning: store mutex poisoned reading subclass index for char {char_id}: {e}");
                false
            });
        let is_night = super::stat_sources::is_game_night_for(state.npc_world.last_is_night);
        let completed_quests = state
            .sessions
            .get(&conn_id)
            .map(|s| {
                s.quest_states
                    .iter()
                    .filter(|r| r.state == "completed")
                    .map(|r| r.quest_id)
                    .collect()
            })
            .unwrap_or_default();
        Some(MidQuestContext {
            status: base.status,
            variables: base.variables,
            level: base.level,
            race: base.race,
            class_id: base.class_id,
            is_subclass,
            pk_count,
            sin_eater_level,
            sin_eater_summoned,
            active_quest_count,
            active_npc_talk_id,
            kill_npc_level,
            target_hp_pct: None,
            quest_adena_rate: base.quest_adena_rate,
            is_night,
            completed_quests,
            owned_spawns,
            item_counts: base.item_counts,
            unequipped_item_counts: base.unequipped_item_counts,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_outcome(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        target_npc_object_id: Option<u32>,
        outcome: mid_quest::MidQuestOutcome,
        outbound: &mut Vec<OutboundCmd>,
    ) -> Option<String> {
        self.execute_outcome_with_status(
            world_data,
            store,
            state,
            conn_id,
            char_id,
            target_npc_object_id,
            outcome,
            outbound,
        )
        .1
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_outcome_with_status(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        target_npc_object_id: Option<u32>,
        outcome: mid_quest::MidQuestOutcome,
        outbound: &mut Vec<OutboundCmd>,
    ) -> (bool, Option<String>) {
        let mut live_row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
        let mut live_status = live_row
            .as_ref()
            .map(|r| QuestStatus::parse(&r.state))
            .unwrap_or(QuestStatus::Created);
        let mut live_vars = live_row
            .as_ref()
            .map(|r| r.variables.clone())
            .unwrap_or_default();
        let mut pending_dirty = false;
        let mut pending_takes: Vec<(i32, i64)> = Vec::new();
        let mut pending_gives: Vec<(i32, i64)> = Vec::new();
        let mut spawned_this_outcome: Vec<u32> = Vec::new();
        let rollback_spawns = |state: &mut WorldState,
                               spawned: &mut Vec<u32>,
                               outbound: &mut Vec<OutboundCmd>| {
            for nid in spawned.drain(..) {
                super::npc_world::despawn_quest_npc(state, nid, outbound);
            }
        };

        let flush_pending = |live_row: &mut Option<CharacterQuestRecord>,
                             live_status: &mut QuestStatus,
                             live_vars: &mut BTreeMap<String, String>,
                             pending_dirty: &mut bool,
                             pending_takes: &mut Vec<(i32, i64)>,
                             pending_gives: &mut Vec<(i32, i64)>,
                             state: &mut WorldState,
                             outbound: &mut Vec<OutboundCmd>|
         -> bool {
            if !*pending_dirty {
                return true;
            }
            let step = step_with_vars(
                *live_status,
                live_vars.clone(),
                std::mem::take(pending_takes),
                std::mem::take(pending_gives),
                0,
                0,
            );
            *pending_dirty = false;
            let extras = QuestStepExtras::default();
            if apply_step_with_extras_and_notify(
                world_data,
                store,
                state,
                conn_id,
                char_id,
                self.id,
                live_row.as_ref(),
                &step,
                &extras,
                None,
                outbound,
            )
            .is_err()
            {
                return false;
            }
            *live_row = state
                .sessions
                .get(&conn_id)
                .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
            if let Some(r) = live_row.as_ref() {
                *live_status = QuestStatus::parse(&r.state);
                *live_vars = r.variables.clone();
            }
            true
        };

        for action in outcome.actions {
            match action {
                MidQuestAction::ApplyStep(spec) => {
                    if !flush_pending(
                        &mut live_row,
                        &mut live_status,
                        &mut live_vars,
                        &mut pending_dirty,
                        &mut pending_takes,
                        &mut pending_gives,
                        state,
                        outbound,
                    ) {
                        rollback_spawns(state, &mut spawned_this_outcome, outbound);
                        return (false, None);
                    }
                    let next_vars = if spec.preserve_live_vars {
                        live_vars.clone()
                    } else {
                        spec.variables.clone()
                    };
                    let step = step_with_vars(
                        spec.status,
                        next_vars,
                        spec.takes,
                        spec.gives,
                        spec.exp,
                        spec.sp,
                    );
                    let grant_noblesse = if spec.grant_noblesse {
                        let ch_snap = match store.lock() {
                            Ok(st) => st.character_by_id(char_id).map(|ch| {
                                (ch.class_id, ch.name.clone(), ch.level, st.active_subclass_index(char_id) != 0)
                            }),
                            Err(e) => {
                                eprintln!("l2-server: Q{} noblesse store lock poisoned for char {}: {}", self.id, char_id, e);
                                rollback_spawns(state, &mut spawned_this_outcome, outbound);
                                return (false, None);
                            }
                        };
                        let Some((class_id, char_name, level, is_sub)) = ch_snap else {
                            eprintln!("l2-server: Q{} missing character {} for noblesse grant", self.id, char_id);
                            rollback_spawns(state, &mut spawned_this_outcome, outbound);
                            return (false, None);
                        };
                        if !is_sub {
                            eprintln!("l2-server: Q{} refused noblesse grant on main class for char {}", self.id, char_id);
                            rollback_spawns(state, &mut spawned_this_outcome, outbound);
                            return (false, None);
                        }
                        Some(NoblesseGrantSpec {
                            params: state.sim.olympiad.noblesse_params,
                            class_id,
                            char_name,
                            subclass_level: i64::from(level),
                            third_class: third_profession::by_third_class(class_id).is_some(),
                            path_quest_done: true,
                            skills_to_grant: olympiad::build_noblesse_skill_specs(world_data),
                            now_ms: state.epoch_now_ms(),
                        })
                    } else {
                        None
                    };
                    let noblesse_requested = grant_noblesse.is_some();
                    let extras = QuestStepExtras {
                        pk_cas: spec.pk,
                        promote_class_to: spec.promote_class_to,
                        grant_noblesse,
                        ..Default::default()
                    };
                    if let Err(err) = apply_step_with_extras_and_notify(
                        world_data,
                        store,
                        state,
                        conn_id,
                        char_id,
                        self.id,
                        live_row.as_ref(),
                        &step,
                        &extras,
                        None,
                        outbound,
                    ) {
                        eprintln!(
                            "l2-server: Q{} apply_step failed for char {}: {}",
                            self.id, char_id, err
                        );
                        rollback_spawns(state, &mut spawned_this_outcome, outbound);
                        return (false, None);
                    }
                    if noblesse_requested {
                        olympiad::notify_noblesse_granted(
                            world_data, store, state, conn_id, char_id, outbound,
                        );
                    }
                    live_row = state
                        .sessions
                        .get(&conn_id)
                        .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
                    if let Some(r) = live_row.as_ref() {
                        live_status = QuestStatus::parse(&r.state);
                        live_vars = r.variables.clone();
                    }
                }
                MidQuestAction::Abandon { quest_items } => {
                    pending_dirty = false;
                    pending_takes.clear();
                    pending_gives.clear();
                    let takes: Vec<(i32, i64)> = quest_items
                        .into_iter()
                        .filter_map(|qid| {
                            let h = unequipped_count(store, char_id, qid);
                            (h > 0).then_some((qid, h))
                        })
                        .collect();
                    if !apply_direct_step_silent(
                        world_data,
                        store,
                        state,
                        conn_id,
                        char_id,
                        self.id,
                        &takes,
                        &[],
                        QuestStatus::Created,
                        BTreeMap::new(),
                        0,
                        0,
                        outbound,
                    ) {
                        return (false, None);
                    }
                    live_row = state
                        .sessions
                        .get(&conn_id)
                        .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
                    live_status = QuestStatus::Created;
                    live_vars.clear();
                    clear_quest_spawns_for_owner(state, char_id, Some(self.id), None, outbound);
                }
                MidQuestAction::SetState(st) => {
                    live_status = st;
                    pending_dirty = true;
                }
                MidQuestAction::SetVar { key, value, .. } => {
                    live_vars.insert(key, value);
                    pending_dirty = true;
                }
                MidQuestAction::GiveItem { item_id, amount } => {
                    if amount > 0 {
                        pending_gives.push((item_id, amount));
                        pending_dirty = true;
                    }
                }
                MidQuestAction::GiveQuestDrop {
                    item_id,
                    base_amount,
                    limit,
                } => {
                    let already_given: i64 = pending_gives
                        .iter()
                        .filter(|&&(id, _)| id == item_id)
                        .map(|&(_, a)| a)
                        .sum();
                    let already_taken: i64 = pending_takes
                        .iter()
                        .filter(|&&(id, _)| id == item_id)
                        .map(|&(_, a)| a)
                        .sum();
                    let held = unequipped_count(store, char_id, item_id)
                        .saturating_add(already_given)
                        .saturating_sub(already_taken);
                    if limit > 0 && held >= limit {
                        continue;
                    }
                    let amt = if limit > 0 {
                        base_amount.min(limit - held)
                    } else {
                        base_amount
                    };
                    if amt > 0 {
                        pending_gives.push((item_id, amt));
                        pending_dirty = true;
                    }
                }
                MidQuestAction::TakeItem {
                    item_id,
                    amount,
                    abort_on_fail,
                } => {
                    if pending_gives.iter().any(|&(id, _)| id == item_id)
                        && !flush_pending(
                            &mut live_row,
                            &mut live_status,
                            &mut live_vars,
                            &mut pending_dirty,
                            &mut pending_takes,
                            &mut pending_gives,
                            state,
                            outbound,
                        )
                    {
                        return (false, None);
                    }
                    let already_taken: i64 = pending_takes
                        .iter()
                        .filter(|&&(id, _)| id == item_id)
                        .map(|&(_, a)| a)
                        .sum();
                    let held = unequipped_count(store, char_id, item_id)
                        .saturating_sub(already_taken);
                    let wanted = if amount == -1 { held } else { amount.max(0) };
                    if held < wanted {
                        if abort_on_fail {
                            return (false, None);
                        }
                        continue;
                    }
                    if wanted > 0 {
                        pending_takes.push((item_id, wanted));
                        pending_dirty = true;
                    }
                }
                MidQuestAction::CompleteWolfQuest => {
                    if !flush_pending(
                        &mut live_row,
                        &mut live_status,
                        &mut live_vars,
                        &mut pending_dirty,
                        &mut pending_takes,
                        &mut pending_gives,
                        state,
                        outbound,
                    ) {
                        return (false, None);
                    }
                    let Some(wire) = world_data.item_wire.get(&WOLF_COLLAR_ITEM_ID).cloned() else {
                        return (false, None);
                    };
                    let (hp, mp) = world_data
                        .pet_catalog
                        .stats_for(WOLF_NPC_ID, 15)
                        .map(|s| (s.max_hp, s.max_mp))
                        .unwrap_or((340.0, 120.0));
                    let spec = AddItemSpec {
                        self_id: WOLF_COLLAR_ITEM_ID,
                        name: wire.name.clone(),
                        amount: 1,
                        enchant: 0,
                        slot: wire.slot as i32,
                        stackable: false,
                    };
                    let pd = PetDataRecord {
                        object_id: 0,
                        npc_id: WOLF_NPC_ID,
                        level: 15,
                        exp: 0,
                        sp: 0,
                        hp,
                        mp,
                        fed: 100,
                        dead: false,
                        lost_exp: 0,
                        name: String::new(),
                        inventory: Vec::new(),
                    };
                    let max_load = actor_or_class_max_load(world_data, store, state, conn_id, char_id);
                    let takes: Vec<(i32, i64)> = self
                        .meta
                        .quest_items
                        .iter()
                        .filter_map(|&qid| {
                            let h = unequipped_count(store, char_id, qid);
                            (h > 0).then_some((qid, h))
                        })
                        .collect();
                    let step = step_with_vars(
                        QuestStatus::Completed,
                        BTreeMap::new(),
                        takes,
                        vec![],
                        0,
                        0,
                    );
                    let extras = QuestStepExtras {
                        pet_give: Some((spec, pd, max_load)),
                        ..Default::default()
                    };
                    if apply_step_with_extras_and_notify(
                        world_data,
                        store,
                        state,
                        conn_id,
                        char_id,
                        self.id,
                        live_row.as_ref(),
                        &step,
                        &extras,
                        Some("ItemSound.quest_finish"),
                        outbound,
                    )
                    .is_err()
                    {
                        return (false, None);
                    }
                    live_row = state
                        .sessions
                        .get(&conn_id)
                        .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
                    live_status = QuestStatus::Completed;
                    live_vars.clear();
                }
                MidQuestAction::PlaySound(s) => send_sound(state, conn_id, s, outbound),
                MidQuestAction::SpawnAtNpc {
                    npc_id,
                    despawn_delay,
                } => {
                    if !flush_pending(
                        &mut live_row,
                        &mut live_status,
                        &mut live_vars,
                        &mut pending_dirty,
                        &mut pending_takes,
                        &mut pending_gives,
                        state,
                        outbound,
                    ) {
                        return (false, None);
                    }
                    let coords = target_npc_object_id
                        .and_then(|oid| state.hot_world.get_entity(oid))
                        .map(|snap| [snap.x as i32, snap.y as i32, snap.z as i32])
                        .unwrap_or_else(|| find_nearby_talk_npc_coords(state, conn_id, char_id));
                    if let Ok(uid) = u32::try_from(npc_id) {
                        let delay = if despawn_delay > 0 {
                            despawn_delay as u64
                        } else {
                            DEFAULT_QUEST_SPAWN_DESPAWN_MS
                        };
                        match spawn_quest_npc(
                            world_data,
                            state,
                            char_id,
                            self.id,
                            uid,
                            coords[0] + 40,
                            coords[1],
                            coords[2],
                            delay,
                            outbound,
                        ) {
                            Some(nid) => spawned_this_outcome.push(nid),
                            None => {
                                eprintln!(
                                    "l2-server: warning: Q{} failed to spawn quest NPC {} for char {}",
                                    self.id, uid, char_id
                                );
                                rollback_spawns(state, &mut spawned_this_outcome, outbound);
                                return (
                                    false,
                                    Some("<html><body>Unable to summon the quest creature right now.</body></html>".to_owned()),
                                );
                            }
                        }
                    }
                }
                MidQuestAction::SpawnAtActor {
                    npc_id,
                    despawn_delay,
                } => {
                    if !flush_pending(
                        &mut live_row,
                        &mut live_status,
                        &mut live_vars,
                        &mut pending_dirty,
                        &mut pending_takes,
                        &mut pending_gives,
                        state,
                        outbound,
                    ) {
                        return (false, None);
                    }
                    let coords = actor_coords(state, char_id);
                    if let Ok(uid) = u32::try_from(npc_id) {
                        let delay = if despawn_delay > 0 {
                            despawn_delay as u64
                        } else {
                            DEFAULT_QUEST_SPAWN_DESPAWN_MS
                        };
                        match spawn_quest_npc(
                            world_data,
                            state,
                            char_id,
                            self.id,
                            uid,
                            coords[0] + 40,
                            coords[1],
                            coords[2],
                            delay,
                            outbound,
                        ) {
                            Some(nid) => spawned_this_outcome.push(nid),
                            None => {
                                eprintln!(
                                    "l2-server: warning: Q{} failed to spawn quest NPC {} at actor for char {}",
                                    self.id, uid, char_id
                                );
                                rollback_spawns(state, &mut spawned_this_outcome, outbound);
                                return (
                                    false,
                                    Some("<html><body>Unable to summon the quest creature right now.</body></html>".to_owned()),
                                );
                            }
                        }
                    }
                }
                MidQuestAction::DespawnOwned(npc_id) => {
                    if !flush_pending(
                        &mut live_row,
                        &mut live_status,
                        &mut live_vars,
                        &mut pending_dirty,
                        &mut pending_takes,
                        &mut pending_gives,
                        state,
                        outbound,
                    ) {
                        return (false, None);
                    }
                    if let Ok(uid) = u32::try_from(npc_id) {
                        clear_quest_spawns_for_owner(state, char_id, Some(self.id), Some(uid), outbound);
                    }
                }
                MidQuestAction::Teleport { x, y, z } => {
                    if !flush_pending(
                        &mut live_row,
                        &mut live_status,
                        &mut live_vars,
                        &mut pending_dirty,
                        &mut pending_takes,
                        &mut pending_gives,
                        state,
                        outbound,
                    ) {
                        return (false, None);
                    }
                    let aoi_radius = state.npc_world.aoi_radius;
                    let show_level = state.npc_world.show_monster_level;
                    if !teleport_to_with_deps(
                        world_data, store, state, conn_id, x, y, z, 0, false, aoi_radius, show_level, outbound,
                    ) {
                        eprintln!(
                            "l2-server: warning: Q{} teleport failed for char {} to ({}, {}, {})",
                            self.id, char_id, x, y, z
                        );
                        rollback_spawns(state, &mut spawned_this_outcome, outbound);
                        return (
                            false,
                            Some("<html><body>Unable to teleport right now.</body></html>".to_owned()),
                        );
                    }
                }
            }
        }
        if !flush_pending(
            &mut live_row,
            &mut live_status,
            &mut live_vars,
            &mut pending_dirty,
            &mut pending_takes,
            &mut pending_gives,
            state,
            outbound,
        ) {
            return (false, None);
        }
        (true, outcome.html)
    }
}

impl QuestHandler for MidQuestHandler {
    fn id(&self) -> i32 {
        self.id
    }
    fn name(&self) -> &str {
        self.meta.name
    }
    fn npcs(&self) -> &[i32] {
        self.meta.npcs
    }
    fn start_npcs(&self) -> &[i32] {
        self.meta.start_npcs
    }
    fn kill_npcs(&self) -> &[i32] {
        self.meta.kill_npcs
    }
    fn client_journal(&self) -> bool {
        // Keep internal tutorial and Seven Signs oracle-return quest state in
        // runtime/DB while omitting NA/EN C4 656 client-absent IDs from QuestList (0x80).
        !matches!(self.id, 201..=208 | 255 | 507)
    }
    fn client_condition_override(
        &self,
        _ctx: &ActorContext,
        row: &CharacterQuestRecord,
    ) -> Option<i32> {
        let cond = quest_cond(row);
        match self.id {
            // Map internal quest step numbers onto valid NA C4 656 quest journal progress IDs.
            171 => Some(match cond {
                12 => 10,
                13 => 11,
                c => c.clamp(1, 11),
            }),
            344 => Some(if cond <= 1 { 1 } else { 2 }),
            345 => {
                let spirit = row
                    .variables
                    .get("spirit")
                    .and_then(|s| s.trim().parse::<i32>().ok())
                    .unwrap_or(0);
                Some(match cond {
                    1..=3 | 6 | 7 => cond,
                    4 | 5 => 3,
                    8 => {
                        if spirit == 3 {
                            7
                        } else {
                            6
                        }
                    }
                    _ => 1,
                })
            }
            504 => Some(1),
            _ => None,
        }
    }
    fn attack_npcs(&self) -> &[i32] {
        mid_quest::attack_npcs(self.id)
    }
    fn can_talk(&self, ctx: &ActorContext, npc_id: i32) -> bool {
        self.can_talk_with_subclass(ctx, npc_id, &[], false)
    }
    fn can_talk_with_subclass(
        &self,
        ctx: &ActorContext,
        _npc_id: i32,
        quest_states: &[CharacterQuestRecord],
        is_subclass: bool,
    ) -> bool {
        let completed_quests = quest_states
            .iter()
            .filter(|r| r.state == "completed")
            .map(|r| r.quest_id)
            .collect();
        let mctx = MidQuestContext {
            status: ctx.status,
            variables: ctx.variables.clone(),
            level: ctx.level,
            race: ctx.race,
            class_id: ctx.class_id,
            is_subclass,
            quest_adena_rate: ctx.quest_adena_rate,
            completed_quests,
            item_counts: ctx.item_counts.clone(),
            unequipped_item_counts: ctx.unequipped_item_counts.clone(),
            ..Default::default()
        };
        mid_quest::can_talk(self.id, &mctx)
    }
    fn event_permits_npc(&self, event: &str, npc_id: i32) -> bool {
        match mid_quest::event_npcs(self.id, event) {
            MidEventNpcs::None => false,
            MidEventNpcs::One(id) => id == npc_id,
            MidEventNpcs::Many(ids) => ids.contains(&npc_id),
        }
    }
    fn on_talk(
        &self,
        _ctx: &ActorContext,
        _npc_id: i32,
        _names: &WorldNameLookup<'_>,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        QuestOutcome::None
    }
    fn on_event(
        &self,
        _ctx: &ActorContext,
        _event: &str,
        _names: &WorldNameLookup<'_>,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        QuestOutcome::None
    }
    fn on_kill(
        &self,
        _ctx: &ActorContext,
        _npc_id: i32,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        QuestOutcome::None
    }
    fn on_abort(&self, _ctx: &ActorContext) -> QuestStepSpec {
        step_with_vars(QuestStatus::Created, BTreeMap::new(), vec![], vec![], 0, 0)
    }
    fn run_talk(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        npc_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) -> Option<Option<String>> {
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
        let mctx = self.build_context(store, state, conn_id, char_id, row.as_ref(), 0)?;
        let mut rng = || state.npc_world.rng.next_f64();
        let outcome = mid_quest::on_talk(self.id, &mctx, npc_id, &mut rng);
        Some(self.execute_outcome(world_data, store, state, conn_id, char_id, None, outcome, outbound))
    }
    fn run_event(
        &self,
        runtime: &GameRuntime,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        _npc_id: i32,
        event: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) -> Option<Option<String>> {
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
        let mctx = self.build_context(&runtime.store, state, conn_id, char_id, row.as_ref(), 0)?;
        let mut rng = || state.npc_world.rng.next_f64();
        let outcome = mid_quest::on_event(self.id, &mctx, event, &mut rng);
        Some(self.execute_outcome(
            &runtime.world_data,
            &runtime.store,
            state,
            conn_id,
            char_id,
            None,
            outcome,
            outbound,
        ))
    }
    fn run_kill(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        npc_id: i32,
        hook: QuestHookTarget,
        outbound: &mut Vec<OutboundCmd>,
    ) -> bool {
        let kill_lvl = hook
            .npc_object_id
            .and_then(|oid| state.npc_world.npcs.get(&oid))
            .map(|n| n.template.level)
            .or_else(|| {
                u32::try_from(npc_id)
                    .ok()
                    .and_then(|u| world_data.npc_templates.get(&u).map(|t| t.level))
            })
            .unwrap_or(0);
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
        if let Some(mctx) = self.build_context(store, state, conn_id, char_id, row.as_ref(), kill_lvl) {
            let mut rng = || state.npc_world.rng.next_f64();
            let outcome = mid_quest::on_kill(self.id, &mctx, npc_id, &mut rng);
            let (ok, _) = self.execute_outcome_with_status(
                world_data,
                store,
                state,
                conn_id,
                char_id,
                hook.npc_object_id,
                outcome,
                outbound,
            );
            if !ok {
                eprintln!(
                    "l2-server: warning: Q{} run_kill outcome failed for char {} npc {}",
                    self.id, char_id, npc_id
                );
            }
        }
        true
    }
    fn run_attack(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        npc_id: i32,
        hook: QuestHookTarget,
        outbound: &mut Vec<OutboundCmd>,
    ) -> bool {
        if mid_quest::attack_npcs(self.id).is_empty() {
            return false;
        }
        let target_hp_pct = hook
            .npc_object_id
            .and_then(|oid| state.hot_world.get_entity(oid))
            .and_then(|snap| (snap.max_hp > 0.0).then_some(f64::from(snap.hp / snap.max_hp)));
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
        if let Some(mut mctx) = self.build_context(store, state, conn_id, char_id, row.as_ref(), 0) {
            mctx.target_hp_pct = target_hp_pct;
            let mut rng = || state.npc_world.rng.next_f64();
            let outcome = mid_quest::on_attack(self.id, &mctx, npc_id, hook.damage, &mut rng);
            let (ok, _) = self.execute_outcome_with_status(
                world_data,
                store,
                state,
                conn_id,
                char_id,
                hook.npc_object_id,
                outcome,
                outbound,
            );
            if !ok {
                eprintln!(
                    "l2-server: warning: Q{} run_attack outcome failed for char {} npc {}",
                    self.id, char_id, npc_id
                );
            }
        }
        true
    }
    fn run_abort(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        outbound: &mut Vec<OutboundCmd>,
    ) -> Option<bool> {
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
        let mctx = self.build_context(store, state, conn_id, char_id, row.as_ref(), 0)?;
        let outcome = mid_quest::on_abort(self.id, &mctx);
        if outcome.actions.is_empty() {
            let takes: Vec<(i32, i64)> = self
                .meta
                .quest_items
                .iter()
                .filter_map(|&qid| {
                    let h = unequipped_count(store, char_id, qid);
                    (h > 0).then_some((qid, h))
                })
                .collect();
            let ok = apply_direct_step_silent(
                world_data,
                store,
                state,
                conn_id,
                char_id,
                self.id,
                &takes,
                &[],
                QuestStatus::Created,
                BTreeMap::new(),
                0,
                0,
                outbound,
            );
            if ok {
                clear_quest_spawns_for_owner(state, char_id, Some(self.id), None, outbound);
            }
            return Some(ok);
        }
        let (ok, _) =
            self.execute_outcome_with_status(world_data, store, state, conn_id, char_id, None, outcome, outbound);
        Some(ok)
    }
}

/// Executes a `MidQuestOutcome` produced by an incoming-NPC-skill hook (e.g. Q367 Catherok shock).
#[allow(clippy::too_many_arguments)]
pub(super) fn run_mid_quest_outcome(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    quest_id: i32,
    outcome: mid_quest::MidQuestOutcome,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(handler) = MidQuestHandler::new(quest_id) else {
        return false;
    };
    let (ok, _) = handler.execute_outcome_with_status(
        world_data, store, state, conn_id, char_id, None, outcome, outbound,
    );
    ok
}

// =========================================================================
// 3. SecondProfQuestHandler (25 active quests: Q211-Q233, Q420, Q421)
// =========================================================================

struct SecondProfQuestHandler {
    id: i32,
    meta: SecondProfMeta,
}

impl SecondProfQuestHandler {
    fn new(id: i32) -> Option<Self> {
        let meta = second_prof::meta(id)?;
        Some(Self { id, meta })
    }

    fn build_context(
        &self,
        store: &Arc<Mutex<WorldStore>>,
        state: &WorldState,
        conn_id: u64,
        char_id: i64,
        row: Option<&CharacterQuestRecord>,
        target_npc_id: i32,
        hook: QuestHookTarget,
    ) -> Option<SecondProfContext> {
        let base = build_actor_context(
            store,
            char_id,
            row,
            effective_quest_adena_rate(&state.sim.config.general),
        )?;
        let coords = actor_coords(state, char_id);
        let equipped_weapon_id = if self.meta.needs_equipped_weapon {
            equipped_weapon_self_id(store, state, conn_id, char_id)
        } else {
            0
        };
        let talk = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.active_npc_talk.as_ref().cloned());
        let active_npc_talk_id = talk.as_ref().map(|t| t.self_id as i32).unwrap_or(0);
        let active_npc_talk_owned = talk
            .as_ref()
            .is_some_and(|t| state.npc_world.is_quest_spawn_owned_by(t.object_id, char_id, self.id));
        let target_npc_owned = hook
            .npc_object_id
            .is_some_and(|oid| state.npc_world.is_quest_spawn_owned_by(oid, char_id, self.id));
        let target_npc_dead = hook
            .npc_object_id
            .and_then(|oid| state.npc_world.npcs.get(&oid))
            .is_some_and(|n| n.dead);
        let target_npc_coords = hook.npc_object_id.and_then(|oid| {
            state
                .hot_world
                .get_entity(oid)
                .map(|s| [s.x as i32, s.y as i32, s.z as i32])
        });
        let has_living_personal_spawn = if self.meta.living_spawn_check_npc > 0 {
            state.npc_world.has_living_quest_spawn(
                char_id,
                self.id,
                self.meta.living_spawn_check_npc as u32,
            )
        } else {
            false
        };
        let has_active_summon = if self.meta.needs_active_summon {
            state.npc_world.active_summon_for_owner(char_id).is_some()
        } else {
            false
        };
        let source_is_valid_pet = hook.source_id.is_some_and(|sid| {
            state
                .npc_world
                .summons
                .get(&sid)
                .is_some_and(|s| {
                    s.owner_char_id == char_id
                        && !s.pet_dead
                        && (!self.meta.needs_hatchling
                            || (s.is_pet
                                && state
                                    .npc_world
                                    .npcs
                                    .get(&sid)
                                    .is_some_and(|n| {
                                        HATCHLING_NPC_IDS.contains(&n.template.self_id)
                                    })
                                && base
                                    .variables
                                    .get("controlId")
                                    .and_then(|v| v.trim().parse::<i64>().ok())
                                    .is_some_and(|cid| s.control_item_id == Some(cid))))
                })
        });
        let spoil_valid = hook.npc_object_id.is_some_and(|oid| {
            state
                .npc_world
                .npcs
                .get(&oid)
                .is_some_and(|n| n.spoil.is_some_and(|sp| sp.spoiled && !sp.swept))
                && !state
                    .npc_world
                    .spoil_seen_by_player
                    .contains(&(oid, char_id, self.id))
        });
        let (hatchling_valid_nearby, hatchling_control_id) = if self.meta.needs_hatchling {
            hatchling_status(store, state, char_id, coords)
        } else {
            (false, 0)
        };
        Some(SecondProfContext {
            status: base.status,
            variables: base.variables,
            level: base.level,
            race: base.race,
            class_id: base.class_id,
            actor_id: char_id,
            actor_coords: coords,
            actor_mounted: state
                .sessions
                .get(&conn_id)
                .is_some_and(|s| s.mount_npc_id != 0),
            equipped_weapon_id,
            active_npc_talk_id,
            active_npc_talk_owned,
            target_npc_id,
            target_npc_owned,
            target_npc_dead,
            target_npc_coords,
            has_living_personal_spawn,
            has_active_summon,
            source_is_valid_pet,
            source_id: hook.source_id.map(i64::from).unwrap_or(0),
            damage: hook.damage,
            skill_id: hook.skill_id,
            spoil_valid,
            hatchling_valid_nearby,
            hatchling_control_id,
            quest_adena_rate: base.quest_adena_rate,
            item_counts: base.item_counts,
        })
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_outcome(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        hook: QuestHookTarget,
        outcome: second_prof::SecondProfOutcome,
        retalk_depth: usize,
        outbound: &mut Vec<OutboundCmd>,
    ) -> Option<String> {
        self.execute_outcome_with_status(
            world_data,
            store,
            state,
            conn_id,
            char_id,
            hook,
            outcome,
            retalk_depth,
            outbound,
        )
        .1
    }

    #[allow(clippy::too_many_arguments)]
    fn execute_outcome_with_status(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        hook: QuestHookTarget,
        outcome: second_prof::SecondProfOutcome,
        retalk_depth: usize,
        outbound: &mut Vec<OutboundCmd>,
    ) -> (bool, Option<String>) {
        let mut live_row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.id).cloned());

        for action in outcome.actions {
            match action {
                SecondProfAction::HStep(spec) => {
                    let mut next_vars = live_row
                        .as_ref()
                        .map(|r| r.variables.clone())
                        .unwrap_or_default();
                    for (k, v) in spec.variables_patch {
                        next_vars.insert(k, v);
                    }
                    next_vars.insert("cond".to_string(), spec.cond.to_string());
                    let next_status = spec.status.unwrap_or(QuestStatus::Started);
                    let step = step_with_vars(
                        next_status,
                        next_vars,
                        spec.takes,
                        spec.gives,
                        spec.exp,
                        spec.sp,
                    );
                    let sound = match spec.status {
                        Some(QuestStatus::Completed) => Some("ItemSound.quest_finish"),
                        _ => None,
                    };
                    let extras = QuestStepExtras {
                        delete_recipes: spec.remove_recipes,
                        ..Default::default()
                    };
                    if apply_step_with_extras_and_notify(
                        world_data,
                        store,
                        state,
                        conn_id,
                        char_id,
                        self.id,
                        live_row.as_ref(),
                        &step,
                        &extras,
                        sound,
                        outbound,
                    )
                    .is_err()
                    {
                        return (false, None);
                    }
                    live_row = state
                        .sessions
                        .get(&conn_id)
                        .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
                }
                SecondProfAction::PetStep(spec) => {
                    let step = step_with_vars(spec.status, spec.variables, spec.takes, spec.gives, 0, 0);
                    if !apply_step_and_notify(
                        world_data,
                        store,
                        state,
                        conn_id,
                        char_id,
                        self.id,
                        live_row.as_ref(),
                        &step,
                        None,
                        outbound,
                    ) {
                        return (false, None);
                    }
                    live_row = state
                        .sessions
                        .get(&conn_id)
                        .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
                }
                SecondProfAction::PetEvolve => {
                    let coords = actor_coords(state, char_id);
                    let (valid, ctrl_id) = hatchling_status(store, state, char_id, coords);
                    if !valid || ctrl_id <= 0 {
                        return (false, None);
                    }
                    let lookup = store.lock().ok().and_then(|st| {
                        let ch = st.character_by_id(char_id)?;
                        let item = ch.items.iter().find(|it| it.id == ctrl_id && it.amount > 0)?;
                        let &(hatch_item, strider_item, strider_npc) = HATCHLING_TO_STRIDER
                            .iter()
                            .find(|&&(h, _, _)| h == item.self_id)?;
                        let wire = world_data.item_wire.get(&strider_item)?.clone();
                        Some((hatch_item, strider_item, strider_npc, wire))
                    });
                    let Some((hatch_item, strider_item, strider_npc, wire)) = lookup else {
                        return (false, None);
                    };
                    let active_sid = state.npc_world.active_summon_for_owner(char_id);
                    if let Some(sid) = active_sid {
                        persist_pet_state(store, state, sid);
                    }
                    let strider_spec = AddItemSpec {
                        self_id: strider_item,
                        name: wire.name.clone(),
                        amount: 1,
                        enchant: 0,
                        slot: wire.slot as i32,
                        stackable: false,
                    };
                    let takes: Vec<(i32, i64)> = self
                        .meta
                        .quest_items
                        .iter()
                        .filter_map(|&qid| {
                            let h = unequipped_count(store, char_id, qid);
                            (h > 0).then_some((qid, h))
                        })
                        .collect();
                    let step = step_with_vars(
                        QuestStatus::Created,
                        BTreeMap::new(),
                        takes,
                        vec![],
                        0,
                        0,
                    );
                    let extras = QuestStepExtras {
                        pet_evolve: Some((
                            ctrl_id,
                            hatch_item,
                            strider_spec,
                            strider_npc,
                            55,
                            1500.0,
                            450.0,
                        )),
                        ..Default::default()
                    };
                    if apply_step_with_extras_and_notify(
                        world_data,
                        store,
                        state,
                        conn_id,
                        char_id,
                        self.id,
                        live_row.as_ref(),
                        &step,
                        &extras,
                        Some("ItemSound.quest_finish"),
                        outbound,
                    )
                    .is_err()
                    {
                        return (false, None);
                    }
                    if let Some(sid) = active_sid {
                        // Store is None so the deleted hatchling `pet_data` is not re-inserted.
                        unsummon_by_id_with_store(state, sid, None, outbound);
                    }
                    live_row = state
                        .sessions
                        .get(&conn_id)
                        .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
                }
                SecondProfAction::MarkSpoilSeen => {
                    if let Some(oid) = hook.npc_object_id {
                        state
                            .npc_world
                            .spoil_seen_by_player
                            .insert((oid, char_id, self.id));
                    }
                }
                SecondProfAction::Spawn {
                    npc_id,
                    coords,
                    despawn_delay,
                } => {
                    if let Ok(uid) = u32::try_from(npc_id) {
                        let delay = if despawn_delay > 0 {
                            despawn_delay as u64
                        } else {
                            DEFAULT_QUEST_SPAWN_DESPAWN_MS
                        };
                        let _ = spawn_quest_npc(
                            world_data,
                            state,
                            char_id,
                            self.id,
                            uid,
                            coords[0],
                            coords[1],
                            coords[2],
                            delay,
                            outbound,
                        );
                    }
                }
                SecondProfAction::SpawnGroup {
                    npc_id,
                    positions,
                    remaining,
                } => {
                    if let Ok(uid) = u32::try_from(npc_id) {
                        let count = remaining.max(0) as usize;
                        for coords in positions.into_iter().take(count) {
                            let _ = spawn_quest_npc(
                                world_data,
                                state,
                                char_id,
                                self.id,
                                uid,
                                coords[0],
                                coords[1],
                                coords[2],
                                DEFAULT_QUEST_SPAWN_DESPAWN_MS,
                                outbound,
                            );
                        }
                    }
                }
                SecondProfAction::ClearSpawns { npc_id } => {
                    let tid = npc_id.and_then(|n| u32::try_from(n).ok());
                    clear_quest_spawns_for_owner(state, char_id, Some(self.id), tid, outbound);
                }
                SecondProfAction::ClearRadars => {
                    for &[x, y, z] in self.meta.radar_points {
                        send_radar(state, conn_id, false, x, y, z, outbound);
                    }
                }
                SecondProfAction::AddRadar([x, y, z]) => {
                    send_radar(state, conn_id, true, x, y, z, outbound);
                }
                SecondProfAction::RemoveRadar([x, y, z]) => {
                    send_radar(state, conn_id, false, x, y, z, outbound);
                }
                SecondProfAction::Teleport([x, y, z]) => {
                    let aoi_radius = state.npc_world.aoi_radius;
                    let show_level = state.npc_world.show_monster_level;
                    let _ = teleport_to_with_deps(
                        world_data, store, state, conn_id, x, y, z, 0, false, aoi_radius, show_level, outbound,
                    );
                }
                SecondProfAction::Abort => {
                    let takes: Vec<(i32, i64)> = self
                        .meta
                        .quest_items
                        .iter()
                        .filter_map(|&qid| {
                            let h = unequipped_count(store, char_id, qid);
                            (h > 0).then_some((qid, h))
                        })
                        .collect();
                    let step = step_with_vars(
                        QuestStatus::Created,
                        BTreeMap::new(),
                        takes,
                        vec![],
                        0,
                        0,
                    );
                    let extras = QuestStepExtras {
                        delete_recipes: self.meta.quest_recipes.to_vec(),
                        ..Default::default()
                    };
                    if apply_step_with_extras_and_notify(
                        world_data,
                        store,
                        state,
                        conn_id,
                        char_id,
                        self.id,
                        live_row.as_ref(),
                        &step,
                        &extras,
                        None,
                        outbound,
                    )
                    .is_err()
                    {
                        return (false, None);
                    }
                    clear_quest_spawns_for_owner(state, char_id, Some(self.id), None, outbound);
                    live_row = state
                        .sessions
                        .get(&conn_id)
                        .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
                }
            }
        }

        if let Some(retalk_npc) = outcome.retalk_npc_id {
            if retalk_depth < MAX_RETALK_DEPTH {
                let row = state
                    .sessions
                    .get(&conn_id)
                    .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
                if let Some(sctx) = self.build_context(
                    store,
                    state,
                    conn_id,
                    char_id,
                    row.as_ref(),
                    retalk_npc,
                    QuestHookTarget::none(),
                ) {
                    let mut ctx2 = sctx;
                    ctx2.active_npc_talk_id = retalk_npc;
                    let names = WorldNameLookup { world_data };
                    let next_out = second_prof::on_talk(self.id, &ctx2, &names);
                    return self.execute_outcome_with_status(
                        world_data,
                        store,
                        state,
                        conn_id,
                        char_id,
                        QuestHookTarget::none(),
                        next_out,
                        retalk_depth + 1,
                        outbound,
                    );
                }
            }
        }

        (true, outcome.html)
    }
}

impl QuestHandler for SecondProfQuestHandler {
    fn id(&self) -> i32 {
        self.id
    }
    fn name(&self) -> &str {
        self.meta.name
    }
    fn npcs(&self) -> &[i32] {
        self.meta.npcs
    }
    fn start_npcs(&self) -> &[i32] {
        self.meta.start_npcs
    }
    fn kill_npcs(&self) -> &[i32] {
        self.meta.kill_npcs
    }
    fn attack_npcs(&self) -> &[i32] {
        self.meta.attack_npcs
    }
    fn skill_npcs(&self) -> &[i32] {
        self.meta.skill_npcs
    }
    fn supports_summon_death(&self) -> bool {
        self.meta.has_on_summon_death
    }
    fn has_client_condition(&self) -> bool {
        self.meta.has_client_condition
    }
    fn client_condition_override(&self, ctx: &ActorContext, _row: &CharacterQuestRecord) -> Option<i32> {
        if !self.meta.has_client_condition {
            return None;
        }
        let sctx = SecondProfContext {
            status: ctx.status,
            variables: ctx.variables.clone(),
            level: ctx.level,
            race: ctx.race,
            class_id: ctx.class_id,
            item_counts: ctx.item_counts.clone(),
            ..Default::default()
        };
        Some(second_prof::client_condition(self.id, &sctx))
    }
    fn can_talk(&self, ctx: &ActorContext, npc_id: i32) -> bool {
        let sctx = SecondProfContext {
            status: ctx.status,
            variables: ctx.variables.clone(),
            level: ctx.level,
            race: ctx.race,
            class_id: ctx.class_id,
            active_npc_talk_id: npc_id,
            quest_adena_rate: ctx.quest_adena_rate,
            item_counts: ctx.item_counts.clone(),
            ..Default::default()
        };
        second_prof::can_talk(self.id, &sctx)
    }
    fn event_permits_npc(&self, event: &str, npc_id: i32) -> bool {
        match second_prof::event_npcs(self.id, event) {
            MidEventNpcs::None => false,
            MidEventNpcs::One(id) => id == npc_id,
            MidEventNpcs::Many(ids) => ids.contains(&npc_id),
        }
    }
    fn on_talk(
        &self,
        _ctx: &ActorContext,
        _npc_id: i32,
        _names: &WorldNameLookup<'_>,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        QuestOutcome::None
    }
    fn on_event(
        &self,
        _ctx: &ActorContext,
        _event: &str,
        _names: &WorldNameLookup<'_>,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        QuestOutcome::None
    }
    fn on_kill(
        &self,
        _ctx: &ActorContext,
        _npc_id: i32,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        QuestOutcome::None
    }
    fn on_abort(&self, _ctx: &ActorContext) -> QuestStepSpec {
        step_with_vars(QuestStatus::Created, BTreeMap::new(), vec![], vec![], 0, 0)
    }
    fn run_talk(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        npc_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) -> Option<Option<String>> {
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
        let mut sctx = self.build_context(
            store,
            state,
            conn_id,
            char_id,
            row.as_ref(),
            npc_id,
            QuestHookTarget::none(),
        )?;
        sctx.active_npc_talk_id = npc_id;
        let names = WorldNameLookup { world_data };
        let outcome = second_prof::on_talk(self.id, &sctx, &names);
        Some(self.execute_outcome(
            world_data,
            store,
            state,
            conn_id,
            char_id,
            QuestHookTarget::none(),
            outcome,
            0,
            outbound,
        ))
    }
    fn run_event(
        &self,
        runtime: &GameRuntime,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        npc_id: i32,
        event: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) -> Option<Option<String>> {
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
        let mut sctx = self.build_context(
            &runtime.store,
            state,
            conn_id,
            char_id,
            row.as_ref(),
            npc_id,
            QuestHookTarget::none(),
        )?;
        sctx.active_npc_talk_id = npc_id;
        let names = WorldNameLookup {
            world_data: &runtime.world_data,
        };
        let mut rng = || state.npc_world.rng.next_f64();
        let outcome = second_prof::on_event(self.id, &sctx, event, &names, &mut rng);
        Some(self.execute_outcome(
            &runtime.world_data,
            &runtime.store,
            state,
            conn_id,
            char_id,
            QuestHookTarget::none(),
            outcome,
            0,
            outbound,
        ))
    }
    fn run_kill(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        npc_id: i32,
        hook: QuestHookTarget,
        outbound: &mut Vec<OutboundCmd>,
    ) -> bool {
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
        if let Some(sctx) = self.build_context(store, state, conn_id, char_id, row.as_ref(), npc_id, hook) {
            let mut rng = || state.npc_world.rng.next_f64();
            let outcome = second_prof::on_kill(self.id, &sctx, &mut rng);
            let _ = self.execute_outcome(
                world_data, store, state, conn_id, char_id, hook, outcome, 0, outbound,
            );
        }
        true
    }
    fn run_attack(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        npc_id: i32,
        hook: QuestHookTarget,
        outbound: &mut Vec<OutboundCmd>,
    ) -> bool {
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
        if let Some(sctx) = self.build_context(store, state, conn_id, char_id, row.as_ref(), npc_id, hook) {
            let mut rng = || state.npc_world.rng.next_f64();
            let outcome = second_prof::on_attack(self.id, &sctx, &mut rng);
            let _ = self.execute_outcome(
                world_data, store, state, conn_id, char_id, hook, outcome, 0, outbound,
            );
        }
        true
    }
    fn run_skill_see(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        npc_id: i32,
        hook: QuestHookTarget,
        outbound: &mut Vec<OutboundCmd>,
    ) -> bool {
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
        if let Some(sctx) = self.build_context(store, state, conn_id, char_id, row.as_ref(), npc_id, hook) {
            let outcome = second_prof::on_skill_see(self.id, &sctx);
            let _ = self.execute_outcome(
                world_data, store, state, conn_id, char_id, hook, outcome, 0, outbound,
            );
        }
        true
    }
    fn run_summon_death(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        pet_npc_id: i32,
        hook: QuestHookTarget,
        outbound: &mut Vec<OutboundCmd>,
    ) -> bool {
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
        if let Some(sctx) = self.build_context(store, state, conn_id, char_id, row.as_ref(), pet_npc_id, hook) {
            let outcome = second_prof::on_summon_death(self.id, &sctx);
            let _ = self.execute_outcome(
                world_data, store, state, conn_id, char_id, hook, outcome, 0, outbound,
            );
        }
        true
    }
    fn run_abort(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        outbound: &mut Vec<OutboundCmd>,
    ) -> Option<bool> {
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.id).cloned());
        let sctx = self.build_context(
            store,
            state,
            conn_id,
            char_id,
            row.as_ref(),
            0,
            QuestHookTarget::none(),
        )?;
        let outcome = second_prof::on_abort(self.id, &sctx);
        let (ok, _) = self.execute_outcome_with_status(
            world_data,
            store,
            state,
            conn_id,
            char_id,
            QuestHookTarget::none(),
            outcome,
            0,
            outbound,
        );
        Some(ok)
    }
}

// =========================================================================
// 4. RecipeContractHandler (Q1007-Q1013)
// =========================================================================

fn parse_recipe_pools(
    root: &JsonValue,
    source_quest_id: i32,
    pool_names: &[&str],
) -> (i32, Vec<ContractPool>) {
    let Some(arr) = root.as_array() else {
        return (0, Vec::new());
    };
    let Some(entry) = arr.iter().find(|r| {
        r.get("quest")
            .and_then(JsonValue::as_i32_exact)
            == Some(source_quest_id)
    }) else {
        return (0, Vec::new());
    };
    let start_npc = entry
        .get("startNpc")
        .and_then(JsonValue::as_i32_exact)
        .unwrap_or(0);
    let mut pools = Vec::new();
    if let Some(exchanges) = entry.get("exchanges").and_then(JsonValue::as_array) {
        for (idx, ex) in exchanges.iter().enumerate() {
            let opt_name = pool_names
                .get(idx)
                .map(|s| (*s).to_string())
                .or_else(|| ex.get("option").and_then(JsonValue::as_str).map(String::from));
            let mut recipes = Vec::new();
            if let Some(outcomes) = ex.get("outcomes").and_then(JsonValue::as_array) {
                for oc in outcomes {
                    let chance = oc.get("chance").and_then(JsonValue::as_f64).unwrap_or(0.0);
                    if chance <= 0.0 {
                        continue;
                    }
                    if let Some(items) = oc.get("items").and_then(JsonValue::as_array) {
                        for it in items {
                            if let Some(id) = it.get("selfId").and_then(JsonValue::as_i32_exact) {
                                if !recipes.contains(&id) {
                                    recipes.push(id);
                                }
                            }
                        }
                    }
                }
            }
            pools.push(ContractPool {
                name: opt_name,
                recipes,
            });
        }
    }
    (start_npc, pools)
}

fn recipe_contract_defs() -> &'static [ContractDef] {
    static DEFS: OnceLock<Vec<ContractDef>> = OnceLock::new();
    DEFS.get_or_init(|| {
        let root = parse_json(RECIPE_QUEST_CATALOG_JSON)
            .expect("valid embedded c4_high_grade_recipe_quests.json");
        let mk = |id: i32,
                  source_id: i32,
                  npc_override: Option<i32>,
                  name: &str,
                  level: i32,
                  party_kill_credit: bool,
                  requires_contract_id: Option<i32>,
                  brief: &str,
                  pool_names: &[&str],
                  hunts: Vec<ContractHunt>,
                  next_contract: Option<NextContractRef>| {
            let (src_npc, pools) = parse_recipe_pools(&root, source_id, pool_names);
            let mut reward_ids = Vec::new();
            for p in &pools {
                for &rid in &p.recipes {
                    if !reward_ids.contains(&rid) {
                        reward_ids.push(rid);
                    }
                }
            }
            ContractDef {
                id,
                name: name.to_string(),
                npc: npc_override.unwrap_or(src_npc),
                level,
                brief: brief.to_string(),
                party_kill_credit,
                requires_contract_id,
                hunts,
                pools,
                reward_ids,
                next_contract,
            }
        };
        vec![
            mk(
                1007,
                358,
                None,
                "Scout the Forbidden Gateway",
                63,
                false,
                None,
                "Aden needs an updated survey of the road through the Forbidden Gateway. Oltlin will exchange a completed patrol report for one shield or jewelry recipe.",
                &[],
                vec![ContractHunt {
                    name: "Forbidden Gateway patrol".to_string(),
                    targets: vec![672, 673],
                    count: 150,
                }],
                None,
            ),
            mk(
                1008,
                372,
                None,
                "Map the Tower Garrison",
                64,
                false,
                None,
                "Walderal is mapping which parts of the Tower of Insolence are still defended. Survey all three sections for a recipe from an armor set of your choice.",
                &[],
                vec![
                    ContractHunt {
                        name: "Lower garrison".to_string(),
                        targets: vec![817, 821, 825],
                        count: 60,
                    },
                    ContractHunt {
                        name: "Platinum Tribe posts".to_string(),
                        targets: vec![823, 826, 827, 828, 829],
                        count: 45,
                    },
                    ContractHunt {
                        name: "Upper garrison".to_string(),
                        targets: vec![830, 831, 1062, 1069],
                        count: 45,
                    },
                ],
                None,
            ),
            mk(
                1009,
                375,
                None,
                "Chart the Deep Lair",
                65,
                false,
                None,
                "Manakia needs a count of Cave Howlers and Kariks in the deepest passages of Antharas' Lair. Bring back your survey for one robe recipe.",
                &[],
                vec![
                    ContractHunt {
                        name: "Cave passages".to_string(),
                        targets: vec![624],
                        count: 60,
                    },
                    ContractHunt {
                        name: "Karik tunnels".to_string(),
                        targets: vec![629],
                        count: 45,
                    },
                ],
                None,
            ),
            mk(
                1010,
                617,
                Some(8274),
                "Survey the Furnace Road",
                74,
                true,
                None,
                "Fundin is planning a supply route through the Forge of the Gods. Survey the entrance from Goddard and the tunnels beyond it for one S-grade weapon recipe.",
                &[],
                vec![
                    ContractHunt {
                        name: "Forge entrance".to_string(),
                        targets: vec![1376, 1377, 1378, 1394, 1652],
                        count: 120,
                    },
                    ContractHunt {
                        name: "Tepra tunnels".to_string(),
                        targets: vec![1379, 1380, 1381, 1653],
                        count: 80,
                    },
                ],
                None,
            ),
            mk(
                1011,
                619,
                Some(8263),
                "Survey the Imperial Guard",
                74,
                true,
                None,
                "Liesel is preparing a survey of the Imperial Tomb. File separate counts for the entrance creatures and the imperial garrison for one S-grade weapon recipe.",
                &[],
                vec![
                    ContractHunt {
                        name: "Tomb entrance".to_string(),
                        targets: vec![1396, 1397, 1398, 1399, 1402, 1403],
                        count: 120,
                    },
                    ContractHunt {
                        name: "Imperial garrison".to_string(),
                        targets: vec![1406, 1407, 1408, 1409, 1414, 1415, 1416, 1417],
                        count: 80,
                    },
                ],
                None,
            ),
            mk(
                1012,
                376,
                Some(90002),
                "Map the Upper Caverns",
                51,
                true,
                None,
                "Mara is drawing a safe route through the upper galleries of the Giants' Cave. Count the creatures on both stretches of the route and bring her your survey for an A-grade armor recipe.",
                &["Tallum Robe Pieces", "Light Body Armor", "Heavy Body Armor", "Leg Armor"],
                vec![
                    ContractHunt {
                        name: "Upper galleries".to_string(),
                        targets: vec![647, 648],
                        count: 60,
                    },
                    ContractHunt {
                        name: "Side chambers".to_string(),
                        targets: vec![649, 650],
                        count: 40,
                    },
                ],
                Some(NextContractRef {
                    id: 1013,
                    name: "Survey the Lower Vaults".to_string(),
                    level: 57,
                }),
            ),
            mk(
                1013,
                377,
                Some(90002),
                "Survey the Lower Vaults",
                57,
                true,
                Some(1012),
                "The upper route is on the map. Survey the lower passages held by the Lesser Giants. Mara will let you choose a category for your A-grade armor recipe.",
                &["Light Body Armor", "Heavy Body Armor"],
                vec![
                    ContractHunt {
                        name: "Lower passages".to_string(),
                        targets: vec![654, 656],
                        count: 60,
                    },
                    ContractHunt {
                        name: "Elder chambers".to_string(),
                        targets: vec![657, 658],
                        count: 40,
                    },
                ],
                None,
            ),
        ]
    })
}

struct RecipeContractHandler {
    def: ContractDef,
    npcs: Vec<i32>,
    kill_npcs: Vec<i32>,
}

impl RecipeContractHandler {
    fn new(def: ContractDef) -> Self {
        let npcs = vec![def.npc];
        let mut kill_npcs = Vec::new();
        for h in &def.hunts {
            for &t in &h.targets {
                if !kill_npcs.contains(&t) {
                    kill_npcs.push(t);
                }
            }
        }
        Self {
            def,
            npcs,
            kill_npcs,
        }
    }

    fn effective_def(&self, world_data: &LoadedWorldData) -> ContractDef {
        if world_data.recipes_by_item_id.is_empty() {
            return self.def.clone();
        }
        let mut def = self.def.clone();
        for p in &mut def.pools {
            let filtered: Vec<i32> = p
                .recipes
                .iter()
                .copied()
                .filter(|&rid| world_data.recipes_by_item_id.contains_key(&rid))
                .collect();
            if !filtered.is_empty() {
                p.recipes = filtered;
            }
        }
        def
    }

    fn build_context(
        &self,
        row: Option<&CharacterQuestRecord>,
        level: i32,
        quest_states: &[CharacterQuestRecord],
    ) -> ContractContext {
        let status = row
            .map(|r| QuestStatus::parse(&r.state))
            .unwrap_or(QuestStatus::Created);
        let variables = row.map(|r| r.variables.clone()).unwrap_or_default();
        let kills = parse_kills_u32(variables.get("kills_json").map(String::as_str));
        let reward_id = variables
            .get("rewardId")
            .and_then(|s| s.parse::<i32>().ok())
            .unwrap_or(0);
        let completed_once = variables
            .get("completedOnce")
            .is_some_and(|s| s == "1");
        let required_contract_completed_once = self.def.requires_contract_id.is_some_and(|req| {
            quest_states
                .iter()
                .any(|r| r.quest_id == req && r.variables.get("completedOnce").is_some_and(|s| s == "1"))
        });
        ContractContext {
            status,
            kills,
            reward_id,
            completed_once,
            variables,
            level,
            required_contract_completed_once,
        }
    }
}

impl QuestHandler for RecipeContractHandler {
    fn id(&self) -> i32 {
        self.def.id
    }
    fn name(&self) -> &str {
        &self.def.name
    }
    fn npcs(&self) -> &[i32] {
        &self.npcs
    }
    fn start_npcs(&self) -> &[i32] {
        &self.npcs
    }
    fn kill_npcs(&self) -> &[i32] {
        &self.kill_npcs
    }
    fn client_journal(&self) -> bool {
        false
    }
    fn can_talk(&self, ctx: &ActorContext, _npc_id: i32) -> bool {
        let cctx = self.build_context(None, ctx.level, &[]);
        recipe_contract::can_talk(&self.def, &cctx)
    }
    fn can_talk_with_states(
        &self,
        ctx: &ActorContext,
        _npc_id: i32,
        quest_states: &[CharacterQuestRecord],
    ) -> bool {
        let row = quest_record(quest_states, self.def.id);
        let cctx = self.build_context(row, ctx.level, quest_states);
        recipe_contract::can_talk(&self.def, &cctx)
    }
    fn event_permits_npc(&self, event: &str, npc_id: i32) -> bool {
        recipe_contract::event_npc(&self.def, event) == Some(npc_id)
    }
    fn on_talk(
        &self,
        ctx: &ActorContext,
        _npc_id: i32,
        names: &WorldNameLookup<'_>,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        let row = CharacterQuestRecord {
            quest_id: self.def.id,
            state: ctx.status.as_str().to_string(),
            variables: ctx.variables.clone(),
        };
        let cctx = self.build_context(Some(&row), ctx.level, &[]);
        QuestOutcome::HtmlOnly {
            html: recipe_contract::on_talk(&self.def, &cctx, names),
        }
    }
    fn on_talk_with_states(
        &self,
        ctx: &ActorContext,
        _npc_id: i32,
        quest_states: &[CharacterQuestRecord],
        names: &WorldNameLookup<'_>,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        let row = quest_record(quest_states, self.def.id);
        let cctx = self.build_context(row, ctx.level, quest_states);
        QuestOutcome::HtmlOnly {
            html: recipe_contract::on_talk(&self.def, &cctx, names),
        }
    }
    fn on_event(
        &self,
        _ctx: &ActorContext,
        _event: &str,
        _names: &WorldNameLookup<'_>,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        QuestOutcome::None
    }
    fn on_event_at_npc(
        &self,
        ctx: &ActorContext,
        _npc_id: i32,
        event: &str,
        quest_states: &[CharacterQuestRecord],
        names: &WorldNameLookup<'_>,
        rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        let row = quest_record(quest_states, self.def.id);
        let cctx = self.build_context(row, ctx.level, quest_states);
        let mut r = rng;
        recipe_contract::on_event(&self.def, &cctx, event, names, &mut r)
    }
    fn on_kill(
        &self,
        ctx: &ActorContext,
        npc_id: i32,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        let row = CharacterQuestRecord {
            quest_id: self.def.id,
            state: ctx.status.as_str().to_string(),
            variables: ctx.variables.clone(),
        };
        let cctx = self.build_context(Some(&row), ctx.level, &[]);
        recipe_contract::on_kill(&self.def, &cctx, npc_id)
    }
    fn on_abort(&self, ctx: &ActorContext) -> QuestStepSpec {
        let row = CharacterQuestRecord {
            quest_id: self.def.id,
            state: ctx.status.as_str().to_string(),
            variables: ctx.variables.clone(),
        };
        let cctx = self.build_context(Some(&row), ctx.level, &[]);
        recipe_contract::on_abort(&cctx)
    }
    fn run_kill(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        npc_id: i32,
        hook: QuestHookTarget,
        outbound: &mut Vec<OutboundCmd>,
    ) -> bool {
        if hook.is_party_credit && !self.def.party_kill_credit {
            return true;
        }
        let (row, level, quest_states) = {
            let Some(sess) = state.sessions.get(&conn_id) else {
                return true;
            };
            let lvl = sess.actor.as_ref().map(|a| a.level).unwrap_or(1);
            let row = quest_record(&sess.quest_states, self.def.id).cloned();
            (row, lvl, sess.quest_states.clone())
        };
        let cctx = self.build_context(row.as_ref(), level, &quest_states);
        if let QuestOutcome::ApplyStep { step, sound, .. } =
            recipe_contract::on_kill(&self.def, &cctx, npc_id)
        {
            let _ = apply_step_and_notify(
                world_data,
                store,
                state,
                conn_id,
                char_id,
                self.def.id,
                row.as_ref(),
                &step,
                sound,
                outbound,
            );
        }
        true
    }
    fn run_event(
        &self,
        runtime: &GameRuntime,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        _npc_id: i32,
        event: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) -> Option<Option<String>> {
        let (quest_states, row, actor_level) = {
            let sess = state.sessions.get(&conn_id)?;
            let level = sess.actor.as_ref().map(|a| a.level).unwrap_or(1);
            let row = quest_record(&sess.quest_states, self.def.id).cloned();
            (sess.quest_states.clone(), row, level)
        };
        let def = self.effective_def(&runtime.world_data);
        let cctx = self.build_context(row.as_ref(), actor_level, &quest_states);
        let names = WorldNameLookup {
            world_data: &runtime.world_data,
        };
        if event == "claim" {
            if cctx.status != QuestStatus::Started || cctx.reward_id == 0 {
                return Some(None);
            }
            let reward_id = cctx.reward_id;
            let max_load = actor_or_class_max_load(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                char_id,
            );
            let mut next_vars = BTreeMap::new();
            next_vars.insert("completedOnce".to_string(), "1".to_string());
            let step = step_with_vars(
                QuestStatus::Created,
                next_vars,
                vec![],
                vec![(reward_id, 1)],
                0,
                0,
            );
            let extras = QuestStepExtras {
                check_capacity_max_load: Some(max_load),
                ..Default::default()
            };
            if let Err(code) = apply_step_with_extras_and_notify(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                char_id,
                def.id,
                row.as_ref(),
                &step,
                &extras,
                Some("ItemSound.quest_finish"),
                outbound,
            ) {
                if matches!(
                    code.as_str(),
                    "quest_reward_slots" | "quest_reward_weight" | "quest_reward_stack"
                ) {
                    let msg = recipe_contract::capacity_message(&code)
                        .unwrap_or("Make room in your inventory to collect the recipe.");
                    return Some(Some(recipe_contract::pending_page(&def, reward_id, msg, &names)));
                }
                return Some(Some(recipe_contract::pending_page(
                    &def,
                    reward_id,
                    "Could not collect the recipe right now. Please try again.",
                    &names,
                )));
            }
            return Some(Some(recipe_contract::post_claim_page(&def, reward_id, actor_level, &names)));
        }
        let mut rng = || state.npc_world.rng.next_f64();
        let outcome = recipe_contract::on_event(&def, &cctx, event, &names, &mut rng);
        match outcome {
            QuestOutcome::None => Some(None),
            QuestOutcome::HtmlOnly { html } => Some(Some(html)),
            QuestOutcome::Abort { step, html } => {
                let ok = apply_step_and_notify(
                    &runtime.world_data,
                    &runtime.store,
                    state,
                    conn_id,
                    char_id,
                    def.id,
                    row.as_ref(),
                    &step,
                    None,
                    outbound,
                );
                Some(if ok { html } else { None })
            }
            QuestOutcome::ApplyStep { step, sound, html, .. } => {
                let ok = apply_step_and_notify(
                    &runtime.world_data,
                    &runtime.store,
                    state,
                    conn_id,
                    char_id,
                    def.id,
                    row.as_ref(),
                    &step,
                    sound,
                    outbound,
                );
                Some(if ok { html } else { None })
            }
        }
    }
}

// =========================================================================
// 4b. RecipeQuestSHandler (Q619, Q620, Q621, Q622 — NA/EN C4 656)
// =========================================================================

struct RecipeQuestSHandler {
    id: i32,
    meta: &'static RecipeQuestSMeta,
}

impl RecipeQuestSHandler {
    fn new(id: i32) -> Option<Self> {
        Some(Self {
            id,
            meta: recipe_quests_s::meta(id)?,
        })
    }
}

impl QuestHandler for RecipeQuestSHandler {
    fn id(&self) -> i32 {
        self.id
    }
    fn name(&self) -> &str {
        self.meta.name
    }
    fn npcs(&self) -> &[i32] {
        self.meta.npcs
    }
    fn start_npcs(&self) -> &[i32] {
        self.meta.start_npcs
    }
    fn kill_npcs(&self) -> &[i32] {
        self.meta.kill_npcs
    }
    fn client_journal(&self) -> bool {
        true
    }
    fn client_condition_override(
        &self,
        _ctx: &ActorContext,
        row: &CharacterQuestRecord,
    ) -> Option<i32> {
        recipe_quests_s::client_condition(self.id, quest_cond(row))
    }
    fn can_talk(&self, ctx: &ActorContext, npc_id: i32) -> bool {
        recipe_quests_s::can_talk(self.id, ctx, npc_id)
    }
    fn can_talk_with_states(
        &self,
        ctx: &ActorContext,
        npc_id: i32,
        quest_states: &[CharacterQuestRecord],
    ) -> bool {
        let mut sctx = ctx.clone();
        sctx.status = quest_record(quest_states, self.id)
            .map(|r| QuestStatus::parse(&r.state))
            .unwrap_or(QuestStatus::Created);
        recipe_quests_s::can_talk(self.id, &sctx, npc_id)
    }
    fn event_permits_npc(&self, event: &str, npc_id: i32) -> bool {
        recipe_quests_s::event_permits_npc(self.id, event, npc_id)
    }
    fn on_talk(
        &self,
        ctx: &ActorContext,
        npc_id: i32,
        _names: &WorldNameLookup<'_>,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        recipe_quests_s::on_talk(self.id, ctx, npc_id)
    }
    fn on_event(
        &self,
        _ctx: &ActorContext,
        _event: &str,
        _names: &WorldNameLookup<'_>,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        QuestOutcome::None
    }
    fn on_event_at_npc(
        &self,
        ctx: &ActorContext,
        npc_id: i32,
        event: &str,
        _quest_states: &[CharacterQuestRecord],
        _names: &WorldNameLookup<'_>,
        rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        recipe_quests_s::on_event(self.id, ctx, npc_id, event, rng)
    }
    fn on_kill(
        &self,
        ctx: &ActorContext,
        npc_id: i32,
        rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        recipe_quests_s::on_kill(self.id, ctx, npc_id, rng)
    }
    fn on_abort(&self, ctx: &ActorContext) -> QuestStepSpec {
        recipe_quests_s::on_abort(self.id, ctx)
    }
}

// =========================================================================
// 5. ThirdProfessionHandler (Q1001)
// =========================================================================

struct ThirdProfessionHandler {
    npcs: Vec<i32>,
    kill_npcs: Vec<i32>,
}

impl ThirdProfessionHandler {
    fn new() -> Self {
        let npcs = TEMPLE_PRIEST_IDS.iter().map(|&id| id as i32).collect();
        let kill_npcs = third_profession::kill_npcs();
        Self { npcs, kill_npcs }
    }

    fn build_context(row: Option<&CharacterQuestRecord>, class_id: i32, level: i32) -> TrialContext {
        let status = row
            .map(|r| QuestStatus::parse(&r.state))
            .unwrap_or(QuestStatus::Created);
        let variables = row.map(|r| r.variables.clone()).unwrap_or_default();
        let cond = variables.get("cond").and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
        let kills = variables.get("kills").and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
        let target_class_id = variables
            .get("targetClassId")
            .and_then(|s| s.parse::<i32>().ok())
            .unwrap_or(0);
        TrialContext {
            status,
            class_id,
            level,
            cond,
            kills,
            target_class_id,
            variables,
        }
    }
}

impl QuestHandler for ThirdProfessionHandler {
    fn id(&self) -> i32 {
        third_profession::QUEST_ID
    }
    fn name(&self) -> &str {
        third_profession::QUEST_NAME
    }
    fn npcs(&self) -> &[i32] {
        &self.npcs
    }
    fn start_npcs(&self) -> &[i32] {
        &self.npcs
    }
    fn kill_npcs(&self) -> &[i32] {
        &self.kill_npcs
    }
    fn client_journal(&self) -> bool {
        false
    }
    fn can_talk(&self, ctx: &ActorContext, _npc_id: i32) -> bool {
        let row = CharacterQuestRecord {
            quest_id: third_profession::QUEST_ID,
            state: ctx.status.as_str().to_string(),
            variables: ctx.variables.clone(),
        };
        let tctx = Self::build_context(Some(&row), ctx.class_id, ctx.level);
        third_profession::can_talk(&tctx)
    }
    fn event_permits_npc(&self, event: &str, npc_id: i32) -> bool {
        third_profession::is_valid_event(event) && self.npcs.contains(&npc_id)
    }
    fn on_talk(
        &self,
        ctx: &ActorContext,
        _npc_id: i32,
        names: &WorldNameLookup<'_>,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        let row = CharacterQuestRecord {
            quest_id: third_profession::QUEST_ID,
            state: ctx.status.as_str().to_string(),
            variables: ctx.variables.clone(),
        };
        let tctx = Self::build_context(Some(&row), ctx.class_id, ctx.level);
        QuestOutcome::HtmlOnly {
            html: third_profession::on_talk(&tctx, names),
        }
    }
    fn on_event(
        &self,
        _ctx: &ActorContext,
        _event: &str,
        _names: &WorldNameLookup<'_>,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        QuestOutcome::None
    }
    fn on_kill(
        &self,
        ctx: &ActorContext,
        npc_id: i32,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        let row = CharacterQuestRecord {
            quest_id: third_profession::QUEST_ID,
            state: ctx.status.as_str().to_string(),
            variables: ctx.variables.clone(),
        };
        let tctx = Self::build_context(Some(&row), ctx.class_id, ctx.level);
        third_profession::on_kill(&tctx, npc_id)
    }
    fn on_abort(&self, _ctx: &ActorContext) -> QuestStepSpec {
        step_with_vars(QuestStatus::Created, BTreeMap::new(), vec![], vec![], 0, 0)
    }
    fn run_event(
        &self,
        runtime: &GameRuntime,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        _npc_id: i32,
        event: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) -> Option<Option<String>> {
        let (row, class_id, level) = {
            let sess = state.sessions.get(&conn_id)?;
            let actor = sess.actor.as_ref()?;
            let row = quest_record(&sess.quest_states, third_profession::QUEST_ID).cloned();
            (row, actor.class_id, actor.level)
        };
        let tctx = Self::build_context(row.as_ref(), class_id, level);
        let names = WorldNameLookup {
            world_data: &runtime.world_data,
        };
        match third_profession::on_event(&tctx, event, &names) {
            TrialEventOutcome::None => Some(None),
            TrialEventOutcome::HtmlOnly(html) => Some(Some(html)),
            TrialEventOutcome::ApplyStep { step, sound, html } => {
                let ok = apply_step_and_notify(
                    &runtime.world_data,
                    &runtime.store,
                    state,
                    conn_id,
                    char_id,
                    third_profession::QUEST_ID,
                    row.as_ref(),
                    &step,
                    sound,
                    outbound,
                );
                Some(if ok { Some(html) } else { None })
            }
            TrialEventOutcome::Abort { step, html } => {
                let ok = apply_step_and_notify(
                    &runtime.world_data,
                    &runtime.store,
                    state,
                    conn_id,
                    char_id,
                    third_profession::QUEST_ID,
                    row.as_ref(),
                    &step,
                    None,
                    outbound,
                );
                Some(if ok { Some(html) } else { None })
            }
            TrialEventOutcome::TriggerFinish => {
                let target_class = tctx.target_class_id;
                if level < third_profession::MIN_LEVEL
                    || third_profession::by_third_class(target_class).is_none()
                    || runtime
                        .store
                        .lock()
                        .ok()
                        .is_some_and(|st| st.active_subclass_index(char_id) != 0)
                {
                    return Some(None);
                }
                let finish_step = step_with_vars(
                    QuestStatus::Completed,
                    tctx.variables.clone(),
                    vec![],
                    vec![],
                    0,
                    0,
                );
                let extras = QuestStepExtras {
                    promote_class_to: Some(target_class),
                    ..Default::default()
                };
                if apply_step_with_extras_and_notify(
                    &runtime.world_data,
                    &runtime.store,
                    state,
                    conn_id,
                    char_id,
                    third_profession::QUEST_ID,
                    row.as_ref(),
                    &finish_step,
                    &extras,
                    Some("ItemSound.quest_finish"),
                    outbound,
                )
                .is_err()
                {
                    return Some(None);
                }
                let updated_row = state
                    .sessions
                    .get(&conn_id)
                    .and_then(|s| quest_record(&s.quest_states, third_profession::QUEST_ID).cloned());
                let updated_ctx = Self::build_context(updated_row.as_ref(), target_class, level);
                Some(Some(third_profession::on_talk(&updated_ctx, &names)))
            }
            TrialEventOutcome::TriggerRefresh => {
                if refresh_character_class_skills(
                    &runtime.world_data,
                    &runtime.store,
                    state,
                    conn_id,
                    char_id,
                    class_id,
                    level,
                    outbound,
                )
                .is_err()
                {
                    return Some(Some(
                        "<html><body>Third Profession Field Trial<br><br>Could not refresh profession skills. Try again later.</body></html>".to_string(),
                    ));
                }
                let updated_ctx = Self::build_context(row.as_ref(), class_id, level);
                Some(Some(third_profession::on_talk(&updated_ctx, &names)))
            }
        }
    }
}


/// Executes the real host context builder for `family` against an isolated
/// in-memory/temp `WorldStore` + `WorldState` populated with non-default values,
/// returning only the field groups whose live runtime propagation succeeded.
pub fn probe_quest_family_context_fields(family: &str) -> Result<Vec<&'static str>, String> {
    use std::time::{SystemTime, UNIX_EPOCH};
    use super::*;
    use crate::persistence::{NewCharacterSpec, NewItemSpec};

    struct TempDirGuard(std::path::PathBuf);
    impl Drop for TempDirGuard {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    if family == "forestWatch" {
        return super::quests::probe_forest_watch_context();
    }

    let tmp_dir = std::env::temp_dir().join(format!(
        "l2solo_qfam_probe_{}_{}_{}",
        family,
        std::process::id(),
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0)
    ));
    std::fs::create_dir_all(&tmp_dir).map_err(|e| format!("create temp dir: {e}"))?;
    let _guard = TempDirGuard(tmp_dir.clone());

    let data_dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let world_data = Arc::new(
        LoadedWorldData::load_from_dir(&data_dir)
            .map_err(|e| format!("load world data: {e:?}"))?,
    );
    let (mut raw_store, _) = WorldStore::open(&tmp_dir.join("probe.sqlite"))
        .map_err(|e| format!("open temp sqlite: {e}"))?;
    raw_store.set_world_data(Arc::clone(&world_data));
    raw_store
        .ensure_account("headless_1", "test")
        .map_err(|e| format!("ensure_account: {e}"))?;
    let char_id = raw_store
        .create_character(NewCharacterSpec {
            username: "headless_1".to_string(),
            name: "ProbeHero".to_string(),
            class_id: 2,
            race: 0,
            sex: 0,
            face: 0,
            hair: 0,
            hair_color: 0,
            level: 55,
            hp: 500.0,
            max_hp: 500.0,
            mp: 300.0,
            max_mp: 300.0,
            cp: 100.0,
            max_cp: 100.0,
            loc_x: 111,
            loc_y: 222,
            loc_z: -333,
            starter_items: vec![NewItemSpec {
                self_id: 3500,
                name: "Dragonflute".to_string(),
                amount: 1,
                equipped: false,
                slot: 0,
                class1: 0,
                class2: 0,
            }],
            starter_skills: vec![],
            starter_shortcuts: vec![],
        })
        .map_err(|e| format!("create_character: {e}"))?
        .id;
    raw_store
        .update_character_pvp_pk_karma(char_id, 0, 3, 100)
        .map_err(|e| format!("update pk: {e}"))?;
    let ctrl_item_id = raw_store
        .character_by_id(char_id)
        .and_then(|c| c.items.iter().find(|it| it.self_id == 3500).map(|it| it.id))
        .ok_or_else(|| "missing hatchling control item 3500".to_string())?;
    let ch = raw_store
        .character_by_id(char_id)
        .ok_or_else(|| "missing probe character".to_string())?;
    let (_, mut view) = super::packets::build_user_info_and_view_with_stats(&ch, &world_data, 0, false);
    view.paperdoll[7].self_id = 1181;
    let store = Arc::new(Mutex::new(raw_store));

    let wall_clock = WallClock::new();
    let start_ms = wall_clock.now_ms();
    let mut state = WorldState {
        sim: WorldSim::default(),
        sessions: HashMap::new(),
        char_to_conn: HashMap::new(),
        hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE)
            .map_err(|e| format!("hot_world: {e:?}"))?,
        aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE)
            .map_err(|e| format!("aoi_grid: {e:?}"))?,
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
    state.sim.config.general.quest_adena_rate = Some(5.0);
    let _ = state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
        entity_id: char_id as u32,
        flags: l2_hot_world_core::FLAG_ALIVE,
        hp: 500.0,
        max_hp: 500.0,
        mp: 300.0,
        max_mp: 300.0,
        cp: 100.0,
        max_cp: 100.0,
        hp_regen: 0.0,
        mp_regen: 0.0,
        cp_regen: 0.0,
        x: 111.0,
        y: 222.0,
        z: -333.0,
        move_speed: 120.0,
        aggro_radius: 0.0,
        aggro_eligible_at_ms: 0,
        lod_tier: 0,
    });
    let conn_id = 1u64;
    let mut sess = ConnSession::new([0u8; 8]);
    sess.phase = ConnPhase::InWorld;
    sess.selected_char_id = Some(char_id);
    sess.actor = Some(view);
    sess.mount_npc_id = 12526;
    sess.active_npc_talk = Some(ActiveNpcTalk {
        self_id: 7379,
        object_id: 0,
        name: "ProbeNpc".to_string(),
        title: String::new(),
    });
    let mut q37_vars = BTreeMap::new();
    q37_vars.insert("cond".to_string(), "5".to_string());
    sess.quest_states.push(CharacterQuestRecord {
        quest_id: 37,
        state: "started".to_string(),
        variables: q37_vars,
    });
    state.sessions.insert(conn_id, sess);
    state.char_to_conn.insert(char_id, conn_id);

    let mut verified = Vec::new();
    match family {
        "scripted" => {
            let npc_tmpl = world_data
                .npc_templates
                .get(&1)
                .ok_or_else(|| "missing npc 1".to_string())?;
            let spoil_oid = state.npc_world.allocate_id();
            state.npc_world.npcs.insert(
                spoil_oid,
                NpcInstance {
                    id: spoil_oid,
                    template: Arc::clone(npc_tmpl),
                    blueprint: None,
                    head: 0,
                    dead: false,
                    state_run: false,
                    show_summon_animation: false,
                    state_attack: false,
                    combat: None,
                    spoil: Some(super::npc_world::NpcSpoilState {
                        spoiled: true,
                        swept: false,
                        spoiler_id: char_id,
                        spoiled_at_ms: start_ms,
                    }),
                    sown: None,
                    home_x: 0,
                    home_y: 0,
                    home_z: 0,
                },
            );
            let hook = QuestHookTarget {
                npc_object_id: Some(spoil_oid),
                ..QuestHookTarget::none()
            };
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_string(), "7".to_string());
            let row = CharacterQuestRecord {
                quest_id: 403,
                state: "started".to_string(),
                variables: vars,
            };
            let q403 = ScriptedQuestHandler::new(403)
                .ok_or_else(|| "ScriptedQuestHandler(403) missing".to_string())?;
            let sctx = q403
                .build_context(&store, &state, conn_id, char_id, Some(&row), hook)
                .ok_or_else(|| "Q403 build_context returned None".to_string())?;
            if sctx.equipped_weapon_id == 1181 {
                verified.push("equipped_weapon_id");
            }
            if sctx.npc_is_spoil {
                verified.push("npc_is_spoil");
            }
            if sctx.variables.get("cond").copied() == Some(7) {
                verified.push("int_vars");
            }
            let q34 = ScriptedQuestHandler::new(34)
                .ok_or_else(|| "ScriptedQuestHandler(34) missing".to_string())?;
            let sctx34 = q34
                .build_context(&store, &state, conn_id, char_id, Some(&row), hook)
                .ok_or_else(|| "Q34 build_context returned None".to_string())?;
            if sctx34.formal_cond == 5 {
                verified.push("formal_cond");
            }
            Ok(verified)
        }
        "midQuest" => {
            let base_tmpl = world_data
                .npc_templates
                .get(&1)
                .ok_or_else(|| "missing base npc template 1".to_string())?;
            let mut sin_tmpl = (**base_tmpl).clone();
            sin_tmpl.self_id = 12564;
            let sin_oid = state.npc_world.allocate_id();
            state.npc_world.npcs.insert(
                sin_oid,
                NpcInstance {
                    id: sin_oid,
                    template: Arc::new(sin_tmpl),
                    blueprint: None,
                    head: 0,
                    dead: false,
                    state_run: false,
                    show_summon_animation: false,
                    state_attack: false,
                    combat: None,
                    spoil: None,
                    sown: None,
                    home_x: 111,
                    home_y: 222,
                    home_z: -333,
                },
            );
            let mut ss = super::summon::SummonState::new_servitor(
                char_id, 0, super::summon::SummonControlMode::Idle, true,
                60_000, 60_000, 0, 0, 0, 0, 0, 0, 0, 0,
            );
            ss.is_pet = true;
            ss.pet_level = 55;
            ss.control_item_id = Some(ctrl_item_id);
            state.npc_world.summons.insert(sin_oid, ss);
            state.npc_world.owner_to_summon.insert(char_id, sin_oid);
            let row = CharacterQuestRecord {
                quest_id: 422,
                state: "started".to_string(),
                variables: BTreeMap::new(),
            };
            let q422 = MidQuestHandler::new(422)
                .ok_or_else(|| "MidQuestHandler(422) missing".to_string())?;
            let m422 = q422
                .build_context(&store, &state, conn_id, char_id, Some(&row), 42)
                .ok_or_else(|| "Q422 build_context returned None".to_string())?;
            if m422.pk_count == 3 {
                verified.push("pk_count");
            }
            if m422.sin_eater_level == 55 && m422.sin_eater_summoned {
                verified.push("sin_eater_level");
            }
            if m422.active_npc_talk_id == 7379 {
                verified.push("active_npc_talk_id");
            }
            if m422.kill_npc_level == 42 {
                verified.push("kill_npc_level");
            }
            if (m422.quest_adena_rate - 5.0).abs() < 1e-6 {
                verified.push("quest_adena_rate");
            }
            let q635 = MidQuestHandler::new(635)
                .ok_or_else(|| "MidQuestHandler(635) missing".to_string())?;
            let m635 = q635
                .build_context(&store, &state, conn_id, char_id, Some(&row), 42)
                .ok_or_else(|| "Q635 build_context returned None".to_string())?;
            if m635.active_quest_count == 1 {
                verified.push("active_quest_count");
            }
            state.npc_world.quest_spawns.insert(
                sin_oid,
                super::npc_world::QuestOwnedSpawn {
                    owner_char_id: char_id,
                    quest_id: 340,
                    template_id: 7989,
                    despawn_at_ms: u64::MAX,
                },
            );
            let q340 = MidQuestHandler::new(340)
                .ok_or_else(|| "MidQuestHandler(340) missing".to_string())?;
            let m340 = q340
                .build_context(&store, &state, conn_id, char_id, Some(&row), 42)
                .ok_or_else(|| "Q340 build_context returned None".to_string())?;
            if m340.owned_spawns.contains(&7989) {
                verified.push("owned_spawns");
            }
            Ok(verified)
        }
        "secondProf" => {
            let herod_oid = state.npc_world.allocate_id();
            let herod_tmpl = world_data
                .npc_templates
                .get(&5119)
                .ok_or_else(|| "missing Herod 5119".to_string())?;
            state.npc_world.npcs.insert(
                herod_oid,
                NpcInstance {
                    id: herod_oid,
                    template: Arc::clone(herod_tmpl),
                    blueprint: None,
                    head: 0,
                    dead: false,
                    state_run: false,
                    show_summon_animation: false,
                    state_attack: false,
                    combat: None,
                    spoil: None,
                    sown: None,
                    home_x: 111,
                    home_y: 222,
                    home_z: -333,
                },
            );
            state.npc_world.quest_spawns.insert(
                herod_oid,
                super::npc_world::QuestOwnedSpawn {
                    owner_char_id: char_id,
                    quest_id: 212,
                    template_id: 5119,
                    despawn_at_ms: u64::MAX,
                },
            );
            if let Some(s) = state.sessions.get_mut(&conn_id) {
                if let Some(t) = s.active_npc_talk.as_mut() {
                    t.object_id = herod_oid;
                }
            }
            let hook = QuestHookTarget {
                npc_object_id: Some(herod_oid),
                ..QuestHookTarget::none()
            };
            let q212 = SecondProfQuestHandler::new(212)
                .ok_or_else(|| "SecondProfQuestHandler(212) missing".to_string())?;
            let c212 = q212
                .build_context(&store, &state, conn_id, char_id, None, 5119, hook)
                .ok_or_else(|| "Q212 build_context returned None".to_string())?;
            if c212.actor_id == char_id {
                verified.push("actor_id");
            }
            if c212.actor_coords == [111, 222, -333] {
                verified.push("coords");
            }
            if c212.actor_mounted {
                verified.push("mounted");
            }
            if c212.equipped_weapon_id == 1181 {
                verified.push("equipped_weapon_id");
            }
            if c212.active_npc_talk_id == 7379 && c212.active_npc_talk_owned {
                verified.push("active_npc");
            }
            if c212.target_npc_id == 5119 && c212.target_npc_owned {
                verified.push("target_npc");
            }
            if c212.has_living_personal_spawn {
                verified.push("has_living_personal_spawn");
            }
            if (c212.quest_adena_rate - 5.0).abs() < 1e-6 {
                verified.push("quest_adena_rate");
            }

            let h_tmpl = world_data
                .npc_templates
                .get(&12311)
                .ok_or_else(|| "missing Hatchling 12311".to_string())?;
            let h_oid = state.npc_world.allocate_id();
            let _ = state.hot_world.upsert_entity(l2_hot_world_core::EntitySpec {
                entity_id: h_oid,
                flags: l2_hot_world_core::FLAG_ALIVE,
                hp: 100.0,
                max_hp: 100.0,
                mp: 50.0,
                max_mp: 50.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: 111.0,
                y: 222.0,
                z: -333.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            });
            state.npc_world.npcs.insert(
                h_oid,
                NpcInstance {
                    id: h_oid,
                    template: Arc::clone(h_tmpl),
                    blueprint: None,
                    head: 0,
                    dead: false,
                    state_run: false,
                    show_summon_animation: false,
                    state_attack: false,
                    combat: None,
                    spoil: None,
                    sown: None,
                    home_x: 111,
                    home_y: 222,
                    home_z: -333,
                },
            );
            let mut hs = super::summon::SummonState::new_servitor(
                char_id, 0, super::summon::SummonControlMode::Idle, true,
                60_000, 60_000, 0, 0, 0, 0, 0, 0, 0, 0,
            );
            hs.is_pet = true;
            hs.pet_level = 55;
            hs.control_item_id = Some(ctrl_item_id);
            state.npc_world.summons.insert(h_oid, hs);
            state.npc_world.owner_to_summon.insert(char_id, h_oid);
            let q230 = SecondProfQuestHandler::new(230)
                .ok_or_else(|| "SecondProfQuestHandler(230) missing".to_string())?;
            let c230 = q230
                .build_context(&store, &state, conn_id, char_id, None, 0, hook)
                .ok_or_else(|| "Q230 build_context returned None".to_string())?;
            if c230.has_active_summon {
                verified.push("has_active_summon");
            }
            let mut vars421 = BTreeMap::new();
            vars421.insert("controlId".to_string(), ctrl_item_id.to_string());
            let row421 = CharacterQuestRecord {
                quest_id: 421,
                state: "started".to_string(),
                variables: vars421,
            };
            let q421 = SecondProfQuestHandler::new(421)
                .ok_or_else(|| "SecondProfQuestHandler(421) missing".to_string())?;
            let pet_hook = QuestHookTarget {
                source_id: Some(h_oid),
                ..QuestHookTarget::none()
            };
            let c421 = q421
                .build_context(&store, &state, conn_id, char_id, Some(&row421), 0, pet_hook)
                .ok_or_else(|| "Q421 build_context returned None".to_string())?;
            if c421.hatchling_valid_nearby
                && c421.hatchling_control_id == ctrl_item_id
                && c421.source_is_valid_pet
            {
                verified.push("pet_fields");
            }
            Ok(verified)
        }
        "thirdProf" => {
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_string(), "2".to_string());
            vars.insert("kills".to_string(), "6".to_string());
            vars.insert("targetClassId".to_string(), "88".to_string());
            let row = CharacterQuestRecord {
                quest_id: third_profession::QUEST_ID,
                state: "started".to_string(),
                variables: vars,
            };
            let tctx = ThirdProfessionHandler::build_context(Some(&row), 2, 76);
            if tctx.class_id == 2 {
                verified.push("class");
            }
            if tctx.cond == 2 {
                verified.push("cond");
            }
            if tctx.kills == 6 {
                verified.push("kills");
            }
            if tctx.target_class_id == 88 {
                verified.push("target_class");
            }
            Ok(verified)
        }
        "recipeContract" => {
            let mut base_def = recipe_contract_defs()
                .first()
                .cloned()
                .ok_or_else(|| "no recipe contract definitions".to_string())?;
            base_def.requires_contract_id = Some(1007);
            let handler = RecipeContractHandler::new(base_def);
            let mut vars = BTreeMap::new();
            vars.insert("kills_json".to_string(), "[3,4]".to_string());
            vars.insert("rewardId".to_string(), "5001".to_string());
            vars.insert("completedOnce".to_string(), "1".to_string());
            let row = CharacterQuestRecord {
                quest_id: handler.def.id,
                state: "started".to_string(),
                variables: vars,
            };
            let mut req_vars = BTreeMap::new();
            req_vars.insert("completedOnce".to_string(), "1".to_string());
            let req_row = CharacterQuestRecord {
                quest_id: 1007,
                state: "completed".to_string(),
                variables: req_vars,
            };
            let cctx = handler.build_context(Some(&row), 70, &[req_row]);
            if cctx.kills == vec![3, 4] {
                verified.push("kills");
            }
            if cctx.reward_id == 5001 {
                verified.push("reward_choice");
            }
            if cctx.completed_once {
                verified.push("completed_once");
            }
            if cctx.required_contract_completed_once {
                verified.push("required_contract");
            }
            Ok(verified)
        }
        _ => Err(format!("unknown quest family '{family}'")),
    }
}

// =========================================================================
// 6. RecipeQuestAHandler (NA/EN C4 A-grade recipe quests Q358/372/375/376/377)
// =========================================================================

struct RecipeQuestAHandler {
    inner: MidQuestHandler,
}

impl RecipeQuestAHandler {
    fn new(id: i32) -> Option<Self> {
        let meta = recipe_quests_a::meta(id)?;
        Some(Self {
            inner: MidQuestHandler { id, meta },
        })
    }
}

impl QuestHandler for RecipeQuestAHandler {
    fn id(&self) -> i32 {
        self.inner.id
    }
    fn name(&self) -> &str {
        self.inner.meta.name
    }
    fn npcs(&self) -> &[i32] {
        self.inner.meta.npcs
    }
    fn start_npcs(&self) -> &[i32] {
        self.inner.meta.start_npcs
    }
    fn kill_npcs(&self) -> &[i32] {
        self.inner.meta.kill_npcs
    }
    fn client_journal(&self) -> bool {
        true
    }
    fn can_talk(&self, ctx: &ActorContext, npc_id: i32) -> bool {
        self.can_talk_with_subclass(ctx, npc_id, &[], false)
    }
    fn can_talk_with_subclass(
        &self,
        ctx: &ActorContext,
        _npc_id: i32,
        quest_states: &[CharacterQuestRecord],
        is_subclass: bool,
    ) -> bool {
        let completed_quests = quest_states
            .iter()
            .filter(|r| r.state == "completed")
            .map(|r| r.quest_id)
            .collect();
        let mctx = MidQuestContext {
            status: ctx.status,
            variables: ctx.variables.clone(),
            level: ctx.level,
            race: ctx.race,
            class_id: ctx.class_id,
            is_subclass,
            quest_adena_rate: ctx.quest_adena_rate,
            completed_quests,
            item_counts: ctx.item_counts.clone(),
            unequipped_item_counts: ctx.unequipped_item_counts.clone(),
            ..Default::default()
        };
        recipe_quests_a::can_talk(self.inner.id, &mctx)
    }
    fn event_permits_npc(&self, event: &str, npc_id: i32) -> bool {
        match recipe_quests_a::event_npcs(self.inner.id, event) {
            MidEventNpcs::None => false,
            MidEventNpcs::One(id) => id == npc_id,
            MidEventNpcs::Many(ids) => ids.contains(&npc_id),
        }
    }
    fn on_talk(
        &self,
        _ctx: &ActorContext,
        _npc_id: i32,
        _names: &WorldNameLookup<'_>,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        QuestOutcome::None
    }
    fn on_event(
        &self,
        _ctx: &ActorContext,
        _event: &str,
        _names: &WorldNameLookup<'_>,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        QuestOutcome::None
    }
    fn on_kill(
        &self,
        _ctx: &ActorContext,
        _npc_id: i32,
        _rng: &mut dyn FnMut() -> f64,
    ) -> QuestOutcome {
        QuestOutcome::None
    }
    fn on_abort(&self, _ctx: &ActorContext) -> QuestStepSpec {
        step_with_vars(QuestStatus::Created, BTreeMap::new(), vec![], vec![], 0, 0)
    }
    fn run_talk(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        npc_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) -> Option<Option<String>> {
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.inner.id).cloned());
        let mctx = self.inner.build_context(store, state, conn_id, char_id, row.as_ref(), 0)?;
        let outcome = recipe_quests_a::on_talk(self.inner.id, &mctx, npc_id);
        Some(
            self.inner
                .execute_outcome(world_data, store, state, conn_id, char_id, None, outcome, outbound),
        )
    }
    fn run_event(
        &self,
        runtime: &GameRuntime,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        _npc_id: i32,
        event: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) -> Option<Option<String>> {
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.inner.id).cloned());
        let mctx = self
            .inner
            .build_context(&runtime.store, state, conn_id, char_id, row.as_ref(), 0)?;
        let mut rng = || state.npc_world.rng.next_f64();
        let outcome = recipe_quests_a::on_event(self.inner.id, &mctx, event, &mut rng);
        Some(self.inner.execute_outcome(
            &runtime.world_data,
            &runtime.store,
            state,
            conn_id,
            char_id,
            None,
            outcome,
            outbound,
        ))
    }
    fn run_kill(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        npc_id: i32,
        hook: QuestHookTarget,
        outbound: &mut Vec<OutboundCmd>,
    ) -> bool {
        let kill_lvl = hook
            .npc_object_id
            .and_then(|oid| state.npc_world.npcs.get(&oid))
            .map(|n| n.template.level)
            .or_else(|| {
                u32::try_from(npc_id)
                    .ok()
                    .and_then(|u| world_data.npc_templates.get(&u).map(|t| t.level))
            })
            .unwrap_or(0);
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.inner.id).cloned());
        if let Some(mctx) =
            self.inner
                .build_context(store, state, conn_id, char_id, row.as_ref(), kill_lvl)
        {
            let mut rng = || state.npc_world.rng.next_f64();
            let outcome = recipe_quests_a::on_kill(self.inner.id, &mctx, npc_id, &mut rng);
            let (ok, _) = self.inner.execute_outcome_with_status(
                world_data,
                store,
                state,
                conn_id,
                char_id,
                hook.npc_object_id,
                outcome,
                outbound,
            );
            if !ok {
                eprintln!(
                    "l2-server: warning: Q{} run_kill outcome failed for char {} npc {}",
                    self.inner.id, char_id, npc_id
                );
            }
        }
        true
    }
    fn run_abort(
        &self,
        world_data: &LoadedWorldData,
        store: &Arc<Mutex<WorldStore>>,
        state: &mut WorldState,
        conn_id: u64,
        char_id: i64,
        outbound: &mut Vec<OutboundCmd>,
    ) -> Option<bool> {
        let row = state
            .sessions
            .get(&conn_id)
            .and_then(|s| quest_record(&s.quest_states, self.inner.id).cloned());
        let mctx = self.inner.build_context(store, state, conn_id, char_id, row.as_ref(), 0)?;
        let outcome = recipe_quests_a::on_abort(self.inner.id, &mctx);
        let (ok, _) = self.inner.execute_outcome_with_status(
            world_data,
            store,
            state,
            conn_id,
            char_id,
            None,
            outcome,
            outbound,
        );
        Some(ok)
    }
}
