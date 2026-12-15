//! Castle siege herald dialog (`Siege/Herald.js`) and schedule helpers.

use l2_siege_core::catalog_data::{CASTLE_DEFS, GLUDIO_DEF};
use l2_siege_core::rules::{first_window, settings, SiegeSettings, SiegeSettingsInput};

use crate::config::SiegesConfig;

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

fn castle_name(castle_id: u32) -> &'static str {
    if GLUDIO_DEF.id == castle_id {
        return GLUDIO_DEF.name;
    }
    CASTLE_DEFS
        .iter()
        .find(|c| c.id == castle_id)
        .map(|c| c.name)
        .unwrap_or("Castle")
}

fn schedule_offset_hours(castle_id: u32) -> f64 {
    if GLUDIO_DEF.id == castle_id {
        return 0.0;
    }
    CASTLE_DEFS
        .iter()
        .find(|c| c.id == castle_id)
        .map(|c| f64::from(c.schedule_offset_hours))
        .unwrap_or(0.0)
}

pub(super) fn settings_for(cfg: &SiegesConfig, castle_id: u32) -> SiegeSettings {
    settings(&SiegeSettingsInput {
        enabled: cfg.enabled,
        first_start_ms: None,
        schedule_offset_hours: schedule_offset_hours(castle_id),
        interval_days: Some(cfg.interval_days.max(1.0)),
        registration_lead_minutes: Some(cfg.registration_lead_minutes.max(0.0)),
        bot_assembly_lead_minutes: None,
        duration_minutes: Some(cfg.duration_minutes.max(1.0)),
    })
}

/// `(starts_at, ends_at, registration_closes_at, active)` for a castle at `now_ms`.
pub(super) fn castle_schedule(cfg: &SiegesConfig, castle_id: u32, now_ms: i64) -> (i64, i64, i64, bool) {
    let s = settings_for(cfg, castle_id);
    let now = now_ms as f64;
    let starts = first_window(now, &s);
    let ends = starts + s.duration;
    let closes = starts - s.application_lead;
    let active = false;
    (starts as i64, ends as i64, closes as i64, active)
}

fn escape_html(value: &str) -> String {
    value
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

pub(super) fn render_herald_html(
    cfg: &SiegesConfig,
    castle_id: u32,
    now_ms: i64,
    message: &str,
) -> String {
    let name = castle_name(castle_id);
    let (starts, ends, closes, active) = castle_schedule(cfg, castle_id, now_ms);
    let mut html = format!("<html><body><center>{name} Castle Siege</center><br>");
    if !message.is_empty() {
        html.push_str(&format!("{}<br><br>", escape_html(message)));
    }
    html.push_str("Castle owner: NPC garrison<br>");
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
    html.push_str("<a action=\"bypass -h castle-siege status\">Refresh</a><br>");
    html.push_str("</body></html>");
    html
}

pub(super) fn siege_npc_talk(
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
    let html = render_herald_html(&cfg, castle_id, now, "");
    send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
    true
}

pub(super) fn siege_bypass(
    _runtime: &GameRuntime,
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
    let message = match parts.get(1).copied() {
        Some("status") | None => "",
        Some("attack") | Some("defend") | Some("cancel") | Some("approve") => {
            "You must be a clan leader to register for this siege."
        }
        _ => return,
    };
    let html = render_herald_html(&cfg, castle_id, now, message);
    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
}

/// Castle held by `clan_id`, or 0 (NPC garrison). Filled by the living-world
/// siege simulation once castles are captured.
pub(super) fn castle_owner_id_for_clan(_clan_id: i64) -> i32 {
    0
}
