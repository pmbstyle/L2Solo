//! Pure-safe Rust engine for mid/high C4 quests (`Q267..Q635`, `Q350`, `Q419`).
//!
//! Covers repeatable bounties, multi-NPC craft/feast chains, wishing-potion
//! spawns, Sin Eater PK reckoning (`Q422`), Dimensional Rift passage (`Q635`),
//! Soul Crystal enhancement (`Q350`), and the Wolf Pet quiz (`Q419`).

use std::collections::{BTreeMap, HashMap};
use std::sync::OnceLock;

use crate::declarative::QuestStatus;
use crate::json::{parse_json, JsonValue};

pub const SOUND_ACCEPT: &str = "ItemSound.quest_accept";
pub const SOUND_ITEMGET: &str = "ItemSound.quest_itemget";
pub const SOUND_MIDDLE: &str = "ItemSound.quest_middle";
pub const SOUND_FINISH: &str = "ItemSound.quest_finish";
pub const ADENA_ITEM_ID: i32 = 57;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MidEventNpcs {
    None,
    One(i32),
    Many(&'static [i32]),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MidQuestMeta {
    pub id: i32,
    pub name: &'static str,
    pub npcs: &'static [i32],
    pub start_npcs: &'static [i32],
    pub kill_npcs: &'static [i32],
    pub quest_items: &'static [i32],
    pub quest_spawns: &'static [i32],
    pub has_on_kill: bool,
    pub has_on_abort: bool,
    pub needs_adena_rate: bool,
    pub needs_nearby_talk_npc: bool,
    pub needs_active_npc_talk: bool,
    pub needs_owned_spawns: bool,
    pub needs_pk_and_sin_eater: bool,
    pub needs_active_quest_count: bool,
}

#[derive(Clone, Debug, Default)]
pub struct MidQuestContext {
    pub status: QuestStatus,
    pub variables: BTreeMap<String, String>,
    pub level: i32,
    pub race: i32,
    pub class_id: i32,
    pub is_subclass: bool,
    pub pk_count: i32,
    pub sin_eater_level: i32,
    pub sin_eater_summoned: bool,
    pub active_quest_count: i32,
    pub active_npc_talk_id: i32,
    pub kill_npc_level: i32,
    pub target_hp_pct: Option<f64>,
    pub quest_adena_rate: f64,
    pub is_night: bool,
    pub completed_quests: Vec<i32>,
    pub owned_spawns: Vec<i32>,
    pub item_counts: HashMap<i32, i64>,
    pub unequipped_item_counts: HashMap<i32, i64>,
}

impl MidQuestContext {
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

    pub fn cond(&self) -> i32 {
        self.get_int("cond")
    }

    pub fn count(&self, item_id: i32) -> i64 {
        self.item_counts.get(&item_id).copied().unwrap_or(0).max(0)
    }

    pub fn has(&self, item_id: i32) -> bool {
        self.count(item_id) > 0
    }

    pub fn unequipped_count(&self, item_id: i32) -> i64 {
        self.unequipped_item_counts
            .get(&item_id)
            .copied()
            .unwrap_or(0)
            .max(0)
    }

    pub fn unequipped_has(&self, item_id: i32) -> bool {
        self.unequipped_count(item_id) > 0
    }

    pub fn has_owned_spawn(&self, self_id: i32) -> bool {
        self.owned_spawns.contains(&self_id)
    }

    pub fn has_completed(&self, quest_id: i32) -> bool {
        self.completed_quests.contains(&quest_id)
    }

    pub fn scaled_adena(&self, amount: i64) -> i64 {
        let rate = if self.quest_adena_rate.is_finite() && self.quest_adena_rate >= 0.0 {
            self.quest_adena_rate
        } else {
            1.0
        };
        let raw = ((amount as f64) * rate).floor();
        if !raw.is_finite() || raw <= 0.0 {
            0
        } else {
            raw.min(9_007_199_254_740_991.0) as i64
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MidStepSpec {
    pub takes: Vec<(i32, i64)>,
    pub gives: Vec<(i32, i64)>,
    pub exp: i64,
    pub sp: i64,
    pub status: QuestStatus,
    pub variables: BTreeMap<String, String>,
    /// When true, the host keeps `state.variables` as mutated by earlier actions in
    /// the same outcome (used when a single kill runs two sequential `QuestStep.apply` calls).
    pub preserve_live_vars: bool,
    pub pk: Option<(i32, i32)>,
    pub promote_class_to: Option<i32>,
    pub grant_noblesse: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum MidQuestAction {
    ApplyStep(MidStepSpec),
    Abandon {
        quest_items: Vec<i32>,
    },
    SetState(QuestStatus),
    SetVar {
        key: String,
        value: String,
        as_int: Option<i32>,
    },
    GiveItem {
        item_id: i32,
        amount: i64,
    },
    GiveQuestDrop {
        item_id: i32,
        base_amount: i64,
        limit: i64,
    },
    TakeItem {
        item_id: i32,
        amount: i64,
        abort_on_fail: bool,
    },
    CompleteWolfQuest,
    PlaySound(&'static str),
    SpawnAtNpc {
        npc_id: i32,
        despawn_delay: i32,
    },
    SpawnAtActor {
        npc_id: i32,
        despawn_delay: i32,
    },
    DespawnOwned(i32),
    Teleport {
        x: i32,
        y: i32,
        z: i32,
    },
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct MidQuestOutcome {
    pub actions: Vec<MidQuestAction>,
    pub html: Option<String>,
}

impl MidQuestOutcome {
    pub fn none() -> Self {
        Self {
            actions: Vec::new(),
            html: None,
        }
    }

    pub fn html_only(html: String) -> Self {
        Self {
            actions: Vec::new(),
            html: Some(html),
        }
    }

    pub fn apply_step(&mut self, spec: MidStepSpec) -> &mut Self {
        self.actions.push(MidQuestAction::ApplyStep(spec));
        self
    }

    pub fn abandon(&mut self, quest_items: &[i32]) -> &mut Self {
        self.actions.push(MidQuestAction::Abandon {
            quest_items: quest_items.to_vec(),
        });
        self
    }

    pub fn set_state(&mut self, status: QuestStatus) -> &mut Self {
        self.actions.push(MidQuestAction::SetState(status));
        self
    }

    pub fn set_var_int(&mut self, key: &str, value: i32) -> &mut Self {
        self.actions.push(MidQuestAction::SetVar {
            key: key.to_owned(),
            value: value.to_string(),
            as_int: Some(value),
        });
        self
    }

    pub fn set_var_str(&mut self, key: &str, value: String) -> &mut Self {
        self.actions.push(MidQuestAction::SetVar {
            key: key.to_owned(),
            value,
            as_int: None,
        });
        self
    }

    pub fn give_item(&mut self, item_id: i32, amount: i64) -> &mut Self {
        self.actions.push(MidQuestAction::GiveItem { item_id, amount });
        self
    }

    pub fn give_quest_drop(&mut self, item_id: i32, base_amount: i64, limit: i64) -> &mut Self {
        self.actions.push(MidQuestAction::GiveQuestDrop {
            item_id,
            base_amount,
            limit,
        });
        self
    }

    pub fn take_item(&mut self, item_id: i32, amount: i64, abort_on_fail: bool) -> &mut Self {
        self.actions.push(MidQuestAction::TakeItem {
            item_id,
            amount,
            abort_on_fail,
        });
        self
    }

    pub fn complete_wolf_quest(&mut self) -> &mut Self {
        self.actions.push(MidQuestAction::CompleteWolfQuest);
        self
    }

    pub fn sound(&mut self, sound: &'static str) -> &mut Self {
        self.actions.push(MidQuestAction::PlaySound(sound));
        self
    }

    pub fn spawn_at_npc(&mut self, npc_id: i32, despawn_delay: i32) -> &mut Self {
        self.actions.push(MidQuestAction::SpawnAtNpc {
            npc_id,
            despawn_delay,
        });
        self
    }

    pub fn spawn_at_actor(&mut self, npc_id: i32, despawn_delay: i32) -> &mut Self {
        self.actions.push(MidQuestAction::SpawnAtActor {
            npc_id,
            despawn_delay,
        });
        self
    }

    pub fn despawn_owned(&mut self, npc_id: i32) -> &mut Self {
        self.actions.push(MidQuestAction::DespawnOwned(npc_id));
        self
    }

    pub fn teleport(&mut self, x: i32, y: i32, z: i32) -> &mut Self {
        self.actions.push(MidQuestAction::Teleport { x, y, z });
        self
    }

    pub fn with_html(mut self, html: String) -> Self {
        self.html = Some(html);
        self
    }
}

pub fn page(who: &str, text: &str, action: &str) -> String {
    format!("<html><body>{who}:<br>{text}<br><br>{action}</body></html>")
}

pub fn link(quest_id: i32, event: &str, label: &str) -> String {
    format!(r#"<a action="bypass -h quest {quest_id} {event}">{label}</a>"#)
}

pub fn rng_index(len: usize, roll: f64) -> usize {
    if len <= 1 || !roll.is_finite() || roll <= 0.0 {
        return 0;
    }
    let idx = (roll * (len as f64)).floor();
    if !idx.is_finite() || idx <= 0.0 {
        0
    } else {
        (idx as usize).min(len - 1)
    }
}

pub fn rng_int(bound: i32, roll: f64) -> i32 {
    if bound <= 1 || !roll.is_finite() || roll <= 0.0 {
        return 0;
    }
    let v = (roll * f64::from(bound)).floor();
    if !v.is_finite() || v <= 0.0 {
        0
    } else if v >= f64::from(bound) {
        bound - 1
    } else {
        v as i32
    }
}

// =========================================================================
// Wolf Pet Quiz Data (`data/Pets/c4-wolf-quiz.json`, initialized once)
// =========================================================================

#[derive(Clone, Debug)]
pub struct WolfQuizAnswer {
    pub text: String,
    pub correct: bool,
}

#[derive(Clone, Debug)]
pub struct WolfQuizQuestion {
    pub id: i32,
    pub text: String,
    pub answers: Vec<WolfQuizAnswer>,
}

#[derive(Clone, Debug)]
pub struct WolfQuizData {
    pub questions: Vec<WolfQuizQuestion>,
    pub tutorials: HashMap<i32, String>,
}

static WOLF_QUIZ: OnceLock<WolfQuizData> = OnceLock::new();

pub fn parse_wolf_quiz_json(raw: &str) -> Result<WolfQuizData, String> {
    let root = parse_json(raw)?;
    let q_arr = root
        .get("questions")
        .and_then(JsonValue::as_array)
        .ok_or_else(|| "wolf quiz missing questions array".to_owned())?;
    let mut questions = Vec::with_capacity(q_arr.len());
    for q in q_arr {
        let id = q
            .get("id")
            .and_then(JsonValue::as_i32_exact)
            .ok_or_else(|| "wolf quiz question missing id".to_owned())?;
        let text = q
            .get("text")
            .and_then(JsonValue::as_str)
            .ok_or_else(|| "wolf quiz question missing text".to_owned())?
            .to_owned();
        let a_arr = q
            .get("answers")
            .and_then(JsonValue::as_array)
            .ok_or_else(|| "wolf quiz question missing answers".to_owned())?;
        let mut answers = Vec::with_capacity(a_arr.len());
        for a in a_arr {
            let atext = a
                .get("text")
                .and_then(JsonValue::as_str)
                .ok_or_else(|| "wolf quiz answer missing text".to_owned())?
                .to_owned();
            let correct = a.get("correct").and_then(JsonValue::as_bool).unwrap_or(false);
            answers.push(WolfQuizAnswer {
                text: atext,
                correct,
            });
        }
        questions.push(WolfQuizQuestion { id, text, answers });
    }
    let mut tutorials = HashMap::new();
    if let Some(JsonValue::Object(entries)) = root.get("tutorials") {
        for (k, v) in entries {
            if let (Ok(id), Some(txt)) = (k.parse::<i32>(), v.as_str()) {
                tutorials.insert(id, txt.to_owned());
            }
        }
    }
    Ok(WolfQuizData {
        questions,
        tutorials,
    })
}

pub fn init_wolf_quiz_json(raw: &str) -> Result<usize, String> {
    if let Some(existing) = WOLF_QUIZ.get() {
        return Ok(existing.questions.len());
    }
    let data = parse_wolf_quiz_json(raw)?;
    let count = data.questions.len();
    let _ = WOLF_QUIZ.set(data);
    Ok(count)
}

pub fn wolf_quiz_data() -> Option<&'static WolfQuizData> {
    WOLF_QUIZ.get()
}

mod batch_021_025;
mod batch_027_053;
mod batch_070_100;
mod batch_201_255;
mod batch_234_247;
mod batch_267_327;
mod batch_329_357;
mod batch_330_334;
mod batch_337_348;
mod batch_340_378;
mod batch_359_386;
mod batch_373;
mod batch_385_635;
mod batch_426_fishing;
mod batch_504_631;
mod batch_601_633;
mod batch_605_616;
mod batch_repeatable_300_631;

pub use batch_070_100::saga_target_class;

pub fn all_ids() -> Vec<i32> {
    let mut ids = Vec::with_capacity(
        batch_021_025::IDS.len()
            + batch_027_053::IDS.len()
            + batch_070_100::IDS.len()
            + batch_201_255::IDS.len()
            + batch_234_247::IDS.len()
            + batch_267_327::IDS.len()
            + batch_329_357::IDS.len()
            + batch_330_334::IDS.len()
            + batch_337_348::IDS.len()
            + batch_340_378::IDS.len()
            + batch_359_386::IDS.len()
            + batch_373::IDS.len()
            + batch_385_635::IDS.len()
            + batch_426_fishing::IDS.len()
            + batch_504_631::IDS.len()
            + batch_601_633::IDS.len()
            + batch_605_616::IDS.len()
            + batch_repeatable_300_631::IDS.len(),
    );
    ids.extend_from_slice(batch_021_025::IDS);
    ids.extend_from_slice(batch_027_053::IDS);
    ids.extend_from_slice(batch_070_100::IDS);
    ids.extend_from_slice(batch_201_255::IDS);
    ids.extend_from_slice(batch_234_247::IDS);
    ids.extend_from_slice(batch_267_327::IDS);
    ids.extend_from_slice(batch_329_357::IDS);
    ids.extend_from_slice(batch_330_334::IDS);
    ids.extend_from_slice(batch_337_348::IDS);
    ids.extend_from_slice(batch_340_378::IDS);
    ids.extend_from_slice(batch_359_386::IDS);
    ids.extend_from_slice(batch_373::IDS);
    ids.extend_from_slice(batch_385_635::IDS);
    ids.extend_from_slice(batch_426_fishing::IDS);
    ids.extend_from_slice(batch_504_631::IDS);
    ids.extend_from_slice(batch_601_633::IDS);
    ids.extend_from_slice(batch_605_616::IDS);
    ids.extend_from_slice(batch_repeatable_300_631::IDS);
    ids
}

pub fn meta(id: i32) -> Option<MidQuestMeta> {
    batch_021_025::meta(id)
        .or_else(|| batch_027_053::meta(id))
        .or_else(|| batch_070_100::meta(id))
        .or_else(|| batch_201_255::meta(id))
        .or_else(|| batch_234_247::meta(id))
        .or_else(|| batch_267_327::meta(id))
        .or_else(|| batch_329_357::meta(id))
        .or_else(|| batch_330_334::meta(id))
        .or_else(|| batch_337_348::meta(id))
        .or_else(|| batch_340_378::meta(id))
        .or_else(|| batch_359_386::meta(id))
        .or_else(|| batch_373::meta(id))
        .or_else(|| batch_385_635::meta(id))
        .or_else(|| batch_426_fishing::meta(id))
        .or_else(|| batch_504_631::meta(id))
        .or_else(|| batch_601_633::meta(id))
        .or_else(|| batch_605_616::meta(id))
        .or_else(|| batch_repeatable_300_631::meta(id))
}

pub fn attack_npcs(id: i32) -> &'static [i32] {
    if batch_234_247::IDS.contains(&id) {
        batch_234_247::attack_npcs(id)
    } else if batch_337_348::IDS.contains(&id) {
        batch_337_348::attack_npcs(id)
    } else if batch_359_386::IDS.contains(&id) {
        batch_359_386::attack_npcs(id)
    } else if batch_605_616::IDS.contains(&id) {
        batch_605_616::attack_npcs(id)
    } else {
        &[]
    }
}

pub fn incoming_skill_npcs(id: i32) -> &'static [i32] {
    if batch_359_386::IDS.contains(&id) {
        batch_359_386::incoming_skill_npcs(id)
    } else {
        &[]
    }
}

pub fn reward_items(id: i32) -> Vec<i32> {
    let mut items = if batch_021_025::IDS.contains(&id) {
        batch_021_025::reward_items(id)
    } else if batch_267_327::IDS.contains(&id) {
        batch_267_327::reward_items(id)
    } else if batch_337_348::IDS.contains(&id) {
        batch_337_348::reward_items(id)
    } else if batch_340_378::IDS.contains(&id) {
        batch_340_378::reward_items(id)
    } else if batch_359_386::IDS.contains(&id) {
        batch_359_386::reward_items(id)
    } else if batch_504_631::IDS.contains(&id) {
        batch_504_631::reward_items(id)
    } else if batch_601_633::IDS.contains(&id) {
        batch_601_633::reward_items(id)
    } else {
        Vec::new()
    };
    items.sort_unstable();
    items.dedup();
    items
}

pub fn awards_exp_sp(id: i32) -> Option<bool> {
    match id {
        25 => Some(true),
        _ => None,
    }
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    if batch_021_025::IDS.contains(&id) {
        batch_021_025::event_npcs(id, event)
    } else if batch_027_053::IDS.contains(&id) {
        batch_027_053::event_npcs(id, event)
    } else if batch_070_100::IDS.contains(&id) {
        batch_070_100::event_npcs(id, event)
    } else if batch_201_255::IDS.contains(&id) {
        batch_201_255::event_npcs(id, event)
    } else if batch_234_247::IDS.contains(&id) {
        batch_234_247::event_npcs(id, event)
    } else if batch_267_327::IDS.contains(&id) {
        batch_267_327::event_npcs(id, event)
    } else if batch_329_357::IDS.contains(&id) {
        batch_329_357::event_npcs(id, event)
    } else if batch_330_334::IDS.contains(&id) {
        batch_330_334::event_npcs(id, event)
    } else if batch_337_348::IDS.contains(&id) {
        batch_337_348::event_npcs(id, event)
    } else if batch_340_378::IDS.contains(&id) {
        batch_340_378::event_npcs(id, event)
    } else if batch_359_386::IDS.contains(&id) {
        batch_359_386::event_npcs(id, event)
    } else if batch_373::IDS.contains(&id) {
        batch_373::event_npcs(id, event)
    } else if batch_385_635::IDS.contains(&id) {
        batch_385_635::event_npcs(id, event)
    } else if batch_426_fishing::IDS.contains(&id) {
        batch_426_fishing::event_npcs(id, event)
    } else if batch_504_631::IDS.contains(&id) {
        batch_504_631::event_npcs(id, event)
    } else if batch_601_633::IDS.contains(&id) {
        batch_601_633::event_npcs(id, event)
    } else if batch_605_616::IDS.contains(&id) {
        batch_605_616::event_npcs(id, event)
    } else if batch_repeatable_300_631::IDS.contains(&id) {
        batch_repeatable_300_631::event_npcs(id, event)
    } else {
        MidEventNpcs::None
    }
}

pub fn can_talk(id: i32, ctx: &MidQuestContext) -> bool {
    if batch_021_025::IDS.contains(&id) {
        batch_021_025::can_talk(id, ctx)
    } else if batch_027_053::IDS.contains(&id) {
        batch_027_053::can_talk(id, ctx)
    } else if batch_070_100::IDS.contains(&id) {
        batch_070_100::can_talk(id, ctx)
    } else if batch_201_255::IDS.contains(&id) {
        batch_201_255::can_talk(id, ctx)
    } else if batch_234_247::IDS.contains(&id) {
        batch_234_247::can_talk(id, ctx)
    } else if batch_267_327::IDS.contains(&id) {
        batch_267_327::can_talk(id, ctx)
    } else if batch_329_357::IDS.contains(&id) {
        batch_329_357::can_talk(id, ctx)
    } else if batch_330_334::IDS.contains(&id) {
        batch_330_334::can_talk(id, ctx)
    } else if batch_337_348::IDS.contains(&id) {
        batch_337_348::can_talk(id, ctx)
    } else if batch_340_378::IDS.contains(&id) {
        batch_340_378::can_talk(id, ctx)
    } else if batch_359_386::IDS.contains(&id) {
        batch_359_386::can_talk(id, ctx)
    } else if batch_373::IDS.contains(&id) {
        batch_373::can_talk(id, ctx)
    } else if batch_385_635::IDS.contains(&id) {
        batch_385_635::can_talk(id, ctx)
    } else if batch_426_fishing::IDS.contains(&id) {
        batch_426_fishing::can_talk(id, ctx)
    } else if batch_504_631::IDS.contains(&id) {
        batch_504_631::can_talk(id, ctx)
    } else if batch_601_633::IDS.contains(&id) {
        batch_601_633::can_talk(id, ctx)
    } else if batch_605_616::IDS.contains(&id) {
        batch_605_616::can_talk(id, ctx)
    } else if batch_repeatable_300_631::IDS.contains(&id) {
        batch_repeatable_300_631::can_talk(id, ctx)
    } else {
        false
    }
}

pub fn on_event(
    id: i32,
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if batch_021_025::IDS.contains(&id) {
        batch_021_025::on_event(id, ctx, event)
    } else if batch_027_053::IDS.contains(&id) {
        batch_027_053::on_event(id, ctx, event)
    } else if batch_070_100::IDS.contains(&id) {
        batch_070_100::on_event(id, ctx, event)
    } else if batch_201_255::IDS.contains(&id) {
        batch_201_255::on_event(id, ctx, event)
    } else if batch_234_247::IDS.contains(&id) {
        batch_234_247::on_event(id, ctx, event)
    } else if batch_267_327::IDS.contains(&id) {
        batch_267_327::on_event(id, ctx, event, rng)
    } else if batch_329_357::IDS.contains(&id) {
        batch_329_357::on_event(id, ctx, event, rng)
    } else if batch_330_334::IDS.contains(&id) {
        batch_330_334::on_event(id, ctx, event, rng)
    } else if batch_337_348::IDS.contains(&id) {
        batch_337_348::on_event(id, ctx, event, rng)
    } else if batch_340_378::IDS.contains(&id) {
        batch_340_378::on_event(id, ctx, event, rng)
    } else if batch_359_386::IDS.contains(&id) {
        batch_359_386::on_event(id, ctx, event, rng)
    } else if batch_373::IDS.contains(&id) {
        batch_373::on_event(id, ctx, event, rng)
    } else if batch_385_635::IDS.contains(&id) {
        batch_385_635::on_event(id, ctx, event, rng)
    } else if batch_426_fishing::IDS.contains(&id) {
        batch_426_fishing::on_event(id, ctx, event)
    } else if batch_504_631::IDS.contains(&id) {
        batch_504_631::on_event(id, ctx, event, rng)
    } else if batch_601_633::IDS.contains(&id) {
        batch_601_633::on_event(id, ctx, event, rng)
    } else if batch_605_616::IDS.contains(&id) {
        batch_605_616::on_event(id, ctx, event, rng)
    } else if batch_repeatable_300_631::IDS.contains(&id) {
        batch_repeatable_300_631::on_event(id, ctx, event, rng)
    } else {
        MidQuestOutcome::none()
    }
}

pub fn on_talk(
    id: i32,
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if batch_021_025::IDS.contains(&id) {
        batch_021_025::on_talk(id, ctx, npc_id)
    } else if batch_027_053::IDS.contains(&id) {
        batch_027_053::on_talk(id, ctx, npc_id)
    } else if batch_070_100::IDS.contains(&id) {
        batch_070_100::on_talk(id, ctx, npc_id)
    } else if batch_201_255::IDS.contains(&id) {
        batch_201_255::on_talk(id, ctx, npc_id)
    } else if batch_234_247::IDS.contains(&id) {
        batch_234_247::on_talk(id, ctx, npc_id)
    } else if batch_267_327::IDS.contains(&id) {
        batch_267_327::on_talk(id, ctx, npc_id, rng)
    } else if batch_329_357::IDS.contains(&id) {
        batch_329_357::on_talk(id, ctx, npc_id, rng)
    } else if batch_330_334::IDS.contains(&id) {
        batch_330_334::on_talk(id, ctx, npc_id, rng)
    } else if batch_337_348::IDS.contains(&id) {
        batch_337_348::on_talk(id, ctx, npc_id)
    } else if batch_340_378::IDS.contains(&id) {
        batch_340_378::on_talk(id, ctx, npc_id, rng)
    } else if batch_359_386::IDS.contains(&id) {
        batch_359_386::on_talk(id, ctx, npc_id)
    } else if batch_373::IDS.contains(&id) {
        batch_373::on_talk(id, ctx, npc_id)
    } else if batch_385_635::IDS.contains(&id) {
        batch_385_635::on_talk(id, ctx, npc_id, rng)
    } else if batch_426_fishing::IDS.contains(&id) {
        batch_426_fishing::on_talk(id, ctx, npc_id)
    } else if batch_504_631::IDS.contains(&id) {
        batch_504_631::on_talk(id, ctx, npc_id)
    } else if batch_601_633::IDS.contains(&id) {
        batch_601_633::on_talk(id, ctx, npc_id, rng)
    } else if batch_605_616::IDS.contains(&id) {
        batch_605_616::on_talk(id, ctx, npc_id)
    } else if batch_repeatable_300_631::IDS.contains(&id) {
        batch_repeatable_300_631::on_talk(id, ctx, npc_id)
    } else {
        MidQuestOutcome::none()
    }
}

pub fn on_attack(
    id: i32,
    ctx: &MidQuestContext,
    npc_id: i32,
    damage: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if batch_234_247::IDS.contains(&id) {
        batch_234_247::on_attack(id, ctx, npc_id, damage)
    } else if batch_337_348::IDS.contains(&id) {
        batch_337_348::on_attack(id, ctx, npc_id, damage, rng)
    } else if batch_359_386::IDS.contains(&id) {
        batch_359_386::on_attack(id, ctx, npc_id, damage, rng)
    } else if batch_605_616::IDS.contains(&id) {
        batch_605_616::on_attack(id, ctx, npc_id)
    } else {
        MidQuestOutcome::none()
    }
}

pub fn on_incoming_npc_skill(
    id: i32,
    ctx: &MidQuestContext,
    npc_id: i32,
    skill_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if batch_359_386::IDS.contains(&id) {
        batch_359_386::on_incoming_npc_skill(id, ctx, npc_id, skill_id, rng)
    } else {
        MidQuestOutcome::none()
    }
}

pub fn on_kill(
    id: i32,
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if batch_021_025::IDS.contains(&id) {
        batch_021_025::on_kill(id, ctx, npc_id, rng)
    } else if batch_027_053::IDS.contains(&id) {
        batch_027_053::on_kill(id, ctx, npc_id, rng)
    } else if batch_070_100::IDS.contains(&id) {
        batch_070_100::on_kill(id, ctx, npc_id)
    } else if batch_201_255::IDS.contains(&id) {
        batch_201_255::on_kill(id, ctx, npc_id)
    } else if batch_234_247::IDS.contains(&id) {
        batch_234_247::on_kill(id, ctx, npc_id)
    } else if batch_267_327::IDS.contains(&id) {
        batch_267_327::on_kill(id, ctx, npc_id, rng)
    } else if batch_329_357::IDS.contains(&id) {
        batch_329_357::on_kill(id, ctx, npc_id, rng)
    } else if batch_330_334::IDS.contains(&id) {
        batch_330_334::on_kill(id, ctx, npc_id, rng)
    } else if batch_337_348::IDS.contains(&id) {
        batch_337_348::on_kill(id, ctx, npc_id, rng)
    } else if batch_340_378::IDS.contains(&id) {
        batch_340_378::on_kill(id, ctx, npc_id, rng)
    } else if batch_359_386::IDS.contains(&id) {
        batch_359_386::on_kill(id, ctx, npc_id, rng)
    } else if batch_373::IDS.contains(&id) {
        batch_373::on_kill(id, ctx, npc_id, rng)
    } else if batch_385_635::IDS.contains(&id) {
        batch_385_635::on_kill(id, ctx, npc_id, rng)
    } else if batch_426_fishing::IDS.contains(&id) {
        batch_426_fishing::on_kill(id, ctx, npc_id, rng)
    } else if batch_504_631::IDS.contains(&id) {
        batch_504_631::on_kill(id, ctx, npc_id, rng)
    } else if batch_601_633::IDS.contains(&id) {
        batch_601_633::on_kill(id, ctx, npc_id, rng)
    } else if batch_605_616::IDS.contains(&id) {
        batch_605_616::on_kill(id, ctx, npc_id, rng)
    } else if batch_repeatable_300_631::IDS.contains(&id) {
        batch_repeatable_300_631::on_kill(id, ctx, npc_id, rng)
    } else {
        MidQuestOutcome::none()
    }
}

pub fn on_abort(id: i32, ctx: &MidQuestContext) -> MidQuestOutcome {
    if batch_021_025::IDS.contains(&id) {
        batch_021_025::on_abort(id, ctx)
    } else if batch_027_053::IDS.contains(&id) {
        batch_027_053::on_abort(id, ctx)
    } else if batch_070_100::IDS.contains(&id) {
        batch_070_100::on_abort(id, ctx)
    } else if batch_201_255::IDS.contains(&id) {
        batch_201_255::on_abort(id, ctx)
    } else if batch_234_247::IDS.contains(&id) {
        batch_234_247::on_abort(id, ctx)
    } else if batch_267_327::IDS.contains(&id) {
        batch_267_327::on_abort(id, ctx)
    } else if batch_329_357::IDS.contains(&id) {
        batch_329_357::on_abort(id, ctx)
    } else if batch_330_334::IDS.contains(&id) {
        batch_330_334::on_abort(id, ctx)
    } else if batch_337_348::IDS.contains(&id) {
        batch_337_348::on_abort(id, ctx)
    } else if batch_340_378::IDS.contains(&id) {
        batch_340_378::on_abort(id, ctx)
    } else if batch_359_386::IDS.contains(&id) {
        batch_359_386::on_abort(id, ctx)
    } else if batch_373::IDS.contains(&id) {
        batch_373::on_abort(id, ctx)
    } else if batch_385_635::IDS.contains(&id) {
        batch_385_635::on_abort(id, ctx)
    } else if batch_426_fishing::IDS.contains(&id) {
        batch_426_fishing::on_abort(id, ctx)
    } else if batch_504_631::IDS.contains(&id) {
        batch_504_631::on_abort(id, ctx)
    } else if batch_601_633::IDS.contains(&id) {
        batch_601_633::on_abort(id, ctx)
    } else if batch_605_616::IDS.contains(&id) {
        batch_605_616::on_abort(id, ctx)
    } else if batch_repeatable_300_631::IDS.contains(&id) {
        batch_repeatable_300_631::on_abort(id, ctx)
    } else {
        MidQuestOutcome::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixed_rng(val: f64) -> impl FnMut() -> f64 {
        move || val
    }

    #[test]
    fn all_mid_quests_have_unique_ids_and_valid_meta() {
        let ids = all_ids();
        assert_eq!(ids.len(), 145);
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 145);
        for id in ids {
            let m = meta(id).expect("meta must exist for listed mid quest");
            assert_eq!(m.id, id);
            assert!(!m.name.is_empty());
            assert!(!m.npcs.is_empty());
            assert!(!m.start_npcs.is_empty());
        }
        assert!(meta(999_999).is_none());
        assert_eq!(event_npcs(999_999, "start"), MidEventNpcs::None);
        assert!(!can_talk(999_999, &MidQuestContext::default()));
    }

    #[test]
    fn q275_tracker_spawn_preserves_live_vars_on_second_step() {
        let mut ctx = MidQuestContext {
            status: QuestStatus::Started,
            level: 15,
            race: 3,
            ..Default::default()
        };
        ctx.variables.insert("cond".to_owned(), "1".to_owned());
        ctx.item_counts.insert(1478, 20);
        let out = on_kill(275, &ctx, 316, &mut fixed_rng(0.05));
        let steps: Vec<&MidStepSpec> = out
            .actions
            .iter()
            .filter_map(|a| match a {
                MidQuestAction::ApplyStep(s) => Some(s),
                _ => None,
            })
            .collect();
        assert_eq!(steps.len(), 2);
        assert!(!steps[0].preserve_live_vars);
        assert!(steps[1].preserve_live_vars);
        assert!(out
            .actions
            .iter()
            .any(|a| matches!(a, MidQuestAction::SpawnAtNpc { npc_id: 5043, .. })));
    }

    #[test]
    fn q350_gives_crystal_and_renders_post_grant_progress() {
        let mut ctx = MidQuestContext {
            status: QuestStatus::Started,
            level: 45,
            ..Default::default()
        };
        ctx.variables.insert("cond".to_owned(), "1".to_owned());
        let out = on_event(350, &ctx, "7115_red", &mut fixed_rng(0.5));
        assert!(out
            .actions
            .iter()
            .any(|a| matches!(a, MidQuestAction::GiveItem { item_id: 4629, amount: 1 })));
        let html = out.html.expect("Q350 red event returns HTML");
        assert!(html.contains("You already carry a soul crystal"));
        assert!(!html.contains("7115_red"));

        // Paired negative control: clicking again while holding crystal emits no GiveItem.
        ctx.item_counts.insert(4629, 1);
        let already = on_event(350, &ctx, "7115_red", &mut fixed_rng(0.5));
        assert!(already.actions.is_empty());
        assert!(already
            .html
            .expect("already-carrying HTML")
            .contains("You already carry a soul crystal"));

        let abort = on_abort(350, &ctx);
        assert!(abort
            .actions
            .iter()
            .any(|a| matches!(a, MidQuestAction::Abandon { .. })));
    }

    #[test]
    fn q333_continue_caps_claw_sets_and_clamps_negative_counts() {
        let mut ctx = MidQuestContext {
            status: QuestStatus::Started,
            level: 40,
            ..Default::default()
        };
        ctx.variables.insert("cond".to_owned(), "1".to_owned());
        ctx.item_counts.insert(3675, 10_000_000);
        let mut rng_calls = 0usize;
        let out = on_event(333, &ctx, "continue", &mut || {
            rng_calls += 1;
            0.25
        });
        assert_eq!(rng_calls, 10_000);
        let step = out
            .actions
            .iter()
            .find_map(|a| match a {
                MidQuestAction::ApplyStep(s) => Some(s),
                _ => None,
            })
            .expect("continue must emit ApplyStep");
        assert_eq!(step.takes, vec![(3675, 100_000)]);
        assert!(step.gives.contains(&(3676, 10_000)));

        // Direct Rust caller negative count clamping check.
        let mut neg = MidQuestContext::default();
        neg.item_counts.insert(3675, -50);
        assert_eq!(neg.count(3675), 0);
    }

    #[test]
    fn wolf_quiz_json_rejects_malformed_and_q419_handles_corrupt_quiz_var() {
        assert!(parse_wolf_quiz_json("not json").is_err());
        assert!(parse_wolf_quiz_json("{}").is_err());
        assert!(parse_wolf_quiz_json(r#"{"questions":[{"id":"bad","text":"q","answers":[]}]}"#).is_err());
        let ok = parse_wolf_quiz_json(
            r#"{"questions":[{"id":1,"text":"Q1?","answers":[{"text":"A","correct":true}]}],"tutorials":{"7256":"Tip"}}"#,
        )
        .expect("valid wolf quiz JSON must parse");
        assert_eq!(ok.questions.len(), 1);
        assert_eq!(ok.tutorials.get(&7256).map(String::as_str), Some("Tip"));

        // Corrupt variables["quiz"] must not panic and must return safe fallback/None.
        let mut ctx = MidQuestContext {
            status: QuestStatus::Started,
            level: 20,
            race: 0,
            ..Default::default()
        };
        ctx.variables.insert("cond".to_owned(), "3".to_owned());
        ctx.variables.insert("quiz".to_owned(), "{corrupt".to_owned());
        let talk = on_talk(419, &ctx, 7731, &mut fixed_rng(0.5));
        assert!(talk
            .html
            .expect("fallback HTML")
            .contains("Speak to the animal lovers"));
        let ans = on_event(419, &ctx, "answer_0_1_0", &mut fixed_rng(0.5));
        assert!(ans.actions.is_empty());
        assert!(ans.html.is_none());
    }

    #[test]
    fn q422_repent_computes_pk_transition_and_remaining_html() {
        let mut ctx = MidQuestContext {
            status: QuestStatus::Started,
            level: 40,
            pk_count: 10,
            sin_eater_level: 42,
            sin_eater_summoned: false,
            ..Default::default()
        };
        ctx.variables.insert("cond".to_owned(), "16".to_owned());
        ctx.variables.insert("level".to_owned(), "40".to_owned());
        ctx.item_counts.insert(4425, 1);

        let out = on_event(422, &ctx, "repent", &mut fixed_rng(0.3));
        // rng_int(10, 0.3) = 3 => removed = 4 => next_pk = 6
        let step = out
            .actions
            .iter()
            .find_map(|a| match a {
                MidQuestAction::ApplyStep(s) => Some(s),
                _ => None,
            })
            .expect("repent must emit ApplyStep");
        assert_eq!(step.pk, Some((10, 6)));
        assert_eq!(step.status, QuestStatus::Started);
        assert!(out.html.expect("repent HTML").contains("4 of your sins. 6 remain."));
    }

    #[test]
    fn q635_passage_checks_limit_and_teleports_to_outpost() {
        let mut ctx = MidQuestContext {
            status: QuestStatus::Created,
            level: 40,
            active_npc_talk_id: 8494,
            active_quest_count: 24,
            ..Default::default()
        };
        ctx.item_counts.insert(7079, 5);
        let blocked = on_event(635, &ctx, "passage", &mut fixed_rng(0.5));
        assert!(blocked.actions.is_empty());

        ctx.active_quest_count = 5;
        let ok = on_event(635, &ctx, "passage", &mut fixed_rng(0.5));
        assert!(ok.actions.iter().any(|a| matches!(
            a,
            MidQuestAction::Teleport {
                x: -114790,
                y: -180576,
                z: -6781
            }
        )));
    }

    #[test]
    fn series_600_quests_enforce_level_gates_drops_and_rewards() {
        let cases: &[(i32, i32, i32, i32, i32, i64, &str)] = &[
            (601, 8683, 1306, 71, 7188, 100, "reward"),
            (602, 8683, 1304, 68, 7189, 100, "reward"),
            (617, 8539, 1381, 74, 7264, 1000, "reward"),
            (626, 8517, 1520, 60, 7169, 300, "reward_adena"),
            (632, 8522, 1568, 63, 7542, 200, "reward"),
            (633, 8388, 1557, 65, 7544, 200, "reward"),
        ];
        for &(qid, npc, mob, min_lv, qitem, cap, rew_ev) in cases {
            let low = MidQuestContext { status: QuestStatus::Created, level: min_lv - 1, quest_adena_rate: 1.0, ..Default::default() };
            assert!(on_event(qid, &low, "start", &mut fixed_rng(0.0)).actions.is_empty(), "Q{qid} below level must reject");
            let ok = MidQuestContext { status: QuestStatus::Created, level: min_lv, quest_adena_rate: 1.0, ..Default::default() };
            assert!(on_talk(qid, &ok, npc, &mut fixed_rng(0.0)).html.is_some_and(|h| h.contains(&format!("quest {qid} start"))), "Q{qid} eligible talk must offer start link");
            let start = on_event(qid, &ok, "start", &mut fixed_rng(0.0));
            assert!(!start.actions.is_empty(), "Q{qid} eligible must start");
            let mut farming = MidQuestContext { status: QuestStatus::Started, level: min_lv, quest_adena_rate: 1.0, ..Default::default() };
            farming.variables.insert("cond".to_owned(), "1".to_owned());
            farming.item_counts.insert(qitem, cap - 1);
            let kill = on_kill(qid, &farming, mob, &mut fixed_rng(0.0));
            assert!(!kill.actions.is_empty(), "Q{qid} kill must drop {qitem}");
            let mut ready = farming.clone();
            ready.variables.insert("cond".to_owned(), "2".to_owned());
            ready.item_counts.insert(qitem, cap);
            let rew = on_event(qid, &ready, rew_ev, &mut fixed_rng(0.9));
            let step = rew.actions.iter().find_map(|a| match a { MidQuestAction::ApplyStep(s) => Some(s), _ => None }).expect("reward step");
            assert!(step.takes.contains(&(qitem, cap)), "Q{qid} reward must consume {qitem}");
            assert!(!step.gives.is_empty(), "Q{qid} reward must grant items/adena");
            assert_eq!(on_talk(qid, &ready, 99999, &mut fixed_rng(0.0)).html, None, "Q{qid} wrong NPC ignored");
        }
        // Q618 multi-NPC flow: Klein -> Hilda -> kill -> refine -> Klein
        let mut q618 = MidQuestContext { status: QuestStatus::Created, level: 60, ..Default::default() };
        assert!(!on_event(618, &q618, "start", &mut fixed_rng(0.0)).actions.is_empty());
        q618.status = QuestStatus::Started;
        q618.variables.insert("cond".to_owned(), "1".to_owned());
        assert!(!on_event(618, &q618, "hilda_accept", &mut fixed_rng(0.0)).actions.is_empty());
        q618.variables.insert("cond".to_owned(), "2".to_owned());
        q618.item_counts.insert(7265, 49);
        assert!(!on_kill(618, &q618, 1274, &mut fixed_rng(0.0)).actions.is_empty());
        q618.variables.insert("cond".to_owned(), "3".to_owned());
        q618.item_counts.insert(7265, 50);
        assert!(!on_event(618, &q618, "refine", &mut fixed_rng(0.0)).actions.is_empty());
        q618.variables.insert("cond".to_owned(), "4".to_owned());
        q618.item_counts.insert(7266, 1);
        let fin618 = on_event(618, &q618, "finish", &mut fixed_rng(0.0));
        assert!(fin618.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives.contains(&(7267, 1)))));
        // Q623 & Q624 triple-item turn-ins
        let mut q623 = MidQuestContext { status: QuestStatus::Started, level: 71, quest_adena_rate: 1.0, ..Default::default() };
        q623.variables.insert("cond".to_owned(), "2".to_owned());
        for iid in [7199, 7200, 7201] { q623.item_counts.insert(iid, 100); }
        let r623 = on_event(623, &q623, "reward", &mut fixed_rng(0.9));
        assert!(r623.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.exp == 230_000 && s.sp == 18_250)));
        let mut q624 = MidQuestContext { status: QuestStatus::Started, level: 73, ..Default::default() };
        q624.variables.insert("cond".to_owned(), "3".to_owned());
        for iid in [7202, 7203, 7204] { q624.item_counts.insert(iid, 50); }
        let r624 = on_event(624, &q624, "reward", &mut fixed_rng(0.0));
        assert!(r624.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives.contains(&(7205, 1)) && s.gives.contains(&(7080, 1)))));
        // Q627 Necromancer -> Enfeux -> Necromancer
        let mut q627 = MidQuestContext { status: QuestStatus::Started, level: 60, quest_adena_rate: 1.0, ..Default::default() };
        q627.variables.insert("cond".to_owned(), "2".to_owned());
        q627.item_counts.insert(7171, 300);
        assert!(on_event(627, &q627, "seal", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives.contains(&(7170, 1)))));
        q627.item_counts.insert(7170, 1);
        assert!(on_event(627, &q627, "enfeux", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives.contains(&(7172, 1)))));
        q627.item_counts.insert(7172, 1);
        assert!(on_event(627, &q627, "reward_enria", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives.contains(&(4042, 6)))));
        // Q626 consumes all collected Blood of Saint (>300) on completion.
        let mut q626_over = MidQuestContext { status: QuestStatus::Started, level: 60, quest_adena_rate: 1.0, ..Default::default() };
        q626_over.variables.insert("cond".to_owned(), "2".to_owned());
        q626_over.item_counts.insert(7169, 305);
        assert!(on_event(626, &q626_over, "reward_exp", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(7169, 305)])));
        assert!(on_event(626, &q626_over, "reward_adena", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(7169, 305)])));
        // Q632 quit clears both quest items (preventing re-accept soft-lock) and cond=1 with 200 hearts can still turn in.
        let mut q632_full = MidQuestContext { status: QuestStatus::Started, level: 63, quest_adena_rate: 1.0, ..Default::default() };
        q632_full.variables.insert("cond".to_owned(), "1".to_owned());
        q632_full.item_counts.insert(7542, 200);
        q632_full.item_counts.insert(7543, 7);
        assert!(on_talk(632, &q632_full, 8522, &mut fixed_rng(0.0)).html.is_some_and(|h| h.contains("quest 632 reward")));
        assert!(on_event(632, &q632_full, "reward", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(7542, 200)])));
        assert!(on_event(632, &q632_full, "quit", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(7542, 200), (7543, 7)] && s.status == QuestStatus::Created)));
        // Q633 quit clears both quest items and cond=1 with 200 rib bones can still turn in.
        let mut q633_full = MidQuestContext { status: QuestStatus::Started, level: 65, quest_adena_rate: 1.0, ..Default::default() };
        q633_full.variables.insert("cond".to_owned(), "1".to_owned());
        q633_full.item_counts.insert(7544, 200);
        q633_full.item_counts.insert(7545, 5);
        assert!(on_talk(633, &q633_full, 8388, &mut fixed_rng(0.0)).html.is_some_and(|h| h.contains("quest 633 reward")));
        assert!(on_event(633, &q633_full, "reward", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(7544, 200)])));
        assert!(on_event(633, &q633_full, "quit", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(7544, 200), (7545, 5)] && s.status == QuestStatus::Created)));
    }

    #[test]
    fn saga_quests_70_through_100_gates_progression_and_rewards() {
        for qid in 70..=100 {
            let m = meta(qid).unwrap_or_else(|| panic!("missing meta for Q{qid}"));
            let (parent_cls, target_cls) = saga_target_class(qid).expect("saga class pair");
            assert_ne!(parent_cls, target_cls);
            let starter = m.start_npcs[0];
            assert!(!m.kill_npcs.is_empty(), "Q{qid} missing kill_npcs");

            // Negative controls: under-level & wrong class rejected.
            let low_lvl = MidQuestContext {
                status: QuestStatus::Created,
                level: 75,
                class_id: parent_cls,
                active_npc_talk_id: starter,
                ..Default::default()
            };
            assert!(!can_talk(qid, &low_lvl), "Q{qid} must reject Lv75");
            assert!(on_event(qid, &low_lvl, "start", &mut fixed_rng(0.0)).actions.is_empty());

            let wrong_cls = MidQuestContext {
                status: QuestStatus::Created,
                level: 76,
                class_id: parent_cls + 1,
                active_npc_talk_id: starter,
                ..Default::default()
            };
            assert!(!can_talk(qid, &wrong_cls), "Q{qid} must reject wrong class");
            assert!(on_event(qid, &wrong_cls, "start", &mut fixed_rng(0.0)).actions.is_empty());

            // Positive control: accept -> helper -> tablets 1..6 -> Halisha -> finish.
            let ok_start = MidQuestContext {
                status: QuestStatus::Created,
                level: 76,
                class_id: parent_cls,
                active_npc_talk_id: starter,
                ..Default::default()
            };
            assert!(can_talk(qid, &ok_start));
            let acc = on_event(qid, &ok_start, "start", &mut fixed_rng(0.0));
            assert!(acc.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.status == QuestStatus::Started && s.variables.get("cond").map(String::as_str) == Some("1"))));

            // Boss shortcut at cond 6 awards Resonance Amulet 4 and moves to cond 7.
            let idx = qid - 70;
            let a4 = 7268 + 3 * 31 + idx;
            let mut cond6 = MidQuestContext {
                status: QuestStatus::Started,
                level: 76,
                class_id: parent_cls,
                ..Default::default()
            };
            cond6.variables.insert("cond".to_owned(), "6".to_owned());
            let boss_drop = on_kill(qid, &cond6, 10339, &mut fixed_rng(0.0));
            assert!(boss_drop.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives.contains(&(a4, 1)) && s.variables.get("cond").map(String::as_str) == Some("7"))));

            // Subclass negative control: Saga refused on active subclass.
            let sub_ctx = MidQuestContext {
                status: QuestStatus::Created,
                level: 76,
                class_id: parent_cls,
                is_subclass: true,
                active_npc_talk_id: starter,
                ..Default::default()
            };
            assert!(!can_talk(qid, &sub_ctx), "Q{qid} must refuse subclass");
            assert!(on_event(qid, &sub_ctx, "start", &mut fixed_rng(0.0)).actions.is_empty());

            // Finish at cond 11 grants 5M Adena, Book of Giants (6622), 2,299,404 EXP, and atomic class promotion.
            let mut cond11 = MidQuestContext {
                status: QuestStatus::Started,
                level: 76,
                class_id: parent_cls,
                active_npc_talk_id: starter,
                ..Default::default()
            };
            cond11.variables.insert("cond".to_owned(), "11".to_owned());
            let fin = on_event(qid, &cond11, "finish", &mut fixed_rng(0.0));
            assert!(fin.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.status == QuestStatus::Completed && s.exp == 2_299_404 && s.gives.contains(&(57, 5_000_000)) && s.gives.contains(&(6622, 1)) && s.promote_class_to == Some(target_cls))));
        }

        // Q70 full tablet chain, wisdom_step 7081 requirement, >=700 mark conversion, and abort preservation.
        let mut q70 = MidQuestContext { status: QuestStatus::Started, level: 76, class_id: 5, active_npc_talk_id: 8277, ..Default::default() };
        q70.variables.insert("cond".to_owned(), "1".to_owned());
        assert!(on_event(70, &q70, "helper_exchange", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(7268, 1)])));
        q70.variables.insert("cond".to_owned(), "2".to_owned());
        q70.active_npc_talk_id = 8646;
        q70.item_counts.insert(7268, 1);
        assert!(on_event(70, &q70, "tablet_1", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(7268, 1)] && s.gives == vec![(7299, 1)])));
        q70.variables.insert("cond".to_owned(), "6".to_owned());
        q70.item_counts.insert(7485, 705);
        let mark_conv = on_kill(70, &q70, 1646, &mut fixed_rng(0.0));
        assert!(mark_conv.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(7485, 705)] && s.gives == vec![(7361, 1)] && s.variables.get("cond").map(String::as_str) == Some("7"))), "have>=700 must convert all marks instead of returning none()");
        q70.variables.insert("cond".to_owned(), "8".to_owned());
        q70.active_npc_talk_id = 8277;
        assert!(on_event(70, &q70, "wisdom_step", &mut fixed_rng(0.0)).actions.is_empty(), "wisdom_step must reject missing 7081");
        q70.item_counts.insert(7081, 1);
        assert!(on_event(70, &q70, "wisdom_step", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(7081, 1)] && s.gives == vec![(7392, 1)])));
        let abort70 = on_abort(70, &q70);
        assert!(abort70.actions.iter().any(|a| matches!(a, MidQuestAction::Abandon { quest_items } if !quest_items.contains(&7521) && !quest_items.contains(&7081))), "abort must not strip reusable 7521 or 7081");
    }

    #[test]
    fn subclass_noblesse_and_fishing_shot_quests_behave_canonically() {
        // Q234 negative: Lv74 refused; equipped B-grade weapon refused; unequipped swap grants Star of Destiny (5011).
        let q234_low = MidQuestContext { level: 74, active_npc_talk_id: 8002, ..Default::default() };
        assert!(!can_talk(234, &q234_low));
        assert!(on_event(234, &q234_low, "start", &mut fixed_rng(0.0)).actions.is_empty());

        let mut q234_swap = MidQuestContext { status: QuestStatus::Started, level: 75, active_npc_talk_id: 8002, ..Default::default() };
        q234_swap.variables.insert("cond".to_owned(), "10".to_owned());
        q234_swap.item_counts.insert(79, 1);
        q234_swap.item_counts.insert(1460, 984);
        assert!(on_event(234, &q234_swap, "pick_b_79", &mut fixed_rng(0.0)).html.is_some_and(|h| h.contains("Unequip")), "equipped weapon must be refused");
        assert!(on_event(234, &q234_swap, "swap_79_80", &mut fixed_rng(0.0)).actions.is_empty(), "equipped weapon swap must fail");
        q234_swap.unequipped_item_counts.insert(79, 1);
        q234_swap.item_counts.insert(1460, 983);
        assert!(on_event(234, &q234_swap, "swap_79_80", &mut fixed_rng(0.0)).actions.is_empty(), "must require 984 B-crystals");
        q234_swap.item_counts.insert(1460, 984);
        let swapped = on_event(234, &q234_swap, "swap_79_80", &mut fixed_rng(0.0));
        assert!(swapped.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.status == QuestStatus::Completed && s.takes == vec![(79, 1), (1460, 984)] && s.gives == vec![(80, 1), (5011, 1)])));

        // Q235 requires Star of Destiny (5011) on both start and finish; full mixing flow -> Scroll: Enchant Weapon (A) (729).
        let q235_no_star = MidQuestContext { level: 75, active_npc_talk_id: 7721, ..Default::default() };
        assert!(!can_talk(235, &q235_no_star));
        let mut q235 = MidQuestContext { status: QuestStatus::Started, level: 75, active_npc_talk_id: 7166, ..Default::default() };
        q235.variables.insert("cond".to_owned(), "1".to_owned());
        assert!(on_event(235, &q235, "wesley_tip", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.variables.get("cond").map(String::as_str) == Some("2"))));
        q235.variables.insert("cond".to_owned(), "2".to_owned());
        q235.active_npc_talk_id = 8149;
        q235.item_counts.insert(6029, 1);
        q235.item_counts.insert(6019, 1);
        assert!(on_event(235, &q235, "mix_silver", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(6320, 1)])));
        q235.variables.insert("cond".to_owned(), "6".to_owned());
        q235.item_counts.insert(6320, 1);
        q235.item_counts.insert(6321, 1);
        q235.item_counts.insert(6318, 1);
        assert!(on_event(235, &q235, "mix_elixir", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(6319, 1)])));
        q235.variables.insert("cond".to_owned(), "7".to_owned());
        q235.active_npc_talk_id = 7721;
        q235.item_counts.insert(6319, 1);
        assert!(on_event(235, &q235, "finish", &mut fixed_rng(0.0)).actions.is_empty(), "Q235 finish must require 5011");
        q235.item_counts.insert(5011, 1);
        let r235 = on_event(235, &q235, "finish", &mut fixed_rng(0.0));
        assert!(r235.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.status == QuestStatus::Completed && s.takes == vec![(6319, 1), (5011, 1)] && s.gives == vec![(729, 1)])));

        // Q241..Q247 subclass gate, prereq letters retained across start/abort, consumed only on finish.
        assert!(!can_talk(241, &MidQuestContext { level: 50, is_subclass: false, ..Default::default() }));
        assert!(!can_talk(241, &MidQuestContext { level: 49, is_subclass: true, ..Default::default() }));
        assert!(can_talk(241, &MidQuestContext { level: 50, is_subclass: true, ..Default::default() }));
        for (qid, lvl, npc, letter) in [(242, 60, 8742, 7677), (246, 65, 8740, 7678), (247, 75, 8740, 7679)] {
            let mut st_ctx = MidQuestContext { level: lvl, is_subclass: true, active_npc_talk_id: npc, ..Default::default() };
            assert!(!can_talk(qid, &st_ctx), "Q{qid} must require letter {letter}");
            st_ctx.item_counts.insert(letter, 1);
            let started = on_event(qid, &st_ctx, "start", &mut fixed_rng(0.0));
            assert!(started.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes.is_empty())), "Q{qid} start must not consume letter {letter}");
            assert!(on_abort(qid, &st_ctx).actions.iter().any(|a| matches!(a, MidQuestAction::Abandon { quest_items } if !quest_items.contains(&letter))), "Q{qid} abort must preserve letter {letter}");
        }
        let mut q247_fin = MidQuestContext { status: QuestStatus::Started, level: 75, is_subclass: true, active_npc_talk_id: 8745, ..Default::default() };
        q247_fin.variables.insert("cond".to_owned(), "1".to_owned());
        assert!(on_event(247, &q247_fin, "finish", &mut fixed_rng(0.0)).actions.is_empty(), "Q247 finish must require 7679");
        q247_fin.item_counts.insert(7679, 1);
        let r247_fin = on_event(247, &q247_fin, "finish", &mut fixed_rng(0.0));
        assert!(r247_fin.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.status == QuestStatus::Completed && s.takes == vec![(7679, 1)] && s.gives == vec![(7694, 1)] && s.exp == 93_836 && s.grant_noblesse)));

        // Q242 cond=10 at Fallen Unicorn (8746) allows re-summoning White Unicorn (8747) to prevent soft-locks.
        let mut q242_respawn = MidQuestContext { status: QuestStatus::Started, level: 60, is_subclass: true, active_npc_talk_id: 8746, ..Default::default() };
        q242_respawn.variables.insert("cond".to_owned(), "10".to_owned());
        assert!(on_talk(242, &q242_respawn, 8746, &mut fixed_rng(0.0)).html.is_some_and(|h| h.contains("summon_white_unicorn")));
        let r242_spawn = on_event(242, &q242_respawn, "summon_white_unicorn", &mut fixed_rng(0.0));
        assert!(r242_spawn.actions.iter().any(|a| matches!(a, MidQuestAction::SpawnAtNpc { npc_id: 8747, despawn_delay: 120_000 })));

        // Q426 Fishing Shot: repeatable, drops Sweet Fluid (7586), exchanges exact rates, rejects 0 fluid.
        let mut q426 = MidQuestContext { status: QuestStatus::Started, level: 1, active_npc_talk_id: 8578, ..Default::default() };
        q426.variables.insert("cond".to_owned(), "1".to_owned());
        assert!(on_event(426, &q426, "exchange_d", &mut fixed_rng(0.0)).actions.is_empty(), "must refuse 0 Sweet Fluid");
        assert!(on_kill(426, &q426, 74, &mut fixed_rng(0.25)).actions.is_empty(), "miss roll must not drop Sweet Fluid");
        let drop = on_kill(426, &q426, 74, &mut fixed_rng(0.24));
        assert!(drop.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(7586, 1)])));
        q426.item_counts.insert(7586, 2);
        let ex_d = on_event(426, &q426, "exchange_d", &mut fixed_rng(0.0));
        assert!(ex_d.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(7586, 1)] && s.gives == vec![(6536, 40)])));
        let ex_all_s = on_event(426, &q426, "exchange_all_s", &mut fixed_rng(0.0));
        assert!(ex_all_s.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(7586, 2)] && s.gives == vec![(6540, 8)])));
    }

    #[test]
    fn q373_supplier_of_reagents_recipes_temps_and_drops() {
        let low = MidQuestContext { level: 56, active_npc_talk_id: 7166, ..Default::default() };
        assert!(!can_talk(373, &low));
        let ok = MidQuestContext { level: 57, active_npc_talk_id: 7166, ..Default::default() };
        let start = on_event(373, &ok, "start", &mut fixed_rng(0.0));
        assert!(start.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(5904, 1)])));

        let mut active = MidQuestContext {
            status: QuestStatus::Started,
            level: 58,
            active_npc_talk_id: 8149,
            ..Default::default()
        };
        active.variables.insert("cond".to_owned(), "1".to_owned());
        let credion_q = on_kill(373, &active, 813, &mut fixed_rng(0.7));
        assert!(credion_q.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(6019, 1)])));
        let plat_q = on_kill(373, &active, 828, &mut fixed_rng(0.8));
        assert!(plat_q.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(6019, 2)])));
        for mob in [1061, 822, 1115, 1111, 1066] {
            assert!(!on_kill(373, &active, mob, &mut fixed_rng(0.0)).actions.is_empty(), "Q373 mob {mob} must drop");
        }

        // Jar refuses without Mixing Stone (5904).
        active.item_counts.insert(6023, 10);
        active.item_counts.insert(6019, 1);
        assert!(on_event(373, &active, "mix_lunargent_t1", &mut fixed_rng(0.0)).actions.is_empty());

        // With 5904: Lunargent (6029) at Salamander (100% -> 1), Ifrit (33% -> 3 / fail), Phoenix (20% -> 5 / fail).
        active.item_counts.insert(5904, 1);
        let t1 = on_event(373, &active, "mix_lunargent_t1", &mut fixed_rng(0.99));
        assert!(t1.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(6023, 10), (6019, 1)] && s.gives == vec![(6029, 1)])));
        let t2_ok = on_event(373, &active, "mix_lunargent_t2", &mut fixed_rng(0.32));
        assert!(t2_ok.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(6029, 3)])));
        let t2_fail = on_event(373, &active, "mix_lunargent_t2", &mut fixed_rng(0.34));
        assert!(t2_fail.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives.is_empty() && s.takes == vec![(6023, 10), (6019, 1)])));
        let t3_ok = on_event(373, &active, "mix_lunargent_t3", &mut fixed_rng(0.19));
        assert!(t3_ok.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(6029, 5)])));

        // Hellfire Oil (6033) recipe: 1 Fire Essence (6028) + 1 Demonic Essence (6031).
        active.item_counts.insert(6028, 1);
        active.item_counts.insert(6031, 1);
        let hf = on_event(373, &active, "mix_hellfire_oil_t1", &mut fixed_rng(0.0));
        assert!(hf.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(6028, 1), (6031, 1)] && s.gives == vec![(6033, 1)])));

        // Abort removes Mixing Stone (5904) only, preserving player reagents (6019/6029/6033).
        let abort = on_abort(373, &active);
        assert!(abort.actions.iter().any(|a| matches!(a, MidQuestAction::Abandon { quest_items } if quest_items == &vec![5904])));

        // Phoenix (t3) failure consumes ingredients without yield; quit at Wesley returns 5904.
        let t3_fail = on_event(373, &active, "mix_lunargent_t3", &mut fixed_rng(0.21));
        assert!(t3_fail.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives.is_empty() && s.takes == vec![(6023, 10), (6019, 1)])));
        active.active_npc_talk_id = 7166;
        let quit = on_event(373, &active, "quit", &mut fixed_rng(0.0));
        assert!(quit.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.status == QuestStatus::Created && s.takes == vec![(5904, 1)])));
    }

    #[test]
    fn q605_to_q616_ketra_varka_alliance_and_wisdom_stone_7081() {
        // Mutual exclusion: holding a Varka mark blocks starting Ketra alliance.
        let mut rival = MidQuestContext { level: 75, active_npc_talk_id: 8371, ..Default::default() };
        rival.item_counts.insert(7221, 1);
        assert!(!can_talk(605, &rival));
        assert!(on_event(605, &rival, "start", &mut fixed_rng(0.0)).actions.is_empty());

        // Ketra tier 5 requires 400 grunt, 400 captain, 200 officer, and Totem of Wisdom (7220).
        let mut k5 = MidQuestContext { status: QuestStatus::Started, level: 76, active_npc_talk_id: 8371, ..Default::default() };
        k5.item_counts.insert(7214, 1);
        k5.item_counts.insert(7216, 400);
        k5.item_counts.insert(7217, 400);
        k5.item_counts.insert(7218, 200);
        k5.item_counts.insert(7220, 1);
        let up = on_event(605, &k5, "upgrade", &mut fixed_rng(0.0));
        assert!(up.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(7215, 1)])));

        // Q609 (Ketra) and Q615 (Varka) both yield Divine Stone of Wisdom (7081) and preserve it on abort.
        for (qid, herald, shaman, box_id, mark, stolen, totem, enemy_mob, eye_npc) in [
            (609, 8371, 8372, 8561, 7212, 7237, 7238, 1350, 8684),
            (615, 8378, 8379, 8559, 7222, 7242, 7243, 1324, 8685),
        ] {
            let mut ctx = MidQuestContext { level: 75, active_npc_talk_id: herald, ..Default::default() };
            assert!(!can_talk(qid, &ctx), "Q{qid} must require alliance mark Lv2+");
            ctx.item_counts.insert(mark, 1);
            assert!(can_talk(qid, &ctx));
            ctx.status = QuestStatus::Started;
            ctx.variables.insert("cond".to_owned(), "2".to_owned());
            // Attacking an enemy soldier at cond=2 flips cond to 3 and spawns the eye observer.
            assert!(attack_npcs(qid).contains(&enemy_mob));
            assert!(meta(qid).unwrap().kill_npcs.contains(&enemy_mob));
            let spotted = on_attack(qid, &ctx, enemy_mob, 10, &mut fixed_rng(0.0));
            assert!(spotted.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.variables.get("cond").map(String::as_str) == Some("3"))));
            assert!(spotted.actions.iter().any(|a| matches!(a, MidQuestAction::SpawnAtActor { npc_id, despawn_delay: 10_000 } if *npc_id == eye_npc)));
            let spotted_kill = on_kill(qid, &ctx, enemy_mob, &mut fixed_rng(0.0));
            assert!(spotted_kill.actions.iter().any(|a| matches!(a, MidQuestAction::SpawnAtActor { npc_id, despawn_delay: 10_000 } if *npc_id == eye_npc)));
            // Stealing while spotted (cond=3) consumes Key of Thief without granting the stolen totem.
            ctx.variables.insert("cond".to_owned(), "3".to_owned());
            ctx.active_npc_talk_id = box_id;
            ctx.item_counts.insert(1661, 1);
            let caught = on_event(qid, &ctx, "steal", &mut fixed_rng(0.0));
            assert!(caught.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(1661, 1)] && s.gives.is_empty())));
            // Speaking to the shaman while spotted resets cond back to 2.
            ctx.active_npc_talk_id = shaman;
            let reset = on_talk(qid, &ctx, shaman, &mut fixed_rng(0.0));
            assert!(reset.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.variables.get("cond").map(String::as_str) == Some("2"))));
            // Undetected steal at cond=2 grants stolen totem and advances to cond=4.
            ctx.variables.insert("cond".to_owned(), "2".to_owned());
            ctx.active_npc_talk_id = box_id;
            ctx.item_counts.remove(&1661);
            assert!(on_event(qid, &ctx, "steal", &mut fixed_rng(0.0)).actions.is_empty(), "box requires Key of Thief (1661)");
            ctx.item_counts.insert(1661, 1);
            let stole = on_event(qid, &ctx, "steal", &mut fixed_rng(0.0));
            assert!(stole.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(1661, 1)] && s.gives == vec![(stolen, 1)] && s.variables.get("cond").map(String::as_str) == Some("4"))));
            ctx.variables.insert("cond".to_owned(), "4".to_owned());
            ctx.active_npc_talk_id = shaman;
            ctx.item_counts.insert(stolen, 1);
            let fin = on_event(qid, &ctx, "finish", &mut fixed_rng(0.0));
            assert!(fin.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(totem, 1), (7081, 1)])));
            assert!(on_abort(qid, &ctx).actions.iter().any(|a| matches!(a, MidQuestAction::Abandon { quest_items } if !quest_items.contains(&7081) && !quest_items.contains(&1661))));
        }

        // Betrayal raid bosses downgrade/strip alliance marks (Lv5..=Lv1) and cancel active faction quests.
        for (qids, marks, bosses) in [
            (605..=610, [7211, 7212, 7213, 7214, 7215], [10299, 10302]),
            (611..=616, [7221, 7222, 7223, 7224, 7225], [10309, 10312]),
        ] {
            let alliance_qid = if marks[0] == 7211 { 605 } else { 611 };
            for qid in qids.clone() {
                let kill_npcs = meta(qid).unwrap().kill_npcs;
                for boss in bosses {
                    assert!(kill_npcs.contains(&boss), "Q{qid} missing betrayal boss {boss}");
                }
            }
            for boss in bosses {
                let mut cur = marks[4];
                for &lower in &marks[..4].iter().rev().copied().collect::<Vec<_>>() {
                    let mut bctx = MidQuestContext { status: QuestStatus::Started, level: 76, ..Default::default() };
                    bctx.item_counts.insert(cur, 1);
                    let kd = on_kill(alliance_qid, &bctx, boss, &mut fixed_rng(0.0));
                    assert!(kd.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes.contains(&(cur, 1)) && s.gives == vec![(lower, 1)] && s.status == QuestStatus::Started)), "Q{alliance_qid} boss {boss} {cur}->{lower}");
                    cur = lower;
                }
                let mut bctx = MidQuestContext { status: QuestStatus::Started, level: 76, ..Default::default() };
                bctx.item_counts.insert(marks[0], 1);
                let stripped = on_kill(alliance_qid, &bctx, boss, &mut fixed_rng(0.0));
                assert!(stripped.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes.contains(&(marks[0], 1)) && s.gives.is_empty() && s.status == QuestStatus::Created)));
                for qid in qids.clone() {
                    if qid == alliance_qid {
                        continue;
                    }
                    let mut qctx = MidQuestContext { status: QuestStatus::Started, level: 76, ..Default::default() };
                    qctx.item_counts.insert(marks[2], 1);
                    let cancelled = on_kill(qid, &qctx, boss, &mut fixed_rng(0.0));
                    assert!(cancelled.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.status == QuestStatus::Created)), "Q{qid} boss {boss} must cancel quest");
                }
            }
        }

        // Dual-start exploit guard: even if Q605 is already started, holding a Varka mark blocks upgrade, talk, and kills.
        let mut dual = MidQuestContext { status: QuestStatus::Started, level: 76, active_npc_talk_id: 8371, ..Default::default() };
        dual.item_counts.insert(7221, 1);
        dual.item_counts.insert(7216, 100);
        assert!(!can_talk(605, &dual));
        assert!(on_event(605, &dual, "upgrade", &mut fixed_rng(0.0)).actions.is_empty());
        assert!(on_kill(605, &dual, 1350, &mut fixed_rng(0.0)).actions.is_empty());

        // Dynamic altar bosses are advertised in meta.quest_spawns, and aborting Q605/Q611 strips marks + badges.
        assert_eq!(meta(610).unwrap().quest_spawns, &[10316]);
        assert_eq!(meta(616).unwrap().quest_spawns, &[10306]);
        assert!(on_abort(605, &k5).actions.iter().any(|a| matches!(a, MidQuestAction::Abandon { quest_items } if (7211..=7218).all(|id| quest_items.contains(&id)))));
        assert!(on_abort(611, &k5).actions.iter().any(|a| matches!(a, MidQuestAction::Abandon { quest_items } if (7221..=7228).all(|id| quest_items.contains(&id)))));

        // Lv4/Lv5 alliance hint text names the required Valor/Wisdom totem or feather.
        for (qid, npc, mark3, mark4, valor_name, wisdom_name) in [
            (605, 8371, 7213, 7214, "Totem of Valor", "Totem of Wisdom"),
            (611, 8378, 7223, 7224, "Feather of Valor", "Feather of Wisdom"),
        ] {
            let mut h4 = MidQuestContext { status: QuestStatus::Started, level: 76, active_npc_talk_id: npc, ..Default::default() };
            h4.item_counts.insert(mark3, 1);
            assert!(on_talk(qid, &h4, npc, &mut fixed_rng(0.0)).html.is_some_and(|h| h.contains(valor_name)));
            let mut h5 = MidQuestContext { status: QuestStatus::Started, level: 76, active_npc_talk_id: npc, ..Default::default() };
            h5.item_counts.insert(mark4, 1);
            assert!(on_talk(qid, &h5, npc, &mut fixed_rng(0.0)).html.is_some_and(|h| h.contains(wisdom_name)));
        }

        // Q606/Q612 war trophy drops and exchanges require an active Alliance Mark (Lv1+).
        for (qid, elder, mark, mob, trophy, reward) in [
            (606, 8370, 7211, 1350, 7233, 7186),
            (612, 8377, 7221, 1324, 7234, 7187),
        ] {
            let mut no_mark = MidQuestContext { status: QuestStatus::Started, level: 75, active_npc_talk_id: elder, ..Default::default() };
            assert!(on_kill(qid, &no_mark, mob, &mut fixed_rng(0.0)).actions.is_empty());
            no_mark.item_counts.insert(trophy, 100);
            assert!(on_event(qid, &no_mark, "exchange", &mut fixed_rng(0.0)).actions.is_empty());

            let mut wctx = MidQuestContext { status: QuestStatus::Started, level: 75, active_npc_talk_id: elder, ..Default::default() };
            wctx.item_counts.insert(mark, 1);
            assert!(on_kill(qid, &wctx, mob, &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(trophy, 1)])));
            wctx.item_counts.insert(trophy, 100);
            assert!(on_event(qid, &wctx, "exchange", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(trophy, 100)] && s.gives == vec![(reward, 20)])));
        }

        // Q609/Q615 cond=2 box reminder mentions Key of Thief when missing.
        for (qid, box_id, mark) in [(609, 8561, 7212), (615, 8559, 7222)] {
            let mut bctx = MidQuestContext { status: QuestStatus::Started, level: 75, active_npc_talk_id: box_id, ..Default::default() };
            bctx.variables.insert("cond".to_owned(), "2".to_owned());
            bctx.item_counts.insert(mark, 1);
            assert!(on_talk(qid, &bctx, box_id, &mut fixed_rng(0.0)).html.is_some_and(|h| h.contains("Key of Thief")));
        }

        // Q607/Q608/Q613/Q614 head quests + Q610/Q616 altar-summon spirit quests (totem kept on start, consumed on summon).
        for (qid, npc, altar, mark, totem, boss, head, reward_item) in [
            (607, 8370, 0, 7213, 0, 10309, 7235, Some(7219)),
            (608, 8370, 0, 7214, 0, 10312, 7236, Some(7220)),
            (610, 8372, 8560, 7212, 7238, 10316, 7239, None),
            (613, 8377, 0, 7223, 0, 10299, 7240, Some(7229)),
            (614, 8377, 0, 7224, 0, 10302, 7241, Some(7230)),
            (616, 8379, 8558, 7222, 7243, 10306, 7244, None),
        ] {
            let mut ctx = MidQuestContext { status: QuestStatus::Started, level: 75, active_npc_talk_id: npc, ..Default::default() };
            ctx.item_counts.insert(mark, 1);
            if altar != 0 {
                // Start does not consume totem; altar summon consumes totem, sets cond=2, and spawns boss.
                let mut start_ctx = MidQuestContext { level: 75, active_npc_talk_id: npc, ..Default::default() };
                start_ctx.item_counts.insert(mark, 1);
                start_ctx.item_counts.insert(totem, 1);
                let started = on_event(qid, &start_ctx, "start", &mut fixed_rng(0.0));
                assert!(started.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes.is_empty())));
                ctx.variables.insert("cond".to_owned(), "1".to_owned());
                ctx.active_npc_talk_id = altar;
                ctx.item_counts.insert(totem, 1);
                let summoned = on_event(qid, &ctx, "summon", &mut fixed_rng(0.0));
                assert!(summoned.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(totem, 1)])));
                assert!(summoned.actions.iter().any(|a| matches!(a, MidQuestAction::SpawnAtNpc { npc_id, despawn_delay: 600_000 } if *npc_id == boss)));
                ctx.variables.insert("cond".to_owned(), "2".to_owned());
                ctx.active_npc_talk_id = npc;
            }
            let kd = on_kill(qid, &ctx, boss, &mut fixed_rng(0.0));
            assert!(kd.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(head, 1)])));
            ctx.item_counts.insert(head, 1);
            let fin = on_event(qid, &ctx, "finish", &mut fixed_rng(0.0));
            let expected_gives = reward_item.map(|id| vec![(id, 1)]).unwrap_or_default();
            assert!(fin.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.exp == 10_000 && s.gives == expected_gives)));
        }
    }

    #[test]
    fn repeatable_batch_300_to_629_and_phase_b_mob_fixes() {
        for (qid, npc, lv, mob, drop_item, cap, evt, expected_item, expected_qty) in [
            (300, 7126, 34, 577, 7139, 60, "reward", 57, 30_000),
            (431, 8042, 38, 786, 7540, 50, "reward", 7062, 25),
            (432, 8043, 31, 1103, 7541, 50, "reward", 7061, 25),
            (629, 8553, 66, 1508, 7250, 100, "reward", 7251, 20),
        ] {
            assert!(!can_talk(qid, &MidQuestContext { level: lv - 1, ..Default::default() }));
            let mut ctx = MidQuestContext { status: QuestStatus::Started, level: lv, active_npc_talk_id: npc, quest_adena_rate: 1.0, ..Default::default() };
            ctx.variables.insert("cond".to_owned(), "1".to_owned());
            let kd = on_kill(qid, &ctx, mob, &mut fixed_rng(0.0));
            assert!(kd.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(drop_item, 1)])));
            // cond=2 with count below cap must still drop and reset cond back to 1 (prevents soft-lock).
            ctx.variables.insert("cond".to_owned(), "2".to_owned());
            ctx.item_counts.insert(drop_item, cap - 2);
            let recover = on_kill(qid, &ctx, mob, &mut fixed_rng(0.0));
            assert!(recover.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(drop_item, 1)] && s.variables.get("cond").map(String::as_str) == Some("1"))));
            ctx.item_counts.insert(drop_item, cap);
            let fin = on_event(qid, &ctx, evt, &mut fixed_rng(0.0));
            assert!(fin.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(expected_item, expected_qty)])));
        }
        // Q300 random reward branches (1867 Animal Skin, 1872 Animal Bone), miss roll, and quit cleanup.
        let mut q300 = MidQuestContext { status: QuestStatus::Started, level: 34, active_npc_talk_id: 7126, quest_adena_rate: 1.0, ..Default::default() };
        q300.variables.insert("cond".to_owned(), "1".to_owned());
        assert!(on_kill(300, &q300, 577, &mut fixed_rng(0.9)).actions.is_empty());
        q300.item_counts.insert(7139, 60);
        assert!(on_event(300, &q300, "reward", &mut fixed_rng(0.4)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(1867, 50)])));
        assert!(on_event(300, &q300, "reward", &mut fixed_rng(0.9)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(1872, 50)])));
        assert!(on_event(300, &q300, "quit", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.status == QuestStatus::Created && s.takes == vec![(7139, 60)])));

        let mut q333 = MidQuestContext { status: QuestStatus::Started, level: 30, ..Default::default() };
        q333.variables.insert("part".to_owned(), "3".to_owned());
        assert!(on_kill(333, &q333, 5151, &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(3850, 4)])));
        q333.variables.insert("part".to_owned(), "4".to_owned());
        assert!(on_kill(333, &q333, 5152, &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(3851, 8)])));

        let mut q626 = MidQuestContext { status: QuestStatus::Started, level: 65, ..Default::default() };
        q626.variables.insert("cond".to_owned(), "1".to_owned());
        assert!(on_kill(626, &q626, 1520, &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(7169, 1)])));
        assert!(on_kill(627, &q626, 1520, &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(7171, 1)])));
        assert!(on_kill(626, &q626, 1658, &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(7169, 1)])));
        assert!(on_kill(627, &q626, 1658, &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(7171, 1)])));
        assert!(on_kill(626, &q626, 120, &mut fixed_rng(0.0)).actions.is_empty());
        assert!(on_kill(627, &q626, 120, &mut fixed_rng(0.0)).actions.is_empty());

        let mut q632 = MidQuestContext { status: QuestStatus::Started, level: 65, ..Default::default() };
        q632.variables.insert("cond".to_owned(), "1".to_owned());
        assert!(on_kill(632, &q632, 1550, &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(7543, 1)])));
        assert!(on_kill(632, &q632, 1569, &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(7542, 1)])));

        let mut q633 = MidQuestContext { status: QuestStatus::Started, level: 66, ..Default::default() };
        q633.variables.insert("cond".to_owned(), "1".to_owned());
        assert!(on_kill(633, &q633, 1570, &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(7545, 1)])));

        let q634 = MidQuestContext { status: QuestStatus::Started, level: 40, kill_npc_level: 40, ..Default::default() };
        assert!(on_kill(634, &q634, 1144, &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(7079, 8)])));
        assert!(on_kill(634, &q634, 1156, &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(7079, 8)])));
    }

    #[test]
    fn q327_leikan_starter_and_note_handoff() {
        let m = meta(327).expect("Q327 meta");
        assert!(m.start_npcs.contains(&7382) && m.start_npcs.contains(&7597));
        assert!(m.npcs.contains(&7382));

        let low = MidQuestContext {
            status: QuestStatus::Created,
            level: 24,
            active_npc_talk_id: 7382,
            ..Default::default()
        };
        assert!(on_event(327, &low, "accept", &mut fixed_rng(0.0)).actions.is_empty());

        let leikan = MidQuestContext {
            status: QuestStatus::Created,
            level: 25,
            active_npc_talk_id: 7382,
            ..Default::default()
        };
        let accepted = on_event(327, &leikan, "accept", &mut fixed_rng(0.0));
        assert!(accepted.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(5012, 1)])));

        let piotur_start = MidQuestContext {
            status: QuestStatus::Created,
            level: 25,
            active_npc_talk_id: 7597,
            ..Default::default()
        };
        let p_accepted = on_event(327, &piotur_start, "accept", &mut fixed_rng(0.0));
        assert!(p_accepted.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives.is_empty())));

        let mut handoff = MidQuestContext {
            status: QuestStatus::Started,
            level: 25,
            active_npc_talk_id: 7597,
            ..Default::default()
        };
        handoff.item_counts.insert(5012, 1);
        let handed = on_talk(327, &handoff, 7597, &mut fixed_rng(0.0));
        assert!(handed.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(5012, 1)])));
    }

    #[test]
    fn q635_acolytes_enter_and_return_to_matching_oracle() {
        let m = meta(635).expect("Q635 meta");
        for id in (8127..=8131).chain(8137..=8141) {
            assert!(m.start_npcs.contains(&id), "Q635 missing acolyte {id}");
        }
        let mut ctx = MidQuestContext {
            status: QuestStatus::Created,
            level: 40,
            active_npc_talk_id: 8127,
            active_quest_count: 5,
            ..Default::default()
        };
        ctx.item_counts.insert(7079, 5);
        let entered = on_event(635, &ctx, "passage", &mut fixed_rng(0.0));
        assert!(entered.actions.iter().any(|a| matches!(
            a,
            MidQuestAction::Teleport { x: -114790, y: -180576, z: -6781 }
        )));
        let keeper = entered.actions.iter().find_map(|a| match a {
            MidQuestAction::ApplyStep(s) => s.variables.get("keeper").cloned(),
            _ => None,
        }).expect("keeper var set");

        let mut return_ctx = MidQuestContext {
            status: QuestStatus::Started,
            level: 40,
            active_npc_talk_id: 8488,
            ..Default::default()
        };
        return_ctx.variables.insert("cond".to_owned(), "1".to_owned());
        return_ctx.variables.insert("keeper".to_owned(), keeper);
        let returned = on_event(635, &return_ctx, "enter", &mut fixed_rng(0.0));
        assert!(returned.actions.iter().any(|a| matches!(
            a,
            MidQuestAction::Teleport { x: -79184, y: 111952, z: -4897 }
        )));
    }

    #[test]
    fn q426_includes_mid_and_high_level_c4_hunting_mobs() {
        let mut ctx = MidQuestContext {
            status: QuestStatus::Started,
            level: 70,
            ..Default::default()
        };
        ctx.variables.insert("cond".to_owned(), "1".to_owned());
        for mob in [783, 1314, 1520, 1657] {
            let out = on_kill(426, &ctx, mob, &mut fixed_rng(0.0));
            assert!(
                out.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(7586, 1)])),
                "Q426 should drop Sweet Fluid from mob {mob}"
            );
            assert!(
                on_kill(426, &ctx, mob, &mut fixed_rng(0.99)).actions.is_empty(),
                "Q426 should skip drop on high roll for mob {mob}"
            );
        }
        assert!(on_kill(426, &ctx, 9999, &mut fixed_rng(0.0)).actions.is_empty());
    }

    #[test]
    fn saga_tablet_3_and_sepulcher_bosses_award_expected_amulets() {
        let cases: &[(i32, i32, i32, i32, i32)] = &[
            (70, 5286, 7299, 7330, 7392),
            (88, 5250, 7317, 7348, 7410),
            (100, 5259, 7329, 7360, 7422),
        ];
        for &(qid, t3_boss, a2, a3, a5) in cases {
            let m = meta(qid).expect("saga meta");
            assert!(m.kill_npcs.contains(&t3_boss), "Q{qid} missing {t3_boss}");
            assert!(m.kill_npcs.contains(&13047) && m.kill_npcs.contains(&13054));

            // With `a2` still held, killing `tablet_3_boss` flags `guardian_2` without orphaning `a2` or skipping Tablet 2.
            let mut c3_with_a2 = MidQuestContext {
                status: QuestStatus::Started,
                level: 76,
                ..Default::default()
            };
            c3_with_a2.variables.insert("cond".to_owned(), "3".to_owned());
            c3_with_a2.item_counts.insert(a2, 1);
            let k3_flagged = on_kill(qid, &c3_with_a2, t3_boss, &mut fixed_rng(0.0));
            assert!(k3_flagged.actions.iter().any(|a| matches!(
                a,
                MidQuestAction::ApplyStep(s)
                    if s.gives.is_empty()
                        && s.variables.get("cond").map(String::as_str) == Some("3")
                        && s.variables.get("guardian_2").map(String::as_str) == Some("1")
            )));
            c3_with_a2.variables.insert("guardian_2".to_owned(), "1".to_owned());
            c3_with_a2.active_npc_talk_id = 8647;
            let t2 = on_event(qid, &c3_with_a2, "tablet_2", &mut fixed_rng(0.0));
            assert!(t2.actions.iter().any(|a| matches!(
                a,
                MidQuestAction::ApplyStep(s)
                    if s.takes == vec![(a2, 1)]
                        && s.gives == vec![(a3, 1)]
                        && s.variables.get("cond").map(String::as_str) == Some("4")
            )));

            // Without `a2` or `a3`, killing `tablet_3_boss` directly grants `a3` and advances to `cond = 4`.
            let mut c3 = MidQuestContext {
                status: QuestStatus::Started,
                level: 76,
                ..Default::default()
            };
            c3.variables.insert("cond".to_owned(), "3".to_owned());
            let k3 = on_kill(qid, &c3, t3_boss, &mut fixed_rng(0.0));
            assert!(k3.actions.iter().any(|a| matches!(
                a,
                MidQuestAction::ApplyStep(s) if s.gives == vec![(a3, 1)] && s.variables.get("cond").map(String::as_str) == Some("4")
            )));
            let wrong_boss = if t3_boss == 5286 { 5259 } else { 5286 };
            assert!(on_kill(qid, &c3, wrong_boss, &mut fixed_rng(0.0)).actions.is_empty());

            let mut c8 = MidQuestContext {
                status: QuestStatus::Started,
                level: 76,
                ..Default::default()
            };
            c8.variables.insert("cond".to_owned(), "8".to_owned());
            let k8 = on_kill(qid, &c8, 13047, &mut fixed_rng(0.0));
            assert!(k8.actions.iter().any(|a| matches!(
                a,
                MidQuestAction::ApplyStep(s) if s.gives == vec![(a5, 1)] && s.variables.get("cond").map(String::as_str) == Some("9")
            )));
        }
    }

    #[test]
    fn rune_forest_of_the_dead_chain_q21_to_q25_gates_and_rewards() {
        // Q21 rejects Lv62, allows Lv63 -> Mysterious Wizard -> Tombstone -> Ghost -> Page -> Desk -> Innocentin -> 7141.
        assert!(!can_talk(21, &MidQuestContext { level: 62, ..Default::default() }));
        let mut c21 = MidQuestContext { level: 63, active_npc_talk_id: 8522, ..Default::default() };
        assert!(can_talk(21, &c21));
        assert!(on_event(21, &c21, "start", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.status == QuestStatus::Started)));
        c21.status = QuestStatus::Started;
        c21.variables.insert("cond".to_owned(), "1".to_owned());
        c21.active_npc_talk_id = 8523;
        assert!(on_event(21, &c21, "inspect_stone", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::SpawnAtNpc { npc_id: 8524, .. })));
        c21.variables.insert("cond".to_owned(), "3".to_owned());
        assert!(
            on_talk(21, &c21, 8523, &mut fixed_rng(0.0))
                .html
                .is_some_and(|h| h.contains("inspect_stone")),
            "Q21 cond=3 Tombstone recovery link prevents TTL softlock"
        );
        let q21_recover = on_event(21, &c21, "inspect_stone", &mut fixed_rng(0.0));
        assert!(q21_recover.actions.iter().any(|a| matches!(a, MidQuestAction::SpawnAtNpc { npc_id: 8524, .. })));
        assert!(
            !q21_recover.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.variables.get("cond").map(String::as_str) == Some("2"))),
            "Q21 cond=3 recovery must not regress cond to 2"
        );
        c21.variables.insert("cond".to_owned(), "5".to_owned());
        c21.active_npc_talk_id = 8328;
        c21.item_counts.insert(7140, 1);
        let fin21 = on_event(21, &c21, "finish", &mut fixed_rng(0.0));
        assert!(fin21.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.status == QuestStatus::Completed && s.takes == vec![(7140, 1)] && s.gives == vec![(7141, 1)])));

        // Q22 requires Q21 completed and 7141 Cross of Einhasad; abort cleans 7143 while preserving 7141.
        assert!(!can_talk(22, &MidQuestContext { level: 63, ..Default::default() }));
        let mut c22 = MidQuestContext { level: 63, completed_quests: vec![21], ..Default::default() };
        assert!(!can_talk(22, &c22));
        c22.item_counts.insert(7141, 1);
        assert!(can_talk(22, &c22));
        assert!(on_abort(22, &c22).actions.iter().any(|a| matches!(a, MidQuestAction::Abandon { quest_items } if !quest_items.contains(&7141) && quest_items.contains(&7143))));

        // Q23 enforces Q22, Lv64, diary/hairpin quiz item checks, spawns 8524 on quiz2_ok, and awards 350,000 Adena.
        assert!(!can_talk(23, &MidQuestContext { level: 64, ..Default::default() }));
        assert!(!can_talk(23, &MidQuestContext { level: 63, completed_quests: vec![22], ..Default::default() }));
        let mut c23 = MidQuestContext { status: QuestStatus::Started, level: 64, completed_quests: vec![22], active_npc_talk_id: 8328, quest_adena_rate: 1.0, ..Default::default() };
        c23.variables.insert("cond".to_owned(), "3".to_owned());
        assert!(on_event(23, &c23, "quiz1_ok", &mut fixed_rng(0.0)).actions.is_empty(), "quiz1_ok must require diary + hairpin");
        c23.item_counts.insert(7064, 1);
        c23.item_counts.insert(7148, 1);
        assert!(on_event(23, &c23, "quiz_wrong", &mut fixed_rng(0.0)).actions.is_empty());
        assert!(on_event(23, &c23, "quiz1_ok", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.variables.get("cond").map(String::as_str) == Some("4"))));
        c23.variables.insert("cond".to_owned(), "4".to_owned());
        assert!(on_event(23, &c23, "quiz2_ok", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::SpawnAtNpc { npc_id: 8524, .. })));
        c23.variables.insert("cond".to_owned(), "10".to_owned());
        c23.active_npc_talk_id = 8386;
        c23.item_counts.insert(7150, 1);
        let fin23 = on_event(23, &c23, "finish", &mut fixed_rng(0.0));
        assert!(fin23.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.status == QuestStatus::Completed && s.gives == vec![(57, 350_000)])));

        // Q24 enforces Q23, Lv66, and night-only Silver Cross shattering + Maid of Lidia cond=5.
        assert!(!can_talk(24, &MidQuestContext { level: 65, completed_quests: vec![23], ..Default::default() }));
        assert!(can_talk(24, &MidQuestContext { level: 66, completed_quests: vec![23], ..Default::default() }));
        let mut c24 = MidQuestContext { status: QuestStatus::Started, level: 66, active_npc_talk_id: 8531, is_night: false, ..Default::default() };
        c24.variables.insert("cond".to_owned(), "3".to_owned());
        c24.item_counts.insert(7153, 1);
        assert!(on_event(24, &c24, "break_cross", &mut fixed_rng(0.0)).actions.is_empty(), "daytime must refuse breaking Silver Cross");
        c24.is_night = true;
        assert!(on_event(24, &c24, "break_cross", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(7153, 1)] && s.gives == vec![(7154, 1)])));
        c24.variables.insert("cond".to_owned(), "5".to_owned());
        c24.active_npc_talk_id = 8532;
        c24.is_night = false;
        assert!(on_event(24, &c24, "maid_letter", &mut fixed_rng(0.0)).actions.is_empty(), "daytime must refuse Q24 Maid of Lidia");
        c24.is_night = true;
        assert!(!on_event(24, &c24, "maid_letter", &mut fixed_rng(0.0)).actions.is_empty());

        // Q25 enforces Q24 + 7156, night-only Maid of Lidia (cond 5 & 7), dynamic Coffin spawn (8536), and both endings.
        assert!(!can_talk(25, &MidQuestContext { level: 66, completed_quests: vec![24], ..Default::default() }));
        let mut c25 = MidQuestContext { status: QuestStatus::Started, level: 66, completed_quests: vec![24], active_npc_talk_id: 8532, is_night: false, ..Default::default() };
        c25.variables.insert("cond".to_owned(), "5".to_owned());
        assert!(on_event(25, &c25, "maid_send_coffin", &mut fixed_rng(0.0)).actions.is_empty());
        c25.is_night = true;
        assert!(on_event(25, &c25, "maid_send_coffin", &mut fixed_rng(0.0)).actions.iter().any(|a| matches!(a, MidQuestAction::SpawnAtNpc { npc_id: 8536, .. })));
        c25.variables.insert("cond".to_owned(), "7".to_owned());
        c25.item_counts.insert(7155, 1);
        c25.item_counts.insert(7066, 1);
        c25.is_night = false;
        assert!(on_event(25, &c25, "finish_maid", &mut fixed_rng(0.0)).actions.is_empty(), "daytime must refuse Q25 finish_maid");
        c25.is_night = true;
        let fin25_maid = on_event(25, &c25, "finish_maid", &mut fixed_rng(0.0));
        assert!(fin25_maid.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.status == QuestStatus::Completed && s.gives == vec![(874, 1), (905, 2)] && s.exp == 1_607_062 && s.sp == 0)));
        c25.active_npc_talk_id = 7832;
        let fin25_hardin = on_event(25, &c25, "finish_hardin", &mut fixed_rng(0.0));
        assert!(fin25_hardin.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.status == QuestStatus::Completed && s.gives == vec![(874, 1), (936, 1)] && s.exp == 1_607_062 && s.sp == 0)));
        assert!(on_abort(25, &c25).actions.iter().any(|a| matches!(a, MidQuestAction::Abandon { quest_items } if !quest_items.contains(&7156))));
    }

    #[test]
    fn epic_quests_q337_q348_and_q234_baium_attack_behave_canonically() {
        // Q337: Lv49 refused, Lv50 accepted, Jewel attack spawns guardian & grants fragment, Portal Stone (3865) kept on abort.
        assert!(!can_talk(337, &MidQuestContext { level: 49, ..Default::default() }));
        assert!(can_talk(337, &MidQuestContext { level: 50, ..Default::default() }));
        assert_eq!(attack_npcs(337), &[12079, 5165, 5166, 5167]);
        let mut q337 = MidQuestContext { status: QuestStatus::Started, level: 50, target_hp_pct: Some(0.95), ..Default::default() };
        q337.variables.insert("cond".to_owned(), "2".to_owned());
        assert!(on_attack(337, &q337, 5165, 100, &mut fixed_rng(0.0)).actions.is_empty(), "above 80% HP must not spawn Mara yet");
        q337.target_hp_pct = Some(0.75);
        let j1_guard = on_attack(337, &q337, 5165, 100, &mut fixed_rng(0.0));
        assert!(j1_guard.actions.iter().any(|a| matches!(a, MidQuestAction::SpawnAtNpc { npc_id: 5168, .. })));
        assert!(!j1_guard.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(_))), "fragment waits until <= 50% HP");
        q337.target_hp_pct = Some(0.45);
        let j1 = on_attack(337, &q337, 5165, 100, &mut fixed_rng(0.0));
        assert!(j1.actions.iter().any(|a| matches!(a, MidQuestAction::SpawnAtNpc { npc_id: 5168, .. })));
        assert!(j1.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.gives == vec![(3859, 1)])));
        q337.variables.insert("cond".to_owned(), "4".to_owned());
        q337.active_npc_talk_id = 7755;
        q337.item_counts.insert(3861, 1);
        let fin337 = on_event(337, &q337, "finish", &mut fixed_rng(0.0));
        assert!(fin337.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.status == QuestStatus::Completed && s.gives == vec![(3865, 1)])));
        assert!(on_abort(337, &q337).actions.iter().any(|a| matches!(a, MidQuestAction::Abandon { quest_items } if !quest_items.contains(&3865))));

        // Q348: Lv59 refused, Lv60 accepted, Money branch yields 9 White Fabrics + Blooded Fabrics (4295) on attack, never stripped on abort.
        assert!(!can_talk(348, &MidQuestContext { level: 59, ..Default::default() }));
        assert!(can_talk(348, &MidQuestContext { level: 60, ..Default::default() }));
        assert_eq!(attack_npcs(348), &[828, 829, 830, 831, 860]);
        let mut q348 = MidQuestContext { status: QuestStatus::Started, level: 60, quest_adena_rate: 1.0, active_npc_talk_id: 7864, ..Default::default() };
        q348.variables.insert("cond".to_owned(), "24".to_owned());
        q348.variables.insert("path".to_owned(), "2".to_owned());
        q348.item_counts.insert(4294, 1);
        assert!(on_attack(348, &q348, 828, 0, &mut fixed_rng(0.0)).actions.is_empty(), "zero damage must not soak fabric");
        let soak1 = on_attack(348, &q348, 828, 10, &mut fixed_rng(0.01));
        assert!(soak1.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(4294, 1)] && s.gives == vec![(4295, 1)] && s.variables.get("cond").map(String::as_str) == Some("25"))));
        q348.variables.insert("cond".to_owned(), "25".to_owned());
        q348.item_counts.insert(4294, 0);
        q348.item_counts.insert(4295, 1);
        let nine = on_event(348, &q348, "take_nine_fabrics", &mut fixed_rng(0.0));
        assert!(nine.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(4295, 1)] && s.gives == vec![(4294, 9), (57, 49_000)] && s.variables.get("cond").map(String::as_str) == Some("26"))));
        assert!(on_abort(348, &q348).actions.iter().any(|a| matches!(a, MidQuestAction::Abandon { quest_items } if !quest_items.contains(&4295))));
        let mut q348_fin = q348.clone();
        q348_fin.variables.insert("cond".to_owned(), "27".to_owned());
        q348_fin.item_counts.insert(4295, 0);
        assert!(on_event(348, &q348_fin, "finish_money", &mut fixed_rng(0.0)).actions.is_empty(), "finish_money must require Blooded Fabric (4295)");
        q348_fin.item_counts.insert(4295, 9);
        assert!(!on_event(348, &q348_fin, "finish_money", &mut fixed_rng(0.0)).actions.is_empty());
        let mut q348_angel = q348.clone();
        q348_angel.variables.insert("cond".to_owned(), "26".to_owned());
        q348_angel.item_counts.insert(4294, 9);
        assert!(on_attack(348, &q348_angel, 831, 10, &mut fixed_rng(0.01)).actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(4294, 1)] && s.gives == vec![(4295, 1)])));

        // Q234: attacking Baium (12372) with Pipette Knife (4665) turns it into Red Pipette Knife (4673).
        assert_eq!(attack_npcs(234), &[12372]);
        let mut q234 = MidQuestContext { status: QuestStatus::Started, level: 75, ..Default::default() };
        q234.variables.insert("cond".to_owned(), "8".to_owned());
        q234.item_counts.insert(4665, 1);
        assert!(on_attack(234, &q234, 12372, 0, &mut fixed_rng(0.0)).actions.is_empty());
        let stab = on_attack(234, &q234, 12372, 50, &mut fixed_rng(0.0));
        assert!(stab.actions.iter().any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.takes == vec![(4665, 1)] && s.gives == vec![(4673, 1)])));
    }
}
