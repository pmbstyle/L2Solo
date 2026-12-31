//! Pure-safe Rust handlers for 15 mid-level Chronicle 4 quests:
//! `Q329`, `Q331`, `Q335`, `Q336`, `Q338`, `Q343`, `Q344`, `Q345`,
//! `Q351`, `Q352`, `Q353`, `Q354`, `Q355`, `Q356`, `Q357`.
//!
//! Reference: public Chronicle 4 quest catalogs (`https://l2hub.info/c4/quests`).
//!
//! Note on unspawned legacy monster variants omitted from `kill_npcs`:
//! - `Q336`: `276`, `279`, `280`, `284` (spawned counterparts `240`, `235`, `146`, `245` are wired).
//! - `Q344`: `272`, `273`, `274`, `275`, `276` (spawned counterparts `236..=240` are wired).
//! - `Q353`: `283`, `284` (spawned counterparts `244`, `245` are wired).

use std::collections::BTreeMap;

use crate::declarative::QuestStatus;
use crate::mid_quest::{
    link, page, rng_int, MidEventNpcs, MidQuestContext, MidQuestMeta, MidQuestOutcome, MidStepSpec,
    ADENA_ITEM_ID, SOUND_ACCEPT, SOUND_FINISH, SOUND_ITEMGET, SOUND_MIDDLE,
};

pub const IDS: &[i32] = &[
    329, 331, 335, 336, 338, 343, 344, 345, 351, 352, 353, 354, 355, 356, 357,
];

fn step(
    takes: Vec<(i32, i64)>,
    gives: Vec<(i32, i64)>,
    exp: i64,
    sp: i64,
    status: QuestStatus,
    variables: BTreeMap<String, String>,
) -> MidStepSpec {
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

fn cond_map(cond: i32) -> BTreeMap<String, String> {
    let mut vars = BTreeMap::new();
    vars.insert("cond".to_owned(), cond.to_string());
    vars
}

fn vars_with(ctx: &MidQuestContext, updates: &[(&str, String)]) -> BTreeMap<String, String> {
    let mut vars = ctx.variables.clone();
    for (k, v) in updates {
        vars.insert((*k).to_owned(), v.clone());
    }
    vars
}

fn take_all(ctx: &MidQuestContext, items: &[i32]) -> Vec<(i32, i64)> {
    items
        .iter()
        .filter_map(|&id| {
            let c = ctx.count(id);
            (c > 0).then_some((id, c))
        })
        .collect()
}

fn push_take_all(takes: &mut Vec<(i32, i64)>, ctx: &MidQuestContext, item_id: i32) {
    let c = ctx.count(item_id);
    if c > 0 {
        takes.push((item_id, c));
    }
}

const fn standard_meta(
    id: i32,
    name: &'static str,
    npcs: &'static [i32],
    start_npcs: &'static [i32],
    kill_npcs: &'static [i32],
    quest_items: &'static [i32],
    quest_spawns: &'static [i32],
    needs_adena_rate: bool,
) -> MidQuestMeta {
    MidQuestMeta {
        id,
        name,
        npcs,
        start_npcs,
        kill_npcs,
        quest_items,
        quest_spawns,
        has_on_kill: !kill_npcs.is_empty(),
        has_on_abort: true,
        needs_adena_rate,
        needs_nearby_talk_npc: false,
        needs_active_npc_talk: true,
        needs_owned_spawns: false,
        needs_pk_and_sin_eater: false,
        needs_active_quest_count: false,
    }
}

// =========================================================================
// Dispatch
// =========================================================================

pub fn meta(id: i32) -> Option<MidQuestMeta> {
    match id {
        329 => Some(q329::META),
        331 => Some(q331::META),
        335 => Some(q335::META),
        336 => Some(q336::META),
        338 => Some(q338::META),
        343 => Some(q343::META),
        344 => Some(q344::META),
        345 => Some(q345::META),
        351 => Some(q351::META),
        352 => Some(q352::META),
        353 => Some(q353::META),
        354 => Some(q354::META),
        355 => Some(q355::META),
        356 => Some(q356::META),
        357 => Some(q357::META),
        _ => None,
    }
}

pub fn event_npcs(id: i32, event: &str) -> MidEventNpcs {
    match id {
        329 => q329::event_npcs(event),
        331 => q331::event_npcs(event),
        335 => q335::event_npcs(event),
        336 => q336::event_npcs(event),
        338 => q338::event_npcs(event),
        343 => q343::event_npcs(event),
        344 => q344::event_npcs(event),
        345 => q345::event_npcs(event),
        351 => q351::event_npcs(event),
        352 => q352::event_npcs(event),
        353 => q353::event_npcs(event),
        354 => q354::event_npcs(event),
        355 => q355::event_npcs(event),
        356 => q356::event_npcs(event),
        357 => q357::event_npcs(event),
        _ => MidEventNpcs::None,
    }
}

pub fn can_talk(id: i32, ctx: &MidQuestContext) -> bool {
    match id {
        329 => ctx.is_started() || ctx.level >= q329::MIN_LEVEL,
        331 => ctx.is_started() || ctx.level >= q331::MIN_LEVEL,
        335 => ctx.is_started() || ctx.level >= q335::MIN_LEVEL,
        336 => ctx.is_started() || ctx.level >= q336::MIN_LEVEL,
        338 => ctx.is_started() || ctx.level >= q338::MIN_LEVEL,
        343 => ctx.is_started() || (ctx.level >= q343::MIN_LEVEL && q343::is_mage_class(ctx.class_id)),
        344 => ctx.is_started() || ctx.level >= q344::MIN_LEVEL,
        345 => ctx.is_started() || ctx.level >= q345::MIN_LEVEL,
        351 => ctx.is_started() || ctx.level >= q351::MIN_LEVEL,
        352 => ctx.is_started() || ctx.level >= q352::MIN_LEVEL,
        353 => ctx.is_started() || ctx.level >= q353::MIN_LEVEL,
        354 => ctx.is_started() || ctx.level >= q354::MIN_LEVEL,
        355 => ctx.is_started() || ctx.level >= q355::MIN_LEVEL,
        356 => ctx.is_started() || ctx.level >= q356::MIN_LEVEL,
        357 => ctx.is_started() || ctx.level >= q357::MIN_LEVEL,
        _ => false,
    }
}

pub fn on_talk(
    id: i32,
    ctx: &MidQuestContext,
    npc_id: i32,
    rng: &mut impl FnMut() -> f64,
) -> MidQuestOutcome {
    match id {
        329 => q329::on_talk(ctx, npc_id),
        331 => q331::on_talk(ctx, npc_id),
        335 => q335::on_talk(ctx, npc_id),
        336 => q336::on_talk(ctx, npc_id),
        338 => q338::on_talk(ctx, npc_id),
        343 => q343::on_talk(ctx, npc_id),
        344 => q344::on_talk(ctx, npc_id, rng),
        345 => q345::on_talk(ctx, npc_id),
        351 => q351::on_talk(ctx, npc_id),
        352 => q352::on_talk(ctx, npc_id),
        353 => q353::on_talk(ctx, npc_id),
        354 => q354::on_talk(ctx, npc_id),
        355 => q355::on_talk(ctx, npc_id),
        356 => q356::on_talk(ctx, npc_id),
        357 => q357::on_talk(ctx, npc_id),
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
        329 => q329::on_event(ctx, event),
        331 => q331::on_event(ctx, event),
        335 => q335::on_event(ctx, event),
        336 => q336::on_event(ctx, event, rng),
        338 => q338::on_event(ctx, event),
        343 => q343::on_event(ctx, event, rng),
        344 => q344::on_event(ctx, event, rng),
        345 => q345::on_event(ctx, event, rng),
        351 => q351::on_event(ctx, event),
        352 => q352::on_event(ctx, event),
        353 => q353::on_event(ctx, event),
        354 => q354::on_event(ctx, event),
        355 => q355::on_event(ctx, event, rng),
        356 => q356::on_event(ctx, event, rng),
        357 => q357::on_event(ctx, event),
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
        329 => q329::on_kill(ctx, npc_id, rng),
        331 => q331::on_kill(ctx, npc_id, rng),
        335 => q335::on_kill(ctx, npc_id, rng),
        336 => q336::on_kill(ctx, npc_id, rng),
        338 => q338::on_kill(ctx, npc_id),
        343 => q343::on_kill(ctx, npc_id, rng),
        344 => q344::on_kill(ctx, npc_id, rng),
        345 => q345::on_kill(ctx, npc_id, rng),
        351 => q351::on_kill(ctx, npc_id, rng),
        352 => q352::on_kill(ctx, npc_id, rng),
        353 => q353::on_kill(ctx, npc_id, rng),
        354 => q354::on_kill(ctx, npc_id, rng),
        355 => q355::on_kill(ctx, npc_id, rng),
        356 => q356::on_kill(ctx, npc_id, rng),
        357 => q357::on_kill(ctx, npc_id, rng),
        _ => MidQuestOutcome::none(),
    }
}

pub fn on_abort(id: i32, _ctx: &MidQuestContext) -> MidQuestOutcome {
    let Some(m) = meta(id) else {
        return MidQuestOutcome::none();
    };
    let mut out = MidQuestOutcome::none();
    out.abandon(m.quest_items);
    out
}

// =========================================================================
// Q329: Curiosity of a Dwarf (Trader Rolento, 7437, lv 33+)
// =========================================================================
mod q329 {
    use super::*;

    pub const ID: i32 = 329;
    pub const MIN_LEVEL: i32 = 33;
    const ROLENTO: i32 = 7437;
    const NPCS: &[i32] = &[ROLENTO];
    const MOBS: &[i32] = &[83, 85];
    const HEARTSTONE: i32 = 1346;
    const BROKEN_HEARTSTONE: i32 = 1365;
    const ITEMS: &[i32] = &[HEARTSTONE, BROKEN_HEARTSTONE];

    pub const META: MidQuestMeta = standard_meta(
        ID,
        "Curiosity of a Dwarf",
        NPCS,
        NPCS,
        MOBS,
        ITEMS,
        &[],
        true,
    );

    pub fn event_npcs(event: &str) -> MidEventNpcs {
        if matches!(event, "start" | "turn_in" | "quit") {
            MidEventNpcs::One(ROLENTO)
        } else {
            MidEventNpcs::None
        }
    }

    pub fn on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
        if npc_id != ROLENTO {
            return MidQuestOutcome::none();
        }
        if !ctx.is_started() {
            if ctx.level < MIN_LEVEL {
                return MidQuestOutcome::html_only(page(
                    "Trader Rolento",
                    "Come back when you reach level 33.",
                    "",
                ));
            }
            return MidQuestOutcome::html_only(page(
                "Trader Rolento",
                "Bring me Golem Heartstones or Broken Heartstones from Granitic Golems and Punchers.",
                &link(ID, "start", "Accept Curiosity of a Dwarf"),
            ));
        }
        let broken = ctx.count(BROKEN_HEARTSTONE);
        let intact = ctx.count(HEARTSTONE);
        if broken == 0 && intact == 0 {
            return MidQuestOutcome::html_only(page(
                "Trader Rolento",
                "Hunt Granitic Golems and Punchers around the Wastelands for heartstones.",
                &link(ID, "quit", "Quit quest"),
            ));
        }
        let actions = format!(
            "{}<br>{}",
            link(ID, "turn_in", "Sell heartstones"),
            link(ID, "quit", "Quit quest"),
        );
        MidQuestOutcome::html_only(page(
            "Trader Rolento",
            &format!("You carry {intact} intact and {broken} broken heartstones."),
            &actions,
        ))
    }

    pub fn on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
        if ctx.active_npc_talk_id != ROLENTO {
            return MidQuestOutcome::none();
        }
        match event {
            "start" if !ctx.is_started() && ctx.level >= MIN_LEVEL => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, cond_map(1)))
                    .sound(SOUND_ACCEPT);
                out.with_html(page("Trader Rolento", "Bring me every heartstone you find.", ""))
            }
            "turn_in" if ctx.is_started() => {
                let broken = ctx.count(BROKEN_HEARTSTONE);
                let intact = ctx.count(HEARTSTONE);
                let total = broken.saturating_add(intact);
                if total <= 0 {
                    return MidQuestOutcome::none();
                }
                let bonus = if total >= 10 { 1183_i64 } else { 0 };
                let adena = bonus
                    .saturating_add(broken.saturating_mul(50))
                    .saturating_add(intact.saturating_mul(1000));
                let takes = take_all(ctx, ITEMS);
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    takes,
                    vec![(ADENA_ITEM_ID, ctx.scaled_adena(adena))],
                    0,
                    0,
                    QuestStatus::Started,
                    cond_map(1),
                ));
                out.with_html(page("Trader Rolento", "Fine specimens! Keep searching.", ""))
            }
            "quit" if ctx.is_started() => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    take_all(ctx, ITEMS),
                    Vec::new(),
                    0,
                    0,
                    QuestStatus::Created,
                    BTreeMap::new(),
                ))
                .sound(SOUND_FINISH);
                out.with_html(page("Trader Rolento", "Come back anytime.", ""))
            }
            _ => MidQuestOutcome::none(),
        }
    }

    pub fn on_kill(
        ctx: &MidQuestContext,
        npc_id: i32,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if !ctx.is_started() {
            return MidQuestOutcome::none();
        }
        let broken_upper = match npc_id {
            83 => 44,
            85 => 50,
            _ => return MidQuestOutcome::none(),
        };
        let roll = rng_int(100, rng());
        let drop = if roll < 2 {
            HEARTSTONE
        } else if roll < broken_upper {
            BROKEN_HEARTSTONE
        } else {
            return MidQuestOutcome::none();
        };
        let mut out = MidQuestOutcome::none();
        out.give_item(drop, 1).sound(SOUND_ITEMGET);
        out
    }
}

// =========================================================================
// Q331: Arrow of Vengeance (Guard Belton, 7125, lv 32+)
// =========================================================================
mod q331 {
    use super::*;

    pub const ID: i32 = 331;
    pub const MIN_LEVEL: i32 = 32;
    const BELTON: i32 = 7125;
    const NPCS: &[i32] = &[BELTON];
    const MOBS: &[i32] = &[145, 158, 176];
    const HARPY_FEATHER: i32 = 1452;
    const MEDUSA_VENOM: i32 = 1453;
    const WYRMS_TOOTH: i32 = 1454;
    const ITEMS: &[i32] = &[HARPY_FEATHER, MEDUSA_VENOM, WYRMS_TOOTH];

    pub const META: MidQuestMeta = standard_meta(
        ID,
        "Arrow of Vengeance",
        NPCS,
        NPCS,
        MOBS,
        ITEMS,
        &[],
        true,
    );

    pub fn event_npcs(event: &str) -> MidEventNpcs {
        if matches!(event, "start" | "turn_in" | "quit") {
            MidEventNpcs::One(BELTON)
        } else {
            MidEventNpcs::None
        }
    }

    pub fn on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
        if npc_id != BELTON {
            return MidQuestOutcome::none();
        }
        if !ctx.is_started() {
            if ctx.level < MIN_LEVEL {
                return MidQuestOutcome::html_only(page(
                    "Guard Belton",
                    "Return when you are at least level 32.",
                    "",
                ));
            }
            return MidQuestOutcome::html_only(page(
                "Guard Belton",
                "Bring Harpy Feathers, Medusa Venom, and Wyrm's Teeth from Gorgon Flower Garden.",
                &link(ID, "start", "Accept Arrow of Vengeance"),
            ));
        }
        let total = ctx.count(HARPY_FEATHER)
            .saturating_add(ctx.count(MEDUSA_VENOM))
            .saturating_add(ctx.count(WYRMS_TOOTH));
        if total == 0 {
            return MidQuestOutcome::html_only(page(
                "Guard Belton",
                "Keep hunting Harpies, Medusas, and Wyrms.",
                &link(ID, "quit", "Quit quest"),
            ));
        }
        let actions = format!(
            "{}<br>{}",
            link(ID, "turn_in", "Deliver trophies"),
            link(ID, "quit", "Quit quest"),
        );
        MidQuestOutcome::html_only(page(
            "Guard Belton",
            &format!("You have {total} trophies ready to deliver."),
            &actions,
        ))
    }

    pub fn on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
        if ctx.active_npc_talk_id != BELTON {
            return MidQuestOutcome::none();
        }
        match event {
            "start" if !ctx.is_started() && ctx.level >= MIN_LEVEL => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, cond_map(1)))
                    .sound(SOUND_ACCEPT);
                out.with_html(page("Guard Belton", "Bring me every trophy you collect.", ""))
            }
            "turn_in" if ctx.is_started() => {
                let f = ctx.count(HARPY_FEATHER);
                let v = ctx.count(MEDUSA_VENOM);
                let t = ctx.count(WYRMS_TOOTH);
                let total = f.saturating_add(v).saturating_add(t);
                if total <= 0 {
                    return MidQuestOutcome::none();
                }
                let bonus = if total >= 10 { 3100_i64 } else { 0 };
                let adena = bonus
                    .saturating_add(f.saturating_mul(78))
                    .saturating_add(v.saturating_mul(88))
                    .saturating_add(t.saturating_mul(92));
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    take_all(ctx, ITEMS),
                    vec![(ADENA_ITEM_ID, ctx.scaled_adena(adena))],
                    0,
                    0,
                    QuestStatus::Started,
                    cond_map(1),
                ));
                out.with_html(page("Guard Belton", "Good work. Here is your bounty.", ""))
            }
            "quit" if ctx.is_started() => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    take_all(ctx, ITEMS),
                    Vec::new(),
                    0,
                    0,
                    QuestStatus::Created,
                    BTreeMap::new(),
                ))
                .sound(SOUND_FINISH);
                out.with_html(page("Guard Belton", "I will find another hunter.", ""))
            }
            _ => MidQuestOutcome::none(),
        }
    }

    pub fn on_kill(
        ctx: &MidQuestContext,
        npc_id: i32,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if !ctx.is_started() {
            return MidQuestOutcome::none();
        }
        let item = match npc_id {
            145 => HARPY_FEATHER,
            158 => MEDUSA_VENOM,
            176 => WYRMS_TOOTH,
            _ => return MidQuestOutcome::none(),
        };
        if rng_int(10, rng()) >= 5 {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.give_item(item, 1).sound(SOUND_ITEMGET);
        out
    }
}

// =========================================================================
// Q335: The Song of the Hunter (Grey 7744, Tor 7745, Cybellin 7746, lv 35+)
// =========================================================================
mod q335 {
    use super::*;

    pub const ID: i32 = 335;
    pub const MIN_LEVEL: i32 = 35;
    const LICENSE_2_LEVEL: i32 = 45;
    const GREY: i32 = 7744;
    const TOR: i32 = 7745;
    const CYBELLIN: i32 = 7746;
    const NPCS: &[i32] = &[GREY, TOR, CYBELLIN];
    const START_NPCS: &[i32] = &[GREY];

    const LICENSE_1: i32 = 3692;
    const LICENSE_2: i32 = 3693;
    const LAUREL_PIN: i32 = 3694;
    const TEST_1: i32 = 3695;
    const TEST_2: i32 = 3696;
    const CYBELLIN_REQUEST: i32 = 3697;
    const CYBELLIN_DAGGER: i32 = 3471;
    const BLOOD_CRYSTAL_1: i32 = 3698;
    const BLOOD_CRYSTAL_10: i32 = 3707;
    const BLOOD_CRYSTAL_BROKEN: i32 = 3708;

    const TEST_1_ITEMS: &[(i32, i64)] = &[
        (3709, 40), // Guardian Basilisk Scale
        (3710, 20), // Karut Weed
        (3711, 1),  // Haka's Head
        (3712, 1),  // Jaka's Head
        (3713, 1),  // Marka's Head
        (3714, 1),  // Windsus Aleph Skin
        (3715, 20), // Indigo Runestone
        (3716, 30), // Sporesea Seed
    ];
    const TEST_2_ITEMS: &[(i32, i64)] = &[
        (3717, 20), // Timak Orc Totem
        (3718, 20), // Trisalim Silk
        (3719, 30), // Ambrosius Fruit
        (3720, 20), // Balefire Crystal
        (3721, 20), // Imperial Arrowhead
        (3722, 1),  // Athu's Head
        (3723, 1),  // Lanka's Head
        (3724, 1),  // Triska's Head
        (3725, 1),  // Motura's Head
        (3726, 1),  // Kalath's Head
    ];

    // All 42 hunting requests issued by Guild Member Tor (license 1: 3727..=3747, license 2: 3748..=3768).
    pub(super) struct TorRequest {
        pub(super) scroll: i32,
        pub(super) target: i32,
        qty: i64,
        adena: i64,
        license: i32,
    }

    pub(super) const REQUESTS: &[TorRequest] = &[
        TorRequest { scroll: 3727, target: 3769, qty: 40, adena: 2090, license: 1 },
        TorRequest { scroll: 3728, target: 3770, qty: 50, adena: 6340, license: 1 },
        TorRequest { scroll: 3729, target: 3771, qty: 50, adena: 9480, license: 1 },
        TorRequest { scroll: 3730, target: 3772, qty: 30, adena: 9110, license: 1 },
        TorRequest { scroll: 3731, target: 3773, qty: 40, adena: 8690, license: 1 },
        TorRequest { scroll: 3732, target: 3774, qty: 100, adena: 9480, license: 1 },
        TorRequest { scroll: 3733, target: 3775, qty: 50, adena: 11280, license: 1 },
        TorRequest { scroll: 3734, target: 3776, qty: 30, adena: 9640, license: 1 },
        TorRequest { scroll: 3735, target: 3777, qty: 100, adena: 9180, license: 1 },
        TorRequest { scroll: 3736, target: 3778, qty: 50, adena: 5160, license: 1 },
        TorRequest { scroll: 3737, target: 3779, qty: 30, adena: 3140, license: 1 },
        TorRequest { scroll: 3738, target: 3780, qty: 40, adena: 3160, license: 1 },
        TorRequest { scroll: 3739, target: 3781, qty: 1, adena: 6370, license: 1 },
        TorRequest { scroll: 3740, target: 3782, qty: 50, adena: 19080, license: 1 },
        TorRequest { scroll: 3741, target: 3783, qty: 50, adena: 17730, license: 1 },
        TorRequest { scroll: 3742, target: 3784, qty: 1, adena: 5790, license: 1 },
        TorRequest { scroll: 3743, target: 3785, qty: 1, adena: 8560, license: 1 },
        TorRequest { scroll: 3744, target: 3786, qty: 30, adena: 8320, license: 1 },
        TorRequest { scroll: 3745, target: 3787, qty: 30, adena: 30310, license: 1 },
        TorRequest { scroll: 3746, target: 3788, qty: 1, adena: 27540, license: 1 },
        TorRequest { scroll: 3747, target: 3789, qty: 1, adena: 20560, license: 1 },
        TorRequest { scroll: 3748, target: 3790, qty: 40, adena: 6850, license: 2 },
        TorRequest { scroll: 3749, target: 3791, qty: 40, adena: 7250, license: 2 },
        TorRequest { scroll: 3750, target: 3792, qty: 50, adena: 7160, license: 2 },
        TorRequest { scroll: 3751, target: 3793, qty: 40, adena: 6580, license: 2 },
        TorRequest { scroll: 3752, target: 3794, qty: 20, adena: 10100, license: 2 },
        TorRequest { scroll: 3753, target: 3795, qty: 30, adena: 13000, license: 2 },
        TorRequest { scroll: 3754, target: 3796, qty: 40, adena: 7660, license: 2 },
        TorRequest { scroll: 3755, target: 3797, qty: 40, adena: 7660, license: 2 },
        TorRequest { scroll: 3756, target: 3798, qty: 40, adena: 11260, license: 2 },
        TorRequest { scroll: 3757, target: 3799, qty: 40, adena: 7660, license: 2 },
        TorRequest { scroll: 3758, target: 3800, qty: 30, adena: 8810, license: 2 },
        TorRequest { scroll: 3759, target: 3801, qty: 30, adena: 7350, license: 2 },
        TorRequest { scroll: 3760, target: 3802, qty: 1, adena: 8760, license: 2 },
        TorRequest { scroll: 3761, target: 3803, qty: 1, adena: 9380, license: 2 },
        TorRequest { scroll: 3762, target: 3804, qty: 40, adena: 17820, license: 2 },
        TorRequest { scroll: 3763, target: 3805, qty: 20, adena: 17540, license: 2 },
        TorRequest { scroll: 3764, target: 3806, qty: 20, adena: 14160, license: 2 },
        TorRequest { scroll: 3765, target: 3807, qty: 1, adena: 15960, license: 2 },
        TorRequest { scroll: 3766, target: 3808, qty: 20, adena: 39100, license: 2 },
        TorRequest { scroll: 3767, target: 3809, qty: 1, adena: 39550, license: 2 },
        TorRequest { scroll: 3768, target: 3810, qty: 10, adena: 41200, license: 2 },
    ];

    const QUEST_SPAWNS: &[i32] = &[
        5140, 5141, 5142, 5143, 5144, 5145, 5146, 5147, 5148, 5149, 5156, 5157, 5158, 5159, 5160,
        5161, 5162, 5163, 5164,
    ];

    const MOBS: &[i32] = &[
        269, 271, 550, 552, 553, 554, 555, 556, 557, 558, 560, 561, 562, 563, 565, 567, 571, 578,
        579, 581, 582, 586, 588, 589, 590, 591, 592, 593, 594, 597, 598, 599, 600, 601, 602, 603,
        631, 632, 633, 634, 639, 641, 642, 643, 659, 660, 661, 662, 664, 667, 675, 676, 682, 683,
        684, 686, 5140, 5141, 5142, 5143, 5144, 5145, 5146, 5147, 5148, 5149, 5156, 5157, 5158,
        5159, 5160, 5161, 5162, 5163, 5164,
    ];

    // All quest items: Cybellin dagger (3471) + licenses, pins, tests, blood crystals, request scrolls, trophies (3692..=3810).
    const ITEMS: &[i32] = &[
        3471, 3692, 3693, 3694, 3695, 3696, 3697, 3698, 3699, 3700, 3701, 3702, 3703, 3704, 3705,
        3706, 3707, 3708, 3709, 3710, 3711, 3712, 3713, 3714, 3715, 3716, 3717, 3718, 3719, 3720,
        3721, 3722, 3723, 3724, 3725, 3726, 3727, 3728, 3729, 3730, 3731, 3732, 3733, 3734, 3735,
        3736, 3737, 3738, 3739, 3740, 3741, 3742, 3743, 3744, 3745, 3746, 3747, 3748, 3749, 3750,
        3751, 3752, 3753, 3754, 3755, 3756, 3757, 3758, 3759, 3760, 3761, 3762, 3763, 3764, 3765,
        3766, 3767, 3768, 3769, 3770, 3771, 3772, 3773, 3774, 3775, 3776, 3777, 3778, 3779, 3780,
        3781, 3782, 3783, 3784, 3785, 3786, 3787, 3788, 3789, 3790, 3791, 3792, 3793, 3794, 3795,
        3796, 3797, 3798, 3799, 3800, 3801, 3802, 3803, 3804, 3805, 3806, 3807, 3808, 3809, 3810,
    ];

    const BLOOD_CRYSTAL_REWARDS: &[(i32, i64)] = &[
        (3699, 3400),
        (3700, 6800),
        (3701, 13600),
        (3702, 27200),
        (3703, 54400),
        (3704, 108800),
        (3705, 217600),
        (3706, 435200),
        (3707, 870400),
    ];

    pub const META: MidQuestMeta = standard_meta(
        ID,
        "The Song of the Hunter",
        NPCS,
        START_NPCS,
        MOBS,
        ITEMS,
        QUEST_SPAWNS,
        true,
    );

    pub fn event_npcs(event: &str) -> MidEventNpcs {
        if matches!(event, "start" | "test2" | "quit") {
            MidEventNpcs::One(GREY)
        } else if event == "tor_turn_in" || event.starts_with("req_") || event == "tor_cancel" {
            MidEventNpcs::One(TOR)
        } else if matches!(event, "cyb_start" | "cyb_reward") {
            MidEventNpcs::One(CYBELLIN)
        } else {
            MidEventNpcs::None
        }
    }

    fn has_active_request(ctx: &MidQuestContext) -> Option<&'static TorRequest> {
        REQUESTS.iter().find(|r| ctx.has(r.scroll))
    }

    fn test_items_ready(ctx: &MidQuestContext, items: &[(i32, i64)]) -> bool {
        items.iter().all(|&(id, need)| ctx.count(id) >= need)
    }

    fn count_held_test_items(ctx: &MidQuestContext, items: &[(i32, i64)]) -> usize {
        items.iter().filter(|&&(id, need)| ctx.count(id) >= need).count()
    }

    fn has_live_crystal(ctx: &MidQuestContext) -> bool {
        (BLOOD_CRYSTAL_1..=BLOOD_CRYSTAL_10).any(|id| ctx.has(id))
    }

    fn try_crystal_upgrade(
        ctx: &MidQuestContext,
        rng: &mut impl FnMut() -> f64,
        out: &mut MidQuestOutcome,
    ) {
        let dagger_equipped = ctx.count(CYBELLIN_DAGGER) > ctx.unequipped_count(CYBELLIN_DAGGER);
        if !ctx.has(CYBELLIN_REQUEST) || !dagger_equipped {
            return;
        }
        let Some(current) = (BLOOD_CRYSTAL_1..BLOOD_CRYSTAL_10).find(|&id| ctx.has(id)) else {
            return;
        };
        if rng_int(2, rng()) == 0 {
            out.take_item(current, 1, false)
                .give_item(current + 1, 1)
                .sound(SOUND_ITEMGET);
        } else {
            out.take_item(current, 1, false)
                .give_item(BLOOD_CRYSTAL_BROKEN, 1);
        }
    }

    pub fn on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
        match npc_id {
            GREY => {
                if !ctx.is_started() {
                    if ctx.level < MIN_LEVEL {
                        return MidQuestOutcome::html_only(page(
                            "Guild Member Grey",
                            "Hunters Guild trials open at level 35.",
                            "",
                        ));
                    }
                    return MidQuestOutcome::html_only(page(
                        "Guild Member Grey",
                        "Pass the 1st Circle Hunter test to earn your Hunter License.",
                        &link(ID, "start", "Take the 1st Circle test"),
                    ));
                }
                if ctx.has(TEST_1) {
                    if test_items_ready(ctx, TEST_1_ITEMS) {
                        let takes = take_all(
                            ctx,
                            &[TEST_1, 3709, 3710, 3711, 3712, 3713, 3714, 3715, 3716],
                        );
                        let mut out = MidQuestOutcome::none();
                        out.apply_step(step(
                            takes,
                            vec![(LICENSE_1, 1)],
                            0,
                            0,
                            QuestStatus::Started,
                            cond_map(2),
                        ))
                        .sound(SOUND_MIDDLE);
                        return out.with_html(page(
                            "Guild Member Grey",
                            "Well earned! Here is your 1st Circle Hunter License.",
                            &link(ID, "quit", "Leave the Hunters Guild"),
                        ));
                    }
                    return MidQuestOutcome::html_only(page(
                        "Guild Member Grey",
                        &format!(
                            "1st Circle test progress: {}/{} objectives complete.",
                            count_held_test_items(ctx, TEST_1_ITEMS),
                            TEST_1_ITEMS.len()
                        ),
                        &link(ID, "quit", "Quit quest"),
                    ));
                }
                if ctx.has(TEST_2) {
                    if test_items_ready(ctx, TEST_2_ITEMS) {
                        let takes = take_all(
                            ctx,
                            &[
                                TEST_2, 3717, 3718, 3719, 3720, 3721, 3722, 3723, 3724, 3725, 3726,
                            ],
                        );
                        let mut out = MidQuestOutcome::none();
                        out.apply_step(step(
                            takes,
                            vec![(LICENSE_2, 1)],
                            0,
                            0,
                            QuestStatus::Started,
                            cond_map(3),
                        ))
                        .sound(SOUND_MIDDLE);
                        return out.with_html(page(
                            "Guild Member Grey",
                            "Outstanding! Here is your 2nd Circle Hunter License.",
                            &link(ID, "quit", "Leave the Hunters Guild"),
                        ));
                    }
                    return MidQuestOutcome::html_only(page(
                        "Guild Member Grey",
                        &format!(
                            "2nd Circle test progress: {}/{} objectives complete.",
                            count_held_test_items(ctx, TEST_2_ITEMS),
                            TEST_2_ITEMS.len()
                        ),
                        &link(ID, "quit", "Quit quest"),
                    ));
                }
                if ctx.has(LICENSE_1) && !ctx.has(LICENSE_2) {
                    let mut actions = String::new();
                    if ctx.level >= LICENSE_2_LEVEL {
                        actions.push_str(&link(ID, "test2", "Take the 2nd Circle test"));
                        actions.push_str("<br>");
                    }
                    actions.push_str(&link(ID, "quit", "Leave the Hunters Guild"));
                    return MidQuestOutcome::html_only(page(
                        "Guild Member Grey",
                        "You hold the 1st Circle License. Visit Tor for guild requests.",
                        &actions,
                    ));
                }
                MidQuestOutcome::html_only(page(
                    "Guild Member Grey",
                    "You hold the 2nd Circle License. Visit Tor for guild requests.",
                    &link(ID, "quit", "Leave the Hunters Guild"),
                ))
            }
            TOR if ctx.is_started() && (ctx.has(LICENSE_1) || ctx.has(LICENSE_2)) => {
                if let Some(req) = has_active_request(ctx) {
                    let have = ctx.count(req.target);
                    let mut actions = String::new();
                    if have >= req.qty {
                        actions.push_str(&link(ID, "tor_turn_in", "Complete request"));
                        actions.push_str("<br>");
                    }
                    actions.push_str(&link(ID, "tor_cancel", "Cancel active request"));
                    return MidQuestOutcome::html_only(page(
                        "Guild Member Tor",
                        &format!("Active request progress: {have}/{}.", req.qty),
                        &actions,
                    ));
                }
                let license = if ctx.has(LICENSE_2) { 2 } else { 1 };
                let mut links = String::new();
                for r in REQUESTS.iter().filter(|r| r.license <= license) {
                    if !links.is_empty() {
                        links.push_str("<br>");
                    }
                    links.push_str(&link(
                        ID,
                        &format!("req_{}", r.scroll),
                        &format!("Request #{} ({}x -> {} Adena)", r.scroll, r.qty, r.adena),
                    ));
                }
                MidQuestOutcome::html_only(page(
                    "Guild Member Tor",
                    "Choose a hunting request from the guild board.",
                    &links,
                ))
            }
            CYBELLIN if ctx.is_started() && (ctx.has(LICENSE_1) || ctx.has(LICENSE_2)) => {
                if !ctx.has(CYBELLIN_REQUEST) && !has_live_crystal(ctx) {
                    return MidQuestOutcome::html_only(page(
                        "Cybellin",
                        "Test my Blood Crystal on Leto or Harit Lizardmen. It can grow up to stage 10.",
                        &link(ID, "cyb_start", "Accept Cybellin's request"),
                    ));
                }
                if ctx.has(BLOOD_CRYSTAL_BROKEN) && !has_live_crystal(ctx) {
                    return MidQuestOutcome::html_only(page(
                        "Cybellin",
                        "The crystal shattered. Take another if you wish to try again.",
                        &link(ID, "cyb_start", "Take a new Blood Crystal"),
                    ));
                }
                if ctx.has(CYBELLIN_REQUEST)
                    && BLOOD_CRYSTAL_REWARDS.iter().any(|&(id, _)| ctx.has(id))
                {
                    return MidQuestOutcome::html_only(page(
                        "Cybellin",
                        "You carry a charged Blood Crystal. Turn it in or hunt more lizardmen.",
                        &link(ID, "cyb_reward", "Exchange Blood Crystal"),
                    ));
                }
                MidQuestOutcome::html_only(page(
                    "Cybellin",
                    "Equip Cybellin's Dagger and strike Leto or Harit Lizardmen to charge the Blood Crystal.",
                    "",
                ))
            }
            _ => MidQuestOutcome::none(),
        }
    }

    pub fn on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
        match event {
            "start" if ctx.active_npc_talk_id == GREY && !ctx.is_started() && ctx.level >= MIN_LEVEL => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    Vec::new(),
                    vec![(TEST_1, 1)],
                    0,
                    0,
                    QuestStatus::Started,
                    cond_map(1),
                ))
                .sound(SOUND_ACCEPT);
                out.with_html(page(
                    "Guild Member Grey",
                    "Complete all eight objectives on the 1st Circle test instructions.",
                    "",
                ))
            }
            "test2"
                if ctx.active_npc_talk_id == GREY
                    && ctx.is_started()
                    && ctx.level >= LICENSE_2_LEVEL
                    && ctx.has(LICENSE_1)
                    && !ctx.has(LICENSE_2)
                    && !ctx.has(TEST_2) =>
            {
                let mut takes = Vec::new();
                for r in REQUESTS.iter().filter(|r| r.license == 1) {
                    push_take_all(&mut takes, ctx, r.scroll);
                    push_take_all(&mut takes, ctx, r.target);
                }
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    takes,
                    vec![(TEST_2, 1)],
                    0,
                    0,
                    QuestStatus::Started,
                    cond_map(2),
                ))
                .sound(SOUND_MIDDLE);
                out.with_html(page(
                    "Guild Member Grey",
                    "Complete all objectives on the 2nd Circle test instructions.",
                    "",
                ))
            }
            "quit" if ctx.active_npc_talk_id == GREY && ctx.is_started() => {
                // Delegate to Abandon so an equipped Cybellin's Dagger (3471) does not fail item removal.
                let mut out = MidQuestOutcome::none();
                out.abandon(ITEMS);
                out.sound(SOUND_FINISH);
                out.with_html(page("Guild Member Grey", "Your guild membership is closed.", ""))
            }
            "tor_turn_in" if ctx.active_npc_talk_id == TOR && ctx.is_started() => {
                let Some(req) = has_active_request(ctx) else {
                    return MidQuestOutcome::none();
                };
                if ctx.count(req.target) < req.qty {
                    return MidQuestOutcome::none();
                }
                let takes = take_all(ctx, &[req.scroll, req.target]);
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    takes,
                    vec![
                        (LAUREL_PIN, 1),
                        (ADENA_ITEM_ID, ctx.scaled_adena(req.adena)),
                    ],
                    0,
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ))
                .sound(SOUND_MIDDLE);
                out.with_html(page("Guild Member Tor", "Request fulfilled. Here is your fee.", ""))
            }
            "tor_cancel" if ctx.active_npc_talk_id == TOR && ctx.is_started() => {
                let Some(req) = has_active_request(ctx) else {
                    return MidQuestOutcome::none();
                };
                let mut takes = take_all(ctx, &[req.scroll, req.target]);
                if ctx.has(LAUREL_PIN) {
                    takes.push((LAUREL_PIN, 1));
                }
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    takes,
                    Vec::new(),
                    0,
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                out.with_html(page("Guild Member Tor", "Request canceled.", ""))
            }
            "cyb_start"
                if ctx.active_npc_talk_id == CYBELLIN
                    && ctx.is_started()
                    && (ctx.has(LICENSE_1) || ctx.has(LICENSE_2))
                    && !has_live_crystal(ctx)
                    && (!ctx.has(CYBELLIN_REQUEST) || ctx.has(BLOOD_CRYSTAL_BROKEN)) =>
            {
                let takes = take_all(ctx, &[BLOOD_CRYSTAL_BROKEN]);
                let mut gives = vec![(BLOOD_CRYSTAL_1, 1)];
                if !ctx.has(CYBELLIN_DAGGER) {
                    gives.push((CYBELLIN_DAGGER, 1));
                }
                if !ctx.has(CYBELLIN_REQUEST) {
                    gives.push((CYBELLIN_REQUEST, 1));
                }
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    takes,
                    gives,
                    0,
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                out.with_html(page(
                    "Cybellin",
                    "Equip Cybellin's Dagger, hunt Leto or Harit Lizardmen, and bring back the charged Blood Crystal.",
                    "",
                ))
            }
            "cyb_reward"
                if ctx.active_npc_talk_id == CYBELLIN
                    && ctx.is_started()
                    && ctx.has(CYBELLIN_REQUEST) =>
            {
                let Some(&(crystal_id, adena)) = BLOOD_CRYSTAL_REWARDS
                    .iter()
                    .rev()
                    .find(|&&(id, _)| ctx.has(id))
                else {
                    return MidQuestOutcome::none();
                };
                let mut takes = vec![(crystal_id, 1)];
                push_take_all(&mut takes, ctx, CYBELLIN_REQUEST);
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    takes,
                    vec![(ADENA_ITEM_ID, ctx.scaled_adena(adena))],
                    0,
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ))
                .sound(SOUND_MIDDLE);
                out.with_html(page("Cybellin", "Remarkable purity. Here is your payment.", ""))
            }
            _ if ctx.active_npc_talk_id == TOR
                && ctx.is_started()
                && event.starts_with("req_")
                && has_active_request(ctx).is_none() =>
            {
                let Ok(scroll) = event["req_".len()..].parse::<i32>() else {
                    return MidQuestOutcome::none();
                };
                let Some(req) = REQUESTS.iter().find(|r| r.scroll == scroll) else {
                    return MidQuestOutcome::none();
                };
                let license = if ctx.has(LICENSE_2) {
                    2
                } else if ctx.has(LICENSE_1) {
                    1
                } else {
                    return MidQuestOutcome::none();
                };
                if req.license > license {
                    return MidQuestOutcome::none();
                }
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    Vec::new(),
                    vec![(req.scroll, 1)],
                    0,
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ))
                .sound(SOUND_ACCEPT);
                out.with_html(page(
                    "Guild Member Tor",
                    &format!("Accepted request #{}. Bring back {} trophy items.", req.scroll, req.qty),
                    "",
                ))
            }
            _ => MidQuestOutcome::none(),
        }
    }

    fn maybe_drop(
        ctx: &MidQuestContext,
        req_item: i32,
        drop_item: i32,
        limit: i64,
        qty: i64,
        chance_pct: i32,
        rng: &mut impl FnMut() -> f64,
        out: &mut MidQuestOutcome,
    ) {
        if !ctx.has(req_item) || ctx.count(drop_item) >= limit {
            return;
        }
        if chance_pct < 100 && rng_int(100, rng()) >= chance_pct {
            return;
        }
        out.give_quest_drop(drop_item, qty, limit)
            .sound(SOUND_ITEMGET);
    }

    fn maybe_spawn(
        ctx: &MidQuestContext,
        req_item: i32,
        check_missing_item: i32,
        spawn_npc: i32,
        chance_pct: i32,
        rng: &mut impl FnMut() -> f64,
        out: &mut MidQuestOutcome,
    ) {
        if !ctx.has(req_item) || (check_missing_item > 0 && ctx.has(check_missing_item)) {
            return;
        }
        if rng_int(100, rng()) < chance_pct {
            out.spawn_at_actor(spawn_npc, 180_000);
        }
    }

    pub fn on_kill(
        ctx: &MidQuestContext,
        npc_id: i32,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if !ctx.is_started() {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        match npc_id {
            // Test 1 & License 1/2 regular mobs
            269 => maybe_drop(ctx, 3741, 3783, 50, 1, 93, rng, &mut out),
            271 => {
                maybe_drop(ctx, 3741, 3783, 50, 1, 100, rng, &mut out);
                if ctx.has(TEST_1) && rng_int(10, rng()) == 0 {
                    if !ctx.has(3711) {
                        out.spawn_at_actor(5140, 180_000);
                    } else if !ctx.has(3712) {
                        out.spawn_at_actor(5141, 180_000);
                    } else if !ctx.has(3713) {
                        out.spawn_at_actor(5142, 180_000);
                    }
                }
            }
            550 => {
                maybe_drop(ctx, TEST_1, 3709, 40, 1, 75, rng, &mut out);
                if ctx.has(3732) && ctx.count(3774) < 100 {
                    let qty = if rng_int(2, rng()) == 0 { 2 } else { 1 };
                    out.give_quest_drop(3774, qty, 100).sound(SOUND_ITEMGET);
                }
            }
            552 => maybe_drop(ctx, 3733, 3775, 50, 1, 100, rng, &mut out),
            553 => {
                maybe_spawn(ctx, TEST_1, 3714, 5143, 10, rng, &mut out);
                maybe_drop(ctx, 3734, 3776, 30, 1, 50, rng, &mut out);
            }
            554 => {
                maybe_drop(ctx, 3735, 3777, 100, 2, 100, rng, &mut out);
                maybe_spawn(ctx, 3746, 3788, 5160, 10, rng, &mut out);
            }
            555 => maybe_drop(ctx, TEST_1, 3716, 30, 1, 70, rng, &mut out),
            556 => maybe_drop(ctx, 3730, 3772, 30, 1, 50, rng, &mut out),
            557 => maybe_drop(ctx, 3731, 3773, 40, 1, 80, rng, &mut out),
            558 => maybe_drop(ctx, 3748, 3790, 40, 1, 67, rng, &mut out),
            560 => {
                maybe_drop(ctx, TEST_2, 3718, 20, 1, 50, rng, &mut out);
                maybe_drop(ctx, 3749, 3791, 40, 1, 66, rng, &mut out);
            }
            561 => {
                maybe_drop(ctx, TEST_2, 3718, 20, 1, 50, rng, &mut out);
                maybe_drop(ctx, 3749, 3791, 40, 1, 75, rng, &mut out);
            }
            562 => maybe_drop(ctx, 3745, 3787, 30, 1, 50, rng, &mut out),
            563 => maybe_drop(ctx, TEST_1, 3715, 20, 1, 50, rng, &mut out),
            565 => {
                maybe_drop(ctx, 3729, 3771, 50, 1, 100, rng, &mut out);
                maybe_drop(ctx, TEST_1, 3715, 20, 1, 50, rng, &mut out);
            }
            567 => maybe_drop(ctx, 3740, 3782, 50, 1, 50, rng, &mut out),
            571 => {
                if ctx.has(TEST_2) && rng_int(10, rng()) == 0 {
                    for (item_id, spawn_id) in [
                        (3722, 5144),
                        (3723, 5145),
                        (3724, 5146),
                        (3725, 5147),
                        (3726, 5148),
                    ] {
                        if !ctx.has(item_id) {
                            out.spawn_at_actor(spawn_id, 180_000);
                            break;
                        }
                    }
                }
                maybe_drop(ctx, 3759, 3801, 30, 1, 63, rng, &mut out);
            }
            578 => {
                maybe_drop(ctx, 3727, 3769, 40, 1, 80, rng, &mut out);
                try_crystal_upgrade(ctx, rng, &mut out);
            }
            579 => {
                maybe_drop(ctx, 3727, 3769, 40, 1, 83, rng, &mut out);
                try_crystal_upgrade(ctx, rng, &mut out);
            }
            581 => {
                maybe_drop(ctx, TEST_1, 3710, 20, 1, 50, rng, &mut out);
                maybe_spawn(ctx, 3742, 3784, 5156, 10, rng, &mut out);
                try_crystal_upgrade(ctx, rng, &mut out);
            }
            582 => {
                maybe_spawn(ctx, 3739, 3781, 5157, 10, rng, &mut out);
                try_crystal_upgrade(ctx, rng, &mut out);
            }
            586 => {
                maybe_drop(ctx, 3728, 3770, 50, 1, 89, rng, &mut out);
                maybe_drop(ctx, TEST_2, 3717, 20, 1, 50, rng, &mut out);
                maybe_spawn(ctx, 3743, 3785, 5158, 10, rng, &mut out);
            }
            588 => {
                maybe_drop(ctx, 3728, 3770, 50, 1, 100, rng, &mut out);
                maybe_spawn(ctx, 3760, 3802, 5159, 10, rng, &mut out);
            }
            589 => {
                maybe_drop(ctx, 3754, 3796, 40, 1, 49, rng, &mut out);
                maybe_spawn(ctx, 3754, 0, 5149, 5, rng, &mut out);
            }
            590 => {
                maybe_drop(ctx, 3755, 3797, 40, 1, 51, rng, &mut out);
                maybe_spawn(ctx, 3755, 0, 5149, 5, rng, &mut out);
            }
            591 | 597 => maybe_drop(ctx, TEST_2, 3719, 30, 1, 75, rng, &mut out),
            592 => maybe_drop(ctx, 3756, 3798, 40, 1, 80, rng, &mut out),
            593 => maybe_drop(ctx, 3764, 3806, 20, 1, 68, rng, &mut out),
            594 => {
                maybe_drop(ctx, 3757, 3799, 40, 1, 64, rng, &mut out);
                maybe_spawn(ctx, 3757, 0, 5149, 5, rng, &mut out);
            }
            598 => maybe_drop(ctx, 3756, 3798, 40, 1, 100, rng, &mut out),
            599 => maybe_drop(ctx, 3764, 3806, 20, 1, 86, rng, &mut out),
            600 => {
                maybe_drop(ctx, 3737, 3779, 30, 1, 50, rng, &mut out);
                maybe_spawn(ctx, 3747, 3789, 5164, 10, rng, &mut out);
            }
            601 => maybe_drop(ctx, 3738, 3780, 40, 1, 62, rng, &mut out),
            602 => maybe_drop(ctx, 3738, 3780, 40, 1, 80, rng, &mut out),
            603 => maybe_drop(ctx, 3744, 3786, 30, 1, 50, rng, &mut out),
            631 => maybe_drop(ctx, 3736, 3778, 50, 1, 100, rng, &mut out),
            632 => maybe_drop(ctx, 3736, 3778, 50, 1, 93, rng, &mut out),
            633 => maybe_drop(ctx, 3750, 3792, 50, 1, 53, rng, &mut out),
            634 => {
                maybe_drop(ctx, 3750, 3792, 50, 1, 99, rng, &mut out);
                maybe_spawn(ctx, 3761, 3803, 5161, 10, rng, &mut out);
            }
            639 => {
                maybe_drop(ctx, 3762, 3804, 40, 1, 86, rng, &mut out);
                maybe_spawn(ctx, 3762, 0, 5149, 5, rng, &mut out);
            }
            641 | 642 => {
                maybe_drop(ctx, 3751, 3793, 40, 1, 88, rng, &mut out);
                try_crystal_upgrade(ctx, rng, &mut out);
            }
            643 => {
                maybe_drop(ctx, 3751, 3793, 40, 1, 91, rng, &mut out);
                try_crystal_upgrade(ctx, rng, &mut out);
            }
            659 => maybe_drop(ctx, 3766, 3808, 20, 1, 73, rng, &mut out),
            660 => maybe_drop(ctx, TEST_2, 3721, 20, 1, 50, rng, &mut out),
            661 => {
                maybe_drop(ctx, 3752, 3794, 20, 1, 50, rng, &mut out);
                maybe_spawn(ctx, 3752, 0, 5149, 5, rng, &mut out);
            }
            662 => {
                maybe_drop(ctx, 3752, 3794, 20, 1, 52, rng, &mut out);
                maybe_spawn(ctx, 3752, 0, 5149, 5, rng, &mut out);
                maybe_spawn(ctx, 3767, 3809, 5162, 10, rng, &mut out);
            }
            664 => maybe_drop(ctx, 3763, 3805, 20, 1, 77, rng, &mut out),
            667 => maybe_drop(ctx, 3753, 3795, 30, 1, 90, rng, &mut out),
            675 => maybe_drop(ctx, TEST_2, 3720, 20, 1, 50, rng, &mut out),
            676 => maybe_drop(ctx, 3768, 3810, 10, 1, 64, rng, &mut out),
            682 => maybe_drop(ctx, 3758, 3800, 30, 1, 70, rng, &mut out),
            683 => maybe_drop(ctx, 3758, 3800, 30, 1, 85, rng, &mut out),
            684 => maybe_drop(ctx, 3758, 3800, 30, 1, 90, rng, &mut out),
            686 => maybe_spawn(ctx, 3765, 3807, 5163, 10, rng, &mut out),
            // Quest-spawned targets (100% trophy drop)
            5140 => maybe_drop(ctx, TEST_1, 3711, 1, 1, 100, rng, &mut out),
            5141 => maybe_drop(ctx, TEST_1, 3712, 1, 1, 100, rng, &mut out),
            5142 => maybe_drop(ctx, TEST_1, 3713, 1, 1, 100, rng, &mut out),
            5143 => maybe_drop(ctx, TEST_1, 3714, 1, 1, 100, rng, &mut out),
            5144 => maybe_drop(ctx, TEST_2, 3722, 1, 1, 100, rng, &mut out),
            5145 => maybe_drop(ctx, TEST_2, 3723, 1, 1, 100, rng, &mut out),
            5146 => maybe_drop(ctx, TEST_2, 3724, 1, 1, 100, rng, &mut out),
            5147 => maybe_drop(ctx, TEST_2, 3725, 1, 1, 100, rng, &mut out),
            5148 => maybe_drop(ctx, TEST_2, 3726, 1, 1, 100, rng, &mut out),
            5149 => {
                maybe_drop(ctx, 3754, 3796, 40, 5, 100, rng, &mut out);
                maybe_drop(ctx, 3755, 3797, 40, 5, 100, rng, &mut out);
                maybe_drop(ctx, 3757, 3799, 40, 5, 100, rng, &mut out);
                maybe_drop(ctx, 3762, 3804, 40, 5, 100, rng, &mut out);
                maybe_drop(ctx, 3752, 3794, 20, 3, 100, rng, &mut out);
            }
            5156 => maybe_drop(ctx, 3742, 3784, 1, 1, 100, rng, &mut out),
            5157 => maybe_drop(ctx, 3739, 3781, 1, 1, 100, rng, &mut out),
            5158 => maybe_drop(ctx, 3743, 3785, 1, 1, 100, rng, &mut out),
            5159 => maybe_drop(ctx, 3760, 3802, 1, 1, 100, rng, &mut out),
            5160 => maybe_drop(ctx, 3746, 3788, 1, 1, 100, rng, &mut out),
            5161 => maybe_drop(ctx, 3761, 3803, 1, 1, 100, rng, &mut out),
            5162 => maybe_drop(ctx, 3767, 3809, 1, 1, 100, rng, &mut out),
            5163 => maybe_drop(ctx, 3765, 3807, 1, 1, 100, rng, &mut out),
            5164 => maybe_drop(ctx, 3747, 3789, 1, 1, 100, rng, &mut out),
            _ => {}
        }
        out
    }
}

// =========================================================================
// Q336: Coins of Magic (Warehouse Keeper Sorint 7232 + Bernard 7702 + 9 traders, lv 40+)
// =========================================================================
mod q336 {
    use super::*;

    pub const ID: i32 = 336;
    pub const MIN_LEVEL: i32 = 40;
    const SORINT: i32 = 7232;
    const BERNARD: i32 = 7702;
    const PANO: i32 = 7078;
    const COLLOB: i32 = 7092;
    const RAPIN: i32 = 7165;
    const HAGGER: i32 = 7183;
    const STAN: i32 = 7200;
    const LORAIN: i32 = 7673;
    const DUNING: i32 = 7688;
    const PAGE: i32 = 7696;
    const FERRIS: i32 = 7847;

    const NPCS: &[i32] = &[
        SORINT, BERNARD, PANO, COLLOB, RAPIN, HAGGER, STAN, LORAIN, DUNING, PAGE, FERRIS,
    ];
    const START_NPCS: &[i32] = &[SORINT];
    const MOBS: &[i32] = &[
        146, 161, 235, 240, 245, 276, 279, 280, 284, 568, 569, 572, 575, 576, 583, 584, 585, 587,
        604, 644, 645, 663, 678, 685,
    ];

    const GOLD_WYVERN: i32 = 3482;
    const SILVER_UNICORN: i32 = 3490;
    const BLOOD_MEDUSA: i32 = 3472;
    const COIN_DIAGRAM: i32 = 3811;
    const KALDIS_GOLD_DRAGON: i32 = 3812;
    const MEMBER_1: i32 = 3813;
    const MEMBER_2: i32 = 3814;
    const MEMBER_3: i32 = 3815;

    const GRADE_2_COINS: &[(i32, i64)] = &[
        (3475, 1),
        (3473, 1),
        (3483, 1),
        (3485, 1),
        (3491, 1),
        (3494, 1),
    ];
    const GRADE_1_COINS: &[(i32, i64)] = &[
        (3474, 1),
        (3476, 1),
        (3484, 1),
        (3486, 1),
        (3495, 1),
        (3492, 1),
    ];

    const ITEMS: &[i32] = &[COIN_DIAGRAM, KALDIS_GOLD_DRAGON, MEMBER_1, MEMBER_2, MEMBER_3];

    struct PrizeSpec {
        key: &'static str,
        label: &'static str,
        item_id: i32,
        cost: &'static [(i32, i64)],
    }

    const PRIZES: &[PrizeSpec] = &[
        PrizeSpec { key: "p206", label: "Demon's Staff", item_id: 206, cost: &[(3478, 1), (3493, 1), (3486, 13)] },
        PrizeSpec { key: "p233", label: "Dark Screamer", item_id: 233, cost: &[(3487, 1), (3477, 1), (3492, 1), (3484, 1)] },
        PrizeSpec { key: "p303", label: "Widow Maker", item_id: 303, cost: &[(3496, 1), (3481, 1), (3476, 1), (3474, 2)] },
        PrizeSpec { key: "p132", label: "Sword of Limit", item_id: 132, cost: &[(3481, 1), (3493, 1), (3477, 1), (3495, 1)] },
        PrizeSpec { key: "p2435", label: "Demon's Boots", item_id: 2435, cost: &[(3488, 1)] },
        PrizeSpec { key: "p472", label: "Demon's Stockings", item_id: 472, cost: &[(3497, 1), (3492, 1)] },
        PrizeSpec { key: "p2459", label: "Demon's Gloves", item_id: 2459, cost: &[(3488, 1)] },
        PrizeSpec { key: "p2414", label: "Full Plate Helmet", item_id: 2414, cost: &[(3479, 1), (3484, 1), (3486, 1)] },
        PrizeSpec { key: "p852", label: "Moonstone Earring", item_id: 852, cost: &[(3480, 2), (3485, 2), (3475, 2), (3483, 3)] },
        PrizeSpec { key: "p855", label: "Nassen's Earring", item_id: 855, cost: &[(3480, 7), (3483, 5), (3475, 5), (3494, 5)] },
        PrizeSpec { key: "p886", label: "Ring of Binding", item_id: 886, cost: &[(3489, 5), (3494, 4), (3485, 4), (3475, 4)] },
        PrizeSpec { key: "p916", label: "Necklace of Protection", item_id: 916, cost: &[(3498, 5), (3491, 3), (3483, 3), (3475, 3)] },
    ];

    struct TraderSpec {
        npc: i32,
        name: &'static str,
        min_grade: i32,
        rare_coin: i32,
        std_coins: [i32; 3],
        direct_cost: &'static [(i32, i64)],
        stake_1: &'static [(i32, i64)],
        stake_5: &'static [(i32, i64)],
        stake_10: &'static [(i32, i64)],
    }

    const TRADERS: &[TraderSpec] = &[
        TraderSpec {
            npc: PANO, name: "Grocer Pano", min_grade: 1, rare_coin: 3496, std_coins: [3481, 3493, 3477],
            direct_cost: &[(3492, 5), (3495, 5)],
            stake_1: &[(3492, 4), (3495, 4)], stake_5: &[(3492, 8), (3495, 8)], stake_10: &[(3492, 9), (3495, 9)],
        },
        TraderSpec {
            npc: COLLOB, name: "Warehouse Keeper Collob", min_grade: 1, rare_coin: 3487, std_coins: [3481, 3493, 3477],
            direct_cost: &[(3486, 5), (3484, 5)],
            stake_1: &[(3486, 4), (3484, 4)], stake_5: &[(3486, 8), (3484, 8)], stake_10: &[(3486, 9), (3484, 9)],
        },
        TraderSpec {
            npc: FERRIS, name: "Head Blacksmith Ferris", min_grade: 1, rare_coin: 3478, std_coins: [3481, 3493, 3477],
            direct_cost: &[(3474, 5), (3476, 5)],
            stake_1: &[(3474, 4), (3476, 4)], stake_5: &[(3474, 8), (3476, 8)], stake_10: &[(3474, 9), (3476, 9)],
        },
        TraderSpec {
            npc: RAPIN, name: "Trader Ralford", min_grade: 2, rare_coin: 3479, std_coins: [3495, 3492, 3486],
            direct_cost: &[(3473, 5), (3475, 5)],
            stake_1: &[(3473, 3), (3475, 3)], stake_5: &[(3473, 7), (3475, 7)], stake_10: &[(3473, 9), (3475, 9)],
        },
        TraderSpec {
            npc: STAN, name: "Guard Stan", min_grade: 2, rare_coin: 3497, std_coins: [3492, 3474, 3484],
            direct_cost: &[(3491, 5), (3494, 5)],
            stake_1: &[(3491, 3), (3494, 3)], stake_5: &[(3491, 7), (3494, 7)], stake_10: &[(3491, 9), (3494, 9)],
        },
        TraderSpec {
            npc: DUNING, name: "Blacksmith Duning", min_grade: 2, rare_coin: 3488, std_coins: [3495, 3476, 3484],
            direct_cost: &[(3485, 5), (3483, 5)],
            stake_1: &[(3485, 3), (3483, 3)], stake_5: &[(3485, 7), (3483, 7)], stake_10: &[(3485, 9), (3483, 9)],
        },
        TraderSpec {
            npc: HAGGER, name: "Warehouse Keeper Hagger", min_grade: 3, rare_coin: 3498, std_coins: [3473, 3494, 3485],
            direct_cost: &[(SILVER_UNICORN, 10)],
            stake_1: &[(SILVER_UNICORN, 4)], stake_5: &[(SILVER_UNICORN, 8)], stake_10: &[(SILVER_UNICORN, 9)],
        },
        TraderSpec {
            npc: LORAIN, name: "Researcher Lorain", min_grade: 3, rare_coin: 3489, std_coins: [3475, 3494, 3483],
            direct_cost: &[(GOLD_WYVERN, 10)],
            stake_1: &[(GOLD_WYVERN, 4)], stake_5: &[(GOLD_WYVERN, 8)], stake_10: &[(GOLD_WYVERN, 9)],
        },
        TraderSpec {
            npc: PAGE, name: "Magister Page", min_grade: 3, rare_coin: 3480, std_coins: [3473, 3491, 3483],
            direct_cost: &[(BLOOD_MEDUSA, 10)],
            stake_1: &[(BLOOD_MEDUSA, 4)], stake_5: &[(BLOOD_MEDUSA, 8)], stake_10: &[(BLOOD_MEDUSA, 9)],
        },
    ];

    const TRADER_NPC_IDS: &[i32] = &[
        PANO, COLLOB, FERRIS, RAPIN, STAN, DUNING, HAGGER, LORAIN, PAGE,
    ];

    pub const META: MidQuestMeta = standard_meta(
        ID,
        "Coins of Magic",
        NPCS,
        START_NPCS,
        MOBS,
        ITEMS,
        &[],
        false,
    );

    pub fn event_npcs(event: &str) -> MidEventNpcs {
        if matches!(event, "start" | "up_2" | "up_1" | "quit") || PRIZES.iter().any(|p| p.key == event) {
            MidEventNpcs::One(SORINT)
        } else if event == "bernard_hint" {
            MidEventNpcs::One(BERNARD)
        } else if event.starts_with("dx_") || event.starts_with("gm_") {
            MidEventNpcs::Many(TRADER_NPC_IDS)
        } else {
            MidEventNpcs::None
        }
    }

    fn member_grade(ctx: &MidQuestContext) -> Option<i32> {
        if ctx.has(MEMBER_1) {
            Some(1)
        } else if ctx.has(MEMBER_2) {
            Some(2)
        } else if ctx.has(MEMBER_3) {
            Some(3)
        } else {
            None
        }
    }

    fn has_membership(ctx: &MidQuestContext) -> bool {
        member_grade(ctx).is_some()
    }

    fn can_use_trader(ctx: &MidQuestContext, tr: &TraderSpec) -> bool {
        member_grade(ctx).is_some_and(|g| g <= tr.min_grade)
    }

    fn can_afford(ctx: &MidQuestContext, cost: &[(i32, i64)]) -> bool {
        cost.iter().all(|&(id, need)| ctx.count(id) >= need)
    }

    pub fn on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
        if npc_id == SORINT {
            if !ctx.is_started() {
                if ctx.level < MIN_LEVEL {
                    return MidQuestOutcome::html_only(page(
                        "Warehouse Keeper Sorint",
                        "Come back at level 40 to join the Coin Collectors Club.",
                        "",
                    ));
                }
                return MidQuestOutcome::html_only(page(
                    "Warehouse Keeper Sorint",
                    "Bring me a Kaldis Gold Dragon from the Harit Lizardmen to earn Membership Level 3.",
                    &link(ID, "start", "Join the Coin Collectors Club"),
                ));
            }
            if !has_membership(ctx) {
                if ctx.has(KALDIS_GOLD_DRAGON) {
                    let takes = take_all(ctx, &[COIN_DIAGRAM, KALDIS_GOLD_DRAGON]);
                    let mut out = MidQuestOutcome::none();
                    out.apply_step(step(
                        takes,
                        vec![(MEMBER_3, 1)],
                        0,
                        0,
                        QuestStatus::Started,
                        cond_map(3),
                    ))
                    .sound(SOUND_MIDDLE);
                    return out.with_html(page(
                        "Warehouse Keeper Sorint",
                        "Splendid! You now hold Coin Collector Membership Level 3.",
                        &link(ID, "quit", "Leave the club"),
                    ));
                }
                return MidQuestOutcome::html_only(page(
                    "Warehouse Keeper Sorint",
                    "Speak with Guild President Bernard in Hunters Village about the Kaldis Gold Dragon.",
                    &link(ID, "quit", "Quit quest"),
                ));
            }
            let mut actions = String::new();
            if ctx.has(MEMBER_3) && can_afford(ctx, GRADE_2_COINS) {
                actions.push_str(&link(ID, "up_2", "Upgrade to Membership Level 2"));
                actions.push_str("<br>");
            } else if ctx.has(MEMBER_2) && can_afford(ctx, GRADE_1_COINS) {
                actions.push_str(&link(ID, "up_1", "Upgrade to Membership Level 1"));
                actions.push_str("<br>");
            }
            for p in PRIZES {
                if can_afford(ctx, p.cost) {
                    actions.push_str(&link(ID, p.key, &format!("Claim {}", p.label)));
                    actions.push_str("<br>");
                }
            }
            actions.push_str(&link(ID, "quit", "Leave the club"));
            return MidQuestOutcome::html_only(page(
                "Warehouse Keeper Sorint",
                "Trade coins with club members across Aden or redeem rare sets here.",
                &actions,
            ));
        }
        if npc_id == BERNARD && ctx.is_started() && !has_membership(ctx) && ctx.has(COIN_DIAGRAM) {
            return MidQuestOutcome::html_only(page(
                "Guild President Bernard",
                "Harit Lizardman Shamans and Matriarchs carry the Kaldis Gold Dragon.",
                &link(ID, "bernard_hint", "I will hunt the Harit Lizardmen"),
            ));
        }
        if let Some(tr) = TRADERS.iter().find(|t| t.npc == npc_id)
            && ctx.is_started()
            && can_use_trader(ctx, tr)
        {
            let mut actions = String::new();
            for &coin in &tr.std_coins {
                actions.push_str(&link(
                    ID,
                    &format!("dx_{coin}"),
                    &format!("Direct exchange for coin #{coin}"),
                ));
                actions.push_str("<br>");
            }
            actions.push_str(&link(
                ID,
                &format!("gm_1_{}", tr.rare_coin),
                &format!("Play for 1x rare coin #{}", tr.rare_coin),
            ));
            actions.push_str("<br>");
            actions.push_str(&link(
                ID,
                &format!("gm_5_{}", tr.rare_coin),
                &format!("Play for 5x rare coin #{}", tr.rare_coin),
            ));
            actions.push_str("<br>");
            actions.push_str(&link(
                ID,
                &format!("gm_10_{}", tr.rare_coin),
                &format!("Play for 10x rare coin #{}", tr.rare_coin),
            ));
            return MidQuestOutcome::html_only(page(
                tr.name,
                "Exchange coins directly or risk coins in the guessing game for my rare coin.",
                &actions,
            ));
        }
        MidQuestOutcome::none()
    }

    pub fn on_event(
        ctx: &MidQuestContext,
        event: &str,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        let actor_npc = ctx.active_npc_talk_id;
        match event {
            "start" if actor_npc == SORINT && !ctx.is_started() && ctx.level >= MIN_LEVEL => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    Vec::new(),
                    vec![(COIN_DIAGRAM, 1)],
                    0,
                    0,
                    QuestStatus::Started,
                    cond_map(1),
                ))
                .sound(SOUND_ACCEPT);
                out.with_html(page(
                    "Warehouse Keeper Sorint",
                    "Bring this diagram to Guild President Bernard in Hunters Village.",
                    "",
                ))
            }
            "bernard_hint" if actor_npc == BERNARD && ctx.is_started() && !has_membership(ctx) => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    Vec::new(),
                    Vec::new(),
                    0,
                    0,
                    QuestStatus::Started,
                    cond_map(2),
                ))
                .sound(SOUND_MIDDLE);
                out.with_html(page(
                    "Guild President Bernard",
                    "Defeat Harit Lizardman Shamans and Matriarchs until the Kaldis Gold Dragon drops.",
                    "",
                ))
            }
            "up_2" if actor_npc == SORINT && ctx.is_started() && ctx.has(MEMBER_3) && can_afford(ctx, GRADE_2_COINS) => {
                let mut takes = vec![(MEMBER_3, 1)];
                takes.extend_from_slice(GRADE_2_COINS);
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    takes,
                    vec![(MEMBER_2, 1)],
                    0,
                    0,
                    QuestStatus::Started,
                    cond_map(3),
                ))
                .sound(SOUND_MIDDLE);
                out.with_html(page("Warehouse Keeper Sorint", "Promoted to Membership Level 2.", ""))
            }
            "up_1" if actor_npc == SORINT && ctx.is_started() && ctx.has(MEMBER_2) && can_afford(ctx, GRADE_1_COINS) => {
                let mut takes = vec![(MEMBER_2, 1)];
                takes.extend_from_slice(GRADE_1_COINS);
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    takes,
                    vec![(MEMBER_1, 1)],
                    0,
                    0,
                    QuestStatus::Started,
                    cond_map(3),
                ))
                .sound(SOUND_MIDDLE);
                out.with_html(page("Warehouse Keeper Sorint", "Promoted to Membership Level 1.", ""))
            }
            "quit" if actor_npc == SORINT && ctx.is_started() => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    take_all(ctx, ITEMS),
                    Vec::new(),
                    0,
                    0,
                    QuestStatus::Created,
                    BTreeMap::new(),
                ))
                .sound(SOUND_FINISH);
                out.with_html(page("Warehouse Keeper Sorint", "Your membership has been revoked.", ""))
            }
            _ if actor_npc == SORINT && ctx.is_started() && has_membership(ctx) => {
                let Some(prize) = PRIZES.iter().find(|p| p.key == event) else {
                    return MidQuestOutcome::none();
                };
                if !can_afford(ctx, prize.cost) {
                    return MidQuestOutcome::html_only(page(
                        "Warehouse Keeper Sorint",
                        "You lack the required coins for that prize.",
                        "",
                    ));
                }
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    prize.cost.to_vec(),
                    vec![(prize.item_id, 1)],
                    0,
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ))
                .sound(SOUND_MIDDLE);
                out.with_html(page(
                    "Warehouse Keeper Sorint",
                    &format!("Enjoy your {}.", prize.label),
                    "",
                ))
            }
            _ if ctx.is_started() && event.starts_with("dx_") => {
                let Some(tr) = TRADERS.iter().find(|t| t.npc == actor_npc) else {
                    return MidQuestOutcome::none();
                };
                if !can_use_trader(ctx, tr) {
                    return MidQuestOutcome::none();
                }
                let Ok(coin_id) = event["dx_".len()..].parse::<i32>() else {
                    return MidQuestOutcome::none();
                };
                if !tr.std_coins.contains(&coin_id) || !can_afford(ctx, tr.direct_cost) {
                    return MidQuestOutcome::none();
                }
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    tr.direct_cost.to_vec(),
                    vec![(coin_id, 1)],
                    0,
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ))
                .sound(SOUND_ITEMGET);
                out.with_html(page(tr.name, "Pleasure trading with you.", ""))
            }
            _ if ctx.is_started() && event.starts_with("gm_") => {
                let Some(tr) = TRADERS.iter().find(|t| t.npc == actor_npc) else {
                    return MidQuestOutcome::none();
                };
                if !can_use_trader(ctx, tr) {
                    return MidQuestOutcome::none();
                }
                let rest = &event["gm_".len()..];
                let Some((tier, target_str)) = rest.split_once('_') else {
                    return MidQuestOutcome::none();
                };
                let Ok(target_coin) = target_str.parse::<i32>() else {
                    return MidQuestOutcome::none();
                };
                if target_coin != tr.rare_coin {
                    return MidQuestOutcome::none();
                }
                let (qty, stake, win_slots) = match tier {
                    "1" => (1_i64, tr.stake_1, 3_i32),
                    "5" => (5_i64, tr.stake_5, 2_i32),
                    "10" => (10_i64, tr.stake_10, 1_i32),
                    _ => return MidQuestOutcome::none(),
                };
                if !can_afford(ctx, stake) {
                    return MidQuestOutcome::html_only(page(
                        tr.name,
                        "You do not have enough coins to place that wager.",
                        "",
                    ));
                }
                // 3-slot 3-color sequence (27 permutations); higher payout tiers allow fewer guesses.
                let won = rng_int(27, rng()) < win_slots;
                let gives = if won { vec![(target_coin, qty)] } else { Vec::new() };
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    stake.to_vec(),
                    gives,
                    0,
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                if won {
                    out.sound(SOUND_MIDDLE);
                    out.with_html(page(tr.name, "A sharp eye! Here is your rare coin.", ""))
                } else {
                    out.with_html(page(tr.name, "Not this time. Better luck next round.", ""))
                }
            }
            _ => MidQuestOutcome::none(),
        }
    }

    pub fn on_kill(
        ctx: &MidQuestContext,
        npc_id: i32,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if !ctx.is_started() {
            return MidQuestOutcome::none();
        }
        if matches!(npc_id, 644 | 645) {
            if ctx.cond() == 2 && !ctx.has(KALDIS_GOLD_DRAGON) {
                let mut out = MidQuestOutcome::none();
                out.give_quest_drop(KALDIS_GOLD_DRAGON, 1, 1)
                    .sound(SOUND_MIDDLE);
                return out;
            }
            return MidQuestOutcome::none();
        }
        if !has_membership(ctx) {
            return MidQuestOutcome::none();
        }
        let (denom, coin) = match npc_id {
            146 | 235 | 240 | 245 | 276 | 279 | 280 | 284 | 583 => (5, GOLD_WYVERN),
            161 | 568 | 569 | 572 | 575 | 576 | 685 => (7, SILVER_UNICORN),
            584 | 585 | 587 | 604 | 663 | 678 => (10, BLOOD_MEDUSA),
            _ => return MidQuestOutcome::none(),
        };
        if rng_int(denom, rng()) != 0 {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.give_item(coin, 1).sound(SOUND_ITEMGET);
        out
    }
}

// =========================================================================
// Q338: Alligator Hunter (Trader Enverun, 7892, lv 40+)
// =========================================================================
mod q338 {
    use super::*;

    pub const ID: i32 = 338;
    pub const MIN_LEVEL: i32 = 40;
    const ENVERUN: i32 = 7892;
    const NPCS: &[i32] = &[ENVERUN];
    const MOBS: &[i32] = &[135];
    const LEATHER: i32 = 4337;
    const LEATHER_BB: i32 = 4338;
    const LEATHER_JW: i32 = 4339;
    const ITEMS: &[i32] = &[LEATHER, LEATHER_BB, LEATHER_JW];

    pub const META: MidQuestMeta = standard_meta(
        ID,
        "Alligator Hunter",
        NPCS,
        NPCS,
        MOBS,
        ITEMS,
        &[],
        true,
    );

    pub fn event_npcs(event: &str) -> MidEventNpcs {
        if matches!(event, "start" | "turn_in" | "quit") {
            MidEventNpcs::One(ENVERUN)
        } else {
            MidEventNpcs::None
        }
    }

    pub fn on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
        if npc_id != ENVERUN {
            return MidQuestOutcome::none();
        }
        if !ctx.is_started() {
            if ctx.level < MIN_LEVEL {
                return MidQuestOutcome::html_only(page(
                    "Trader Enverun",
                    "Return once you reach level 40.",
                    "",
                ));
            }
            return MidQuestOutcome::html_only(page(
                "Trader Enverun",
                "Bring me Alligator Leather from the crocodiles on Alligator Island.",
                &link(ID, "start", "Accept Alligator Hunter"),
            ));
        }
        let c1 = ctx.count(LEATHER);
        let c2 = ctx.count(LEATHER_BB);
        let c3 = ctx.count(LEATHER_JW);
        if c1 == 0 && c2 == 0 && c3 == 0 {
            return MidQuestOutcome::html_only(page(
                "Trader Enverun",
                "Hunt crocodiles on Alligator Island and bring me their pelts.",
                &link(ID, "quit", "Quit quest"),
            ));
        }
        let actions = format!(
            "{}<br>{}",
            link(ID, "turn_in", "Sell alligator pelts"),
            link(ID, "quit", "Quit quest"),
        );
        MidQuestOutcome::html_only(page(
            "Trader Enverun",
            &format!("You carry {c1} alligator pelts (plus {c2} blue-back, {c3} jewel-spotted)."),
            &actions,
        ))
    }

    pub fn on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
        if ctx.active_npc_talk_id != ENVERUN {
            return MidQuestOutcome::none();
        }
        match event {
            "start" if !ctx.is_started() && ctx.level >= MIN_LEVEL => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, cond_map(1)))
                    .sound(SOUND_ACCEPT);
                out.with_html(page("Trader Enverun", "Good hunting on Alligator Island.", ""))
            }
            "turn_in" if ctx.is_started() => {
                let c1 = ctx.count(LEATHER);
                let c2 = ctx.count(LEATHER_BB);
                let c3 = ctx.count(LEATHER_JW);
                if c1 <= 0 && c2 <= 0 && c3 <= 0 {
                    return MidQuestOutcome::none();
                }
                let bonus = if c1 >= 10 { 3430_i64 } else { 0 };
                let adena = bonus
                    .saturating_add(c1.saturating_mul(60))
                    .saturating_add(c2.saturating_mul(900))
                    .saturating_add(c3.saturating_mul(5500));
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    take_all(ctx, ITEMS),
                    vec![(ADENA_ITEM_ID, ctx.scaled_adena(adena))],
                    0,
                    0,
                    QuestStatus::Started,
                    cond_map(1),
                ));
                out.with_html(page("Trader Enverun", "Top-grade hides. Bring more anytime.", ""))
            }
            "quit" if ctx.is_started() => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    take_all(ctx, ITEMS),
                    Vec::new(),
                    0,
                    0,
                    QuestStatus::Created,
                    BTreeMap::new(),
                ))
                .sound(SOUND_FINISH);
                out.with_html(page("Trader Enverun", "Come back if you want work.", ""))
            }
            _ => MidQuestOutcome::none(),
        }
    }

    pub fn on_kill(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
        if !ctx.is_started() || npc_id != 135 {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.give_item(LEATHER, 1).sound(SOUND_ITEMGET);
        out
    }
}

// =========================================================================
// Q343: Under the Shadow of the Ivory Tower (Cema 7834, Icarus 7835, Masha 7934, Trumpin 7935, lv 40+ Mystic)
// =========================================================================
mod q343 {
    use super::*;

    pub const ID: i32 = 343;
    pub const MIN_LEVEL: i32 = 40;
    const CEMA: i32 = 7834;
    const ICARUS: i32 = 7835;
    const MASHA: i32 = 7934;
    const TRUMPIN: i32 = 7935;
    const NPCS: &[i32] = &[CEMA, ICARUS, MASHA, TRUMPIN];
    const START_NPCS: &[i32] = &[CEMA];
    const MOBS: &[i32] = &[563, 564, 565, 566];
    const NEBULITE_ORB: i32 = 4364;
    const ECTOPLASM_LIQUEUR: i32 = 4365;
    const ITEMS: &[i32] = &[NEBULITE_ORB, ECTOPLASM_LIQUEUR];

    const MAGE_CLASSES: &[i32] = &[
        10, 11, 12, 13, 14, 15, 16, 17, 25, 26, 27, 28, 29, 30, 38, 39, 40, 41, 42, 43, 49, 50,
        51, 52, 94, 95, 96, 97, 98, 103, 104, 105, 110, 111, 112, 115, 116,
    ];

    pub fn is_mage_class(class_id: i32) -> bool {
        MAGE_CLASSES.contains(&class_id)
    }

    pub const META: MidQuestMeta = standard_meta(
        ID,
        "Under the Shadow of the Ivory Tower",
        NPCS,
        START_NPCS,
        MOBS,
        ITEMS,
        &[],
        true,
    );

    const CEMA_TRADES: &[(&str, &str, i64, i32, i64)] = &[
        ("trade_734", "10 Orbs -> Haste Potion", 10, 734, 1),
        ("trade_737", "15 Orbs -> Scroll of Resurrection", 15, 737, 1),
        ("trade_735", "20 Orbs -> Greater Swift Attack Potion", 20, 735, 1),
        ("trade_2508", "20 Orbs -> 10 Cursed Bones", 20, 2508, 10),
        ("trade_956", "100 Orbs -> Scroll: Enchant Armor (D)", 100, 956, 1),
        ("trade_952", "400 Orbs -> Scroll: Enchant Armor (C)", 400, 952, 1),
        ("trade_4365", "200 Orbs -> Ectoplasm Liqueur", 200, ECTOPLASM_LIQUEUR, 1),
    ];

    pub fn event_npcs(event: &str) -> MidEventNpcs {
        if matches!(event, "start" | "sell_orbs" | "quit") || CEMA_TRADES.iter().any(|t| t.0 == event) {
            MidEventNpcs::One(CEMA)
        } else if event == "icarus_drink" {
            MidEventNpcs::One(ICARUS)
        } else if matches!(event, "masha_start" | "masha_rock" | "masha_scissors" | "masha_paper") {
            MidEventNpcs::One(MASHA)
        } else if matches!(event, "trumpin_flip" | "trumpin_heads" | "trumpin_tails" | "trumpin_cash") {
            MidEventNpcs::One(TRUMPIN)
        } else {
            MidEventNpcs::None
        }
    }

    pub fn on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
        match npc_id {
            CEMA => {
                if !ctx.is_started() {
                    if !is_mage_class(ctx.class_id) {
                        return MidQuestOutcome::html_only(page(
                            "Magic Trader Cema",
                            "Only mystic classes can handle Nebulite Orbs safely.",
                            "",
                        ));
                    }
                    if ctx.level < MIN_LEVEL {
                        return MidQuestOutcome::html_only(page(
                            "Magic Trader Cema",
                            "Return when you reach level 40.",
                            "",
                        ));
                    }
                    return MidQuestOutcome::html_only(page(
                        "Magic Trader Cema",
                        "Collect Nebulite Orbs from monsters in the Ivory Tower crater.",
                        &link(ID, "start", "Accept Under the Shadow of the Ivory Tower"),
                    ));
                }
                let orbs = ctx.count(NEBULITE_ORB);
                let mut actions = String::new();
                if orbs > 0 {
                    actions.push_str(&link(ID, "sell_orbs", "Sell all Nebulite Orbs (120 Adena each)"));
                    actions.push_str("<br>");
                    for &(ev, label, cost, _, _) in CEMA_TRADES {
                        if orbs >= cost {
                            actions.push_str(&link(ID, ev, label));
                            actions.push_str("<br>");
                        }
                    }
                }
                actions.push_str(&link(ID, "quit", "Quit quest"));
                MidQuestOutcome::html_only(page(
                    "Magic Trader Cema",
                    &format!("You hold {orbs} Nebulite Orbs."),
                    &actions,
                ))
            }
            ICARUS if ctx.is_started() => {
                if ctx.has(ECTOPLASM_LIQUEUR) {
                    MidQuestOutcome::html_only(page(
                        "Lich King Icarus",
                        "Hand over that Ectoplasm Liqueur and receive a random reward.",
                        &link(ID, "icarus_drink", "Give Ectoplasm Liqueur"),
                    ))
                } else {
                    MidQuestOutcome::html_only(page(
                        "Lich King Icarus",
                        "Bring me Ectoplasm Liqueur from Cema if you want a trade.",
                        "",
                    ))
                }
            }
            MASHA if ctx.is_started() => {
                let played = ctx.get_int("masha_plays");
                let rps = ctx.get_int("masha_rps");
                if rps > 0 {
                    let actions = format!(
                        "{}<br>{}<br>{}",
                        link(ID, "masha_rock", "Play Rock"),
                        link(ID, "masha_scissors", "Play Scissors"),
                        link(ID, "masha_paper", "Play Paper"),
                    );
                    return MidQuestOutcome::html_only(page(
                        "Collector Masha",
                        "Choose your move!",
                        &actions,
                    ));
                }
                if played >= 25 {
                    return MidQuestOutcome::html_only(page(
                        "Collector Masha",
                        "That is enough games for now.",
                        "",
                    ));
                }
                if ctx.count(NEBULITE_ORB) >= 10 {
                    MidQuestOutcome::html_only(page(
                        "Collector Masha",
                        "Wager 10 Nebulite Orbs at Rock-Paper-Scissors?",
                        &link(ID, "masha_start", "Wager 10 Nebulite Orbs"),
                    ))
                } else {
                    MidQuestOutcome::html_only(page(
                        "Collector Masha",
                        "Bring at least 10 Nebulite Orbs to play.",
                        "",
                    ))
                }
            }
            TRUMPIN if ctx.is_started() => {
                let streak = ctx.get_int("trumpin_streak");
                let active = ctx.get_int("trumpin_active") != 0;
                if active {
                    let mut actions = format!(
                        "{}<br>{}",
                        link(ID, "trumpin_heads", "Call Heads"),
                        link(ID, "trumpin_tails", "Call Tails"),
                    );
                    if streak > 0 {
                        actions.push_str("<br>");
                        actions.push_str(&link(ID, "trumpin_cash", "Cash out winnings"));
                    }
                    return MidQuestOutcome::html_only(page(
                        "Collector Trumpin",
                        &format!("Current winning streak: {streak}."),
                        &actions,
                    ));
                }
                if ctx.count(NEBULITE_ORB) >= 10 {
                    MidQuestOutcome::html_only(page(
                        "Collector Trumpin",
                        "Flip a coin for 10 Nebulite Orbs?",
                        &link(ID, "trumpin_flip", "Bet 10 Nebulite Orbs"),
                    ))
                } else {
                    MidQuestOutcome::html_only(page(
                        "Collector Trumpin",
                        "Bring 10 Nebulite Orbs to try my coin flip.",
                        "",
                    ))
                }
            }
            _ => MidQuestOutcome::none(),
        }
    }

    pub fn on_event(
        ctx: &MidQuestContext,
        event: &str,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        let npc = ctx.active_npc_talk_id;
        match event {
            "start"
                if npc == CEMA
                    && !ctx.is_started()
                    && ctx.level >= MIN_LEVEL
                    && is_mage_class(ctx.class_id) =>
            {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, cond_map(1)))
                    .sound(SOUND_ACCEPT);
                out.with_html(page("Magic Trader Cema", "Bring me Nebulite Orbs from the crater.", ""))
            }
            "sell_orbs" if npc == CEMA && ctx.is_started() => {
                let orbs = ctx.count(NEBULITE_ORB);
                if orbs <= 0 {
                    return MidQuestOutcome::none();
                }
                let adena = ctx.scaled_adena(orbs.saturating_mul(120));
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(NEBULITE_ORB, orbs)],
                    vec![(ADENA_ITEM_ID, adena)],
                    0,
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                out.with_html(page("Magic Trader Cema", "Here is your Adena.", ""))
            }
            "quit" if npc == CEMA && ctx.is_started() => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    take_all(ctx, ITEMS),
                    Vec::new(),
                    0,
                    0,
                    QuestStatus::Created,
                    BTreeMap::new(),
                ))
                .sound(SOUND_FINISH);
                out.with_html(page("Magic Trader Cema", "Farewell.", ""))
            }
            "icarus_drink" if npc == ICARUS && ctx.is_started() && ctx.has(ECTOPLASM_LIQUEUR) => {
                let r = rng_int(1000, rng());
                let (item_id, qty) = if r <= 119 {
                    (955, 1)
                } else if r <= 169 {
                    (951, 1)
                } else if r <= 329 {
                    (2511, 200 + i64::from(rng_int(401, rng())))
                } else if r <= 559 {
                    (2510, 200 + i64::from(rng_int(401, rng())))
                } else if r <= 561 {
                    (316, 1)
                } else if r <= 578 {
                    (630, 1)
                } else if r <= 579 {
                    (188, 1)
                } else if r <= 581 {
                    (885, 1)
                } else if r <= 582 {
                    (103, 1)
                } else if r <= 584 {
                    (917, 1)
                } else {
                    (736, 1)
                };
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(ECTOPLASM_LIQUEUR, 1)],
                    vec![(item_id, qty)],
                    0,
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ))
                .sound(SOUND_MIDDLE);
                out.with_html(page("Lich King Icarus", "Delicious! Take this in return.", ""))
            }
            "masha_start" if npc == MASHA && ctx.is_started() => {
                let played = ctx.get_int("masha_plays");
                if ctx.get_int("masha_rps") != 0 || played >= 25 || ctx.count(NEBULITE_ORB) < 10 {
                    return MidQuestOutcome::none();
                }
                let npc_pick = 1 + rng_int(3, rng()); // 1=rock, 2=scissors, 3=paper
                let vars = vars_with(
                    ctx,
                    &[
                        ("masha_plays", (played + 1).to_string()),
                        ("masha_rps", npc_pick.to_string()),
                    ],
                );
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(NEBULITE_ORB, 10)],
                    Vec::new(),
                    0,
                    0,
                    QuestStatus::Started,
                    vars,
                ));
                let actions = format!(
                    "{}<br>{}<br>{}",
                    link(ID, "masha_rock", "Play Rock"),
                    link(ID, "masha_scissors", "Play Scissors"),
                    link(ID, "masha_paper", "Play Paper"),
                );
                out.with_html(page("Collector Masha", "Choose your move!", &actions))
            }
            "masha_rock" | "masha_scissors" | "masha_paper" if npc == MASHA && ctx.is_started() => {
                let npc_pick = ctx.get_int("masha_rps");
                if !(1..=3).contains(&npc_pick) {
                    return MidQuestOutcome::none();
                }
                let player_pick = match event {
                    "masha_rock" => 1,
                    "masha_scissors" => 2,
                    _ => 3,
                };
                let (reward, msg) = if player_pick == npc_pick {
                    (10_i64, "A draw! Take your 10 Nebulite Orbs back.")
                } else if (player_pick == 1 && npc_pick == 2)
                    || (player_pick == 2 && npc_pick == 3)
                    || (player_pick == 3 && npc_pick == 1)
                {
                    (20_i64, "You won! Here are 20 Nebulite Orbs.")
                } else {
                    (0_i64, "I win this round!")
                };
                let vars = vars_with(ctx, &[("masha_rps", "0".to_owned())]);
                let gives = if reward > 0 { vec![(NEBULITE_ORB, reward)] } else { Vec::new() };
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(Vec::new(), gives, 0, 0, QuestStatus::Started, vars));
                out.with_html(page("Collector Masha", msg, ""))
            }
            "trumpin_flip" if npc == TRUMPIN && ctx.is_started() => {
                if ctx.get_int("trumpin_active") != 0 || ctx.count(NEBULITE_ORB) < 10 {
                    return MidQuestOutcome::none();
                }
                let vars = vars_with(
                    ctx,
                    &[
                        ("trumpin_active", "1".to_owned()),
                        ("trumpin_streak", "0".to_owned()),
                    ],
                );
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(NEBULITE_ORB, 10)],
                    Vec::new(),
                    0,
                    0,
                    QuestStatus::Started,
                    vars,
                ));
                let actions = format!(
                    "{}<br>{}",
                    link(ID, "trumpin_heads", "Call Heads"),
                    link(ID, "trumpin_tails", "Call Tails"),
                );
                out.with_html(page("Collector Trumpin", "Call the flip!", &actions))
            }
            "trumpin_heads" | "trumpin_tails" if npc == TRUMPIN && ctx.is_started() => {
                if ctx.get_int("trumpin_active") == 0 {
                    return MidQuestOutcome::none();
                }
                let call = if event == "trumpin_heads" { 0 } else { 1 };
                let flip = rng_int(2, rng());
                if call == flip {
                    let streak = ctx.get_int("trumpin_streak") + 1;
                    if streak >= 5 {
                        let vars = vars_with(
                            ctx,
                            &[
                                ("trumpin_active", "0".to_owned()),
                                ("trumpin_streak", "0".to_owned()),
                            ],
                        );
                        let mut out = MidQuestOutcome::none();
                        out.apply_step(step(
                            Vec::new(),
                            vec![(NEBULITE_ORB, 310)],
                            0,
                            0,
                            QuestStatus::Started,
                            vars,
                        ))
                        .sound(SOUND_MIDDLE);
                        return out.with_html(page(
                            "Collector Trumpin",
                            "Five in a row! Take 310 Nebulite Orbs!",
                            "",
                        ));
                    }
                    let vars = vars_with(ctx, &[("trumpin_streak", streak.to_string())]);
                    let mut out = MidQuestOutcome::none();
                    out.apply_step(step(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, vars));
                    let actions = format!(
                        "{}<br>{}<br>{}",
                        link(ID, "trumpin_heads", "Flip again: Heads"),
                        link(ID, "trumpin_tails", "Flip again: Tails"),
                        link(ID, "trumpin_cash", "Cash out winnings"),
                    );
                    return out.with_html(page(
                        "Collector Trumpin",
                        &format!("Correct! Streak is now {streak}."),
                        &actions,
                    ));
                }
                let vars = vars_with(
                    ctx,
                    &[
                        ("trumpin_active", "0".to_owned()),
                        ("trumpin_streak", "0".to_owned()),
                    ],
                );
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, vars));
                out.with_html(page("Collector Trumpin", "Wrong call! The wager is mine.", ""))
            }
            "trumpin_cash" if npc == TRUMPIN && ctx.is_started() => {
                if ctx.get_int("trumpin_active") == 0 {
                    return MidQuestOutcome::none();
                }
                let payout = match ctx.get_int("trumpin_streak") {
                    1 => 10_i64,
                    2 => 30,
                    3 => 70,
                    4 => 150,
                    _ => return MidQuestOutcome::none(),
                };
                let vars = vars_with(
                    ctx,
                    &[
                        ("trumpin_active", "0".to_owned()),
                        ("trumpin_streak", "0".to_owned()),
                    ],
                );
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    Vec::new(),
                    vec![(NEBULITE_ORB, payout)],
                    0,
                    0,
                    QuestStatus::Started,
                    vars,
                ));
                out.with_html(page(
                    "Collector Trumpin",
                    &format!("Cashing out {payout} Nebulite Orbs."),
                    "",
                ))
            }
            _ if npc == CEMA && ctx.is_started() => {
                let Some(&(_, _, cost, give_item, give_qty)) =
                    CEMA_TRADES.iter().find(|t| t.0 == event)
                else {
                    return MidQuestOutcome::none();
                };
                if ctx.count(NEBULITE_ORB) < cost {
                    return MidQuestOutcome::none();
                }
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(NEBULITE_ORB, cost)],
                    vec![(give_item, give_qty)],
                    0,
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ))
                .sound(SOUND_ITEMGET);
                out.with_html(page("Magic Trader Cema", "Here is your trade.", ""))
            }
            _ => MidQuestOutcome::none(),
        }
    }

    pub fn on_kill(
        ctx: &MidQuestContext,
        npc_id: i32,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if !ctx.is_started() || !MOBS.contains(&npc_id) {
            return MidQuestOutcome::none();
        }
        if rng_int(2, rng()) != 0 {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.give_item(NEBULITE_ORB, 1).sound(SOUND_ITEMGET);
        out
    }
}

// =========================================================================
// Q344: 1000 Years, the End of Lamentation (Gilmore 7754 + 4 relic NPCs, lv 48+)
// =========================================================================
mod q344 {
    use super::*;

    pub const ID: i32 = 344;
    pub const MIN_LEVEL: i32 = 48;
    const GILMORE: i32 = 7754;
    const RODEMAI: i32 = 7756;
    const KAIEN: i32 = 7623;
    const GARVARENTZ: i32 = 7704;
    const ORVEN: i32 = 7857;
    const NPCS: &[i32] = &[GILMORE, RODEMAI, KAIEN, GARVARENTZ, ORVEN];
    const START_NPCS: &[i32] = &[GILMORE];
    const MOBS: &[i32] = &[236, 237, 238, 239, 240, 272, 273, 274, 275, 276];

    const ARTICLES: i32 = 4269;
    const OLD_KEY: i32 = 4270;
    const OLD_HILT: i32 = 4271;
    const TOTEM_NECKLACE: i32 = 4272;
    const CRUCIFIX: i32 = 4273;
    const ITEMS: &[i32] = &[ARTICLES, OLD_KEY, OLD_HILT, TOTEM_NECKLACE, CRUCIFIX];

    pub const META: MidQuestMeta = standard_meta(
        ID,
        "1000 years, the End of Lamentation",
        NPCS,
        START_NPCS,
        MOBS,
        ITEMS,
        &[],
        true,
    );

    pub fn event_npcs(event: &str) -> MidEventNpcs {
        if matches!(event, "start" | "turn_in" | "claim_relic" | "claim_bonus" | "quit") {
            MidEventNpcs::One(GILMORE)
        } else {
            MidEventNpcs::None
        }
    }

    pub fn on_talk(
        ctx: &MidQuestContext,
        npc_id: i32,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        match npc_id {
            GILMORE => {
                if !ctx.is_started() {
                    if ctx.level < MIN_LEVEL {
                        return MidQuestOutcome::html_only(page(
                            "Antharas Watchman Gilmore",
                            "Return once you reach level 48.",
                            "",
                        ));
                    }
                    return MidQuestOutcome::html_only(page(
                        "Antharas Watchman Gilmore",
                        "Defeat the Cave Servants inside Antharas' Lair and recover Articles of Dead Heroes.",
                        &link(ID, "start", "Accept 1000 years, the End of Lamentation"),
                    ));
                }
                let cond = ctx.cond();
                if cond >= 5 && cond <= 8 {
                    return MidQuestOutcome::html_only(page(
                        "Antharas Watchman Gilmore",
                        "The fallen hero rests in peace. Accept this token of gratitude.",
                        &link(ID, "claim_bonus", "Receive Gilmore's reward"),
                    ));
                }
                if cond == 3 {
                    return MidQuestOutcome::html_only(page(
                        "Antharas Watchman Gilmore",
                        "An heirloom was discovered among those articles.",
                        &link(ID, "claim_relic", "Inspect the heirloom"),
                    ));
                }
                let cnt = ctx.count(ARTICLES);
                let mut actions = String::new();
                if cnt > 0 && cond <= 2 {
                    actions.push_str(&link(ID, "turn_in", "Deliver Articles of Dead Heroes"));
                    actions.push_str("<br>");
                }
                actions.push_str(&link(ID, "quit", "Quit quest"));
                MidQuestOutcome::html_only(page(
                    "Antharas Watchman Gilmore",
                    &format!("You hold {cnt} Articles of Dead Heroes."),
                    &actions,
                ))
            }
            RODEMAI if ctx.is_started() && ctx.has(OLD_KEY) => {
                let r = rng_int(100, rng());
                let reward = if r <= 39 {
                    (1879, 55)
                } else if r <= 89 {
                    (951, 1)
                } else {
                    (885, 1)
                };
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    take_all(ctx, &[OLD_KEY]),
                    vec![reward],
                    0,
                    0,
                    QuestStatus::Started,
                    vars_with(ctx, &[("cond", "5".to_owned())]),
                ));
                out.with_html(page(
                    "Sir Kristof Rodemai",
                    "This key belonged to my ancestor. Return to Gilmore.",
                    "",
                ))
            }
            KAIEN if ctx.is_started() && ctx.has(OLD_HILT) => {
                let r = rng_int(100, rng());
                let reward = if r <= 52 {
                    (1874, 25)
                } else if r <= 76 {
                    (1887, 10)
                } else if r <= 98 {
                    (951, 1)
                } else {
                    (133, 1)
                };
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    take_all(ctx, &[OLD_HILT]),
                    vec![reward],
                    0,
                    0,
                    QuestStatus::Started,
                    vars_with(ctx, &[("cond", "6".to_owned())]),
                ));
                out.with_html(page(
                    "Duelist Kaien",
                    "This hilt recalls a fallen swordsman. Return to Gilmore.",
                    "",
                ))
            }
            GARVARENTZ if ctx.is_started() && ctx.has(TOTEM_NECKLACE) => {
                let r = rng_int(100, rng());
                let reward = if r <= 47 {
                    (1882, 70)
                } else if r <= 97 {
                    (1881, 50)
                } else {
                    (191, 1)
                };
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    take_all(ctx, &[TOTEM_NECKLACE]),
                    vec![reward],
                    0,
                    0,
                    QuestStatus::Started,
                    vars_with(ctx, &[("cond", "7".to_owned())]),
                ));
                out.with_html(page(
                    "High Prefect Garvarentz",
                    "Honoring the dead strengthens the living. Return to Gilmore.",
                    "",
                ))
            }
            ORVEN if ctx.is_started() && ctx.has(CRUCIFIX) => {
                let r = rng_int(100, rng());
                let reward = if r <= 49 {
                    (1875, 19)
                } else if r <= 69 {
                    (952, 5)
                } else {
                    (2437, 1)
                };
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    take_all(ctx, &[CRUCIFIX]),
                    vec![reward],
                    0,
                    0,
                    QuestStatus::Started,
                    vars_with(ctx, &[("cond", "8".to_owned())]),
                ));
                out.with_html(page(
                    "High Priest Orven",
                    "Einhasad blesses their eternal rest. Return to Gilmore.",
                    "",
                ))
            }
            _ => MidQuestOutcome::none(),
        }
    }

    pub fn on_event(
        ctx: &MidQuestContext,
        event: &str,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if ctx.active_npc_talk_id != GILMORE {
            return MidQuestOutcome::none();
        }
        match event {
            "start" if !ctx.is_started() && ctx.level >= MIN_LEVEL => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, cond_map(1)))
                    .sound(SOUND_ACCEPT);
                out.with_html(page("Antharas Watchman Gilmore", "Recover the Articles of Dead Heroes.", ""))
            }
            "turn_in" if ctx.is_started() && ctx.cond() <= 2 => {
                let cnt = ctx.count(ARTICLES);
                if cnt <= 0 {
                    return MidQuestOutcome::none();
                }
                if i64::from(rng_int(1000, rng())) >= cnt {
                    let adena = ctx.scaled_adena(cnt.saturating_mul(60));
                    let mut out = MidQuestOutcome::none();
                    out.apply_step(step(
                        vec![(ARTICLES, cnt)],
                        vec![(ADENA_ITEM_ID, adena)],
                        0,
                        0,
                        QuestStatus::Started,
                        cond_map(1),
                    ));
                    return out.with_html(page(
                        "Antharas Watchman Gilmore",
                        "Thank you for recovering these remains.",
                        "",
                    ));
                }
                let vars = vars_with(
                    ctx,
                    &[("cond", "3".to_owned()), ("saved", cnt.to_string())],
                );
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(ARTICLES, cnt)],
                    Vec::new(),
                    0,
                    0,
                    QuestStatus::Started,
                    vars,
                ))
                .sound(SOUND_MIDDLE);
                out.with_html(page(
                    "Antharas Watchman Gilmore",
                    "Wait! There is a strange relic inside this batch.",
                    &link(ID, "claim_relic", "Inspect the heirloom"),
                ))
            }
            "claim_relic" if ctx.is_started() && ctx.cond() == 3 => {
                let r = rng_int(100, rng());
                let (relic, who) = if r <= 24 {
                    (OLD_KEY, "Sir Kristof Rodemai in Giran")
                } else if r <= 49 {
                    (OLD_HILT, "Duelist Kaien in Oren")
                } else if r <= 74 {
                    (TOTEM_NECKLACE, "High Prefect Garvarentz in Giran")
                } else {
                    (CRUCIFIX, "High Priest Orven in Aden")
                };
                let vars = vars_with(ctx, &[("cond", "4".to_owned())]);
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    Vec::new(),
                    vec![(relic, 1)],
                    0,
                    0,
                    QuestStatus::Started,
                    vars,
                ))
                .sound(SOUND_MIDDLE);
                out.with_html(page(
                    "Antharas Watchman Gilmore",
                    &format!("Take this heirloom to {who}."),
                    "",
                ))
            }
            "claim_bonus" if ctx.is_started() && (5..=8).contains(&ctx.cond()) => {
                let saved = i64::from(ctx.get_int("saved").max(0));
                let base_adena = ctx.scaled_adena(saved.saturating_mul(50));
                let gives = match ctx.cond() {
                    5 => vec![(ADENA_ITEM_ID, ctx.scaled_adena(saved.saturating_mul(50).saturating_add(1500)))],
                    6 => vec![(ADENA_ITEM_ID, base_adena), (4044, 1)],
                    7 => vec![(ADENA_ITEM_ID, base_adena), (4043, 1)],
                    _ => vec![(ADENA_ITEM_ID, base_adena), (4042, 1)],
                };
                let vars = vars_with(ctx, &[("cond", "1".to_owned()), ("saved", "0".to_owned())]);
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(Vec::new(), gives, 0, 0, QuestStatus::Started, vars))
                    .sound(SOUND_MIDDLE);
                out.with_html(page("Antharas Watchman Gilmore", "Take this with my thanks.", ""))
            }
            "quit" if ctx.is_started() => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    take_all(ctx, ITEMS),
                    Vec::new(),
                    0,
                    0,
                    QuestStatus::Created,
                    BTreeMap::new(),
                ))
                .sound(SOUND_FINISH);
                out.with_html(page("Antharas Watchman Gilmore", "May you walk safely.", ""))
            }
            _ => MidQuestOutcome::none(),
        }
    }

    pub fn on_kill(
        ctx: &MidQuestContext,
        npc_id: i32,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if !ctx.is_started() {
            return MidQuestOutcome::none();
        }
        let chance = match npc_id {
            236 | 272 => 38,
            237 | 273 => 49,
            238 | 274 => 46,
            239 | 275 => 49,
            240 | 276 => 53,
            _ => return MidQuestOutcome::none(),
        };
        if rng_int(100, rng()) >= chance {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.give_item(ARTICLES, 1).sound(SOUND_ITEMGET);
        out
    }
}

// =========================================================================
// Q345: Method to Raise the Dead (Dorothy 7970, Xenovia 7912, Orpheus 7971, Medium Jar 7973, lv 35+)
// =========================================================================
mod q345 {
    use super::*;

    pub const ID: i32 = 345;
    pub const MIN_LEVEL: i32 = 35;
    const DOROTHY: i32 = 7970;
    const XENOVIA: i32 = 7912;
    const ORPHEUS: i32 = 7971;
    const MEDIUM_JAR: i32 = 7973;
    const NPCS: &[i32] = &[DOROTHY, XENOVIA, ORPHEUS, MEDIUM_JAR];
    const START_NPCS: &[i32] = &[DOROTHY];
    const MOBS: &[i32] = &[789, 791];

    const BONE_ARM: i32 = 4274;
    const BONE_LEG: i32 = 4275;
    const BONE_SKULL: i32 = 4276;
    const BONE_RIB: i32 = 4277;
    const BONE_SPINE: i32 = 4278;
    const BONE_USELESS: i32 = 4280;
    const POWDER: i32 = 4281;
    const BILL_OF_IASON: i32 = 4407;
    const IMPERIAL_DIAMOND: i32 = 3456;

    const MAIN_BONES: [i32; 5] = [BONE_ARM, BONE_LEG, BONE_SKULL, BONE_RIB, BONE_SPINE];
    const ITEMS: &[i32] = &[
        BONE_ARM, BONE_LEG, BONE_SKULL, BONE_RIB, BONE_SPINE, BONE_USELESS, POWDER,
    ];

    pub const META: MidQuestMeta = standard_meta(
        ID,
        "Method to Raise the Dead",
        NPCS,
        START_NPCS,
        MOBS,
        ITEMS,
        &[],
        true,
    );

    pub fn event_npcs(event: &str) -> MidEventNpcs {
        match event {
            "start" | "show_bones" | "finish" => MidEventNpcs::One(DOROTHY),
            "buy_powder" => MidEventNpcs::One(XENOVIA),
            "sell_useless" => MidEventNpcs::One(ORPHEUS),
            "summon_spirit" => MidEventNpcs::One(MEDIUM_JAR),
            _ => MidEventNpcs::None,
        }
    }

    fn has_all_bones(ctx: &MidQuestContext) -> bool {
        MAIN_BONES.iter().all(|&id| ctx.has(id))
    }

    pub fn on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
        match npc_id {
            DOROTHY => {
                if !ctx.is_started() {
                    if ctx.level < MIN_LEVEL {
                        return MidQuestOutcome::html_only(page(
                            "Locksmith Dorothy",
                            "Return when you are at least level 35.",
                            "",
                        ));
                    }
                    return MidQuestOutcome::html_only(page(
                        "Locksmith Dorothy",
                        "Hunt Crokians and recover all five bones of my fallen friend.",
                        &link(ID, "start", "Accept Method to Raise the Dead"),
                    ));
                }
                let cond = ctx.cond();
                if cond == 1 && has_all_bones(ctx) {
                    return MidQuestOutcome::html_only(page(
                        "Locksmith Dorothy",
                        "You have all five bones! Buy summoning powder from Magister Xenovia.",
                        &link(ID, "show_bones", "I will visit Magister Xenovia"),
                    ));
                }
                if cond == 8 {
                    return MidQuestOutcome::html_only(page(
                        "Locksmith Dorothy",
                        "You spoke with the spirit in the Medium Jar! Claim your reward.",
                        &link(ID, "finish", "Report the spirit's message"),
                    ));
                }
                MidQuestOutcome::html_only(page(
                    "Locksmith Dorothy",
                    "Collect all five victim bones from Crokians near Heine.",
                    "",
                ))
            }
            XENOVIA if ctx.is_started() && ctx.cond() == 2 => MidQuestOutcome::html_only(page(
                "Magister Xenovia",
                "Powder to Summon Dead Souls costs 1,000 Adena.",
                &link(ID, "buy_powder", "Buy Powder to Summon Dead Souls (1000 Adena)"),
            )),
            ORPHEUS if ctx.is_started() && ctx.has(BONE_USELESS) => MidQuestOutcome::html_only(page(
                "Mad Doctor Orpheus",
                &format!("I will pay 104 Adena for each of your {} useless bone pieces.", ctx.count(BONE_USELESS)),
                &link(ID, "sell_useless", "Sell Useless Bone Pieces"),
            )),
            MEDIUM_JAR if ctx.is_started() && ctx.cond() == 3 && ctx.has(POWDER) && has_all_bones(ctx) => {
                MidQuestOutcome::html_only(page(
                    "Medium Jar",
                    "The urn hums with energy.",
                    &link(ID, "summon_spirit", "Pour the summoning powder over the bones"),
                ))
            }
            _ => MidQuestOutcome::none(),
        }
    }

    pub fn on_event(
        ctx: &MidQuestContext,
        event: &str,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        let npc = ctx.active_npc_talk_id;
        match event {
            "start" if npc == DOROTHY && !ctx.is_started() && ctx.level >= MIN_LEVEL => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, cond_map(1)))
                    .sound(SOUND_ACCEPT);
                out.with_html(page("Locksmith Dorothy", "Bring me the five bones from Crokians.", ""))
            }
            "show_bones" if npc == DOROTHY && ctx.is_started() && ctx.cond() == 1 && has_all_bones(ctx) => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, cond_map(2)))
                    .sound(SOUND_MIDDLE);
                out.with_html(page(
                    "Locksmith Dorothy",
                    "Take 1,000 Adena to Magister Xenovia to buy summoning powder.",
                    "",
                ))
            }
            "buy_powder" if npc == XENOVIA && ctx.is_started() && ctx.cond() == 2 => {
                if ctx.count(ADENA_ITEM_ID) < 1000 {
                    return MidQuestOutcome::html_only(page(
                        "Magister Xenovia",
                        "You need 1,000 Adena for the powder.",
                        "",
                    ));
                }
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(ADENA_ITEM_ID, 1000)],
                    vec![(POWDER, 1)],
                    0,
                    0,
                    QuestStatus::Started,
                    cond_map(3),
                ))
                .sound(SOUND_MIDDLE);
                out.with_html(page(
                    "Magister Xenovia",
                    "Use this powder on the Medium Jar.",
                    "",
                ))
            }
            "sell_useless" if npc == ORPHEUS && ctx.is_started() && ctx.has(BONE_USELESS) => {
                let cnt = ctx.count(BONE_USELESS);
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(BONE_USELESS, cnt)],
                    vec![(ADENA_ITEM_ID, ctx.scaled_adena(cnt.saturating_mul(104)))],
                    0,
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                out.with_html(page("Mad Doctor Orpheus", "Fine bone shards!", ""))
            }
            "summon_spirit"
                if npc == MEDIUM_JAR && ctx.is_started() && ctx.cond() == 3 && ctx.has(POWDER) && has_all_bones(ctx) =>
            {
                let r = rng_int(100, rng());
                let spirit = if r <= 39 {
                    1
                } else if r <= 79 {
                    2
                } else {
                    3
                };
                let takes = take_all(ctx, &[POWDER, BONE_ARM, BONE_LEG, BONE_SKULL, BONE_RIB, BONE_SPINE]);
                let vars = vars_with(
                    ctx,
                    &[("cond", "8".to_owned()), ("spirit", spirit.to_string())],
                );
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(takes, Vec::new(), 0, 0, QuestStatus::Started, vars))
                    .sound(SOUND_MIDDLE);
                out.with_html(page(
                    "Medium Jar",
                    "The spirit has spoken. Return to Locksmith Dorothy.",
                    "",
                ))
            }
            "finish" if npc == DOROTHY && ctx.is_started() && ctx.cond() == 8 => {
                let spirit = ctx.get_int("spirit");
                let useless = ctx.count(BONE_USELESS);
                let mut gives = Vec::new();
                let adena = if spirit == 3 {
                    if rng_int(100, rng()) <= 92 {
                        gives.push((BILL_OF_IASON, 5));
                    } else {
                        gives.push((IMPERIAL_DIAMOND, 1));
                    }
                    3040_i64.saturating_add(useless.saturating_mul(70))
                } else {
                    gives.push((BILL_OF_IASON, 3));
                    5390_i64.saturating_add(useless.saturating_mul(70))
                };
                gives.push((ADENA_ITEM_ID, ctx.scaled_adena(adena)));
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    take_all(ctx, ITEMS),
                    gives,
                    0,
                    0,
                    QuestStatus::Created,
                    BTreeMap::new(),
                ))
                .sound(SOUND_FINISH);
                out.with_html(page("Locksmith Dorothy", "Thank you for putting my friend to rest.", ""))
            }
            _ => MidQuestOutcome::none(),
        }
    }

    pub fn on_kill(
        ctx: &MidQuestContext,
        npc_id: i32,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if !ctx.is_started() || ctx.cond() != 1 || !MOBS.contains(&npc_id) {
            return MidQuestOutcome::none();
        }
        let roll = rng_int(100, rng());
        let drop = if roll < 10 {
            BONE_ARM
        } else if roll < 20 {
            BONE_LEG
        } else if roll < 30 {
            BONE_SKULL
        } else if roll < 40 {
            BONE_RIB
        } else if roll < 50 {
            BONE_SPINE
        } else {
            BONE_USELESS
        };
        let mut out = MidQuestOutcome::none();
        if drop != BONE_USELESS && ctx.has(drop) {
            out.give_item(BONE_USELESS, 1).sound(SOUND_ITEMGET);
        } else {
            out.give_item(drop, 1).sound(SOUND_ITEMGET);
        }
        out
    }
}

// =========================================================================
// Q351: Black Swan (Captain Gosta 7916, Iason Heine 7969, Roman 7897, lv 32+)
// =========================================================================
mod q351 {
    use super::*;

    pub const ID: i32 = 351;
    pub const MIN_LEVEL: i32 = 32;
    const GOSTA: i32 = 7916;
    const HEINE: i32 = 7969;
    const ROMAN: i32 = 7897;
    const NPCS: &[i32] = &[GOSTA, HEINE, ROMAN];
    const START_NPCS: &[i32] = &[GOSTA];
    const MOBS: &[i32] = &[784, 785, 1639, 1640];

    const ORDER_OF_GOSTA: i32 = 4296;
    const LIZARD_FANG: i32 = 4297;
    const BARREL_OF_LEAGUE: i32 = 4298;
    const BILL_OF_IASON: i32 = 4407;
    const ITEMS: &[i32] = &[ORDER_OF_GOSTA, LIZARD_FANG, BARREL_OF_LEAGUE];

    const ROMAN_TRADES: &[(&str, &str, i64, &[(i32, i64)])] = &[
        ("rom_1", "1 Bill -> 700 Adena", 1, &[(ADENA_ITEM_ID, 700)]),
        ("rom_2", "3 Bills -> 20 Animal Skin", 3, &[(1867, 20)]),
        ("rom_3", "3 Bills -> 20 Animal Bone", 3, &[(1872, 20)]),
        ("rom_4", "2 Bills -> 10 Coal", 2, &[(1870, 10)]),
        ("rom_5", "2 Bills -> 10 Charcoal", 2, &[(1871, 10)]),
        ("rom_6", "9 Bills -> 10 Leather", 9, &[(1882, 10)]),
        ("rom_7", "5 Bills -> 6 Cokes", 5, &[(1879, 6)]),
        ("rom_8", "3 Bills -> 2 Coarse Bone Powder", 3, &[(1881, 2)]),
        ("rom_9", "3 Bills -> 1 Oriharukon Ore", 3, &[(1874, 1)]),
        ("rom_10", "3 Bills -> 1 Stone of Purity", 3, &[(1875, 1)]),
        ("rom_11", "6 Bills -> 1 Crafted Leather + 210 Adena", 6, &[(1894, 1), (ADENA_ITEM_ID, 210)]),
        ("rom_12", "7 Bills -> 1 Synthetic Cokes + 280 Adena", 7, &[(1888, 1), (ADENA_ITEM_ID, 280)]),
        ("rom_13", "9 Bills -> 1 Varnish of Purity + 630 Adena", 9, &[(1887, 1), (ADENA_ITEM_ID, 630)]),
        ("rom_15", "5 Bills -> 1 Metal Hardener", 5, &[(5220, 1)]),
    ];

    pub const META: MidQuestMeta = standard_meta(
        ID,
        "Black Swan",
        NPCS,
        START_NPCS,
        MOBS,
        ITEMS,
        &[],
        true,
    );

    pub fn event_npcs(event: &str) -> MidEventNpcs {
        if event == "start" {
            MidEventNpcs::One(GOSTA)
        } else if matches!(event, "sell_fangs" | "sell_barrels" | "quit") {
            MidEventNpcs::One(HEINE)
        } else if ROMAN_TRADES.iter().any(|t| t.0 == event) {
            MidEventNpcs::One(ROMAN)
        } else {
            MidEventNpcs::None
        }
    }

    pub fn on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
        match npc_id {
            GOSTA => {
                if !ctx.is_started() {
                    if ctx.level < MIN_LEVEL {
                        return MidQuestOutcome::html_only(page(
                            "Captain Gosta",
                            "Return at level 32 to assist Heine's guard.",
                            "",
                        ));
                    }
                    return MidQuestOutcome::html_only(page(
                        "Captain Gosta",
                        "Drive back the Tasaba Lizardmen and report your findings to Iason Heine.",
                        &link(ID, "start", "Accept Black Swan"),
                    ));
                }
                MidQuestOutcome::html_only(page(
                    "Captain Gosta",
                    "Deliver recovered fangs and cargo barrels to Iason Heine.",
                    "",
                ))
            }
            HEINE if ctx.is_started() => {
                let mut actions = String::new();
                if ctx.has(LIZARD_FANG) {
                    actions.push_str(&link(ID, "sell_fangs", "Exchange Lizard Fangs"));
                    actions.push_str("<br>");
                }
                if ctx.has(BARREL_OF_LEAGUE) {
                    actions.push_str(&link(ID, "sell_barrels", "Exchange Barrels of League"));
                    actions.push_str("<br>");
                }
                actions.push_str(&link(ID, "quit", "Quit quest"));
                MidQuestOutcome::html_only(page(
                    "Iason Heine",
                    &format!(
                        "You carry {} fangs and {} barrels.",
                        ctx.count(LIZARD_FANG),
                        ctx.count(BARREL_OF_LEAGUE)
                    ),
                    &actions,
                ))
            }
            ROMAN if ctx.is_started() && ctx.has(BILL_OF_IASON) => {
                let bills = ctx.count(BILL_OF_IASON);
                let mut actions = String::new();
                for &(ev, label, cost, _) in ROMAN_TRADES {
                    if bills >= cost {
                        actions.push_str(&link(ID, ev, label));
                        actions.push_str("<br>");
                    }
                }
                MidQuestOutcome::html_only(page(
                    "Head Blacksmith Roman",
                    &format!("I honor Bills of Iason Heine ({bills} held)."),
                    &actions,
                ))
            }
            _ => MidQuestOutcome::none(),
        }
    }

    pub fn on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
        let npc = ctx.active_npc_talk_id;
        match event {
            "start" if npc == GOSTA && !ctx.is_started() && ctx.level >= MIN_LEVEL => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    Vec::new(),
                    vec![(ORDER_OF_GOSTA, 1)],
                    0,
                    0,
                    QuestStatus::Started,
                    cond_map(1),
                ))
                .sound(SOUND_ACCEPT);
                out.with_html(page("Captain Gosta", "Take this order and hunt Tasaba Lizardmen.", ""))
            }
            "sell_fangs" if npc == HEINE && ctx.is_started() && ctx.has(LIZARD_FANG) => {
                let fangs = ctx.count(LIZARD_FANG);
                let bonus = if fangs >= 10 { 3880_i64 } else { 0 };
                let adena = ctx.scaled_adena(bonus.saturating_add(fangs.saturating_mul(20)));
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(LIZARD_FANG, fangs)],
                    vec![(ADENA_ITEM_ID, adena)],
                    0,
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                out.with_html(page("Iason Heine", "Good work! Bring me any recovered barrels too.", ""))
            }
            "sell_barrels" if npc == HEINE && ctx.is_started() && ctx.has(BARREL_OF_LEAGUE) => {
                let barrels = ctx.count(BARREL_OF_LEAGUE);
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(BARREL_OF_LEAGUE, barrels)],
                    vec![
                        (BILL_OF_IASON, barrels),
                        (ADENA_ITEM_ID, ctx.scaled_adena(3880)),
                    ],
                    0,
                    0,
                    QuestStatus::Started,
                    cond_map(2),
                ))
                .sound(SOUND_MIDDLE);
                out.with_html(page(
                    "Iason Heine",
                    "Take these bills to Head Blacksmith Roman for supplies.",
                    "",
                ))
            }
            "quit" if npc == HEINE && ctx.is_started() => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    take_all(ctx, ITEMS),
                    Vec::new(),
                    0,
                    0,
                    QuestStatus::Created,
                    BTreeMap::new(),
                ))
                .sound(SOUND_FINISH);
                out.with_html(page("Iason Heine", "Our contract is ended.", ""))
            }
            _ if npc == ROMAN && ctx.is_started() => {
                let Some(&(_, _, cost, rewards)) = ROMAN_TRADES.iter().find(|t| t.0 == event) else {
                    return MidQuestOutcome::none();
                };
                if ctx.count(BILL_OF_IASON) < cost {
                    return MidQuestOutcome::none();
                }
                let gives = rewards
                    .iter()
                    .map(|&(id, qty)| {
                        (id, if id == ADENA_ITEM_ID { ctx.scaled_adena(qty) } else { qty })
                    })
                    .collect();
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(BILL_OF_IASON, cost)],
                    gives,
                    0,
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ));
                out.with_html(page("Head Blacksmith Roman", "Exchange complete.", ""))
            }
            _ => MidQuestOutcome::none(),
        }
    }

    pub fn on_kill(
        ctx: &MidQuestContext,
        npc_id: i32,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if !ctx.is_started() || !MOBS.contains(&npc_id) {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        let r = rng_int(100, rng());
        if r < 40 {
            out.give_item(LIZARD_FANG, 1).sound(SOUND_ITEMGET);
            if rng_int(20, rng()) == 0 {
                out.give_item(BARREL_OF_LEAGUE, 1);
            }
        } else if r < 80 {
            out.give_item(LIZARD_FANG, 2).sound(SOUND_ITEMGET);
            if rng_int(20, rng()) == 0 {
                out.give_item(BARREL_OF_LEAGUE, 1);
            }
        } else {
            out.give_item(BARREL_OF_LEAGUE, 1).sound(SOUND_ITEMGET);
        }
        out
    }
}

// =========================================================================
// Q352: Help Rood Raise a New Pet! (Pet Manager Rood, 8067, lv 39+)
// =========================================================================
mod q352 {
    use super::*;

    pub const ID: i32 = 352;
    pub const MIN_LEVEL: i32 = 39;
    const ROOD: i32 = 8067;
    const NPCS: &[i32] = &[ROOD];
    const MOBS: &[i32] = &[786, 787, 1644, 1645];
    const EGG_1: i32 = 5860;
    const EGG_2: i32 = 5861;
    const ITEMS: &[i32] = &[EGG_1, EGG_2];

    pub const META: MidQuestMeta = standard_meta(
        ID,
        "Help Rood Raise a New Pet!",
        NPCS,
        NPCS,
        MOBS,
        ITEMS,
        &[],
        true,
    );

    pub fn event_npcs(event: &str) -> MidEventNpcs {
        if matches!(event, "start" | "turn_in" | "quit") {
            MidEventNpcs::One(ROOD)
        } else {
            MidEventNpcs::None
        }
    }

    pub fn on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
        if npc_id != ROOD {
            return MidQuestOutcome::none();
        }
        if !ctx.is_started() {
            if ctx.level < MIN_LEVEL {
                return MidQuestOutcome::html_only(page(
                    "Pet Manager Rood",
                    "Return when you are at least level 39.",
                    "",
                ));
            }
            return MidQuestOutcome::html_only(page(
                "Pet Manager Rood",
                "Bring me Lienrik Eggs from the Field of Silence.",
                &link(ID, "start", "Accept Help Rood Raise a New Pet!"),
            ));
        }
        let e1 = ctx.count(EGG_1);
        let e2 = ctx.count(EGG_2);
        if e1 == 0 && e2 == 0 {
            return MidQuestOutcome::html_only(page(
                "Pet Manager Rood",
                "Hunt Lienriks and Lienrik Lads for eggs.",
                &link(ID, "quit", "Quit quest"),
            ));
        }
        let actions = format!(
            "{}<br>{}",
            link(ID, "turn_in", "Deliver Lienrik Eggs"),
            link(ID, "quit", "Quit quest"),
        );
        MidQuestOutcome::html_only(page(
            "Pet Manager Rood",
            &format!("You carry {e1} standard eggs and {e2} rare eggs."),
            &actions,
        ))
    }

    pub fn on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
        if ctx.active_npc_talk_id != ROOD {
            return MidQuestOutcome::none();
        }
        match event {
            "start" if !ctx.is_started() && ctx.level >= MIN_LEVEL => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, cond_map(1)))
                    .sound(SOUND_ACCEPT);
                out.with_html(page("Pet Manager Rood", "Handle those eggs with care!", ""))
            }
            "turn_in" if ctx.is_started() => {
                let e1 = ctx.count(EGG_1);
                let e2 = ctx.count(EGG_2);
                if e1 <= 0 && e2 <= 0 {
                    return MidQuestOutcome::none();
                }
                let adena = if e2 >= 1 {
                    4000_i64
                        .saturating_add(e1.saturating_mul(34))
                        .saturating_add(e2.saturating_mul(1025))
                } else {
                    let bonus = if e1 >= 10 { 4000_i64 } else { 2000_i64 };
                    bonus.saturating_add(e1.saturating_mul(34))
                };
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    take_all(ctx, ITEMS),
                    vec![(ADENA_ITEM_ID, ctx.scaled_adena(adena))],
                    0,
                    0,
                    QuestStatus::Started,
                    cond_map(1),
                ));
                out.with_html(page("Pet Manager Rood", "Marvelous! Bring more anytime.", ""))
            }
            "quit" if ctx.is_started() => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    take_all(ctx, ITEMS),
                    Vec::new(),
                    0,
                    0,
                    QuestStatus::Created,
                    BTreeMap::new(),
                ))
                .sound(SOUND_FINISH);
                out.with_html(page("Pet Manager Rood", "Maybe next time.", ""))
            }
            _ => MidQuestOutcome::none(),
        }
    }

    pub fn on_kill(
        ctx: &MidQuestContext,
        npc_id: i32,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if !ctx.is_started() {
            return MidQuestOutcome::none();
        }
        let (e1_cut, e2_cut) = match npc_id {
            786 | 1644 => (44, 48),
            787 | 1645 => (58, 62),
            _ => return MidQuestOutcome::none(),
        };
        let roll = rng_int(100, rng());
        let drop = if roll < e1_cut {
            EGG_1
        } else if roll < e2_cut {
            EGG_2
        } else {
            return MidQuestOutcome::none();
        };
        let mut out = MidQuestOutcome::none();
        out.give_item(drop, 1).sound(SOUND_ITEMGET);
        out
    }
}

// =========================================================================
// Q353: Power of Darkness (Trader Galman/Gaiman, 8044, lv 55+)
// =========================================================================
mod q353 {
    use super::*;

    pub const ID: i32 = 353;
    pub const MIN_LEVEL: i32 = 55;
    const GAIMAN: i32 = 8044;
    const NPCS: &[i32] = &[GAIMAN];
    const MOBS: &[i32] = &[244, 245, 283, 284];
    const CONTRACT_STONE: i32 = 5862;
    const ITEMS: &[i32] = &[CONTRACT_STONE];

    pub const META: MidQuestMeta = standard_meta(
        ID,
        "Power of Darkness",
        NPCS,
        NPCS,
        MOBS,
        ITEMS,
        &[],
        true,
    );

    pub fn event_npcs(event: &str) -> MidEventNpcs {
        if matches!(event, "start" | "turn_in" | "quit") {
            MidEventNpcs::One(GAIMAN)
        } else {
            MidEventNpcs::None
        }
    }

    pub fn on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
        if npc_id != GAIMAN {
            return MidQuestOutcome::none();
        }
        if !ctx.is_started() {
            if ctx.level < MIN_LEVEL {
                return MidQuestOutcome::html_only(page(
                    "Trader Gaiman",
                    "Return when you are at least level 55.",
                    "",
                ));
            }
            return MidQuestOutcome::html_only(page(
                "Trader Gaiman",
                "Bring Stones of Contract from Malruk Succubi inside Antharas' Lair.",
                &link(ID, "start", "Accept Power of Darkness"),
            ));
        }
        let cnt = ctx.count(CONTRACT_STONE);
        if cnt == 0 {
            return MidQuestOutcome::html_only(page(
                "Trader Gaiman",
                "Hunt Malruk Succubi and Malruk Succubus Turens for Stones of Contract.",
                &link(ID, "quit", "Quit quest"),
            ));
        }
        let actions = format!(
            "{}<br>{}",
            link(ID, "turn_in", "Sell Stones of Contract"),
            link(ID, "quit", "Quit quest"),
        );
        MidQuestOutcome::html_only(page(
            "Trader Gaiman",
            &format!("You hold {cnt} Stones of Contract."),
            &actions,
        ))
    }

    pub fn on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
        if ctx.active_npc_talk_id != GAIMAN {
            return MidQuestOutcome::none();
        }
        match event {
            "start" if !ctx.is_started() && ctx.level >= MIN_LEVEL => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, cond_map(1)))
                    .sound(SOUND_ACCEPT);
                out.with_html(page("Trader Gaiman", "Bring me every Stone of Contract you find.", ""))
            }
            "turn_in" if ctx.is_started() => {
                let cnt = ctx.count(CONTRACT_STONE);
                if cnt <= 0 {
                    return MidQuestOutcome::none();
                }
                let adena = ctx.scaled_adena(2500_i64.saturating_add(cnt.saturating_mul(230)));
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(CONTRACT_STONE, cnt)],
                    vec![(ADENA_ITEM_ID, adena)],
                    0,
                    0,
                    QuestStatus::Started,
                    cond_map(1),
                ));
                out.with_html(page("Trader Gaiman", "Excellent. Keep hunting.", ""))
            }
            "quit" if ctx.is_started() => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    take_all(ctx, ITEMS),
                    Vec::new(),
                    0,
                    0,
                    QuestStatus::Created,
                    BTreeMap::new(),
                ))
                .sound(SOUND_FINISH);
                out.with_html(page("Trader Gaiman", "Very well.", ""))
            }
            _ => MidQuestOutcome::none(),
        }
    }

    pub fn on_kill(
        ctx: &MidQuestContext,
        npc_id: i32,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if !ctx.is_started() {
            return MidQuestOutcome::none();
        }
        let chance = match npc_id {
            244 | 283 => 48,
            245 | 284 => 50,
            _ => return MidQuestOutcome::none(),
        };
        if rng_int(100, rng()) >= chance {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.give_item(CONTRACT_STONE, 1).sound(SOUND_ITEMGET);
        out
    }
}

// =========================================================================
// Q354: Conquest of Alligator Island (Warehouse Freightman Kluck, 7895, lv 38+)
// =========================================================================
mod q354 {
    use super::*;

    pub const ID: i32 = 354;
    pub const MIN_LEVEL: i32 = 38;
    const KLUCK: i32 = 7895;
    const NPCS: &[i32] = &[KLUCK];
    const MOBS: &[i32] = &[804, 805, 806, 807, 808, 991];
    const CROC_TOOTH: i32 = 5863;
    const MAP_PIECE: i32 = 5864;
    const TREASURE_MAP: i32 = 5915;
    const ITEMS: &[i32] = &[CROC_TOOTH, MAP_PIECE];

    pub const META: MidQuestMeta = standard_meta(
        ID,
        "Conquest of Alligator Island",
        NPCS,
        NPCS,
        MOBS,
        ITEMS,
        &[],
        true,
    );

    pub fn event_npcs(event: &str) -> MidEventNpcs {
        if matches!(event, "start" | "turn_in" | "map" | "quit") {
            MidEventNpcs::One(KLUCK)
        } else {
            MidEventNpcs::None
        }
    }

    pub fn on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
        if npc_id != KLUCK {
            return MidQuestOutcome::none();
        }
        if !ctx.is_started() {
            if ctx.level < MIN_LEVEL {
                return MidQuestOutcome::html_only(page(
                    "Warehouse Freightman Kluck",
                    "Return when you reach level 38.",
                    "",
                ));
            }
            return MidQuestOutcome::html_only(page(
                "Warehouse Freightman Kluck",
                "Clear out the reptiles of Alligator Island and collect Alligator Teeth.",
                &link(ID, "start", "Accept Conquest of Alligator Island"),
            ));
        }
        let teeth = ctx.count(CROC_TOOTH);
        let pieces = ctx.count(MAP_PIECE);
        let mut actions = String::new();
        if teeth > 0 {
            actions.push_str(&link(ID, "turn_in", "Sell Alligator Teeth"));
            actions.push_str("<br>");
        }
        if pieces >= 10 {
            actions.push_str(&link(ID, "map", "Assemble Pirate's Treasure Map (10 pieces)"));
            actions.push_str("<br>");
        }
        actions.push_str(&link(ID, "quit", "Quit quest"));
        MidQuestOutcome::html_only(page(
            "Warehouse Freightman Kluck",
            &format!("Teeth: {teeth}, Map Pieces: {pieces}."),
            &actions,
        ))
    }

    pub fn on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
        if ctx.active_npc_talk_id != KLUCK {
            return MidQuestOutcome::none();
        }
        match event {
            "start" if !ctx.is_started() && ctx.level >= MIN_LEVEL => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, cond_map(1)))
                    .sound(SOUND_ACCEPT);
                out.with_html(page("Warehouse Freightman Kluck", "Bring back every tooth you collect.", ""))
            }
            "turn_in" if ctx.is_started() => {
                let teeth = ctx.count(CROC_TOOTH);
                if teeth <= 0 {
                    return MidQuestOutcome::none();
                }
                let bonus = if teeth >= 100 { 10700_i64 } else { 3100_i64 };
                let adena = ctx.scaled_adena(bonus.saturating_add(teeth.saturating_mul(220)));
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(CROC_TOOTH, teeth)],
                    vec![(ADENA_ITEM_ID, adena)],
                    0,
                    0,
                    QuestStatus::Started,
                    cond_map(1),
                ));
                out.with_html(page("Warehouse Freightman Kluck", "Here is your reward.", ""))
            }
            "map" if ctx.is_started() && ctx.count(MAP_PIECE) >= 10 => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(MAP_PIECE, 10)],
                    vec![(TREASURE_MAP, 1)],
                    0,
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ))
                .sound(SOUND_MIDDLE);
                out.with_html(page(
                    "Warehouse Freightman Kluck",
                    "All ten pieces match! Here is the Pirate's Treasure Map.",
                    "",
                ))
            }
            "quit" if ctx.is_started() => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    take_all(ctx, ITEMS),
                    Vec::new(),
                    0,
                    0,
                    QuestStatus::Created,
                    BTreeMap::new(),
                ))
                .sound(SOUND_FINISH);
                out.with_html(page("Warehouse Freightman Kluck", "Thank you for your help.", ""))
            }
            _ => MidQuestOutcome::none(),
        }
    }

    pub fn on_kill(
        ctx: &MidQuestContext,
        npc_id: i32,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if !ctx.is_started() {
            return MidQuestOutcome::none();
        }
        let chance = match npc_id {
            804 => 49,
            805 => 56,
            806 => 50,
            807 => 60,
            808 => 69,
            991 => 60,
            _ => return MidQuestOutcome::none(),
        };
        let mut out = MidQuestOutcome::none();
        if rng_int(100, rng()) < chance {
            out.give_item(CROC_TOOTH, 1).sound(SOUND_ITEMGET);
        }
        if rng_int(10, rng()) == 5 {
            out.give_item(MAP_PIECE, 1).sound(SOUND_ITEMGET);
        }
        out
    }
}

// =========================================================================
// Q355: Family Honor (Trader Galibredo 7181, Antique Dealer Patrin 7929, lv 36+)
// =========================================================================
mod q355 {
    use super::*;

    pub const ID: i32 = 355;
    pub const MIN_LEVEL: i32 = 36;
    const GALIBREDO: i32 = 7181;
    const PATRIN: i32 = 7929;
    const NPCS: &[i32] = &[GALIBREDO, PATRIN];
    const START_NPCS: &[i32] = &[GALIBREDO];
    const MOBS: &[i32] = &[767, 768, 769, 770];

    const PORTRAIT: i32 = 4252;
    const STATUE_RAW: i32 = 4350;
    const STATUE_S: i32 = 4351;
    const STATUE_A: i32 = 4352;
    const STATUE_B: i32 = 4353;
    const STATUE_C: i32 = 4354;
    const ITEMS: &[i32] = &[PORTRAIT];

    pub const META: MidQuestMeta = standard_meta(
        ID,
        "Family Honor",
        NPCS,
        START_NPCS,
        MOBS,
        ITEMS,
        &[],
        true,
    );

    pub fn event_npcs(event: &str) -> MidEventNpcs {
        if matches!(event, "start" | "turn_in" | "quit") {
            MidEventNpcs::One(GALIBREDO)
        } else if event == "appraise" {
            MidEventNpcs::One(PATRIN)
        } else {
            MidEventNpcs::None
        }
    }

    pub fn on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
        match npc_id {
            GALIBREDO => {
                if !ctx.is_started() {
                    if ctx.level < MIN_LEVEL {
                        return MidQuestOutcome::html_only(page(
                            "Trader Galibredo",
                            "Return when you are at least level 36.",
                            "",
                        ));
                    }
                    return MidQuestOutcome::html_only(page(
                        "Trader Galibredo",
                        "Recover Galfredo Romer's Busts and Berona's statues from Timak Orc troops.",
                        &link(ID, "start", "Accept Family Honor"),
                    ));
                }
                let busts = ctx.count(PORTRAIT);
                let mut actions = String::new();
                if busts > 0 {
                    actions.push_str(&link(ID, "turn_in", "Deliver busts"));
                    actions.push_str("<br>");
                }
                actions.push_str(&link(ID, "quit", "Quit quest"));
                MidQuestOutcome::html_only(page(
                    "Trader Galibredo",
                    &format!("You hold {busts} Galfredo Romer's Busts."),
                    &actions,
                ))
            }
            PATRIN if ctx.is_started() && ctx.has(STATUE_RAW) => MidQuestOutcome::html_only(page(
                "Antique Dealer Patrin",
                "Bring me an unappraised Berona statue and I will judge its grade.",
                &link(ID, "appraise", "Appraise Berona statue"),
            )),
            _ => MidQuestOutcome::none(),
        }
    }

    pub fn on_event(
        ctx: &MidQuestContext,
        event: &str,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        let npc = ctx.active_npc_talk_id;
        match event {
            "start" if npc == GALIBREDO && !ctx.is_started() && ctx.level >= MIN_LEVEL => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, cond_map(1)))
                    .sound(SOUND_ACCEPT);
                out.with_html(page("Trader Galibredo", "Hunt the Timak Orc troops near Oren.", ""))
            }
            "turn_in" if npc == GALIBREDO && ctx.is_started() => {
                let busts = ctx.count(PORTRAIT);
                if busts <= 0 {
                    return MidQuestOutcome::none();
                }
                let bonus = if busts >= 100 { 7800_i64 } else { 2800_i64 };
                let adena = ctx.scaled_adena(bonus.saturating_add(busts.saturating_mul(120)));
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(PORTRAIT, busts)],
                    vec![(ADENA_ITEM_ID, adena)],
                    0,
                    0,
                    QuestStatus::Started,
                    cond_map(1),
                ));
                out.with_html(page("Trader Galibredo", "Thank you for restoring my family's honor.", ""))
            }
            "quit" if npc == GALIBREDO && ctx.is_started() => {
                let busts = ctx.count(PORTRAIT);
                let takes = if busts > 0 { vec![(PORTRAIT, busts)] } else { Vec::new() };
                let gives = if busts > 0 {
                    vec![(ADENA_ITEM_ID, ctx.scaled_adena(busts.saturating_mul(120)))]
                } else {
                    Vec::new()
                };
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(takes, gives, 0, 0, QuestStatus::Created, BTreeMap::new()))
                    .sound(SOUND_FINISH);
                out.with_html(page("Trader Galibredo", "Farewell.", ""))
            }
            "appraise" if npc == PATRIN && ctx.is_started() && ctx.has(STATUE_RAW) => {
                let roll = rng_int(100, rng());
                let (gives, msg) = if roll < 2 {
                    (vec![(STATUE_S, 1)], "A masterwork! S-grade.")
                } else if roll < 32 {
                    (vec![(STATUE_A, 1)], "An exquisite A-grade work.")
                } else if roll < 62 {
                    (vec![(STATUE_B, 1)], "A solid B-grade carving.")
                } else if roll < 77 {
                    (vec![(STATUE_C, 1)], "Alas, it is a forgery.")
                } else {
                    (Vec::new(), "Alas, it is a forgery and crumbled.")
                };
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(STATUE_RAW, 1)],
                    gives,
                    0,
                    0,
                    QuestStatus::Started,
                    ctx.variables.clone(),
                ))
                .sound(SOUND_ITEMGET);
                out.with_html(page("Antique Dealer Patrin", msg, ""))
            }
            _ => MidQuestOutcome::none(),
        }
    }

    pub fn on_kill(
        ctx: &MidQuestContext,
        npc_id: i32,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if !ctx.is_started() {
            return MidQuestOutcome::none();
        }
        let (p_cut, s_cut) = match npc_id {
            767 => (44, 54),
            768 => (36, 45),
            769 => (35, 43),
            770 => (32, 42),
            _ => return MidQuestOutcome::none(),
        };
        let roll = rng_int(100, rng());
        let drop = if roll < p_cut {
            PORTRAIT
        } else if roll < s_cut {
            STATUE_RAW
        } else {
            return MidQuestOutcome::none();
        };
        let mut out = MidQuestOutcome::none();
        out.give_item(drop, 1).sound(SOUND_ITEMGET);
        out
    }
}

// =========================================================================
// Q356: Dig Up the Sea of Spores! (Magister Gauen, 7717, lv 43+)
// =========================================================================
mod q356 {
    use super::*;

    pub const ID: i32 = 356;
    pub const MIN_LEVEL: i32 = 43;
    const GAUEN: i32 = 7717;
    const NPCS: &[i32] = &[GAUEN];
    const MOBS: &[i32] = &[558, 562];
    const CARNIVORE_SPORE: i32 = 5865;
    const HERBIVOROUS_SPORE: i32 = 5866;
    const ITEMS: &[i32] = &[CARNIVORE_SPORE, HERBIVOROUS_SPORE];

    pub const META: MidQuestMeta = standard_meta(
        ID,
        "Dig Up the Sea of Spores!",
        NPCS,
        NPCS,
        MOBS,
        ITEMS,
        &[],
        true,
    );

    pub fn event_npcs(event: &str) -> MidEventNpcs {
        if matches!(
            event,
            "start" | "turn_in_herb" | "turn_in_carn" | "finish_exp" | "finish_adena" | "quit"
        ) {
            MidEventNpcs::One(GAUEN)
        } else {
            MidEventNpcs::None
        }
    }

    pub fn on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
        if npc_id != GAUEN {
            return MidQuestOutcome::none();
        }
        if !ctx.is_started() {
            if ctx.level < MIN_LEVEL {
                return MidQuestOutcome::html_only(page(
                    "Magister Gauen",
                    "Return when you are at least level 43.",
                    "",
                ));
            }
            return MidQuestOutcome::html_only(page(
                "Magister Gauen",
                "Collect 50 Herbivorous Spores from Rotting Trees and 50 Carnivore Spores from Spore Zombies.",
                &link(ID, "start", "Accept Dig Up the Sea of Spores!"),
            ));
        }
        let herb = ctx.count(HERBIVOROUS_SPORE);
        let carn = ctx.count(CARNIVORE_SPORE);
        let mut actions = String::new();
        if herb >= 50 && carn >= 50 {
            actions.push_str(&link(ID, "finish_exp", "Receive 35,000 EXP and 2,600 SP"));
            actions.push_str("<br>");
            actions.push_str(&link(ID, "finish_adena", "Receive random Adena reward"));
            actions.push_str("<br>");
        } else {
            if herb >= 50 {
                actions.push_str(&link(ID, "turn_in_herb", "Turn in Herbivorous Spores (24,500 EXP)"));
                actions.push_str("<br>");
            }
            if carn >= 50 {
                actions.push_str(&link(ID, "turn_in_carn", "Turn in Carnivore Spores (1,820 SP)"));
                actions.push_str("<br>");
            }
        }
        actions.push_str(&link(ID, "quit", "Quit quest"));
        MidQuestOutcome::html_only(page(
            "Magister Gauen",
            &format!("Herbivorous Spores: {herb}/50. Carnivore Spores: {carn}/50."),
            &actions,
        ))
    }

    pub fn on_event(
        ctx: &MidQuestContext,
        event: &str,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if ctx.active_npc_talk_id != GAUEN {
            return MidQuestOutcome::none();
        }
        match event {
            "start" if !ctx.is_started() && ctx.level >= MIN_LEVEL => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, cond_map(1)))
                    .sound(SOUND_ACCEPT);
                out.with_html(page("Magister Gauen", "Bring back 50 of each spore.", ""))
            }
            "turn_in_herb" if ctx.is_started() && ctx.count(HERBIVOROUS_SPORE) >= 50 => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(HERBIVOROUS_SPORE, ctx.count(HERBIVOROUS_SPORE))],
                    Vec::new(),
                    24_500,
                    0,
                    QuestStatus::Started,
                    cond_map(1),
                ));
                out.with_html(page("Magister Gauen", "Received Herbivorous Spores. 24,500 EXP granted.", ""))
            }
            "turn_in_carn" if ctx.is_started() && ctx.count(CARNIVORE_SPORE) >= 50 => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(CARNIVORE_SPORE, ctx.count(CARNIVORE_SPORE))],
                    Vec::new(),
                    0,
                    1_820,
                    QuestStatus::Started,
                    cond_map(1),
                ));
                out.with_html(page("Magister Gauen", "Received Carnivore Spores. 1,820 SP granted.", ""))
            }
            "finish_exp"
                if ctx.is_started()
                    && ctx.count(HERBIVOROUS_SPORE) >= 50
                    && ctx.count(CARNIVORE_SPORE) >= 50 =>
            {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    take_all(ctx, ITEMS),
                    Vec::new(),
                    35_000,
                    2_600,
                    QuestStatus::Created,
                    BTreeMap::new(),
                ))
                .sound(SOUND_FINISH);
                out.with_html(page("Magister Gauen", "Excellent research. Take this knowledge.", ""))
            }
            "finish_adena"
                if ctx.is_started()
                    && ctx.count(HERBIVOROUS_SPORE) >= 50
                    && ctx.count(CARNIVORE_SPORE) >= 50 =>
            {
                let roll = rng_int(100, rng());
                let adena = if roll < 20 {
                    44_000_i64
                } else if roll < 70 {
                    20_950_i64
                } else {
                    10_400_i64
                };
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    take_all(ctx, ITEMS),
                    vec![(ADENA_ITEM_ID, ctx.scaled_adena(adena))],
                    0,
                    0,
                    QuestStatus::Created,
                    BTreeMap::new(),
                ))
                .sound(SOUND_FINISH);
                out.with_html(page("Magister Gauen", "Take this grant for your trouble.", ""))
            }
            "quit" if ctx.is_started() => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    take_all(ctx, ITEMS),
                    Vec::new(),
                    0,
                    0,
                    QuestStatus::Created,
                    BTreeMap::new(),
                ))
                .sound(SOUND_FINISH);
                out.with_html(page("Magister Gauen", "Perhaps another time.", ""))
            }
            _ => MidQuestOutcome::none(),
        }
    }

    pub fn on_kill(
        ctx: &MidQuestContext,
        npc_id: i32,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if !ctx.is_started() {
            return MidQuestOutcome::none();
        }
        let (item, chance) = match npc_id {
            558 => (HERBIVOROUS_SPORE, 63),
            562 => (CARNIVORE_SPORE, 76),
            _ => return MidQuestOutcome::none(),
        };
        if rng_int(100, rng()) >= chance {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.give_item(item, 1).sound(SOUND_ITEMGET);
        out
    }
}

// =========================================================================
// Q357: Warehouse Keeper's Ambition (Warehouse Freightman Silva, 7686, lv 47+)
// =========================================================================
mod q357 {
    use super::*;

    pub const ID: i32 = 357;
    pub const MIN_LEVEL: i32 = 47;
    const SILVA: i32 = 7686;
    const NPCS: &[i32] = &[SILVA];
    const MOBS: &[i32] = &[594, 595, 596, 597];
    const JADE_CRYSTAL: i32 = 5867;
    const ITEMS: &[i32] = &[JADE_CRYSTAL];

    pub const META: MidQuestMeta = standard_meta(
        ID,
        "Warehouse Keeper's Ambition",
        NPCS,
        NPCS,
        MOBS,
        ITEMS,
        &[],
        true,
    );

    pub fn event_npcs(event: &str) -> MidEventNpcs {
        if matches!(event, "start" | "turn_in" | "quit") {
            MidEventNpcs::One(SILVA)
        } else {
            MidEventNpcs::None
        }
    }

    pub fn on_talk(ctx: &MidQuestContext, npc_id: i32) -> MidQuestOutcome {
        if npc_id != SILVA {
            return MidQuestOutcome::none();
        }
        if !ctx.is_started() {
            if ctx.level < MIN_LEVEL {
                return MidQuestOutcome::html_only(page(
                    "Warehouse Freightman Silva",
                    "Return when you reach level 47.",
                    "",
                ));
            }
            return MidQuestOutcome::html_only(page(
                "Warehouse Freightman Silva",
                "Bring Jade Crystals from the Enchanted Valley.",
                &link(ID, "start", "Accept Warehouse Keeper's Ambition"),
            ));
        }
        let cnt = ctx.count(JADE_CRYSTAL);
        if cnt == 0 {
            return MidQuestOutcome::html_only(page(
                "Warehouse Freightman Silva",
                "Hunt Forest Runners, Fline Elders, Liele Elders, and Valley Treants for Jade Crystals.",
                &link(ID, "quit", "Quit quest"),
            ));
        }
        let actions = format!(
            "{}<br>{}",
            link(ID, "turn_in", "Sell Jade Crystals"),
            link(ID, "quit", "Quit quest"),
        );
        MidQuestOutcome::html_only(page(
            "Warehouse Freightman Silva",
            &format!("You hold {cnt} Jade Crystals."),
            &actions,
        ))
    }

    pub fn on_event(ctx: &MidQuestContext, event: &str) -> MidQuestOutcome {
        if ctx.active_npc_talk_id != SILVA {
            return MidQuestOutcome::none();
        }
        match event {
            "start" if !ctx.is_started() && ctx.level >= MIN_LEVEL => {
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(Vec::new(), Vec::new(), 0, 0, QuestStatus::Started, cond_map(1)))
                    .sound(SOUND_ACCEPT);
                out.with_html(page("Warehouse Freightman Silva", "Good luck in the Enchanted Valley.", ""))
            }
            "turn_in" if ctx.is_started() => {
                let cnt = ctx.count(JADE_CRYSTAL);
                if cnt <= 0 {
                    return MidQuestOutcome::none();
                }
                let bonus = if cnt >= 100 { 10_900_i64 } else { 3_500_i64 };
                let adena = ctx.scaled_adena(bonus.saturating_add(cnt.saturating_mul(425)));
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(
                    vec![(JADE_CRYSTAL, cnt)],
                    vec![(ADENA_ITEM_ID, adena)],
                    0,
                    0,
                    QuestStatus::Started,
                    cond_map(1),
                ));
                out.with_html(page("Warehouse Freightman Silva", "Splendid crystals!", ""))
            }
            "quit" if ctx.is_started() => {
                let cnt = ctx.count(JADE_CRYSTAL);
                let takes = if cnt > 0 { vec![(JADE_CRYSTAL, cnt)] } else { Vec::new() };
                let gives = if cnt > 0 {
                    let bonus = if cnt >= 100 { 10_900_i64 } else { 0 };
                    vec![(
                        ADENA_ITEM_ID,
                        ctx.scaled_adena(bonus.saturating_add(cnt.saturating_mul(425))),
                    )]
                } else {
                    Vec::new()
                };
                let mut out = MidQuestOutcome::none();
                out.apply_step(step(takes, gives, 0, 0, QuestStatus::Created, BTreeMap::new()))
                    .sound(SOUND_FINISH);
                out.with_html(page("Warehouse Freightman Silva", "Thanks for your effort.", ""))
            }
            _ => MidQuestOutcome::none(),
        }
    }

    pub fn on_kill(
        ctx: &MidQuestContext,
        npc_id: i32,
        rng: &mut impl FnMut() -> f64,
    ) -> MidQuestOutcome {
        if !ctx.is_started() {
            return MidQuestOutcome::none();
        }
        let chance = match npc_id {
            594 => 40,
            595 => 41,
            596 => 44,
            597 => 65,
            _ => return MidQuestOutcome::none(),
        };
        if rng_int(100, rng()) >= chance {
            return MidQuestOutcome::none();
        }
        let mut out = MidQuestOutcome::none();
        out.give_item(JADE_CRYSTAL, 1).sound(SOUND_ITEMGET);
        out
    }
}

// =========================================================================
// Unit tests covering all 15 quests (positive + negative + link integrity)
// =========================================================================
#[cfg(test)]
mod tests {
    use super::*;
    use crate::mid_quest::MidQuestAction;

    fn fixed_rng(val: f64) -> impl FnMut() -> f64 {
        move || val
    }

    fn base_ctx(level: i32, class_id: i32, npc: i32) -> MidQuestContext {
        MidQuestContext {
            status: QuestStatus::Created,
            level,
            class_id,
            active_npc_talk_id: npc,
            quest_adena_rate: 1.0,
            ..Default::default()
        }
    }

    fn started_ctx(level: i32, class_id: i32, npc: i32, cond: i32) -> MidQuestContext {
        let mut ctx = base_ctx(level, class_id, npc);
        ctx.status = QuestStatus::Started;
        ctx.variables.insert("cond".to_owned(), cond.to_string());
        ctx
    }

    fn extract_event_links(qid: i32, html: &str) -> Vec<String> {
        let needle = format!("bypass -h quest {qid} ");
        let mut events = Vec::new();
        let mut rest = html;
        while let Some(idx) = rest.find(&needle) {
            let after = &rest[idx + needle.len()..];
            if let Some(end) = after.find('"') {
                events.push(after[..end].to_owned());
                rest = &after[end..];
            } else {
                break;
            }
        }
        events
    }

    fn step_of(out: &MidQuestOutcome) -> &MidStepSpec {
        out.actions
            .iter()
            .find_map(|a| match a {
                MidQuestAction::ApplyStep(s) => Some(s),
                _ => None,
            })
            .expect("expected ApplyStep action")
    }

    fn assert_event_valid_for_npc(qid: i32, npc: i32, event: &str) {
        match event_npcs(qid, event) {
            MidEventNpcs::One(n) => assert_eq!(n, npc, "Q{qid} event `{event}` wrong npc"),
            MidEventNpcs::Many(ns) => {
                assert!(ns.contains(&npc), "Q{qid} event `{event}` missing npc {npc}")
            }
            MidEventNpcs::None => panic!("Q{qid} dead link `{event}` emitted by npc {npc}"),
        }
    }

    #[test]
    fn all_15_quests_meta_gates_abort_and_start_links_are_consistent() {
        assert_eq!(IDS.len(), 15);
        for &id in IDS {
            let m = meta(id).unwrap();
            assert_eq!(m.id, id);
            assert!(!m.npcs.is_empty());
            assert!(!m.start_npcs.is_empty());
            assert!(m.has_on_abort);
            assert!(m.needs_active_npc_talk);
            for &s in m.start_npcs {
                assert!(m.npcs.contains(&s));
                // Below min level must refuse talk and emit no quest links.
                let low = base_ctx(1, 0, s);
                assert!(!can_talk(id, &low), "Q{id} should gate low level");
                if let Some(html) = on_talk(id, &low, s, &mut fixed_rng(0.0)).html {
                    assert!(
                        extract_event_links(id, &html).is_empty(),
                        "Q{id} low-level html must not emit quest link: {html}"
                    );
                }
                // Eligible start must emit valid start link wired in event_npcs.
                let class_id = if id == 343 { 12 } else { 0 };
                let ok = base_ctx(60, class_id, s);
                assert!(can_talk(id, &ok), "Q{id} should allow level 60");
                let html = on_talk(id, &ok, s, &mut fixed_rng(0.0)).html.expect("start html");
                let links = extract_event_links(id, &html);
                assert!(links.contains(&"start".to_owned()), "Q{id} missing start link");
                for ev in links {
                    assert_event_valid_for_npc(id, s, &ev);
                }
                // Abort strips all quest items.
                let ab = on_abort(id, &started_ctx(60, class_id, s, 1));
                assert!(matches!(ab.actions.as_slice(), [MidQuestAction::Abandon { quest_items }] if quest_items == m.quest_items));
            }
        }
        // Q343 rejects fighters at level 60.
        assert!(!can_talk(343, &base_ctx(60, 0, 7834)));
        assert!(can_talk(343, &base_ctx(60, 94, 7834)));
    }

    #[test]
    fn q329_q331_q338_q352_q353_q354_q355_q357_drops_and_bonuses() {
        // Q329: intact (<2%), broken (2..44 on 83), bonus at >= 10.
        let mut c329 = started_ctx(33, 0, 7437, 1);
        assert!(on_kill(329, &c329, 83, &mut fixed_rng(0.01)).actions.contains(&MidQuestAction::GiveItem { item_id: 1346, amount: 1 }));
        assert!(on_kill(329, &c329, 83, &mut fixed_rng(0.43)).actions.contains(&MidQuestAction::GiveItem { item_id: 1365, amount: 1 }));
        assert!(on_kill(329, &c329, 83, &mut fixed_rng(0.44)).actions.is_empty());
        c329.item_counts.insert(1365, 9);
        assert_eq!(step_of(&on_event(329, &c329, "turn_in", &mut fixed_rng(0.0))).gives, vec![(57, 450)]);
        c329.item_counts.insert(1346, 1);
        assert_eq!(step_of(&on_event(329, &c329, "turn_in", &mut fixed_rng(0.0))).gives, vec![(57, 1183 + 450 + 1000)]);

        // Q331: 50% drops, >=10 gives +3100.
        let mut c331 = started_ctx(32, 0, 7125, 1);
        assert!(on_kill(331, &c331, 145, &mut fixed_rng(0.49)).actions.contains(&MidQuestAction::GiveItem { item_id: 1452, amount: 1 }));
        assert!(on_kill(331, &c331, 145, &mut fixed_rng(0.50)).actions.is_empty());
        c331.item_counts.insert(1452, 10);
        assert_eq!(step_of(&on_event(331, &c331, "turn_in", &mut fixed_rng(0.0))).gives, vec![(57, 3100 + 780)]);

        // Q338: 100% crocodile drop, >=10 gives +3430.
        let mut c338 = started_ctx(40, 0, 7892, 1);
        assert!(on_kill(338, &c338, 135, &mut fixed_rng(0.99)).actions.contains(&MidQuestAction::GiveItem { item_id: 4337, amount: 1 }));
        c338.item_counts.insert(4337, 10);
        c338.item_counts.insert(4338, 1);
        c338.item_counts.insert(4339, 1);
        assert_eq!(step_of(&on_event(338, &c338, "turn_in", &mut fixed_rng(0.0))).gives, vec![(57, 3430 + 600 + 900 + 5500)]);

        // Q352: egg2 bonus path + egg1 bonus thresholds.
        let mut c352 = started_ctx(39, 0, 8067, 1);
        assert!(on_kill(352, &c352, 786, &mut fixed_rng(0.45)).actions.contains(&MidQuestAction::GiveItem { item_id: 5861, amount: 1 }));
        c352.item_counts.insert(5860, 10);
        assert_eq!(step_of(&on_event(352, &c352, "turn_in", &mut fixed_rng(0.0))).gives, vec![(57, 4000 + 340)]);
        c352.item_counts.insert(5861, 1);
        assert_eq!(step_of(&on_event(352, &c352, "turn_in", &mut fixed_rng(0.0))).gives, vec![(57, 4000 + 340 + 1025)]);

        // Q353: 48%/50% drops, 2500 + 230*n.
        let mut c353 = started_ctx(55, 0, 8044, 1);
        assert!(on_kill(353, &c353, 244, &mut fixed_rng(0.47)).actions.contains(&MidQuestAction::GiveItem { item_id: 5862, amount: 1 }));
        assert!(on_kill(353, &c353, 244, &mut fixed_rng(0.48)).actions.is_empty());
        c353.item_counts.insert(5862, 10);
        assert_eq!(step_of(&on_event(353, &c353, "turn_in", &mut fixed_rng(0.0))).gives, vec![(57, 2500 + 2300)]);

        // Q354: teeth >= 100 bonus + 10 map pieces -> Pirate's Treasure Map (5915).
        let mut c354 = started_ctx(38, 0, 7895, 1);
        c354.item_counts.insert(5863, 100);
        assert_eq!(step_of(&on_event(354, &c354, "turn_in", &mut fixed_rng(0.0))).gives, vec![(57, 10700 + 22000)]);
        c354.item_counts.insert(5864, 10);
        assert_eq!(step_of(&on_event(354, &c354, "map", &mut fixed_rng(0.0))).gives, vec![(5915, 1)]);

        // Q355: Patrin S-grade appraisal (<2%) & Galibredo turn-in bonus.
        let mut c355 = started_ctx(36, 0, 7181, 1);
        c355.item_counts.insert(4252, 100);
        assert_eq!(step_of(&on_event(355, &c355, "turn_in", &mut fixed_rng(0.0))).gives, vec![(57, 7800 + 12000)]);
        c355.active_npc_talk_id = 7929;
        c355.item_counts.insert(4350, 1);
        assert_eq!(step_of(&on_event(355, &c355, "appraise", &mut fixed_rng(0.01))).gives, vec![(4351, 1)]);

        // Q357: forest_runner 40%, >=100 gives +10900; quit <100 pays base only.
        let mut c357 = started_ctx(47, 0, 7686, 1);
        assert!(on_kill(357, &c357, 594, &mut fixed_rng(0.39)).actions.contains(&MidQuestAction::GiveItem { item_id: 5867, amount: 1 }));
        assert!(on_kill(357, &c357, 594, &mut fixed_rng(0.40)).actions.is_empty());
        c357.item_counts.insert(5867, 10);
        assert_eq!(step_of(&on_event(357, &c357, "turn_in", &mut fixed_rng(0.0))).gives, vec![(57, 3500 + 4250)]);
        assert_eq!(step_of(&on_event(357, &c357, "quit", &mut fixed_rng(0.0))).gives, vec![(57, 4250)]);
    }

    #[test]
    fn q356_exp_sp_and_adena_gamble() {
        let mut ctx = started_ctx(43, 0, 7717, 1);
        ctx.item_counts.insert(5866, 50);
        let h = on_event(356, &ctx, "turn_in_herb", &mut fixed_rng(0.0));
        assert_eq!(step_of(&h).exp, 24_500);
        assert_eq!(step_of(&h).status, QuestStatus::Started);

        ctx.item_counts.insert(5865, 50);
        let both = on_event(356, &ctx, "finish_exp", &mut fixed_rng(0.0));
        assert_eq!((step_of(&both).exp, step_of(&both).sp, step_of(&both).status), (35_000, 2_600, QuestStatus::Created));

        assert_eq!(step_of(&on_event(356, &ctx, "finish_adena", &mut fixed_rng(0.10))).gives, vec![(57, 44_000)]);
        assert_eq!(step_of(&on_event(356, &ctx, "finish_adena", &mut fixed_rng(0.50))).gives, vec![(57, 20_950)]);
        assert_eq!(step_of(&on_event(356, &ctx, "finish_adena", &mut fixed_rng(0.90))).gives, vec![(57, 10_400)]);
    }

    #[test]
    fn q335_licenses_tor_requests_spawns_and_blood_crystal() {
        let mut ctx = started_ctx(45, 0, 7744, 1);
        ctx.item_counts.insert(3695, 1);
        for &(id, qty) in &[(3709, 40), (3710, 20), (3711, 1), (3712, 1), (3713, 1), (3714, 1), (3715, 20), (3716, 30)] {
            ctx.item_counts.insert(id, qty);
        }
        let lic1 = on_talk(335, &ctx, 7744, &mut fixed_rng(0.0));
        assert!(step_of(&lic1).gives.contains(&(3692, 1)));

        // Tor request & turn-in
        let mut tor = started_ctx(45, 0, 7745, 2);
        tor.item_counts.insert(3692, 1);
        let req_out = on_event(335, &tor, "req_3727", &mut fixed_rng(0.0));
        assert!(step_of(&req_out).gives.contains(&(3727, 1)));
        tor.item_counts.insert(3727, 1);
        tor.item_counts.insert(3769, 40);
        let done = on_event(335, &tor, "tor_turn_in", &mut fixed_rng(0.0));
        assert!(step_of(&done).gives.contains(&(3694, 1)));
        assert!(step_of(&done).gives.contains(&(57, 2090)));

        // Dynamic spawn on windsus (553) for Test 1 Aleph (5143)
        let mut hunt = started_ctx(45, 0, 7744, 1);
        hunt.item_counts.insert(3695, 1);
        let sp = on_kill(335, &hunt, 553, &mut fixed_rng(0.0));
        assert!(sp.actions.iter().any(|a| matches!(a, MidQuestAction::SpawnAtActor { npc_id: 5143, .. })));

        // Every one of the 42 Tor requests must be reachable via direct drop or spawn -> boss drop.
        let m335 = meta(335).unwrap();
        for req in q335::REQUESTS {
            let mut rctx = started_ctx(60, 0, 7745, 3);
            rctx.item_counts.insert(req.scroll, 1);
            let mut direct_drop = false;
            let mut spawned = Vec::new();
            for &mob in m335.kill_npcs {
                let out = on_kill(335, &rctx, mob, &mut fixed_rng(0.0));
                for act in out.actions {
                    match act {
                        MidQuestAction::GiveQuestDrop { item_id, .. } if item_id == req.target => {
                            direct_drop = true;
                        }
                        MidQuestAction::SpawnAtActor { npc_id, .. } => spawned.push(npc_id),
                        _ => {}
                    }
                }
            }
            let spawn_drop = spawned.iter().any(|&boss| {
                on_kill(335, &rctx, boss, &mut fixed_rng(0.0)).actions.iter().any(|a| {
                    matches!(a, MidQuestAction::GiveQuestDrop { item_id, .. } if *item_id == req.target)
                })
            });
            assert!(
                direct_drop || spawn_drop,
                "Q335 Tor request {} (target {}) has no reachable drop or spawn in on_kill",
                req.scroll,
                req.target
            );
        }

        // tor_cancel deducts only 1 Laurel Leaf Pin (3694), not the entire stack.
        let mut cancel_ctx = started_ctx(45, 0, 7745, 2);
        cancel_ctx.item_counts.insert(3692, 1);
        cancel_ctx.item_counts.insert(3727, 1);
        cancel_ctx.item_counts.insert(3694, 5);
        assert!(step_of(&on_event(335, &cancel_ctx, "tor_cancel", &mut fixed_rng(0.0))).takes.contains(&(3694, 1)));

        // quit delegates to Abandon so an equipped Cybellin's Dagger (3471) does not fail SQLite deletion.
        let mut quit_ctx = started_ctx(45, 0, 7744, 2);
        quit_ctx.item_counts.insert(3471, 1);
        quit_ctx.item_counts.insert(3692, 1);
        let q_out = on_event(335, &quit_ctx, "quit", &mut fixed_rng(0.0));
        assert!(q_out.actions.iter().any(|a| matches!(a, MidQuestAction::Abandon { quest_items } if quest_items == m335.quest_items)));

        // Cybellin blood crystal requires equipped Cybellin's Dagger (3471).
        let mut cyb = started_ctx(45, 0, 7746, 2);
        cyb.item_counts.insert(3692, 1);
        cyb.item_counts.insert(3697, 1);
        cyb.item_counts.insert(3698, 1);
        assert!(on_kill(335, &cyb, 578, &mut fixed_rng(0.0)).actions.is_empty());
        cyb.item_counts.insert(3471, 1);
        cyb.unequipped_item_counts.insert(3471, 1);
        assert!(on_kill(335, &cyb, 578, &mut fixed_rng(0.0)).actions.is_empty());
        cyb.unequipped_item_counts.clear();
        let up = on_kill(335, &cyb, 578, &mut fixed_rng(0.0));
        assert!(up.actions.contains(&MidQuestAction::GiveItem { item_id: 3699, amount: 1 }));
        let brk = on_kill(335, &cyb, 578, &mut fixed_rng(0.9));
        assert!(brk.actions.contains(&MidQuestAction::GiveItem { item_id: 3708, amount: 1 }));

        // cyb_start rejects duplicate minting while holding a live crystal or active request without broken crystal.
        assert!(on_event(335, &cyb, "cyb_start", &mut fixed_rng(0.0)).actions.is_empty());
        cyb.item_counts.remove(&3698);
        assert!(on_event(335, &cyb, "cyb_start", &mut fixed_rng(0.0)).actions.is_empty());
        assert!(on_talk(335, &cyb, 7746, &mut fixed_rng(0.0)).html.as_deref().is_some_and(|h| extract_event_links(335, h).is_empty()));

        // cyb_reward requires CYBELLIN_REQUEST, picks highest-purity crystal, and takes qty 1 only.
        let mut cyb_rw = started_ctx(45, 0, 7746, 2);
        cyb_rw.item_counts.insert(3699, 2);
        cyb_rw.item_counts.insert(3707, 2);
        assert!(on_event(335, &cyb_rw, "cyb_reward", &mut fixed_rng(0.0)).actions.is_empty());
        cyb_rw.item_counts.insert(3697, 1);
        let rw_out = on_event(335, &cyb_rw, "cyb_reward", &mut fixed_rng(0.0));
        let rw_step = step_of(&rw_out);
        assert_eq!(rw_step.gives, vec![(57, 870_400)]);
        assert!(rw_step.takes.contains(&(3707, 1)));
        assert!(!rw_step.takes.iter().any(|&(id, _)| id == 3699));

        // Verify post-start / secondary NPC emitted links resolve via event_npcs.
        let mut tor_board = started_ctx(60, 0, 7745, 3);
        tor_board.item_counts.insert(3693, 1);
        for ev in extract_event_links(335, on_talk(335, &tor_board, 7745, &mut fixed_rng(0.0)).html.as_deref().unwrap_or("")) {
            assert_event_valid_for_npc(335, 7745, &ev);
        }
        for ev in extract_event_links(335, on_talk(335, &cyb_rw, 7746, &mut fixed_rng(0.0)).html.as_deref().unwrap_or("")) {
            assert_event_valid_for_npc(335, 7746, &ev);
        }
        for ev in extract_event_links(335, on_talk(335, &quit_ctx, 7744, &mut fixed_rng(0.0)).html.as_deref().unwrap_or("")) {
            assert_event_valid_for_npc(335, 7744, &ev);
        }
    }

    #[test]
    fn q336_membership_traders_and_prizes() {
        let mut sorint = started_ctx(40, 0, 7232, 2);
        sorint.item_counts.insert(3811, 1);
        let kaldis = on_kill(336, &sorint, 644, &mut fixed_rng(0.5));
        assert!(kaldis.actions.contains(&MidQuestAction::GiveQuestDrop { item_id: 3812, base_amount: 1, limit: 1 }));

        sorint.item_counts.insert(3812, 1);
        let m3 = on_talk(336, &sorint, 7232, &mut fixed_rng(0.0));
        assert!(step_of(&m3).gives.contains(&(3815, 1)));

        // Grade 3 member cannot access Grade 1 trader Pano.
        let mut pano_blocked = started_ctx(45, 0, 7078, 3);
        pano_blocked.item_counts.insert(3815, 1);
        pano_blocked.item_counts.insert(3492, 5);
        pano_blocked.item_counts.insert(3495, 5);
        assert!(on_event(336, &pano_blocked, "dx_3493", &mut fixed_rng(0.0)).actions.is_empty());

        // Grade 1 trader direct exchange and gamble rare coin
        let mut pano = started_ctx(45, 0, 7078, 3);
        pano.item_counts.insert(3813, 1);
        pano.item_counts.insert(3492, 5);
        pano.item_counts.insert(3495, 5);
        assert_eq!(step_of(&on_event(336, &pano, "dx_3493", &mut fixed_rng(0.0))).gives, vec![(3493, 1)]);
        let win = on_event(336, &pano, "gm_1_3496", &mut fixed_rng(0.0));
        assert_eq!(step_of(&win).gives, vec![(3496, 1)]);
        let lose = on_event(336, &pano, "gm_1_3496", &mut fixed_rng(0.9));
        assert!(step_of(&lose).gives.is_empty());

        // Redeem Sorint prize p206 (Demon's Staff)
        let mut prize = started_ctx(45, 0, 7232, 3);
        prize.item_counts.insert(3813, 1);
        prize.item_counts.insert(3478, 1);
        prize.item_counts.insert(3493, 1);
        prize.item_counts.insert(3486, 13);
        assert_eq!(step_of(&on_event(336, &prize, "p206", &mut fixed_rng(0.0))).gives, vec![(206, 1)]);
    }

    #[test]
    fn q343_q344_q345_q351_core_flows() {
        // Q343 Cema + Icarus + Masha active-round guard + Trumpin
        let mut c343 = started_ctx(40, 12, 7834, 1);
        c343.item_counts.insert(4364, 200);
        assert_eq!(step_of(&on_event(343, &c343, "trade_4365", &mut fixed_rng(0.0))).gives, vec![(4365, 1)]);
        c343.active_npc_talk_id = 7835;
        c343.item_counts.insert(4365, 1);
        assert_eq!(step_of(&on_event(343, &c343, "icarus_drink", &mut fixed_rng(0.0))).gives, vec![(955, 1)]);
        c343.active_npc_talk_id = 7934;
        c343.variables.insert("masha_rps".to_owned(), "2".to_owned());
        assert!(on_event(343, &c343, "masha_start", &mut fixed_rng(0.0)).actions.is_empty());
        c343.active_npc_talk_id = 7935;
        c343.variables.insert("trumpin_active".to_owned(), "1".to_owned());
        c343.variables.insert("trumpin_streak".to_owned(), "4".to_owned());
        assert_eq!(step_of(&on_event(343, &c343, "trumpin_heads", &mut fixed_rng(0.0))).gives, vec![(4364, 310)]);

        // Secondary NPC emitted links across Q336, Q343, Q345, Q351, Q355 must match event_npcs.
        let mut sec_336 = started_ctx(60, 0, 7232, 3);
        sec_336.item_counts.insert(3813, 1);
        for &npc in &[7232, 7078, 7092, 7847, 7165, 7200, 7688, 7183, 7673, 7696] {
            sec_336.active_npc_talk_id = npc;
            for ev in extract_event_links(336, on_talk(336, &sec_336, npc, &mut fixed_rng(0.0)).html.as_deref().unwrap_or("")) {
                assert_event_valid_for_npc(336, npc, &ev);
            }
        }
        let mut b336 = started_ctx(60, 0, 7702, 1);
        b336.item_counts.insert(3811, 1);
        for ev in extract_event_links(336, on_talk(336, &b336, 7702, &mut fixed_rng(0.0)).html.as_deref().unwrap_or("")) {
            assert_event_valid_for_npc(336, 7702, &ev);
        }
        for (qid, npc, cond, items) in [
            (343, 7834, 1, vec![(4364, 400)]),
            (343, 7835, 1, vec![(4365, 1)]),
            (343, 7934, 1, vec![(4364, 10)]),
            (343, 7935, 1, vec![(4364, 10)]),
            (344, 7754, 3, vec![]),
            (344, 7754, 5, vec![]),
            (345, 7912, 2, vec![]),
            (345, 7971, 1, vec![(4280, 3)]),
            (345, 7973, 3, vec![(4281, 1), (4274, 1), (4275, 1), (4276, 1), (4277, 1), (4278, 1)]),
            (351, 7969, 1, vec![(4297, 5), (4298, 2)]),
            (351, 7897, 2, vec![(4407, 10)]),
            (355, 7929, 1, vec![(4350, 1)]),
        ] {
            let mut sctx = started_ctx(60, 12, npc, cond);
            for (iid, qty) in items {
                sctx.item_counts.insert(iid, qty);
            }
            for ev in extract_event_links(qid, on_talk(qid, &sctx, npc, &mut fixed_rng(0.0)).html.as_deref().unwrap_or("")) {
                assert_event_valid_for_npc(qid, npc, &ev);
            }
        }

        // Q344 Gilmore relic path
        let mut c344 = started_ctx(48, 0, 7754, 1);
        c344.item_counts.insert(4269, 100);
        let rel = on_event(344, &c344, "turn_in", &mut fixed_rng(0.05));
        assert_eq!(step_of(&rel).variables.get("cond").map(String::as_str), Some("3"));
        c344.variables.insert("cond".to_owned(), "3".to_owned());
        c344.variables.insert("saved".to_owned(), "100".to_owned());
        assert_eq!(step_of(&on_event(344, &c344, "claim_relic", &mut fixed_rng(0.1))).gives, vec![(4270, 1)]);
        for (relic_npc, relic_item, expected_cond, expected_gives) in [
            (7756, 4270, "5", vec![(57, 6500)]),
            (7623, 4271, "6", vec![(57, 5000), (4044, 1)]),
            (7704, 4272, "7", vec![(57, 5000), (4043, 1)]),
            (7857, 4273, "8", vec![(57, 5000), (4042, 1)]),
        ] {
            let mut rctx = started_ctx(48, 0, relic_npc, 4);
            rctx.variables.insert("saved".to_owned(), "100".to_owned());
            rctx.item_counts.insert(relic_item, 1);
            let handin_out = on_talk(344, &rctx, relic_npc, &mut fixed_rng(0.0));
            let handin = step_of(&handin_out);
            assert_eq!(handin.variables.get("cond").map(String::as_str), Some(expected_cond));
            assert_eq!(handin.variables.get("saved").map(String::as_str), Some("100"));
            let mut bctx = started_ctx(48, 0, 7754, expected_cond.parse().unwrap());
            bctx.variables = handin.variables.clone();
            let bonus_out = on_event(344, &bctx, "claim_bonus", &mut fixed_rng(0.0));
            let bonus = step_of(&bonus_out);
            assert_eq!(bonus.gives, expected_gives);
            assert_eq!(bonus.variables.get("cond").map(String::as_str), Some("1"));
            assert_eq!(bonus.variables.get("saved").map(String::as_str), Some("0"));
        }

        // Q345 bones -> Xenovia -> Medium Jar -> Dorothy finish
        let mut c345 = started_ctx(35, 0, 7912, 2);
        c345.item_counts.insert(57, 1000);
        assert_eq!(step_of(&on_event(345, &c345, "buy_powder", &mut fixed_rng(0.0))).gives, vec![(4281, 1)]);
        c345.active_npc_talk_id = 7973;
        c345.variables.insert("cond".to_owned(), "3".to_owned());
        c345.item_counts.insert(4281, 1);
        for b in [4274, 4275, 4276, 4277, 4278] {
            c345.item_counts.insert(b, 1);
        }
        assert_eq!(step_of(&on_event(345, &c345, "summon_spirit", &mut fixed_rng(0.9))).variables.get("spirit").map(String::as_str), Some("3"));
        c345.active_npc_talk_id = 7970;
        c345.variables.insert("cond".to_owned(), "8".to_owned());
        c345.variables.insert("spirit".to_owned(), "3".to_owned());
        assert!(step_of(&on_event(345, &c345, "finish", &mut fixed_rng(0.5))).gives.contains(&(4407, 5)));

        // Q351 Heine fangs + barrels + Roman trade
        let mut c351 = started_ctx(32, 0, 7969, 1);
        c351.item_counts.insert(4297, 10);
        assert_eq!(step_of(&on_event(351, &c351, "sell_fangs", &mut fixed_rng(0.0))).gives, vec![(57, 3880 + 200)]);
        c351.item_counts.insert(4298, 2);
        assert!(step_of(&on_event(351, &c351, "sell_barrels", &mut fixed_rng(0.0))).gives.contains(&(4407, 2)));
        c351.active_npc_talk_id = 7897;
        c351.item_counts.insert(4407, 6);
        assert_eq!(step_of(&on_event(351, &c351, "rom_11", &mut fixed_rng(0.0))).gives, vec![(1894, 1), (57, 210)]);
    }
}
