//! Pure C4 siege readiness scoring, route guard pressure, and roster planning.

use crate::attack_plan::{
    BotRoleKind, PlanMember, camp_guard, form_party_plan, hand_breach_seconds,
};
use crate::profiles_data::Point3;
use crate::rules::{ZoneArea, contains_zone, distance_3d};
use std::collections::{HashMap, HashSet};

pub const C_GEAR_WEIGHT: f64 = 0.55;
pub const GLUDIO_STRENGTH: f64 = 12.0 + 15.0 * C_GEAR_WEIGHT;
pub const DION_STRENGTH: f64 = 27.0;
pub const STRENGTH_EPSILON: f64 = 1e-9;
pub const MIN_ENROLLMENT_STRENGTH: f64 = 0.9;
pub const GUARD_RANGE: f64 = 950.0;

#[derive(Clone, Debug)]
pub struct EquippedGearSlot {
    pub slot: i32,
    pub rank: i32,
}

pub fn member_strength(
    level: i32,
    b_rank: i32,
    expertise: i32,
    items: &[Vec<EquippedGearSlot>],
) -> f64 {
    // The C4 paperdoll counts the helmet and treats a one-piece suit as
    // its actual slot, exactly like BotSiegeReadiness.memberStrength.
    let mut armor = [-1_i32; 16];
    let mut weapon_rank = -1;
    let mut highest_rank = 0;
    for entry in items.iter().flatten() {
        highest_rank = highest_rank.max(entry.rank);
        match entry.slot {
            7 | 14 => weapon_rank = weapon_rank.max(entry.rank),
            6 | 9 | 10 | 11 | 12 | 15 => {
                let slot = &mut armor[entry.slot as usize];
                *slot = (*slot).max(entry.rank);
            }
            _ => {}
        }
    }
    let mut armor_weight = 0.0;
    let mut armor_rank_sum = 0.0;
    for rank in armor.into_iter().filter(|&r| r >= 0) {
        armor_weight += 1.0;
        armor_rank_sum += f64::from(rank);
    }
    let lvl = if level == 0 { 1.0 } else { level as f64 };
    let armor_rank = if armor_weight > 0.0 {
        armor_rank_sum / armor_weight
    } else {
        0.0
    };
    let grade = (weapon_rank as f64).min(armor_rank);
    let gear = (1.0 + (grade - b_rank as f64) * (1.0 - C_GEAR_WEIGHT)).max(0.0)
        * (armor_weight / 4.0).min(1.0);
    let grade_penalty = if highest_rank > expertise { 0.22 } else { 1.0 };
    ((lvl - 50.0) / 15.0).max(0.0) * gear * grade_penalty
}

#[derive(Clone, Debug)]
pub struct GuardSpawn {
    pub point: Point3,
    pub level: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RoutePressure {
    pub total: f64,
    pub peak: f64,
}

pub fn route_pressure(
    points: &[Point3],
    posts: &[Vec<ZoneArea>],
    guards: &[GuardSpawn],
) -> RoutePressure {
    let mut loads = vec![0.0; points.len()];
    let mut total = 0.0;

    let mut nearby = vec![false; points.len()];
    for guard in guards {
        let mut any_nearby = false;
        for (idx, &pt) in points.iter().enumerate() {
            nearby[idx] = distance_3d(pt, guard.point) <= GUARD_RANGE;
            any_nearby |= nearby[idx];
        }
        if !any_nearby && !posts.iter().any(|areas| contains_zone(guard.point, areas)) {
            continue;
        }
        let weight = (1.0 + (guard.level - 56.0) / 14.0).max(0.5);
        total += weight;
        for (idx, exposed) in nearby.iter().copied().enumerate() {
            if exposed {
                loads[idx] += weight;
            }
        }
    }

    let peak = loads.into_iter().fold(0.0_f64, f64::max);
    RoutePressure { total, peak }
}

pub fn required_strength_from_pressure(
    pressure: RoutePressure,
    dion_reference: RoutePressure,
) -> f64 {
    DION_STRENGTH * (pressure.total / dion_reference.total).max(pressure.peak / dion_reference.peak)
}

#[derive(Clone, Debug)]
pub struct ReadinessMember {
    pub character_id: i32,
    pub level: i32,
    pub strength: f64,
    pub is_ranged: bool,
    pub is_tank: bool,
    pub is_healer: bool,
    pub can_buff: bool,
    pub has_recharge: bool,
    pub has_party_buff: bool,
    pub has_aggression: bool,
    pub can_heal_others: bool,
    pub has_siege_skill: bool,
    pub can_attack_gate_by_hand: bool,
    pub role_kind: BotRoleKind,
}

#[derive(Clone, Debug)]
pub struct ReadinessApproach {
    pub door_id: i32,
    pub is_golem: bool,
    pub step_doors: Vec<(i32, bool)>,
    pub seal_count: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct RosterPlan {
    pub parties: Vec<Vec<i32>>,
    pub engineers: Vec<i32>,
    pub reserve: Vec<i32>,
    pub reinforcements: Vec<i32>,
}

fn to_plan_member(m: &ReadinessMember) -> PlanMember {
    PlanMember {
        character_id: m.character_id,
        level: m.level,
        is_ranged: m.is_ranged,
        is_tank: m.is_tank,
        is_healer: m.is_healer,
        can_buff: m.can_buff,
        has_recharge: m.has_recharge,
        has_party_buff: m.has_party_buff,
        role_kind: m.role_kind,
    }
}

fn can_breach_by_hand(
    approaches: &[ReadinessApproach],
    door_hps: &HashMap<i32, f64>,
    seal_seconds: f64,
    fighters: &[&ReadinessMember],
    reserve: &[i32],
    duration_ms: f64,
) -> bool {
    let melee: Vec<&ReadinessMember> = fighters
        .iter()
        .copied()
        .filter(|m| m.strength >= C_GEAR_WEIGHT && m.can_attack_gate_by_hand)
        .collect();
    let reserve_set: HashSet<i32> = reserve.iter().copied().collect();
    let outside = melee
        .iter()
        .filter(|m| !reserve_set.contains(&m.character_id))
        .count();

    approaches.iter().any(|approach| {
        if approach.is_golem {
            return false;
        }
        let mut seconds = hand_breach_seconds(
            door_hps.get(&approach.door_id).copied().unwrap_or(0.0),
            outside,
        );
        for &(gate_door_id, is_golem) in &approach.step_doors {
            if is_golem {
                return false;
            }
            seconds += hand_breach_seconds(
                door_hps.get(&gate_door_id).copied().unwrap_or(0.0),
                melee.len(),
            );
        }
        seconds += approach.seal_count as f64 * seal_seconds;
        seconds * 1000.0 < duration_ms
    })
}

pub struct PlanRosterInput<'a> {
    pub members: &'a [ReadinessMember],
    pub leader_id: i32,
    pub required: f64,
    pub min_engineers: usize,
    pub approaches: &'a [ReadinessApproach],
    pub door_hps: &'a [(i32, f64)],
    pub seal_seconds: f64,
    pub duration_ms: f64,
}

pub fn plan_roster(input: &PlanRosterInput<'_>) -> Option<RosterPlan> {
    let PlanRosterInput {
        members,
        leader_id,
        required,
        min_engineers,
        approaches,
        door_hps,
        seal_seconds,
        duration_ms,
    } = *input;

    let mut fighters: Vec<&ReadinessMember> = members.iter().collect();
    fighters.sort_by(|a, b| {
        b.strength
            .partial_cmp(&a.strength)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.character_id.cmp(&b.character_id))
    });

    let total_strength: f64 = fighters.iter().map(|f| f.strength).sum();
    if total_strength + STRENGTH_EPSILON < required * MIN_ENROLLMENT_STRENGTH {
        return None;
    }

    let has_tank = fighters
        .iter()
        .any(|f| f.strength >= C_GEAR_WEIGHT && f.is_tank && f.has_aggression);
    let has_healer = fighters
        .iter()
        .any(|f| f.strength >= C_GEAR_WEIGHT && f.can_heal_others);
    if !has_tank || !has_healer {
        return None;
    }

    let engineers: Vec<i32> = fighters
        .iter()
        .filter(|f| f.has_siege_skill)
        .take(2)
        .map(|f| f.character_id)
        .collect();
    if engineers.len() < min_engineers {
        return None;
    }

    let eng_set: HashSet<i32> = engineers.iter().copied().collect();
    let extra_ids: Vec<i32> = fighters
        .iter()
        .filter(|f| {
            f.strength < C_GEAR_WEIGHT
                && f.character_id != leader_id
                && !eng_set.contains(&f.character_id)
        })
        .map(|f| f.character_id)
        .collect();

    let plan_members: Vec<PlanMember> = members.iter().map(to_plan_member).collect();
    let formation = form_party_plan(&plan_members, leader_id, &engineers, &extra_ids)?;
    let reserve = camp_guard(&plan_members, leader_id, &engineers, &extra_ids);

    let door_hp_map: HashMap<i32, f64> = door_hps.iter().copied().collect();
    if engineers.is_empty()
        && !can_breach_by_hand(
            approaches,
            &door_hp_map,
            seal_seconds,
            &fighters,
            &reserve,
            duration_ms,
        )
    {
        return None;
    }

    let mut surplus = (total_strength - required).max(0.0) + STRENGTH_EPSILON;
    let mut optional: HashSet<i32> = extra_ids.iter().copied().collect();
    optional.extend(formation.overflow.iter().copied());

    let mut reinforcements: Vec<i32> = Vec::new();
    let mut supplied: Vec<&ReadinessMember> = fighters.clone();

    for entry in fighters.iter().rev() {
        let id = entry.character_id;
        if !optional.contains(&id) {
            continue;
        }
        if entry.strength > surplus {
            break;
        }
        if engineers.is_empty() && entry.strength >= C_GEAR_WEIGHT && entry.can_attack_gate_by_hand
        {
            let next_supplied: Vec<&ReadinessMember> = supplied
                .iter()
                .copied()
                .filter(|f| f.character_id != id)
                .collect();
            if !can_breach_by_hand(
                approaches,
                &door_hp_map,
                seal_seconds,
                &next_supplied,
                &reserve,
                duration_ms,
            ) {
                continue;
            }
            supplied = next_supplied;
        }
        surplus -= entry.strength;
        reinforcements.push(id);
    }
    reinforcements.reverse();

    Some(RosterPlan {
        parties: formation.parties,
        engineers,
        reserve,
        reinforcements,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn member_strength_scores_b_grade_level_65_as_one() {
        let items = vec![
            vec![EquippedGearSlot { slot: 7, rank: 3 }],
            vec![EquippedGearSlot { slot: 6, rank: 3 }],
            vec![EquippedGearSlot { slot: 15, rank: 3 }],
            vec![EquippedGearSlot { slot: 9, rank: 3 }],
            vec![EquippedGearSlot { slot: 12, rank: 3 }],
        ];
        let s = member_strength(65, 3, 3, &items);
        assert!((s - 1.0).abs() < 1e-9);
    }

    #[test]
    fn count_actual_equipped_slots_and_use_skill_expertise_for_the_penalty() {
        let mut items = vec![
            vec![EquippedGearSlot { slot: 14, rank: 3 }],
            vec![EquippedGearSlot { slot: 15, rank: 3 }],
        ];
        assert_eq!(member_strength(65, 3, 3, &items), 0.25);
        items.push(vec![EquippedGearSlot { slot: 6, rank: 3 }]);
        items.push(vec![EquippedGearSlot { slot: 6, rank: 1 }]);
        assert_eq!(member_strength(65, 3, 3, &items), 0.5);
        items.push(vec![EquippedGearSlot { slot: 3, rank: 4 }]);
        assert_eq!(member_strength(65, 3, 3, &items), 0.11);
        assert_eq!(member_strength(65, 3, 4, &items), 0.5);
    }
}
