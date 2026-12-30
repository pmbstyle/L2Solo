//! Pure-safe Rust engines for the Chronicle 4 Subclass & Noblesse quest chains:
//! - `Q234`: Fate's Whisper (Maestro Reorin, Lv 75+, B-grade -> A-grade weapon swap + Star of Destiny)
//! - `Q235`: Mimir's Elixir (Magister Ladd, Lv 75+, requires Star of Destiny)
//! - `Q241`: Possessor of a Precious Soul - 1 (Talien, Lv 50+ subclass)
//! - `Q242`: Possessor of a Precious Soul - 2 (Virgil, Lv 60+ subclass)
//! - `Q246`: Possessor of a Precious Soul - 3 (Caradine, Lv 65+ subclass)
//! - `Q247`: Possessor of a Precious Soul - 4 (Caradine -> Lady of the Lake, Lv 75+ subclass, Noblesse)
//!
//! Reference: public Chronicle 4 quest catalogs (https://l2hub.info/c4/quests).

use std::collections::BTreeMap;

use crate::declarative::QuestStatus;
use crate::mid_quest::{
    link, page, MidEventNpcs, MidQuestContext, MidQuestMeta, MidQuestOutcome, MidStepSpec,
    SOUND_ACCEPT, SOUND_FINISH, SOUND_ITEMGET, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[234, 235, 241, 242, 246, 247];

fn step_spec(
    takes: Vec<(i32, i64)>,
    gives: Vec<(i32, i64)>,
    exp: i64,
    sp: i64,
    status: QuestStatus,
    variables: BTreeMap<String, String>,
) -> MidStepSpec {
    MidStepSpec {
        takes,
        gives,
        exp,
        sp,
        status,
        variables,
        preserve_live_vars: false,
        pk: None,
        promote_class_to: None,
        grant_noblesse: false,
    }
}

fn with_cond(ctx: &MidQuestContext, cond: i32) -> BTreeMap<String, String> {
    let mut vars = ctx.variables.clone();
    vars.insert("cond".to_owned(), cond.to_string());
    vars
}

fn with_flag(ctx: &MidQuestContext, key: &str, val: &str) -> BTreeMap<String, String> {
    let mut vars = ctx.variables.clone();
    vars.insert(key.to_owned(), val.to_owned());
    vars
}

// =========================================================================
// Q234: Fate's Whisper
// =========================================================================

const Q234_MIN_LEVEL: i32 = 75;
const Q234_REORIN: i32 = 8002;
const Q234_COFFER_CABRIO: i32 = 8027;
const Q234_CHEST_KERNON: i32 = 8028;
const Q234_CHEST_GOLKONDA: i32 = 8029;
const Q234_CHEST_HALLATE: i32 = 8030;
const Q234_CLIFF: i32 = 7182;
const Q234_FERRIS: i32 = 7847;
const Q234_ZENKIN: i32 = 7178;
const Q234_KASPAR: i32 = 7833;
const Q234_START_NPCS: &[i32] = &[Q234_REORIN];
const Q234_NPCS: &[i32] = &[
    Q234_REORIN,
    Q234_COFFER_CABRIO,
    Q234_CHEST_KERNON,
    Q234_CHEST_GOLKONDA,
    Q234_CHEST_HALLATE,
    Q234_CLIFF,
    Q234_FERRIS,
    Q234_ZENKIN,
    Q234_KASPAR,
];
const Q234_CABRIO: i32 = 10035;
const Q234_KERNON: i32 = 10054;
const Q234_GOLKONDA: i32 = 10126;
const Q234_HALLATE: i32 = 10220;
const Q234_BAIUM: i32 = 12372;
const Q234_KILL_NPCS: &[i32] = &[
    Q234_CABRIO,
    Q234_KERNON,
    Q234_GOLKONDA,
    Q234_HALLATE,
    Q234_BAIUM,
];

const Q234_PIPETTE_KNIFE: i32 = 4665;
const Q234_REIRIA_SOUL_ORB: i32 = 4666;
const Q234_KERNON_SCEPTER: i32 = 4667;
const Q234_GOLKONDA_SCEPTER: i32 = 4668;
const Q234_HALLATE_SCEPTER: i32 = 4669;
const Q234_REORIN_HAMMER: i32 = 4670;
const Q234_REORIN_MOLD: i32 = 4671;
const Q234_INFERNIUM_VARNISH: i32 = 4672;
const Q234_RED_PIPETTE_KNIFE: i32 = 4673;
const Q234_BLOODED_FABRIC: i32 = 4295;
const Q234_CRYSTAL_B: i32 = 1460;
const Q234_STAR_OF_DESTINY: i32 = 5011;
const Q234_QUEST_ITEMS: &[i32] = &[
    Q234_PIPETTE_KNIFE,
    Q234_REIRIA_SOUL_ORB,
    Q234_KERNON_SCEPTER,
    Q234_GOLKONDA_SCEPTER,
    Q234_HALLATE_SCEPTER,
    Q234_REORIN_HAMMER,
    Q234_REORIN_MOLD,
    Q234_INFERNIUM_VARNISH,
    Q234_RED_PIPETTE_KNIFE,
];

const Q234_B_WEAPONS: &[(i32, &str)] = &[
    (79, "Sword of Damascus"),
    (2626, "Samurai Long Sword*Samurai Long Sword"),
    (287, "Bow of Peril"),
    (97, "Lance"),
    (175, "Art of Battle Axe"),
    (210, "Staff of Evil Spirits"),
    (234, "Demon Dagger"),
    (268, "Bellion Cestus"),
    (171, "Deadman's Glory"),
    (78, "Great Sword"),
    (148, "Sword of Valhalla"),
    (229, "Kris"),
    (243, "Hell Knife"),
    (267, "Arthro Nail"),
    (284, "Dark Elven Long Bow"),
    (300, "Great Axe"),
    (91, "Heavy War Axe"),
];

const Q234_A_WEAPONS: &[(i32, &str)] = &[
    (80, "Tallum Blade"),
    (2504, "Meteor Shower"),
    (98, "Halberd"),
    (150, "Elemental Sword"),
    (212, "Dasparion's Staff"),
    (235, "Bloody Orchid"),
    (269, "Blood Tornado"),
    (288, "Carnage Bow"),
    (5705, "Keshanberk*Damascus"),
];

fn q234_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if ctx.is_completed() {
        return MidQuestOutcome::html_only(page(
            "Fate's Whisper",
            "You already carry the Star of Destiny.",
            "",
        ));
    }
    if !ctx.is_started() {
        if npc_id != Q234_REORIN {
            return MidQuestOutcome::none();
        }
        if ctx.level < Q234_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Maestro Reorin",
                "Only seasoned warriors of level 75 or higher can assist with my craft.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Maestro Reorin",
            "Shilen's Messenger Cabrio holds my wife's soul orb. Will you retrieve it for me?",
            &link(234, "start", "Accept Fate's Whisper"),
        ));
    }

    let cond = ctx.cond();
    match (cond, npc_id) {
        (1, Q234_COFFER_CABRIO) if ctx.get_int("cabrio_dead") > 0 => MidQuestOutcome::html_only(
            page(
                "Coffer of the Dead",
                "Reiria's Soul Orb rests inside the silent coffer.",
                &link(234, "take_cabrio_orb", "Take Reiria's Soul Orb"),
            ),
        ),
        (1, Q234_REORIN) if ctx.has(Q234_REIRIA_SOUL_ORB) => MidQuestOutcome::html_only(page(
            "Maestro Reorin",
            "You brought Reiria's Soul Orb. Now bring the three Infernium Scepters from Hallate, Kernon, and Golkonda.",
            &link(234, "deliver_orb", "Hand over Reiria's Soul Orb"),
        )),
        (2, Q234_CHEST_HALLATE) if ctx.get_int("hallate_dead") > 0 && !ctx.has(Q234_HALLATE_SCEPTER) => {
            MidQuestOutcome::html_only(page(
                "Chest of Hallate",
                "Hallate's Infernium Scepter gleams within.",
                &link(234, "take_hallate", "Take Hallate's Scepter"),
            ))
        }
        (2, Q234_CHEST_KERNON) if ctx.get_int("kernon_dead") > 0 && !ctx.has(Q234_KERNON_SCEPTER) => {
            MidQuestOutcome::html_only(page(
                "Chest of Kernon",
                "Kernon's Infernium Scepter gleams within.",
                &link(234, "take_kernon", "Take Kernon's Scepter"),
            ))
        }
        (2, Q234_CHEST_GOLKONDA) if ctx.get_int("golkonda_dead") > 0 && !ctx.has(Q234_GOLKONDA_SCEPTER) => {
            MidQuestOutcome::html_only(page(
                "Chest of Golkonda",
                "Golkonda's Infernium Scepter gleams within.",
                &link(234, "take_golkonda", "Take Golkonda's Scepter"),
            ))
        }
        (2, Q234_REORIN)
            if ctx.has(Q234_HALLATE_SCEPTER)
                && ctx.has(Q234_KERNON_SCEPTER)
                && ctx.has(Q234_GOLKONDA_SCEPTER) =>
        {
            MidQuestOutcome::html_only(page(
                "Maestro Reorin",
                "All three scepters are recovered. Fetch Infernium Varnish from Warehouse Freightman Cliff.",
                &link(234, "deliver_scepters", "Hand over the three scepters"),
            ))
        }
        (3, Q234_CLIFF) => MidQuestOutcome::html_only(page(
            "Cliff",
            "Take this vial of Infernium Varnish back to Reorin.",
            &link(234, "cliff_varnish", "Receive Infernium Varnish"),
        )),
        (4, Q234_REORIN) if ctx.has(Q234_INFERNIUM_VARNISH) => MidQuestOutcome::html_only(page(
            "Maestro Reorin",
            "Now retrieve my hammer from Head Blacksmith Ferris in Aden.",
            &link(234, "deliver_varnish", "Hand over Infernium Varnish"),
        )),
        (5, Q234_FERRIS) => MidQuestOutcome::html_only(page(
            "Ferris",
            "Here is Maestro Reorin's Hammer. Return it swiftly.",
            &link(234, "ferris_hammer", "Receive Maestro Reorin's Hammer"),
        )),
        (6, Q234_REORIN) if ctx.has(Q234_REORIN_HAMMER) => MidQuestOutcome::html_only(page(
            "Maestro Reorin",
            "Now track down my mold through Trader Zenkin in Oren.",
            &link(234, "deliver_hammer", "Hand over Maestro Reorin's Hammer"),
        )),
        (7, Q234_ZENKIN) => MidQuestOutcome::html_only(page(
            "Zenkin",
            "I sold the mold to Master Kaspar in the Ivory Tower.",
            &link(234, "zenkin_info", "Ask about Kaspar"),
        )),
        (8, Q234_KASPAR) if !ctx.has(Q234_PIPETTE_KNIFE) && !ctx.has(Q234_RED_PIPETTE_KNIFE) => {
            MidQuestOutcome::html_only(page(
                "Kaspar",
                "Bring Baium's blood on this Pipette Knife, or deliver 30 Blooded Fabrics for the mold.",
                &format!(
                    "{}<br>{}",
                    link(234, "kaspar_knife", "Take Pipette Knife (Baium path)"),
                    link(234, "kaspar_fabric", "Trade 30 Blooded Fabrics"),
                ),
            ))
        }
        (8, Q234_KASPAR) if ctx.has(Q234_RED_PIPETTE_KNIFE) || ctx.count(Q234_BLOODED_FABRIC) >= 30 => {
            let mut body = String::new();
            if ctx.has(Q234_RED_PIPETTE_KNIFE) {
                body.push_str(&link(234, "kaspar_blood", "Deliver Red Pipette Knife"));
            }
            if ctx.count(Q234_BLOODED_FABRIC) >= 30 {
                if !body.is_empty() {
                    body.push_str("<br>");
                }
                body.push_str(&link(234, "kaspar_fabric", "Trade 30 Blooded Fabrics"));
            }
            MidQuestOutcome::html_only(page("Kaspar", "Exchange the reagent for Reorin's Mold.", &body))
        }
        (9, Q234_REORIN) if ctx.has(Q234_REORIN_MOLD) => MidQuestOutcome::html_only(page(
            "Maestro Reorin",
            "The mold is restored. Bring a qualifying B-grade weapon and 984 Crystal: B-Grade to forge an A-grade weapon and earn the Star of Destiny.",
            &link(234, "deliver_mold", "Hand over Maestro Reorin's Mold"),
        )),
        (10, Q234_REORIN) => {
            let mut links = Vec::new();
            for &(b_id, b_name) in Q234_B_WEAPONS {
                if ctx.unequipped_has(b_id) {
                    links.push(link(234, &format!("pick_b_{b_id}"), &format!("Offer {b_name}")));
                }
            }
            let body = if links.is_empty() {
                "Bring one qualifying unequipped B-grade weapon and 984 Crystal: B-Grade.".to_owned()
            } else {
                "Choose the unequipped B-grade weapon to sacrifice with 984 Crystal: B-Grade:".to_owned()
            };
            MidQuestOutcome::html_only(page("Maestro Reorin", &body, &links.join("<br>")))
        }
        _ => MidQuestOutcome::html_only(page(
            "Fate's Whisper",
            "Continue Maestro Reorin's task to claim the Star of Destiny.",
            "",
        )),
    }
}

fn q234_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let cond = ctx.cond();
    let npc = ctx.active_npc_talk_id;
    match event {
        "start" if !ctx.is_started() && !ctx.is_completed() && ctx.level >= Q234_MIN_LEVEL && npc == Q234_REORIN => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 1)))
                .sound(SOUND_ACCEPT);
            out.with_html(page("Maestro Reorin", "Defeat Shilen's Messenger Cabrio and examine the Coffer of the Dead.", ""))
        }
        "take_cabrio_orb" if ctx.is_started() && cond == 1 && npc == Q234_COFFER_CABRIO && ctx.get_int("cabrio_dead") > 0 && !ctx.has(Q234_REIRIA_SOUL_ORB) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), vec![(Q234_REIRIA_SOUL_ORB, 1)], 0, 0, QuestStatus::Started, ctx.variables.clone()))
                .sound(SOUND_ITEMGET);
            out.with_html(page("Coffer of the Dead", "You recovered Reiria's Soul Orb. Return to Maestro Reorin.", ""))
        }
        "deliver_orb" if ctx.is_started() && cond == 1 && npc == Q234_REORIN && ctx.has(Q234_REIRIA_SOUL_ORB) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(vec![(Q234_REIRIA_SOUL_ORB, 1)], Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 2)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Maestro Reorin", "Defeat Hallate, Kernon, and Golkonda, and open their chests for the three Infernium Scepters.", ""))
        }
        "take_hallate" if ctx.is_started() && cond == 2 && npc == Q234_CHEST_HALLATE && ctx.get_int("hallate_dead") > 0 && !ctx.has(Q234_HALLATE_SCEPTER) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), vec![(Q234_HALLATE_SCEPTER, 1)], 0, 0, QuestStatus::Started, ctx.variables.clone()))
                .sound(SOUND_ITEMGET);
            out.with_html(page("Chest of Hallate", "You obtained Hallate's Infernium Scepter.", ""))
        }
        "take_kernon" if ctx.is_started() && cond == 2 && npc == Q234_CHEST_KERNON && ctx.get_int("kernon_dead") > 0 && !ctx.has(Q234_KERNON_SCEPTER) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), vec![(Q234_KERNON_SCEPTER, 1)], 0, 0, QuestStatus::Started, ctx.variables.clone()))
                .sound(SOUND_ITEMGET);
            out.with_html(page("Chest of Kernon", "You obtained Kernon's Infernium Scepter.", ""))
        }
        "take_golkonda" if ctx.is_started() && cond == 2 && npc == Q234_CHEST_GOLKONDA && ctx.get_int("golkonda_dead") > 0 && !ctx.has(Q234_GOLKONDA_SCEPTER) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), vec![(Q234_GOLKONDA_SCEPTER, 1)], 0, 0, QuestStatus::Started, ctx.variables.clone()))
                .sound(SOUND_ITEMGET);
            out.with_html(page("Chest of Golkonda", "You obtained Golkonda's Infernium Scepter.", ""))
        }
        "deliver_scepters"
            if ctx.is_started()
                && cond == 2
                && npc == Q234_REORIN
                && ctx.has(Q234_HALLATE_SCEPTER)
                && ctx.has(Q234_KERNON_SCEPTER)
                && ctx.has(Q234_GOLKONDA_SCEPTER) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q234_HALLATE_SCEPTER, 1), (Q234_KERNON_SCEPTER, 1), (Q234_GOLKONDA_SCEPTER, 1)],
                Vec::new(),
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 3),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page("Maestro Reorin", "Obtain Infernium Varnish from Cliff in Oren.", ""))
        }
        "cliff_varnish" if ctx.is_started() && cond == 3 && npc == Q234_CLIFF => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), vec![(Q234_INFERNIUM_VARNISH, 1)], 0, 0, QuestStatus::Started, with_cond(ctx, 4)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Cliff", "Deliver the Infernium Varnish to Maestro Reorin.", ""))
        }
        "deliver_varnish" if ctx.is_started() && cond == 4 && npc == Q234_REORIN && ctx.has(Q234_INFERNIUM_VARNISH) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(vec![(Q234_INFERNIUM_VARNISH, 1)], Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 5)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Maestro Reorin", "Retrieve my hammer from Head Blacksmith Ferris in Aden.", ""))
        }
        "ferris_hammer" if ctx.is_started() && cond == 5 && npc == Q234_FERRIS => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), vec![(Q234_REORIN_HAMMER, 1)], 0, 0, QuestStatus::Started, with_cond(ctx, 6)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Ferris", "Bring Maestro Reorin's Hammer back to him.", ""))
        }
        "deliver_hammer" if ctx.is_started() && cond == 6 && npc == Q234_REORIN && ctx.has(Q234_REORIN_HAMMER) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(vec![(Q234_REORIN_HAMMER, 1)], Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 7)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Maestro Reorin", "Ask Trader Zenkin in Oren about my lost mold.", ""))
        }
        "zenkin_info" if ctx.is_started() && cond == 7 && npc == Q234_ZENKIN => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 8)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Zenkin", "Speak with Master Kaspar inside the Ivory Tower.", ""))
        }
        "kaspar_knife" if ctx.is_started() && cond == 8 && npc == Q234_KASPAR && !ctx.has(Q234_PIPETTE_KNIFE) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), vec![(Q234_PIPETTE_KNIFE, 1)], 0, 0, QuestStatus::Started, ctx.variables.clone()))
                .sound(SOUND_ITEMGET);
            out.with_html(page("Kaspar", "Draw Baium's blood with the Pipette Knife, then return it to me.", ""))
        }
        "kaspar_blood" if ctx.is_started() && cond == 8 && npc == Q234_KASPAR && ctx.has(Q234_RED_PIPETTE_KNIFE) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(vec![(Q234_RED_PIPETTE_KNIFE, 1)], vec![(Q234_REORIN_MOLD, 1)], 0, 0, QuestStatus::Started, with_cond(ctx, 9)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Kaspar", "Take Maestro Reorin's Mold back to him.", ""))
        }
        "kaspar_fabric" if ctx.is_started() && cond == 8 && npc == Q234_KASPAR && ctx.count(Q234_BLOODED_FABRIC) >= 30 => {
            let mut takes = vec![(Q234_BLOODED_FABRIC, 30)];
            if ctx.has(Q234_PIPETTE_KNIFE) {
                takes.push((Q234_PIPETTE_KNIFE, 1));
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(takes, vec![(Q234_REORIN_MOLD, 1)], 0, 0, QuestStatus::Started, with_cond(ctx, 9)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Kaspar", "Thirty Blooded Fabrics accepted. Take Maestro Reorin's Mold.", ""))
        }
        "deliver_mold" if ctx.is_started() && cond == 9 && npc == Q234_REORIN && ctx.has(Q234_REORIN_MOLD) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(vec![(Q234_REORIN_MOLD, 1)], Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 10)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Maestro Reorin", "Select a qualifying B-grade weapon and 984 Crystal: B-Grade to complete the exchange.", ""))
        }
        ev if ev.starts_with("pick_b_") && ctx.is_started() && cond == 10 && npc == Q234_REORIN => {
            let Ok(b_id) = ev.trim_start_matches("pick_b_").parse::<i32>() else {
                return MidQuestOutcome::none();
            };
            if !Q234_B_WEAPONS.iter().any(|&(id, _)| id == b_id) || !ctx.unequipped_has(b_id) {
                return MidQuestOutcome::html_only(page(
                    "Maestro Reorin",
                    "Unequip the selected B-grade weapon before offering it for exchange.",
                    "",
                ));
            }
            let links: Vec<String> = Q234_A_WEAPONS
                .iter()
                .map(|&(a_id, a_name)| link(234, &format!("swap_{b_id}_{a_id}"), a_name))
                .collect();
            MidQuestOutcome::html_only(page(
                "Maestro Reorin",
                "Choose the A-grade weapon to receive (requires 984 Crystal: B-Grade):",
                &links.join("<br>"),
            ))
        }
        ev if ev.starts_with("swap_") && ctx.is_started() && cond == 10 && npc == Q234_REORIN => {
            let rest = ev.trim_start_matches("swap_");
            let Some((b_s, a_s)) = rest.split_once('_') else {
                return MidQuestOutcome::none();
            };
            let (Ok(b_id), Ok(a_id)) = (b_s.parse::<i32>(), a_s.parse::<i32>()) else {
                return MidQuestOutcome::none();
            };
            if !Q234_B_WEAPONS.iter().any(|&(id, _)| id == b_id)
                || !Q234_A_WEAPONS.iter().any(|&(id, _)| id == a_id)
                || !ctx.unequipped_has(b_id)
                || ctx.count(Q234_CRYSTAL_B) < 984
            {
                return MidQuestOutcome::html_only(page(
                    "Maestro Reorin",
                    "You need the selected B-grade weapon (unequipped) and 984 Crystal: B-Grade.",
                    "",
                ));
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(b_id, 1), (Q234_CRYSTAL_B, 984)],
                vec![(a_id, 1), (Q234_STAR_OF_DESTINY, 1)],
                0,
                0,
                QuestStatus::Completed,
                BTreeMap::new(),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                "Maestro Reorin",
                "Your A-grade weapon is forged. Take this Star of Destiny to Magister Ladd.",
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q234_on_kill(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let cond = ctx.cond();
    let flag = match (cond, npc_id) {
        (1, Q234_CABRIO) => Some("cabrio_dead"),
        (2, Q234_HALLATE) => Some("hallate_dead"),
        (2, Q234_KERNON) => Some("kernon_dead"),
        (2, Q234_GOLKONDA) => Some("golkonda_dead"),
        _ => None,
    };
    if let Some(key) = flag {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_flag(ctx, key, "1")))
            .sound(SOUND_MIDDLE);
        return out;
    }
    if cond == 8 && npc_id == Q234_BAIUM && ctx.has(Q234_PIPETTE_KNIFE) && !ctx.has(Q234_RED_PIPETTE_KNIFE) {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            vec![(Q234_PIPETTE_KNIFE, 1)],
            vec![(Q234_RED_PIPETTE_KNIFE, 1)],
            0,
            0,
            QuestStatus::Started,
            ctx.variables.clone(),
        ))
        .sound(SOUND_ITEMGET);
        return out;
    }
    MidQuestOutcome::none()
}

// =========================================================================
// Q235: Mimir's Elixir
// =========================================================================

const Q235_MIN_LEVEL: i32 = 75;
const Q235_LADD: i32 = 7721;
const Q235_WESLEY: i32 = 7166;
const Q235_JOAN: i32 = 7718;
const Q235_JAR: i32 = 8149;
const Q235_START_NPCS: &[i32] = &[Q235_LADD];
const Q235_NPCS: &[i32] = &[Q235_LADD, Q235_WESLEY, Q235_JOAN, Q235_JAR];
const Q235_CHIMERA_PIECE: i32 = 965;
const Q235_BLOODY_GUARDIAN: i32 = 1090;
const Q235_KILL_NPCS: &[i32] = &[Q235_CHIMERA_PIECE, Q235_BLOODY_GUARDIAN];

const Q235_STAR_OF_DESTINY: i32 = 5011;
const Q235_QUICKSILVER: i32 = 6019;
const Q235_LUNARGENT: i32 = 6029;
const Q235_BLOOD_FIRE: i32 = 6318;
const Q235_MIMIRS_ELIXIR: i32 = 6319;
const Q235_PURE_SILVER: i32 = 6320;
const Q235_TRUE_GOLD: i32 = 6321;
const Q235_SAGES_STONE: i32 = 6322;
const Q235_REWARD_EWA: i32 = 729;
const Q235_QUEST_ITEMS: &[i32] = &[
    Q235_BLOOD_FIRE,
    Q235_MIMIRS_ELIXIR,
    Q235_PURE_SILVER,
    Q235_TRUE_GOLD,
    Q235_SAGES_STONE,
];

fn q235_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if ctx.is_completed() {
        return MidQuestOutcome::html_only(page(
            "Mimir's Elixir",
            "You have already brewed Mimir's Elixir and unlocked subclass eligibility.",
            "",
        ));
    }
    if !ctx.is_started() {
        if npc_id != Q235_LADD {
            return MidQuestOutcome::none();
        }
        if ctx.level < Q235_MIN_LEVEL || !ctx.has(Q235_STAR_OF_DESTINY) {
            return MidQuestOutcome::html_only(page(
                "Magister Ladd",
                "Reach level 75 and obtain the Star of Destiny from Fate's Whisper first.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Magister Ladd",
            "Brew Mimir's Elixir from Pure Silver, True Gold, and Blood Fire to unlock your subclass.",
            &link(235, "start", "Accept Mimir's Elixir"),
        ));
    }
    let cond = ctx.cond();
    match (cond, npc_id) {
        (1, Q235_WESLEY) => MidQuestOutcome::html_only(page(
            "Wesley",
            "Use the Alchemical Mixing Jar with 1 Lunargent and 1 Quicksilver to create Pure Silver.",
            &link(235, "wesley_tip", "Note the formula"),
        )),
        (1 | 2, Q235_JAR) if ctx.has(Q235_LUNARGENT) && ctx.has(Q235_QUICKSILVER) && !ctx.has(Q235_PURE_SILVER) => {
            MidQuestOutcome::html_only(page(
                "Alchemical Mixing Jar",
                "Combine 1 Lunargent and 1 Quicksilver into Pure Silver.",
                &link(235, "mix_silver", "Synthesize Pure Silver"),
            ))
        }
        (2, Q235_LADD) if ctx.has(Q235_PURE_SILVER) => MidQuestOutcome::html_only(page(
            "Magister Ladd",
            "Good. Speak with Magister Joan to obtain True Gold.",
            &link(235, "show_silver", "Proceed to True Gold"),
        )),
        (3, Q235_JOAN) if ctx.has(Q235_SAGES_STONE) => MidQuestOutcome::html_only(page(
            "Joan",
            "Exchange the Sage's Stone for True Gold.",
            &link(235, "joan_gold", "Receive True Gold"),
        )),
        (4, Q235_LADD) if ctx.has(Q235_TRUE_GOLD) => MidQuestOutcome::html_only(page(
            "Magister Ladd",
            "Now hunt Bloody Guardians in the Lair of Antharas for Blood Fire.",
            &link(235, "show_gold", "Proceed to Blood Fire"),
        )),
        (6, Q235_JAR) if ctx.has(Q235_PURE_SILVER) && ctx.has(Q235_TRUE_GOLD) && ctx.has(Q235_BLOOD_FIRE) => {
            MidQuestOutcome::html_only(page(
                "Alchemical Mixing Jar",
                "All three essences are ready. Brew Mimir's Elixir.",
                &link(235, "mix_elixir", "Brew Mimir's Elixir"),
            ))
        }
        (7, Q235_LADD) if ctx.has(Q235_MIMIRS_ELIXIR) => MidQuestOutcome::html_only(page(
            "Magister Ladd",
            "Mimir's Elixir is complete! Drink it to gain your subclass reward.",
            &link(235, "finish", "Complete Mimir's Elixir"),
        )),
        _ => MidQuestOutcome::html_only(page(
            "Mimir's Elixir",
            "Continue gathering Pure Silver, True Gold, and Blood Fire for the elixir.",
            "",
        )),
    }
}

fn q235_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let cond = ctx.cond();
    let npc = ctx.active_npc_talk_id;
    match event {
        "start" if !ctx.is_started() && !ctx.is_completed() && ctx.level >= Q235_MIN_LEVEL && ctx.has(Q235_STAR_OF_DESTINY) && npc == Q235_LADD => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 1)))
                .sound(SOUND_ACCEPT);
            out.with_html(page("Magister Ladd", "Ask Wesley in the Ivory Tower how to synthesize Pure Silver.", ""))
        }
        "wesley_tip" if ctx.is_started() && cond == 1 && npc == Q235_WESLEY => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 2)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Wesley", "Mix 1 Lunargent and 1 Quicksilver inside the Alchemical Mixing Jar.", ""))
        }
        "mix_silver"
            if ctx.is_started()
                && (cond == 1 || cond == 2)
                && npc == Q235_JAR
                && ctx.has(Q235_LUNARGENT)
                && ctx.has(Q235_QUICKSILVER)
                && !ctx.has(Q235_PURE_SILVER) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q235_LUNARGENT, 1), (Q235_QUICKSILVER, 1)],
                vec![(Q235_PURE_SILVER, 1)],
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 2),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page("Alchemical Mixing Jar", "Pure Silver created. Show it to Magister Ladd.", ""))
        }
        "show_silver" if ctx.is_started() && cond == 2 && npc == Q235_LADD && ctx.has(Q235_PURE_SILVER) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 3)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Magister Ladd", "Hunt Chimera Pieces in the Silent Valley for a Sage's Stone, then bring it to Joan.", ""))
        }
        "joan_gold" if ctx.is_started() && cond == 3 && npc == Q235_JOAN && ctx.has(Q235_SAGES_STONE) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(vec![(Q235_SAGES_STONE, 1)], vec![(Q235_TRUE_GOLD, 1)], 0, 0, QuestStatus::Started, with_cond(ctx, 4)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Joan", "Take this True Gold to Magister Ladd.", ""))
        }
        "show_gold" if ctx.is_started() && cond == 4 && npc == Q235_LADD && ctx.has(Q235_TRUE_GOLD) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 5)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Magister Ladd", "Obtain Blood Fire from Bloody Guardians in the Lair of Antharas.", ""))
        }
        "mix_elixir"
            if ctx.is_started()
                && cond == 6
                && npc == Q235_JAR
                && ctx.has(Q235_PURE_SILVER)
                && ctx.has(Q235_TRUE_GOLD)
                && ctx.has(Q235_BLOOD_FIRE) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q235_PURE_SILVER, 1), (Q235_TRUE_GOLD, 1), (Q235_BLOOD_FIRE, 1)],
                vec![(Q235_MIMIRS_ELIXIR, 1)],
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 7),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page("Alchemical Mixing Jar", "You brewed Mimir's Elixir. Bring it to Magister Ladd.", ""))
        }
        "finish" if ctx.is_started() && cond == 7 && npc == Q235_LADD && ctx.has(Q235_MIMIRS_ELIXIR) => {
            if !ctx.has(Q235_STAR_OF_DESTINY) {
                return MidQuestOutcome::html_only(page(
                    "Magister Ladd",
                    "You must carry the Star of Destiny to complete Mimir's Elixir.",
                    "",
                ));
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q235_MIMIRS_ELIXIR, 1), (Q235_STAR_OF_DESTINY, 1)],
                vec![(Q235_REWARD_EWA, 1)],
                0,
                0,
                QuestStatus::Completed,
                BTreeMap::new(),
            ))
            .sound(SOUND_FINISH);
            out.with_html(page("Magister Ladd", "Mimir's Elixir is yours, along with a Scroll: Enchant Weapon (Grade A).", ""))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q235_on_kill(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let cond = ctx.cond();
    if cond == 3 && npc_id == Q235_CHIMERA_PIECE && !ctx.has(Q235_SAGES_STONE) {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(Vec::new(), vec![(Q235_SAGES_STONE, 1)], 0, 0, QuestStatus::Started, ctx.variables.clone()))
            .sound(SOUND_ITEMGET);
        return out;
    }
    if cond == 5 && npc_id == Q235_BLOODY_GUARDIAN && !ctx.has(Q235_BLOOD_FIRE) {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(Vec::new(), vec![(Q235_BLOOD_FIRE, 1)], 0, 0, QuestStatus::Started, with_cond(ctx, 6)))
            .sound(SOUND_MIDDLE);
        return out;
    }
    MidQuestOutcome::none()
}

// =========================================================================
// Q241: Possessor of a Precious Soul - 1
// =========================================================================

const Q241_MIN_LEVEL: i32 = 50;
const Q241_TALIEN: i32 = 8739;
const Q241_GABRIELLE: i32 = 7753;
const Q241_GILMORE: i32 = 7754;
const Q241_KANTABILON: i32 = 8042;
const Q241_STEDMIEL: i32 = 7692;
const Q241_VIRGIL: i32 = 8742;
const Q241_OGMAR: i32 = 8744;
const Q241_RAHORAKTI: i32 = 8336;
const Q241_KASANDRA: i32 = 8743;
const Q241_CARADINE: i32 = 8740;
const Q241_NOEL: i32 = 8272;
const Q241_START_NPCS: &[i32] = &[Q241_TALIEN];
const Q241_NPCS: &[i32] = &[
    Q241_TALIEN,
    Q241_GABRIELLE,
    Q241_GILMORE,
    Q241_KANTABILON,
    Q241_STEDMIEL,
    Q241_VIRGIL,
    Q241_OGMAR,
    Q241_RAHORAKTI,
    Q241_KASANDRA,
    Q241_CARADINE,
    Q241_NOEL,
];
const Q241_BARAHAM: i32 = 5113;
const Q241_MALRUK_MOBS: &[i32] = &[244, 245, 283, 284];
const Q241_STAKATO_MOBS: &[i32] = &[1508, 1509, 1510, 1511, 1512];
const Q241_KILL_NPCS: &[i32] = &[5113, 244, 245, 283, 284, 1508, 1509, 1510, 1511, 1512];

const Q241_LEGEND_BOOK: i32 = 7587;
const Q241_POETRY_BOOK: i32 = 7588;
const Q241_ECHO_CRYSTAL: i32 = 7589;
const Q241_MALRUK_CLAW: i32 = 7597;
const Q241_CRIMSON_MOSS: i32 = 7598;
const Q241_MEDICINE: i32 = 7599;
const Q241_LUNARGENT: i32 = 6029;
const Q241_HELLFIRE_OIL: i32 = 6033;
const Q241_VIRGIL_LETTER: i32 = 7677;
const Q241_EXP_REWARD: i64 = 263_043;
const Q241_QUEST_ITEMS: &[i32] = &[
    Q241_LEGEND_BOOK,
    Q241_POETRY_BOOK,
    Q241_ECHO_CRYSTAL,
    Q241_MALRUK_CLAW,
    Q241_CRIMSON_MOSS,
    Q241_MEDICINE,
];

fn q241_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if ctx.is_completed() {
        return MidQuestOutcome::html_only(page("Possessor of a Precious Soul - 1", "You have already completed this chapter.", ""));
    }
    if !ctx.is_started() {
        if npc_id != Q241_TALIEN {
            return MidQuestOutcome::none();
        }
        if ctx.level < Q241_MIN_LEVEL {
            return MidQuestOutcome::html_only(page("Talien", "Return on an active subclass of level 50 or higher.", ""));
        }
        return MidQuestOutcome::html_only(page(
            "Talien",
            "Will you gather the forgotten songs and legends of the ancient heroes?",
            &link(241, "start", "Begin Possessor of a Precious Soul - 1"),
        ));
    }
    let cond = ctx.cond();
    match (cond, npc_id) {
        (1, Q241_GABRIELLE) => MidQuestOutcome::html_only(page("Gabrielle", "Seek Watchman Gilmore at the entrance to Dragon Valley.", &link(241, "gabrielle", "Continue"))),
        (2, Q241_GILMORE) => MidQuestOutcome::html_only(page("Gilmore", "Slay Baraham to recover the Legend of Seventeen.", &link(241, "gilmore", "Accept task"))),
        (4, Q241_TALIEN) if ctx.has(Q241_LEGEND_BOOK) => MidQuestOutcome::html_only(page("Talien", "Bring this next request to Maestro Kantabilon in Heine.", &link(241, "talien_legend", "Deliver Legend of Seventeen"))),
        (5, Q241_KANTABILON) if ctx.count(Q241_MALRUK_CLAW) >= 10 => MidQuestOutcome::html_only(page("Kantabilon", "I will craft the Echo Crystal from those claws.", &link(241, "kantabilon_crystal", "Craft Echo Crystal"))),
        (6, Q241_TALIEN) if ctx.has(Q241_ECHO_CRYSTAL) => MidQuestOutcome::html_only(page("Talien", "Now visit Master Stedmiel in Hunters Village for the Faded Poetry Book.", &link(241, "talien_crystal", "Deliver Echo Crystal"))),
        (7, Q241_STEDMIEL) => MidQuestOutcome::html_only(page("Stedmiel", "Take the Faded Poetry Book back to Talien.", &link(241, "stedmiel_book", "Take Faded Poetry Book"))),
        (8, Q241_TALIEN) if ctx.has(Q241_POETRY_BOOK) => MidQuestOutcome::html_only(page("Talien", "Carry my words to Virgil in Rune Township.", &link(241, "talien_poetry", "Deliver Faded Poetry Book"))),
        (9, Q241_VIRGIL) => MidQuestOutcome::html_only(page("Virgil", "Speak with Ogmar to aid my granddaughter Kasandra.", &link(241, "virgil_start", "Speak with Ogmar"))),
        (10, Q241_OGMAR) => MidQuestOutcome::html_only(page("Ogmar", "Consult Grand Seer Rahorakti in Goddard.", &link(241, "ogmar", "Seek Rahorakti"))),
        (11, Q241_RAHORAKTI) if ctx.count(Q241_CRIMSON_MOSS) >= 5 => MidQuestOutcome::html_only(page("Rahorakti", "Here is the Miraculous Medicine for Kasandra.", &link(241, "rahorakti_med", "Take Medicine"))),
        (12, Q241_KASANDRA) if ctx.has(Q241_MEDICINE) => MidQuestOutcome::html_only(page("Kasandra", "Thank you for saving me. Tell Virgil!", &link(241, "kasandra_heal", "Give Medicine"))),
        (13, Q241_VIRGIL) => MidQuestOutcome::html_only(page("Virgil", "Caradine in Goddard has urgent word for you.", &link(241, "virgil_caradine", "Visit Caradine"))),
        (14, Q241_CARADINE) => MidQuestOutcome::html_only(page("Caradine", "Bring 5 Lunargents and 1 Hellfire Oil to Blacksmith Noel.", &link(241, "caradine_noel", "Accept task"))),
        (15, Q241_NOEL) if ctx.count(Q241_LUNARGENT) >= 5 && ctx.count(Q241_HELLFIRE_OIL) >= 1 => {
            MidQuestOutcome::html_only(page("Noel", "Deliver these materials and return to Caradine.", &link(241, "noel_supply", "Hand over reagents")))
        }
        (16, Q241_CARADINE) => MidQuestOutcome::html_only(page("Caradine", "Take Virgil's Letter to continue your path to Noblesse.", &link(241, "finish", "Receive Virgil's Letter"))),
        _ => MidQuestOutcome::html_only(page("Possessor of a Precious Soul - 1", "Continue following the chain across Aden, Heine, Rune, and Goddard.", "")),
    }
}

fn q241_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let cond = ctx.cond();
    let npc = ctx.active_npc_talk_id;
    let advance = |takes: Vec<(i32, i64)>, gives: Vec<(i32, i64)>, next_cond: i32, title: &str, text: &str| {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(takes, gives, 0, 0, QuestStatus::Started, with_cond(ctx, next_cond)))
            .sound(SOUND_MIDDLE);
        out.with_html(page(title, text, ""))
    };
    match event {
        "start" if !ctx.is_started() && !ctx.is_completed() && ctx.level >= Q241_MIN_LEVEL && npc == Q241_TALIEN => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 1)))
                .sound(SOUND_ACCEPT);
            out.with_html(page("Talien", "Meet Gabrielle in Giran.", ""))
        }
        "gabrielle" if ctx.is_started() && cond == 1 && npc == Q241_GABRIELLE => advance(vec![], vec![], 2, "Gabrielle", "Speak with Gilmore at Dragon Valley."),
        "gilmore" if ctx.is_started() && cond == 2 && npc == Q241_GILMORE => advance(vec![], vec![], 3, "Gilmore", "Defeat Baraham to retrieve the Legend of Seventeen."),
        "talien_legend" if ctx.is_started() && cond == 4 && npc == Q241_TALIEN && ctx.has(Q241_LEGEND_BOOK) => {
            advance(vec![(Q241_LEGEND_BOOK, 1)], vec![], 5, "Talien", "Collect 10 Malruk Succubus Claws for Kantabilon in Heine.")
        }
        "kantabilon_crystal" if ctx.is_started() && cond == 5 && npc == Q241_KANTABILON && ctx.count(Q241_MALRUK_CLAW) >= 10 => {
            advance(vec![(Q241_MALRUK_CLAW, 10)], vec![(Q241_ECHO_CRYSTAL, 1)], 6, "Kantabilon", "Return the Echo Crystal to Talien.")
        }
        "talien_crystal" if ctx.is_started() && cond == 6 && npc == Q241_TALIEN && ctx.has(Q241_ECHO_CRYSTAL) => {
            advance(vec![(Q241_ECHO_CRYSTAL, 1)], vec![], 7, "Talien", "Retrieve the Faded Poetry Book from Stedmiel.")
        }
        "stedmiel_book" if ctx.is_started() && cond == 7 && npc == Q241_STEDMIEL => {
            advance(vec![], vec![(Q241_POETRY_BOOK, 1)], 8, "Stedmiel", "Bring the Faded Poetry Book to Talien.")
        }
        "talien_poetry" if ctx.is_started() && cond == 8 && npc == Q241_TALIEN && ctx.has(Q241_POETRY_BOOK) => {
            advance(vec![(Q241_POETRY_BOOK, 1)], vec![], 9, "Talien", "Speak with Virgil in Rune Township.")
        }
        "virgil_start" if ctx.is_started() && cond == 9 && npc == Q241_VIRGIL => advance(vec![], vec![], 10, "Virgil", "Speak with Ogmar nearby."),
        "ogmar" if ctx.is_started() && cond == 10 && npc == Q241_OGMAR => advance(vec![], vec![], 11, "Ogmar", "Collect 5 Crimson Moss from Splinter Stakatos for Rahorakti."),
        "rahorakti_med" if ctx.is_started() && cond == 11 && npc == Q241_RAHORAKTI && ctx.count(Q241_CRIMSON_MOSS) >= 5 => {
            advance(vec![(Q241_CRIMSON_MOSS, 5)], vec![(Q241_MEDICINE, 1)], 12, "Rahorakti", "Deliver the medicine to Kasandra.")
        }
        "kasandra_heal" if ctx.is_started() && cond == 12 && npc == Q241_KASANDRA && ctx.has(Q241_MEDICINE) => {
            advance(vec![(Q241_MEDICINE, 1)], vec![], 13, "Kasandra", "Inform Virgil that Kasandra is recovering.")
        }
        "virgil_caradine" if ctx.is_started() && cond == 13 && npc == Q241_VIRGIL => advance(vec![], vec![], 14, "Virgil", "Meet Caradine in Goddard."),
        "caradine_noel" if ctx.is_started() && cond == 14 && npc == Q241_CARADINE => advance(vec![], vec![], 15, "Caradine", "Bring 5 Lunargents and 1 Hellfire Oil to Noel."),
        "noel_supply" if ctx.is_started() && cond == 15 && npc == Q241_NOEL && ctx.count(Q241_LUNARGENT) >= 5 && ctx.count(Q241_HELLFIRE_OIL) >= 1 => {
            advance(vec![(Q241_LUNARGENT, 5), (Q241_HELLFIRE_OIL, 1)], vec![], 16, "Noel", "Return to Caradine.")
        }
        "finish" if ctx.is_started() && cond == 16 && npc == Q241_CARADINE => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(MidStepSpec {
                takes: Vec::new(),
                gives: vec![(Q241_VIRGIL_LETTER, 1)],
                exp: Q241_EXP_REWARD,
                sp: 0,
                status: QuestStatus::Completed,
                variables: BTreeMap::new(),
                preserve_live_vars: false,
                pk: None,
                promote_class_to: None,
                grant_noblesse: false,
            })
            .sound(SOUND_FINISH);
            out.with_html(page("Caradine", "Chapter 1 is complete. You received Virgil's Letter.", ""))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q241_on_kill(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let cond = ctx.cond();
    if cond == 3 && npc_id == Q241_BARAHAM && !ctx.has(Q241_LEGEND_BOOK) {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(Vec::new(), vec![(Q241_LEGEND_BOOK, 1)], 0, 0, QuestStatus::Started, with_cond(ctx, 4)))
            .sound(SOUND_MIDDLE);
        return out;
    }
    if cond == 5 && Q241_MALRUK_MOBS.contains(&npc_id) && ctx.count(Q241_MALRUK_CLAW) < 10 {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(Vec::new(), vec![(Q241_MALRUK_CLAW, 1)], 0, 0, QuestStatus::Started, ctx.variables.clone()))
            .sound(SOUND_ITEMGET);
        return out;
    }
    if cond == 11 && Q241_STAKATO_MOBS.contains(&npc_id) && ctx.count(Q241_CRIMSON_MOSS) < 5 {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(Vec::new(), vec![(Q241_CRIMSON_MOSS, 1)], 0, 0, QuestStatus::Started, ctx.variables.clone()))
            .sound(SOUND_ITEMGET);
        return out;
    }
    MidQuestOutcome::none()
}

// =========================================================================
// Q242: Possessor of a Precious Soul - 2
// =========================================================================

const Q242_MIN_LEVEL: i32 = 60;
const Q242_VIRGIL: i32 = 8742;
const Q242_KASANDRA: i32 = 8743;
const Q242_OGMAR: i32 = 8744;
const Q242_MYST_KNIGHT: i32 = 8751;
const Q242_DEAD_ANGEL: i32 = 8752;
const Q242_KALIS: i32 = 7759;
const Q242_MATILD: i32 = 7738;
const Q242_AGNES: i32 = 8588;
const Q242_FALLEN_UNICORN: i32 = 8746;
const Q242_WHITE_UNICORN: i32 = 8747;
const Q242_START_NPCS: &[i32] = &[Q242_VIRGIL];
const Q242_NPCS: &[i32] = &[
    Q242_VIRGIL,
    Q242_KASANDRA,
    Q242_OGMAR,
    Q242_MYST_KNIGHT,
    Q242_DEAD_ANGEL,
    Q242_KALIS,
    Q242_MATILD,
    Q242_AGNES,
    Q242_FALLEN_UNICORN,
    Q242_WHITE_UNICORN,
];
const Q242_RESTRAINER: i32 = 5317;
const Q242_KILL_NPCS: &[i32] = &[Q242_RESTRAINER];

const Q242_VIRGIL_LETTER: i32 = 7677;
const Q242_GOLDEN_HAIR: i32 = 7590;
const Q242_ORB_OF_BINDING: i32 = 7595;
const Q242_SORCERY_INGREDIENT: i32 = 7596;
const Q242_CARADINE_LETTER_2: i32 = 7678;
const Q242_EXP_REWARD: i64 = 455_764;
const Q242_QUEST_ITEMS: &[i32] = &[Q242_GOLDEN_HAIR, Q242_ORB_OF_BINDING, Q242_SORCERY_INGREDIENT];

fn q242_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if ctx.is_completed() {
        return MidQuestOutcome::html_only(page("Possessor of a Precious Soul - 2", "You have already completed this chapter.", ""));
    }
    if !ctx.is_started() {
        if npc_id != Q242_VIRGIL {
            return MidQuestOutcome::none();
        }
        if ctx.level < Q242_MIN_LEVEL || !ctx.has(Q242_VIRGIL_LETTER) {
            return MidQuestOutcome::html_only(page("Virgil", "Reach subclass level 60 and bring Virgil's Letter from chapter 1.", ""));
        }
        return MidQuestOutcome::html_only(page(
            "Virgil",
            "Kasandra is troubled by visions of the Lady of the Lake. Will you investigate?",
            &link(242, "start", "Begin Possessor of a Precious Soul - 2"),
        ));
    }
    let cond = ctx.cond();
    match (cond, npc_id) {
        (1, Q242_KASANDRA) => MidQuestOutcome::html_only(page("Kasandra", "Speak with Ogmar about my vision.", &link(242, "kasandra", "Continue"))),
        (2, Q242_OGMAR) => MidQuestOutcome::html_only(page("Ogmar", "Find the Mysterious Knight in the Swamp of Screams.", &link(242, "ogmar", "Continue"))),
        (3, Q242_MYST_KNIGHT) => MidQuestOutcome::html_only(page("Mysterious Knight", "Search the nearby Dead Angel for a Strand of Golden Hair.", &link(242, "myst_knight", "Continue"))),
        (4, Q242_DEAD_ANGEL) => MidQuestOutcome::html_only(page("Dead Angel", "A Strand of Golden Hair lies beside the fallen angel.", &link(242, "dead_angel", "Take Strand of Golden Hair"))),
        (5, Q242_KALIS) if ctx.has(Q242_GOLDEN_HAIR) => MidQuestOutcome::html_only(page("Kalis", "Ask Alchemist Matild for a Sorcery Ingredient.", &link(242, "kalis_ask", "Deliver Golden Hair"))),
        (6, Q242_MATILD) => MidQuestOutcome::html_only(page("Matild", "Take this Sorcery Ingredient back to Witch Kalis.", &link(242, "matild_ing", "Take Sorcery Ingredient"))),
        (7, Q242_KALIS) if ctx.has(Q242_SORCERY_INGREDIENT) => MidQuestOutcome::html_only(page("Kalis", "Find Saint of Light Agnes in Goddard.", &link(242, "kalis_finish", "Hand over ingredient"))),
        (8, Q242_AGNES) => MidQuestOutcome::html_only(page("Agnes", "Defeat four Restrainers of Glory for Orbs of Binding, then free the Fallen Unicorn.", &link(242, "agnes", "Accept task"))),
        (9, Q242_FALLEN_UNICORN) if ctx.count(Q242_ORB_OF_BINDING) >= 4 => MidQuestOutcome::html_only(page("Fallen Unicorn", "Use the four Orbs of Binding to free the unicorn.", &link(242, "free_unicorn", "Break the seals"))),
        (10, Q242_FALLEN_UNICORN) => MidQuestOutcome::html_only(page("Fallen Unicorn", "The seals are broken. Summon the White Unicorn again if it vanished.", &link(242, "summon_white_unicorn", "Call the White Unicorn"))),
        (10, Q242_WHITE_UNICORN) => MidQuestOutcome::html_only(page("White Unicorn", "The Lady of the Lake is freed. Return to Virgil in Rune.", &link(242, "white_unicorn", "Listen"))),
        (11, Q242_VIRGIL) => MidQuestOutcome::html_only(page("Virgil", "Take Caradine's Letter and continue your journey.", &link(242, "finish", "Complete chapter 2"))),
        _ => MidQuestOutcome::html_only(page("Possessor of a Precious Soul - 2", "Follow Kasandra's vision through the Swamp of Screams and Valley of Saints.", "")),
    }
}

fn q242_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let cond = ctx.cond();
    let npc = ctx.active_npc_talk_id;
    let advance = |takes: Vec<(i32, i64)>, gives: Vec<(i32, i64)>, next_cond: i32, title: &str, text: &str| {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(takes, gives, 0, 0, QuestStatus::Started, with_cond(ctx, next_cond)))
            .sound(SOUND_MIDDLE);
        out.with_html(page(title, text, ""))
    };
    match event {
        "start" if !ctx.is_started() && !ctx.is_completed() && ctx.level >= Q242_MIN_LEVEL && ctx.has(Q242_VIRGIL_LETTER) && npc == Q242_VIRGIL => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 1)))
                .sound(SOUND_ACCEPT);
            out.with_html(page("Virgil", "Speak with Kasandra beside me.", ""))
        }
        "kasandra" if ctx.is_started() && cond == 1 && npc == Q242_KASANDRA => advance(vec![], vec![], 2, "Kasandra", "Speak with Ogmar."),
        "ogmar" if ctx.is_started() && cond == 2 && npc == Q242_OGMAR => advance(vec![], vec![], 3, "Ogmar", "Find the Mysterious Knight in the Swamp of Screams."),
        "myst_knight" if ctx.is_started() && cond == 3 && npc == Q242_MYST_KNIGHT => advance(vec![], vec![], 4, "Mysterious Knight", "Examine the Dead Angel nearby."),
        "dead_angel" if ctx.is_started() && cond == 4 && npc == Q242_DEAD_ANGEL => advance(vec![], vec![(Q242_GOLDEN_HAIR, 1)], 5, "Dead Angel", "Bring the Strand of Golden Hair to Witch Kalis."),
        "kalis_ask" if ctx.is_started() && cond == 5 && npc == Q242_KALIS && ctx.has(Q242_GOLDEN_HAIR) => advance(vec![(Q242_GOLDEN_HAIR, 1)], vec![], 6, "Kalis", "Fetch the Sorcery Ingredient from Alchemist Matild."),
        "matild_ing" if ctx.is_started() && cond == 6 && npc == Q242_MATILD => advance(vec![], vec![(Q242_SORCERY_INGREDIENT, 1)], 7, "Matild", "Deliver the Sorcery Ingredient to Kalis."),
        "kalis_finish" if ctx.is_started() && cond == 7 && npc == Q242_KALIS && ctx.has(Q242_SORCERY_INGREDIENT) => advance(vec![(Q242_SORCERY_INGREDIENT, 1)], vec![], 8, "Kalis", "Speak with Agnes in Goddard."),
        "agnes" if ctx.is_started() && cond == 8 && npc == Q242_AGNES => advance(vec![], vec![], 9, "Agnes", "Collect 4 Orbs of Binding from Restrainers of Glory."),
        "free_unicorn" if ctx.is_started() && cond == 9 && npc == Q242_FALLEN_UNICORN && ctx.count(Q242_ORB_OF_BINDING) >= 4 => {
            let mut out = advance(vec![(Q242_ORB_OF_BINDING, 4)], vec![], 10, "Fallen Unicorn", "The seals shatter! Speak with the White Unicorn.");
            out.spawn_at_npc(Q242_WHITE_UNICORN, 120_000);
            out
        }
        "summon_white_unicorn" if ctx.is_started() && cond == 10 && npc == Q242_FALLEN_UNICORN => {
            let mut out = MidQuestOutcome::html_only(page("Fallen Unicorn", "The White Unicorn appears once more.", ""));
            out.spawn_at_npc(Q242_WHITE_UNICORN, 120_000);
            out
        }
        "white_unicorn" if ctx.is_started() && cond == 10 && npc == Q242_WHITE_UNICORN => advance(vec![], vec![], 11, "White Unicorn", "Return to Virgil in Rune."),
        "finish" if ctx.is_started() && cond == 11 && npc == Q242_VIRGIL && ctx.has(Q242_VIRGIL_LETTER) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(MidStepSpec {
                takes: vec![(Q242_VIRGIL_LETTER, 1)],
                gives: vec![(Q242_CARADINE_LETTER_2, 1)],
                exp: Q242_EXP_REWARD,
                sp: 0,
                status: QuestStatus::Completed,
                variables: BTreeMap::new(),
                preserve_live_vars: false,
                pk: None,
                promote_class_to: None,
                grant_noblesse: false,
            })
            .sound(SOUND_FINISH);
            out.with_html(page("Virgil", "Chapter 2 complete. Take Caradine's Letter to Goddard.", ""))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q242_on_kill(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 9 || npc_id != Q242_RESTRAINER {
        return MidQuestOutcome::none();
    }
    if ctx.count(Q242_ORB_OF_BINDING) >= 4 {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(Vec::new(), vec![(Q242_ORB_OF_BINDING, 1)], 0, 0, QuestStatus::Started, ctx.variables.clone()))
        .sound(SOUND_ITEMGET);
    out
}

// =========================================================================
// Q246: Possessor of a Precious Soul - 3
// =========================================================================

const Q246_MIN_LEVEL: i32 = 65;
const Q246_CARADINE: i32 = 8740;
const Q246_OSSIAN: i32 = 8741;
const Q246_LADD: i32 = 7721;
const Q246_START_NPCS: &[i32] = &[Q246_CARADINE];
const Q246_NPCS: &[i32] = &[Q246_CARADINE, Q246_OSSIAN, Q246_LADD];
const Q246_PILGRIM: i32 = 1541;
const Q246_JUDGE: i32 = 1544;
const Q246_BARAKIEL: i32 = 10325;
const Q246_KILL_NPCS: &[i32] = &[Q246_PILGRIM, Q246_JUDGE, Q246_BARAKIEL];

const Q246_CARADINE_LETTER_2: i32 = 7678;
const Q246_WATERBINDER: i32 = 7591;
const Q246_EVERGREEN: i32 = 7592;
const Q246_RAIN_SONG: i32 = 7593;
const Q246_RELIC_BOX: i32 = 7594;
const Q246_CARADINE_LETTER_3: i32 = 7679;
const Q246_EXP_REWARD: i64 = 719_843;
const Q246_QUEST_ITEMS: &[i32] = &[Q246_WATERBINDER, Q246_EVERGREEN, Q246_RAIN_SONG, Q246_RELIC_BOX];

fn q246_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if ctx.is_completed() {
        return MidQuestOutcome::html_only(page("Possessor of a Precious Soul - 3", "You have already completed this chapter.", ""));
    }
    if !ctx.is_started() {
        if npc_id != Q246_CARADINE {
            return MidQuestOutcome::none();
        }
        if ctx.level < Q246_MIN_LEVEL || !ctx.has(Q246_CARADINE_LETTER_2) {
            return MidQuestOutcome::html_only(page("Caradine", "Reach subclass level 65 and bring Caradine's Letter from chapter 2.", ""));
        }
        return MidQuestOutcome::html_only(page(
            "Caradine",
            "Ossian awaits you to recover the three sacred relics of the goddess.",
            &link(246, "start", "Begin Possessor of a Precious Soul - 3"),
        ));
    }
    let cond = ctx.cond();
    match (cond, npc_id) {
        (1, Q246_OSSIAN) => MidQuestOutcome::html_only(page("Ossian", "Recover Waterbinder from Pilgrims of Splendor and EverGreen from Judges of Splendor.", &link(246, "ossian_start", "Accept task"))),
        (2, Q246_OSSIAN) if ctx.has(Q246_WATERBINDER) && ctx.has(Q246_EVERGREEN) => MidQuestOutcome::html_only(page("Ossian", "Now defeat Flame of Splendor Barakiel for the Staff of Goddess: Rain Song.", &link(246, "ossian_barakiel", "Proceed to Barakiel"))),
        (3, Q246_OSSIAN) if ctx.has(Q246_RAIN_SONG) => MidQuestOutcome::html_only(page("Ossian", "Seal the three relics inside the Relic Box and take it to Magister Ladd.", &link(246, "ossian_box", "Seal Relic Box"))),
        (4, Q246_LADD) if ctx.has(Q246_RELIC_BOX) => MidQuestOutcome::html_only(page("Magister Ladd", "The relics are safe. Take this final letter to Caradine once you reach level 75.", &link(246, "finish", "Deliver Relic Box"))),
        _ => MidQuestOutcome::html_only(page("Possessor of a Precious Soul - 3", "Recover Waterbinder, EverGreen, and Rain Song in the Valley of Saints.", "")),
    }
}

fn q246_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let cond = ctx.cond();
    let npc = ctx.active_npc_talk_id;
    match event {
        "start" if !ctx.is_started() && !ctx.is_completed() && ctx.level >= Q246_MIN_LEVEL && ctx.has(Q246_CARADINE_LETTER_2) && npc == Q246_CARADINE => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 1)))
                .sound(SOUND_ACCEPT);
            out.with_html(page("Caradine", "Speak with Ossian right beside me.", ""))
        }
        "ossian_start" if ctx.is_started() && cond == 1 && npc == Q246_OSSIAN => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 2)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Ossian", "Hunt Pilgrims and Judges of Splendor in the Valley of Saints.", ""))
        }
        "ossian_barakiel" if ctx.is_started() && cond == 2 && npc == Q246_OSSIAN && ctx.has(Q246_WATERBINDER) && ctx.has(Q246_EVERGREEN) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 3)))
                .sound(SOUND_MIDDLE);
            out.with_html(page("Ossian", "Defeat Flame of Splendor Barakiel to reclaim Rain Song.", ""))
        }
        "ossian_box" if ctx.is_started() && cond == 3 && npc == Q246_OSSIAN && ctx.has(Q246_WATERBINDER) && ctx.has(Q246_EVERGREEN) && ctx.has(Q246_RAIN_SONG) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q246_WATERBINDER, 1), (Q246_EVERGREEN, 1), (Q246_RAIN_SONG, 1)],
                vec![(Q246_RELIC_BOX, 1)],
                0,
                0,
                QuestStatus::Started,
                with_cond(ctx, 4),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page("Ossian", "Bring the Relic Box to Magister Ladd in the Ivory Tower.", ""))
        }
        "finish" if ctx.is_started() && cond == 4 && npc == Q246_LADD && ctx.has(Q246_RELIC_BOX) && ctx.has(Q246_CARADINE_LETTER_2) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(MidStepSpec {
                takes: vec![(Q246_RELIC_BOX, 1), (Q246_CARADINE_LETTER_2, 1)],
                gives: vec![(Q246_CARADINE_LETTER_3, 1)],
                exp: Q246_EXP_REWARD,
                sp: 0,
                status: QuestStatus::Completed,
                variables: BTreeMap::new(),
                preserve_live_vars: false,
                pk: None,
                promote_class_to: None,
                grant_noblesse: false,
            })
            .sound(SOUND_FINISH);
            out.with_html(page("Magister Ladd", "Chapter 3 is complete. Bring Caradine's Letter back at level 75.", ""))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q246_on_kill(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let cond = ctx.cond();
    if cond == 2 && npc_id == Q246_PILGRIM && !ctx.has(Q246_WATERBINDER) {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(Vec::new(), vec![(Q246_WATERBINDER, 1)], 0, 0, QuestStatus::Started, ctx.variables.clone()))
            .sound(SOUND_ITEMGET);
        return out;
    }
    if cond == 2 && npc_id == Q246_JUDGE && !ctx.has(Q246_EVERGREEN) {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(Vec::new(), vec![(Q246_EVERGREEN, 1)], 0, 0, QuestStatus::Started, ctx.variables.clone()))
            .sound(SOUND_ITEMGET);
        return out;
    }
    if cond == 3 && npc_id == Q246_BARAKIEL && !ctx.has(Q246_RAIN_SONG) {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(Vec::new(), vec![(Q246_RAIN_SONG, 1)], 0, 0, QuestStatus::Started, ctx.variables.clone()))
            .sound(SOUND_MIDDLE);
        return out;
    }
    MidQuestOutcome::none()
}

// =========================================================================
// Q247: Possessor of a Precious Soul - 4
// =========================================================================

const Q247_MIN_LEVEL: i32 = 75;
const Q247_CARADINE: i32 = 8740;
const Q247_LADY_OF_LAKE: i32 = 8745;
const Q247_START_NPCS: &[i32] = &[Q247_CARADINE];
const Q247_NPCS: &[i32] = &[Q247_CARADINE, Q247_LADY_OF_LAKE];
const Q247_CARADINE_LETTER_3: i32 = 7679;
const Q247_NOBLESSE_TIARA: i32 = 7694;
const Q247_EXP_REWARD: i64 = 93_836;
const Q247_LAKE_COORDS: (i32, i32, i32) = (143_209, 43_968, -3_038);

fn q247_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if ctx.is_completed() {
        return MidQuestOutcome::html_only(page("Possessor of a Precious Soul - 4", "You have already been crowned Noblesse.", ""));
    }
    if !ctx.is_started() {
        if npc_id != Q247_CARADINE {
            return MidQuestOutcome::none();
        }
        if ctx.level < Q247_MIN_LEVEL || !ctx.has(Q247_CARADINE_LETTER_3) {
            return MidQuestOutcome::html_only(page("Caradine", "Reach subclass level 75 and bring the final Caradine's Letter.", ""));
        }
        return MidQuestOutcome::html_only(page(
            "Caradine",
            "The Lady of the Lake awaits you at the Coliseum. Are you ready?",
            &link(247, "start", "Travel to the Lady of the Lake"),
        ));
    }
    if ctx.cond() == 1 && npc_id == Q247_CARADINE {
        return MidQuestOutcome::html_only(page(
            "Caradine",
            "I can teleport you to the Lady of the Lake at the Coliseum.",
            &link(247, "teleport_lake", "Teleport to the Lady of the Lake"),
        ));
    }
    if ctx.cond() == 1 && npc_id == Q247_LADY_OF_LAKE {
        return MidQuestOutcome::html_only(page(
            "Lady of the Lake",
            "Your precious soul has endured every trial. Receive the title of Noblesse and the Noblesse Tiara.",
            &link(247, "finish", "Receive Noblesse status"),
        ));
    }
    MidQuestOutcome::html_only(page("Possessor of a Precious Soul - 4", "Seek the Lady of the Lake at the Coliseum.", ""))
}

fn q247_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let npc = ctx.active_npc_talk_id;
    match event {
        "start" if !ctx.is_started() && !ctx.is_completed() && ctx.level >= Q247_MIN_LEVEL && ctx.has(Q247_CARADINE_LETTER_3) && npc == Q247_CARADINE => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, with_cond(ctx, 1)))
                .sound(SOUND_ACCEPT)
                .teleport(Q247_LAKE_COORDS.0, Q247_LAKE_COORDS.1, Q247_LAKE_COORDS.2);
            out.with_html(page("Caradine", "Speak with the Lady of the Lake before you.", ""))
        }
        "teleport_lake" if ctx.is_started() && ctx.cond() == 1 && npc == Q247_CARADINE => {
            let mut out = MidQuestOutcome::none();
            out.teleport(Q247_LAKE_COORDS.0, Q247_LAKE_COORDS.1, Q247_LAKE_COORDS.2);
            out.with_html(page("Caradine", "May the Lady bless you.", ""))
        }
        "finish" if ctx.is_started() && ctx.cond() == 1 && npc == Q247_LADY_OF_LAKE && ctx.level >= Q247_MIN_LEVEL && ctx.has(Q247_CARADINE_LETTER_3) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(MidStepSpec {
                takes: vec![(Q247_CARADINE_LETTER_3, 1)],
                gives: vec![(Q247_NOBLESSE_TIARA, 1)],
                exp: Q247_EXP_REWARD,
                sp: 0,
                status: QuestStatus::Completed,
                variables: BTreeMap::new(),
                preserve_live_vars: false,
                pk: None,
                promote_class_to: None,
                grant_noblesse: true,
            })
            .sound(SOUND_FINISH);
            out.with_html(page("Lady of the Lake", "Rise as a Noblesse of the realm!", ""))
        }
        _ => MidQuestOutcome::none(),
    }
}

// =========================================================================
// Dispatch & Metadata
// =========================================================================

pub fn meta(id: i32) -> Option<MidQuestMeta> {
    match id {
        234 => Some(MidQuestMeta {
            id: 234,
            name: "Fate's Whisper",
            npcs: Q234_NPCS,
            start_npcs: Q234_START_NPCS,
            kill_npcs: Q234_KILL_NPCS,
            quest_items: Q234_QUEST_ITEMS,
            quest_spawns: &[
                Q234_COFFER_CABRIO,
                Q234_CHEST_KERNON,
                Q234_CHEST_GOLKONDA,
                Q234_CHEST_HALLATE,
            ],
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        235 => Some(MidQuestMeta {
            id: 235,
            name: "Mimir's Elixir",
            npcs: Q235_NPCS,
            start_npcs: Q235_START_NPCS,
            kill_npcs: Q235_KILL_NPCS,
            quest_items: Q235_QUEST_ITEMS,
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        241 => Some(MidQuestMeta {
            id: 241,
            name: "Possessor of a Precious Soul - 1",
            npcs: Q241_NPCS,
            start_npcs: Q241_START_NPCS,
            kill_npcs: Q241_KILL_NPCS,
            quest_items: Q241_QUEST_ITEMS,
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        242 => Some(MidQuestMeta {
            id: 242,
            name: "Possessor of a Precious Soul - 2",
            npcs: Q242_NPCS,
            start_npcs: Q242_START_NPCS,
            kill_npcs: Q242_KILL_NPCS,
            quest_items: Q242_QUEST_ITEMS,
            quest_spawns: &[Q242_WHITE_UNICORN],
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        246 => Some(MidQuestMeta {
            id: 246,
            name: "Possessor of a Precious Soul - 3",
            npcs: Q246_NPCS,
            start_npcs: Q246_START_NPCS,
            kill_npcs: Q246_KILL_NPCS,
            quest_items: Q246_QUEST_ITEMS,
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        247 => Some(MidQuestMeta {
            id: 247,
            name: "Possessor of a Precious Soul - 4",
            npcs: Q247_NPCS,
            start_npcs: Q247_START_NPCS,
            kill_npcs: &[],
            quest_items: &[],
            quest_spawns: &[],
            has_on_kill: false,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        _ => None,
    }
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    match (id, event) {
        (234, "start" | "deliver_orb" | "deliver_scepters" | "deliver_varnish" | "deliver_hammer" | "deliver_mold") => MidEventNpcs::One(Q234_REORIN),
        (234, ev) if ev.starts_with("pick_b_") || ev.starts_with("swap_") => MidEventNpcs::One(Q234_REORIN),
        (234, "take_cabrio_orb") => MidEventNpcs::One(Q234_COFFER_CABRIO),
        (234, "take_hallate") => MidEventNpcs::One(Q234_CHEST_HALLATE),
        (234, "take_kernon") => MidEventNpcs::One(Q234_CHEST_KERNON),
        (234, "take_golkonda") => MidEventNpcs::One(Q234_CHEST_GOLKONDA),
        (234, "cliff_varnish") => MidEventNpcs::One(Q234_CLIFF),
        (234, "ferris_hammer") => MidEventNpcs::One(Q234_FERRIS),
        (234, "zenkin_info") => MidEventNpcs::One(Q234_ZENKIN),
        (234, "kaspar_knife" | "kaspar_blood" | "kaspar_fabric") => MidEventNpcs::One(Q234_KASPAR),
        (235, "start" | "show_silver" | "show_gold" | "finish") => MidEventNpcs::One(Q235_LADD),
        (235, "wesley_tip") => MidEventNpcs::One(Q235_WESLEY),
        (235, "joan_gold") => MidEventNpcs::One(Q235_JOAN),
        (235, "mix_silver" | "mix_elixir") => MidEventNpcs::One(Q235_JAR),
        (241, "start" | "talien_legend" | "talien_crystal" | "talien_poetry") => MidEventNpcs::One(Q241_TALIEN),
        (241, "gabrielle") => MidEventNpcs::One(Q241_GABRIELLE),
        (241, "gilmore") => MidEventNpcs::One(Q241_GILMORE),
        (241, "kantabilon_crystal") => MidEventNpcs::One(Q241_KANTABILON),
        (241, "stedmiel_book") => MidEventNpcs::One(Q241_STEDMIEL),
        (241, "virgil_start" | "virgil_caradine") => MidEventNpcs::One(Q241_VIRGIL),
        (241, "ogmar") => MidEventNpcs::One(Q241_OGMAR),
        (241, "rahorakti_med") => MidEventNpcs::One(Q241_RAHORAKTI),
        (241, "kasandra_heal") => MidEventNpcs::One(Q241_KASANDRA),
        (241, "caradine_noel" | "finish") => MidEventNpcs::One(Q241_CARADINE),
        (241, "noel_supply") => MidEventNpcs::One(Q241_NOEL),
        (242, "start" | "finish") => MidEventNpcs::One(Q242_VIRGIL),
        (242, "kasandra") => MidEventNpcs::One(Q242_KASANDRA),
        (242, "ogmar") => MidEventNpcs::One(Q242_OGMAR),
        (242, "myst_knight") => MidEventNpcs::One(Q242_MYST_KNIGHT),
        (242, "dead_angel") => MidEventNpcs::One(Q242_DEAD_ANGEL),
        (242, "kalis_ask" | "kalis_finish") => MidEventNpcs::One(Q242_KALIS),
        (242, "matild_ing") => MidEventNpcs::One(Q242_MATILD),
        (242, "agnes") => MidEventNpcs::One(Q242_AGNES),
        (242, "free_unicorn" | "summon_white_unicorn") => MidEventNpcs::One(Q242_FALLEN_UNICORN),
        (242, "white_unicorn") => MidEventNpcs::One(Q242_WHITE_UNICORN),
        (246, "start") => MidEventNpcs::One(Q246_CARADINE),
        (246, "ossian_start" | "ossian_barakiel" | "ossian_box") => MidEventNpcs::One(Q246_OSSIAN),
        (246, "finish") => MidEventNpcs::One(Q246_LADD),
        (247, "start" | "teleport_lake") => MidEventNpcs::One(Q247_CARADINE),
        (247, "finish") => MidEventNpcs::One(Q247_LADY_OF_LAKE),
        _ => MidEventNpcs::None,
    }
}

pub fn can_talk(id: i32, ctx: &MidQuestContext) -> bool {
    if ctx.is_completed() {
        return false;
    }
    if matches!(id, 241 | 242 | 246 | 247) && !ctx.is_subclass {
        return false;
    }
    if ctx.is_started() {
        return true;
    }
    match id {
        234 => ctx.level >= Q234_MIN_LEVEL,
        235 => ctx.level >= Q235_MIN_LEVEL && ctx.has(Q235_STAR_OF_DESTINY),
        241 => ctx.level >= Q241_MIN_LEVEL,
        242 => ctx.level >= Q242_MIN_LEVEL && ctx.has(Q242_VIRGIL_LETTER),
        246 => ctx.level >= Q246_MIN_LEVEL && ctx.has(Q246_CARADINE_LETTER_2),
        247 => ctx.level >= Q247_MIN_LEVEL && ctx.has(Q247_CARADINE_LETTER_3),
        _ => false,
    }
}

pub fn on_talk(id: i32, ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if matches!(id, 241 | 242 | 246 | 247) && !ctx.is_subclass {
        return MidQuestOutcome::html_only(page(
            "Possessor of a Precious Soul",
            "This chapter requires an active subclass.",
            "",
        ));
    }
    match id {
        234 => q234_on_talk(ctx, npc_id),
        235 => q235_on_talk(ctx, npc_id),
        241 => q241_on_talk(ctx, npc_id),
        242 => q242_on_talk(ctx, npc_id),
        246 => q246_on_talk(ctx, npc_id),
        247 => q247_on_talk(ctx, npc_id),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_event(id: i32, ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    if matches!(id, 241 | 242 | 246 | 247) && !ctx.is_subclass {
        return MidQuestOutcome::html_only(page(
            "Possessor of a Precious Soul",
            "This chapter requires an active subclass.",
            "",
        ));
    }
    match id {
        234 => q234_on_event(ctx, event),
        235 => q235_on_event(ctx, event),
        241 => q241_on_event(ctx, event),
        242 => q242_on_event(ctx, event),
        246 => q246_on_event(ctx, event),
        247 => q247_on_event(ctx, event),
        _ => MidQuestOutcome::none(),
    }
}

const Q234_ATTACK_NPCS: &[i32] = &[Q234_BAIUM];

pub fn attack_npcs(id: i32) -> &'static [i32] {
    if id == 234 {
        Q234_ATTACK_NPCS
    } else {
        &[]
    }
}

pub fn on_attack(id: i32, ctx: &MidQuestContext, npc_id: i32, damage: i32) -> MidQuestOutcome {
    if id != 234 || !ctx.is_started() || damage <= 0 {
        return MidQuestOutcome::none();
    }
    if ctx.cond() == 8
        && npc_id == Q234_BAIUM
        && ctx.has(Q234_PIPETTE_KNIFE)
        && !ctx.has(Q234_RED_PIPETTE_KNIFE)
    {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            vec![(Q234_PIPETTE_KNIFE, 1)],
            vec![(Q234_RED_PIPETTE_KNIFE, 1)],
            0,
            0,
            QuestStatus::Started,
            ctx.variables.clone(),
        ))
        .sound(SOUND_ITEMGET);
        return out;
    }
    MidQuestOutcome::none()
}

pub fn on_kill(id: i32, ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if matches!(id, 241 | 242 | 246 | 247) && !ctx.is_subclass {
        return MidQuestOutcome::none();
    }
    match id {
        234 => q234_on_kill(ctx, npc_id),
        235 => q235_on_kill(ctx, npc_id),
        241 => q241_on_kill(ctx, npc_id),
        242 => q242_on_kill(ctx, npc_id),
        246 => q246_on_kill(ctx, npc_id),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_abort(id: i32, _ctx: &MidQuestContext) -> MidQuestOutcome {
    let items: &[i32] = match id {
        234 => Q234_QUEST_ITEMS,
        235 => Q235_QUEST_ITEMS,
        241 => Q241_QUEST_ITEMS,
        242 => Q242_QUEST_ITEMS,
        246 => Q246_QUEST_ITEMS,
        247 => &[],
        _ => return MidQuestOutcome::none(),
    };
    let mut out = MidQuestOutcome::none();
    out.abandon(items);
    out
}
