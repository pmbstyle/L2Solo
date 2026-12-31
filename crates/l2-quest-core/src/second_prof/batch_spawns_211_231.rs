//! Pure-safe Rust implementations of C4 second-profession spawn/skill/teleport
//! trial quests: `Q211`, `Q212`, `Q216`, `Q218`, `Q224`, and `Q231`.

use crate::declarative::NameLookup;
use crate::mid_quest::MidEventNpcs;
use crate::second_prof::{
    encode_coords, h_page, held_quest_takes, link, parse_coords, quest_drop_amount, rng_int,
    HStepSpec, SecondProfContext, SecondProfMeta, SecondProfOutcome, ADENA_ITEM_ID,
};

pub const IDS: &[i32] = &[211, 212, 216, 218, 224, 231];

const fn base_meta(id: i32, name: &'static str) -> SecondProfMeta {
    SecondProfMeta {
        id,
        name,
        npcs: &[],
        start_npcs: &[],
        kill_npcs: &[],
        quest_items: &[],
        quest_spawns: &[],
        personal_npcs: &[],
        exclusive_spawns: &[],
        equipped_quest_items: &[],
        quest_recipes: &[],
        attack_npcs: &[],
        skill_npcs: &[],
        radar_points: &[],
        extra_name_item_ids: &[],
        extra_name_npc_ids: &[],
        has_client_condition: false,
        has_on_kill: false,
        has_on_attack: false,
        has_on_summon_death: false,
        has_on_skill_see: false,
        is_pet_quest: false,
        needs_names: false,
        needs_adena_rate: false,
        needs_active_summon: false,
        needs_equipped_weapon: false,
        needs_hatchling: false,
        living_spawn_check_npc: 0,
    }
}

#[derive(Clone, Copy)]
struct HandinRow {
    cond: i32,
    npc: i32,
    next_cond: i32,
    takes: &'static [(i32, i64)],
    gives: &'static [(i32, i64)],
}

fn format_takes(ctx: &SecondProfContext, takes: &[(i32, i64)], names: &dyn NameLookup) -> String {
    takes
        .iter()
        .map(|&(id, amt)| format!("{}: {}/{}", names.item_name(id), ctx.count(id), amt))
        .collect::<Vec<_>>()
        .join("<br>")
}

fn format_visit(
    ctx: &SecondProfContext,
    npc: i32,
    takes: &[(i32, i64)],
    names: &dyn NameLookup,
) -> String {
    format!(
        "Visit {}.<br>{}",
        names.npc_name(npc),
        format_takes(ctx, takes, names)
    )
}

// =========================================================================
// Q211 — Trial of Challenger
// =========================================================================

const Q211_NAME: &str = "Trial of Challenger";
const Q211_RALDO: i32 = 7646;
const Q211_CHEST: i32 = 7647;
const Q211_CLASSES: &[i32] = &[1, 19, 32, 45, 47];
const Q211_NPCS: &[i32] = &[7644, 7645, 7535, Q211_RALDO, Q211_CHEST];
const Q211_START_NPCS: &[i32] = &[7644];
const Q211_KILL_NPCS: &[i32] = &[5110, 5112, 5113, 5114];
const Q211_QUEST_ITEMS: &[i32] = &[2628, 2629, 2630, 2631, 2632];
const Q211_PERSONAL_NPCS: &[i32] = &[Q211_RALDO, Q211_CHEST];
const Q211_RADAR_POINTS: &[[i32; 3]] = &[[176560, -184969, -3729]];
const Q211_RECOVER_NPCS: &[i32] = &[7644, 7645, 7535];

const Q211_META: SecondProfMeta = SecondProfMeta {
    npcs: Q211_NPCS,
    start_npcs: Q211_START_NPCS,
    kill_npcs: Q211_KILL_NPCS,
    quest_items: Q211_QUEST_ITEMS,
    quest_spawns: Q211_PERSONAL_NPCS,
    personal_npcs: Q211_PERSONAL_NPCS,
    radar_points: Q211_RADAR_POINTS,
    has_on_kill: true,
    needs_adena_rate: true,
    ..base_meta(211, Q211_NAME)
};

fn q211_eligible(ctx: &SecondProfContext) -> bool {
    ctx.level >= 35 && Q211_CLASSES.contains(&ctx.class_id)
}

fn q211_encounter_target(ctx: &SecondProfContext, cond: i32) -> Option<(i32, [i32; 3])> {
    let npc_id = if cond == 2 && ctx.has_one(2632) {
        Q211_CHEST
    } else if cond == 7 || cond == 10 {
        Q211_RALDO
    } else {
        return None;
    };
    let coords = ctx.get_non_empty("encounter").and_then(parse_coords)?;
    Some((npc_id, coords))
}

fn q211_event_npcs(event: &str) -> MidEventNpcs {
    match event {
        "start" | "letter" => MidEventNpcs::One(7644),
        "recover" => MidEventNpcs::Many(Q211_RECOVER_NPCS),
        "open" => MidEventNpcs::One(Q211_CHEST),
        "martien" | "eye" => MidEventNpcs::One(7645),
        "raldo" | "finish" => MidEventNpcs::One(Q211_RALDO),
        "filaur" => MidEventNpcs::One(7535),
        _ => MidEventNpcs::None,
    }
}

fn q211_can_talk(ctx: &SecondProfContext) -> bool {
    if Q211_PERSONAL_NPCS.contains(&ctx.target_npc_id) {
        ctx.is_started() && ctx.target_npc_owned
    } else {
        ctx.is_started() || ctx.is_completed() || q211_eligible(ctx)
    }
}

fn q211_on_talk(ctx: &SecondProfContext) -> SecondProfOutcome {
    if ctx.is_completed() {
        return SecondProfOutcome::html_only(h_page(
            Q211_NAME,
            "You have already earned the Mark of Challenger.",
            "",
        ));
    }
    if !ctx.is_started() {
        return SecondProfOutcome::html_only(h_page(
            Q211_NAME,
            "Kash asks you to defeat Shyslassys in the waterfall cave west of the Town of Dion and open her chest.",
            &link(211, "start", "Accept the trial"),
        ));
    }
    let cond = ctx.cond();
    let id = ctx.target_npc_id;
    let mut actions = Vec::new();
    if id == Q211_CHEST && cond == 2 && ctx.has_one(2632) {
        actions.push(link(211, "open", "Open the chest with the broken key"));
    }
    if id == 7644 && cond == 2 && ctx.has_one(2631) {
        actions.push(link(211, "letter", "Show Kash the scroll"));
    }
    if id == 7645 && cond == 3 {
        actions.push(link(211, "martien", "Give Martien the letter"));
    }
    if id == 7645 && cond == 5 {
        actions.push(link(211, "eye", "Give Martien the first watcher eye"));
    }
    if id == Q211_RALDO && cond == 7 {
        actions.push(link(
            211,
            "raldo",
            "Listen to Raldo and give him the second eye",
        ));
    }
    if id == 7535 && (cond == 7 || cond == 8) {
        actions.push(link(211, "filaur", "Ask Filaur about the Mithril Mines"));
    }
    if id == Q211_RALDO && cond == 10 {
        actions.push(link(
            211,
            "finish",
            "Report the death of the Succubus Queen",
        ));
    }
    if Q211_RECOVER_NPCS.contains(&id)
        && [2, 7, 10].contains(&cond)
        && ctx.get_non_empty("encounter").is_some()
    {
        actions.push(link(211, "recover", "Locate the chest or Raldo again"));
    }
    let instruction = match cond {
        1 => "Defeat Shyslassys in the cave west of Dion.",
        2 => {
            if ctx.has_one(2631) {
                "Bring the scroll to Kash in Dion."
            } else {
                "Open the chest left by Shyslassys."
            }
        }
        3 => "Take Kash's letter to Martien in Giran.",
        4 => "Defeat Gorr in the cave near Floran.",
        5 => "Bring the first watcher eye to Martien in Giran.",
        6 => "Defeat Baraham in the cave near Floran.",
        7 => "Speak with Raldo, then visit Elder Filaur in the Dwarven Village at level 36.",
        8 => "Visit Elder Filaur in the Dwarven Village for directions.",
        9 => "Defeat the Succubus Queen in the Mithril Mines.",
        10 => "Speak with Raldo at the Mithril Mines.",
        _ => "",
    };
    SecondProfOutcome::html_only(h_page(Q211_NAME, instruction, &actions.join("<br>")))
}

fn q211_on_event(
    ctx: &SecondProfContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> SecondProfOutcome {
    let talk_id = ctx.active_npc_talk_id;
    let mut out = SecondProfOutcome::none();
    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || !q211_eligible(ctx) {
            return SecondProfOutcome::none();
        }
        out.h_step(HStepSpec::new(1));
        return out.with_retalk(talk_id);
    }
    if !ctx.is_started() {
        return SecondProfOutcome::none();
    }
    let cond = ctx.cond();
    if event == "recover" {
        if let Some((spawn_id, coords)) = q211_encounter_target(ctx, cond) {
            out.spawn(spawn_id, coords, 0);
            return out.with_html(h_page(
                Q211_NAME,
                "Follow the radar to your encounter.",
                "",
            ));
        }
        return SecondProfOutcome::html_only(h_page(
            Q211_NAME,
            "There is no encounter to recover.",
            "",
        ));
    }
    if event == "open" && cond == 2 && ctx.has_all(&[(2632, 1)]) && !ctx.has_one(2631) {
        let mut rewards = vec![(2631, 1)];
        if rng() < 0.2 {
            let n = rng_int(100, rng());
            let bonus: &[i32] = if n > 90 {
                &[2918, 2927, 1943, 1946, 1940]
            } else if n > 70 {
                &[2030, 1904]
            } else if n > 40 {
                &[1936]
            } else {
                &[1940]
            };
            for &item_id in bonus {
                rewards.push((item_id, 1));
            }
        } else {
            let base = f64::from(rng_int(1000, rng()).saturating_add(1));
            let scaled = (base * ctx.rate_adena()).round();
            let adena = if scaled.is_finite() {
                (scaled.min(9_007_199_254_740_991.0) as i64).max(1)
            } else {
                1
            };
            rewards.push((ADENA_ITEM_ID, adena));
        }
        out.h_step(HStepSpec::new(2).takes(vec![(2632, 1)]).gives(rewards));
        out.clear_spawns(Some(Q211_CHEST));
    } else if event == "letter" && cond == 2 && ctx.has_all(&[(2631, 1)]) {
        out.h_step(
            HStepSpec::new(3)
                .takes(vec![(2631, 1)])
                .gives(vec![(2628, 1)]),
        );
    } else if event == "martien" && cond == 3 && ctx.has_all(&[(2628, 1)]) {
        out.h_step(HStepSpec::new(4).takes(vec![(2628, 1)]));
    } else if event == "eye" && cond == 5 && ctx.has_all(&[(2629, 1)]) {
        out.h_step(HStepSpec::new(6).takes(vec![(2629, 1)]));
    } else if event == "raldo" && cond == 7 && ctx.has_all(&[(2630, 1)]) {
        out.h_step(HStepSpec::new(8).takes(vec![(2630, 1)]));
        out.clear_spawns(Some(Q211_RALDO));
    } else if event == "filaur" && (cond == 7 || cond == 8) {
        if ctx.level < 36 {
            return SecondProfOutcome::html_only(h_page(
                Q211_NAME,
                "Return to Filaur at level 36.",
                "",
            ));
        }
        let next = if cond == 7 { 8 } else { 9 };
        out.h_step(HStepSpec::new(next).takes(vec![(2630, ctx.count(2630))]));
        out.clear_spawns(Some(Q211_RALDO));
        out.add_radar([176560, -184969, -3729]);
    } else if event == "finish" && cond == 10 {
        out.h_step(
            HStepSpec::new(0)
                .completed(72394, 11250)
                .takes(held_quest_takes(ctx, Q211_QUEST_ITEMS))
                .gives(vec![(2627, 1), (7562, 8)]),
        );
        out.clear_spawns(None);
        out.clear_radars();
        return out.with_html(h_page(
            Q211_NAME,
            "You have earned the Mark of Challenger.",
            "",
        ));
    } else {
        return SecondProfOutcome::none();
    }
    out.with_retalk(talk_id)
}

fn q211_on_kill(ctx: &SecondProfContext) -> SecondProfOutcome {
    let cond = ctx.cond();
    let id = ctx.target_npc_id;
    let mut out = SecondProfOutcome::none();
    if id == 5110 && cond == 1 {
        let coords = ctx.npc_coords_or([0, 0, 0]);
        out.h_step(
            HStepSpec::new(2)
                .gives(vec![(2632, 1)])
                .var("encounter", encode_coords(coords)),
        );
        out.spawn(Q211_CHEST, coords, 0);
    } else if id == 5112 && cond == 4 {
        out.h_step(HStepSpec::new(5).gives(vec![(2629, 1)]));
    } else if id == 5113 && cond == 6 {
        let coords = ctx.npc_coords_or([21291, 184673, -3313]);
        out.h_step(
            HStepSpec::new(7)
                .gives(vec![(2630, 1)])
                .var("encounter", encode_coords(coords)),
        );
        out.spawn(Q211_RALDO, coords, 0);
    } else if id == 5114 && cond == 9 {
        let coords = ctx.npc_coords_or([176643, -185803, -3677]);
        out.h_step(HStepSpec::new(10).var("encounter", encode_coords(coords)));
        out.spawn(Q211_RALDO, coords, 0);
    }
    out
}

// =========================================================================
// Q212 — Trial of Duty
// =========================================================================

const Q212_NAME: &str = "Trial of Duty";
const Q212_SWORD: i32 = 3027;
const Q212_HEROD: i32 = 5119;
const Q212_TALIANUS: i32 = 7656;
const Q212_NPCS: &[i32] = &[7109, 7116, 7311, 7653, 7654, 7655, Q212_TALIANUS];
const Q212_START_NPCS: &[i32] = &[7109];
const Q212_KILL_NPCS: &[i32] = &[
    144, 190, 191, 200, 201, 270, Q212_HEROD, 577, 578, 579, 580, 581, 582,
];
const Q212_PERSONAL_NPCS: &[i32] = &[Q212_TALIANUS];
const Q212_QUEST_SPAWNS: &[i32] = &[Q212_HEROD, Q212_TALIANUS];
const Q212_BONES: &[i32] = &[2643, 2644, 2645];
const Q212_QUEST_ITEMS: &[i32] = &[
    2634, 2635, 2636, 2637, 2638, 2639, 2640, 2641, 2642, 2643, 2644, 2645, 2646, Q212_SWORD,
];
const Q212_EQUIPPED_ITEMS: &[i32] = &[Q212_SWORD];
const Q212_CLASSES: &[i32] = &[4, 19, 32];
const Q212_RECOVER_NPCS: &[i32] = &[7653, 7654];

const Q212_HANDINS: &[HandinRow] = &[
    HandinRow {
        cond: 1,
        npc: 7653,
        next_cond: 2,
        takes: &[],
        gives: &[(Q212_SWORD, 1)],
    },
    HandinRow {
        cond: 3,
        npc: 7653,
        next_cond: 4,
        takes: &[(2635, 1), (Q212_SWORD, 1)],
        gives: &[],
    },
    HandinRow {
        cond: 4,
        npc: 7654,
        next_cond: 5,
        takes: &[],
        gives: &[],
    },
    HandinRow {
        cond: 6,
        npc: 7654,
        next_cond: 7,
        takes: &[],
        gives: &[(2636, 1)],
    },
    HandinRow {
        cond: 8,
        npc: Q212_TALIANUS,
        next_cond: 9,
        takes: &[(2636, 1), (2639, 1)],
        gives: &[(2637, 1)],
    },
    HandinRow {
        cond: 9,
        npc: 7654,
        next_cond: 10,
        takes: &[(2637, 1)],
        gives: &[],
    },
    HandinRow {
        cond: 10,
        npc: 7655,
        next_cond: 11,
        takes: &[],
        gives: &[],
    },
    HandinRow {
        cond: 12,
        npc: 7655,
        next_cond: 13,
        takes: &[(2641, 20)],
        gives: &[(2640, 1)],
    },
    HandinRow {
        cond: 13,
        npc: 7116,
        next_cond: 14,
        takes: &[(2640, 1)],
        gives: &[],
    },
    HandinRow {
        cond: 15,
        npc: 7116,
        next_cond: 16,
        takes: &[(2643, 1), (2644, 1), (2645, 1)],
        gives: &[(2642, 1)],
    },
    HandinRow {
        cond: 16,
        npc: 7311,
        next_cond: 17,
        takes: &[(2642, 1)],
        gives: &[(2646, 1)],
    },
    HandinRow {
        cond: 17,
        npc: 7116,
        next_cond: 18,
        takes: &[(2646, 1)],
        gives: &[(2634, 1)],
    },
    HandinRow {
        cond: 18,
        npc: 7109,
        next_cond: 0,
        takes: &[(2634, 1)],
        gives: &[(2633, 1), (7562, 8)],
    },
];

const Q212_META: SecondProfMeta = SecondProfMeta {
    npcs: Q212_NPCS,
    start_npcs: Q212_START_NPCS,
    kill_npcs: Q212_KILL_NPCS,
    quest_items: Q212_QUEST_ITEMS,
    quest_spawns: Q212_QUEST_SPAWNS,
    personal_npcs: Q212_PERSONAL_NPCS,
    equipped_quest_items: Q212_EQUIPPED_ITEMS,
    has_on_kill: true,
    needs_names: true,
    needs_equipped_weapon: true,
    living_spawn_check_npc: Q212_HEROD,
    ..base_meta(212, Q212_NAME)
};

fn q212_eligible(ctx: &SecondProfContext) -> bool {
    ctx.level >= 35 && Q212_CLASSES.contains(&ctx.class_id)
}

fn q212_event_npcs(event: &str) -> MidEventNpcs {
    match event {
        "start" => MidEventNpcs::One(7109),
        "handin" => MidEventNpcs::Many(Q212_NPCS),
        "recover" => MidEventNpcs::Many(Q212_RECOVER_NPCS),
        _ => MidEventNpcs::None,
    }
}

fn q212_can_talk(ctx: &SecondProfContext) -> bool {
    if ctx.target_npc_id == Q212_TALIANUS {
        ctx.is_started() && ctx.target_npc_owned
    } else {
        ctx.is_started() || ctx.is_completed() || q212_eligible(ctx)
    }
}

fn q212_on_talk(ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    if ctx.is_completed() {
        return SecondProfOutcome::html_only(h_page(
            Q212_NAME,
            "You have earned the Mark of Duty.",
            "",
        ));
    }
    if !ctx.is_started() {
        return SecondProfOutcome::html_only(h_page(
            Q212_NAME,
            "Grand Master Hannavalt in Giran asks you to prove dignity, justice and loyalty. Begin with Sir Aron Tanford in the southern Wasteland.",
            &link(212, "start", "Accept the trial"),
        ));
    }
    let cond = ctx.cond();
    let id = ctx.target_npc_id;
    let row = Q212_HANDINS.iter().find(|r| r.cond == cond);
    let mut actions = Vec::new();
    if let Some(r) = row {
        if id == r.npc && ctx.has_all(r.takes) && (cond != 6 || ctx.has_one(2639)) {
            let label = if cond == 18 {
                "Receive the Mark of Duty"
            } else {
                "Speak and continue the trial"
            };
            actions.push(link(212, "handin", label));
        }
    }
    let recover_npc = match cond {
        2 => 7653,
        8 => 7654,
        _ => 0,
    };
    if id == recover_npc && ctx.get_non_empty("encounter").is_some() {
        actions.push(link(212, "recover", "Locate the spirit again"));
    }
    let mut text = match cond {
        2 => "Hunt Skeleton Marauders and Raiders in the Wasteland until the Spirit of Sir Herod appears. Equip the Old Knight's Sword to defeat your spirit. If you used another weapon, ask Tanford to locate him again.".to_owned(),
        5 => format!(
            "Hunt Strains and Ghouls in the Execution Grounds to restore Talianus's Report.<br>Report pieces: {}/10.",
            ctx.count(2638)
        ),
        7 => "Carry the Mirror of Orpic and Talianus's Report. Hunt Hangman Trees in the Execution Grounds until the Spirit of Sir Talianus appears.".to_owned(),
        11 => format!(
            "Hunt Leto Lizardmen near Oren for the guards' belongings.<br>Militas articles: {}/20.",
            ctx.count(2641)
        ),
        14 => {
            let bones = Q212_BONES
                .iter()
                .map(|&bone| format!("{}: {}/1", names.item_name(bone), ctx.count(bone)))
                .collect::<Vec<_>>()
                .join("<br>");
            format!(
                "Hunt Breka Orc Overlords near Giran for Sir Athebaldt's skull, ribs and shinbone.<br>{bones}"
            )
        }
        _ => match row {
            Some(r) => format_visit(ctx, r.npc, r.takes, names),
            None => "Follow the trial of dignity, justice and loyalty.".to_owned(),
        },
    };
    if cond == 10 {
        text.push_str("<br>Isael Silvershadow requires level 36.");
    }
    SecondProfOutcome::html_only(h_page(Q212_NAME, &text, &actions.join("<br>")))
}

fn q212_on_event(ctx: &SecondProfContext, event: &str) -> SecondProfOutcome {
    let cond = ctx.cond();
    let id = ctx.active_npc_talk_id;
    let mut out = SecondProfOutcome::none();
    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || !q212_eligible(ctx) {
            return SecondProfOutcome::none();
        }
        out.h_step(HStepSpec::new(1));
        return out.with_retalk(id);
    }
    if !ctx.is_started() {
        return SecondProfOutcome::none();
    }
    if event == "recover" {
        let expected_npc = match cond {
            2 => 7653,
            8 => 7654,
            _ => 0,
        };
        if id != expected_npc {
            return SecondProfOutcome::none();
        }
        let Some(coords) = ctx.get_non_empty("encounter").and_then(parse_coords) else {
            return SecondProfOutcome::none();
        };
        let (spawn_npc, delay) = if cond == 8 {
            (Q212_TALIANUS, 300_000)
        } else {
            (Q212_HEROD, 600_000)
        };
        out.spawn(spawn_npc, coords, delay);
    } else if event == "handin" {
        let Some(row) = Q212_HANDINS.iter().find(|r| r.cond == cond && r.npc == id) else {
            return SecondProfOutcome::none();
        };
        if !ctx.has_all(row.takes) || (cond == 6 && !ctx.has_one(2639)) {
            return SecondProfOutcome::none();
        }
        if cond == 10 && ctx.level < 36 {
            return SecondProfOutcome::html_only(h_page(
                Q212_NAME,
                "Return to Isael Silvershadow at level 36.",
                "",
            ));
        }
        let finish = cond == 18;
        let takes = if finish {
            held_quest_takes(ctx, Q212_QUEST_ITEMS)
        } else {
            row.takes.to_vec()
        };
        let mut step = HStepSpec::new(row.next_cond)
            .takes(takes)
            .gives(row.gives.to_vec());
        if cond == 3 || cond == 8 {
            step = step.var("encounter", "");
        }
        if finish {
            step = step.completed(79832, 3750);
        }
        out.h_step(step);
        if cond == 8 || finish {
            out.clear_spawns(None);
        }
    } else {
        return SecondProfOutcome::none();
    }
    out.with_retalk(id)
}

fn q212_on_kill(ctx: &SecondProfContext, rng: &mut impl FnMut() -> f64) -> SecondProfOutcome {
    let cond = ctx.cond();
    let id = ctx.target_npc_id;
    let mut out = SecondProfOutcome::none();
    if cond == 2 && (id == 190 || id == 191) && rng_int(50, rng()) < 2 {
        if ctx.has_living_personal_spawn {
            return SecondProfOutcome::none();
        }
        let coords = ctx.npc_coords_or(ctx.actor_coords);
        out.h_step(HStepSpec::new(cond).var("encounter", encode_coords(coords)));
        out.spawn(Q212_HEROD, coords, 600_000);
    } else if cond == 2
        && id == Q212_HEROD
        && ctx.target_npc_owned
        && ctx.has_one(Q212_SWORD)
        && ctx.equipped_weapon_id == Q212_SWORD
    {
        out.h_step(HStepSpec::new(3).gives(vec![(2635, 1)]));
        out.clear_spawns(None);
    } else if cond == 5
        && (id == 200 || id == 201)
        && ctx.count(2638) < 10
        && !ctx.has_one(2639)
        && rng_int(2, rng()) == 1
    {
        let complete = ctx.count(2638) == 9;
        let mut step = HStepSpec::new(if complete { 6 } else { cond })
            .gives(vec![(if complete { 2639 } else { 2638 }, 1)]);
        if complete {
            step = step.takes(vec![(2638, 9)]);
        }
        out.h_step(step);
    } else if cond == 7
        && id == 144
        && ctx.has_all(&[(2636, 1), (2639, 1)])
        && rng_int(100, rng()) < 33
    {
        let coords = ctx.npc_coords_or(ctx.actor_coords);
        out.h_step(HStepSpec::new(8).var("encounter", encode_coords(coords)));
        out.spawn(Q212_TALIANUS, coords, 300_000);
    } else if cond == 11 && (577..=582).contains(&id) && ctx.count(2641) < 20 {
        let next = if ctx.count(2641) == 19 { 12 } else { cond };
        out.h_step(HStepSpec::new(next).gives(vec![(2641, 1)]));
    } else if cond == 14 && id == 270 && rng_int(2, rng()) == 1 {
        if let Some(&bone) = Q212_BONES.iter().find(|&&b| !ctx.has_one(b)) {
            let next = if bone == 2645 { 15 } else { cond };
            out.h_step(HStepSpec::new(next).gives(vec![(bone, 1)]));
        }
    }
    out
}

// =========================================================================
// Q216 — Trial of the Guildsman
// =========================================================================

const Q216_NAME: &str = "Trial of the Guildsman";
const Q216_NPCS: &[i32] = &[7103, 7283, 7210, 7688, 7298];
const Q216_START_NPCS: &[i32] = &[7103];
const Q216_KILL_NPCS: &[i32] = &[
    154, 155, 156, 223, 267, 268, 269, 270, 271, 200, 201, 83, 202, 168, 79, 80, 81,
];
const Q216_SKILL_NPCS: &[i32] = &[79, 80, 81];
const Q216_QUEST_RECIPES: &[i32] = &[315, 316];
const Q216_QUEST_ITEMS: &[i32] = &[
    3024, 3025, 3120, 3121, 3122, 3123, 3124, 3125, 3126, 3127, 3128, 3129, 3130, 3131, 3132, 3133,
    3134, 3135, 3136, 3137, 3138, 3139,
];
const Q216_MATERIALS: &[(i32, i32, i64)] = &[
    (200, 3130, 2),
    (201, 3130, 2),
    (83, 3131, 7),
    (202, 3132, 7),
    (168, 3133, 10),
];
const Q216_CLASSES: &[i32] = &[54, 56];

const Q216_META: SecondProfMeta = SecondProfMeta {
    npcs: Q216_NPCS,
    start_npcs: Q216_START_NPCS,
    kill_npcs: Q216_KILL_NPCS,
    quest_items: Q216_QUEST_ITEMS,
    quest_recipes: Q216_QUEST_RECIPES,
    skill_npcs: Q216_SKILL_NPCS,
    has_on_kill: true,
    has_on_skill_see: true,
    ..base_meta(216, Q216_NAME)
};

struct Q216Handin {
    next: Option<i32>,
    takes: Vec<(i32, i64)>,
    gives: Vec<(i32, i64)>,
    var: Option<(&'static str, &'static str)>,
    level: Option<i32>,
    remove_recipes: Vec<i32>,
}

fn q216_eligible(ctx: &SecondProfContext) -> bool {
    Q216_CLASSES.contains(&ctx.class_id) && ctx.level >= 35
}

fn q216_handin(ctx: &SecondProfContext, npc: i32) -> Option<Q216Handin> {
    let cond = ctx.cond();
    let norman = ctx.get_int("norman");
    let pinter = ctx.get_int("pinter");
    if cond == 1 && npc == 7283 {
        return Some(Q216Handin {
            next: Some(2),
            takes: Vec::new(),
            gives: Vec::new(),
            var: None,
            level: None,
            remove_recipes: Vec::new(),
        });
    }
    if cond == 2 && npc == 7103 {
        return Some(Q216Handin {
            next: Some(3),
            takes: Vec::new(),
            gives: Vec::new(),
            var: None,
            level: None,
            remove_recipes: Vec::new(),
        });
    }
    if cond == 4 && npc == 7283 {
        return Some(Q216Handin {
            next: Some(5),
            takes: vec![(3120, 1), (3121, 1)],
            gives: vec![(3122, 1), (3123, 1), (3124, 1), (3024, 1)],
            var: None,
            level: None,
            remove_recipes: Vec::new(),
        });
    }
    if cond != 5 {
        return None;
    }
    if npc == 7210 && norman == 0 {
        return Some(Q216Handin {
            next: None,
            takes: vec![(3123, 1)],
            gives: vec![(3125, 1), (3126, 1)],
            var: Some(("norman", "1")),
            level: None,
            remove_recipes: Vec::new(),
        });
    }
    if npc == 7688 && norman == 1 {
        return Some(Q216Handin {
            next: None,
            takes: vec![(3126, 1)],
            gives: vec![(3127, 1)],
            var: Some(("norman", "2")),
            level: None,
            remove_recipes: Vec::new(),
        });
    }
    if npc == 7210 && norman == 2 {
        return Some(Q216Handin {
            next: None,
            takes: vec![(3128, 30), (3125, 1)],
            gives: vec![(3129, 1)],
            var: Some(("norman", "3")),
            level: None,
            remove_recipes: Vec::new(),
        });
    }
    if npc == 7210 && norman == 3 {
        return Some(Q216Handin {
            next: None,
            takes: vec![(3129, 1), (3130, 70), (3131, 70), (3132, 70), (3133, 70)],
            gives: vec![(3134, 7)],
            var: Some(("norman", "4")),
            level: None,
            remove_recipes: Vec::new(),
        });
    }
    if npc == 7298 && pinter == 0 {
        let mut gives = vec![(3135, 1)];
        if ctx.class_id == 56 {
            gives.push((3025, 1));
        }
        return Some(Q216Handin {
            next: None,
            takes: vec![(3124, 1)],
            gives,
            var: Some(("pinter", "1")),
            level: Some(36),
            remove_recipes: Vec::new(),
        });
    }
    if npc == 7298 && pinter == 1 {
        return Some(Q216Handin {
            next: None,
            takes: vec![(3135, 1), (3136, 70), (3025, ctx.count(3025))],
            gives: vec![(3138, 7)],
            var: Some(("pinter", "2")),
            level: None,
            remove_recipes: vec![316],
        });
    }
    None
}

fn q216_event_npcs(event: &str) -> MidEventNpcs {
    match event {
        "start" | "virtues" | "bribes" => MidEventNpcs::One(7103),
        "handin" => MidEventNpcs::Many(Q216_NPCS),
        _ => MidEventNpcs::None,
    }
}

fn q216_can_talk(ctx: &SecondProfContext) -> bool {
    ctx.is_started() || ctx.is_completed() || q216_eligible(ctx)
}

fn q216_on_talk(ctx: &SecondProfContext) -> SecondProfOutcome {
    if ctx.is_completed() {
        return SecondProfOutcome::html_only(h_page(
            Q216_NAME,
            "You have earned the Mark of Guildsman.",
            "",
        ));
    }
    if !ctx.is_started() {
        return SecondProfOutcome::html_only(h_page(
            Q216_NAME,
            "Valkon charges 2000 adena. Visit Blacksmith Altran on Talking Island and make seven Journeyman Rings.",
            &link(216, "start", "Pay 2000 adena and accept"),
        ));
    }
    let cond = ctx.cond();
    let npc_id = ctx.target_npc_id;
    let mut actions = Vec::new();
    if let Some(row) = q216_handin(ctx, npc_id) {
        if ctx.has_all(&row.takes) {
            actions.push(link(216, "handin", "Speak and continue the trial"));
        }
    }
    if cond == 6 && npc_id == 7103 && ctx.has_all(&[(3139, 7), (3122, 1)]) {
        actions.push(link(
            216,
            "virtues",
            "I learned the virtues of a faithful guild member",
        ));
        actions.push(link(
            216,
            "bribes",
            "I learned how to flatter and bribe guild authorities",
        ));
    }
    let text = match cond {
        1 => "Visit Altran on Talking Island.".to_owned(),
        2 => "Ask Valkon about Altran's arthritis.".to_owned(),
        3 => "Hunt Mandragoras in the Execution Grounds for a Mandragora Berry.".to_owned(),
        4 => "Bring the berry to Altran.".to_owned(),
        5 => format!(
            "Visit Norman in Gludin, Duning in Hunters Village, and Pinter in Gludio. Pinter requires level 36.<br>\
            Norman needs 30 keys from Breka Orcs, then 70 each of Gray Bone Powder (Ghouls/Strains), Granite Whetstone (Granite Golems), Red Pigment (Dead Seekers), and Braided Yarn (Silenos).<br>\
            Pinter needs 70 Amber Beads. Scavengers can use Spoil on Ants, Ant Captains and Ant Overseers; Artisans can craft beads from Amber Lumps.<br>\
            Keys: {}/30; beads: {}/70.",
            ctx.count(3128),
            ctx.count(3136)
        ),
        6 => "Craft seven Journeyman Rings, then report to Valkon. Each ring requires a gem, a decoration bead, 1 Steel, 10 Varnish and 10 D-grade Crystals.".to_owned(),
        _ => String::new(),
    };
    SecondProfOutcome::html_only(h_page(Q216_NAME, &text, &actions.join("<br>")))
}

fn q216_on_event(ctx: &SecondProfContext, event: &str) -> SecondProfOutcome {
    let talk_id = ctx.active_npc_talk_id;
    let mut out = SecondProfOutcome::none();
    if event == "start" {
        if ctx.is_started()
            || ctx.is_completed()
            || !q216_eligible(ctx)
            || !ctx.has_all(&[(ADENA_ITEM_ID, 2000)])
        {
            return SecondProfOutcome::none();
        }
        out.h_step(
            HStepSpec::new(1)
                .takes(vec![(ADENA_ITEM_ID, 2000)])
                .gives(vec![(3120, 1)]),
        );
        return out.with_retalk(talk_id);
    }
    if !ctx.is_started() {
        return SecondProfOutcome::none();
    }
    if event == "handin" {
        let Some(row) = q216_handin(ctx, talk_id) else {
            return SecondProfOutcome::none();
        };
        if !ctx.has_all(&row.takes) {
            return SecondProfOutcome::none();
        }
        if let Some(min_lvl) = row.level {
            if ctx.level < min_lvl {
                return SecondProfOutcome::html_only(h_page(
                    Q216_NAME,
                    "Return to Pinter at level 36.",
                    "",
                ));
            }
        }
        let norman = row
            .var
            .filter(|&(k, _)| k == "norman")
            .map(|(_, v)| v)
            .or_else(|| ctx.get("norman"));
        let pinter = row
            .var
            .filter(|&(k, _)| k == "pinter")
            .map(|(_, v)| v)
            .or_else(|| ctx.get("pinter"));
        let next = if norman == Some("4") && pinter == Some("2") {
            6
        } else {
            row.next.unwrap_or_else(|| ctx.cond())
        };
        let mut step = HStepSpec::new(next)
            .takes(row.takes)
            .gives(row.gives)
            .remove_recipes(row.remove_recipes);
        if let Some((k, v)) = row.var {
            step = step.var(k, v);
        }
        out.h_step(step);
    } else if (event == "virtues" || event == "bribes")
        && ctx.cond() == 6
        && ctx.has_all(&[(3139, 7), (3122, 1)])
    {
        let strong = event == "bribes";
        let mut gives = vec![(3119, 1)];
        if strong {
            gives.push((7562, 8));
        }
        out.h_step(
            HStepSpec::new(0)
                .completed(if strong { 80993 } else { 32000 }, if strong { 12250 } else { 3900 })
                .takes(held_quest_takes(ctx, Q216_QUEST_ITEMS))
                .gives(gives)
                .remove_recipes(Q216_QUEST_RECIPES.to_vec()),
        );
    } else {
        return SecondProfOutcome::none();
    }
    out.with_retalk(talk_id)
}

fn q216_on_kill(ctx: &SecondProfContext, rng: &mut impl FnMut() -> f64) -> SecondProfOutcome {
    let cond = ctx.cond();
    let id = ctx.target_npc_id;
    let mut out = SecondProfOutcome::none();
    if cond == 3 && [154, 155, 156, 223].contains(&id) && ctx.has_one(3120) {
        out.h_step(HStepSpec::new(4).gives(vec![(3121, 1)]));
    } else if cond == 5 && ctx.has_one(3122) {
        if ctx.get_int("norman") == 2 && (267..=271).contains(&id) && rng_int(100, rng()) <= 30 {
            let amount = quest_drop_amount(1, 30, ctx.count(3128));
            if amount > 0 {
                let takes = if ctx.count(3128).saturating_add(amount) == 30 {
                    vec![(3127, 1)]
                } else {
                    Vec::new()
                };
                out.h_step(
                    HStepSpec::new(cond)
                        .takes(takes)
                        .gives(vec![(3128, amount)]),
                );
            }
        } else if let Some(&(_, item_id, base_amt)) = (ctx.get_int("norman") == 3)
            .then(|| Q216_MATERIALS.iter().find(|&&(npc, _, _)| npc == id))
            .flatten()
        {
            let amount = quest_drop_amount(base_amt, 70, ctx.count(item_id));
            if amount > 0 {
                out.h_step(HStepSpec::new(cond).gives(vec![(item_id, amount)]));
            }
        } else if ctx.get_int("pinter") == 1
            && Q216_SKILL_NPCS.contains(&id)
            && ctx.count(3136) < 70
        {
            let bead = rng_int(100, rng()) <= 30;
            if bead {
                let amount = quest_drop_amount(1, 70, ctx.count(3136));
                if amount > 0 {
                    out.h_step(HStepSpec::new(cond).gives(vec![(3136, amount)]));
                }
            } else if ctx.class_id == 56 {
                out.h_step(HStepSpec::new(cond).gives(vec![(3137, 1)]));
            }
        }
    }
    out
}

fn q216_on_skill_see(ctx: &SecondProfContext) -> SecondProfOutcome {
    if ctx.skill_id == 254
        && ctx.class_id == 54
        && ctx.cond() == 5
        && ctx.get_int("pinter") == 1
        && ctx.has_all(&[(3122, 1), (3135, 1)])
        && ctx.spoil_valid
        && Q216_SKILL_NPCS.contains(&ctx.target_npc_id)
    {
        let amount = quest_drop_amount(5, 70, ctx.count(3136));
        if amount > 0 {
            let mut out = SecondProfOutcome::none();
            out.h_step(HStepSpec::new(5).gives(vec![(3136, amount)]));
            out.mark_spoil_seen();
            return out;
        }
    }
    SecondProfOutcome::none()
}

// =========================================================================
// Q218 — Testimony of Life
// =========================================================================

const Q218_NAME: &str = "Testimony of Life";
const Q218_SPEAR: i32 = 3026;
const Q218_NPCS: &[i32] = &[7460, 7154, 7371, 7300, 7419, 7375, 7655];
const Q218_START_NPCS: &[i32] = &[7460];
const Q218_PARTS: &[i32] = &[3166, 3167, 3168, 3169, 3170, 3171];
const Q218_KILL_NPCS: &[i32] = &[550, 176, 82, 84, 86, 87, 88, 233, 145, 581, 582, 5077];
const Q218_QUEST_ITEMS: &[i32] = &[
    Q218_SPEAR, 3141, 3142, 3143, 3144, 3145, 3146, 3147, 3148, 3149, 3150, 3151, 3152, 3153, 3154,
    3155, 3156, 3157, 3158, 3159, 3160, 3161, 3162, 3163, 3164, 3165, 3166, 3167, 3168, 3169, 3170,
    3171,
];
const Q218_EQUIPPED_ITEMS: &[i32] = &[Q218_SPEAR];

const Q218_HANDINS: &[HandinRow] = &[
    HandinRow {
        cond: 1,
        npc: 7154,
        next_cond: 2,
        takes: &[(3141, 1)],
        gives: &[(3144, 1), (3143, 1)],
    },
    HandinRow {
        cond: 2,
        npc: 7371,
        next_cond: 3,
        takes: &[(3143, 1)],
        gives: &[(3145, 1)],
    },
    HandinRow {
        cond: 3,
        npc: 7300,
        next_cond: 4,
        takes: &[(3145, 1)],
        gives: &[(3149, 1)],
    },
    HandinRow {
        cond: 4,
        npc: 7300,
        next_cond: 5,
        takes: &[(3149, 1), (3161, 10), (3162, 20), (3163, 20)],
        gives: &[(3150, 1)],
    },
    HandinRow {
        cond: 5,
        npc: 7371,
        next_cond: 6,
        takes: &[(3150, 1)],
        gives: &[(3146, 1)],
    },
    HandinRow {
        cond: 6,
        npc: 7419,
        next_cond: 7,
        takes: &[(3146, 1)],
        gives: &[(3151, 1), (3152, 1)],
    },
    HandinRow {
        cond: 7,
        npc: 7375,
        next_cond: 8,
        takes: &[(3152, 1)],
        gives: &[(3153, 1)],
    },
    HandinRow {
        cond: 8,
        npc: 7375,
        next_cond: 9,
        takes: &[(3153, 1), (3164, 20), (3165, 20)],
        gives: &[(3154, 1)],
    },
    HandinRow {
        cond: 9,
        npc: 7419,
        next_cond: 10,
        takes: &[(3151, 1), (3154, 1)],
        gives: &[(3155, 1)],
    },
    HandinRow {
        cond: 10,
        npc: 7371,
        next_cond: 12,
        takes: &[(3155, 1)],
        gives: &[(3147, 1)],
    },
    HandinRow {
        cond: 11,
        npc: 7371,
        next_cond: 12,
        takes: &[(3148, 1)],
        gives: &[(3147, 1)],
    },
    HandinRow {
        cond: 12,
        npc: 7655,
        next_cond: 13,
        takes: &[(3147, 1)],
        gives: &[(3156, 1)],
    },
    HandinRow {
        cond: 13,
        npc: 7655,
        next_cond: 14,
        takes: &[
            (3156, 1),
            (3166, 1),
            (3167, 1),
            (3168, 1),
            (3169, 1),
            (3170, 1),
            (3171, 1),
        ],
        gives: &[(3157, 1), (Q218_SPEAR, 1)],
    },
    HandinRow {
        cond: 14,
        npc: 7371,
        next_cond: 15,
        takes: &[(3157, 1)],
        gives: &[(3158, 1)],
    },
    HandinRow {
        cond: 16,
        npc: 7371,
        next_cond: 17,
        takes: &[(3159, 1)],
        gives: &[(3160, 1)],
    },
    HandinRow {
        cond: 17,
        npc: 7154,
        next_cond: 18,
        takes: &[(3144, 1), (3160, 1)],
        gives: &[(3142, 1)],
    },
    HandinRow {
        cond: 18,
        npc: 7460,
        next_cond: 0,
        takes: &[(3142, 1)],
        gives: &[(3140, 1), (7562, 16)],
    },
];

struct Q218Drop {
    cond: i32,
    npcs: &'static [i32],
    item: i32,
    limit: i64,
    chance: f64,
}

const Q218_DROPS: &[Q218Drop] = &[
    Q218Drop {
        cond: 4,
        npcs: &[550],
        item: 3161,
        limit: 10,
        chance: 0.5,
    },
    Q218Drop {
        cond: 4,
        npcs: &[176],
        item: 3163,
        limit: 20,
        chance: 0.5,
    },
    Q218Drop {
        cond: 4,
        npcs: &[82, 84, 86],
        item: 3162,
        limit: 20,
        chance: 0.8,
    },
    Q218Drop {
        cond: 4,
        npcs: &[87, 88],
        item: 3162,
        limit: 20,
        chance: 0.5,
    },
    Q218Drop {
        cond: 8,
        npcs: &[233],
        item: 3164,
        limit: 20,
        chance: 0.5,
    },
    Q218Drop {
        cond: 8,
        npcs: &[145],
        item: 3165,
        limit: 20,
        chance: 0.5,
    },
];

const Q218_META: SecondProfMeta = SecondProfMeta {
    npcs: Q218_NPCS,
    start_npcs: Q218_START_NPCS,
    kill_npcs: Q218_KILL_NPCS,
    quest_items: Q218_QUEST_ITEMS,
    equipped_quest_items: Q218_EQUIPPED_ITEMS,
    has_client_condition: true,
    has_on_kill: true,
    needs_names: true,
    ..base_meta(218, Q218_NAME)
};

fn q218_eligible(ctx: &SecondProfContext) -> bool {
    ctx.race == 1 && ctx.level >= 37
}

fn q218_event_npcs(event: &str) -> MidEventNpcs {
    match event {
        "start" => MidEventNpcs::One(7460),
        "handin" => MidEventNpcs::Many(Q218_NPCS),
        _ => MidEventNpcs::None,
    }
}

fn q218_can_talk(ctx: &SecondProfContext) -> bool {
    ctx.is_started() || ctx.is_completed() || q218_eligible(ctx)
}

fn q218_on_talk(ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    if ctx.is_completed() {
        return SecondProfOutcome::html_only(h_page(
            Q218_NAME,
            "You have earned the Mark of Life.",
            "",
        ));
    }
    if !ctx.is_started() {
        return SecondProfOutcome::html_only(h_page(
            Q218_NAME,
            "Cardien asks you to save the Mother Tree. Take his letter to Hierarch Asterios in the Elven Village.",
            &link(218, "start", "Accept the testimony"),
        ));
    }
    let cond = ctx.cond();
    if let Some(row) = Q218_HANDINS.iter().find(|r| r.cond == cond) {
        let mut body = format_visit(ctx, row.npc, row.takes, names);
        if cond == 10 || cond == 11 {
            body.push_str("<br>Thalia requires level 38 before sending you to Isael Silvershadow.");
        }
        if cond == 4 {
            body.push_str("<br>Hunt Guardian Basilisks, Soldier Ants and Wyrms for Pushkin.");
        }
        if cond == 8 {
            body.push_str("<br>Hunt Marsh Spiders and Harpies for Adonius.");
        }
        if cond == 13 {
            body.push_str(
                "<br>Recover the six spear pieces from Leto Lizardman Shamans and Overlords.",
            );
        }
        let action = if ctx.target_npc_id == row.npc
            && ctx.has_all(row.takes)
            && (cond != 14 || ctx.has_one(Q218_SPEAR))
        {
            link(218, "handin", "Speak and continue the testimony")
        } else {
            String::new()
        };
        return SecondProfOutcome::html_only(h_page(Q218_NAME, &body, &action));
    }
    if cond == 15 {
        return SecondProfOutcome::html_only(h_page(
            Q218_NAME,
            "Find the Unicorn of Eva in the Elven forest. Carry Talin's Spear and the Grail of Purity to collect its tears.",
            "",
        ));
    }
    SecondProfOutcome::none()
}

fn q218_on_event(ctx: &SecondProfContext, event: &str) -> SecondProfOutcome {
    let talk_id = ctx.active_npc_talk_id;
    let mut out = SecondProfOutcome::none();
    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || !q218_eligible(ctx) {
            return SecondProfOutcome::none();
        }
        out.h_step(HStepSpec::new(1).gives(vec![(3141, 1)]));
        return out.with_retalk(talk_id);
    }
    if event == "handin" && ctx.is_started() {
        let cond = ctx.cond();
        let Some(row) = Q218_HANDINS
            .iter()
            .find(|r| r.cond == cond && r.npc == talk_id)
        else {
            return SecondProfOutcome::none();
        };
        if !ctx.has_all(row.takes) || (cond == 14 && !ctx.has_one(Q218_SPEAR)) {
            return SecondProfOutcome::none();
        }
        if (cond == 10 || cond == 11) && ctx.level < 38 {
            if cond == 10 {
                out.h_step(
                    HStepSpec::new(11)
                        .takes(row.takes.to_vec())
                        .gives(vec![(3148, 1)]),
                );
            }
            return out.with_html(h_page(Q218_NAME, "Return to Thalia at level 38.", ""));
        }
        let finish = cond == 18;
        let takes = if finish {
            held_quest_takes(ctx, Q218_QUEST_ITEMS)
        } else {
            row.takes.to_vec()
        };
        let mut step = HStepSpec::new(row.next_cond)
            .takes(takes)
            .gives(row.gives.to_vec());
        if finish {
            step = step.completed(104591, 11250);
        }
        out.h_step(step);
        return out.with_retalk(talk_id);
    }
    SecondProfOutcome::none()
}

fn q218_on_kill(ctx: &SecondProfContext, rng: &mut impl FnMut() -> f64) -> SecondProfOutcome {
    let cond = ctx.cond();
    let id = ctx.target_npc_id;
    let mut out = SecondProfOutcome::none();
    if cond == 15 && id == 5077 && ctx.has_all(&[(3144, 1), (Q218_SPEAR, 1), (3158, 1)]) {
        out.h_step(
            HStepSpec::new(16)
                .takes(vec![(Q218_SPEAR, 1), (3158, 1)])
                .gives(vec![(3159, 1)]),
        );
    } else if cond == 13 && (id == 581 || id == 582) && ctx.has_one(3156) && rng() < 0.5 {
        if let Some(&part) = Q218_PARTS.iter().find(|&&p| !ctx.has_one(p)) {
            out.h_step(HStepSpec::new(cond).gives(vec![(part, 1)]));
        }
    } else if ctx.has_one(3144) {
        if let Some(drop) = Q218_DROPS
            .iter()
            .find(|d| d.cond == cond && d.npcs.contains(&id))
        {
            let req_item = if cond == 4 { 3149 } else { 3153 };
            if !ctx.has_one(req_item) || rng() >= drop.chance {
                return SecondProfOutcome::none();
            }
            let amount = quest_drop_amount(1, drop.limit, ctx.count(drop.item));
            if amount > 0 {
                out.h_step(HStepSpec::new(cond).gives(vec![(drop.item, amount)]));
            }
        }
    }
    out
}

// =========================================================================
// Q224 — Test of Sagittarius
// =========================================================================

const Q224_NAME: &str = "Test of Sagittarius";
const Q224_BOW: i32 = 3028;
const Q224_KADESH: i32 = 5090;
const Q224_NPCS: &[i32] = &[7702, 7626, 7653, 7514, 7717];
const Q224_START_NPCS: &[i32] = &[7702];
const Q224_QUEST_SPAWNS: &[i32] = &[Q224_KADESH];
const Q224_KILL_NPCS: &[i32] = &[
    79, 80, 81, 82, 84, 86, 89, 90, 269, 270, 230, 232, 234, 563, 233, 551, 577, 578, 579, 580,
    581, 582, Q224_KADESH,
];
const Q224_QUEST_ITEMS: &[i32] = &[
    Q224_BOW, 3294, 3295, 3296, 3297, 3298, 3299, 3300, 3301, 3302, 3303, 3304, 3305, 3306,
];
const Q224_EQUIPPED_ITEMS: &[i32] = &[Q224_BOW];
const Q224_CLASSES: &[i32] = &[7, 22, 35];

const Q224_ROWS: &[HandinRow] = &[
    HandinRow {
        cond: 1,
        npc: 7626,
        next_cond: 2,
        takes: &[(3294, 1)],
        gives: &[(3295, 1)],
    },
    HandinRow {
        cond: 2,
        npc: 7653,
        next_cond: 3,
        takes: &[(3295, 1)],
        gives: &[],
    },
    HandinRow {
        cond: 3,
        npc: 7626,
        next_cond: 4,
        takes: &[(3298, 10)],
        gives: &[(3296, 1)],
    },
    HandinRow {
        cond: 4,
        npc: 7514,
        next_cond: 5,
        takes: &[(3296, 1)],
        gives: &[],
    },
    HandinRow {
        cond: 6,
        npc: 7514,
        next_cond: 7,
        takes: &[(3301, 1)],
        gives: &[],
    },
    HandinRow {
        cond: 7,
        npc: 7626,
        next_cond: 8,
        takes: &[],
        gives: &[(3297, 1)],
    },
    HandinRow {
        cond: 8,
        npc: 7717,
        next_cond: 9,
        takes: &[(3297, 1)],
        gives: &[],
    },
    HandinRow {
        cond: 9,
        npc: 7717,
        next_cond: 10,
        takes: &[(3302, 1), (3303, 1), (3304, 1), (3305, 1)],
        gives: &[(Q224_BOW, 1), (17, 10)],
    },
    HandinRow {
        cond: 10,
        npc: 7626,
        next_cond: 11,
        takes: &[],
        gives: &[],
    },
    HandinRow {
        cond: 12,
        npc: 7626,
        next_cond: 0,
        takes: &[(3300, 1), (Q224_BOW, 1)],
        gives: &[(3293, 1)],
    },
];

struct Q224Drop {
    cond: i32,
    npc: i32,
    item: i32,
    limit: i64,
    chance: i32,
}

const Q224_DROPS: &[Q224Drop] = &[
    Q224Drop {
        cond: 3,
        npc: 79,
        item: 3298,
        limit: 10,
        chance: 50,
    },
    Q224Drop {
        cond: 3,
        npc: 80,
        item: 3298,
        limit: 10,
        chance: 50,
    },
    Q224Drop {
        cond: 3,
        npc: 81,
        item: 3298,
        limit: 10,
        chance: 50,
    },
    Q224Drop {
        cond: 3,
        npc: 82,
        item: 3298,
        limit: 10,
        chance: 50,
    },
    Q224Drop {
        cond: 3,
        npc: 84,
        item: 3298,
        limit: 10,
        chance: 50,
    },
    Q224Drop {
        cond: 3,
        npc: 86,
        item: 3298,
        limit: 10,
        chance: 50,
    },
    Q224Drop {
        cond: 3,
        npc: 89,
        item: 3298,
        limit: 10,
        chance: 50,
    },
    Q224Drop {
        cond: 3,
        npc: 90,
        item: 3298,
        limit: 10,
        chance: 50,
    },
    Q224Drop {
        cond: 5,
        npc: 269,
        item: 3299,
        limit: 10,
        chance: 50,
    },
    Q224Drop {
        cond: 5,
        npc: 270,
        item: 3299,
        limit: 10,
        chance: 60,
    },
    Q224Drop {
        cond: 9,
        npc: 230,
        item: 3303,
        limit: 1,
        chance: 10,
    },
    Q224Drop {
        cond: 9,
        npc: 232,
        item: 3303,
        limit: 1,
        chance: 10,
    },
    Q224Drop {
        cond: 9,
        npc: 234,
        item: 3303,
        limit: 1,
        chance: 10,
    },
    Q224Drop {
        cond: 9,
        npc: 563,
        item: 3305,
        limit: 1,
        chance: 10,
    },
    Q224Drop {
        cond: 9,
        npc: 233,
        item: 3304,
        limit: 1,
        chance: 10,
    },
    Q224Drop {
        cond: 9,
        npc: 551,
        item: 3302,
        limit: 1,
        chance: 10,
    },
];

const Q224_META: SecondProfMeta = SecondProfMeta {
    npcs: Q224_NPCS,
    start_npcs: Q224_START_NPCS,
    kill_npcs: Q224_KILL_NPCS,
    quest_items: Q224_QUEST_ITEMS,
    quest_spawns: Q224_QUEST_SPAWNS,
    equipped_quest_items: Q224_EQUIPPED_ITEMS,
    has_client_condition: true,
    has_on_kill: true,
    needs_names: true,
    needs_equipped_weapon: true,
    living_spawn_check_npc: Q224_KADESH,
    ..base_meta(224, Q224_NAME)
};

fn q224_eligible(ctx: &SecondProfContext) -> bool {
    ctx.level >= 39 && Q224_CLASSES.contains(&ctx.class_id)
}

fn q224_event_npcs(event: &str) -> MidEventNpcs {
    match event {
        "start" => MidEventNpcs::One(7702),
        "handin" => MidEventNpcs::Many(Q224_NPCS),
        "recover" => MidEventNpcs::One(7626),
        _ => MidEventNpcs::None,
    }
}

fn q224_can_talk(ctx: &SecondProfContext) -> bool {
    ctx.is_started() || ctx.is_completed() || (ctx.target_npc_id == 7702 && q224_eligible(ctx))
}

fn q224_on_talk(ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    if ctx.is_completed() {
        return SecondProfOutcome::html_only(h_page(
            Q224_NAME,
            "You have earned the Mark of Sagittarius.",
            "",
        ));
    }
    if !ctx.is_started() {
        return SecondProfOutcome::html_only(h_page(
            Q224_NAME,
            "Bernard in Gludin sends you to Hamil in Floran to investigate Brankel's disappearance.",
            &link(224, "start", "Accept the test"),
        ));
    }
    let cond = ctx.cond();
    let row = Q224_ROWS.iter().find(|r| r.cond == cond);
    let mut actions = Vec::new();
    if let Some(r) = row {
        if ctx.target_npc_id == r.npc && ctx.has_all(r.takes) {
            actions.push(link(224, "handin", "Speak and continue the test"));
        }
    }
    if cond == 11 && ctx.target_npc_id == 7626 && ctx.get_non_empty("encounter").is_some() {
        actions.push(link(224, "recover", "Locate Kadesh again"));
    }
    let text = if cond == 11 {
        "Hunt Leto Lizardmen near Oren until Kadesh appears. Wield the Crescent Moon Bow when defeating him. Hamil can locate a lost encounter again.".to_owned()
    } else {
        let hunts = Q224_DROPS
            .iter()
            .filter(|r| r.cond == cond)
            .map(|r| {
                format!(
                    "Hunt {}: {} {}/{}.",
                    names.npc_name(r.npc),
                    names.item_name(r.item),
                    ctx.count(r.item),
                    r.limit
                )
            })
            .collect::<Vec<_>>()
            .join("<br>");
        format!(
            "Visit {}.<br>{hunts}",
            names.npc_name(row.map_or(7514, |r| r.npc))
        )
    };
    SecondProfOutcome::html_only(h_page(Q224_NAME, &text, &actions.join("<br>")))
}

fn q224_on_event(ctx: &SecondProfContext, event: &str) -> SecondProfOutcome {
    let id = ctx.active_npc_talk_id;
    let cond = ctx.cond();
    let mut out = SecondProfOutcome::none();
    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || !q224_eligible(ctx) {
            return SecondProfOutcome::none();
        }
        out.h_step(HStepSpec::new(1).gives(vec![(3294, 1)]));
    } else if ctx.is_started() && event == "recover" && cond == 11 {
        let Some(coords) = ctx.get_non_empty("encounter").and_then(parse_coords) else {
            return SecondProfOutcome::none();
        };
        out.spawn(Q224_KADESH, coords, 0);
    } else if ctx.is_started() && event == "handin" {
        let Some(row) = Q224_ROWS.iter().find(|r| r.cond == cond && r.npc == id) else {
            return SecondProfOutcome::none();
        };
        if !ctx.has_all(row.takes) || (cond == 10 && !ctx.has_one(Q224_BOW)) {
            return SecondProfOutcome::none();
        }
        let finish = row.next_cond == 0;
        let takes = if finish {
            held_quest_takes(ctx, Q224_QUEST_ITEMS)
        } else {
            row.takes.to_vec()
        };
        let mut step = HStepSpec::new(row.next_cond)
            .takes(takes)
            .gives(row.gives.to_vec());
        if finish {
            step = step.completed(54726, 20250);
        }
        out.h_step(step);
        if finish {
            out.clear_spawns(None);
            out.clear_radars();
        }
    } else {
        return SecondProfOutcome::none();
    }
    out.with_retalk(id)
}

fn q224_on_kill(ctx: &SecondProfContext, rng: &mut impl FnMut() -> f64) -> SecondProfOutcome {
    let cond = ctx.cond();
    let id = ctx.target_npc_id;
    let mut out = SecondProfOutcome::none();
    if let Some(row) = Q224_DROPS
        .iter()
        .find(|r| r.cond == cond && r.npc == id && ctx.count(r.item) < r.limit)
    {
        if rng_int(100, rng()) < row.chance {
            let complete = cond == 5 && ctx.count(3299) == 9;
            let mut step = HStepSpec::new(if complete { 6 } else { cond })
                .gives(vec![(if complete { 3301 } else { row.item }, 1)]);
            if complete {
                step = step.takes(vec![(3299, 9)]);
            }
            out.h_step(step);
        }
    } else if cond == 11 && (577..=582).contains(&id) && !ctx.has_living_personal_spawn {
        let blood = ctx.count(3306);
        let roll = i64::from(rng_int(100, rng()));
        if blood.saturating_sub(120).saturating_mul(5) > roll {
            let coords = ctx.npc_coords_or([0, 0, 0]);
            out.h_step(HStepSpec::new(cond).var("encounter", encode_coords(coords)));
            out.spawn(Q224_KADESH, coords, 0);
        } else if blood < 141 {
            out.h_step(HStepSpec::new(cond).gives(vec![(3306, 1)]));
        }
    } else if cond == 11 && id == Q224_KADESH && ctx.target_npc_owned {
        if ctx.equipped_weapon_id == Q224_BOW {
            out.h_step(HStepSpec::new(12).gives(vec![(3300, 1)]));
        }
        out.clear_spawns(None);
    }
    out
}

// =========================================================================
// Q231 — Test of the Maestro
// =========================================================================

const Q231_NAME: &str = "Test of the Maestro";
const Q231_NPCS: &[i32] = &[7531, 7532, 7533, 7535, 7536, 7556, 7671, 7672, 7673, 7675];
const Q231_START_NPCS: &[i32] = &[7531];
const Q231_KILL_NPCS: &[i32] = &[5133, 225, 229, 233];
const Q231_QUEST_ITEMS: &[i32] = &[
    2916, 2864, 2865, 2866, 2868, 2869, 2870, 2871, 2872, 2873, 2874, 2875, 2876, 2877, 2878,
];
const Q231_RECS: &[i32] = &[2864, 2865, 2866];

const Q231_HANDINS: &[HandinRow] = &[
    HandinRow {
        cond: 2,
        npc: 7671,
        next_cond: 3,
        takes: &[],
        gives: &[(2869, 1)],
    },
    HandinRow {
        cond: 3,
        npc: 7675,
        next_cond: 4,
        takes: &[],
        gives: &[],
    },
    HandinRow {
        cond: 5,
        npc: 7671,
        next_cond: 6,
        takes: &[(2869, 1), (2870, 1)],
        gives: &[(2868, 1)],
    },
    HandinRow {
        cond: 6,
        npc: 7533,
        next_cond: 7,
        takes: &[(2868, 1)],
        gives: &[(2864, 1)],
    },
    HandinRow {
        cond: 8,
        npc: 7556,
        next_cond: 9,
        takes: &[(2871, 1)],
        gives: &[(2916, 1)],
    },
    HandinRow {
        cond: 9,
        npc: 7556,
        next_cond: 10,
        takes: &[(2916, 1)],
        gives: &[(2872, 5)],
    },
    HandinRow {
        cond: 10,
        npc: 7536,
        next_cond: 11,
        takes: &[(2872, 5)],
        gives: &[(2866, 1)],
    },
    HandinRow {
        cond: 12,
        npc: 7673,
        next_cond: 13,
        takes: &[(2873, 1)],
        gives: &[(2875, 1)],
    },
    HandinRow {
        cond: 14,
        npc: 7673,
        next_cond: 15,
        takes: &[(2875, 1), (2876, 10), (2877, 10), (2878, 10)],
        gives: &[(2874, 1)],
    },
    HandinRow {
        cond: 15,
        npc: 7535,
        next_cond: 16,
        takes: &[(2874, 1)],
        gives: &[(2865, 1)],
    },
    HandinRow {
        cond: 17,
        npc: 7531,
        next_cond: 0,
        takes: &[(2864, 1), (2865, 1), (2866, 1)],
        gives: &[(2867, 1)],
    },
];

struct Q231Choice {
    npc: i32,
    rec_item: i32,
    next_cond: i32,
    gives: &'static [(i32, i64)],
}

const Q231_CHOICES: &[Q231Choice] = &[
    Q231Choice {
        npc: 7533,
        rec_item: 2864,
        next_cond: 2,
        gives: &[],
    },
    Q231Choice {
        npc: 7536,
        rec_item: 2866,
        next_cond: 8,
        gives: &[(2871, 1)],
    },
    Q231Choice {
        npc: 7535,
        rec_item: 2865,
        next_cond: 12,
        gives: &[(2873, 1)],
    },
];

const Q231_META: SecondProfMeta = SecondProfMeta {
    npcs: Q231_NPCS,
    start_npcs: Q231_START_NPCS,
    kill_npcs: Q231_KILL_NPCS,
    quest_items: Q231_QUEST_ITEMS,
    has_client_condition: true,
    has_on_kill: true,
    needs_names: true,
    ..base_meta(231, Q231_NAME)
};

fn q231_eligible(ctx: &SecondProfContext) -> bool {
    ctx.class_id == 56 && ctx.level >= 39
}

fn q231_find_choice(ctx: &SecondProfContext, cond: i32, npc: i32) -> Option<&'static Q231Choice> {
    if ![1, 7, 11, 16].contains(&cond) {
        return None;
    }
    Q231_CHOICES
        .iter()
        .find(|c| c.npc == npc && !ctx.has_one(c.rec_item))
}

fn q231_event_npcs(event: &str) -> MidEventNpcs {
    match event {
        "start" => MidEventNpcs::One(7531),
        "handin" => MidEventNpcs::Many(Q231_NPCS),
        _ => MidEventNpcs::None,
    }
}

fn q231_can_talk(ctx: &SecondProfContext) -> bool {
    ctx.is_started() || ctx.is_completed() || q231_eligible(ctx)
}

fn q231_on_talk(ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    if ctx.is_completed() {
        return SecondProfOutcome::html_only(h_page(
            Q231_NAME,
            "You have earned the Mark of Maestro.",
            "",
        ));
    }
    if !ctx.is_started() {
        return SecondProfOutcome::html_only(h_page(
            Q231_NAME,
            "Lockirin asks for recommendations from Balanki, Arin and Filaur in the Dwarven Village.",
            &link(231, "start", "Accept the test"),
        ));
    }
    let cond = ctx.cond();
    let id = ctx.target_npc_id;
    let row = Q231_HANDINS.iter().find(|r| r.cond == cond);
    let choice = q231_find_choice(ctx, cond, id).is_some();
    let text = if let Some(r) = row {
        format_visit(ctx, r.npc, r.takes, names)
    } else if cond == 3 {
        "Visit Jailer Dubabah, then the Corpse of Kamur in the cave.".to_owned()
    } else if cond == 4 {
        "Defeat the Evil Eye Lord in the cave to recover Kamur's necklace.".to_owned()
    } else if cond == 13 {
        "Collect ten each of Weird Bee Needles, Marsh Spider Webs and Leech Blood near Cruma Tower.".to_owned()
    } else {
        "Choose the next recommendation from Balanki, Arin or Filaur.".to_owned()
    };
    let action = if choice || row.is_some_and(|r| r.npc == id && ctx.has_all(r.takes)) {
        link(231, "handin", "Speak and continue the test")
    } else {
        String::new()
    };
    SecondProfOutcome::html_only(h_page(Q231_NAME, &text, &action))
}

fn q231_on_event(ctx: &SecondProfContext, event: &str) -> SecondProfOutcome {
    let talk_id = ctx.active_npc_talk_id;
    let mut out = SecondProfOutcome::none();
    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || !q231_eligible(ctx) {
            return SecondProfOutcome::none();
        }
        out.h_step(HStepSpec::new(1));
        return out.with_retalk(talk_id);
    }
    if event == "handin" && ctx.is_started() {
        let cond = ctx.cond();
        if let Some(choice) = q231_find_choice(ctx, cond, talk_id) {
            out.h_step(HStepSpec::new(choice.next_cond).gives(choice.gives.to_vec()));
        } else {
            let Some(row) = Q231_HANDINS
                .iter()
                .find(|r| r.cond == cond && r.npc == talk_id)
            else {
                return SecondProfOutcome::none();
            };
            if !ctx.has_all(row.takes) {
                return SecondProfOutcome::none();
            }
            let complete = row.gives.iter().any(|&(id, _)| Q231_RECS.contains(&id))
                && Q231_RECS
                    .iter()
                    .all(|&id| ctx.has_one(id) || row.gives.iter().any(|&(given, _)| given == id));
            let next = if complete { 17 } else { row.next_cond };
            let finish = cond == 17;
            let takes = if finish {
                held_quest_takes(ctx, Q231_QUEST_ITEMS)
            } else {
                row.takes.to_vec()
            };
            let mut step = HStepSpec::new(next).takes(takes).gives(row.gives.to_vec());
            if finish {
                step = step.completed(154499, 37500);
            }
            out.h_step(step);
            if cond == 8 {
                out.teleport([140352, -194133, -3144]);
            }
        }
        return out.with_retalk(talk_id);
    }
    SecondProfOutcome::none()
}

fn q231_on_kill(ctx: &SecondProfContext) -> SecondProfOutcome {
    let cond = ctx.cond();
    let id = ctx.target_npc_id;
    let mut out = SecondProfOutcome::none();
    if cond == 4 && id == 5133 {
        out.h_step(HStepSpec::new(5).gives(vec![(2870, 1)]));
    } else if cond == 13 && ctx.has_one(2875) {
        let item = match id {
            225 => 2878,
            229 => 2876,
            233 => 2877,
            _ => return SecondProfOutcome::none(),
        };
        let amount = quest_drop_amount(1, 10, ctx.count(item));
        if amount > 0 {
            let all_done = [2876, 2877, 2878].iter().all(|&i| {
                ctx.count(i)
                    .saturating_add(if i == item { amount } else { 0 })
                    >= 10
            });
            let next = if all_done { 14 } else { cond };
            out.h_step(HStepSpec::new(next).gives(vec![(item, amount)]));
        }
    }
    out
}

// =========================================================================
// Public batch dispatchers
// =========================================================================

pub fn reward_items(id: i32) -> Vec<i32> {
    match id {
        211 => vec![ADENA_ITEM_ID, 1904, 1936, 1940, 1943, 1946, 2030, 2918, 2927, 7562],
        216 => vec![3024, 3025, 7562],
        _ => Vec::new(),
    }
}

pub fn meta(id: i32) -> Option<SecondProfMeta> {
    match id {
        211 => Some(Q211_META),
        212 => Some(Q212_META),
        216 => Some(Q216_META),
        218 => Some(Q218_META),
        224 => Some(Q224_META),
        231 => Some(Q231_META),
        _ => None,
    }
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    match id {
        211 => q211_event_npcs(event),
        212 => q212_event_npcs(event),
        216 => q216_event_npcs(event),
        218 => q218_event_npcs(event),
        224 => q224_event_npcs(event),
        231 => q231_event_npcs(event),
        _ => MidEventNpcs::None,
    }
}

fn q218_client_condition(ctx: &SecondProfContext) -> i32 {
    match ctx.cond() {
        1 => 1,
        2 => 2,
        3 => 3,
        4 => {
            if ctx.has_all(&[(3161, 10), (3162, 20), (3163, 20)]) {
                5
            } else {
                4
            }
        }
        5 => 6,
        6 => 7,
        7 => 8,
        8 => {
            if ctx.has_all(&[(3164, 20), (3165, 20)]) {
                10
            } else {
                9
            }
        }
        9 => 11,
        10 => 12,
        11 => 13,
        12 => 14,
        13 => {
            if Q218_PARTS.iter().all(|&p| ctx.has_one(p)) {
                16
            } else {
                15
            }
        }
        14 => 17,
        15 => 18,
        16 => 19,
        17 => 20,
        18 => 21,
        _ => 1,
    }
}

fn q224_client_condition(ctx: &SecondProfContext) -> i32 {
    match ctx.cond() {
        1 => 1,
        2 => 2,
        3 => {
            if ctx.count(3298) >= 10 {
                4
            } else {
                3
            }
        }
        4 => 5,
        5 => 6,
        6 => 7,
        7 => 8,
        8 => 9,
        9 => {
            if ctx.has_all(&[(3302, 1), (3303, 1), (3304, 1), (3305, 1)]) {
                11
            } else {
                10
            }
        }
        10 => 12,
        11 => 13,
        12 => 14,
        _ => 1,
    }
}

fn q231_client_condition(ctx: &SecondProfContext) -> i32 {
    if ctx.cond() >= 17 {
        2
    } else {
        1
    }
}

pub fn client_condition(id: i32, ctx: &SecondProfContext) -> i32 {
    match id {
        218 => q218_client_condition(ctx),
        224 => q224_client_condition(ctx),
        231 => q231_client_condition(ctx),
        _ => 0,
    }
}

pub fn can_talk(id: i32, ctx: &SecondProfContext) -> bool {
    match id {
        211 => q211_can_talk(ctx),
        212 => q212_can_talk(ctx),
        216 => q216_can_talk(ctx),
        218 => q218_can_talk(ctx),
        224 => q224_can_talk(ctx),
        231 => q231_can_talk(ctx),
        _ => false,
    }
}

pub fn on_talk(id: i32, ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    match id {
        211 => q211_on_talk(ctx),
        212 => q212_on_talk(ctx, names),
        216 => q216_on_talk(ctx),
        218 => q218_on_talk(ctx, names),
        224 => q224_on_talk(ctx, names),
        231 => q231_on_talk(ctx, names),
        _ => SecondProfOutcome::none(),
    }
}

pub fn on_event(
    id: i32,
    ctx: &SecondProfContext,
    event: &str,
    _names: &dyn NameLookup,
    rng: &mut impl FnMut() -> f64,
) -> SecondProfOutcome {
    match id {
        211 => q211_on_event(ctx, event, rng),
        212 => q212_on_event(ctx, event),
        216 => q216_on_event(ctx, event),
        218 => q218_on_event(ctx, event),
        224 => q224_on_event(ctx, event),
        231 => q231_on_event(ctx, event),
        _ => SecondProfOutcome::none(),
    }
}

pub fn on_kill(
    id: i32,
    ctx: &SecondProfContext,
    rng: &mut impl FnMut() -> f64,
) -> SecondProfOutcome {
    match id {
        211 => q211_on_kill(ctx),
        212 => q212_on_kill(ctx, rng),
        216 => q216_on_kill(ctx, rng),
        218 => q218_on_kill(ctx, rng),
        224 => q224_on_kill(ctx, rng),
        231 => q231_on_kill(ctx),
        _ => SecondProfOutcome::none(),
    }
}

pub fn on_skill_see(id: i32, ctx: &SecondProfContext) -> SecondProfOutcome {
    match id {
        216 => q216_on_skill_see(ctx),
        _ => SecondProfOutcome::none(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::declarative::QuestStatus;
    use std::collections::BTreeSet;

    fn ctx_with_cond(cond: i32, items: &[(i32, i64)]) -> SecondProfContext {
        let mut ctx = SecondProfContext {
            status: QuestStatus::Started,
            ..Default::default()
        };
        ctx.variables.insert("cond".to_owned(), cond.to_string());
        for &(id, qty) in items {
            ctx.item_counts.insert(id, qty);
        }
        ctx
    }

    #[test]
    fn q231_cond8_teleports_to_ground_floor_z() {
        let mut ctx = ctx_with_cond(8, &[(2871, 1)]);
        ctx.active_npc_talk_id = 7556;
        let out = q231_on_event(&ctx, "handin");
        let teleports: Vec<[i32; 3]> = out
            .actions
            .iter()
            .filter_map(|a| match a {
                crate::second_prof::SecondProfAction::Teleport(coords) => Some(*coords),
                _ => None,
            })
            .collect();
        assert_eq!(teleports, vec![[140352, -194133, -3144]]);
    }

    #[test]
    fn q218_q224_q231_client_conditions_map_to_valid_na_progress_ids() {
        assert!(Q231_META.has_client_condition);

        let mut q231_seen = BTreeSet::new();
        for cond in 1..=17 {
            let v = client_condition(231, &ctx_with_cond(cond, &[]));
            assert!(matches!(v, 1 | 2), "Q231 cond {cond} -> {v}");
            q231_seen.insert(v);
        }
        assert_eq!(q231_seen, BTreeSet::from([1, 2]));
        assert_eq!(client_condition(231, &ctx_with_cond(3, &[])), 1);
        assert_eq!(client_condition(231, &ctx_with_cond(17, &[])), 2);

        let mut q218_seen = BTreeSet::new();
        for cond in 1..=18 {
            let v = client_condition(218, &ctx_with_cond(cond, &[]));
            assert!((1..=21).contains(&v), "Q218 cond {cond} -> {v}");
            q218_seen.insert(v);
        }
        q218_seen.insert(client_condition(
            218,
            &ctx_with_cond(4, &[(3161, 10), (3162, 20), (3163, 20)]),
        ));
        q218_seen.insert(client_condition(
            218,
            &ctx_with_cond(8, &[(3164, 20), (3165, 20)]),
        ));
        q218_seen.insert(client_condition(
            218,
            &ctx_with_cond(
                13,
                &[(3166, 1), (3167, 1), (3168, 1), (3169, 1), (3170, 1), (3171, 1)],
            ),
        ));
        assert_eq!(q218_seen, (1..=21).collect::<BTreeSet<_>>());

        let mut q224_seen = BTreeSet::new();
        for cond in 1..=12 {
            let v = client_condition(224, &ctx_with_cond(cond, &[]));
            assert!((1..=14).contains(&v), "Q224 cond {cond} -> {v}");
            q224_seen.insert(v);
        }
        q224_seen.insert(client_condition(224, &ctx_with_cond(3, &[(3298, 10)])));
        q224_seen.insert(client_condition(
            224,
            &ctx_with_cond(9, &[(3302, 1), (3303, 1), (3304, 1), (3305, 1)]),
        ));
        assert_eq!(q224_seen, (1..=14).collect::<BTreeSet<_>>());
    }
}
