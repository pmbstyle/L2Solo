//! Pure-safe Rust domain kernels for clan raid readiness, composition,
//! member prioritization, assessment, and raid expedition group rules.
//!
//! Zero external dependencies, zero `napi` dependencies, `#![forbid(unsafe_code)]`.

use std::collections::{HashMap, HashSet};

use crate::{f64_cmp_asc, f64_cmp_desc, f64_key, finite_or, js_clamp, js_max, js_min};

pub const MIN_MEMBERS: usize = 7;
pub const MAX_MEMBERS: usize = 9;
pub const EXPEDITION_PARTY_MEMBERS: usize = 9;
pub const EXPEDITION_MAX_MEMBERS: usize = 40;
pub const MAX_LEVEL_ABOVE_BOSS: f64 = 8.0;
pub const MAX_LEVEL_BELOW_BOSS: f64 = 5.0;
pub const MIN_EFFECTIVE_LEVEL_ADVANTAGE: f64 = 2.0;
pub const EFFECTIVE_LEVEL_GEAR_COMPENSATION: f64 = 4.0;

pub const ARMOR_TOLERANCE_TANK: f64 = 1.0;
pub const ARMOR_TOLERANCE_HEALER: f64 = 0.75;
pub const ARMOR_TOLERANCE_BUFFER: f64 = 0.75;
pub const ARMOR_TOLERANCE_DEFAULT: f64 = 0.5;

const BUSY_ACTIVITIES: [&str; 6] = [
    "shopping",
    "merchant",
    "traveling",
    "crafting",
    "dead",
    "respawning",
];

// ---------------------------------------------------------------------------
// Expedition Group Rules (`ClanRaidExpedition`)
// ---------------------------------------------------------------------------

pub fn expedition_valid_groups(
    has_member_ids: bool,
    member_ids: &[f64],
    has_core_array: bool,
    core_truthy: bool,
    core_ids_arg: &[f64],
) -> bool {
    if !has_member_ids {
        return false;
    }
    let (core_is_array, core) = if core_truthy {
        (has_core_array, core_ids_arg)
    } else {
        (has_member_ids, member_ids)
    };
    if !core_is_array || core.len() != EXPEDITION_PARTY_MEMBERS {
        return false;
    }
    if member_ids.len() < EXPEDITION_PARTY_MEMBERS || member_ids.len() > EXPEDITION_MAX_MEMBERS {
        return false;
    }
    let mut all_set = HashSet::with_capacity(member_ids.len());
    for &id in member_ids {
        if !all_set.insert(f64_key(id)) {
            return false;
        }
    }
    let mut core_set = HashSet::with_capacity(core.len());
    for &id in core {
        let key = f64_key(id);
        if !all_set.contains(&key) || !core_set.insert(key) {
            return false;
        }
    }
    if core_set.len() != EXPEDITION_PARTY_MEMBERS {
        return false;
    }
    if member_ids.len() == EXPEDITION_PARTY_MEMBERS {
        !core_truthy
    } else {
        has_core_array
    }
}

pub fn expedition_is_helper(
    member_ids: &[f64],
    core_ids: &[f64],
    core_truthy: bool,
    member_id: f64,
) -> bool {
    if !core_truthy {
        return false;
    }
    let key = f64_key(member_id);
    member_ids.iter().any(|&v| f64_key(v) == key)
        && !core_ids.iter().any(|&v| f64_key(v) == key)
}

pub fn expedition_groups(member_ids: &[f64], core_ids: Option<&[f64]>) -> Vec<Vec<f64>> {
    match core_ids {
        None => vec![member_ids.to_vec()],
        Some(core) => {
            let core_keys: HashSet<u64> = core.iter().copied().map(f64_key).collect();
            let helpers: Vec<f64> = member_ids
                .iter()
                .copied()
                .filter(|v| !core_keys.contains(&f64_key(*v)))
                .collect();
            let mut out = Vec::with_capacity(1 + helpers.len().div_ceil(EXPEDITION_PARTY_MEMBERS));
            out.push(core.to_vec());
            for chunk in helpers.chunks(EXPEDITION_PARTY_MEMBERS) {
                out.push(chunk.to_vec());
            }
            out
        }
    }
}

pub fn expedition_party_member_indices(
    member_ids: &[f64],
    core_ids: &[f64],
    target_id: f64,
    candidate_ids: &[f64],
) -> Vec<u32> {
    let target_key = f64_key(target_id);
    let groups = expedition_groups(member_ids, Some(core_ids));
    let Some(group) = groups
        .into_iter()
        .find(|g| g.iter().any(|&v| f64_key(v) == target_key))
    else {
        return Vec::new();
    };
    let group_keys: HashSet<u64> = group.into_iter().map(f64_key).collect();
    candidate_ids
        .iter()
        .enumerate()
        .filter_map(|(idx, &cid)| {
            if group_keys.contains(&f64_key(cid)) {
                u32::try_from(idx).ok()
            } else {
                None
            }
        })
        .collect()
}

pub fn expedition_capacity(
    has_member_ids: bool,
    member_ids: &[f64],
    has_core_array: bool,
    core_truthy: bool,
    core_ids_arg: &[f64],
) -> u32 {
    if expedition_valid_groups(
        has_member_ids,
        member_ids,
        has_core_array,
        core_truthy,
        core_ids_arg,
    ) {
        u32::try_from(member_ids.len()).unwrap_or(EXPEDITION_MAX_MEMBERS as u32)
    } else {
        EXPEDITION_PARTY_MEMBERS as u32
    }
}

// ---------------------------------------------------------------------------
// Raid Policy Core (`ClanRaidPolicy`)
// ---------------------------------------------------------------------------

pub fn raid_role(is_party_music_fighter: bool, roster_role: &str) -> String {
    if is_party_music_fighter {
        return "damage".to_string();
    }
    match roster_role {
        "dps" | "mage" | "dagger" | "archer" | "spoiler" | "crafter" => "damage".to_string(),
        other => other.to_string(),
    }
}

pub fn core_armor_summary(slots: &[i32], ranks: &[f64]) -> Result<(u32, f64), &'static str> {
    if slots.len() != ranks.len() {
        return Err("core_armor_summary slots/ranks length mismatch");
    }
    // Slots: 0 -> 9, 1 -> 10, 2 -> 11, 3 -> 12, 4 -> 15 (full body)
    let mut slot_ranks: [Option<f64>; 5] = [None; 5];
    for (&slot, &rank) in slots.iter().zip(ranks.iter()) {
        let idx = match slot {
            9 => 0,
            10 => 1,
            11 => 2,
            12 => 3,
            15 => 4,
            _ => continue,
        };
        let r = finite_or(rank, 0.0);
        slot_ranks[idx] = Some(match slot_ranks[idx] {
            Some(prev) => js_max(prev, r),
            None => r,
        });
    }
    // Full-body armor (slot 15) replaces chest (10) and legs (11).
    if slot_ranks[4].is_some() {
        slot_ranks[1] = None;
        slot_ranks[2] = None;
    }
    let mut weight: u32 = 0;
    let mut total: f64 = 0.0;
    for (idx, maybe_rank) in slot_ranks.iter().enumerate() {
        if let Some(rank) = maybe_rank {
            let piece_weight: u32 = if idx == 4 { 2 } else { 1 };
            weight = weight.saturating_add(piece_weight);
            total += *rank * f64::from(piece_weight);
        }
    }
    let rank = if weight > 0 {
        total / f64::from(weight)
    } else {
        0.0
    };
    Ok((weight, rank))
}

#[allow(clippy::too_many_arguments)]
pub fn available_member(
    id: f64,
    phase: &str,
    has_party_id: bool,
    retained: bool,
    reclaimable_equipment_party: bool,
    level: f64,
    boss_avg_level: f64,
    max_boss_level: f64,
    has_active_backoff: bool,
) -> bool {
    let clean_id = finite_or(id, 0.0);
    if clean_id == 0.0 || phase != "cold" {
        return false;
    }
    if has_party_id && !retained && !reclaimable_equipment_party {
        return false;
    }
    let boss_level = finite_or(boss_avg_level, 0.0);
    if boss_level != 0.0 {
        let lvl = finite_or(level, 0.0);
        if lvl < boss_level - MAX_LEVEL_BELOW_BOSS || lvl > max_boss_level {
            return false;
        }
    }
    if has_active_backoff {
        return false;
    }
    true
}

pub fn filter_available_members(
    entries: &[AvailableClanMemberInput],
    clan_id: f64,
) -> Vec<u32> {
    let clean_clan_id = finite_or(clan_id, 0.0);
    let has_clan = clean_clan_id != 0.0;
    entries
        .iter()
        .enumerate()
        .filter_map(|(idx, m)| {
            let avail = available_member(
                m.id,
                &m.phase,
                m.has_party_id,
                m.retained,
                m.reclaimable_equipment_party,
                m.level,
                m.boss_avg_level,
                m.max_boss_level,
                m.has_active_backoff,
            );
            if !avail {
                return None;
            }
            if has_clan {
                let mc = m.member_clan_id;
                if mc.is_finite() && mc > 0.0 && mc != clean_clan_id {
                    return None;
                }
            }
            u32::try_from(idx).ok()
        })
        .collect()
}

pub struct AvailableClanMemberInput {
    pub id: f64,
    pub phase: String,
    pub has_party_id: bool,
    pub retained: bool,
    pub reclaimable_equipment_party: bool,
    pub level: f64,
    pub boss_avg_level: f64,
    pub max_boss_level: f64,
    pub has_active_backoff: bool,
    pub member_clan_id: f64,
}

pub fn tank_armor_requirement(member_level: f64, boss_avg_level: f64, required_rank: f64) -> f64 {
    let level_advantage = js_max(
        0.0,
        finite_or(member_level, 0.0) - finite_or(boss_avg_level, 0.0),
    );
    let veteran_armor_credit = js_min(
        0.75,
        js_max(0.0, (level_advantage - MIN_EFFECTIVE_LEVEL_ADVANTAGE) / 8.0),
    );
    js_max(
        0.0,
        finite_or(required_rank, 0.0) - ARMOR_TOLERANCE_TANK - veteran_armor_credit,
    )
}

pub fn effective_combat_level(
    member_level: f64,
    readiness_effective_level: f64,
    armor_count: f64,
    armor_rank: f64,
    role: &str,
    is_music_fighter: bool,
) -> f64 {
    if role == "buffer" && !is_music_fighter {
        return finite_or(member_level, 0.0);
    }
    let effective = if readiness_effective_level.is_finite() {
        readiness_effective_level
    } else {
        finite_or(member_level, 0.0)
    };
    if role != "tank" {
        return effective;
    }
    let armor_kit = js_min(0.45, finite_or(armor_count, 0.0) * 0.1);
    let base_level = if member_level.is_finite() {
        member_level
    } else {
        effective
    };
    js_max(
        1.0,
        base_level + finite_or(armor_rank, 0.0) * 0.65 + armor_kit + 0.45,
    )
}

pub fn armor_required_for(
    role: &str,
    member_level: f64,
    boss_avg_level: f64,
    required_rank: f64,
) -> f64 {
    if role == "tank" {
        return tank_armor_requirement(member_level, boss_avg_level, required_rank);
    }
    let tol = match role {
        "healer" => ARMOR_TOLERANCE_HEALER,
        "buffer" => ARMOR_TOLERANCE_BUFFER,
        _ => ARMOR_TOLERANCE_DEFAULT,
    };
    js_max(0.0, finite_or(required_rank, 0.0) - tol)
}

pub fn needs_core_armor_fallback(
    role: &str,
    is_damage: bool,
    member_level: f64,
    boss_avg_level: f64,
    required_rank: f64,
    readiness_armor_rank: f64,
) -> bool {
    if is_damage {
        return false;
    }
    let req = armor_required_for(role, member_level, boss_avg_level, required_rank);
    finite_or(readiness_armor_rank, 0.0) < req
}

#[allow(clippy::too_many_arguments)]
pub fn combat_capable(
    role: &str,
    is_music_fighter: bool,
    is_damage: bool,
    has_weapon: bool,
    armor_count: f64,
    weapon_rank: f64,
    armor_rank: f64,
    effective_level: f64,
    member_level: f64,
    boss_avg_level: f64,
    required_rank: f64,
    core_armor_weight: Option<f64>,
    core_armor_rank: Option<f64>,
) -> bool {
    if role == "buffer" && !is_music_fighter {
        return true;
    }
    let ac = finite_or(armor_count, 0.0);
    if is_damage {
        return has_weapon && ac >= 2.0;
    }
    let req_rank = finite_or(required_rank, 0.0);
    let support = role == "healer" || role == "buffer";
    let armor_req = armor_required_for(role, member_level, boss_avg_level, req_rank);
    let mut ar = finite_or(armor_rank, 0.0);
    if ar < armor_req {
        if let (Some(w), Some(cr)) = (core_armor_weight, core_armor_rank) {
            let min_weight = if role == "tank" { 3.0 } else { 2.0 };
            if finite_or(w, 0.0) >= min_weight {
                ar = js_max(ar, finite_or(cr, 0.0));
            }
        }
    }
    let armor_ready = ar >= armor_req;
    let weapon_req = js_max(0.0, req_rank - if support { 1.0 } else { 0.0 });
    let grade_ready = armor_ready && (role == "tank" || finite_or(weapon_rank, 0.0) >= weapon_req);
    let eff_lvl = if effective_level.is_finite() {
        effective_level
    } else if member_level.is_finite() {
        member_level
    } else {
        f64::NAN
    };
    let veteran_comp =
        eff_lvl >= finite_or(boss_avg_level, 0.0) + EFFECTIVE_LEVEL_GEAR_COMPENSATION;
    let min_armor = if role == "tank" { 3.0 } else { 2.0 };
    has_weapon
        && ac >= min_armor
        && if role == "tank" {
            grade_ready
        } else {
            grade_ready || veteran_comp
        }
}

pub struct FeasibilityMemberInput {
    pub role: String,
    pub is_music_fighter: bool,
    pub member_level: f64,
    pub readiness_effective_level: f64,
    pub armor_count: f64,
    pub armor_rank: f64,
}

pub struct FeasibilityResult {
    pub ready: bool,
    pub average_effective_level: f64,
    pub tank_effective_level: f64,
    pub required_gear_rank: f64,
    pub reason: &'static str,
}

pub fn feasibility(entries: &[FeasibilityMemberInput], required_rank: f64) -> FeasibilityResult {
    let mut sum_eff = 0.0;
    let mut tank_eff = 0.0;
    for entry in entries {
        let eff = effective_combat_level(
            entry.member_level,
            entry.readiness_effective_level,
            entry.armor_count,
            entry.armor_rank,
            &entry.role,
            entry.is_music_fighter,
        );
        sum_eff += eff;
        if entry.role == "tank" {
            tank_eff = js_max(tank_eff, eff);
        }
    }
    let average_effective_level = if entries.is_empty() {
        0.0
    } else {
        sum_eff / (entries.len() as f64)
    };
    let ready = entries.len() >= MIN_MEMBERS;
    FeasibilityResult {
        ready,
        average_effective_level,
        tank_effective_level: tank_eff,
        required_gear_rank: finite_or(required_rank, 0.0),
        reason: if ready {
            "raid_power_ready"
        } else {
            "raid_gear_insufficient"
        },
    }
}

pub struct CompositionMemberInput {
    pub raid_role: String,
    pub is_music_fighter: bool,
    pub is_healing_buffer: bool,
    pub capable_healer: bool,
    pub capable_main_buffer: bool,
    pub capable_healing_buffer: bool,
}

pub struct CompositionResult {
    pub ready: bool,
    pub tanks: u32,
    pub healers: u32,
    pub buffers: u32,
    pub healing_buffers: u32,
    pub music_fighters: u32,
    pub damage_roles: u32,
    pub desired_members: f64,
    pub deficit_members: f64,
    pub deficit_tanks: u32,
    pub deficit_main_buffers: u32,
    pub deficit_damage: u32,
    pub deficit_healing_healers: u32,
    pub deficit_healing_buffers: u32,
    pub reason: &'static str,
}

pub fn composition(members: &[CompositionMemberInput], desired_members: f64) -> CompositionResult {
    let desired = js_clamp(
        finite_or(desired_members, MIN_MEMBERS as f64),
        MIN_MEMBERS as f64,
        MAX_MEMBERS as f64,
    );
    let mut tanks: u32 = 0;
    let mut healers: u32 = 0;
    let mut buffers: u32 = 0;
    let mut healing_buffers: u32 = 0;
    let mut music_fighters: u32 = 0;
    let mut damage_roles: u32 = 0;
    for m in members {
        if m.raid_role == "tank" {
            tanks += 1;
        }
        if m.raid_role == "healer" && m.capable_healer {
            healers += 1;
        }
        if m.raid_role == "buffer" && m.capable_main_buffer {
            buffers += 1;
        }
        if m.raid_role == "buffer" && m.is_healing_buffer && m.capable_healing_buffer {
            healing_buffers += 1;
        }
        if m.is_music_fighter {
            music_fighters += 1;
        }
        if m.raid_role == "damage" {
            damage_roles += 1;
        }
    }
    let healing_ready = healers >= 1 || healing_buffers >= 2;
    let len_f = members.len() as f64;
    let ready =
        len_f >= desired && tanks >= 1 && buffers >= 1 && healing_ready && damage_roles >= 2;
    let reason = if len_f < desired {
        "raid_roster_small"
    } else if tanks == 0 {
        "raid_tank_missing"
    } else if buffers == 0 {
        "raid_buffer_missing"
    } else if !healing_ready {
        "raid_healing_missing"
    } else if damage_roles < 2 {
        "raid_damage_missing"
    } else {
        "raid_ready"
    };
    CompositionResult {
        ready,
        tanks,
        healers,
        buffers,
        healing_buffers,
        music_fighters,
        damage_roles,
        desired_members: desired,
        deficit_members: js_max(0.0, desired - len_f),
        deficit_tanks: 1_u32.saturating_sub(tanks),
        deficit_main_buffers: 1_u32.saturating_sub(buffers),
        deficit_damage: 2_u32.saturating_sub(damage_roles),
        deficit_healing_healers: if healing_ready {
            0
        } else {
            1_u32.saturating_sub(healers)
        },
        deficit_healing_buffers: if healing_ready {
            0
        } else {
            2_u32.saturating_sub(healing_buffers)
        },
        reason,
    }
}

pub struct RankMemberInput {
    pub id: f64,
    pub activity: String,
    pub has_travel: bool,
    pub strength: f64,
    pub level: f64,
}

fn is_busy_activity(activity: &str, has_travel: bool) -> bool {
    has_travel || BUSY_ACTIVITIES.contains(&activity)
}

pub fn rank_raid_members(members: &[RankMemberInput], preferred_ids: &[f64]) -> Vec<u32> {
    let preferred: HashSet<u64> = preferred_ids.iter().copied().map(f64_key).collect();
    let mut indices: Vec<usize> = (0..members.len()).collect();
    indices.sort_by(|&a_idx, &b_idx| {
        let a = &members[a_idx];
        let b = &members[b_idx];
        let pref_a = preferred.contains(&f64_key(finite_or(a.id, 0.0)));
        let pref_b = preferred.contains(&f64_key(finite_or(b.id, 0.0)));
        pref_b
            .cmp(&pref_a)
            .then_with(|| {
                let busy_a = is_busy_activity(&a.activity, a.has_travel);
                let busy_b = is_busy_activity(&b.activity, b.has_travel);
                busy_a.cmp(&busy_b)
            })
            .then_with(|| f64_cmp_desc(a.strength, b.strength))
            .then_with(|| f64_cmp_desc(finite_or(a.level, 0.0), finite_or(b.level, 0.0)))
            .then_with(|| f64_cmp_asc(finite_or(a.id, 0.0), finite_or(b.id, 0.0)))
    });
    indices
        .into_iter()
        .filter_map(|i| u32::try_from(i).ok())
        .collect()
}

pub struct SelectMemberInput {
    pub id: f64,
    pub raid_role: String,
    pub role_class_id: Option<f64>,
    pub is_music_fighter: bool,
    pub is_healing_buffer: bool,
    pub capable_main_buffer: bool,
    pub capable_healer: bool,
    pub capable_healing_buffer: bool,
}

fn buffer_priority(role_class_id: Option<f64>) -> u8 {
    match role_class_id {
        Some(v) if v == 52.0 => 0,
        Some(v) if v == 51.0 => 1,
        _ => 2,
    }
}

fn same_role_class(a: Option<f64>, b: Option<f64>) -> bool {
    match (a, b) {
        (None, None) => true,
        (Some(x), Some(y)) => f64_key(x) == f64_key(y),
        _ => false,
    }
}

pub fn select_ranked_members(
    ranked: &[SelectMemberInput],
    preferred_ids: &[f64],
    beneficiary_id: f64,
    require_capabilities: bool,
) -> Vec<u32> {
    let has_preferred = !preferred_ids.is_empty();
    let preferred: HashSet<u64> = preferred_ids.iter().copied().map(f64_key).collect();
    let mut selected: Vec<u32> = Vec::with_capacity(MAX_MEMBERS);
    let mut selected_ids: HashSet<u64> = HashSet::with_capacity(MAX_MEMBERS);

    let mut try_add = |idx: usize| -> bool {
        if selected.len() >= MAX_MEMBERS {
            return false;
        }
        let Some(member) = ranked.get(idx) else {
            return false;
        };
        let clean_id = finite_or(member.id, 0.0);
        if clean_id == 0.0 {
            return false;
        }
        let key = f64_key(clean_id);
        if !selected_ids.insert(key) {
            return false;
        }
        if let Ok(u) = u32::try_from(idx) {
            selected.push(u);
            true
        } else {
            false
        }
    };

    if let Some(tank_idx) = ranked.iter().position(|m| m.raid_role == "tank") {
        try_add(tank_idx);
    }

    let support_sort = |indices: &mut Vec<usize>| {
        indices.sort_by(|&a_idx, &b_idx| {
            let pref_a = preferred.contains(&f64_key(finite_or(ranked[a_idx].id, 0.0)));
            let pref_b = preferred.contains(&f64_key(finite_or(ranked[b_idx].id, 0.0)));
            pref_b.cmp(&pref_a).then_with(|| {
                buffer_priority(ranked[a_idx].role_class_id)
                    .cmp(&buffer_priority(ranked[b_idx].role_class_id))
            })
        });
    };

    let mut buffers: Vec<usize> = ranked
        .iter()
        .enumerate()
        .filter_map(|(i, m)| {
            if m.raid_role == "buffer" && m.capable_main_buffer {
                Some(i)
            } else {
                None
            }
        })
        .collect();
    support_sort(&mut buffers);

    if let Some(healer_idx) = ranked
        .iter()
        .position(|m| m.raid_role == "healer" && m.capable_healer)
    {
        try_add(healer_idx);
    } else {
        let healing_buffers: Vec<usize> = if require_capabilities {
            let mut list: Vec<usize> = ranked
                .iter()
                .enumerate()
                .filter_map(|(i, m)| {
                    if m.raid_role == "buffer" && m.is_healing_buffer && m.capable_healing_buffer {
                        Some(i)
                    } else {
                        None
                    }
                })
                .collect();
            support_sort(&mut list);
            list
        } else {
            buffers
                .iter()
                .copied()
                .filter(|&i| ranked[i].is_healing_buffer)
                .collect()
        };
        for idx in healing_buffers.into_iter().take(2) {
            try_add(idx);
        }
    }

    if let Some(&first_buf) = buffers.first() {
        try_add(first_buf);
    }

    let music: Vec<usize> = ranked
        .iter()
        .enumerate()
        .filter_map(|(i, m)| if m.is_music_fighter { Some(i) } else { None })
        .collect();
    let preferred_music: Vec<usize> = if has_preferred {
        music
            .iter()
            .copied()
            .filter(|&i| preferred.contains(&f64_key(finite_or(ranked[i].id, 0.0))))
            .collect()
    } else {
        music.clone()
    };
    if let Some(&first_music) = preferred_music.first() {
        try_add(first_music);
        let first_class = ranked[first_music].role_class_id;
        if let Some(&alt_music) = preferred_music
            .iter()
            .find(|&&i| !same_role_class(ranked[i].role_class_id, first_class))
        {
            try_add(alt_music);
        }
    }

    for idx in ranked
        .iter()
        .enumerate()
        .filter_map(|(i, m)| if m.raid_role == "damage" { Some(i) } else { None })
        .take(2)
    {
        try_add(idx);
    }

    let clean_ben = finite_or(beneficiary_id, 0.0);
    if clean_ben != 0.0 && ranked.len() > MAX_MEMBERS {
        let ben_key = f64_key(clean_ben);
        if let Some(ben_idx) = ranked
            .iter()
            .position(|m| f64_key(finite_or(m.id, 0.0)) == ben_key)
        {
            try_add(ben_idx);
        }
    }

    if has_preferred {
        for (i, m) in ranked.iter().enumerate() {
            if preferred.contains(&f64_key(finite_or(m.id, 0.0))) {
                try_add(i);
            }
        }
        if let Some(&first_music) = music.first() {
            try_add(first_music);
            let first_class = ranked[first_music].role_class_id;
            if let Some(&alt_music) = music
                .iter()
                .find(|&&i| !same_role_class(ranked[i].role_class_id, first_class))
            {
                try_add(alt_music);
            }
        }
    }

    for (i, m) in ranked.iter().enumerate() {
        if m.raid_role == "damage" {
            try_add(i);
        }
    }
    for i in 0..ranked.len() {
        try_add(i);
    }

    selected
}

pub struct FillerMemberInput {
    pub id: f64,
    pub level: f64,
}

pub fn select_fillers(
    available: &[FillerMemberInput],
    already_selected_ids: &[f64],
    preferred_ids: &[f64],
    current_count: usize,
) -> Vec<u32> {
    if current_count >= MAX_MEMBERS {
        return Vec::new();
    }
    let mut selected_set: HashSet<u64> = already_selected_ids.iter().copied().map(f64_key).collect();
    let preferred_set: HashSet<u64> = preferred_ids.iter().copied().map(f64_key).collect();
    let mut remaining: Vec<usize> = available
        .iter()
        .enumerate()
        .filter_map(|(i, m)| {
            let key = f64_key(finite_or(m.id, 0.0));
            if !selected_set.contains(&key) {
                Some(i)
            } else {
                None
            }
        })
        .collect();
    remaining.sort_by(|&a_idx, &b_idx| {
        let a = &available[a_idx];
        let b = &available[b_idx];
        let pref_a = preferred_set.contains(&f64_key(finite_or(a.id, 0.0)));
        let pref_b = preferred_set.contains(&f64_key(finite_or(b.id, 0.0)));
        pref_b
            .cmp(&pref_a)
            .then_with(|| f64_cmp_desc(finite_or(a.level, 0.0), finite_or(b.level, 0.0)))
            .then_with(|| f64_cmp_asc(finite_or(a.id, 0.0), finite_or(b.id, 0.0)))
    });
    let mut out = Vec::new();
    let mut count = current_count;
    for idx in remaining {
        if count >= MAX_MEMBERS {
            break;
        }
        let key = f64_key(finite_or(available[idx].id, 0.0));
        if selected_set.insert(key) {
            if let Ok(u) = u32::try_from(idx) {
                out.push(u);
                count += 1;
            }
        }
    }
    out
}

pub fn should_expand_helpers(
    structural_ready: bool,
    eligible_len: usize,
    has_core_member_ids: bool,
    allow_helpers: bool,
    clan_id: f64,
    desired_members: f64,
    forecast_reason: Option<&str>,
) -> bool {
    if !structural_ready || eligible_len != MAX_MEMBERS {
        return false;
    }
    if has_core_member_ids {
        return true;
    }
    allow_helpers
        && finite_or(clan_id, 0.0) > 0.0
        && desired_members == (MAX_MEMBERS as f64)
        && matches!(
            forecast_reason,
            Some("raid_damage_below_regeneration" | "raid_fight_too_long" | "raid_healing_mana")
        )
}

pub struct HelperCandidateInput {
    pub id: f64,
    pub clan_id: f64,
    pub raid_role: String,
    pub damage_score: f64,
}

pub fn rank_helper_candidates(
    available: &[HelperCandidateInput],
    main_ids: &[f64],
    clan_id: f64,
    has_core_member_ids: bool,
    preferred_ids: &[f64],
) -> Vec<u32> {
    let main_set: HashSet<u64> = main_ids.iter().copied().map(f64_key).collect();
    let mut preferred_order: HashMap<u64, usize> = HashMap::with_capacity(preferred_ids.len());
    for (idx, &pid) in preferred_ids.iter().enumerate() {
        preferred_order.insert(f64_key(finite_or(pid, 0.0)), idx);
    }
    let mut candidates: Vec<usize> = available
        .iter()
        .enumerate()
        .filter_map(|(idx, m)| {
            let id_key = f64_key(finite_or(m.id, 0.0));
            if main_set.contains(&id_key) {
                return None;
            }
            if !m.clan_id.is_finite() || !clan_id.is_finite() || m.clan_id != clan_id {
                return None;
            }
            if has_core_member_ids && !preferred_order.contains_key(&id_key) {
                return None;
            }
            Some(idx)
        })
        .collect();

    if has_core_member_ids {
        candidates.sort_by(|&a_idx, &b_idx| {
            let oa = preferred_order
                .get(&f64_key(finite_or(available[a_idx].id, 0.0)))
                .copied()
                .unwrap_or(usize::MAX);
            let ob = preferred_order
                .get(&f64_key(finite_or(available[b_idx].id, 0.0)))
                .copied()
                .unwrap_or(usize::MAX);
            oa.cmp(&ob)
        });
    } else {
        candidates.sort_by(|&a_idx, &b_idx| {
            let a = &available[a_idx];
            let b = &available[b_idx];
            let dmg_a = a.raid_role == "damage";
            let dmg_b = b.raid_role == "damage";
            dmg_b
                .cmp(&dmg_a)
                .then_with(|| f64_cmp_desc(a.damage_score, b.damage_score))
                .then_with(|| f64_cmp_asc(finite_or(a.id, 0.0), finite_or(b.id, 0.0)))
        });
    }

    candidates
        .into_iter()
        .filter_map(|i| u32::try_from(i).ok())
        .collect()
}

pub struct FinalizeAssessmentResult {
    pub ready: bool,
    pub reason: String,
    pub uncharged_helper_ids: Option<Vec<f64>>,
    pub deficit_core_members: u32,
    pub deficit_gear: u32,
    pub deficit_power: u32,
    pub min_members: f64,
    pub max_members: u32,
}

#[allow(clippy::too_many_arguments)]
pub fn finalize_assessment(
    eligible_ids: &[f64],
    core_len: usize,
    desired_members: f64,
    core_member_ids: Option<&[f64]>,
    raid_composition_ready: bool,
    power_ready: bool,
    power_reason: &str,
    forecast_ready: Option<bool>,
    forecast_reason: Option<&str>,
    forecast_reasons: &[String],
    shot_plan_ids: &[f64],
) -> FinalizeAssessmentResult {
    let structural_ready = raid_composition_ready && power_ready;
    let ready = structural_ready && forecast_ready.unwrap_or(false);
    let reason = if !raid_composition_ready {
        "raid_gear_insufficient".to_string()
    } else if let Some(fr) = forecast_reason {
        if !fr.is_empty() {
            fr.to_string()
        } else {
            power_reason.to_string()
        }
    } else {
        power_reason.to_string()
    };

    let uncharged_helper_ids = core_member_ids.map(|core_ids| {
        let core_set: HashSet<u64> = core_ids.iter().copied().map(f64_key).collect();
        let shot_set: HashSet<u64> = shot_plan_ids.iter().copied().map(f64_key).collect();
        eligible_ids
            .iter()
            .copied()
            .filter(|&id| {
                let k = f64_key(id);
                !core_set.contains(&k) && !shot_set.contains(&k)
            })
            .collect()
    });

    let deficit_core_members = u32::try_from(MIN_MEMBERS.saturating_sub(core_len)).unwrap_or(0);
    let deficit_power = if !power_ready
        || forecast_reasons
            .iter()
            .any(|r| r == "raid_damage_below_regeneration" || r == "raid_fight_too_long")
    {
        1
    } else {
        0
    };

    let max_members = if core_member_ids.is_some() {
        EXPEDITION_MAX_MEMBERS as u32
    } else {
        MAX_MEMBERS as u32
    };

    FinalizeAssessmentResult {
        ready,
        reason,
        uncharged_helper_ids,
        deficit_core_members,
        deficit_gear: 0,
        deficit_power,
        min_members: js_clamp(
            finite_or(desired_members, MIN_MEMBERS as f64),
            MIN_MEMBERS as f64,
            MAX_MEMBERS as f64,
        ),
        max_members,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn expedition_validation_and_groups() {
        let core: Vec<f64> = (1..=9).map(|x| x as f64).collect();
        assert!(expedition_valid_groups(true, &core, false, false, &[]));
        assert!(!expedition_valid_groups(true, &core, true, true, &core));
        assert_eq!(expedition_capacity(true, &core, false, false, &[]), 9);

        let mut expanded: Vec<f64> = (1..=40).map(|x| x as f64).collect();
        assert!(expedition_valid_groups(
            true, &expanded, true, true, &core
        ));
        assert_eq!(
            expedition_capacity(true, &expanded, true, true, &core),
            40
        );
        assert!(expedition_is_helper(&expanded, &core, true, 10.0));
        assert!(!expedition_is_helper(&expanded, &core, true, 1.0));

        let groups = expedition_groups(&expanded, Some(&core));
        assert_eq!(groups.len(), 5);
        assert_eq!(
            groups.iter().map(Vec::len).collect::<Vec<_>>(),
            vec![9, 9, 9, 9, 4]
        );

        let group2 = expedition_party_member_indices(&expanded, &core, 10.0, &expanded);
        assert_eq!(group2, (9_u32..18_u32).collect::<Vec<_>>());

        expanded.push(41.0);
        assert!(!expedition_valid_groups(
            true, &expanded, true, true, &core
        ));
        assert_eq!(
            expedition_capacity(true, &expanded, true, true, &core),
            9
        );
    }

    #[test]
    fn raid_role_and_armor_math() {
        assert_eq!(raid_role(true, "buffer"), "damage");
        assert_eq!(raid_role(false, "spoiler"), "damage");
        assert_eq!(raid_role(false, "crafter"), "damage");
        assert_eq!(raid_role(false, "archer"), "damage");
        assert_eq!(raid_role(false, "tank"), "tank");
        assert_eq!(raid_role(false, "healer"), "healer");

        // Full body slot 15 replaces 10 and 11 with weight 2
        let (w, r) = core_armor_summary(&[15, 10, 11, 12, 9], &[2.0, 1.0, 1.0, 2.0, 2.0]).unwrap();
        assert_eq!(w, 4);
        assert!((r - 2.0).abs() < 1e-12);

        assert!(tank_armor_requirement(48.0, 45.0, 2.0) < 2.0);
        assert!(tank_armor_requirement(69.0, 65.0, 3.5) > 2.0);
    }

    #[test]
    fn combat_capable_and_effective_level() {
        // Caster buffer is always capable without readiness
        assert!(combat_capable(
            "buffer",
            false,
            false,
            false,
            0.0,
            0.0,
            0.0,
            0.0,
            50.0,
            50.0,
            2.0,
            None,
            None
        ));
        // Damage needs weapon + >=2 armor
        assert!(combat_capable(
            "dps", true, true, true, 2.0, 0.0, 0.0, 1.0, 50.0, 50.0, 2.0, None, None
        ));
        assert!(!combat_capable(
            "dps", false, true, true, 1.0, 5.0, 5.0, 70.0, 50.0, 50.0, 2.0, None, None
        ));
        // Tank with complete C-grade core armor (weight 4 >= 3) qualifies for B-grade boss (rank 3)
        assert!(combat_capable(
            "tank",
            false,
            false,
            true,
            5.0,
            1.0,
            1.75,
            55.0,
            55.0,
            55.0,
            3.0,
            Some(4.0),
            Some(2.0)
        ));
        // Tank with incomplete core armor (weight 2 < 3) does not
        assert!(!combat_capable(
            "tank",
            false,
            false,
            true,
            3.0,
            1.0,
            1.5,
            55.0,
            55.0,
            55.0,
            3.0,
            Some(2.0),
            Some(2.0)
        ));
        // Tank effective combat level
        let eff = effective_combat_level(55.0, 60.0, 5.0, 2.0, "tank", false);
        assert!((eff - (55.0 + 2.0 * 0.65 + 0.45 + 0.45)).abs() < 1e-12);
    }

    #[test]
    fn composition_and_member_selection() {
        let comp_members = vec![
            CompositionMemberInput {
                raid_role: "tank".into(),
                is_music_fighter: false,
                is_healing_buffer: false,
                capable_healer: false,
                capable_main_buffer: false,
                capable_healing_buffer: false,
            },
            CompositionMemberInput {
                raid_role: "buffer".into(),
                is_music_fighter: false,
                is_healing_buffer: true,
                capable_healer: false,
                capable_main_buffer: true,
                capable_healing_buffer: true,
            },
            CompositionMemberInput {
                raid_role: "buffer".into(),
                is_music_fighter: false,
                is_healing_buffer: true,
                capable_healer: false,
                capable_main_buffer: true,
                capable_healing_buffer: true,
            },
            CompositionMemberInput {
                raid_role: "damage".into(),
                is_music_fighter: true,
                is_healing_buffer: false,
                capable_healer: false,
                capable_main_buffer: false,
                capable_healing_buffer: false,
            },
            CompositionMemberInput {
                raid_role: "damage".into(),
                is_music_fighter: true,
                is_healing_buffer: false,
                capable_healer: false,
                capable_main_buffer: false,
                capable_healing_buffer: false,
            },
            CompositionMemberInput {
                raid_role: "damage".into(),
                is_music_fighter: false,
                is_healing_buffer: false,
                capable_healer: false,
                capable_main_buffer: false,
                capable_healing_buffer: false,
            },
            CompositionMemberInput {
                raid_role: "damage".into(),
                is_music_fighter: false,
                is_healing_buffer: false,
                capable_healer: false,
                capable_main_buffer: false,
                capable_healing_buffer: false,
            },
        ];
        let res = composition(&comp_members, 7.0);
        assert!(res.ready);
        assert_eq!(res.reason, "raid_ready");
        assert_eq!(res.healing_buffers, 2);
        assert_eq!(res.music_fighters, 2);
        assert_eq!(res.damage_roles, 4);

        let res_small = composition(&comp_members, 9.0);
        assert!(!res_small.ready);
        assert_eq!(res_small.reason, "raid_roster_small");
        assert_eq!(res_small.deficit_members, 2.0);
    }

    #[test]
    fn rank_and_select_with_nan_safe() {
        let rank_inputs = vec![
            RankMemberInput {
                id: 10.0,
                activity: "hunting".into(),
                has_travel: false,
                strength: f64::NAN,
                level: 50.0,
            },
            RankMemberInput {
                id: 2.0,
                activity: "shopping".into(),
                has_travel: false,
                strength: 100.0,
                level: 55.0,
            },
            RankMemberInput {
                id: 1.0,
                activity: "hunting".into(),
                has_travel: false,
                strength: 80.0,
                level: 50.0,
            },
        ];
        let order = rank_raid_members(&rank_inputs, &[2.0]);
        assert_eq!(order, vec![1, 2, 0]);
    }
}
