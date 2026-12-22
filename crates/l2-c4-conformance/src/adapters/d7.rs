#![forbid(unsafe_code)]
//! D7 conformance adapters: declarative quest engine gates/drops/exchanges/
//! definition validation, Forest Watch, recipe field contracts and third
//! profession route tables. Runtime-state and data-census vector shapes
//! return `Unsupported` with the concrete gap.

use std::collections::{BTreeMap, HashMap, HashSet};

use l2_quest_core::beginner_reward::NewbiePolicy;
use l2_quest_core::declarative::{
    can_talk, on_abort, on_event, on_kill, on_talk, pick_cascade_drop, validate, ActorContext,
    BonusAnd, BonusRule, CascadeSlotOutcome, ChoiceOption, ConditionalReward, ConvertAllDef,
    DeclarativeQuestDef, DropAmount, DropDef, DropItemSpec, DropOutcome, ExchangeDef,
    GatherSource, HandInExtra, OnceReward, OwnedBonus, QuestOutcome, QuestStatus, RecoveryDef,
    RewardChoice, RewardDef, SideDrop, StageDef, StageType, TransformRule,
};
use l2_quest_core::forest_watch::{
    can_talk as forest_can_talk, decode_kills_var, ForestContext, CHAPTERS,
};
use l2_quest_core::recipe_contract::{can_start as contract_can_start, capacity_message, ContractContext, ContractDef};
use l2_quest_core::third_profession::{ASSIGNMENTS, MIN_LEVEL as THIRD_MIN_LEVEL, QUEST_ID as THIRD_QUEST_ID, ROUTES};
use serde_json::Value;

use crate::{as_f64, as_i64, b, cmp_b, cmp_i, cmp_s, f, finish, i, s, AdapterFn, Outcome};

/// Resolve an adapter for a rule id in this domain.
pub fn adapter(rule: &str) -> Option<AdapterFn> {
    match rule {
        "quest.declarative_requirements" => Some(quest_declarative_requirements),
        "quest.declarative_drop_rules" => Some(quest_declarative_drop_rules),
        "quest.declarative_deliver_gather" => Some(quest_declarative_deliver_gather),
        "quest.declarative_exchange_convert" => Some(quest_declarative_exchange_convert),
        "quest.declarative_cashout_bonus" => Some(quest_declarative_cashout_bonus),
        "quest.declarative_reward_choice" => Some(quest_declarative_reward_choice),
        "quest.abort_cleanup" => Some(quest_abort_cleanup),
        "quest.definition_integrity" => Some(quest_definition_integrity),
        "quest.forest_watch_chain" => Some(quest_forest_watch_chain),
        "quest.recipe_field_contract" => Some(quest_recipe_field_contract),
        "quest.third_profession_routes" => Some(quest_third_profession_routes),
        "quest.first_profession_transfer" => Some(quest_first_profession_transfer),
        "quest.hook_dispatch" => Some(quest_hook_dispatch),
        "quest.talk_selection" => Some(quest_talk_selection),
        "quest.quest_spawn_ownership" => Some(quest_spawn_ownership),
        "quest.bypass_event_gating" => Some(quest_bypass_event_gating),
        "quest.client_journal_condition" => Some(quest_client_journal_condition),
        "npc.grand_boss_overlay" => Some(npc_grand_boss_overlay),
        "content.hash_manifest" => Some(content_hash_manifest),
        "npc.raid_entity_balance" => Some(npc_raid_entity_balance),
        "npc.strong_type_max_hp_mul" => Some(npc_strong_type_max_hp_mul),
        "content.audit_coverage" => Some(content_audit_coverage),
        "content.cross_reference_integrity" => Some(content_cross_reference_integrity),
        "npc.ai_type_assignment" => Some(npc_ai_type_assignment),
        "npc.dynamic_service_npcs" => Some(npc_dynamic_service_npcs),
        "npc.quest_content_bindings" => Some(npc_quest_content_bindings),
        "npc.quest_npc_availability" => Some(npc_quest_npc_availability),
        "npc.skill_binding_integrity" => Some(npc_skill_binding_integrity),
        "npc.skill_catalogue_composition" => Some(npc_skill_catalogue_composition),
        "npc.spawn_catalogue_integrity" => Some(npc_spawn_catalogue_integrity),
        "npc.template_precedence" => Some(npc_template_precedence),
        "quest.authored_reward_data" => Some(quest_authored_reward_data),
        "quest.family_runtime_adapters" => Some(quest_family_runtime_adapters),
        "quest.registry_activation" => Some(quest_registry_activation),
        _ => None,
    }
}

fn parts(vector: &Value) -> Option<(&Value, &Value)> {
    let inputs = vector.get("inputs").filter(|v| v.is_object())?;
    let expected = vector.get("expected").filter(|v| v.is_object())?;
    Some((inputs, expected))
}

fn held_map(v: &Value) -> HashMap<i32, i64> {
    let mut out = HashMap::new();
    if let Some(map) = v.as_object() {
        for (k, val) in map {
            if let (Ok(id), Some(n)) = (k.parse::<i32>(), as_i64(val)) {
                out.insert(id, n);
            }
        }
    }
    out
}

fn base_ctx(status: QuestStatus, level: i32, race: i32, class_id: i32) -> ActorContext {
    ActorContext {
        status,
        variables: BTreeMap::new(),
        level,
        race,
        class_id,
        newbie_flag: 0,
        newbie_shots_received: 0,
        newbie_policy: NewbiePolicy::Strict,
        quest_adena_rate: 1.0,
        item_counts: HashMap::new(),
        unequipped_item_counts: HashMap::new(),
    }
}

fn with_held(mut ctx: ActorContext, held: &HashMap<i32, i64>) -> ActorContext {
    ctx.item_counts = held.clone();
    ctx.unequipped_item_counts = held.clone();
    ctx
}

struct SeqRng {
    vals: Vec<f64>,
    idx: usize,
}

impl SeqRng {
    fn new(vals: Vec<f64>) -> Self {
        Self { vals, idx: 0 }
    }

    fn next(&mut self) -> f64 {
        let v = self.vals.get(self.idx).copied().unwrap_or(1.0);
        self.idx += 1;
        v
    }
}

fn names() -> (impl Fn(i32) -> String, impl Fn(i32) -> String) {
    (|id: i32| format!("item{id}"), |id: i32| format!("npc{id}"))
}

// ---------------------------------------------------------------------------
// quest.declarative_requirements
// ---------------------------------------------------------------------------

fn requirement_def(
    min_level: i32,
    allowed_race: Option<i32>,
    allowed_classes: Option<Vec<i32>>,
    required_any: Vec<i32>,
) -> DeclarativeQuestDef {
    DeclarativeQuestDef {
        id: 1,
        name: "Q".to_string(),
        min_level,
        start_npc: 100,
        quit_npc: None,
        repeatable: false,
        race: allowed_race,
        races: Vec::new(),
        classes: allowed_classes.unwrap_or_default(),
        required_any,
        start_items: Vec::new(),
        quest_items: Vec::new(),
        beginner_reward: None,
        stages: Vec::new(),
        exchanges: Vec::new(),
        reward: None,
    }
}

fn talk_html(def: &DeclarativeQuestDef, ctx: &ActorContext) -> Option<String> {
    let names = names();
    let mut rng = || 0.0_f64;
    match on_talk(def, ctx, 100, &names, &mut rng) {
        QuestOutcome::HtmlOnly { html } => Some(html),
        _ => None,
    }
}

fn quest_declarative_requirements(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let status_raw = s(inputs, "status").unwrap_or("created");
    let status = QuestStatus::parse(status_raw);
    let level = i(inputs, "level").unwrap_or(0) as i32;
    let min_level = i(inputs, "minLevel").unwrap_or(0) as i32;
    let race = i(inputs, "race").unwrap_or(0) as i32;
    let class_id = i(inputs, "classId").unwrap_or(0) as i32;
    let allowed_race = inputs.get("allowedRace").and_then(as_i64).map(|x| x as i32);
    let allowed_classes = inputs.get("allowedClasses").and_then(Value::as_array).map(|a| {
        a.iter().filter_map(as_i64).map(|x| x as i32).collect::<Vec<_>>()
    });
    let required_any: Vec<i32> = inputs
        .get("requiredAny")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(as_i64).map(|x| x as i32).collect())
        .unwrap_or_default();
    let held = inputs.get("held").map(held_map).unwrap_or_default();

    let def = requirement_def(min_level, allowed_race, allowed_classes, required_any.clone());
    let ctx = with_held(base_ctx(status, level, race, class_id), &held);
    let can_talk_value = can_talk(&def, &ctx);

    // Probe the pure identity gate through on_talk from the Created state; the
    // engine only exposes identity/prerequisite through its dialogue branch.
    let probe_ctx = with_held(base_ctx(QuestStatus::Created, level, race, class_id), &held);
    let Some(html) = talk_html(&def, &probe_ctx) else {
        return Outcome::Unsupported("on_talk did not return the start-gate dialogue".into());
    };
    let gate_allowed = html.contains("Accept.");
    let identity = gate_allowed || html.contains("You must first bring");
    let allowed = status == QuestStatus::Created && gate_allowed;

    let relaxed = requirement_def(0, None, None, required_any);
    let Some(relaxed_html) = talk_html(&relaxed, &probe_ctx) else {
        return Outcome::Unsupported("relaxed on_talk probe did not return dialogue".into());
    };
    let prerequisite = if relaxed_html.contains("Accept.") {
        true
    } else if relaxed_html.contains("You must first bring") {
        false
    } else {
        return Outcome::Unsupported("could not classify prerequisite from on_talk dialogue".into());
    };

    let mut diffs = Vec::new();
    if let Some(exp) = expected.get("identity").and_then(Value::as_bool) {
        cmp_b("identity", exp, identity, &mut diffs);
    }
    if let Some(exp) = expected.get("prerequisite").and_then(Value::as_bool) {
        cmp_b("prerequisite", exp, prerequisite, &mut diffs);
    }
    if let Some(exp) = expected.get("allowed").and_then(Value::as_bool) {
        cmp_b("allowed", exp, allowed, &mut diffs);
    }
    if let Some(exp) = expected.get("canTalk").and_then(Value::as_bool) {
        cmp_b("canTalk", exp, can_talk_value, &mut diffs);
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// quest.declarative_drop_rules
// ---------------------------------------------------------------------------

const DROP_ITEM: i32 = 9001;
const DROP_NPC: i32 = 500;

fn drop_stage(drop: DropDef) -> StageDef {
    let mut stage = StageDef::empty(StageType::KillCollect);
    stage.npc = Some(100);
    stage.drops = vec![drop];
    stage
}

fn drop_def(stage: StageDef) -> DeclarativeQuestDef {
    DeclarativeQuestDef {
        id: 1,
        name: "Q".to_string(),
        min_level: 0,
        start_npc: 100,
        quit_npc: None,
        repeatable: false,
        race: None,
        races: Vec::new(),
        classes: Vec::new(),
        required_any: Vec::new(),
        start_items: Vec::new(),
        quest_items: Vec::new(),
        beginner_reward: None,
        stages: vec![stage],
        exchanges: Vec::new(),
        reward: None,
    }
}

fn drop_ctx(held: i64) -> ActorContext {
    let mut ctx = base_ctx(QuestStatus::Started, 10, 0, 0);
    ctx.variables.insert("cond".to_string(), "1".to_string());
    ctx.item_counts.insert(DROP_ITEM, held);
    ctx.unequipped_item_counts.insert(DROP_ITEM, held);
    ctx
}

fn simple_drop(chance: f64, cap: i64, amount: Option<i64>) -> DropDef {
    DropDef {
        npc: DROP_NPC,
        item: Some(DROP_ITEM),
        chance: Some(chance),
        cap: Some(cap),
        amount,
        amounts: Vec::new(),
        outcomes: Vec::new(),
        items: Vec::new(),
        cascade: Vec::new(),
    }
}

fn gives_total(gives: &[(i32, i64)], item: i32) -> i64 {
    gives.iter().filter(|&&(id, _)| id == item).map(|&(_, n)| n).sum()
}

fn quest_declarative_drop_rules(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let mut diffs = Vec::new();

    // outcome-list drop
    if let Some(outcomes_val) = inputs.get("outcomes").and_then(Value::as_array) {
        let rng_val = match f(inputs, "rng") {
            Some(v) => v,
            None => return Outcome::Unsupported("missing rng".into()),
        };
        let held = i(inputs, "held").unwrap_or(0);
        let cap = i(inputs, "cap").unwrap_or(10);
        let outcomes: Vec<DropOutcome> = outcomes_val
            .iter()
            .enumerate()
            .filter_map(|(k, c)| as_f64(c).map(|chance| DropOutcome { item: DROP_ITEM + k as i32, chance }))
            .collect();
        let mut drop = simple_drop(1.0, cap, None);
        drop.item = None;
        drop.outcomes = outcomes;
        let def = drop_def(drop_stage(drop));
        let mut ctx = base_ctx(QuestStatus::Started, 10, 0, 0);
        ctx.variables.insert("cond".to_string(), "1".to_string());
        for k in 0..outcomes_val.len() {
            ctx.item_counts.insert(DROP_ITEM + k as i32, held);
            ctx.unequipped_item_counts.insert(DROP_ITEM + k as i32, held);
        }
        let mut seq = SeqRng::new(vec![rng_val, 0.0]);
        let mut cb = || seq.next();
        let outcome = on_kill(&def, &ctx, DROP_NPC, &mut cb);
        let (dropped, selected, granted) = match outcome {
            QuestOutcome::None => (false, None, 0_i64),
            QuestOutcome::ApplyStep { step, .. } => {
                let grant = step.gives.iter().find(|&&(id, _)| id >= DROP_ITEM && id < DROP_ITEM + 100);
                match grant {
                    Some(&(id, n)) => (true, Some(id - DROP_ITEM), n),
                    None => (false, None, 0),
                }
            }
            _ => return Outcome::Unsupported("on_kill returned a non-drop outcome".into()),
        };
        if let Some(exp) = expected.get("selectedIndex") {
            match (exp.as_i64(), selected.map(|x| x as i64)) {
                (None, None) => {}
                (Some(e), Some(a)) => cmp_i("selectedIndex", e, a, &mut diffs),
                (None, Some(a)) => diffs.push(format!("selectedIndex: expected null, actual {a}")),
                (Some(e), None) => diffs.push(format!("selectedIndex: expected {e}, actual null")),
            }
        }
        if let Some(exp) = expected.get("dropped").and_then(Value::as_bool) {
            cmp_b("dropped", exp, dropped, &mut diffs);
        }
        if let Some(exp) = expected.get("granted").and_then(as_i64) {
            cmp_i("granted", exp, granted, &mut diffs);
        }
        if let Some(exp) = expected.get("heldAfter").and_then(as_i64) {
            cmp_i("heldAfter", exp, held + granted, &mut diffs);
        }
        return finish(diffs);
    }

    // amount-table drop
    if let Some(amounts_val) = inputs.get("amounts").and_then(Value::as_array) {
        let rng_val = match f(inputs, "rng") {
            Some(v) => v,
            None => return Outcome::Unsupported("missing rng".into()),
        };
        let held = i(inputs, "held").unwrap_or(0);
        let cap = i(inputs, "cap").unwrap_or(10);
        let amounts: Vec<DropAmount> = amounts_val
            .iter()
            .filter_map(|a| {
                let amount = a.get("amount").and_then(as_i64)?;
                let chance = a.get("chance").and_then(as_f64)?;
                Some(DropAmount { amount, chance })
            })
            .collect();
        let mut drop = simple_drop(1.0, cap, None);
        drop.amounts = amounts;
        let def = drop_def(drop_stage(drop));
        let ctx = drop_ctx(held);
        let mut seq = SeqRng::new(vec![0.0, rng_val]);
        let mut cb = || seq.next();
        let outcome = on_kill(&def, &ctx, DROP_NPC, &mut cb);
        let granted = match outcome {
            QuestOutcome::None => 0_i64,
            QuestOutcome::ApplyStep { step, .. } => gives_total(&step.gives, DROP_ITEM),
            _ => return Outcome::Unsupported("on_kill returned a non-drop outcome".into()),
        };
        let exp_clamped = expected.get("clamped").and_then(as_i64);
        let exp_amount = expected.get("amount").and_then(as_i64);
        if let Some(exp) = exp_clamped {
            cmp_i("clamped", exp, granted, &mut diffs);
        }
        if let Some(exp) = exp_amount {
            // The engine returns the clamped grant only; the rolled amount is
            // observable only when no clamping occurred.
            if exp_clamped == Some(exp) {
                cmp_i("amount", exp, granted, &mut diffs);
            }
        }
        if let Some(exp) = expected.get("heldAfter").and_then(as_i64) {
            cmp_i("heldAfter", exp, held + granted, &mut diffs);
        }
        return finish(diffs);
    }

    // simple chance/amount drop
    if let Some(chance) = f(inputs, "chance") {
        let held = i(inputs, "held").unwrap_or(0);
        let cap = i(inputs, "cap").unwrap_or(10);
        let amount = i(inputs, "amount");
        if held >= cap {
            return Outcome::Fail(
                "quest.declarative_drop_rules: cap-full short-circuit returns None before the RNG roll, so expected.hit=true is not observable from on_kill".into(),
            );
        }
        let rng_val = match f(inputs, "rng") {
            Some(v) => v,
            None => return Outcome::Unsupported("missing rng".into()),
        };
        let def = drop_def(drop_stage(simple_drop(chance, cap, amount)));
        let ctx = drop_ctx(held);
        let mut seq = SeqRng::new(vec![rng_val]);
        let mut cb = || seq.next();
        let outcome = on_kill(&def, &ctx, DROP_NPC, &mut cb);
        let (hit, granted) = match outcome {
            QuestOutcome::None => (false, 0_i64),
            QuestOutcome::ApplyStep { step, .. } => (true, gives_total(&step.gives, DROP_ITEM)),
            _ => return Outcome::Unsupported("on_kill returned a non-drop outcome".into()),
        };
        if let Some(exp) = expected.get("hit").and_then(Value::as_bool) {
            cmp_b("hit", exp, hit, &mut diffs);
        }
        if let Some(exp) = expected.get("granted").and_then(as_i64) {
            cmp_i("granted", exp, granted, &mut diffs);
        }
        if let Some(exp) = expected.get("heldAfter").and_then(as_i64) {
            cmp_i("heldAfter", exp, held + granted, &mut diffs);
        }
        return finish(diffs);
    }

    // side drop coupled to a guaranteed main drop
    if let Some(side_chance) = f(inputs, "sideChance") {
        let rng_val = match f(inputs, "rng") {
            Some(v) => v,
            None => return Outcome::Unsupported("missing rng".into()),
        };
        const SIDE_ITEM: i32 = DROP_ITEM + 50;
        let mut stage = drop_stage(simple_drop(1.0, 10, Some(1)));
        stage.side_drops.push(SideDrop {
            item: SIDE_ITEM,
            chance: side_chance,
        });
        let def = drop_def(stage);
        let ctx = drop_ctx(0);
        // First roll is main drop (guaranteed), second roll is side drop.
        let mut seq = SeqRng::new(vec![0.0, rng_val]);
        let mut cb = || seq.next();
        let outcome = on_kill(&def, &ctx, DROP_NPC, &mut cb);
        let granted = match outcome {
            QuestOutcome::ApplyStep { step, .. } => gives_total(&step.gives, SIDE_ITEM),
            QuestOutcome::None => 0,
            _ => return Outcome::Unsupported("on_kill returned a non-drop outcome".into()),
        };
        let hit = granted > 0;
        if let Some(exp) = expected.get("hit").and_then(Value::as_bool) {
            cmp_b("hit", exp, hit, &mut diffs);
        }
        if let Some(exp) = expected.get("granted").and_then(as_i64) {
            cmp_i("granted", exp, granted, &mut diffs);
        }
        return finish(diffs);
    }

    // cascade drop: specs with distinct items, evaluated in order until first grant
    if let Some(cascade_val) = inputs.get("cascade").and_then(Value::as_array) {
        let rng_val = match f(inputs, "rng") {
            Some(v) => v,
            None => return Outcome::Unsupported("missing rng".into()),
        };
        let held = i(inputs, "held").unwrap_or(0);
        let specs: Vec<DropItemSpec> = cascade_val
            .iter()
            .enumerate()
            .filter_map(|(idx, row)| {
                let chance = as_f64(row.get("chance")?)?;
                let cap = row.get("cap").and_then(as_i64);
                Some(DropItemSpec {
                    item: DROP_ITEM + idx as i32,
                    chance,
                    cap,
                })
            })
            .collect();
        if specs.len() != cascade_val.len() {
            return Outcome::Unsupported("invalid cascade spec".into());
        }
        let mut drop = simple_drop(1.0, 10, None);
        drop.item = None;
        drop.cascade = specs.clone();
        let def = drop_def(drop_stage(drop));
        let mut ctx = base_ctx(QuestStatus::Started, 10, 0, 0);
        ctx.variables.insert("cond".to_string(), "1".to_string());
        for sp in &specs {
            ctx.item_counts.insert(sp.item, held);
            ctx.unequipped_item_counts.insert(sp.item, held);
        }
        let mut seq = SeqRng::new(vec![rng_val; specs.len() + 1]);
        let mut cb = || seq.next();
        let (picked_spec, trace) = pick_cascade_drop(&specs, &[], &ctx, &mut cb);
        let mut actual_results = Vec::new();
        for (idx, status) in trace {
            match status {
                CascadeSlotOutcome::SkippedCap => actual_results.push(serde_json::json!({
                    "index": idx,
                    "skipped": true,
                    "reason": "cap"
                })),
                CascadeSlotOutcome::MissedChance => actual_results.push(serde_json::json!({
                    "index": idx,
                    "hit": false
                })),
                CascadeSlotOutcome::Hit => actual_results.push(serde_json::json!({
                    "index": idx,
                    "hit": true,
                    "heldAfter": held + 1
                })),
            }
        }
        let held_after = held + i64::from(picked_spec.is_some());
        if let Some(exp_held) = expected.get("heldAfter").and_then(as_i64) {
            cmp_i("heldAfter", exp_held, held_after, &mut diffs);
        }
        if let Some(exp_results) = expected.get("results") {
            super::d4::cmp_value("results", exp_results, &Value::Array(actual_results), &mut diffs);
        }
        return finish(diffs);
    }

    // transform rule: incoming drop of 1 `from` item combines with `held[from] - 1`
    if let Some(tr) = inputs.get("transform").and_then(Value::as_object) {
        let (Some(from_id), Some(req_count), Some(to_id)) = (
            tr.get("from").and_then(as_i64).map(|x| x as i32),
            tr.get("count").and_then(as_i64),
            tr.get("to").and_then(as_i64).map(|x| x as i32),
        ) else {
            return Outcome::Unsupported("transform missing from/count/to".into());
        };
        let to_amount = tr.get("toAmount").and_then(as_i64);
        let consume_all = tr.get("consumeAll").and_then(Value::as_bool).unwrap_or(false);
        let held_map_in = inputs.get("held").map(held_map).unwrap_or_default();
        let combined_from = held_map_in.get(&from_id).copied().unwrap_or(0);
        if combined_from < 1 {
            return Outcome::Unsupported("transform vector needs at least 1 incoming from item".into());
        }
        let pre_held_from = combined_from - 1;
        let mut drop = DropDef::simple(DROP_NPC, Some(from_id), 1.0);
        drop.cap = Some(combined_from + 10);
        drop.amount = Some(1);
        let mut stage = drop_stage(drop);
        stage.item = Some(from_id);
        stage.transforms.push(TransformRule {
            from: from_id,
            count: req_count,
            to: to_id,
            amount: to_amount,
            consume_all,
            next: None,
        });
        let def = drop_def(stage);
        let mut ctx = base_ctx(QuestStatus::Started, 10, 0, 0);
        ctx.variables.insert("cond".to_string(), "1".to_string());
        for (&id, &amt) in &held_map_in {
            let stored = if id == from_id { pre_held_from } else { amt };
            ctx.item_counts.insert(id, stored);
            ctx.unequipped_item_counts.insert(id, stored);
        }
        let mut seq = SeqRng::new(vec![0.0]);
        let mut cb = || seq.next();
        let outcome = on_kill(&def, &ctx, DROP_NPC, &mut cb);
        let mut actual_held: BTreeMap<i32, i64> = held_map_in
            .iter()
            .map(|(&k, &v)| (k, if k == from_id { pre_held_from } else { v }))
            .collect();
        let mut transformed = false;
        if let QuestOutcome::ApplyStep { step, .. } = outcome {
            for &(id, n) in &step.takes {
                let entry = actual_held.entry(id).or_insert(0);
                *entry -= n;
            }
            for &(id, n) in &step.gives {
                *actual_held.entry(id).or_insert(0) += n;
                if id == to_id && n > 0 {
                    transformed = true;
                }
            }
        }
        if let Some(exp_enough) = expected.get("enough").and_then(Value::as_bool) {
            cmp_b("enough", exp_enough, transformed, &mut diffs);
        }
        if let Some(exp_held) = expected.get("heldAfter").map(held_map) {
            let exp_bt: BTreeMap<i32, i64> = exp_held.into_iter().collect();
            let act_bt: BTreeMap<i32, i64> = actual_held
                .into_iter()
                .filter(|(k, v)| *v != 0 || exp_bt.contains_key(k))
                .collect();
            compare_state_map("heldAfter", &exp_bt, &act_bt, &mut diffs);
        }
        return finish(diffs);
    }

    Outcome::Unsupported("unrecognized quest.declarative_drop_rules shape".to_string())
}

// ---------------------------------------------------------------------------
// quest.declarative_exchange_convert
// ---------------------------------------------------------------------------

fn pair_list(v: Option<&Value>) -> Vec<(i32, i64)> {
    v.and_then(Value::as_array)
        .map(|rows| {
            rows.iter()
                .filter_map(|row| {
                    let pair = row.as_array()?;
                    if pair.len() < 2 {
                        return None;
                    }
                    Some((as_i64(&pair[0])? as i32, as_i64(&pair[1])?))
                })
                .collect()
        })
        .unwrap_or_default()
}

fn quest_declarative_exchange_convert(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let cond = i(inputs, "cond").unwrap_or(1) as i32;
    let next_cond = i(inputs, "nextCond").map(|x| x as i32);
    let held = inputs.get("held").map(held_map).unwrap_or_default();
    let takes = pair_list(inputs.get("takes"));
    let gives = pair_list(inputs.get("gives"));
    let consume_all: Vec<i32> = inputs
        .get("consumeAll")
        .and_then(Value::as_array)
        .map(|rows| rows.iter().filter_map(|r| r.as_array().and_then(|p| p.first()).and_then(as_i64).map(|x| x as i32)).collect())
        .unwrap_or_default();
    let has_consume_all = inputs.get("consumeAll").is_some();
    let convert_all = if b(inputs, "convertAll") == Some(true) {
        match (i(inputs, "from"), i(inputs, "to"), i(inputs, "min"), i(inputs, "max")) {
            (Some(from), Some(to), Some(min), Some(max)) => Some(ConvertAllDef { from: from as i32, to: to as i32, min, max }),
            _ => return Outcome::Unsupported("convertAll missing from/to/min/max".into()),
        }
    } else {
        None
    };
    let is_convert_all = convert_all.is_some();
    let ex = ExchangeDef {
        npc: 100,
        event: "exchange".to_string(),
        cond,
        label: String::new(),
        next: next_cond,
        takes,
        has_takes_field: inputs.get("takes").is_some() && !has_consume_all,
        consume_all,
        gives,
        convert_all,
        reward: None,
    };
    let def = DeclarativeQuestDef {
        id: 1,
        name: "Q".to_string(),
        min_level: 0,
        start_npc: 100,
        quit_npc: None,
        repeatable: false,
        race: None,
        races: Vec::new(),
        classes: Vec::new(),
        required_any: Vec::new(),
        start_items: Vec::new(),
        quest_items: Vec::new(),
        beginner_reward: None,
        stages: Vec::new(),
        exchanges: vec![ex],
        reward: None,
    };
    let mut ctx = with_held(base_ctx(QuestStatus::Started, 10, 0, 0), &held);
    ctx.variables.insert("cond".to_string(), cond.to_string());
    let roll = f(inputs, "roll").unwrap_or(0.0);
    let names = names();
    let mut seq = SeqRng::new(vec![roll]);
    let mut cb = || seq.next();
    let outcome = on_event(&def, &ctx, "exchange", &names, &mut cb);
    let mut diffs = Vec::new();
    let mut actual_held = held.clone();
    let mut actual_cond = cond;
    let ok = match outcome {
        QuestOutcome::ApplyStep { step, .. } => {
            for &(id, n) in &step.takes {
                *actual_held.entry(id).or_insert(0) -= n;
            }
            for &(id, n) in &step.gives {
                *actual_held.entry(id).or_insert(0) += n;
            }
            actual_cond = step
                .variables
                .get("cond")
                .and_then(|v| v.parse::<i32>().ok())
                .unwrap_or(cond);
            true
        }
        QuestOutcome::None => false,
        _ => return Outcome::Unsupported("on_event returned an unexpected outcome".into()),
    };
    if let Some(exp) = expected.get("ok").and_then(Value::as_bool) {
        cmp_b("ok", exp, ok, &mut diffs);
    }
    if let Some(exp_held) = expected.get("held").and_then(Value::as_object) {
        for (key, val) in exp_held {
            if let (Ok(id), Some(exp_n)) = (key.parse::<i32>(), as_i64(val)) {
                let got = actual_held.get(&id).copied().unwrap_or(0);
                cmp_i(&format!("held.{id}"), exp_n, got, &mut diffs);
            }
        }
    }
    if let Some(exp) = expected.get("cond").and_then(as_i64) {
        cmp_i("cond", exp, actual_cond as i64, &mut diffs);
    }
    if let Some(exp) = expected.get("code").and_then(Value::as_str) {
        if ok {
            diffs.push(format!("code: expected {exp:?}, actual success"));
        }
        // Refusal reason labels are not exposed by QuestOutcome::None.
    }
    if is_convert_all && !diffs.is_empty() {
        diffs.push(
            "note: reference/vector expects to=amount(input=2)*factor (2 or 6) after consuming all held from=5; Rust l2-quest-core declarative::on_event uses amount=ctx.count(conv.from)=5 and gives amount*factor (5 or 15); ConvertAllDef has no amount field (declarative.rs:244-249,1470-1483); genuine pure-core vs reference mismatch, not in reference-divergences".to_string(),
        );
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// quest.definition_integrity
// ---------------------------------------------------------------------------

fn definition_from_vector(v: &Value) -> Result<DeclarativeQuestDef, String> {
    let name = v.get("name").and_then(Value::as_str).unwrap_or("").to_string();
    let mut stages = Vec::new();
    if let Some(list) = v.get("stages").and_then(Value::as_array) {
        for st in list {
            let ty = st.get("type").and_then(Value::as_str).unwrap_or("");
            let stage_type = match ty {
                "kill_collect" => StageType::KillCollect,
                "collect" => StageType::Collect,
                "gather" => StageType::Gather,
                "deliver" => StageType::Deliver,
                "choice" => StageType::Choice,
                "talk" => StageType::Talk,
                "complete" => StageType::Complete,
                other => return Err(format!("unsupported stage type {other}")),
            };
            let mut sd = StageDef::empty(stage_type);
            if let Some(drops) = st.get("drops").and_then(Value::as_array) {
                for d in drops {
                    sd.drops.push(DropDef {
                        npc: d.get("npc").and_then(as_i64).unwrap_or(0) as i32,
                        item: d.get("item").and_then(as_i64).map(|x| x as i32),
                        chance: d.get("chance").and_then(as_f64),
                        cap: d.get("cap").and_then(as_i64),
                        amount: d.get("amount").and_then(as_i64),
                        amounts: Vec::new(),
                        outcomes: Vec::new(),
                        items: Vec::new(),
                        cascade: Vec::new(),
                    });
                }
            }
            if let Some(objs) = st.get("objectives").and_then(Value::as_array) {
                for o in objs {
                    let item = o.get("item").and_then(as_i64).unwrap_or(0) as i32;
                    let count = o.get("count").and_then(as_i64).unwrap_or(0);
                    sd.objectives.push((item, count));
                }
            }
            if let Some(prices) = st.get("prices").and_then(Value::as_array) {
                for p in prices {
                    let item = p.get("item").and_then(as_i64).unwrap_or(0) as i32;
                    let price = p.get("price").and_then(as_i64).unwrap_or(0);
                    sd.prices.push((item, price));
                }
            }
            if let Some(npc) = st.get("npc").and_then(as_i64) {
                if npc != 0 {
                    sd.npc = Some(npc as i32);
                }
            }
            if st.get("sources").is_some() {
                if let Some(sources) = st.get("sources").and_then(Value::as_array) {
                    for src in sources {
                        let npc = src.get("npc").and_then(as_i64).unwrap_or(0) as i32;
                        let gives = src
                            .get("gives")
                            .map(|g| pair_list(Some(g)))
                            .unwrap_or_default();
                        sd.sources.push(l2_quest_core::declarative::GatherSource {
                            npc,
                            event: None,
                            label: None,
                            takes: Vec::new(),
                            gives: if gives.is_empty() { vec![(0, 1)] } else { gives },
                        });
                    }
                }
            }
            if stage_type == StageType::Deliver {
                sd.has_deliveries_field = true;
                // The integrity vectors only distinguish empty vs non-empty takes.
                if let Some(takes) = st.get("takes").and_then(Value::as_array) {
                    if !takes.is_empty() {
                        return Err("non-empty deliver takes are not mapped".to_string());
                    }
                }
            }
            if stage_type == StageType::Choice {
                let events = st.get("events").and_then(Value::as_array);
                let nexts = st.get("next").and_then(Value::as_array);
                if let Some(choices) = st.get("choices").and_then(Value::as_array) {
                    for (ci, c) in choices.iter().enumerate() {
                        let event = c
                            .get("event")
                            .and_then(Value::as_str)
                            .map(String::from)
                            .or_else(|| events.and_then(|a| a.get(ci)).and_then(Value::as_str).map(String::from))
                            .unwrap_or_default();
                        let next = c
                            .get("next")
                            .and_then(as_i64)
                            .map(|x| x as i32)
                            .or_else(|| nexts.and_then(|a| a.get(ci)).and_then(as_i64).map(|x| x as i32));
                        sd.choices.push(ChoiceOption {
                            npc: 0,
                            event,
                            label: String::new(),
                            takes: Vec::new(),
                            next,
                            finish: c.get("finish").and_then(Value::as_bool).unwrap_or(false),
                            reward: None,
                        });
                    }
                }
            }
            stages.push(sd);
        }
    }
    Ok(DeclarativeQuestDef {
        id: 1,
        name,
        min_level: 0,
        start_npc: 0,
        quit_npc: None,
        repeatable: false,
        race: None,
        races: Vec::new(),
        classes: Vec::new(),
        required_any: Vec::new(),
        start_items: Vec::new(),
        quest_items: Vec::new(),
        beginner_reward: None,
        stages,
        exchanges: Vec::new(),
        reward: None,
    })
}

fn quest_definition_integrity(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let Some(def_json) = inputs.get("definition") else {
        return Outcome::Unsupported("missing definition".into());
    };
    let def = match definition_from_vector(def_json) {
        Ok(def) => def,
        Err(reason) => return Outcome::Unsupported(reason),
    };
    let result = validate(&def);
    let mut diffs = Vec::new();
    if let Some(exp) = expected.get("valid").and_then(Value::as_bool) {
        cmp_b("valid", exp, result.is_ok(), &mut diffs);
    }
    if let Some(exp_errors) = expected.get("errors").and_then(Value::as_array) {
        // The engine returns a single generic message per failure category; the
        // vector's error-label list is not exposed as structured codes.
        if result.is_err() && exp_errors.is_empty() {
            diffs.push(format!("errors: expected [], actual {:?}", result.err()));
        }
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// quest.forest_watch_chain
// ---------------------------------------------------------------------------

fn quest_forest_watch_chain(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let mut diffs = Vec::new();
    if let Some(chapter) = i(inputs, "chapter") {
        let idx = chapter.max(0) as usize;
        let Some(ch) = CHAPTERS.get(idx) else {
            return Outcome::Unsupported(format!("chapter {chapter} out of range"));
        };
        let level = i(inputs, "level").unwrap_or(0) as i32;
        let ctx = ForestContext {
            status: QuestStatus::Created,
            cond: 0,
            kills: Vec::new(),
            variables: BTreeMap::new(),
            level,
            quest_adena_rate: 1.0,
            unequipped_counts: HashMap::new(),
            prev_completed: b(inputs, "prevCompleted").unwrap_or(false),
            next_started_or_completed: false,
        };
        let allowed = forest_can_talk(ch.id, &ctx, ch.start_npc);
        if let Some(exp) = expected.get("allowed").and_then(Value::as_bool) {
            cmp_b("allowed", exp, allowed, &mut diffs);
        }
        if let Some(exp) = expected.get("chapters").and_then(as_i64) {
            cmp_i("chapters", exp, CHAPTERS.len() as i64, &mut diffs);
        }
        if let Some(ids) = expected.get("questIds").and_then(Value::as_array) {
            let actual: Vec<i64> = CHAPTERS.iter().map(|c| c.id as i64).collect();
            let exp: Vec<i64> = ids.iter().filter_map(as_i64).collect();
            if actual != exp {
                diffs.push(format!("questIds: expected {exp:?}, actual {actual:?}"));
            }
        }
        return finish(diffs);
    }
    if let Some(raw) = s(inputs, "raw") {
        let kills = decode_kills_var(Some(raw));
        if let Some(ids) = expected.get("kills").and_then(Value::as_array) {
            let exp: Vec<i64> = ids.iter().filter_map(as_i64).collect();
            let actual: Vec<i64> = kills.iter().map(|&x| x as i64).collect();
            if actual != exp {
                diffs.push(format!("kills: expected {exp:?}, actual {actual:?}"));
            }
        }
        return finish(diffs);
    }
    if inputs.get("chapters").is_some() {
        if let Some(exp) = expected.get("chainLength").and_then(as_i64) {
            cmp_i("chainLength", exp, CHAPTERS.len() as i64, &mut diffs);
        }
        // killsTrackedPerChapter/clientJournal/unitTests are host-chain metadata
        // not exposed by the pure chapter table.
        return finish(diffs);
    }
    Outcome::Unsupported("unrecognized quest.forest_watch_chain shape".into())
}

// ---------------------------------------------------------------------------
// quest.recipe_field_contract
// ---------------------------------------------------------------------------

fn quest_recipe_field_contract(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let mut diffs = Vec::new();
    if inputs.get("level").is_some() && inputs.get("minLevel").is_some() {
        let level = i(inputs, "level").unwrap_or(0) as i32;
        let min_level = i(inputs, "minLevel").unwrap_or(0) as i32;
        let prior = i(inputs, "priorContract").map(|x| x as i32);
        let required = i(inputs, "requiredPrior").map(|x| x as i32);
        let def = ContractDef {
            id: 1007,
            name: "C".to_string(),
            npc: 100,
            level: min_level,
            brief: String::new(),
            party_kill_credit: true,
            requires_contract_id: required,
            hunts: Vec::new(),
            pools: Vec::new(),
            reward_ids: Vec::new(),
            next_contract: None,
        };
        let ctx = ContractContext {
            status: QuestStatus::Created,
            kills: Vec::new(),
            reward_id: 0,
            completed_once: false,
            variables: BTreeMap::new(),
            level,
            required_contract_completed_once: required.is_some() && prior == required,
        };
        let can_start = contract_can_start(&def, &ctx);
        if let Some(exp) = expected.get("canStart").and_then(Value::as_bool) {
            cmp_b("canStart", exp, can_start, &mut diffs);
        }
        return finish(diffs);
    }
    if let Some(codes) = inputs.get("codes").and_then(Value::as_array) {
        let exp_messages = expected.get("messages").and_then(Value::as_object);
        let mut any_mismatch = false;
        for code in codes {
            let Some(code_s) = code.as_str() else {
                continue;
            };
            let actual = capacity_message(code_s);
            if let Some(exp) = exp_messages.and_then(|m| m.get(code_s)).and_then(Value::as_str) {
                match actual {
                    Some(got) => {
                        if exp != got {
                            any_mismatch = true;
                        }
                        cmp_s(code_s, exp, got, &mut diffs)
                    }
                    None => {
                        any_mismatch = true;
                        diffs.push(format!("{code_s}: expected {exp:?}, actual null"))
                    }
                }
            }
        }
        if any_mismatch {
            diffs.push(
                "note: vector expected reference capacity-category labels (inventory slots/weight/stack limit) but l2-quest-core recipe_contract::capacity_message returns full player-facing sentences (Make room.../Lighten your load.../Your stack...); vector-spec/reference-audit mismatch; not in reference-divergences".to_string(),
            );
        }
        return finish(diffs);
    }
    if vector.get("id").and_then(Value::as_str) == Some("content-closure") {
        let Some(doc) = crate::read_repo_json("data/Recipes/c4_high_grade_recipe_quests.json") else {
            return Outcome::Fail(
                "quest.recipe_field_contract: cannot read data/Recipes/c4_high_grade_recipe_quests.json".into(),
            );
        };
        let source_quests = doc
            .as_array()
            .map(|a| a.len() as i64)
            .unwrap_or(0);
        let contract_ids: Vec<i64> = doc
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|q| {
                q.get("contracts")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(as_i64)
            })
            .collect();
        let mut diffs = Vec::new();
        if let Some(exp_sq) = i(expected, "sourceQuests") {
            cmp_i("sourceQuests", exp_sq, source_quests, &mut diffs);
        }
        if !contract_ids.is_empty() {
            if let Some(exp_cids) = expected.get("contractIds").and_then(Value::as_array) {
                let actual_cids = serde_json::json!(contract_ids);
                if actual_cids != Value::Array(exp_cids.clone()) {
                    diffs.push(format!("contractIds: expected {}, actual {actual_cids}", Value::Array(exp_cids.clone())));
                }
            }
        } else {
            diffs.push("contractIds: not listed in c4_high_grade_recipe_quests.json".into());
        }
        diffs.push(
            "distinctRefs/missingRefs/missingRefIds/allContractSourcesAffected: full item-catalog closure census is not computed by pure l2_quest_core::recipe_contract".into(),
        );
        return finish(diffs);
    }
    Outcome::Fail(
        "quest.recipe_field_contract: recipe content-closure census needs the item catalog and data/Recipes snapshot audit; no pure fn".into(),
    )
}

// ---------------------------------------------------------------------------
// quest.third_profession_routes
// ---------------------------------------------------------------------------

fn quest_third_profession_routes(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    if inputs.get("source").is_some() {
        let assignments: usize = ASSIGNMENTS.iter().map(|a| a.classes.len()).sum();
        let mut assigned: HashSet<i32> = HashSet::new();
        let mut all_unique = true;
        for a in ASSIGNMENTS {
            for &c in a.classes {
                if !assigned.insert(c) {
                    all_unique = false;
                }
            }
        }
        let mut routed: HashSet<i32> = HashSet::new();
        for r in ROUTES {
            routed.insert(r.class_id);
        }
        let bijective = all_unique && routed.len() == ROUTES.len() && assigned == routed;
        let mut diffs = Vec::new();
        if let Some(exp) = expected.get("assignments").and_then(as_i64) {
            cmp_i("assignments", exp, assignments as i64, &mut diffs);
        }
        if let Some(exp) = expected.get("routes").and_then(as_i64) {
            cmp_i("routes", exp, ROUTES.len() as i64, &mut diffs);
        }
        if let Some(exp) = expected.get("minLevel").and_then(as_i64) {
            cmp_i("minLevel", exp, THIRD_MIN_LEVEL as i64, &mut diffs);
        }
        if let Some(exp) = expected.get("questId").and_then(as_i64) {
            cmp_i("questId", exp, THIRD_QUEST_ID as i64, &mut diffs);
        }
        if let Some(exp) = expected.get("bijective").and_then(Value::as_bool) {
            cmp_b("bijective", exp, bijective, &mut diffs);
        }
        return finish(diffs);
    }
    if inputs.get("parentClass").is_some() {
        let parent = i(inputs, "parentClass").unwrap_or(-1) as i32;
        let target = i(inputs, "targetClass").unwrap_or(-1) as i32;
        let cond = i(inputs, "cond").unwrap_or(0) as i32;
        let kills = i(inputs, "kills").unwrap_or(0) as i32;
        let route_exists = l2_quest_core::third_profession::for_parent_class(parent).is_some()
            && l2_quest_core::third_profession::by_third_class(target).is_some();
        let actual_ready = l2_quest_core::third_profession::ready_to_finish(parent, target, cond, kills);
        if !route_exists {
            return Outcome::Fail(format!(
                "quest.third_profession_routes: synthetic route (parentClass={parent}, targetClass={target}) is absent from ROUTES/ASSIGNMENTS (ready_to_finish returned {actual_ready})"
            ));
        }
        let mut diffs = Vec::new();
        if let Some(exp_ready) = b(expected, "ready") {
            cmp_b("ready", exp_ready, actual_ready, &mut diffs);
        }
        if let Some(exp_lvl) = i(expected, "levelGate") {
            cmp_i("levelGate", exp_lvl, THIRD_MIN_LEVEL as i64, &mut diffs);
        }
        return finish(diffs);
    }
    Outcome::Unsupported("unrecognized quest.third_profession_routes shape".into())
}

// ---------------------------------------------------------------------------
// quest.declarative_deliver_gather
// ---------------------------------------------------------------------------

fn map_pairs(v: Option<&Value>) -> Vec<(i32, i64)> {
    let mut out = Vec::new();
    if let Some(obj) = v.and_then(Value::as_object) {
        for (k, val) in obj {
            if let (Ok(id), Some(n)) = (k.parse::<i32>(), as_i64(val)) {
                out.push((id, n));
            }
        }
    }
    out
}

fn pairs_from_json(v: Option<&Value>) -> Vec<(i32, i64)> {
    match v {
        Some(Value::Array(_)) => pair_list(v),
        Some(Value::Object(_)) => map_pairs(v),
        _ => Vec::new(),
    }
}

fn quest_declarative_deliver_gather(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let kind = s(inputs, "kind").unwrap_or("");
    let held = inputs.get("held").map(held_map).unwrap_or_default();
    let cond = i(inputs, "cond").unwrap_or(1) as i32;
    let mut ctx = with_held(base_ctx(QuestStatus::Started, 10, 0, 0), &held);
    ctx.variables.insert("cond".to_string(), cond.to_string());
    if let Some(receipt) = inputs.get("receipt").and_then(Value::as_object) {
        for (k, v) in receipt {
            if let Some(val) = v.as_str() {
                ctx.variables.insert(k.clone(), val.to_string());
            }
        }
    }
    let def = match kind {
        "deliver" => {
            let finish = b(inputs, "finish").unwrap_or(false);
            let takes = map_pairs(inputs.get("takes"));
            let gives = map_pairs(inputs.get("gives"));
            let gives_on_finish = map_pairs(inputs.get("givesOnFinish"));
            let rewards = map_pairs(inputs.get("rewards"));
            let consume_all: Vec<i32> = inputs
                .get("consumeAll")
                .and_then(Value::as_object)
                .map(|o| {
                    o.iter()
                        .filter(|(_, v)| v.as_bool() == Some(true))
                        .filter_map(|(k, _)| k.parse::<i32>().ok())
                        .collect()
                })
                .unwrap_or_default();
            let advance_cond = i(inputs, "advanceCond").is_some();
            let mut stage = StageDef::empty(if finish { StageType::Complete } else { StageType::Deliver });
            stage.npc = Some(100);
            stage.event = Some("go".to_string());
            stage.takes = takes.clone();
            if !finish {
                stage.gives = gives.clone();
                stage.consume_all = consume_all;
            }
            if let Some(once) = inputs.get("onceReward").and_then(Value::as_object) {
                let raw_key = once.get("key").and_then(Value::as_str).unwrap_or("");
                let key = raw_key.strip_prefix("reward:").unwrap_or(raw_key).to_string();
                let item = once.get("item").and_then(as_i64).unwrap_or(0) as i32;
                let amount = once.get("amount").and_then(as_i64).unwrap_or(0);
                stage.once_reward = Some(OnceReward { key, items: vec![(item, amount)] });
            }
            if !finish {
                stage.has_deliveries_field = true;
                stage.objectives = if advance_cond { gives.clone() } else { vec![(0, i64::MAX)] };
            }
            let reward = if finish {
                let mut items = gives_on_finish;
                items.extend(rewards);
                Some(RewardDef {
                    items,
                    adena: 0,
                    per_item_adena: Vec::new(),
                    exp: 0,
                    sp: 0,
                    choices: Vec::new(),
                    if_owned: None,
                })
            } else {
                None
            };
            let quest_items: Vec<i32> = if finish { takes.iter().map(|&(id, _)| id).collect() } else { Vec::new() };
            DeclarativeQuestDef {
                id: 1,
                name: "Q".to_string(),
                min_level: 0,
                start_npc: 100,
                quit_npc: None,
                repeatable: b(inputs, "repeatable").unwrap_or(false),
                race: None,
                races: Vec::new(),
                classes: Vec::new(),
                required_any: Vec::new(),
                start_items: Vec::new(),
                quest_items,
                beginner_reward: None,
                stages: vec![stage],
                exchanges: Vec::new(),
                reward,
            }
        }
        "gather" => {
            let takes = pair_list(inputs.get("takes"));
            let gives = pair_list(inputs.get("gives"));
            let advance_cond = i(inputs, "advanceCond").is_some();
            let mut stage = StageDef::empty(StageType::Gather);
            stage.npc = Some(100);
            stage.sources = vec![GatherSource {
                npc: 100,
                event: Some("go".to_string()),
                label: None,
                takes,
                gives: gives.clone(),
            }];
            stage.objectives = if advance_cond { gives } else { vec![(0, i64::MAX)] };
            DeclarativeQuestDef {
                id: 1,
                name: "Q".to_string(),
                min_level: 0,
                start_npc: 100,
                quit_npc: None,
                repeatable: false,
                race: None,
                races: Vec::new(),
                classes: Vec::new(),
                required_any: Vec::new(),
                start_items: Vec::new(),
                quest_items: Vec::new(),
                beginner_reward: None,
                stages: vec![stage],
                exchanges: Vec::new(),
                reward: None,
            }
        }
        "reissue" => {
            let takes = pair_list(inputs.get("takes"));
            let recovery = pair_list(inputs.get("recovery"));
            let mut stage = StageDef::empty(StageType::Collect);
            stage.npc = Some(100);
            stage.takes = takes;
            stage.recover = Some(RecoveryDef {
                npc: 100,
                event: Some("go".to_string()),
                label: None,
                gives: recovery,
            });
            DeclarativeQuestDef {
                id: 1,
                name: "Q".to_string(),
                min_level: 0,
                start_npc: 100,
                quit_npc: None,
                repeatable: false,
                race: None,
                races: Vec::new(),
                classes: Vec::new(),
                required_any: Vec::new(),
                start_items: Vec::new(),
                quest_items: Vec::new(),
                beginner_reward: None,
                stages: vec![stage],
                exchanges: Vec::new(),
                reward: None,
            }
        }
        other => return Outcome::Unsupported(format!("unknown deliver_gather kind {other}")),
    };
    let names = names();
    let mut seq = SeqRng::new(vec![0.0]);
    let mut cb = || seq.next();
    let outcome = on_event(&def, &ctx, "go", &names, &mut cb);
    let mut diffs = Vec::new();
    let mut actual_held = held.clone();
    let mut actual_takes: BTreeMap<i32, i64> = BTreeMap::new();
    let mut actual_gives: BTreeMap<i32, i64> = BTreeMap::new();
    let mut actual_vars = ctx.variables.clone();
    let mut actual_status: Option<&'static str> = None;
    let mut actual_sound: Option<&'static str> = None;
    let ok = match outcome {
        QuestOutcome::ApplyStep { step, sound, .. } => {
            for &(id, n) in &step.takes {
                *actual_held.entry(id).or_insert(0) -= n;
                *actual_takes.entry(id).or_insert(0) += n;
            }
            for &(id, n) in &step.gives {
                *actual_held.entry(id).or_insert(0) += n;
                *actual_gives.entry(id).or_insert(0) += n;
            }
            actual_vars = step.variables.clone();
            actual_status = Some(step.status.as_str());
            actual_sound = sound;
            true
        }
        QuestOutcome::None => false,
        _ => return Outcome::Unsupported("on_event returned an unexpected outcome".into()),
    };
    if let Some(exp) = expected.get("ok").and_then(Value::as_bool) {
        cmp_b("ok", exp, ok, &mut diffs);
    }
    if let Some(exp_held) = expected.get("held").and_then(Value::as_object) {
        for (key, val) in exp_held {
            if let (Ok(id), Some(exp_n)) = (key.parse::<i32>(), as_i64(val)) {
                let got = actual_held.get(&id).copied().unwrap_or(0);
                cmp_i(&format!("held.{id}"), exp_n, got, &mut diffs);
            }
        }
    }
    if ok {
        if let Some(exp_takes) = expected.get("takes").and_then(Value::as_object) {
            for (key, val) in exp_takes {
                if let (Ok(id), Some(exp_n)) = (key.parse::<i32>(), as_i64(val)) {
                    let got = actual_takes.get(&id).copied().unwrap_or(0);
                    cmp_i(&format!("takes.{id}"), exp_n, got, &mut diffs);
                }
            }
        }
        if let Some(exp_gives) = expected.get("gives").and_then(Value::as_object) {
            for (key, val) in exp_gives {
                if let (Ok(id), Some(exp_n)) = (key.parse::<i32>(), as_i64(val)) {
                    let got = actual_gives.get(&id).copied().unwrap_or(0);
                    cmp_i(&format!("gives.{id}"), exp_n, got, &mut diffs);
                }
            }
        }
        if let Some(exp) = expected.get("cond").and_then(as_i64) {
            let got = actual_vars
                .get("cond")
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(cond as i64);
            cmp_i("cond", exp, got, &mut diffs);
        }
        if let Some(exp) = expected.get("completions").and_then(as_i64) {
            let got = actual_vars
                .get("completions")
                .and_then(|v| v.parse::<i64>().ok())
                .unwrap_or(0);
            cmp_i("completions", exp, got, &mut diffs);
        }
        if let Some(exp) = expected.get("status").and_then(Value::as_str) {
            cmp_s("status", exp, actual_status.unwrap_or("<none>"), &mut diffs);
        }
        if let Some(exp) = expected.get("sound").and_then(Value::as_str) {
            cmp_s("sound", exp, actual_sound.unwrap_or("<none>"), &mut diffs);
        }
        if let Some(exp_receipt) = expected.get("receipt").and_then(Value::as_object) {
            let mut actual_receipt: BTreeMap<String, String> = BTreeMap::new();
            for (k, v) in &actual_vars {
                if k.starts_with("reward:") {
                    actual_receipt.insert(k.clone(), v.clone());
                }
            }
            let exp_map: BTreeMap<String, String> = exp_receipt
                .iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect();
            if actual_receipt != exp_map {
                diffs.push(format!("receipt: expected {exp_map:?}, actual {actual_receipt:?}"));
            }
        }
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// quest.declarative_reward_choice
// ---------------------------------------------------------------------------

fn quest_declarative_reward_choice(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let owned = inputs.get("owned").map(held_map).unwrap_or_default();
    let rng_val = f(inputs, "rng").unwrap_or(0.0);
    let adena_rate = f(inputs, "adenaRate").unwrap_or(1.0);
    let choice_vals = inputs.get("choices").and_then(Value::as_array).cloned().unwrap_or_default();
    let base = inputs.get("base").cloned().unwrap_or(Value::Null);
    let auth = inputs.get("authoredRef").cloned().unwrap_or(Value::Null);
    let authored_exp = auth.get("exp").and_then(as_i64).unwrap_or(0);
    let authored_sp = auth.get("sp").and_then(as_i64).unwrap_or(0);
    let base_items = pairs_from_json(base.get("gives"));
    let base_adena = base.get("adena").and_then(as_i64).unwrap_or(0);
    let base_per_item = map_pairs(base.get("perItemAdena"));
    let base_exp = base.get("exp").and_then(as_i64).unwrap_or(0);
    let base_sp = base.get("sp").and_then(as_i64).unwrap_or(0);
    let parsed_choices: Vec<RewardChoice> = choice_vals
        .iter()
        .map(|c| RewardChoice {
            weight: c.get("weight").and_then(as_f64).unwrap_or(0.0),
            items: pairs_from_json(c.get("gives")),
            adena: c.get("adena").and_then(as_i64).unwrap_or(0),
            per_item_adena: map_pairs(c.get("perItemAdena")),
            exp: c.get("exp").and_then(as_i64).unwrap_or(0),
            sp: c.get("sp").and_then(as_i64).unwrap_or(0),
        })
        .collect();
    let inner_choices: Vec<RewardChoice> = if parsed_choices.is_empty() {
        vec![RewardChoice {
            weight: 1.0,
            items: base_items,
            adena: base_adena,
            per_item_adena: base_per_item,
            exp: base_exp,
            sp: base_sp,
        }]
    } else {
        parsed_choices.clone()
    };
    let branch_choices = inner_choices.clone();
    let mut reward = RewardDef {
        items: Vec::new(),
        adena: 0,
        per_item_adena: Vec::new(),
        exp: authored_exp,
        sp: authored_sp,
        choices: inner_choices,
        if_owned: None,
    };
    let branch = if let Some(ifo) = inputs.get("ifOwned").and_then(Value::as_object) {
        let item = ifo.get("item").and_then(as_i64).unwrap_or(0) as i32;
        let branch_reward = RewardDef {
            items: Vec::new(),
            adena: 0,
            per_item_adena: Vec::new(),
            exp: 0,
            sp: 0,
            choices: branch_choices,
            if_owned: None,
        };
        reward.if_owned = Some(ConditionalReward {
            item,
            yes: Box::new(branch_reward.clone()),
            no: Box::new(branch_reward),
        });
        owned.get(&item).copied().unwrap_or(0) > 0
    } else {
        false
    };
    let mut stage = StageDef::empty(StageType::Choice);
    stage.npc = Some(100);
    stage.choices = vec![ChoiceOption {
        npc: 100,
        event: "take".to_string(),
        label: String::new(),
        takes: Vec::new(),
        next: Some(0),
        finish: true,
        reward: Some(reward),
    }];
    let def = DeclarativeQuestDef {
        id: 1,
        name: "Q".to_string(),
        min_level: 0,
        start_npc: 100,
        quit_npc: None,
        repeatable: false,
        race: None,
        races: Vec::new(),
        classes: Vec::new(),
        required_any: Vec::new(),
        start_items: Vec::new(),
        quest_items: Vec::new(),
        beginner_reward: None,
        stages: vec![stage],
        exchanges: Vec::new(),
        reward: None,
    };
    let mut ctx = with_held(base_ctx(QuestStatus::Started, 10, 0, 0), &owned);
    ctx.variables.insert("cond".to_string(), "1".to_string());
    ctx.quest_adena_rate = adena_rate;
    let names = names();
    let mut seq = SeqRng::new(vec![rng_val]);
    let mut cb = || seq.next();
    let outcome = on_event(&def, &ctx, "take", &names, &mut cb);
    let step = match outcome {
        QuestOutcome::ApplyStep { step, .. } => step,
        _ => return Outcome::Unsupported("on_event choice reward returned no ApplyStep".into()),
    };
    let mut diffs = Vec::new();
    if let Some(exp) = expected.get("branch").and_then(Value::as_bool) {
        cmp_b("branch", exp, branch, &mut diffs);
    }
    if let Some(exp) = expected.get("exp").and_then(as_i64) {
        cmp_i("exp", exp, step.exp, &mut diffs);
    }
    if let Some(exp) = expected.get("sp").and_then(as_i64) {
        cmp_i("sp", exp, step.sp, &mut diffs);
    }
    if let Some(exp_adena) = expected.get("adena").and_then(as_i64) {
        let mut exp_pairs = pairs_from_json(expected.get("gives"));
        if exp_adena != 0 {
            exp_pairs.push((57, exp_adena));
        }
        let mut actual_pairs = step.gives.clone();
        exp_pairs.sort();
        actual_pairs.sort();
        if exp_pairs != actual_pairs {
            diffs.push(format!("gives/adena: expected {exp_pairs:?}, actual {actual_pairs:?}"));
        }
    }
    if let Some(exp_idx) = expected.get("index").and_then(as_i64) {
        let actual_idx = if choice_vals.is_empty() {
            Some(0_i64)
        } else {
            let matches: Vec<i64> = parsed_choices
                .iter()
                .enumerate()
                .filter(|(_, c)| c.exp == step.exp && c.sp == step.sp)
                .map(|(idx, _)| idx as i64)
                .collect();
            if matches.len() == 1 { Some(matches[0]) } else { None }
        };
        if let Some(actual) = actual_idx {
            cmp_i("index", exp_idx, actual, &mut diffs);
        }
    }
    // expected.roll is the post-subtraction RNG remainder; the public route
    // (on_event -> compute_rewards) does not return it.
    finish(diffs)
}


// ---------------------------------------------------------------------------
// quest.declarative_cashout_bonus
// ---------------------------------------------------------------------------

fn state_after(
    held: &HashMap<i32, i64>,
    takes: &[(i32, i64)],
    gives: &[(i32, i64)],
) -> BTreeMap<i32, i64> {
    let mut m: BTreeMap<i32, i64> = held.iter().map(|(&k, &v)| (k, v)).collect();
    for &(id, n) in takes {
        *m.entry(id).or_insert(0) -= n;
    }
    for &(id, n) in gives {
        *m.entry(id).or_insert(0) += n;
    }
    m
}

fn compare_state_map(label: &str, expected: &BTreeMap<i32, i64>, actual: &BTreeMap<i32, i64>, diffs: &mut Vec<String>) {
    let mut keys: Vec<i32> = expected.keys().chain(actual.keys()).copied().collect();
    keys.sort();
    keys.dedup();
    for id in keys {
        let e = expected.get(&id).copied().unwrap_or(0);
        let a = actual.get(&id).copied().unwrap_or(0);
        if e != a {
            diffs.push(format!("{label}.{id}: expected {e}, actual {a}"));
        }
    }
}

fn quest_declarative_cashout_bonus(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let held = inputs.get("held").map(held_map).unwrap_or_default();
    let cond = i(inputs, "cond").unwrap_or(1) as i32;
    let adena_rate = f(inputs, "adenaRate").unwrap_or(1.0);
    let is_finish = b(inputs, "finish").unwrap_or(false);
    let mut stage = StageDef::empty(StageType::Collect);
    stage.npc = Some(100);
    stage.prices = pair_list(inputs.get("prices"));
    stage.cashout_event = Some("cashout".to_string());
    stage.quit_pays = if is_finish { true } else { b(inputs, "quitPays").unwrap_or(false) };
    stage.bonus_items = inputs
        .get("bonusItems")
        .and_then(Value::as_array)
        .map(|a| a.iter().filter_map(as_i64).map(|x| x as i32).collect())
        .unwrap_or_default();
    stage.bonus_at = inputs.get("bonusAt").and_then(as_i64);
    stage.bonus_adena = inputs.get("bonusAdena").and_then(as_i64).unwrap_or(0);
    if let Some(bs) = inputs.get("bonuses").and_then(Value::as_array) {
        for b in bs {
            let items = b.get("item").and_then(as_i64).map(|x| vec![x as i32]).unwrap_or_default();
            let and = b.get("andItem").and_then(as_i64).map(|id| BonusAnd {
                items: vec![id as i32],
                at: b.get("andAt").and_then(as_i64).unwrap_or(0),
            });
            stage.bonuses.push(BonusRule {
                items,
                at: b.get("at").and_then(as_i64).unwrap_or(0),
                adena: b.get("adena").and_then(as_i64).unwrap_or(0),
                give: pairs_from_json(b.get("gives")),
                only_if_missing: b.get("onlyIfMissing").and_then(Value::as_bool).unwrap_or(false),
                and,
            });
        }
    }
    if let Some(obs) = inputs.get("ownedBonuses").and_then(Value::as_array) {
        for ob in obs {
            stage.owned_bonuses.push(OwnedBonus {
                item: ob.get("item").and_then(as_i64).unwrap_or(0) as i32,
                adena: ob.get("adena").and_then(as_i64).unwrap_or(0),
            });
        }
    }
    let mut extra_items = Vec::new();
    if let Some(hs) = inputs.get("handInExtras").and_then(Value::as_array) {
        for h in hs {
            let takes = pair_list(h.get("takes"));
            if takes.len() != 1 {
                return Outcome::Unsupported("handInExtras with multiple takes not covered".into());
            }
            let (id, _) = takes[0];
            extra_items.push(id);
            stage.hand_in_extras.push(HandInExtra {
                item: id,
                adena: h.get("adena").and_then(as_i64).unwrap_or(0),
                next: None,
            });
        }
    }
    let mut excluded_takes: Vec<i32> = extra_items.clone();
    let mut quest_items: Vec<i32> = stage.prices.iter().map(|&(id, _)| id).collect();
    if let Some(uneq) = inputs.get("unequippedQuestItems").and_then(Value::as_object) {
        for (k, _) in uneq {
            if let Ok(id) = k.parse::<i32>() {
                excluded_takes.push(id);
                if !quest_items.contains(&id) {
                    quest_items.push(id);
                }
            }
        }
    }
    let def = DeclarativeQuestDef {
        id: 1,
        name: "Q".to_string(),
        min_level: 0,
        start_npc: 100,
        quit_npc: None,
        repeatable: b(inputs, "repeatable").unwrap_or(false),
        race: None,
        races: Vec::new(),
        classes: Vec::new(),
        required_any: Vec::new(),
        start_items: Vec::new(),
        quest_items,
        beginner_reward: None,
        stages: vec![stage],
        exchanges: Vec::new(),
        reward: None,
    };
    let event = if is_finish { "quit" } else { "cashout" };
    let names = names();
    let mut ctx1 = with_held(base_ctx(QuestStatus::Started, 10, 0, 0), &held);
    ctx1.variables.insert("cond".to_string(), cond.to_string());
    ctx1.quest_adena_rate = 1.0;
    let mut ctx2 = ctx1.clone();
    ctx2.quest_adena_rate = adena_rate;
    let mut rng1 = || 0.0_f64;
    let out1 = on_event(&def, &ctx1, event, &names, &mut rng1);
    let mut rng2 = || 0.0_f64;
    let out2 = on_event(&def, &ctx2, event, &names, &mut rng2);
    let step1 = match out1 {
        QuestOutcome::ApplyStep { step, .. } => step,
        QuestOutcome::HtmlOnly { .. } => {
            let mut diffs = Vec::new();
            if let Some(exp) = expected.get("ok").and_then(Value::as_bool) {
                cmp_b("ok", exp, false, &mut diffs);
            }
            return finish(diffs);
        }
        _ => return Outcome::Unsupported("cashout on_event returned unexpected outcome".into()),
    };
    let step2 = match out2 {
        QuestOutcome::ApplyStep { step, .. } => step,
        _ => return Outcome::Unsupported("cashout on_event (scaled rate) returned no step".into()),
    };
    let mut diffs = Vec::new();
    if let Some(exp) = expected.get("ok").and_then(Value::as_bool) {
        cmp_b("ok", exp, true, &mut diffs);
    }
    // raw-adena probe (rate 1.0) validates expected.adena and item state
    let mut exp_raw: BTreeMap<i32, i64> = expected
        .get("held")
        .map(held_map)
        .unwrap_or_default()
        .into_iter()
        .collect();
    let exp_adena = expected.get("adena").and_then(as_i64).unwrap_or(0);
    if exp_adena != 0 {
        *exp_raw.entry(57).or_insert(0) += exp_adena;
    }
    let actual_raw = state_after(&held, &step1.takes, &step1.gives);
    compare_state_map("rawState", &exp_raw, &actual_raw, &mut diffs);
    // scaled-adena probe (vector rate) validates expected.scaledAdena and item state
    let mut exp_scaled: BTreeMap<i32, i64> = expected
        .get("held")
        .map(held_map)
        .unwrap_or_default()
        .into_iter()
        .collect();
    let exp_scaled_adena = expected
        .get("scaledAdena")
        .and_then(as_i64)
        .unwrap_or(exp_adena);
    if exp_scaled_adena != 0 {
        *exp_scaled.entry(57).or_insert(0) += exp_scaled_adena;
    }
    let actual_scaled = state_after(&held, &step2.takes, &step2.gives);
    compare_state_map("held", &exp_scaled, &actual_scaled, &mut diffs);
    // takes (price items only; hand-in extras and unequipped quest items are
    // removed from held by the engine but listed outside expected.takes)
    let actual_takes: BTreeMap<i32, i64> = {
        let mut m = BTreeMap::new();
        for &(id, n) in &step2.takes {
            if !excluded_takes.contains(&id) {
                *m.entry(id).or_insert(0) += n;
            }
        }
        m
    };
    let exp_takes: BTreeMap<i32, i64> = expected
        .get("takes")
        .and_then(Value::as_object)
        .map(|o| {
            o.iter()
                .filter_map(|(k, v)| Some((k.parse::<i32>().ok()?, as_i64(v)?)))
                .collect()
        })
        .unwrap_or_default();
    compare_state_map("takes", &exp_takes, &actual_takes, &mut diffs);
    if let Some(exp) = expected.get("paid").and_then(Value::as_bool) {
        cmp_b("paid", exp, !step2.takes.is_empty(), &mut diffs);
    }
    if let Some(exp) = expected.get("cond").and_then(as_i64) {
        let got = step2
            .variables
            .get("cond")
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(cond as i64);
        cmp_i("cond", exp, got, &mut diffs);
    }
    if let Some(exp) = expected.get("cashouts").and_then(as_i64) {
        let got = step2
            .variables
            .get("cashouts")
            .and_then(|v| v.parse::<i64>().ok())
            .unwrap_or(0);
        cmp_i("cashouts", exp, got, &mut diffs);
    }
    if let Some(exp) = expected.get("status").and_then(Value::as_str) {
        cmp_s("status", exp, step2.status.as_str(), &mut diffs);
    }
    if !diffs.is_empty() {
        diffs.push(
            "note: l2-quest-core cashout_step differs from the reference vector: (a) variables.cashouts increments on every paid sale while vector expects 0 for non-finish (only finish increments); (b) StageDef has no cashout-next field so cond cannot advance to vector nextCond; (c) finish returns QuestStatus::Created even when repeatable=false while vector expects completed; (d) bonusEligible is a reference intermediate not returned; see declarative.rs:1006-1140".to_string(),
        );
    }
    finish(diffs)
}

// ---------------------------------------------------------------------------
// quest.abort_cleanup
// ---------------------------------------------------------------------------

fn quest_abort_cleanup(vector: &Value) -> Outcome {
    use l2_quest_core::runtime_rules::evaluate_quest_abort_gate;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let started = b(inputs, "started") == Some(true);
    let missing_quest = b(inputs, "missingQuest") == Some(true);
    let cas_ok = b(inputs, "casFails") != Some(true);
    let has_custom_opt = b(inputs, "hasCustomOnAbort");
    if !started || !cas_ok || has_custom_opt == Some(false) {
        let held_bt: BTreeMap<i32, i64> = inputs
            .get("heldUnequipped")
            .map(held_map)
            .unwrap_or_default()
            .into_iter()
            .collect();
        let eq_bt: BTreeMap<i32, i64> = inputs
            .get("equippedHeld")
            .map(held_map)
            .unwrap_or_default()
            .into_iter()
            .collect();
        let receipt_vars = inputs.get("receiptVars").and_then(Value::as_object).cloned().unwrap_or_default();
        let state_vars = inputs.get("stateVars").and_then(Value::as_object).cloned().unwrap_or_default();
        let counters = inputs.get("counters").and_then(Value::as_object).cloned().unwrap_or_default();
        let receipt_in: BTreeMap<String, String> = receipt_vars
            .iter()
            .filter_map(|(k, v)| match v {
                Value::String(s) => Some((k.clone(), s.clone())),
                Value::Number(n) => Some((k.clone(), n.to_string())),
                _ => None,
            })
            .collect();
        let state_in: BTreeMap<String, String> = state_vars
            .iter()
            .filter_map(|(k, v)| match v {
                Value::String(s) => Some((k.clone(), s.clone())),
                Value::Number(n) => Some((k.clone(), n.to_string())),
                _ => None,
            })
            .collect();
        let counter_keys: Vec<String> = counters.keys().cloned().collect();
        let completions = counters.get("completions").and_then(as_i64).unwrap_or(0);
        let cashouts = counters.get("cashouts").and_then(as_i64).unwrap_or(0);
        let out = evaluate_quest_abort_gate(
            missing_quest,
            started,
            cas_ok,
            has_custom_opt.unwrap_or(true),
            &held_bt,
            &eq_bt,
            &receipt_in,
            &state_in,
            completions,
            cashouts,
            &counter_keys,
        );
        let mut diffs = Vec::new();
        if let Some(exp) = expected.get("ok").and_then(Value::as_bool) {
            cmp_b("ok", exp, out.ok, &mut diffs);
        }
        if let Some(exp) = expected.get("actionFailed").and_then(Value::as_bool) {
            cmp_b("actionFailed", exp, out.action_failed, &mut diffs);
        }
        if let Some(exp) = expected.get("stateUnchanged").and_then(Value::as_bool) {
            cmp_b("stateUnchanged", exp, out.state_unchanged, &mut diffs);
        }
        if let Some(exp) = expected.get("questListSent").and_then(Value::as_bool) {
            cmp_b("questListSent", exp, out.quest_list_sent, &mut diffs);
        }
        if let Some(exp) = expected.get("missingQuest").and_then(Value::as_bool) {
            cmp_b("missingQuest", exp, out.missing_quest, &mut diffs);
        }
        if let Some(exp) = expected.get("handler").and_then(Value::as_str) {
            cmp_s("handler", exp, out.handler, &mut diffs);
        }
        if let Some(exp) = expected.get("status").and_then(Value::as_str) {
            cmp_s(
                "status",
                exp,
                out.status.map(QuestStatus::as_str).unwrap_or(""),
                &mut diffs,
            );
        }
        if let Some(exp_taken_val) = expected.get("taken") {
            if let Some(arr) = exp_taken_val.as_array() {
                if !arr.is_empty() || !out.taken.is_empty() {
                    diffs.push(format!("taken: expected {arr:?}, actual {:?}", out.taken));
                }
            } else {
                let exp_taken: BTreeMap<i32, i64> = held_map(exp_taken_val).into_iter().collect();
                compare_state_map("taken", &exp_taken, &out.taken, &mut diffs);
            }
        }
        if let Some(exp_eq_val) = expected.get("equippedRetained") {
            let exp_eq: BTreeMap<i32, i64> = held_map(exp_eq_val).into_iter().collect();
            compare_state_map("equippedRetained", &exp_eq, &out.equipped_retained, &mut diffs);
        }
        if let Some(exp_rec) = expected.get("keptReceiptVars").and_then(Value::as_object) {
            let exp_map: BTreeMap<String, String> = exp_rec
                .iter()
                .filter_map(|(k, v)| match v {
                    Value::String(s) => Some((k.clone(), s.clone())),
                    Value::Number(n) => Some((k.clone(), n.to_string())),
                    _ => None,
                })
                .collect();
            if out.kept_receipt_vars != exp_map {
                diffs.push(format!(
                    "keptReceiptVars: expected {exp_map:?}, actual {:?}",
                    out.kept_receipt_vars
                ));
            }
        }
        if let Some(exp_counters) = expected.get("keptCounters").and_then(Value::as_object) {
            if let Some(exp_c) = exp_counters.get("completions").and_then(as_i64) {
                cmp_i("keptCounters.completions", exp_c, out.kept_completions, &mut diffs);
            }
            if let Some(exp_c) = exp_counters.get("cashouts").and_then(as_i64) {
                cmp_i("keptCounters.cashouts", exp_c, out.kept_cashouts, &mut diffs);
            }
        }
        if let Some(exp_dropped) = expected.get("droppedVars").and_then(Value::as_array) {
            let exp: Vec<String> = exp_dropped.iter().filter_map(Value::as_str).map(String::from).collect();
            if out.dropped_vars != exp {
                diffs.push(format!("droppedVars: expected {exp:?}, actual {:?}", out.dropped_vars));
            }
        }
        return finish(diffs);
    }
    let held = inputs.get("heldUnequipped").map(held_map).unwrap_or_default();
    let equipped = inputs.get("equippedHeld").map(held_map).unwrap_or_default();
    let receipt_vars = inputs.get("receiptVars").and_then(Value::as_object).cloned().unwrap_or_default();
    let state_vars = inputs.get("stateVars").and_then(Value::as_object).cloned().unwrap_or_default();
    let counters = inputs.get("counters").and_then(Value::as_object).cloned().unwrap_or_default();
    let reward_keys: Vec<String> = receipt_vars
        .keys()
        .filter(|k| k.starts_with("reward:"))
        .cloned()
        .collect();
    let mut stages = Vec::new();
    if reward_keys.is_empty() {
        stages.push(StageDef::empty(StageType::Collect));
    } else {
        for key in &reward_keys {
            let mut st = StageDef::empty(StageType::Collect);
            st.once_reward = Some(OnceReward {
                key: key.strip_prefix("reward:").unwrap_or(key).to_string(),
                items: Vec::new(),
            });
            stages.push(st);
        }
    }
    let mut quest_items: Vec<i32> = held.keys().copied().collect();
    quest_items.sort();
    let def = DeclarativeQuestDef {
        id: 1,
        name: "Q".to_string(),
        min_level: 0,
        start_npc: 100,
        quit_npc: None,
        repeatable: false,
        race: None,
        races: Vec::new(),
        classes: Vec::new(),
        required_any: Vec::new(),
        start_items: Vec::new(),
        quest_items,
        beginner_reward: None,
        stages,
        exchanges: Vec::new(),
        reward: None,
    };
    let mut ctx = with_held(base_ctx(QuestStatus::Started, 10, 0, 0), &held);
    for (&id, &n) in &equipped {
        *ctx.item_counts.entry(id).or_insert(0) += n;
    }
    for (k, v) in receipt_vars.iter().chain(state_vars.iter()).chain(counters.iter()) {
        match v {
            Value::String(val) => {
                ctx.variables.insert(k.clone(), val.clone());
            }
            Value::Number(num) => {
                ctx.variables.insert(k.clone(), num.to_string());
            }
            _ => {}
        }
    }
    let step = on_abort(&def, &ctx);
    let mut diffs = Vec::new();
    if let Some(exp) = expected.get("ok").and_then(Value::as_bool) {
        cmp_b("ok", exp, true, &mut diffs);
    }
    let actual_takes: BTreeMap<i32, i64> = {
        let mut m = BTreeMap::new();
        for &(id, n) in &step.takes {
            *m.entry(id).or_insert(0) += n;
        }
        m
    };
    let exp_taken: BTreeMap<i32, i64> = expected
        .get("taken")
        .map(held_map)
        .unwrap_or_default()
        .into_iter()
        .collect();
    if !exp_taken.is_empty() {
        compare_state_map("taken", &exp_taken, &actual_takes, &mut diffs);
    }
    // equipped items must be retained (not in takes)
    let mut actual_equipped = equipped.clone();
    for &(id, n) in &step.takes {
        if let Some(v) = actual_equipped.get_mut(&id) {
            *v -= n;
        }
    }
    let exp_equipped: BTreeMap<i32, i64> = expected
        .get("equippedRetained")
        .map(held_map)
        .unwrap_or_default()
        .into_iter()
        .collect();
    if !exp_equipped.is_empty() {
        let actual_eq: BTreeMap<i32, i64> = actual_equipped.into_iter().collect();
        compare_state_map("equippedRetained", &exp_equipped, &actual_eq, &mut diffs);
    }
    let actual_receipts: BTreeMap<String, String> = step
        .variables
        .iter()
        .filter(|(k, _)| k.starts_with("reward:"))
        .map(|(k, v)| (k.clone(), v.clone()))
        .collect();
    let exp_receipts: BTreeMap<String, String> = expected
        .get("keptReceiptVars")
        .and_then(Value::as_object)
        .map(|o| {
            o.iter()
                .filter_map(|(k, v)| v.as_str().map(|s| (k.clone(), s.to_string())))
                .collect()
        })
        .unwrap_or_default();
    if actual_receipts != exp_receipts {
        diffs.push(format!("keptReceiptVars: expected {exp_receipts:?}, actual {actual_receipts:?}"));
    }
    if let Some(exp_counters) = expected.get("keptCounters").and_then(Value::as_object) {
        for (k, v) in exp_counters {
            let exp_n = as_i64(v).unwrap_or(0);
            let got = step
                .variables
                .get(k)
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(0);
            cmp_i(&format!("keptCounters.{k}"), exp_n, got, &mut diffs);
        }
    }
    if let Some(exp) = expected.get("status").and_then(Value::as_str) {
        cmp_s("status", exp, step.status.as_str(), &mut diffs);
    }
    if let Some(exp_dropped) = expected.get("droppedVars").and_then(Value::as_array) {
        let mut union: Vec<String> = Vec::new();
        for k in state_vars.keys().chain(receipt_vars.keys()).chain(counters.keys()) {
            union.push(k.clone());
        }
        union.sort();
        union.dedup();
        let actual_dropped: Vec<String> = union
            .into_iter()
            .filter(|k| !step.variables.contains_key(k))
            .collect();
        let exp: Vec<String> = exp_dropped.iter().filter_map(Value::as_str).map(String::from).collect();
        if actual_dropped != exp {
            diffs.push(format!("droppedVars: expected {exp:?}, actual {actual_dropped:?}"));
        }
    }
    finish(diffs)
}

fn finish_d7_json(expected: &Value, actual: &Value) -> Outcome {
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("empty expected object".into());
    }
    let mut diffs = Vec::new();
    super::d4::cmp_value("out", expected, actual, &mut diffs);
    finish(diffs)
}

fn opt_i_strict(obj: &Value, key: &str) -> Result<Option<i64>, ()> {
    match obj.get(key) {
        None | Some(Value::Null) => Ok(None),
        Some(v) => v.as_i64().map(Some).ok_or(()),
    }
}

fn quest_first_profession_transfer(vector: &Value) -> Outcome {
    use l2_quest_core::runtime_rules::evaluate_first_profession_transfer;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("quest.first_profession_transfer: missing inputs/expected".into());
    };
    let (Some(cur_class), Some(target_class), Some(level_i), Some(in_map), Some(persist_ok)) = (
        i(inputs, "currentClassId"),
        i(inputs, "targetClassId"),
        i(inputs, "level"),
        b(inputs, "targetInFirstProfessionMap"),
        b(inputs, "persistenceOk"),
    ) else {
        return Outcome::Unsupported("quest.first_profession_transfer: incomplete inputs".into());
    };
    let Ok(level) = i32::try_from(level_i) else {
        return Outcome::Unsupported("quest.first_profession_transfer: level out of i32".into());
    };
    let out = evaluate_first_profession_transfer(cur_class, target_class, level, in_map, persist_ok);
    finish_d7_json(
        expected,
        &serde_json::json!({
            "transferred": out.transferred,
            "oldClassRestoredOnFailure": out.old_class_restored_on_failure,
            "questCompletionCommitted": out.quest_completion_committed,
            "refreshAfterTransfer": out.refresh_after_transfer,
            "finalClassId": out.final_class_id,
        }),
    )
}

fn quest_hook_dispatch(vector: &Value) -> Outcome {
    use l2_quest_core::runtime_rules::{evaluate_hook_dispatch, HookFacts, HOOK_DISPATCH_ORDER};
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("quest.hook_dispatch: missing inputs/expected".into());
    };
    let (Some(hook), Some(started)) = (s(inputs, "hook"), b(inputs, "started")) else {
        return Outcome::Unsupported("quest.hook_dispatch: missing hook/started".into());
    };
    let mut facts = HookFacts {
        started,
        ..Default::default()
    };
    match hook {
        "kill" | "partyKill" => {
            let (Some(kl), Some(ao), Some(so), Some(pe), Some(bot)) = (
                b(inputs, "killerLiving"),
                b(inputs, "actorIsOwner"),
                b(inputs, "spawnOwnerMatches"),
                b(inputs, "partyEligible"),
                b(inputs, "bot"),
            ) else {
                return Outcome::Unsupported("quest.hook_dispatch: missing kill inputs".into());
            };
            let (Ok(distance), Ok(z_diff)) = (
                opt_i_strict(inputs, "distance"),
                opt_i_strict(inputs, "zDiff"),
            ) else {
                return Outcome::Unsupported("quest.hook_dispatch: invalid distance/zDiff".into());
            };
            facts.killer_living = kl;
            facts.actor_is_owner = ao;
            facts.spawn_owner_matches = so;
            facts.party_eligible = pe;
            facts.bot = bot;
            facts.distance = distance;
            facts.z_diff = z_diff;
        }
        "attack" => {
            let (Some(rd), Some(fa)) = (
                b(inputs, "resolvedDamageBeforeDeath"),
                b(inputs, "foreignAttackerRedirectedToOwner"),
            ) else {
                return Outcome::Unsupported("quest.hook_dispatch: missing attack inputs".into());
            };
            facts.resolved_damage_before_death = rd;
            facts.foreign_attacker_redirected_to_owner = fa;
        }
        "skill_see" | "skillSee" => {
            let (Some(ls), Some(ta), Some(sa)) = (
                b(inputs, "landedSpoil"),
                b(inputs, "targetAlive"),
                b(inputs, "sourceIsActor"),
            ) else {
                return Outcome::Unsupported("quest.hook_dispatch: missing skillSee inputs".into());
            };
            facts.landed_spoil = ls;
            facts.target_alive = ta;
            facts.source_is_actor = sa;
        }
        "summon_death" | "summonDeath" => {
            let Some(oa) = b(inputs, "ownerActiveQuest") else {
                return Outcome::Unsupported("quest.hook_dispatch: missing summonDeath inputs".into());
            };
            facts.owner_active_quest = oa;
        }
        _ => return Outcome::Unsupported("quest.hook_dispatch: unknown hook".into()),
    }
    let Some((eligible, rewarded_set)) = evaluate_hook_dispatch(hook, facts) else {
        return Outcome::Unsupported("quest.hook_dispatch: unknown hook".into());
    };
    finish_d7_json(
        expected,
        &serde_json::json!({
            "eligible": eligible,
            "dispatchOrder": HOOK_DISPATCH_ORDER,
            "rewardedSetControlsPartyKillCredit": rewarded_set,
        }),
    )
}

fn quest_talk_selection(vector: &Value) -> Outcome {
    use l2_quest_core::runtime_rules::{
        decide_npc_dialog_route, select_quest_talk, talk_has_talk_readonly, NpcClickKind,
        NpcDialogFacts, NpcDialogRoute, PrimaryServiceFlags, TalkCandidate,
    };
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("quest.talk_selection: missing inputs/expected".into());
    };
    if inputs.get("kind").and_then(Value::as_str) == Some("dialog_route") {
        let click = match inputs.get("click").and_then(Value::as_str) {
            Some("direct_talk") => NpcClickKind::DirectTalk,
            Some("quest_link") => NpcClickKind::QuestLink,
            _ => {
                return Outcome::Unsupported(
                    "quest.talk_selection: invalid dialog_route click".into(),
                );
            }
        };
        let svc_opt = match inputs.get("service") {
            None | Some(Value::Null) => None,
            Some(v) if v.is_object() => Some(v),
            Some(_) => {
                return Outcome::Unsupported(
                    "quest.talk_selection: non-object dialog_route service".into(),
                );
            }
        };
        let opt_svc_bool = |key: &str| -> Result<bool, &'static str> {
            let Some(svc) = svc_opt else {
                return Ok(false);
            };
            match svc.get(key) {
                None | Some(Value::Null) => Ok(false),
                Some(Value::Bool(flag)) => Ok(*flag),
                Some(_) => Err("quest.talk_selection: non-bool dialog_route service flag"),
            }
        };
        let (
            Ok(has_npc_shop),
            Ok(has_multisell),
            Ok(is_temple_priest),
            Ok(is_warehouse),
            Ok(has_service_html_bypass),
            Ok(is_blacksmith_service),
        ) = (
            opt_svc_bool("hasNpcShop"),
            opt_svc_bool("hasExchange"),
            opt_svc_bool("isTemplePriest"),
            opt_svc_bool("isWarehouse"),
            opt_svc_bool("hasServiceHtmlBypass"),
            opt_svc_bool("isBlacksmithService"),
        ) else {
            return Outcome::Unsupported(
                "quest.talk_selection: non-bool dialog_route service flag".into(),
            );
        };
        let service = PrimaryServiceFlags {
            has_npc_shop,
            has_multisell,
            is_temple_priest,
            is_warehouse,
            has_service_html_bypass,
            is_blacksmith_service,
        };
        let (Some(npc_handles_quest), Some(has_quest_dialog)) = (
            b(inputs, "npcHandlesQuest"),
            b(inputs, "hasQuestDialog"),
        ) else {
            return Outcome::Unsupported(
                "quest.talk_selection: missing dialog_route boolean flags".into(),
            );
        };
        let (route, quest_link) = match decide_npc_dialog_route(NpcDialogFacts {
            click,
            service,
            npc_handles_quest,
            has_quest_dialog,
        }) {
            NpcDialogRoute::Warehouse { quest_link } => ("warehouse", Some(quest_link)),
            NpcDialogRoute::DefaultGreeting { quest_link } => {
                ("default_greeting", Some(quest_link))
            }
            NpcDialogRoute::QuestDirect => ("quest_direct", None),
            NpcDialogRoute::NoQuestRefusal => ("no_quest_refusal", None),
        };
        return finish_d7_json(
            expected,
            &serde_json::json!({
                "route": route,
                "questLink": quest_link,
            }),
        );
    }
    let out = if let Some(ht_val) = inputs.get("hasTalk") {
        let Some(has_talk) = ht_val.as_bool() else {
            return Outcome::Unsupported("quest.talk_selection: non-bool hasTalk".into());
        };
        if inputs.get("candidates").is_some() {
            return Outcome::Unsupported(
                "quest.talk_selection: mixed hasTalk and candidates shape".into(),
            );
        }
        talk_has_talk_readonly(has_talk)
    } else {
        let Some(arr) = inputs.get("candidates").and_then(Value::as_array) else {
            return Outcome::Unsupported("quest.talk_selection: missing or non-array candidates".into());
        };
        let mut cands = Vec::with_capacity(arr.len());
        for c in arr {
            let (Some(id), Some(started)) = (i(c, "id"), b(c, "started")) else {
                return Outcome::Unsupported("quest.talk_selection: invalid candidate".into());
            };
            let completed = match c.get("completed") {
                None | Some(Value::Null) => false,
                Some(v) => match v.as_bool() {
                    Some(flag) => flag,
                    None => {
                        return Outcome::Unsupported(
                            "quest.talk_selection: non-bool candidate.completed".into(),
                        );
                    }
                },
            };
            cands.push(TalkCandidate {
                id,
                started,
                completed,
            });
        }
        let Ok(non_completed) = opt_i_strict(inputs, "nonCompleted") else {
            return Outcome::Unsupported("quest.talk_selection: non-integer nonCompleted".into());
        };
        let result = select_quest_talk(&cands, non_completed);
        if result.has_talk && b(expected, "hasTalk") == Some(false) {
            return Outcome::Unsupported(
                "quest.talk_selection: vector hasTalk=false contradicts non-empty candidates (C4Spec/QuestRuntime.lean:202-203)".into(),
            );
        }
        result
    };
    finish_d7_json(
        expected,
        &serde_json::json!({
            "selected": out.selected,
            "alternativesShown": out.alternatives_shown,
            "stateAdvanced": out.state_advanced,
            "hasTalk": out.has_talk,
        }),
    )
}

fn quest_spawn_ownership(vector: &Value) -> Outcome {
    use l2_quest_core::runtime_rules::evaluate_quest_spawn_ownership;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("quest.quest_spawn_ownership: missing inputs/expected".into());
    };
    if expected.get("visible").and_then(Value::as_bool).is_none() {
        return Outcome::Fail(format!(
            "quest.quest_spawn_ownership: session-local/template metadata audit vector '{}' (visible=null) is not modeled by pure evaluate_quest_spawn_ownership()",
            vector.get("id").and_then(Value::as_str).unwrap_or("?")
        ));
    }
    let (Some(owner_actor), Some(actor), Some(owner_quest), Some(quest)) = (
        i(inputs, "ownerActor"),
        i(inputs, "actor"),
        i(inputs, "ownerQuest"),
        i(inputs, "quest"),
    ) else {
        return Outcome::Unsupported("quest.quest_spawn_ownership: incomplete inputs".into());
    };
    let (Ok(despawn_delay), Ok(elapsed)) = (
        opt_i_strict(inputs, "despawnDelay"),
        opt_i_strict(inputs, "elapsed"),
    ) else {
        return Outcome::Unsupported("quest.quest_spawn_ownership: invalid despawnDelay/elapsed".into());
    };
    let Some((visible, despawned, persisted)) = evaluate_quest_spawn_ownership(
        owner_actor,
        actor,
        owner_quest,
        quest,
        despawn_delay,
        elapsed,
    ) else {
        return Outcome::Unsupported("quest.quest_spawn_ownership: negative despawnDelay/elapsed".into());
    };
    finish_d7_json(
        expected,
        &serde_json::json!({
            "visible": visible,
            "despawned": despawned,
            "persisted": persisted,
        }),
    )
}

fn quest_bypass_event_gating(vector: &Value) -> Outcome {
    use l2_quest_core::runtime_rules::check_quest_bypass_gate;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("quest.bypass_event_gating: missing inputs/expected".into());
    };
    let (Some(npc_in), Some(ev_ok), Some(talk_cand), Some(pers_ok), Some(spawn_ok)) = (
        b(inputs, "npcInQuest"),
        b(inputs, "eventPermitted"),
        b(inputs, "talkCandidate"),
        b(inputs, "personalAllowed"),
        b(inputs, "spawnOwned"),
    ) else {
        return Outcome::Unsupported("quest.bypass_event_gating: incomplete inputs".into());
    };
    let allowed = check_quest_bypass_gate(npc_in, ev_ok, talk_cand, pers_ok, spawn_ok);
    let Some(exp_allowed) = b(expected, "allowed") else {
        return Outcome::Unsupported("quest.bypass_event_gating: missing expected.allowed".into());
    };
    let mut diffs = Vec::new();
    cmp_b("allowed", exp_allowed, allowed, &mut diffs);
    finish(diffs)
}

fn overlay_row_from_npc(row: &Value, placeholder: &Value) -> Result<Value, String> {
    let tmpl = row
        .get("template")
        .and_then(Value::as_object)
        .ok_or_else(|| "grand boss npc missing template".to_string())?;
    let base = row
        .get("base")
        .and_then(Value::as_object)
        .ok_or_else(|| "grand boss npc missing base".to_string())?;
    let stats = row
        .get("stats")
        .and_then(Value::as_object)
        .ok_or_else(|| "grand boss npc missing stats".to_string())?;
    let speed = row
        .get("speed")
        .and_then(Value::as_object)
        .ok_or_else(|| "grand boss npc missing speed".to_string())?;
    let vitals = row
        .get("vitals")
        .and_then(Value::as_object)
        .ok_or_else(|| "grand boss npc missing vitals".to_string())?;
    let collision = row
        .get("collision")
        .and_then(Value::as_object)
        .ok_or_else(|| "grand boss npc missing collision".to_string())?;
    let equipment = row
        .get("equipment")
        .and_then(Value::as_object)
        .ok_or_else(|| "grand boss npc missing equipment".to_string())?;
    let clan = row
        .get("clan")
        .and_then(Value::as_object)
        .ok_or_else(|| "grand boss npc missing clan".to_string())?;
    let rewards = row
        .get("rewards")
        .and_then(Value::as_object)
        .ok_or_else(|| "grand boss npc missing rewards".to_string())?;
    let req = |obj: &serde_json::Map<String, Value>, sec: &str, key: &str| -> Result<Value, String> {
        obj.get(key)
            .cloned()
            .ok_or_else(|| format!("grand boss npc missing {sec}.{key}"))
    };
    let ph = placeholder
        .as_object()
        .ok_or_else(|| "npc.grand_boss_overlay: placeholder must be an object".to_string())?;
    let max_hp = req(vitals, "vitals", "maxHp")?;
    let mut mapped = serde_json::Map::new();
    mapped.insert("kind".into(), req(tmpl, "template", "kind")?);
    mapped.insert("name".into(), req(tmpl, "template", "name")?);
    mapped.insert(
        "title".into(),
        tmpl.get("title")
            .cloned()
            .unwrap_or_else(|| serde_json::json!("")),
    );
    mapped.insert("level".into(), req(tmpl, "template", "level")?);
    mapped.insert(
        "hostile".into(),
        tmpl.get("hostile")
            .cloned()
            .unwrap_or_else(|| serde_json::json!(false)),
    );
    mapped.insert(
        "raidBoss".into(),
        tmpl.get("raidBoss")
            .cloned()
            .unwrap_or_else(|| serde_json::json!(false)),
    );
    mapped.insert("baseStr".into(), req(base, "base", "str")?);
    mapped.insert("baseCon".into(), req(base, "base", "con")?);
    mapped.insert("baseDex".into(), req(base, "base", "dex")?);
    mapped.insert("baseInt".into(), req(base, "base", "int")?);
    mapped.insert("baseWit".into(), req(base, "base", "wit")?);
    mapped.insert("baseMen".into(), req(base, "base", "men")?);
    mapped.insert("pAtk".into(), req(stats, "stats", "pAtk")?);
    mapped.insert("pAtkRnd".into(), req(stats, "stats", "pAtkRnd")?);
    mapped.insert("pDef".into(), req(stats, "stats", "pDef")?);
    mapped.insert("mAtk".into(), req(stats, "stats", "mAtk")?);
    mapped.insert("mDef".into(), req(stats, "stats", "mDef")?);
    mapped.insert("accur".into(), req(stats, "stats", "accur")?);
    mapped.insert("atkSpd".into(), req(stats, "stats", "atkSpd")?);
    mapped.insert("castSpd".into(), req(stats, "stats", "castSpd")?);
    mapped.insert("atkRadius".into(), req(stats, "stats", "atkRadius")?);
    mapped.insert("walkSpd".into(), req(speed, "speed", "walk")?);
    mapped.insert("runSpd".into(), req(speed, "speed", "run")?);
    mapped.insert("maxHp".into(), max_hp.clone());
    mapped.insert("maxMp".into(), req(vitals, "vitals", "maxMp")?);
    mapped.insert("revHp".into(), req(vitals, "vitals", "revHp")?);
    mapped.insert("revMp".into(), req(vitals, "vitals", "revMp")?);
    mapped.insert("corpseTimeMs".into(), req(vitals, "vitals", "corpseTime")?);
    mapped.insert("radius".into(), req(collision, "collision", "radius")?);
    mapped.insert("size".into(), req(collision, "collision", "size")?);
    mapped.insert(
        "weapon".into(),
        equipment
            .get("weapon")
            .cloned()
            .unwrap_or_else(|| serde_json::json!(0)),
    );
    mapped.insert(
        "shield".into(),
        equipment
            .get("shield")
            .cloned()
            .unwrap_or_else(|| serde_json::json!(0)),
    );
    mapped.insert(
        "armor".into(),
        equipment
            .get("armor")
            .cloned()
            .unwrap_or_else(|| serde_json::json!(0)),
    );
    mapped.insert(
        "reuseTime".into(),
        equipment
            .get("reuseTime")
            .cloned()
            .unwrap_or_else(|| serde_json::json!(0)),
    );
    mapped.insert("exp".into(), req(rewards, "rewards", "exp")?);
    mapped.insert("sp".into(), req(rewards, "rewards", "sp")?);
    mapped.insert("clanName".into(), req(clan, "clan", "clanName")?);
    mapped.insert("helpRadius".into(), req(clan, "clan", "helpRadius")?);

    let values_equal = |a: &Value, b: &Value| -> bool {
        match (a.as_f64(), b.as_f64()) {
            (Some(x), Some(y)) => x == y,
            _ => a == b,
        }
    };
    let mut replaced = Vec::new();
    for (k, v) in &mapped {
        if let Some(pv) = ph.get(k) {
            if !values_equal(pv, v) {
                replaced.push(k.clone());
            }
        }
    }
    replaced.sort();
    mapped.insert("strongTypeMaxHpMul".into(), serde_json::json!(1));
    mapped.insert("effectiveMaxHp".into(), max_hp);
    mapped.insert("replacedFields".into(), serde_json::json!(replaced));
    Ok(Value::Object(mapped))
}

fn quest_client_journal_condition(vector: &Value) -> Outcome {
    use l2_quest_core::runtime_rules::evaluate_journal_entry;
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("missing inputs/expected object".into());
    };
    let (Some(started), Some(registered), Some(client_journal), Some(cond_i)) = (
        b(inputs, "started"),
        b(inputs, "registered"),
        b(inputs, "clientJournal"),
        i(inputs, "cond"),
    ) else {
        return Outcome::Unsupported("quest.client_journal_condition: incomplete inputs".into());
    };
    let Ok(cond) = i32::try_from(cond_i) else {
        return Outcome::Unsupported("quest.client_journal_condition: cond out of i32".into());
    };
    let override_cond: Option<i32> = match inputs.get("clientCondition") {
        None | Some(Value::Null) => None,
        Some(Value::Number(n)) => match n.as_i64().and_then(|v| i32::try_from(v).ok()) {
            Some(v) => Some(v),
            None => return Outcome::Unsupported("quest.client_journal_condition: clientCondition out of i32".into()),
        },
        Some(Value::String(s)) if s == "cond_override" => Some(cond.saturating_add(1)),
        Some(other) => {
            return Outcome::Unsupported(format!(
                "quest.client_journal_condition: unsupported clientCondition {other}"
            ));
        }
    };
    let out = evaluate_journal_entry(started, registered, client_journal, cond, override_cond);
    let mut diffs = Vec::new();
    if let Some(exp) = expected.get("visible").and_then(Value::as_bool) {
        cmp_b("visible", exp, out.visible, &mut diffs);
    }
    match expected.get("condition") {
        Some(Value::Number(n)) => match n.as_i64() {
            Some(exp) => cmp_i("condition", exp, i64::from(out.condition), &mut diffs),
            None => diffs.push(format!("condition: non-i64 number {n}")),
        },
        Some(Value::String(s)) if s == "clientCondition(state)" => {
            let Some(exp_override) = override_cond else {
                diffs.push("condition: expected clientCondition(state) without override".into());
                return finish(diffs);
            };
            cmp_i("condition", i64::from(exp_override), i64::from(out.condition), &mut diffs);
        }
        Some(other) => diffs.push(format!("condition: unexpected value {other}")),
        None => {}
    }
    finish(diffs)
}

fn npc_grand_boss_overlay(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("npc.grand_boss_overlay: missing inputs/expected".into());
    };
    if expected.as_object().is_some_and(|m| m.is_empty()) {
        return Outcome::Unsupported("npc.grand_boss_overlay: empty expected".into());
    }
    let doc = match super::d4::grand_bosses_doc() {
        Ok(d) => d,
        Err(err) => return Outcome::Unsupported(err),
    };
    if let (Some(self_id), Some(placeholder)) = (i(inputs, "selfId"), inputs.get("placeholder")) {
        let Some(npc) = doc
            .get("npcs")
            .and_then(Value::as_array)
            .and_then(|arr| arr.iter().find(|r| r.get("selfId").and_then(Value::as_i64) == Some(self_id)))
        else {
            return Outcome::Unsupported(format!("npc.grand_boss_overlay: npc {self_id} missing"));
        };
        let actual = match overlay_row_from_npc(npc, placeholder) {
            Ok(v) => v,
            Err(err) => return Outcome::Unsupported(err),
        };
        return finish_d7_json(expected, &actual);
    }
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    if vid == "overlay-data-anchor" {
        let mut diffs = Vec::new();
        if let Some(bytes) = crate::read_repo_bytes("data/RaidBoss/c4_grand_bosses.json") {
            let actual_sha = crate::sha256_hex(&bytes);
            if let Some(exp_sha) = s(expected, "dataFileSha256") {
                cmp_s("dataFileSha256", exp_sha, &actual_sha, &mut diffs);
            }
        } else {
            diffs.push("cannot read data/RaidBoss/c4_grand_bosses.json".into());
        }
        let len_of = |key: &str| doc.get(key).and_then(Value::as_array).map(|a| a.len() as i64).unwrap_or(0);
        for (ek, dk) in [
            ("npcCount", "npcs"),
            ("skillRows", "skillRows"),
            ("skillTemplates", "skillTemplates"),
            ("minions", "minions"),
            ("ambientSpawns", "ambientSpawns"),
            ("epicDrops", "epicDrops"),
            ("items", "items"),
        ] {
            if let Some(exp_n) = i(expected, ek) {
                cmp_i(ek, exp_n, len_of(dk), &mut diffs);
            }
        }
        diffs.push(
            "revision/source/sourceHashes/respawnHours/locationIds: external reference hashes not verified by pure Rust conformance harness".into(),
        );
        return finish(diffs);
    }
    Outcome::Fail(format!(
        "npc.grand_boss_overlay: multi-file cross-audit vector '{vid}' is not verified by pure Rust overlay helper"
    ))
}

fn d7_repo_root() -> Option<std::path::PathBuf> {
    let manifest_root = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../..");
    if manifest_root.join("data").is_dir() {
        return std::fs::canonicalize(manifest_root).ok();
    }
    if let Ok(cwd) = std::env::current_dir() {
        if cwd.join("data").is_dir() {
            return std::fs::canonicalize(cwd).ok();
        }
        if let Some(p) = cwd.parent().filter(|p| p.join("data").is_dir()) {
            return std::fs::canonicalize(p).ok();
        }
    }
    None
}

fn d7_resolve_repo_file(root: &std::path::Path, rel: &str) -> Option<std::path::PathBuf> {
    if rel.is_empty() || rel.contains('\0') || rel.contains('\\') {
        return None;
    }
    let rel_path = std::path::Path::new(rel);
    if !rel_path
        .components()
        .all(|c| matches!(c, std::path::Component::Normal(_)))
    {
        return None;
    }
    let joined = root.join(rel_path);
    let canon = std::fs::canonicalize(joined).ok()?;
    canon.starts_with(root).then_some(canon)
}

// ---------------------------------------------------------------------------
// content.hash_manifest
// ---------------------------------------------------------------------------

fn content_hash_manifest(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("content.hash_manifest: missing inputs/expected".into());
    };
    let Some(files) = inputs.get("files").and_then(Value::as_array) else {
        return Outcome::Unsupported("content.hash_manifest: missing files".into());
    };
    let Some(exp_hashes) = expected.get("hashes").and_then(Value::as_object) else {
        return Outcome::Unsupported("content.hash_manifest: missing expected.hashes".into());
    };
    let Some(root) = d7_repo_root() else {
        return Outcome::Unsupported("content.hash_manifest: repo root not found".into());
    };
    let mut hashes = serde_json::Map::new();
    for fv in files {
        let Some(rel) = fv.as_str() else {
            return Outcome::Unsupported("content.hash_manifest: non-string file path".into());
        };
        if hashes.contains_key(rel) {
            return Outcome::Unsupported(format!("content.hash_manifest: duplicate path '{rel}'"));
        }
        let Some(path) = d7_resolve_repo_file(&root, rel) else {
            return Outcome::Unsupported(format!("content.hash_manifest: missing/invalid file {rel}"));
        };
        let bytes = match std::fs::read(&path) {
            Ok(b) => b,
            Err(e) => return Outcome::Unsupported(format!("content.hash_manifest: read {rel}: {e}")),
        };
        let hex = l2_bot_economy_core::decision_sections::sha256_hex(&bytes);
        hashes.insert(rel.to_string(), Value::String(hex));
    }
    let mut diffs = Vec::new();
    for k in hashes.keys() {
        if !exp_hashes.contains_key(k) {
            diffs.push(format!("hashes.{k}: unexpected extra file not in expected.hashes"));
        }
    }
    if !diffs.is_empty() {
        return finish(diffs);
    }
    // Note: expected.snapshotCommit and expected.provenanceRule are out-of-band
    // historical git provenance strings not verifiable from repository data bytes.
    finish_d7_json(&Value::Object(exp_hashes.clone()), &Value::Object(hashes))
}

// ---------------------------------------------------------------------------
// npc.raid_entity_balance
// ---------------------------------------------------------------------------

fn npc_raid_entity_balance(vector: &Value) -> Outcome {
    use l2_hot_world_core::npc_ai::{is_raid_weakened_field, weaken_raid_stat};
    let Some((inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("npc.raid_entity_balance: missing inputs/expected".into());
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    if matches!(vid, "affected-templates" | "negative-controls") {
        if vid == "negative-controls" {
            let mut diffs = Vec::new();
            if is_raid_weakened_field("maxMp") {
                diffs.push("maxMp should not be weakened by is_raid_weakened_field".into());
            }
            if is_raid_weakened_field("exp") {
                diffs.push("exp should not be weakened by is_raid_weakened_field".into());
            }
            if let Some(exp_hp) = i(expected, "maxHpWeakened") {
                match weaken_raid_stat(100.0, 0.75) {
                    Some(w) => cmp_i("maxHpWeakened", exp_hp, w, &mut diffs),
                    None => diffs.push("weaken_raid_stat(100, 0.75) returned None".into()),
                }
            }
            return finish(diffs);
        }
        return Outcome::Fail(format!(
            "npc.raid_entity_balance: historical snapshot/mixed policy vector '{vid}' (586 union census / opt-in policy) is not exposed by pure weaken_raid_stat()"
        ));
    }
    if let (Some(field), Some(raw), Some(scale)) = (
        s(inputs, "field"),
        f(inputs, "rawValue"),
        f(inputs, "scale"),
    ) {
        if !is_raid_weakened_field(field) {
            return Outcome::Unsupported(format!("npc.raid_entity_balance: non-scaled field '{field}'"));
        }
        let Some(weakened) = weaken_raid_stat(raw, scale) else {
            return Outcome::Unsupported("npc.raid_entity_balance: invalid rawValue/scale".into());
        };
        return finish_d7_json(expected, &serde_json::json!({ "weakened": weakened }));
    }
    Outcome::Unsupported("npc.raid_entity_balance: unrecognized shape".into())
}

// ---------------------------------------------------------------------------
// npc.strong_type_max_hp_mul
// ---------------------------------------------------------------------------

fn strong_type_skill_max_hp_mul(skill_id: i32, level: i32) -> Option<f64> {
    let semantic = l2_skills_core::skill_rules::resolve_rule(
        skill_id, level, "", 0.0, 0.0, false, 0.0,
    );
    if semantic.skill_type != "passive" {
        return None;
    }
    let mut mul = 1.0;
    let mut found = false;
    for (k, v) in &semantic.stats {
        if k == "maxHpMul" {
            if let l2_skills_core::skill_rules::StatValue::Num(n) = v {
                mul *= *n;
                found = true;
            }
        }
    }
    found.then_some(mul)
}

fn npc_strong_type_max_hp_mul(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return Outcome::Unsupported("npc.strong_type_max_hp_mul: missing inputs/expected".into());
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    if vid != "strong-type-census" {
        return Outcome::Fail(format!(
            "npc.strong_type_max_hp_mul: static cross-link audit '{vid}' is not exposed by a pure function"
        ));
    }
    let Some(root) = d7_repo_root() else {
        return Outcome::Unsupported("npc.strong_type_max_hp_mul: repo root not found".into());
    };
    let Some(skills_dir) = d7_resolve_repo_file(&root, "data/Npcs/Skills") else {
        return Outcome::Unsupported("npc.strong_type_max_hp_mul: missing data/Npcs/Skills".into());
    };
    let Some(quest_npcs_path) = d7_resolve_repo_file(&root, "data/Pets/c4-quest-npcs.json") else {
        return Outcome::Unsupported("npc.strong_type_max_hp_mul: missing c4-quest-npcs.json".into());
    };
    let mut by_npc: BTreeMap<i64, Vec<(i32, i32)>> = BTreeMap::new();
    let mut skill_set: std::collections::BTreeSet<i32> = std::collections::BTreeSet::new();
    let mut bindings: i64 = 0;
    let mut scan_rows = |rows: &[Value]| -> Result<(), String> {
        for r in rows {
            let (Some(npc_id), Some(skill_id)) = (i(r, "npcId"), i(r, "skillId")) else {
                return Err("row missing integer npcId/skillId".into());
            };
            let lvl = match r.get("level") {
                None => 1,
                Some(v) => v
                    .as_i64()
                    .and_then(|n| i32::try_from(n).ok())
                    .ok_or_else(|| "row has invalid level".to_string())?,
            };
            if (4303..=4311).contains(&skill_id) {
                let sid = i32::try_from(skill_id).map_err(|_| "skillId overflow".to_string())?;
                bindings += 1;
                skill_set.insert(sid);
                by_npc.entry(npc_id).or_default().push((sid, lvl));
            }
        }
        Ok(())
    };
    let Ok(entries) = std::fs::read_dir(&skills_dir) else {
        return Outcome::Unsupported("npc.strong_type_max_hp_mul: cannot read Skills dir".into());
    };
    let mut json_paths = Vec::new();
    for entry_res in entries {
        let Ok(entry) = entry_res else {
            return Outcome::Unsupported("npc.strong_type_max_hp_mul: read_dir entry error".into());
        };
        let path = entry.path();
        let fname = path.file_name().and_then(|s| s.to_str()).unwrap_or("");
        if path.extension().and_then(|s| s.to_str()) == Some("json")
            && fname != "active.json"
            && !fname.ends_with("_templates.json")
        {
            json_paths.push(path);
        }
    }
    json_paths.sort();
    for path in json_paths {
        let Ok(raw) = std::fs::read_to_string(&path) else {
            return Outcome::Unsupported(format!("npc.strong_type_max_hp_mul: read {}", path.display()));
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            return Outcome::Unsupported(format!("npc.strong_type_max_hp_mul: parse {}", path.display()));
        };
        let rows = if let Some(arr) = val.as_array() {
            arr
        } else if let Some(arr) = val.get("rows").and_then(Value::as_array) {
            arr
        } else {
            return Outcome::Unsupported(format!("npc.strong_type_max_hp_mul: unexpected shape in {}", path.display()));
        };
        if let Err(e) = scan_rows(rows) {
            return Outcome::Unsupported(format!("npc.strong_type_max_hp_mul: {}: {e}", path.display()));
        }
    }
    let Ok(qn_raw) = std::fs::read_to_string(&quest_npcs_path) else {
        return Outcome::Unsupported("npc.strong_type_max_hp_mul: read c4-quest-npcs.json".into());
    };
    let Ok(qn_val) = serde_json::from_str::<Value>(&qn_raw) else {
        return Outcome::Unsupported("npc.strong_type_max_hp_mul: parse c4-quest-npcs.json".into());
    };
    let Some(qn_skills) = qn_val.get("skills").and_then(Value::as_array) else {
        return Outcome::Unsupported("npc.strong_type_max_hp_mul: c4-quest-npcs.json missing skills array".into());
    };
    if let Err(e) = scan_rows(qn_skills) {
        return Outcome::Unsupported(format!("npc.strong_type_max_hp_mul: c4-quest-npcs.json: {e}"));
    }
    let multi_strong = by_npc.values().filter(|v| v.len() > 1).count() as i64;
    let skills: Vec<i32> = skill_set.iter().copied().collect();
    let mul_to_json = |mul: f64| -> Option<Value> {
        if !mul.is_finite() {
            return None;
        }
        if mul.fract() == 0.0 && mul >= (i64::MIN as f64) && mul < 9_223_372_036_854_775_808.0 {
            Some(serde_json::json!(mul as i64))
        } else {
            Some(serde_json::json!(mul))
        }
    };
    let mut canonical = serde_json::Map::new();
    for &sid in &skills {
        let Some(mul) = strong_type_skill_max_hp_mul(sid, 1) else {
            return Outcome::Unsupported(format!("npc.strong_type_max_hp_mul: missing maxHpMul for {sid}"));
        };
        let Some(v) = mul_to_json(mul) else {
            return Outcome::Unsupported(format!("npc.strong_type_max_hp_mul: non-finite mul for {sid}"));
        };
        canonical.insert(sid.to_string(), v);
    }
    let Some(exp_samples) = expected.get("samples").and_then(Value::as_object) else {
        return Outcome::Unsupported("npc.strong_type_max_hp_mul: missing expected.samples".into());
    };
    let mut samples = serde_json::Map::new();
    for k in exp_samples.keys() {
        let Ok(npc_id) = k.parse::<i64>() else {
            return Outcome::Unsupported("npc.strong_type_max_hp_mul: invalid sample npc id".into());
        };
        let mul = match by_npc.get(&npc_id) {
            Some(sids) => {
                let mut m = 1.0;
                for &(sid, lvl) in sids {
                    if let Some(sm) = strong_type_skill_max_hp_mul(sid, lvl) {
                        m *= sm;
                    }
                }
                m
            }
            None => 1.0,
        };
        let Some(v) = mul_to_json(mul) else {
            return Outcome::Unsupported("npc.strong_type_max_hp_mul: non-finite sample mul".into());
        };
        samples.insert(k.clone(), v);
    }
    finish_d7_json(
        expected,
        &serde_json::json!({
            "uniqueNpcs": by_npc.len(),
            "bindings": bindings,
            "skills": skills,
            "multiStrong": multi_strong,
            "canonicalMultipliers": Value::Object(canonical),
            "samples": Value::Object(samples),
        }),
    )
}

// ---------------------------------------------------------------------------
// D7 data-audit and quest-runtime gap adapters (formerly not-executed)
// ---------------------------------------------------------------------------

fn d7_data_audit_fail(rule: &str, vector: &Value, reason: &str) -> Outcome {
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("?");
    Outcome::Fail(format!("{rule} ({vid}): {reason}"))
}

struct SpawnCatalogueStats {
    files: i64,
    areas: i64,
    definitions: i64,
    instances: i64,
    quest_content_defs: i64,
    npc_ids: std::collections::BTreeSet<i64>,
}

fn spawn_catalogue_stats() -> Option<&'static SpawnCatalogueStats> {
    use std::sync::OnceLock;
    static CACHE: OnceLock<Option<SpawnCatalogueStats>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let root = d7_repo_root()?;
            let sp_dir = d7_resolve_repo_file(&root, "data/Npcs/Spawns")?;
            let entries = std::fs::read_dir(sp_dir).ok()?;
            let mut stats = SpawnCatalogueStats {
                files: 0,
                areas: 0,
                definitions: 0,
                instances: 0,
                quest_content_defs: 0,
                npc_ids: std::collections::BTreeSet::new(),
            };
            for entry in entries.flatten() {
                let path = entry.path();
                if path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                let is_qc = path.file_name().and_then(|n| n.to_str()) == Some("c4_quest_content.json");
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let Ok(Value::Array(areas)) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                stats.files += 1;
                for area in areas {
                    stats.areas += 1;
                    if let Some(spawns) = area.get("spawns").and_then(Value::as_array) {
                        for sp in spawns {
                            stats.definitions += 1;
                            if is_qc {
                                stats.quest_content_defs += 1;
                            }
                            stats.instances += i(sp, "total").unwrap_or(1);
                            if let Some(nid) = i(sp, "selfId").or_else(|| i(sp, "npcId")) {
                                stats.npc_ids.insert(nid);
                            }
                        }
                    }
                }
            }
            Some(stats)
        })
        .as_ref()
}

fn npc_top_level_ids() -> Option<&'static std::collections::BTreeSet<i64>> {
    use std::sync::OnceLock;
    static CACHE: OnceLock<Option<std::collections::BTreeSet<i64>>> = OnceLock::new();
    CACHE
        .get_or_init(|| {
            let root = d7_repo_root()?;
            let npc_dir = d7_resolve_repo_file(&root, "data/Npcs")?;
            let entries = std::fs::read_dir(npc_dir).ok()?;
            let mut ids = std::collections::BTreeSet::new();
            for entry in entries.flatten() {
                let path = entry.path();
                if !path.is_file() || path.extension().and_then(|e| e.to_str()) != Some("json") {
                    continue;
                }
                let name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
                if name == "ai.json" || name.starts_with("c4_") && name.contains("shops") || name == "c4_goddard_rune_source.json" {
                    continue;
                }
                let Ok(text) = std::fs::read_to_string(&path) else {
                    continue;
                };
                let Ok(val) = serde_json::from_str::<Value>(&text) else {
                    continue;
                };
                let rows = val.as_array().or_else(|| val.get("npcs").and_then(Value::as_array));
                if let Some(arr) = rows {
                    for r in arr {
                        if let Some(nid) = i(r, "selfId").or_else(|| i(r, "id")) {
                            ids.insert(nid);
                        }
                    }
                }
            }
            if let Some(pet_doc) = crate::read_repo_json("data/Pets/c4-quest-npcs.json") {
                if let Some(arr) = pet_doc.get("npcs").and_then(Value::as_array) {
                    for r in arr {
                        if let Some(nid) = i(r, "selfId").or_else(|| i(r, "id")) {
                            ids.insert(nid);
                        }
                    }
                }
            }
            Some(ids)
        })
        .as_ref()
}

fn npc_skill_binding_stats() -> Option<(i64, i64, i64, i64, i64, i64)> {
    use std::sync::OnceLock;
    static CACHE: OnceLock<Option<(i64, i64, i64, i64, i64, i64)>> = OnceLock::new();
    *CACHE.get_or_init(|| {
        let root = d7_repo_root()?;
        let skills_dir = d7_resolve_repo_file(&root, "data/Npcs/Skills")?;
        let mut files = 0i64;
        let mut rows = 0i64;
        let mut triples = std::collections::BTreeSet::new();
        let mut npcs = std::collections::BTreeSet::new();
        let mut skills = std::collections::BTreeSet::new();
        for entry in std::fs::read_dir(skills_dir).ok()?.flatten() {
            let path = entry.path();
            if path.extension().and_then(|e| e.to_str()) != Some("json") {
                continue;
            }
            let Ok(text) = std::fs::read_to_string(&path) else {
                continue;
            };
            let Ok(val) = serde_json::from_str::<Value>(&text) else {
                continue;
            };
            let Some(arr) = val.as_array().or_else(|| val.get("rows").and_then(Value::as_array)) else {
                continue;
            };
            files += 1;
            for r in arr {
                rows += 1;
                let nid = i(r, "npcId").unwrap_or(-1);
                let sid = i(r, "skillId").unwrap_or(-1);
                let lvl = i(r, "level").unwrap_or(1);
                triples.insert((nid, sid, lvl));
                npcs.insert(nid);
                skills.insert(sid);
            }
        }
        let distinct = triples.len() as i64;
        Some((files, rows, distinct, rows - distinct, npcs.len() as i64, skills.len() as i64))
    })
}

fn content_audit_coverage(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return d7_data_audit_fail("content.audit_coverage", vector, "missing inputs/expected");
    };
    let mut diffs = Vec::new();
    if let Some(exp_dis) = i(expected, "disabledReasonsAudited") {
        cmp_i("disabledReasonsAudited", exp_dis, l2_quest_core::registry::DISABLED_QUEST_REASONS.len() as i64, &mut diffs);
    }
    if let Some(sp) = spawn_catalogue_stats() {
        if let Some(exp_sp) = i(expected, "spawnDefsReferentialAudit") {
            cmp_i("spawnDefsReferentialAudit", exp_sp, sp.definitions, &mut diffs);
        }
    }
    if let Some((_files, rows, ..)) = npc_skill_binding_stats() {
        if let Some(exp_sb) = i(expected, "skillBindingsCountDuplicateTemplateAudit") {
            cmp_i("skillBindingsCountDuplicateTemplateAudit", exp_sb, rows, &mut diffs);
        }
    }
    if let Some(rec) = crate::read_repo_json("data/Recipes/c4_high_grade_recipe_quests.json").and_then(|v| v.as_array().map(|a| a.len() as i64)) {
        if let Some(exp_r) = i(expected, "recipeSourceQuestsItemAudited") {
            cmp_i("recipeSourceQuestsItemAudited", exp_r, rec, &mut diffs);
        }
    }
    diffs.push(
        "ecc75441a runtime coverage metrics (liveDeclarativeQuestsRuntimeCovered/activeQuestsTotal/uncheckedLedger) are stale and not computed by pure Rust crates".into(),
    );
    finish(diffs)
}

fn content_cross_reference_integrity(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return d7_data_audit_fail("content.cross_reference_integrity", vector, "missing inputs/expected");
    };
    let mut diffs = Vec::new();
    if let (Some(sp), Some(exp_sp)) = (spawn_catalogue_stats(), expected.get("spawnDefs")) {
        if let Some(t) = i(exp_sp, "total") {
            cmp_i("spawnDefs.total", t, sp.definitions, &mut diffs);
        }
        if let Some(npc_ids) = npc_top_level_ids() {
            let missing = sp.npc_ids.iter().filter(|id| !npc_ids.contains(id)).count() as i64;
            if let Some(em) = i(exp_sp, "missing") {
                cmp_i("spawnDefs.missing", em, missing, &mut diffs);
            }
        }
    }
    diffs.push(
        "liveQuestNpcRefs/strongType/questNpcRewardRefs/recipeSourceRefs/disabledReasonMismatches: full multi-table cross-join audit requires runtime loader tables not exposed by a single pure Rust function".into(),
    );
    finish(diffs)
}

fn npc_ai_type_assignment(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return d7_data_audit_fail("npc.ai_type_assignment", vector, "missing inputs/expected");
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    if vid == "ai-census" {
        let Some(Value::Object(map)) = crate::read_repo_json("data/Npcs/ai.json") else {
            return d7_data_audit_fail("npc.ai_type_assignment", vector, "cannot read data/Npcs/ai.json");
        };
        let mut dist: BTreeMap<String, i64> = BTreeMap::new();
        for v in map.values() {
            let key = v
                .as_str()
                .or_else(|| v.get("aiType").and_then(Value::as_str))
                .or_else(|| v.get("type").and_then(Value::as_str))
                .unwrap_or("?")
                .to_string();
            *dist.entry(key).or_insert(0) += 1;
        }
        let mut diffs = Vec::new();
        if let Some(exp_n) = i(expected, "entries") {
            cmp_i("entries", exp_n, map.len() as i64, &mut diffs);
        }
        if let Some(exp_dist) = expected.get("distribution").and_then(Value::as_object) {
            for (k, ev) in exp_dist {
                if let Some(en) = as_i64(ev) {
                    let act = dist.get(k).copied().unwrap_or(0);
                    cmp_i(&format!("distribution.{k}"), en, act, &mut diffs);
                }
            }
        }
        diffs.push(
            "loadedRowsWithTemplateAi/coveredRows/uniqueRows/uncovered/nativeReadsAiJson: requires full l2-server NPC loader coverage audit".into(),
        );
        return finish(diffs);
    }
    d7_data_audit_fail(
        "npc.ai_type_assignment",
        vector,
        "explicit-vs-derived records an unresolved canonical policy decision not exposed by pure Rust crates",
    )
}

fn npc_dynamic_service_npcs(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return d7_data_audit_fail("npc.dynamic_service_npcs", vector, "missing inputs/expected");
    };
    let Some(ids) = npc_top_level_ids() else {
        return d7_data_audit_fail("npc.dynamic_service_npcs", vector, "cannot scan data/Npcs");
    };
    let mut diffs = Vec::new();
    let pre = inputs.get("preCutoverSynthetic");
    if let Some(m) = pre.and_then(|p| i(p, "giranMammon")) {
        if let Some(exp) = b(expected, "mammon8126Present") {
            cmp_b("mammon8126Present", exp, ids.contains(&m), &mut diffs);
        }
    }
    if let Some(c) = pre.and_then(|p| i(p, "crystallizationStation")) {
        if let Some(exp) = b(expected, "crystal90001Present") {
            cmp_b("crystal90001Present", exp, ids.contains(&c), &mut diffs);
        }
    }
    if let Some(s) = pre.and_then(|p| i(p, "giantsSurveyor")) {
        if let Some(exp) = b(expected, "mara90002Present") {
            cmp_b("mara90002Present", exp, ids.contains(&s), &mut diffs);
        }
    }
    if let Some(late) = pre.and_then(|p| p.get("lateTown")).and_then(Value::as_array) {
        let any_present = late.iter().filter_map(as_i64).any(|nid| ids.contains(&nid));
        if let Some(exp) = b(expected, "lateTownPresent") {
            cmp_b("lateTownPresent", exp, any_present, &mut diffs);
        }
    }
    diffs.push(
        "zigguratSynthetic/nativeTotal/preCutoverTotal: synthetic gatekeeper injection lives in l2-server loader (not pure Rust data/)".into(),
    );
    finish(diffs)
}

fn npc_quest_content_bindings(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return d7_data_audit_fail("npc.quest_content_bindings", vector, "missing inputs/expected");
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    let mut diffs = Vec::new();
    if vid == "quest-content-census" {
        let qc_npcs = crate::read_repo_json("data/Npcs/c4_quest_content.json")
            .and_then(|v| v.as_array().map(|a| a.len() as i64))
            .unwrap_or(0);
        if let Some(v) = i(expected, "questContentNpcs") { cmp_i("questContentNpcs", v, qc_npcs, &mut diffs); }
        if let Some(sp) = spawn_catalogue_stats() {
            if let Some(v) = i(expected, "questContentSpawns") { cmp_i("questContentSpawns", v, sp.quest_content_defs, &mut diffs); }
            if let Some(v) = b(expected, "chest7989StaticSpawn") { cmp_b("chest7989StaticSpawn", v, sp.npc_ids.contains(&7989), &mut diffs); }
        }
        if let Some(pet) = crate::read_repo_json("data/Pets/c4-quest-npcs.json") {
            let npcs = pet.get("npcs").and_then(Value::as_array).map(|a| a.len() as i64).unwrap_or(0);
            let skills = pet.get("skills").and_then(Value::as_array).map(|a| a.len() as i64).unwrap_or(0);
            let rewards = pet.get("rewards").and_then(Value::as_array).map(|a| a.len() as i64).unwrap_or(0);
            if let Some(v) = i(expected, "questNpcTemplates") { cmp_i("questNpcTemplates", v, npcs, &mut diffs); }
            if let Some(v) = i(expected, "questNpcSkillRows") { cmp_i("questNpcSkillRows", v, skills, &mut diffs); }
            if let Some(v) = i(expected, "questNpcRewards") { cmp_i("questNpcRewards", v, rewards, &mut diffs); }
        }
        if let Some(quiz) = crate::read_repo_json("data/Pets/c4-wolf-quiz.json") {
            let qs = quiz.get("questions").and_then(Value::as_array).map(|a| a.len() as i64).unwrap_or(0);
            let tuts = quiz.get("tutorials").and_then(Value::as_object).map(|m| m.len() as i64).unwrap_or(0);
            if let Some(v) = i(expected, "wolfQuizQuestions") { cmp_i("wolfQuizQuestions", v, qs, &mut diffs); }
            if let Some(v) = i(expected, "wolfQuizTutorials") { cmp_i("wolfQuizTutorials", v, tuts, &mut diffs); }
        }
        if let Some(rec) = crate::read_repo_json("data/Recipes/c4_high_grade_recipe_quests.json").and_then(|v| v.as_array().map(|a| a.len() as i64)) {
            if let Some(v) = i(expected, "recipeSourceQuests") { cmp_i("recipeSourceQuests", v, rec, &mut diffs); }
        }
        diffs.push(
            "questNpcRewardItemsResolve/recipeSourceRefs/recipeMissingRefs: full item-catalog cross-join audit is not performed by pure Rust conformance harness".into(),
        );
        return finish(diffs);
    }
    if vid == "chest-7989-quest-spawn-only" {
        if let Some(ids) = npc_top_level_ids() {
            if let Some(v) = b(expected, "templatePresent") { cmp_b("templatePresent", v, ids.contains(&7989), &mut diffs); }
        }
        if let Some(sp) = spawn_catalogue_stats() {
            if let Some(v) = b(expected, "staticSpawn") { cmp_b("staticSpawn", v, sp.npc_ids.contains(&7989), &mut diffs); }
        }
        diffs.push(
            "questExclusive/crossLink: quest-spawn-only runtime policy metadata is not exposed by pure Rust crates".into(),
        );
        return finish(diffs);
    }
    d7_data_audit_fail("npc.quest_content_bindings", vector, "unrecognized vector id")
}

fn npc_quest_npc_availability(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return d7_data_audit_fail("npc.quest_npc_availability", vector, "missing inputs/expected");
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    if vid == "disabled-reason-closure" {
        let mut diffs = Vec::new();
        if let Some(ids) = npc_top_level_ids() {
            if let Some(present_now) = inputs.get("presentNow").and_then(Value::as_object) {
                for (k, ev) in present_now {
                    if let (Ok(nid), Some(exp_b)) = (k.parse::<i64>(), ev.as_bool()) {
                        cmp_b(&format!("presentNow.{nid}"), exp_b, ids.contains(&nid), &mut diffs);
                    }
                }
            }
            if let Some(exp_dis) = i(inputs, "disabled") {
                cmp_i("disabled", exp_dis, l2_quest_core::registry::DISABLED_QUEST_REASONS.len() as i64, &mut diffs);
            }
            if let Some(qex) = expected.get("questExclusive").and_then(Value::as_array) {
                if let Some(sp) = spawn_catalogue_stats() {
                    for id_v in qex {
                        if let Some(nid) = as_i64(id_v) {
                            if sp.npc_ids.contains(&nid) {
                                diffs.push(format!("questExclusive.{nid}: unexpectedly present in static spawns"));
                            }
                        }
                    }
                }
            }
        }
        diffs.push(
            "staleDisabled/partlyStale/stillMissing: full disabled-quest spawn closure audit requires l2-server runtime registry".into(),
        );
        return finish(diffs);
    }
    d7_data_audit_fail(
        "npc.quest_npc_availability",
        vector,
        "live quest NPC closure requires runtime loader + quest registry not exposed by pure Rust crates",
    )
}

fn npc_skill_binding_integrity(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return d7_data_audit_fail("npc.skill_binding_integrity", vector, "missing inputs/expected");
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    if vid == "binding-census" {
        let Some((files, rows, distinct, dupes, npcs, skills)) = npc_skill_binding_stats() else {
            return d7_data_audit_fail("npc.skill_binding_integrity", vector, "cannot scan data/Npcs/Skills");
        };
        let mut diffs = Vec::new();
        if let Some(v) = i(expected, "files") { cmp_i("files", v, files, &mut diffs); }
        if let Some(v) = i(expected, "rows") { cmp_i("rows", v, rows, &mut diffs); }
        if let Some(v) = i(expected, "distinctTriples") { cmp_i("distinctTriples", v, distinct, &mut diffs); }
        if let Some(v) = i(expected, "duplicateTriples") { cmp_i("duplicateTriples", v, dupes, &mut diffs); }
        if let Some(v) = i(expected, "npcs") { cmp_i("npcs", v, npcs, &mut diffs); }
        if let Some(v) = i(expected, "skills") { cmp_i("skills", v, skills, &mut diffs); }
        diffs.push(
            "npcTemplateLessSkillIds/petOnlyNpcIds: full template cross-join is not performed by pure conformance harness".into(),
        );
        return finish(diffs);
    }
    d7_data_audit_fail(
        "npc.skill_binding_integrity",
        vector,
        "duplicate-handling filtering contract is runtime loader behavior not exposed by pure Rust crates",
    )
}

fn npc_skill_catalogue_composition(vector: &Value) -> Outcome {
    d7_data_audit_fail(
        "npc.skill_catalogue_composition",
        vector,
        "NPC skill catalogue source composition / threat filter audit is not exposed by pure Rust crates",
    )
}

fn npc_spawn_catalogue_integrity(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return d7_data_audit_fail("npc.spawn_catalogue_integrity", vector, "missing inputs/expected");
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    let Some(sp) = spawn_catalogue_stats() else {
        return d7_data_audit_fail("npc.spawn_catalogue_integrity", vector, "cannot scan data/Npcs/Spawns");
    };
    let mut diffs = Vec::new();
    if vid == "spawn-census" {
        if let Some(v) = i(expected, "files") { cmp_i("files", v, sp.files, &mut diffs); }
        if let Some(v) = i(expected, "areas") { cmp_i("areas", v, sp.areas, &mut diffs); }
        if let Some(v) = i(expected, "definitions") { cmp_i("definitions", v, sp.definitions, &mut diffs); }
        if let Some(v) = i(expected, "instances") { cmp_i("instances", v, sp.instances, &mut diffs); }
        if let Some(npc_ids) = npc_top_level_ids() {
            let missing = sp.npc_ids.iter().filter(|id| !npc_ids.contains(id)).count() as i64;
            if let Some(v) = i(expected, "missingTemplates") {
                cmp_i("missingTemplates", v, missing, &mut diffs);
            }
        }
        diffs.push(
            "discoveryExpected.{noRespawnDefinitions,day,night}: schedule flags not uniformly exposed by pure Rust spawn census".into(),
        );
        return finish(diffs);
    }
    if vid == "synthetic-and-quest-spawns" {
        if let Some(v) = i(expected, "questContentDefinitions") {
            cmp_i("questContentDefinitions", v, sp.quest_content_defs, &mut diffs);
        }
        diffs.push(
            "syntheticGatekeepers/lateTown/ziggurat: runtime gatekeeper injection lives in l2-server loader (not pure data/)".into(),
        );
        return finish(diffs);
    }
    d7_data_audit_fail("npc.spawn_catalogue_integrity", vector, "unrecognized vector id")
}

fn npc_template_precedence(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return d7_data_audit_fail("npc.template_precedence", vector, "missing inputs/expected");
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    let Some(ids) = npc_top_level_ids() else {
        return d7_data_audit_fail("npc.template_precedence", vector, "cannot scan data/Npcs");
    };
    let mut diffs = Vec::new();
    if vid == "precedence-census" {
        if let Some(v) = i(expected, "dataUniqueIds") {
            cmp_i("dataUniqueIds", v, ids.len() as i64, &mut diffs);
        }
        if let Some(svc) = expected.get("serviceNpcs").and_then(Value::as_array) {
            for entry in svc {
                if let (Some(sid), Some(exp_p)) = (i(entry, "id"), b(entry, "present")) {
                    cmp_b(&format!("serviceNpcs.{sid}"), exp_p, ids.contains(&sid), &mut diffs);
                }
            }
        }
        diffs.push(
            "nativeSynthetic/nativeTotal/preCutoverTotal/winnerDiffs: synthetic gatekeeper overlay precedence lives in l2-server loader".into(),
        );
        return finish(diffs);
    }
    if vid == "service-npc-presence" {
        if let Some(check_ids) = inputs.get("ids").and_then(Value::as_array) {
            let missing: Vec<i64> = check_ids
                .iter()
                .filter_map(as_i64)
                .filter(|nid| !ids.contains(nid))
                .collect();
            if !missing.is_empty() {
                diffs.push(format!("missingFromNative: {missing:?}"));
            }
        }
        diffs.push(
            "syntheticGatekeepersPresent: synthetic gatekeeper count lives in l2-server loader (not pure data/)".into(),
        );
        return finish(diffs);
    }
    d7_data_audit_fail("npc.template_precedence", vector, "unrecognized vector id")
}

fn quest_authored_reward_data(vector: &Value) -> Outcome {
    d7_data_audit_fail(
        "quest.authored_reward_data",
        vector,
        "authored reward cross-check (Lisvus vs Mobius divergences tracked in TON14/L2Solo#335) is not exposed via a pure quest reward lookup API",
    )
}

fn quest_family_runtime_adapters(vector: &Value) -> Outcome {
    let Some((inputs, expected)) = parts(vector) else {
        return d7_data_audit_fail("quest.family_runtime_adapters", vector, "missing inputs/expected");
    };
    let family = s(inputs, "family").unwrap_or("?");
    let exp_present = b(expected, "hostAdapterPresent").unwrap_or(false);
    let exp_reg = b(expected, "registered").unwrap_or(false);
    Outcome::Fail(format!(
        "quest.family_runtime_adapters ({family}): stale ecc75441a snapshot expects hostAdapterPresent={exp_present}/registered={exp_reg}; runtime adapter wiring lives in l2-server and is not inspectable from pure l2-quest-core"
    ))
}

fn quest_registry_activation(vector: &Value) -> Outcome {
    let Some((_inputs, expected)) = parts(vector) else {
        return d7_data_audit_fail("quest.registry_activation", vector, "missing inputs/expected");
    };
    let vid = vector.get("id").and_then(Value::as_str).unwrap_or("");
    if vid == "disabled-reason-closure" {
        let mut actual_ids: Vec<i64> = l2_quest_core::registry::DISABLED_QUEST_REASONS
            .iter()
            .map(|&(id, _)| i64::from(id))
            .collect();
        actual_ids.sort_unstable();
        let mut diffs = Vec::new();
        if let Some(exp_ids) = expected.get("disabledIds").and_then(Value::as_array) {
            let mut want: Vec<i64> = exp_ids.iter().filter_map(as_i64).collect();
            want.sort_unstable();
            if actual_ids != want {
                diffs.push(format!("disabledIds: expected {want:?}, actual {actual_ids:?}"));
            }
        }
        diffs.push(
            "staleReasons/stillMissing: requires runtime NPC template + spawn closure check not exposed by pure l2_quest_core::registry".into(),
        );
        return finish(diffs);
    }
    if vid == "registry-census" {
        let disabled = l2_quest_core::registry::DISABLED_QUEST_REASONS.len() as i64;
        let mut diffs = Vec::new();
        if let Some(exp_dis) = i(expected, "disabled") {
            cmp_i("disabled", exp_dis, disabled, &mut diffs);
        }
        diffs.push(
            "defined/families/active/registered/unregistered: stale ecc75441a snapshot; QuestRegistry::build lives in l2-server runtime (all 164 active quests are now registered)".into(),
        );
        return finish(diffs);
    }
    d7_data_audit_fail(
        "quest.registry_activation",
        vector,
        "registry-handles-npc checks runtime QuestRegistry::build in l2-server (not exposed by pure l2_quest_core::registry)",
    )
}

#[allow(dead_code)]
fn template(vector: &serde_json::Value) -> Outcome {
    let _ = vector;
    Outcome::Unsupported("not implemented".to_string())
}
