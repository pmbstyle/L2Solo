//! Pure-safe Rust engine for C4 endgame, clan-hall, Seven Signs, and repeatable key quests:
//! `Q20`, `Q171`, `Q299`, `Q504`, `Q505`, `Q507`, `Q603`, `Q604`, `Q625`, `Q628`, `Q631`.
//!
//! Reference: public Chronicle 4 quest catalogs (https://l2hub.info/c4/quests).

use std::collections::BTreeMap;

use crate::declarative::QuestStatus;
use crate::mid_quest::{
    link, page, rng_int, MidEventNpcs, MidQuestContext, MidQuestMeta, MidQuestOutcome, MidStepSpec,
    ADENA_ITEM_ID, SOUND_ACCEPT, SOUND_FINISH, SOUND_ITEMGET, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[20, 171, 299, 504, 505, 507, 603, 604, 625, 628, 631];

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

fn with_var(ctx: &MidQuestContext, key: &str, value: &str) -> BTreeMap<String, String> {
    let mut vars = ctx.variables.clone();
    vars.insert(key.to_owned(), value.to_owned());
    vars
}

fn accept_quest(title: &str, text: &str, gives: Vec<(i32, i64)>) -> MidQuestOutcome {
    let mut vars = BTreeMap::new();
    vars.insert("cond".to_owned(), "1".to_owned());
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(Vec::new(), gives, QuestStatus::Started, vars))
        .sound(SOUND_ACCEPT);
    out.with_html(page(title, text, ""))
}

fn finish_quest(
    status: QuestStatus,
    title: &str,
    text: &str,
    takes: Vec<(i32, i64)>,
    gives: Vec<(i32, i64)>,
) -> MidQuestOutcome {
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(takes, gives, status, BTreeMap::new()))
        .sound(SOUND_FINISH);
    out.with_html(page(title, text, ""))
}

fn give_capped_drop(
    ctx: &MidQuestContext,
    item_id: i32,
    current: i64,
    cap: i64,
    next_cond: Option<&str>,
) -> MidQuestOutcome {
    if current >= cap {
        return MidQuestOutcome::none();
    }
    let reached = current + 1 >= cap;
    let vars = if reached {
        if let Some(c) = next_cond {
            with_var(ctx, "cond", c)
        } else {
            ctx.variables.clone()
        }
    } else {
        ctx.variables.clone()
    };
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(item_id, 1)],
        QuestStatus::Started,
        vars,
    ))
    .sound(if reached { SOUND_MIDDLE } else { SOUND_ITEMGET });
    out
}

fn maybe_take(ctx: &MidQuestContext, item_id: i32, amount: i64) -> Option<(i32, i64)> {
    (ctx.count(item_id) >= amount).then_some((item_id, amount))
}

// =========================================================================
// Q20: Bring Up With Love (Beast Herder Tunatun, 8537)
// =========================================================================

const Q20_START_NPCS: &[i32] = &[8537];
const Q20_NPCS: &[i32] = &[8537];
// Uses the 3 currently spawned Beast Farm templates (1451, 1470, 1489);
// full spice growth-stage taming variants are not yet present in data/Npcs/.
const Q20_KILL_NPCS: &[i32] = &[1451, 1470, 1489];
const Q20_MIN_LEVEL: i32 = 65;
const Q20_JEWEL_OF_INNOCENCE: i32 = 7185;
const Q20_QUEST_ITEMS: &[i32] = &[Q20_JEWEL_OF_INNOCENCE];
const Q20_REWARD_ADENA: i64 = 68_500;

fn q20_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != 8537 {
        return MidQuestOutcome::none();
    }
    if ctx.is_completed() {
        return MidQuestOutcome::html_only(page(
            "Beast Herder Tunatun",
            "You have already completed this quest.",
            "",
        ));
    }
    if !ctx.is_started() {
        if ctx.level < Q20_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Beast Herder Tunatun",
                "Only adventurers of level 65 or higher can handle these young beasts.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Beast Herder Tunatun",
            "Would you help raise the young beasts on the pasture? A tame beast may entrust you with a Jewel of Innocence.",
            &link(20, "start", "Accept Bring Up With Love"),
        ));
    }
    if ctx.has(Q20_JEWEL_OF_INNOCENCE) {
        return MidQuestOutcome::html_only(page(
            "Beast Herder Tunatun",
            "You brought back a Jewel of Innocence! Hand it over for your reward.",
            &link(20, "finish", "Deliver the Jewel of Innocence"),
        ));
    }
    MidQuestOutcome::html_only(page(
        "Beast Herder Tunatun",
        "Buy Golden Spice or Crystal Spice from the Feed Sellers and raise young Alpen beasts until one tames cleanly and yields a Jewel of Innocence.",
        &format!(
            "{}<br>{}",
            link(20, "explain", "How do I raise a beast?"),
            link(20, "quit", "Quit this quest")
        ),
    ))
}

fn q20_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    if ctx.active_npc_talk_id != 8537 {
        return MidQuestOutcome::none();
    }
    match event {
        "start" if ctx.status == QuestStatus::Created && ctx.level >= Q20_MIN_LEVEL => {
            accept_quest(
                "Beast Herder Tunatun",
                "Buy spice from the nearby Feed Sellers and feed the young beasts with patience. Return once you hold a Jewel of Innocence.",
                Vec::new(),
            )
        }
        "explain" if ctx.is_started() => MidQuestOutcome::html_only(page(
            "Beast Herder Tunatun",
            "A young beast grows through stages as you feed it spice. Gentle beasts become loyal companions and may gift you a Jewel of Innocence.",
            "",
        )),
        "finish" if ctx.is_started() && ctx.has(Q20_JEWEL_OF_INNOCENCE) => finish_quest(
            QuestStatus::Completed,
            "Beast Herder Tunatun",
            "Well raised! Please accept this adena for your care.",
            vec![(Q20_JEWEL_OF_INNOCENCE, 1)],
            vec![(ADENA_ITEM_ID, ctx.scaled_adena(Q20_REWARD_ADENA))],
        ),
        "quit" if ctx.is_started() => {
            let mut out = MidQuestOutcome::none();
            out.abandon(Q20_QUEST_ITEMS);
            out.sound(SOUND_FINISH);
            out.with_html(page(
                "Beast Herder Tunatun",
                "Let me know if you change your mind about tending the pasture.",
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q20_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.has(Q20_JEWEL_OF_INNOCENCE) || !Q20_KILL_NPCS.contains(&npc_id) {
        return MidQuestOutcome::none();
    }
    if rng() < 0.35 {
        give_capped_drop(ctx, Q20_JEWEL_OF_INNOCENCE, 0, 1, Some("2"))
    } else {
        MidQuestOutcome::none()
    }
}

// =========================================================================
// Q171: Acts of Evil (Guard Alvah, 7381)
// =========================================================================

const Q171_START_NPCS: &[i32] = &[7381];
const Q171_NPCS: &[i32] = &[7381, 7207, 7420, 7425, 7437, 7617];
const Q171_KILL_NPCS: &[i32] = &[496, 497, 498, 499, 62, 64, 438, 66];
const Q171_MIN_LEVEL: i32 = 27;
const Q171_BLADE_MOLD: i32 = 4239;
const Q171_TYRAS_BILL: i32 = 4240;
const Q171_REPORT_1: i32 = 4241;
const Q171_REPORT_2: i32 = 4242;
const Q171_REPORT_3: i32 = 4243;
const Q171_REPORT_4: i32 = 4244;
const Q171_TRADE_CONTRACT: i32 = 4245;
const Q171_ATTACK_DIRECTIVES: i32 = 4246;
const Q171_SILVER_SCALE_CERT: i32 = 4247;
const Q171_ROLENTOS_BOX: i32 = 4248;
const Q171_CAPTAINS_HEAD: i32 = 4249;
const Q171_QUEST_ITEMS: &[i32] = &[
    Q171_BLADE_MOLD,
    Q171_TYRAS_BILL,
    Q171_REPORT_1,
    Q171_REPORT_2,
    Q171_REPORT_3,
    Q171_REPORT_4,
    Q171_TRADE_CONTRACT,
    Q171_ATTACK_DIRECTIVES,
    Q171_SILVER_SCALE_CERT,
    Q171_ROLENTOS_BOX,
    Q171_CAPTAINS_HEAD,
];
const Q171_MOLD_CAP: i64 = 20;
const Q171_HEAD_CAP: i64 = 30;
const Q171_BURAI_ADENA: i64 = 8_000;
const Q171_FINAL_ADENA: i64 = 90_000;

fn q171_has_all_reports(ctx: &MidQuestContext) -> bool {
    ctx.has(Q171_REPORT_1)
        && ctx.has(Q171_REPORT_2)
        && ctx.has(Q171_REPORT_3)
        && ctx.has(Q171_REPORT_4)
}

fn q171_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if ctx.is_completed() && npc_id == 7381 {
        return MidQuestOutcome::html_only(page(
            "Guard Alvah",
            "You have already completed this investigation.",
            "",
        ));
    }
    if !ctx.is_started() {
        if npc_id != 7381 {
            return MidQuestOutcome::none();
        }
        if ctx.level < Q171_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Guard Alvah",
                "This threat is too dangerous for someone below level 27.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Guard Alvah",
            "Turek Orcs raided a supply wagon bound for Gludin. Will you investigate their plot?",
            &link(171, "start", "Accept Acts of Evil"),
        ));
    }
    let cond = ctx.cond();
    match (npc_id, cond) {
        (7381, 1..=4) => MidQuestOutcome::html_only(page(
            "Guard Alvah",
            "Check with Trader Arodin regarding the raided wagon and stolen blade molds.",
            "",
        )),
        (7381, 5) => MidQuestOutcome::html_only(page(
            "Guard Alvah",
            "So the Turek Orcs stole blade molds for someone else. A patrol went missing in the Ruins of Agony—find their reports.",
            &link(171, "alvah_reports", "Investigate the Ruins of Agony"),
        )),
        (7381, 6) if q171_has_all_reports(ctx) => MidQuestOutcome::html_only(page(
            "Guard Alvah",
            "Those four reports implicate Ol Mahum Generals at the Abandoned Camp. Recover their orders and trade contract.",
            &link(171, "alvah_contract", "Hand over the Ranger's Reports"),
        )),
        (7381, 6) => MidQuestOutcome::html_only(page(
            "Guard Alvah",
            "Hunt Tumran Bugbears and Tumran Bugbear Warriors in the Ruins of Agony for all four Ranger's Reports.",
            "",
        )),
        (7381, 7) if ctx.has(Q171_TRADE_CONTRACT) && ctx.has(Q171_ATTACK_DIRECTIVES) => {
            MidQuestOutcome::html_only(page(
                "Guard Alvah",
                "A weapons deal is underway! Speak with Neti in Gludin to trace the Dwarven trader involved.",
                &link(171, "alvah_neti", "Hand over the contract and directives"),
            ))
        }
        (7381, 7) => MidQuestOutcome::html_only(page(
            "Guard Alvah",
            "Hunt Ol Mahum Generals for the Weapons Trade Contract and Attack Directives.",
            "",
        )),
        (7381, 8..=12) => MidQuestOutcome::html_only(page(
            "Guard Alvah",
            "Follow Neti's lead to Rolento and Turek Chief Burai, then report back to me.",
            "",
        )),
        (7381, 13) => MidQuestOutcome::html_only(page(
            "Guard Alvah",
            "With the Ol Mahum raiders crushed, Gludin is safe once more. Take this reward for your service.",
            &link(171, "finish", "Claim reward"),
        )),
        (7207, 1) => MidQuestOutcome::html_only(page(
            "Trader Arodin",
            "The Turek Orcs made off with 20 Blade Molds. Recover them from Turek Orc camps and deliver them to Trader Tyra.",
            &link(171, "arodin_accept", "Recover the 20 Blade Molds"),
        )),
        (7207, 2..=3) => MidQuestOutcome::html_only(page(
            "Trader Arodin",
            "Bring all 20 Blade Molds directly to Trader Tyra near the Altar of Rites.",
            "",
        )),
        (7207, 4) if ctx.has(Q171_TYRAS_BILL) => MidQuestOutcome::html_only(page(
            "Trader Arodin",
            "Thank you for bringing Tyra's Bill. Report what you found to Guard Alvah.",
            &link(171, "arodin_bill", "Deliver Tyra's Bill"),
        )),
        (7420, 3) if ctx.count(Q171_BLADE_MOLD) >= Q171_MOLD_CAP => MidQuestOutcome::html_only(page(
            "Trader Tyra",
            "All 20 Blade Molds arrived intact. Take this bill back to Trader Arodin.",
            &link(171, "tyra_deliver", "Hand over the 20 Blade Molds"),
        )),
        (7420, 2) => MidQuestOutcome::html_only(page(
            "Trader Tyra",
            "I am still waiting on all 20 Blade Molds from the Turek Orcs.",
            "",
        )),
        (7425, 8) => MidQuestOutcome::html_only(page(
            "Neti",
            "Show this Certificate of the Silver Scale Guild to Trader Rolento so he knows you represent the town's inquiry.",
            &link(171, "neti_cert", "Take the Silver Scale Guild certificate"),
        )),
        (7437, 9) if ctx.has(Q171_SILVER_SCALE_CERT) => MidQuestOutcome::html_only(page(
            "Trader Rolento",
            "The Ol Mahums cheated the Turek Orcs too! Bring this cargo box to Turek Chief Burai.",
            &link(171, "rolento_box", "Take Rolento's Cargobox"),
        )),
        (7617, 10) if ctx.has(Q171_ROLENTOS_BOX) => MidQuestOutcome::html_only(page(
            "Turek Chief Burai",
            "So the Ol Mahum captains betrayed us. Bring me 30 Ol Mahum Captain's Heads and I will pay you.",
            &link(171, "burai_heads", "Agree to hunt 30 Ol Mahum Captains"),
        )),
        (7617, 11) => MidQuestOutcome::html_only(page(
            "Turek Chief Burai",
            "I need 30 Ol Mahum Captain's Heads before I pay you.",
            "",
        )),
        (7617, 12) if ctx.count(Q171_CAPTAINS_HEAD) >= Q171_HEAD_CAP => MidQuestOutcome::html_only(page(
            "Turek Chief Burai",
            "Thirty heads—our debts are settled. Tell Guard Alvah the threat is broken.",
            &link(171, "burai_reward", "Hand over the 30 heads"),
        )),
        (7207, _) => MidQuestOutcome::html_only(page(
            "Trader Arodin",
            "Follow Guard Alvah's instructions regarding the raided wagon.",
            "",
        )),
        (7420, _) => MidQuestOutcome::html_only(page(
            "Trader Tyra",
            "I am only expecting the 20 Blade Molds once Trader Arodin sends you.",
            "",
        )),
        (7425, _) => MidQuestOutcome::html_only(page(
            "Neti",
            "Guard Alvah will let you know when my guild's certificate is needed.",
            "",
        )),
        (7437, _) => MidQuestOutcome::html_only(page(
            "Trader Rolento",
            "Bring Neti's certificate if you need to discuss the weapon shipment.",
            "",
        )),
        (7617, _) => MidQuestOutcome::html_only(page(
            "Turek Chief Burai",
            "Speak to me only with Rolento's cargo box or all 30 Ol Mahum Captain's Heads.",
            "",
        )),
        _ => MidQuestOutcome::none(),
    }
}

fn q171_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let npc = ctx.active_npc_talk_id;
    let cond = ctx.cond();
    match (event, npc) {
        ("start", 7381) if ctx.status == QuestStatus::Created && ctx.level >= Q171_MIN_LEVEL => {
            accept_quest(
                "Guard Alvah",
                "Speak with Trader Arodin in Gludin Village to begin tracing the stolen shipment.",
                Vec::new(),
            )
        }
        ("arodin_accept", 7207) if ctx.is_started() && cond == 1 => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                Vec::new(),
                QuestStatus::Started,
                with_var(ctx, "cond", "2"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Trader Arodin",
                "Hunt Turek Orc Footmen, Suppliers, Skirmishers, and Archers for 20 Blade Molds.",
                "",
            ))
        }
        ("tyra_deliver", 7420)
            if ctx.is_started() && cond == 3 && ctx.count(Q171_BLADE_MOLD) >= Q171_MOLD_CAP =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q171_BLADE_MOLD, Q171_MOLD_CAP)],
                vec![(Q171_TYRAS_BILL, 1)],
                QuestStatus::Started,
                with_var(ctx, "cond", "4"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Trader Tyra",
                "Return Tyra's Bill to Trader Arodin in Gludin Village.",
                "",
            ))
        }
        ("arodin_bill", 7207) if ctx.is_started() && cond == 4 && ctx.has(Q171_TYRAS_BILL) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q171_TYRAS_BILL, 1)],
                Vec::new(),
                QuestStatus::Started,
                with_var(ctx, "cond", "5"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Trader Arodin",
                "Thank you. Guard Alvah awaits your report.",
                "",
            ))
        }
        ("alvah_reports", 7381) if ctx.is_started() && cond == 5 => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                Vec::new(),
                QuestStatus::Started,
                with_var(ctx, "cond", "6"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Guard Alvah",
                "Recover all four parts of the Ranger's Report from Tumran Bugbears and Warriors in the Ruins of Agony.",
                "",
            ))
        }
        ("alvah_contract", 7381) if ctx.is_started() && cond == 6 && q171_has_all_reports(ctx) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![
                    (Q171_REPORT_1, 1),
                    (Q171_REPORT_2, 1),
                    (Q171_REPORT_3, 1),
                    (Q171_REPORT_4, 1),
                ],
                Vec::new(),
                QuestStatus::Started,
                with_var(ctx, "cond", "7"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Guard Alvah",
                "Hunt Ol Mahum Generals to seize the Weapons Trade Contract and Attack Directives.",
                "",
            ))
        }
        ("alvah_neti", 7381)
            if ctx.is_started()
                && cond == 7
                && ctx.has(Q171_TRADE_CONTRACT)
                && ctx.has(Q171_ATTACK_DIRECTIVES) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q171_TRADE_CONTRACT, 1), (Q171_ATTACK_DIRECTIVES, 1)],
                Vec::new(),
                QuestStatus::Started,
                with_var(ctx, "cond", "8"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Guard Alvah",
                "Go speak with Neti in Gludin Village.",
                "",
            ))
        }
        ("neti_cert", 7425) if ctx.is_started() && cond == 8 => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                vec![(Q171_SILVER_SCALE_CERT, 1)],
                QuestStatus::Started,
                with_var(ctx, "cond", "9"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Neti",
                "Bring the Certificate of the Silver Scale Guild to Trader Rolento.",
                "",
            ))
        }
        ("rolento_box", 7437)
            if ctx.is_started() && cond == 9 && ctx.has(Q171_SILVER_SCALE_CERT) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q171_SILVER_SCALE_CERT, 1)],
                vec![(Q171_ROLENTOS_BOX, 1)],
                QuestStatus::Started,
                with_var(ctx, "cond", "10"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Trader Rolento",
                "Deliver this cargo box to Turek Chief Burai.",
                "",
            ))
        }
        ("burai_heads", 7617) if ctx.is_started() && cond == 10 && ctx.has(Q171_ROLENTOS_BOX) => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q171_ROLENTOS_BOX, 1)],
                Vec::new(),
                QuestStatus::Started,
                with_var(ctx, "cond", "11"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Turek Chief Burai",
                "Slay Ol Mahum Captains and bring back 30 of their heads.",
                "",
            ))
        }
        ("burai_reward", 7617)
            if ctx.is_started() && cond == 12 && ctx.count(Q171_CAPTAINS_HEAD) >= Q171_HEAD_CAP =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q171_CAPTAINS_HEAD, Q171_HEAD_CAP)],
                vec![(ADENA_ITEM_ID, ctx.scaled_adena(Q171_BURAI_ADENA))],
                QuestStatus::Started,
                with_var(ctx, "cond", "13"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Turek Chief Burai",
                "Take this payment and return to Guard Alvah in Gludin Village.",
                "",
            ))
        }
        ("finish", 7381) if ctx.is_started() && cond == 13 => finish_quest(
            QuestStatus::Completed,
            "Guard Alvah",
            "Gludin owes you a great debt. Accept this reward.",
            Vec::new(),
            vec![(ADENA_ITEM_ID, ctx.scaled_adena(Q171_FINAL_ADENA))],
        ),
        _ => MidQuestOutcome::none(),
    }
}

fn q171_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    match (ctx.cond(), npc_id) {
        (2, 496 | 497 | 498 | 499) => {
            if rng() < 0.50 {
                give_capped_drop(
                    ctx,
                    Q171_BLADE_MOLD,
                    ctx.count(Q171_BLADE_MOLD),
                    Q171_MOLD_CAP,
                    Some("3"),
                )
            } else {
                MidQuestOutcome::none()
            }
        }
        (6, 62 | 64) => {
            let next_item = if !ctx.has(Q171_REPORT_1) {
                Some(Q171_REPORT_1)
            } else if !ctx.has(Q171_REPORT_2) {
                Some(Q171_REPORT_2)
            } else if !ctx.has(Q171_REPORT_3) {
                Some(Q171_REPORT_3)
            } else if !ctx.has(Q171_REPORT_4) {
                Some(Q171_REPORT_4)
            } else {
                None
            };
            let Some(item_id) = next_item else {
                return MidQuestOutcome::none();
            };
            if rng() < 0.35 {
                let all_four = (item_id == Q171_REPORT_1 || ctx.has(Q171_REPORT_1))
                    && (item_id == Q171_REPORT_2 || ctx.has(Q171_REPORT_2))
                    && (item_id == Q171_REPORT_3 || ctx.has(Q171_REPORT_3))
                    && (item_id == Q171_REPORT_4 || ctx.has(Q171_REPORT_4));
                let mut out = MidQuestOutcome::none();
                out.apply_step(step_spec(
                    Vec::new(),
                    vec![(item_id, 1)],
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ))
                .sound(if all_four { SOUND_MIDDLE } else { SOUND_ITEMGET });
                out
            } else {
                MidQuestOutcome::none()
            }
        }
        (7, 438) => {
            let missing_contract = !ctx.has(Q171_TRADE_CONTRACT);
            let missing_directives = !ctx.has(Q171_ATTACK_DIRECTIVES);
            if !missing_contract && !missing_directives {
                return MidQuestOutcome::none();
            }
            if rng() < 0.45 {
                let (item_id, both_done) = if missing_contract {
                    (Q171_TRADE_CONTRACT, !missing_directives)
                } else {
                    (Q171_ATTACK_DIRECTIVES, true)
                };
                let mut out = MidQuestOutcome::none();
                out.apply_step(step_spec(
                    Vec::new(),
                    vec![(item_id, 1)],
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ))
                .sound(if both_done { SOUND_MIDDLE } else { SOUND_ITEMGET });
                out
            } else {
                MidQuestOutcome::none()
            }
        }
        (11, 66) => {
            if rng() < 0.50 {
                give_capped_drop(
                    ctx,
                    Q171_CAPTAINS_HEAD,
                    ctx.count(Q171_CAPTAINS_HEAD),
                    Q171_HEAD_CAP,
                    Some("12"),
                )
            } else {
                MidQuestOutcome::none()
            }
        }
        _ => MidQuestOutcome::none(),
    }
}

// =========================================================================
// Q299: Gather Ingredients for Pie (Emily, 7620)
// =========================================================================

const Q299_START_NPCS: &[i32] = &[7620];
const Q299_NPCS: &[i32] = &[7620, 7063, 7466];
const Q299_KILL_NPCS: &[i32] = &[934, 935];
const Q299_MIN_LEVEL: i32 = 34;
const Q299_HONEY_POUCH: i32 = 7138;
const Q299_AVELLAN_SPICE: i32 = 7137;
const Q299_FRUIT_BASKET: i32 = 7136;
const Q299_QUEST_ITEMS: &[i32] = &[Q299_HONEY_POUCH, Q299_AVELLAN_SPICE, Q299_FRUIT_BASKET];
const Q299_HONEY_CAP: i64 = 100;
const Q299_ADENA_REWARD: i64 = 25_000;

fn q299_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !ctx.is_started() {
        if npc_id != 7620 {
            return MidQuestOutcome::none();
        }
        if ctx.level < Q299_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Emily",
                "Those wasps near the Beehive are fierce—come back when you reach level 34.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Emily",
            "I want to bake a honey fruit pie for my son Guard Bright. Could you gather 100 Honey Pouches from the wasps?",
            &link(299, "start", "Accept Gather Ingredients for Pie"),
        ));
    }
    let cond = ctx.cond();
    match (npc_id, cond) {
        (7620, 1) => MidQuestOutcome::html_only(page(
            "Emily",
            "Hunt Wasp Workers and Wasp Leaders at the Beehive for 100 Honey Pouches.",
            "",
        )),
        (7620, 2) if ctx.count(Q299_HONEY_POUCH) >= Q299_HONEY_CAP => MidQuestOutcome::html_only(page(
            "Emily",
            "Lovely! Now fetch some Avellan Spice from Trader Lara in the Dion Magic Shop.",
            &link(299, "turnin_honey", "Hand over the 100 Honey Pouches"),
        )),
        (7620, 3) => MidQuestOutcome::html_only(page(
            "Emily",
            "Please pick up Avellan Spice from Trader Lara.",
            "",
        )),
        (7620, 4) if ctx.has(Q299_AVELLAN_SPICE) => MidQuestOutcome::html_only(page(
            "Emily",
            "Wonderful spice! Now ask my son Guard Bright for the Fruit Basket.",
            &link(299, "turnin_spice", "Hand over the Avellan Spice"),
        )),
        (7620, 5) => MidQuestOutcome::html_only(page(
            "Emily",
            "Ask Guard Bright for the Fruit Basket.",
            "",
        )),
        (7620, 6) if ctx.has(Q299_FRUIT_BASKET) => MidQuestOutcome::html_only(page(
            "Emily",
            "Everything is ready for the pie! Please accept my thanks and a small gift.",
            &link(299, "finish", "Deliver the Fruit Basket"),
        )),
        (7063, 3) => MidQuestOutcome::html_only(page(
            "Trader Lara",
            "Emily sent you for Avellan Spice? Here you go.",
            &link(299, "get_spice", "Take Avellan Spice"),
        )),
        (7466, 5) => MidQuestOutcome::html_only(page(
            "Guard Bright",
            "Here is the Fruit Basket for my mother's pie.",
            &link(299, "get_fruit", "Take Fruit Basket"),
        )),
        (7620, _) => MidQuestOutcome::html_only(page(
            "Emily",
            "Please bring the requested pie ingredient when you have it.",
            "",
        )),
        (7063, _) => MidQuestOutcome::html_only(page(
            "Trader Lara",
            "Emily will send you here once she has the honey.",
            "",
        )),
        (7466, _) => MidQuestOutcome::html_only(page(
            "Guard Bright",
            "Talk to my mother Emily first to see what she needs for her pie.",
            "",
        )),
        _ => MidQuestOutcome::none(),
    }
}

fn q299_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    let npc = ctx.active_npc_talk_id;
    let cond = ctx.cond();
    match (event, npc) {
        ("start", 7620) if !ctx.is_started() && ctx.level >= Q299_MIN_LEVEL => accept_quest(
            "Emily",
            "Bring back 100 Honey Pouches from Wasp Workers and Wasp Leaders.",
            Vec::new(),
        ),
        ("turnin_honey", 7620)
            if ctx.is_started() && cond == 2 && ctx.count(Q299_HONEY_POUCH) >= Q299_HONEY_CAP =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q299_HONEY_POUCH, Q299_HONEY_CAP)],
                Vec::new(),
                QuestStatus::Started,
                with_var(ctx, "cond", "3"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Emily",
                "Now visit Trader Lara in Dion for the Avellan Spice.",
                "",
            ))
        }
        ("get_spice", 7063) if ctx.is_started() && cond == 3 => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                vec![(Q299_AVELLAN_SPICE, 1)],
                QuestStatus::Started,
                with_var(ctx, "cond", "4"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Trader Lara",
                "Deliver this Avellan Spice to Emily.",
                "",
            ))
        }
        ("turnin_spice", 7620)
            if ctx.is_started() && cond == 4 && ctx.has(Q299_AVELLAN_SPICE) =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q299_AVELLAN_SPICE, 1)],
                Vec::new(),
                QuestStatus::Started,
                with_var(ctx, "cond", "5"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Emily",
                "Ask Guard Bright for the Fruit Basket.",
                "",
            ))
        }
        ("get_fruit", 7466) if ctx.is_started() && cond == 5 => {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                Vec::new(),
                vec![(Q299_FRUIT_BASKET, 1)],
                QuestStatus::Started,
                with_var(ctx, "cond", "6"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Guard Bright",
                "Please bring this Fruit Basket straight to Emily.",
                "",
            ))
        }
        ("finish", 7620) if ctx.is_started() && cond == 6 && ctx.has(Q299_FRUIT_BASKET) => {
            let roll = rng_int(5, rng());
            let (gives, label) = match roll {
                0 => (vec![(ADENA_ITEM_ID, ctx.scaled_adena(Q299_ADENA_REWARD))], "adena"),
                1 => (vec![(1865, 50)], "50 Varnish"),
                2 => (vec![(1870, 50)], "50 Coal"),
                3 => (vec![(1869, 50)], "50 Iron Ore"),
                _ => (vec![(1871, 50)], "50 Charcoal"),
            };
            finish_quest(
                QuestStatus::Created,
                "Emily",
                &format!("Thank you so much! Here is {label} for your trouble."),
                vec![(Q299_FRUIT_BASKET, 1)],
                gives,
            )
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q299_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 1 {
        return MidQuestOutcome::none();
    }
    let chance = match npc_id {
        934 => 0.50,
        935 => 0.70,
        _ => return MidQuestOutcome::none(),
    };
    if rng() < chance {
        give_capped_drop(
            ctx,
            Q299_HONEY_POUCH,
            ctx.count(Q299_HONEY_POUCH),
            Q299_HONEY_CAP,
            Some("2"),
        )
    } else {
        MidQuestOutcome::none()
    }
}

// =========================================================================
// Q504: Competition for the Bandit Stronghold (Messenger, 12561)
// =========================================================================

const Q504_START_NPCS: &[i32] = &[12561];
const Q504_NPCS: &[i32] = &[12561];
const Q504_KILL_NPCS: &[i32] = &[570, 571, 572, 573, 574];
const Q504_TARLK_AMULET: i32 = 4332;
const Q504_CONTEST_CERT: i32 = 4333;
const Q504_TROPHY_OF_ALLIANCE: i32 = 5009;
const Q504_QUEST_ITEMS: &[i32] = &[Q504_CONTEST_CERT, Q504_TARLK_AMULET];
const Q504_AMULET_CAP: i64 = 30;

fn q504_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != 12561 {
        return MidQuestOutcome::none();
    }
    if !ctx.is_started() {
        if ctx.has(Q504_TROPHY_OF_ALLIANCE) {
            return MidQuestOutcome::html_only(page(
                "Messenger",
                "You already hold a Trophy of Alliance for the Bandit Stronghold competition.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Messenger",
            "Only leaders of level 4 or higher clans may compete for the Bandit Stronghold. Gather 30 Tarlk Amulets to earn a Trophy of Alliance.",
            &link(504, "start", "Accept Competition for the Bandit Stronghold"),
        ));
    }
    if ctx.count(Q504_TARLK_AMULET) >= Q504_AMULET_CAP {
        return MidQuestOutcome::html_only(page(
            "Messenger",
            "You have collected all 30 Tarlk Amulets. Exchange them for the Trophy of Alliance.",
            &format!(
                "{}<br>{}",
                link(504, "finish", "Receive Trophy of Alliance"),
                link(504, "quit", "Withdraw from competition")
            ),
        ));
    }
    MidQuestOutcome::html_only(page(
        "Messenger",
        &format!(
            "Hunt Tarlk Bugbears and Tarlk Basilisks until you hold 30 Tarlk Amulets ({}/30).",
            ctx.count(Q504_TARLK_AMULET)
        ),
        &link(504, "quit", "Withdraw from competition"),
    ))
}

fn q504_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    if ctx.active_npc_talk_id != 12561 {
        return MidQuestOutcome::none();
    }
    match event {
        "start" if !ctx.is_started() && !ctx.has(Q504_TROPHY_OF_ALLIANCE) => accept_quest(
            "Messenger",
            "Take this Contest Certificate and collect 30 Tarlk Amulets from Tarlk Bugbears and Tarlk Basilisks.",
            vec![(Q504_CONTEST_CERT, 1)],
        ),
        "finish" if ctx.is_started() && ctx.count(Q504_TARLK_AMULET) >= Q504_AMULET_CAP => {
            let mut takes = vec![(Q504_TARLK_AMULET, Q504_AMULET_CAP)];
            if let Some(cert) = maybe_take(ctx, Q504_CONTEST_CERT, 1) {
                takes.push(cert);
            }
            finish_quest(
                QuestStatus::Created,
                "Messenger",
                "Here is your Trophy of Alliance. Present it to register your clan for the Bandit Stronghold battle.",
                takes,
                vec![(Q504_TROPHY_OF_ALLIANCE, 1)],
            )
        }
        "quit" if ctx.is_started() => {
            let mut out = MidQuestOutcome::none();
            out.abandon(Q504_QUEST_ITEMS);
            out.sound(SOUND_FINISH);
            out.with_html(page(
                "Messenger",
                "You have withdrawn from the Bandit Stronghold contest.",
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q504_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let chance = match npc_id {
        570 => 0.50,
        571 => 0.55,
        572 => 0.65,
        573 => 0.60,
        574 => 0.70,
        _ => return MidQuestOutcome::none(),
    };
    if rng() < chance {
        give_capped_drop(
            ctx,
            Q504_TARLK_AMULET,
            ctx.count(Q504_TARLK_AMULET),
            Q504_AMULET_CAP,
            Some("2"),
        )
    } else {
        MidQuestOutcome::none()
    }
}

// =========================================================================
// Q505: Blood Offering (Seven Signs Festival Guides, 8127..=8131, 8137..=8141)
// =========================================================================

const Q505_START_NPCS: &[i32] = &[8127, 8128, 8129, 8130, 8131, 8137, 8138, 8139, 8140, 8141];
const Q505_NPCS: &[i32] = &[8127, 8128, 8129, 8130, 8131, 8137, 8138, 8139, 8140, 8141];
const Q505_KILL_NPCS: &[i32] = &[];
const Q505_BLOOD_OFFERING: i32 = 5901;
// Blood Offerings (5901) belong to the live Seven Signs Festival accounting; never wipe them on quest abort/quit.
const Q505_QUEST_ITEMS: &[i32] = &[];

fn q505_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !Q505_NPCS.contains(&npc_id) {
        return MidQuestOutcome::none();
    }
    if !ctx.is_started() {
        return MidQuestOutcome::html_only(page(
            "Festival Guide",
            "During the Festival of Darkness, parties collect Blood Offerings over an 18-minute trial to advance their cabal's score.",
            &link(505, "start", "Register for Blood Offering"),
        ));
    }
    let offerings = ctx.count(Q505_BLOOD_OFFERING);
    let action = if offerings > 0 {
        format!(
            "{}<br>{}",
            link(505, "finish", "Submit Blood Offerings for Festival Score"),
            link(505, "quit", "Withdraw from Blood Offering")
        )
    } else {
        link(505, "quit", "Withdraw from Blood Offering")
    };
    MidQuestOutcome::html_only(page(
        "Festival Guide",
        &format!("You currently carry {offerings} Blood Offering(s). Submit them through the Festival Guide to credit your party's score."),
        &action,
    ))
}

fn q505_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    if !Q505_NPCS.contains(&ctx.active_npc_talk_id) {
        return MidQuestOutcome::none();
    }
    match event {
        "start" if !ctx.is_started() => accept_quest(
            "Festival Guide",
            "Blood Offerings dropped during the Festival of Darkness accumulate with the party leader. Submit them through the Festival Guide before the round ends.",
            Vec::new(),
        ),
        "finish" if ctx.is_started() => MidQuestOutcome::html_only(page(
            "Festival Guide",
            "Submit Blood Offerings through the Festival Guide so your party's score and prizes are credited properly.",
            r#"<a action="bypass -h seven-signs festival submit-score">Submit Blood Offerings</a>"#,
        )),
        "quit" if ctx.is_started() => {
            let mut out = MidQuestOutcome::none();
            out.abandon(Q505_QUEST_ITEMS);
            out.sound(SOUND_FINISH);
            out.with_html(page(
                "Festival Guide",
                "You stepped down from the Blood Offering record. Any Blood Offerings you hold remain untouched.",
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

// =========================================================================
// Q507: Return from the Oracle (Seven Signs Festival Guides, 8127..=8131, 8137..=8141)
// =========================================================================

const Q507_START_NPCS: &[i32] = &[8127, 8128, 8129, 8130, 8131, 8137, 8138, 8139, 8140, 8141];
const Q507_NPCS: &[i32] = &[8127, 8128, 8129, 8130, 8131, 8137, 8138, 8139, 8140, 8141];
const Q507_KILL_NPCS: &[i32] = &[];
const Q507_FALLBACK_VILLAGE: (i32, i32, i32) = (-80_826, 149_775, -3_043);

fn q507_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !Q507_NPCS.contains(&npc_id) {
        return MidQuestOutcome::none();
    }
    if ctx.is_started() || ctx.get_int("oracle_return_set") != 0 {
        return MidQuestOutcome::html_only(page(
            "Festival Guide",
            "I can return you to the village from which our priest sent you.",
            &link(507, "return_village", "Return to village"),
        ));
    }
    MidQuestOutcome::html_only(page(
        "Festival Guide",
        "Our priest did not record an entry passage for you, so I cannot send you back to the village.",
        "",
    ))
}

fn q507_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    if !Q507_NPCS.contains(&ctx.active_npc_talk_id) {
        return MidQuestOutcome::none();
    }
    if event != "return_village" {
        return MidQuestOutcome::none();
    }
    if !ctx.is_started() && ctx.get_int("oracle_return_set") == 0 {
        return MidQuestOutcome::html_only(page(
            "Festival Guide",
            "Our priest did not record an entry passage for you.",
            "",
        ));
    }
    let rx = ctx.get_int("oracle_return_x");
    let ry = ctx.get_int("oracle_return_y");
    let rz = ctx.get_int("oracle_return_z");
    let (x, y, z) = if ctx.get_int("oracle_return_set") != 0 && (rx != 0 || ry != 0 || rz != 0) {
        (rx, ry, rz)
    } else {
        Q507_FALLBACK_VILLAGE
    };
    let mut out = MidQuestOutcome::none();
    // Execute teleport BEFORE clearing Q507 so a failed teleport preserves the return point.
    out.teleport(x, y, z)
        .apply_step(step_spec(
            Vec::new(),
            Vec::new(),
            QuestStatus::Created,
            BTreeMap::new(),
        ));
    out.with_html(page(
        "Festival Guide",
        "Safe travels back to your village.",
        "",
    ))
}

// =========================================================================
// Q603: Daimon the White-Eyed - Part 1 (Eye of Argos, 8683)
// =========================================================================

const Q603_START_NPCS: &[i32] = &[8683];
const Q603_NPCS: &[i32] = &[8683, 8548, 8549, 8550, 8551, 8552];
const Q603_KILL_NPCS: &[i32] = &[1297, 1299, 1304];
const Q603_MIN_LEVEL: i32 = 73;
const Q603_EVIL_SPIRIT: i32 = 7190;
const Q603_BROKEN_CRYSTAL: i32 = 7191;
const Q603_UNFINISHED_CRYSTAL: i32 = 7192;
const Q603_QUEST_ITEMS: &[i32] = &[Q603_EVIL_SPIRIT, Q603_BROKEN_CRYSTAL];
const Q603_SPIRIT_CAP: i64 = 200;
const Q603_TABLET_COUNT: i64 = 5;

fn q603_tablet_index(npc_id: i32) -> Option<i32> {
    match npc_id {
        8548 => Some(1),
        8549 => Some(2),
        8550 => Some(3),
        8551 => Some(4),
        8552 => Some(5),
        _ => None,
    }
}

fn q603_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !ctx.is_started() {
        if npc_id != 8683 {
            return MidQuestOutcome::none();
        }
        if ctx.level < Q603_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Eye of Argos",
                "Only warriors of level 73 or higher may challenge Daimon the White-Eyed.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Eye of Argos",
            "Read the five ancient tablets scattered across the Wall of Argos and recover the fragments needed to forge a summoning crystal.",
            &link(603, "start", "Accept Daimon the White-Eyed - Part 1"),
        ));
    }
    let cond = ctx.cond();
    if npc_id == 8683 {
        return match cond {
            1..=5 => MidQuestOutcome::html_only(page(
                "Eye of Argos",
                &format!("Inspect all five ancient tablets to gather Broken Crystals ({cond}/5 next)."),
                "",
            )),
            6 if ctx.count(Q603_BROKEN_CRYSTAL) >= Q603_TABLET_COUNT => MidQuestOutcome::html_only(page(
                "Eye of Argos",
                "You brought all 5 Broken Crystals. Now gather 200 Evil Spirits of Darkness from the enslaved beasts of Argos.",
                &link(603, "turnin_crystals", "Hand over the 5 Broken Crystals"),
            )),
            7 => MidQuestOutcome::html_only(page(
                "Eye of Argos",
                &format!(
                    "Collect 200 Evil Spirits of Darkness from Canyon Bandersnatch, Buffalo, and Grendel Slaves ({}/200).",
                    ctx.count(Q603_EVIL_SPIRIT)
                ),
                "",
            )),
            8 if ctx.count(Q603_EVIL_SPIRIT) >= Q603_SPIRIT_CAP => MidQuestOutcome::html_only(page(
                "Eye of Argos",
                "The crystal absorbs the dark spirits at last. Take this Unfinished Summon Crystal.",
                &link(603, "finish", "Claim the Unfinished Summon Crystal"),
            )),
            _ => MidQuestOutcome::none(),
        };
    }
    if let Some(idx) = q603_tablet_index(npc_id) {
        if cond == idx {
            return MidQuestOutcome::html_only(page(
                "Ancient Tablet",
                "A fragment of crystal rests within the weathered inscription.",
                &link(603, &format!("tablet_{idx}"), "Take the Broken Crystal"),
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Ancient Tablet",
            "The ancient runes shimmer faintly, but hold nothing more for you right now.",
            "",
        ));
    }
    MidQuestOutcome::none()
}

fn q603_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    let npc = ctx.active_npc_talk_id;
    let cond = ctx.cond();
    match (event, npc) {
        ("start", 8683) if !ctx.is_started() && ctx.level >= Q603_MIN_LEVEL => accept_quest(
            "Eye of Argos",
            "Seek out the five ancient tablets in order across the Wall of Argos.",
            Vec::new(),
        ),
        ("turnin_crystals", 8683)
            if ctx.is_started()
                && cond == 6
                && ctx.count(Q603_BROKEN_CRYSTAL) >= Q603_TABLET_COUNT =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q603_BROKEN_CRYSTAL, Q603_TABLET_COUNT)],
                Vec::new(),
                QuestStatus::Started,
                with_var(ctx, "cond", "7"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Eye of Argos",
                "Hunt Canyon Bandersnatch Slaves, Buffalo Slaves, and Grendel Slaves for 200 Evil Spirits of Darkness.",
                "",
            ))
        }
        ("finish", 8683)
            if ctx.is_started() && cond == 8 && ctx.count(Q603_EVIL_SPIRIT) >= Q603_SPIRIT_CAP =>
        {
            finish_quest(
                QuestStatus::Created,
                "Eye of Argos",
                "Take this Unfinished Summon Crystal. Bring it back when you are ready to face Daimon the White-Eyed.",
                vec![(Q603_EVIL_SPIRIT, Q603_SPIRIT_CAP)],
                vec![(Q603_UNFINISHED_CRYSTAL, 1)],
            )
        }
        _ => {
            if let Some(idx) = q603_tablet_index(npc) {
                if event == format!("tablet_{idx}") && ctx.is_started() && cond == idx {
                    let next = (idx + 1).to_string();
                    let mut out = MidQuestOutcome::none();
                    out.apply_step(step_spec(
                        Vec::new(),
                        vec![(Q603_BROKEN_CRYSTAL, 1)],
                        QuestStatus::Started,
                        with_var(ctx, "cond", &next),
                    ))
                    .sound(SOUND_MIDDLE);
                    return out.with_html(page(
                        "Ancient Tablet",
                        "You recover a Broken Crystal from the inscription.",
                        "",
                    ));
                }
            }
            MidQuestOutcome::none()
        }
    }
}

fn q603_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 7 {
        return MidQuestOutcome::none();
    }
    if !Q603_KILL_NPCS.contains(&npc_id) {
        return MidQuestOutcome::none();
    }
    if rng() < 0.75 {
        give_capped_drop(
            ctx,
            Q603_EVIL_SPIRIT,
            ctx.count(Q603_EVIL_SPIRIT),
            Q603_SPIRIT_CAP,
            Some("8"),
        )
    } else {
        MidQuestOutcome::none()
    }
}

// =========================================================================
// Q604: Daimon the White-Eyed - Part 2 (Eye of Argos, 8683)
// =========================================================================

const Q604_START_NPCS: &[i32] = &[8683];
const Q604_NPCS: &[i32] = &[8683, 8541];
const Q604_KILL_NPCS: &[i32] = &[10290];
const Q604_QUEST_SPAWNS: &[i32] = &[10290];
const Q604_MIN_LEVEL: i32 = 73;
const Q604_UNFINISHED_CRYSTAL: i32 = 7192;
const Q604_SUMMON_CRYSTAL: i32 = 7193;
const Q604_ESSENCE_OF_DAIMON: i32 = 7194;
const Q604_QUEST_ITEMS: &[i32] = &[Q604_SUMMON_CRYSTAL, Q604_ESSENCE_OF_DAIMON];

fn q604_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !ctx.is_started() {
        if npc_id != 8683 {
            return MidQuestOutcome::none();
        }
        if ctx.level < Q604_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Eye of Argos",
                "Only warriors of level 73 or higher may confront Daimon the White-Eyed.",
                "",
            ));
        }
        if !ctx.has(Q604_UNFINISHED_CRYSTAL) {
            return MidQuestOutcome::html_only(page(
                "Eye of Argos",
                "You need an Unfinished Summon Crystal from Part 1 before challenging Daimon.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Eye of Argos",
            "The Summon Crystal is ready. Gather a strong raid force and place it upon Daimon's Altar.",
            &link(604, "start", "Accept Daimon the White-Eyed - Part 2"),
        ));
    }
    let cond = ctx.cond();
    match (npc_id, cond) {
        (8683, 1..=2) => MidQuestOutcome::html_only(page(
            "Eye of Argos",
            "Use the Summon Crystal at Daimon's Altar, defeat Daimon the White-Eyed, and bring back his essence.",
            &link(604, "quit", "Quit this quest"),
        )),
        (8683, 3) if ctx.has(Q604_ESSENCE_OF_DAIMON) => MidQuestOutcome::html_only(page(
            "Eye of Argos",
            "Daimon's grip weakens at last! Present the Essence of Daimon to claim your Greater Dyes.",
            &link(604, "finish", "Deliver the Essence of Daimon"),
        )),
        (8683, 3) => MidQuestOutcome::html_only(page(
            "Eye of Argos",
            "You do not hold the Essence of Daimon.",
            &link(604, "quit", "Quit this quest"),
        )),
        (8541, 1) if ctx.has(Q604_SUMMON_CRYSTAL) && !ctx.has_owned_spawn(10290) => {
            MidQuestOutcome::html_only(page(
                "Daimon's Altar",
                "The altar hums in anticipation of the Summon Crystal.",
                &format!(
                    "{}<br>{}",
                    link(604, "summon_daimon", "Place the Summon Crystal on the altar"),
                    link(604, "quit", "Quit this quest")
                ),
            ))
        }
        (8541, 2) if !ctx.has_owned_spawn(10290) => MidQuestOutcome::html_only(page(
            "Daimon's Altar",
            "Daimon vanished before you could claim his essence. Abandon this attempt and bring a new Summon Crystal to try again.",
            &link(604, "quit", "Quit this quest"),
        )),
        (8541, _) => MidQuestOutcome::html_only(page(
            "Daimon's Altar",
            "Daimon the White-Eyed is already summoned or requires a fresh Summon Crystal.",
            &link(604, "quit", "Quit this quest"),
        )),
        _ => MidQuestOutcome::none(),
    }
}

fn q604_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    let npc = ctx.active_npc_talk_id;
    let cond = ctx.cond();
    match (event, npc) {
        ("start", 8683)
            if !ctx.is_started()
                && ctx.level >= Q604_MIN_LEVEL
                && ctx.has(Q604_UNFINISHED_CRYSTAL) =>
        {
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_owned(), "1".to_owned());
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q604_UNFINISHED_CRYSTAL, 1)],
                vec![(Q604_SUMMON_CRYSTAL, 1)],
                QuestStatus::Started,
                vars,
            ))
            .sound(SOUND_ACCEPT);
            out.with_html(page(
                "Eye of Argos",
                "Bring the Summon Crystal to Daimon's Altar to call forth Daimon the White-Eyed.",
                "",
            ))
        }
        ("summon_daimon", 8541)
            if ctx.is_started()
                && cond == 1
                && ctx.has(Q604_SUMMON_CRYSTAL)
                && !ctx.has_owned_spawn(10290) =>
        {
            let mut out = MidQuestOutcome::none();
            // Spawn BEFORE consuming the crystal; execute_outcome_with_status despawns it if ApplyStep fails.
            out.spawn_at_npc(10290, 1_200_000)
                .apply_step(step_spec(
                    vec![(Q604_SUMMON_CRYSTAL, 1)],
                    Vec::new(),
                    QuestStatus::Started,
                    with_var(ctx, "cond", "2"),
                ))
                .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Daimon's Altar",
                "Daimon the White-Eyed answers the call of the crystal!",
                "",
            ))
        }
        ("quit", 8683 | 8541) if ctx.is_started() => {
            let mut out = MidQuestOutcome::none();
            out.abandon(Q604_QUEST_ITEMS);
            out.sound(SOUND_FINISH);
            out.with_html(page(
                "Eye of Argos",
                "You abandoned the challenge against Daimon the White-Eyed.",
                "",
            ))
        }
        ("finish", 8683)
            if ctx.is_started() && cond == 3 && ctx.has(Q604_ESSENCE_OF_DAIMON) =>
        {
            let gives = match rng_int(6, rng()) {
                0 => vec![(4595, 5)],
                1 => vec![(4596, 5)],
                2 => vec![(4597, 5)],
                3 => vec![(4598, 5)],
                4 => vec![(4599, 5)],
                _ => vec![(4600, 5)],
            };
            finish_quest(
                QuestStatus::Created,
                "Eye of Argos",
                "Accept these 5 Greater Dyes in honor of your triumph over Daimon.",
                vec![(Q604_ESSENCE_OF_DAIMON, 1)],
                gives,
            )
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q604_on_kill(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 2 || npc_id != 10290 {
        return MidQuestOutcome::none();
    }
    if ctx.has(Q604_ESSENCE_OF_DAIMON) {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(Q604_ESSENCE_OF_DAIMON, 1)],
        QuestStatus::Started,
        with_var(ctx, "cond", "3"),
    ))
    .sound(SOUND_MIDDLE);
    out
}

// =========================================================================
// Q625: The Finest Ingredients - Part 2 (Chef Jeremy, 8521)
// =========================================================================

const Q625_START_NPCS: &[i32] = &[8521];
const Q625_NPCS: &[i32] = &[8521, 8542];
const Q625_KILL_NPCS: &[i32] = &[10296];
const Q625_QUEST_SPAWNS: &[i32] = &[10296];
const Q625_MIN_LEVEL: i32 = 73;
const Q625_SOY_SAUCE: i32 = 7205;
const Q625_FOOD_FOR_BUMBALUMP: i32 = 7209;
const Q625_SPECIAL_YETI_MEAT: i32 = 7210;
const Q625_QUEST_ITEMS: &[i32] = &[Q625_FOOD_FOR_BUMBALUMP, Q625_SPECIAL_YETI_MEAT];

fn q625_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !ctx.is_started() {
        if npc_id != 8521 {
            return MidQuestOutcome::none();
        }
        if ctx.level < Q625_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Chef Jeremy",
                "Only cooks tough enough to reach level 73 should try luring Bumbalump.",
                "",
            ));
        }
        if !ctx.has(Q625_SOY_SAUCE) {
            return MidQuestOutcome::html_only(page(
                "Chef Jeremy",
                "Bring me a Soy Sauce Jar from The Finest Ingredients - Part 1 first.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Chef Jeremy",
            "With that Soy Sauce Jar, I can prepare bait for Icicle Emperor Bumbalump at the Yeti's Table.",
            &link(625, "start", "Accept The Finest Ingredients - Part 2"),
        ));
    }
    let cond = ctx.cond();
    match (npc_id, cond) {
        (8521, 1..=2) => MidQuestOutcome::html_only(page(
            "Chef Jeremy",
            "Place the bait on the Yeti's Table, defeat Icicle Emperor Bumbalump, and bring back Special Yeti Meat.",
            &link(625, "quit", "Quit this quest"),
        )),
        (8521, 3) if ctx.has(Q625_SPECIAL_YETI_MEAT) => MidQuestOutcome::html_only(page(
            "Chef Jeremy",
            "Prime Special Yeti Meat! Hand it over and take these Greater Dyes.",
            &link(625, "finish", "Deliver the Special Yeti Meat"),
        )),
        (8521, 3) => MidQuestOutcome::html_only(page(
            "Chef Jeremy",
            "You do not hold the Special Yeti Meat.",
            &link(625, "quit", "Quit this quest"),
        )),
        (8542, 1) if ctx.has(Q625_FOOD_FOR_BUMBALUMP) && !ctx.has_owned_spawn(10296) => {
            MidQuestOutcome::html_only(page(
                "Yeti's Table",
                "A carved stone table dusted with frost—just the place to lure Bumbalump.",
                &format!(
                    "{}<br>{}",
                    link(625, "place_food", "Place Food for Bumbalump"),
                    link(625, "quit", "Quit this quest")
                ),
            ))
        }
        (8542, 2) if !ctx.has_owned_spawn(10296) => MidQuestOutcome::html_only(page(
            "Yeti's Table",
            "Bumbalump vanished before you could claim his meat. Abandon this attempt and bring fresh bait to try again.",
            &link(625, "quit", "Quit this quest"),
        )),
        (8542, _) => MidQuestOutcome::html_only(page(
            "Yeti's Table",
            "Bumbalump is already summoned or requires Food for Bumbalump from Chef Jeremy.",
            &link(625, "quit", "Quit this quest"),
        )),
        _ => MidQuestOutcome::none(),
    }
}

fn q625_on_event(
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    let npc = ctx.active_npc_talk_id;
    let cond = ctx.cond();
    match (event, npc) {
        ("start", 8521)
            if !ctx.is_started() && ctx.level >= Q625_MIN_LEVEL && ctx.has(Q625_SOY_SAUCE) =>
        {
            let mut vars = BTreeMap::new();
            vars.insert("cond".to_owned(), "1".to_owned());
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q625_SOY_SAUCE, 1)],
                vec![(Q625_FOOD_FOR_BUMBALUMP, 1)],
                QuestStatus::Started,
                vars,
            ))
            .sound(SOUND_ACCEPT);
            out.with_html(page(
                "Chef Jeremy",
                "Bring this Food for Bumbalump to the Yeti's Table.",
                "",
            ))
        }
        ("place_food", 8542)
            if ctx.is_started()
                && cond == 1
                && ctx.has(Q625_FOOD_FOR_BUMBALUMP)
                && !ctx.has_owned_spawn(10296) =>
        {
            let mut out = MidQuestOutcome::none();
            // Spawn BEFORE consuming bait; execute_outcome_with_status despawns it if ApplyStep fails.
            out.spawn_at_npc(10296, 1_200_000)
                .apply_step(step_spec(
                    vec![(Q625_FOOD_FOR_BUMBALUMP, 1)],
                    Vec::new(),
                    QuestStatus::Started,
                    with_var(ctx, "cond", "2"),
                ))
                .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Yeti's Table",
                "Heavy footsteps echo across the ice—Bumbalump is coming!",
                "",
            ))
        }
        ("quit", 8521 | 8542) if ctx.is_started() => {
            let mut out = MidQuestOutcome::none();
            out.abandon(Q625_QUEST_ITEMS);
            out.sound(SOUND_FINISH);
            out.with_html(page(
                "Chef Jeremy",
                "You abandoned the hunt for Bumbalump.",
                "",
            ))
        }
        ("finish", 8521)
            if ctx.is_started() && cond == 3 && ctx.has(Q625_SPECIAL_YETI_MEAT) =>
        {
            let gives = match rng_int(6, rng()) {
                0 => vec![(4589, 5)],
                1 => vec![(4590, 5)],
                2 => vec![(4591, 5)],
                3 => vec![(4592, 5)],
                4 => vec![(4593, 5)],
                _ => vec![(4594, 5)],
            };
            finish_quest(
                QuestStatus::Created,
                "Chef Jeremy",
                "That meat will make a feast for kings! Take these 5 Greater Dyes.",
                vec![(Q625_SPECIAL_YETI_MEAT, 1)],
                gives,
            )
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q625_on_kill(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 2 || npc_id != 10296 {
        return MidQuestOutcome::none();
    }
    if ctx.has(Q625_SPECIAL_YETI_MEAT) {
        return MidQuestOutcome::none();
    }
    let mut out = MidQuestOutcome::none();
    out.apply_step(step_spec(
        Vec::new(),
        vec![(Q625_SPECIAL_YETI_MEAT, 1)],
        QuestStatus::Started,
        with_var(ctx, "cond", "3"),
    ))
    .sound(SOUND_MIDDLE);
    out
}

// =========================================================================
// Q628: Hunt of the Golden Ram Mercenary Force (Mercenary Kahman, 8554)
// =========================================================================

const Q628_START_NPCS: &[i32] = &[8554];
const Q628_NPCS: &[i32] = &[8554];
const Q628_KILL_NPCS: &[i32] = &[1508, 1509, 1510, 1511, 1512, 1513, 1514, 1515, 1516, 1517];
const Q628_MIN_LEVEL: i32 = 66;
const Q628_BADGE_RECRUIT: i32 = 7246;
const Q628_BADGE_SOLDIER: i32 = 7247;
const Q628_SPLINTER_CHITIN: i32 = 7248;
const Q628_NEEDLE_CHITIN: i32 = 7249;
// Leaving or aborting Golden Ram forfeits both chitins and mercenary badges consistently.
const Q628_QUEST_ITEMS: &[i32] = &[
    Q628_SPLINTER_CHITIN,
    Q628_NEEDLE_CHITIN,
    Q628_BADGE_RECRUIT,
    Q628_BADGE_SOLDIER,
];
const Q628_CHITIN_CAP: i64 = 100;

fn q628_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != 8554 {
        return MidQuestOutcome::none();
    }
    if !ctx.is_started() {
        if ctx.level < Q628_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Mercenary Kahman",
                "Only fighters of level 66 or higher may join the Golden Ram Mercenary Force.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Mercenary Kahman",
            "Prove your worth against the Splinter and Needle Stakatos in the Swamp of Screams to earn our mercenary badge.",
            &link(628, "start", "Accept Hunt of the Golden Ram"),
        ));
    }
    let cond = ctx.cond();
    match cond {
        1 if ctx.count(Q628_SPLINTER_CHITIN) >= Q628_CHITIN_CAP => MidQuestOutcome::html_only(page(
            "Mercenary Kahman",
            "One hundred Splinter Stakato Chitins! Ready for your Recruit badge?",
            &format!(
                "{}<br>{}",
                link(628, "promote_recruit", "Earn Golden Ram Badge - Recruit"),
                link(628, "quit", "Leave the Golden Ram Force")
            ),
        )),
        1 => MidQuestOutcome::html_only(page(
            "Mercenary Kahman",
            &format!(
                "Gather 100 Splinter Stakato Chitins ({}/100).",
                ctx.count(Q628_SPLINTER_CHITIN)
            ),
            &link(628, "quit", "Leave the Golden Ram Force"),
        )),
        2 if ctx.count(Q628_SPLINTER_CHITIN) >= Q628_CHITIN_CAP
            && ctx.count(Q628_NEEDLE_CHITIN) >= Q628_CHITIN_CAP
            && ctx.has(Q628_BADGE_RECRUIT) =>
        {
            MidQuestOutcome::html_only(page(
                "Mercenary Kahman",
                "Both quotas are filled! Claim the Soldier badge of an elite Golden Ram mercenary.",
                &format!(
                    "{}<br>{}",
                    link(628, "promote_soldier", "Earn Golden Ram Badge - Soldier"),
                    link(628, "quit", "Leave the Golden Ram Force")
                ),
            ))
        }
        2 => MidQuestOutcome::html_only(page(
            "Mercenary Kahman",
            &format!(
                "Bring 100 Splinter ({}/100) and 100 Needle ({}/100) Stakato Chitins for promotion.",
                ctx.count(Q628_SPLINTER_CHITIN),
                ctx.count(Q628_NEEDLE_CHITIN)
            ),
            &link(628, "quit", "Leave the Golden Ram Force"),
        )),
        _ => MidQuestOutcome::html_only(page(
            "Mercenary Kahman",
            "You stand among the elite ranks of the Golden Ram Mercenary Force.",
            &link(628, "quit", "Leave the Golden Ram Force"),
        )),
    }
}

fn q628_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    if ctx.active_npc_talk_id != 8554 {
        return MidQuestOutcome::none();
    }
    let cond = ctx.cond();
    match event {
        "start" if !ctx.is_started() && ctx.level >= Q628_MIN_LEVEL => accept_quest(
            "Mercenary Kahman",
            "Collect 100 Splinter Stakato Chitins to earn your Recruit badge.",
            Vec::new(),
        ),
        "promote_recruit"
            if ctx.is_started()
                && cond == 1
                && ctx.count(Q628_SPLINTER_CHITIN) >= Q628_CHITIN_CAP =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![(Q628_SPLINTER_CHITIN, Q628_CHITIN_CAP)],
                vec![(Q628_BADGE_RECRUIT, 1)],
                QuestStatus::Started,
                with_var(ctx, "cond", "2"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Mercenary Kahman",
                "Welcome aboard, Recruit. Next, collect 100 Splinter and 100 Needle Stakato Chitins for the Soldier badge.",
                "",
            ))
        }
        "promote_soldier"
            if ctx.is_started()
                && cond == 2
                && ctx.has(Q628_BADGE_RECRUIT)
                && ctx.count(Q628_SPLINTER_CHITIN) >= Q628_CHITIN_CAP
                && ctx.count(Q628_NEEDLE_CHITIN) >= Q628_CHITIN_CAP =>
        {
            let mut out = MidQuestOutcome::none();
            out.apply_step(step_spec(
                vec![
                    (Q628_BADGE_RECRUIT, 1),
                    (Q628_SPLINTER_CHITIN, Q628_CHITIN_CAP),
                    (Q628_NEEDLE_CHITIN, Q628_CHITIN_CAP),
                ],
                vec![(Q628_BADGE_SOLDIER, 1)],
                QuestStatus::Started,
                with_var(ctx, "cond", "3"),
            ))
            .sound(SOUND_MIDDLE);
            out.with_html(page(
                "Mercenary Kahman",
                "You have earned the Golden Ram Badge - Soldier!",
                "",
            ))
        }
        "quit" if ctx.is_started() => {
            let mut out = MidQuestOutcome::none();
            out.abandon(Q628_QUEST_ITEMS);
            out.sound(SOUND_FINISH);
            out.with_html(page(
                "Mercenary Kahman",
                "You have been discharged from the Golden Ram Mercenary Force.",
                "",
            ))
        }
        _ => MidQuestOutcome::none(),
    }
}

fn q628_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() {
        return MidQuestOutcome::none();
    }
    let cond = ctx.cond();
    let (item_id, chance) = match npc_id {
        1508 => (Q628_SPLINTER_CHITIN, 0.50),
        1509 => (Q628_SPLINTER_CHITIN, 0.55),
        1510 => (Q628_SPLINTER_CHITIN, 0.60),
        1511 => (Q628_SPLINTER_CHITIN, 0.70),
        1512 => (Q628_SPLINTER_CHITIN, 0.80),
        1513 if cond == 2 => (Q628_NEEDLE_CHITIN, 0.55),
        1514 if cond == 2 => (Q628_NEEDLE_CHITIN, 0.60),
        1515 if cond == 2 => (Q628_NEEDLE_CHITIN, 0.65),
        1516 if cond == 2 => (Q628_NEEDLE_CHITIN, 0.75),
        1517 if cond == 2 => (Q628_NEEDLE_CHITIN, 0.85),
        _ => return MidQuestOutcome::none(),
    };
    if cond != 1 && cond != 2 {
        return MidQuestOutcome::none();
    }
    if rng() < chance {
        give_capped_drop(ctx, item_id, ctx.count(item_id), Q628_CHITIN_CAP, None)
    } else {
        MidQuestOutcome::none()
    }
}

// =========================================================================
// Q631: Delicious Top Choice Meat (Beast Herder Tunatun, 8537)
// =========================================================================
// Uses the 3 currently spawned Beast Farm templates (1451, 1470, 1489);
// the 24 fed growth-stage variants are not yet present in data/Npcs/.

const Q631_START_NPCS: &[i32] = &[8537];
const Q631_NPCS: &[i32] = &[8537];
const Q631_KILL_NPCS: &[i32] = &[
    1451, 1470, 1489,
    1460, 1461, 1462, 1463, 1464, 1465, 1466, 1467,
    1479, 1480, 1481, 1482, 1483, 1484, 1485, 1486,
    1498, 1499, 1500, 1501, 1502, 1503, 1504, 1505,
];
const Q631_MIN_LEVEL: i32 = 65;
const Q631_TOP_QUALITY_MEAT: i32 = 7546;
const Q631_QUEST_ITEMS: &[i32] = &[Q631_TOP_QUALITY_MEAT];
const Q631_MEAT_CAP: i64 = 120;

fn q631_on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    if npc_id != 8537 {
        return MidQuestOutcome::none();
    }
    if !ctx.is_started() {
        if ctx.level < Q631_MIN_LEVEL {
            return MidQuestOutcome::html_only(page(
                "Beast Herder Tunatun",
                "Only seasoned hunters of level 65 or higher may gather Top Quality Meat here.",
                "",
            ));
        }
        return MidQuestOutcome::html_only(page(
            "Beast Herder Tunatun",
            "Bring me 120 cuts of Top Quality Meat from Alpen Kookaburras, Buffalos, or Cougars and choose a crafting material bundle.",
            &link(631, "start", "Accept Delicious Top Choice Meat"),
        ));
    }
    if ctx.count(Q631_TOP_QUALITY_MEAT) >= Q631_MEAT_CAP {
        let actions = [
            link(631, "reward_mold_glue", "15 Mold Glue"),
            link(631, "reward_asofe", "15 Asofe"),
            link(631, "reward_thons", "15 Thons"),
            link(631, "reward_mold_lubricant", "10 Mold Lubricant"),
            link(631, "reward_enria", "10 Enria"),
            link(631, "reward_mold_hardener", "5 Mold Hardener"),
        ]
        .join("<br>");
        return MidQuestOutcome::html_only(page(
            "Beast Herder Tunatun",
            "Fine marbling! Choose your reward:",
            &actions,
        ));
    }
    MidQuestOutcome::html_only(page(
        "Beast Herder Tunatun",
        &format!(
            "Collect 120 Top Quality Meat ({}/120) from Alpen beasts.",
            ctx.count(Q631_TOP_QUALITY_MEAT)
        ),
        &link(631, "quit", "Quit this quest"),
    ))
}

fn q631_on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
    if ctx.active_npc_talk_id != 8537 {
        return MidQuestOutcome::none();
    }
    if event == "start" && !ctx.is_started() && ctx.level >= Q631_MIN_LEVEL {
        return accept_quest(
            "Beast Herder Tunatun",
            "Hunt Alpen Kookaburras, Buffalos, and Cougars for 120 Top Quality Meat.",
            Vec::new(),
        );
    }
    if event == "quit" && ctx.is_started() {
        let mut out = MidQuestOutcome::none();
        out.abandon(Q631_QUEST_ITEMS);
        out.sound(SOUND_FINISH);
        return out.with_html(page(
            "Beast Herder Tunatun",
            "Come back anytime you want to hunt for choice cuts.",
            "",
        ));
    }
    if !ctx.is_started() || ctx.count(Q631_TOP_QUALITY_MEAT) < Q631_MEAT_CAP {
        return MidQuestOutcome::none();
    }
    let (gives, label) = match event {
        "reward_mold_glue" => (vec![(4039, 15)], "15 Mold Glue"),
        "reward_asofe" => (vec![(4043, 15)], "15 Asofe"),
        "reward_thons" => (vec![(4044, 15)], "15 Thons"),
        "reward_mold_lubricant" => (vec![(4040, 10)], "10 Mold Lubricant"),
        "reward_enria" => (vec![(4042, 10)], "10 Enria"),
        "reward_mold_hardener" => (vec![(4041, 5)], "5 Mold Hardener"),
        _ => return MidQuestOutcome::none(),
    };
    finish_quest(
        QuestStatus::Created,
        "Beast Herder Tunatun",
        &format!("Pleasure doing business! Take {label}."),
        vec![(Q631_TOP_QUALITY_MEAT, Q631_MEAT_CAP)],
        gives,
    )
}

fn q631_on_kill(
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    if !ctx.is_started() || ctx.cond() != 1 || !Q631_KILL_NPCS.contains(&npc_id) {
        return MidQuestOutcome::none();
    }
    if rng() < 0.60 {
        give_capped_drop(
            ctx,
            Q631_TOP_QUALITY_MEAT,
            ctx.count(Q631_TOP_QUALITY_MEAT),
            Q631_MEAT_CAP,
            Some("2"),
        )
    } else {
        MidQuestOutcome::none()
    }
}

// =========================================================================
// Dispatch table
// =========================================================================

pub fn reward_items(id: i32) -> Vec<i32> {
    match id {
        299 => vec![ADENA_ITEM_ID, 1865, 1869, 1870, 1871],
        _ => Vec::new(),
    }
}

pub fn meta(id: i32) -> Option<MidQuestMeta> {
    match id {
        20 => Some(MidQuestMeta {
            id: 20,
            name: "Bring Up With Love",
            npcs: Q20_NPCS,
            start_npcs: Q20_START_NPCS,
            kill_npcs: Q20_KILL_NPCS,
            quest_items: Q20_QUEST_ITEMS,
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: true,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        171 => Some(MidQuestMeta {
            id: 171,
            name: "Acts of Evil",
            npcs: Q171_NPCS,
            start_npcs: Q171_START_NPCS,
            kill_npcs: Q171_KILL_NPCS,
            quest_items: Q171_QUEST_ITEMS,
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: true,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        299 => Some(MidQuestMeta {
            id: 299,
            name: "Gather Ingredients for Pie",
            npcs: Q299_NPCS,
            start_npcs: Q299_START_NPCS,
            kill_npcs: Q299_KILL_NPCS,
            quest_items: Q299_QUEST_ITEMS,
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: true,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        504 => Some(MidQuestMeta {
            id: 504,
            name: "Competition for the Bandit Stronghold",
            npcs: Q504_NPCS,
            start_npcs: Q504_START_NPCS,
            kill_npcs: Q504_KILL_NPCS,
            quest_items: Q504_QUEST_ITEMS,
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        505 => Some(MidQuestMeta {
            id: 505,
            name: "Blood Offering",
            npcs: Q505_NPCS,
            start_npcs: Q505_START_NPCS,
            kill_npcs: Q505_KILL_NPCS,
            quest_items: Q505_QUEST_ITEMS,
            quest_spawns: &[],
            has_on_kill: false,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        507 => Some(MidQuestMeta {
            id: 507,
            name: "Return from the Oracle",
            npcs: Q507_NPCS,
            start_npcs: Q507_START_NPCS,
            kill_npcs: Q507_KILL_NPCS,
            quest_items: &[],
            quest_spawns: &[],
            has_on_kill: false,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        603 => Some(MidQuestMeta {
            id: 603,
            name: "Daimon the White-Eyed - Part 1",
            npcs: Q603_NPCS,
            start_npcs: Q603_START_NPCS,
            kill_npcs: Q603_KILL_NPCS,
            quest_items: Q603_QUEST_ITEMS,
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        604 => Some(MidQuestMeta {
            id: 604,
            name: "Daimon the White-Eyed - Part 2",
            npcs: Q604_NPCS,
            start_npcs: Q604_START_NPCS,
            kill_npcs: Q604_KILL_NPCS,
            quest_items: Q604_QUEST_ITEMS,
            quest_spawns: Q604_QUEST_SPAWNS,
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: true,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        625 => Some(MidQuestMeta {
            id: 625,
            name: "The Finest Ingredients - Part 2",
            npcs: Q625_NPCS,
            start_npcs: Q625_START_NPCS,
            kill_npcs: Q625_KILL_NPCS,
            quest_items: Q625_QUEST_ITEMS,
            quest_spawns: Q625_QUEST_SPAWNS,
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: true,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        628 => Some(MidQuestMeta {
            id: 628,
            name: "Hunt of the Golden Ram Mercenary Force",
            npcs: Q628_NPCS,
            start_npcs: Q628_START_NPCS,
            kill_npcs: Q628_KILL_NPCS,
            quest_items: Q628_QUEST_ITEMS,
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: false,
            needs_nearby_talk_npc: false,
            needs_active_npc_talk: true,
            needs_owned_spawns: false,
            needs_pk_and_sin_eater: false,
            needs_active_quest_count: false,
        }),
        631 => Some(MidQuestMeta {
            id: 631,
            name: "Delicious Top Choice Meat",
            npcs: Q631_NPCS,
            start_npcs: Q631_START_NPCS,
            kill_npcs: Q631_KILL_NPCS,
            quest_items: Q631_QUEST_ITEMS,
            quest_spawns: &[],
            has_on_kill: true,
            has_on_abort: true,
            needs_adena_rate: false,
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
    match (id, event) {
        (20, "start" | "explain" | "finish" | "quit") => MidEventNpcs::One(8537),
        (171, "start" | "alvah_reports" | "alvah_contract" | "alvah_neti" | "finish") => {
            MidEventNpcs::One(7381)
        }
        (171, "arodin_accept" | "arodin_bill") => MidEventNpcs::One(7207),
        (171, "tyra_deliver") => MidEventNpcs::One(7420),
        (171, "neti_cert") => MidEventNpcs::One(7425),
        (171, "rolento_box") => MidEventNpcs::One(7437),
        (171, "burai_heads" | "burai_reward") => MidEventNpcs::One(7617),
        (299, "start" | "turnin_honey" | "turnin_spice" | "finish") => MidEventNpcs::One(7620),
        (299, "get_spice") => MidEventNpcs::One(7063),
        (299, "get_fruit") => MidEventNpcs::One(7466),
        (504, "start" | "finish" | "quit") => MidEventNpcs::One(12561),
        (505, "start" | "finish" | "quit") => MidEventNpcs::Many(Q505_NPCS),
        (507, "return_village") => MidEventNpcs::Many(Q507_NPCS),
        (603, "start" | "turnin_crystals" | "finish") => MidEventNpcs::One(8683),
        (603, "tablet_1") => MidEventNpcs::One(8548),
        (603, "tablet_2") => MidEventNpcs::One(8549),
        (603, "tablet_3") => MidEventNpcs::One(8550),
        (603, "tablet_4") => MidEventNpcs::One(8551),
        (603, "tablet_5") => MidEventNpcs::One(8552),
        (604, "start" | "finish") => MidEventNpcs::One(8683),
        (604, "summon_daimon") => MidEventNpcs::One(8541),
        (604, "quit") => MidEventNpcs::Many(Q604_NPCS),
        (625, "start" | "finish") => MidEventNpcs::One(8521),
        (625, "place_food") => MidEventNpcs::One(8542),
        (625, "quit") => MidEventNpcs::Many(Q625_NPCS),
        (628, "start" | "promote_recruit" | "promote_soldier" | "quit") => MidEventNpcs::One(8554),
        (
            631,
            "start"
            | "quit"
            | "reward_mold_glue"
            | "reward_asofe"
            | "reward_thons"
            | "reward_mold_lubricant"
            | "reward_enria"
            | "reward_mold_hardener",
        ) => MidEventNpcs::One(8537),
        _ => MidEventNpcs::None,
    }
}

pub fn can_talk(id: i32, ctx: &MidQuestContext) -> bool {
    match id {
        20 => ctx.is_started() || (ctx.status == QuestStatus::Created && ctx.level >= Q20_MIN_LEVEL),
        171 => {
            ctx.is_started() || (ctx.status == QuestStatus::Created && ctx.level >= Q171_MIN_LEVEL)
        }
        299 => ctx.is_started() || ctx.level >= Q299_MIN_LEVEL,
        504 => ctx.is_started() || ctx.status == QuestStatus::Created,
        505 => ctx.is_started() || ctx.has(Q505_BLOOD_OFFERING),
        507 => ctx.is_started() || ctx.get_int("oracle_return_set") != 0,
        603 => ctx.is_started() || ctx.level >= Q603_MIN_LEVEL,
        604 => {
            ctx.is_started()
                || (ctx.level >= Q604_MIN_LEVEL && ctx.has(Q604_UNFINISHED_CRYSTAL))
        }
        625 => ctx.is_started() || (ctx.level >= Q625_MIN_LEVEL && ctx.has(Q625_SOY_SAUCE)),
        628 => ctx.is_started() || ctx.level >= Q628_MIN_LEVEL,
        631 => ctx.is_started() || ctx.level >= Q631_MIN_LEVEL,
        _ => false,
    }
}

pub fn on_talk(id: i32, ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
    match id {
        20 => q20_on_talk(ctx, npc_id),
        171 => q171_on_talk(ctx, npc_id),
        299 => q299_on_talk(ctx, npc_id),
        504 => q504_on_talk(ctx, npc_id),
        505 => q505_on_talk(ctx, npc_id),
        507 => q507_on_talk(ctx, npc_id),
        603 => q603_on_talk(ctx, npc_id),
        604 => q604_on_talk(ctx, npc_id),
        625 => q625_on_talk(ctx, npc_id),
        628 => q628_on_talk(ctx, npc_id),
        631 => q631_on_talk(ctx, npc_id),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_event(
    id: i32,
    ctx: &MidQuestContext,
    event: &str,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    match id {
        20 => q20_on_event(ctx, event),
        171 => q171_on_event(ctx, event),
        299 => q299_on_event(ctx, event, rng),
        504 => q504_on_event(ctx, event),
        505 => q505_on_event(ctx, event),
        507 => q507_on_event(ctx, event),
        603 => q603_on_event(ctx, event),
        604 => q604_on_event(ctx, event, rng),
        625 => q625_on_event(ctx, event, rng),
        628 => q628_on_event(ctx, event),
        631 => q631_on_event(ctx, event),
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
        20 => q20_on_kill(ctx, npc_id, rng),
        171 => q171_on_kill(ctx, npc_id, rng),
        299 => q299_on_kill(ctx, npc_id, rng),
        504 => q504_on_kill(ctx, npc_id, rng),
        603 => q603_on_kill(ctx, npc_id, rng),
        604 => q604_on_kill(ctx, npc_id),
        625 => q625_on_kill(ctx, npc_id),
        628 => q628_on_kill(ctx, npc_id, rng),
        631 => q631_on_kill(ctx, npc_id, rng),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_abort(id: i32, _ctx: &MidQuestContext) -> MidQuestOutcome {
    let items = meta(id).map(|m| m.quest_items).unwrap_or(&[]);
    let mut out = MidQuestOutcome::none();
    out.abandon(items);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::mid_quest::MidQuestAction;

    fn ctx(level: i32, npc: i32) -> MidQuestContext {
        MidQuestContext {
            level,
            active_npc_talk_id: npc,
            quest_adena_rate: 1.0,
            ..Default::default()
        }
    }

    fn started(level: i32, npc: i32, cond: i32) -> MidQuestContext {
        let mut c = ctx(level, npc);
        c.status = QuestStatus::Started;
        c.variables.insert("cond".to_owned(), cond.to_string());
        c
    }

    fn zero_rng() -> impl FnMut() -> f64 {
        || 0.0
    }

    #[test]
    fn q20_level_gate_and_turnin() {
        assert!(!can_talk(20, &ctx(64, 8537)));
        assert!(can_talk(20, &ctx(65, 8537)));
        assert!(on_event(20, &ctx(64, 8537), "start", &mut zero_rng())
            .actions
            .is_empty());
        let st = on_event(20, &ctx(65, 8537), "start", &mut zero_rng());
        assert!(st
            .actions
            .iter()
            .any(|a| matches!(a, MidQuestAction::ApplyStep(s) if s.status == QuestStatus::Started)));
        let mut fin_c = started(65, 8537, 1);
        fin_c.item_counts.insert(7185, 1);
        let fin = on_event(20, &fin_c, "finish", &mut zero_rng());
        assert!(fin.actions.iter().any(|a| matches!(
            a,
            MidQuestAction::ApplyStep(s)
                if s.status == QuestStatus::Completed
                    && s.takes == vec![(7185, 1)]
                    && s.gives == vec![(57, 68_500)]
        )));
    }

    #[test]
    fn q171_full_chain_and_rewards() {
        assert!(!can_talk(171, &ctx(26, 7381)));
        assert!(can_talk(171, &ctx(27, 7381)));
        assert_eq!(event_npcs(171, "tyra_deliver"), MidEventNpcs::One(7420));
        assert_eq!(event_npcs(171, "burai_reward"), MidEventNpcs::One(7617));
        let mut c = started(30, 7420, 2);
        c.item_counts.insert(4239, 19);
        let drop20 = on_kill(171, &c, 496, &mut zero_rng());
        assert!(drop20.actions.iter().any(|a| matches!(
            a,
            MidQuestAction::ApplyStep(s)
                if s.gives == vec![(4239, 1)]
                    && s.variables.get("cond").map(String::as_str) == Some("3")
        )));
        let mut burai = started(30, 7617, 12);
        burai.item_counts.insert(4249, 30);
        let br = on_event(171, &burai, "burai_reward", &mut zero_rng());
        assert!(br.actions.iter().any(|a| matches!(
            a,
            MidQuestAction::ApplyStep(s)
                if s.takes == vec![(4249, 30)]
                    && s.gives == vec![(57, 8_000)]
                    && s.variables.get("cond").map(String::as_str) == Some("13")
        )));
        let fin = on_event(171, &started(30, 7381, 13), "finish", &mut zero_rng());
        assert!(fin.actions.iter().any(|a| matches!(
            a,
            MidQuestAction::ApplyStep(s)
                if s.status == QuestStatus::Completed && s.gives == vec![(57, 90_000)]
        )));
    }

    #[test]
    fn q299_repeatable_rewards_all_five_outcomes() {
        assert!(!can_talk(299, &ctx(33, 7620)));
        assert!(can_talk(299, &ctx(34, 7620)));
        let mut c = started(35, 7620, 6);
        c.item_counts.insert(7136, 1);
        let expected = [
            (0.05, (57, 25_000)),
            (0.25, (1865, 50)),
            (0.45, (1870, 50)),
            (0.65, (1869, 50)),
            (0.85, (1871, 50)),
        ];
        for (roll, reward) in expected {
            let mut r = || roll;
            let out = on_event(299, &c, "finish", &mut r);
            assert!(out.actions.iter().any(|a| matches!(
                a,
                MidQuestAction::ApplyStep(s)
                    if s.status == QuestStatus::Created
                        && s.takes == vec![(7136, 1)]
                        && s.gives == vec![reward]
            )));
        }
    }

    #[test]
    fn q504_q505_q507_flow_and_gating() {
        // Q504: start grants Contest Certificate (4333), blocks duplicate Trophy (5009), awards 5009.
        let mut dup = ctx(60, 12561);
        dup.item_counts.insert(5009, 1);
        assert!(on_event(504, &dup, "start", &mut zero_rng()).actions.is_empty());
        let st504 = on_event(504, &ctx(60, 12561), "start", &mut zero_rng());
        assert!(st504.actions.iter().any(|a| matches!(
            a,
            MidQuestAction::ApplyStep(s) if s.gives == vec![(4333, 1)]
        )));
        let mut fin504 = started(60, 12561, 2);
        fin504.item_counts.insert(4333, 1);
        fin504.item_counts.insert(4332, 30);
        let out504 = on_event(504, &fin504, "finish", &mut zero_rng());
        assert!(out504.actions.iter().any(|a| matches!(
            a,
            MidQuestAction::ApplyStep(s)
                if s.status == QuestStatus::Created && s.gives == vec![(5009, 1)]
        )));
        assert!(on_abort(504, &fin504).actions.iter().any(|a| matches!(
            a,
            MidQuestAction::Abandon { quest_items } if !quest_items.contains(&5009)
        )));

        // Q505: hidden when idle with zero offerings; visible with 5901 or started; NEVER deletes 5901 on finish/quit.
        assert!(!can_talk(505, &ctx(50, 8127)));
        let mut c505_has = ctx(50, 8127);
        c505_has.item_counts.insert(5901, 1);
        assert!(can_talk(505, &c505_has));
        let mut c505_8131 = ctx(50, 8131);
        c505_8131.item_counts.insert(5901, 1);
        assert!(can_talk(505, &c505_8131));
        assert!(Q505_NPCS.contains(&8131) && Q505_NPCS.contains(&8141));
        let mut c505 = started(50, 8127, 1);
        c505.item_counts.insert(5901, 42);
        let out505 = on_event(505, &c505, "finish", &mut zero_rng());
        assert!(out505.actions.is_empty());
        assert!(out505.html.unwrap_or_default().contains("festival submit-score"));
        assert!(on_event(505, &c505, "quit", &mut zero_rng()).actions.iter().any(|a| matches!(
            a,
            MidQuestAction::Abandon { quest_items } if quest_items.is_empty()
        )));

        // Q507: hidden and refuses unflagged teleport; visible and teleports BEFORE clearing state; (0,0,0) falls back.
        assert!(!can_talk(507, &ctx(50, 8127)));
        let denied = on_event(507, &ctx(50, 8127), "return_village", &mut zero_rng());
        assert!(denied.actions.is_empty());
        let mut ret = ctx(50, 8127);
        ret.variables.insert("oracle_return_set".to_owned(), "1".to_owned());
        ret.variables.insert("oracle_return_x".to_owned(), "83400".to_owned());
        ret.variables.insert("oracle_return_y".to_owned(), "148000".to_owned());
        ret.variables.insert("oracle_return_z".to_owned(), "-3400".to_owned());
        assert!(can_talk(507, &ret));
        let ok = on_event(507, &ret, "return_village", &mut zero_rng());
        assert!(matches!(
            ok.actions.as_slice(),
            [MidQuestAction::Teleport { x: 83400, y: 148000, z: -3400 }, MidQuestAction::ApplyStep(_)]
        ));
        let mut zero_ret = ctx(50, 8141);
        zero_ret.variables.insert("oracle_return_set".to_owned(), "1".to_owned());
        zero_ret.variables.insert("oracle_return_x".to_owned(), "0".to_owned());
        zero_ret.variables.insert("oracle_return_y".to_owned(), "0".to_owned());
        zero_ret.variables.insert("oracle_return_z".to_owned(), "0".to_owned());
        let fb = on_event(507, &zero_ret, "return_village", &mut zero_rng());
        assert!(matches!(
            fb.actions.as_slice(),
            [MidQuestAction::Teleport { x: -80_826, y: 149_775, z: -3_043 }, MidQuestAction::ApplyStep(_)]
        ));
    }

    #[test]
    fn q603_q604_q625_daimon_and_bumbalump_chains() {
        // Q603: tablets 1..5 -> 200 spirits -> 7192
        assert!(!can_talk(603, &ctx(72, 8683)));
        assert!(can_talk(603, &ctx(73, 8683)));
        for (i, npc) in (8548..=8552).enumerate() {
            let idx = (i + 1) as i32;
            let out = on_event(603, &started(75, npc, idx), &format!("tablet_{idx}"), &mut zero_rng());
            assert!(out.actions.iter().any(|a| matches!(
                a,
                MidQuestAction::ApplyStep(s)
                    if s.gives == vec![(7191, 1)]
                        && s.variables.get("cond").map(String::as_str) == Some(&(idx + 1).to_string())
            )));
        }
        let mut c603 = started(75, 8683, 7);
        c603.item_counts.insert(7190, 199);
        assert!(on_kill(603, &c603, 1297, &mut zero_rng()).actions.iter().any(|a| matches!(
            a,
            MidQuestAction::ApplyStep(s)
                if s.gives == vec![(7190, 1)]
                    && s.variables.get("cond").map(String::as_str) == Some("8")
        )));
        c603.variables.insert("cond".to_owned(), "8".to_owned());
        c603.item_counts.insert(7190, 200);
        assert!(on_event(603, &c603, "finish", &mut zero_rng()).actions.iter().any(|a| matches!(
            a,
            MidQuestAction::ApplyStep(s) if s.status == QuestStatus::Created && s.gives == vec![(7192, 1)]
        )));

        // Q604: requires 7192, spawns 10290 at 8541, awards 5x dye 4595..=4600
        assert!(!can_talk(604, &ctx(73, 8683)));
        let mut c604 = ctx(73, 8683);
        c604.item_counts.insert(7192, 1);
        assert!(can_talk(604, &c604));
        let mut altar = started(75, 8541, 1);
        altar.item_counts.insert(7193, 1);
        let sp = on_event(604, &altar, "summon_daimon", &mut zero_rng());
        assert!(matches!(
            sp.actions.first(),
            Some(MidQuestAction::SpawnAtNpc { npc_id: 10290, .. })
        ));
        // Duplicate spawn while owned boss alive is refused.
        let mut altar_dup = altar.clone();
        altar_dup.owned_spawns.push(10290);
        assert!(on_event(604, &altar_dup, "summon_daimon", &mut zero_rng()).actions.is_empty());
        // Free re-summon at cond=2 is refused (must quit and restart).
        assert!(on_event(604, &started(75, 8541, 2), "summon_daimon", &mut zero_rng())
            .actions
            .is_empty());
        let killed = on_kill(604, &started(75, 8541, 2), 10290, &mut zero_rng());
        assert!(killed.actions.iter().any(|a| matches!(
            a,
            MidQuestAction::ApplyStep(s) if s.gives == vec![(7194, 1)]
        )));
        let mut fin604 = started(75, 8683, 3);
        fin604.item_counts.insert(7194, 1);
        let out604 = on_event(604, &fin604, "finish", &mut zero_rng());
        assert!(out604.actions.iter().any(|a| matches!(
            a,
            MidQuestAction::ApplyStep(s) if s.status == QuestStatus::Created && s.gives == vec![(4595, 5)]
        )));

        // Q625: requires 7205, spawns 10296 at 8542, awards 5x dye 4589..=4594
        assert!(!can_talk(625, &ctx(73, 8521)));
        let mut c625 = ctx(73, 8521);
        c625.item_counts.insert(7205, 1);
        assert!(can_talk(625, &c625));
        let mut table = started(75, 8542, 1);
        table.item_counts.insert(7209, 1);
        let sp625 = on_event(625, &table, "place_food", &mut zero_rng());
        assert!(matches!(
            sp625.actions.first(),
            Some(MidQuestAction::SpawnAtNpc { npc_id: 10296, .. })
        ));
        let mut table_dup = table.clone();
        table_dup.owned_spawns.push(10296);
        assert!(on_event(625, &table_dup, "place_food", &mut zero_rng()).actions.is_empty());
        assert!(on_event(625, &started(75, 8542, 2), "place_food", &mut zero_rng())
            .actions
            .is_empty());
        let mut fin625 = started(75, 8521, 3);
        fin625.item_counts.insert(7210, 1);
        let out625 = on_event(625, &fin625, "finish", &mut zero_rng());
        assert!(out625.actions.iter().any(|a| matches!(
            a,
            MidQuestAction::ApplyStep(s) if s.status == QuestStatus::Created && s.gives == vec![(4589, 5)]
        )));
    }

    #[test]
    fn q628_and_q631_progression_and_rewards() {
        assert!(!can_talk(628, &ctx(65, 8554)));
        assert!(can_talk(628, &ctx(66, 8554)));
        // Needle Stakato (1513) does not drop during cond=1
        assert!(on_kill(628, &started(68, 8554, 1), 1513, &mut zero_rng())
            .actions
            .is_empty());
        let mut c628 = started(68, 8554, 1);
        c628.item_counts.insert(7248, 100);
        assert!(on_event(628, &c628, "promote_recruit", &mut zero_rng()).actions.iter().any(|a| matches!(
            a,
            MidQuestAction::ApplyStep(s)
                if s.takes == vec![(7248, 100)]
                    && s.gives == vec![(7246, 1)]
                    && s.variables.get("cond").map(String::as_str) == Some("2")
        )));
        c628.variables.insert("cond".to_owned(), "2".to_owned());
        c628.item_counts.insert(7246, 1);
        c628.item_counts.insert(7249, 100);
        assert!(on_event(628, &c628, "promote_soldier", &mut zero_rng()).actions.iter().any(|a| matches!(
            a,
            MidQuestAction::ApplyStep(s)
                if s.gives == vec![(7247, 1)]
                    && s.variables.get("cond").map(String::as_str) == Some("3")
        )));
        let quit628 = on_event(628, &c628, "quit", &mut zero_rng());
        let abort628 = on_abort(628, &c628);
        assert!(quit628.actions.iter().any(|a| matches!(
            a,
            MidQuestAction::Abandon { quest_items }
                if quest_items.contains(&7246) && quest_items.contains(&7247)
        )));
        assert_eq!(
            quit628.actions.iter().find(|a| matches!(a, MidQuestAction::Abandon { .. })),
            abort628.actions.iter().find(|a| matches!(a, MidQuestAction::Abandon { .. })),
        );

        // Q631 rewards on 120 Top Quality Meat
        assert!(!can_talk(631, &ctx(64, 8537)));
        assert!(can_talk(631, &ctx(65, 8537)));
        let mut c631 = started(66, 8537, 2);
        c631.item_counts.insert(7546, 120);
        for (ev, reward) in [
            ("reward_mold_glue", (4039, 15)),
            ("reward_asofe", (4043, 15)),
            ("reward_thons", (4044, 15)),
            ("reward_mold_lubricant", (4040, 10)),
            ("reward_enria", (4042, 10)),
            ("reward_mold_hardener", (4041, 5)),
        ] {
            let out = on_event(631, &c631, ev, &mut zero_rng());
            assert!(out.actions.iter().any(|a| matches!(
                a,
                MidQuestAction::ApplyStep(s)
                    if s.status == QuestStatus::Created
                        && s.takes == vec![(7546, 120)]
                        && s.gives == vec![reward]
            )));
        }
    }
}
