//! Incoming open-world attacks. Capture the nearby defenders before a
//! lethal hit removes its victim from the party. The siege and arena target
//! selectors remain independent of this record.
use super::*;
use l2_bot_party_core::pvp_threats::{Candidate, DEFENSE_RADIUS, Focus, History, MEMORY_MS};
use l2_hot_world_core::EntitySnapshot;

pub(in crate::game_server::bots::bot_visibility) mod control;
pub(in crate::game_server::bots) mod encounter;
pub(in crate::game_server) mod power;
pub(in crate::game_server) mod provocation;

#[derive(Default)]
pub(super) struct Defense {
    members: HashMap<i64, History>,
    challenges: provocation::Challenges,
    plans: HashMap<i64, encounter::Plan>,
    focus: HashMap<i64, Focus>,
    claims: HashMap<i64, Vec<control::Claim>>,
    next_prune: u64,
}
impl Defense {
    fn opponents<'a>(
        &'a self,
        id: i64,
        h: &'a History,
        now: u64,
    ) -> impl Iterator<Item = i64> + 'a {
        h.active(now).map(|e| e.attacker).chain(
            self.challenges
                .target(id, now)
                .filter(|&to| !h.contains(to, now)),
        )
    }

    pub(super) fn forget(&mut self, id: i64) {
        self.challenges.forget(id);
        self.members.remove(&id);
        self.plans.remove(&id);
        if self.members.is_empty() {
            self.focus.clear();
            self.claims.clear();
        }
    }
    pub(super) fn renew(&mut self, id: i64, target: i64, now: u64) {
        if let Some(memory) = self.members.get_mut(&id) {
            memory.renew(target, now)
        }
    }
}

fn position(s: &WorldState, id: i64) -> Option<EntitySnapshot> {
    s.hot_world.get_entity(u32::try_from(id).ok()?)
}
fn alive(a: &EntitySnapshot) -> bool {
    a.hp > 0. && a.flags & FLAG_ALIVE != 0
}
fn near(a: &EntitySnapshot, b: &EntitySnapshot) -> bool {
    let dx = f64::from(a.x - b.x);
    let dy = f64::from(a.y - b.y);
    let dz = f64::from(a.z - b.z);
    dx * dx + dy * dy + dz * dz <= DEFENSE_RADIUS * DEFENSE_RADIUS
}
fn safe(w: Option<&LoadedWorldData>, a: &EntitySnapshot) -> bool {
    w.is_some_and(|w| {
        w.zones
            .is_in_peace_zone(a.x.into(), a.y.into(), Some(a.z.round() as i32))
    })
}
fn player(s: &WorldState, id: i64) -> Option<&ConnSession> {
    let c = s.sessions.get(s.char_to_conn.get(&id)?)?;
    (c.phase == ConnPhase::InWorld && c.actor.as_ref()?.char_id == id).then_some(c)
}
fn bot(s: &WorldState, id: i64) -> Option<&BotState> {
    let l = &s.sim.living;
    l.bots.get(*l.by_id.get(&id)?)
}
fn clan(s: &WorldState, id: i64) -> i64 {
    player(s, id)
        .and_then(|c| c.actor.as_ref())
        .map(|a| a.clan_id)
        .or_else(|| bot(s, id).map(|b| b.clan_id))
        .unwrap_or_default()
}
fn roster(s: &WorldState, id: i64) -> (i64, Vec<i64>) {
    let parties = &s.sim.parties;
    if let Some((pid, g)) = parties.group_for_char(id) {
        let main = parties.command_main(pid);
        let owner = parties
            .roster_leader(main)
            .unwrap_or_else(|| g.roster.leader());
        return (
            owner,
            parties
                .command_rosters(main)
                .flat_map(|(_, members)| members.iter().copied())
                .collect(),
        );
    }
    if let Some(group) = s.sim.living.hunting_party(id) {
        return (group.first().copied().unwrap_or(id), group.to_vec());
    }
    (id, vec![id])
}
fn ally(s: &WorldState, id: i64, owner: i64, party: &[i64], attacker: i64) -> bool {
    if party.contains(&attacker) || pvp::actors_in_same_command_channel(s, id, attacker) {
        return true;
    }
    let a = clan(s, attacker);
    a > 0 && (clan(s, id) == a || clan(s, owner) == a)
}

pub(in crate::game_server) fn hit(
    w: Option<&LoadedWorldData>,
    s: &mut WorldState,
    victim: i64,
    attacker: i64,
    now: u64,
) -> bool {
    let v = &s.sim.living.bot_visibility;
    if v.tracked.is_empty()
        || victim == attacker
        || player(s, attacker).is_none()
        || !pvp::open_world_incident(s, attacker as u32, victim as u32)
    {
        return false;
    }
    let Some((target, source)) = position(s, victim).zip(position(s, attacker)) else {
        return false;
    };
    if !alive(&source) || safe(w, &source) || safe(w, &target) {
        return false;
    }
    let (owner, party) = roster(s, victim);
    if ally(s, victim, owner, &party, attacker) {
        return false;
    }
    if s.sim.config.bot_population.knowledge_errors_enabled {
        s.sim.living.study_player(victim, attacker, now as i64);
    }
    for &id in &party {
        let Some(b) = bot(s, id) else { continue };
        if b.dead
            || b.afk_shop.is_some()
            || b.merchant_title.is_some()
            || bot_store_state(b).is_some()
            || !s.sim.living.bot_visibility.is_tracked(id)
            || (id != victim
                && (b.activity == "siege" || clan(s, id) > 0 && clan(s, id) == clan(s, attacker)))
            || !position(s, id).is_some_and(|a| alive(&a) && near(&a, &target) && !safe(w, &a))
        {
            continue;
        }
        let v = &mut s.sim.living.bot_visibility;
        if v.retaliation.get(&id).is_some_and(|r| r.siege) {
            continue;
        }
        v.defense.challenges.attacked(id);
        let wake = v
            .defense
            .members
            .entry(id)
            .or_default()
            .record(attacker, victim, now);
        let r = v.retaliation.entry(id).or_insert_with(|| BotRetaliation {
            siege: false,
            attacker_char_id: attacker,
            next_action_ms: now.saturating_add(BOT_RETALIATE_DELAY_MS),
            expires_at_ms: now.saturating_add(MEMORY_MS),
            pending: None,
        });
        // Record the most recent direct aggressor independently of the
        // locked cast. The next decision will rank all remaining threats.
        if victim == id {
            r.attacker_char_id = attacker;
        }
        // A fresh hit cannot bypass a committed attack's recovery.
        r.expires_at_ms = r.expires_at_ms.max(now.saturating_add(MEMORY_MS));
        if wake && let Some(p) = v.pve.get_mut(&id) {
            p.wake_for_defence();
        }
    }
    true
}

fn protected_key(s: &str) -> bool {
    matches!(s, "sleep" | "fear")
}
fn casting(w: &LoadedWorldData, id: u32, level: i32) -> bool {
    if let Some(sem) = w.attack_effects.get(id, level)
        && sem.effect.as_deref().is_some_and(protected_key)
    {
        return true;
    }
    let Some(def) = w.skill_def(id) else {
        return false;
    };
    let Some(lv) = def.resolve_level_def(level) else {
        return false;
    };
    resolve_rule(
        id as i32,
        lv.level,
        &def.name,
        lv.power,
        def.buff.into(),
        def.spell,
        def.distance.into(),
    )
    .effect
    .as_deref()
    .is_some_and(protected_key)
}
fn protected(
    w: Option<&LoadedWorldData>,
    s: &WorldState,
    party: &[i64],
    id: i64,
    except: i64,
    wall: u64,
    now: u64,
) -> bool {
    if player(s, id).is_some_and(|c| {
        c.effects.iter().any(|e| {
            (protected_key(&e.key) || protected_key(&e.category))
                && e.expires_at_ms.is_none_or(|until| until > wall)
        })
    }) {
        return true;
    }
    let Some(w) = w else { return false };
    party.iter().any(|&who| {
        if who == except {
            return false;
        }
        if let Some(c) = player(s, who).and_then(|p| p.combat.active_cast.as_ref()) {
            return !c.landed
                && c.land_at_ms > wall
                && i64::from(c.target_id) == id
                && casting(w, c.skill_id, c.skill_level);
        }
        s.sim
            .living
            .bot_visibility
            .retaliation
            .get(&who)
            .and_then(|p| p.pending.as_ref())
            .is_some_and(|p| {
                p.land_at_ms > now
                    && i64::from(p.target_id) == id
                    && casting(w, p.skill.skill_id, p.skill.level)
            })
    })
}

fn endangered(s: &WorldState, party: &[i64], center: &EntitySnapshot, enemy: &ConnSession) -> bool {
    let Some(id) = enemy.target_id.map(i64::from) else {
        return false;
    };
    if !party.contains(&id) {
        return false;
    }
    let Some(a) = position(s, id) else {
        return false;
    };
    if !alive(&a) || !near(&a, center) || a.hp >= a.max_hp.max(1.) * 0.5 {
        return false;
    }
    if let Some(b) = bot(s, id) {
        return matches!(b.role.as_str(), "buffer" | "healer");
    }
    player(s, id)
        .and_then(|p| p.actor.as_ref())
        .is_some_and(|p| {
            matches!(
                l2_bot_ops_core::bot_roles::infer_role(&power::role(p)),
                "buffer" | "healer"
            )
        })
}

fn valid(
    w: Option<&LoadedWorldData>,
    s: &WorldState,
    from: i64,
    owner: i64,
    party: &[i64],
    center: &EntitySnapshot,
    to: i64,
    authorized: Option<i64>,
) -> bool {
    let Some(a) = position(s, to) else {
        return false;
    };
    alive(&a)
        && !safe(w, &a)
        && !ally(s, from, owner, party, to)
        && pvp::open_world_incident(s, from as u32, to as u32)
        && player(s, to).is_some_and(|p| {
            // Hitting a red name does not flag the player. A chaotic
            // defender may answer a recent aggressor in its own radius,
            // but that exception never transfers to clean party members.
            p.known_bots.contains(&from)
                && !toggle_skills::is_fake_dead(p)
                && (authorized == Some(to)
                    || pvp::session_pvp_flag_wire(p, s.now_ms()) > 0
                    || p.actor.as_ref().is_some_and(|a| a.karma > 0)
                    || bot(s, from).is_some_and(|b| b.karma > 0) && near(center, &a))
        })
        && (near(center, &a)
            || party.iter().any(|&id| {
                position(s, id).is_some_and(|b| alive(&b) && near(&b, center) && near(&b, &a))
            }))
}

/// Return true if the original target is still a legal recipient of a
/// pending hit. An ally joining a party or landing sleep can cancel a
/// release, never redirect one to the newly preferred opponent.
pub(super) fn can_release(
    w: Option<&LoadedWorldData>,
    s: &WorldState,
    id: i64,
    to: i64,
    now: u64,
    wall: u64,
) -> bool {
    let Some(book) = s.sim.living.bot_visibility.defense.members.get(&id) else {
        return true;
    };
    let Some(center) = position(s, id) else {
        return false;
    };
    let (owner, party) = roster(s, id);
    // A paid cast can outlast the 15 s decision memory (e.g. armor
    // penalties). Its immutable target is evidence for this release
    // only. The next decision still needs a recent incident.
    let locked = s
        .sim
        .living
        .bot_visibility
        .retaliation
        .get(&id)
        .and_then(|r| r.pending.as_ref())
        .is_some_and(|p| p.attacker_char_id == to && i64::from(p.target_id) == to);
    let authorized = provocation::allowed(w, s, id, now);
    if s.sim
        .living
        .bot_visibility
        .defense
        .challenges
        .granted(id, to)
        && authorized != Some(to)
    {
        return false;
    }
    (book.contains(to, now) || locked || authorized == Some(to))
        && valid(w, s, id, owner, &party, &center, to, authorized)
        && !s
            .sim
            .living
            .bot_visibility
            .defense
            .claims
            .get(&owner)
            .is_some_and(|claims| claims.iter().any(|c| c.protects(to, Some(id), now)))
        && !protected(w, s, &party, to, id, wall, now)
}

// Class tactics distinguish one opponent from several. History and
// challenge grants have been pruned by select immediately before this call.
pub(in crate::game_server::bots) fn pressure(s:&WorldState, id:i64, now:u64) -> u32 {
    let defense=&s.sim.living.bot_visibility.defense;
    defense.members.get(&id).map_or(0, |h|defense.opponents(id,h,now).take(2).count() as u32)
}

pub(super) fn select(
    w: Option<&LoadedWorldData>,
    s: &mut WorldState,
    id: i64,
    now: u64,
    wall: u64,
    previous: i64,
) -> Option<i64> {
    let Some(mut history) = s.sim.living.bot_visibility.defense.members.remove(&id) else {
        return Some(previous);
    };
    let Some(center) = position(s, id) else {
        drop_retaliation(s, id);
        return None;
    };
    let (owner, party) = roster(s, id);
    let grant = provocation::allowed(w, s, id, now)
        .filter(|&to| valid(w, s, id, owner, &party, &center, to, Some(to)));
    if grant.is_none() {
        s.sim.living.bot_visibility.defense.challenges.forget(id);
    }
    history.retain(now, |a| valid(w, s, id, owner, &party, &center, a, grant));
    if grant.is_none() && history.active(now).next().is_none() || safe(w, &center) {
        drop_retaliation(s, id);
        return None;
    }
    let opponents = || {
        s.sim
            .living
            .bot_visibility
            .defense
            .opponents(id, &history, now)
    };
    let multiple = opponents().nth(1).is_some();
    let candidates = opponents().filter_map(|target_id| {
        let target = player(s, target_id)?;
        let protected = protected(w, s, &party, target_id, id, wall, now)
            || s.sim
                .living
                .bot_visibility
                .defense
                .claims
                .get(&owner)
                .is_some_and(|claims| claims.iter().any(|c| c.protects(target_id, None, now)));
        let power = if multiple && !protected {
            power::value(w, s, target.actor.as_ref()?, &position(s, target_id)?)
        } else {
            0.
        };
        Some(Candidate {
            id: target_id,
            power,
            protected,
            threatens_support: multiple && endangered(s, &party, &center, target),
        })
    });
    let mut focus = s
        .sim
        .living
        .bot_visibility
        .defense
        .focus
        .get(&owner)
        .copied()
        .unwrap_or_default();
    let selected = focus.choose(candidates, now);
    let v = &mut s.sim.living.bot_visibility;
    if v.defense.next_prune <= now {
        v.defense.focus.retain(|_, f| !f.expired(now));
        v.defense.claims.retain(|_, claims| {
            claims.retain(|c| c.live(now));
            !claims.is_empty()
        });
        v.defense.next_prune = now.saturating_add(2000);
    }
    v.defense.focus.insert(owner, focus);
    v.defense.members.insert(id, history);
    let r = v.retaliation.get_mut(&id)?;
    if let Some(to) = selected {
        r.attacker_char_id = to;
    } else {
        r.next_action_ms = now.saturating_add(BOT_RETALIATE_RECHECK_MS);
    }
    selected
}

#[cfg(test)]
mod tests;
