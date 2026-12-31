//! Pure-safe Rust handler for Chronicle 4 quest `Q373`: Supplier of Reagents.
//!
//! Repeatable level 57+ quest started at Magic Trader Wesley (`7166`) in Ivory Tower.
//! Wesley grants a Mixing Stone (`5904`) used at the Alchemical Mixing Jar (`8149`) to
//! combine reagents dropped by Tower of Insolence and Blazing Swamp monsters (including
//! Quicksilver `6019`, Lunargent `6029`, and Hellfire Oil `6033`, which feed `Q235` and
//! `Q241`).
//!
//! Reference: public Chronicle 4 quest catalogs (https://l2hub.info/c4/quests/373).

use std::collections::BTreeMap;

use crate::declarative::QuestStatus;
use crate::mid_quest::{
    link, page, rng_int, MidEventNpcs, MidQuestContext, MidQuestMeta, MidQuestOutcome, MidStepSpec,
    SOUND_ACCEPT, SOUND_FINISH, SOUND_ITEMGET, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[373];

const Q373_WESLEY: i32 = 7166;
const Q373_JAR: i32 = 8149;
const Q373_MIN_LEVEL: i32 = 57;
const Q373_MIXING_STONE: i32 = 5904;

const Q373_NPCS: &[i32] = &[Q373_WESLEY, Q373_JAR];
const Q373_START_NPCS: &[i32] = &[Q373_WESLEY];
const Q373_KILL_NPCS: &[i32] = &[813, 822, 828, 1061, 1066, 1111, 1115];
// Only the Mixing Stone is a quest item; reagents/pouches are tradeable materials shared with Q235/Q241.
const Q373_QUEST_ITEMS: &[i32] = &[Q373_MIXING_STONE];

#[derive(Clone, Copy)]
struct ReagentRecipe {
    key: &'static str,
    name: &'static str,
    reagent: i32,
    reagent_qty: i64,
    catalyst: i32,
    catalyst_qty: i64,
    output: i32,
}

const Q373_RECIPES: &[ReagentRecipe] = &[
    ReagentRecipe {
        key: "dracoplasm",
        name: "Dracoplasm",
        reagent: 6011,
        reagent_qty: 10,
        catalyst: 6017,
        catalyst_qty: 1,
        output: 6021,
    },
    ReagentRecipe {
        key: "magma_dust",
        name: "Magma Dust",
        reagent: 6012,
        reagent_qty: 10,
        catalyst: 6018,
        catalyst_qty: 1,
        output: 6022,
    },
    ReagentRecipe {
        key: "moon_dust",
        name: "Moon Dust",
        reagent: 6013,
        reagent_qty: 10,
        catalyst: 6018,
        catalyst_qty: 1,
        output: 6023,
    },
    ReagentRecipe {
        key: "necroplasm",
        name: "Necroplasm",
        reagent: 6014,
        reagent_qty: 10,
        catalyst: 6017,
        catalyst_qty: 1,
        output: 6024,
    },
    ReagentRecipe {
        key: "demonplasm",
        name: "Demonplasm",
        reagent: 6015,
        reagent_qty: 10,
        catalyst: 6017,
        catalyst_qty: 1,
        output: 6025,
    },
    ReagentRecipe {
        key: "inferno_dust",
        name: "Inferno Dust",
        reagent: 6016,
        reagent_qty: 10,
        catalyst: 6018,
        catalyst_qty: 1,
        output: 6026,
    },
    ReagentRecipe {
        key: "draconic_essence",
        name: "Draconic Essence",
        reagent: 6021,
        reagent_qty: 10,
        catalyst: 6019,
        catalyst_qty: 1,
        output: 6027,
    },
    ReagentRecipe {
        key: "fire_essence",
        name: "Fire Essence",
        reagent: 6022,
        reagent_qty: 10,
        catalyst: 6020,
        catalyst_qty: 1,
        output: 6028,
    },
    ReagentRecipe {
        key: "lunargent",
        name: "Lunargent",
        reagent: 6023,
        reagent_qty: 10,
        catalyst: 6019,
        catalyst_qty: 1,
        output: 6029,
    },
    ReagentRecipe {
        key: "midnight_oil",
        name: "Midnight Oil",
        reagent: 6024,
        reagent_qty: 10,
        catalyst: 6019,
        catalyst_qty: 1,
        output: 6030,
    },
    ReagentRecipe {
        key: "demonic_essence",
        name: "Demonic Essence",
        reagent: 6025,
        reagent_qty: 10,
        catalyst: 6020,
        catalyst_qty: 1,
        output: 6031,
    },
    ReagentRecipe {
        key: "abyss_oil",
        name: "Abyss Oil",
        reagent: 6026,
        reagent_qty: 10,
        catalyst: 6020,
        catalyst_qty: 1,
        output: 6032,
    },
    ReagentRecipe {
        key: "hellfire_oil",
        name: "Hellfire Oil",
        reagent: 6028,
        reagent_qty: 1,
        catalyst: 6031,
        catalyst_qty: 1,
        output: 6033,
    },
    ReagentRecipe {
        key: "nightmare_oil",
        name: "Nightmare Oil",
        reagent: 6029,
        reagent_qty: 1,
        catalyst: 6030,
        catalyst_qty: 1,
        output: 6034,
    },
];

/// Temperature setting `(event_suffix, label, success_pct_out_of_100, output_yield)`.
const Q373_TEMPS: &[(&str, &str, i32, i64)] = &[
    ("t1", "Salamander (100% -> 1)", 100, 1),
    ("t2", "Ifrit (33% -> 3)", 33, 3),
    ("t3", "Phoenix (20% -> 5)", 20, 5),
];

const Q373_META: MidQuestMeta = MidQuestMeta {
    id: 373,
    name: "Supplier of Reagents",
    npcs: Q373_NPCS,
    start_npcs: Q373_START_NPCS,
    kill_npcs: Q373_KILL_NPCS,
    quest_items: Q373_QUEST_ITEMS,
    quest_spawns: &[],
    has_on_kill: true,
    has_on_abort: true,
    needs_adena_rate: false,
    needs_nearby_talk_npc: false,
    needs_active_npc_talk: true,
    needs_owned_spawns: false,
    needs_pk_and_sin_eater: false,
    needs_active_quest_count: false,
};

fn step_spec(
    takes: Vec<(i32, i64)>,
    gives: Vec<(i32, i64)>,
    status: QuestStatus,
    variables: BTreeMap<String, String>,
) -> MidStepSpec {
    MidStepSpec {
        takes,
        gives,
        exp: 0,
        sp: 0,
        status,
        variables,
        preserve_live_vars: false,
        pk: None,
        promote_class_to: None,
        grant_noblesse: false,
    }
}

fn with_cond(cond: i32) -> BTreeMap<String, String> {
    let mut vars = BTreeMap::new();
    vars.insert("cond".to_owned(), cond.to_string());
    vars
}

fn jar_menu_html(ctx: &MidQuestContext) -> String {
    let mut links = String::new();
    for r in Q373_RECIPES {
        if ctx.count(r.reagent) >= r.reagent_qty && ctx.count(r.catalyst) >= r.catalyst_qty {
            links.push_str(&link(
                373,
                &format!("pick_{}", r.key),
                &format!("Synthesize {}", r.name),
            ));
            links.push_str("<br>");
        }
    }
    if links.is_empty() {
        page(
            "Alchemical Mixing Jar",
            "Bring matching reagents and catalysts with your Mixing Stone to brew alchemical compounds.",
            "",
        )
    } else {
        page(
            "Alchemical Mixing Jar",
            "Select a compound to synthesize:",
            &links,
        )
    }
}

fn find_recipe(key: &str) -> Option<&'static ReagentRecipe> {
    Q373_RECIPES.iter().find(|r| r.key == key)
}

pub fn meta(id: i32) -> Option<MidQuestMeta> {
    (id == 373).then_some(Q373_META)
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    if id != 373 {
        return MidEventNpcs::None;
    }
    if matches!(event, "start" | "quit") {
        MidEventNpcs::One(Q373_WESLEY)
    } else if event == "jar_menu" || event.starts_with("pick_") || event.starts_with("mix_") {
        MidEventNpcs::One(Q373_JAR)
    } else {
        MidEventNpcs::None
    }
}

pub fn can_talk(id: i32, ctx: &MidQuestContext) -> bool {
    if id != 373 {
        return false;
    }
    ctx.is_started() || ctx.level >= Q373_MIN_LEVEL
}

pub fn on_talk(id: i32, ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if id != 373 {
        return MidQuestOutcome::none();
    }
    if !ctx.is_started() {
        if npc_id != Q373_WESLEY {
            return MidQuestOutcome::none();
        }
        if ctx.level < Q373_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Magic Trader Wesley",
                "Come back once you have reached level 57 if you want to gather reagents.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Magic Trader Wesley",
            "Gather reagents from the Tower of Insolence and Blazing Swamp, then refine them in the Mixing Jar.",
            &link(373, "start", "Accept Supplier of Reagents"),
        ));
    }
    match npc_id {
        Q373_WESLEY => MidQuestOutcome::html_only(page(
            "Magic Trader Wesley",
            "Take the Mixing Stone to the Alchemical Mixing Jar beside me to refine reagents, or quit to return it.",
            &link(373, "quit", "Quit quest"),
        )),
        Q373_JAR => {
            if !ctx.has(Q373_MIXING_STONE) {
                return MidQuestOutcome::html_only(page(
                    "Alchemical Mixing Jar",
                    "You need a Mixing Stone from Wesley before operating this jar.",
                    "",
                ));
            }
            MidQuestOutcome::html_only(jar_menu_html(ctx))
        }
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_event(
    id: i32,
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if id != 373 {
        return MidQuestOutcome::none();
    }
    let npc = ctx.active_npc_talk_id;
    if event == "start" && !ctx.is_started() && ctx.level >= Q373_MIN_LEVEL && npc == Q373_WESLEY {
        let gives = if ctx.has(Q373_MIXING_STONE) {
            Vec::new()
        } else {
            vec![(Q373_MIXING_STONE, 1)]
        };
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(Vec::new(), gives, QuestStatus::Started, with_cond(1)))
            .sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Magic Trader Wesley",
            "Take this Mixing Stone and hunt creatures in the Blazing Swamp and Tower of Insolence for reagents.",
            "",
        ));
    }
    if event == "quit" && ctx.is_started() && npc == Q373_WESLEY {
        let have = ctx.count(Q373_MIXING_STONE);
        let takes = if have > 0 {
            vec![(Q373_MIXING_STONE, have)]
        } else {
            Vec::new()
        };
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(takes, Vec::new(), QuestStatus::Created, BTreeMap::new()))
            .sound(SOUND_FINISH);
        return out.with_html(page(
            "Magic Trader Wesley",
            "I have taken back the Mixing Stone. Return whenever you wish to brew again.",
            "",
        ));
    }
    if !ctx.is_started() || npc != Q373_JAR || !ctx.has(Q373_MIXING_STONE) {
        return MidQuestOutcome::none();
    }
    if event == "jar_menu" {
        return MidQuestOutcome::html_only(jar_menu_html(ctx));
    }
    if let Some(key) = event.strip_prefix("pick_") {
        let Some(recipe) = find_recipe(key) else {
            return MidQuestOutcome::none();
        };
        if ctx.count(recipe.reagent) < recipe.reagent_qty
            || ctx.count(recipe.catalyst) < recipe.catalyst_qty
        {
            return MidQuestOutcome::html_only(page(
                "Alchemical Mixing Jar",
                "You do not have enough ingredients for that formula.",
                &link(373, "jar_menu", "Back"),
            ));
        }
        let mut choices = String::new();
        for &(tkey, label, _, _) in Q373_TEMPS {
            choices.push_str(&link(373, &format!("mix_{}_{tkey}", recipe.key), label));
            choices.push_str("<br>");
        }
        choices.push_str(&link(373, "jar_menu", "Back"));
        return MidQuestOutcome::html_only(page(
            "Alchemical Mixing Jar",
            &format!("Choose the flame temperature for {}:", recipe.name),
            &choices,
        ));
    }
    if let Some(rest) = event.strip_prefix("mix_") {
        let Some((rkey, tkey)) = rest.rsplit_once('_') else {
            return MidQuestOutcome::none();
        };
        let Some(recipe) = find_recipe(rkey) else {
            return MidQuestOutcome::none();
        };
        let Some(&(_, _, chance_pct, yield_qty)) =
            Q373_TEMPS.iter().find(|&&(k, _, _, _)| k == tkey)
        else {
            return MidQuestOutcome::none();
        };
        if ctx.count(recipe.reagent) < recipe.reagent_qty
            || ctx.count(recipe.catalyst) < recipe.catalyst_qty
        {
            return MidQuestOutcome::html_only(page(
                "Alchemical Mixing Jar",
                "You lack the required reagents or catalyst.",
                &link(373, "jar_menu", "Back"),
            ));
        }
        let succeeded = chance_pct >= 100 || rng_int(100, rng()) < chance_pct;
        let takes = vec![
            (recipe.reagent, recipe.reagent_qty),
            (recipe.catalyst, recipe.catalyst_qty),
        ];
        let gives = if succeeded {
            vec![(recipe.output, yield_qty)]
        } else {
            Vec::new()
        };
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(takes, gives, QuestStatus::Started, ctx.variables.clone()))
            .sound(if succeeded { SOUND_MIDDLE } else { SOUND_ITEMGET });
        let msg = if succeeded {
            format!("The reaction succeeded and produced {yield_qty}x {}.", recipe.name)
        } else {
            "The flame ran too hot and the ingredients dissolved.".to_owned()
        };
        return out.with_html(page(
            "Alchemical Mixing Jar",
            &msg,
            &link(373, "jar_menu", "Mix again"),
        ));
    }
    MidQuestOutcome::none()
}

pub fn on_kill(
    id: i32,
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if id != 373 || !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let drop: Option<(i32, i64)> = match npc_id {
        813 => {
            let roll = rng_int(1000, rng());
            if roll < 618 {
                Some((6014, 1))
            } else {
                Some((6019, 1))
            }
        }
        1061 => {
            let roll = rng_int(1000, rng());
            if roll < 729 {
                Some((6015, 3))
            } else if roll < 833 {
                Some((6013, 1))
            } else {
                None
            }
        }
        822 => {
            let roll = rng_int(1000, rng());
            if roll < 664 {
                Some((6007, 1))
            } else if roll < 844 {
                Some((6018, 1))
            } else {
                None
            }
        }
        1115 => (rng_int(100, rng()) < 47).then_some((6009, 1)),
        1111 => {
            let roll = rng_int(1000, rng());
            if roll < 505 {
                Some((6011, 1))
            } else if roll < 750 {
                Some((6012, 1))
            } else {
                None
            }
        }
        1066 => (rng_int(1000, rng()) < 442).then_some((6010, 1)),
        828 => {
            let roll = rng_int(100, rng());
            if roll < 68 {
                Some((6008, 1))
            } else {
                Some((6019, 2))
            }
        }
        _ => None,
    };
    let Some((item_id, qty)) = drop else {
        return MidQuestOutcome::none();
    };
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(item_id, qty)],
        QuestStatus::Started,
        ctx.variables.clone(),
    ))
    .sound(SOUND_ITEMGET);
    out
}

pub fn on_abort(id: i32, _ctx: &MidQuestContext) -> MidQuestOutcome {
    if id != 373 {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.abandon(Q373_QUEST_ITEMS);
    out
}
