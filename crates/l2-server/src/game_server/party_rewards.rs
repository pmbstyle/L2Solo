//! Party-aware monster-kill EXP/SP distribution and party quest-credit helpers.
//!
//! Aligns party kill rewards with `C4Spec.Party` (v2.1):
//! `reward_participants` (living online party members strictly within 3-D
//! `PARTY_REWARD_RADIUS` of the corpse) -> Strong Type `maxHpMul` ->
//! pet damage shares -> `shares_for_levels_with_rate_and_rng` (squared-level
//! weights, 10-entry bonus table, >=20-level exclusion from bonus index only,
//! truncation + random one-unit remainder distribution from `trunc(pool)` for
//! EXP and SP independently) -> per-member post-share level-gap divisor
//! `1.2^(clamp(memberLevel - npcLevel, 0, 78) - 5)` -> EXP-only overhit bonus
//! -> owner pet share / servitor penalty -> nested-truncation rate & `expMul`
//! scaling (`c4_scale_kill_reward_trunc`) -> progression cap, persistence,
//! karma wash on accepted EXP and packets.
//!
//! `SystemMessage 361` is sent once to the killer when the overhit bonus is
//! active. A killer without eligible party companions delegates to
//! `progression::grant_kill_experience`. Party quest kill credit remains on
//! its separate 2-D 2500 radius / 400 height policy gate.

use l2_c4_protocol::game_responses::{encode_console_text, ConsoleParam};
use l2_cold_world_core::rewards::{
    c4_scale_kill_reward_trunc, calc_strong_type_kill_rewards, mob_experience_rewards,
    progression_preset_multiplier, OVERHIT_MAX_BONUS_RATIO,
};
use l2_hot_combat_core::{distance_2d, CombatRng};
use l2_hot_world_core::FLAG_ALIVE;
use l2_c4_rules_core::{
    evaluate_kill_reward_eligibility, KillRewardCandidate, KILL_REWARD_3D_RANGE_SQ,
};
#[cfg(all(test, feature = "bots"))]
use l2_party_core::{allocate_party_loot, split_party_adena};
use l2_party_core::{
    shares_for_levels_with_rate_and_rng, PartyShare, PARTY_QUEST_MAX_HEIGHT_DIFFERENCE,
    PARTY_QUEST_RADIUS,
};
use l2_progression_verified::resolve_exp_progression;

use super::*;

const CONSOLE_EARNED_EXP_AND_SP: i32 = 95;

/// Resolves the player character that owns a lethal hit (direct player attack
/// or a summon's owner), plus its live session connection.
fn resolve_killer(state: &WorldState, attacker_id: u32) -> Option<(u64, i64)> {
    let attacker_char_id = i64::from(attacker_id);
    let owner_char_id = if state.char_to_conn.contains_key(&attacker_char_id) {
        attacker_char_id
    } else {
        state
            .npc_world
            .summons
            .get(&attacker_id)
            .map(|summon| summon.owner_char_id)?
    };
    let conn_id = *state.char_to_conn.get(&owner_char_id)?;
    let session = state.sessions.get(&conn_id)?;
    if session.phase != ConnPhase::InWorld {
        return None;
    }
    session.actor.as_ref()?;
    Some((conn_id, owner_char_id))
}

fn is_alive_in_world(state: &WorldState, char_id: i64) -> bool {
    state
        .hot_world
        .get_entity(char_id as u32)
        .is_some_and(|snap| (snap.flags & FLAG_ALIVE) != 0)
}

#[inline]
fn within_kill_reward_range(
    x: f32,
    y: f32,
    z: f32,
    target_x: f32,
    target_y: f32,
    target_z: f32,
) -> Option<(f64, f64, f64)> {
    let dx = f64::from(x) - f64::from(target_x);
    let dy = f64::from(y) - f64::from(target_y);
    let dz = f64::from(z) - f64::from(target_z);
    let d2 = dx * dx + dy * dy + dz * dz;
    (d2.is_finite() && d2 < KILL_REWARD_3D_RANGE_SQ).then_some((dx, dy, dz))
}

/// Applies the canonical C4 kill-reward eligibility filter around `killer_pos`,
/// preserving candidate order.
fn filter_eligible_reward_entries<K: Copy>(
    entries: Vec<(K, i64, i32, KillRewardCandidate)>,
    killer_pos: usize,
) -> Vec<(K, i64, i32)> {
    let killer_cand = entries[killer_pos].3;
    let mut party_entry_indexes = Vec::with_capacity(entries.len().saturating_sub(1));
    let mut party_cands = Vec::with_capacity(entries.len().saturating_sub(1));
    for (idx, entry) in entries.iter().enumerate() {
        if idx != killer_pos {
            party_entry_indexes.push(idx);
            party_cands.push(entry.3);
        }
    }
    let (eligible, _, elig_party, _) =
        evaluate_kill_reward_eligibility(true, killer_cand, &party_cands);
    if !eligible {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(1 + elig_party.len());
    let mut pi = 0usize;
    for (idx, &(kind, member, level, _)) in entries.iter().enumerate() {
        if idx == killer_pos {
            out.push((kind, member, level));
        } else if elig_party
            .get(pi)
            .is_some_and(|&pidx| party_entry_indexes[pidx] == idx)
        {
            out.push((kind, member, level));
            pi += 1;
        }
    }
    out
}

#[inline]
fn scaled_party_reward_rates(state: &WorldState) -> (f64, f64, f64) {
    let general = &state.sim.config.general;
    let preset = progression_preset_multiplier(&general.progression_preset);
    (
        preset * general.exp_rate,
        preset * general.sp_rate,
        (preset * general.adena_rate).max(0.0),
    )
}

#[inline]
fn pick_party_share_index(rng: &mut CombatRng, n: usize) -> usize {
    if n <= 1 {
        0
    } else {
        let raw = rng.next_f64();
        (raw.clamp(0.0, 1.0 - f64::EPSILON) * (n as f64)).floor() as usize
    }
}

#[inline]
fn compute_c4_party_shares(
    levels: &[f64],
    base_exp: f64,
    base_sp: f64,
    rng: &mut CombatRng,
) -> Vec<PartyShare> {
    shares_for_levels_with_rate_and_rng(levels, base_exp, base_sp, 1.0, |n| {
        pick_party_share_index(rng, n)
    })
}

/// Applies the C4 per-member post-share level-gap divisor and optional EXP-only
/// overhit multiplier with nested truncations (`C4Spec.Party` v2.1).
#[inline]
fn compute_member_gapped_share(
    share_exp: i64,
    share_sp: i64,
    member_level: i32,
    npc_level: i32,
    overhit_mul: f64,
) -> (f64, f64) {
    let eff_member_level = f64::from(member_level.max(1)).min(f64::from(npc_level) + 78.0);
    let (member_gap_exp, member_gap_sp) = mob_experience_rewards(
        share_exp as f64,
        share_sp as f64,
        eff_member_level,
        f64::from(npc_level),
    );
    let gapped_exp = member_gap_exp.trunc().max(0.0);
    let gapped_sp = member_gap_sp.trunc().max(0.0);
    let overhit_exp = (gapped_exp * overhit_mul).trunc().max(0.0);
    (overhit_exp, gapped_sp)
}

// Keep the upstream calculation as a test oracle. Live bot fights own
// their actual loot rolls, spoil and per-member settlement in bots/loot.
/// Per-member reward share for a bot-only party kill computed by
/// [`compute_bot_party_kill_rewards`].
#[cfg(all(test, feature = "bots"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BotPartyMemberReward {
    pub bot_id: i64,
    pub exp: i64,
    pub sp: i64,
    pub adena: i64,
    pub gets_loot_credit: bool,
}

/// Structured reward outcome for a bot-only party kill.
#[cfg(all(test, feature = "bots"))]
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct BotPartyKillRewards {
    /// `true` when 2+ eligible hunting members shared the kill (C4 party bonus applied);
    /// `false` when 1 eligible member received full solo reward (no party bonus).
    pub is_party_split: bool,
    pub loot_recipient: Option<i64>,
    pub next_loot_cursor: usize,
    pub shares: Vec<BotPartyMemberReward>,
}

/// Computes bot-only party kill XP/SP/adena/loot shares from `LivingWorld` candidates
/// (never pushes cold bots into `PartyRegistry`), reusing the exact C4 party bonus,
/// level-gap, range, remainder, adena-split, and loot-turn rules.
///
/// `base_exp` and `base_sp` must already be Strong-Type scaled (matching
/// `npc_strong_type_rewards_and_max_hp`) and un-rate-scaled; `base_adena` is the
/// un-rate-scaled mob adena pool. Excludes human sessions, `PartyRegistry`
/// members, `party_companion` bots, dead (`bot.dead` or missing `FLAG_ALIVE`),
/// out-of-range (`KILL_REWARD_3D_RANGE_SQ`), missing-from-hot-world,
/// shop/merchant (`afk_shop` / `merchant_title`), and non-hunting town-errand
/// (`is_non_hunting_town_activity`) candidates. Returns `None` when the killer
/// is missing or ineligible.
#[cfg(all(test, feature = "bots"))]
#[allow(clippy::too_many_arguments)]
pub(super) fn compute_bot_party_kill_rewards(
    state: &mut WorldState,
    killer_bot_id: i64,
    candidate_bot_ids: &[i64],
    corpse_pos: (f32, f32, f32),
    mob_level: i32,
    base_exp: f64,
    base_sp: i64,
    base_adena: i64,
    distribution_mode: i32,
    loot_cursor: usize,
) -> Option<BotPartyKillRewards> {
    let mut entries: Vec<((), i64, i32, KillRewardCandidate)> =
        Vec::with_capacity(candidate_bot_ids.len());
    let mut killer_pos: Option<usize> = None;
    for &bot_id in candidate_bot_ids {
        if entries.iter().any(|&(_, existing, _, _)| existing == bot_id) {
            continue;
        }
        if state.char_to_conn.contains_key(&bot_id)
            || state.sim.parties.group_for_char(bot_id).is_some()
        {
            continue;
        }
        let Some(&idx) = state.sim.living.by_id.get(&bot_id) else {
            continue;
        };
        let Some(bot) = state.sim.living.bots.get(idx) else {
            continue;
        };
        if bot.activity == "party_companion"
            || super::bots::living_world::is_non_hunting_town_activity(&bot.activity)
            || bot.afk_shop.is_some()
            || bot.merchant_title.is_some()
        {
            continue;
        }
        let Ok(entity_id) = u32::try_from(bot_id) else {
            continue;
        };
        let Some(snap) = state.hot_world.get_entity(entity_id) else {
            continue;
        };
        let Some((dx, dy, dz)) = within_kill_reward_range(
            snap.x,
            snap.y,
            snap.z,
            corpse_pos.0,
            corpse_pos.1,
            corpse_pos.2,
        ) else {
            continue;
        };
        let level = bot.level.max(1);
        let cand = KillRewardCandidate {
            level: i64::from(level),
            alive: !bot.dead && (snap.flags & FLAG_ALIVE) != 0,
            in_world: true,
            dx,
            dy,
            dz,
        };
        if bot_id == killer_bot_id {
            killer_pos = Some(entries.len());
        }
        entries.push(((), bot_id, level, cand));
    }
    let kpos = killer_pos?;
    let eligible = filter_eligible_reward_entries(entries, kpos);
    if eligible.is_empty() {
        return None;
    }

    let eff_mob_level = mob_level.max(1);
    let (exp_rate, sp_rate, adena_rate) = scaled_party_reward_rates(state);
    let total_adena = ((base_adena.max(0) as f64) * adena_rate).round() as i64;

    // Positive control: a single eligible member gets full solo reward with no party bonus.
    if eligible.len() == 1 {
        let (_, solo_bot_id, solo_level) = eligible[0];
        let (gap_exp, gap_sp) = mob_experience_rewards(
            base_exp.max(1.0),
            base_sp.max(0) as f64,
            f64::from(solo_level),
            f64::from(eff_mob_level),
        );
        let exp = (gap_exp * exp_rate.max(0.0)).round() as i64;
        let sp = (gap_sp * sp_rate.max(0.0)).round() as i64;
        return Some(BotPartyKillRewards {
            is_party_split: false,
            loot_recipient: Some(solo_bot_id),
            next_loot_cursor: loot_cursor,
            shares: vec![BotPartyMemberReward {
                bot_id: solo_bot_id,
                exp: exp.max(0),
                sp: sp.max(0),
                adena: total_adena.max(0),
                gets_loot_credit: true,
            }],
        });
    }

    let levels: Vec<f64> = eligible.iter().map(|&(_, _, lv)| f64::from(lv)).collect();
    let raw_shares = compute_c4_party_shares(
        &levels,
        base_exp,
        base_sp.max(0) as f64,
        &mut state.npc_world.rng,
    );
    if raw_shares.is_empty() {
        return None;
    }
    let eligible_ids: Vec<i64> = eligible.iter().map(|&(_, id, _)| id).collect();
    let adena_split = split_party_adena(total_adena.max(0), &eligible_ids, killer_bot_id);
    let loot_roll = pick_party_share_index(&mut state.npc_world.rng, eligible_ids.len());
    let (loot_recipient, next_loot_cursor) = allocate_party_loot(
        distribution_mode,
        false,
        &eligible_ids,
        loot_cursor,
        loot_roll,
        killer_bot_id,
    );

    let mut out_shares = Vec::with_capacity(raw_shares.len());
    for share in raw_shares {
        let Some(&(_, member_id, member_level)) = eligible.get(share.index) else {
            continue;
        };
        let (gapped_exp, gapped_sp) =
            compute_member_gapped_share(share.exp, share.sp, member_level, eff_mob_level, 1.0);
        let (granted_exp, granted_sp) =
            c4_scale_kill_reward_trunc(gapped_exp, gapped_sp, exp_rate, sp_rate, 1.0);
        let adena = adena_split
            .iter()
            .find_map(|&(id, amt)| (id == member_id).then_some(amt))
            .unwrap_or(0);
        out_shares.push(BotPartyMemberReward {
            bot_id: member_id,
            exp: granted_exp.max(0),
            sp: granted_sp.max(0),
            adena: adena.max(0),
            gets_loot_credit: member_id == loot_recipient,
        });
    }
    Some(BotPartyKillRewards {
        is_party_split: true,
        loot_recipient: Some(loot_recipient),
        next_loot_cursor,
        shares: out_shares,
    })
}

/// Living online party members (and active hot bot companions) within the C4
/// kill-reward radius of the corpse, in party roster order. A solo killer
/// yields only itself when alive and in range.
#[derive(Clone, Copy)]
enum RewardParticipantKind {
    Human(u64),
    BotCompanion,
}

fn companion_level(state: &WorldState, member: i64) -> Option<i32> {
    #[cfg(feature = "bots")]
    {
        let living = &state.sim.living;
        let bot = living.bots.get(*living.by_id.get(&member)?)?;
        (bot.activity == "party_companion" && !bot.dead && bot.hp > 0.).then_some(bot.level.max(1))
    }
    #[cfg(not(feature = "bots"))]
    { let _ = (state, member); None }
}

fn reward_participants(
    state: &WorldState,
    killer_char: i64,
    npc_id: u32,
) -> Vec<(RewardParticipantKind, i64, i32)> {
    let candidate_members: Vec<i64> = match state.sim.parties.group_for_char(killer_char) {
        Some((_, group)) if group.roster.len() > 1 => {
            let (scoped, _cc_included, _unchanged) =
                l2_party_core::command_channel::cc_reward_scope(group.roster.members());
            scoped
        }
        _ => vec![killer_char],
    };
    let Some(npc_snap) = state.hot_world.get_entity(npc_id) else {
        return Vec::new();
    };
    let mut entries: Vec<(RewardParticipantKind, i64, i32, KillRewardCandidate)> =
        Vec::with_capacity(candidate_members.len());
    let mut killer_pos: Option<usize> = None;
    for member in candidate_members {
        let (kind, level) = if let Some(&conn_id) = state.char_to_conn.get(&member) {
            let Some(session) = state.sessions.get(&conn_id) else {
                continue;
            };
            if session.phase != ConnPhase::InWorld {
                continue;
            }
            let Some(actor) = session.actor.as_ref() else {
                continue;
            };
            if actor.char_id != member {
                continue;
            }
            (RewardParticipantKind::Human(conn_id), actor.level.max(1))
        } else if let Some(bot_level) = companion_level(state, member) {
            (RewardParticipantKind::BotCompanion, bot_level)
        } else {
            continue;
        };
        let Some(snap) = state.hot_world.get_entity(member as u32) else {
            continue;
        };
        let Some((dx, dy, dz)) = within_kill_reward_range(
            snap.x,
            snap.y,
            snap.z,
            npc_snap.x,
            npc_snap.y,
            npc_snap.z,
        ) else {
            continue;
        };
        let cand = KillRewardCandidate {
            level: i64::from(level),
            alive: (snap.flags & FLAG_ALIVE) != 0,
            in_world: true,
            dx,
            dy,
            dz,
        };
        if member == killer_char {
            killer_pos = Some(entries.len());
        }
        entries.push((kind, member, level, cand));
    }
    let Some(kpos) = killer_pos else {
        return Vec::new();
    };
    filter_eligible_reward_entries(entries, kpos)
}

/// Party members (excluding the killer) that should receive quest kill credit:
/// online, in world, alive, within the reward radius and within the C4 party
/// quest height difference (`|z - npc.z| <= 400`).
pub(super) fn party_quest_recipients(
    state: &WorldState,
    killer_char: i64,
    npc_id: u32,
) -> Vec<(u64, i64)> {
    let Some((_, group)) = state.sim.parties.group_for_char(killer_char) else {
        return Vec::new();
    };
    if group.roster.len() < 2 {
        return Vec::new();
    }
    let Some(npc_snap) = state.hot_world.get_entity(npc_id) else {
        return Vec::new();
    };
    let mut out = Vec::new();
    for &member in group.roster.members() {
        if member == killer_char {
            continue;
        }
        let Some(&conn_id) = state.char_to_conn.get(&member) else {
            continue;
        };
        let Some(session) = state.sessions.get(&conn_id) else {
            continue;
        };
        if session.phase != ConnPhase::InWorld {
            continue;
        }
        let Some(actor) = session.actor.as_ref() else {
            continue;
        };
        if actor.char_id != member {
            continue;
        }
        let Some(snap) = state.hot_world.get_entity(member as u32) else {
            continue;
        };
        if (snap.flags & FLAG_ALIVE) == 0 {
            continue;
        }
        let distance = distance_2d(
            f64::from(snap.x),
            f64::from(snap.y),
            f64::from(npc_snap.x),
            f64::from(npc_snap.y),
        );
        if distance > PARTY_QUEST_RADIUS {
            continue;
        }
        if (f64::from(snap.z) - f64::from(npc_snap.z)).abs()
            > PARTY_QUEST_MAX_HEIGHT_DIFFERENCE
        {
            continue;
        }
        out.push((conn_id, member));
    }
    out
}

/// Grants kill EXP/SP to the killer and its eligible party, or delegates to the
/// solo pipeline for a solo kill.
#[allow(clippy::too_many_arguments)]
pub(super) fn grant_party_kill_experience(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    attacker_id: u32,
    npc_id: u32,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let Some((killer_conn, killer_char)) = resolve_killer(state, attacker_id) else {
        let _ = super::progression::take_overhit_input(state, attacker_id, npc_id);
        return;
    };
    // A dead killer earns nothing for the whole party (JS `NpcDied` early return).
    // Clear any stale overhit context left on this NPC corpse.
    if !is_alive_in_world(state, killer_char) {
        let _ = super::progression::take_overhit_input(state, attacker_id, npc_id);
        return;
    }
    let Some((npc_level, npc_exp, npc_sp, strong_type_max_hp_mul, attackable)) =
        state.npc_world.npcs.get(&npc_id).map(|npc| {
            (
                npc.template.level,
                npc.template.exp,
                npc.template.sp,
                npc.template.strong_type_max_hp_mul,
                npc.template.is_attackable(),
            )
        })
    else {
        return;
    };
    if !attackable {
        return;
    }
    let participants = reward_participants(state, killer_char, npc_id);
    if participants.is_empty() {
        let _ = super::progression::take_overhit_input(state, attacker_id, npc_id);
        return;
    }
    // Solo kill (no eligible party companions): delegate so the solo pipeline
    // (including overhit/karma hooks) stays the single source of truth.
    if participants.len() == 1 && participants[0].1 == killer_char {
        super::progression::grant_kill_experience(
            world_data,
            store,
            state,
            killer_char as u32,
            npc_id,
            now_ms,
            outbound,
        );
        return;
    }
    // Consume the overhit context once for the whole party kill; per `C4Spec.Party`
    // (v2.1), the EXP-only multiplier is applied per member after the individual
    // post-share level-gap divisor.
    let overhit = super::progression::take_overhit_input(state, attacker_id, npc_id);
    let levels: Vec<f64> = participants
        .iter()
        .map(|(_, _, level)| f64::from(*level))
        .collect();
    // Strong Type `maxHpMul` scales both template EXP and SP before pet damage
    // shares and party shares (`Npc.js` fetchAcquiredExp/fetchRewardSp).
    let (base_exp, base_sp) = calc_strong_type_kill_rewards(
        npc_level,
        npc_exp,
        npc_sp,
        strong_type_max_hp_mul,
    );
    let raw_overhit_ratio = overhit.overhit_damage / overhit.target_max_hp;
    let overhit_active = overhit.eligible
        && overhit.overhit_damage > 0.0
        && overhit.target_max_hp > 0.0
        && !raw_overhit_ratio.is_nan();
    let overhit_bonus_ratio = if overhit_active {
        OVERHIT_MAX_BONUS_RATIO.min(raw_overhit_ratio)
    } else {
        0.0
    };
    let overhit_mul = 1.0 + overhit_bonus_ratio;
    let (exp_rate, sp_rate, _) = scaled_party_reward_rates(state);
    // C4 party -> pet order: compute party member shares FIRST across the full
    // kill pool, then apply each member's owner/pet split using the real pet
    // damage contribution and party average member damage (`C4Spec.Pet.partyOwnerShare`).
    let pet_dmg_map = state.npc_world.npc_pet_damage.remove(&npc_id).unwrap_or_default();
    let total_party_dmg: f64 = state
        .npc_world
        .npc_damage_contrib
        .get(&npc_id)
        .map(|contrib| {
            participants
                .iter()
                .map(|(_, member_char, _)| {
                    u32::try_from(*member_char)
                        .ok()
                        .and_then(|eid| contrib.get(&eid))
                        .map(|&(dmg, _)| dmg.max(0.0))
                        .unwrap_or(0.0)
                })
                .sum()
        })
        .unwrap_or(0.0);
    let avg_member_damage = if !participants.is_empty() && total_party_dmg > 0.0 {
        total_party_dmg / (participants.len() as f64)
    } else {
        0.0
    };
    let shares = compute_c4_party_shares(&levels, base_exp, base_sp, &mut state.npc_world.rng);
    if shares.is_empty() {
        return;
    }
    // `SystemMessage 361` (overhit bonus) is sent once to the killer only.
    if overhit_active {
        let overhit_pkt = encode_console_text(super::death::SYSTEM_MESSAGE_OVERHIT, &[]);
        queue_send(&mut state.sessions, killer_conn, &overhit_pkt, outbound);
    }
    let cap = state.sim.config.effective_max_level().max(1);
    let thresholds = &world_data.static_world.experience().levels;

    #[cfg(feature = "bots")]
    let mut paid = super::bots::shared_hunt::Paid::default();
    for share in shares {
        let Some(&(member_kind, member_char, member_level)) = participants.get(share.index) else {
            continue;
        };
        let (overhit_exp, gapped_sp) = compute_member_gapped_share(
            share.exp,
            share.sp,
            member_level,
            npc_level,
            overhit_mul,
        );
        let member_conn = match member_kind {
            RewardParticipantKind::Human(conn) => conn,
            RewardParticipantKind::BotCompanion => {
                let (granted_exp, granted_sp) =
                    c4_scale_kill_reward_trunc(overhit_exp, gapped_sp, exp_rate, sp_rate, 1.0);
                #[cfg(feature = "bots")]
                paid.award(member_char, granted_exp, granted_sp);
                #[cfg(feature = "bots")]
                super::bots::award_bot_share(
                    world_data,
                    state,
                    member_char,
                    granted_exp,
                    granted_sp,
                );
                continue;
            }
        };
        let Some(ch_before) =
            super::progression::load_actor_record_for_refresh(store, state, member_conn, member_char)
        else {
            continue;
        };
        let exp_mul =
            super::progression::actor_exp_mul(world_data, state, member_conn, &ch_before, now_ms);
        let member_pet_damage = state
            .npc_world
            .active_summon_for_owner(member_char)
            .and_then(|sid| pet_dmg_map.get(&sid).copied())
            .unwrap_or(0.0)
            .max(0.0);
        let (share_exp, share_sp) = super::progression::apply_owner_pet_share_for_member(
            world_data,
            store,
            state,
            member_char,
            npc_id,
            npc_level,
            overhit_exp,
            gapped_sp,
            member_pet_damage,
            avg_member_damage,
            exp_rate,
            sp_rate,
            exp_mul,
            now_ms,
            outbound,
        );
        let (granted_exp, granted_sp) =
            c4_scale_kill_reward_trunc(share_exp, share_sp, exp_rate, sp_rate, exp_mul);
        let progression = resolve_exp_progression(
            ch_before.exp.max(0) as u64,
            granted_exp.max(0) as u64,
            ch_before.level.max(1) as u32,
            cap,
            thresholds,
        );
        let total_exp = ch_before
            .exp
            .max(0)
            .max(i64::try_from(progression.total_exp).unwrap_or(i64::MAX));
        let total_sp = ch_before.sp.saturating_add(granted_sp);
        let new_level = ch_before
            .level
            .max(i32::try_from(progression.level).unwrap_or(ch_before.level));
        let level_up = new_level > ch_before.level;
        {
            let Ok(mut st) = store.lock() else {
                continue;
            };
            if st
                .record_experience(member_char, new_level, total_exp, total_sp, true)
                .is_err()
            {
                continue;
            }
        }
        let accepted_exp = total_exp.saturating_sub(ch_before.exp.max(0));
        #[cfg(feature = "bots")]
        paid.award(member_char, accepted_exp, granted_sp);
        let earned_pkt = encode_console_text(
            CONSOLE_EARNED_EXP_AND_SP,
            &[
                ConsoleParam::Int {
                    kind: 1,
                    value: bounded_i64_to_i32(accepted_exp),
                },
                ConsoleParam::Int {
                    kind: 1,
                    value: bounded_i64_to_i32(granted_sp),
                },
            ],
        );
        queue_send(&mut state.sessions, member_conn, &earned_pkt, outbound);
        let _ = super::progression::apply_karma_wash_after_exp_gain(
            world_data,
            store,
            state,
            member_conn,
            &ch_before,
            new_level,
            accepted_exp,
            outbound,
        );

        if level_up {
            let _ = super::progression::apply_level_up_sequence(
                world_data,
                store,
                state,
                member_conn,
                member_char,
                ch_before.class_id,
                new_level,
                outbound,
            );
            continue;
        }

        // Non-level-up kill: 95 -> karma wash -> UserInfo + full StatusUpdate,
        // matching the solo pipeline.
        super::progression::send_exp_change_actor_refresh(
            world_data,
            store,
            state,
            member_conn,
            member_char,
            now_ms,
            outbound,
        );
    }
    #[cfg(feature = "bots")]
    paid.settle(state, npc_id);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::data_loader::{
        NpcSpawnArea, NpcSpawnCoord, NpcSpawnDef, NpcTemplate, NpcTerritoryBound, SpawnPeriod,
    };
    use crate::persistence::{NewCharacterSpec, WorldStore};
    use l2_c4_protocol::unframe_body;
    use l2_cold_world_core::rewards::OverhitInput;
    use l2_hot_combat_core::EffectKind;
    use l2_hot_world_core::{
        EntitySpec, HotWorldEngine, DEFAULT_SPATIAL_CELL_SIZE, FLAG_REAL_PLAYER,
    };
    use l2_spatial_core::SpatialGrid2D;
    use std::collections::{BTreeSet, HashMap, HashSet};
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::sync::{Arc, Mutex};
    use std::time::{SystemTime, UNIX_EPOCH};

    static FIXTURE_SEQ: AtomicU64 = AtomicU64::new(1);

    const TEST_MOB_SELF_ID: u32 = 12000;
    const MOB_X: i32 = -71300;
    const MOB_Y: i32 = 258271;
    const MOB_Z: i32 = -3104;
    const MOB_LEVEL: i32 = 1;
    /// `calcAcquiredExp(1, 29)` for a level-1 monster, matching the Gremlin
    /// template used by the live smoke.
    const MOB_BASE_EXP: f64 = 29.0;
    const MOB_BASE_SP: i64 = 2;

    struct PartyFixture {
        world_data: Arc<LoadedWorldData>,
        store: Arc<Mutex<WorldStore>>,
        state: WorldState,
        mob_id: u32,
        chars: Vec<i64>,
        db_dir: PathBuf,
    }

    impl Drop for PartyFixture {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.db_dir);
        }
    }

    fn test_mob(level: i32, exp: f64, sp: i64) -> NpcTemplate {
        NpcTemplate {
            self_id: TEST_MOB_SELF_ID,
            display_id: None,
            kind: "Monster".to_string(),
            name: "PartyTestMob".to_string(),
            title: String::new(),
            level,
            hostile: true,
            raid_boss: false,
            base_str: 40,
            base_dex: 30,
            base_con: 43,
            base_int: 21,
            base_wit: 20,
            base_men: 10,
            p_atk: 9.0,
            p_atk_rnd: 30.0,
            p_def: 39.0,
            m_atk: 3.0,
            m_def: 32.0,
            accur: 4.75,
            evasion: 0.0,
            crit: 40.0,
            atk_spd: 278,
            cast_spd: 253,
            atk_radius: 40,
            walk_spd: 22,
            run_spd: 55,
            max_hp: 100.0,
            max_mp: 44.0,
            rev_hp: 3.16,
            rev_mp: 0.91,
            corpse_time_ms: 1000,
            radius: 10.0,
            size: 15.0,
            weapon: 0,
            shield: 0,
            armor: 0,
            reuse_time: 0,
            exp,
            sp,
            strong_type_max_hp_mul: 1.0,
            strong_type_skill_ids: Vec::new(),
            race: String::new(),
            undead: false,
            passive_damage_modifiers: Default::default(),
            passive_abnormal_mods: Default::default(),
        }
    }

    fn spawn_area() -> NpcSpawnArea {
        NpcSpawnArea {
            self_id: "party_rewards_test_mob".to_string(),
            bounds: vec![NpcTerritoryBound {
                loc_x: MOB_X,
                loc_y: MOB_Y,
                min_z: MOB_Z,
                max_z: MOB_Z,
            }],
            spawns: vec![NpcSpawnDef {
                self_id: TEST_MOB_SELF_ID,
                name: "PartyTestMob".to_string(),
                coords: vec![NpcSpawnCoord {
                    loc_x: MOB_X,
                    loc_y: MOB_Y,
                    loc_z: MOB_Z,
                    head: 0,
                }],
                total: 1,
                respawn_sec: 1,
                bias_sec: 0,
                period: SpawnPeriod::Always,
            }],
        }
    }

    /// Builds a world with one level-1 `PartyTestMob` (29 EXP / 2 SP), one
    /// in-world character per entry in `member_levels` (leader first) and a
    /// registered party containing all of them.
    fn fixture(member_levels: &[i32], exp_seeds: &[i64], max_level: u32) -> PartyFixture {
        fixture_with_mob(member_levels, exp_seeds, max_level, MOB_LEVEL, MOB_BASE_EXP, MOB_BASE_SP)
    }

    fn fixture_with_mob(
        member_levels: &[i32],
        exp_seeds: &[i64],
        max_level: u32,
        mob_level: i32,
        mob_exp: f64,
        mob_sp: i64,
    ) -> PartyFixture {
        assert_eq!(member_levels.len(), exp_seeds.len());
        assert!(!member_levels.is_empty() && member_levels.len() <= 4);
        let mut world_data = LoadedWorldData::minimal_builtin();
        world_data.add_test_npc(test_mob(mob_level, mob_exp, mob_sp), spawn_area());
        let mut hot_world = HotWorldEngine::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut aoi_grid = SpatialGrid2D::new(DEFAULT_SPATIAL_CELL_SIZE).unwrap();
        let mut npc_world = NpcWorld::new(7);
        let spawned = spawn_initial_npcs(&world_data, &mut npc_world, &mut hot_world, &mut aoi_grid);
        assert_eq!(spawned, 1);
        let mob_id = npc_world
            .npcs
            .values()
            .find(|npc| npc.template.self_id == TEST_MOB_SELF_ID)
            .unwrap()
            .id;
        let world_data = Arc::new(world_data);

        let nanos = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_nanos();
        let seq = FIXTURE_SEQ.fetch_add(1, Ordering::Relaxed);
        let db_dir = std::env::temp_dir().join(format!(
            "l2_party_rewards_{}_{}_{nanos}",
            std::process::id(),
            seq
        ));
        std::fs::create_dir_all(&db_dir).unwrap();
        let (mut store, _) = WorldStore::open(&db_dir.join("world.sqlite")).unwrap();
        store.set_world_data(Arc::clone(&world_data));

        let names = ["PartyAlpha", "PartyBeta", "PartyGamma", "PartyDelta"];
        let mut chars = Vec::with_capacity(member_levels.len());
        let mut sessions = HashMap::new();
        let mut char_to_conn = HashMap::new();
        for (idx, &level) in member_levels.iter().enumerate() {
            let account = format!("headless_{}", idx + 1);
            store.ensure_account(&account, "test").unwrap();
            let created = store
                .create_character(NewCharacterSpec {
                    username: account,
                    name: names[idx].to_string(),
                    class_id: 0,
                    race: 0,
                    sex: 0,
                    face: 0,
                    hair: 0,
                    hair_color: 0,
                    level,
                    hp: 200.0,
                    max_hp: 200.0,
                    mp: 80.0,
                    max_mp: 80.0,
                    cp: 50.0,
                    max_cp: 50.0,
                    loc_x: MOB_X,
                    loc_y: MOB_Y,
                    loc_z: MOB_Z,
                    starter_items: Vec::new(),
                    starter_skills: Vec::new(),
                    starter_shortcuts: Vec::new(),
                })
                .unwrap();
            let char_id = created.id;
            if exp_seeds[idx] > 0 {
                store
                    .record_experience(char_id, level, exp_seeds[idx], 0, true)
                    .unwrap();
            }
            let ch = store.character_by_id(char_id).unwrap();
            let (_, view) = build_user_info_and_view(&ch, world_data.as_ref(), 0);
            let conn_id = (idx as u64) + 1;
            hot_world
                .upsert_entity(EntitySpec {
                    entity_id: char_id as u32,
                    flags: FLAG_ALIVE | FLAG_REAL_PLAYER,
                    hp: 200.0,
                    max_hp: 200.0,
                    mp: 80.0,
                    max_mp: 80.0,
                    cp: 50.0,
                    max_cp: 50.0,
                    hp_regen: 2.0,
                    mp_regen: 1.0,
                    cp_regen: 1.0,
                    x: MOB_X as f32,
                    y: MOB_Y as f32,
                    z: MOB_Z as f32,
                    move_speed: view.run_speed as f32,
                    aggro_radius: 0.0,
                    aggro_eligible_at_ms: 0,
                    lod_tier: 0,
                })
                .unwrap();
            aoi_grid.upsert(char_id as u32, f64::from(MOB_X), f64::from(MOB_Y));
            let mut session = ConnSession::new([0u8; 8]);
            session.phase = ConnPhase::InWorld;
            session.actor = Some(view);
            sessions.insert(conn_id, session);
            char_to_conn.insert(char_id, conn_id);
            chars.push(char_id);
        }
        let store = Arc::new(Mutex::new(store));
        let wall_clock = WallClock::new();
        let start_ms = wall_clock.now_ms();
        let mut state = WorldState {
            sim: WorldSim::default(),
            sessions,
            char_to_conn,
            hot_world,
            aoi_grid,
            npc_world,
            ground_items: GroundItemWorld::new(),
            geodata: geodata::NativeGeodata::new(std::path::PathBuf::new()),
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
        state.sim.config.general.max_level = max_level;
        let member_names: Vec<(i64, &str)> = chars
            .iter()
            .enumerate()
            .map(|(i, &char_id)| (char_id, names[i]))
            .collect();
        state
            .sim
            .parties
            .insert_test_party(chars[0], 0, &member_names);
        PartyFixture {
            world_data,
            store,
            state,
            mob_id,
            chars,
            db_dir,
        }
    }

    fn exp_state(store: &Arc<Mutex<WorldStore>>, char_id: i64) -> (i32, i64, i64) {
        let st = store.lock().unwrap();
        let ch = st.character_by_id(char_id).unwrap();
        (ch.level, ch.exp, ch.sp)
    }

    fn set_mob_strong_type_max_hp_mul(f: &mut PartyFixture, mul: f64) {
        let mut template = (*f.state.npc_world.npcs.get(&f.mob_id).unwrap().template).clone();
        template.strong_type_max_hp_mul = mul;
        f.state.npc_world.npcs.get_mut(&f.mob_id).unwrap().template = Arc::new(template);
    }

    fn opcodes_for(out: &[OutboundCmd], conn: u64) -> Vec<u8> {
        out.iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(c, frame) if *c == conn => {
                    unframe_body(frame).ok().and_then(|b| b.first().copied())
                }
                _ => None,
            })
            .collect()
    }

    fn console_texts_for(out: &[OutboundCmd], conn: u64) -> Vec<(i32, Vec<(i32, i32)>)> {
        out.iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(c, frame) if *c == conn => {
                    let body = unframe_body(frame).ok()?;
                    if body.first().copied() != Some(0x64) || body.len() < 9 {
                        return None;
                    }
                    let text_id = i32::from_le_bytes(body[1..5].try_into().ok()?);
                    let count = i32::from_le_bytes(body[5..9].try_into().ok()?);
                    let mut params = Vec::new();
                    let mut off = 9;
                    for _ in 0..count.max(0) {
                        if off + 8 > body.len() {
                            break;
                        }
                        let kind = i32::from_le_bytes(body[off..off + 4].try_into().ok()?);
                        let value = i32::from_le_bytes(body[off + 4..off + 8].try_into().ok()?);
                        params.push((kind, value));
                        off += 8;
                    }
                    Some((text_id, params))
                }
                _ => None,
            })
            .collect()
    }

    type ConsoleParams = Vec<(i32, i32)>;
    type EarnedMessage = (u64, i32, ConsoleParams);

    /// `(conn, text_id, params)` for every `ConsoleText 95` (earned EXP/SP).
    fn earned_messages(out: &[OutboundCmd]) -> Vec<EarnedMessage> {
        let conns: BTreeSet<u64> = out
            .iter()
            .filter_map(|cmd| match cmd {
                OutboundCmd::Send(c, _) => Some(*c),
                _ => None,
            })
            .collect();
        let mut result = Vec::new();
        for conn in conns {
            for (text_id, params) in console_texts_for(out, conn) {
                if text_id == 95 {
                    result.push((conn, text_id, params));
                }
            }
        }
        result
    }

    fn add_exp_mul_effect(state: &mut WorldState, conn_id: u64, mul: f64) {
        let session = state.sessions.get_mut(&conn_id).expect("session");
        session.effects.push(ActiveEffect {
            key: "test_exp_mul".to_string(),
            id: 9_999,
            level: 1,
            name: "Test EXP Boost".to_string(),
            kind: EffectKind::Buff,
            category: "buff".to_string(),
            stack_family: None,
            stack_order: 0.0,
            dispellable: true,
            toggle: false,
            stats: vec![("expMul".to_string(), mul)],
            conditional_stats: Vec::new(),
            bool_stats: Vec::new(),
            dot: None,
            hot: None,
            mana_dot: None,
            mana_hot: None,
            source_id: 0,
            source_playable: false,
            expires_at_ms: None,
            sequence: 1,
        });
    }

    #[cfg(feature = "bots")]
    #[test]
    fn companion_final_blow_dispatches_one_mixed_party_reward() {
        let mut f = fixture(&[1, 1], &[0, 0], crate::config::C4_MAX_LEVEL);
        let id = f.chars[1];
        f.state.sessions.remove(&2);
        f.state.char_to_conn.remove(&id);
        f.state.hot_world.set_flags(id as u32, FLAG_ALIVE);
        let mut bot = bots::living_world::make_bot(
            &f.world_data, &[], &f.store, 82, "human", 82, Some(1), 0, 78,
        ).unwrap();
        bot.id = id;
        bot.phase = "hot".into();
        bot.activity = "party_companion".into();
        bot.hp = 100.;
        bot.dead = false;
        bot.exp = 0;
        bot.sp = 0;
        let cash = bot.adena;
        f.state.sim.living.add_bot(bot);
        f.state.sim.living.bot_visibility.insert_test_tracked(id);
        let now = f.state.wall_clock.now_ms();
        let mut out = Vec::new();
        assert!(bots::test_hit(&f.world_data, &f.store, &mut f.state, id, f.mob_id,
            500, false, 1000, now, &mut out));
        assert!(!bots::test_hit(&f.world_data, &f.store, &mut f.state, id, f.mob_id,
            500, false, 1001, now, &mut out));
        let bot = &f.state.sim.living.bots[f.state.sim.living.by_id[&id]];
        assert_eq!((bot.exp, bot.sp, bot.kills, bot.adena), (18, 1, 1, cash));
        assert_eq!(bot.last_interaction(f.chars[0]).unwrap().0,
            bots::living_world::Interaction::HuntedTogether);
        assert_eq!(exp_state(&f.store, f.chars[0]), (1, 18, 1));
        assert_eq!(earned_messages(&out).len(), 1);
        assert_eq!(exp_state(&f.store, id), (1, 0, 0), "bot uses its normal checkpoint");
    }

    #[test]
    fn party_kill_applies_three_member_bonus_for_non_leader_killer() {
        let mut f = fixture(&[1, 1, 1], &[0, 0, 0], crate::config::C4_MAX_LEVEL);
        let now = f.state.wall_clock.now_ms();
        let mut out = Vec::new();
        // Member B (conn 2) lands the kill; A is the leader, C is a third member.
        grant_party_kill_experience(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.chars[1] as u32,
            f.mob_id,
            now,
            &mut out,
        );
        // C4 v2.1: 29 EXP / 2 SP with 3 equal level-1 members (bonus 1.39):
        // floor(29*1.39/3)=13 EXP each; floor(2*1.39/3)=0 SP with remainder 2
        // distributed via `state.npc_world.rng` (exact conservation = 2 SP).
        let sp_got: Vec<i64> = f.chars.iter().map(|&cid| exp_state(&f.store, cid).2).collect();
        let sp_sum: i64 = sp_got.iter().sum();
        assert_eq!(sp_sum, 2, "total SP remainder must be conserved: {sp_got:?}");
        for (&char_id, &sp) in f.chars.iter().zip(sp_got.iter()) {
            assert_eq!(exp_state(&f.store, char_id), (1, 13, sp), "char {char_id}");
        }
        let earned = earned_messages(&out);
        assert_eq!(earned.len(), 3, "one ConsoleText 95 per member: {earned:?}");
        for (idx, &sp) in sp_got.iter().enumerate() {
            let conn = (idx as u64) + 1;
            assert!(earned.contains(&(conn, 95, vec![(1, 13), (1, sp as i32)])));
        }
        for conn in [1u64, 2, 3] {
            let ops = opcodes_for(&out, conn);
            assert!(ops.contains(&0x04), "conn {conn} UserInfo: {ops:?}");
            assert!(ops.contains(&0x0e), "conn {conn} StatusUpdate: {ops:?}");
            assert!(!ops.contains(&0x2d), "no level-up SocialAction: {ops:?}");
        }
    }

    #[test]
    fn party_kill_excludes_dead_and_offline_members() {
        // Dead member C: excluded, bonus drops to 1.3 -> 19 EXP / 1 SP for A and B.
        let mut f = fixture(&[1, 1, 1], &[0, 0, 0], crate::config::C4_MAX_LEVEL);
        let now = f.state.wall_clock.now_ms();
        assert!(f
            .state
            .hot_world
            .set_flags(f.chars[2] as u32, FLAG_REAL_PLAYER));
        let mut out = Vec::new();
        grant_party_kill_experience(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.chars[1] as u32,
            f.mob_id,
            now,
            &mut out,
        );
        assert_eq!(exp_state(&f.store, f.chars[0]), (1, 18, 1));
        assert_eq!(exp_state(&f.store, f.chars[1]), (1, 18, 1));
        assert_eq!(exp_state(&f.store, f.chars[2]), (1, 0, 0), "dead member earns nothing");
        let earned = earned_messages(&out);
        assert_eq!(earned.len(), 2, "only the two living members: {earned:?}");
        assert!(earned.iter().all(|(conn, text, params)| {
            *text == 95 && params.as_slice() == [(1, 18), (1, 1)] && (*conn == 1 || *conn == 2)
        }));

        // Offline/stale member C: excluded the same way.
        let mut f2 = fixture(&[1, 1, 1], &[0, 0, 0], crate::config::C4_MAX_LEVEL);
        let now2 = f2.state.wall_clock.now_ms();
        let c_conn = *f2.state.char_to_conn.get(&f2.chars[2]).unwrap();
        f2.state.char_to_conn.remove(&f2.chars[2]);
        f2.state.sessions.remove(&c_conn);
        let mut out2 = Vec::new();
        grant_party_kill_experience(
            &f2.world_data,
            &f2.store,
            &mut f2.state,
            f2.chars[1] as u32,
            f2.mob_id,
            now2,
            &mut out2,
        );
        assert_eq!(exp_state(&f2.store, f2.chars[0]), (1, 18, 1));
        assert_eq!(exp_state(&f2.store, f2.chars[1]), (1, 18, 1));
        assert_eq!(exp_state(&f2.store, f2.chars[2]), (1, 0, 0), "offline member earns nothing");
        assert_eq!(earned_messages(&out2).len(), 2);
    }

    #[test]
    fn party_kill_cutoff_only_eligible_member_receives_share() {
        // rewardLevel = 20 against a level-1 mob: gap (5/6)^14 ->
        // round(29*(5/6)^14)=2 EXP, round(2*(5/6)^14)=0 SP. Only the level-20
        // member passes the squared-level cutoff; the level-1 killer earns nothing.
        let mut f = fixture(&[20, 1], &[0, 0], crate::config::C4_MAX_LEVEL);
        let now = f.state.wall_clock.now_ms();
        let mut out = Vec::new();
        grant_party_kill_experience(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.chars[1] as u32,
            f.mob_id,
            now,
            &mut out,
        );
        // C4 v2.1: [20, 1] has gap 19 (< 20), so both share (bonus 1.3).
        // Member 0 (weight 400/401) gets floor(2*1.3*400/401)=2 EXP; member 1 gets 0.
        assert_eq!(exp_state(&f.store, f.chars[0]), (20, 2, 0));
        assert_eq!(exp_state(&f.store, f.chars[1]), (1, 0, 0));
        let earned = earned_messages(&out);
        assert_eq!(earned.len(), 2, "{earned:?}");
        assert!(earned.contains(&(1, 95, vec![(1, 2), (1, 0)])));
        assert!(earned.contains(&(2, 95, vec![(1, 0), (1, 0)])));
    }

    #[test]
    fn party_kill_applies_member_exp_mul_and_level_cap() {
        // expMul 1.5 on member B: share 13 -> trunc(13*1.5)=19 (`C4Spec.Party` v2.1); others keep 13.
        let mut f = fixture(&[1, 1, 1], &[0, 0, 0], crate::config::C4_MAX_LEVEL);
        let now = f.state.wall_clock.now_ms();
        add_exp_mul_effect(&mut f.state, 2, 1.5);
        let mut out = Vec::new();
        grant_party_kill_experience(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.chars[1] as u32,
            f.mob_id,
            now,
            &mut out,
        );
        let sp_got: Vec<i64> = f.chars.iter().map(|&cid| exp_state(&f.store, cid).2).collect();
        assert_eq!(sp_got.iter().sum::<i64>(), 2);
        assert_eq!(exp_state(&f.store, f.chars[0]), (1, 13, sp_got[0]));
        assert_eq!(exp_state(&f.store, f.chars[1]), (1, 19, sp_got[1]), "expMul 1.5: trunc(13*1.5)=19");
        assert_eq!(exp_state(&f.store, f.chars[2]), (1, 13, sp_got[2]));
        let earned = earned_messages(&out);
        assert!(earned.contains(&(2, 95, vec![(1, 19), (1, sp_got[1] as i32)])), "{earned:?}");
        assert!(earned.contains(&(1, 95, vec![(1, 13), (1, sp_got[0] as i32)])), "{earned:?}");

        // Cap 1: max allowed EXP for level 1 is thresholds[1]-1 = 67. A starts at
        // 60 EXP and can accept only 7 of its 13 share (still level 1); the
        // other members receive their full 13.
        let mut f2 = fixture(&[1, 1, 1], &[60, 0, 0], 1);
        let now2 = f2.state.wall_clock.now_ms();
        let mut out2 = Vec::new();
        grant_party_kill_experience(
            &f2.world_data,
            &f2.store,
            &mut f2.state,
            f2.chars[1] as u32,
            f2.mob_id,
            now2,
            &mut out2,
        );
        let sp_got2: Vec<i64> = f2.chars.iter().map(|&cid| exp_state(&f2.store, cid).2).collect();
        assert_eq!(sp_got2.iter().sum::<i64>(), 2);
        assert_eq!(exp_state(&f2.store, f2.chars[0]), (1, 67, sp_got2[0]), "accepted EXP clamps to 67");
        assert_eq!(exp_state(&f2.store, f2.chars[1]), (1, 13, sp_got2[1]));
        assert_eq!(exp_state(&f2.store, f2.chars[2]), (1, 13, sp_got2[2]));
        let earned2 = earned_messages(&out2);
        assert!(
            earned2.contains(&(1, 95, vec![(1, 7), (1, sp_got2[0] as i32)])),
            "capped member reports accepted EXP 7: {earned2:?}"
        );
        assert!(earned2.contains(&(2, 95, vec![(1, 13), (1, sp_got2[1] as i32)])), "{earned2:?}");
    }

    #[test]
    fn party_kill_level_up_member_receives_full_level_up_sequence() {
        // Two level-1 members: bonus 1.3 -> 19 EXP / 1 SP each. Member A starts
        // at 50 EXP, so 50+19=69 reaches level 2 (threshold 68).
        let mut f = fixture(&[1, 1], &[50, 0], crate::config::C4_MAX_LEVEL);
        let now = f.state.wall_clock.now_ms();
        let mut out = Vec::new();
        grant_party_kill_experience(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.chars[1] as u32,
            f.mob_id,
            now,
            &mut out,
        );
        assert_eq!(exp_state(&f.store, f.chars[0]), (2, 68, 1), "A levels up and keeps 1 SP");
        assert_eq!(exp_state(&f.store, f.chars[1]), (1, 18, 1), "killer stays level 1");
        let a_ops = opcodes_for(&out, 1);
        assert!(a_ops.contains(&0x2d), "A gets SocialAction level-up: {a_ops:?}");
        assert!(a_ops.contains(&0x04), "A gets UserInfo: {a_ops:?}");
        assert!(a_ops.contains(&0x0e), "A gets full StatusUpdate: {a_ops:?}");
        let a_texts = console_texts_for(&out, 1);
        assert!(
            a_texts.iter().any(|(id, params)| *id == 95 && params.as_slice() == [(1, 18), (1, 1)]),
            "A ConsoleText 95: {a_texts:?}"
        );
        assert!(
            a_texts.iter().any(|(id, params)| *id == 96 && params.is_empty()),
            "A ConsoleText 96: {a_texts:?}"
        );
        let killer_ops = opcodes_for(&out, 2);
        assert!(!killer_ops.contains(&0x2d), "killer does not level up: {killer_ops:?}");
    }

    #[test]
    fn party_kill_overhit_bonus_applies_before_shares_and_notifies_killer_once() {
        // 29 base EXP and overhit ratio min(0.25, 100/100)=0.25 -> bonus
        // round(29*0.25)=7 -> adjusted 36; 3-member share = round(36*1.39/3)
        // = 17 EXP / 1 SP.
        let mut f = fixture(&[1, 1, 1], &[0, 0, 0], crate::config::C4_MAX_LEVEL);
        let now = f.state.wall_clock.now_ms();
        f.state.npc_world.overhit_context.insert(
            f.mob_id,
            (
                f.chars[1] as u32,
                OverhitInput {
                    eligible: true,
                    overhit_damage: 100.0,
                    target_max_hp: 100.0,
                },
            ),
        );
        let mut out = Vec::new();
        grant_party_kill_experience(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.chars[1] as u32,
            f.mob_id,
            now,
            &mut out,
        );
        let sp_oh: Vec<i64> = f.chars.iter().map(|&cid| exp_state(&f.store, cid).2).collect();
        assert_eq!(sp_oh.iter().sum::<i64>(), 2);
        for (idx, &char_id) in f.chars.iter().enumerate() {
            assert_eq!(exp_state(&f.store, char_id), (1, 16, sp_oh[idx]), "char {char_id}");
        }
        assert!(f.state.npc_world.overhit_context.is_empty(), "overhit context consumed");
        let killer_texts = console_texts_for(&out, 2);
        assert_eq!(
            killer_texts.iter().filter(|(id, _)| *id == 361).count(),
            1,
            "killer gets SystemMessage 361 once: {killer_texts:?}"
        );
        for conn in [1u64, 3] {
            assert!(
                !console_texts_for(&out, conn).iter().any(|(id, _)| *id == 361),
                "conn {conn} must not get 361"
            );
        }
        let earned = earned_messages(&out);
        assert_eq!(earned.len(), 3, "{earned:?}");
        for (idx, &sp) in sp_oh.iter().enumerate() {
            assert!(earned.contains(&((idx as u64) + 1, 95, vec![(1, 16), (1, sp as i32)])), "{earned:?}");
        }

        // Ineligible overhit context: no bonus and no 361 (normal 13 EXP, 2 SP remainder conserved).
        let mut f2 = fixture(&[1, 1, 1], &[0, 0, 0], crate::config::C4_MAX_LEVEL);
        let now2 = f2.state.wall_clock.now_ms();
        f2.state.npc_world.overhit_context.insert(
            f2.mob_id,
            (
                f2.chars[1] as u32,
                OverhitInput {
                    eligible: false,
                    overhit_damage: 100.0,
                    target_max_hp: 100.0,
                },
            ),
        );
        let mut out2 = Vec::new();
        grant_party_kill_experience(
            &f2.world_data,
            &f2.store,
            &mut f2.state,
            f2.chars[1] as u32,
            f2.mob_id,
            now2,
            &mut out2,
        );
        let sp_in: Vec<i64> = f2.chars.iter().map(|&cid| exp_state(&f2.store, cid).2).collect();
        assert_eq!(sp_in.iter().sum::<i64>(), 2);
        for (idx, &char_id) in f2.chars.iter().enumerate() {
            assert_eq!(exp_state(&f2.store, char_id), (1, 13, sp_in[idx]), "char {char_id}");
        }
        assert!(!console_texts_for(&out2, 2).iter().any(|(id, _)| *id == 361));
    }

    #[test]
    fn party_kill_washes_karma_per_member_from_accepted_exp() {
        // Level-20 members vs a level-20 mob with template EXP 1.0: acquired base
        // = 20^2 * 1.0 = 400; 2-member bonus 1.3 -> 260 EXP / 1 SP each.
        // Lv 20 karma wash = floor((260 / 5.124704707) / 15.0) = 3 per member.
        let mut f = fixture_with_mob(&[20, 20], &[0, 0], crate::config::C4_MAX_LEVEL, 20, 1.0, 1);
        {
            let mut st = f.store.lock().unwrap();
            st.update_character_pvp_pk_karma(f.chars[0], 0, 0, 5).unwrap();
            st.update_character_pvp_pk_karma(f.chars[1], 0, 0, 3).unwrap();
        }
        let now = f.state.wall_clock.now_ms();
        let mut out = Vec::new();
        grant_party_kill_experience(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.chars[1] as u32,
            f.mob_id,
            now,
            &mut out,
        );
        {
            let st = f.store.lock().unwrap();
            let a = st.character_by_id(f.chars[0]).unwrap();
            let b = st.character_by_id(f.chars[1]).unwrap();
            assert_eq!(a.level, 20);
            assert_eq!(a.exp, 260, "A accepted its full 260 share");
            assert_eq!(a.karma, 2, "A washed 3 karma from 260 accepted EXP at lv 20");
            assert_eq!(b.level, 20);
            assert_eq!(b.exp, 260, "B accepted its full 260 share");
            assert_eq!(b.karma, 0, "B washed 3 karma from 260 accepted EXP at lv 20");
            assert_eq!(a.sp + b.sp, 1, "1 SP remainder conserved between A and B");
            let earned = earned_messages(&out);
            assert_eq!(earned.len(), 2, "{earned:?}");
            assert!(earned.contains(&(1, 95, vec![(1, 260), (1, a.sp as i32)])), "{earned:?}");
            assert!(earned.contains(&(2, 95, vec![(1, 260), (1, b.sp as i32)])), "{earned:?}");
        }
    }

    #[test]
    fn party_kill_applies_strong_type_max_hp_mul_before_gap_and_shares() {
        // Level-7 members vs level-1 PartyTestMob (29 EXP / 2 SP): `C4Spec.Party` v2.1
        // shares FIRST (bonus 1.3), THEN applies per-member gap (5/6)^(7-1-5) = 5/6
        // with truncation:
        // - Strong Type 2.0: base 58/4 -> share 37/2 -> gapped trunc 30/1.
        // - Normal 1.0:      base 29/2 -> share 18/1 -> gapped trunc 15/0.
        let mut f = fixture(&[7, 7], &[0, 0], crate::config::C4_MAX_LEVEL);
        set_mob_strong_type_max_hp_mul(&mut f, 2.0);
        let now = f.state.wall_clock.now_ms();
        let mut out = Vec::new();
        grant_party_kill_experience(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.chars[1] as u32,
            f.mob_id,
            now,
            &mut out,
        );
        for &char_id in &f.chars {
            assert_eq!(exp_state(&f.store, char_id), (7, 30, 1), "strong char {char_id}");
        }
        let earned = earned_messages(&out);
        assert_eq!(earned.len(), 2, "{earned:?}");
        assert!(
            earned
                .iter()
                .all(|(_, text, params)| *text == 95 && params.as_slice() == [(1, 30), (1, 1)]),
            "{earned:?}"
        );

        let mut f2 = fixture(&[7, 7], &[0, 0], crate::config::C4_MAX_LEVEL);
        let now2 = f2.state.wall_clock.now_ms();
        let mut out2 = Vec::new();
        grant_party_kill_experience(
            &f2.world_data,
            &f2.store,
            &mut f2.state,
            f2.chars[1] as u32,
            f2.mob_id,
            now2,
            &mut out2,
        );
        for &char_id in &f2.chars {
            assert_eq!(exp_state(&f2.store, char_id), (7, 15, 0), "normal char {char_id}");
        }
        let earned2 = earned_messages(&out2);
        assert!(
            earned2
                .iter()
                .all(|(_, text, params)| *text == 95 && params.as_slice() == [(1, 15), (1, 0)]),
            "{earned2:?}"
        );
    }

    fn attach_test_summon(state: &mut WorldState, owner_char_id: i64, skill_id: u32, dead: bool) {
        let summon_id = state.npc_world.allocate_id();
        let tmpl = Arc::new(test_mob(1, 0.0, 0));
        let npc_flags = if dead {
            l2_hot_world_core::FLAG_NPC
        } else {
            FLAG_ALIVE | l2_hot_world_core::FLAG_NPC
        };
        state.npc_world.npcs.insert(
            summon_id,
            NpcInstance {
                id: summon_id,
                template: tmpl,
                blueprint: None,
                head: 0,
                dead,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );
        state.npc_world.summons.insert(
            summon_id,
            super::super::summon::SummonState::new_servitor(
                owner_char_id,
                skill_id,
                super::super::summon::SummonControlMode::Follow,
                true,
                60_000,
                60_000,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                0,
            ),
        );
        state
            .npc_world
            .owner_to_summon
            .insert(owner_char_id, summon_id);
        state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: summon_id,
                flags: npc_flags,
                hp: if dead { 0.0 } else { 100.0 },
                max_hp: 100.0,
                mp: 0.0,
                max_mp: 0.0,
                cp: 0.0,
                max_cp: 0.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: 0.0,
                y: 0.0,
                z: 0.0,
                move_speed: 0.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
    }

    #[test]
    fn servitor_exp_penalty_reduces_exp_without_affecting_sp() {
        // Solo kill: base 29 EXP / 2 SP.
        // 1) No servitor (control): full 29 EXP / 2 SP.
        let mut f0 = fixture(&[1], &[0], crate::config::C4_MAX_LEVEL);
        let now = f0.state.wall_clock.now_ms();
        let mut out = Vec::new();
        super::super::progression::grant_kill_experience(
            &f0.world_data,
            &f0.store,
            &mut f0.state,
            f0.chars[0] as u32,
            f0.mob_id,
            now,
            &mut out,
        );
        assert_eq!(exp_state(&f0.store, f0.chars[0]), (1, 29, 2));

        // 2) 30% servitor (skill 1111): round(29 * 0.70) = round(20.3) = 20 EXP, SP stays 2.
        let mut f30 = fixture(&[1], &[0], crate::config::C4_MAX_LEVEL);
        attach_test_summon(&mut f30.state, f30.chars[0], 1111, false);
        let mut out = Vec::new();
        super::super::progression::grant_kill_experience(
            &f30.world_data,
            &f30.store,
            &mut f30.state,
            f30.chars[0] as u32,
            f30.mob_id,
            now,
            &mut out,
        );
        assert_eq!(exp_state(&f30.store, f30.chars[0]), (1, 20, 2));

        // 3) 90% servitor (skill 1225): round(29 * 0.10) = round(2.9) = 3 EXP, SP stays 2.
        let mut f90 = fixture(&[1], &[0], crate::config::C4_MAX_LEVEL);
        attach_test_summon(&mut f90.state, f90.chars[0], 1225, false);
        let mut out = Vec::new();
        super::super::progression::grant_kill_experience(
            &f90.world_data,
            &f90.store,
            &mut f90.state,
            f90.chars[0] as u32,
            f90.mob_id,
            now,
            &mut out,
        );
        assert_eq!(exp_state(&f90.store, f90.chars[0]), (1, 3, 2));

        // 4) Dead servitor (negative control): zero penalty, full 29 EXP / 2 SP.
        let mut fd = fixture(&[1], &[0], crate::config::C4_MAX_LEVEL);
        attach_test_summon(&mut fd.state, fd.chars[0], 1225, true);
        let mut out = Vec::new();
        super::super::progression::grant_kill_experience(
            &fd.world_data,
            &fd.store,
            &mut fd.state,
            fd.chars[0] as u32,
            fd.mob_id,
            now,
            &mut out,
        );
        assert_eq!(exp_state(&fd.store, fd.chars[0]), (1, 29, 2));

        // 5) Party kill: 3 equal level-1 members (13 EXP each; SP 2, 0, 0).
        // Member 0: no servitor -> 13 EXP / 2 SP.
        // Member 1: 30% servitor (1111) -> round(13 * 0.70) = 9 EXP / 0 SP.
        // Member 2: 90% servitor (1225) -> round(13 * 0.10) = 1 EXP / 0 SP.
        let mut fp = fixture(&[1, 1, 1], &[0, 0, 0], crate::config::C4_MAX_LEVEL);
        attach_test_summon(&mut fp.state, fp.chars[1], 1111, false);
        attach_test_summon(&mut fp.state, fp.chars[2], 1225, false);
        let mut out = Vec::new();
        grant_party_kill_experience(
            &fp.world_data,
            &fp.store,
            &mut fp.state,
            fp.chars[0] as u32,
            fp.mob_id,
            now,
            &mut out,
        );
        let sp_sv: Vec<i64> = fp.chars.iter().map(|&cid| exp_state(&fp.store, cid).2).collect();
        assert_eq!(sp_sv.iter().sum::<i64>(), 2);
        assert_eq!(exp_state(&fp.store, fp.chars[0]), (1, 13, sp_sv[0]));
        assert_eq!(exp_state(&fp.store, fp.chars[1]), (1, 9, sp_sv[1]));
        assert_eq!(exp_state(&fp.store, fp.chars[2]), (1, 1, sp_sv[2]));
    }

    #[test]
    fn party_kill_clears_stale_overhit_context_on_dead_killer_and_empty_party() {
        // 1) Dead killer: grants nothing AND clears stale overhit_context.
        let mut f_dead = fixture(&[1, 1], &[0, 0], crate::config::C4_MAX_LEVEL);
        let now = f_dead.state.wall_clock.now_ms();
        f_dead.state.npc_world.overhit_context.insert(
            f_dead.mob_id,
            (
                f_dead.chars[0] as u32,
                OverhitInput {
                    eligible: true,
                    overhit_damage: 100.0,
                    target_max_hp: 100.0,
                },
            ),
        );
        let snap = f_dead.state.hot_world.get_entity(f_dead.chars[0] as u32).unwrap();
        let _ = f_dead
            .state
            .hot_world
            .set_flags(f_dead.chars[0] as u32, snap.flags & !l2_hot_world_core::FLAG_ALIVE);
        let mut out = Vec::new();
        grant_party_kill_experience(
            &f_dead.world_data,
            &f_dead.store,
            &mut f_dead.state,
            f_dead.chars[0] as u32,
            f_dead.mob_id,
            now,
            &mut out,
        );
        assert!(
            f_dead.state.npc_world.overhit_context.is_empty(),
            "dead killer must clear stale overhit_context"
        );
        assert_eq!(exp_state(&f_dead.store, f_dead.chars[0]), (1, 0, 0));

        // 2) Empty eligible participant set (killer far out of party range):
        //    grants nothing AND clears stale overhit_context.
        let mut f_empty = fixture(&[1, 1], &[0, 0], crate::config::C4_MAX_LEVEL);
        let now2 = f_empty.state.wall_clock.now_ms();
        f_empty.state.npc_world.overhit_context.insert(
            f_empty.mob_id,
            (
                f_empty.chars[0] as u32,
                OverhitInput {
                    eligible: true,
                    overhit_damage: 100.0,
                    target_max_hp: 100.0,
                },
            ),
        );
        // Move both members far outside reward range.
        for &cid in &f_empty.chars {
            f_empty.state.hot_world.set_position(cid as u32, 9000.0, 9000.0, 0.0);
        }
        let mut out2 = Vec::new();
        grant_party_kill_experience(
            &f_empty.world_data,
            &f_empty.store,
            &mut f_empty.state,
            f_empty.chars[0] as u32,
            f_empty.mob_id,
            now2,
            &mut out2,
        );
        assert!(
            f_empty.state.npc_world.overhit_context.is_empty(),
            "empty participant list must clear stale overhit_context"
        );

        // 3) Positive control: living killer in range consumes overhit_context and grants bonus.
        let mut f_ok = fixture(&[1, 1], &[0, 0], crate::config::C4_MAX_LEVEL);
        let now3 = f_ok.state.wall_clock.now_ms();
        f_ok.state.npc_world.overhit_context.insert(
            f_ok.mob_id,
            (
                f_ok.chars[0] as u32,
                OverhitInput {
                    eligible: true,
                    overhit_damage: 100.0,
                    target_max_hp: 100.0,
                },
            ),
        );
        let mut out3 = Vec::new();
        grant_party_kill_experience(
            &f_ok.world_data,
            &f_ok.store,
            &mut f_ok.state,
            f_ok.chars[0] as u32,
            f_ok.mob_id,
            now3,
            &mut out3,
        );
        assert!(f_ok.state.npc_world.overhit_context.is_empty());
        assert!(exp_state(&f_ok.store, f_ok.chars[0]).1 > 0);
    }

    #[test]
    fn party_kill_enforces_strict_3d_radius_1500() {
        // Member 1 at exact same X/Y with dZ = 1500 (boundary) is excluded;
        // member 2 at dZ = 1499 is included.
        let mut f = fixture(&[1, 1, 1], &[0, 0, 0], crate::config::C4_MAX_LEVEL);
        let now = f.state.wall_clock.now_ms();
        let _ = f.state.hot_world.set_position(
            f.chars[1] as u32,
            MOB_X as f32,
            MOB_Y as f32,
            (MOB_Z + 1500) as f32,
        );
        let _ = f.state.hot_world.set_position(
            f.chars[2] as u32,
            MOB_X as f32,
            MOB_Y as f32,
            (MOB_Z + 1499) as f32,
        );
        let mut out = Vec::new();
        grant_party_kill_experience(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.chars[0] as u32,
            f.mob_id,
            now,
            &mut out,
        );
        assert_eq!(exp_state(&f.store, f.chars[0]).1, 18);
        assert_eq!(exp_state(&f.store, f.chars[1]), (1, 0, 0), "dZ=1500 boundary excluded");
        assert_eq!(exp_state(&f.store, f.chars[2]).1, 18, "dZ=1499 inside strict 3D radius");
    }

    #[test]
    fn party_kill_applies_per_member_post_share_level_gap() {
        // Lv13 + Lv28 vs Lv13 Stone Giant (`c4_legacy_monsters.json`: exp coeff
        // 3.224852071006 => 545.0 base EXP, 21 SP): bonus = 1.3 (28 - 13 = 15 < 20),
        // w13 = 169/953, w28 = 784/953.
        // Shares before gap: Lv13=125/4, Lv28=582/22.
        // Individual gaps: Lv13 (gap 0) => 125/4; Lv28 (gap 15, (5/6)^10) => 93/3.
        let mut f = fixture_with_mob(
            &[13, 28],
            &[0, 0],
            crate::config::C4_MAX_LEVEL,
            13,
            3.224_852_071_006,
            21,
        );
        let now = f.state.wall_clock.now_ms();
        let mut out = Vec::new();
        grant_party_kill_experience(
            &f.world_data,
            &f.store,
            &mut f.state,
            f.chars[0] as u32,
            f.mob_id,
            now,
            &mut out,
        );
        assert_eq!(exp_state(&f.store, f.chars[0]), (13, 125, 4));
        assert_eq!(exp_state(&f.store, f.chars[1]), (28, 93, 3));
    }

    #[test]
    fn party_kill_randomizes_sp_remainder_across_multiple_kills() {
        // Across 15 kills of a 3-member Lv1 party (2 SP remainder per kill),
        // exact conservation holds (sum = 30 SP) and remainder is not stuck at index 0.
        let mut f = fixture(&[1, 1, 1], &[0, 0, 0], crate::config::C4_MAX_LEVEL);
        let mut out = Vec::new();
        for i in 0..15_u64 {
            let now = f.state.wall_clock.now_ms().saturating_add(i);
            out.clear();
            grant_party_kill_experience(
                &f.world_data,
                &f.store,
                &mut f.state,
                f.chars[0] as u32,
                f.mob_id,
                now,
                &mut out,
            );
        }
        let sp_got: Vec<i64> = f.chars.iter().map(|&cid| exp_state(&f.store, cid).2).collect();
        assert_eq!(sp_got.iter().sum::<i64>(), 30);
        let nonzero = sp_got.iter().filter(|&&sp| sp > 0).count();
        assert!(nonzero >= 2, "SP remainder must spread across members: {sp_got:?}");
    }

    #[test]
    fn party_kill_damage_share_pet_uses_party_then_pet_order_and_avg_member_damage() {
        let mut f = fixture(&[20, 20], &[0, 0], crate::config::C4_MAX_LEVEL);
        let p1 = f.chars[0];
        let p2 = f.chars[1];
        // Attach a living Wolf (12077, exp_type_pct = None -> damage-share pet) to p1.
        let wolf_id = f.state.npc_world.allocate_id();
        let mut wolf_tmpl = test_mob(20, 0.0, 0);
        wolf_tmpl.self_id = 12077;
        f.state.npc_world.npcs.insert(
            wolf_id,
            NpcInstance {
                id: wolf_id,
                template: Arc::new(wolf_tmpl),
                blueprint: None,
                head: 0,
                dead: false,
                state_run: false,
                state_attack: false,
                show_summon_animation: false,
                combat: None,
                spoil: None,
                sown: None,
                home_x: 0,
                home_y: 0,
                home_z: 0,
            },
        );
        let mut wolf_state = super::super::summon::SummonState::new_servitor(
            p1,
            0,
            super::super::summon::SummonControlMode::Follow,
            true,
            60_000,
            60_000,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
        );
        wolf_state.is_pet = true;
        wolf_state.pet_level = 20;
        f.world_data = Arc::new(crate::data_loader::LoadedWorldData::load_from_dir(&std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../data")).expect("load world_data"));
        wolf_state.pet_exp = f.world_data.pet_catalog.stats_for(12077, 20).unwrap().exp;
        f.state.npc_world.summons.insert(wolf_id, wolf_state);
        f.state.npc_world.owner_to_summon.insert(p1, wolf_id);
        f.state.hot_world.upsert_entity(EntitySpec {
            entity_id: wolf_id,
            flags: FLAG_ALIVE | l2_hot_world_core::FLAG_NPC,
            hp: 100.0,
            max_hp: 100.0,
            mp: 0.0,
            max_mp: 0.0,
            cp: 0.0,
            max_cp: 0.0,
            hp_regen: 0.0,
            mp_regen: 0.0,
            cp_regen: 0.0,
            x: -71300.0,
            y: 258271.0,
            z: -3104.0,
            move_speed: 0.0,
            aggro_radius: 0.0,
            aggro_eligible_at_ms: 0,
            lod_tier: 0,
        }).unwrap();
        // Give mob ample EXP and record damage: p1=100 (incl. wolf=40), p2=100 -> avg=100, wolf_share=0.4, owner_share=0.6.
        let mut mob_t = (*f.state.npc_world.npcs.get(&f.mob_id).unwrap().template).clone();
        mob_t.level = 20;
        mob_t.exp = 1000.0;
        mob_t.sp = 100;
        f.state.npc_world.npcs.get_mut(&f.mob_id).unwrap().template = Arc::new(mob_t);
        f.state.npc_world.record_npc_damage_contrib(f.mob_id, p1 as u32, 20.0, 100.0);
        f.state.npc_world.record_npc_damage_contrib(f.mob_id, p2 as u32, 20.0, 100.0);
        f.state.npc_world.npc_pet_damage.entry(f.mob_id).or_default().insert(wolf_id, 40.0);
        let wolf_exp_before = f.state.npc_world.summons.get(&wolf_id).unwrap().pet_exp;
        let now_ms = f.state.wall_clock.now_ms();
        let mut out = Vec::new();
        grant_party_kill_experience(
            &f.world_data,
            &f.store,
            &mut f.state,
            p1 as u32,
            f.mob_id,
            now_ms,
            &mut out,
        );
        let (_, p1_exp, _) = exp_state(&f.store, p1);
        let (_, p2_exp, _) = exp_state(&f.store, p2);
        let wolf_gain = f.state.npc_world.summons.get(&wolf_id).unwrap().pet_exp - wolf_exp_before;
        assert!(wolf_gain > 0, "damage-share Wolf must earn EXP (p1={p1_exp}, p2={p2_exp}, wolf={wolf_gain})");
        assert!(p1_exp > 0 && p2_exp > 0 && p1_exp < p2_exp, "party->pet order: p1 ({p1_exp}) pays Wolf ({wolf_gain}), p2 ({p2_exp}) keeps full party share");
        let ratio = wolf_gain as f64 / (p2_exp as f64);
        assert!((ratio - 0.4).abs() < 0.05, "expected Wolf share ~40% of equal party share, got ratio={ratio:.3}");
    }

    #[cfg(feature = "bots")]
    fn add_test_bot_entity(
        f: &mut PartyFixture,
        bot_id: i64,
        level: i32,
        activity: &str,
        alive: bool,
        x: i32,
        y: i32,
        z: i32,
    ) {
        let mut bot =
            super::super::bots::bot_visibility::tests::make_test_bot(&f.world_data, 0, x, y, z);
        bot.id = bot_id;
        bot.name = format!("BotParty{bot_id}");
        bot.level = level;
        bot.activity = activity.to_string();
        f.state.sim.living.add_bot(bot);
        let flags = if alive {
            FLAG_ALIVE | l2_hot_world_core::FLAG_BOT
        } else {
            l2_hot_world_core::FLAG_BOT
        };
        f.state
            .hot_world
            .upsert_entity(EntitySpec {
                entity_id: bot_id as u32,
                flags,
                hp: if alive { 200.0 } else { 0.0 },
                max_hp: 200.0,
                mp: 80.0,
                max_mp: 80.0,
                cp: 50.0,
                max_cp: 50.0,
                hp_regen: 0.0,
                mp_regen: 0.0,
                cp_regen: 0.0,
                x: x as f32,
                y: y as f32,
                z: z as f32,
                move_speed: 120.0,
                aggro_radius: 0.0,
                aggro_eligible_at_ms: 0,
                lod_tier: 0,
            })
            .unwrap();
    }

    #[cfg(feature = "bots")]
    #[test]
    fn bot_party_kill_rewards_splits_exp_sp_adena_and_rotates_loot_cursor() {
        let mut f = fixture(&[1], &[0], crate::config::C4_MAX_LEVEL);
        let (b1, b2, b3) = (900_001_i64, 900_002_i64, 900_003_i64);
        for id in [b1, b2, b3] {
            add_test_bot_entity(&mut f, id, 1, "hunting", true, MOB_X, MOB_Y, MOB_Z);
        }
        let corpse = (MOB_X as f32, MOB_Y as f32, MOB_Z as f32);
        let mut seen_loot = Vec::new();
        let mut cursor = 0usize;
        for _ in 0..3 {
            let r = compute_bot_party_kill_rewards(
                &mut f.state,
                b1,
                &[b1, b2, b3],
                corpse,
                MOB_LEVEL,
                MOB_BASE_EXP,
                MOB_BASE_SP,
                10,
                3,
                cursor,
            )
            .expect("3-bot party kill rewards");
            assert!(r.is_party_split);
            assert_eq!(r.shares.len(), 3);
            assert_eq!(r.next_loot_cursor, cursor + 1);
            cursor = r.next_loot_cursor;
            let sp_sum: i64 = r.shares.iter().map(|s| s.sp).sum();
            let adena_sum: i64 = r.shares.iter().map(|s| s.adena).sum();
            assert_eq!(sp_sum, 2, "SP remainder must be conserved: {:?}", r.shares);
            assert_eq!(adena_sum, 10, "adena remainder must be conserved: {:?}", r.shares);
            for s in &r.shares {
                assert_eq!(s.exp, 13, "3-member Lv1 C4 share: {s:?}");
                let expected_adena = if s.bot_id == b1 { 4 } else { 3 };
                assert_eq!(s.adena, expected_adena, "remainder adena goes to killer: {s:?}");
            }
            let loot_credit_count = r.shares.iter().filter(|s| s.gets_loot_credit).count();
            assert_eq!(loot_credit_count, 1);
            seen_loot.push(r.loot_recipient.unwrap());
        }
        assert_eq!(seen_loot, vec![b1, b2, b3], "By Turn loot must rotate across all 3 bots");
        // Cold bot-only party never mutates PartyRegistry.
        assert!(f.state.sim.parties.group_for_char(b1).is_none());
    }

    #[cfg(feature = "bots")]
    #[test]
    fn bot_party_kill_rewards_excludes_dead_out_of_range_and_town_members() {
        let mut f = fixture(&[1], &[0], crate::config::C4_MAX_LEVEL);
        let (killer, ok_mate, dead_mate, far_mate, town_mate) =
            (901_001_i64, 901_002_i64, 901_003_i64, 901_004_i64, 901_005_i64);
        let (bot_dead_flag, shop_mate, merch_mate, human_conn_mate, companion_mate, registry_mate) = (
            901_006_i64,
            901_007_i64,
            901_008_i64,
            901_009_i64,
            901_010_i64,
            901_011_i64,
        );
        add_test_bot_entity(&mut f, killer, 1, "hunting", true, MOB_X, MOB_Y, MOB_Z);
        add_test_bot_entity(&mut f, ok_mate, 1, "hunting", true, MOB_X, MOB_Y, MOB_Z + 1499);
        add_test_bot_entity(&mut f, dead_mate, 1, "hunting", false, MOB_X, MOB_Y, MOB_Z);
        add_test_bot_entity(&mut f, far_mate, 1, "hunting", true, MOB_X, MOB_Y, MOB_Z + 1500);
        add_test_bot_entity(&mut f, town_mate, 1, "shopping", true, MOB_X, MOB_Y, MOB_Z);
        add_test_bot_entity(&mut f, bot_dead_flag, 1, "hunting", true, MOB_X, MOB_Y, MOB_Z);
        add_test_bot_entity(&mut f, shop_mate, 1, "hunting", true, MOB_X, MOB_Y, MOB_Z);
        add_test_bot_entity(&mut f, merch_mate, 1, "hunting", true, MOB_X, MOB_Y, MOB_Z);
        add_test_bot_entity(&mut f, human_conn_mate, 1, "hunting", true, MOB_X, MOB_Y, MOB_Z);
        add_test_bot_entity(
            &mut f,
            companion_mate,
            1,
            "party_companion",
            true,
            MOB_X,
            MOB_Y,
            MOB_Z,
        );
        add_test_bot_entity(&mut f, registry_mate, 1, "hunting", true, MOB_X, MOB_Y, MOB_Z);
        {
            let dead_idx = f.state.sim.living.by_id[&bot_dead_flag];
            f.state.sim.living.bots[dead_idx].dead = true;
            let shop_idx = f.state.sim.living.by_id[&shop_mate];
            f.state.sim.living.bots[shop_idx].afk_shop =
                Some(super::super::bots::living_world::AfkBotShop {
                    city: None,
                    shop_id: 1,
                    store_type: 1,
                    title: "Shop".to_string(),
                    package_sale: false,
                    escrow_adena: 0,
                    revision: 1,
                    lines: Vec::new(),
                });
            let merch_idx = f.state.sim.living.by_id[&merch_mate];
            f.state.sim.living.bots[merch_idx].merchant_title = Some("Selling".to_string());
            f.state.char_to_conn.insert(human_conn_mate, 999);
            f.state.sim.parties.insert_test_party(
                901_999,
                0,
                &[(901_999, "HeadlessLeader"), (registry_mate, "HeadlessRegBot")],
            );
        }
        let r = compute_bot_party_kill_rewards(
            &mut f.state,
            killer,
            &[
                killer,
                ok_mate,
                dead_mate,
                far_mate,
                town_mate,
                bot_dead_flag,
                shop_mate,
                merch_mate,
                human_conn_mate,
                companion_mate,
                registry_mate,
                ok_mate,
            ],
            (MOB_X as f32, MOB_Y as f32, MOB_Z as f32),
            MOB_LEVEL,
            MOB_BASE_EXP,
            MOB_BASE_SP,
            12,
            0,
            0,
        )
        .expect("2 eligible bot party members");
        assert!(r.is_party_split);
        let ids: Vec<i64> = r.shares.iter().map(|s| s.bot_id).collect();
        assert_eq!(
            ids,
            vec![killer, ok_mate],
            "dead/bot.dead/far/town/afk_shop/merchant/human_conn/companion/registry/duplicate excluded"
        );
        for s in &r.shares {
            assert_eq!(s.exp, 18);
            assert_eq!(s.sp, 1);
            assert_eq!(s.adena, 6);
        }
        assert_eq!(r.loot_recipient, Some(killer));
        assert!(compute_bot_party_kill_rewards(
            &mut f.state,
            companion_mate,
            &[companion_mate, killer, ok_mate],
            (MOB_X as f32, MOB_Y as f32, MOB_Z as f32),
            MOB_LEVEL,
            MOB_BASE_EXP,
            MOB_BASE_SP,
            12,
            0,
            0,
        )
        .is_none());
        assert!(compute_bot_party_kill_rewards(
            &mut f.state,
            registry_mate,
            &[registry_mate, killer, ok_mate],
            (MOB_X as f32, MOB_Y as f32, MOB_Z as f32),
            MOB_LEVEL,
            MOB_BASE_EXP,
            MOB_BASE_SP,
            12,
            0,
            0,
        )
        .is_none());
    }

    #[cfg(feature = "bots")]
    #[test]
    fn bot_party_kill_rewards_solo_positive_control_and_ineligible_killer() {
        let mut f = fixture(&[1], &[0], crate::config::C4_MAX_LEVEL);
        let (killer, town_mate, dead_mate, far_mate) =
            (902_001_i64, 902_002_i64, 902_003_i64, 902_004_i64);
        add_test_bot_entity(&mut f, killer, 1, "hunting", true, MOB_X, MOB_Y, MOB_Z);
        add_test_bot_entity(&mut f, town_mate, 1, "shopping", true, MOB_X, MOB_Y, MOB_Z);
        add_test_bot_entity(&mut f, dead_mate, 1, "hunting", false, MOB_X, MOB_Y, MOB_Z);
        add_test_bot_entity(&mut f, far_mate, 1, "hunting", true, MOB_X, MOB_Y, MOB_Z + 1500);
        let corpse = (MOB_X as f32, MOB_Y as f32, MOB_Z as f32);

        // Solo bot and party whose mates are all ineligible both return full solo reward.
        for candidates in [
            vec![killer],
            vec![killer, town_mate],
            vec![killer, dead_mate, far_mate],
        ] {
            let r = compute_bot_party_kill_rewards(
                &mut f.state,
                killer,
                &candidates,
                corpse,
                MOB_LEVEL,
                MOB_BASE_EXP,
                MOB_BASE_SP,
                12,
                3,
                7,
            )
            .expect("solo positive control");
            assert!(!r.is_party_split, "no phantom party bonus for {candidates:?}");
            assert_eq!(r.next_loot_cursor, 7);
            assert_eq!(r.loot_recipient, Some(killer));
            assert_eq!(
                r.shares,
                vec![BotPartyMemberReward {
                    bot_id: killer,
                    exp: 29,
                    sp: 2,
                    adena: 12,
                    gets_loot_credit: true,
                }]
            );
        }

        // Negative controls: town-errand killer, dead killer, out-of-range killer, absent killer.
        assert!(compute_bot_party_kill_rewards(
            &mut f.state,
            town_mate,
            &[killer, town_mate],
            corpse,
            MOB_LEVEL,
            MOB_BASE_EXP,
            MOB_BASE_SP,
            12,
            0,
            0,
        )
        .is_none());
        assert!(compute_bot_party_kill_rewards(
            &mut f.state,
            dead_mate,
            &[killer, dead_mate],
            corpse,
            MOB_LEVEL,
            MOB_BASE_EXP,
            MOB_BASE_SP,
            12,
            0,
            0,
        )
        .is_none());
        assert!(compute_bot_party_kill_rewards(
            &mut f.state,
            far_mate,
            &[killer, far_mate],
            corpse,
            MOB_LEVEL,
            MOB_BASE_EXP,
            MOB_BASE_SP,
            12,
            0,
            0,
        )
        .is_none());
        assert!(compute_bot_party_kill_rewards(
            &mut f.state,
            killer,
            &[ok_missing_id()],
            corpse,
            MOB_LEVEL,
            MOB_BASE_EXP,
            MOB_BASE_SP,
            12,
            0,
            0,
        )
        .is_none());
    }

    #[cfg(feature = "bots")]
    #[inline]
    fn ok_missing_id() -> i64 {
        999_999
    }

    #[cfg(feature = "bots")]
    #[test]
    fn bot_party_kill_rewards_matches_human_level_gap_math() {
        let mut f = fixture(&[1], &[0], crate::config::C4_MAX_LEVEL);
        let (b13, b28) = (903_001_i64, 903_002_i64);
        add_test_bot_entity(&mut f, b13, 13, "hunting", true, MOB_X, MOB_Y, MOB_Z);
        add_test_bot_entity(&mut f, b28, 28, "hunting", true, MOB_X, MOB_Y, MOB_Z);
        let (base_exp, base_sp) = calc_strong_type_kill_rewards(13, 3.224_852_071_006, 21, 1.0);
        let r = compute_bot_party_kill_rewards(
            &mut f.state,
            b13,
            &[b13, b28],
            (MOB_X as f32, MOB_Y as f32, MOB_Z as f32),
            13,
            base_exp,
            base_sp.round() as i64,
            156,
            0,
            0,
        )
        .expect("Lv13+Lv28 bot party rewards");
        assert!(r.is_party_split);
        assert_eq!((r.shares[0].exp, r.shares[0].sp), (125, 4));
        assert_eq!((r.shares[1].exp, r.shares[1].sp), (93, 3));
        assert_eq!(r.shares[0].adena + r.shares[1].adena, 156);
    }
}
