//! Project player interest onto the whole hunting roster. This selects who
//! runs the real encounter. What a client actually sees stays with the AoI grid.
//! Population slots are stable for the lifetime of a world.
use super::*;
use crate::config::BotPopulationConfig;

const HYSTERESIS: f64 = 1400.;
const FINISH_MS: i64 = 60_000;

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub(in crate::game_server::bots) enum Mode {
    #[default]
    Cold,
    Finishing,
    Active,
    // Already covered by the unit projection. Avoid visiting all nine peers
    // for every member in the middle of a busy field.
    Roster,
}

impl Mode {
    #[inline]
    pub(in crate::game_server::bots) fn live(self) -> bool {
        self != Self::Cold
    }
}

#[derive(Default)]
pub(in crate::game_server::bots) struct Interest {
    keep_until: Vec<i64>,
    modes: Vec<Mode>,
    pub(in crate::game_server::bots) running: bool,
}

impl Interest {
    #[inline]
    pub(in crate::game_server::bots) fn live(&self, slot: usize) -> bool {
        self.modes.get(slot).is_some_and(|m| m.live())
    }
    #[inline]
    pub(in crate::game_server::bots) fn finishing(&self, slot: usize) -> bool {
        self.modes.get(slot) == Some(&Mode::Finishing)
    }
}

fn field(b: &BotState) -> bool {
    b.errand.is_none()
        && b.observing_raid.is_none()
        && (matches!(b.activity.as_str(), "hunting" | "pvp") || b.dead && b.activity == "dead")
        && !is_seated_bot(b)
}

impl BotState {
    // The publication pass can observe a new party member, a returning
    // shopper, or an EnterWorld between two population updates. Transfer
    // ownership before publishing the live actor, exactly once.
    pub(in crate::game_server::bots) fn publish_hunter(&mut self, now: i64) -> bool {
        if self.phase == "hot" || !field(self) {
            return false;
        }
        self.activate_actor(now);
        true
    }

    // Visiting players never generate remote kills. A timeout, logout
    // or restart hands travel back to the existing field itinerary.
    pub(in crate::game_server::bots) fn finish_visit(&mut self, now:i64) -> bool {
        if self.extra_stats.remove("nativeChatVisit").is_none() || self.errand.is_some()
            || self.dead || self.activity!="hunting" || self.party_id.is_some() { return false; }
        let home=(self.spot_x,self.spot_y,self.spot_z);
        economy::march(self,home,now);
        true
    }

    pub(super) fn activate_actor(&mut self, now: i64) {
        if let Some(journal) = &mut self.learning {
            journal.pause();
        }
        "hot".clone_into(&mut self.phase);
        reset_bot_resolve_window(self, now);
        // The next loaded geodata pass can retry the initial floor snap.
        self.needs_geo_snap =
            !self.dead && !is_seated_bot(self) && self.activity != "party_companion";
        self.move_from = (self.loc_x, self.loc_y, self.loc_z);
        self.move_started_ms = now;
        self.move_ends_ms = now;
        reset_move_progress(self, now);
    }
}

impl LivingWorld {
    /// A roster is projected at most once for each state. Independent errands,
    /// player companions and members that already left cannot promote the others.
    fn project(&self, flags: &mut [Mode], mut deadlines: Option<&mut [i64]>) {
        if !self.parties.is_empty() {
            for i in 0..flags.len() {
                let mode = flags[i];
                if !matches!(mode, Mode::Active | Mode::Finishing) {
                    continue;
                }
                let b = &self.bots[i];
                if b.party_id.is_none() || !field(b) {
                    continue;
                }
                let Some(members) = self.hunting_party(b.id) else {
                    continue;
                };
                let mut slots = [0; 9];
                let mut count = 0;
                for id in members.iter().take(slots.len()) {
                    if let Some(&j) = self.by_id.get(id) {
                        let other = &self.bots[j];
                        if field(other) && other.party_id == b.party_id {
                            slots[count] = j;
                            count += 1;
                        }
                    }
                }
                let slots = &slots[..count];
                let active = slots.iter().any(|&j| flags[j] >= Mode::Active);
                for &j in slots {
                    flags[j] = if active {
                        Mode::Roster
                    } else {
                        Mode::Finishing
                    };
                }
                if let Some(times) = deadlines.as_deref_mut() {
                    let last = slots.iter().map(|&j| times[j]).max().unwrap_or(0);
                    for &j in slots {
                        times[j] = last;
                    }
                }
            }
        }
        self.share_encounter_interest(flags);
    }

    pub(super) fn refresh_interest(
        &mut self,
        cfg: &BotPopulationConfig,
        now: i64,
        players: &[(i64, f64, f64)],
    ) {
        if players.is_empty() && !self.interest.running {
            return;
        }
        let mut modes = std::mem::take(&mut self.interest.modes);
        modes.clear();
        let mut timing = std::mem::take(&mut self.interest.keep_until);
        timing.resize(self.bots.len(), 0);
        let radius = cfg.activation_radius.max(0.);
        let outer = cfg.cooldown_radius.max(radius + HYSTERESIS);
        let grace = cfg.cooldown_grace_ms.min(i64::MAX as u64) as i64;
        let mut running = false;
        for (i, b) in self.bots.iter().enumerate() {
            if b.activity == const_party::WAITING || b.fetching() {
                timing[i] = 0;
                modes.push(Mode::Cold);
                continue;
            }
            let was_hot = b.phase == "hot";
            let eligible = field(b);
            let r = if was_hot && eligible { outer } else { radius };
            let near = players.iter().any(|&(_, x, y)| {
                let dx = f64::from(b.loc_x) - x;
                let dy = f64::from(b.loc_y) - y;
                dx * dx + dy * dy <= r * r
            });
            let flag = if near {
                timing[i] = if eligible {
                    now.saturating_add(grace)
                } else {
                    0
                };
                Mode::Active
            } else if was_hot && eligible && now < timing[i] {
                Mode::Active
            } else if was_hot
                && eligible
                && now.saturating_sub(timing[i]) < FINISH_MS
                && self.bot_visibility.must_finish(b.id)
            {
                // Finish outstanding hits, paid casts and pickups, with a ceiling
                // for a vanished target or a stuck route. Never start a new pull.
                Mode::Finishing
            } else {
                timing[i] = 0;
                Mode::Cold
            };
            running |= flag.live();
            modes.push(flag);
        }
        if running {
            self.project(&mut modes, Some(&mut timing));
        } else {
            modes.clear();
        }
        self.interest.keep_until = timing;
        self.interest.running = running;
        self.interest.modes = modes;
    }

    /// Also called by EnterWorld before the next population pass. Prevent
    /// partial publication when a viewer first steps into a group's area.
    pub(in crate::game_server::bots) fn actor_interest(
        &self,
        visible: impl Fn(&BotState) -> bool,
        controlled: impl Fn(i64) -> bool,
    ) -> Vec<Mode> {
        let mut flags: Vec<_> = self
            .bots
            .iter()
            .enumerate()
            .map(|(i, b)| {
                if b.activity != const_party::WAITING
                    && ((self.interest.live(i) && field(b)) || visible(b))
                    && !controlled(b.id)
                {
                    Mode::Active
                } else {
                    Mode::Cold
                }
            })
            .collect();
        self.project(&mut flags, None);
        for (i, b) in self.bots.iter().enumerate() {
            if flags[i].live() && controlled(b.id) {
                flags[i] = Mode::Cold;
            }
        }
        flags
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_server::bots::bot_visibility::{sync_visible_bots, tests::make_test_bot};
    use crate::game_server::clan::tests::{setup_clan_runtime, spawn_clan_player};

    #[test]
    fn publishing_between_updates_hands_off_the_last_arrival_once_before_any_background_hit() {
        let (_dir, rt) = setup_clan_runtime("publish-late-hunter");
        let mut s = rt.state.lock().unwrap();
        let me = spawn_clan_player(&rt, &mut s, 1, "witness", "Witness", 20);
        let p = s.hot_world.get_entity(me as u32).unwrap();
        let (x, y, z) = (p.x as i32, p.y as i32, p.z as i32);
        let key = "native_party_311".to_owned();
        let ids = [2_000_721, 2_000_722];
        for (i, &id) in ids.iter().enumerate() {
            let mut b = make_test_bot(&rt.world_data, 0, x + 30 + i as i32 * 14_000, y, z);
            b.id = id;
            b.name = format!("Fighter{i}");
            b.phase = "cold".into();
            b.party_id = Some(key.clone());
            b.next_resolve_ms = 500;
            b.kill_progress = 0.6;
            if i == 1 {
                b.activity = "shopping".into();
            }
            s.sim.living.add_bot(b);
        }
        s.sim.living.parties.push(SimParty {
            id: key,
            members: ids.to_vec(),
        });
        s.sim.living.index_parties();
        let mut out = Vec::new();
        sync_visible_bots(&rt.world_data, &rt.store, &mut s, 1000, 3200., &mut out);
        assert_eq!(s.sim.living.bots[0].phase, "hot");
        assert_eq!(s.sim.living.bots[1].phase, "cold");
        s.sim.living.bots[1].activity = "hunting".into();
        sync_visible_bots(&rt.world_data, &rt.store, &mut s, 1250, 3200., &mut out);
        let l = &mut s.sim.living;
        assert!(ids.iter().all(|&id| l.bot_visibility.is_tracked(id)));
        assert!(
            l.bots
                .iter()
                .all(|b| b.phase == "hot" && b.kill_progress == 0.)
        );
        assert_eq!(l.bots[0].last_resolved_ms, 1000);
        assert_eq!(l.bots[1].last_resolved_ms, 1250);
        assert!(l.bots[1].needs_geo_snap);
        l.bots[1].next_resolve_ms = 1500;
        l.resolve_hunts(&rt.world_data, &SimulationConfig::default(), 2000, true);
        assert_eq!(l.work.cold_resolves, 0);
        sync_visible_bots(&rt.world_data, &rt.store, &mut s, 2100, 3200., &mut out);
        assert_eq!(s.sim.living.bots[1].next_resolve_ms, 1500);
    }
}
