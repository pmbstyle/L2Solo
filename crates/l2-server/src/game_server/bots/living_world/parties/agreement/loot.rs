//! Identical reservations and bag projections for visible pickups and cold kills.
use super::*;

pub(in crate::game_server::bots::living_world) struct Choice {
    pub recipient: Option<usize>,
    pub cursor: Option<u32>,
}

pub(in crate::game_server::bots::living_world) struct Drop {
    pub id: u32,
    pub amount: i64,
    pub stack: bool,
    pub preferred: i64,
    pub spoil: bool,
}

pub(in crate::game_server::bots::living_world) fn choose<'a>(
    world: &LoadedWorldData,
    mut actors: impl ExactSizeIterator<Item = Recipient<'a>>,
    drop: Drop,
    cursor: Option<u32>,
    mut roll: impl FnMut() -> f64,
) -> Option<Choice> {
    let n = actors.len();
    if n > BACKGROUND_PARTY_LIMIT {
        return None;
    }
    let first = actors.next()?;
    let terms = first.0.terms()?;
    if first.0.material_team() {
        return None;
    }
    let mut list = [first; BACKGROUND_PARTY_LIMIT];
    for (dest, actor) in list[1..].iter_mut().zip(actors) {
        *dest = actor;
    }
    let list = &list[..n];
    if list.iter().skip(1).any(|(b, _)| {
        !b.terms()
            .is_some_and(|a| a.party_id == terms.party_id && a.mode == terms.mode)
    }) {
        return None;
    }
    let Drop {
        id,
        amount,
        stack,
        preferred,
        spoil,
    } = drop;
    let owner = list
        .iter()
        .position(|(b, _)| b.promised(id))
        .or_else(|| first.0.clan_recipient(list, id));
    let source = list.iter().position(|(b, _)| b.id == preferred);
    let mode = match terms.mode {
        Mode::Need => "need",
        Mode::Random => "random",
        Mode::Turn => "turn",
    };
    let start = cursor.unwrap_or(terms.cursor);
    let Ok(out) = policy::agree_select_recipient_by::<std::convert::Infallible>(
        mode,
        Some("spoiler"),
        false,
        spoil,
        n,
        source,
        owner,
        |i| fits(world, list[i], id, amount, stack),
        start,
        &mut |indices| {
            Ok(indices
                .iter()
                .map(|&i| need::score(world, list[i], id))
                .collect())
        },
        &mut || Ok(roll()),
    );
    Some(Choice {
        recipient: out.recipient_idx.map(|i| i as usize),
        cursor: (out.next_cursor != start).then_some(out.next_cursor),
    })
}

impl BotState {
    pub(in crate::game_server::bots::living_world) fn rotating_loot(&self) -> bool {
        self.terms().is_some_and(|a| a.mode == Mode::Turn)
    }
}

impl LivingWorld {
    // Only living, present members are candidates, but the turn belongs
    // to the whole party. Keep a returning shopper or revived member in sync.
    pub(in crate::game_server::bots::living_world) fn advance_turn(
        &mut self,
        slot: usize,
        cursor: u32,
    ) {
        let Some(&p) = self.party_slots.get(&self.bots[slot].id) else {
            return;
        };
        let Some(party) = self.parties.get(p) else {
            return;
        };
        if self.bots[slot].party_id.as_ref() != Some(&party.id) {
            return;
        }
        for id in &party.members {
            let Some(&i) = self.by_id.get(id) else {
                continue;
            };
            let b = &mut self.bots[i];
            if let Some(a) = b.agreement.as_mut()
                && a.party_id == party.id
                && a.mode == Mode::Turn
            {
                a.cursor = cursor;
            }
        }
    }

    /// A signed refusal leaves the ground object intact. Only an unsigned
    /// drop can go on to the ordinary party allocator.
    #[allow(clippy::too_many_arguments)]
    pub(in crate::game_server::bots) fn agreed_pickup(
        &mut self,
        world: &LoadedWorldData,
        slots: &[usize],
        id: u32,
        name: &str,
        amount: i64,
        stack: bool,
        preferred: i64,
        spoil: bool,
    ) -> Option<bool> {
        let roll = || {
            let seed = self.last_tick_ms as u64
                ^ self.work.loot_stacks.rotate_left(27)
                ^ (preferred as u64).rotate_left(15)
                ^ u64::from(id).rotate_left(43);
            (hash64(seed) >> 11) as f64 / (1u64 << 53) as f64
        };
        let stack = world.item_wire.get(&id).map_or(stack, |m| m.stackable);
        let choice = choose(
            world,
            slots.iter().map(|&i| (&self.bots[i], &[][..])),
            Drop {
                id,
                amount,
                stack,
                preferred,
                spoil,
            },
            None,
            roll,
        )?;
        if let Some(cursor) = choice.cursor {
            self.advance_turn(slots[0], cursor);
        }
        self.work.party_loot_checks += 1;
        let Some(idx) = choice.recipient else {
            self.work.party_loot_refusals += 1;
            return Some(false);
        };
        let b = &mut self.bots[slots[idx]];
        self.work.party_loot_redirects += u64::from(b.id != preferred);
        b.bag.push(crate::persistence::AddItemSpec {
            self_id: id,
            name: name.to_owned(),
            amount,
            enchant: 0,
            slot: world.item_wire.get(&id).map_or(0, |m| m.slot as i32),
            stackable: stack,
        });
        self.work.loot_stacks += 1;
        b.gear_progress(&mut self.work, self.last_tick_ms, 0, 0, false);
        if b.has_escrow() {
            self.settle_help();
        }
        Some(true)
    }
}
