//! Resolve a JS v1 composition by immutable character id. Validate conflicts
//! across the whole layout before changing anything. Missing bots are a
//! recoverable partial restore, preserving unrelated groups and their orders.
use super::{
    control::{self, Owner},
    *,
};
use companions::support_plan as plan;
use l2_bot_ai_planning_core::party_companion_planning as js;
use serde_json::{Value, json};

const IO: &str = "Could not access the saved party composition.";
const INVALID: &str = "Invalid saved party composition. Use .partysave again.";

pub(super) fn main_bots(state: &WorldState, owner: Owner) -> Vec<i64> {
    owner
        .main(state)
        .and_then(|p| state.sim.parties.members_of(p))
        .unwrap_or_default()
        .iter()
        .copied()
        .filter(|id| state.sim.living.by_id.contains_key(id))
        .collect()
}

fn refs(state: &WorldState, ids: &[i64]) -> Vec<Value> {
    let l = &state.sim.living;
    ids.iter()
        .filter_map(|id| Some(json!({"id":id,"name":&l.bots[*l.by_id.get(id)?].name})))
        .collect()
}

pub(super) fn save(
    rt: &GameRuntime,
    state: &WorldState,
    owner: Owner,
) -> Result<String, &'static str> {
    let main = main_bots(state, owner);
    if main.is_empty() {
        return Err("No active main party to save.");
    }
    let mut additional = vec![];
    for (p, _) in state.sim.parties.auxiliary(owner.id) {
        let g = state.sim.parties.groups.get(&p).ok_or(control::MISSING)?;
        additional
            .push(json!({"leaderId":g.roster.leader(),"members":refs(state,g.roster.members())}))
    }
    let value = json!({"version":1,"main":refs(state,&main),"additional":additional,
                     "support":plan::saved(state,owner.id,&main)});
    decode(&value, owner.id)?;
    let data = value.to_string();
    rt.store
        .lock()
        .map_err(|_| IO)?
        .save_party_preset(owner.id, &data, state.epoch_now_ms())
        .map_err(|_| IO)?;
    Ok(format!(
        "Saved main party ({} members) and {} additional parties.",
        main.len() + 1,
        additional.len()
    ))
}

fn rows(value: &Value) -> Option<Vec<js::RawPresetMember>> {
    Some(
        value
            .as_array()?
            .iter()
            .map(|m| js::RawPresetMember {
                id: m["id"].as_f64(),
                name: m["name"].as_str().map(str::to_owned),
            })
            .collect(),
    )
}

struct Saved {
    roster: js::NormalizedPreset,
    orders: Option<Vec<plan::Assignment>>,
}

fn decode(v: &Value, id: i64) -> Result<Saved, &'static str> {
    let roster = js::normalize_preset(
        &js::RawPresetInput {
            valid_root: v.is_object(),
            version: v["version"].as_f64(),
            main: rows(&v["main"]),
            additional: v["additional"].as_array().map(|a| {
                a.iter()
                    .map(|g| js::RawPresetAdditionalGroup {
                        leader_id: g["leaderId"].as_f64(),
                        members: rows(&g["members"]),
                    })
                    .collect()
            }),
        },
        id as f64,
    )?;
    let providers = roster.main.iter().map(|m| m.id as i64).collect::<Vec<_>>();
    let orders = plan::decode(v.get("support"), id, &providers)?;
    Ok(Saved { roster, orders })
}
fn load(rt: &GameRuntime, id: i64) -> Result<Saved, &'static str> {
    let data = rt
        .store
        .lock()
        .map_err(|_| IO)?
        .party_preset(id)
        .map_err(|_| IO)?
        .ok_or("No saved party composition. Use .partysave first.")?;
    decode(&serde_json::from_str(&data).map_err(|_| INVALID)?, id)
}
fn ids(rows: &[i64]) -> Vec<f64> {
    rows.iter().map(|&id| id as f64).collect()
}

fn assignments(
    state: &WorldState,
    owner: Owner,
    roster: &js::NormalizedPreset,
) -> Result<Vec<Option<u64>>, &'static str> {
    let parties = state.sim.parties.auxiliary(owner.id);
    let current = parties
        .iter()
        .map(|&(p, s)| js::ExistingGroupInput {
            current_and_assigned: valid_main(state, s),
            member_ids: ids(state.sim.parties.members_of(p).unwrap_or_default()),
        })
        .collect::<Vec<_>>();
    let matched = js::validate_existing_groups(&ids(&main_bots(state, owner)), &current, roster)?;
    Ok(matched
        .iter()
        .map(|i| i.map(|index| parties[index as usize].0))
        .collect())
}
fn audit(
    state: &WorldState,
    owner: Owner,
    roster: &js::NormalizedPreset,
    parties: &[Option<u64>],
) -> js::RestorationAuditResult {
    let l = &state.sim.living;
    let names = roster
        .main
        .iter()
        .chain(roster.additional.iter().flat_map(|g| &g.members))
        .filter_map(|m| Some((m.id, l.bots[*l.by_id.get(&(m.id as i64))?].name.clone())))
        .collect::<Vec<_>>();
    let live = parties
        .iter()
        .map(|p| {
            let s = p.and_then(|p| state.sim.parties.squad(p));
            let g = p.and_then(|p| state.sim.parties.groups.get(&p));
            js::RestorationGroupInput {
                present: g.is_some() && s.is_some(),
                number: s.map_or(0, |s| s.number),
                owner_id: g.map_or(0., |g| g.roster.leader() as f64),
                member_ids: g.map_or_else(Vec::new, |g| ids(g.roster.members())),
            }
        })
        .collect::<Vec<_>>();
    js::audit_restoration(roster, &ids(&main_bots(state, owner)), &live, &[], &names)
}

pub(super) fn describe(
    rt: &GameRuntime,
    state: &WorldState,
    owner: Owner,
) -> Result<Vec<js::PresetPartyDescription>, &'static str> {
    let Saved { roster, .. } = load(rt, owner.id)?;
    let groups = state
        .sim
        .parties
        .auxiliary(owner.id)
        .iter()
        .map(|(p, _)| ids(state.sim.parties.members_of(*p).unwrap_or_default()))
        .collect::<Vec<_>>();
    let name = &state.sessions[&owner.conn]
        .actor
        .as_ref()
        .ok_or(control::LEADER)?
        .name;
    Ok(js::describe_preset(
        name,
        &roster,
        &ids(&main_bots(state, owner)),
        &groups,
    ))
}

pub(super) fn restore(
    rt: &GameRuntime,
    state: &mut WorldState,
    owner: Owner,
    out: &mut Vec<OutboundCmd>,
) -> Result<String, &'static str> {
    let Saved { roster, orders } = load(rt, owner.id)?;
    let mut parties = assignments(state, owner, &roster)?;
    for m in &roster.main {
        let dist = state.sessions[&owner.conn].party_hub.distribution;
        let _ = control::add_main(rt, state, owner, m.id as i64, dist, out);
    }
    if owner.main(state).is_some() {
        for (current, saved) in parties.iter_mut().zip(&roster.additional) {
            let leader = saved.leader_id as i64;
            let Ok(p) = control::recruit(rt, state, owner, *current, leader, out) else {
                continue;
            };
            *current = Some(p);
            control::promote(state, p, leader)?;
            for member in &saved.members {
                if member.id != saved.leader_id {
                    let _ = control::recruit(rt, state, owner, Some(p), member.id as i64, out);
                }
            }
        }
    }
    let mut messages = audit(state, owner, &roster, &parties).messages;
    if let Some(orders) = orders {
        let present = main_bots(state, owner);
        let applied = plan::restore(state, owner.id, &present, &orders);
        if !orders.is_empty() {
            messages.push(format!("Support assignments: {applied}/{}.", orders.len()))
        }
    }
    Ok(messages.join("\n"))
}
