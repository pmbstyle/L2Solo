//! C4 blow resolution shared by ordinary NPC AI and scripted faction casts.
use super::*;
pub(super) struct Blow {
    pub self_id: u32,
    pub level: u32,
    pub power: f64,
    pub duration_ms: f64,
    pub raw_distance: f64,
}

#[allow(clippy::too_many_arguments)]
pub(super) fn release(
    world_data: &LoadedWorldData,
    store: &Arc<Mutex<WorldStore>>,
    state: &mut WorldState,
    npc_id: u32,
    tmpl: &Arc<crate::data_loader::NpcTemplate>,
    target_id: u32,
    target_conn: Option<u64>,
    target_p_def: f64,
    nsnap: l2_hot_world_core::EntitySnapshot,
    sk: Blow,
    now_ms: u64,
    outbound: &mut Vec<OutboundCmd>,
) {
    let sem = l2_skills_core::skill_rules::resolve_rule(
        sk.self_id as i32,
        sk.level as i32,
        "",
        sk.power,
        sk.duration_ms,
        false,
        sk.raw_distance,
    );
    let Some(tsnap) = state.hot_world.get_entity(target_id) else {
        return;
    };
    let (t_head, t_dex, t_sh_rate, t_sh_pdef) = target_conn
        .and_then(|conn| state.sessions.get(&conn))
        .and_then(|s| s.actor.as_ref())
        .map(|a| {
            (
                a.head,
                a.combat.dex,
                a.combat.shield_rate,
                a.combat.shield_p_def,
            )
        })
        .or_else(|| {
            super::bots::bot_melee_target(state, target_id)
                .map(|a| (a.head, a.dex, a.shield_rate, a.shield_p_def))
        })
        .unwrap_or((0, 30, 0.0, 0.0));
    let pos_ctx = position_context(
        f64::from(nsnap.x),
        f64::from(nsnap.y),
        f64::from(tsnap.x),
        f64::from(tsnap.y),
        t_head,
        false,
    );
    let attacker_dex_factor =
        l2_c4_rules_core::base_stat_mod(l2_c4_rules_core::STAT_DEX, tmpl.base_dex.clamp(1, 99));
    let base_blow_chance = sem.blow_chance.unwrap_or(50.0);
    let land_chance = l2_hot_combat_core::c4_blow_land_chance_with_mode(
        attacker_dex_factor,
        base_blow_chance / 1.1,
        0.0,
        1.0,
        f64::from(nsnap.z) - f64::from(tsnap.z),
        pos_ctx.behind,
        pos_ctx.front,
        false,
    );
    let land_roll = state.npc_world.rng.next_f64();
    if !(land_chance > 0.0 && land_roll.is_finite() && land_roll * 100.0 < land_chance) {
        let miss_pkt = encode_attack(
            npc_id as i32,
            target_id as i32,
            0,
            l2_hot_combat_core::HITFLAG_MISS,
            f64_to_i32(f64::from(nsnap.x)),
            f64_to_i32(f64::from(nsnap.y)),
            f64_to_i32(f64::from(nsnap.z)),
            &[],
        );
        broadcast_to_npc_viewers(state, npc_id, Some(target_id), &miss_pkt, outbound);
        return;
    }
    let facing = is_facing(
        f64::from(tsnap.x),
        f64::from(tsnap.y),
        t_head,
        f64::from(nsnap.x),
        f64::from(nsnap.y),
        l2_hot_combat_core::DEFAULT_SHIELD_DEFENCE_ANGLE,
    );
    let t_dex_factor =
        l2_c4_rules_core::base_stat_mod(l2_c4_rules_core::STAT_DEX, t_dex.clamp(1, 99));
    let (perfect_chance, succeed_chance) =
        l2_hot_combat_core::c4_blow_shield_chances(t_sh_rate, t_dex_factor, facing, false);
    let (roll_block, roll_perfect) = if perfect_chance + succeed_chance > 0.0 {
        (
            state.npc_world.rng.next_f64(),
            state.npc_world.rng.next_f64(),
        )
    } else {
        (0.0, 0.0)
    };
    let shield = l2_hot_combat_core::c4_blow_roll_shield(
        t_sh_rate,
        t_dex_factor,
        facing,
        false,
        roll_block,
        roll_perfect,
    );
    let (dmg, critical) = if shield == l2_hot_combat_core::SHIELD_DEFENSE_PERFECT_BLOCK {
        (1, false)
    } else {
        let guarded_p_def = target_p_def
            + if shield == l2_hot_combat_core::SHIELD_DEFENSE_SUCCEED {
                t_sh_pdef
            } else {
                0.0
            };
        let npc_mods = state
            .npc_world
            .npc_effects
            .get(&npc_id)
            .map(|effects| super::effects::compute_modifiers(effects, now_ms))
            .unwrap_or_default();
        let rnd = tmpl.p_atk_rnd.max(0.0);
        let spread_roll = state.npc_world.rng.next_f64();
        let spread = 1.0 + (2.0 * spread_roll.clamp(0.0, 1.0) - 1.0) * (rnd / 100.0);
        let raw = l2_hot_combat_core::c4_blow_raw_damage(
            tmpl.p_atk,
            sk.power.max(1.0),
            1.0,
            spread,
            npc_mods.p_crit_damage_mul,
            1.0,
            0.0,
            npc_mods.p_crit_damage_add,
            1.0,
            1.0,
            1.0,
            0.0,
            guarded_p_def,
            false,
            false,
        );
        let crit = l2_hot_combat_core::c4_blow_crit_rolls(
            attacker_dex_factor,
            45.0,
            state.npc_world.rng.next_f64(),
        );
        let d = f64_to_i32((raw * if crit { 2.0 } else { 1.0 }).trunc()).max(1);
        (d, crit)
    };
    // C4 wire order for landed NPC blow: SkillStarted (0x48) -> MagicSkillLaunched (0x76) -> StatusUpdate (0x0e).
    let launched_pkt = encode_magic_skill_launched(
        npc_id as i32,
        sk.self_id as i32,
        sk.level as i32,
        &[target_id as i32],
    );
    broadcast_to_npc_viewers(state, npc_id, Some(target_id), &launched_pkt, outbound);
    apply_damage_with_stats_flags(
        world_data, store, state, npc_id, target_id, dmg, now_ms, critical, false, outbound,
    );
    handle_post_npc_skill_deaths(state, npc_id, tmpl, target_id, now_ms, outbound);
}
