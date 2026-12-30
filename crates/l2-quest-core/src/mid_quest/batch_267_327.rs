//! Mid-level quests `Q267`, `Q275`, `Q276`, and `Q327`.

use std::collections::BTreeMap;

use crate::declarative::QuestStatus;
use crate::mid_quest::{
    link, page, rng_index, rng_int, MidEventNpcs, MidQuestContext, MidQuestMeta, MidQuestOutcome,
    MidStepSpec, ADENA_ITEM_ID, SOUND_ACCEPT, SOUND_FINISH, SOUND_ITEMGET, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[267, 275, 276, 327];

const SOUND_FAILED: &str = "ItemSound.quest_failed";

// =========================================================================
// Q267 — Wrath of Verdure
// =========================================================================

const Q267_BREMEC: i32 = 12092;
const Q267_GOBLIN_RAIDER: i32 = 325;
const Q267_GOBLIN_CLUB: i32 = 1335;
const Q267_SILVERY_LEAF: i32 = 1340;
const Q267_ELF: i32 = 1;
const Q267_MIN_LEVEL: i32 = 4;
const Q267_DROP_CHANCE: f64 = 0.5;
const Q267_BONUS_AT: i64 = 10;
const Q267_BONUS_ADENA: i64 = 600;
const Q267_NPCS: &[i32] = &[Q267_BREMEC];
const Q267_KILL_NPCS: &[i32] = &[Q267_GOBLIN_RAIDER];
const Q267_QUEST_ITEMS: &[i32] = &[Q267_GOBLIN_CLUB];

// =========================================================================
// Q275 — Dark Winged Spies
// =========================================================================

const Q275_TANTUS: i32 = 7567;
const Q275_DARKWING_BAT: i32 = 316;
const Q275_VARANGKA_TRACKER: i32 = 5043;
const Q275_FANG: i32 = 1478;
const Q275_PARASITE: i32 = 1479;
const Q275_ORC: i32 = 3;
const Q275_MIN_LEVEL: i32 = 11;
const Q275_REQUIRED_FANGS: i64 = 70;
const Q275_TRACKER_FANGS: i64 = 5;
const Q275_REWARD_ADENA: i64 = 4200;
const Q275_SPAWN_CHANCE: f64 = 0.1;
const Q275_SPAWN_MIN_FANGS: i64 = 10;
const Q275_SPAWN_MAX_FANGS: i64 = 66;
const Q275_NPCS: &[i32] = &[Q275_TANTUS];
const Q275_KILL_NPCS: &[i32] = &[Q275_DARKWING_BAT, Q275_VARANGKA_TRACKER];
const Q275_QUEST_ITEMS: &[i32] = &[Q275_FANG, Q275_PARASITE];
const Q275_QUEST_SPAWNS: &[i32] = &[Q275_VARANGKA_TRACKER];

// =========================================================================
// Q276 — Totem of the Hestui
// =========================================================================

const Q276_TANAPI: i32 = 7571;
const Q276_KASHA_BEAR: i32 = 479;
const Q276_TOTEM_SPIRIT: i32 = 5044;
const Q276_PARASITE: i32 = 1480;
const Q276_CRYSTAL: i32 = 1481;
const Q276_HESTUI_TOTEM: i32 = 1500;
const Q276_LEATHER_PANTS: i32 = 29;
const Q276_ORC: i32 = 3;
const Q276_MIN_LEVEL: i32 = 15;
const Q276_NPCS: &[i32] = &[Q276_TANAPI];
const Q276_KILL_NPCS: &[i32] = &[Q276_KASHA_BEAR, Q276_TOTEM_SPIRIT];
const Q276_QUEST_ITEMS: &[i32] = &[Q276_PARASITE, Q276_CRYSTAL];
const Q276_QUEST_SPAWNS: &[i32] = &[Q276_TOTEM_SPIRIT];

// =========================================================================
// Q327 — Reclaim The Land
// =========================================================================

const Q327_PETER: i32 = 7597;
const Q327_LEIKAN: i32 = 7382;
const Q327_IRIS: i32 = 7034;
const Q327_ASHLEY: i32 = 7313;
const Q327_NESTLE: i32 = 7314;
const Q327_LEIKAN_NOTE: i32 = 5012;
const Q327_DOGTAG: i32 = 1846;
const Q327_MEDALLION: i32 = 1847;
const Q327_URN_FRAGMENT: i32 = 1848;
const Q327_BRASS_PIECE: i32 = 1849;
const Q327_MIRROR_PIECE: i32 = 1850;
const Q327_JADE_BEAD: i32 = 1851;
const Q327_ANCIENT_URN: i32 = 1852;
const Q327_ANCIENT_TIARA: i32 = 1853;
const Q327_ANCIENT_MIRROR: i32 = 1854;
const Q327_ANCIENT_NECKLACE: i32 = 1855;
const Q327_HASTE_POTION: i32 = 734;
const Q327_ALACRITY_POTION: i32 = 735;
const Q327_SCROLL_OF_ESCAPE: i32 = 736;
const Q327_SCROLL_OF_RES: i32 = 737;
const Q327_HEALING_POTION: i32 = 1061;
const Q327_SOULSHOT_D: i32 = 1463;
const Q327_SPIRITSHOT_D: i32 = 2510;
const Q327_MIN_LEVEL: i32 = 25;
const Q327_NPCS: &[i32] = &[
    Q327_PETER,
    Q327_LEIKAN,
    Q327_IRIS,
    Q327_ASHLEY,
    Q327_NESTLE,
];
const Q327_START_NPCS: &[i32] = &[Q327_PETER, Q327_LEIKAN];
const Q327_KILL_NPCS: &[i32] = &[495, 496, 497, 498, 499, 500, 501];
const Q327_FRAGMENTS: &[i32] = &[
    Q327_URN_FRAGMENT,
    Q327_BRASS_PIECE,
    Q327_MIRROR_PIECE,
    Q327_JADE_BEAD,
];
const Q327_RELIC_EXP: &[(i32, i64)] = &[
    (Q327_ANCIENT_URN, 913),
    (Q327_ANCIENT_TIARA, 1065),
    (Q327_ANCIENT_MIRROR, 1065),
    (Q327_ANCIENT_NECKLACE, 1294),
];
const Q327_QUEST_ITEMS: &[i32] = &[
    Q327_LEIKAN_NOTE,
    Q327_DOGTAG,
    Q327_MEDALLION,
    Q327_URN_FRAGMENT,
    Q327_BRASS_PIECE,
    Q327_MIRROR_PIECE,
    Q327_JADE_BEAD,
];

// =========================================================================
// Shared helpers
// =========================================================================

fn vars_with(base: &BTreeMap<String, String>, key: &str, value: &str) -> BTreeMap<String, String> {
    let mut vars = base.clone();
    vars.insert(key.to_owned(), value.to_owned());
    vars
}

fn step_spec(
    takes: Vec<(i32, i64)>,
    gives: Vec<(i32, i64)>,
    exp: i64,
    status: QuestStatus,
    variables: BTreeMap<String, String>,
    preserve_live_vars: bool,
) -> MidStepSpec {
    MidStepSpec {
        takes,
        gives,
        exp,
        sp: 0,
        status,
        variables,
        preserve_live_vars,
        pk: None,
        promote_class_to: None,
        grant_noblesse: false,
    }
}

// =========================================================================
// Public dispatch
// =========================================================================

pub fn reward_items(id: i32) -> Vec<i32> {
    match id {
        267 => vec![ADENA_ITEM_ID, Q267_SILVERY_LEAF],
        327 => vec![
            ADENA_ITEM_ID,
            Q327_HASTE_POTION,
            Q327_ALACRITY_POTION,
            Q327_SCROLL_OF_ESCAPE,
            Q327_SCROLL_OF_RES,
            Q327_HEALING_POTION,
            Q327_SOULSHOT_D,
            Q327_SPIRITSHOT_D,
        ],
        _ => Vec::new(),
    }
}

pub fn meta(id: i32) -> Option<MidQuestMeta> {
    match id {
        267 => Some(MidQuestMeta {
            id: 267,
            name: "Wrath of Verdure",
            npcs: Q267_NPCS,
            start_npcs: Q267_NPCS,
            kill_npcs: Q267_KILL_NPCS,
            quest_items: Q267_QUEST_ITEMS,
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: false,
            needs_adena_rate: true,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: false,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        275 => Some(MidQuestMeta {
            id: 275,
            name: "Dark Winged Spies",
            npcs: Q275_NPCS,
            start_npcs: Q275_NPCS,
            kill_npcs: Q275_KILL_NPCS,
            quest_items: Q275_QUEST_ITEMS,
            quest_spawns: Q275_QUEST_SPAWNS,
            has_on_kill: true,
            has_on_abort: false,
            needs_adena_rate: true,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: false,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        276 => Some(MidQuestMeta {
            id: 276,
            name: "Totem of the Hestui",
            npcs: Q276_NPCS,
            start_npcs: Q276_NPCS,
            kill_npcs: Q276_KILL_NPCS,
            quest_items: Q276_QUEST_ITEMS,
            quest_spawns: Q276_QUEST_SPAWNS,
            has_on_kill: true,
            has_on_abort: false,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: false,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        327 => Some(MidQuestMeta {
            id: 327,
            name: "Reclaim The Land",
            npcs: Q327_NPCS,
            start_npcs: Q327_START_NPCS,
            kill_npcs: Q327_KILL_NPCS,
            quest_items: Q327_QUEST_ITEMS,
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: false,
            needs_adena_rate: true,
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
    match id {
        267 => MidEventNpcs::One(Q267_BREMEC),
        275 => {
            if matches!(event, "start" | "reward") {
                MidEventNpcs::One(Q275_TANTUS)
            } else {
                MidEventNpcs::None
            }
        }
        276 => {
            if matches!(event, "start" | "reward") {
                MidEventNpcs::One(Q276_TANAPI)
            } else {
                MidEventNpcs::None
            }
        }
        327 => match event {
            "accept" => MidEventNpcs::Many(Q327_START_NPCS),
            "giveUp" | "sellTokens" => MidEventNpcs::One(Q327_PETER),
            "tradeUrn" | "tradeTiara" | "tradeMirror" | "tradeNecklace" => {
                MidEventNpcs::One(Q327_NESTLE)
            }
            _ if event.starts_with("assemble") => MidEventNpcs::One(Q327_ASHLEY),
            _ => MidEventNpcs::One(Q327_IRIS),
        },
        _ => MidEventNpcs::None,
    }
}

pub fn can_talk(id: i32, ctx: &MidQuestContext) -> bool {
    match id {
        267 | 327 => true,
        275 => ctx.is_started() || q275_eligible(ctx),
        276 => ctx.is_started() || q276_eligible(ctx),
        _ => true,
    }
}

pub fn on_event(
    id: i32,
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    match id {
        267 => q267_on_event(ctx, event),
        275 => q275_on_event(ctx, event),
        276 => q276_on_event(ctx, event),
        327 => q327_on_event(ctx, event, rng),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_talk(
    id: i32,
    ctx: &MidQuestContext,
    npc_id: i32,
    _rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    match id {
        267 => q267_on_talk(ctx, npc_id),
        275 => q275_on_talk(ctx, npc_id),
        276 => q276_on_talk(ctx, npc_id),
        327 => q327_on_talk(ctx, npc_id),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_kill(
    id: i32,
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    match id {
        267 => q267_on_kill(ctx, npc_id, rng),
        275 => q275_on_kill(ctx, npc_id, rng),
        276 => q276_on_kill(ctx, npc_id, rng),
        327 => q327_on_kill(ctx, npc_id, rng),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_abort(_id: i32, _ctx: &MidQuestContext) -> MidQuestOutcome {
    MidQuestOutcome::none()
}

// =========================================================================
// Q267 implementation
// =========================================================================

fn q267_eligible(ctx: &MidQuestContext) -> bool {
    ctx.race == Q267_ELF && ctx.level >= Q267_MIN_LEVEL
}

fn q267_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || !q267_eligible(ctx) {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            Vec::new(),
            Vec::new(),
            0,
            QuestStatus::Started,
            vars_with(&ctx.variables, "cond", "1"),
            false,
        ));
        out.sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Treant Bremec",
            "Bring me the clubs of the goblins that scar the forest.",
            "",
        ));
    }

    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }

    if event == "reward" {
        let clubs = ctx.count(Q267_GOBLIN_CLUB);
        if clubs <= 0 {
            return MidQuestOutcome::none();
        }
        let mut gives = vec![(Q267_SILVERY_LEAF, clubs)];
        if clubs >= Q267_BONUS_AT {
            gives.push((ADENA_ITEM_ID, ctx.scaled_adena(Q267_BONUS_ADENA)));
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            vec![(Q267_GOBLIN_CLUB, clubs)],
            gives,
            0,
            QuestStatus::Started,
            ctx.variables.clone(),
            false,
        ));
        out.sound(SOUND_MIDDLE);
        let msg = if clubs >= Q267_BONUS_AT {
            "That is a real dent in their numbers. Take this as well."
        } else {
            "The forest thanks you. Keep hunting."
        };
        return out.with_html(page("Treant Bremec", msg, ""));
    }

    if event == "quit" {
        let mut out = MidQuestOutcome::none();
        out.abandon(Q267_QUEST_ITEMS);
        out.sound(SOUND_FINISH);
        return out.with_html(page("Treant Bremec", "Go in peace.", ""));
    }

    MidQuestOutcome::none()
}

fn q267_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != Q267_BREMEC {
        return MidQuestOutcome::none();
    }
    if ctx.is_completed() {
        return MidQuestOutcome::html_only(page(
            "Treant Bremec",
            "You have done enough for the forest.",
            "",
        ));
    }
    if !ctx.is_started() {
        if ctx.race != Q267_ELF {
            return MidQuestOutcome::html_only(page(
                "Treant Bremec",
                "Only the children of the forest can hear me.",
                "",
            ));
        }
        if ctx.level < Q267_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Treant Bremec",
                &format!("Return when you have reached level {Q267_MIN_LEVEL}."),
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Treant Bremec",
            "The goblins burn what they cannot carry.",
            &link(267, "start", "Offer to help."),
        ));
    }
    let clubs = ctx.count(Q267_GOBLIN_CLUB);
    if clubs <= 0 {
        return MidQuestOutcome::html_only(page(
            "Treant Bremec",
            "Goblin Club: 0.",
            &link(267, "quit", "End this task."),
        ));
    }
    let actions = format!(
        "{}<br>{}",
        link(267, "reward", "Hand over the clubs."),
        link(267, "quit", "End this task."),
    );
    MidQuestOutcome::html_only(page("Treant Bremec", &format!("Goblin Club: {clubs}."), &actions))
}

fn q267_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || npc_id != Q267_GOBLIN_RAIDER {
        return MidQuestOutcome::none();
    }
    if rng() >= Q267_DROP_CHANCE {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(Q267_GOBLIN_CLUB, 1)],
        0,
        QuestStatus::Started,
        ctx.variables.clone(),
        false,
    ));
    out.sound(SOUND_ITEMGET);
    out
}

// =========================================================================
// Q275 implementation
// =========================================================================

fn q275_eligible(ctx: &MidQuestContext) -> bool {
    ctx.race == Q275_ORC && ctx.level >= Q275_MIN_LEVEL
}

fn q275_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    if event == "start" && !ctx.is_started() {
        if !q275_eligible(ctx) {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            Vec::new(),
            Vec::new(),
            0,
            QuestStatus::Started,
            vars_with(&ctx.variables, "cond", "1"),
            false,
        ));
        out.sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Tantus",
            "Bring me seventy Darkwing Bat Fangs from the caves.",
            "",
        ));
    }

    if event == "reward" && ctx.is_started() && ctx.cond() == 2 {
        let fangs = ctx.count(Q275_FANG);
        if fangs < Q275_REQUIRED_FANGS {
            return MidQuestOutcome::none();
        }
        let parasites = ctx.count(Q275_PARASITE);
        let mut takes = vec![(Q275_FANG, fangs)];
        if parasites > 0 {
            takes.push((Q275_PARASITE, parasites));
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            takes,
            vec![(ADENA_ITEM_ID, ctx.scaled_adena(Q275_REWARD_ADENA))],
            0,
            QuestStatus::Created,
            vars_with(&ctx.variables, "cond", "0"),
            false,
        ));
        out.sound(SOUND_FINISH);
        return out.with_html(page(
            "Tantus",
            "These fangs prove the bats were spying for Varangka. Take your payment.",
            "",
        ));
    }

    MidQuestOutcome::none()
}

fn q275_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != Q275_TANTUS {
        return MidQuestOutcome::none();
    }
    if !ctx.is_started() {
        if !q275_eligible(ctx) {
            return MidQuestOutcome::html_only(page(
                "Tantus",
                &format!("Only an Orc of level {Q275_MIN_LEVEL} or above can hunt Varangka's spies."),
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Tantus",
            "The Darkwing Bats spy for Varangka.",
            &link(275, "start", "Hunt them."),
        ));
    }
    let fangs = ctx.count(Q275_FANG);
    if ctx.cond() == 2 && fangs >= Q275_REQUIRED_FANGS {
        return MidQuestOutcome::html_only(page(
            "Tantus",
            "You have enough fangs.",
            &link(275, "reward", "Hand over the fangs."),
        ));
    }
    MidQuestOutcome::html_only(page(
        "Tantus",
        &format!("Darkwing Bat Fangs: {fangs}/{Q275_REQUIRED_FANGS}."),
        "",
    ))
}

fn q275_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 1 {
        return MidQuestOutcome::none();
    }

    if npc_id == Q275_DARKWING_BAT {
        let fangs = ctx.count(Q275_FANG).saturating_add(1);
        let complete = fangs >= Q275_REQUIRED_FANGS;
        let vars = vars_with(&ctx.variables, "cond", if complete { "2" } else { "1" });

        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            Vec::new(),
            vec![(Q275_FANG, 1)],
            0,
            QuestStatus::Started,
            vars.clone(),
            false,
        ));
        out.sound(if complete { SOUND_MIDDLE } else { SOUND_ITEMGET });

        // Keep RNG draw order identical: roll before range check on fang count.
        if rng() < Q275_SPAWN_CHANCE && fangs > Q275_SPAWN_MIN_FANGS && fangs < Q275_SPAWN_MAX_FANGS {
            out.spawn_at_npc(Q275_VARANGKA_TRACKER, 0);
            out.apply_step(step_spec(
                Vec::new(),
                vec![(Q275_PARASITE, 1)],
                0,
                QuestStatus::Started,
                vars,
                true,
            ));
        }
        return out;
    }

    if npc_id == Q275_VARANGKA_TRACKER {
        let parasites = ctx.count(Q275_PARASITE);
        if parasites <= 0 {
            return MidQuestOutcome::none();
        }
        let fangs = ctx.count(Q275_FANG);
        let bonus = if fangs < Q275_REQUIRED_FANGS {
            Q275_TRACKER_FANGS
        } else {
            0
        };
        let complete = fangs.saturating_add(bonus) >= Q275_REQUIRED_FANGS;
        let gives = if bonus > 0 {
            vec![(Q275_FANG, bonus)]
        } else {
            Vec::new()
        };
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            vec![(Q275_PARASITE, parasites)],
            gives,
            0,
            QuestStatus::Started,
            vars_with(&ctx.variables, "cond", if complete { "2" } else { "1" }),
            false,
        ));
        out.sound(if complete { SOUND_MIDDLE } else { SOUND_ITEMGET });
        return out;
    }

    MidQuestOutcome::none()
}

// =========================================================================
// Q276 implementation
// =========================================================================

fn q276_eligible(ctx: &MidQuestContext) -> bool {
    ctx.race == Q276_ORC && ctx.level >= Q276_MIN_LEVEL
}

fn q276_spirit(parasites: i64, roll: i32) -> bool {
    parasites >= 79
        || (parasites >= 69 && roll <= 20)
        || (parasites >= 59 && roll <= 15)
        || (parasites >= 49 && roll <= 10)
        || (parasites >= 39 && roll < 2)
}

fn q276_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    if event == "start" && !ctx.is_started() {
        if !q276_eligible(ctx) {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            Vec::new(),
            Vec::new(),
            0,
            QuestStatus::Started,
            vars_with(&ctx.variables, "cond", "1"),
            false,
        ));
        out.sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Tanapi",
            "Bring me the Kasha Crystal held by the bears of the Hestui totem.",
            "",
        ));
    }

    if event == "reward" && ctx.is_started() && ctx.cond() == 2 {
        let crystals = ctx.count(Q276_CRYSTAL);
        if crystals <= 0 {
            return MidQuestOutcome::none();
        }
        let parasites = ctx.count(Q276_PARASITE);
        let mut takes = vec![(Q276_CRYSTAL, crystals)];
        if parasites > 0 {
            takes.push((Q276_PARASITE, parasites));
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            takes,
            vec![(Q276_HESTUI_TOTEM, 1), (Q276_LEATHER_PANTS, 1)],
            0,
            QuestStatus::Created,
            vars_with(&ctx.variables, "cond", "0"),
            false,
        ));
        out.sound(SOUND_FINISH);
        return out.with_html(page(
            "Tanapi",
            "The totem spirit is appeased. Take the Totem of Hestui and these leather pants.",
            "",
        ));
    }

    MidQuestOutcome::none()
}

fn q276_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != Q276_TANAPI {
        return MidQuestOutcome::none();
    }
    if !ctx.is_started() {
        if !q276_eligible(ctx) {
            return MidQuestOutcome::html_only(page(
                "Tanapi",
                &format!("Only an Orc of level {Q276_MIN_LEVEL} or above may seek the Hestui totem."),
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Tanapi",
            "The Kasha bears carry our totem spirit.",
            &link(276, "start", "Seek the crystal."),
        ));
    }
    if ctx.cond() == 2 && ctx.count(Q276_CRYSTAL) > 0 {
        return MidQuestOutcome::html_only(page(
            "Tanapi",
            "You carry the Kasha Crystal.",
            &link(276, "reward", "Hand over the crystal."),
        ));
    }
    MidQuestOutcome::html_only(page(
        "Tanapi",
        &format!("Kasha Parasites: {}.", ctx.count(Q276_PARASITE)),
        "",
    ))
}

fn q276_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }

    if npc_id == Q276_TOTEM_SPIRIT {
        if ctx.count(Q276_CRYSTAL) > 0 {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            Vec::new(),
            vec![(Q276_CRYSTAL, 1)],
            0,
            QuestStatus::Started,
            vars_with(&ctx.variables, "cond", "2"),
            false,
        ));
        out.sound(SOUND_MIDDLE);
        return out;
    }

    if npc_id != Q276_KASHA_BEAR || ctx.cond() != 1 || ctx.count(Q276_CRYSTAL) > 0 {
        return MidQuestOutcome::none();
    }

    let parasites = ctx.count(Q276_PARASITE);
    let roll = rng_int(100, rng());
    let mut out = MidQuestOutcome::none();
    if q276_spirit(parasites, roll) {
        out.spawn_at_npc(Q276_TOTEM_SPIRIT, 0);
        if parasites > 0 {
            out.apply_step(step_spec(
                vec![(Q276_PARASITE, parasites)],
                Vec::new(),
                0,
                QuestStatus::Started,
                ctx.variables.clone(),
                false,
            ));
        }
        out.sound(SOUND_MIDDLE);
        return out;
    }

    out.apply_step(step_spec(
        Vec::new(),
        vec![(Q276_PARASITE, 1)],
        0,
        QuestStatus::Started,
        ctx.variables.clone(),
        false,
    ));
    out.sound(SOUND_ITEMGET);
    out
}

// =========================================================================
// Q327 implementation
// =========================================================================

fn q327_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    match npc_id {
        Q327_PETER => {
            if !ctx.is_started() {
                if ctx.level < Q327_MIN_LEVEL {
                    return MidQuestOutcome::html_only(page(
                        "Piotur",
                        "My farm is overrun with Turek Orcs, but you are not ready yet.",
                        "",
                    ));
                }
                return MidQuestOutcome::html_only(page(
                    "Piotur",
                    "Turek Orcs are ravaging my land. Take the tokens from the dead and I will pay: 40 gold a dogtag, 50 a medallion. Their altars lie broken across the land.",
                    &link(327, "accept", "Accept."),
                ));
            }
            let note_count = ctx.count(Q327_LEIKAN_NOTE);
            if note_count > 0 {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step_spec(
                    vec![(Q327_LEIKAN_NOTE, note_count)],
                    Vec::new(),
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                    false,
                ));
                out.sound(SOUND_MIDDLE);
                return out.with_html(page(
                    "Piotur",
                    "Guard Leikan sent you? Then clear out the Turek Orcs and bring me their tokens.",
                    "",
                ));
            }
            let tokens = ctx
                .count(Q327_DOGTAG)
                .saturating_add(ctx.count(Q327_MEDALLION));
            if tokens <= 0 {
                return MidQuestOutcome::html_only(page(
                    "Piotur",
                    "No tokens, no pay. Bring me the proofs of dead Tureks.",
                    "",
                ));
            }
            let actions = format!(
                "{}<br>{}",
                link(327, "sellTokens", "Hand over the tokens."),
                link(327, "giveUp", "Give up this task."),
            );
            MidQuestOutcome::html_only(page(
                "Piotur",
                "Let me see the tokens on your corpse-pile.",
                &actions,
            ))
        }
        Q327_LEIKAN => {
            if !ctx.is_started() {
                if ctx.level < Q327_MIN_LEVEL {
                    return MidQuestOutcome::html_only(page(
                        "Guard Leikan",
                        "Come back when you reach level 25.",
                        "",
                    ));
                }
                return MidQuestOutcome::html_only(page(
                    "Guard Leikan",
                    "Piotur needs help driving the Turek Orcs from his farm. Will you carry my letter to him?",
                    &link(327, "accept", "Accept."),
                ));
            }
            if ctx.count(Q327_LEIKAN_NOTE) > 0 {
                MidQuestOutcome::html_only(page(
                    "Guard Leikan",
                    "Deliver my note to Piotur at the farm.",
                    "",
                ))
            } else {
                MidQuestOutcome::html_only(page(
                    "Guard Leikan",
                    "Keep assisting Piotur with the Turek Orcs.",
                    "",
                ))
            }
        }
        Q327_IRIS => {
            if !ctx.is_started() {
                return MidQuestOutcome::html_only(page(
                    "Sorceress Iris",
                    "The altars of the forest gods lie burned. Bring their fragments to me and I will reward you with knowledge.",
                    "",
                ));
            }
            let actions = format!(
                "{}<br>{}<br>{}<br>{}<br>{}",
                link(327, "sellUrn", "Sell urn fragments."),
                link(327, "sellBrass", "Sell brass trinket pieces."),
                link(327, "sellMirror", "Sell bronze mirror pieces."),
                link(327, "sellJade", "Sell jade necklace beads."),
                link(327, "sellRelics", "Sell all assembled relics."),
            );
            MidQuestOutcome::html_only(page(
                "Sorceress Iris",
                "I can read wisdom even from broken altar stones.",
                &actions,
            ))
        }
        Q327_ASHLEY => {
            if !ctx.is_started() {
                return MidQuestOutcome::html_only(page(
                    "Trader Asha",
                    "Pieces of old altars? I collect such things.",
                    "",
                ));
            }
            let actions = format!(
                "{}<br>{}<br>{}<br>{}",
                link(327, "assembleUrn", "Assemble urn fragments."),
                link(327, "assembleBrass", "Assemble brass trinket pieces."),
                link(327, "assembleMirror", "Assemble bronze mirror pieces."),
                link(327, "assembleJade", "Assemble jade necklace beads."),
            );
            MidQuestOutcome::html_only(page(
                "Trader Asha",
                "Five pieces of one altar may yet make a whole relic - though old stone crumbles under my hands.",
                &actions,
            ))
        }
        Q327_NESTLE => {
            if !ctx.is_started() {
                return MidQuestOutcome::html_only(page(
                    "Trader Nestle",
                    "Bring me restored ancient relics from the Turek lands and I will trade them for useful supplies.",
                    "",
                ));
            }
            let actions = format!(
                "{}<br>{}<br>{}<br>{}",
                link(327, "tradeUrn", "Trade Ancient Clay Urn (D-grade Soulshots)."),
                link(327, "tradeTiara", "Trade Ancient Brass Tiara (Potion)."),
                link(327, "tradeMirror", "Trade Ancient Bronze Mirror (Scroll)."),
                link(
                    327,
                    "tradeNecklace",
                    "Trade Ancient Jade Necklace (D-grade Spiritshots).",
                ),
            );
            MidQuestOutcome::html_only(page(
                "Trader Nestle",
                "I can exchange restored Elmoreden relics for adventurer supplies.",
                &actions,
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q327_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if event == "accept" {
        if ctx.is_started() || ctx.is_completed() || ctx.level < Q327_MIN_LEVEL {
            return MidQuestOutcome::none();
        }
        let from_leikan = ctx.active_npc_talk_id == Q327_LEIKAN;
        let gives = if from_leikan {
            vec![(Q327_LEIKAN_NOTE, 1)]
        } else {
            Vec::new()
        };
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            Vec::new(),
            gives,
            0,
            QuestStatus::Started,
            vars_with(&ctx.variables, "cond", "1"),
            false,
        ));
        out.sound(SOUND_ACCEPT);
        let (speaker, text) = if from_leikan {
            ("Guard Leikan", "Take this note to Piotur at the farm.")
        } else {
            ("Piotur", "Go clean my land of the Turek Orcs.")
        };
        return out.with_html(page(speaker, text, ""));
    }

    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }

    if event == "sellTokens" {
        let dogs = ctx.count(Q327_DOGTAG);
        let medallions = ctx.count(Q327_MEDALLION);
        if dogs <= 0 && medallions <= 0 {
            return MidQuestOutcome::none();
        }
        let mut takes = Vec::new();
        if dogs > 0 {
            takes.push((Q327_DOGTAG, dogs));
        }
        if medallions > 0 {
            takes.push((Q327_MEDALLION, medallions));
        }
        let base_adena = dogs
            .saturating_mul(40)
            .saturating_add(medallions.saturating_mul(50));
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            takes,
            vec![(ADENA_ITEM_ID, ctx.scaled_adena(base_adena))],
            0,
            QuestStatus::Started,
            ctx.variables.clone(),
            false,
        ));
        return out.with_html(page(
            "Piotur",
            "Here is your payment - 40 a dogtag, 50 a medallion.",
            "",
        ));
    }

    if let Some(suffix) = event.strip_prefix("assemble") {
        let pair = match suffix {
            "Urn" => Some((Q327_URN_FRAGMENT, Q327_ANCIENT_URN)),
            "Brass" => Some((Q327_BRASS_PIECE, Q327_ANCIENT_TIARA)),
            "Mirror" => Some((Q327_MIRROR_PIECE, Q327_ANCIENT_MIRROR)),
            "Jade" => Some((Q327_JADE_BEAD, Q327_ANCIENT_NECKLACE)),
            _ => None,
        };
        let Some((fragment, relic)) = pair else {
            return MidQuestOutcome::none();
        };
        if ctx.count(fragment) < 5 {
            return MidQuestOutcome::html_only(page(
                "Trader Asha",
                "You need five pieces of one altar.",
                "",
            ));
        }
        let success = rng_int(100, rng()) < 80;
        let gives = if success {
            vec![(relic, 1)]
        } else {
            Vec::new()
        };
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            vec![(fragment, 5)],
            gives,
            0,
            QuestStatus::Started,
            ctx.variables.clone(),
            false,
        ));
        out.sound(if success {
            SOUND_ITEMGET
        } else {
            SOUND_FAILED
        });
        let msg = if success {
            "A whole relic at last. The joints show, but it is beautiful."
        } else {
            "The old stone just crumbled in my hands... I am sorry."
        };
        return out.with_html(page("Trader Asha", msg, ""));
    }

    let seller = match event {
        "sellUrn" => Some((Q327_URN_FRAGMENT, 152i64)),
        "sellBrass" => Some((Q327_BRASS_PIECE, 182)),
        "sellMirror" => Some((Q327_MIRROR_PIECE, 182)),
        "sellJade" => Some((Q327_JADE_BEAD, 182)),
        _ => None,
    };
    if let Some((id, exp_per)) = seller {
        let held = ctx.count(id);
        if held <= 0 {
            return MidQuestOutcome::html_only(page(
                "Sorceress Iris",
                "You have none of those to sell.",
                "",
            ));
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            vec![(id, held)],
            Vec::new(),
            held.saturating_mul(exp_per),
            QuestStatus::Started,
            ctx.variables.clone(),
            false,
        ));
        out.sound(SOUND_ITEMGET);
        return out.with_html(page(
            "Sorceress Iris",
            &format!("The wisdom of {held} pieces flows into you."),
            "",
        ));
    }

    if event == "sellRelics" {
        let mut takes = Vec::new();
        let mut exp = 0i64;
        for &(id, exp_per) in Q327_RELIC_EXP {
            let n = ctx.count(id);
            if n > 0 {
                takes.push((id, n));
                exp = exp.saturating_add(n.saturating_mul(exp_per));
            }
        }
        if takes.is_empty() {
            return MidQuestOutcome::html_only(page(
                "Sorceress Iris",
                "You carry no assembled relic.",
                "",
            ));
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            takes,
            Vec::new(),
            exp,
            QuestStatus::Started,
            ctx.variables.clone(),
            false,
        ));
        out.sound(SOUND_ITEMGET);
        return out.with_html(page(
            "Sorceress Iris",
            "Ancient relics hold ancient knowledge. I have taught you well.",
            "",
        ));
    }

    if let Some(relic) = match event {
        "tradeUrn" => Some(Q327_ANCIENT_URN),
        "tradeTiara" => Some(Q327_ANCIENT_TIARA),
        "tradeMirror" => Some(Q327_ANCIENT_MIRROR),
        "tradeNecklace" => Some(Q327_ANCIENT_NECKLACE),
        _ => None,
    } {
        if ctx.count(relic) < 1 {
            return MidQuestOutcome::html_only(page(
                "Trader Nestle",
                "You do not have that restored relic to trade.",
                "",
            ));
        }
        // Public C4 reward mapping: https://l2hub.info/c4/quests/327
        let (item_id, qty) = match relic {
            Q327_ANCIENT_URN => (Q327_SOULSHOT_D, 70_i64 + i64::from(rng_int(41, rng()))),
            Q327_ANCIENT_TIARA => {
                let roll = rng_int(100, rng());
                let potion = if roll < 40 {
                    Q327_HEALING_POTION
                } else if roll < 70 {
                    Q327_HASTE_POTION
                } else {
                    Q327_ALACRITY_POTION
                };
                (potion, 1)
            }
            Q327_ANCIENT_MIRROR => {
                let scroll = if rng_int(100, rng()) < 50 {
                    Q327_SCROLL_OF_ESCAPE
                } else {
                    Q327_SCROLL_OF_RES
                };
                (scroll, 1)
            }
            Q327_ANCIENT_NECKLACE => {
                (Q327_SPIRITSHOT_D, 50_i64 + i64::from(rng_int(41, rng())))
            }
            _ => return MidQuestOutcome::none(),
        };
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_spec(
            vec![(relic, 1)],
            vec![(item_id, qty)],
            0,
            QuestStatus::Started,
            ctx.variables.clone(),
            false,
        ));
        out.sound(SOUND_ITEMGET);
        return out.with_html(page(
            "Trader Nestle",
            "A fair trade. Put these supplies to good use.",
            "",
        ));
    }

    if event == "giveUp" {
        let mut out = MidQuestOutcome::none();
        out.abandon(Q327_QUEST_ITEMS);
        out.sound(SOUND_FINISH);
        return out.with_html(page(
            "Piotur",
            "Leaving already? Return the proofs of battle, then.",
            "",
        ));
    }

    MidQuestOutcome::none()
}

fn q327_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let drop = match npc_id {
        500 => Some((Q327_DOGTAG, 7)),
        499 => Some((Q327_DOGTAG, 8)),
        498 => Some((Q327_DOGTAG, 10)),
        496 => Some((Q327_DOGTAG, 9)),
        501 => Some((Q327_MEDALLION, 12)),
        497 => Some((Q327_MEDALLION, 11)),
        495 => Some((Q327_MEDALLION, 13)),
        _ => None,
    };
    let Some((token, chance)) = drop else {
        return MidQuestOutcome::none();
    };
    let mut gives = vec![(token, 1)];
    if rng_int(100, rng()) < chance {
        if let Some(&frag) = Q327_FRAGMENTS.get(rng_index(Q327_FRAGMENTS.len(), rng())) {
            gives.push((frag, 1));
        }
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        gives,
        0,
        QuestStatus::Started,
        ctx.variables.clone(),
        false,
    ));
    out.sound(SOUND_ITEMGET);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mid_quest::MidQuestAction;

    fn step_gives(out: &MidQuestOutcome) -> Vec<(i32, i64)> {
        out.actions
            .iter()
            .filter_map(|a| match a {
                MidQuestAction::ApplyStep(s) => Some(s.gives.clone()),
                _ => None,
            })
            .flatten()
            .collect()
    }

    fn step_takes(out: &MidQuestOutcome) -> Vec<(i32, i64)> {
        out.actions
            .iter()
            .filter_map(|a| match a {
                MidQuestAction::ApplyStep(s) => Some(s.takes.clone()),
                _ => None,
            })
            .flatten()
            .collect()
    }

    #[test]
    fn q327_nestle_trades_all_four_relics_for_supplies() {
        let m = meta(327).expect("Q327 meta");
        assert!(m.npcs.contains(&Q327_NESTLE));
        assert!(matches!(
            event_npcs(327, "tradeUrn"),
            MidEventNpcs::One(Q327_NESTLE)
        ));
        assert!(matches!(
            event_npcs(327, "tradeTiara"),
            MidEventNpcs::One(Q327_NESTLE)
        ));
        assert!(matches!(
            event_npcs(327, "tradeMirror"),
            MidEventNpcs::One(Q327_NESTLE)
        ));
        assert!(matches!(
            event_npcs(327, "tradeNecklace"),
            MidEventNpcs::One(Q327_NESTLE)
        ));
        assert!(matches!(
            event_npcs(327, "sellUrn"),
            MidEventNpcs::One(Q327_IRIS)
        ));

        // Negative control: unstarted talk shows no bypass action links, and unstarted trade does nothing.
        let mut unstarted = MidQuestContext {
            status: QuestStatus::Created,
            ..Default::default()
        };
        let talk_unstarted = q327_on_talk(&unstarted, Q327_NESTLE);
        assert!(talk_unstarted.actions.is_empty());
        assert!(!talk_unstarted
            .html
            .unwrap_or_default()
            .contains("bypass -h quest 327"));
        unstarted.item_counts.insert(Q327_ANCIENT_URN, 1);
        assert!(q327_on_event(&unstarted, "tradeUrn", &mut || 0.0)
            .actions
            .is_empty());

        let mut ctx = MidQuestContext {
            status: QuestStatus::Started,
            ..Default::default()
        };
        ctx.variables.insert("cond".to_owned(), "1".to_owned());

        // Started talk exposes all four Nestle exchange links.
        let talk_started = q327_on_talk(&ctx, Q327_NESTLE)
            .html
            .unwrap_or_default();
        for ev in ["tradeUrn", "tradeTiara", "tradeMirror", "tradeNecklace"] {
            assert!(
                talk_started.contains(&format!("bypass -h quest 327 {ev}")),
                "missing Q327 Nestle link for {ev}"
            );
        }

        // Negative control: trading without holding the relic performs no exchange.
        assert!(q327_on_event(&ctx, "tradeUrn", &mut || 0.0)
            .actions
            .is_empty());

        ctx.item_counts.insert(Q327_ANCIENT_URN, 1);
        let urn_min = q327_on_event(&ctx, "tradeUrn", &mut || 0.0);
        assert_eq!(step_takes(&urn_min), vec![(Q327_ANCIENT_URN, 1)]);
        assert_eq!(step_gives(&urn_min), vec![(Q327_SOULSHOT_D, 70)]);
        let urn_max = q327_on_event(&ctx, "tradeUrn", &mut || 0.99);
        assert_eq!(step_takes(&urn_max), vec![(Q327_ANCIENT_URN, 1)]);
        assert_eq!(step_gives(&urn_max), vec![(Q327_SOULSHOT_D, 110)]);

        ctx.item_counts.insert(Q327_ANCIENT_NECKLACE, 1);
        let neck_min = q327_on_event(&ctx, "tradeNecklace", &mut || 0.0);
        assert_eq!(step_takes(&neck_min), vec![(Q327_ANCIENT_NECKLACE, 1)]);
        assert_eq!(step_gives(&neck_min), vec![(Q327_SPIRITSHOT_D, 50)]);
        let neck_max = q327_on_event(&ctx, "tradeNecklace", &mut || 0.99);
        assert_eq!(step_takes(&neck_max), vec![(Q327_ANCIENT_NECKLACE, 1)]);
        assert_eq!(step_gives(&neck_max), vec![(Q327_SPIRITSHOT_D, 90)]);

        ctx.item_counts.insert(Q327_ANCIENT_TIARA, 1);
        let tiara_heal = q327_on_event(&ctx, "tradeTiara", &mut || 0.1);
        assert_eq!(step_takes(&tiara_heal), vec![(Q327_ANCIENT_TIARA, 1)]);
        assert_eq!(step_gives(&tiara_heal), vec![(Q327_HEALING_POTION, 1)]);
        let tiara_haste = q327_on_event(&ctx, "tradeTiara", &mut || 0.5);
        assert_eq!(step_takes(&tiara_haste), vec![(Q327_ANCIENT_TIARA, 1)]);
        assert_eq!(step_gives(&tiara_haste), vec![(Q327_HASTE_POTION, 1)]);
        let tiara_alacrity = q327_on_event(&ctx, "tradeTiara", &mut || 0.85);
        assert_eq!(step_takes(&tiara_alacrity), vec![(Q327_ANCIENT_TIARA, 1)]);
        assert_eq!(step_gives(&tiara_alacrity), vec![(Q327_ALACRITY_POTION, 1)]);

        ctx.item_counts.insert(Q327_ANCIENT_MIRROR, 1);
        let mirror_soe = q327_on_event(&ctx, "tradeMirror", &mut || 0.1);
        assert_eq!(step_takes(&mirror_soe), vec![(Q327_ANCIENT_MIRROR, 1)]);
        assert_eq!(step_gives(&mirror_soe), vec![(Q327_SCROLL_OF_ESCAPE, 1)]);
        let mirror_sor = q327_on_event(&ctx, "tradeMirror", &mut || 0.9);
        assert_eq!(step_takes(&mirror_sor), vec![(Q327_ANCIENT_MIRROR, 1)]);
        assert_eq!(step_gives(&mirror_sor), vec![(Q327_SCROLL_OF_RES, 1)]);
    }
}
