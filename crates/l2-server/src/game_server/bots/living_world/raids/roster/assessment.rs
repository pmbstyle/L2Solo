//! RaidCombatAssessment and RaidHealingEstimate over native C4 profiles.
//! Guard damage is paid while guards are alive. Periodic heals of the same
//! stack family cannot both be credited to a single target.
use super::*;
use crate::data_loader::NpcTemplate;
use l2_bot_population_core::raid_search_est::{
    self as estimate, HealSpellInput, HealerInput, HealerSkillInput, NpcCombatRow,
};
use policy::{BossSkillIn, FighterDefenseIn, GuardOffenseIn};

fn healer(world: &LoadedWorldData, b: &BotState, tank_hp: f64, planning: bool) -> HealerInput {
    let p = b.loaded_profile();
    let skills = p
        .tactics
        .restores
        .iter()
        .filter(|s| !s.self_only && !s.mana && s.cost > 0.)
        .map(|s| {
            let effect = s.pulse_effect(world, b.id, 0);
            let pulse = effect.as_ref().and_then(|e| e.hot.as_ref());
            HealerSkillInput {
                spell: HealSpellInput {
                    self_id: s.id.to_string(),
                    mp: s.cost,
                    is_hot: s.periodic_only,
                    is_heal_percent: s.percent,
                    power: s.power,
                    max_hp: tank_hp,
                    has_hot: pulse.is_some(),
                    hot_heal: pulse.map_or(0., |t| t.amount),
                    hot_count: pulse.map_or(0., |t| f64::from(t.remaining)),
                    hot_interval_ms: pulse.map_or(0., |t| t.interval_ms as f64),
                    stack_family: effect.as_ref().and_then(|e| e.stack_family.clone()),
                    effect: effect.map(|e| e.key),
                },
                target: if s.clan_only {
                    "ally"
                } else if s.group {
                    "party"
                } else {
                    "friendly"
                }
                .into(),
                source_target: if s.clan_only { "clan" } else { "" }.into(),
                actor_hp_percent_at_most: None,
                // Tactics compiled these times with speed and reuse already applied.
                hit_time: s.ms as f64,
                static_hit_time: true,
                is_spell: true,
                reuse_time: s.reuse as f64,
                static_reuse: true,
                reuse_mul: 1.,
                reuse_div: 1.,
            }
        })
        .collect();
    HealerInput {
        same_char_id: false,
        clan_id: b.clan_id as f64,
        hp: if planning { b.max_hp } else { b.hp },
        max_hp: b.max_hp,
        mp: if planning { b.max_mp } else { b.mp },
        max_mp: b.max_mp,
        cast_spd: p.cast_spd.into(),
        atk_spd: p.atk_spd.into(),
        skills,
    }
}

fn skills(world: &LoadedWorldData, t: &NpcTemplate) -> Vec<BossSkillIn> {
    world
        .npc_combat_skills
        .get(&t.self_id)
        .into_iter()
        .flat_map(|list| list.iter())
        .filter(|s| {
            s.power > 0.
                && (s.category == l2_world_data::SKILL_CAT_DAMAGE
                    || s.flags & l2_world_data::NPC_SKILL_FLAG_DAMAGE_EFFECT != 0)
        })
        .map(|s| {
            let area = world.skill_def(s.self_id).is_some_and(|def| {
                let semantic = l2_skills_core::skill_rules::resolve_rule(
                    s.self_id as i32,
                    s.level as i32,
                    &def.name,
                    s.power,
                    def.buff as f64,
                    def.spell,
                    def.distance as f64,
                );
                matches!(
                    semantic.source_target.as_deref(),
                    Some("area" | "aura" | "front_area")
                )
            });
            BossSkillIn {
                is_spell: s.flags & l2_world_data::NPC_SKILL_FLAG_SPELL != 0,
                power: s.power,
                hit_time_ms: s.hit_time_ms,
                reuse_ms: s.reuse_ms,
                is_area: area,
            }
        })
        .collect()
}

pub(super) fn priority(state: &WorldState, object: u32) -> f64 {
    let row = |id| {
        let t = &state.npc_world.npcs[&id].template;
        NpcCombatRow {
            max_hp: t.effective_max_hp(),
            p_def: t.p_def,
            p_atk: t.p_atk,
            atk_spd: t.atk_spd.into(),
            count: 1.,
        }
    };
    let guards: Vec<_> = guard_ids(state, object).map(row).collect();
    estimate::raid_prio_target_score(&row(object), &guards)
}

pub(super) fn duration(
    world: &LoadedWorldData,
    state: &WorldState,
    object: u32,
    party: &[&BotState; 9],
    checks: &[PullAdmissionMemberIn],
    planning: bool,
) -> Result<f64, Refusal> {
    let boss = &state.npc_world.npcs[&object].template;
    let tank = party[0];
    let tank_def = tank.loaded_profile().stats.p_def.max(1.);
    let offense = |enemy: &NpcTemplate| {
        party
            .iter()
            .zip(checks)
            .filter(|(_, row)| row.meta.role != Some(RaidRole::Healer))
            .map(|(b, _)| b.loaded_profile().charged_dps(enemy))
            .sum::<f64>()
    };
    let incoming = |t: &NpcTemplate| {
        70. * t.p_atk / tank_def * 1000. / l2_hot_combat_core::calc_melee_atk_time(t.atk_spd as f64)
    };
    let mut guard_pressure = 0.;
    let mut guards = Vec::new();
    let mut add = |t: &NpcTemplate, count: f64, respawn_seconds: f64| {
        guard_pressure += incoming(t) * count;
        guards.push(GuardOffenseIn {
            max_hp: t.effective_max_hp(),
            count,
            respawn_seconds,
            has_profile: true,
            total_weighted_dps: offense(t),
        });
    };
    let encounter = world.grand_bosses.by_id.get(&boss.self_id);
    if let Some(epic) = encounter {
        // Account for the next spawn even if its previous occupants
        // have just died. Some packs are independent map spawns.
        for pack in &epic.guards {
            let Some(t) = world.npc_templates.get(&pack.template) else {
                return Err(Refusal::Party);
            };
            add(t, f64::from(pack.count), pack.respawn_ms as f64 / 1000.);
        }
    } else {
        for id in guard_ids(state, object) {
            add(&state.npc_world.npcs[&id].template, 1., 300.);
        }
    }
    let damage = policy::damage_estimate_eval(
        boss.effective_max_hp(),
        boss.rev_hp.max(0.) / 3.,
        encounter.is_some(),
        offense(boss),
        &guards,
    );
    let max_seconds = state
        .sim
        .config
        .bot_population
        .opportunistic_raid_max_fight_seconds;
    if !policy::horizon_fits(damage.gross_dps, damage.regen, damage.seconds, max_seconds) {
        let barrier = (damage.regen * 1.5).max(
            damage.regen + boss.effective_max_hp() / (max_seconds - damage.add_seconds).max(1.),
        );
        return Err(Refusal::Time(damage.gross_dps / barrier.max(1.)));
    }
    let defenses = party.map(|b| {
        let p = b.loaded_profile();
        FighterDefenseIn {
            p_def: p.stats.p_def,
            m_def: p.stats.m_def,
            max_hp: b.max_hp,
            is_tank: b.id == tank.id,
            is_core: true,
        }
    });
    let pressure = policy::assess_pre_supply(
        damage.gross_dps,
        damage.regen,
        damage.seconds,
        damage.add_seconds,
        max_seconds,
        boss.p_atk,
        boss.m_atk,
        incoming(boss),
        guard_pressure,
        &defenses,
        &skills(world, boss),
    );
    if pressure.early_return || !pressure.reasons.is_empty() {
        return Err(Refusal::Health);
    }
    let healers: Vec<_> = party
        .iter()
        .zip(checks)
        .filter(|(_, c)| c.meta.role == Some(RaidRole::Healer))
        .map(|(b, _)| healer(world, b, tank.max_hp, planning))
        .collect();
    let capacity =
        estimate::raid_heal_capacity(&healers, tank.max_hp, tank.clan_id as f64, damage.seconds);
    if capacity < pressure.healing_required {
        return Err(Refusal::Healing);
    }
    Ok(damage.seconds)
}
