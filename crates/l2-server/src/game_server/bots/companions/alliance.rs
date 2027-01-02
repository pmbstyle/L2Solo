//! Couriers assigned by a player clan leader.
use super::*;

pub(in crate::game_server) fn candidates(
    s: &WorldState,
    leader: i64,
    clan: i64,
    out: &mut Vec<(i64, String)>,
) {
    let living = &s.sim.living;
    for b in &living.bots {
        if b.clan_id == clan
            && b.id != leader
            && !s.char_to_conn.contains_key(&b.id)
            && matches!(
                b.activity.as_str(),
                "hunting" | "party_companion" | "resting" | "idle" | "town"
            )
            && b.afk_shop.is_none()
            && !living.bot_visibility.is_retaliating(b.id)
            && s.sim
                .parties
                .group_for_char(b.id)
                .is_none_or(|(_, g)| g.roster.leader() == leader)
            && !b.dead
            && b.hp > 0.
            && b.errand.is_none()
            && !b.on_ambition()
            && !b.clan_duty()
            && !living.services.booked(b.id)
            && b.observing_raid.is_none()
            && !super::super::living_world::is_seated_bot(b)
        {
            out.push((b.id, b.name.clone()));
        }
    }
}
