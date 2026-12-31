//! Pure-safe Rust Declarative Quest Engine (`DeclarativeQuest`).
//!
//! Mirrors `src/GameServer/Quest/DeclarativeQuest.js` with exact C4 validation,
//! HTML rendering, RNG draw ordering, bonus/cashout math, beginner-shot grants,
//! and atomic step generation.

use std::collections::{BTreeMap, HashMap, HashSet};

use crate::beginner_reward::{self, BeginnerRewardSpec, NewbiePolicy};
use crate::json::{parse_json, JsonValue};

pub const ADENA_ITEM_ID: i32 = 57;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum QuestStatus {
    #[default]
    Created,
    Started,
    Completed,
}

impl QuestStatus {
    pub fn parse(raw: &str) -> Self {
        match raw {
            "started" => Self::Started,
            "completed" => Self::Completed,
            _ => Self::Created,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Created => "created",
            Self::Started => "started",
            Self::Completed => "completed",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StageType {
    Talk,
    Deliver,
    KillCollect,
    Collect,
    Complete,
    Choice,
    Gather,
}

impl StageType {
    pub fn parse(raw: &str) -> Option<Self> {
        match raw {
            "TALK" => Some(Self::Talk),
            "DELIVER" => Some(Self::Deliver),
            "KILL_COLLECT" => Some(Self::KillCollect),
            "COLLECT" => Some(Self::Collect),
            "COMPLETE" => Some(Self::Complete),
            "CHOICE" => Some(Self::Choice),
            "GATHER" => Some(Self::Gather),
            _ => None,
        }
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Talk => "TALK",
            Self::Deliver => "DELIVER",
            Self::KillCollect => "KILL_COLLECT",
            Self::Collect => "COLLECT",
            Self::Complete => "COMPLETE",
            Self::Choice => "CHOICE",
            Self::Gather => "GATHER",
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DropItemSpec {
    pub item: i32,
    pub chance: f64,
    pub cap: Option<i64>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DropOutcome {
    pub item: i32,
    pub chance: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DropAmount {
    pub amount: i64,
    pub chance: f64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct DropDef {
    pub npc: i32,
    pub item: Option<i32>,
    pub chance: Option<f64>,
    pub cap: Option<i64>,
    pub amount: Option<i64>,
    pub amounts: Vec<DropAmount>,
    pub outcomes: Vec<DropOutcome>,
    pub items: Vec<DropItemSpec>,
    pub cascade: Vec<DropItemSpec>,
}

impl DropDef {
    pub fn simple(npc: i32, item: Option<i32>, chance: f64) -> Self {
        Self {
            npc,
            item,
            chance: Some(chance),
            cap: None,
            amount: None,
            amounts: Vec::new(),
            outcomes: Vec::new(),
            items: Vec::new(),
            cascade: Vec::new(),
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct SideDrop {
    pub item: i32,
    pub chance: f64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TransformRule {
    pub from: i32,
    pub count: i64,
    pub to: i32,
    pub amount: Option<i64>,
    pub consume_all: bool,
    pub next: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BonusAnd {
    pub items: Vec<i32>,
    pub at: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct BonusRule {
    pub items: Vec<i32>,
    pub at: i64,
    pub adena: i64,
    pub give: Vec<(i32, i64)>,
    pub only_if_missing: bool,
    pub and: Option<BonusAnd>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OwnedBonus {
    pub item: i32,
    pub adena: i64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HandInExtra {
    pub item: i32,
    pub adena: i64,
    pub next: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OnceReward {
    pub key: String,
    pub items: Vec<(i32, i64)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeliveryOffer {
    pub npc: i32,
    pub event: Option<String>,
    pub takes: Vec<(i32, i64)>,
    pub gives: Vec<(i32, i64)>,
    pub consume_all: Vec<i32>,
    pub once_reward: Option<OnceReward>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GatherSource {
    pub npc: i32,
    pub event: Option<String>,
    pub label: Option<String>,
    pub takes: Vec<(i32, i64)>,
    pub gives: Vec<(i32, i64)>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RecoveryDef {
    pub npc: i32,
    pub event: Option<String>,
    pub label: Option<String>,
    pub gives: Vec<(i32, i64)>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct RewardChoice {
    pub weight: f64,
    pub items: Vec<(i32, i64)>,
    pub adena: i64,
    pub per_item_adena: Vec<(i32, i64)>,
    pub exp: i64,
    pub sp: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ConditionalReward {
    pub item: i32,
    pub yes: Box<RewardDef>,
    pub no: Box<RewardDef>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct RewardDef {
    pub items: Vec<(i32, i64)>,
    pub adena: i64,
    pub per_item_adena: Vec<(i32, i64)>,
    pub exp: i64,
    pub sp: i64,
    pub choices: Vec<RewardChoice>,
    pub if_owned: Option<ConditionalReward>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ChoiceOption {
    pub npc: i32,
    pub event: String,
    pub label: String,
    pub takes: Vec<(i32, i64)>,
    pub next: Option<i32>,
    pub finish: bool,
    pub reward: Option<RewardDef>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ConvertAllDef {
    pub from: i32,
    pub to: i32,
    pub min: i64,
    pub max: i64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct ExchangeDef {
    pub npc: i32,
    pub event: String,
    pub cond: i32,
    pub label: String,
    pub next: Option<i32>,
    pub takes: Vec<(i32, i64)>,
    pub has_takes_field: bool,
    pub consume_all: Vec<i32>,
    pub gives: Vec<(i32, i64)>,
    pub convert_all: Option<ConvertAllDef>,
    pub reward: Option<RewardDef>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct StageDef {
    pub stage_type: StageType,
    pub npc: Option<i32>,
    pub event: Option<String>,
    pub text: Option<String>,
    pub item: Option<i32>,
    pub count: Option<i64>,
    pub objectives: Vec<(i32, i64)>,
    pub takes: Vec<(i32, i64)>,
    pub gives: Vec<(i32, i64)>,
    pub consume_all: Vec<i32>,
    pub once_reward: Option<OnceReward>,
    pub drops: Vec<DropDef>,
    pub side_drops: Vec<SideDrop>,
    pub transforms: Vec<TransformRule>,
    pub keep_dropping: bool,
    pub prices: Vec<(i32, i64)>,
    pub bonus_at: Option<i64>,
    pub bonus_items: Vec<i32>,
    pub bonus_adena: i64,
    pub bonuses: Vec<BonusRule>,
    pub owned_bonuses: Vec<OwnedBonus>,
    pub hand_in_extras: Vec<HandInExtra>,
    pub cashout_event: Option<String>,
    pub quit_pays: bool,
    pub choices: Vec<ChoiceOption>,
    pub deliveries: Vec<DeliveryOffer>,
    pub has_deliveries_field: bool,
    pub sources: Vec<GatherSource>,
    pub recover: Option<RecoveryDef>,
}

impl StageDef {
    pub fn empty(stage_type: StageType) -> Self {
        Self {
            stage_type,
            npc: None,
            event: None,
            text: None,
            item: None,
            count: None,
            objectives: Vec::new(),
            takes: Vec::new(),
            gives: Vec::new(),
            consume_all: Vec::new(),
            once_reward: None,
            drops: Vec::new(),
            side_drops: Vec::new(),
            transforms: Vec::new(),
            keep_dropping: false,
            prices: Vec::new(),
            bonus_at: None,
            bonus_items: Vec::new(),
            bonus_adena: 0,
            bonuses: Vec::new(),
            owned_bonuses: Vec::new(),
            hand_in_extras: Vec::new(),
            cashout_event: None,
            quit_pays: false,
            choices: Vec::new(),
            deliveries: Vec::new(),
            has_deliveries_field: false,
            sources: Vec::new(),
            recover: None,
        }
    }

    pub fn resolved_objectives(&self) -> Vec<(i32, i64)> {
        if !self.objectives.is_empty() {
            self.objectives.clone()
        } else if let Some(item) = self.item {
            vec![(item, self.count.unwrap_or(0))]
        } else {
            Vec::new()
        }
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct DeclarativeQuestDef {
    pub id: i32,
    pub name: String,
    pub min_level: i32,
    pub start_npc: i32,
    pub quit_npc: Option<i32>,
    pub repeatable: bool,
    pub race: Option<i32>,
    pub races: Vec<i32>,
    pub classes: Vec<i32>,
    pub required_any: Vec<i32>,
    pub start_items: Vec<(i32, i64)>,
    pub quest_items: Vec<i32>,
    pub beginner_reward: Option<BeginnerRewardSpec>,
    pub stages: Vec<StageDef>,
    pub exchanges: Vec<ExchangeDef>,
    pub reward: Option<RewardDef>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct DeclarativeMeta {
    pub id: i32,
    pub name: String,
    pub npcs: Vec<i32>,
    pub start_npcs: Vec<i32>,
    pub kill_npcs: Vec<i32>,
    pub quest_item_ids: Vec<i32>,
    pub reward_receipts: Vec<String>,
}

/// Immutable per-call snapshot of the character + quest state.
#[derive(Clone, Debug)]
pub struct ActorContext {
    pub status: QuestStatus,
    pub variables: BTreeMap<String, String>,
    pub level: i32,
    pub race: i32,
    pub class_id: i32,
    pub newbie_flag: i32,
    pub newbie_shots_received: i32,
    pub newbie_policy: NewbiePolicy,
    pub quest_adena_rate: f64,
    /// Total held amount per item `selfId` (including equipped).
    pub item_counts: HashMap<i32, i64>,
    /// Unequipped held amount per item `selfId` (used for `QuestStep.heldItems` cleanup).
    pub unequipped_item_counts: HashMap<i32, i64>,
}

impl ActorContext {
    pub fn is_started(&self) -> bool {
        self.status == QuestStatus::Started
    }

    pub fn is_completed(&self) -> bool {
        self.status == QuestStatus::Completed
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.variables.get(key).map(String::as_str)
    }

    pub fn get_int(&self, key: &str) -> i32 {
        self.variables
            .get(key)
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|n| n.is_finite())
            .map(|n| n as i32)
            .unwrap_or(0)
    }

    pub fn count(&self, item_id: i32) -> i64 {
        self.item_counts.get(&item_id).copied().unwrap_or(0)
    }

    pub fn unequipped_count(&self, item_id: i32) -> i64 {
        self.unequipped_item_counts
            .get(&item_id)
            .copied()
            .unwrap_or(0)
    }
}

/// Atomic state/inventory transition returned by Rust for the host to commit via `QuestStep.apply`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct QuestStepSpec {
    pub takes: Vec<(i32, i64)>,
    pub gives: Vec<(i32, i64)>,
    pub exp: i64,
    pub sp: i64,
    pub status: QuestStatus,
    pub variables: BTreeMap<String, String>,
    pub beginner_received: Option<i32>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum QuestOutcome {
    None,
    HtmlOnly {
        html: String,
    },
    ApplyStep {
        step: QuestStepSpec,
        sound: Option<&'static str>,
        html: Option<String>,
        retalk: bool,
    },
    /// Used by `onEvent('quit')` when `quitPays` is false: invoke `onAbort` then return `html`.
    Abort {
        step: QuestStepSpec,
        html: Option<String>,
    },
}

#[diagnostic::on_unimplemented(
    message = "`{Self}` does not implement `NameLookup`",
    label = "expected a `NameLookup` resolver for item and NPC names",
    note = "Pass a `(item_name_fn, npc_name_fn)` tuple of `Fn(i32) -> String` closures or implement `NameLookup` directly."
)]
pub trait NameLookup {
    fn item_name(&self, id: i32) -> String;
    fn npc_name(&self, id: i32) -> String;
}

impl<FI, FN> NameLookup for (FI, FN)
where
    FI: Fn(i32) -> String,
    FN: Fn(i32) -> String,
{
    fn item_name(&self, id: i32) -> String {
        (self.0)(id)
    }
    fn npc_name(&self, id: i32) -> String {
        (self.1)(id)
    }
}

pub fn validate(def: &DeclarativeQuestDef) -> Result<(), String> {
    if def.name.is_empty() || def.stages.is_empty() {
        return Err("Invalid quest definition".to_owned());
    }
    for stage in &def.stages {
        if stage.stage_type == StageType::Choice
            && (stage.choices.is_empty()
                || stage.choices.iter().any(|c| {
                    c.event.is_empty()
                        || (!c.finish
                            && c.next
                                .is_none_or(|n| n < 1 || (n as usize) > def.stages.len()))
                }))
        {
            return Err("Unresolved quest choice".to_owned());
        }
        if stage.stage_type == StageType::KillCollect {
            let objs = stage.resolved_objectives();
            if stage.drops.is_empty() || objs.is_empty() || objs.iter().any(|&(_, n)| n < 1) {
                return Err("Unresolved collection mechanic".to_owned());
            }
        }
        if stage.stage_type == StageType::Collect
            && (stage.drops.is_empty() || stage.prices.is_empty() || stage.npc.is_none())
        {
            return Err("Unresolved bounty mechanic".to_owned());
        }
        if stage.stage_type == StageType::Gather {
            let objs = stage.resolved_objectives();
            if stage.sources.is_empty()
                || objs.is_empty()
                || stage.sources.iter().any(|src| src.gives.is_empty())
            {
                return Err("Unresolved gather set".to_owned());
            }
        }
        if stage.has_deliveries_field
            && (stage.stage_type != StageType::Deliver
                || stage.deliveries.is_empty()
                || stage.objectives.is_empty()
                || stage.deliveries.iter().any(|d| d.takes.is_empty()))
        {
            return Err("Unresolved delivery set".to_owned());
        }
        for drop in &stage.drops {
            for list in [&drop.items, &drop.cascade] {
                if !list.is_empty()
                    && list
                        .iter()
                        .any(|spec| !spec.chance.is_finite() || spec.chance <= 0.0 || spec.chance > 1.0)
                {
                    return Err("Unresolved quest drop".to_owned());
                }
            }
            if !drop.items.is_empty() || !drop.cascade.is_empty() {
                continue;
            }
            if drop
                .chance
                .is_none_or(|ch| !ch.is_finite() || ch <= 0.0 || ch > 1.0)
            {
                return Err("Unresolved quest drop".to_owned());
            }
        }
    }
    Ok(())
}

fn push_unique<T: Eq + Copy>(out: &mut Vec<T>, val: T) {
    if !out.contains(&val) {
        out.push(val);
    }
}

pub fn compiled_meta(def: &DeclarativeQuestDef) -> DeclarativeMeta {
    let mut npcs = Vec::new();
    push_unique(&mut npcs, def.start_npc);
    for e in &def.exchanges {
        push_unique(&mut npcs, e.npc);
    }
    for s in &def.stages {
        for c in &s.choices {
            push_unique(&mut npcs, c.npc);
        }
    }
    for s in &def.stages {
        for d in &s.deliveries {
            push_unique(&mut npcs, d.npc);
        }
    }
    for s in &def.stages {
        for src in &s.sources {
            push_unique(&mut npcs, src.npc);
        }
    }
    for s in &def.stages {
        if let Some(rec) = &s.recover {
            push_unique(&mut npcs, rec.npc);
        }
    }
    for s in &def.stages {
        if let Some(npc) = s.npc {
            if npc != 0 {
                push_unique(&mut npcs, npc);
            }
        }
    }

    let mut kill_npcs = Vec::new();
    for s in &def.stages {
        for d in &s.drops {
            push_unique(&mut kill_npcs, d.npc);
        }
    }

    let mut quest_item_ids = Vec::new();
    for &id in &def.quest_items {
        if id != 0 {
            push_unique(&mut quest_item_ids, id);
        }
    }
    for &(id, _) in &def.start_items {
        if id != 0 {
            push_unique(&mut quest_item_ids, id);
        }
    }
    for s in &def.stages {
        for d in &s.deliveries {
            for &(id, _) in &d.takes {
                if id != 0 {
                    push_unique(&mut quest_item_ids, id);
                }
            }
            for &(id, _) in &d.gives {
                if id != 0 {
                    push_unique(&mut quest_item_ids, id);
                }
            }
        }
    }
    for s in &def.stages {
        for src in &s.sources {
            for &(id, _) in &src.takes {
                if id != 0 {
                    push_unique(&mut quest_item_ids, id);
                }
            }
            for &(id, _) in &src.gives {
                if id != 0 {
                    push_unique(&mut quest_item_ids, id);
                }
            }
        }
    }
    for s in &def.stages {
        if let Some(id) = s.item {
            if id != 0 {
                push_unique(&mut quest_item_ids, id);
            }
        }
        for d in &s.drops {
            if let Some(id) = d.item {
                if id != 0 {
                    push_unique(&mut quest_item_ids, id);
                }
            }
            for o in &d.outcomes {
                if o.item != 0 {
                    push_unique(&mut quest_item_ids, o.item);
                }
            }
            for o in &d.items {
                if o.item != 0 {
                    push_unique(&mut quest_item_ids, o.item);
                }
            }
            for o in &d.cascade {
                if o.item != 0 {
                    push_unique(&mut quest_item_ids, o.item);
                }
            }
        }
        for t in &s.transforms {
            if t.to != 0 {
                push_unique(&mut quest_item_ids, t.to);
            }
        }
        for sd in &s.side_drops {
            if sd.item != 0 {
                push_unique(&mut quest_item_ids, sd.item);
            }
        }
        for &(id, _) in &s.gives {
            if id != 0 {
                push_unique(&mut quest_item_ids, id);
            }
        }
        for &(id, _) in &s.takes {
            if id != 0 {
                push_unique(&mut quest_item_ids, id);
            }
        }
    }

    let mut reward_receipts = Vec::new();
    for s in &def.stages {
        if let Some(r) = &s.once_reward {
            reward_receipts.push(format!("reward:{}", r.key));
        }
    }
    for s in &def.stages {
        for d in &s.deliveries {
            if let Some(r) = &d.once_reward {
                reward_receipts.push(format!("reward:{}", r.key));
            }
        }
    }
    if let Some(br) = &def.beginner_reward {
        if let Some(key) = &br.receipt_key {
            if !key.is_empty() {
                reward_receipts.push(format!("reward:{key}"));
            }
        }
    }

    DeclarativeMeta {
        id: def.id,
        name: def.name.clone(),
        npcs,
        start_npcs: vec![def.start_npc],
        kill_npcs,
        quest_item_ids,
        reward_receipts,
    }
}

pub fn event_npc(def: &DeclarativeQuestDef, event: &str) -> Option<i32> {
    for s in &def.stages {
        if let Some(c) = s.choices.iter().find(|c| c.event == event) {
            return Some(c.npc);
        }
    }
    if let Some(e) = def.exchanges.iter().find(|e| e.event == event) {
        return Some(e.npc);
    }
    for s in &def.stages {
        if let Some(d) = s
            .deliveries
            .iter()
            .find(|d| d.event.as_deref() == Some(event))
        {
            return Some(d.npc);
        }
    }
    for s in &def.stages {
        if let Some(src) = s
            .sources
            .iter()
            .find(|src| src.event.as_deref() == Some(event))
        {
            return Some(src.npc);
        }
    }
    for s in &def.stages {
        if let Some(rec) = &s.recover {
            if rec.event.as_deref() == Some(event) {
                return Some(rec.npc);
            }
        }
    }
    if let Some(s) = def
        .stages
        .iter()
        .find(|s| s.event.as_deref() == Some(event))
    {
        if let Some(npc) = s.npc {
            return Some(npc);
        }
    }
    if let Some(s) = def
        .stages
        .iter()
        .find(|s| s.cashout_event.as_deref() == Some(event))
    {
        if let Some(npc) = s.npc {
            return Some(npc);
        }
    }
    if event == "start" {
        return Some(def.start_npc);
    }
    if event == "quit" && def.stages.iter().any(|s| s.stage_type == StageType::Collect) {
        return Some(def.quit_npc.unwrap_or(def.start_npc));
    }
    None
}

fn identity(def: &DeclarativeQuestDef, ctx: &ActorContext) -> bool {
    ctx.level >= def.min_level
        && def.race.is_none_or(|r| ctx.race == r)
        && (def.races.is_empty() || def.races.contains(&ctx.race))
        && (def.classes.is_empty() || def.classes.contains(&ctx.class_id))
}

fn holds_prerequisite(def: &DeclarativeQuestDef, ctx: &ActorContext) -> bool {
    def.required_any.is_empty() || def.required_any.iter().any(|&id| ctx.count(id) > 0)
}

fn allowed(def: &DeclarativeQuestDef, ctx: &ActorContext) -> bool {
    identity(def, ctx) && holds_prerequisite(def, ctx)
}

pub fn can_talk(def: &DeclarativeQuestDef, ctx: &ActorContext) -> bool {
    ctx.is_started() || ctx.is_completed() || identity(def, ctx)
}

/// NPC-scoped `can_talk` check enforcing that unstarted quests may only be
/// opened/shown at `def.start_npc` (closes forged `show_quest` at non-start NPCs).
pub fn can_talk_at(def: &DeclarativeQuestDef, ctx: &ActorContext, npc_id: i32) -> bool {
    if !compiled_meta(def).npcs.contains(&npc_id) {
        return false;
    }
    ctx.is_started() || ctx.is_completed() || (npc_id == def.start_npc && identity(def, ctx))
}

fn page(name: &str, text: &str) -> String {
    format!("<html><body>{name}:<br>{text}</body></html>")
}

fn stage_for(def: &DeclarativeQuestDef, cond: i32) -> Option<&StageDef> {
    if cond < 1 {
        return None;
    }
    def.stages.get((cond - 1) as usize)
}

fn describe(def: &DeclarativeQuestDef, stage: Option<&StageDef>, names: &impl NameLookup) -> String {
    if let Some(st) = stage {
        if !st.sources.is_empty() {
            let list: Vec<String> = st.sources.iter().map(|c| names.npc_name(c.npc)).collect();
            return format!("Collect what you need from {}.", list.join(", "));
        }
        if !st.deliveries.is_empty() {
            let list: Vec<String> = st
                .deliveries
                .iter()
                .map(|c| names.npc_name(c.npc))
                .collect();
            return format!("Deliver the supplies to {}.", list.join(", "));
        }
        if !st.choices.is_empty() {
            let mut seen = Vec::new();
            for c in &st.choices {
                let n = names.npc_name(c.npc);
                if !seen.contains(&n) {
                    seen.push(n);
                }
            }
            return format!("Consult {}.", seen.join(" and "));
        }
        if !st.drops.is_empty() {
            let mut seen = Vec::new();
            for d in &st.drops {
                let n = names.npc_name(d.npc);
                if !seen.contains(&n) {
                    seen.push(n);
                }
            }
            let objs: Vec<String> = st
                .resolved_objectives()
                .into_iter()
                .map(|(id, n)| format!("Collect {n} {}.", names.item_name(id)))
                .collect();
            return format!(
                "Hunt {}. {} Return to {}.",
                seen.join(", "),
                objs.join(" "),
                names.npc_name(def.start_npc)
            );
        }
    }
    let npc_id = stage.and_then(|s| s.npc).unwrap_or(def.start_npc);
    let takes: Vec<String> = stage
        .map(|s| {
            s.takes
                .iter()
                .map(|&(id, n)| format!("Bring {n} {}.", names.item_name(id)))
                .collect()
        })
        .unwrap_or_default();
    format!("Visit {}. {}", names.npc_name(npc_id), takes.join(" "))
}

struct ComputedReward {
    gives: Vec<(i32, i64)>,
    exp: i64,
    sp: i64,
}

fn compute_rewards(
    ctx: &ActorContext,
    authored: Option<&RewardDef>,
    rng: &mut impl FnMut() -> f64,
) -> ComputedReward {
    let default_reward = RewardDef::default();
    let authored_ref = authored.unwrap_or(&default_reward);
    let value: &RewardDef = if let Some(cond) = &authored_ref.if_owned {
        if ctx.count(cond.item) > 0 {
            &cond.yes
        } else {
            &cond.no
        }
    } else {
        authored_ref
    };

    let (gives_base, adena_base, per_item_list, val_exp, val_sp) = if !value.choices.is_empty() {
        let total: f64 = value.choices.iter().map(|c| c.weight).sum();
        let mut roll = rng() * total;
        let mut picked = value.choices.last();
        for c in &value.choices {
            roll -= c.weight;
            if roll < 0.0 {
                picked = Some(c);
                break;
            }
        }
        if let Some(c) = picked {
            (
                c.items.clone(),
                c.adena,
                c.per_item_adena.as_slice(),
                c.exp,
                c.sp,
            )
        } else {
            (Vec::new(), 0, &[][..], 0, 0)
        }
    } else {
        (
            value.items.clone(),
            value.adena,
            value.per_item_adena.as_slice(),
            value.exp,
            value.sp,
        )
    };

    let mut gives = gives_base;
    let per_item: i64 = per_item_list
        .iter()
        .map(|&(id, unit)| ctx.count(id).saturating_mul(unit))
        .fold(0i64, i64::saturating_add);
    let adena = adena_base.saturating_add(per_item);
    if adena != 0 {
        let amount = ((adena as f64) * ctx.quest_adena_rate).floor() as i64;
        if amount > 0 {
            gives.push((ADENA_ITEM_ID, amount));
        }
    }
    let exp = if authored_ref.exp != 0 {
        authored_ref.exp
    } else {
        val_exp
    };
    let sp = if authored_ref.sp != 0 {
        authored_ref.sp
    } else {
        val_sp
    };
    ComputedReward { gives, exp, sp }
}

fn beginner_grant(
    def: &DeclarativeQuestDef,
    ctx: &ActorContext,
) -> Option<beginner_reward::BeginnerGrant> {
    let spec = def.beginner_reward.as_ref()?;
    let plan = beginner_reward::plan(
        ctx.newbie_policy,
        ctx.newbie_flag,
        ctx.race,
        ctx.class_id,
        ctx.newbie_shots_received,
        spec,
    )?;
    if let Some(key) = &spec.receipt_key {
        let receipt = format!("reward:{key}");
        if ctx.get(&receipt).is_some_and(|v| !v.is_empty()) {
            return None;
        }
    }
    Some(plan)
}

fn held_unequipped_items(ctx: &ActorContext, quest_item_ids: &[i32]) -> Vec<(i32, i64)> {
    quest_item_ids
        .iter()
        .filter_map(|&id| {
            let amt = ctx.unequipped_count(id);
            (amt > 0).then_some((id, amt))
        })
        .collect()
}

fn build_abort_step(def: &DeclarativeQuestDef, ctx: &ActorContext) -> QuestStepSpec {
    let meta = compiled_meta(def);
    let mut kept = BTreeMap::new();
    for key in &meta.reward_receipts {
        if let Some(val) = ctx.get(key) {
            if !val.is_empty() {
                kept.insert(key.clone(), val.to_owned());
            }
        }
    }
    kept.insert(
        "completions".to_owned(),
        ctx.get("completions").unwrap_or("0").to_owned(),
    );
    kept.insert(
        "cashouts".to_owned(),
        ctx.get("cashouts").unwrap_or("0").to_owned(),
    );
    QuestStepSpec {
        takes: held_unequipped_items(ctx, &meta.quest_item_ids),
        gives: Vec::new(),
        exp: 0,
        sp: 0,
        status: QuestStatus::Created,
        variables: kept,
        beginner_received: None,
    }
}

pub fn on_abort(def: &DeclarativeQuestDef, ctx: &ActorContext) -> QuestStepSpec {
    build_abort_step(def, ctx)
}

fn cashout_step(
    def: &DeclarativeQuestDef,
    ctx: &ActorContext,
    stage: &StageDef,
    finish: bool,
    rng: &mut impl FnMut() -> f64,
) -> Option<QuestStepSpec> {
    let mut takes: Vec<(i32, i64)> = stage
        .prices
        .iter()
        .filter_map(|&(id, _)| {
            let n = ctx.count(id);
            (n > 0).then_some((id, n))
        })
        .collect();
    let paid = !takes.is_empty();
    if !paid && !finish {
        return None;
    }

    let total: i64 = takes
        .iter()
        .filter(|&&(id, _)| stage.bonus_items.is_empty() || stage.bonus_items.contains(&id))
        .map(|&(_, amt)| amt)
        .fold(0i64, i64::saturating_add);
    let mut adena: i64 = takes
        .iter()
        .map(|&(id, amt)| {
            let unit = stage
                .prices
                .iter()
                .find(|&&(p_id, _)| p_id == id)
                .map(|&(_, p)| p)
                .unwrap_or(0);
            amt.saturating_mul(unit)
        })
        .fold(0i64, i64::saturating_add);
    if paid && stage.bonus_at.is_some_and(|at| total >= at) {
        adena = adena.saturating_add(stage.bonus_adena);
    }

    let mut next = ctx.get_int("cond");
    let mut extra_gives: Vec<(i32, i64)> = Vec::new();
    if paid {
        let sold = |ids: &[i32], takes_ref: &[(i32, i64)]| -> i64 {
            takes_ref
                .iter()
                .filter(|&&(id, _)| ids.contains(&id))
                .map(|&(_, amt)| amt)
                .fold(0i64, i64::saturating_add)
        };
        for bonus in &stage.bonuses {
            if sold(&bonus.items, &takes) < bonus.at {
                continue;
            }
            if let Some(and) = &bonus.and {
                if sold(&and.items, &takes) < and.at {
                    continue;
                }
            }
            adena = adena.saturating_add(bonus.adena);
            for &(item, amount) in &bonus.give {
                if bonus.only_if_missing && ctx.count(item) > 0 {
                    continue;
                }
                extra_gives.push((item, amount));
            }
        }
        for bonus in &stage.owned_bonuses {
            if ctx.count(bonus.item) > 0 {
                adena = adena.saturating_add(bonus.adena);
            }
        }
        for extra in &stage.hand_in_extras {
            let amount = ctx.count(extra.item);
            if amount > 0 {
                takes.push((extra.item, amount));
                adena = adena.saturating_add(extra.adena);
                if let Some(n) = extra.next {
                    next = n;
                }
            }
        }
    }

    if finish {
        let meta = compiled_meta(def);
        takes = held_unequipped_items(ctx, &meta.quest_item_ids);
    }

    let adena_reward = RewardDef {
        adena,
        ..RewardDef::default()
    };
    let mut reward = compute_rewards(ctx, Some(&adena_reward), rng);
    if !extra_gives.is_empty() {
        reward.gives.extend(extra_gives);
    }
    let mut variables = ctx.variables.clone();
    let beginner = if paid { beginner_grant(def, ctx) } else { None };
    let mut beginner_received = None;
    if let Some(b) = beginner {
        reward.gives.push((b.item_id, i64::from(b.amount)));
        beginner_received = Some(b.received);
        if let Some(key) = def
            .beginner_reward
            .as_ref()
            .and_then(|spec| spec.receipt_key.as_ref())
        {
            if !key.is_empty() {
                variables.insert(format!("reward:{key}"), "1".to_owned());
            }
        }
    }
    variables.insert("cond".to_owned(), (if finish { 0 } else { next }).to_string());
    variables.insert(
        "cashouts".to_owned(),
        ctx.get_int("cashouts")
            .saturating_add(if paid { 1 } else { 0 })
            .to_string(),
    );
    Some(QuestStepSpec {
        takes,
        gives: reward.gives,
        exp: reward.exp,
        sp: reward.sp,
        status: if finish {
            QuestStatus::Created
        } else {
            QuestStatus::Started
        },
        variables,
        beginner_received,
    })
}

fn delta_for(rows: &[(i32, i64)], id: i32) -> i64 {
    rows.iter()
        .filter(|&&(item, _)| item == id)
        .map(|&(_, n)| n)
        .fold(0i64, i64::saturating_add)
}

fn run_gather(
    def: &DeclarativeQuestDef,
    ctx: &ActorContext,
    stage: &StageDef,
    source: &GatherSource,
    names: &impl NameLookup,
) -> QuestOutcome {
    if source.gives.iter().all(|&(id, n)| ctx.count(id) >= n) {
        return QuestOutcome::None;
    }
    if !source.takes.iter().all(|&(id, n)| ctx.count(id) >= n) {
        return QuestOutcome::None;
    }
    let complete = stage.resolved_objectives().into_iter().all(|(id, n)| {
        ctx.count(id)
            .saturating_sub(delta_for(&source.takes, id))
            .saturating_add(delta_for(&source.gives, id))
            >= n
    });
    let next_cond = ctx.get_int("cond").saturating_add(if complete { 1 } else { 0 });
    let mut variables = ctx.variables.clone();
    variables.insert("cond".to_owned(), next_cond.to_string());
    let next_stage = if complete {
        stage_for(def, next_cond)
    } else {
        Some(stage)
    };
    QuestOutcome::ApplyStep {
        step: QuestStepSpec {
            takes: source.takes.clone(),
            gives: source.gives.clone(),
            exp: 0,
            sp: 0,
            status: QuestStatus::Started,
            variables,
            beginner_received: None,
        },
        sound: Some(if complete {
            "ItemSound.quest_middle"
        } else {
            "ItemSound.quest_itemget"
        }),
        html: Some(page(&def.name, &describe(def, next_stage, names))),
        retalk: false,
    }
}

fn run_reissue(
    def: &DeclarativeQuestDef,
    ctx: &ActorContext,
    stage: &StageDef,
    names: &impl NameLookup,
) -> QuestOutcome {
    let Some(rec) = &stage.recover else {
        return QuestOutcome::None;
    };
    let missing = stage.takes.iter().any(|&(id, n)| ctx.count(id) < n);
    if !missing {
        return QuestOutcome::None;
    }
    QuestOutcome::ApplyStep {
        step: QuestStepSpec {
            takes: Vec::new(),
            gives: rec.gives.clone(),
            exp: 0,
            sp: 0,
            status: QuestStatus::Started,
            variables: ctx.variables.clone(),
            beginner_received: None,
        },
        sound: Some("ItemSound.quest_itemget"),
        html: Some(page(&def.name, &describe(def, Some(stage), names))),
        retalk: false,
    }
}

struct DeliverInput<'a> {
    takes: &'a [(i32, i64)],
    gives: &'a [(i32, i64)],
    consume_all: &'a [i32],
    once_reward: Option<&'a OnceReward>,
}

fn run_deliver(
    def: &DeclarativeQuestDef,
    ctx: &ActorContext,
    stage: &StageDef,
    offer: DeliverInput<'_>,
    names: &impl NameLookup,
    rng: &mut impl FnMut() -> f64,
) -> QuestOutcome {
    let mut takes: Vec<(i32, i64)> = offer.takes.to_vec();
    for &id in offer.consume_all {
        let amt = ctx.count(id);
        if amt > 0 {
            takes.push((id, amt));
        }
    }
    if !takes.iter().all(|&(id, n)| ctx.count(id) >= n) {
        return QuestOutcome::None;
    }
    let finishing = stage.stage_type == StageType::Complete;
    let mut reward = if finishing {
        compute_rewards(ctx, def.reward.as_ref(), rng)
    } else {
        ComputedReward {
            gives: offer.gives.to_vec(),
            exp: 0,
            sp: 0,
        }
    };
    let mut variables = ctx.variables.clone();
    let beginner = if finishing {
        beginner_grant(def, ctx)
    } else {
        None
    };
    let mut beginner_received = None;
    if let Some(b) = beginner {
        reward.gives.push((b.item_id, i64::from(b.amount)));
        beginner_received = Some(b.received);
        if let Some(key) = def
            .beginner_reward
            .as_ref()
            .and_then(|spec| spec.receipt_key.as_ref())
        {
            if !key.is_empty() {
                variables.insert(format!("reward:{key}"), "1".to_owned());
            }
        }
    }
    if let Some(once) = offer.once_reward {
        let receipt = format!("reward:{}", once.key);
        if ctx.get(&receipt).is_none_or(str::is_empty) {
            reward.gives.extend_from_slice(&once.items);
            variables.insert(receipt, "1".to_owned());
        }
    }
    let advance = !stage.has_deliveries_field
        || stage.objectives.iter().all(|&(id, n)| {
            ctx.count(id)
                .saturating_sub(delta_for(&takes, id))
                .saturating_add(delta_for(&reward.gives, id))
                >= n
        });
    let next_cond = if finishing {
        0
    } else {
        ctx.get_int("cond").saturating_add(if advance { 1 } else { 0 })
    };
    variables.insert("cond".to_owned(), next_cond.to_string());
    if finishing {
        variables.insert(
            "completions".to_owned(),
            ctx.get_int("completions").saturating_add(1).to_string(),
        );
    }
    let status = if finishing {
        if def.repeatable {
            QuestStatus::Created
        } else {
            QuestStatus::Completed
        }
    } else {
        QuestStatus::Started
    };
    let text = if finishing {
        "Your task is complete. You have received your reward.".to_owned()
    } else {
        describe(def, stage_for(def, next_cond), names)
    };
    QuestOutcome::ApplyStep {
        step: QuestStepSpec {
            takes,
            gives: reward.gives,
            exp: reward.exp,
            sp: reward.sp,
            status,
            variables,
            beginner_received,
        },
        sound: Some(if finishing {
            "ItemSound.quest_finish"
        } else {
            "ItemSound.quest_middle"
        }),
        html: Some(page(&def.name, &text)),
        retalk: false,
    }
}

pub fn on_event(
    def: &DeclarativeQuestDef,
    ctx: &ActorContext,
    event: &str,
    names: &impl NameLookup,
    rng: &mut impl FnMut() -> f64,
) -> QuestOutcome {
    let current = if ctx.is_started() {
        stage_for(def, ctx.get_int("cond"))
    } else {
        None
    };

    if let Some(st) = current {
        if st.stage_type == StageType::Gather {
            if let Some(src) = st
                .sources
                .iter()
                .find(|s| s.event.as_deref() == Some(event))
            {
                return run_gather(def, ctx, st, src, names);
            }
        }
        if st
            .recover
            .as_ref()
            .and_then(|r| r.event.as_deref())
            == Some(event)
        {
            return run_reissue(def, ctx, st, names);
        }
        if !event.is_empty() {
            if st.event.as_deref() == Some(event) {
                return run_deliver(
                    def,
                    ctx,
                    st,
                    DeliverInput {
                        takes: &st.takes,
                        gives: &st.gives,
                        consume_all: &st.consume_all,
                        once_reward: st.once_reward.as_ref(),
                    },
                    names,
                    rng,
                );
            }
            if let Some(d) = st
                .deliveries
                .iter()
                .find(|d| d.event.as_deref() == Some(event))
            {
                return run_deliver(
                    def,
                    ctx,
                    st,
                    DeliverInput {
                        takes: &d.takes,
                        gives: &d.gives,
                        consume_all: &d.consume_all,
                        once_reward: d.once_reward.as_ref(),
                    },
                    names,
                    rng,
                );
            }
        }
        if let Some(choice) = st.choices.iter().find(|c| c.event == event) {
            if !choice.takes.iter().all(|&(id, n)| ctx.count(id) >= n) {
                return QuestOutcome::None;
            }
            let reward = compute_rewards(ctx, choice.reward.as_ref(), rng);
            let next_cond = if choice.finish {
                0
            } else {
                choice.next.unwrap_or(0)
            };
            let mut variables = ctx.variables.clone();
            variables.insert("cond".to_owned(), next_cond.to_string());
            if choice.finish {
                variables.insert(
                    "completions".to_owned(),
                    ctx.get_int("completions").saturating_add(1).to_string(),
                );
            }
            let status = if choice.finish {
                if def.repeatable {
                    QuestStatus::Created
                } else {
                    QuestStatus::Completed
                }
            } else {
                QuestStatus::Started
            };
            let text = if choice.finish {
                "Your chosen reward has been delivered.".to_owned()
            } else {
                describe(def, stage_for(def, next_cond), names)
            };
            return QuestOutcome::ApplyStep {
                step: QuestStepSpec {
                    takes: choice.takes.clone(),
                    gives: reward.gives,
                    exp: reward.exp,
                    sp: reward.sp,
                    status,
                    variables,
                    beginner_received: None,
                },
                sound: None,
                html: Some(page(&def.name, &text)),
                retalk: false,
            };
        }
    }

    if let Some(ex) = def.exchanges.iter().find(|e| e.event == event) {
        if ctx.is_started() && ctx.get_int("cond") == ex.cond {
            let mut takes: Vec<(i32, i64)> = if ex.has_takes_field {
                ex.takes.clone()
            } else {
                ex.consume_all
                    .iter()
                    .filter_map(|&id| {
                        let n = ctx.count(id);
                        (n > 0).then_some((id, n))
                    })
                    .collect()
            };
            let mut gives = ex.gives.clone();
            if let Some(conv) = &ex.convert_all {
                let amount = ctx.count(conv.from);
                if amount <= 0 {
                    return QuestOutcome::None;
                }
                let span = conv.max.saturating_sub(conv.min).saturating_add(1).max(1) as f64;
                let offset = (rng() * span).floor();
                let factor = if offset.is_finite() {
                    conv.min.saturating_add(offset as i64)
                } else {
                    conv.min
                };
                takes = vec![(conv.from, amount)];
                gives = vec![(conv.to, amount.saturating_mul(factor))];
            }
            if takes.is_empty() || !takes.iter().all(|&(id, n)| ctx.count(id) >= n) {
                return QuestOutcome::None;
            }
            let reward = if let Some(r) = &ex.reward {
                compute_rewards(ctx, Some(r), rng)
            } else {
                ComputedReward {
                    gives,
                    exp: 0,
                    sp: 0,
                }
            };
            let mut variables = ctx.variables.clone();
            if let Some(next_cond) = ex.next {
                variables.insert("cond".to_owned(), next_cond.to_string());
            }
            return QuestOutcome::ApplyStep {
                step: QuestStepSpec {
                    takes,
                    gives: reward.gives,
                    exp: reward.exp,
                    sp: reward.sp,
                    status: QuestStatus::Started,
                    variables,
                    beginner_received: None,
                },
                sound: None,
                html: Some(page(&def.name, "Your exchange is complete.")),
                retalk: false,
            };
        }
    }

    if let Some(st) = current {
        if st.cashout_event.as_deref() == Some(event) {
            let html = page(&def.name, "Your collected items have been paid for.");
            return match cashout_step(def, ctx, st, false, rng) {
                Some(step) => QuestOutcome::ApplyStep {
                    step,
                    sound: None,
                    html: Some(html),
                    retalk: false,
                },
                None => QuestOutcome::HtmlOnly { html },
            };
        }
        if event == "quit" && st.stage_type == StageType::Collect {
            let html = page(&def.name, "Your task has ended.");
            if st.quit_pays {
                return match cashout_step(def, ctx, st, true, rng) {
                    Some(step) => QuestOutcome::ApplyStep {
                        step,
                        sound: None,
                        html: Some(html),
                        retalk: false,
                    },
                    None => QuestOutcome::HtmlOnly { html },
                };
            }
            return QuestOutcome::Abort {
                step: build_abort_step(def, ctx),
                html: Some(html),
            };
        }
    }

    if event != "start" || ctx.is_started() || ctx.is_completed() || !allowed(def, ctx) {
        return QuestOutcome::None;
    }
    let mut variables = ctx.variables.clone();
    variables.insert("cond".to_owned(), "1".to_owned());
    let first_text = def
        .stages
        .first()
        .and_then(|s| s.text.clone())
        .unwrap_or_else(|| describe(def, def.stages.first(), names));
    QuestOutcome::ApplyStep {
        step: QuestStepSpec {
            takes: Vec::new(),
            gives: def.start_items.clone(),
            exp: 0,
            sp: 0,
            status: QuestStatus::Started,
            variables,
            beginner_received: None,
        },
        sound: Some("ItemSound.quest_accept"),
        html: Some(page(&def.name, &first_text)),
        retalk: false,
    }
}

pub fn on_talk(
    def: &DeclarativeQuestDef,
    ctx: &ActorContext,
    npc_id: i32,
    names: &impl NameLookup,
    rng: &mut impl FnMut() -> f64,
) -> QuestOutcome {
    let meta = compiled_meta(def);
    if !meta.npcs.contains(&npc_id) {
        return QuestOutcome::None;
    }
    if ctx.is_completed() {
        return QuestOutcome::HtmlOnly {
            html: page(&def.name, "You have already completed this quest."),
        };
    }
    if !ctx.is_started() {
        if npc_id != def.start_npc {
            return QuestOutcome::None;
        }
        if allowed(def, ctx) {
            return QuestOutcome::HtmlOnly {
                html: page(
                    &def.name,
                    &format!(r#"<a action="bypass -h quest {} start">Accept.</a>"#, def.id),
                ),
            };
        }
        if identity(def, ctx) && !holds_prerequisite(def, ctx) {
            let list: Vec<String> = def
                .required_any
                .iter()
                .map(|&id| names.item_name(id))
                .collect();
            return QuestOutcome::HtmlOnly {
                html: page(
                    &def.name,
                    &format!("You must first bring {}.", list.join(" or ")),
                ),
            };
        }
        return QuestOutcome::HtmlOnly {
            html: page(
                &def.name,
                &format!(
                    "This task requires level {} and the appropriate race or class.",
                    def.min_level
                ),
            ),
        };
    }

    let cond = ctx.get_int("cond");
    let Some(stage) = stage_for(def, cond) else {
        return QuestOutcome::None;
    };

    let offers: Vec<&ExchangeDef> = def
        .exchanges
        .iter()
        .filter(|e| e.npc == npc_id && e.cond == cond)
        .collect();
    let offer_html: String = offers
        .iter()
        .map(|e| {
            format!(
                r#"<a action="bypass -h quest {} {}">{}</a>"#,
                def.id, e.event, e.label
            )
        })
        .collect::<Vec<_>>()
        .join("<br>");
    if !offers.is_empty() && !(stage.cashout_event.is_some() && stage.npc == Some(npc_id)) {
        return QuestOutcome::HtmlOnly {
            html: page(&def.name, &offer_html),
        };
    }

    if stage.stage_type == StageType::Choice {
        let links: Vec<String> = stage
            .choices
            .iter()
            .filter(|c| c.npc == npc_id)
            .map(|c| {
                format!(
                    r#"<a action="bypass -h quest {} {}">{}</a>"#,
                    def.id, c.event, c.label
                )
            })
            .collect();
        let body = if links.is_empty() {
            "Consult the people involved in your task.".to_owned()
        } else {
            links.join("<br>")
        };
        return QuestOutcome::HtmlOnly {
            html: page(&def.name, &body),
        };
    }

    if stage.has_deliveries_field {
        let offer = stage
            .deliveries
            .iter()
            .find(|s| s.npc == npc_id && s.takes.iter().all(|&(item, n)| ctx.count(item) >= n));
        let Some(offer) = offer else {
            return QuestOutcome::HtmlOnly {
                html: page(&def.name, &describe(def, Some(stage), names)),
            };
        };
        if let Some(ev) = &offer.event {
            return QuestOutcome::HtmlOnly {
                html: page(
                    &def.name,
                    &format!(
                        r#"<a action="bypass -h quest {} {}">Deliver supplies.</a>"#,
                        def.id, ev
                    ),
                ),
            };
        }
        return run_deliver(
            def,
            ctx,
            stage,
            DeliverInput {
                takes: &offer.takes,
                gives: &offer.gives,
                consume_all: &offer.consume_all,
                once_reward: offer.once_reward.as_ref(),
            },
            names,
            rng,
        );
    }

    if stage.stage_type == StageType::Gather {
        let Some(source) = stage.sources.iter().find(|s| s.npc == npc_id) else {
            return QuestOutcome::HtmlOnly {
                html: page(&def.name, &describe(def, Some(stage), names)),
            };
        };
        if source.gives.iter().all(|&(item, n)| ctx.count(item) >= n) {
            return QuestOutcome::HtmlOnly {
                html: page(&def.name, "You already have that."),
            };
        }
        if source.takes.iter().any(|&(item, n)| ctx.count(item) < n) {
            return QuestOutcome::HtmlOnly {
                html: page(&def.name, &describe(def, Some(stage), names)),
            };
        }
        if let Some(ev) = &source.event {
            let label = source.label.as_deref().unwrap_or("Continue.");
            return QuestOutcome::HtmlOnly {
                html: page(
                    &def.name,
                    &format!(r#"<a action="bypass -h quest {} {}">{}</a>"#, def.id, ev, label),
                ),
            };
        }
        let outcome = run_gather(def, ctx, stage, source, names);
        return match outcome {
            QuestOutcome::None => QuestOutcome::HtmlOnly {
                html: page(&def.name, &describe(def, Some(stage), names)),
            },
            other => other,
        };
    }

    if stage.stage_type == StageType::KillCollect {
        let objs = stage.resolved_objectives();
        if objs.iter().all(|&(item, amount)| ctx.count(item) >= amount) {
            let mut variables = ctx.variables.clone();
            variables.insert("cond".to_owned(), cond.saturating_add(1).to_string());
            return QuestOutcome::ApplyStep {
                step: QuestStepSpec {
                    takes: Vec::new(),
                    gives: Vec::new(),
                    exp: 0,
                    sp: 0,
                    status: QuestStatus::Started,
                    variables,
                    beginner_received: None,
                },
                sound: None,
                html: None,
                retalk: true,
            };
        }
        let progress: Vec<String> = objs
            .iter()
            .map(|&(id, n)| format!("{}: {}/{}", names.item_name(id), ctx.count(id), n))
            .collect();
        return QuestOutcome::HtmlOnly {
            html: page(
                &def.name,
                &format!("{}<br>{}", describe(def, Some(stage), names), progress.join("<br>")),
            ),
        };
    }

    if let Some(rec) = &stage.recover {
        if npc_id == rec.npc && stage.takes.iter().any(|&(item, n)| ctx.count(item) < n) {
            if let Some(ev) = &rec.event {
                let label = rec.label.as_deref().unwrap_or("Continue.");
                return QuestOutcome::HtmlOnly {
                    html: page(
                        &def.name,
                        &format!(r#"<a action="bypass -h quest {} {}">{}</a>"#, def.id, ev, label),
                    ),
                };
            }
            let outcome = run_reissue(def, ctx, stage, names);
            return match outcome {
                QuestOutcome::None => QuestOutcome::HtmlOnly {
                    html: page(&def.name, &describe(def, Some(stage), names)),
                },
                other => other,
            };
        }
    }

    if stage.npc != Some(npc_id) {
        return QuestOutcome::HtmlOnly {
            html: page(
                &def.name,
                stage.text.as_deref().unwrap_or("Continue your task."),
            ),
        };
    }

    if let Some(ev) = &stage.event {
        return QuestOutcome::HtmlOnly {
            html: page(
                &def.name,
                &format!(r#"<a action="bypass -h quest {} {}">Continue.</a>"#, def.id, ev),
            ),
        };
    }

    if stage.stage_type == StageType::Collect {
        if let Some(ev) = &stage.cashout_event {
            return QuestOutcome::HtmlOnly {
                html: page(
                    &def.name,
                    &format!(
                        r#"{}<br><a action="bypass -h quest {} {}">Sell collected pieces.</a><br><a action="bypass -h quest {} quit">Finish this task.</a>"#,
                        offer_html, def.id, ev, def.id
                    ),
                ),
            };
        }
        let html = page(
            &def.name,
            &format!(
                r#"{}<br>Continue hunting, or <a action="bypass -h quest {} quit">end this task</a>."#,
                describe(def, Some(stage), names),
                def.id
            ),
        );
        return match cashout_step(def, ctx, stage, false, rng) {
            Some(step) => QuestOutcome::ApplyStep {
                step,
                sound: None,
                html: Some(html),
                retalk: false,
            },
            None => QuestOutcome::HtmlOnly { html },
        };
    }

    let outcome = run_deliver(
        def,
        ctx,
        stage,
        DeliverInput {
            takes: &stage.takes,
            gives: &stage.gives,
            consume_all: &stage.consume_all,
            once_reward: stage.once_reward.as_ref(),
        },
        names,
        rng,
    );
    match outcome {
        QuestOutcome::None => QuestOutcome::HtmlOnly {
            html: page(&def.name, "Bring all required quest items."),
        },
        other => other,
    }
}

/// Canonical quest drop roll predicate: a roll in `[0, 1)` succeeds iff `rng < chance`.
#[inline]
pub fn drop_roll_passes(rng: f64, chance: f64) -> bool {
    rng < chance
}

/// Outcome for one slot evaluated inside `pick_cascade_drop`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CascadeSlotOutcome {
    SkippedCap,
    MissedChance,
    Hit,
}

/// Evaluates a `cascade` drop list in order until the first slot passes both
/// its cap check and `drop_roll_passes`, returning the winning slot (if any)
/// along with the per-slot trace emitted by the evaluation.
pub fn pick_cascade_drop(
    specs: &[DropItemSpec],
    goals: &[(i32, i64)],
    ctx: &ActorContext,
    rng: &mut impl FnMut() -> f64,
) -> (Option<DropItemSpec>, Vec<(usize, CascadeSlotOutcome)>) {
    let mut trace = Vec::with_capacity(specs.len());
    for (idx, spec) in specs.iter().enumerate() {
        let cap = spec
            .cap
            .or_else(|| goals.iter().find(|&&(id, _)| id == spec.item).map(|&(_, n)| n))
            .unwrap_or(i64::MAX);
        if ctx.count(spec.item) >= cap {
            trace.push((idx, CascadeSlotOutcome::SkippedCap));
            continue;
        }
        if !drop_roll_passes(rng(), spec.chance) {
            trace.push((idx, CascadeSlotOutcome::MissedChance));
            continue;
        }
        trace.push((idx, CascadeSlotOutcome::Hit));
        return (Some(spec.clone()), trace);
    }
    (None, trace)
}

pub fn on_kill(
    def: &DeclarativeQuestDef,
    ctx: &ActorContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> QuestOutcome {
    if !ctx.is_started() {
        return QuestOutcome::None;
    }
    let cond = ctx.get_int("cond");
    let mut stage_opt = stage_for(def, cond);
    let mut carried = false;
    if !matches!(
        stage_opt.map(|s| s.stage_type),
        Some(StageType::KillCollect | StageType::Collect)
    ) {
        let prev = if cond >= 2 {
            def.stages.get((cond - 2) as usize)
        } else {
            None
        };
        let Some(prev_stage) = prev else {
            return QuestOutcome::None;
        };
        if !prev_stage.keep_dropping
            || !matches!(
                prev_stage.stage_type,
                StageType::KillCollect | StageType::Collect
            )
        {
            return QuestOutcome::None;
        }
        stage_opt = Some(prev_stage);
        carried = true;
    }

    let Some(stage) = stage_opt else {
        return QuestOutcome::None;
    };
    let Some(drop) = stage.drops.iter().find(|d| d.npc == npc_id) else {
        return QuestOutcome::None;
    };

    let goals = stage.resolved_objectives();

    if !drop.cascade.is_empty() {
        let (picked, _trace) = pick_cascade_drop(&drop.cascade, &goals, ctx, rng);
        if let Some(spec) = picked {
            let done = !carried
                && !goals.is_empty()
                && goals.iter().all(|&(id, amount)| {
                    ctx.count(id)
                        .saturating_add(if id == spec.item { 1 } else { 0 })
                        >= amount
                });
            let mut variables = ctx.variables.clone();
            variables.insert(
                "cond".to_owned(),
                cond.saturating_add(if done { 1 } else { 0 }).to_string(),
            );
            return QuestOutcome::ApplyStep {
                step: QuestStepSpec {
                    takes: Vec::new(),
                    gives: vec![(spec.item, 1)],
                    exp: 0,
                    sp: 0,
                    status: QuestStatus::Started,
                    variables,
                    beginner_received: None,
                },
                sound: Some(if done {
                    "ItemSound.quest_middle"
                } else {
                    "ItemSound.quest_itemget"
                }),
                html: None,
                retalk: false,
            };
        }
        return QuestOutcome::None;
    }

    if !drop.items.is_empty() {
        let mut gives = Vec::new();
        for spec in &drop.items {
            let cap = spec
                .cap
                .or_else(|| goals.iter().find(|&&(id, _)| id == spec.item).map(|&(_, n)| n))
                .unwrap_or(i64::MAX);
            if ctx.count(spec.item) >= cap {
                continue;
            }
            if !drop_roll_passes(rng(), spec.chance) {
                continue;
            }
            gives.push((spec.item, 1));
        }
        if gives.is_empty() {
            return QuestOutcome::None;
        }
        let done = !carried
            && !goals.is_empty()
            && goals.iter().all(|&(id, amount)| {
                let inc = gives.iter().filter(|&&(item, _)| item == id).count() as i64;
                ctx.count(id).saturating_add(inc) >= amount
            });
        let mut variables = ctx.variables.clone();
        variables.insert(
            "cond".to_owned(),
            cond.saturating_add(if done { 1 } else { 0 }).to_string(),
        );
        return QuestOutcome::ApplyStep {
            step: QuestStepSpec {
                takes: Vec::new(),
                gives,
                exp: 0,
                sp: 0,
                status: QuestStatus::Started,
                variables,
                beginner_received: None,
            },
            sound: Some(if done {
                "ItemSound.quest_middle"
            } else {
                "ItemSound.quest_itemget"
            }),
            html: None,
            retalk: false,
        };
    }

    let mut item = drop.item.or(stage.item);
    if !drop.outcomes.is_empty() {
        let mut roll = rng();
        let mut picked = None;
        for o in &drop.outcomes {
            roll -= o.chance;
            if roll < 0.0 {
                picked = Some(o.item);
                break;
            }
        }
        match picked {
            Some(i) => item = Some(i),
            None => return QuestOutcome::None,
        }
    }
    let Some(item_id) = item else {
        return QuestOutcome::None;
    };

    let cap = drop
        .cap
        .or_else(|| goals.iter().find(|&&(id, _)| id == item_id).map(|&(_, n)| n))
        .unwrap_or(i64::MAX);
    let drop_chance = drop.chance.unwrap_or(0.0);
    if ctx.count(item_id) >= cap || !drop_roll_passes(rng(), drop_chance) {
        return QuestOutcome::None;
    }

    let mut amount = drop.amount.unwrap_or(1);
    if !drop.amounts.is_empty() {
        let mut roll = rng();
        let mut picked = drop.amounts.last().map(|a| a.amount).unwrap_or(amount);
        for a in &drop.amounts {
            roll -= a.chance;
            if roll < 0.0 {
                picked = a.amount;
                break;
            }
        }
        amount = picked;
    }
    amount = amount.min(cap.saturating_sub(ctx.count(item_id)));

    let complete = !carried
        && !goals.is_empty()
        && goals.iter().all(|&(id, n)| {
            ctx.count(id)
                .saturating_add(if id == item_id { amount } else { 0 })
                >= n
        });

    let mut gives = vec![(item_id, amount)];
    for sd in &stage.side_drops {
        if drop_roll_passes(rng(), sd.chance) {
            gives.push((sd.item, 1));
        }
    }

    let mut next_cond = cond.saturating_add(if complete { 1 } else { 0 });
    let mut takes = Vec::new();
    for rule in &stage.transforms {
        let incoming: i64 = gives
            .iter()
            .filter(|&&(id, _)| id == rule.from)
            .map(|&(_, n)| n)
            .fold(0i64, i64::saturating_add);
        let held = ctx.count(rule.from);
        let combined = held.saturating_add(incoming);
        if incoming > 0 && combined >= rule.count {
            if held > 0 {
                takes.push((rule.from, held));
            }
            gives.retain(|&(id, _)| id != rule.from);
            if !rule.consume_all && combined > rule.count {
                gives.push((rule.from, combined.saturating_sub(rule.count)));
            }
            gives.push((rule.to, rule.amount.unwrap_or(1)));
            if let Some(n) = rule.next {
                next_cond = n;
            }
        }
    }

    let mut variables = ctx.variables.clone();
    variables.insert("cond".to_owned(), next_cond.to_string());
    QuestOutcome::ApplyStep {
        step: QuestStepSpec {
            takes,
            gives,
            exp: 0,
            sp: 0,
            status: QuestStatus::Started,
            variables,
            beginner_received: None,
        },
        sound: Some(if complete {
            "ItemSound.quest_middle"
        } else {
            "ItemSound.quest_itemget"
        }),
        html: None,
        retalk: false,
    }
}

/// Collects all item IDs and NPC IDs referenced by `def` for fast name-table population.
pub fn referenced_ids(def: &DeclarativeQuestDef) -> (Vec<i32>, Vec<i32>) {
    let mut items_set = HashSet::new();
    let mut npcs_set = HashSet::new();
    let meta = compiled_meta(def);
    for id in meta.npcs {
        npcs_set.insert(id);
    }
    for id in meta.kill_npcs {
        npcs_set.insert(id);
    }
    for id in meta.quest_item_ids {
        items_set.insert(id);
    }
    for &id in &def.required_any {
        items_set.insert(id);
    }
    for s in &def.stages {
        for &(id, _) in &s.objectives {
            items_set.insert(id);
        }
        for &(id, _) in &s.takes {
            items_set.insert(id);
        }
        for &(id, _) in &s.gives {
            items_set.insert(id);
        }
    }
    let mut items: Vec<i32> = items_set.into_iter().collect();
    let mut npcs: Vec<i32> = npcs_set.into_iter().collect();
    items.sort_unstable();
    npcs.sort_unstable();
    (items, npcs)
}

// =========================================================================
// JSON Parsing & Serialization (zero external dependencies)
// =========================================================================

fn parse_pairs(val: &JsonValue, err_msg: &str) -> Result<Vec<(i32, i64)>, String> {
    let arr = val.as_array().ok_or_else(|| err_msg.to_owned())?;
    let mut out = Vec::with_capacity(arr.len());
    for row in arr {
        let pair = row.as_array().ok_or_else(|| err_msg.to_owned())?;
        if pair.len() < 2 {
            return Err(err_msg.to_owned());
        }
        let a = pair[0].as_i32_exact().ok_or_else(|| err_msg.to_owned())?;
        let b = pair[1].as_i64_exact().ok_or_else(|| err_msg.to_owned())?;
        out.push((a, b));
    }
    Ok(out)
}

fn parse_i32_vec(val: &JsonValue, err_msg: &str) -> Result<Vec<i32>, String> {
    let arr = val.as_array().ok_or_else(|| err_msg.to_owned())?;
    let mut out = Vec::with_capacity(arr.len());
    for item in arr {
        out.push(item.as_i32_exact().ok_or_else(|| err_msg.to_owned())?);
    }
    Ok(out)
}

fn parse_reward(val: &JsonValue) -> Result<RewardDef, String> {
    let mut r = RewardDef::default();
    if let Some(items) = val.get_non_null("items") {
        r.items = parse_pairs(items, "Invalid quest reward items")?;
    }
    if let Some(adena) = val.get_non_null("adena") {
        r.adena = adena.as_i64_exact().unwrap_or(0);
    }
    if let Some(per) = val.get_non_null("perItemAdena") {
        r.per_item_adena = parse_pairs(per, "Invalid quest perItemAdena")?;
    }
    if let Some(exp) = val.get_non_null("exp") {
        r.exp = exp.as_i64_exact().unwrap_or(0);
    }
    if let Some(sp) = val.get_non_null("sp") {
        r.sp = sp.as_i64_exact().unwrap_or(0);
    }
    if let Some(choices) = val.get_non_null("choices").and_then(JsonValue::as_array) {
        for c in choices {
            let weight = c.get("weight").and_then(JsonValue::as_f64).unwrap_or(0.0);
            let items = match c.get_non_null("items") {
                Some(v) => parse_pairs(v, "Invalid choice reward items")?,
                None => Vec::new(),
            };
            let adena = c.get("adena").and_then(JsonValue::as_i64_exact).unwrap_or(0);
            let per_item_adena = match c.get_non_null("perItemAdena") {
                Some(v) => parse_pairs(v, "Invalid choice perItemAdena")?,
                None => Vec::new(),
            };
            let exp = c.get("exp").and_then(JsonValue::as_i64_exact).unwrap_or(0);
            let sp = c.get("sp").and_then(JsonValue::as_i64_exact).unwrap_or(0);
            r.choices.push(RewardChoice {
                weight,
                items,
                adena,
                per_item_adena,
                exp,
                sp,
            });
        }
    }
    if let Some(if_owned) = val.get_non_null("ifOwned") {
        let item = if_owned
            .get("item")
            .and_then(JsonValue::as_i32_exact)
            .ok_or_else(|| "Invalid reward ifOwned".to_owned())?;
        let yes = parse_reward(
            if_owned
                .get_non_null("yes")
                .ok_or_else(|| "Invalid reward ifOwned".to_owned())?,
        )?;
        let no = parse_reward(
            if_owned
                .get_non_null("no")
                .ok_or_else(|| "Invalid reward ifOwned".to_owned())?,
        )?;
        r.if_owned = Some(ConditionalReward {
            item,
            yes: Box::new(yes),
            no: Box::new(no),
        });
    }
    Ok(r)
}

fn parse_once_reward(val: &JsonValue) -> Result<OnceReward, String> {
    let key = val
        .get("key")
        .and_then(JsonValue::as_str)
        .ok_or_else(|| "Invalid onceReward".to_owned())?
        .to_owned();
    let items = match val.get_non_null("items") {
        Some(v) => parse_pairs(v, "Invalid onceReward items")?,
        None => Vec::new(),
    };
    Ok(OnceReward { key, items })
}

fn parse_drop_specs(val: &JsonValue) -> Result<Vec<DropItemSpec>, String> {
    let arr = val
        .as_array()
        .ok_or_else(|| "Unresolved quest drop".to_owned())?;
    if arr.is_empty() {
        return Err("Unresolved quest drop".to_owned());
    }
    let mut out = Vec::with_capacity(arr.len());
    for spec in arr {
        let item = spec
            .get("item")
            .and_then(JsonValue::as_i32_exact)
            .ok_or_else(|| "Unresolved quest drop".to_owned())?;
        let chance = spec
            .get("chance")
            .and_then(JsonValue::as_f64)
            .ok_or_else(|| "Unresolved quest drop".to_owned())?;
        let cap = spec.get("cap").and_then(JsonValue::as_i64_exact);
        out.push(DropItemSpec { item, chance, cap });
    }
    Ok(out)
}

pub fn parse_definition_json(raw: &str) -> Result<DeclarativeQuestDef, String> {
    let root = parse_json(raw).map_err(|_| "Invalid quest definition".to_owned())?;
    let id = root
        .get("id")
        .and_then(JsonValue::as_i32_exact)
        .ok_or_else(|| "Invalid quest definition".to_owned())?;
    let name = root
        .get("name")
        .and_then(JsonValue::as_str)
        .filter(|s| !s.is_empty())
        .ok_or_else(|| "Invalid quest definition".to_owned())?
        .to_owned();
    let start_npc = root
        .get("startNpc")
        .and_then(JsonValue::as_i32_exact)
        .ok_or_else(|| "Invalid quest definition".to_owned())?;
    let stages_arr = root
        .get("stages")
        .and_then(JsonValue::as_array)
        .filter(|a| !a.is_empty())
        .ok_or_else(|| "Invalid quest definition".to_owned())?;

    let min_level = root
        .get("minLevel")
        .and_then(JsonValue::as_i32_exact)
        .unwrap_or(1);
    let quit_npc = root.get("quitNpc").and_then(JsonValue::as_i32_exact);
    let repeatable = root
        .get("repeatable")
        .and_then(JsonValue::as_bool)
        .unwrap_or(false);
    let race = root.get("race").and_then(JsonValue::as_i32_exact);
    let races = match root.get_non_null("races") {
        Some(v) => parse_i32_vec(v, "Invalid quest races")?,
        None => Vec::new(),
    };
    let classes = match root.get_non_null("classes") {
        Some(v) => parse_i32_vec(v, "Invalid quest classes")?,
        None => Vec::new(),
    };
    let required_any = match root.get_non_null("requiredAny") {
        Some(v) => parse_i32_vec(v, "Invalid quest requiredAny")?,
        None => Vec::new(),
    };
    let start_items = match root.get_non_null("startItems") {
        Some(v) => parse_pairs(v, "Invalid quest startItems")?,
        None => Vec::new(),
    };
    let quest_items = match root.get_non_null("questItems") {
        Some(v) => parse_i32_vec(v, "Invalid questItems")?,
        None => Vec::new(),
    };
    let beginner_reward = root.get_non_null("beginnerReward").map(|br| BeginnerRewardSpec {
        threshold: br
            .get("threshold")
            .and_then(JsonValue::as_i32_exact)
            .unwrap_or(1),
        soulshots: br
            .get("soulshots")
            .and_then(JsonValue::as_i32_exact)
            .unwrap_or(0),
        spiritshots: br
            .get("spiritshots")
            .and_then(JsonValue::as_i32_exact)
            .unwrap_or(0),
        orc_uses_soulshots: br
            .get("orcUsesSoulshots")
            .and_then(JsonValue::as_bool)
            .unwrap_or(false),
        receipt_key: br
            .get("receiptKey")
            .and_then(JsonValue::as_str)
            .map(str::to_owned),
    });

    let mut stages = Vec::with_capacity(stages_arr.len());
    for st in stages_arr {
        let type_str = st
            .get("type")
            .and_then(JsonValue::as_str)
            .unwrap_or("undefined");
        let stage_type = StageType::parse(type_str)
            .ok_or_else(|| format!("Unsupported quest stage {type_str}"))?;
        let mut s = StageDef::empty(stage_type);
        s.npc = st.get("npc").and_then(JsonValue::as_i32_exact);
        s.event = st.get("event").and_then(JsonValue::as_str).map(str::to_owned);
        s.text = st.get("text").and_then(JsonValue::as_str).map(str::to_owned);
        s.item = st.get("item").and_then(JsonValue::as_i32_exact);
        s.count = st.get("count").and_then(JsonValue::as_i64_exact);
        if let Some(objs) = st.get_non_null("objectives") {
            let err = if stage_type == StageType::KillCollect {
                "Unresolved collection mechanic"
            } else if stage_type == StageType::Gather {
                "Unresolved gather set"
            } else {
                "Unresolved delivery set"
            };
            s.objectives = parse_pairs(objs, err)?;
        }
        if let Some(takes) = st.get_non_null("takes") {
            s.takes = parse_pairs(takes, "Invalid stage takes")?;
        }
        if let Some(gives) = st.get_non_null("gives") {
            s.gives = parse_pairs(gives, "Invalid stage gives")?;
        }
        if let Some(ca) = st.get_non_null("consumeAll") {
            s.consume_all = parse_i32_vec(ca, "Invalid consumeAll")?;
        }
        if let Some(or) = st.get_non_null("onceReward") {
            s.once_reward = Some(parse_once_reward(or)?);
        }
        if let Some(drops) = st.get_non_null("drops").and_then(JsonValue::as_array) {
            for d in drops {
                let npc = d
                    .get("npc")
                    .and_then(JsonValue::as_i32_exact)
                    .ok_or_else(|| "Unresolved quest drop".to_owned())?;
                let items = match d.get_non_null("items") {
                    Some(v) => parse_drop_specs(v)?,
                    None => Vec::new(),
                };
                let cascade = match d.get_non_null("cascade") {
                    Some(v) => parse_drop_specs(v)?,
                    None => Vec::new(),
                };
                let mut outcomes = Vec::new();
                if let Some(arr) = d.get_non_null("outcomes").and_then(JsonValue::as_array) {
                    for o in arr {
                        let o_item = o
                            .get("item")
                            .and_then(JsonValue::as_i32_exact)
                            .ok_or_else(|| "Unresolved quest drop".to_owned())?;
                        let o_ch = o
                            .get("chance")
                            .and_then(JsonValue::as_f64)
                            .ok_or_else(|| "Unresolved quest drop".to_owned())?;
                        outcomes.push(DropOutcome {
                            item: o_item,
                            chance: o_ch,
                        });
                    }
                }
                let mut amounts = Vec::new();
                if let Some(arr) = d.get_non_null("amounts").and_then(JsonValue::as_array) {
                    for a in arr {
                        let amt = a
                            .get("amount")
                            .and_then(JsonValue::as_i64_exact)
                            .ok_or_else(|| "Unresolved quest drop".to_owned())?;
                        let ch = a
                            .get("chance")
                            .and_then(JsonValue::as_f64)
                            .ok_or_else(|| "Unresolved quest drop".to_owned())?;
                        amounts.push(DropAmount {
                            amount: amt,
                            chance: ch,
                        });
                    }
                }
                s.drops.push(DropDef {
                    npc,
                    item: d.get("item").and_then(JsonValue::as_i32_exact),
                    chance: d.get("chance").and_then(JsonValue::as_f64),
                    cap: d.get("cap").and_then(JsonValue::as_i64_exact),
                    amount: d.get("amount").and_then(JsonValue::as_i64_exact),
                    amounts,
                    outcomes,
                    items,
                    cascade,
                });
            }
        }
        if let Some(sds) = st.get_non_null("sideDrops").and_then(JsonValue::as_array) {
            for sd in sds {
                if let (Some(item), Some(chance)) = (
                    sd.get("item").and_then(JsonValue::as_i32_exact),
                    sd.get("chance").and_then(JsonValue::as_f64),
                ) {
                    s.side_drops.push(SideDrop { item, chance });
                }
            }
        }
        if let Some(trs) = st.get_non_null("transforms").and_then(JsonValue::as_array) {
            for t in trs {
                if let (Some(from), Some(count), Some(to)) = (
                    t.get("from").and_then(JsonValue::as_i32_exact),
                    t.get("count").and_then(JsonValue::as_i64_exact),
                    t.get("to").and_then(JsonValue::as_i32_exact),
                ) {
                    s.transforms.push(TransformRule {
                        from,
                        count,
                        to,
                        amount: t.get("amount").and_then(JsonValue::as_i64_exact),
                        consume_all: t
                            .get("consumeAll")
                            .and_then(JsonValue::as_bool)
                            .unwrap_or(false),
                        next: t.get("next").and_then(JsonValue::as_i32_exact),
                    });
                }
            }
        }
        s.keep_dropping = st
            .get("keepDropping")
            .and_then(JsonValue::as_bool)
            .unwrap_or(false);
        if let Some(prices) = st.get_non_null("prices") {
            s.prices = parse_pairs(prices, "Unresolved bounty mechanic")?;
        }
        s.bonus_at = st.get("bonusAt").and_then(JsonValue::as_i64_exact);
        if let Some(bi) = st.get_non_null("bonusItems") {
            s.bonus_items = parse_i32_vec(bi, "Invalid bonusItems")?;
        }
        s.bonus_adena = st
            .get("bonusAdena")
            .and_then(JsonValue::as_i64_exact)
            .unwrap_or(0);
        if let Some(bonuses) = st.get_non_null("bonuses").and_then(JsonValue::as_array) {
            for b in bonuses {
                let items = match b.get_non_null("items") {
                    Some(v) => parse_i32_vec(v, "Invalid bonus items")?,
                    None => Vec::new(),
                };
                let at = b.get("at").and_then(JsonValue::as_i64_exact).unwrap_or(0);
                let adena = b.get("adena").and_then(JsonValue::as_i64_exact).unwrap_or(0);
                let give = match b.get_non_null("give") {
                    Some(v) => parse_pairs(v, "Invalid bonus give")?,
                    None => Vec::new(),
                };
                let only_if_missing = b
                    .get("onlyIfMissing")
                    .and_then(JsonValue::as_bool)
                    .unwrap_or(false);
                let and = if let Some(a) = b.get_non_null("and") {
                    Some(BonusAnd {
                        items: match a.get_non_null("items") {
                            Some(v) => parse_i32_vec(v, "Invalid bonus and.items")?,
                            None => Vec::new(),
                        },
                        at: a.get("at").and_then(JsonValue::as_i64_exact).unwrap_or(0),
                    })
                } else {
                    None
                };
                s.bonuses.push(BonusRule {
                    items,
                    at,
                    adena,
                    give,
                    only_if_missing,
                    and,
                });
            }
        }
        if let Some(obs) = st.get_non_null("ownedBonuses").and_then(JsonValue::as_array) {
            for ob in obs {
                if let (Some(item), Some(adena)) = (
                    ob.get("item").and_then(JsonValue::as_i32_exact),
                    ob.get("adena").and_then(JsonValue::as_i64_exact),
                ) {
                    s.owned_bonuses.push(OwnedBonus { item, adena });
                }
            }
        }
        if let Some(extras) = st.get_non_null("handInExtras").and_then(JsonValue::as_array) {
            for ex in extras {
                if let (Some(item), Some(adena)) = (
                    ex.get("item").and_then(JsonValue::as_i32_exact),
                    ex.get("adena").and_then(JsonValue::as_i64_exact),
                ) {
                    s.hand_in_extras.push(HandInExtra {
                        item,
                        adena,
                        next: ex.get("next").and_then(JsonValue::as_i32_exact),
                    });
                }
            }
        }
        s.cashout_event = st
            .get("cashoutEvent")
            .and_then(JsonValue::as_str)
            .map(str::to_owned);
        s.quit_pays = st
            .get("quitPays")
            .and_then(JsonValue::as_bool)
            .unwrap_or(false);
        if let Some(choices) = st.get_non_null("choices").and_then(JsonValue::as_array) {
            for c in choices {
                let npc = c
                    .get("npc")
                    .and_then(JsonValue::as_i32_exact)
                    .ok_or_else(|| "Unresolved quest choice".to_owned())?;
                let event = c
                    .get("event")
                    .and_then(JsonValue::as_str)
                    .unwrap_or("")
                    .to_owned();
                let label = c
                    .get("label")
                    .and_then(JsonValue::as_str)
                    .unwrap_or("")
                    .to_owned();
                let takes = match c.get_non_null("takes") {
                    Some(v) => parse_pairs(v, "Unresolved quest choice")?,
                    None => Vec::new(),
                };
                let next = c.get("next").and_then(JsonValue::as_i32_exact);
                let finish = c.get("finish").and_then(JsonValue::as_bool).unwrap_or(false);
                let reward = match c.get_non_null("reward") {
                    Some(v) => Some(parse_reward(v)?),
                    None => None,
                };
                s.choices.push(ChoiceOption {
                    npc,
                    event,
                    label,
                    takes,
                    next,
                    finish,
                    reward,
                });
            }
        }
        if let Some(dels_val) = st.get_non_null("deliveries") {
            s.has_deliveries_field = true;
            let dels = dels_val
                .as_array()
                .ok_or_else(|| "Unresolved delivery set".to_owned())?;
            for d in dels {
                let npc = d
                    .get("npc")
                    .and_then(JsonValue::as_i32_exact)
                    .ok_or_else(|| "Unresolved delivery set".to_owned())?;
                let takes = match d.get_non_null("takes") {
                    Some(v) => parse_pairs(v, "Unresolved delivery set")?,
                    None => Vec::new(),
                };
                let gives = match d.get_non_null("gives") {
                    Some(v) => parse_pairs(v, "Unresolved delivery set")?,
                    None => Vec::new(),
                };
                let consume_all = match d.get_non_null("consumeAll") {
                    Some(v) => parse_i32_vec(v, "Unresolved delivery set")?,
                    None => Vec::new(),
                };
                let once_reward = match d.get_non_null("onceReward") {
                    Some(v) => Some(parse_once_reward(v)?),
                    None => None,
                };
                s.deliveries.push(DeliveryOffer {
                    npc,
                    event: d.get("event").and_then(JsonValue::as_str).map(str::to_owned),
                    takes,
                    gives,
                    consume_all,
                    once_reward,
                });
            }
        }
        if let Some(srcs) = st.get_non_null("sources").and_then(JsonValue::as_array) {
            for src in srcs {
                let npc = src
                    .get("npc")
                    .and_then(JsonValue::as_i32_exact)
                    .ok_or_else(|| "Unresolved gather set".to_owned())?;
                let takes = match src.get_non_null("takes") {
                    Some(v) => parse_pairs(v, "Unresolved gather set")?,
                    None => Vec::new(),
                };
                let gives = match src.get_non_null("gives") {
                    Some(v) => parse_pairs(v, "Unresolved gather set")?,
                    None => Vec::new(),
                };
                s.sources.push(GatherSource {
                    npc,
                    event: src
                        .get("event")
                        .and_then(JsonValue::as_str)
                        .map(str::to_owned),
                    label: src
                        .get("label")
                        .and_then(JsonValue::as_str)
                        .map(str::to_owned),
                    takes,
                    gives,
                });
            }
        }
        if let Some(rec) = st.get_non_null("recover") {
            let npc = rec
                .get("npc")
                .and_then(JsonValue::as_i32_exact)
                .ok_or_else(|| "Invalid recover".to_owned())?;
            let gives = match rec.get_non_null("gives") {
                Some(v) => parse_pairs(v, "Invalid recover gives")?,
                None => Vec::new(),
            };
            s.recover = Some(RecoveryDef {
                npc,
                event: rec
                    .get("event")
                    .and_then(JsonValue::as_str)
                    .map(str::to_owned),
                label: rec
                    .get("label")
                    .and_then(JsonValue::as_str)
                    .map(str::to_owned),
                gives,
            });
        }
        stages.push(s);
    }

    let mut exchanges = Vec::new();
    if let Some(arr) = root.get_non_null("exchanges").and_then(JsonValue::as_array) {
        for e in arr {
            let npc = e
                .get("npc")
                .and_then(JsonValue::as_i32_exact)
                .ok_or_else(|| "Invalid exchange".to_owned())?;
            let event = e
                .get("event")
                .and_then(JsonValue::as_str)
                .unwrap_or("")
                .to_owned();
            let cond = e.get("cond").and_then(JsonValue::as_i32_exact).unwrap_or(0);
            let label = e
                .get("label")
                .and_then(JsonValue::as_str)
                .unwrap_or("")
                .to_owned();
            let next = e.get("next").and_then(JsonValue::as_i32_exact);
            let has_takes_field = e.get_non_null("takes").is_some();
            let takes = match e.get_non_null("takes") {
                Some(v) => parse_pairs(v, "Invalid exchange takes")?,
                None => Vec::new(),
            };
            let consume_all = match e.get_non_null("consumeAll") {
                Some(v) => parse_i32_vec(v, "Invalid exchange consumeAll")?,
                None => Vec::new(),
            };
            let gives = match e.get_non_null("gives") {
                Some(v) => parse_pairs(v, "Invalid exchange gives")?,
                None => Vec::new(),
            };
            let convert_all = e.get_non_null("convertAll").map(|ca| ConvertAllDef {
                from: ca.get("from").and_then(JsonValue::as_i32_exact).unwrap_or(0),
                to: ca.get("to").and_then(JsonValue::as_i32_exact).unwrap_or(0),
                min: ca.get("min").and_then(JsonValue::as_i64_exact).unwrap_or(1),
                max: ca.get("max").and_then(JsonValue::as_i64_exact).unwrap_or(1),
            });
            let reward = match e.get_non_null("reward") {
                Some(v) => Some(parse_reward(v)?),
                None => None,
            };
            exchanges.push(ExchangeDef {
                npc,
                event,
                cond,
                label,
                next,
                takes,
                has_takes_field,
                consume_all,
                gives,
                convert_all,
                reward,
            });
        }
    }

    let reward = match root.get_non_null("reward") {
        Some(v) => Some(parse_reward(v)?),
        None => None,
    };

    let def = DeclarativeQuestDef {
        id,
        name,
        min_level,
        start_npc,
        quit_npc,
        repeatable,
        race,
        races,
        classes,
        required_any,
        start_items,
        quest_items,
        beginner_reward,
        stages,
        exchanges,
        reward,
    };
    validate(&def)?;
    Ok(def)
}

fn pairs_to_json(pairs: &[(i32, i64)]) -> JsonValue {
    JsonValue::Array(
        pairs
            .iter()
            .map(|&(a, b)| {
                JsonValue::Array(vec![
                    JsonValue::Number(a as f64),
                    JsonValue::Number(b as f64),
                ])
            })
            .collect(),
    )
}

fn i32s_to_json(vals: &[i32]) -> JsonValue {
    JsonValue::Array(vals.iter().map(|&v| JsonValue::Number(v as f64)).collect())
}

fn once_reward_to_json(once: &OnceReward) -> JsonValue {
    let mut obj = vec![("key".to_owned(), JsonValue::String(once.key.clone()))];
    if !once.items.is_empty() {
        obj.push(("items".to_owned(), pairs_to_json(&once.items)));
    }
    JsonValue::Object(obj)
}

fn drop_specs_to_json(specs: &[DropItemSpec]) -> JsonValue {
    JsonValue::Array(
        specs
            .iter()
            .map(|spec| {
                let mut o = vec![
                    ("item".to_owned(), JsonValue::Number(spec.item as f64)),
                    ("chance".to_owned(), JsonValue::Number(spec.chance)),
                ];
                if let Some(cap) = spec.cap {
                    o.push(("cap".to_owned(), JsonValue::Number(cap as f64)));
                }
                JsonValue::Object(o)
            })
            .collect(),
    )
}

fn reward_to_json(r: &RewardDef) -> JsonValue {
    let mut obj = Vec::new();
    if !r.items.is_empty() {
        obj.push(("items".to_owned(), pairs_to_json(&r.items)));
    }
    if r.adena != 0 {
        obj.push(("adena".to_owned(), JsonValue::Number(r.adena as f64)));
    }
    if !r.per_item_adena.is_empty() {
        obj.push((
            "perItemAdena".to_owned(),
            pairs_to_json(&r.per_item_adena),
        ));
    }
    if r.exp != 0 {
        obj.push(("exp".to_owned(), JsonValue::Number(r.exp as f64)));
    }
    if r.sp != 0 {
        obj.push(("sp".to_owned(), JsonValue::Number(r.sp as f64)));
    }
    if !r.choices.is_empty() {
        let choices = r
            .choices
            .iter()
            .map(|c| {
                let mut co = vec![("weight".to_owned(), JsonValue::Number(c.weight))];
                if !c.items.is_empty() || (c.adena == 0 && c.per_item_adena.is_empty()) {
                    co.push(("items".to_owned(), pairs_to_json(&c.items)));
                }
                if c.adena != 0 {
                    co.push(("adena".to_owned(), JsonValue::Number(c.adena as f64)));
                }
                if !c.per_item_adena.is_empty() {
                    co.push((
                        "perItemAdena".to_owned(),
                        pairs_to_json(&c.per_item_adena),
                    ));
                }
                if c.exp != 0 {
                    co.push(("exp".to_owned(), JsonValue::Number(c.exp as f64)));
                }
                if c.sp != 0 {
                    co.push(("sp".to_owned(), JsonValue::Number(c.sp as f64)));
                }
                JsonValue::Object(co)
            })
            .collect();
        obj.push(("choices".to_owned(), JsonValue::Array(choices)));
    }
    if let Some(cond) = &r.if_owned {
        obj.push((
            "ifOwned".to_owned(),
            JsonValue::Object(vec![
                ("item".to_owned(), JsonValue::Number(cond.item as f64)),
                ("yes".to_owned(), reward_to_json(&cond.yes)),
                ("no".to_owned(), reward_to_json(&cond.no)),
            ]),
        ));
    }
    JsonValue::Object(obj)
}

pub fn definition_to_json(def: &DeclarativeQuestDef) -> JsonValue {
    let mut obj = vec![
        ("id".to_owned(), JsonValue::Number(def.id as f64)),
        ("name".to_owned(), JsonValue::String(def.name.clone())),
        (
            "minLevel".to_owned(),
            JsonValue::Number(def.min_level as f64),
        ),
        (
            "startNpc".to_owned(),
            JsonValue::Number(def.start_npc as f64),
        ),
    ];
    if let Some(q) = def.quit_npc {
        obj.push(("quitNpc".to_owned(), JsonValue::Number(q as f64)));
    }
    if def.repeatable {
        obj.push(("repeatable".to_owned(), JsonValue::Bool(true)));
    }
    if let Some(r) = def.race {
        obj.push(("race".to_owned(), JsonValue::Number(r as f64)));
    }
    if !def.races.is_empty() {
        obj.push(("races".to_owned(), i32s_to_json(&def.races)));
    }
    if !def.classes.is_empty() {
        obj.push(("classes".to_owned(), i32s_to_json(&def.classes)));
    }
    if !def.required_any.is_empty() {
        obj.push(("requiredAny".to_owned(), i32s_to_json(&def.required_any)));
    }
    if !def.start_items.is_empty() {
        obj.push(("startItems".to_owned(), pairs_to_json(&def.start_items)));
    }
    if !def.quest_items.is_empty() {
        obj.push(("questItems".to_owned(), i32s_to_json(&def.quest_items)));
    }
    if let Some(br) = &def.beginner_reward {
        let mut bo = vec![
            ("threshold".to_owned(), JsonValue::Number(br.threshold as f64)),
            ("soulshots".to_owned(), JsonValue::Number(br.soulshots as f64)),
            (
                "spiritshots".to_owned(),
                JsonValue::Number(br.spiritshots as f64),
            ),
        ];
        if br.orc_uses_soulshots {
            bo.push(("orcUsesSoulshots".to_owned(), JsonValue::Bool(true)));
        }
        if let Some(k) = &br.receipt_key {
            bo.push(("receiptKey".to_owned(), JsonValue::String(k.clone())));
        }
        obj.push(("beginnerReward".to_owned(), JsonValue::Object(bo)));
    }

    let stages_json: Vec<JsonValue> = def
        .stages
        .iter()
        .map(|s| {
            let mut so = vec![(
                "type".to_owned(),
                JsonValue::String(s.stage_type.as_str().to_owned()),
            )];
            if let Some(npc) = s.npc {
                so.push(("npc".to_owned(), JsonValue::Number(npc as f64)));
            }
            if let Some(ev) = &s.event {
                so.push(("event".to_owned(), JsonValue::String(ev.clone())));
            }
            if let Some(txt) = &s.text {
                so.push(("text".to_owned(), JsonValue::String(txt.clone())));
            }
            if let Some(item) = s.item {
                so.push(("item".to_owned(), JsonValue::Number(item as f64)));
            }
            if let Some(count) = s.count {
                so.push(("count".to_owned(), JsonValue::Number(count as f64)));
            }
            if !s.objectives.is_empty() {
                so.push(("objectives".to_owned(), pairs_to_json(&s.objectives)));
            }
            if !s.takes.is_empty() {
                so.push(("takes".to_owned(), pairs_to_json(&s.takes)));
            }
            if !s.gives.is_empty() {
                so.push(("gives".to_owned(), pairs_to_json(&s.gives)));
            }
            if !s.consume_all.is_empty() {
                so.push(("consumeAll".to_owned(), i32s_to_json(&s.consume_all)));
            }
            if let Some(once) = &s.once_reward {
                so.push(("onceReward".to_owned(), once_reward_to_json(once)));
            }
            if let Some(ce) = &s.cashout_event {
                so.push(("cashoutEvent".to_owned(), JsonValue::String(ce.clone())));
            }
            if s.quit_pays {
                so.push(("quitPays".to_owned(), JsonValue::Bool(true)));
            }
            if !s.prices.is_empty() {
                so.push(("prices".to_owned(), pairs_to_json(&s.prices)));
            }
            if let Some(at) = s.bonus_at {
                so.push(("bonusAt".to_owned(), JsonValue::Number(at as f64)));
            }
            if !s.bonus_items.is_empty() {
                so.push(("bonusItems".to_owned(), i32s_to_json(&s.bonus_items)));
            }
            if s.bonus_adena != 0 {
                so.push(("bonusAdena".to_owned(), JsonValue::Number(s.bonus_adena as f64)));
            }
            if !s.bonuses.is_empty() {
                let bs = s
                    .bonuses
                    .iter()
                    .map(|b| {
                        let mut bo = vec![
                            ("items".to_owned(), i32s_to_json(&b.items)),
                            ("at".to_owned(), JsonValue::Number(b.at as f64)),
                        ];
                        if b.adena != 0 {
                            bo.push(("adena".to_owned(), JsonValue::Number(b.adena as f64)));
                        }
                        if !b.give.is_empty() {
                            bo.push(("give".to_owned(), pairs_to_json(&b.give)));
                        }
                        if b.only_if_missing {
                            bo.push(("onlyIfMissing".to_owned(), JsonValue::Bool(true)));
                        }
                        if let Some(a) = &b.and {
                            bo.push((
                                "and".to_owned(),
                                JsonValue::Object(vec![
                                    ("items".to_owned(), i32s_to_json(&a.items)),
                                    ("at".to_owned(), JsonValue::Number(a.at as f64)),
                                ]),
                            ));
                        }
                        JsonValue::Object(bo)
                    })
                    .collect();
                so.push(("bonuses".to_owned(), JsonValue::Array(bs)));
            }
            if !s.owned_bonuses.is_empty() {
                so.push((
                    "ownedBonuses".to_owned(),
                    JsonValue::Array(
                        s.owned_bonuses
                            .iter()
                            .map(|ob| {
                                JsonValue::Object(vec![
                                    ("item".to_owned(), JsonValue::Number(ob.item as f64)),
                                    ("adena".to_owned(), JsonValue::Number(ob.adena as f64)),
                                ])
                            })
                            .collect(),
                    ),
                ));
            }
            if !s.hand_in_extras.is_empty() {
                so.push((
                    "handInExtras".to_owned(),
                    JsonValue::Array(
                        s.hand_in_extras
                            .iter()
                            .map(|ex| {
                                let mut eo = vec![
                                    ("item".to_owned(), JsonValue::Number(ex.item as f64)),
                                    ("adena".to_owned(), JsonValue::Number(ex.adena as f64)),
                                ];
                                if let Some(n) = ex.next {
                                    eo.push(("next".to_owned(), JsonValue::Number(n as f64)));
                                }
                                JsonValue::Object(eo)
                            })
                            .collect(),
                    ),
                ));
            }
            if s.keep_dropping {
                so.push(("keepDropping".to_owned(), JsonValue::Bool(true)));
            }
            if !s.drops.is_empty() {
                so.push((
                    "drops".to_owned(),
                    JsonValue::Array(
                        s.drops
                            .iter()
                            .map(|d| {
                                let mut dobj =
                                    vec![("npc".to_owned(), JsonValue::Number(d.npc as f64))];
                                if let Some(item) = d.item {
                                    dobj.push(("item".to_owned(), JsonValue::Number(item as f64)));
                                }
                                if let Some(ch) = d.chance {
                                    dobj.push(("chance".to_owned(), JsonValue::Number(ch)));
                                }
                                if let Some(cap) = d.cap {
                                    dobj.push(("cap".to_owned(), JsonValue::Number(cap as f64)));
                                }
                                if let Some(amt) = d.amount {
                                    dobj.push(("amount".to_owned(), JsonValue::Number(amt as f64)));
                                }
                                if !d.amounts.is_empty() {
                                    dobj.push((
                                        "amounts".to_owned(),
                                        JsonValue::Array(
                                            d.amounts
                                                .iter()
                                                .map(|a| {
                                                    JsonValue::Object(vec![
                                                        (
                                                            "amount".to_owned(),
                                                            JsonValue::Number(a.amount as f64),
                                                        ),
                                                        (
                                                            "chance".to_owned(),
                                                            JsonValue::Number(a.chance),
                                                        ),
                                                    ])
                                                })
                                                .collect(),
                                        ),
                                    ));
                                }
                                if !d.outcomes.is_empty() {
                                    dobj.push((
                                        "outcomes".to_owned(),
                                        JsonValue::Array(
                                            d.outcomes
                                                .iter()
                                                .map(|o| {
                                                    JsonValue::Object(vec![
                                                        (
                                                            "item".to_owned(),
                                                            JsonValue::Number(o.item as f64),
                                                        ),
                                                        (
                                                            "chance".to_owned(),
                                                            JsonValue::Number(o.chance),
                                                        ),
                                                    ])
                                                })
                                                .collect(),
                                        ),
                                    ));
                                }
                                if !d.items.is_empty() {
                                    dobj.push(("items".to_owned(), drop_specs_to_json(&d.items)));
                                }
                                if !d.cascade.is_empty() {
                                    dobj.push((
                                        "cascade".to_owned(),
                                        drop_specs_to_json(&d.cascade),
                                    ));
                                }
                                JsonValue::Object(dobj)
                            })
                            .collect(),
                    ),
                ));
            }
            if !s.side_drops.is_empty() {
                so.push((
                    "sideDrops".to_owned(),
                    JsonValue::Array(
                        s.side_drops
                            .iter()
                            .map(|sd| {
                                JsonValue::Object(vec![
                                    ("item".to_owned(), JsonValue::Number(sd.item as f64)),
                                    ("chance".to_owned(), JsonValue::Number(sd.chance)),
                                ])
                            })
                            .collect(),
                    ),
                ));
            }
            if !s.transforms.is_empty() {
                so.push((
                    "transforms".to_owned(),
                    JsonValue::Array(
                        s.transforms
                            .iter()
                            .map(|t| {
                                let mut to = vec![
                                    ("from".to_owned(), JsonValue::Number(t.from as f64)),
                                    ("count".to_owned(), JsonValue::Number(t.count as f64)),
                                    ("to".to_owned(), JsonValue::Number(t.to as f64)),
                                ];
                                if let Some(amt) = t.amount {
                                    to.push(("amount".to_owned(), JsonValue::Number(amt as f64)));
                                }
                                if t.consume_all {
                                    to.push(("consumeAll".to_owned(), JsonValue::Bool(true)));
                                }
                                if let Some(n) = t.next {
                                    to.push(("next".to_owned(), JsonValue::Number(n as f64)));
                                }
                                JsonValue::Object(to)
                            })
                            .collect(),
                    ),
                ));
            }
            if !s.choices.is_empty() {
                so.push((
                    "choices".to_owned(),
                    JsonValue::Array(
                        s.choices
                            .iter()
                            .map(|c| {
                                let mut co = vec![
                                    ("npc".to_owned(), JsonValue::Number(c.npc as f64)),
                                    ("event".to_owned(), JsonValue::String(c.event.clone())),
                                    ("label".to_owned(), JsonValue::String(c.label.clone())),
                                ];
                                if !c.takes.is_empty() {
                                    co.push(("takes".to_owned(), pairs_to_json(&c.takes)));
                                }
                                if let Some(n) = c.next {
                                    co.push(("next".to_owned(), JsonValue::Number(n as f64)));
                                }
                                if c.finish {
                                    co.push(("finish".to_owned(), JsonValue::Bool(true)));
                                }
                                if let Some(r) = &c.reward {
                                    co.push(("reward".to_owned(), reward_to_json(r)));
                                }
                                JsonValue::Object(co)
                            })
                            .collect(),
                    ),
                ));
            }
            if s.has_deliveries_field || !s.deliveries.is_empty() {
                so.push((
                    "deliveries".to_owned(),
                    JsonValue::Array(
                        s.deliveries
                            .iter()
                            .map(|d| {
                                let mut dobj =
                                    vec![("npc".to_owned(), JsonValue::Number(d.npc as f64))];
                                if let Some(ev) = &d.event {
                                    dobj.push(("event".to_owned(), JsonValue::String(ev.clone())));
                                }
                                if !d.takes.is_empty() {
                                    dobj.push(("takes".to_owned(), pairs_to_json(&d.takes)));
                                }
                                if !d.gives.is_empty() {
                                    dobj.push(("gives".to_owned(), pairs_to_json(&d.gives)));
                                }
                                if !d.consume_all.is_empty() {
                                    dobj.push((
                                        "consumeAll".to_owned(),
                                        i32s_to_json(&d.consume_all),
                                    ));
                                }
                                if let Some(once) = &d.once_reward {
                                    dobj.push((
                                        "onceReward".to_owned(),
                                        once_reward_to_json(once),
                                    ));
                                }
                                JsonValue::Object(dobj)
                            })
                            .collect(),
                    ),
                ));
            }
            if !s.sources.is_empty() {
                so.push((
                    "sources".to_owned(),
                    JsonValue::Array(
                        s.sources
                            .iter()
                            .map(|src| {
                                let mut sr =
                                    vec![("npc".to_owned(), JsonValue::Number(src.npc as f64))];
                                if let Some(ev) = &src.event {
                                    sr.push(("event".to_owned(), JsonValue::String(ev.clone())));
                                }
                                if let Some(lbl) = &src.label {
                                    sr.push(("label".to_owned(), JsonValue::String(lbl.clone())));
                                }
                                if !src.takes.is_empty() {
                                    sr.push(("takes".to_owned(), pairs_to_json(&src.takes)));
                                }
                                if !src.gives.is_empty() {
                                    sr.push(("gives".to_owned(), pairs_to_json(&src.gives)));
                                }
                                JsonValue::Object(sr)
                            })
                            .collect(),
                    ),
                ));
            }
            if let Some(rec) = &s.recover {
                let mut ro = vec![("npc".to_owned(), JsonValue::Number(rec.npc as f64))];
                if let Some(ev) = &rec.event {
                    ro.push(("event".to_owned(), JsonValue::String(ev.clone())));
                }
                if let Some(lbl) = &rec.label {
                    ro.push(("label".to_owned(), JsonValue::String(lbl.clone())));
                }
                if !rec.gives.is_empty() {
                    ro.push(("gives".to_owned(), pairs_to_json(&rec.gives)));
                }
                so.push(("recover".to_owned(), JsonValue::Object(ro)));
            }
            JsonValue::Object(so)
        })
        .collect();
    obj.push(("stages".to_owned(), JsonValue::Array(stages_json)));

    if !def.exchanges.is_empty() {
        obj.push((
            "exchanges".to_owned(),
            JsonValue::Array(
                def.exchanges
                    .iter()
                    .map(|e| {
                        let mut eo = vec![
                            ("npc".to_owned(), JsonValue::Number(e.npc as f64)),
                            ("event".to_owned(), JsonValue::String(e.event.clone())),
                            ("cond".to_owned(), JsonValue::Number(e.cond as f64)),
                            ("label".to_owned(), JsonValue::String(e.label.clone())),
                        ];
                        if let Some(n) = e.next {
                            eo.push(("next".to_owned(), JsonValue::Number(n as f64)));
                        }
                        if e.has_takes_field {
                            eo.push(("takes".to_owned(), pairs_to_json(&e.takes)));
                        }
                        if !e.consume_all.is_empty() {
                            eo.push(("consumeAll".to_owned(), i32s_to_json(&e.consume_all)));
                        }
                        if !e.gives.is_empty() {
                            eo.push(("gives".to_owned(), pairs_to_json(&e.gives)));
                        }
                        if let Some(ca) = &e.convert_all {
                            eo.push((
                                "convertAll".to_owned(),
                                JsonValue::Object(vec![
                                    ("from".to_owned(), JsonValue::Number(ca.from as f64)),
                                    ("to".to_owned(), JsonValue::Number(ca.to as f64)),
                                    ("min".to_owned(), JsonValue::Number(ca.min as f64)),
                                    ("max".to_owned(), JsonValue::Number(ca.max as f64)),
                                ]),
                            ));
                        }
                        if let Some(r) = &e.reward {
                            eo.push(("reward".to_owned(), reward_to_json(r)));
                        }
                        JsonValue::Object(eo)
                    })
                    .collect(),
            ),
        ));
    }

    if let Some(r) = &def.reward {
        obj.push(("reward".to_owned(), reward_to_json(r)));
    }

    JsonValue::Object(obj)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::low_level_defs;

    fn base_ctx() -> ActorContext {
        ActorContext {
            status: QuestStatus::Created,
            variables: BTreeMap::new(),
            level: 25,
            race: 0,
            class_id: 0,
            newbie_flag: 1,
            newbie_shots_received: 0,
            newbie_policy: NewbiePolicy::Strict,
            quest_adena_rate: 1.0,
            item_counts: HashMap::new(),
            unequipped_item_counts: HashMap::new(),
        }
    }

    type NameFn = fn(i32) -> String;

    fn stub_names() -> (NameFn, NameFn) {
        (
            |id| format!("Item{id}"),
            |id| format!("Npc{id}"),
        )
    }

    #[test]
    fn validate_rejects_malformed_definitions_with_exact_errors() {
        assert_eq!(
            parse_definition_json(r#"{"id":1}"#).unwrap_err(),
            "Invalid quest definition"
        );
        assert_eq!(
            parse_definition_json(
                r#"{"id":1,"name":"X","startNpc":1,"stages":[{"type":"BOGUS"}]}"#
            )
            .unwrap_err(),
            "Unsupported quest stage BOGUS"
        );
        assert_eq!(
            parse_definition_json(
                r#"{"id":1,"name":"X","startNpc":1,"stages":[{"type":"CHOICE","choices":[{"npc":1,"event":"go","next":9}]}]}"#
            )
            .unwrap_err(),
            "Unresolved quest choice"
        );
        assert_eq!(
            parse_definition_json(
                r#"{"id":1,"name":"X","startNpc":1,"stages":[{"type":"KILL_COLLECT","item":10,"count":0,"drops":[{"npc":2,"chance":1}]}]}"#
            )
            .unwrap_err(),
            "Unresolved collection mechanic"
        );
        assert_eq!(
            parse_definition_json(
                r#"{"id":1,"name":"X","startNpc":1,"stages":[{"type":"COLLECT","npc":1,"prices":[],"drops":[{"npc":2,"chance":1}]}]}"#
            )
            .unwrap_err(),
            "Unresolved bounty mechanic"
        );
        assert_eq!(
            parse_definition_json(
                r#"{"id":1,"name":"X","startNpc":1,"stages":[{"type":"GATHER","item":10,"count":1,"sources":[{"npc":1,"gives":[]}]}]}"#
            )
            .unwrap_err(),
            "Unresolved gather set"
        );
        assert_eq!(
            parse_definition_json(
                r#"{"id":1,"name":"X","startNpc":1,"stages":[{"type":"DELIVER","objectives":[[1,1]],"deliveries":[{"npc":1,"takes":[]}]}]}"#
            )
            .unwrap_err(),
            "Unresolved delivery set"
        );
        assert_eq!(
            parse_definition_json(
                r#"{"id":1,"name":"X","startNpc":1,"stages":[{"type":"KILL_COLLECT","item":10,"count":1,"drops":[{"npc":2,"chance":1.5}]}]}"#
            )
            .unwrap_err(),
            "Unresolved quest drop"
        );
    }

    #[test]
    fn gather_cascade_items_deliveries_recover_and_retalk_work_end_to_end() {
        let names = stub_names();
        let mut zero_rng = || 0.0;

        // 1. GATHER stage + recover + DELIVER with deliveries + onceReward.
        let def = parse_definition_json(r#"{
            "id": 9001,
            "name": "Composite Test",
            "minLevel": 1,
            "startNpc": 100,
            "repeatable": false,
            "stages": [
                {
                    "type": "GATHER",
                    "objectives": [[500, 1]],
                    "sources": [{"npc": 101, "event": "pick", "gives": [[500, 1]]}]
                },
                {
                    "type": "DELIVER",
                    "objectives": [[501, 1]],
                    "takes": [[500, 1]],
                    "recover": {"npc": 100, "event": "reissue", "gives": [[500, 1]]},
                    "deliveries": [
                        {"npc": 102, "event": "handin", "takes": [[500, 1]], "gives": [[501, 1]], "onceReward": {"key": "bonus", "items": [[502, 2]]}}
                    ]
                },
                {"type": "COMPLETE", "npc": 100, "takes": [[501, 1]]}
            ],
            "reward": {"adena": 1000, "exp": 500, "sp": 50}
        }"#)
        .unwrap();

        assert_eq!(event_npc(&def, "pick"), Some(101));
        assert_eq!(event_npc(&def, "reissue"), Some(100));
        assert_eq!(event_npc(&def, "handin"), Some(102));

        let mut ctx = base_ctx();
        let start = on_event(&def, &ctx, "start", &names, &mut zero_rng);
        assert!(matches!(start, QuestOutcome::ApplyStep { sound: Some("ItemSound.quest_accept"), .. }));
        ctx.status = QuestStatus::Started;
        ctx.variables.insert("cond".to_owned(), "1".to_owned());

        let gathered = on_event(&def, &ctx, "pick", &names, &mut zero_rng);
        match gathered {
            QuestOutcome::ApplyStep { step, sound, .. } => {
                assert_eq!(step.gives, vec![(500, 1)]);
                assert_eq!(step.variables.get("cond").map(String::as_str), Some("2"));
                assert_eq!(sound, Some("ItemSound.quest_middle"));
            }
            other => panic!("expected gather step, got {other:?}"),
        }

        // Lost item 500 at cond=2 -> recover re-issues without advancing cond.
        ctx.variables.insert("cond".to_owned(), "2".to_owned());
        let recovered = on_event(&def, &ctx, "reissue", &names, &mut zero_rng);
        match recovered {
            QuestOutcome::ApplyStep { step, sound, .. } => {
                assert_eq!(step.gives, vec![(500, 1)]);
                assert_eq!(step.variables.get("cond").map(String::as_str), Some("2"));
                assert_eq!(sound, Some("ItemSound.quest_itemget"));
            }
            other => panic!("expected reissue step, got {other:?}"),
        }

        // Deliver with onceReward fires bonus item + receipt variable + advances cond -> 3.
        ctx.item_counts.insert(500, 1);
        let delivered = on_event(&def, &ctx, "handin", &names, &mut zero_rng);
        match delivered {
            QuestOutcome::ApplyStep { step, .. } => {
                assert_eq!(step.takes, vec![(500, 1)]);
                assert_eq!(step.gives, vec![(501, 1), (502, 2)]);
                assert_eq!(step.variables.get("reward:bonus").map(String::as_str), Some("1"));
                assert_eq!(step.variables.get("cond").map(String::as_str), Some("3"));
            }
            other => panic!("expected deliver step, got {other:?}"),
        }

        // 2. Cascade & multi-item drop + KILL_COLLECT self-heal retalk.
        let kill_def = parse_definition_json(r#"{
            "id": 9002,
            "name": "Drops Test",
            "minLevel": 1,
            "startNpc": 100,
            "stages": [
                {
                    "type": "KILL_COLLECT",
                    "objectives": [[600, 1], [601, 1]],
                    "keepDropping": true,
                    "drops": [
                        {"npc": 200, "cascade": [{"item": 600, "chance": 0.5}, {"item": 602, "chance": 1.0}]},
                        {"npc": 201, "items": [{"item": 600, "chance": 1.0}, {"item": 601, "chance": 1.0}]}
                    ]
                },
                {"type": "COMPLETE", "npc": 100, "takes": [[600, 1], [601, 1]]}
            ],
            "reward": {"adena": 100}
        }"#)
        .unwrap();
        let mut kctx = base_ctx();
        kctx.status = QuestStatus::Started;
        kctx.variables.insert("cond".to_owned(), "1".to_owned());
        // Cascade misses 0.5 -> falls through to 602.
        let mut hi_rng = || 0.75;
        match on_kill(&kill_def, &kctx, 200, &mut hi_rng) {
            QuestOutcome::ApplyStep { step, .. } => assert_eq!(step.gives, vec![(602, 1)]),
            other => panic!("expected cascade fallthrough, got {other:?}"),
        }
        // Multi-item drop grants both 600 and 601 and advances cond -> 2.
        match on_kill(&kill_def, &kctx, 201, &mut zero_rng) {
            QuestOutcome::ApplyStep { step, sound, .. } => {
                assert_eq!(step.gives, vec![(600, 1), (601, 1)]);
                assert_eq!(step.variables.get("cond").map(String::as_str), Some("2"));
                assert_eq!(sound, Some("ItemSound.quest_middle"));
            }
            other => panic!("expected multi-item kill step, got {other:?}"),
        }
        // Pre-satisfied KILL_COLLECT at cond=1 returns retalk=true.
        kctx.item_counts.insert(600, 1);
        kctx.item_counts.insert(601, 1);
        match on_talk(&kill_def, &kctx, 100, &names, &mut zero_rng) {
            QuestOutcome::ApplyStep { step, retalk, .. } => {
                assert!(retalk);
                assert_eq!(step.variables.get("cond").map(String::as_str), Some("2"));
            }
            other => panic!("expected retalk step, got {other:?}"),
        }
    }

    #[test]
    fn q325_unstarted_non_start_npc_cannot_talk_or_show_quest() {
        let q325 = low_level_defs::definitions().iter().find(|d| d.id == 325).unwrap();
        let names = stub_names();
        let mut zero_rng = || 0.0;
        let mut ctx = base_ctx();
        ctx.level = 20;
        // Positive control: start NPC 7336 opens Q325 when eligible.
        assert!(can_talk_at(q325, &ctx, 7336));
        assert!(matches!(
            on_talk(q325, &ctx, 7336, &names, &mut zero_rng),
            QuestOutcome::HtmlOnly { .. }
        ));
        // Negative control: non-start NPC 7434 is rejected while unstarted (D7-G7).
        assert!(!can_talk_at(q325, &ctx, 7434));
        assert!(matches!(
            on_talk(q325, &ctx, 7434, &names, &mut zero_rng),
            QuestOutcome::None
        ));
        // Unrelated NPC is rejected even if started.
        assert!(!can_talk_at(q325, &ctx, 99999));
        // Started quest allows talking at stage NPC 7434.
        ctx.status = QuestStatus::Started;
        ctx.variables.insert("cond".to_owned(), "1".to_owned());
        assert!(can_talk_at(q325, &ctx, 7434));
    }

    #[test]
    fn q325_quit_pays_cleans_unequipped_items_and_pays_bonuses() {
        let q325 = low_level_defs::definitions().iter().find(|d| d.id == 325).unwrap();
        let names = stub_names();
        let mut zero_rng = || 0.0;
        let mut ctx = base_ctx();
        ctx.status = QuestStatus::Started;
        ctx.variables.insert("cond".to_owned(), "2".to_owned());
        ctx.item_counts.insert(1349, 1);
        ctx.item_counts.insert(1350, 10);
        ctx.item_counts.insert(1358, 1);
        ctx.unequipped_item_counts = ctx.item_counts.clone();

        match on_event(q325, &ctx, "quit", &names, &mut zero_rng) {
            QuestOutcome::ApplyStep { step, .. } => {
                assert_eq!(step.status, QuestStatus::Created);
                // 10*30 + 1*341 + 1629 (bulk>=11) + 543 (owned 1358) = 2813
                assert_eq!(step.gives, vec![(57, 2813)]);
                assert!(step.takes.contains(&(1349, 1)));
                assert!(step.takes.contains(&(1350, 10)));
                assert!(step.takes.contains(&(1358, 1)));
            }
            other => panic!("expected quitPays cashout step, got {other:?}"),
        }
    }

    #[test]
    fn definition_to_json_roundtrips_all_composite_fields_and_ignores_explicit_nulls() {
        let composite_1 = parse_definition_json(r#"{
            "id": 9001,
            "name": "Composite Roundtrip",
            "minLevel": 1,
            "startNpc": 100,
            "races": null,
            "classes": null,
            "requiredAny": null,
            "startItems": null,
            "questItems": null,
            "beginnerReward": null,
            "exchanges": [
                {"npc": 100, "event": "ex", "cond": 1, "label": "Ex", "takes": null, "consumeAll": [500], "gives": [[501, 1]], "convertAll": null, "reward": null}
            ],
            "stages": [
                {
                    "type": "GATHER",
                    "objectives": [[500, 1]],
                    "sources": [{"npc": 101, "event": "pick", "label": "Pick", "takes": null, "gives": [[500, 1]]}],
                    "onceReward": {"key": "stage_once", "items": [[509, 1]]}
                },
                {
                    "type": "DELIVER",
                    "objectives": [[501, 1]],
                    "takes": [[500, 1]],
                    "recover": {"npc": 100, "event": "reissue", "label": "Reissue", "gives": [[500, 1]]},
                    "deliveries": [
                        {"npc": 102, "event": "handin", "takes": [[500, 1]], "gives": [[501, 1]], "consumeAll": [503], "onceReward": {"key": "bonus", "items": [[502, 2]]}}
                    ]
                },
                {"type": "COMPLETE", "npc": 100, "takes": [[501, 1]], "deliveries": null, "recover": null, "onceReward": null}
            ],
            "reward": {
                "choices": [
                    {"weight": 1, "perItemAdena": [[501, 25]], "adena": 10}
                ],
                "ifOwned": null
            }
        }"#)
        .unwrap();
        assert!(composite_1.beginner_reward.is_none());
        assert!(!composite_1.exchanges[0].has_takes_field);
        assert!(composite_1.exchanges[0].convert_all.is_none());
        let rt1 = parse_definition_json(&definition_to_json(&composite_1).to_json_string()).unwrap();
        assert_eq!(rt1, composite_1);

        let composite_2 = parse_definition_json(r#"{
            "id": 9002,
            "name": "Drops And Transforms Roundtrip",
            "minLevel": 1,
            "startNpc": 100,
            "stages": [
                {
                    "type": "KILL_COLLECT",
                    "objectives": [[600, 1], [601, 1]],
                    "keepDropping": true,
                    "drops": [
                        {"npc": 200, "cascade": [{"item": 600, "chance": 0.5, "cap": 3}, {"item": 602, "chance": 1.0}]},
                        {"npc": 201, "items": [{"item": 600, "chance": 1.0}, {"item": 601, "chance": 1.0, "cap": 2}]}
                    ],
                    "transforms": [
                        {"from": 600, "count": 2, "to": 605, "amount": 3, "consumeAll": true, "next": 2}
                    ],
                    "bonuses": [
                        {"items": [600], "at": 1, "adena": 50, "and": null}
                    ]
                },
                {"type": "COMPLETE", "npc": 100, "takes": [[600, 1]]}
            ],
            "reward": {"adena": 100}
        }"#)
        .unwrap();
        assert!(composite_2.stages[0].bonuses[0].and.is_none());
        let rt2 = parse_definition_json(&definition_to_json(&composite_2).to_json_string()).unwrap();
        assert_eq!(rt2, composite_2);

        // Verify RewardChoice.per_item_adena + whitespace get_int + saturating counters.
        let names = stub_names();
        let mut zero_rng = || 0.0;
        let mut ctx = base_ctx();
        ctx.status = QuestStatus::Started;
        ctx.variables.insert("cond".to_owned(), " 3 ".to_owned());
        ctx.variables.insert("completions".to_owned(), i32::MAX.to_string());
        ctx.item_counts.insert(501, 4);
        assert_eq!(ctx.get_int("cond"), 3);
        match on_talk(&composite_1, &ctx, 100, &names, &mut zero_rng) {
            QuestOutcome::ApplyStep { step, .. } => {
                // 10 + 4 * 25 = 110 adena
                assert_eq!(step.gives, vec![(57, 110)]);
                assert_eq!(step.variables.get("completions").map(String::as_str), Some("2147483647"));
            }
            other => panic!("expected complete step, got {other:?}"),
        }
    }
}
