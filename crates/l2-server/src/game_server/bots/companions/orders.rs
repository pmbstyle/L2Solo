//! Formation offsets change on roster/role changes. Rotation and regroup
//! geometry use the current leader position, not the original command point.
use super::WorldState;
use crate::game_server::bots::living_world::LivingWorld;
use l2_bot_ai_planning_core::party_companion_planning as js;
use std::collections::HashMap;
mod overlay;
pub(in crate::game_server::bots) use overlay::Overlay;

#[derive(Default, Debug, Clone, Copy, PartialEq)]
pub(crate) enum Motion {
    #[default]
    Follow,
    Hold,
    Regroup {
        until: i64,
        radius: i32,
    },
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Service {
    Heal,
    Buff,
}
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Stance {
    #[default]
    Assist,
    Protect,
    Passive,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) enum Pull {
    #[default]
    Auto,
    Leader,
    Off,
    Member(i64),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Rules {
    pub stance: Stance,
    pub pull: Pull,
    pub loot: bool,
}
impl Default for Rules {
    fn default() -> Self {
        Self {
            stance: Stance::Assist,
            pull: Pull::Auto,
            loot: true,
        }
    }
}
impl Rules {
    pub(crate) fn assists(self) -> bool {
        self.stance == Stance::Assist || self.pull == Pull::Leader
    }
    /// Recheck the live victim and party before an acquisition or a swing.
    /// Passive only defends itself unless the leader explicitly calls a pull.
    pub(crate) fn engages(
        self,
        me: i64,
        victim: Option<i64>,
        leader_engaged: bool,
        can_pull: bool,
    ) -> bool {
        if victim == Some(me) || leader_engaged && self.assists() {
            return true;
        }
        if self.stance == Stance::Passive {
            return false;
        }
        if victim.is_some() {
            return true;
        }
        if !can_pull {
            return false;
        }
        match self.pull {
            Pull::Member(id) => id == me,
            Pull::Auto => self.stance == Stance::Assist,
            Pull::Off | Pull::Leader => false,
        }
    }
}
#[derive(Debug, Clone)]
struct Request {
    service: Service,
    target: i64,
    until: i64,
    response: Option<Box<super::dialogue::Feedback>>,
}
#[derive(Default, Debug, Clone)]
struct Slot {
    rules: Rules,
    leader: i64,
    motion: Motion,
    hold_at: Option<(f32, f32, f32)>,
    // The roster order matters for a regroup. A role change also invalidates
    // the ordinal of every peer of that role.
    key: [(i64, u32); js::MAX_COMPANIONS],
    offset: (f64, f64),
    point: Option<(f32, f32, f32)>,
    request: Option<Request>,
    gear_ready: i64,
    policy: Option<Box<Overlay>>,
    chat_pull: Option<overlay::PullOrder>,
    support: std::collections::BTreeMap<(i64, u32), bool>,
}

#[derive(Default, Debug, Clone)]
pub(crate) struct Orders {
    by_actor: HashMap<i64, Slot>,
    next_expiry: Option<i64>,
}
impl Orders {
    pub(super) fn can_equip(&self, id: i64, now: i64) -> bool {
        self.by_actor.get(&id).is_none_or(|slot| now >= slot.gear_ready)
    }
    pub(super) fn equipped(&mut self, id: i64, leader: i64, now: i64) {
        self.get(id, leader).gear_ready = now.saturating_add(5_000);
    }
    pub(crate) fn preference(&self, id: i64, target: i64, skill: u32) -> Option<bool> {
        self.by_actor.get(&id)?.support.get(&(target, skill)).copied()
    }
    pub(in crate::game_server) fn preferences(
        &self,
        owner: i64,
        id: i64,
    ) -> impl Iterator<Item = ((i64, u32), bool)> + '_ {
        self.by_actor
            .get(&id)
            .filter(move |s| s.leader == owner)
            .into_iter()
            .flat_map(|s| s.support.iter().map(|(&key, &on)| (key, on)))
    }
    pub(in crate::game_server) fn set_preference(
        &mut self,
        owner: i64,
        id: i64,
        target: i64,
        skill: u32,
        on: Option<bool>,
    ) {
        let m = &mut self.get(id, owner).support;
        if let Some(on) = on {
            m.insert((target, skill), on);
        } else {
            m.remove(&(target, skill));
        }
    }
    pub(in crate::game_server) fn reset_support(&mut self, owner: i64, ids: &[i64]) {
        for id in ids {
            if let Some(slot) = self.by_actor.get_mut(id).filter(|s| s.leader == owner) {
                slot.support.clear()
            }
        }
    }
    pub(crate) fn forget(&mut self, id: i64) {
        self.clear_policy(id);
        for slot in self.by_actor.values_mut() {
            slot.support.retain(|&(target, _), _| target != id);
        }
        if let Some(old) = self.by_actor.remove(&id)
            && old.rules.pull == Pull::Member(id)
        {
            for slot in self.by_actor.values_mut().filter(|slot| slot.leader == old.leader) {
                slot.rules.pull = Pull::Auto;
            }
        }
    }
    pub(crate) fn rules(&self, id: i64) -> Rules {
        self.by_actor.get(&id).map(|s| Rules {
            pull: s.chat_pull.map_or(s.rules.pull, |p| p.mode),
            ..s.rules
        }).unwrap_or_default()
    }
    pub(in crate::game_server) fn set_rules(&mut self, leader: i64, ids: &[i64], rules: Rules) {
        for &id in ids {
            let s = self.get(id, leader);
            s.chat_pull = None;
            s.rules = rules;
        }
    }
    #[cfg(test)]
    pub(super) fn base_rules(&self, id: i64) -> Rules {
        self.by_actor.get(&id).map(|s| s.rules).unwrap_or_default()
    }
    pub(super) fn set_behavior(&mut self, leader: i64, ids: &[i64], stance: Stance, loot: bool) {
        for &id in ids {
            let s = self.get(id, leader);
            s.rules.stance = stance;
            s.rules.loot = loot;
        }
    }
    pub(super) fn clear_puller(&mut self, id: i64) {
        if self.next_expiry.is_some() {
            for row in self.by_actor.values_mut() {
                if row.chat_pull.is_some_and(|p| p.mode == Pull::Member(id)) {
                    row.chat_pull = None;
                }
            }
        }
        if let Some(s) = self.by_actor.get(&id)
            && s.rules.pull == Pull::Member(id)
        {
            let leader = s.leader;
            for s in self.by_actor.values_mut().filter(|s| s.leader == leader) {
                s.rules.pull = Pull::Auto;
            }
        }
    }
    fn get(&mut self, id: i64, leader: i64) -> &mut Slot {
        let slot = self.by_actor.entry(id).or_default();
        if slot.leader != leader {
            *slot = Slot {
                leader,
                ..Default::default()
            };
        }
        slot
    }
    pub(in crate::game_server::bots) fn order(&mut self, id: i64, leader: i64, motion: Motion) {
        let slot = self.get(id, leader);
        slot.motion = motion;
        slot.hold_at = None;
        slot.point = None;
    }
    pub(in crate::game_server::bots) fn request(
        &mut self,
        id: i64,
        leader: i64,
        service: Service,
        target: i64,
        now: i64,
        response: Option<Box<super::dialogue::Feedback>>,
    ) {
        self.get(id, leader).request = Some(Request {
            service,
            target,
            until: now.saturating_add(15_000),
            response,
        });
    }
    pub(crate) fn requested(&self, id: i64, kind: Service, now: u64) -> Option<i64> {
        let r = self.by_actor.get(&id)?.request.as_ref()?;
        (kind == r.service && now < r.until.max(0) as u64).then_some(r.target)
    }

    /// Transfer exactly one accepted request to the real cast. An
    /// interruption drops it along with the cast, so no later spell can
    /// confirm an old request even if target and skill are identical.
    pub(in crate::game_server::bots) fn accepted(
        &mut self,
        id: i64,
        kind: Service,
        target: i64,
        now: u64,
    ) -> Option<Box<super::dialogue::Feedback>> {
        if self.requested(id, kind, now) != Some(target) {
            return None;
        }
        self.by_actor.get_mut(&id)?.request.take()?.response
    }
    pub(crate) fn motion(&self, id: i64, now: i64) -> Motion {
        match self.by_actor.get(&id).map(|s| s.motion).unwrap_or_default() {
            Motion::Regroup { until, .. } if until <= now => Motion::Follow,
            order => order,
        }
    }
    pub(in crate::game_server) fn formation(
        &mut self,
        id: i64,
        leader: i64,
        point: Option<(f32, f32, f32)>,
    ) {
        self.get(id, leader).point = point;
    }
    pub(super) fn hold(&mut self, id: i64, leader: i64, point: (i32, i32, i32)) {
        self.get(id, leader).hold_at = Some((point.0 as f32, point.1 as f32, point.2 as f32));
    }
    pub(crate) fn held_at(&self, id: i64) -> Option<(f32, f32, f32)> {
        self.by_actor.get(&id)?.hold_at
    }
    pub(crate) fn destination(&self, id: i64) -> Option<(f32, f32, f32)> {
        self.by_actor.get(&id)?.point
    }
}

/// One bounded pass per player party. No allocations in a steady roster.
pub(in crate::game_server) fn position(
    state: &mut WorldState,
    leader: i64,
    members: &[i64],
    pos: (f32, f32, f32),
    now: i64,
) {
    let head = state
        .char_to_conn
        .get(&leader)
        .and_then(|cid| state.sessions.get(cid))
        .and_then(|s| s.actor.as_ref())
        .map_or(0, |a| a.head);
    update(&mut state.sim.living, leader, members, pos, head, now)
}

fn update(
    l: &mut LivingWorld,
    leader: i64,
    members: &[i64],
    pos: (f32, f32, f32),
    head: i32,
    now: i64,
) {
    let mut key = [(0i64, 0u32); js::MAX_COMPANIONS];
    let mut count = 0;
    for &id in members {
        if let Some(&index) = l.by_id.get(&id)
            && count < key.len()
        {
            key[count] = (id, l.bots[index].class_id);
            count += 1;
        }
    }
    if count == 0 {
        return;
    }
    let orders = &mut l.bot_visibility.orders;
    let policy = key[..count]
        .iter()
        .find_map(|(id, _)| {
            orders
                .by_actor
                .get(id)
                .filter(|s| s.leader == leader)
                .map(|s| (s.rules, s.chat_pull))
        })
        .unwrap_or_default();
    let (x, y, z) = (pos.0 as f64, pos.1 as f64, pos.2 as f64);
    let mut roles = None;
    let mut grouping = 0;
    let mut complete = true;
    for (ordinal, &(id, _)) in key[..count].iter().enumerate() {
        let bot = &l.bots[l.by_id[&id]];
        let slot = orders.get(id, leader);
        slot.rules = policy.0;
        slot.chat_pull = policy.1;
        if slot.key != key {
            let roles = roles.get_or_insert_with(|| {
                key[..count]
                    .iter()
                    .map(|(i, _)| l.bots[l.by_id[i]].role.clone())
                    .collect::<Vec<_>>()
            });
            let ids = key.map(|(id, _)| id as f64);
            let offset = js::role_formation_slot(&ids[..count], roles, Some(ordinal), false);
            slot.offset = (offset.loc_x, offset.loc_y);
            slot.key = key;
        }
        let delta = match slot.motion {
            Motion::Hold => {
                slot.point = None;
                continue;
            }
            Motion::Regroup { until, radius } if now < until => {
                let angle = std::f64::consts::TAU * ordinal as f64 / count as f64;
                grouping += 1;
                (angle.cos() * radius as f64, angle.sin() * radius as f64)
            }
            _ => {
                slot.motion = Motion::Follow;
                slot.offset
            }
        };
        let point = js::formation_position(x, y, z, delta.0, delta.1, head as f64, 1.);
        slot.point = Some((point.loc_x as f32, point.loc_y as f32, point.loc_z as f32));
        if matches!(slot.motion, Motion::Regroup { .. }) {
            complete &= (bot.loc_x as f64 - point.loc_x).hypot(bot.loc_y as f64 - point.loc_y)
                <= js::REGROUP_COMPLETE_DISTANCE;
        }
    }
    if grouping != 0 && complete {
        for &(id, _) in &key[..count] {
            if matches!(orders.motion(id, now), Motion::Regroup { .. }) {
                orders.order(id, leader, Motion::Follow);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_server::bots::bot_visibility::tests::make_test_bot;
    #[test]
    fn modes_constrain_aggro_and_assignment_is_not_inherited() {
        let mut orders = Orders::default();
        let mut rules = Rules::default();
        rules.stance = Stance::Passive;
        assert!(rules.engages(1, Some(1), false, false));
        assert!(!rules.engages(1, Some(2), true, true));
        rules.pull = Pull::Leader;
        assert!(rules.engages(1, None, true, false));
        rules.stance = Stance::Protect;
        rules.pull = Pull::Off;
        assert!(rules.engages(1, Some(2), false, false));
        assert!(!rules.engages(1, None, true, true));
        rules.pull = Pull::Member(1);
        assert!(rules.engages(1, None, false, true));
        assert!(!rules.engages(2, None, false, true));
        orders.set_rules(3, &[1, 2], rules);
        orders.forget(1);
        assert_eq!(orders.rules(2).pull, Pull::Auto);
        assert_eq!(orders.rules(2).stance, Stance::Protect);
    }
    #[test]
    fn same_role_identity_rotation_group_expiry_and_new_leader() {
        let world = crate::data_loader::LoadedWorldData::minimal_builtin();
        let mut l = LivingWorld::default();
        for id in [11, 10] {
            let mut b = make_test_bot(&world, 0, 0, 0, 0);
            b.id = id;
            b.activity = "party_companion".into();
            b.role = "healer".into();
            l.add_bot(b);
        }
        let update_all = |living: &mut LivingWorld, leader, head, now| {
            update(living, leader, &[leader, 11, 10], (0., 0., 0.), head, now)
        };
        update_all(&mut l, 1, 0, 1);
        let first = l.bot_visibility.orders.destination(10).unwrap();
        let second = l.bot_visibility.orders.destination(11).unwrap();
        assert_ne!(first, second);
        let oracle = js::formation_target(
            0.,
            0.,
            0.,
            0.,
            &[11., 10.],
            &["healer".into(), "healer".into()],
            Some(1),
            false,
            0.,
            2,
        );
        assert_eq!(
            (first.0, first.1),
            (oracle.loc_x as f32, oracle.loc_y as f32)
        );
        update_all(&mut l, 1, 16384, 2);
        assert_eq!(
            l.bot_visibility.orders.destination(10),
            Some((-first.1, first.0, 0.))
        );
        for id in [10, 11] {
            l.bot_visibility.orders.order(
                id,
                1,
                Motion::Regroup {
                    until: 16,
                    radius: 120,
                },
            );
        }
        update_all(&mut l, 1, 0, 10);
        assert_eq!(
            l.bot_visibility.orders.destination(11),
            Some((120., 0., 0.))
        );
        assert_eq!(
            l.bot_visibility.orders.destination(10),
            Some((-120., 0., 0.))
        );
        l.bots[0].loc_x = 120;
        update_all(&mut l, 1, 0, 11);
        assert_ne!(l.bot_visibility.orders.motion(11, 11), Motion::Follow);
        l.bots[1].loc_x = -120;
        update_all(&mut l, 1, 0, 12);
        assert_eq!(l.bot_visibility.orders.motion(11, 12), Motion::Follow);
        l.bot_visibility.orders.order(
            11,
            1,
            Motion::Regroup {
                until: 16,
                radius: 120,
            },
        );
        update_all(&mut l, 1, 0, 16);
        assert_eq!(l.bot_visibility.orders.motion(11, 16), Motion::Follow);
        l.bot_visibility.orders.order(10, 1, Motion::Hold);
        update_all(&mut l, 1, 0, 20);
        assert_eq!(l.bot_visibility.orders.destination(10), None);
        update_all(&mut l, 2, 0, 21);
        assert_eq!(l.bot_visibility.orders.motion(10, 21), Motion::Follow);
    }
}
