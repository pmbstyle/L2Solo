//! A clan expedition reserves one physical upgrade for its named wearer.
//! Every member saves the same small assignment with their ordinary loot
//! agreement. No wallet or clan treasury is debited for a clan call.
use super::*;

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub(in crate::game_server::bots::living_world::parties) struct Assignment {
    pub clan_id: i64,
    pub beneficiary_id: i64,
    pub item_id: u32,
    pub held_at_start: i64,
    pub npc_id: u32,
    pub minimum: u8,
    pub goal_key: String,
    pub started_at: i64,
}

impl BotState {
    pub(in crate::game_server::bots::living_world::parties) fn assignment(
        &self,
    ) -> Option<&Assignment> {
        self.terms()?.equipment.as_deref()
    }

    pub(in crate::game_server::bots::living_world) fn on_equipment_call(&self) -> bool {
        self.assignment()
            .is_some_and(|task| task.clan_id > 0 && task.clan_id == self.clan_id)
    }

    pub(in crate::game_server::bots::living_world::parties) fn assign(
        &mut self,
        task: &Assignment,
    ) {
        let a = self.agreement.as_mut().expect("bind the party first");
        debug_assert!(a.help.is_none());
        a.equipment = Some(Box::new(task.clone()));
    }

    /// A missing agreement, different clan or replacement member voids
    /// the special reservation. Ordinary rolls retain their saved cursor.
    pub(super) fn clan_recipient(&self, list: &[Recipient<'_>], item: u32) -> Option<usize> {
        let task = self.assignment()?;
        if task.item_id != item
            || task.minimum < 2
            || list.len() < task.minimum as usize
            || task.clan_id <= 0
            || !list
                .iter()
                .all(|(b, _)| b.clan_id == task.clan_id && b.assignment() == Some(task))
        {
            return None;
        }
        list.iter().position(|(b, pending)| {
            b.id == task.beneficiary_id
                && b.direct_item() == Some(item)
                && b.mob_id == task.npc_id
                && objectives::owns(b, item) == task.held_at_start
                && !pending.iter().any(|r| r.self_id == item && r.amount > 0)
        })
    }
}

/// Keep the original IDs until a review, even if the normal party was
/// disbanded between ticks. A replacement party must keep its own terms.
pub(in crate::game_server::bots::living_world) struct Mission {
    party: String,
    team: Vec<i64>,
    task: Assignment,
}

enum End {
    Delivered,
    Roster,
    Clan,
    Mandate,
    NewPlan,
    Moved,
}

impl Mission {
    pub(in crate::game_server::bots::living_world::parties) fn new(
        party: &str,
        team: &[i64],
        task: &Assignment,
    ) -> Self {
        Self {
            party: party.into(),
            team: team.to_vec(),
            task: task.clone(),
        }
    }

    fn outcome(&self, l: &LivingWorld) -> Option<End> {
        let task = &self.task;
        let Some(&pos) = l.by_id.get(&task.beneficiary_id) else {
            return Some(End::Roster);
        };
        let owner = &l.bots[pos];
        // Equipment may have moved into a slot before the next review.
        if objectives::owns(owner, task.item_id) > task.held_at_start
            || owner.extra_stats.get("equipmentPlan").is_some_and(|p| {
                p["status"] == "complete"
                    && p["target"]["selfId"] == task.item_id
                    && p["completedAt"]
                        .as_i64()
                        .is_some_and(|at| at >= task.started_at)
            })
        {
            return Some(End::Delivered);
        }
        let Some(group) = l
            .party_slots
            .get(&owner.id)
            .and_then(|&s| l.parties.get(s))
            .filter(|p| p.id == self.party)
        else {
            return Some(End::Roster);
        };
        if task.minimum < 2
            || group.members.len() < task.minimum as usize
            || !group.members.contains(&owner.id)
            || !group.members.iter().all(|id| {
                l.by_id
                    .get(id)
                    .is_some_and(|&i| l.bots[i].assignment() == Some(task))
            })
        {
            return Some(End::Roster);
        }
        let Some(c) = l.clans.iter().find(|c| {
            c.id == task.clan_id
                && group
                    .members
                    .iter()
                    .all(|id| c.members.contains(id) && l.bots[l.by_id[id]].clan_id == c.id)
        }) else {
            return Some(End::Clan);
        };
        if !l
            .equipment_hunt_limits(c)
            .is_some_and(|(_, maximum, _)| group.members.len() <= maximum)
        {
            return Some(End::Mandate);
        }
        if owner.direct_item() != Some(task.item_id) {
            return Some(End::NewPlan);
        }
        (owner.mob_id != task.npc_id).then_some(End::Moved)
    }

    fn finish(self, l: &mut LivingWorld, end: End) {
        let work = &mut l.work;
        work.clan_hunt_released += u64::from(!matches!(end, End::Delivered));
        match end {
            End::Delivered => work.clan_hunt_completed += 1,
            End::Roster => work.clan_hunt_roster_lost += 1,
            End::Clan => work.clan_hunt_membership_lost += 1,
            End::Mandate => work.clan_hunt_superseded += 1,
            End::NewPlan => work.clan_hunt_plan_changed += 1,
            End::Moved => work.clan_hunt_moved += 1,
        }
        for id in self.team {
            let Some(&i) = l.by_id.get(&id) else { continue };
            if let Some(a) = &mut l.bots[i].agreement
                && a.party_id == self.party
                && a.equipment.take().is_some()
            {
                l.link_snapshot(id);
            }
        }
    }
}

impl LivingWorld {
    pub(in crate::game_server::bots::living_world::parties) fn restore_clan_hunts(&mut self) {
        self.clan_hunts.clear();
        for p in &self.parties {
            if let Some(task) = p
                .members
                .iter()
                .find_map(|id| self.bots[*self.by_id.get(id)?].assignment())
            {
                self.clan_hunts.push(Mission::new(&p.id, &p.members, task));
            }
        }
        self.work.clan_hunt_restored += self.clan_hunts.len() as u64;
    }

    /// Revalidate only the small set of signed groups. Ending a reservation
    /// does not erase a working party, rewind its loot turn or debit a wallet.
    pub(in crate::game_server::bots::living_world::parties) fn review_clan_hunts(&mut self) {
        for pos in (0..self.clan_hunts.len()).rev() {
            if let Some(end) = self.clan_hunts[pos].outcome(self) {
                self.clan_hunts.swap_remove(pos).finish(self, end);
            }
        }
    }
}
