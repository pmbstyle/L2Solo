//! Rank once per application window, then process at most one eligible
//! clan per tick. A congested writer leaves the current candidate pending.
use super::*;
use std::collections::VecDeque;

const DAY: i64 = 86_400_000;

fn open(c: &CastleState, now: i64) -> bool {
    let remaining = c.starts_at.saturating_sub(c.lead_ms).saturating_sub(now);
    !c.active && (1..=DAY).contains(&remaining)
}

#[derive(Default)]
pub(super) struct Selection {
    next: i64,
    windows: u16,
    queue: VecDeque<i64>,
}

pub(super) fn authority(c: &SimClan) -> Owner {
    Owner {
        clan: c.id,
        leader: c.leader_id,
        level: c.level,
    }
}

fn unavailable(c: &SimClan, castles: &[CastleState]) -> bool {
    c.level < rules::MIN_CLAN_LEVEL
        || c.members.len() < 9
        || castles
            .iter()
            .any(|s| s.owner_clan_id == Some(c.id) || s.registrations.iter().any(|r| r.0 == c.id))
}

fn rank(
    db: &WorldStore,
    c: &SimClan,
    castle: &CastleState,
    now: i64,
) -> std::io::Result<Option<u8>> {
    if !open(castle, now)
        || !rules::check_siege_registration(
            true,
            true,
            c.level,
            castle.active,
            now,
            castle.starts_at,
            castle.lead_ms,
            false,
            "attack",
            castle.owner_clan_id.is_some(),
            false,
        )
        .ok
    {
        return Ok(None);
    }
    let attackers = castle
        .registrations
        .iter()
        .filter(|r| r.1 == "attacker")
        .count();
    if rules::check_siege_registration_limits("attack", attackers, 0, false).is_err() {
        return Ok(None);
    }
    match castle.owner_clan_id {
        Some(owner) => db.siege_priority(c.id, owner, now),
        None => Ok(Some(4)),
    }
}

impl Selection {
    pub fn tick(
        &mut self,
        world: &LoadedWorldData,
        store: &Mutex<WorldStore>,
        s: &mut WorldState,
        strengths: &mut Option<[f64; 8]>,
        now: i64,
    ) {
        let castles = &s.sim.sieges;
        let windows = castles
            .iter()
            .filter(|c| open(c, now) && c.id <= 7)
            .fold(0u16, |mask, c| mask | (1 << c.id));
        if windows == 0 {
            self.windows = 0;
            self.queue.clear();
            return;
        }
        let l = &s.sim.living;
        if windows != self.windows || (now >= self.next && self.queue.is_empty()) {
            self.queue = l
                .clans
                .iter()
                .filter(|c| !unavailable(c, castles))
                .map(|c| c.id)
                .collect();
            self.queue.make_contiguous().sort_unstable();
            self.windows = windows;
            self.next = now.saturating_add(60_000);
        }
        let Some(&id) = self.queue.front() else {
            return;
        };
        let Some(c) = l
            .clans
            .iter()
            .find(|c| c.id == id && !unavailable(c, castles))
        else {
            self.queue.pop_front();
            return;
        };
        let Some(roster) = Roster::read(world, l, c) else {
            self.queue.pop_front();
            return;
        };
        let required = thresholds(world, strengths);
        // Don't do SQL or compose parties when the total is below even the
        // cheapest open target's admission threshold.
        let power: f64 = roster.members.iter().map(|m| m.strength).sum();
        if !castles.iter().any(|x| {
            open(x, now)
                && required.get(x.id as usize).is_some_and(|&min| {
                    power + readiness::STRENGTH_EPSILON >= min * readiness::MIN_ENROLLMENT_STRENGTH
                })
        }) {
            self.queue.pop_front();
            return;
        }
        let Ok(mut db) = store.try_lock() else { return };
        self.queue.pop_front();
        if !authority(c).siege_mandate(&db, &c.members).unwrap_or(false) {
            return;
        }
        let mut targets: Vec<_> = castles
            .iter()
            .enumerate()
            .filter_map(|(i, x)| Some((rank(&db, c, x, now).ok()??, i)))
            .collect();
        targets.sort_by_key(|&(priority, _)| std::cmp::Reverse(priority));
        for (_, i) in targets {
            let target = &s.sim.sieges[i];
            let Some(profile) = campaign(target.id) else {
                continue;
            };
            let duration = target.ends_at.saturating_sub(target.starts_at);
            let Some(plan) = roster.attack(profile, required[target.id as usize], duration) else {
                continue;
            };
            let mut updated = target.registrations.clone();
            updated.push((c.id, "attacker".into()));
            if let Err(e) = db.save_castle_siege_registrations(target.id.into(), &updated) {
                eprintln!(
                    "siege: could not register {} for castle {}: {e}",
                    c.id, target.id
                );
                return;
            }
            drop(db);
            let summary = format!(
                "{} enlisted for {} with {} parties and {} engineers",
                c.name,
                target.name,
                plan.parties.len(),
                plan.engineers.len()
            );
            s.sim.sieges[i].registrations = updated;
            s.sim.living.push_event("siege", summary, now, 5);
            return;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn application_is_open_only_for_the_last_day_before_registration_closes() {
        let cfg = crate::game_server::simulation::SimulationConfig::default();
        let mut c = castle::build_castles(&cfg, 0).remove(0);
        c.starts_at = 2 * DAY;
        c.lead_ms = 5_000;
        let closes = c.starts_at - c.lead_ms;
        assert!(!open(&c, closes - DAY - 1));
        assert!(open(&c, closes - DAY));
        assert!(open(&c, closes - 1));
        assert!(!open(&c, closes));
        c.active = true;
        assert!(!open(&c, closes - 1));
    }
}
