//! Shared economy projections and real character stat comparisons. Evaluate
//! only on a candidate purchase or upgrade, never for every combat tick.
use super::*;
use crate::game_server::{actor_stats, stat_sources};
use crate::persistence::CharacterRecord;
use l2_bot_economy_core::improvements::Valuation;
use l2_bot_economy_core::weapon_abilities::{Profile, gain_between};
use l2_bot_travel_core::travel_ways::{TOWNS, landing_town_idx};

pub(super) fn measure(
    w: &LoadedWorldData,
    ch: &CharacterRecord,
    b: &BotState,
    caster: bool,
) -> Profile {
    profile_and_rate(w, ch, b, caster).0
}

pub(super) fn profile_and_rate(
    w: &LoadedWorldData,
    ch: &crate::persistence::CharacterRecord,
    b: &BotState,
    caster: bool,
) -> (Profile, f64) {
    with_effects(w, ch, &b.buffs.active, caster)
}
pub(super) fn with_effects(
    w: &LoadedWorldData,
    ch: &CharacterRecord,
    active: &[crate::game_server::effects::ActiveEffect],
    caster: bool,
) -> (Profile, f64) {
    let mods = crate::game_server::effects::compute_modifiers(active, 0);
    let resolved = stat_sources::resolve_stat_additions_with_effects(
        w, ch, &mods, active, 0, false, false, false,
    );
    let a = actor_stats::calculate(ch, w, &resolved.additions, true, None);
    let c = a.combat;
    (
        Profile {
            attack: if caster { c.m_atk } else { c.p_atk },
            speed: f64::from(if caster { c.cast_spd } else { c.atk_spd }),
            physical_defence: c.p_def,
            magic_defence: c.m_def,
            hp: a.max_hp,
            critical: f64::from(c.crit_rate),
        },
        c.p_atk * f64::from(c.atk_spd) + c.m_atk * f64::from(c.cast_spd),
    )
}

pub(super) fn candidate(b: &BotState) -> Option<(CharacterRecord, bool)> {
    let kit = &b.profile.as_ref()?.kit;
    let passive = kit
        .skills
        .iter()
        .filter(|s| s.2)
        .map(|s| (s.0 as u32, s.1))
        .collect();
    let ch = profile::character(
        b,
        kit.items.iter().filter(|i| i.equipped).cloned().collect(),
        passive,
    );
    let caster = matches!(
        b.role.as_str(),
        "mage" | "healer" | "buffer" | "nuker" | "summoner"
    );
    Some((ch, caster))
}

pub(super) fn valuation(
    l: &LivingWorld,
    w: &LoadedWorldData,
    b: &BotState,
    cap: u32,
) -> Option<Valuation> {
    if cap == 0 {
        return None;
    }
    let projection = l.finance.projection(w, b, cap);
    let hourly = projection
        .income
        .unwrap_or_else(|| l.services.hourly(b) as f64);
    if projection.hours <= 0. || hourly <= 0. {
        return None;
    }
    Some(earning_terms(
        w,
        b,
        cap,
        hourly,
        projection.xp_per_hour,
        projection.hours,
    ))
}

pub(in crate::game_server::bots::living_world) fn death_hours(
    w: &LoadedWorldData,
    b: &BotState,
    cap: u32,
    xp: f64,
) -> f64 {
    let loss = l2_cold_world_core::death::c4_death_experience_loss(
        b.level,
        cap,
        &w.static_world.experience().levels,
        false,
    );
    let town = &TOWNS[landing_town_idx(b.spot_x as f64, b.spot_y as f64, b.spot_z as f64)];
    let time = routes::run(
        b,
        (town.loc_x as i32, town.loc_y as i32, town.loc_z as i32),
        (b.spot_x, b.spot_y, b.spot_z),
    );
    time.max(0) as f64 / 3_600_000. + if xp > 0. { loss.max(0) as f64 / xp } else { 0. }
}

pub(in crate::game_server::bots::living_world) fn earning_terms(
    w: &LoadedWorldData,
    b: &BotState,
    cap: u32,
    hourly: f64,
    xp: f64,
    horizon: f64,
) -> Valuation {
    let death_hours = death_hours(w, b, cap, xp);
    Valuation {
        hourly,
        horizon,
        death_hours,
        caution: b.persona.map_or(0.5, |p| p.traits.caution),
        resilience: b.persona.map_or(0.5, |p| p.traits.resilience),
        progression: b.persona.is_some_and(|p| p.drive == "progression"),
        frustration: b.decisions.progress.frustration,
    }
}

pub(super) fn benefit(v: Valuation, before: Profile, after: Profile) -> f64 {
    let (attack, defence) = gain_between(before, after);
    v.gain(attack, defence)
}
