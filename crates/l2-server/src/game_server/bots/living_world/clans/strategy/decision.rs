//! A model chooses an option identifier and a reason. It cannot supply
//! coordinates, money, roster members, recipes, or an executable goal.
use super::*;
use policy::{EquipmentUpgradeTarget, RoleTriplet, StrategyTarget};

pub(super) const EVENT: &str = "clan_strategy";
const SYSTEM: &str = "Choose one listed strategic objective for a game clan. Weigh the leader's traits (0 to 10) and drive, available specialists, income, reserves, progress and recent results. Prefer completing useful work. The server owns execution and player orders. Return only the option ID and one allowed reason code.";

fn upgrades(items: &[EquipmentUpgradeTarget]) -> Vec<Value> {
    items
        .iter()
        .map(|u| {
            json!({"memberId":numeric(u.member_id),"itemId":numeric(u.item_id),
        "slot":numeric(u.slot),"role":u.role,"route":u.route,"cost":numeric(u.cost),
        "effort":numeric(u.effort),"sourceId":u.source_id,"raid":u.raid})
        })
        .collect()
}
pub(super) fn target(t: &StrategyTarget) -> Value {
    match t {
        StrategyTarget::AdvanceClan { level } => json!({"level":numeric(*level)}),
        StrategyTarget::EquipRoster { upgrades: rows } => json!({"upgrades":upgrades(rows)}),
        StrategyTarget::RaidPreparation {
            upgrades: rows,
            source_id,
        } => json!({"upgrades":upgrades(rows),"sourceId":source_id}),
        StrategyTarget::Recruit { roles, members } => {
            json!({"roles":roles,"members":numeric(*members)})
        }
        StrategyTarget::Treasury { adena } => json!({"adena":numeric(*adena)}),
        StrategyTarget::ClanHall { hall_id, adena } => {
            json!({"hallId":numeric(*hall_id),"adena":numeric(*adena)})
        }
        StrategyTarget::Maintain => json!({}),
    }
}
fn roles(r: &RoleTriplet) -> Value {
    json!({"tank":r.tank,"healer":r.healer,"buffer":r.buffer})
}
fn context(snap: &policy::SnapshotOutput, p: Option<&Value>) -> Value {
    let s = &snap.state;
    let mut traits = json!({});
    for (name, v) in policy::TRAITS.iter().zip(s.leader.traits) {
        traits[*name] = v.into()
    }
    let mut counts = json!({});
    for (name, n) in &s.roles {
        counts[name] = (*n).into()
    }
    let options=snap.candidates.iter().map(|c|json!({"id":c.id,"target":target(&c.target),"benefit":c.benefit,"cost":numeric(c.cost)})).collect::<Vec<_>>();
    let history = p.map_or(&[][..], |p| values(&p["history"]));
    let recent = history[history.len().saturating_sub(3)..]
        .iter()
        .map(progress::summary)
        .collect::<Vec<_>>();
    json!({"leader":{"id":numeric(s.leader.id),"drive":s.leader.drive,"traits":traits},
        "level":numeric(s.level),"members":s.members,"capacity":s.capacity,"available":s.available,"levels":s.levels.map(numeric),
        "roles":counts,"ready":roles(&s.ready),"capable":roles(&s.capable),
        "wallet":numeric(snap.wallet_rounded),"maintenance":numeric(s.maintenance),"income":numeric(s.income.round()),
        "hallId":s.hall_id.map(numeric),"failures":numeric(s.failures),"current":p.map(progress::summary),
        "recent":recent,"options":options})
}
pub(super) fn request(c: &SimClan, snap: &policy::SnapshotOutput, p: Option<&Value>) -> Request {
    let choices = snap
        .candidates
        .iter()
        .map(|c| c.id.as_str())
        .collect::<Vec<_>>();
    Request {
        bot: c.leader_id,
        event: EVENT,
        router: false,
        messages: vec![
            json!({"role":"system","content":SYSTEM}),
            json!({"role":"user","content":context(snap,p).to_string()}),
        ],
        schema: json!({"type":"object","required":["choice","reason"],"additionalProperties":false,
            "properties":{"choice":{"type":"string","enum":choices},"reason":{"type":"string","enum":policy::REASONS}}}),
        tokens: 128,
    }
}
pub(super) fn valid(v: &Value) -> bool {
    v.as_object().is_some_and(|o| o.len() == 2)
        && v["choice"].as_str().and_then(policy::label_for).is_some()
        && v["reason"]
            .as_str()
            .is_some_and(|r| policy::REASONS.contains(&r))
}
