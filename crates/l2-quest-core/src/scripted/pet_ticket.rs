//! Baby Pet Ticket quests (`Q042..Q044`, formerly `PetTicketQuest.js`).

use crate::declarative::QuestStatus;
use crate::scripted::{
    link, page, quest_drop_amount, ScriptedContext, ScriptedMeta, ScriptedOutcome, COND_ONLY,
    SOUND_ACCEPT, SOUND_FINISH, SOUND_ITEMGET, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[42, 43, 44];

struct PetTicketCfg {
    id: i32,
    name: &'static str,
    start_npc: i32,
    start_name: &'static str,
    partner_npc: i32,
    partner_name: &'static str,
    npcs: &'static [i32],
    start_npcs: &'static [i32],
    kill_npcs: &'static [i32],
    quest_items: &'static [i32],
    relevant_items: &'static [i32],
    required_item: i32,
    required_name: &'static str,
    fragment: i32,
    fragment_name: &'static str,
    map: i32,
    map_name: &'static str,
    reward: i32,
    min_level: i32,
}

const TICKETS: &[PetTicketCfg] = &[
    PetTicketCfg {
        id: 42,
        name: "Help the Uncle!",
        start_npc: 7828,
        start_name: "Waters",
        partner_npc: 7735,
        partner_name: "Sophya",
        npcs: &[7828, 7735],
        start_npcs: &[7828],
        kill_npcs: &[68, 266],
        quest_items: &[7548, 7549],
        relevant_items: &[291, 7548, 7549],
        required_item: 291,
        required_name: "Trident",
        fragment: 7548,
        fragment_name: "Map Piece",
        map: 7549,
        map_name: "Map",
        reward: 7583,
        min_level: 25,
    },
    PetTicketCfg {
        id: 43,
        name: "Help the Sister!",
        start_npc: 7829,
        start_name: "Cooper",
        partner_npc: 7097,
        partner_name: "Galladucci",
        npcs: &[7829, 7097],
        start_npcs: &[7829],
        kill_npcs: &[171, 197],
        quest_items: &[7550, 7551],
        relevant_items: &[220, 7550, 7551],
        required_item: 220,
        required_name: "Crafted Dagger",
        fragment: 7550,
        fragment_name: "Map Piece",
        map: 7551,
        map_name: "Map",
        reward: 7584,
        min_level: 26,
    },
    PetTicketCfg {
        id: 44,
        name: "Help the Son!",
        start_npc: 7827,
        start_name: "Lundy",
        partner_npc: 7505,
        partner_name: "Drikus",
        npcs: &[7827, 7505],
        start_npcs: &[7827],
        kill_npcs: &[919, 920, 921],
        quest_items: &[7552, 7553],
        relevant_items: &[168, 7552, 7553],
        required_item: 168,
        required_name: "Work Hammer",
        fragment: 7552,
        fragment_name: "Gemstone Fragment",
        map: 7553,
        map_name: "Gemstone",
        reward: 7585,
        min_level: 24,
    },
];

fn find(id: i32) -> Option<&'static PetTicketCfg> {
    TICKETS.iter().find(|t| t.id == id)
}

pub fn meta(id: i32) -> Option<ScriptedMeta> {
    let cfg = find(id)?;
    Some(ScriptedMeta {
        id: cfg.id,
        name: cfg.name,
        npcs: cfg.npcs,
        start_npcs: cfg.start_npcs,
        kill_npcs: cfg.kill_npcs,
        quest_items: cfg.quest_items,
        quest_spawns: &[],
        relevant_items: cfg.relevant_items,
        var_keys: COND_ONLY,
        has_can_talk: false,
        has_on_kill: true,
        has_on_abort: false,
        needs_formal_cond: false,
        needs_equipped_weapon: false,
    })
}

pub fn event_npc(id: i32, event: &str) -> Option<i32> {
    let cfg = find(id)?;
    match event {
        "start" | "weapon" | "map" | "reward" => Some(cfg.start_npc),
        "partner" => Some(cfg.partner_npc),
        _ => None,
    }
}

pub fn on_event(id: i32, ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    let Some(cfg) = find(id) else {
        return ScriptedOutcome::none();
    };
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.level < cfg.min_level {
            return ScriptedOutcome::none();
        }
        let mut out = ScriptedOutcome::none();
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page(
            cfg.start_name,
            &format!("Bring me a {}.", cfg.required_name),
            "",
        ));
    }
    if event == "weapon" && ctx.is_started() && ctx.cond() == 1 {
        if ctx.count(cfg.required_item) < 1 {
            return ScriptedOutcome::html_only(page(
                cfg.start_name,
                &format!("You need a {}.", cfg.required_name),
                "",
            ));
        }
        let mut out = ScriptedOutcome::none();
        out.take(cfg.required_item).set_cond(2).sound(SOUND_MIDDLE);
        return out.with_html(page(
            cfg.start_name,
            &format!("Collect 30 {}.", cfg.fragment_name),
            "",
        ));
    }
    if event == "map" && ctx.is_started() && ctx.cond() == 3 {
        let mut out = ScriptedOutcome::none();
        out.take_qty_or_none(cfg.fragment, 30)
            .give(cfg.map, 1)
            .set_cond(4)
            .sound(SOUND_MIDDLE);
        return out.with_html(page(
            cfg.start_name,
            &format!("Take the {} to {}.", cfg.map_name, cfg.partner_name),
            "",
        ));
    }
    if event == "partner" && ctx.is_started() && ctx.cond() == 4 {
        let mut out = ScriptedOutcome::none();
        out.take_or_none(cfg.map).set_cond(5).sound(SOUND_MIDDLE);
        return out.with_html(page(
            cfg.partner_name,
            "Return to the person who sent you.",
            "",
        ));
    }
    if event == "reward" && ctx.is_started() && ctx.cond() == 5 {
        let mut out = ScriptedOutcome::none();
        out.give(cfg.reward, 1).sound(SOUND_FINISH).exit(false);
        return out.with_html(page(cfg.start_name, "Here is your pet ticket.", ""));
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
        return if npc_id == cfg.start_npc && ctx.level >= cfg.min_level {
            ScriptedOutcome::html_only(page(
                cfg.start_name,
                "I need your help.",
                &link(cfg.id, "start", "Accept."),
            ))
        } else {
            ScriptedOutcome::html_only(page(
                cfg.start_name,
                &format!(
                    "This task is for adventurers at or above level {}.",
                    cfg.min_level
                ),
                "",
            ))
        };
    }
    let c = ctx.cond();
    if npc_id == cfg.partner_npc {
        return if c == 4 {
            ScriptedOutcome::html_only(page(
                cfg.partner_name,
                "Do you have the item?",
                &link(cfg.id, "partner", "Hand it over."),
            ))
        } else {
            ScriptedOutcome::html_only(page(cfg.partner_name, "Continue your task.", ""))
        };
    }
    let html = match c {
        1 => page(
            cfg.start_name,
            &format!("Bring a {}.", cfg.required_name),
            &link(cfg.id, "weapon", "Hand it over."),
        ),
        2 => page(
            cfg.start_name,
            &format!("{}: {}/30.", cfg.fragment_name, ctx.count(cfg.fragment)),
            "",
        ),
        3 => page(
            cfg.start_name,
            "You have enough fragments.",
            &link(cfg.id, "map", "Combine them."),
        ),
        5 => page(
            cfg.start_name,
            "You have returned.",
            &link(cfg.id, "reward", "Receive the ticket."),
        ),
        _ => page(cfg.start_name, "Speak with the other person.", ""),
    };
    ScriptedOutcome::html_only(html)
}

pub fn on_kill(id: i32, ctx: &ScriptedContext) -> ScriptedOutcome {
    let Some(cfg) = find(id) else {
        return ScriptedOutcome::none();
    };
    if ctx.cond() != 2 {
        return ScriptedOutcome::none();
    }
    let current = ctx.count(cfg.fragment);
    let amount = quest_drop_amount(1, 30, current);
    if amount <= 0 {
        return ScriptedOutcome::none();
    }
    let done = current.saturating_add(amount) >= 30;
    let mut out = ScriptedOutcome::none();
    out.give(cfg.fragment, amount)
        .sound(if done { SOUND_MIDDLE } else { SOUND_ITEMGET });
    if done {
        out.set_cond(3);
    }
    out
}
