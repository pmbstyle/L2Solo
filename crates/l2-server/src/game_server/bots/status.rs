//! Read-only projections for the C4 inspector. Never activate a hunter or
//! load their equipment and social tables to draw an information window.
use super::{companions, hot_bot_combat, living_world::BotState};
use crate::game_server::{GameRuntime, WorldState};

pub(in crate::game_server) fn intent<'a>(state: &WorldState, b: &'a BotState) -> &'a str {
    let visibility = &state.sim.living.bot_visibility;
    if b.dead {
        return "Waiting for revival";
    }
    if let Some(e) = b.errand.as_ref() {
        return e.purpose();
    }
    if let Some(p) = visibility.pve.get(&b.id) {
        if p.casting() {
            return "Casting";
        }
        if p.resting {
            return "Resting";
        }
        if p.target_npc_id.is_some() {
            return "Fighting";
        }
        if p.is_controlling() {
            return "Moving";
        }
    }
    if visibility.is_retaliating(b.id) {
        return "Defending";
    }
    match b.activity.as_str() {
        "hunting" => &b.mob_name,
        "const_wait" => "Waiting for party",
        "party_companion" => "Party orders",
        _ => &b.activity,
    }
}

pub(in crate::game_server) fn movement(state: &WorldState, b: &BotState) -> (usize, bool) {
    let (corners, moving) = state
        .sim
        .living
        .bot_visibility
        .pve
        .get(&b.id)
        .map_or((0, false), |p| p.steps());
    (
        corners.max(b.route.len()),
        moving || b.move_ends_ms > state.epoch_now_ms(),
    )
}

pub(super) fn nearby(world: &crate::game_server::LoadedWorldData, state: &WorldState, b: &BotState, now: u64) -> String {
    let mut ids = vec![];
    state
        .aoi_grid
        .query_radius_into(b.loc_x.into(), b.loc_y.into(), 1500., &mut ids);
    let (mut players, mut bots, mut mobs) = (0, 0, 0);
    for id in ids {
        let actor = i64::from(id);
        if actor == b.id {
            continue;
        }
        if state.char_to_conn.contains_key(&actor) {
            players += 1
        } else if state.sim.living.by_id.contains_key(&actor) {
            bots += 1
        } else if hot_bot_combat::is_huntable_mob(world, state, b.id as u32, id, now) {
            mobs += 1
        }
    }
    format!("Players {players} / bots {bots} / mobs {mobs}")
}

fn party(state: &WorldState, b: &BotState) -> String {
    if let Some((_, p)) = state.sim.parties.group_for_char(b.id) {
        let leader = p
            .names
            .get(&p.roster.leader())
            .map_or("unknown", String::as_str);
        let rules = state.sim.living.bot_visibility.orders.rules(b.id);
        return format!("{}, {:?}, leader {leader}", b.role, rules.stance);
    }
    let l = &state.sim.living;
    if let Some(members) = l.hunting_party(b.id)
        && let Some(lead) = members.first().and_then(|id| l.by_id.get(id))
    {
        return format!("{} hunters, leader {}", members.len(), l.bots[*lead].name);
    }
    b.party_id.clone().unwrap_or_else(|| "none".into())
}
fn none(s: &str) -> String {
    if s.is_empty() {
        "none".into()
    } else {
        s.into()
    }
}

pub(in crate::game_server) fn fields(
    rt: &GameRuntime,
    state: &WorldState,
    conn: u64,
    b: &BotState,
    details: bool,
) -> Vec<(&'static str, String)> {
    let mut result = Vec::with_capacity(14);
    let mut set = |k, v: String| result.push((k, v));
    let now = state.epoch_now_ms();
    let hot = b.phase == "hot";
    let me = state.sessions[&conn].actor.as_ref().expect("in-world session has an actor");
    let vis = &state.sim.living.bot_visibility;
    let own = me.clan_id > 0 && b.clan_id == me.clan_id;
    let available = companions::invite::check(state, b.id, own.then_some(me.clan_id))
        .and_then(|b| companions::availability(state, conn, b, own));
    if !details {
        set("Activity", b.activity.replace('_', " "));
        if hot {
            set("Intent", none(intent(state, b)))
        }
        set("Role", none(&b.role));
        if hot {
            set("Home", none(&b.home_region))
        } else {
            set("Region", none(&b.current_region))
        }
        set("Party", party(state, b));
        if hot {
            set("Hunting spot", none(&b.mob_name))
        } else {
            set("Goal", none(intent(state, b)))
        }
        let (trust, familiarity, _) = b.friendship(me.char_id, now);
        set(
            "Relationship",
            if familiarity > 0. || trust != 0. {
                format!("Trust {trust:.1} / familiarity {familiarity:.1}")
            } else {
                "No shared history".into()
            },
        );
        set("Invitation", available.err().unwrap_or("Available").into());
        if let Some(persona) = b.persona {
            let t = persona.traits;
            let pct = |v: f64| (v * 100.).round() as i32;
            set("Personality", persona.archetype.replace('_', " "));
            set("Drive", persona.drive.replace('_', " "));
            set(
                "Social traits",
                format!(
                    "Sociability {} / commitment {} / empathy {}",
                    pct(t.sociability),
                    pct(t.commitment),
                    pct(t.empathy)
                ),
            );
            set(
                "Style",
                format!(
                    "Caution {} / ambition {} / leadership {} / resilience {}",
                    pct(t.caution),
                    pct(t.ambition),
                    pct(t.assertiveness),
                    pct(t.resilience)
                ),
            );
        }
    } else {
        let at = now.max(0) as u64;
        if hot {
            let npc = vis
                .pve
                .get(&b.id)
                .and_then(|p| p.target_npc_id)
                .and_then(|id| state.npc_world.npcs.get(&id));
            set(
                "Target",
                npc.map_or_else(|| "none".into(), |n| format!("NPC {}", n.template.name)),
            );
            set("Nearby", nearby(&rt.world_data, state, b, at));
            let (_, moving) = movement(state, b);
            set(
                "Movement",
                if moving {
                    format!("Moving to {}, {}, {}", b.target_x, b.target_y, b.target_z)
                } else {
                    "idle".into()
                },
            );
            set("Blockers", available.err().unwrap_or("none").into());
        } else {
            set(
                "Region / spot",
                format!("{} / {}", b.current_region, b.spot_id),
            );
            set("Goal", none(intent(state, b)));
            set(
                "Travel",
                b.errand
                    .as_ref()
                    .map_or("none", |e| e.purpose())
                    .to_string(),
            );
            set(
                "Party bonds",
                format!("{} remembered partners", b.history.partners()),
            );
            set(
                "Vitals source",
                "Latest background simulation state. Refresh to update.".into(),
            );
        }
        let left = |id| {
            b.buffs
                .active
                .iter()
                .filter(|e| e.id == id)
                .filter_map(|e| e.expires_at_ms)
                .max()
                .unwrap_or(0)
                .saturating_sub(at)
                .div_ceil(1000)
        };
        set(
            "Buffs",
            format!(
                "WW {}s / Shield {}s / Haste {}s / Might {}s",
                left(1204),
                left(1040),
                left(1086),
                left(1068)
            ),
        );
        set(
            "Trade",
            b.merchant_title.clone().unwrap_or_else(|| "none".into()),
        );
        if b.mob_id != 0 {
            set(
                "Spot detail",
                format!("{} / Lv {} / {}", b.mob_name, b.mob_level, b.spot_id),
            )
        }
        set("Record", format!("{} kills / {} deaths", b.kills, b.deaths));
    }
    result
}
