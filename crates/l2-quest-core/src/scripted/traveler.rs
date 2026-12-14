//! Traveler's Mark quests (`Q045..Q049`, formerly `TravelerRoute.js` + `Q045_ToTalkingIsland.js`).

use crate::declarative::QuestStatus;
use crate::scripted::{
    link, page, ScriptedContext, ScriptedMeta, ScriptedOutcome, COND_ONLY, SOUND_ACCEPT,
    SOUND_FINISH, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[45, 46, 47, 48, 49];

const GALLADUCCI: i32 = 7097;
const GENTLER: i32 = 7094;
const SANDRA: i32 = 7090;
const DUSTIN: i32 = 7116;

const MARK: i32 = 7570;
const ORDER1: i32 = 7563;
const HILT: i32 = 7568;
const ORDER2: i32 = 7564;
const POWDER: i32 = 7567;
const ORDER3: i32 = 7565;
const NECKLACE: i32 = 7566;

const NPCS: &[i32] = &[GALLADUCCI, GENTLER, SANDRA, DUSTIN];
const START_NPCS: &[i32] = &[GALLADUCCI];
const QUEST_ITEMS: &[i32] = &[ORDER1, ORDER2, ORDER3, HILT, POWDER, NECKLACE];
const RELEVANT_ITEMS: &[i32] = &[MARK, ORDER1, ORDER2, ORDER3, HILT, POWDER, NECKLACE];

struct TravelerCfg {
    id: i32,
    name: &'static str,
    race: i32,
    reward: i32,
    offer_text: &'static str,
    reject_text: &'static str,
    finish_text: &'static str,
}

const ROUTES: &[TravelerCfg] = &[
    TravelerCfg {
        id: 45,
        name: "To Talking Island",
        race: 0,
        reward: 7554,
        offer_text: "Will you travel to Talking Island?",
        reject_text: "This journey is for Humans with the Mark of Traveler.",
        finish_text: "Your passage to Talking Island is prepared.",
    },
    TravelerCfg {
        id: 46,
        name: "Once More In the Arms of the Mother Tree",
        race: 1,
        reward: 7555,
        offer_text: "Will you travel?",
        reject_text: "This journey requires the Mark of Traveler.",
        finish_text: "Your journey is prepared.",
    },
    TravelerCfg {
        id: 47,
        name: "Into the Dark Forest",
        race: 2,
        reward: 7556,
        offer_text: "Will you travel?",
        reject_text: "This journey requires the Mark of Traveler.",
        finish_text: "Your journey is prepared.",
    },
    TravelerCfg {
        id: 48,
        name: "To the Immortal Plateau",
        race: 3,
        reward: 7557,
        offer_text: "Will you travel?",
        reject_text: "This journey requires the Mark of Traveler.",
        finish_text: "Your journey is prepared.",
    },
    TravelerCfg {
        id: 49,
        name: "The Road Home",
        race: 4,
        reward: 7558,
        offer_text: "Will you travel?",
        reject_text: "This journey requires the Mark of Traveler.",
        finish_text: "Your journey is prepared.",
    },
];

fn find(id: i32) -> Option<&'static TravelerCfg> {
    ROUTES.iter().find(|r| r.id == id)
}

pub fn meta(id: i32) -> Option<ScriptedMeta> {
    let cfg = find(id)?;
    Some(ScriptedMeta {
        id: cfg.id,
        name: cfg.name,
        npcs: NPCS,
        start_npcs: START_NPCS,
        kill_npcs: &[],
        quest_items: QUEST_ITEMS,
        quest_spawns: &[],
        relevant_items: RELEVANT_ITEMS,
        var_keys: COND_ONLY,
        has_can_talk: true,
        has_on_kill: false,
        has_on_abort: false,
        needs_formal_cond: false,
        needs_equipped_weapon: false,
    })
}

pub fn event_npc(id: i32, event: &str) -> Option<i32> {
    find(id)?;
    match event {
        "start" | "order2" | "order3" | "reward" => Some(GALLADUCCI),
        "hilt" => Some(GENTLER),
        "powder" => Some(SANDRA),
        "necklace" => Some(DUSTIN),
        _ => None,
    }
}

pub fn can_talk(id: i32, ctx: &ScriptedContext) -> bool {
    let Some(cfg) = find(id) else {
        return false;
    };
    ctx.is_started() || ctx.is_completed() || ctx.race == cfg.race
}

pub fn on_event(id: i32, ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    let Some(cfg) = find(id) else {
        return ScriptedOutcome::none();
    };
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.race != cfg.race || ctx.level < 3 || !ctx.has(MARK) {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.give(ORDER1, 1)
            .set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page("Galladucci", "Take the order to Gentler.", ""));
    }
    let step = match event {
        "hilt" => Some((1, 2, ORDER1, HILT)),
        "order2" => Some((2, 3, HILT, ORDER2)),
        "powder" => Some((3, 4, ORDER2, POWDER)),
        "order3" => Some((4, 5, POWDER, ORDER3)),
        "necklace" => Some((5, 6, ORDER3, NECKLACE)),
        _ => None,
    };
    if let Some((need_cond, next_cond, take_id, give_id)) = step {
        if ctx.cond() == need_cond {
            let mut out = ScriptedOutcome::none();
            out.take_or_none(take_id)
                .give(give_id, 1)
                .set_cond(next_cond)
                .sound(SOUND_MIDDLE);
            return out.with_html(page("Quest", "Continue the delivery.", ""));
        }
    }
    if event == "reward" && ctx.cond() == 6 {
        if !ctx.has(NECKLACE) {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.take(MARK)
            .take(NECKLACE)
            .give(cfg.reward, 1)
            .sound(SOUND_FINISH)
            .exit(false);
        return out.with_html(page("Galladucci", cfg.finish_text, ""));
    }
    ScriptedOutcome::none()
}

pub fn on_talk(id: i32, ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    let Some(cfg) = find(id) else {
        return ScriptedOutcome::none();
    };
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Quest",
            "You have already completed this quest.",
            "",
        ));
    }
    if !ctx.is_started() {
        return if npc_id == GALLADUCCI && ctx.race == cfg.race && ctx.level >= 3 && ctx.has(MARK) {
            ScriptedOutcome::html_only(page(
                "Galladucci",
                cfg.offer_text,
                &link(cfg.id, "start", "Accept."),
            ))
        } else {
            ScriptedOutcome::html_only(page("Galladucci", cfg.reject_text, ""))
        };
    }
    let cond = ctx.cond();
    let mut out = ScriptedOutcome::none();
    if npc_id == GALLADUCCI
        && cond == 1
        && ctx.has(MARK)
        && !ctx.has(ORDER1)
        && !ctx.has(HILT)
    {
        out.give(ORDER1, 1);
    }
    let ev = match npc_id {
        GENTLER => Some("hilt"),
        SANDRA => Some("powder"),
        DUSTIN => Some("necklace"),
        _ => match cond {
            2 => Some("order2"),
            4 => Some("order3"),
            6 => Some("reward"),
            _ => None,
        },
    };
    let html = match ev {
        Some(e) => page("Quest", "Continue the delivery.", &link(cfg.id, e, "Continue.")),
        None => page("Galladucci", "Continue your deliveries.", ""),
    };
    out.with_html(html)
}
