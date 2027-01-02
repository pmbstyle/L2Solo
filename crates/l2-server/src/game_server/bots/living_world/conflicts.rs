//! One arrival changes the local competition for a species. The activation
//! pass maintains occupancy. Only a bounded set of rivals at that destination
//! needs gear, relationship or persona evaluation.
use super::*;
use crate::game_server::bots::bot_visibility;
use crate::game_server::{ConnSession, OutboundCmd};
use l2_bot_party_core::party_loot_pvp as rules;
use l2_bot_travel_core::spot_contest as contest;
use serde::{Deserialize, Serialize};

mod battle;
mod arrival;
mod chase;
mod commands;
mod social;
pub(super) use social::persona as traits_for;
mod reputation;
pub(super) use reputation::Holds;
use battle::Encounter;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
struct Ground(usize, u32);

#[derive(Clone, Copy, Default)]
struct Position {
    spot: Option<Ground>,
    anchor: (i32, i32, i32),
    since: i64,
    stay: u32,
}

#[derive(Default)]
pub(super) struct Index {
    pub(super) holds: Holds,
    at: Vec<Position>,
    standing: HashMap<Ground, Vec<usize>>,
    queue: VecDeque<(usize, Ground, i64)>,
    bouts: Vec<Encounter>,
    sightings: VecDeque<arrival::Sighting>,
    routes: HashMap<i64, chase::Chase>,
    next: i64,
    ready: bool,
    packets: Vec<(i64, Vec<u8>)>,
    notice: Vec<commands::Lost>,
}

impl Index {
    pub(super) fn track(
        &mut self,
        slot: usize,
        b: &BotState,
        map: &HuntingSpots,
        spots: &[BotSpot],
        now: i64,
    ) {
        if slot >= self.at.len() {
            self.at.resize(slot + 1, Position::default());
        }
        let loc = &mut self.at[slot];
        let wants = !b.dead
            && b.activity == "hunting"
            && b.mob_id != 0
            && b.observing_raid.is_none()
            && b.errand.is_none()
            && !is_seated_bot(b);
        let anchor = (b.spot_x, b.spot_y, b.spot_z);
        if let Some(key) = loc.spot {
            if wants && loc.anchor == anchor && key.1 == b.mob_id {
                return;
            }
            if let Some(v) = self.standing.get_mut(&key) {
                v.retain(|&i| i != slot);
            }
            loc.spot = None;
        }
        if !wants {
            return;
        }
        let Some(s) = map.saved(spots, &b.spot_id) else {
            return;
        };
        if s.habitat.field == 0 || s.npc_id != b.mob_id {
            return;
        }
        let key = Ground(s.habitat.field, b.mob_id);
        *loc = Position {
            spot: Some(key),
            anchor,
            since: now,
            stay: loc.stay.saturating_add(1),
        };
        let here = self.standing.entry(key).or_default();
        if self.ready && self.queue.len() < 256 && (!here.is_empty() || self.holds.tracking(key.0)) {
            self.queue.push_back((slot, key, now));
        }
        here.push(slot);
    }
}

impl BotState {
    pub(in crate::game_server) fn flag_until(&self) -> i64 {
        self.flag_until_ms
    }
    pub(in crate::game_server) fn flag_for_attack(&mut self, until: i64) {
        self.flag_until_ms = self.flag_until_ms.max(until);
    }
    pub(super) fn flag_expired(&mut self, now: i64) -> bool {
        if self.flag_until_ms > 0 && now >= self.flag_until_ms {
            self.flag_until_ms = 0;
            return true;
        }
        false
    }
    pub(in crate::game_server::bots) fn carry_cp(&self, limit: f64, now: i64) -> f64 {
        let Some(cp) = self.extra_stats.get("nativeCp").and_then(Value::as_f64) else {
            return limit;
        };
        let at = self
            .extra_stats
            .get("nativeCpAt")
            .and_then(Value::as_i64)
            .unwrap_or(now);
        let regen = if self.activity == "pvp" {
            0.
        } else {
            self.profile.as_ref().map_or(0., |p| p.cp_regen) * now.saturating_sub(at).max(0) as f64
                / 1000.
        };
        (cp + regen).clamp(0., limit.max(0.))
    }
    pub(in crate::game_server::bots) fn set_cp(&mut self, cp: f64, at: i64) {
        self.extra_stats
            .insert("nativeCp".into(), json!(cp.max(0.)));
        self.extra_stats.insert("nativeCpAt".into(), json!(at));
    }
    pub(super) fn tally(&self) -> [i32; 2] {
        let value = self.extra_stats.get("nativeTally").and_then(Value::as_array);
        let read = |index:usize, key:&str| {
            value.and_then(|v|v.get(index))
                .or_else(||self.extra_stats.get(key))
                .and_then(Value::as_i64).unwrap_or_default().clamp(0,i32::MAX as i64) as i32
        };
        [read(0,"pvp"), read(1,"pk")]
    }
    pub(in crate::game_server) fn credit_pvp(
        &mut self,
        level: i32,
        karma: i32,
        flagged: bool,
        war: bool,
    ) -> bool {
        use l2_c4_rules_core::pvp::{KillOutcome, kill_outcome, tally_after_kill};
        let outcome = kill_outcome(self.karma, karma, flagged, war, true);
        let [pvp, pk] = self.tally();
        let next = tally_after_kill(pvp, pk, self.karma, self.level, outcome, level);
        if (self.karma>0)!=(next.karma>0) {
            self.post(situations::Event::Karma);
        }
        self.karma = next.karma;
        self.extra_stats
            .insert("nativeTally".into(), json!([next.pvp, next.pk]));
        outcome == KillOutcome::Pk
    }
    fn available_for_contest(&self, world: &LoadedWorldData, now: i64) -> bool {
        self.phase == "cold" && self.standing_at_contest(world, now)
    }
    fn standing_at_contest(&self, world: &LoadedWorldData, now: i64) -> bool {
        self.activity == "hunting"
            && !self.dead
            && self.hp > 0.
            && self.profile.is_some()
            && !is_seated_bot(self)
            && self.observing_raid.is_none()
            && self.merchant_title.is_none()
            && self.errand.is_none()
            && self.kill_progress <= 0.
            && !self.hunt.as_ref().is_some_and(|m| m.engaged())
            && !self
                .extra_stats
                .get("nativeConflictUntil")
                .and_then(Value::as_i64)
                .is_some_and(|v| v > now)
            && !world
                .zones
                .is_in_peace_zone(self.loc_x as f64, self.loc_y as f64, Some(self.loc_z))
    }
}

impl LivingWorld {
    pub(in crate::game_server::bots) fn spot_stay(&self, id: i64) -> Option<u32> {
        self.by_id
            .get(&id)
            .map(|&i| self.contests.at.get(i).map_or(0, |p| p.stay))
    }
    pub(in crate::game_server::bots) fn publish_contests(
        &mut self,
        sessions: &mut HashMap<u64, ConnSession>,
        online: &HashMap<i64,u64>,
        russian: bool,
        out: &mut Vec<OutboundCmd>,
    ) {
        self.notify_lost(sessions, online, russian, out);
        for (id, packet) in self.contests.packets.drain(..) {
            bot_visibility::broadcast_bot_packet(sessions, id, &packet, out)
        }
    }

    pub(super) fn tick_contests(&mut self, w: &LoadedWorldData, cfg: &SimulationConfig, now: i64) {
        self.contests.ready = true;
        self.advance_bouts(w, cfg, now);
        if now < self.contests.next {
            return;
        }
        self.contests.next = now.saturating_add(contest::STEP_MS as i64);
        let mut checked = 0;
        let mut starts = 0;
        for _ in 0..64 {
            if checked >= contest::COMPETITION_MAX_ATTEMPTS
                || starts >= contest::COMPETITION_MAX_APPLIED
            {
                break;
            }
            let Some((slot, key, since)) = self.contests.queue.pop_front() else {
                break;
            };
            if now.saturating_sub(since) > contest::EVENT_TTL_MS as i64
                || self
                    .contests
                    .at
                    .get(slot)
                    .is_none_or(|s| s.spot != Some(key) || s.since != since)
            {
                continue;
            }
            let b = &self.bots[slot];
            let hot=b.phase=="hot";
            if !hot && !b.available_for_contest(w, now) {
                continue;
            }
            let id = b.id;
            if self
                .hunting_party(id)
                .is_some_and(|p| p.first() != Some(&id))
            {
                continue;
            }
            if let Some(sighting)=self.encounter_on_arrival(w,cfg,slot,key,now) {
                self.trace.record(0, "raise", || json!({
                    "name": situations::Event::EnemyMet.name(), "spot": b.spot_id,
                    "reason": sighting.reason, "actor": sighting.actor, "peer": sighting.peer
                }));
                checked+=1;
                if hot {
                    if self.contests.sightings.len()<32 {
                        self.contests.sightings.push_back(sighting);
                        self.work.rival_sightings+=1;
                        starts+=1;
                    }
                } else {
                    let actor=self.by_id[&sighting.actor];
                    let target=self.by_id[&sighting.peer];
                    let war=self.mutual(self.bots[actor].clan_id,self.bots[target].clan_id)
                        && cfg.clan_wars.enabled;
                    if self.begin_bout(w,actor,target,war,true,now) { starts+=1; }
                }
                continue;
            }
            if hot { checked+=1; continue; }
            self.work.spot_arrivals += 1;
            let Some(spot) = self.hunt_index.saved(&self.spots, &b.spot_id) else {
                continue;
            };
            let h = &spot.habitat;
            let Some(standing) = self.contests.standing.get(&key) else {
                continue;
            };
            let pressure = contest::target_pressure_from_share(
                h.species as f64,
                h.density as f64,
                h.room as f64,
                standing.len() as f64,
                0.,
            );
            self.contests.holds.clear_arrival(h.field, pressure.pressure, &mut self.work);
            if pressure.pressure <= 1. {
                continue;
            }
            let mut peers = Vec::new();
            for &i in standing.iter().take(contest::ENEMY_MET_MAX_STANDING) {
                if i == slot {
                    continue;
                }
                let other = &self.bots[i];
                if self.same_hunt(id, other.id)
                    || self
                        .hunting_party(other.id)
                        .is_some_and(|p| p.first() != Some(&other.id))
                {
                    continue;
                }
                if !other.standing_at_contest(w, now) {
                    continue;
                }
                peers.push(i);
            }
            if peers.is_empty() {
                continue;
            }
            checked += 1;
            if self.meet(w, slot, &peers, h.clone(), now, cfg) {
                starts += 1
            }
        }
    }

    fn side_at(&self, slot: usize) -> Vec<usize> {
        let b = &self.bots[slot];
        self.hunting_party(b.id)
            .map(|ids| {
                ids.iter()
                    .filter_map(|id| self.by_id.get(id).copied())
                    .collect()
            })
            .unwrap_or_else(|| vec![slot])
    }

    pub(super) fn mutual(&self, a: i64, b: i64) -> bool {
        self.declared(a,b) && self.declared(b,a)
    }

    fn refuse_conflict(&mut self, why: &str) -> bool {
        *self.work.spot_refusals.entry(why.to_owned()).or_default() += 1;
        false
    }

    fn yield_ground(&mut self, w: &LoadedWorldData, slot: usize, by: usize, now: i64) {
        let b = &self.bots[slot];
        let pushed = by != slot;
        if b.phase != "cold" || b.activity != "hunting" || b.dead || b.clan_duty()
            || b.errand.is_some() || b.observing_raid.is_some()
            || pushed && (b.party_id.is_some() || b.mob_id != self.bots[by].mob_id)
        {
            self.work.spot_exit_stale += 1;
            return;
        }
        let previous = b.spot_id.clone();
        let ready = self.side_at(slot).iter().all(|&i| {
            let member = &self.bots[i];
            member.spot_id == previous && !member.clan_duty() && member.available_for_contest(w, now)
        });
        if pushed {
            self.lost_command(slot, by, now);
        }
        self.contest_lost(slot);
        self.bots[slot].signal(&mut self.trace, situations::Event::ContestLost, now);
        if ready {
            self.relocate_hunters(&[(slot,true)], now);
        }
        let after = &self.bots[slot];
        if after.activity == "traveling" && after.spot_id != previous && after.errand.is_some() {
            self.work.spot_exits += 1;
        } else {
            self.work.spot_exit_waits += 1;
        }
    }

    fn meet(
        &mut self,
        w: &LoadedWorldData,
        slot: usize,
        peers: &[usize],
        h: Habitat,
        now: i64,
        cfg: &SimulationConfig,
    ) -> bool {
        let arriving = &self.bots[slot];
        let opts = &cfg.bot_population;
        let aggression = opts.pvp_aggression;
        let conflicts = opts.cold_competition_actions_enabled && opts.cold_competition_conflicts_enabled;
        let pvp = conflicts && opts.cold_competition_pvp_enabled;
        // A party on a clan material order accepts competition at its
        // specific objective. A ground dispute must never reroute its order.
        if arriving.clan_duty() {
            self.work.spot_objectives += 1;
            return false;
        }
        let origin = self.unit(w, slot, now);
        let standing = peers
            .iter()
            .map(|&i| self.unit(w, i, now))
            .collect::<Vec<_>>();
        let unit = |i: isize| {
            if i < 0 {
                &origin
            } else {
                &standing[i as usize]
            }
        };
        let result = contest::run_spot_contest(
            &arriving.spot_id,
            arriving.mob_id.into(),
            0.,
            now as f64,
            self.contest_step(arriving) as f64,
            pvp,
            aggression,
            h.species as f64,
            h.density as f64,
            Some(h.room as f64),
            &origin,
            &standing,
            |x, y| Some(self.feelings(x as i64, y as i64, now)),
            |i| social::persona(&self.bots[self.by_id[&(unit(i).id as i64)]]),
            |i| contest::compute_state_side(&unit(i).members, now as f64),
            |i| self.people_error(&self.bots[self.by_id[&(unit(i).id as i64)]], opts.knowledge_errors_enabled),
            contest::tendency_roll,
        );
        self.contests.holds.observe(h.field, result.pressure,
            standing.iter().chain((result.action == "stay").then_some(&origin)), &mut self.work);
        if result.action == "coexist" {
            return false;
        }
        self.work.spot_contests += 1;
        self.trace.record(0, "raise", || json!({
            "name": situations::Event::Contested.name(), "spot": arriving.spot_id,
            "reason": result.action
        }));
        let mut leaving = Vec::new();
        if result.action == "avoid" {
            self.work.spot_avoidances += 1;
            leaving.push(slot);
        }
        for id in result.displaced.into_iter().flatten() {
            if let Some(&i) = self.by_id.get(&(id as i64)) {
                self.work.spot_displacements += 1;
                leaving.push(i);
            }
        }
        // One verdict per principal. An active attack cannot be taken back.
        // The mark survives on the roster owner until a new pull can move it.
        for &i in &leaving {
            self.yield_ground(w, i, slot, now);
        }
        if let Some(event) = result.event.filter(|_| conflicts) {
            let a = event.actor.id as i64;
            let b = event.peer.id as i64;
            let (first, second) = (self.by_id[&a], self.by_id[&b]);
            self.bots[first].remember(b, Interaction::MobContested, false, now);
            self.link_snapshot(a);
            self.field_report(a, b, "mob_contested", "aggression", now,
                hash64(a as u64 ^ (b as u64).rotate_left(32) ^ now as u64));
            self.work.spot_disputes += 1;
            if event.pvp_intent && pvp && aggression > 0. {
                return self.begin_bout(w, first, second, false, false, now);
            }
        } else if leaving.is_empty() {
            self.work.spot_shared += 1
        }
        false
    }
}
