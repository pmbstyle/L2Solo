//! NPC Dialog & Bypass Routing Framework (`NpcTalk`, `NpcTalkResponse` / `HtmlLink`).
//!
//! # Bypass Registry for Future Authors
//!
//! Inbound `RequestBypassToServer` (`HtmlLink`, opcode `0x21`) links are split on ASCII
//! space (`' '`) into `parts`. After validating `parts[0]` against `[A-Za-z0-9_-]+`,
//! [`on_html_link`] looks up `parts[0]` in [`BYPASS_HANDLERS`]:
//!
//! ```rust,ignore
//! pub(super) type BypassHandler = fn(
//!     runtime: &GameRuntime,
//!     state: &mut WorldState,
//!     conn_id: u64,
//!     parts: &[&str],
//!     outbound: &mut Vec<OutboundCmd>,
//! );
//! ```
//!
//! To plug a new NPC service (e.g. `warehouse`, `teleporter`, `multisell`, `admin`,
//! `castle-siege`, `seven-signs`) into this framework:
//! 1. Implement `pub(super) fn handle_bypass_<name>(runtime, state, conn_id, parts, outbound)`
//!    in your module (`warehouse.rs`, `teleport.rs`, etc.).
//! 2. Add `("<command-prefix>", super::<mod>::handle_bypass_<name>)` to [`BYPASS_HANDLERS`].
//! 3. If your NPCs lead with a custom greeting instead of `data/Html/<selfId>.html`
//!    (e.g. warehouse keepers, gatekeepers, siege heralds, Seven Signs priests),
//!    add a branch in [`on_npc_talk`] before [`show_default_talk`].
//! 4. Clear any per-window session state you add to `ConnSession` at the top of
//!    [`on_npc_talk`] and in `session.rs::despawn_session_actor`.

use std::sync::{Arc, Mutex};

use l2_c4_protocol::game_responses::encode_action_failed;
use l2_c4_protocol::social_responses::encode_npc_html;
use l2_items_core::npc_shop_buy_lists;

use crate::data_loader::LoadedWorldData;
use crate::persistence::WorldStore;

use super::*;

/// Mobius/JS C4 interaction distance for talking to non-attackable NPCs (`AttackRange.TALK_RANGE`).
pub(super) const TALK_RANGE: f64 = 36.0;

/// Maximum UTF-16 character length accepted for an `NpcHtml` packet (`Response/index.js`).
pub(super) const MAX_NPC_HTML_CHARS: usize = 8192;

const OVERSIZED_HTML_FALLBACK: &str =
    "<html><body>Page is too large. Please reopen this window.</body></html>";

const NOQUEST_FALLBACK_HTML: &str =
    "<html><body>You are either not on a quest that involves this NPC, or you don't meet this NPC's minimum quest requirements.<br></body></html>";

/// Currently open NPC dialog context stored on `ConnSession` (`session.activeNpcTalk`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct ActiveNpcTalk {
    pub self_id: u32,
    pub object_id: u32,
    pub name: String,
    pub title: String,
}

/// Signature for all bypass command handlers registered in [`BYPASS_HANDLERS`].
pub(super) type BypassHandler = fn(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
);

/// Static command-prefix -> handler registry mirroring `World/Generics/NpcBypasses/*`.
///
/// Built-in routes:
/// - `"html"` -> safe `data/Html/<target>.html` lookup and `<npcId>-quest` routing
/// - (subsequent commits plug `"buy-shop"`, `"sell-shop"`, `"quest"`, etc. here)
const BYPASS_HANDLERS: &[(&str, BypassHandler)] = &[
    ("html", handle_bypass_html),
    ("quest", super::quests::handle_bypass_quest),
    ("buy-shop", super::shop::handle_bypass_buy_shop),
    ("sell-shop", super::shop::handle_bypass_sell_shop),
    ("warehouse", super::warehouse::handle_bypass_warehouse),
    ("multisell", super::multisell::handle_bypass_multisell),
    (
        "gatekeeper-teleport",
        super::teleport::handle_bypass_gatekeeper_teleport,
    ),
    (
        "gatekeeper-quest",
        super::teleport::handle_bypass_gatekeeper_quest,
    ),
    (
        "diamond-exchange",
        super::teleport::handle_bypass_diamond_exchange,
    ),
    (
        "cruma-tower-teleport",
        super::teleport::handle_bypass_cruma_tower_teleport,
    ),
    (
        "seven-signs-dungeon-teleport",
        super::teleport::handle_bypass_seven_signs_dungeon_teleport,
    ),
    (
        "admin-set-level",
        super::admin::handle_bypass_admin_set_level,
    ),
    (
        "admin-give-adena",
        super::admin::handle_bypass_admin_give_adena,
    ),
    (
        "admin-teleport",
        super::admin::handle_bypass_admin_teleport,
    ),
    (
        "admin-teleport-random",
        super::admin::handle_bypass_admin_teleport_random,
    ),
    (
        "admin-saved-locations",
        super::admin::handle_bypass_admin_saved_locations,
    ),
    ("admin-shop", super::admin::handle_bypass_admin_shop),
    (
        "admin-full-buff",
        super::admin::handle_bypass_admin_full_buff,
    ),
    ("change-class", super::admin::handle_bypass_change_class),
    ("clan", super::clan::handle_bypass_clan),
    ("clan-hall", super::clan_hall::handle_bypass_clan_hall),
    ("castle-siege", super::siege::siege_bypass),
    ("castle-chamberlain", super::siege::chamberlain_bypass),
    ("castle-mass-tp", super::siege::mass_teleporter_bypass),
    ("manor", super::manor::handle_bypass_manor),
    ("seven-signs", super::seven_signs::seven_signs_bypass),
    ("arena", super::arena::handle_bypass_arena),
    ("fisherman", super::fishing::handle_bypass_fisherman),
    ("rift", super::rift::handle_bypass_rift),
    ("olympiad", super::olympiad::handle_bypass_olympiad),
];

#[inline]
pub(super) fn lookup_bypass(command: &str) -> Option<BypassHandler> {
    BYPASS_HANDLERS
        .iter()
        .find(|&&(prefix, _)| prefix == command)
        .map(|&(_, handler)| handler)
}

/// Validates a bypass command prefix (`SAFE_BYPASS_COMMAND = /^[A-Za-z0-9_-]+$/`).
#[inline]
pub(super) fn is_safe_bypass_command(command: &str) -> bool {
    !command.is_empty()
        && command
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
}

/// Validates an HTML target relative path (`SAFE_HTML_TARGET = /^[A-Za-z0-9_-]+(?:\/[A-Za-z0-9_-]+)*$/`).
#[inline]
pub(super) fn is_safe_html_target(target: &str) -> bool {
    !target.is_empty()
        && target.split('/').all(|seg| {
            !seg.is_empty()
                && seg
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b == b'_' || b == b'-')
        })
}

/// Escapes HTML special characters mirroring `HtmlKit.esc`.
pub(super) fn html_esc(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

/// Formats `<a action="bypass [-h] ..."><font color="...">label</font></a>` (`HtmlKit.link`).
#[allow(dead_code)]
pub(super) fn html_link(label: &str, command: &str, color: &str, hide: bool) -> String {
    let prefix = if hide { "bypass -h" } else { "bypass" };
    format!(
        r#"<a action="{prefix} {}"><font color="{color}">{}</font></a>"#,
        html_esc(command),
        html_esc(label),
    )
}

/// Replaces `%key%` placeholders in an HTML template from `(key, value)` pairs.
#[allow(dead_code)]
pub(super) fn substitute_placeholders(template: &str, vars: &[(&str, &str)]) -> String {
    let mut out = template.to_string();
    for &(key, val) in vars {
        let token = format!("%{key}%");
        if out.contains(&token) {
            out = out.replace(&token, val);
        }
    }
    out
}

/// Case-insensitive `</body>` replacement helper mirroring `html.replace(/<\/body>/i, ...)`.
pub(super) fn inject_before_body_end(html: &str, fragment_with_closing_body: &str) -> String {
    if let Some(idx) = find_ascii_case_insensitive(html, "</body>") {
        let mut out = String::with_capacity(html.len() + fragment_with_closing_body.len());
        out.push_str(&html[..idx]);
        out.push_str(fragment_with_closing_body);
        out.push_str(&html[idx + "</body>".len()..]);
        out
    } else {
        html.to_string()
    }
}

fn find_ascii_case_insensitive(haystack: &str, needle: &str) -> Option<usize> {
    let h = haystack.as_bytes();
    let n = needle.as_bytes();
    if n.is_empty() || n.len() > h.len() {
        return None;
    }
    for i in 0..=h.len() - n.len() {
        if h[i..i + n.len()].eq_ignore_ascii_case(n) {
            return Some(i);
        }
    }
    None
}

/// Preserves or injects the NPC's `<a action="bypass -h html <npcId>-quest">Quest</a>` link (`NpcTalk.withQuestLink`).
pub(super) fn with_quest_link(html: &str, npc_self_id: u32) -> String {
    let exact = format!(r#"action="bypass -h html {npc_self_id}-quest""#);
    if html.contains(&exact) {
        return html.to_string();
    }
    let replacement = format!(r#"<a action="bypass -h html {npc_self_id}-quest">Quest</a>"#);
    if let Some((start, end)) = find_authored_quest_link(html) {
        let mut out = String::with_capacity(html.len() + replacement.len());
        out.push_str(&html[..start]);
        out.push_str(&replacement);
        out.push_str(&html[end..]);
        return out;
    }
    inject_before_body_end(html, &format!("{replacement}<br>\n</body>"))
}

fn find_authored_quest_link(html: &str) -> Option<(usize, usize)> {
    const PREFIX: &str = r#"<a action="bypass -h html "#;
    const SUFFIX: &str = r#"">Quest</a>"#;
    let lower = html.to_ascii_lowercase();
    let mut search_from = 0;
    while let Some(rel) = lower[search_from..].find(PREFIX) {
        let start = search_from + rel;
        let target_start = start + PREFIX.len();
        if let Some(end_rel) = lower[target_start..].find(SUFFIX) {
            let target = &lower[target_start..target_start + end_rel];
            let is_quest_target = target == "noquest"
                || target
                    .strip_suffix("-quest")
                    .is_some_and(|digits| !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()));
            if is_quest_target {
                return Some((start, target_start + end_rel + SUFFIX.len()));
            }
        }
        search_from = target_start;
    }
    None
}

/// Sends `NpcHtml` (0x0f) followed by `ActionFailed` (0x25) to terminate the C4 client interaction.
pub(super) fn send_npc_html(
    sessions: &mut HashMap<u64, ConnSession>,
    conn_id: u64,
    npc_object_id: u32,
    html: &str,
    outbound: &mut Vec<OutboundCmd>,
) {
    let char_count = html.encode_utf16().count();
    let safe_html = if char_count > MAX_NPC_HTML_CHARS {
        OVERSIZED_HTML_FALLBACK
    } else {
        html
    };
    let html_pkt = encode_npc_html(npc_object_id as i32, safe_html);
    let fail_pkt = encode_action_failed();
    queue_send(sessions, conn_id, &html_pkt, outbound);
    queue_send(sessions, conn_id, &fail_pkt, outbound);
}

fn clear_active_windows(session: &mut ConnSession) {
    session.active_admin_panel = false;
    session.active_npc_shop = None;
    session.active_npc_sell_shop = None;
    session.active_warehouse = None;
    session.active_multisell = None;
    session.viewed_manufacture_crafter = None;
}

/// Opens the greeting / service dialog for a non-attackable NPC (`NpcTalk.js`).
pub(super) fn on_npc_talk(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    npc_object_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((npc_self_id, npc_name, npc_title, npc_dead)) = state
        .npc_world
        .npcs
        .get(&npc_object_id)
        .map(|npc| {
            (
                npc.template.self_id,
                npc.template.name.clone(),
                npc.template.title.clone(),
                npc.dead,
            )
        })
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };

    if npc_dead {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    let is_warehouse = super::warehouse::is_warehouse_npc_talk(npc_self_id, &npc_title);

    if let Some(session) = state.sessions.get_mut(&conn_id) {
        if session.phase != ConnPhase::InWorld || session.actor.is_none() {
            return;
        }
        clear_active_windows(session);
        session.active_npc_talk = Some(ActiveNpcTalk {
            self_id: npc_self_id,
            object_id: npc_object_id,
            name: npc_name.clone(),
            title: npc_title,
        });
    } else {
        return;
    }

    if super::seven_signs::seven_signs_npc_talk(
        world_data,
        store,
        state,
        conn_id,
        npc_object_id,
        npc_self_id,
        &npc_name,
        outbound,
    ) {
        return;
    }

    if super::arena::on_npc_talk_arena(state, conn_id, npc_object_id, npc_self_id, outbound) {
        return;
    }

    if super::fishing::on_npc_talk_fisherman(state, conn_id, npc_object_id, npc_self_id, outbound) {
        return;
    }

    if super::rift::on_npc_talk_rift(state, conn_id, npc_object_id, npc_self_id, outbound) {
        return;
    }

    if super::olympiad::on_npc_talk_olympiad(
        store,
        state,
        conn_id,
        npc_object_id,
        npc_self_id,
        outbound,
    ) {
        return;
    }

    if super::siege::siege_npc_talk(store, state, conn_id, npc_object_id, npc_self_id, outbound) {
        return;
    }

    if super::siege::castle_service_npc_talk(
        world_data,
        store,
        state,
        conn_id,
        npc_object_id,
        npc_self_id,
        outbound,
    ) {
        return;
    }

    if super::clan_hall::on_npc_talk_clan_hall(
        world_data,
        store,
        state,
        conn_id,
        npc_object_id,
        npc_self_id,
        outbound,
    ) {
        return;
    }

    if super::manor::on_npc_talk_manor(
        world_data,
        store,
        state,
        conn_id,
        npc_object_id,
        npc_self_id,
        outbound,
    ) {
        return;
    }

    if super::teleport::on_npc_talk_teleport(
        store,
        state,
        conn_id,
        npc_object_id,
        npc_self_id,
        outbound,
    ) {
        return;
    }

    let has_npc_shop = !npc_shop_buy_lists::fetch_for_npc(npc_self_id as i32).is_empty();
    let has_quest = super::quests::handles_npc(npc_self_id);
    let has_primary_service = has_npc_shop || is_warehouse;

    if is_warehouse {
        let has_clan = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref())
            .is_some_and(|a| a.clan_id > 0);
        super::warehouse::show_warehouse_talk(
            &mut state.sessions,
            conn_id,
            npc_object_id,
            npc_self_id,
            has_quest,
            has_clan,
            outbound,
        );
        return;
    }

    if has_quest && !has_primary_service
        && super::quests::on_talk(
            world_data,
            store,
            state,
            conn_id,
            npc_self_id,
            npc_object_id,
            outbound,
        )
    {
        return;
    }

    show_default_talk(
        world_data,
        &mut state.sessions,
        conn_id,
        npc_object_id,
        npc_self_id,
        has_primary_service && has_quest,
        outbound,
    );
}

fn show_default_talk(
    world_data: &LoadedWorldData,
    sessions: &mut HashMap<u64, ConnSession>,
    conn_id: u64,
    npc_object_id: u32,
    npc_self_id: u32,
    quest_link: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let key = npc_self_id.to_string();
    let raw_html = world_data
        .html_pages
        .get(&key)
        .or_else(|| world_data.html_pages.get("noquest"))
        .map(String::as_str)
        .unwrap_or(NOQUEST_FALLBACK_HTML);

    let html = if quest_link {
        with_quest_link(raw_html, npc_self_id)
    } else {
        raw_html.to_string()
    };

    send_npc_html(sessions, conn_id, npc_object_id, &html, outbound);
}

fn handle_bypass_html(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(target) = parts.get(1).copied() else {
        return;
    };
    let Some((active_talk, fallback_actor_id)) = state.sessions.get(&conn_id).and_then(|s| {
        let actor = s.actor.as_ref()?;
        Some((s.active_npc_talk.clone(), actor.char_id as u32))
    }) else {
        return;
    };

    if let Some(digits) = target.strip_suffix("-quest") {
        if !digits.is_empty() && digits.bytes().all(|b| b.is_ascii_digit()) {
            if let Some(talk) = active_talk.as_ref() {
                if digits.parse::<u32>().ok() == Some(talk.self_id) {
                    if super::quests::on_talk(
                        &runtime.world_data,
                        &runtime.store,
                        state,
                        conn_id,
                        talk.self_id,
                        talk.object_id,
                        outbound,
                    ) {
                        return;
                    }
                    send_npc_html(
                        &mut state.sessions,
                        conn_id,
                        talk.object_id,
                        NOQUEST_FALLBACK_HTML,
                        outbound,
                    );
                    return;
                }
            }
        }
    }

    if !is_safe_html_target(target) {
        return;
    }

    let Some(html) = runtime.world_data.html_pages.get(target) else {
        return;
    };
    let dialog_id = active_talk
        .as_ref()
        .map(|t| t.object_id)
        .unwrap_or(fallback_actor_id);
    send_npc_html(&mut state.sessions, conn_id, dialog_id, html, outbound);
}

impl GameRuntime {
    /// Routes `RequestBypassToServer` (`HtmlLink`, opcode `0x21`) through [`BYPASS_HANDLERS`].
    pub(super) fn on_html_link(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        link: &str,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let is_in_world = state
            .sessions
            .get(&conn_id)
            .is_some_and(|s| s.phase == ConnPhase::InWorld && s.actor.is_some());
        if !is_in_world {
            return;
        }

        let parts: Vec<&str> = link.split(' ').collect();
        let Some(&cmd) = parts.first() else {
            return;
        };
        if cmd.is_empty() || !is_safe_bypass_command(cmd) {
            return;
        }

        let Some(handler) = lookup_bypass(cmd) else {
            return;
        };
        handler(self, state, conn_id, &parts, outbound);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use l2_c4_protocol::PacketReader;

    static TEST_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    struct LocalTempDir {
        path: PathBuf,
    }

    impl LocalTempDir {
        fn new(tag: &str) -> Self {
            let seq = TEST_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "l2_npc_dialog_test_{tag}_{}_{}",
                std::process::id(),
                seq
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }
    }

    impl Drop for LocalTempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn test_runtime_with_real_data() -> (LocalTempDir, GameRuntime, u64, u32) {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let temp = LocalTempDir::new("npc_dialog");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store
            .ensure_account("headless_1", "test")
            .expect("create account");
        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let initial_world = WorldState {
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
        let runtime = GameRuntime {
            opts: GameServerOptions::default(),
            world_data,
            store,
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(initial_world),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
        };

        let mut state = runtime.state.lock().unwrap();
        let conn_id = 1u64;
        state
            .sessions
            .insert(conn_id, ConnSession::new([0u8; 8]));

        // Spawn Trader Lector (7001) and place Human Fighter near him.
        let lector_tmpl = Arc::clone(runtime.world_data.npc_templates.get(&7001).expect("Lector"));
        let lector_id = state.npc_world.allocate_id();
        let lector_x = -86385;
        let lector_y = 243267;
        let lector_z = -3717;
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: lector_id,
            flags: l2_hot_world_core::FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: lector_tmpl.max_hp as f32,
            max_hp: lector_tmpl.max_hp as f32,
            mp: lector_tmpl.max_mp as f32,
            max_mp: lector_tmpl.max_mp as f32,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: lector_x as f32,
            y: lector_y as f32,
            z: lector_z as f32,
            move_speed: 80.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state
            .aoi_grid
            .upsert(lector_id, f64::from(lector_x), f64::from(lector_y));
        state.npc_world.npcs.insert(
            lector_id,
            NpcInstance {
                id: lector_id,
                template: lector_tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
            show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );

        let char_id = {
            let mut st = runtime.store.lock().unwrap();
            let ch = st
                .create_character(NewCharacterSpec {
                    username: "headless_1".to_string(),
                    name: "WireHuman1".to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 5,
                    hp: 80.0,
                    max_hp: 80.0,
                    mp: 30.0,
                    max_mp: 30.0,
                    cp: 32.0,
                    max_cp: 32.0,
                    loc_x: lector_x + 25,
                    loc_y: lector_y,
                    loc_z: lector_z,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap();
            ch.id
        };
        let (_, view) = {
            let st = runtime.store.lock().unwrap();
            let ch = st.character_by_id(char_id).unwrap();
            build_user_info_and_view(&ch, &runtime.world_data, 0)
        };
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: char_id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 80.0,
            max_hp: 80.0,
            mp: 30.0,
            max_mp: 30.0,
            cp: 32.0,
            max_cp: 32.0,
            hp_regen: 2.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: (lector_x + 25) as f32,
            y: lector_y as f32,
            z: lector_z as f32,
            move_speed: 115.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.char_to_conn.insert(char_id, conn_id);
        let sess = state.sessions.get_mut(&conn_id).unwrap();
        sess.phase = ConnPhase::InWorld;
        sess.username = Some("headless_1".to_string());
        sess.selected_char_id = Some(char_id);
        sess.known_npcs.insert(lector_id);
        sess.actor = Some(view);
        drop(state);
        (temp, runtime, conn_id, lector_id)
    }

    fn extract_packets(outbound: &[OutboundCmd]) -> Vec<Vec<u8>> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => unframe_body(frame).ok().map(|b| b.to_vec()),
                _ => None,
            })
            .collect()
    }

    fn decode_npc_html(body: &[u8]) -> (i32, String) {
        assert_eq!(body[0], 0x0f);
        let mut r = PacketReader::new(body);
        let npc_id = r.read_d().unwrap();
        let html = r.read_s().unwrap();
        (npc_id, html)
    }

    #[test]
    fn first_click_selects_and_second_click_opens_npc_html_with_action_failed() {
        let (_temp, runtime, conn_id, lector_id) = test_runtime_with_real_data();
        let mut state = runtime.state.lock().unwrap();

        // First click: DestSelected (0xa6) + StatusUpdate (0x0e), no NpcHtml.
        let mut out1 = Vec::new();
        runtime.on_action(&mut state, conn_id, lector_id as i32, &mut out1);
        let pkts1 = extract_packets(&out1);
        assert_eq!(
            pkts1.iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0xa6, 0x0e]
        );
        assert!(state.sessions.get(&conn_id).unwrap().active_npc_talk.is_none());

        // Second click: NpcHtml (0x0f) + ActionFailed (0x25).
        let mut out2 = Vec::new();
        runtime.on_action(&mut state, conn_id, lector_id as i32, &mut out2);
        let pkts2 = extract_packets(&out2);
        assert_eq!(
            pkts2.iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x0f, 0x25]
        );
        let (npc_id, html) = decode_npc_html(&pkts2[0]);
        assert_eq!(npc_id, lector_id as i32);
        assert!(html.contains("Trader Lector:"));
        assert!(html.contains(r#"bypass -h buy-shop npc"#));
        assert_eq!(
            state
                .sessions
                .get(&conn_id)
                .unwrap()
                .active_npc_talk
                .as_ref()
                .unwrap()
                .self_id,
            7001
        );
    }

    #[test]
    fn talk_approach_triggers_npc_html_when_out_of_range() {
        let (_temp, runtime, conn_id, lector_id) = test_runtime_with_real_data();
        let mut state = runtime.state.lock().unwrap();
        let player_id = state
            .sessions
            .get(&conn_id)
            .unwrap()
            .actor
            .as_ref()
            .unwrap()
            .char_id as u32;
        // Move player 200 units away from Lector (outside TALK_RANGE=36 + radii).
        let _ = state
            .hot_world
            .set_position(player_id, -86185.0, 243267.0, -3717.0);

        let mut out1 = Vec::new();
        runtime.on_action(&mut state, conn_id, lector_id as i32, &mut out1);
        let mut out2 = Vec::new();
        runtime.on_action(&mut state, conn_id, lector_id as i32, &mut out2);
        let pkts2 = extract_packets(&out2);
        assert_eq!(pkts2.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x60]);
        assert!(state
            .sessions
            .get(&conn_id)
            .unwrap()
            .player_approach
            .is_some_and(|a| a.talk));

        // Step movement until approach completes and dialog opens.
        let mut saw_html = false;
        for step in 1..=96 {
            let _ = state.hot_world.step_movement(1.0 / 32.0, false);
            let mut tick_out = Vec::new();
            tick_combat(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                step * 31,
                &mut tick_out,
            );
            let pkts = extract_packets(&tick_out);
            if pkts.iter().any(|p| p[0] == 0x0f) {
                assert!(pkts.iter().any(|p| p[0] == 0x25));
                saw_html = true;
                break;
            }
        }
        assert!(saw_html, "expected NpcHtml after walking into TALK_RANGE");
    }

    #[test]
    fn bypass_link_validation_and_html_routing_matches_js_guards() {
        let (_temp, runtime, conn_id, lector_id) = test_runtime_with_real_data();
        let mut state = runtime.state.lock().unwrap();

        // Open Lector talk first so active_npc_talk is set.
        let mut out = Vec::new();
        on_npc_talk(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            conn_id,
            lector_id,
            &mut out,
        );

        // Path traversal and invalid bypass prefixes are rejected silently.
        for bad in [
            "",
            "   ",
            "html ../config/default",
            "html Admin/../7001",
            "html /etc/passwd",
            "../evil cmd",
            "unknown-cmd arg",
        ] {
            let mut bad_out = Vec::new();
            runtime.on_html_link(&mut state, conn_id, bad, &mut bad_out);
            assert!(
                extract_packets(&bad_out).is_empty(),
                "expected no packets for invalid link {bad:?}"
            );
        }

        // Valid relative HTML path succeeds.
        let mut ok_out = Vec::new();
        runtime.on_html_link(&mut state, conn_id, "html Admin/main", &mut ok_out);
        let ok_pkts = extract_packets(&ok_out);
        assert_eq!(
            ok_pkts.iter().map(|p| p[0]).collect::<Vec<_>>(),
            vec![0x0f, 0x25]
        );
        let (_, html) = decode_npc_html(&ok_pkts[0]);
        assert!(html.contains("Admin"));
    }

    #[test]
    fn html_helpers_and_oversized_guard_work() {
        assert_eq!(html_esc(r#"<a "b"&c>"#), "&lt;a &quot;b&quot;&amp;c&gt;");
        assert_eq!(
            substitute_placeholders("Hello %name% (%id%)", &[("name", "Lector"), ("id", "7001")]),
            "Hello Lector (7001)"
        );
        assert!(with_quest_link("<html><body>Hi</body></html>", 7001)
            .contains(r#"<a action="bypass -h html 7001-quest">Quest</a>"#));

        let mut sessions = HashMap::new();
        sessions.insert(1, ConnSession::new([0u8; 8]));
        let mut out = Vec::new();
        let huge = "a".repeat(MAX_NPC_HTML_CHARS + 1);
        send_npc_html(&mut sessions, 1, 77, &huge, &mut out);
        let pkts = extract_packets(&out);
        assert_eq!(pkts.len(), 2);
        let (_, sent) = decode_npc_html(&pkts[0]);
        assert_eq!(sent, OVERSIZED_HTML_FALLBACK);
    }
}
