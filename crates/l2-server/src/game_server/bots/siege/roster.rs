//! Bridge the actual learned skills and equipped kit into the C4 siege
//! planner. Re-evaluate at muster, as the clan may have changed after filing.
use super::*;
use l2_bot_ops_core::bot_roles::{self as roles, ActorRoleInput};
use l2_hot_combat_core::shots::normalize_rank;
use l2_siege_core::{
    attack_plan::{BotRoleKind, PlanMember, form_party_plan},
    readiness::{
        EquippedGearSlot, PlanRosterInput, ReadinessMember, RosterPlan, member_strength,
        plan_roster,
    },
};

pub(super) fn role(b: &BotState) -> ActorRoleInput {
    ActorRoleInput {
        class_id: Some(b.class_id as i64),
        level: Some(b.level as f64),
        bot_character_id: Some(b.id),
    }
}
pub(super) fn skill(b: &BotState, id: i32) -> Option<i32> {
    b.profile
        .as_ref()?
        .kit
        .skills
        .iter()
        .find(|s| s.0 == id && s.1 > 0)
        .map(|s| s.1)
}

fn member(world: &LoadedWorldData, b: &BotState) -> Option<ReadinessMember> {
    let p = b.profile.as_ref()?;
    let mut gear = Vec::with_capacity(16);
    for item in &p.kit.items {
        if !item.equipped || item.amount < 1 || item.slot <= 0 {
            continue;
        }
        if let Some(meta) = world.static_world.get_item_meta(item.self_id) {
            let rank = roles::rank_index(normalize_rank(&meta.rank)).max(0);
            gear.push(EquippedGearSlot {
                slot: item.slot,
                rank,
            });
        }
    }
    let level = b.level;
    let expertise = skill(b, 239)
        .unwrap_or_else(|| roles::rank_index(roles::grade_for_level(level as f64).rank));
    let strength = member_strength(level, roles::rank_index("b"), expertise, &[gear]);
    let actor = role(b);
    let kind = roles::infer_role(&actor);
    let is_ranged = roles::is_ranged_role(kind);
    Some(ReadinessMember {
        character_id: i32::try_from(b.id).ok()?,
        level,
        strength,
        is_ranged,
        is_tank: roles::is_tank(&actor),
        is_healer: roles::is_healer(&actor),
        can_buff: roles::can_buff(&actor),
        has_recharge: skill(b, 1013).is_some(),
        has_party_buff: p.tactics.buffs.iter().any(|buff| !buff.self_only),
        has_aggression: skill(b, 28).is_some(),
        can_heal_others: p.tactics.restores.iter().any(|s| !s.self_only && !s.mana),
        has_siege_skill: rules::SIEGE_SUMMONS
            .iter()
            .any(|&id| skill(b, id).is_some()),
        can_attack_gate_by_hand: !is_ranged && !roles::uses_caster_weapon_combat(&actor),
        role_kind: match kind {
            "mage" => BotRoleKind::Mage,
            "archer" => BotRoleKind::Archer,
            _ => BotRoleKind::Other,
        },
    })
}

pub(super) struct Roster {
    pub leader: i32,
    pub members: Vec<ReadinessMember>,
}
impl Roster {
    pub fn read(world: &LoadedWorldData, l: &LivingWorld, c: &SimClan) -> Option<Self> {
        let leader = i32::try_from(c.leader_id).ok()?;
        if !c.members.contains(&c.leader_id) {
            return None;
        }
        let mut members = Vec::with_capacity(c.members.len());
        for &id in &c.members {
            let b = l.bots.get(*l.by_id.get(&id)?)?;
            if b.id != id || b.clan_id != c.id {
                return None;
            }
            members.push(member(world, b)?);
        }
        members.sort_unstable_by_key(|m| m.character_id);
        Some(Self { leader, members })
    }
    pub fn attack(&self, route: &Campaign, strength: f64, duration: i64) -> Option<RosterPlan> {
        if self.members.len() < 9 || !strength.is_finite() || strength <= 0. {
            return None;
        }
        plan_roster(&PlanRosterInput {
            members: &self.members,
            leader_id: self.leader,
            required: strength,
            min_engineers: route.min_engineers,
            approaches: &route.readiness,
            door_hps: &route.door_hps,
            seal_seconds: SEAL_MS as f64 / 1000.,
            duration_ms: duration as f64,
        })
    }

    /// The owner defends with everyone available, including a small or
    /// depleted force. Attacker strength is a filing condition only.
    pub fn defense(&self) -> RosterPlan {
        let members: Vec<_> = self
            .members
            .iter()
            .map(|m| PlanMember {
                character_id: m.character_id,
                level: m.level,
                is_ranged: m.is_ranged,
                is_tank: m.is_tank,
                is_healer: m.is_healer,
                can_buff: m.can_buff,
                has_recharge: m.has_recharge,
                has_party_buff: m.has_party_buff,
                role_kind: m.role_kind,
            })
            .collect();
        let parties = form_party_plan(&members, self.leader, &[], &[])
            .filter(|p| p.overflow.is_empty())
            .map(|p| p.parties)
            .unwrap_or_else(|| {
                members
                    .chunks(9)
                    .map(|g| g.iter().map(|m| m.character_id).collect())
                    .collect()
            });
        RosterPlan {
            parties,
            engineers: Vec::new(),
            reserve: Vec::new(),
            reinforcements: Vec::new(),
        }
    }
}
