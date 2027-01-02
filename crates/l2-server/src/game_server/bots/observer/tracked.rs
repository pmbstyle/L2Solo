//! Project only actors currently tracked in the C4 world. Use one local
//! radius query per actor and recycle the workspace across the visible set.
use super::super::companions::orders::{Motion, Stance};
use super::super::living_world::BotState;
use super::{BotRow, WorldState};
use crate::observer::bot_row::{Active, Leader, Nearby, Species, Target};
use l2_bot_ai_core::combat_policy::rest_limits;
use l2_bot_party_core::bot_status_brain::{
    StatusClassifyInput, bot_status_classify, bot_status_distance_xy, bot_status_ratio,
};
use l2_bot_party_core::hunt_combat::{MAX_LEVEL_ADVANTAGE, MIN_LEVEL_GAP};
use l2_hot_world_core::FLAG_MOVING;

pub(super) fn fill(s: &WorldState, world: &super::LoadedWorldData, rows: &mut [BotRow]) {
    let l = &s.sim.living;
    let vis = &l.bot_visibility;
    let mut scan = Scan::default();
    let now = s.epoch_now_ms();
    for id in vis.active_ids() {
        let Some(&i) = l.by_id.get(&id) else { continue };
        let row = &mut rows[i];
        let b = &l.bots[i];
        let p = vis.pve.get(&id);
        let mut moving = false;
        if let Some(pos) = s.hot_world.get_entity(id as u32) {
            row.locate(
                world,
                pos.x.round() as i32,
                pos.y.round() as i32,
                pos.z.round() as i32,
            );
            moving = pos.flags & FLAG_MOVING != 0;
        }
        moving |= vis.walking_to_point(id, row.loc_x, row.loc_y);
        let target = target(s, row);
        let plan = if p.is_some_and(|p| p.resting) {
            "resting"
        } else if b.activity == "party_companion" {
            "following"
        } else {
            &b.activity
        };
        let leader = match &row.leader {
            Some(Leader::Bot(slot)) => Some(l.bots[*slot].id),
            Some(Leader::Player(v)) => Some(v.0),
            None => None,
        };
        let stance = match &row.leader {
            Some(Leader::Bot(_)) => Some("shared_hunt"),
            Some(Leader::Player(_)) => Some(match vis.orders.rules(id).stance {
                Stance::Assist => "assist",
                Stance::Protect => "protect",
                Stance::Passive => "passive",
            }),
            _ => None,
        };
        let limits = rest_limits(false, false);
        let low_hp = bot_status_ratio(b.hp, b.max_hp) < limits.hp;
        let low_mp = bot_status_ratio(b.mp, b.max_mp) < limits.mp
            && b.profile
                .as_ref()
                .is_some_and(|p| p.tactics.sits_for_mana(false));
        let defend = !row.dead && vis.defending(id);
        let status = bot_status_classify(&StatusClassifyInput {
            hp: b.hp,
            max_hp: b.max_hp,
            mp: b.mp,
            max_mp: b.max_mp,
            base_run_spd: 0.,
            collective_run_spd: 0.,
            dead: row.dead,
            has_pvp_defense: defend,
            pvp_defense_action: defend.then(|| "fight".into()),
            has_clan_hall_visit: b.errand.as_ref().is_some_and(|e| e.is_hall_visit()),
            plan: Some(plan.into()),
            resume_after_buff_reason: None,
            has_target: target.is_some() || b.observing_raid.is_some(),
            bot_stay: vis.orders.motion(id, now) == Motion::Hold,
            needs_rest_both: low_hp || low_mp,
            needs_rest_hp: low_hp,
            needs_rest_mp: low_mp,
            stuck_ticks: f64::from(b.move_stalled_samples),
            leader_distance: leader.and_then(|id| distance(s, row, id)).unwrap_or(0.),
            no_target_ticks: p.map_or(0., |p| f64::from(p.empty_scans)),
            debuff_remaining_ms: vec![],
        });
        let nearby = scan.read(s, row, b, target.as_ref());
        row.active = Some(Box::new(Active {
            mode: status.mode,
            intent: status.intent,
            blockers: status.blockers,
            moving: !row.dead && moving,
            towards: !row.dead && moving,
            stuck_ticks: b.move_stalled_samples,
            target,
            nearby,
            field: l.hunt_index.saved(&l.spots, &b.spot_id).map(|s| {
                let h = &s.habitat;
                (h.band.min, h.band.max, h.density)
            }),
            stance,
        }));
    }
}

fn distance(s: &WorldState, r: &BotRow, id: i64) -> Option<f64> {
    let pos = s.hot_world.get_entity(u32::try_from(id).ok()?)?;
    Some(bot_status_distance_xy(
        r.loc_x.into(),
        r.loc_y.into(),
        pos.x.into(),
        pos.y.into(),
    ))
}

fn target(s: &WorldState, r: &BotRow) -> Option<Target> {
    if r.dead || r.observing_raid.is_some() {
        return None;
    }
    let l = &s.sim.living;
    let v = &l.bot_visibility;
    let (id, kind, category, name) = if let Some(id) = v.opponent(r.id) {
        if let Some(&i) = l.by_id.get(&id) {
            (id, "bot", "user", l.bots[i].name.clone())
        } else {
            let actor = s.sessions.get(s.char_to_conn.get(&id)?)?.actor.as_ref()?;
            (id, "player", "user", actor.name.clone())
        }
    } else {
        let id = v.pve.get(&r.id)?.target_npc_id?;
        let npc = s.npc_world.npcs.get(&id)?;
        (i64::from(id), "npc", "npc", npc.template.name.clone())
    };
    Some(Target {
        id,
        kind,
        category,
        name,
        distance: distance(s, r, id)
            .filter(|d| *d > 0.)
            .map(|d| d.round() as i64),
    })
}

#[derive(Default)]
struct Scan<'a> {
    ids: Vec<u32>,
    species: Vec<(&'a str, usize)>,
}

fn protected(s: &WorldState, id: u32) -> bool {
    s.npc_world
        .minion_leader_by_npc
        .get(&id)
        .and_then(|boss| s.npc_world.npcs.get(boss))
        .is_some_and(|boss| boss.template.raid_boss)
}

impl<'a> Scan<'a> {
    fn read(
        &mut self,
        s: &'a WorldState,
        r: &BotRow,
        b: &BotState,
        target: Option<&Target>,
    ) -> Nearby {
        let l = &s.sim.living;
        let mut near = Nearby::default();
        self.species.clear();
        s.aoi_grid
            .query_radius_into(r.loc_x.into(), r.loc_y.into(), 1500., &mut self.ids);
        for &id in &self.ids {
            let actor = i64::from(id);
            if actor == r.id {
                continue;
            }
            if let Some(n) = s.npc_world.npcs.get(&id) {
                if n.dead || !n.template.is_attackable() || n.template.raid_boss || protected(s, id)
                {
                    continue;
                }
                near.attackable_npcs += 1;
                let gap = f64::from(n.template.level) - f64::from(b.level);
                if (MIN_LEVEL_GAP..=MAX_LEVEL_ADVANTAGE).contains(&gap) {
                    near.eligible_attackable_npcs += 1
                }
                let name = n.template.name.as_str();
                if let Some((_, n)) = self.species.iter_mut().find(|(k, _)| *k == name) {
                    *n += 1
                } else {
                    self.species.push((name, 1))
                }
            } else if let Some(&i) = l.by_id.get(&actor) {
                near.friendly_bots += 1;
                near.hostile_players += usize::from(l.bots[i].karma > 0);
            } else if let Some(a) = s
                .char_to_conn
                .get(&actor)
                .and_then(|c| s.sessions.get(c))
                .and_then(|p| p.actor.as_ref())
            {
                near.real_players += 1;
                near.hostile_players += usize::from(a.karma > 0);
            }
        }
        if b.activity == "hunting"
            && let Some(n) = target
                .filter(|t| t.kind == "npc")
                .and_then(|t| s.npc_world.npcs.get(&(t.id as u32)))
            && !n.dead
            && n.template.is_attackable()
            && !n.template.raid_boss
            && !protected(s, n.id)
        {
            near.attackable_npcs = near.attackable_npcs.max(1);
            near.eligible_attackable_npcs = near.eligible_attackable_npcs.max(1);
        }
        self.species
            .sort_unstable_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        near.attackable_npc_names = self
            .species
            .iter()
            .take(3)
            .map(|&(name, count)| Species {
                name: name.into(),
                count,
            })
            .collect();
        near
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_server::{
        bots::{bot_visibility::seed_bot_with_tracked_cp_for_test, observer::rows, profile},
        clan::tests::setup_clan_runtime,
        teleport::tests::spawn_npc_in_world,
    };
    use crate::persistence::{ItemRecord, item_value::InventoryValue};
    use serde_json::json;

    #[test]
    fn visible_target_motion_and_c4_gear_do_not_leak_when_a_row_is_recycled() {
        let (_dir, rt) = setup_clan_runtime("observer-active");
        let w = &rt.world_data;
        let mut s = rt.state.lock().unwrap();
        let id = 52001i64;
        seed_bot_with_tracked_cp_for_test(w, &mut s, id as u32, 5, 120., 120., 0., 0.);
        let (x, y, z) = (-90450, 248250, -3568);
        let npc = spawn_npc_in_world(w, &mut s, 5198, x + 60, y + 80, z);
        let dead = spawn_npc_in_world(w, &mut s, 5198, x, y + 5, z);
        s.npc_world.npcs.get_mut(&dead).unwrap().dead = true;
        spawn_npc_in_world(w, &mut s, 5198, x + 1501, y, z);
        assert!(
            s.hot_world
                .set_destination(id as u32, (x + 100) as f32, y as f32, z as f32, 120.)
        );
        let item = |id, self_id, equipped, amount, slot| ItemRecord {
            id,
            self_id,
            equipped,
            amount,
            slot,
            class1: 0,
            class2: 0,
            enchant: 11,
            name: String::new(),
        };
        let weapon = item(1, 2369, true, 2, 7);
        let price = w.static_world.get_item(2369).unwrap().price.round() as i64;
        assert!(price > 0);
        let items = vec![
            weapon,
            item(2, 2369, false, 1, 0),
            item(3, 57, false, 300, 0),
            item(4, 57, false, -50, 0),
            item(5, u32::MAX, true, 1, 1),
        ];
        let value = InventoryValue::of(w, &items);
        assert_eq!(
            value,
            InventoryValue {
                adena: 300,
                equipment: price
            }
        );
        let bot = &mut s.sim.living.bots[0];
        profile::refresh(
            bot,
            w,
            profile::Kit {
                items: items[..2].to_vec(),
                skills: vec![],
            },
            &[],
            true,
        );
        bot.move_stalled_samples = 3;
        bot.karma = 47;
        s.sim
            .living
            .bot_visibility
            .pve
            .entry(id)
            .or_default()
            .target_npc_id = Some(npc);
        let mut buffer = vec![BotRow::default()];
        rows::fill(&s, w, &mut buffer);
        let a = buffer[0].json(1, &buffer);
        assert_eq!(a["equipmentValue"], price);
        assert_eq!(a["isPk"], true);
        assert_eq!(a["intent"], "fight_target");
        assert_eq!(a["target"]["name"], s.npc_world.npcs[&npc].template.name);
        assert_eq!(a["target"]["distance"], 100);
        assert_eq!(a["target"]["type"], "npc");
        assert_eq!(
            a["movement"],
            json!({"moving":true,"towards":true,"stuckTicks":3})
        );
        assert_eq!(a["blockers"], json!(["stuck"]));
        assert_eq!(a["nearby"]["attackableNpcs"], 1);
        assert_eq!(a["nearby"]["eligibleAttackableNpcs"], 1);
        assert_eq!(a["nearby"]["attackableNpcNames"][0]["count"], 1);
        // Native hunt motion steps the actor itself without an interpolated
        // velocity. A just-reached leg must stop even before the next scan.
        assert!(s.hot_world.stop_movement(id as u32));
        s.sim.living.bot_visibility.set_tracked_pos_and_target(
            id,
            (x, y, z),
            Some((x + 50, y, z)),
            0,
        );
        rows::fill(&s, w, &mut buffer);
        assert_eq!(buffer[0].json(1, &buffer)["movement"]["moving"], true);
        assert!(
            s.hot_world
                .set_position(id as u32, (x + 50) as f32, y as f32, z as f32)
        );
        rows::fill(&s, w, &mut buffer);
        let arrived = buffer[0].json(1, &buffer);
        assert_eq!(arrived["movement"]["moving"], false);
        assert_eq!(arrived["movement"]["towards"], false);
        let bot = &mut s.sim.living.bots[0];
        bot.dead = true;
        bot.karma = 0;
        bot.phase = "cold".into();
        // Same XY, two different floors. The entrance is only a map hint.
        (bot.loc_x, bot.loc_y, bot.loc_z) = (48000, 240000, -3791);
        bot.spot_id = "elven_hall".into();
        bot.profile = None;
        bot.extra_stats
            .insert("nativeCityStore".into(), json!({"name":"Dealer"}));
        s.sim.living.bot_visibility.clear();
        rows::fill(&s, w, &mut buffer);
        let b = buffer[0].json(2, &buffer);
        assert_eq!(b["area"]["id"], "elven_ruins");
        assert_eq!(b["area"]["mapAnchor"]["locX"], -113329);
        assert_eq!(b["spot"]["name"], "Elven Ruins");
        assert_eq!(b["region"], "Elven Ruins");
        assert_eq!(b["loc"]["locX"], 48000);
        assert_eq!(b["isPk"], false);
        assert_eq!(b["staticService"], true);
        assert_eq!(b["blockers"], json!(["dead"]));
        assert_eq!(b["intent"], "background_resolve");
        assert_eq!(
            b["movement"],
            json!({"moving":false,"towards":false,"stuckTicks":0})
        );
        assert!(b["nearby"].is_null() && b["target"].is_null());
        assert_eq!(b["equipmentValue"], 0);
        assert_eq!(b["activeActor"], false);
        let bot = &mut s.sim.living.bots[0];
        bot.extra_stats.clear();
        bot.dead = false;
        bot.phase = "warm".into();
        bot.loc_z = -3790;
        bot.current_region = "Coast".into();
        rows::fill(&s, w, &mut buffer);
        let c = buffer[0].json(3, &buffer);
        assert_eq!(c["intent"], "background_active");
        assert_eq!(c["staticService"], false);
        assert!(c["area"].is_null());
        assert_eq!(c["region"], "Coast");
        assert_eq!(c["blockers"], json!([]));
    }
}
