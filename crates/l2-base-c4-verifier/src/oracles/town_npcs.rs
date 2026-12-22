//! Group 2 live TCP & catalog oracle: `npc_dialogs_town_services`.
//!
//! Sweeps ALL 15 C4 towns/villages:
//! - 13 static-spawn town Gatekeepers verified in `data/Npcs/Spawns/*.json` (exact ID + distance)
//! - 2 dynamic runtime service NPC Gatekeepers (Goddard `8275` Tatiana, Rune `8320` Ilyana,
//!   spawned by `data_loader.rs`) explicitly verified live over TCP
//! - Cross-reference integrity across ALL `data/Npcs/*.json` templates (fails on any error or empty set)
//! - Live TCP sweep targets EACH town's exact `expected_gk_id` and verifies gatekeeper teleport HTML
//! - Negative control asserts exact `ActionFailed (0x25)` and no `NpcHtmlMessage (0x0f)`

use std::collections::HashSet;
use std::fs;
use std::path::Path;
use std::time::{Duration, Instant};

use l2_c4_protocol::wire::PacketWriter;
use serde_json::Value;

use crate::oracles::{
    oracle_base_ini_content, oracle_env, OracleConfig, OracleCtx, OracleModuleResult,
};
use crate::server_harness::{HarnessOptions, ServerHarness};
use crate::smokes::{dist_2d, ensure_char, login_and_read, select_target};
use crate::wire_client::{decode_npc_html_message, decode_npc_info_header};

const GROUP: &str = "npc_dialogs_town_services";
const ACCOUNT: &str = "headless_1";
const CHAR_NAME: &str = "HeadlessChar1";

struct TownAnchor {
    name: &'static str,
    x: i32,
    y: i32,
    z: i32,
    expected_gk_id: i32,
    expected_gk_name: &'static str,
    /// True when the town Gatekeeper is declared in static `data/Npcs/Spawns/*.json`.
    /// False for dynamic runtime service NPCs (Goddard `8275` Tatiana, Rune `8320` Ilyana).
    static_gk_spawn: bool,
}

const ALL_C4_TOWNS: &[TownAnchor] = &[
    TownAnchor { name: "Talking Island", x: -84108, y: 244604, z: -3729, expected_gk_id: 7006, expected_gk_name: "Roxxy", static_gk_spawn: true },
    TownAnchor { name: "Elven Village", x: 46926, y: 51511, z: -2977, expected_gk_id: 7146, expected_gk_name: "Mirabel", static_gk_spawn: true },
    TownAnchor { name: "Dark Elven Village", x: 9670, y: 15537, z: -4574, expected_gk_id: 7134, expected_gk_name: "Jasmine", static_gk_spawn: true },
    TownAnchor { name: "Orc Village", x: -45264, y: -112512, z: -235, expected_gk_id: 7576, expected_gk_name: "Tamil", static_gk_spawn: true },
    TownAnchor { name: "Dwarven Village", x: 115072, y: -178176, z: -906, expected_gk_id: 7540, expected_gk_name: "Wirphy", static_gk_spawn: true },
    TownAnchor { name: "Gludin", x: -80752, y: 149776, z: -3044, expected_gk_id: 7320, expected_gk_name: "Richlin", static_gk_spawn: true },
    TownAnchor { name: "Gludio", x: -12736, y: 122816, z: -3114, expected_gk_id: 7256, expected_gk_name: "Bella", static_gk_spawn: true },
    TownAnchor { name: "Dion", x: 15631, y: 142885, z: -2704, expected_gk_id: 7059, expected_gk_name: "Trisha", static_gk_spawn: true },
    TownAnchor { name: "Giran", x: 83396, y: 147904, z: -3404, expected_gk_id: 7080, expected_gk_name: "Clarissa", static_gk_spawn: true },
    TownAnchor { name: "Oren", x: 82992, y: 53171, z: -1492, expected_gk_id: 7177, expected_gk_name: "Valentina", static_gk_spawn: true },
    TownAnchor { name: "Hunters Village", x: 117129, y: 76917, z: -2689, expected_gk_id: 7233, expected_gk_name: "Esmeralda", static_gk_spawn: true },
    TownAnchor { name: "Aden", x: 146737, y: 25807, z: -2013, expected_gk_id: 7848, expected_gk_name: "Elisa", static_gk_spawn: true },
    TownAnchor { name: "Heine", x: 111386, y: 219413, z: -3544, expected_gk_id: 7899, expected_gk_name: "Flauen", static_gk_spawn: true },
    TownAnchor { name: "Goddard", x: 147966, y: -55228, z: -2728, expected_gk_id: 8275, expected_gk_name: "Tatiana", static_gk_spawn: false },
    TownAnchor { name: "Rune", x: 43824, y: -47664, z: -792, expected_gk_id: 8320, expected_gk_name: "Ilyana", static_gk_spawn: false },
];

struct SpawnEntry {
    self_id: i32,
    x: i32,
    y: i32,
}

fn json_i32(val: &Value, key: &str) -> Result<i32, String> {
    let raw = val
        .get(key)
        .and_then(Value::as_i64)
        .ok_or_else(|| format!("missing integer field '{key}'"))?;
    i32::try_from(raw).map_err(|_| format!("field '{key}' out of i32 range: {raw}"))
}

fn load_non_monster_spawns(data_dir: &Path) -> Result<Vec<SpawnEntry>, String> {
    let spawns_dir = data_dir.join("Npcs").join("Spawns");
    let entries = fs::read_dir(&spawns_dir)
        .map_err(|e| format!("Failed reading {}: {e}", spawns_dir.display()))?;
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry
            .map_err(|e| format!("Failed reading dir entry in {}: {e}", spawns_dir.display()))?;
        let path = entry.path();
        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if file_name.ends_with(".json")
            && !file_name.starts_with('.')
            && !file_name.contains("mobius")
        {
            paths.push(path);
        }
    }
    paths.sort();

    let mut out = Vec::new();
    for path in paths {
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
        let val: Value = serde_json::from_str(&raw)
            .map_err(|e| format!("Failed parsing {}: {e}", path.display()))?;
        let territories = val
            .as_array()
            .ok_or_else(|| format!("{} must be a JSON array", path.display()))?;
        for terr in territories {
            let Some(spawns) = terr.get("spawns").and_then(Value::as_array) else {
                continue;
            };
            for sp in spawns {
                let self_id = json_i32(sp, "selfId")
                    .map_err(|e| format!("{}: {e}", path.display()))?;
                let Some(coords) = sp.get("coords").and_then(Value::as_array) else {
                    continue;
                };
                for c in coords {
                    let x = json_i32(c, "locX")
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    let y = json_i32(c, "locY")
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    out.push(SpawnEntry { self_id, x, y });
                }
            }
        }
    }
    if out.is_empty() {
        return Err(format!(
            "No non-monster spawn entries loaded from {}",
            spawns_dir.display()
        ));
    }
    Ok(out)
}

fn load_npc_template_ids(data_dir: &Path) -> Result<HashSet<i32>, String> {
    let npcs_dir = data_dir.join("Npcs");
    let entries = fs::read_dir(&npcs_dir)
        .map_err(|e| format!("Failed reading {}: {e}", npcs_dir.display()))?;
    let mut paths = Vec::new();
    for entry in entries {
        let entry = entry
            .map_err(|e| format!("Failed reading dir entry in {}: {e}", npcs_dir.display()))?;
        let path = entry.path();
        let file_name = path.file_name().and_then(|n| n.to_str()).unwrap_or("");
        if path.extension().and_then(|e| e.to_str()) == Some("json") && !file_name.starts_with('.') {
            paths.push(path);
        }
    }
    paths.sort();

    let mut ids = HashSet::new();
    for path in paths {
        let raw = fs::read_to_string(&path)
            .map_err(|e| format!("Failed reading {}: {e}", path.display()))?;
        let val: Value = serde_json::from_str(&raw)
            .map_err(|e| format!("Failed parsing {}: {e}", path.display()))?;
        if let Some(arr) = val.as_array() {
            for npc in arr {
                if npc.get("selfId").is_some() {
                    let id = json_i32(npc, "selfId")
                        .map_err(|e| format!("{}: {e}", path.display()))?;
                    ids.insert(id);
                }
            }
        }
    }
    if ids.is_empty() {
        return Err(format!("No NPC templates loaded from {}", npcs_dir.display()));
    }
    Ok(ids)
}

pub fn run(config: &OracleConfig) -> OracleModuleResult {
    let start = Instant::now();
    let mut ctx = OracleCtx::new("town_npcs");

    // Step A: Catalog audit across ALL 15 C4 towns
    let spawns = match load_non_monster_spawns(&config.data_dir) {
        Ok(s) => s,
        Err(err) => {
            ctx.fail(
                "town_npcs::npc_spawn_catalogue_audit",
                GROUP,
                None,
                Some("npc.spawn_catalogue_integrity"),
                "Failed loading NPC spawn files",
                Some(err),
            );
            return ctx.into_result(
                &[GROUP],
                u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
            );
        }
    };

    match load_npc_template_ids(&config.data_dir) {
        Err(err) => {
            ctx.fail(
                "town_npcs::content_cross_reference_integrity",
                GROUP,
                None,
                Some("content.cross_reference_integrity"),
                "Failed loading NPC templates from data/Npcs/*.json",
                Some(err),
            );
        }
        Ok(templates) => {
            let missing_refs: usize = spawns
                .iter()
                .filter(|s| !templates.contains(&s.self_id))
                .count();
            if missing_refs == 0 {
                ctx.pass_with_rule(
                    "town_npcs::content_cross_reference_integrity",
                    GROUP,
                    "content.cross_reference_integrity",
                    format!(
                        "All {} non-monster spawn coordinates reference valid NPC templates ({} templates)",
                        spawns.len(),
                        templates.len()
                    ),
                );
            } else {
                ctx.fail(
                    "town_npcs::content_cross_reference_integrity",
                    GROUP,
                    None,
                    Some("content.cross_reference_integrity"),
                    "Found non-monster spawns referencing missing NPC templates",
                    Some(format!(
                        "missing_refs={missing_refs} total_spawns={}",
                        spawns.len()
                    )),
                );
            }
        }
    }

    let mut missing_towns = Vec::new();
    let mut town_summary = Vec::new();
    for town in ALL_C4_TOWNS {
        let nearby = spawns
            .iter()
            .filter(|s| dist_2d(s.x, s.y, town.x, town.y) <= 3500.0)
            .count();
        let has_static_gk = spawns
            .iter()
            .any(|s| s.self_id == town.expected_gk_id && dist_2d(s.x, s.y, town.x, town.y) <= 3500.0);
        if nearby == 0 || (town.static_gk_spawn && !has_static_gk) {
            missing_towns.push(format!(
                "{}(nearby={nearby}, expected_gk={}, static_gk_found={has_static_gk})",
                town.name, town.expected_gk_id
            ));
        } else if town.static_gk_spawn {
            town_summary.push(format!("{}={nearby}(gk:{})", town.name, town.expected_gk_id));
        } else {
            town_summary.push(format!(
                "{}={nearby}(dyn_gk:{})",
                town.name, town.expected_gk_id
            ));
        }
    }
    if missing_towns.is_empty() {
        ctx.pass_with_rule(
            "town_npcs::npc_spawn_catalogue_audit",
            GROUP,
            "npc.spawn_catalogue_integrity",
            format!(
                "All 15 C4 towns verified (13 static GKs + 2 dynamic GKs): {}",
                town_summary.join(", ")
            ),
        );
    } else {
        ctx.fail(
            "town_npcs::npc_spawn_catalogue_audit",
            GROUP,
            None,
            Some("npc.spawn_catalogue_integrity"),
            "One or more C4 towns are missing required Gatekeeper/service NPC spawns",
            Some(missing_towns.join(", ")),
        );
    }

    // Honest gaps for deep static/content audits not yet promoted to Rust conformance adapters
    ctx.gap(
        "town_npcs::content_audit_coverage",
        GROUP,
        None,
        Some("content.audit_coverage"),
        "Full cross-catalogue NPC skill/AI/quest content audit not yet promoted to blocking conformance",
        None,
    );
    ctx.gap(
        "town_npcs::content_cross_reference_gap",
        GROUP,
        None,
        Some("content.cross_reference_integrity"),
        "Full cross-reference integrity beyond NPC spawn->template remains open (62 missing recipeSourceRefs in content-audit.json)",
        None,
    );
    ctx.gap(
        "town_npcs::managed_spawns_gap",
        GROUP,
        Some("TON14/L2Solo#355"),
        Some("spawn.managed_spawns"),
        "Managed spawns (minions, ambient, siege, quest, and seal-managed NPC IDs) remain open in TON14/L2Solo#355",
        None,
    );
    ctx.gap(
        "town_npcs::quest_npc_availability_gap",
        GROUP,
        None,
        Some("npc.quest_npc_availability"),
        "Full availability closure across all 41 declarative quests (153 NPC refs + disabled-reason closure) remains unverified",
        None,
    );
    ctx.gap(
        "town_npcs::spawn_catalogue_full_gap",
        GROUP,
        None,
        Some("npc.spawn_catalogue_integrity"),
        "Exact spawn census counts, no-respawn definitions, day/night splits, ziggurats, and c4_mobius_monsters.json remain unverified",
        None,
    );
    ctx.gap(
        "town_npcs::dynamic_service_npcs_gap",
        GROUP,
        None,
        Some("npc.dynamic_service_npcs"),
        "Dynamic runtime service NPCs beyond Goddard 8275/Rune 8320 (8256, 8300, 28 ziggurats, 8126, 90001, 90002) remain unverified",
        None,
    );
    ctx.gap(
        "town_npcs::npc_catalogue_audit",
        GROUP,
        None,
        Some("npc.ai_type_assignment"),
        "NPC AI type assignment, template precedence, and skill binding integrity remain not-executed in conformance",
        None,
    );
    ctx.gap(
        "town_npcs::quest_data_integrity_audit",
        GROUP,
        None,
        Some("quest.declarative_drop_rules"),
        "Declarative quest drop rules, authored rewards, spawn ownership, and 3rd profession routes remain unsupported/not-executed",
        None,
    );

    // Step B: Live TCP sweep across ALL 15 C4 towns targeting each exact Gatekeeper ID
    let env = oracle_env();
    let opts = HarnessOptions {
        data_dir: Some(config.data_dir.clone()),
        ini_content: Some(oracle_base_ini_content().to_string()),
        require_observer: false,
        temp_prefix: "l2-oracle-towns-",
        ..HarnessOptions::default()
    };

    let mut harness = match ServerHarness::spawn_custom(
        &config.repo_root,
        &config.binary_path,
        opts,
        Duration::from_secs(30),
        &env,
    ) {
        Ok(h) => h,
        Err(err) => {
            ctx.fail(
                "town_npcs::server_boot",
                GROUP,
                None,
                None,
                "Failed to spawn isolated base-game l2-server for 15-town sweep",
                Some(err),
            );
            return ctx.into_result(
                &[GROUP],
                u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
            );
        }
    };

    let game_port = harness.game_port();
    let timeout = config.timeout;

    if let Err(err) = ensure_char(game_port, ACCOUNT, CHAR_NAME, timeout) {
        ctx.fail(
            "town_npcs::char_create",
            GROUP,
            None,
            None,
            "Failed creating character for town sweep",
            Some(err),
        );
        ctx.server_log_tail = Some(harness.log_tail());
        harness.shutdown();
        return ctx.into_result(
            &[GROUP],
            u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
        );
    }

    let (mut client, _ui) = match login_and_read(game_port, ACCOUNT, true, 300, timeout) {
        Ok(pair) => pair,
        Err(err) => {
            ctx.fail(
                "town_npcs::enter_world",
                GROUP,
                None,
                None,
                "EnterWorld failed for town sweep",
                Some(err),
            );
            ctx.server_log_tail = Some(harness.log_tail());
            harness.shutdown();
            return ctx.into_result(
                &[GROUP],
                u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
            );
        }
    };

    // Open admin panel once so admin-teleport bypass works cleanly, and consume its exact [0x0f, 0x25]
    // response barrier so invalid_npc_negative cannot match a stale ActionFailed (0x25).
    let seq_adm = client.next_seq();
    let admin_res = client
        .say(".admin", 0, None)
        .and_then(|()| client.wait_packet(seq_adm, timeout, |p| p.opcode == Some(0x0f)))
        .and_then(|html_pkt| {
            let after_html = html_pkt.seq.saturating_add(1);
            client.wait_packet(after_html, timeout, |p| p.opcode == Some(0x25))
        });
    if let Err(err) = admin_res {
        ctx.fail(
            "town_npcs::admin_open",
            GROUP,
            None,
            None,
            "Failed opening .admin panel ([0x0f, 0x25] barrier)",
            Some(err),
        );
    }

    // Negative control: Action on nonexistent NPC object ID waits deterministically for ActionFailed (0x25) and verifies no NpcHtmlMessage (0x0f)
    let seq_neg = client.next_seq();
    match client
        .action(0x7fff_0001_i32, -84108, 244604, -3729, false)
        .and_then(|()| client.wait_packet(seq_neg, timeout, |p| p.opcode == Some(0x25)))
    {
        Err(err) => ctx.fail(
            "town_npcs::invalid_npc_negative",
            GROUP,
            None,
            None,
            "Action on nonexistent NPC did not return ActionFailed (0x25)",
            Some(err),
        ),
        Ok(_) => {
            let neg_html = client
                .packets_from(seq_neg)
                .any(|p| p.opcode == Some(0x0f));
            if neg_html {
                ctx.fail(
                    "town_npcs::invalid_npc_negative",
                    GROUP,
                    None,
                    None,
                    "Action on nonexistent NPC unexpectedly returned NpcHtmlMessage (0x0f)",
                    None,
                );
            } else {
                ctx.pass(
                    "town_npcs::invalid_npc_negative",
                    GROUP,
                    "Nonexistent NPC target returned ActionFailed (0x25) with no NpcHtmlMessage (0x0f)",
                );
            }
        }
    }

    let mut passed_towns = 0usize;
    let mut failed_towns = Vec::new();
    for town in ALL_C4_TOWNS {
        let seq_tp = client.next_seq();
        if let Err(err) = client.bypass(&format!("admin-teleport {} {} {}", town.x, town.y, town.z))
        {
            failed_towns.push(format!("{}(tp_send:{err})", town.name));
            continue;
        }
        client.pump(Duration::from_millis(250));
        if let Err(err) = client.send_packet(PacketWriter::new(0x30)) {
            failed_towns.push(format!("{}(appeared_send:{err})", town.name));
            continue;
        }
        client.pump(Duration::from_millis(350));

        // Explicitly require each town's verified Gatekeeper NPC template ID.
        let gk_opt = client
            .packets_from(seq_tp)
            .filter(|p| p.opcode == Some(0x16))
            .filter_map(|p| decode_npc_info_header(&p.body).ok())
            .filter(|n| {
                n.template_id == town.expected_gk_id
                    && n.attackable == 0
                    && dist_2d(n.x, n.y, town.x, town.y) <= 2500.0
            })
            .min_by(|a, b| {
                dist_2d(a.x, a.y, town.x, town.y).total_cmp(&dist_2d(b.x, b.y, town.x, town.y))
            });

        let Some(npc) = gk_opt else {
            failed_towns.push(format!(
                "{}(gk_{}_{}_not_in_aoi)",
                town.name, town.expected_gk_id, town.expected_gk_name
            ));
            continue;
        };

        let seq_talk = client.next_seq();
        if let Err(err) = select_target(&mut client, npc.object_id, npc.x, npc.y, npc.z, timeout) {
            failed_towns.push(format!("{}(select:{err})", town.name));
            continue;
        }
        if let Err(err) = client.action(npc.object_id, npc.x, npc.y, npc.z, false) {
            failed_towns.push(format!("{}(action:{err})", town.name));
            continue;
        }
        match client.wait_packet(seq_talk, timeout, |p| p.opcode == Some(0x0f)) {
            Ok(pkt) => match decode_npc_html_message(&pkt.body) {
                Ok(html) => {
                    let lower = html.html.to_ascii_lowercase();
                    let is_gk_html = html.npc_object_id == npc.object_id
                        && lower.contains("<html")
                        && lower.contains("bypass")
                        && lower.contains("teleport");
                    if is_gk_html {
                        passed_towns += 1;
                    } else {
                        failed_towns.push(format!(
                            "{}(gk={} obj={} vs {} non_teleport_html)",
                            town.name, npc.template_id, html.npc_object_id, npc.object_id
                        ));
                    }
                }
                Err(e) => {
                    failed_towns.push(format!("{}(html_decode:{e:?})", town.name));
                }
            },
            Err(_) => {
                failed_towns.push(format!("{}(gk={} no_html)", town.name, npc.template_id));
            }
        }
    }

    if failed_towns.is_empty() && passed_towns == ALL_C4_TOWNS.len() {
        ctx.pass_with_rule(
            "town_npcs::all_town_live_sweep",
            GROUP,
            "npc.dynamic_service_npcs",
            format!("Live TCP Gatekeeper teleport dialogs verified across all {passed_towns}/15 C4 towns"),
        );
    } else {
        ctx.fail(
            "town_npcs::all_town_live_sweep",
            GROUP,
            None,
            Some("npc.dynamic_service_npcs"),
            format!("Live TCP town Gatekeeper sweep passed {passed_towns}/15 towns"),
            Some(failed_towns.join(", ")),
        );
    }

    let _ = client.logout_and_close(timeout);
    let stop = harness.stop_keep_db();
    if !stop.clean || stop.first_error_line.is_some() {
        ctx.fail(
            "town_npcs::clean_shutdown",
            GROUP,
            None,
            None,
            "Server shutdown was not clean after town sweep",
            Some(format!(
                "exit={:?} err={:?}",
                stop.exit_code, stop.first_error_line
            )),
        );
        ctx.server_log_tail = Some(harness.log_tail());
    }
    harness.shutdown();

    ctx.into_result(
        &[GROUP],
        u64::try_from(start.elapsed().as_millis()).unwrap_or(u64::MAX),
    )
}
