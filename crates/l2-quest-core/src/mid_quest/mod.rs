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
    pub pk_count: i32,
    pub sin_eater_level: i32,
    pub sin_eater_summoned: bool,
    pub active_quest_count: i32,
    pub active_npc_talk_id: i32,
    pub kill_npc_level: i32,
    pub quest_adena_rate: f64,
    pub owned_spawns: Vec<i32>,
    pub item_counts: HashMap<i32, i64>,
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

    pub fn has_owned_spawn(&self, self_id: i32) -> bool {
        self.owned_spawns.contains(&self_id)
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

mod batch_267_327;
mod batch_330_334;
mod batch_340_378;
mod batch_385_635;
mod batch_601_633;

pub fn all_ids() -> Vec<i32> {
    let mut ids = Vec::with_capacity(
        batch_267_327::IDS.len()
            + batch_330_334::IDS.len()
            + batch_340_378::IDS.len()
            + batch_385_635::IDS.len()
            + batch_601_633::IDS.len(),
    );
    ids.extend_from_slice(batch_267_327::IDS);
    ids.extend_from_slice(batch_330_334::IDS);
    ids.extend_from_slice(batch_340_378::IDS);
    ids.extend_from_slice(batch_385_635::IDS);
    ids.extend_from_slice(batch_601_633::IDS);
    ids
}

pub fn meta(id: i32) -> Option<MidQuestMeta> {
    batch_267_327::meta(id)
        .or_else(|| batch_330_334::meta(id))
        .or_else(|| batch_340_378::meta(id))
        .or_else(|| batch_385_635::meta(id))
        .or_else(|| batch_601_633::meta(id))
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    if batch_267_327::IDS.contains(&id) {
        batch_267_327::event_npcs(id, event)
    } else if batch_330_334::IDS.contains(&id) {
        batch_330_334::event_npcs(id, event)
    } else if batch_340_378::IDS.contains(&id) {
        batch_340_378::event_npcs(id, event)
    } else if batch_385_635::IDS.contains(&id) {
        batch_385_635::event_npcs(id, event)
    } else if batch_601_633::IDS.contains(&id) {
        batch_601_633::event_npcs(id, event)
    } else {
        MidEventNpcs::None
    }
}

pub fn can_talk(id: i32, ctx: &MidQuestContext) -> bool {
    if batch_267_327::IDS.contains(&id) {
        batch_267_327::can_talk(id, ctx)
    } else if batch_330_334::IDS.contains(&id) {
        batch_330_334::can_talk(id, ctx)
    } else if batch_340_378::IDS.contains(&id) {
        batch_340_378::can_talk(id, ctx)
    } else if batch_385_635::IDS.contains(&id) {
        batch_385_635::can_talk(id, ctx)
    } else if batch_601_633::IDS.contains(&id) {
        batch_601_633::can_talk(id, ctx)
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
    if batch_267_327::IDS.contains(&id) {
        batch_267_327::on_event(id, ctx, event, rng)
    } else if batch_330_334::IDS.contains(&id) {
        batch_330_334::on_event(id, ctx, event, rng)
    } else if batch_340_378::IDS.contains(&id) {
        batch_340_378::on_event(id, ctx, event, rng)
    } else if batch_385_635::IDS.contains(&id) {
        batch_385_635::on_event(id, ctx, event, rng)
    } else if batch_601_633::IDS.contains(&id) {
        batch_601_633::on_event(id, ctx, event, rng)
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
    if batch_267_327::IDS.contains(&id) {
        batch_267_327::on_talk(id, ctx, npc_id, rng)
    } else if batch_330_334::IDS.contains(&id) {
        batch_330_334::on_talk(id, ctx, npc_id, rng)
    } else if batch_340_378::IDS.contains(&id) {
        batch_340_378::on_talk(id, ctx, npc_id, rng)
    } else if batch_385_635::IDS.contains(&id) {
        batch_385_635::on_talk(id, ctx, npc_id, rng)
    } else if batch_601_633::IDS.contains(&id) {
        batch_601_633::on_talk(id, ctx, npc_id, rng)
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
    if batch_267_327::IDS.contains(&id) {
        batch_267_327::on_kill(id, ctx, npc_id, rng)
    } else if batch_330_334::IDS.contains(&id) {
        batch_330_334::on_kill(id, ctx, npc_id, rng)
    } else if batch_340_378::IDS.contains(&id) {
        batch_340_378::on_kill(id, ctx, npc_id, rng)
    } else if batch_385_635::IDS.contains(&id) {
        batch_385_635::on_kill(id, ctx, npc_id, rng)
    } else if batch_601_633::IDS.contains(&id) {
        batch_601_633::on_kill(id, ctx, npc_id, rng)
    } else {
        MidQuestOutcome::none()
    }
}

pub fn on_abort(id: i32, ctx: &MidQuestContext) -> MidQuestOutcome {
    if batch_267_327::IDS.contains(&id) {
        batch_267_327::on_abort(id, ctx)
    } else if batch_330_334::IDS.contains(&id) {
        batch_330_334::on_abort(id, ctx)
    } else if batch_340_378::IDS.contains(&id) {
        batch_340_378::on_abort(id, ctx)
    } else if batch_385_635::IDS.contains(&id) {
        batch_385_635::on_abort(id, ctx)
    } else if batch_601_633::IDS.contains(&id) {
        batch_601_633::on_abort(id, ctx)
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
    fn all_27_mid_quests_have_unique_ids_and_valid_meta() {
        let ids = all_ids();
        assert_eq!(ids.len(), 27);
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 27);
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
}
