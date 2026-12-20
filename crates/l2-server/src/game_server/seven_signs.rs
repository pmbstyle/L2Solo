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

use super::*;

const PERIOD_MESSAGES: [i32; 4] = [1183, 1176, 1184, 1177];
const SEAL_NAMES: [&str; 4] = ["Closed", "Avarice", "Gnosis", "Strife"];
const SIDE_NAMES: [&str; 3] = ["None", "Dusk", "Dawn"];

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct SsqPlayer {
    pub side: u8,
    pub seal: u8,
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
                        contribution: i64::from(p.count),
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
            player_stone_contrib: p.count,
            player_adena_collect: p.credit + p.bonus,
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
    let mut body = format!(
        "Cycle {} - {}<br>Until {}<br>",
        state.cycle,
        period_name(state.period),
        timefmt::format_local_datetime(state.next_ms)
    );
    body.push_str(&format!("Dusk {dusk_total} / Dawn {dawn_total}<br>"));
    body.push_str(&format!("{seal_owners}<br>"));
    if p.side != 0 {
        body.push_str(&format!(
            "Your side: {} / {}<br>Points: {} / {}<br>Pending AA: {}<br>",
            SIDE_NAMES[usize::from(p.side.min(2))],
            SEAL_NAMES[usize::from(p.seal.min(3))],
            p.count,
            cfg.max_contribution,
            p.credit + p.bonus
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
    body.push_str(&link("record", &format!("Record of Seven Signs ({} Adena)", 500)));
    body.push_str(&link("home", "Refresh"));
    format!(
        "<html><body><font color=\"LEVEL\">{}</font><br>{}</body></html>",
        escape_html(npc_name),
        body
    )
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
    _runtime: &GameRuntime,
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
    let Some((actor_id, npc_obj, npc_self, npc_name)) = state
        .sessions
        .get(&conn_id)
        .and_then(|s| {
            let actor = s.actor.as_ref()?;
            let talk = s.active_npc_talk.as_ref()?;
            Some((
                actor.char_id,
                talk.object_id,
                talk.self_id,
                talk.name.clone(),
            ))
        })
    else {
        return;
    };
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
        "record" => {
            let html = "<html><body>Record of Seven Signs<br></body></html>";
            send_npc_html(&mut state.sessions, conn_id, npc_obj, html, outbound);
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
}
