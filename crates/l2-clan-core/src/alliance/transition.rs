use super::*;

impl Changes {
    fn add(&mut self, owner: i64, id: u32, amount: i64) {
        self.items.push(Item { owner, id, amount });
    }
    fn deliver(&mut self, actor: i64, leader: i64, id: u32) {
        self.add(actor, id, -1);
        self.add(leader, id, 1);
    }
}

impl Quest {
    /// Decide a single confirmed action. Refusals do not change state.
    /// Apply the debits first, recording each new object in item_object_ids.
    /// Drop the tentative quest if any of the inventory operations fail.
    pub fn advance(
        &mut self,
        actor: i64,
        action: Action<'_>,
        now: i64,
    ) -> Result<Changes, Refusal> {
        use Action::*;
        use Refusal::*;
        let leader = self.leader_id;
        if !self.stage.active() || actor <= 0 {
            return Err(Inactive);
        }
        let mut edits = Changes::default();
        if action == Fail && actor == leader {
            self.stage = Stage::Failed;
            edits.cleanup = true;
            return Ok(edits);
        }
        if self.expired(now) {
            return Err(Expired);
        }
        if !self.roster_valid() {
            return Err(InvalidAssignment);
        }
        let member = self.members.iter().position(|m| m.id == actor);
        match (self.stage, actor == leader, action) {
            (Stage::Started, true, Assign { slot, id }) => {
                if slot >= 3 || id <= 0 || id == leader {
                    return Err(InvalidAssignment);
                }
                for current in &mut self.selection {
                    if *current == id {
                        *current = 0;
                    }
                }
                self.selection[slot] = id;
            }
            (Stage::Started, true, ChooseBlood(id)) => {
                if id <= 0 || !self.selection.contains(&id) {
                    return Err(SelectCourierFirst);
                }
                self.blood_id = id;
            }
            (Stage::Started, true, Ritual) => {
                if self
                    .selection
                    .iter()
                    .enumerate()
                    .any(|(i, &id)| id <= 0 || id == leader || self.selection[..i].contains(&id))
                {
                    return Err(ChooseThree);
                }
                if !self.selection.contains(&self.blood_id) {
                    self.blood_id = self.selection[2];
                }
                self.members = self
                    .selection
                    .iter()
                    .zip(ALLIANCE_HERBS)
                    .map(|(&id, herb)| Courier {
                        id,
                        npc_id: herb.npc_id,
                        item_id: herb.item_id,
                        blood: id == self.blood_id,
                        ..Default::default()
                    })
                    .collect();
                self.stage = Stage::Loyalty;
            }
            (Stage::Loyalty, false, Pledge) => {
                let m = &mut self.members[member.ok_or(InvalidAssignment)?];
                if m.pledged {
                    return Err(WrongStep);
                }
                m.pledged = true;
                edits.sacrifice = true;
                edits.add(actor, LOYALTY, 1);
            }
            (Stage::Loyalty, false, Deliver) => {
                if !self.all_pledged() {
                    return Err(RitualIncomplete);
                }
                let m = &mut self.members[member.ok_or(InvalidAssignment)?];
                if m.loyalty_delivered {
                    return Err(WrongStep);
                }
                edits.deliver(actor, leader, LOYALTY);
                m.loyalty_delivered = true;
            }
            (Stage::Loyalty, true, Poison)
                if self.all_pledged() && self.members.iter().all(|m| m.loyalty_delivered) =>
            {
                edits.add(actor, LOYALTY, -3);
                edits.add(actor, RECIPE, 1);
                self.stage = Stage::Gathering;
                self.poisoned_at = Some(now);
            }
            (Stage::Gathering, false, Kill { npc, roll }) => {
                let m = &mut self.members[member.ok_or(InvalidAssignment)?];
                if m.herb || npc != m.npc_id {
                    return Err(WrongStep);
                }
                if !(0.0..ALLIANCE_DROP_CHANCE).contains(&roll) {
                    return Err(NoDrop);
                }
                edits.add(actor, m.item_id, 1);
                m.herb = true;
            }
            (Stage::Gathering, false, Chests { rolls }) => {
                if !self.members[member.ok_or(InvalidAssignment)?].blood
                    || self.blood_obtained
                    || self
                        .chests
                        .as_ref()
                        .is_some_and(|c| c.deadline > now || c.bingo >= 4)
                {
                    return Err(WrongStep);
                }
                if self.chest_attempts > 0 {
                    edits.add(actor, 57, -RETRY_PRICE);
                }
                self.chest_attempts = self.chest_attempts.checked_add(1).ok_or(WrongStep)?;
                self.chests = Some(super::Chests {
                    token: format!("{}:{}", self.started_at, self.chest_attempts),
                    deadline: now.saturating_add(CHEST_MS),
                    kills: Vec::new(),
                    // Use the low mantissa bits, independent of the high
                    // bits used by the winning-type shuffle.
                    layout_seed: rolls
                        .iter()
                        .fold(0u32, |s, r| s.rotate_left(7) ^ r.to_bits() as u32),
                    bingo: 0,
                    winning_types: Some(alliance_chest_winning_types(&rolls)),
                });
            }
            (
                Stage::Gathering,
                false,
                Chest {
                    token,
                    object,
                    npc,
                    roll,
                },
            ) => {
                let m = &self.members[member.ok_or(InvalidAssignment)?];
                let c = self.chests.as_mut().ok_or(WrongChest)?;
                if !m.blood
                    || self.blood_obtained
                    || c.token != token
                    || c.deadline <= now
                    || c.bingo >= 4
                    || object == 0
                    || c.kills.len() >= ALLIANCE_CHEST_LOCS.len()
                    || c.kills.contains(&object)
                    || !alliance_is_chest(f64::from(npc))
                {
                    return Err(WrongChest);
                }
                c.kills.push(object);
                if c.winning_types
                    .as_ref()
                    .map_or_else(|| (0.0..0.6).contains(&roll), |wins| wins.contains(&npc))
                {
                    c.bingo += 1;
                }
            }
            (Stage::Gathering, false, Blood) => {
                if !self.members[member.ok_or(InvalidAssignment)?].blood
                    || self.blood_obtained
                    || self.chests.as_ref().is_none_or(|c| c.bingo < 4)
                {
                    return Err(WrongStep);
                }
                edits.add(actor, BLOOD, 1);
                self.blood_obtained = true;
            }
            (Stage::Gathering, false, Deliver) => {
                let m = &mut self.members[member.ok_or(InvalidAssignment)?];
                if m.herb && !m.delivered {
                    edits.deliver(actor, leader, m.item_id);
                    m.delivered = true;
                }
                if m.blood && self.blood_obtained && !m.blood_delivered {
                    edits.deliver(actor, leader, BLOOD);
                    m.blood_delivered = true;
                }
                if edits.items.is_empty() {
                    return Err(MissingItems);
                }
            }
            (Stage::Gathering, true, Cure) if self.members.iter().all(Courier::done) => {
                for id in [3832, 3833, 3834, BLOOD, RECIPE] {
                    edits.add(actor, id, -1);
                }
                for id in [VOUCHER, POTION] {
                    edits.add(actor, id, 1);
                }
                self.antidote_received = true;
                self.stage = Stage::Cured;
            }
            (Stage::Cured, true, Drink) if self.antidote_received && !self.antidote_used => {
                edits.add(actor, POTION, -1);
                self.antidote_used = true;
            }
            (Stage::Cured, true, Finish) => {
                edits.add(actor, VOUCHER, -1);
                edits.add(actor, PROOF, 1);
                self.stage = Stage::Completed;
                edits.reward_sp = true;
            }
            _ => return Err(WrongStep),
        }
        Ok(edits)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Duty {
    Altar,
    WaitForRitual,
    Return,
    Herb(u32),
    StartChests,
    HuntChests,
    ClaimBlood,
    GuardLeader,
}

impl Quest {
    pub fn duty(&self, actor: i64, now: i64) -> Option<Duty> {
        let m = self.member(actor)?;
        if self.expired(now) {
            return None;
        }
        Some(match self.stage {
            Stage::Loyalty if !m.pledged => Duty::Altar,
            Stage::Loyalty if !self.all_pledged() => Duty::WaitForRitual,
            Stage::Loyalty if !m.loyalty_delivered => Duty::Return,
            Stage::Loyalty => Duty::GuardLeader,
            Stage::Gathering if !m.herb => Duty::Herb(m.npc_id),
            Stage::Gathering if m.blood && !self.blood_obtained => match self.chests.as_ref() {
                Some(c) if c.bingo >= 4 => Duty::ClaimBlood,
                Some(c) if c.deadline > now => Duty::HuntChests,
                _ => Duty::StartChests,
            },
            Stage::Gathering if !m.done() => Duty::Return,
            Stage::Gathering => Duty::GuardLeader,
            _ => return None,
        })
    }
}
