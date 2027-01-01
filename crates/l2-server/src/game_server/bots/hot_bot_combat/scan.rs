//! One spatial query. The first valid close candidate discards the entire
//! outer ring. At most K scores are kept, ordered by (descending score, id).
use super::*;

impl BotPveState {
    pub(in crate::game_server::bots) fn wake_for_defence(&mut self) {
        self.next_scan_ms = 0;
        self.empty_scans = 0;
    }

    pub(super) fn defer_scan(&mut self, id: i64, now: u64, companion: bool) {
        self.empty_scans = self.empty_scans.saturating_add(1);
        // Only the search backs off. Healing and resurrection stay responsive.
        let delay = if companion {
            PVE_RECHECK_MS
        } else {
            let salt = crate::game_server::bots::living_world::hash64(id as u64 ^ now);
            let intervals = match self.empty_scans {
                1 => 1,
                2 => 2,
                3 => 4,
                _ if self.journey.as_ref().is_some_and(|j| j.moving()) => 3,
                _ => 10,
            };
            PVE_RECHECK_MS * intervals + salt % 211
        };
        self.next_scan_ms = now.saturating_add(delay);
    }
}

type Point = (i32, i32, i32);
type Candidate = (u32, f64, Point);

#[derive(Default)]
struct Shortlist {
    items: [Candidate; PVE_MAX_RAYCAST_CANDIDATES],
    n: usize,
    near: bool,
}
impl Shortlist {
    fn consider(&mut self, new: Candidate, near: bool) {
        if self.near && !near {
            return;
        }
        if near && !self.near {
            self.near = true;
            self.n = 0;
        }
        let index = self.items[..self.n]
            .partition_point(|&(id, s, _)| s > new.1 || (s == new.1 && id < new.0));
        if index == self.items.len() {
            return;
        }
        self.n = (self.n + 1).min(self.items.len());
        self.items.copy_within(index..self.n - 1, index + 1);
        self.items[index] = new;
    }

    fn best(&self, mut direct: impl FnMut(Point) -> bool) -> Option<u32> {
        let mut best = None;
        for &(id, base, pos) in &self.items[..self.n] {
            if best.is_some_and(|(_, score)| base + 400. < score) {
                break;
            }
            let score = base + if direct(pos) { 400. } else { 0. };
            if best.is_none_or(|(other, previous)| {
                score > previous || (score == previous && id < other)
            }) {
                best = Some((id, score));
            }
        }
        best.map(|(id, _)| id)
    }
}

pub(super) fn select_mob_target(
    world_data: &LoadedWorldData,
    state: &mut WorldState,
    bot_id: i64,
    bot_entity: u32,
    bot: BotPveLocSnap,
    cached: &BotPveActorSnap,
    epoch_now: u64,
    companion_anchor: Option<(i64, f64, f64, f64, bool)>,
    order: Option<field::Orders>,
) -> Option<u32> {
    let bx = f64::from(bot.loc_x);
    let by = f64::from(bot.loc_y);
    let bz = f64::from(bot.loc_z);
    let is_mage = bot_is_mage_like(cached);
    let role = if is_mage {
        TargetRole::Mage
    } else {
        TargetRole::Other
    };

    let l = &state.sim.living;
    let objective = order.map(|_| l.preferred_prey(world_data, &l.bots[l.by_id[&bot_id]]));
    let excluded = order.and_then(|_| l.bots[l.by_id[&bot_id]].waiting_prey());
    let wide = order.filter(|o| {
        o.leader == bot_id
            && l.bot_visibility
                .pve
                .get(&bot_id)
                .is_some_and(|p| field::due(p, epoch_now))
    });
    let radius = if wide.is_some() {
        state.sim.living.work.wide_scans += 1;
        field::RADIUS
    } else if objective.is_some() {
        field::PULL_RADIUS
    } else {
        PVE_SEARCH_RADIUS_FALLBACK
    };
    let ids = &mut state.sim.living.bot_visibility.scratch_npcs;
    state
        .hot_world
        .query_npcs_in_radius_into(bx, by, radius, ids);
    let mut candidates = std::mem::take(ids);
    state.sim.living.work.target_scans += 1;
    state.sim.living.work.scan_candidates += candidates.len() as u64;
    let mut top = Shortlist::default();
    for &npc_id in &candidates {
        let Some(nsnap) = state.hot_world.get_entity(npc_id) else {
            continue;
        };
        let nx = nsnap.x as f64;
        let ny = nsnap.y as f64;
        let nz = nsnap.z as f64;
        let dist = distance_2d(bx, by, nx, ny);
        if wide.is_some() && dist > field::PULL_RADIUS {
            continue;
        }
        let near = objective.is_some() || dist <= PVE_SEARCH_RADIUS_PRIMARY;
        if (top.near && !near)
            || (bz - nz).abs() > 800.
            || nsnap.hp <= 0.
            || nsnap.flags & FLAG_ALIVE == 0
        {
            continue;
        }
        let blacklisted = state
            .sim
            .living
            .bot_visibility
            .pve
            .get(&bot_id)
            .is_some_and(|p| p.is_blacklisted(npc_id, epoch_now));
        if blacklisted {
            continue;
        }
        if !huntable(world_data, state, bot_entity, npc_id, epoch_now, true) {
            continue;
        }
        let Some(npc) = state.npc_world.npcs.get(&npc_id) else {
            continue;
        };
        // Prefer mobs already attacking this bot or engaged by its human party leader.
        let attacking_me = npc
            .combat
            .as_ref()
            .is_some_and(|c| c.target_id == bot_entity);
        if !attacking_me && Some(npc.template.self_id) == excluded { continue; }
        let party_engaged =
            companion_anchor.is_some() && mob_engaged_by_party_human(state, npc_id, bot_id);
        if let Some((_, lx, ly, _, leader_alive)) = companion_anchor {
            if !companion_engages(state, bot_id, npc_id, party_engaged) {
                continue;
            }
            let leader_dist = distance_2d(lx, ly, nx, ny);
            if (!leader_alive && !attacking_me)
                || (party_engaged && leader_dist > COMPANION_TETHER_DIST)
                || (!attacking_me && !party_engaged && leader_dist > COMPANION_ASSIST_RADIUS)
            {
                continue;
            }
        }
        let level_gap = npc.template.level - bot.level;
        if !attacking_me && !party_engaged && !(-12..=8).contains(&level_gap) {
            continue;
        }
        let power = target_power_ratio(&PowerRatioInput {
            role,
            bot_p_atk: cached.p_atk,
            bot_m_atk: cached.m_atk,
            bot_p_def: cached.p_def,
            bot_max_hp: bot.max_hp.max(1.0),
            npc_p_atk: npc.template.p_atk.max(1.0),
            npc_p_def: npc.template.p_def.max(1.0),
            npc_m_def: npc.template.m_def.max(1.0),
            npc_max_hp: npc.template.effective_max_hp(),
            bot_offense_ratio: 0.0,
        })
        .unwrap_or(1.0);
        // Prefer an unclaimed pull. A rival is a fallback, never an assist bonus.
        let base_score =
            if !attacking_me && !party_engaged && competition::rival(state, bot_id, npc_id) {
                -10_000. - dist
            } else if attacking_me && objective.is_some() {
                10_000. - dist
            } else if let Some(mob) = objective {
                if (bz - nz).abs() >= 500. {
                    continue;
                }
                if npc.template.self_id == mob {
                    4000. - dist
                } else {
                    1800. - dist
                }
            } else if party_engaged {
                6_000.0 - dist
            } else if attacking_me {
                5_000.0 - dist
            } else if state
                .sim
                .living
                .bot_visibility
                .npc_claims
                .contains_key(&npc_id)
            {
                4_000.0 - dist
            } else {
                1_500.0 - dist - (f64::from(level_gap.abs()) * 90.0)
                    + (power.clamp(0.4, 2.0) * 120.0)
            };
        top.consider(
            (
                npc_id,
                base_score,
                (nx.round() as i32, ny.round() as i32, nz.round() as i32),
            ),
            near,
        );
    }
    if objective.is_some() {
        let mut gate = (top.n > 0)
            .then(|| field::safety::Gate::new(world_data, state, bot_id))
            .flatten();
        let from = (bot.loc_x, bot.loc_y, bot.loc_z);
        let mut picked = None;
        for &(npc, _, to) in &top.items[..top.n] {
            if !field::contact(state, npc, bot_id)
                && gate
                    .as_mut()
                    .is_some_and(|g| !g.accepts(world_data, state, npc, &candidates))
            {
                state.sim.living.work.refused_pulls += 1;
                continue;
            }
            state.sim.living.work.scan_rays += 1;
            if state.geodata.has_line_of_sight(from, to) {
                picked = Some(npc);
                break;
            }
        }
        if let Some(order) = wide {
            if picked.is_none() {
                field::survey(
                    world_data,
                    state,
                    bot_id,
                    order,
                    epoch_now,
                    &candidates,
                    gate,
                );
            } else if let Some(p) = state.sim.living.bot_visibility.pve.get_mut(&bot_id) {
                // Do not repeat the larger query on every quick kill.
                field::searched(p, epoch_now);
            }
        }
        candidates.clear();
        state.sim.living.bot_visibility.scratch_npcs = candidates;
        return picked;
    }
    candidates.clear();
    state.sim.living.bot_visibility.scratch_npcs = candidates;
    top.best(|to| {
        state.sim.living.work.scan_rays += 1;
        state
            .geodata
            .can_walk_straight((bot.loc_x, bot.loc_y, bot.loc_z), to)
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn single_query_top_k_matches_the_two_ring_search_in_any_order() {
        for seed in 0..600_u64 {
            let mut shortlist = Shortlist::default();
            let mut candidates = vec![];
            let mut random = seed;
            for id in (1..=seed as u32 % 93).rev() {
                random = crate::game_server::bots::living_world::hash64(random ^ u64::from(id));
                let score = (random % 16) as f64 * 100. - 300.;
                let near = seed % 4 != 0 && random & 32 != 0;
                let point = (id as i32, 0, 0);
                candidates.push(((id, score, point), near));
                shortlist.consider((id, score, point), near);
            }
            if candidates.iter().any(|t| t.1) {
                candidates.retain(|t| t.1)
            }
            candidates.sort_by(|(a, _), (b, _)| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
            candidates.truncate(PVE_MAX_RAYCAST_CANDIDATES);
            let clear = |pt: Point| (pt.0 as u64 + seed) % 5 == 0;
            let expected = candidates
                .into_iter()
                .map(|((id, score, pt), _)| {
                    (
                        (score as i32) + if clear(pt) { 400 } else { 0 },
                        std::cmp::Reverse(id),
                    )
                })
                .max()
                .map(|(_, id)| id.0);
            let mut rays = 0;
            assert_eq!(
                shortlist.best(|p| {
                    rays += 1;
                    clear(p)
                }),
                expected
            );
            assert!(rays <= PVE_MAX_RAYCAST_CANDIDATES);
        }
    }
    #[test]
    fn search_backoff_does_not_lock_support_and_damage_wakes_it() {
        let mut pve = BotPveState::default();
        for _ in 0..20 {
            pve.defer_scan(13, 1000, false);
        }
        assert!((6000..6211).contains(&pve.next_scan_ms));
        assert_eq!(pve.next_action_ms, 0);
        pve.wake_for_defence();
        assert_eq!(pve.next_scan_ms, 0);
        pve.defer_scan(13, 1000, true);
        assert_eq!(pve.next_scan_ms, 1500);
    }
}
