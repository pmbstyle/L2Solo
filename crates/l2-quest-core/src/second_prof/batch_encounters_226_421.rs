//! Pure-safe Rust implementations for second-profession encounter/duel/trial
//! quests (`Q226`, `Q227`, `Q230`, `Q233`) and Little Wing pet quests (`Q420`, `Q421`).

use std::collections::BTreeMap;

use crate::declarative::{NameLookup, QuestStatus};
use crate::mid_quest::MidEventNpcs;
use crate::second_prof::{
    encode_coords, encode_points, h_page, held_quest_takes, link, parse_coords, parse_points,
    rng_int, HStepSpec, PetStepSpec, SecondProfContext, SecondProfMeta, SecondProfOutcome,
};

pub const IDS: &[i32] = &[226, 227, 230, 233, 420, 421];

// =========================================================================
// Public Dispatchers
// =========================================================================

pub fn reward_items(id: i32) -> Vec<i32> {
    match id {
        420 => vec![3499, 3912, 4038],
        _ => Vec::new(),
    }
}

pub fn meta(id: i32) -> Option<SecondProfMeta> {
    match id {
        226 => Some(Q226_META),
        227 => Some(Q227_META),
        230 => Some(Q230_META),
        233 => Some(Q233_META),
        420 => Some(Q420_META),
        421 => Some(Q421_META),
        _ => None,
    }
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    match id {
        226 => q226_event_npcs(event),
        227 => q227_event_npcs(event),
        230 => q230_event_npcs(event),
        233 => q233_event_npcs(event),
        420 => q420_event_npcs(event),
        421 => q421_event_npcs(event),
        _ => MidEventNpcs::None,
    }
}

pub fn client_condition(id: i32, ctx: &SecondProfContext) -> i32 {
    match id {
        420 => {
            let condition = ctx.cond();
            if condition >= 3 {
                condition.saturating_sub(1)
            } else {
                condition
            }
        }
        _ => 0,
    }
}

pub fn can_talk(id: i32, ctx: &SecondProfContext) -> bool {
    match id {
        226 => q226_can_talk(ctx),
        227 => q227_can_talk(ctx),
        230 => q230_can_talk(ctx),
        233 => q233_can_talk(ctx),
        420 => q420_can_talk(ctx),
        421 => q421_can_talk(ctx),
        _ => false,
    }
}

pub fn on_talk(id: i32, ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    match id {
        226 => q226_on_talk(ctx, names),
        227 => q227_on_talk(ctx, names),
        230 => q230_on_talk(ctx, names),
        233 => q233_on_talk(ctx, names),
        420 => q420_on_talk(ctx),
        421 => q421_on_talk(ctx),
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
        226 => q226_on_event(ctx, event),
        227 => q227_on_event(ctx, event),
        230 => q230_on_event(ctx, event, rng),
        233 => q233_on_event(ctx, event),
        420 => q420_on_event(ctx, event, rng),
        421 => q421_on_event(ctx, event),
        _ => SecondProfOutcome::none(),
    }
}

pub fn on_kill(
    id: i32,
    ctx: &SecondProfContext,
    rng: &mut impl FnMut() -> f64,
) -> SecondProfOutcome {
    match id {
        226 => q226_on_kill(ctx),
        227 => q227_on_kill(ctx),
        230 => q230_on_kill(ctx, rng),
        233 => q233_on_kill(ctx, rng),
        420 => q420_on_kill(ctx, rng),
        _ => SecondProfOutcome::none(),
    }
}

pub fn on_attack(
    id: i32,
    ctx: &SecondProfContext,
    rng: &mut impl FnMut() -> f64,
) -> SecondProfOutcome {
    match id {
        230 => q230_on_attack(ctx),
        421 => q421_on_attack(ctx, rng),
        _ => SecondProfOutcome::none(),
    }
}

pub fn on_summon_death(id: i32, ctx: &SecondProfContext) -> SecondProfOutcome {
    match id {
        230 => q230_on_summon_death(ctx),
        _ => SecondProfOutcome::none(),
    }
}

pub fn on_abort(id: i32, ctx: &SecondProfContext) -> SecondProfOutcome {
    match id {
        226 => q226_on_abort(ctx),
        233 => q233_on_abort(ctx),
        227 | 230 | 420 | 421 => {
            let mut out = SecondProfOutcome::none();
            out.abort();
            out
        }
        _ => SecondProfOutcome::none(),
    }
}

// =========================================================================
// Shared Helpers
// =========================================================================

fn offset_points(center: [i32; 3], offsets: &[(i32, i32)]) -> Vec<[i32; 3]> {
    offsets
        .iter()
        .map(|&(dx, dy)| {
            [
                center[0].saturating_add(dx),
                center[1].saturating_add(dy),
                center[2],
            ]
        })
        .collect()
}

fn pet_link(quest_id: i32, event: &str, text: &str) -> String {
    format!(r#"<a action="bypass -h quest {quest_id} {event}">{text}</a><br>"#)
}

fn pet_page(quest_name: &str, text: &str) -> String {
    format!("<html><body>{quest_name}:<br>{text}</body></html>")
}

// =========================================================================
// Q226: Test of the Healer
// =========================================================================

const Q226_NAME: &str = "Test of the Healer";
const Q226_GUIDES: &[i32] = &[7662, 7663, 7664];
const Q226_RADAR_0: [i32; 3] = [-59985, 79234, -3502];
const Q226_RADAR_1: [i32; 3] = [-14158, 44953, -3556];
const Q226_RADAR_2: [i32; 3] = [-44358, 79442, -3634];
const Q226_RADARS: &[[i32; 3]] = &[Q226_RADAR_0, Q226_RADAR_1, Q226_RADAR_2];
const Q226_AMBUSH_0: [i32; 3] = [-97547, 106503, -3405];
const Q226_AMBUSH_1: [i32; 3] = [-97526, 106584, -3405];
const Q226_AMBUSH_2: [i32; 3] = [-97441, 106585, -3405];

const Q226_NPCS: &[i32] = &[
    7327, 7424, 7428, 7473, 7658, 7659, 7660, 7661, 7662, 7663, 7664, 7665, 7674,
];
const Q226_QUEST_ITEMS: &[i32] = &[2810, 2811, 2812, 2813, 2814, 2815, 2816, 2817, 2818, 2819];
const Q226_CHALLENGE_NPCS: &[i32] = &[7428, 7674, 7661];

const Q226_META: SecondProfMeta = SecondProfMeta {
    id: 226,
    name: Q226_NAME,
    npcs: Q226_NPCS,
    start_npcs: &[7473],
    kill_npcs: &[5134, 5122, 5123, 5124, 5125, 5126, 5127],
    quest_items: Q226_QUEST_ITEMS,
    quest_spawns: &[5134, 5122, 5123, 5124, 5125, 5126, 5127],
    personal_npcs: &[],
    exclusive_spawns: &[],
    equipped_quest_items: &[],
    quest_recipes: &[],
    attack_npcs: &[],
    skill_npcs: &[],
    radar_points: Q226_RADARS,
    extra_name_item_ids: &[],
    extra_name_npc_ids: &[],
    has_client_condition: false,
    has_on_kill: true,
    has_on_attack: false,
    has_on_summon_death: false,
    has_on_skill_see: false,
    is_pet_quest: false,
    needs_names: true,
    needs_adena_rate: false,
    needs_active_summon: false,
    needs_equipped_weapon: false,
    needs_hatchling: false,
    living_spawn_check_npc: 0,
};

#[derive(Clone, Copy)]
struct Q226Step {
    cond: i32,
    npc: i32,
    next_cond: i32,
    takes: &'static [(i32, i64)],
    gives: &'static [(i32, i64)],
}

const Q226_LETTERS_TAKES: &[(i32, i64)] = &[(2816, 1), (2817, 1), (2818, 1), (2819, 1)];

const Q226_STEPS: &[Q226Step] = &[
    Q226Step {
        cond: 3,
        npc: 7428,
        next_cond: 4,
        takes: &[(2810, 1)],
        gives: &[],
    },
    Q226Step {
        cond: 4,
        npc: 7424,
        next_cond: 5,
        takes: &[],
        gives: &[],
    },
    Q226Step {
        cond: 5,
        npc: 7658,
        next_cond: 6,
        takes: &[],
        gives: &[],
    },
    Q226Step {
        cond: 7,
        npc: 7660,
        next_cond: 8,
        takes: &[(2812, 1)],
        gives: &[(2814, 1)],
    },
    Q226Step {
        cond: 8,
        npc: 7658,
        next_cond: 9,
        takes: &[(2814, 1)],
        gives: &[(2813, 1)],
    },
    Q226Step {
        cond: 9,
        npc: 7327,
        next_cond: 10,
        takes: &[],
        gives: &[(2815, 1)],
    },
    Q226Step {
        cond: 12,
        npc: 7674,
        next_cond: 13,
        takes: &[(2816, 1)],
        gives: &[],
    },
    Q226Step {
        cond: 19,
        npc: 7661,
        next_cond: 20,
        takes: &[],
        gives: &[],
    },
    Q226Step {
        cond: 20,
        npc: 7665,
        next_cond: 22,
        takes: Q226_LETTERS_TAKES,
        gives: &[(2811, 1)],
    },
    Q226Step {
        cond: 21,
        npc: 7665,
        next_cond: 22,
        takes: Q226_LETTERS_TAKES,
        gives: &[(2811, 1)],
    },
    Q226Step {
        cond: 22,
        npc: 7327,
        next_cond: 23,
        takes: &[(2811, 1)],
        gives: &[],
    },
];

#[derive(Clone, Copy)]
struct Q226Battle {
    mob: i32,
    next_cond: i32,
    give_item: Option<i32>,
}

fn q226_battle(cond: i32) -> Option<Q226Battle> {
    match cond {
        2 => Some(Q226Battle {
            mob: 5134,
            next_cond: 3,
            give_item: None,
        }),
        11 => Some(Q226Battle {
            mob: 5123,
            next_cond: 12,
            give_item: Some(2816),
        }),
        14 => Some(Q226Battle {
            mob: 5124,
            next_cond: 15,
            give_item: Some(2817),
        }),
        16 => Some(Q226Battle {
            mob: 5125,
            next_cond: 17,
            give_item: Some(2818),
        }),
        18 => Some(Q226Battle {
            mob: 5127,
            next_cond: 19,
            give_item: Some(2819),
        }),
        _ => None,
    }
}

#[derive(Clone, Copy)]
struct Q226Challenge {
    npc: i32,
    next_cond: i32,
    req: &'static [(i32, i64)],
    takes: &'static [(i32, i64)],
}

fn q226_challenge(cond: i32) -> Option<Q226Challenge> {
    match cond {
        1 => Some(Q226Challenge {
            npc: 7428,
            next_cond: 2,
            req: &[(2810, 1)],
            takes: &[],
        }),
        10 => Some(Q226Challenge {
            npc: 7674,
            next_cond: 11,
            req: &[(2815, 1)],
            takes: &[(2815, 1)],
        }),
        13 => Some(Q226Challenge {
            npc: 7661,
            next_cond: 14,
            req: &[(2816, 1)],
            takes: &[],
        }),
        15 => Some(Q226Challenge {
            npc: 7661,
            next_cond: 16,
            req: &[(2817, 1)],
            takes: &[],
        }),
        17 => Some(Q226Challenge {
            npc: 7661,
            next_cond: 18,
            req: &[(2818, 1)],
            takes: &[],
        }),
        _ => None,
    }
}

fn q226_summoner(cond: i32) -> Option<i32> {
    match cond {
        2 => Some(7428),
        11 => Some(7674),
        14 | 16 | 18 => Some(7661),
        _ => None,
    }
}

fn q226_eligible(ctx: &SecondProfContext) -> bool {
    ctx.level >= 39 && matches!(ctx.class_id, 4 | 15 | 29 | 19)
}

fn q226_wave_at(cond: i32, center: [i32; 3]) -> Vec<(i32, Vec<[i32; 3]>)> {
    match cond {
        2 => vec![(5134, vec![center])],
        11 => vec![
            (5122, vec![Q226_AMBUSH_0, Q226_AMBUSH_1]),
            (5123, vec![Q226_AMBUSH_2]),
        ],
        14 | 16 => {
            let nearby = offset_points(center, &[(0, 0), (-40, -40), (40, 40)]);
            vec![(if cond == 14 { 5124 } else { 5125 }, nearby)]
        }
        18 => {
            let pair = offset_points(center, &[(0, 0), (-40, -40)]);
            let boss = offset_points(center, &[(40, 40)]);
            vec![(5126, pair), (5127, boss)]
        }
        _ => Vec::new(),
    }
}

fn q226_emit_recover(out: &mut SecondProfOutcome, cond: i32, center: [i32; 3]) {
    for (npc_id, points) in q226_wave_at(cond, center) {
        let remaining = points.len() as i32;
        out.spawn_group(npc_id, points, remaining);
    }
}

fn q226_clear_battle(out: &mut SecondProfOutcome, saved: Option<&str>) {
    out.clear_spawns(None);
    if let Some(raw) = saved.filter(|s| !s.is_empty()) {
        for point in parse_points(raw) {
            out.remove_radar(point);
        }
    }
}

fn q226_event_npcs(event: &str) -> MidEventNpcs {
    match event {
        "start" | "finish" => MidEventNpcs::One(7473),
        "handin" => MidEventNpcs::Many(Q226_NPCS),
        "challenge" | "recover" => MidEventNpcs::Many(Q226_CHALLENGE_NPCS),
        "donate" | "skip" => MidEventNpcs::One(7658),
        "guide" => MidEventNpcs::Many(Q226_GUIDES),
        _ => MidEventNpcs::None,
    }
}

fn q226_can_talk(ctx: &SecondProfContext) -> bool {
    ctx.is_started() || ctx.is_completed() || q226_eligible(ctx)
}

fn q226_on_talk(ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    if ctx.is_completed() {
        return SecondProfOutcome::html_only(h_page(
            Q226_NAME,
            "You have earned the Mark of Healer.",
            "",
        ));
    }
    if !ctx.is_started() {
        return SecondProfOutcome::html_only(h_page(
            Q226_NAME,
            "Priest Bandellos in Giran asks you to find the missing saintess. Begin with Perrin.",
            &link(226, "start", "Accept the test"),
        ));
    }
    let cond = ctx.cond();
    let id = ctx.target_npc_id;
    let row = Q226_STEPS.iter().find(|r| r.cond == cond);
    let text = if let Some(r) = row {
        let items = r
            .takes
            .iter()
            .map(|&(item_id, need)| format!("{}: {}/{}", names.item_name(item_id), ctx.count(item_id), need))
            .collect::<Vec<_>>()
            .join("<br>");
        format!("Visit {}.<br>{}", names.npc_name(r.npc), items)
    } else if cond == 6 {
        String::from(
            "Gupu asks for a donation of 100000 Adena. Donate and find Windy in the Wasteland to earn a Golden Statue and a larger final reward, or continue the search for Kristina without donating.",
        )
    } else if cond == 23 {
        String::from("Return to Bandellos in Giran for the Mark of Healer.")
    } else if let Some(battle) = q226_battle(cond) {
        format!(
            "Defeat {}. If the encounter disappeared, ask the person who summoned it to locate it again.",
            names.npc_name(battle.mob)
        )
    } else {
        String::from("Follow Daurin and the Gludio Elves to the Mysterious Dark Elf.")
    };

    let mut actions = Vec::new();
    if let Some(r) = row {
        if id == r.npc && ctx.has_all(r.takes) {
            actions.push(link(226, "handin", "Speak and continue"));
        }
    }
    if let Some(ch) = q226_challenge(cond) {
        if id == ch.npc && ctx.has_all(ch.req) {
            actions.push(link(226, "challenge", "Begin the encounter"));
        }
    }
    if q226_summoner(cond) == Some(id) && ctx.get_non_empty("encounter").is_some() {
        actions.push(link(226, "recover", "Locate the quest opponents again"));
    }
    if cond == 6 && id == 7658 {
        actions.push(link(226, "donate", "Donate 100000 Adena and help Windy"));
        actions.push(link(226, "skip", "Continue without making a donation"));
    }
    if Q226_GUIDES.contains(&id) && cond >= 13 {
        actions.push(link(
            226,
            "guide",
            if cond >= 20 {
                "Locate Kristina"
            } else {
                "Locate the Mysterious Dark Elf"
            },
        ));
    }
    if cond == 23 && id == 7473 {
        actions.push(link(
            226,
            "finish",
            if ctx.count(2813) > 0 {
                "Return the Golden Statue and receive the mark"
            } else {
                "Receive the Mark of Healer"
            },
        ));
    }
    SecondProfOutcome::html_only(h_page(Q226_NAME, &text, &actions.join("<br>")))
}

fn q226_on_event(ctx: &SecondProfContext, event: &str) -> SecondProfOutcome {
    let cond = ctx.cond();
    let id = ctx.active_npc_talk_id;
    let mut out = SecondProfOutcome::none();

    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || !q226_eligible(ctx) {
            return SecondProfOutcome::none();
        }
        out.h_step(HStepSpec::new(1).gives(vec![(2810, 1)]));
        return out.with_retalk(id);
    }

    if !ctx.is_started() {
        return SecondProfOutcome::none();
    }

    match event {
        "challenge" => {
            let Some(ch) = q226_challenge(cond) else {
                return SecondProfOutcome::none();
            };
            if id != ch.npc || !ctx.has_all(ch.req) {
                return SecondProfOutcome::none();
            }
            q226_clear_battle(&mut out, ctx.get("encounterPoints"));
            let center = ctx.actor_coords;
            let wave = q226_wave_at(ch.next_cond, center);
            let encounter_points: Vec<[i32; 3]> =
                wave.iter().flat_map(|(_, pts)| pts.iter().copied()).collect();
            out.h_step(
                HStepSpec::new(ch.next_cond)
                    .takes(ch.takes.to_vec())
                    .var("encounter", encode_coords(center))
                    .var("encounterPoints", encode_points(&encounter_points)),
            );
            q226_emit_recover(&mut out, ch.next_cond, center);
            out.with_retalk(id)
        }
        "recover" => {
            if q226_summoner(cond) != Some(id) {
                return SecondProfOutcome::none();
            }
            let Some(raw) = ctx.get_non_empty("encounter") else {
                return SecondProfOutcome::none();
            };
            if let Some(center) = parse_coords(raw) {
                q226_emit_recover(&mut out, cond, center);
            }
            out.with_retalk(id)
        }
        "donate" if cond == 6 && ctx.count(57) >= 100_000 && ctx.count(2812) == 0 => {
            out.h_step(
                HStepSpec::new(7)
                    .takes(vec![(57, 100_000)])
                    .gives(vec![(2812, 1)]),
            );
            out.with_retalk(id)
        }
        "skip" if cond == 6 => {
            out.h_step(HStepSpec::new(9));
            out.with_retalk(id)
        }
        "guide" if Q226_GUIDES.contains(&id) && (13..=23).contains(&cond) => {
            if cond == 20 {
                out.h_step(HStepSpec::new(21));
            }
            let radar = if cond >= 20 {
                Q226_RADAR_2
            } else if cond == 13 {
                Q226_RADAR_0
            } else {
                Q226_RADAR_1
            };
            out.add_radar(radar);
            out.with_retalk(id)
        }
        "handin" => {
            let Some(r) = Q226_STEPS.iter().find(|r| r.cond == cond && r.npc == id) else {
                return SecondProfOutcome::none();
            };
            if !ctx.has_all(r.takes) {
                return SecondProfOutcome::none();
            }
            let takes = if cond == 12 {
                Vec::new()
            } else {
                r.takes.to_vec()
            };
            out.h_step(
                HStepSpec::new(r.next_cond)
                    .takes(takes)
                    .gives(r.gives.to_vec()),
            );
            if cond == 12 {
                out.add_radar(Q226_RADAR_0);
            }
            out.with_retalk(id)
        }
        "finish" if cond == 23 && id == 7473 => {
            let statue = ctx.count(2813) > 0;
            let takes = held_quest_takes(ctx, Q226_QUEST_ITEMS);
            let exp = if statue { 134_839 } else { 118_304 };
            let sp = if statue { 50_000 } else { 26_250 };
            out.h_step(
                HStepSpec::new(0)
                    .takes(takes)
                    .gives(vec![(2820, 1)])
                    .completed(exp, sp),
            );
            q226_clear_battle(&mut out, ctx.get("encounterPoints"));
            out.clear_radars();
            out.with_retalk(id)
        }
        _ => SecondProfOutcome::none(),
    }
}

fn q226_on_kill(ctx: &SecondProfContext) -> SecondProfOutcome {
    let Some(row) = q226_battle(ctx.cond()) else {
        return SecondProfOutcome::none();
    };
    if ctx.target_npc_id != row.mob || !ctx.target_npc_owned {
        return SecondProfOutcome::none();
    }
    if let Some(item_id) = row.give_item {
        if ctx.count(item_id) > 0 {
            return SecondProfOutcome::none();
        }
    }
    let mut out = SecondProfOutcome::none();
    let gives = row.give_item.map(|id| vec![(id, 1)]).unwrap_or_default();
    out.h_step(HStepSpec::new(row.next_cond).gives(gives));
    q226_clear_battle(&mut out, ctx.get("encounterPoints"));
    out
}

fn q226_on_abort(ctx: &SecondProfContext) -> SecondProfOutcome {
    let mut out = SecondProfOutcome::none();
    out.abort();
    q226_clear_battle(&mut out, ctx.get("encounterPoints"));
    out.clear_radars();
    out
}

// =========================================================================
// Q227: Test of the Reformer
// =========================================================================

const Q227_NAME: &str = "Test of the Reformer";
const Q227_BONES: &[(i32, i32)] = &[
    (404, 2834),
    (104, 2835),
    (102, 2836),
    (22, 2837),
    (100, 2838),
];
const Q227_LETTERS_TAKES: &[(i32, i64)] = &[(2827, 1), (3037, 1), (2828, 1), (2830, 1)];
const Q227_PILGRIM: [i32; 3] = [-4015, 40141, -3664];
const Q227_INSPECTOR: [i32; 3] = [-4034, 40201, -3665];
const Q227_BETRAYER: [i32; 3] = [-4106, 40174, -3660];
const Q227_WEREWOLF: [i32; 3] = [-9382, -89852, -2333];
const Q227_LIZARDMAN: [i32; 3] = [126019, -179983, -1781];

const Q227_NPCS: &[i32] = &[7118, 7666, 7667, 7668, 7669, 7670, 7732];
const Q227_QUEST_ITEMS: &[i32] = &[
    2822, 2823, 2824, 2825, 2826, 2827, 2828, 2829, 2830, 2831, 2832, 2833, 2834, 2835, 2836, 2837,
    2838, 2839, 3037,
];

const Q227_META: SecondProfMeta = SecondProfMeta {
    id: 227,
    name: Q227_NAME,
    npcs: Q227_NPCS,
    start_npcs: &[7118],
    kill_npcs: &[5099, 5128, 5129, 5130, 5131, 5132, 404, 104, 102, 22, 100],
    quest_items: Q227_QUEST_ITEMS,
    quest_spawns: &[7732, 5128, 5129, 5130, 5131, 5132],
    personal_npcs: &[7732],
    exclusive_spawns: &[],
    equipped_quest_items: &[],
    quest_recipes: &[],
    attack_npcs: &[],
    skill_npcs: &[],
    radar_points: &[
        Q227_PILGRIM,
        Q227_INSPECTOR,
        Q227_BETRAYER,
        Q227_WEREWOLF,
        Q227_LIZARDMAN,
    ],
    extra_name_item_ids: &[],
    extra_name_npc_ids: &[],
    has_client_condition: false,
    has_on_kill: true,
    has_on_attack: false,
    has_on_summon_death: false,
    has_on_skill_see: false,
    is_pet_quest: false,
    needs_names: true,
    needs_adena_rate: false,
    needs_active_summon: false,
    needs_equipped_weapon: false,
    needs_hatchling: false,
    living_spawn_check_npc: 0,
};

#[derive(Clone, Copy)]
struct Q227Step {
    cond: i32,
    npc: i32,
    next_cond: i32,
    takes: &'static [(i32, i64)],
    gives: &'static [(i32, i64)],
}

const Q227_BONE_TAKES: &[(i32, i64)] = &[
    (2829, 1),
    (2834, 1),
    (2835, 1),
    (2836, 1),
    (2837, 1),
    (2838, 1),
];

const Q227_STEPS: &[Q227Step] = &[
    Q227Step {
        cond: 3,
        npc: 7118,
        next_cond: 4,
        takes: &[(2822, 1), (2832, 1)],
        gives: &[(2823, 1)],
    },
    Q227Step {
        cond: 4,
        npc: 7666,
        next_cond: 5,
        takes: &[(2823, 1)],
        gives: &[(2824, 1)],
    },
    Q227Step {
        cond: 7,
        npc: 7668,
        next_cond: 8,
        takes: &[(2826, 1)],
        gives: &[],
    },
    Q227Step {
        cond: 9,
        npc: 7668,
        next_cond: 9,
        takes: &[(2833, 1)],
        gives: &[(2827, 1)],
    },
    Q227Step {
        cond: 9,
        npc: 7666,
        next_cond: 10,
        takes: &[(2827, 1), (2826, 1)],
        gives: &[(2825, 3)],
    },
    Q227Step {
        cond: 12,
        npc: 7669,
        next_cond: 13,
        takes: &[(2825, 1)],
        gives: &[(3037, 1)],
    },
    Q227Step {
        cond: 15,
        npc: 7670,
        next_cond: 16,
        takes: &[(2825, 1)],
        gives: &[(2828, 1)],
    },
    Q227Step {
        cond: 16,
        npc: 7667,
        next_cond: 17,
        takes: &[(2825, 1)],
        gives: &[(2829, 1)],
    },
    Q227Step {
        cond: 18,
        npc: 7667,
        next_cond: 19,
        takes: Q227_BONE_TAKES,
        gives: &[(2830, 1)],
    },
];

type Q227Challenge = (i32, i32, &'static [(i32, i64)]);

fn q227_challenge(cond: i32) -> Option<Q227Challenge> {
    match cond {
        5 => Some((7668, 6, &[(2824, 1)])),
        10 => Some((7669, 11, &[(2825, 1)])),
        13 => Some((7670, 14, &[(2825, 1)])),
        _ => None,
    }
}

fn q227_battle(cond: i32) -> Option<(i32, i32, Option<i32>)> {
    match cond {
        2 => Some((5128, 3, Some(2832))),
        6 => Some((5129, 7, None)),
        8 => Some((5130, 9, Some(2833))),
        11 => Some((5131, 12, None)),
        14 => Some((5132, 15, None)),
        _ => None,
    }
}

fn q227_summoner(cond: i32) -> Option<i32> {
    match cond {
        2 => Some(7118),
        6..=8 => Some(7668),
        11 => Some(7669),
        14 => Some(7670),
        _ => None,
    }
}

fn q227_eligible(ctx: &SecondProfContext) -> bool {
    ctx.level >= 39 && matches!(ctx.class_id, 15 | 42)
}

fn q227_emit_recover(out: &mut SecondProfOutcome, ctx: &SecondProfContext, cond: i32) {
    if cond == 2 {
        if let Some(pt) = ctx.get_non_empty("encounter").and_then(parse_coords) {
            out.spawn(5128, pt, 300_000);
        }
    }
    if (cond == 6 || cond == 7) && ctx.count(2826) == 0 {
        out.spawn(7732, Q227_PILGRIM, 0);
    }
    match cond {
        6 => {
            out.spawn(5129, Q227_INSPECTOR, 0);
        }
        8 => {
            out.spawn(5130, Q227_BETRAYER, 0);
        }
        11 => {
            out.spawn(5131, Q227_WEREWOLF, 0);
        }
        14 => {
            out.spawn(5132, Q227_LIZARDMAN, 0);
        }
        _ => {}
    }
}

fn q227_event_npcs(event: &str) -> MidEventNpcs {
    match event {
        "start" => MidEventNpcs::One(7118),
        "handin" => MidEventNpcs::Many(Q227_NPCS),
        "challenge" => MidEventNpcs::Many(&[7668, 7669, 7670]),
        "recover" => MidEventNpcs::Many(&[7118, 7668, 7669, 7670]),
        "thanks" => MidEventNpcs::One(7732),
        _ => MidEventNpcs::None,
    }
}

fn q227_can_talk(ctx: &SecondProfContext) -> bool {
    if ctx.target_npc_id == 7732 {
        return ctx.is_started()
            && ctx.cond() == 7
            && ctx.count(2826) == 0
            && ctx.target_npc_owned;
    }
    ctx.is_started() || ctx.is_completed() || q227_eligible(ctx)
}

fn q227_on_talk(ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    if ctx.is_completed() {
        return SecondProfOutcome::html_only(h_page(
            Q227_NAME,
            "You have earned the Mark of Reformer.",
            "",
        ));
    }
    if !ctx.is_started() {
        return SecondProfOutcome::html_only(h_page(
            Q227_NAME,
            "Priestess Pupina in Giran sends you to hunt Nameless Revenants in the Execution Grounds, then meet Sla and her pupils.",
            &link(227, "start", "Accept the test"),
        ));
    }
    let cond = ctx.cond();
    let id = ctx.target_npc_id;
    let candidates: Vec<&Q227Step> = Q227_STEPS.iter().filter(|r| r.cond == cond).collect();
    let row = candidates
        .iter()
        .copied()
        .find(|r| r.npc == id && ctx.has_all(r.takes))
        .or_else(|| candidates.iter().copied().find(|r| ctx.has_all(r.takes)))
        .or_else(|| candidates.first().copied());

    let text = if cond == 7 && ctx.count(2826) == 0 {
        String::from(
            "Speak to the Ol Mahum Pilgrim you saved, then return to Katari with his gift.",
        )
    } else if let Some(r) = row {
        let items = r
            .takes
            .iter()
            .map(|&(item_id, need)| format!("{}: {}/{}", names.item_name(item_id), ctx.count(item_id), need))
            .collect::<Vec<_>>()
            .join("<br>");
        format!("Visit {}.<br>{}", names.npc_name(r.npc), items)
    } else if cond == 1 {
        format!(
            "Hunt Nameless Revenants for seven diary fragments ({}/7). Aruraune will appear when you have them all.",
            ctx.count(2831)
        )
    } else if cond == 17 {
        let bones = Q227_BONES
            .iter()
            .map(|&(mob, item)| {
                format!(
                    "{}: {} {}/1",
                    names.npc_name(mob),
                    names.item_name(item),
                    ctx.count(item)
                )
            })
            .collect::<Vec<_>>()
            .join("<br>");
        format!(
            "Ramus needs bones from Skeleton Archers, Skeleton Marksmen, Skeleton Lords, Skeleton Executioners and Misery Skeletons.<br>{bones}"
        )
    } else if cond == 19 {
        String::from("Return to Sla with the four pupils' letters.")
    } else if let Some((mob, _, _)) = q227_battle(cond) {
        format!(
            "Defeat {}, then speak to the pupil you helped. You can ask for the encounter again if it disappeared.",
            names.npc_name(mob)
        )
    } else {
        String::from("Help Katari, Kakan, Nyakuri and Ramus in that order.")
    };

    let mut actions = Vec::new();
    if let Some(r) = row {
        if id == r.npc && ctx.has_all(r.takes) {
            actions.push(link(227, "handin", "Speak and continue"));
        }
    }
    if let Some((ch_npc, _, ch_req)) = q227_challenge(cond) {
        if id == ch_npc && ctx.has_all(ch_req) {
            actions.push(link(227, "challenge", "Help this pupil"));
        }
    }
    if q227_summoner(cond) == Some(id) && (cond != 7 || ctx.count(2826) == 0) {
        actions.push(link(227, "recover", "Locate the quest encounter again"));
    }
    if id == 7732 && cond == 7 && ctx.count(2826) == 0 && ctx.target_npc_owned {
        actions.push(link(227, "thanks", "Receive the pilgrim's gift"));
    }
    if id == 7666 && cond == 19 && ctx.has_all(Q227_LETTERS_TAKES) {
        actions.push(link(227, "handin", "Receive the Mark of Reformer"));
    }
    SecondProfOutcome::html_only(h_page(Q227_NAME, &text, &actions.join("<br>")))
}

fn q227_on_event(ctx: &SecondProfContext, event: &str) -> SecondProfOutcome {
    let cond = ctx.cond();
    let id = ctx.active_npc_talk_id;
    let mut out = SecondProfOutcome::none();

    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || !q227_eligible(ctx) {
            return SecondProfOutcome::none();
        }
        out.h_step(HStepSpec::new(1).gives(vec![(2822, 1)]));
        return out.with_retalk(id);
    }

    if !ctx.is_started() {
        return SecondProfOutcome::none();
    }

    match event {
        "challenge" => {
            let Some((ch_npc, next_cond, ch_req)) = q227_challenge(cond) else {
                return SecondProfOutcome::none();
            };
            if id != ch_npc || !ctx.has_all(ch_req) {
                return SecondProfOutcome::none();
            }
            let takes = if cond == 5 {
                ch_req.to_vec()
            } else {
                Vec::new()
            };
            out.h_step(HStepSpec::new(next_cond).takes(takes));
            q227_emit_recover(&mut out, ctx, next_cond);
            out.with_retalk(id)
        }
        "recover"
            if q227_summoner(cond) == Some(id) && (cond != 7 || ctx.count(2826) == 0) =>
        {
            q227_emit_recover(&mut out, ctx, cond);
            out.with_retalk(id)
        }
        "thanks"
            if cond == 7 && id == 7732 && ctx.count(2826) == 0 && ctx.active_npc_talk_owned =>
        {
            out.h_step(HStepSpec::new(7).gives(vec![(2826, 1)]));
            out.clear_spawns(Some(7732));
            out.with_retalk(id)
        }
        "handin" if cond == 19 && id == 7666 && ctx.has_all(Q227_LETTERS_TAKES) => {
            out.h_step(
                HStepSpec::new(0)
                    .takes(held_quest_takes(ctx, Q227_QUEST_ITEMS))
                    .gives(vec![(2821, 1)])
                    .completed(164_032, 17_500),
            );
            out.clear_spawns(None);
            out.clear_radars();
            out.with_retalk(id)
        }
        "handin" => {
            let Some(r) = Q227_STEPS.iter().find(|r| r.cond == cond && r.npc == id) else {
                return SecondProfOutcome::none();
            };
            if !ctx.has_all(r.takes) {
                return SecondProfOutcome::none();
            }
            let takes = if cond == 7 {
                Vec::new()
            } else if cond == 9 && id == 7666 {
                vec![(2826, 1)]
            } else {
                r.takes.to_vec()
            };
            out.h_step(
                HStepSpec::new(r.next_cond)
                    .takes(takes)
                    .gives(r.gives.to_vec()),
            );
            if cond == 7 {
                q227_emit_recover(&mut out, ctx, r.next_cond);
            }
            out.with_retalk(id)
        }
        _ => SecondProfOutcome::none(),
    }
}

fn q227_on_kill(ctx: &SecondProfContext) -> SecondProfOutcome {
    let cond = ctx.cond();
    let id = ctx.target_npc_id;
    let mut out = SecondProfOutcome::none();

    if cond == 1 && id == 5099 && ctx.count(2822) > 0 && ctx.count(2831) < 7 {
        let current = ctx.count(2831);
        let done = current == 6;
        let point = ctx.npc_coords_or(ctx.actor_coords);
        if done {
            out.h_step(
                HStepSpec::new(2)
                    .takes(vec![(2831, current)])
                    .var("encounter", encode_coords(point)),
            );
            out.spawn(5128, point, 300_000);
        } else {
            out.h_step(HStepSpec::new(1).gives(vec![(2831, 1)]));
        }
        return out;
    }

    if let Some((mob, next_cond, give_item)) = q227_battle(cond) {
        if id == mob && ctx.target_npc_owned {
            let gives = give_item.map(|item| vec![(item, 1)]).unwrap_or_default();
            out.h_step(HStepSpec::new(next_cond).gives(gives));
            out.clear_spawns(Some(id));
            return out;
        }
    }

    if cond == 17 && ctx.count(2829) > 0 {
        let Some(&(mob, bone_item)) = Q227_BONES
            .iter()
            .find(|&&(mob, item)| id == mob && ctx.count(item) == 0)
        else {
            return SecondProfOutcome::none();
        };
        let done = Q227_BONES
            .iter()
            .all(|&(m, item)| (m == mob && item == bone_item) || ctx.count(item) > 0);
        out.h_step(HStepSpec::new(if done { 18 } else { 17 }).gives(vec![(bone_item, 1)]));
        return out;
    }

    SecondProfOutcome::none()
}

// =========================================================================
// Q230: Test of the Summoner
// =========================================================================

const Q230_NAME: &str = "Test of the Summoner";
const Q230_NPCS: &[i32] = &[7063, 7634, 7635, 7636, 7637, 7638, 7639, 7640];
const Q230_MASTER_NPCS: &[i32] = &[7635, 7636, 7637, 7638, 7639, 7640];
const Q230_SUMMON_MOBS: &[i32] = &[5102, 5103, 5104, 5105, 5106, 5107];
const Q230_POSITIONS: [[i32; 3]; 6] = [
    [-118719, 233139, -2912],
    [23354, 187991, -3592],
    [23031, 118953, -3704],
    [-24003, 207704, -3184],
    [17832, 86087, -3632],
    [106252, 135416, -3432],
];
const Q230_LISTS: [[i32; 3]; 5] = [
    [3347, 3338, 3337],
    [3348, 3339, 3340],
    [3349, 3342, 3341],
    [3350, 3345, 3343],
    [3351, 3344, 3346],
];

#[derive(Clone, Copy)]
struct Q230Drop {
    mob: i32,
    list: i32,
    item: i32,
    chance: i32,
}

const Q230_DROPS: &[Q230Drop] = &[
    Q230Drop { mob: 555, list: 1, item: 3338, chance: 80 },
    Q230Drop { mob: 577, list: 1, item: 3337, chance: 25 },
    Q230Drop { mob: 578, list: 1, item: 3337, chance: 25 },
    Q230Drop { mob: 579, list: 1, item: 3337, chance: 25 },
    Q230Drop { mob: 580, list: 1, item: 3337, chance: 50 },
    Q230Drop { mob: 581, list: 1, item: 3337, chance: 75 },
    Q230Drop { mob: 582, list: 1, item: 3337, chance: 75 },
    Q230Drop { mob: 600, list: 2, item: 3339, chance: 80 },
    Q230Drop { mob: 563, list: 2, item: 3340, chance: 80 },
    Q230Drop { mob: 552, list: 3, item: 3342, chance: 60 },
    Q230Drop { mob: 267, list: 3, item: 3341, chance: 25 },
    Q230Drop { mob: 268, list: 3, item: 3341, chance: 25 },
    Q230Drop { mob: 269, list: 3, item: 3341, chance: 50 },
    Q230Drop { mob: 270, list: 3, item: 3341, chance: 50 },
    Q230Drop { mob: 271, list: 3, item: 3341, chance: 25 },
    Q230Drop { mob: 553, list: 4, item: 3345, chance: 70 },
    Q230Drop { mob: 192, list: 4, item: 3343, chance: 50 },
    Q230Drop { mob: 193, list: 4, item: 3343, chance: 50 },
    Q230Drop { mob: 89, list: 5, item: 3344, chance: 30 },
    Q230Drop { mob: 90, list: 5, item: 3344, chance: 60 },
    Q230Drop { mob: 176, list: 5, item: 3346, chance: 50 },
];

const Q230_QUEST_ITEMS: &[i32] = &[
    3337, 3338, 3339, 3340, 3341, 3342, 3343, 3344, 3345, 3346, 3347, 3348, 3349, 3350, 3351, 3352,
    3353, 3354, 3355, 3356, 3357, 3358, 3359, 3360, 3361, 3362, 3363, 3364, 3365, 3366, 3367, 3368,
    3369, 3370, 3371, 3372, 3373, 3374, 3375, 3376, 3377, 3378, 3379, 3380, 3381, 3382, 3383, 3384,
    3385, 3386, 3387, 3388, 3389,
];

const Q230_META: SecondProfMeta = SecondProfMeta {
    id: 230,
    name: Q230_NAME,
    npcs: Q230_NPCS,
    start_npcs: &[7634],
    kill_npcs: &[
        555, 577, 578, 579, 580, 581, 582, 600, 563, 552, 267, 268, 269, 270, 271, 553, 192, 193,
        89, 90, 176, 5102, 5103, 5104, 5105, 5106, 5107, 12006, 12007, 12062, 12064, 12065,
        12067, 12068, 12070, 12071, 12073, 12074, 12344, 12345, 12348, 12349, 12353, 12354,
        12357, 12358, 12362, 12363, 12366, 12367,
    ],
    quest_items: Q230_QUEST_ITEMS,
    quest_spawns: Q230_SUMMON_MOBS,
    personal_npcs: &[],
    exclusive_spawns: Q230_SUMMON_MOBS,
    equipped_quest_items: &[],
    quest_recipes: &[],
    attack_npcs: Q230_SUMMON_MOBS,
    skill_npcs: &[],
    radar_points: &Q230_POSITIONS,
    extra_name_item_ids: &[],
    extra_name_npc_ids: &[],
    has_client_condition: false,
    has_on_kill: true,
    has_on_attack: true,
    has_on_summon_death: true,
    has_on_skill_see: false,
    is_pet_quest: false,
    needs_names: true,
    needs_adena_rate: false,
    needs_active_summon: true,
    needs_equipped_weapon: false,
    needs_hatchling: false,
    living_spawn_check_npc: 0,
};

fn q230_eligible(ctx: &SecondProfContext) -> bool {
    ctx.level >= 39 && matches!(ctx.class_id, 11 | 26 | 39)
}

fn q230_crystal_base(duel_idx: i32) -> i32 {
    3360_i32.saturating_add(duel_idx.saturating_mul(5))
}

fn q230_crystal_takes(ctx: &SecondProfContext, duel_idx: i32) -> Vec<(i32, i64)> {
    let base = q230_crystal_base(duel_idx);
    (0..5)
        .map(|n| {
            let item_id = base.saturating_add(n);
            (item_id, ctx.count(item_id))
        })
        .collect()
}

fn q230_emit_result(
    out: &mut SecondProfOutcome,
    ctx: &SecondProfContext,
    duel_idx: i32,
    outcome: i32,
) {
    let crystal_id = q230_crystal_base(duel_idx).saturating_add(outcome);
    out.h_step(
        HStepSpec::new(1)
            .takes(q230_crystal_takes(ctx, duel_idx))
            .gives(vec![(crystal_id, 1)])
            .var("duel", "0")
            .var("pet", "0"),
    );
    out.clear_spawns(None);
    out.clear_radars();
}

fn q230_active_list(ctx: &SecondProfContext) -> Option<[i32; 3]> {
    let list_num = ctx.get_int("list");
    if list_num >= 1 {
        Q230_LISTS.get((list_num - 1) as usize).copied()
    } else {
        None
    }
}

fn q230_event_npcs(event: &str) -> MidEventNpcs {
    match event {
        "start" => MidEventNpcs::One(7634),
        "list" => MidEventNpcs::One(7063),
        "handin" => MidEventNpcs::Many(Q230_NPCS),
        "duel" | "forfeit" => MidEventNpcs::Many(Q230_MASTER_NPCS),
        _ => MidEventNpcs::None,
    }
}

fn q230_can_talk(ctx: &SecondProfContext) -> bool {
    ctx.is_started() || ctx.is_completed() || (ctx.target_npc_id == 7634 && q230_eligible(ctx))
}

fn q230_on_talk(ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    if ctx.is_completed() {
        return SecondProfOutcome::html_only(h_page(
            Q230_NAME,
            "You have earned the Mark of Summoner.",
            "",
        ));
    }
    if !ctx.is_started() {
        return SecondProfOutcome::html_only(h_page(
            Q230_NAME,
            "Galatea in Gludin asks you to win six summoning duels. Lara in Dion supplies two Beginner's Arcanas for each completed materials list.",
            &link(230, "start", "Accept the test"),
        ));
    }
    let id = ctx.target_npc_id;
    let i = id.saturating_sub(7635);
    let list = q230_active_list(ctx);
    let mut actions = Vec::new();

    if id == 7063 {
        if let Some(l) = list {
            if ctx.has_all(&[(l[0], 1), (l[1], 30), (l[2], 30)]) {
                actions.push(link(230, "handin", "Exchange the materials for two arcanas"));
            }
        } else {
            actions.push(link(230, "list", "Request a materials list"));
        }
    } else if (0..6).contains(&i) && ctx.count(3354_i32.saturating_add(i)) == 0 {
        if ctx.count(q230_crystal_base(i).saturating_add(4)) > 0 {
            actions.push(link(230, "handin", "Receive the summoner's arcana"));
        } else if ctx.get_int("duel") == i.saturating_add(1) {
            actions.push(link(
                230,
                "forfeit",
                "Concede this duel and prepare another attempt",
            ));
        } else if ctx.get_int("duel") == 0 && ctx.count(3353) > 0 && ctx.has_active_summon {
            actions.push(link(
                230,
                "duel",
                "Spend one Beginner's Arcana and begin the duel",
            ));
        }
    } else if id == 7634 && (0..6).all(|idx| ctx.count(3354 + idx) >= 1) {
        actions.push(link(230, "handin", "Receive the Mark of Summoner"));
    }

    let list_num = ctx.get_int("list");
    let materials = if let Some(l) = list {
        let drops = Q230_DROPS
            .iter()
            .filter(|r| r.list == list_num)
            .map(|r| {
                format!(
                    "Hunt {} for {}.",
                    names.npc_name(r.mob),
                    names.item_name(r.item)
                )
            })
            .collect::<Vec<_>>()
            .join("<br>");
        format!(
            "<br>{}: {}/30<br>{}: {}/30<br>{}",
            names.item_name(l[1]),
            ctx.count(l[1]),
            names.item_name(l[2]),
            ctx.count(l[2]),
            drops
        )
    } else {
        String::new()
    };

    let progress = (0..6)
        .map(|idx| {
            let status = if ctx.count(3354 + idx) > 0 {
                "complete"
            } else {
                "pending"
            };
            format!("{}: {}", names.npc_name(7635 + idx), status)
        })
        .collect::<Vec<_>>()
        .join("<br>");

    let body = format!(
        "Let one and the same summoned creature fight alone. Your own attacks or switching creatures forfeits the duel. If a fight is lost after a restart, concede it at its master and start a new attempt.<br>{progress}{materials}"
    );
    SecondProfOutcome::html_only(h_page(Q230_NAME, &body, &actions.join("<br>")))
}

fn q230_on_event(
    ctx: &SecondProfContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> SecondProfOutcome {
    let id = ctx.active_npc_talk_id;
    let i = id.saturating_sub(7635);
    let list = q230_active_list(ctx);
    let mut out = SecondProfOutcome::none();

    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || !q230_eligible(ctx) {
            return SecondProfOutcome::none();
        }
        out.h_step(HStepSpec::new(1).gives(vec![(3352, 1)]));
        return out.with_retalk(id);
    }

    if !ctx.is_started() {
        return SecondProfOutcome::none();
    }

    if event == "list" && list.is_none() {
        let n = rng_int(5, rng()) as usize;
        let Some(r) = Q230_LISTS.get(n) else {
            return SecondProfOutcome::none();
        };
        out.h_step(
            HStepSpec::new(1)
                .takes(vec![(3352, ctx.count(3352))])
                .gives(vec![(r[0], 1)])
                .var("list", (n + 1).to_string()),
        );
        return out.with_retalk(id);
    }

    if event == "duel"
        && (0..6).contains(&i)
        && ctx.get_int("duel") == 0
        && ctx.count(3354_i32.saturating_add(i)) == 0
        && ctx.count(q230_crystal_base(i).saturating_add(4)) == 0
        && ctx.count(3353) > 0
        && ctx.has_active_summon
    {
        let Some(pos) = Q230_POSITIONS.get(i as usize).copied() else {
            return SecondProfOutcome::none();
        };
        let mut takes = vec![(3353, 1)];
        takes.extend(q230_crystal_takes(ctx, i));
        out.h_step(
            HStepSpec::new(1)
                .takes(takes)
                .gives(vec![(q230_crystal_base(i), 1)])
                .var("duel", i.saturating_add(1).to_string())
                .var("pet", "0")
                .var("encounter", encode_coords(pos)),
        );
        out.spawn(5102_i32.saturating_add(i), pos, 0);
        return out.with_retalk(id);
    }

    if event == "forfeit" && (0..6).contains(&i) && ctx.get_int("duel") == i.saturating_add(1) {
        q230_emit_result(&mut out, ctx, i, 3);
        return out.with_retalk(id);
    }

    if event == "handin" {
        if id == 7063 {
            let Some(l) = list else {
                return SecondProfOutcome::none();
            };
            let req = [(l[0], 1), (l[1], 30), (l[2], 30)];
            if !ctx.has_all(&req) {
                return SecondProfOutcome::none();
            }
            out.h_step(
                HStepSpec::new(1)
                    .takes(req.to_vec())
                    .gives(vec![(3353, 2)])
                    .var("list", "0"),
            );
            return out.with_retalk(id);
        }
        if (0..6).contains(&i)
            && ctx.count(q230_crystal_base(i).saturating_add(4)) > 0
            && ctx.count(3354_i32.saturating_add(i)) == 0
        {
            out.h_step(
                HStepSpec::new(1)
                    .takes(vec![(q230_crystal_base(i).saturating_add(4), 1)])
                    .gives(vec![(3354_i32.saturating_add(i), 1)]),
            );
            return out.with_retalk(id);
        }
        if id == 7634 && (0..6).all(|idx| ctx.count(3354 + idx) >= 1) {
            out.h_step(
                HStepSpec::new(0)
                    .takes(held_quest_takes(ctx, Q230_QUEST_ITEMS))
                    .gives(vec![(3336, 1)])
                    .completed(148_409, 30_000),
            );
            out.clear_spawns(None);
            out.clear_radars();
            return out.with_retalk(id);
        }
    }

    SecondProfOutcome::none()
}

fn q230_on_attack(ctx: &SecondProfContext) -> SecondProfOutcome {
    let i = ctx.target_npc_id.saturating_sub(5102);
    if !(0..6).contains(&i)
        || ctx.get_int("duel") != i.saturating_add(1)
        || !ctx.target_npc_owned
        || ctx.damage <= 0
    {
        return SecondProfOutcome::none();
    }
    let recorded_pet = ctx.get_i64("pet");
    let mut out = SecondProfOutcome::none();
    if !ctx.source_is_valid_pet || (recorded_pet != 0 && recorded_pet != ctx.source_id) {
        q230_emit_result(&mut out, ctx, i, 2);
        return out;
    }
    if recorded_pet == 0 {
        let base = q230_crystal_base(i);
        out.h_step(
            HStepSpec::new(1)
                .takes(vec![(base, 1)])
                .gives(vec![(base.saturating_add(1), 1)])
                .var("pet", ctx.source_id.to_string()),
        );
    }
    out
}

fn q230_on_kill(ctx: &SecondProfContext, rng: &mut impl FnMut() -> f64) -> SecondProfOutcome {
    let id = ctx.target_npc_id;
    let i = id.saturating_sub(5102);
    if (0..6).contains(&i) {
        if ctx.get_int("duel") != i.saturating_add(1) || !ctx.target_npc_owned {
            return SecondProfOutcome::none();
        }
        let recorded_pet = ctx.get_i64("pet");
        let won =
            ctx.source_is_valid_pet && (recorded_pet == 0 || recorded_pet == ctx.source_id);
        let mut out = SecondProfOutcome::none();
        q230_emit_result(&mut out, ctx, i, if won { 4 } else { 2 });
        return out;
    }

    let list_num = ctx.get_int("list");
    let Some(r) = Q230_DROPS
        .iter()
        .find(|r| r.mob == id && r.list == list_num && ctx.count(r.item) < 30)
    else {
        return SecondProfOutcome::none();
    };
    if rng_int(100, rng()) < r.chance {
        let mut out = SecondProfOutcome::none();
        out.h_step(HStepSpec::new(1).gives(vec![(r.item, 1)]));
        return out;
    }
    SecondProfOutcome::none()
}

fn q230_on_summon_death(ctx: &SecondProfContext) -> SecondProfOutcome {
    let i = ctx.get_int("duel").saturating_sub(1);
    if (0..6).contains(&i) && ctx.get_i64("pet") == ctx.source_id {
        let mut out = SecondProfOutcome::none();
        q230_emit_result(&mut out, ctx, i, 3);
        return out;
    }
    SecondProfOutcome::none()
}

// =========================================================================
// Q233: Test of the War Spirit
// =========================================================================

const Q233_NAME: &str = "Test of the War Spirit";
const Q233_TONAR: &[i32] = &[2889, 2890, 2891, 2892, 2893];
const Q233_HERMODT: &[i32] = &[2897, 2898, 2899, 2900];
const Q233_REMAINS: &[i32] = &[2887, 2894, 2901, 2910];
const Q233_FINAL: &[i32] = &[2882, 2911, 2912, 2913, 2914];
const Q233_NPCS: &[i32] = &[7030, 7436, 7507, 7510, 7515, 7630, 7649, 7682];
const Q233_QUEST_ITEMS: &[i32] = &[
    2880, 2881, 2882, 2883, 2884, 2885, 2886, 2887, 2888, 2889, 2890, 2891, 2892, 2893, 2894, 2895,
    2896, 2897, 2898, 2899, 2900, 2901, 2902, 2903, 2904, 2905, 2906, 2907, 2908, 2909, 2910, 2911,
    2912, 2913, 2914,
];

const Q233_META: SecondProfMeta = SecondProfMeta {
    id: 233,
    name: Q233_NAME,
    npcs: Q233_NPCS,
    start_npcs: &[7510],
    kill_npcs: &[213, 214, 215, 601, 602, 5108, 581, 582, 158, 89, 90],
    quest_items: Q233_QUEST_ITEMS,
    quest_spawns: &[158],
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
    has_on_kill: true,
    has_on_attack: false,
    has_on_summon_death: false,
    has_on_skill_see: false,
    is_pet_quest: false,
    needs_names: true,
    needs_adena_rate: false,
    needs_active_summon: false,
    needs_equipped_weapon: false,
    needs_hatchling: false,
    living_spawn_check_npc: 0,
};

#[derive(Clone, Copy)]
struct Q233Step {
    var_name: &'static str,
    var_val: i32,
    npc: i32,
    next_val: i32,
    takes: &'static [(i32, i64)],
    gives: &'static [(i32, i64)],
}

const Q233_ORIM_TAKES: &[(i32, i64)] = &[(2883, 1), (2884, 10), (2885, 10), (2886, 10)];
const Q233_PERKIRON_TAKES: &[(i32, i64)] =
    &[(2888, 1), (2889, 1), (2890, 1), (2891, 1), (2892, 1), (2893, 1)];
const Q233_MANAKIA_TAKES: &[(i32, i64)] =
    &[(2895, 1), (2896, 1), (2897, 1), (2898, 1), (2899, 1), (2900, 1)];
const Q233_RACOY_TAKES: &[(i32, i64)] = &[
    (2902, 1),
    (2904, 1),
    (2905, 1),
    (2906, 1),
    (2907, 1),
    (2908, 1),
    (2909, 1),
];

const Q233_STEPS: &[Q233Step] = &[
    Q233Step {
        var_name: "Orim",
        var_val: 1,
        npc: 7630,
        next_val: 2,
        takes: &[],
        gives: &[(2883, 1)],
    },
    Q233Step {
        var_name: "Orim",
        var_val: 5,
        npc: 7630,
        next_val: 6,
        takes: Q233_ORIM_TAKES,
        gives: &[(2887, 1)],
    },
    Q233Step {
        var_name: "Perkiron",
        var_val: 1,
        npc: 7682,
        next_val: 2,
        takes: &[],
        gives: &[(2888, 1)],
    },
    Q233Step {
        var_name: "Perkiron",
        var_val: 7,
        npc: 7682,
        next_val: 8,
        takes: Q233_PERKIRON_TAKES,
        gives: &[(2894, 1)],
    },
    Q233Step {
        var_name: "Manakia",
        var_val: 1,
        npc: 7515,
        next_val: 2,
        takes: &[],
        gives: &[(2895, 1)],
    },
    Q233Step {
        var_name: "Manakia",
        var_val: 6,
        npc: 7515,
        next_val: 7,
        takes: Q233_MANAKIA_TAKES,
        gives: &[(2901, 1)],
    },
    Q233Step {
        var_name: "Racoy",
        var_val: 1,
        npc: 7507,
        next_val: 2,
        takes: &[],
        gives: &[(2902, 1)],
    },
    Q233Step {
        var_name: "Racoy",
        var_val: 2,
        npc: 7030,
        next_val: 3,
        takes: &[],
        gives: &[(2903, 1)],
    },
    Q233Step {
        var_name: "Racoy",
        var_val: 3,
        npc: 7436,
        next_val: 4,
        takes: &[(2903, 1)],
        gives: &[(2904, 1)],
    },
    Q233Step {
        var_name: "Racoy",
        var_val: 10,
        npc: 7507,
        next_val: 11,
        takes: Q233_RACOY_TAKES,
        gives: &[(2910, 1)],
    },
];

fn q233_hunts(npc_id: i32) -> Option<&'static [(i32, i64)]> {
    match npc_id {
        7630 => Some(&[(2884, 10), (2885, 10), (2886, 10)]),
        7682 => Some(&[(2889, 1), (2890, 1), (2891, 1), (2892, 1), (2893, 1)]),
        7515 => Some(&[(2896, 1), (2897, 1), (2898, 1), (2899, 1), (2900, 1)]),
        7507 => Some(&[(2905, 1), (2906, 1), (2907, 1), (2908, 1), (2909, 1)]),
        _ => None,
    }
}

fn q233_eligible(ctx: &SecondProfContext) -> bool {
    ctx.class_id == 50 && ctx.race == 3 && ctx.level >= 39
}

fn q233_positions(center: [i32; 3]) -> Vec<[i32; 3]> {
    offset_points(center, &[(0, 0), (-40, -40), (40, -40), (-40, 40), (40, 40)])
}

fn q233_can_recover(ctx: &SecondProfContext) -> Option<[i32; 3]> {
    let center = ctx.get_non_empty("encounter").and_then(parse_coords)?;
    let has_all_hermodt = Q233_HERMODT.iter().all(|&i| ctx.count(i) > 0);
    if ctx.count(2895) > 0 && ctx.count(2896) > 0 && !has_all_hermodt {
        Some(center)
    } else {
        None
    }
}

fn q233_clear_encounter(out: &mut SecondProfOutcome, saved: Option<&str>) {
    out.clear_spawns(Some(158));
    if let Some(center) = saved.filter(|s| !s.is_empty()).and_then(parse_coords) {
        for point in q233_positions(center) {
            out.remove_radar(point);
        }
    }
}

fn q233_event_npcs(event: &str) -> MidEventNpcs {
    match event {
        "start" => MidEventNpcs::One(7510),
        "handin" => MidEventNpcs::Many(Q233_NPCS),
        "recover" => MidEventNpcs::One(7515),
        _ => MidEventNpcs::None,
    }
}

fn q233_can_talk(ctx: &SecondProfContext) -> bool {
    ctx.is_started() || ctx.is_completed() || q233_eligible(ctx)
}

fn q233_on_talk(ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    if ctx.is_completed() {
        return SecondProfOutcome::html_only(h_page(
            Q233_NAME,
            "You have earned the Mark of Warspirit.",
            "",
        ));
    }
    if !ctx.is_started() {
        return SecondProfOutcome::html_only(h_page(
            Q233_NAME,
            "Seer Somak in Dion sends you to Orim, Pekiron, Manakia and Racoy to recover four heroes' remains.",
            &link(233, "start", "Accept the test"),
        ));
    }
    let cond = ctx.cond();
    let id = ctx.target_npc_id;
    let mut actions = Vec::new();
    let mut text;

    if cond <= 2 {
        let remains = Q233_REMAINS
            .iter()
            .map(|&i| format!("{}: {}/1", names.item_name(i), ctx.count(i)))
            .collect::<Vec<_>>()
            .join("<br>");
        text = format!(
            "Orim: Porta, Excuro and Mordeo in Cruma Tower.<br>Pekiron: Leto Lizardman Shamans and Overlords near Oren.<br>Manakia: Medusas and Stenoa Gorgon Queen near Giran.<br>Racoy: speak to Vivyan and Sarien, then hunt Noble Ants in the Wasteland.<br>{remains}"
        );
        if let Some(r) = Q233_STEPS
            .iter()
            .find(|r| r.npc == id && ctx.get_int(r.var_name) == r.var_val)
        {
            let bring = if r.takes.is_empty() {
                String::from("Speak to receive your instructions.")
            } else {
                r.takes
                    .iter()
                    .map(|&(item_id, need)| {
                        format!("{}: {}/{}", names.item_name(item_id), ctx.count(item_id), need)
                    })
                    .collect::<Vec<_>>()
                    .join("<br>")
            };
            text.push_str("<br>Bring:<br>");
            text.push_str(&bring);
            if ctx.has_all(r.takes) {
                actions.push(link(233, "handin", "Speak and continue this hero's trial"));
            }
        }
        if let Some(hunts) = q233_hunts(id) {
            let hunt_lines = hunts
                .iter()
                .map(|&(item_id, need)| {
                    format!("{}: {}/{}", names.item_name(item_id), ctx.count(item_id), need)
                })
                .collect::<Vec<_>>()
                .join("<br>");
            text.push_str("<br>");
            text.push_str(&hunt_lines);
        }
        if id == 7510 && cond == 2 {
            actions.push(link(233, "handin", "Bring all four heroes' remains to Somak"));
        }
        if id == 7515 && q233_can_recover(ctx).is_some() {
            actions.push(link(233, "recover", "Locate the queen's Medusas again"));
        }
    } else if cond <= 4 {
        text = format!(
            "Hunt Tamlin Orcs near Hunters Village. Bring thirteen heads to Somak ({}/13).",
            ctx.count(2881)
        );
        if id == 7510 && cond == 4 {
            actions.push(link(233, "handin", "Prepare the Warspirit Totem"));
        }
    } else {
        text = String::from(
            "Bring the Warspirit Totem and the four purified remains to Martankus in the Cave of Trials.",
        );
        if id == 7649 && Q233_FINAL.iter().all(|&i| ctx.count(i) > 0) {
            actions.push(link(233, "handin", "Receive the Mark of Warspirit"));
        }
    }

    SecondProfOutcome::html_only(h_page(Q233_NAME, &text, &actions.join("<br>")))
}

fn q233_on_event(ctx: &SecondProfContext, event: &str) -> SecondProfOutcome {
    let cond = ctx.cond();
    let id = ctx.active_npc_talk_id;
    let mut out = SecondProfOutcome::none();

    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || !q233_eligible(ctx) {
            return SecondProfOutcome::none();
        }
        out.h_step(
            HStepSpec::new(1)
                .var("progress", "PART1")
                .var("step", "1")
                .var("Orim", "1")
                .var("Perkiron", "1")
                .var("Manakia", "1")
                .var("Manakia_Queen", "1")
                .var("Racoy", "1"),
        );
        return out.with_retalk(id);
    }

    if !ctx.is_started() {
        return SecondProfOutcome::none();
    }

    if event == "recover" && cond <= 2 {
        if let Some(center) = q233_can_recover(ctx) {
            out.spawn_group(158, q233_positions(center), 5);
            return out.with_retalk(id);
        }
        return SecondProfOutcome::none();
    }

    if event == "handin" && cond <= 2 {
        if id == 7510 && cond == 2 && Q233_REMAINS.iter().all(|&i| ctx.count(i) > 0) {
            let takes = Q233_REMAINS.iter().map(|&i| (i, 1)).collect();
            out.h_step(
                HStepSpec::new(3)
                    .takes(takes)
                    .gives(vec![(2880, 1)])
                    .var("progress", "PART2"),
            );
            q233_clear_encounter(&mut out, ctx.get("encounter"));
            return out.with_retalk(id);
        }
        let Some(r) = Q233_STEPS
            .iter()
            .find(|r| r.npc == id && r.var_val == ctx.get_int(r.var_name))
        else {
            return SecondProfOutcome::none();
        };
        if !ctx.has_all(r.takes) {
            return SecondProfOutcome::none();
        }
        let done = r.gives.iter().any(|&(i, _)| Q233_REMAINS.contains(&i))
            && Q233_REMAINS
                .iter()
                .all(|&i| r.gives.iter().any(|&(given, _)| given == i) || ctx.count(i) > 0);
        let mut spec = HStepSpec::new(if done { 2 } else { 1 })
            .takes(r.takes.to_vec())
            .gives(r.gives.to_vec())
            .var(r.var_name, r.next_val.to_string());
        if r.var_name == "Manakia" && r.var_val == 1 {
            spec = spec.var("Manakia_Queen", "2");
        }
        out.h_step(spec);
        if r.var_name == "Manakia" && r.next_val == 7 {
            q233_clear_encounter(&mut out, ctx.get("encounter"));
        }
        return out.with_retalk(id);
    }

    if event == "handin" && cond == 4 && id == 7510 && ctx.has_all(&[(2880, 1), (2881, 13)]) {
        let gives = Q233_FINAL.iter().map(|&i| (i, 1)).collect();
        out.h_step(
            HStepSpec::new(5)
                .takes(vec![(2880, 1), (2881, 13)])
                .gives(gives)
                .var("step", "3"),
        );
        return out.with_retalk(id);
    }

    if event == "handin"
        && cond == 5
        && id == 7649
        && Q233_FINAL.iter().all(|&i| ctx.count(i) > 0)
    {
        out.h_step(
            HStepSpec::new(0)
                .takes(held_quest_takes(ctx, Q233_QUEST_ITEMS))
                .gives(vec![(2879, 1)])
                .completed(63_483, 17_500),
        );
        q233_clear_encounter(&mut out, ctx.get("encounter"));
        out.clear_radars();
        return out.with_retalk(id);
    }

    SecondProfOutcome::none()
}

fn q233_on_kill(ctx: &SecondProfContext, rng: &mut impl FnMut() -> f64) -> SecondProfOutcome {
    let id = ctx.target_npc_id;
    let cond = ctx.cond();
    let mut out = SecondProfOutcome::none();

    if matches!(cond, 3 | 4)
        && matches!(id, 601 | 602)
        && ctx.count(2880) > 0
        && ctx.count(2881) < 13
        && rng_int(100, rng()) < 50
    {
        let done = ctx.count(2881) == 12;
        let mut spec = HStepSpec::new(if done { 4 } else { 3 }).gives(vec![(2881, 1)]);
        if done {
            spec = spec.var("step", "2");
        }
        out.h_step(spec);
        return out;
    }

    if cond > 2 {
        return SecondProfOutcome::none();
    }

    if matches!(id, 213..=215)
        && matches!(ctx.get_int("Orim"), 2..=4)
        && ctx.count(2883) > 0
    {
        let item = match id {
            213 => 2884,
            214 => 2885,
            _ => 2886,
        };
        let current = ctx.count(item);
        let per_kill = if id == 213 { 1 } else { 5 };
        let amount = per_kill.min(10_i64.saturating_sub(current));
        if amount > 0 {
            let mut spec = HStepSpec::new(1).gives(vec![(item, amount)]);
            if current.saturating_add(amount) == 10 {
                let next_orim = ctx.get_int("Orim").saturating_add(1);
                spec = spec.var("Orim", next_orim.to_string());
            }
            out.h_step(spec);
            return out;
        }
    } else if matches!(id, 581 | 582)
        && (2..=6).contains(&ctx.get_int("Perkiron"))
        && ctx.count(2888) > 0
        && rng_int(100, rng()) < 50
    {
        let missing: Vec<(i32, i64)> = Q233_TONAR
            .iter()
            .copied()
            .filter(|&i| ctx.count(i) == 0)
            .map(|i| (i, 1))
            .collect();
        if !missing.is_empty() {
            out.h_step(HStepSpec::new(1).gives(missing).var("Perkiron", "7"));
            return out;
        }
    } else if id == 158
        && (2..=5).contains(&ctx.get_int("Manakia"))
        && ctx.count(2895) > 0
        && rng_int(100, rng()) < 50
    {
        let missing: Vec<(i32, i64)> = Q233_HERMODT
            .iter()
            .copied()
            .filter(|&i| ctx.count(i) == 0)
            .map(|i| (i, 1))
            .collect();
        if !missing.is_empty() {
            out.h_step(HStepSpec::new(1).gives(missing).var("Manakia", "6"));
            q233_clear_encounter(&mut out, ctx.get("encounter"));
            return out;
        }
    } else if id == 5108
        && ctx.get_int("Manakia_Queen") == 2
        && ctx.count(2895) > 0
        && ctx.count(2896) == 0
    {
        let center = ctx.npc_coords_or(ctx.actor_coords);
        out.h_step(
            HStepSpec::new(1)
                .gives(vec![(2896, 1)])
                .var("Manakia_Queen", "3")
                .var("encounter", encode_coords(center)),
        );
        out.spawn_group(158, q233_positions(center), 5);
        return out;
    } else if matches!(id, 89 | 90)
        && (4..=9).contains(&ctx.get_int("Racoy"))
        && ctx.has_all(&[(2902, 1), (2904, 1)])
    {
        let groups: &[(&[i32], i32, &str)] = &[
            (&[2909, 2908], 70, "6"),
            (&[2907, 2906], 40, "8"),
            (&[2905], 10, "10"),
        ];
        if let Some(&(items, chance, next_racoy)) = groups
            .iter()
            .find(|(items, _, _)| items.iter().any(|&i| ctx.count(i) == 0))
        {
            if rng_int(100, rng()) <= chance {
                let gives: Vec<(i32, i64)> = items
                    .iter()
                    .copied()
                    .filter(|&i| ctx.count(i) == 0)
                    .map(|i| (i, 1))
                    .collect();
                out.h_step(HStepSpec::new(1).gives(gives).var("Racoy", next_racoy));
                return out;
            }
        }
    }

    SecondProfOutcome::none()
}

fn q233_on_abort(ctx: &SecondProfContext) -> SecondProfOutcome {
    let mut out = SecondProfOutcome::none();
    out.abort();
    q233_clear_encounter(&mut out, ctx.get("encounter"));
    out
}

// =========================================================================
// Q420: Little Wing
// =========================================================================

const Q420_NAME: &str = "Little Wing";

#[derive(Clone, Copy)]
struct Q420Dragon {
    npc: i32,
    name: &'static str,
    mob: i32,
    prey: &'static str,
    scale: i32,
    egg: i32,
}

const Q420_DRAGONS: &[Q420Dragon] = &[
    Q420Dragon {
        npc: 7748,
        name: "Exarion",
        mob: 580,
        prey: "Leto Lizardman Warriors",
        scale: 3822,
        egg: 3823,
    },
    Q420Dragon {
        npc: 7749,
        name: "Zwov",
        mob: 233,
        prey: "Marsh Spiders",
        scale: 3824,
        egg: 3825,
    },
    Q420Dragon {
        npc: 7750,
        name: "Kalibran",
        mob: 551,
        prey: "Road Scavengers",
        scale: 3826,
        egg: 3827,
    },
    Q420Dragon {
        npc: 7751,
        name: "Suzet",
        mob: 270,
        prey: "Breka Orc Overlords",
        scale: 3828,
        egg: 3829,
    },
    Q420Dragon {
        npc: 7752,
        name: "Shamhai",
        mob: 202,
        prey: "Dead Seekers",
        scale: 3830,
        egg: 3831,
    },
];

const Q420_MATERIALS_NORMAL: &[(i32, i64)] = &[
    (1870, 10),
    (1871, 10),
    (2130, 1),
    (1873, 3),
    (3820, 10),
    (3818, 1),
];

const Q420_MATERIALS_DELUXE: &[(i32, i64)] = &[
    (1870, 10),
    (1871, 10),
    (2131, 1),
    (1873, 5),
    (1875, 1),
    (3820, 20),
    (3819, 1),
];

const Q420_NPCS: &[i32] = &[7829, 7610, 7608, 7711, 7747, 7748, 7749, 7750, 7751, 7752];
const Q420_KILL_NPCS: &[i32] = &[
    231, 580, 233, 551, 270, 202, 589, 590, 591, 592, 593, 594, 595, 596, 597, 598, 599,
];
const Q420_QUEST_ITEMS: &[i32] = &[
    3499, 3816, 3817, 3818, 3819, 3820, 3821, 3822, 3823, 3824, 3825, 3826, 3827, 3828, 3829, 3830,
    3831,
];

const Q420_META: SecondProfMeta = SecondProfMeta {
    id: 420,
    name: Q420_NAME,
    npcs: Q420_NPCS,
    start_npcs: &[7829],
    kill_npcs: Q420_KILL_NPCS,
    quest_items: Q420_QUEST_ITEMS,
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
    has_client_condition: true,
    has_on_kill: true,
    has_on_attack: false,
    has_on_summon_death: false,
    has_on_skill_see: false,
    is_pet_quest: true,
    needs_names: false,
    needs_adena_rate: false,
    needs_active_summon: false,
    needs_equipped_weapon: false,
    needs_hatchling: false,
    living_spawn_check_npc: 0,
};

fn q420_dragon_by_npc(npc_id: i32) -> Option<Q420Dragon> {
    Q420_DRAGONS.iter().copied().find(|d| d.npc == npc_id)
}

fn q420_event_npc_id(event: &str) -> Option<i32> {
    match event {
        "start" => Some(7829),
        "normal" | "deluxe" | "cronos" => Some(7610),
        "craft" => Some(7608),
        "byron" => Some(7711),
        "fairy" | "hatch" | "dust" => Some(7747),
        _ if event.starts_with("dragon_") || event.starts_with("eggs_") => {
            event.split('_').nth(1).and_then(|s| s.parse::<i32>().ok())
        }
        _ => None,
    }
}

fn q420_event_npcs(event: &str) -> MidEventNpcs {
    match q420_event_npc_id(event) {
        Some(npc_id) => MidEventNpcs::One(npc_id),
        None => MidEventNpcs::None,
    }
}

fn q420_can_talk(ctx: &SecondProfContext) -> bool {
    ctx.is_started() || ctx.level >= 35
}

fn q420_on_talk(ctx: &SecondProfContext) -> SecondProfOutcome {
    let id = ctx.target_npc_id;
    let c = ctx.cond();
    let deluxe = ctx.get_int("deluxe") != 0;

    if !ctx.is_started() {
        let body = if id == 7829 && ctx.level >= 35 {
            pet_link(420, "start", "Ask Cooper about raising a hatchling.")
        } else {
            String::from("Speak to Cooper in Giran at level 35 or higher.")
        };
        return SecondProfOutcome::html_only(pet_page(Q420_NAME, &body));
    }

    if id == 7610 && c == 1 {
        let body = format!(
            "Choose a Fairy Stone recipe. Deluxe requires more materials, but can earn an extra reward.<br>{}{}",
            pet_link(420, "normal", "Fairy Stone"),
            pet_link(420, "deluxe", "Deluxe Fairy Stone")
        );
        return SecondProfOutcome::html_only(pet_page(Q420_NAME, &body));
    }

    if id == 7608 && c == 2 {
        let req = if deluxe {
            "1 Gemstone C, 5 Silver Nuggets, 1 Stone of Purity and 20"
        } else {
            "1 Gemstone D, 3 Silver Nuggets and 10"
        };
        let max_skins = if deluxe { 20 } else { 10 };
        let body = format!(
            "Bring 10 Coal, 10 Charcoal, {req} Toad Lord Back Skins. Hunt Toad Lords near Cruma Marshlands.<br>Skins: {}/{max_skins}<br>{}",
            ctx.count(3820),
            pet_link(420, "craft", "Craft the stone.")
        );
        return SecondProfOutcome::html_only(pet_page(Q420_NAME, &body));
    }

    if id == 7610 && c == 3 {
        return SecondProfOutcome::html_only(pet_page(
            Q420_NAME,
            &pet_link(420, "cronos", "Show Cronos the Fairy Stone."),
        ));
    }

    if id == 7711 && c == 4 {
        let body = format!(
            "Seek Fairy Mymyu in the Enchanted Valley. Avoid killing fairies while carrying the Deluxe Fairy Stone.<br>{}",
            pet_link(420, "byron", "Listen to Byron's advice.")
        );
        return SecondProfOutcome::html_only(pet_page(Q420_NAME, &body));
    }

    if id == 7747 && c == 5 {
        return SecondProfOutcome::html_only(pet_page(
            Q420_NAME,
            &pet_link(420, "fairy", "Give Mymyu the Fairy Stone."),
        ));
    }

    if let Some(dragon) = q420_dragon_by_npc(id) {
        if c == 6 {
            let body = format!(
                "Help {} recover stolen eggs from {}.<br>{}",
                dragon.name,
                dragon.prey,
                pet_link(420, &format!("dragon_{id}"), "Offer the Fairy Juice and help.")
            );
            return SecondProfOutcome::html_only(pet_page(Q420_NAME, &body));
        }
        if c == 7 && ctx.get_int("dragon") == id {
            let body = format!(
                "Recover 20 eggs from {}: {}/20.<br>{}",
                dragon.prey,
                ctx.count(dragon.egg),
                pet_link(420, &format!("eggs_{id}"), "Return the eggs.")
            );
            return SecondProfOutcome::html_only(pet_page(Q420_NAME, &body));
        }
    }

    if id == 7747 && c == 8 {
        let dust_link = if ctx.count(3499) > 0 {
            pet_link(420, "dust", "Use Fairy Dust as well.")
        } else {
            String::new()
        };
        let body = format!(
            "Mymyu can hatch the egg into a Wind, Star or Twilight hatchling. The type is random.<br>{}{}",
            pet_link(420, "hatch", "Hatch the egg."),
            dust_link
        );
        return SecondProfOutcome::html_only(pet_page(Q420_NAME, &body));
    }

    let fallback = match c {
        1 => "Visit Sage Cronos in Hunters Village.",
        2 => "Collect the materials and visit Maria in Dion.",
        3 => "Show the stone to Cronos.",
        4 => "Speak to Guard Byron in Hunters Village.",
        5 => "Visit Fairy Mymyu in the Enchanted Valley.",
        6 => "Choose one dragon: Exarion, Zwov, Kalibran, Suzet or Shamhai.",
        7 => "Recover the eggs and return them to your chosen dragon.",
        8 => "Bring your gifted egg to Mymyu.",
        _ => "Speak to Cooper.",
    };
    SecondProfOutcome::html_only(pet_page(Q420_NAME, fallback))
}

fn q420_on_event(
    ctx: &SecondProfContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> SecondProfOutcome {
    let c = ctx.cond();
    let deluxe = ctx.get_int("deluxe") != 0;
    let mut out = SecondProfOutcome::none();

    if event == "start" && !ctx.is_started() && ctx.level >= 35 {
        out.pet_step(PetStepSpec {
            variables: BTreeMap::from([(String::from("cond"), String::from("1"))]),
            takes: Vec::new(),
            gives: Vec::new(),
            status: QuestStatus::Started,
        });
        return out.with_retalk(7829);
    }

    if !ctx.is_started() {
        return SecondProfOutcome::none();
    }

    if c == 1 && (event == "normal" || event == "deluxe") {
        let is_deluxe = event == "deluxe";
        out.pet_step(PetStepSpec {
            variables: BTreeMap::from([
                (String::from("cond"), String::from("2")),
                (
                    String::from("deluxe"),
                    String::from(if is_deluxe { "1" } else { "0" }),
                ),
            ]),
            takes: Vec::new(),
            gives: vec![(if is_deluxe { 3819 } else { 3818 }, 1)],
            status: QuestStatus::Started,
        });
        return out.with_retalk(7610);
    }

    if c == 2 && event == "craft" {
        let take = if deluxe {
            Q420_MATERIALS_DELUXE
        } else {
            Q420_MATERIALS_NORMAL
        };
        if !ctx.has_all(take) {
            return SecondProfOutcome::html_only(pet_page(
                Q420_NAME,
                "You still need the listed materials.",
            ));
        }
        let mut vars = ctx.variables.clone();
        vars.insert(String::from("cond"), String::from("3"));
        out.pet_step(PetStepSpec {
            variables: vars,
            takes: take.to_vec(),
            gives: vec![(if deluxe { 3817 } else { 3816 }, 1)],
            status: QuestStatus::Started,
        });
        return out.with_retalk(7608);
    }

    if c == 3 && event == "cronos" {
        let mut vars = ctx.variables.clone();
        vars.insert(String::from("cond"), String::from("4"));
        out.pet_step(PetStepSpec {
            variables: vars,
            takes: Vec::new(),
            gives: Vec::new(),
            status: QuestStatus::Started,
        });
        return out.with_retalk(7610);
    }

    if c == 4 && event == "byron" {
        let mut vars = ctx.variables.clone();
        vars.insert(String::from("cond"), String::from("5"));
        out.pet_step(PetStepSpec {
            variables: vars,
            takes: Vec::new(),
            gives: Vec::new(),
            status: QuestStatus::Started,
        });
        return out.with_retalk(7711);
    }

    if c == 5 && event == "fairy" {
        let mut vars = ctx.variables.clone();
        vars.insert(String::from("cond"), String::from("6"));
        let mut gives = vec![(3821, 1)];
        if deluxe {
            gives.push((3499, 1));
        }
        out.pet_step(PetStepSpec {
            variables: vars,
            takes: vec![(if deluxe { 3817 } else { 3816 }, 1)],
            gives,
            status: QuestStatus::Started,
        });
        return out.with_retalk(7747);
    }

    if c == 6 && event.starts_with("dragon_") {
        let Some(npc_id) = event.split('_').nth(1).and_then(|s| s.parse::<i32>().ok()) else {
            return SecondProfOutcome::none();
        };
        let Some(dragon) = q420_dragon_by_npc(npc_id) else {
            return SecondProfOutcome::none();
        };
        let mut vars = ctx.variables.clone();
        vars.insert(String::from("cond"), String::from("7"));
        vars.insert(String::from("dragon"), dragon.npc.to_string());
        out.pet_step(PetStepSpec {
            variables: vars,
            takes: vec![(3821, 1)],
            gives: vec![(dragon.scale, 1)],
            status: QuestStatus::Started,
        });
        return out.with_retalk(dragon.npc);
    }

    if c == 7 {
        let dragon_id = ctx.get_int("dragon");
        if event == format!("eggs_{dragon_id}") {
            let Some(dragon) = q420_dragon_by_npc(dragon_id) else {
                return SecondProfOutcome::none();
            };
            if ctx.count(dragon.egg) < 20 {
                return SecondProfOutcome::html_only(pet_page(Q420_NAME, "You need all 20 eggs."));
            }
            let mut vars = ctx.variables.clone();
            vars.insert(String::from("cond"), String::from("8"));
            out.pet_step(PetStepSpec {
                variables: vars,
                takes: vec![(dragon.egg, 20), (dragon.scale, 1)],
                gives: vec![(dragon.egg, 1)],
                status: QuestStatus::Started,
            });
            return out.with_retalk(dragon.npc);
        }
    }

    if c == 8 && (event == "hatch" || event == "dust") {
        let Some(dragon) = q420_dragon_by_npc(ctx.get_int("dragon")) else {
            return SecondProfOutcome::none();
        };
        let mut take = vec![(dragon.egg, 1)];
        let mut give = vec![(3500_i32.saturating_add(rng_int(3, rng())), 1)];
        if event == "dust" {
            if ctx.count(3499) == 0 {
                return SecondProfOutcome::none();
            }
            take.push((3499, 1));
            give.push(if rng() < 0.5 { (3912, 1) } else { (4038, 100) });
        } else if ctx.count(3499) > 0 {
            take.push((3499, 1));
        }
        out.pet_step(PetStepSpec {
            variables: BTreeMap::new(),
            takes: take,
            gives: give,
            status: QuestStatus::Created,
        });
        return out.with_html(pet_page(
            Q420_NAME,
            "Your hatchling is ready. Use the Dragonflute to summon it and buy Food for Hatchlings from a Pet Manager.",
        ));
    }

    SecondProfOutcome::none()
}

fn q420_on_kill(ctx: &SecondProfContext, rng: &mut impl FnMut() -> f64) -> SecondProfOutcome {
    let c = ctx.cond();
    let id = ctx.target_npc_id;
    let mut out = SecondProfOutcome::none();

    if c == 2 && id == 231 && rng() < 0.30 {
        let limit = if ctx.get_int("deluxe") != 0 { 20 } else { 10 };
        if ctx.count(3820) < limit {
            out.pet_step(PetStepSpec {
                variables: ctx.variables.clone(),
                takes: Vec::new(),
                gives: vec![(3820, 1)],
                status: QuestStatus::Started,
            });
        }
        return out;
    }

    if c == 7 {
        if let Some(d) = Q420_DRAGONS
            .iter()
            .copied()
            .find(|d| d.npc == ctx.get_int("dragon"))
        {
            if id == d.mob && ctx.count(d.egg) < 20 && rng() < 0.50 {
                out.pet_step(PetStepSpec {
                    variables: ctx.variables.clone(),
                    takes: Vec::new(),
                    gives: vec![(d.egg, 1)],
                    status: QuestStatus::Started,
                });
                return out;
            }
        }
    } else if (3..=5).contains(&c) && ctx.count(3817) > 0 && (589..=599).contains(&id) {
        out.pet_step(PetStepSpec {
            variables: BTreeMap::from([(String::from("cond"), String::from("1"))]),
            takes: vec![(3817, 1)],
            gives: Vec::new(),
            status: QuestStatus::Started,
        });
        return out;
    }

    SecondProfOutcome::none()
}

// =========================================================================
// Q421: Little Wing's Big Adventure
// =========================================================================

const Q421_NAME: &str = "Little Wing's Big Adventure";
const Q421_TREES: &[i32] = &[5185, 5186, 5187, 5188];

const Q421_META: SecondProfMeta = SecondProfMeta {
    id: 421,
    name: Q421_NAME,
    npcs: &[7610, 7747],
    start_npcs: &[7610],
    kill_npcs: &[],
    quest_items: &[4325],
    quest_spawns: &[],
    personal_npcs: &[],
    exclusive_spawns: &[],
    equipped_quest_items: &[],
    quest_recipes: &[],
    attack_npcs: Q421_TREES,
    skill_npcs: &[],
    radar_points: &[],
    extra_name_item_ids: &[],
    extra_name_npc_ids: &[],
    has_client_condition: false,
    has_on_kill: false,
    has_on_attack: true,
    has_on_summon_death: false,
    has_on_skill_see: false,
    is_pet_quest: true,
    needs_names: false,
    needs_adena_rate: false,
    needs_active_summon: false,
    needs_equipped_weapon: false,
    needs_hatchling: true,
    living_spawn_check_npc: 0,
};

fn q421_event_npcs(event: &str) -> MidEventNpcs {
    match event {
        "start" => MidEventNpcs::One(7610),
        "leaves" | "evolve" => MidEventNpcs::One(7747),
        _ => MidEventNpcs::None,
    }
}

fn q421_can_talk(ctx: &SecondProfContext) -> bool {
    ctx.is_started() || ctx.level >= 45
}

fn q421_hatchling_error() -> SecondProfOutcome {
    SecondProfOutcome::html_only(pet_page(
        Q421_NAME,
        "You must be level 45 or higher. Summon your level 55 or higher hatchling and keep it within 100 distance. Use the same hatchling throughout this quest.",
    ))
}

fn q421_on_talk(ctx: &SecondProfContext) -> SecondProfOutcome {
    if !ctx.hatchling_valid_nearby {
        return q421_hatchling_error();
    }
    let c = ctx.cond();
    let id = ctx.target_npc_id;
    if !ctx.is_started() && id == 7610 {
        return SecondProfOutcome::html_only(pet_page(
            Q421_NAME,
            &pet_link(421, "start", "Ask Cronos how to raise a strider."),
        ));
    }
    if id == 7747 && (c == 1 || (c == 2 && ctx.count(4325) == 0)) {
        return SecondProfOutcome::html_only(pet_page(
            Q421_NAME,
            &pet_link(421, "leaves", "Ask Mymyu for Fairy Leaves."),
        ));
    }
    if id == 7747 && c == 3 {
        let body = format!(
            "Your hatchling has drunk from all four trees. Its name and progress will be preserved. Hatchling equipment will be unequipped and kept in its inventory.<br>{}",
            pet_link(421, "evolve", "Evolve this hatchling into a strider.")
        );
        return SecondProfOutcome::html_only(pet_page(Q421_NAME, &body));
    }
    if c == 2 {
        let bits = ctx.get_int("trees");
        let completed = (0..4)
            .map(|i| {
                if (bits & (1 << i)) != 0 {
                    match i {
                        0 => "Wind",
                        1 => "Star",
                        2 => "Twilight",
                        _ => "Abyss",
                    }
                } else {
                    "—"
                }
            })
            .collect::<Vec<_>>()
            .join(", ");
        let body = format!(
            "Let your hatchling attack the Fairy Trees of Wind, Star, Twilight and Abyss in Hunters Valley until each accepts a leaf. Do not kill them.<br>Completed: {completed}."
        );
        return SecondProfOutcome::html_only(pet_page(Q421_NAME, &body));
    }
    SecondProfOutcome::html_only(pet_page(
        Q421_NAME,
        "Visit Fairy Mymyu in the Enchanted Valley with your hatchling.",
    ))
}

fn q421_on_event(ctx: &SecondProfContext, event: &str) -> SecondProfOutcome {
    if !ctx.hatchling_valid_nearby {
        return q421_hatchling_error();
    }
    let c = ctx.cond();
    let mut out = SecondProfOutcome::none();

    if event == "start" && !ctx.is_started() {
        out.pet_step(PetStepSpec {
            variables: BTreeMap::from([
                (String::from("cond"), String::from("1")),
                (
                    String::from("controlId"),
                    ctx.hatchling_control_id.to_string(),
                ),
                (String::from("trees"), String::from("0")),
            ]),
            takes: Vec::new(),
            gives: Vec::new(),
            status: QuestStatus::Started,
        });
        return out.with_retalk(7610);
    }

    if event == "leaves" && (c == 1 || (c == 2 && ctx.count(4325) == 0)) {
        let mut vars = ctx.variables.clone();
        vars.insert(String::from("cond"), String::from("2"));
        vars.insert(String::from("trees"), String::from("0"));
        out.pet_step(PetStepSpec {
            variables: vars,
            takes: Vec::new(),
            gives: vec![(4325, 4)],
            status: QuestStatus::Started,
        });
        return out.with_retalk(7747);
    }

    if event == "evolve" && c == 3 && ctx.get_int("trees") == 15 {
        out.pet_evolve();
        return out.with_html(pet_page(
            Q421_NAME,
            "Your strider is ready. Use its Dragon Bugle to summon it.",
        ));
    }

    SecondProfOutcome::none()
}

fn q421_on_attack(ctx: &SecondProfContext, rng: &mut impl FnMut() -> f64) -> SecondProfOutcome {
    if ctx.cond() != 2
        || !ctx.source_is_valid_pet
        || ctx.damage <= 0
        || ctx.target_npc_dead
        || ctx.count(4325) < 1
    {
        return SecondProfOutcome::none();
    }
    let Some(index) = Q421_TREES.iter().position(|&t| t == ctx.target_npc_id) else {
        return SecondProfOutcome::none();
    };
    let bits = ctx.get_int("trees");
    if (bits & (1 << index)) != 0 || rng() >= 0.03 {
        return SecondProfOutcome::none();
    }
    let next = bits | (1 << index);
    let mut vars = ctx.variables.clone();
    vars.insert(String::from("trees"), next.to_string());
    vars.insert(
        String::from("cond"),
        String::from(if next == 15 { "3" } else { "2" }),
    );
    let mut out = SecondProfOutcome::none();
    out.pet_step(PetStepSpec {
        variables: vars,
        takes: vec![(4325, 1)],
        gives: Vec::new(),
        status: QuestStatus::Started,
    });
    out
}
