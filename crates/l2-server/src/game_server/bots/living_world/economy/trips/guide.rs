//! A C4 Newbie Guide is an actual visit. The bot stays off combat clocks
//! during both legs and the blessing is granted only at the guide.
use super::*;
use crate::game_server::{admin, bots::buffs};
use l2_bot_ai_planning_core::clan_quest_buffs as rules;

const BLESSINGS: [(u32, i32); 3] = [(1204, 2), (1040, 3), (1086, 2)];
pub(super) fn destination(b: &BotState, now: i64) -> Option<(u32, Point)> {
    if b.party_id.is_some()
        || b.level > rules::NEWBIE_GUIDE_MAX_LEVEL as i32
        || b.dead
        || b.hp <= 0.
        || !matches!(b.activity.as_str(), "hunting" | "resting")
        || b.observing_raid.is_some()
        || b.errand.is_some()
        || is_seated_bot(b)
        || !b.can_renew(now.max(0) as u64)
        || b.hunt.as_ref().is_some_and(|h| h.engaged())
        || !rules::newbie_eligible(b.level.into(), b.karma as f64, b.phase == "hot")
    {
        return None;
    }
    let (x, y) = (b.loc_x as f64, b.loc_y as f64);
    let g = &rules::GUIDES[rules::closest_guide_index(x, y)];
    rules::guide_in_reach(x, y, Some((g.loc_x, g.loc_y))).then_some((
        g.npc_self_id,
        (g.loc_x as i32, g.loc_y as i32, g.loc_z as i32),
    ))
}

fn walk(b: &BotState, goal: Point) -> Route {
    // JS ColdGuideVisit charges a round trip at 120 units/s. Split it
    // evenly into two legs, so a player can see the uncompleted walk.
    let duration = ((distance(b, goal) / 60.).ceil() as i64)
        .saturating_mul(500)
        .max(500);
    Route {
        via: None,
        duration,
    }
}

pub(super) fn start(b: &mut BotState, id: u32, at: Point, now: i64) -> bool {
    if !depart(b, at, Some(Seller::Guide { guide: id }), walk(b, at), now) {
        return false;
    }
    b.buffs.declined = true;
    true
}

pub(super) fn arrive(world: &LoadedWorldData, l: &mut LivingWorld, idx: usize, id: u32, now: i64) {
    let b = &mut l.bots[idx];
    let source = rules::GUIDES.iter().find(|g| g.npc_self_id == id);
    let mut applied = 0;
    if !b.dead
        && b.hp > 0.
        && b.party_id.is_none()
        && b.observing_raid.is_none()
        && rules::newbie_eligible(b.level.into(), b.karma as f64, b.phase == "hot")
        && let Some(g) = source
        && near(b, (g.loc_x as i32, g.loc_y as i32, g.loc_z as i32))
    {
        let clock = now.max(0) as u64;
        for (skill, rank) in BLESSINGS {
            let Some(mut effect) = admin::build_admin_buff_effect(world, skill, rank, clock) else {
                continue;
            };
            effect.source_id = id;
            effect.expires_at_ms = Some(clock.saturating_add(rules::BUFF_DURATION_MS as u64));
            if !b.buffs.receive(effect, clock) {
                continue;
            }
            applied += 1;
            if b.phase == "hot" {
                l.services.npc_cast(b.id, id, skill, rank);
            }
        }
    }
    if applied > 0 {
        l.work.guide_blessings += applied;
        buffs::recompute(b, world);
        l.bot_visibility.invalidate_stats(b.id);
    } else {
        l.work.guide_misses += 1;
    }
    if b.observing_raid.is_some() {
        leave_shop(b, now);
        return;
    }
    let goal = (b.spot_x, b.spot_y, b.spot_z);
    depart(b, goal, None, walk(b, goal), now);
}

impl BotState {
    pub(in crate::game_server::bots) fn guide_available(&self, at: i64) -> bool {
        destination(self, at).is_some()
    }
}
