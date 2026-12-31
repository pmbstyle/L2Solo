//! Second-profession trial quests `Q217`, `Q219`, `Q220`, `Q225`, `Q229`, and `Q232`.

use crate::declarative::NameLookup;
use crate::mid_quest::MidEventNpcs;
use crate::second_prof::{
    encode_coords, h_page, held_quest_takes, link, parse_coords, quest_drop_amount, rng_int,
    HStepSpec, SecondProfContext, SecondProfMeta, SecondProfOutcome, ADENA_ITEM_ID,
};

pub const IDS: &[i32] = &[217, 219, 220, 225, 229, 232];

fn format_items_colon(ctx: &SecondProfContext, names: &dyn NameLookup, items: &[(i32, i64)]) -> String {
    items
        .iter()
        .map(|&(id, amt)| format!("{}: {}/{}", names.item_name(id), ctx.count(id), amt))
        .collect::<Vec<_>>()
        .join("<br>")
}

// =========================================================================
// Q217 — Testimony of Trust
// =========================================================================

const Q217_NAME: &str = "Testimony of Trust";
const Q217_START_NPCS: &[i32] = &[7191];
const Q217_NPCS: &[i32] = &[7031, 7154, 7191, 7358, 7464, 7515, 7531, 7565, 7621, 7657];
const Q217_KILL_NPCS: &[i32] = &[
    13, 19, 36, 44, 5120, 5121, 550, 82, 84, 86, 87, 88, 157, 230, 232, 234, 553, 213,
];
const Q217_QUEST_SPAWNS: &[i32] = &[5120, 5121];
const Q217_QUEST_ITEMS: &[i32] = &[
    1556, 1558, 2737, 2738, 2739, 2740, 2741, 2742, 2743, 2744, 2745, 2746, 2747, 2748, 2749, 2750,
    2751, 2752, 2753, 2754, 2755, 2756, 2757, 2758, 2759, 2760, 2761,
];
const Q217_RADAR_POINTS: &[[i32; 3]] = &[[9410, 50301, -3713], [16895, 47210, -3673]];

struct Q217Handin {
    cond: i32,
    npc: i32,
    next_cond: i32,
    takes: &'static [(i32, i64)],
    gives: &'static [(i32, i64)],
}

const Q217_HANDINS: &[Q217Handin] = &[
    Q217Handin { cond: 1, npc: 7154, next_cond: 2, takes: &[(1558, 1)], gives: &[(2745, 1)] },
    Q217Handin {
        cond: 3,
        npc: 7154,
        next_cond: 4,
        takes: &[(2746, 1), (2747, 1), (2745, 1)],
        gives: &[(2741, 1)],
    },
    Q217Handin { cond: 4, npc: 7358, next_cond: 5, takes: &[(1556, 1)], gives: &[(2748, 1)] },
    Q217Handin { cond: 5, npc: 7464, next_cond: 6, takes: &[(2748, 1)], gives: &[(2755, 1)] },
    Q217Handin { cond: 7, npc: 7464, next_cond: 8, takes: &[], gives: &[] },
    Q217Handin {
        cond: 8,
        npc: 7358,
        next_cond: 9,
        takes: &[(2755, 1), (2752, 1), (2753, 1), (2754, 1)],
        gives: &[(2740, 1)],
    },
    Q217Handin {
        cond: 9,
        npc: 7191,
        next_cond: 10,
        takes: &[(2740, 1), (2741, 1)],
        gives: &[(2739, 1)],
    },
    Q217Handin {
        cond: 10,
        npc: 7657,
        next_cond: 12,
        takes: &[(2739, 1)],
        gives: &[(2738, 1), (2737, 1)],
    },
    Q217Handin {
        cond: 11,
        npc: 7657,
        next_cond: 12,
        takes: &[(2739, 1)],
        gives: &[(2738, 1), (2737, 1)],
    },
    Q217Handin { cond: 12, npc: 7565, next_cond: 13, takes: &[(2738, 1)], gives: &[(2757, 1)] },
    Q217Handin { cond: 13, npc: 7515, next_cond: 14, takes: &[(2757, 1)], gives: &[] },
    Q217Handin { cond: 15, npc: 7515, next_cond: 16, takes: &[(2756, 10)], gives: &[(2758, 1)] },
    Q217Handin { cond: 16, npc: 7565, next_cond: 17, takes: &[(2758, 1)], gives: &[(2743, 1)] },
    Q217Handin { cond: 17, npc: 7531, next_cond: 18, takes: &[(2737, 1)], gives: &[(2759, 1)] },
    Q217Handin { cond: 18, npc: 7621, next_cond: 19, takes: &[(2759, 1)], gives: &[(2760, 1)] },
    Q217Handin {
        cond: 20,
        npc: 7621,
        next_cond: 21,
        takes: &[(2761, 10), (2760, 1)],
        gives: &[],
    },
    Q217Handin { cond: 21, npc: 7531, next_cond: 22, takes: &[], gives: &[(2742, 1)] },
    Q217Handin {
        cond: 22,
        npc: 7191,
        next_cond: 23,
        takes: &[(2742, 1), (2743, 1)],
        gives: &[(2744, 1)],
    },
    Q217Handin {
        cond: 23,
        npc: 7031,
        next_cond: 0,
        takes: &[(2744, 1)],
        gives: &[(2734, 1), (7562, 16)],
    },
];

struct Q217Material {
    mobs: &'static [i32],
    raw: i32,
    result: i32,
}

const Q217_MATERIALS: &[Q217Material] = &[
    Q217Material { mobs: &[550], raw: 2749, result: 2752 },
    Q217Material { mobs: &[82, 84, 86, 87, 88], raw: 2750, result: 2753 },
    Q217Material { mobs: &[157, 230, 232, 234], raw: 2751, result: 2754 },
];

struct Q217Spirit {
    mobs: &'static [i32],
    npc: i32,
    item: i32,
    coords: [i32; 3],
}

const Q217_SPIRITS: &[Q217Spirit] = &[
    Q217Spirit { mobs: &[36, 44], npc: 5120, item: 2746, coords: [9410, 50301, -3713] },
    Q217Spirit { mobs: &[13, 19], npc: 5121, item: 2747, coords: [16895, 47210, -3673] },
];

fn q217_eligible(ctx: &SecondProfContext) -> bool {
    ctx.race == 0 && ctx.level >= 37
}

fn q217_can_talk(ctx: &SecondProfContext) -> bool {
    ctx.is_started() || ctx.is_completed() || q217_eligible(ctx)
}

fn q217_on_talk(ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    if ctx.is_completed() {
        return SecondProfOutcome::html_only(h_page(
            Q217_NAME,
            "You have earned the Mark of Trust.",
            "",
        ));
    }
    if !ctx.is_started() {
        return SecondProfOutcome::html_only(h_page(
            Q217_NAME,
            "Hollint asks you to earn the trust of the Elves, Dark Elves, Orcs and Dwarves. Begin with Asterios in the Elven Village.",
            &link(217, "start", "Accept the testimony"),
        ));
    }
    let cond = ctx.cond();
    if let Some(handin) = Q217_HANDINS.iter().find(|r| r.cond == cond) {
        let bring = if handin.takes.is_empty() {
            String::new()
        } else {
            let list = handin
                .takes
                .iter()
                .map(|&(id, amount)| format!("{} {}/{}", names.item_name(id), ctx.count(id), amount))
                .collect::<Vec<_>>()
                .join("<br>");
            format!("<br>Bring: {list}")
        };
        let text = format!("Visit {}.{bring}", names.npc_name(handin.npc));
        let action = if ctx.target_npc_id == handin.npc && ctx.has_all(handin.takes) {
            link(217, "handin", "Speak and continue the testimony")
        } else {
            String::new()
        };
        return SecondProfOutcome::html_only(h_page(Q217_NAME, &text, &action));
    }
    if cond == 2 {
        let list = Q217_SPIRITS
            .iter()
            .map(|r| format!("{}: {}/1", names.item_name(r.item), ctx.count(r.item)))
            .collect::<Vec<_>>()
            .join("<br>");
        return SecondProfOutcome::html_only(h_page(
            Q217_NAME,
            &format!(
                "Hunt Dryads and Lireins near the Elven Village to draw out Actea of Verdant Wilds and Luell of Zephyr Winds. Defeat both spirits and return to Asterios.<br>{list}"
            ),
            "",
        ));
    }
    if cond == 6 {
        let list = Q217_MATERIALS
            .iter()
            .map(|r| {
                format!(
                    "{}: {}/1; {}: {}/10",
                    names.item_name(r.result),
                    ctx.count(r.result),
                    names.item_name(r.raw),
                    ctx.count(r.raw)
                )
            })
            .collect::<Vec<_>>()
            .join("<br>");
        return SecondProfOutcome::html_only(h_page(
            Q217_NAME,
            &format!(
                "Hunt Guardian Basilisks, Soldier Ants and Marsh Stakatos for Clayton. Ten samples of each kind become one prepared reagent.<br>{list}"
            ),
            "",
        ));
    }
    if cond == 14 {
        return SecondProfOutcome::html_only(h_page(
            Q217_NAME,
            &format!("Hunt Windsus for Manakia: Parasite of Lota {}/10.", ctx.count(2756)),
            "",
        ));
    }
    if cond == 19 {
        return SecondProfOutcome::html_only(h_page(
            Q217_NAME,
            &format!("Hunt Porta in Cruma Tower for Nikola: Heart of Porta {}/10.", ctx.count(2761)),
            "",
        ));
    }
    SecondProfOutcome::none()
}

fn q217_on_event(ctx: &SecondProfContext, event: &str) -> SecondProfOutcome {
    let talk_id = ctx.active_npc_talk_id;
    let mut out = SecondProfOutcome::none();
    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || !q217_eligible(ctx) {
            return SecondProfOutcome::none();
        }
        out.h_step(HStepSpec::new(1).gives(vec![(1558, 1), (1556, 1)]));
        return out.with_retalk(talk_id);
    }
    if event == "handin" && ctx.is_started() {
        let cond = ctx.cond();
        let Some(row) = Q217_HANDINS.iter().find(|r| r.cond == cond && r.npc == talk_id) else {
            return SecondProfOutcome::none();
        };
        if !ctx.has_all(row.takes) {
            return SecondProfOutcome::none();
        }
        if (cond == 10 || cond == 11) && ctx.level < 38 {
            if cond != 11 {
                out.h_step(HStepSpec::new(11));
            }
            return out.with_html(h_page(
                Q217_NAME,
                "Seresin will entrust you with the next letters at level 38.",
                "",
            ));
        }
        let finish = cond == 23;
        let takes = if finish {
            held_quest_takes(ctx, Q217_QUEST_ITEMS)
        } else {
            row.takes.to_vec()
        };
        let mut spec = HStepSpec::new(row.next_cond)
            .takes(takes)
            .gives(row.gives.to_vec());
        if finish {
            spec = spec.completed(39571, 2500);
        }
        out.h_step(spec);
        if finish {
            out.clear_spawns(None);
            out.clear_radars();
        }
        return out.with_retalk(talk_id);
    }
    SecondProfOutcome::none()
}

fn q217_on_kill(ctx: &SecondProfContext, rng: &mut impl FnMut() -> f64) -> SecondProfOutcome {
    let cond = ctx.cond();
    let id = ctx.target_npc_id;
    if cond == 2 && ctx.has_one(2745) {
        if let Some(spirit) = Q217_SPIRITS.iter().find(|r| r.mobs.contains(&id)) {
            if !ctx.has_one(spirit.item) {
                let attempts = ctx.get_int("id").saturating_add(1);
                let mut out = SecondProfOutcome::none();
                out.h_step(HStepSpec::new(2).var("id", attempts.to_string()));
                if rng() * 100.0 < f64::from(attempts.saturating_mul(33)) {
                    out.spawn(spirit.npc, spirit.coords, 0);
                }
                return out;
            }
        }
        if let Some(killed) = Q217_SPIRITS.iter().find(|r| r.npc == id) {
            if !ctx.has_one(killed.item) && ctx.target_npc_owned {
                let done = Q217_SPIRITS
                    .iter()
                    .all(|r| r.npc == killed.npc || ctx.has_one(r.item));
                let mut out = SecondProfOutcome::none();
                out.h_step(
                    HStepSpec::new(if done { 3 } else { 2 }).gives(vec![(killed.item, 1)]),
                );
                out.clear_spawns(Some(killed.npc));
                return out;
            }
        }
    } else if cond == 6 && ctx.has_one(2755) {
        let Some(material) = Q217_MATERIALS.iter().find(|r| r.mobs.contains(&id)) else {
            return SecondProfOutcome::none();
        };
        if ctx.has_one(material.result) {
            return SecondProfOutcome::none();
        }
        let current = ctx.count(material.raw);
        let amount = quest_drop_amount(1, 10, current);
        if amount == 0 {
            return SecondProfOutcome::none();
        }
        let complete = current.saturating_add(amount) >= 10;
        let done = complete
            && Q217_MATERIALS
                .iter()
                .all(|r| r.result == material.result || ctx.has_one(r.result));
        let mut out = SecondProfOutcome::none();
        let next = if done { 7 } else { 6 };
        let spec = if complete {
            HStepSpec::new(next)
                .takes(vec![(material.raw, current)])
                .gives(vec![(material.result, 1)])
        } else {
            HStepSpec::new(next).gives(vec![(material.raw, amount)])
        };
        out.h_step(spec);
        return out;
    } else if (cond == 14 && id == 553 && rng() >= 0.5)
        || (cond == 19 && id == 213 && ctx.has_one(2760))
    {
        let item = if cond == 14 { 2756 } else { 2761 };
        let current = ctx.count(item);
        let amount = quest_drop_amount(1, 10, current);
        if amount > 0 {
            let next = if current.saturating_add(amount) == 10 {
                cond.saturating_add(1)
            } else {
                cond
            };
            let mut out = SecondProfOutcome::none();
            out.h_step(HStepSpec::new(next).gives(vec![(item, amount)]));
            return out;
        }
    }
    SecondProfOutcome::none()
}

// =========================================================================
// Q219 — Testimony of Fate
// =========================================================================

const Q219_NAME: &str = "Testimony of Fate";
const Q219_START_NPCS: &[i32] = &[7476];
const Q219_NPCS: &[i32] = &[7476, 7614, 7463, 7613, 7114, 7210, 7358, 7419, 12084, 12089];
const Q219_HANDIN_NPCS: &[i32] = &[7476, 7614, 7463, 7114, 7210, 7358, 7419, 12084, 12089];
const Q219_KILL_NPCS: &[i32] = &[
    144, 158, 233, 202, 192, 193, 230, 157, 232, 234, 554, 600, 270, 582, 5079,
];
const Q219_PERSONAL_NPCS: &[i32] = &[7613];
const Q219_QUEST_SPAWNS: &[i32] = &[7613];
const Q219_ALDER: [i32; 3] = [78977, 149036, -3597];
const Q219_RADAR_POINTS: &[[i32; 3]] = &[Q219_ALDER];
const Q219_QUEST_ITEMS: &[i32] = &[
    1246, 3173, 3174, 3175, 3176, 3177, 3178, 3179, 3180, 3181, 3182, 3183, 3184, 3185, 3186, 3187,
    3188, 3189, 3190, 3191, 3192, 3193, 3194, 3195, 3196, 3197, 3198, 3199, 3200, 3201,
];
const Q219_SKULLS: &[i32] = &[3194, 3195, 3196, 3197];
const Q219_SKULL_TAKES: &[(i32, i64)] = &[(3194, 10), (3195, 10), (3196, 10), (3197, 10)];

const Q219_HANDINS: &[Q217Handin] = &[
    Q217Handin { cond: 1, npc: 7614, next_cond: 2, takes: &[(3173, 1)], gives: &[(3174, 1)] },
    Q217Handin { cond: 3, npc: 7614, next_cond: 4, takes: &[(3175, 1)], gives: &[(3176, 1)] },
    Q217Handin { cond: 4, npc: 7463, next_cond: 5, takes: &[(3176, 1)], gives: &[(3177, 1)] },
    Q217Handin {
        cond: 5,
        npc: 7463,
        next_cond: 6,
        takes: &[(3177, 1), (3178, 10), (3179, 10), (3180, 10), (3181, 10), (3182, 10)],
        gives: &[(3183, 1)],
    },
    Q217Handin { cond: 6, npc: 7614, next_cond: 7, takes: &[(3183, 1)], gives: &[(3184, 1)] },
    Q217Handin { cond: 7, npc: 7476, next_cond: 8, takes: &[(3184, 1)], gives: &[(3185, 1)] },
    Q217Handin { cond: 8, npc: 7114, next_cond: 9, takes: &[(3185, 1)], gives: &[(3186, 1)] },
    Q217Handin { cond: 9, npc: 7210, next_cond: 10, takes: &[(3186, 1)], gives: &[(3187, 1)] },
    Q217Handin { cond: 10, npc: 7476, next_cond: 12, takes: &[(3187, 1)], gives: &[(3189, 1)] },
    Q217Handin { cond: 11, npc: 7476, next_cond: 12, takes: &[(3188, 1)], gives: &[(3189, 1)] },
    Q217Handin {
        cond: 12,
        npc: 7358,
        next_cond: 13,
        takes: &[(3189, 1)],
        gives: &[(3190, 1), (3191, 1)],
    },
    Q217Handin { cond: 13, npc: 7419, next_cond: 14, takes: &[(3191, 1)], gives: &[(3192, 1)] },
    Q217Handin {
        cond: 14,
        npc: 7419,
        next_cond: 15,
        takes: &[(3192, 1), (3198, 1), (3201, 1)],
        gives: &[(1246, 1)],
    },
    Q217Handin {
        cond: 15,
        npc: 7358,
        next_cond: 0,
        takes: &[(3190, 1), (1246, 1)],
        gives: &[(3172, 1), (7562, 16)],
    },
];

const Q219_DROPS: &[(i32, i32, f64)] = &[
    (158, 3178, 0.5),
    (233, 3179, 0.5),
    (202, 3180, 0.5),
    (192, 3181, 0.5),
    (193, 3181, 0.6),
    (230, 3182, 0.3),
    (157, 3182, 0.4),
    (232, 3182, 0.5),
    (234, 3182, 0.6),
];

const Q219_TROPHIES: &[(i32, i32)] = &[(554, 3194), (600, 3195), (270, 3196), (582, 3197)];

fn q219_eligible(ctx: &SecondProfContext) -> bool {
    ctx.race == 2 && ctx.level >= 37
}

fn q219_can_talk(ctx: &SecondProfContext) -> bool {
    if ctx.target_npc_id == 7613 {
        return ctx.is_started() && ctx.target_npc_owned;
    }
    ctx.is_started() || ctx.is_completed() || q219_eligible(ctx)
}

fn q219_on_talk(ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    if ctx.is_completed() {
        return SecondProfOutcome::html_only(h_page(
            Q219_NAME,
            "You have earned the Mark of Fate.",
            "",
        ));
    }
    if !ctx.is_started() {
        return SecondProfOutcome::html_only(h_page(
            Q219_NAME,
            "Kaira asks you to discover the truth about Shilen. Visit Metheus in Giran with her letter.",
            &link(219, "start", "Accept the testimony"),
        ));
    }
    let cond = ctx.cond();
    let npc_id = ctx.target_npc_id;
    if npc_id == 7613 && cond == 8 {
        return SecondProfOutcome::html_only(h_page(
            Q219_NAME,
            "Alder asks you to visit Sorceress Roa in Giran. Tell her: Even though you cover it with your hands, the moon still shines.",
            "",
        ));
    }
    let row = Q219_HANDINS.iter().find(|r| r.cond == cond);
    let mut actions = Vec::new();
    if let Some(r) = row {
        if npc_id == r.npc && ctx.has_all(r.takes) {
            let label = if cond == 8 {
                "Even though you cover it with your hands, the moon still shines"
            } else {
                "Speak and continue the testimony"
            };
            actions.push(link(219, "handin", label));
        }
    }
    if cond == 8 && npc_id == 7476 {
        actions.push(link(219, "recover", "Locate Alder's Spirit again"));
    }
    if cond == 14 && ctx.has_all(&[(3190, 1), (3192, 1)]) {
        if npc_id == 12084 && !ctx.has_one(3198) {
            if !ctx.has_one(3193) {
                actions.push(link(219, "pixy", "Ask the Bloody Pixy for Red Fairy Dust"));
            } else if ctx.has_all(Q219_SKULL_TAKES) {
                actions.push(link(219, "dust", "Give the four kinds of skulls"));
            }
        }
        if npc_id == 12089 && !ctx.has_one(3201) {
            if !ctx.has_one(3199) {
                actions.push(link(219, "treant", "Ask the Blight Treant for Timiriran Sap"));
            } else if ctx.has_one(3200) {
                actions.push(link(219, "sap", "Give the Black Willow Leaf"));
            }
        }
    }
    let text = if cond == 2 {
        "Hunt a Hangman Tree to retrieve Kasandra's remains, then return to Metheus.".to_owned()
    } else if cond == 14 {
        let mut lines: Vec<String> = Q219_SKULLS
            .iter()
            .map(|&id| format!("{}: {}/10", names.item_name(id), ctx.count(id)))
            .collect();
        lines.push(format!("{}: {}/1", names.item_name(3200), ctx.count(3200)));
        lines.push(format!("{}: {}/1", names.item_name(3198), ctx.count(3198)));
        lines.push(format!("{}: {}/1", names.item_name(3201), ctx.count(3201)));
        format!(
            "Arkenia needs Red Fairy Dust from the Bloody Pixy and Timiriran Sap from the Blight Treant in the Dark Elven forest.<br>{}",
            lines.join("<br>")
        )
    } else if let Some(r) = row {
        let mut s = format!(
            "Visit {}.<br>{}",
            names.npc_name(r.npc),
            format_items_colon(ctx, names, r.takes)
        );
        if cond == 5 {
            s.push_str(
                "<br>Hunt Medusas, Marsh Spiders, Dead Seekers, Tyrants and Marsh Stakatos for Ixia.",
            );
        }
        if cond == 8 {
            s.push_str("<br>Speak with Alder's Spirit near Kaira to learn Roa's family secret.");
        }
        if cond == 10 || cond == 11 {
            s.push_str("<br>Kaira requires level 38 before giving her recommendation.");
        }
        s
    } else {
        String::new()
    };
    SecondProfOutcome::html_only(h_page(Q219_NAME, &text, &actions.join("<br>")))
}

fn q219_on_event(ctx: &SecondProfContext, event: &str) -> SecondProfOutcome {
    let talk_id = ctx.active_npc_talk_id;
    let mut out = SecondProfOutcome::none();
    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || !q219_eligible(ctx) {
            return SecondProfOutcome::none();
        }
        out.h_step(HStepSpec::new(1).gives(vec![(3173, 1)]));
        return out.with_retalk(talk_id);
    }
    if !ctx.is_started() {
        return SecondProfOutcome::none();
    }
    let cond = ctx.cond();
    if event == "recover" && cond == 8 && ctx.has_one(3185) {
        out.spawn(7613, Q219_ALDER, 300_000);
        return out.with_retalk(talk_id);
    }
    if event == "handin" {
        let Some(row) = Q219_HANDINS.iter().find(|r| r.cond == cond && r.npc == talk_id) else {
            return SecondProfOutcome::none();
        };
        if !ctx.has_all(row.takes) {
            return SecondProfOutcome::none();
        }
        if (cond == 10 || cond == 11) && ctx.level < 38 {
            if cond == 10 {
                out.h_step(
                    HStepSpec::new(11)
                        .takes(row.takes.to_vec())
                        .gives(vec![(3188, 1)]),
                );
            }
            return out.with_html(h_page(Q219_NAME, "Return to Kaira at level 38.", ""));
        }
        let finish = cond == 15;
        let takes = if finish {
            held_quest_takes(ctx, Q219_QUEST_ITEMS)
        } else {
            row.takes.to_vec()
        };
        let mut spec = HStepSpec::new(row.next_cond)
            .takes(takes)
            .gives(row.gives.to_vec());
        if finish {
            spec = spec.completed(68183, 1750);
        }
        out.h_step(spec);
        if cond == 7 {
            out.spawn(7613, Q219_ALDER, 300_000);
        }
        if cond == 8 || finish {
            out.clear_spawns(None);
            out.clear_radars();
        }
        return out.with_retalk(talk_id);
    }
    if cond == 14 && ctx.has_all(&[(3190, 1), (3192, 1)]) {
        if event == "pixy" && !ctx.has_one(3193) && !ctx.has_one(3198) {
            out.h_step(HStepSpec::new(cond).gives(vec![(3193, 1)]));
        } else if event == "treant" && !ctx.has_one(3199) && !ctx.has_one(3201) {
            out.h_step(HStepSpec::new(cond).gives(vec![(3199, 1)]));
        } else if event == "dust"
            && !ctx.has_one(3198)
            && ctx.has_one(3193)
            && ctx.has_all(Q219_SKULL_TAKES)
        {
            let mut takes = vec![(3193, 1)];
            takes.extend_from_slice(Q219_SKULL_TAKES);
            out.h_step(HStepSpec::new(cond).takes(takes).gives(vec![(3198, 1)]));
        } else if event == "sap" && !ctx.has_one(3201) && ctx.has_all(&[(3199, 1), (3200, 1)]) {
            out.h_step(
                HStepSpec::new(cond)
                    .takes(vec![(3199, 1), (3200, 1)])
                    .gives(vec![(3201, 1)]),
            );
        } else {
            return SecondProfOutcome::none();
        }
        return out.with_retalk(talk_id);
    }
    SecondProfOutcome::none()
}

fn q219_on_kill(ctx: &SecondProfContext, rng: &mut impl FnMut() -> f64) -> SecondProfOutcome {
    let cond = ctx.cond();
    let id = ctx.target_npc_id;
    if cond == 2 && id == 144 && ctx.has_one(3174) {
        let mut out = SecondProfOutcome::none();
        out.h_step(
            HStepSpec::new(3)
                .takes(vec![(3174, 1)])
                .gives(vec![(3175, 1)]),
        );
        return out;
    }
    if cond == 5 && ctx.has_one(3177) {
        let Some(&(mob_id, item, chance)) = Q219_DROPS.iter().find(|r| r.0 == id) else {
            return SecondProfOutcome::none();
        };
        let _ = mob_id;
        if rng() >= chance {
            return SecondProfOutcome::none();
        }
        let amount = quest_drop_amount(1, 10, ctx.count(item));
        if amount > 0 {
            let mut out = SecondProfOutcome::none();
            out.h_step(HStepSpec::new(cond).gives(vec![(item, amount)]));
            return out;
        }
    } else if cond == 14 && ctx.has_all(&[(3190, 1), (3192, 1)]) {
        if id == 5079 && ctx.has_one(3199) && !ctx.has_one(3200) && !ctx.has_one(3201) {
            let mut out = SecondProfOutcome::none();
            out.h_step(HStepSpec::new(cond).gives(vec![(3200, 1)]));
            return out;
        }
        if ctx.has_one(3193) && !ctx.has_one(3198) {
            let Some(&(_, item)) = Q219_TROPHIES.iter().find(|r| r.0 == id) else {
                return SecondProfOutcome::none();
            };
            let amount = quest_drop_amount(1, 10, ctx.count(item));
            if amount > 0 {
                let mut out = SecondProfOutcome::none();
                out.h_step(HStepSpec::new(cond).gives(vec![(item, amount)]));
                return out;
            }
        }
    }
    SecondProfOutcome::none()
}

// =========================================================================
// Q220 — Testimony of Glory
// =========================================================================

const Q220_NAME: &str = "Testimony of Glory";
const Q220_START_NPCS: &[i32] = &[7514];
const Q220_NPCS: &[i32] = &[7514, 7642, 7515, 7501, 7615, 7616, 7619, 7617, 7618, 7571, 7565];
const Q220_CHIEF_NPCS: &[i32] = &[7615, 7616, 7619, 7617, 7618];
const Q220_KILL_NPCS: &[i32] = &[
    192, 193, 550, 563, 234, 5080, 5081, 5082, 5083, 583, 584, 585, 586, 587, 588, 601, 602, 778,
    779, 5086,
];
const Q220_QUEST_SPAWNS: &[i32] = &[5080, 5081, 5082, 5083, 5086];
const Q220_QUEST_ITEMS: &[i32] = &[
    3204, 3205, 3206, 3207, 3208, 3209, 3210, 3211, 3212, 3213, 3214, 3215, 3216, 3217, 3218, 3219,
    3220, 3221, 3222, 3223, 3224, 3225, 3226, 3227, 3228, 3229, 3230, 3231, 3232, 3233, 3234, 3235,
    3236, 3237,
];
const Q220_TANTOS: [i32; 3] = [11839, -106261, -3550];
const Q220_RADAR_POINTS: &[[i32; 3]] = &[
    [80100, 119991, -2289],
    [17744, 189834, -3506],
    [-2150, 124443, -3649],
    [-94294, 110818, -3488],
    [-55217, 200628, -3649],
    [80117, 120039, -2259],
    [80058, 120038, -2259],
    [17710, 189813, -3581],
    [17674, 189798, -3581],
    [17770, 189852, -3581],
    [17803, 189873, -3581],
    [-94292, 110781, -3701],
    [-94293, 110861, -3701],
    Q220_TANTOS,
];
const Q220_FIRST_TROPHIES: &[(i32, i64)] = &[(3205, 10), (3206, 10), (3207, 10)];
const Q220_SCEPTERS: &[(i32, i64)] = &[(3211, 1), (3212, 1), (3213, 1), (3214, 1), (3215, 1)];
const Q220_INITIAL: &[(i32, i32)] = &[(192, 3206), (193, 3206), (550, 3207), (563, 3205)];
const Q220_PUNISHMENT: &[(i32, i32, i32)] = &[
    (583, 3219, 50),
    (584, 3219, 60),
    (585, 3219, 70),
    (586, 3219, 80),
    (587, 3219, 90),
    (588, 3219, 100),
    (601, 3218, 50),
    (602, 3218, 60),
];

struct Q220ChiefGroup {
    npc: i32,
    item: i32,
    positions: &'static [[i32; 3]],
}

struct Q220Chief {
    key: &'static str,
    guide: i32,
    npc: i32,
    letter: i32,
    scepter: i32,
    glove: Option<i32>,
    contract: Option<i32>,
    coords: [i32; 3],
    trophies: &'static [(i32, i64)],
    groups: &'static [Q220ChiefGroup],
}

const Q220_CHIEFS: &[Q220Chief] = &[
    Q220Chief {
        key: "breka",
        guide: 7515,
        npc: 7615,
        letter: 3228,
        scepter: 3211,
        glove: Some(3223),
        contract: None,
        coords: [80100, 119991, -2289],
        trophies: &[(3221, 1), (3222, 1)],
        groups: &[
            Q220ChiefGroup { npc: 5080, item: 3221, positions: &[[80117, 120039, -2259]] },
            Q220ChiefGroup { npc: 5081, item: 3222, positions: &[[80058, 120038, -2259]] },
        ],
    },
    Q220Chief {
        key: "enku",
        guide: 7515,
        npc: 7616,
        letter: 3229,
        scepter: 3212,
        glove: Some(3225),
        contract: None,
        coords: [17744, 189834, -3506],
        trophies: &[(3224, 4)],
        groups: &[Q220ChiefGroup {
            npc: 5082,
            item: 3224,
            positions: &[
                [17710, 189813, -3581],
                [17674, 189798, -3581],
                [17770, 189852, -3581],
                [17803, 189873, -3581],
            ],
        }],
    },
    Q220Chief {
        key: "vuku",
        guide: 7501,
        npc: 7619,
        letter: 3230,
        scepter: 3213,
        glove: None,
        contract: Some(3233),
        coords: [-2150, 124443, -3649],
        trophies: &[(3234, 30)],
        groups: &[],
    },
    Q220Chief {
        key: "turek",
        guide: 7501,
        npc: 7617,
        letter: 3231,
        scepter: 3214,
        glove: Some(3227),
        contract: None,
        coords: [-94294, 110818, -3488],
        trophies: &[(3226, 2)],
        groups: &[Q220ChiefGroup {
            npc: 5083,
            item: 3226,
            positions: &[[-94292, 110781, -3701], [-94293, 110861, -3701]],
        }],
    },
    Q220Chief {
        key: "tunath",
        guide: 7501,
        npc: 7618,
        letter: 3232,
        scepter: 3215,
        glove: None,
        contract: None,
        coords: [-55217, 200628, -3649],
        trophies: &[],
        groups: &[],
    },
];

fn q220_eligible(ctx: &SecondProfContext) -> bool {
    ctx.race == 3 && ctx.level >= 37 && matches!(ctx.class_id, 45 | 47 | 50)
}

fn q220_can_talk(ctx: &SecondProfContext) -> bool {
    ctx.is_started() || ctx.is_completed() || q220_eligible(ctx)
}

fn q220_recover_chief(out: &mut SecondProfOutcome, ctx: &SecondProfContext, chief: &Q220Chief) {
    for group in chief.groups {
        let remaining = (group.positions.len() as i32).saturating_sub(ctx.count(group.item) as i32);
        out.spawn_group(group.npc, group.positions.to_vec(), remaining);
    }
}

fn q220_on_talk(ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    if ctx.is_completed() {
        return SecondProfOutcome::html_only(h_page(
            Q220_NAME,
            "You have earned the Mark of Glory.",
            "",
        ));
    }
    if !ctx.is_started() {
        return SecondProfOutcome::html_only(h_page(
            Q220_NAME,
            "Prefect Vokian in Giran asks for ten Manashen Shards, Tyrant Talons and Guardian Basilisk Fangs.",
            &link(220, "start", "Accept the testimony"),
        ));
    }
    let cond = ctx.cond();
    let id = ctx.target_npc_id;
    let mut actions = Vec::new();
    let mut text = String::new();
    if cond == 1 || cond == 2 {
        text = format!(
            "Hunt Manashen Gargoyles near the Ivory Tower, Tyrants in the Wasteland and Guardian Basilisks near the Death Pass. Return to Vokian.<br>{}",
            format_items_colon(ctx, names, Q220_FIRST_TROPHIES)
        );
        if id == 7514 && cond == 2 {
            actions.push(link(220, "handin", "Report to Vokian"));
        }
    } else if cond == 3 {
        text = "Visit Gandi Chief Chianta in Dion with Vokian's second order and the Necklace of Authority.".to_owned();
        if id == 7642 {
            actions.push(link(220, "handin", "Speak with Chianta"));
        }
    } else if cond == 4 {
        text = format!(
            "Obtain five tribal scepters. Seer Manakia in Giran introduces Breka and Enku; Prefect Kasman in Gludin introduces Vuku, Turek and Tunath.<br>{}",
            format_items_colon(ctx, names, Q220_SCEPTERS)
        );
        for row in Q220_CHIEFS
            .iter()
            .filter(|r| r.guide == id && !ctx.has_one(r.scepter))
        {
            actions.push(link(220, row.key, &format!("Ask about {}", names.npc_name(row.npc))));
        }
        if let Some(chief) = Q220_CHIEFS
            .iter()
            .find(|r| r.npc == id && !ctx.has_one(r.scepter))
        {
            text.push_str("<br>");
            if chief.key == "vuku" {
                text.push_str("Hunt Stakato Drones in the Cruma Marshlands.<br>");
            }
            text.push_str(&format_items_colon(ctx, names, chief.trophies));
            if ctx.has_one(chief.letter) || chief.glove.is_some_and(|g| ctx.has_one(g)) {
                let label = if chief.glove.is_some() {
                    "Begin or resume the challenge"
                } else {
                    "Speak with the chief"
                };
                actions.push(link(220, "chief", label));
            }
            if !chief.trophies.is_empty() && ctx.has_all(chief.trophies) {
                actions.push(link(220, "handin", "Claim the tribal scepter"));
            }
        }
    } else if cond == 5 {
        text = "Return to Chianta in Dion with all five tribal scepters. You must reach level 38 before punishing the betrayers.".to_owned();
        if id == 7642 {
            actions.push(link(220, "handin", "Report to Chianta"));
        }
    } else if cond == 6 || cond == 7 {
        text = format!(
            "Hunt Timak Orcs near Oren and Tamlin Orcs near the Town of Aden, then return to Chianta.<br>{}",
            format_items_colon(ctx, names, &[(3219, 20), (3218, 20)])
        );
        if id == 7642 && cond == 7 {
            actions.push(link(220, "handin", "Report the punishment"));
        }
    } else if cond == 8 {
        text = "Take the Scepter Box to Seer Tanapi in the Orc Village.".to_owned();
        if id == 7571 {
            actions.push(link(220, "handin", "Give Tanapi the box"));
        }
    } else if cond == 9 {
        text = "Hunt Ragna Orc Overlords or Seers on the Immortal Plateau to summon the Revenant of Tantos Chief. Defeat it and return to Tanapi.".to_owned();
        if id == 7571 && ctx.get_non_empty("encounter").is_some() {
            actions.push(link(220, "recover", "Locate the Revenant again"));
        }
    } else if cond == 10 {
        text = "Return the Scepter of Tantos to Tanapi in the Orc Village.".to_owned();
        if id == 7571 {
            actions.push(link(220, "handin", "Return the scepter"));
        }
    } else if cond == 11 {
        text = "Bring the Ritual Box to Flame Lord Kakai in the Orc Village.".to_owned();
        if id == 7565 {
            actions.push(link(220, "handin", "Receive the Mark of Glory"));
        }
    }
    SecondProfOutcome::html_only(h_page(Q220_NAME, &text, &actions.join("<br>")))
}

fn q220_on_event(ctx: &SecondProfContext, event: &str) -> SecondProfOutcome {
    let cond = ctx.cond();
    let npc = ctx.active_npc_talk_id;
    let mut out = SecondProfOutcome::none();
    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || !q220_eligible(ctx) {
            return SecondProfOutcome::none();
        }
        out.h_step(HStepSpec::new(1).gives(vec![(3204, 1)]));
        return out.with_retalk(npc);
    }
    if !ctx.is_started() {
        return SecondProfOutcome::none();
    }
    if let Some(intro) = Q220_CHIEFS.iter().find(|r| r.key == event) {
        if cond == 4 && ctx.has_all(&[(3209, 1), (3210, 1)]) && !ctx.has_one(intro.scepter) {
            let has_token = intro.glove.or(intro.contract).is_some_and(|id| ctx.has_one(id));
            let has_trophies_or_scepter = if intro.trophies.is_empty() {
                ctx.has_one(intro.scepter)
            } else {
                ctx.has_all(intro.trophies)
            };
            if !ctx.has_one(intro.letter) && !has_token && !has_trophies_or_scepter {
                out.h_step(HStepSpec::new(4).gives(vec![(intro.letter, 1)]));
            }
            out.add_radar(intro.coords);
            return out.with_retalk(npc);
        }
        return SecondProfOutcome::none();
    }
    if event == "chief" && cond == 4 && ctx.has_all(&[(3209, 1), (3210, 1)]) {
        let Some(chief) = Q220_CHIEFS.iter().find(|r| r.npc == npc) else {
            return SecondProfOutcome::none();
        };
        if ctx.has_one(chief.scepter) {
            return SecondProfOutcome::none();
        }
        if ctx.has_one(chief.letter) {
            let give_id = chief.glove.or(chief.contract).unwrap_or(chief.scepter);
            let complete = chief.trophies.is_empty()
                && Q220_CHIEFS
                    .iter()
                    .all(|r| r.npc == chief.npc || ctx.has_one(r.scepter));
            out.h_step(
                HStepSpec::new(if complete { 5 } else { 4 })
                    .takes(vec![(chief.letter, 1)])
                    .gives(vec![(give_id, 1)]),
            );
        } else if !chief.glove.is_some_and(|g| ctx.has_one(g)) {
            return SecondProfOutcome::none();
        }
        q220_recover_chief(&mut out, ctx, chief);
        return out.with_retalk(npc);
    }
    if event == "recover"
        && cond == 9
        && ctx.has_one(3235)
        && ctx.get_non_empty("encounter").is_some()
    {
        out.spawn(5086, Q220_TANTOS, 300_000);
        return out.with_retalk(npc);
    }
    if event == "handin" {
        if cond == 2 && npc == 7514 && ctx.has_one(3204) && ctx.has_all(Q220_FIRST_TROPHIES) {
            let mut takes = vec![(3204, 1)];
            takes.extend_from_slice(Q220_FIRST_TROPHIES);
            out.h_step(
                HStepSpec::new(3)
                    .takes(takes)
                    .gives(vec![(3208, 1), (3209, 1)]),
            );
        } else if cond == 3 && npc == 7642 && ctx.has_all(&[(3208, 1), (3209, 1)]) {
            out.h_step(
                HStepSpec::new(4)
                    .takes(vec![(3208, 1)])
                    .gives(vec![(3210, 1)]),
            );
        } else if cond == 4 && ctx.has_all(&[(3209, 1), (3210, 1)]) {
            let Some(chief) = Q220_CHIEFS
                .iter()
                .find(|r| r.npc == npc && !r.trophies.is_empty())
            else {
                return SecondProfOutcome::none();
            };
            if ctx.has_one(chief.scepter)
                || !ctx.has_all(chief.trophies)
                || chief.contract.is_some_and(|c| !ctx.has_one(c))
            {
                return SecondProfOutcome::none();
            }
            let complete = Q220_CHIEFS
                .iter()
                .all(|r| r.npc == chief.npc || ctx.has_one(r.scepter));
            let mut takes = chief.trophies.to_vec();
            if let Some(contract) = chief.contract {
                takes.push((contract, 1));
            }
            out.h_step(
                HStepSpec::new(if complete { 5 } else { 4 })
                    .takes(takes)
                    .gives(vec![(chief.scepter, 1)]),
            );
            for group in chief.groups {
                out.clear_spawns(Some(group.npc));
            }
            out.remove_radar(chief.coords);
        } else if cond == 5 && npc == 7642 && ctx.has_one(3209) {
            let waiting = ctx.has_one(3216);
            if !waiting && (!ctx.has_one(3210) || !ctx.has_all(Q220_SCEPTERS)) {
                return SecondProfOutcome::none();
            }
            let scepter_takes = || {
                let mut t = vec![(3210, 1)];
                t.extend_from_slice(Q220_SCEPTERS);
                t
            };
            if ctx.level < 38 {
                if !waiting {
                    out.h_step(
                        HStepSpec::new(5)
                            .takes(scepter_takes())
                            .gives(vec![(3216, 1)]),
                    );
                }
                return out.with_html(h_page(
                    Q220_NAME,
                    "Chianta will give you the next order at level 38.",
                    "",
                ));
            }
            let takes = if waiting {
                vec![(3216, 1)]
            } else {
                scepter_takes()
            };
            out.h_step(HStepSpec::new(6).takes(takes).gives(vec![(3217, 1)]));
            out.clear_radars();
        } else if cond == 7
            && npc == 7642
            && ctx.has_all(&[(3209, 1), (3217, 1), (3218, 20), (3219, 20)])
        {
            out.h_step(
                HStepSpec::new(8)
                    .takes(vec![(3209, 1), (3217, 1), (3218, 20), (3219, 20)])
                    .gives(vec![(3220, 1)]),
            );
        } else if cond == 8 && npc == 7571 && ctx.has_one(3220) {
            out.h_step(
                HStepSpec::new(9)
                    .takes(vec![(3220, 1)])
                    .gives(vec![(3235, 1)]),
            );
        } else if cond == 10 && npc == 7571 && ctx.has_all(&[(3235, 1), (3236, 1)]) {
            out.h_step(
                HStepSpec::new(11)
                    .takes(vec![(3235, 1), (3236, 1)])
                    .gives(vec![(3237, 1)]),
            );
        } else if cond == 11 && npc == 7565 && ctx.has_one(3237) {
            out.h_step(
                HStepSpec::new(0)
                    .takes(held_quest_takes(ctx, Q220_QUEST_ITEMS))
                    .gives(vec![(3203, 1), (7562, 16)])
                    .completed(91457, 2500),
            );
            out.clear_spawns(None);
            out.clear_radars();
        } else {
            return SecondProfOutcome::none();
        }
        return out.with_retalk(npc);
    }
    SecondProfOutcome::none()
}

fn q220_on_kill(ctx: &SecondProfContext, rng: &mut impl FnMut() -> f64) -> SecondProfOutcome {
    let cond = ctx.cond();
    let id = ctx.target_npc_id;
    if cond == 9 && ctx.has_one(3235) && !ctx.has_one(3236) {
        let mut out = SecondProfOutcome::none();
        if id == 778 || id == 779 {
            if ctx.get_non_empty("encounter").is_none() {
                out.h_step(HStepSpec::new(9).var("encounter", encode_coords(Q220_TANTOS)));
            }
            out.spawn(5086, Q220_TANTOS, 300_000);
        } else if id == 5086 && ctx.target_npc_owned {
            out.h_step(HStepSpec::new(10).gives(vec![(3236, 1)]));
            out.clear_spawns(Some(5086));
        }
        return out;
    }

    let mut item: Option<i32> = None;
    let mut limit: i64 = 0;
    let mut chance: i32 = 100;
    let mut takes: Vec<(i32, i64)> = Vec::new();
    let mut next = cond;
    let mut matched_chief: Option<&Q220Chief> = None;

    if cond == 1 && ctx.has_one(3204) {
        if let Some(&(_, drop_item)) = Q220_INITIAL.iter().find(|r| r.0 == id) {
            item = Some(drop_item);
            limit = 10;
            if Q220_FIRST_TROPHIES
                .iter()
                .all(|&(other, n)| other == drop_item || ctx.count(other) >= n)
            {
                next = 2;
            }
        }
    } else if cond == 4 && id == 234 && ctx.has_one(3233) {
        item = Some(3234);
        limit = 30;
        chance = 75;
    } else if cond == 4 && ctx.target_npc_owned {
        let Some(chief) = Q220_CHIEFS.iter().find(|r| {
            r.glove.is_some_and(|g| ctx.has_one(g)) && r.groups.iter().any(|g| g.npc == id)
        }) else {
            return SecondProfOutcome::none();
        };
        let Some(group) = chief.groups.iter().find(|g| g.npc == id) else {
            return SecondProfOutcome::none();
        };
        item = Some(group.item);
        limit = group.positions.len() as i64;
        if chief
            .trophies
            .iter()
            .all(|&(other, n)| other == group.item || ctx.count(other) >= n)
        {
            if let Some(glove) = chief.glove {
                takes.push((glove, 1));
                matched_chief = Some(chief);
            }
        }
    } else if cond == 6 && ctx.has_one(3217) {
        if let Some(&(_, drop_item, drop_chance)) = Q220_PUNISHMENT.iter().find(|r| r.0 == id) {
            item = Some(drop_item);
            chance = drop_chance;
            limit = 20;
            let other = if drop_item == 3218 { 3219 } else { 3218 };
            if ctx.count(other) >= 20 {
                next = 7;
            }
        }
    }

    let Some(item_id) = item else {
        return SecondProfOutcome::none();
    };
    let current = ctx.count(item_id);
    if current >= limit || rng() * 100.0 >= f64::from(chance) {
        return SecondProfOutcome::none();
    }
    let amount = quest_drop_amount(1, limit, current);
    if amount == 0 {
        return SecondProfOutcome::none();
    }
    let complete = current.saturating_add(amount) >= limit;
    let mut out = SecondProfOutcome::none();
    out.h_step(
        HStepSpec::new(if complete { next } else { cond })
            .takes(if complete { takes } else { Vec::new() })
            .gives(vec![(item_id, amount)]),
    );
    if complete {
        if let Some(chief) = matched_chief {
            for group in chief.groups {
                out.clear_spawns(Some(group.npc));
            }
        }
    }
    out
}

// =========================================================================
// Q225 — Test of the Searcher
// =========================================================================

const Q225_NAME: &str = "Test of the Searcher";
const Q225_START_NPCS: &[i32] = &[7690];
const Q225_NPCS: &[i32] = &[7690, 7291, 7728, 7729, 7420, 7730, 7627, 7628];
const Q225_KILL_NPCS: &[i32] = &[781, 5094, 5093, 555, 551, 144];
const Q225_QUEST_SPAWNS: &[i32] = &[5094, 7628];
const Q225_PERSONAL_NPCS: &[i32] = &[7628];
const Q225_ASSASSIN: [i32; 3] = [55841, 176464, -2993];
const Q225_CHEST: [i32; 3] = [10011, 157449, -2374];
const Q225_MAP: [i32; 3] = [10133, 157155, -2383];
const Q225_RADAR_POINTS: &[[i32; 3]] = &[Q225_ASSASSIN, Q225_CHEST, Q225_MAP];
const Q225_QUEST_ITEMS: &[i32] = &[
    2784, 2785, 2786, 2787, 2788, 2789, 2790, 2791, 2792, 2793, 2794, 2795, 2796, 2797, 2798, 2799,
    2800, 2801, 2802, 2803, 2804, 2805, 2806, 2807, 2808,
];

const Q225_HANDINS: &[Q217Handin] = &[
    Q217Handin { cond: 1, npc: 7291, next_cond: 2, takes: &[(2784, 1)], gives: &[(2785, 1)] },
    Q217Handin { cond: 2, npc: 7728, next_cond: 3, takes: &[(2785, 1)], gives: &[(2786, 1)] },
    Q217Handin {
        cond: 4,
        npc: 7728,
        next_cond: 5,
        takes: &[(2786, 1), (2787, 10)],
        gives: &[(2788, 1)],
    },
    Q217Handin {
        cond: 6,
        npc: 7728,
        next_cond: 7,
        takes: &[(2788, 1), (2789, 1)],
        gives: &[(2790, 1)],
    },
    Q217Handin {
        cond: 7,
        npc: 7291,
        next_cond: 8,
        takes: &[(2790, 1), (2791, 1)],
        gives: &[(2792, 1), (2793, 1), (2794, 1)],
    },
    Q217Handin { cond: 8, npc: 7729, next_cond: 9, takes: &[(2793, 1)], gives: &[(2795, 1)] },
    Q217Handin { cond: 9, npc: 7420, next_cond: 10, takes: &[(2795, 1)], gives: &[(2796, 1)] },
    Q217Handin {
        cond: 11,
        npc: 7420,
        next_cond: 12,
        takes: &[(2796, 1), (2797, 10)],
        gives: &[(2798, 1)],
    },
    Q217Handin { cond: 12, npc: 7729, next_cond: 13, takes: &[(2798, 1)], gives: &[(2799, 1)] },
    Q217Handin { cond: 13, npc: 7730, next_cond: 14, takes: &[(2799, 1)], gives: &[(2800, 1)] },
    Q217Handin {
        cond: 14,
        npc: 7730,
        next_cond: 18,
        takes: &[(2800, 1), (2792, 1), (2803, 1), (2804, 1)],
        gives: &[(2805, 1)],
    },
    Q217Handin { cond: 18, npc: 7627, next_cond: 20, takes: &[(2805, 1)], gives: &[(2806, 1)] },
    Q217Handin { cond: 20, npc: 7628, next_cond: 21, takes: &[(2806, 1)], gives: &[(2807, 20)] },
    Q217Handin {
        cond: 21,
        npc: 7291,
        next_cond: 22,
        takes: &[(2794, 1), (2805, 1), (2807, 20)],
        gives: &[(2808, 1)],
    },
    Q217Handin { cond: 22, npc: 7690, next_cond: 0, takes: &[(2808, 1)], gives: &[(2809, 1)] },
];

fn q225_eligible(ctx: &SecondProfContext) -> bool {
    matches!(ctx.class_id, 7 | 22 | 35 | 54) && ctx.level >= 39
}

fn q225_can_talk(ctx: &SecondProfContext) -> bool {
    if ctx.target_npc_id == 7628 {
        return ctx.is_started() && ctx.target_npc_owned;
    }
    ctx.is_started() || ctx.is_completed() || q225_eligible(ctx)
}

fn q225_on_talk(ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    if ctx.is_completed() {
        return SecondProfOutcome::html_only(h_page(
            Q225_NAME,
            "You have earned the Mark of Searcher.",
            "",
        ));
    }
    if !ctx.is_started() {
        return SecondProfOutcome::html_only(h_page(
            Q225_NAME,
            "Luther asks you to help Captain Alex in Floran investigate the Delu Lizardmen.",
            &link(225, "start", "Accept the test"),
        ));
    }
    let cond = ctx.cond();
    let row = Q225_HANDINS.iter().find(|r| r.cond == cond);
    let mut text = if let Some(r) = row {
        format!(
            "Visit {}.<br>{}",
            names.npc_name(r.npc),
            format_items_colon(ctx, names, r.takes)
        )
    } else if cond == 3 {
        format!(
            "Collect ten Delu Totems from Delu Lizardman Warriors and their Assassins: {}/10.",
            ctx.count(2787)
        )
    } else if cond == 5 {
        "Defeat Chief Kalkis in the Delu Lizardman camp.".to_owned()
    } else if cond == 10 {
        format!(
            "Collect ten Red Spore Dust from Trisalim: {}/10.",
            ctx.count(2797)
        )
    } else {
        String::new()
    };
    if cond == 14 {
        text.push_str(
            "<br>Find Solt's four map pieces on Road Scavengers and Makel's four pieces on Hangman Trees.",
        );
    }
    let mut actions = Vec::new();
    if let Some(r) = row {
        if ctx.target_npc_id == r.npc && ctx.has_all(r.takes) {
            actions.push(link(225, "handin", "Speak and continue the search"));
        }
    }
    if cond == 20 && ctx.target_npc_id == 7627 {
        actions.push(link(225, "recover", "Locate the Strong Wooden Chest again"));
    }
    SecondProfOutcome::html_only(h_page(Q225_NAME, &text, &actions.join("<br>")))
}

fn q225_on_event(ctx: &SecondProfContext, event: &str) -> SecondProfOutcome {
    let talk_id = ctx.active_npc_talk_id;
    let mut out = SecondProfOutcome::none();
    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || !q225_eligible(ctx) {
            return SecondProfOutcome::none();
        }
        out.h_step(HStepSpec::new(1).gives(vec![(2784, 1)]));
        return out.with_retalk(talk_id);
    }
    if !ctx.is_started() {
        return SecondProfOutcome::none();
    }
    let cond = ctx.cond();
    if event == "recover" && cond == 20 && ctx.has_one(2806) {
        out.spawn(7628, Q225_CHEST, 300_000);
        return out.with_retalk(talk_id);
    }
    if event == "handin" {
        let Some(row) = Q225_HANDINS.iter().find(|r| r.cond == cond && r.npc == talk_id) else {
            return SecondProfOutcome::none();
        };
        if !ctx.has_all(row.takes) {
            return SecondProfOutcome::none();
        }
        let takes = if cond == 18 {
            Vec::new()
        } else if cond == 22 {
            held_quest_takes(ctx, Q225_QUEST_ITEMS)
        } else {
            row.takes.to_vec()
        };
        let mut spec = HStepSpec::new(row.next_cond)
            .takes(takes)
            .gives(row.gives.to_vec());
        if cond == 13 {
            spec = spec.var("soltsMap", "1").var("makelsMap", "1");
        }
        if cond == 22 {
            spec = spec.completed(37831, 18750);
        }
        out.h_step(spec);
        if cond == 14 {
            out.add_radar(Q225_MAP);
        }
        if cond == 18 {
            out.spawn(7628, Q225_CHEST, 300_000);
        }
        if cond == 20 {
            out.clear_spawns(Some(7628));
        }
        if cond == 21 || cond == 22 {
            out.clear_spawns(None);
            out.clear_radars();
        }
        return out.with_retalk(talk_id);
    }
    SecondProfOutcome::none()
}

fn q225_on_kill(ctx: &SecondProfContext, rng: &mut impl FnMut() -> f64) -> SecondProfOutcome {
    let cond = ctx.cond();
    let id = ctx.target_npc_id;
    if cond == 3
        && (id == 781 || id == 5094)
        && ctx.has_one(2786)
        && (id != 5094 || ctx.target_npc_owned)
    {
        let current = ctx.count(2787);
        let amount = quest_drop_amount(1, 10, current);
        if amount == 0 {
            return SecondProfOutcome::none();
        }
        let done = current.saturating_add(amount) == 10;
        let mut out = SecondProfOutcome::none();
        out.h_step(HStepSpec::new(if done { 4 } else { 3 }).gives(vec![(2787, amount)]));
        if done {
            out.clear_spawns(Some(5094));
        } else if id == 781 && rng() < 0.3 {
            out.spawn(5094, Q225_ASSASSIN, 300_000);
        }
        return out;
    }
    if cond == 5 && id == 5093 && ctx.has_one(2788) {
        let mut out = SecondProfOutcome::none();
        out.h_step(HStepSpec::new(6).gives(vec![(2789, 1), (2791, 1)]));
        return out;
    }
    if cond == 10 && id == 555 && ctx.has_one(2796) {
        let current = ctx.count(2797);
        let amount = quest_drop_amount(1, 10, current);
        if amount > 0 {
            let next = if current.saturating_add(amount) == 10 { 11 } else { 10 };
            let mut out = SecondProfOutcome::none();
            out.h_step(HStepSpec::new(next).gives(vec![(2797, amount)]));
            return out;
        }
    } else if cond == 14 && (id == 551 || id == 144) && rng() < 0.5 {
        let (key, item, map) = if id == 551 {
            ("soltsMap", 2801, 2803)
        } else {
            ("makelsMap", 2802, 2804)
        };
        if ctx.get_int(key) != 1 {
            return SecondProfOutcome::none();
        }
        let count = ctx.count(item);
        let mut out = SecondProfOutcome::none();
        let spec = if count == 3 {
            HStepSpec::new(cond)
                .takes(vec![(item, count)])
                .gives(vec![(map, 1)])
                .var(key, "2")
        } else {
            HStepSpec::new(cond).gives(vec![(item, 1)])
        };
        out.h_step(spec);
        return out;
    }
    SecondProfOutcome::none()
}

// =========================================================================
// Q229 — Test of Witchcraft
// =========================================================================

const Q229_NAME: &str = "Test of Witchcraft";
const Q229_START_NPCS: &[i32] = &[7630];
const Q229_NPCS: &[i32] = &[7063, 7098, 7110, 7188, 7314, 7417, 7435, 7476, 7630, 7631, 7632, 7633];
const Q229_RECOVER_NPCS: &[i32] = &[7630, 7633];
const Q229_SWORD: i32 = 3029;
const Q229_DRE: i32 = 5101;
const Q229_FIRST: [i32; 3] = [70381, 109638, -3726];
const Q229_FINAL: [i32; 3] = [14027, 169896, -3646];
const Q229_RADAR_POINTS: &[[i32; 3]] = &[Q229_FIRST, Q229_FINAL];
const Q229_QUEST_SPAWNS: &[i32] = &[Q229_DRE];
const Q229_EQUIPPED_ITEMS: &[i32] = &[Q229_SWORD];
const Q229_KILL_NPCS: &[i32] = &[
    557, 565, 577, 578, 579, 580, 581, 582, 5099, 5100, Q229_DRE, 601, 602,
];
const Q229_QUEST_ITEMS: &[i32] = &[
    Q229_SWORD, 3308, 3309, 3310, 3311, 3312, 3313, 3314, 3315, 3316, 3317, 3318, 3319, 3320, 3321,
    3322, 3323, 3324, 3325, 3326, 3327, 3328, 3329, 3330, 3331, 3332, 3333, 3334, 3335,
];
const Q229_DROPS: &[(i32, i32, i32)] = &[
    (557, 3311, 100),
    (565, 3313, 80),
    (577, 3312, 50),
    (578, 3312, 50),
    (579, 3312, 60),
    (580, 3312, 60),
    (581, 3312, 70),
    (582, 3312, 70),
];

struct Q229Row {
    npc: i32,
    next_cond: i32,
    takes: Vec<(i32, i64)>,
    gives: Vec<(i32, i64)>,
    var: Option<(&'static str, &'static str)>,
}

fn q229_rows(ctx: &SecondProfContext) -> Vec<Q229Row> {
    let cond = ctx.cond();
    let mut out = Vec::new();
    if cond == 1 {
        out.push(Q229Row {
            npc: 7098,
            next_cond: 2,
            takes: vec![(3308, 1)],
            gives: vec![(3309, 1)],
            var: None,
        });
    }
    if cond == 2 {
        if !ctx.has_one(3317) {
            if !ctx.has_one(3310) {
                out.push(Q229Row {
                    npc: 7110,
                    next_cond: 2,
                    takes: Vec::new(),
                    gives: vec![(3310, 1)],
                    var: None,
                });
            } else {
                out.push(Q229Row {
                    npc: 7110,
                    next_cond: 2,
                    takes: vec![(3310, 1), (3311, 20), (3312, 20), (3313, 20)],
                    gives: vec![(3317, 1)],
                    var: None,
                });
            }
        }
        if !ctx.has_one(3318) {
            out.push(Q229Row {
                npc: 7476,
                next_cond: 2,
                takes: Vec::new(),
                gives: vec![(3318, 1)],
                var: None,
            });
        }
        if !ctx.has_one(3319) && !ctx.has_one(3314) {
            out.push(Q229Row {
                npc: 7063,
                next_cond: 2,
                takes: Vec::new(),
                gives: vec![(3314, 1)],
                var: None,
            });
        }
        if ctx.get_int("nestle") == 0 {
            out.push(Q229Row {
                npc: 7314,
                next_cond: 2,
                takes: Vec::new(),
                gives: vec![(3315, 1)],
                var: Some(("nestle", "1")),
            });
        }
        if ctx.has_one(3315) {
            out.push(Q229Row {
                npc: 7435,
                next_cond: 2,
                takes: vec![(3315, 1)],
                gives: vec![(3316, 1)],
                var: Some(("leopold", "1")),
            });
        }
        out.push(Q229Row {
            npc: 7630,
            next_cond: 3,
            takes: vec![
                (3309, 1),
                (3317, 1),
                (3318, 1),
                (3319, 1),
                (3320, 1),
                (3321, 1),
                (3322, 1),
            ],
            gives: vec![(3323, 1)],
            var: None,
        });
    }
    if cond == 4 {
        out.push(Q229Row {
            npc: 7630,
            next_cond: 5,
            takes: vec![(3323, 1)],
            gives: vec![(3324, 1), (3325, 1), (3326, 1)],
            var: None,
        });
    }
    if cond == 5 {
        if ctx.has_one(3326) {
            out.push(Q229Row {
                npc: 7110,
                next_cond: 5,
                takes: vec![(3326, 1)],
                gives: vec![(3331, 1), (3332, 1)],
                var: None,
            });
        }
        if ctx.has_one(3325) {
            out.push(Q229Row {
                npc: 7417,
                next_cond: 5,
                takes: vec![(3325, 1)],
                gives: vec![(3327, 1)],
                var: None,
            });
        }
        if ctx.has_one(3327) {
            out.push(Q229Row {
                npc: 7188,
                next_cond: 5,
                takes: vec![(3327, 1)],
                gives: vec![(3328, 1)],
                var: None,
            });
        }
        if ctx.has_one(3328) {
            out.push(Q229Row {
                npc: 7188,
                next_cond: 5,
                takes: vec![(3328, 1), (3329, 20)],
                gives: vec![(3330, 1)],
                var: None,
            });
        }
        if ctx.has_one(3330) {
            out.push(Q229Row {
                npc: 7417,
                next_cond: 5,
                takes: vec![(3330, 1)],
                gives: vec![(Q229_SWORD, 1)],
                var: None,
            });
        }
        if ctx.has_all(&[(Q229_SWORD, 1), (3331, 1), (3332, 1), (3324, 1)]) {
            out.push(Q229Row {
                npc: 7633,
                next_cond: 6,
                takes: Vec::new(),
                gives: vec![(3335, 1)],
                var: None,
            });
        }
    }
    if cond == 7 {
        out.push(Q229Row {
            npc: 7630,
            next_cond: 0,
            takes: vec![(3334, 1), (3333, 1), (Q229_SWORD, 1), (3331, 1), (3324, 1)],
            gives: vec![(3307, 1)],
            var: None,
        });
    }
    out
}

fn q229_eligible(ctx: &SecondProfContext) -> bool {
    ctx.level >= 38 && matches!(ctx.class_id, 11 | 4 | 32)
}

fn q229_client_condition(ctx: &SecondProfContext) -> i32 {
    let cond = ctx.cond();
    if cond == 5 {
        return if ctx.has_all(&[(Q229_SWORD, 1), (3331, 1), (3332, 1)]) {
            8
        } else {
            6
        };
    }
    match cond {
        1 => 1,
        2 => 2,
        3 => 4,
        4 => 5,
        6 => 9,
        7 => 10,
        _ => cond,
    }
}

fn q229_can_talk(ctx: &SecondProfContext) -> bool {
    ctx.is_started() || ctx.is_completed() || (ctx.target_npc_id == 7630 && q229_eligible(ctx))
}

fn q229_on_talk(ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    if ctx.is_completed() {
        return SecondProfOutcome::html_only(h_page(
            Q229_NAME,
            "You have earned the Mark of Witchcraft.",
            "",
        ));
    }
    if !ctx.is_started() {
        return SecondProfOutcome::html_only(h_page(
            Q229_NAME,
            "Orim near Death Pass asks you to identify a mysterious box. Begin with Alexandria in Giran.",
            &link(229, "start", "Accept the test"),
        ));
    }
    let cond = ctx.cond();
    let npc_id = ctx.target_npc_id;
    let options = q229_rows(ctx);
    let mut actions = Vec::new();
    if options
        .iter()
        .any(|r| r.npc == npc_id && ctx.has_all(&r.takes))
    {
        actions.push(link(229, "handin", "Speak and continue the test"));
    }
    if (cond == 3 || cond == 6) && npc_id == (if cond == 3 { 7630 } else { 7633 }) {
        actions.push(link(229, "recover", "Locate Dre Vanul again"));
    }
    let text = match cond {
        2 => "Gather the six gems. Iker needs twenty Dire Wyrm Fangs, Leto Lizardman Charms and Enchanted Golem Hearts. Visit Kaira, Lara and Nestle. Lara's missing buyer became a Nameless Revenant in the Execution Grounds; Roderik and Endrigo can explain his fate. Follow Nestle's trail through Leopold and recover three gems from the Skeletal Mercenaries near the Wasteland.".to_owned(),
        3 => "Defeat the first Dre Vanul, then return to Orim.".to_owned(),
        5 => "Obtain the soultrap from Iker and the Sword of Binding through Klaus Vasper and Vadin. Vadin needs twenty Tamlin Orc Amulets. Carry both tools to Fisherman Evert.".to_owned(),
        6 => "Wield the Sword of Binding when defeating Dre Vanul. Evert can recover the encounter if you used another weapon.".to_owned(),
        _ => options
            .iter()
            .map(|r| format!("Visit {}.", names.npc_name(r.npc)))
            .collect::<Vec<_>>()
            .join("<br>"),
    };
    let hint = if cond == 2 && (npc_id == 7631 || npc_id == 7632) {
        "<br>Ismell entered the Execution Grounds and never returned. Search among the Nameless Revenants for Lara's gem."
    } else {
        ""
    };
    let reqs = options
        .iter()
        .flat_map(|r| {
            r.takes
                .iter()
                .map(|&(i, n)| format!("{}: {}/{}", names.item_name(i), ctx.count(i), n))
        })
        .collect::<Vec<_>>()
        .join("<br>");
    let body = format!("{text}{hint}<br>{reqs}");
    SecondProfOutcome::html_only(h_page(Q229_NAME, &body, &actions.join("<br>")))
}

fn q229_on_event(ctx: &SecondProfContext, event: &str) -> SecondProfOutcome {
    let id = ctx.active_npc_talk_id;
    let cond = ctx.cond();
    let mut out = SecondProfOutcome::none();
    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || !q229_eligible(ctx) {
            return SecondProfOutcome::none();
        }
        out.h_step(HStepSpec::new(1).gives(vec![(3308, 1)]));
        return out.with_retalk(id);
    }
    if event == "recover"
        && ctx.is_started()
        && (cond == 3 || cond == 6)
        && id == (if cond == 3 { 7630 } else { 7633 })
    {
        if let Some(coords) = ctx.get("encounter").and_then(parse_coords) {
            out.spawn(Q229_DRE, coords, 0);
        }
        return out.with_retalk(id);
    }
    if event == "handin" && ctx.is_started() {
        let Some(row) = q229_rows(ctx)
            .into_iter()
            .find(|r| r.npc == id && ctx.has_all(&r.takes))
        else {
            return SecondProfOutcome::none();
        };
        let finish = row.next_cond == 0;
        let encounter = if row.next_cond == 3 {
            Some(Q229_FIRST)
        } else if row.next_cond == 6 {
            Some(Q229_FINAL)
        } else {
            None
        };
        let takes = if finish {
            held_quest_takes(ctx, Q229_QUEST_ITEMS)
        } else {
            row.takes
        };
        let mut spec = HStepSpec::new(row.next_cond).takes(takes).gives(row.gives);
        if let Some((k, v)) = row.var {
            spec = spec.var(k, v);
        }
        if let Some(enc) = encounter {
            spec = spec.var("encounter", encode_coords(enc));
        }
        if finish {
            spec = spec.completed(139796, 40000);
        }
        out.h_step(spec);
        if let Some(enc) = encounter {
            out.spawn(Q229_DRE, enc, 0);
        }
        if finish {
            out.clear_spawns(None);
            out.clear_radars();
        }
        return out.with_retalk(id);
    }
    SecondProfOutcome::none()
}

fn q229_on_kill(ctx: &SecondProfContext, rng: &mut impl FnMut() -> f64) -> SecondProfOutcome {
    let cond = ctx.cond();
    let id = ctx.target_npc_id;
    if cond == 2 {
        let mut out = SecondProfOutcome::none();
        if let Some(&(_, item, chance)) = Q229_DROPS.iter().find(|r| r.0 == id) {
            if ctx.has_one(3310) && ctx.count(item) < 20 && rng_int(100, rng()) < chance {
                out.h_step(HStepSpec::new(cond).gives(vec![(item, 1)]));
            }
        }
        if id == 5099 && ctx.has_one(3314) && !ctx.has_one(3319) {
            out.h_step(
                HStepSpec::new(cond)
                    .takes(vec![(3314, 1)])
                    .gives(vec![(3319, 1)]),
            );
        }
        if id == 5100 && ctx.get_int("leopold") != 0 {
            if let Some(&gem) = [3320, 3321, 3322].iter().find(|&&i| !ctx.has_one(i)) {
                let takes = if ctx.has_one(3316) {
                    vec![(3316, 1)]
                } else {
                    Vec::new()
                };
                out.h_step(HStepSpec::new(cond).takes(takes).gives(vec![(gem, 1)]));
            }
        }
        return out;
    }
    if (cond == 3 || cond == 6) && id == Q229_DRE && ctx.target_npc_owned {
        let mut out = SecondProfOutcome::none();
        if cond == 3 {
            out.h_step(HStepSpec::new(4));
        } else if ctx.has_all(&[(3335, 1), (3332, 1)]) && ctx.equipped_weapon_id == Q229_SWORD {
            out.h_step(
                HStepSpec::new(7)
                    .takes(vec![(3335, 1), (3332, 1)])
                    .gives(vec![(3334, 1), (3333, 1)]),
            );
        }
        out.clear_spawns(None);
        return out;
    }
    if cond == 5
        && ctx.has_one(3328)
        && (id == 601 || id == 602)
        && ctx.count(3329) < 20
        && rng_int(100, rng()) < (if id == 601 { 50 } else { 55 })
    {
        let mut out = SecondProfOutcome::none();
        out.h_step(HStepSpec::new(cond).gives(vec![(3329, 1)]));
        return out;
    }
    SecondProfOutcome::none()
}

// =========================================================================
// Q232 — Test of the Lord
// =========================================================================

const Q232_NAME: &str = "Test of the Lord";
const Q232_START_NPCS: &[i32] = &[7565];
const Q232_NPCS: &[i32] = &[7510, 7515, 7558, 7564, 7565, 7566, 7567, 7568, 7641, 7642, 7643, 7649];
const Q232_KILL_NPCS: &[i32] = &[233, 269, 270, 583, 584, 585, 586, 587, 588, 564, 778, 779];
const Q232_QUEST_SPAWNS: &[i32] = &[7643];
const Q232_PERSONAL_NPCS: &[i32] = &[7643];
const Q232_FIRST_ORC: [i32; 3] = [21036, -107690, -3038];
const Q232_RADAR_POINTS: &[[i32; 3]] = &[Q232_FIRST_ORC];
const Q232_EXTRA_NAME_ITEMS: &[i32] = &[ADENA_ITEM_ID, 1341];
const Q232_QUEST_ITEMS: &[i32] = &[
    3391, 3392, 3393, 3394, 3395, 3396, 3397, 3398, 3399, 3400, 3401, 3402, 3403, 3404, 3405, 3406,
    3407, 3408, 3409, 3410, 3411, 3412, 3413, 3414, 3415, 3416,
];
const Q232_BRANCHES: &[&str] = &[
    "atubaStat",
    "nerugaStat",
    "urutuStat",
    "urutuDrop",
    "dudaStat",
    "gandiStat",
    "markantusStat",
];
const Q232_PROOFS: &[(i32, i64)] = &[
    (3391, 1),
    (3400, 1),
    (3404, 1),
    (3406, 1),
    (3409, 1),
    (3411, 1),
];

struct Q232Step {
    branch: &'static str,
    stage: i32,
    npc: i32,
    next_stage: i32,
    takes: &'static [(i32, i64)],
    gives: &'static [(i32, i64)],
}

const Q232_STEPS: &[Q232Step] = &[
    Q232Step { branch: "atubaStat", stage: 0, npc: 7566, next_stage: 1, takes: &[], gives: &[(3392, 1)] },
    Q232Step { branch: "atubaStat", stage: 1, npc: 7515, next_stage: 2, takes: &[], gives: &[(3397, 1)] },
    Q232Step {
        branch: "atubaStat",
        stage: 3,
        npc: 7515,
        next_stage: 4,
        takes: &[(3397, 1), (3398, 20)],
        gives: &[(3399, 1)],
    },
    Q232Step {
        branch: "atubaStat",
        stage: 4,
        npc: 7566,
        next_stage: 5,
        takes: &[(3392, 1), (3399, 1)],
        gives: &[(3400, 1)],
    },
    Q232Step { branch: "nerugaStat", stage: 0, npc: 7567, next_stage: 1, takes: &[], gives: &[(3393, 1)] },
    Q232Step {
        branch: "nerugaStat",
        stage: 1,
        npc: 7558,
        next_stage: 2,
        takes: &[(ADENA_ITEM_ID, 1000)],
        gives: &[(3405, 1)],
    },
    Q232Step {
        branch: "nerugaStat",
        stage: 2,
        npc: 7567,
        next_stage: 3,
        takes: &[(3393, 1), (3405, 1), (1341, 1000)],
        gives: &[(3406, 1)],
    },
    Q232Step { branch: "urutuStat", stage: 0, npc: 7568, next_stage: 1, takes: &[], gives: &[(3394, 1)] },
    Q232Step { branch: "urutuStat", stage: 1, npc: 7564, next_stage: 2, takes: &[], gives: &[(3401, 1)] },
    Q232Step {
        branch: "urutuStat",
        stage: 2,
        npc: 7510,
        next_stage: 3,
        takes: &[(3401, 1)],
        gives: &[(3402, 1)],
    },
    Q232Step {
        branch: "urutuStat",
        stage: 3,
        npc: 7568,
        next_stage: 4,
        takes: &[(3394, 1), (3402, 1), (3403, 10)],
        gives: &[(3404, 1)],
    },
    Q232Step { branch: "dudaStat", stage: 0, npc: 7641, next_stage: 1, takes: &[], gives: &[(3395, 1)] },
    Q232Step {
        branch: "dudaStat",
        stage: 3,
        npc: 7641,
        next_stage: 4,
        takes: &[(3395, 1), (3407, 10), (3408, 10)],
        gives: &[(3409, 1)],
    },
    Q232Step { branch: "gandiStat", stage: 0, npc: 7642, next_stage: 1, takes: &[], gives: &[(3396, 1)] },
    Q232Step {
        branch: "gandiStat",
        stage: 2,
        npc: 7642,
        next_stage: 3,
        takes: &[(3396, 1), (3410, 20)],
        gives: &[(3411, 1)],
    },
];

struct Q232Drop {
    npc: i32,
    branch: &'static str,
    stage: i32,
    next_stage: i32,
    chance: i32,
    limit: i64,
    item: i32,
}

const Q232_DROPS: &[Q232Drop] = &[
    Q232Drop { npc: 269, branch: "atubaStat", stage: 2, next_stage: 3, chance: 40, limit: 20, item: 3398 },
    Q232Drop { npc: 270, branch: "atubaStat", stage: 2, next_stage: 3, chance: 50, limit: 20, item: 3398 },
    Q232Drop { npc: 583, branch: "urutuDrop", stage: 0, next_stage: 1, chance: 50, limit: 10, item: 3403 },
    Q232Drop { npc: 584, branch: "urutuDrop", stage: 0, next_stage: 1, chance: 55, limit: 10, item: 3403 },
    Q232Drop { npc: 585, branch: "urutuDrop", stage: 0, next_stage: 1, chance: 60, limit: 10, item: 3403 },
    Q232Drop { npc: 586, branch: "urutuDrop", stage: 0, next_stage: 1, chance: 65, limit: 10, item: 3403 },
    Q232Drop { npc: 587, branch: "urutuDrop", stage: 0, next_stage: 1, chance: 70, limit: 10, item: 3403 },
    Q232Drop { npc: 588, branch: "urutuDrop", stage: 0, next_stage: 1, chance: 75, limit: 10, item: 3403 },
    Q232Drop { npc: 564, branch: "gandiStat", stage: 1, next_stage: 2, chance: 90, limit: 20, item: 3410 },
    Q232Drop { npc: 778, branch: "markantusStat", stage: 1, next_stage: 1, chance: 100, limit: 1, item: 3414 },
    Q232Drop { npc: 779, branch: "markantusStat", stage: 1, next_stage: 1, chance: 100, limit: 1, item: 3415 },
];

fn q232_eligible(ctx: &SecondProfContext) -> bool {
    ctx.race == 3 && ctx.class_id == 50 && ctx.level >= 39
}

fn q232_ready(ctx: &SecondProfContext) -> bool {
    ctx.has_all(Q232_PROOFS)
        && [
            ("atubaStat", 5),
            ("nerugaStat", 3),
            ("urutuStat", 4),
            ("dudaStat", 4),
            ("gandiStat", 3),
        ]
        .iter()
        .all(|&(v, n)| ctx.get_int(v) == n)
}

fn q232_can_talk(ctx: &SecondProfContext) -> bool {
    if ctx.target_npc_id == 7643 {
        return ctx.is_started()
            && ctx.get_int("phase") == 2
            && ctx.get_int("markantusStat") >= 3
            && ctx.target_npc_owned;
    }
    ctx.is_started() || ctx.is_completed() || q232_eligible(ctx)
}

fn q232_on_talk(ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    if ctx.is_completed() {
        return SecondProfOutcome::html_only(h_page(
            Q232_NAME,
            "You have earned the Mark of Lord.",
            "",
        ));
    }
    if !ctx.is_started() {
        return SecondProfOutcome::html_only(h_page(
            Q232_NAME,
            "Flame Lord Kakai requires approval from five tribes before sending you to Martankus.",
            &link(232, "start", "Accept the test"),
        ));
    }
    let id = ctx.target_npc_id;
    let phase = ctx.get_int("phase");
    let mut actions = Vec::new();
    let mut text;
    if phase == 1 {
        let row = Q232_STEPS
            .iter()
            .find(|r| r.npc == id && ctx.get_int(r.branch) == r.stage);
        let proofs = format_items_colon(ctx, names, Q232_PROOFS.get(1..).unwrap_or(&[]));
        text = format!(
            "Seek Varkees, Tantus, Hatos, Takuna and Chianta. Each tribe has its own trial.<br>{proofs}"
        );
        if let Some(r) = row {
            text.push_str("<br>Bring:<br>");
            if r.takes.is_empty() {
                text.push_str("Speak to receive your instructions.");
            } else {
                text.push_str(&format_items_colon(ctx, names, r.takes));
            }
            if ctx.has_all(r.takes) {
                actions.push(link(232, "handin", "Speak and continue this tribe's trial"));
            }
        }
        if ctx.get_int("atubaStat") == 2 {
            text.push_str(&format!(
                "<br>Manakia: hunt {} and {} for 20 Breka Orc Fangs ({}/20).",
                names.npc_name(269),
                names.npc_name(270),
                ctx.count(3398)
            ));
        }
        if ctx.get_int("urutuDrop") == 0 {
            text.push_str(&format!(
                "<br>Hatos: hunt Timak Orcs for ten skulls ({}/10).",
                ctx.count(3403)
            ));
        }
        if ctx.get_int("dudaStat") == 1 {
            text.push_str(&format!(
                "<br>Takuna: hunt Marsh Spiders; collect ten feet, then ten feelers ({}/10 feet; {}/10 feelers).",
                ctx.count(3408),
                ctx.count(3407)
            ));
        }
        if ctx.get_int("gandiStat") == 1 {
            text.push_str(&format!(
                "<br>Chianta: hunt {} for twenty corneas ({}/20).",
                names.npc_name(564),
                ctx.count(3410)
            ));
        }
        if id == 7565 && q232_ready(ctx) {
            actions.push(link(232, "handin", "Bring the five tribal proofs to Kakai"));
        }
    } else {
        let stage = ctx.get_int("markantusStat");
        text = if stage == 0 {
            "Take the Bear Fang Necklace to Martankus in the Cave of Trials.".to_owned()
        } else if stage < 3 {
            format!(
                "Hunt Ragna Orc Overlords and Seers on the Immortal Plateau, then return to Martankus.<br>Ragna Orc Head: {}/1<br>Ragna Chief Notice: {}/1",
                ctx.count(3414),
                ctx.count(3415)
            )
        } else {
            "You may hear the First Orc's story from Martankus, then return to Kakai with the Immortal Flame.".to_owned()
        };
        if id == 7649 && (stage == 0 || stage == 2) {
            actions.push(link(232, "handin", "Speak with Martankus"));
        }
        if id == 7649 && stage >= 3 {
            actions.push(link(232, "summon", "Summon or locate the First Orc"));
        }
        if id == 7643 && ctx.target_npc_owned {
            actions.push(link(232, "story", "Hear the First Orc's story"));
        }
        if id == 7565 && stage >= 3 && ctx.has_one(3416) {
            actions.push(link(232, "handin", "Receive the Mark of Lord"));
        }
    }
    SecondProfOutcome::html_only(h_page(Q232_NAME, &text, &actions.join("<br>")))
}

fn q232_on_event(ctx: &SecondProfContext, event: &str) -> SecondProfOutcome {
    let id = ctx.active_npc_talk_id;
    let phase = ctx.get_int("phase");
    let mut out = SecondProfOutcome::none();
    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || !q232_eligible(ctx) {
            return SecondProfOutcome::none();
        }
        let mut spec = HStepSpec::new(1).gives(vec![(3391, 1)]).var("phase", "1");
        for branch in Q232_BRANCHES {
            spec = spec.var(branch, "0");
        }
        out.h_step(spec);
        return out.with_retalk(id);
    }
    if !ctx.is_started() {
        return SecondProfOutcome::none();
    }
    if event == "handin" && phase == 1 {
        if id == 7565 && q232_ready(ctx) {
            out.h_step(
                HStepSpec::new(1)
                    .takes(Q232_PROOFS.to_vec())
                    .gives(vec![(3412, 1)])
                    .var("phase", "2"),
            );
        } else {
            let Some(row) = Q232_STEPS
                .iter()
                .find(|r| r.npc == id && ctx.get_int(r.branch) == r.stage)
            else {
                return SecondProfOutcome::none();
            };
            if !ctx.has_all(row.takes) {
                return SecondProfOutcome::none();
            }
            out.h_step(
                HStepSpec::new(1)
                    .takes(row.takes.to_vec())
                    .gives(row.gives.to_vec())
                    .var(row.branch, row.next_stage.to_string()),
            );
        }
        return out.with_retalk(id);
    }
    if phase == 2 && event == "handin" {
        let stage = ctx.get_int("markantusStat");
        if id == 7649 && stage == 0 && ctx.has_one(3412) {
            out.h_step(
                HStepSpec::new(1)
                    .takes(vec![(3412, 1)])
                    .gives(vec![(3413, 1)])
                    .var("markantusStat", "1"),
            );
        } else if id == 7649 && stage == 2 && ctx.has_all(&[(3413, 1), (3414, 1), (3415, 1)]) {
            out.h_step(
                HStepSpec::new(1)
                    .takes(vec![(3413, 1), (3414, 1), (3415, 1)])
                    .gives(vec![(3416, 1)])
                    .var("markantusStat", "3"),
            );
        } else if id == 7565 && stage >= 3 && ctx.has_one(3416) {
            out.h_step(
                HStepSpec::new(0)
                    .takes(held_quest_takes(ctx, Q232_QUEST_ITEMS))
                    .gives(vec![(3390, 1)])
                    .completed(92955, 16250),
            );
            out.clear_spawns(None);
            out.clear_radars();
        } else {
            return SecondProfOutcome::none();
        }
        return out.with_retalk(id);
    }
    if event == "summon" && phase == 2 && ctx.get_int("markantusStat") >= 3 && ctx.has_one(3416) {
        if ctx.get_int("markantusStat") == 3 {
            out.h_step(HStepSpec::new(1).var("markantusStat", "4"));
        }
        out.spawn(7643, Q232_FIRST_ORC, 0);
        return out.with_retalk(id);
    }
    if (event == "story" || event == "legacy")
        && phase == 2
        && ctx.get_int("markantusStat") >= 3
    {
        let text = if event == "story" {
            "The First Orc was forged from the eternal flame and sent to earth by Paagrio. The jealous gods destroyed his body, but his spirit protects his descendants."
        } else {
            "Return to Flame Lord Kakai with the Immortal Flame."
        };
        let action = if event == "story" {
            link(232, "legacy", "Hear his legacy")
        } else {
            String::new()
        };
        return SecondProfOutcome::html_only(h_page(Q232_NAME, text, &action));
    }
    SecondProfOutcome::none()
}

fn q232_on_kill(ctx: &SecondProfContext, rng: &mut impl FnMut() -> f64) -> SecondProfOutcome {
    let id = ctx.target_npc_id;
    let phase = ctx.get_int("phase");
    if phase == 1 && id == 233 && ctx.get_int("dudaStat") == 1 && ctx.has_one(3395) {
        let item = if ctx.count(3408) < 10 { 3408 } else { 3407 };
        let current = ctx.count(item);
        if current >= 10 {
            return SecondProfOutcome::none();
        }
        let mut spec = HStepSpec::new(1).gives(vec![(item, 1)]);
        if item == 3407 && current == 9 {
            spec = spec.var("dudaStat", "3");
        }
        let mut out = SecondProfOutcome::none();
        out.h_step(spec);
        return out;
    }
    let Some(row) = Q232_DROPS.iter().find(|r| r.npc == id) else {
        return SecondProfOutcome::none();
    };
    let current = ctx.count(row.item);
    if (phase == 2) != (row.branch == "markantusStat")
        || ctx.get_int(row.branch) != row.stage
        || current >= row.limit
        || rng_int(100, rng()) >= row.chance
    {
        return SecondProfOutcome::none();
    }
    if row.branch == "atubaStat" && !ctx.has_one(3397) {
        return SecondProfOutcome::none();
    }
    if row.branch == "gandiStat" && !ctx.has_one(3396) {
        return SecondProfOutcome::none();
    }
    if row.branch == "markantusStat" && !ctx.has_one(3413) {
        return SecondProfOutcome::none();
    }
    let complete = current.saturating_add(1) == row.limit;
    let other = if row.item == 3414 { 3415 } else { 3414 };
    let next = if row.branch == "markantusStat" && ctx.has_one(other) {
        2
    } else {
        row.next_stage
    };
    let mut spec = HStepSpec::new(1).gives(vec![(row.item, 1)]);
    if complete {
        spec = spec.var(row.branch, next.to_string());
    }
    let mut out = SecondProfOutcome::none();
    out.h_step(spec);
    out
}

// =========================================================================
// Public dispatch API
// =========================================================================

pub fn meta(id: i32) -> Option<SecondProfMeta> {
    match id {
        217 => Some(SecondProfMeta {
            id: 217,
            name: Q217_NAME,
            npcs: Q217_NPCS,
            start_npcs: Q217_START_NPCS,
            kill_npcs: Q217_KILL_NPCS,
            quest_items: Q217_QUEST_ITEMS,
            quest_spawns: Q217_QUEST_SPAWNS,
            personal_npcs: &[],
            exclusive_spawns: &[],
            equipped_quest_items: &[],
            quest_recipes: &[],
            attack_npcs: &[],
            skill_npcs: &[],
            radar_points: Q217_RADAR_POINTS,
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
        }),
        219 => Some(SecondProfMeta {
            id: 219,
            name: Q219_NAME,
            npcs: Q219_NPCS,
            start_npcs: Q219_START_NPCS,
            kill_npcs: Q219_KILL_NPCS,
            quest_items: Q219_QUEST_ITEMS,
            quest_spawns: Q219_QUEST_SPAWNS,
            personal_npcs: Q219_PERSONAL_NPCS,
            exclusive_spawns: &[],
            equipped_quest_items: &[],
            quest_recipes: &[],
            attack_npcs: &[],
            skill_npcs: &[],
            radar_points: Q219_RADAR_POINTS,
            extra_name_item_ids: &[],
            extra_name_npc_ids: &[],
            has_client_condition: true,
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
        }),
        220 => Some(SecondProfMeta {
            id: 220,
            name: Q220_NAME,
            npcs: Q220_NPCS,
            start_npcs: Q220_START_NPCS,
            kill_npcs: Q220_KILL_NPCS,
            quest_items: Q220_QUEST_ITEMS,
            quest_spawns: Q220_QUEST_SPAWNS,
            personal_npcs: &[],
            exclusive_spawns: &[],
            equipped_quest_items: &[],
            quest_recipes: &[],
            attack_npcs: &[],
            skill_npcs: &[],
            radar_points: Q220_RADAR_POINTS,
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
        }),
        225 => Some(SecondProfMeta {
            id: 225,
            name: Q225_NAME,
            npcs: Q225_NPCS,
            start_npcs: Q225_START_NPCS,
            kill_npcs: Q225_KILL_NPCS,
            quest_items: Q225_QUEST_ITEMS,
            quest_spawns: Q225_QUEST_SPAWNS,
            personal_npcs: Q225_PERSONAL_NPCS,
            exclusive_spawns: &[],
            equipped_quest_items: &[],
            quest_recipes: &[],
            attack_npcs: &[],
            skill_npcs: &[],
            radar_points: Q225_RADAR_POINTS,
            extra_name_item_ids: &[],
            extra_name_npc_ids: &[],
            has_client_condition: true,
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
        }),
        229 => Some(SecondProfMeta {
            id: 229,
            name: Q229_NAME,
            npcs: Q229_NPCS,
            start_npcs: Q229_START_NPCS,
            kill_npcs: Q229_KILL_NPCS,
            quest_items: Q229_QUEST_ITEMS,
            quest_spawns: Q229_QUEST_SPAWNS,
            personal_npcs: &[],
            exclusive_spawns: &[],
            equipped_quest_items: Q229_EQUIPPED_ITEMS,
            quest_recipes: &[],
            attack_npcs: &[],
            skill_npcs: &[],
            radar_points: Q229_RADAR_POINTS,
            extra_name_item_ids: &[],
            extra_name_npc_ids: &[],
            has_client_condition: true,
            has_on_kill: true,
            has_on_attack: false,
            has_on_summon_death: false,
            has_on_skill_see: false,
            is_pet_quest: false,
            needs_names: true,
            needs_adena_rate: false,
            needs_active_summon: false,
            needs_equipped_weapon: true,
            needs_hatchling: false,
            living_spawn_check_npc: 0,
        }),
        232 => Some(SecondProfMeta {
            id: 232,
            name: Q232_NAME,
            npcs: Q232_NPCS,
            start_npcs: Q232_START_NPCS,
            kill_npcs: Q232_KILL_NPCS,
            quest_items: Q232_QUEST_ITEMS,
            quest_spawns: Q232_QUEST_SPAWNS,
            personal_npcs: Q232_PERSONAL_NPCS,
            exclusive_spawns: &[],
            equipped_quest_items: &[],
            quest_recipes: &[],
            attack_npcs: &[],
            skill_npcs: &[],
            radar_points: Q232_RADAR_POINTS,
            extra_name_item_ids: Q232_EXTRA_NAME_ITEMS,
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
        }),
        _ => None,
    }
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    match id {
        217 => match event {
            "start" => MidEventNpcs::One(7191),
            "handin" => MidEventNpcs::Many(Q217_NPCS),
            _ => MidEventNpcs::None,
        },
        219 => match event {
            "start" | "recover" => MidEventNpcs::One(7476),
            "handin" => MidEventNpcs::Many(Q219_HANDIN_NPCS),
            "pixy" | "dust" => MidEventNpcs::One(12084),
            "treant" | "sap" => MidEventNpcs::One(12089),
            _ => MidEventNpcs::None,
        },
        220 => match event {
            "start" => MidEventNpcs::One(7514),
            "handin" => MidEventNpcs::Many(Q220_NPCS),
            "chief" => MidEventNpcs::Many(Q220_CHIEF_NPCS),
            "recover" => MidEventNpcs::One(7571),
            "breka" | "enku" => MidEventNpcs::One(7515),
            "vuku" | "turek" | "tunath" => MidEventNpcs::One(7501),
            _ => MidEventNpcs::None,
        },
        225 => match event {
            "start" => MidEventNpcs::One(7690),
            "handin" => MidEventNpcs::Many(Q225_NPCS),
            "recover" => MidEventNpcs::One(7627),
            _ => MidEventNpcs::None,
        },
        229 => match event {
            "start" => MidEventNpcs::One(7630),
            "handin" => MidEventNpcs::Many(Q229_NPCS),
            "recover" => MidEventNpcs::Many(Q229_RECOVER_NPCS),
            _ => MidEventNpcs::None,
        },
        232 => match event {
            "start" => MidEventNpcs::One(7565),
            "handin" => MidEventNpcs::Many(Q232_NPCS),
            "summon" => MidEventNpcs::One(7649),
            "story" | "legacy" => MidEventNpcs::One(7643),
            _ => MidEventNpcs::None,
        },
        _ => MidEventNpcs::None,
    }
}

fn q219_client_condition(ctx: &SecondProfContext) -> i32 {
    match ctx.cond() {
        1 => 1,
        2 => 2,
        3 => 3,
        4 => 4,
        5 => {
            if ctx.has_all(&[(3178, 10), (3179, 10), (3180, 10), (3181, 10), (3182, 10)]) {
                7
            } else {
                6
            }
        }
        6 => 8,
        7 => 9,
        8 => 10,
        9 => 12,
        10 => 13,
        11 => 14,
        12 => 15,
        13 => 16,
        14 => 17,
        15 => 18,
        _ => 1,
    }
}

fn q225_client_condition(ctx: &SecondProfContext) -> i32 {
    match ctx.cond() {
        1..=13 => ctx.cond(),
        14 => {
            if ctx.has_all(&[(2803, 1), (2804, 1)]) {
                15
            } else {
                14
            }
        }
        18 => 16,
        20 => 17,
        21 => 18,
        22 => 19,
        _ => 1,
    }
}

pub fn client_condition(id: i32, ctx: &SecondProfContext) -> i32 {
    match id {
        219 => q219_client_condition(ctx),
        225 => q225_client_condition(ctx),
        229 => q229_client_condition(ctx),
        _ => 0,
    }
}

pub fn can_talk(id: i32, ctx: &SecondProfContext) -> bool {
    match id {
        217 => q217_can_talk(ctx),
        219 => q219_can_talk(ctx),
        220 => q220_can_talk(ctx),
        225 => q225_can_talk(ctx),
        229 => q229_can_talk(ctx),
        232 => q232_can_talk(ctx),
        _ => false,
    }
}

pub fn on_talk(id: i32, ctx: &SecondProfContext, names: &dyn NameLookup) -> SecondProfOutcome {
    match id {
        217 => q217_on_talk(ctx, names),
        219 => q219_on_talk(ctx, names),
        220 => q220_on_talk(ctx, names),
        225 => q225_on_talk(ctx, names),
        229 => q229_on_talk(ctx, names),
        232 => q232_on_talk(ctx, names),
        _ => SecondProfOutcome::none(),
    }
}

pub fn on_event(
    id: i32,
    ctx: &SecondProfContext,
    event: &str,
    _names: &dyn NameLookup,
    _rng: &mut impl FnMut() -> f64,
) -> SecondProfOutcome {
    match id {
        217 => q217_on_event(ctx, event),
        219 => q219_on_event(ctx, event),
        220 => q220_on_event(ctx, event),
        225 => q225_on_event(ctx, event),
        229 => q229_on_event(ctx, event),
        232 => q232_on_event(ctx, event),
        _ => SecondProfOutcome::none(),
    }
}

pub fn on_kill(id: i32, ctx: &SecondProfContext, rng: &mut impl FnMut() -> f64) -> SecondProfOutcome {
    match id {
        217 => q217_on_kill(ctx, rng),
        219 => q219_on_kill(ctx, rng),
        220 => q220_on_kill(ctx, rng),
        225 => q225_on_kill(ctx, rng),
        229 => q229_on_kill(ctx, rng),
        232 => q232_on_kill(ctx, rng),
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
    fn q219_and_q225_client_conditions_map_to_valid_na_progress_ids() {
        let mut q219_seen = BTreeSet::new();
        for cond in 1..=15 {
            let v = client_condition(219, &ctx_with_cond(cond, &[]));
            assert!((1..=18).contains(&v), "Q219 cond {cond} -> {v}");
            q219_seen.insert(v);
        }
        q219_seen.insert(client_condition(
            219,
            &ctx_with_cond(
                5,
                &[(3178, 10), (3179, 10), (3180, 10), (3181, 10), (3182, 10)],
            ),
        ));
        assert!(q219_seen.len() >= 16);
        assert_eq!(client_condition(219, &ctx_with_cond(1, &[])), 1);
        assert_eq!(client_condition(219, &ctx_with_cond(15, &[])), 18);

        let mut q225_seen = BTreeSet::new();
        for cond in [1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 18, 20, 21, 22] {
            let v = client_condition(225, &ctx_with_cond(cond, &[]));
            assert!((1..=19).contains(&v), "Q225 cond {cond} -> {v}");
            q225_seen.insert(v);
        }
        q225_seen.insert(client_condition(
            225,
            &ctx_with_cond(14, &[(2803, 1), (2804, 1)]),
        ));
        assert_eq!(q225_seen, (1..=19).collect::<BTreeSet<_>>());
    }
}
