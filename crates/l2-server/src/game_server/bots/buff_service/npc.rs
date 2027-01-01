//! A visible visit emits packets from the live NPC object. The persisted
//! effect keeps its stable template source across object-ID changes.
use crate::game_server::{OutboundCmd, WorldState, aoi};
use l2_c4_protocol::game_responses::{encode_magic_skill_launched, encode_skill_started};

pub(super) struct Launch {
    target: i64,
    npc: u32,
    id: u32,
    rank: i32,
}

impl super::Service {
    pub(in crate::game_server::bots) fn npc_cast(
        &mut self,
        target: i64,
        npc: u32,
        id: u32,
        rank: i32,
    ) {
        self.npc_casts.push(Launch {
            target,
            npc,
            id,
            rank,
        });
    }
}

pub(in crate::game_server::bots) fn publish(state: &mut WorldState, out: &mut Vec<OutboundCmd>) {
    if state.sim.living.services.npc_casts.is_empty() {
        return;
    }
    let mut queue = std::mem::take(&mut state.sim.living.services.npc_casts);
    for cast in queue.drain(..) {
        let Some(to) = state.hot_world.get_entity(cast.target as u32) else {
            continue;
        };
        state.aoi_scratch_ids.clear();
        state.aoi_grid.query_radius_into(
            to.x.into(),
            to.y.into(),
            400.,
            &mut state.aoi_scratch_ids,
        );
        let Some((id, p)) = state.aoi_scratch_ids.iter().find_map(|&id| {
            let n = state.npc_world.npcs.get(&id)?;
            if n.dead || n.template.self_id != cast.npc {
                return None;
            }
            let p = state.hot_world.get_entity(id)?;
            ((p.z - to.z).abs() <= 300.).then_some((id, p))
        }) else {
            continue;
        };
        let packet = encode_skill_started(
            id as i32,
            cast.target as i32,
            cast.id as i32,
            cast.rank,
            0,
            0,
            p.x.round() as i32,
            p.y.round() as i32,
            p.z.round() as i32,
        );
        aoi::broadcast_to_npc_viewers(state, id, None, &packet, out);
        let landed = encode_magic_skill_launched(
            id as i32,
            cast.id as i32,
            cast.rank,
            &[cast.target as i32],
        );
        aoi::broadcast_to_npc_viewers(state, id, None, &landed, out);
    }
    state.sim.living.services.npc_casts = queue;
}
