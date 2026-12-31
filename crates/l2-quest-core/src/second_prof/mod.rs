//! Pure-safe Rust engine for C4 second-profession trials (`Q211..Q233`) and
//! Little Wing hatchling/strider quests (`Q420`, `Q421`).

use std::collections::{BTreeMap, HashMap};

use crate::declarative::{NameLookup, QuestStatus};
use crate::json::{parse_json, JsonValue};
use crate::mid_quest::MidEventNpcs;

pub use crate::mid_quest::{rng_index, rng_int};

pub const ADENA_ITEM_ID: i32 = 57;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct SecondProfMeta {
    pub id: i32,
    pub name: &'static str,
    pub npcs: &'static [i32],
    pub start_npcs: &'static [i32],
    pub kill_npcs: &'static [i32],
    pub quest_items: &'static [i32],
    pub quest_spawns: &'static [i32],
    pub personal_npcs: &'static [i32],
    pub exclusive_spawns: &'static [i32],
    pub equipped_quest_items: &'static [i32],
    pub quest_recipes: &'static [i32],
    pub attack_npcs: &'static [i32],
    pub skill_npcs: &'static [i32],
    pub radar_points: &'static [[i32; 3]],
    pub extra_name_item_ids: &'static [i32],
    pub extra_name_npc_ids: &'static [i32],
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
    /// When non-zero, the host checks `has_living_personal_spawn` for this template ID on `onKill`.
    pub living_spawn_check_npc: i32,
}

#[derive(Clone, Debug, Default)]
pub struct SecondProfContext {
    pub status: QuestStatus,
    pub variables: BTreeMap<String, String>,
    pub level: i32,
    pub race: i32,
    pub class_id: i32,
    pub actor_id: i64,
    pub actor_coords: [i32; 3],
    pub actor_mounted: bool,
    pub equipped_weapon_id: i32,
    pub active_npc_talk_id: i32,
    pub active_npc_talk_owned: bool,
    pub target_npc_id: i32,
    pub target_npc_owned: bool,
    pub target_npc_dead: bool,
    pub target_npc_coords: Option<[i32; 3]>,
    pub has_living_personal_spawn: bool,
    pub has_active_summon: bool,
    pub source_is_valid_pet: bool,
    pub source_id: i64,
    pub damage: i32,
    pub skill_id: i32,
    pub spoil_valid: bool,
    pub hatchling_valid_nearby: bool,
    pub hatchling_control_id: i64,
    pub quest_adena_rate: f64,
    pub item_counts: HashMap<i32, i64>,
}

impl SecondProfContext {
    pub fn is_started(&self) -> bool {
        self.status == QuestStatus::Started
    }

    pub fn is_completed(&self) -> bool {
        self.status == QuestStatus::Completed
    }

    pub fn get(&self, key: &str) -> Option<&str> {
        self.variables.get(key).map(String::as_str)
    }

    pub fn get_non_empty(&self, key: &str) -> Option<&str> {
        self.variables
            .get(key)
            .map(String::as_str)
            .filter(|s| !s.is_empty())
    }

    pub fn get_int(&self, key: &str) -> i32 {
        self.variables
            .get(key)
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|n| n.is_finite())
            .map(|n| n as i32)
            .unwrap_or(0)
    }

    pub fn get_i64(&self, key: &str) -> i64 {
        self.variables
            .get(key)
            .and_then(|s| s.trim().parse::<f64>().ok())
            .filter(|n| n.is_finite())
            .map(|n| n as i64)
            .unwrap_or(0)
    }

    pub fn cond(&self) -> i32 {
        self.get_int("cond")
    }

    pub fn count(&self, item_id: i32) -> i64 {
        self.item_counts.get(&item_id).copied().unwrap_or(0).max(0)
    }

    pub fn has_one(&self, item_id: i32) -> bool {
        self.count(item_id) > 0
    }

    pub fn has_all(&self, takes: &[(i32, i64)]) -> bool {
        takes.iter().all(|&(id, amt)| self.count(id) >= amt)
    }

    pub fn npc_coords_or(&self, fallback: [i32; 3]) -> [i32; 3] {
        self.target_npc_coords.unwrap_or(fallback)
    }

    pub fn rate_adena(&self) -> f64 {
        if self.quest_adena_rate.is_finite() && self.quest_adena_rate >= 0.0 {
            self.quest_adena_rate
        } else {
            1.0
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HStepSpec {
    pub cond: i32,
    pub takes: Vec<(i32, i64)>,
    pub gives: Vec<(i32, i64)>,
    /// Merged into existing `state.variables` along with `cond: cond.to_string()`.
    pub variables_patch: BTreeMap<String, String>,
    pub status: Option<QuestStatus>,
    pub exp: i64,
    pub sp: i64,
    pub remove_recipes: Vec<i32>,
}

impl HStepSpec {
    pub fn new(cond: i32) -> Self {
        Self {
            cond,
            takes: Vec::new(),
            gives: Vec::new(),
            variables_patch: BTreeMap::new(),
            status: None,
            exp: 0,
            sp: 0,
            remove_recipes: Vec::new(),
        }
    }

    pub fn takes(mut self, takes: Vec<(i32, i64)>) -> Self {
        self.takes = takes;
        self
    }

    pub fn gives(mut self, gives: Vec<(i32, i64)>) -> Self {
        self.gives = gives;
        self
    }

    pub fn var(mut self, key: &str, value: impl Into<String>) -> Self {
        self.variables_patch.insert(key.to_owned(), value.into());
        self
    }

    pub fn vars(mut self, patch: BTreeMap<String, String>) -> Self {
        self.variables_patch = patch;
        self
    }

    pub fn completed(mut self, exp: i64, sp: i64) -> Self {
        self.status = Some(QuestStatus::Completed);
        self.exp = exp;
        self.sp = sp;
        self
    }

    pub fn remove_recipes(mut self, recipes: Vec<i32>) -> Self {
        self.remove_recipes = recipes;
        self
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PetStepSpec {
    pub variables: BTreeMap<String, String>,
    pub takes: Vec<(i32, i64)>,
    pub gives: Vec<(i32, i64)>,
    pub status: QuestStatus,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum SecondProfAction {
    HStep(HStepSpec),
    PetStep(PetStepSpec),
    PetEvolve,
    MarkSpoilSeen,
    Spawn {
        npc_id: i32,
        coords: [i32; 3],
        /// `0` uses `SecondProfessionQuest.spawn` default (`600000` ms).
        despawn_delay: i32,
    },
    SpawnGroup {
        npc_id: i32,
        positions: Vec<[i32; 3]>,
        remaining: i32,
    },
    ClearSpawns {
        npc_id: Option<i32>,
    },
    ClearRadars,
    AddRadar([i32; 3]),
    RemoveRadar([i32; 3]),
    Teleport([i32; 3]),
    Abort,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct SecondProfOutcome {
    pub actions: Vec<SecondProfAction>,
    pub html: Option<String>,
    /// When `Some(npc_id)`, the host executes `actions` and then invokes `quest.onTalk`
    /// with `{ fetchSelfId: () => npc_id, fetchId: () => state.session?.activeNpcTalk?.objectId }`.
    pub retalk_npc_id: Option<i32>,
}

impl SecondProfOutcome {
    pub fn none() -> Self {
        Self::default()
    }

    pub fn html_only(html: String) -> Self {
        Self {
            actions: Vec::new(),
            html: Some(html),
            retalk_npc_id: None,
        }
    }

    pub fn h_step(&mut self, spec: HStepSpec) -> &mut Self {
        self.actions.push(SecondProfAction::HStep(spec));
        self
    }

    pub fn pet_step(&mut self, spec: PetStepSpec) -> &mut Self {
        self.actions.push(SecondProfAction::PetStep(spec));
        self
    }

    pub fn pet_evolve(&mut self) -> &mut Self {
        self.actions.push(SecondProfAction::PetEvolve);
        self
    }

    pub fn mark_spoil_seen(&mut self) -> &mut Self {
        self.actions.push(SecondProfAction::MarkSpoilSeen);
        self
    }

    pub fn spawn(&mut self, npc_id: i32, coords: [i32; 3], despawn_delay: i32) -> &mut Self {
        self.actions.push(SecondProfAction::Spawn {
            npc_id,
            coords,
            despawn_delay,
        });
        self
    }

    pub fn spawn_group(
        &mut self,
        npc_id: i32,
        positions: Vec<[i32; 3]>,
        remaining: i32,
    ) -> &mut Self {
        self.actions.push(SecondProfAction::SpawnGroup {
            npc_id,
            positions,
            remaining,
        });
        self
    }

    pub fn clear_spawns(&mut self, npc_id: Option<i32>) -> &mut Self {
        self.actions.push(SecondProfAction::ClearSpawns { npc_id });
        self
    }

    pub fn clear_radars(&mut self) -> &mut Self {
        self.actions.push(SecondProfAction::ClearRadars);
        self
    }

    pub fn add_radar(&mut self, coords: [i32; 3]) -> &mut Self {
        self.actions.push(SecondProfAction::AddRadar(coords));
        self
    }

    pub fn remove_radar(&mut self, coords: [i32; 3]) -> &mut Self {
        self.actions.push(SecondProfAction::RemoveRadar(coords));
        self
    }

    pub fn teleport(&mut self, coords: [i32; 3]) -> &mut Self {
        self.actions.push(SecondProfAction::Teleport(coords));
        self
    }

    pub fn abort(&mut self) -> &mut Self {
        self.actions.push(SecondProfAction::Abort);
        self
    }

    pub fn with_html(mut self, html: String) -> Self {
        self.html = Some(html);
        self
    }

    pub fn with_retalk(mut self, npc_id: i32) -> Self {
        self.retalk_npc_id = Some(npc_id);
        self
    }
}

pub fn link(quest_id: i32, event: &str, label: &str) -> String {
    format!(r#"<a action="bypass -h quest {quest_id} {event}">{label}</a>"#)
}

pub fn h_page(quest_name: &str, text: &str, action: &str) -> String {
    format!("<html><body>{quest_name}:<br><br>{text}<br><br>{action}</body></html>")
}

/// Exact match for `QuestService.questDropAmount(amount, needed, current)`.
pub fn quest_drop_amount(amount: i64, needed: i64, current: i64) -> i64 {
    if amount <= 0 || current >= needed {
        return 0;
    }
    amount.min(needed.saturating_sub(current))
}

pub fn encode_coords(c: [i32; 3]) -> String {
    format!("[{},{},{}]", c[0], c[1], c[2])
}

pub fn parse_coords(raw: &str) -> Option<[i32; 3]> {
    let val = parse_json(raw).ok()?;
    let arr = val.as_array()?;
    if arr.len() < 3 {
        return None;
    }
    let x = arr.first()?.as_f64().filter(|n| n.is_finite())? as i32;
    let y = arr.get(1)?.as_f64().filter(|n| n.is_finite())? as i32;
    let z = arr.get(2)?.as_f64().filter(|n| n.is_finite())? as i32;
    Some([x, y, z])
}

pub fn encode_points(pts: &[[i32; 3]]) -> String {
    let mut out = String::from("[");
    for (i, p) in pts.iter().enumerate() {
        if i > 0 {
            out.push(',');
        }
        out.push_str(&encode_coords(*p));
    }
    out.push(']');
    out
}

pub fn parse_points(raw: &str) -> Vec<[i32; 3]> {
    let Ok(JsonValue::Array(items)) = parse_json(raw) else {
        return Vec::new();
    };
    let mut out = Vec::with_capacity(items.len());
    for item in items {
        if let Some(arr) = item.as_array() {
            if let (Some(x), Some(y), Some(z)) = (
                arr.first().and_then(JsonValue::as_f64).filter(|n| n.is_finite()),
                arr.get(1).and_then(JsonValue::as_f64).filter(|n| n.is_finite()),
                arr.get(2).and_then(JsonValue::as_f64).filter(|n| n.is_finite()),
            ) {
                out.push([x as i32, y as i32, z as i32]);
            }
        }
    }
    out
}

pub fn held_quest_takes(ctx: &SecondProfContext, quest_items: &[i32]) -> Vec<(i32, i64)> {
    quest_items
        .iter()
        .map(|&id| (id, ctx.count(id)))
        .collect()
}

// =========================================================================
// Shared `TrialJourney` helper (used by Q213 and Q214)
// =========================================================================

#[derive(Clone, Copy, Debug)]
pub struct JourneyRow {
    pub cond: i32,
    pub npc: i32,
    pub next_cond: i32,
    pub takes: &'static [(i32, i64)],
    pub gives: &'static [(i32, i64)],
    pub min_level: Option<i32>,
}

#[derive(Clone, Copy, Debug)]
pub struct JourneyDrop {
    pub cond: i32,
    pub npc: i32,
    pub item: i32,
    pub limit: i64,
    pub chance: i32,
    pub req_items: &'static [(i32, i64)],
    pub forbid_item: Option<i32>,
}

pub struct JourneySpec {
    pub id: i32,
    pub name: &'static str,
    pub start_npc: i32,
    pub npcs: &'static [i32],
    pub quest_items: &'static [i32],
    pub start_items: &'static [(i32, i64)],
    pub intro: &'static str,
    pub exp: i64,
    pub sp: i64,
    pub drops: &'static [JourneyDrop],
}

pub fn journey_event_npcs(spec: &JourneySpec, event: &str) -> MidEventNpcs {
    match event {
        "start" => MidEventNpcs::One(spec.start_npc),
        "handin" => MidEventNpcs::Many(spec.npcs),
        _ => MidEventNpcs::None,
    }
}

pub fn journey_can_talk(spec: &JourneySpec, ctx: &SecondProfContext, eligible: bool) -> bool {
    ctx.is_started() || ctx.is_completed() || (ctx.target_npc_id == spec.start_npc && eligible)
}

pub fn journey_on_talk(
    spec: &JourneySpec,
    ctx: &SecondProfContext,
    rows: &[JourneyRow],
    note: &str,
    names: &dyn NameLookup,
) -> SecondProfOutcome {
    if ctx.is_completed() {
        return SecondProfOutcome::html_only(h_page(spec.name, "Your trial is complete.", ""));
    }
    if !ctx.is_started() {
        return SecondProfOutcome::html_only(h_page(
            spec.name,
            spec.intro,
            &link(spec.id, "start", "Accept the trial"),
        ));
    }
    let cond = ctx.cond();
    let next: Vec<&JourneyRow> = rows.iter().filter(|r| r.cond == cond).collect();
    let action = next
        .iter()
        .any(|r| r.npc == ctx.target_npc_id && ctx.has_all(r.takes));
    let objectives: Vec<&JourneyDrop> = spec
        .drops
        .iter()
        .filter(|r| r.cond == cond && (r.req_items.is_empty() || ctx.has_all(r.req_items)))
        .collect();
    let text = next
        .iter()
        .map(|r| {
            let mut s = format!("Visit {}.<br>", names.npc_name(r.npc));
            let parts: Vec<String> = r
                .takes
                .iter()
                .map(|&(id, n)| format!("{}: {}/{}", names.item_name(id), ctx.count(id), n))
                .collect();
            s.push_str(&parts.join("<br>"));
            s
        })
        .collect::<Vec<_>>()
        .join("<br>");
    let hunt = objectives
        .iter()
        .map(|r| {
            format!(
                "Hunt {}: {} {}/{}.",
                names.npc_name(r.npc),
                names.item_name(r.item),
                ctx.count(r.item),
                r.limit
            )
        })
        .collect::<Vec<_>>()
        .join("<br>");
    let body = format!("{text}<br>{hunt}{note}");
    let act = if action {
        link(spec.id, "handin", "Speak and continue the trial")
    } else {
        String::new()
    };
    SecondProfOutcome::html_only(h_page(spec.name, &body, &act))
}

pub fn journey_on_event(
    spec: &JourneySpec,
    ctx: &SecondProfContext,
    event: &str,
    eligible: bool,
    rows: &[JourneyRow],
) -> SecondProfOutcome {
    let talk_id = ctx.active_npc_talk_id;
    let mut out = SecondProfOutcome::none();
    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || !eligible {
            return SecondProfOutcome::none();
        }
        out.h_step(HStepSpec::new(1).gives(spec.start_items.to_vec()));
        return out.with_retalk(talk_id);
    }
    if event == "handin" && ctx.is_started() {
        let cond = ctx.cond();
        let Some(r) = rows
            .iter()
            .find(|r| r.cond == cond && r.npc == talk_id && ctx.has_all(r.takes))
        else {
            return SecondProfOutcome::none();
        };
        if let Some(min_lvl) = r.min_level {
            if ctx.level < min_lvl {
                return SecondProfOutcome::html_only(h_page(
                    spec.name,
                    &format!("Return at level {min_lvl}."),
                    "",
                ));
            }
        }
        let finish = r.next_cond == 0;
        let takes = if finish {
            held_quest_takes(ctx, spec.quest_items)
        } else {
            r.takes.to_vec()
        };
        let mut st = HStepSpec::new(r.next_cond)
            .takes(takes)
            .gives(r.gives.to_vec());
        if finish {
            st = st.completed(spec.exp, spec.sp);
        }
        out.h_step(st);
        return out.with_retalk(talk_id);
    }
    SecondProfOutcome::none()
}

pub fn journey_on_kill(
    spec: &JourneySpec,
    ctx: &SecondProfContext,
    rng: &mut impl FnMut() -> f64,
) -> SecondProfOutcome {
    let cond = ctx.cond();
    let Some(r) = spec.drops.iter().find(|r| {
        r.cond == cond
            && r.npc == ctx.target_npc_id
            && ctx.count(r.item) < r.limit
            && (r.req_items.is_empty() || ctx.has_all(r.req_items))
            && r.forbid_item.is_none_or(|f| ctx.count(f) == 0)
    }) else {
        return SecondProfOutcome::none();
    };
    if rng_int(100, rng()) < r.chance {
        let mut out = SecondProfOutcome::none();
        out.h_step(HStepSpec::new(cond).gives(vec![(r.item, 1)]));
        return out;
    }
    SecondProfOutcome::none()
}

mod batch_encounters_226_421;
mod batch_journey_213_228;
mod batch_spawns_211_231;
mod batch_trials_217_232;

pub fn all_ids() -> Vec<i32> {
    let mut ids = Vec::with_capacity(
        batch_journey_213_228::IDS.len()
            + batch_spawns_211_231::IDS.len()
            + batch_trials_217_232::IDS.len()
            + batch_encounters_226_421::IDS.len(),
    );
    ids.extend_from_slice(batch_journey_213_228::IDS);
    ids.extend_from_slice(batch_spawns_211_231::IDS);
    ids.extend_from_slice(batch_trials_217_232::IDS);
    ids.extend_from_slice(batch_encounters_226_421::IDS);
    ids
}

pub fn meta(id: i32) -> Option<SecondProfMeta> {
    batch_journey_213_228::meta(id)
        .or_else(|| batch_spawns_211_231::meta(id))
        .or_else(|| batch_trials_217_232::meta(id))
        .or_else(|| batch_encounters_226_421::meta(id))
}

pub fn reward_items(id: i32) -> Vec<i32> {
    let mut items = if batch_journey_213_228::IDS.contains(&id) {
        batch_journey_213_228::reward_items(id)
    } else if batch_spawns_211_231::IDS.contains(&id) {
        batch_spawns_211_231::reward_items(id)
    } else if batch_encounters_226_421::IDS.contains(&id) {
        batch_encounters_226_421::reward_items(id)
    } else {
        Vec::new()
    };
    items.sort_unstable();
    items.dedup();
    items
}

pub fn awards_exp_sp(id: i32) -> Option<bool> {
    match id {
        211 | 216 | 221 => Some(true),
        _ => None,
    }
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    if batch_journey_213_228::IDS.contains(&id) {
        batch_journey_213_228::event_npcs(id, event)
    } else if batch_spawns_211_231::IDS.contains(&id) {
        batch_spawns_211_231::event_npcs(id, event)
    } else if batch_trials_217_232::IDS.contains(&id) {
        batch_trials_217_232::event_npcs(id, event)
    } else if batch_encounters_226_421::IDS.contains(&id) {
        batch_encounters_226_421::event_npcs(id, event)
    } else {
        MidEventNpcs::None
    }
}

pub fn client_condition(id: i32, ctx: &SecondProfContext) -> i32 {
    if batch_journey_213_228::IDS.contains(&id) {
        batch_journey_213_228::client_condition(id, ctx)
    } else if batch_spawns_211_231::IDS.contains(&id) {
        batch_spawns_211_231::client_condition(id, ctx)
    } else if batch_trials_217_232::IDS.contains(&id) {
        batch_trials_217_232::client_condition(id, ctx)
    } else if batch_encounters_226_421::IDS.contains(&id) {
        batch_encounters_226_421::client_condition(id, ctx)
    } else {
        ctx.cond()
    }
}

pub fn can_talk(id: i32, ctx: &SecondProfContext) -> bool {
    if batch_journey_213_228::IDS.contains(&id) {
        batch_journey_213_228::can_talk(id, ctx)
    } else if batch_spawns_211_231::IDS.contains(&id) {
        batch_spawns_211_231::can_talk(id, ctx)
    } else if batch_trials_217_232::IDS.contains(&id) {
        batch_trials_217_232::can_talk(id, ctx)
    } else if batch_encounters_226_421::IDS.contains(&id) {
        batch_encounters_226_421::can_talk(id, ctx)
    } else {
        false
    }
}

pub fn on_talk(
    id: i32,
    ctx: &SecondProfContext,
    names: &dyn NameLookup,
) -> SecondProfOutcome {
    if batch_journey_213_228::IDS.contains(&id) {
        batch_journey_213_228::on_talk(id, ctx, names)
    } else if batch_spawns_211_231::IDS.contains(&id) {
        batch_spawns_211_231::on_talk(id, ctx, names)
    } else if batch_trials_217_232::IDS.contains(&id) {
        batch_trials_217_232::on_talk(id, ctx, names)
    } else if batch_encounters_226_421::IDS.contains(&id) {
        batch_encounters_226_421::on_talk(id, ctx, names)
    } else {
        SecondProfOutcome::none()
    }
}

pub fn on_event(
    id: i32,
    ctx: &SecondProfContext,
    event: &str,
    names: &dyn NameLookup,
    rng: &mut impl FnMut() -> f64,
) -> SecondProfOutcome {
    if batch_journey_213_228::IDS.contains(&id) {
        batch_journey_213_228::on_event(id, ctx, event, names, rng)
    } else if batch_spawns_211_231::IDS.contains(&id) {
        batch_spawns_211_231::on_event(id, ctx, event, names, rng)
    } else if batch_trials_217_232::IDS.contains(&id) {
        batch_trials_217_232::on_event(id, ctx, event, names, rng)
    } else if batch_encounters_226_421::IDS.contains(&id) {
        batch_encounters_226_421::on_event(id, ctx, event, names, rng)
    } else {
        SecondProfOutcome::none()
    }
}

pub fn on_kill(
    id: i32,
    ctx: &SecondProfContext,
    rng: &mut impl FnMut() -> f64,
) -> SecondProfOutcome {
    if batch_journey_213_228::IDS.contains(&id) {
        batch_journey_213_228::on_kill(id, ctx, rng)
    } else if batch_spawns_211_231::IDS.contains(&id) {
        batch_spawns_211_231::on_kill(id, ctx, rng)
    } else if batch_trials_217_232::IDS.contains(&id) {
        batch_trials_217_232::on_kill(id, ctx, rng)
    } else if batch_encounters_226_421::IDS.contains(&id) {
        batch_encounters_226_421::on_kill(id, ctx, rng)
    } else {
        SecondProfOutcome::none()
    }
}

pub fn on_attack(
    id: i32,
    ctx: &SecondProfContext,
    rng: &mut impl FnMut() -> f64,
) -> SecondProfOutcome {
    if batch_encounters_226_421::IDS.contains(&id) {
        batch_encounters_226_421::on_attack(id, ctx, rng)
    } else {
        SecondProfOutcome::none()
    }
}

pub fn on_summon_death(id: i32, ctx: &SecondProfContext) -> SecondProfOutcome {
    if batch_encounters_226_421::IDS.contains(&id) {
        batch_encounters_226_421::on_summon_death(id, ctx)
    } else {
        SecondProfOutcome::none()
    }
}

pub fn on_skill_see(id: i32, ctx: &SecondProfContext) -> SecondProfOutcome {
    if batch_spawns_211_231::IDS.contains(&id) {
        batch_spawns_211_231::on_skill_see(id, ctx)
    } else {
        SecondProfOutcome::none()
    }
}

pub fn on_abort(id: i32, ctx: &SecondProfContext) -> SecondProfOutcome {
    if batch_encounters_226_421::IDS.contains(&id) {
        batch_encounters_226_421::on_abort(id, ctx)
    } else if meta(id).is_some() {
        let mut out = SecondProfOutcome::none();
        out.abort();
        out
    } else {
        SecondProfOutcome::none()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct DummyNames;
    impl NameLookup for DummyNames {
        fn item_name(&self, id: i32) -> String {
            format!("Item#{id}")
        }
        fn npc_name(&self, id: i32) -> String {
            format!("Npc#{id}")
        }
    }

    fn fixed_rng(val: f64) -> impl FnMut() -> f64 {
        move || val
    }

    #[test]
    fn all_25_second_prof_and_pet_quests_have_unique_ids_and_valid_meta() {
        let ids = all_ids();
        assert_eq!(ids.len(), 25);
        let mut sorted = ids.clone();
        sorted.sort_unstable();
        sorted.dedup();
        assert_eq!(sorted.len(), 25);
        for id in ids {
            let m = meta(id).expect("meta must exist for every listed quest");
            assert_eq!(m.id, id);
            assert!(!m.name.is_empty());
            assert!(!m.npcs.is_empty());
            assert!(!m.start_npcs.is_empty());
        }
        assert!(meta(999_999).is_none());
        assert_eq!(event_npcs(999_999, "start"), MidEventNpcs::None);
        assert!(!can_talk(999_999, &SecondProfContext::default()));
        assert!(on_abort(999_999, &SecondProfContext::default()).actions.is_empty());
    }

    #[test]
    fn q216_on_skill_see_grants_spoil_beads_once_and_rejects_invalid() {
        let mut ctx = SecondProfContext {
            status: QuestStatus::Started,
            class_id: 54,
            skill_id: 254,
            target_npc_id: 79,
            spoil_valid: true,
            ..Default::default()
        };
        ctx.variables.insert("cond".to_owned(), "5".to_owned());
        ctx.variables.insert("pinter".to_owned(), "1".to_owned());
        ctx.item_counts.insert(3122, 1);
        ctx.item_counts.insert(3135, 1);

        let ok = on_skill_see(216, &ctx);
        assert_eq!(ok.actions.len(), 2);
        assert!(matches!(ok.actions[0], SecondProfAction::HStep(ref s) if s.gives == vec![(3136, 5)]));
        assert!(matches!(ok.actions[1], SecondProfAction::MarkSpoilSeen));

        // Paired negative control: spoil_valid = false grants nothing.
        ctx.spoil_valid = false;
        assert!(on_skill_see(216, &ctx).actions.is_empty());

        // Regression: parallel Norman (norman=3) + Pinter (pinter=1) branches must still drop Pinter ant lumps/beads.
        let mut parallel = SecondProfContext {
            status: QuestStatus::Started,
            class_id: 56,
            target_npc_id: 79,
            ..Default::default()
        };
        parallel.variables.insert("cond".to_owned(), "5".to_owned());
        parallel.variables.insert("norman".to_owned(), "3".to_owned());
        parallel.variables.insert("pinter".to_owned(), "1".to_owned());
        parallel.item_counts.insert(3122, 1);
        let lump = on_kill(216, &parallel, &mut fixed_rng(0.31));
        assert!(matches!(
            lump.actions.first(),
            Some(SecondProfAction::HStep(s)) if s.gives == vec![(3137, 1)]
        ));
    }

    #[test]
    fn q226_on_abort_clears_encounter_point_radars() {
        let mut ctx = SecondProfContext {
            status: QuestStatus::Started,
            ..Default::default()
        };
        ctx.variables.insert(
            "encounterPoints".to_owned(),
            "[[100,200,-300],[60,160,-300]]".to_owned(),
        );
        let out = on_abort(226, &ctx);
        assert!(matches!(out.actions.first(), Some(SecondProfAction::Abort)));
        assert!(out
            .actions
            .iter()
            .any(|a| matches!(a, SecondProfAction::ClearSpawns { npc_id: None })));
        let removed: Vec<[i32; 3]> = out
            .actions
            .iter()
            .filter_map(|a| match a {
                SecondProfAction::RemoveRadar(c) => Some(*c),
                _ => None,
            })
            .collect();
        assert_eq!(removed, vec![[100, 200, -300], [60, 160, -300]]);
        assert!(out
            .actions
            .iter()
            .any(|a| matches!(a, SecondProfAction::ClearRadars)));
    }

    #[test]
    fn q230_on_attack_locks_valid_pet_and_forfeits_on_owner_hit() {
        let mut ctx = SecondProfContext {
            status: QuestStatus::Started,
            target_npc_id: 5102,
            target_npc_owned: true,
            source_is_valid_pet: true,
            source_id: 9001,
            damage: 25,
            ..Default::default()
        };
        ctx.variables.insert("cond".to_owned(), "1".to_owned());
        ctx.variables.insert("duel".to_owned(), "1".to_owned());
        ctx.variables.insert("pet".to_owned(), "0".to_owned());

        let locked = on_attack(230, &ctx, &mut fixed_rng(0.5));
        assert!(matches!(
            locked.actions.first(),
            Some(SecondProfAction::HStep(s)) if s.variables_patch.get("pet").map(String::as_str) == Some("9001")
        ));

        // Paired negative control: non-summon hit forfeits duel (outcome 2 -> crystal 3362 + clear spawns/radars).
        ctx.source_is_valid_pet = false;
        let forfeit = on_attack(230, &ctx, &mut fixed_rng(0.5));
        assert!(matches!(
            forfeit.actions.first(),
            Some(SecondProfAction::HStep(s)) if s.gives == vec![(3362, 1)]
        ));
        assert!(forfeit
            .actions
            .iter()
            .any(|a| matches!(a, SecondProfAction::ClearSpawns { npc_id: None })));
    }

    #[test]
    fn q230_on_summon_death_requires_nonzero_matching_pet() {
        let mut ctx = SecondProfContext {
            status: QuestStatus::Started,
            source_id: 9001,
            ..Default::default()
        };
        ctx.variables.insert("cond".to_owned(), "1".to_owned());
        ctx.variables.insert("duel".to_owned(), "1".to_owned());
        ctx.variables.insert("pet".to_owned(), "0".to_owned());

        // Unattacked duel (pet = 0) must not match either a real summon id or the 0 sentinel.
        assert!(on_summon_death(230, &ctx).actions.is_empty());
        ctx.source_id = 0;
        assert!(on_summon_death(230, &ctx).actions.is_empty());

        // Locked pet mismatch and 0 sentinel must not trigger outcome 3 (crystal 3363).
        ctx.variables.insert("pet".to_owned(), "9001".to_owned());
        assert!(on_summon_death(230, &ctx).actions.is_empty());
        ctx.source_id = 9002;
        assert!(on_summon_death(230, &ctx).actions.is_empty());

        // Matching nonzero locked pet emits outcome 3 (crystal 3363), resets duel/pet, clears spawns/radars.
        ctx.source_id = 9001;
        let lost = on_summon_death(230, &ctx);
        assert!(matches!(
            lost.actions.first(),
            Some(SecondProfAction::HStep(s))
                if s.gives == vec![(3363, 1)]
                    && s.variables_patch.get("duel").map(String::as_str) == Some("0")
                    && s.variables_patch.get("pet").map(String::as_str) == Some("0")
        ));
        assert!(lost
            .actions
            .iter()
            .any(|a| matches!(a, SecondProfAction::ClearSpawns { npc_id: None })));
        assert!(lost
            .actions
            .iter()
            .any(|a| matches!(a, SecondProfAction::ClearRadars)));
    }

    #[test]
    fn q420_and_q421_pet_mechanics_and_client_condition() {
        let mut ctx = SecondProfContext::default();
        ctx.variables.insert("cond".to_owned(), "3".to_owned());
        assert_eq!(client_condition(420, &ctx), 2);
        ctx.variables.insert("cond".to_owned(), "2".to_owned());
        assert_eq!(client_condition(420, &ctx), 2);

        let mut ectx = SecondProfContext {
            status: QuestStatus::Started,
            level: 50,
            hatchling_valid_nearby: true,
            ..Default::default()
        };
        ectx.variables.insert("cond".to_owned(), "3".to_owned());
        ectx.variables.insert("trees".to_owned(), "15".to_owned());
        let ev = on_event(421, &ectx, "evolve", &DummyNames, &mut fixed_rng(0.5));
        assert!(matches!(ev.actions.first(), Some(SecondProfAction::PetEvolve)));
        assert!(ev.html.expect("evolve HTML").contains("Dragon Bugle"));
    }
}
