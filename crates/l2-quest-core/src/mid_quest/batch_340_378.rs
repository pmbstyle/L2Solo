//! Pure-safe Rust mid-level quest handlers for Q340, Q350, Q363, Q364, and Q378.

use std::collections::BTreeMap;

use crate::declarative::QuestStatus;

use super::{
    link, page, MidEventNpcs, MidQuestContext, MidQuestMeta, MidQuestOutcome, MidStepSpec,
    ADENA_ITEM_ID, SOUND_ACCEPT, SOUND_FINISH, SOUND_ITEMGET, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[340, 350, 363, 364, 378];

const SOUND_GIVEUP: &str = "ItemSound.quest_giveup";

fn step_with(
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

fn vars_with(ctx: &MidQuestContext, updates: &[(&str, &str)]) -> BTreeMap<String, String> {
    let mut vars = ctx.variables.clone();
    for (k, v) in updates {
        vars.insert((*k).to_owned(), (*v).to_owned());
    }
    vars
}

pub fn reward_items(id: i32) -> Vec<i32> {
    match id {
        364 => vec![ADENA_ITEM_ID, Q364_ECHO],
        378 => vec![ADENA_ITEM_ID, 846, 847, 848, 879, 890, 909, 910],
        _ => Vec::new(),
    }
}

pub fn meta(id: i32) -> Option<MidQuestMeta> {
    match id {
        340 => Some(Q340_META),
        350 => Some(Q350_META),
        363 => Some(Q363_META),
        364 => Some(Q364_META),
        378 => Some(Q378_META),
        _ => None,
    }
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    match id {
        340 => q340_event_npcs(event),
        350 => q350_event_npcs(event),
        363 => q363_event_npcs(event),
        364 => q364_event_npcs(event),
        378 => MidEventNpcs::One(Q378_RANSPO),
        _ => MidEventNpcs::None,
    }
}

pub fn can_talk(id: i32, ctx: &MidQuestContext) -> bool {
    match id {
        350 => ctx.is_started() || ctx.level >= Q350_MIN_LEVEL,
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
        340 => q340_on_event(ctx, event),
        350 => q350_on_event(ctx, event),
        363 => q363_on_event(ctx, event),
        364 => q364_on_event(ctx, event, rng),
        378 => q378_on_event(ctx, event),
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
        340 => q340_on_talk(ctx, npc_id),
        350 => q350_on_talk(ctx, npc_id),
        363 => q363_on_talk(ctx, npc_id),
        364 => q364_on_talk(ctx, npc_id),
        378 => q378_on_talk(ctx, npc_id),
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
        340 => q340_on_kill(ctx, npc_id, rng),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_abort(id: i32, _ctx: &MidQuestContext) -> MidQuestOutcome {
    match id {
        350 => {
            let mut out = MidQuestOutcome::none();
            out.abandon(Q350_STARTER_CRYSTALS);
            out
        }
        _ => MidQuestOutcome::none(),
    }
}

// =========================================================================
// Q340: Subjugation of Lizardmen
// =========================================================================

const Q340_WEISZ: i32 = 7385;
const Q340_ADONIUS: i32 = 7375;
const Q340_LEVIAN: i32 = 7037;
const Q340_CHEST: i32 = 7989;
const Q340_BIFRONS: i32 = 10146;

const Q340_CARGO: i32 = 4255;
const Q340_HOLY: i32 = 4256;
const Q340_ROSARY: i32 = 4257;
const Q340_TOTEM: i32 = 4258;

const Q340_MIN_LEVEL: i32 = 17;
const Q340_CARGO_REQUIRED: i64 = 30;
const Q340_SYMBOL_CHANCE: f64 = 0.1;
const Q340_ROSARY_CHANCE: f64 = 0.1;
const Q340_REFUSE_ADENA: i64 = 4090;
const Q340_REWARD_ADENA: i64 = 14700;
const Q340_CHEST_LIFETIME: i32 = 30000;

const Q340_META: MidQuestMeta = MidQuestMeta {
    id: 340,
    name: "Subjugation of Lizardmen",
    npcs: &[Q340_WEISZ, Q340_ADONIUS, Q340_LEVIAN, Q340_CHEST],
    start_npcs: &[Q340_WEISZ],
    kill_npcs: &[8, 10, 14, 24, 27, 30, Q340_BIFRONS],
    quest_items: &[Q340_TOTEM],
    quest_spawns: &[Q340_CHEST],
    has_on_kill: true,
    has_on_abort: false,
    needs_adena_rate: true,
    needs_nearby_talk_npc: false,
    needs_active_npc_talk: false,
    needs_owned_spawns: true,
    needs_pk_and_sin_eater: false,
    needs_active_quest_count: false,
};

fn q340_event_npcs(event: &str) -> MidEventNpcs {
    match event {
        "start" | "temple" | "refuse" | "paid_continue" | "paid_quit" => {
            MidEventNpcs::One(Q340_WEISZ)
        }
        "adonius" => MidEventNpcs::One(Q340_ADONIUS),
        "levian" => MidEventNpcs::One(Q340_LEVIAN),
        "chest" => MidEventNpcs::One(Q340_CHEST),
        _ => MidEventNpcs::None,
    }
}

fn q340_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || ctx.level < Q340_MIN_LEVEL {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_with(
            Vec::new(),
            Vec::new(),
            QuestStatus::Started,
            vars_with(ctx, &[("cond", "1")]),
        ))
        .sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Weisz",
            &format!(
                "Recover {Q340_CARGO_REQUIRED} of the stolen cargo boxes from the Felim Lizardmen."
            ),
            "",
        ));
    }

    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let cond = ctx.cond();
    let cargo = ctx.count(Q340_CARGO);

    if matches!(event, "temple" | "refuse" | "paid_continue" | "paid_quit") {
        if cond != 1 || cargo < Q340_CARGO_REQUIRED {
            return MidQuestOutcome::none();
        }
        if event == "refuse" {
            return MidQuestOutcome::html_only(page(
                "Weisz",
                "The temple can wait. Name your price.",
                &format!(
                    "{}<br>{}",
                    link(340, "paid_continue", "Take the payment and keep hunting."),
                    link(340, "paid_quit", "Take the payment and be done.")
                ),
            ));
        }
        if event == "temple" {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_with(
                vec![(Q340_CARGO, cargo)],
                Vec::new(),
                QuestStatus::Started,
                vars_with(ctx, &[("cond", "2")]),
            ))
            .sound(SOUND_MIDDLE);
            return out.with_html(page(
                "Weisz",
                "Speak to Priest Adonius about the temple raid.",
                "",
            ));
        }
        let quitting = event == "paid_quit";
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_with(
            vec![(Q340_CARGO, cargo)],
            vec![(ADENA_ITEM_ID, ctx.scaled_adena(Q340_REFUSE_ADENA))],
            if quitting {
                QuestStatus::Created
            } else {
                QuestStatus::Started
            },
            if quitting {
                BTreeMap::new()
            } else {
                vars_with(ctx, &[("cond", "1")])
            },
        ))
        .sound(if quitting { SOUND_FINISH } else { SOUND_MIDDLE });
        return out.with_html(page(
            "Weisz",
            if quitting {
                "Our business is concluded."
            } else {
                "Bring me another thirty boxes."
            },
            "",
        ));
    }

    if event == "adonius" && cond == 2 {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_with(
            Vec::new(),
            Vec::new(),
            QuestStatus::Started,
            vars_with(ctx, &[("cond", "3")]),
        ))
        .sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Adonius",
            "Recover Agnes's Holy Symbol and Rosary from the Langk Lizardmen.",
            "",
        ));
    }

    if event == "levian" && cond == 4 {
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_with(
            Vec::new(),
            Vec::new(),
            QuestStatus::Started,
            vars_with(ctx, &[("cond", "5")]),
        ))
        .sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Levian",
            "Destroy Bifrons and recover the totem it guards.",
            "",
        ));
    }

    if event == "chest" && cond == 5 {
        if !ctx.has_owned_spawn(Q340_CHEST) {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_with(
            Vec::new(),
            vec![(Q340_TOTEM, 1)],
            QuestStatus::Started,
            vars_with(ctx, &[("cond", "6")]),
        ))
        .sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Chest of Bifrons",
            "The chest holds a black totem. Take it to Levian.",
            "",
        ));
    }

    MidQuestOutcome::none()
}

fn q340_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !Q340_META.npcs.contains(&npc_id) {
        return MidQuestOutcome::none();
    }
    if ctx.is_completed() {
        return MidQuestOutcome::html_only(page(
            "Weisz",
            "You have already completed this task.",
            "",
        ));
    }
    if !ctx.is_started() {
        if npc_id != Q340_WEISZ {
            return MidQuestOutcome::none();
        }
        if ctx.level < Q340_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Weisz",
                &format!("Only an adventurer of level {Q340_MIN_LEVEL} or above can help us."),
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Weisz",
            "Lizardmen have been raiding the trade wagons.",
            &link(340, "start", "Accept the subjugation."),
        ));
    }

    let cond = ctx.cond();

    if npc_id == Q340_WEISZ {
        if cond == 1 {
            let cargo = ctx.count(Q340_CARGO);
            if cargo < Q340_CARGO_REQUIRED {
                return MidQuestOutcome::html_only(page(
                    "Weisz",
                    &format!("Trade Cargo: {cargo}/{Q340_CARGO_REQUIRED}."),
                    "",
                ));
            }
            return MidQuestOutcome::html_only(page(
                "Weisz",
                "You have recovered the cargo.",
                &format!(
                    "{}<br>{}",
                    link(340, "temple", "Hear him out about the temple."),
                    link(340, "refuse", "Ask only for payment.")
                ),
            ));
        }
        if cond == 2 {
            return MidQuestOutcome::html_only(page(
                "Weisz",
                "Priest Adonius is waiting for you.",
                "",
            ));
        }
        if cond == 7 {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_with(
                Vec::new(),
                vec![(ADENA_ITEM_ID, ctx.scaled_adena(Q340_REWARD_ADENA))],
                QuestStatus::Completed,
                vars_with(ctx, &[("cond", "0")]),
            ))
            .sound(SOUND_FINISH);
            return out.with_html(page(
                "Weisz",
                "The lizardmen are broken. Take your reward.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page("Weisz", "Your task is not finished yet.", ""));
    }

    if npc_id == Q340_ADONIUS {
        if cond == 2 {
            return MidQuestOutcome::html_only(page(
                "Adonius",
                "The lizardmen defiled our shrine.",
                &link(340, "adonius", "Offer to recover the relics."),
            ));
        }
        if cond == 3 {
            let holy = ctx.count(Q340_HOLY);
            let rosary = ctx.count(Q340_ROSARY);
            if holy == 0 || rosary == 0 {
                return MidQuestOutcome::html_only(page(
                    "Adonius",
                    &format!("Holy Symbol: {holy}/1. Rosary: {rosary}/1."),
                    "",
                ));
            }
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_with(
                vec![(Q340_HOLY, holy), (Q340_ROSARY, rosary)],
                Vec::new(),
                QuestStatus::Started,
                vars_with(ctx, &[("cond", "4")]),
            ))
            .sound(SOUND_MIDDLE);
            return out.with_html(page(
                "Adonius",
                "Agnes can rest now. High Priestess Levian should hear of this.",
                "",
            ));
        }
        if cond == 4 {
            return MidQuestOutcome::html_only(page(
                "Adonius",
                "Speak with High Priestess Levian.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Adonius",
            "We have nothing to discuss yet.",
            "",
        ));
    }

    if npc_id == Q340_LEVIAN {
        if cond == 4 {
            return MidQuestOutcome::html_only(page(
                "Levian",
                "A demon commands the lizardmen.",
                &link(340, "levian", "Accept the hunt."),
            ));
        }
        if cond == 5 {
            return MidQuestOutcome::html_only(page("Levian", "Bifrons still lives.", ""));
        }
        if cond == 6 {
            let totem = ctx.count(Q340_TOTEM);
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_with(
                vec![(Q340_TOTEM, totem)],
                Vec::new(),
                QuestStatus::Started,
                vars_with(ctx, &[("cond", "7")]),
            ))
            .sound(SOUND_MIDDLE);
            return out.with_html(page(
                "Levian",
                "I will destroy this totem. Report to Guard Weisz.",
                "",
            ));
        }
        if cond == 7 {
            return MidQuestOutcome::html_only(page(
                "Levian",
                "Guard Weisz is waiting for your report.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Levian",
            "We have nothing to discuss yet.",
            "",
        ));
    }

    if !ctx.has_owned_spawn(Q340_CHEST) {
        return MidQuestOutcome::html_only(page(
            "Chest of Bifrons",
            "The chest does not open for you.",
            "",
        ));
    }
    if cond != 5 {
        return MidQuestOutcome::html_only(page("Chest of Bifrons", "The chest is empty.", ""));
    }
    MidQuestOutcome::html_only(page(
        "Chest of Bifrons",
        "The chest is unlocked.",
        &link(340, "chest", "Search the chest."),
    ))
}

fn q340_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let cond = ctx.cond();

    if npc_id == Q340_BIFRONS {
        let mut out = MidQuestOutcome::none();
        out.spawn_at_npc(Q340_CHEST, Q340_CHEST_LIFETIME);
        return out;
    }

    let cargo_chance = match npc_id {
        8 => Some(0.5),
        10 => Some(0.52),
        14 => Some(0.55),
        _ => None,
    };
    if let Some(chance) = cargo_chance {
        let cargo = ctx.count(Q340_CARGO);
        if cond != 1 || cargo >= Q340_CARGO_REQUIRED {
            return MidQuestOutcome::none();
        }
        if rng() >= chance {
            return MidQuestOutcome::none();
        }
        let complete = cargo.saturating_add(1) >= Q340_CARGO_REQUIRED;
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_with(
            Vec::new(),
            vec![(Q340_CARGO, 1)],
            QuestStatus::Started,
            ctx.variables.clone(),
        ))
        .sound(if complete {
            SOUND_MIDDLE
        } else {
            SOUND_ITEMGET
        });
        return out;
    }

    if !matches!(npc_id, 24 | 27 | 30) || cond != 3 {
        return MidQuestOutcome::none();
    }
    let holy = ctx.count(Q340_HOLY);
    let rosary = ctx.count(Q340_ROSARY);
    if holy > 0 && rosary > 0 {
        return MidQuestOutcome::none();
    }
    if rng() >= Q340_SYMBOL_CHANCE {
        return MidQuestOutcome::none();
    }
    let mut gives = Vec::new();
    if holy == 0 {
        gives.push((Q340_HOLY, 1));
    }
    if rosary == 0 && rng() < Q340_ROSARY_CHANCE {
        gives.push((Q340_ROSARY, 1));
    }
    if gives.is_empty() {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_with(
        Vec::new(),
        gives,
        QuestStatus::Started,
        ctx.variables.clone(),
    ))
    .sound(SOUND_ITEMGET);
    out
}

// =========================================================================
// Q350: Enhance Your Weapon
// =========================================================================

const Q350_JUREK: i32 = 7115;
const Q350_GIDEON: i32 = 7194;
const Q350_WINONIN: i32 = 7856;
const Q350_MIN_LEVEL: i32 = 40;

const Q350_RED_CRYSTAL: i32 = 4629;
const Q350_GREEN_CRYSTAL: i32 = 4640;
const Q350_BLUE_CRYSTAL: i32 = 4651;
const Q350_STARTER_CRYSTALS: &[i32] = &[Q350_RED_CRYSTAL, Q350_GREEN_CRYSTAL, Q350_BLUE_CRYSTAL];

const Q350_META: MidQuestMeta = MidQuestMeta {
    id: 350,
    name: "Enhance Your Weapon",
    npcs: &[Q350_JUREK, Q350_GIDEON, Q350_WINONIN],
    start_npcs: &[Q350_JUREK, Q350_GIDEON, Q350_WINONIN],
    kill_npcs: crate::soul_crystal::SOUL_CRYSTAL_MOBS,
    quest_items: &[],
    quest_spawns: &[],
    has_on_kill: false,
    has_on_abort: true,
    needs_adena_rate: false,
    needs_nearby_talk_npc: false,
    needs_active_npc_talk: false,
    needs_owned_spawns: false,
    needs_pk_and_sin_eater: false,
    needs_active_quest_count: false,
};

fn q350_npc_name(npc_id: i32) -> Option<&'static str> {
    match npc_id {
        Q350_JUREK => Some("Grand Magister Jurek"),
        Q350_GIDEON => Some("Magister Gideon"),
        Q350_WINONIN => Some("Magister Winonin"),
        _ => None,
    }
}

fn q350_page(npc_id: i32, text: &str) -> String {
    let who = q350_npc_name(npc_id).unwrap_or("");
    format!("<html><body>{who}:<br>{text}</body></html>")
}

fn q350_link(npc_id: i32, event: &str, text: &str) -> String {
    link(350, &format!("{npc_id}_{event}"), text)
}

fn q350_parse_event(event: &str) -> Option<(i32, &str)> {
    let (npc_str, action) = event.split_once('_')?;
    let npc_id = match npc_str {
        "7115" => Q350_JUREK,
        "7194" => Q350_GIDEON,
        "7856" => Q350_WINONIN,
        _ => return None,
    };
    if matches!(
        action,
        "start" | "red" | "green" | "blue" | "help" | "quit"
    ) {
        Some((npc_id, action))
    } else {
        None
    }
}

fn q350_event_npcs(event: &str) -> MidEventNpcs {
    match q350_parse_event(event) {
        Some((npc_id, _)) => MidEventNpcs::One(npc_id),
        None => MidEventNpcs::None,
    }
}

fn q350_has_crystal(ctx: &MidQuestContext) -> bool {
    (4629..=4664).any(|id| ctx.has(id))
        || (5577..=5582).any(|id| ctx.has(id))
        || ctx.has(5908)
        || ctx.has(5911)
        || ctx.has(5914)
}

fn q350_progress_page(npc_id: i32, held: bool) -> String {
    let body = if held {
        "You already carry a soul crystal or its broken remains. Collect souls with an intact crystal. \
         If you need a new crystal, first put away your existing crystals or discard the broken remains."
            .to_owned()
    } else {
        format!(
            "Choose a soul crystal. Its color determines which special ability it can bestow on a particular weapon.<br><br>{}<br>{}<br>{}",
            q350_link(npc_id, "red", "Red Soul Crystal"),
            q350_link(npc_id, "green", "Green Soul Crystal"),
            q350_link(npc_id, "blue", "Blue Soul Crystal"),
        )
    };
    q350_page(
        npc_id,
        &format!(
            "{body}<br><br>{}<br>{}",
            q350_link(npc_id, "help", "How do I collect souls?"),
            q350_link(
                npc_id,
                "quit",
                "Quit (unused stage 0 crystals will be removed)."
            )
        ),
    )
}

fn q350_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if q350_npc_name(npc_id).is_none() {
        return MidQuestOutcome::none();
    }
    if ctx.is_started() {
        return MidQuestOutcome::html_only(q350_progress_page(npc_id, q350_has_crystal(ctx)));
    }
    if ctx.level < Q350_MIN_LEVEL {
        return MidQuestOutcome::html_only(q350_page(
            npc_id,
            "Return when you reach level 40.",
        ));
    }
    MidQuestOutcome::html_only(q350_page(
        npc_id,
        &format!(
            "A great darkness approaches. We are preparing by learning to enhance our weapons \
             with the souls of powerful creatures.<br><br>{}",
            q350_link(npc_id, "start", "I wish to learn how to enhance my weapon.")
        ),
    ))
}

fn q350_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let Some((npc_id, action)) = q350_parse_event(event) else {
        return MidQuestOutcome::none();
    };
    if action == "start" {
        let mut out = MidQuestOutcome::none();
        if !ctx.is_started() {
            if ctx.level < Q350_MIN_LEVEL {
                return MidQuestOutcome::none();
            }
            out.set_state(QuestStatus::Started)
                .set_var_int("cond", 1)
                .sound(SOUND_ACCEPT);
        }
        return out.with_html(q350_progress_page(npc_id, q350_has_crystal(ctx)));
    }
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let color_item = match action {
        "red" => Some(Q350_RED_CRYSTAL),
        "green" => Some(Q350_GREEN_CRYSTAL),
        "blue" => Some(Q350_BLUE_CRYSTAL),
        _ => None,
    };
    if let Some(crystal_id) = color_item {
        let mut out = MidQuestOutcome::none();
        if !q350_has_crystal(ctx) {
            out.give_item(crystal_id, 1);
        }
        return out.with_html(q350_progress_page(npc_id, true));
    }
    if action == "help" {
        return MidQuestOutcome::html_only(q350_page(
            npc_id,
            &format!(
                "Carry only one soul crystal while collecting souls. Use it on a suitable monster \
                 when its HP is at half or below, then land the killing blow. Absorption may fail or break the crystal. \
                 As the crystal grows, it requires stronger souls.<br><br>\
                 Seek suitable creatures near Oren, in the Forest of Mirrors, Giants Cave, the Devastated Castle, \
                 the upper Tower of Insolence, deep in Antharas' Lair, the Garden of Eva or Devil's Isle. \
                 Ordinary absorption reaches stage 10; higher stages require special bosses.<br><br>\
                 Take a crystal of the required color and stage, your weapon and the required payment to a blacksmith. \
                 The ability depends on the weapon.<br><br>{}",
                q350_link(npc_id, "start", "Back")
            ),
        ));
    }
    if action == "quit" {
        let mut out = MidQuestOutcome::none();
        out.abandon(Q350_STARTER_CRYSTALS);
        return out.with_html(q350_page(
            npc_id,
            "You have left the quest. Return when you wish to collect souls again.",
        ));
    }
    MidQuestOutcome::none()
}

// =========================================================================
// Q363: Sorrowful Sound of Flute
// =========================================================================

const Q363_NANARIN: i32 = 7956;
const Q363_BARBADO: i32 = 7959;
const Q363_ADVISERS: &[i32] = &[7595, 7458, 7057, 7594, 7058];

const Q363_CLOTHES: i32 = 4318;
const Q363_FLUTE: i32 = 4319;
const Q363_BLACK_BEER: i32 = 4320;
const Q363_PROPS: &[i32] = &[Q363_CLOTHES, Q363_FLUTE, Q363_BLACK_BEER];
const Q363_THEME_OF_SOLITUDE: i32 = 4420;
const Q363_MIN_LEVEL: i32 = 15;

const Q363_META: MidQuestMeta = MidQuestMeta {
    id: 363,
    name: "Sorrowful Sound of Flute",
    npcs: &[Q363_NANARIN, Q363_BARBADO, 7595, 7458, 7057, 7594, 7058],
    start_npcs: &[Q363_NANARIN],
    kill_npcs: &[],
    quest_items: &[Q363_FLUTE],
    quest_spawns: &[],
    has_on_kill: false,
    has_on_abort: false,
    needs_adena_rate: false,
    needs_nearby_talk_npc: false,
    needs_active_npc_talk: false,
    needs_owned_spawns: false,
    needs_pk_and_sin_eater: false,
    needs_active_quest_count: false,
};

fn q363_event_npcs(event: &str) -> MidEventNpcs {
    match event {
        "start" | "clothes" | "flute" | "beer" => MidEventNpcs::One(Q363_NANARIN),
        _ => MidEventNpcs::None,
    }
}

fn q363_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || ctx.level < Q363_MIN_LEVEL {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_with(
            Vec::new(),
            Vec::new(),
            QuestStatus::Started,
            vars_with(ctx, &[("cond", "1")]),
        ))
        .sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Nanarin",
            "Ask the townspeople what they would like to see.",
            "",
        ));
    }
    if !ctx.is_started() || ctx.cond() != 2 {
        return MidQuestOutcome::none();
    }
    let prop = match event {
        "clothes" => Q363_CLOTHES,
        "flute" => Q363_FLUTE,
        "beer" => Q363_BLACK_BEER,
        _ => return MidQuestOutcome::none(),
    };
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_with(
        Vec::new(),
        vec![(prop, 1)],
        QuestStatus::Started,
        vars_with(ctx, &[("cond", "3")]),
    ))
    .sound(SOUND_MIDDLE);
    out.with_html(page(
        "Nanarin",
        "Take this to Barbado and see how the audience receives it.",
        "",
    ))
}

fn q363_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !Q363_META.npcs.contains(&npc_id) {
        return MidQuestOutcome::none();
    }
    if ctx.is_completed() {
        return MidQuestOutcome::html_only(page("Nanarin", "You have already helped me.", ""));
    }
    if !ctx.is_started() {
        if npc_id != Q363_NANARIN {
            return MidQuestOutcome::none();
        }
        if ctx.level < Q363_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Nanarin",
                &format!("Come back when you have reached level {Q363_MIN_LEVEL}."),
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Nanarin",
            "My performances draw no crowd any more.",
            &link(363, "start", "Offer to ask around."),
        ));
    }

    let cond = ctx.cond();

    if Q363_ADVISERS.contains(&npc_id) {
        if cond == 1 {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_with(
                Vec::new(),
                Vec::new(),
                QuestStatus::Started,
                vars_with(ctx, &[("cond", "2")]),
            ))
            .sound(SOUND_MIDDLE);
            return out.with_html(page(
                "Townsfolk",
                "They say the sound of a flute would suit Nanarin best.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Townsfolk",
            "I have already given you my opinion.",
            "",
        ));
    }

    if npc_id == Q363_NANARIN {
        if cond == 1 {
            return MidQuestOutcome::html_only(page(
                "Nanarin",
                "Ask the townspeople what they would like to see.",
                "",
            ));
        }
        if cond == 2 {
            return MidQuestOutcome::html_only(page(
                "Nanarin",
                "What should I take to the stage?",
                &format!(
                    "{}<br>{}<br>{}",
                    link(363, "clothes", "The event clothes."),
                    link(363, "flute", "The flute."),
                    link(363, "beer", "The black beer.")
                ),
            ));
        }
        if cond == 3 {
            return MidQuestOutcome::html_only(page(
                "Nanarin",
                "Barbado is waiting to hear how it went.",
                "",
            ));
        }
        let succeeded = ctx.get_int("success") == 1;
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_with(
            Vec::new(),
            if succeeded {
                vec![(Q363_THEME_OF_SOLITUDE, 1)]
            } else {
                Vec::new()
            },
            QuestStatus::Created,
            BTreeMap::new(),
        ))
        .sound(if succeeded {
            SOUND_FINISH
        } else {
            SOUND_GIVEUP
        });
        return out.with_html(page(
            "Nanarin",
            if succeeded {
                "The flute was exactly right. Take this score as my thanks."
            } else {
                "That was not what the crowd wanted. I will try again another day."
            },
            "",
        ));
    }

    // BARBADO
    if cond == 4 {
        return MidQuestOutcome::html_only(page(
            "Barbado",
            "Go and tell Nanarin yourself.",
            "",
        ));
    }
    if cond != 3 {
        return MidQuestOutcome::html_only(page(
            "Barbado",
            "Nanarin has nothing on stage yet.",
            "",
        ));
    }
    let succeeded = ctx.count(Q363_FLUTE) > 0;
    let takes: Vec<(i32, i64)> = Q363_PROPS
        .iter()
        .filter_map(|&item_id| {
            let n = ctx.count(item_id);
            if n > 0 {
                Some((item_id, n))
            } else {
                None
            }
        })
        .collect();
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_with(
        takes,
        Vec::new(),
        QuestStatus::Started,
        vars_with(
            ctx,
            &[("cond", "4"), ("success", if succeeded { "1" } else { "0" })],
        ),
    ))
    .sound(SOUND_MIDDLE);
    out.with_html(page(
        "Barbado",
        if succeeded {
            "The flute silenced the whole tavern. Nanarin should hear this."
        } else {
            "The crowd barely looked up. Nanarin should hear this."
        },
        "",
    ))
}

// =========================================================================
// Q364: Jovial Accordion
// =========================================================================

const Q364_BARBADO: i32 = 7959;
const Q364_SWAN: i32 = 7957;
const Q364_SABRIN: i32 = 7060;
const Q364_XABER: i32 = 7075;
const Q364_CLOTH_CHEST: i32 = 7961;
const Q364_BEER_CHEST: i32 = 7960;

const Q364_CLOTH_KEY: i32 = 4323;
const Q364_BEER_KEY: i32 = 4324;
const Q364_STOLEN_BEER: i32 = 4321;
const Q364_STOLEN_CLOTHES: i32 = 4322;
const Q364_ECHO: i32 = 4421;

const Q364_MIN_LEVEL: i32 = 15;
const Q364_BOTH_RECOVERED_ADENA: i64 = 100;
const Q364_CHEST_CHANCE: f64 = 0.5;

const Q364_META: MidQuestMeta = MidQuestMeta {
    id: 364,
    name: "Jovial Accordion",
    npcs: &[
        Q364_BARBADO,
        Q364_SWAN,
        Q364_SABRIN,
        Q364_XABER,
        Q364_CLOTH_CHEST,
        Q364_BEER_CHEST,
    ],
    start_npcs: &[Q364_BARBADO],
    kill_npcs: &[],
    quest_items: &[Q364_STOLEN_BEER, Q364_CLOTH_KEY, Q364_BEER_KEY],
    quest_spawns: &[],
    has_on_kill: false,
    has_on_abort: false,
    needs_adena_rate: true,
    needs_nearby_talk_npc: false,
    needs_active_npc_talk: false,
    needs_owned_spawns: false,
    needs_pk_and_sin_eater: false,
    needs_active_quest_count: false,
};

struct Q364ChestSpec {
    npc: i32,
    key: i32,
    loot: i32,
    who: &'static str,
    event: &'static str,
}

const Q364_BEER_SPEC: Q364ChestSpec = Q364ChestSpec {
    npc: Q364_BEER_CHEST,
    key: Q364_BEER_KEY,
    loot: Q364_STOLEN_BEER,
    who: "Beer Chest",
    event: "beer",
};

const Q364_CLOTH_SPEC: Q364ChestSpec = Q364ChestSpec {
    npc: Q364_CLOTH_CHEST,
    key: Q364_CLOTH_KEY,
    loot: Q364_STOLEN_CLOTHES,
    who: "Cloth Chest",
    event: "cloth",
};

fn q364_chest_by_event(event: &str) -> Option<&'static Q364ChestSpec> {
    match event {
        "beer" => Some(&Q364_BEER_SPEC),
        "cloth" => Some(&Q364_CLOTH_SPEC),
        _ => None,
    }
}

fn q364_chest_by_npc(npc_id: i32) -> Option<&'static Q364ChestSpec> {
    match npc_id {
        Q364_BEER_CHEST => Some(&Q364_BEER_SPEC),
        Q364_CLOTH_CHEST => Some(&Q364_CLOTH_SPEC),
        _ => None,
    }
}

fn q364_owner(npc_id: i32) -> Option<(i32, &'static str)> {
    match npc_id {
        Q364_SABRIN => Some((Q364_STOLEN_BEER, "Sabrin")),
        Q364_XABER => Some((Q364_STOLEN_CLOTHES, "Xaber")),
        _ => None,
    }
}

fn q364_event_npcs(event: &str) -> MidEventNpcs {
    match event {
        "start" => MidEventNpcs::One(Q364_BARBADO),
        "keys" => MidEventNpcs::One(Q364_SWAN),
        _ => match q364_chest_by_event(event) {
            Some(spec) => MidEventNpcs::One(spec.npc),
            None => MidEventNpcs::None,
        },
    }
}

fn q364_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || ctx.level < Q364_MIN_LEVEL {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_with(
            Vec::new(),
            Vec::new(),
            QuestStatus::Started,
            vars_with(ctx, &[("cond", "1"), ("items", "0")]),
        ))
        .sound(SOUND_ACCEPT);
        return out.with_html(page(
            "Barbado",
            "Swan knows who took the festival supplies. Go and ask him.",
            "",
        ));
    }

    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let cond = ctx.cond();

    if event == "keys" {
        if cond != 1 {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_with(
            Vec::new(),
            vec![(Q364_CLOTH_KEY, 1), (Q364_BEER_KEY, 1)],
            QuestStatus::Started,
            vars_with(ctx, &[("cond", "2")]),
        ))
        .sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Swan",
            "Two keys, two chests. Return whatever you find to its owner.",
            "",
        ));
    }

    let Some(chest) = q364_chest_by_event(event) else {
        return MidQuestOutcome::none();
    };
    if cond != 2 || !ctx.has(chest.key) {
        return MidQuestOutcome::none();
    }
    let found = rng() < Q364_CHEST_CHANCE;
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_with(
        vec![(chest.key, 1)],
        if found {
            vec![(chest.loot, 1)]
        } else {
            Vec::new()
        },
        QuestStatus::Started,
        ctx.variables.clone(),
    ));
    if found {
        out.sound(SOUND_ITEMGET);
    }
    out.with_html(page(
        chest.who,
        if found {
            "The stolen goods are here."
        } else {
            "The chest is empty."
        },
        "",
    ))
}

fn q364_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !Q364_META.npcs.contains(&npc_id) {
        return MidQuestOutcome::none();
    }
    if ctx.is_completed() {
        return MidQuestOutcome::html_only(page(
            "Barbado",
            "You have already helped with the festival.",
            "",
        ));
    }
    if !ctx.is_started() {
        if npc_id != Q364_BARBADO {
            return MidQuestOutcome::none();
        }
        if ctx.level < Q364_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Barbado",
                &format!("Come back when you have reached level {Q364_MIN_LEVEL}."),
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Barbado",
            "Someone has robbed the festival stores.",
            &link(364, "start", "Offer to look into it."),
        ));
    }

    let cond = ctx.cond();

    if npc_id == Q364_BARBADO {
        if cond != 3 {
            return MidQuestOutcome::html_only(page("Barbado", "Swan is the one to ask.", ""));
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_with(
            Vec::new(),
            vec![(Q364_ECHO, 1)],
            QuestStatus::Created,
            BTreeMap::new(),
        ))
        .sound(SOUND_FINISH);
        return out.with_html(page(
            "Barbado",
            "The festival is saved. Take this score with my thanks.",
            "",
        ));
    }

    if let Some((loot, who)) = q364_owner(npc_id) {
        if !ctx.has(loot) {
            return MidQuestOutcome::html_only(page(who, "I am missing nothing now.", ""));
        }
        let next_items = ctx.get_int("items").saturating_add(1).to_string();
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_with(
            vec![(loot, 1)],
            Vec::new(),
            QuestStatus::Started,
            vars_with(ctx, &[("items", &next_items)]),
        ))
        .sound(SOUND_ITEMGET);
        return out.with_html(page(
            who,
            "That is mine. Thank you for bringing it back.",
            "",
        ));
    }

    if npc_id == Q364_SWAN {
        if cond == 1 {
            return MidQuestOutcome::html_only(page(
                "Swan",
                "I know where the goods went.",
                &link(364, "keys", "Ask for the keys."),
            ));
        }
        if cond == 3 {
            return MidQuestOutcome::html_only(page(
                "Swan",
                "Barbado will want to hear about this.",
                "",
            ));
        }
        let recovered = ctx.get_int("items");
        if recovered > 0 {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_with(
                Vec::new(),
                if recovered == 2 {
                    vec![(ADENA_ITEM_ID, ctx.scaled_adena(Q364_BOTH_RECOVERED_ADENA))]
                } else {
                    Vec::new()
                },
                QuestStatus::Started,
                vars_with(ctx, &[("cond", "3")]),
            ))
            .sound(SOUND_MIDDLE);
            return out.with_html(page(
                "Swan",
                if recovered == 2 {
                    "Everything is back where it belongs. Take this for your trouble."
                } else {
                    "Not everything, but better than nothing. Tell Barbado."
                },
                "",
            ));
        }
        if ctx.has(Q364_CLOTH_KEY) || ctx.has(Q364_BEER_KEY) {
            return MidQuestOutcome::html_only(page(
                "Swan",
                "You still have a key. The chests are waiting.",
                "",
            ));
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_with(
            Vec::new(),
            Vec::new(),
            QuestStatus::Created,
            BTreeMap::new(),
        ))
        .sound(SOUND_GIVEUP);
        return out.with_html(page(
            "Swan",
            "Both chests are shut for good and we have nothing. That is that.",
            "",
        ));
    }

    let Some(chest) = q364_chest_by_npc(npc_id) else {
        return MidQuestOutcome::none();
    };
    if cond != 2 || !ctx.has(chest.key) {
        return MidQuestOutcome::html_only(page(chest.who, "The chest is locked.", ""));
    }
    MidQuestOutcome::html_only(page(
        chest.who,
        "Your key fits this chest.",
        &link(364, chest.event, "Open it."),
    ))
}

// =========================================================================
// Q378: Magnificent Feast
// =========================================================================

const Q378_RANSPO: i32 = 7594;

const Q378_WINE_15: i32 = 5956;
const Q378_WINE_30: i32 = 5957;
const Q378_WINE_60: i32 = 5958;
const Q378_MUSICAL_SCORE: i32 = 4421;
const Q378_SALAD_RECIPE: i32 = 1455;
const Q378_SAUCE_RECIPE: i32 = 1456;
const Q378_STEAK_RECIPE: i32 = 1457;
const Q378_RITRON_DESSERT: i32 = 5959;
const Q378_MIN_LEVEL: i32 = 20;

const Q378_META: MidQuestMeta = MidQuestMeta {
    id: 378,
    name: "Magnificent Feast",
    npcs: &[Q378_RANSPO],
    start_npcs: &[Q378_RANSPO],
    kill_npcs: &[],
    quest_items: &[],
    quest_spawns: &[],
    has_on_kill: false,
    has_on_abort: false,
    needs_adena_rate: true,
    needs_nearby_talk_npc: false,
    needs_active_npc_talk: false,
    needs_owned_spawns: false,
    needs_pk_and_sin_eater: false,
    needs_active_quest_count: false,
};

struct Q378Choice {
    event: &'static str,
    item: i32,
    score: i32,
    label: &'static str,
}

const Q378_WINES: &[Q378Choice] = &[
    Q378Choice {
        event: "wine15",
        item: Q378_WINE_15,
        score: 1,
        label: "15 Year Old Wine",
    },
    Q378Choice {
        event: "wine30",
        item: Q378_WINE_30,
        score: 2,
        label: "30 Year Old Wine",
    },
    Q378Choice {
        event: "wine60",
        item: Q378_WINE_60,
        score: 4,
        label: "60 Year Old Wine",
    },
];

const Q378_RECIPES: &[Q378Choice] = &[
    Q378Choice {
        event: "salad",
        item: Q378_SALAD_RECIPE,
        score: 8,
        label: "Jonas's Salad Recipe",
    },
    Q378Choice {
        event: "sauce",
        item: Q378_SAUCE_RECIPE,
        score: 16,
        label: "Jonas's Sauce Recipe",
    },
    Q378Choice {
        event: "steak",
        item: Q378_STEAK_RECIPE,
        score: 32,
        label: "Jonas's Steak Recipe",
    },
];

fn q378_reward(score: i32) -> Option<(i32, i64, i64)> {
    match score {
        9 => Some((847, 1, 5700)),
        10 => Some((846, 2, 0)),
        12 => Some((909, 1, 25400)),
        17 => Some((846, 2, 1200)),
        18 => Some((879, 1, 6900)),
        20 => Some((890, 2, 8500)),
        33 => Some((879, 1, 8100)),
        34 => Some((910, 1, 0)),
        36 => Some((848, 1, 2200)),
        _ => None,
    }
}

fn q378_menu(ctx: &MidQuestContext, choices: &[Q378Choice]) -> Option<String> {
    let links: Vec<String> = choices
        .iter()
        .filter(|c| ctx.has(c.item))
        .map(|c| link(378, c.event, c.label))
        .collect();
    if links.is_empty() {
        None
    } else {
        Some(links.join("<br>"))
    }
}

fn q378_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    if event == "start" {
        if ctx.is_started() || ctx.is_completed() || ctx.level < Q378_MIN_LEVEL {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_with(
            Vec::new(),
            Vec::new(),
            QuestStatus::Started,
            vars_with(ctx, &[("cond", "1"), ("score", "0")]),
        ))
        .sound(SOUND_ACCEPT);
        return out.with_html(page("Ranspo", "Bring me a wine worthy of the banquet.", ""));
    }

    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let cond = ctx.cond();

    if let Some(wine) = Q378_WINES.iter().find(|w| w.event == event) {
        if cond != 1 || !ctx.has(wine.item) {
            return MidQuestOutcome::none();
        }
        let score_str = wine.score.to_string();
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_with(
            vec![(wine.item, 1)],
            Vec::new(),
            QuestStatus::Started,
            vars_with(ctx, &[("cond", "2"), ("score", &score_str)]),
        ))
        .sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Ranspo",
            "Now I need the music. Bring me the Theme of the Feast.",
            "",
        ));
    }

    if event == "score" {
        if cond != 2 || !ctx.has(Q378_MUSICAL_SCORE) {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_with(
            vec![(Q378_MUSICAL_SCORE, 1)],
            Vec::new(),
            QuestStatus::Started,
            vars_with(ctx, &[("cond", "3")]),
        ))
        .sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Ranspo",
            "Last, the food. Bring me one of Jonas's recipes.",
            "",
        ));
    }

    if let Some(recipe) = Q378_RECIPES.iter().find(|r| r.event == event) {
        if cond != 3 || !ctx.has(recipe.item) {
            return MidQuestOutcome::none();
        }
        let next_score = ctx.get_int("score").saturating_add(recipe.score).to_string();
        let mut out = MidQuestOutcome::none();
        out.apply_step(step_with(
            vec![(recipe.item, 1)],
            Vec::new(),
            QuestStatus::Started,
            vars_with(ctx, &[("cond", "4"), ("score", &next_score)]),
        ))
        .sound(SOUND_MIDDLE);
        return out.with_html(page(
            "Ranspo",
            "The menu is settled. Bring me Ritron's Dessert Recipe and we can begin.",
            "",
        ));
    }

    MidQuestOutcome::none()
}

fn q378_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != Q378_RANSPO {
        return MidQuestOutcome::none();
    }
    if ctx.is_completed() {
        return MidQuestOutcome::html_only(page("Ranspo", "The banquet is long over.", ""));
    }
    if !ctx.is_started() {
        if ctx.level < Q378_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Ranspo",
                &format!("I need an adventurer of level {Q378_MIN_LEVEL} or above."),
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Ranspo",
            "I am preparing a banquet and I am short of everything.",
            &link(378, "start", "Offer to help."),
        ));
    }

    let cond = ctx.cond();

    if cond == 1 {
        return match q378_menu(ctx, Q378_WINES) {
            Some(action) => {
                MidQuestOutcome::html_only(page("Ranspo", "Which wine shall we pour?", &action))
            }
            None => MidQuestOutcome::html_only(page(
                "Ranspo",
                "Bring me a wine worthy of the banquet.",
                "",
            )),
        };
    }
    if cond == 2 {
        if !ctx.has(Q378_MUSICAL_SCORE) {
            return MidQuestOutcome::html_only(page(
                "Ranspo",
                "I still need the Theme of the Feast.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Ranspo",
            "You have the score.",
            &link(378, "score", "Hand over the musical score."),
        ));
    }
    if cond == 3 {
        return match q378_menu(ctx, Q378_RECIPES) {
            Some(action) => {
                MidQuestOutcome::html_only(page("Ranspo", "What shall we serve?", &action))
            }
            None => MidQuestOutcome::html_only(page(
                "Ranspo",
                "I still need one of Jonas's recipes.",
                "",
            )),
        };
    }

    let Some((item, amount, money)) = q378_reward(ctx.get_int("score")) else {
        return MidQuestOutcome::html_only(page(
            "Ranspo",
            "I still need Ritron's Dessert Recipe before the banquet can begin.",
            "",
        ));
    };
    if !ctx.has(Q378_RITRON_DESSERT) {
        return MidQuestOutcome::html_only(page(
            "Ranspo",
            "I still need Ritron's Dessert Recipe before the banquet can begin.",
            "",
        ));
    }
    let mut gives = vec![(item, amount)];
    if money > 0 {
        gives.push((ADENA_ITEM_ID, ctx.scaled_adena(money)));
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_with(
        vec![(Q378_RITRON_DESSERT, 1)],
        gives,
        QuestStatus::Created,
        BTreeMap::new(),
    ))
    .sound(SOUND_FINISH);
    out.with_html(page(
        "Ranspo",
        "The banquet was magnificent. This is your share of the praise.",
        "",
    ))
}
