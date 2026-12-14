//! Formal Wear quest chain (`Q033..Q037`, formerly `FormalWear.js` + `Q033..Q037`).

use crate::declarative::QuestStatus;
use crate::scripted::{
    link, page, quest_drop_amount, ScriptedContext, ScriptedMeta, ScriptedOutcome, COND_ONLY,
    SOUND_ACCEPT, SOUND_FINISH, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[33, 34, 35, 36, 37];

// Q033
const WOODLEY: i32 = 7838;
const IAN: i32 = 7164;
const LEIKAR: i32 = 8520;
const LEATHER: i32 = 1882;
const THREAD: i32 = 1868;
const ADENA: i32 = 57;
const SHOES: i32 = 7113;

// Q034
const RADIA: i32 = 7088;
const RALFORD: i32 = 7165;
const VARAN: i32 = 7294;
const SPIDER: i32 = 560;
const TARANTULA: i32 = 561;
const SPINNERET: i32 = 7528;
const SUEDE: i32 = 1866;
const SILK: i32 = 7161;
const CLOTH: i32 = 7076;

// Q035
const ELLIE: i32 = 7091;
const FELTON: i32 = 7879;
const ALLIGATOR: i32 = 135;
const ROUGH: i32 = 7162;
const ORIHARUKON: i32 = 1893;
const NUGGET: i32 = 1873;
const THONS: i32 = 4044;
const BOX: i32 = 7077;

// Q036
const FERRIS: i32 = 7847;
const GOLEM: i32 = 566;
const STEEL: i32 = 7163;
const FRAME: i32 = 1891;
const KIT: i32 = 7078;

// Q037
const ALEXIS: i32 = 7842;
const JEREMY: i32 = 8521;
const MIST: i32 = 8627;
const RING: i32 = 7164;
const WINE: i32 = 7160;
const COOKIES: i32 = 7159;
const WEAR: i32 = 6408;

pub fn meta(id: i32) -> Option<ScriptedMeta> {
    match id {
        33 => Some(ScriptedMeta {
            id: 33,
            name: "Make a Pair of Dress Shoes",
            npcs: &[WOODLEY, IAN, LEIKAR],
            start_npcs: &[WOODLEY],
            kill_npcs: &[],
            quest_items: &[],
            quest_spawns: &[],
            relevant_items: &[LEATHER, THREAD, ADENA],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: false,
            has_on_abort: false,
            needs_formal_cond: true,
            needs_equipped_weapon: false,
        }),
        34 => Some(ScriptedMeta {
            id: 34,
            name: "In Search of Cloth",
            npcs: &[RADIA, RALFORD, VARAN],
            start_npcs: &[RADIA],
            kill_npcs: &[SPIDER, TARANTULA],
            quest_items: &[SPINNERET, SILK],
            quest_spawns: &[],
            relevant_items: &[SPINNERET, SUEDE, THREAD, SILK],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: true,
            needs_equipped_weapon: false,
        }),
        35 => Some(ScriptedMeta {
            id: 35,
            name: "Find Glittering Jewelry",
            npcs: &[ELLIE, FELTON],
            start_npcs: &[ELLIE],
            kill_npcs: &[ALLIGATOR],
            quest_items: &[],
            quest_spawns: &[],
            relevant_items: &[ROUGH, ORIHARUKON, NUGGET, THONS],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: true,
            needs_equipped_weapon: false,
        }),
        36 => Some(ScriptedMeta {
            id: 36,
            name: "Make a Sewing Kit",
            npcs: &[FERRIS],
            start_npcs: &[FERRIS],
            kill_npcs: &[GOLEM],
            quest_items: &[STEEL],
            quest_spawns: &[],
            relevant_items: &[STEEL, FRAME, ORIHARUKON],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: true,
            has_on_abort: false,
            needs_formal_cond: true,
            needs_equipped_weapon: false,
        }),
        37 => Some(ScriptedMeta {
            id: 37,
            name: "Make Formal Wear",
            npcs: &[ALEXIS, LEIKAR, JEREMY, MIST],
            start_npcs: &[ALEXIS],
            kill_npcs: &[],
            quest_items: &[],
            quest_spawns: &[],
            relevant_items: &[CLOTH, BOX, KIT, SHOES, RING, WINE, COOKIES],
            var_keys: COND_ONLY,
            has_can_talk: false,
            has_on_kill: false,
            has_on_abort: false,
            needs_formal_cond: false,
            needs_equipped_weapon: false,
        }),
        _ => None,
    }
}

pub fn event_npc(id: i32, event: &str) -> Option<i32> {
    match id {
        33 => match event {
            "start" | "reply" | "materials" | "reward" => Some(WOODLEY),
            "leikar" => Some(LEIKAR),
            "payment" => Some(IAN),
            _ => None,
        },
        34 => match event {
            "start" | "radia" | "reward" => Some(RADIA),
            "varan" => Some(VARAN),
            "ralford" | "silk" => Some(RALFORD),
            _ => None,
        },
        35 => match event {
            "start" | "ellie" | "reward" => Some(ELLIE),
            "felton" => Some(FELTON),
            _ => None,
        },
        36 => match event {
            "start" | "steel" | "reward" => Some(FERRIS),
            _ => None,
        },
        37 => match event {
            "start" => Some(ALEXIS),
            "ring" | "components" | "shoes" | "reward" => Some(LEIKAR),
            "wine" | "cookies" => Some(JEREMY),
            "mist" => Some(MIST),
            _ => None,
        },
        _ => None,
    }
}

pub fn on_event(id: i32, ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    match id {
        33 => q33_on_event(ctx, event),
        34 => q34_on_event(ctx, event),
        35 => q35_on_event(ctx, event),
        36 => q36_on_event(ctx, event),
        37 => q37_on_event(ctx, event),
        _ => ScriptedOutcome::none(),
    }
}

pub fn on_talk(id: i32, ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    match id {
        33 => q33_on_talk(ctx, npc_id),
        34 => q34_on_talk(ctx, npc_id),
        35 => q35_on_talk(ctx, npc_id),
        36 => q36_on_talk(ctx),
        37 => q37_on_talk(ctx, npc_id),
        _ => ScriptedOutcome::none(),
    }
}

pub fn on_kill(id: i32, ctx: &ScriptedContext, rng: &mut impl FnMut() -> f64) -> ScriptedOutcome {
    let (want_cond, item_id, needed, next_cond) = match id {
        34 => (4, SPINNERET, 10, 5),
        35 => (2, ROUGH, 10, 3),
        36 => (1, STEEL, 5, 2),
        _ => return ScriptedOutcome::none(),
    };
    if ctx.cond() != want_cond {
        return ScriptedOutcome::none();
    }
    let current = ctx.count(item_id);
    if rng() >= 0.5 {
        return ScriptedOutcome::none();
    }
    let amount = quest_drop_amount(1, needed, current);
    if amount <= 0 {
        return ScriptedOutcome::none();
    }
    let mut out = ScriptedOutcome::none();
    out.give(item_id, amount);
    if current.saturating_add(amount) >= needed {
        out.set_cond(next_cond).sound(SOUND_MIDDLE);
    }
    out
}

fn q33_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    if event == "start" && !ctx.is_started() && !ctx.is_completed() {
        if ctx.level < 60 || ctx.formal_cond != 7 {
            return out;
        }
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page("Woodley", "Speak with Leikar.", ""));
    }
    match (event, ctx.cond()) {
        ("leikar", 1) => {
            out.set_cond(2).sound(SOUND_MIDDLE);
            out.with_html(page("Leikar", "Return to Woodley.", ""))
        }
        ("reply", 2) => {
            out.set_cond(3).sound(SOUND_MIDDLE);
            out.with_html(page(
                "Woodley",
                "Bring 200 Leather, 600 Thread and 200,000 Adena.",
                "",
            ))
        }
        ("materials", 3) => {
            if ctx.count(LEATHER) < 200 || ctx.count(THREAD) < 600 || ctx.count(ADENA) < 200_000 {
                return ScriptedOutcome::html_only(page(
                    "Woodley",
                    "You do not have the required materials.",
                    "",
                ));
            }
            out.take_qty(ADENA, 200_000)
                .take_qty(LEATHER, 200)
                .take_qty(THREAD, 600)
                .set_cond(4)
                .sound(SOUND_MIDDLE);
            out.with_html(page("Woodley", "Pay Ian 300,000 Adena.", ""))
        }
        ("payment", 4) => {
            if ctx.count(ADENA) < 300_000 {
                return ScriptedOutcome::html_only(page("Ian", "You need 300,000 Adena.", ""));
            }
            out.take_qty(ADENA, 300_000)
                .set_cond(5)
                .sound(SOUND_MIDDLE);
            out.with_html(page("Ian", "Return to Woodley.", ""))
        }
        ("reward", 5) => {
            out.give(SHOES, 1).sound(SOUND_FINISH).exit(false);
            out.with_html(page("Woodley", "Here are the dress shoes.", ""))
        }
        _ => out,
    }
}

fn q33_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Quest",
            "You have already completed this quest.",
            "",
        ));
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if npc_id == WOODLEY {
            if ctx.level >= 60 && ctx.formal_cond == 7 {
                page(
                    "Woodley",
                    "I can make dress shoes.",
                    &link(33, "start", "Accept."),
                )
            } else {
                page("Woodley", "You need Leikar’s formal-wear order.", "")
            }
        } else {
            page("Quest", "You are not on a quest that involves this NPC.", "")
        });
    }
    let c = ctx.cond();
    if npc_id == LEIKAR {
        return ScriptedOutcome::html_only(if c == 1 {
            page("Leikar", "Speak with me.", &link(33, "leikar", "Speak."))
        } else {
            page("Leikar", "Return to Woodley.", "")
        });
    }
    if npc_id == IAN {
        return ScriptedOutcome::html_only(if c == 4 {
            page("Ian", "Pay 300,000 Adena.", &link(33, "payment", "Pay."))
        } else {
            page("Ian", "Woodley will send you when ready.", "")
        });
    }
    ScriptedOutcome::html_only(match c {
        2 => page("Woodley", "What did Leikar say?", &link(33, "reply", "Reply.")),
        3 => page(
            "Woodley",
            "Bring the materials.",
            &link(33, "materials", "Hand them over."),
        ),
        5 => page(
            "Woodley",
            "Your shoes are ready.",
            &link(33, "reward", "Receive them."),
        ),
        _ => page("Woodley", "Speak with Ian.", ""),
    })
}

fn q34_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    if event == "start" && !ctx.is_started() {
        if ctx.level < 60 || ctx.formal_cond != 6 {
            return out;
        }
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page("Radia", "Speak with Varan.", ""));
    }
    match (event, ctx.cond()) {
        ("varan", 1) => {
            out.set_cond(2).sound(SOUND_MIDDLE);
            out.with_html(page("Quest", "Continue the errand.", ""))
        }
        ("radia", 2) => {
            out.set_cond(3).sound(SOUND_MIDDLE);
            out.with_html(page("Quest", "Continue the errand.", ""))
        }
        ("ralford", 3) => {
            out.set_cond(4).sound(SOUND_MIDDLE);
            out.with_html(page("Quest", "Continue the errand.", ""))
        }
        ("silk", 5) => {
            out.take_qty_or_none(SPINNERET, 10)
                .give(SILK, 1)
                .set_cond(6)
                .sound(SOUND_MIDDLE);
            out.with_html(page("Ralford", "Bring the silk to Radia.", ""))
        }
        ("reward", 6) => {
            if ctx.count(SUEDE) < 3000 || ctx.count(THREAD) < 5000 || ctx.count(SILK) < 1 {
                return ScriptedOutcome::html_only(page(
                    "Radia",
                    "You need 3,000 Suede, 5,000 Thread and the Spider Silk.",
                    "",
                ));
            }
            out.take(SILK)
                .take_qty(SUEDE, 3000)
                .take_qty(THREAD, 5000)
                .give(CLOTH, 1)
                .sound(SOUND_FINISH)
                .exit(false);
            out.with_html(page("Radia", "Here is the Mysterious Cloth.", ""))
        }
        _ => out,
    }
}

fn q34_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Quest",
            "You have already completed this quest.",
            "",
        ));
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(
            if npc_id == RADIA && ctx.level >= 60 && ctx.formal_cond == 6 {
                page(
                    "Radia",
                    "I need special cloth.",
                    &link(34, "start", "Accept."),
                )
            } else {
                page("Radia", "Come with Leikar’s formal-wear order.", "")
            },
        );
    }
    let c = ctx.cond();
    if npc_id == VARAN {
        return ScriptedOutcome::html_only(if c == 1 {
            page("Varan", "Speak.", &link(34, "varan", "Speak."))
        } else {
            page("Varan", "Return to Radia.", "")
        });
    }
    if npc_id == RALFORD {
        return ScriptedOutcome::html_only(match c {
            3 => page("Ralford", "I need spinnerets.", &link(34, "ralford", "Accept.")),
            5 => page(
                "Ralford",
                "You have the spinnerets.",
                &link(34, "silk", "Make silk."),
            ),
            _ => page(
                "Ralford",
                &format!("Spinnerets: {}/10.", ctx.count(SPINNERET)),
                "",
            ),
        });
    }
    ScriptedOutcome::html_only(match c {
        2 => page("Radia", "What did Varan say?", &link(34, "radia", "Report.")),
        6 => page(
            "Radia",
            "Bring the supplies.",
            &link(34, "reward", "Receive cloth."),
        ),
        _ => page("Radia", "Speak with Ralford.", ""),
    })
}

fn q35_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    if event == "start" && !ctx.is_started() {
        if ctx.level < 60 || ctx.formal_cond != 6 {
            return out;
        }
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page("Ellie", "Speak with Felton.", ""));
    }
    match (event, ctx.cond()) {
        ("felton", 1) => {
            out.set_cond(2).sound(SOUND_MIDDLE);
            out.with_html(page("Felton", "Hunt Alligators for Rough Jewels.", ""))
        }
        ("ellie", 3) => {
            out.take_qty_or_none(ROUGH, 10)
                .set_cond(4)
                .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Ellie",
                "Bring 5 Oriharukon, 500 Silver Nuggets and 150 Thons.",
                "",
            ))
        }
        ("reward", 4) => {
            if ctx.count(ORIHARUKON) < 5 || ctx.count(NUGGET) < 500 || ctx.count(THONS) < 150 {
                return ScriptedOutcome::html_only(page(
                    "Ellie",
                    "You lack the required materials.",
                    "",
                ));
            }
            out.take_qty(ORIHARUKON, 5)
                .take_qty(NUGGET, 500)
                .take_qty(THONS, 150)
                .give(BOX, 1)
                .sound(SOUND_FINISH)
                .exit(false);
            out.with_html(page("Ellie", "Here is the Jewel Box.", ""))
        }
        _ => out,
    }
}

fn q35_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Quest",
            "You have already completed this quest.",
            "",
        ));
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(
            if npc_id == ELLIE && ctx.level >= 60 && ctx.formal_cond == 6 {
                page(
                    "Ellie",
                    "I need glittering jewelry.",
                    &link(35, "start", "Accept."),
                )
            } else {
                page("Ellie", "Come with Leikar’s formal-wear order.", "")
            },
        );
    }
    let c = ctx.cond();
    if npc_id == FELTON {
        return ScriptedOutcome::html_only(if c == 1 {
            page("Felton", "I need Rough Jewels.", &link(35, "felton", "Accept."))
        } else {
            page(
                "Felton",
                &format!("Rough Jewels: {}/10.", ctx.count(ROUGH)),
                "",
            )
        });
    }
    ScriptedOutcome::html_only(match c {
        3 => page(
            "Ellie",
            "You have the jewels.",
            &link(35, "ellie", "Hand them over."),
        ),
        4 => page(
            "Ellie",
            "Bring the materials.",
            &link(35, "reward", "Receive the box."),
        ),
        _ => page("Ellie", "Speak with Felton.", ""),
    })
}

fn q36_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    if event == "start" && !ctx.is_started() {
        if ctx.level < 60 || ctx.formal_cond != 6 {
            return out;
        }
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page("Ferris", "Bring 5 Reinforced Steel.", ""));
    }
    match (event, ctx.cond()) {
        ("steel", 2) => {
            out.take_qty_or_none(STEEL, 5)
                .set_cond(3)
                .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Ferris",
                "Bring 10 Artisan’s Frames and 10 Oriharukon.",
                "",
            ))
        }
        ("reward", 3) => {
            if ctx.count(FRAME) < 10 || ctx.count(ORIHARUKON) < 10 {
                return ScriptedOutcome::html_only(page(
                    "Ferris",
                    "You need 10 Artisan’s Frames and 10 Oriharukon.",
                    "",
                ));
            }
            out.take_qty(FRAME, 10)
                .take_qty(ORIHARUKON, 10)
                .give(KIT, 1)
                .sound(SOUND_FINISH)
                .exit(false);
            out.with_html(page("Ferris", "Here is the Sewing Kit.", ""))
        }
        _ => out,
    }
}

fn q36_on_talk(ctx: &ScriptedContext) -> ScriptedOutcome {
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Quest",
            "You have already completed this quest.",
            "",
        ));
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if ctx.level >= 60 && ctx.formal_cond == 6 {
            page(
                "Ferris",
                "I can make a sewing kit.",
                &link(36, "start", "Accept."),
            )
        } else {
            page("Ferris", "Come with Leikar’s formal-wear order.", "")
        });
    }
    ScriptedOutcome::html_only(match ctx.cond() {
        2 => page(
            "Ferris",
            "You have the steel.",
            &link(36, "steel", "Hand it over."),
        ),
        3 => page(
            "Ferris",
            "Bring the remaining materials.",
            &link(36, "reward", "Receive the kit."),
        ),
        _ => page(
            "Ferris",
            &format!("Reinforced Steel: {}/5.", ctx.count(STEEL)),
            "",
        ),
    })
}

fn q37_on_event(ctx: &ScriptedContext, event: &str) -> ScriptedOutcome {
    let mut out = ScriptedOutcome::none();
    if event == "start" && !ctx.is_started() {
        if ctx.level < 60 {
            return out;
        }
        out.set_state(QuestStatus::Started)
            .set_cond(1)
            .sound(SOUND_ACCEPT);
        return out.with_html(page("Alexis", "Speak with Leikar.", ""));
    }
    match (event, ctx.cond()) {
        ("ring", 1) => {
            out.give(RING, 1).set_cond(2).sound(SOUND_MIDDLE);
            out.with_html(page("Leikar", "Take the Signet Ring to Jeremy.", ""))
        }
        ("wine", 2) => {
            out.take_or_none(RING)
                .give(WINE, 1)
                .set_cond(3)
                .sound(SOUND_MIDDLE);
            out.with_html(page("Jeremy", "Take the Ice Wine to Mist.", ""))
        }
        ("mist", 3) => {
            out.take_or_none(WINE).set_cond(4).sound(SOUND_MIDDLE);
            out.with_html(page("Mist", "Return to Jeremy.", ""))
        }
        ("cookies", 4) => {
            out.give(COOKIES, 1).set_cond(5).sound(SOUND_MIDDLE);
            out.with_html(page("Jeremy", "Take the cookies to Leikar.", ""))
        }
        ("components", 5) => {
            out.take_or_none(COOKIES).set_cond(6).sound(SOUND_MIDDLE);
            out.with_html(page(
                "Leikar",
                "Obtain cloth, a jewel box and a sewing kit.",
                "",
            ))
        }
        ("shoes", 6) => {
            if ctx.count(BOX) < 1 || ctx.count(CLOTH) < 1 || ctx.count(KIT) < 1 {
                return ScriptedOutcome::html_only(page(
                    "Leikar",
                    "Bring all three components.",
                    "",
                ));
            }
            out.take(BOX)
                .take(CLOTH)
                .take(KIT)
                .set_cond(7)
                .sound(SOUND_MIDDLE);
            out.with_html(page("Leikar", "Now bring Dress Shoes.", ""))
        }
        ("reward", 7) => {
            out.take_or_html(SHOES, page("Leikar", "Bring the Dress Shoes.", ""))
                .give(WEAR, 1)
                .sound(SOUND_FINISH)
                .exit(false);
            out.with_html(page("Leikar", "Your Formal Wear is ready.", ""))
        }
        _ => out,
    }
}

fn q37_on_talk(ctx: &ScriptedContext, npc_id: i32) -> ScriptedOutcome {
    if ctx.is_completed() {
        return ScriptedOutcome::html_only(page(
            "Quest",
            "You have already completed this quest.",
            "",
        ));
    }
    if !ctx.is_started() {
        return ScriptedOutcome::html_only(if npc_id == ALEXIS && ctx.level >= 60 {
            page(
                "Alexis",
                "Would you like formal wear?",
                &link(37, "start", "Accept."),
            )
        } else {
            page("Alexis", "Come back at level 60.", "")
        });
    }
    let c = ctx.cond();
    if npc_id == ALEXIS {
        return ScriptedOutcome::html_only(page("Alexis", "Speak with Leikar.", ""));
    }
    if npc_id == JEREMY {
        return ScriptedOutcome::html_only(match c {
            2 => page(
                "Jeremy",
                "Give me the Signet Ring.",
                &link(37, "wine", "Exchange it."),
            ),
            4 => page(
                "Jeremy",
                "I have cookies for Leikar.",
                &link(37, "cookies", "Receive the cookies."),
            ),
            _ => page("Jeremy", "Continue your errand.", ""),
        });
    }
    if npc_id == MIST {
        return ScriptedOutcome::html_only(if c == 3 {
            page(
                "Mist",
                "Give me the Ice Wine.",
                &link(37, "mist", "Hand it over."),
            )
        } else {
            page("Mist", "Speak with Jeremy.", "")
        });
    }
    ScriptedOutcome::html_only(match c {
        1 => page(
            "Leikar",
            "Take this ring to Jeremy.",
            &link(37, "ring", "Receive the ring."),
        ),
        5 => page(
            "Leikar",
            "Give me the cookies.",
            &link(37, "components", "Hand them over."),
        ),
        6 => page(
            "Leikar",
            "Bring the three components.",
            &link(37, "shoes", "Hand them over."),
        ),
        7 => page(
            "Leikar",
            "Bring the Dress Shoes.",
            &link(37, "reward", "Receive Formal Wear."),
        ),
        _ => page("Leikar", "Continue your errands.", ""),
    })
}
