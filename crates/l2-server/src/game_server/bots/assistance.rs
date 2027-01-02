//! Predict reinforcements before committing to a hunt. Conservatively count
//! helpers even when a wall or their temporary spawn grace could prevent it.
//! The authoritative combat path checks both again when the hit actually lands.
use crate::game_server::npc_world::NpcInstance;
use l2_hot_world_core::aggro_rules::SOCIAL_ASSIST_MAX_Z_DIFFERENCE;

pub(super) fn may_help(victim: &NpcInstance, other: &NpcInstance, xy: f64, dz: f64) -> bool {
    let Some(bp) = victim.blueprint.as_ref() else {
        return false;
    };
    other.id != victim.id
        && !other.dead
        && other.combat.is_none()
        && other.template.is_attackable()
        && !bp.clan_name.is_empty()
        && bp.help_radius > 0.
        && xy <= bp.help_radius
        && dz.abs() <= SOCIAL_ASSIST_MAX_Z_DIFFERENCE
        && other
            .blueprint
            .as_ref()
            .is_some_and(|b| b.clan_name == bp.clan_name)
}
