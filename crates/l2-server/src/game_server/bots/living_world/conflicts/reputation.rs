//! A field's reputation is public only after a subsequent visit to town.
//! The process owns one record per occupied grid field and one sequence
//! per listener. Nobody receives a copied list of every contested spot.
use super::*;
use l2_bot_population_core::route_spots_errands as records;
use records::{HolderLook, RepelUnit, SpotRecord, VisibleLook};

#[derive(Default)]
pub(in crate::game_server::bots::living_world) struct Holds {
    entries: HashMap<usize, SpotRecord>,
    serial: u64,
    held: u64,
}
fn appearance(v: contest::VisibleLook) -> VisibleLook {
    VisibleLook {
        weapon: v.weapon.into(),
        glow: v.glow.into(),
        body: v.body.into(),
    }
}

impl Holds {
    pub(super) fn tracking(&self, field: usize) -> bool {
        self.entries.contains_key(&field)
    }
    pub(in crate::game_server::bots::living_world) fn heard(
        &self,
        b: &mut BotState,
        work: &mut BotWork,
    ) {
        b.risk.heard = self.serial;
        work.spot_heard += u64::from(self.held > 0);
    }
    pub(super) fn clear_arrival(&mut self, field: usize, pressure: f64, work: &mut BotWork) {
        if pressure <= records::SPOT_RECORD_CLEAR
            && self
                .entries
                .remove(&field)
                .is_some_and(|v| v.held_seq.is_some())
        {
            self.held = self.held.saturating_sub(1);
            work.spot_cleared += 1;
        }
    }
    pub(super) fn observe<'a>(
        &mut self,
        field: usize,
        pressure: f64,
        units: impl Iterator<Item = &'a contest::ContestUnitSpec>,
        work: &mut BotWork,
    ) {
        if field == 0 {
            return;
        }
        if pressure <= 1. {
            self.clear_arrival(field, pressure, work);
            return;
        }
        let mut holder = HolderLook {
            people: 0,
            look: VisibleLook::default(),
        };
        for u in units {
            holder.people = holder.people.max(u.members.len() as u32);
            for member in &u.members {
                let look = appearance(contest::compute_state_look(&member.inventory));
                holder.look = records::best_look(&[holder.look, look]);
            }
        }
        let records::ArrivedOutcome::Updated(mut next) =
            records::arrival_with_holder(self.entries.get(&field), pressure, holder)
        else {
            return;
        };
        if next.contested == records::SPOT_RECORD_HELD {
            self.serial = self.serial.saturating_add(1);
            self.held += 1;
            next.held_seq = Some(self.serial);
            work.spot_held += 1;
        }
        self.entries.insert(field, next);
        work.spot_noted += 1;
    }
    // Lazy lookup only when a candidate has actually been held. A
    // personal order, an evacuation and a party still choose for themselves.
    pub(in crate::game_server::bots::living_world) fn repels(
        &self,
        b: &BotState,
        spot: &BotSpot,
        own: usize,
    ) -> bool {
        let field = spot.habitat.field;
        if self.held == 0 || field == own || b.risk.heard == 0 || b.party_id.is_some() {
            return false;
        }
        let Some(rec) = self
            .entries
            .get(&field)
            .filter(|r| r.held_seq.is_some_and(|v| v <= b.risk.heard))
        else {
            return false;
        };
        let Some(p) = &b.profile else { return false };
        let traits = social::persona(b);
        records::repels(
            Some(rec),
            RepelUnit {
                look: appearance(p.look),
                people: 1.,
                caution: Some(traits.caution),
                assertiveness: Some(traits.assertiveness),
            },
        )
    }
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world) fn held_from(&self, b: &BotState) -> usize {
        if b.risk.heard == 0 || self.contests.holds.held == 0 {
            return 0;
        }
        self.hunt_index
            .saved(&self.spots, &b.spot_id)
            .map_or(0, |s| s.habitat.field)
    }
}
