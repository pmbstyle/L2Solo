//! Pure-safe, zero-dependency Lineage 2 Chronicle 4 Seven Signs and Dimensional
//! Diamond exchange rules.

use std::collections::BTreeMap;

pub const SSQ_PREPARE: u8 = 0;
pub const SSQ_COMPETE: u8 = 1;
pub const SSQ_RESULTS: u8 = 2;
pub const SSQ_VALIDATE: u8 = 3;

pub const SIDE_NONE: u8 = 0;
pub const SIDE_DUSK: u8 = 1;
pub const SIDE_DAWN: u8 = 2;

pub const SEAL_AVARICE: u8 = 1;
pub const SEAL_GNOSIS: u8 = 2;
pub const SEAL_STRIFE: u8 = 3;

pub const SEAL_STONE_BLUE: u32 = 6360;
pub const SEAL_STONE_GREEN: u32 = 6361;
pub const SEAL_STONE_RED: u32 = 6362;

pub const ANCIENT_ADENA: u32 = 5575;
pub const ADENA: u32 = 57;
pub const DAWN_CERTIFICATE: u32 = 6388;
pub const RECORD_OF_SEVEN_SIGNS: u32 = 5707;

pub const DAY_MS: i64 = 86_400_000;
pub const HOUR_MS: i64 = 3_600_000;
pub const MINUTE_MS: i64 = 60_000;

pub const FESTIVAL_LEVELS: [i32; 5] = [31, 42, 53, 64, 99];
pub const FESTIVAL_POINTS: [i32; 5] = [60, 70, 100, 120, 150];
pub const FESTIVAL_FEES: [i64; 5] = [2_700, 4_500, 9_000, 13_500, 18_000];

/// NPCs offering Dimensional Diamond exchange.
pub const DIAMOND_EXCHANGE_NPCS: &[u32] = &[
    7006, 7059, 7080, 7134, 7146, 7177, 7233, 7237, 7256, 7320, 7540, 7576, 7836, 7848, 7878,
    7899, 8275, 8320,
];

/// Returns the Ancient Adena value per unit for a C4 seal stone (`6360`/`6361`/`6362`).
#[inline]
pub fn seal_stone_value(item_id: u32) -> Option<i64> {
    match item_id {
        SEAL_STONE_BLUE => Some(3),
        SEAL_STONE_GREEN => Some(5),
        SEAL_STONE_RED => Some(10),
        _ => None,
    }
}

/// Floor integer division matching mathematical `floor(a / b)` for `b > 0`.
#[inline]
pub fn floor_div(a: i64, b: i64) -> i64 {
    debug_assert!(b > 0);
    a.div_euclid(b)
}

/// Days since 1970-01-01 (UTC) for epoch milliseconds.
#[inline]
pub fn utc_day(ms: i64) -> i64 {
    floor_div(ms, DAY_MS)
}

/// Day of week (`0 = Sunday .. 6 = Saturday`) in UTC.
#[inline]
pub fn day_of_week(ms: i64) -> i64 {
    (utc_day(ms) + 4).rem_euclid(7)
}

/// Seven Signs preparation / results pause duration in ms.
#[inline]
pub fn pause_ms(phase_minutes: u32) -> i64 {
    if phase_minutes > 0 {
        (i64::from(phase_minutes) * MINUTE_MS / 20).min(15 * MINUTE_MS)
    } else {
        15 * MINUTE_MS
    }
}

/// Seven Signs competition / validation week duration in ms (when accelerated).
#[inline]
pub fn week_ms(phase_minutes: u32) -> i64 {
    if phase_minutes > 0 {
        i64::from(phase_minutes) * MINUTE_MS
    } else {
        7 * DAY_MS
    }
}

/// UTC timestamp of the most recent Monday at `change_hour:00:00` at or before `now_ms`.
pub fn monday_start_utc(now_ms: i64, change_hour: u8) -> i64 {
    let day = utc_day(now_ms);
    let dow = day_of_week(now_ms);
    let monday_day = day - ((dow + 6) % 7);
    let start = monday_day * DAY_MS + i64::from(change_hour) * HOUR_MS;
    if start > now_ms {
        start - 7 * DAY_MS
    } else {
        start
    }
}

/// Next competition/validation end timestamp from `start_ms`.
pub fn next_week_ms(start_ms: i64, phase_minutes: u32, change_hour: u8) -> i64 {
    if phase_minutes > 0 {
        return start_ms + week_ms(phase_minutes);
    }
    let day = utc_day(start_ms);
    let dow = day_of_week(start_ms);
    let rem = (8 - dow).rem_euclid(7);
    let add = if rem == 0 { 7 } else { rem };
    (day + add) * DAY_MS + i64::from(change_hour) * HOUR_MS
}

/// Winning cabal's Strife seal state during seal validation (`0 = None`, `1 = Dusk`, `2 = Dawn`).
#[inline]
pub fn strife_owner(period: u8, winner: u8, owners: [u8; 4]) -> u8 {
    if period == SSQ_VALIDATE && winner != 0 && owners[SEAL_STRIFE as usize] == winner {
        owners[SEAL_STRIFE as usize]
    } else {
        SIDE_NONE
    }
}

/// C4 Seven Signs Dawn mercenary NPC ID range (`c4_seven_signs.json`).
pub const DAWN_MERCENARY_IDS: [i64; 10] = [
    12722, 12723, 12724, 12725, 12726, 12727, 12728, 12729, 12730, 12731,
];
/// C4 Seven Signs Dusk mercenary NPC ID range (`c4_seven_signs.json`).
pub const DUSK_MERCENARY_IDS: [i64; 10] = [
    12752, 12753, 12754, 12755, 12756, 12757, 12758, 12759, 12760, 12761,
];

/// Scales siege door damage according to the Seal of Strife owner (`seven_signs.strife_effects`).
/// Dusk (`1`) increases door damage to 125%; Dawn (`2`) reduces it to 91%; None (`0`) leaves it unchanged.
#[inline]
pub fn strife_door_damage(strife: u8, damage: i64) -> i64 {
    if damage <= 0 {
        return 0;
    }
    let scaled = match strife {
        SIDE_DUSK => (i128::from(damage) * 125) / 100,
        SIDE_DAWN => (i128::from(damage) * 91) / 100,
        _ => i128::from(damage),
    };
    scaled.max(1).min(i128::from(i64::MAX)) as i64
}

/// Per-player Seven Signs state used in pure standings/cycle calculations.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SsqPlayerRecord {
    pub side: u8,
    pub seal: u8,
    pub contribution: i64,
    pub credit: i64,
    pub bonus: i64,
    pub count: i64,
}

/// Recorded festival bracket high-score entry.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FestivalRecord {
    pub side: u8,
    pub members: Vec<i64>,
    pub score: i64,
}

/// Per-cabal standings breakdown.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TeamStandings {
    pub members: i64,
    pub votes: [i64; 4],
    pub raw: i64,
    pub festival: i64,
    pub stones: i64,
    pub total: i64,
    pub percent: [i64; 4],
}

/// Combined standings result for both cabals plus seal ownership transition.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct StandingsOutcome {
    pub dusk: TeamStandings,
    pub dawn: TeamStandings,
    pub winner: u8,
    pub owners: [u8; 4],
}

/// Festival bracket payout bundle produced by cross-bracket fee redistribution.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct FestivalPoolPayout {
    /// Winning bracket member share payouts `(bracket -> (member_shares, residual_pot))`.
    pub winning_payouts: BTreeMap<u8, (Vec<(i64, i64)>, i64)>,
    /// Final residual pot balance for every bracket touched by redistribution (losing brackets = `0`).
    pub residual_pots: BTreeMap<u8, i64>,
}

/// Pools all losing/tied festival bracket pots and redistributes them proportionally by
/// `FESTIVAL_POINTS` across the winning side's strictly winning brackets.
/// Conserves total fee value (`sum(member_shares) + sum(residual_pots) == sum(initial_pots)`).
pub fn compute_festival_pool_payouts(
    winner: u8,
    pots: &BTreeMap<u8, i64>,
    records_by_bracket_side: &BTreeMap<(u8, u8), FestivalRecord>,
) -> FestivalPoolPayout {
    let mut out = FestivalPoolPayout::default();
    let loser = match winner {
        SIDE_DAWN => SIDE_DUSK,
        SIDE_DUSK => SIDE_DAWN,
        _ => return out,
    };

    let mut losing_pool: i128 = 0;
    let mut win_weight_sum: i128 = 0;
    let mut winning_brackets: Vec<(u8, i128)> = Vec::new();
    let mut losing_brackets: Vec<u8> = Vec::new();

    for (idx, &weight_i32) in FESTIVAL_POINTS.iter().enumerate() {
        let Ok(bracket) = u8::try_from(idx) else {
            break;
        };
        let win_rec = records_by_bracket_side.get(&(bracket, winner));
        let lose_score = records_by_bracket_side
            .get(&(bracket, loser))
            .map_or(0, |r| r.score.max(0));
        let win_score = win_rec.map_or(0, |r| r.score.max(0));
        let pot = pots.get(&bracket).copied().unwrap_or(0).max(0);
        if win_score > lose_score && win_rec.is_some_and(|r| !r.members.is_empty()) {
            let weight = i128::from(weight_i32);
            win_weight_sum += weight;
            winning_brackets.push((bracket, weight));
        } else if pot > 0 {
            losing_pool += i128::from(pot);
            losing_brackets.push(bracket);
        }
    }

    if winning_brackets.is_empty() || win_weight_sum <= 0 {
        return out;
    }

    let mut distributed_pool: i128 = 0;
    for (idx, &(bracket, weight)) in winning_brackets.iter().enumerate() {
        let own_pot = i128::from(pots.get(&bracket).copied().unwrap_or(0).max(0));
        let bonus = if losing_pool > 0 {
            let share = (losing_pool * weight) / win_weight_sum;
            distributed_pool += share;
            share
        } else {
            0
        };
        let mut total_pot = own_pot + bonus;
        // Retain exact integer division remainder on the last winning bracket so zero fees vanish.
        if idx + 1 == winning_brackets.len() && losing_pool > distributed_pool {
            total_pot += losing_pool - distributed_pool;
        }
        let Some(rec) = records_by_bracket_side.get(&(bracket, winner)) else {
            continue;
        };
        let member_count = i128::from(rec.members.len() as u64);
        if member_count <= 0 || total_pot <= 0 {
            let clamped = i64::try_from(total_pot.clamp(0, i128::from(i64::MAX))).unwrap_or(i64::MAX);
            out.residual_pots.insert(bracket, clamped);
            continue;
        }
        let per_member_i128 = (total_pot / member_count).clamp(0, i128::from(i64::MAX));
        let per_member = i64::try_from(per_member_i128).unwrap_or(i64::MAX);
        let residual_i128 = total_pot - per_member_i128 * member_count;
        let residual = i64::try_from(residual_i128.clamp(0, i128::from(i64::MAX))).unwrap_or(i64::MAX);
        let own_pot_i64 = i64::try_from(own_pot.clamp(0, i128::from(i64::MAX))).unwrap_or(i64::MAX);
        let shares: Vec<(i64, i64)> = rec.members.iter().map(|&m| (m, per_member)).collect();
        if per_member > 0 || residual != own_pot_i64 {
            out.winning_payouts.insert(bracket, (shares, residual));
            out.residual_pots.insert(bracket, residual);
        }
    }

    if losing_pool > 0 {
        for bracket in losing_brackets {
            out.residual_pots.insert(bracket, 0);
        }
    }
    out
}

/// Computes Seven Signs team standings, winning cabal, and new seal ownership.
///
/// Uses canonical C4 50/50 weighting and exact integer floor semantics:
/// - Each strictly won festival bracket (`0..5`) contributes `FESTIVAL_POINTS[bracket]`
///   (`[60, 70, 100, 120, 150]`, total `500`), never raw blood-offering counts.
/// - Stone score display floors `500 * raw / total_raw`, while winner comparison uses
///   exact cross-multiplied arithmetic so narrow leads are never erased by rounding.
/// - Seal vote percentages exclude non-voters (`seal == 0`) from the denominator and
///   floor `100 * votes / voted_total`; thresholds are `10%` to retain and `35%` to claim.
pub fn compute_standings(
    players: &BTreeMap<i64, SsqPlayerRecord>,
    records: &BTreeMap<u8, FestivalRecord>,
    prior_owners: [u8; 4],
) -> StandingsOutcome {
    let mut dusk = TeamStandings::default();
    let mut dawn = TeamStandings::default();
    for p in players.values() {
        let team = match p.side {
            SIDE_DUSK => &mut dusk,
            SIDE_DAWN => &mut dawn,
            _ => continue,
        };
        team.members += 1;
        let seal = usize::from(p.seal.min(3));
        if seal > 0 {
            team.votes[seal] += 1;
        }
        team.raw = team.raw.saturating_add(p.contribution.max(0));
    }
    for (&bracket, rec) in records {
        if rec.score <= 0 {
            continue;
        }
        let Some(&bracket_pts) = FESTIVAL_POINTS.get(usize::from(bracket)) else {
            continue;
        };
        let team = match rec.side {
            SIDE_DUSK => &mut dusk,
            SIDE_DAWN => &mut dawn,
            _ => continue,
        };
        team.festival = team.festival.saturating_add(i64::from(bracket_pts));
    }
    let total_raw_i128 = i128::from(dusk.raw) + i128::from(dawn.raw);
    let denom_i128 = total_raw_i128.max(1);
    let dusk_stones = if total_raw_i128 == 0 {
        0
    } else {
        i64::try_from((500_i128 * i128::from(dusk.raw)) / denom_i128).unwrap_or(i64::MAX)
    };
    let dawn_stones = if total_raw_i128 == 0 {
        0
    } else {
        i64::try_from((500_i128 * i128::from(dawn.raw)) / denom_i128).unwrap_or(i64::MAX)
    };
    for (team, stones) in [(&mut dusk, dusk_stones), (&mut dawn, dawn_stones)] {
        team.stones = stones;
        team.total = stones.saturating_add(team.festival);
        // C4 seal vote percentage uses total cabal members (including non-voters with seal == 0).
        if team.members > 0 {
            for seal in 1..=3usize {
                team.percent[seal] = i64::try_from(
                    (i128::from(team.votes[seal]) * 100) / i128::from(team.members),
                )
                .unwrap_or(i64::MAX);
            }
        }
    }
    // Exact unrounded comparison: 500 * raw / denom + festival.
    let dusk_lhs = 500_i128 * i128::from(dusk.raw) + i128::from(dusk.festival) * denom_i128;
    let dawn_rhs = 500_i128 * i128::from(dawn.raw) + i128::from(dawn.festival) * denom_i128;
    let winner = if dusk_lhs == dawn_rhs {
        SIDE_NONE
    } else if dusk_lhs > dawn_rhs {
        SIDE_DUSK
    } else {
        SIDE_DAWN
    };
    let mut owners = [0u8; 4];
    if winner != SIDE_NONE {
        let win_team = if winner == SIDE_DUSK { &dusk } else { &dawn };
        if win_team.members > 0 {
            for seal in 1..=3usize {
                let threshold: i128 = if prior_owners[seal] == winner { 10 } else { 35 };
                if i128::from(win_team.votes[seal]) * 100 >= threshold * i128::from(win_team.members) {
                    owners[seal] = winner;
                }
            }
        }
    }
    StandingsOutcome {
        dusk,
        dawn,
        winner,
        owners,
    }
}

/// Pure cycle state for `seven_signs.cycle_periods`.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SevenSignsCycleState {
    pub cycle: i32,
    pub period: u8,
    pub start: i64,
    pub next: i64,
    pub winner: u8,
    pub owners: [u8; 4],
    pub previous_owners: Option<[u8; 4]>,
    pub players: BTreeMap<i64, SsqPlayerRecord>,
    pub records: BTreeMap<u8, FestivalRecord>,
    pub pots: BTreeMap<u8, i64>,
    pub certificates: BTreeMap<i64, i64>,
    pub runs: BTreeMap<u8, i64>,
    pub best: Option<BTreeMap<u8, i64>>,
}

impl SevenSignsCycleState {
    /// Creates an initial Preparation-period cycle state.
    pub fn initial(now_ms: i64, phase_minutes: u32, change_hour: u8) -> Self {
        let start = if phase_minutes > 0 {
            now_ms
        } else {
            monday_start_utc(now_ms, change_hour)
        };
        Self {
            cycle: 1,
            period: SSQ_PREPARE,
            start,
            next: start + pause_ms(phase_minutes),
            winner: 0,
            owners: [0; 4],
            previous_owners: None,
            players: BTreeMap::new(),
            records: BTreeMap::new(),
            pots: BTreeMap::new(),
            certificates: BTreeMap::new(),
            runs: BTreeMap::new(),
            best: None,
        }
    }

    /// Advances the cycle state by exactly one period transition.
    pub fn advance_step(&mut self, phase_minutes: u32, change_hour: u8) {
        if self.period == SSQ_PREPARE || self.period == SSQ_RESULTS {
            self.period = self.period.saturating_add(1);
            self.next = next_week_ms(self.start, phase_minutes, change_hour);
            return;
        }
        self.start = self.next;
        self.next += pause_ms(phase_minutes);
        if self.period == SSQ_COMPETE {
            self.period = SSQ_RESULTS;
            let standings = compute_standings(&self.players, &self.records, self.owners);
            self.winner = standings.winner;
            self.previous_owners = Some(self.owners);
            self.owners = standings.owners;
            if self.winner != SIDE_NONE {
                let by_side: BTreeMap<(u8, u8), FestivalRecord> = self
                    .records
                    .iter()
                    .map(|(&b, r)| ((b, r.side), r.clone()))
                    .collect();
                let pool_out = compute_festival_pool_payouts(self.winner, &self.pots, &by_side);
                for (bracket, (shares, _residual)) in pool_out.winning_payouts {
                    for (member_id, share) in shares {
                        if share > 0 {
                            if let Some(p) = self.players.get_mut(&member_id) {
                                p.bonus = p.bonus.saturating_add(share);
                            }
                        }
                    }
                    if let Some(res) = pool_out.residual_pots.get(&bracket) {
                        self.pots.insert(bracket, *res);
                    }
                }
                for (bracket, res) in pool_out.residual_pots {
                    self.pots.insert(bracket, res);
                }
            }
        } else {
            self.period = SSQ_PREPARE;
            self.cycle = self.cycle.saturating_add(1);
            self.winner = 0;
            self.previous_owners = None;
            self.records.clear();
            self.certificates.clear();
            self.runs.clear();
            self.best = Some(BTreeMap::new());
            self.players = carry_over_unclaimed_players(&self.players);
        }
    }

    /// Advances the cycle state up to `now_ms`, applying results/payouts and cycle resets.
    pub fn advance(&mut self, now_ms: i64, phase_minutes: u32, change_hour: u8) {
        let mut guard = 0usize;
        while now_ms >= self.next && guard < 10_000 {
            guard += 1;
            self.advance_step(phase_minutes, change_hour);
        }
    }
}

/// Retains only players with non-zero unclaimed `credit` or `bonus`, resetting side/seal.
pub fn carry_over_unclaimed_players(
    players: &BTreeMap<i64, SsqPlayerRecord>,
) -> BTreeMap<i64, SsqPlayerRecord> {
    players
        .iter()
        .filter(|(_, p)| p.credit != 0 || p.bonus != 0)
        .map(|(&id, p)| {
            (
                id,
                SsqPlayerRecord {
                    side: 0,
                    seal: 0,
                    contribution: 0,
                    credit: p.credit,
                    bonus: p.bonus,
                    count: p.count,
                },
            )
        })
        .collect()
}

/// Checks castle-clan/alliance Dawn-only eligibility (`seven_signs.faction_join`).
#[inline]
pub fn check_castle_clan_alliance_eligibility(
    owner_clan_id: i64,
    ally_id: i64,
    actor_clan_id: i64,
    actor_ally_id: i64,
    rank: i32,
) -> (bool, bool) {
    let castle_clan = (owner_clan_id != 0 && actor_clan_id == owner_clan_id)
        || (ally_id != 0 && actor_ally_id == ally_id);
    let must_join_dawn = castle_clan && rank >= 2;
    (castle_clan, must_join_dawn)
}

/// Outcome of a validated Seven Signs faction join attempt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FactionJoinOutcome {
    pub take: Vec<(u32, i64)>,
    pub side: u8,
    pub seal: u8,
    pub credit: i64,
    pub contribution: i64,
}

/// Checks Seven Signs faction join rules (`seven_signs.faction_join`).
#[allow(clippy::too_many_arguments)]
pub fn check_faction_join(
    period: u8,
    side: u8,
    seal: u8,
    rank: i32,
    castle: bool,
    has_certificate: bool,
    castle_rules: bool,
    dawn_fee: i64,
    existing_side: u8,
) -> Result<FactionJoinOutcome, &'static str> {
    if period != SSQ_COMPETE
        || existing_side != 0
        || !matches!(side, SIDE_DUSK | SIDE_DAWN)
        || !matches!(seal, SEAL_AVARICE..=SEAL_STRIFE)
    {
        return Err("invalid_join");
    }
    if rank < 1 {
        return Err("rank_too_low");
    }
    if castle_rules && castle && rank >= 2 && side == SIDE_DUSK {
        return Err("castle_must_join_dawn");
    }
    let mut take = Vec::new();
    if castle_rules && side == SIDE_DAWN && !castle && rank >= 2 {
        if has_certificate {
            take.push((DAWN_CERTIFICATE, 1));
        } else if dawn_fee > 0 {
            take.push((ADENA, dawn_fee));
        }
    }
    Ok(FactionJoinOutcome {
        take,
        side,
        seal,
        credit: 0,
        contribution: 0,
    })
}

/// Outcome of a Seven Signs stone contribution / conversion / AA claim action.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoneExchangeOutcome {
    pub take: Vec<(u32, i64)>,
    pub give: Vec<(u32, i64)>,
    pub player: SsqPlayerRecord,
}

/// Evaluates `contribute`, `convert`, or `claim` (`seven_signs.contribution_exchange`).
#[allow(clippy::too_many_arguments)]
pub fn evaluate_stone_exchange(
    period: u8,
    winner: u8,
    side: u8,
    player_side: u8,
    player_seal: u8,
    player_count: i64,
    action: &str,
    item_id: u32,
    count: i64,
    contribution: i64,
    credit: i64,
    bonus: i64,
    limit: i64,
) -> Result<StoneExchangeOutcome, &'static str> {
    if side == 0 || side != player_side {
        return Err("not_registered_side");
    }
    match action {
        "contribute" => {
            if period != SSQ_COMPETE {
                return Err("wrong_period");
            }
            if count <= 0 || count > i64::from(i32::MAX) {
                return Err("invalid_amount");
            }
            let Some(value) = seal_stone_value(item_id) else {
                return Err("unknown_stone");
            };
            let delta = count.checked_mul(value).ok_or("credit_overflow")?;
            let new_contrib = contribution.checked_add(delta).ok_or("credit_overflow")?;
            if new_contrib > limit {
                return Err("contribution_limit");
            }
            let new_credit = credit.checked_add(delta).ok_or("credit_overflow")?;
            if new_credit > i64::from(i32::MAX) {
                return Err("credit_overflow");
            }
            Ok(StoneExchangeOutcome {
                take: vec![(item_id, count)],
                give: Vec::new(),
                player: SsqPlayerRecord {
                    side,
                    seal: player_seal,
                    contribution: new_contrib,
                    credit: new_credit,
                    bonus,
                    count: player_count.saturating_add(count),
                },
            })
        }
        "convert" => {
            if period != SSQ_VALIDATE || winner != side {
                return Err("not_winner");
            }
            if count <= 0 || count > i64::from(i32::MAX) {
                return Err("invalid_amount");
            }
            let Some(value) = seal_stone_value(item_id) else {
                return Err("unknown_stone");
            };
            let aa = count.checked_mul(value).ok_or("credit_overflow")?;
            if aa > i64::from(i32::MAX) {
                return Err("credit_overflow");
            }
            Ok(StoneExchangeOutcome {
                take: vec![(item_id, count)],
                give: vec![(ANCIENT_ADENA, aa)],
                player: SsqPlayerRecord {
                    side,
                    seal: player_seal,
                    contribution,
                    credit,
                    bonus,
                    count: player_count,
                },
            })
        }
        "claim" => {
            if period != SSQ_VALIDATE || winner != side {
                return Err("not_winner");
            }
            if credit < 0 || bonus < 0 {
                return Err("invalid_award");
            }
            let total = credit.checked_add(bonus).ok_or("credit_overflow")?;
            if total <= 0 {
                return Err("invalid_award");
            }
            if total > i64::from(i32::MAX) {
                return Err("credit_overflow");
            }
            Ok(StoneExchangeOutcome {
                take: Vec::new(),
                give: vec![(ANCIENT_ADENA, total)],
                player: SsqPlayerRecord {
                    side,
                    seal: player_seal,
                    contribution,
                    credit: 0,
                    bonus: 0,
                    count: 0,
                },
            })
        }
        _ => Err("invalid_action"),
    }
}

/// Evaluates Ancient Adena -> Adena 1:1 cash-out (`seven_signs.claim_and_cash`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CashCheckOutcome {
    pub open: bool,
    pub allowed: bool,
    pub take_item: u32,
    pub take_count: i64,
    pub give_item: u32,
    pub give_count: i64,
    pub rate: &'static str,
}

#[inline]
pub fn check_ancient_adena_cash(period: u8, count: i64) -> CashCheckOutcome {
    let open = matches!(period, SSQ_RESULTS | SSQ_VALIDATE);
    let allowed = open && count >= 1 && count <= i64::from(i32::MAX);
    CashCheckOutcome {
        open,
        allowed,
        take_item: ANCIENT_ADENA,
        take_count: count,
        give_item: ADENA,
        give_count: count,
        rate: "1:1",
    }
}

/// Evaluates necropolis/catacomb access (`seven_signs.dungeon_access`).
/// Returns `(accessible, controls)`.
#[inline]
pub fn check_dungeon_access(
    period: u8,
    winner: u8,
    owners: [u8; 4],
    side: u8,
    seal: u8,
) -> (bool, bool) {
    let controls = usize::from(seal) < owners.len()
        && seal != 0
        && winner != SIDE_NONE
        && owners[usize::from(seal)] == winner;
    if side == SIDE_NONE {
        return (false, controls);
    }
    let accessible = if period == SSQ_VALIDATE && winner != SIDE_NONE {
        side == winner && controls
    } else {
        true
    };
    (accessible, controls)
}

/// Festival timing window (`seven_signs.festival_round`, from `C4Spec/SevenSigns.lean`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FestivalWindow {
    pub unit: i64,
    pub opening: i64,
    pub start: i64,
    pub end: i64,
    pub eligible: bool,
}

pub fn festival_window(
    now_ms: i64,
    phase_minutes: u32,
    state_period: u8,
    state_start: i64,
    state_next: i64,
) -> FestivalWindow {
    let unit = if phase_minutes > 0 {
        (i64::from(phase_minutes) * MINUTE_MS / 80).min(MINUTE_MS)
    } else {
        MINUTE_MS
    };
    let opening = if state_period == SSQ_PREPARE {
        state_next
    } else {
        state_start
    };
    let cycle = 38 * unit;
    let start = opening + floor_div(now_ms - opening, cycle) * cycle + 20 * unit;
    let end = start + 18 * unit;
    let eligible = state_period == SSQ_COMPETE && now_ms >= start && now_ms < end;
    FestivalWindow {
        unit,
        opening,
        start,
        end,
        eligible,
    }
}

/// Stone counts required for a festival bracket fee (`blue`, `green`, `red`).
#[inline]
pub fn festival_stone_counts(bracket: usize) -> Option<(i64, i64, i64)> {
    let fee = *FESTIVAL_FEES.get(bracket)?;
    Some((fee / 3, fee / 5, fee / 10))
}

/// Outcome of a festival party registration check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FestivalRegisterOutcome {
    pub ok: bool,
    pub pot_delta: i64,
    pub pot_after: i64,
    pub stones_taken: Vec<(u32, i64)>,
    pub stone_entries: usize,
    pub state_changed: bool,
}

#[allow(clippy::too_many_arguments)]
pub fn check_festival_register(
    period: u8,
    leader: bool,
    party_size: i64,
    min_players: i64,
    all_online_alive: bool,
    all_same_side: bool,
    all_within_500: bool,
    all_level_ok: bool,
    no_existing_run: bool,
    fee_paid: bool,
    fee: i64,
    stone_value: i64,
    stone_id: u32,
) -> FestivalRegisterOutcome {
    let ok = period == SSQ_COMPETE
        && leader
        && party_size >= min_players
        && all_online_alive
        && all_same_side
        && all_within_500
        && all_level_ok
        && no_existing_run
        && fee_paid
        && stone_value > 0
        && fee >= 0;
    if !ok {
        return FestivalRegisterOutcome {
            ok: false,
            pot_delta: 0,
            pot_after: 0,
            stones_taken: Vec::new(),
            stone_entries: 0,
            state_changed: false,
        };
    }
    let taken_count = fee / stone_value;
    FestivalRegisterOutcome {
        ok: true,
        pot_delta: fee,
        pot_after: fee,
        stones_taken: vec![(stone_id, taken_count)],
        stone_entries: 1,
        state_changed: true,
    }
}

/// Evaluates whether a festival blood offering submission counts toward score.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn check_festival_score(
    admitted: bool,
    same_start: bool,
    before_end: bool,
    member_in_roster: bool,
    within_1300: bool,
    offering: i64,
    already_counted: bool,
) -> (bool, i64) {
    let counted = admitted
        && same_start
        && before_end
        && member_in_roster
        && within_1300
        && !already_counted
        && offering > 0;
    (counted, if counted { offering } else { 0 })
}

/// Prize split outcome for a winning festival record.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FestivalPrizeSplit {
    pub eligible: bool,
    pub share: i64,
    pub distributed: i64,
    pub pot_residual: i64,
    pub bonus_per_member: i64,
}

#[inline]
pub fn compute_festival_prize_split(
    pot: i64,
    members: i64,
    winner_side: u8,
    record_side: u8,
) -> FestivalPrizeSplit {
    if winner_side == 0 || winner_side != record_side || members <= 0 || pot <= 0 {
        return FestivalPrizeSplit {
            eligible: false,
            share: 0,
            distributed: 0,
            pot_residual: pot.max(0),
            bonus_per_member: 0,
        };
    }
    let share = pot / members;
    let distributed = share * members;
    FestivalPrizeSplit {
        eligible: true,
        share,
        distributed,
        pot_residual: pot - distributed,
        bonus_per_member: share,
    }
}

/// Outcome of buying a Record of Seven Signs (`5707`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordBuyOutcome {
    pub ok: bool,
    pub adena_after: i64,
    pub item_gained: Option<u32>,
    pub item_count_delta: i64,
    pub state_changed: bool,
    pub error: Option<&'static str>,
}

#[inline]
pub fn check_record_buy(adena_held: i64, adena_cost: i64, inventory_free: bool) -> RecordBuyOutcome {
    if adena_cost < 0 || adena_held < adena_cost {
        return RecordBuyOutcome {
            ok: false,
            adena_after: adena_held,
            item_gained: None,
            item_count_delta: 0,
            state_changed: false,
            error: Some("insufficient_adena"),
        };
    }
    if !inventory_free {
        return RecordBuyOutcome {
            ok: false,
            adena_after: adena_held,
            item_gained: None,
            item_count_delta: 0,
            state_changed: false,
            error: Some("no_inventory_slot"),
        };
    }
    RecordBuyOutcome {
        ok: true,
        adena_after: adena_held - adena_cost,
        item_gained: Some(RECORD_OF_SEVEN_SIGNS),
        item_count_delta: 1,
        state_changed: true,
        error: None,
    }
}

/// Outcome of using a Record of Seven Signs (`5707`) to inspect a status page.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RecordUseOutcome {
    pub ok: bool,
    pub page: i64,
    pub item_consumed: bool,
    pub item_retained: bool,
    pub state_changed: bool,
}

#[inline]
pub fn check_record_use(item_held: u32, page: i64) -> RecordUseOutcome {
    let ok = item_held == RECORD_OF_SEVEN_SIGNS && (1..=4).contains(&page);
    RecordUseOutcome {
        ok,
        page,
        item_consumed: false,
        item_retained: ok,
        state_changed: false,
    }
}

/// Outcome of a Dimensional Diamond exchange check (`rift.diamond_exchange`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DiamondExchangeOutcome {
    pub ok: bool,
    pub diamonds_after: i64,
    pub scrolls_after: i64,
    pub scroll_mass: i64,
}

#[allow(clippy::too_many_arguments)]
#[inline]
pub fn check_diamond_exchange(
    near_npc: bool,
    in_catalog: bool,
    busy: bool,
    diamonds_held: i64,
    cost: i64,
    recipe_exists: bool,
    reward_stackable: bool,
    free_slot: bool,
    current_load: i64,
    delta_mass: i64,
    max_load: i64,
) -> DiamondExchangeOutcome {
    let weight_ok = delta_mass >= 0
        && current_load
            .checked_add(delta_mass)
            .is_some_and(|total| total <= max_load);
    let ok = near_npc
        && in_catalog
        && !busy
        && recipe_exists
        && cost > 0
        && diamonds_held >= cost
        && (reward_stackable || free_slot)
        && weight_ok;
    if ok {
        DiamondExchangeOutcome {
            ok: true,
            diamonds_after: diamonds_held - cost,
            scrolls_after: 1,
            scroll_mass: delta_mass,
        }
    } else {
        DiamondExchangeOutcome {
            ok: false,
            diamonds_after: diamonds_held,
            scrolls_after: 0,
            scroll_mass: 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seven_signs_cycle_standings_and_rift_helpers_match_c4() {
        assert_eq!(pause_ms(0), 900_000);
        assert_eq!(pause_ms(10), 30_000);
        assert_eq!(week_ms(10), 600_000);
        // Lowering phase_minutes (120 -> 5 or 0 -> 5) must only perform one transition per advance_step call.
        for (start_period, prev_next, want_period) in [
            (SSQ_PREPARE, 120 * MINUTE_MS, SSQ_COMPETE),
            (SSQ_PREPARE, 7 * DAY_MS, SSQ_COMPETE),
            (SSQ_RESULTS, 120 * MINUTE_MS, SSQ_VALIDATE),
            (SSQ_RESULTS, 7 * DAY_MS, SSQ_VALIDATE),
        ] {
            let mut st = SevenSignsCycleState {
                cycle: 3,
                period: start_period,
                start: 0,
                next: prev_next,
                winner: SIDE_DAWN,
                owners: [0, SIDE_DAWN, 0, 0],
                previous_owners: Some([0; 4]),
                players: BTreeMap::new(),
                records: BTreeMap::new(),
                pots: BTreeMap::new(),
                certificates: BTreeMap::new(),
                runs: BTreeMap::new(),
                best: None,
            };
            st.advance_step(5, 18);
            assert_eq!(st.period, want_period);
            assert_eq!(st.cycle, 3);
            assert_eq!(st.next, 5 * MINUTE_MS);
            assert_eq!(st.winner, SIDE_DAWN);
        }
        assert_eq!(monday_start_utc(1_797_422_400_000, 18), 1_797_271_200_000);
        assert_eq!(strife_owner(SSQ_VALIDATE, SIDE_DAWN, [0, 0, 0, SIDE_DAWN]), SIDE_DAWN);
        assert_eq!(strife_owner(SSQ_COMPETE, SIDE_DAWN, [0, 0, 0, SIDE_DAWN]), SIDE_NONE);

        let w = festival_window(0, 0, SSQ_PREPARE, -194_400_000, -193_500_000);
        assert_eq!((w.unit, w.start, w.end, w.eligible), (60_000, -780_000, 300_000, false));
        let w2 = festival_window(100_000, 10, SSQ_PREPARE, 0, 30_000);
        assert_eq!((w2.unit, w2.start, w2.end, w2.eligible), (7_500, 180_000, 315_000, false));

        assert_eq!(festival_stone_counts(0), Some((900, 540, 270)));
        assert!(check_diamond_exchange(true, true, false, 5, 5, true, true, true, 0, 0, 1000).ok);
        assert!(!check_diamond_exchange(true, true, false, 4, 5, true, true, true, 0, 0, 1000).ok);
        assert!(!check_diamond_exchange(true, true, false, 5, 5, true, true, true, i64::MAX, 1, i64::MAX).ok);
        assert!(!check_diamond_exchange(true, true, false, 5, 5, true, true, true, 10, -1, 1000).ok);
        assert!(!check_record_buy(100, -1, true).ok);
        let conv = evaluate_stone_exchange(
            SSQ_VALIDATE,
            SIDE_DUSK,
            SIDE_DUSK,
            SIDE_DUSK,
            SEAL_GNOSIS,
            7,
            "convert",
            SEAL_STONE_RED,
            5,
            50,
            50,
            0,
            1_000_000,
        )
        .unwrap();
        assert_eq!(conv.player.seal, SEAL_GNOSIS);
        assert_eq!(conv.player.count, 7);
        assert_eq!(
            evaluate_stone_exchange(
                SSQ_VALIDATE,
                SIDE_DUSK,
                SIDE_DUSK,
                SIDE_DUSK,
                SEAL_STRIFE,
                0,
                "claim",
                0,
                0,
                0,
                i64::from(i32::MAX),
                1,
                1_000_000,
            ),
            Err("credit_overflow")
        );
        assert_eq!(
            evaluate_stone_exchange(
                SSQ_VALIDATE,
                SIDE_DUSK,
                SIDE_DUSK,
                SIDE_DUSK,
                SEAL_STRIFE,
                0,
                "claim",
                0,
                0,
                0,
                -5,
                10,
                1_000_000,
            ),
            Err("invalid_award")
        );
        assert_eq!(DIAMOND_EXCHANGE_NPCS.len(), 18);
    }

    #[test]
    fn ssq_certificates_and_priest_blessing_match_c4() {
        let ok = evaluate_ssq_certificates(1, true, false, 290, 20_000);
        assert!(ok.allowed && ok.certificates_after == 300 && ok.adena_cost == 10_000 && ok.adena_after == 10_000 && ok.count == 10 && ok.state_changed);
        let capped = evaluate_ssq_certificates(1, true, false, 300, 20_000);
        assert!(!capped.allowed && capped.certificates_after == 300 && capped.count == 0 && !capped.state_changed);
        assert!(!evaluate_ssq_certificates(2, true, false, 0, 20_000).allowed);
        assert!(!evaluate_ssq_certificates(1, true, true, 0, 20_000).allowed);
        assert!(!evaluate_ssq_certificates(1, false, false, 0, 20_000).allowed);
        assert!(!evaluate_ssq_certificates(1, true, false, 0, 9_999).allowed);
        assert!(!evaluate_ssq_certificates(1, true, false, -1, 20_000).allowed);

        assert_eq!(evaluate_ssq_priest_blessing(3, true, 2, 2, 400.0, false, true), (true, Some(4365), 1_200_000));
        assert_eq!(evaluate_ssq_priest_blessing(3, true, 1, 2, 400.0, false, false), (true, Some(4361), 1_200_000));
        assert_eq!(evaluate_ssq_priest_blessing(3, false, 2, 2, 400.0, false, true), (false, None, 1_200_000));
        assert_eq!(evaluate_ssq_priest_blessing(3, true, 2, 2, 501.0, false, true), (false, None, 1_200_000));
        assert_eq!(evaluate_ssq_priest_blessing(3, true, 2, 2, 400.0, true, true), (false, None, 1_200_000));
        assert!(ssq_priest_blessing_spec(SSQ_BLESSING_WINNER_MAGE).is_some_and(|s| !s.is_debuff && s.stats.contains(&("cancelResist", 25.0))));
        assert!(ssq_priest_blessing_spec(SSQ_BLESSING_WINNER_FIGHTER).is_some_and(|s| !s.is_debuff && s.stats.contains(&("maxLoadMul", 1.25))));
        assert!(ssq_priest_blessing_spec(SSQ_BLESSING_LOSER_MAGE).is_some_and(|s| s.is_debuff && s.stats.contains(&("castSpdMul", 0.7))));
        assert!(ssq_priest_blessing_spec(SSQ_BLESSING_LOSER_FIGHTER).is_some_and(|s| s.is_debuff && s.stats.contains(&("pAccuracyCombatAdd", -10.0))));
        assert_eq!(ssq_priest_blessing_spec(4363), None);
    }

    #[test]
    fn mammon_npc_and_forge_match_c4() {
        assert_eq!(mammon_npc_usable(8092, 0, 0, false, false), Some(true));
        assert_eq!(mammon_npc_usable(8112, 0, 0, false, false), Some(true));
        assert_eq!(mammon_npc_usable(8111, 2, 2, true, false), Some(true));
        assert_eq!(mammon_npc_usable(8111, 2, 2, false, true), Some(false));
        assert_eq!(mammon_npc_usable(8113, 2, 2, true, false), Some(true));
        assert_eq!(mammon_npc_usable(8126, 2, 2, false, true), Some(true));
        assert_eq!(mammon_npc_usable(8126, 2, 1, false, true), Some(false));
        assert_eq!(mammon_npc_usable(9999, 2, 2, true, true), None);

        assert_eq!(evaluate_mammon_forge("unseal", 5, 5, 0.0, 0.0, 0.0, f64::INFINITY, false), Some((true, Some(true))));
        assert_eq!(evaluate_mammon_forge("unseal", 5, 4, 0.0, 0.0, 0.0, f64::INFINITY, false), Some((false, Some(false))));
        assert_eq!(evaluate_mammon_forge("unseal", 5, 5, 0.0, 0.0, 0.0, f64::INFINITY, true), Some((false, Some(true))));
        assert_eq!(evaluate_mammon_forge("upgrade", 0, 0, 100.0, 50.0, 40.0, 100.0, false), Some((true, None)));
        assert_eq!(evaluate_mammon_forge("upgrade", 0, 0, 100.0, 50.0, 60.0, 100.0, false), Some((false, None)));
        assert_eq!(evaluate_mammon_forge("upgrade", 1, 1, 0.0, 0.0, 0.0, 100.0, false), Some((false, None)));
        assert_eq!(evaluate_mammon_forge("bogus", 0, 0, 0.0, 0.0, 0.0, 100.0, false), None);
        assert_eq!(evaluate_mammon_forge("upgrade", 0, 0, f64::NAN, 0.0, 0.0, 100.0, false), None);
    }

    #[test]
    fn festival_kill_matches_c4() {
        let tag = FestivalTag {
            key: "1-0".into(),
            start: 1000,
            delay: 60_000,
            offerings: 2,
            counted: false,
            respawn: None,
        };
        let round = FestivalRound {
            admitted: true,
            start: 1000,
            end: 2000,
            members: vec![7, 8],
            score: 3,
        };
        let untagged = evaluate_festival_kill(None, false, None, 7, true, 1500, 10.0, None);
        assert!(!untagged.handled_by_festival && untagged.normal_rewards);
        let ok = evaluate_festival_kill(Some(&tag), true, Some(&round), 7, true, 1500, 1300.0, Some(3));
        assert!(ok.handled_by_festival && !ok.normal_rewards && ok.offerings_added == 2 && ok.counted && ok.respawn_ms == Some(61_500) && ok.score_after == Some(5));
        let far = evaluate_festival_kill(Some(&tag), true, Some(&round), 7, true, 1500, 1301.0, Some(3));
        assert!(far.counted && far.offerings_added == 0 && far.score_after == Some(3) && far.respawn_ms == Some(61_500));
        let no_run = evaluate_festival_kill(Some(&tag), false, None, 7, true, 1500, 10.0, None);
        assert!(no_run.handled_by_festival && !no_run.counted && no_run.respawn_ms.is_none());
    }

    #[test]
    fn standings_50_50_floor_seal_denom_and_festival_pool() {
        // Negative: 501 offerings in bracket 0 (= 60 pts) must NOT beat 100% stones (= 500 pts).
        let mut p_neg = BTreeMap::new();
        p_neg.insert(1, SsqPlayerRecord { side: SIDE_DAWN, seal: 1, contribution: 100_000, credit: 0, bonus: 0, count: 1 });
        let mut r_neg = BTreeMap::new();
        r_neg.insert(0, FestivalRecord { side: SIDE_DUSK, members: vec![2], score: 501 });
        let st_neg = compute_standings(&p_neg, &r_neg, [0; 4]);
        assert_eq!(st_neg.dusk.festival, 60);
        assert_eq!(st_neg.dawn.stones, 500);
        assert_eq!(st_neg.winner, SIDE_DAWN);

        // Positive: winning all 5 brackets with score 1 yields 60+70+100+120+150 = 500 pts.
        let mut r_all = BTreeMap::new();
        for b in 0u8..5 {
            r_all.insert(b, FestivalRecord { side: SIDE_DUSK, members: vec![2], score: 1 });
        }
        let st_all = compute_standings(&p_neg, &r_all, [0; 4]);
        assert_eq!(st_all.dusk.festival, 500);
        assert_eq!(st_all.winner, SIDE_NONE); // 500 vs 500 exact tie

        // Floor display + exact unrounded winner: 2505 vs 2495 => 250 + 249 = 499 (winner Dawn).
        let mut p_narrow = BTreeMap::new();
        p_narrow.insert(1, SsqPlayerRecord { side: SIDE_DAWN, seal: 1, contribution: 2505, credit: 0, bonus: 0, count: 1 });
        p_narrow.insert(2, SsqPlayerRecord { side: SIDE_DUSK, seal: 1, contribution: 2495, credit: 0, bonus: 0, count: 1 });
        let st_narrow = compute_standings(&p_narrow, &BTreeMap::new(), [0; 4]);
        assert_eq!((st_narrow.dawn.stones, st_narrow.dusk.stones), (250, 249));
        assert_eq!(st_narrow.winner, SIDE_DAWN);

        // 35% claim boundary: 69/200 (34.5%) fails, 70/200 (35.0%) succeeds.
        let mk_votes = |yes: i64, total: i64| -> BTreeMap<i64, SsqPlayerRecord> {
            (1..=total).map(|id| (id, SsqPlayerRecord {
                side: SIDE_DAWN,
                seal: if id <= yes { 1 } else { 2 },
                contribution: 10, credit: 0, bonus: 0, count: 1,
            })).collect()
        };
        let st_69 = compute_standings(&mk_votes(69, 200), &BTreeMap::new(), [0; 4]);
        assert_eq!((st_69.dawn.percent[1], st_69.owners[1]), (34, 0));
        let st_70 = compute_standings(&mk_votes(70, 200), &BTreeMap::new(), [0; 4]);
        assert_eq!((st_70.dawn.percent[1], st_70.owners[1]), (35, SIDE_DAWN));

        // 10% retain boundary: 19/200 (9.5%) fails, 20/200 (10.0%) succeeds.
        let st_19 = compute_standings(&mk_votes(19, 200), &BTreeMap::new(), [0, SIDE_DAWN, 0, 0]);
        assert_eq!((st_19.dawn.percent[1], st_19.owners[1]), (9, 0));
        let st_20 = compute_standings(&mk_votes(20, 200), &BTreeMap::new(), [0, SIDE_DAWN, 0, 0]);
        assert_eq!((st_20.dawn.percent[1], st_20.owners[1]), (10, SIDE_DAWN));

        // seal==0 non-voters are included in total team.members denominator.
        let p_zero: BTreeMap<i64, SsqPlayerRecord> = (1..=10).map(|id| (id, SsqPlayerRecord {
            side: SIDE_DAWN,
            seal: if id <= 3 { 1 } else { 0 },
            contribution: 10, credit: 0, bonus: 0, count: 1,
        })).collect();
        let st_zero = compute_standings(&p_zero, &BTreeMap::new(), [0; 4]);
        assert_eq!(st_zero.dawn.percent[1], 30);
        assert_eq!(st_zero.owners[1], 0);
        let p_claim: BTreeMap<i64, SsqPlayerRecord> = (1..=3).map(|id| (id, SsqPlayerRecord {
            side: SIDE_DAWN,
            seal: if id <= 2 { 1 } else { 0 },
            contribution: 10, credit: 0, bonus: 0, count: 1,
        })).collect();
        let st_claim = compute_standings(&p_claim, &BTreeMap::new(), [0; 4]);
        assert_eq!(st_claim.dawn.percent[1], 66);
        assert_eq!(st_claim.owners[1], SIDE_DAWN);

        // Festival fee pool redistribution conserves total fees across winning & losing brackets.
        let mut pots = BTreeMap::new();
        pots.insert(0, 2_700);
        pots.insert(1, 4_500);
        pots.insert(2, 9_000);
        let mut by_side = BTreeMap::new();
        by_side.insert((0, SIDE_DAWN), FestivalRecord { side: SIDE_DAWN, members: vec![10, 11], score: 50 });
        by_side.insert((1, SIDE_DAWN), FestivalRecord { side: SIDE_DAWN, members: vec![12], score: 80 });
        by_side.insert((2, SIDE_DUSK), FestivalRecord { side: SIDE_DUSK, members: vec![20], score: 100 });
        let pooled = compute_festival_pool_payouts(SIDE_DAWN, &pots, &by_side);
        assert_eq!(pooled.residual_pots.get(&2), Some(&0));
        let total_in: i64 = pots.values().sum();
        let total_shares: i64 = pooled.winning_payouts.values().flat_map(|(s, _)| s.iter().map(|&(_, a)| a)).sum();
        let total_res: i64 = pooled.residual_pots.values().sum();
        assert_eq!(total_shares + total_res, total_in);
    }
}

pub const SSQ_CERTIFICATE_CAP: i64 = 300;
pub const SSQ_CERTIFICATE_BATCH: i64 = 10;
pub const SSQ_CERTIFICATE_UNIT_COST: i64 = 1_000;
pub const SSQ_PRIEST_BLESSING_RADIUS: f64 = 500.0;
pub const SSQ_PRIEST_BLESSING_DURATION_MS: i64 = 1_200_000;
pub const SSQ_BLESSING_WINNER_MAGE: i32 = 4365;
pub const SSQ_BLESSING_WINNER_FIGHTER: i32 = 4364;
pub const SSQ_BLESSING_LOSER_MAGE: i32 = 4362;
pub const SSQ_BLESSING_LOSER_FIGHTER: i32 = 4361;

pub const MAMMON_NPC_BLACK_MARKETEER: u32 = 8092;
pub const GNOSIS_NPC_PREACHER: u32 = 8093;
pub const GNOSIS_NPC_ORATOR: u32 = 8094;
pub const MAMMON_NPC_NECRO_GK: u32 = 8111;
pub const MAMMON_NPC_CATA_GK: u32 = 8112;
pub const MAMMON_NPC_MERCHANT: u32 = 8113;
pub const MAMMON_NPC_BLACKSMITH: u32 = 8126;

/// Pure stat specification for Seven Signs Orator (`8094`) / Preacher (`8093`)
/// proximity effects (`4361`/`4362`/`4364`/`4365`).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct SsqPriestBlessingSpec {
    pub name: &'static str,
    pub is_debuff: bool,
    pub category: &'static str,
    pub stats: &'static [(&'static str, f64)],
}

const SSQ_STATS_WINNER_MAGE: &[(&str, f64)] = &[
    ("rootVuln", 0.75),
    ("stunVuln", 0.75),
    ("paralyzeVuln", 0.75),
    ("derangementVuln", 0.75),
    ("cancelResist", 25.0),
];
const SSQ_STATS_WINNER_FIGHTER: &[(&str, f64)] = &[
    ("rootVuln", 0.75),
    ("stunVuln", 0.75),
    ("paralyzeVuln", 0.75),
    ("maxLoadMul", 1.25),
    ("poisonVuln", 0.75),
    ("bleedVuln", 0.75),
];
const SSQ_STATS_LOSER_MAGE: &[(&str, f64)] = &[
    ("sleepVuln", 1.5),
    ("rootVuln", 1.5),
    ("stunVuln", 1.5),
    ("castSpdMul", 0.7),
];
const SSQ_STATS_LOSER_FIGHTER: &[(&str, f64)] = &[
    ("sleepVuln", 1.5),
    ("rootVuln", 1.5),
    ("stunVuln", 1.5),
    ("pAccuracyCombatAdd", -10.0),
];

/// Returns the canonical C4 stat table for a Seven Signs Orator/Preacher effect ID.
#[inline]
pub fn ssq_priest_blessing_spec(effect_id: i32) -> Option<SsqPriestBlessingSpec> {
    match effect_id {
        SSQ_BLESSING_WINNER_MAGE => Some(SsqPriestBlessingSpec {
            name: "Blessing of Prophecy",
            is_debuff: false,
            category: "buff",
            stats: SSQ_STATS_WINNER_MAGE,
        }),
        SSQ_BLESSING_WINNER_FIGHTER => Some(SsqPriestBlessingSpec {
            name: "Blessing of Prophecy",
            is_debuff: false,
            category: "buff",
            stats: SSQ_STATS_WINNER_FIGHTER,
        }),
        SSQ_BLESSING_LOSER_MAGE => Some(SsqPriestBlessingSpec {
            name: "Curse of Destruction",
            is_debuff: true,
            category: "debuff",
            stats: SSQ_STATS_LOSER_MAGE,
        }),
        SSQ_BLESSING_LOSER_FIGHTER => Some(SsqPriestBlessingSpec {
            name: "Curse of Destruction",
            is_debuff: true,
            category: "debuff",
            stats: SSQ_STATS_LOSER_FIGHTER,
        }),
        _ => None,
    }
}

/// Outcome of a Seven Signs festival/registration certificate batch purchase (`seven_signs.certificates`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CertificateOutcome {
    pub allowed: bool,
    pub certificates_after: i64,
    pub adena_cost: i64,
    pub adena_after: i64,
    pub count: i64,
    pub state_changed: bool,
}

/// Evaluates issuing a batch of 10 Seven Signs certificates during Competition period (1).
#[inline]
pub fn evaluate_ssq_certificates(
    period: i64,
    castle_rules: bool,
    siege_active: bool,
    issued: i64,
    adena_held: i64,
) -> CertificateOutcome {
    let batch_cost = SSQ_CERTIFICATE_BATCH * SSQ_CERTIFICATE_UNIT_COST;
    let allowed = period == 1
        && castle_rules
        && !siege_active
        && issued >= 0
        && issued.saturating_add(SSQ_CERTIFICATE_BATCH) <= SSQ_CERTIFICATE_CAP
        && adena_held >= batch_cost;
    if allowed {
        CertificateOutcome {
            allowed: true,
            certificates_after: issued.saturating_add(SSQ_CERTIFICATE_BATCH),
            adena_cost: batch_cost,
            adena_after: adena_held - batch_cost,
            count: SSQ_CERTIFICATE_BATCH,
            state_changed: true,
        }
    } else {
        CertificateOutcome {
            allowed: false,
            certificates_after: issued,
            adena_cost: 0,
            adena_after: adena_held,
            count: 0,
            state_changed: false,
        }
    }
}

/// Evaluates Seven Signs Orator/Preacher blessing application (`seven_signs.priest_blessing`).
/// Returns `(applies, effect_id, duration_ms)`.
#[inline]
pub fn evaluate_ssq_priest_blessing(
    period: i64,
    controls_gnosis: bool,
    side: i64,
    winner: i64,
    distance: f64,
    already_has: bool,
    mage: bool,
) -> (bool, Option<i32>, i64) {
    let applies = period == 3
        && controls_gnosis
        && distance.is_finite()
        && distance >= 0.0
        && distance <= SSQ_PRIEST_BLESSING_RADIUS
        && !already_has
        && matches!(side, 1 | 2)
        && matches!(winner, 1 | 2);
    if !applies {
        return (false, None, SSQ_PRIEST_BLESSING_DURATION_MS);
    }
    let eff_id = match (side == winner, mage) {
        (true, true) => SSQ_BLESSING_WINNER_MAGE,
        (true, false) => SSQ_BLESSING_WINNER_FIGHTER,
        (false, true) => SSQ_BLESSING_LOSER_MAGE,
        (false, false) => SSQ_BLESSING_LOSER_FIGHTER,
    };
    (true, Some(eff_id), SSQ_PRIEST_BLESSING_DURATION_MS)
}

/// Maximum items purchased per single Merchant of Mammon transaction.
pub const MAMMON_MAX_PER_PURCHASE: i64 = 1000;

/// Evaluates whether a player may use a Seven Signs dungeon/Mammon NPC.
/// - `8092` / `8112` (exit / general priest): always usable.
/// - `8111` / `8113` (entrance / Merchant of Mammon): requires winning side holding Seal of Avarice.
/// - `8126` (Blacksmith of Mammon): requires winning side holding Seal of Gnosis.
/// Returns `None` for unrecognized NPC IDs.
#[inline]
pub fn mammon_npc_usable(
    npc_id: i64,
    winner: i64,
    side: i64,
    controls_avarice: bool,
    controls_gnosis: bool,
) -> Option<bool> {
    let winner_side = winner != 0 && side == winner;
    match u32::try_from(npc_id).ok()? {
        MAMMON_NPC_BLACK_MARKETEER | MAMMON_NPC_CATA_GK => Some(true),
        MAMMON_NPC_NECRO_GK | MAMMON_NPC_MERCHANT => Some(winner_side && controls_avarice),
        MAMMON_NPC_BLACKSMITH => Some(winner_side && controls_gnosis),
        _ => None,
    }
}

/// Evaluates Blacksmith of Mammon unseal/upgrade preconditions.
/// Returns `Some((ok, enchant_preserved))` or `None` for unknown actions.
#[allow(clippy::too_many_arguments)]
#[inline]
pub fn evaluate_mammon_forge(
    action: &str,
    from_enchant: i64,
    to_enchant: i64,
    current_load: f64,
    from_mass: f64,
    to_mass: f64,
    max_load: f64,
    pet_locked: bool,
) -> Option<(bool, Option<bool>)> {
    if !current_load.is_finite() || !from_mass.is_finite() || !to_mass.is_finite() || max_load.is_nan()
    {
        return None;
    }
    let (enchant_ok, enchant_preserved) = match action {
        "unseal" => {
            let eq = from_enchant == to_enchant;
            (eq, Some(eq))
        }
        "upgrade" => (from_enchant == 0, None),
        _ => return None,
    };
    let load_ok = current_load + to_mass - from_mass <= max_load;
    Some((enchant_ok && load_ok && !pet_locked, enchant_preserved))
}

/// Seven Signs Festival monster tag (`event.seven_signs_festival_kill`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FestivalTag {
    pub key: String,
    pub start: i64,
    pub delay: i64,
    pub offerings: i64,
    pub counted: bool,
    pub respawn: Option<i64>,
}

/// Active Seven Signs Festival round entry matching `tag.key`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FestivalRound {
    pub admitted: bool,
    pub start: i64,
    pub end: i64,
    pub members: Vec<i64>,
    pub score: i64,
}

/// Outcome of `evaluate_festival_kill`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FestivalKillOutcome {
    pub handled_by_festival: bool,
    pub normal_rewards: bool,
    pub offerings_added: i64,
    pub counted: bool,
    pub respawn_ms: Option<i64>,
    pub score_after: Option<i64>,
}

/// Evaluates Seven Signs Festival monster kill override matching `Festival.kill`.
/// Note: when an active run exists, the tag is not yet counted, and the session has
/// an actor, `counted` and `respawn_ms` are updated even if eligibility fails.
pub fn evaluate_festival_kill(
    tag: Option<&FestivalTag>,
    has_run: bool,
    round: Option<&FestivalRound>,
    actor_id: i64,
    actor_present: bool,
    now: i64,
    distance: f64,
    score_before: Option<i64>,
) -> FestivalKillOutcome {
    let Some(t) = tag else {
        return FestivalKillOutcome {
            handled_by_festival: false,
            normal_rewards: true,
            offerings_added: 0,
            counted: false,
            respawn_ms: None,
            score_after: None,
        };
    };
    if !has_run || t.counted || !actor_present {
        return FestivalKillOutcome {
            handled_by_festival: true,
            normal_rewards: false,
            offerings_added: 0,
            counted: t.counted,
            respawn_ms: t.respawn,
            score_after: score_before,
        };
    }
    let respawn_ms = now.saturating_add(t.delay);
    let eligible = round.is_some_and(|r| {
        r.admitted
            && r.start == t.start
            && now < r.end
            && r.members.contains(&actor_id)
            && distance.is_finite()
            && distance <= 1300.0
    });
    if !eligible {
        return FestivalKillOutcome {
            handled_by_festival: true,
            normal_rewards: false,
            offerings_added: 0,
            counted: true,
            respawn_ms: Some(respawn_ms),
            score_after: round.map(|r| r.score).or(score_before),
        };
    }
    let r = round.unwrap();
    FestivalKillOutcome {
        handled_by_festival: true,
        normal_rewards: false,
        offerings_added: t.offerings,
        counted: true,
        respawn_ms: Some(respawn_ms),
        score_after: Some(r.score.saturating_add(t.offerings)),
    }
}

/// Returns festival monster social clan metadata when defined in C4.
pub fn festival_monster_clan(npc_id: u32) -> Option<(&'static str, f64)> {
    if npc_id == 12622 {
        Some(("door_clan, mercenary_siege_clan", 500.0))
    } else {
        None
    }
}
