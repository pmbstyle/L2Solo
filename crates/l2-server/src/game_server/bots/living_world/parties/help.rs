//! ClanPartyHelp. Observe only the requesting clan and try at most one
//! roster per pulse. A new attempt needs a change in readiness or membership.
use super::*;
use crate::game_server::bots::chatter::adventurer;
use l2_bot_party_core::party_rules::comp_shares_experience;
use std::collections::VecDeque;

const TTL: i64 = 600_000;
const CAP: usize = 64;
const MAX_TRIES: u8 = 16;

#[derive(Default)]
pub(in crate::game_server::bots) struct Requests(VecDeque<Plea>);

struct Plea {
    clan: i64,
    who: i64,
    until: i64,
    tries: u8,
    last: Option<u64>,
}

impl Requests {
    pub(in crate::game_server::bots) fn request(&mut self, clan: i64, who: i64, now: i64) {
        if self.0.len() < CAP && !self.0.iter().any(|p| p.who == who) {
            self.0.push_back(Plea {
                clan,
                who,
                until: now.saturating_add(TTL),
                tries: 0,
                last: None,
            });
        }
    }

    pub(in crate::game_server::bots) fn process(
        &mut self,
        l: &mut LivingWorld,
        listeners: &HashSet<i64>,
        online: &HashMap<i64, u64>,
        size: u8,
        now: i64,
        simulation: i64,
    ) -> Option<(i64, i64)> {
        self.0.retain(|p| {
            p.until > now
                && listeners.contains(&p.clan)
                && l.by_id
                    .get(&p.who)
                    .is_some_and(|&i| l.bots[i].clan_id == p.clan)
        });
        let mut p = self.0.pop_front()?;
        let index = l.by_id[&p.who];
        let applicant = &l.bots[index];
        if applicant.party_id.is_some() && !applicant.clan_duty() {
            return None;
        }
        if !l.free_for_help(applicant, p.clan, online, simulation) {
            p.last = None;
            self.0.push_back(p);
            return None;
        }

        let mut signature = hash64(p.who as u64);
        let mut groups = Vec::new();
        let mut solo = Vec::new();
        for &id in l.chatter.members(p.clan) {
            let Some(&i) = l.by_id.get(&id) else {
                continue;
            };
            let b = &l.bots[i];
            if !l.free_for_help(b, p.clan, online, simulation) {
                continue;
            }
            signature = hash64(
                signature
                    ^ (id as u64).rotate_left(21)
                    ^ (b.level as u64).rotate_left(12)
                    ^ (b.mob_id as u64).rotate_left(37)
                    ^ l.party_slots.get(&id).map_or(0, |slot| *slot as u64 + 1),
            );
            if id == p.who {
                continue;
            }
            if let Some(g) = l.hunting_party(id) {
                if g.first() == Some(&id)
                    && g.len() < usize::from(size)
                    && groups.len() < 8
                    && g.iter()
                        .all(|m| l.by_id.get(m).is_some_and(|&j| l.bots[j].clan_id == p.clan))
                {
                    groups.push(l.party_slots[&id]);
                }
            } else if b.party_id.is_none() {
                solo.push((b.level.abs_diff(applicant.level), id));
            }
        }
        if p.last == Some(signature) {
            self.0.push_back(p);
            return None;
        }
        p.tries += 1;
        p.last = Some(signature);
        for slot in groups {
            let group = &l.parties[slot];
            let helper = group.members[0];
            if group.members.iter().any(|m| {
                let b = &l.bots[l.by_id[m]];
                b.party_id.as_ref() != Some(&group.id)
                    || !l.free_for_help(b, p.clan, online, simulation)
            }) {
                continue;
            }
            let destination = &l.bots[l.by_id[&helper]];
            if !l.help_compatible(&group.members, applicant, &destination.spot_id) {
                continue;
            }
            let roster = group.members.clone();
            let number = roster.len();
            let key = group.id.clone();
            let spot = destination.spot_id.clone();
            l.parties[slot].members.push(p.who);
            l.assign_helper(slot, &key, number, p.who, &spot, simulation);
            for id in roster {
                l.link_snapshot(id);
            }
            return Some((helper, p.who));
        }
        solo.sort_unstable();
        for (_, helper) in solo {
            let b = &l.bots[l.by_id[&helper]];
            let Some(spot) = [&b.spot_id, &applicant.spot_id]
                .into_iter()
                .find(|s| l.help_compatible(&[helper], applicant, s))
            else {
                continue;
            };
            let spot = spot.clone();
            l.party_seq = l.party_seq.wrapping_add(1);
            let id = format!("native_party_{}", l.party_seq);
            let slot = l.parties.len();
            l.assign_helper(slot, &id, 0, helper, &spot, simulation);
            l.assign_helper(slot, &id, 1, p.who, &spot, simulation);
            l.parties.push(SimParty {
                id,
                members: vec![helper, p.who],
            });
            return Some((helper, p.who));
        }
        if p.tries < MAX_TRIES {
            self.0.push_back(p);
        }
        None
    }
}

impl LivingWorld {
    fn free_for_help(&self, b: &BotState, clan: i64, online: &HashMap<i64, u64>, now: i64) -> bool {
        b.clan_id == clan
            && adventurer(b)
            && !online.contains_key(&b.id)
            && !b.dead
            && b.hp > 0.
            && b.phase == "cold"
            && b.activity == "hunting"
            && b.errand.is_none()
            && !b.clan_duty()
            && !b.war_patrol()
            && b.karma == 0
            && b.observing_raid.is_none()
            && b.afk_shop.is_none()
            && b.merchant_title.is_none()
            && !self.services.booked(b.id)
            && !is_seated_bot(b)
            && !self.bot_visibility.is_tracked(b.id)
            && !self.bot_visibility.is_retaliating(b.id)
            && b.kill_progress <= 0.
            && !b.hunt.as_ref().is_some_and(|h| h.engaged())
            && !b
                .extra_stats
                .get("nativeConflictUntil")
                .and_then(Value::as_i64)
                .is_some_and(|v| v > now)
    }

    // With one recruit the JS role/affinity ordering has no tie to break.
    // Keep the leader range, C4 share gate and real spot eligibility.
    fn help_compatible(&self, existing: &[i64], b: &BotState, key: &str) -> bool {
        let Some(spot) = self.hunt_index.saved(&self.spots, key) else {
            return false;
        };
        let leader = &self.bots[self.by_id[&existing[0]]];
        let mut levels = [0.; BACKGROUND_PARTY_LIMIT];
        if existing.len() >= levels.len() {
            return false;
        }
        for (j, id) in existing.iter().chain([&b.id]).enumerate() {
            let peer = &self.bots[self.by_id[id]];
            if peer.level.abs_diff(leader.level) > DEFAULT_LEVEL_RANGE as u32
                || (f64::from(peer.level) - spot.npc_level).abs() > 4.
            {
                return false;
            }
            levels[j] = f64::from(peer.level);
        }
        comp_shares_experience(&levels[..=existing.len()])
    }

    fn assign_helper(
        &mut self,
        slot: usize,
        party: &str,
        rank: usize,
        id: i64,
        key: &str,
        now: i64,
    ) {
        let b = &mut self.bots[self.by_id[&id]];
        b.party_id = Some(party.to_owned());
        b.extra_stats.insert("nativeClanHelpParty".into(), Value::from(party));
        b.extra_stats.insert(ORDER.into(), Value::from(rank));
        self.party_slots.insert(id, slot);
        if b.spot_id != key
            && let Some(spot) = self.hunt_index.saved(&self.spots, key)
        {
            economy::travel_to_field(b, spot, now);
        }
        self.link_snapshot(id);
    }
}
