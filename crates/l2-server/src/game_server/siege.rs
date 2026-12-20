//! Castle siege herald dialog (`Siege/Herald.js`) and schedule helpers.

use l2_siege_core::catalog_data::{CASTLE_DEFS, GLUDIO_DEF};
use l2_siege_core::rules::{first_window, settings, SiegeSettings, SiegeSettingsInput};

use crate::config::SiegesConfig;

use super::living_world::CastleState;
use super::*;

/// Castle id owning a herald NPC (`12253` for Gludio, catalog heralds for the rest).
pub(super) fn herald_castle_id(npc_self_id: u32) -> Option<u32> {
    if GLUDIO_DEF.herald.npc_id == npc_self_id {
        return Some(GLUDIO_DEF.id);
    }
    CASTLE_DEFS
        .iter()
        .find(|c| c.herald.npc_id == npc_self_id)
        .map(|c| c.id)
}

pub(super) fn castle_name(castle_id: u32) -> &'static str {
    if GLUDIO_DEF.id == castle_id {
        return GLUDIO_DEF.name;
    }
    CASTLE_DEFS
        .iter()
        .find(|c| c.id == castle_id)
        .map(|c| c.name)
        .unwrap_or("Castle")
}

pub(super) fn schedule_offset_hours(castle_id: u32) -> f64 {
    if GLUDIO_DEF.id == castle_id {
        return 0.0;
    }
    CASTLE_DEFS
        .iter()
        .find(|c| c.id == castle_id)
        .map(|c| f64::from(c.schedule_offset_hours))
        .unwrap_or(0.0)
}

/// First scheduled window override for a castle (`<castle>FirstStartAt`, then
/// global `firstStartAt`), parsed as UTC ISO-8601.
pub(super) fn first_start_ms(cfg: &SiegesConfig, castle_name: &str) -> Option<f64> {
    let raw = cfg
        .castle_first_start_at
        .get(&castle_name.to_ascii_lowercase())
        .map(String::as_str)
        .filter(|v| !v.is_empty())
        .or_else(|| {
            (!cfg.first_start_at.is_empty()).then_some(cfg.first_start_at.as_str())
        })?;
    timefmt::parse_iso_utc(raw).map(|v| v as f64)
}

pub(super) fn settings_for_castle(
    cfg: &SiegesConfig,
    castle_name: &str,
    offset_hours: f64,
) -> SiegeSettings {
    settings(&SiegeSettingsInput {
        enabled: cfg.enabled,
        first_start_ms: first_start_ms(cfg, castle_name),
        schedule_offset_hours: offset_hours,
        interval_days: Some(cfg.interval_days),
        registration_lead_minutes: Some(cfg.registration_lead_minutes),
        bot_assembly_lead_minutes: None,
        duration_minutes: Some(cfg.duration_minutes),
    })
}

pub(super) fn settings_for(cfg: &SiegesConfig, castle_id: u32) -> SiegeSettings {
    settings_for_castle(
        cfg,
        castle_name(castle_id),
        schedule_offset_hours(castle_id),
    )
}

/// `(starts_at, ends_at, registration_closes_at)` for a castle at `now_ms`.
pub(super) fn castle_schedule(
    cfg: &SiegesConfig,
    castle_id: u32,
    now_ms: i64,
) -> (i64, i64, i64) {
    let s = settings_for(cfg, castle_id);
    let now = now_ms as f64;
    let starts = first_window(now, &s);
    let ends = starts + s.duration;
    let closes = starts - s.application_lead;
    (starts as i64, ends as i64, closes as i64)
}

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Player/clan context for the herald HTML buttons.
#[derive(Clone, Debug, Default)]
pub(super) struct HeraldView {
    pub castle: Option<CastleState>,
    pub owner_name: Option<String>,
    pub attackers: Vec<String>,
    pub viewer_clan_id: i64,
    pub viewer_is_leader: bool,
    pub viewer_clan_level: i32,
    pub registration: Option<String>,
}

pub(super) fn render_herald_html(
    cfg: &SiegesConfig,
    castle_id: u32,
    now_ms: i64,
    message: &str,
    view: &HeraldView,
) -> String {
    let name = castle_name(castle_id);
    let (starts, ends, closes, active, registration_open) = match &view.castle {
        Some(c) => {
            let closes = c.starts_at.saturating_sub(c.lead_ms);
            (
                c.starts_at,
                c.ends_at,
                closes,
                c.active,
                !c.active && now_ms < closes,
            )
        }
        None => {
            let (starts, ends, closes) = castle_schedule(cfg, castle_id, now_ms);
            (starts, ends, closes, false, false)
        }
    };
    let mut html = format!("<html><body><center>{name} Castle Siege</center><br>");
    if !message.is_empty() {
        html.push_str(&format!("{}<br><br>", escape_html(message)));
    }
    let owner = view
        .owner_name
        .as_deref()
        .filter(|v| !v.is_empty())
        .unwrap_or("NPC garrison");
    html.push_str(&format!("Castle owner: {}<br>", escape_html(owner)));
    if active {
        html.push_str(&format!(
            "Siege active until {}.",
            timefmt::format_utc_minute(ends)
        ));
        html.push_str("<br>");
    } else {
        html.push_str(&format!(
            "Next siege: {}.",
            timefmt::format_utc_minute(starts)
        ));
        html.push_str("<br>");
        html.push_str(&format!(
            "Registration closes: {}.",
            timefmt::format_utc_minute(closes)
        ));
        html.push_str("<br>");
    }
    if !view.attackers.is_empty() {
        html.push_str(&format!(
            "Attackers: {}<br>",
            view.attackers
                .iter()
                .map(|n| escape_html(n))
                .collect::<Vec<_>>()
                .join(", ")
        ));
    }
    if let Some(entry) = &view.registration {
        html.push_str(&format!("Your registration: {}.<br>", escape_html(entry)));
    }
    if view.viewer_is_leader
        && view.viewer_clan_id > 0
        && view.viewer_clan_level >= l2_siege_core::rules::MIN_CLAN_LEVEL
        && registration_open
    {
        let owner_clan = view.castle.as_ref().and_then(|c| c.owner_clan_id);
        if owner_clan == Some(view.viewer_clan_id) {
            // Pending approvals are not registered by the native siege manager yet.
        } else {
            if view.registration.is_none() {
                html.push_str(
                    "<a action=\"bypass -h castle-siege attack\">Register as attacker</a><br>",
                );
            }
            if owner_clan.is_some() {
                html.push_str(
                    "<a action=\"bypass -h castle-siege defend\">Request defender registration</a><br>",
                );
            }
            if view.registration.is_some() {
                html.push_str(
                    "<a action=\"bypass -h castle-siege cancel\">Cancel registration</a><br>",
                );
            }
        }
    }
    html.push_str("<a action=\"bypass -h castle-siege status\">Refresh</a><br>");
    html.push_str("</body></html>");
    html
}

fn build_view(
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    castle_id: u32,
    conn_id: u64,
) -> HeraldView {
    let living = &state.sim.living;
    let castle = living.sieges.iter().find(|c| c.id == castle_id).cloned();
    let owner_name = castle.as_ref().and_then(|c| {
        c.owner_clan_id.and_then(|owner_id| {
            living
                .clans
                .iter()
                .find(|clan| clan.id == owner_id)
                .map(|clan| clan.name.clone())
                .or_else(|| {
                    store
                        .lock()
                        .ok()
                        .and_then(|st| st.clan_by_id(owner_id))
                        .map(|clan| clan.name)
                })
        })
    });
    let mut attackers = castle
        .as_ref()
        .map(|c| {
            c.registrations
                .iter()
                .filter(|(_, side)| side == "attacker")
                .filter_map(|(id, _)| {
                    if let Some(clan) = living.clans.iter().find(|clan| clan.id == *id) {
                        return Some(clan.name.clone());
                    }
                    store
                        .lock()
                        .ok()
                        .and_then(|st| st.clan_by_id(*id))
                        .map(|clan| clan.name)
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    attackers.dedup();
    let (viewer_clan_id, viewer_is_leader, viewer_clan_level) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .map(|actor| {
            let clan_id = actor.clan_id;
            if let Some(clan) = living.clans.iter().find(|c| c.id == clan_id) {
                (
                    clan_id,
                    clan.leader_id == actor.char_id,
                    clan.level,
                )
            } else if clan_id > 0 {
                // Player-managed clans live only in the shared database.
                store
                    .lock()
                    .ok()
                    .and_then(|st| st.clan_by_id(clan_id))
                    .map(|clan| {
                        (
                            clan_id,
                            clan.leader_id == actor.char_id,
                            clan.level,
                        )
                    })
                    .unwrap_or((clan_id, false, 0))
            } else {
                (0, false, 0)
            }
        })
        .unwrap_or((0, false, 0));
    let registration = castle.as_ref().and_then(|c| {
        c.registrations
            .iter()
            .find(|(id, _)| *id == viewer_clan_id)
            .map(|(_, side)| side.clone())
    });
    HeraldView {
        castle,
        owner_name,
        attackers,
        viewer_clan_id,
        viewer_is_leader,
        viewer_clan_level,
        registration,
    }
}

pub(super) fn siege_npc_talk(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    npc_object_id: u32,
    npc_self_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let cfg = state.sim.config.sieges.clone();
    if !cfg.enabled {
        return false;
    }
    let Some(castle_id) = herald_castle_id(npc_self_id) else {
        return false;
    };
    let now = state.epoch_now_ms();
    let view = build_view(store, state, castle_id, conn_id);
    let html = render_herald_html(&cfg, castle_id, now, "", &view);
    send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
    true
}

pub(super) fn siege_bypass(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let cfg = state.sim.config.sieges.clone();
    if !cfg.enabled {
        return;
    }
    let Some((npc_obj, npc_self)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.active_npc_talk.as_ref().map(|t| (t.object_id, t.self_id)))
    else {
        return;
    };
    let Some(castle_id) = herald_castle_id(npc_self) else {
        return;
    };
    let now = state.epoch_now_ms();
    let action = parts.get(1).copied().unwrap_or("status");
    let view = build_view(&runtime.store, state, castle_id, conn_id);
    let mut message = String::new();
    match action {
        "status" => {}
        "attack" | "defend" | "cancel" | "approve" => {
            let leader_check = l2_siege_core::rules::check_siege_registration(
                view.viewer_clan_id > 0,
                view.viewer_is_leader,
                view.viewer_clan_level,
                false,
                0,
                1,
                0,
                false,
                "cancel",
                false,
                false,
            );
            if !leader_check.ok {
                message = "You must be a clan leader to register for this siege.".to_string();
            } else if let Some(index) = state
                .sim
                .living
                .sieges
                .iter()
                .position(|c| c.id == castle_id)
            {
                let castle = &mut state.sim.living.sieges[index];
                let attack_check = l2_siege_core::rules::check_siege_registration(
                    true,
                    true,
                    view.viewer_clan_level,
                    castle.active,
                    now,
                    castle.starts_at,
                    castle.lead_ms,
                    false,
                    "attack",
                    castle.owner_clan_id.is_some(),
                    castle.owner_clan_id == Some(view.viewer_clan_id),
                );
                let registration_open = attack_check.registration_open;
                match action {
                    "attack" if registration_open => {
                        if castle.owner_clan_id != Some(view.viewer_clan_id)
                            && !castle
                                .registrations
                                .iter()
                                .any(|(id, _)| *id == view.viewer_clan_id)
                        {
                            castle
                                .registrations
                                .push((view.viewer_clan_id, "attacker".to_string()));
                        }
                    }
                    "cancel" => {
                        castle
                            .registrations
                            .retain(|(id, _)| *id != view.viewer_clan_id);
                    }
                    "defend" => {
                        message = "Defender registration is not available.".to_string();
                    }
                    _ => {}
                }
            }
        }
        _ => return,
    }
    let view = build_view(&runtime.store, state, castle_id, conn_id);
    let html = render_herald_html(&cfg, castle_id, now, &message, &view);
    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
}

/// Castle held by `clan_id`, or 0 (NPC garrison), from the living-world siege state.
pub(super) fn castle_owner_id_for_clan(state: &WorldState, clan_id: i64) -> i32 {
    state
        .sim
        .living
        .sieges
        .iter()
        .find(|c| c.owner_clan_id == Some(clan_id))
        .map(|c| c.id as i32)
        .unwrap_or(0)
}

/// Defender restart coordinates inside `castle_id` from the C4 castle catalog.
pub(super) fn castle_defender_restart_coords(castle_id: u32) -> Option<(i32, i32, i32)> {
    let pos = if GLUDIO_DEF.id == castle_id {
        GLUDIO_DEF.defender_restart
    } else {
        CASTLE_DEFS
            .iter()
            .find(|c| c.id == castle_id)?
            .defender_restart
    };
    Some((
        f64_to_i32(pos.loc_x),
        f64_to_i32(pos.loc_y),
        f64_to_i32(pos.loc_z),
    ))
}

/// Computes `(restart_destination, active_siege, defender_castle_id)` via
/// `l2_siege_core::rules::select_siege_restart_destination`.
///
/// `attacker_hq_alive` stays `false` until Siege HQ flags are spawned.
pub(super) fn siege_restart_info(
    state: &WorldState,
    clan_id: i64,
    x: f64,
    y: f64,
    z: f64,
) -> (&'static str, bool, Option<u32>) {
    let owned_castle_id = if clan_id > 0 {
        castle_owner_id_for_clan(state, clan_id) as u32
    } else {
        0
    };
    let owns_castle = owned_castle_id > 0;
    let participant = active_siege_participant(state, clan_id, x, y, z);
    let owned_siege_active = owns_castle
        && state
            .sim
            .living
            .sieges
            .iter()
            .any(|c| c.id == owned_castle_id && c.active);
    let is_defender =
        owns_castle || matches!(participant, Some((_, SiegeFaction::Defender)));
    let active_siege = participant.is_some() || owned_siege_active;
    let dest = l2_siege_core::rules::select_siege_restart_destination(
        false,
        is_defender,
        active_siege,
    );
    let defender_castle_id = if let Some((cid, SiegeFaction::Defender)) = participant {
        Some(cid)
    } else if owns_castle {
        Some(owned_castle_id)
    } else {
        None
    };
    (dest, active_siege, defender_castle_id)
}

/// Whether the `Die` packet castle-restart button should be enabled and
/// `RestartPoint(2)` accepted for this player.
pub(super) fn can_restart_at_castle(
    state: &WorldState,
    clan_id: i64,
    x: f64,
    y: f64,
    z: f64,
) -> (bool, bool, Option<u32>) {
    let (dest, active_siege, castle_id) = siege_restart_info(state, clan_id, x, y, z);
    let valid_castle = castle_id.filter(|&cid| castle_defender_restart_coords(cid).is_some());
    let castle_ok =
        matches!(dest, "defenderCastle" | "massPlatform") && valid_castle.is_some();
    (castle_ok, active_siege, valid_castle)
}


#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum SiegeFaction {
    Attacker,
    Defender,
}

fn battlefield_for_castle(castle_id: u32) -> Option<&'static l2_siege_core::catalog_data::ZoneAreaDef> {
    if GLUDIO_DEF.id == castle_id {
        return Some(&GLUDIO_DEF.battlefield);
    }
    CASTLE_DEFS
        .iter()
        .find(|def| def.id == castle_id)
        .map(|def| &def.battlefield)
}

fn bounds_contain(bounds: &[f64; 6], x: f64, y: f64, z: f64) -> bool {
    x >= bounds[0]
        && x <= bounds[3]
        && y >= bounds[1]
        && y <= bounds[4]
        && z >= bounds[2]
        && z <= bounds[5]
}

/// `Siege/Rules.contains(coords, zone)`: polygon/bounds/area containment.
fn zone_contains(zone: &l2_siege_core::catalog_data::ZoneAreaDef, x: f64, y: f64, z: f64) -> bool {
    if !zone.areas.is_empty() {
        return zone.areas.iter().any(|area| bounds_contain(area, x, y, z));
    }
    if !bounds_contain(&zone.bounds, x, y, z) {
        return false;
    }
    if zone.points.is_empty() {
        return true;
    }
    let mut inside = false;
    let mut j = zone.points.len() - 1;
    for i in 0..zone.points.len() {
        let (ax, ay) = (zone.points[j][0], zone.points[j][1]);
        let (bx, by) = (zone.points[i][0], zone.points[i][1]);
        if (ay > y) != (by > y) && x < ax + (bx - ax) * (y - ay) / (by - ay) {
            inside = !inside;
        }
        j = i;
    }
    inside
}

/// `Siege/Rules.side`: owner clan defends; registered attacker/defender sides
/// come from the castle registrations.
fn siege_side(castle: &CastleState, clan_id: i64) -> Option<SiegeFaction> {
    if clan_id == 0 {
        return None;
    }
    if castle.owner_clan_id == Some(clan_id) {
        return Some(SiegeFaction::Defender);
    }
    castle
        .registrations
        .iter()
        .find(|(registered, _)| *registered == clan_id)
        .and_then(|(_, side)| match side.as_str() {
            "attacker" => Some(SiegeFaction::Attacker),
            "defender" => Some(SiegeFaction::Defender),
            _ => None,
        })
}

/// Active-siege participant for a character at `(x, y, z)`: inside an active
/// castle's battlefield, holding a side, and attackers must not own another
/// castle (JS `CastleSiege.participant`).
pub(super) fn active_siege_participant(
    state: &WorldState,
    clan_id: i64,
    x: f64,
    y: f64,
    z: f64,
) -> Option<(u32, SiegeFaction)> {
    if clan_id == 0 {
        return None;
    }
    let sieges = &state.sim.living.sieges;
    for castle in sieges {
        if !castle.active {
            continue;
        }
        let Some(zone) = battlefield_for_castle(castle.id) else {
            continue;
        };
        if !zone_contains(zone, x, y, z) {
            continue;
        }
        let Some(faction) = siege_side(castle, clan_id) else {
            continue;
        };
        if faction == SiegeFaction::Attacker
            && sieges
                .iter()
                .any(|other| other.id != castle.id && other.owner_clan_id == Some(clan_id))
        {
            return None;
        }
        return Some((castle.id, faction));
    }
    None
}

/// JS `Siege/Runtime.enemies`: both characters are participants of the same
/// active siege, come from different clans, and at least one is an attacker.
#[allow(clippy::too_many_arguments)]
pub(super) fn siege_enemies(
    state: &WorldState,
    actor_clan_id: i64,
    actor_x: f64,
    actor_y: f64,
    actor_z: f64,
    viewer_clan_id: i64,
    viewer_x: f64,
    viewer_y: f64,
    viewer_z: f64,
) -> bool {
    let Some((castle_id, actor_side)) =
        active_siege_participant(state, actor_clan_id, actor_x, actor_y, actor_z)
    else {
        return false;
    };
    let Some((viewer_castle, viewer_side)) =
        active_siege_participant(state, viewer_clan_id, viewer_x, viewer_y, viewer_z)
    else {
        return false;
    };
    castle_id == viewer_castle
        && actor_clan_id != viewer_clan_id
        && (actor_side == SiegeFaction::Attacker || viewer_side == SiegeFaction::Attacker)
}

/// JS `Siege/Runtime.relation(actor, viewer)`: participant/attacker bits and,
/// when a viewer is supplied, the viewer-dependent ally/enemy bits.
pub(super) fn relation_bits(
    state: &WorldState,
    actor_clan_id: i64,
    actor_x: f64,
    actor_y: f64,
    actor_z: f64,
    viewer: Option<(i64, f64, f64, f64)>,
) -> i32 {
    let Some((castle_id, faction)) =
        active_siege_participant(state, actor_clan_id, actor_x, actor_y, actor_z)
    else {
        return 0;
    };
    let (viewer_active, viewer_participant, viewer_attacker, same_clan) = match viewer {
        Some((viewer_clan_id, viewer_x, viewer_y, viewer_z)) => {
            match active_siege_participant(state, viewer_clan_id, viewer_x, viewer_y, viewer_z) {
                Some((viewer_castle, viewer_faction)) if viewer_castle == castle_id => (
                    true,
                    true,
                    viewer_faction == SiegeFaction::Attacker,
                    actor_clan_id == viewer_clan_id,
                ),
                _ => (false, false, false, false),
            }
        }
        None => (false, false, false, false),
    };
    l2_siege_core::rules::siege_relation_bits(
        true,
        true,
        faction == SiegeFaction::Attacker,
        viewer_active,
        viewer_participant,
        viewer_attacker,
        same_clan,
    )
    .0
}
