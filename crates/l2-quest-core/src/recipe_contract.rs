//! Pure-safe Rust state machine for High-Grade Recipe Field Contracts (`Q1007`–`Q1013`).
//!
//! Mirrors `src/GameServer/Quest/RecipeFieldContract.js`:
//! - Eligibility (`can_start`, `can_talk`, `event_npc`)
//! - Dialogue rendering (`on_talk`, `pending_page`, `post_claim_page`)
//! - State transitions (`start`, `confirm_abandon`, `abandon`, reward pool selection, `on_kill`)
//! - Capacity-failure message lookup (`capacity_message`).
//!
//! The host JS wrapper only owns the async `InventoryMutations.run` + `PickupCapacity.reserve`
//! + `QuestStep.apply` lock around `claim`.

use std::collections::BTreeMap;

use crate::declarative::{NameLookup, QuestOutcome, QuestStatus, QuestStepSpec};
use crate::json::encode_u32_array;

/// Canonical active quest-giver NPC IDs bound to High-Grade Recipe Field Contracts (`Q1007`–`Q1013`).
/// Single source of truth shared between `l2-server` registration checks and live verifier sweeps.
pub const ACTIVE_CONTRACT_NPC_IDS: &[i32] = &[7862, 7844, 7515, 8274, 8263, 90002];

#[derive(Clone, Debug)]
pub struct ContractHunt {
    pub name: String,
    pub targets: Vec<i32>,
    pub count: u32,
}

#[derive(Clone, Debug)]
pub struct ContractPool {
    pub name: Option<String>,
    pub recipes: Vec<i32>,
}

#[derive(Clone, Debug)]
pub struct NextContractRef {
    pub id: i32,
    pub name: String,
    pub level: i32,
}

#[derive(Clone, Debug)]
pub struct ContractDef {
    pub id: i32,
    pub name: String,
    pub npc: i32,
    pub level: i32,
    pub brief: String,
    pub party_kill_credit: bool,
    pub requires_contract_id: Option<i32>,
    pub hunts: Vec<ContractHunt>,
    pub pools: Vec<ContractPool>,
    pub reward_ids: Vec<i32>,
    pub next_contract: Option<NextContractRef>,
}

#[derive(Clone, Debug)]
pub struct ContractContext {
    pub status: QuestStatus,
    pub kills: Vec<u32>,
    pub reward_id: i32,
    pub completed_once: bool,
    pub variables: BTreeMap<String, String>,
    pub level: i32,
    pub required_contract_completed_once: bool,
}

pub fn capacity_message(code: &str) -> Option<&'static str> {
    match code {
        "quest_reward_slots" => Some("Make room in your inventory to collect the recipe."),
        "quest_reward_weight" => Some("Lighten your load to collect the recipe."),
        "quest_reward_stack" => {
            Some("Your stack of this recipe is full. Clear room in the stack to collect it.")
        }
        _ => None,
    }
}

pub fn can_start(def: &ContractDef, ctx: &ContractContext) -> bool {
    ctx.level >= def.level
        && (def.requires_contract_id.is_none() || ctx.required_contract_completed_once)
}

pub fn can_talk(def: &ContractDef, ctx: &ContractContext) -> bool {
    ctx.status == QuestStatus::Started || can_start(def, ctx)
}

pub fn event_npc(def: &ContractDef, event: &str) -> Option<i32> {
    if matches!(event, "start" | "claim" | "confirm_abandon" | "abandon") {
        return Some(def.npc);
    }
    if let Some(rest) = event.strip_prefix("reward_") {
        if let Ok(idx) = rest.parse::<usize>() {
            if idx < def.pools.len() && rest == idx.to_string() {
                return Some(def.npc);
            }
        }
    }
    None
}

fn is_ready(def: &ContractDef, kills: &[u32]) -> bool {
    def.hunts
        .iter()
        .enumerate()
        .all(|(i, h)| kills.get(i).copied().unwrap_or(0) >= h.count)
}

fn page(name: &str, text: &str, actions: &[String]) -> String {
    format!(
        "<html><body>{name}<br><br>{text}<br><br>{}</body></html>",
        actions.join("<br>")
    )
}

fn link(quest_id: i32, event: &str, label: &str) -> String {
    format!(r#"<a action="bypass -h quest {quest_id} {event}">{label}</a>"#)
}

pub fn pending_page(
    def: &ContractDef,
    recipe_id: i32,
    message: &str,
    names: &impl NameLookup,
) -> String {
    let suffix = if message.is_empty() {
        String::new()
    } else {
        format!("<br>{message}")
    };
    page(
        &def.name,
        &format!("Reserved reward: {}.{suffix}", names.item_name(recipe_id)),
        &[
            link(def.id, "claim", "Collect the recipe"),
            link(def.id, "confirm_abandon", "Abandon the contract"),
        ],
    )
}

pub fn post_claim_page(
    def: &ContractDef,
    recipe_id: i32,
    actor_level: i32,
    names: &impl NameLookup,
) -> String {
    let mut text = format!("You received {}.", names.item_name(recipe_id));
    let mut actions = vec![link(def.id, "start", "Take another contract")];
    if let Some(next) = &def.next_contract {
        if actor_level >= next.level {
            actions.push(link(next.id, "show_quest", &next.name));
        } else {
            text.push_str(&format!("<br>Return at level {} for {}.", next.level, next.name));
        }
    }
    page(&def.name, &text, &actions)
}

pub fn on_talk(def: &ContractDef, ctx: &ContractContext, names: &impl NameLookup) -> String {
    if ctx.status != QuestStatus::Started {
        return page(
            &def.name,
            &def.brief,
            &[link(def.id, "start", "Accept the contract")],
        );
    }
    if ctx.reward_id != 0 {
        return pending_page(def, ctx.reward_id, "", names);
    }
    let mut lines = vec![def.brief.clone()];
    if def.party_kill_credit {
        lines.push(
            "Nearby kills that earn you a share of party rewards count toward the survey."
                .to_owned(),
        );
    }
    for (i, hunt) in def.hunts.iter().enumerate() {
        let mut target_names = Vec::new();
        for &t in &hunt.targets {
            let n = names.npc_name(t);
            if !target_names.contains(&n) {
                target_names.push(n);
            }
        }
        let have = ctx.kills.get(i).copied().unwrap_or(0);
        lines.push(format!(
            "{} ({}): {}/{}",
            hunt.name,
            target_names.join(", "),
            have,
            hunt.count
        ));
    }
    let mut actions = Vec::new();
    if is_ready(def, &ctx.kills) {
        for (i, pool) in def.pools.iter().enumerate() {
            let label = match &pool.name {
                Some(n) if !n.is_empty() => format!("Select {n}"),
                _ => "Submit the patrol report".to_owned(),
            };
            actions.push(link(def.id, &format!("reward_{i}"), &label));
        }
    }
    actions.push(link(def.id, "confirm_abandon", "Abandon the contract"));
    page(&def.name, &lines.join("<br>"), &actions)
}

fn receipt_vars(completed_once: bool) -> BTreeMap<String, String> {
    let mut m = BTreeMap::new();
    if completed_once {
        m.insert("completedOnce".to_owned(), "1".to_owned());
    }
    m
}

pub fn on_abort(ctx: &ContractContext) -> QuestStepSpec {
    QuestStepSpec {
        takes: Vec::new(),
        gives: Vec::new(),
        exp: 0,
        sp: 0,
        status: QuestStatus::Created,
        variables: receipt_vars(ctx.completed_once),
        beginner_received: None,
    }
}

pub fn on_event(
    def: &ContractDef,
    ctx: &ContractContext,
    event: &str,
    names: &impl NameLookup,
    rng: &mut impl FnMut() -> f64,
) -> QuestOutcome {
    if event == "start" {
        if ctx.status == QuestStatus::Started || !can_start(def, ctx) {
            return QuestOutcome::None;
        }
        let mut variables = receipt_vars(ctx.completed_once);
        variables.insert("cond".to_owned(), "1".to_owned());
        let next_ctx = ContractContext {
            status: QuestStatus::Started,
            kills: Vec::new(),
            reward_id: 0,
            completed_once: ctx.completed_once,
            variables: variables.clone(),
            level: ctx.level,
            required_contract_completed_once: ctx.required_contract_completed_once,
        };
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
            sound: Some("ItemSound.quest_accept"),
            html: Some(on_talk(def, &next_ctx, names)),
            retalk: false,
        };
    }
    if ctx.status != QuestStatus::Started {
        return QuestOutcome::None;
    }
    if event == "confirm_abandon" {
        return QuestOutcome::HtmlOnly {
            html: page(
                &def.name,
                "Abandon this contract and forfeit its progress?",
                &[
                    link(def.id, "abandon", "Abandon the contract"),
                    link(def.id, "show_quest", "Continue the contract"),
                ],
            ),
        };
    }
    if event == "abandon" {
        let step = on_abort(ctx);
        let next_ctx = ContractContext {
            status: QuestStatus::Created,
            kills: Vec::new(),
            reward_id: 0,
            completed_once: ctx.completed_once,
            variables: step.variables.clone(),
            level: ctx.level,
            required_contract_completed_once: ctx.required_contract_completed_once,
        };
        return QuestOutcome::Abort {
            step,
            html: Some(on_talk(def, &next_ctx, names)),
        };
    }

    let pool_idx = event
        .strip_prefix("reward_")
        .and_then(|s| s.parse::<usize>().ok().filter(|i| s == i.to_string()));
    let Some(idx) = pool_idx else {
        return QuestOutcome::None;
    };
    let Some(pool) = def.pools.get(idx) else {
        return QuestOutcome::None;
    };
    if pool.recipes.is_empty() || ctx.reward_id != 0 || !is_ready(def, &ctx.kills) {
        return QuestOutcome::None;
    }
    let pick = ((rng() * (pool.recipes.len() as f64)).floor() as usize).min(pool.recipes.len() - 1);
    let reward_id = pool.recipes[pick];
    let mut variables = ctx.variables.clone();
    if !ctx.kills.is_empty() {
        variables.insert("kills_json".to_owned(), encode_u32_array(&ctx.kills));
    }
    variables.insert("cond".to_owned(), "2".to_owned());
    variables.insert("rewardId".to_owned(), reward_id.to_string());
    QuestOutcome::ApplyStep {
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
        html: Some(pending_page(def, reward_id, "", names)),
        retalk: false,
    }
}

pub fn on_kill(def: &ContractDef, ctx: &ContractContext, target_npc_id: i32) -> QuestOutcome {
    if ctx.reward_id != 0 {
        return QuestOutcome::None;
    }
    let Some(group) = def
        .hunts
        .iter()
        .position(|h| h.targets.contains(&target_npc_id))
    else {
        return QuestOutcome::None;
    };
    let mut kills = ctx.kills.clone();
    if kills.len() <= group {
        kills.resize(group + 1, 0);
    }
    if kills[group] >= def.hunts[group].count {
        return QuestOutcome::None;
    }
    kills[group] += 1;
    let ready = is_ready(def, &kills);
    let mut variables = ctx.variables.clone();
    variables.insert("kills_json".to_owned(), encode_u32_array(&kills));
    QuestOutcome::ApplyStep {
        step: QuestStepSpec {
            takes: Vec::new(),
            gives: Vec::new(),
            exp: 0,
            sp: 0,
            status: QuestStatus::Started,
            variables,
            beginner_received: None,
        },
        sound: if ready {
            Some("ItemSound.quest_middle")
        } else {
            None
        },
        html: None,
        retalk: false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct StubNames;
    impl NameLookup for StubNames {
        fn item_name(&self, id: i32) -> String {
            format!("Item{id}")
        }
        fn npc_name(&self, id: i32) -> String {
            format!("Npc{id}")
        }
    }

    #[test]
    fn reward_selection_preserves_kills_json_for_state_roundtrip() {
        let def = ContractDef {
            id: 1007,
            name: "Test Contract".to_owned(),
            npc: 7000,
            level: 20,
            brief: "Hunt.".to_owned(),
            party_kill_credit: false,
            requires_contract_id: None,
            hunts: vec![ContractHunt {
                name: "Wolves".to_owned(),
                targets: vec![120],
                count: 5,
            }],
            pools: vec![ContractPool {
                name: None,
                recipes: vec![3000],
            }],
            reward_ids: vec![3000],
            next_contract: None,
        };
        let mut ctx = ContractContext {
            status: QuestStatus::Started,
            kills: vec![5],
            reward_id: 0,
            completed_once: false,
            variables: BTreeMap::new(),
            level: 25,
            required_contract_completed_once: false,
        };
        ctx.variables.insert("cond".to_owned(), "1".to_owned());
        let mut zero_rng = || 0.0;
        match on_event(&def, &ctx, "reward_0", &StubNames, &mut zero_rng) {
            QuestOutcome::ApplyStep { step, .. } => {
                assert_eq!(step.variables.get("kills_json").map(String::as_str), Some("[5]"));
                assert_eq!(step.variables.get("rewardId").map(String::as_str), Some("3000"));
                assert_eq!(step.variables.get("cond").map(String::as_str), Some("2"));
            }
            other => panic!("expected reward_0 ApplyStep, got {other:?}"),
        }
    }
}
