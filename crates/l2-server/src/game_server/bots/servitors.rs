//! A servitor belongs to an owner, never to a spatial cell. The owner's
//! record survives visibility changes. Only the visible representation has
//! an object ID, a movement controller, and an entry in the NPC grid.
use super::living_world::BotState;
mod enchant;
use crate::data_loader::{LoadedWorldData, NpcTemplate, SkillDef, SkillLevelDef};
pub(super) use enchant::Enchantment;
use l2_bot_ai_core::combat_policy as policy;
use l2_bot_ops_core::bot_roles::{ActorRoleInput, is_necromancer, is_summoner};
use l2_bot_party_core::raid_safety_retreat as js;
use l2_cold_world_core::hit_rules::{CombatView, calc_melee_atk_time};
use l2_skills_core::skill_rules::SkillSemantic;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum School {
    Summoner,
    Necromancer,
}
impl School {
    pub fn of(owner: &BotState) -> Option<Self> {
        let class_id = Some(i64::from(owner.class_id));
        if is_necromancer(class_id) {
            return Some(Self::Necromancer);
        }
        is_summoner(&ActorRoleInput {
            class_id,
            level: Some(owner.level as f64),
            bot_character_id: Some(owner.id),
        })
        .then_some(Self::Summoner)
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct Spell {
    pub id: u32,
    pub rank: i32,
    pub npc: u32,
    pub mp: f64,
    pub hp: f64,
    pub power: f64,
    pub ms: i64,
    pub charged_ms: i64,
    pub reuse: i64,
    pub range: f64,
}
#[derive(Debug, Clone, Default)]
pub(super) struct Kit {
    pub calls: Vec<Spell>,
    pub heals: Vec<Spell>,
    pub enchants: Vec<enchant::EnchantSpell>,
    pub corpse: bool,
}

impl Kit {
    // C4SkillEffects.summonRequiresItems exempts ordinary bot servitors.
    // Siege engines, cubics and player summons always use their own paths.
    #[allow(clippy::too_many_arguments)]
    pub fn learn(
        slot: &mut Option<Box<Self>>,
        school: School,
        world: &LoadedWorldData,
        def: &SkillDef,
        lv: &SkillLevelDef,
        rule: &SkillSemantic,
        ms: i64,
        speed: f64,
        reuse: i64,
        hp: f64,
    ) -> bool {
        let heal = policy::pet_heal_is_skill(def.passive, &rule.skill_type, &rule.target);
        let buff = rule.target == "pet" && js::PET_BUFF_IDS.contains(&(def.self_id as i32));
        if !heal && !buff && rule.skill_type != "summon" {
            return false;
        }
        if matches!(def.self_id, 13 | 299) || def.summon_is_cubic {
            return false;
        }
        let mut npc = rule
            .npc_id
            .map(|v| v.round() as u32)
            .filter(|id| *id > 0)
            .unwrap_or(lv.npc_id);
        let corpse = school == School::Necromancer;
        if !heal && !buff {
            let applies = if corpse {
                js::is_corpse_summon_skill
            } else {
                js::is_summon_skill
            };
            if !applies(
                def.passive,
                &rule.skill_type,
                &rule.target,
                npc.into(),
                def.summon_is_cubic,
                "summon",
            ) {
                return false;
            }
            // Some class trees point at an absent NPC at exactly one rank.
            // Use an authored sibling, never fabricate combat stats.
            if !world.npc_templates.contains_key(&npc) {
                let Some(found) = def
                    .level_defs
                    .iter()
                    .filter(|l| l.npc_id > 10 && world.npc_templates.contains_key(&l.npc_id))
                    .min_by_key(|l| l.level.abs_diff(lv.level))
                else {
                    return false;
                };
                npc = found.npc_id;
            }
        } else if (heal && lv.power <= 0.)
            || lv.item_id > 0
            || rule.item_consume_id.is_some_and(|n| n > 0.)
        {
            return false;
        }
        let kit = slot.get_or_insert_with(Default::default);
        kit.corpse = corpse;
        let spell = Spell {
            id: def.self_id,
            rank: lv.level,
            npc,
            mp: l2_hot_combat_core::calc_skill_mp_cost(rule.mp_consume.unwrap_or(lv.mp), 1., 1.),
            hp,
            power: lv.power,
            charged_ms: l2_hot_combat_core::calc_skill_hit_time(
                rule.hit_time.unwrap_or(def.hit_time as f64),
                speed,
                rule.is_magic.unwrap_or(def.spell),
                true,
                rule.static_hit_time,
            )
            .round()
            .max(250.) as i64,
            ms,
            reuse,
            range: f64::from(def.distance.max(0)),
        };
        if buff {
            if let Some(effect) = super::buffs::buff_template(def.self_id, def, lv, rule) {
                kit.enchants.push(enchant::EnchantSpell {
                    spell,
                    effect: std::sync::Arc::new(effect),
                });
                kit.enchants
                    .sort_by_key(|entry| std::cmp::Reverse(entry.spell.rank));
            }
        } else if heal {
            kit.heals.push(spell);
            kit.heals.sort_by_key(|h| std::cmp::Reverse(h.rank));
        } else {
            kit.calls.push(spell);
            kit.calls.sort_by_key(|s| std::cmp::Reverse((s.id, s.rank)));
        }
        true
    }

    pub fn choose(
        &self,
        healing: bool,
        hp: f64,
        mp: f64,
        ready: impl Fn(u32) -> bool,
    ) -> Option<Spell> {
        let options = if healing { &self.heals } else { &self.calls };
        options
            .iter()
            .find(|s| s.mp <= mp && s.hp < hp && ready(s.id))
            .copied()
    }
}

// All deadlines are absolute world times. No wall clock or EntityId is saved.
// A paid summon may still be casting during a checkpoint or a handoff.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub(in crate::game_server) struct Life {
    pub skill: u32,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub(super) enchantments: Vec<Enchantment>,
    pub rank: i32,
    pub npc: u32,
    pub hp: f64,
    pub mp: f64,
    pub arrives: i64,
    pub last: i64,
    pub left: i64,
    #[serde(default)]
    pub fraction: i64,
    pub ready: i64,
    #[serde(default)]
    pub hate: f64,
    #[serde(default)]
    pub heal_at: i64,
    #[serde(default)]
    pub heal_range: f64,
    #[serde(default)]
    pub heal: f64,
    #[serde(default)]
    pub disabled: i64,
}

impl Life {
    pub(super) fn begin(world: &LoadedWorldData, s: Spell, at: i64) -> Option<Box<Self>> {
        let n = world.npc_templates.get(&s.npc)?;
        let def = world.skill_def(s.id)?;
        let arrives = at.saturating_add(s.ms);
        let total = if def.summon_total_life_time == 0 {
            1_200_000
        } else {
            def.summon_total_life_time.max(30_000) as i64
        };
        Some(Box::new(Self {
            skill: s.id,
            enchantments: Vec::new(),
            rank: s.rank,
            npc: s.npc,
            hp: n.max_hp.max(1.),
            mp: n.max_mp.max(0.),
            arrives,
            last: arrives,
            left: total,
            fraction: 0,
            ready: arrives.saturating_add(swing(n)),
            hate: 0.,
            heal: 0.,
            heal_at: 0,
            heal_range: 0.,
            disabled: 0,
        }))
    }
    pub fn alive(&self) -> bool {
        self.hp > 0. && self.left > 0
    }
    pub fn active(&self, at: i64) -> bool {
        self.alive() && self.arrives <= at
    }
    pub fn restore(
        value: Option<serde_json::Value>,
        world: &LoadedWorldData,
        rewind: i64,
        dead: bool,
    ) -> Option<Box<Self>> {
        if dead {
            return None;
        }
        let mut pet: Box<Self> = serde_json::from_value(value?).ok()?;
        if !pet.alive() || matches!(pet.skill, 13 | 299) {
            return None;
        }
        let def = world.skill_def(pet.skill)?;
        if def.summon_is_cubic || !def.level_defs.iter().any(|lv| lv.npc_id == pet.npc) {
            return None;
        }
        let n = world.npc_templates.get(&pet.npc)?;
        pet.hp = pet.hp.min(n.max_hp.max(1.));
        pet.mp = pet.mp.clamp(0., n.max_mp.max(0.));
        for v in [
            &mut pet.arrives,
            &mut pet.last,
            &mut pet.ready,
            &mut pet.heal_at,
            &mut pet.disabled,
        ] {
            *v = v.saturating_sub(rewind).max(0);
        }
        pet.enchantments.truncate(js::PET_BUFF_IDS.len());
        pet.enchantments.retain_mut(|e| e.restore(world, rewind));
        Some(pet)
    }

    // Hot and cold each own time only while the pet is in their world.
    // Active/idle loss uses thousandths of a millisecond to avoid different
    // life spans when the same interval is split into partial ticks.
    pub fn elapse(&mut self, world: &LoadedWorldData, at: i64, combat: bool) -> bool {
        self.update(world, at, combat, true)
    }
    pub fn update(&mut self, world: &LoadedWorldData, at: i64, combat: bool, regen: bool) -> bool {
        if !self.alive() {
            return false;
        }
        if at <= self.last {
            return true;
        }
        let Some(n) = world.npc_templates.get(&self.npc) else {
            return false;
        };
        let Some(def) = world.skill_def(self.skill) else {
            return false;
        };
        self.enchantments.retain(|e| e.until > at);
        let elapsed = at.saturating_sub(self.last);
        let idle = if def.summon_time_lost_idle == 0 {
            1000
        } else {
            def.summon_time_lost_idle as i64
        };
        let rate = if combat && def.summon_time_lost_active > 0 {
            def.summon_time_lost_active as i64
        } else {
            idle
        };
        let cost = elapsed.saturating_mul(rate).saturating_add(self.fraction);
        self.left = self.left.saturating_sub(cost / 1000);
        self.fraction = cost % 1000;
        self.last = at;
        let pulses = if regen { elapsed as f64 / 3000. } else { 0. };
        if self.heal_at > 0 && self.heal_at <= at {
            self.hp += self.heal;
            self.heal = 0.;
            self.heal_at = 0;
        }
        self.hp = (self.hp + n.rev_hp.max(0.) * pulses).min(n.max_hp.max(1.));
        self.mp = (self.mp + n.rev_mp.max(0.) * pulses).min(n.max_mp.max(0.));
        self.alive()
    }
}

pub(super) fn swing(n: &NpcTemplate) -> i64 {
    calc_melee_atk_time(n.atk_spd.max(1) as f64)
        .round()
        .max(250.) as i64
}

pub(super) fn combat(n: &NpcTemplate) -> CombatView {
    CombatView {
        p_atk: n.p_atk,
        p_atk_rnd: n.p_atk_rnd,
        m_atk: n.m_atk,
        p_def: n.p_def.max(1.),
        m_def: n.m_def.max(1.),
        dex: n.base_dex as f64,
        crit_rate: n.crit,
        crit_damage_mul: 1.,
        ..Default::default()
    }
}

pub(super) fn expected_melee(attack: f64, defense: f64) -> f64 {
    l2_cold_world_core::hit_rules::calc_melee_damage(
        attack,
        0.,
        defense.max(1.),
        false,
        false,
        0.,
        1.,
        0.,
        0.5,
    )
    .max(1.)
}
pub(super) fn expected_owner(
    a: Option<&super::tactics::Attack>,
    patk: f64,
    matk: f64,
    pdef: f64,
    mdef: f64,
) -> f64 {
    if let Some(a) = a {
        if a.skill.magic {
            return l2_cold_world_core::hit_rules::calc_magic_damage(
                matk,
                a.skill.power,
                mdef.max(1.),
                false,
                false,
                false,
            )
            .max(1.);
        }
        return l2_cold_world_core::hit_rules::calc_melee_damage(
            patk,
            0.,
            pdef.max(1.),
            false,
            false,
            a.skill.power,
            1.,
            0.,
            0.5,
        )
        .max(1.);
    }
    expected_melee(patk, pdef)
}
