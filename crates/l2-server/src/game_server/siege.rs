//! Castle siege herald dialog (`Siege/Herald.js`) and schedule helpers.

use l2_siege_core::catalog_data::{CASTLE_DEFS, GLUDIO_DEF};
use l2_siege_core::rules::{first_window, next_start_at, settings, SiegeSettings, SiegeSettingsInput};

use crate::config::SiegesConfig;

use super::*;

#[derive(Clone, Debug)]
pub(super) struct CastleState {
    pub id: u32,
    pub name: String,
    pub starts_at: i64,
    pub ends_at: i64,
    pub active: bool,
    pub owner_clan_id: Option<i64>,
    pub attacker_clan_id: Option<i64>,
    /// Residence tax percentage (C4 `castle.taxPercent`); the shop applies
    /// `min(tax_percent, SevenSigns.taxLimit())` when the castle is owned.
    pub tax_percent: i64,
    /// Castle treasury Adena, capped at `MAX_ADENA`; taxed NPC purchases credit it.
    pub treasury: i64,
    pub registrations: Vec<(i64, String)>,
    pub score: f64,
    pub herald_x: i32,
    pub herald_y: i32,
    pub herald_z: i32,
    pub interval_ms: i64,
    pub lead_ms: i64,
    pub duration_ms: i64,
    /// Geodata route computed off-thread for attacking clans.
    pub route: Option<Vec<(i32, i32, i32)>>,
    pub route_requested: bool,
}

pub(super) fn build_castles(config: &SimulationConfig, now_ms: i64) -> Vec<CastleState> {
    let mut out = Vec::new();
    let gludio = &GLUDIO_DEF;
    let gs = settings_for_castle(&config.sieges, gludio.name, 0.0);
    let g_start = first_window(now_ms as f64, &gs) as i64;
    out.push(CastleState {
        id: gludio.id,
        name: gludio.name.to_string(),
        starts_at: g_start,
        ends_at: g_start + gs.duration as i64,
        active: false,
        owner_clan_id: None,
        attacker_clan_id: None,
        tax_percent: l2_siege_core::tax::STARTING_TAX_PCT,
        treasury: 0,
        registrations: Vec::new(),
        score: 0.0,
        herald_x: gludio.herald.position.loc_x as i32,
        herald_y: gludio.herald.position.loc_y as i32,
        herald_z: gludio.herald.position.loc_z as i32,
        interval_ms: gs.interval as i64,
        lead_ms: gs.application_lead as i64,
        duration_ms: gs.duration as i64,
        route: None,
        route_requested: false,
    });
    for def in CASTLE_DEFS {
        let s = settings_for_castle(
            &config.sieges,
            def.name,
            f64::from(def.schedule_offset_hours),
        );
        let start = first_window(now_ms as f64, &s) as i64;
        out.push(CastleState {
            id: def.id,
            name: def.name.to_string(),
            starts_at: start,
            ends_at: start + s.duration as i64,
            active: false,
            owner_clan_id: None,
            attacker_clan_id: None,
            tax_percent: l2_siege_core::tax::STARTING_TAX_PCT,
            treasury: 0,
            registrations: Vec::new(),
            score: 0.0,
            herald_x: def.herald.position.loc_x as i32,
            herald_y: def.herald.position.loc_y as i32,
            herald_z: def.herald.position.loc_z as i32,
            interval_ms: s.interval as i64,
            lead_ms: s.application_lead as i64,
            duration_ms: s.duration as i64,
            route: None,
            route_requested: false,
        });
    }
    out
}

/// Initializes base castle state, finance, ownership, and registrations once on boot.
pub(super) fn ensure_castles_initialized(
    sim: &mut WorldSim,
    store: &Arc<Mutex<WorldStore>>,
    now_ms: i64,
) {
    if sim.sieges_initialized {
        return;
    }
    sim.sieges = build_castles(&sim.config, now_ms);
    if let Ok(st) = store.lock() {
        if let Ok(rows) = st.load_castle_finance() {
            for row in rows {
                if let Some(castle) = sim
                    .sieges
                    .iter_mut()
                    .find(|c| i64::from(c.id) == row.castle_id)
                {
                    castle.tax_percent = row.tax_percent;
                    castle.treasury = row.treasury;
                }
            }
        }
        if let Ok(owners) = st.load_castle_ownership() {
            for row in owners {
                if row.owner_clan_id > 0 {
                    if let Some(castle) = sim
                        .sieges
                        .iter_mut()
                        .find(|c| i64::from(c.id) == row.castle_id)
                    {
                        castle.owner_clan_id = Some(row.owner_clan_id);
                    }
                }
            }
        }
    }
    hydrate_castle_registrations_into_runtime(store, &mut sim.sieges);
    sim.sieges_initialized = true;
}

/// Advances missed castle siege windows and activates due windows.
/// Returns the IDs of castles that transitioned from inactive to active this tick.
pub(super) fn tick_base_siege_start_and_missed(sim: &mut WorldSim, now_ms: i64) -> Vec<u32> {
    if !sim.config.sieges.enabled {
        return Vec::new();
    }
    let mut newly_activated = Vec::new();
    for castle in &mut sim.sieges {
        if !castle.active && now_ms >= castle.ends_at {
            let interval = castle.interval_ms.max(1);
            let lead = castle.lead_ms;
            let duration = castle.duration_ms.max(1);
            let next = next_start_at(
                castle.starts_at as f64,
                now_ms as f64,
                interval as f64,
                lead as f64,
            ) as i64;
            castle.starts_at = next;
            castle.ends_at = next + duration;
            castle.route = None;
            castle.route_requested = false;
            castle.registrations.clear();
            sim.cleared_siege_registrations.push(castle.id);
        } else if !castle.active && now_ms >= castle.starts_at && now_ms < castle.ends_at {
            castle.active = true;
            castle.score = 0.0;
            newly_activated.push(castle.id);
        }
    }
    newly_activated
}

/// Closes ended active sieges, advances their schedules, and drains all cleared registration IDs.
pub(super) fn finalize_ended_sieges(sim: &mut WorldSim, now_ms: i64) -> Vec<u32> {
    if sim.config.sieges.enabled {
        for castle in &mut sim.sieges {
            if castle.active && now_ms >= castle.ends_at {
                let interval = castle.interval_ms.max(1);
                let lead = castle.lead_ms;
                let duration = castle.duration_ms.max(1);
                let next = next_start_at(
                    castle.starts_at as f64,
                    now_ms as f64,
                    interval as f64,
                    lead as f64,
                ) as i64;
                castle.active = false;
                castle.attacker_clan_id = None;
                castle.score = 0.0;
                castle.registrations.clear();
                castle.starts_at = next;
                castle.ends_at = next + duration;
                castle.route = None;
                castle.route_requested = false;
                sim.cleared_siege_registrations.push(castle.id);
            }
        }
    }
    sim.cleared_siege_registrations.drain(..).collect()
}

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
    let castle = state.sim.sieges.iter().find(|c| c.id == castle_id).cloned();
    let owner_name = castle.as_ref().and_then(|c| {
        c.owner_clan_id.and_then(|owner_id| {
            super::bots::clan_name(&state.sim.living, owner_id).or_else(|| {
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
                    if let Some(name) = super::bots::clan_name(&state.sim.living, *id) {
                        return Some(name);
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
            if let Some((is_leader, level)) =
                super::bots::clan_leader_and_level(&state.sim.living, clan_id, actor.char_id)
            {
                (clan_id, is_leader, level)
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
                .sieges
                .iter()
                .position(|c| c.id == castle_id)
            {
                let castle = &mut state.sim.sieges[index];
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
                            if let Ok(mut st) = runtime.store.lock() {
                                if let Err(err) = st.save_castle_siege_registrations(
                                    i64::from(castle_id),
                                    &castle.registrations,
                                ) {
                                    eprintln!("l2-server: failed to save siege registrations for castle {castle_id}: {err}");
                                }
                            }
                        }
                    }
                    "cancel" => {
                        let prev_len = castle.registrations.len();
                        castle
                            .registrations
                            .retain(|(id, _)| *id != view.viewer_clan_id);
                        if castle.registrations.len() != prev_len {
                            if let Ok(mut st) = runtime.store.lock() {
                                if let Err(err) = st.save_castle_siege_registrations(
                                    i64::from(castle_id),
                                    &castle.registrations,
                                ) {
                                    eprintln!("l2-server: failed to save siege registrations for castle {castle_id}: {err}");
                                }
                            }
                        }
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

/// Hydrates persisted siege `registrations` from `castle_sieges.state` into `sim.sieges` on boot.
pub(super) fn hydrate_castle_registrations_into_runtime(
    store: &Arc<Mutex<WorldStore>>,
    sieges: &mut [CastleState],
) {
    let reg_map = match store.lock() {
        Ok(st) => match st.load_castle_siege_registrations() {
            Ok(map) => map,
            Err(err) => {
                eprintln!("l2-server: failed to load castle siege registrations: {err}");
                return;
            }
        },
        Err(_) => return,
    };
    for castle in sieges.iter_mut() {
        if let Some(regs) = reg_map.get(&castle.id) {
            for (clan_id, side) in regs {
                if !castle.registrations.iter().any(|(id, _)| id == clan_id) {
                    castle.registrations.push((*clan_id, side.clone()));
                }
            }
        }
    }
}

/// Hydrates persisted `formerOwners` from `castle_sieges.state` into `SiegeRuntimeState` on boot.
pub(super) fn hydrate_castle_ownership_into_runtime(
    store: &Arc<Mutex<WorldStore>>,
    siege_runtime: &mut SiegeRuntimeState,
) {
    let rows = match store.lock() {
        Ok(st) => match st.load_castle_ownership() {
            Ok(r) => r,
            Err(err) => {
                eprintln!("l2-server: failed to hydrate castle former_owners: {err}");
                return;
            }
        },
        Err(_) => {
            eprintln!("l2-server: store lock poisoned while hydrating castle former_owners");
            return;
        }
    };
    for row in rows {
        if let Ok(cid) = u32::try_from(row.castle_id) {
            if !row.former_owners.is_empty() {
                siege_runtime.former_owners.insert(cid, row.former_owners);
            }
        }
    }
}

/// Computes `(restart_destination, active_siege, defender_castle_id)` via
/// `l2_siege_core::rules::select_siege_restart_destination`.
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
            .sieges
            .iter()
            .any(|c| c.id == owned_castle_id && c.active);
    let is_defender =
        owns_castle || matches!(participant, Some((_, SiegeFaction::Defender)));
    let active_siege = participant.is_some() || owned_siege_active;
    let attacker_hq_alive = matches!(participant, Some((cid, SiegeFaction::Attacker))
        if has_alive_hq_for_clan(state, cid, clan_id));
    let dest = l2_siege_core::rules::select_siege_restart_destination(
        attacker_hq_alive,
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
    let sieges = &state.sim.sieges;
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
        let side_str = match faction {
            SiegeFaction::Attacker => "attacker",
            SiegeFaction::Defender => "defender",
        };
        let owns_other = faction == SiegeFaction::Attacker
            && sieges
                .iter()
                .any(|other| other.id != castle.id && other.owner_clan_id == Some(clan_id));
        if !l2_siege_core::rules::evaluate_siege_participant(
            castle.active,
            true,
            Some(side_str),
            owns_other,
        )
        .participant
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

// ---------------------------------------------------------------------------
// Castle services, recovery functions, attackable doors, towers, HQ,
// Holy Artifact capture, and guard respawn runtime.
// ---------------------------------------------------------------------------

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use l2_c4_protocol::door_packets::{encode_door_info, encode_door_status_update};
use l2_c4_protocol::game_responses::{encode_action_failed, encode_delete_ob};
use l2_clan_core::lifecycle::{CLAN_PRIV_CS_OPEN_DOOR, CLAN_PRIV_CS_OTHER_RIGHTS};
use l2_economy_verified::siege_mass_teleporter_delay_ms;
use l2_hot_world_core::{EntitySpec, FLAG_ALIVE, FLAG_NPC, FLAG_SIEGE_GUARD};
use l2_siege_core::catalog_data::{CatalogArtifactDef, CatalogDoorDef, CatalogTowerDef};
use l2_siege_core::rules::{
    check_hq_placement, check_seal_of_ruler, evaluate_artifact_capture,
    evaluate_siege_guard_respawn, HEADQUARTERS, SEAL,
};

use crate::data_loader::{CastleServiceDef, LoadedWorldData, NpcTemplate};
use crate::persistence::{CastleFunctionRow, WorldStore};

use super::npc_world::NpcInstance;

pub(super) const INITIAL_CASTLE_DOOR_OBJECT_ID: u32 = 500_000;
const MAX_CASTLE_DOOR_OBJECT_ID: u32 = 599_999;
pub(super) const LIFE_CONTROL_TOWER_NPC_ID: u32 = 12314;
pub(super) const SIEGE_HQ_NPC_ID: u32 = 12024;
const SIEGE_HQ_MAX_HP: f64 = 158_000.0;
const CONTROL_TOWER_MAX_HP: f64 = 250_000.0;
const CASTLE_FUNC_LEASE_MS: i64 = 7 * 86_400 * 1_000;
const SIEGE_STRUCTURE_TICK_INTERVAL_MS: u64 = 1_000;

pub(super) const CASTLE_FUNC_TELEPORT: i32 = 1;
pub(super) const CASTLE_FUNC_SUPPORT: i32 = 2;
pub(super) const CASTLE_FUNC_HP_REGEN: i32 = 3;
pub(super) const CASTLE_FUNC_MP_REGEN: i32 = 4;
const CASTLE_FUNC_EXP_RESTORE: i32 = 5;

/// Runtime state for a single attackable castle door.
#[derive(Clone, Debug)]
pub(super) struct CastleDoorState {
    pub object_id: u32,
    pub castle_id: u32,
    pub door_id: u32,
    pub group: &'static str,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub hp: i64,
    pub max_hp: i64,
    pub open: bool,
    pub default_open: bool,
    pub invulnerable: bool,
    pub p_def: i32,
}

impl CastleDoorState {
    #[inline]
    pub fn is_destroyed(&self) -> bool {
        self.hp <= 0
    }
}

/// Runtime state for a Life Control Tower (`12314`) or Flame Control Tower (`12342`).
#[derive(Clone, Debug)]
pub(super) struct CastleTowerState {
    #[cfg_attr(not(test), allow(dead_code))]
    pub object_id: u32,
    pub castle_id: u32,
    pub is_life_tower: bool,
    pub alive: bool,
}

/// Runtime state for an attacking clan's Siege HQ flag (`12024`).
#[derive(Clone, Debug)]
pub(super) struct SiegeHqState {
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub alive: bool,
}

/// Runtime state for a castle Holy Artifact (Seal of Ruler target).
#[derive(Clone, Debug)]
pub(super) struct CastleArtifactState {
    pub object_id: u32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub required_doors: &'static [u32],
    pub seal_owner_clan_id: i64,
}

/// Runtime state for a single siege guard spawn slot.
#[derive(Clone, Debug)]
pub(super) struct SiegeGuardEntry {
    pub castle_id: u32,
    pub npc_id: u32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub head: i32,
    pub respawn_sec: u64,
    pub object_id: Option<u32>,
    pub dead: bool,
    pub respawn_at_ms: u64,
}

/// Pending defender mass-teleporter execution scheduled during peace or active siege.
#[derive(Clone, Debug)]
pub(super) struct PendingMassTeleport {
    pub execute_at_ms: u64,
    pub scheduled_during_siege: bool,
}

/// Live siege structure, guard, HQ, artifact, and mass-teleport state.
#[derive(Debug)]
pub(super) struct SiegeRuntimeState {
    pub next_door_object_id: u32,
    pub doors: HashMap<u32, CastleDoorState>,
    pub door_by_catalog_id: HashMap<u32, u32>,
    pub towers: HashMap<u32, CastleTowerState>,
    pub hqs: HashMap<(u32, i64), SiegeHqState>,
    pub hq_by_object_id: HashMap<u32, (u32, i64)>,
    pub artifacts: HashMap<u32, Vec<CastleArtifactState>>,
    pub artifact_by_object_id: HashMap<u32, u32>,
    pub guards: Vec<SiegeGuardEntry>,
    pub guard_by_object_id: HashMap<u32, usize>,
    pub former_owners: HashMap<u32, Vec<i64>>,
    pub initialized_castles: HashMap<u32, bool>,
    pub active_castles: HashSet<u32>,
    pub pending_mass_teleports: HashMap<u32, PendingMassTeleport>,
    pub next_tick_ms: u64,
}

impl Default for SiegeRuntimeState {
    fn default() -> Self {
        Self {
            next_door_object_id: INITIAL_CASTLE_DOOR_OBJECT_ID,
            doors: HashMap::new(),
            door_by_catalog_id: HashMap::new(),
            towers: HashMap::new(),
            hqs: HashMap::new(),
            hq_by_object_id: HashMap::new(),
            artifacts: HashMap::new(),
            artifact_by_object_id: HashMap::new(),
            guards: Vec::new(),
            guard_by_object_id: HashMap::new(),
            former_owners: HashMap::new(),
            initialized_castles: HashMap::new(),
            active_castles: HashSet::new(),
            pending_mass_teleports: HashMap::new(),
            next_tick_ms: 0,
        }
    }
}

impl SiegeRuntimeState {
    pub(super) fn clear(&mut self) {
        *self = Self::default();
    }

    fn allocate_door_object_id(&mut self) -> u32 {
        let id = self.next_door_object_id;
        self.next_door_object_id = self.next_door_object_id.wrapping_add(1);
        if self.next_door_object_id < INITIAL_CASTLE_DOOR_OBJECT_ID
            || self.next_door_object_id > MAX_CASTLE_DOOR_OBJECT_ID
        {
            self.next_door_object_id = INITIAL_CASTLE_DOOR_OBJECT_ID;
        }
        id
    }
}

fn castle_doors_def(castle_id: u32) -> &'static [CatalogDoorDef] {
    if GLUDIO_DEF.id == castle_id {
        return GLUDIO_DEF.doors;
    }
    CASTLE_DEFS
        .iter()
        .find(|c| c.id == castle_id)
        .map(|c| c.doors)
        .unwrap_or(&[])
}

fn castle_towers_def(castle_id: u32) -> &'static [CatalogTowerDef] {
    if GLUDIO_DEF.id == castle_id {
        return GLUDIO_DEF.towers;
    }
    CASTLE_DEFS
        .iter()
        .find(|c| c.id == castle_id)
        .map(|c| c.towers)
        .unwrap_or(&[])
}

fn castle_artifacts_def(castle_id: u32) -> Vec<CatalogArtifactDef> {
    if GLUDIO_DEF.id == castle_id {
        return vec![GLUDIO_DEF.artifact];
    }
    CASTLE_DEFS
        .iter()
        .find(|c| c.id == castle_id)
        .map(|c| c.artifacts.to_vec())
        .unwrap_or_default()
}

fn castle_guards_def(castle_id: u32) -> &'static [[i64; 7]] {
    if GLUDIO_DEF.id == castle_id {
        return GLUDIO_DEF.guards;
    }
    CASTLE_DEFS
        .iter()
        .find(|c| c.id == castle_id)
        .map(|c| c.guards)
        .unwrap_or(&[])
}

fn castle_grounds_zone(
    castle_id: u32,
) -> Option<&'static l2_siege_core::catalog_data::ZoneAreaDef> {
    if GLUDIO_DEF.id == castle_id {
        return Some(&GLUDIO_DEF.castle_grounds);
    }
    CASTLE_DEFS
        .iter()
        .find(|c| c.id == castle_id)
        .map(|c| &c.castle_grounds)
}

fn castle_hq_zones(
    castle_id: u32,
) -> Option<(
    &'static l2_siege_core::catalog_data::ZoneAreaDef,
    &'static l2_siege_core::catalog_data::ZoneAreaDef,
)> {
    if GLUDIO_DEF.id == castle_id {
        return Some((&GLUDIO_DEF.headquarters_field, &GLUDIO_DEF.no_headquarters));
    }
    None
}

fn is_castle_siege_active(state: &WorldState, castle_id: u32) -> bool {
    state
        .sim
        .sieges
        .iter()
        .any(|c| c.id == castle_id && c.active)
}

fn build_structure_template(
    world_data: &LoadedWorldData,
    npc_id: u32,
    fallback_name: &str,
    attackable: bool,
    override_hp: Option<f64>,
) -> Arc<NpcTemplate> {
    if let Some(base) = world_data.npc_templates.get(&npc_id) {
        let mut cloned = (**base).clone();
        if attackable {
            cloned.kind = "Monster".to_string();
        }
        if let Some(hp) = override_hp {
            if cloned.max_hp < hp {
                cloned.max_hp = hp;
            }
        }
        return Arc::new(cloned);
    }
    Arc::new(NpcTemplate {
        self_id: npc_id,
        display_id: None,
        kind: if attackable { "Monster" } else { "Holything" }.to_string(),
        name: fallback_name.to_string(),
        title: String::new(),
        level: 60,
        hostile: false,
        raid_boss: false,
        base_str: 40,
        base_dex: 30,
        base_con: 43,
        base_int: 21,
        base_wit: 20,
        base_men: 10,
        p_atk: 100.0,
        p_atk_rnd: 10.0,
        p_def: 500.0,
        m_atk: 100.0,
        m_def: 400.0,
        accur: 4.0,
        evasion: 0.0,
        crit: 4.0,
        atk_spd: 253,
        cast_spd: 333,
        atk_radius: 40,
        walk_spd: 0,
        run_spd: 0,
        max_hp: override_hp.unwrap_or(CONTROL_TOWER_MAX_HP),
        max_mp: 1000.0,
        rev_hp: 0.0,
        rev_mp: 0.0,
        corpse_time_ms: 7_000,
        radius: 15.0,
        size: 35.0,
        weapon: 0,
        shield: 0,
        armor: 0,
        reuse_time: 0,
        exp: 0.0,
        sp: 0,
        strong_type_max_hp_mul: 1.0,
        strong_type_skill_ids: Vec::new(),
        race: "etc".to_string(),
        undead: false,
        passive_damage_modifiers: Default::default(),
    })
}

fn spawn_siege_entity(
    state: &mut WorldState,
    template: Arc<NpcTemplate>,
    x: f64,
    y: f64,
    z: f64,
    head: i32,
    extra_flags: u32,
) -> u32 {
    let oid = state.npc_world.allocate_id();
    let max_hp = template.max_hp.max(1.0) as f32;
    let max_mp = template.max_mp.max(0.0) as f32;
    let _ = state.hot_world.upsert_entity(EntitySpec {
        entity_id: oid,
        flags: FLAG_NPC | FLAG_ALIVE | extra_flags,
        hp: max_hp,
        max_hp,
        mp: max_mp,
        max_mp,
        cp: 0.0,
        max_cp: 0.0,
        hp_regen: 0.0,
        mp_regen: 0.0,
        cp_regen: 0.0,
        x: x as f32,
        y: y as f32,
        z: z as f32,
        move_speed: 0.0,
        aggro_radius: 0.0,
        aggro_eligible_at_ms: 0,
        lod_tier: 0,
    });
    state.aoi_grid.upsert(oid, x, y);
    state.npc_world.npcs.insert(
        oid,
        NpcInstance {
            id: oid,
            template,
            blueprint: None,
            head,
            dead: false,
            state_run: false,
            state_attack: false,
            show_summon_animation: false,
            combat: None,
            spoil: None,
            sown: None,
            home_x: f64_to_i32(x),
            home_y: f64_to_i32(y),
            home_z: f64_to_i32(z),
        },
    );
    oid
}

/// Ensures doors, control towers, and holy artifacts are materialized for `castle_id`.
pub(super) fn ensure_castle_structures(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    castle_id: u32,
) {
    if state
        .npc_world
        .siege_runtime
        .initialized_castles
        .get(&castle_id)
        .copied()
        .unwrap_or(false)
    {
        return;
    }
    state
        .npc_world
        .siege_runtime
        .initialized_castles
        .insert(castle_id, true);

    for def in castle_doors_def(castle_id) {
        if state
            .npc_world
            .siege_runtime
            .door_by_catalog_id
            .contains_key(&def.id)
        {
            continue;
        }
        let oid = state.npc_world.siege_runtime.allocate_door_object_id();
        state.aoi_grid.upsert(oid, def.position.loc_x, def.position.loc_y);
        state
            .npc_world
            .siege_runtime
            .door_by_catalog_id
            .insert(def.id, oid);
        state.npc_world.siege_runtime.doors.insert(
            oid,
            CastleDoorState {
                object_id: oid,
                castle_id,
                door_id: def.id,
                group: def.group,
                x: def.position.loc_x,
                y: def.position.loc_y,
                z: def.position.loc_z,
                hp: def.hp,
                max_hp: def.hp,
                open: def.default_open,
                default_open: def.default_open,
                invulnerable: def.invulnerable,
                p_def: def.p_def,
            },
        );
    }

    for def in castle_towers_def(castle_id) {
        let is_life_tower = def.npc_id == LIFE_CONTROL_TOWER_NPC_ID;
        let label = if is_life_tower {
            "Life Control Tower"
        } else {
            "Flame Control Tower"
        };
        let tmpl = build_structure_template(
            world_data,
            def.npc_id,
            label,
            true,
            Some(CONTROL_TOWER_MAX_HP),
        );
        let oid = spawn_siege_entity(
            state,
            tmpl,
            def.position.loc_x,
            def.position.loc_y,
            def.position.loc_z,
            def.position.head,
            0,
        );
        state.npc_world.siege_runtime.towers.insert(
            oid,
            CastleTowerState {
                object_id: oid,
                castle_id,
                is_life_tower,
                alive: true,
            },
        );
    }

    let art_defs = castle_artifacts_def(castle_id);
    let mut art_states = Vec::with_capacity(art_defs.len());
    for def in art_defs {
        let tmpl = build_structure_template(world_data, def.npc_id, "Holy Artifact", false, None);
        let oid = spawn_siege_entity(
            state,
            tmpl,
            def.position.loc_x,
            def.position.loc_y,
            def.position.loc_z,
            def.position.head,
            0,
        );
        state
            .npc_world
            .siege_runtime
            .artifact_by_object_id
            .insert(oid, castle_id);
        art_states.push(CastleArtifactState {
            object_id: oid,
            x: def.position.loc_x,
            y: def.position.loc_y,
            z: def.position.loc_z,
            required_doors: def.required_doors,
            seal_owner_clan_id: 0,
        });
    }
    state
        .npc_world
        .siege_runtime
        .artifacts
        .insert(castle_id, art_states);
}

/// Spawns up to `limit` siege guards for `castle_id` with `FLAG_SIEGE_GUARD`.
pub(super) fn spawn_castle_guards(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    castle_id: u32,
    limit: Option<usize>,
) -> usize {
    let defs = castle_guards_def(castle_id);
    let take = limit.unwrap_or(defs.len()).min(defs.len());
    let mut spawned = 0usize;
    for row in defs.iter().take(take) {
        let npc_id = row[1].max(0) as u32;
        let x = row[2] as f64;
        let y = row[3] as f64;
        let z = row[4] as f64;
        let head = row[5] as i32;
        let respawn_sec = row[6].max(1) as u64;
        let tmpl = build_structure_template(world_data, npc_id, "Siege Guard", true, None);
        let oid = spawn_siege_entity(state, tmpl, x, y, z, head, FLAG_SIEGE_GUARD);
        let idx = state.npc_world.siege_runtime.guards.len();
        state.npc_world.siege_runtime.guards.push(SiegeGuardEntry {
            castle_id,
            npc_id,
            x,
            y,
            z,
            head,
            respawn_sec,
            object_id: Some(oid),
            dead: false,
            respawn_at_ms: 0,
        });
        state
            .npc_world
            .siege_runtime
            .guard_by_object_id
            .insert(oid, idx);
        spawned += 1;
    }
    spawned
}

/// True when `object_id` belongs to a live castle door managed by `SiegeRuntimeState`.
#[inline]
pub(super) fn is_castle_door_id(state: &WorldState, object_id: u32) -> bool {
    state.npc_world.siege_runtime.doors.contains_key(&object_id)
}

/// Broadcasts `DoorStatusUpdate` (0x4d) to every viewer who knows `door.object_id`
/// plus optional `extra_player_id`.
fn broadcast_door_status(
    state: &mut WorldState,
    door: &CastleDoorState,
    extra_player_id: Option<u32>,
    outbound: &mut Vec<OutboundCmd>,
) {
    let attackable = is_castle_siege_active(state, door.castle_id)
        && !door.invulnerable
        && !door.is_destroyed();
    let max_hp = door.max_hp.clamp(0, i32::MAX as i64) as i32;
    let cur_hp = door.hp.clamp(0, i32::MAX as i64) as i32;
    let damage = if door.is_destroyed() {
        6
    } else if door.max_hp > 0 && door.hp < door.max_hp {
        (((door.max_hp - door.hp) * 6) / door.max_hp).clamp(1, 5) as i32
    } else {
        0
    };
    let pkt = encode_door_status_update(
        door.object_id as i32,
        door.open,
        damage,
        attackable,
        door.door_id as i32,
        max_hp,
        cur_hp,
    );
    let extra_conn = extra_player_id.and_then(|pid| state.char_to_conn.get(&i64::from(pid)).copied());
    for (&conn_id, session) in state.sessions.iter_mut() {
        if session.phase != ConnPhase::InWorld {
            continue;
        }
        if session.known_doors.contains(&door.object_id) || extra_conn == Some(conn_id) {
            if let Some(framed) = session.frame_outbound(&pkt) {
                outbound.push(OutboundCmd::Send(conn_id, framed));
            }
        }
    }
}

fn despawn_siege_entity(
    state: &mut WorldState,
    oid: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let del = encode_delete_ob(oid as i32);
    for (&conn_id, session) in state.sessions.iter_mut() {
        if session.known_npcs.remove(&oid) {
            if session.target_id == Some(oid as i32) {
                session.target_id = None;
            }
            if let Some(framed) = session.frame_outbound(&del) {
                outbound.push(OutboundCmd::Send(conn_id, framed));
            }
        }
    }
    state.npc_world.remove_npc_runtime_state(oid);
    let _ = state.hot_world.remove_entity(oid);
    state.aoi_grid.remove(oid);
}

fn despawn_castle_hqs(
    state: &mut WorldState,
    castle_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let hq_oids: Vec<u32> = state
        .npc_world
        .siege_runtime
        .hq_by_object_id
        .iter()
        .filter(|(_, (cid, _))| *cid == castle_id)
        .map(|(&oid, _)| oid)
        .collect();
    for oid in hq_oids {
        state.npc_world.siege_runtime.hq_by_object_id.remove(&oid);
        despawn_siege_entity(state, oid, outbound);
    }
    state
        .npc_world
        .siege_runtime
        .hqs
        .retain(|&(cid, _), _| cid != castle_id);
}

fn broadcast_all_castle_doors(
    state: &mut WorldState,
    castle_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let doors: Vec<CastleDoorState> = state
        .npc_world
        .siege_runtime
        .doors
        .values()
        .filter(|d| d.castle_id == castle_id)
        .cloned()
        .collect();
    for door in &doors {
        broadcast_door_status(state, door, None, outbound);
    }
}

fn cleanup_castle_on_siege_end(
    state: &mut WorldState,
    castle_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    // Cancel pending mass teleports scheduled during this siege.
    if state
        .npc_world
        .siege_runtime
        .pending_mass_teleports
        .get(&castle_id)
        .is_some_and(|p| p.scheduled_during_siege)
    {
        state
            .npc_world
            .siege_runtime
            .pending_mass_teleports
            .remove(&castle_id);
    }

    // Despawn all Siege HQs for this castle.
    despawn_castle_hqs(state, castle_id, outbound);

    // Despawn all spawned siege guards for this castle and rebuild index map cleanly.
    let guard_oids: Vec<u32> = state
        .npc_world
        .siege_runtime
        .guards
        .iter()
        .filter(|g| g.castle_id == castle_id)
        .filter_map(|g| g.object_id)
        .collect();
    for oid in guard_oids {
        despawn_siege_entity(state, oid, outbound);
    }
    state
        .npc_world
        .siege_runtime
        .guards
        .retain(|g| g.castle_id != castle_id);
    state.npc_world.siege_runtime.guard_by_object_id.clear();
    for (idx, g) in state.npc_world.siege_runtime.guards.iter().enumerate() {
        if let Some(oid) = g.object_id {
            state
                .npc_world
                .siege_runtime
                .guard_by_object_id
                .insert(oid, idx);
        }
    }

    // Despawn old towers & artifacts so the next siege spawns fresh alive instances.
    let tower_oids: Vec<u32> = state
        .npc_world
        .siege_runtime
        .towers
        .iter()
        .filter(|(_, t)| t.castle_id == castle_id)
        .map(|(&oid, _)| oid)
        .collect();
    for oid in tower_oids {
        state.npc_world.siege_runtime.towers.remove(&oid);
        despawn_siege_entity(state, oid, outbound);
    }
    if let Some(arts) = state.npc_world.siege_runtime.artifacts.remove(&castle_id) {
        for art in arts {
            state
                .npc_world
                .siege_runtime
                .artifact_by_object_id
                .remove(&art.object_id);
            despawn_siege_entity(state, art.object_id, outbound);
        }
    }
    state
        .npc_world
        .siege_runtime
        .initialized_castles
        .remove(&castle_id);
    reset_castle_doors(state, castle_id, outbound);
}

fn is_castle_attacker(
    state: &WorldState,
    castle_id: u32,
    clan_id: i64,
    pos: Option<(f64, f64, f64)>,
) -> bool {
    if clan_id <= 0 {
        return false;
    }
    if let Some((x, y, z)) = pos {
        if matches!(
            active_siege_participant(state, clan_id, x, y, z),
            Some((cid, SiegeFaction::Attacker)) if cid == castle_id
        ) {
            return true;
        }
    }
    state
        .sim
        .sieges
        .iter()
        .find(|c| c.id == castle_id && c.active)
        .is_some_and(|c| {
            c.owner_clan_id != Some(clan_id)
                && matches!(siege_side(c, clan_id), Some(SiegeFaction::Attacker))
        })
}

fn is_castle_defender_or_owner(
    state: &WorldState,
    castle_id: u32,
    clan_id: i64,
    pos: Option<(f64, f64, f64)>,
) -> bool {
    if clan_id <= 0 {
        return false;
    }
    if is_castle_owner(state, castle_id, clan_id) {
        return true;
    }
    if !is_castle_siege_active(state, castle_id) {
        return false;
    }
    if let Some((x, y, z)) = pos {
        if matches!(
            active_siege_participant(state, clan_id, x, y, z),
            Some((cid, SiegeFaction::Defender)) if cid == castle_id
        ) {
            return true;
        }
    }
    state
        .sim
        .sieges
        .iter()
        .find(|c| c.id == castle_id && c.active)
        .is_some_and(|c| matches!(siege_side(c, clan_id), Some(SiegeFaction::Defender)))
}

fn func_is_active(row: &CastleFunctionRow, now_epoch_ms: i64) -> bool {
    row.end_time == 0 || row.end_time > now_epoch_ms
}

fn send_inventory_refresh(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let items_pkt = store
        .lock()
        .ok()
        .and_then(|st| st.character_by_id(char_id))
        .map(|ch| build_items_list_sorted_packet(false, &ch.items));
    if let Some(pkt) = items_pkt {
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }
}

fn actor_clan_privileges(
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    conn_id: u64,
) -> (bool, i32) {
    let Some((char_id, clan_id, session_privs)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| (a.char_id, a.clan_id, a.clan_privileges)))
    else {
        return (false, 0);
    };
    if clan_id <= 0 {
        return (false, 0);
    }
    if let Some((is_leader, _)) =
        super::bots::clan_leader_and_level(&state.sim.living, clan_id, char_id)
    {
        return (is_leader, session_privs);
    }
    let is_leader = store
        .lock()
        .ok()
        .and_then(|st| st.clan_by_id(clan_id))
        .is_some_and(|c| c.leader_id == char_id);
    (is_leader, session_privs)
}

/// Syncs castle doors into/out of a player's AOI using `encode_door_info` (0x4c),
/// and emits `DoorStatusUpdate` (0x4d) when the door is damaged or under active siege.
pub(super) fn sync_door_aoi(
    state: &mut WorldState,
    conn_id: u64,
    px: f64,
    py: f64,
    pz: f64,
    aoi_radius: f64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if state.npc_world.siege_runtime.doors.is_empty() {
        return;
    }
    let radius_sq = aoi_radius * aoi_radius;
    let mut arrived = Vec::new();
    let mut departed = Vec::new();
    let Some(session) = state.sessions.get(&conn_id) else {
        return;
    };
    for door in state.npc_world.siege_runtime.doors.values() {
        let dx = door.x - px;
        let dy = door.y - py;
        let dz = (door.z - pz).abs();
        let in_range = dx * dx + dy * dy <= radius_sq && dz <= 1200.0;
        let known = session.known_doors.contains(&door.object_id);
        if in_range && !known {
            arrived.push(door.clone());
        } else if !in_range && known {
            departed.push(door.object_id);
        }
    }
    for door in arrived {
        let max_hp = door.max_hp.clamp(0, i32::MAX as i64) as i32;
        let cur_hp = door.hp.clamp(0, i32::MAX as i64) as i32;
        let pkt = encode_door_info(
            door.object_id as i32,
            door.door_id as i32,
            true,
            door.open,
            max_hp,
            cur_hp,
        );
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.known_doors.insert(door.object_id);
        }
        let siege_active = is_castle_siege_active(state, door.castle_id);
        if siege_active || door.hp < door.max_hp {
            let attackable = siege_active && !door.invulnerable && !door.is_destroyed();
            let damage = if door.is_destroyed() {
                6
            } else if door.max_hp > 0 && door.hp < door.max_hp {
                (((door.max_hp - door.hp) * 6) / door.max_hp).clamp(1, 5) as i32
            } else {
                0
            };
            let status = encode_door_status_update(
                door.object_id as i32,
                door.open,
                damage,
                attackable,
                door.door_id as i32,
                max_hp,
                cur_hp,
            );
            queue_send(&mut state.sessions, conn_id, &status, outbound);
        }
    }
    for oid in departed {
        let del = encode_delete_ob(oid as i32);
        queue_send(&mut state.sessions, conn_id, &del, outbound);
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.known_doors.remove(&oid);
        }
    }
}

/// Returns `(attackable, dead, radius, x, y, z)` for a castle door attack target.
/// Requires active siege and (when `attacker_clan_id` is supplied) attacking-clan membership.
pub(super) fn door_attack_target_for_actor(
    state: &WorldState,
    object_id: u32,
    attacker_clan_id: i64,
    attacker_pos: Option<(f64, f64, f64)>,
) -> Option<(bool, bool, f64, f64, f64, f64)> {
    let door = state.npc_world.siege_runtime.doors.get(&object_id)?;
    let attackable = is_castle_siege_active(state, door.castle_id)
        && !door.invulnerable
        && !door.is_destroyed()
        && is_castle_attacker(state, door.castle_id, attacker_clan_id, attacker_pos);
    Some((attackable, door.is_destroyed(), 32.0, door.x, door.y, door.z))
}

/// Returns `(attackable, dead, radius, x, y, z)` for a castle door position/state lookup.
pub(super) fn door_attack_target(
    state: &WorldState,
    object_id: u32,
) -> Option<(bool, bool, f64, f64, f64, f64)> {
    let door = state.npc_world.siege_runtime.doors.get(&object_id)?;
    let attackable = is_castle_siege_active(state, door.castle_id)
        && !door.invulnerable
        && !door.is_destroyed();
    Some((attackable, door.is_destroyed(), 32.0, door.x, door.y, door.z))
}

/// Applies attack damage to a castle door during an active siege.
/// Rejects hits during peace or from non-attacking clans (owners/defenders/unregistered).
pub(super) fn apply_damage_to_door(
    state: &mut WorldState,
    attacker_id: u32,
    door_object_id: u32,
    damage: i32,
    outbound: &mut Vec<OutboundCmd>,
) -> i32 {
    if damage <= 0 {
        return 0;
    }
    let Some(castle_id) = state
        .npc_world
        .siege_runtime
        .doors
        .get(&door_object_id)
        .map(|d| d.castle_id)
    else {
        return 0;
    };
    if !is_castle_siege_active(state, castle_id) {
        return 0;
    }
    let attacker_clan = state
        .char_to_conn
        .get(&i64::from(attacker_id))
        .and_then(|cid| state.sessions.get(cid))
        .and_then(|s| s.actor.as_ref().map(|a| a.clan_id))
        .unwrap_or(0);
    let attacker_pos = state
        .hot_world
        .get_entity(attacker_id)
        .map(|s| (f64::from(s.x), f64::from(s.y), f64::from(s.z)));
    if !is_castle_attacker(state, castle_id, attacker_clan, attacker_pos) {
        return 0;
    }
    let updated = {
        let strife = state.sim.seven_signs.strife();
        let scaled_damage =
            l2_siege_core::seven_signs::strife_door_damage(strife, i64::from(damage));
        let Some(door) = state
            .npc_world
            .siege_runtime
            .doors
            .get_mut(&door_object_id)
        else {
            return 0;
        };
        if door.invulnerable || door.is_destroyed() {
            return 0;
        }
        let applied = scaled_damage.min(door.hp);
        door.hp = (door.hp - applied).max(0);
        if door.hp == 0 {
            door.open = true;
        }
        (i32::try_from(applied).unwrap_or(i32::MAX), door.clone())
    };
    broadcast_door_status(state, &updated.1, Some(attacker_id), outbound);
    updated.0
}

/// Toggles castle doors by catalog `door_id` (castle owner during peace).
pub(super) fn toggle_castle_doors(
    state: &mut WorldState,
    castle_id: u32,
    door_ids: &[u32],
    open: bool,
    actor_id: Option<u32>,
    outbound: &mut Vec<OutboundCmd>,
) -> Result<usize, &'static str> {
    if is_castle_siege_active(state, castle_id) {
        return Err("Castle doors cannot be manually toggled during an active siege.");
    }
    let mut changed = Vec::new();
    for &did in door_ids {
        let Some(&oid) = state.npc_world.siege_runtime.door_by_catalog_id.get(&did) else {
            continue;
        };
        if let Some(door) = state.npc_world.siege_runtime.doors.get_mut(&oid) {
            if door.castle_id == castle_id && !door.is_destroyed() {
                door.open = open;
                changed.push(door.clone());
            }
        }
    }
    let count = changed.len();
    for door in &changed {
        broadcast_door_status(state, door, actor_id, outbound);
    }
    Ok(count)
}

/// Resets every door of `castle_id` to full HP and default open state.
pub(super) fn reset_castle_doors(
    state: &mut WorldState,
    castle_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let mut changed = Vec::new();
    for door in state.npc_world.siege_runtime.doors.values_mut() {
        if door.castle_id == castle_id {
            door.hp = door.max_hp;
            door.open = door.default_open;
            changed.push(door.clone());
        }
    }
    for door in &changed {
        broadcast_door_status(state, door, None, outbound);
    }
}

/// Updates tower, HQ, or siege guard state when a siege NPC dies.
pub(super) fn on_siege_npc_killed(state: &mut WorldState, npc_object_id: u32, now_ms: u64) {
    if let Some(tower) = state.npc_world.siege_runtime.towers.get_mut(&npc_object_id) {
        tower.alive = false;
    }
    if let Some((castle_id, clan_id)) = state
        .npc_world
        .siege_runtime
        .hq_by_object_id
        .remove(&npc_object_id)
    {
        if let Some(hq) = state
            .npc_world
            .siege_runtime
            .hqs
            .get_mut(&(castle_id, clan_id))
        {
            hq.alive = false;
        }
    }
    if let Some(&guard_idx) = state
        .npc_world
        .siege_runtime
        .guard_by_object_id
        .get(&npc_object_id)
    {
        if let Some(guard) = state.npc_world.siege_runtime.guards.get_mut(guard_idx) {
            guard.dead = true;
            guard.object_id = None;
            guard.respawn_at_ms = now_ms.saturating_add(guard.respawn_sec.saturating_mul(1_000));
        }
        state
            .npc_world
            .siege_runtime
            .guard_by_object_id
            .remove(&npc_object_id);
    }
}

/// Returns `true` when `castle_id` has at least one Life Control Tower and all are dead.
pub(super) fn all_life_towers_dead(state: &WorldState, castle_id: u32) -> bool {
    let mut found = false;
    for tower in state.npc_world.siege_runtime.towers.values() {
        if tower.castle_id == castle_id && tower.is_life_tower {
            found = true;
            if tower.alive {
                return false;
            }
        }
    }
    found
}

/// Canonical mass teleporter delay in ms for `castle_id`.
/// Calls `l2_economy_verified::siege_mass_teleporter_delay_ms(all_life_towers_dead)`.
pub(super) fn mass_teleporter_delay_ms(state: &WorldState, castle_id: u32) -> u64 {
    if !is_castle_siege_active(state, castle_id) {
        return 0;
    }
    let all_dead = all_life_towers_dead(state, castle_id);
    siege_mass_teleporter_delay_ms(all_dead)
}

/// Returns `true` when `clan_id` has a live Siege HQ flag at `castle_id`.
pub(super) fn has_alive_hq_for_clan(state: &WorldState, castle_id: u32, clan_id: i64) -> bool {
    if clan_id <= 0 {
        return false;
    }
    state
        .npc_world
        .siege_runtime
        .hqs
        .get(&(castle_id, clan_id))
        .is_some_and(|hq| hq.alive)
}

/// Returns the alive Siege HQ restart coordinates `(x, y, z)` when `clan_id`
/// is an attacker in an active siege with a standing HQ flag.
pub(super) fn can_restart_at_hq(
    state: &WorldState,
    clan_id: i64,
    x: f64,
    y: f64,
    z: f64,
) -> Option<(i32, i32, i32)> {
    let (castle_id, SiegeFaction::Attacker) = active_siege_participant(state, clan_id, x, y, z)?
    else {
        return None;
    };
    let hq = state.npc_world.siege_runtime.hqs.get(&(castle_id, clan_id))?;
    if !hq.alive {
        return None;
    }
    Some((f64_to_i32(hq.x), f64_to_i32(hq.y), f64_to_i32(hq.z)))
}

fn actor_clan_leader_level(
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    conn_id: u64,
) -> Option<(u32, i64, bool, i32)> {
    let actor = state.sessions.get(&conn_id)?.actor.as_ref()?;
    let char_id = actor.char_id;
    let clan_id = actor.clan_id;
    if clan_id <= 0 {
        return Some((char_id as u32, 0, false, 0));
    }
    if let Some((is_leader, level)) =
        super::bots::clan_leader_and_level(&state.sim.living, clan_id, char_id)
    {
        return Some((char_id as u32, clan_id, is_leader, level));
    }
    let res = store.lock().ok().and_then(|st| {
        st.clan_by_id(clan_id)
            .map(|c| (char_id as u32, clan_id, c.leader_id == char_id, c.level))
    });
    res.or(Some((char_id as u32, clan_id, false, 0)))
}

/// Validates and places a Siege HQ flag (skill `247`, NPC `12024`).
/// Calls `l2_siege_core::rules::check_hq_placement`.
pub(super) fn place_siege_hq(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    castle_id: u32,
    on_dry_ground: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> Result<u32, &'static str> {
    let Some((player_id, clan_id, is_leader, clan_level)) =
        actor_clan_leader_level(store, state, conn_id)
    else {
        return Err("Character unavailable.");
    };
    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return Err("Character not in world.");
    };
    if (psnap.flags & FLAG_ALIVE) == 0 {
        return Err("You cannot erect a headquarters while dead.");
    }
    let (px, py, pz) = (f64::from(psnap.x), f64::from(psnap.y), f64::from(psnap.z));
    let active = is_castle_siege_active(state, castle_id);
    let attacker = matches!(
        active_siege_participant(state, clan_id, px, py, pz),
        Some((cid, SiegeFaction::Attacker)) if cid == castle_id
    );
    let (in_hq_field, in_no_hq_area) = match castle_hq_zones(castle_id) {
        Some((hq_field, no_hq)) => (
            zone_contains(hq_field, px, py, pz),
            zone_contains(no_hq, px, py, pz),
        ),
        None => (
            battlefield_for_castle(castle_id).is_some_and(|z| zone_contains(z, px, py, pz)),
            false,
        ),
    };
    let in_castle_grounds =
        castle_grounds_zone(castle_id).is_some_and(|z| zone_contains(z, px, py, pz));
    let existing_hq = has_alive_hq_for_clan(state, castle_id, clan_id);

    if !check_hq_placement(
        active,
        attacker,
        is_leader,
        clan_level,
        in_hq_field,
        in_no_hq_area,
        in_castle_grounds,
        on_dry_ground,
        existing_hq,
    ) {
        return Err("Siege Headquarters cannot be placed here.");
    }

    let override_hp = if world_data.npc_templates.contains_key(&SIEGE_HQ_NPC_ID) {
        None
    } else {
        Some(SIEGE_HQ_MAX_HP)
    };
    let tmpl = build_structure_template(
        world_data,
        SIEGE_HQ_NPC_ID,
        "Headquarter",
        true,
        override_hp,
    );
    let oid = spawn_siege_entity(state, tmpl, px, py, pz, 0, 0);
    state.npc_world.siege_runtime.hq_by_object_id.insert(oid, (castle_id, clan_id));
    state.npc_world.siege_runtime.hqs.insert(
        (castle_id, clan_id),
        SiegeHqState {
            x: px,
            y: py,
            z: pz,
            alive: true,
        },
    );
    let aoi_radius = state.npc_world.aoi_radius;
    let show_lvl = state.npc_world.show_monster_level;
    super::aoi::notify_npc_spawned_to_nearby(state, oid, px, py, aoi_radius, show_lvl, outbound);
    Ok(oid)
}

/// Validates and executes Seal of Ruler (`246`) on a Holy Artifact.
/// Calls `l2_siege_core::rules::check_seal_of_ruler` and `evaluate_artifact_capture`.
pub(super) fn cast_seal_of_ruler(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    artifact_object_id: u32,
    line_of_sight: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> Result<bool, &'static str> {
    let Some((player_id, clan_id, is_leader, clan_level)) =
        actor_clan_leader_level(store, state, conn_id)
    else {
        return Err("Character unavailable.");
    };
    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return Err("Character not in world.");
    };
    if (psnap.flags & FLAG_ALIVE) == 0 {
        return Err("You cannot engrave the seal while dead.");
    }
    let Some(&castle_id) = state
        .npc_world
        .siege_runtime
        .artifact_by_object_id
        .get(&artifact_object_id)
    else {
        return Err("Target is not a Holy Artifact.");
    };
    if !is_castle_siege_active(state, castle_id) {
        return Err("Castle siege is not active.");
    }
    let (px, py, pz) = (f64::from(psnap.x), f64::from(psnap.y), f64::from(psnap.z));
    let attacker = matches!(
        active_siege_participant(state, clan_id, px, py, pz),
        Some((cid, SiegeFaction::Attacker)) if cid == castle_id
    );
    let (ax, ay, az, required_doors, already_own_seal) = state
        .npc_world
        .siege_runtime
        .artifacts
        .get(&castle_id)
        .and_then(|list| list.iter().find(|a| a.object_id == artifact_object_id))
        .map(|a| {
            (
                a.x,
                a.y,
                a.z,
                a.required_doors,
                clan_id > 0 && a.seal_owner_clan_id == clan_id,
            )
        })
        .ok_or("Holy Artifact unavailable.")?;
    let dx = px - ax;
    let dy = py - ay;
    let dz = pz - az;
    let distance = (dx * dx + dy * dy + dz * dz).sqrt().round() as i64;
    let outer_door_open = {
        let mut has_outer = false;
        let mut any_open = false;
        for door in state.npc_world.siege_runtime.doors.values() {
            if door.castle_id == castle_id && door.group == "outer" {
                has_outer = true;
                if door.open || door.is_destroyed() {
                    any_open = true;
                }
            }
        }
        !has_outer || any_open
    };
    let required_inner_open = required_doors.is_empty()
        || required_doors.iter().all(|did| {
            state
                .npc_world
                .siege_runtime
                .door_by_catalog_id
                .get(did)
                .and_then(|oid| state.npc_world.siege_runtime.doors.get(oid))
                .is_none_or(|d| d.open || d.is_destroyed())
        });

    if !check_seal_of_ruler(
        attacker,
        is_leader,
        clan_level,
        distance,
        line_of_sight,
        outer_door_open,
        required_inner_open,
        already_own_seal,
    ) {
        return Err("Seal of Ruler preconditions not met.");
    }

    let (prev_seal, seals): (i64, Vec<i64>) = {
        let Some(list) = state.npc_world.siege_runtime.artifacts.get_mut(&castle_id) else {
            return Err("Holy Artifact unavailable.");
        };
        let mut prev = 0i64;
        if let Some(art) = list.iter_mut().find(|a| a.object_id == artifact_object_id) {
            prev = art.seal_owner_clan_id;
            art.seal_owner_clan_id = clan_id;
        }
        (prev, list.iter().map(|a| a.seal_owner_clan_id).collect())
    };

    let previous_owner = state
        .sim
        .sieges
        .iter()
        .find(|c| c.id == castle_id)
        .and_then(|c| c.owner_clan_id)
        .unwrap_or(0);
    let former_owners = state
        .npc_world
        .siege_runtime
        .former_owners
        .get(&castle_id)
        .cloned()
        .unwrap_or_default();
    let outcome = evaluate_artifact_capture(&seals, clan_id, previous_owner, &former_owners);
    if outcome.ownership_transferred {
        let updated_former = outcome.former_owners_include_previous;
        let persist_res = store
            .lock()
            .map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::Other, "store lock poisoned")
            })
            .and_then(|mut st| {
                st.save_castle_ownership_atomic(
                    i64::from(castle_id),
                    outcome.new_owner,
                    &updated_former,
                    true,
                )
            });
        if let Err(err) = persist_res {
            if let Some(list) = state.npc_world.siege_runtime.artifacts.get_mut(&castle_id) {
                if let Some(art) = list.iter_mut().find(|a| a.object_id == artifact_object_id) {
                    art.seal_owner_clan_id = prev_seal;
                }
            }
            eprintln!("l2-server: failed to persist castle {castle_id} ownership transfer: {err}");
            return Err("Failed to persist castle ownership transfer.");
        }
        state
            .npc_world
            .siege_runtime
            .former_owners
            .insert(castle_id, updated_former);
        if let Some(castle) = state
            .sim
            .sieges
            .iter_mut()
            .find(|c| c.id == castle_id)
        {
            castle.owner_clan_id = Some(outcome.new_owner);
            castle.attacker_clan_id = None;
            castle.score = 0.0;
            castle.registrations.retain(|(id, _)| *id != outcome.new_owner);
            if let Ok(mut st) = store.lock() {
                if let Err(err) = st.save_castle_siege_registrations(
                    i64::from(castle_id),
                    &castle.registrations,
                ) {
                    eprintln!("l2-server: failed to persist siege registrations after capture for castle {castle_id}: {err}");
                }
            }
        }
        if let Some(list) = state.npc_world.siege_runtime.artifacts.get_mut(&castle_id) {
            for art in list.iter_mut() {
                art.seal_owner_clan_id = 0;
            }
        }
        state
            .npc_world
            .siege_runtime
            .pending_mass_teleports
            .remove(&castle_id);
        despawn_castle_hqs(state, castle_id, outbound);
        reset_castle_doors(state, castle_id, outbound);
    }
    Ok(outcome.ownership_transferred)
}

/// Validates a siege skill cast (`246` Seal of Ruler or `247` Build Headquarters)
/// before cast start in `skills.rs`.
pub(super) fn is_siege_skill(skill_id: u32) -> bool {
    skill_id == SEAL as u32 || skill_id == HEADQUARTERS as u32
}

pub(super) fn validate_siege_skill_target(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    skill_id: u32,
    target_id: u32,
) -> Result<(f64, f64, f64, f64), &'static str> {
    let Some((player_id, clan_id, is_leader, clan_level)) =
        actor_clan_leader_level(store, state, conn_id)
    else {
        return Err("Character unavailable.");
    };
    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return Err("Character not in world.");
    };
    let (px, py, pz) = (f64::from(psnap.x), f64::from(psnap.y), f64::from(psnap.z));
    let Some((castle_id, faction)) = active_siege_participant(state, clan_id, px, py, pz) else {
        return Err("You are not participating in an active siege.");
    };
    let (usable, _, _) = l2_siege_core::rules::classify_siege_skill(
        skill_id as i32,
        true,
        faction == SiegeFaction::Attacker,
        is_leader,
        clan_level,
    );
    if !usable {
        return Err("You cannot use this siege skill.");
    }
    if skill_id == HEADQUARTERS as u32 {
        let on_dry_ground = !l2_world_data::zones::point_in_water_zones(
            &world_data.water_zones,
            px.round() as i32,
            py.round() as i32,
            pz.round() as i32,
        );
        let (in_hq_field, in_no_hq_area) = match castle_hq_zones(castle_id) {
            Some((hq_field, no_hq)) => (
                zone_contains(hq_field, px, py, pz),
                zone_contains(no_hq, px, py, pz),
            ),
            None => (
                battlefield_for_castle(castle_id).is_some_and(|z| zone_contains(z, px, py, pz)),
                false,
            ),
        };
        let in_castle_grounds =
            castle_grounds_zone(castle_id).is_some_and(|z| zone_contains(z, px, py, pz));
        let existing_hq = has_alive_hq_for_clan(state, castle_id, clan_id);
        if !check_hq_placement(
            true,
            true,
            is_leader,
            clan_level,
            in_hq_field,
            in_no_hq_area,
            in_castle_grounds,
            on_dry_ground,
            existing_hq,
        ) {
            return Err("Siege Headquarters cannot be placed here.");
        }
        return Ok((px, py, pz, 0.0));
    }
    if !state
        .sessions
        .get(&conn_id)
        .is_some_and(|s| s.known_npcs.contains(&target_id))
    {
        return Err("Holy Artifact is not visible.");
    }
    let Some(&art_castle) = state
        .npc_world
        .siege_runtime
        .artifact_by_object_id
        .get(&target_id)
    else {
        return Err("Target must be a Holy Artifact.");
    };
    if art_castle != castle_id {
        return Err("Target artifact does not belong to this siege.");
    }
    let Some(tsnap) = state.hot_world.get_entity(target_id) else {
        return Err("Holy Artifact unavailable.");
    };
    let (ax, ay, az) = (f64::from(tsnap.x), f64::from(tsnap.y), f64::from(tsnap.z));
    let (required_doors, already_own_seal) = state
        .npc_world
        .siege_runtime
        .artifacts
        .get(&castle_id)
        .and_then(|list| list.iter().find(|a| a.object_id == target_id))
        .map(|a| (a.required_doors, clan_id > 0 && a.seal_owner_clan_id == clan_id))
        .ok_or("Holy Artifact unavailable.")?;
    let distance = ((px - ax).powi(2) + (py - ay).powi(2) + (pz - az).powi(2))
        .sqrt()
        .round() as i64;
    let los = state.geodata.has_line_of_sight(
        (px.round() as i32, py.round() as i32, pz.round() as i32),
        (ax.round() as i32, ay.round() as i32, az.round() as i32),
    );
    let outer_door_open = {
        let mut has_outer = false;
        let mut any_open = false;
        for door in state.npc_world.siege_runtime.doors.values() {
            if door.castle_id == castle_id && door.group == "outer" {
                has_outer = true;
                if door.open || door.is_destroyed() {
                    any_open = true;
                }
            }
        }
        !has_outer || any_open
    };
    let required_inner_open = required_doors.is_empty()
        || required_doors.iter().all(|did| {
            state
                .npc_world
                .siege_runtime
                .door_by_catalog_id
                .get(did)
                .and_then(|oid| state.npc_world.siege_runtime.doors.get(oid))
                .is_none_or(|d| d.open || d.is_destroyed())
        });
    if !check_seal_of_ruler(
        true,
        is_leader,
        clan_level,
        distance,
        los,
        outer_door_open,
        required_inner_open,
        already_own_seal,
    ) {
        return Err("Seal of Ruler preconditions not met.");
    }
    Ok((ax, ay, az, 25.0))
}

/// Executes siege skill `246` or `247` at cast landing.
pub(super) fn apply_siege_skill_landing(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    skill_id: u32,
    target_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> Result<(), &'static str> {
    if skill_id == SEAL as u32 {
        let player_id = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref().map(|a| a.char_id as u32))
            .ok_or("Character unavailable.")?;
        let psnap = state
            .hot_world
            .get_entity(player_id)
            .ok_or("Character unavailable.")?;
        let tsnap = state
            .hot_world
            .get_entity(target_id)
            .ok_or("Holy Artifact unavailable.")?;
        let los = state.geodata.has_line_of_sight(
            (psnap.x.round() as i32, psnap.y.round() as i32, psnap.z.round() as i32),
            (tsnap.x.round() as i32, tsnap.y.round() as i32, tsnap.z.round() as i32),
        );
        cast_seal_of_ruler(store, state, conn_id, target_id, los, outbound).map(|_| ())
    } else if skill_id == HEADQUARTERS as u32 {
        let player_id = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref().map(|a| a.char_id as u32))
            .ok_or("Character unavailable.")?;
        let clan_id = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref().map(|a| a.clan_id))
            .unwrap_or(0);
        let psnap = state
            .hot_world
            .get_entity(player_id)
            .ok_or("Character unavailable.")?;
        let (castle_id, _) = active_siege_participant(
            state,
            clan_id,
            f64::from(psnap.x),
            f64::from(psnap.y),
            f64::from(psnap.z),
        )
        .ok_or("You are not participating in an active siege.")?;
        let on_dry_ground = !l2_world_data::zones::point_in_water_zones(
            &world_data.water_zones,
            psnap.x.round() as i32,
            psnap.y.round() as i32,
            psnap.z.round() as i32,
        );
        place_siege_hq(
            world_data,
            store,
            state,
            conn_id,
            castle_id,
            on_dry_ground,
            outbound,
        )
        .map(|_| ())
    } else {
        Err("Unsupported siege skill.")
    }
}

/// Throttled tick (1 Hz) driving siege lifecycle cleanup, guard respawn gating,
/// and defender mass teleports. Calls `l2_siege_core::rules::evaluate_siege_guard_respawn`.
pub(super) fn tick_siege_structures(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    if now_ms < state.npc_world.siege_runtime.next_tick_ms {
        return;
    }
    state.npc_world.siege_runtime.next_tick_ms =
        now_ms.saturating_add(SIEGE_STRUCTURE_TICK_INTERVAL_MS);

    // 0. Detect siege start (false -> true) and end (true -> false) transitions.
    let active_ids: HashSet<u32> = state
        .sim
        .sieges
        .iter()
        .filter(|c| c.active)
        .map(|c| c.id)
        .collect();
    let ended_ids: Vec<u32> = state
        .npc_world
        .siege_runtime
        .active_castles
        .difference(&active_ids)
        .copied()
        .collect();
    for cid in ended_ids {
        cleanup_castle_on_siege_end(state, cid, outbound);
    }
    let started_ids: Vec<u32> = active_ids
        .difference(&state.npc_world.siege_runtime.active_castles)
        .copied()
        .collect();
    for &cid in &active_ids {
        ensure_castle_structures(world_data, state, cid);
        if !state
            .npc_world
            .siege_runtime
            .guards
            .iter()
            .any(|g| g.castle_id == cid)
        {
            spawn_castle_guards(world_data, state, cid, None);
        }
    }
    for cid in started_ids {
        broadcast_all_castle_doors(state, cid, outbound);
    }
    state.npc_world.siege_runtime.active_castles = active_ids;

    // 1. Execute due defender/owner mass teleports via full `teleport_to_with_deps`.
    let due_castles: Vec<(u32, bool)> = state
        .npc_world
        .siege_runtime
        .pending_mass_teleports
        .iter()
        .filter(|(_, p)| now_ms >= p.execute_at_ms)
        .map(|(&cid, p)| (cid, p.scheduled_during_siege))
        .collect();
    for (castle_id, scheduled_during_siege) in due_castles {
        state
            .npc_world
            .siege_runtime
            .pending_mass_teleports
            .remove(&castle_id);
        let siege_active_now = is_castle_siege_active(state, castle_id);
        if scheduled_during_siege && !siege_active_now {
            continue;
        }
        let Some(svc) = world_data.castle_services.castle(castle_id) else {
            continue;
        };
        let (Some(bounds), Some(arrival)) = (svc.mass_bounds, svc.mass_arrival) else {
            continue;
        };
        let dest_x = (arrival[0] + arrival[2]) / 2;
        let dest_y = (arrival[1] + arrival[3]) / 2;
        let dest_z = arrival[4];
        let to_move: Vec<(u64, i32)> = state
            .sessions
            .iter()
            .filter_map(|(&conn_id, s)| {
                if s.phase != ConnPhase::InWorld {
                    return None;
                }
                let a = s.actor.as_ref()?;
                let snap = state.hot_world.get_entity(a.char_id as u32)?;
                let (px, py, pz) = (f64::from(snap.x), f64::from(snap.y), f64::from(snap.z));
                if (snap.flags & FLAG_ALIVE) == 0 || !bounds_contain(&bounds, px, py, pz) {
                    return None;
                }
                if !is_castle_defender_or_owner(state, castle_id, a.clan_id, Some((px, py, pz))) {
                    return None;
                }
                Some((conn_id, a.head))
            })
            .collect();
        let aoi_radius = state.npc_world.aoi_radius;
        let show_lvl = state.npc_world.show_monster_level;
        for (conn_id, head) in to_move {
            if !super::teleport::teleport_to_with_deps(
                world_data,
                store,
                state,
                conn_id,
                dest_x,
                dest_y,
                dest_z,
                head,
                false,
                aoi_radius,
                show_lvl,
                outbound,
            ) {
                eprintln!(
                    "l2-server: mass teleporter failed for castle {castle_id} conn {conn_id}"
                );
            }
        }
    }

    // 2. Evaluate siege guard respawns via pure core helper.
    if state.npc_world.siege_runtime.guards.is_empty() {
        return;
    }
    let mut respawn_indices = Vec::new();
    for (idx, guard) in state.npc_world.siege_runtime.guards.iter().enumerate() {
        if !guard.dead || now_ms < guard.respawn_at_ms {
            continue;
        }
        if !is_castle_siege_active(state, guard.castle_id) {
            continue;
        }
        let door_tuples: Vec<(&str, i64, bool)> = state
            .npc_world
            .siege_runtime
            .doors
            .values()
            .filter(|d| d.castle_id == guard.castle_id)
            .map(|d| (d.group, d.hp, d.open))
            .collect();
        let life_tower_alive = !all_life_towers_dead(state, guard.castle_id);
        let (_outer_breached, allowed, _blocked) =
            evaluate_siege_guard_respawn(&door_tuples, life_tower_alive, guard.dead);
        if allowed {
            respawn_indices.push(idx);
        }
    }
    let aoi_radius = state.npc_world.aoi_radius;
    let show_lvl = state.npc_world.show_monster_level;
    for idx in respawn_indices {
        let (castle_id, npc_id, x, y, z, head) = {
            let g = &state.npc_world.siege_runtime.guards[idx];
            (g.castle_id, g.npc_id, g.x, g.y, g.z, g.head)
        };
        let tmpl = build_structure_template(world_data, npc_id, "Siege Guard", true, None);
        let oid = spawn_siege_entity(state, tmpl, x, y, z, head, FLAG_SIEGE_GUARD);
        let g = &mut state.npc_world.siege_runtime.guards[idx];
        g.object_id = Some(oid);
        g.dead = false;
        g.respawn_at_ms = 0;
        let _ = castle_id;
        state
            .npc_world
            .siege_runtime
            .guard_by_object_id
            .insert(oid, idx);
        super::aoi::notify_npc_spawned_to_nearby(state, oid, x, y, aoi_radius, show_lvl, outbound);
    }
}

// ---------------------------------------------------------------------------
// Chamberlain & Mass Teleporter NPC services (`castle_functions` persistence)
// ---------------------------------------------------------------------------

/// `(cost_adena, rate)` for a castle function `(func_type, level)`.
pub(super) fn castle_function_spec(func_type: i32, level: i32) -> Option<(i64, i64)> {
    match (func_type, level) {
        (CASTLE_FUNC_TELEPORT, 1) => Some((1_000, 1)),
        (CASTLE_FUNC_TELEPORT, 2) => Some((100_000, 2)),
        (CASTLE_FUNC_SUPPORT, 1) => Some((7_000, 1)),
        (CASTLE_FUNC_SUPPORT, 2) => Some((12_000, 2)),
        (CASTLE_FUNC_SUPPORT, 3) => Some((31_000, 3)),
        (CASTLE_FUNC_SUPPORT, 4) => Some((42_000, 4)),
        (CASTLE_FUNC_HP_REGEN, 1) => Some((2_000, 80)),
        (CASTLE_FUNC_HP_REGEN, 2) => Some((4_500, 120)),
        (CASTLE_FUNC_HP_REGEN, 3) => Some((7_000, 180)),
        (CASTLE_FUNC_HP_REGEN, 4) => Some((10_000, 240)),
        (CASTLE_FUNC_HP_REGEN, 5) => Some((15_000, 300)),
        (CASTLE_FUNC_MP_REGEN, 1) => Some((2_000, 5)),
        (CASTLE_FUNC_MP_REGEN, 2) => Some((6_500, 15)),
        (CASTLE_FUNC_MP_REGEN, 3) => Some((12_000, 30)),
        (CASTLE_FUNC_MP_REGEN, 4) => Some((18_000, 40)),
        (CASTLE_FUNC_MP_REGEN, 5) => Some((24_000, 50)),
        (CASTLE_FUNC_EXP_RESTORE, 1) => Some((3_000, 15)),
        (CASTLE_FUNC_EXP_RESTORE, 2) => Some((7_000, 25)),
        (CASTLE_FUNC_EXP_RESTORE, 3) => Some((14_000, 35)),
        (CASTLE_FUNC_EXP_RESTORE, 4) => Some((22_000, 50)),
        (CASTLE_FUNC_EXP_RESTORE, 5) => Some((30_000, 65)),
        _ => None,
    }
}

/// Returns active HP/MP regen bonus rates and EXP restore percent from persisted `castle_functions`.
pub(super) fn castle_recovery_bonuses(
    store: &WorldStore,
    castle_id: u32,
    now_epoch_ms: i64,
) -> (i64, i64, i64) {
    let Ok(rows) = store.fetch_castle_functions(i64::from(castle_id)) else {
        return (0, 0, 0);
    };
    let mut hp = 0i64;
    let mut mp = 0i64;
    let mut exp = 0i64;
    for r in rows {
        if !func_is_active(&r, now_epoch_ms) {
            continue;
        }
        match r.func_type {
            CASTLE_FUNC_HP_REGEN => hp = r.rate,
            CASTLE_FUNC_MP_REGEN => mp = r.rate,
            CASTLE_FUNC_EXP_RESTORE => exp = r.rate,
            _ => {}
        }
    }
    (hp, mp, exp)
}

pub(super) fn chamberlain_castle_id(world_data: &LoadedWorldData, npc_self_id: u32) -> Option<u32> {
    world_data
        .castle_services
        .role_castle_id("chamberlain", npc_self_id)
}

pub(super) fn mass_teleporter_castle_id(
    world_data: &LoadedWorldData,
    npc_self_id: u32,
) -> Option<u32> {
    world_data.castle_services.role_castle_id("mass", npc_self_id)
}

/// Validates that the caller is in-world, alive, not busy, talking to an NPC matching
/// `npc_ok`, and within talk distance of that NPC.
fn check_actor_ready_for_castle_service(
    state: &WorldState,
    conn_id: u64,
    npc_ok: impl FnOnce(u32) -> bool,
) -> Result<(i64, i64, u32), &'static str> {
    let Some(session) = state.sessions.get(&conn_id) else {
        return Err("Session unavailable.");
    };
    if session.phase != ConnPhase::InWorld {
        return Err("Character is not in the world.");
    }
    let Some(actor) = session.actor.as_ref() else {
        return Err("Character unavailable.");
    };
    let alive = state
        .hot_world
        .get_entity(actor.char_id as u32)
        .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
    if !alive {
        return Err("You cannot use castle services while dead.");
    }
    let busy = session.combat.is_active()
        || actor.private_store_type != 0
        || session.active_trade.is_some()
        || session.active_merchant_trade.is_some()
        || session.active_enchant_item.is_some();
    if busy {
        return Err("You cannot use castle services while busy.");
    }
    let Some(talk) = session.active_npc_talk.as_ref() else {
        return Err("Speak with the appropriate castle NPC first.");
    };
    if !npc_ok(talk.self_id) {
        return Err("This NPC does not offer that castle service.");
    }
    if super::teleport::has_nearby_talk_npc(state, conn_id).is_none() {
        return Err("You are too far from the NPC.");
    }
    Ok((actor.char_id, actor.clan_id, talk.object_id))
}

fn castle_service_fail(
    state: &mut WorldState,
    conn_id: u64,
    npc_obj: u32,
    msg: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let html = format!("<html><body>{}</body></html>", escape_html(msg));
    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
    queue_send(
        &mut state.sessions,
        conn_id,
        &encode_action_failed(),
        outbound,
    );
}

fn render_chamberlain_html(
    world_data: &LoadedWorldData,
    state: &WorldState,
    store: &WorldStore,
    castle_id: u32,
    svc: Option<&CastleServiceDef>,
    msg: &str,
    now_epoch_ms: i64,
) -> String {
    let name = castle_name(castle_id);
    let delay_ms = mass_teleporter_delay_ms(state, castle_id);
    let (hp, mp, exp) = castle_recovery_bonuses(store, castle_id, now_epoch_ms);
    let active_rows = store
        .fetch_castle_functions(i64::from(castle_id))
        .unwrap_or_default();
    let active_level = |ft: i32| {
        active_rows
            .iter()
            .find(|r| r.func_type == ft && func_is_active(r, now_epoch_ms))
            .map(|r| r.level)
            .unwrap_or(0)
    };
    let tp_stage = active_level(CASTLE_FUNC_TELEPORT);
    let sup_lvl = active_level(CASTLE_FUNC_SUPPORT);
    let mut html = format!("<html><body><center>{name} Castle Chamberlain</center><br>");
    if !msg.is_empty() {
        html.push_str(&format!("{}<br><br>", escape_html(msg)));
    }
    html.push_str(&format!(
        "HP recovery: +{hp}% | MP recovery: +{mp}% | EXP recovery: +{exp}%<br>"
    ));
    html.push_str(&format!(
        "Teleport stage: {tp_stage} | Support level: {sup_lvl} | Mass delay: {} ms<br>",
        delay_ms
    ));
    html.push_str("<a action=\"bypass -h castle-chamberlain recover\">Check Recovery</a><br>");
    for (ft, label, max_lvl) in [
        (CASTLE_FUNC_TELEPORT, "Teleport", 2),
        (CASTLE_FUNC_SUPPORT, "Support", 4),
        (CASTLE_FUNC_HP_REGEN, "HP Recovery", 5),
        (CASTLE_FUNC_MP_REGEN, "MP Recovery", 5),
        (CASTLE_FUNC_EXP_RESTORE, "EXP Recovery", 5),
    ] {
        let next_lvl = active_level(ft) + 1;
        if next_lvl <= max_lvl {
            if let Some((cost, _)) = castle_function_spec(ft, next_lvl) {
                html.push_str(&format!(
                    "<a action=\"bypass -h castle-chamberlain func_buy {ft} {next_lvl}\">Upgrade {label} Lv.{next_lvl} ({cost} Adena)</a><br>"
                ));
            }
        }
    }
    if let Some(svc_def) = svc {
        if tp_stage > 0 {
            if let Some(dests) = svc_def.travel.get(&tp_stage) {
                for d in dests {
                    html.push_str(&format!(
                        "<a action=\"bypass -h castle-chamberlain teleport {}\">Teleport: {} ({} Adena)</a><br>",
                        d.id,
                        escape_html(&d.name),
                        d.price
                    ));
                }
            }
        }
        html.push_str(
            "<a action=\"bypass -h castle-chamberlain door open all\">Open Castle Gates</a><br>",
        );
        html.push_str(
            "<a action=\"bypass -h castle-chamberlain door close all\">Close Castle Gates</a><br>",
        );
    }
    if sup_lvl > 0 {
        if let Some(buffs) = world_data.castle_services.support.get(&sup_lvl) {
            for b in buffs {
                html.push_str(&format!(
                    "<a action=\"bypass -h castle-chamberlain support {}\">Buff: {} ({} MP)</a><br>",
                    b.id,
                    escape_html(&b.name),
                    b.mp
                ));
            }
        }
    }
    html.push_str("</body></html>");
    html
}

fn render_mass_teleporter_html(state: &WorldState, castle_id: u32, msg: &str) -> String {
    let name = castle_name(castle_id);
    let delay_ms = mass_teleporter_delay_ms(state, castle_id);
    let mut html = format!("<html><body><center>{name} Mass Gatekeeper</center><br>");
    if !msg.is_empty() {
        html.push_str(&format!("{}<br><br>", escape_html(msg)));
    }
    html.push_str(&format!(
        "Current teleport delay: {} seconds ({} ms).<br>",
        delay_ms / 1_000,
        delay_ms
    ));
    html.push_str("<a action=\"bypass -h castle-mass-tp request\">Request Mass Teleport</a><br>");
    html.push_str("</body></html>");
    html
}

/// Greeting hook for Chamberlain and Mass Teleporter NPCs from `data/World/c4_castle_services.json`.
pub(super) fn castle_service_npc_talk(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    npc_object_id: u32,
    npc_self_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if let Some(castle_id) = chamberlain_castle_id(world_data, npc_self_id) {
        let now_epoch = state.epoch_now_ms();
        let svc = world_data.castle_services.castle(castle_id);
        let html = if let Ok(st) = store.lock() {
            render_chamberlain_html(world_data, state, &st, castle_id, svc, "", now_epoch)
        } else {
            eprintln!("l2-server: store lock poisoned during chamberlain talk");
            "<html><body>Castle services unavailable.</body></html>".to_string()
        };
        send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
        return true;
    }
    if let Some(castle_id) = mass_teleporter_castle_id(world_data, npc_self_id) {
        let html = render_mass_teleporter_html(state, castle_id, "");
        send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
        return true;
    }
    false
}

fn is_castle_owner(state: &WorldState, castle_id: u32, clan_id: i64) -> bool {
    clan_id > 0
        && state
            .sim
            .sieges
            .iter()
            .any(|c| c.id == castle_id && c.owner_clan_id == Some(clan_id))
}

/// Handles `castle-chamberlain` bypasses with alive/non-busy/nearby/owner checks.
pub(super) fn chamberlain_bypass(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let mut resolved_castle = 0u32;
    let ready = check_actor_ready_for_castle_service(state, conn_id, |self_id| {
        if let Some(cid) = chamberlain_castle_id(&runtime.world_data, self_id) {
            resolved_castle = cid;
            true
        } else {
            false
        }
    });
    let (char_id, clan_id, npc_obj) = match ready {
        Ok(vals) => vals,
        Err(msg) => {
            let obj = state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.active_npc_talk.as_ref().map(|t| t.object_id))
                .unwrap_or(0);
            castle_service_fail(state, conn_id, obj, msg, outbound);
            return;
        }
    };
    let castle_id = resolved_castle;
    if !is_castle_owner(state, castle_id, clan_id) {
        castle_service_fail(
            state,
            conn_id,
            npc_obj,
            "Only the castle owner clan may use chamberlain services.",
            outbound,
        );
        return;
    }
    let now_epoch = state.epoch_now_ms();
    let (is_leader, clan_privs) = actor_clan_privileges(&runtime.store, state, conn_id);
    let action = parts.get(1).copied().unwrap_or("status");
    let message = match action {
        "status" | "recover" => {
            let (hp, mp, exp) = runtime
                .store
                .lock()
                .map(|st| castle_recovery_bonuses(&st, castle_id, now_epoch))
                .unwrap_or_else(|_| {
                    eprintln!("l2-server: store lock poisoned during chamberlain recover");
                    (0, 0, 0)
                });
            format!("Active recovery: HP +{hp}%, MP +{mp}%, EXP +{exp}%.")
        }
        "func_buy" => {
            if !is_leader && (clan_privs & CLAN_PRIV_CS_OTHER_RIGHTS) == 0 {
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "You lack privilege to manage castle functions.",
                    outbound,
                );
                return;
            }
            let func_type = parts.get(2).and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
            let level = parts.get(3).and_then(|s| s.parse::<i32>().ok()).unwrap_or(0);
            let Some((cost, rate)) = castle_function_spec(func_type, level) else {
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "Invalid castle function or level.",
                    outbound,
                );
                return;
            };
            let row = CastleFunctionRow {
                castle_id: i64::from(castle_id),
                func_type,
                level,
                lease: cost,
                rate,
                end_time: now_epoch.saturating_add(CASTLE_FUNC_LEASE_MS),
            };
            let purchase_res = runtime
                .store
                .lock()
                .map_err(|_| {
                    std::io::Error::new(std::io::ErrorKind::Other, "store lock poisoned")
                })
                .and_then(|mut st| st.purchase_castle_function_atomic(char_id, cost, &row));
            if let Err(err) = purchase_res {
                castle_service_fail(state, conn_id, npc_obj, &err.to_string(), outbound);
                return;
            }
            send_inventory_refresh(&runtime.store, state, conn_id, char_id, outbound);
            format!("Castle function {func_type} upgraded to level {level} (cost {cost} Adena).")
        }
        "door" => {
            if !is_leader && (clan_privs & CLAN_PRIV_CS_OPEN_DOOR) == 0 {
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "You lack privilege to operate castle gates.",
                    outbound,
                );
                return;
            }
            let mode = parts.get(2).copied().unwrap_or("");
            let open = match mode {
                "open" => true,
                "close" => false,
                _ => {
                    castle_service_fail(state, conn_id, npc_obj, "Invalid door command.", outbound);
                    return;
                }
            };
            let catalog_doors = castle_doors_def(castle_id);
            let door_ids: Vec<u32> = match parts.get(3).copied() {
                Some("all") => catalog_doors.iter().map(|d| d.id).collect(),
                Some(raw_id) => match raw_id.parse::<u32>() {
                    Ok(did) if catalog_doors.iter().any(|d| d.id == did) => vec![did],
                    _ => {
                        castle_service_fail(
                            state,
                            conn_id,
                            npc_obj,
                            "Invalid castle door id.",
                            outbound,
                        );
                        return;
                    }
                },
                None => {
                    castle_service_fail(
                        state,
                        conn_id,
                        npc_obj,
                        "Missing castle door id.",
                        outbound,
                    );
                    return;
                }
            };
            match toggle_castle_doors(
                state,
                castle_id,
                &door_ids,
                open,
                Some(char_id as u32),
                outbound,
            ) {
                Ok(n) => format!("Updated {n} castle door(s)."),
                Err(msg) => {
                    castle_service_fail(state, conn_id, npc_obj, msg, outbound);
                    return;
                }
            }
        }
        "teleport" => {
            if !is_leader && (clan_privs & CLAN_PRIV_CS_OTHER_RIGHTS) == 0 {
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "You lack privilege to use castle teleport.",
                    outbound,
                );
                return;
            }
            let dest_id = parts.get(2).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
            let Some(svc) = runtime.world_data.castle_services.castle(castle_id) else {
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "Castle travel data unavailable.",
                    outbound,
                );
                return;
            };
            let stage_res = runtime
                .store
                .lock()
                .map_err(|_| {
                    std::io::Error::new(std::io::ErrorKind::Other, "store lock poisoned")
                })
                .and_then(|st| {
                    st.castle_function(i64::from(castle_id), CASTLE_FUNC_TELEPORT)
                });
            let stage = match stage_res {
                Ok(Some(r)) if func_is_active(&r, now_epoch) => r.level,
                Ok(_) => {
                    castle_service_fail(
                        state,
                        conn_id,
                        npc_obj,
                        "Castle teleport function is not active.",
                        outbound,
                    );
                    return;
                }
                Err(err) => {
                    eprintln!("l2-server: castle teleport lookup failed for castle {castle_id}: {err}");
                    castle_service_fail(
                        state,
                        conn_id,
                        npc_obj,
                        "Castle teleport service unavailable.",
                        outbound,
                    );
                    return;
                }
            };
            let Some(dest) = svc
                .travel
                .get(&stage)
                .and_then(|list| list.iter().find(|d| d.id == dest_id))
            else {
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "Destination not available at the current teleport stage.",
                    outbound,
                );
                return;
            };
            if !coords_within_world_bounds(dest.loc_x, dest.loc_y, dest.loc_z) {
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "Destination coordinates are out of bounds.",
                    outbound,
                );
                return;
            }
            if dest.price > 0 {
                let debit_res = runtime
                    .store
                    .lock()
                    .map_err(|_| {
                        std::io::Error::new(std::io::ErrorKind::Other, "store lock poisoned")
                    })
                    .and_then(|mut st| st.debit_character_adena_atomic(char_id, dest.price));
                if let Err(err) = debit_res {
                    castle_service_fail(state, conn_id, npc_obj, &err.to_string(), outbound);
                    return;
                }
                send_inventory_refresh(&runtime.store, state, conn_id, char_id, outbound);
            }
            if !super::teleport::teleport_to(
                runtime,
                state,
                conn_id,
                dest.loc_x,
                dest.loc_y,
                dest.loc_z,
                0,
                false,
                outbound,
            ) {
                if dest.price > 0 {
                    let refund_res = runtime
                        .store
                        .lock()
                        .map_err(|_| {
                            std::io::Error::new(std::io::ErrorKind::Other, "store lock poisoned")
                        })
                        .and_then(|mut st| st.credit_character_adena_atomic(char_id, dest.price));
                    if let Err(err) = refund_res {
                        eprintln!(
                            "l2-server: failed to refund {price} Adena to char {char_id} after failed castle teleport: {err}",
                            price = dest.price
                        );
                    } else {
                        send_inventory_refresh(&runtime.store, state, conn_id, char_id, outbound);
                    }
                }
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "Castle teleport failed.",
                    outbound,
                );
            }
            return;
        }
        "support" => {
            if !is_leader && (clan_privs & CLAN_PRIV_CS_OTHER_RIGHTS) == 0 {
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "You lack privilege to use castle support buffs.",
                    outbound,
                );
                return;
            }
            let skill_id = parts.get(2).and_then(|s| s.parse::<u32>().ok()).unwrap_or(0);
            let sup_res = runtime
                .store
                .lock()
                .map_err(|_| {
                    std::io::Error::new(std::io::ErrorKind::Other, "store lock poisoned")
                })
                .and_then(|st| st.castle_function(i64::from(castle_id), CASTLE_FUNC_SUPPORT));
            let support_lvl = match sup_res {
                Ok(Some(r)) if func_is_active(&r, now_epoch) => r.level,
                Ok(_) => {
                    castle_service_fail(
                        state,
                        conn_id,
                        npc_obj,
                        "Castle support function is not active.",
                        outbound,
                    );
                    return;
                }
                Err(err) => {
                    eprintln!("l2-server: castle support lookup failed for castle {castle_id}: {err}");
                    castle_service_fail(
                        state,
                        conn_id,
                        npc_obj,
                        "Castle support service unavailable.",
                        outbound,
                    );
                    return;
                }
            };
            let Some(buff) = runtime
                .world_data
                .castle_services
                .support
                .get(&support_lvl)
                .and_then(|list| list.iter().find(|b| b.id == skill_id))
            else {
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "Support buff not unlocked for this castle.",
                    outbound,
                );
                return;
            };
            let Some(psnap) = state.hot_world.get_entity(char_id as u32) else {
                castle_service_fail(state, conn_id, npc_obj, "Character unavailable.", outbound);
                return;
            };
            let mp_cost = buff.mp.max(0) as f32;
            if psnap.mp < mp_cost {
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "Insufficient MP for support buff.",
                    outbound,
                );
                return;
            }
            let now_ms = state.wall_clock.now_ms();
            let show_lvl = state.npc_world.show_monster_level;
            let applied = super::effects::apply_skill_effect_to_target(
                &runtime.world_data,
                &runtime.store,
                state,
                char_id as u32,
                char_id as u32,
                buff.id,
                buff.level,
                now_ms,
                show_lvl,
                outbound,
            );
            if !applied {
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "Support buff could not be applied.",
                    outbound,
                );
                return;
            }
            if mp_cost > 0.0 {
                if let Some(after) = state.hot_world.get_entity(char_id as u32) {
                    let new_mp = (after.mp - mp_cost).max(0.0);
                    let _ = state.hot_world.set_vitals(
                        char_id as u32,
                        after.hp,
                        after.max_hp,
                        new_mp,
                        after.max_mp,
                        after.cp,
                        after.max_cp,
                    );
                    let status = build_vitals_status_update(
                        char_id as i32,
                        f64::from(after.hp),
                        f64::from(after.max_hp),
                        f64::from(new_mp),
                        f64::from(after.max_mp),
                        f64::from(after.cp),
                        f64::from(after.max_cp),
                    );
                    queue_send(&mut state.sessions, conn_id, &status, outbound);
                }
            }
            format!("Applied support buff: {}.", buff.name)
        }
        _ => {
            castle_service_fail(state, conn_id, npc_obj, "Unknown chamberlain action.", outbound);
            return;
        }
    };
    let svc = runtime.world_data.castle_services.castle(castle_id);
    let html = if let Ok(st) = runtime.store.lock() {
        render_chamberlain_html(
            &runtime.world_data,
            state,
            &st,
            castle_id,
            svc,
            &message,
            now_epoch,
        )
    } else {
        eprintln!("l2-server: store lock poisoned while rendering chamberlain HTML");
        "<html><body>Castle services unavailable.</body></html>".to_string()
    };
    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
}

/// Handles `castle-mass-tp` bypasses, scheduling defender/owner mass teleports using
/// `l2_economy_verified::siege_mass_teleporter_delay_ms`.
pub(super) fn mass_teleporter_bypass(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let mut resolved_castle = 0u32;
    let ready = check_actor_ready_for_castle_service(state, conn_id, |self_id| {
        if let Some(cid) = mass_teleporter_castle_id(&runtime.world_data, self_id) {
            resolved_castle = cid;
            true
        } else {
            false
        }
    });
    let (char_id, clan_id, npc_obj) = match ready {
        Ok(vals) => vals,
        Err(msg) => {
            let obj = state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.active_npc_talk.as_ref().map(|t| t.object_id))
                .unwrap_or(0);
            castle_service_fail(state, conn_id, obj, msg, outbound);
            return;
        }
    };
    let castle_id = resolved_castle;
    let pos = state
        .hot_world
        .get_entity(char_id as u32)
        .map(|ps| (f64::from(ps.x), f64::from(ps.y), f64::from(ps.z)));
    if !is_castle_defender_or_owner(state, castle_id, clan_id, pos) {
        castle_service_fail(
            state,
            conn_id,
            npc_obj,
            "Only the castle owner or defending clans may use the mass gatekeeper.",
            outbound,
        );
        return;
    }
    let action = parts.get(1).copied().unwrap_or("status");
    let delay_ms = mass_teleporter_delay_ms(state, castle_id);
    let siege_active = is_castle_siege_active(state, castle_id);
    let msg = if action == "request" {
        let now_ms = state.wall_clock.now_ms();
        let execute_at_ms = now_ms.saturating_add(delay_ms);
        state
            .npc_world
            .siege_runtime
            .pending_mass_teleports
            .entry(castle_id)
            .or_insert(PendingMassTeleport {
                execute_at_ms,
                scheduled_during_siege: siege_active,
            });
        format!("Mass teleport scheduled in {} ms.", delay_ms)
    } else {
        String::new()
    };
    let html = render_mass_teleporter_html(state, castle_id, &msg);
    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_server::clan::tests::{setup_clan_runtime, spawn_clan_player};
    use crate::persistence::AddItemSpec;
    use l2_world_data::ADENA_ITEM_ID;

    fn extract_opcodes(out: &[OutboundCmd], conn_id: u64) -> Vec<u8> {
        out.iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(cid, framed) if *cid == conn_id && framed.len() >= 3 => {
                    Some(framed[2])
                }
                _ => None,
            })
            .collect()
    }

    fn spawn_talk_npc_at(
        runtime: &GameRuntime,
        state: &mut WorldState,
        obj_id: u32,
        self_id: u32,
        x: f64,
        y: f64,
        z: f64,
    ) {
        let tmpl = build_structure_template(&runtime.world_data, self_id, "CastleNpc", false, None);
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: obj_id,
            flags: FLAG_NPC | FLAG_ALIVE,
            hp: 100.0,
            max_hp: 100.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: x as f32,
            y: y as f32,
            z: z as f32,
            move_speed: 0.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.npc_world.npcs.insert(
            obj_id,
            NpcInstance {
                id: obj_id,
                template: tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: x as i32,
                home_y: y as i32,
                home_z: z as i32,
            },
        );
    }

    fn set_active_talk(state: &mut WorldState, conn_id: u64, obj_id: u32, self_id: u32) {
        state.sessions.get_mut(&conn_id).unwrap().active_npc_talk =
            Some(super::super::npc_dialog::ActiveNpcTalk {
                self_id,
                object_id: obj_id,
                name: "TestCastleNpc".to_string(),
                title: String::new(),
            });
    }

    #[test]
    fn siege_castle_services_delay_scaling_and_chamberlain_atomic_functions() {
        let (_tmp, runtime) = setup_clan_runtime("siege_services_contract");
        assert_eq!(chamberlain_castle_id(&runtime.world_data, 12252), Some(1));
        assert_eq!(mass_teleporter_castle_id(&runtime.world_data, 7491), Some(1));
        assert_eq!(runtime.world_data.castle_services.castles.len(), 7);

        let mut state = runtime.state.lock().unwrap();
        let owner_id = spawn_clan_player(&runtime, &mut state, 1, "headless-account-1", "HeadlessLord", 60);
        let outsider_id = spawn_clan_player(&runtime, &mut state, 2, "headless-account-2", "HeadlessOther", 60);
        let (owner_clan, other_clan) = {
            let mut st = runtime.store.lock().unwrap();
            let c1 = st.create_clan("headless-clan-1", owner_id).unwrap();
            let c2 = st.create_clan("headless-clan-2", outsider_id).unwrap();
            st.add_item(
                owner_id,
                AddItemSpec {
                    self_id: ADENA_ITEM_ID,
                    name: "Adena".to_string(),
                    amount: 10_000,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            (c1.id, c2.id)
        };
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = owner_clan;
        state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap().clan_id = other_clan;
        state.sim.sieges.push(CastleState {
            id: 1,
            name: "Gludio".to_string(),
            owner_clan_id: Some(owner_clan),
            attacker_clan_id: Some(other_clan),
            registrations: vec![(other_clan, "attacker".to_string())],
            active: false,
            starts_at: 0,
            ends_at: 0,
            lead_ms: 0,
            interval_ms: 1,
            duration_ms: 1,
            score: 0.0,
            tax_percent: 15,
            treasury: 0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            route: None,
            route_requested: false,
        });
        ensure_castle_structures(&runtime.world_data, &mut state, 1);

        // Place players near NPCs.
        let _ = state.hot_world.set_position(owner_id as u32, 0.0, 0.0, 0.0);
        let _ = state.hot_world.set_position(outsider_id as u32, 0.0, 0.0, 0.0);
        spawn_talk_npc_at(&runtime, &mut state, 1_900_001, 12252, 10.0, 10.0, 0.0);
        spawn_talk_npc_at(&runtime, &mut state, 1_900_002, 7491, 10.0, 10.0, 0.0);
        set_active_talk(&mut state, 1, 1_900_001, 12252);
        set_active_talk(&mut state, 2, 1_900_001, 12252);

        // Negative control: non-owner cannot purchase castle functions.
        let mut out = Vec::new();
        chamberlain_bypass(&runtime, &mut state, 2, &["castle-chamberlain", "func_buy", "3", "1"], &mut out);
        assert!(runtime.store.lock().unwrap().castle_function(1, CASTLE_FUNC_HP_REGEN).unwrap().is_none());

        // Negative control: busy owner rejected.
        state.sessions.get_mut(&1).unwrap().combat.in_stance = true;
        out.clear();
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "func_buy", "3", "1"], &mut out);
        assert!(runtime.store.lock().unwrap().castle_function(1, CASTLE_FUNC_HP_REGEN).unwrap().is_none());
        state.sessions.get_mut(&1).unwrap().combat.in_stance = false;

        // Negative control: dead owner rejected.
        let snap = state.hot_world.get_entity(owner_id as u32).unwrap();
        let _ = state.hot_world.set_flags(owner_id as u32, snap.flags & !FLAG_ALIVE);
        out.clear();
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "func_buy", "3", "1"], &mut out);
        assert!(runtime.store.lock().unwrap().castle_function(1, CASTLE_FUNC_HP_REGEN).unwrap().is_none());
        let _ = state.hot_world.set_flags(owner_id as u32, snap.flags | FLAG_ALIVE);

        // Negative control: far-from-NPC owner rejected.
        let _ = state.hot_world.set_position(owner_id as u32, 5000.0, 5000.0, 0.0);
        out.clear();
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "func_buy", "3", "1"], &mut out);
        assert!(runtime.store.lock().unwrap().castle_function(1, CASTLE_FUNC_HP_REGEN).unwrap().is_none());
        let _ = state.hot_world.set_position(owner_id as u32, 0.0, 0.0, 0.0);

        // Positive control: owner buys HP recovery Lv.1 atomically (2000 Adena).
        out.clear();
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "func_buy", "3", "1"], &mut out);
        {
            let st = runtime.store.lock().unwrap();
            let row = st.castle_function(1, CASTLE_FUNC_HP_REGEN).unwrap().expect("HP func persisted");
            assert_eq!(row.level, 1);
            assert_eq!(row.rate, 80);
            let ch = st.character_by_id(owner_id).unwrap();
            let adena: i64 = ch.items.iter().filter(|i| i.self_id == ADENA_ITEM_ID).map(|i| i.amount).sum();
            assert_eq!(adena, 8_000);
        }

        // Negative control: insufficient Adena leaves DB untouched.
        out.clear();
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "func_buy", "4", "5"], &mut out);
        assert!(runtime.store.lock().unwrap().castle_function(1, CASTLE_FUNC_MP_REGEN).unwrap().is_none());

        // Mass teleporter delay scaling: peace = 0, active siege towers alive = 30_000, all dead = 480_000.
        assert_eq!(mass_teleporter_delay_ms(&state, 1), 0);
        state.sim.sieges[0].active = true;
        assert_eq!(mass_teleporter_delay_ms(&state, 1), 30_000);

        set_active_talk(&mut state, 1, 1_900_002, 7491);
        set_active_talk(&mut state, 2, 1_900_002, 7491);
        // Negative control: attacker cannot use mass teleporter during active siege.
        let _ = state.hot_world.set_position(outsider_id as u32, -18100.0, 110000.0, -2500.0);
        spawn_talk_npc_at(&runtime, &mut state, 1_900_003, 7491, -18100.0, 110000.0, -2500.0);
        set_active_talk(&mut state, 2, 1_900_003, 7491);
        out.clear();
        mass_teleporter_bypass(&runtime, &mut state, 2, &["castle-mass-tp", "request"], &mut out);
        assert!(!state.npc_world.siege_runtime.pending_mass_teleports.contains_key(&1));

        // Kill all Life Control Towers -> delay scales to 480_000 ms.
        let life_ids: Vec<u32> = state
            .npc_world
            .siege_runtime
            .towers
            .values()
            .filter(|t| t.castle_id == 1 && t.is_life_tower)
            .map(|t| t.object_id)
            .collect();
        assert!(!life_ids.is_empty());
        for tid in life_ids {
            on_siege_npc_killed(&mut state, tid, 1_000);
        }
        assert_eq!(mass_teleporter_delay_ms(&state, 1), 480_000);

        // Positive control: defender schedules mass teleport using scaled 480_000 ms delay.
        let now_ms = state.wall_clock.now_ms();
        out.clear();
        mass_teleporter_bypass(&runtime, &mut state, 1, &["castle-mass-tp", "request"], &mut out);
        let sched = state
            .npc_world
            .siege_runtime
            .pending_mass_teleports
            .get(&1)
            .expect("mass tp scheduled");
        assert!(sched.execute_at_ms >= now_ms + 480_000);
    }

    #[test]
    fn siege_structures_doors_towers_hq_seal_and_guard_respawn() {
        let (_tmp, runtime) = setup_clan_runtime("siege_structures_contract");
        let mut state = runtime.state.lock().unwrap();
        let owner_id = spawn_clan_player(&runtime, &mut state, 1, "headless-account-1", "HeadlessDef", 60);
        let attacker_id = spawn_clan_player(&runtime, &mut state, 2, "headless-account-2", "HeadlessAtk", 60);
        let member_id = spawn_clan_player(&runtime, &mut state, 3, "headless-account-3", "HeadlessMem", 60);
        let (owner_clan, atk_clan) = {
            let mut st = runtime.store.lock().unwrap();
            let c1 = st.create_clan("headless-clan-1", owner_id).unwrap();
            let c2 = st.create_clan("headless-clan-2", attacker_id).unwrap();
            st.set_clan_level(c2.id, 4).unwrap();
            st.add_clan_member(c2.id, member_id, 0).unwrap();
            (c1.id, c2.id)
        };
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = owner_clan;
        state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap().clan_id = atk_clan;
        state.sessions.get_mut(&3).unwrap().actor.as_mut().unwrap().clan_id = atk_clan;
        state.sim.sieges.push(CastleState {
            id: 1,
            name: "Gludio".to_string(),
            owner_clan_id: Some(owner_clan),
            attacker_clan_id: Some(atk_clan),
            registrations: vec![(atk_clan, "attacker".to_string())],
            active: false,
            starts_at: 0,
            ends_at: 0,
            lead_ms: 0,
            interval_ms: 1,
            duration_ms: 1,
            score: 0.0,
            tax_percent: 15,
            treasury: 0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            route: None,
            route_requested: false,
        });
        ensure_castle_structures(&runtime.world_data, &mut state, 1);

        // Pick an outer door for Gludio and sync AOI -> emits DoorInfo (0x4c).
        let outer_oid = state
            .npc_world
            .siege_runtime
            .doors
            .values()
            .find(|d| d.castle_id == 1 && d.group == "outer")
            .unwrap()
            .object_id;
        let outer_door = state.npc_world.siege_runtime.doors.get(&outer_oid).unwrap().clone();
        let mut out = Vec::new();
        sync_door_aoi(
            &mut state,
            2,
            outer_door.x,
            outer_door.y,
            outer_door.z,
            500.0,
            &mut out,
        );
        assert!(extract_opcodes(&out, 2).contains(&0x4c));

        // Negative control: door cannot be damaged during peace.
        out.clear();
        assert_eq!(apply_damage_to_door(&mut state, attacker_id as u32, outer_oid, 1_000, &mut out), 0);
        assert_eq!(state.npc_world.siege_runtime.doors.get(&outer_oid).unwrap().hp, outer_door.max_hp);
        assert!(extract_opcodes(&out, 2).is_empty());

        // Peace door toggle works for owner.
        out.clear();
        assert_eq!(toggle_castle_doors(&mut state, 1, &[outer_door.door_id], true, Some(owner_id as u32), &mut out), Ok(1));
        assert!(state.npc_world.siege_runtime.doors.get(&outer_oid).unwrap().open);
        assert!(extract_opcodes(&out, 2).contains(&0x4d));
        let _ = toggle_castle_doors(&mut state, 1, &[outer_door.door_id], false, Some(owner_id as u32), &mut out);

        // Activate siege: door damage/destroy emits DoorStatusUpdate (0x4d) and opens door.
        state.sim.sieges[0].active = true;
        out.clear();
        let dealt = apply_damage_to_door(&mut state, attacker_id as u32, outer_oid, 5_000, &mut out);
        assert_eq!(dealt, 5_000);
        assert!(extract_opcodes(&out, 2).contains(&0x4d));
        out.clear();
        let kill_hit = apply_damage_to_door(
            &mut state,
            attacker_id as u32,
            outer_oid,
            outer_door.max_hp as i32,
            &mut out,
        );
        assert!(kill_hit > 0);
        let door_after = state.npc_world.siege_runtime.doors.get(&outer_oid).unwrap();
        assert!(door_after.is_destroyed() && door_after.open);
        assert!(extract_opcodes(&out, 2).contains(&0x4d));

        // Siege HQ placement inside Gludio HQ field (outside no-HQ / castle grounds).
        let (hq_x, hq_y, hq_z) = (-21_500.0, 115_500.0, -2_800.0);
        let _ = state.hot_world.set_position(attacker_id as u32, hq_x as f32, hq_y as f32, hq_z as f32);
        let _ = state.hot_world.set_position(member_id as u32, hq_x as f32, hq_y as f32, hq_z as f32);
        // Negative control: non-leader rejected.
        assert!(place_siege_hq(&runtime.world_data, &runtime.store, &mut state, 3, 1, true, &mut out).is_err());
        // Positive control: leader places HQ -> unlocks location == 3 restart.
        let expected_hq_hp = runtime
            .world_data
            .npc_templates
            .get(&SIEGE_HQ_NPC_ID)
            .expect("NPC 12024 template must be loaded")
            .max_hp;
        let hq_oid = place_siege_hq(&runtime.world_data, &runtime.store, &mut state, 2, 1, true, &mut out)
            .expect("leader places HQ");
        let spawned_hq = state.hot_world.get_entity(hq_oid).expect("spawned HQ entity");
        assert_eq!(f64::from(spawned_hq.max_hp), expected_hq_hp, "HQ HP must come from NPC 12024 template");
        // Negative controls: duplicate HQ and water ground rejected.
        assert!(place_siege_hq(&runtime.world_data, &runtime.store, &mut state, 2, 1, true, &mut out).is_err());
        assert!(place_siege_hq(&runtime.world_data, &runtime.store, &mut state, 2, 1, false, &mut out).is_err());
        assert!(can_restart_at_hq(&state, atk_clan, hq_x, hq_y, hq_z).is_some());
        assert_eq!(siege_restart_info(&state, atk_clan, hq_x, hq_y, hq_z).0, "headquarters");
        // Destroy HQ -> location == 3 locked again.
        on_siege_npc_killed(&mut state, hq_oid, 2_000);
        assert!(can_restart_at_hq(&state, atk_clan, hq_x, hq_y, hq_z).is_none());
        assert_ne!(siege_restart_info(&state, atk_clan, hq_x, hq_y, hq_z).0, "headquarters");

        // Holy Artifact / Seal of Ruler (246).
        let art = state.npc_world.siege_runtime.artifacts.get(&1).unwrap()[0].clone();
        // Negative control: out of range (>120) rejected.
        let _ = state.hot_world.set_position(attacker_id as u32, (art.x + 250.0) as f32, art.y as f32, art.z as f32);
        assert!(cast_seal_of_ruler(&runtime.store, &mut state, 2, art.object_id, true, &mut out).is_err());
        // Negative control: non-leader in range rejected.
        let _ = state.hot_world.set_position(member_id as u32, art.x as f32, art.y as f32, art.z as f32);
        assert!(cast_seal_of_ruler(&runtime.store, &mut state, 3, art.object_id, true, &mut out).is_err());
        // Positive control: leader in range with outer door breached captures castle.
        let _ = state.hot_world.set_position(attacker_id as u32, art.x as f32, art.y as f32, art.z as f32);
        let captured = cast_seal_of_ruler(&runtime.store, &mut state, 2, art.object_id, true, &mut out)
            .expect("seal succeeds");
        assert!(captured);
        assert_eq!(state.sim.sieges[0].owner_clan_id, Some(atk_clan));
        assert_eq!(state.npc_world.siege_runtime.former_owners.get(&1), Some(&vec![owner_clan]));

        // Siege guard respawn gated by Life Control Towers (`evaluate_siege_guard_respawn`).
        assert_eq!(spawn_castle_guards(&runtime.world_data, &mut state, 1, Some(1)), 1);
        let guard_oid = state.npc_world.siege_runtime.guards[0].object_id.unwrap();
        on_siege_npc_killed(&mut state, guard_oid, 1_000);
        let due_ms = state.npc_world.siege_runtime.guards[0].respawn_at_ms;
        // Positive control: Life Tower alive -> guard respawns at tick.
        state.npc_world.siege_runtime.next_tick_ms = 0;
        tick_siege_structures(&runtime.world_data, &runtime.store, &mut state, due_ms, &mut out);
        assert!(!state.npc_world.siege_runtime.guards[0].dead);
        // Negative control: all Life Towers dead -> guard stays dead past respawn_at_ms.
        let guard_oid2 = state.npc_world.siege_runtime.guards[0].object_id.unwrap();
        on_siege_npc_killed(&mut state, guard_oid2, due_ms);
        let due_ms2 = state.npc_world.siege_runtime.guards[0].respawn_at_ms;
        let life_ids: Vec<u32> = state
            .npc_world
            .siege_runtime
            .towers
            .values()
            .filter(|t| t.castle_id == 1 && t.is_life_tower)
            .map(|t| t.object_id)
            .collect();
        for tid in life_ids {
            on_siege_npc_killed(&mut state, tid, due_ms);
        }
        state.npc_world.siege_runtime.next_tick_ms = 0;
        tick_siege_structures(&runtime.world_data, &runtime.store, &mut state, due_ms2, &mut out);
        assert!(state.npc_world.siege_runtime.guards[0].dead);

        // Verify Seal of Ruler capture persisted ownership & former owners in SQLite and cleared attacker_clan_id.
        assert!(state.sim.sieges[0].attacker_clan_id.is_none());
        {
            let st = runtime.store.lock().unwrap();
            let owners = st.load_castle_ownership().unwrap();
            let row = owners.iter().find(|r| r.castle_id == 1).expect("persisted ownership");
            assert_eq!(row.owner_clan_id, atk_clan);
            assert_eq!(row.former_owners, vec![owner_clan]);
        }

        // Second-siege reset: ending siege despawns guards/towers/HQs, re-starting spawns fresh alive towers (30_000 ms delay).
        state.sim.sieges[0].active = false;
        state.npc_world.siege_runtime.next_tick_ms = 0;
        tick_siege_structures(&runtime.world_data, &runtime.store, &mut state, due_ms2 + 2_000, &mut out);
        assert!(state.npc_world.siege_runtime.guards.is_empty());
        assert!(state.npc_world.siege_runtime.towers.is_empty());
        state.sim.sieges[0].active = true;
        state.npc_world.siege_runtime.next_tick_ms = 0;
        tick_siege_structures(&runtime.world_data, &runtime.store, &mut state, due_ms2 + 4_000, &mut out);
        assert_eq!(mass_teleporter_delay_ms(&state, 1), 30_000);
        assert!(!state.npc_world.siege_runtime.guards.is_empty());
    }

    #[test]
    fn siege_review_regressions_chamberlain_mass_tp_doors_skills_and_validation() {
        let (_tmp, runtime) = setup_clan_runtime("siege_regressions_contract");
        let mut state = runtime.state.lock().unwrap();
        let owner_id = spawn_clan_player(&runtime, &mut state, 1, "headless-account-1", "HeadlessLord", 60);
        let member_id = spawn_clan_player(&runtime, &mut state, 2, "headless-account-2", "HeadlessMem", 60);
        let atk_id = spawn_clan_player(&runtime, &mut state, 3, "headless-account-3", "HeadlessAtk", 60);
        let (owner_clan, atk_clan) = {
            let mut st = runtime.store.lock().unwrap();
            let c1 = st.create_clan("headless-clan-1", owner_id).unwrap();
            let c2 = st.create_clan("headless-clan-2", atk_id).unwrap();
            st.set_clan_level(c2.id, 4).unwrap();
            st.add_clan_member(c1.id, member_id, 0).unwrap();
            st.add_item(
                owner_id,
                AddItemSpec {
                    self_id: ADENA_ITEM_ID,
                    name: "Adena".to_string(),
                    amount: 200_000,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            // Seed a prior castle function to verify Seal of Ruler clears it.
            st.upsert_castle_function(&CastleFunctionRow {
                castle_id: 1,
                func_type: CASTLE_FUNC_HP_REGEN,
                level: 1,
                lease: 2_000,
                rate: 80,
                end_time: 0,
            })
            .unwrap();
            // Negative control: validate_castle_function_row rejects negative end_time and bad bounds.
            assert!(st
                .upsert_castle_function(&CastleFunctionRow {
                    castle_id: 1,
                    func_type: 99,
                    level: 1,
                    lease: 0,
                    rate: 0,
                    end_time: 0,
                })
                .is_err());
            assert!(st
                .upsert_castle_function(&CastleFunctionRow {
                    castle_id: 1,
                    func_type: CASTLE_FUNC_HP_REGEN,
                    level: 1,
                    lease: 0,
                    rate: 80,
                    end_time: -5,
                })
                .is_err());
            (c1.id, c2.id)
        };
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = owner_clan;
        state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap().clan_id = owner_clan;
        state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap().clan_privileges = 0;
        state.sessions.get_mut(&3).unwrap().actor.as_mut().unwrap().clan_id = atk_clan;
        state.sim.sieges.push(CastleState {
            id: 1,
            name: "Gludio".to_string(),
            owner_clan_id: Some(owner_clan),
            attacker_clan_id: Some(atk_clan),
            registrations: vec![(atk_clan, "attacker".to_string())],
            active: false,
            starts_at: 0,
            ends_at: 0,
            lead_ms: 0,
            interval_ms: 1,
            duration_ms: 1,
            score: 0.0,
            tax_percent: 15,
            treasury: 0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            route: None,
            route_requested: false,
        });
        ensure_castle_structures(&runtime.world_data, &mut state, 1);

        // Place owner/member near chamberlain.
        let _ = state.hot_world.set_position(owner_id as u32, 0.0, 0.0, 0.0);
        let _ = state.hot_world.set_position(member_id as u32, 0.0, 0.0, 0.0);
        spawn_talk_npc_at(&runtime, &mut state, 1_900_010, 12252, 5.0, 5.0, 0.0);
        spawn_talk_npc_at(&runtime, &mut state, 1_900_011, 7491, -16504.0, 109376.0, -1792.0);
        set_active_talk(&mut state, 1, 1_900_010, 12252);
        set_active_talk(&mut state, 2, 1_900_010, 12252);

        // Negative control: rank-and-file member without privilege cannot buy functions or toggle doors.
        let mut out = Vec::new();
        chamberlain_bypass(&runtime, &mut state, 2, &["castle-chamberlain", "func_buy", "1", "1"], &mut out);
        assert!(runtime.store.lock().unwrap().castle_function(1, CASTLE_FUNC_TELEPORT).unwrap().is_none());
        let first_door = castle_doors_def(1)[0].id;
        let first_door_oid = *state.npc_world.siege_runtime.door_by_catalog_id.get(&first_door).unwrap();
        out.clear();
        chamberlain_bypass(&runtime, &mut state, 2, &["castle-chamberlain", "door", "open", &first_door.to_string()], &mut out);
        assert!(!state.npc_world.siege_runtime.doors.get(&first_door_oid).unwrap().open);

        // Negative control: bogus door id does NOT open all doors.
        out.clear();
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "door", "open", "bogus"], &mut out);
        assert!(!state.npc_world.siege_runtime.doors.get(&first_door_oid).unwrap().open);

        // Positive control: leader buys Teleport Lv.1 -> sends ItemList refresh (0x1b).
        out.clear();
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "func_buy", "1", "1"], &mut out);
        assert!(extract_opcodes(&out, 1).contains(&0x1b));

        // Teleport stage-gating: Gludio stage-2 paid dest (13020, 500 Adena) rejected at stage 1, allowed at stage 2 with debit!
        out.clear();
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "teleport", "13020"], &mut out);
        assert_eq!(state.hot_world.get_entity(owner_id as u32).unwrap().x, 0.0);
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "func_buy", "1", "2"], &mut out);
        let adena_before: i64 = runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(owner_id)
            .unwrap()
            .items
            .iter()
            .filter(|i| i.self_id == ADENA_ITEM_ID)
            .map(|i| i.amount)
            .sum();
        out.clear();
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "teleport", "13020"], &mut out);
        let adena_after: i64 = runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(owner_id)
            .unwrap()
            .items
            .iter()
            .filter(|i| i.self_id == ADENA_ITEM_ID)
            .map(|i| i.amount)
            .sum();
        assert_eq!(adena_after, adena_before - 500);
        assert_ne!(state.hot_world.get_entity(owner_id as u32).unwrap().x, 0.0);

        // Teleport clears active_npc_talk and moves the player away; return to chamberlain before buying support.
        assert!(state.sessions.get(&1).unwrap().active_npc_talk.is_none());
        let _ = state.hot_world.set_position(owner_id as u32, 0.0, 0.0, 0.0);
        set_active_talk(&mut state, 1, 1_900_010, 12252);
        // Chamberlain HTML includes upgrade/teleport/support links once purchased.
        out.clear();
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "func_buy", "2", "1"], &mut out);
        let html = {
            let st = runtime.store.lock().unwrap();
            let svc = runtime.world_data.castle_services.castle(1);
            render_chamberlain_html(&runtime.world_data, &state, &st, 1, svc, "", state.epoch_now_ms())
        };
        assert!(html.contains("castle-chamberlain teleport 13020"));
        assert!(html.contains("castle-chamberlain support 1204"));

        // Exercise chamberlain_bypass("support", 1204) directly (MP debit, buff effect, StatusUpdate 0x0e).
        let snap_pre = state.hot_world.get_entity(owner_id as u32).unwrap();
        let _ = state.hot_world.set_vitals(
            owner_id as u32,
            snap_pre.hp,
            snap_pre.max_hp,
            250.0,
            250.0_f32.max(snap_pre.max_mp),
            snap_pre.cp,
            snap_pre.max_cp,
        );
        out.clear();
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "support", "1204"], &mut out);
        let snap_post = state.hot_world.get_entity(owner_id as u32).unwrap();
        assert!((snap_post.mp - 150.0).abs() < 0.01, "expected 100 MP debit, got {}", snap_post.mp);
        assert!(extract_opcodes(&out, 1).contains(&0x0e), "expected StatusUpdate after support buff");
        assert!(
            state.sessions.get(&1).unwrap().effects.iter().any(|e| e.id == 1204),
            "expected Wind Walk (1204) active effect after support buff"
        );

        // Bow swing on castle door prefers equipped arrow stack over an earlier unequipped stack and emits ItemList (0x1b).
        let (unequipped_arrow_id, equipped_arrow_id) = {
            let mut st = runtime.store.lock().unwrap();
            let uneq = st
                .add_item(
                    atk_id,
                    AddItemSpec {
                        self_id: 17,
                        name: "Wooden Arrow".to_string(),
                        amount: 5,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
            let eq = st
                .add_item(
                    atk_id,
                    AddItemSpec {
                        self_id: 1341,
                        name: "Bone Arrow".to_string(),
                        amount: 5,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
            st.set_item_equip_state(atk_id, eq[0].id, true, 8).unwrap();
            (uneq[0].id, eq[0].id)
        };
        state.sessions.get_mut(&3).unwrap().actor.as_mut().unwrap().combat.weapon_kind =
            l2_hot_combat_core::WeaponKind::Bow;
        state.sim.sieges[0].active = true;
        let _ = state.hot_world.set_position(atk_id as u32, -18416.0, 113065.0, -2787.0);
        out.clear();
        super::super::combat::start_player_melee_swing(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            3,
            atk_id as u32,
            first_door_oid,
            1_000,
            &mut out,
        );
        {
            let st = runtime.store.lock().unwrap();
            let ch = st.character_by_id(atk_id).unwrap();
            let uneq_left = ch.items.iter().find(|i| i.id == unequipped_arrow_id).unwrap().amount;
            let eq_left = ch.items.iter().find(|i| i.id == equipped_arrow_id).unwrap().amount;
            assert_eq!(uneq_left, 5, "earlier unequipped arrow stack must remain untouched");
            assert_eq!(eq_left, 4, "equipped arrow stack must be consumed first");
        }
        assert!(extract_opcodes(&out, 3).contains(&0x1b), "expected ItemList refresh after arrow consume");
        state.sessions.get_mut(&3).unwrap().actor.as_mut().unwrap().combat.weapon_kind =
            l2_hot_combat_core::WeaponKind::Sword;
        state.sim.sieges[0].active = false;

        // Boot hydration restores former_owners from SQLite.
        {
            let mut st = runtime.store.lock().unwrap();
            st.save_castle_ownership_atomic(1, owner_clan, &[999, 888], false)
                .unwrap();
        }
        let mut fresh_rt = SiegeRuntimeState::default();
        hydrate_castle_ownership_into_runtime(&runtime.store, &mut fresh_rt);
        assert_eq!(fresh_rt.former_owners.get(&1), Some(&vec![999, 888]));

        // Mass teleporter: peace outsider rejected; owner schedules; active siege teleports ONLY owner (NOT attacker).
        let svc = runtime.world_data.castle_services.castle(1).unwrap();
        let mb = svc.mass_bounds.unwrap();
        let mx = ((mb[0] + mb[3]) * 0.5) as f32;
        let my = ((mb[1] + mb[4]) * 0.5) as f32;
        let mz = ((mb[2] + mb[5]) * 0.5) as f32;
        let _ = state.hot_world.set_position(owner_id as u32, mx, my, mz);
        let _ = state.hot_world.set_position(atk_id as u32, mx, my, mz);
        set_active_talk(&mut state, 3, 1_900_011, 7491);
        out.clear();
        mass_teleporter_bypass(&runtime, &mut state, 3, &["castle-mass-tp", "request"], &mut out);
        assert!(!state.npc_world.siege_runtime.pending_mass_teleports.contains_key(&1));

        state.sim.sieges[0].active = true;
        set_active_talk(&mut state, 1, 1_900_011, 7491);
        let now_ms = state.wall_clock.now_ms();
        out.clear();
        mass_teleporter_bypass(&runtime, &mut state, 1, &["castle-mass-tp", "request"], &mut out);
        let due_tp = state.npc_world.siege_runtime.pending_mass_teleports.get(&1).unwrap().execute_at_ms;
        state.npc_world.siege_runtime.next_tick_ms = 0;
        tick_siege_structures(&runtime.world_data, &runtime.store, &mut state, due_tp.max(now_ms + 30_000), &mut out);
        let arrival = svc.mass_arrival.unwrap();
        let expected_x = ((arrival[0] + arrival[2]) / 2) as f32;
        assert!((state.hot_world.get_entity(owner_id as u32).unwrap().x - expected_x).abs() < 2.0);
        // Attacker inside mass bounds MUST NOT be teleported!
        assert!((state.hot_world.get_entity(atk_id as u32).unwrap().x - mx).abs() < 2.0);

        // Door faction authorization: owner/defender cannot damage castle door; attacker can!
        assert_eq!(apply_damage_to_door(&mut state, owner_id as u32, first_door_oid, 500, &mut out), 0);
        assert!(apply_damage_to_door(&mut state, atk_id as u32, first_door_oid, 500, &mut out) == 500);
        // Verify AOI arrival for damaged/active-siege door emits both 0x4c and 0x4d.
        let door_snap = state.npc_world.siege_runtime.doors.get(&first_door_oid).unwrap().clone();
        out.clear();
        sync_door_aoi(&mut state, 3, door_snap.x, door_snap.y, door_snap.z, 500.0, &mut out);
        let ops = extract_opcodes(&out, 3);
        assert!(ops.contains(&0x4c) && ops.contains(&0x4d));

        // Siege skill cast-start validation: duplicate HQ rejected; defender/peace Seal rejected.
        let (hq_x, hq_y, hq_z) = (-21_500.0, 115_500.0, -2_800.0);
        let _ = state.hot_world.set_position(atk_id as u32, hq_x as f32, hq_y as f32, hq_z as f32);
        assert!(validate_siege_skill_target(&runtime.world_data, &runtime.store, &mut state, 3, HEADQUARTERS as u32, atk_id as u32).is_ok());
        let _ = place_siege_hq(&runtime.world_data, &runtime.store, &mut state, 3, 1, true, &mut out).unwrap();
        assert!(validate_siege_skill_target(&runtime.world_data, &runtime.store, &mut state, 3, HEADQUARTERS as u32, atk_id as u32).is_err());

        // Capture castle via Seal -> clears prior castle_functions row and despawns HQ!
        let _ = apply_damage_to_door(&mut state, atk_id as u32, first_door_oid, door_snap.max_hp as i32, &mut out);
        let art = state.npc_world.siege_runtime.artifacts.get(&1).unwrap()[0].clone();
        let _ = state.hot_world.set_position(atk_id as u32, art.x as f32, art.y as f32, art.z as f32);
        assert!(cast_seal_of_ruler(&runtime.store, &mut state, 3, art.object_id, true, &mut out).unwrap());
        assert!(state.npc_world.siege_runtime.hqs.is_empty());
        assert!(runtime.store.lock().unwrap().castle_function(1, CASTLE_FUNC_HP_REGEN).unwrap().is_none());
        // Peace Seal rejected!
        state.sim.sieges[0].active = false;
        assert!(validate_siege_skill_target(&runtime.world_data, &runtime.store, &mut state, 3, SEAL as u32, art.object_id).is_err());

        // Strife door damage scaling (None=100, Dusk=125, Dawn=91) via apply_damage_to_door.
        // Set winner/owners non-zero BEFORE checking period=1 to prove suppression outside Validate.
        state.sim.sieges[0].active = true;
        state.sim.sieges[0].owner_clan_id = Some(owner_clan);
        state.sim.sieges[0].registrations.push((atk_clan, "attacker".to_string()));
        if let Some(d) = state.npc_world.siege_runtime.doors.get_mut(&first_door_oid) {
            d.hp = 10_000;
            d.open = false;
        }
        state.sim.seven_signs.period = 1; // Compete -> strife=0 even with Dusk owning Strife
        state.sim.seven_signs.winner = 1;
        state.sim.seven_signs.owners[3] = 1;
        assert_eq!(apply_damage_to_door(&mut state, atk_id as u32, first_door_oid, 100, &mut out), 100);
        state.sim.seven_signs.period = 3; // Validate -> Dusk 125
        assert_eq!(apply_damage_to_door(&mut state, atk_id as u32, first_door_oid, 100, &mut out), 125);
        state.sim.seven_signs.winner = 2; // Dawn -> 91
        state.sim.seven_signs.owners[3] = 2;
        assert_eq!(apply_damage_to_door(&mut state, atk_id as u32, first_door_oid, 100, &mut out), 91);
        assert_eq!(state.npc_world.siege_runtime.doors[&first_door_oid].hp, 10_000 - 100 - 125 - 91);
    }

    #[test]
    fn consume_summon_items_split_stacks_and_failed_hq_preserves_reagents() {
        let (temp, runtime) = super::super::clan::tests::setup_clan_runtime("hq_reagent");
        let mut state = runtime.state.lock().unwrap();
        let leader = super::super::clan::tests::spawn_clan_player(
            &runtime, &mut state, 1, "headless_1", "HqLead", 50,
        );
        // Insert two split stacks of Gemstone C (2131): 150 + 149 = 299 (< 300).
        {
            let db = rusqlite::Connection::open(temp.0.join("world.sqlite")).unwrap();
            for amt in [150_i64, 149_i64] {
                db.execute(
                    "INSERT INTO items (characterId, selfId, name, amount, enchant, equipped, slot) \
                     VALUES (?1, 2131, 'Gemstone C', ?2, 0, 0, 0)",
                    rusqlite::params![leader, amt],
                )
                .unwrap();
            }
            // Also insert an equipped row that must never be consumed.
            db.execute(
                "INSERT INTO items (characterId, selfId, name, amount, enchant, equipped, slot) \
                 VALUES (?1, 2131, 'Gemstone C', 50, 0, 1, 1)",
                rusqlite::params![leader],
            )
            .unwrap();
        }
        let mut out = Vec::new();
        // Negative control: 299 unequipped total must fail without consuming anything.
        assert!(!super::super::summon::consume_summon_items(
            &runtime.world_data, &runtime.store, &mut state, 1, leader, 2131, 300, &mut out,
        ));
        let left_after_fail: i64 = runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(leader)
            .unwrap()
            .items
            .iter()
            .filter(|i| i.self_id == 2131 && !i.equipped)
            .map(|i| i.amount)
            .sum();
        assert_eq!(left_after_fail, 299, "failed reagent consumption must preserve all unequipped stacks");

        // Add 1 more unequipped -> 300 total across 3 stacks; positive control consumes exact 300.
        {
            let db = rusqlite::Connection::open(temp.0.join("world.sqlite")).unwrap();
            db.execute(
                "INSERT INTO items (characterId, selfId, name, amount, enchant, equipped, slot) \
                 VALUES (?1, 2131, 'Gemstone C', 1, 0, 0, 0)",
                rusqlite::params![leader],
            )
            .unwrap();
        }
        assert!(super::super::summon::consume_summon_items(
            &runtime.world_data, &runtime.store, &mut state, 1, leader, 2131, 300, &mut out,
        ));
        let (unequipped_left, equipped_left): (i64, i64) = {
            let st = runtime.store.lock().unwrap();
            let items = st.character_by_id(leader).unwrap().items;
            (
                items.iter().filter(|i| i.self_id == 2131 && !i.equipped).map(|i| i.amount).sum(),
                items.iter().filter(|i| i.self_id == 2131 && i.equipped).map(|i| i.amount).sum(),
            )
        };
        assert_eq!(unequipped_left, 0, "split stacks totaling 300 must be consumed cleanly");
        assert_eq!(equipped_left, 50, "equipped items must never be consumed as reagents");

        // Verify actual cast-landing tick of skill 247 (Build Headquarters) rejects invalid
        // placement BEFORE consuming reagents, preserving all 300 Gemstone C.
        {
            let db = rusqlite::Connection::open(temp.0.join("world.sqlite")).unwrap();
            db.execute(
                "INSERT INTO items (characterId, selfId, name, amount, enchant, equipped, slot) \
                 VALUES (?1, 2131, 'Gemstone C', 300, 0, 0, 0)",
                rusqlite::params![leader],
            )
            .unwrap();
        }
        let cast = super::super::skills::base_test_cast_for_siege(leader as u32, HEADQUARTERS as u32, 2131, 300);
        if let Some(s) = state.sessions.get_mut(&1) {
            s.combat.active_cast = Some(cast);
        }
        out.clear();
        super::super::skills::tick_player_skill_cast(
            &runtime.world_data, &runtime.store, &mut state, 1, leader as u32, true, 10_000, &mut out,
        );
        assert!(state.sessions[&1].combat.active_cast.is_none(), "rejected HQ cast must clear active_cast");
        let reject_opcodes = extract_opcodes(&out, 1);
        assert!(reject_opcodes.contains(&0x25), "rejected HQ cast must emit ActionFailed (0x25), got {reject_opcodes:?}");
        let left_after_rejected_hq: i64 = runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(leader)
            .unwrap()
            .items
            .iter()
            .filter(|i| i.self_id == 2131 && !i.equipped)
            .map(|i| i.amount)
            .sum();
        assert_eq!(left_after_rejected_hq, 300, "rejected HQ cast landing must not consume reagents");
    }

    #[test]
    fn base_siege_schedule_advances_missed_activates_and_finalizes() {
        let mut cfg = SimulationConfig::default();
        cfg.sieges = SiegesConfig {
            enabled: true,
            bot_sieges: false,
            interval_days: 1.0,
            registration_lead_minutes: 60.0,
            duration_minutes: 120.0,
            ..SiegesConfig::default()
        };
        let mut sim = WorldSim::new(cfg, 0);
        sim.sieges = vec![
            CastleState {
                id: 1,
                name: "Gludio".to_string(),
                starts_at: 1_000,
                ends_at: 2_000,
                active: false,
                owner_clan_id: None,
                attacker_clan_id: None,
                tax_percent: 15,
                treasury: 0,
                registrations: vec![(101, "attacker".to_string())],
                score: 0.0,
                herald_x: 0,
                herald_y: 0,
                herald_z: 0,
                interval_ms: 86_400_000,
                lead_ms: 3_600_000,
                duration_ms: 7_200_000,
                route: Some(vec![(1, 2, 3)]),
                route_requested: true,
            },
            CastleState {
                id: 2,
                name: "Dion".to_string(),
                starts_at: 10_000,
                ends_at: 20_000,
                active: false,
                owner_clan_id: None,
                attacker_clan_id: None,
                tax_percent: 15,
                treasury: 0,
                registrations: vec![(202, "attacker".to_string())],
                score: 3.0,
                herald_x: 0,
                herald_y: 0,
                herald_z: 0,
                interval_ms: 86_400_000,
                lead_ms: 3_600_000,
                duration_ms: 7_200_000,
                route: None,
                route_requested: false,
            },
        ];

        // Missed window (Gludio) advances and clears regs; Dion activates cleanly.
        let activated = tick_base_siege_start_and_missed(&mut sim, 12_000);
        assert_eq!(activated, vec![2]);
        assert!(!sim.sieges[0].active);
        assert!(sim.sieges[0].starts_at > 12_000);
        assert!(sim.sieges[0].registrations.is_empty());
        assert!(sim.sieges[0].route.is_none());
        assert!(!sim.sieges[0].route_requested);
        assert!(sim.sieges[1].active);
        assert_eq!(sim.sieges[1].score, 0.0);

        // Finalize drains both missed (1) and ended active (2) registrations.
        sim.sieges[1].attacker_clan_id = Some(202);
        sim.sieges[1].score = 7.0;
        let cleared = finalize_ended_sieges(&mut sim, 20_000);
        assert_eq!(cleared, vec![1, 2]);
        assert!(!sim.sieges[1].active);
        assert!(sim.sieges[1].attacker_clan_id.is_none());
        assert_eq!(sim.sieges[1].score, 0.0);
        assert!(sim.sieges[1].registrations.is_empty());
        assert!(sim.sieges[1].starts_at > 20_000);
        assert!(sim.cleared_siege_registrations.is_empty());
    }
}
