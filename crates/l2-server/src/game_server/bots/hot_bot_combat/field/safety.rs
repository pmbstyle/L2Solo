//! Compile the local roster once per search. The same matchup core as
//! BotTargetMatchup.pullVerdict evaluates the carry cost of a social pull.
mod neighbours;

use super::*;
use crate::{
    data_loader::NpcTemplate,
    game_server::bots::{
        living_world::BotState,
        matchup::{npc, pet_profile, profile},
    },
};
use l2_matchup_core::{CompiledProfileSet, NpcCatalog, SOLO_GATE_MARGIN, VitalsOverride};

/// Only evaluated when an owner can actually begin a long recast under fire.
pub(in crate::game_server::bots) fn wins_alone(
    world: &LoadedWorldData,
    b: &BotState,
    hp: f64,
    mp: f64,
    t: &NpcTemplate,
    remaining: f64,
) -> bool {
    let Some(owner) = profile(b, hp, mp) else {
        return false;
    };
    let Ok(side) = CompiledProfileSet::new(vec![owner], None) else {
        return false;
    };
    let target = npc(world, t);
    side.eval_solo_survival_npc(
        &target,
        1.,
        1.,
        target.p_atk,
        target.p_atk,
        false,
        remaining.max(1.),
        true,
        SOLO_GATE_MARGIN,
        &VitalsOverride::full(),
        None,
    )
    .eligible
}
pub(in crate::game_server::bots::hot_bot_combat) struct Gate {
    members: CompiledProfileSet,
    catalog: NpcCatalog,
    pack: Option<neighbours::Pack>,
}
impl Gate {
    pub(in crate::game_server::bots::hot_bot_combat) fn new(
        world: &LoadedWorldData,
        state: &WorldState,
        id: i64,
    ) -> Option<Self> {
        let l = &state.sim.living;
        let order = l.bot_visibility.field_orders.get(&id);
        let team = match order {
            Some(_) => l.hunting_party(id)?,
            None => std::slice::from_ref(&id),
        };
        let now = state.epoch_now_ms().max(0) as u64;
        let mut members = Vec::with_capacity(team.len());
        for b in team.iter().filter_map(|&m| {
            let &i = l.by_id.get(&m)?;
            let b = &l.bots[i];
            if let Some(order) = order {
                let peer = l.bot_visibility.field_orders.get(&m)?;
                if peer.leader != order.leader
                    || distance(order.at, (b.loc_x, b.loc_y, b.loc_z)) > PULL_RADIUS
                {
                    return None;
                }
            }
            Some(b)
        }) {
            if let Some(owner) = profile(b, b.hp, b.mp) {
                members.push(owner);
                if let Some(pet) = pet_profile(world, b, now) {
                    members.push(pet)
                }
            }
        }
        let pair = (members.len() == 2 && members[1].servitor).then_some((0, 1));
        if members.is_empty() {
            return None;
        }
        Some(Self {
            members: CompiledProfileSet::new(members, pair).ok()?,
            catalog: NpcCatalog::default(),
            pack: None,
        })
    }

    pub(in crate::game_server::bots::hot_bot_combat) fn accepts(
        &mut self,
        world: &LoadedWorldData,
        state: &WorldState,
        id: u32,
        nearby: &[u32],
    ) -> bool {
        let Some(n) = state.npc_world.npcs.get(&id) else {
            return false;
        };
        let t = &n.template;
        if self.catalog.read_view().get(t.self_id).is_none() {
            self.catalog.register(t.self_id, npc(world, t));
        }
        let pull = self.pack
            .get_or_insert_with(|| neighbours::Pack::new(world, state, nearby))
            .size(state, n);
        self.can_hunt(t.self_id, pull)
    }

    pub(super) fn can_hunt(&mut self, mob: u32, pull: u64) -> bool {
        self.members
            .npc_verdict(&self.catalog, mob, pull, true, 0)
            .can_hunt
    }
}

#[cfg(test)]
mod servitor_tests {
    use super::*;
    use crate::game_server::bots::hot_bot_combat::fixtures::hunter;
    use crate::game_server::{bots::profile, teleport::tests::setup_runtime};
    #[test]
    fn solo_predictions_use_only_a_castable_pet_or_a_real_survivor() {
        let (_dir, r) = setup_runtime();
        let w = &r.world_data;
        let mut s = r.state.lock().unwrap();
        s.sim.manual_now_ms = Some(1_000);
        s.sim.epoch_origin_ms = 0;
        let id = hunter(&r, &mut s, 0, 312);
        let b = &mut s.sim.living.bots[0];
        b.class_id = 14;
        let mut gear = b.profile.take().unwrap().kit;
        gear.skills = vec![(1276, 1, false), (1127, 2, false)];
        profile::refresh(b, w, gear, &[], true);
        b.hp = b.max_hp;
        b.mp = b.max_mp;
        let spell = b
            .profile
            .as_ref()
            .unwrap()
            .tactics
            .servitors
            .as_ref()
            .unwrap()
            .calls[0];
        let gate = Gate::new(w, &s, id).unwrap();
        assert_eq!(gate.members.owners_count, 1);
        assert_eq!(gate.members.pair, Some((0, 1)));
        let pet = &gate.members.profiles[1];
        assert!(pet.summon_cast_sec > 0. && pet.servitor && !pet.solo_damage_receiver);
        assert_eq!(
            pet.pet_sustain.unwrap().owner_mp,
            s.sim.living.bots[0].mp - spell.mp
        );
        s.sim.living.bots[0].buffs.reserve(spell.id, 1000, 120_000);
        assert_eq!(Gate::new(w, &s, id).unwrap().members.profiles.len(), 1);
        let mut life = crate::game_server::bots::servitors::Life::begin(w, spell, 1000).unwrap();
        life.hp = 42.;
        s.sim.manual_now_ms = Some(life.arrives as u64);
        s.sim.living.bots[0].servitor = Some(life);
        let gate = Gate::new(w, &s, id).unwrap();
        let p = &gate.members.profiles[1];
        assert_eq!((p.summon_cast_sec, p.hp_effective), (0., 42.));
    }
}
