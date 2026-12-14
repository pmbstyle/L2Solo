//! Thin, worker-safe Node-API bridge exposing `crates/l2-quest-core` to Node.js.
//! Zero global mutable state, `#![forbid(unsafe_code)]`, strict boundary validation.

use std::collections::{BTreeMap, HashMap};

use l2_quest_core::{
    beginner_defs,
    beginner_reward::{self, NewbiePolicy},
    declarative::{
        self, ActorContext, DeclarativeMeta, DeclarativeQuestDef, NameLookup, QuestOutcome,
        QuestStatus, QuestStepSpec,
    },
    forest_watch::{self, ForestContext},
    low_level_defs,
    recipe_contract::{
        self, ContractContext, ContractDef, ContractHunt, ContractPool, NextContractRef,
    },
    registry,
    third_profession::{self, TrialContext, TrialEventOutcome},
};
use napi::bindgen_prelude::*;
use napi::JsFunction;
use napi_derive::napi;

#[napi(object)]
pub struct KvEntryJs {
    pub key: String,
    pub value: String,
}

#[napi(object)]
pub struct ItemCountJs {
    pub id: i32,
    pub amount: f64,
}

#[napi(object)]
pub struct NameEntryJs {
    pub id: i32,
    pub name: String,
}

#[napi(object)]
pub struct BeginnerGrantJs {
    pub item_id: i32,
    pub amount: i32,
    pub received: i32,
    pub voice: String,
}

#[napi(object)]
pub struct QuestActorCtxJs {
    pub status: String,
    pub variables: Vec<KvEntryJs>,
    pub level: i32,
    pub race: i32,
    pub class_id: i32,
    pub newbie_flag: i32,
    pub newbie_shots_received: i32,
    pub newbie_policy: String,
    pub quest_adena_rate: f64,
    pub item_counts: Vec<ItemCountJs>,
    pub unequipped_item_counts: Vec<ItemCountJs>,
}

#[napi(object)]
pub struct QuestStepJs {
    pub takes: Vec<ItemCountJs>,
    pub gives: Vec<ItemCountJs>,
    pub exp: f64,
    pub sp: f64,
    pub status: String,
    pub variables: Vec<KvEntryJs>,
    pub beginner_received: Option<i32>,
}

#[napi(object)]
pub struct QuestOutcomeJs {
    /// `"none"`, `"html"`, `"step"`, or `"abort"`.
    pub kind: String,
    pub html: Option<String>,
    pub sound: Option<String>,
    pub step: Option<QuestStepJs>,
    pub retalk: bool,
}

#[napi(object)]
pub struct ForestMetaJs {
    pub id: i32,
    pub name: String,
    pub npcs: Vec<i32>,
    pub start_npcs: Vec<i32>,
    pub kill_npcs: Vec<i32>,
    pub prev_id: Option<i32>,
    pub next_id: Option<i32>,
    pub item_ids: Vec<i32>,
}

#[napi(object)]
pub struct ForestCtxJs {
    pub status: String,
    pub cond: i32,
    pub kills: Vec<u32>,
    pub variables: Vec<KvEntryJs>,
    pub level: i32,
    pub quest_adena_rate: f64,
    pub unequipped_counts: Vec<ItemCountJs>,
    pub prev_completed: bool,
    pub next_started_or_completed: bool,
}

#[napi(object)]
pub struct ContractHuntJs {
    pub name: String,
    pub targets: Vec<i32>,
    pub count: u32,
}

#[napi(object)]
pub struct ContractPoolJs {
    pub name: Option<String>,
    pub recipes: Vec<i32>,
}

#[napi(object)]
pub struct NextContractRefJs {
    pub id: i32,
    pub name: String,
    pub level: i32,
}

#[napi(object)]
pub struct ContractDefJs {
    pub id: i32,
    pub name: String,
    pub npc: i32,
    pub level: i32,
    pub brief: String,
    pub party_kill_credit: bool,
    pub requires_contract_id: Option<i32>,
    pub hunts: Vec<ContractHuntJs>,
    pub pools: Vec<ContractPoolJs>,
    pub reward_ids: Vec<i32>,
    pub next_contract: Option<NextContractRefJs>,
}

#[napi(object)]
pub struct ContractCtxJs {
    pub status: String,
    pub kills: Vec<u32>,
    pub reward_id: i32,
    pub completed_once: bool,
    pub variables: Vec<KvEntryJs>,
    pub level: i32,
    pub required_contract_completed_once: bool,
}

#[napi(object)]
pub struct TrialStageJs {
    pub area: String,
    pub targets: Vec<i32>,
    pub count: i32,
}

#[napi(object)]
pub struct TrialAssignmentJs {
    pub index: u32,
    pub name: String,
    pub classes: Vec<i32>,
    pub stages: Vec<TrialStageJs>,
}

#[napi(object)]
pub struct TrialRouteJs {
    pub parent_class_id: i32,
    pub class_id: i32,
    pub class_name: String,
    pub assignment_index: u32,
}

#[napi(object)]
pub struct TrialCtxJs {
    pub status: String,
    pub class_id: i32,
    pub level: i32,
    pub cond: i32,
    pub kills: i32,
    pub target_class_id: i32,
    pub variables: Vec<KvEntryJs>,
}

#[napi(object)]
pub struct TrialEventOutcomeJs {
    /// `"none"`, `"html"`, `"step"`, `"abort"`, `"finish"`, or `"refresh"`.
    pub kind: String,
    pub html: Option<String>,
    pub sound: Option<String>,
    pub step: Option<QuestStepJs>,
}

struct MapNameLookup {
    items: HashMap<i32, String>,
    npcs: HashMap<i32, String>,
}

impl MapNameLookup {
    fn new(item_names: Vec<NameEntryJs>, npc_names: Vec<NameEntryJs>) -> Self {
        let mut items = HashMap::with_capacity(item_names.len());
        for entry in item_names {
            items.insert(entry.id, entry.name);
        }
        let mut npcs = HashMap::with_capacity(npc_names.len());
        for entry in npc_names {
            npcs.insert(entry.id, entry.name);
        }
        Self { items, npcs }
    }
}

impl NameLookup for MapNameLookup {
    fn item_name(&self, id: i32) -> String {
        self.items
            .get(&id)
            .cloned()
            .unwrap_or_else(|| format!("item {id}"))
    }

    fn npc_name(&self, id: i32) -> String {
        self.npcs
            .get(&id)
            .cloned()
            .unwrap_or_else(|| format!("NPC {id}"))
    }
}

fn kv_to_map(entries: Vec<KvEntryJs>) -> BTreeMap<String, String> {
    let mut map = BTreeMap::new();
    for e in entries {
        map.insert(e.key, e.value);
    }
    map
}

fn map_to_kv(map: BTreeMap<String, String>) -> Vec<KvEntryJs> {
    map.into_iter()
        .map(|(key, value)| KvEntryJs { key, value })
        .collect()
}

fn counts_to_map(entries: Vec<ItemCountJs>) -> HashMap<i32, i64> {
    let mut map = HashMap::with_capacity(entries.len());
    for e in entries {
        let amt = if e.amount.is_finite() && e.amount > 0.0 {
            e.amount.min(9_007_199_254_740_991.0) as i64
        } else {
            0
        };
        if amt > 0 {
            let entry = map.entry(e.id).or_insert(0i64);
            *entry = entry.saturating_add(amt);
        }
    }
    map
}

fn pairs_to_js(pairs: Vec<(i32, i64)>) -> Vec<ItemCountJs> {
    pairs
        .into_iter()
        .map(|(id, amount)| ItemCountJs {
            id,
            amount: amount as f64,
        })
        .collect()
}

fn step_to_js(step: QuestStepSpec) -> QuestStepJs {
    QuestStepJs {
        takes: pairs_to_js(step.takes),
        gives: pairs_to_js(step.gives),
        exp: step.exp as f64,
        sp: step.sp as f64,
        status: step.status.as_str().to_owned(),
        variables: map_to_kv(step.variables),
        beginner_received: step.beginner_received,
    }
}

fn outcome_to_js(outcome: QuestOutcome) -> QuestOutcomeJs {
    match outcome {
        QuestOutcome::None => QuestOutcomeJs {
            kind: "none".to_owned(),
            html: None,
            sound: None,
            step: None,
            retalk: false,
        },
        QuestOutcome::HtmlOnly { html } => QuestOutcomeJs {
            kind: "html".to_owned(),
            html: Some(html),
            sound: None,
            step: None,
            retalk: false,
        },
        QuestOutcome::ApplyStep {
            step,
            sound,
            html,
            retalk,
        } => QuestOutcomeJs {
            kind: "step".to_owned(),
            html,
            sound: sound.map(str::to_owned),
            step: Some(step_to_js(step)),
            retalk,
        },
        QuestOutcome::Abort { step, html } => QuestOutcomeJs {
            kind: "abort".to_owned(),
            html,
            sound: None,
            step: Some(step_to_js(step)),
            retalk: false,
        },
    }
}

fn ctx_from_js(ctx: QuestActorCtxJs) -> ActorContext {
    let rate = if ctx.quest_adena_rate.is_finite() && ctx.quest_adena_rate >= 0.0 {
        ctx.quest_adena_rate
    } else {
        1.0
    };
    ActorContext {
        status: QuestStatus::parse(&ctx.status),
        variables: kv_to_map(ctx.variables),
        level: ctx.level,
        race: ctx.race,
        class_id: ctx.class_id,
        newbie_flag: ctx.newbie_flag,
        newbie_shots_received: ctx.newbie_shots_received,
        newbie_policy: NewbiePolicy::parse(&ctx.newbie_policy),
        quest_adena_rate: rate,
        item_counts: counts_to_map(ctx.item_counts),
        unequipped_item_counts: counts_to_map(ctx.unequipped_item_counts),
    }
}

fn with_js_rng<T>(
    rng_fn: &JsFunction,
    f: impl FnOnce(&mut dyn FnMut() -> f64) -> T,
) -> Result<T> {
    let mut rng_err: Option<Error> = None;
    let mut draw = || -> f64 {
        if rng_err.is_some() {
            return 0.0;
        }
        match rng_fn
            .call_without_args(None)
            .and_then(|v| v.coerce_to_number())
            .and_then(|n| n.get_double())
        {
            Ok(v) if v.is_finite() => v,
            Ok(_) => {
                rng_err = Some(Error::from_reason("quest rng returned non-finite number"));
                0.0
            }
            Err(e) => {
                rng_err = Some(e);
                0.0
            }
        }
    };
    let out = f(&mut draw);
    if let Some(err) = rng_err {
        return Err(err);
    }
    Ok(out)
}

// =========================================================================
// BeginnerReward + Registry metadata exports
// =========================================================================

#[napi]
pub fn quest_beginner_is_eligible(policy: String, newbie_flag: i32) -> bool {
    beginner_reward::is_eligible(NewbiePolicy::parse(&policy), newbie_flag)
}

#[napi]
pub fn quest_beginner_is_mage(class_id: i32, race: i32, orc_uses_soulshots: bool) -> bool {
    beginner_reward::is_mage(class_id, race, orc_uses_soulshots)
}

#[napi]
pub fn quest_beginner_flag_for_new_char(policy: String, existing_chars: f64) -> i32 {
    let existing = if existing_chars == 0.0 { 0 } else { 1 };
    beginner_reward::flag_for_new_character(NewbiePolicy::parse(&policy), existing)
}

#[napi]
#[allow(clippy::too_many_arguments)]
pub fn quest_beginner_plan(
    policy: String,
    newbie_flag: i32,
    race: i32,
    class_id: i32,
    shots_received: i32,
    threshold: i32,
    soulshots: i32,
    spiritshots: i32,
    orc_uses_soulshots: bool,
) -> Option<BeginnerGrantJs> {
    let spec = beginner_reward::BeginnerRewardSpec {
        threshold,
        soulshots,
        spiritshots,
        orc_uses_soulshots,
        receipt_key: None,
    };
    beginner_reward::plan(
        NewbiePolicy::parse(&policy),
        newbie_flag,
        race,
        class_id,
        shots_received,
        &spec,
    )
    .map(|g| BeginnerGrantJs {
        item_id: g.item_id,
        amount: g.amount,
        received: g.received,
        voice: g.voice.to_owned(),
    })
}

#[napi]
pub fn quest_registry_equipment_tools(active_ids: Vec<i32>) -> Vec<i32> {
    registry::equipment_tools_for_active(&active_ids)
}

#[napi]
pub fn quest_registry_disabled_reason(quest_id: i32) -> Option<String> {
    registry::disabled_reason(quest_id).map(str::to_owned)
}

// =========================================================================
// DeclarativeQuest exports (36 LowLevel + 5 Beginner + dynamic custom JSON)
// =========================================================================

#[napi]
pub fn quest_export_low_level_defs_json() -> String {
    low_level_defs::export_json()
}

#[napi]
pub fn quest_export_beginner_defs_json() -> String {
    beginner_defs::export_json()
}

#[napi]
pub fn quest_validate_declarative_json(def_json: String) -> Result<()> {
    declarative::parse_definition_json(&def_json)
        .map(|_| ())
        .map_err(Error::from_reason)
}

enum DeclarativeDefStorage {
    Static(&'static DeclarativeQuestDef),
    Owned(Box<DeclarativeQuestDef>),
}

impl DeclarativeDefStorage {
    fn as_ref(&self) -> &DeclarativeQuestDef {
        match self {
            Self::Static(d) => d,
            Self::Owned(d) => d.as_ref(),
        }
    }
}

#[napi]
pub struct NativeDeclarativeQuest {
    def: DeclarativeDefStorage,
    meta: DeclarativeMeta,
    ref_items: Vec<i32>,
    ref_npcs: Vec<i32>,
}

#[napi]
impl NativeDeclarativeQuest {
    #[napi(factory)]
    pub fn from_builtin(quest_id: i32) -> Result<Self> {
        let def = low_level_defs::find(quest_id)
            .or_else(|| beginner_defs::find(quest_id))
            .ok_or_else(|| Error::from_reason(format!("unknown builtin declarative quest {quest_id}")))?;
        let meta = declarative::compiled_meta(def);
        let (ref_items, ref_npcs) = declarative::referenced_ids(def);
        Ok(Self {
            def: DeclarativeDefStorage::Static(def),
            meta,
            ref_items,
            ref_npcs,
        })
    }

    #[napi(factory)]
    pub fn from_json(def_json: String) -> Result<Self> {
        let def = declarative::parse_definition_json(&def_json).map_err(Error::from_reason)?;
        let meta = declarative::compiled_meta(&def);
        let (ref_items, ref_npcs) = declarative::referenced_ids(&def);
        Ok(Self {
            def: DeclarativeDefStorage::Owned(Box::new(def)),
            meta,
            ref_items,
            ref_npcs,
        })
    }

    #[napi(getter)]
    pub fn id(&self) -> i32 {
        self.meta.id
    }

    #[napi(getter)]
    pub fn name(&self) -> String {
        self.meta.name.clone()
    }

    #[napi(getter)]
    pub fn npcs(&self) -> Vec<i32> {
        self.meta.npcs.clone()
    }

    #[napi(getter)]
    pub fn start_npcs(&self) -> Vec<i32> {
        self.meta.start_npcs.clone()
    }

    #[napi(getter)]
    pub fn kill_npcs(&self) -> Vec<i32> {
        self.meta.kill_npcs.clone()
    }

    #[napi(getter)]
    pub fn quest_item_ids(&self) -> Vec<i32> {
        self.meta.quest_item_ids.clone()
    }

    #[napi(getter)]
    pub fn ref_item_ids(&self) -> Vec<i32> {
        self.ref_items.clone()
    }

    #[napi(getter)]
    pub fn ref_npc_ids(&self) -> Vec<i32> {
        self.ref_npcs.clone()
    }

    #[napi]
    pub fn definition_json(&self) -> String {
        declarative::definition_to_json(self.def.as_ref()).to_json_string()
    }

    #[napi]
    pub fn event_npc(&self, event: String) -> Option<i32> {
        declarative::event_npc(self.def.as_ref(), &event)
    }

    #[napi]
    pub fn can_talk(&self, ctx: QuestActorCtxJs) -> bool {
        let actor_ctx = ctx_from_js(ctx);
        declarative::can_talk(self.def.as_ref(), &actor_ctx)
    }

    #[napi]
    pub fn on_talk(
        &self,
        ctx: QuestActorCtxJs,
        npc_id: i32,
        item_names: Vec<NameEntryJs>,
        npc_names: Vec<NameEntryJs>,
        rng_fn: JsFunction,
    ) -> Result<QuestOutcomeJs> {
        let actor_ctx = ctx_from_js(ctx);
        let names = MapNameLookup::new(item_names, npc_names);
        let outcome = with_js_rng(&rng_fn, |mut rng| {
            declarative::on_talk(self.def.as_ref(), &actor_ctx, npc_id, &names, &mut rng)
        })?;
        Ok(outcome_to_js(outcome))
    }

    #[napi]
    pub fn on_event(
        &self,
        ctx: QuestActorCtxJs,
        event: String,
        item_names: Vec<NameEntryJs>,
        npc_names: Vec<NameEntryJs>,
        rng_fn: JsFunction,
    ) -> Result<QuestOutcomeJs> {
        let actor_ctx = ctx_from_js(ctx);
        let names = MapNameLookup::new(item_names, npc_names);
        let outcome = with_js_rng(&rng_fn, |mut rng| {
            declarative::on_event(self.def.as_ref(), &actor_ctx, &event, &names, &mut rng)
        })?;
        Ok(outcome_to_js(outcome))
    }

    #[napi]
    pub fn on_kill(
        &self,
        ctx: QuestActorCtxJs,
        npc_id: i32,
        rng_fn: JsFunction,
    ) -> Result<QuestOutcomeJs> {
        let actor_ctx = ctx_from_js(ctx);
        let outcome = with_js_rng(&rng_fn, |mut rng| {
            declarative::on_kill(self.def.as_ref(), &actor_ctx, npc_id, &mut rng)
        })?;
        Ok(outcome_to_js(outcome))
    }

    #[napi]
    pub fn on_abort(&self, ctx: QuestActorCtxJs) -> QuestStepJs {
        let actor_ctx = ctx_from_js(ctx);
        step_to_js(declarative::on_abort(self.def.as_ref(), &actor_ctx))
    }
}

// =========================================================================
// ForestWatch exports (Q1002..Q1006)
// =========================================================================

fn forest_ctx_from_js(ctx: ForestCtxJs) -> ForestContext {
    let rate = if ctx.quest_adena_rate.is_finite() && ctx.quest_adena_rate >= 0.0 {
        ctx.quest_adena_rate
    } else {
        1.0
    };
    ForestContext {
        status: QuestStatus::parse(&ctx.status),
        cond: ctx.cond,
        kills: ctx.kills,
        variables: kv_to_map(ctx.variables),
        level: ctx.level,
        quest_adena_rate: rate,
        unequipped_counts: counts_to_map(ctx.unequipped_counts),
        prev_completed: ctx.prev_completed,
        next_started_or_completed: ctx.next_started_or_completed,
    }
}

#[napi]
pub fn quest_forest_meta(quest_id: i32) -> Result<ForestMetaJs> {
    let m = forest_watch::meta(quest_id)
        .ok_or_else(|| Error::from_reason(format!("unknown forest watch quest {quest_id}")))?;
    Ok(ForestMetaJs {
        id: m.id,
        name: m.name.to_owned(),
        npcs: m.npcs,
        start_npcs: m.start_npcs,
        kill_npcs: m.kill_npcs,
        prev_id: m.prev_id,
        next_id: m.next_id,
        item_ids: m.item_ids,
    })
}

#[napi]
pub fn quest_forest_event_npcs(quest_id: i32, event: String) -> Vec<i32> {
    forest_watch::event_npcs(quest_id, &event)
}

#[napi]
pub fn quest_forest_can_talk(quest_id: i32, ctx: ForestCtxJs, npc_id: i32) -> bool {
    let fctx = forest_ctx_from_js(ctx);
    forest_watch::can_talk(quest_id, &fctx, npc_id)
}

#[napi]
pub fn quest_forest_on_talk(
    quest_id: i32,
    ctx: ForestCtxJs,
    npc_id: i32,
    item_names: Vec<NameEntryJs>,
    npc_names: Vec<NameEntryJs>,
) -> Option<String> {
    let fctx = forest_ctx_from_js(ctx);
    let names = MapNameLookup::new(item_names, npc_names);
    forest_watch::on_talk(quest_id, &fctx, npc_id, &names)
}

#[napi]
pub fn quest_forest_on_event(
    quest_id: i32,
    ctx: ForestCtxJs,
    npc_id: i32,
    event: String,
    item_names: Vec<NameEntryJs>,
    npc_names: Vec<NameEntryJs>,
) -> QuestOutcomeJs {
    let fctx = forest_ctx_from_js(ctx);
    let names = MapNameLookup::new(item_names, npc_names);
    outcome_to_js(forest_watch::on_event(quest_id, &fctx, npc_id, &event, &names))
}

#[napi]
pub fn quest_forest_on_kill(
    quest_id: i32,
    ctx: ForestCtxJs,
    target_npc_id: i32,
) -> QuestOutcomeJs {
    let fctx = forest_ctx_from_js(ctx);
    outcome_to_js(forest_watch::on_kill(quest_id, &fctx, target_npc_id))
}

// =========================================================================
// RecipeFieldContract exports (Q1007..Q1013)
// =========================================================================

fn contract_ctx_from_js(ctx: ContractCtxJs) -> ContractContext {
    ContractContext {
        status: QuestStatus::parse(&ctx.status),
        kills: ctx.kills,
        reward_id: ctx.reward_id,
        completed_once: ctx.completed_once,
        variables: kv_to_map(ctx.variables),
        level: ctx.level,
        required_contract_completed_once: ctx.required_contract_completed_once,
    }
}

#[napi]
pub fn quest_recipe_capacity_message(code: String) -> Option<String> {
    recipe_contract::capacity_message(&code).map(str::to_owned)
}

#[napi]
pub struct NativeRecipeContract {
    def: ContractDef,
}

#[napi]
impl NativeRecipeContract {
    #[napi(constructor)]
    pub fn new(raw: ContractDefJs) -> Self {
        Self {
            def: ContractDef {
                id: raw.id,
                name: raw.name,
                npc: raw.npc,
                level: raw.level,
                brief: raw.brief,
                party_kill_credit: raw.party_kill_credit,
                requires_contract_id: raw.requires_contract_id,
                hunts: raw
                    .hunts
                    .into_iter()
                    .map(|h| ContractHunt {
                        name: h.name,
                        targets: h.targets,
                        count: h.count,
                    })
                    .collect(),
                pools: raw
                    .pools
                    .into_iter()
                    .map(|p| ContractPool {
                        name: p.name,
                        recipes: p.recipes,
                    })
                    .collect(),
                reward_ids: raw.reward_ids,
                next_contract: raw.next_contract.map(|n| NextContractRef {
                    id: n.id,
                    name: n.name,
                    level: n.level,
                }),
            },
        }
    }

    #[napi]
    pub fn can_talk(&self, ctx: ContractCtxJs) -> bool {
        recipe_contract::can_talk(&self.def, &contract_ctx_from_js(ctx))
    }

    #[napi]
    pub fn event_npc(&self, event: String) -> Option<i32> {
        recipe_contract::event_npc(&self.def, &event)
    }

    #[napi]
    pub fn pending_page(
        &self,
        recipe_id: i32,
        message: String,
        item_names: Vec<NameEntryJs>,
    ) -> String {
        let names = MapNameLookup::new(item_names, Vec::new());
        recipe_contract::pending_page(&self.def, recipe_id, &message, &names)
    }

    #[napi]
    pub fn post_claim_page(
        &self,
        recipe_id: i32,
        actor_level: i32,
        item_names: Vec<NameEntryJs>,
    ) -> String {
        let names = MapNameLookup::new(item_names, Vec::new());
        recipe_contract::post_claim_page(&self.def, recipe_id, actor_level, &names)
    }

    #[napi]
    pub fn on_talk(
        &self,
        ctx: ContractCtxJs,
        item_names: Vec<NameEntryJs>,
        npc_names: Vec<NameEntryJs>,
    ) -> String {
        let names = MapNameLookup::new(item_names, npc_names);
        recipe_contract::on_talk(&self.def, &contract_ctx_from_js(ctx), &names)
    }

    #[napi]
    pub fn on_abort(&self, ctx: ContractCtxJs) -> QuestStepJs {
        step_to_js(recipe_contract::on_abort(&contract_ctx_from_js(ctx)))
    }

    #[napi]
    pub fn on_event(
        &self,
        ctx: ContractCtxJs,
        event: String,
        item_names: Vec<NameEntryJs>,
        npc_names: Vec<NameEntryJs>,
        rng_fn: JsFunction,
    ) -> Result<QuestOutcomeJs> {
        let cctx = contract_ctx_from_js(ctx);
        let names = MapNameLookup::new(item_names, npc_names);
        let outcome = with_js_rng(&rng_fn, |mut rng| {
            recipe_contract::on_event(&self.def, &cctx, &event, &names, &mut rng)
        })?;
        Ok(outcome_to_js(outcome))
    }

    #[napi]
    pub fn on_kill(&self, ctx: ContractCtxJs, target_npc_id: i32) -> QuestOutcomeJs {
        outcome_to_js(recipe_contract::on_kill(
            &self.def,
            &contract_ctx_from_js(ctx),
            target_npc_id,
        ))
    }
}

// =========================================================================
// ThirdProfessionTrial exports (Q1001)
// =========================================================================

fn trial_ctx_from_js(ctx: TrialCtxJs) -> TrialContext {
    TrialContext {
        status: QuestStatus::parse(&ctx.status),
        class_id: ctx.class_id,
        level: ctx.level,
        cond: ctx.cond,
        kills: ctx.kills,
        target_class_id: ctx.target_class_id,
        variables: kv_to_map(ctx.variables),
    }
}

#[napi]
pub fn quest_third_prof_assignments() -> Vec<TrialAssignmentJs> {
    third_profession::ASSIGNMENTS
        .iter()
        .map(|a| TrialAssignmentJs {
            index: a.index as u32,
            name: a.name.to_owned(),
            classes: a.classes.to_vec(),
            stages: a
                .stages
                .iter()
                .map(|s| TrialStageJs {
                    area: s.area.to_owned(),
                    targets: s.targets.to_vec(),
                    count: s.count,
                })
                .collect(),
        })
        .collect()
}

#[napi]
pub fn quest_third_prof_for_class(parent_class_id: i32) -> Option<TrialRouteJs> {
    third_profession::for_parent_class(parent_class_id).map(|r| TrialRouteJs {
        parent_class_id: r.parent_class_id,
        class_id: r.class_id,
        class_name: r.class_name.to_owned(),
        assignment_index: r.assignment_index as u32,
    })
}

#[napi]
pub fn quest_third_prof_kill_npcs() -> Vec<i32> {
    third_profession::kill_npcs()
}

#[napi]
pub fn quest_third_prof_ready_to_finish(
    parent_class_id: i32,
    target_class_id: i32,
    cond: i32,
    kills: i32,
) -> bool {
    third_profession::ready_to_finish(parent_class_id, target_class_id, cond, kills)
}

#[napi]
pub fn quest_third_prof_ready_to_finish_for_target(
    route_class_id: i32,
    var_target_class_id: i32,
    cond: i32,
    kills: i32,
) -> bool {
    third_profession::ready_to_finish_for_target(
        route_class_id,
        var_target_class_id,
        cond,
        kills,
    )
}

#[napi]
pub fn quest_third_prof_is_valid_event(event: String) -> bool {
    third_profession::is_valid_event(&event)
}

#[napi]
pub fn quest_third_prof_can_talk(ctx: TrialCtxJs) -> bool {
    third_profession::can_talk(&trial_ctx_from_js(ctx))
}

#[napi]
pub fn quest_third_prof_on_talk(ctx: TrialCtxJs, npc_names: Vec<NameEntryJs>) -> String {
    let names = MapNameLookup::new(Vec::new(), npc_names);
    third_profession::on_talk(&trial_ctx_from_js(ctx), &names)
}

#[napi]
pub fn quest_third_prof_on_event(
    ctx: TrialCtxJs,
    event: String,
    npc_names: Vec<NameEntryJs>,
) -> TrialEventOutcomeJs {
    let names = MapNameLookup::new(Vec::new(), npc_names);
    match third_profession::on_event(&trial_ctx_from_js(ctx), &event, &names) {
        TrialEventOutcome::None => TrialEventOutcomeJs {
            kind: "none".to_owned(),
            html: None,
            sound: None,
            step: None,
        },
        TrialEventOutcome::HtmlOnly(html) => TrialEventOutcomeJs {
            kind: "html".to_owned(),
            html: Some(html),
            sound: None,
            step: None,
        },
        TrialEventOutcome::ApplyStep { step, sound, html } => TrialEventOutcomeJs {
            kind: "step".to_owned(),
            html: Some(html),
            sound: sound.map(str::to_owned),
            step: Some(step_to_js(step)),
        },
        TrialEventOutcome::Abort { step, html } => TrialEventOutcomeJs {
            kind: "abort".to_owned(),
            html: Some(html),
            sound: None,
            step: Some(step_to_js(step)),
        },
        TrialEventOutcome::TriggerFinish => TrialEventOutcomeJs {
            kind: "finish".to_owned(),
            html: None,
            sound: None,
            step: None,
        },
        TrialEventOutcome::TriggerRefresh => TrialEventOutcomeJs {
            kind: "refresh".to_owned(),
            html: None,
            sound: None,
            step: None,
        },
    }
}

#[napi]
pub fn quest_third_prof_on_kill(ctx: TrialCtxJs, target_npc_id: i32) -> QuestOutcomeJs {
    outcome_to_js(third_profession::on_kill(&trial_ctx_from_js(ctx), target_npc_id))
}

// =========================================================================
// Scripted Quests (starter + profession trials)
// =========================================================================

use l2_quest_core::scripted::{
    self, QuestAction as CoreQuestAction, ScriptedContext as CoreScriptedCtx,
    ScriptedOutcome as CoreScriptedOutcome, TakeFail as CoreTakeFail,
};

#[napi(object)]
pub struct IntVarEntryJs {
    pub key: String,
    pub value: i32,
}

#[napi(object)]
pub struct ScriptedMetaJs {
    pub id: i32,
    pub name: String,
    pub npcs: Vec<i32>,
    pub start_npcs: Vec<i32>,
    pub kill_npcs: Vec<i32>,
    pub quest_items: Vec<i32>,
    pub quest_spawns: Vec<i32>,
    pub relevant_items: Vec<i32>,
    pub var_keys: Vec<String>,
    pub has_can_talk: bool,
    pub has_on_kill: bool,
    pub has_on_abort: bool,
    pub needs_formal_cond: bool,
    pub needs_equipped_weapon: bool,
}

#[napi(object)]
pub struct ScriptedCtxJs {
    pub status: String,
    pub level: i32,
    pub race: i32,
    pub class_id: i32,
    pub equipped_weapon_id: i32,
    pub formal_cond: i32,
    pub npc_is_spoil: bool,
    pub variables: Vec<IntVarEntryJs>,
    pub item_counts: Vec<ItemCountJs>,
}

#[napi(object)]
pub struct ScriptedActionJs {
    pub kind: String,
    pub status: Option<String>,
    pub key: Option<String>,
    pub int_value: Option<i32>,
    pub item_id: Option<i32>,
    pub amount: Option<f64>,
    pub explicit_amount: Option<bool>,
    pub on_fail: Option<String>,
    pub fail_html: Option<String>,
    pub exp: Option<f64>,
    pub sp: Option<f64>,
    pub sound: Option<String>,
    pub repeatable: Option<bool>,
    pub npc_id: Option<i32>,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub z: Option<i32>,
    pub quest_items: Option<Vec<i32>>,
    pub target_class_id: Option<i32>,
    pub fail_level_html: Option<String>,
    pub fail_other_html: Option<String>,
}

#[napi(object)]
pub struct ScriptedOutcomeJs {
    pub actions: Vec<ScriptedActionJs>,
    pub html: Option<String>,
}

fn empty_scripted_action(kind: &str) -> ScriptedActionJs {
    ScriptedActionJs {
        kind: kind.to_owned(),
        status: None,
        key: None,
        int_value: None,
        item_id: None,
        amount: None,
        explicit_amount: None,
        on_fail: None,
        fail_html: None,
        exp: None,
        sp: None,
        sound: None,
        repeatable: None,
        npc_id: None,
        x: None,
        y: None,
        z: None,
        quest_items: None,
        target_class_id: None,
        fail_level_html: None,
        fail_other_html: None,
    }
}

fn scripted_ctx_from_js(ctx: ScriptedCtxJs) -> CoreScriptedCtx {
    let mut variables = BTreeMap::new();
    for entry in ctx.variables {
        variables.insert(entry.key, entry.value);
    }
    CoreScriptedCtx {
        status: QuestStatus::parse(&ctx.status),
        level: ctx.level,
        race: ctx.race,
        class_id: ctx.class_id,
        equipped_weapon_id: ctx.equipped_weapon_id,
        formal_cond: ctx.formal_cond,
        npc_is_spoil: ctx.npc_is_spoil,
        variables,
        item_counts: counts_to_map(ctx.item_counts),
    }
}

fn scripted_outcome_to_js(outcome: CoreScriptedOutcome) -> ScriptedOutcomeJs {
    let actions = outcome
        .actions
        .into_iter()
        .map(|a| match a {
            CoreQuestAction::SetState(st) => {
                let mut js = empty_scripted_action("setState");
                js.status = Some(st.as_str().to_owned());
                js
            }
            CoreQuestAction::SetVar { key, value } => {
                let mut js = empty_scripted_action("setVar");
                js.key = Some(key.to_owned());
                js.int_value = Some(value);
                js
            }
            CoreQuestAction::TakeItem {
                item_id,
                amount,
                explicit_amount,
                on_fail,
            } => {
                let mut js = empty_scripted_action("takeItem");
                js.item_id = Some(item_id);
                js.amount = Some(amount as f64);
                js.explicit_amount = Some(explicit_amount);
                match on_fail {
                    CoreTakeFail::Ignore => js.on_fail = Some("ignore".to_owned()),
                    CoreTakeFail::AbortNone => js.on_fail = Some("abort_none".to_owned()),
                    CoreTakeFail::AbortHtml(h) => {
                        js.on_fail = Some("abort_html".to_owned());
                        js.fail_html = Some(h);
                    }
                }
                js
            }
            CoreQuestAction::GiveItem { item_id, amount } => {
                let mut js = empty_scripted_action("giveItem");
                js.item_id = Some(item_id);
                js.amount = Some(amount as f64);
                js
            }
            CoreQuestAction::RewardAdena(amount) => {
                let mut js = empty_scripted_action("rewardAdena");
                js.amount = Some(amount as f64);
                js
            }
            CoreQuestAction::RewardExpSp { exp, sp } => {
                let mut js = empty_scripted_action("rewardExpSp");
                js.exp = Some(exp as f64);
                js.sp = Some(sp as f64);
                js
            }
            CoreQuestAction::PlaySound(sound) => {
                let mut js = empty_scripted_action("playSound");
                js.sound = Some(sound.to_owned());
                js
            }
            CoreQuestAction::Exit { repeatable } => {
                let mut js = empty_scripted_action("exit");
                js.repeatable = Some(repeatable);
                js
            }
            CoreQuestAction::AddSpawn(npc_id) => {
                let mut js = empty_scripted_action("addSpawn");
                js.npc_id = Some(npc_id);
                js
            }
            CoreQuestAction::AddRadar { x, y, z } => {
                let mut js = empty_scripted_action("addRadar");
                js.x = Some(x);
                js.y = Some(y);
                js.z = Some(z);
                js
            }
            CoreQuestAction::RemoveRadar { x, y, z } => {
                let mut js = empty_scripted_action("removeRadar");
                js.x = Some(x);
                js.y = Some(y);
                js.z = Some(z);
                js
            }
            CoreQuestAction::Abandon { quest_items } => {
                let mut js = empty_scripted_action("abandon");
                js.quest_items = Some(quest_items);
                js
            }
            CoreQuestAction::AwardFirstProfession {
                target_class_id,
                fail_level_html,
                fail_other_html,
            } => {
                let mut js = empty_scripted_action("awardFirstProfession");
                js.target_class_id = Some(target_class_id);
                js.fail_level_html = fail_level_html;
                js.fail_other_html = Some(fail_other_html);
                js
            }
        })
        .collect();
    ScriptedOutcomeJs {
        actions,
        html: outcome.html,
    }
}

#[napi]
pub fn quest_scripted_ids() -> Vec<i32> {
    scripted::all_ids()
}

#[napi]
pub fn quest_scripted_meta(id: i32) -> napi::Result<ScriptedMetaJs> {
    let Some(m) = scripted::meta(id) else {
        return Err(napi::Error::from_reason(format!(
            "unknown scripted quest id {id}"
        )));
    };
    Ok(ScriptedMetaJs {
        id: m.id,
        name: m.name.to_owned(),
        npcs: m.npcs.to_vec(),
        start_npcs: m.start_npcs.to_vec(),
        kill_npcs: m.kill_npcs.to_vec(),
        quest_items: m.quest_items.to_vec(),
        quest_spawns: m.quest_spawns.to_vec(),
        relevant_items: m.relevant_items.to_vec(),
        var_keys: m.var_keys.iter().map(|&k| k.to_owned()).collect(),
        has_can_talk: m.has_can_talk,
        has_on_kill: m.has_on_kill,
        has_on_abort: m.has_on_abort,
        needs_formal_cond: m.needs_formal_cond,
        needs_equipped_weapon: m.needs_equipped_weapon,
    })
}

#[napi]
pub fn quest_scripted_event_npc(id: i32, event: String) -> Option<i32> {
    scripted::event_npc(id, &event)
}

#[napi]
pub fn quest_scripted_can_talk(id: i32, ctx: ScriptedCtxJs) -> bool {
    scripted::can_talk(id, &scripted_ctx_from_js(ctx))
}

#[napi]
pub fn quest_scripted_on_event(
    id: i32,
    ctx: ScriptedCtxJs,
    event: String,
    rng_fn: napi::JsFunction,
) -> napi::Result<ScriptedOutcomeJs> {
    let core_ctx = scripted_ctx_from_js(ctx);
    with_js_rng(&rng_fn, |mut rng| {
        scripted_outcome_to_js(scripted::on_event(id, &core_ctx, &event, &mut rng))
    })
}

#[napi]
pub fn quest_scripted_on_talk(
    id: i32,
    ctx: ScriptedCtxJs,
    npc_id: i32,
    rng_fn: napi::JsFunction,
) -> napi::Result<ScriptedOutcomeJs> {
    let core_ctx = scripted_ctx_from_js(ctx);
    with_js_rng(&rng_fn, |mut rng| {
        scripted_outcome_to_js(scripted::on_talk(id, &core_ctx, npc_id, &mut rng))
    })
}

#[napi]
pub fn quest_scripted_on_kill(
    id: i32,
    ctx: ScriptedCtxJs,
    npc_id: i32,
    rng_fn: napi::JsFunction,
) -> napi::Result<ScriptedOutcomeJs> {
    let core_ctx = scripted_ctx_from_js(ctx);
    with_js_rng(&rng_fn, |mut rng| {
        scripted_outcome_to_js(scripted::on_kill(id, &core_ctx, npc_id, &mut rng))
    })
}

#[napi]
pub fn quest_scripted_on_abort(id: i32, ctx: ScriptedCtxJs) -> ScriptedOutcomeJs {
    scripted_outcome_to_js(scripted::on_abort(id, &scripted_ctx_from_js(ctx)))
}

// =========================================================================
// Mid / High & Wolf Pet Quests (`Q267..Q635`, `Q350`, `Q419`)
// =========================================================================

use l2_quest_core::mid_quest::{
    self, MidEventNpcs as CoreMidEventNpcs, MidQuestAction as CoreMidAction,
    MidQuestContext as CoreMidCtx, MidQuestOutcome as CoreMidOutcome, MidStepSpec as CoreMidStep,
};

#[napi(object)]
pub struct MidQuestMetaJs {
    pub id: i32,
    pub name: String,
    pub npcs: Vec<i32>,
    pub start_npcs: Vec<i32>,
    pub kill_npcs: Vec<i32>,
    pub quest_items: Vec<i32>,
    pub quest_spawns: Vec<i32>,
    pub has_on_kill: bool,
    pub has_on_abort: bool,
    pub needs_adena_rate: bool,
    pub needs_nearby_talk_npc: bool,
    pub needs_active_npc_talk: bool,
    pub needs_owned_spawns: bool,
    pub needs_pk_and_sin_eater: bool,
    pub needs_active_quest_count: bool,
}

#[napi(object)]
pub struct MidEventNpcsJs {
    pub kind: String,
    pub single: Option<i32>,
    pub many: Option<Vec<i32>>,
}

#[napi(object)]
pub struct MidQuestCtxJs {
    pub status: String,
    pub variables: Vec<KvEntryJs>,
    pub level: i32,
    pub race: i32,
    pub class_id: i32,
    pub pk_count: i32,
    pub sin_eater_level: i32,
    pub sin_eater_summoned: bool,
    pub active_quest_count: i32,
    pub active_npc_talk_id: i32,
    pub kill_npc_level: i32,
    pub quest_adena_rate: f64,
    pub owned_spawns: Vec<i32>,
    pub item_counts: Vec<ItemCountJs>,
}

#[napi(object)]
pub struct MidStepJs {
    pub takes: Vec<ItemCountJs>,
    pub gives: Vec<ItemCountJs>,
    pub exp: f64,
    pub sp: f64,
    pub status: String,
    pub variables: Vec<KvEntryJs>,
    pub preserve_live_vars: bool,
    pub pk_expected: Option<i32>,
    pub pk_next: Option<i32>,
}

#[napi(object)]
pub struct MidActionJs {
    pub kind: String,
    pub step: Option<MidStepJs>,
    pub quest_items: Option<Vec<i32>>,
    pub status: Option<String>,
    pub key: Option<String>,
    pub str_value: Option<String>,
    pub int_value: Option<i32>,
    pub item_id: Option<i32>,
    pub amount: Option<f64>,
    pub limit: Option<f64>,
    pub abort_on_fail: Option<bool>,
    pub sound: Option<String>,
    pub npc_id: Option<i32>,
    pub despawn_delay: Option<i32>,
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub z: Option<i32>,
}

#[napi(object)]
pub struct MidOutcomeJs {
    pub actions: Vec<MidActionJs>,
    pub html: Option<String>,
}

fn empty_mid_action(kind: &str) -> MidActionJs {
    MidActionJs {
        kind: kind.to_owned(),
        step: None,
        quest_items: None,
        status: None,
        key: None,
        str_value: None,
        int_value: None,
        item_id: None,
        amount: None,
        limit: None,
        abort_on_fail: None,
        sound: None,
        npc_id: None,
        despawn_delay: None,
        x: None,
        y: None,
        z: None,
    }
}

fn mid_ctx_from_js(ctx: MidQuestCtxJs) -> CoreMidCtx {
    CoreMidCtx {
        status: QuestStatus::parse(&ctx.status),
        variables: kv_to_map(ctx.variables),
        level: ctx.level,
        race: ctx.race,
        class_id: ctx.class_id,
        pk_count: ctx.pk_count,
        sin_eater_level: ctx.sin_eater_level,
        sin_eater_summoned: ctx.sin_eater_summoned,
        active_quest_count: ctx.active_quest_count,
        active_npc_talk_id: ctx.active_npc_talk_id,
        kill_npc_level: ctx.kill_npc_level,
        quest_adena_rate: if ctx.quest_adena_rate.is_finite() && ctx.quest_adena_rate >= 0.0 {
            ctx.quest_adena_rate
        } else {
            1.0
        },
        owned_spawns: ctx.owned_spawns,
        item_counts: counts_to_map(ctx.item_counts),
    }
}

fn mid_step_to_js(step: CoreMidStep) -> MidStepJs {
    MidStepJs {
        takes: pairs_to_js(step.takes),
        gives: pairs_to_js(step.gives),
        exp: step.exp as f64,
        sp: step.sp as f64,
        status: step.status.as_str().to_owned(),
        variables: map_to_kv(step.variables),
        preserve_live_vars: step.preserve_live_vars,
        pk_expected: step.pk.map(|(e, _)| e),
        pk_next: step.pk.map(|(_, n)| n),
    }
}

fn mid_outcome_to_js(outcome: CoreMidOutcome) -> MidOutcomeJs {
    let actions = outcome
        .actions
        .into_iter()
        .map(|a| match a {
            CoreMidAction::ApplyStep(step) => {
                let mut js = empty_mid_action("applyStep");
                js.step = Some(mid_step_to_js(step));
                js
            }
            CoreMidAction::Abandon { quest_items } => {
                let mut js = empty_mid_action("abandon");
                js.quest_items = Some(quest_items);
                js
            }
            CoreMidAction::SetState(st) => {
                let mut js = empty_mid_action("setState");
                js.status = Some(st.as_str().to_owned());
                js
            }
            CoreMidAction::SetVar { key, value, as_int } => {
                let mut js = empty_mid_action("setVar");
                js.key = Some(key);
                js.str_value = Some(value);
                js.int_value = as_int;
                js
            }
            CoreMidAction::GiveItem { item_id, amount } => {
                let mut js = empty_mid_action("giveItem");
                js.item_id = Some(item_id);
                js.amount = Some(amount as f64);
                js
            }
            CoreMidAction::GiveQuestDrop {
                item_id,
                base_amount,
                limit,
            } => {
                let mut js = empty_mid_action("giveQuestDrop");
                js.item_id = Some(item_id);
                js.amount = Some(base_amount as f64);
                js.limit = Some(limit as f64);
                js
            }
            CoreMidAction::TakeItem {
                item_id,
                amount,
                abort_on_fail,
            } => {
                let mut js = empty_mid_action("takeItem");
                js.item_id = Some(item_id);
                js.amount = Some(amount as f64);
                js.abort_on_fail = Some(abort_on_fail);
                js
            }
            CoreMidAction::CompleteWolfQuest => empty_mid_action("completeWolfQuest"),
            CoreMidAction::PlaySound(sound) => {
                let mut js = empty_mid_action("playSound");
                js.sound = Some(sound.to_owned());
                js
            }
            CoreMidAction::SpawnAtNpc {
                npc_id,
                despawn_delay,
            } => {
                let mut js = empty_mid_action("spawnAtNpc");
                js.npc_id = Some(npc_id);
                js.despawn_delay = Some(despawn_delay);
                js
            }
            CoreMidAction::SpawnAtActor {
                npc_id,
                despawn_delay,
            } => {
                let mut js = empty_mid_action("spawnAtActor");
                js.npc_id = Some(npc_id);
                js.despawn_delay = Some(despawn_delay);
                js
            }
            CoreMidAction::DespawnOwned(npc_id) => {
                let mut js = empty_mid_action("despawnOwned");
                js.npc_id = Some(npc_id);
                js
            }
            CoreMidAction::Teleport { x, y, z } => {
                let mut js = empty_mid_action("teleport");
                js.x = Some(x);
                js.y = Some(y);
                js.z = Some(z);
                js
            }
        })
        .collect();
    MidOutcomeJs {
        actions,
        html: outcome.html,
    }
}

#[napi]
pub fn quest_mid_init_wolf_quiz(raw_json: String) -> napi::Result<u32> {
    mid_quest::init_wolf_quiz_json(&raw_json)
        .map(|n| n as u32)
        .map_err(napi::Error::from_reason)
}

#[napi]
pub fn quest_mid_ids() -> Vec<i32> {
    mid_quest::all_ids()
}

#[napi]
pub fn quest_mid_meta(id: i32) -> napi::Result<MidQuestMetaJs> {
    let Some(m) = mid_quest::meta(id) else {
        return Err(napi::Error::from_reason(format!(
            "unknown mid quest id {id}"
        )));
    };
    Ok(MidQuestMetaJs {
        id: m.id,
        name: m.name.to_owned(),
        npcs: m.npcs.to_vec(),
        start_npcs: m.start_npcs.to_vec(),
        kill_npcs: m.kill_npcs.to_vec(),
        quest_items: m.quest_items.to_vec(),
        quest_spawns: m.quest_spawns.to_vec(),
        has_on_kill: m.has_on_kill,
        has_on_abort: m.has_on_abort,
        needs_adena_rate: m.needs_adena_rate,
        needs_nearby_talk_npc: m.needs_nearby_talk_npc,
        needs_active_npc_talk: m.needs_active_npc_talk,
        needs_owned_spawns: m.needs_owned_spawns,
        needs_pk_and_sin_eater: m.needs_pk_and_sin_eater,
        needs_active_quest_count: m.needs_active_quest_count,
    })
}

#[napi]
pub fn quest_mid_event_npcs(id: i32, event: String) -> MidEventNpcsJs {
    match mid_quest::event_npcs(id, &event) {
        CoreMidEventNpcs::None => MidEventNpcsJs {
            kind: "none".to_owned(),
            single: None,
            many: None,
        },
        CoreMidEventNpcs::One(npc) => MidEventNpcsJs {
            kind: "one".to_owned(),
            single: Some(npc),
            many: None,
        },
        CoreMidEventNpcs::Many(list) => MidEventNpcsJs {
            kind: "many".to_owned(),
            single: None,
            many: Some(list.to_vec()),
        },
    }
}

#[napi]
pub fn quest_mid_can_talk(id: i32, ctx: MidQuestCtxJs) -> bool {
    mid_quest::can_talk(id, &mid_ctx_from_js(ctx))
}

#[napi]
pub fn quest_mid_on_event(
    id: i32,
    ctx: MidQuestCtxJs,
    event: String,
    rng_fn: napi::JsFunction,
) -> napi::Result<MidOutcomeJs> {
    let core_ctx = mid_ctx_from_js(ctx);
    with_js_rng(&rng_fn, |mut rng| {
        mid_outcome_to_js(mid_quest::on_event(id, &core_ctx, &event, &mut rng))
    })
}

#[napi]
pub fn quest_mid_on_talk(
    id: i32,
    ctx: MidQuestCtxJs,
    npc_id: i32,
    rng_fn: napi::JsFunction,
) -> napi::Result<MidOutcomeJs> {
    let core_ctx = mid_ctx_from_js(ctx);
    with_js_rng(&rng_fn, |mut rng| {
        mid_outcome_to_js(mid_quest::on_talk(id, &core_ctx, npc_id, &mut rng))
    })
}

#[napi]
pub fn quest_mid_on_kill(
    id: i32,
    ctx: MidQuestCtxJs,
    npc_id: i32,
    rng_fn: napi::JsFunction,
) -> napi::Result<MidOutcomeJs> {
    let core_ctx = mid_ctx_from_js(ctx);
    with_js_rng(&rng_fn, |mut rng| {
        mid_outcome_to_js(mid_quest::on_kill(id, &core_ctx, npc_id, &mut rng))
    })
}

#[napi]
pub fn quest_mid_on_abort(id: i32, ctx: MidQuestCtxJs) -> MidOutcomeJs {
    mid_outcome_to_js(mid_quest::on_abort(id, &mid_ctx_from_js(ctx)))
}

// =========================================================================
// Second-Profession Trials & Little Wing Pet Quests (M2D-3B: Q211..Q233, Q420, Q421)
// =========================================================================

use l2_quest_core::second_prof::{
    self, HStepSpec as CoreHStep, PetStepSpec as CorePetStep, SecondProfAction as CoreSpAction,
    SecondProfContext as CoreSpCtx, SecondProfOutcome as CoreSpOutcome,
};

#[napi(object)]
pub struct SecondProfMetaJs {
    pub id: i32,
    pub name: String,
    pub npcs: Vec<i32>,
    pub start_npcs: Vec<i32>,
    pub kill_npcs: Vec<i32>,
    pub quest_items: Vec<i32>,
    pub quest_spawns: Vec<i32>,
    pub personal_npcs: Vec<i32>,
    pub exclusive_spawns: Vec<i32>,
    pub equipped_quest_items: Vec<i32>,
    pub quest_recipes: Vec<i32>,
    pub attack_npcs: Vec<i32>,
    pub skill_npcs: Vec<i32>,
    pub radar_points: Vec<Vec<i32>>,
    pub extra_name_item_ids: Vec<i32>,
    pub extra_name_npc_ids: Vec<i32>,
    pub has_client_condition: bool,
    pub has_on_kill: bool,
    pub has_on_attack: bool,
    pub has_on_summon_death: bool,
    pub has_on_skill_see: bool,
    pub is_pet_quest: bool,
    pub needs_names: bool,
    pub needs_adena_rate: bool,
    pub needs_active_summon: bool,
    pub needs_equipped_weapon: bool,
    pub needs_hatchling: bool,
    pub living_spawn_check_npc: i32,
}

#[napi(object)]
pub struct SecondProfCtxJs {
    pub status: String,
    pub variables: Vec<KvEntryJs>,
    pub level: i32,
    pub race: i32,
    pub class_id: i32,
    pub actor_id: f64,
    pub actor_coords: Vec<i32>,
    pub actor_mounted: bool,
    pub equipped_weapon_id: i32,
    pub active_npc_talk_id: i32,
    pub active_npc_talk_owned: bool,
    pub target_npc_id: i32,
    pub target_npc_owned: bool,
    pub target_npc_dead: bool,
    pub target_npc_coords: Option<Vec<i32>>,
    pub has_living_personal_spawn: bool,
    pub has_active_summon: bool,
    pub source_is_valid_pet: bool,
    pub source_id: f64,
    pub damage: i32,
    pub skill_id: i32,
    pub spoil_valid: bool,
    pub hatchling_valid_nearby: bool,
    pub hatchling_control_id: f64,
    pub quest_adena_rate: f64,
    pub item_counts: Vec<ItemCountJs>,
}

#[napi(object)]
pub struct HStepJs {
    pub cond: i32,
    pub takes: Vec<ItemCountJs>,
    pub gives: Vec<ItemCountJs>,
    pub variables_patch: Vec<KvEntryJs>,
    pub status: Option<String>,
    pub exp: f64,
    pub sp: f64,
    pub remove_recipes: Vec<i32>,
}

#[napi(object)]
pub struct PetStepJs {
    pub variables: Vec<KvEntryJs>,
    pub takes: Vec<ItemCountJs>,
    pub gives: Vec<ItemCountJs>,
    pub status: String,
}

#[napi(object)]
pub struct SecondProfActionJs {
    pub kind: String,
    pub h_step: Option<HStepJs>,
    pub pet_step: Option<PetStepJs>,
    pub npc_id: Option<i32>,
    pub coords: Option<Vec<i32>>,
    pub despawn_delay: Option<i32>,
    pub positions: Option<Vec<Vec<i32>>>,
    pub remaining: Option<i32>,
}

#[napi(object)]
pub struct SecondProfOutcomeJs {
    pub actions: Vec<SecondProfActionJs>,
    pub html: Option<String>,
    pub retalk_npc_id: Option<i32>,
}

fn empty_sp_action(kind: &str) -> SecondProfActionJs {
    SecondProfActionJs {
        kind: kind.to_owned(),
        h_step: None,
        pet_step: None,
        npc_id: None,
        coords: None,
        despawn_delay: None,
        positions: None,
        remaining: None,
    }
}

fn vec_to_coords(v: &[i32]) -> [i32; 3] {
    [
        v.first().copied().unwrap_or(0),
        v.get(1).copied().unwrap_or(0),
        v.get(2).copied().unwrap_or(0),
    ]
}

fn finite_i64(n: f64) -> i64 {
    if !n.is_finite() {
        0
    } else {
        n.clamp(-9_007_199_254_740_991.0, 9_007_199_254_740_991.0) as i64
    }
}

fn sp_ctx_from_js(ctx: SecondProfCtxJs) -> CoreSpCtx {
    let target_npc_coords = ctx.target_npc_coords.as_deref().and_then(|v| {
        if v.len() >= 3 {
            Some(vec_to_coords(v))
        } else {
            None
        }
    });
    CoreSpCtx {
        status: QuestStatus::parse(&ctx.status),
        variables: kv_to_map(ctx.variables),
        level: ctx.level,
        race: ctx.race,
        class_id: ctx.class_id,
        actor_id: finite_i64(ctx.actor_id),
        actor_coords: vec_to_coords(&ctx.actor_coords),
        actor_mounted: ctx.actor_mounted,
        equipped_weapon_id: ctx.equipped_weapon_id,
        active_npc_talk_id: ctx.active_npc_talk_id,
        active_npc_talk_owned: ctx.active_npc_talk_owned,
        target_npc_id: ctx.target_npc_id,
        target_npc_owned: ctx.target_npc_owned,
        target_npc_dead: ctx.target_npc_dead,
        target_npc_coords,
        has_living_personal_spawn: ctx.has_living_personal_spawn,
        has_active_summon: ctx.has_active_summon,
        source_is_valid_pet: ctx.source_is_valid_pet,
        source_id: finite_i64(ctx.source_id),
        damage: ctx.damage,
        skill_id: ctx.skill_id,
        spoil_valid: ctx.spoil_valid,
        hatchling_valid_nearby: ctx.hatchling_valid_nearby,
        hatchling_control_id: finite_i64(ctx.hatchling_control_id),
        quest_adena_rate: if ctx.quest_adena_rate.is_finite() && ctx.quest_adena_rate >= 0.0 {
            ctx.quest_adena_rate
        } else {
            1.0
        },
        item_counts: counts_to_map(ctx.item_counts),
    }
}

fn h_step_to_js(s: CoreHStep) -> HStepJs {
    HStepJs {
        cond: s.cond,
        takes: pairs_to_js(s.takes),
        gives: pairs_to_js(s.gives),
        variables_patch: map_to_kv(s.variables_patch),
        status: s.status.map(|st| st.as_str().to_owned()),
        exp: s.exp as f64,
        sp: s.sp as f64,
        remove_recipes: s.remove_recipes,
    }
}

fn pet_step_to_js(s: CorePetStep) -> PetStepJs {
    PetStepJs {
        variables: map_to_kv(s.variables),
        takes: pairs_to_js(s.takes),
        gives: pairs_to_js(s.gives),
        status: s.status.as_str().to_owned(),
    }
}

fn sp_outcome_to_js(outcome: CoreSpOutcome) -> SecondProfOutcomeJs {
    let actions = outcome
        .actions
        .into_iter()
        .map(|a| match a {
            CoreSpAction::HStep(s) => {
                let mut js = empty_sp_action("hStep");
                js.h_step = Some(h_step_to_js(s));
                js
            }
            CoreSpAction::PetStep(s) => {
                let mut js = empty_sp_action("petStep");
                js.pet_step = Some(pet_step_to_js(s));
                js
            }
            CoreSpAction::PetEvolve => empty_sp_action("petEvolve"),
            CoreSpAction::MarkSpoilSeen => empty_sp_action("markSpoilSeen"),
            CoreSpAction::Spawn {
                npc_id,
                coords,
                despawn_delay,
            } => {
                let mut js = empty_sp_action("spawn");
                js.npc_id = Some(npc_id);
                js.coords = Some(coords.to_vec());
                js.despawn_delay = Some(despawn_delay);
                js
            }
            CoreSpAction::SpawnGroup {
                npc_id,
                positions,
                remaining,
            } => {
                let mut js = empty_sp_action("spawnGroup");
                js.npc_id = Some(npc_id);
                js.positions = Some(positions.into_iter().map(|c| c.to_vec()).collect());
                js.remaining = Some(remaining);
                js
            }
            CoreSpAction::ClearSpawns { npc_id } => {
                let mut js = empty_sp_action("clearSpawns");
                js.npc_id = npc_id;
                js
            }
            CoreSpAction::ClearRadars => empty_sp_action("clearRadars"),
            CoreSpAction::AddRadar(c) => {
                let mut js = empty_sp_action("addRadar");
                js.coords = Some(c.to_vec());
                js
            }
            CoreSpAction::RemoveRadar(c) => {
                let mut js = empty_sp_action("removeRadar");
                js.coords = Some(c.to_vec());
                js
            }
            CoreSpAction::Teleport(c) => {
                let mut js = empty_sp_action("teleport");
                js.coords = Some(c.to_vec());
                js
            }
            CoreSpAction::Abort => empty_sp_action("abort"),
        })
        .collect();
    SecondProfOutcomeJs {
        actions,
        html: outcome.html,
        retalk_npc_id: outcome.retalk_npc_id,
    }
}

#[napi]
pub fn quest_second_prof_ids() -> Vec<i32> {
    second_prof::all_ids()
}

#[napi]
pub fn quest_second_prof_meta(id: i32) -> napi::Result<SecondProfMetaJs> {
    let Some(m) = second_prof::meta(id) else {
        return Err(napi::Error::from_reason(format!(
            "unknown second_prof quest id {id}"
        )));
    };
    Ok(SecondProfMetaJs {
        id: m.id,
        name: m.name.to_owned(),
        npcs: m.npcs.to_vec(),
        start_npcs: m.start_npcs.to_vec(),
        kill_npcs: m.kill_npcs.to_vec(),
        quest_items: m.quest_items.to_vec(),
        quest_spawns: m.quest_spawns.to_vec(),
        personal_npcs: m.personal_npcs.to_vec(),
        exclusive_spawns: m.exclusive_spawns.to_vec(),
        equipped_quest_items: m.equipped_quest_items.to_vec(),
        quest_recipes: m.quest_recipes.to_vec(),
        attack_npcs: m.attack_npcs.to_vec(),
        skill_npcs: m.skill_npcs.to_vec(),
        radar_points: m.radar_points.iter().map(|c| c.to_vec()).collect(),
        extra_name_item_ids: m.extra_name_item_ids.to_vec(),
        extra_name_npc_ids: m.extra_name_npc_ids.to_vec(),
        has_client_condition: m.has_client_condition,
        has_on_kill: m.has_on_kill,
        has_on_attack: m.has_on_attack,
        has_on_summon_death: m.has_on_summon_death,
        has_on_skill_see: m.has_on_skill_see,
        is_pet_quest: m.is_pet_quest,
        needs_names: m.needs_names,
        needs_adena_rate: m.needs_adena_rate,
        needs_active_summon: m.needs_active_summon,
        needs_equipped_weapon: m.needs_equipped_weapon,
        needs_hatchling: m.needs_hatchling,
        living_spawn_check_npc: m.living_spawn_check_npc,
    })
}

#[napi]
pub fn quest_second_prof_event_npcs(id: i32, event: String) -> MidEventNpcsJs {
    match second_prof::event_npcs(id, &event) {
        CoreMidEventNpcs::None => MidEventNpcsJs {
            kind: "none".to_owned(),
            single: None,
            many: None,
        },
        CoreMidEventNpcs::One(npc) => MidEventNpcsJs {
            kind: "one".to_owned(),
            single: Some(npc),
            many: None,
        },
        CoreMidEventNpcs::Many(list) => MidEventNpcsJs {
            kind: "many".to_owned(),
            single: None,
            many: Some(list.to_vec()),
        },
    }
}

#[napi]
pub fn quest_second_prof_client_condition(id: i32, ctx: SecondProfCtxJs) -> i32 {
    second_prof::client_condition(id, &sp_ctx_from_js(ctx))
}

#[napi]
pub fn quest_second_prof_can_talk(id: i32, ctx: SecondProfCtxJs) -> bool {
    second_prof::can_talk(id, &sp_ctx_from_js(ctx))
}

#[napi]
pub fn quest_second_prof_on_talk(
    id: i32,
    ctx: SecondProfCtxJs,
    item_names: Vec<NameEntryJs>,
    npc_names: Vec<NameEntryJs>,
) -> SecondProfOutcomeJs {
    let names = MapNameLookup::new(item_names, npc_names);
    sp_outcome_to_js(second_prof::on_talk(id, &sp_ctx_from_js(ctx), &names))
}

#[napi]
pub fn quest_second_prof_on_event(
    id: i32,
    ctx: SecondProfCtxJs,
    event: String,
    item_names: Vec<NameEntryJs>,
    npc_names: Vec<NameEntryJs>,
    rng_fn: napi::JsFunction,
) -> napi::Result<SecondProfOutcomeJs> {
    let core_ctx = sp_ctx_from_js(ctx);
    let names = MapNameLookup::new(item_names, npc_names);
    with_js_rng(&rng_fn, |mut rng| {
        sp_outcome_to_js(second_prof::on_event(
            id, &core_ctx, &event, &names, &mut rng,
        ))
    })
}

#[napi]
pub fn quest_second_prof_on_kill(
    id: i32,
    ctx: SecondProfCtxJs,
    rng_fn: napi::JsFunction,
) -> napi::Result<SecondProfOutcomeJs> {
    let core_ctx = sp_ctx_from_js(ctx);
    with_js_rng(&rng_fn, |mut rng| {
        sp_outcome_to_js(second_prof::on_kill(id, &core_ctx, &mut rng))
    })
}

#[napi]
pub fn quest_second_prof_on_attack(
    id: i32,
    ctx: SecondProfCtxJs,
    rng_fn: napi::JsFunction,
) -> napi::Result<SecondProfOutcomeJs> {
    let core_ctx = sp_ctx_from_js(ctx);
    with_js_rng(&rng_fn, |mut rng| {
        sp_outcome_to_js(second_prof::on_attack(id, &core_ctx, &mut rng))
    })
}

#[napi]
pub fn quest_second_prof_on_summon_death(id: i32, ctx: SecondProfCtxJs) -> SecondProfOutcomeJs {
    sp_outcome_to_js(second_prof::on_summon_death(id, &sp_ctx_from_js(ctx)))
}

#[napi]
pub fn quest_second_prof_on_skill_see(id: i32, ctx: SecondProfCtxJs) -> SecondProfOutcomeJs {
    sp_outcome_to_js(second_prof::on_skill_see(id, &sp_ctx_from_js(ctx)))
}

#[napi]
pub fn quest_second_prof_on_abort(id: i32, ctx: SecondProfCtxJs) -> SecondProfOutcomeJs {
    sp_outcome_to_js(second_prof::on_abort(id, &sp_ctx_from_js(ctx)))
}
