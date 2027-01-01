//! BotPvpTactics.control. Only real, current attackers may be disabled.
//! A short shared reservation covers the cast and avoids duplicate costs.
use super::*;
use crate::game_server::bots::tactics::Attack;
use crate::game_server::effects;
use l2_hot_combat_core::EffectKind;
use l2_skills_core::skill_rules::SkillSemantic;

#[derive(Debug)]
pub(super) struct Claim {
    caster: i64,
    target: i64,
    skill: u32,
    key: Option<Box<str>>,
    until: u64,
}

impl Claim {
    pub(super) fn protects(&self, id: i64, skip: Option<i64>, now: u64) -> bool {
        self.target == id
            && Some(self.caster) != skip
            && now < self.until
            && self.key.as_deref().is_some_and(protected_key)
    }
    fn covers(&self, id: i64, skill: u32, key: Option<&str>, now: u64) -> bool {
        self.target == id
            && now < self.until
            && match key {
                Some(k) => self.key.as_deref() == Some(k),
                None => self.skill == skill,
            }
    }
    pub(super) fn live(&self, now: u64) -> bool {
        now < self.until
    }
}

fn useful(
    s: &SkillSemantic,
    skill: u32,
    p: &ConnSession,
    primary: bool,
    flee: bool,
    wall: u64,
) -> bool {
    let Some(actor) = p.actor.as_ref() else {
        return false;
    };
    let name = s.effect.as_deref().unwrap_or("");
    if flee
        && !["sleep", "fear", "root", "stun", "slow"]
            .iter()
            .any(|e| name.contains(e))
    {
        return false;
    }
    if !flee && primary && protected_key(name) {
        return false;
    }
    let role = l2_bot_ops_core::bot_roles::infer_role(&power::role(actor));
    if name == "silence" && !matches!(role, "mage" | "healer" | "buffer")
        || name == "physical_mute" && matches!(role, "mage" | "healer")
    {
        return false;
    }
    let dispel = matches!(s.skill_type.as_str(), "cancel" | "bane");
    let mut has_buff = false;
    for e in p
        .effects
        .iter()
        .filter(|e| e.expires_at_ms.is_none_or(|until| until > wall))
    {
        if e.id == skill || (!name.is_empty() && e.key == name) {
            return false;
        }
        if dispel {
            has_buff |= e.kind != EffectKind::Debuff
                && e.dispellable
                && !e.toggle
                && s.bane_stack_families.is_none_or(|families| {
                    e.stack_family
                        .as_deref()
                        .is_some_and(|k| families.contains(&k))
                });
        } else if s.stack_family.is_some()
            && s.stack_family == e.stack_family
            && e.stack_order >= s.stack_order.unwrap_or(0.)
        {
            return false;
        }
    }
    !dispel || has_buff
}

#[derive(Clone, Copy)]
pub(in crate::game_server::bots::bot_visibility) struct Cast {
    pub target: i64,
    pub attack: Attack,
    owner: i64,
}
impl Cast {
    pub(in crate::game_server::bots::bot_visibility) fn reserve(
        self,
        w: &LoadedWorldData,
        s: &mut WorldState,
        caster: i64,
        now: u64,
    ) {
        let claims = s
            .sim
            .living
            .bot_visibility
            .defense
            .claims
            .entry(self.owner)
            .or_default();
        let skill = self.attack.skill;
        let Some(sem) = w.attack_effects.control(skill.skill_id, skill.level) else {
            return;
        };
        claims.retain(|c| c.live(now));
        claims.push(Claim {
            caster,
            target: self.target,
            skill: skill.skill_id,
            key: sem.effect.as_deref().map(Into::into),
            until: now.saturating_add(8000),
        });
    }
}

pub(in crate::game_server::bots::bot_visibility) fn choose(
    w: &LoadedWorldData,
    s: &mut WorldState,
    id: i64,
    primary: i64,
    flee: bool,
    now: u64,
    wall: u64,
) -> Option<Cast> {
    let l = &s.sim.living;
    let b = &l.bots[*l.by_id.get(&id)?];
    let kit = &b.profile.as_ref()?.tactics.controls;
    if kit.is_empty() {
        return None;
    }
    let a = position(s, id)?;
    let defense = &l.bot_visibility.defense;
    let history = defense.members.get(&id)?;
    let (owner, team) = roster(s, id);
    let claims = defense
        .claims
        .get(&owner)
        .map(Vec::as_slice)
        .unwrap_or_default();
    let focus = if flee {
        super::encounter::nearest(s, id, now, false)?.0
    } else {
        primary
    };
    // Protect the focus for damage. On retreat, stop the nearest pursuer first.
    for on_focus in [flee, !flee] {
        for target in defense
            .opponents(id, history, now)
            .filter(|&k| (k == focus) == on_focus)
        {
            let Some(p) = player(s, target) else {
                continue;
            };
            if effects::player_impairments(p, wall).disabled
                || protected(Some(w), s, &team, target, id, wall, now)
                || claims.iter().any(|c| c.protects(target, None, now))
            {
                continue;
            }
            let Some(t) = position(s, target) else {
                continue;
            };
            let dx = f64::from(a.x - t.x);
            let dy = f64::from(a.y - t.y);
            let dist = dx.hypot(dy).hypot(f64::from(a.z - t.z));
            for c in kit {
                let Some(sem) = w.attack_effects.control(c.id, c.level) else {
                    continue;
                };
                if claims
                    .iter()
                    .any(|x| x.covers(target, c.id, sem.effect.as_deref(), now))
                {
                    continue;
                }
                let Some(attack) = c.ready(w, sem, b, &a, dist, now) else {
                    continue;
                };
                if !useful(sem, c.id, p, on_focus, flee, wall) {
                    continue;
                }
                let pos = |e: &EntitySnapshot| {
                    (e.x.round() as i32, e.y.round() as i32, e.z.round() as i32)
                };
                if !s.geodata.has_line_of_sight(pos(&a), pos(&t)) {
                    break;
                }
                return Some(Cast {
                    owner,
                    target,
                    attack,
                });
            }
        }
    }
    None
}

#[allow(clippy::too_many_arguments)]
pub(in crate::game_server::bots::bot_visibility) fn land(
    w: &LoadedWorldData,
    db: &Arc<Mutex<WorldStore>>,
    s: &mut WorldState,
    source: u32,
    caster_level: i32,
    cast: &BotPendingSkill,
    rule: &SkillSemantic,
    wall: u64,
    out: &mut Vec<OutboundCmd>,
) {
    use crate::game_server::bots::tactics::debuffs;
    use crate::game_server::skills::{CastLandingKind, Dispel};
    let skill = cast.skill;
    let target = cast.target_id;
    let packet = encode_magic_skill_launched(
        source as i32,
        skill.skill_id as i32,
        skill.level,
        &[target as i32],
    );
    broadcast_bot_packet_in_state(s, i64::from(source), &packet, out);
    s.sim.living.work.pvp_spells += 1;
    s.sim.living.work.pvp_controls += 1;
    pvp::mark_bot_attack(s, i64::from(source), target);
    match rule.skill_type.as_str() {
        "cancel" | "bane" => {
            let dispel = Dispel {
                skill_id: skill.skill_id,
                skill_level: skill.level,
                target_id: target,
                force: true,
                area_radius: 0.,
                landing_kind: if rule.skill_type == "bane" {
                    CastLandingKind::Bane
                } else {
                    CastLandingKind::Cancel
                },
                is_enemy_target: true,
                is_seed_skill: false,
                magic_level: skill.magic_level,
                magic_skill: skill.magic,
            };
            let n = skills::dispel(w, db, s, source, dispel, wall, out);
            s.sim.living.work.pvp_dispels += n as u64;
        }
        "effect" => debuffs::on_hit(
            w,
            db,
            s,
            source,
            target,
            caster_level,
            skill,
            cast.shots,
            wall,
            out,
        ),
        _ => {}
    }
}

#[cfg(test)]
mod tests;
