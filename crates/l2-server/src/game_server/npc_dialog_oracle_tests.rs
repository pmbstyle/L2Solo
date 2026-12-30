//! World-wide NPC dialog & quest interception oracle (Track 1).
//!
//! Spawns EVERY peaceful NPC template that appears in `data/Npcs/Spawns/`
//! (plus explicit Giran service NPCs) against real `LoadedWorldData` and an
//! isolated temp SQLite database, and drives the real `npc_dialog::on_npc_talk`
//! and `on_html_link("html <id>-quest")` paths across 8 diverse player profiles.
//!
//! Invariants enforced:
//! 1. **Service NPCs (world-wide & Giran):** direct click NEVER opens a quest
//!    dialog or emits `noquest` / quest refusal text, ALWAYS retains its
//!    primary service link (`buy-shop`, `multisell <id>`, `change-class`,
//!    `warehouse deposit`, or service HTML bypass), and preserves/injects
//!    `bypass -h html <id>-quest` when the NPC handles a quest.
//! 2. **Non-service peaceful NPCs without an active/eligible quest:** direct
//!    click NEVER emits `noquest` or quest refusal text.
//! 3. **Positive controls:**
//!    - Clicking `html 7512-quest` (Kusto, no eligible quest) DOES return `noquest`.
//!    - `7081` Helvetia -> `buy-shop npc` emits `PurchaseList` (`0x11`).
//!    - `7097` Galladucci -> `multisell 7097` emits `MultiSellList` (`0xd0`).
//!    - Player with active Q43 `cond=4` clicking `7097` Galladucci gets luxury
//!      shop menu (`multisell 7097` + `html 7097-quest`, NO quest hijack), AND
//!      clicking `html 7097-quest` opens Q43 (`Do you have the item?` / `quest 43`).
//!    - Player with active Q258 clicking `7001` Lector gets shop menu, AND
//!      clicking `html 7001-quest` opens active Q258 (`Bring Wolf Pelts`).

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};

use l2_c4_protocol::PacketReader;
use l2_items_core::{multisell, npc_shop_buy_lists};

use crate::data_loader::NpcTemplate;
use crate::persistence::QuestStepExtras;

use super::*;

const NOQUEST_MARKERS: &[&str] = &[
    "you are either not on a quest",
    "you are not on a quest that involves this npc",
    "don't meet this npc's minimum quest requirements",
    "minimum quest requirements",
];

const QUEST_REFUSAL_MARKERS: &[&str] = &[
    "come back after reaching level",
    "come back at level",
    "return at level",
    "this task is for adventurers below level",
    "you have already completed this quest",
    "you have already completed the ",
    "you must first bring",
    "this task is for dark elves only",
    "this duty is for orcs only",
    "this quest is only for",
    "this journey is for ",
    "this adventure is for ",
    "only elves of level",
    "only dark elves of level",
    "only elves may",
    "only humans may",
    "only dwarves may",
    "only dark elves may",
    "only orcs may",
    "only mystics may",
    "only fighters may",
    "only level ",
];

const GIRAN_SERVICE_IDS: &[u32] = &[
    7081, 7082, 7084, 7085, 7087, 7088, 7090, 7091, 7093, 7094, 7829, // buy-shop merchants
    7083, 7086, 7092, 7095, 7103, 7104, 7511, // warehouse keepers
    7097, 7098, // luxury multisell traders (Galladucci, Alexandria)
    7116, 7117, 7118, 7119, 7120, 7473, // Giran Temple Priests
    7300, // Blacksmith Pushkin (dual-sword multisell + unseal + SA)
];

const GIRAN_OTHER_KEY_IDS: &[u32] = &[
    7471, 7512, 7109, 7115, 7474, 7513, 7105, 7106, 7107, 7108, 7110, 7111, 7112, 7113, 7114,
    7472, 7475, 7476, 7514, 7515, 7614, 7624, 7645, 7753, 7756,
];

fn extract_bodies(outbound: &[OutboundCmd]) -> Vec<Vec<u8>> {
    outbound
        .iter()
        .filter_map(|cmd| match cmd {
            OutboundCmd::Send(_, frame) => unframe_body(frame).ok().map(|b| b.to_vec()),
            _ => None,
        })
        .collect()
}

fn first_npc_html(outbound: &[OutboundCmd]) -> Option<String> {
    extract_bodies(outbound).into_iter().find_map(|body| {
        if body.first() != Some(&0x0f) {
            return None;
        }
        let mut r = PacketReader::new(&body);
        let _npc_id = r.read_d().ok()?;
        r.read_s().ok()
    })
}

const ORACLE_SERVICE_PREFIXES: &[&str] = &[
    "buy-shop",
    "sell-shop",
    "multisell",
    "warehouse",
    "clan",
    "change-class",
    "gatekeeper-",
    "diamond-exchange",
    "cruma-tower-teleport",
    "seven-signs-dungeon-teleport",
    "admin-shop",
    "manor",
    "seven-signs",
    "arena",
    "fisherman",
    "rift",
    "olympiad",
    "castle-",
    "newbie_buff",
    "henna",
    "second-profession",
    "pet-exchange",
    "mammon-unseal",
    "weapon-sa",
    "crystallization-station",
];

/// Independent oracle parser for service bypass links (deliberately NOT calling
/// `npc_dialog::html_has_service_bypass` so regressions in production cannot
/// silently turn the oracle vacuous).
fn html_has_service_link(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(rel) = lower[from..].find(r#"action="bypass "#) {
        let start = from + rel + r#"action="bypass "#.len();
        let rest = lower[start..].strip_prefix("-h ").unwrap_or(&lower[start..]);
        let cmd = rest
            .split(|c: char| c == '"' || c == ' ')
            .next()
            .unwrap_or("");
        if ORACLE_SERVICE_PREFIXES.iter().any(|p| cmd.starts_with(p)) {
            return true;
        }
        from = start;
    }
    false
}

fn html_has_custom_quest_bypass(html: &str) -> bool {
    const CUSTOM_QUEST_PREFIXES: &[&str] = &["gatekeeper-quest"];
    let lower = html.to_ascii_lowercase();
    let mut from = 0;
    while let Some(rel) = lower[from..].find(r#"action="bypass "#) {
        let start = from + rel + r#"action="bypass "#.len();
        let rest = lower[start..].strip_prefix("-h ").unwrap_or(&lower[start..]);
        let cmd = rest
            .split(|c: char| c == '"' || c == ' ')
            .next()
            .unwrap_or("");
        if CUSTOM_QUEST_PREFIXES.iter().any(|p| cmd.starts_with(p)) {
            return true;
        }
        from = start;
    }
    false
}

fn html_has_quest_bypass(html: &str) -> bool {
    let lower = html.to_ascii_lowercase();
    lower.contains("bypass -h quest ") || lower.contains("bypass quest ")
}

fn contains_any_ci<'a>(html: &str, markers: &[&'a str]) -> Option<&'a str> {
    let lower = html.to_ascii_lowercase();
    markers.iter().copied().find(|m| lower.contains(m))
}

fn is_peaceful_npc(tmpl: &NpcTemplate) -> bool {
    !tmpl.is_attackable()
        && !tmpl.raid_boss
        && !matches!(
            tmpl.kind.as_str(),
            "Monster" | "RaidBoss" | "GrandBoss" | "Minion" | "Pet" | "Summon" | "SiegeSummon"
        )
}

fn is_declared_service_npc(world_data: &LoadedWorldData, tmpl: &NpcTemplate) -> bool {
    let id = tmpl.self_id;
    let has_shop = i32::try_from(id).is_ok_and(|iid| !npc_shop_buy_lists::fetch_for_npc(iid).is_empty());
    let has_multisell = !multisell::fetch_for_npc(id).is_empty() || multisell::is_dual_sword_smith(id);
    let is_temple = admin::TEMPLE_PRIEST_IDS.contains(&id);
    let is_wh = warehouse::is_warehouse_npc_talk(id, &tmpl.title);
    let has_html_service = world_data
        .html_pages
        .get(&id.to_string())
        .is_some_and(|h| html_has_service_link(h));
    has_shop || has_multisell || is_temple || is_wh || has_html_service
}

fn make_oracle_runtime(tag: &str) -> (super::tests::TempDirGuard, GameRuntime, BTreeMap<u32, u32>) {
    let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
    let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
    let temp = super::tests::TempDirGuard::new(tag);
    let (mut store, _) = WorldStore::open(&temp.path.join("oracle.sqlite")).unwrap();
    store.set_world_data(Arc::clone(&world_data));
    let store = Arc::new(Mutex::new(store));
    let wall_clock = WallClock::new();
    let start_ms = wall_clock.now_ms();
    let mut initial = WorldState {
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

    let mut spawned_ids: BTreeSet<u32> = BTreeSet::new();
    for area in &world_data.npc_spawns {
        for sp in &area.spawns {
            if let Some(tmpl) = world_data.npc_templates.get(&sp.self_id) {
                if is_peaceful_npc(tmpl) {
                    spawned_ids.insert(sp.self_id);
                }
            }
        }
    }
    for &id in GIRAN_SERVICE_IDS.iter().chain(GIRAN_OTHER_KEY_IDS.iter()) {
        if world_data.npc_templates.contains_key(&id) {
            spawned_ids.insert(id);
        }
    }

    let mut self_to_obj = BTreeMap::new();
    for self_id in spawned_ids {
        let tmpl = Arc::clone(&world_data.npc_templates[&self_id]);
        let obj_id = initial.npc_world.allocate_id();
        let _ = initial.hot_world.upsert_entity(EntitySpec {
            entity_id: obj_id,
            flags: l2_hot_world_core::FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: tmpl.max_hp.max(1.0) as f32,
            max_hp: tmpl.max_hp.max(1.0) as f32,
            mp: tmpl.max_mp.max(1.0) as f32,
            max_mp: tmpl.max_mp.max(1.0) as f32,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: 82000.0,
            y: 148600.0,
            z: -3466.0,
            move_speed: 80.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        initial.npc_world.npcs.insert(
            obj_id,
            NpcInstance {
                id: obj_id,
                template: tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 82000,
                home_y: 148600,
                home_z: -3466,
            },
        );
        self_to_obj.insert(self_id, obj_id);
    }

    let runtime = GameRuntime {
        opts: GameServerOptions::default(),
        world_data,
        store,
        admissions: SessionAdmissionBook::new(),
        state: Mutex::new(initial),
        tcp: Mutex::new(None),
        tick_stop: (Mutex::new(false), Condvar::new()),
        perf: Default::default(),
    };
    (temp, runtime, self_to_obj)
}

fn spawn_player(
    runtime: &GameRuntime,
    conn_id: u64,
    account: &str,
    name: &str,
    class_id: i32,
    race: i32,
    level: i32,
) -> i64 {
    let char_id = {
        let mut st = runtime.store.lock().unwrap();
        st.ensure_account(account, "test").unwrap();
        let ch = st
            .create_character(NewCharacterSpec {
                username: account.to_string(),
                name: name.to_string(),
                class_id,
                race,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level,
                hp: 500.0,
                max_hp: 500.0,
                mp: 300.0,
                max_mp: 300.0,
                cp: 200.0,
                max_cp: 200.0,
                loc_x: 82000,
                loc_y: 148600,
                loc_z: -3466,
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
    let mut state = runtime.state.lock().unwrap();
    let _ = state.hot_world.upsert_entity(EntitySpec {
        entity_id: char_id as u32,
        flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
        hp: 500.0,
        max_hp: 500.0,
        mp: 300.0,
        max_mp: 300.0,
        cp: 200.0,
        max_cp: 200.0,
        hp_regen: 2.0,
        mp_regen: 1.0,
        cp_regen: 1.0,
        x: 82010.0,
        y: 148600.0,
        z: -3466.0,
        move_speed: 115.0,
        aggro_radius: 0.0,
        aggro_eligible_at_ms: 0,
        lod_tier: 0,
    });
    let mut sess = ConnSession::new([0u8; 8]);
    sess.phase = ConnPhase::InWorld;
    sess.username = Some(account.to_string());
    sess.selected_char_id = Some(char_id);
    sess.actor = Some(view);
    state.char_to_conn.insert(char_id, conn_id);
    state.sessions.insert(conn_id, sess);
    char_id
}

#[test]
fn track1_worldwide_npc_dialog_and_service_oracle() {
    let (_temp, runtime, self_to_obj) = make_oracle_runtime("npc_dialog_oracle");
    assert!(
        self_to_obj.len() >= 900,
        "expected full world peaceful NPC census, got {}",
        self_to_obj.len()
    );

    // 8 diverse player profiles spanning races and level brackets.
    let profiles = [
        (1u64, "headless_1", "HeadlessChar1", 0, 0, 1, "lv1_human"),
        (2u64, "headless_2", "HeadlessChar2", 31, 2, 1, "lv1_darkelf"),
        (3u64, "headless_3", "HeadlessChar3", 18, 1, 10, "lv10_elf"),
        (4u64, "headless_4", "HeadlessChar4", 44, 3, 20, "lv20_orc"),
        (5u64, "headless_5", "HeadlessChar5", 53, 4, 36, "lv36_dwarf"),
        (6u64, "headless_6", "HeadlessChar6", 1, 0, 40, "lv40_warrior"),
        (7u64, "headless_7", "HeadlessChar7", 2, 0, 55, "lv55_gladiator"),
        (8u64, "headless_8", "HeadlessChar8", 2, 0, 76, "lv76_gladiator"),
    ];
    for &(conn, acc, name, cls, race, lv, _) in &profiles {
        spawn_player(&runtime, conn, acc, name, cls, race, lv);
    }

    let mut service_failures: Vec<String> = Vec::new();
    let mut no_html_failures: Vec<String> = Vec::new();
    let mut noquest_failures: Vec<String> = Vec::new();
    let mut refusal_failures: Vec<String> = Vec::new();
    let mut quest_link_failures: Vec<String> = Vec::new();
    let mut service_checked = 0usize;

    let mut state = runtime.state.lock().unwrap();
    // Positive controls for independent oracle classifier & GIRAN_SERVICE_IDS coverage.
    assert!(html_has_service_link(
        r#"<html><body><a action="bypass -h multisell 7097">Buy</a></body></html>"#
    ));
    assert!(!html_has_service_link(
        "<html><body>Just a friendly greeting about the manor and arena.</body></html>"
    ));
    assert!(html_has_custom_quest_bypass(
        r#"<html><body><a action="bypass -h gatekeeper-quest">Quest</a></body></html>"#
    ));
    assert!(!html_has_custom_quest_bypass(
        r#"<html><body><a action="bypass -h gatekeeper-teleport">Teleport</a></body></html>"#
    ));
    for &gid in GIRAN_SERVICE_IDS {
        let obj_id = self_to_obj[&gid];
        let tmpl = &state.npc_world.npcs[&obj_id].template;
        assert!(
            is_declared_service_npc(&runtime.world_data, tmpl),
            "GIRAN_SERVICE_IDS entry {gid} ({}) must be classified as service NPC",
            tmpl.name
        );
    }
    for (&self_id, &obj_id) in &self_to_obj {
        let tmpl = Arc::clone(&state.npc_world.npcs[&obj_id].template);
        let has_shop =
            i32::try_from(self_id).is_ok_and(|iid| !npc_shop_buy_lists::fetch_for_npc(iid).is_empty());
        let is_owner_gated_shop = siege::chamberlain_castle_id(&runtime.world_data, self_id)
            .is_some()
            || runtime
                .world_data
                .castle_services
                .role_castle_id("mercenary", self_id)
                .is_some()
            || matches!(self_id, 12256 | 12321)
            || runtime
                .world_data
                .clan_halls
                .iter()
                .any(|h| h.manager_ids.contains(&self_id));
        let has_multisell = !multisell::fetch_for_npc(self_id).is_empty();
        let is_temple = admin::TEMPLE_PRIEST_IDS.contains(&self_id);
        let is_wh = warehouse::is_warehouse_npc_talk(self_id, &tmpl.title);
        let has_html_service = runtime
            .world_data
            .html_pages
            .get(&self_id.to_string())
            .is_some_and(|h| html_has_service_link(h));
        let is_service = is_declared_service_npc(&runtime.world_data, &tmpl);
        let handles_quest = quests::handles_npc(self_id);
        if is_service {
            service_checked += 1;
        }

        for &(conn, _, _, _, _, _, label) in &profiles {
            let mut out = Vec::new();
            npc_dialog::on_npc_talk(
                &runtime.world_data,
                &runtime.store,
                &mut state,
                conn,
                obj_id,
                &mut out,
            );
            let Some(html) = first_npc_html(&out) else {
                no_html_failures.push(format!("{self_id} ({}, {label}): no NpcHtml returned", tmpl.name));
                continue;
            };
            let lower = html.to_ascii_lowercase();

            if is_service {
                if let Some(marker) = contains_any_ci(&html, NOQUEST_MARKERS) {
                    service_failures.push(format!(
                        "{self_id} ({}, {label}): SERVICE NPC returned noquest marker {marker:?}",
                        tmpl.name
                    ));
                }
                if let Some(marker) = contains_any_ci(&html, QUEST_REFUSAL_MARKERS) {
                    service_failures.push(format!(
                        "{self_id} ({}, {label}): SERVICE NPC returned quest refusal {marker:?}",
                        tmpl.name
                    ));
                }
                if html_has_quest_bypass(&html) {
                    service_failures.push(format!(
                        "{self_id} ({}, {label}): SERVICE NPC intercepted by quest dialog!",
                        tmpl.name
                    ));
                }
                if has_multisell && !lower.contains(&format!("multisell {self_id}")) {
                    service_failures.push(format!(
                        "{self_id} ({}, {label}): multisell NPC missing multisell {self_id} link",
                        tmpl.name
                    ));
                }
                if has_shop && !is_owner_gated_shop && !lower.contains("buy-shop") {
                    service_failures.push(format!(
                        "{self_id} ({}, {label}): shop merchant missing buy-shop link",
                        tmpl.name
                    ));
                }
                if is_owner_gated_shop && lower.contains("buy-shop") {
                    service_failures.push(format!(
                        "{self_id} ({}, {label}): owner-gated shop must hide buy-shop from clanless visitor",
                        tmpl.name
                    ));
                }
                if is_temple && !lower.contains("change-class") {
                    service_failures.push(format!(
                        "{self_id} ({}, {label}): temple priest missing change-class link",
                        tmpl.name
                    ));
                }
                if is_wh && !lower.contains("warehouse deposit") {
                    service_failures.push(format!(
                        "{self_id} ({}, {label}): warehouse NPC missing warehouse deposit link",
                        tmpl.name
                    ));
                }
                if has_html_service && !html_has_service_link(&html) {
                    service_failures.push(format!(
                        "{self_id} ({}, {label}): HTML service NPC lost its service bypass link",
                        tmpl.name
                    ));
                }
                if handles_quest && !lower.contains(&format!("html {self_id}-quest")) {
                    quest_link_failures.push(format!(
                        "{self_id} ({}, {label}): service+quest NPC missing html {self_id}-quest link",
                        tmpl.name
                    ));
                }
            } else {
                if let Some(marker) = contains_any_ci(&html, NOQUEST_MARKERS) {
                    noquest_failures.push(format!(
                        "{self_id} ({}, {label}): direct click returned noquest marker {marker:?}",
                        tmpl.name
                    ));
                }
                if let Some(marker) = contains_any_ci(&html, QUEST_REFUSAL_MARKERS) {
                    refusal_failures.push(format!(
                        "{self_id} ({}, {label}): direct click returned quest refusal {marker:?}",
                        tmpl.name
                    ));
                }
                if handles_quest
                    && !lower.contains(&format!("html {self_id}-quest"))
                    && !html_has_custom_quest_bypass(&html)
                {
                    quest_link_failures.push(format!(
                        "{self_id} ({}, {label}): non-service quest NPC missing html {self_id}-quest link",
                        tmpl.name
                    ));
                }
            }
        }
    }

    // Positive control 1: Helvetia (7081) -> buy-shop npc emits PurchaseList (0x11).
    let helvetia_obj = self_to_obj[&7081];
    let mut out = Vec::new();
    npc_dialog::on_npc_talk(&runtime.world_data, &runtime.store, &mut state, 1, helvetia_obj, &mut out);
    let mut buy_out = Vec::new();
    runtime.on_html_link(&mut state, 1, "buy-shop npc", &mut buy_out);
    assert!(
        extract_bodies(&buy_out).iter().any(|b| b.first() == Some(&0x11)),
        "positive control failed: Helvetia (7081) buy-shop npc must emit PurchaseList (0x11)"
    );

    // Positive control 2: Galladucci (7097) -> multisell 7097 emits MultiSellList (0xd0).
    let galladucci_obj = self_to_obj[&7097];
    let mut out = Vec::new();
    npc_dialog::on_npc_talk(&runtime.world_data, &runtime.store, &mut state, 1, galladucci_obj, &mut out);
    let mut ms_out = Vec::new();
    runtime.on_html_link(&mut state, 1, "multisell 7097", &mut ms_out);
    assert!(
        extract_bodies(&ms_out).iter().any(|b| b.first() == Some(&0xd0)),
        "positive control failed: Galladucci (7097) multisell 7097 must emit MultiSellList (0xd0)"
    );

    // Positive control 3: explicit QuestLink on Kusto (7512) with no eligible quest DOES emit noquest.
    let kusto_obj = self_to_obj[&7512];
    let mut out = Vec::new();
    npc_dialog::on_npc_talk(&runtime.world_data, &runtime.store, &mut state, 1, kusto_obj, &mut out);
    let mut q_out = Vec::new();
    runtime.on_html_link(&mut state, 1, "html 7512-quest", &mut q_out);
    let q_html = first_npc_html(&q_out).expect("explicit QuestLink should return NpcHtml");
    assert!(
        contains_any_ci(&q_html, NOQUEST_MARKERS).is_some(),
        "positive control failed: explicit QuestLink on Kusto (7512) with no quest must return noquest, got: {q_html}"
    );

    // Positive control 4: active Q43 cond=4 on Galladucci (7097) does NOT hijack direct click,
    // keeps multisell 7097 + html 7097-quest, AND clicking html 7097-quest opens Q43.
    let char8_id = state.sessions[&8].selected_char_id.unwrap();
    let empty_vars = BTreeMap::new();
    let mut q43_vars = BTreeMap::new();
    q43_vars.insert("cond".to_string(), "4".to_string());
    {
        let mut st = runtime.store.lock().unwrap();
        st.apply_quest_step_with_extras(
            char8_id,
            43,
            "created",
            &empty_vars,
            "started",
            &q43_vars,
            &[],
            &[],
            0,
            0,
            None,
            78,
            &QuestStepExtras::default(),
        )
        .unwrap();
    }
    state.sessions.get_mut(&8).unwrap().quest_states.clear();
    state.sessions.get_mut(&8).unwrap().quest_states_loaded = false;
    let mut out = Vec::new();
    npc_dialog::on_npc_talk(&runtime.world_data, &runtime.store, &mut state, 8, galladucci_obj, &mut out);
    let g_html = first_npc_html(&out).expect("Galladucci HTML");
    if !g_html.to_ascii_lowercase().contains("multisell 7097")
        || !g_html.to_ascii_lowercase().contains("html 7097-quest")
        || html_has_quest_bypass(&g_html)
    {
        service_failures.push(format!(
            "7097 (Galladucci, active_q43_cond4): intercepted by Q43 or lost links! html={}",
            g_html.chars().take(180).collect::<String>()
        ));
    } else {
        let mut gq_out = Vec::new();
        runtime.on_html_link(&mut state, 8, "html 7097-quest", &mut gq_out);
        let gq_html = first_npc_html(&gq_out).expect("Galladucci Q43 HTML");
        assert!(
            html_has_quest_bypass(&gq_html),
            "positive control failed: html_has_quest_bypass must match Q43 cond=4 page, got: {gq_html}"
        );
        assert!(
            gq_html.to_ascii_lowercase().contains("quest 43")
                || gq_html.to_ascii_lowercase().contains("do you have the item"),
            "positive control failed: Galladucci QuestLink must open active Q43 cond=4, got: {gq_html}"
        );
    }

    // Positive control 5: active Q258 on Lector (7001) keeps shop menu on click and opens Q258 on QuestLink.
    let lector_obj = self_to_obj[&7001];
    let mut q258_vars = BTreeMap::new();
    q258_vars.insert("cond".to_string(), "1".to_string());
    {
        let mut st = runtime.store.lock().unwrap();
        st.apply_quest_step_with_extras(
            char8_id,
            258,
            "created",
            &empty_vars,
            "started",
            &q258_vars,
            &[],
            &[],
            0,
            0,
            None,
            78,
            &QuestStepExtras::default(),
        )
        .unwrap();
    }
    state.sessions.get_mut(&8).unwrap().quest_states.clear();
    state.sessions.get_mut(&8).unwrap().quest_states_loaded = false;
    let mut out = Vec::new();
    npc_dialog::on_npc_talk(&runtime.world_data, &runtime.store, &mut state, 8, lector_obj, &mut out);
    let l_html = first_npc_html(&out).expect("Lector HTML");
    assert!(l_html.to_ascii_lowercase().contains("buy-shop"), "Lector keeps shop menu");
    assert!(l_html.to_ascii_lowercase().contains("html 7001-quest"), "Lector keeps Quest link");
    assert!(!html_has_quest_bypass(&l_html), "Lector direct click must not be hijacked by Q258");
    let mut lq_out = Vec::new();
    runtime.on_html_link(&mut state, 8, "html 7001-quest", &mut lq_out);
    let lq_html = first_npc_html(&lq_out).expect("Lector Q258 HTML");
    assert!(
        lq_html.contains("Bring Wolf Pelts"),
        "positive control failed: Lector QuestLink must open active Q258, got: {lq_html}"
    );

    // Positive control 6: QUEST_REFUSAL_MARKERS matches a real ineligible refusal page on explicit QuestLink.
    let talloth_obj = self_to_obj[&7141];
    let mut out = Vec::new();
    npc_dialog::on_npc_talk(&runtime.world_data, &runtime.store, &mut state, 1, talloth_obj, &mut out);
    let t_idle_html = first_npc_html(&out).expect("Talloth idle HTML");
    assert!(
        t_idle_html.to_ascii_lowercase().contains("html 7141-quest")
            && contains_any_ci(&t_idle_html, QUEST_REFUSAL_MARKERS).is_none(),
        "Lv1 Human direct click on Talloth (7141) must show greeting + Quest link, got: {t_idle_html}"
    );
    let mut tq_refusal_out = Vec::new();
    runtime.on_html_link(&mut state, 1, "html 7141-quest", &mut tq_refusal_out);
    let t_refusal_html = first_npc_html(&tq_refusal_out).expect("Talloth refusal HTML");
    assert!(
        contains_any_ci(&t_refusal_html, QUEST_REFUSAL_MARKERS).is_some(),
        "positive control failed: QUEST_REFUSAL_MARKERS must match Lv1 Human QuestLink refusal on Talloth (7141), got: {t_refusal_html}"
    );

    // Positive control 7: Guild Master Talloth (7141) retains core services even with
    // started Q3 cond=2 (P1-M01); explicit QuestLink opens active Q3, and
    // `has_started_quest_at_npc` stays true for that character.
    let char2_id = state.sessions[&2].selected_char_id.unwrap();
    let mut q3_vars = BTreeMap::new();
    q3_vars.insert("cond".to_string(), "2".to_string());
    {
        let mut st = runtime.store.lock().unwrap();
        st.apply_quest_step_with_extras(
            char2_id,
            3,
            "created",
            &empty_vars,
            "started",
            &q3_vars,
            &[],
            &[],
            0,
            0,
            None,
            78,
            &QuestStepExtras::default(),
        )
        .unwrap();
    }
    state.sessions.get_mut(&2).unwrap().quest_states.clear();
    state.sessions.get_mut(&2).unwrap().quest_states_loaded = false;
    assert!(
        super::quests::has_started_quest_at_npc(&runtime.store, &mut state, 2, 7141),
        "positive control failed: has_started_quest_at_npc must return true for started Q3 on 7141"
    );
    let mut out = Vec::new();
    npc_dialog::on_npc_talk(&runtime.world_data, &runtime.store, &mut state, 2, talloth_obj, &mut out);
    let t_active_html = first_npc_html(&out).expect("Talloth active Q3 HTML");
    assert!(
        t_active_html.contains("bypass -h change-class")
            && t_active_html.contains("bypass -h skill-learn")
            && t_active_html.to_ascii_lowercase().contains("html 7141-quest"),
        "P1-M01 failed: Guild Master Talloth (7141) with started Q3 must keep core services + Quest link, got: {t_active_html}"
    );
    let mut tq_active_out = Vec::new();
    runtime.on_html_link(&mut state, 2, "html 7141-quest", &mut tq_active_out);
    let t_q3_html = first_npc_html(&tq_active_out).expect("Talloth active Q3 QuestLink HTML");
    assert!(
        t_q3_html.to_ascii_lowercase().contains("ritual ingredients"),
        "positive control failed: explicit QuestLink on Talloth (7141) must open active Q3 cond=2, got: {t_q3_html}"
    );

    assert!(
        service_failures.is_empty()
            && no_html_failures.is_empty()
            && noquest_failures.is_empty()
            && refusal_failures.is_empty()
            && quest_link_failures.is_empty(),
        "Track 1 NPC dialog oracle FAILED across {} peaceful NPCs ({} service NPCs, {} profiles):\n\
         - service_failures ({}):\n  {}\n\
         - no_html_failures ({}):\n  {}\n\
         - noquest_failures ({}):\n  {}\n\
         - refusal_failures ({}):\n  {}\n\
         - quest_link_failures ({}):\n  {}",
        self_to_obj.len(),
        service_checked,
        profiles.len(),
        service_failures.len(),
        service_failures.iter().take(25).cloned().collect::<Vec<_>>().join("\n  "),
        no_html_failures.len(),
        no_html_failures.iter().take(25).cloned().collect::<Vec<_>>().join("\n  "),
        noquest_failures.len(),
        noquest_failures.iter().take(25).cloned().collect::<Vec<_>>().join("\n  "),
        refusal_failures.len(),
        refusal_failures.iter().take(25).cloned().collect::<Vec<_>>().join("\n  "),
        quest_link_failures.len(),
        quest_link_failures.iter().take(25).cloned().collect::<Vec<_>>().join("\n  "),
    );
}
