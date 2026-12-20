//! Hot-world damage modifier resolution shared by melee, skill, blow and bot
//! damage paths.
//!
//! Resolves `Attack.hitModifier` (`HitRules.targetModifier`) and
//! `C4WeaponSA.pvpMultiplier` inputs from live actor state: player bot cached
//! views expose their full-stat `DamageModifierStats` snapshot, NPC targets
//! merge permanent passive modifier stats with active `npc_effects`, and the
//! target race/undead traits come from `NpcTemplate`.

use l2_hot_combat_core::{
    pvp_multiplier, race_stat, target_modifier_from_parts, DamageModifierStats, DamageTrait,
    PvpDamageKind, WeaponKind,
};

use crate::data_loader::{LoadedWorldData, NpcTemplate};

use super::*;

/// Target-side hit terms resolved once per hit.
#[derive(Clone, Copy, Debug)]
pub(super) struct TargetHitTerms {
    /// `true` for a live player session or a hot bot (playable actors).
    pub playable: bool,
    pub undead: bool,
    /// Pre-resolved `HitRules.raceStat` bonus key for the target's trait race.
    pub race_bonus_stat: Option<&'static str>,
    /// Target weapon/element vulnerability multipliers (full snapshot for
    /// players and bots; passive + active effects for NPCs).
    pub modifiers: DamageModifierStats,
}

/// Target/PvP/race/undead modifiers for an NPC: permanent passive skill stats
/// merged with its active `npc_effects`.
pub(super) fn npc_damage_modifiers(
    state: &WorldState,
    npc_id: u32,
    template: &NpcTemplate,
    now_ms: u64,
) -> DamageModifierStats {
    let mut modifiers = template.passive_damage_modifiers;
    if let Some(effects) = state.npc_world.npc_effects.get(&npc_id) {
        let active = super::effects::compute_modifiers(effects, now_ms);
        modifiers.merge(&DamageModifierStats::from_modifiers(&active));
    }
    modifiers
}

/// `Attack.fetchNpcWeaponKind`: an NPC attacker's weapon kind from its
/// template weapon item id, used for target weapon-vulnerability selection.
pub(super) fn npc_weapon_kind(world_data: &LoadedWorldData, template: &NpcTemplate) -> WeaponKind {
    if template.weapon <= 0 {
        return WeaponKind::Unarmed;
    }
    world_data
        .static_world
        .get_item_meta(template.weapon as u32)
        .map(|meta| WeaponKind::from_kind_str(&meta.kind))
        .unwrap_or(WeaponKind::Unarmed)
}

/// Resolves a hit target by id: NPC template/effects first, then a live player
/// session, then a cached hot bot view.
pub(super) fn target_hit_terms(
    state: &WorldState,
    target_id: u32,
    now_ms: u64,
) -> Option<TargetHitTerms> {
    if let Some(npc) = state.npc_world.npcs.get(&target_id) {
        return Some(TargetHitTerms {
            playable: false,
            undead: npc.template.undead,
            race_bonus_stat: race_stat(&npc.template.race),
            modifiers: npc_damage_modifiers(state, target_id, &npc.template, now_ms),
        });
    }
    if let Some(&conn_id) = state.char_to_conn.get(&i64::from(target_id)) {
        let actor = state.sessions.get(&conn_id)?.actor.as_ref()?;
        return Some(TargetHitTerms {
            playable: true,
            undead: false,
            race_bonus_stat: None,
            modifiers: actor.combat.damage_modifiers,
        });
    }
    if super::arena::is_arena_opponent(state, target_id) {
        return Some(TargetHitTerms {
            playable: true,
            undead: false,
            race_bonus_stat: None,
            modifiers: DamageModifierStats::default(),
        });
    }
    let bot_modifiers = super::bot_visibility::bot_damage_modifiers(state, target_id)?;
    Some(TargetHitTerms {
        playable: true,
        undead: false,
        race_bonus_stat: None,
        modifiers: bot_modifiers,
    })
}

/// `HitRules.targetModifier` for a resolved target and attacker snapshot.
pub(super) fn target_hit_modifier(
    magic: bool,
    skill: bool,
    trait_kind: DamageTrait,
    weapon_kind: WeaponKind,
    attacker: &DamageModifierStats,
    target: &TargetHitTerms,
) -> f64 {
    target_modifier_from_parts(
        magic,
        skill,
        trait_kind,
        weapon_kind,
        target.race_bonus_stat,
        target.undead,
        &target.modifiers,
        attacker,
    )
}

/// `C4WeaponSA.pvpMultiplier`: the attacker's PvP stat only when both sides
/// are playable (player/bot); NPC attacks never apply a PvP multiplier.
pub(super) fn target_pvp_multiplier(
    attacker_playable: bool,
    kind: PvpDamageKind,
    attacker: &DamageModifierStats,
    target: &TargetHitTerms,
) -> f64 {
    pvp_multiplier(attacker_playable, target.playable, kind, attacker)
}

/// Combined target modifier x PvP multiplier applied by every hot damage path.
#[allow(clippy::too_many_arguments)]
pub(super) fn combined_damage_modifier(
    magic: bool,
    skill: bool,
    trait_kind: DamageTrait,
    weapon_kind: WeaponKind,
    attacker_playable: bool,
    pvp_kind: PvpDamageKind,
    attacker: &DamageModifierStats,
    target: &TargetHitTerms,
) -> f64 {
    target_hit_modifier(magic, skill, trait_kind, weapon_kind, attacker, target)
        * target_pvp_multiplier(attacker_playable, pvp_kind, attacker, target)
}

/// Player skill-cast modifier: `Attack.prepareSkillDamage` selects the magic
/// (`pvpMagicalDmg`) or physical-skill (`pvpPhysSkillsDmg`) PvP channel with
/// `skill: true` target weakness selection.
pub(super) fn skill_cast_modifier(
    magic: bool,
    trait_kind: DamageTrait,
    attacker_weapon: WeaponKind,
    attacker: &DamageModifierStats,
    target: &TargetHitTerms,
) -> f64 {
    let pvp_kind = if magic {
        PvpDamageKind::Magic
    } else {
        PvpDamageKind::PhysicalSkill
    };
    combined_damage_modifier(
        magic,
        true,
        trait_kind,
        attacker_weapon,
        true,
        pvp_kind,
        attacker,
        target,
    )
}
