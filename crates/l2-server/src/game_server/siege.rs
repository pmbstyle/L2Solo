//! Castle siege herald dialog (`Siege/Herald.js`) and schedule helpers.

use l2_c4_protocol::s2c_core_responses::{encode_siege_npc_info, SiegeNpcInfo};
use l2_c4_protocol::s2c_world_responses::{
    encode_siege_attacker_list, encode_siege_attacker_list_empty, encode_siege_defender_list,
    encode_siege_defender_list_empty, encode_siege_info, encode_siege_info_empty,
    SiegeAttackerEntry, SiegeDefenderEntry, SiegeInfo,
};
use l2_siege_core::catalog_data::{CASTLE_DEFS, GLUDIO_DEF, SIEGE_NPC_TEMPLATES};
use l2_siege_core::rules::{first_window, next_start_at, settings, SiegeSettings, SiegeSettingsInput};

use crate::config::SiegesConfig;

use super::*;
pub(super) mod targets;
pub(super) mod transport;
pub(super) mod guards;
pub(super) mod weapons;
#[cfg(feature = "bots")]
mod finance;
#[cfg(feature = "bots")]
pub(super) mod field_state;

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
    #[cfg_attr(not(feature = "bots"), allow(dead_code))]
    pub herald_x: i32,
    #[cfg_attr(not(feature = "bots"), allow(dead_code))]
    pub herald_y: i32,
    #[cfg_attr(not(feature = "bots"), allow(dead_code))]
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
        #[cfg(feature = "bots")]
        finance::hydrate(sim, &st, now_ms);
        for castle in &mut sim.sieges {
            match st.load_castle_siege_time(i64::from(castle.id)) {
                Ok(Some((starts_at, ends_at))) => {
                    if starts_at > 0 && ends_at > starts_at && ends_at > now_ms {
                        castle.starts_at = starts_at;
                        castle.ends_at = ends_at;
                    }
                }
                Ok(None) => {}
                Err(err) => {
                    eprintln!(
                        "l2-server: failed to load castle siege time for castle {}: {err}",
                        castle.id
                    );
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
    pub pending_defenders: Vec<(i64, String)>,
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
    const MAX_HERALD_ATTACKERS_SHOWN: usize = 25;
    const MAX_HERALD_PENDING_SHOWN: usize = 20;
    if !view.attackers.is_empty() {
        let total = view.attackers.len();
        let shown = view
            .attackers
            .iter()
            .take(MAX_HERALD_ATTACKERS_SHOWN)
            .map(|n| escape_html(n))
            .collect::<Vec<_>>()
            .join(", ");
        let suffix = if total > MAX_HERALD_ATTACKERS_SHOWN {
            format!(", ... (+{} more)", total - MAX_HERALD_ATTACKERS_SHOWN)
        } else {
            String::new()
        };
        html.push_str(&format!("Attackers: {shown}{suffix}<br>"));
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
            let pending_total = view.pending_defenders.len();
            for (cid, cname) in view.pending_defenders.iter().take(MAX_HERALD_PENDING_SHOWN) {
                html.push_str(&format!(
                    "Pending defender: {} <a action=\"bypass -h castle-siege approve {cid}\">Approve</a> | <a action=\"bypass -h castle-siege reject {cid}\">Reject</a><br>",
                    escape_html(cname)
                ));
            }
            if pending_total > MAX_HERALD_PENDING_SHOWN {
                html.push_str(&format!(
                    "... and {} more pending defender(s).<br>",
                    pending_total - MAX_HERALD_PENDING_SHOWN
                ));
            }
        } else {
            if view.registration.is_none() {
                html.push_str(
                    "<a action=\"bypass -h castle-siege attack\">Register as attacker</a><br>",
                );
                if owner_clan.is_some() {
                    html.push_str(
                        "<a action=\"bypass -h castle-siege defend\">Request defender registration</a><br>",
                    );
                }
            } else {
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
    // Snapshot player clans from SQLite at most once per view to avoid O(N) table scans.
    let viewer_actor = state.sessions.get(&conn_id).and_then(|s| s.actor.as_ref());
    let need_db_clans = castle.as_ref().is_some_and(|c| {
        c.owner_clan_id
            .is_some_and(|id| id > 0 && super::bots::clan_name(&state.sim.living, id).is_none())
            || c.registrations.iter().any(|(id, side)| {
                (side == "attacker" || side == "defender_pending")
                    && super::bots::clan_name(&state.sim.living, *id).is_none()
            })
    }) || viewer_actor.is_some_and(|actor| {
        actor.clan_id > 0
            && super::bots::clan_leader_and_level(&state.sim.living, actor.clan_id, actor.char_id)
                .is_none()
    });
    let db_clans: HashMap<i64, crate::persistence::ClanRecord> = if need_db_clans {
        store
            .lock()
            .ok()
            .map(|st| {
                st.fetch_clans()
                    .into_iter()
                    .map(|c| (c.id, c))
                    .collect()
            })
            .unwrap_or_default()
    } else {
        HashMap::new()
    };
    let owner_name = castle.as_ref().and_then(|c| {
        c.owner_clan_id.and_then(|owner_id| {
            super::bots::clan_name(&state.sim.living, owner_id)
                .or_else(|| db_clans.get(&owner_id).map(|clan| clan.name.clone()))
        })
    });
    let mut attackers = castle
        .as_ref()
        .map(|c| {
            c.registrations
                .iter()
                .filter(|(_, side)| side == "attacker")
                .filter_map(|(id, _)| {
                    super::bots::clan_name(&state.sim.living, *id)
                        .or_else(|| db_clans.get(id).map(|clan| clan.name.clone()))
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    attackers.dedup();
    let pending_defenders = castle
        .as_ref()
        .map(|c| {
            c.registrations
                .iter()
                .filter(|(_, side)| side == "defender_pending")
                .map(|(id, _)| {
                    let name = super::bots::clan_name(&state.sim.living, *id)
                        .or_else(|| db_clans.get(id).map(|clan| clan.name.clone()))
                        .unwrap_or_else(|| format!("Clan {id}"));
                    (*id, name)
                })
                .collect::<Vec<_>>()
        })
        .unwrap_or_default();
    let (viewer_clan_id, viewer_is_leader, viewer_clan_level) = viewer_actor
        .map(|actor| {
            let clan_id = actor.clan_id;
            if let Some((is_leader, level)) =
                super::bots::clan_leader_and_level(&state.sim.living, clan_id, actor.char_id)
            {
                (clan_id, is_leader, level)
            } else if clan_id > 0 {
                db_clans
                    .get(&clan_id)
                    .map(|clan| (clan_id, clan.leader_id == actor.char_id, clan.level))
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
        pending_defenders,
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
    if let Some(info_pkt) = build_siege_info_packet(store, state, castle_id, view.viewer_clan_id, now) {
        queue_send(&mut state.sessions, conn_id, &info_pkt, outbound);
    }
    let html = render_herald_html(&cfg, castle_id, now, "", &view);
    send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
    true
}

fn clan_siege_identity(
    store: &WorldStore,
    state: &WorldState,
    clans: &HashMap<i64, crate::persistence::ClanRecord>,
    ally_cache: &mut HashMap<i64, Option<crate::persistence::AllianceRecord>>,
    char_name_cache: &mut HashMap<i64, String>,
    clan_id: i64,
) -> (String, String, i32, i32, String, String, i32) {
    let char_name = |cache: &mut HashMap<i64, String>, char_id: i64| -> String {
        if let Some(n) = cache.get(&char_id) {
            return n.clone();
        }
        let n = store
            .character_by_id(char_id)
            .map(|ch| ch.name)
            .unwrap_or_default();
        cache.insert(char_id, n.clone());
        n
    };
    if let Some(c) = clans.get(&clan_id) {
        let leader_name = char_name(char_name_cache, c.leader_id);
        let (ally_leader_name, ally_crest_id) = if c.ally_id > 0 {
            let ally = ally_cache
                .entry(c.ally_id)
                .or_insert_with(|| store.alliance_by_id(c.ally_id))
                .clone();
            match ally {
                Some(ally) => {
                    let aln = clans
                        .get(&ally.leader_clan_id)
                        .map(|lc| char_name(char_name_cache, lc.leader_id))
                        .unwrap_or_default();
                    (aln, ally.crest_id)
                }
                None => (String::new(), c.ally_crest_id),
            }
        } else {
            (String::new(), 0)
        };
        (
            c.name.clone(),
            leader_name,
            c.crest_id,
            c.ally_id as i32,
            c.ally_name.clone(),
            ally_leader_name,
            ally_crest_id,
        )
    } else if let Some(bot_name) = super::bots::clan_name(&state.sim.living, clan_id) {
        (
            bot_name,
            String::new(),
            0,
            0,
            String::new(),
            String::new(),
            0,
        )
    } else {
        (
            format!("Clan {clan_id}"),
            String::new(),
            0,
            0,
            String::new(),
            String::new(),
            0,
        )
    }
}

fn snapshot_clans(store: &WorldStore) -> HashMap<i64, crate::persistence::ClanRecord> {
    store
        .fetch_clans()
        .into_iter()
        .map(|c| (c.id, c))
        .collect()
}

fn ms_to_sec_i32(ms: i64) -> i32 {
    (ms.max(0) / 1000).min(i64::from(i32::MAX)) as i32
}

pub(super) fn build_siege_info_packet(
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    castle_id: u32,
    viewer_clan_id: i64,
    now_ms: i64,
) -> Option<Vec<u8>> {
    let castle = state.sim.sieges.iter().find(|c| c.id == castle_id)?;
    let now_sec = ms_to_sec_i32(now_ms);
    let siege_sec = ms_to_sec_i32(castle.starts_at);
    let Some(owner_id) = castle.owner_clan_id.filter(|&id| id > 0) else {
        return Some(encode_siege_info_empty(castle_id as i32, now_sec, siege_sec));
    };
    let st = store.lock().ok()?;
    let clans = snapshot_clans(&st);
    let mut ally_cache = HashMap::new();
    let mut char_cache = HashMap::new();
    let (owner_clan_name, owner_leader_name, _crest, ally_id, ally_name, _al, _ac) =
        clan_siege_identity(&st, state, &clans, &mut ally_cache, &mut char_cache, owner_id);
    let is_owner = i32::from(viewer_clan_id > 0 && viewer_clan_id == owner_id);
    Some(encode_siege_info(&SiegeInfo {
        castle_id: castle_id as i32,
        is_owner,
        owner_clan_id: owner_id as i32,
        owner_clan_name: &owner_clan_name,
        owner_leader_name: &owner_leader_name,
        ally_id,
        ally_name: &ally_name,
        now_time_sec: now_sec,
        siege_time_sec: siege_sec,
        selectable_times_sec: &[],
    }))
}

pub(super) fn build_siege_attacker_list_packet(
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    castle_id: u32,
) -> Option<Vec<u8>> {
    let castle = state.sim.sieges.iter().find(|c| c.id == castle_id)?;
    let reg_state = i32::from(!castle.active);
    let attacker_ids: Vec<i64> = castle
        .registrations
        .iter()
        .filter(|(_, side)| side == "attacker")
        .map(|(id, _)| *id)
        .collect();
    if attacker_ids.is_empty() {
        return Some(encode_siege_attacker_list_empty(
            castle_id as i32,
            reg_state,
            0,
        ));
    }
    let st = store.lock().ok()?;
    let clans = snapshot_clans(&st);
    let mut ally_cache = HashMap::new();
    let mut char_cache = HashMap::new();
    let rows: Vec<(i64, String, String, i32, i32, String, String, i32)> = attacker_ids
        .into_iter()
        .map(|id| {
            let (cname, lname, crest_id, ally_id, ally_name, ally_leader, ally_crest) =
                clan_siege_identity(&st, state, &clans, &mut ally_cache, &mut char_cache, id);
            (
                id,
                cname,
                lname,
                crest_id,
                ally_id,
                ally_name,
                ally_leader,
                ally_crest,
            )
        })
        .collect();
    let entries: Vec<SiegeAttackerEntry<'_>> = rows
        .iter()
        .map(
            |(id, cname, lname, crest_id, ally_id, ally_name, ally_leader, ally_crest)| {
                SiegeAttackerEntry {
                    clan_id: *id as i32,
                    clan_name: cname,
                    leader_name: lname,
                    crest_id: *crest_id,
                    registered_time: 0,
                    ally_id: *ally_id,
                    ally_name,
                    ally_leader_name: ally_leader,
                    ally_crest_id: *ally_crest,
                }
            },
        )
        .collect();
    let total = i32::try_from(entries.len()).unwrap_or(i32::MAX);
    Some(encode_siege_attacker_list(
        castle_id as i32,
        reg_state,
        1,
        0,
        total,
        &entries,
    ))
}

pub(super) fn build_siege_defender_list_packet(
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    castle_id: u32,
) -> Option<Vec<u8>> {
    let castle = state.sim.sieges.iter().find(|c| c.id == castle_id)?;
    let reg_state = i32::from(!castle.active);
    let mut def_ids: Vec<(i64, i32)> = Vec::new();
    if let Some(owner_id) = castle.owner_clan_id.filter(|&id| id > 0) {
        def_ids.push((owner_id, 1));
    }
    for (id, side) in &castle.registrations {
        let dtype = match side.as_str() {
            "defender" => 2,
            "defender_pending" => 3,
            _ => continue,
        };
        if !def_ids.iter().any(|(existing, _)| *existing == *id) {
            def_ids.push((*id, dtype));
        }
    }
    if def_ids.is_empty() {
        return Some(encode_siege_defender_list_empty(
            castle_id as i32,
            reg_state,
            0,
        ));
    }
    let st = store.lock().ok()?;
    let clans = snapshot_clans(&st);
    let mut ally_cache = HashMap::new();
    let mut char_cache = HashMap::new();
    let rows: Vec<(i64, String, String, i32, i32, i32, String, String, i32)> = def_ids
        .into_iter()
        .map(|(id, dtype)| {
            let (cname, lname, crest_id, ally_id, ally_name, ally_leader, ally_crest) =
                clan_siege_identity(&st, state, &clans, &mut ally_cache, &mut char_cache, id);
            (
                id,
                cname,
                lname,
                crest_id,
                dtype,
                ally_id,
                ally_name,
                ally_leader,
                ally_crest,
            )
        })
        .collect();
    let entries: Vec<SiegeDefenderEntry<'_>> = rows
        .iter()
        .map(
            |(id, cname, lname, crest_id, dtype, ally_id, ally_name, ally_leader, ally_crest)| {
                SiegeDefenderEntry {
                    clan_id: *id as i32,
                    clan_name: cname,
                    leader_name: lname,
                    crest_id: *crest_id,
                    registered_time: 0,
                    defender_type: *dtype,
                    ally_id: *ally_id,
                    ally_name,
                    ally_leader_name: ally_leader,
                    ally_crest_id: *ally_crest,
                }
            },
        )
        .collect();
    let total = i32::try_from(entries.len()).unwrap_or(i32::MAX);
    Some(encode_siege_defender_list(
        castle_id as i32,
        reg_state,
        1,
        0,
        total,
        &entries,
    ))
}

/// Broadcasts viewer-dependent `RelationChanged` (`0xce`) for online players affected
/// by siege activation, end, or ownership capture across `castle_ids` and `extra_clan_ids`.
pub(super) fn broadcast_siege_relations_for_clans(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    castle_ids: &[u32],
    extra_clan_ids: &[i64],
    outbound: &mut Vec<OutboundCmd>,
) {
    let mut clan_ids: HashSet<i64> = extra_clan_ids
        .iter()
        .copied()
        .filter(|&id| id > 0)
        .collect();
    for castle in &state.sim.sieges {
        if !castle_ids.contains(&castle.id) {
            continue;
        }
        if let Some(oid) = castle.owner_clan_id.filter(|&id| id > 0) {
            clan_ids.insert(oid);
        }
        for &(cid, _) in &castle.registrations {
            if cid > 0 {
                clan_ids.insert(cid);
            }
        }
    }
    let zones: Vec<&'static l2_siege_core::catalog_data::ZoneAreaDef> = castle_ids
        .iter()
        .filter_map(|&cid| battlefield_for_castle(cid))
        .collect();
    let targets: Vec<(u64, i64)> = state
        .sessions
        .iter()
        .filter_map(|(&conn_id, session)| {
            if session.phase != ConnPhase::InWorld || session.known_actors.is_empty() {
                return None;
            }
            let actor = session.actor.as_ref()?;
            let matches_clan = actor.clan_id > 0 && clan_ids.contains(&actor.clan_id);
            let in_zone = !zones.is_empty()
                && state.hot_world.get_entity(actor.char_id as u32).is_some_and(|snap| {
                    let (x, y, z) = (f64::from(snap.x), f64::from(snap.y), f64::from(snap.z));
                    zones.iter().any(|zone| zone_contains(zone, x, y, z))
                });
            (matches_clan || in_zone).then_some((conn_id, actor.clan_id))
        })
        .collect();
    if targets.is_empty() {
        return;
    }
    let leader_map: HashMap<i64, Option<i64>> = {
        let Ok(st) = store.lock() else {
            eprintln!("l2-server: store lock poisoned during siege RelationChanged broadcast");
            return;
        };
        targets
            .iter()
            .filter_map(|&(_, cid)| (cid > 0).then_some(cid))
            .collect::<HashSet<_>>()
            .into_iter()
            .map(|cid| (cid, st.clan_by_id(cid).map(|c| c.leader_id)))
            .collect()
    };
    for (conn_id, clan_id) in targets {
        let leader_id = leader_map.get(&clan_id).copied().flatten();
        super::clan::broadcast_relation_changed_for(state, conn_id, clan_id, leader_id, outbound);
    }
}

fn apply_siege_registration_action(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    castle_id: u32,
    action: &str,
    target_clan_id: i64,
    now: i64,
) -> Result<String, String> {
    let view = build_view(&runtime.store, state, castle_id, conn_id);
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
        return Err(match leader_check.code {
            Some("level_too_low") => {
                "Your clan must be at least level 4 to register for this siege."
            }
            _ => "You must be a clan leader to register for this siege.",
        }
        .to_string());
    }
    let Some(index) = state.sim.sieges.iter().position(|c| c.id == castle_id) else {
        return Err("Castle not found.".to_string());
    };
    let owner_clan_id = state.sim.sieges[index].owner_clan_id.filter(|&id| id > 0);
    let owns_another_castle = state
        .sim
        .sieges
        .iter()
        .any(|c| c.id != castle_id && c.owner_clan_id == Some(view.viewer_clan_id));
    let allied_with_owner: bool = if action == "attack" {
        match owner_clan_id {
            Some(oid) if oid != view.viewer_clan_id => {
                let viewer_is_bot =
                    super::bots::clan_name(&state.sim.living, view.viewer_clan_id).is_some();
                let owner_is_bot = super::bots::clan_name(&state.sim.living, oid).is_some();
                let st = runtime
                    .store
                    .lock()
                    .map_err(|_| "Server store unavailable.".to_string())?;
                let viewer_ally = match st.clan_by_id(view.viewer_clan_id) {
                    Some(c) => c.ally_id,
                    None if viewer_is_bot => 0,
                    None => return Err("Clan data unavailable.".to_string()),
                };
                let owner_ally = match st.clan_by_id(oid) {
                    Some(c) => c.ally_id,
                    None if owner_is_bot => 0,
                    None => return Err("Owner clan data unavailable.".to_string()),
                };
                viewer_ally > 0 && viewer_ally == owner_ally
            }
            _ => false,
        }
    } else {
        false
    };
    let castle = &mut state.sim.sieges[index];
    let core_action = if action == "reject" { "approve" } else { action };
    let reg_check = l2_siege_core::rules::check_siege_registration(
        true,
        true,
        view.viewer_clan_level,
        castle.active,
        now,
        castle.starts_at,
        castle.lead_ms,
        owns_another_castle,
        core_action,
        owner_clan_id.is_some(),
        owner_clan_id == Some(view.viewer_clan_id),
    );
    let attacker_count = castle
        .registrations
        .iter()
        .filter(|(_, s)| s == "attacker")
        .count();
    let defender_count = castle
        .registrations
        .iter()
        .filter(|(_, s)| s == "defender")
        .count();
    let already_registered = castle
        .registrations
        .iter()
        .any(|(id, _)| *id == view.viewer_clan_id);
    let limit_action = if action == "reject" { "cancel" } else { action };
    let limit_check = l2_siege_core::rules::check_siege_registration_limits(
        limit_action,
        attacker_count,
        defender_count,
        allied_with_owner,
    );
    if !reg_check.ok {
        return Err(match reg_check.code {
            Some("level_too_low") => "Your clan must be at least level 4 to register for this siege.",
            Some("siege_active") => "Registration is closed during an active siege.",
            Some("registration_closed") => "Siege registration is closed.",
            Some("owns_another_castle") => "A clan owning another castle cannot register as an attacker.",
            Some("no_player_owner") => "Defender registration requires a player-owned castle.",
            Some("not_owner") => "Only the castle owner may approve defenders.",
            _ => "Siege registration request rejected.",
        }
        .to_string());
    }
    if matches!(action, "attack" | "defend") && owner_clan_id == Some(view.viewer_clan_id) {
        return Err("The castle owner clan is automatically a defender.".to_string());
    }
    if matches!(action, "attack" | "defend") && already_registered {
        return Err("Your clan is already registered for this siege.".to_string());
    }
    if let Err(code) = limit_check {
        return Err(match code {
            "allied_with_owner" => "Clans allied with the castle owner cannot register as attackers.",
            "attacker_limit_reached" => "Attacker registration limit (256) has been reached.",
            "defender_limit_reached" => "Defender registration limit (255) has been reached.",
            _ => "Siege registration limit reached.",
        }
        .to_string());
    }
    let persist_regs = |next_regs: &[(i64, String)]| -> Result<(), String> {
        let mut st = runtime
            .store
            .lock()
            .map_err(|_| "Server store unavailable.".to_string())?;
        st.save_castle_siege_registrations(i64::from(castle_id), next_regs)
            .map_err(|err| {
                eprintln!("l2-server: failed to save siege registrations for castle {castle_id}: {err}");
                "Failed to save siege registration.".to_string()
            })
    };
    match action {
        "attack" => {
            let mut next_regs = castle.registrations.clone();
            next_regs.push((view.viewer_clan_id, "attacker".to_string()));
            persist_regs(&next_regs)?;
            castle.registrations = next_regs;
            Ok(String::new())
        }
        "defend" => {
            let pending_count = castle
                .registrations
                .iter()
                .filter(|(_, s)| s == "defender_pending")
                .count();
            if pending_count >= l2_siege_core::rules::MAX_SIEGE_DEFENDERS {
                return Err("Pending defender queue limit (255) has been reached.".to_string());
            }
            let mut next_regs = castle.registrations.clone();
            next_regs.push((view.viewer_clan_id, "defender_pending".to_string()));
            persist_regs(&next_regs)?;
            castle.registrations = next_regs;
            Ok("Defender registration requested (awaiting owner approval).".to_string())
        }
        "approve" => {
            let mut next_regs = castle.registrations.clone();
            let Some(entry) = next_regs
                .iter_mut()
                .find(|(id, side)| *id == target_clan_id && side == "defender_pending")
            else {
                return Err("No pending defender request found for that clan.".to_string());
            };
            entry.1 = "defender".to_string();
            persist_regs(&next_regs)?;
            castle.registrations = next_regs;
            Ok(format!("Approved defender clan {target_clan_id}."))
        }
        "reject" => {
            let mut next_regs = castle.registrations.clone();
            let prev_len = next_regs.len();
            next_regs.retain(|(id, side)| {
                !(*id == target_clan_id && side == "defender_pending")
            });
            if next_regs.len() == prev_len {
                return Err("No pending defender request found for that clan.".to_string());
            }
            persist_regs(&next_regs)?;
            castle.registrations = next_regs;
            Ok(format!("Rejected defender clan {target_clan_id}."))
        }
        "cancel" => {
            let mut next_regs = castle.registrations.clone();
            let prev_len = next_regs.len();
            next_regs.retain(|(id, _)| *id != view.viewer_clan_id);
            if next_regs.len() == prev_len {
                return Err("Your clan is not registered for this siege.".to_string());
            }
            persist_regs(&next_regs)?;
            castle.registrations = next_regs;
            Ok(String::new())
        }
        _ => Err("Unknown siege action.".to_string()),
    }
}

fn actor_ready_for_siege_wire(state: &WorldState, conn_id: u64) -> bool {
    state.sessions.get(&conn_id).is_some_and(|s| {
        s.phase == ConnPhase::InWorld
            && s.active_trade.is_none()
            && !s.in_rift
            && s.actor.as_ref().is_some_and(|a| {
                a.private_store_type == 0
                    && state
                        .hot_world
                        .get_entity(a.char_id as u32)
                        .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0)
            })
    })
}

impl GameRuntime {
    /// Handles `RequestCastleSiegeInfo` (`0xa1`): replies `SiegeInfo` (`0xc9`).
    pub(super) fn on_request_castle_siege_info(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        castle_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let Some(viewer_clan_id) = state
            .sessions
            .get(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
            .and_then(|s| s.actor.as_ref().map(|a| a.clan_id))
        else {
            return;
        };
        let Ok(cid) = u32::try_from(castle_id) else {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        match build_siege_info_packet(&self.store, state, cid, viewer_clan_id, state.epoch_now_ms())
        {
            Some(pkt) => queue_send(&mut state.sessions, conn_id, &pkt, outbound),
            None => queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound),
        }
    }

    /// Handles `RequestCastleSiegeAttackerList` (`0xa2`): replies `SiegeAttackerList` (`0xca`).
    pub(super) fn on_request_castle_siege_attacker_list(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        castle_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if !state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.phase == ConnPhase::InWorld && s.actor.is_some())
        {
            return;
        }
        let Ok(cid) = u32::try_from(castle_id) else {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        match build_siege_attacker_list_packet(&self.store, state, cid) {
            Some(pkt) => queue_send(&mut state.sessions, conn_id, &pkt, outbound),
            None => queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound),
        }
    }

    /// Handles `RequestCastleSiegeDefenderList` (`0xa3`): replies `SiegeDefenderList` (`0xcb`).
    pub(super) fn on_request_castle_siege_defender_list(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        castle_id: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if !state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.phase == ConnPhase::InWorld && s.actor.is_some())
        {
            return;
        }
        let Ok(cid) = u32::try_from(castle_id) else {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        match build_siege_defender_list_packet(&self.store, state, cid) {
            Some(pkt) => queue_send(&mut state.sessions, conn_id, &pkt, outbound),
            None => queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound),
        }
    }

    /// Handles `RequestJoinCastleSiege` (`0xa4`): registers or cancels attacker/defender
    /// siege participation using the shared herald validation and persistence rules.
    pub(super) fn on_request_join_castle_siege(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        castle_id: i32,
        is_attacker: i32,
        is_joining: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if !actor_ready_for_siege_wire(state, conn_id) {
            if state
                .sessions
                .get(&conn_id)
                .is_some_and(|s| s.phase == ConnPhase::InWorld)
            {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            }
            return;
        }
        let Ok(cid) = u32::try_from(castle_id) else {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        if !state.sim.config.sieges.enabled
            || !(0..=1).contains(&is_attacker)
            || !(0..=1).contains(&is_joining)
        {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
        let prev_side = if is_joining == 0 {
            let viewer_clan = state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.actor.as_ref().map(|a| a.clan_id))
                .unwrap_or(0);
            state
                .sim
                .sieges
                .iter()
                .find(|c| c.id == cid)
                .and_then(|c| {
                    c.registrations
                        .iter()
                        .find(|(id, _)| *id == viewer_clan)
                        .map(|(_, side)| side == "attacker")
                })
        } else {
            None
        };
        let action = if is_joining == 0 {
            "cancel"
        } else if is_attacker == 1 {
            "attack"
        } else {
            "defend"
        };
        match apply_siege_registration_action(
            self,
            state,
            conn_id,
            cid,
            action,
            0,
            state.epoch_now_ms(),
        ) {
            Ok(_) => {
                let show_attackers = prev_side.unwrap_or(is_attacker == 1);
                let pkt = if show_attackers {
                    build_siege_attacker_list_packet(&self.store, state, cid)
                } else {
                    build_siege_defender_list_packet(&self.store, state, cid)
                };
                if let Some(pkt) = pkt {
                    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
                }
            }
            Err(_) => {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            }
        }
    }

    /// Handles `RequestConfirmCastleSiegeWaitingList` (`0xa5`): castle owner approves or
    /// rejects a pending defender clan and receives the refreshed `SiegeDefenderList` (`0xcb`).
    pub(super) fn on_request_confirm_castle_siege_waiting_list(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        castle_id: i32,
        clan_id: i32,
        ok: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if !actor_ready_for_siege_wire(state, conn_id) {
            if state
                .sessions
                .get(&conn_id)
                .is_some_and(|s| s.phase == ConnPhase::InWorld)
            {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            }
            return;
        }
        let Ok(cid) = u32::try_from(castle_id) else {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        if !state.sim.config.sieges.enabled || clan_id <= 0 || !(0..=1).contains(&ok) {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
        let action = if ok == 1 { "approve" } else { "reject" };
        match apply_siege_registration_action(
            self,
            state,
            conn_id,
            cid,
            action,
            i64::from(clan_id),
            state.epoch_now_ms(),
        ) {
            Ok(_) => {
                if let Some(pkt) = build_siege_defender_list_packet(&self.store, state, cid) {
                    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
                }
            }
            Err(_) => {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            }
        }
    }

    /// Handles `RequestSetCastleSiegeTime` (`0xa6`): lets the owning clan leader update
    /// the upcoming siege start time while registration is still open (min `max(lead_ms, 24h)`,
    /// max 14 days ahead), persists `startsAt`/`endsAt` inside `castle_sieges.state`, and
    /// replies `SiegeInfo` (`0xc9`). On DB write failure, leaves in-memory state unchanged and
    /// replies `ActionFailed` (`0x25`).
    pub(super) fn on_request_set_castle_siege_time(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        castle_id: i32,
        time_sec: i32,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        if !actor_ready_for_siege_wire(state, conn_id) {
            if state
                .sessions
                .get(&conn_id)
                .is_some_and(|s| s.phase == ConnPhase::InWorld)
            {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            }
            return;
        }
        let Ok(cid) = u32::try_from(castle_id) else {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        };
        if !state.sim.config.sieges.enabled || time_sec <= 0 {
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
        let now_ms = state.epoch_now_ms();
        let new_start_ms = i64::from(time_sec).saturating_mul(1_000);
        const MIN_SCHEDULE_AHEAD_MS: i64 = 86_400 * 1_000;
        const MAX_SCHEDULE_AHEAD_MS: i64 = 14 * 86_400 * 1_000;
        let view = build_view(&self.store, state, cid, conn_id);
        let new_end_ms = {
            let Some(castle) = state.sim.sieges.iter().find(|c| c.id == cid) else {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            };
            let min_ahead = castle.lead_ms.max(MIN_SCHEDULE_AHEAD_MS);
            let current_reg_open = now_ms < castle.starts_at.saturating_sub(castle.lead_ms);
            if view.viewer_clan_id <= 0
                || !view.viewer_is_leader
                || castle.owner_clan_id != Some(view.viewer_clan_id)
                || castle.active
                || !current_reg_open
                || new_start_ms < now_ms.saturating_add(min_ahead)
                || new_start_ms > now_ms.saturating_add(MAX_SCHEDULE_AHEAD_MS)
            {
                queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
                return;
            }
            new_start_ms.saturating_add(castle.duration_ms.max(1))
        };
        let saved = match self.store.lock() {
            Ok(mut st) => st.save_castle_siege_time(i64::from(cid), new_start_ms, new_end_ms),
            Err(_) => Err(std::io::Error::new(
                std::io::ErrorKind::Other,
                "store lock poisoned",
            )),
        };
        if let Err(err) = saved {
            eprintln!("l2-server: failed to persist siege time for castle {cid}: {err}");
            queue_send(&mut state.sessions, conn_id, &encode_action_failed(), outbound);
            return;
        }
        if let Some(castle) = state.sim.sieges.iter_mut().find(|c| c.id == cid) {
            castle.starts_at = new_start_ms;
            castle.ends_at = new_end_ms;
            castle.route = None;
            castle.route_requested = false;
        }
        if let Some(pkt) = build_siege_info_packet(&self.store, state, cid, view.viewer_clan_id, now_ms) {
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        }
    }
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
    let ready = check_actor_ready_for_castle_service(state, conn_id, |self_id| {
        herald_castle_id(self_id).is_some()
    });
    let (_char_id, _clan_id, npc_obj) = match ready {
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
    let Some(npc_self) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.active_npc_talk.as_ref().map(|t| t.self_id))
    else {
        return;
    };
    let Some(castle_id) = herald_castle_id(npc_self) else {
        return;
    };
    let now = state.epoch_now_ms();
    let action = parts.get(1).copied().unwrap_or("status");
    let mut message = String::new();
    match action {
        "status" => {}
        "attack" | "defend" | "cancel" | "approve" | "reject" => {
            let target_clan_id = parts
                .get(2)
                .and_then(|s| s.parse::<i64>().ok())
                .unwrap_or(0);
            match apply_siege_registration_action(
                runtime,
                state,
                conn_id,
                castle_id,
                action,
                target_clan_id,
                now,
            ) {
                Ok(msg) => message = msg,
                Err(err) => message = err,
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

/// Nearest town ejection coordinates for `banish_outsiders` at each C4 castle (`1..=7`).
fn castle_town_eject_coords(castle_id: u32) -> (i32, i32, i32) {
    match castle_id {
        1 => (-14_393, 123_671, -3_144),  // Gludio
        2 => (19_025, 145_245, -3_107),   // Dion
        3 => (81_749, 149_171, -3_464),   // Giran
        4 => (82_992, 53_171, -1_496),    // Oren
        5 => (147_450, 28_081, -2_294),   // Aden
        6 => (111_386, 219_413, -3_544),  // Innadril (Heine)
        7 => (147_728, -56_331, -2_776),  // Goddard
        _ => (81_749, 149_171, -3_464),
    }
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

/// Hydrates persisted battle-scoped `formerOwners`, `originalOwner`, and `battleEndsAt` from
/// `castle_sieges.state` into `SiegeRuntimeState` on boot so mid-siege restarts preserve capture
/// side-flips while expired rows (`now_ms >= battleEndsAt`) are discarded and cleared in SQLite.
pub(super) fn hydrate_castle_ownership_into_runtime(
    store: &Arc<Mutex<WorldStore>>,
    siege_runtime: &mut SiegeRuntimeState,
    now_ms: i64,
) {
    let mut expired_ids = Vec::new();
    match store.lock() {
        Ok(mut st) => {
            let rows = match st.load_castle_ownership() {
                Ok(r) => r,
                Err(err) => {
                    eprintln!("l2-server: failed to hydrate castle former_owners: {err}");
                    return;
                }
            };
            for row in rows {
                let Ok(cid) = u32::try_from(row.castle_id) else {
                    continue;
                };
                let orig = row
                    .original_owner
                    .filter(|&id| id > 0)
                    .or_else(|| row.former_owners.first().copied().filter(|&id| id > 0));
                let has_battle_owners = !row.former_owners.is_empty() || orig.is_some();
                if !has_battle_owners {
                    if row.battle_ends_at.is_some() {
                        expired_ids.push(row.castle_id);
                    }
                    continue;
                }
                if row.battle_ends_at.is_some_and(|ends_at| now_ms >= ends_at) {
                    expired_ids.push(row.castle_id);
                    continue;
                }
                if !row.former_owners.is_empty() {
                    siege_runtime.former_owners.insert(cid, row.former_owners);
                }
                if let Some(orig_id) = orig {
                    siege_runtime.original_owners.insert(cid, orig_id);
                }
                if let Some(ends_at) = row.battle_ends_at {
                    siege_runtime.battle_ends_at.insert(cid, ends_at);
                }
            }
            for castle_id in expired_ids {
                if let Err(err) = st.clear_castle_battle_owners(castle_id) {
                    eprintln!(
                        "l2-server: failed to clear expired battle owners for castle {castle_id}: {err}"
                    );
                }
            }
        }
        Err(_) => {
            eprintln!("l2-server: store lock poisoned while hydrating castle former_owners");
        }
    }
}

/// Reconciles hydrated battle-scoped owners against the initialized siege schedule on boot:
/// clears `former_owners`, `original_owners`, and `battle_ends_at` in both memory and SQLite
/// for any castle booting in peacetime (`!castle.active`), any unknown castle id, or any
/// `battleEndsAt` that has expired or does not match the active castle's `ends_at`.
pub(super) fn reconcile_boot_battle_owners(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: i64,
) {
    let mut candidate_ids: HashSet<u32> = HashSet::new();
    candidate_ids.extend(state.npc_world.siege_runtime.former_owners.keys().copied());
    candidate_ids.extend(state.npc_world.siege_runtime.original_owners.keys().copied());
    candidate_ids.extend(state.npc_world.siege_runtime.battle_ends_at.keys().copied());
    if candidate_ids.is_empty() {
        return;
    }
    let stale_ids: Vec<u32> = candidate_ids
        .into_iter()
        .filter(|&cid| {
            let keep = state
                .sim
                .sieges
                .iter()
                .find(|c| c.id == cid)
                .is_some_and(|castle| {
                    if !castle.active {
                        return false;
                    }
                    match state
                        .npc_world
                        .siege_runtime
                        .battle_ends_at
                        .get(&cid)
                        .copied()
                    {
                        Some(ends_at) => now_ms < ends_at && ends_at == castle.ends_at,
                        // Legacy row persisted before battleEndsAt existed: keep only when
                        // the castle boots directly into an active siege.
                        None => true,
                    }
                });
            !keep
        })
        .collect();
    if stale_ids.is_empty() {
        return;
    }
    for &cid in &stale_ids {
        state.npc_world.siege_runtime.former_owners.remove(&cid);
        state.npc_world.siege_runtime.original_owners.remove(&cid);
        state.npc_world.siege_runtime.battle_ends_at.remove(&cid);
    }
    if let Ok(mut st) = store.lock() {
        for cid in stale_ids {
            if let Err(err) = st.clear_castle_battle_owners(i64::from(cid)) {
                eprintln!(
                    "l2-server: failed to clear stale boot battle owners for castle {cid}: {err}"
                );
            }
        }
    } else {
        eprintln!("l2-server: store lock poisoned while clearing stale boot battle owners");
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
    let point = l2_siege_core::profiles_data::Point3 {
        loc_x: x,
        loc_y: y,
        loc_z: z,
    };
    l2_siege_core::rules::contains_area_slice(point, *bounds, &[])
}

/// `Siege/Rules.contains(coords, zone)`: zero-allocation delegation to `l2_siege_core::rules`.
pub(super) fn zone_contains(
    zone: &l2_siege_core::catalog_data::ZoneAreaDef,
    x: f64,
    y: f64,
    z: f64,
) -> bool {
    let point = l2_siege_core::profiles_data::Point3 {
        loc_x: x,
        loc_y: y,
        loc_z: z,
    };
    if !zone.areas.is_empty() {
        return l2_siege_core::rules::contains_areas_slice(point, zone.areas);
    }
    l2_siege_core::rules::contains_area_slice(point, zone.bounds, zone.points)
}

/// `Siege/Rules.side`: delegates to `l2_siege_core::rules::side` with live
/// `original_owners` and `former_owners` from `SiegeRuntimeState`.
pub(super) fn siege_side(
    castle: &CastleState,
    runtime: &SiegeRuntimeState,
    clan_id: i64,
) -> Option<SiegeFaction> {
    let clan = i32::try_from(clan_id).ok()?;
    let owner = castle
        .owner_clan_id
        .and_then(|id| i32::try_from(id).ok())
        .unwrap_or(0);
    let original_owner = if castle.active {
        runtime
            .original_owners
            .get(&castle.id)
            .copied()
            .or(castle.owner_clan_id)
    } else {
        castle.owner_clan_id
    }
    .and_then(|id| i32::try_from(id).ok())
    .unwrap_or(0);
    let is_former_owner = castle.active
        && runtime
            .former_owners
            .get(&castle.id)
            .is_some_and(|list| list.contains(&clan_id));
    let reg = castle
        .registrations
        .iter()
        .find(|(registered, _)| *registered == clan_id)
        .map(|(_, side)| side.as_str());
    match l2_siege_core::rules::side(owner, clan, reg, castle.active, original_owner, is_former_owner) {
        Some(l2_siege_core::rules::SiegeSide::Defender) => Some(SiegeFaction::Defender),
        Some(l2_siege_core::rules::SiegeSide::Attacker) => Some(SiegeFaction::Attacker),
        None => None,
    }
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
        let Some(faction) = siege_side(castle, &state.npc_world.siege_runtime, clan_id) else {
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
use l2_c4_protocol::game_responses::{encode_action_failed, encode_delete_ob, encode_ride};
use l2_clan_core::lifecycle::{
    CLAN_PRIV_CS_DISMISS, CLAN_PRIV_CS_OPEN_DOOR, CLAN_PRIV_CS_OTHER_RIGHTS,
};
use l2_economy_verified::siege_mass_teleporter_delay_ms;
use l2_hot_world_core::{EntitySpec, FLAG_ALIVE, FLAG_NPC, FLAG_SIEGE_GUARD};
use l2_siege_core::catalog_data::{CatalogArtifactDef, CatalogDoorDef, CatalogTowerDef};
use l2_siege_core::rules::{
    castle_door_repair_cost, castle_door_upgrade_spec, check_hq_placement, check_seal_of_ruler,
    check_seal_of_ruler_within, check_wyvern_mount, evaluate_artifact_capture,
    evaluate_siege_guard_respawn, scale_siege_door_hp, siege_hq_max_hp, ADVANCED_HEADQUARTERS,
    HEADQUARTERS, SEAL, SEAL_OF_RULER_EFFECTIVE_RANGE, SEAL_OF_RULER_MAX_DISTANCE,
    SIEGE_HQ_NPC_ID, SIEGE_SUMMONS, WYVERN_MOUNT_CRYSTAL_COUNT, WYVERN_MOUNT_CRYSTAL_ID,
    WYVERN_NPC_ID,
};
use l2_siege_core::tax::{
    castle_tax_schedule, compute_castle_tax_report, tax_limit_pct, ADEN_CASTLE_ID, MAX_ADENA,
    ResidenceReporterSplit,
};

use crate::data_loader::{CastleServiceDef, LoadedWorldData, NpcTemplate};
use crate::persistence::{CastleFunctionRenewalOutcome, CastleFunctionRow, WorldStore};

use super::npc_world::NpcInstance;

pub(super) const INITIAL_CASTLE_DOOR_OBJECT_ID: u32 = 500_000;
const MAX_CASTLE_DOOR_OBJECT_ID: u32 = 599_999;
pub(super) const LIFE_CONTROL_TOWER_NPC_ID: u32 = 12314;
const LIFE_CONTROL_TOWER_DEAD_NPC_ID: u32 = 12315;
const FLAME_CONTROL_TOWER_DEAD_NPC_ID: u32 = 12343;
const CONTROL_TOWER_MAX_HP: f64 = 250_000.0;
const SIEGE_UNIT_KIND_HQ: i32 = 1;
const SIEGE_UNIT_KIND_CONTROL_TOWER: i32 = 2;
const SIEGE_UNIT_KIND_HOLY_ARTIFACT: i32 = 3;
const SIEGE_HQ_COLLISION_RADIUS: f64 = 10.0;
const SIEGE_HQ_COLLISION_HEIGHT: f64 = 80.0;
const CONTROL_TOWER_COLLISION_RADIUS: f64 = 7.0;
const CONTROL_TOWER_COLLISION_HEIGHT: f64 = 35.0;
const SIEGE_STRUCTURE_TICK_INTERVAL_MS: u64 = 1_000;

pub(super) use l2_siege_core::rules::{
    CASTLE_FUNC_HP_REGEN, CASTLE_FUNC_MP_REGEN, CASTLE_FUNC_SUPPORT, CASTLE_FUNC_TELEPORT,
};
use l2_siege_core::rules::{castle_function_lease_ms, CASTLE_FUNC_EXP_RESTORE};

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
    #[cfg_attr(not(feature = "bots"), allow(dead_code))]
    pub tower_id: u32,
    #[cfg_attr(not(test), allow(dead_code))]
    pub object_id: u32,
    pub castle_id: u32,
    pub is_life_tower: bool,
    pub alive: bool,
}

/// Runtime state for an attacking clan's Siege HQ flag (`12024`).
#[derive(Clone, Debug)]
pub(super) struct SiegeHqState {
    #[cfg(feature = "bots")]
    pub hit_at: Option<i64>,
    #[cfg(feature = "bots")]
    pub fallen_at: Option<i64>,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub alive: bool,
    pub clan_name: String,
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
    #[cfg(feature = "bots")]
    pub slot: i64,
    pub castle_id: u32,
    pub npc_id: u32,
    pub x: f64,
    pub y: f64,
    pub z: f64,
    pub head: i32,
    pub respawn_sec: u64,
    /// Object of the life crystal closest to this guard's original post.
    pub life_tower: Option<u32>,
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
    #[cfg(feature = "bots")]
    finance: finance::Finance,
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
    pub original_owners: HashMap<u32, i64>,
    pub owner_ally_ids: HashMap<u32, i64>,
    pub battle_ends_at: HashMap<u32, i64>,
    pub initialized_castles: HashMap<u32, bool>,
    pub active_castles: HashSet<u32>,
    pub pending_mass_teleports: HashMap<u32, PendingMassTeleport>,
    /// Active siege golems/cannons (`i_register_siege_golem`): `summon_object_id -> (castle_id, clan_id)`.
    pub registered_siege_golems: HashMap<u32, (u32, i64)>,
    /// Control tower OIDs killed since the last tick, awaiting dead-state `0x8c` broadcast.
    pub pending_dead_tower_broadcasts: Vec<u32>,
    pub next_tick_ms: u64,
}

impl Default for SiegeRuntimeState {
    fn default() -> Self {
        Self {
            #[cfg(feature = "bots")]
            finance: finance::Finance::default(),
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
            original_owners: HashMap::new(),
            owner_ally_ids: HashMap::new(),
            battle_ends_at: HashMap::new(),
            initialized_castles: HashMap::new(),
            active_castles: HashSet::new(),
            pending_mass_teleports: HashMap::new(),
            registered_siege_golems: HashMap::new(),
            pending_dead_tower_broadcasts: Vec::new(),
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

pub(super) fn castle_artifacts_def(castle_id: u32) -> &'static [CatalogArtifactDef] {
    if GLUDIO_DEF.id == castle_id {
        return &[GLUDIO_DEF.artifact];
    }
    CASTLE_DEFS
        .iter()
        .find(|c| c.id == castle_id)
        .map(|c| c.artifacts)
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

pub(super) fn castle_grounds_zone(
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
    // Innadril and Goddard guards live in the siege supplement. A generic
    // structure has tower HP and no run speed, so never substitute it for one.
    if let Some(mut cloned) = SIEGE_NPC_TEMPLATES.iter().find(|def| def.self_id == npc_id)
        .map(crate::data_loader::castle_npc_template)
        .or_else(|| world_data.npc_templates.get(&npc_id).map(|base| (**base).clone()))
    {
        if attackable {
            cloned.kind = "Monster".to_string();
        }
        if let Some(hp) = override_hp {
            if hp > 0.0 && (npc_id == SIEGE_HQ_NPC_ID || cloned.max_hp < hp) {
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
        passive_abnormal_mods: Default::default(),
    })
}

/// Returns `true` when siege guard `guard_npc_id` may engage `target_id`.
/// Fail-closed: castle guards only engage registered attackers (and their
/// summons) during an active siege on their own castle, never attacking the
/// castle owner, registered defenders, owner-allied clans, or neutrals.
pub(super) fn siege_guard_can_attack_target(
    state: &WorldState,
    guard_npc_id: u32,
    target_id: u32,
) -> bool {
    let Some(&guard_idx) = state
        .npc_world
        .siege_runtime
        .guard_by_object_id
        .get(&guard_npc_id)
    else {
        return false;
    };
    let Some(guard) = state.npc_world.siege_runtime.guards.get(guard_idx) else {
        return false;
    };
    let Some(castle) = state.sim.sieges.iter().find(|c| c.id == guard.castle_id) else {
        return false;
    };
    if !castle.active {
        return false;
    }
    let owner_char_id = state
        .npc_world
        .summons
        .get(&target_id)
        .map(|s| s.owner_char_id)
        .unwrap_or_else(|| i64::from(target_id));
    let Some(&conn_id) = state.char_to_conn.get(&owner_char_id) else {
        return false;
    };
    let Some(actor) = state.sessions.get(&conn_id).and_then(|s| s.actor.as_ref()) else {
        return false;
    };
    let target_clan_id = actor.clan_id;
    if target_clan_id == 0 {
        return false;
    }
    if let Some(owner_clan_id) = castle.owner_clan_id {
        if target_clan_id == owner_clan_id {
            return false;
        }
        if actor.clan_ally_id != 0 {
            let owner_ally_id = state
                .npc_world
                .siege_runtime
                .owner_ally_ids
                .get(&castle.id)
                .copied()
                .filter(|&id| id != 0)
                .or_else(|| {
                    state.sessions.values().find_map(|s| {
                        let a = s.actor.as_ref()?;
                        (a.clan_id == owner_clan_id && a.clan_ally_id != 0)
                            .then_some(a.clan_ally_id)
                    })
                });
            if owner_ally_id == Some(actor.clan_ally_id) {
                return false;
            }
        }
    }
    siege_side(castle, &state.npc_world.siege_runtime, target_clan_id)
        == Some(SiegeFaction::Attacker)
}

fn build_siege_guard_template_and_blueprint(
    world_data: &LoadedWorldData,
    npc_id: u32,
) -> (Arc<NpcTemplate>, Option<Arc<npc_world::SpawnBlueprint>>, f32, u32) {
    let siege_def = SIEGE_NPC_TEMPLATES.iter().find(|t| t.self_id == npc_id);
    let tmpl = if world_data.npc_templates.contains_key(&npc_id) {
        build_structure_template(world_data, npc_id, "Siege Guard", true, None)
    } else if let Some(def) = siege_def {
        Arc::new(crate::data_loader::npc_template_from_siege_def(def))
    } else {
        build_structure_template(world_data, npc_id, "Siege Guard", true, None)
    };
    let aggro_radius = world_data
        .npc_aggro_ranges
        .get(&npc_id)
        .copied()
        .or_else(|| {
            siege_def
                .map(|d| d.aggro_radius)
                .filter(|r| r.is_finite() && (0.0..=f64::from(f32::MAX)).contains(r))
                .map(|r| r as f32)
        })
        .unwrap_or(0.0);
    let (clan_name, help_radius) = world_data
        .npc_clans
        .get(&npc_id)
        .filter(|c| !c.clan_name.is_empty())
        .map(|c| (c.clan_name.as_str(), c.help_radius))
        .or_else(|| siege_def.map(|d| (d.clan_name, f64::from(d.help_radius))))
        .unwrap_or(("", 0.0));
    let blueprint = if siege_def.is_some() || !clan_name.is_empty() || aggro_radius > 0.0 {
        Some(Arc::new(npc_world::SpawnBlueprint {
            template: Arc::clone(&tmpl),
            fixed_coord: None,
            bounds: Arc::from([]),
            respawn_sec: 0,
            bias_sec: 0,
            period: crate::data_loader::SpawnPeriod::Always,
            aggro_radius,
            clan_name: Arc::from(clan_name),
            help_radius,
            has_spoils: false,
        }))
    } else {
        None
    };
    let extra_flags = FLAG_SIEGE_GUARD
        | if tmpl.hostile && aggro_radius > 0.0 {
            l2_hot_world_core::FLAG_HOSTILE
        } else {
            0
        };
    (tmpl, blueprint, aggro_radius, extra_flags)
}

#[allow(clippy::too_many_arguments)]
fn spawn_siege_entity(
    state: &mut WorldState,
    template: Arc<NpcTemplate>,
    x: f64,
    y: f64,
    z: f64,
    head: i32,
    extra_flags: u32,
    aggro_radius: f32,
    blueprint: Option<Arc<npc_world::SpawnBlueprint>>,
) -> u32 {
    let oid = state.npc_world.allocate_id();
    let max_hp = template.max_hp.max(1.0) as f32;
    let max_mp = template.max_mp.max(0.0) as f32;
    let guard = extra_flags & FLAG_SIEGE_GUARD != 0;
    let awake = if guard { state.now_ms().saturating_add(10_000) } else { 0 };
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
        move_speed: if guard { template.run_spd as f32 } else { 0.0 },
        aggro_radius,
        aggro_eligible_at_ms: awake,
        lod_tier: 0,
    });
    state.aoi_grid.upsert(oid, x, y);
    state.npc_world.npcs.insert(
        oid,
        NpcInstance {
            id: oid,
            template,
            blueprint,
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

/// Registers all catalog doors for `castle_id` into `siege_runtime` and `aoi_grid`
/// (idempotent via `door_by_catalog_id`), so castle doors are visible and unlockable
/// outside active siege windows without spawning towers or siege guards.
pub(super) fn ensure_castle_doors(state: &mut WorldState, castle_id: u32) {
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
}

/// Ensures doors, control towers, and holy artifacts are materialized for `castle_id`.
/// Materializes all catalog castle doors for `castle_id` into runtime state and
/// `aoi_grid` so peacetime `DoorInfo` (0x4c), chamberlain open/close toggles, and
/// geodata door barriers stay synchronized even outside active sieges.
pub(super) fn hydrate_castle_doors_for_castle(
    door_hp_scale: f64,
    siege_runtime: &mut SiegeRuntimeState,
    aoi_grid: &mut SpatialGrid2D,
    castle_id: u32,
) {
    for def in castle_doors_def(castle_id) {
        if siege_runtime.door_by_catalog_id.contains_key(&def.id) {
            continue;
        }
        let scaled_hp = scale_siege_door_hp(def.hp, door_hp_scale);
        let oid = siege_runtime.allocate_door_object_id();
        aoi_grid.upsert(oid, def.position.loc_x, def.position.loc_y);
        siege_runtime.door_by_catalog_id.insert(def.id, oid);
        siege_runtime.doors.insert(
            oid,
            CastleDoorState {
                object_id: oid,
                castle_id,
                door_id: def.id,
                group: def.group,
                x: def.position.loc_x,
                y: def.position.loc_y,
                z: def.position.loc_z,
                hp: scaled_hp,
                max_hp: scaled_hp,
                open: def.default_open,
                default_open: def.default_open,
                invulnerable: def.invulnerable,
                p_def: def.p_def,
            },
        );
    }
}

/// Spawns any C4 castle siege Herald absent from `spawns.json` (Innadril `12601`,
/// Goddard `12792`) using its canonical `SIEGE_NPC_TEMPLATES` definition (idempotent).
pub(super) fn hydrate_missing_castle_heralds(
    world_data: &LoadedWorldData,
    npc_world: &mut NpcWorld,
    hot_world: &mut HotWorldEngine,
    aoi_grid: &mut SpatialGrid2D,
) {
    let mut heralds: Vec<l2_siege_core::catalog_data::NpcRefDef> = vec![GLUDIO_DEF.herald];
    heralds.extend(CASTLE_DEFS.iter().map(|c| c.herald));
    for h in heralds {
        if npc_world.npcs.values().any(|n| n.template.self_id == h.npc_id) {
            continue;
        }
        let Some(def) = SIEGE_NPC_TEMPLATES.iter().find(|t| t.self_id == h.npc_id) else {
            continue;
        };
        let tmpl = if let Some(existing) = world_data.npc_templates.get(&h.npc_id) {
            Arc::clone(existing)
        } else {
            Arc::new(NpcTemplate {
                self_id: def.self_id,
                display_id: None,
                kind: def.kind.to_string(),
                name: def.name.to_string(),
                title: def.title.to_string(),
                level: def.level.max(1),
                hostile: def.hostile,
                raid_boss: false,
                base_str: def.str_stat,
                base_dex: def.dex_stat,
                base_con: def.con_stat,
                base_int: def.int_stat,
                base_wit: def.wit_stat,
                base_men: def.men_stat,
                p_atk: def.p_atk,
                p_atk_rnd: def.p_atk_rnd,
                p_def: def.p_def,
                m_atk: def.m_atk,
                m_def: def.m_def,
                accur: def.accur,
                evasion: 0.0,
                crit: 4.0,
                atk_spd: f64_to_i32(def.atk_spd.round().max(1.0)),
                cast_spd: f64_to_i32(def.cast_spd.round().max(1.0)),
                atk_radius: f64_to_i32(def.atk_radius.round().max(0.0)),
                walk_spd: f64_to_i32(def.walk.round().max(0.0)),
                run_spd: f64_to_i32(def.run.round().max(0.0)),
                max_hp: def.max_hp.max(1.0),
                max_mp: def.max_mp.max(0.0),
                rev_hp: def.rev_hp,
                rev_mp: def.rev_mp,
                corpse_time_ms: u64::from(u32::try_from(f64_to_i32(def.corpse_time.round().max(0.0))).unwrap_or(0)),
                radius: def.collision_radius,
                size: def.collision_size,
                weapon: def.weapon.max(0),
                shield: def.shield.max(0),
                armor: 0,
                reuse_time: def.reuse_time,
                exp: def.exp.max(0.0),
                sp: i64::from(f64_to_i32(def.sp.round().max(0.0))),
                strong_type_max_hp_mul: 1.0,
                strong_type_skill_ids: Vec::new(),
                race: "human".to_string(),
                undead: false,
                passive_damage_modifiers: Default::default(),
                passive_abnormal_mods: Default::default(),
            })
        };
        let oid = npc_world.allocate_id();
        #[allow(clippy::cast_possible_truncation)]
        let (max_hp, max_mp, hx, hy, hz) = (
            tmpl.max_hp.max(1.0) as f32,
            tmpl.max_mp.max(0.0) as f32,
            h.position.loc_x as f32,
            h.position.loc_y as f32,
            h.position.loc_z as f32,
        );
        let _ = hot_world.upsert_entity(EntitySpec {
            entity_id: oid,
            flags: FLAG_NPC | FLAG_ALIVE,
            hp: max_hp,
            max_hp,
            mp: max_mp,
            max_mp,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: hx,
            y: hy,
            z: hz,
            move_speed: 0.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        aoi_grid.upsert(oid, h.position.loc_x, h.position.loc_y);
        npc_world.npcs.insert(
            oid,
            NpcInstance {
                id: oid,
                template: tmpl,
                blueprint: None,
                head: h.position.head,
                dead: false,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: f64_to_i32(h.position.loc_x),
                home_y: f64_to_i32(h.position.loc_y),
                home_z: f64_to_i32(h.position.loc_z),
            },
        );
    }
}

/// Hydrates doors for all 7 castles at server startup (idempotent).
#[cfg(test)]
pub(super) fn hydrate_all_castle_doors(
    door_hp_scale: f64,
    siege_runtime: &mut SiegeRuntimeState,
    aoi_grid: &mut SpatialGrid2D,
) {
    for idx in 0..super::geodata::SIEGE_CASTLE_COUNT {
        if let Ok(castle_id) = u32::try_from(idx + 1) {
            hydrate_castle_doors_for_castle(door_hp_scale, siege_runtime, aoi_grid, castle_id);
        }
    }
}

fn spawn_castle_towers(world_data: &LoadedWorldData, state: &mut WorldState, castle_id: u32) {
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
            0, 0.0, None,
        );
        state.npc_world.siege_runtime.towers.insert(
            oid,
            CastleTowerState {
                tower_id: def.id,
                object_id: oid,
                castle_id,
                is_life_tower,
                alive: true,
            },
        );
    }
}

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

    hydrate_castle_doors_for_castle(
        state.sim.config.sieges.door_hp_scale,
        &mut state.npc_world.siege_runtime,
        &mut state.aoi_grid,
        castle_id,
    );

    spawn_castle_towers(world_data, state, castle_id);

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
            0.0,
            None,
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
    sync_castle_door_geodata_mask(state, castle_id);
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
        let respawn_sec = row[6].max(0) as u64;
        let life_tower = guards::nearest_life_tower(state, castle_id, x, y, z);
        let (tmpl, blueprint, aggro_radius, extra_flags) =
            build_siege_guard_template_and_blueprint(world_data, npc_id);
        let oid = spawn_siege_entity(state, tmpl, x, y, z, head, extra_flags, aggro_radius, blueprint);
        let idx = state.npc_world.siege_runtime.guards.len();
        state.npc_world.siege_runtime.guards.push(SiegeGuardEntry {
            #[cfg(feature = "bots")]
            slot: row[0],
            castle_id,
            npc_id,
            x,
            y,
            z,
            head,
            respawn_sec,
            life_tower,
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

/// Returns world coordinates `(x, y, z, radius)` for a castle door object id.
pub(super) fn castle_door_target(state: &WorldState, object_id: u32) -> Option<(f64, f64, f64, f64)> {
    let door = state.npc_world.siege_runtime.doors.get(&object_id)?;
    if !l2_skills_core::lifecycle::validate_unlock_target(true, door.is_destroyed(), door.open) {
        return None;
    }
    Some((door.x, door.y, door.z, 60.0))
}

/// Returns `(x, y, z, radius, is_destroyed, is_invulnerable)` for any live castle door.
pub(super) fn castle_door_attack_target(
    state: &WorldState,
    object_id: u32,
) -> Option<(f64, f64, f64, f64, bool, bool)> {
    let door = state.npc_world.siege_runtime.doors.get(&object_id)?;
    Some((door.x, door.y, door.z, 60.0, door.is_destroyed(), door.invulnerable))
}

/// Attempts to open a closed, intact castle door via `Unlock` (skill 27).
/// Returns `None` if the door is missing, destroyed, or already open;
/// `Some(true)` on successful unlock; `Some(false)` on failed roll.
pub(super) fn try_unlock_door(
    state: &mut WorldState,
    object_id: u32,
    chance_pct: f64,
    outbound: &mut Vec<OutboundCmd>,
) -> Option<bool> {
    let roll = state.npc_world.rng.next_f64() * 100.0;
    let updated = {
        let door = state.npc_world.siege_runtime.doors.get_mut(&object_id)?;
        if !l2_skills_core::lifecycle::validate_unlock_target(true, door.is_destroyed(), door.open) {
            return None;
        }
        if !l2_skills_core::lifecycle::unlock_door_succeeds(chance_pct, roll) {
            return Some(false);
        }
        door.open = true;
        door.clone()
    };
    sync_castle_door_geodata_mask(state, updated.castle_id);
    broadcast_door_status(state, &updated, None, outbound);
    Some(true)
}

pub(super) fn castle_door_geodata_mask(siege_runtime: &SiegeRuntimeState, castle_id: u32) -> i32 {
    let mut mask = 0i32;
    for (bit, def) in castle_doors_def(castle_id).iter().enumerate() {
        if bit >= 31 {
            break;
        }
        let open = siege_runtime
            .door_by_catalog_id
            .get(&def.id)
            .and_then(|oid| siege_runtime.doors.get(oid))
            .map(|d| d.open || d.is_destroyed())
            .unwrap_or(def.default_open);
        if !open {
            mask |= 1i32 << bit;
        }
    }
    mask
}

/// Materializes all castle doors at server boot so doors appear (`DoorInfo 0x4c`),
/// block geodata movement/LOS, and respond to peacetime Chamberlain toggles before
/// any siege window activates (towers, artifacts, and guards still spawn on siege start).
pub(super) fn hydrate_castle_doors(
    door_hp_scale: f64,
    aoi_grid: &mut super::SpatialGrid2D,
    siege_runtime: &mut SiegeRuntimeState,
    geodata: &mut super::geodata::NativeGeodata,
) {
    let castle_ids = std::iter::once(GLUDIO_DEF.id).chain(CASTLE_DEFS.iter().map(|c| c.id));
    for castle_id in castle_ids {
        hydrate_castle_doors_for_castle(door_hp_scale, siege_runtime, aoi_grid, castle_id);
        let mask = castle_door_geodata_mask(siege_runtime, castle_id);
        geodata.set_siege_mask(castle_id, mask);
    }
}

/// Applies persisted `castle_door_upgrades` HP multipliers onto already-hydrated doors
/// so server restarts preserve paid gate reinforcements.
pub(super) fn apply_persisted_door_upgrades(
    store: &Arc<Mutex<WorldStore>>,
    door_hp_scale: f64,
    siege_runtime: &mut SiegeRuntimeState,
) {
    let Ok(st) = store.lock() else {
        return;
    };
    let castle_ids = std::iter::once(GLUDIO_DEF.id).chain(CASTLE_DEFS.iter().map(|c| c.id));
    for castle_id in castle_ids {
        let upgrades = match st.fetch_castle_door_upgrades(i64::from(castle_id)) {
            Ok(map) => map,
            Err(err) => {
                eprintln!("siege fetch_castle_door_upgrades error (castle {castle_id}): {err}");
                continue;
            }
        };
        if upgrades.is_empty() {
            continue;
        }
        for def in castle_doors_def(castle_id) {
            let Some(&mult) = upgrades.get(&def.id) else {
                continue;
            };
            if let Some(&oid) = siege_runtime.door_by_catalog_id.get(&def.id) {
                if let Some(door) = siege_runtime.doors.get_mut(&oid) {
                    let upgraded = scale_siege_door_hp(def.hp, door_hp_scale).saturating_mul(mult);
                    if upgraded > door.max_hp {
                        door.max_hp = upgraded;
                        door.hp = upgraded;
                    }
                }
            }
        }
    }
}

pub(super) fn sync_castle_door_geodata_mask(state: &mut WorldState, castle_id: u32) {
    let mask = castle_door_geodata_mask(&state.npc_world.siege_runtime, castle_id);
    state.geodata.set_siege_mask(castle_id, mask);
}

/// Broadcasts `DoorStatusUpdate` (0x4d) to every viewer who knows `door.object_id`
/// plus optional `extra_player_id`.
fn broadcast_door_status(
    state: &mut WorldState,
    door: &CastleDoorState,
    extra_player_id: Option<u32>,
    outbound: &mut Vec<OutboundCmd>,
) {
    sync_castle_door_geodata_mask(state, door.castle_id);
    let attackable = is_castle_siege_active(state, door.castle_id)
        && !door.open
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

fn despawn_castle_guards(state: &mut WorldState, castle_id: u32, outbound: &mut Vec<OutboundCmd>) {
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
}

fn retire_winners_hq(
    state: &mut WorldState,
    castle_id: u32,
    clan_id: i64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let rt = &mut state.npc_world.siege_runtime;
    let key = (castle_id, clan_id);
    rt.hqs.remove(&key);
    if let Some(id) = rt.hq_by_object_id.iter().find_map(|(&id, &k)| (k == key).then_some(id)) {
        rt.hq_by_object_id.remove(&id);
        despawn_siege_entity(state, id, outbound);
    }
}

fn despawn_towers(state: &mut WorldState, castle_id: u32, outbound: &mut Vec<OutboundCmd>) {
    let tower_oids: Vec<u32> = state
        .npc_world
        .siege_runtime
        .towers
        .iter()
        .filter(|(_, t)| t.castle_id == castle_id)
        .map(|(&oid, _)| oid)
        .collect();
    for oid in &tower_oids {
        state.npc_world.siege_runtime.towers.remove(oid);
        despawn_siege_entity(state, *oid, outbound);
    }
    if !tower_oids.is_empty() {
        state
            .npc_world
            .siege_runtime
            .pending_dead_tower_broadcasts
            .retain(|oid| !tower_oids.contains(oid));
    }
}

fn cleanup_castle_on_siege_end(
    store: &Arc<Mutex<WorldStore>>,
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

    despawn_castle_guards(state, castle_id, outbound);

    // Despawn old towers & artifacts so the next siege spawns fresh alive instances.
    despawn_towers(state, castle_id, outbound);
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
        .original_owners
        .remove(&castle_id);
    state
        .npc_world
        .siege_runtime
        .former_owners
        .remove(&castle_id);
    state
        .npc_world
        .siege_runtime
        .battle_ends_at
        .remove(&castle_id);
    if let Ok(mut st) = store.lock() {
        if let Err(err) = st.clear_castle_battle_owners(i64::from(castle_id)) {
            eprintln!(
                "l2-server: failed to clear battle owners for castle {castle_id}: {err}"
            );
        }
    } else {
        eprintln!("l2-server: store lock poisoned while clearing battle owners for castle {castle_id}");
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
    pos.is_some_and(|(x, y, z)| {
        matches!(
            active_siege_participant(state, clan_id, x, y, z),
            Some((cid, SiegeFaction::Attacker)) if cid == castle_id
        )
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
        .is_some_and(|c| matches!(siege_side(c, &state.npc_world.siege_runtime, clan_id), Some(SiegeFaction::Defender)))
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
        let pkt = encode_door_info(door.object_id as i32, door.door_id as i32);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        if let Some(s) = state.sessions.get_mut(&conn_id) {
            s.known_doors.insert(door.object_id);
        }
        let siege_active = is_castle_siege_active(state, door.castle_id);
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
        && !door.open
        && !door.invulnerable
        && !door.is_destroyed()
        && door.group != "wall"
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
        && !door.open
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
    apply_damage_to_door_with_pre_attack(
        state,
        attacker_id,
        door_object_id,
        damage,
        None,
        outbound,
    )
}

pub(super) fn apply_damage_to_door_with_pre_attack(
    state: &mut WorldState,
    attacker_id: u32,
    door_object_id: u32,
    damage: i32,
    pre_attack: Option<(u32, u32, &[u8])>,
    outbound: &mut Vec<OutboundCmd>,
) -> i32 {
    if damage <= 0 {
        return 0;
    }
    let Some(door) = state.npc_world.siege_runtime.doors.get(&door_object_id) else {
        return 0;
    };
    let registered = is_registered_siege_golem_for_door(state, attacker_id, door_object_id);
    if state.npc_world.siege_runtime.registered_siege_golems.contains_key(&attacker_id)
        && !siege_golem_registration_valid(state, attacker_id)
    {
        unregister_siege_golem(state, attacker_id);
        return 0;
    }
    if !registered && !targets::may_break_door(state, attacker_id, door) {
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
    if updated.0 > 0 {
        super::combat::emit_pre_attack(state, pre_attack, outbound);
    }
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
        if tower.alive {
            tower.alive = false;
            state
                .npc_world
                .siege_runtime
                .pending_dead_tower_broadcasts
                .push(npc_object_id);
        }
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
            #[cfg(feature = "bots")]
            { hq.fallen_at = Some(state.sim.epoch_origin_ms.saturating_add(now_ms as i64)); }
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
            guard.respawn_at_ms = if guard.respawn_sec == 0 {
                u64::MAX
            } else {
                now_ms.saturating_add(guard.respawn_sec.saturating_mul(1_000))
            };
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

/// Returns `true` when `npc_object_id` is a stationary non-retaliating siege
/// structure (Siege HQ flag, Control Tower, or Holy Artifact).
pub(super) fn is_passive_siege_structure(state: &WorldState, npc_object_id: u32) -> bool {
    state
        .npc_world
        .siege_runtime
        .hq_by_object_id
        .contains_key(&npc_object_id)
        || state
            .npc_world
            .siege_runtime
            .towers
            .contains_key(&npc_object_id)
        || state
            .npc_world
            .siege_runtime
            .artifact_by_object_id
            .contains_key(&npc_object_id)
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

/// Bot actors have a C4 entity and a real clan, but no player session.
/// Both entry paths re-resolve leadership and clan at cast start and landing.
#[derive(Clone, Copy)]
pub(super) enum SiegeCaster {
    Player(u64),
    #[cfg(feature = "bots")]
    Bot(u32),
}

impl SiegeCaster {
    fn authority(
        self,
        store: &Arc<Mutex<WorldStore>>,
        state: &WorldState,
    ) -> Option<(u32, i64, bool, i32)> {
        match self {
            Self::Player(conn) => actor_clan_leader_level(store, state, conn),
            #[cfg(feature = "bots")]
            Self::Bot(id) => {
                let clan = siege_bot_clan(state, id)?;
                let (leader, level) =
                    super::bots::clan_leader_and_level(&state.sim.living, clan, i64::from(id))?;
                Some((id, clan, leader, level))
            }
        }
    }

    fn sees(self, state: &WorldState, target: u32) -> bool {
        match self {
            Self::Player(conn) => state
                .sessions
                .get(&conn)
                .is_some_and(|s| s.known_npcs.contains(&target)),
            #[cfg(feature = "bots")]
            Self::Bot(_) => state
                .npc_world
                .siege_runtime
                .artifact_by_object_id
                .contains_key(&target),
        }
    }
}

fn siege_bot_clan(state: &WorldState, id: u32) -> Option<i64> {
    #[cfg(feature = "bots")]
    if state.sim.config.sieges.bot_sieges && super::bots::is_bot_id(state, id) {
        let l = &state.sim.living;
        let b = l.bots.get(*l.by_id.get(&i64::from(id))?)?;
        if b.activity == "siege" && !b.dead && b.hp > 0. && b.clan_id > 0 {
            return Some(b.clan_id);
        }
    }
    #[cfg(not(feature = "bots"))]
    let _ = (state, id);
    None
}

/// Returns `(has_castle, has_clan_hall)` for the actor on `conn_id` (`op_home`).
pub(super) fn actor_home_ownership(
    store: &Arc<Mutex<WorldStore>>,
    state: &WorldState,
    conn_id: u64,
) -> (bool, bool) {
    let clan_id = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .map(|a| a.clan_id)
        .unwrap_or(0);
    if clan_id <= 0 {
        return (false, false);
    }
    let has_castle = state
        .sim
        .sieges
        .iter()
        .any(|c| c.owner_clan_id == Some(clan_id));
    let has_clan_hall = match store.lock() {
        Ok(st) => super::clan_hall::clan_hall_id_for_clan(&st, clan_id) > 0,
        Err(err) => {
            eprintln!("l2-server: actor_home_ownership store lock poisoned: {err}");
            false
        }
    };
    (has_castle, has_clan_hall)
}

/// Validates `can_summon_siege_golem`: caster belongs to an attacking clan on
/// an active siege, stands in that castle's battlefield, and is outside the
/// castle residence interior.
pub(super) fn can_summon_siege_golem(state: &WorldState, char_id: i64) -> bool {
    let Some(&conn_id) = state.char_to_conn.get(&char_id) else {
        return false;
    };
    let Some(actor) = state.sessions.get(&conn_id).and_then(|s| s.actor.as_ref()) else {
        return false;
    };
    if actor.clan_id <= 0 {
        return false;
    }
    let Ok(player_id) = u32::try_from(char_id) else {
        return false;
    };
    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return false;
    };
    let (px, py, pz) = (f64::from(psnap.x), f64::from(psnap.y), f64::from(psnap.z));
    let Some((castle_id, SiegeFaction::Attacker)) =
        active_siege_participant(state, actor.clan_id, px, py, pz)
    else {
        return false;
    };
    let in_battlefield =
        battlefield_for_castle(castle_id).is_some_and(|z| zone_contains(z, px, py, pz));
    let in_residence =
        castle_grounds_zone(castle_id).is_some_and(|z| zone_contains(z, px, py, pz));
    in_battlefield && !in_residence
}

/// Registers a summoned siege golem or wild hog cannon (`i_register_siege_golem`,
/// skills `13`/`299`) with the active castle siege so door-damage checks honor
/// its attacking clan ownership.
pub(super) fn register_siege_golem(
    state: &mut WorldState,
    summon_object_id: u32,
    owner_char_id: i64,
    skill_id: u32,
) -> bool {
    if !l2_skills_core::lifecycle::is_siege_golem_summon_skill(skill_id) {
        return false;
    }
    let Some(&conn_id) = state.char_to_conn.get(&owner_char_id) else {
        return false;
    };
    let Some(actor) = state.sessions.get(&conn_id).and_then(|s| s.actor.as_ref()) else {
        return false;
    };
    let clan_id = actor.clan_id;
    let Ok(owner_u32) = u32::try_from(owner_char_id) else {
        return false;
    };
    let Some(psnap) = state.hot_world.get_entity(owner_u32) else {
        return false;
    };
    let (px, py, pz) = (f64::from(psnap.x), f64::from(psnap.y), f64::from(psnap.z));
    let Some((castle_id, SiegeFaction::Attacker)) =
        active_siege_participant(state, clan_id, px, py, pz)
    else {
        return false;
    };
    state
        .npc_world
        .siege_runtime
        .registered_siege_golems
        .insert(summon_object_id, (castle_id, clan_id));
    true
}

/// Returns the defense (`p_def`) of a live castle door.
pub(super) fn door_p_def(state: &WorldState, door_object_id: u32) -> Option<i32> {
    state
        .npc_world
        .siege_runtime
        .doors
        .get(&door_object_id)
        .map(|d| d.p_def)
}

/// Returns `true` when `attacker_clan` may currently attack `door_object_id`
/// during an active siege (checks active siege, intact non-invulnerable door,
/// and attacker clan status).
pub(super) fn is_castle_door_attackable_by_clan(
    state: &WorldState,
    door_object_id: u32,
    attacker_clan: i64,
    attacker_pos: Option<(f64, f64, f64)>,
) -> bool {
    let Some(door) = state.npc_world.siege_runtime.doors.get(&door_object_id) else {
        return false;
    };
    is_castle_siege_active(state, door.castle_id)
        && !door.is_destroyed()
        && !door.invulnerable
        && is_castle_attacker(state, door.castle_id, attacker_clan, attacker_pos)
}

/// Returns `true` when `summon_object_id`'s siege golem registration itself is
/// still valid: the castle siege is active and the owner's live clan still
/// matches the registered attacking clan (independent of any target door's state).
pub(super) fn siege_golem_registration_valid(
    state: &WorldState,
    summon_object_id: u32,
) -> bool {
    let Some(&(reg_castle, reg_clan)) = state
        .npc_world
        .siege_runtime
        .registered_siege_golems
        .get(&summon_object_id)
    else {
        return false;
    };
    if !is_castle_siege_active(state, reg_castle) {
        return false;
    }
    let live_clan = state
        .npc_world
        .summons
        .get(&summon_object_id)
        .and_then(|s| state.char_to_conn.get(&s.owner_char_id))
        .and_then(|conn| state.sessions.get(conn))
        .and_then(|sess| sess.actor.as_ref().map(|a| a.clan_id));
    if live_clan != Some(reg_clan) {
        return false;
    }
    // A registered engine can precede its hot snapshot. In that window
    // recheck the owner in the field, never just the clan registration.
    let pos = state.hot_world.get_entity(summon_object_id)
        .or_else(|| {
            let owner = state.npc_world.summons.get(&summon_object_id)?.owner_char_id;
            state.hot_world.get_entity(u32::try_from(owner).ok()?)
        })
        .map(|s| (f64::from(s.x), f64::from(s.y), f64::from(s.z)));
    is_castle_attacker(state, reg_castle, reg_clan, pos)
}

/// Returns `true` when `summon_object_id` is a registered siege golem/cannon
/// whose owner's live clan is still an active attacker on `door_object_id`'s castle.
pub(super) fn is_registered_siege_golem_for_door(
    state: &WorldState,
    summon_object_id: u32,
    door_object_id: u32,
) -> bool {
    if !siege_golem_registration_valid(state, summon_object_id) {
        return false;
    }
    let Some(&(reg_castle, _)) = state
        .npc_world
        .siege_runtime
        .registered_siege_golems
        .get(&summon_object_id)
    else {
        return false;
    };
    let Some(door) = state.npc_world.siege_runtime.doors.get(&door_object_id) else {
        return false;
    };
    door.castle_id == reg_castle && !door.is_destroyed() && !door.invulnerable
}

/// Removes a siege golem registration on death, unsummon, or despawn.
pub(super) fn unregister_siege_golem(state: &mut WorldState, summon_object_id: u32) {
    state
        .npc_world
        .siege_runtime
        .registered_siege_golems
        .remove(&summon_object_id);
}

#[cfg(test)]
pub(super) fn is_registered_siege_golem(state: &WorldState, summon_object_id: u32) -> bool {
    state
        .npc_world
        .siege_runtime
        .registered_siege_golems
        .contains_key(&summon_object_id)
}

/// Canonical Siege HQ attackability check: returns `Some(allowed)` when
/// `npc_object_id` is a registered Siege HQ (matching `SiegeNpcInfo` `0x8c`),
/// and `None` for non-HQ NPCs so callers preserve normal template rules.
pub(super) fn siege_hq_attackable_by_clan(
    state: &WorldState,
    npc_object_id: u32,
    attacker_clan_id: i64,
) -> Option<bool> {
    let &(castle_id, owner_clan_id) = state
        .npc_world
        .siege_runtime
        .hq_by_object_id
        .get(&npc_object_id)?;
    let snap = state.hot_world.get_entity(npc_object_id);
    let hq = state
        .npc_world
        .siege_runtime
        .hqs
        .get(&(castle_id, owner_clan_id));
    let alive =
        snap.is_some_and(|s| (s.flags & FLAG_ALIVE) != 0) && hq.is_some_and(|h| h.alive);
    Some(alive && attacker_clan_id > 0 && attacker_clan_id != owner_clan_id)
}

/// Resolves the effective clan ID of a player, summon/pet (via owner), or bot.
/// Regular NPCs and unknown entities resolve to `0`.
pub(super) fn attacker_clan_id_for_entity(state: &WorldState, attacker_id: u32) -> i64 {
    let owner_id = state
        .npc_world
        .summons
        .get(&attacker_id)
        .map(|s| s.owner_char_id)
        .unwrap_or_else(|| i64::from(attacker_id));
    if let Some(&conn_id) = state.char_to_conn.get(&owner_id) {
        return state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref().map(|a| a.clan_id))
            .unwrap_or(0);
    }
    super::bots::bot_clan_id(&state.sim.living, owner_id).unwrap_or(0)
}

/// Returns whether `npc_object_id` may be attacked by `attacker_clan_id`:
/// Siege HQs use [`siege_hq_attackable_by_clan`] (clanless, owning clan, and
/// dead HQ refused); non-HQ NPCs preserve `template_attackable`.
pub(super) fn is_npc_attackable_by_clan(
    state: &WorldState,
    npc_object_id: u32,
    attacker_clan_id: i64,
    template_attackable: bool,
) -> bool {
    siege_hq_attackable_by_clan(state, npc_object_id, attacker_clan_id)
        .unwrap_or(template_attackable)
}

/// Resolves `attacker_id`'s effective clan ID only when `npc_object_id` is a
/// registered Siege HQ; non-HQ NPCs return `template_attackable` directly.
pub(super) fn is_npc_attackable_by_actor(
    state: &WorldState,
    npc_object_id: u32,
    attacker_id: u32,
    template_attackable: bool,
) -> bool {
    if !state
        .npc_world
        .siege_runtime
        .hq_by_object_id
        .contains_key(&npc_object_id)
    {
        return template_attackable;
    }
    let attacker_clan_id = attacker_clan_id_for_entity(state, attacker_id);
    is_npc_attackable_by_clan(state, npc_object_id, attacker_clan_id, template_attackable)
}

/// Builds a `SiegeNpcInfo` (`0x8c`, `cddSdddddffffdddd`) packet for a Siege HQ,
/// Life/Flame Control Tower, or Holy Artifact. Returns `None` for regular NPCs/guards,
/// which continue to use `NpcInfo` (`0x16`).
pub(super) fn build_siege_npc_info_packet(
    state: &WorldState,
    oid: u32,
    viewer_clan_id: i64,
    viewer_pos: (f64, f64, f64),
) -> Option<Vec<u8>> {
    let npc = state.npc_world.npcs.get(&oid)?;
    let snap = state.hot_world.get_entity(oid)?;
    let x = f64_to_i32(f64::from(snap.x));
    let y = f64_to_i32(f64::from(snap.y));
    let z = f64_to_i32(f64::from(snap.z));
    let max_hp = f64::from(snap.max_hp).round().clamp(0.0, i32::MAX as f64) as i32;
    let cur_hp = f64::from(snap.hp).round().clamp(0.0, i32::MAX as f64) as i32;

    if let Some(&(castle_id, owner_clan_id)) =
        state.npc_world.siege_runtime.hq_by_object_id.get(&oid)
    {
        let hq = state
            .npc_world
            .siege_runtime
            .hqs
            .get(&(castle_id, owner_clan_id));
        let clan_name = hq.map_or("", |h| h.clan_name.as_str());
        let is_attackable =
            i32::from(siege_hq_attackable_by_clan(state, oid, viewer_clan_id).unwrap_or(false));
        return Some(encode_siege_npc_info(&SiegeNpcInfo {
            object_id: oid as i32,
            npc_id: npc.template.disp_self_id(),
            name: clan_name,
            is_attackable,
            x,
            y,
            z,
            heading: 0,
            move_speed_mult: 1.0,
            attack_speed_mult: 1.0,
            collision_radius: SIEGE_HQ_COLLISION_RADIUS,
            collision_height: SIEGE_HQ_COLLISION_HEIGHT,
            max_hp,
            cur_hp,
            unit_kind: SIEGE_UNIT_KIND_HQ,
            show_name: 0,
        }));
    }

    if let Some(tower) = state.npc_world.siege_runtime.towers.get(&oid) {
        let npc_id = if tower.alive {
            npc.template.disp_self_id()
        } else if tower.is_life_tower {
            (LIFE_CONTROL_TOWER_DEAD_NPC_ID as i32).wrapping_add(1_000_000)
        } else {
            (FLAME_CONTROL_TOWER_DEAD_NPC_ID as i32).wrapping_add(1_000_000)
        };
        let tower_cur_hp = if tower.alive { cur_hp } else { 0 };
        let is_attackable = i32::from(
            tower.alive
                && is_castle_siege_active(state, tower.castle_id)
                && !is_castle_defender_or_owner(
                    state,
                    tower.castle_id,
                    viewer_clan_id,
                    Some(viewer_pos),
                ),
        );
        return Some(encode_siege_npc_info(&SiegeNpcInfo {
            object_id: oid as i32,
            npc_id,
            name: "",
            is_attackable,
            x,
            y,
            z,
            heading: 0,
            move_speed_mult: 1.0,
            attack_speed_mult: 1.0,
            collision_radius: CONTROL_TOWER_COLLISION_RADIUS,
            collision_height: CONTROL_TOWER_COLLISION_HEIGHT,
            max_hp,
            cur_hp: tower_cur_hp,
            unit_kind: SIEGE_UNIT_KIND_CONTROL_TOWER,
            show_name: 0,
        }));
    }

    if state
        .npc_world
        .siege_runtime
        .artifact_by_object_id
        .contains_key(&oid)
    {
        return Some(encode_siege_npc_info(&SiegeNpcInfo {
            object_id: oid as i32,
            npc_id: npc.template.disp_self_id(),
            name: "",
            is_attackable: 0,
            x,
            y,
            z,
            heading: npc.head & 0xffff,
            move_speed_mult: 1.0,
            attack_speed_mult: 1.0,
            collision_radius: npc.template.radius,
            collision_height: npc.template.size,
            max_hp: 0,
            cur_hp: 0,
            unit_kind: SIEGE_UNIT_KIND_HOLY_ARTIFACT,
            show_name: 0,
        }));
    }

    None
}

/// Sends `SiegeNpcInfo` (`0x8c`) to every online player within `aoi_radius`
/// when a Siege HQ, Life/Flame Control Tower, or Holy Artifact spawns.
pub(super) fn notify_siege_structure_spawned_to_nearby(
    state: &mut WorldState,
    oid: u32,
    npc_x: f64,
    npc_y: f64,
    aoi_radius: f64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(npc_z) = state.hot_world.get_entity(oid).map(|s| f64::from(s.z)) else {
        return;
    };
    let radius_sq = aoi_radius * aoi_radius;
    let viewers: Vec<(u64, i64, (f64, f64, f64))> = state
        .char_to_conn
        .iter()
        .filter_map(|(&char_id, &conn_id)| {
            let Some(session) = state
                .sessions
                .get(&conn_id)
                .filter(|s| s.phase == ConnPhase::InWorld && s.pending_appear.is_none())
            else {
                return None;
            };
            let psnap = state.hot_world.get_entity(char_id as u32)?;
            let (px, py, pz) = (f64::from(psnap.x), f64::from(psnap.y), f64::from(psnap.z));
            let dx = px - npc_x;
            let dy = py - npc_y;
            let dz = pz - npc_z;
            if dx * dx + dy * dy <= radius_sq && dz.abs() <= super::aoi::NPC_VISIBILITY_MAX_Z_DELTA
            {
                let viewer_clan_id = session.actor.as_ref().map_or(0, |a| a.clan_id);
                Some((conn_id, viewer_clan_id, (px, py, pz)))
            } else {
                None
            }
        })
        .collect();

    for (conn_id, viewer_clan_id, viewer_pos) in viewers {
        let Some(pkt) = build_siege_npc_info_packet(state, oid, viewer_clan_id, viewer_pos) else {
            continue;
        };
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.known_npcs.insert(oid);
        }
    }
}

/// Broadcasts dead-state `SiegeNpcInfo` (`0x8c`) for any Control Tower destroyed
/// since the previous tick to all in-world viewers tracking that tower.
fn flush_pending_dead_tower_broadcasts(state: &mut WorldState, outbound: &mut Vec<OutboundCmd>) {
    if state
        .npc_world
        .siege_runtime
        .pending_dead_tower_broadcasts
        .is_empty()
    {
        return;
    }
    let dead_oids = std::mem::take(
        &mut state
            .npc_world
            .siege_runtime
            .pending_dead_tower_broadcasts,
    );
    for oid in dead_oids {
        let viewers: Vec<(u64, i64, (f64, f64, f64))> = state
            .sessions
            .iter()
            .filter_map(|(&conn_id, s)| {
                if s.phase != ConnPhase::InWorld
                    || s.pending_appear.is_some()
                    || !s.known_npcs.contains(&oid)
                {
                    return None;
                }
                let actor = s.actor.as_ref()?;
                let psnap = state.hot_world.get_entity(actor.char_id as u32)?;
                Some((
                    conn_id,
                    actor.clan_id,
                    (f64::from(psnap.x), f64::from(psnap.y), f64::from(psnap.z)),
                ))
            })
            .collect();
        for (conn_id, viewer_clan_id, viewer_pos) in viewers {
            if let Some(pkt) = build_siege_npc_info_packet(state, oid, viewer_clan_id, viewer_pos) {
                queue_send(&mut state.sessions, conn_id, &pkt, outbound);
            }
        }
    }
}

/// Validates and places a Siege HQ flag (skill `247` = 1x HP, `326` = 2x HP, NPC `12024`).
/// Calls `l2_siege_core::rules::check_hq_placement` and `siege_hq_max_hp`.
#[allow(clippy::too_many_arguments)]
#[cfg(test)]
pub(super) fn place_siege_hq(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    castle_id: u32,
    skill_id: u32,
    on_dry_ground: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> Result<u32, &'static str> {
    place_siege_hq_for(
        world_data,
        store,
        state,
        SiegeCaster::Player(conn_id),
        castle_id,
        skill_id,
        on_dry_ground,
        outbound,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn place_siege_hq_for(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    caster: SiegeCaster,
    castle_id: u32,
    skill_id: u32,
    on_dry_ground: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> Result<u32, &'static str> {
    let Some((player_id, clan_id, is_leader, clan_level)) = caster.authority(store, state) else {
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
    let existing_hq = state.npc_world.siege_runtime.hqs.contains_key(&(castle_id, clan_id));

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

    let Some(hq_hp) = siege_hq_max_hp(skill_id as i32) else {
        return Err("Unsupported headquarters skill.");
    };
    let tmpl = build_structure_template(
        world_data,
        SIEGE_HQ_NPC_ID,
        "Headquarter",
        true,
        Some(hq_hp as f64),
    );
    let hq_clan_name = store
        .lock()
        .ok()
        .and_then(|st| st.clan_by_id(clan_id))
        .map(|c| c.name)
        .unwrap_or_default();
    let oid = spawn_siege_entity(state, tmpl, px, py, pz, 0, 0, 0.0, None);
    state.npc_world.siege_runtime.hq_by_object_id.insert(oid, (castle_id, clan_id));
    state.npc_world.siege_runtime.hqs.insert(
        (castle_id, clan_id),
        SiegeHqState {
            #[cfg(feature = "bots")]
            hit_at: None,
            #[cfg(feature = "bots")]
            fallen_at: None,
            x: px,
            y: py,
            z: pz,
            alive: true,
            clan_name: hq_clan_name,
        },
    );
    let aoi_radius = state.npc_world.aoi_radius;
    notify_siege_structure_spawned_to_nearby(state, oid, px, py, aoi_radius, outbound);
    Ok(oid)
}

/// Validates and executes Seal of Ruler (`246`) on a Holy Artifact.
/// Calls `l2_siege_core::rules::check_seal_of_ruler` and `evaluate_artifact_capture`.
#[cfg(test)]
pub(super) fn cast_seal_of_ruler(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    artifact_object_id: u32,
    line_of_sight: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> Result<bool, &'static str> {
    cast_seal_of_ruler_for(
        world_data,
        store,
        state,
        SiegeCaster::Player(conn_id),
        artifact_object_id,
        line_of_sight,
        outbound,
    )
}

pub(super) fn cast_seal_of_ruler_for(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    caster: SiegeCaster,
    artifact_object_id: u32,
    line_of_sight: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> Result<bool, &'static str> {
    let Some((player_id, clan_id, is_leader, clan_level)) = caster.authority(store, state) else {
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
    #[cfg(feature = "bots")]
    if matches!(caster, SiegeCaster::Bot(_)) {
        targets::bot_seal(state, castle_id, clan_id)?;
    }
    let outer_door_open = targets::outer_breached(state, castle_id);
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

    if !check_seal_of_ruler_within(
        attacker,
        is_leader,
        clan_level,
        distance,
        SEAL_OF_RULER_EFFECTIVE_RANGE,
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

    let (previous_owner, battle_ends_at) = state
        .sim
        .sieges
        .iter()
        .find(|c| c.id == castle_id)
        .map(|c| {
            (
                c.owner_clan_id.unwrap_or(0),
                (c.ends_at > 0).then_some(c.ends_at),
            )
        })
        .unwrap_or((0, None));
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
        let original_owner = state
            .npc_world
            .siege_runtime
            .original_owners
            .get(&castle_id)
            .copied()
            .unwrap_or(previous_owner);
        let persist_res = store
            .lock()
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::Other, "store lock poisoned"))
            .and_then(|mut st| {
                st.save_castle_ownership_with_reg_atomic(
                    i64::from(castle_id),
                    outcome.new_owner,
                    &updated_former,
                    (original_owner > 0).then_some(original_owner),
                    battle_ends_at,
                    true,
                    Some(outcome.new_owner),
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
            .original_owners
            .entry(castle_id)
            .or_insert(previous_owner);
        state
            .npc_world
            .siege_runtime
            .former_owners
            .insert(castle_id, updated_former);
        if let Some(ends_at) = battle_ends_at {
            state
                .npc_world
                .siege_runtime
                .battle_ends_at
                .insert(castle_id, ends_at);
        } else {
            state
                .npc_world
                .siege_runtime
                .battle_ends_at
                .remove(&castle_id);
        }
        if let Some(castle) = state.sim.sieges.iter_mut().find(|c| c.id == castle_id) {
            castle.owner_clan_id = Some(outcome.new_owner);
            castle.attacker_clan_id = None;
            castle.score = 0.0;
            castle
                .registrations
                .retain(|(id, side)| *id != outcome.new_owner && side != "defender_pending");
            if let Ok(mut st) = store.lock() {
                if let Err(err) =
                    st.save_castle_siege_registrations(i64::from(castle_id), &castle.registrations)
                {
                    eprintln!(
                        "l2-server: failed to persist siege registrations after capture for castle {castle_id}: {err}"
                    );
                }
            }
        }
        state
            .sim
            .castle_regen_cache
            .insert(castle_id, super::simulation::CastleRegenCache::default());
        super::clan_hall::refresh_clan_hall_owner_regen_from_cache(state, previous_owner);
        if outcome.new_owner != previous_owner {
            if previous_owner > 0 {
                super::items::unequip_castle_regalia_for_castle_loss(
                    world_data,
                    store,
                    state,
                    castle_id,
                    previous_owner,
                    outbound,
                );
            }
            super::clan_hall::refresh_clan_hall_owner_regen_from_cache(state, outcome.new_owner);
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
        #[cfg(feature = "bots")]
        state.sim.siege_fields.captured(castle_id, clan_id);
        retire_winners_hq(state, castle_id, clan_id, outbound);
        despawn_castle_guards(state, castle_id, outbound);
        // Rebuild the crystals before a new guard, restart or attack can
        // consult the conquered castle. Old object IDs must stay retired.
        despawn_towers(state, castle_id, outbound);
        spawn_castle_towers(world_data, state, castle_id);
        let radius = state.npc_world.aoi_radius;
        let levels = state.npc_world.show_monster_level;
        let ids: Vec<_> = state.npc_world.siege_runtime.towers.values()
            .filter(|t| t.castle_id == castle_id).map(|t| t.object_id).collect();
        for id in ids {
            if let Some(e) = state.hot_world.get_entity(id) {
                super::aoi::notify_npc_spawned_to_nearby(
                    state, id, f64::from(e.x), f64::from(e.y), radius, levels, outbound,
                );
            }
        }
        reset_castle_doors(state, castle_id, outbound);
        broadcast_siege_relations_for_clans(
            store,
            state,
            &[castle_id],
            &[previous_owner, outcome.new_owner],
            outbound,
        );
    }
    Ok(outcome.ownership_transferred)
}

/// Validates whether `skill_id` is a siege-gated skill (`246` Seal of Ruler,
/// `247`/`326` Headquarters, `13`/`299` siege summons, `4079`/`4230` siege door skills).
pub(super) fn is_siege_skill(skill_id: u32) -> bool {
    let sid = skill_id as i32;
    sid == SEAL
        || sid == HEADQUARTERS
        || sid == ADVANCED_HEADQUARTERS
        || SIEGE_SUMMONS.contains(&sid)
        || matches!(skill_id, 4079 | 4230)
}

pub(super) fn validate_siege_skill_target(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    skill_id: u32,
    target_id: u32,
) -> Result<(f64, f64, f64, f64), &'static str> {
    validate_siege_skill_target_for_range(
        world_data,
        store,
        state,
        SiegeCaster::Player(conn_id),
        skill_id,
        target_id,
        l2_siege_core::rules::SEAL_OF_RULER_MAX_DISTANCE,
    )
}

/// Validates a siege skill right before cast landing: headquarters skills keep
/// full placement checks, while Seal of Ruler (`246`) allows knockback up to
/// `SEAL_OF_RULER_EFFECTIVE_RANGE` (`400`) after starting within `85`.
pub(super) fn validate_siege_skill_landing_target(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    skill_id: u32,
    target_id: u32,
) -> Result<(f64, f64, f64, f64), &'static str> {
    validate_siege_skill_target_for_range(
        world_data,
        store,
        state,
        SiegeCaster::Player(conn_id),
        skill_id,
        target_id,
        SEAL_OF_RULER_EFFECTIVE_RANGE,
    )
}

pub(super) fn validate_siege_skill_target_for(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    caster: SiegeCaster,
    skill_id: u32,
    target_id: u32,
) -> Result<(f64, f64, f64, f64), &'static str> {
    validate_siege_skill_target_for_range(
        world_data, store, state, caster, skill_id, target_id,
        l2_siege_core::rules::SEAL_OF_RULER_MAX_DISTANCE,
    )
}

fn validate_siege_skill_target_for_range(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    caster: SiegeCaster,
    skill_id: u32,
    target_id: u32,
    max_seal_distance: i64,
) -> Result<(f64, f64, f64, f64), &'static str> {
    let Some((player_id, clan_id, is_leader, clan_level)) = caster.authority(store, state) else {
        return Err("Character unavailable.");
    };
    let Some(psnap) = state.hot_world.get_entity(player_id) else {
        return Err("Character not in world.");
    };
    if (psnap.flags & FLAG_ALIVE) == 0 {
        return Err("You cannot use this siege skill while dead.");
    }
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
    if SIEGE_SUMMONS.contains(&(skill_id as i32)) {
        return Ok((px, py, pz, 0.0));
    }
    if matches!(skill_id, 4079 | 4230) {
        let Some(door) = state.npc_world.siege_runtime.doors.get(&target_id) else {
            return Err("Siege hammer and cannon skills may only target castle doors.");
        };
        if door.castle_id != castle_id || door.is_destroyed() || door.invulnerable {
            return Err("Target door is invalid or already destroyed.");
        }
        // Enforce geodata line-of-sight explicitly because generic cast checks defer
        // LoS for `is_siege_skill` ids (`246`/`247`/`326`).
        if !state.geodata.has_line_of_sight(
            (px.round() as i32, py.round() as i32, pz.round() as i32),
            (door.x.round() as i32, door.y.round() as i32, door.z.round() as i32),
        ) {
            return Err("Cannot see target door.");
        }
        return Ok((door.x, door.y, door.z, 25.0));
    }
    if skill_id == HEADQUARTERS as u32 || skill_id == ADVANCED_HEADQUARTERS as u32 {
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
        let existing_hq = state.npc_world.siege_runtime.hqs.contains_key(&(castle_id, clan_id));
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
    if !caster.sees(state, target_id) {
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
        .map(|a| {
            (
                a.required_doors,
                clan_id > 0 && a.seal_owner_clan_id == clan_id,
            )
        })
        .ok_or("Holy Artifact unavailable.")?;
    let distance = ((px - ax).powi(2) + (py - ay).powi(2) + (pz - az).powi(2))
        .sqrt()
        .round() as i64;
    let los = state.geodata.has_line_of_sight(
        (px.round() as i32, py.round() as i32, pz.round() as i32),
        (ax.round() as i32, ay.round() as i32, az.round() as i32),
    );
    #[cfg(feature = "bots")]
    if matches!(caster, SiegeCaster::Bot(_)) {
        targets::bot_seal(state, castle_id, clan_id)?;
    }
    let outer_door_open = targets::outer_breached(state, castle_id);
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
    let seal_ok = if max_seal_distance == SEAL_OF_RULER_MAX_DISTANCE {
        check_seal_of_ruler(
            true,
            is_leader,
            clan_level,
            distance,
            los,
            outer_door_open,
            required_inner_open,
            already_own_seal,
        )
    } else {
        check_seal_of_ruler_within(
            true,
            is_leader,
            clan_level,
            distance,
            max_seal_distance,
            los,
            outer_door_open,
            required_inner_open,
            already_own_seal,
        )
    };
    if !seal_ok {
        return Err("Seal of Ruler preconditions not met.");
    }
    Ok((ax, ay, az, 25.0))
}

/// Executes siege skill `246`, `247`, or `326` at cast landing.
pub(super) fn apply_siege_skill_landing(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    skill_id: u32,
    target_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> Result<(), &'static str> {
    apply_siege_skill_landing_for(
        world_data,
        store,
        state,
        SiegeCaster::Player(conn_id),
        skill_id,
        target_id,
        outbound,
    )
}

pub(super) fn apply_siege_skill_landing_for(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    caster: SiegeCaster,
    skill_id: u32,
    target_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> Result<(), &'static str> {
    let (player_id, clan_id, _, _) = caster
        .authority(store, state)
        .ok_or("Character unavailable.")?;
    if skill_id == SEAL as u32 {
        let psnap = state
            .hot_world
            .get_entity(player_id)
            .ok_or("Character unavailable.")?;
        let tsnap = state
            .hot_world
            .get_entity(target_id)
            .ok_or("Holy Artifact unavailable.")?;
        let los = state.geodata.has_line_of_sight(
            (
                psnap.x.round() as i32,
                psnap.y.round() as i32,
                psnap.z.round() as i32,
            ),
            (
                tsnap.x.round() as i32,
                tsnap.y.round() as i32,
                tsnap.z.round() as i32,
            ),
        );
        cast_seal_of_ruler_for(world_data, store, state, caster, target_id, los, outbound).map(|_| ())
    } else if skill_id == HEADQUARTERS as u32 || skill_id == ADVANCED_HEADQUARTERS as u32 {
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
        place_siege_hq_for(
            world_data,
            store,
            state,
            caster,
            castle_id,
            skill_id,
            on_dry_ground,
            outbound,
        )
        .map(|_| ())
    } else if SIEGE_SUMMONS.contains(&(skill_id as i32)) {
        Ok(())
    } else if matches!(skill_id, 4079 | 4230) {
        let Some((actor_id, ..)) = caster.authority(store, state)
        else {
            return Err("Character unavailable.");
        };
        let Some(summon_oid) = state
            .npc_world
            .summons
            .iter()
            .find_map(|(&oid, s)| {
                (s.owner_char_id == i64::from(actor_id)
                    && is_registered_siege_golem_for_door(state, oid, target_id))
                .then_some(oid)
            })
        else {
            return Err("Siege hammer and cannon skills require a registered siege golem or cannon.");
        };
        let raw_dmg = if skill_id == 4230 { 2_500 } else { 1_500 };
        if apply_damage_to_door(state, summon_oid, target_id, raw_dmg, outbound) <= 0 {
            return Err("Target door could not be damaged.");
        }
        Ok(())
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
    flush_pending_dead_tower_broadcasts(state, outbound);
    if now_ms < state.npc_world.siege_runtime.next_tick_ms {
        return;
    }
    state.npc_world.siege_runtime.next_tick_ms =
        now_ms.saturating_add(SIEGE_STRUCTURE_TICK_INTERVAL_MS);

    #[cfg(feature = "bots")]
    finance::review(store, state);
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
        #[cfg(feature = "bots")]
        state.sim.siege_fields.end(cid);
        state.npc_world.siege_runtime.owner_ally_ids.remove(&cid);
        state
            .npc_world
            .siege_runtime
            .registered_siege_golems
            .retain(|_, &mut (castle_id, _)| castle_id != cid);
        cleanup_castle_on_siege_end(store, state, cid, outbound);
    }
    let started_ids: Vec<u32> = active_ids
        .difference(&state.npc_world.siege_runtime.active_castles)
        .copied()
        .collect();
    for &cid in &active_ids {
        let owner_clan_id = state
            .sim
            .sieges
            .iter()
            .find(|c| c.id == cid)
            .and_then(|c| c.owner_clan_id);
        // Do not stall the tick behind a population checkpoint. A busy
        // store leaves the last known alliance in place until the next pass.
        if let Some(owner) = owner_clan_id {
            if let Ok(st) = store.try_lock() {
                let allies = &mut state.npc_world.siege_runtime.owner_ally_ids;
                if let Some(ally) = st.clan_by_id(owner).map(|c| c.ally_id).filter(|&a| a != 0) {
                    allies.insert(cid, ally);
                } else {
                    allies.remove(&cid);
                }
            }
        } else {
            state.npc_world.siege_runtime.owner_ally_ids.remove(&cid);
        }
        ensure_castle_structures(world_data, state, cid);
        if state.npc_world.siege_runtime.battle_ends_at.contains_key(&cid) {
            // A side flip retires the old lord's guards until the next siege.
            continue;
        }
        if !state
            .npc_world
            .siege_runtime
            .guards
            .iter()
            .any(|g| g.castle_id == cid)
        {
            #[cfg(feature = "bots")]
            if !finance::guards(world_data, store, state, cid) {
                continue;
            }
            let first = state.npc_world.siege_runtime.guards.len();
            spawn_castle_guards(world_data, state, cid, None);
            #[cfg(feature = "bots")]
            field_state::guards(state, cid, first, outbound);
            // The writer could have been occupied on the first frame.
            // Announce delayed hires without resetting any breached gates.
            if !started_ids.contains(&cid) {
                let aoi = state.npc_world.aoi_radius;
                let levels = state.npc_world.show_monster_level;
                for slot in first..state.npc_world.siege_runtime.guards.len() {
                    let g = &state.npc_world.siege_runtime.guards[slot];
                    if let Some(oid) = g.object_id {
                        super::aoi::notify_npc_spawned_to_nearby(state, oid, g.x, g.y, aoi, levels, outbound);
                    }
                }
            }
        }
    }
    if !started_ids.is_empty() {
        for &cid in &started_ids {
            // Re-close doors opened in peacetime, restore full HP, and re-arm geodata barriers
            // before sending DoorInfo/DoorStatusUpdate to players near the castle.
            #[cfg(feature = "bots")]
            if field_state::castle(world_data, store, state, cid, outbound) {
                continue;
            }
            reset_castle_doors(state, cid, outbound);
        }
        let aoi_radius = state.npc_world.aoi_radius;
        let show_lvl = state.npc_world.show_monster_level;
        let in_world: Vec<(u64, f64, f64, f64)> = state
            .sessions
            .iter()
            .filter_map(|(&conn_id, s)| {
                if s.phase != ConnPhase::InWorld {
                    return None;
                }
                let a = s.actor.as_ref()?;
                let snap = state.hot_world.get_entity(a.char_id as u32)?;
                Some((conn_id, f64::from(snap.x), f64::from(snap.y), f64::from(snap.z)))
            })
            .collect();
        for (conn_id, px, py, pz) in in_world {
            sync_door_aoi(state, conn_id, px, py, pz, aoi_radius, outbound);
        }
        let mut spawned_struct_oids: Vec<(u32, f64, f64)> = state
            .npc_world
            .siege_runtime
            .artifacts
            .iter()
            .filter(|(cid, _)| started_ids.contains(cid))
            .flat_map(|(_, list)| list.iter().map(|a| (a.object_id, a.x, a.y)))
            .collect();
        spawned_struct_oids.extend(
            state
                .npc_world
                .siege_runtime
                .towers
                .values()
                .filter(|t| t.alive && started_ids.contains(&t.castle_id))
                .filter_map(|t| {
                    let snap = state.hot_world.get_entity(t.object_id)?;
                    Some((t.object_id, f64::from(snap.x), f64::from(snap.y)))
                }),
        );
        let spawned_guard_oids: Vec<(u32, f64, f64)> = state
            .npc_world
            .siege_runtime
            .guards
            .iter()
            .filter(|g| !g.dead && started_ids.contains(&g.castle_id))
            .filter_map(|g| Some((g.object_id?, g.x, g.y)))
            .collect();
        for (oid, sx, sy) in spawned_struct_oids {
            notify_siege_structure_spawned_to_nearby(state, oid, sx, sy, aoi_radius, outbound);
        }
        for (oid, sx, sy) in spawned_guard_oids {
            super::aoi::notify_npc_spawned_to_nearby(
                state,
                oid,
                sx,
                sy,
                aoi_radius,
                show_lvl,
                outbound,
            );
        }
    }
    state.npc_world.siege_runtime.active_castles = active_ids;
    #[cfg(feature = "bots")]
    field_state::checkpoint(state, store, false);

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
        #[cfg(feature = "bots")]
        super::bots::siege::mass_arrival(state, castle_id, bounds, (dest_x, dest_y, dest_z));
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

    // 1b. Auto-renew expired castle functions from clan warehouse Adena (or delete on shortfall).
    let now_epoch_ms = state.epoch_now_ms();
    tick_castle_function_renewals(store, state, now_epoch_ms);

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
        let alive = guard.life_tower.is_some_and(|id| {
            state.npc_world.siege_runtime.towers.get(&id).is_some_and(|t| t.alive)
        });
        // Door state is only used for the independent breach indicator.
        let (_, allowed, _) = evaluate_siege_guard_respawn(&[], alive, guard.dead);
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
        let (tmpl, blueprint, aggro_radius, extra_flags) =
            build_siege_guard_template_and_blueprint(world_data, npc_id);
        let oid = spawn_siege_entity(state, tmpl, x, y, z, head, extra_flags, aggro_radius, blueprint);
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
    l2_siege_core::rules::castle_function_spec(func_type, level)
}

/// Computes the C4 residence tax reporter split for `castle_id` using Aden's live ownership state.
pub(super) fn castle_tax_report_summary(
    state: &WorldState,
    castle_id: u32,
    n_tax: i64,
) -> Option<ResidenceReporterSplit> {
    let aden_owned = state
        .sim
        .sieges
        .iter()
        .find(|c| c.id == ADEN_CASTLE_ID)
        .is_some_and(|c| c.owner_clan_id.is_some_and(|id| id > 0));
    compute_castle_tax_report(castle_id, n_tax, aden_owned)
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

fn castle_regen_cache_from_store(
    store: &WorldStore,
    castle_id: u32,
) -> super::simulation::CastleRegenCache {
    let mut entry = super::simulation::CastleRegenCache::default();
    let Ok(rows) = store.fetch_castle_functions(i64::from(castle_id)) else {
        return entry;
    };
    for r in rows {
        match r.func_type {
            CASTLE_FUNC_HP_REGEN => {
                entry.hp_pct = r.rate;
                entry.hp_end_ms = r.end_time;
            }
            CASTLE_FUNC_MP_REGEN => {
                entry.mp_pct = r.rate;
                entry.mp_end_ms = r.end_time;
            }
            _ => {}
        }
    }
    entry
}

/// Hydrates `state.sim.castle_regen_cache` once at server boot.
pub(super) fn hydrate_castle_regen_cache(
    store: &Arc<Mutex<WorldStore>>,
    sieges: &[CastleState],
    cache: &mut HashMap<u32, super::simulation::CastleRegenCache>,
) {
    cache.clear();
    let Ok(st) = store.lock() else {
        return;
    };
    for castle in sieges {
        if castle.owner_clan_id.is_some_and(|id| id > 0) {
            cache.insert(castle.id, castle_regen_cache_from_store(&st, castle.id));
        }
    }
}

/// Returns active castle HP/MP recovery percentages for `(clan_id, x, y, z)` from
/// `state.sim.castle_regen_cache`. Returns `None` before `state.sim.sieges_initialized`
/// is set or when the actor stands inside its owned castle grounds and the cache entry
/// has not yet been hydrated; returns `Some((0.0, 0.0))` for clanless actors, clans that
/// own no castle (e.g. clan-hall-only owners), and actors outside owned castle grounds.
pub(super) fn castle_recovery_pcts_from_cache(
    state: &WorldState,
    clan_id: i64,
    x: i32,
    y: i32,
    z: i32,
    now_epoch_ms: i64,
) -> Option<(f64, f64)> {
    if clan_id <= 0 {
        return Some((0.0, 0.0));
    }
    if !state.sim.sieges_initialized {
        return None;
    }
    let Some(castle) = state
        .sim
        .sieges
        .iter()
        .find(|c| c.owner_clan_id == Some(clan_id))
    else {
        return Some((0.0, 0.0));
    };
    let in_grounds = castle_grounds_zone(castle.id)
        .is_some_and(|zone| zone_contains(zone, f64::from(x), f64::from(y), f64::from(z)));
    if !in_grounds {
        return Some((0.0, 0.0));
    }
    let entry = state.sim.castle_regen_cache.get(&castle.id)?;
    let hp_pct = if entry.hp_pct > 0 && (entry.hp_end_ms == 0 || entry.hp_end_ms > now_epoch_ms) {
        entry.hp_pct as f64
    } else {
        0.0
    };
    let mp_pct = if entry.mp_pct > 0 && (entry.mp_end_ms == 0 || entry.mp_end_ms > now_epoch_ms) {
        entry.mp_pct as f64
    } else {
        0.0
    };
    Some((hp_pct, mp_pct))
}

/// Updates `castle_regen_cache` and refreshes online members of the previous and
/// new owning clans after a castle ownership change.
/// Callers with `world_data` and `outbound` (such as cold-siege owner changes
/// and `admin-castle-owner`) should also invoke
/// `items::unequip_castle_regalia_for_castle_loss` when `prev_owner > 0 && prev_owner != new_owner`.
pub(super) fn on_castle_owner_changed(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    castle_id: u32,
    prev_owner: i64,
    new_owner: i64,
    cleared_functions: bool,
) {
    if cleared_functions {
        state
            .sim
            .castle_regen_cache
            .insert(castle_id, super::simulation::CastleRegenCache::default());
    } else if new_owner > 0 {
        match store.lock() {
            Ok(st) => {
                state
                    .sim
                    .castle_regen_cache
                    .insert(castle_id, castle_regen_cache_from_store(&st, castle_id));
            }
            Err(_) => {
                eprintln!(
                    "l2-server: store lock poisoned while refreshing castle {castle_id} regen cache"
                );
                state.sim.castle_regen_cache.remove(&castle_id);
            }
        }
    } else {
        state.sim.castle_regen_cache.remove(&castle_id);
    }
    super::clan_hall::refresh_clan_hall_owner_regen_from_cache(state, prev_owner);
    if new_owner > 0 && new_owner != prev_owner {
        super::clan_hall::refresh_clan_hall_owner_regen_from_cache(state, new_owner);
    }
}

/// Returns the castle id owned by `clan_id` if `(x, y, z)` lies inside that castle's grounds.
pub(super) fn owned_castle_id_at(
    state: &WorldState,
    clan_id: i64,
    x: i32,
    y: i32,
    z: i32,
) -> Option<u32> {
    if clan_id <= 0 {
        return None;
    }
    let castle = state
        .sim
        .sieges
        .iter()
        .find(|c| c.owner_clan_id == Some(clan_id))?;
    castle_grounds_zone(castle.id)
        .is_some_and(|zone| zone_contains(zone, f64::from(x), f64::from(y), f64::from(z)))
        .then_some(castle.id)
}

/// Auto-renews expired `castle_functions` rows (ascending `type`) for every owned castle,
/// debiting `clan_warehouse_items` Adena (`amount - reservedAmount`) inside one `IMMEDIATE`
/// SQLite transaction per function, or deleting the row with 0 Adena debited on shortfall.
/// Refreshes `castle_regen_cache` and online owner regen when HP/MP regen changes.
pub(super) fn tick_castle_function_renewals(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_epoch_ms: i64,
) {
    let owned_castles: Vec<(u32, i64)> = state
        .sim
        .sieges
        .iter()
        .filter_map(|c| c.owner_clan_id.filter(|&id| id > 0).map(|id| (c.id, id)))
        .collect();
    if owned_castles.is_empty() {
        return;
    }
    let mut dirty_regen: Vec<(u32, i64)> = Vec::new();
    {
        // A checkpoint can hold the store while the world is ticking. Expired
        // leases stay due in the database and are retried on the next sweep.
        let mut st = match store.try_lock() {
            Ok(st) => st,
            Err(std::sync::TryLockError::WouldBlock) => return,
            Err(std::sync::TryLockError::Poisoned(_)) => {
                eprintln!("l2-server: store lock poisoned during castle function auto-renewal");
                return;
            }
        };
        for (castle_id, owner_clan_id) in owned_castles {
            let rows = match st.fetch_castle_functions(i64::from(castle_id)) {
                Ok(rows) => rows,
                Err(err) => {
                    eprintln!(
                        "l2-server: failed to fetch castle {castle_id} functions for renewal: {err}"
                    );
                    continue;
                }
            };
            let mut regen_changed = false;
            for row in rows {
                if row.end_time <= 0 || now_epoch_ms < row.end_time {
                    continue;
                }
                let period_ms = castle_function_lease_ms(row.func_type);
                match st.renew_castle_function_from_cwh_atomic(
                    i64::from(castle_id),
                    owner_clan_id,
                    row.func_type,
                    period_ms,
                    now_epoch_ms,
                ) {
                    Ok(CastleFunctionRenewalOutcome::Skipped) => {}
                    Ok(
                        CastleFunctionRenewalOutcome::Renewed { .. }
                        | CastleFunctionRenewalOutcome::Disabled { .. },
                    ) => {
                        if matches!(row.func_type, CASTLE_FUNC_HP_REGEN | CASTLE_FUNC_MP_REGEN) {
                            regen_changed = true;
                        }
                    }
                    Err(err) => {
                        eprintln!(
                            "l2-server: castle {castle_id} function {} auto-renew failed: {err}",
                            row.func_type
                        );
                    }
                }
            }
            if regen_changed {
                dirty_regen.push((castle_id, owner_clan_id));
            }
        }
    }
    for (castle_id, owner_clan_id) in dirty_regen {
        refresh_castle_regen_cache_and_owners(store, state, castle_id, owner_clan_id);
    }
}

/// Result of running `tick_siege_structures` / `tick_castle_function_renewals`
/// in an isolated `l2-server` runtime probe (used by C4 conformance for
/// `siege.castle_services_and_recovery`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CastleAutoRenewProbe {
    pub renewed: bool,
    pub due_total: i64,
    pub deleted: bool,
    pub pay_periods: i64,
    pub cwh_after: i64,
    pub cache_hp_pct: i64,
    pub cache_hp_end_ms: i64,
    pub repeat_tick_cwh_after: i64,
}

/// Drives real `tick_siege_structures` -> `tick_castle_function_renewals` on an
/// isolated temp `WorldStore` and `WorldState` (including a second tick to prove
/// no double-billing).
pub fn probe_castle_function_auto_renew(
    world_data: Arc<LoadedWorldData>,
    spendable: i64,
    due: i64,
    missed_periods: i64,
) -> Result<CastleAutoRenewProbe, String> {
    if spendable < 0 || due < 0 || missed_periods < 1 {
        return Err(format!(
            "invalid auto-renew probe inputs: spendable={spendable}, due={due}, missed_periods={missed_periods}"
        ));
    }
    let (_dir, rt) = new_isolated_probe_runtime(world_data, "castle-auto-renew")?;
    let mut state = rt
        .state
        .lock()
        .map_err(|_| "runtime state lock poisoned".to_string())?;
    state.sim.epoch_origin_ms = 1_700_000_000_000;
    state.sim.manual_now_ms = Some(1_000);
    let now_epoch_ms = state.epoch_now_ms();
    let period_ms = l2_siege_core::rules::CASTLE_FUNC_DAILY_LEASE_MS;
    let adena_id: u32 = 57;
    let start_end = missed_periods
        .checked_sub(1)
        .and_then(|k| k.checked_mul(period_ms))
        .and_then(|d| now_epoch_ms.checked_sub(d))
        .and_then(|t| t.checked_sub(1_000))
        .ok_or_else(|| "auto-renew probe timestamp overflow".to_string())?;

    let (leader_id, clan_id) = {
        let mut st = rt
            .store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?;
        st.ensure_account("headless_1", "test")
            .map_err(|e| format!("ensure_account failed: {e}"))?;
        let leader = st
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "RenewLead".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 50,
                hp: 1000.0,
                max_hp: 1000.0,
                mp: 500.0,
                max_mp: 500.0,
                cp: 200.0,
                max_cp: 200.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            })
            .map_err(|e| format!("create_character failed: {e:?}"))?
            .id;
        let clan = st
            .create_clan("RenewClan", leader)
            .map_err(|e| format!("create_clan failed: {e}"))?;
        st.set_clan_level(clan.id, 4)
            .map_err(|e| format!("set_clan_level failed: {e}"))?;
        if spendable > 0 {
            let added = st
                .add_item(
                    leader,
                    crate::persistence::AddItemSpec {
                        self_id: adena_id,
                        name: "Adena".to_string(),
                        amount: spendable,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .map_err(|e| format!("add_item adena failed: {e}"))?;
            let lines: Vec<crate::persistence::WarehouseLineSpec> = added
                .into_iter()
                .filter(|it| it.self_id == adena_id && it.amount > 0)
                .map(|it| crate::persistence::WarehouseLineSpec {
                    item_id: it.id,
                    self_id: adena_id,
                    amount: it.amount,
                    stackable: true,
                })
                .collect();
            st.clan_warehouse_deposit_batch(leader, clan.id, &lines, 100, 0, start_end)
                .map_err(|e| format!("CWH deposit failed: {e:?}"))?;
        }
        st.upsert_castle_function(&CastleFunctionRow {
            castle_id: 1,
            func_type: CASTLE_FUNC_HP_REGEN,
            level: 1,
            lease: due,
            rate: 80,
            end_time: start_end,
        })
        .map_err(|e| format!("upsert_castle_function failed: {e}"))?;
        (leader, clan.id)
    };

    state.sim.sieges.push(CastleState {
        id: 1,
        name: "Gludio".to_string(),
        starts_at: 0,
        ends_at: 0,
        active: false,
        owner_clan_id: Some(clan_id),
        attacker_clan_id: None,
        tax_percent: 0,
        treasury: 0,
        registrations: Vec::new(),
        score: 0.0,
        herald_x: 0,
        herald_y: 0,
        herald_z: 0,
        interval_ms: 86_400_000,
        lead_ms: 3_600_000,
        duration_ms: 7_200_000,
        route: None,
        route_requested: false,
    });
    let mut out = Vec::new();
    state.npc_world.siege_runtime.next_tick_ms = 0;
    tick_siege_structures(&rt.world_data, &rt.store, &mut state, 1_000, &mut out);

    let read_cwh = |store: &Arc<Mutex<WorldStore>>| -> Result<i64, String> {
        store
            .lock()
            .map_err(|_| "store lock poisoned".to_string())?
            .fetch_clan_warehouse_items(leader_id, clan_id)
            .map(|items| {
                items
                    .into_iter()
                    .filter(|it| it.self_id == adena_id && it.amount > 0)
                    .fold(0i64, |acc, it| acc.saturating_add(it.amount))
            })
            .map_err(|e| format!("fetch_clan_warehouse_items failed: {e:?}"))
    };
    let row_after = rt
        .store
        .lock()
        .map_err(|_| "store lock poisoned".to_string())?
        .castle_function(1, CASTLE_FUNC_HP_REGEN)
        .map_err(|e| format!("castle_function query failed: {e}"))?;
    let cwh_after = read_cwh(&rt.store)?;
    let (cache_hp_pct, cache_hp_end_ms) = state
        .sim
        .castle_regen_cache
        .get(&1)
        .map(|c| (c.hp_pct, c.hp_end_ms))
        .unwrap_or((0, 0));

    // Second tick at the same epoch must never double-bill.
    state.npc_world.siege_runtime.next_tick_ms = 0;
    tick_siege_structures(&rt.world_data, &rt.store, &mut state, 2_000, &mut out);
    let repeat_tick_cwh_after = read_cwh(&rt.store)?;

    let (renewed, deleted, pay_periods, due_total) = match row_after {
        Some(row) => {
            let delta = row.end_time.saturating_sub(start_end);
            if delta <= 0 || delta % period_ms != 0 {
                return Err(format!(
                    "unexpected renewed end_time delta={delta} period_ms={period_ms}"
                ));
            }
            let paid = delta / period_ms;
            let debited = spendable.saturating_sub(cwh_after);
            (true, false, paid, debited)
        }
        None => (
            false,
            true,
            0,
            due.checked_mul(missed_periods)
                .ok_or_else(|| "due_total overflow".to_string())?,
        ),
    };
    Ok(CastleAutoRenewProbe {
        renewed,
        due_total,
        deleted,
        pay_periods,
        cwh_after,
        cache_hp_pct,
        cache_hp_end_ms,
        repeat_tick_cwh_after,
    })
}

fn refresh_castle_regen_cache_and_owners(
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    castle_id: u32,
    owner_clan_id: i64,
) {
    match store.lock() {
        Ok(st) => {
            state
                .sim
                .castle_regen_cache
                .insert(castle_id, castle_regen_cache_from_store(&st, castle_id));
        }
        Err(_) => {
            eprintln!(
                "l2-server: store lock poisoned while refreshing castle {castle_id} regen cache"
            );
            state.sim.castle_regen_cache.remove(&castle_id);
        }
    }
    super::clan_hall::refresh_clan_hall_owner_regen_from_cache(state, owner_clan_id);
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

pub(super) fn wyvern_castle_id(world_data: &LoadedWorldData, npc_self_id: u32) -> Option<u32> {
    world_data
        .castle_services
        .role_castle_id("wyvern", npc_self_id)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CastleServiceRole {
    Chamberlain,
    Gatekeeper,
    WyvernManager,
}

/// Clears active Wyvern mount state and broadcasts dismount `Ride(0x86)` on player death.
pub(super) fn on_player_died(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let _ = try_dismount_wyvern(state, conn_id, outbound);
}

/// Dismounts an active Wyvern via `ActionUse(0x26)` and broadcasts `Ride(0x86)`.
pub(super) fn try_dismount_wyvern(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    try_dismount_wyvern_with_refresh(None, state, conn_id, 0, outbound)
}

/// Dismounts an active Wyvern, broadcasts `Ride(0x86)`, and refreshes mounted
/// speed/stats (`UserInfo`/`CharInfo`) when `refresh` is provided.
pub(super) fn try_dismount_wyvern_with_refresh(
    refresh: Option<(&LoadedWorldData, &Arc<Mutex<WorldStore>>)>,
    state: &mut WorldState,
    conn_id: u64,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some(char_id) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld || s.mount_npc_id != WYVERN_NPC_ID {
            return None;
        }
        s.actor.as_ref().map(|a| a.char_id)
    }) else {
        return false;
    };
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.mount_npc_id = 0;
        session.mounted_pet_control_item_id = None;
        if let Some(actor) = session.actor.as_mut() {
            actor.mount_npc_id = 0;
        }
    }
    let pkt = encode_ride(char_id as i32, false, 0);
    super::broadcast_to_player_and_viewers(state, conn_id, &pkt, outbound);
    if let Some((world_data, store)) = refresh {
        super::effects::refresh_player_after_effect_change(
            world_data, store, state, conn_id, now_ms, true, outbound,
        );
    }
    true
}

fn render_wyvern_manager_html(castle_id: u32, mounted: bool, msg: &str) -> String {
    let name = castle_name(castle_id);
    let mut html = format!("<html><body><center>{name} Wyvern Manager</center><br>");
    if !msg.is_empty() {
        html.push_str(&format!("{}<br><br>", escape_html(msg)));
    }
    if mounted {
        html.push_str(
            r#"<a action="bypass -h castle-chamberlain wyvern_dismount">Dismount Wyvern</a><br>"#,
        );
    } else {
        html.push_str(&format!(
            "Requires a mounted Strider (level 55+) and {WYVERN_MOUNT_CRYSTAL_COUNT} Crystals (B-Grade).<br>\
             <a action=\"bypass -h castle-chamberlain wyvern_mount\">Ride Wyvern</a><br>"
        ));
    }
    html.push_str("</body></html>");
    html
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
    npc_self_id: u32,
    is_owner: bool,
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
    let tax_limit = tax_limit_pct(state.sim.seven_signs.strife());
    let (tax_pct, treasury) = state
        .sim
        .sieges
        .iter()
        .find(|c| c.id == castle_id)
        .map_or((0, 0), |c| (c.tax_percent.min(tax_limit), c.treasury));
    html.push_str(&format!(
        "Tax rate: {tax_pct}% (limit: {tax_limit}%)<br>         <a action=\"bypass -h castle-chamberlain tax 0\">Set Tax 0%</a> |          <a action=\"bypass -h castle-chamberlain tax 10\">10%</a> |          <a action=\"bypass -h castle-chamberlain tax {tax_limit}\">{tax_limit}%</a><br>"
    ));
    if let Some(sched) = castle_tax_schedule(castle_id) {
        let income_24h = store
            .castle_tax_income_24h(now_epoch_ms)
            .ok()
            .and_then(|m| m.get(&castle_id).copied())
            .unwrap_or(0);
        if let Some(rep) = castle_tax_report_summary(state, castle_id, income_24h) {
            html.push_str(&format!(
                "Treasury: {treasury} Adena | 24h net tax income: {income_24h} | C4 schedule: sysget {}%, tribute {}%<br>",
                sched.sysget_rate,
                if rep.reported_to_parent { sched.tribute_rate } else { 0 },
            ));
        }
    }
    html.push_str("<a action=\"bypass -h castle-chamberlain recover\">Check Recovery</a><br>");
    html.push_str("<a action=\"bypass -h castle-chamberlain tax_report\">Check Tax Report</a><br>");
    html.push_str("<a action=\"bypass -h seven-signs certificate_menu\">Lords of Dawn Certificates</a><br>");
    for (ft, label, max_lvl) in [
        (CASTLE_FUNC_TELEPORT, "Teleport", 2),
        (CASTLE_FUNC_SUPPORT, "Support", 4),
        (CASTLE_FUNC_HP_REGEN, "HP Recovery", 5),
        (CASTLE_FUNC_MP_REGEN, "MP Recovery", 4),
        (CASTLE_FUNC_EXP_RESTORE, "EXP Recovery", 4),
    ] {
        let next_lvl = active_level(ft) + 1;
        if next_lvl <= max_lvl {
            if let Some((cost, _)) = castle_function_spec(ft, next_lvl) {
                let period = if ft == CASTLE_FUNC_TELEPORT { "week" } else { "day" };
                html.push_str(&format!(
                    "<a action=\"bypass -h castle-chamberlain func_buy {ft} {next_lvl}\">Upgrade {label} Lv.{next_lvl} ({cost} Adena/{period})</a><br>"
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
        html.push_str(
            "<a action=\"bypass -h castle-chamberlain door_repair all\">Repair Damaged Gates</a><br>",
        );
        html.push_str(
            "<a action=\"bypass -h castle-chamberlain door_upgrade all 2\">Reinforce Gates (200% HP)</a><br>",
        );
        html.push_str(
            "<a action=\"bypass -h castle-chamberlain vault\">Inspect Castle Vault</a><br>",
        );
        html.push_str(
            "<a action=\"bypass -h castle-chamberlain banish_outsiders\">Banish Outsiders</a><br>",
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
    if state.sim.config.seven_signs.enabled {
        let issued = store
            .ssq_certificates_issued(castle_id, state.sim.seven_signs.cycle)
            .unwrap_or(0);
        html.push_str(&format!(
            "Seven Signs Certificates issued this cycle: {issued} / 300<br>             <a action=\"bypass -h seven-signs certificate\">Issue 10 Certificates of Dawn (10000 Adena)</a><br>"
        ));
    }
    if is_owner
        && i32::try_from(npc_self_id)
            .is_ok_and(|id| !l2_items_core::npc_shop_buy_lists::fetch_for_npc(id).is_empty())
    {
        html.push_str(r#"<a action="bypass -h buy-shop npc">Buy supplies</a><br>"#);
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
            let clan_id = state
                .sessions
                .get(&conn_id)
                .and_then(|s| s.actor.as_ref())
                .and_then(|a| st.character_by_id(a.char_id))
                .map(|ch| ch.clan_id)
                .unwrap_or(0);
            let is_owner = is_castle_owner(state, castle_id, clan_id);
            render_chamberlain_html(
                world_data,
                state,
                &st,
                castle_id,
                npc_self_id,
                is_owner,
                svc,
                "",
                now_epoch,
            )
        } else {
            eprintln!("l2-server: store lock poisoned during chamberlain talk");
            "<html><body>Castle services unavailable.</body></html>".to_string()
        };
        send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
        return true;
    }
    if let Some(castle) = world_data
        .castle_services
        .castles
        .iter()
        .find(|c| c.gates.contains_key(&npc_self_id))
        .or_else(|| {
            (npc_self_id == 12323)
                .then(|| world_data.castle_services.castle(5))
                .flatten()
        })
    {
        let name = castle_name(castle.id);
        let mut html = format!("<html><body>{name} Castle Gatekeeper:<br>");
        if let Some(actions) = castle.gates.get(&npc_self_id) {
            for act in actions {
                let op = if act.open { "open" } else { "close" };
                html.push_str(&format!(
                    "<a action=\"bypass -h castle-chamberlain door {op} all\">{}</a><br>",
                    escape_html(&act.label)
                ));
            }
        } else if npc_self_id == 12323 {
            html.push_str(
                "<a action=\"bypass -h castle-chamberlain door open all\">Open All Castle Gates</a><br>\
                 <a action=\"bypass -h castle-chamberlain door close all\">Close All Castle Gates</a><br>",
            );
        }
        html.push_str("</body></html>");
        send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
        return true;
    }
    if let Some(castle_id) = mass_teleporter_castle_id(world_data, npc_self_id) {
        let html = render_mass_teleporter_html(state, castle_id, "");
        send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
        return true;
    }
    if let Some(castle_id) = wyvern_castle_id(world_data, npc_self_id) {
        let mounted = state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.mount_npc_id == WYVERN_NPC_ID);
        let html = render_wyvern_manager_html(castle_id, mounted, "");
        send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
        return true;
    }
    false
}

pub(super) fn is_castle_owner(state: &WorldState, castle_id: u32, clan_id: i64) -> bool {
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
    let mut resolved: Option<(u32, CastleServiceRole)> = None;
    let ready = check_actor_ready_for_castle_service(state, conn_id, |self_id| {
        if let Some(cid) = chamberlain_castle_id(&runtime.world_data, self_id) {
            resolved = Some((cid, CastleServiceRole::Chamberlain));
            true
        } else if let Some(castle) = runtime
            .world_data
            .castle_services
            .castles
            .iter()
            .find(|c| c.gates.contains_key(&self_id))
        {
            resolved = Some((castle.id, CastleServiceRole::Gatekeeper));
            true
        } else if self_id == 12323 {
            resolved = Some((5, CastleServiceRole::Gatekeeper));
            true
        } else if let Some(cid) = wyvern_castle_id(&runtime.world_data, self_id) {
            resolved = Some((cid, CastleServiceRole::WyvernManager));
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
    let Some((castle_id, npc_role)) = resolved else {
        castle_service_fail(state, conn_id, npc_obj, "Castle service NPC unavailable.", outbound);
        return;
    };
    let action = parts.get(1).copied().unwrap_or("status");
    // Enforce strict per-NPC role boundaries before dispatching.
    let role_allowed = match npc_role {
        CastleServiceRole::WyvernManager => matches!(action, "wyvern_mount" | "wyvern_dismount"),
        CastleServiceRole::Gatekeeper => action == "door",
        CastleServiceRole::Chamberlain => !matches!(action, "wyvern_mount" | "wyvern_dismount"),
    };
    if !role_allowed {
        castle_service_fail(
            state,
            conn_id,
            npc_obj,
            "That action is not available from this NPC.",
            outbound,
        );
        return;
    }
    // Always allow a mounted player to dismount at a Wyvern Manager even after
    // losing castle ownership or dissolving their clan.
    if action != "wyvern_dismount" && !is_castle_owner(state, castle_id, clan_id) {
        castle_service_fail(
            state,
            conn_id,
            npc_obj,
            "Only the castle owner clan may use chamberlain services.",
            outbound,
        );
        return;
    }
    if npc_role == CastleServiceRole::Chamberlain
        && matches!(
            action,
            "tax" | "func_buy" | "door" | "door_upgrade" | "door_repair" | "vault" | "banish_outsiders" | "teleport" | "support"
        )
        && is_castle_siege_active(state, castle_id)
    {
        castle_service_fail(
            state,
            conn_id,
            npc_obj,
            "Castle management is unavailable during an active siege.",
            outbound,
        );
        return;
    }
    let now_epoch = state.epoch_now_ms();
    let (is_leader, clan_privs) = actor_clan_privileges(&runtime.store, state, conn_id);
    let message = match action {
        "tax" => {
            if !is_leader && (clan_privs & CLAN_PRIV_CS_OTHER_RIGHTS) == 0 {
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "You lack privilege to manage castle tax rates.",
                    outbound,
                );
                return;
            }
            let tax_limit = l2_siege_core::tax::tax_limit_pct(state.sim.seven_signs.strife());
            let Some(pct) = parts
                .get(2)
                .and_then(|s| s.parse::<i64>().ok())
                .filter(|&v| (0..=tax_limit).contains(&v))
            else {
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "Tax rate is outside the allowed Seven Signs limit.",
                    outbound,
                );
                return;
            };
            let Some(treasury) = state
                .sim
                .sieges
                .iter()
                .find(|c| c.id == castle_id)
                .map(|c| c.treasury)
            else {
                castle_service_fail(state, conn_id, npc_obj, "Castle unavailable.", outbound);
                return;
            };
            let save_res = runtime
                .store
                .lock()
                .map_err(|_| {
                    std::io::Error::new(std::io::ErrorKind::Other, "store lock poisoned")
                })
                .and_then(|mut st| {
                    st.save_castle_finance(&[crate::persistence::CastleFinanceUpdate {
                        castle_id: i64::from(castle_id),
                        tax_percent: pct,
                        treasury,
                    }])
                });
            if let Err(err) = save_res {
                eprintln!("l2-server: failed to persist castle {castle_id} tax rate: {err}");
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "Failed to update castle tax rate.",
                    outbound,
                );
                return;
            }
            if let Some(castle) = state.sim.sieges.iter_mut().find(|c| c.id == castle_id) {
                castle.tax_percent = pct;
            }
            format!("Castle tax rate updated to {pct}%.")
        }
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
        "tax_report" => {
            let Some(sched) = castle_tax_schedule(castle_id) else {
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "Tax report unavailable for this castle.",
                    outbound,
                );
                return;
            };
            if let Some(raw) = parts.get(2) {
                let Ok(n_tax) = raw.parse::<i64>() else {
                    castle_service_fail(state, conn_id, npc_obj, "Invalid tax report amount.", outbound);
                    return;
                };
                if !(0..=MAX_ADENA).contains(&n_tax) {
                    castle_service_fail(state, conn_id, npc_obj, "Invalid tax report amount.", outbound);
                    return;
                }
                let Some(rep) = castle_tax_report_summary(state, castle_id, n_tax) else {
                    castle_service_fail(state, conn_id, npc_obj, "Tax report unavailable for this castle.", outbound);
                    return;
                };
                format!(
                    "Tax schedule preview (base={n_tax}, sysget={}%, tribute={}%): gross={}, parent_tribute={}, castle_share={}.",
                    sched.sysget_rate,
                    if rep.reported_to_parent { sched.tribute_rate } else { 0 },
                    rep.gross,
                    rep.parent_tribute,
                    rep.child_temporary_income,
                )
            } else {
                let net_24h = runtime
                    .store
                    .lock()
                    .ok()
                    .and_then(|st| st.castle_tax_income_24h(now_epoch).ok())
                    .and_then(|m| m.get(&castle_id).copied())
                    .unwrap_or(0);
                let aden_owned = state
                    .sim
                    .sieges
                    .iter()
                    .find(|c| c.id == ADEN_CASTLE_ID)
                    .is_some_and(|c| c.owner_clan_id.is_some_and(|id| id > 0));
                let eff_tribute = if aden_owned { sched.tribute_rate } else { 0 };
                format!(
                    "24h net tax income={net_24h} Adena (C4 schedule: sysget={}%, tribute={}%).",
                    sched.sysget_rate, eff_tribute,
                )
            }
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
            let Some(func_type) = parts.get(2).and_then(|s| s.parse::<i32>().ok()) else {
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "Invalid castle function or level.",
                    outbound,
                );
                return;
            };
            let Some(level) = parts.get(3).and_then(|s| s.parse::<i32>().ok()) else {
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "Invalid castle function or level.",
                    outbound,
                );
                return;
            };
            if level == 0 {
                if !matches!(
                    func_type,
                    CASTLE_FUNC_TELEPORT
                        | CASTLE_FUNC_SUPPORT
                        | CASTLE_FUNC_HP_REGEN
                        | CASTLE_FUNC_MP_REGEN
                        | CASTLE_FUNC_EXP_RESTORE
                ) {
                    castle_service_fail(
                        state,
                        conn_id,
                        npc_obj,
                        "Invalid castle function or level.",
                        outbound,
                    );
                    return;
                }
                let delete_res = runtime
                    .store
                    .lock()
                    .map_err(|_| {
                        std::io::Error::new(std::io::ErrorKind::Other, "store lock poisoned")
                    })
                    .and_then(|mut st| st.delete_castle_function(i64::from(castle_id), func_type));
                if let Err(err) = delete_res {
                    eprintln!(
                        "l2-server: failed to disable castle {castle_id} function {func_type}: {err}"
                    );
                    castle_service_fail(
                        state,
                        conn_id,
                        npc_obj,
                        "Failed to disable castle function.",
                        outbound,
                    );
                    return;
                }
                if matches!(func_type, CASTLE_FUNC_HP_REGEN | CASTLE_FUNC_MP_REGEN) {
                    refresh_castle_regen_cache_and_owners(
                        &runtime.store,
                        state,
                        castle_id,
                        clan_id,
                    );
                }
                format!("Castle function {func_type} disabled.")
            } else {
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
                    end_time: now_epoch.saturating_add(castle_function_lease_ms(func_type)),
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
                if matches!(func_type, CASTLE_FUNC_HP_REGEN | CASTLE_FUNC_MP_REGEN) {
                    refresh_castle_regen_cache_and_owners(
                        &runtime.store,
                        state,
                        castle_id,
                        clan_id,
                    );
                }
                send_inventory_refresh(&runtime.store, state, conn_id, char_id, outbound);
                format!("Castle function {func_type} upgraded to level {level} (cost {cost} Adena).")
            }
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
        "vault" => {
            if !is_leader && (clan_privs & CLAN_PRIV_CS_OTHER_RIGHTS) == 0 {
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "You lack privilege to manage the castle treasury.",
                    outbound,
                );
                return;
            }
            match parts.get(2).copied().unwrap_or("status") {
                "status" => {
                    let treasury = state
                        .sim
                        .sieges
                        .iter()
                        .find(|c| c.id == castle_id)
                        .map_or(0, |c| c.treasury);
                    format!("Castle treasury balance: {treasury} Adena.")
                }
                mode @ ("deposit" | "withdraw") => {
                    let Some(amount) = parts
                        .get(3)
                        .and_then(|s| s.parse::<i64>().ok())
                        .filter(|&a| a > 0 && a <= MAX_ADENA)
                    else {
                        castle_service_fail(
                            state,
                            conn_id,
                            npc_obj,
                            "Invalid treasury transfer amount.",
                            outbound,
                        );
                        return;
                    };
                    let delta = if mode == "deposit" { amount } else { -amount };
                    let res = runtime
                        .store
                        .lock()
                        .map_err(|_| {
                            std::io::Error::new(std::io::ErrorKind::Other, "store lock poisoned")
                        })
                        .and_then(|mut st| {
                            st.castle_treasury_transfer_atomic(
                                char_id,
                                i64::from(castle_id),
                                delta,
                                MAX_ADENA,
                            )
                        });
                    match res {
                        Ok(new_treasury) => {
                            if let Some(c) = state.sim.sieges.iter_mut().find(|c| c.id == castle_id) {
                                c.treasury = new_treasury;
                            }
                            send_inventory_refresh(&runtime.store, state, conn_id, char_id, outbound);
                            super::items::refresh_actor_equipment_and_stats(
                                &runtime.world_data,
                                &runtime.store,
                                state,
                                conn_id,
                                true,
                                false,
                                true,
                                outbound,
                            );
                            format!("Castle treasury updated ({mode} {amount} Adena; balance {new_treasury}).")
                        }
                        Err(err) => {
                            castle_service_fail(state, conn_id, npc_obj, &err.to_string(), outbound);
                            return;
                        }
                    }
                }
                _ => {
                    castle_service_fail(state, conn_id, npc_obj, "Invalid vault command.", outbound);
                    return;
                }
            }
        }
        "door_upgrade" => {
            if !is_leader && (clan_privs & CLAN_PRIV_CS_OPEN_DOOR) == 0 {
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "You lack privilege to reinforce castle gates.",
                    outbound,
                );
                return;
            }
            let Some(tier) = parts.get(3).and_then(|s| s.parse::<i32>().ok()) else {
                castle_service_fail(state, conn_id, npc_obj, "Missing door upgrade tier.", outbound);
                return;
            };
            let Some((mult, cost_per_door)) = castle_door_upgrade_spec(tier) else {
                castle_service_fail(state, conn_id, npc_obj, "Invalid door upgrade tier (use 2, 3, or 5).", outbound);
                return;
            };
            ensure_castle_doors(state, castle_id);
            let catalog_doors = castle_doors_def(castle_id);
            let targets: Vec<(u32, i64)> = match parts.get(2).copied() {
                Some("all") => catalog_doors
                    .iter()
                    .filter(|d| !d.invulnerable)
                    .map(|d| (d.id, d.hp))
                    .collect(),
                Some(raw_id) => match raw_id.parse::<u32>() {
                    Ok(did) => match catalog_doors.iter().find(|d| d.id == did && !d.invulnerable) {
                        Some(d) => vec![(d.id, d.hp)],
                        None => {
                            castle_service_fail(state, conn_id, npc_obj, "Invalid castle door id.", outbound);
                            return;
                        }
                    },
                    Err(_) => {
                        castle_service_fail(state, conn_id, npc_obj, "Invalid castle door id.", outbound);
                        return;
                    }
                },
                None => {
                    castle_service_fail(state, conn_id, npc_obj, "Missing castle door id.", outbound);
                    return;
                }
            };
            let scale = state.sim.config.sieges.door_hp_scale;
            let mut valid_upgrades: Vec<(u32, u32, i64, i64)> = Vec::new();
            for (did, base_hp) in &targets {
                let Some(&oid) = state.npc_world.siege_runtime.door_by_catalog_id.get(did) else {
                    castle_service_fail(state, conn_id, npc_obj, "Castle door is not hydrated.", outbound);
                    return;
                };
                let Some(door) = state.npc_world.siege_runtime.doors.get(&oid) else {
                    castle_service_fail(state, conn_id, npc_obj, "Castle door is unavailable.", outbound);
                    return;
                };
                if door.is_destroyed() {
                    castle_service_fail(
                        state,
                        conn_id,
                        npc_obj,
                        "Destroyed doors must be repaired before reinforcing.",
                        outbound,
                    );
                    return;
                }
                let new_max = scale_siege_door_hp(*base_hp, scale).saturating_mul(mult);
                if new_max > door.max_hp {
                    valid_upgrades.push((*did, oid, mult, new_max));
                }
            }
            if valid_upgrades.is_empty() {
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "Selected castle door(s) are already at or above that tier.",
                    outbound,
                );
                return;
            }
            let total_cost = cost_per_door.saturating_mul(valid_upgrades.len() as i64);
            let persist_rows: Vec<(u32, i64)> =
                valid_upgrades.iter().map(|&(did, _, m, _)| (did, m)).collect();
            let debit_res = runtime
                .store
                .lock()
                .map_err(|_| std::io::Error::new(std::io::ErrorKind::Other, "store lock poisoned"))
                .and_then(|mut st| {
                    st.upgrade_castle_doors_atomic(i64::from(castle_id), total_cost, &persist_rows)
                });
            let new_treasury = match debit_res {
                Ok(t) => t,
                Err(err) => {
                    castle_service_fail(state, conn_id, npc_obj, &err.to_string(), outbound);
                    return;
                }
            };
            if let Some(c) = state.sim.sieges.iter_mut().find(|c| c.id == castle_id) {
                c.treasury = new_treasury;
            }
            let mut upgraded = Vec::with_capacity(valid_upgrades.len());
            for &(_, oid, _, new_max) in &valid_upgrades {
                if let Some(door) = state.npc_world.siege_runtime.doors.get_mut(&oid) {
                    door.max_hp = new_max;
                    // Preserve current HP on reinforcement (no free repair of damaged doors).
                    door.hp = door.hp.min(new_max);
                    upgraded.push(door.clone());
                }
            }
            for door in &upgraded {
                broadcast_door_status(state, door, Some(char_id as u32), outbound);
            }
            format!(
                "Reinforced {} castle door(s) to {}% HP (cost {total_cost} Adena).",
                upgraded.len(),
                mult * 100
            )
        }
        "door_repair" => {
            if !is_leader && (clan_privs & CLAN_PRIV_CS_OPEN_DOOR) == 0 {
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "You lack privilege to repair castle gates.",
                    outbound,
                );
                return;
            }
            ensure_castle_doors(state, castle_id);
            let catalog_doors = castle_doors_def(castle_id);
            let door_ids: Vec<u32> = match parts.get(2).copied() {
                Some("all") => catalog_doors.iter().map(|d| d.id).collect(),
                Some(raw_id) => match raw_id.parse::<u32>() {
                    Ok(did) if catalog_doors.iter().any(|d| d.id == did) => vec![did],
                    _ => {
                        castle_service_fail(state, conn_id, npc_obj, "Invalid castle door id.", outbound);
                        return;
                    }
                },
                None => {
                    castle_service_fail(state, conn_id, npc_obj, "Missing castle door id.", outbound);
                    return;
                }
            };
            let mut to_repair = Vec::new();
            let mut total_cost = 0i64;
            for did in door_ids {
                if let Some(&oid) = state.npc_world.siege_runtime.door_by_catalog_id.get(&did) {
                    if let Some(door) = state.npc_world.siege_runtime.doors.get(&oid) {
                        let c = castle_door_repair_cost(door.hp, door.max_hp);
                        if c > 0 {
                            to_repair.push(oid);
                            total_cost = total_cost.saturating_add(c);
                        }
                    }
                }
            }
            if to_repair.is_empty() || total_cost <= 0 {
                "All selected castle doors are already at full HP.".to_string()
            } else {
                let debit_res = runtime
                    .store
                    .lock()
                    .map_err(|_| std::io::Error::new(std::io::ErrorKind::Other, "store lock poisoned"))
                    .and_then(|mut st| st.castle_treasury_debit_atomic(i64::from(castle_id), total_cost));
                let new_treasury = match debit_res {
                    Ok(t) => t,
                    Err(err) => {
                        castle_service_fail(state, conn_id, npc_obj, &err.to_string(), outbound);
                        return;
                    }
                };
                if let Some(c) = state.sim.sieges.iter_mut().find(|c| c.id == castle_id) {
                    c.treasury = new_treasury;
                }
                let mut repaired = Vec::new();
                for oid in to_repair {
                    if let Some(door) = state.npc_world.siege_runtime.doors.get_mut(&oid) {
                        door.hp = door.max_hp;
                        repaired.push(door.clone());
                    }
                }
                for door in &repaired {
                    broadcast_door_status(state, door, Some(char_id as u32), outbound);
                }
                format!(
                    "Repaired {} castle door(s) (cost {total_cost} Adena).",
                    repaired.len()
                )
            }
        }
        "banish_outsiders" => {
            if !is_leader && (clan_privs & CLAN_PRIV_CS_DISMISS) == 0 {
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "You lack privilege to banish outsiders.",
                    outbound,
                );
                return;
            }
            let Some(zone) = castle_grounds_zone(castle_id) else {
                castle_service_fail(state, conn_id, npc_obj, "Castle grounds unavailable.", outbound);
                return;
            };
            let (tx, ty, tz) = castle_town_eject_coords(castle_id);
            let owner_clan = state
                .sim
                .sieges
                .iter()
                .find(|c| c.id == castle_id)
                .and_then(|c| c.owner_clan_id)
                .unwrap_or(0);
            let mut targets: Vec<(i64, u64)> = state
                .sessions
                .iter()
                .filter_map(|(&cid, s)| {
                    if s.phase != ConnPhase::InWorld {
                        return None;
                    }
                    let actor = s.actor.as_ref()?;
                    if actor.clan_id > 0 && actor.clan_id == owner_clan {
                        return None;
                    }
                    let snap = state.hot_world.get_entity(actor.char_id as u32)?;
                    zone_contains(zone, f64::from(snap.x), f64::from(snap.y), f64::from(snap.z))
                        .then_some((actor.char_id, cid))
                })
                .collect();
            targets.sort_by_key(|&(char_id, _)| char_id);
            let count = targets.len();
            let aoi_radius = state.npc_world.aoi_radius;
            let show_lvl = state.npc_world.show_monster_level;
            for (_, target_conn) in targets {
                super::teleport::teleport_to_with_deps(
                    &runtime.world_data,
                    &runtime.store,
                    state,
                    target_conn,
                    tx,
                    ty,
                    tz,
                    0,
                    true,
                    aoi_radius,
                    show_lvl,
                    outbound,
                );
            }
            format!("Banished {count} outsider(s) from the castle.")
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
        "wyvern_mount" => {
            let (mount_npc_id, mounted_ctrl_id) = state
                .sessions
                .get(&conn_id)
                .map_or((0, None), |s| (s.mount_npc_id, s.mounted_pet_control_item_id));
            let already_on_wyvern = mount_npc_id == WYVERN_NPC_ID;
            let is_mounted_strider = u32::try_from(mount_npc_id)
                .is_ok_and(super::summon::is_strider_npc_id);
            let (strider_level, crystal_count) = runtime
                .store
                .lock()
                .ok()
                .map_or((0, 0), |st| {
                    let level = if is_mounted_strider {
                        mounted_ctrl_id
                            .and_then(|oid| st.load_pet_data(oid).ok().flatten())
                            .filter(|rec| super::summon::is_strider_npc_id(rec.npc_id))
                            .map_or(0, |rec| rec.level)
                    } else {
                        0
                    };
                    let crystals = st
                        .character_by_id(char_id)
                        .map_or(0, |ch| {
                            ch.items
                                .iter()
                                .filter(|it| {
                                    it.self_id == WYVERN_MOUNT_CRYSTAL_ID
                                        && !it.equipped
                                        && it.amount > 0
                                })
                                .fold(0i64, |acc, it| acc.saturating_add(it.amount))
                        });
                    (level, crystals)
                });
            if let Err(msg) = check_wyvern_mount(
                true,
                is_leader,
                already_on_wyvern,
                is_mounted_strider,
                strider_level,
                crystal_count,
            ) {
                castle_service_fail(state, conn_id, npc_obj, msg, outbound);
                return;
            }
            let consume_res = runtime.store.lock().map_err(|_| {
                std::io::Error::new(std::io::ErrorKind::Other, "store lock poisoned")
            }).and_then(|mut st| {
                st.consume_item_atomic(char_id, WYVERN_MOUNT_CRYSTAL_ID, WYVERN_MOUNT_CRYSTAL_COUNT)
            });
            if consume_res.is_err() {
                castle_service_fail(
                    state,
                    conn_id,
                    npc_obj,
                    "You need 10 Crystals (B-Grade) to ride a Wyvern.",
                    outbound,
                );
                return;
            }
            if let Some(session) = state.sessions.get_mut(&conn_id) {
                session.mount_npc_id = WYVERN_NPC_ID;
                if let Some(actor) = session.actor.as_mut() {
                    actor.mount_npc_id = WYVERN_NPC_ID;
                }
            }
            let ride_pkt = encode_ride(char_id as i32, true, WYVERN_NPC_ID);
            super::broadcast_to_player_and_viewers(state, conn_id, &ride_pkt, outbound);
            super::effects::refresh_player_after_effect_change(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                state.wall_clock.now_ms(),
                true,
                outbound,
            );
            send_inventory_refresh(&runtime.store, state, conn_id, char_id, outbound);
            let html = render_wyvern_manager_html(castle_id, true, "You mounted a Wyvern.");
            send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
            return;
        }
        "wyvern_dismount" => {
            if !try_dismount_wyvern_with_refresh(
                Some((&runtime.world_data, &runtime.store)),
                state,
                conn_id,
                state.wall_clock.now_ms(),
                outbound,
            ) {
                castle_service_fail(state, conn_id, npc_obj, "You are not riding a Wyvern.", outbound);
                return;
            }
            let html = render_wyvern_manager_html(castle_id, false, "You dismounted the Wyvern.");
            send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
            return;
        }
        _ => {
            castle_service_fail(state, conn_id, npc_obj, "Unknown chamberlain action.", outbound);
            return;
        }
    };
    let svc = runtime.world_data.castle_services.castle(castle_id);
    let talk_self_id = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.active_npc_talk.as_ref().map(|t| t.self_id))
        .unwrap_or(0);
    let html = if let Ok(st) = runtime.store.lock() {
        let is_owner = is_castle_owner(state, castle_id, clan_id);
        render_chamberlain_html(
            &runtime.world_data,
            state,
            &st,
            castle_id,
            talk_self_id,
            is_owner,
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
            ends_at: 7_200_000,
            lead_ms: 0,
            interval_ms: 1,
            duration_ms: 7_200_000,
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

        // Positive control: owner buys HP recovery Lv.1 atomically (C4 fee 1000 Adena).
        out.clear();
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "func_buy", "3", "1"], &mut out);
        {
            let st = runtime.store.lock().unwrap();
            let row = st.castle_function(1, CASTLE_FUNC_HP_REGEN).unwrap().expect("HP func persisted");
            assert_eq!(row.level, 1);
            assert_eq!(row.rate, 80);
            assert_eq!(row.lease, 1_000);
            let ch = st.character_by_id(owner_id).unwrap();
            let adena: i64 = ch.items.iter().filter(|i| i.self_id == ADENA_ITEM_ID).map(|i| i.amount).sum();
            assert_eq!(adena, 9_000);
        }

        // Negative control: insufficient Adena leaves DB untouched (MP Lv.4 costs 20,000; owner has 9,000).
        out.clear();
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "func_buy", "4", "4"], &mut out);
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
            ends_at: 7_200_000,
            lead_ms: 0,
            interval_ms: 1,
            duration_ms: 7_200_000,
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

        // Pick Gludio's west outer door leaf (19210001, x=-18416) deterministically so the LOS
        // checks below always target the toggled leaf instead of HashMap iteration order.
        let outer_oid = *state
            .npc_world
            .siege_runtime
            .door_by_catalog_id
            .get(&19_210_001)
            .expect("Gludio outer door 19210001 must be hydrated");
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
        let (idx, bytes) = super::super::geodata::NativeGeodata::test_region_with_wall_block(-2787, -2787, -25000, 100000);
        state.geodata.register_test_region(19, 21, idx, bytes).unwrap();
        assert!(
            state.geodata.has_line_of_sight((-18416, 112965, -2787), (-18416, 113165, -2787)),
            "peacetime-opened castle door must clear geodata LOS barrier"
        );
        // Negative control: untouched sibling outer leaf (19210002, x=-18284) must stay blocked.
        assert!(
            !state.geodata.has_line_of_sight((-18284, 112965, -2787), (-18284, 113165, -2787)),
            "untouched closed sibling castle door leaf must keep geodata LOS barrier"
        );

        // Starting siege while gate was left open in peace MUST reset door closed, restore HP,
        // re-arm geodata barrier, and emit DoorStatusUpdate (0x4d) with attackable=true.
        state.npc_world.siege_runtime.doors.get_mut(&outer_oid).unwrap().hp = outer_door.max_hp / 2;
        state.sim.sieges[0].active = true;
        state.npc_world.siege_runtime.next_tick_ms = 0;
        out.clear();
        tick_siege_structures(&runtime.world_data, &runtime.store, &mut state, 1_000, &mut out);
        let reset_door = state.npc_world.siege_runtime.doors.get(&outer_oid).unwrap();
        assert!(!reset_door.open, "siege start must close doors opened during peacetime");
        assert_eq!(reset_door.hp, outer_door.max_hp, "siege start must restore door HP");
        assert!(
            !state.geodata.has_line_of_sight((-18416, 112965, -2787), (-18416, 113165, -2787)),
            "siege start must re-arm geodata barrier for closed castle door"
        );
        let saw_attackable_update = out.iter().any(|cmd| match cmd {
            OutboundCmd::Send(2, frame) => l2_c4_protocol::unframe_body(frame).ok().is_some_and(|b| {
                b.len() >= 29
                    && b[0] == 0x4d
                    && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == outer_oid as i32
                    && i32::from_le_bytes([b[5], b[6], b[7], b[8]]) == 1
                    && i32::from_le_bytes([b[13], b[14], b[15], b[16]]) == 1
            }),
            _ => false,
        });
        assert!(saw_attackable_update, "siege start must emit closed attackable DoorStatusUpdate (0x4d)");

        // Activate siege: door damage/destroy emits DoorStatusUpdate (0x4d) and opens door.
        state.sim.sieges[0].active = true;
        out.clear();
        // Membership alone is insufficient at the test actor's remote spawn (0,0,0).
        assert_eq!(apply_damage_to_door(&mut state, attacker_id as u32, outer_oid, 5_000, &mut out), 0);
        assert!(out.is_empty());
        assert!(state.hot_world.set_position(
            attacker_id as u32, outer_door.x as f32, outer_door.y as f32 + 60., outer_door.z as f32,
        ));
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
        assert!(place_siege_hq(&runtime.world_data, &runtime.store, &mut state, 3, 1, HEADQUARTERS as u32, true, &mut out).is_err());
        // Positive control: leader places HQ (247) -> 50,000 HP override & unlocks location == 3 restart.
        let _ = runtime
            .world_data
            .npc_templates
            .get(&SIEGE_HQ_NPC_ID)
            .expect("NPC 12024 template must be loaded");
        let hq_oid = place_siege_hq(&runtime.world_data, &runtime.store, &mut state, 2, 1, HEADQUARTERS as u32, true, &mut out)
            .expect("leader places HQ");
        let spawned_hq = state.hot_world.get_entity(hq_oid).expect("spawned HQ entity");
        assert_eq!(f64::from(spawned_hq.max_hp), 50_000.0, "HQ 247 HP must use canonical 50,000 override");
        assert!(is_passive_siege_structure(&state, hq_oid), "HQ flag must not retaliate");
        super::combat::enter_npc_combat_for_siege_test(&mut state, hq_oid, attacker_id as u32, 1_500, &mut out);
        assert!(
            state.npc_world.npcs.get(&hq_oid).is_some_and(|n| n.combat.is_none()),
            "attacking HQ flag must not put it into NPC retaliation combat"
        );
        // Negative controls: duplicate HQ and water ground rejected.
        assert!(place_siege_hq(&runtime.world_data, &runtime.store, &mut state, 2, 1, HEADQUARTERS as u32, true, &mut out).is_err());
        assert!(place_siege_hq(&runtime.world_data, &runtime.store, &mut state, 2, 1, ADVANCED_HEADQUARTERS as u32, true, &mut out).is_err());
        assert!(place_siege_hq(&runtime.world_data, &runtime.store, &mut state, 2, 1, HEADQUARTERS as u32, false, &mut out).is_err());
        assert!(can_restart_at_hq(&state, atk_clan, hq_x, hq_y, hq_z).is_some());
        assert_eq!(siege_restart_info(&state, atk_clan, hq_x, hq_y, hq_z).0, "headquarters");
        // Destroy HQ -> location == 3 locked again.
        on_siege_npc_killed(&mut state, hq_oid, 2_000);
        assert!(can_restart_at_hq(&state, atk_clan, hq_x, hq_y, hq_z).is_none());
        assert_ne!(siege_restart_info(&state, atk_clan, hq_x, hq_y, hq_z).0, "headquarters");

        // Holy Artifact / Seal of Ruler (246).
        let art = state.npc_world.siege_runtime.artifacts.get(&1).unwrap()[0].clone();
        // Negative control: out of effective range (>400) rejected on completion.
        let _ = state.hot_world.set_position(attacker_id as u32, (art.x + 401.0) as f32, art.y as f32, art.z as f32);
        assert!(cast_seal_of_ruler(&runtime.world_data, &runtime.store, &mut state, 2, art.object_id, true, &mut out).is_err());
        // Negative control: non-leader in range rejected.
        let _ = state.hot_world.set_position(member_id as u32, art.x as f32, art.y as f32, art.z as f32);
        assert!(cast_seal_of_ruler(&runtime.world_data, &runtime.store, &mut state, 3, art.object_id, true, &mut out).is_err());
        // Positive control: leader within effective range (250 <= 400) with outer door breached captures castle.
        let _ = state.hot_world.set_position(attacker_id as u32, (art.x + 250.0) as f32, art.y as f32, art.z as f32);
        let captured = cast_seal_of_ruler(&runtime.world_data, &runtime.store, &mut state, 2, art.object_id, true, &mut out)
            .expect("seal succeeds within effective range");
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
            assert_eq!(row.battle_ends_at, Some(state.sim.sieges[0].ends_at));
        }

        // Second-siege reset: ending siege despawns guards/towers/HQs, re-starting spawns fresh alive towers (30_000 ms delay).
        state.sim.sieges[0].active = false;
        state.npc_world.siege_runtime.next_tick_ms = 0;
        tick_siege_structures(&runtime.world_data, &runtime.store, &mut state, due_ms2 + 2_000, &mut out);
        assert!(state.npc_world.siege_runtime.guards.is_empty());
        assert!(state.npc_world.siege_runtime.towers.is_empty());
        assert!(state.npc_world.siege_runtime.former_owners.get(&1).is_none());
        assert!(state.npc_world.siege_runtime.original_owners.get(&1).is_none());
        assert!(state.npc_world.siege_runtime.battle_ends_at.get(&1).is_none());
        {
            let st = runtime.store.lock().unwrap();
            let owners = st.load_castle_ownership().unwrap();
            let row = owners.iter().find(|r| r.castle_id == 1).expect("persisted ownership after siege end");
            assert_eq!(row.owner_clan_id, atk_clan);
            assert!(row.former_owners.is_empty(), "former_owners must clear on siege end");
            assert_eq!(row.original_owner, None, "original_owner must clear on siege end");
            assert_eq!(row.battle_ends_at, None, "battle_ends_at must clear on siege end");
        }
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
            ends_at: 7_200_000,
            lead_ms: 0,
            interval_ms: 1,
            duration_ms: 7_200_000,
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
            render_chamberlain_html(&runtime.world_data, &state, &st, 1, 12252, true, svc, "", state.epoch_now_ms())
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

        // Bow swing on castle door consumes grade-matched (NG) equipped arrow stack and leaves unequipped D-grade stack untouched.
        let (unequipped_arrow_id, equipped_arrow_id) = {
            let mut st = runtime.store.lock().unwrap();
            let uneq = st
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
            let eq = st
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

        // Boot hydration restores former_owners, original_owners, and battle_ends_at from SQLite.
        {
            let mut st = runtime.store.lock().unwrap();
            st.save_castle_ownership_atomic(1, owner_clan, &[999, 888], Some(999), Some(5_000), false)
                .unwrap();
        }
        let mut fresh_rt = SiegeRuntimeState::default();
        hydrate_castle_ownership_into_runtime(&runtime.store, &mut fresh_rt, 4_000);
        assert_eq!(fresh_rt.former_owners.get(&1), Some(&vec![999, 888]));
        assert_eq!(fresh_rt.original_owners.get(&1), Some(&999));
        assert_eq!(fresh_rt.battle_ends_at.get(&1), Some(&5_000));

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
        let _ = place_siege_hq(&runtime.world_data, &runtime.store, &mut state, 3, 1, HEADQUARTERS as u32, true, &mut out).unwrap();
        assert!(validate_siege_skill_target(&runtime.world_data, &runtime.store, &mut state, 3, HEADQUARTERS as u32, atk_id as u32).is_err());

        // Capture castle via Seal -> clears prior castle_functions row and despawns HQ!
        let _ = apply_damage_to_door(&mut state, atk_id as u32, first_door_oid, door_snap.max_hp as i32, &mut out);
        let art = state.npc_world.siege_runtime.artifacts.get(&1).unwrap()[0].clone();
        // Cast-start enforces cast_range 85: 86 rejected, 85 accepted (requires known_npcs).
        state.sessions.get_mut(&3).unwrap().known_npcs.insert(art.object_id);
        let _ = state.hot_world.set_position(atk_id as u32, (art.x + 86.0) as f32, art.y as f32, art.z as f32);
        assert!(validate_siege_skill_target(&runtime.world_data, &runtime.store, &mut state, 3, SEAL as u32, art.object_id).is_err());
        let _ = state.hot_world.set_position(atk_id as u32, (art.x + 85.0) as f32, art.y as f32, art.z as f32);
        assert!(validate_siege_skill_target(&runtime.world_data, &runtime.store, &mut state, 3, SEAL as u32, art.object_id).is_ok());
        assert!(cast_seal_of_ruler(&runtime.world_data, &runtime.store, &mut state, 3, art.object_id, true, &mut out).unwrap());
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
    fn d7_advanced_hq_326_fees_limits_ally_guard_and_tax_report() {
        let (_tmp, runtime) = setup_clan_runtime("d7_siege_parity");
        let mut state = runtime.state.lock().unwrap();

        // Exact C4 chamberlain function fees (Teleport Lv.2 must be 14_000, not 100_000).
        assert_eq!(castle_function_spec(CASTLE_FUNC_TELEPORT, 1), Some((7_000, 1)));
        assert_eq!(castle_function_spec(CASTLE_FUNC_TELEPORT, 2), Some((14_000, 2)));
        assert_eq!(castle_function_spec(CASTLE_FUNC_SUPPORT, 2), Some((21_000, 2)));
        assert_eq!(castle_function_spec(CASTLE_FUNC_SUPPORT, 4), Some((52_000, 4)));
        assert_eq!(castle_function_spec(CASTLE_FUNC_HP_REGEN, 1), Some((1_000, 80)));
        assert_eq!(castle_function_spec(CASTLE_FUNC_MP_REGEN, 3), Some((13_750, 30)));
        assert_eq!(castle_function_spec(CASTLE_FUNC_EXP_RESTORE, 1), Some((9_000, 15)));
        assert_eq!(castle_function_lease_ms(CASTLE_FUNC_TELEPORT), 7 * 86_400 * 1_000);
        assert_eq!(castle_function_lease_ms(CASTLE_FUNC_HP_REGEN), 86_400 * 1_000);

        let owner_id = spawn_clan_player(&runtime, &mut state, 1, "headless-account-1", "HeadlessOwn", 60);
        let ally_id = spawn_clan_player(&runtime, &mut state, 2, "headless-account-2", "HeadlessAlly", 60);
        let atk_id = spawn_clan_player(&runtime, &mut state, 3, "headless-account-3", "HeadlessAtk", 60);
        let now = state.epoch_now_ms();
        let (owner_clan, ally_clan, atk_clan) = {
            let mut st = runtime.store.lock().unwrap();
            let c1 = st.create_clan("headless-owner", owner_id).unwrap();
            let c2 = st.create_clan("headless-ally", ally_id).unwrap();
            let c3 = st.create_clan("headless-atk", atk_id).unwrap();
            st.set_clan_level(c1.id, 5).unwrap();
            st.set_clan_level(c2.id, 4).unwrap();
            st.set_clan_level(c3.id, 4).unwrap();
            let ally = st.create_alliance("HeadlessAlliance", c1.id, now).unwrap();
            st.add_clan_to_alliance(ally.id, c2.id).unwrap();
            (c1.id, c2.id, c3.id)
        };
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = owner_clan;
        state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap().clan_id = ally_clan;
        state.sessions.get_mut(&3).unwrap().actor.as_mut().unwrap().clan_id = atk_clan;
        state.sim.sieges.push(CastleState {
            id: 1,
            name: "Gludio".to_string(),
            owner_clan_id: Some(owner_clan),
            attacker_clan_id: None,
            registrations: Vec::new(),
            active: false,
            starts_at: now + 86_400_000 * 7,
            ends_at: now + 86_400_000 * 7 + 7_200_000,
            lead_ms: 86_400_000,
            interval_ms: 14 * 86_400_000,
            duration_ms: 7_200_000,
            score: 0.0,
            tax_percent: 15,
            treasury: 0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            route: None,
            route_requested: false,
        });
        state.sim.sieges.push(CastleState {
            id: 3,
            name: "Giran".to_string(),
            owner_clan_id: Some(owner_clan),
            attacker_clan_id: None,
            registrations: Vec::new(),
            active: false,
            starts_at: now + 86_400_000 * 7,
            ends_at: now + 86_400_000 * 7 + 7_200_000,
            lead_ms: 86_400_000,
            interval_ms: 14 * 86_400_000,
            duration_ms: 7_200_000,
            score: 0.0,
            tax_percent: 15,
            treasury: 0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            route: None,
            route_requested: false,
        });
        state.sim.sieges.push(CastleState {
            id: 5,
            name: "Aden".to_string(),
            owner_clan_id: None,
            attacker_clan_id: None,
            registrations: Vec::new(),
            active: false,
            starts_at: now + 86_400_000 * 7,
            ends_at: now + 86_400_000 * 7 + 7_200_000,
            lead_ms: 86_400_000,
            interval_ms: 14 * 86_400_000,
            duration_ms: 7_200_000,
            score: 0.0,
            tax_percent: 15,
            treasury: 0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            route: None,
            route_requested: false,
        });

        // Tax report: Aden unowned -> Giran keeps 250; Aden owned -> 125 tribute / 125 retained.
        let rep_unowned = castle_tax_report_summary(&state, 3, 1000).unwrap();
        assert_eq!((rep_unowned.gross, rep_unowned.parent_tribute, rep_unowned.child_temporary_income), (250, 0, 250));
        state.sim.sieges[2].owner_clan_id = Some(owner_clan);
        let rep_owned = castle_tax_report_summary(&state, 3, 1000).unwrap();
        assert_eq!((rep_owned.gross, rep_owned.parent_tribute, rep_owned.child_temporary_income), (250, 125, 125));
        let _ = state.hot_world.set_position(owner_id as u32, 0.0, 0.0, 0.0);
        spawn_talk_npc_at(&runtime, &mut state, 1_900_050, 12252, 5.0, 5.0, 0.0);
        set_active_talk(&mut state, 1, 1_900_050, 12252);
        let mut out = Vec::new();
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "tax_report", "1000"], &mut out);
        let html_cmd = out
            .iter()
            .find_map(|c| match c {
                OutboundCmd::Send(1, framed) if framed.len() >= 9 && framed[2] == 0x0f => {
                    Some(&framed[2..])
                }
                _ => None,
            })
            .expect("tax report html");
        let units: Vec<u16> = html_cmd[5..]
            .chunks_exact(2)
            .map(|b| u16::from_le_bytes([b[0], b[1]]))
            .take_while(|&u| u != 0)
            .collect();
        let text = String::from_utf16_lossy(&units);
        assert!(text.contains("gross=600, parent_tribute=150, castle_share=450"), "got {text}");
        assert!(text.contains("seven-signs certificate_menu"), "chamberlain HTML must link Dawn certificates: {text}");

        let extract_html = |cmds: &[OutboundCmd], cid: u64| -> String {
            let cmd = cmds.iter().find_map(|c| match c {
                OutboundCmd::Send(c_id, framed) if *c_id == cid && framed.len() >= 9 && framed[2] == 0x0f => {
                    Some(&framed[2..])
                }
                _ => None,
            }).unwrap_or(&[]);
            if cmd.len() < 5 { return String::new(); }
            let u: Vec<u16> = cmd[5..].chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|&x| x != 0).collect();
            String::from_utf16_lossy(&u)
        };
        // Ally-attacker guard on Gludio herald (12253). In C4 a clan owns at most one castle.
        state.sim.sieges[1].owner_clan_id = None;
        state.sim.sieges[2].owner_clan_id = None;
        state.sim.config.sieges.enabled = true;
        let _ = state.hot_world.set_position(ally_id as u32, 0.0, 0.0, 0.0);
        let _ = state.hot_world.set_position(atk_id as u32, 0.0, 0.0, 0.0);
        spawn_talk_npc_at(&runtime, &mut state, 1_900_051, 12253, 5.0, 5.0, 0.0);
        set_active_talk(&mut state, 2, 1_900_051, 12253);
        set_active_talk(&mut state, 3, 1_900_051, 12253);
        set_active_talk(&mut state, 1, 1_900_051, 12253);
        out.clear();
        siege_bypass(&runtime, &mut state, 2, &["castle-siege", "attack"], &mut out);
        let ally_html = extract_html(&out, 2);
        assert!(ally_html.contains("Clans allied with the castle owner"), "expected ally refusal, got: {ally_html}");
        assert!(state.sim.sieges[0].registrations.is_empty(), "ally clan must not register as attacker");

        // Owner clan attack request reports automatic defender status.
        out.clear();
        siege_bypass(&runtime, &mut state, 1, &["castle-siege", "attack"], &mut out);
        let owner_html = extract_html(&out, 1);
        assert!(owner_html.contains("automatically a defender"), "expected owner notice, got: {owner_html}");

        // Attacker clan registers validly, ally requests defend -> owner approves -> becomes defender.
        out.clear();
        siege_bypass(&runtime, &mut state, 3, &["castle-siege", "attack"], &mut out);
        let atk_html = extract_html(&out, 3);
        assert_eq!(state.sim.sieges[0].registrations, vec![(atk_clan, "attacker".to_string())], "atk_html={atk_html}");
        out.clear();
        siege_bypass(&runtime, &mut state, 2, &["castle-siege", "defend"], &mut out);
        assert!(state.sim.sieges[0].registrations.contains(&(ally_clan, "defender_pending".to_string())));
        let defend_html = extract_html(&out, 2);
        assert!(!defend_html.contains("Request defender registration"), "registered clan must not see defend link: {defend_html}");
        let persisted_pending = runtime.store.lock().unwrap().load_castle_siege_registrations().unwrap();
        assert!(
            persisted_pending.get(&1).is_some_and(|r| r.contains(&(ally_clan, "defender_pending".to_string()))),
            "defender_pending must persist to SQLite: {persisted_pending:?}"
        );
        out.clear();
        siege_bypass(&runtime, &mut state, 1, &["castle-siege", "status"], &mut out);
        let owner_status_html = extract_html(&out, 1);
        assert!(
            owner_status_html.contains(&format!("castle-siege approve {ally_clan}")),
            "owner herald HTML must show pending defender approve link: {owner_status_html}"
        );
        out.clear();
        siege_bypass(&runtime, &mut state, 1, &["castle-siege", "approve", &ally_clan.to_string()], &mut out);
        assert!(state.sim.sieges[0].registrations.contains(&(ally_clan, "defender".to_string())));
        let persisted_approved = runtime.store.lock().unwrap().load_castle_siege_registrations().unwrap();
        assert!(
            persisted_approved.get(&1).is_some_and(|r| r.contains(&(ally_clan, "defender".to_string()))),
            "approved defender must persist to SQLite: {persisted_approved:?}"
        );

        // Advanced HQ (326) spawns with double HP (100_000).
        state.sim.sieges[0].active = true;
        let (hq_x, hq_y, hq_z) = (-21_500.0, 115_500.0, -2_800.0);
        let _ = state.hot_world.set_position(atk_id as u32, hq_x as f32, hq_y as f32, hq_z as f32);
        let adv_oid = place_siege_hq(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            3,
            1,
            ADVANCED_HEADQUARTERS as u32,
            true,
            &mut out,
        )
        .expect("leader places advanced HQ 326");
        let adv_ent = state.hot_world.get_entity(adv_oid).unwrap();
        assert_eq!(f64::from(adv_ent.max_hp), 100_000.0, "Advanced HQ 326 must have 2x base HQ HP (100,000)");

        // Skill 326 resolves as siegeFlag (not damage), so live casting reaches apply_siege_skill_landing without soulshot charge.
        let sem326 = l2_skills_core::skill_rules::resolve_rule(
            ADVANCED_HEADQUARTERS,
            1,
            "Build Advanced Headquarters",
            1.0,
            0.0,
            false,
            -1.0,
        );
        assert_eq!(sem326.skill_type, "siegeFlag");
        assert_eq!(sem326.ss_boost, Some(0.0));
        assert_eq!(sem326.item_consume_id, Some(2131.0));
        assert_eq!(sem326.item_consume_count, Some(300.0));

        // Remote and dead clan leaders cannot mutate siege registrations via stale active_npc_talk.
        state.sim.sieges[0].active = false;
        state.sim.sieges[0].registrations.clear();
        let _ = state.hot_world.set_position(atk_id as u32, 5_000.0, 5_000.0, 0.0);
        out.clear();
        siege_bypass(&runtime, &mut state, 3, &["castle-siege", "attack"], &mut out);
        assert!(state.sim.sieges[0].registrations.is_empty(), "remote leader must not register");
        let _ = state.hot_world.set_position(atk_id as u32, 0.0, 0.0, 0.0);
        let _ = state.hot_world.set_flags(atk_id as u32, 0);
        out.clear();
        siege_bypass(&runtime, &mut state, 3, &["castle-siege", "attack"], &mut out);
        assert!(state.sim.sieges[0].registrations.is_empty(), "dead leader must not register");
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

    #[test]
    fn mid_siege_capture_flips_former_owner_and_original_defenders_to_attackers() {
        let mut runtime = SiegeRuntimeState::default();
        let mut castle = CastleState {
            id: 1,
            name: "Gludio".to_string(),
            starts_at: 0,
            ends_at: 1000,
            active: true,
            owner_clan_id: Some(100),
            attacker_clan_id: None,
            tax_percent: 15,
            treasury: 0,
            registrations: vec![(200, "defender".to_string()), (300, "attacker".to_string())],
            score: 0.0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            interval_ms: 1000,
            lead_ms: 100,
            duration_ms: 1000,
            route: None,
            route_requested: false,
        };
        assert_eq!(siege_side(&castle, &runtime, 100), Some(SiegeFaction::Defender));
        assert_eq!(siege_side(&castle, &runtime, 200), Some(SiegeFaction::Defender));
        assert_eq!(siege_side(&castle, &runtime, 300), Some(SiegeFaction::Attacker));
        // Simulate mid-siege Seal of Ruler capture by clan 300.
        runtime.original_owners.entry(1).or_insert(100);
        runtime.former_owners.insert(1, vec![100]);
        castle.owner_clan_id = Some(300);
        castle.registrations.retain(|(id, _)| *id != 300);
        assert_eq!(siege_side(&castle, &runtime, 300), Some(SiegeFaction::Defender));
        assert_eq!(siege_side(&castle, &runtime, 100), Some(SiegeFaction::Attacker));
        assert_eq!(siege_side(&castle, &runtime, 200), Some(SiegeFaction::Attacker));
        assert_eq!(siege_side(&castle, &runtime, 999), None);

        // Mid-siege peacetime safety: even if former_owners is populated, inactive castle grants no side.
        castle.active = false;
        assert_eq!(siege_side(&castle, &runtime, 100), None);
        assert_eq!(siege_side(&castle, &runtime, 200), Some(SiegeFaction::Defender));
    }

    #[test]
    fn siege_battle_owners_clear_on_end_and_survive_mid_siege_restart_hydration() {
        let (_tmp, runtime) = setup_clan_runtime("siege_former_owners_lifecycle");
        let mut state = runtime.state.lock().unwrap();
        let mut castle = CastleState {
            id: 1,
            name: "Gludio".to_string(),
            starts_at: 0,
            ends_at: 1000,
            active: true,
            owner_clan_id: Some(300),
            attacker_clan_id: None,
            tax_percent: 15,
            treasury: 0,
            registrations: vec![(200, "defender".to_string())],
            score: 0.0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            interval_ms: 1000,
            lead_ms: 100,
            duration_ms: 1000,
            route: None,
            route_requested: false,
        };
        // Mid-siege restart with persisted originalOwner + formerOwners + matching battleEndsAt.
        {
            let mut st = runtime.store.lock().unwrap();
            st.save_castle_ownership_atomic(1, 300, &[100], Some(100), Some(1_000), false)
                .unwrap();
        }
        let mut restarted = SiegeRuntimeState::default();
        hydrate_castle_ownership_into_runtime(&runtime.store, &mut restarted, 500);
        assert_eq!(restarted.former_owners.get(&1), Some(&vec![100]));
        assert_eq!(restarted.original_owners.get(&1), Some(&100));
        assert_eq!(restarted.battle_ends_at.get(&1), Some(&1_000));
        state.sim.sieges = vec![castle.clone()];
        state.npc_world.siege_runtime = restarted;
        reconcile_boot_battle_owners(&runtime.store, &mut state, 500);
        assert_eq!(state.npc_world.siege_runtime.former_owners.get(&1), Some(&vec![100]));
        assert_eq!(state.npc_world.siege_runtime.original_owners.get(&1), Some(&100));
        assert_eq!(siege_side(&castle, &state.npc_world.siege_runtime, 100), Some(SiegeFaction::Attacker));
        assert_eq!(siege_side(&castle, &state.npc_world.siege_runtime, 200), Some(SiegeFaction::Attacker));
        assert_eq!(siege_side(&castle, &state.npc_world.siege_runtime, 300), Some(SiegeFaction::Defender));

        // Legacy row without originalOwner or battleEndsAt falls back to former_owners.first()
        // when booted directly into an active siege, and clears when booted in peacetime.
        {
            let mut st = runtime.store.lock().unwrap();
            st.save_castle_ownership_atomic(1, 300, &[100], None, None, false)
                .unwrap();
        }
        let mut legacy_rt = SiegeRuntimeState::default();
        hydrate_castle_ownership_into_runtime(&runtime.store, &mut legacy_rt, 500);
        assert_eq!(legacy_rt.original_owners.get(&1), Some(&100));
        assert_eq!(legacy_rt.battle_ends_at.get(&1), None);
        state.npc_world.siege_runtime = legacy_rt;
        state.sim.sieges[0].active = true;
        reconcile_boot_battle_owners(&runtime.store, &mut state, 500);
        assert_eq!(siege_side(&castle, &state.npc_world.siege_runtime, 200), Some(SiegeFaction::Attacker));
        state.sim.sieges[0].active = false;
        reconcile_boot_battle_owners(&runtime.store, &mut state, 500);
        assert!(state.npc_world.siege_runtime.former_owners.get(&1).is_none());
        assert!(state.npc_world.siege_runtime.original_owners.get(&1).is_none());
        {
            let st = runtime.store.lock().unwrap();
            let row = st
                .load_castle_ownership()
                .unwrap()
                .into_iter()
                .find(|r| r.castle_id == 1)
                .expect("ownership row retained");
            assert_eq!(row.owner_clan_id, 300);
            assert!(row.former_owners.is_empty());
            assert_eq!(row.original_owner, None);
            assert_eq!(row.battle_ends_at, None);
        }

        // Offline restart after Siege #1 ended (now_ms >= battleEndsAt): hydration discards
        // and clears stale battle owners in SQLite before Siege #2 starts.
        {
            let mut st = runtime.store.lock().unwrap();
            st.save_castle_ownership_atomic(1, 300, &[100], Some(100), Some(1_000), false)
                .unwrap();
        }
        let mut expired_rt = SiegeRuntimeState::default();
        hydrate_castle_ownership_into_runtime(&runtime.store, &mut expired_rt, 1_500);
        assert!(expired_rt.former_owners.get(&1).is_none());
        assert!(expired_rt.original_owners.get(&1).is_none());
        assert!(expired_rt.battle_ends_at.get(&1).is_none());
        {
            let st = runtime.store.lock().unwrap();
            let row = st
                .load_castle_ownership()
                .unwrap()
                .into_iter()
                .find(|r| r.castle_id == 1)
                .expect("ownership row retained after expired boot");
            assert_eq!(row.owner_clan_id, 300);
            assert!(row.former_owners.is_empty());
            assert_eq!(row.original_owner, None);
            assert_eq!(row.battle_ends_at, None);
        }

        // Offline restart before battleEndsAt under peacetime schedule (e.g. default
        // first_start_ms = None jumping to next weekly window): cleared on boot reconciliation.
        {
            let mut st = runtime.store.lock().unwrap();
            st.save_castle_ownership_atomic(1, 300, &[100], Some(100), Some(1_000), false)
                .unwrap();
        }
        let mut peace_rt = SiegeRuntimeState::default();
        hydrate_castle_ownership_into_runtime(&runtime.store, &mut peace_rt, 500);
        state.npc_world.siege_runtime = peace_rt;
        state.sim.sieges[0].active = false;
        state.sim.sieges[0].starts_at = 10_000;
        state.sim.sieges[0].ends_at = 11_000;
        reconcile_boot_battle_owners(&runtime.store, &mut state, 500);
        assert!(state.npc_world.siege_runtime.former_owners.get(&1).is_none());
        assert!(state.npc_world.siege_runtime.original_owners.get(&1).is_none());
        assert!(state.npc_world.siege_runtime.battle_ends_at.get(&1).is_none());
        {
            let st = runtime.store.lock().unwrap();
            let row = st
                .load_castle_ownership()
                .unwrap()
                .into_iter()
                .find(|r| r.castle_id == 1)
                .expect("ownership row retained after peacetime boot");
            assert_eq!(row.owner_clan_id, 300);
            assert!(row.former_owners.is_empty());
            assert_eq!(row.original_owner, None);
            assert_eq!(row.battle_ends_at, None);
        }

        // Offline restart into a different active siege window (battleEndsAt != castle.ends_at):
        // cleared on boot reconciliation so stale Siege #1 owners cannot poison Siege #2.
        {
            let mut st = runtime.store.lock().unwrap();
            st.save_castle_ownership_atomic(1, 300, &[100], Some(100), Some(2_000), false)
                .unwrap();
        }
        let mut mismatched_rt = SiegeRuntimeState::default();
        hydrate_castle_ownership_into_runtime(&runtime.store, &mut mismatched_rt, 500);
        state.npc_world.siege_runtime = mismatched_rt;
        state.sim.sieges[0].active = true;
        state.sim.sieges[0].starts_at = 1_500;
        state.sim.sieges[0].ends_at = 3_000;
        reconcile_boot_battle_owners(&runtime.store, &mut state, 500);
        assert!(state.npc_world.siege_runtime.former_owners.get(&1).is_none());
        assert!(state.npc_world.siege_runtime.original_owners.get(&1).is_none());
        assert!(state.npc_world.siege_runtime.battle_ends_at.get(&1).is_none());
        assert_eq!(siege_side(&state.sim.sieges[0], &state.npc_world.siege_runtime, 100), None);
        assert_eq!(
            siege_side(&state.sim.sieges[0], &state.npc_world.siege_runtime, 200),
            Some(SiegeFaction::Defender)
        );
        {
            let st = runtime.store.lock().unwrap();
            let row = st
                .load_castle_ownership()
                .unwrap()
                .into_iter()
                .find(|r| r.castle_id == 1)
                .expect("ownership row retained after mismatched window boot");
            assert_eq!(row.owner_clan_id, 300);
            assert!(row.former_owners.is_empty());
            assert_eq!(row.original_owner, None);
            assert_eq!(row.battle_ends_at, None);
        }

        // Siege end clears battle-scoped former_owners, original_owners & battle_ends_at in
        // memory and SQLite, preserving owner_clan_id = 300.
        {
            let mut st = runtime.store.lock().unwrap();
            st.save_castle_ownership_atomic(1, 300, &[100], Some(100), Some(1_000), false)
                .unwrap();
        }
        let mut end_rt = SiegeRuntimeState::default();
        hydrate_castle_ownership_into_runtime(&runtime.store, &mut end_rt, 500);
        state.npc_world.siege_runtime = end_rt;
        let mut out = Vec::new();
        cleanup_castle_on_siege_end(&runtime.store, &mut state, 1, &mut out);
        assert!(state.npc_world.siege_runtime.former_owners.get(&1).is_none());
        assert!(state.npc_world.siege_runtime.original_owners.get(&1).is_none());
        assert!(state.npc_world.siege_runtime.battle_ends_at.get(&1).is_none());
        {
            let st = runtime.store.lock().unwrap();
            let row = st
                .load_castle_ownership()
                .unwrap()
                .into_iter()
                .find(|r| r.castle_id == 1)
                .expect("ownership row retained");
            assert_eq!(row.owner_clan_id, 300);
            assert!(row.former_owners.is_empty());
            assert_eq!(row.original_owner, None);
            assert_eq!(row.battle_ends_at, None);
        }

        // Subsequent Siege #2: former owner 100 is unregistered (None) unless registered;
        // when registered as defender for new owner 300, it must resolve to Defender.
        castle.active = true;
        castle.registrations = vec![(200, "defender".to_string())];
        assert_eq!(siege_side(&castle, &state.npc_world.siege_runtime, 100), None);
        assert_eq!(
            siege_side(&castle, &state.npc_world.siege_runtime, 200),
            Some(SiegeFaction::Defender)
        );
        castle.registrations.push((100, "defender".to_string()));
        assert_eq!(
            siege_side(&castle, &state.npc_world.siege_runtime, 100),
            Some(SiegeFaction::Defender)
        );
    }

    #[test]
    fn wyvern_mount_syncs_userinfo_charinfo_and_clears_on_death() {
        let (world, store, mut state, conn_id, player_id) = super::super::manor::tests::setup_fixture();
        let ch = store.lock().unwrap().character_by_id(i64::from(player_id)).unwrap();
        let ctx_on = super::super::packets::PlayerStatContext {
            expand_inventory_level: 0,
            use_computed_stats: true,
            private_store_type: 0,
            seated: false,
            walking: false,
            moving: false,
            mods: &l2_hot_combat_core::EffectStatModifiers::default(),
            abnormal_mask: 0,
            effects: &[],
            now_ms: 0,
            pvp_flag: 0,
            siege_relation: 0,
            is_noble: false,
            is_hero: false,
            is_night: None,
            mount_npc_id: WYVERN_NPC_ID,
            cubics: &[],
        };
        let (ui_pkt, view, _, _, _) =
            super::super::packets::build_user_info_and_view_with_context(&ch, &world, &ctx_on);
        assert_eq!(view.mount_npc_id, WYVERN_NPC_ID);
        let ci_pkt = super::super::packets::build_char_info_packet(&view, 0, 0, 0, false);
        assert_eq!(ui_pkt[0], 0x04);
        assert_eq!(ci_pkt[0], 0x03);
        let expected_npc = (1_000_000 + WYVERN_NPC_ID).to_le_bytes();
        assert!(ui_pkt.windows(4).any(|w| w == expected_npc), "UserInfo must contain 1012621");
        assert!(ci_pkt.windows(4).any(|w| w == expected_npc), "CharInfo must contain 1012621");

        if let Some(session) = state.sessions.get_mut(&conn_id) {
            session.mount_npc_id = WYVERN_NPC_ID;
            session.mounted_pet_control_item_id = Some(999_001);
            session.actor = Some(view);
        }
        let mut out = Vec::new();
        on_player_died(&mut state, conn_id, &mut out);
        assert_eq!(state.sessions[&conn_id].mount_npc_id, 0);
        assert_eq!(state.sessions[&conn_id].mounted_pet_control_item_id, None);
        assert_eq!(state.sessions[&conn_id].actor.as_ref().unwrap().mount_npc_id, 0);
        let body = out
            .iter()
            .find_map(|cmd| match cmd {
                OutboundCmd::Send(c, f) if *c == conn_id => {
                    l2_c4_protocol::unframe_body(f).ok().map(|b| b.to_vec())
                }
                _ => None,
            })
            .expect("expected Ride(0x86) dismount packet on death");
        assert_eq!(body[0], 0x86);
        assert_eq!(i32::from_le_bytes([body[5], body[6], body[7], body[8]]), 0, "mounted=0");
        assert_eq!(i32::from_le_bytes([body[9], body[10], body[11], body[12]]), 0, "ride_type=0");
    }

    #[test]
    fn wyvern_mount_enforces_lv55_strider_prereq_and_locks_control_item() {
        let (tmp, runtime) = setup_clan_runtime("wyvern_strider_prereq");
        let mut state = runtime.state.lock().unwrap();
        let owner_id = spawn_clan_player(&runtime, &mut state, 1, "headless-account-1", "HeadlessWyv", 60);
        let now = state.epoch_now_ms();
        let owner_clan = {
            let mut st = runtime.store.lock().unwrap();
            let c1 = st.create_clan("headless-wyv-clan", owner_id).unwrap();
            st.set_clan_level(c1.id, 4).unwrap();
            c1.id
        };
        let bugle_id = {
            let db = rusqlite::Connection::open(tmp.0.join("world.sqlite")).unwrap();
            db.execute(
                "INSERT INTO items (characterId, selfId, name, amount, enchant, equipped, slot) \
                 VALUES (?1, 4422, 'Wind Strider Bugle', 1, 0, 0, 0)",
                rusqlite::params![owner_id],
            )
            .unwrap();
            let bugle = db.last_insert_rowid();
            db.execute(
                "INSERT INTO items (characterId, selfId, name, amount, enchant, equipped, slot) \
                 VALUES (?1, ?2, 'Crystal: B-Grade', 9, 0, 0, 0)",
                rusqlite::params![owner_id, i64::from(WYVERN_MOUNT_CRYSTAL_ID)],
            )
            .unwrap();
            bugle
        };
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = owner_clan;
        state.sim.config.sieges.enabled = true;
        state.sim.sieges.push(CastleState {
            id: 1,
            name: "Gludio".to_string(),
            owner_clan_id: Some(owner_clan),
            attacker_clan_id: None,
            registrations: Vec::new(),
            active: true,
            starts_at: now - 10_000,
            ends_at: now + 3_600_000,
            lead_ms: 0,
            interval_ms: 14 * 86_400_000,
            duration_ms: 3_600_000,
            score: 0.0,
            tax_percent: 0,
            treasury: 0,
            route: None,
            route_requested: false,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
        });
        let _ = state.hot_world.set_position(owner_id as u32, 0.0, 0.0, 0.0);
        spawn_talk_npc_at(&runtime, &mut state, 1_900_061, 8162, 5.0, 5.0, 0.0);
        set_active_talk(&mut state, 1, 1_900_061, 8162);
        let extract_html = |cmds: &[OutboundCmd], cid: u64| -> String {
            let cmd = cmds.iter().find_map(|c| match c {
                OutboundCmd::Send(c_id, framed) if *c_id == cid && framed.len() >= 9 && framed[2] == 0x0f => Some(&framed[2..]),
                _ => None,
            }).unwrap_or(&[]);
            if cmd.len() < 5 { return String::new(); }
            let u: Vec<u16> = cmd[5..].chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|&x| x != 0).collect();
            String::from_utf16_lossy(&u)
        };

        // 1. Unmounted rejected.
        let mut out = Vec::new();
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "wyvern_mount"], &mut out);
        assert!(extract_html(&out, 1).contains("Strider of level 55 or higher"));
        assert_eq!(state.sessions[&1].mount_npc_id, 0);

        // 2. Non-Strider mount (wolf 12077) rejected.
        state.sessions.get_mut(&1).unwrap().mount_npc_id = 12077;
        out.clear();
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "wyvern_mount"], &mut out);
        assert!(extract_html(&out, 1).contains("Strider of level 55 or higher"));
        assert_eq!(state.sessions[&1].mount_npc_id, 12077);

        // 3. Strider mount (12526) without pet_data rejected fail-closed.
        state.sessions.get_mut(&1).unwrap().mount_npc_id = 12526;
        state.sessions.get_mut(&1).unwrap().mounted_pet_control_item_id = Some(bugle_id);
        out.clear();
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "wyvern_mount"], &mut out);
        assert!(extract_html(&out, 1).contains("at least level 55"));
        assert_eq!(state.sessions[&1].mount_npc_id, 12526);

        // 4. Lv54 Strider rejected.
        runtime.store.lock().unwrap().save_pet_data(&crate::persistence::PetDataRecord {
            object_id: bugle_id, npc_id: 12526, level: 54, exp: 17_919_061, sp: 0,
            hp: 1200.0, mp: 1000.0, fed: 4000, dead: false, lost_exp: 0,
            name: "Strider".to_string(), inventory: Vec::new(),
        }).unwrap();
        out.clear();
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "wyvern_mount"], &mut out);
        assert!(extract_html(&out, 1).contains("at least level 55"));
        assert_eq!(state.sessions[&1].mount_npc_id, 12526);

        // 5. Lv55 Strider with 9 crystals rejected.
        runtime.store.lock().unwrap().save_pet_data(&crate::persistence::PetDataRecord {
            object_id: bugle_id, npc_id: 12526, level: 55, exp: 19_617_231, sp: 0,
            hp: 1321.0, mp: 1138.0, fed: 4000, dead: false, lost_exp: 0,
            name: "Strider".to_string(), inventory: Vec::new(),
        }).unwrap();
        out.clear();
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "wyvern_mount"], &mut out);
        assert!(extract_html(&out, 1).contains("10 Crystals"));
        assert_eq!(state.sessions[&1].mount_npc_id, 12526);

        // 6. Lv55 Strider + 10 crystals succeeds during active siege, keeps control item locked, and dismount unlocks it.
        {
            let db = rusqlite::Connection::open(tmp.0.join("world.sqlite")).unwrap();
            db.execute(
                "INSERT INTO items (characterId, selfId, name, amount, enchant, equipped, slot) \
                 VALUES (?1, ?2, 'Crystal: B-Grade', 1, 0, 0, 0)",
                rusqlite::params![owner_id, i64::from(WYVERN_MOUNT_CRYSTAL_ID)],
            )
            .unwrap();
        }
        out.clear();
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "wyvern_mount"], &mut out);
        assert_eq!(state.sessions[&1].mount_npc_id, WYVERN_NPC_ID);
        assert_eq!(state.sessions[&1].mounted_pet_control_item_id, Some(bugle_id));
        assert!(extract_opcodes(&out, 1).contains(&0x86));
        assert!(try_dismount_wyvern_with_refresh(Some((&runtime.world_data, &runtime.store)), &mut state, 1, 0, &mut out));
        assert_eq!(state.sessions[&1].mount_npc_id, 0);
        assert_eq!(state.sessions[&1].mounted_pet_control_item_id, None);
    }

    #[test]
    fn herald_reject_chamberlain_lockouts_and_missing_herald_hydration() {
        let (_tmp, runtime) = setup_clan_runtime("herald_reject_lockouts");
        let mut state = runtime.state.lock().unwrap();
        let owner_id = spawn_clan_player(&runtime, &mut state, 1, "headless-account-1", "HeadlessLOwn", 60);
        let pend_id = spawn_clan_player(&runtime, &mut state, 2, "headless-account-2", "HeadlessLPend", 60);
        let now = state.epoch_now_ms();
        let (owner_clan, pend_clan) = {
            let mut st = runtime.store.lock().unwrap();
            let c1 = st.create_clan("headless-lown", owner_id).unwrap();
            let c2 = st.create_clan("headless-lpend", pend_id).unwrap();
            st.set_clan_level(c1.id, 4).unwrap();
            st.set_clan_level(c2.id, 4).unwrap();
            (c1.id, c2.id)
        };
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = owner_clan;
        state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap().clan_id = pend_clan;
        let mut regs: Vec<(i64, String)> = (1..=255).map(|i| (10_000 + i, "defender".to_string())).collect();
        regs.push((pend_clan, "defender_pending".to_string()));
        state.sim.config.sieges.enabled = true;
        state.sim.sieges.push(CastleState {
            id: 1,
            name: "Gludio".to_string(),
            owner_clan_id: Some(owner_clan),
            attacker_clan_id: None,
            registrations: regs,
            active: false,
            starts_at: now + 86_400_000 * 7,
            ends_at: now + 86_400_000 * 7 + 7_200_000,
            lead_ms: 86_400_000,
            interval_ms: 14 * 86_400_000,
            duration_ms: 7_200_000,
            score: 0.0,
            tax_percent: 5,
            treasury: 0,
            route: None,
            route_requested: false,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
        });
        let _ = state.hot_world.set_position(owner_id as u32, 0.0, 0.0, 0.0);
        let _ = state.hot_world.set_position(pend_id as u32, 0.0, 0.0, 0.0);
        spawn_talk_npc_at(&runtime, &mut state, 1_900_071, 12253, 5.0, 5.0, 0.0);
        set_active_talk(&mut state, 1, 1_900_071, 12253);
        set_active_talk(&mut state, 2, 1_900_071, 12253);
        let extract_html = |cmds: &[OutboundCmd], cid: u64| -> String {
            let cmd = cmds.iter().find_map(|c| match c {
                OutboundCmd::Send(c_id, framed) if *c_id == cid && framed.len() >= 9 && framed[2] == 0x0f => Some(&framed[2..]),
                _ => None,
            }).unwrap_or(&[]);
            if cmd.len() < 5 { return String::new(); }
            let u: Vec<u16> = cmd[5..].chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).take_while(|&x| x != 0).collect();
            String::from_utf16_lossy(&u)
        };

        // Non-owner cannot reject pending defender.
        let mut out = Vec::new();
        siege_bypass(&runtime, &mut state, 2, &["castle-siege", "reject", &pend_clan.to_string()], &mut out);
        assert!(state.sim.sieges[0].registrations.contains(&(pend_clan, "defender_pending".to_string())));

        // Owner sees Reject link and can reject even while defender_count == 255.
        out.clear();
        siege_bypass(&runtime, &mut state, 1, &["castle-siege", "status"], &mut out);
        assert!(extract_html(&out, 1).contains(&format!("castle-siege reject {pend_clan}")));
        out.clear();
        siege_bypass(&runtime, &mut state, 1, &["castle-siege", "reject", &pend_clan.to_string()], &mut out);
        assert!(!state.sim.sieges[0].registrations.iter().any(|(id, _)| *id == pend_clan));
        let persisted = runtime.store.lock().unwrap().load_castle_siege_registrations().unwrap();
        assert!(persisted.get(&1).is_some_and(|r| !r.iter().any(|(id, _)| *id == pend_clan)));

        // Chamberlain active-siege lockouts refuse tax/func_buy/door/teleport/support.
        state.sim.sieges[0].active = true;
        spawn_talk_npc_at(&runtime, &mut state, 1_900_072, 12252, 5.0, 5.0, 0.0);
        set_active_talk(&mut state, 1, 1_900_072, 12252);
        for cmd in [
            vec!["castle-chamberlain", "tax", "10"],
            vec!["castle-chamberlain", "func_buy", "3", "1"],
            vec!["castle-chamberlain", "door", "open", "all"],
            vec!["castle-chamberlain", "teleport", "13019"],
            vec!["castle-chamberlain", "support", "1204"],
        ] {
            out.clear();
            chamberlain_bypass(&runtime, &mut state, 1, &cmd, &mut out);
            let h = extract_html(&out, 1);
            assert!(h.contains("unavailable during an active siege"), "{cmd:?} got: {h}");
            assert!(extract_opcodes(&out, 1).contains(&0x25), "{cmd:?} missing 0x25");
        }
        assert_eq!(state.sim.sieges[0].tax_percent, 5);

        // Herald HTML stays bounded under MAX_NPC_HTML_CHARS at 256 attackers + 255 pending defenders.
        let mut peace_castle = state.sim.sieges[0].clone();
        peace_castle.active = false;
        let big_view = HeraldView {
            castle: Some(peace_castle),
            owner_name: Some("OwnerClanNameMax".to_string()),
            attackers: (0..256).map(|i| format!("AttackerClan{i:04}")).collect(),
            pending_defenders: (0..255).map(|i| (i64::from(50_000 + i), format!("PendingClan{i:05}"))).collect(),
            viewer_clan_id: owner_clan,
            viewer_is_leader: true,
            viewer_clan_level: 5,
            registration: None,
        };
        let big_html = render_herald_html(
            &state.sim.config.sieges,
            1,
            now,
            "Attacker registration limit (256) has been reached.",
            &big_view,
        );
        assert!(
            big_html.encode_utf16().count() <= super::npc_dialog::MAX_NPC_HTML_CHARS,
            "herald HTML overflowed MAX_NPC_HTML_CHARS: {}",
            big_html.encode_utf16().count()
        );
        assert!(big_html.contains("Attacker registration limit (256) has been reached."));
        assert!(big_html.contains("Attackers: ") && big_html.contains("(+231 more)"));
        assert!(big_html.contains("... and 235 more pending defender(s)."));

        // Missing Herald hydration is idempotent and spawns Innadril (12601) and Goddard (12792).
        let s_ref = &mut *state;
        hydrate_missing_castle_heralds(&runtime.world_data, &mut s_ref.npc_world, &mut s_ref.hot_world, &mut s_ref.aoi_grid);
        let c1_12601 = s_ref.npc_world.npcs.values().filter(|n| n.template.self_id == 12601).count();
        let c1_12792 = s_ref.npc_world.npcs.values().filter(|n| n.template.self_id == 12792).count();
        assert_eq!((c1_12601, c1_12792), (1, 1));
        hydrate_missing_castle_heralds(&runtime.world_data, &mut s_ref.npc_world, &mut s_ref.hot_world, &mut s_ref.aoi_grid);
        assert_eq!(s_ref.npc_world.npcs.values().filter(|n| n.template.self_id == 12601).count(), 1);
        assert_eq!(s_ref.npc_world.npcs.values().filter(|n| n.template.self_id == 12792).count(), 1);
    }

    #[test]
    fn siege_start_broadcasts_npc_info_for_towers_artifacts_and_guards() {
        let (world, store, mut state, conn_near, player_near) = super::super::manor::tests::setup_fixture();
        // Move the stationary near player to Gludio defender restart so an artifact,
        // a control tower, and outer-gate siege guards are all inside default AOI.
        let pos = GLUDIO_DEF.defender_restart;
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: player_near,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 100.0,
                max_cp: 100.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: pos.loc_x as f32,
                y: pos.loc_y as f32,
                z: pos.loc_z as f32,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();

        // Negative-control stationary player far outside Gludio AOI.
        let far_ch = {
            let mut st = store.lock().unwrap();
            st.ensure_account("headless_far", "pw").unwrap();
            st.create_character(crate::persistence::NewCharacterSpec {
                username: "headless_far".into(),
                name: "FarObserver".into(),
                race: 0,
                class_id: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 10,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 100.0,
                max_cp: 100.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: Vec::new(),
                starter_shortcuts: Vec::new(),
                starter_skills: Vec::new(),
            })
            .unwrap()
        };
        let conn_far = 2u64;
        let mut far_session = ConnSession::new([0u8; 8]);
        far_session.phase = ConnPhase::InWorld;
        let far_rec = store.lock().unwrap().character_by_id(far_ch.id).unwrap();
        let (_, far_view) = super::super::packets::build_user_info_and_view(&far_rec, &world, 0);
        far_session.actor = Some(far_view);
        state.sessions.insert(conn_far, far_session);
        state.char_to_conn.insert(far_ch.id, conn_far);
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: far_ch.id as u32,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 500.0,
                max_hp: 500.0,
                mp: 200.0,
                max_mp: 200.0,
                cp: 100.0,
                max_cp: 100.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: 0.0,
                y: 0.0,
                z: 0.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();

        state.sim.sieges.push(CastleState {
            id: 1,
            name: "Gludio".to_string(),
            owner_clan_id: None,
            attacker_clan_id: None,
            registrations: Vec::new(),
            active: true,
            starts_at: 0,
            ends_at: 10_000,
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

        let tick_ms = state.npc_world.siege_runtime.next_tick_ms;
        let mut out = Vec::new();
        tick_siege_structures(&world, &store, &mut state, tick_ms, &mut out);

        #[derive(Debug, PartialEq)]
        struct DecodedSiegeNpcInfo {
            object_id: u32,
            npc_id: i32,
            name: String,
            is_attackable: i32,
            x: i32,
            y: i32,
            z: i32,
            heading: i32,
            move_speed_mult: f64,
            attack_speed_mult: f64,
            collision_radius: f64,
            collision_height: f64,
            max_hp: i32,
            cur_hp: i32,
            unit_kind: i32,
            show_name: i32,
        }

        let decode_0x8c = |body: &[u8]| -> Option<DecodedSiegeNpcInfo> {
            let mut r = l2_c4_protocol::PacketReader::new(body);
            if r.opcode()? != 0x8c {
                return None;
            }
            let info = DecodedSiegeNpcInfo {
                object_id: r.read_d().ok()? as u32,
                npc_id: r.read_d().ok()?,
                name: r.read_s().ok()?,
                is_attackable: r.read_d().ok()?,
                x: r.read_d().ok()?,
                y: r.read_d().ok()?,
                z: r.read_d().ok()?,
                heading: r.read_d().ok()?,
                move_speed_mult: r.read_f().ok()?,
                attack_speed_mult: r.read_f().ok()?,
                collision_radius: r.read_f().ok()?,
                collision_height: r.read_f().ok()?,
                max_hp: r.read_d().ok()?,
                cur_hp: r.read_d().ok()?,
                unit_kind: r.read_d().ok()?,
                show_name: r.read_d().ok()?,
            };
            let off = r.offset();
            let aligned4 = (off + 3) & !3;
            let expected_total = aligned4 + 4 + ((aligned4 + 4) % 8);
            assert_eq!(
                off + r.remaining(),
                expected_total,
                "0x8c SiegeNpcInfo must match exact checksum-padded length"
            );
            let rem = r.remaining();
            assert!(
                r.read_b(rem).unwrap().iter().all(|&b| b == 0),
                "0x8c SiegeNpcInfo trailing padding bytes must be zero"
            );
            Some(info)
        };

        let collect_opcode_map =
            |cmds: &[OutboundCmd], target_conn: u64, op: u8| -> std::collections::HashSet<u32> {
                cmds.iter()
                    .filter_map(|cmd| match cmd {
                        OutboundCmd::Send(c, frame) if *c == target_conn => {
                            let body = l2_c4_protocol::unframe_body(frame).ok()?;
                            if body.len() >= 5 && body[0] == op {
                                Some(u32::from_le_bytes([body[1], body[2], body[3], body[4]]))
                            } else {
                                None
                            }
                        }
                        _ => None,
                    })
                    .collect()
            };
        let siege_info_by_oid =
            |cmds: &[OutboundCmd], target_conn: u64| -> HashMap<u32, DecodedSiegeNpcInfo> {
                cmds.iter()
                    .filter_map(|cmd| match cmd {
                        OutboundCmd::Send(c, frame) if *c == target_conn => {
                            let body = l2_c4_protocol::unframe_body(frame).ok()?;
                            let decoded = decode_0x8c(body)?;
                            Some((decoded.object_id, decoded))
                        }
                        _ => None,
                    })
                    .collect()
            };

        let near_0x16_oids = collect_opcode_map(&out, conn_near, 0x16);
        let far_0x16_oids = collect_opcode_map(&out, conn_far, 0x16);
        let near_0x8c = siege_info_by_oid(&out, conn_near);
        let far_0x8c = siege_info_by_oid(&out, conn_far);

        let artifact_oids: std::collections::HashSet<u32> = state
            .npc_world
            .siege_runtime
            .artifacts
            .get(&1)
            .into_iter()
            .flatten()
            .map(|a| a.object_id)
            .collect();
        let life_tower_oids: std::collections::HashSet<u32> = state
            .npc_world
            .siege_runtime
            .towers
            .values()
            .filter(|t| t.castle_id == 1 && t.alive && t.is_life_tower)
            .map(|t| t.object_id)
            .collect();
        let flame_tower_oids: std::collections::HashSet<u32> = state
            .npc_world
            .siege_runtime
            .towers
            .values()
            .filter(|t| t.castle_id == 1 && t.alive && !t.is_life_tower)
            .map(|t| t.object_id)
            .collect();
        let tower_oids: std::collections::HashSet<u32> = life_tower_oids
            .union(&flame_tower_oids)
            .copied()
            .collect();
        let guard_oids: std::collections::HashSet<u32> = state
            .npc_world
            .siege_runtime
            .guards
            .iter()
            .filter(|g| g.castle_id == 1 && !g.dead)
            .filter_map(|g| g.object_id)
            .collect();

        assert!(!artifact_oids.is_empty(), "Gludio artifact must spawn on siege start");
        assert!(!life_tower_oids.is_empty(), "Gludio life control towers must spawn on siege start");
        assert!(!flame_tower_oids.is_empty(), "Gludio flame control towers must spawn on siege start");
        assert!(!guard_oids.is_empty(), "Gludio siege guards must spawn on siege start");

        // Holy Artifacts and Control Towers emit 0x8c (never 0x16).
        let mut saw_artifact = false;
        for &oid in &artifact_oids {
            if let Some(info) = near_0x8c.get(&oid) {
                saw_artifact = true;
                let npc = state.npc_world.npcs.get(&oid).unwrap();
                let snap = state.hot_world.get_entity(oid).unwrap();
                assert_eq!(info.npc_id, 1_007_250);
                assert_eq!(info.name, "");
                assert_eq!(info.is_attackable, 0);
                assert_eq!(info.x, f64_to_i32(f64::from(snap.x)));
                assert_eq!(info.y, f64_to_i32(f64::from(snap.y)));
                assert_eq!(info.z, f64_to_i32(f64::from(snap.z)));
                assert_eq!(info.heading, npc.head & 0xffff);
                assert_eq!(info.move_speed_mult, 1.0);
                assert_eq!(info.attack_speed_mult, 1.0);
                assert_eq!(info.collision_radius, npc.template.radius);
                assert_eq!(info.collision_height, npc.template.size);
                assert_eq!(info.max_hp, 0);
                assert_eq!(info.cur_hp, 0);
                assert_eq!(info.unit_kind, 3);
                assert_eq!(info.show_name, 0);
            }
            assert!(
                !near_0x16_oids.contains(&oid),
                "Holy Artifact must emit 0x8c instead of 0x16"
            );
        }
        assert!(
            saw_artifact,
            "stationary in-AOI player must receive 0x8c SiegeNpcInfo for Holy Artifact on siege start"
        );

        let mut saw_life_tower = false;
        let mut saw_flame_tower = false;
        for &oid in &tower_oids {
            if let Some(info) = near_0x8c.get(&oid) {
                let tower = state.npc_world.siege_runtime.towers.get(&oid).unwrap();
                let snap = state.hot_world.get_entity(oid).unwrap();
                let expected_npc_id = if tower.is_life_tower {
                    saw_life_tower = true;
                    1_012_314
                } else {
                    saw_flame_tower = true;
                    1_012_342
                };
                assert_eq!(info.npc_id, expected_npc_id);
                assert_eq!(info.name, "");
                assert_eq!(info.is_attackable, 1);
                assert_eq!(info.x, f64_to_i32(f64::from(snap.x)));
                assert_eq!(info.y, f64_to_i32(f64::from(snap.y)));
                assert_eq!(info.z, f64_to_i32(f64::from(snap.z)));
                assert_eq!(info.heading, 0);
                assert_eq!(info.move_speed_mult, 1.0);
                assert_eq!(info.attack_speed_mult, 1.0);
                assert_eq!(info.collision_radius, 7.0);
                assert_eq!(info.collision_height, 35.0);
                assert_eq!(info.max_hp, f64::from(snap.max_hp).round() as i32);
                assert_eq!(info.cur_hp, f64::from(snap.hp).round() as i32);
                assert_eq!(info.unit_kind, 2);
                assert_eq!(info.show_name, 0);
            }
            assert!(
                !near_0x16_oids.contains(&oid),
                "Control Tower must emit 0x8c instead of 0x16"
            );
        }
        assert!(
            saw_life_tower,
            "stationary in-AOI player must receive 0x8c SiegeNpcInfo for Life Control Tower on siege start"
        );
        assert!(
            saw_flame_tower,
            "stationary in-AOI player must receive 0x8c SiegeNpcInfo for Flame Control Tower on siege start"
        );

        // Negative control: regular siege guards continue to emit 0x16 (never 0x8c).
        assert!(
            guard_oids.iter().any(|oid| near_0x16_oids.contains(oid)),
            "stationary in-AOI player must receive 0x16 NpcInfo for Siege Guard on siege start"
        );
        assert!(
            guard_oids.iter().all(|oid| !near_0x8c.contains_key(oid)),
            "regular Siege Guard must not emit 0x8c SiegeNpcInfo"
        );

        // Verify killing live Life/Flame Control Towers via real combat (`apply_damage_to_npc`)
        // queues and flushes dead-state 0x8c (1012315 / 1012343, cur_hp = 0, is_attackable = 0)
        // on the very next tick, survives past the 7s corpseTime without decaying or emitting
        // DeleteObject, and still emits dead-state 0x8c to late-arriving AoI viewers.
        // Exercise all towers in catalog ID order, including both near and
        // distant kills. A nearby kill refreshes the player from the store.
        let mut killed_towers: Vec<_> = tower_oids
            .iter()
            .map(|&oid| {
                let dead_id = if life_tower_oids.contains(&oid) { 1_012_315 } else { 1_012_343 };
                (oid, dead_id)
            })
            .collect();
        assert_eq!(killed_towers.len(), GLUDIO_DEF.towers.len());
        killed_towers.sort_unstable_by_key(|&(oid, _)| state.npc_world.siege_runtime.towers[&oid].tower_id);

        // Persist the clan as well as updating the live session so a reward
        // refresh cannot turn the attacker back into a clanless observer.
        assert!(!targets::can_harm(&state, player_near, killed_towers[0].0));
        let clan_id = store.lock().expect("world store")
            .create_clan("GludioRaid", i64::from(player_near))
            .expect("create attacking clan").id;
        state.sessions.get_mut(&conn_near).expect("nearby player")
            .actor.as_mut().expect("player in world").clan_id = clan_id;
        assert!(!targets::can_harm(&state, player_near, killed_towers[0].0),
            "an unregistered clan must not damage towers");
        state.sim.sieges.iter_mut().find(|c| c.id == 1).expect("Gludio siege")
            .registrations.push((clan_id, "attacker".into()));
        out.clear();
        for &(oid, _) in &killed_towers {
            assert!(targets::can_harm(&state, player_near, oid),
                "registered attacker must remain eligible for tower {oid}");
            let max_hp = state.hot_world.get_entity(oid).unwrap().max_hp.ceil() as i32 + 100;
            let dealt = super::combat::apply_damage_to_npc(
                &mut state,
                player_near,
                oid,
                max_hp,
                tick_ms + 10,
                &mut out,
                Some((&world, &store)),
                false,
                super::combat::Credit::Player,
                None,
            ).dealt;
            assert!(dealt > 0, "lethal hit must kill Control Tower {oid}");
            assert!(state.npc_world.npcs.get(&oid).is_some_and(|n| n.dead));
            assert!(state.npc_world.siege_runtime.towers.get(&oid).is_some_and(|t| !t.alive));
        }
        tick_siege_structures(&world, &store, &mut state, tick_ms + 10, &mut out);
        let dead_near_0x8c = siege_info_by_oid(&out, conn_near);
        let dead_far_0x8c = siege_info_by_oid(&out, conn_far);
        let dead_near_0x16 = collect_opcode_map(&out, conn_near, 0x16);
        assert!(dead_far_0x8c.is_empty(), "out-of-AOI player must not receive dead tower 0x8c");
        for &(oid, expected_dead_id) in &killed_towers {
            assert!(
                !dead_near_0x16.contains(&oid),
                "killed Control Tower must emit 0x8c, never 0x16"
            );
            let dead_info = dead_near_0x8c
                .get(&oid)
                .expect("in-AOI viewer tracking tower must receive dead-state 0x8c");
            assert_eq!(dead_info.npc_id, expected_dead_id);
            assert_eq!(dead_info.is_attackable, 0);
            assert_eq!(dead_info.cur_hp, 0);
            assert_eq!(dead_info.unit_kind, 2);
            assert_eq!(dead_info.collision_radius, 7.0);
            assert_eq!(dead_info.collision_height, 35.0);
        }

        // Advance well past Control Tower corpseTime (7,000 ms) and tick NPC lifecycle.
        out.clear();
        super::npc_world::tick_npc_lifecycle_with_store(
            Some(&world),
            Some(&store),
            &mut state,
            tick_ms + 15_000,
            3200.0,
            true,
            &mut out,
        );
        let deleted_near = collect_opcode_map(&out, conn_near, 0x12);
        let aoi_nearby = state
            .aoi_grid
            .query_radius(f64::from(pos.loc_x), f64::from(pos.loc_y), 3200.0);
        for &(oid, _) in &killed_towers {
            assert!(
                state.npc_world.npcs.contains_key(&oid),
                "dead Control Tower {oid} must remain in npcs past 7s decay"
            );
            assert!(
                state.hot_world.get_entity(oid).is_some(),
                "dead Control Tower {oid} must remain in hot_world past 7s decay"
            );
            assert!(
                aoi_nearby.contains(&oid),
                "dead Control Tower {oid} must remain in aoi_grid past 7s decay"
            );
            assert!(
                !deleted_near.contains(&oid),
                "dead Control Tower {oid} must not emit DeleteObject (0x12) on decay tick"
            );
        }

        let near_known = &state.sessions[&conn_near].known_npcs;
        assert!(artifact_oids.iter().any(|oid| near_known.contains(oid)));
        assert!(tower_oids.iter().any(|oid| near_known.contains(oid)));
        assert!(guard_oids.iter().any(|oid| near_known.contains(oid)));

        // Negative control: far player receives zero siege structure/guard 0x8c or 0x16 packets.
        assert!(
            far_0x16_oids.is_disjoint(&artifact_oids)
                && far_0x16_oids.is_disjoint(&tower_oids)
                && far_0x16_oids.is_disjoint(&guard_oids)
                && far_0x8c.is_empty(),
            "out-of-AOI player must not receive Gludio siege 0x8c or 0x16 packets"
        );
        assert!(state.sessions[&conn_far].known_npcs.is_empty());

        // Late-arriving AoI viewer must receive dead-state 0x8c (1012315 / 1012343).
        out.clear();
        let _ = state.hot_world.set_position(
            far_ch.id as u32,
            pos.loc_x as f32,
            pos.loc_y as f32,
            pos.loc_z as f32,
        );
        state
            .aoi_grid
            .upsert(far_ch.id as u32, f64::from(pos.loc_x), f64::from(pos.loc_y));
        super::aoi::refresh_all_aoi(&mut state, 3200.0, true, &mut out);
        let late_far_0x8c = siege_info_by_oid(&out, conn_far);
        let late_far_0x16 = collect_opcode_map(&out, conn_far, 0x16);
        for &(oid, expected_dead_id) in &killed_towers {
            assert!(
                !late_far_0x16.contains(&oid),
                "late-arriving viewer must receive 0x8c, never 0x16, for dead Control Tower"
            );
            let dead_info = late_far_0x8c
                .get(&oid)
                .expect("late-arriving viewer must receive dead-state 0x8c for Control Tower");
            assert_eq!(dead_info.npc_id, expected_dead_id);
            assert_eq!(dead_info.is_attackable, 0);
            assert_eq!(dead_info.cur_hp, 0);
        }

        // cleanup_castle_on_siege_end must prune stale queued dead tower OIDs for that castle.
        let queued_oid = killed_towers[0].0;
        state
            .npc_world
            .siege_runtime
            .pending_dead_tower_broadcasts
            .push(queued_oid);
        state
            .npc_world
            .siege_runtime
            .pending_dead_tower_broadcasts
            .push(999_999);
        cleanup_castle_on_siege_end(&store, &mut state, 1, &mut out);
        assert!(
            !state
                .npc_world
                .siege_runtime
                .pending_dead_tower_broadcasts
                .contains(&queued_oid),
            "ended castle's dead tower OID must be pruned from pending_dead_tower_broadcasts"
        );
        assert!(
            state
                .npc_world
                .siege_runtime
                .pending_dead_tower_broadcasts
                .contains(&999_999),
            "unrelated tower OIDs must be preserved in pending_dead_tower_broadcasts"
        );
    }

    #[test]
    fn place_siege_hq_broadcasts_0x8c_with_clan_name_and_viewer_attackability() {
        let (_tmp, runtime) = setup_clan_runtime("siege_hq_0x8c");
        let mut state = runtime.state.lock().unwrap();
        let owner_id = spawn_clan_player(&runtime, &mut state, 1, "hq-def-acc", "HqDef", 60);
        let attacker_id = spawn_clan_player(&runtime, &mut state, 2, "hq-atk-acc", "HqAtk", 60);
        let member_id = spawn_clan_player(&runtime, &mut state, 3, "hq-mem-acc", "HqMem", 60);
        let far_id = spawn_clan_player(&runtime, &mut state, 4, "hq-far-acc", "HqFar", 60);
        let clanless_id = spawn_clan_player(&runtime, &mut state, 5, "hq-solo-acc", "HqSolo", 60);
        let (owner_clan, atk_clan) = {
            let mut st = runtime.store.lock().unwrap();
            let c1 = st.create_clan("DefClan", owner_id).unwrap();
            let c2 = st.create_clan("AtkClan", attacker_id).unwrap();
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
            active: true,
            starts_at: 0,
            ends_at: 7_200_000,
            lead_ms: 0,
            interval_ms: 1,
            duration_ms: 7_200_000,
            score: 0.0,
            tax_percent: 15,
            treasury: 0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            route: None,
            route_requested: false,
        });

        let (hq_x, hq_y, hq_z) = (-21_500.0f32, 115_500.0f32, -2_800.0f32);
        let _ = state.hot_world.set_position(owner_id as u32, hq_x, hq_y, hq_z);
        let _ = state.hot_world.set_position(attacker_id as u32, hq_x, hq_y, hq_z);
        let _ = state.hot_world.set_position(member_id as u32, hq_x, hq_y, hq_z);
        let _ = state.hot_world.set_position(far_id as u32, 0.0, 0.0, 0.0);
        let _ = state.hot_world.set_position(clanless_id as u32, hq_x, hq_y, hq_z);

        let mut out = Vec::new();
        let hq_oid = place_siege_hq(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            2,
            1,
            HEADQUARTERS as u32,
            true,
            &mut out,
        )
        .expect("leader places HQ");

        let find_hq_packets = |target_conn: u64| -> (Vec<Vec<u8>>, usize) {
            let mut p8c = Vec::new();
            let mut p16 = 0usize;
            for cmd in &out {
                if let OutboundCmd::Send(c, frame) = cmd {
                    if *c != target_conn {
                        continue;
                    }
                    let body = l2_c4_protocol::unframe_body(frame).unwrap();
                    if body.len() >= 5 {
                        let oid = u32::from_le_bytes([body[1], body[2], body[3], body[4]]);
                        if oid == hq_oid {
                            if body[0] == 0x8c {
                                p8c.push(body.to_vec());
                            } else if body[0] == 0x16 {
                                p16 += 1;
                            }
                        }
                    }
                }
            }
            (p8c, p16)
        };

        for (conn, expected_attackable) in [(1u64, 1), (2u64, 0), (3u64, 0), (5u64, 0)] {
            let (p8c, p16) = find_hq_packets(conn);
            assert_eq!(p16, 0, "HQ must not emit 0x16 NpcInfo to conn {conn}");
            assert_eq!(p8c.len(), 1, "HQ must emit one 0x8c SiegeNpcInfo to conn {conn}");
            let mut r = l2_c4_protocol::PacketReader::new(&p8c[0]);
            assert_eq!(r.opcode(), Some(0x8c));
            assert_eq!(r.read_d().unwrap() as u32, hq_oid);
            assert_eq!(r.read_d().unwrap(), 1_012_024);
            assert_eq!(r.read_s().unwrap(), "AtkClan");
            assert_eq!(r.read_d().unwrap(), expected_attackable);
            assert_eq!(r.read_d().unwrap(), f64_to_i32(f64::from(hq_x)));
            assert_eq!(r.read_d().unwrap(), f64_to_i32(f64::from(hq_y)));
            assert_eq!(r.read_d().unwrap(), f64_to_i32(f64::from(hq_z)));
            assert_eq!(r.read_d().unwrap(), 0);
            assert_eq!(r.read_f().unwrap(), 1.0);
            assert_eq!(r.read_f().unwrap(), 1.0);
            assert_eq!(r.read_f().unwrap(), 10.0);
            assert_eq!(r.read_f().unwrap(), 80.0);
            assert_eq!(r.read_d().unwrap(), 50_000);
            assert_eq!(r.read_d().unwrap(), 50_000);
            assert_eq!(r.read_d().unwrap(), 1);
            assert_eq!(r.read_d().unwrap(), 0);
            let off = r.offset();
            let aligned4 = (off + 3) & !3;
            let expected_total = aligned4 + 4 + ((aligned4 + 4) % 8);
            assert_eq!(off + r.remaining(), expected_total);
            let rem = r.remaining();
            assert!(r.read_b(rem).unwrap().iter().all(|&b| b == 0));
            assert!(state.sessions[&conn].known_npcs.contains(&hq_oid));
        }

        // Negative control: out-of-AOI player receives neither 0x8c nor 0x16.
        let (far_8c, far_16) = find_hq_packets(4);
        assert!(far_8c.is_empty() && far_16 == 0);
        assert!(!state.sessions[&4].known_npcs.contains(&hq_oid));
    }

    #[test]
    fn siege_hq_attack_permissions_match_0x8c_across_combat_and_summons() {
        let (_tmp, runtime) = setup_clan_runtime("siege_hq_atk_perm");
        let mut state = runtime.state.lock().unwrap();
        let def_id = spawn_clan_player(&runtime, &mut state, 1, "headless-account-def", "HqpDef", 60);
        let atk_lead_id = spawn_clan_player(&runtime, &mut state, 2, "headless-account-atk", "HqpAtk", 60);
        let atk_mem_id = spawn_clan_player(&runtime, &mut state, 3, "headless-account-mem", "HqpMem", 60);
        let solo_id = spawn_clan_player(&runtime, &mut state, 4, "headless-account-solo", "HqpSolo", 60);
        let rival_id = spawn_clan_player(&runtime, &mut state, 5, "headless-account-riv", "HqpRiv", 60);
        let (def_clan, atk_clan, rival_clan) = {
            let mut st = runtime.store.lock().unwrap();
            let c1 = st.create_clan("HqpDefClan", def_id).unwrap();
            let c2 = st.create_clan("HqpAtkClan", atk_lead_id).unwrap();
            st.set_clan_level(c2.id, 4).unwrap();
            assert!(st.add_clan_member(atk_mem_id, c2.id, 0).unwrap());
            let c3 = st.create_clan("HqpRivalClan", rival_id).unwrap();
            (c1.id, c2.id, c3.id)
        };
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = def_clan;
        state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap().clan_id = atk_clan;
        state.sessions.get_mut(&3).unwrap().actor.as_mut().unwrap().clan_id = atk_clan;
        state.sessions.get_mut(&5).unwrap().actor.as_mut().unwrap().clan_id = rival_clan;
        state.sim.sieges.push(CastleState {
            id: 1,
            name: "Gludio".to_string(),
            owner_clan_id: Some(def_clan),
            attacker_clan_id: Some(atk_clan),
            registrations: vec![(atk_clan, "attacker".to_string())],
            active: true,
            starts_at: 0,
            ends_at: 7_200_000,
            lead_ms: 0,
            interval_ms: 1,
            duration_ms: 7_200_000,
            score: 0.0,
            tax_percent: 15,
            treasury: 0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            route: None,
            route_requested: false,
        });

        let (hq_x, hq_y, hq_z) = (-21_500.0f32, 115_500.0f32, -2_800.0f32);
        for pid in [def_id, atk_lead_id, atk_mem_id, solo_id, rival_id] {
            let _ = state.hot_world.set_position(pid as u32, hq_x, hq_y, hq_z);
        }
        let mut out = Vec::new();
        let hq_oid = place_siege_hq(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            2,
            1,
            HEADQUARTERS as u32,
            true,
            &mut out,
        )
        .expect("leader places HQ");

        // Negative controls: clanless, owning leader, and owning member match 0x8c == 0
        // and cannot deal damage or queue attack (even with ctrl = true).
        for (conn, pid, clan, label) in [
            (4u64, solo_id as u32, 0i64, "clanless"),
            (2u64, atk_lead_id as u32, atk_clan, "owner_leader"),
            (3u64, atk_mem_id as u32, atk_clan, "owner_member"),
        ] {
            let pkt = build_siege_npc_info_packet(
                &state,
                hq_oid,
                clan,
                (f64::from(hq_x), f64::from(hq_y), f64::from(hq_z)),
            )
            .expect("0x8c packet");
            let mut r = l2_c4_protocol::PacketReader::new(&pkt);
            assert_eq!(r.opcode(), Some(0x8c));
            let _ = r.read_d().unwrap();
            let _ = r.read_d().unwrap();
            let _ = r.read_s().unwrap();
            assert_eq!(r.read_d().unwrap(), 0, "{label} 0x8c is_attackable must be 0");
            assert_eq!(siege_hq_attackable_by_clan(&state, hq_oid, clan), Some(false));
            assert!(!is_npc_attackable_by_actor(&state, hq_oid, pid, true));

            out.clear();
            runtime.on_attack_request(&mut state, conn, hq_oid as i32, true, &mut out);
            assert!(
                out.iter().any(|cmd| matches!(cmd, OutboundCmd::Send(c, f) if *c == conn && l2_c4_protocol::unframe_body(f).is_ok_and(|b| b.first() == Some(&0x25)))),
                "{label} force-attack must emit ActionFailed (0x25)"
            );
            assert!(
                state.sessions[&conn].player_approach.is_none(),
                "{label} must not fall through to talk_only approach"
            );

            let hp_before = state.hot_world.get_entity(hq_oid).unwrap().hp;
            out.clear();
            let dealt = super::combat::apply_damage_to_npc(
                &mut state, pid, hq_oid, 500, 10_000, &mut out, None, false, super::combat::Credit::Player, None
            ).dealt;
            assert_eq!(dealt, 0, "{label} must deal 0 damage to HQ");
            assert_eq!(state.hot_world.get_entity(hq_oid).unwrap().hp, hp_before);
        }

        // Summon/pet attribution: owner clan summon refused, rival clan summon allowed.
        let mk_summon = |state: &mut WorldState, sum_oid: u32, owner_char_id: i64| {
            state.npc_world.summons.insert(
                sum_oid,
                super::summon::SummonState::new_servitor(
                    owner_char_id,
                    0,
                    super::summon::SummonControlMode::Follow,
                    true,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                    0,
                ),
            );
        };
        let (owner_sum, solo_sum, rival_sum) = (990_001u32, 990_002u32, 990_003u32);
        mk_summon(&mut state, owner_sum, atk_lead_id);
        mk_summon(&mut state, solo_sum, solo_id);
        mk_summon(&mut state, rival_sum, rival_id);
        assert_eq!(
            super::combat::apply_damage_to_npc(&mut state, owner_sum, hq_oid, 100, 10_010, &mut out, None, false, super::combat::Credit::Player, None).dealt,
            0
        );
        assert_eq!(
            super::combat::apply_damage_to_npc(&mut state, solo_sum, hq_oid, 100, 10_010, &mut out, None, false, super::combat::Credit::Player, None).dealt,
            0
        );

        // Positive control: rival clan matches 0x8c == 1, attack accepted, damage applied.
        for (pid, clan, label) in [(def_id as u32, def_clan, "defender"), (rival_id as u32, rival_clan, "rival")] {
            let pkt = build_siege_npc_info_packet(
                &state,
                hq_oid,
                clan,
                (f64::from(hq_x), f64::from(hq_y), f64::from(hq_z)),
            )
            .expect("0x8c packet");
            let mut r = l2_c4_protocol::PacketReader::new(&pkt);
            assert_eq!(r.opcode(), Some(0x8c));
            let _ = r.read_d().unwrap();
            let _ = r.read_d().unwrap();
            let _ = r.read_s().unwrap();
            assert_eq!(r.read_d().unwrap(), 1, "{label} 0x8c is_attackable must be 1");
            assert_eq!(siege_hq_attackable_by_clan(&state, hq_oid, clan), Some(true));
            assert!(is_npc_attackable_by_actor(&state, hq_oid, pid, true));
        }
        let hp_before = state.hot_world.get_entity(hq_oid).unwrap().hp;
        let rival_dealt = super::combat::apply_damage_to_npc(
            &mut state, rival_id as u32, hq_oid, 250, 10_020, &mut out, None, false, super::combat::Credit::Player, None
        ).dealt;
        assert_eq!(rival_dealt, 250);
        let sum_dealt = super::combat::apply_damage_to_npc(
            &mut state, rival_sum, hq_oid, 150, 10_025, &mut out, None, false, super::combat::Credit::Player, None
        ).dealt;
        assert_eq!(sum_dealt, 150);
        assert_eq!(state.hot_world.get_entity(hq_oid).unwrap().hp, hp_before - 400.0);

        // Non-HQ fallback preserved (no regression).
        assert_eq!(siege_hq_attackable_by_clan(&state, 777_777, 0), None);
        assert!(is_npc_attackable_by_actor(&state, 777_777, solo_id as u32, true));
        assert!(!is_npc_attackable_by_actor(&state, 777_777, rival_id as u32, false));

        // Dead HQ flag returns Some(false) even while still indexed in hq_by_object_id,
        // and lethal hit leaves HQ unattackable (0 damage).
        state.npc_world.siege_runtime.hqs.get_mut(&(1, atk_clan)).unwrap().alive = false;
        assert_eq!(siege_hq_attackable_by_clan(&state, hq_oid, rival_clan), Some(false));
        assert!(!is_npc_attackable_by_actor(&state, hq_oid, rival_id as u32, true));
        state.npc_world.siege_runtime.hqs.get_mut(&(1, atk_clan)).unwrap().alive = true;
        let lethal = super::combat::apply_damage_to_npc(
            &mut state, rival_id as u32, hq_oid, 100_000, 10_030, &mut out, None, false, super::combat::Credit::Player, None
        ).dealt;
        assert!(lethal > 0);
        assert_eq!(
            super::combat::apply_damage_to_npc(&mut state, rival_id as u32, hq_oid, 100, 10_040, &mut out, None, false, super::combat::Credit::Player, None).dealt,
            0
        );
    }

    #[test]
    fn hydrate_castle_doors_populates_peace_doors_without_duplicating_on_siege_start() {
        let (_tmp, runtime) = setup_clan_runtime("hydrate_castle_doors");
        let mut state = runtime.state.lock().unwrap();
        let expected_gludio = castle_doors_def(GLUDIO_DEF.id).len();
        let st = &mut *state;
        hydrate_castle_doors(
            st.sim.config.sieges.door_hp_scale,
            &mut st.aoi_grid,
            &mut st.npc_world.siege_runtime,
            &mut st.geodata,
        );
        let expected_total =
            expected_gludio + CASTLE_DEFS.iter().map(|c| c.doors.len()).sum::<usize>();
        assert_eq!(state.npc_world.siege_runtime.doors.len(), expected_total);
        assert!(state.npc_world.siege_runtime.towers.is_empty());
        assert!(state.npc_world.siege_runtime.artifacts.is_empty());
        let d1_oid = state.npc_world.siege_runtime.door_by_catalog_id[&19210001];
        let d2_oid = state.npc_world.siege_runtime.door_by_catalog_id[&19210002];
        assert!(!state.npc_world.siege_runtime.doors[&d1_oid].open);
        assert!(!state.npc_world.siege_runtime.doors[&d2_oid].open);
        let mut out = Vec::new();
        assert_eq!(
            toggle_castle_doors(
                &mut state,
                GLUDIO_DEF.id,
                &[19210001, 19210002],
                true,
                None,
                &mut out
            ),
            Ok(2)
        );
        assert!(state.npc_world.siege_runtime.doors[&d1_oid].open);
        assert!(state.npc_world.siege_runtime.doors[&d2_oid].open);
        // Confirm peacetime open cleared geodata LOS on a flat synthetic region (19, 21, z=-2787).
        let zb = (-2787i16).to_le_bytes();
        state
            .geodata
            .register_test_region(19, 21, vec![0i32; 256 * 256], vec![0u8, zb[0], zb[1]])
            .unwrap();
        assert!(
            state
                .geodata
                .has_line_of_sight((-18_416, 112_965, -2_787), (-18_416, 113_165, -2_787)),
            "peacetime-opened Gludio gate must clear geodata LOS before siege start"
        );
        // Activating siege must reset peacetime-opened doors back to default closed state,
        // restore geodata blocking, avoid duplicating doors, and emit attackable DoorStatusUpdate (0x4d).
        if let Some(d) = state.npc_world.siege_runtime.doors.get_mut(&d1_oid) {
            d.hp = d.max_hp / 2;
        }
        state.sim.sieges.push(CastleState {
            id: GLUDIO_DEF.id,
            name: GLUDIO_DEF.name.to_string(),
            owner_clan_id: None,
            attacker_clan_id: None,
            registrations: Vec::new(),
            active: true,
            starts_at: 0,
            ends_at: 7_200_000,
            lead_ms: 0,
            interval_ms: 1,
            duration_ms: 7_200_000,
            score: 0.0,
            tax_percent: l2_siege_core::tax::STARTING_TAX_PCT,
            treasury: 0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            route: None,
            route_requested: false,
        });
        let tick_now = state.npc_world.siege_runtime.next_tick_ms;
        out.clear();
        tick_siege_structures(&runtime.world_data, &runtime.store, &mut state, tick_now, &mut out);
        assert_eq!(state.npc_world.siege_runtime.doors.len(), expected_total);
        assert_eq!(state.npc_world.siege_runtime.door_by_catalog_id[&19210001], d1_oid);
        assert!(!state.npc_world.siege_runtime.doors[&d1_oid].open, "siege start must re-close gate 19210001");
        assert!(!state.npc_world.siege_runtime.doors[&d2_oid].open, "siege start must re-close gate 19210002");
        assert_eq!(
            state.npc_world.siege_runtime.doors[&d1_oid].hp,
            state.npc_world.siege_runtime.doors[&d1_oid].max_hp,
            "siege start must restore full door HP"
        );
        assert!(
            !state
                .geodata
                .has_line_of_sight((-18_416, 112_965, -2_787), (-18_416, 113_165, -2_787)),
            "siege start must restore closed geodata LOS barrier on gate 19210001"
        );
    }

    #[test]
    fn spawn_castle_guards_wires_siege_template_aggro_and_clans() {
        let (_tmp, runtime) = setup_clan_runtime("siege-guards-5c");
        let mut state = runtime.state.lock().unwrap();
        let innadril_id = CASTLE_DEFS
            .iter()
            .find(|c| c.name == "Innadril")
            .expect("Innadril castle def")
            .id;
        let spawned = spawn_castle_guards(&runtime.world_data, &mut state, innadril_id, None);
        assert!(spawned > 0, "expected Innadril guards to spawn");

        let find_guard = |npc_id: u32| {
            let oid = state
                .npc_world
                .siege_runtime
                .guards
                .iter()
                .find(|g| g.castle_id == innadril_id && g.npc_id == npc_id)
                .and_then(|g| g.object_id)
                .unwrap_or_else(|| panic!("guard {npc_id} not spawned"));
            (
                state.hot_world.get_entity(oid).expect("guard entity"),
                state.npc_world.npcs[&oid].blueprint.clone().expect("guard blueprint"),
            )
        };

        // Aggressive Innadril leader (12572): 500 aggro radius, FLAG_HOSTILE, door_clan + innadrile_siege_clan.
        let (knight_snap, knight_bp) = find_guard(12572);
        assert_eq!(knight_snap.aggro_radius, 500.0);
        assert_ne!(knight_snap.flags & l2_hot_world_core::FLAG_HOSTILE, 0);
        assert_ne!(knight_snap.flags & FLAG_SIEGE_GUARD, 0);
        assert_eq!(knight_bp.clan_name.as_ref(), "door_clan, innadrile_siege_clan");
        assert_eq!(knight_bp.help_radius, 1200.0);

        // Passive Innadril wizard (12575): 0 aggro radius, no FLAG_HOSTILE, still shares door_clan.
        let (wiz_snap, wiz_bp) = find_guard(12575);
        assert_eq!(wiz_snap.aggro_radius, 0.0);
        assert_eq!(wiz_snap.flags & l2_hot_world_core::FLAG_HOSTILE, 0);
        assert_eq!(wiz_bp.clan_name.as_ref(), "door_clan, innadrile_siege_clan");

        // Non-hostile artifact/doorman helper stays passive with zero aggro and empty clan.
        let (dm_tmpl, dm_bp, dm_aggro, dm_flags) =
            build_siege_guard_template_and_blueprint(&runtime.world_data, 12825);
        assert!(!dm_tmpl.hostile);
        assert_eq!(dm_aggro, 0.0);
        assert_eq!(dm_flags & l2_hot_world_core::FLAG_HOSTILE, 0);
        assert_eq!(dm_bp.expect("doorman 12825 blueprint").clan_name.as_ref(), "");
        assert!(knight_snap.move_speed > 0.0, "mobile siege guard must carry run_spd move_speed");

        // Goddard siege guards carry canonical godad_siege_clan; doormen have empty clan.
        let (_, god_bp, _, _) =
            build_siege_guard_template_and_blueprint(&runtime.world_data, 12793);
        assert_eq!(
            god_bp.expect("Goddard guard 12793 blueprint").clan_name.as_ref(),
            "door_clan, godad_siege_clan"
        );
        for dm_id in [12825, 12826, 12827] {
            let (_, bp, _, _) =
                build_siege_guard_template_and_blueprint(&runtime.world_data, dm_id);
            assert_eq!(
                bp.expect("Goddard doorman blueprint").clan_name.as_ref(),
                "",
                "Goddard doorman {dm_id} clan must be empty"
            );
        }
    }

    #[test]
    fn siege_guard_only_aggros_registered_attackers_during_active_siege() {
        let (_tmp, runtime) = setup_clan_runtime("siege-guard-hostility");
        let mut state = runtime.state.lock().unwrap();
        let innadril_id = CASTLE_DEFS
            .iter()
            .find(|c| c.name == "Innadril")
            .expect("Innadril castle def")
            .id;

        let owner_id = spawn_clan_player(&runtime, &mut state, 1, "headless-account-1", "HeadlessOwner", 65);
        let defender_id = spawn_clan_player(&runtime, &mut state, 2, "headless-account-2", "HeadlessDef", 65);
        let ally_id = spawn_clan_player(&runtime, &mut state, 3, "headless-account-3", "HeadlessAlly", 65);
        let neutral_id = spawn_clan_player(&runtime, &mut state, 4, "headless-account-4", "HeadlessNeut", 65);
        let attacker_id = spawn_clan_player(&runtime, &mut state, 5, "headless-account-5", "HeadlessAtk", 65);

        let (owner_clan, def_clan, ally_clan, atk_clan, shared_ally_id) = {
            let mut st = runtime.store.lock().unwrap();
            let c_owner = st.create_clan("headless-owner", owner_id).unwrap();
            let c_def = st.create_clan("headless-def", defender_id).unwrap();
            let c_ally = st.create_clan("headless-ally", ally_id).unwrap();
            let c_atk = st.create_clan("headless-atk", attacker_id).unwrap();
            let ally = st.create_alliance("headless-alliance", c_owner.id, 1_000).unwrap();
            st.add_clan_to_alliance(ally.id, c_ally.id).unwrap();
            (c_owner.id, c_def.id, c_ally.id, c_atk.id, ally.id)
        };
        for (conn, cid, aid) in [
            (1, owner_clan, shared_ally_id),
            (2, def_clan, 0),
            (3, ally_clan, shared_ally_id),
            (4, 0, 0),
            (5, atk_clan, 0),
        ] {
            let a = state.sessions.get_mut(&conn).unwrap().actor.as_mut().unwrap();
            a.clan_id = cid;
            a.clan_ally_id = aid;
        }

        // Remove owner session from online map to prove owner_ally_ids protects allies even when owner is offline.
        state.sessions.remove(&1);
        state.char_to_conn.remove(&owner_id);

        state.sim.sieges.push(CastleState {
            id: innadril_id,
            name: "Innadril".to_string(),
            starts_at: 0,
            ends_at: 7_200_000,
            active: true,
            owner_clan_id: Some(owner_clan),
            attacker_clan_id: None,
            registrations: vec![
                (def_clan, "defender".to_string()),
                (atk_clan, "attacker".to_string()),
            ],
            lead_ms: 0,
            interval_ms: 1,
            duration_ms: 7_200_000,
            score: 0.0,
            tax_percent: l2_siege_core::tax::STARTING_TAX_PCT,
            treasury: 0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            route: None,
            route_requested: false,
        });

        let mut out = Vec::new();
        state.npc_world.siege_runtime.next_tick_ms = 0;
        tick_siege_structures(&runtime.world_data, &runtime.store, &mut state, 1_000, &mut out);
        let guard_oid = state
            .npc_world
            .siege_runtime
            .guards
            .iter()
            .find(|g| g.castle_id == innadril_id && g.npc_id == 12572)
            .and_then(|g| g.object_id)
            .expect("Innadril guard 12572 spawned");
        let gsnap = state.hot_world.get_entity(guard_oid).expect("guard snapshot");
        let (gx, gy, gz) = (gsnap.x, gsnap.y, gsnap.z);

        // Place each non-attacker directly beside guard 12572 and confirm none are aggroed or engaged.
        for (label, pid) in [
            ("defender", defender_id),
            ("owner-ally (owner offline)", ally_id),
            ("neutral", neutral_id),
        ] {
            let _ = state.hot_world.set_position(pid as u32, gx + 100.0, gy, gz);
            assert!(
                !siege_guard_can_attack_target(&state, guard_oid, pid as u32),
                "guard must not attack {label}"
            );
            super::combat::tick_npc_aggro(&mut state, 20_000, &mut out);
            assert!(
                state.npc_world.npcs[&guard_oid].combat.is_none(),
                "guard must not aggro {label}"
            );
            // Move far away before testing next candidate.
            let _ = state.hot_world.set_position(pid as u32, gx + 5_000.0, gy, gz);
        }

        // Also re-attach owner session briefly to verify castle owner is blocked directly too.
        let owner_id2 = spawn_clan_player(&runtime, &mut state, 6, "headless-account-6", "HeadlessOwn2", 65);
        {
            let a = state.sessions.get_mut(&6).unwrap().actor.as_mut().unwrap();
            a.clan_id = owner_clan;
            a.clan_ally_id = shared_ally_id;
        }
        let _ = state.hot_world.set_position(owner_id2 as u32, gx + 100.0, gy, gz);
        assert!(!siege_guard_can_attack_target(&state, guard_oid, owner_id2 as u32));
        super::combat::tick_npc_aggro(&mut state, 20_000, &mut out);
        assert!(state.npc_world.npcs[&guard_oid].combat.is_none());
        let _ = state.hot_world.set_position(owner_id2 as u32, gx + 5_000.0, gy, gz);

        // Positive control: summon checks resolve owner clan (attacker summon allowed, ally summon blocked).
        let ally_summon_id = 999_001u32;
        let atk_summon_id = 999_002u32;
        state.npc_world.summons.insert(
            ally_summon_id,
            super::summon::SummonState::new_servitor(
                ally_id, 1276, super::summon::SummonControlMode::Idle, true, 60_000, 60_000, 1000, 1000, 0, 0, 0, 0, 0, 0,
            ),
        );
        state.npc_world.summons.insert(
            atk_summon_id,
            super::summon::SummonState::new_servitor(
                attacker_id, 1276, super::summon::SummonControlMode::Idle, true, 60_000, 60_000, 1000, 1000, 0, 0, 0, 0, 0, 0,
            ),
        );
        assert!(!siege_guard_can_attack_target(&state, guard_oid, ally_summon_id));
        assert!(siege_guard_can_attack_target(&state, guard_oid, atk_summon_id));

        // Positive control: registered attacker inside 500 units IS aggroed and engaged!
        let _ = state.hot_world.set_position(attacker_id as u32, gx + 100.0, gy, gz);
        assert!(siege_guard_can_attack_target(&state, guard_oid, attacker_id as u32));
        super::combat::tick_npc_aggro(&mut state, 20_000, &mut out);
        assert_eq!(
            state.npc_world.npcs[&guard_oid].combat.map(|c| c.target_id),
            Some(attacker_id as u32),
            "guard must aggro and engage registered attacker"
        );
    }

    #[test]
    fn register_siege_golem_enables_door_damage_and_unregisters_cleanly() {
        let (_tmp, runtime) = setup_clan_runtime("register-siege-golem");
        let mut state = runtime.state.lock().unwrap();
        let castle_id = CASTLE_DEFS
            .iter()
            .find(|c| c.name == "Innadril")
            .expect("Innadril castle def")
            .id;
        let owner_id = spawn_clan_player(&runtime, &mut state, 1, "headless-account-1", "HeadlessGolemOwn", 65);
        let attacker_id = spawn_clan_player(&runtime, &mut state, 2, "headless-account-2", "HeadlessGolemAtk", 65);
        let (owner_clan, atk_clan) = {
            let mut st = runtime.store.lock().unwrap();
            let c_owner = st.create_clan("headless-g-owner", owner_id).unwrap();
            let c_atk = st.create_clan("headless-g-atk", attacker_id).unwrap();
            (c_owner.id, c_atk.id)
        };
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = owner_clan;
        state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap().clan_id = atk_clan;
        state.sim.sieges.push(CastleState {
            id: castle_id,
            name: "Innadril".to_string(),
            starts_at: 0,
            ends_at: 7_200_000,
            active: true,
            owner_clan_id: Some(owner_clan),
            attacker_clan_id: None,
            registrations: vec![(atk_clan, "attacker".to_string())],
            lead_ms: 0,
            interval_ms: 1,
            duration_ms: 7_200_000,
            score: 0.0,
            tax_percent: l2_siege_core::tax::STARTING_TAX_PCT,
            treasury: 0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            route: None,
            route_requested: false,
        });
        state.npc_world.siege_runtime.active_castles.insert(castle_id);
        let door_oid = 900_888u32;
        state.npc_world.siege_runtime.doors.insert(
            door_oid,
            CastleDoorState {
                object_id: door_oid,
                door_id: 19160002,
                castle_id,
                group: "outer",
                x: -18120.0,
                y: 109450.0,
                z: -2490.0,
                hp: 10_000,
                max_hp: 10_000,
                open: false,
                default_open: false,
                invulnerable: false,
                p_def: 100,
            },
        );
        let golem_oid = 888_123u32;
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: golem_oid,
            flags: FLAG_ALIVE,
            hp: 5000.0, max_hp: 5000.0, mp: 100.0, max_mp: 100.0, cp: 0.0, max_cp: 0.0,
            hp_regen: 1.0, mp_regen: 1.0, cp_regen: 0.0,
            x: -18120.0, y: 109450.0, z: -2490.0, move_speed: 100.0,
            aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        let mut out = Vec::new();
        assert!(!register_siege_golem(&mut state, golem_oid, attacker_id, 1128));
        assert!(!register_siege_golem(&mut state, golem_oid, owner_id, 13));
        assert_eq!(apply_damage_to_door(&mut state, golem_oid, door_oid, 500, &mut out), 0);
        if let Some(bf) = battlefield_for_castle(castle_id) {
            let cx = ((bf.bounds[0] + bf.bounds[3]) / 2.0) as f32;
            let cy = (bf.bounds[1] + 50.0) as f32;
            let cz = ((bf.bounds[2] + bf.bounds[5]) / 2.0) as f32;
            let _ = state.hot_world.set_position(attacker_id as u32, cx, cy, cz);
        }
        state.npc_world.summons.insert(
            golem_oid,
            super::summon::SummonState::new_servitor(
                attacker_id, 13, super::summon::SummonControlMode::Idle, false, 60_000, 60_000, 1000, 1000, 0, 0, 0, 0, 0, 0,
            ),
        );
        assert!(register_siege_golem(&mut state, golem_oid, attacker_id, 13));
        assert!(is_registered_siege_golem(&state, golem_oid));
        // The original coordinates are in Gludio, not the active Innadril siege.
        assert_eq!(apply_damage_to_door(&mut state, golem_oid, door_oid, 500, &mut out), 0);
        assert!(!is_registered_siege_golem(&state, golem_oid));
        let pos = state.hot_world.get_entity(attacker_id as u32).unwrap();
        assert!(state.hot_world.set_position(golem_oid, pos.x, pos.y, pos.z));
        let door = state.npc_world.siege_runtime.doors.get_mut(&door_oid).unwrap();
        (door.x, door.y, door.z) = (pos.x.into(), pos.y.into(), pos.z.into());
        assert!(register_siege_golem(&mut state, golem_oid, attacker_id, 13));
        assert_eq!(apply_damage_to_door(&mut state, golem_oid, door_oid, 500, &mut out), 500);
        // Switching the owner's live clan must reject door damage and unregister the golem.
        state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap().clan_id = owner_clan;
        assert_eq!(apply_damage_to_door(&mut state, golem_oid, door_oid, 500, &mut out), 0);
        assert!(!is_registered_siege_golem(&state, golem_oid));
        // Positive re-check with matching live clan + explicit unregister.
        state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap().clan_id = atk_clan;
        assert!(register_siege_golem(&mut state, golem_oid, attacker_id, 13));
        unregister_siege_golem(&mut state, golem_oid);
        assert!(!is_registered_siege_golem(&state, golem_oid));
        assert_eq!(apply_damage_to_door(&mut state, golem_oid, door_oid, 500, &mut out), 0);
    }

    #[test]
    fn chamberlain_treasury_door_upgrade_repair_banish_and_siege_skill_gates() {
        // is_siege_skill covers 246/247/326 plus 13/299/4079/4230, and rejects unrelated skills.
        for sid in [246_u32, 247, 326, 13, 299, 4079, 4230] {
            assert!(is_siege_skill(sid), "expected siege skill {sid}");
        }
        for sid in [1_u32, 100, 1177, 2098, 4078] {
            assert!(!is_siege_skill(sid), "unexpected siege skill {sid}");
        }

        let (_tmp, runtime) = setup_clan_runtime("chamberlain_new_3_11");
        let mut state = runtime.state.lock().unwrap();
        let owner_id = spawn_clan_player(&runtime, &mut state, 1, "headless-account-1", "HeadlessLord", 75);
        let member_id = spawn_clan_player(&runtime, &mut state, 2, "headless-account-2", "HeadlessMem", 75);
        let outsider_id = spawn_clan_player(&runtime, &mut state, 3, "headless-account-3", "HeadlessOut", 75);
        let (owner_clan, other_clan) = {
            let mut st = runtime.store.lock().unwrap();
            let c1 = st.create_clan("headless-clan-1", owner_id).unwrap();
            st.set_clan_level(c1.id, 4).unwrap();
            st.add_clan_member(c1.id, member_id, 0).unwrap();
            let c2 = st.create_clan("headless-clan-2", outsider_id).unwrap();
            st.insert_adena_stack_for_test(owner_id, 20_000_000);
            st.save_castle_finance(&[crate::persistence::CastleFinanceUpdate {
                castle_id: 1,
                tax_percent: 10,
                treasury: 10_000_000,
            }])
            .unwrap();
            (c1.id, c2.id)
        };
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = owner_clan;
        state.sessions.get_mut(&2).unwrap().actor.as_mut().unwrap().clan_id = owner_clan;
        state.sessions.get_mut(&3).unwrap().actor.as_mut().unwrap().clan_id = other_clan;
        state.sim.sieges.push(CastleState {
            id: 1,
            name: "Gludio".to_string(),
            owner_clan_id: Some(owner_clan),
            attacker_clan_id: None,
            registrations: vec![(other_clan, "attacker".to_string())],
            active: false,
            starts_at: 0,
            ends_at: 7_200_000,
            lead_ms: 0,
            interval_ms: 1,
            duration_ms: 7_200_000,
            score: 0.0,
            tax_percent: 10,
            treasury: 10_000_000,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            route: None,
            route_requested: false,
        });
        ensure_castle_structures(&runtime.world_data, &mut state, 1);

        // Position leader & member at Gludio Chamberlain (12252); wire talk session.
        let chmb_oid = 990_001_u32;
        let (cx, cy, cz) = (-18_115.0_f64, 109_560.0_f64, -2_488.0_f64);
        spawn_talk_npc_at(&runtime, &mut state, chmb_oid, 12252, cx, cy, cz);
        for conn in [1_u64, 2] {
            let pid = state.sessions[&conn].actor.as_ref().unwrap().char_id as u32;
            let _ = state.hot_world.set_position(pid, cx as f32, cy as f32, cz as f32);
            set_active_talk(&mut state, conn, chmb_oid, 12252);
        }
        let mut out = Vec::new();
        // Member without privilege rejected on vault / door_upgrade / banish_outsiders.
        chamberlain_bypass(&runtime, &mut state, 2, &["castle-chamberlain", "vault", "withdraw", "100"], &mut out);
        assert_eq!(state.sim.sieges[0].treasury, 10_000_000);
        chamberlain_bypass(&runtime, &mut state, 2, &["castle-chamberlain", "door_upgrade", "19210001", "2"], &mut out);
        assert_eq!(state.sim.sieges[0].treasury, 10_000_000);
        chamberlain_bypass(&runtime, &mut state, 2, &["castle-chamberlain", "banish_outsiders"], &mut out);

        // Vault deposit + withdraw conserve Adena atomically.
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "vault", "deposit", "1000000"], &mut out);
        assert_eq!(state.sim.sieges[0].treasury, 11_000_000);
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "vault", "withdraw", "500000"], &mut out);
        assert_eq!(state.sim.sieges[0].treasury, 10_500_000);
        // Over-treasury withdraw rejected cleanly.
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "vault", "withdraw", "99000000"], &mut out);
        assert_eq!(state.sim.sieges[0].treasury, 10_500_000);

        // Door upgrade (tier 2 = 200% HP, cost 3,000,000), invalid tier, duplicate tier, and destroyed door rejected with 0 debit.
        let door_oid = state.npc_world.siege_runtime.door_by_catalog_id[&19_210_001];
        let base_hp = state.npc_world.siege_runtime.doors[&door_oid].max_hp;
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "door_upgrade", "19210001", "4"], &mut out);
        assert_eq!(state.npc_world.siege_runtime.doors[&door_oid].max_hp, base_hp);
        // Destroyed door cannot be reinforced without repairing first (0 debit).
        state.npc_world.siege_runtime.doors.get_mut(&door_oid).unwrap().hp = 0;
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "door_upgrade", "19210001", "2"], &mut out);
        assert_eq!(state.sim.sieges[0].treasury, 10_500_000);
        assert_eq!(state.npc_world.siege_runtime.doors[&door_oid].max_hp, base_hp);
        state.npc_world.siege_runtime.doors.get_mut(&door_oid).unwrap().hp = base_hp;
        // Valid tier 2 upgrade persists to SQLite without free-healing current HP.
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "door_upgrade", "19210001", "2"], &mut out);
        assert_eq!(state.npc_world.siege_runtime.doors[&door_oid].max_hp, base_hp * 2);
        assert_eq!(state.npc_world.siege_runtime.doors[&door_oid].hp, base_hp);
        assert_eq!(state.sim.sieges[0].treasury, 7_500_000);
        // Duplicate tier 2 upgrade rejected with 0 debit.
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "door_upgrade", "19210001", "2"], &mut out);
        assert_eq!(state.sim.sieges[0].treasury, 7_500_000);
        // Simulate server restart hydration: persisted upgrade restores upgraded max_hp.
        {
            let mut restarted_runtime = SiegeRuntimeState::default();
            let mut grid = super::SpatialGrid2D::new(256.0).unwrap();
            hydrate_castle_doors_for_castle(1.0, &mut restarted_runtime, &mut grid, 1);
            apply_persisted_door_upgrades(&runtime.store, 1.0, &mut restarted_runtime);
            let r_oid = restarted_runtime.door_by_catalog_id[&19_210_001];
            assert_eq!(restarted_runtime.doors[&r_oid].max_hp, base_hp * 2);
            assert_eq!(restarted_runtime.doors[&r_oid].hp, base_hp * 2);
        }

        // Damage door halfway -> repair restores full HP & charges proportional cost (500,000).
        let upgraded_hp = state.npc_world.siege_runtime.doors[&door_oid].max_hp;
        state.npc_world.siege_runtime.doors.get_mut(&door_oid).unwrap().hp = upgraded_hp / 2;
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "door_repair", "19210001"], &mut out);
        assert_eq!(state.npc_world.siege_runtime.doors[&door_oid].hp, upgraded_hp);
        assert_eq!(state.sim.sieges[0].treasury, 7_000_000);

        // Banish outsiders ejects non-owner inside castle grounds, leaves owner clan member inside.
        let g = castle_grounds_zone(1).expect("Gludio grounds zone");
        let (gx, gy, gz) = (
            (g.bounds[0] + g.bounds[3]) * 0.5,
            (g.bounds[1] + g.bounds[4]) * 0.5,
            (g.bounds[2] + g.bounds[5]) * 0.5,
        );
        let _ = state.hot_world.set_position(outsider_id as u32, gx as f32, gy as f32, gz as f32);
        let _ = state.hot_world.set_position(member_id as u32, gx as f32, gy as f32, gz as f32);
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "banish_outsiders"], &mut out);
        let out_snap = state.hot_world.get_entity(outsider_id as u32).unwrap();
        let mem_snap = state.hot_world.get_entity(member_id as u32).unwrap();
        assert!(!zone_contains(g, f64::from(out_snap.x), f64::from(out_snap.y), f64::from(out_snap.z)), "outsider must be banished");
        assert!(zone_contains(g, f64::from(mem_snap.x), f64::from(mem_snap.y), f64::from(mem_snap.z)), "owner member must remain");

        // During active siege: chamberlain management rejected and siege door skills validate doors only.
        state.sim.sieges[0].active = true;
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "vault", "withdraw", "100"], &mut out);
        assert_eq!(state.sim.sieges[0].treasury, 7_000_000);
        // Move attacker inside Gludio battlefield for siege skill validation.
        let bf = battlefield_for_castle(1).expect("Gludio battlefield");
        let (bx, by, bz) = (
            (bf.bounds[0] + bf.bounds[3]) * 0.5,
            (bf.bounds[1] + bf.bounds[4]) * 0.5,
            (bf.bounds[2] + bf.bounds[5]) * 0.5,
        );
        runtime.store.lock().unwrap().set_clan_level(other_clan, 4).unwrap();
        let _ = state.hot_world.set_position(outsider_id as u32, bx as f32, by as f32, bz as f32);
        assert!(validate_siege_skill_target(&runtime.world_data, &runtime.store, &mut state, 3, 13, outsider_id as u32).is_ok());
        assert!(validate_siege_skill_target(&runtime.world_data, &runtime.store, &mut state, 3, 299, outsider_id as u32).is_ok());
        assert!(validate_siege_skill_target(&runtime.world_data, &runtime.store, &mut state, 3, 4079, door_oid).is_ok());
        assert!(validate_siege_skill_target(&runtime.world_data, &runtime.store, &mut state, 3, 4230, door_oid).is_ok());
        assert!(validate_siege_skill_target(&runtime.world_data, &runtime.store, &mut state, 3, 4079, chmb_oid).is_err());
        // Drive the real `tick_player_skill_cast` dispatcher with `is_damage_skill: true` so
        // `4079`/`4230` cannot be shadowed by generic `apply_skill_damage`.
        let make_hammer_cast = |land_at_ms: u64| super::skills::PlayerActiveCast {
            unlock_door_chance: 0.0,
            skill_id: 4079,
            skill_level: 1,
            target_id: door_oid,
            magic_skill: false,
            uses_magic_formula: false,
            trait_kind: l2_hot_combat_core::DamageTrait::None,
            mp_cost: 0.0,
            hp_cost: 0.0,
            power: 500.0,
            base_crit_rate: 0.0,
            magic_level: 60.0,
            level_depend: 0.0,
            rolls_magic_level: false,
            is_enemy_target: true,
            is_damage_skill: true,
            is_effect_skill: false,
            is_spoil: false,
            is_sweep: false,
            is_sow: false,
            is_harvest: false,
            spoil_on_hit: false,
            is_drain_skill: false,
            is_cleanse_skill: false,
            is_create_item_skill: false,
            landing_kind: super::skills::CastLandingKind::None,
            area_radius: 0.0,
            is_aura: false,
            force: true,
            target_is_party: false,
            target_is_ally: false,
            cp_damage_percent: 0.0,
            mana_heal_percent: 0.0,
            recall_where: super::skills::RecallWhere::Town,
            over_hit: false,
            hp_link: false,
            turn_back: false,
            remove_target: false,
            is_seed_skill: false,
            is_resurrect_skill: false,
            resurrect_percent: 0.0,
            effect_range: 150.0,
            lethal: None,
            is_summon_skill: false,
            absorb_part: 0.0,
            absorb_abs: 0.0,
            consume_item_id: 0,
            consume_item_count: 0,
            summon_npc_template_id: 0,
            summon_item_id: 0,
            summon_item_count: 0,
            is_corpse_target: false,
            launch_at_ms: None,
            launched: true,
            land_at_ms,
            cool_end_ms: land_at_ms,
            landed: false,
            is_item_skill: false,
            weapon_self_id: 0,
        };
        let out_contains_text = |cmds: &[OutboundCmd], needle: &str| {
            let needle_bytes: Vec<u8> = needle.encode_utf16().flat_map(u16::to_le_bytes).collect();
            cmds.iter().any(|cmd| match cmd {
                OutboundCmd::Send(_, data) => {
                    data.windows(needle_bytes.len()).any(|w| w == needle_bytes.as_slice())
                }
                _ => false,
            })
        };
        let now_cast = state.wall_clock.now_ms();
        // Unregistered caster rejected through `tick_player_skill_cast` (0 door damage).
        let hp_unreg = state.npc_world.siege_runtime.doors[&door_oid].hp;
        out.clear();
        state.sessions.get_mut(&3).unwrap().combat.active_cast = Some(make_hammer_cast(now_cast));
        super::skills::tick_player_skill_cast(&runtime.world_data, &runtime.store, &mut state, 3, outsider_id as u32, true, now_cast + 1, &mut out);
        assert_eq!(state.npc_world.siege_runtime.doors[&door_oid].hp, hp_unreg);
        assert!(state.sessions[&3].combat.active_cast.is_none());
        assert!(out_contains_text(&out, "registered siege golem"), "expected golem rejection message");
        // Registered siege golem applies real door damage through `tick_player_skill_cast`.
        let golem_oid = 995_001_u32;
        state.npc_world.summons.insert(
            golem_oid,
            super::summon::SummonState::new_servitor(
                outsider_id,
                13,
                super::summon::SummonControlMode::Idle,
                false,
                60_000,
                60_000,
                1000,
                1000,
                0,
                0,
                0,
                0,
                0,
                0,
            ),
        );
        assert!(register_siege_golem(&mut state, golem_oid, outsider_id, 13));
        let hp_before_hammer = state.npc_world.siege_runtime.doors[&door_oid].hp;
        out.clear();
        state.sessions.get_mut(&3).unwrap().combat.active_cast = Some(make_hammer_cast(now_cast + 10));
        super::skills::tick_player_skill_cast(&runtime.world_data, &runtime.store, &mut state, 3, outsider_id as u32, true, now_cast + 11, &mut out);
        assert!(state.npc_world.siege_runtime.doors[&door_oid].hp < hp_before_hammer);
        // LoS-blocked 4079 is rejected at cast start AND landing.
        let door_pos = state.npc_world.siege_runtime.doors[&door_oid].clone();
        let (dx, dy, dz) = (door_pos.x.round() as i32, door_pos.y.round() as i32, door_pos.z.round() as i32);
        let wall_x = dx - 128;
        let rx = l2_geodata_core::region_x_of(dx);
        let ry = l2_geodata_core::region_y_of(dy);
        let (ridx, rbytes) = super::super::geodata::NativeGeodata::test_region_with_wall_block(
            dz as i16,
            (dz + 500) as i16,
            wall_x,
            dy,
        );
        state.geodata.register_test_region(rx, ry, ridx, rbytes).unwrap();
        let _ = state.hot_world.set_position(outsider_id as u32, (dx - 256) as f32, dy as f32, dz as f32);
        assert_eq!(
            validate_siege_skill_target(&runtime.world_data, &runtime.store, &mut state, 3, 4079, door_oid),
            Err("Cannot see target door.")
        );
        let hp_before_los_block = state.npc_world.siege_runtime.doors[&door_oid].hp;
        out.clear();
        state.sessions.get_mut(&3).unwrap().combat.active_cast = Some(make_hammer_cast(now_cast + 20));
        super::skills::tick_player_skill_cast(&runtime.world_data, &runtime.store, &mut state, 3, outsider_id as u32, true, now_cast + 21, &mut out);
        assert_eq!(state.npc_world.siege_runtime.doors[&door_oid].hp, hp_before_los_block);
        assert!(out_contains_text(&out, "Cannot see target door."), "expected LoS rejection message");
    }

    #[test]
    fn siege_info_attacker_and_defender_lists_emit_c4_wire_and_reject_invalid_castle() {
        use l2_c4_protocol::PacketReader;

        let (_dir, runtime) = super::clan::tests::setup_clan_runtime("siege_wire_2c4b");
        let mut state = runtime.state.lock().unwrap();
        let owner_lead = super::clan::tests::spawn_clan_player(&runtime, &mut state, 1, "headless_sw1", "SiegeOwner", 50);
        let att_lead = super::clan::tests::spawn_clan_player(&runtime, &mut state, 2, "headless_sw2", "SiegeAtt", 50);
        let def_lead = super::clan::tests::spawn_clan_player(&runtime, &mut state, 3, "headless_sw3", "SiegeDef", 50);
        let (owner_clan, att_clan, def_clan) = {
            let mut st = runtime.store.lock().unwrap();
            let c1 = st.create_clan("OwnerClan", owner_lead).unwrap();
            let c2 = st.create_clan("AttClan", att_lead).unwrap();
            let c3 = st.create_clan("DefClan", def_lead).unwrap();
            (c1.id, c2.id, c3.id)
        };
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = owner_clan;
        let castle_id = 1_u32;
        if !state.sim.sieges.iter().any(|c| c.id == castle_id) {
            state.sim.sieges.push(CastleState {
                id: castle_id,
                name: "Gludio".to_string(),
                starts_at: 1_700_000_000_000,
                ends_at: 1_700_007_200_000,
                active: false,
                owner_clan_id: Some(owner_clan),
                attacker_clan_id: None,
                tax_percent: 5,
                treasury: 0,
                registrations: vec![
                    (att_clan, "attacker".to_string()),
                    (def_clan, "defender".to_string()),
                ],
                score: 0.0,
                herald_x: 0,
                herald_y: 0,
                herald_z: 0,
                interval_ms: 0,
                lead_ms: 0,
                duration_ms: 7_200_000,
                route: None,
                route_requested: false,
            });
        } else if let Some(c) = state.sim.sieges.iter_mut().find(|c| c.id == castle_id) {
            c.owner_clan_id = Some(owner_clan);
            c.registrations = vec![
                (att_clan, "attacker".to_string()),
                (def_clan, "defender".to_string()),
            ];
            c.active = false;
        }
        let bodies_for = |cmds: &[OutboundCmd], cid: u64| -> Vec<Vec<u8>> {
            cmds.iter()
                .filter_map(|cmd| match cmd {
                    OutboundCmd::Send(id, f) if *id == cid => {
                        l2_c4_protocol::unframe_body(f).ok().map(|b| b.to_vec())
                    }
                    _ => None,
                })
                .collect()
        };

        // SiegeInfo (0xc9): owner sees is_owner=1 with real clan/leader names.
        let mut out = Vec::new();
        runtime.on_request_castle_siege_info(&mut state, 1, castle_id as i32, &mut out);
        let c9 = bodies_for(&out, 1).into_iter().find(|b| b.first() == Some(&0xc9)).expect("0xc9");
        let mut r = PacketReader::new(&c9);
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()), (1, 1, owner_clan as i32));
        assert_eq!(r.read_s().unwrap(), "OwnerClan");
        assert_eq!(r.read_s().unwrap(), "SiegeOwner");
        assert_eq!(c9.len() % 8, 0);

        // SiegeAttackerList (0xca): carries AttClan.
        out.clear();
        runtime.on_request_castle_siege_attacker_list(&mut state, 2, castle_id as i32, &mut out);
        let ca = bodies_for(&out, 2).into_iter().find(|b| b.first() == Some(&0xca)).expect("0xca");
        let mut r = PacketReader::new(&ca);
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()), (1, 1, 1, 0, 1, 1));
        assert_eq!(r.read_d().unwrap(), att_clan as i32);
        assert_eq!(r.read_s().unwrap(), "AttClan");
        assert_eq!(r.read_s().unwrap(), "SiegeAtt");
        assert_eq!(ca.len() % 8, 0);

        // SiegeDefenderList (0xcb): owner (type 1) + approved defender (type 2).
        out.clear();
        runtime.on_request_castle_siege_defender_list(&mut state, 1, castle_id as i32, &mut out);
        let cb = bodies_for(&out, 1).into_iter().find(|b| b.first() == Some(&0xcb)).expect("0xcb");
        let mut r = PacketReader::new(&cb);
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()), (1, 1, 1, 0, 2, 2));
        assert_eq!(r.read_d().unwrap(), owner_clan as i32);
        assert_eq!(r.read_s().unwrap(), "OwnerClan");
        let _ = (r.read_s().unwrap(), r.read_d().unwrap(), r.read_d().unwrap());
        assert_eq!(r.read_d().unwrap(), 1);
        let _ = (r.read_d().unwrap(), r.read_s().unwrap(), r.read_s().unwrap(), r.read_d().unwrap());
        assert_eq!(r.read_d().unwrap(), def_clan as i32);
        assert_eq!(r.read_s().unwrap(), "DefClan");
        let _ = (r.read_s().unwrap(), r.read_d().unwrap(), r.read_d().unwrap());
        assert_eq!(r.read_d().unwrap(), 2);
        assert_eq!(cb.len() % 8, 0);

        // Negative control: invalid castle id rejected with ActionFailed (0x25).
        out.clear();
        runtime.on_request_castle_siege_info(&mut state, 1, 999, &mut out);
        assert!(bodies_for(&out, 1).iter().any(|b| b.first() == Some(&0x25)));
        out.clear();
        runtime.on_request_castle_siege_attacker_list(&mut state, 1, -1, &mut out);
        assert!(bodies_for(&out, 1).iter().any(|b| b.first() == Some(&0x25)));
        out.clear();
        runtime.on_request_castle_siege_defender_list(&mut state, 1, 999, &mut out);
        assert!(bodies_for(&out, 1).iter().any(|b| b.first() == Some(&0x25)));
    }

    #[test]
    fn castle_recovery_bonuses_scale_regen_inside_owned_grounds_only() {
        struct CleanupDir(std::path::PathBuf);
        impl Drop for CleanupDir {
            fn drop(&mut self) {
                let _ = std::fs::remove_dir_all(&self.0);
            }
        }
        let (_cleanup, runtime, owner_id, owner_clan, other_id, other_clan) = {
            let tmp = std::env::temp_dir().join(format!(
                "l2_castle_regen_{}_{}",
                std::process::id(),
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .unwrap()
                    .as_nanos()
            ));
            std::fs::create_dir_all(&tmp).unwrap();
            let cleanup = CleanupDir(tmp.clone());
            let data_dir = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data");
            let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).unwrap());
            let (mut store, _) = WorldStore::open(&tmp.join("test.sqlite")).unwrap();
            store.ensure_account("headless_1", "pw").unwrap();
            store.ensure_account("headless_2", "pw").unwrap();
            let mk_spec = |user: &str, name: &str| crate::persistence::NewCharacterSpec {
                username: user.to_string(),
                name: name.to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 20,
                hp: 500.0,
                max_hp: 500.0,
                mp: 500.0,
                max_mp: 500.0,
                cp: 200.0,
                max_cp: 200.0,
                loc_x: 0,
                loc_y: 0,
                loc_z: 0,
                starter_items: vec![],
                starter_skills: vec![],
                starter_shortcuts: vec![],
            };
            let owner = store.create_character(mk_spec("headless_1", "CastleRegenA")).unwrap();
            let other = store.create_character(mk_spec("headless_2", "CastleRegenB")).unwrap();
            let c1 = store.create_clan("RegenOwner", owner.id).unwrap();
            let c2 = store.create_clan("RegenOther", other.id).unwrap();
            store.insert_adena_stack_for_test(owner.id, 100_000);
            let store = Arc::new(Mutex::new(store));
            let wall_clock = WallClock::new();
            let start_ms = wall_clock.now_ms();
            let mut state = WorldState {
                sim: WorldSim::default(),
                sessions: HashMap::new(),
                char_to_conn: HashMap::new(),
                hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
                aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
                npc_world: NpcWorld::new(start_ms),
                ground_items: GroundItemWorld::new(),
                geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
                arena_duel: None,
                clock: MultiRateClock::new(start_ms),
                wall_clock,
                tick_count: 0,
                last_committed_pos: HashMap::new(),
                last_checkpoint_ms: start_ms,
                closing: false,
                scratch_combat_conns: Vec::new(),
                aoi_online_scratch: Vec::new(),
                aoi_scratch_ids: Vec::new(),
                aoi_desired_actors: HashSet::new(),
                aoi_desired_npcs: HashSet::new(),
                aoi_desired_ground_items: HashSet::new(),
                aoi_arrived_actors: Vec::new(),
                aoi_departed_actors: Vec::new(),
                aoi_arrived_npcs: Vec::new(),
                aoi_departed_npcs: Vec::new(),
                aoi_arrived_ground_items: Vec::new(),
                aoi_departed_ground_items: Vec::new(),
            };
            let g = castle_grounds_zone(1).expect("Gludio castle grounds");
            let inside_x = (g.bounds[0] + g.bounds[3]) * 0.5;
            let inside_y = (g.bounds[1] + g.bounds[4]) * 0.5;
            let inside_z = (g.bounds[2] + g.bounds[5]) * 0.5;
            for (conn, ch_id, clan_id) in [(1u64, owner.id, c1.id), (2u64, other.id, c2.id)] {
                let ch = store.lock().unwrap().character_by_id(ch_id).unwrap();
                let (_, mut view) = build_user_info_and_view_with_stats(&ch, &world_data, 0, true);
                view.clan_id = clan_id;
                view.hp_regen_per_s = 10.0;
                view.mp_regen_per_s = 5.0;
                view.cp_regen_per_s = 2.0;
                state
                    .hot_world
                    .upsert_entity(EntitySpec {
                        entity_id: ch_id as u32,
                        flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                        hp: 100.0,
                        max_hp: 500.0,
                        mp: 100.0,
                        max_mp: 500.0,
                        cp: 50.0,
                        max_cp: 200.0,
                        hp_regen: 10.0,
                        mp_regen: 5.0,
                        cp_regen: 2.0,
                        x: inside_x as f32,
                        y: inside_y as f32,
                        z: inside_z as f32,
                        move_speed: 115.0,
                        aggro_radius: 0.0,
                        aggro_eligible_at_ms: 0,
                        lod_tier: 0,
                    })
                    .unwrap();
                let mut sess = ConnSession::new([0u8; 8]);
                sess.phase = ConnPhase::InWorld;
                sess.selected_char_id = Some(ch_id);
                sess.actor = Some(view);
                state.char_to_conn.insert(ch_id, conn);
                state.sessions.insert(conn, sess);
            }
            state.sim.sieges.push(CastleState {
                id: 1,
                name: "Gludio".to_string(),
                starts_at: start_ms as i64 + 86_400_000,
                ends_at: start_ms as i64 + 93_600_000,
                active: false,
                owner_clan_id: Some(c1.id),
                attacker_clan_id: None,
                tax_percent: 0,
                treasury: 0,
                registrations: Vec::new(),
                score: 0.0,
                herald_x: 0,
                herald_y: 0,
                herald_z: 0,
                interval_ms: 86_400_000,
                lead_ms: 3_600_000,
                duration_ms: 7_200_000,
                route: None,
                route_requested: false,
            });
            let rt = GameRuntime {
                opts: GameServerOptions::default(),
                world_data,
                store,
                admissions: SessionAdmissionBook::new(),
                state: Mutex::new(state),
                tcp: Mutex::new(None),
                tick_stop: (Mutex::new(false), Condvar::new()),
                perf: Default::default(),
            };
            (cleanup, rt, owner.id, c1.id, other.id, c2.id)
        };

        let mut state = runtime.state.lock().unwrap();
        // With the default zero epoch a 1 ms setup makes now - 1 the
        // special "never expires" value. Fix the clock for expiry checks.
        state.sim.manual_now_ms = Some(10_000);
        let now_epoch = state.epoch_now_ms();
        {
            let mut st = runtime.store.lock().unwrap();
            st.upsert_castle_function(&CastleFunctionRow {
                castle_id: 1,
                func_type: CASTLE_FUNC_HP_REGEN,
                level: 1,
                lease: 1_000,
                rate: 80,
                end_time: now_epoch + 60_000,
            })
            .unwrap();
            st.upsert_castle_function(&CastleFunctionRow {
                castle_id: 1,
                func_type: CASTLE_FUNC_MP_REGEN,
                level: 2,
                lease: 6_500,
                rate: 15,
                end_time: now_epoch + 60_000,
            })
            .unwrap();
        }

        // Uncached fallback still reads persisted castle_functions.
        let (hp_r, mp_r) = super::clan_hall::scaled_regen_with_clan_hall(
            &runtime.world_data,
            &runtime.store,
            &state,
            owner_id,
            owner_clan,
            10.0,
            5.0,
        );
        assert!((hp_r - 18.0).abs() < 1e-6, "expected HP +80% (18.0), got {hp_r}");
        assert!((mp_r - 5.75).abs() < 1e-6, "expected MP +15% (5.75), got {mp_r}");

        // Negative control: non-owner clan inside grounds gets 1.0x.
        let (other_hp, other_mp) = super::clan_hall::scaled_regen_with_clan_hall(
            &runtime.world_data,
            &runtime.store,
            &state,
            other_id,
            other_clan,
            10.0,
            5.0,
        );
        assert!((other_hp - 10.0).abs() < 1e-6 && (other_mp - 5.0).abs() < 1e-6);

        // Hydrated cache refreshes hot_world regen rates lock-free.
        let mut cache = HashMap::new();
        hydrate_castle_regen_cache(&runtime.store, &state.sim.sieges, &mut cache);
        state.sim.castle_regen_cache = cache;
        state.sim.sieges_initialized = true;
        super::clan_hall::refresh_online_clan_hall_regen_from_cache(&mut state);
        let (r_hp, r_mp, _) = state.hot_world.get_regen(owner_id as u32).unwrap();
        assert!((r_hp - 18.0).abs() < 1e-3 && (r_mp - 5.75).abs() < 1e-3);

        // Negative control: moving outside castle grounds drops bonus back to 1.0x.
        let _ = state.hot_world.set_position(owner_id as u32, 0.0, 0.0, 0.0);
        super::clan_hall::refresh_online_clan_hall_regen_from_cache(&mut state);
        let (out_hp, out_mp, _) = state.hot_world.get_regen(owner_id as u32).unwrap();
        assert!((out_hp - 10.0).abs() < 1e-3 && (out_mp - 5.0).abs() < 1e-3);

        // Negative control: expired castle function drops bonus back to 1.0x even inside grounds.
        let g = castle_grounds_zone(1).unwrap();
        let _ = state.hot_world.set_position(
            owner_id as u32,
            ((g.bounds[0] + g.bounds[3]) * 0.5) as f32,
            ((g.bounds[1] + g.bounds[4]) * 0.5) as f32,
            ((g.bounds[2] + g.bounds[5]) * 0.5) as f32,
        );
        if let Some(entry) = state.sim.castle_regen_cache.get_mut(&1) {
            entry.hp_end_ms = now_epoch - 1;
            entry.mp_end_ms = now_epoch - 1;
        }
        super::clan_hall::refresh_online_clan_hall_regen_from_cache(&mut state);
        let (exp_hp, exp_mp, _) = state.hot_world.get_regen(owner_id as u32).unwrap();
        assert!((exp_hp - 10.0).abs() < 1e-3 && (exp_mp - 5.0).abs() < 1e-3);

        // Cache-miss chamberlain func_buy must preserve the other persisted regen function.
        {
            let mut st = runtime.store.lock().unwrap();
            st.upsert_castle_function(&CastleFunctionRow {
                castle_id: 1,
                func_type: CASTLE_FUNC_HP_REGEN,
                level: 1,
                lease: 1_000,
                rate: 80,
                end_time: now_epoch + 60_000,
            })
            .unwrap();
        }
        state.sim.castle_regen_cache.clear();
        let chamberlain_oid = 1_900_123u32;
        let (px, py, pz) = (
            ((g.bounds[0] + g.bounds[3]) * 0.5),
            ((g.bounds[1] + g.bounds[4]) * 0.5),
            ((g.bounds[2] + g.bounds[5]) * 0.5),
        );
        let chamberlain_self = 12252u32;
        spawn_talk_npc_at(&runtime, &mut state, chamberlain_oid, chamberlain_self, px, py, pz);
        set_active_talk(&mut state, 1, chamberlain_oid, chamberlain_self);
        let mut out = Vec::new();
        chamberlain_bypass(
            &runtime,
            &mut state,
            1,
            &["castle-chamberlain", "func_buy", "4", "2"],
            &mut out,
        );
        let (after_buy_hp, after_buy_mp, _) = state.hot_world.get_regen(owner_id as u32).unwrap();
        assert!(
            (after_buy_hp - 18.0).abs() < 1e-3 && (after_buy_mp - 5.75).abs() < 1e-3,
            "buying MP_REGEN on cache miss must keep persisted HP_REGEN (+80%), got ({after_buy_hp}, {after_buy_mp})"
        );

        // Ownership transfer with cleared_functions=true must drop old owner regen back to 1.0x immediately.
        state.sim.sieges[0].owner_clan_id = Some(other_clan);
        on_castle_owner_changed(&runtime.store, &mut state, 1, owner_clan, other_clan, true);
        let (old_hp, old_mp, _) = state.hot_world.get_regen(owner_id as u32).unwrap();
        let (new_hp, new_mp, _) = state.hot_world.get_regen(other_id as u32).unwrap();
        assert!((old_hp - 10.0).abs() < 1e-3 && (old_mp - 5.0).abs() < 1e-3);
        assert!((new_hp - 10.0).abs() < 1e-3 && (new_mp - 5.0).abs() < 1e-3);
    }

    #[test]
    fn siege_wire_join_confirm_set_time_and_relation_push() {
        use l2_c4_protocol::PacketReader;
        let (_dir, runtime) = super::clan::tests::setup_clan_runtime("siege_wire_actions");
        let mut state = runtime.state.lock().unwrap();
        let owner_lead = super::clan::tests::spawn_clan_player(&runtime, &mut state, 1, "headless_sa1", "OwnLead", 50);
        let att_lead = super::clan::tests::spawn_clan_player(&runtime, &mut state, 2, "headless_sa2", "AttLead", 50);
        let def_lead = super::clan::tests::spawn_clan_player(&runtime, &mut state, 3, "headless_sa3", "DefLead", 50);
        let (owner_clan, att_clan, def_clan) = {
            let mut st = runtime.store.lock().unwrap();
            let c1 = st.create_clan("OwnW", owner_lead).unwrap();
            let c2 = st.create_clan("AttW", att_lead).unwrap();
            let c3 = st.create_clan("DefW", def_lead).unwrap();
            st.set_clan_level(c1.id, 5).unwrap();
            st.set_clan_level(c2.id, 4).unwrap();
            st.set_clan_level(c3.id, 4).unwrap();
            (c1.id, c2.id, c3.id)
        };
        for (conn, clan_id) in [(1_u64, owner_clan), (2, att_clan), (3, def_clan)] {
            state.sessions.get_mut(&conn).unwrap().actor.as_mut().unwrap().clan_id = clan_id;
        }
        let now_ms = state.epoch_now_ms();
        let starts_at = now_ms + 7 * 86_400 * 1_000;
        let castle_id = 1_u32;
        state.sim.config.sieges.enabled = true;
        state.sim.sieges.retain(|c| c.id != castle_id);
        state.sim.sieges.push(CastleState {
            id: castle_id,
            name: "Gludio".to_string(),
            starts_at,
            ends_at: starts_at + 7_200_000,
            active: false,
            owner_clan_id: Some(owner_clan),
            attacker_clan_id: None,
            tax_percent: 5,
            treasury: 0,
            registrations: Vec::new(),
            score: 0.0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            interval_ms: 0,
            lead_ms: 86_400 * 1_000,
            duration_ms: 7_200_000,
            route: None,
            route_requested: false,
        });
        let bodies_for = |cmds: &[OutboundCmd], cid: u64| -> Vec<Vec<u8>> {
            cmds.iter()
                .filter_map(|cmd| match cmd {
                    OutboundCmd::Send(id, f) if *id == cid => {
                        l2_c4_protocol::unframe_body(f).ok().map(|b| b.to_vec())
                    }
                    _ => None,
                })
                .collect()
        };

        // 0xa4 attacker register -> decode 0xca payload + DB row; cancel with is_attacker=0 still emits empty 0xca.
        let mut out = Vec::new();
        runtime.on_request_join_castle_siege(&mut state, 2, 1, 1, 1, &mut out);
        let ca = bodies_for(&out, 2).into_iter().find(|b| b.first() == Some(&0xca)).expect("0xca");
        let mut r = PacketReader::new(&ca);
        assert_eq!(r.read_d().unwrap(), 1);
        let _ = (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap());
        assert_eq!(r.read_d().unwrap(), 1);
        let _ = r.read_d().unwrap();
        assert_eq!(r.read_d().unwrap(), att_clan as i32);
        assert_eq!(r.read_s().unwrap(), "AttW");
        assert_eq!(r.read_s().unwrap(), "AttLead");
        assert!(
            runtime
                .store
                .lock()
                .unwrap()
                .load_castle_siege_registrations()
                .unwrap()
                .get(&castle_id)
                .is_some_and(|rows| rows.iter().any(|(id, s)| *id == att_clan && s == "attacker")),
            "0xa4 attacker registration must persist in SQLite"
        );
        out.clear();
        runtime.on_request_join_castle_siege(&mut state, 2, 1, 0, 0, &mut out);
        let ca_empty = bodies_for(&out, 2).into_iter().find(|b| b.first() == Some(&0xca)).expect("0xca cancel");
        let mut r = PacketReader::new(&ca_empty);
        assert_eq!(r.read_d().unwrap(), 1);
        let _ = (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap());
        assert_eq!(r.read_d().unwrap(), 0);
        assert!(state.sim.sieges[0].registrations.is_empty());

        // 0xa4 defender register + cancel with is_attacker=1 returns 0xcb; re-register + 0xa5 reject (ok=0); re-register + 0xa5 approve (ok=1).
        out.clear();
        runtime.on_request_join_castle_siege(&mut state, 3, 1, 0, 1, &mut out);
        assert!(state.sim.sieges[0].registrations.iter().any(|(id, s)| *id == def_clan && s == "defender_pending"));
        out.clear();
        runtime.on_request_join_castle_siege(&mut state, 3, 1, 1, 0, &mut out);
        assert!(bodies_for(&out, 3).iter().any(|b| b.first() == Some(&0xcb)));
        assert!(state.sim.sieges[0].registrations.is_empty());

        out.clear();
        runtime.on_request_join_castle_siege(&mut state, 3, 1, 0, 1, &mut out);
        out.clear();
        runtime.on_request_confirm_castle_siege_waiting_list(&mut state, 1, 1, def_clan as i32, 0, &mut out);
        assert!(bodies_for(&out, 1).iter().any(|b| b.first() == Some(&0xcb)));
        assert!(state.sim.sieges[0].registrations.is_empty());

        out.clear();
        runtime.on_request_join_castle_siege(&mut state, 2, 1, 1, 1, &mut out);
        runtime.on_request_join_castle_siege(&mut state, 3, 1, 0, 1, &mut out);
        out.clear();
        runtime.on_request_confirm_castle_siege_waiting_list(&mut state, 2, 1, def_clan as i32, 1, &mut out);
        assert!(bodies_for(&out, 2).iter().any(|b| b.first() == Some(&0x25)));
        out.clear();
        runtime.on_request_confirm_castle_siege_waiting_list(&mut state, 1, 1, def_clan as i32, 1, &mut out);
        let cb = bodies_for(&out, 1).into_iter().find(|b| b.first() == Some(&0xcb)).expect("0xcb approve");
        let mut r = PacketReader::new(&cb);
        assert_eq!(r.read_d().unwrap(), 1);
        let _ = (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap());
        assert_eq!(r.read_d().unwrap(), 2); // owner + approved defender
        let _ = r.read_d().unwrap();
        assert_eq!(r.read_d().unwrap(), owner_clan as i32);
        let _ = (r.read_s().unwrap(), r.read_s().unwrap(), r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap(), r.read_s().unwrap(), r.read_s().unwrap(), r.read_d().unwrap());
        assert_eq!(r.read_d().unwrap(), def_clan as i32);
        assert_eq!(r.read_s().unwrap(), "DefW");
        let _ = (r.read_s().unwrap(), r.read_d().unwrap(), r.read_d().unwrap());
        assert_eq!(r.read_d().unwrap(), 2);
        assert!(
            runtime
                .store
                .lock()
                .unwrap()
                .load_castle_siege_registrations()
                .unwrap()
                .get(&castle_id)
                .is_some_and(|rows| rows.iter().any(|(id, s)| *id == def_clan && s == "defender")),
            "0xa5 defender approval must persist in SQLite"
        );

        // 0xa6 set siege time: non-owner denied, past/too-soon/too-far denied, owner valid future time clears route & replies decoded 0xc9.
        let future_sec = ((now_ms + 3 * 86_400 * 1_000) / 1_000) as i32;
        let past_sec = ((now_ms - 60_000) / 1_000) as i32;
        let too_soon_sec = ((now_ms + 60_000) / 1_000) as i32;
        let too_far_sec = ((now_ms + 30 * 86_400 * 1_000) / 1_000) as i32;
        state.sim.sieges[0].route = Some(vec![(0, 0, 0)]);
        state.sim.sieges[0].route_requested = true;
        for (cid, ts, label) in [
            (2_u64, future_sec, "non-owner"),
            (1, past_sec, "past"),
            (1, too_soon_sec, "too-soon (< lead_ms)"),
            (1, too_far_sec, "too-far (> 14d)"),
        ] {
            out.clear();
            runtime.on_request_set_castle_siege_time(&mut state, cid, 1, ts, &mut out);
            assert!(bodies_for(&out, cid).iter().any(|b| b.first() == Some(&0x25)), "expected ActionFailed for {label}");
        }
        out.clear();
        runtime.on_request_set_castle_siege_time(&mut state, 1, 1, future_sec, &mut out);
        let c9 = bodies_for(&out, 1).into_iter().find(|b| b.first() == Some(&0xc9)).expect("0xc9");
        let mut r = PacketReader::new(&c9);
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()), (1, 1, owner_clan as i32));
        assert_eq!(r.read_s().unwrap(), "OwnW");
        assert_eq!(r.read_s().unwrap(), "OwnLead");
        let _ = (r.read_d().unwrap(), r.read_s().unwrap(), r.read_d().unwrap());
        assert_eq!(r.read_d().unwrap(), future_sec);
        let expected_start_ms = i64::from(future_sec) * 1_000;
        let expected_end_ms = expected_start_ms + state.sim.sieges[0].duration_ms.max(1);
        assert_eq!(state.sim.sieges[0].starts_at, expected_start_ms);
        assert_eq!(state.sim.sieges[0].ends_at, expected_end_ms);
        assert!(state.sim.sieges[0].route.is_none() && !state.sim.sieges[0].route_requested);
        assert_eq!(
            runtime.store.lock().unwrap().load_castle_siege_time(1).unwrap(),
            Some((expected_start_ms, expected_end_ms)),
            "0xa6 siege time must persist in castle_sieges.state"
        );

        // Boot hydration restores a valid persisted window (both upcoming and currently active).
        let saved_sieges = state.sim.sieges.clone();
        let saved_init = state.sim.sieges_initialized;

        state.sim.sieges_initialized = false;
        state.sim.sieges.clear();
        ensure_castles_initialized(&mut state.sim, &runtime.store, now_ms);
        assert_eq!(state.sim.sieges[0].starts_at, expected_start_ms);
        assert_eq!(state.sim.sieges[0].ends_at, expected_end_ms);

        state.sim.sieges_initialized = false;
        state.sim.sieges.clear();
        ensure_castles_initialized(&mut state.sim, &runtime.store, expected_start_ms + 1_000);
        assert_eq!(state.sim.sieges[0].starts_at, expected_start_ms);
        assert_eq!(state.sim.sieges[0].ends_at, expected_end_ms);
        assert!(!state.sim.sieges[0].active, "activation remains owned by tick_base_siege_start_and_missed");

        // Expired persisted window is ignored on boot.
        state.sim.sieges_initialized = false;
        state.sim.sieges.clear();
        ensure_castles_initialized(&mut state.sim, &runtime.store, expected_end_ms);
        assert_ne!(state.sim.sieges[0].starts_at, expected_start_ms);
        assert!(state.sim.sieges[0].ends_at > expected_end_ms);

        // Inverted persisted window (endsAt <= startsAt) is ignored on boot (preserve other JSON keys).
        runtime.store.lock().unwrap().conn_execute_for_test(&format!(
            "UPDATE castle_sieges SET state = json_set(state, '$.startsAt', {}, '$.endsAt', {}) WHERE castleId = 1",
            expected_start_ms,
            expected_start_ms - 1_000
        ));
        state.sim.sieges_initialized = false;
        state.sim.sieges.clear();
        ensure_castles_initialized(&mut state.sim, &runtime.store, now_ms);
        assert_ne!(state.sim.sieges[0].starts_at, expected_start_ms);
        assert!(state.sim.sieges[0].ends_at > state.sim.sieges[0].starts_at);
        runtime
            .store
            .lock()
            .unwrap()
            .save_castle_siege_time(1, expected_start_ms, expected_end_ms)
            .unwrap();
        state.sim.sieges = saved_sieges;
        state.sim.sieges_initialized = saved_init;

        // DB write failure leaves in-memory schedule/route untouched and emits ActionFailed (0x25).
        let alt_future_sec = ((now_ms + 4 * 86_400 * 1_000) / 1_000) as i32;
        state.sim.sieges[0].route = Some(vec![(1, 2, 3)]);
        state.sim.sieges[0].route_requested = true;
        runtime.store.lock().unwrap().conn_execute_for_test(
            "CREATE TRIGGER fail_siege_time_upd BEFORE UPDATE ON castle_sieges \
             WHEN NEW.castleId = 1 \
             BEGIN SELECT RAISE(ABORT, 'injected siege time failure'); END;",
        );
        out.clear();
        runtime.on_request_set_castle_siege_time(&mut state, 1, 1, alt_future_sec, &mut out);
        let err_bodies = bodies_for(&out, 1);
        assert!(err_bodies.iter().any(|b| b.first() == Some(&0x25)));
        assert!(!err_bodies.iter().any(|b| b.first() == Some(&0xc9)));
        assert_eq!(state.sim.sieges[0].starts_at, expected_start_ms);
        assert_eq!(state.sim.sieges[0].ends_at, expected_end_ms);
        assert_eq!(state.sim.sieges[0].route, Some(vec![(1, 2, 3)]));
        assert!(state.sim.sieges[0].route_requested);
        runtime.store.lock().unwrap().conn_execute_for_test("DROP TRIGGER fail_siege_time_upd;");
        state.sim.sieges[0].route = None;
        state.sim.sieges[0].route_requested = false;

        // Proactive RelationChanged (0xce) push on siege activation (verifies enemy bit + auto_attackable=1) and clearing on siege end.
        let bf = battlefield_for_castle(castle_id).expect("gludio battlefield");
        let (bx, by, bz) = (-14000.0_f64, 110000.0_f64, -3000.0_f64);
        assert!(zone_contains(bf, bx, by, bz), "fixture coords must lie inside Gludio battlefield");
        let _ = state.hot_world.set_position(owner_lead as u32, bx as f32, by as f32, bz as f32);
        let _ = state.hot_world.set_position(att_lead as u32, (bx + 20.0) as f32, by as f32, bz as f32);
        state.sessions.get_mut(&1).unwrap().known_actors.insert(att_lead);
        state.sessions.get_mut(&2).unwrap().known_actors.insert(owner_lead);
        state.sim.sieges[0].active = true;
        out.clear();
        broadcast_siege_relations_for_clans(&runtime.store, &mut state, &[castle_id], &[], &mut out);
        let ce1 = bodies_for(&out, 1).into_iter().find(|b| b.first() == Some(&0xce)).expect("0xce owner");
        let mut r1 = PacketReader::new(&ce1);
        assert_eq!(r1.read_d().unwrap(), att_lead as i32);
        let rel1 = r1.read_d().unwrap();
        let aa1 = r1.read_d().unwrap();
        assert_ne!(rel1 & 0x1000, 0, "active siege enemy bit 0x1000 expected, got {rel1:#x}");
        assert_eq!(aa1, 1, "active siege enemy must be auto-attackable");

        state.sim.sieges[0].active = false;
        out.clear();
        broadcast_siege_relations_for_clans(&runtime.store, &mut state, &[castle_id], &[owner_clan, att_clan], &mut out);
        let ce1_end = bodies_for(&out, 1).into_iter().find(|b| b.first() == Some(&0xce)).expect("0xce end");
        let mut r1e = PacketReader::new(&ce1_end);
        assert_eq!(r1e.read_d().unwrap(), att_lead as i32);
        assert_eq!(r1e.read_d().unwrap() & 0x1000, 0, "siege end must clear 0x1000");
        assert_eq!(r1e.read_d().unwrap(), 0, "siege end must clear auto_attackable");
    }

    #[test]
    fn castle_recovery_pcts_from_cache_gates_on_init_and_returns_zero_for_non_owners() {
        let wall_clock = WallClock::new();
        let now_ms = wall_clock.now_ms() as i64;
        let g = castle_grounds_zone(1).expect("gludio grounds zone");
        let inside_x = ((g.bounds[0] + g.bounds[3]) * 0.5) as i32;
        let inside_y = ((g.bounds[1] + g.bounds[4]) * 0.5) as i32;
        let inside_z = ((g.bounds[2] + g.bounds[5]) * 0.5) as i32;

        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions: HashMap::new(),
            char_to_conn: HashMap::new(),
            hot_world: HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world: NpcWorld::new(now_ms as u64),
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
            arena_duel: None,
            clock: MultiRateClock::new(now_ms as u64),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: now_ms as u64,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        state.sim.sieges.push(CastleState {
            id: 1,
            name: "Gludio".to_string(),
            starts_at: now_ms + 86_400_000,
            ends_at: now_ms + 93_600_000,
            active: false,
            owner_clan_id: Some(100),
            attacker_clan_id: None,
            tax_percent: 0,
            treasury: 0,
            registrations: Vec::new(),
            score: 0.0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            interval_ms: 86_400_000,
            lead_ms: 3_600_000,
            duration_ms: 7_200_000,
            route: None,
            route_requested: false,
        });

        // Clanless actors always hit the zero-lock path.
        assert!(!state.sim.sieges_initialized);
        assert_eq!(
            castle_recovery_pcts_from_cache(&state, 0, inside_x, inside_y, inside_z, now_ms),
            Some((0.0, 0.0))
        );
        // Uninitialized sieges return None so callers fall back until hydration completes.
        assert_eq!(
            castle_recovery_pcts_from_cache(&state, 200, inside_x, inside_y, inside_z, now_ms),
            None
        );
        assert_eq!(
            castle_recovery_pcts_from_cache(&state, 100, inside_x, inside_y, inside_z, now_ms),
            None
        );

        // Once initialized, non-castle (e.g. clan-hall-only) owners hit the zero-lock path.
        state.sim.sieges_initialized = true;
        assert_eq!(
            castle_recovery_pcts_from_cache(&state, 200, inside_x, inside_y, inside_z, now_ms),
            Some((0.0, 0.0))
        );
        // Castle owner inside grounds without a cache entry returns None (fallback needed).
        assert_eq!(
            castle_recovery_pcts_from_cache(&state, 100, inside_x, inside_y, inside_z, now_ms),
            None
        );
        // Castle owner outside grounds hits the zero-lock path even without a cache entry.
        assert_eq!(
            castle_recovery_pcts_from_cache(&state, 100, 0, 0, 0, now_ms),
            Some((0.0, 0.0))
        );
        // Active cached functions return their percentages; expired ones return zero.
        state.sim.castle_regen_cache.insert(
            1,
            super::simulation::CastleRegenCache {
                hp_pct: 80,
                hp_end_ms: now_ms + 60_000,
                mp_pct: 15,
                mp_end_ms: now_ms + 60_000,
            },
        );
        assert_eq!(
            castle_recovery_pcts_from_cache(&state, 100, inside_x, inside_y, inside_z, now_ms),
            Some((80.0, 15.0))
        );
        assert_eq!(
            castle_recovery_pcts_from_cache(
                &state,
                100,
                inside_x,
                inside_y,
                inside_z,
                now_ms + 60_001
            ),
            Some((0.0, 0.0))
        );
    }

    #[test]
    fn castle_function_auto_renew_cwh_disable_and_no_double_bill() {
        let (temp, runtime) = setup_clan_runtime("castle_func_auto_renew");
        let db_path = temp.0.join("world.sqlite");
        let mut state = runtime.state.lock().unwrap();
        let owner_id = spawn_clan_player(
            &runtime,
            &mut state,
            1,
            "headless-account-renew-owner",
            "RenewOwner",
            60,
        );
        let owner_clan = {
            let mut st = runtime.store.lock().unwrap();
            let c = st.create_clan("RenewClan", owner_id).unwrap();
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
            c.id
        };
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().clan_id = owner_clan;
        state.sim.sieges.push(CastleState {
            id: 1,
            name: "Gludio".to_string(),
            owner_clan_id: Some(owner_clan),
            attacker_clan_id: None,
            registrations: Vec::new(),
            active: false,
            starts_at: 0,
            ends_at: 0,
            lead_ms: 0,
            interval_ms: 1,
            duration_ms: 7_200_000,
            score: 0.0,
            tax_percent: 15,
            treasury: 0,
            herald_x: 0,
            herald_y: 0,
            herald_z: 0,
            route: None,
            route_requested: false,
        });
        state.sim.sieges_initialized = true;

        let cwh_rows = |path: &std::path::Path, cid: i64| -> Vec<(i64, i64)> {
            let conn = rusqlite::Connection::open(path).unwrap();
            let mut stmt = conn
                .prepare(
                    "SELECT amount, reservedAmount FROM clan_warehouse_items \
                     WHERE clanId = ?1 AND selfId = 57 ORDER BY id ASC",
                )
                .unwrap();
            stmt.query_map(rusqlite::params![cid], |r| Ok((r.get(0)?, r.get(1)?)))
                .unwrap()
                .map(|r| r.unwrap())
                .collect()
        };
        let seed_cwh = |path: &std::path::Path, cid: i64, stacks: &[(i64, i64)]| {
            let conn = rusqlite::Connection::open(path).unwrap();
            conn.execute(
                "DELETE FROM clan_warehouse_items WHERE clanId = ?1 AND selfId = 57",
                rusqlite::params![cid],
            )
            .unwrap();
            for &(amount, reserved) in stacks {
                conn.execute(
                    "INSERT INTO clan_warehouse_items \
                     (clanId, selfId, name, kind, amount, enchant, petData, reservedAmount, createdAt, updatedAt) \
                     VALUES (?1, 57, 'Adena', 'etcitem', ?2, 0, NULL, ?3, 0, 0)",
                    rusqlite::params![cid, amount, reserved],
                )
                .unwrap();
            }
        };

        let now_epoch = {
            state.sim.epoch_origin_ms = 1_700_000_000_000;
            state.epoch_now_ms()
        };
        let daily_ms = l2_siege_core::rules::CASTLE_FUNC_DAILY_LEASE_MS;
        let weekly_ms = l2_siege_core::rules::CASTLE_FUNC_WEEKLY_LEASE_MS;

        // 1. Exact CWH cover (auto-renew-exact): 1 expired period debits 50,000 once and advances end_time.
        let expired_one = now_epoch;
        seed_cwh(&db_path, owner_clan, &[(50_000, 0)]);
        runtime
            .store
            .lock()
            .unwrap()
            .upsert_castle_function(&CastleFunctionRow {
                castle_id: 1,
                func_type: CASTLE_FUNC_HP_REGEN,
                level: 1,
                lease: 50_000,
                rate: 80,
                end_time: expired_one,
            })
            .unwrap();
        let mut out = Vec::new();
        state.npc_world.siege_runtime.next_tick_ms = 0;
        tick_siege_structures(&runtime.world_data, &runtime.store, &mut state, 1_000, &mut out);
        {
            let st = runtime.store.lock().unwrap();
            let row = st
                .castle_function(1, CASTLE_FUNC_HP_REGEN)
                .unwrap()
                .expect("HP row renewed");
            assert_eq!(row.end_time, expired_one + daily_ms);
        }
        assert!(cwh_rows(&db_path, owner_clan).is_empty());
        assert_eq!(
            state.sim.castle_regen_cache.get(&1).map(|c| c.hp_end_ms),
            Some(expired_one + daily_ms)
        );

        // 2. Repeated tick + simulated restart (fresh WorldStore::open) must NOT double-bill.
        seed_cwh(&db_path, owner_clan, &[(500_000, 0)]);
        state.npc_world.siege_runtime.next_tick_ms = 0;
        tick_siege_structures(&runtime.world_data, &runtime.store, &mut state, 2_000, &mut out);
        assert_eq!(cwh_rows(&db_path, owner_clan), vec![(500_000, 0)]);
        {
            let (mut reopened, _) = WorldStore::open(&db_path).unwrap();
            let outcome = reopened
                .renew_castle_function_from_cwh_atomic(
                    1,
                    owner_clan,
                    CASTLE_FUNC_HP_REGEN,
                    daily_ms,
                    now_epoch,
                )
                .unwrap();
            assert_eq!(outcome, CastleFunctionRenewalOutcome::Skipped);
            let mut restarted_cache = HashMap::new();
            hydrate_castle_regen_cache(
                &Arc::new(Mutex::new(reopened)),
                &state.sim.sieges,
                &mut restarted_cache,
            );
            assert_eq!(
                restarted_cache.get(&1).map(|c| c.hp_end_ms),
                Some(expired_one + daily_ms)
            );
        }
        assert_eq!(cwh_rows(&db_path, owner_clan), vec![(500_000, 0)]);

        // 3. Multi-period covered across multiple stacks respecting reservedAmount (auto-renew-covered).
        let expired_three = now_epoch - (2 * daily_ms + 500);
        seed_cwh(&db_path, owner_clan, &[(100_000, 20_000), (70_000, 0)]);
        runtime
            .store
            .lock()
            .unwrap()
            .upsert_castle_function(&CastleFunctionRow {
                castle_id: 1,
                func_type: CASTLE_FUNC_HP_REGEN,
                level: 1,
                lease: 50_000,
                rate: 80,
                end_time: expired_three,
            })
            .unwrap();
        // A busy writer defers the charge without changing the expiry.
        {
            let busy = runtime.store.lock().expect("hold checkpoint store");
            tick_castle_function_renewals(&runtime.store, &mut state, now_epoch);
            let pending = busy.castle_function(1, CASTLE_FUNC_HP_REGEN)
                .expect("read lease").expect("lease remains due");
            assert_eq!(pending.end_time, expired_three);
        }
        assert_eq!(cwh_rows(&db_path, owner_clan), vec![(100_000, 20_000), (70_000, 0)]);
        tick_castle_function_renewals(&runtime.store, &mut state, now_epoch);
        tick_castle_function_renewals(&runtime.store, &mut state, now_epoch);
        {
            let st = runtime.store.lock().unwrap();
            let row = st
                .castle_function(1, CASTLE_FUNC_HP_REGEN)
                .unwrap()
                .expect("HP row renewed for 3 periods");
            assert_eq!(row.end_time, expired_three + 3 * daily_ms);
        }
        // Reserved 20,000 remains intact; second stack drained and deleted.
        assert_eq!(cwh_rows(&db_path, owner_clan), vec![(20_000, 20_000)]);

        // 4. Shortfall by 1 Adena with reserved funds (auto-renew-short): deletes row, 0 debited.
        seed_cwh(&db_path, owner_clan, &[(49_999, 0), (1_000, 1_000)]);
        runtime
            .store
            .lock()
            .unwrap()
            .upsert_castle_function(&CastleFunctionRow {
                castle_id: 1,
                func_type: CASTLE_FUNC_HP_REGEN,
                level: 1,
                lease: 50_000,
                rate: 80,
                end_time: now_epoch - 1,
            })
            .unwrap();
        tick_castle_function_renewals(&runtime.store, &mut state, now_epoch);
        assert!(runtime
            .store
            .lock()
            .unwrap()
            .castle_function(1, CASTLE_FUNC_HP_REGEN)
            .unwrap()
            .is_none());
        assert_eq!(
            cwh_rows(&db_path, owner_clan),
            vec![(49_999, 0), (1_000, 1_000)]
        );
        assert_eq!(state.sim.castle_regen_cache.get(&1).map(|c| c.hp_pct), Some(0));

        // 5. Shortfall across many missed periods (auto-renew-shortfall-many-periods): 0 debited.
        seed_cwh(&db_path, owner_clan, &[(149_999, 0)]);
        runtime
            .store
            .lock()
            .unwrap()
            .upsert_castle_function(&CastleFunctionRow {
                castle_id: 1,
                func_type: CASTLE_FUNC_MP_REGEN,
                level: 2,
                lease: 50_000,
                rate: 15,
                end_time: expired_three,
            })
            .unwrap();
        tick_castle_function_renewals(&runtime.store, &mut state, now_epoch);
        assert!(runtime
            .store
            .lock()
            .unwrap()
            .castle_function(1, CASTLE_FUNC_MP_REGEN)
            .unwrap()
            .is_none());
        assert_eq!(cwh_rows(&db_path, owner_clan), vec![(149_999, 0)]);

        // 6. Ascending type order (type 1 renewed, type 3 deleted with no partial debit) + end_time == 0 untouched.
        seed_cwh(&db_path, owner_clan, &[(10_000, 0)]);
        {
            let mut st = runtime.store.lock().unwrap();
            st.upsert_castle_function(&CastleFunctionRow {
                castle_id: 1,
                func_type: CASTLE_FUNC_TELEPORT,
                level: 1,
                lease: 7_000,
                rate: 1,
                end_time: now_epoch - 10,
            })
            .unwrap();
            st.upsert_castle_function(&CastleFunctionRow {
                castle_id: 1,
                func_type: CASTLE_FUNC_HP_REGEN,
                level: 2,
                lease: 5_000,
                rate: 120,
                end_time: now_epoch - 10,
            })
            .unwrap();
            st.upsert_castle_function(&CastleFunctionRow {
                castle_id: 1,
                func_type: CASTLE_FUNC_EXP_RESTORE,
                level: 1,
                lease: 9_000,
                rate: 15,
                end_time: 0,
            })
            .unwrap();
        }
        tick_castle_function_renewals(&runtime.store, &mut state, now_epoch);
        {
            let st = runtime.store.lock().unwrap();
            let tp = st
                .castle_function(1, CASTLE_FUNC_TELEPORT)
                .unwrap()
                .expect("teleport renewed first");
            assert_eq!(tp.end_time, now_epoch - 10 + weekly_ms);
            assert!(st.castle_function(1, CASTLE_FUNC_HP_REGEN).unwrap().is_none());
            assert!(st.castle_function(1, CASTLE_FUNC_EXP_RESTORE).unwrap().is_some());
        }
        assert_eq!(cwh_rows(&db_path, owner_clan), vec![(3_000, 0)]);

        // 7. Explicit level=0 disables without charging; malformed args / invalid level 5 do not delete.
        let _ = state.hot_world.set_position(owner_id as u32, 0.0, 0.0, 0.0);
        spawn_talk_npc_at(&runtime, &mut state, 1_900_901, 12252, 5.0, 5.0, 0.0);
        set_active_talk(&mut state, 1, 1_900_901, 12252);
        out.clear();
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "func_buy", "3", "1"], &mut out);
        let adena_after_buy: i64 = runtime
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
        assert_eq!(adena_after_buy, 9_000);

        for bad in [
            &["castle-chamberlain", "func_buy", "3"][..],
            &["castle-chamberlain", "func_buy", "3", "abc"][..],
            &["castle-chamberlain", "func_buy", "99", "0"][..],
            &["castle-chamberlain", "func_buy", "4", "5"][..],
            &["castle-chamberlain", "func_buy", "5", "5"][..],
        ] {
            out.clear();
            chamberlain_bypass(&runtime, &mut state, 1, bad, &mut out);
            assert!(
                runtime.store.lock().unwrap().castle_function(1, CASTLE_FUNC_HP_REGEN).unwrap().is_some(),
                "bad bypass {bad:?} must not delete active HP function"
            );
        }

        out.clear();
        chamberlain_bypass(&runtime, &mut state, 1, &["castle-chamberlain", "func_buy", "3", "0"], &mut out);
        assert!(runtime
            .store
            .lock()
            .unwrap()
            .castle_function(1, CASTLE_FUNC_HP_REGEN)
            .unwrap()
            .is_none());
        let adena_after_disable: i64 = runtime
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
        assert_eq!(adena_after_disable, 9_000);
        assert_eq!(state.sim.castle_regen_cache.get(&1).map(|c| c.hp_pct), Some(0));
    }
}
