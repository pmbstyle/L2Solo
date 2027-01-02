//! Out-of-combat resurrection for autonomous parties. No scroll fallback.
//! A standing ally rejoins the next job and cannot receive retroactive loot.
use super::*;
use crate::game_server::bots::revival;
use l2_bot_party_core::support_revival::party_revival_within_approach;

#[derive(Clone, Debug, Serialize, Deserialize)]
pub(super) struct Pending {
    target: i64,
    sequence: u64,
    level: i32,
    release: u64,
}

fn reachable(a: &BotState, b: &BotState) -> bool {
    a.spot_id == b.spot_id
        && party_revival_within_approach(
            a.loc_x as f64,
            a.loc_y as f64,
            a.loc_z as f64,
            b.loc_x as f64,
            b.loc_y as f64,
            b.loc_z as f64,
        )
}

impl Job {
    pub(in crate::game_server::bots::living_world) fn rescue(
        &self,
        living: &mut LivingWorld,
        world: &LoadedWorldData,
        now: i64,
        cap: u32,
    ) -> bool {
        let slots = self.slots();
        let first = &living.bots[slots[0]];
        if first.party_id.is_none() && first.hunt.as_ref().is_none_or(|m| m.rescue.is_none()) {
            return false;
        }
        let group = living.hunting_party(first.id).unwrap_or_default();
        let pending = slots
            .iter()
            .find(|&&i| {
                living.bots[i]
                    .hunt
                    .as_ref()
                    .is_some_and(|m| m.rescue.is_some())
            })
            .copied();
        if pending.is_none() && group.len() <= slots.len() {
            return false;
        }
        let start = slots
            .iter()
            .map(|&i| living.bots[i].last_resolved_ms)
            .max()
            .unwrap_or(now)
            .max(now.saturating_sub(MAX_DT_MS))
            .max(0);
        let target = |id: &i64| {
            let index = *living.by_id.get(id)?;
            let b = &living.bots[index];
            (b.dead
                && b.phase == "cold"
                && b.party_id == first.party_id
                && b.respawn_at_ms > now
                && matches!(b.activity.as_str(), "dead" | "hunting")
                && b.observing_raid.is_none()
                && b.spot_id == first.spot_id)
                .then_some(index)
        };
        let (caster, dead, release, percent) = if let Some(i) = pending {
            let b = &living.bots[i];
            let cast = b
                .hunt
                .as_ref()
                .expect("hunt is active")
                .rescue
                .as_ref()
                .expect("rescue target was checked");
            let valid = target(&cast.target).and_then(|j| {
                let t = &living.bots[j];
                let sp = b.profile.as_ref()?.tactics.rescue?;
                (group.contains(&t.id)
                    && b.buffs.can_cast(cast.release.max(0) as u64, true)
                    && sp.level == cast.level
                    && t.deaths == cast.sequence
                    && reachable(b, t))
                .then_some((j, sp.percent))
            });
            let release = cast.release;
            if valid.is_some() && release > now.max(0) as u64 {
                return true;
            }
            living.bots[i].hunt.as_mut().expect("hunt is active").rescue = None;
            let Some((dead, pct)) = valid else {
                return false;
            };
            (i, dead, release, pct)
        } else {
            let Some(dead) = group.iter().find_map(target) else {
                return false;
            };
            let t = &living.bots[dead];
            let earliest = start.max(t.last_resolved_ms);
            if earliest >= now
                || slots.iter().any(|&i| {
                    living.bots[i].hunt.as_ref().is_some_and(|m| {
                        m.target.is_some() || m.opening.is_some() || !m.dot.is_empty()
                    })
                })
            {
                return false;
            }
            let Some((i, sp, begin)) = slots
                .iter()
                .filter_map(|&i| {
                    let b = &living.bots[i];
                    let sp = b.profile.as_ref()?.tactics.rescue?;
                    let m = b.hunt.as_deref();
                    let begin = earliest
                        .max(start.saturating_add(m.map_or(0, |m| m.ready.max(m.silenced))));
                    if begin >= now
                        || b.hp <= sp.hp
                        || b.mp < sp.mp
                        || !b.buffs.can_cast(begin.max(0) as u64, true)
                        || !b.buffs.available(sp.id, begin as u64)
                        || !reachable(b, t)
                        || m.is_some_and(|m| m.resting)
                    {
                        return None;
                    }
                    Some((i, sp, begin as u64))
                })
                .min_by_key(|&(i, _, at)| (at, living.bots[i].role == "healer", living.bots[i].id))
            else {
                return false;
            };
            let release = begin.saturating_add(sp.ms);
            if release >= t.respawn_at_ms.max(0) as u64 {
                return false;
            }
            let cast = Pending {
                target: t.id,
                sequence: t.deaths,
                level: sp.level,
                release,
            };
            let b = &mut living.bots[i];
            b.mp -= sp.mp;
            b.hp -= sp.hp;
            b.buffs.reserve(sp.id, begin, sp.reuse);
            if release > now as u64 {
                b.hunt.get_or_insert_with(Default::default).rescue = Some(Box::new(cast));
                for &slot in slots {
                    living.bots[slot].next_resolve_ms = release as i64;
                }
                return true;
            }
            (i, dead, release, sp.percent)
        };
        for &i in slots {
            living.bots[i].advance_cast(start as u64, release);
        }
        let helper = living.bots[caster].id;
        let t = &mut living.bots[dead];
        if revival::restore(t, world, now, cap, percent) {
            let id = t.id;
            living.work.resurrections += 1;
            living.work.aid_memories += u64::from(t.remember(helper, Interaction::Resurrected, false, now));
            living.bot_visibility.invalidate_stats(id);
            living.link_snapshot(id);
            living.link_snapshot(helper);
        }
        living
            .bot_visibility
            .invalidate_stats(living.bots[caster].id);
        true
    }
}
