//! Role balance, history and physical availability shared by owners of
//! personal gear and workshop orders.
use super::*;
use l2_bot_party_core::party_rules::{
    CompCandidate, PeerRuns, comp_role_for_state, comp_select_recruits, comp_shares_experience,
    is_support_role,
};

fn candidate(b: &BotState) -> CompCandidate {
    let p = b.persona.map(|p| p.traits);
    CompCandidate {
        character_id: b.id as f64,
        level: b.level.into(),
        clan_id: b.clan_id as f64,
        role: comp_role_for_state(matches!(b.class_id, 54 | 55 | 117), Some(&b.role)),
        party_history: b
            .history
            .peers()
            .map(|(peer_id, runs)| PeerRuns {
                peer_id: peer_id as f64,
                runs: runs.into(),
            })
            .collect(),
        has_persona: p.is_some(),
        sociability: p.map_or(0., |p| p.sociability),
        ambition: p.map_or(0., |p| p.ambition),
        empathy: p.map_or(0., |p| p.empathy),
        commitment: p.map_or(0., |p| p.commitment),
        caution: p.map_or(0., |p| p.caution),
    }
}

pub(super) fn recall(a: &BotState, b: &BotState, now: i64) -> f64 {
    a.relations
        .as_ref()
        .and_then(|j| j.party_edges(now).find(|(id, _)| *id == b.id))
        .map_or(0., |(_, score)| score)
}

pub(super) fn compatible(l: &LivingWorld, slots: &[usize], now: i64) -> bool {
    for (pos, &x) in slots.iter().enumerate() {
        for &y in &slots[..pos] {
            let (a, b) = l.feelings(l.bots[x].id, l.bots[y].id, now);
            if !a.ready
                || !b.ready
                || a.war_mutual
                || b.war_mutual
                || a.disposition == "hostile"
                || b.disposition == "hostile"
            {
                return false;
            }
        }
    }
    true
}

pub(super) fn free(l: &LivingWorld, slot: usize, now: i64) -> bool {
    let b = &l.bots[slot];
    b.party_id.is_none()
        && !b.has_escrow()
        && (!b.prefers_solo(now) || b.material_request())
        && b.order_wait_until_ms <= now
        && b.merchant_title.is_none()
        && b.afk_shop.is_none()
        && !is_seated_bot(b)
        && !b
            .extra_stats
            .get("clanPartyObjective")
            .is_some_and(|v| !v.is_null())
        && materials::usable(l, b)
}

pub(super) type Shortlist = HashMap<(i32, &'static str), Vec<usize>>;

pub(super) fn supports(l: &LivingWorld, now: i64) -> Shortlist {
    let mut list = Shortlist::new();
    for (i, b) in l.bots.iter().enumerate() {
        if b.party_id.is_some()
            || !is_support_role(&b.role)
            || l.material_index.searching(b.id)
            || b.direct_hunt()
            || b.recruit_review.is_some()
            || matches!(b.class_id, 54 | 55 | 117)
            || b.extra_stats
                .get("partyRequest")
                .is_some_and(|v| !v.is_null())
            || !free(l, i, now)
        {
            continue;
        }
        let role = match b.role.as_str() {
            "healer" => "healer",
            "buffer" => "buffer",
            _ => "tank",
        };
        list.entry((b.level, role)).or_default().push(i);
    }
    list
}

pub(super) fn assemble(
    w: &LoadedWorldData,
    l: &LivingWorld,
    core: &[usize],
    list: &Shortlist,
    limit: usize,
    now: i64,
) -> Option<Vec<usize>> {
    let seed = *core.first()?;
    let lead = &l.bots[seed];
    let mut pool = core.to_vec();
    if pool.len() < limit {
        let mut inspected = 0;
        'scan: for gap in [0, -1, 1, -2, 2, -3, 3, -4, 4] {
            for role in ["healer", "buffer", "tank"] {
                if inspected >= 24 || pool.len() >= core.len() + 12 {
                    break 'scan;
                }
                let Some(rows) = list.get(&(lead.level + gap, role)) else {
                    continue;
                };
                inspected += 1;
                let offset = (now.max(0) as usize / 15000).wrapping_add(seed) % rows.len();
                if let Some(&slot) = rows
                    .iter()
                    .cycle()
                    .skip(offset)
                    .take(rows.len().min(8))
                    .find(|&&i| {
                        l.bots[i].party_id.is_none()
                            && compatible(l, &[seed, i], now)
                            && l.suppliers.would_stay(w, &l.bots[i])
                    })
                {
                    pool.push(slot);
                }
            }
        }
    }
    let values = pool
        .iter()
        .map(|&i| candidate(&l.bots[i]))
        .collect::<Vec<_>>();
    let extra = comp_select_recruits(
        &values,
        core.len(),
        limit as f64,
        DEFAULT_LEVEL_RANGE,
        Some(0),
        true,
        &mut |a, b| {
            let (a, b) = (&l.bots[pool[a]], &l.bots[pool[b]]);
            Ok::<_, std::convert::Infallible>((recall(a, b, now) + recall(b, a, now)) * 0.5)
        },
    )
    .ok()?;
    let mut team = core.to_vec();
    team.extend(extra.into_iter().map(|i| pool[i + core.len()]));
    let levels = team
        .iter()
        .map(|&i| f64::from(l.bots[i].level))
        .collect::<Vec<_>>();
    (team.len() >= 2 && comp_shares_experience(&levels) && compatible(l, &team, now))
        .then_some(team)
}
