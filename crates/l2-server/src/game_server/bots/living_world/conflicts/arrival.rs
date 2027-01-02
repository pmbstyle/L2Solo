//! EnemyMet. Judge each arrival once, including a remembered aggressor
//! walking up to the victim. A mixed pair cannot start a fight across the
//! visibility boundary. The world thread owns the final admission.
use super::*;
use contest::{
    EnemyStateSpec,
    RollPart::{Num, Str},
};

pub(in crate::game_server::bots) struct Sighting {
    pub actor: i64,
    pub peer: i64,
    pub reason: &'static str,
    pub roll: f64,
    pub key: String,
    pub at: i64,
    pub stays: [u32; 2],
}

fn state(b: &BotState, war: bool) -> EnemyStateSpec {
    EnemyStateSpec {
        character_id: b.id as f64,
        phase: b.phase.clone(),
        activity: b.activity.clone(),
        hp: b.hp,
        has_spot_id: !b.spot_id.is_empty(),
        has_travel: false,
        has_wait: false,
        has_supply_errand: b.errand.is_some(),
        has_warehouse_workflow: false,
        has_market_return: false,
        pvp_expires_at: 0.,
        clan_id: b.clan_id as f64,
        party_id: b.party_id.clone(),
        karma: b.karma.into(),
        flag_until: b.flag_until() as f64,
        has_mutual_war: war,
        remembered_ids: b
            .relations
            .as_deref()
            .map_or_else(Vec::new, |r| r.known_hunters().map(|v| v as f64).collect()),
    }
}

/// Cap before materializing relationship rows. Overflow uses the same
/// per-spawn keys as the JS worker, never the arbitrary insertion order.
fn occupants(ids: &mut Vec<usize>, l: &LivingWorld, spot: &str, first: i64, step: f64) {
    let max = contest::ENEMY_MET_MAX_STANDING;
    if ids.len() <= max {
        ids.sort_unstable_by_key(|&i| l.bots[i].id);
        return;
    }
    let mut scored: Vec<_> = ids
        .iter()
        .map(|&i| {
            let id = l.bots[i].id;
            let roll = contest::tendency_roll(&[
                Str("enemy_met_pick"),
                Str(spot),
                Num(first as f64),
                Num(step),
                Num(id as f64),
            ]);
            (roll.to_bits(), id, i)
        })
        .collect();
    // Every draw is finite and nonnegative. The bit order is the draw order.
    scored.select_nth_unstable(max);
    scored.truncate(max);
    scored.sort_unstable();
    ids.clear();
    ids.extend(scored.into_iter().map(|(_, _, i)| i));
}

impl LivingWorld {
    pub(in crate::game_server::bots) fn take_sighting(&mut self) -> Option<Sighting> {
        self.contests.sightings.pop_front()
    }

    pub(super) fn encounter_on_arrival(
        &self,
        w: &LoadedWorldData,
        cfg: &SimulationConfig,
        slot: usize,
        ground: Ground,
        now: i64,
    ) -> Option<Sighting> {
        let origin = &self.bots[slot];
        let opts = &cfg.bot_population;
        let hot = origin.phase == "hot";
        let wars = cfg.clan_wars.enabled;
        if opts.pvp_aggression <= 0.
            || (!hot
                && (!opts.cold_competition_actions_enabled || !opts.cold_competition_pvp_enabled))
            || (hot && (origin.clan_duty() || !self.bot_visibility.is_tracked(origin.id)))
        {
            return None;
        }
        let present = self.contests.standing.get(&ground)?;
        if present.len() < 2 {
            return None;
        }
        let arriving = self
            .side_at(slot)
            .into_iter()
            .filter(|&i| {
                let b = &self.bots[i];
                b.phase == origin.phase
                    && b.activity == "hunting"
                    && b.hp > 0.
                    && !b.dead
                    && b.errand.is_none()
                    && b.observing_raid.is_none()
                    && b.spot_id == origin.spot_id
            })
            .collect::<Vec<_>>();
        if arriving.first() != Some(&slot) || arriving.len() > 9 {
            return None;
        }
        let step = self.contest_step(origin) as f64;
        let mut standing = present
            .iter()
            .copied()
            .filter(|&i| {
                let b = &self.bots[i];
                if b.phase != origin.phase || arriving.contains(&i) {
                    return false;
                }
                if hot {
                    b.hp > 0.
                        && !b.dead
                        && b.activity == "hunting"
                        && !b.clan_duty()
                        && b.observing_raid.is_none()
                        && b.errand.is_none()
                        && self.bot_visibility.is_tracked(b.id)
                } else {
                    b.standing_at_contest(w, now)
                }
            })
            .collect::<Vec<_>>();
        if standing.is_empty()
            || !arriving.iter().chain(&standing).any(|&i| {
                let b = &self.bots[i];
                b.relations.is_some() || (wars && b.clan_id > 0)
            })
        {
            return None;
        }
        occupants(&mut standing, self, &origin.spot_id, origin.id, step);
        let row = |&i: &usize| {
            let b = &self.bots[i];
            let mutual = b.karma > 0
                && b.clan_id > 0
                && wars
                && self.clans.iter().any(|c| {
                    c.id == b.clan_id
                        && c.at_war_with
                            .iter()
                            .any(|&other| self.declared(other, b.clan_id))
                });
            state(b, mutual)
        };
        let a = arriving.iter().map(row).collect::<Vec<_>>();
        let b = standing.iter().map(row).collect::<Vec<_>>();
        let at = |arr: bool, i: usize| &self.bots[if arr { arriving[i] } else { standing[i] }];
        let (result, _, _) = contest::enemy_met_meet(
            &a,
            &b,
            &origin.spot_id,
            now as f64,
            step,
            opts.pvp_aggression,
            |x, y| wars && self.mutual(x as i64, y as i64),
            |a, x, b, y| {
                let own = at(a, x);
                let peer = at(b, y);
                let war = wars && self.mutual(own.clan_id, peer.clan_id);
                social::relation(own, peer, war, now)
            },
            |a, i| social::persona(at(a, i)),
            contest::tendency_roll,
        );
        let event = result?;
        if !hot && event.reason != "clan_war" && !opts.cold_competition_conflicts_enabled {
            return None;
        }
        let actor = at(event.holder_is_arriving, event.holder_idx).id;
        let peer = at(event.peer_is_arriving, event.peer_idx).id;
        Some(Sighting {
            actor,
            peer,
            reason: event.reason,
            roll: event.roll,
            at: now,
            key: contest::enemy_met_event_key(&origin.spot_id, actor as f64, peer as f64, step),
            stays: [self.spot_stay(actor)?, self.spot_stay(peer)?],
        })
    }
}

#[cfg(test)]
mod tests;
