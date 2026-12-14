//! Pure C4 siege party formation, camp guard assignment, and approach selection.

use crate::profiles_data::Point3;
use crate::rules::distance_3d;
use std::collections::HashSet;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum BotRoleKind {
    Mage = 0,
    Archer = 1,
    Other = 2,
}

#[derive(Clone, Debug)]
pub struct PlanMember {
    pub character_id: i32,
    pub level: i32,
    pub is_ranged: bool,
    pub is_tank: bool,
    pub is_healer: bool,
    pub can_buff: bool,
    pub has_recharge: bool,
    pub has_party_buff: bool,
    pub role_kind: BotRoleKind,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PartyPlan {
    pub parties: Vec<Vec<i32>>,
    pub overflow: Vec<i32>,
}

#[derive(Clone, Debug)]
pub struct ApproachCandidate {
    pub index: usize,
    pub is_golem: bool,
    pub outside: Point3,
    pub defenders: usize,
    pub door_hp: f64,
}

pub fn hand_breach_seconds(hp: f64, melee_count: usize) -> f64 {
    if melee_count > 0 {
        hp / (melee_count as f64 * 65.0)
    } else {
        f64::INFINITY
    }
}

pub fn overwhelmed(member_count: usize, outside_count: usize, flag_hp: Option<f64>) -> bool {
    flag_hp == Some(0.0) && outside_count * 5 > member_count * 4
}

pub fn form_supported_parties(
    members: &[PlanMember],
    leader_id: i32,
    engineers: &[i32],
) -> Vec<Vec<i32>> {
    if members.is_empty() {
        return Vec::new();
    }
    let size = members.len().div_ceil(9);
    let mut sorted: Vec<&PlanMember> = members.iter().collect();
    sorted.sort_by_key(|m| m.character_id);
    let Some(leader_pos) = sorted.iter().position(|m| m.character_id == leader_id) else {
        return Vec::new();
    };
    let leader = sorted[leader_pos];
    let mut remaining: Vec<&PlanMember> = sorted
        .iter()
        .copied()
        .filter(|m| m.character_id != leader_id)
        .collect();

    let engineer_set: HashSet<i32> = engineers.iter().copied().collect();
    let mut groups: Vec<Vec<&PlanMember>> = (0..size).map(|_| Vec::new()).collect();
    groups[0].push(leader);

    let mut idx = 0;
    while idx < remaining.len() {
        if engineer_set.contains(&remaining[idx].character_id) {
            let m = remaining.remove(idx);
            groups[0].push(m);
        } else {
            idx += 1;
        }
    }

    let passes: [fn(&PlanMember) -> bool; 7] = [
        |m| m.has_recharge,
        |m| m.is_healer,
        |m| m.has_party_buff,
        |m| m.is_tank,
        |m| m.role_kind == BotRoleKind::Mage,
        |m| m.role_kind == BotRoleKind::Archer,
        |_| true,
    ];

    for pred in passes {
        let mut i = 0;
        let mut matched = Vec::new();
        while i < remaining.len() {
            if pred(remaining[i]) {
                matched.push(remaining.remove(i));
            } else {
                i += 1;
            }
        }
        for member in matched {
            let ranged = member.is_ranged;
            let is_buffer = member.has_party_buff;
            let mut best_idx: Option<usize> = None;
            for (g_idx, group) in groups.iter().enumerate() {
                if group.len() >= 9 {
                    continue;
                }
                let replace = match best_idx {
                    None => true,
                    Some(b_idx) => {
                        let a = group;
                        let b = &groups[b_idx];
                        let mana_a = i32::from(ranged && a.iter().any(|s| s.has_recharge));
                        let mana_b = i32::from(ranged && b.iter().any(|s| s.has_recharge));
                        let buf_cmp = if is_buffer {
                            i32::from(a.iter().any(|s| s.has_party_buff))
                                .cmp(&i32::from(b.iter().any(|s| s.has_party_buff)))
                        } else {
                            std::cmp::Ordering::Equal
                        };
                        let cf_a = i32::from(ranged && groups.len() > 1 && g_idx == 1);
                        let cf_b = i32::from(ranged && groups.len() > 1 && b_idx == 1);
                        let match_a = a.iter().filter(|m| pred(m)).count();
                        let match_b = b.iter().filter(|m| pred(m)).count();

                        mana_b
                            .cmp(&mana_a)
                            .then(buf_cmp)
                            .then_with(|| cf_b.cmp(&cf_a))
                            .then_with(|| match_a.cmp(&match_b))
                            .then_with(|| a.len().cmp(&b.len()))
                            == std::cmp::Ordering::Less
                    }
                };
                if replace {
                    best_idx = Some(g_idx);
                }
            }
            if let Some(g_idx) = best_idx {
                groups[g_idx].push(member);
            }
        }
    }

    let valid = groups.iter().all(|group| {
        group.iter().any(|m| m.has_party_buff)
            && (!group.iter().any(|m| m.is_ranged) || group.iter().any(|m| m.has_recharge))
    });
    if !valid {
        return Vec::new();
    }

    groups
        .into_iter()
        .map(|g| g.into_iter().map(|m| m.character_id).collect())
        .collect()
}

pub fn form_party_plan(
    members: &[PlanMember],
    leader_id: i32,
    engineers: &[i32],
    reinforcements: &[i32],
) -> Option<PartyPlan> {
    let formed = form_supported_parties(members, leader_id, engineers);
    if !formed.is_empty() {
        return Some(PartyPlan {
            parties: formed,
            overflow: Vec::new(),
        });
    }

    let extra: HashSet<i32> = reinforcements.iter().copied().collect();
    let eng_set: HashSet<i32> = engineers.iter().copied().collect();
    let mut essential = Vec::new();
    let mut fighters = Vec::new();
    for member in members {
        if member.character_id == leader_id
            || eng_set.contains(&member.character_id)
            || member.has_party_buff
            || member.has_recharge
            || member.is_tank
            || member.is_healer
        {
            essential.push(member.clone());
        } else {
            fighters.push(member.clone());
        }
    }
    fighters.sort_by(|a, b| {
        extra
            .contains(&a.character_id)
            .cmp(&extra.contains(&b.character_id))
            .then_with(|| b.level.cmp(&a.level))
            .then_with(|| a.character_id.cmp(&b.character_id))
    });

    let mut best_formed: Vec<Vec<i32>> = Vec::new();
    let mut capacity = ((members.len().saturating_sub(1)) / 9) * 9;
    while capacity >= essential.len() && capacity > 0 {
        let mut pool = essential.clone();
        pool.extend(fighters.iter().take(capacity - essential.len()).cloned());
        best_formed = form_supported_parties(&pool, leader_id, engineers);
        if !best_formed.is_empty() {
            break;
        }
        if capacity < 9 {
            break;
        }
        capacity -= 9;
    }
    if best_formed.is_empty() {
        return None;
    }

    let assigned: HashSet<i32> = best_formed.iter().flatten().copied().collect();
    let rechargers: HashSet<i32> = members
        .iter()
        .filter(|m| m.has_recharge)
        .map(|m| m.character_id)
        .collect();
    let mut overflow_groups: Vec<Vec<i32>> = Vec::new();
    for member in members {
        if assigned.contains(&member.character_id) {
            continue;
        }
        let target_party = best_formed.iter_mut().find(|group| {
            group.len() < 9 && (!member.is_ranged || group.iter().any(|id| rechargers.contains(id)))
        });
        if let Some(party) = target_party {
            party.push(member.character_id);
        } else {
            if overflow_groups.last().map(|g| g.len() == 9).unwrap_or(true) {
                overflow_groups.push(Vec::new());
            }
            if let Some(last) = overflow_groups.last_mut() {
                last.push(member.character_id);
            }
        }
    }
    let overflow: Vec<i32> = overflow_groups.iter().flatten().copied().collect();
    best_formed.extend(overflow_groups);
    Some(PartyPlan {
        parties: best_formed,
        overflow,
    })
}

pub fn camp_guard(
    members: &[PlanMember],
    leader_id: i32,
    engineers: &[i32],
    reinforcements: &[i32],
) -> Vec<i32> {
    let eng_set: HashSet<i32> = engineers.iter().copied().collect();
    let reinf_set: HashSet<i32> = reinforcements.iter().copied().collect();
    let mut candidates: Vec<&PlanMember> = members
        .iter()
        .filter(|m| {
            m.character_id != leader_id
                && !eng_set.contains(&m.character_id)
                && !m.is_tank
                && !m.is_healer
                && !m.can_buff
        })
        .collect();
    candidates.sort_by(|a, b| {
        reinf_set
            .contains(&b.character_id)
            .cmp(&reinf_set.contains(&a.character_id))
            .then_with(|| a.is_ranged.cmp(&b.is_ranged))
    });
    candidates
        .into_iter()
        .take(2)
        .map(|m| m.character_id)
        .collect()
}

pub fn select_approach(
    candidates: &[ApproachCandidate],
    has_engineers: bool,
    melee_count: usize,
    camp: Point3,
) -> Option<usize> {
    let mut best: Option<(usize, f64)> = None;
    for entry in candidates {
        let eligible = if entry.is_golem {
            has_engineers
        } else {
            melee_count > 0
        };
        if !eligible {
            continue;
        }
        let breach = if entry.is_golem {
            300.0 + entry.door_hp / 3000.0
        } else {
            hand_breach_seconds(entry.door_hp, melee_count)
        };
        let seconds =
            distance_3d(camp, entry.outside) / 120.0 + entry.defenders as f64 * 3.0 + breach;
        let replace = match best {
            None => true,
            Some((_, best_sec)) => seconds < best_sec,
        };
        if replace {
            best = Some((entry.index, seconds));
        }
    }
    best.map(|(idx, _)| idx)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(id: i32, buf: bool, heal: bool, rech: bool, tank: bool, ranged: bool) -> PlanMember {
        PlanMember {
            character_id: id,
            level: 65,
            is_ranged: ranged,
            is_tank: tank,
            is_healer: heal,
            can_buff: buf,
            has_recharge: rech,
            has_party_buff: buf,
            role_kind: if ranged {
                BotRoleKind::Archer
            } else {
                BotRoleKind::Other
            },
        }
    }

    #[test]
    fn forms_supported_party_and_selects_camp_guard() {
        let members = vec![
            mk(1, false, false, false, true, false),
            mk(2, true, false, true, false, false),
            mk(3, false, true, false, false, false),
            mk(4, false, false, false, false, false),
            mk(5, false, false, false, false, true),
        ];
        let plan = form_party_plan(&members, 1, &[], &[]).expect("party plan");
        assert_eq!(plan.parties.len(), 1);
        assert_eq!(plan.parties[0].len(), 5);
        assert_eq!(camp_guard(&members, 1, &[], &[5]), vec![5, 4]);
    }
}
