//! Seven Signs (`Events/SevenSigns/*`): cycle state, SSQStatus packets, the
//! Priest of Dawn/Dusk dialog and the Record of Seven Signs item.

use l2_c4_protocol::game_responses::{
    encode_action_failed, encode_signs_sky, encode_ssq_status, SsqStatusParams,
};
use l2_c4_protocol::ssq_status::{
    encode_ssq_status_page2, encode_ssq_status_page3, encode_ssq_status_page4,
};

use l2_siege_core::seven_signs::{
    self as ssq_core, compute_standings, strife_owner, SsqPlayerRecord, FESTIVAL_POINTS,
    SIDE_DAWN, SIDE_DUSK,
};
pub(super) use l2_siege_core::seven_signs::{SSQ_COMPETE, SSQ_PREPARE, SSQ_RESULTS, SSQ_VALIDATE};

use crate::config::SevenSignsConfig;
use crate::data_loader::LoadedWorldData;
use crate::persistence::{AddItemSpec, ItemRecord};

use super::items::refresh_actor_equipment_and_stats;
use super::*;

const PERIOD_MESSAGES: [i32; 4] = [1183, 1176, 1184, 1177];
const SEAL_NAMES: [&str; 4] = ["Closed", "Avarice", "Gnosis", "Strife"];
const SIDE_NAMES: [&str; 3] = ["None", "Dusk", "Dawn"];
const RECORD_OF_SEVEN_SIGNS_PRICE: i64 = 500;
const SEAL_STONES: [(u32, &str); 3] = [
    (ssq_core::SEAL_STONE_BLUE, "Blue Seal Stones"),
    (ssq_core::SEAL_STONE_GREEN, "Green Seal Stones"),
    (ssq_core::SEAL_STONE_RED, "Red Seal Stones"),
];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct SsqPlayer {
    pub side: u8,
    pub seal: u8,
    pub contribution: i64,
    pub count: i32,
    pub credit: i32,
    pub bonus: i32,
}

#[derive(Clone, Debug, Default)]
pub(super) struct SevenSignsState {
    pub initialized: bool,
    pub cycle: i32,
    pub period: u8,
    pub start_ms: i64,
    pub next_ms: i64,
    pub winner: u8,
    pub owners: [u8; 4],
    pub previous_owners: Option<[u8; 4]>,
    pub players: HashMap<i64, SsqPlayer>,
}

/// `Rules.periods[period]`.
fn period_name(period: u8) -> &'static str {
    match period {
        0 => "Preparation",
        1 => "Competition",
        2 => "Results",
        _ => "Seal validation",
    }
}

fn pause_ms(cfg: &SevenSignsConfig) -> i64 {
    ssq_core::pause_ms(cfg.phase_minutes)
}

/// JS `Rules.monday(now, hour)` computed in UTC.
fn monday_start(now_ms: i64, hour: u8) -> i64 {
    ssq_core::monday_start_utc(now_ms, hour)
}

fn next_week(start_ms: i64, cfg: &SevenSignsConfig) -> i64 {
    ssq_core::next_week_ms(start_ms, cfg.phase_minutes, cfg.change_hour)
}

impl SevenSignsState {
    /// `SevenSigns.strife()`: the winning cabal (1 = Dusk, 2 = Dawn) when it
    /// controls the Strife seal during seal validation, otherwise 0. The castle
    /// tax ceiling maps this to `[15, 5, 25][strife]`.
    pub(super) fn strife(&self) -> u8 {
        strife_owner(self.period, self.winner, self.owners)
    }

    pub(super) fn initialize(&mut self, cfg: &SevenSignsConfig, now_ms: i64) {
        if !self.initialized {
            let start = if cfg.phase_minutes > 0 {
                now_ms
            } else {
                monday_start(now_ms, cfg.change_hour)
            };
            self.cycle = 1;
            self.period = SSQ_PREPARE;
            self.start_ms = start;
            self.next_ms = start + pause_ms(cfg);
            self.winner = 0;
            self.owners = [0; 4];
            self.previous_owners = None;
            self.initialized = true;
        }
        self.advance(cfg, now_ms);
    }

    pub(super) fn advance(&mut self, cfg: &SevenSignsConfig, now_ms: i64) {
        let mut guard = 0;
        while now_ms >= self.next_ms && guard < 10_000 {
            guard += 1;
            if self.period == SSQ_PREPARE || self.period == SSQ_RESULTS {
                self.period = self.period.saturating_add(1);
                self.next_ms = next_week(self.start_ms, cfg);
                continue;
            }
            self.start_ms = self.next_ms;
            self.next_ms += pause_ms(cfg);
            if self.period == SSQ_COMPETE {
                self.period = SSQ_RESULTS;
                let records = self.core_records();
                let outcome = compute_standings(&records, &std::collections::BTreeMap::new(), self.owners);
                self.winner = outcome.winner;
                self.previous_owners = Some(self.owners);
                self.owners = outcome.owners;
            } else {
                self.period = SSQ_PREPARE;
                self.cycle = self.cycle.saturating_add(1);
                self.winner = 0;
                self.previous_owners = None;
                // Carry only players who still have credit/bonus into the new
                // cycle; their side/seal choices reset like the JS Rules.advance.
                let carried = ssq_core::carry_over_unclaimed_players(&self.core_records());
                self.players = carried
                    .into_iter()
                    .map(|(id, p)| {
                        (
                            id,
                            SsqPlayer {
                                side: p.side,
                                seal: p.seal,
                                contribution: p.contribution,
                                count: p.count as i32,
                                credit: p.credit as i32,
                                bonus: p.bonus as i32,
                            },
                        )
                    })
                    .collect();
            }
        }
    }

    fn core_records(&self) -> std::collections::BTreeMap<i64, SsqPlayerRecord> {
        self.players
            .iter()
            .map(|(&id, p)| {
                (
                    id,
                    SsqPlayerRecord {
                        side: p.side,
                        seal: p.seal,
                        contribution: p.contribution,
                        credit: i64::from(p.credit),
                        bonus: i64::from(p.bonus),
                        count: i64::from(p.count),
                    },
                )
            })
            .collect()
    }

    fn team_standings(&self) -> (ssq_core::TeamStandings, ssq_core::TeamStandings) {
        let outcome = compute_standings(
            &self.core_records(),
            &std::collections::BTreeMap::new(),
            self.owners,
        );
        (outcome.dusk, outcome.dawn)
    }

    fn status_page1(&self, actor_id: i64, now_ms: i64) -> Vec<u8> {
        let p = self.players.get(&actor_id).cloned().unwrap_or_default();
        let (dusk_team, dawn_team) = self.team_standings();
        let dusk_stones = dusk_team.stones as i32;
        let dawn_stones = dawn_team.stones as i32;
        let total = dusk_stones + dawn_stones;
        let dusk_percent = if total > 0 {
            (100.0 * dusk_stones as f64 / total as f64).round() as u8
        } else {
            50
        };
        let remaining = if timefmt::utc_day(self.next_ms) == timefmt::utc_day(now_ms) {
            1287
        } else {
            1286
        };
        let params = SsqStatusParams {
            period: self.period,
            cycle: self.cycle,
            period_message: PERIOD_MESSAGES[usize::from(self.period.min(3))],
            remaining_message: remaining,
            player_cabal: p.side,
            player_seal: p.seal,
            player_stone_contrib: p.contribution.clamp(0, i64::from(i32::MAX)) as i32,
            player_adena_collect: i64::from(p.credit)
                .saturating_add(i64::from(p.bonus))
                .clamp(0, i64::from(i32::MAX)) as i32,
            dusk_stone_score: dusk_stones,
            dusk_festival_score: 0,
            dusk_total_score: dusk_stones,
            dusk_percent,
            dawn_stone_score: dawn_stones,
            dawn_festival_score: 0,
            dawn_total_score: dawn_stones,
            dawn_percent: 100u8.saturating_sub(dusk_percent),
        };
        encode_ssq_status(&params)
    }

    fn status_page2(&self) -> Vec<u8> {
        let scores = [0i32; 10];
        let counts = [0u8; 10];
        encode_ssq_status_page2(self.period, &FESTIVAL_POINTS, &scores, &counts, &[])
    }

    fn status_page3(&self) -> Vec<u8> {
        let owners = [self.owners[1], self.owners[2], self.owners[3]];
        encode_ssq_status_page3(self.period, owners, [0; 3], [0; 3])
    }

    fn status_page4(&self, page: u8) -> Vec<u8> {
        let decided = self.period >= SSQ_RESULTS;
        let outcome_winner = if decided { self.winner } else { 0 };
        let outcome_owners = self.owners;
        let prior = self.previous_owners.unwrap_or(self.owners);
        let mut seal_owners = [0u8; 3];
        let mut messages = [0u16; 3];
        for seal in 1..=3usize {
            let kept = prior[seal] == outcome_winner;
            let message = if outcome_winner == 0 {
                1294
            } else if outcome_owners[seal] == outcome_winner {
                if kept {
                    1289
                } else {
                    1290
                }
            } else if kept {
                1291
            } else {
                1292
            };
            seal_owners[seal - 1] = outcome_owners[seal];
            messages[seal - 1] = message;
        }
        encode_ssq_status_page4(page, self.period, outcome_winner, seal_owners, messages)
    }

    pub(super) fn status_packet(&self, actor_id: i64, page: u8, now_ms: i64) -> Vec<u8> {
        match page {
            1 => self.status_page1(actor_id, now_ms),
            2 => self.status_page2(),
            3 => self.status_page3(),
            other => self.status_page4(other),
        }
    }
}

fn priest_side(npc_self_id: u32) -> Option<u8> {
    if (8078..=8084).contains(&npc_self_id) || matches!(npc_self_id, 8168 | 8692 | 8694) {
        Some(SIDE_DAWN)
    } else if (8085..=8091).contains(&npc_self_id) || matches!(npc_self_id, 8169 | 8693 | 8695) {
        Some(SIDE_DUSK)
    } else {
        None
    }
}

fn escape_html(value: &str) -> String {
    let mut out = String::with_capacity(value.len());
    for ch in value.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            _ => out.push(ch),
        }
    }
    out
}

fn link(action: &str, label: &str) -> String {
    format!(
        "<a action=\"bypass -h seven-signs {action}\">{}</a><br>",
        escape_html(label)
    )
}

pub(super) fn dialog_html(
    state: &SevenSignsState,
    cfg: &SevenSignsConfig,
    npc_name: &str,
    side: u8,
    actor_id: i64,
) -> String {
    dialog_html_with_notice(state, cfg, npc_name, side, actor_id, "")
}

fn dialog_html_with_notice(
    state: &SevenSignsState,
    cfg: &SevenSignsConfig,
    npc_name: &str,
    side: u8,
    actor_id: i64,
    notice: &str,
) -> String {
    let p = state.players.get(&actor_id).cloned().unwrap_or_default();
    let dusk_total = state
        .players
        .values()
        .filter(|x| x.side == SIDE_DUSK)
        .count();
    let dawn_total = state
        .players
        .values()
        .filter(|x| x.side == SIDE_DAWN)
        .count();
    let seal_owners = (1..=3)
        .map(|seal| format!("{}: {}", SEAL_NAMES[seal], SIDE_NAMES[usize::from(state.owners[seal].min(2))]))
        .collect::<Vec<_>>()
        .join(" / ");
    let mut body = String::new();
    if !notice.is_empty() {
        body.push_str(&format!("{}<br><br>", escape_html(notice)));
    }
    body.push_str(&format!(
        "Cycle {} - {}<br>Until {}<br>",
        state.cycle,
        period_name(state.period),
        timefmt::format_local_datetime(state.next_ms)
    ));
    body.push_str(&format!("Dusk {dusk_total} / Dawn {dawn_total}<br>"));
    body.push_str(&format!("{seal_owners}<br>"));
    if p.side != 0 {
        body.push_str(&format!(
            "Your side: {} / {}<br>Points: {} / {} (stones: {})<br>Pending AA: {}<br>",
            SIDE_NAMES[usize::from(p.side.min(2))],
            SEAL_NAMES[usize::from(p.seal.min(3))],
            p.contribution,
            cfg.max_contribution,
            p.count,
            i64::from(p.credit).saturating_add(i64::from(p.bonus))
        ));
    }
    if state.period == SSQ_COMPETE && p.side == 0 {
        body.push_str("Choose one seal for this cycle. You cannot switch sides.<br>");
        if side == SIDE_DAWN && cfg.castle_rules && cfg.dawn_fee > 0 {
            body.push_str(&format!(
                "After the second transfer without a castle: one certificate or {} Adena.<br>",
                cfg.dawn_fee
            ));
        }
        let side_name = SIDE_NAMES[usize::from(side.min(2))];
        for (index, name) in [
            "Avarice - necropolises",
            "Gnosis - catacombs",
            "Strife - castle sieges",
        ]
        .iter()
        .enumerate()
        {
            body.push_str(&link(
                &format!("join {}", index + 1),
                &format!("Join {side_name} / {name}"),
            ));
        }
    }
    if state.period == SSQ_COMPETE && p.side == side {
        for &(stone_id, label) in &SEAL_STONES {
            body.push_str(&link(
                &format!("contribute {stone_id}"),
                &format!("Contribute {label}"),
            ));
        }
    }
    if state.period == SSQ_VALIDATE && state.winner == side && p.side == side {
        for &(stone_id, label) in &SEAL_STONES {
            body.push_str(&link(
                &format!("convert {stone_id}"),
                &format!("Exchange {label} for Ancient Adena"),
            ));
        }
        if i64::from(p.credit).saturating_add(i64::from(p.bonus)) > 0 {
            body.push_str(&link("claim", "Claim Ancient Adena reward"));
        }
    }
    if matches!(state.period, SSQ_RESULTS | SSQ_VALIDATE) {
        body.push_str(&link("cash", "Exchange Ancient Adena for Adena (1:1)"));
    }
    body.push_str(&link(
        "record",
        &format!("Record of Seven Signs ({RECORD_OF_SEVEN_SIGNS_PRICE} Adena)"),
    ));
    body.push_str(&link("home", "Refresh"));
    format!(
        "<html><body><font color=\"LEVEL\">{}</font><br>{}</body></html>",
        escape_html(npc_name),
        body
    )
}

fn ssq_item_spec(world_data: &LoadedWorldData, self_id: u32, amount: i64) -> AddItemSpec {
    if let Some(w) = world_data.item_wire.get(&self_id) {
        return AddItemSpec {
            self_id,
            name: w.name.clone(),
            amount,
            enchant: 0,
            slot: 0,
            stackable: w.stackable,
        };
    }
    let (name, stackable) = match self_id {
        ssq_core::ADENA => ("Adena", true),
        ssq_core::ANCIENT_ADENA => ("Ancient Adena", true),
        ssq_core::RECORD_OF_SEVEN_SIGNS => ("Record of the Seven Signs", false),
        ssq_core::SEAL_STONE_BLUE => ("Blue Seal Stone", true),
        ssq_core::SEAL_STONE_GREEN => ("Green Seal Stone", true),
        ssq_core::SEAL_STONE_RED => ("Red Seal Stone", true),
        _ => ("", false),
    };
    AddItemSpec {
        self_id,
        name: name.to_string(),
        amount,
        enchant: 0,
        slot: 0,
        stackable,
    }
}

fn held_unequipped_amount(items: &[ItemRecord], self_id: u32) -> i64 {
    items
        .iter()
        .filter(|it| it.self_id == self_id && !it.equipped && it.amount > 0)
        .map(|it| it.amount)
        .fold(0i64, i64::saturating_add)
}

fn can_receive_item(
    world_data: &LoadedWorldData,
    items: &[ItemRecord],
    race: i32,
    expand_inv_level: i32,
    self_id: u32,
    amount: i64,
) -> (bool, bool) {
    let spec = ssq_item_spec(world_data, self_id, amount);
    let slot_limit = inventory_limit(race, expand_inv_level).max(0) as usize;
    let slot_rows: Vec<l2_items_core::shop_rules::InventorySlotItem> = items
        .iter()
        .filter(|it| it.amount > 0)
        .map(|it| {
            let stackable = world_data
                .item_wire
                .get(&it.self_id)
                .is_some_and(|w| w.stackable);
            l2_items_core::shop_rules::InventorySlotItem {
                self_id: it.self_id,
                stackable,
                amount: it.amount,
                equipped: it.equipped,
            }
        })
        .collect();
    let summary = l2_items_core::shop_rules::account_inventory_slots(&slot_rows);
    let used_slots = summary
        .stack_kinds
        .saturating_add(summary.non_stack_slots);
    let existing_stack = if spec.stackable {
        items
            .iter()
            .find(|it| it.self_id == self_id && it.enchant == 0 && it.amount > 0)
            .map(|it| it.amount)
    } else {
        None
    };
    let stack_ok = match existing_stack {
        Some(cur) => cur
            .checked_add(amount)
            .is_some_and(|total| total <= i64::from(i32::MAX)),
        None => amount > 0 && amount <= i64::from(i32::MAX),
    };
    let free_slot = existing_stack.is_some() || used_slots < slot_limit;
    (free_slot, stack_ok)
}

fn ssq_error_text(err: &str) -> &'static str {
    match err {
        "not_registered_side" => "You are not registered with this Priest's cabal.",
        "wrong_period" => "Seal stone contributions are only accepted during the Competition period.",
        "not_winner" => "Only the winning cabal may perform this action during Seal Validation.",
        "contribution_limit" => "That contribution would exceed the cycle contribution limit.",
        "unknown_stone" => "Unknown seal stone.",
        "invalid_amount" => "Invalid item quantity.",
        "credit_overflow" => "Amount exceeds the maximum stack limit.",
        "invalid_award" => "You have no pending Ancient Adena reward to claim.",
        _ => "That request cannot be completed right now.",
    }
}

fn now_ms(state: &WorldState) -> i64 {
    state.epoch_now_ms()
}

pub(super) fn seven_signs_npc_talk(
    state: &mut WorldState,
    conn_id: u64,
    npc_object_id: u32,
    npc_self_id: u32,
    npc_name: &str,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let cfg = state.sim.config.seven_signs.clone();
    if !cfg.enabled {
        return false;
    }
    let Some(side) = priest_side(npc_self_id) else {
        return false;
    };
    let now = now_ms(state);
    state.sim.seven_signs.initialize(&cfg, now);
    let actor_id = match state.sessions.get(&conn_id).and_then(|s| s.actor.as_ref()) {
        Some(a) => a.char_id,
        None => return false,
    };
    let html = dialog_html(&state.sim.seven_signs, &cfg, npc_name, side, actor_id);
    send_npc_html(&mut state.sessions, conn_id, npc_object_id, &html, outbound);
    true
}

pub(super) fn seven_signs_bypass(
    runtime: &GameRuntime,
    state: &mut WorldState,
    conn_id: u64,
    parts: &[&str],
    outbound: &mut Vec<OutboundCmd>,
) {
    let cfg = state.sim.config.seven_signs.clone();
    if !cfg.enabled {
        return;
    }
    let Some(cmd) = parts.get(1).copied() else {
        return;
    };
    let now = now_ms(state);
    state.sim.seven_signs.initialize(&cfg, now);
    let Some((actor_id, expand_inv_level, busy, npc_obj, npc_self, npc_name)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| {
            if s.phase != ConnPhase::InWorld {
                return None;
            }
            let actor = s.actor.as_ref()?;
            let talk = s.active_npc_talk.as_ref()?;
            let busy = actor.private_store_type != 0
                || s.active_trade.is_some()
                || s.active_merchant_trade.is_some()
                || s.active_enchant_item.is_some();
            Some((
                actor.char_id,
                actor.expand_inventory_level,
                busy,
                talk.object_id,
                talk.self_id,
                talk.name.clone(),
            ))
        })
    else {
        return;
    };
    let is_alive = state
        .hot_world
        .get_entity(actor_id as u32)
        .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0);
    if !is_alive || super::teleport::has_nearby_talk_npc(state, conn_id).is_none() {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    if busy && !matches!(cmd, "home" | "page") {
        let fail = encode_action_failed();
        queue_send(&mut state.sessions, conn_id, &fail, outbound);
        return;
    }
    let side = priest_side(npc_self);
    match cmd {
        "home" | "page" => {
            if let Some(side) = side {
                let html = dialog_html(&state.sim.seven_signs, &cfg, &npc_name, side, actor_id);
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
            }
        }
        "join" => {
            if let Some(side) = side {
                let seal = parts
                    .get(2)
                    .and_then(|v| v.parse::<u8>().ok())
                    .filter(|v| (1..=3).contains(v));
                if let Some(seal) = seal {
                    let period = state.sim.seven_signs.period;
                    let existing_side = state
                        .sim
                        .seven_signs
                        .players
                        .get(&actor_id)
                        .map_or(0, |p| p.side);
                    if let Ok(out) = ssq_core::check_faction_join(
                        period,
                        side,
                        seal,
                        1,
                        false,
                        false,
                        false,
                        0,
                        existing_side,
                    ) {
                        let entry = state
                            .sim
                            .seven_signs
                            .players
                            .entry(actor_id)
                            .or_default();
                        entry.side = out.side;
                        entry.seal = out.seal;
                    }
                }
                let html = dialog_html(&state.sim.seven_signs, &cfg, &npc_name, side, actor_id);
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
            }
        }
        "contribute" | "convert" => {
            let Some(side) = side else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let Some(item_id) = parts.get(2).and_then(|v| v.parse::<u32>().ok()) else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let explicit_count = match parts.get(3) {
                Some(raw) => match raw.parse::<i64>() {
                    Ok(v) => Some(v),
                    Err(_) => {
                        let fail = encode_action_failed();
                        queue_send(&mut state.sessions, conn_id, &fail, outbound);
                        return;
                    }
                },
                None => None,
            };
            let period = state.sim.seven_signs.period;
            let winner = state.sim.seven_signs.winner;
            let p = state
                .sim
                .seven_signs
                .players
                .get(&actor_id)
                .cloned()
                .unwrap_or_default();

            let (held, race, items) = {
                let Ok(st) = runtime.store.lock() else {
                    return;
                };
                let Some(ch) = st.character_by_id(actor_id) else {
                    return;
                };
                (
                    held_unequipped_amount(&ch.items, item_id),
                    ch.race,
                    ch.items,
                )
            };

            let count = match explicit_count {
                Some(c) => c,
                None if cmd == "contribute" => {
                    if let Some(val) = ssq_core::seal_stone_value(item_id) {
                        let budget = cfg.max_contribution.saturating_sub(p.contribution).max(0) / val;
                        if held <= 0 {
                            0
                        } else if budget <= 0 {
                            1
                        } else {
                            held.min(budget)
                        }
                    } else {
                        held.max(1)
                    }
                }
                None => {
                    if let Some(val) = ssq_core::seal_stone_value(item_id) {
                        let max_units = (i64::from(i32::MAX) / val).max(0);
                        held.min(max_units)
                    } else {
                        held
                    }
                }
            };

            if held < count || (explicit_count.is_none() && held <= 0) {
                let notice = "You do not have enough Seal Stones.";
                let html = dialog_html_with_notice(
                    &state.sim.seven_signs,
                    &cfg,
                    &npc_name,
                    side,
                    actor_id,
                    notice,
                );
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                return;
            }

            let outcome = match ssq_core::evaluate_stone_exchange(
                period,
                winner,
                side,
                p.side,
                p.seal,
                i64::from(p.count),
                cmd,
                item_id,
                count,
                p.contribution,
                i64::from(p.credit),
                i64::from(p.bonus),
                cfg.max_contribution,
            ) {
                Ok(out) => out,
                Err(err) => {
                    let html = dialog_html_with_notice(
                        &state.sim.seven_signs,
                        &cfg,
                        &npc_name,
                        side,
                        actor_id,
                        ssq_error_text(err),
                    );
                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                    return;
                }
            };

            let mut give_specs = Vec::with_capacity(outcome.give.len());
            for &(gid, gcount) in &outcome.give {
                let (free_slot, stack_ok) = can_receive_item(
                    &runtime.world_data,
                    &items,
                    race,
                    expand_inv_level,
                    gid,
                    gcount,
                );
                if !free_slot || !stack_ok {
                    let notice = if !free_slot {
                        "Your inventory is full."
                    } else {
                        "Amount exceeds the maximum stack limit."
                    };
                    let html = dialog_html_with_notice(
                        &state.sim.seven_signs,
                        &cfg,
                        &npc_name,
                        side,
                        actor_id,
                        notice,
                    );
                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                    return;
                }
                give_specs.push(ssq_item_spec(&runtime.world_data, gid, gcount));
            }

            let committed = runtime
                .store
                .lock()
                .ok()
                .and_then(|mut st| st.exchange_items(actor_id, &outcome.take, &give_specs).ok())
                .is_some();
            if !committed {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }

            let contrib_after = {
                let entry = state
                    .sim
                    .seven_signs
                    .players
                    .entry(actor_id)
                    .or_default();
                entry.side = outcome.player.side;
                entry.seal = outcome.player.seal;
                entry.contribution = outcome.player.contribution;
                entry.credit = outcome.player.credit.clamp(0, i64::from(i32::MAX)) as i32;
                entry.bonus = outcome.player.bonus.clamp(0, i64::from(i32::MAX)) as i32;
                entry.count = outcome.player.count.clamp(0, i64::from(i32::MAX)) as i32;
                entry.contribution
            };

            refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                false,
                false,
                true,
                outbound,
            );
            let notice = if cmd == "contribute" {
                format!("Contributed {count} Seal Stones. Points: {contrib_after}.")
            } else {
                let aa = outcome.give.first().map_or(0, |&(_, a)| a);
                format!("Exchanged {count} Seal Stones for {aa} Ancient Adena.")
            };
            let html = dialog_html_with_notice(
                &state.sim.seven_signs,
                &cfg,
                &npc_name,
                side,
                actor_id,
                &notice,
            );
            send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
        }
        "claim" => {
            let Some(side) = side else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let period = state.sim.seven_signs.period;
            let winner = state.sim.seven_signs.winner;
            let p = state
                .sim
                .seven_signs
                .players
                .get(&actor_id)
                .cloned()
                .unwrap_or_default();

            let outcome = match ssq_core::evaluate_stone_exchange(
                period,
                winner,
                side,
                p.side,
                p.seal,
                i64::from(p.count),
                "claim",
                0,
                0,
                p.contribution,
                i64::from(p.credit),
                i64::from(p.bonus),
                cfg.max_contribution,
            ) {
                Ok(out) => out,
                Err(err) => {
                    let html = dialog_html_with_notice(
                        &state.sim.seven_signs,
                        &cfg,
                        &npc_name,
                        side,
                        actor_id,
                        ssq_error_text(err),
                    );
                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                    return;
                }
            };

            let (race, items) = {
                let Ok(st) = runtime.store.lock() else {
                    return;
                };
                let Some(ch) = st.character_by_id(actor_id) else {
                    return;
                };
                (ch.race, ch.items)
            };

            let mut give_specs = Vec::with_capacity(outcome.give.len());
            for &(gid, gcount) in &outcome.give {
                let (free_slot, stack_ok) = can_receive_item(
                    &runtime.world_data,
                    &items,
                    race,
                    expand_inv_level,
                    gid,
                    gcount,
                );
                if !free_slot || !stack_ok {
                    let notice = if !free_slot {
                        "Your inventory is full."
                    } else {
                        "Amount exceeds the maximum stack limit."
                    };
                    let html = dialog_html_with_notice(
                        &state.sim.seven_signs,
                        &cfg,
                        &npc_name,
                        side,
                        actor_id,
                        notice,
                    );
                    send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                    return;
                }
                give_specs.push(ssq_item_spec(&runtime.world_data, gid, gcount));
            }

            let committed = runtime
                .store
                .lock()
                .ok()
                .and_then(|mut st| st.exchange_items(actor_id, &outcome.take, &give_specs).ok())
                .is_some();
            if !committed {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }

            let entry = state
                .sim
                .seven_signs
                .players
                .entry(actor_id)
                .or_default();
            entry.credit = outcome.player.credit.clamp(0, i64::from(i32::MAX)) as i32;
            entry.bonus = outcome.player.bonus.clamp(0, i64::from(i32::MAX)) as i32;
            entry.count = outcome.player.count.clamp(0, i64::from(i32::MAX)) as i32;

            refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                false,
                false,
                true,
                outbound,
            );
            let aa = outcome.give.first().map_or(0, |&(_, a)| a);
            let html = dialog_html_with_notice(
                &state.sim.seven_signs,
                &cfg,
                &npc_name,
                side,
                actor_id,
                &format!("Claimed {aa} Ancient Adena."),
            );
            send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
        }
        "cash" => {
            let Some(side) = side else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let explicit_count = match parts.get(2) {
                Some(raw) => match raw.parse::<i64>() {
                    Ok(v) => Some(v),
                    Err(_) => {
                        let fail = encode_action_failed();
                        queue_send(&mut state.sessions, conn_id, &fail, outbound);
                        return;
                    }
                },
                None => None,
            };
            let (held_aa, race, items) = {
                let Ok(st) = runtime.store.lock() else {
                    return;
                };
                let Some(ch) = st.character_by_id(actor_id) else {
                    return;
                };
                (
                    held_unequipped_amount(&ch.items, ssq_core::ANCIENT_ADENA),
                    ch.race,
                    ch.items,
                )
            };
            let count = explicit_count.unwrap_or(held_aa);
            let check = ssq_core::check_ancient_adena_cash(state.sim.seven_signs.period, count);
            if !check.allowed || held_aa < check.take_count {
                let notice = if !check.open {
                    "Ancient Adena exchange is only open during Results and Seal Validation."
                } else if held_aa < check.take_count || count <= 0 {
                    "You do not have enough Ancient Adena."
                } else {
                    "Invalid Ancient Adena amount."
                };
                let html = dialog_html_with_notice(
                    &state.sim.seven_signs,
                    &cfg,
                    &npc_name,
                    side,
                    actor_id,
                    notice,
                );
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                return;
            }
            let (free_slot, stack_ok) = can_receive_item(
                &runtime.world_data,
                &items,
                race,
                expand_inv_level,
                check.give_item,
                check.give_count,
            );
            if !free_slot || !stack_ok {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            let give_spec = ssq_item_spec(&runtime.world_data, check.give_item, check.give_count);
            let committed = runtime
                .store
                .lock()
                .ok()
                .and_then(|mut st| {
                    st.exchange_items(
                        actor_id,
                        &[(check.take_item, check.take_count)],
                        &[give_spec],
                    )
                    .ok()
                })
                .is_some();
            if !committed {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                false,
                false,
                true,
                outbound,
            );
            let html = dialog_html_with_notice(
                &state.sim.seven_signs,
                &cfg,
                &npc_name,
                side,
                actor_id,
                &format!(
                    "Exchanged {} Ancient Adena for {} Adena ({}).",
                    check.take_count, check.give_count, check.rate
                ),
            );
            send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
        }
        "record" => {
            let Some(side) = side else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let (adena_held, race, items) = {
                let Ok(st) = runtime.store.lock() else {
                    return;
                };
                let Some(ch) = st.character_by_id(actor_id) else {
                    return;
                };
                (
                    held_unequipped_amount(&ch.items, ssq_core::ADENA),
                    ch.race,
                    ch.items,
                )
            };
            let (inv_free, stack_ok) = can_receive_item(
                &runtime.world_data,
                &items,
                race,
                expand_inv_level,
                ssq_core::RECORD_OF_SEVEN_SIGNS,
                1,
            );
            let buy = ssq_core::check_record_buy(
                adena_held,
                RECORD_OF_SEVEN_SIGNS_PRICE,
                inv_free && stack_ok,
            );
            if !buy.ok {
                let notice = match buy.error {
                    Some("insufficient_adena") => "You do not have enough Adena.",
                    Some("no_inventory_slot") => "Your inventory is full.",
                    _ => "Cannot purchase the Record of Seven Signs.",
                };
                let html = dialog_html_with_notice(
                    &state.sim.seven_signs,
                    &cfg,
                    &npc_name,
                    side,
                    actor_id,
                    notice,
                );
                send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
                return;
            }
            let Some(record_id) = buy.item_gained else {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            };
            let give_spec = ssq_item_spec(&runtime.world_data, record_id, buy.item_count_delta);
            let committed = runtime
                .store
                .lock()
                .ok()
                .and_then(|mut st| {
                    st.exchange_items(
                        actor_id,
                        &[(ssq_core::ADENA, RECORD_OF_SEVEN_SIGNS_PRICE)],
                        &[give_spec],
                    )
                    .ok()
                })
                .is_some();
            if !committed {
                let fail = encode_action_failed();
                queue_send(&mut state.sessions, conn_id, &fail, outbound);
                return;
            }
            refresh_actor_equipment_and_stats(
                &runtime.world_data,
                &runtime.store,
                state,
                conn_id,
                false,
                false,
                true,
                outbound,
            );
            let html = dialog_html_with_notice(
                &state.sim.seven_signs,
                &cfg,
                &npc_name,
                side,
                actor_id,
                "Purchased Record of the Seven Signs.",
            );
            send_npc_html(&mut state.sessions, conn_id, npc_obj, &html, outbound);
        }
        _ => {
            let fail = encode_action_failed();
            queue_send(&mut state.sessions, conn_id, &fail, outbound);
        }
    }
}

pub(super) fn welcome_packet(state: &mut WorldState) -> Option<Vec<u8>> {
    let cfg = state.sim.config.seven_signs.clone();
    if !cfg.enabled {
        return None;
    }
    let now = now_ms(state);
    state.sim.seven_signs.initialize(&cfg, now);
    let winner = if state.sim.seven_signs.period == SSQ_VALIDATE {
        i32::from(state.sim.seven_signs.winner)
    } else {
        0
    };
    Some(encode_signs_sky(winner))
}

pub(super) fn send_record_status(
    state: &mut WorldState,
    conn_id: u64,
    outbound: &mut Vec<OutboundCmd>,
) -> bool {
    let cfg = state.sim.config.seven_signs.clone();
    let now = now_ms(state);
    state.sim.seven_signs.initialize(&cfg, now);
    let Some(actor_id) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
    else {
        return false;
    };
    let pkt = state.sim.seven_signs.status_packet(actor_id, 1, now);
    queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    true
}

impl GameRuntime {
    pub(super) fn on_request_ssq_status(
        &self,
        state: &mut WorldState,
        conn_id: u64,
        page: u8,
        outbound: &mut Vec<OutboundCmd>,
    ) {
        let cfg = state.sim.config.seven_signs.clone();
        if !cfg.enabled {
            return;
        }
        if !(1..=4).contains(&page) {
            return;
        }
        let Some(actor_id) = state
            .sessions
            .get(&conn_id)
            .and_then(|s| s.actor.as_ref().map(|a| a.char_id))
        else {
            return;
        };
        let now = now_ms(state);
        state.sim.seven_signs.initialize(&cfg, now);
        let pkt = state.sim.seven_signs.status_packet(actor_id, page, now);
        queue_send(&mut state.sessions, conn_id, &pkt, outbound);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use l2_c4_protocol::unframe_body;
    use l2_c4_protocol::wire::PacketReader;
    use l2_hot_world_core::{EntitySpec, DEFAULT_SPATIAL_CELL_SIZE, FLAG_ALIVE, FLAG_REAL_PLAYER};
    use std::path::{Path, PathBuf};
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::Condvar;

    static SSQ_TEST_SEQ: AtomicU64 = AtomicU64::new(1);

    struct LocalTempDir {
        path: PathBuf,
    }

    impl LocalTempDir {
        fn new(tag: &str) -> Self {
            let seq = SSQ_TEST_SEQ.fetch_add(1, Ordering::Relaxed);
            let path = std::env::temp_dir().join(format!(
                "l2_ssq_test_{tag}_{}_{}",
                std::process::id(),
                seq
            ));
            let _ = std::fs::remove_dir_all(&path);
            std::fs::create_dir_all(&path).expect("create temp dir");
            Self { path }
        }
    }

    impl Drop for LocalTempDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.path);
        }
    }

    fn setup_ssq_runtime(tag: &str, npc_self_id: u32, npc_name: &str) -> (LocalTempDir, GameRuntime, u64, i64) {
        let data_dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../data");
        let world_data = Arc::new(LoadedWorldData::load_from_dir(&data_dir).expect("load data"));
        let temp = LocalTempDir::new(tag);
        let (mut store, _) = WorldStore::open(&temp.path.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));
        store.ensure_account("headless_1", "test").unwrap();
        let ch = store
            .create_character(NewCharacterSpec {
                username: "headless_1".to_string(),
                name: "SsqHero".to_string(),
                class_id: 0,
                race: 0,
                sex: 0,
                face: 0,
                hair: 0,
                hair_color: 0,
                level: 20,
                hp: 200.0,
                max_hp: 200.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 50.0,
                max_cp: 50.0,
                loc_x: 83400,
                loc_y: 147943,
                loc_z: -3404,
                starter_items: Vec::new(),
                starter_skills: Vec::new(),
                starter_shortcuts: Vec::new(),
            })
            .unwrap();
        let char_id = ch.id;
        let (_, view) = build_user_info_and_view(&ch, &world_data, 0);
        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: char_id as u32,
                flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                hp: 200.0,
                max_hp: 200.0,
                mp: 100.0,
                max_mp: 100.0,
                cp: 50.0,
                max_cp: 50.0,
                hp_regen: 2.0,
                mp_regen: 1.0,
                cp_regen: 1.0,
                x: 83400.0,
                y: 147943.0,
                z: -3404.0,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        let mut sim = WorldSim::default();
        sim.config.seven_signs.enabled = true;
        sim.config.seven_signs.max_contribution = 50;
        sim.seven_signs = SevenSignsState {
            initialized: true,
            cycle: 1,
            period: SSQ_COMPETE,
            start_ms: (start_ms as i64) - 10_000,
            next_ms: (start_ms as i64) + 3_600_000,
            winner: 0,
            owners: [0; 4],
            previous_owners: None,
            players: HashMap::new(),
        };
        let mut session = ConnSession::new([0u8; 8]);
        session.phase = ConnPhase::InWorld;
        session.username = Some("headless_1".to_string());
        session.selected_char_id = Some(char_id);
        session.actor = Some(view);
        session.active_npc_talk = Some(super::npc_dialog::ActiveNpcTalk {
            self_id: npc_self_id,
            object_id: 900_001,
            name: npc_name.to_string(),
            title: String::new(),
        });
        let mut sessions = HashMap::new();
        sessions.insert(1u64, session);
        let mut char_to_conn = HashMap::new();
        char_to_conn.insert(char_id, 1u64);
        let mut npc_world = NpcWorld::new(start_ms);
        let npc_obj_id = 900_001u32;
        let tmpl = world_data
            .npc_templates
            .get(&npc_self_id)
            .cloned()
            .unwrap_or_else(|| {
                let mut t = (**world_data.npc_templates.values().next().unwrap()).clone();
                t.self_id = npc_self_id;
                t.name = npc_name.to_string();
                Arc::new(t)
            });
        hot_world
            .upsert_entity(EntitySpec {
                entity_id: npc_obj_id,
                flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
                hp: tmpl.max_hp as f32,
                max_hp: tmpl.max_hp as f32,
                mp: tmpl.max_mp as f32,
                max_mp: tmpl.max_mp as f32,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 1.0,
                mp_regen: 1.0,
                cp_regen: 0.0,
                x: 83410.0,
                y: 147943.0,
                z: -3404.0,
                move_speed: tmpl.run_spd as f32,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
        npc_world.npcs.insert(
            npc_obj_id,
            NpcInstance {
                id: npc_obj_id,
                template: tmpl,
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                show_summon_animation: false,
                state_attack: false,
                combat: None,
                spoil: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );
        let initial_world = WorldState {
            sim,
            sessions,
            char_to_conn,
            hot_world,
            aoi_grid: SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap(),
            npc_world,
            geodata: super::geodata::NativeGeodata::new(std::path::PathBuf::new()),
            ground_items: GroundItemWorld::new(),
            arena_duel: None,
            clock: MultiRateClock::new(start_ms),
            wall_clock,
            tick_count: 0,
            last_committed_pos: HashMap::new(),
            last_checkpoint_ms: start_ms,
            closing: false,
            scratch_combat_conns: Vec::new(),
            aoi_online_scratch: Vec::new(),
            aoi_scratch_ids: Vec::new(),
            aoi_desired_actors: HashSet::new(),
            aoi_desired_npcs: HashSet::new(),
            aoi_desired_ground_items: HashSet::new(),
            aoi_arrived_actors: Vec::new(),
            aoi_departed_actors: Vec::new(),
            aoi_arrived_npcs: Vec::new(),
            aoi_departed_npcs: Vec::new(),
            aoi_arrived_ground_items: Vec::new(),
            aoi_departed_ground_items: Vec::new(),
        };
        let runtime = GameRuntime {
            opts: GameServerOptions::default(),
            world_data,
            store,
            admissions: SessionAdmissionBook::new(),
            state: Mutex::new(initial_world),
            tcp: Mutex::new(None),
            tick_stop: (Mutex::new(false), Condvar::new()),
        };
        (temp, runtime, 1, char_id)
    }

    fn give_item(runtime: &GameRuntime, char_id: i64, self_id: u32, amount: i64) {
        let mut st = runtime.store.lock().unwrap();
        let spec = ssq_item_spec(&runtime.world_data, self_id, amount);
        st.add_item(char_id, spec).unwrap();
    }

    fn item_count(runtime: &GameRuntime, char_id: i64, self_id: u32) -> i64 {
        let st = runtime.store.lock().unwrap();
        let ch = st.character_by_id(char_id).unwrap();
        held_unequipped_amount(&ch.items, self_id)
    }

    fn html_of(outbound: &[OutboundCmd]) -> String {
        for cmd in outbound {
            if let OutboundCmd::Send(_, frame) = cmd {
                if let Ok(body) = unframe_body(frame) {
                    if body.first() == Some(&0x0f) {
                        let mut r = PacketReader::new(body);
                        let _ = r.read_d(); // npc_obj_id
                        if let Ok(s) = r.read_s() {
                            return s;
                        }
                    }
                }
            }
        }
        String::new()
    }

    fn hex(bytes: &[u8]) -> String {
        bytes.iter().map(|b| format!("{b:02x}")).collect()
    }

    fn from_hex(text: &str) -> Vec<u8> {
        (0..text.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&text[i..i + 2], 16).unwrap())
            .collect()
    }

    fn competing_state() -> SevenSignsState {
        SevenSignsState {
            initialized: true,
            cycle: 1,
            period: SSQ_COMPETE,
            start_ms: 0,
            next_ms: 0,
            winner: 0,
            owners: [0; 4],
            previous_owners: None,
            players: HashMap::new(),
        }
    }

    #[test]
    fn ssq_status_pages_match_js_golden_bytes() {
        let state = competing_state();
        let page2 = hex(&state.status_packet(0, 2, 0));
        assert_eq!(
            page2,
            "f50201010005013c0000000000000000000000000002460000000000000000000000000003640000000000000000000000000004780000000000000000000000000005960000000000000000000000000000000000000000"
        );
        let page3 = hex(&state.status_packet(0, 3, 0));
        assert_eq!(
            page3,
            "f503010a2303010000000200000003000000000000000000"
        );
        let page4 = hex(&state.status_packet(0, 4, 0));
        assert_eq!(
            page4,
            "f50401000301000e05000002000e05000003000e050000000000000000000000"
        );

        // Page 1: the remaining-days message id (bytes 11..15) depends on the
        // current UTC day, so compare it masked exactly like the wire suite.
        let mut actual = state.status_packet(0, 1, 0);
        for b in actual.iter_mut().take(15).skip(11) {
            *b = 0xee;
        }
        let mut expected = from_hex(
            "f501010100000098040000eeeeeeee0000000000000000000000000000000000000000000032000000000000000000000000320000000000",
        );
        for b in expected.iter_mut().take(15).skip(11) {
            *b = 0xee;
        }
        assert_eq!(actual, expected);
    }

    #[test]
    fn ssq_contribution_exchange_respects_period_side_cap_and_inventory() {
        let (_tmp, rt, conn_id, char_id) = setup_ssq_runtime("contrib", 8078, "Priest of Dawn");
        give_item(&rt, char_id, ssq_core::SEAL_STONE_BLUE, 10);
        give_item(&rt, char_id, ssq_core::SEAL_STONE_RED, 5);

        let mut state = rt.state.lock().unwrap();
        let mut out = Vec::new();
        // Join Dawn / Avarice first during Competition.
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "join", "1"], &mut out);
        assert_eq!(state.sim.seven_signs.players[&char_id].side, SIDE_DAWN);

        // Positive: contribute 5 Blue Seal Stones (5 * 3 = 15 points).
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "contribute", "6360", "5"],
            &mut out,
        );
        assert!(html_of(&out).contains("Contributed 5 Seal Stones"));
        assert_eq!(item_count(&rt, char_id, ssq_core::SEAL_STONE_BLUE), 5);
        let p = &state.sim.seven_signs.players[&char_id];
        assert_eq!(p.contribution, 15);
        assert_eq!(p.count, 5);
        assert_eq!(p.credit, 15);
        let page1 = state.sim.seven_signs.status_packet(char_id, 1, state.epoch_now_ms());
        let mut r = PacketReader::new(&page1);
        let _ = r.read_c(); // page
        let _ = r.read_c(); // period
        let _ = r.read_d(); // cycle
        let _ = r.read_d(); // period message
        let _ = r.read_d(); // remaining message
        let _ = r.read_c(); // cabal
        let _ = r.read_c(); // seal
        let contrib_wire = r.read_d().unwrap();
        assert_eq!(contrib_wire, 15);

        // Negative: 4 Red Seal Stones (4 * 10 = 40) -> 15 + 40 = 55 > cap 50.
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "contribute", "6362", "4"],
            &mut out,
        );
        assert!(html_of(&out).contains("exceed the cycle contribution limit"));
        assert_eq!(item_count(&rt, char_id, ssq_core::SEAL_STONE_RED), 5);
        assert_eq!(state.sim.seven_signs.players[&char_id].contribution, 15);

        // Positive: 3 Red Seal Stones (30) -> 15 + 30 = 45 <= 50.
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "contribute", "6362", "3"],
            &mut out,
        );
        assert!(html_of(&out).contains("Contributed 3 Seal Stones"));
        assert_eq!(item_count(&rt, char_id, ssq_core::SEAL_STONE_RED), 2);
        assert_eq!(state.sim.seven_signs.players[&char_id].contribution, 45);

        // Negative: insufficient stones (request 10 Blue when only 5 held).
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "contribute", "6360", "10"],
            &mut out,
        );
        assert!(html_of(&out).contains("do not have enough Seal Stones"));
        assert_eq!(item_count(&rt, char_id, ssq_core::SEAL_STONE_BLUE), 5);

        // Negative: wrong period (Seal Validation refuses contribution).
        state.sim.seven_signs.period = SSQ_VALIDATE;
        state.sim.seven_signs.winner = SIDE_DAWN;
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "contribute", "6360", "1"],
            &mut out,
        );
        assert!(html_of(&out).contains("only accepted during the Competition period"));
        assert_eq!(item_count(&rt, char_id, ssq_core::SEAL_STONE_BLUE), 5);

        // Positive: winning side converts Seal Stones directly to Ancient Adena in Validation.
        out.clear();
        seven_signs_bypass(
            &rt,
            &mut state,
            conn_id,
            &["seven-signs", "convert", "6362", "2"],
            &mut out,
        );
        assert!(html_of(&out).contains("Exchanged 2 Seal Stones for 20 Ancient Adena"));
        assert_eq!(item_count(&rt, char_id, ssq_core::SEAL_STONE_RED), 0);
        assert_eq!(item_count(&rt, char_id, ssq_core::ANCIENT_ADENA), 20);
    }

    #[test]
    fn ssq_claim_cash_and_record_contract() {
        let (_tmp, rt, conn_id, char_id) = setup_ssq_runtime("claim-cash", 8078, "Priest of Dawn");
        give_item(&rt, char_id, ssq_core::ADENA, 600);

        let mut state = rt.state.lock().unwrap();
        let mut out = Vec::new();
        state.sim.seven_signs.players.insert(
            char_id,
            SsqPlayer {
                side: SIDE_DAWN,
                seal: 1,
                contribution: 100,
                count: 10,
                credit: 70,
                bonus: 30,
            },
        );

        // Negative: cash refused during Competition.
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "cash", "10"], &mut out);
        assert!(html_of(&out).contains("only open during Results and Seal Validation"));

        // Positive: claim during Seal Validation as winner pays 100 AA and zeroes pending.
        state.sim.seven_signs.period = SSQ_VALIDATE;
        state.sim.seven_signs.winner = SIDE_DAWN;
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "claim"], &mut out);
        assert!(html_of(&out).contains("Claimed 100 Ancient Adena"));
        assert_eq!(item_count(&rt, char_id, ssq_core::ANCIENT_ADENA), 100);
        let p = &state.sim.seven_signs.players[&char_id];
        assert_eq!((p.credit, p.bonus, p.count), (0, 0, 0));

        // Negative: second claim with 0 pending is rejected.
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "claim"], &mut out);
        assert!(html_of(&out).contains("no pending Ancient Adena reward"));
        assert_eq!(item_count(&rt, char_id, ssq_core::ANCIENT_ADENA), 100);

        // Negative: cash more AA than held is refused.
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "cash", "150"], &mut out);
        assert!(html_of(&out).contains("do not have enough Ancient Adena"));
        assert_eq!(item_count(&rt, char_id, ssq_core::ANCIENT_ADENA), 100);

        // Positive: cash 40 AA -> +40 Adena (600 -> 640, 100 -> 60 AA).
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "cash", "40"], &mut out);
        assert!(html_of(&out).contains("Exchanged 40 Ancient Adena for 40 Adena"));
        assert_eq!(item_count(&rt, char_id, ssq_core::ANCIENT_ADENA), 60);
        assert_eq!(item_count(&rt, char_id, ssq_core::ADENA), 640);

        // Positive: buy Record of Seven Signs (500 Adena -> item 5707).
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "record"], &mut out);
        assert!(html_of(&out).contains("Purchased Record of the Seven Signs"));
        assert_eq!(item_count(&rt, char_id, ssq_core::ADENA), 140);
        assert_eq!(item_count(&rt, char_id, ssq_core::RECORD_OF_SEVEN_SIGNS), 1);

        // Negative: buying another Record with only 140 Adena is refused.
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "record"], &mut out);
        assert!(html_of(&out).contains("do not have enough Adena"));
        assert_eq!(item_count(&rt, char_id, ssq_core::ADENA), 140);
        assert_eq!(item_count(&rt, char_id, ssq_core::RECORD_OF_SEVEN_SIGNS), 1);

        // Negative: far NPC, dead player, busy player, and non-Priest `record` are all refused.
        let has_action_failed = |cmds: &[OutboundCmd]| {
            cmds.iter().any(|cmd| match cmd {
                OutboundCmd::Send(_, frame) => {
                    unframe_body(frame).is_ok_and(|b| b.first() == Some(&0x25))
                }
                _ => false,
            })
        };
        give_item(&rt, char_id, ssq_core::ADENA, 500);
        // Far NPC
        let _ = state.hot_world.set_position(char_id as u32, 90_000.0, 147_943.0, -3_404.0);
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "record"], &mut out);
        assert!(has_action_failed(&out) && html_of(&out).is_empty());
        assert_eq!(item_count(&rt, char_id, ssq_core::RECORD_OF_SEVEN_SIGNS), 1);
        let _ = state.hot_world.set_position(char_id as u32, 83_400.0, 147_943.0, -3_404.0);
        // Dead player
        let _ = state.hot_world.set_flags(char_id as u32, FLAG_REAL_PLAYER);
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "record"], &mut out);
        assert!(has_action_failed(&out) && html_of(&out).is_empty());
        assert_eq!(item_count(&rt, char_id, ssq_core::RECORD_OF_SEVEN_SIGNS), 1);
        let _ = state.hot_world.set_flags(char_id as u32, FLAG_ALIVE | FLAG_REAL_PLAYER);
        // Busy (active private store)
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().private_store_type = 1;
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "record"], &mut out);
        assert!(has_action_failed(&out) && html_of(&out).is_empty());
        assert_eq!(item_count(&rt, char_id, ssq_core::RECORD_OF_SEVEN_SIGNS), 1);
        state.sessions.get_mut(&conn_id).unwrap().actor.as_mut().unwrap().private_store_type = 0;
        // Non-Priest NPC cannot sell Record of Seven Signs
        if let Some(npc) = state.npc_world.npcs.get_mut(&900_001) {
            let mut t = (*npc.template).clone();
            t.self_id = 7001;
            npc.template = Arc::new(t);
        }
        state.sessions.get_mut(&conn_id).unwrap().active_npc_talk.as_mut().unwrap().self_id = 7001;
        out.clear();
        seven_signs_bypass(&rt, &mut state, conn_id, &["seven-signs", "record"], &mut out);
        assert!(has_action_failed(&out) && html_of(&out).is_empty());
        assert_eq!(item_count(&rt, char_id, ssq_core::RECORD_OF_SEVEN_SIGNS), 1);
    }
}
