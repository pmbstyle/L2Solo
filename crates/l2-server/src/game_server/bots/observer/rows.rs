//! Populate recycled immutable observer rows, then apply the sparse actor
//! and party overlays by slot. Never scan player groups for each hunter.
use super::super::living_world::BotState;
use super::*;
use crate::game_server::observer_bridge::{player_party_id, race_name};
use crate::observer::bot_row::{CombatRow, Leader};
use l2_bot_party_core::bot_status_brain::bot_status_ratio;
use rayon::prelude::*;

pub(super) fn fill(
    state: &WorldState,
    world: &LoadedWorldData,
    rows: &mut [BotRow],
) -> (usize, usize) {
    let living = &state.sim.living;
    let leader_slot = living.hunt_leader_slots();
    let project = |(row, bot): (&mut BotRow, &BotState)| {
        let hp_pct = (bot_status_ratio(bot.hp, bot.max_hp) * 100.0).round();
        let mp_pct = (bot_status_ratio(bot.mp, bot.max_mp) * 100.0).round();
        if row.class_id != bot.class_id || row.class_name.is_empty() {
            row.class_name = class_name(world, bot.class_id as i32);
        }
        row.id = bot.id;
        row.name.clone_from(&bot.name);
        row.phase.clone_from(&bot.phase);
        row.activity.clone_from(&bot.activity);
        row.role.clone_from(&bot.role);
        row.level = bot.level;
        row.class_id = bot.class_id;
        row.race = bot.race;
        row.exp = bot.exp;
        row.adena = bot.adena;
        row.equipment_value = bot.profile.as_ref().map_or(0, |p| p.equipment_value);
        row.home_region.clone_from(&bot.home_region);
        row.current_region.clone_from(&bot.current_region);
        row.locate(world, bot.loc_x, bot.loc_y, bot.loc_z);
        row.spot_id.clone_from(&bot.spot_id);
        row.mob_id = bot.mob_id;
        row.mob_name.clone_from(&bot.mob_name);
        row.hp = bot.hp;
        row.max_hp = bot.max_hp;
        row.mp = bot.mp;
        row.max_mp = bot.max_mp;
        row.observing_raid = bot.observing_raid;
        row.party_id.clone_from(&bot.party_id);
        row.leader = leader_slot(bot).map(Leader::Bot);
        row.active = None;
        row.dead = bot.dead || bot.activity == "dead";
        row.karma = bot.karma;
        row.static_service = super::super::companions::invite::static_service(bot);
        row.clan_id = bot.clan_id;
        row.merchant_title.clone_from(&bot.merchant_title);
        row.kills = bot.kills;
        row.deaths = bot.deaths;
        row.town.clone_from(&bot.town);
        row.hp_pct = hp_pct;
        row.mp_pct = mp_pct;
        row.race_name = race_name(bot.race);
        row.combat = bot.profile.as_ref().map(|p| CombatRow {
            p_atk: p.stats.p_atk,
            m_atk: p.stats.m_atk,
            p_def: p.stats.p_def,
            m_def: p.stats.m_def,
            accuracy: p.accuracy,
            evasion: p.evasion,
            crit_rate: p.stats.crit_rate,
            atk_spd: p.atk_spd,
            cast_spd: p.cast_spd,
            max_cp: p.max_cp,
            hp_regen: p.hp_regen,
            mp_regen: p.mp_regen,
        });
        (
            usize::from(bot.phase == "hot"),
            usize::from(bot.merchant_title.is_some()),
        )
    };
    let sum = |(hot, sellers): (usize, usize), (a, b)| (hot + a, sellers + b);
    let counts = if rows.len() >= 1024 {
        // Bound the number of splits even on large machines.
        let grain = rows.len().div_ceil(16).max(512);
        rows.par_iter_mut()
            .zip(living.bots.par_iter())
            .with_min_len(grain)
            .map(project)
            .reduce(|| (0, 0), sum)
    } else {
        rows.iter_mut()
            .zip(&living.bots)
            .map(project)
            .fold((0, 0), sum)
    };
    for (pid, g) in state.sim.parties.observer_groups() {
        let leader = g.roster.leader();
        for id in g.roster.members() {
            if let Some(&slot) = living.by_id.get(id) {
                let r = &mut rows[slot];
                r.party_id = Some(player_party_id(pid));
                r.leader = Some(Leader::Player(Box::new((
                    leader,
                    g.names.get(&leader).cloned().unwrap_or_default(),
                ))));
            }
        }
    }
    super::tracked::fill(state, world, rows);
    counts
}

#[cfg(test)]
#[test]
fn projection_overlays_real_teams_without_retaining_old_roles_or_changing_slot_order() {
    use crate::game_server::{
        bots::{
            bot_visibility::tests::make_test_bot,
            living_world::{SimClan, SimParty},
        },
        clan::tests::{setup_clan_runtime, spawn_clan_player},
        observer_bridge::build_players,
    };
    let (_dir, rt) = setup_clan_runtime("observer-teams");
    let mut s = rt.state.lock().unwrap();
    let me = spawn_clan_player(&rt, &mut s, 1, "look", "Leader", 5);
    let a = me + 101;
    let b = a + 1;
    let c = b + 1;
    let pid = s
        .sim
        .parties
        .insert_test_party(me, 0, &[(me, "Leader"), (a, "Ally")]);
    s.sessions.get_mut(&1).unwrap().party_id = Some(pid);
    let key = "native_party_108";
    let l = &mut s.sim.living;
    for index in 0..1031 {
        let mut bot = make_test_bot(&rt.world_data, 0, 100, 110, 200);
        bot.id = a + index;
        bot.name = if index == 0 {
            "Ally".into()
        } else {
            format!("Scout{index}")
        };
        if index == 0 {
            bot.activity = "party_companion".into();
        }
        if matches!(index, 1 | 2) {
            bot.party_id = Some(key.into());
        }
        if index > 2 {
            bot.phase = "cold".into();
        }
        l.add_bot(bot);
    }
    l.bot_visibility.insert_test_tracked(a);
    l.parties.push(SimParty {
        id: key.into(),
        members: vec![c, b],
    });
    l.index_parties();
    l.clans.push(SimClan {
        id: 1,
        name: "March".into(),
        level: 3,
        leader_id: c,
        members: vec![b, 0, c],
        founded_at: 0,
        at_war_with: vec![],
    });
    let players = build_players(&s, &rt.world_data, 101);
    let mut overlay = collect_observer_overlay(&s, &rt.world_data, 101);
    assert_eq!(
        players[0]["party"],
        json!({"id":player_party_id(pid),"isLeader":true, "leaderId":me, "leader":{"id":me,"name":"Leader","kind":"player"}})
    );
    let rows = &mut overlay.bots;
    assert_eq!(
        rows[0].party_id.as_deref(),
        players[0]["party"]["id"].as_str()
    );
    assert!(rows[0].active.is_some());
    let member = rows[0].json(101, rows);
    assert_eq!(member["party"]["leader"], players[0]["party"]["leader"]);
    assert_eq!(member["party"]["isLeader"], false);
    assert_eq!(rows[1].party_id.as_deref(), Some(key));
    let scout = rows[1].json(101, rows);
    assert_eq!(scout["party"]["isLeader"], false);
    assert_eq!(scout["party"]["leaderId"], c);
    assert_eq!(scout["party"]["leader"]["name"], "Scout2");
    assert_eq!(rows[2].json(101, rows)["party"]["isLeader"], true);
    assert_eq!(overlay.bot_clan_rows, vec![vec![1, 2]]);
    assert_eq!(overlay.bot_clans[0]["memberCount"], 2);
    assert_eq!(overlay.hot_bots, 3);
    assert_eq!(rows.last().unwrap().id, a + 1030);
    s.sim.living.bots[2].party_id = None;
    fill(&s, &rt.world_data, rows);
    assert!(
        rows[1].leader.is_none(),
        "stale roster exported a departed leader"
    );
    s.sim.living.parties.clear();
    s.sim.living.index_parties();
    s.sim.living.bots[0].name = "New".into();
    s.sim.parties = Default::default();
    fill(&s, &rt.world_data, rows);
    assert!(rows[0].party_id.is_none());
    assert_eq!(rows[0].name, "New");
    assert!(rows[2].leader.is_none() && rows[2].party_id.is_none());
}
