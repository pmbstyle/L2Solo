//! Pure-safe Rust engines for the Chronicle 4 Special Bait and Treasure Chest fishing quests:
//! - `Q50`: Lanosco's Special Bait (Fisher Lanosco, Lv 27+, one-time)
//! - `Q27`: Chest Caught with a Bait of Wind (Lanosco / Shaling, Lv 27+, requires Q50)
//! - `Q51`: O'Fulle's Special Bait (Fisher O'Fulle, Lv 36+, one-time)
//! - `Q28`: Chest Caught with a Bait of Icy Air (O'Fulle / Kiki, Lv 36+, requires Q51)
//! - `Q52`: Willie's Special Bait (Fisher Willie, Lv 48+, one-time)
//! - `Q29`: Chest Caught with a Bait of Earth (Willie / Anabel, Lv 48+, requires Q52)
//! - `Q53`: Linnaeus' Special Bait (Fisher Linnaeus, Lv 60+, one-time)
//! - `Q30`: Chest Caught with a Bait of Fire (Linnaeus / Rukal, Lv 60+, requires Q53)
//!
//! Reference: public Chronicle 4 quest catalogs (https://l2hub.info/c4/quests).

use std::collections::BTreeMap;

use crate::declarative::QuestStatus;
use crate::mid_quest::{
    link, page, MidEventNpcs, MidQuestContext, MidQuestMeta, MidQuestOutcome, MidStepSpec,
    SOUND_ACCEPT, SOUND_FINISH, SOUND_ITEMGET, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[27, 28, 29, 30, 50, 51, 52, 53];

// Fishing Guild Members (all verified spawned in `data/Npcs/Spawns/c4_high_quest_npcs.json`)
const LANOSCO: i32 = 8570;
const OFULLE: i32 = 8572;
const WILLERI: i32 = 8574;
const LINNEAUS: i32 = 8577;

// Chest turn-in recipients (Shaling 8434 & Kiki 8442 in `c4_tut_fish_quest_npcs.json`;
// Anabel 7909 in `c4_heine.json`; Rukal 7629 in `spawns.json`)
const SHALING: i32 = 8434;
const KIKI: i32 = 8442;
const ANABEL: i32 = 7909;
const RUKAL: i32 = 7629;

// Special Bait hunting mobs (verified spawned in `data/Npcs/Spawns/c4_mobius_monsters.json`)
const SINGING_WIND: i32 = 1026;
const FETTERED_SOUL: i32 = 552;
const TARLK_BASILISK: i32 = 573;
const CRIMSON_DRAKE: i32 = 670;

// Drop chances (50% per kill, 1 item per drop, up to 100)
const BAIT_DROP_CHANCE: f64 = 0.5;
const BAIT_TARGET_COUNT: i64 = 100;
const LURE_REWARD_COUNT: i64 = 4;

// Lures (rewarded by Q50..Q53)
const LURE_WIND: i32 = 7610;
const LURE_ICY_AIR: i32 = 7611;
const LURE_EARTH: i32 = 7612;
const LURE_FLAMING: i32 = 7613;

// Chests caught by special lures (not reclaimed on abort)
const CHEST_WIND: i32 = 7614;
const CHEST_ICY_AIR: i32 = 7615;
const CHEST_EARTH: i32 = 7616;
const CHEST_FIRE: i32 = 7617;

// Special Bait quest drop items
const ESSENCE_OF_WIND: i32 = 7621;
const LOST_BAIT_INGREDIENT: i32 = 7622;
const EYE_OF_TARLK_BASILISK: i32 = 7623;
const CRIMSON_DRAKE_HEART: i32 = 7624;

// Chest inner quest items
const STRANGE_GOLEM_BLUEPRINT: i32 = 7625;
const KIKIS_LETTER: i32 = 7626;
const SMALL_GLASS_BOX: i32 = 7627;
const RUKALS_MUSICAL_SCORE: i32 = 7628;

// Chest quest final equipment rewards
const BLACK_PEARL_RING: i32 = 880;
const ELVEN_RING: i32 = 881;
const PLATED_LEATHER_GLOVES: i32 = 2455;
const NECKLACE_OF_PROTECTION: i32 = 916;

struct SpecialBaitSpec {
    id: i32,
    name: &'static str,
    min_level: i32,
    starter: i32,
    starter_slice: &'static [i32],
    mob: i32,
    mob_name: &'static str,
    mob_slice: &'static [i32],
    drop_item: i32,
    drop_name: &'static str,
    drop_slice: &'static [i32],
    reward_lure: i32,
    lure_name: &'static str,
}

struct BaitChestSpec {
    id: i32,
    name: &'static str,
    prereq_quest: i32,
    min_level: i32,
    starter: i32,
    recipient: i32,
    recipient_name: &'static str,
    start_slice: &'static [i32],
    npc_slice: &'static [i32],
    chest_item: i32,
    chest_name: &'static str,
    inner_item: i32,
    inner_name: &'static str,
    inner_slice: &'static [i32],
    reward_item: i32,
    reward_name: &'static str,
}

const Q50_STARTERS: &[i32] = &[LANOSCO];
const Q50_MOBS: &[i32] = &[SINGING_WIND];
const Q50_ITEMS: &[i32] = &[ESSENCE_OF_WIND];

const Q51_STARTERS: &[i32] = &[OFULLE];
const Q51_MOBS: &[i32] = &[FETTERED_SOUL];
const Q51_ITEMS: &[i32] = &[LOST_BAIT_INGREDIENT];

const Q52_STARTERS: &[i32] = &[WILLERI];
const Q52_MOBS: &[i32] = &[TARLK_BASILISK];
const Q52_ITEMS: &[i32] = &[EYE_OF_TARLK_BASILISK];

const Q53_STARTERS: &[i32] = &[LINNEAUS];
const Q53_MOBS: &[i32] = &[CRIMSON_DRAKE];
const Q53_ITEMS: &[i32] = &[CRIMSON_DRAKE_HEART];

const Q27_START: &[i32] = &[LANOSCO];
const Q27_NPCS: &[i32] = &[LANOSCO, SHALING];
const Q27_ITEMS: &[i32] = &[STRANGE_GOLEM_BLUEPRINT];

const Q28_START: &[i32] = &[OFULLE];
const Q28_NPCS: &[i32] = &[OFULLE, KIKI];
const Q28_ITEMS: &[i32] = &[KIKIS_LETTER];

const Q29_START: &[i32] = &[WILLERI];
const Q29_NPCS: &[i32] = &[WILLERI, ANABEL];
const Q29_ITEMS: &[i32] = &[SMALL_GLASS_BOX];

const Q30_START: &[i32] = &[LINNEAUS];
const Q30_NPCS: &[i32] = &[LINNEAUS, RUKAL];
const Q30_ITEMS: &[i32] = &[RUKALS_MUSICAL_SCORE];

const SPECIAL_BAITS: &[SpecialBaitSpec] = &[
    SpecialBaitSpec {
        id: 50,
        name: "Lanosco's Special Bait",
        min_level: 27,
        starter: LANOSCO,
        starter_slice: Q50_STARTERS,
        mob: SINGING_WIND,
        mob_name: "Singing Winds",
        mob_slice: Q50_MOBS,
        drop_item: ESSENCE_OF_WIND,
        drop_name: "Essences of Wind",
        drop_slice: Q50_ITEMS,
        reward_lure: LURE_WIND,
        lure_name: "Wind Fishing Lures",
    },
    SpecialBaitSpec {
        id: 51,
        name: "O'Fulle's Special Bait",
        min_level: 36,
        starter: OFULLE,
        starter_slice: Q51_STARTERS,
        mob: FETTERED_SOUL,
        mob_name: "Fettered Souls",
        mob_slice: Q51_MOBS,
        drop_item: LOST_BAIT_INGREDIENT,
        drop_name: "Lost Bait Ingredients",
        drop_slice: Q51_ITEMS,
        reward_lure: LURE_ICY_AIR,
        lure_name: "Icy Air Fishing Lures",
    },
    SpecialBaitSpec {
        id: 52,
        name: "Willie's Special Bait",
        min_level: 48,
        starter: WILLERI,
        starter_slice: Q52_STARTERS,
        mob: TARLK_BASILISK,
        mob_name: "Tarlk Basilisks",
        mob_slice: Q52_MOBS,
        drop_item: EYE_OF_TARLK_BASILISK,
        drop_name: "Eyes of Tarlk Basilisk",
        drop_slice: Q52_ITEMS,
        reward_lure: LURE_EARTH,
        lure_name: "Earth Fishing Lures",
    },
    SpecialBaitSpec {
        id: 53,
        name: "Linnaeus' Special Bait",
        min_level: 60,
        starter: LINNEAUS,
        starter_slice: Q53_STARTERS,
        mob: CRIMSON_DRAKE,
        mob_name: "Crimson Drakes",
        mob_slice: Q53_MOBS,
        drop_item: CRIMSON_DRAKE_HEART,
        drop_name: "Crimson Drake Hearts",
        drop_slice: Q53_ITEMS,
        reward_lure: LURE_FLAMING,
        lure_name: "Flaming Fishing Lures",
    },
];

const BAIT_CHESTS: &[BaitChestSpec] = &[
    BaitChestSpec {
        id: 27,
        name: "Chest Caught with a Bait of Wind",
        prereq_quest: 50,
        min_level: 27,
        starter: LANOSCO,
        recipient: SHALING,
        recipient_name: "Blueprint Seller Shaling",
        start_slice: Q27_START,
        npc_slice: Q27_NPCS,
        chest_item: CHEST_WIND,
        chest_name: "Chest Caught by Wind Fishing Lure",
        inner_item: STRANGE_GOLEM_BLUEPRINT,
        inner_name: "Strange Golem Blueprint",
        inner_slice: Q27_ITEMS,
        reward_item: BLACK_PEARL_RING,
        reward_name: "Black Pearl Ring",
    },
    BaitChestSpec {
        id: 28,
        name: "Chest Caught with a Bait of Icy Air",
        prereq_quest: 51,
        min_level: 36,
        starter: OFULLE,
        recipient: KIKI,
        recipient_name: "Mineral Trader Kiki",
        start_slice: Q28_START,
        npc_slice: Q28_NPCS,
        chest_item: CHEST_ICY_AIR,
        chest_name: "Chest Caught by Icy Air Fishing Lure",
        inner_item: KIKIS_LETTER,
        inner_name: "Kiki's Letter",
        inner_slice: Q28_ITEMS,
        reward_item: ELVEN_RING,
        reward_name: "Elven Ring",
    },
    BaitChestSpec {
        id: 29,
        name: "Chest Caught with a Bait of Earth",
        prereq_quest: 52,
        min_level: 48,
        starter: WILLERI,
        recipient: ANABEL,
        recipient_name: "Magister Anabel",
        start_slice: Q29_START,
        npc_slice: Q29_NPCS,
        chest_item: CHEST_EARTH,
        chest_name: "Chest Caught by Earth Fishing Lure",
        inner_item: SMALL_GLASS_BOX,
        inner_name: "Small Glass Box",
        inner_slice: Q29_ITEMS,
        reward_item: PLATED_LEATHER_GLOVES,
        reward_name: "Plated Leather Gloves",
    },
    BaitChestSpec {
        id: 30,
        name: "Chest Caught with a Bait of Fire",
        prereq_quest: 53,
        min_level: 60,
        starter: LINNEAUS,
        recipient: RUKAL,
        recipient_name: "Bard Rukal",
        start_slice: Q30_START,
        npc_slice: Q30_NPCS,
        chest_item: CHEST_FIRE,
        chest_name: "Chest Caught by using a Flaming Fishing Lure",
        inner_item: RUKALS_MUSICAL_SCORE,
        inner_name: "Rukal's Musical Score",
        inner_slice: Q30_ITEMS,
        reward_item: NECKLACE_OF_PROTECTION,
        reward_name: "Necklace of Protection",
    },
];

fn special_bait(id: i32) -> Option<&'static SpecialBaitSpec> {
    SPECIAL_BAITS.iter().find(|s| s.id == id)
}

fn bait_chest(id: i32) -> Option<&'static BaitChestSpec> {
    BAIT_CHESTS.iter().find(|s| s.id == id)
}

fn step_spec(
    takes: Vec<(i32, i64)>,
    gives: Vec<(i32, i64)>,
    status: QuestStatus,
    cond: i32,
) -> MidStepSpec {
    let mut variables = BTreeMap::new();
    variables.insert("cond".to_owned(), cond.to_string());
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

pub fn meta(id: i32) -> Option<MidQuestMeta> {
    if let Some(s) = special_bait(id) {
        return Some(MidQuestMeta {
            id: s.id,
            name: s.name,
            npcs: s.starter_slice,
            start_npcs: s.starter_slice,
            kill_npcs: s.mob_slice,
            quest_items: s.drop_slice,
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        });
    }
    if let Some(c) = bait_chest(id) {
        return Some(MidQuestMeta {
            id: c.id,
            name: c.name,
            npcs: c.npc_slice,
            start_npcs: c.start_slice,
            kill_npcs: &[],
            quest_items: c.inner_slice,
            quest_spawns: &[],
            has_on_kill: false,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        });
    }
    None
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    if let Some(s) = special_bait(id) {
        return match event {
            "start" | "finish" => MidEventNpcs::One(s.starter),
            _ => MidEventNpcs::None,
        };
    }
    if let Some(c) = bait_chest(id) {
        return match event {
            "start" | "open_chest" => MidEventNpcs::One(c.starter),
            "finish" => MidEventNpcs::One(c.recipient),
            _ => MidEventNpcs::None,
        };
    }
    MidEventNpcs::None
}

pub fn can_talk(id: i32, ctx: &MidQuestContext) -> bool {
    if let Some(s) = special_bait(id) {
        return ctx.is_started() || (!ctx.is_completed() && ctx.level >= s.min_level);
    }
    if let Some(c) = bait_chest(id) {
        return ctx.is_started()
            || (!ctx.is_completed() && ctx.level >= c.min_level && ctx.has_completed(c.prereq_quest));
    }
    false
}

fn bait_on_talk(s: &SpecialBaitSpec, ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != s.starter {
        return MidQuestOutcome::none();
    }
    if ctx.is_completed() {
        return MidQuestOutcome::html_only(page(
            s.name,
            "You have already completed this quest.",
            "",
        ));
    }
    if !ctx.is_started() {
        if ctx.level < s.min_level {
            return MidQuestOutcome::html_only(page(
                s.name,
                &format!("Come back once you have reached level {}.", s.min_level),
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            s.name,
            &format!(
                "Hunt {} to collect {} {} and I will craft {} {} for you.",
                s.mob_name, BAIT_TARGET_COUNT, s.drop_name, LURE_REWARD_COUNT, s.lure_name
            ),
            &link(s.id, "start", &format!("Accept {}", s.name)),
        ));
    }
    let have = ctx.count(s.drop_item);
    if ctx.cond() == 2 && have >= BAIT_TARGET_COUNT {
        return MidQuestOutcome::html_only(page(
            s.name,
            &format!(
                "You brought {have} {}. Hand them over for {} {}.",
                s.drop_name, LURE_REWARD_COUNT, s.lure_name
            ),
            &link(s.id, "finish", "Deliver ingredients"),
        ));
    }
    MidQuestOutcome::html_only(page(
        s.name,
        &format!(
            "You carry {have}/{BAIT_TARGET_COUNT} {}. Keep hunting {}.",
            s.drop_name, s.mob_name
        ),
        "",
    ))
}

fn bait_on_event(s: &SpecialBaitSpec, ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    if ctx.active_npc_talk_id != s.starter {
        return MidQuestOutcome::none();
    }
    match event {
        "start" => {
            if ctx.is_started() || ctx.is_completed() || ctx.level < s.min_level {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), QuestStatus::Started, 1))
                .sound(SOUND_ACCEPT);
            out.with_html(page(
                s.name,
                &format!(
                    "Bring me {BAIT_TARGET_COUNT} {} from {}.",
                    s.drop_name, s.mob_name
                ),
                "",
            ))
        }
        "finish" => {
            let have = ctx.count(s.drop_item);
            if !ctx.is_started() || ctx.cond() != 2 || have < BAIT_TARGET_COUNT {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(s.drop_item, have)],
                vec![(s.reward_lure, LURE_REWARD_COUNT)],
                QuestStatus::Completed,
                2,
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                s.name,
                &format!(
                    "Here are {LURE_REWARD_COUNT} {} as promised. Try your luck at the water.",
                    s.lure_name
                ),
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn bait_on_kill(
    s: &SpecialBaitSpec,
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 1 || npc_id != s.mob {
        return MidQuestOutcome::none();
    }
    let have = ctx.count(s.drop_item);
    if have >= BAIT_TARGET_COUNT {
        return MidQuestOutcome::none();
    }
    if rng() >= BAIT_DROP_CHANCE {
        return MidQuestOutcome::none();
    }
    let next_cond = if have + 1 >= BAIT_TARGET_COUNT { 2 } else { 1 };
    let sound = if next_cond == 2 {
        SOUND_MIDDLE
    } else {
        SOUND_ITEMGET
    };
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(s.drop_item, 1)],
        QuestStatus::Started,
        next_cond,
    ))
    .sound(sound);
    out
}

fn chest_on_talk(c: &BaitChestSpec, ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if ctx.is_completed() && npc_id == c.starter {
        return MidQuestOutcome::html_only(page(
            c.name,
            "You have already completed this quest.",
            "",
        ));
    }
    if !ctx.is_started() {
        if npc_id != c.starter {
            return MidQuestOutcome::none();
        }
        if ctx.level < c.min_level {
            return MidQuestOutcome::html_only(page(
                c.name,
                &format!("Return when you reach level {}.", c.min_level),
                "",
            ));
        }
        if !ctx.has_completed(c.prereq_quest) {
            return MidQuestOutcome::html_only(page(
                c.name,
                "Complete my special bait request before chasing this treasure chest.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            c.name,
            &format!(
                "Bring me a {} caught with special bait and I will open it for you.",
                c.chest_name
            ),
            &link(c.id, "start", &format!("Accept {}", c.name)),
        ));
    }
    let cond = ctx.cond();
    if npc_id == c.starter {
        if cond == 1 && ctx.count(c.chest_item) >= 1 {
            return MidQuestOutcome::html_only(page(
                c.name,
                &format!("You fished up a {}. Shall I pry it open?", c.chest_name),
                &link(c.id, "open_chest", "Open the chest"),
            ));
        }
        if cond == 1 {
            return MidQuestOutcome::html_only(page(
                c.name,
                &format!(
                    "Keep fishing with special bait until you bring me a {}.",
                    c.chest_name
                ),
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            c.name,
            &format!("Deliver the {} to {}.", c.inner_name, c.recipient_name),
            "",
        ));
    }
    if npc_id == c.recipient && cond == 2 && ctx.count(c.inner_item) >= 1 {
        return MidQuestOutcome::html_only(page(
            c.name,
            &format!(
                "You found my {}? Hand it over and take this {}.",
                c.inner_name, c.reward_name
            ),
            &link(c.id, "finish", &format!("Deliver {}", c.inner_name)),
        ));
    }
    MidQuestOutcome::none()
}

fn chest_on_event(c: &BaitChestSpec, ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    match event {
        "start" => {
            if ctx.active_npc_talk_id != c.starter
                || ctx.is_started()
                || ctx.is_completed()
                || ctx.level < c.min_level
                || !ctx.has_completed(c.prereq_quest)
            {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), QuestStatus::Started, 1))
                .sound(SOUND_ACCEPT);
            out.with_html(page(
                c.name,
                &format!(
                    "Use the special lure I crafted and bring back a {}.",
                    c.chest_name
                ),
                "",
            ))
        }
        "open_chest" => {
            if ctx.active_npc_talk_id != c.starter
                || !ctx.is_started()
                || ctx.cond() != 1
                || ctx.count(c.chest_item) < 1
            {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(c.chest_item, 1)],
                vec![(c.inner_item, 1)],
                QuestStatus::Started,
                2,
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                c.name,
                &format!(
                    "Inside lay a {}. Please deliver it to {}.",
                    c.inner_name, c.recipient_name
                ),
                "",
            ))
        }
        "finish" => {
            if ctx.active_npc_talk_id != c.recipient
                || !ctx.is_started()
                || ctx.cond() != 2
                || ctx.count(c.inner_item) < 1
            {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(c.inner_item, 1)],
                vec![(c.reward_item, 1)],
                QuestStatus::Completed,
                2,
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                c.name,
                &format!(
                    "Thank you for returning the {}. Accept this {} with my gratitude.",
                    c.inner_name, c.reward_name
                ),
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_talk(id: i32, ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if let Some(s) = special_bait(id) {
        bait_on_talk(s, ctx, npc_id)
    } else if let Some(c) = bait_chest(id) {
        chest_on_talk(c, ctx, npc_id)
    } else {
        MidQuestOutcome::none()
    }
}

pub fn on_event(id: i32, ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    if let Some(s) = special_bait(id) {
        bait_on_event(s, ctx, event)
    } else if let Some(c) = bait_chest(id) {
        chest_on_event(c, ctx, event)
    } else {
        MidQuestOutcome::none()
    }
}

pub fn on_kill(
    id: i32,
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if let Some(s) = special_bait(id) {
        bait_on_kill(s, ctx, npc_id, rng)
    } else {
        MidQuestOutcome::none()
    }
}

pub fn on_abort(id: i32, _ctx: &MidQuestContext) -> MidQuestOutcome {
    if let Some(s) = special_bait(id) {
        let mut out = MidQuestOutcome::none();
        out.abandon(s.drop_slice);
        return out;
    }
    if let Some(c) = bait_chest(id) {
        let mut out = MidQuestOutcome::none();
        out.abandon(c.inner_slice);
        return out;
    }
    MidQuestOutcome::none()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mid_quest::MidQuestAction;

    fn step_of(out: MidQuestOutcome) -> MidStepSpec {
        out.actions
            .into_iter()
            .find_map(|a| match a {
                MidQuestAction::ApplyStep(s) => Some(s),
                _ => None,
            })
            .expect("expected step action")
    }

    #[test]
    fn special_bait_quests_gate_level_drop_and_reward_four_lures() {
        for s in SPECIAL_BAITS {
            // Under-level rejection
            let low = MidQuestContext {
                level: s.min_level - 1,
                active_npc_talk_id: s.starter,
                ..Default::default()
            };
            assert!(on_event(s.id, &low, "start").actions.is_empty());

            // Accept at min_level
            let ready = MidQuestContext {
                level: s.min_level,
                active_npc_talk_id: s.starter,
                ..Default::default()
            };
            let st = step_of(on_event(s.id, &ready, "start"));
            assert_eq!(st.status, QuestStatus::Started);
            assert_eq!(st.variables.get("cond").map(String::as_str), Some("1"));

            // Drop gate: RNG >= 0.5 yields nothing, RNG < 0.5 advances to cond 2 on 100th item
            let mut farming = MidQuestContext {
                status: QuestStatus::Started,
                level: s.min_level,
                active_npc_talk_id: s.starter,
                ..Default::default()
            };
            farming.variables.insert("cond".to_owned(), "1".to_owned());
            farming.item_counts.insert(s.drop_item, 99);
            assert!(on_kill(s.id, &farming, s.mob, &mut || 0.75).actions.is_empty());
            let k = step_of(on_kill(s.id, &farming, s.mob, &mut || 0.1));
            assert_eq!(k.gives, vec![(s.drop_item, 1)]);
            assert_eq!(k.variables.get("cond").map(String::as_str), Some("2"));

            // Turn in 100 items -> 4 special lures + completed
            let mut done = farming;
            done.variables.insert("cond".to_owned(), "2".to_owned());
            done.item_counts.insert(s.drop_item, 100);
            let fin = step_of(on_event(s.id, &done, "finish"));
            assert_eq!(fin.takes, vec![(s.drop_item, 100)]);
            assert_eq!(fin.gives, vec![(s.reward_lure, 4)]);
            assert_eq!(fin.status, QuestStatus::Completed);
        }
    }

    #[test]
    fn bait_chest_quests_enforce_prereq_npc_routing_and_abort_preserves_chest() {
        for c in BAIT_CHESTS {
            // Rejected without prerequisite special bait quest completed
            let no_prereq = MidQuestContext {
                level: c.min_level,
                active_npc_talk_id: c.starter,
                ..Default::default()
            };
            assert!(on_event(c.id, &no_prereq, "start").actions.is_empty());

            // Accepted with prereq completed
            let ready = MidQuestContext {
                level: c.min_level,
                active_npc_talk_id: c.starter,
                completed_quests: vec![c.prereq_quest],
                ..Default::default()
            };
            assert_eq!(step_of(on_event(c.id, &ready, "start")).status, QuestStatus::Started);

            // Open chest only at starter NPC with chest item held
            let mut has_chest = MidQuestContext {
                status: QuestStatus::Started,
                level: c.min_level,
                active_npc_talk_id: c.recipient,
                ..Default::default()
            };
            has_chest.variables.insert("cond".to_owned(), "1".to_owned());
            has_chest.item_counts.insert(c.chest_item, 1);
            assert!(on_event(c.id, &has_chest, "open_chest").actions.is_empty());
            has_chest.active_npc_talk_id = c.starter;
            let opened = step_of(on_event(c.id, &has_chest, "open_chest"));
            assert_eq!(opened.takes, vec![(c.chest_item, 1)]);
            assert_eq!(opened.gives, vec![(c.inner_item, 1)]);
            assert_eq!(opened.variables.get("cond").map(String::as_str), Some("2"));

            // Finish only at recipient NPC
            let mut deliver = MidQuestContext {
                status: QuestStatus::Started,
                level: c.min_level,
                active_npc_talk_id: c.starter,
                ..Default::default()
            };
            deliver.variables.insert("cond".to_owned(), "2".to_owned());
            deliver.item_counts.insert(c.inner_item, 1);
            assert!(on_event(c.id, &deliver, "finish").actions.is_empty());
            deliver.active_npc_talk_id = c.recipient;
            let fin = step_of(on_event(c.id, &deliver, "finish"));
            assert_eq!(fin.takes, vec![(c.inner_item, 1)]);
            assert_eq!(fin.gives, vec![(c.reward_item, 1)]);
            assert_eq!(fin.status, QuestStatus::Completed);

            // Abort reclaims inner quest item but preserves unopened fishing chest
            let m = meta(c.id).unwrap();
            assert_eq!(m.quest_items, &[c.inner_item]);
            assert!(!m.quest_items.contains(&c.chest_item));

            // can_talk hides unstarted quests when under-level, completed, or missing prerequisite
            assert!(!can_talk(c.id, &no_prereq));
            assert!(can_talk(c.id, &ready));
            let completed = MidQuestContext {
                status: QuestStatus::Completed,
                level: c.min_level,
                completed_quests: vec![c.prereq_quest],
                ..Default::default()
            };
            assert!(!can_talk(c.id, &completed));
        }

        // Special bait can_talk gates on min_level & completion; finish link requires cond == 2
        let s50 = &SPECIAL_BAITS[0];
        let low50 = MidQuestContext { level: s50.min_level - 1, ..Default::default() };
        assert!(!can_talk(s50.id, &low50));
        let ok50 = MidQuestContext { level: s50.min_level, ..Default::default() };
        assert!(can_talk(s50.id, &ok50));
        let mut cond1_full = MidQuestContext {
            status: QuestStatus::Started,
            level: s50.min_level,
            active_npc_talk_id: s50.starter,
            ..Default::default()
        };
        cond1_full.variables.insert("cond".to_owned(), "1".to_owned());
        cond1_full.item_counts.insert(s50.drop_item, 100);
        let html_c1 = on_talk(s50.id, &cond1_full, s50.starter).html.unwrap_or_default();
        assert!(!html_c1.contains("finish"), "cond == 1 must not show finish link");
    }
}
