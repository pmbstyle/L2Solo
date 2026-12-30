//! Pure-safe Rust engines for the Chronicle 4 Tutorial & Newbie Helper quest suite:
//! - `Q201`: Tutorial (Human Fighter)
//! - `Q202`: Tutorial (Human Mystic)
//! - `Q203`: Tutorial (Elf)
//! - `Q204`: Tutorial (Dark Elf)
//! - `Q205`: Tutorial (Orc)
//! - `Q206`: Tutorial (Dwarf)
//! - `Q207`: Tutorial: Guidebook
//! - `Q208`: Newbie Helper: Level 6 Gift
//! - `Q255`: Tutorial (unified multi-race introductory flow)
//!
//! Reference: public Chronicle 4 quest catalogs (https://l2hub.info/c4/quests).

use std::collections::BTreeMap;

use crate::beginner_reward;
use crate::declarative::QuestStatus;
use crate::mid_quest::{
    link, page, MidEventNpcs, MidQuestContext, MidQuestMeta, MidQuestOutcome, MidStepSpec,
    SOUND_ACCEPT, SOUND_FINISH, SOUND_ITEMGET, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[201, 202, 203, 204, 205, 206, 207, 208, 255];

// Spawned Gremlin template (`data/Npcs/Spawns/c4_mobius_monsters.json`, 80 spawns)
const GREMLIN: i32 = 5198;

// Newbie Helpers (`data/Npcs/Spawns/spawns.json`)
const HELPER_HUMAN_F: i32 = 7009;
const HELPER_HUMAN_M: i32 = 7019;
const HELPER_ELF: i32 = 7400;
const HELPER_DARK_ELF: i32 = 7131;
const HELPER_ORC: i32 = 7575;
const HELPER_DWARF: i32 = 7530;

// Starting village elders / masters (`data/Npcs/Spawns/spawns.json`)
const ROIEN: i32 = 7008;
const GALLINT: i32 = 7017;
const NERUPA: i32 = 7370;
const MITRAELL: i32 = 7129;
const KAKAI: i32 = 7565;
const LAFERON: i32 = 7528;

// Starting village Newbie Guides (`data/Npcs/Spawns/spawns.json`)
const GUIDE_HUMAN: i32 = 7598;
const GUIDE_ELF: i32 = 7599;
const GUIDE_DARK_ELF: i32 = 7600;
const GUIDE_ORC: i32 = 7602;
const GUIDE_DWARF: i32 = 7601;

// Tutorial quest & starter items
const BLUE_GEMSTONE: i32 = 6353;
const REC_HUMAN_FIGHTER: i32 = 1067;
const REC_HUMAN_MYSTIC: i32 = 1068;
const LEAF_MOTHER_TREE: i32 = 1069;
const BLOOD_OF_MITRAELL: i32 = 1070;
const VOUCHER_OF_FLAME: i32 = 1496;
const LICENSE_OF_MINER: i32 = 1498;
const TUTORIAL_GUIDE: i32 = 5588;
const LESSER_HEALING_POTION: i32 = 1060;

const TUTORIAL_EXP: i64 = 100;
const TUTORIAL_SP: i64 = 50;
const BEGINNER_SOULSHOT_QTY: i64 = 200;
const BEGINNER_SPIRITSHOT_QTY: i64 = 100;
const HEALING_POTION_QTY: i64 = 100;

const ALL_HELPERS: &[i32] = &[
    HELPER_HUMAN_F,
    HELPER_HUMAN_M,
    HELPER_ELF,
    HELPER_DARK_ELF,
    HELPER_ORC,
    HELPER_DWARF,
];
const ALL_ELDERS: &[i32] = &[ROIEN, GALLINT, NERUPA, MITRAELL, KAKAI, LAFERON];
const ALL_GUIDES: &[i32] = &[
    GUIDE_HUMAN,
    GUIDE_ELF,
    GUIDE_DARK_ELF,
    GUIDE_ORC,
    GUIDE_DWARF,
];
const ALL_Q208_NPCS: &[i32] = &[
    GUIDE_HUMAN,
    GUIDE_ELF,
    GUIDE_DARK_ELF,
    GUIDE_ORC,
    GUIDE_DWARF,
    HELPER_HUMAN_F,
    HELPER_HUMAN_M,
    HELPER_ELF,
    HELPER_DARK_ELF,
    HELPER_ORC,
    HELPER_DWARF,
];
const ALL_Q255_NPCS: &[i32] = &[
    HELPER_HUMAN_F,
    HELPER_HUMAN_M,
    HELPER_ELF,
    HELPER_DARK_ELF,
    HELPER_ORC,
    HELPER_DWARF,
    ROIEN,
    GALLINT,
    NERUPA,
    MITRAELL,
    KAKAI,
    LAFERON,
    GUIDE_HUMAN,
    GUIDE_ELF,
    GUIDE_DARK_ELF,
    GUIDE_ORC,
    GUIDE_DWARF,
];
const GREMLIN_MOBS: &[i32] = &[GREMLIN];

// Blue Gemstone (6353) is intentionally excluded from quest_items so aborting one tutorial
// quest never wipes a tradeable gemstone needed by another active tutorial quest.
const Q201_START: &[i32] = &[HELPER_HUMAN_F];
const Q201_NPCS: &[i32] = &[HELPER_HUMAN_F, ROIEN, GUIDE_HUMAN];
const Q201_ITEMS: &[i32] = &[REC_HUMAN_FIGHTER];

const Q202_START: &[i32] = &[HELPER_HUMAN_M];
const Q202_NPCS: &[i32] = &[HELPER_HUMAN_M, GALLINT, GUIDE_HUMAN];
const Q202_ITEMS: &[i32] = &[REC_HUMAN_MYSTIC];

const Q203_START: &[i32] = &[HELPER_ELF];
const Q203_NPCS: &[i32] = &[HELPER_ELF, NERUPA, GUIDE_ELF];
const Q203_ITEMS: &[i32] = &[LEAF_MOTHER_TREE];

const Q204_START: &[i32] = &[HELPER_DARK_ELF];
const Q204_NPCS: &[i32] = &[HELPER_DARK_ELF, MITRAELL, GUIDE_DARK_ELF];
const Q204_ITEMS: &[i32] = &[BLOOD_OF_MITRAELL];

const Q205_START: &[i32] = &[HELPER_ORC];
const Q205_NPCS: &[i32] = &[HELPER_ORC, GUIDE_ORC, KAKAI];

const Q206_START: &[i32] = &[HELPER_DWARF];
const Q206_NPCS: &[i32] = &[HELPER_DWARF, LAFERON, GUIDE_DWARF];
const Q206_ITEMS: &[i32] = &[LICENSE_OF_MINER];

const Q255_ITEMS: &[i32] = &[
    REC_HUMAN_FIGHTER,
    REC_HUMAN_MYSTIC,
    LEAF_MOTHER_TREE,
    BLOOD_OF_MITRAELL,
    VOUCHER_OF_FLAME,
    LICENSE_OF_MINER,
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct TutorialTrack {
    race: i32,
    helper: i32,
    elder: i32,
    elder_name: &'static str,
    guide: i32,
    token: i32,
    token_name: &'static str,
}

const TRACK_HUMAN_F: TutorialTrack = TutorialTrack {
    race: 0,
    helper: HELPER_HUMAN_F,
    elder: ROIEN,
    elder_name: "Grand Master Roien",
    guide: GUIDE_HUMAN,
    token: REC_HUMAN_FIGHTER,
    token_name: "Recommendation",
};
const TRACK_HUMAN_M: TutorialTrack = TutorialTrack {
    race: 0,
    helper: HELPER_HUMAN_M,
    elder: GALLINT,
    elder_name: "Grand Magister Gallint",
    guide: GUIDE_HUMAN,
    token: REC_HUMAN_MYSTIC,
    token_name: "Recommendation",
};
const TRACK_ELF: TutorialTrack = TutorialTrack {
    race: 1,
    helper: HELPER_ELF,
    elder: NERUPA,
    elder_name: "Nerupa",
    guide: GUIDE_ELF,
    token: LEAF_MOTHER_TREE,
    token_name: "Leaf of the Mother Tree",
};
const TRACK_DARK_ELF: TutorialTrack = TutorialTrack {
    race: 2,
    helper: HELPER_DARK_ELF,
    elder: MITRAELL,
    elder_name: "Hierarch Mitraell",
    guide: GUIDE_DARK_ELF,
    token: BLOOD_OF_MITRAELL,
    token_name: "Blood of Mitraell",
};
const TRACK_ORC: TutorialTrack = TutorialTrack {
    race: 3,
    helper: HELPER_ORC,
    elder: KAKAI,
    elder_name: "Flame Lord Kakai",
    guide: GUIDE_ORC,
    token: VOUCHER_OF_FLAME,
    token_name: "Voucher of Flame",
};
const TRACK_DWARF: TutorialTrack = TutorialTrack {
    race: 4,
    helper: HELPER_DWARF,
    elder: LAFERON,
    elder_name: "Foreman Laferon",
    guide: GUIDE_DWARF,
    token: LICENSE_OF_MINER,
    token_name: "License of Miner",
};

fn track_for_player(race: i32, class_id: i32) -> Option<TutorialTrack> {
    match race {
        0 if beginner_reward::is_mage(class_id, 0, false) => Some(TRACK_HUMAN_M),
        0 => Some(TRACK_HUMAN_F),
        1 => Some(TRACK_ELF),
        2 => Some(TRACK_DARK_ELF),
        3 => Some(TRACK_ORC),
        4 => Some(TRACK_DWARF),
        _ => None,
    }
}

fn race_quest_track(id: i32) -> Option<TutorialTrack> {
    match id {
        201 => Some(TRACK_HUMAN_F),
        202 => Some(TRACK_HUMAN_M),
        203 => Some(TRACK_ELF),
        204 => Some(TRACK_DARK_ELF),
        205 => Some(TRACK_ORC),
        206 => Some(TRACK_DWARF),
        _ => None,
    }
}

fn matches_race_quest(id: i32, ctx: &MidQuestContext) -> bool {
    let Some(t) = race_quest_track(id) else {
        return false;
    };
    if ctx.race != t.race {
        return false;
    }
    match id {
        201 => !beginner_reward::is_mage(ctx.class_id, 0, false),
        202 => beginner_reward::is_mage(ctx.class_id, 0, false),
        _ => true,
    }
}

fn beginner_shot_reward(ctx: &MidQuestContext) -> (i32, i64, &'static str) {
    if beginner_reward::is_mage(ctx.class_id, ctx.race, true) {
        (
            beginner_reward::SPIRITSHOT,
            BEGINNER_SPIRITSHOT_QTY,
            "Spiritshot: No Grade for Beginners",
        )
    } else {
        (
            beginner_reward::SOULSHOT,
            BEGINNER_SOULSHOT_QTY,
            "Soulshot: No Grade for Beginners",
        )
    }
}

fn step_spec(
    takes: Vec<(i32, i64)>,
    gives: Vec<(i32, i64)>,
    exp: i64,
    sp: i64,
    status: QuestStatus,
    cond: i32,
) -> MidStepSpec {
    let mut variables = BTreeMap::new();
    variables.insert("cond".to_owned(), cond.to_string());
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

pub fn meta(id: i32) -> Option<MidQuestMeta> {
    let (name, npcs, start_npcs, kill_npcs, quest_items, has_on_kill) = match id {
        201 => (
            "Tutorial (Human Fighter)",
            Q201_NPCS,
            Q201_START,
            GREMLIN_MOBS,
            Q201_ITEMS,
            true,
        ),
        202 => (
            "Tutorial (Human Mystic)",
            Q202_NPCS,
            Q202_START,
            &[][..],
            Q202_ITEMS,
            false,
        ),
        203 => (
            "Tutorial (Elf)",
            Q203_NPCS,
            Q203_START,
            &[][..],
            Q203_ITEMS,
            false,
        ),
        204 => (
            "Tutorial (Dark Elf)",
            Q204_NPCS,
            Q204_START,
            &[][..],
            Q204_ITEMS,
            false,
        ),
        205 => (
            "Tutorial (Orc)",
            Q205_NPCS,
            Q205_START,
            &[][..],
            &[][..],
            false,
        ),
        206 => (
            "Tutorial (Dwarf)",
            Q206_NPCS,
            Q206_START,
            &[][..],
            Q206_ITEMS,
            false,
        ),
        207 => (
            "Tutorial: Guidebook",
            ALL_HELPERS,
            ALL_HELPERS,
            &[][..],
            &[][..],
            false,
        ),
        208 => (
            "Newbie Helper: Level 6 Gift",
            ALL_Q208_NPCS,
            ALL_Q208_NPCS,
            &[][..],
            &[][..],
            false,
        ),
        255 => (
            "Tutorial",
            ALL_Q255_NPCS,
            ALL_HELPERS,
            GREMLIN_MOBS,
            Q255_ITEMS,
            true,
        ),
        _ => return None,
    };
    Some(MidQuestMeta {
        id,
        name,
        npcs,
        start_npcs,
        kill_npcs,
        quest_items,
        quest_spawns: &[],
        has_on_kill,
        has_on_abort: !quest_items.is_empty(),
        needs_adena_rate: false,
        needs_nearby_talk_npc: false,
        needs_active_npc_talk: true,
        needs_owned_spawns: false,
        needs_pk_and_sin_eater: false,
        needs_active_quest_count: false,
    })
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    match id {
        201 => match event {
            "start" | "deliver_gem" => MidEventNpcs::One(HELPER_HUMAN_F),
            "finish" => MidEventNpcs::One(ROIEN),
            _ => MidEventNpcs::None,
        },
        202..=204 | 206 => {
            let t = race_quest_track(id).expect("race track");
            match event {
                "start" => MidEventNpcs::One(t.helper),
                "finish" => MidEventNpcs::One(t.elder),
                _ => MidEventNpcs::None,
            }
        }
        205 => match event {
            "start" => MidEventNpcs::One(HELPER_ORC),
            "guide_ack" => MidEventNpcs::One(GUIDE_ORC),
            "finish" => MidEventNpcs::One(KAKAI),
            _ => MidEventNpcs::None,
        },
        207 => match event {
            "start" | "claim" => MidEventNpcs::Many(ALL_HELPERS),
            _ => MidEventNpcs::None,
        },
        208 => match event {
            "start" | "claim" => MidEventNpcs::Many(ALL_Q208_NPCS),
            _ => MidEventNpcs::None,
        },
        255 => match event {
            "start" | "deliver_gem" => MidEventNpcs::Many(ALL_HELPERS),
            "elder_turnin" => MidEventNpcs::Many(ALL_ELDERS),
            "finish" => MidEventNpcs::Many(ALL_GUIDES),
            _ => MidEventNpcs::None,
        },
        _ => MidEventNpcs::None,
    }
}

pub fn can_talk(id: i32, ctx: &MidQuestContext) -> bool {
    match id {
        201..=206 => ctx.is_started() || ctx.is_completed() || matches_race_quest(id, ctx),
        207 | 208 => true,
        255 => ctx.is_started() || ctx.is_completed() || track_for_player(ctx.race, ctx.class_id).is_some(),
        _ => false,
    }
}

fn q201_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if ctx.is_completed() {
        return if npc_id == GUIDE_HUMAN || npc_id == HELPER_HUMAN_F {
            MidQuestOutcome::html_only(page(
                "Tutorial (Human Fighter)",
                "You have completed your Human Fighter orientation.",
                "",
            ))
        } else {
            MidQuestOutcome::none()
        };
    }
    if !ctx.is_started() {
        if npc_id != HELPER_HUMAN_F || !matches_race_quest(201, ctx) {
            return MidQuestOutcome::none();
        }
        return MidQuestOutcome::html_only(page(
            "Tutorial (Human Fighter)",
            "Defeat a Gremlin nearby and bring back a Blue Gemstone to earn your recommendation.",
            &link(201, "start", "Begin Human Fighter tutorial"),
        ));
    }
    match (npc_id, ctx.cond()) {
        (HELPER_HUMAN_F, 1 | 2) if ctx.count(BLUE_GEMSTONE) >= 1 => MidQuestOutcome::html_only(page(
            "Tutorial (Human Fighter)",
            "Well done! Deliver this Recommendation to Grand Master Roien in Talking Island Village.",
            &link(201, "deliver_gem", "Hand over Blue Gemstone"),
        )),
        (HELPER_HUMAN_F, 1 | 2) => MidQuestOutcome::html_only(page(
            "Tutorial (Human Fighter)",
            "Hunt a Gremlin outside the training hall and return with a Blue Gemstone.",
            "",
        )),
        (ROIEN, 3) if ctx.count(REC_HUMAN_FIGHTER) >= 1 => MidQuestOutcome::html_only(page(
            "Tutorial (Human Fighter)",
            "So you have completed your first task. Present the Recommendation for your starting supplies.",
            &link(201, "finish", "Present Recommendation"),
        )),
        (GUIDE_HUMAN, _) => MidQuestOutcome::html_only(page(
            "Tutorial (Human Fighter)",
            "Follow the Newbie Helper's instructions, then report to Grand Master Roien.",
            "",
        )),
        _ => MidQuestOutcome::none(),
    }
}

fn q201_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    match event {
        "start" => {
            if ctx.active_npc_talk_id != HELPER_HUMAN_F
                || ctx.is_started()
                || ctx.is_completed()
                || !matches_race_quest(201, ctx)
            {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, 1))
                .sound(SOUND_ACCEPT);
            out.with_html(page(
                "Tutorial (Human Fighter)",
                "Defeat a Gremlin and bring me a Blue Gemstone.",
                "",
            ))
        }
        "deliver_gem" => {
            if ctx.active_npc_talk_id != HELPER_HUMAN_F
                || !ctx.is_started()
                || !matches!(ctx.cond(), 1 | 2)
                || ctx.count(BLUE_GEMSTONE) < 1
            {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(BLUE_GEMSTONE, 1)],
                vec![(REC_HUMAN_FIGHTER, 1)],
                0,
                0,
                QuestStatus::Started,
                3,
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Tutorial (Human Fighter)",
                "Take this Recommendation to Grand Master Roien.",
                "",
            ))
        }
        "finish" => {
            if ctx.active_npc_talk_id != ROIEN
                || !ctx.is_started()
                || ctx.cond() != 3
                || ctx.count(REC_HUMAN_FIGHTER) < 1
            {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(REC_HUMAN_FIGHTER, 1)],
                vec![(beginner_reward::SOULSHOT, BEGINNER_SOULSHOT_QTY)],
                TUTORIAL_EXP,
                TUTORIAL_SP,
                QuestStatus::Completed,
                3,
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                "Tutorial (Human Fighter)",
                "Welcome to Talking Island Village. Use these Soulshots wisely.",
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn simple_race_on_talk(id: i32, t: TutorialTrack, name: &str, ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if ctx.is_completed() {
        return if npc_id == t.guide || npc_id == t.helper {
            MidQuestOutcome::html_only(page(name, "You have completed your starting orientation.", ""))
        } else {
            MidQuestOutcome::none()
        };
    }
    if !ctx.is_started() {
        if npc_id != t.helper || !matches_race_quest(id, ctx) {
            return MidQuestOutcome::none();
        }
        return MidQuestOutcome::html_only(page(
            name,
            &format!("Take this {} to {} to begin your journey.", t.token_name, t.elder_name),
            &link(id, "start", &format!("Accept {name}")),
        ));
    }
    if npc_id == t.elder && ctx.cond() == 1 && ctx.count(t.token) >= 1 {
        return MidQuestOutcome::html_only(page(
            name,
            &format!("You carry the {}. Present it to complete your orientation.", t.token_name),
            &link(id, "finish", &format!("Present {}", t.token_name)),
        ));
    }
    if npc_id == t.guide {
        return MidQuestOutcome::html_only(page(
            name,
            &format!("Bring your {} to {}.", t.token_name, t.elder_name),
            "",
        ));
    }
    MidQuestOutcome::none()
}

fn simple_race_on_event(id: i32, t: TutorialTrack, name: &str, ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    match event {
        "start" => {
            if ctx.active_npc_talk_id != t.helper
                || ctx.is_started()
                || ctx.is_completed()
                || !matches_race_quest(id, ctx)
            {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                vec![(t.token, 1)],
                0,
                0,
                QuestStatus::Started,
                1,
            ))
            .sound(SOUND_ACCEPT);
            out.with_html(page(
                name,
                &format!("Deliver this {} to {}.", t.token_name, t.elder_name),
                "",
            ))
        }
        "finish" => {
            if ctx.active_npc_talk_id != t.elder
                || !ctx.is_started()
                || ctx.cond() != 1
                || ctx.count(t.token) < 1
            {
                return MidQuestOutcome::none();
            }
            let (shot_id, shot_qty, shot_name) = beginner_shot_reward(ctx);
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(t.token, 1)],
                vec![(shot_id, shot_qty)],
                TUTORIAL_EXP,
                TUTORIAL_SP,
                QuestStatus::Completed,
                1,
            ))
            .sound(SOUND_FINISH);
            out.with_html(page(
                name,
                &format!("Welcome, adventurer. Take these {shot_qty} {shot_name}."),
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

// Chronicle 4 Q205 is a guidance-only Orc Newbie Guide routing step (no mobs, items, or EXP/SP).
fn q205_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if ctx.is_completed() {
        return if npc_id == GUIDE_ORC || npc_id == HELPER_ORC {
            MidQuestOutcome::html_only(page(
                "Tutorial (Orc)",
                "You have already completed your Orc orientation.",
                "",
            ))
        } else {
            MidQuestOutcome::none()
        };
    }
    if !ctx.is_started() {
        if npc_id != HELPER_ORC || !matches_race_quest(205, ctx) {
            return MidQuestOutcome::none();
        }
        return MidQuestOutcome::html_only(page(
            "Tutorial (Orc)",
            "Seek the Newbie Guide Tanai in Orc Village, then pay your respects to Flame Lord Kakai.",
            &link(205, "start", "Begin Orc tutorial"),
        ));
    }
    match (npc_id, ctx.cond()) {
        (GUIDE_ORC, 1) => MidQuestOutcome::html_only(page(
            "Tutorial (Orc)",
            "The village stands ready to instruct you. Report to Flame Lord Kakai now.",
            &link(205, "guide_ack", "Acknowledge guidance"),
        )),
        (KAKAI, 2) => MidQuestOutcome::html_only(page(
            "Tutorial (Orc)",
            "Your training begins under the protection of Pa'agrio.",
            &link(205, "finish", "Report to Flame Lord Kakai"),
        )),
        _ => MidQuestOutcome::none(),
    }
}

fn q205_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    match event {
        "start" => {
            if ctx.active_npc_talk_id != HELPER_ORC
                || ctx.is_started()
                || ctx.is_completed()
                || !matches_race_quest(205, ctx)
            {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, 1))
                .sound(SOUND_ACCEPT);
            out.with_html(page(
                "Tutorial (Orc)",
                "Speak with the Newbie Guide in Orc Village.",
                "",
            ))
        }
        "guide_ack" => {
            if ctx.active_npc_talk_id != GUIDE_ORC || !ctx.is_started() || ctx.cond() != 1 {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, 2))
                .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Tutorial (Orc)",
                "Go report to Flame Lord Kakai.",
                "",
            ))
        }
        "finish" => {
            if ctx.active_npc_talk_id != KAKAI || !ctx.is_started() || ctx.cond() != 2 {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Completed, 2))
                .sound(SOUND_FINISH);
            out.with_html(page(
                "Tutorial (Orc)",
                "Go forth and bring honor to the Orc tribes.",
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q207_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !ALL_HELPERS.contains(&npc_id) {
        return MidQuestOutcome::none();
    }
    if ctx.is_completed() {
        return MidQuestOutcome::html_only(page(
            "Tutorial: Guidebook",
            "You have already received your Tutorial Guide.",
            "",
        ));
    }
    MidQuestOutcome::html_only(page(
        "Tutorial: Guidebook",
        "Take a Tutorial Guide to keep essential travel and combat tips close at hand.",
        &link(207, "claim", "Claim Tutorial Guide"),
    ))
}

fn q207_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    if !ALL_HELPERS.contains(&ctx.active_npc_talk_id) {
        return MidQuestOutcome::none();
    }
    if event == "start" {
        return q207_on_talk(ctx, ctx.active_npc_talk_id);
    }
    if event != "claim" || ctx.is_completed() {
        return MidQuestOutcome::none();
    }
    let gives = if ctx.count(TUTORIAL_GUIDE) == 0 {
        vec![(TUTORIAL_GUIDE, 1)]
    } else {
        Vec::new()
    };
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(Vec::new(), gives, 0, 0, QuestStatus::Completed, 1))
        .sound(SOUND_FINISH);
    out.with_html(page(
        "Tutorial: Guidebook",
        "Consult your Tutorial Guide whenever you need help.",
        "",
    ))
}

fn q208_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !ALL_Q208_NPCS.contains(&npc_id) {
        return MidQuestOutcome::none();
    }
    if ctx.is_completed() {
        return MidQuestOutcome::html_only(page(
            "Newbie Helper: Level 6 Gift",
            "You have already claimed your level 6 beginner shots.",
            "",
        ));
    }
    if ctx.level < 6 {
        return MidQuestOutcome::html_only(page(
            "Newbie Helper: Level 6 Gift",
            "Return once you reach level 6 to receive your beginner shots.",
            "",
        ));
    }
    let (_, qty, name) = beginner_shot_reward(ctx);
    MidQuestOutcome::html_only(page(
        "Newbie Helper: Level 6 Gift",
        &format!("Congratulations on reaching level 6! Claim {qty} {name}."),
        &link(208, "claim", "Claim level 6 beginner shots"),
    ))
}

fn q208_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    if !ALL_Q208_NPCS.contains(&ctx.active_npc_talk_id) {
        return MidQuestOutcome::none();
    }
    if event == "start" {
        return q208_on_talk(ctx, ctx.active_npc_talk_id);
    }
    if event != "claim" || ctx.is_completed() || ctx.level < 6 {
        return MidQuestOutcome::none();
    }
    let (shot_id, shot_qty, shot_name) = beginner_shot_reward(ctx);
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(shot_id, shot_qty)],
        0,
        0,
        QuestStatus::Completed,
        1,
    ))
    .sound(SOUND_FINISH);
    out.with_html(page(
        "Newbie Helper: Level 6 Gift",
        &format!("Take these {shot_qty} {shot_name} and continue your adventures."),
        "",
    ))
}

fn q255_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    let Some(track) = track_for_player(ctx.race, ctx.class_id) else {
        return MidQuestOutcome::none();
    };
    if ctx.is_completed() {
        return if npc_id == track.guide {
            MidQuestOutcome::html_only(page(
                "Tutorial",
                "You have completed your starting tutorial. Safe travels!",
                "",
            ))
        } else {
            MidQuestOutcome::none()
        };
    }
    if !ctx.is_started() {
        if npc_id != track.helper {
            return MidQuestOutcome::none();
        }
        return MidQuestOutcome::html_only(page(
            "Tutorial",
            "Welcome to Lineage II. Defeat a Gremlin to recover a Blue Gemstone and begin your training.",
            &link(255, "start", "Start Tutorial"),
        ));
    }
    match (ctx.cond(), npc_id) {
        (1 | 2, id) if id == track.helper && ctx.count(BLUE_GEMSTONE) >= 1 => {
            MidQuestOutcome::html_only(page(
                "Tutorial",
                &format!(
                    "Well done. Take this {} to {}.",
                    track.token_name, track.elder_name
                ),
                &link(255, "deliver_gem", "Deliver Blue Gemstone"),
            ))
        }
        (1 | 2, id) if id == track.helper => MidQuestOutcome::html_only(page(
            "Tutorial",
            "Hunt a Gremlin nearby until you find a Blue Gemstone.",
            "",
        )),
        (3, id) if id == track.elder && ctx.count(track.token) >= 1 => MidQuestOutcome::html_only(
            page(
                "Tutorial",
                &format!(
                    "Present your {} to receive beginner supplies and guidance.",
                    track.token_name
                ),
                &link(255, "elder_turnin", &format!("Present {}", track.token_name)),
            ),
        ),
        (4, id) if id == track.guide => MidQuestOutcome::html_only(page(
            "Tutorial",
            "I am your village Newbie Guide. Complete your orientation here whenever you are ready.",
            &link(255, "finish", "Finish Tutorial"),
        )),
        _ => MidQuestOutcome::none(),
    }
}

fn q255_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let Some(track) = track_for_player(ctx.race, ctx.class_id) else {
        return MidQuestOutcome::none();
    };
    match event {
        "start" => {
            if ctx.active_npc_talk_id != track.helper || ctx.is_started() || ctx.is_completed() {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, 1))
                .sound(SOUND_ACCEPT);
            out.with_html(page(
                "Tutorial",
                "Defeat a Gremlin and bring me a Blue Gemstone.",
                "",
            ))
        }
        "deliver_gem" => {
            if ctx.active_npc_talk_id != track.helper
                || !ctx.is_started()
                || !matches!(ctx.cond(), 1 | 2)
                || ctx.count(BLUE_GEMSTONE) < 1
            {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(BLUE_GEMSTONE, 1)],
                vec![(track.token, 1)],
                0,
                0,
                QuestStatus::Started,
                3,
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Tutorial",
                &format!(
                    "Carry this {} to {}.",
                    track.token_name, track.elder_name
                ),
                "",
            ))
        }
        "elder_turnin" => {
            if ctx.active_npc_talk_id != track.elder
                || !ctx.is_started()
                || ctx.cond() != 3
                || ctx.count(track.token) < 1
            {
                return MidQuestOutcome::none();
            }
            let (shot_id, shot_qty, shot_name) = beginner_shot_reward(ctx);
            let mut gives = vec![
                (shot_id, shot_qty),
                (LESSER_HEALING_POTION, HEALING_POTION_QTY),
            ];
            if ctx.count(TUTORIAL_GUIDE) == 0 {
                gives.push((TUTORIAL_GUIDE, 1));
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(track.token, 1)],
                gives,
                TUTORIAL_EXP,
                TUTORIAL_SP,
                QuestStatus::Started,
                4,
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Tutorial",
                &format!(
                    "Take these {shot_qty} {shot_name} and {HEALING_POTION_QTY} Lesser Healing Potions, then visit the Newbie Guide."
                ),
                "",
            ))
        }
        "finish" => {
            if ctx.active_npc_talk_id != track.guide || !ctx.is_started() || ctx.cond() != 4 {
                return MidQuestOutcome::none();
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(Vec::new(), Vec::new(), 0, 0, QuestStatus::Completed, 4))
                .sound(SOUND_FINISH);
            out.with_html(page(
                "Tutorial",
                "Your orientation is complete. May your adventures prosper!",
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn gremlin_blue_gem_drop(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !ctx.is_started()
        || !matches!(ctx.cond(), 1 | 2)
        || npc_id != GREMLIN
        || ctx.count(BLUE_GEMSTONE) >= 1
    {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(BLUE_GEMSTONE, 1)],
        0,
        0,
        QuestStatus::Started,
        2,
    ))
    .sound(SOUND_ITEMGET);
    out
}

pub fn on_talk(id: i32, ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    match id {
        201 => q201_on_talk(ctx, npc_id),
        202..=204 | 206 => {
            let t = race_quest_track(id).expect("race track");
            let name = meta(id).expect("meta").name;
            simple_race_on_talk(id, t, name, ctx, npc_id)
        }
        205 => q205_on_talk(ctx, npc_id),
        207 => q207_on_talk(ctx, npc_id),
        208 => q208_on_talk(ctx, npc_id),
        255 => q255_on_talk(ctx, npc_id),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_event(id: i32, ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    match id {
        201 => q201_on_event(ctx, event),
        202..=204 | 206 => {
            let t = race_quest_track(id).expect("race track");
            let name = meta(id).expect("meta").name;
            simple_race_on_event(id, t, name, ctx, event)
        }
        205 => q205_on_event(ctx, event),
        207 => q207_on_event(ctx, event),
        208 => q208_on_event(ctx, event),
        255 => q255_on_event(ctx, event),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_kill(id: i32, ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    match id {
        201 | 255 => gremlin_blue_gem_drop(ctx, npc_id),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_abort(id: i32, _ctx: &MidQuestContext) -> MidQuestOutcome {
    let Some(m) = meta(id) else {
        return MidQuestOutcome::none();
    };
    if m.quest_items.is_empty() {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.abandon(m.quest_items);
    out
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
    fn tutorial_quests_enforce_race_class_and_level_gates() {
        // Q201 rejects Human Mystic; accepts Human Fighter
        let h_mystic = MidQuestContext {
            race: 0,
            class_id: 10,
            level: 1,
            active_npc_talk_id: HELPER_HUMAN_F,
            ..Default::default()
        };
        assert!(!can_talk(201, &h_mystic));
        assert!(on_event(201, &h_mystic, "start").actions.is_empty());

        let h_fighter = MidQuestContext {
            race: 0,
            class_id: 0,
            level: 1,
            active_npc_talk_id: HELPER_HUMAN_F,
            ..Default::default()
        };
        assert_eq!(step_of(on_event(201, &h_fighter, "start")).status, QuestStatus::Started);

        // Q202 accepts Human Mystic; rejects Human Fighter
        assert!(can_talk(202, &h_mystic));
        assert!(!can_talk(202, &h_fighter));

        // Q208 rejects Lv 5, grants Soulshots to Orc Mystic and Spiritshots to Elf Mystic at Lv 6
        let lv5 = MidQuestContext {
            race: 1,
            class_id: 25,
            level: 5,
            active_npc_talk_id: GUIDE_ELF,
            ..Default::default()
        };
        assert!(on_event(208, &lv5, "claim").actions.is_empty());

        let orc_m = MidQuestContext {
            race: 3,
            class_id: 49,
            level: 6,
            active_npc_talk_id: GUIDE_ORC,
            ..Default::default()
        };
        assert_eq!(
            step_of(on_event(208, &orc_m, "claim")).gives,
            vec![(beginner_reward::SOULSHOT, 200)]
        );

        let elf_m = MidQuestContext {
            race: 1,
            class_id: 25,
            level: 6,
            active_npc_talk_id: GUIDE_ELF,
            ..Default::default()
        };
        assert_eq!(
            step_of(on_event(208, &elf_m, "claim")).gives,
            vec![(beginner_reward::SPIRITSHOT, 100)]
        );
    }

    #[test]
    fn q255_master_tutorial_completes_for_every_starting_track() {
        for (race, class_id, expected_shot, expected_qty) in [
            (0, 0, beginner_reward::SOULSHOT, 200),
            (0, 10, beginner_reward::SPIRITSHOT, 100),
            (1, 18, beginner_reward::SOULSHOT, 200),
            (2, 38, beginner_reward::SPIRITSHOT, 100),
            (3, 49, beginner_reward::SOULSHOT, 200),
            (4, 53, beginner_reward::SOULSHOT, 200),
        ] {
            let t = track_for_player(race, class_id).unwrap();
            let mut ctx = MidQuestContext {
                race,
                class_id,
                level: 1,
                active_npc_talk_id: t.helper,
                ..Default::default()
            };
            let s0 = step_of(on_event(255, &ctx, "start"));
            assert_eq!(s0.status, QuestStatus::Started);
            ctx.status = QuestStatus::Started;
            ctx.variables.insert("cond".to_owned(), "1".to_owned());

            // Wrong mob does not drop gemstone; Gremlin 5198 does
            assert!(on_kill(255, &ctx, 9999).actions.is_empty());
            let s1 = step_of(on_kill(255, &ctx, GREMLIN));
            assert_eq!(s1.gives, vec![(BLUE_GEMSTONE, 1)]);
            ctx.variables.insert("cond".to_owned(), "2".to_owned());
            ctx.item_counts.insert(BLUE_GEMSTONE, 1);

            let s2 = step_of(on_event(255, &ctx, "deliver_gem"));
            assert_eq!(s2.takes, vec![(BLUE_GEMSTONE, 1)]);
            assert_eq!(s2.gives, vec![(t.token, 1)]);
            ctx.variables.insert("cond".to_owned(), "3".to_owned());
            ctx.item_counts.remove(&BLUE_GEMSTONE);
            ctx.item_counts.insert(t.token, 1);

            ctx.active_npc_talk_id = t.elder;
            let s3 = step_of(on_event(255, &ctx, "elder_turnin"));
            assert_eq!(s3.takes, vec![(t.token, 1)]);
            assert_eq!(
                s3.gives,
                vec![
                    (expected_shot, expected_qty),
                    (LESSER_HEALING_POTION, 100),
                    (TUTORIAL_GUIDE, 1),
                ]
            );
            assert_eq!((s3.exp, s3.sp), (TUTORIAL_EXP, TUTORIAL_SP));
            ctx.variables.insert("cond".to_owned(), "4".to_owned());

            ctx.active_npc_talk_id = t.guide;
            let s4 = step_of(on_event(255, &ctx, "finish"));
            assert_eq!(s4.status, QuestStatus::Completed);
        }

        // Verify swapped NPC ID fixes (Elf 7400, Dark Elf 7131, Orc 7575/7602, Dwarf 7530/7601)
        assert_eq!((TRACK_ELF.helper, TRACK_ELF.guide), (7400, 7599));
        assert_eq!((TRACK_DARK_ELF.helper, TRACK_DARK_ELF.guide), (7131, 7600));
        assert_eq!((TRACK_ORC.helper, TRACK_ORC.guide), (7575, 7602));
        assert_eq!((TRACK_DWARF.helper, TRACK_DWARF.guide), (7530, 7601));

        // Blue Gemstone recovery & abort safety: pre-held at cond=1, re-drop at cond=2, preserved on abort
        let mut gem_ctx = MidQuestContext {
            status: QuestStatus::Started,
            race: 0,
            class_id: 0,
            level: 1,
            active_npc_talk_id: HELPER_HUMAN_F,
            ..Default::default()
        };
        gem_ctx.variables.insert("cond".to_owned(), "1".to_owned());
        gem_ctx.item_counts.insert(BLUE_GEMSTONE, 1);
        let deliver_c1 = step_of(on_event(255, &gem_ctx, "deliver_gem"));
        assert_eq!(deliver_c1.gives, vec![(REC_HUMAN_FIGHTER, 1)]);
        gem_ctx.variables.insert("cond".to_owned(), "2".to_owned());
        gem_ctx.item_counts.clear();
        assert_eq!(step_of(on_kill(201, &gem_ctx, GREMLIN)).gives, vec![(BLUE_GEMSTONE, 1)]);
        assert_eq!(step_of(on_kill(255, &gem_ctx, GREMLIN)).gives, vec![(BLUE_GEMSTONE, 1)]);
        assert!(!meta(201).unwrap().quest_items.contains(&BLUE_GEMSTONE));
        assert!(!meta(255).unwrap().quest_items.contains(&BLUE_GEMSTONE));

        // Q207 / Q208 "start" shows briefing with claim link without auto-completing
        let q207_brief = on_event(207, &gem_ctx, "start");
        assert!(q207_brief.actions.is_empty());
        assert!(q207_brief.html.unwrap_or_default().contains("bypass -h quest 207 claim"));
        let lv6 = MidQuestContext { level: 6, active_npc_talk_id: GUIDE_ORC, race: 3, class_id: 49, ..Default::default() };
        let q208_brief = on_event(208, &lv6, "start");
        assert!(q208_brief.actions.is_empty());
        assert!(q208_brief.html.unwrap_or_default().contains("bypass -h quest 208 claim"));
    }
}
