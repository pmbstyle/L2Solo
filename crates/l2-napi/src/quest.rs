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
