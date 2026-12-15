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
    let now = state.wall_clock.now_ms() as i64;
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
    let now = state.wall_clock.now_ms() as i64;
    let action = parts.get(1).copied().unwrap_or("status");
    let view = build_view(&runtime.store, state, castle_id, conn_id);
    let mut message = String::new();
    match action {
        "status" => {}
        "attack" | "defend" | "cancel" | "approve" => {
            let leader_ok = view.viewer_is_leader
                && view.viewer_clan_id > 0
                && view.viewer_clan_level >= l2_siege_core::rules::MIN_CLAN_LEVEL;
            if !leader_ok {
                message = "You must be a clan leader to register for this siege.".to_string();
            } else if let Some(index) = state
                .sim
                .living
                .sieges
                .iter()
                .position(|c| c.id == castle_id)
            {
                let castle = &mut state.sim.living.sieges[index];
                let registration_open =
                    !castle.active && now < castle.starts_at.saturating_sub(castle.lead_ms);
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
