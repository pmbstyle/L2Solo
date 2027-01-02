//! Gatekeeper teleport core (`teleport_to`) and C4 gatekeeper dialogs/bypasses.
//!
//! Mirrors `Actor/Generics/TeleportTo.js`, `World/C4GatekeeperTeleports.js`,
//! `World/C4CrumaTowerTeleports.js`, `World/C4SevenSignsDungeonTeleports.js`,
//! and `World/Generics/NpcBypasses/{GatekeeperTeleport,GatekeeperQuest,CrumaTowerTeleport,SevenSignsDungeonTeleport}.js`.

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_delete_ob, encode_speak, encode_teleport_to_location,
};
use l2_world_data::ADENA_ITEM_ID;

use super::aoi::{broadcast_to_npc_viewers, refresh_all_aoi};
use super::combat::cancel_player_attack_and_approach;
use super::items::refresh_actor_equipment_and_stats;
use super::npc_dialog::send_npc_html;
use super::summon::{begin_summon_travel, finish_summon_travel, MovedSummonTravel};
use super::*;

const NEARBY_TALK_RANGE: f64 = 250.0;

fn noblesse_teleport_html(teleports: &crate::data_loader::TeleportCatalog, npc_id: u32) -> String {
    let mut links = String::new();
    for dest in &teleports.legacy_noblesse {
        let label = super::npc_dialog::html_esc(&dest.name);
        links.push_str(&format!(
            r#"<a action="bypass -h gatekeeper-teleport noble-{}" msg="811;{label}">{label} - {} Noblesse Gate Pass</a><br1>"#,
            dest.id, dest.pass_cost
        ));
    }
    if teleports
        .town_gatekeeper(npc_id)
        .is_some_and(crate::data_loader::TownGatekeeperDef::has_noblesse_lists)
    {
        links.push_str("<br>Noblesse Gate Pass Destinations:<br>");
        links.push_str(
            r#"<a action="bypass -h gatekeeper-teleport noblesse-town-pass">Villages and Towns (Gate Pass)</a><br1>"#,
        );
        links.push_str(
            r#"<a action="bypass -h gatekeeper-teleport noblesse-field-pass">Hunting Grounds (Gate Pass)</a><br1>"#,
        );
        links.push_str(
            r#"<a action="bypass -h gatekeeper-teleport noblesse-ssq-pass">Seven Signs Dungeons (Gate Pass)</a><br1>"#,
        );
        links.push_str("<br>Adena Destinations:<br>");
        links.push_str(
            r#"<a action="bypass -h gatekeeper-teleport noblesse-town-adena">Villages and Towns (Adena)</a><br1>"#,
        );
        links.push_str(
            r#"<a action="bypass -h gatekeeper-teleport noblesse-field-adena">Hunting Grounds (Adena)</a><br1>"#,
        );
        links.push_str(
            r#"<a action="bypass -h gatekeeper-teleport noblesse-ssq-adena">Seven Signs Dungeons (Adena)</a><br1>"#,
        );
    }
    format!("<html><body>Noblesse Exclusive Teleport:<br>{links}<br></body></html>")
}

fn noblesse_category_html(
    teleports: &crate::data_loader::TeleportCatalog,
    npc_id: u32,
    category: &str,
    pay_mode: &str,
) -> Option<String> {
    let list = teleports.town_gatekeeper(npc_id)?.noblesse_list(category)?;
    if list.is_empty() {
        return None;
    }
    let heading = match (category, pay_mode) {
        ("town", "pass") => "Villages and Towns (Noblesse Gate Pass)",
        ("field", "pass") => "Hunting Grounds (Noblesse Gate Pass)",
        ("ssq", "pass") => "Seven Signs Dungeons (Noblesse Gate Pass)",
        ("town", "adena") => "Villages and Towns (Adena)",
        ("field", "adena") => "Hunting Grounds (Adena)",
        ("ssq", "adena") => "Seven Signs Dungeons (Adena)",
        _ => return None,
    };
    let mut links = String::new();
    for dest in list {
        let label = super::npc_dialog::html_esc(&dest.name);
        if pay_mode == "pass" {
            links.push_str(&format!(
                r#"<a action="bypass -h gatekeeper-teleport noble-pass-{category}-{}" msg="811;{label}">{label} - {} Noblesse Gate Pass</a><br1>"#,
                dest.id, dest.pass_cost
            ));
        } else {
            links.push_str(&format!(
                r#"<a action="bypass -h gatekeeper-teleport noble-adena-{category}-{}" msg="811;{label}">{label} - {} Adena</a><br1>"#,
                dest.id, dest.adena_price
            ));
        }
    }
    Some(format!(
        "<html><body>{heading}:<br>{links}<br><a action=\"bypass -h gatekeeper-teleport noblesse-list\">Back</a></body></html>"
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct GatekeeperDestination {
    pub loc_x: i32,
    pub loc_y: i32,
    pub loc_z: i32,
    pub price: i64,
}

use l2_siege_core::seven_signs::DIAMOND_EXCHANGE_NPCS;

pub(super) fn gatekeeper_destination(
    teleports: &crate::data_loader::TeleportCatalog,
    npc_id: u32,
    dest_id: u32,
) -> Option<GatekeeperDestination> {
    let dest = teleports.town_gatekeeper(npc_id)?.destination(dest_id)?;
    Some(GatekeeperDestination {
        loc_x: dest.loc_x,
        loc_y: dest.loc_y,
        loc_z: dest.loc_z,
        price: dest.price,
    })
}

pub(super) fn gatekeeper_html(
    teleports: &crate::data_loader::TeleportCatalog,
    npc_id: u32,
) -> Option<String> {
    let gk = teleports.town_gatekeeper(npc_id)?;
    let mut links = String::new();
    for dest in &gk.destinations {
        let label = super::npc_dialog::html_esc(&dest.name);
        if dest.price > 0 {
            links.push_str(&format!(
                r#"<a action="bypass -h gatekeeper-teleport {}" msg="811;{label}">{label} - {} Adena</a><br1>"#,
                dest.id, dest.price
            ));
        } else {
            links.push_str(&format!(
                r#"<a action="bypass -h gatekeeper-teleport {}" msg="811;{label}">{label}</a><br1>"#,
                dest.id
            ));
        }
    }
    Some(format!(
        "<html><body>Region where teleporting is possible<br>{links}<br></body></html>"
    ))
}

const KETRA_NORMAL_ALLIANCE_MARKS: &[u32] = &[7214, 7215];
const KETRA_SPECIAL_ALLIANCE_MARKS: &[u32] = &[7215];
const VARKA_NORMAL_ALLIANCE_MARKS: &[u32] = &[7224, 7225];
const VARKA_SPECIAL_ALLIANCE_MARKS: &[u32] = &[7225];

/// Returns alliance mark item IDs authorizing normal `Position` teleports (Lv4+).
const fn normal_alliance_marks(npc_id: u32) -> Option<&'static [u32]> {
    match npc_id {
        8376 => Some(KETRA_NORMAL_ALLIANCE_MARKS),
        8383 => Some(VARKA_NORMAL_ALLIANCE_MARKS),
        _ => None,
    }
}

/// Returns alliance mark item IDs authorizing `PositionForFriend` teleports (Lv5).
const fn friend_alliance_marks(npc_id: u32) -> Option<&'static [u32]> {
    match npc_id {
        8376 => Some(KETRA_SPECIAL_ALLIANCE_MARKS),
        8383 => Some(VARKA_SPECIAL_ALLIANCE_MARKS),
        _ => None,
    }
}

fn has_any_mark(
    store: &Arc<Mutex<WorldStore>>,
    char_id: i64,
    npc_id: u32,
    marks: &[u32],
) -> bool {
    let Ok(st) = store.lock() else {
        eprintln!("l2-server: store lock poisoned while checking alliance mark for npc {npc_id}");
        return false;
    };
    st.character_by_id(char_id).is_some_and(|ch| {
        ch.items
            .iter()
            .any(|it| marks.contains(&it.self_id) && it.amount >= 1)
    })
}

fn has_normal_alliance_access(
    store: &Arc<Mutex<WorldStore>>,
    char_id: i64,
    npc_id: u32,
) -> bool {
    let Some(marks) = normal_alliance_marks(npc_id) else {
        return true;
    };
    has_any_mark(store, char_id, npc_id, marks)
}

fn has_friend_alliance_mark(store: &Arc<Mutex<WorldStore>>, char_id: i64, npc_id: u32) -> bool {
    let Some(marks) = friend_alliance_marks(npc_id) else {
        return false;
    };
    has_any_mark(store, char_id, npc_id, marks)
}

pub(super) fn gatekeeper_menu(
    teleports: &crate::data_loader::TeleportCatalog,
    npc_id: u32,
    has_quest: bool,
    is_noble: bool,
    has_normal_access: bool,
    has_friend_access: bool,
) -> Option<String> {
    teleports.town_gatekeeper(npc_id)?;
    let normal = if has_normal_access {
        r#"<a action="bypass -h gatekeeper-teleport">Teleport</a><br1>"#
    } else {
        ""
    };
    let noblesse = if is_noble && has_normal_access {
        r#"<a action="bypass -h gatekeeper-teleport noblesse-list">Noblesse Only Teleport</a><br1>"#
    } else {
        ""
    };
    let diamonds = if DIAMOND_EXCHANGE_NPCS.contains(&npc_id) {
        r#"<a action="bypass -h diamond-exchange">Exchange Dimensional Diamonds</a><br1>"#
    } else {
        ""
    };
    let quest = if has_quest {
        r#"<a action="bypass -h gatekeeper-quest">Quest</a><br1>"#
    } else {
        ""
    };
    let friend = if has_friend_access
        && teleports
            .special_teleporter(npc_id, "PositionForFriend")
            .is_some()
    {
        r#"<a action="bypass -h gatekeeper-teleport friend-list">Alliance Teleport</a><br1>"#
    } else {
        ""
    };
    Some(format!(
        r#"<html><body>How can I help you?<br><br>{normal}{friend}{noblesse}{diamonds}{quest}</body></html>"#
    ))
}

fn special_teleporter_list_html(
    teleports: &crate::data_loader::TeleportCatalog,
    npc_id: u32,
    list: &str,
    has_quest: bool,
) -> Option<String> {
    let def = teleports.special_teleporter(npc_id, list)?;
    if def.category == "adventurer_agent" {
        return None;
    }
    let mut links = String::new();
    for route in &def.routes {
        let label = super::npc_dialog::html_esc(&route.name);
        if let Some(_item_id) = route.item_id {
            links.push_str(&format!(
                r#"<a action="bypass -h gatekeeper-teleport special-{list}-{}" msg="811;{label}">{label}</a><br1>"#,
                route.id
            ));
        } else if route.price > 0 {
            links.push_str(&format!(
                r#"<a action="bypass -h gatekeeper-teleport special-{list}-{}" msg="811;{label}">{label} - {} Adena</a><br1>"#,
                route.id, route.price
            ));
        } else {
            links.push_str(&format!(
                r#"<a action="bypass -h gatekeeper-teleport special-{list}-{}" msg="811;{label}">{label}</a><br1>"#,
                route.id
            ));
        }
    }
    if has_quest {
        links.push_str(&format!(
            r#"<br><a action="bypass -h html {npc_id}-quest">Quest</a><br1>"#
        ));
    }
    Some(format!(
        "<html><body>Region where teleporting is possible<br>{links}<br></body></html>"
    ))
}

pub(super) fn cruma_tower_html(
    teleports: &crate::data_loader::TeleportCatalog,
    npc_id: u32,
) -> Option<String> {
    let gk = teleports.cruma_gatekeeper(npc_id)?;
    let title = super::npc_dialog::html_esc(&gk.title);
    let mut links = String::new();
    for route in &gk.routes {
        let label = super::npc_dialog::html_esc(&route.name);
        links.push_str(&format!(
            r#"<a action="bypass -h cruma-tower-teleport {}">{label}</a><br>"#,
            route.id
        ));
    }
    Some(format!("<html><body>{title}:<br>{links}</body></html>"))
}

pub(super) fn cruma_tower_destination(
    teleports: &crate::data_loader::TeleportCatalog,
    npc_id: u32,
    teleport_id: u32,
) -> Option<GatekeeperDestination> {
    let route = teleports
        .cruma_gatekeeper(npc_id)?
        .routes
        .iter()
        .find(|r| r.id == teleport_id)?;
    Some(GatekeeperDestination {
        loc_x: route.loc_x,
        loc_y: route.loc_y,
        loc_z: route.loc_z,
        price: route.price,
    })
}

const BAIUM_VORTEX_NPC_ID: u32 = 12_571;
const BAIUM_BOSS_ID: u32 = 12_372;
const BLOODED_FABRIC_ITEM_ID: u32 = 4_295;
/// Canonical C4 Baium lair landing coordinates inside ToI 14F.
/// Public ref: https://l2hub.info/c4/npcs/12571
const BAIUM_LAIR_DEST: (i32, i32, i32) = (114_077, 15_882, 10_078);

const ANTHARAS_EXIT_CUBE_NPC_ID: u32 = 12_324;
/// Canonical C4 base exit coordinates in Giran Castle Town.
/// Public ref: https://l2hub.info/c4/npcs/12324
const ANTHARAS_EXIT_DEST: (i32, i32, i32) = (79_800, 151_200, -3_534);

const VALAKAS_EXIT_CUBE_NPC_ID: u32 = 8_759;
/// Canonical C4 base exit coordinates in Goddard Castle Town.
/// Public ref: https://l2hub.info/c4/npcs/8759
const VALAKAS_EXIT_DEST: (i32, i32, i32) = (150_037, -57_720, -2_976);

const HEART_OF_VOLCANO_NPC_ID: u32 = 8_385;
const VALAKAS_BOSS_ID: u32 = 12_899;
/// Canonical C4 Valakas' Lair safe platform coordinates (outside all `balakas_lava_*` zones).
/// Public ref: https://l2hub.info/c4/npcs/8385
const VALAKAS_LAIR_DEST: (i32, i32, i32) = (204_328, -111_874, 70);

struct FreeEpicLairEntry {
    boss_id: u32,
    npc_title: &'static str,
    boss_name: &'static str,
    lair_name: &'static str,
    loc_x: i32,
    loc_y: i32,
    loc_z: i32,
}

fn free_epic_lair_entry(npc_id: u32, key: &str) -> Option<FreeEpicLairEntry> {
    match (npc_id, key) {
        (HEART_OF_VOLCANO_NPC_ID, "valakas-lair") => Some(FreeEpicLairEntry {
            boss_id: VALAKAS_BOSS_ID,
            npc_title: "Heart of Volcano",
            boss_name: "Valakas",
            lair_name: "Valakas' Lair",
            loc_x: VALAKAS_LAIR_DEST.0,
            loc_y: VALAKAS_LAIR_DEST.1,
            loc_z: VALAKAS_LAIR_DEST.2,
        }),
        _ => None,
    }
}

fn baium_lair_entry(npc_id: u32, key: &str) -> Option<crate::data_loader::GrandBossLairDef> {
    if npc_id == BAIUM_VORTEX_NPC_ID && key == "baium" {
        Some(crate::data_loader::GrandBossLairDef {
            npc_id: BAIUM_VORTEX_NPC_ID,
            key: "baium".to_string(),
            boss_id: BAIUM_BOSS_ID,
            item_id: BLOODED_FABRIC_ITEM_ID,
            item_count: 1,
            item_name: "Blooded Fabric".to_string(),
            npc_title: "Angelic Vortex".to_string(),
            boss_name: "Baium".to_string(),
            lair_name: "Baium's Lair".to_string(),
            loc_x: BAIUM_LAIR_DEST.0,
            loc_y: BAIUM_LAIR_DEST.1,
            loc_z: BAIUM_LAIR_DEST.2,
        })
    } else {
        None
    }
}

fn epic_exit_cube_dest(npc_id: u32, key: &str) -> Option<(i32, i32, i32)> {
    match (npc_id, key) {
        (ANTHARAS_EXIT_CUBE_NPC_ID, "antharas-exit") => Some(ANTHARAS_EXIT_DEST),
        (VALAKAS_EXIT_CUBE_NPC_ID, "valakas-exit") => Some(VALAKAS_EXIT_DEST),
        _ => None,
    }
}

fn epic_lair_portal_html(npc_id: u32) -> Option<String> {
    match npc_id {
        BAIUM_VORTEX_NPC_ID => Some(
            "<html><body>Angelic Vortex:<br>\
             The angelic vortex emits a faint light, revealing a gigantic stone statue resting inside the highest chamber of the Tower of Insolence.<br><br>\
             <a action=\"bypass -h gatekeeper-teleport baium\">Go where the angelic vortex leads.</a>\
             </body></html>"
                .to_string(),
        ),
        ANTHARAS_EXIT_CUBE_NPC_ID => Some(
            "<html><body>Teleport Cube:<br><br>\
             <a action=\"bypass -h gatekeeper-teleport antharas-exit\">Go to Giran Castle Town.</a>\
             </body></html>"
                .to_string(),
        ),
        VALAKAS_EXIT_CUBE_NPC_ID => Some(
            "<html><body>Teleport Cube:<br><br>\
             <a action=\"bypass -h gatekeeper-teleport valakas-exit\">Leave Valakas's Nest.</a>\
             </body></html>"
                .to_string(),
        ),
        HEART_OF_VOLCANO_NPC_ID => Some(
            "<html><body>Heart of Volcano:<br>\
             A tremendous wave of heat surges from deep within Valakas' Lair.<br><br>\
             <a action=\"bypass -h gatekeeper-teleport valakas-lair\">Enter Valakas' Lair.</a>\
             </body></html>"
                .to_string(),
        ),
        _ => None,
    }
}

#[inline]
fn is_grand_boss_alive(state: &WorldState, boss_id: u32) -> bool {
    if state.npc_world.suppressed_boss_spawns.contains(&boss_id) {
        return false;
    }
    state
        .npc_world
        .npcs
        .values()
        .any(|n| n.template.self_id == boss_id && !n.dead)
}

#[derive(Clone, Copy)]
struct NobleCharge {
    loc_x: i32,
    loc_y: i32,
    loc_z: i32,
    item_id: u32,
    item_name: &'static str,
    cost: i64,
    insufficient_html: &'static str,
}

fn resolve_noble_charge(
    teleports: &crate::data_loader::TeleportCatalog,
    npc_id: u32,
    raw_dest: &str,
) -> Option<NobleCharge> {
    let gk = teleports.town_gatekeeper(npc_id)?;
    let rest = raw_dest.strip_prefix("noble-")?;
    if let Some(tail) = rest.strip_prefix("pass-") {
        let (cat, id_str) = tail.split_once('-')?;
        let id = id_str.parse::<u32>().ok()?;
        let dest = gk.noblesse_list(cat)?.iter().find(|d| d.id == id)?;
        return Some(NobleCharge {
            loc_x: dest.loc_x,
            loc_y: dest.loc_y,
            loc_z: dest.loc_z,
            item_id: dest.pass_item_id,
            item_name: "Noblesse Gate Pass",
            cost: dest.pass_cost,
            insufficient_html: "<html><body>You do not have enough Noblesse Gate Passes.</body></html>",
        });
    }
    if let Some(tail) = rest.strip_prefix("adena-") {
        let (cat, id_str) = tail.split_once('-')?;
        let id = id_str.parse::<u32>().ok()?;
        let dest = gk.noblesse_list(cat)?.iter().find(|d| d.id == id)?;
        return Some(NobleCharge {
            loc_x: dest.loc_x,
            loc_y: dest.loc_y,
            loc_z: dest.loc_z,
            item_id: ADENA_ITEM_ID,
            item_name: "Adena",
            cost: dest.adena_price,
            insufficient_html: "<html><body>You do not have enough Adena.</body></html>",
        });
    }
    let id = rest.parse::<u32>().ok()?;
    let dest = teleports.legacy_noblesse_by_id(id)?;
    Some(NobleCharge {
        loc_x: dest.loc_x,
        loc_y: dest.loc_y,
        loc_z: dest.loc_z,
        item_id: dest.pass_item_id,
        item_name: "Noblesse Gate Pass",
        cost: dest.pass_cost,
        insufficient_html: "<html><body>You do not have enough Noblesse Gate Passes.</body></html>",
    })
}

pub(super) fn seven_signs_dungeon_html(
    teleports: &crate::data_loader::TeleportCatalog,
    npc_id: u32,
) -> Option<String> {
    if let Some(lair) = teleports.grand_boss_lair_by_npc(npc_id) {
        let quest_link = if npc_id == 8_540 {
            format!("<br><a action=\"bypass -h html {npc_id}-quest\">Quest</a>")
        } else {
            String::new()
        };
        let intro = if npc_id == 12_250 {
            "A faint glow pulses from the stone guarding the entrance to Antharas' Lair."
        } else {
            "The flames beyond this passage belong to Valakas, the Fire Dragon."
        };
        return Some(format!(
            "<html><body>{}:<br>{intro}<br><br>\
             <a action=\"bypass -h gatekeeper-teleport {}\">Enter {}</a>{quest_link}\
             </body></html>",
            super::npc_dialog::html_esc(&lair.npc_title),
            super::npc_dialog::html_esc(&lair.key),
            super::npc_dialog::html_esc(&lair.lair_name),
        ));
    }
    let ep = teleports.ziggurat(npc_id)?;
    let action = if ep.outside {
        "Enter the Forbidden Sanctum"
    } else {
        "Leave the Forbidden Sanctum"
    };
    let dir = if ep.outside { "into" } else { "out of" };
    Some(format!(
        "<html><body>Gatekeeper Ziggurat:<br>\
         Behold, the sphere speaks...<br>\
         This portal leads {dir} {}.<br><br>\
         <a action=\"bypass -h seven-signs-dungeon-teleport\">{action}</a><br>\
         <a action=\"bypass -h html {npc_id}-quest\">Quest</a>\
         </body></html>",
        super::npc_dialog::html_esc(&ep.dungeon_name)
    ))
}

/// Checks `NpcIndex.nearbyTalkNpc`: alive player, alive matching NPC within 250 units (2D and Z).
pub(super) fn has_nearby_talk_npc(state: &WorldState, conn_id: u64) -> Option<(u32, u32)> {
    let (player_id, talk) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        let talk = s.active_npc_talk.as_ref()?;
        Some((actor.char_id as u32, talk.clone()))
    })?;
    let psnap = state.hot_world.get_entity(player_id)?;
    if (psnap.flags & FLAG_ALIVE) == 0 {
        return None;
    }
    let npc = state.npc_world.npcs.get(&talk.object_id)?;
    if npc.dead || npc.template.self_id != talk.self_id {
        return None;
    }
    let nsnap = state.hot_world.get_entity(talk.object_id)?;
    let dx = f64::from(psnap.x) - f64::from(nsnap.x);
    let dy = f64::from(psnap.y) - f64::from(nsnap.y);
    let dz = (f64::from(psnap.z) - f64::from(nsnap.z)).abs();
    if dx * dx + dy * dy <= NEARBY_TALK_RANGE * NEARBY_TALK_RANGE && dz <= NEARBY_TALK_RANGE {
        Some((talk.object_id, talk.self_id))
    } else {
        None
    }
}

/// Returns `true` when `npc_object_id` stands inside Floran Village
/// (the chaotic/PK sanctuary town zone modeled in `C4Spec/PvpParty.lean`).
#[inline]
pub(super) fn is_floran_sanctuary_npc(
    world_data: &LoadedWorldData,
    state: &WorldState,
    npc_object_id: u32,
) -> bool {
    if npc_object_id == 0 {
        return false;
    }
    let Some(snap) = state.hot_world.get_entity(npc_object_id) else {
        return false;
    };
    world_data
        .zones
        .town_zone_at(f64::from(snap.x), f64::from(snap.y), Some(snap.z.round() as i32))
        .is_some_and(|z| z.name == "Floran Village")
}

/// Refuses regular non-Floran town NPC services (merchant, warehouse, fisherman,
/// multisell) when actor karma > 0 under L2Solo's `closesTowns` policy, exempting
/// Floran Village sanctuary NPCs. Emits Speak + ActionFailed before any transfer.
pub(super) fn refuse_karma_town_service(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    conn_id: u64,
    npc_object_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((char_id, name, karma)) = state.sessions.get(&conn_id).and_then(|s| {
        let actor = s.actor.as_ref()?;
        Some((actor.char_id as i32, actor.name.clone(), actor.karma))
    }) else {
        return false;
    };
    let in_floran = is_floran_sanctuary_npc(world_data, state, npc_object_id);
    let check = l2_c4_rules_core::pvp::check_town_service_karma_access(karma, in_floran);
    if !check.refused {
        return false;
    }
    let speak = encode_speak(
        char_id,
        0,
        &name,
        check
            .text
            .unwrap_or(l2_c4_rules_core::pvp::GATEKEEPER_KARMA_REFUSAL_TEXT),
    );
    let fail = encode_action_failed();
    queue_send(&mut state.sessions, conn_id, &speak, outbound);
    queue_send(&mut state.sessions, conn_id, &fail, outbound);
    true
}

/// Mirrors `TeleporterKarmaRefusal.js`: gatekeepers always refuse karma > 0
/// before taking Adena (including teleport and Dimensional Diamond exchange).
fn refuse_karma_teleport(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let Some((char_id, name, karma)) = state.sessions.get(&conn_id).and_then(|s| {
        let actor = s.actor.as_ref()?;
        Some((actor.char_id as i32, actor.name.clone(), actor.karma))
    }) else {
        return false;
    };
    let check = l2_c4_rules_core::pvp::check_gatekeeper_karma_access(karma);
    if !check.refused {
        return false;
    }
    let speak = encode_speak(
        char_id,
        0,
        &name,
        check
            .text
            .unwrap_or(l2_c4_rules_core::pvp::GATEKEEPER_KARMA_REFUSAL_TEXT),
    );
    let fail = encode_action_failed();
    queue_send(&mut state.sessions, conn_id, &speak, outbound);
    queue_send(&mut state.sessions, conn_id, &fail, outbound);
    true
}

/// Real-time duration (ms) during which stale pre-teleport `ValidatePosition` (`0x48`) and
/// `StopMove` (`0x36`) packets are ignored until `Appearing` (`0x30`) clears the gate.
pub(super) const TELEPORT_PENDING_TIMEOUT_MS: u64 = 1_000;

/// Scales a teleport timeout (in real-time ms) by `wall_clock_scale`, clamped via
/// `l2_sim_clock::clamp_wall_time_scale`, rounding up with `ceil()` so accelerated worlds
/// never undershoot the intended real-time window.
pub(super) fn scaled_teleport_timeout_ms(base_ms: u64, wall_clock_scale: f64) -> u64 {
    let scale = l2_sim_clock::clamp_wall_time_scale(wall_clock_scale);
    let scaled_f = (base_ms as f64) * scale;
    if !scaled_f.is_finite() || scaled_f <= 0.0 {
        base_ms
    } else {
        scaled_f.ceil() as u64
    }
}

/// Arms the post-teleport stale-packet suppression window for `conn_id`, scaling
/// [`TELEPORT_PENDING_TIMEOUT_MS`] by `state.wall_clock.scale()` so accelerated worlds
/// preserve the full real-time window.
pub(super) fn mark_teleport_pending(state: &mut WorldState, conn_id: u64, now_ms: u64) {
    let window_ms = scaled_teleport_timeout_ms(TELEPORT_PENDING_TIMEOUT_MS, state.wall_clock.scale());
    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.teleport_pending_until_ms = now_ms.saturating_add(window_ms);
    }
}

/// Safety fallback timeout (ms) after which a pending outbound teleport flushes
/// destination state server-side even if a client drops `Appearing` (`0x30`).
/// Generously exceeds normal fade/load times so slow disks/emulators never race it.
pub(super) const TELEPORT_APPEAR_FALLBACK_TIMEOUT_MS: u64 = 10_000;

/// Deferred destination arrival state armed by an outbound teleport and consumed
/// once when `Appearing` (`0x30`) arrives (or when the fallback timer expires).
pub(super) struct PendingTeleportArrival {
    pub(super) loc_x: i32,
    pub(super) loc_y: i32,
    pub(super) loc_z: i32,
    pub(super) head: i32,
    pub(super) fallback_deadline_ms: u64,
    pub(super) moved_summon: Option<MovedSummonTravel>,
    pub(super) needs_skills_list: bool,
    pub(super) needs_shortcut_refresh: bool,
    pub(super) needs_ex_storage_max_count: bool,
    pub(super) needs_status_update: Option<bool>,
    pub(super) needs_abnormal_status_update: bool,
    pub(super) needs_short_buff_status_update: bool,
    pub(super) needs_summon_effect_refresh: bool,
}

/// Shared outbound teleport transition:
/// - arms `teleport_pending_until_ms` and `pending_appear` (preserving any already
///   detached summon and deferred refresh flags across back-to-back teleports before `0x30`),
/// - clears any active arena duel if teleporting outside Giran Arena,
/// - emits `TeleportToLocation` (`0x28`, `fast_tp=false`) to **self only**,
/// - optionally detaches the active summon (`begin_summon_travel`),
/// - drains all origin visibility sets and emits `DeleteObject` (`0x12`) to self
///   and to departing viewers so nothing ghosts or sees destination state before `0x30`.
#[allow(clippy::too_many_arguments)]
pub(super) fn begin_outbound_teleport(
    state: &mut WorldState,
    conn_id: u64,
    char_id: i64,
    loc_x: i32,
    loc_y: i32,
    loc_z: i32,
    head: i32,
    move_summon: bool,
    outbound: &mut Vec<OutboundCmd>,
) {
    let now_ms = state.wall_clock.now_ms();
    let fallback_window_ms = scaled_teleport_timeout_ms(
        TELEPORT_APPEAR_FALLBACK_TIMEOUT_MS,
        state.wall_clock.scale(),
    );
    let Some(session) = state
        .sessions
        .get_mut(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld)
    else {
        return;
    };
    session.awaiting_initial_appear = false;
    let (
        prev_summon,
        prev_needs_skills_list,
        prev_needs_shortcut_refresh,
        prev_needs_ex_storage_max_count,
        prev_needs_status_update,
        prev_needs_abnormal_status_update,
        prev_needs_short_buff_status_update,
        prev_needs_summon_effect_refresh,
    ) = session
        .pending_appear
        .take()
        .map_or((None, false, false, false, None, false, false, false), |p| {
            (
                p.moved_summon,
                p.needs_skills_list,
                p.needs_shortcut_refresh,
                p.needs_ex_storage_max_count,
                p.needs_status_update,
                p.needs_abnormal_status_update,
                p.needs_short_buff_status_update,
                p.needs_summon_effect_refresh,
            )
        });
    session.pending_appear = Some(PendingTeleportArrival {
        loc_x,
        loc_y,
        loc_z,
        head,
        fallback_deadline_ms: now_ms.saturating_add(fallback_window_ms),
        moved_summon: prev_summon,
        needs_skills_list: prev_needs_skills_list,
        needs_shortcut_refresh: prev_needs_shortcut_refresh,
        needs_ex_storage_max_count: prev_needs_ex_storage_max_count,
        needs_status_update: prev_needs_status_update,
        needs_abnormal_status_update: prev_needs_abnormal_status_update,
        needs_short_buff_status_update: prev_needs_short_buff_status_update,
        needs_summon_effect_refresh: prev_needs_summon_effect_refresh,
    });
    mark_teleport_pending(state, conn_id, now_ms);

    super::arena::on_player_teleporting(state, char_id, loc_x, loc_y, loc_z, outbound);

    let tp_pkt = encode_teleport_to_location(char_id as i32, loc_x, loc_y, loc_z, false);
    queue_send(&mut state.sessions, conn_id, &tp_pkt, outbound);

    if move_summon {
        let detached = begin_summon_travel(state, char_id, outbound);
        if let Some(moved) = detached {
            if let Some(pending) = state
                .sessions
                .get_mut(&conn_id)
                .and_then(|s| s.pending_appear.as_mut())
            {
                pending.moved_summon = Some(moved);
            }
        }
    }

    // Clear all origin visibility sets before relocating so both departing viewers and
    // short-range teleports (e.g. Cruma floors / Ziggurats / CH doors) reload cleanly on 0x30.
    let (old_actors, old_bots, old_npcs, old_ground, old_doors, old_ch_doors): (
        Vec<i64>,
        Vec<i64>,
        Vec<u32>,
        Vec<u32>,
        Vec<u32>,
        Vec<u32>,
    ) = state
        .sessions
        .get_mut(&conn_id)
        .map(|s| {
            (
                s.known_actors.drain().collect(),
                s.known_bots.drain().collect(),
                s.known_npcs.drain().collect(),
                s.known_ground_items.drain().collect(),
                s.known_doors.drain().collect(),
                {
                    let mut ch: Vec<u32> = s.known_ch_doors.drain().collect();
                    ch.extend(s.known_goe_doors.drain());
                    ch
                },
            )
        })
        .unwrap_or_default();

    let del_self = encode_delete_ob(char_id as i32);
    for other_id in old_actors {
        let del_other = encode_delete_ob(other_id as i32);
        queue_send(&mut state.sessions, conn_id, &del_other, outbound);
        if let Some(&other_conn) = state.char_to_conn.get(&other_id) {
            let removed = state
                .sessions
                .get_mut(&other_conn)
                .is_some_and(|other| other.known_actors.remove(&char_id));
            if removed {
                queue_send(&mut state.sessions, other_conn, &del_self, outbound);
            }
        }
    }
    for bot_id in old_bots {
        let del_bot = encode_delete_ob(bot_id as i32);
        queue_send(&mut state.sessions, conn_id, &del_bot, outbound);
    }
    for npc_id in old_npcs {
        let del_npc = encode_delete_ob(npc_id as i32);
        queue_send(&mut state.sessions, conn_id, &del_npc, outbound);
    }
    for ground_id in old_ground {
        let del_ground = encode_delete_ob(ground_id as i32);
        queue_send(&mut state.sessions, conn_id, &del_ground, outbound);
    }
    for door_id in old_doors {
        let del_door = encode_delete_ob(door_id as i32);
        queue_send(&mut state.sessions, conn_id, &del_door, outbound);
    }
    for door_id in old_ch_doors {
        let del_door = encode_delete_ob(door_id as i32);
        queue_send(&mut state.sessions, conn_id, &del_door, outbound);
    }
}

/// Consumes `pending_appear` for `conn_id`, clears `teleport_pending_until_ms`,
/// and emits the deferred destination `UserInfo`, summon arrival, visible bots,
/// full AoI reload, water state, and environmental zones.
#[allow(clippy::too_many_arguments)]
pub(super) fn complete_pending_teleport(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let (char_id, pending) = {
        let Some(session) = state
            .sessions
            .get_mut(&conn_id)
            .filter(|s| s.phase == ConnPhase::InWorld)
        else {
            return false;
        };
        let Some(char_id) = session.actor.as_ref().map(|a| a.char_id) else {
            return false;
        };
        let Some(pending) = session.pending_appear.take() else {
            return false;
        };
        session.teleport_pending_until_ms = 0;
        session.awaiting_initial_appear = false;
        (char_id, pending)
    };

    let (loc_x, loc_y, loc_z) = state
        .hot_world
        .get_entity(char_id as u32)
        .map(|snap| {
            (
                f64_to_i32(f64::from(snap.x)),
                f64_to_i32(f64::from(snap.y)),
                f64_to_i32(f64::from(snap.z)),
            )
        })
        .unwrap_or((pending.loc_x, pending.loc_y, pending.loc_z));

    refresh_actor_equipment_and_stats(
        world_data,
        store,
        state,
        conn_id,
        true,
        false,
        false,
        outbound,
    );

    if pending.needs_skills_list || pending.needs_shortcut_refresh {
        let (skills_pkt, skill_shortcuts) = store
            .lock()
            .ok()
            .map(|st| {
                let learned = st.skills_for_character(char_id);
                let skills_pkt = if pending.needs_skills_list {
                    st.character_by_id(char_id).map(|ch| {
                        let armor_set_ids =
                            super::skills_list::armor_set_skill_ids_for_items(&ch.items);
                        super::skills_list::build_skills_list_packet(&learned, &armor_set_ids)
                    })
                } else {
                    None
                };
                let shortcuts = if pending.needs_shortcut_refresh {
                    Some((learned, st.shortcuts_for_character(char_id)))
                } else {
                    None
                };
                (skills_pkt, shortcuts)
            })
            .unwrap_or((None, None));
        if let Some(pkt) = skills_pkt {
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        }
        if let Some((learned, shortcuts)) = skill_shortcuts {
            super::progression::send_skill_shortcut_refresh_pkts(
                state,
                conn_id,
                &learned,
                &shortcuts,
                outbound,
            );
        }
    }

    if pending.needs_ex_storage_max_count {
        super::private_store::send_ex_storage_max_count(state, conn_id, outbound);
    }

    if let Some(include_exp_and_load) = pending.needs_status_update {
        if let Some(mut ch) =
            super::progression::load_actor_record_for_refresh(store, state, conn_id, char_id)
        {
            if let Some(snap) = state.hot_world.get_entity(char_id as u32) {
                ch.hp = f64::from(snap.hp);
                ch.max_hp = f64::from(snap.max_hp);
                ch.mp = f64::from(snap.mp);
                ch.max_mp = f64::from(snap.max_mp);
                ch.cp = f64::from(snap.cp);
                ch.max_cp = f64::from(snap.max_cp);
            }
            if let Some(view) = state.sessions.get(&conn_id).and_then(|s| s.actor.clone()) {
                super::progression::send_full_status_update(
                    state,
                    conn_id,
                    &ch,
                    &view,
                    ch.hp,
                    ch.max_hp,
                    ch.mp,
                    ch.max_mp,
                    ch.cp,
                    ch.max_cp,
                    include_exp_and_load,
                    outbound,
                );
            }
        }
    }

    if pending.needs_abnormal_status_update || pending.needs_short_buff_status_update {
        let now_ms = state.wall_clock.now_ms();
        let (abn_pkt, sb_pkt) = state
            .sessions
            .get(&conn_id)
            .map(|s| {
                (
                    pending.needs_abnormal_status_update.then(|| {
                        super::effects::build_abnormal_status_update_packet(&s.effects, now_ms)
                    }),
                    pending.needs_short_buff_status_update.then(|| {
                        super::effects::build_short_buff_status_update_packet(&s.effects, now_ms)
                    }),
                )
            })
            .unwrap_or((None, None));
        if let Some(pkt) = abn_pkt {
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        }
        if let Some(pkt) = sb_pkt {
            queue_send(&mut state.sessions, conn_id, &pkt, outbound);
        }
    }

    let mut pet_status_emitted = false;
    if let Some(moved) = pending.moved_summon {
        let now_ms = state.wall_clock.now_ms();
        pet_status_emitted = finish_summon_travel(
            state,
            conn_id,
            char_id,
            moved,
            loc_x,
            loc_y,
            loc_z,
            pending.head,
            now_ms,
            outbound,
        );
    }

    if pending.needs_summon_effect_refresh {
        if let Some(summon_id) = state.npc_world.active_summon_for_owner(char_id) {
            let now_ms = state.wall_clock.now_ms();
            let triples = state
                .npc_world
                .npc_effects
                .get(&summon_id)
                .map(|effs| {
                    super::effects::collect_packet_effect_triples(
                        effs,
                        now_ms,
                        true,
                        l2_hot_combat_core::PARTY_PACKET_LIMIT,
                    )
                })
                .unwrap_or_default();
            let spelled = l2_c4_protocol::social_responses::encode_party_spelled(
                1,
                summon_id as i32,
                &triples,
            );
            queue_send(&mut state.sessions, conn_id, &spelled, outbound);
            if !pet_status_emitted {
                if let Some(pet_status) =
                    super::summon::build_pet_status_update_packet(state, summon_id, now_ms)
                {
                    queue_send(&mut state.sessions, conn_id, &pet_status, outbound);
                }
            }
            if let (Some(npc), Some(snap)) = (
                state.npc_world.npcs.get(&summon_id),
                state.hot_world.get_entity(summon_id),
            ) {
                let effs = state
                    .npc_world
                    .npc_effects
                    .get(&summon_id)
                    .map(Vec::as_slice)
                    .unwrap_or(&[]);
                let npc_pkt = build_npc_info_packet_with_effects(
                    npc,
                    &snap,
                    show_monster_level,
                    effs,
                    now_ms,
                );
                broadcast_to_npc_viewers(state, summon_id, None, &npc_pkt, outbound);
            }
        }
    }

    let epoch_now = state.epoch_now_ms().max(0) as u64;
    super::bots::sync_visible_bots(
        world_data,
        store,
        state,
        epoch_now,
        aoi_radius,
        outbound,
    );
    refresh_all_aoi(state, aoi_radius, show_monster_level, outbound);
    super::arena::flush_pending_opponent_char_info(state, conn_id, outbound);
    let now_ms = state.wall_clock.now_ms();
    super::movement::sync_water_state(
        world_data,
        state,
        conn_id,
        loc_x,
        loc_y,
        loc_z,
        now_ms,
        outbound,
    );
    super::movement::sync_environmental_zones(
        world_data,
        store,
        state,
        conn_id,
        loc_x,
        loc_y,
        loc_z,
        now_ms,
        outbound,
    );
    true
}

/// Flushes any pending outbound teleport whose `fallback_deadline_ms` has elapsed
/// so a client that drops `Appearing` (`0x30`) cannot soft-lock in limbo.
#[allow(clippy::too_many_arguments)]
pub(super) fn flush_expired_pending_teleports(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    now_ms: u64,
    aoi_radius: f64,
    show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> usize {
    let mut expired: Vec<u64> = Vec::new();
    for (&conn_id, session) in &state.sessions {
        if session.phase == ConnPhase::InWorld
            && session
                .pending_appear
                .as_ref()
                .is_some_and(|p| now_ms >= p.fallback_deadline_ms)
        {
            expired.push(conn_id);
        }
    }
    let mut flushed = 0usize;
    for conn_id in expired {
        if complete_pending_teleport(
            world_data,
            store,
            state,
            conn_id,
            aoi_radius,
            show_monster_level,
            outbound,
        ) {
            flushed += 1;
        }
    }
    flushed
}

/// Teleports `conn_id` to `(loc_x, loc_y, loc_z, head)` mirroring `Actor/Generics/TeleportTo.js`,
/// `UpdatePosition.js`, and `UpdateEnvironment.js`.
///
/// Handles combat/approach cancellation, `TeleportToLocation` (0x28) to self, origin
/// known-actor/NPC/ground-item/door `DeleteObject`s, summon travel begin, `HotWorldEngine`
/// & `SpatialGrid2D` relocation, and durable `WorldStore::record_location`. Destination
/// `UserInfo`, summon finish, bots, AOI reload, water state, and environmental zones are
/// deferred until `Appearing` (`0x30`) or the fallback timeout.
#[allow(clippy::too_many_arguments)]
pub(super) fn teleport_to(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    loc_x: i32,
    loc_y: i32,
    loc_z: i32,
    head: i32,
    allow_dead: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    teleport_to_with_deps(
        &runtime.world_data,
        &runtime.store,
        state,
        conn_id,
        loc_x,
        loc_y,
        loc_z,
        head,
        allow_dead,
        runtime.opts.aoi_radius,
        runtime.opts.show_monster_level,
        outbound,
    )
}

#[allow(clippy::too_many_arguments)]
pub(super) fn teleport_to_with_deps(
    _world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    loc_x: i32,
    loc_y: i32,
    loc_z: i32,
    head: i32,
    allow_dead: bool,
    _aoi_radius: f64,
    _show_monster_level: bool,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if !coords_within_world_bounds(loc_x, loc_y, loc_z) {
        return false;
    }
    let Some((char_id, is_alive)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        let snap = state.hot_world.get_entity(actor.char_id as u32)?;
        Some((actor.char_id, (snap.flags & FLAG_ALIVE) != 0))
    }) else {
        return false;
    };
    if (!is_alive && !allow_dead) || super::olympiad::is_spectating(state, char_id) {
        return false;
    }

    let entity_id = char_id as u32;
    cancel_player_attack_and_approach(state, conn_id);
    let _ = state.hot_world.stop_movement(entity_id);
    if let Some(snap) = state.hot_world.get_entity(entity_id) {
        let _ = state
            .hot_world
            .set_flags(entity_id, snap.flags & !FLAG_COMBAT & !FLAG_SEATED);
    }

    if let Some(session) = state.sessions.get_mut(&conn_id) {
        session.target_id = None;
        session.pickup_approach = None;
        session.combat.reset();
        session.active_npc_talk = None;
        session.active_npc_shop = None;
        session.active_npc_sell_shop = None;
        session.active_warehouse = None;
        session.active_multisell = None;
        session.viewed_manufacture_crafter = None;
        session.active_merchant_trade = None;
        if let Some(actor) = session.actor.as_mut() {
            actor.head = head;
            actor.seated = false;
        }
    }
    let _ = super::vehicles::on_player_teleported(state, conn_id, outbound);
    super::trade::cancel_active_trade_for_char(state, char_id, outbound);

    begin_outbound_teleport(
        state,
        conn_id,
        char_id,
        loc_x,
        loc_y,
        loc_z,
        head,
        true,
        outbound,
    );

    let _ = state
        .hot_world
        .set_position(entity_id, loc_x as f32, loc_y as f32, loc_z as f32);
    state
        .aoi_grid
        .upsert(entity_id, f64::from(loc_x), f64::from(loc_y));

    if let Ok(mut st) = store.lock() {
        let _ = st.record_location(char_id, loc_x, loc_y, loc_z, head, true);
    }
    state.last_committed_pos.insert(char_id, (loc_x, loc_y, loc_z));

    true
}

/// Handles gatekeeper greetings (`NpcTalk.js` lines 53-81 & 112-119).
/// Returns `true` when `npc_self_id` is handled as a gatekeeper/teleporter.
pub(super) fn on_npc_talk_teleport(
    world_data: &LoadedWorldData,
    _store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    conn_id: u64,
    npc_object_id: u32,
    npc_self_id: u32,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    if let Some(html) = cruma_tower_html(&world_data.teleports, npc_self_id) {
        send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
        return true;
    }
    if let Some(html) = epic_lair_portal_html(npc_self_id) {
        send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
        return true;
    }
    if let Some(html) = seven_signs_dungeon_html(&world_data.teleports, npc_self_id) {
        send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
        return true;
    }
    if gatekeeper_html(&world_data.teleports, npc_self_id).is_some() {
        let has_quest = super::quests::handles_npc(npc_self_id);
        let char_id_opt = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref().map(|a| a.char_id));
        let is_noble = char_id_opt.is_some_and(|cid| super::olympiad::is_noblesse(state, cid));
        let has_normal_access = if normal_alliance_marks(npc_self_id).is_some() {
            char_id_opt.is_some_and(|cid| has_normal_alliance_access(_store, cid, npc_self_id))
        } else {
            true
        };
        let has_friend_access = world_data
            .teleports
            .special_teleporter(npc_self_id, "PositionForFriend")
            .is_some()
            && char_id_opt
                .is_some_and(|cid| has_friend_alliance_mark(_store, cid, npc_self_id));
        if let Some(menu) = gatekeeper_menu(
            &world_data.teleports,
            npc_self_id,
            has_quest,
            is_noble,
            has_normal_access,
            has_friend_access,
        ) {
            send_npc_html(&mut state.sessions, conn_id, npc_object_id, &menu, outbound);
            return true;
        }
    }
    if let Some(lists) = world_data
        .teleports
        .special_teleporters_for_npc(npc_self_id)
        && let Some(first) = lists.iter().find(|l| l.category != "adventurer_agent")
    {
        let has_quest = super::quests::handles_npc(npc_self_id);
        if let Some(html) = special_teleporter_list_html(
            &world_data.teleports,
            npc_self_id,
            &first.list,
            has_quest,
        ) {
            send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
            return true;
        }
    }
    false
}

/// Handles `bypass -h gatekeeper-teleport [destId]` (`GatekeeperTeleport.js`).
pub(super) fn handle_bypass_gatekeeper_teleport(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((char_id, actor_name, head, active_talk)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        Some((
            actor.char_id,
            actor.name.clone(),
            actor.head,
            s.active_npc_talk.clone(),
        ))
    }) else {
        return;
    };

    let Some(talk) = active_talk else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };

    let teleports = &runtime.world_data.teleports;

    let Some(raw_dest) = parts.get(1).copied().filter(|s| !s.is_empty()) else {
        if !has_normal_alliance_access(&runtime.store, char_id, talk.self_id) {
            send_npc_html(
                &mut state.sessions,
                conn_id,
                talk.object_id,
                "<html><body>You must hold a valid alliance mark to use this teleport service.</body></html>",
                outbound,
            );
            return;
        }
        if let Some(html) = gatekeeper_html(teleports, talk.self_id) {
            send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
        }
        return;
    };

    if raw_dest == "noblesse-list" {
        if teleports.town_gatekeeper(talk.self_id).is_none()
            || has_nearby_talk_npc(state, conn_id) != Some((talk.object_id, talk.self_id))
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if !has_normal_alliance_access(&runtime.store, char_id, talk.self_id) {
            send_npc_html(
                &mut state.sessions,
                conn_id,
                talk.object_id,
                "<html><body>You must hold a valid alliance mark to use this teleport service.</body></html>",
                outbound,
            );
            return;
        }
        if !super::olympiad::is_noblesse(state, char_id) {
            send_npc_html(
                &mut state.sessions,
                conn_id,
                talk.object_id,
                "<html><body>Only Noblesse characters may use this teleport service.</body></html>",
                outbound,
            );
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let html = noblesse_teleport_html(teleports, talk.self_id);
        send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
        return;
    }

    if let Some(sub) = raw_dest.strip_prefix("noblesse-") {
        let Some((cat, pay_mode)) = sub.split_once('-') else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        if has_nearby_talk_npc(state, conn_id) != Some((talk.object_id, talk.self_id)) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if !has_normal_alliance_access(&runtime.store, char_id, talk.self_id) {
            send_npc_html(
                &mut state.sessions,
                conn_id,
                talk.object_id,
                "<html><body>You must hold a valid alliance mark to use this teleport service.</body></html>",
                outbound,
            );
            return;
        }
        if !super::olympiad::is_noblesse(state, char_id) {
            send_npc_html(
                &mut state.sessions,
                conn_id,
                talk.object_id,
                "<html><body>Only Noblesse characters may use this teleport service.</body></html>",
                outbound,
            );
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let Some(html) = noblesse_category_html(teleports, talk.self_id, cat, pay_mode) else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
        return;
    }

    if raw_dest == "friend-list" {
        if has_nearby_talk_npc(state, conn_id) != Some((talk.object_id, talk.self_id)) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if !has_friend_alliance_mark(&runtime.store, char_id, talk.self_id) {
            send_npc_html(
                &mut state.sessions,
                conn_id,
                talk.object_id,
                "<html><body>You must hold a valid alliance mark to use this teleport service.</body></html>",
                outbound,
            );
            return;
        }
        let Some(html) =
            special_teleporter_list_html(teleports, talk.self_id, "PositionForFriend", false)
        else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
        return;
    }

    if let Some(rest) = raw_dest.strip_prefix("special-") {
        if has_nearby_talk_npc(state, conn_id) != Some((talk.object_id, talk.self_id)) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if refuse_karma_teleport(state, conn_id, outbound) {
            return;
        }
        let is_alive = state
            .hot_world
            .get_entity(char_id as u32)
            .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0);
        if !is_alive || super::olympiad::is_olympiad_locked(state, char_id) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let Some((list_name, raw_id)) = rest.rsplit_once('-') else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let Some(route_id) = raw_id.parse::<u32>().ok() else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        let Some((def, route)) = teleports.special_route(talk.self_id, list_name, route_id)
        else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        // NA/EN C4 656 Adventurer Guildsmen expose Raid Boss & Quest info only,
        // never PC-Cafe point hunting-zone teleports.
        if def.category == "adventurer_agent" {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if list_name == "PositionForFriend"
            && !has_friend_alliance_mark(&runtime.store, char_id, talk.self_id)
        {
            send_npc_html(
                &mut state.sessions,
                conn_id,
                talk.object_id,
                "<html><body>You must hold a valid alliance mark to use this teleport service.</body></html>",
                outbound,
            );
            return;
        }
        let route = route.clone();
        if !coords_within_world_bounds(route.loc_x, route.loc_y, route.loc_z) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let (charge_item_id, charge_cost, charge_name) = if let Some(iid) = route.item_id {
            let item_name = runtime
                .world_data
                .item_wire
                .get(&iid)
                .map(|w| w.name.clone())
                .unwrap_or_else(|| format!("Item {iid}"));
            (iid, route.item_count, item_name)
        } else {
            (ADENA_ITEM_ID, route.price, "Adena".to_string())
        };
        if charge_cost > 0 {
            let consumed = match runtime.store.lock() {
                Ok(mut st) => st
                    .consume_item_atomic(char_id, charge_item_id, charge_cost)
                    .is_ok(),
                Err(err) => {
                    eprintln!(
                        "l2-server: store lock poisoned while charging special teleport for char {char_id} (npc {}, item {charge_item_id} x{charge_cost}): {err}",
                        talk.self_id
                    );
                    let fail = encode_action_failed();
                    queue_send(&mut state.sessions, conn_id, &fail, outbound);
                    return;
                }
            };
            if !consumed {
                let speak = encode_speak(
                    char_id as i32,
                    0,
                    &actor_name,
                    &format!("You do not have enough {charge_name}."),
                );
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &speak, outbound);
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                false,
                false,
                true,
                outbound,
            );
        }
        if !teleport_to(
            runtime,
            state,
            conn_id,
            route.loc_x,
            route.loc_y,
            route.loc_z,
            head,
            false,
            outbound,
        ) {
            if charge_cost > 0 {
                match runtime.store.lock() {
                    Ok(mut st) => {
                        let refund = crate::persistence::AddItemSpec {
                            self_id: charge_item_id,
                            name: charge_name,
                            amount: charge_cost,
                            enchant: 0,
                            slot: 0,
                            stackable: true,
                        };
                        if let Err(err) = st.add_item(char_id, refund) {
                            eprintln!(
                                "special teleport refund failed for char {char_id} (item {charge_item_id} x{charge_cost}): {err}"
                            );
                        }
                    }
                    Err(err) => {
                        eprintln!(
                            "special teleport refund lock poisoned for char {char_id} (item {charge_item_id} x{charge_cost}): {err}"
                        );
                    }
                }
                refresh_actor_equipment_and_stats(
                    &runtime.world_data,
                    &runtime.store,
                    state,
                    conn_id,
                    false,
                    false,
                    true,
                    outbound,
                );
            }
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        }
        return;
    }

    let noble_charge = resolve_noble_charge(teleports, talk.self_id, raw_dest);
    if raw_dest.starts_with("noble-") && noble_charge.is_none() {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    let lair_entry = teleports
        .grand_boss_lair_by_key(talk.self_id, raw_dest)
        .cloned()
        .or_else(|| baium_lair_entry(talk.self_id, raw_dest));
    let free_lair_entry = free_epic_lair_entry(talk.self_id, raw_dest);
    let exit_cube_dest = epic_exit_cube_dest(talk.self_id, raw_dest);
    let opt_dest = if lair_entry.is_some()
        || free_lair_entry.is_some()
        || exit_cube_dest.is_some()
        || noble_charge.is_some()
    {
        None
    } else {
        let Some(dest) = raw_dest
            .parse::<u32>()
            .ok()
            .and_then(|id| gatekeeper_destination(teleports, talk.self_id, id))
        else {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        };
        Some(dest)
    };

    if has_nearby_talk_npc(state, conn_id) != Some((talk.object_id, talk.self_id)) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    // Free Grand Boss exit cubes (`12324`, `8759`) always allow exiting the lair,
    // even for players with karma.
    if exit_cube_dest.is_none() && refuse_karma_teleport(state, conn_id, outbound) {
        return;
    }

    let is_alive = state
        .hot_world
        .get_entity(char_id as u32)
        .is_some_and(|s| (s.flags & FLAG_ALIVE) != 0);
    if !is_alive || super::olympiad::is_olympiad_locked(state, char_id) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    if let Some(charge) = noble_charge {
        if !has_normal_alliance_access(&runtime.store, char_id, talk.self_id) {
            send_npc_html(
                &mut state.sessions,
                conn_id,
                talk.object_id,
                "<html><body>You must hold a valid alliance mark to use this teleport service.</body></html>",
                outbound,
            );
            return;
        }
        if !super::olympiad::is_noblesse(state, char_id) {
            send_npc_html(
                &mut state.sessions,
                conn_id,
                talk.object_id,
                "<html><body>Only Noblesse characters may use this teleport service.</body></html>",
                outbound,
            );
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if !coords_within_world_bounds(charge.loc_x, charge.loc_y, charge.loc_z) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if charge.cost > 0 {
            let charged = runtime.store.lock().ok().is_some_and(|mut st| {
                st.consume_item_atomic(char_id, charge.item_id, charge.cost)
                    .is_ok()
            });
            if !charged {
                send_npc_html(
                    &mut state.sessions,
                    conn_id,
                    talk.object_id,
                    charge.insufficient_html,
                    outbound,
                );
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                false,
                false,
                true,
                outbound,
            );
        }
        if !teleport_to(
            runtime,
            state,
            conn_id,
            charge.loc_x,
            charge.loc_y,
            charge.loc_z,
            head,
            false,
            outbound,
        ) {
            if charge.cost > 0 {
                match runtime.store.lock() {
                    Ok(mut st) => {
                        let refund = crate::persistence::AddItemSpec {
                            self_id: charge.item_id,
                            name: charge.item_name.to_string(),
                            amount: charge.cost,
                            enchant: 0,
                            slot: 0,
                            stackable: true,
                        };
                        if let Err(err) = st.add_item(char_id, refund) {
                            eprintln!(
                                "noblesse teleport refund failed for char {char_id} ({} x{}): {err}",
                                charge.item_name, charge.cost
                            );
                        }
                    }
                    Err(err) => {
                        eprintln!(
                            "noblesse teleport refund lock poisoned for char {char_id} ({} x{}): {err}",
                            charge.item_name, charge.cost
                        );
                    }
                }
                refresh_actor_equipment_and_stats(
                    &runtime.world_data,
                    &runtime.store,
                    state,
                    conn_id,
                    false,
                    false,
                    true,
                    outbound,
                );
            }
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        }
        return;
    }

    if let Some(entry) = lair_entry {
        if !coords_within_world_bounds(entry.loc_x, entry.loc_y, entry.loc_z)
            || super::olympiad::is_spectating(state, char_id)
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        let has_stone = runtime
            .store
            .lock()
            .ok()
            .and_then(|st| st.character_by_id(char_id))
            .is_some_and(|ch| {
                ch.items
                    .iter()
                    .any(|it| it.self_id == entry.item_id && it.amount >= entry.item_count)
            });
        if !has_stone {
            let html = format!(
                "<html><body>{}:<br>You need a {} to enter {}.</body></html>",
                super::npc_dialog::html_esc(&entry.npc_title),
                super::npc_dialog::html_esc(&entry.item_name),
                super::npc_dialog::html_esc(&entry.lair_name),
            );
            send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
            return;
        }
        if !is_grand_boss_alive(state, entry.boss_id) {
            let html = format!(
                "<html><body>{}:<br>{} is currently slumbering after defeat. You cannot enter {} right now.</body></html>",
                super::npc_dialog::html_esc(&entry.npc_title),
                super::npc_dialog::html_esc(&entry.boss_name),
                super::npc_dialog::html_esc(&entry.lair_name),
            );
            send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
            return;
        }
        let consumed = runtime.store.lock().ok().is_some_and(|mut st| {
            st.consume_item_atomic(char_id, entry.item_id, entry.item_count)
                .is_ok()
        });
        if !consumed {
            let html = format!(
                "<html><body>{}:<br>You need a {} to enter {}.</body></html>",
                super::npc_dialog::html_esc(&entry.npc_title),
                super::npc_dialog::html_esc(&entry.item_name),
                super::npc_dialog::html_esc(&entry.lair_name),
            );
            send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
            return;
        }
        refresh_actor_equipment_and_stats(
            &runtime.world_data,
            &runtime.store,
            state,
            conn_id,
            false,
            false,
            true,
            outbound,
        );
        if !teleport_to(
            runtime,
            state,
            conn_id,
            entry.loc_x,
            entry.loc_y,
            entry.loc_z,
            head,
            false,
            outbound,
        ) {
            match runtime.store.lock() {
                Ok(mut st) => {
                    let refund = crate::persistence::AddItemSpec {
                        self_id: entry.item_id,
                        name: entry.item_name.clone(),
                        amount: entry.item_count,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    };
                    if let Err(err) = st.add_item(char_id, refund) {
                        eprintln!(
                            "grand boss lair teleport refund failed for char {char_id} ({}): {err}",
                            entry.item_name
                        );
                    }
                }
                Err(err) => {
                    eprintln!(
                        "grand boss lair teleport refund lock poisoned for char {char_id} ({}): {err}",
                        entry.item_name
                    );
                }
            }
            refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                false,
                false,
                true,
                outbound,
            );
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        }
        return;
    }

    if let Some(entry) = free_lair_entry {
        if !coords_within_world_bounds(entry.loc_x, entry.loc_y, entry.loc_z)
            || super::olympiad::is_spectating(state, char_id)
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if !is_grand_boss_alive(state, entry.boss_id) {
            let html = format!(
                "<html><body>{}:<br>{} is currently slumbering after defeat. You cannot enter {} right now.</body></html>",
                super::npc_dialog::html_esc(entry.npc_title),
                super::npc_dialog::html_esc(entry.boss_name),
                super::npc_dialog::html_esc(entry.lair_name),
            );
            send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
            return;
        }
        if !teleport_to(
            runtime,
            state,
            conn_id,
            entry.loc_x,
            entry.loc_y,
            entry.loc_z,
            head,
            false,
            outbound,
        ) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        }
        return;
    }

    if let Some((lx, ly, lz)) = exit_cube_dest {
        if !coords_within_world_bounds(lx, ly, lz)
            || super::olympiad::is_spectating(state, char_id)
        {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        if !teleport_to(runtime, state, conn_id, lx, ly, lz, head, false, outbound) {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        }
        return;
    }

    let Some(dest) = opt_dest else {
        return;
    };

    if !has_normal_alliance_access(&runtime.store, char_id, talk.self_id) {
        send_npc_html(
            &mut state.sessions,
            conn_id,
            talk.object_id,
            "<html><body>You must hold a valid alliance mark to use this teleport service.</body></html>",
            outbound,
        );
        return;
    }

    if super::siege::transport::blocked(state, talk.self_id, dest, None)
        || !coords_within_world_bounds(dest.loc_x, dest.loc_y, dest.loc_z)
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    if dest.price > 0 {
        let charged = {
            let Ok(mut st) = runtime.store.lock() else {
                return;
            };
            let Some(ch) = st.character_by_id(char_id) else {
                return;
            };
            let adena_item = ch
                .items
                .iter()
                .find(|it| it.self_id == ADENA_ITEM_ID && !it.equipped && it.amount >= dest.price);
            let Some(adena) = adena_item else {
                drop(st);
                let speak = encode_speak(char_id as i32, 0, &actor_name, "You do not have enough Adena.");
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &speak, outbound);
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            st.consume_item(char_id, adena.id, dest.price, true).is_ok()
        };
        if !charged {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
            return;
        }
        refresh_actor_equipment_and_stats(
            &runtime.world_data,
            &runtime.store,
            state,
            conn_id,
            false,
            false,
            true,
            outbound,
        );
    }

    if !teleport_to(
        runtime,
        state,
        conn_id,
        dest.loc_x,
        dest.loc_y,
        dest.loc_z,
        head,
        false,
        outbound,
    ) {
        if dest.price > 0 {
            match runtime.store.lock() {
                Ok(mut st) => {
                    let refund = crate::persistence::AddItemSpec {
                        self_id: ADENA_ITEM_ID,
                        name: "Adena".to_string(),
                        amount: dest.price,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    };
                    if let Err(err) = st.add_item(char_id, refund) {
                        eprintln!("gatekeeper teleport refund failed for char {char_id} ({} adena): {err}", dest.price);
                    }
                }
                Err(err) => {
                    eprintln!("gatekeeper teleport refund lock poisoned for char {char_id} ({} adena): {err}", dest.price);
                }
            }
            refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                false,
                false,
                true,
                outbound,
            );
        }
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
    }
}

/// Handles `bypass -h gatekeeper-quest` (`GatekeeperQuest.js`).
pub(super) fn handle_bypass_gatekeeper_quest(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    _parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some(talk) = state
        .sessions
        .get(&conn_id)
        .filter(|s| s.phase == ConnPhase::InWorld && s.actor.is_some())
        .and_then(|s| s.active_npc_talk.clone())
    else {
        return;
    };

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
        "<html><body>There are no quests available.</body></html>",
        outbound,
    );
}

fn diamond_exchange_html(
    world_data: &LoadedWorldData,
    notice: &str,
) -> String {
    let mut body = String::new();
    if !notice.is_empty() {
        body.push_str(&format!("{}<br><br>", super::npc_dialog::html_esc(notice)));
    }
    body.push_str("Dimensional Diamond Exchange:<br>");
    if world_data.diamond_exchanges.recipes.is_empty() {
        body.push_str("No exchanges are currently available.<br>");
    } else {
        for recipe in &world_data.diamond_exchanges.recipes {
            let fallback = format!("Item #{}", recipe.item_id);
            let name = world_data
                .item_wire
                .get(&recipe.item_id)
                .map(|w| w.name.as_str())
                .unwrap_or(&fallback);
            body.push_str(&format!(
                r#"<a action="bypass -h diamond-exchange {}">{} ({} Dimensional Diamonds)</a><br1>"#,
                recipe.item_id,
                super::npc_dialog::html_esc(name),
                recipe.cost
            ));
        }
    }
    format!("<html><body>{body}</body></html>")
}

/// Handles `bypass -h diamond-exchange [itemId]` (Gatekeeper Dimensional Diamond -> SoE exchange).
pub(super) fn handle_bypass_diamond_exchange(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    const DIMENSIONAL_DIAMOND_ID: u32 = 7562;

    let Some((char_id, expand_inv_level, max_load, busy, talk)) =
        state.sessions.get(&conn_id).and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = s.actor.as_ref()?;
            let talk = s.active_npc_talk.clone()?;
            let busy = actor.private_store_type != 0
                || s.active_trade.is_some()
                || s.active_merchant_trade.is_some()
                || s.active_enchant_item.is_some();
            Some((
                actor.char_id,
                actor.expand_inventory_level,
                actor.max_load,
                busy,
                talk,
            ))
        })
    else {
        return;
    };

    if !DIAMOND_EXCHANGE_NPCS.contains(&talk.self_id)
        || !runtime
            .world_data
            .diamond_exchanges
            .npcs
            .contains(&talk.self_id)
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    let near_npc = has_nearby_talk_npc(state, conn_id).is_some();
    if !near_npc {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    if refuse_karma_teleport(state, conn_id, outbound) {
        return;
    }

    let Some(raw_item_id) = parts.get(1).copied().filter(|s| !s.is_empty()) else {
        let html = diamond_exchange_html(&runtime.world_data, "");
        send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
        return;
    };

    let Ok(reward_id) = raw_item_id.parse::<u32>() else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let recipe = runtime
        .world_data
        .diamond_exchanges
        .recipes
        .iter()
        .find(|r| r.item_id == reward_id)
        .copied();
    let (cost, recipe_exists) = match recipe {
        Some(r) => (r.cost, true),
        None => (0, false),
    };

    let wire = runtime.world_data.item_wire.get(&reward_id);
    let reward_stackable = wire.is_some_and(|w| w.stackable);
    let reward_mass = wire
        .map(|w| if w.mass.is_finite() && w.mass > 0.0 { w.mass } else { 0.0 })
        .unwrap_or(0.0);
    let reward_name = wire
        .map(|w| w.name.clone())
        .unwrap_or_else(|| format!("Item #{reward_id}"));

    let (diamonds_held, free_slot, stack_ok, current_load) = {
        let Ok(st) = runtime.store.lock() else {
            return;
        };
        let Some(ch) = st.character_by_id(char_id) else {
            return;
        };
        let diamonds_held = ch
            .items
            .iter()
            .filter(|it| it.self_id == DIMENSIONAL_DIAMOND_ID && !it.equipped && it.amount > 0)
            .map(|it| it.amount)
            .fold(0i64, i64::saturating_add);
        let slot_limit = inventory_limit(ch.race, expand_inv_level).max(0) as usize;
        let mut current_load = 0.0f64;
        let mut slot_rows = Vec::with_capacity(ch.items.len());
        let mut existing_reward_stack: Option<i64> = None;
        for it in &ch.items {
            if it.amount <= 0 {
                continue;
            }
            let w = runtime.world_data.item_wire.get(&it.self_id);
            let stackable = w.is_some_and(|m| m.stackable);
            if let Some(m) = w {
                if m.mass.is_finite() && m.mass > 0.0 {
                    current_load += (it.amount as f64) * m.mass;
                }
            }
            if reward_stackable && it.self_id == reward_id && it.enchant == 0 {
                existing_reward_stack = Some(
                    existing_reward_stack
                        .unwrap_or(0)
                        .saturating_add(it.amount),
                );
            }
            slot_rows.push(l2_items_core::shop_rules::InventorySlotItem {
                self_id: it.self_id,
                stackable,
                amount: it.amount,
                equipped: it.equipped,
            });
        }
        let summary = l2_items_core::shop_rules::account_inventory_slots(&slot_rows);
        let used_slots = summary
            .stack_kinds
            .saturating_add(summary.non_stack_slots);
        let free_slot = existing_reward_stack.is_some() || used_slots < slot_limit;
        let stack_ok = existing_reward_stack
            .is_none_or(|cur| cur.checked_add(1).is_some_and(|total| total <= i64::from(i32::MAX)));
        (
            diamonds_held,
            free_slot,
            stack_ok,
            current_load.ceil().max(0.0) as i64,
        )
    };

    let delta_mass = reward_mass.ceil().max(0.0) as i64;
    let max_load_i64 = if max_load.is_finite() && max_load > 0.0 {
        max_load.floor() as i64
    } else {
        i64::MAX
    };
    let in_catalog = runtime
        .world_data
        .diamond_exchanges
        .npcs
        .contains(&talk.self_id);
    let outcome = l2_siege_core::seven_signs::check_diamond_exchange(
        near_npc,
        in_catalog,
        busy,
        diamonds_held,
        cost,
        recipe_exists,
        reward_stackable && stack_ok,
        free_slot,
        current_load,
        delta_mass,
        max_load_i64,
    );
    if !outcome.ok || !stack_ok || !free_slot {
        let notice = if !recipe_exists {
            "Unknown exchange item."
        } else if diamonds_held < cost {
            "You do not have enough Dimensional Diamonds."
        } else if !free_slot {
            "Your inventory is full."
        } else {
            "You cannot complete that exchange right now."
        };
        let html = diamond_exchange_html(&runtime.world_data, notice);
        send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
        return;
    }

    let give_spec = crate::persistence::AddItemSpec {
        self_id: reward_id,
        name: reward_name.clone(),
        amount: outcome.scrolls_after,
        enchant: 0,
        slot: 0,
        stackable: reward_stackable,
    };
    let committed = runtime
        .store
        .lock()
        .ok()
        .and_then(|mut st| {
            st.exchange_items(
                char_id,
                &[(DIMENSIONAL_DIAMOND_ID, cost)],
                &[give_spec],
            )
            .ok()
        })
        .is_some();
    if !committed {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    refresh_actor_equipment_and_stats(
        &runtime.world_data,
        &runtime.store,
        state,
        conn_id,
        false,
        false,
        true,
        outbound,
    );
    let html = diamond_exchange_html(
        &runtime.world_data,
        &format!("Exchanged {cost} Dimensional Diamonds for 1 {reward_name}."),
    );
    send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
}

/// Handles `bypass -h cruma-tower-teleport [routeId]` (`CrumaTowerTeleport.js`).
pub(super) fn handle_bypass_cruma_tower_teleport(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((head, active_talk)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        Some((actor.head, s.active_npc_talk.clone()))
    }) else {
        return;
    };

    let Some(talk) = active_talk else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };

    let Some(raw_route) = parts.get(1).copied().filter(|s| !s.is_empty()) else {
        if let Some(html) = cruma_tower_html(&runtime.world_data.teleports, talk.self_id) {
            send_npc_html(&mut state.sessions, conn_id, talk.object_id, &html, outbound);
        }
        return;
    };

    let Some(dest) = raw_route
        .parse::<u32>()
        .ok()
        .and_then(|id| cruma_tower_destination(&runtime.world_data.teleports, talk.self_id, id))
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };

    if state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .is_some_and(|a| {
            super::olympiad::is_in_active_olympiad_match(state, a.char_id)
                || super::olympiad::is_spectating(state, a.char_id)
        })
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    if refuse_karma_teleport(state, conn_id, outbound) {
        return;
    }

    if !teleport_to(
        runtime,
        state,
        conn_id,
        dest.loc_x,
        dest.loc_y,
        dest.loc_z,
        head,
        false,
        outbound,
    ) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
    }
}

/// Handles `bypass -h seven-signs-dungeon-teleport` (`SevenSignsDungeonTeleport.js`).
pub(super) fn handle_bypass_seven_signs_dungeon_teleport(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    _parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((head, busy, talk)) = state.sessions.get(&conn_id).and_then(|s| {
        if s.phase != ConnPhase::InWorld {
            return None;
        }
        let actor = s.actor.as_ref()?;
        let busy = actor.private_store_type != 0
            || s.active_merchant_trade.is_some()
            || s.active_enchant_item.is_some()
            || super::olympiad::is_olympiad_locked(state, actor.char_id);
        Some((actor.head, busy, s.active_npc_talk.clone()))
    }) else {
        return;
    };

    let Some(ep) = talk
        .as_ref()
        .and_then(|t| runtime.world_data.teleports.ziggurat(t.self_id))
    else {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    };
    let dest = GatekeeperDestination {
        loc_x: ep.loc_x,
        loc_y: ep.loc_y,
        loc_z: ep.loc_z,
        price: 0,
    };

    if busy || has_nearby_talk_npc(state, conn_id).is_none() {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    // Canonical C4 Seven Signs dungeon gating (`SevenSignsDungeonTeleport.js` +
    // `l2_siege_core::seven_signs::check_dungeon_access`): outside Ziggurat entries
    // require matching registration & seal ownership when `restrict_dungeons` is enabled.
    // Inside exit Ziggurats (`ep.outside == false`) always allow leaving.
    let ssq_cfg = state.sim.config.seven_signs.clone();
    if ep.outside && ssq_cfg.enabled && ssq_cfg.restrict_dungeons {
        let now = state.epoch_now_ms();
        state.sim.seven_signs.hydrate_from_store(&runtime.store);
        state
            .sim
            .seven_signs
            .initialize_and_persist(&ssq_cfg, now, &runtime.store);
        let actor_id = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref())
            .map_or(0, |a| a.char_id);
        let player_side = state
            .sim
            .seven_signs
            .players
            .get(&actor_id)
            .map_or(0, |p| p.side);
        let (accessible, _) = l2_siege_core::seven_signs::check_dungeon_access(
            state.sim.seven_signs.period,
            state.sim.seven_signs.winner,
            state.sim.seven_signs.owners,
            player_side,
            ep.seal,
        );
        if !accessible {
            let talk_obj_id = talk.as_ref().map_or(0, |t| t.object_id);
            send_npc_html(
                &mut state.sessions,
                conn_id,
                talk_obj_id,
                "<html><body>Gatekeeper Ziggurat:<br>You cannot use this gate. Check your Seven Signs registration and seal ownership.</body></html>",
                outbound,
            );
            return;
        }
    }

    if state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref())
        .is_some_and(|a| {
            super::olympiad::is_in_active_olympiad_match(state, a.char_id)
                || super::olympiad::is_spectating(state, a.char_id)
        })
    {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }

    if refuse_karma_teleport(state, conn_id, outbound) {
        return;
    }

    if !teleport_to(
        runtime,
        state,
        conn_id,
        dest.loc_x,
        dest.loc_y,
        dest.loc_z,
        head,
        false,
        outbound,
    ) {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use l2_c4_protocol::PacketReader;

    static TEST_TEMP_SEQ: AtomicU64 = AtomicU64::new(1);

    #[test]
    fn tiramisa_elven_ruins_exit_teleport_is_free() {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load data");
        let tp = &world_data.teleports;

        // Positive control: Siff (7427) outside Elven Ruins keeps his free inward route.
        let inward = gatekeeper_destination(tp, 7427, 30).expect("Siff inward teleport");
        assert_eq!(inward.price, 0);
        assert!(gatekeeper_html(tp, 7427).unwrap().contains("Teleport into the ruins"));

        // C4: Tiramisa (7429) inside Elven Ruins provides a free exit near Siff.
        let exit = gatekeeper_destination(tp, 7429, 1003).expect("Tiramisa exit teleport");
        assert_eq!((exit.loc_x, exit.loc_y, exit.loc_z), (-113329, 235327, -3653));
        assert_eq!(exit.price, 0);
        let html = gatekeeper_html(tp, 7429).expect("Tiramisa gatekeeper menu");
        assert!(html.contains("gatekeeper-teleport 1003"));
        assert!(html.contains("Exit the ruins"));
        assert!(!html.contains("Adena"), "free exit must not show a price");
        // Negative control: Tiramisa has no paid long-distance destination.
        assert!(gatekeeper_destination(tp, 7429, 30).is_none());
    }

    #[test]
    fn data_driven_per_npc_pricing_and_outpost_gatekeepers() {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = LoadedWorldData::load_from_dir(&data_dir).expect("load data");
        let tp = &world_data.teleports;

        // Per-NPC pricing diverges cleanly on shared legacy destination ID 43 (Oren).
        assert_eq!(gatekeeper_destination(tp, 7727, 43).unwrap().price, 4400);
        assert_eq!(gatekeeper_destination(tp, 7836, 43).unwrap().price, 7300);
        assert_eq!(gatekeeper_destination(tp, 7836, 47).unwrap().price, 5300);
        assert_eq!(gatekeeper_destination(tp, 7836, 49).unwrap().price, 4100);
        assert_eq!(gatekeeper_destination(tp, 7878, 59).unwrap().price, 6300);
        assert_eq!(gatekeeper_destination(tp, 7878, 65).unwrap().price, 6500);
        assert_eq!(gatekeeper_destination(tp, 7878, 70).unwrap().price, 8500);

        // Non-C4 extra routes removed cleanly.
        assert!(gatekeeper_destination(tp, 7836, 46).is_none());
        assert!(gatekeeper_destination(tp, 7836, 25).is_none());
        assert!(gatekeeper_destination(tp, 7878, 9).is_none());

        // Ivory Tower gatekeepers include free 1st floor shopping area + Verona leave-tower routes.
        for tower_npc in [7716, 7719, 7722, 7727] {
            let html = gatekeeper_html(tp, tower_npc).unwrap();
            assert!(html.contains("1st Floor Underground Shopping Area"));
        }
        assert!(gatekeeper_html(tp, 7727).unwrap().contains("Hunter Village - 8200 Adena"));
        assert!(gatekeeper_html(tp, 7727).unwrap().contains("Aden Castle Town - 12000 Adena"));

        // Ketra (8376) and Varka (8383) outpost gatekeepers.
        let kurfa_html = gatekeeper_html(tp, 8376).unwrap();
        assert!(kurfa_html.contains("Goddard Castle Town - 4900 Adena"));
        assert!(kurfa_html.contains("Rune Castle Town - 22000 Adena"));
        let teranu_html = gatekeeper_html(tp, 8383).unwrap();
        assert!(teranu_html.contains("Goddard Castle Town - 8000 Adena"));
        assert!(teranu_html.contains("Rune Castle Town - 12000 Adena"));
    }

    #[test]
    fn noblesse_category_lists_charge_pass_or_adena_and_guard_access() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let clarissa = spawn_npc_in_world(&runtime.world_data, &mut state, 7080, 83396, 147904, -3404);
        let char_id = add_player_in_world(&runtime, &mut state, 1, "headless_1", "NobleTp", 83400, 147904, -3404, 1500);

        let mut talk_out = Vec::new();
        super::super::npc_dialog::on_npc_talk(&runtime.world_data, &runtime.store, &mut state, 1, clarissa, &mut talk_out);

        // Negative control: non-noble refused for noblesse-list, category list, and direct bypass.
        for bypass in [
            "gatekeeper-teleport noblesse-list",
            "gatekeeper-teleport noblesse-town-pass",
            "gatekeeper-teleport noble-pass-town-1",
            "gatekeeper-teleport noble-adena-town-1",
        ] {
            let mut out = Vec::new();
            runtime.on_html_link(&mut state, 1, bypass, &mut out);
            let pkts = packets_for(&out, 1);
            assert!(pkts.iter().any(|p| p[0] == 0x25), "non-noble must fail on {bypass}");
            assert!(pkts.iter().all(|p| p[0] != 0x28), "non-noble must not teleport on {bypass}");
        }

        // Grant Noblesse status.
        state.sim.olympiad.noblesse_chars.insert(char_id);
        let mut list_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport noblesse-list", &mut list_out);
        let (_, list_html) = decode_npc_html(&packets_for(&list_out, 1)[0]);
        assert!(list_html.contains("noble-1"));
        assert!(list_html.contains("noble-2"));
        assert!(list_html.contains("noblesse-town-pass"));
        assert!(list_html.contains("noblesse-field-adena"));
        assert!(list_html.contains("noblesse-ssq-pass"));

        // Category HTML renders exact Gate Pass and Adena options.
        let mut town_pass_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport noblesse-town-pass", &mut town_pass_out);
        let (_, tp_html) = decode_npc_html(&packets_for(&town_pass_out, 1)[0]);
        assert!(tp_html.contains("noble-pass-town-1"));
        assert!(tp_html.contains("1 Noblesse Gate Pass"));

        // Negative control: noble without Gate Pass (6651) cannot use pass route.
        let mut nopass_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport noble-pass-town-1", &mut nopass_out);
        assert!(packets_for(&nopass_out, 1).iter().any(|p| p[0] == 0x25));
        assert!(packets_for(&nopass_out, 1).iter().all(|p| p[0] != 0x28));

        // Positive control: Adena route consumes exactly 1000 Adena (1500 -> 500) and teleports.
        let mut adena_tp_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport noble-adena-town-1", &mut adena_tp_out);
        assert!(packets_for(&adena_tp_out, 1).iter().any(|p| p[0] == 0x28));
        let adena_after = runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .filter(|i| i.self_id == ADENA_ITEM_ID)
            .map(|i| i.amount)
            .sum::<i64>();
        assert_eq!(adena_after, 500);

        // Negative control: 500 Adena remaining cannot afford another 1000-Adena trip.
        let _ = state.hot_world.set_position(char_id as u32, 83400.0, 147904.0, -3404.0);
        let mut talk_out2 = Vec::new();
        super::super::npc_dialog::on_npc_talk(&runtime.world_data, &runtime.store, &mut state, 1, clarissa, &mut talk_out2);
        let mut poor_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport noble-adena-town-1", &mut poor_out);
        assert!(packets_for(&poor_out, 1).iter().any(|p| p[0] == 0x25));
        assert!(packets_for(&poor_out, 1).iter().all(|p| p[0] != 0x28));

        // Positive control: Gate Pass route consumes 1 pass (6651: 2 -> 1) and teleports.
        runtime
            .store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                crate::persistence::AddItemSpec {
                    self_id: 6651,
                    name: "Noblesse Gate Pass".to_string(),
                    amount: 2,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        let mut pass_tp_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport noble-pass-town-1", &mut pass_tp_out);
        assert!(packets_for(&pass_tp_out, 1).iter().any(|p| p[0] == 0x28));
        let pass_after = runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .filter(|i| i.self_id == 6651)
            .map(|i| i.amount)
            .sum::<i64>();
        assert_eq!(pass_after, 1);
    }

    pub(in crate::game_server) struct LocalTempDir {
        path: PathBuf,
    }

    impl LocalTempDir {
        fn new(tag: &str) -> Self {
            let seq = TEST_TEMP_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "l2_teleport_test_{tag}_{}_{}",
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

    pub(in crate::game_server) fn spawn_npc_in_world(
        world_data: &LoadedWorldData,
        state: &mut WorldState,
        self_id: u32,
        x: i32,
        y: i32,
        z: i32,
    ) -> u32 {
        let tmpl = Arc::clone(world_data.npc_templates.get(&self_id).expect("npc template"));
        let npc_id = state.npc_world.allocate_id();
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: npc_id,
            flags: l2_hot_world_core::FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: tmpl.max_hp as f32,
            max_hp: tmpl.max_hp as f32,
            mp: tmpl.max_mp as f32,
            max_mp: tmpl.max_mp as f32,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 1.0,
            mp_regen: 1.0,
            cp_regen: 0.0,
            x: x as f32,
            y: y as f32,
            z: z as f32,
            move_speed: tmpl.run_spd as f32,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state.aoi_grid.upsert(npc_id, f64::from(x), f64::from(y));
        #[cfg(feature = "bots")]
        state.npc_world.index_clan_quest_source(self_id, npc_id);
        state.npc_world.npcs.insert(
            npc_id,
            NpcInstance {
                id: npc_id,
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
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );
        npc_id
    }

    pub(in crate::game_server) fn add_player_in_world(
        runtime: &GameRuntime,
        state: &mut WorldState,
        conn_id: u64,
        account: &str,
        name: &str,
        x: i32,
        y: i32,
        z: i32,
        adena: i64,
    ) -> i64 {
        {
            let mut st = runtime.store.lock().unwrap();
            st.ensure_account(account, "test").unwrap();
        }
        let char_id = {
            let mut st = runtime.store.lock().unwrap();
            let ch = st
                .create_character(NewCharacterSpec {
                    username: account.to_string(),
                    name: name.to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level: 10,
                    hp: 200.0,
                    max_hp: 200.0,
                    mp: 100.0,
                    max_mp: 100.0,
                    cp: 60.0,
                    max_cp: 60.0,
                    loc_x: x,
                    loc_y: y,
                    loc_z: z,
                    starter_items: vec![],
                    starter_skills: vec![],
                    starter_shortcuts: vec![],
                })
                .unwrap();
            if adena > 0 {
                st.add_item(
                    ch.id,
                    crate::persistence::AddItemSpec {
                        self_id: ADENA_ITEM_ID,
                        name: "Adena".to_string(),
                        amount: adena,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
            }
            ch.id
        };

        let (_, view) = {
            let st = runtime.store.lock().unwrap();
            let ch = st.character_by_id(char_id).unwrap();
            packets::build_user_info_and_view_with_stats(&ch, &runtime.world_data, 0, true)
        };
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: char_id as u32,
            flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
            hp: 200.0,
            max_hp: 200.0,
            mp: 100.0,
            max_mp: 100.0,
            cp: 60.0,
            max_cp: 60.0,
            hp_regen: 2.0,
            mp_regen: 1.0,
            cp_regen: 1.0,
            x: x as f32,
            y: y as f32,
            z: z as f32,
            move_speed: view.run_speed as f32,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        });
        state
            .aoi_grid
            .upsert(char_id as u32, f64::from(x), f64::from(y));
        state.char_to_conn.insert(char_id, conn_id);
        let mut sess = ConnSession::new([0u8; 8]);
        sess.phase = ConnPhase::InWorld;
        sess.username = Some(account.to_string());
        sess.selected_char_id = Some(char_id);
        sess.actor = Some(view);
        state.sessions.insert(conn_id, sess);
        char_id
    }

    pub(in crate::game_server) fn setup_runtime() -> (LocalTempDir, GameRuntime) {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let temp = LocalTempDir::new("tp");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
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
            perf: Default::default(),
        };
        (temp, runtime)
    }

    fn packets_for(outbound: &[OutboundCmd], target_conn: u64) -> Vec<Vec<u8>> {
        outbound
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(cid, frame) if *cid == target_conn => {
                    unframe_body(frame).ok().map(|b| b.to_vec())
                }
                _ => None,
            })
            .collect()
    }

    fn decode_npc_html(body: &[u8]) -> (i32, String) {
        assert_eq!(body[0], 0x0f);
        let mut r = PacketReader::new(body);
        (r.read_d().unwrap(), r.read_s().unwrap())
    }

    #[test]
    fn gatekeeper_talk_html_paid_teleport_and_aoi_reset_match_js() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();

        // Spawn Roxxy (7006) in Talking Island and Lector (7001) at Gludin destination (-80826, 149775, -3043).
        let roxxy_id = spawn_npc_in_world(&runtime.world_data, &mut state, 7006, -84169, 244693, -3729);
        let dest_npc = spawn_npc_in_world(&runtime.world_data, &mut state, 7001, -80826, 149775, -3043);
        let p1 = add_player_in_world(&runtime, &mut state, 1, "headless_1", "TpHero1", -84150, 244693, -3729, 20_000);
        let p2 = add_player_in_world(&runtime, &mut state, 2, "headless_2", "TpWatch2", -84120, 244693, -3729, 0);
        let p3 = add_player_in_world(&runtime, &mut state, 3, "headless_3", "TpDest3", -80800, 149775, -3043, 0);

        let mut init_out = Vec::new();
        refresh_all_aoi(
            &mut state,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut init_out,
        );
        assert!(state.sessions[&1].known_actors.contains(&p2));
        assert!(state.sessions[&2].known_actors.contains(&p1));
        assert!(!state.sessions[&1].known_actors.contains(&p3));
        assert!(state.sessions[&1].known_npcs.contains(&roxxy_id));

        // 1. Talk to Roxxy -> gatekeeper menu HTML with Dimensional Diamonds link.
        let mut talk_out = Vec::new();
        super::super::npc_dialog::on_npc_talk(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            roxxy_id,
            &mut talk_out,
        );
        let pkts = packets_for(&talk_out, 1);
        assert_eq!(pkts.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x0f, 0x25]);
        let (_, menu_html) = decode_npc_html(&pkts[0]);
        assert!(menu_html.contains("bypass -h gatekeeper-teleport"));
        assert!(menu_html.contains("bypass -h diamond-exchange"));

        // 2. Open destination list.
        let mut list_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport", &mut list_out);
        let (_, list_html) = decode_npc_html(&packets_for(&list_out, 1)[0]);
        assert!(list_html.contains(r#"bypass -h gatekeeper-teleport 15" msg="811;The Village of Gludin">The Village of Gludin - 18000 Adena</a>"#));

        // 3. Forged destination ID belonging to another gatekeeper (e.g. 59 Giran) is rejected.
        let mut forged_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport 59", &mut forged_out);
        assert_eq!(packets_for(&forged_out, 1).iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x25]);

        // 4. Valid destination 15 (Gludin, 18000 Adena): deducts Adena, broadcasts 0x28, resets AOI, saves DB loc.
        state.sessions.get_mut(&1).unwrap().target_id = Some(roxxy_id as i32);
        let mut tp_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport 15", &mut tp_out);

        let p1_pkts = packets_for(&tp_out, 1);
        let p2_pkts = packets_for(&tp_out, 2);
        let p3_pkts = packets_for(&tp_out, 3);
        assert!(p1_pkts.iter().any(|p| p[0] == 0x28), "player receives TeleportToLocation 0x28");
        assert!(!p1_pkts.iter().any(|p| p[0] == 0x04), "destination UserInfo 0x04 must wait for Appearing 0x30");
        assert!(p1_pkts.iter().any(|p| p[0] == 0x1b), "player receives ItemsList 0x1b after Adena spend");
        assert!(p1_pkts.iter().any(|p| p[0] == 0x12), "player receives DeleteObject 0x12 for origin actors/npcs");
        assert!(!p2_pkts.iter().any(|p| p[0] == 0x28), "origin viewer must not receive TeleportToLocation 0x28");
        assert!(p2_pkts.iter().any(|p| p[0] == 0x12), "origin viewer receives DeleteObject 0x12");
        assert!(!p3_pkts.iter().any(|p| p[0] == 0x03), "destination player must not receive CharInfo 0x03 before Appearing 0x30");

        let mut app_out = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app_out);
        let p1_app = packets_for(&app_out, 1);
        let p3_app = packets_for(&app_out, 3);
        assert!(p1_app.iter().any(|p| p[0] == 0x04), "player receives UserInfo 0x04 after Appearing 0x30");
        assert!(p3_app.iter().any(|p| p[0] == 0x03), "destination player receives CharInfo 0x03 after Appearing 0x30");

        assert!(state.sessions[&1].target_id.is_none());
        assert!(state.sessions[&1].known_actors.contains(&p3));
        assert!(!state.sessions[&1].known_actors.contains(&p2));
        assert!(!state.sessions[&2].known_actors.contains(&p1));
        assert!(state.sessions[&1].known_npcs.contains(&dest_npc));
        assert!(!state.sessions[&1].known_npcs.contains(&roxxy_id));

        let st = runtime.store.lock().unwrap();
        let ch = st.character_by_id(p1).unwrap();
        assert_eq!((ch.loc_x, ch.loc_y, ch.loc_z), (-80826, 149775, -3043));
        let adena = ch.items.iter().find(|i| i.self_id == ADENA_ITEM_ID).unwrap().amount;
        assert_eq!(adena, 2000);
    }

    #[test]
    fn gatekeeper_refuses_karma_and_insufficient_adena() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let roxxy_id = spawn_npc_in_world(&runtime.world_data, &mut state, 7006, -84169, 244693, -3729);
        let _p1 = add_player_in_world(&runtime, &mut state, 1, "headless_1", "TpPoor1", -84150, 244693, -3729, 100);

        let mut talk_out = Vec::new();
        super::super::npc_dialog::on_npc_talk(&runtime.world_data, &runtime.store, &mut state, 1, roxxy_id, &mut talk_out);

        // Poor player cannot afford 18000 Adena.
        let mut poor_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport 15", &mut poor_out);
        let pkts = packets_for(&poor_out, 1);
        assert_eq!(pkts.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x4a, 0x25]);

        // Karma player is refused even before Adena check.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 240;
        let mut karma_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport 15", &mut karma_out);
        let kpkts = packets_for(&karma_out, 1);
        assert_eq!(kpkts.iter().map(|p| p[0]).collect::<Vec<_>>(), vec![0x4a, 0x25]);
    }

    #[test]
    fn cruma_ziggurat_and_late_town_gatekeepers_work_end_to_end() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();

        let mozella = spawn_npc_in_world(&runtime.world_data, &mut state, 7483, 17192, 114178, -3439);
        let ziggurat = spawn_npc_in_world(&runtime.world_data, &mut state, 8095, -41564, 209356, -5088);
        let tatiana = spawn_npc_in_world(&runtime.world_data, &mut state, 8275, 147966, -55228, -2728);
        let p1 = add_player_in_world(&runtime, &mut state, 1, "headless_1", "TpCruma", 17192, 114178, -3439, 50_000);

        // Cruma Tower talk -> teleport to 1st floor (21).
        let mut out = Vec::new();
        super::super::npc_dialog::on_npc_talk(&runtime.world_data, &runtime.store, &mut state, 1, mozella, &mut out);
        let (_, html) = decode_npc_html(&packets_for(&out, 1)[0]);
        assert!(html.contains("bypass -h cruma-tower-teleport 21"));

        let mut tp_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "cruma-tower-teleport 21", &mut tp_out);
        assert!(packets_for(&tp_out, 1).iter().any(|p| p[0] == 0x28));
        let snap = state.hot_world.get_entity(p1 as u32).unwrap();
        assert_eq!((snap.x as i32, snap.y as i32, snap.z as i32), (17724, 114004, -11672));

        // Move beside Ziggurat 8095 with Seven Signs dungeon restriction enabled ->
        // unregistered player is refused (negative control).
        state.sim.config.seven_signs.enabled = true;
        state.sim.config.seven_signs.restrict_dungeons = true;
        let _ = state.hot_world.set_position(p1 as u32, -41564.0, 209356.0, -5088.0);
        let mut z_talk = Vec::new();
        super::super::npc_dialog::on_npc_talk(&runtime.world_data, &runtime.store, &mut state, 1, ziggurat, &mut z_talk);
        let (_, z_html) = decode_npc_html(&packets_for(&z_talk, 1)[0]);
        assert!(z_html.contains("Necropolis of Sacrifice"));
        assert!(z_html.contains("bypass -h seven-signs-dungeon-teleport"));

        let mut z_tp_denied = Vec::new();
        runtime.on_html_link(&mut state, 1, "seven-signs-dungeon-teleport", &mut z_tp_denied);
        assert!(
            !packets_for(&z_tp_denied, 1).iter().any(|p| p[0] == 0x28),
            "unregistered player must not teleport past outside Ziggurat 8095"
        );
        let (_, denied_html) = decode_npc_html(&packets_for(&z_tp_denied, 1)[0]);
        assert!(denied_html.contains("Seven Signs registration"));

        // Positive control: registered player during competition enters Forbidden Sanctum.
        let now = state.epoch_now_ms();
        state.sim.seven_signs.period = l2_siege_core::seven_signs::SSQ_COMPETE;
        state.sim.seven_signs.players.insert(
            p1,
            super::super::seven_signs::SsqPlayer {
                side: l2_siege_core::seven_signs::SIDE_DAWN,
                seal: 1,
                ..Default::default()
            },
        );
        let _ = now;
        let mut z_tp = Vec::new();
        runtime.on_html_link(&mut state, 1, "seven-signs-dungeon-teleport", &mut z_tp);
        assert!(packets_for(&z_tp, 1).iter().any(|p| p[0] == 0x28));
        let snap2 = state.hot_world.get_entity(p1 as u32).unwrap();
        assert_eq!((snap2.x as i32, snap2.y as i32, snap2.z as i32), (-41570, 209785, -5089));

        // Talk to late-town Gatekeeper Tatiana (8275) and gatekeeper-quest fallback.
        let mut t_talk = Vec::new();
        super::super::npc_dialog::on_npc_talk(&runtime.world_data, &runtime.store, &mut state, 1, tatiana, &mut t_talk);
        let (_, t_html) = decode_npc_html(&packets_for(&t_talk, 1)[0]);
        assert!(t_html.contains("bypass -h gatekeeper-teleport"));
        let mut q_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-quest", &mut q_out);
        let (_, q_html) = decode_npc_html(&packets_for(&q_out, 1)[0]);
        assert!(q_html.contains("There are no quests available."));
    }

    #[test]
    fn live_gatekeeper_teleport_over_tcp() {
        use super::super::tests::{
            send_auth_login, send_char_selected, send_create_char, send_enter_world, send_logout,
            send_protocol_version, RawClient, TempDirGuard,
        };
        use l2_c4_protocol::wire::PacketWriter;

        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data =
            Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load real data dir"));
        let temp = TempDirGuard::new("gk_tcp");
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        let store = Arc::new(Mutex::new(store));
        let admissions = SessionAdmissionBook::new();

        let opts = GameServerOptions {
            hostname: "127.0.0.1".to_string(),
            port: 0,
            protocol: 656,
            xor_key: [0u8; 8],
            auto_create: true,
            allow_direct_zero_auth: true,
            tick_hz: 32,
            aoi_radius: 3200.0,
            checkpoint_interval_ms: 5000,
            show_monster_level: true,
        };
        let mut server = GameServer::start(
            opts,
            Arc::clone(&world_data),
            Arc::clone(&store),
            admissions,
        )
        .unwrap();
        let port = server.local_port();

        let mut c1 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c1, 656);
        assert_eq!(c1.recv_packet()[0], 0x00);
        send_auth_login(&mut c1, "headless_1", 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_create_char(&mut c1, "WireGk1", 0, 0, 0);
        assert_eq!(c1.recv_packet()[0], 0x19);
        assert_eq!(c1.recv_packet()[0], 0x13);
        send_logout(&mut c1);
        assert_eq!(c1.recv_until_opcode(0x7e)[0], 0x7e);

        // Position beside Gatekeeper Tatiana (8275) in Goddard with 30,000 Adena.
        let char_id = {
            let mut st = store.lock().unwrap();
            let ch = st.character_by_name("WireGk1").unwrap();
            st.record_location(ch.id, 147960, -55220, -2728, 0, true).unwrap();
            st.add_item(
                ch.id,
                crate::persistence::AddItemSpec {
                    self_id: ADENA_ITEM_ID,
                    name: "Adena".to_string(),
                    amount: 30_000,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
            ch.id
        };

        let mut c2 = RawClient::connect(port, [0u8; 8]);
        send_protocol_version(&mut c2, 656);
        assert_eq!(c2.recv_packet()[0], 0x00);
        send_auth_login(&mut c2, "headless_1", 0, 0);
        assert_eq!(c2.recv_packet()[0], 0x13);
        send_char_selected(&mut c2, 0);
        assert_eq!(c2.recv_packet()[0], 0x15);
        send_enter_world(&mut c2);

        // Drain EnterWorld + AOI NpcInfo packets and locate Tatiana (disp_self_id = 1_008_275).
        let tatiana_obj_id = {
            let mut found = None;
            for _ in 0..128 {
                let pkt = c2.recv_packet();
                if pkt[0] == 0x16 {
                    let mut r = PacketReader::new(&pkt);
                    let obj_id = r.read_d().unwrap();
                    let disp_id = r.read_d().unwrap();
                    if disp_id == 1_008_275 {
                        found = Some(obj_id);
                        break;
                    }
                }
            }
            found.expect("Tatiana NpcInfo on EnterWorld")
        };

        let recv_until = |c: &mut RawClient, opcode: u8| -> Vec<u8> {
            for _ in 0..512 {
                let p = c.recv_packet();
                if p.first().copied() == Some(opcode) {
                    return p;
                }
            }
            panic!("did not receive opcode 0x{opcode:02x}");
        };

        // First & second Action (0x04) on Tatiana to select and open menu.
        for _ in 0..2 {
            let mut w = PacketWriter::with_capacity(0x04, 17);
            w.write_d(tatiana_obj_id)
                .write_d(147960)
                .write_d(-55220)
                .write_d(-2728)
                .write_c(0);
            c2.send_packet(w.finish(true));
        }
        let menu_pkt = recv_until(&mut c2, 0x0f);
        let (_, menu_html) = decode_npc_html(&menu_pkt);
        assert!(menu_html.contains("bypass -h gatekeeper-teleport"));
        assert_eq!(recv_until(&mut c2, 0x25)[0], 0x25);

        // Request destination list.
        let mut link1 = PacketWriter::with_capacity(0x21, 32);
        link1.write_s("gatekeeper-teleport");
        c2.send_packet(link1.finish(true));
        let list_pkt = recv_until(&mut c2, 0x0f);
        let (_, list_html) = decode_npc_html(&list_pkt);
        assert!(list_html.contains("Aden Castle Town - 16000 Adena"));
        assert_eq!(recv_until(&mut c2, 0x25)[0], 0x25);

        // Teleport to Aden (destId 132, 16000 Adena).
        let mut link2 = PacketWriter::with_capacity(0x21, 32);
        link2.write_s("gatekeeper-teleport 132");
        c2.send_packet(link2.finish(true));

        let tp_pkt = recv_until(&mut c2, 0x28);
        let mut tr = PacketReader::new(&tp_pkt);
        assert_eq!(tr.read_d().unwrap(), char_id as i32);
        assert_eq!(tr.read_d().unwrap(), 146783);
        assert_eq!(tr.read_d().unwrap(), 25808);
        assert_eq!(tr.read_d().unwrap(), -2008);

        let mut saw_user_info = false;
        let mut saw_delete_tatiana = false;
        let mut saw_aden_npc = false;
        for _ in 0..64 {
            let pkt = c2.recv_packet();
            assert_ne!(pkt[0], 0x04, "destination UserInfo must wait for Appearing 0x30");
            assert_ne!(pkt[0], 0x16, "destination NpcInfo must wait for Appearing 0x30");
            if pkt[0] == 0x12 {
                let mut dr = PacketReader::new(&pkt);
                if dr.read_d().unwrap() == tatiana_obj_id {
                    saw_delete_tatiana = true;
                    break;
                }
            }
        }
        assert!(saw_delete_tatiana, "expected DeleteObject 0x12 for Tatiana");

        let app = PacketWriter::new(0x30);
        c2.send_packet(app.finish(true));

        for _ in 0..512 {
            let pkt = c2.recv_packet();
            if pkt[0] == 0x04 {
                let mut ur = PacketReader::new(&pkt);
                assert_eq!(ur.read_d().unwrap(), 146783);
                assert_eq!(ur.read_d().unwrap(), 25808);
                assert_eq!(ur.read_d().unwrap(), -2008);
                saw_user_info = true;
            } else if pkt[0] == 0x16 {
                saw_aden_npc = true;
            }
            if saw_user_info && saw_aden_npc {
                break;
            }
        }
        assert!(saw_user_info, "expected UserInfo 0x04 at Aden after Appearing 0x30");
        assert!(saw_aden_npc, "expected NpcInfo 0x16 at Aden after Appearing 0x30");

        let st = store.lock().unwrap();
        let ch = st.character_by_id(char_id).unwrap();
        assert_eq!((ch.loc_x, ch.loc_y, ch.loc_z), (146783, 25808, -2008));
        let adena = ch.items.iter().find(|i| i.self_id == ADENA_ITEM_ID).unwrap().amount;
        assert_eq!(adena, 14_000);
        drop(st);

        send_logout(&mut c2);
        let _ = c2.recv_until_opcode(0x7e);
        server.close();
    }

    #[test]
    fn teleport_to_relocates_active_summon_for_gatekeeper_and_admin_teleports() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();

        let roxxy_id =
            spawn_npc_in_world(&runtime.world_data, &mut state, 7006, -84169, 244693, -3729);
        let p1 = add_player_in_world(
            &runtime,
            &mut state,
            1,
            "headless_1",
            "TpSum1",
            -84150,
            244693,
            -3729,
            50_000,
        );
        {
            let mut st = runtime.store.lock().unwrap();
            st.add_item(
                p1,
                crate::persistence::AddItemSpec {
                    self_id: 1458,
                    name: "Crystal: D-Grade".to_string(),
                    amount: 50,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        }
        let _p_origin = add_player_in_world(
            &runtime,
            &mut state,
            2,
            "headless_2",
            "TpOrig2",
            -84120,
            244693,
            -3729,
            0,
        );
        let _p_dest = add_player_in_world(
            &runtime,
            &mut state,
            3,
            "headless_3",
            "TpDest3",
            -80800,
            149775,
            -3043,
            0,
        );

        let now_ms = state.wall_clock.now_ms();
        let def = runtime.world_data.skill_def(1111).expect("Summon Kat the Cat");
        let level_def = def.resolve_level_def(1).expect("lv1");
        let mut sum_out = Vec::new();
        let summon_id = super::super::summon::place_summon(
            &runtime.world_data,
            &mut state,
            1,
            p1,
            def,
            level_def,
            level_def.npc_id as u32,
            now_ms,
            runtime.opts.aoi_radius,
            &mut sum_out,
        )
        .expect("place_summon");

        let mut init_out = Vec::new();
        refresh_all_aoi(
            &mut state,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut init_out,
        );
        assert!(state.sessions[&1].known_npcs.contains(&summon_id));
        assert!(state.sessions[&2].known_npcs.contains(&summon_id));
        assert!(!state.sessions[&3].known_npcs.contains(&summon_id));

        let orig_summon_pos = {
            let s = state.hot_world.get_entity(summon_id).unwrap();
            (s.x as i32, s.y as i32, s.z as i32)
        };
        let orig_life = state.npc_world.summons[&summon_id].time_remaining_ms;

        // Positive control: ticking without teleport keeps the summon at origin and ticks lifetime.
        let mut no_tp_out = Vec::new();
        super::super::summon::tick_summons(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            now_ms + 1100,
            &mut no_tp_out,
        );
        let after_tick_pos = {
            let s = state.hot_world.get_entity(summon_id).unwrap();
            (s.x as i32, s.y as i32, s.z as i32)
        };
        assert!((after_tick_pos.0 - orig_summon_pos.0).abs() <= 100);
        assert!(state.npc_world.summons[&summon_id].time_remaining_ms < orig_life);

        // 1. Gatekeeper teleport: Roxxy (7006) -> Gludin (-80826, 149775, -3043).
        let mut talk_out = Vec::new();
        super::super::npc_dialog::on_npc_talk(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            roxxy_id,
            &mut talk_out,
        );
        let mut gk_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport 15", &mut gk_out);

        let p1_gk = packets_for(&gk_out, 1);
        let p2_gk = packets_for(&gk_out, 2);
        let p3_gk = packets_for(&gk_out, 3);
        let has_delete = |pkts: &[Vec<u8>], id: u32| {
            pkts.iter().any(|p| {
                p[0] == 0x12 && PacketReader::new(p).read_d().ok() == Some(id as i32)
            })
        };
        let has_npc_info = |pkts: &[Vec<u8>], id: u32| {
            pkts.iter().any(|p| {
                p[0] == 0x16 && PacketReader::new(p).read_d().ok() == Some(id as i32)
            })
        };
        assert!(has_delete(&p1_gk, summon_id), "owner receives DeleteObject for summon");
        assert!(has_delete(&p2_gk, summon_id), "origin viewer receives DeleteObject for summon");
        assert!(!has_npc_info(&p1_gk, summon_id), "owner must not receive dest summon NpcInfo before Appearing 0x30");
        assert!(!has_npc_info(&p3_gk, summon_id), "dest neighbor must not receive summon NpcInfo before Appearing 0x30");
        assert!(!p1_gk.iter().any(|p| p[0] == 0xb5), "PetStatusUpdate must wait for Appearing 0x30");

        let mut app_gk = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app_gk);
        let p1_app = packets_for(&app_gk, 1);
        let p3_app = packets_for(&app_gk, 3);
        assert!(has_npc_info(&p1_app, summon_id), "owner receives NpcInfo for summon at dest after 0x30");
        assert!(has_npc_info(&p3_app, summon_id), "dest neighbor receives NpcInfo for summon after 0x30");
        assert!(p1_app.iter().any(|p| p[0] == 0xb5), "owner receives PetStatusUpdate at dest after 0x30");

        assert!(state.sessions[&1].known_npcs.contains(&summon_id));
        assert!(!state.sessions[&2].known_npcs.contains(&summon_id));
        assert!(state.sessions[&3].known_npcs.contains(&summon_id));
        let dest_snap = state.hot_world.get_entity(summon_id).unwrap();
        assert!((f64::from(dest_snap.x) - (-80826.0)).abs() <= 100.0);
        assert!((f64::from(dest_snap.y) - 149775.0).abs() <= 100.0);
        assert_eq!(dest_snap.z as i32, -3043);
        assert!(state.npc_world.summons[&summon_id].follow_owner);

        // Summon lifetime & follow continue after gatekeeper teleport.
        let life_before = state.npc_world.summons[&summon_id].time_remaining_ms;
        let mut tick_after = Vec::new();
        super::super::summon::tick_summons(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            now_ms + 3000,
            &mut tick_after,
        );
        assert!(state.npc_world.summons[&summon_id].time_remaining_ms < life_before);

        // 2. Admin teleport: relocate owner + summon to Giran (83400, 147943, -3404).
        let mut adm_out = Vec::new();
        runtime.on_html_link(&mut state, 1, "admin-teleport 83400 147943 -3404", &mut adm_out);
        let p1_adm = packets_for(&adm_out, 1);
        let p3_adm = packets_for(&adm_out, 3);
        assert!(has_delete(&p1_adm, summon_id));
        assert!(has_delete(&p3_adm, summon_id));
        assert!(!has_npc_info(&p1_adm, summon_id));
        let mut adm_app = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut adm_app);
        assert!(has_npc_info(&packets_for(&adm_app, 1), summon_id));
        let adm_snap = state.hot_world.get_entity(summon_id).unwrap();
        assert!((f64::from(adm_snap.x) - 83400.0).abs() <= 100.0);
        assert!((f64::from(adm_snap.y) - 147943.0).abs() <= 100.0);
        assert_eq!(adm_snap.z as i32, -3404);
        assert!(state.npc_world.summons[&summon_id].follow_owner);
    }

    #[test]
    fn diamond_exchange_menu_and_exchange_contract() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let char_id = add_player_in_world(&runtime, &mut state, 1, "headless_1", "DiaHero", 83400, 147943, -3404, 0);
        let gk_obj = spawn_npc_in_world(&runtime.world_data, &mut state, 7059, 83410, 147943, -3404);
        let non_gk_obj = spawn_npc_in_world(&runtime.world_data, &mut state, 7001, 83420, 147943, -3404);
        runtime.store.lock().unwrap().add_item(
            char_id,
            crate::persistence::AddItemSpec {
                self_id: 7562,
                name: "Dimensional Diamond".to_string(),
                amount: 6,
                enchant: 0,
                slot: 0,
                stackable: true,
            },
        ).unwrap();

        let html_of = |pkts: &[Vec<u8>]| -> String {
            pkts.iter().find_map(|p| {
                if p.first() == Some(&0x0f) {
                    let mut r = PacketReader::new(p);
                    let _ = r.read_d();
                    r.read_s().ok()
                } else {
                    None
                }
            }).unwrap_or_default()
        };
        let has_action_failed = |pkts: &[Vec<u8>]| pkts.iter().any(|p| p.first() == Some(&0x25));
        let item_amount = |cid: i64, self_id: u32| -> i64 {
            runtime.store.lock().unwrap().character_by_id(cid).unwrap().items
                .iter().filter(|it| it.self_id == self_id && it.amount > 0).map(|it| it.amount).sum()
        };

        // Positive: eligible Gatekeeper 7059 opens exchange menu listing recipe 7117.
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 7059,
            object_id: gk_obj,
            name: "Wilford".to_string(),
            title: String::new(),
        });
        let mut out = Vec::new();
        runtime.on_html_link(&mut state, 1, "diamond-exchange", &mut out);
        let pkts = packets_for(&out, 1);
        assert!(html_of(&pkts).contains("diamond-exchange 7117"), "expected NpcHtml menu with recipe 7117");

        // Positive: exchange 5 diamonds for Scroll of Escape: Talking Island (7117).
        out.clear();
        runtime.on_html_link(&mut state, 1, "diamond-exchange 7117", &mut out);
        let pkts = packets_for(&out, 1);
        assert!(html_of(&pkts).contains("Exchanged 5 Dimensional Diamonds"));
        assert_eq!(item_amount(char_id, 7562), 1);
        assert_eq!(item_amount(char_id, 7117), 1);

        // Negative: only 1 diamond left, cannot buy another 5-diamond scroll.
        out.clear();
        runtime.on_html_link(&mut state, 1, "diamond-exchange 7117", &mut out);
        let pkts = packets_for(&out, 1);
        assert!(html_of(&pkts).contains("do not have enough Dimensional Diamonds"));
        assert_eq!(item_amount(char_id, 7562), 1);
        assert_eq!(item_amount(char_id, 7117), 1);

        // Negative: unknown recipe rejected.
        out.clear();
        runtime.on_html_link(&mut state, 1, "diamond-exchange 99999", &mut out);
        assert!(html_of(&packets_for(&out, 1)).contains("Unknown exchange item"));

        // Negative: ineligible NPC 7001 rejected even with enough diamonds.
        runtime.store.lock().unwrap().add_item(
            char_id,
            crate::persistence::AddItemSpec {
                self_id: 7562,
                name: "Dimensional Diamond".to_string(),
                amount: 10,
                enchant: 0,
                slot: 0,
                stackable: true,
            },
        ).unwrap();
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 7001,
            object_id: non_gk_obj,
            name: "OtherNpc".to_string(),
            title: String::new(),
        });
        out.clear();
        runtime.on_html_link(&mut state, 1, "diamond-exchange 7117", &mut out);
        assert!(has_action_failed(&packets_for(&out, 1)));
        assert_eq!(item_amount(char_id, 7117), 1);

        // Negative: active private store (private_store_type != 0) is rejected even on eligible NPC.
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 7059,
            object_id: gk_obj,
            name: "Wilford".to_string(),
            title: String::new(),
        });
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().private_store_type = 1;
        out.clear();
        runtime.on_html_link(&mut state, 1, "diamond-exchange 7117", &mut out);
        assert!(html_of(&packets_for(&out, 1)).contains("cannot complete that exchange"));
        assert_eq!(item_amount(char_id, 7117), 1);
    }

    #[test]
    fn heart_of_warding_enforces_portal_stone_proximity_karma_and_alive_guards() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let (hx, hy, hz) = (154_662, 121_129, -3_812);
        let how_obj = state
            .npc_world
            .npcs
            .values()
            .find(|n| n.template.self_id == 12_250)
            .map(|n| n.id)
            .unwrap_or_else(|| spawn_npc_in_world(&runtime.world_data, &mut state, 12_250, hx, hy, hz));
        let (hx, hy, hz) = {
            let s = state.hot_world.get_entity(how_obj).expect("12250 entity");
            (s.x.round() as i32, s.y.round() as i32, s.z.round() as i32)
        };
        let char_id = add_player_in_world(&runtime, &mut state, 1, "headless_1", "AntharasHero", hx, hy, hz, 0);
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 12_250,
            object_id: how_obj,
            name: "Heart of Warding".to_string(),
            title: String::new(),
        });
        let html_of = |pkts: &[Vec<u8>]| -> String {
            pkts.iter().find_map(|p| {
                if p.first() == Some(&0x0f) {
                    let mut r = PacketReader::new(p);
                    let _ = r.read_d();
                    r.read_s().ok()
                } else {
                    None
                }
            }).unwrap_or_default()
        };
        let has_action_failed = |pkts: &[Vec<u8>]| pkts.iter().any(|p| p.first() == Some(&0x25));

        // 1. Negative: missing Portal Stone (3865).
        let mut out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport antharas", &mut out);
        let pkts = packets_for(&out, 1);
        assert!(html_of(&pkts).contains("Portal Stone"), "expected Portal Stone refusal");
        assert!(pkts.iter().all(|p| p[0] != 0x28));

        // Grant Portal Stone (3865) for subsequent checks.
        runtime
            .store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                crate::persistence::AddItemSpec {
                    self_id: 3865,
                    name: "Portal Stone".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();

        // 2. Negative: too far away (> 250 units).
        let _ = state.hot_world.set_position(char_id as u32, (hx + 1000) as f32, hy as f32, hz as f32);
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport antharas", &mut out);
        assert!(has_action_failed(&packets_for(&out, 1)));
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28));
        let _ = state.hot_world.set_position(char_id as u32, hx as f32, hy as f32, hz as f32);

        // 3. Negative: karma > 0.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 100;
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport antharas", &mut out);
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28), "karma must block Antharas teleport");
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 0;

        // 4. Negative: dead player.
        let prev_flags = state.hot_world.get_entity(char_id as u32).unwrap().flags;
        let _ = state.hot_world.set_flags(char_id as u32, prev_flags & !FLAG_ALIVE);
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport antharas", &mut out);
        assert!(has_action_failed(&packets_for(&out, 1)));
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28));
        let _ = state.hot_world.set_flags(char_id as u32, prev_flags | FLAG_ALIVE);

        let stone_count = |runtime: &GameRuntime, cid: i64, sid: u32| -> i64 {
            runtime
                .store
                .lock()
                .unwrap()
                .character_by_id(cid)
                .map(|ch| ch.items.iter().filter(|it| it.self_id == sid).map(|it| it.amount).sum())
                .unwrap_or(0)
        };

        // 5. Negative: Antharas absent / suppressed / corpse (dead == true) blocks lair entry and preserves Portal Stone.
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport antharas", &mut out);
        let locked_pkts = packets_for(&out, 1);
        assert!(html_of(&locked_pkts).contains("slumbering"), "expected slumbering refusal when Antharas absent/dead");
        assert!(locked_pkts.iter().all(|p| p[0] != 0x28), "absent Antharas must block teleport");
        assert_eq!(stone_count(&runtime, char_id, 3865), 1, "Portal Stone must remain when Antharas absent");

        let antharas_obj = spawn_npc_in_world(&runtime.world_data, &mut state, l2_world_data::spawn::ANTHARAS_SELF_ID, 185_708, 114_298, -8_221);
        state.npc_world.npcs.get_mut(&antharas_obj).unwrap().dead = true;
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport antharas", &mut out);
        let corpse_pkts = packets_for(&out, 1);
        assert!(html_of(&corpse_pkts).contains("slumbering"), "corpse-window Antharas must refuse lair entry");
        assert!(corpse_pkts.iter().all(|p| p[0] != 0x28), "corpse-window Antharas must block teleport");
        assert_eq!(stone_count(&runtime, char_id, 3865), 1, "Portal Stone must remain during corpse window");
        state.npc_world.npcs.get_mut(&antharas_obj).unwrap().dead = false;

        state.npc_world.suppressed_boss_spawns.insert(l2_world_data::spawn::ANTHARAS_SELF_ID);
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport antharas", &mut out);
        let supp_pkts = packets_for(&out, 1);
        assert!(html_of(&supp_pkts).contains("slumbering"), "suppressed Antharas must refuse lair entry");
        assert!(supp_pkts.iter().all(|p| p[0] != 0x28));
        assert_eq!(stone_count(&runtime, char_id, 3865), 1, "Portal Stone must remain when Antharas suppressed");
        state.npc_world.suppressed_boss_spawns.remove(&l2_world_data::spawn::ANTHARAS_SELF_ID);
        assert!(state.npc_world.npcs.contains_key(&antharas_obj));

        // 6. Positive control: alive Antharas, alive player, 0 karma, nearby 12250, holding Portal Stone -> consumes 1 stone & teleports.
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport antharas", &mut out);
        let pos_pkts = packets_for(&out, 1);
        assert!(pos_pkts.iter().any(|p| p[0] == 0x1b), "expected ItemsList (0x1b) refresh after Portal Stone consumption");
        let tp = pos_pkts
            .into_iter()
            .find(|p| p[0] == 0x28)
            .expect("expected TeleportToLocation (0x28) into Antharas' Lair");
        let mut r = PacketReader::new(&tp);
        let _oid = r.read_d().unwrap();
        assert_eq!((r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()), (173_826, 115_333, -7_708));
        assert_eq!(stone_count(&runtime, char_id, 3865), 0, "Portal Stone must be consumed (1 -> 0) on entry");
    }

    #[test]
    fn klein_valakas_lair_entry_guards_stone_and_boss_state() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let (kx, ky, kz) = (183_664, -114_944, -3_336);
        let klein_obj = spawn_npc_in_world(&runtime.world_data, &mut state, 8_540, kx, ky, kz);
        let char_id = add_player_in_world(&runtime, &mut state, 1, "headless_1", "ValakasHero", kx, ky, kz, 0);
        let talk_html = seven_signs_dungeon_html(&runtime.world_data.teleports, 8_540).expect("Klein 8540 dialog");
        assert!(talk_html.contains("gatekeeper-teleport valakas"));
        assert!(talk_html.contains("html 8540-quest"));
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 8_540,
            object_id: klein_obj,
            name: "Klein".to_string(),
            title: String::new(),
        });
        let html_of = |pkts: &[Vec<u8>]| -> String {
            pkts.iter().find_map(|p| {
                if p.first() == Some(&0x0f) {
                    let mut r = PacketReader::new(p);
                    let _ = r.read_d();
                    r.read_s().ok()
                } else {
                    None
                }
            }).unwrap_or_default()
        };

        // 1. Negative: missing Floating Stone (7267).
        let mut out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport valakas", &mut out);
        let pkts = packets_for(&out, 1);
        assert!(html_of(&pkts).contains("Floating Stone"), "expected Floating Stone refusal");
        assert!(pkts.iter().all(|p| p[0] != 0x28));

        // Grant Floating Stone (7267).
        runtime
            .store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                crate::persistence::AddItemSpec {
                    self_id: 7267,
                    name: "Floating Stone".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();

        let stone_count = |runtime: &GameRuntime, cid: i64, sid: u32| -> i64 {
            runtime
                .store
                .lock()
                .unwrap()
                .character_by_id(cid)
                .map(|ch| ch.items.iter().filter(|it| it.self_id == sid).map(|it| it.amount).sum())
                .unwrap_or(0)
        };

        // 2. Negative: Valakas absent / corpse (dead == true) / suppressed blocks entry and preserves Floating Stone.
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport valakas", &mut out);
        let locked_pkts = packets_for(&out, 1);
        assert!(html_of(&locked_pkts).contains("slumbering"));
        assert!(locked_pkts.iter().all(|p| p[0] != 0x28));
        assert_eq!(stone_count(&runtime, char_id, 7267), 1, "Floating Stone must remain when Valakas absent");

        let val_obj = spawn_npc_in_world(&runtime.world_data, &mut state, l2_world_data::spawn::VALAKAS_SELF_ID, 212_852, -114_842, -1_632);
        state.npc_world.npcs.get_mut(&val_obj).unwrap().dead = true;
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport valakas", &mut out);
        let corpse_pkts = packets_for(&out, 1);
        assert!(html_of(&corpse_pkts).contains("slumbering"), "corpse-window Valakas must refuse lair entry");
        assert!(corpse_pkts.iter().all(|p| p[0] != 0x28), "corpse-window Valakas must block teleport");
        assert_eq!(stone_count(&runtime, char_id, 7267), 1, "Floating Stone must remain during corpse window");
        state.npc_world.npcs.get_mut(&val_obj).unwrap().dead = false;

        state.npc_world.suppressed_boss_spawns.insert(l2_world_data::spawn::VALAKAS_SELF_ID);
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport valakas", &mut out);
        let supp_pkts = packets_for(&out, 1);
        assert!(html_of(&supp_pkts).contains("slumbering"));
        assert!(supp_pkts.iter().all(|p| p[0] != 0x28));
        assert_eq!(stone_count(&runtime, char_id, 7267), 1, "Floating Stone must remain when Valakas suppressed");
        state.npc_world.suppressed_boss_spawns.remove(&l2_world_data::spawn::VALAKAS_SELF_ID);
        assert!(state.npc_world.npcs.contains_key(&val_obj));

        // 3. Negative: karma > 0 preserves Floating Stone.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 50;
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport valakas", &mut out);
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28));
        assert_eq!(stone_count(&runtime, char_id, 7267), 1, "Floating Stone must remain when karma blocks entry");
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 0;

        // 4. Positive control: alive Valakas + Floating Stone + 0 karma + nearby Klein -> consumes 1 stone & teleports to Hall of Flames outside all lava zones.
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport valakas", &mut out);
        let pos_pkts = packets_for(&out, 1);
        assert!(pos_pkts.iter().any(|p| p[0] == 0x1b), "expected ItemsList (0x1b) refresh after Floating Stone consumption");
        let tp = pos_pkts
            .into_iter()
            .find(|p| p[0] == 0x28)
            .expect("expected TeleportToLocation (0x28) into Hall of Flames");
        let mut r = PacketReader::new(&tp);
        let _oid = r.read_d().unwrap();
        let (dx, dy, dz) = (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap());
        assert_eq!((dx, dy, dz), (183_813, -115_157, -3_303));
        assert_eq!(stone_count(&runtime, char_id, 7267), 0, "Floating Stone must be consumed (1 -> 0) on entry");
        let klein_lava_zones: Vec<&str> = runtime
            .world_data
            .env_zones
            .poison
            .iter()
            .filter(|z| z.name.starts_with("balakas_lava_") && z.shape.contains(f64::from(dx), f64::from(dy), f64::from(dz)))
            .map(|z| z.name.as_str())
            .collect();
        assert!(klein_lava_zones.is_empty(), "Hall of Flames landing must be outside all balakas_lava_* zones: {klein_lava_zones:?}");
        assert!(
            runtime
                .world_data
                .env_zones
                .active_poison_zones_at(f64::from(dx), f64::from(dy), f64::from(dz))
                .next()
                .is_none(),
            "Hall of Flames landing must be outside all active poison zones"
        );
        assert!(
            runtime
                .world_data
                .env_zones
                .active_damage_zones_at(f64::from(dx), f64::from(dy), f64::from(dz))
                .next()
                .is_none(),
            "Hall of Flames landing must be outside all active damage zones"
        );
    }

    #[test]
    fn heart_of_volcano_enters_safe_valakas_lair_and_lava_6_still_deals_dot() {
        let (_temp, runtime) = setup_runtime();
        let wd = Arc::clone(&runtime.world_data);
        let mut state = runtime.state.lock().unwrap();
        let (hx, hy, hz) = (189_872, -105_152, -724);
        let hov_obj = spawn_npc_in_world(&wd, &mut state, HEART_OF_VOLCANO_NPC_ID, hx, hy, hz);
        let char_id = add_player_in_world(&runtime, &mut state, 1, "headless_1", "VolcanoHero", hx, hy, hz, 0);

        let talk_html = epic_lair_portal_html(HEART_OF_VOLCANO_NPC_ID).expect("Heart of Volcano 8385 dialog");
        assert!(talk_html.contains("gatekeeper-teleport valakas-lair"));
        assert!(!talk_html.contains("Floating Stone"));
        let mut talk_out = Vec::new();
        assert!(on_npc_talk_teleport(&wd, &runtime.store, &mut state, 1, hov_obj, HEART_OF_VOLCANO_NPC_ID, &mut talk_out));
        let html_of = |pkts: &[Vec<u8>]| -> String {
            pkts.iter().find_map(|p| {
                if p.first() == Some(&0x0f) {
                    let mut r = PacketReader::new(p);
                    let _ = r.read_d();
                    r.read_s().ok()
                } else {
                    None
                }
            }).unwrap_or_default()
        };
        assert!(html_of(&packets_for(&talk_out, 1)).contains("gatekeeper-teleport valakas-lair"));

        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: HEART_OF_VOLCANO_NPC_ID,
            object_id: hov_obj,
            name: "Heart of Volcano".to_string(),
            title: String::new(),
        });

        // 1. Negative: Valakas absent.
        let mut out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport valakas-lair", &mut out);
        assert!(html_of(&packets_for(&out, 1)).contains("slumbering"));
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28));

        // Spawn Valakas dead (corpse window) -> blocked.
        let val_obj = spawn_npc_in_world(&wd, &mut state, l2_world_data::spawn::VALAKAS_SELF_ID, 212_852, -114_842, -1_632);
        state.npc_world.npcs.get_mut(&val_obj).unwrap().dead = true;
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport valakas-lair", &mut out);
        assert!(html_of(&packets_for(&out, 1)).contains("slumbering"));
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28));
        state.npc_world.npcs.get_mut(&val_obj).unwrap().dead = false;

        // 2. Negative: Valakas suppressed.
        state.npc_world.suppressed_boss_spawns.insert(l2_world_data::spawn::VALAKAS_SELF_ID);
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport valakas-lair", &mut out);
        assert!(html_of(&packets_for(&out, 1)).contains("slumbering"));
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28));
        state.npc_world.suppressed_boss_spawns.remove(&l2_world_data::spawn::VALAKAS_SELF_ID);

        // 3. Negative: karma > 0.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 50;
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport valakas-lair", &mut out);
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28));
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 0;

        // 4. Negative: out of talk distance (>250u).
        let _ = state.hot_world.set_position(char_id as u32, (hx + 400) as f32, hy as f32, hz as f32);
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport valakas-lair", &mut out);
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28));
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x25));
        let _ = state.hot_world.set_position(char_id as u32, hx as f32, hy as f32, hz as f32);

        // 5. Negative: dead player.
        let orig_flags = state.hot_world.get_entity(char_id as u32).unwrap().flags;
        let _ = state.hot_world.set_flags(char_id as u32, orig_flags & !FLAG_ALIVE);
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport valakas-lair", &mut out);
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28));
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x25));
        let _ = state.hot_world.set_flags(char_id as u32, orig_flags);

        // 6. Positive control: NO Floating Stone (7267) required -> teleports onto safe platform outside all balakas_lava_* zones.
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport valakas-lair", &mut out);
        let tp = packets_for(&out, 1)
            .into_iter()
            .find(|p| p[0] == 0x28)
            .expect("Heart of Volcano must teleport without Floating Stone");
        let mut r = PacketReader::new(&tp);
        let _oid = r.read_d().unwrap();
        let (dx, dy, dz) = (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap());
        assert_eq!((dx, dy, dz), VALAKAS_LAIR_DEST);
        let hov_lava_zones: Vec<&str> = wd
            .env_zones
            .poison
            .iter()
            .filter(|z| z.name.starts_with("balakas_lava_") && z.shape.contains(f64::from(dx), f64::from(dy), f64::from(dz)))
            .map(|z| z.name.as_str())
            .collect();
        assert!(hov_lava_zones.is_empty(), "Valakas' Lair platform must be outside all balakas_lava_* zones: {hov_lava_zones:?}");
        assert!(
            wd.env_zones
                .active_poison_zones_at(f64::from(dx), f64::from(dy), f64::from(dz))
                .next()
                .is_none(),
            "Valakas' Lair platform must be outside all active poison zones"
        );
        assert!(
            wd.env_zones
                .active_damage_zones_at(f64::from(dx), f64::from(dy), f64::from(dz))
                .next()
                .is_none(),
            "Valakas' Lair platform must be outside all active damage zones"
        );
        let mut app_out = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app_out);

        // 7. Holding a Floating Stone (7267) does NOT consume it at Heart of Volcano.
        runtime
            .store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                crate::persistence::AddItemSpec {
                    self_id: 7267,
                    name: "Floating Stone".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();
        let _ = state.hot_world.set_position(char_id as u32, hx as f32, hy as f32, hz as f32);
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: HEART_OF_VOLCANO_NPC_ID,
            object_id: hov_obj,
            name: "Heart of Volcano".to_string(),
            title: String::new(),
        });
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport valakas-lair", &mut out);
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x28));
        let stones_after: i64 = runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .iter()
            .filter(|it| it.self_id == 7267)
            .map(|it| it.amount)
            .sum();
        assert_eq!(stones_after, 1, "Heart of Volcano must NOT consume Floating Stone (7267)");
        let mut app_out2 = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app_out2);

        // 8. Positive control: stepping inside balakas_lava_6 (old Klein spot) STILL deals fire DoT deterministically.
        let (lx, ly, lz) = (212_552, -114_842, -1_632);
        let lava_zone = wd
            .env_zones
            .active_poison_zones_at(f64::from(lx), f64::from(ly), f64::from(lz))
            .find(|z| z.name == "balakas_lava_6")
            .expect("old landing spot (212552,-114842,-1632) must be inside balakas_lava_6");
        let lava_zid = lava_zone.id;
        let lava_skill_id = lava_zone.skill_id;
        let lava_dmg = lava_zone.dmg_per_tick;
        let lava_init = lava_zone.initial_delay_ms;
        let lava_reuse = lava_zone.reuse_ms.max(100);
        let lava_tick = lava_zone.tick_ms.max(100);
        assert_eq!(lava_skill_id, 4150);
        assert!((lava_dmg - 68.0).abs() < 0.01);

        let _ = state.hot_world.set_position(char_id as u32, lx as f32, ly as f32, lz as f32);
        let snap0 = state.hot_world.get_entity(char_id as u32).unwrap();
        let _ = state.hot_world.set_vitals(
            char_id as u32,
            snap0.max_hp,
            snap0.max_hp,
            snap0.max_mp,
            snap0.max_mp,
            snap0.max_cp,
            snap0.max_cp,
        );
        let hp_before = snap0.max_hp;
        // Fixed seed for deterministic 50% lava roll across CI runs.
        state.npc_world.rng = l2_hot_combat_core::CombatRng::new(0xC402_8385_0001);
        let mut t = state.wall_clock.now_ms();
        let mut env_out = Vec::new();
        super::super::movement::sync_environmental_zones(&wd, &runtime.store, &mut state, 1, lx, ly, lz, t, &mut env_out);
        assert!(state.sessions[&1].env_poison_next_ms.contains_key(&lava_zid));
        let mut landed = false;
        t = t.saturating_add(lava_init);
        for _ in 0..32 {
            env_out.clear();
            super::super::movement::tick_environmental_zones(&wd, &runtime.store, &mut state, t, &mut env_out);
            if state.sessions[&1].effects.iter().any(|e| e.id == lava_skill_id) {
                landed = true;
                break;
            }
            t = t.saturating_add(lava_reuse);
        }
        assert!(landed, "balakas_lava_6 fire DoT (skill 4150) must land within 32 deterministic ticks");
        let mut dot_out = Vec::new();
        super::super::effects::tick_effects(&wd, &runtime.store, &mut state, t.saturating_add(lava_tick), runtime.opts.show_monster_level, &mut dot_out);
        let hp_after = state.hot_world.get_entity(char_id as u32).unwrap().hp;
        assert!(
            hp_after < hp_before && (f64::from(hp_before - hp_after) - lava_dmg).abs() < 1.0,
            "balakas_lava_6 DoT tick must deal {lava_dmg} damage: before={hp_before} after={hp_after}"
        );
    }

    #[test]
    fn teleport_drains_known_ch_doors_and_cancels_active_trade() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = add_player_in_world(&runtime, &mut state, 1, "headless_1", "DoorTp1", 83_500, 145_400, -3_360, 0);
        let p2 = add_player_in_world(&runtime, &mut state, 2, "headless_2", "DoorTp2", 83_520, 145_400, -3_360, 0);
        let door_oid = 600_044u32;
        state.npc_world.clan_hall_doors.insert(
            door_oid,
            super::super::clan_hall::ClanHallDoorState {
                object_id: door_oid,
                door_id: 22_220_012,
                hall_id: Some(44),
                x: 83_618.0,
                y: 145_382.0,
                z: -3_360.0,
                max_hp: 126_600,
                open: false,
            },
        );
        let mut init_out = Vec::new();
        refresh_all_aoi(&mut state, runtime.opts.aoi_radius, runtime.opts.show_monster_level, &mut init_out);
        assert!(state.sessions[&1].known_ch_doors.contains(&door_oid));
        state.sessions.get_mut(&1).unwrap().active_trade = Some(super::super::trade::ActiveTrade {
            partner_char_id: p2,
            items: Vec::new(),
            confirmed: false,
        });
        state.sessions.get_mut(&2).unwrap().active_trade = Some(super::super::trade::ActiveTrade {
            partner_char_id: p1,
            items: Vec::new(),
            confirmed: false,
        });

        // Short-range teleport staying well within AOI of Giran CH door 22220012.
        let mut out = Vec::new();
        let ok = teleport_to_with_deps(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            83_600,
            145_400,
            -3_360,
            0,
            false,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut out,
        );
        assert!(ok);
        assert!(state.sessions[&1].active_trade.is_none(), "teleported player trade must clear");
        assert!(state.sessions[&2].active_trade.is_none(), "partner trade must clear on teleport");
        assert!(!state.sessions[&1].known_ch_doors.contains(&door_oid), "CH door must stay cleared until Appearing 0x30");
        let p1_pkts = packets_for(&out, 1);
        let p2_pkts = packets_for(&out, 2);
        assert!(
            p1_pkts.iter().any(|b| b.len() >= 5 && b[0] == 0x12 && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == door_oid as i32),
            "short-range teleport must emit DeleteObject (0x12) for previously known CH door"
        );
        assert!(
            !p1_pkts.iter().any(|b| b.len() >= 9 && b[0] == 0x4c && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == door_oid as i32),
            "short-range teleport must not emit DoorInfo (0x4c) before Appearing 0x30"
        );
        let mut app_out = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app_out);
        assert!(state.sessions[&1].known_ch_doors.contains(&door_oid), "CH door must be re-added after Appearing 0x30");
        let p1_app = packets_for(&app_out, 1);
        assert!(
            p1_app.iter().any(|b| b.len() >= 9 && b[0] == 0x4c && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == door_oid as i32),
            "short-range teleport must re-emit DoorInfo (0x4c) for CH door after Appearing 0x30"
        );
        assert!(
            p2_pkts.iter().any(|b| b.len() >= 5 && b[0] == 0x22 && i32::from_le_bytes([b[1], b[2], b[3], b[4]]) == 0),
            "trade partner must receive TradeDone(false) (0x22)"
        );
    }

    #[test]
    fn special_teleporters_dimension_vertex_event_and_friend_lists() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let (x, y, z) = (110_896, 16_000, -4_384);
        let char_id = add_player_in_world(&runtime, &mut state, 1, "headless_1", "SpecTpHero", x, y, z, 0);
        let adena_of = |rt: &GameRuntime, cid: i64| -> i64 {
            rt.store
                .lock()
                .unwrap()
                .character_by_id(cid)
                .unwrap()
                .items
                .iter()
                .filter(|i| i.self_id == ADENA_ITEM_ID)
                .map(|i| i.amount)
                .sum()
        };
        let pos_of = |st: &WorldState, cid: i64| -> (i32, i32, i32) {
            let s = st.hot_world.get_entity(cid as u32).unwrap();
            (s.x.round() as i32, s.y.round() as i32, s.z.round() as i32)
        };
        let first_html = |cmds: &[OutboundCmd]| -> String {
            packets_for(cmds, 1)
                .iter()
                .find_map(|p| {
                    if p.first() == Some(&0x0f) {
                        let mut r = PacketReader::new(p);
                        let _ = r.read_d();
                        r.read_s().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or_default()
        };
        let add_item = |rt: &GameRuntime, cid: i64, sid: u32, name: &str, amount: i64| {
            rt.store
                .lock()
                .unwrap()
                .add_item(
                    cid,
                    crate::persistence::AddItemSpec {
                        self_id: sid,
                        name: name.to_string(),
                        amount,
                        enchant: 0,
                        slot: 0,
                        stackable: true,
                    },
                )
                .unwrap();
        };
        let talk_as = |rt: &GameRuntime, st: &mut WorldState, npc_id: u32| -> u32 {
            let oid = spawn_npc_in_world(&rt.world_data, st, npc_id, x, y, z);
            let name = st.npc_world.npcs[&oid].template.name.clone();
            let title = st.npc_world.npcs[&oid].template.title.clone();
            st.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
                self_id: npc_id,
                object_id: oid,
                name,
                title,
            });
            oid
        };
        let move_back = |st: &mut WorldState| {
            let _ = st.hot_world.set_position(char_id as u32, x as f32, y as f32, z as f32);
        };

        // 1. Dimension Vertex 1 (7952): negative without 4402, positive with 1x 4402 + exact post-TP coords.
        let dv_oid = talk_as(&runtime, &mut state, 7952);
        let mut out = Vec::new();
        assert!(on_npc_talk_teleport(&runtime.world_data, &runtime.store, &mut state, 1, dv_oid, 7952, &mut out));
        assert!(packets_for(&out, 1).iter().any(|p| p.first() == Some(&0x0f)));
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport special-Position-1", &mut out);
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28), "missing 4402 must block teleport");
        assert_eq!(pos_of(&state, char_id), (x, y, z));
        add_item(&runtime, char_id, 4402, "Blue Dimension Stone", 1);
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport special-Position-1", &mut out);
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x28), "1x 4402 must allow teleport to ToI 5F");
        assert_eq!(pos_of(&state, char_id), (114_176, 19_920, 935));
        let left_4402: i64 = runtime.store.lock().unwrap().character_by_id(char_id).unwrap().items.iter().filter(|i| i.self_id == 4402).map(|i| i.amount).sum();
        assert_eq!(left_4402, 0);

        // 2. Event Teleporter H (8219): insufficient Adena rejected, 1000 Adena succeeds with exact coords; Cruma stays price=0.
        move_back(&mut state);
        let _ev_oid = talk_as(&runtime, &mut state, 8219);
        add_item(&runtime, char_id, ADENA_ITEM_ID, "Adena", 999);
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport special-Position-8", &mut out);
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28), "999 Adena must fail 1000-Adena route");
        assert_eq!(adena_of(&runtime, char_id), 999);
        assert_eq!(pos_of(&state, char_id), (x, y, z));
        add_item(&runtime, char_id, ADENA_ITEM_ID, "Adena", 1);
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport special-Position-8", &mut out);
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x28));
        assert_eq!(adena_of(&runtime, char_id), 0);
        assert_eq!(pos_of(&state, char_id), (17_255, 114_177, -3_440));
        assert!(runtime.world_data.teleports.cruma_tower.values().all(|c| c.routes.iter().all(|r| r.price == 0)));

        // 3. Gatekeeper Kurfa (8376): no mark, wrong faction, and Lv3 (7213) are blocked;
        //    Lv4 (7214) unlocks normal Position (2 routes) while keeping PositionForFriend locked;
        //    Lv5 (7215) unlocks PositionForFriend (5 routes).
        assert!(!has_friend_alliance_mark(&runtime.store, char_id, 7006), "unknown NPC must fail closed");
        move_back(&mut state);
        let kurfa_oid = talk_as(&runtime, &mut state, 8376);
        add_item(&runtime, char_id, ADENA_ITEM_ID, "Adena", 30_000);
        out.clear();
        assert!(on_npc_talk_teleport(&runtime.world_data, &runtime.store, &mut state, 1, kurfa_oid, 8376, &mut out));
        let h0 = first_html(&out);
        assert!(!h0.contains("gatekeeper-teleport\"") && !h0.contains("friend-list"), "no mark must hide both menus: {h0}");
        for blocked in [
            "gatekeeper-teleport",
            "gatekeeper-teleport 2001",
            "gatekeeper-teleport friend-list",
            "gatekeeper-teleport special-PositionForFriend-3",
        ] {
            out.clear();
            runtime.on_html_link(&mut state, 1, blocked, &mut out);
            assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28), "no mark must block {blocked}");
        }
        assert_eq!(adena_of(&runtime, char_id), 30_000);

        // Noblesse without Lv4+ mark (and with Lv3 mark) must not see or bypass Noblesse teleports on 8376/8383.
        state.sim.olympiad.noblesse_chars.insert(char_id);
        add_item(&runtime, char_id, 6651, "Noblesse Gate Pass", 1);
        out.clear();
        assert!(on_npc_talk_teleport(&runtime.world_data, &runtime.store, &mut state, 1, kurfa_oid, 8376, &mut out));
        let h_noble_nomark = first_html(&out);
        assert!(
            !h_noble_nomark.contains("noblesse-list") && !h_noble_nomark.contains("Noblesse Only Teleport"),
            "no mark must hide Noblesse menu on Kurfa: {h_noble_nomark}"
        );
        for blocked in [
            "gatekeeper-teleport noblesse-list",
            "gatekeeper-teleport noblesse-town-pass",
            "gatekeeper-teleport noble-1",
        ] {
            out.clear();
            runtime.on_html_link(&mut state, 1, blocked, &mut out);
            assert!(
                packets_for(&out, 1).iter().all(|p| p[0] != 0x28),
                "no mark must block Kurfa {blocked}"
            );
            assert!(
                first_html(&out).contains("alliance mark"),
                "no mark must fail on alliance guard for Kurfa {blocked}"
            );
        }

        // Wrong-faction Lv5 Varka mark (7225) must not unlock Ketra gatekeeper.
        add_item(&runtime, char_id, 7225, "Mark of Varka's Alliance - Level 5", 1);
        for blocked in ["gatekeeper-teleport 2001", "gatekeeper-teleport special-PositionForFriend-3"] {
            out.clear();
            runtime.on_html_link(&mut state, 1, blocked, &mut out);
            assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28), "Varka Lv5 must not unlock Kurfa {blocked}");
            assert!(first_html(&out).contains("alliance mark"), "Varka Lv5 must fail on alliance guard for Kurfa {blocked}");
        }
        runtime.store.lock().unwrap().consume_item_atomic(char_id, 7225, 1).unwrap();

        // Ketra Lv3 (7213) must still be refused on normal, special, and Noblesse lists.
        add_item(&runtime, char_id, 7213, "Mark of Ketra's Alliance - Level 3", 1);
        out.clear();
        assert!(on_npc_talk_teleport(&runtime.world_data, &runtime.store, &mut state, 1, kurfa_oid, 8376, &mut out));
        let h3 = first_html(&out);
        assert!(
            !h3.contains("gatekeeper-teleport\"") && !h3.contains("friend-list") && !h3.contains("noblesse-list"),
            "Ketra Lv3 must hide all menus: {h3}"
        );
        for blocked in [
            "gatekeeper-teleport 2001",
            "gatekeeper-teleport friend-list",
            "gatekeeper-teleport special-PositionForFriend-3",
            "gatekeeper-teleport noblesse-list",
            "gatekeeper-teleport noblesse-town-pass",
            "gatekeeper-teleport noble-1",
        ] {
            out.clear();
            runtime.on_html_link(&mut state, 1, blocked, &mut out);
            assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28), "Ketra Lv3 must block {blocked}");
            assert!(
                first_html(&out).contains("alliance mark"),
                "Ketra Lv3 must fail on alliance guard for {blocked}"
            );
        }
        assert_eq!(adena_of(&runtime, char_id), 30_000);
        runtime.store.lock().unwrap().consume_item_atomic(char_id, 7213, 1).unwrap();

        // Ketra Lv4 (7214) unlocks normal Position (Goddard 2001, 4900 Adena) and Noblesse Only Teleport
        // while keeping PositionForFriend locked.
        add_item(&runtime, char_id, 7214, "Mark of Ketra's Alliance - Level 4", 1);
        out.clear();
        assert!(on_npc_talk_teleport(&runtime.world_data, &runtime.store, &mut state, 1, kurfa_oid, 8376, &mut out));
        let h4 = first_html(&out);
        assert!(
            h4.contains("gatekeeper-teleport\"")
                && h4.contains("Noblesse Only Teleport")
                && !h4.contains("friend-list"),
            "Ketra Lv4 must show Teleport + Noblesse only: {h4}"
        );
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport friend-list", &mut out);
        assert!(first_html(&out).contains("alliance mark"));
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport special-PositionForFriend-3", &mut out);
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28), "Ketra Lv4 must block PositionForFriend");
        assert!(first_html(&out).contains("alliance mark"));
        // Positive Noblesse control with Lv4 mark + 1x Gate Pass (6651).
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport noble-1", &mut out);
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x28), "Ketra Lv4 Noblesse with Gate Pass must allow noble-1");
        move_back(&mut state);
        let _kurfa_oid = talk_as(&runtime, &mut state, 8376);
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport 2001", &mut out);
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x28), "Ketra Lv4 must allow normal Position 2001");
        assert_eq!(adena_of(&runtime, char_id), 25_100);
        assert_eq!(pos_of(&state, char_id), (147_978, -55_408, -2_728));
        runtime.store.lock().unwrap().consume_item_atomic(char_id, 7214, 1).unwrap();

        // Ketra Lv5 (7215) unlocks PositionForFriend (5 routes).
        move_back(&mut state);
        let kurfa_oid = talk_as(&runtime, &mut state, 8376);
        add_item(&runtime, char_id, 7215, "Mark of Ketra's Alliance - Level 5", 1);
        out.clear();
        assert!(on_npc_talk_teleport(&runtime.world_data, &runtime.store, &mut state, 1, kurfa_oid, 8376, &mut out));
        assert!(first_html(&out).contains("friend-list"), "Ketra Lv5 must expose friend-list");
        let kurfa_routes = &runtime
            .world_data
            .teleports
            .special_teleporter(8376, "PositionForFriend")
            .unwrap()
            .routes;
        assert_eq!(
            kurfa_routes.iter().map(|r| r.price).collect::<Vec<_>>(),
            vec![4900, 22000, 21000, 7000, 6700]
        );
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport friend-list", &mut out);
        let html = first_html(&out);
        assert!(html.contains("Wall of Argos") && html.contains("Hot Springs") && html.contains("Aden Castle Town"));
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport special-PositionForFriend-3", &mut out);
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x28));
        assert_eq!(adena_of(&runtime, char_id), 4_100);
        assert_eq!(pos_of(&state, char_id), (146_705, 25_840, -2_000));
        runtime.store.lock().unwrap().consume_item_atomic(char_id, 7215, 1).unwrap();

        // 4. Gatekeeper Teranu Mardui (8383): Varka Lv3 (7223) refused, Lv4 (7224) unlocks normal Position,
        //    Lv5 (7225) unlocks PositionForFriend (5 routes).
        move_back(&mut state);
        let teranu_oid = talk_as(&runtime, &mut state, 8383);
        add_item(&runtime, char_id, ADENA_ITEM_ID, "Adena", 10_000);
        add_item(&runtime, char_id, 7223, "Mark of Varka's Alliance - Level 3", 1);
        add_item(&runtime, char_id, 6651, "Noblesse Gate Pass", 1);
        out.clear();
        assert!(on_npc_talk_teleport(&runtime.world_data, &runtime.store, &mut state, 1, teranu_oid, 8383, &mut out));
        assert!(
            !first_html(&out).contains("noblesse-list"),
            "Varka Lv3 must hide Noblesse menu on Teranu"
        );
        for blocked in [
            "gatekeeper-teleport 2001",
            "gatekeeper-teleport noblesse-list",
            "gatekeeper-teleport noblesse-town-pass",
            "gatekeeper-teleport noble-1",
        ] {
            out.clear();
            runtime.on_html_link(&mut state, 1, blocked, &mut out);
            assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28), "Varka Lv3 must block Teranu {blocked}");
            assert!(
                first_html(&out).contains("alliance mark"),
                "Varka Lv3 must fail on alliance guard for Teranu {blocked}"
            );
        }
        state.sim.olympiad.noblesse_chars.remove(&char_id);
        runtime.store.lock().unwrap().consume_item_atomic(char_id, 7223, 1).unwrap();
        add_item(&runtime, char_id, 7224, "Mark of Varka's Alliance - Level 4", 1);
        out.clear();
        assert!(on_npc_talk_teleport(&runtime.world_data, &runtime.store, &mut state, 1, teranu_oid, 8383, &mut out));
        let t4 = first_html(&out);
        assert!(t4.contains("gatekeeper-teleport\"") && !t4.contains("friend-list"), "Varka Lv4 must show Teleport only: {t4}");
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport special-PositionForFriend-3", &mut out);
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28), "Varka Lv4 must block PositionForFriend");
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport 2001", &mut out);
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x28), "Varka Lv4 must allow Teranu Position 2001");
        assert_eq!(adena_of(&runtime, char_id), 6_100);
        assert_eq!(pos_of(&state, char_id), (147_978, -55_408, -2_728));
        runtime.store.lock().unwrap().consume_item_atomic(char_id, 7224, 1).unwrap();
        add_item(&runtime, char_id, 7225, "Mark of Varka's Alliance - Level 5", 1);
        out.clear();
        assert!(on_npc_talk_teleport(&runtime.world_data, &runtime.store, &mut state, 1, teranu_oid, 8383, &mut out));
        assert!(first_html(&out).contains("friend-list"), "Varka Lv5 must expose friend-list");
        let teranu_routes = &runtime
            .world_data
            .teleports
            .special_teleporter(8383, "PositionForFriend")
            .unwrap()
            .routes;
        assert_eq!(
            teranu_routes.iter().map(|r| r.price).collect::<Vec<_>>(),
            vec![8000, 12000, 17000, 11000, 14000]
        );

        // 4. NA/EN C4 656 Adventurer Guildsmen (8775..=8841): must NOT open PC-Cafe
        //    teleports on talk and must fail-closed reject special-Position bypasses.
        for adv_id in [8775u32, 8805, 8833] {
            move_back(&mut state);
            let adv_oid = talk_as(&runtime, &mut state, adv_id);
            let adena_before = adena_of(&runtime, char_id);
            out.clear();
            assert!(
                !on_npc_talk_teleport(&runtime.world_data, &runtime.store, &mut state, 1, adv_oid, adv_id, &mut out),
                "Adventurer Guildsman {adv_id} must not be hijacked as a teleporter"
            );
            assert!(out.is_empty());
            runtime.on_html_link(&mut state, 1, "gatekeeper-teleport special-Position-1", &mut out);
            assert!(
                packets_for(&out, 1).iter().all(|p| p[0] != 0x28),
                "Adventurer Guildsman {adv_id} must block PC-Cafe special-Position bypass"
            );
            assert!(
                packets_for(&out, 1).iter().any(|p| p[0] == 0x25),
                "Adventurer Guildsman {adv_id} must return ActionFailed on blocked bypass"
            );
            assert_eq!(adena_of(&runtime, char_id), adena_before);
            assert_eq!(pos_of(&state, char_id), (x, y, z));
        }
        // Full talk + bypass -h adventurer E2E on 8775 (served via default_greeting_html).
        move_back(&mut state);
        let adv_oid = talk_as(&runtime, &mut state, 8775);
        out.clear();
        super::npc_dialog::on_npc_talk(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            adv_oid,
            &mut out,
        );
        let adv_html = first_html(&out);
        assert!(
            adv_html.contains("bypass -h adventurer")
                && !adv_html.contains("gatekeeper-teleport"),
            "Adventurer Guildsman 8775 talk must open Raid Boss & Quest dialog without teleports: {adv_html}"
        );
        out.clear();
        runtime.on_html_link(&mut state, 1, "adventurer", &mut out);
        let rb_html = first_html(&out);
        assert!(
            rb_html.contains("Active Raid Bosses in the world"),
            "bypass -h adventurer on 8775 must render raid boss info: {rb_html}"
        );
    }

    #[cfg(feature = "bots")]
    #[test]
    fn teleport_syncs_cold_shopping_bot_for_immediate_party_invite() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let (dest_x, dest_y, dest_z) = (83_400, 147_943, -3_405);
        // Start far away from Giran so the destination shopping bot is cold & untracked.
        let _leader = add_player_in_world(
            &runtime,
            &mut state,
            1,
            "tp_bot_acct",
            "TpInviteHero",
            0,
            0,
            0,
            0,
        );
        let mut bot = super::super::bots::bot_visibility::tests::make_test_bot(
            &runtime.world_data,
            0,
            dest_x,
            dest_y,
            dest_z,
        );
        let bot_id = 2_000_777;
        bot.id = bot_id;
        bot.name = "TpShopper".to_string();
        bot.phase = "cold".to_string();
        bot.activity = "shopping".to_string();
        bot.merchant_title = None;
        bot.afk_shop = None;
        bot.party_id = None;
        state.sim.living.add_bot(bot);
        assert!(state.hot_world.get_entity(bot_id as u32).is_none());
        assert!(!state.sessions[&1].known_bots.contains(&bot_id));

        let mut tp_out = Vec::new();
        let ok = teleport_to_with_deps(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            dest_x,
            dest_y,
            dest_z,
            0,
            false,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut tp_out,
        );
        assert!(ok, "teleport to destination must succeed");
        assert!(
            !state.sessions[&1].known_bots.contains(&bot_id),
            "cold bot must not enter known_bots before Appearing 0x30"
        );
        assert!(
            !packets_for(&tp_out, 1).iter().any(|p| p.first().copied() == Some(0x03)),
            "destination bot CharInfo must not be sent before Appearing 0x30"
        );
        let mut app_out = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app_out);
        assert!(
            state.sessions[&1].known_bots.contains(&bot_id),
            "Appearing 0x30 must immediately sync cold bot into known_bots without waiting for 1s tick"
        );
        let saw_char_info = packets_for(&app_out, 1).iter().any(|p| {
            p.first().copied() == Some(0x03)
                && p.len() >= 21
                && i32::from_le_bytes([p[17], p[18], p[19], p[20]]) == bot_id as i32
        });
        assert!(
            saw_char_info,
            "Appearing 0x30 must immediately emit CharInfo (0x03) for destination bot"
        );

        let mut invite_out = Vec::new();
        runtime.on_ask_for_team_up(&mut state, 1, "TpShopper", 0, &mut invite_out);
        let join_code = packets_for(&invite_out, 1).iter().find_map(|p| {
            (p.first().copied() == Some(0x3a) && p.len() >= 5)
                .then(|| i32::from_le_bytes([p[1], p[2], p[3], p[4]]))
        });
        assert_eq!(
            join_code,
            Some(1),
            "immediate party invite after teleport must receive JoinParty(1)"
        );
    }

    #[test]
    fn angelic_vortex_consumes_blooded_fabric_and_guards_baium_state() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let (vx, vy, vz) = (112_624, 14_032, 10_080);
        let vortex_obj =
            spawn_npc_in_world(&runtime.world_data, &mut state, BAIUM_VORTEX_NPC_ID, vx, vy, vz);
        let char_id =
            add_player_in_world(&runtime, &mut state, 1, "headless_1", "BaiumHero", vx, vy, vz, 0);

        let mut talk_out = Vec::new();
        assert!(on_npc_talk_teleport(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            vortex_obj,
            BAIUM_VORTEX_NPC_ID,
            &mut talk_out,
        ));
        let html_of = |pkts: &[Vec<u8>]| -> String {
            pkts.iter()
                .find_map(|p| {
                    if p.first() == Some(&0x0f) {
                        let mut r = PacketReader::new(p);
                        let _ = r.read_d();
                        r.read_s().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or_default()
        };
        let fabric_count = |rt: &GameRuntime, cid: i64| -> i64 {
            rt.store
                .lock()
                .unwrap()
                .character_by_id(cid)
                .map(|ch| {
                    ch.items
                        .iter()
                        .filter(|it| it.self_id == BLOODED_FABRIC_ITEM_ID)
                        .map(|it| it.amount)
                        .sum()
                })
                .unwrap_or(0)
        };
        let pos_of = |st: &WorldState, cid: i64| -> (i32, i32, i32) {
            let s = st.hot_world.get_entity(cid as u32).unwrap();
            (s.x.round() as i32, s.y.round() as i32, s.z.round() as i32)
        };

        assert!(html_of(&packets_for(&talk_out, 1)).contains("gatekeeper-teleport baium"));
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: BAIUM_VORTEX_NPC_ID,
            object_id: vortex_obj,
            name: "Angelic Vertex".to_string(),
            title: String::new(),
        });

        // 1. Negative: missing Blooded Fabric (4295).
        let mut out = Vec::new();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport baium", &mut out);
        let pkts = packets_for(&out, 1);
        assert!(html_of(&pkts).contains("Blooded Fabric"));
        assert!(pkts.iter().all(|p| p[0] != 0x28));
        assert_eq!(pos_of(&state, char_id), (vx, vy, vz));

        // Grant 1x Blooded Fabric (4295).
        runtime
            .store
            .lock()
            .unwrap()
            .add_item(
                char_id,
                crate::persistence::AddItemSpec {
                    self_id: BLOODED_FABRIC_ITEM_ID,
                    name: "Blooded Fabric".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap();

        // 2. Negative: Baium absent / dead / suppressed preserves Blooded Fabric.
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport baium", &mut out);
        assert!(html_of(&packets_for(&out, 1)).contains("slumbering"));
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28));
        assert_eq!(fabric_count(&runtime, char_id), 1);

        let baium_obj =
            spawn_npc_in_world(&runtime.world_data, &mut state, BAIUM_BOSS_ID, 115_213, 16_623, 10_080);
        state.npc_world.npcs.get_mut(&baium_obj).unwrap().dead = true;
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport baium", &mut out);
        assert!(html_of(&packets_for(&out, 1)).contains("slumbering"));
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28));
        assert_eq!(fabric_count(&runtime, char_id), 1);
        state.npc_world.npcs.get_mut(&baium_obj).unwrap().dead = false;

        state.npc_world.suppressed_boss_spawns.insert(BAIUM_BOSS_ID);
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport baium", &mut out);
        assert!(html_of(&packets_for(&out, 1)).contains("slumbering"));
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28));
        assert_eq!(fabric_count(&runtime, char_id), 1);
        state.npc_world.suppressed_boss_spawns.remove(&BAIUM_BOSS_ID);

        // 3. Negative: too far (> 250), karma > 0, dead player, wrong key mismatch.
        let _ = state
            .hot_world
            .set_position(char_id as u32, (vx + 1000) as f32, vy as f32, vz as f32);
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport baium", &mut out);
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x25));
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28));
        assert_eq!(fabric_count(&runtime, char_id), 1);
        let _ = state.hot_world.set_position(char_id as u32, vx as f32, vy as f32, vz as f32);

        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 100;
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport baium", &mut out);
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28));
        assert_eq!(fabric_count(&runtime, char_id), 1);
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 0;

        let prev_flags = state.hot_world.get_entity(char_id as u32).unwrap().flags;
        let _ = state.hot_world.set_flags(char_id as u32, prev_flags & !FLAG_ALIVE);
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport baium", &mut out);
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x25));
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28));
        assert_eq!(fabric_count(&runtime, char_id), 1);
        let _ = state.hot_world.set_flags(char_id as u32, prev_flags | FLAG_ALIVE);

        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport antharas", &mut out);
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x25));
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28));
        assert_eq!(fabric_count(&runtime, char_id), 1);

        // Wrong NPC (Heart of Warding 12250) cannot trigger Baium entry.
        let how_obj = spawn_npc_in_world(&runtime.world_data, &mut state, 12_250, vx, vy, vz);
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 12_250,
            object_id: how_obj,
            name: "Heart of Warding".to_string(),
            title: String::new(),
        });
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport baium", &mut out);
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x25));
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28));
        assert_eq!(fabric_count(&runtime, char_id), 1);

        // 4. Positive control: alive Baium + nearby 12571 + 1x Blooded Fabric -> consumes 4295 & teleports.
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: BAIUM_VORTEX_NPC_ID,
            object_id: vortex_obj,
            name: "Angelic Vertex".to_string(),
            title: String::new(),
        });
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport baium", &mut out);
        let pos_pkts = packets_for(&out, 1);
        assert!(pos_pkts.iter().any(|p| p[0] == 0x1b));
        let tp = pos_pkts
            .into_iter()
            .find(|p| p[0] == 0x28)
            .expect("expected TeleportToLocation (0x28) into Baium's Lair");
        let mut r = PacketReader::new(&tp);
        let _oid = r.read_d().unwrap();
        assert_eq!(
            (r.read_d().unwrap(), r.read_d().unwrap(), r.read_d().unwrap()),
            BAIUM_LAIR_DEST
        );
        assert_eq!(pos_of(&state, char_id), BAIUM_LAIR_DEST);
        assert_eq!(fabric_count(&runtime, char_id), 0);

        // 5. Negative control (duplicate click): 0 fabric left rejects without teleporting.
        let _ = state.hot_world.set_position(char_id as u32, vx as f32, vy as f32, vz as f32);
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: BAIUM_VORTEX_NPC_ID,
            object_id: vortex_obj,
            name: "Angelic Vertex".to_string(),
            title: String::new(),
        });
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport baium", &mut out);
        assert!(html_of(&packets_for(&out, 1)).contains("Blooded Fabric"));
        assert!(packets_for(&out, 1).iter().all(|p| p[0] != 0x28));
        assert_eq!(fabric_count(&runtime, char_id), 0);
        assert_eq!(pos_of(&state, char_id), (vx, vy, vz));
    }

    #[test]
    fn epic_exit_cubes_teleport_free_and_reject_mismatches() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let (ax, ay, az) = (177_615, 114_941, -7_709);
        let (vx, vy, vz) = (214_880, -116_144, -1_644);
        let antharas_cube =
            spawn_npc_in_world(&runtime.world_data, &mut state, ANTHARAS_EXIT_CUBE_NPC_ID, ax, ay, az);
        let valakas_cube =
            spawn_npc_in_world(&runtime.world_data, &mut state, VALAKAS_EXIT_CUBE_NPC_ID, vx, vy, vz);
        let gk_oid = spawn_npc_in_world(&runtime.world_data, &mut state, 7080, ax, ay, az);
        let char_id =
            add_player_in_world(&runtime, &mut state, 1, "headless_1", "CubeExitHero", ax, ay, az, 0);

        let html_of = |pkts: &[Vec<u8>]| -> String {
            pkts.iter()
                .find_map(|p| {
                    if p.first() == Some(&0x0f) {
                        let mut r = PacketReader::new(p);
                        let _ = r.read_d();
                        r.read_s().ok()
                    } else {
                        None
                    }
                })
                .unwrap_or_default()
        };
        let pos_of = |st: &WorldState, cid: i64| -> (i32, i32, i32) {
            let s = st.hot_world.get_entity(cid as u32).unwrap();
            (s.x.round() as i32, s.y.round() as i32, s.z.round() as i32)
        };
        let tp_coords = |pkts: &[Vec<u8>]| -> Option<(i32, i32, i32)> {
            let p = pkts.iter().find(|p| p[0] == 0x28)?;
            let mut r = PacketReader::new(p);
            let _oid = r.read_d().ok()?;
            Some((r.read_d().ok()?, r.read_d().ok()?, r.read_d().ok()?))
        };

        // Talk HTML exposes exact exit bypasses.
        let mut out = Vec::new();
        assert!(on_npc_talk_teleport(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            antharas_cube,
            ANTHARAS_EXIT_CUBE_NPC_ID,
            &mut out,
        ));
        assert!(html_of(&packets_for(&out, 1)).contains("gatekeeper-teleport antharas-exit"));
        out.clear();
        assert!(on_npc_talk_teleport(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            valakas_cube,
            VALAKAS_EXIT_CUBE_NPC_ID,
            &mut out,
        ));
        assert!(html_of(&packets_for(&out, 1)).contains("gatekeeper-teleport valakas-exit"));

        // Negative controls: mismatched NPC/key, too far, dead player.
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: ANTHARAS_EXIT_CUBE_NPC_ID,
            object_id: antharas_cube,
            name: "Teleport Cube Antharas".to_string(),
            title: String::new(),
        });
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport valakas-exit", &mut out);
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x25));
        assert!(tp_coords(&packets_for(&out, 1)).is_none());

        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 7080,
            object_id: gk_oid,
            name: "Clarissa".to_string(),
            title: String::new(),
        });
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport antharas-exit", &mut out);
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x25));
        assert!(tp_coords(&packets_for(&out, 1)).is_none());

        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: ANTHARAS_EXIT_CUBE_NPC_ID,
            object_id: antharas_cube,
            name: "Teleport Cube Antharas".to_string(),
            title: String::new(),
        });
        let _ = state
            .hot_world
            .set_position(char_id as u32, (ax + 1000) as f32, ay as f32, az as f32);
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport antharas-exit", &mut out);
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x25));
        assert!(tp_coords(&packets_for(&out, 1)).is_none());
        let _ = state.hot_world.set_position(char_id as u32, ax as f32, ay as f32, az as f32);

        let prev_flags = state.hot_world.get_entity(char_id as u32).unwrap().flags;
        let _ = state.hot_world.set_flags(char_id as u32, prev_flags & !FLAG_ALIVE);
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport antharas-exit", &mut out);
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x25));
        assert!(tp_coords(&packets_for(&out, 1)).is_none());
        let _ = state.hot_world.set_flags(char_id as u32, prev_flags | FLAG_ALIVE);

        // Positive control: Antharas exit cube (12324) exits free even with karma > 0.
        state.sessions.get_mut(&1).unwrap().actor.as_mut().unwrap().karma = 200;
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport antharas-exit", &mut out);
        assert_eq!(tp_coords(&packets_for(&out, 1)), Some(ANTHARAS_EXIT_DEST));
        assert_eq!(pos_of(&state, char_id), ANTHARAS_EXIT_DEST);

        // Negative control: Valakas cube (8759) rejects Antharas exit key.
        let _ = state.hot_world.set_position(char_id as u32, vx as f32, vy as f32, vz as f32);
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: VALAKAS_EXIT_CUBE_NPC_ID,
            object_id: valakas_cube,
            name: "Teleport Cube Valakas".to_string(),
            title: String::new(),
        });
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport antharas-exit", &mut out);
        assert!(packets_for(&out, 1).iter().any(|p| p[0] == 0x25));
        assert!(tp_coords(&packets_for(&out, 1)).is_none());

        // Positive control: Valakas exit cube (8759) exits free to Goddard even with karma > 0.
        out.clear();
        runtime.on_html_link(&mut state, 1, "gatekeeper-teleport valakas-exit", &mut out);
        assert_eq!(tp_coords(&packets_for(&out, 1)), Some(VALAKAS_EXIT_DEST));
        assert_eq!(pos_of(&state, char_id), VALAKAS_EXIT_DEST);
        assert!(runtime
            .store
            .lock()
            .unwrap()
            .character_by_id(char_id)
            .unwrap()
            .items
            .is_empty());
    }

    #[test]
    fn outbound_teleport_defers_arrival_rejects_unsolicited_and_handles_fallback() {
        let (_temp, runtime) = setup_runtime();
        let mut wd = LoadedWorldData::minimal_builtin();
        wd.env_zones.mother_tree.push(l2_world_data::zones::MotherTreeZoneDef {
            id: 42,
            name: "tp_test_mt".to_string(),
            shape: l2_world_data::zones::PolygonZone::new(
                -4000,
                -2000,
                vec![
                    l2_world_data::zones::ZonePoint { x: 80_000, y: 147_000 },
                    l2_world_data::zones::ZonePoint { x: 85_000, y: 147_000 },
                    l2_world_data::zones::ZonePoint { x: 85_000, y: 150_000 },
                    l2_world_data::zones::ZonePoint { x: 80_000, y: 150_000 },
                ],
            ),
            affected_race: None,
            hp_regen_bonus: 2.0,
            mp_regen_bonus: 1.0,
            enter_msg_id: 114,
            leave_msg_id: 115,
        });
        let wd = Arc::new(wd);
        let mut state = runtime.state.lock().unwrap();
        let p1 = add_player_in_world(&runtime, &mut state, 1, "headless_1", "TpDefer1", -84_150, 244_693, -3_729, 0);
        let p2 = add_player_in_world(&runtime, &mut state, 2, "headless_2", "TpOrig2", -84_120, 244_693, -3_729, 0);
        let _p3 = add_player_in_world(&runtime, &mut state, 3, "headless_3", "TpDest3", 83_410, 147_950, -3_404, 0);
        let dest_npc = spawn_npc_in_world(&runtime.world_data, &mut state, 7080, 83_420, 147_940, -3_404);

        let mut init_out = Vec::new();
        refresh_all_aoi(&mut state, runtime.opts.aoi_radius, runtime.opts.show_monster_level, &mut init_out);
        assert!(state.sessions[&1].known_actors.contains(&p2));
        assert!(state.sessions[&2].known_actors.contains(&p1));

        // Unsolicited 0x30 (nothing pending) must be a complete no-op.
        let mut unsol_out = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut unsol_out);
        assert!(unsol_out.is_empty(), "unsolicited 0x30 must emit zero packets");

        // Teleport p1 to Giran beside p3 and Mother Tree zone.
        let before_ms = state.wall_clock.now_ms();
        let mut tp_out = Vec::new();
        assert!(teleport_to_with_deps(
            &wd,
            &runtime.store,
            &mut state,
            1,
            83_400,
            147_943,
            -3_404,
            0,
            false,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut tp_out,
        ));
        let p1_tp = packets_for(&tp_out, 1);
        let p2_tp = packets_for(&tp_out, 2);
        let p3_tp = packets_for(&tp_out, 3);
        assert!(p1_tp.iter().any(|p| p[0] == 0x28), "self receives 0x28");
        assert!(!p1_tp.iter().any(|p| matches!(p[0], 0x04 | 0x03 | 0x16 | 0x64)), "no dest packets before 0x30");
        assert!(!p2_tp.iter().any(|p| p[0] == 0x28), "departing viewer must not receive 0x28");
        assert!(p2_tp.iter().any(|p| p[0] == 0x12), "departing viewer receives DeleteObject 0x12");
        assert!(p3_tp.is_empty(), "destination viewer must not see pending actor before 0x30");
        assert!(state.sessions[&1].pending_appear.is_some());
        assert!(state.sessions[&1].teleport_pending_until_ms >= before_ms + TELEPORT_PENDING_TIMEOUT_MS);

        // Even an explicit refresh_all_aoi / sync_environmental_zones / notify_npc_spawned must skip pending actor.
        let mut tick_out = Vec::new();
        refresh_all_aoi(&mut state, runtime.opts.aoi_radius, runtime.opts.show_monster_level, &mut tick_out);
        super::super::aoi::notify_npc_spawned_to_nearby(&mut state, dest_npc, 83_420.0, 147_940.0, runtime.opts.aoi_radius, true, &mut tick_out);
        super::super::movement::sync_environmental_zones(&wd, &runtime.store, &mut state, 1, 83_400, 147_943, -3_404, before_ms, &mut tick_out);
        assert!(packets_for(&tick_out, 1).is_empty(), "pending session must receive zero AoI/env packets");
        assert!(!state.sessions[&3].known_actors.contains(&p1), "destination viewer must not add pending actor");

        // Fallback timer must NOT flush before TELEPORT_APPEAR_FALLBACK_TIMEOUT_MS.
        let mut early_out = Vec::new();
        assert_eq!(
            flush_expired_pending_teleports(
                &wd,
                &runtime.store,
                &mut state,
                before_ms + TELEPORT_PENDING_TIMEOUT_MS + 500,
                runtime.opts.aoi_radius,
                runtime.opts.show_monster_level,
                &mut early_out,
            ),
            0,
            "fallback must not race normal fade window"
        );
        assert!(early_out.is_empty());
        assert!(state.sessions[&1].pending_appear.is_some());

        // Fallback timer MUST flush once scaled deadline is reached (read exact deadline
        // to avoid flaking if WallClock ticks forward by 1ms inside begin_outbound_teleport).
        let fallback_window_ms =
            scaled_teleport_timeout_ms(TELEPORT_APPEAR_FALLBACK_TIMEOUT_MS, state.wall_clock.scale());
        let deadline_ms = state.sessions[&1].pending_appear.as_ref().unwrap().fallback_deadline_ms;
        assert!(deadline_ms >= before_ms.saturating_add(fallback_window_ms));
        let mut just_early = Vec::new();
        assert_eq!(
            flush_expired_pending_teleports(
                &wd,
                &runtime.store,
                &mut state,
                deadline_ms - 1,
                runtime.opts.aoi_radius,
                runtime.opts.show_monster_level,
                &mut just_early,
            ),
            0,
            "fallback must NOT flush 1ms before scaled deadline"
        );
        let mut late_out = Vec::new();
        assert_eq!(
            flush_expired_pending_teleports(
                &wd,
                &runtime.store,
                &mut state,
                deadline_ms,
                runtime.opts.aoi_radius,
                runtime.opts.show_monster_level,
                &mut late_out,
            ),
            1
        );
        assert!(state.sessions[&1].pending_appear.is_none());
        assert_eq!(state.sessions[&1].teleport_pending_until_ms, 0);
        let p1_late = packets_for(&late_out, 1);
        let p3_late = packets_for(&late_out, 3);
        assert!(p1_late.iter().any(|p| p[0] == 0x04), "fallback emits UserInfo 0x04");
        assert!(p1_late.iter().any(|p| p[0] == 0x16), "fallback emits dest NpcInfo 0x16");
        assert!(p1_late.iter().any(|p| p[0] == 0x64), "fallback syncs Mother Tree msg 114");
        assert!(p3_late.iter().any(|p| p[0] == 0x03), "fallback reveals actor CharInfo to dest viewer");

        // Second 0x30 after flush is unsolicited and must emit zero packets.
        let mut dup_out = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut dup_out);
        assert!(dup_out.is_empty(), "duplicate 0x30 after flush must emit zero packets");
    }

    #[test]
    fn double_teleport_preserves_summon_and_despawn_clears_pending_state() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = add_player_in_world(&runtime, &mut state, 1, "headless_1", "TpDbl1", -84_150, 244_693, -3_729, 0);
        let now_ms = state.wall_clock.now_ms();
        let def = runtime.world_data.skill_def(1111).expect("Summon Kat the Cat");
        let level_def = def.resolve_level_def(1).expect("lv1");
        let mut sum_out = Vec::new();
        let summon_id = super::super::summon::place_summon(
            &runtime.world_data,
            &mut state,
            1,
            p1,
            def,
            level_def,
            level_def.npc_id as u32,
            now_ms,
            runtime.opts.aoi_radius,
            &mut sum_out,
        )
        .expect("place_summon");

        let mut tp1_out = Vec::new();
        assert!(teleport_to_with_deps(
            &runtime.world_data, &runtime.store, &mut state, 1, -80_826, 149_775, -3_043, 0, false,
            runtime.opts.aoi_radius, runtime.opts.show_monster_level, &mut tp1_out,
        ));
        assert!(state.hot_world.get_entity(summon_id).is_none(), "summon detached after 1st tp");

        // Second teleport before 0x30 must NOT drop MovedSummonTravel.
        let mut tp2_out = Vec::new();
        assert!(teleport_to_with_deps(
            &runtime.world_data, &runtime.store, &mut state, 1, 83_400, 147_943, -3_404, 0, false,
            runtime.opts.aoi_radius, runtime.opts.show_monster_level, &mut tp2_out,
        ));
        let mut app_out = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app_out);
        let snap = state.hot_world.get_entity(summon_id).expect("summon must survive double teleport");
        assert!((f64::from(snap.x) - 83_400.0).abs() <= 100.0);
        assert!((f64::from(snap.y) - 147_943.0).abs() <= 100.0);
        assert_eq!(snap.z as i32, -3_404);

        // Despawn while pending must clear teleport_pending_until_ms, pending_appear, and awaiting_initial_appear.
        let mut tp3_out = Vec::new();
        assert!(teleport_to_with_deps(
            &runtime.world_data, &runtime.store, &mut state, 1, -80_826, 149_775, -3_043, 0, false,
            runtime.opts.aoi_radius, runtime.opts.show_monster_level, &mut tp3_out,
        ));
        state.sessions.get_mut(&1).unwrap().awaiting_initial_appear = true;
        assert!(state.sessions[&1].teleport_pending_until_ms > 0);
        assert!(state.sessions[&1].pending_appear.is_some());
        let mut despawn_out = Vec::new();
        super::super::session::despawn_session_actor(&mut state, &runtime.store, 1, &mut despawn_out);
        assert_eq!(state.sessions[&1].teleport_pending_until_ms, 0);
        assert!(state.sessions[&1].pending_appear.is_none());
        assert!(!state.sessions[&1].awaiting_initial_appear);
    }

    #[test]
    fn begin_outbound_teleport_emits_0x28_self_only_and_clears_origin_viewers() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = add_player_in_world(&runtime, &mut state, 1, "headless_1", "BypassSelf", -84_150, 244_693, -3_729, 0);
        let p2 = add_player_in_world(&runtime, &mut state, 2, "headless_2", "BypassView", -84_120, 244_693, -3_729, 0);
        let mut init_out = Vec::new();
        refresh_all_aoi(&mut state, runtime.opts.aoi_radius, runtime.opts.show_monster_level, &mut init_out);
        assert!(state.sessions[&1].known_actors.contains(&p2));
        assert!(state.sessions[&2].known_actors.contains(&p1));

        let mut out = Vec::new();
        begin_outbound_teleport(&mut state, 1, p1, 83_400, 147_943, -3_404, 0, false, &mut out);
        let self_pkts = packets_for(&out, 1);
        let view_pkts = packets_for(&out, 2);
        assert!(self_pkts.iter().any(|p| p[0] == 0x28));
        assert!(!self_pkts.iter().any(|p| p[0] == 0x04));
        assert!(!view_pkts.iter().any(|p| p[0] == 0x28));
        assert!(view_pkts.iter().any(|p| p[0] == 0x12));
        assert!(state.sessions[&1].pending_appear.is_some());
        assert!(state.sessions[&1].known_actors.is_empty());
        assert!(!state.sessions[&2].known_actors.contains(&p1));
    }

    #[test]
    fn restart_point_with_hp_thresholds_defers_user_info_and_arena_enter_defers_opponent() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = add_player_in_world(&runtime, &mut state, 1, "headless_1", "TpCond1", -84_150, 244_693, -3_729, 0);
        // Simulate non-empty hp_condition_thresholds (e.g. Rsk. Evasion / Final Frenzy) across death -> 70% revive.
        if let Some(actor) = state.sessions.get_mut(&1).and_then(|s| s.actor.as_mut()) {
            actor.hp_condition_thresholds = vec![0.3, 0.6];
        }
        let flags = state.hot_world.get_entity(p1 as u32).unwrap().flags;
        let _ = state.hot_world.set_flags(p1 as u32, flags & !FLAG_ALIVE);
        let snap = state.hot_world.get_entity(p1 as u32).unwrap();
        let _ = state.hot_world.set_vitals(p1 as u32, 0.0, snap.max_hp, snap.mp, snap.max_mp, 0.0, snap.max_cp);
        let mut rp_out = Vec::new();
        runtime.on_restart_point(&mut state, 1, 0, &mut rp_out);
        let pre_pkts = packets_for(&rp_out, 1);
        assert!(pre_pkts.iter().any(|p| p[0] == 0x28), "RestartPoint emits 0x28");
        assert!(
            !pre_pkts.iter().any(|p| p[0] == 0x04),
            "RestartPoint with hp_condition_thresholds must not emit UserInfo (0x04) before 0x28/0x30"
        );
        assert!(
            !pre_pkts.iter().any(|p| p[0] == 0xf3),
            "RestartPoint with hp_condition_thresholds must not emit EtcStatusUpdate (0xf3) before 0x30"
        );
        let mut rp_app = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut rp_app);
        assert!(packets_for(&rp_app, 1).iter().any(|p| p[0] == 0x04), "UserInfo arrives on 0x30");

        // Arena enter must defer opponent CharInfo (0x03) until 0x30.
        let mgr_oid = spawn_npc_in_world(&runtime.world_data, &mut state, 8225, 83_400, 147_943, -3_404);
        let _ = state.hot_world.set_position(p1 as u32, 83_400.0, 147_943.0, -3_404.0);
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 8225,
            object_id: mgr_oid,
            name: "Giran Arena Manager".to_string(),
            title: String::new(),
        });
        let mut arena_out = Vec::new();
        super::super::arena::handle_bypass_arena(&runtime, &mut state, 1, &["arena", "select"], &mut arena_out);
        arena_out.clear();
        super::super::arena::handle_bypass_arena(&runtime, &mut state, 1, &["arena", "enter"], &mut arena_out);
        let a_pkts = packets_for(&arena_out, 1);
        assert!(a_pkts.iter().any(|p| p[0] == 0x28), "arena enter emits 0x28");
        assert!(!a_pkts.iter().any(|p| p[0] == 0x03), "arena enter must not emit opponent CharInfo (0x03) before 0x30");
        let mut a_app = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut a_app);
        let a_app_pkts = packets_for(&a_app, 1);
        assert!(a_app_pkts.iter().any(|p| p[0] == 0x03), "arena opponent CharInfo (0x03) arrives on 0x30");
        assert!(a_app_pkts.iter().any(|p| p[0] == 0x04), "arena player UserInfo (0x04) arrives on 0x30");
    }

    #[test]
    fn pending_teleport_blocks_ground_item_spawn_aggro_and_preserves_pet_on_despawn() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = add_player_in_world(&runtime, &mut state, 1, "headless_1", "TpGuard1", 83_400, 147_943, -3_404, 0);
        let p2 = add_player_in_world(&runtime, &mut state, 2, "headless_2", "TpGuard2", 83_420, 147_943, -3_404, 0);
        let mut tp_out = Vec::new();
        assert!(teleport_to_with_deps(
            &runtime.world_data, &runtime.store, &mut state, 1, 83_400, 147_943, -3_404, 0, false,
            runtime.opts.aoi_radius, runtime.opts.show_monster_level, &mut tp_out,
        ));
        assert!(state.sessions[&1].pending_appear.is_some());

        // Ground item spawn fanout must skip pending player 1 while still notifying player 2.
        let mut gi_out = Vec::new();
        let gid = super::super::ground_items::spawn_ground_item_and_notify(
            &mut state,
            None,
            runtime.opts.aoi_radius,
            57,
            "Adena".to_string(),
            100,
            0,
            true,
            0.0,
            83_405,
            147_943,
            -3_404,
            &mut gi_out,
        );
        assert!(packets_for(&gi_out, 1).is_empty(), "pending session must not receive SpawnItem (0x0b)");
        assert!(packets_for(&gi_out, 2).iter().any(|p| p[0] == 0x0b), "visible session receives SpawnItem (0x0b)");
        assert!(!state.sessions[&1].known_ground_items.contains(&gid));

        // Hostile NPC aggro scan must skip pending player 1.
        let mob_id = spawn_npc_in_world(&runtime.world_data, &mut state, 1, 83_410, 147_943, -3_404);
        if let Some(snap) = state.hot_world.get_entity(mob_id) {
            let _ = state.hot_world.set_flags(mob_id, snap.flags | l2_hot_world_core::FLAG_HOSTILE);
        }
        assert!(state.hot_world.set_aggro_state(mob_id, 500.0, 0));
        let mut aggro_out = Vec::new();
        super::super::combat::tick_npc_aggro(&mut state, 1_000_000, &mut aggro_out);
        assert_eq!(
            state
                .npc_world
                .npcs
                .get(&mob_id)
                .and_then(|n| n.combat.as_ref().map(|c| c.target_id)),
            Some(p2 as u32),
            "hostile NPC must skip pending player 1 and aggro visible player 2"
        );

        // Pet persistence across disconnect while pending_appear holds moved_summon.
        let mut app_out = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app_out);
        let pet_item_obj_id = {
            let mut st = runtime.store.lock().unwrap();
            let items = st
                .add_item(
                    p1,
                    crate::persistence::AddItemSpec {
                        self_id: 2375,
                        name: "Wolf Collar".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap();
            items[0].id
        };
        let now_ms = state.wall_clock.now_ms();
        let def = runtime.world_data.skill_def(1111).expect("Summon Kat the Cat");
        let level_def = def.resolve_level_def(1).expect("lv1");
        let mut pet_out = Vec::new();
        let pet_id = super::super::summon::place_summon(
            &runtime.world_data,
            &mut state,
            1,
            p1,
            def,
            level_def,
            level_def.npc_id as u32,
            now_ms,
            runtime.opts.aoi_radius,
            &mut pet_out,
        )
        .expect("place_summon");
        let _ = state.hot_world.set_vitals(pet_id, 123.0, 400.0, 45.0, 100.0, 0.0, 0.0);
        if let Some(ps) = state.npc_world.summons.get_mut(&pet_id) {
            ps.is_pet = true;
            ps.control_item_id = Some(pet_item_obj_id);
            ps.pet_level = 15;
            ps.pet_exp = 777;
            ps.pet_fed = 55;
        }
        let mut tp_pet_out = Vec::new();
        assert!(teleport_to_with_deps(
            &runtime.world_data, &runtime.store, &mut state, 1, 83_500, 147_943, -3_404, 0, false,
            runtime.opts.aoi_radius, runtime.opts.show_monster_level, &mut tp_pet_out,
        ));
        assert!(state.npc_world.npcs.get(&pet_id).is_none(), "pet detached in pending_appear");
        let mut dc_out = Vec::new();
        super::super::session::despawn_session_actor(&mut state, &runtime.store, 1, &mut dc_out);
        let saved_pet = runtime
            .store
            .lock()
            .unwrap()
            .load_pet_data(pet_item_obj_id)
            .expect("load_pet_data")
            .expect("pet_data row must persist on disconnect while pending_appear");
        assert!((saved_pet.hp - 123.0).abs() <= 1.0, "saved pet hp={}", saved_pet.hp);
        assert!((saved_pet.mp - 45.0).abs() <= 1.0, "saved pet mp={}", saved_pet.mp);
        assert_eq!(saved_pet.exp, 777);
        assert_eq!(saved_pet.fed, 55);
    }

    #[test]
    fn unsummon_and_persist_while_pending_appear_saves_pet_deltas_and_clears_moved_summon() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = add_player_in_world(&runtime, &mut state, 1, "headless_1", "PetPend1", 83_400, 147_943, -3_404, 0);
        let pet_item_obj_id = {
            let mut st = runtime.store.lock().unwrap();
            let items = st
                .add_item(
                    p1,
                    crate::persistence::AddItemSpec {
                        self_id: 2375,
                        name: "Wolf Collar".to_string(),
                        amount: 1,
                        enchant: 0,
                        slot: 0,
                        stackable: false,
                    },
                )
                .unwrap();
            items[0].id
        };
        let now_ms = state.wall_clock.now_ms();
        let def = runtime.world_data.skill_def(1111).expect("Summon Kat the Cat");
        let level_def = def.resolve_level_def(1).expect("lv1");
        let mut pet_out = Vec::new();
        let pet_id = super::super::summon::place_summon(
            &runtime.world_data,
            &mut state,
            1,
            p1,
            def,
            level_def,
            level_def.npc_id as u32,
            now_ms,
            runtime.opts.aoi_radius,
            &mut pet_out,
        )
        .expect("place_summon");
        let _ = state.hot_world.set_vitals(pet_id, 147.0, 400.0, 61.0, 100.0, 0.0, 0.0);
        if let Some(ps) = state.npc_world.summons.get_mut(&pet_id) {
            ps.is_pet = true;
            ps.control_item_id = Some(pet_item_obj_id);
            ps.pet_level = 19;
            ps.pet_exp = 9_876;
            ps.pet_sp = 432;
            ps.pet_fed = 44;
            ps.pet_name = "Biscuit".to_string();
            ps.pet_inventory.push(crate::persistence::PetInventoryItemRecord {
                id: 900_001,
                self_id: 2515,
                name: "Wolf Food".to_string(),
                amount: 7,
                enchant: 0,
                equipped: false,
            });
        }

        let mut tp_out = Vec::new();
        assert!(teleport_to_with_deps(
            &runtime.world_data, &runtime.store, &mut state, 1, 83_500, 147_943, -3_404, 0, false,
            runtime.opts.aoi_radius, runtime.opts.show_monster_level, &mut tp_out,
        ));
        assert!(state.npc_world.npcs.get(&pet_id).is_none(), "pet must be detached");
        assert!(state.hot_world.get_entity(pet_id).is_none(), "pet must be absent from hot_world");
        assert_eq!(
            state.sessions[&1]
                .pending_appear
                .as_ref()
                .and_then(|p| p.moved_summon.as_ref())
                .map(|m| m.npc_id()),
            Some(pet_id)
        );

        // Direct persist_pet_state_checked while detached must write full pet_data.
        super::super::summon::persist_pet_state_checked(&runtime.store, &state, pet_id)
            .expect("persist while detached");
        let saved_mid = runtime
            .store
            .lock()
            .unwrap()
            .load_pet_data(pet_item_obj_id)
            .expect("load_pet_data")
            .expect("pet_data row while detached");
        assert!((saved_mid.hp - 147.0).abs() <= 1.0);
        assert_eq!(saved_mid.exp, 9_876);

        // Mutate EXP/SP/HP-related fields after teleport, then unsummon via owner path (Olympiad / death).
        if let Some(ps) = state.npc_world.summons.get_mut(&pet_id) {
            ps.pet_exp = 12_345;
            ps.pet_sp = 654;
            ps.pet_fed = 33;
        }
        let mut uns_out = Vec::new();
        super::super::summon::unsummon_for_owner_with_store(
            &mut state,
            p1,
            Some(&runtime.store),
            &mut uns_out,
        );
        assert!(
            state.sessions[&1].pending_appear.as_ref().unwrap().moved_summon.is_none(),
            "unsummon must clear pending_appear.moved_summon"
        );
        assert!(state.npc_world.owner_to_summon.get(&p1).is_none());
        assert!(state.npc_world.summons.get(&pet_id).is_none());
        let saved = runtime
            .store
            .lock()
            .unwrap()
            .load_pet_data(pet_item_obj_id)
            .expect("load_pet_data")
            .expect("pet_data row after unsummon while pending");
        assert!((saved.hp - 147.0).abs() <= 1.0, "saved hp={}", saved.hp);
        assert!((saved.mp - 61.0).abs() <= 1.0, "saved mp={}", saved.mp);
        assert_eq!(saved.exp, 12_345);
        assert_eq!(saved.sp, 654);
        assert_eq!(saved.fed, 33);
        assert_eq!(saved.name, "Biscuit");
        assert_eq!(saved.inventory.len(), 1);
        assert_eq!(saved.inventory[0].self_id, 2515);
        assert_eq!(saved.inventory[0].amount, 7);

        let mut app_out = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app_out);
        assert!(state.hot_world.get_entity(pet_id).is_none(), "unsummoned pet must not reappear on 0x30");
    }

    #[test]
    fn armor_set_change_while_pending_appear_flushes_skills_list_on_appearing() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = add_player_in_world(&runtime, &mut state, 1, "headless_1", "SetPend1", 83_400, 147_943, -3_404, 0);
        // Wooden Breastplate (23), Wooden Gaiters (2386), Wooden Helmet (43) -> skill 3500.
        let mut obj_ids = Vec::new();
        {
            let mut st = runtime.store.lock().unwrap();
            for (self_id, name) in [(23, "Wooden Breastplate"), (2386, "Wooden Gaiters"), (43, "Wooden Helmet")] {
                let added = st
                    .add_item(
                        p1,
                        crate::persistence::AddItemSpec {
                            self_id,
                            name: name.to_string(),
                            amount: 1,
                            enchant: 0,
                            slot: 0,
                            stackable: false,
                        },
                    )
                    .unwrap();
                obj_ids.push(added[0].id);
            }
        }
        let mut tp_out = Vec::new();
        assert!(teleport_to_with_deps(
            &runtime.world_data, &runtime.store, &mut state, 1, 83_500, 147_943, -3_404, 0, false,
            runtime.opts.aoi_radius, runtime.opts.show_monster_level, &mut tp_out,
        ));
        assert!(state.sessions[&1].pending_appear.is_some());

        // Equip full Wooden set while pending_appear is active.
        let mut eq_out = Vec::new();
        for oid in &obj_ids {
            runtime.on_use_item(&mut state, 1, *oid as i32, &mut eq_out);
        }
        assert!(
            !packets_for(&eq_out, 1).iter().any(|p| p[0] == 0x58),
            "SkillsList (0x58) must be deferred while pending_appear is active"
        );
        assert!(
            state.sessions[&1].pending_appear.as_ref().unwrap().needs_skills_list,
            "pending_appear.needs_skills_list must be set on armor-set change"
        );

        let decode_skill_ids = |pkt: &[u8]| -> Vec<i32> {
            let mut r = l2_c4_protocol::wire::PacketReader::new(pkt);
            let n = r.read_d().unwrap_or(0);
            let mut ids = Vec::new();
            for _ in 0..n {
                let _passive = r.read_d().unwrap_or(0);
                let _lvl = r.read_d().unwrap_or(0);
                ids.push(r.read_d().unwrap_or(0));
            }
            ids
        };

        // On Appearing (0x30), SkillsList (0x58) must arrive including Wooden Set skill 3500.
        let mut app_out = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app_out);
        let skills_pkts: Vec<Vec<u8>> = packets_for(&app_out, 1)
            .into_iter()
            .filter(|p| p[0] == 0x58)
            .collect();
        assert_eq!(skills_pkts.len(), 1, "expected exactly one SkillsList (0x58) on 0x30");
        assert!(decode_skill_ids(&skills_pkts[0]).contains(&3500), "missing armor-set skill 3500");

        // Now teleport again and unequip Wooden Breastplate (23) while pending -> skill 3500 removed on 0x30.
        let mut tp2_out = Vec::new();
        assert!(teleport_to_with_deps(
            &runtime.world_data, &runtime.store, &mut state, 1, 83_600, 147_943, -3_404, 0, false,
            runtime.opts.aoi_radius, runtime.opts.show_monster_level, &mut tp2_out,
        ));
        let mut uneq_out = Vec::new();
        runtime.on_use_item(&mut state, 1, obj_ids[0] as i32, &mut uneq_out);
        assert!(state.sessions[&1].pending_appear.as_ref().unwrap().needs_skills_list);
        let mut app2_out = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app2_out);
        let skills_pkts2: Vec<Vec<u8>> = packets_for(&app2_out, 1)
            .into_iter()
            .filter(|p| p[0] == 0x58)
            .collect();
        assert_eq!(skills_pkts2.len(), 1, "expected one SkillsList (0x58) on 0x30 after unequip");
        assert!(!decode_skill_ids(&skills_pkts2[0]).contains(&3500), "skill 3500 should be removed");
    }

    #[test]
    fn teleporting_out_of_arena_clears_duel_and_suppresses_ghost_opponent_on_appearing() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = add_player_in_world(&runtime, &mut state, 1, "headless_1", "ArenaTp1", 73_579, 142_709, -3_768, 0);
        let mgr_oid = spawn_npc_in_world(&runtime.world_data, &mut state, 8225, 73_579, 142_709, -3_768);
        state.sessions.get_mut(&1).unwrap().active_npc_talk = Some(ActiveNpcTalk {
            self_id: 8225,
            object_id: mgr_oid,
            name: "Giran Arena Manager".to_string(),
            title: String::new(),
        });

        let mut arena_out = Vec::new();
        super::super::arena::handle_bypass_arena(&runtime, &mut state, 1, &["arena", "select"], &mut arena_out);
        let opp_id = state.arena_duel.as_ref().unwrap().opponent_id;
        super::super::arena::handle_bypass_arena(&runtime, &mut state, 1, &["arena", "enter"], &mut arena_out);
        let mut app_in = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app_in);
        let in_pkts = packets_for(&app_in, 1);
        assert!(in_pkts.iter().any(|p| p[0] == 0x03), "positive control: opponent CharInfo inside arena");
        assert!(in_pkts.iter().any(|p| p[0] == 0x0e), "positive control: opponent StatusUpdate inside arena");

        // Unrelated teleport outside Giran Arena (Gatekeeper/SoE/admin teleport).
        let mut tp_out = Vec::new();
        assert!(teleport_to_with_deps(
            &runtime.world_data, &runtime.store, &mut state, 1, 83_400, 147_943, -3_404, 0, false,
            runtime.opts.aoi_radius, runtime.opts.show_monster_level, &mut tp_out,
        ));
        assert!(state.arena_duel.is_none(), "leaving arena via teleport must clear active duel");
        assert!(state.hot_world.get_entity(opp_id).is_none(), "leaving arena must despawn opponent");

        let mut app_out = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app_out);
        let out_pkts = packets_for(&app_out, 1);
        assert!(
            !out_pkts.iter().any(|p| p[0] == 0x03),
            "no ghost opponent CharInfo (0x03) after teleporting outside arena"
        );
        assert!(
            !out_pkts.iter().any(|p| {
                p[0] == 0x0e
                    && p.len() >= 5
                    && u32::from_le_bytes([p[1], p[2], p[3], p[4]]) == opp_id
            }),
            "no ghost opponent StatusUpdate (0x0e) after teleporting outside arena"
        );

        // Non-InWorld guard on begin_outbound_teleport must be a safe no-op.
        state.sessions.get_mut(&1).unwrap().phase = ConnPhase::Lobby;
        let mut lobby_out = Vec::new();
        begin_outbound_teleport(&mut state, 1, p1, 83_500, 147_943, -3_404, 0, false, &mut lobby_out);
        assert!(lobby_out.is_empty());
        assert!(state.sessions[&1].pending_appear.is_none());

        // Defensive flush guard: even if arena_duel stayed set while player position is outside arena,
        // flush_pending_opponent_char_info emits nothing.
        state.sessions.get_mut(&1).unwrap().phase = ConnPhase::InWorld;
        state.arena_duel = Some(super::super::arena::ActiveArenaDuel {
            state: l2_hot_world_core::arena::ArenaDuelState::Ready,
            player_id: p1 as u32,
            char_id: p1,
            opponent_id: 99_001,
            opponent_name: "Ghost".to_string(),
            opponent_level: 10,
            opponent_class_id: 0,
            opponent_race: 0,
            opponent_sex: 0,
            opponent_max_hp: 1000.0,
            opponent_max_mp: 500.0,
            opponent_max_cp: 200.0,
            opponent_cp: 200.0,
            entered_arena: true,
            prepared_at_ms: 0,
            buff_mode: super::super::arena::ArenaBuffMode::None,
            arena_death: false,
            return_pos: None,
        });
        let _ = state.hot_world.upsert_entity(EntitySpec {
            entity_id: 99_001,
            flags: FLAG_ALIVE,
            hp: 1000.0, max_hp: 1000.0, mp: 500.0, max_mp: 500.0, cp: 200.0, max_cp: 200.0,
            hp_regen: 0.0, mp_regen: 0.0, cp_regen: 0.0,
            x: 73_000.0, y: 142_900.0, z: -3_700.0, move_speed: 120.0,
            aggro_radius: 0.0, aggro_eligible_at_ms: 0, lod_tier: 0,
        });
        let mut flush_out = Vec::new();
        super::super::arena::flush_pending_opponent_char_info(&mut state, 1, &mut flush_out);
        assert!(flush_out.is_empty(), "flush_pending_opponent_char_info must skip player outside arena");
    }

    #[test]
    fn progression_and_admin_changes_while_pending_appear_defer_packets_until_appearing() {
        let decode_ui_level_exp_sp = |body: &[u8]| -> (i32, i32, i32) {
            assert_eq!(body[0], 0x04);
            let mut r = PacketReader::new(body);
            for _ in 0..5 {
                let _ = r.read_d().unwrap(); // locX, locY, locZ, boat, actorId
            }
            let _ = r.read_s().unwrap(); // name
            let ints: Vec<i32> = (0..16).map(|_| r.read_d().unwrap()).collect();
            (ints[3], ints[4], ints[15]) // level, exp, sp
        };
        let has_premature = |cmds: &[OutboundCmd]| -> bool {
            packets_for(cmds, 1)
                .iter()
                .any(|p| matches!(p[0], 0x03 | 0x04 | 0x0e | 0x2d | 0x58 | 0xf3))
        };

        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = add_player_in_world(
            &runtime,
            &mut state,
            1,
            "headless_1",
            "ProgPend1",
            83_400,
            147_943,
            -3_404,
            0,
        );
        state.sessions.get_mut(&1).unwrap().active_admin_panel = true;
        let now_ms = state.wall_clock.now_ms();

        // 1. Non-level-up EXP grant while pending_appear is active.
        let mut tp_out = Vec::new();
        assert!(teleport_to_with_deps(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            83_500,
            147_943,
            -3_404,
            0,
            false,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut tp_out,
        ));
        assert!(state.sessions[&1].pending_appear.is_some());
        runtime
            .store
            .lock()
            .unwrap()
            .record_experience(p1, 1, 42, 0, true)
            .unwrap();
        let mut exp_out = Vec::new();
        super::super::progression::send_exp_change_actor_refresh(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            p1,
            now_ms,
            &mut exp_out,
        );
        assert!(
            !has_premature(&exp_out),
            "EXP refresh must suppress 0x04/0x0e/0x2d while pending_appear"
        );
        let mut app1 = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app1);
        let ui1 = packets_for(&app1, 1)
            .into_iter()
            .find(|p| p[0] == 0x04)
            .expect("UserInfo (0x04) on Appearing after EXP grant");
        assert_eq!(decode_ui_level_exp_sp(&ui1).1, 42);

        // 2. Level-up sequence while pending_appear is active.
        let mut tp2 = Vec::new();
        assert!(teleport_to_with_deps(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            83_600,
            147_943,
            -3_404,
            0,
            false,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut tp2,
        ));
        runtime
            .store
            .lock()
            .unwrap()
            .record_experience(p1, 5, 1_500, 100, true)
            .unwrap();
        let mut lvl_out = Vec::new();
        assert!(super::super::progression::apply_level_up_sequence(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            p1,
            0,
            5,
            &mut lvl_out,
        ));
        assert!(
            !has_premature(&lvl_out),
            "level-up must suppress 0x04/0x0e/0x2d/0x58/0xf3 while pending_appear"
        );
        assert!(
            state.sessions[&1].pending_appear.as_ref().unwrap().needs_skills_list,
            "level-up must mark needs_skills_list"
        );
        let mut app2 = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app2);
        let app2_pkts = packets_for(&app2, 1);
        let ui2 = app2_pkts
            .iter()
            .find(|p| p[0] == 0x04)
            .expect("UserInfo (0x04) on Appearing after level-up");
        assert_eq!(decode_ui_level_exp_sp(ui2).0, 5);
        assert!(
            app2_pkts.iter().any(|p| p[0] == 0x58),
            "SkillsList (0x58) must flush on Appearing after level-up"
        );

        // 3. admin-set-level, admin-give-sp, and restore_on_resurrection while pending_appear is active.
        let mut tp3 = Vec::new();
        assert!(teleport_to_with_deps(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            83_700,
            147_943,
            -3_404,
            0,
            false,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut tp3,
        ));
        let mut adm_out = Vec::new();
        super::super::admin::handle_bypass_admin_set_level(
            &runtime,
            &mut state,
            1,
            &["admin-set-level", "25"],
            &mut adm_out,
        );
        assert!(
            !has_premature(&adm_out),
            "admin-set-level must suppress 0x03/0x04/0x0e/0x2d/0x58/0xf3 while pending_appear"
        );
        assert!(state.sessions[&1].pending_appear.as_ref().unwrap().needs_skills_list);

        let mut sp_out = Vec::new();
        super::super::admin::handle_bypass_admin_give_sp(
            &runtime,
            &mut state,
            1,
            &["admin-give-sp", "ProgPend1", "5000"],
            &mut sp_out,
        );
        assert!(
            !has_premature(&sp_out),
            "admin-give-sp must suppress 0x04 while pending_appear"
        );

        let mut res_out = Vec::new();
        let _ = super::super::death::restore_on_resurrection(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            p1,
            70.0,
            &mut res_out,
        );
        assert!(
            !has_premature(&res_out),
            "restore_on_resurrection must suppress 0x04 while pending_appear"
        );

        let mut app3 = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app3);
        let app3_pkts = packets_for(&app3, 1);
        let ui3 = app3_pkts
            .iter()
            .find(|p| p[0] == 0x04)
            .expect("UserInfo (0x04) on Appearing after admin changes");
        let (lv3, _, sp3) = decode_ui_level_exp_sp(ui3);
        assert_eq!(lv3, 25);
        assert!(sp3 >= 5_000, "expected SP >= 5000 after admin-give-sp, got {sp3}");
        assert!(
            app3_pkts.iter().any(|p| p[0] == 0x58),
            "SkillsList (0x58) must flush on Appearing after admin-set-level"
        );

        // Positive control: when NOT pending_appear, packets are emitted immediately.
        let mut live_exp_out = Vec::new();
        super::super::progression::send_exp_change_actor_refresh(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            p1,
            now_ms,
            &mut live_exp_out,
        );
        let live_exp_pkts = packets_for(&live_exp_out, 1);
        assert!(live_exp_pkts.iter().any(|p| p[0] == 0x04));
        assert!(live_exp_pkts.iter().any(|p| p[0] == 0x0e));

        let mut live_adm_out = Vec::new();
        super::super::admin::handle_bypass_admin_set_level(
            &runtime,
            &mut state,
            1,
            &["admin-set-level", "26"],
            &mut live_adm_out,
        );
        let live_adm_pkts = packets_for(&live_adm_out, 1);
        assert!(live_adm_pkts.iter().any(|p| p[0] == 0x04));
        assert!(live_adm_pkts.iter().any(|p| p[0] == 0x0e));
        assert!(live_adm_pkts.iter().any(|p| p[0] == 0x2d));
        assert!(live_adm_pkts.iter().any(|p| p[0] == 0x58));
    }

    #[test]
    fn teleport_appear_fallback_timeout_scales_with_world_time_scale() {
        // Constants stay distinct.
        assert_eq!(TELEPORT_PENDING_TIMEOUT_MS, 1_000);
        assert_eq!(TELEPORT_APPEAR_FALLBACK_TIMEOUT_MS, 10_000);

        // Shared helper: exact 1x, 100x, fractional ceil(), and clamp/non-finite guards.
        assert_eq!(scaled_teleport_timeout_ms(TELEPORT_PENDING_TIMEOUT_MS, 1.0), 1_000);
        assert_eq!(scaled_teleport_timeout_ms(TELEPORT_APPEAR_FALLBACK_TIMEOUT_MS, 1.0), 10_000);
        assert_eq!(scaled_teleport_timeout_ms(TELEPORT_PENDING_TIMEOUT_MS, 100.0), 100_000);
        assert_eq!(scaled_teleport_timeout_ms(TELEPORT_APPEAR_FALLBACK_TIMEOUT_MS, 100.0), 1_000_000);
        assert_eq!(
            scaled_teleport_timeout_ms(TELEPORT_APPEAR_FALLBACK_TIMEOUT_MS, 1.00004),
            10_001,
            "ceil() must round 10_000.4 up to 10_001 instead of truncating"
        );
        assert_eq!(scaled_teleport_timeout_ms(TELEPORT_PENDING_TIMEOUT_MS, 1.0004), 1_001);
        assert_eq!(scaled_teleport_timeout_ms(TELEPORT_APPEAR_FALLBACK_TIMEOUT_MS, 1.0004), 10_004);
        assert_eq!(scaled_teleport_timeout_ms(TELEPORT_APPEAR_FALLBACK_TIMEOUT_MS, 0.2), 10_000);
        assert_eq!(scaled_teleport_timeout_ms(TELEPORT_APPEAR_FALLBACK_TIMEOUT_MS, 250.0), 1_000_000);
        assert_eq!(scaled_teleport_timeout_ms(TELEPORT_APPEAR_FALLBACK_TIMEOUT_MS, f64::NAN), 10_000);
        assert_eq!(scaled_teleport_timeout_ms(TELEPORT_APPEAR_FALLBACK_TIMEOUT_MS, f64::INFINITY), 10_000);

        let (_temp, runtime) = setup_runtime();
        let wd = Arc::clone(&runtime.world_data);
        let mut state = runtime.state.lock().unwrap();
        let _p1 = add_player_in_world(
            &runtime,
            &mut state,
            1,
            "headless_1",
            "ScaleTp1",
            83_400,
            147_943,
            -3_404,
            0,
        );

        // 100x wall clock: fallback deadline is 1_000_000 scaled ms (10 real seconds), never 10_000 (100 real ms).
        state.wall_clock = l2_sim_clock::WallClock::with_scale(100.0);
        let before_100 = state.wall_clock.now_ms();
        let mut tp_out = Vec::new();
        assert!(teleport_to_with_deps(
            &wd,
            &runtime.store,
            &mut state,
            1,
            83_500,
            147_943,
            -3_404,
            0,
            false,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut tp_out,
        ));
        let after_100 = state.wall_clock.now_ms();
        let deadline_100 = state.sessions[&1].pending_appear.as_ref().unwrap().fallback_deadline_ms;
        assert!(
            deadline_100 >= before_100.saturating_add(1_000_000)
                && deadline_100 <= after_100.saturating_add(1_000_000),
            "100x fallback deadline mismatch: before={before_100} after={after_100} deadline={deadline_100}"
        );
        let mut early_out = Vec::new();
        assert_eq!(
            flush_expired_pending_teleports(
                &wd,
                &runtime.store,
                &mut state,
                before_100 + 10_000,
                runtime.opts.aoi_radius,
                runtime.opts.show_monster_level,
                &mut early_out,
            ),
            0,
            "old unscaled 10_000ms deadline must NOT flush at worldTimeScale=100"
        );
        assert_eq!(
            flush_expired_pending_teleports(
                &wd,
                &runtime.store,
                &mut state,
                deadline_100 - 1,
                runtime.opts.aoi_radius,
                runtime.opts.show_monster_level,
                &mut early_out,
            ),
            0,
            "fallback must NOT flush 1ms before scaled deadline"
        );
        assert!(early_out.is_empty());
        assert!(state.sessions[&1].pending_appear.is_some());

        let mut fire_out = Vec::new();
        assert_eq!(
            flush_expired_pending_teleports(
                &wd,
                &runtime.store,
                &mut state,
                deadline_100,
                runtime.opts.aoi_radius,
                runtime.opts.show_monster_level,
                &mut fire_out,
            ),
            1,
            "fallback MUST flush exactly at scaled deadline"
        );
        assert!(state.sessions[&1].pending_appear.is_none());
        assert_eq!(state.sessions[&1].teleport_pending_until_ms, 0);

        // Fractional scale (1.00004): 10_000 * 1.00004 = 10_000.4 -> ceil = 10_001.
        state.wall_clock = l2_sim_clock::WallClock::with_scale(1.00004);
        let before_frac = state.wall_clock.now_ms();
        let mut tp_frac = Vec::new();
        assert!(teleport_to_with_deps(
            &wd,
            &runtime.store,
            &mut state,
            1,
            83_600,
            147_943,
            -3_404,
            0,
            false,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut tp_frac,
        ));
        let deadline_frac = state.sessions[&1].pending_appear.as_ref().unwrap().fallback_deadline_ms;
        assert!(
            deadline_frac >= before_frac.saturating_add(10_001),
            "fractional scale must round fallback deadline up via ceil()"
        );
        let mut frac_early = Vec::new();
        assert_eq!(
            flush_expired_pending_teleports(
                &wd,
                &runtime.store,
                &mut state,
                deadline_frac - 1,
                runtime.opts.aoi_radius,
                runtime.opts.show_monster_level,
                &mut frac_early,
            ),
            0,
            "fractional fallback must NOT flush 1ms before ceil deadline"
        );
        let mut frac_fire = Vec::new();
        assert_eq!(
            flush_expired_pending_teleports(
                &wd,
                &runtime.store,
                &mut state,
                deadline_frac,
                runtime.opts.aoi_radius,
                runtime.opts.show_monster_level,
                &mut frac_fire,
            ),
            1
        );
        assert!(state.sessions[&1].pending_appear.is_none());
    }

    #[test]
    fn deferred_shortcuts_storage_status_and_admin_packets_flush_on_appearing() {
        let is_ex_storage = |p: &[u8]| -> bool {
            p.len() >= 3 && p[0] == 0xfe && u16::from_le_bytes([p[1], p[2]]) == 0x2e
        };
        let decode_add_shortcut = |p: &[u8]| -> (i32, i32, i32, i32) {
            let mut r = PacketReader::new(p);
            let kind = r.read_d().unwrap();
            let slot = r.read_d().unwrap();
            let id = r.read_d().unwrap();
            let level = if kind == 2 { r.read_d().unwrap() } else { 0 };
            (kind, slot, id, level)
        };
        let decode_status_attrs = |p: &[u8]| -> Vec<(i32, i32)> {
            let mut r = PacketReader::new(p);
            let _oid = r.read_d().unwrap();
            let count = r.read_d().unwrap();
            (0..count)
                .map(|_| (r.read_d().unwrap(), r.read_d().unwrap()))
                .collect()
        };
        let has_deferred = |cmds: &[OutboundCmd]| -> bool {
            packets_for(cmds, 1).iter().any(|p| {
                matches!(p[0], 0x03 | 0x04 | 0x0e | 0x16 | 0x2d | 0x44 | 0x58 | 0xb5 | 0xee | 0xf3)
                    || is_ex_storage(p)
            })
        };

        let (_temp, mut runtime) = setup_runtime();
        runtime.opts.allow_direct_zero_auth = true;
        let mut state = runtime.state.lock().unwrap();
        let p1 = add_player_in_world(
            &runtime,
            &mut state,
            1,
            "headless_1",
            "DefPkt1",
            83_400,
            147_943,
            -3_404,
            0,
        );
        state.sessions.get_mut(&1).unwrap().active_admin_panel = true;
        state.sim.config.general.auto_learn_skills = true;
        // Register active skill shortcut (Power Strike 3, slot 0) and non-skill shortcut (slot 1).
        {
            let mut st = runtime.store.lock().unwrap();
            st.set_shortcut(
                p1,
                &crate::persistence::NewShortcutSpec {
                    id: 3,
                    kind: 2,
                    slot: 0,
                    unknown: 0,
                },
            )
            .unwrap();
            st.set_shortcut(
                p1,
                &crate::persistence::NewShortcutSpec {
                    id: 1060,
                    kind: 1,
                    slot: 1,
                    unknown: 0,
                },
            )
            .unwrap();
        }

        // 1. Level-up while pending_appear defers UserInfo, SkillsList, AddShortcut,
        //    ExStorageMaxCount, and StatusUpdate; back-to-back teleport preserves all flags.
        let mut tp1 = Vec::new();
        assert!(teleport_to_with_deps(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            83_500,
            147_943,
            -3_404,
            0,
            false,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut tp1,
        ));
        runtime
            .store
            .lock()
            .unwrap()
            .record_experience(p1, 10, 20_000, 500, true)
            .unwrap();
        let mut lvl_out = Vec::new();
        assert!(super::super::progression::apply_level_up_sequence(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            p1,
            0,
            10,
            &mut lvl_out,
        ));
        assert!(!has_deferred(&lvl_out), "level-up leaked deferred packets before 0x30");
        {
            let pending = state.sessions[&1].pending_appear.as_ref().unwrap();
            assert!(pending.needs_skills_list);
            assert!(pending.needs_shortcut_refresh);
            assert!(pending.needs_ex_storage_max_count);
            assert_eq!(pending.needs_status_update, Some(true));
        }

        // Back-to-back teleport must preserve all deferred flags, and admin-restore-mp
        // must NOT downgrade needs_status_update from Some(true) to Some(false).
        let mut tp2 = Vec::new();
        assert!(teleport_to_with_deps(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            83_600,
            147_943,
            -3_404,
            0,
            false,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut tp2,
        ));
        let snap = state.hot_world.get_entity(p1 as u32).unwrap();
        let _ = state
            .hot_world
            .set_vitals(p1 as u32, snap.hp, snap.max_hp, 1.0, snap.max_mp, snap.cp, snap.max_cp);
        let mut mp_out = Vec::new();
        super::super::admin::handle_bypass_admin_restore_mp(
            &runtime,
            &mut state,
            1,
            &["admin-restore-mp"],
            &mut mp_out,
        );
        assert!(!has_deferred(&mp_out), "admin-restore-mp leaked StatusUpdate before 0x30");
        assert!(
            (state.hot_world.get_entity(p1 as u32).unwrap().mp - snap.max_mp).abs() < 0.01,
            "admin-restore-mp must still mutate hot_world MP immediately"
        );
        {
            let pending = state.sessions[&1].pending_appear.as_ref().unwrap();
            assert!(pending.needs_skills_list);
            assert!(pending.needs_shortcut_refresh);
            assert!(pending.needs_ex_storage_max_count);
            assert_eq!(pending.needs_status_update, Some(true));
        }

        let mut app1 = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app1);
        let pkts1 = packets_for(&app1, 1);
        let pos_ui = pkts1.iter().position(|p| p[0] == 0x04).expect("UserInfo 0x04 on 0x30");
        let pos_sl = pkts1.iter().position(|p| p[0] == 0x58).expect("SkillsList 0x58 on 0x30");
        let pos_sc = pkts1.iter().position(|p| p[0] == 0x44).expect("AddShortcut 0x44 on 0x30");
        let pos_ex = pkts1.iter().position(|p| is_ex_storage(p)).expect("ExStorageMaxCount on 0x30");
        let pos_su = pkts1.iter().position(|p| p[0] == 0x0e).expect("StatusUpdate 0x0e on 0x30");
        assert!(
            pos_ui < pos_sl && pos_sl < pos_sc && pos_sc < pos_ex && pos_ex < pos_su,
            "expected order 0x04 < 0x58 < 0x44 < ExStorageMaxCount < 0x0e, got ui={pos_ui} sl={pos_sl} sc={pos_sc} ex={pos_ex} su={pos_su}"
        );
        let sc_pkts: Vec<(i32, i32, i32, i32)> = pkts1
            .iter()
            .filter(|p| p[0] == 0x44)
            .map(|p| decode_add_shortcut(p))
            .collect();
        let expected_ps_lv = runtime
            .store
            .lock()
            .unwrap()
            .skills_for_character(p1)
            .into_iter()
            .find(|&(id, _, _)| id == 3)
            .expect("Power Strike (3) learned at Lv10 with auto_learn_skills")
            .1;
        assert_eq!(sc_pkts.len(), 1, "only kind==2 active skill shortcut must refresh");
        assert_eq!((sc_pkts[0].0, sc_pkts[0].1, sc_pkts[0].2, sc_pkts[0].3), (2, 0, 3, expected_ps_lv));
        assert!(expected_ps_lv >= 2, "expected upgraded Power Strike level on shortcut, got {expected_ps_lv}");
        let su_attrs = decode_status_attrs(&pkts1[pos_su]);
        assert_eq!(su_attrs.len(), 22, "full StatusUpdate must include EXP/load attrs");
        assert_eq!(su_attrs.iter().find(|&&(a, _)| a == 0x01).map(|&(_, v)| v), Some(10));
        assert_eq!(
            su_attrs.iter().find(|&&(a, _)| a == 0x0b).map(|&(_, v)| v),
            Some(snap.max_mp.round() as i32)
        );

        // 2. admin-restore-mp upgrades Some(false) -> Some(true) so CP (0x21/0x22) and MP (0x0b)
        //    all flush freshly on 0x30 (send_full_status_update only emits CP when include_exp_and_load=true).
        let mut tp_mp = Vec::new();
        assert!(teleport_to_with_deps(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            83_650,
            147_943,
            -3_404,
            0,
            false,
            runtime.opts.aoi_radius,
            runtime.opts.show_monster_level,
            &mut tp_mp,
        ));
        let snap_mp = state.hot_world.get_entity(p1 as u32).unwrap();
        let _ = state.hot_world.set_vitals(
            p1 as u32,
            snap_mp.hp,
            snap_mp.max_hp,
            5.0,
            snap_mp.max_mp,
            snap_mp.cp,
            snap_mp.max_cp,
        );
        super::super::progression::mark_pending_status_update(&mut state, 1, false);
        assert_eq!(state.sessions[&1].pending_appear.as_ref().unwrap().needs_status_update, Some(false));
        let mut mp_only_out = Vec::new();
        super::super::admin::handle_bypass_admin_restore_mp(
            &runtime,
            &mut state,
            1,
            &["admin-restore-mp"],
            &mut mp_only_out,
        );
        assert!(!has_deferred(&mp_only_out));
        assert_eq!(state.sessions[&1].pending_appear.as_ref().unwrap().needs_status_update, Some(true));
        let mut app_mp = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app_mp);
        let mp_su = packets_for(&app_mp, 1)
            .into_iter()
            .find(|p| p[0] == 0x0e)
            .expect("StatusUpdate 0x0e on 0x30 after admin-restore-mp");
        let mp_attrs = decode_status_attrs(&mp_su);
        assert_eq!(
            mp_attrs.iter().find(|&&(a, _)| a == 0x0b).map(|&(_, v)| v),
            Some(snap_mp.max_mp.round() as i32)
        );
        assert!(mp_attrs.iter().any(|&(a, _)| a == 0x21));
        assert!(mp_attrs.iter().any(|&(a, _)| a == 0x22));

        // 3. admin-full-buff with unmoved summon while pending_appear mutates npc_effects
        //    but emits zero PartySpelled (0xee), PetStatusUpdate (0xb5), or NpcInfo (0x16).
        let now_ms = state.wall_clock.now_ms();
        let def = runtime.world_data.skill_def(1111).expect("Summon Kat the Cat");
        let level_def = def.resolve_level_def(1).expect("lv1");
        let mut sum_out = Vec::new();
        let summon_id = super::super::summon::place_summon(
            &runtime.world_data,
            &mut state,
            1,
            p1,
            def,
            level_def,
            level_def.npc_id as u32,
            now_ms,
            runtime.opts.aoi_radius,
            &mut sum_out,
        )
        .expect("place_summon");
        let mut tp_buf = Vec::new();
        begin_outbound_teleport(&mut state, 1, p1, 83_700, 147_943, -3_404, 0, false, &mut tp_buf);
        let mut buff_pend_out = Vec::new();
        super::super::admin::handle_bypass_admin_full_buff(
            &runtime,
            &mut state,
            1,
            &["admin-full-buff"],
            &mut buff_pend_out,
        );
        let buff_pend_pkts = packets_for(&buff_pend_out, 1);
        assert!(!buff_pend_pkts.iter().any(|p| p[0] == 0xee), "PartySpelled must be gated while pending");
        assert!(!buff_pend_pkts.iter().any(|p| p[0] == 0xb5), "PetStatusUpdate must be gated while pending");
        assert!(!buff_pend_pkts.iter().any(|p| p[0] == 0x16), "NpcInfo must be gated while pending");
        assert!(
            state.npc_world.npc_effects.get(&summon_id).is_some_and(|e| !e.is_empty()),
            "summon buffs must still be applied in npc_effects while pending"
        );
        assert!(
            state.sessions[&1]
                .pending_appear
                .as_ref()
                .unwrap()
                .needs_summon_effect_refresh,
            "admin-full-buff on summon while pending must arm needs_summon_effect_refresh"
        );
        // Back-to-back teleport before 0x30 must preserve needs_summon_effect_refresh
        // and emit PartySpelled (0xee) + exactly one PetStatusUpdate (0xb5) on 0x30.
        let mut tp_buf_2 = Vec::new();
        begin_outbound_teleport(&mut state, 1, p1, 83_710, 147_943, -3_404, 0, true, &mut tp_buf_2);
        assert!(
            state.sessions[&1]
                .pending_appear
                .as_ref()
                .unwrap()
                .needs_summon_effect_refresh,
            "back-to-back teleport must preserve needs_summon_effect_refresh"
        );
        let mut app_buf = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app_buf);
        let app_pkts = packets_for(&app_buf, 1);
        let spelled_pkt = app_pkts
            .iter()
            .find(|p| p[0] == 0xee)
            .expect("PartySpelled 0xee must flush on 0x30 after admin-full-buff");
        assert!(spelled_pkt.len() >= 13, "PartySpelled packet truncated");
        assert_eq!(i32::from_le_bytes(spelled_pkt[1..5].try_into().unwrap()), 1);
        assert_eq!(
            i32::from_le_bytes(spelled_pkt[5..9].try_into().unwrap()),
            summon_id as i32
        );
        assert!(
            i32::from_le_bytes(spelled_pkt[9..13].try_into().unwrap()) > 0,
            "PartySpelled must carry applied summon buffs"
        );
        let pet_status_count = app_pkts.iter().filter(|p| p[0] == 0xb5).count();
        assert_eq!(
            pet_status_count, 1,
            "PetStatusUpdate 0xb5 must flush exactly once on 0x30 (no duplicate with finish_summon_travel)"
        );

        // 3b. Unmoved summon (move_summon=false) also flushes both 0xee and 0xb5 on 0x30.
        let mut tp_buf_unmoved = Vec::new();
        begin_outbound_teleport(&mut state, 1, p1, 83_715, 147_943, -3_404, 0, false, &mut tp_buf_unmoved);
        let mut buff_unmoved_out = Vec::new();
        super::super::admin::handle_bypass_admin_full_buff(
            &runtime,
            &mut state,
            1,
            &["admin-full-buff"],
            &mut buff_unmoved_out,
        );
        let buff_unmoved_pkts = packets_for(&buff_unmoved_out, 1);
        assert!(!buff_unmoved_pkts.iter().any(|p| matches!(p[0], 0xee | 0xb5 | 0x16)));
        let mut app_unmoved = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app_unmoved);
        let app_unmoved_pkts = packets_for(&app_unmoved, 1);
        assert!(app_unmoved_pkts.iter().any(|p| p[0] == 0xee), "unmoved summon 0xee must flush on 0x30");
        assert_eq!(
            app_unmoved_pkts.iter().filter(|p| p[0] == 0xb5).count(),
            1,
            "unmoved summon 0xb5 must flush once on 0x30"
        );

        // 4. items.rs CP potion heal (5591) while pending defers StatusUpdate until 0x30.
        let cp_obj = runtime
            .store
            .lock()
            .unwrap()
            .add_item(
                p1,
                crate::persistence::AddItemSpec {
                    self_id: 5591,
                    name: "CP Potion".to_string(),
                    amount: 2,
                    enchant: 0,
                    slot: 0,
                    stackable: true,
                },
            )
            .unwrap()[0]
            .id;
        let snap_cp = state.hot_world.get_entity(p1 as u32).unwrap();
        let _ = state.hot_world.set_vitals(
            p1 as u32,
            snap_cp.hp,
            snap_cp.max_hp,
            snap_cp.mp,
            snap_cp.max_mp,
            0.0,
            snap_cp.max_cp,
        );
        let mut tp_cp = Vec::new();
        begin_outbound_teleport(&mut state, 1, p1, 83_720, 147_943, -3_404, 0, false, &mut tp_cp);
        let mut pot_out = Vec::new();
        runtime.on_use_item(&mut state, 1, cp_obj as i32, &mut pot_out);
        assert!(
            !packets_for(&pot_out, 1).iter().any(|p| p[0] == 0x0e),
            "CP potion StatusUpdate must defer while pending_appear"
        );
        let cp_after_pot = state.hot_world.get_entity(p1 as u32).unwrap().cp;
        assert!(cp_after_pot > 0.0, "CP potion must still mutate hot_world CP immediately");
        let mut app_cp = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app_cp);
        let cp_su = packets_for(&app_cp, 1)
            .into_iter()
            .find(|p| p[0] == 0x0e)
            .expect("CP potion StatusUpdate must flush on 0x30");
        assert!(
            decode_status_attrs(&cp_su)
                .iter()
                .find(|&&(a, _)| a == 0x21)
                .is_some_and(|&(_, v)| v > 0),
            "flushed StatusUpdate must reflect restored CP"
        );

        // 5. Positive control: non-pending admin-full-buff, admin-restore-mp, and level-up emit immediately.
        let mut live_buff = Vec::new();
        super::super::admin::handle_bypass_admin_full_buff(&runtime, &mut state, 1, &["admin-full-buff"], &mut live_buff);
        let live_buff_pkts = packets_for(&live_buff, 1);
        assert!(live_buff_pkts.iter().any(|p| p[0] == 0xee), "live admin-full-buff emits PartySpelled");
        assert!(live_buff_pkts.iter().any(|p| p[0] == 0xb5), "live admin-full-buff emits PetStatusUpdate");
        assert!(live_buff_pkts.iter().any(|p| p[0] == 0x16), "live admin-full-buff emits NpcInfo");

        let mut live_mp = Vec::new();
        super::super::admin::handle_bypass_admin_restore_mp(
            &runtime,
            &mut state,
            1,
            &["admin-restore-mp"],
            &mut live_mp,
        );
        assert!(packets_for(&live_mp, 1).iter().any(|p| p[0] == 0x0e), "live admin-restore-mp emits StatusUpdate");

        runtime
            .store
            .lock()
            .unwrap()
            .record_experience(p1, 11, 25_000, 600, true)
            .unwrap();
        let mut live_lvl = Vec::new();
        assert!(super::super::progression::apply_level_up_sequence(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            p1,
            0,
            11,
            &mut live_lvl,
        ));
        let live_lvl_pkts = packets_for(&live_lvl, 1);
        let pos_soc = live_lvl_pkts.iter().position(|p| p[0] == 0x2d).expect("SocialAction 15");
        let pos_96 = live_lvl_pkts
            .iter()
            .position(|p| p[0] == 0x64 && p.len() >= 5 && i32::from_le_bytes([p[1], p[2], p[3], p[4]]) == 96)
            .expect("ConsoleText 96");
        assert!(pos_soc < pos_96, "SocialAction(15) must precede ConsoleText 96");
        assert!(live_lvl_pkts.iter().any(|p| p[0] == 0x44), "live level-up emits AddShortcut");
        assert!(live_lvl_pkts.iter().any(|p| is_ex_storage(p)), "live level-up emits ExStorageMaxCount");
        assert!(live_lvl_pkts.iter().any(|p| p[0] == 0x0e), "live level-up emits StatusUpdate");
    }

    #[test]
    fn pending_appear_defers_abnormal_and_short_buff_until_appearing_including_clear_and_back_to_back() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let _p1 = add_player_in_world(
            &runtime,
            &mut state,
            1,
            "headless-account-eff1",
            "HeadlessCharEff1",
            83_400,
            147_943,
            -3_404,
            0,
        );
        let now_ms = state.wall_clock.now_ms();

        let decode_abn = |pkt: &[u8]| -> Vec<(i32, i16, i32)> {
            assert_eq!(pkt[0], 0x7f);
            let count = i16::from_le_bytes(pkt[1..3].try_into().unwrap()) as usize;
            let mut out = Vec::with_capacity(count);
            for i in 0..count {
                let off = 3 + i * 10;
                let skill_id = i32::from_le_bytes(pkt[off..off + 4].try_into().unwrap());
                let level = i16::from_le_bytes(pkt[off + 4..off + 6].try_into().unwrap());
                let dur = i32::from_le_bytes(pkt[off + 6..off + 10].try_into().unwrap());
                out.push((skill_id, level, dur));
            }
            out
        };
        let decode_short_buff = |pkt: &[u8]| -> (i32, i32, i32) {
            assert_eq!(pkt[0], 0xf4);
            (
                i32::from_le_bytes(pkt[1..5].try_into().unwrap()),
                i32::from_le_bytes(pkt[5..9].try_into().unwrap()),
                i32::from_le_bytes(pkt[9..13].try_into().unwrap()),
            )
        };
        let make_short_buff = |level: i32, ts: u64| {
            let mut sb =
                super::super::admin::build_admin_buff_effect(&runtime.world_data, 1204, 1, ts)
                    .expect("Wind Walk Lv1 template");
            sb.id = 4299;
            sb.level = level;
            sb.key = "skill:4299".to_string();
            sb.stack_family = Some("life_force_orc".to_string());
            sb.expires_at_ms = Some(ts + 30_000);
            sb
        };

        // 1. Positive control: non-pending refresh emits 0x7f and 0xf4 immediately.
        let ww1 = super::super::admin::build_admin_buff_effect(&runtime.world_data, 1204, 1, now_ms)
            .expect("Wind Walk Lv1");
        let sb1 = make_short_buff(1, now_ms);
        state.sessions.get_mut(&1).unwrap().effects = vec![ww1, sb1];
        let mut live_out = Vec::new();
        super::super::effects::refresh_player_after_effect_change(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            now_ms,
            true,
            &mut live_out,
        );
        let live_pkts = packets_for(&live_out, 1);
        let live_abn = decode_abn(live_pkts.iter().find(|p| p[0] == 0x7f).expect("live 0x7f"));
        assert_eq!(live_abn.len(), 1);
        assert_eq!((live_abn[0].0, live_abn[0].1), (1204, 1));
        assert!(live_abn[0].2 > 0);
        let live_sb = decode_short_buff(live_pkts.iter().find(|p| p[0] == 0xf4).expect("live 0xf4"));
        assert_eq!((live_sb.0, live_sb.1), (4299, 1));
        assert!(live_sb.2 > 0);

        // 2. Pending teleport: effect mutations must NOT leak 0x7f or 0xf4 before 0x30.
        let mut tp1_out = Vec::new();
        begin_outbound_teleport(&mut state, 1, _p1, 83_500, 147_943, -3_404, 0, false, &mut tp1_out);
        let ww2 = super::super::admin::build_admin_buff_effect(&runtime.world_data, 1204, 2, now_ms)
            .expect("Wind Walk Lv2");
        let sb2 = make_short_buff(2, now_ms);
        state.sessions.get_mut(&1).unwrap().effects = vec![ww2, sb2];
        let mut pend_out = Vec::new();
        super::super::effects::refresh_player_after_effect_change(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            now_ms,
            true,
            &mut pend_out,
        );
        let pend_pkts = packets_for(&pend_out, 1);
        assert!(!pend_pkts.iter().any(|p| p[0] == 0x7f), "0x7f must not leak before 0x30");
        assert!(!pend_pkts.iter().any(|p| p[0] == 0xf4), "0xf4 must not leak before 0x30");
        let pending = state.sessions[&1].pending_appear.as_ref().unwrap();
        assert!(pending.needs_abnormal_status_update);
        assert!(pending.needs_short_buff_status_update);

        // 3. Back-to-back teleport before 0x30 must preserve both deferred flags.
        let mut tp2_out = Vec::new();
        begin_outbound_teleport(&mut state, 1, _p1, 83_550, 147_943, -3_404, 0, false, &mut tp2_out);
        let pending2 = state.sessions[&1].pending_appear.as_ref().unwrap();
        assert!(pending2.needs_abnormal_status_update, "back-to-back tp must preserve 0x7f flag");
        assert!(pending2.needs_short_buff_status_update, "back-to-back tp must preserve 0xf4 flag");

        let mut app_out = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app_out);
        let app_pkts = packets_for(&app_out, 1);
        let pos_ui = app_pkts.iter().position(|p| p[0] == 0x04).expect("UserInfo 0x04 on 0x30");
        let pos_abn = app_pkts.iter().position(|p| p[0] == 0x7f).expect("0x7f flush on 0x30");
        let pos_sb = app_pkts.iter().position(|p| p[0] == 0xf4).expect("0xf4 flush on 0x30");
        assert!(pos_ui < pos_abn && pos_abn < pos_sb, "order must be UserInfo -> 0x7f -> 0xf4");
        let flushed_abn = decode_abn(&app_pkts[pos_abn]);
        assert_eq!(flushed_abn.len(), 1);
        assert_eq!((flushed_abn[0].0, flushed_abn[0].1), (1204, 2));
        assert!(flushed_abn[0].2 > 0);
        let flushed_sb = decode_short_buff(&app_pkts[pos_sb]);
        assert_eq!((flushed_sb.0, flushed_sb.1), (4299, 2));
        assert!(flushed_sb.2 > 0);

        // 4. Clearing all effects during pending must still flush empty 0x7f and zeroed 0xf4 on 0x30.
        let mut tp3_out = Vec::new();
        begin_outbound_teleport(&mut state, 1, _p1, 83_600, 147_943, -3_404, 0, false, &mut tp3_out);
        state.sessions.get_mut(&1).unwrap().effects.clear();
        let mut clear_pend_out = Vec::new();
        super::super::effects::refresh_player_after_effect_change(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            1,
            now_ms,
            false,
            &mut clear_pend_out,
        );
        let clear_pend_pkts = packets_for(&clear_pend_out, 1);
        assert!(!clear_pend_pkts.iter().any(|p| p[0] == 0x7f || p[0] == 0xf4));
        let mut clear_app_out = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut clear_app_out);
        let clear_app_pkts = packets_for(&clear_app_out, 1);
        let empty_abn = decode_abn(
            clear_app_pkts
                .iter()
                .find(|p| p[0] == 0x7f)
                .expect("empty 0x7f must flush on 0x30"),
        );
        assert!(empty_abn.is_empty(), "empty 0x7f must clear all buffs");
        let empty_sb = decode_short_buff(
            clear_app_pkts
                .iter()
                .find(|p| p[0] == 0xf4)
                .expect("zeroed 0xf4 must flush on 0x30"),
        );
        assert_eq!(empty_sb, (0, 0, 0), "zeroed 0xf4 must hide short buff");
    }

    #[test]
    fn admin_full_buff_with_detached_moved_summon_defers_flushes_and_preserves_unsummon_invariant() {
        let (_temp, runtime) = setup_runtime();
        let mut state = runtime.state.lock().unwrap();
        let p1 = add_player_in_world(
            &runtime,
            &mut state,
            1,
            "headless-account-det1",
            "HeadlessCharDet1",
            83_400,
            147_943,
            -3_404,
            0,
        );
        let pet_item_obj_id = {
            let mut st = runtime.store.lock().unwrap();
            st.add_item(
                p1,
                crate::persistence::AddItemSpec {
                    self_id: 2375,
                    name: "Wolf Collar".to_string(),
                    amount: 1,
                    enchant: 0,
                    slot: 0,
                    stackable: false,
                },
            )
            .unwrap()[0]
                .id
        };
        let now_ms = state.wall_clock.now_ms();
        let def = runtime.world_data.skill_def(1111).expect("Summon Kat the Cat");
        let level_def = def.resolve_level_def(1).expect("lv1");
        let mut sum_out = Vec::new();
        let summon_id = super::super::summon::place_summon(
            &runtime.world_data,
            &mut state,
            1,
            p1,
            def,
            level_def,
            level_def.npc_id as u32,
            now_ms,
            runtime.opts.aoi_radius,
            &mut sum_out,
        )
        .expect("place_summon");
        let _ = state.hot_world.set_vitals(summon_id, 147.0, 400.0, 61.0, 100.0, 0.0, 0.0);
        if let Some(ps) = state.npc_world.summons.get_mut(&summon_id) {
            ps.is_pet = true;
            ps.control_item_id = Some(pet_item_obj_id);
            ps.pet_level = 19;
            ps.pet_exp = 4_321;
            ps.pet_sp = 210;
            ps.pet_fed = 44;
            ps.pet_name = "Biscuit".to_string();
            ps.pet_inventory.push(crate::persistence::PetInventoryItemRecord {
                id: 900_123,
                self_id: 2515,
                name: "Wolf Food".to_string(),
                amount: 5,
                enchant: 0,
                equipped: false,
            });
        }
        // Seed a distinct short-lived debuff (so it does not evict any of the 20
        // servitor buffs) to verify expiry ticking while detached prunes only the
        // expired effect without wiping newly applied admin buffs.
        let mut expiring =
            super::super::admin::build_admin_buff_effect(&runtime.world_data, 1204, 1, now_ms)
                .expect("Wind Walk Lv1 template");
        expiring.id = 9999;
        expiring.key = "test_expiring_9999".to_string();
        expiring.kind = l2_hot_combat_core::EffectKind::Debuff;
        expiring.stack_family = None;
        expiring.expires_at_ms = Some(now_ms + 500);
        state.npc_world.npc_effects.insert(summon_id, vec![expiring]);
        state.npc_world.schedule_effect_expiry(summon_id, Some(now_ms + 500));

        let mut tp_out = Vec::new();
        begin_outbound_teleport(&mut state, 1, p1, 83_700, 147_943, -3_404, 0, true, &mut tp_out);
        assert!(state.npc_world.npcs.get(&summon_id).is_none(), "summon must be detached");
        assert!(state.hot_world.get_entity(summon_id).is_none(), "summon absent from hot_world");
        assert_eq!(
            state.sessions[&1]
                .pending_appear
                .as_ref()
                .and_then(|p| p.moved_summon.as_ref())
                .map(|m| m.npc_id()),
            Some(summon_id)
        );

        let mut buff_out = Vec::new();
        super::super::admin::handle_bypass_admin_full_buff(
            &runtime,
            &mut state,
            1,
            &["admin-full-buff"],
            &mut buff_out,
        );
        let pre_pkts = packets_for(&buff_out, 1);
        for op in [0xee, 0xb5, 0x16, 0x7f, 0xf4] {
            assert!(
                !pre_pkts.iter().any(|p| p[0] == op),
                "packet 0x{op:02x} must not leak before 0x30"
            );
        }
        let eff_ids_after_buff: Vec<u32> = state
            .npc_world
            .npc_effects
            .get(&summon_id)
            .expect("detached summon must receive buffs in npc_effects")
            .iter()
            .map(|e| e.id)
            .collect();
        assert!(
            eff_ids_after_buff.len() > 1 && eff_ids_after_buff.contains(&9999),
            "detached summon should hold expiring + servitor buffs: {eff_ids_after_buff:?}"
        );
        let pending = state.sessions[&1].pending_appear.as_ref().unwrap();
        assert!(pending.needs_summon_effect_refresh);
        assert!(pending.needs_abnormal_status_update);
        assert!(pending.needs_short_buff_status_update);

        // Effect expiry while detached prunes only 9999 and preserves admin buffs.
        let mut tick_out = Vec::new();
        super::super::effects::tick_effects(
            &runtime.world_data,
            &runtime.store,
            &mut state,
            now_ms + 600,
            runtime.opts.show_monster_level,
            &mut tick_out,
        );
        assert!(
            !packets_for(&tick_out, 1).iter().any(|p| matches!(p[0], 0xee | 0xb5 | 0x16)),
            "detached expiry tick must not leak summon packets"
        );
        let remaining_ids: Vec<u32> = state
            .npc_world
            .npc_effects
            .get(&summon_id)
            .expect("admin buffs must survive detached expiry tick")
            .iter()
            .map(|e| e.id)
            .collect();
        assert!(!remaining_ids.contains(&9999), "expired buff must be pruned");
        assert!(!remaining_ids.is_empty(), "non-expired admin buffs must remain");

        // Positive control 1: 0x30 restores summon and flushes 0x7f, 0xf4, 0xee, and exactly one 0xb5.
        let mut app_out = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut app_out);
        assert!(state.npc_world.npcs.contains_key(&summon_id));
        assert!(state.hot_world.get_entity(summon_id).is_some());
        let app_pkts = packets_for(&app_out, 1);
        assert!(app_pkts.iter().any(|p| p[0] == 0x7f), "0x7f must flush on 0x30");
        assert!(app_pkts.iter().any(|p| p[0] == 0xf4), "0xf4 must flush on 0x30");
        let spelled = app_pkts.iter().find(|p| p[0] == 0xee).expect("PartySpelled 0xee must flush on 0x30");
        assert_eq!(i32::from_le_bytes(spelled[5..9].try_into().unwrap()), summon_id as i32);
        assert!(i32::from_le_bytes(spelled[9..13].try_into().unwrap()) > 0);
        assert_eq!(
            app_pkts.iter().filter(|p| p[0] == 0xb5).count(),
            1,
            "PetStatusUpdate 0xb5 must flush exactly once on 0x30"
        );

        // Positive control 2: buffing a detached summon and then unsummoning mid-travel
        // preserves full pet_data persistence and clears moved_summon / npc_effects cleanly.
        let mut tp2_out = Vec::new();
        begin_outbound_teleport(&mut state, 1, p1, 83_750, 147_943, -3_404, 0, true, &mut tp2_out);
        let mut buff2_out = Vec::new();
        super::super::admin::handle_bypass_admin_full_buff(
            &runtime,
            &mut state,
            1,
            &["admin-full-buff"],
            &mut buff2_out,
        );
        if let Some(ps) = state.npc_world.summons.get_mut(&summon_id) {
            ps.pet_exp = 9_999;
            ps.pet_sp = 555;
            ps.pet_fed = 22;
        }
        let mut uns_out = Vec::new();
        super::super::summon::unsummon_for_owner_with_store(
            &mut state,
            p1,
            Some(&runtime.store),
            &mut uns_out,
        );
        assert!(state.sessions[&1].pending_appear.as_ref().unwrap().moved_summon.is_none());
        assert!(state.npc_world.owner_to_summon.get(&p1).is_none());
        assert!(state.npc_world.summons.get(&summon_id).is_none());
        assert!(state.npc_world.npc_effects.get(&summon_id).is_none());
        let saved = runtime
            .store
            .lock()
            .unwrap()
            .load_pet_data(pet_item_obj_id)
            .expect("load_pet_data")
            .expect("pet_data row");
        assert!((saved.hp - 147.0).abs() <= 1.0, "saved hp={}", saved.hp);
        assert!((saved.mp - 61.0).abs() <= 1.0, "saved mp={}", saved.mp);
        assert_eq!(saved.exp, 9_999);
        assert_eq!(saved.sp, 555);
        assert_eq!(saved.fed, 22);
        assert_eq!(saved.name, "Biscuit");
        assert_eq!(saved.inventory.len(), 1);
        assert_eq!(saved.inventory[0].self_id, 2515);

        let mut post_uns_app = Vec::new();
        runtime.on_appeared(&mut state, 1, &mut post_uns_app);
        let post_uns_pkts = packets_for(&post_uns_app, 1);
        assert!(
            !post_uns_pkts.iter().any(|p| p[0] == 0xee || p[0] == 0xb5),
            "unsummoned pet must not emit phantom 0xee/0xb5 on 0x30"
        );

        // Negative control: dead in-world summon while pending must NOT be buffed.
        let mut sum2_out = Vec::new();
        let dead_summon_id = super::super::summon::place_summon(
            &runtime.world_data,
            &mut state,
            1,
            p1,
            def,
            level_def,
            level_def.npc_id as u32,
            now_ms,
            runtime.opts.aoi_radius,
            &mut sum2_out,
        )
        .expect("place dead summon");
        state.npc_world.npcs.get_mut(&dead_summon_id).unwrap().dead = true;
        state.npc_world.npc_effects.remove(&dead_summon_id);
        let mut tp3_out = Vec::new();
        begin_outbound_teleport(&mut state, 1, p1, 83_800, 147_943, -3_404, 0, false, &mut tp3_out);
        let mut dead_buff_out = Vec::new();
        super::super::admin::handle_bypass_admin_full_buff(
            &runtime,
            &mut state,
            1,
            &["admin-full-buff"],
            &mut dead_buff_out,
        );
        assert!(
            state.npc_world.npc_effects.get(&dead_summon_id).is_none(),
            "dead in-world summon must not receive buffs"
        );
        assert!(
            !state.sessions[&1].pending_appear.as_ref().unwrap().needs_summon_effect_refresh,
            "dead in-world summon must not arm needs_summon_effect_refresh"
        );
    }
}
