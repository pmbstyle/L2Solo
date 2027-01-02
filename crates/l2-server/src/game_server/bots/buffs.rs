//! Timed effects shared by visible actors and background encounters.
//! Only a learned rank can start a cast. Snapshots keep ids and deadlines, so
//! changing a skill's definition cannot leave obsolete modifiers in a save.
use crate::data_loader::{LoadedWorldData, SkillDef, SkillLevelDef};
use crate::game_server::{
    effects::{self, ActiveEffect},
    skill_requirements::GearRequirementContext,
};
use l2_bot_party_core::{
    support_revival as rules,
    tactics_utility::{buff_can_target, buff_family, buff_priority, buff_situational_tag},
};
use l2_c4_rules_core::skills_buffs::{MusicGroup, c4_dance_song_mp_cost, music_group_for_skill};
use l2_hot_combat_core::{EffectKind, calc_skill_mp_cost};
use l2_skills_core::skill_rules::{SkillSemantic, resolve_rule};
use serde_json::Value;

mod control;
mod periodic;
pub(super) use control::Carry;
use periodic::{SavedEffect, Schedule};
use std::sync::Arc;

use super::{living_world::BotState, profile};

#[derive(Clone, Debug)]
pub(super) struct Buff {
    pub template: Arc<ActiveEffect>,
    pub duration: u64,
    pub ms: u64,
    pub reuse: u64,
    pub range: f64,
    pub group: bool,
    pub sale_family: Option<Arc<str>>,
    pub self_only: bool,
    pub priority: i32,
    pub magic: bool,
    pub cost: f64,
    roles: u16,
    needs_shield: bool,
    undead_only: bool,
    refresh: u64,
}

const ROLES: [&str; 10] = [
    "tank", "dagger", "archer", "dps", "mage", "healer", "buffer", "crafter", "spoiler", "other",
];

pub(super) fn buff_template(
    id: u32,
    def: &SkillDef,
    lv: &SkillLevelDef,
    rule: &SkillSemantic,
) -> Option<ActiveEffect> {
    if rule.not_used_in_c4
        || def.passive
        || rule.operate_type.as_deref() == Some("toggle")
        || rule.effect_type.as_deref() != Some("buff")
        || rule.hot.is_some()
        || rule.mana_hot.is_some()
        || rule.dot.is_some()
        || rule.mana_dot.is_some()
    {
        return None;
    }
    let mut duration = rule.duration_ms.unwrap_or(def.buff as f64).max(0.) as u64;
    if duration == 0 && rule.skill_type == "effect" {
        duration = 1_200_000;
    }
    effects::build_effect_from_semantic(id, lv.level, &def.name, duration, rule, 0)
}

impl Buff {
    pub fn class_stance(id:u32)->bool {
        matches!(id,82|110|121|139|176)
    }

    #[allow(clippy::too_many_arguments)]
    pub fn compile(
        id: u32,
        def: &SkillDef,
        lv: &SkillLevelDef,
        rule: &SkillSemantic,
        gear: &GearRequirementContext,
        ms: i64,
        reuse: i64,
        hp: f64,
    ) -> Option<Self> {
        let key = rule.effect.as_deref()?;
        let self_only = rule.target == "self";
        let stance = self_only && Self::class_stance(id);
        // 363 is a situational song. Do not spend an automatic party slot
        // or refresh it on a loop. Periodic heals belong to the heal planner.
        if id == 363
            || key == "song_of_meditation"
            || hp > 0.
            || rule.undead_only
            || rule.condition.is_some_and(|c| {
                !c.elemental_seeds.is_empty()
                    || (c.actor_hp_percent_at_most.is_some() && !stance)
                    || c.clan_leader == Some(true)
                    || c.siege_attacker == Some(true)
                    || c.night == Some(true)
            })
            || !stance && !rules::support_plan_is_support_skill(
                false,
                Some(&rule.skill_type),
                hp,
                rule.effect_type.as_deref(),
                Some(key),
                Some(if self_only { "friendly" } else { &rule.target }),
                &[],
            )
        {
            return None;
        }
        if let Some(req) = rule.requires.as_ref() {
            if req.charges.is_some_and(|c| c > 0)
                || req
                    .weapons_allowed
                    .is_some_and(|m| m != 0 && m & gear.weapon_mask == 0)
                || !req.weapon_kinds.is_empty()
                    && !req
                        .weapon_kinds
                        .iter()
                        .any(|k| k.eq_ignore_ascii_case(&gear.weapon_kind))
                || (req.shield == Some(true) || req.item_kind == Some("shield")) && !gear.has_shield
            {
                return None;
            }
        }
        let template = buff_template(id, def, lv, rule)?;
        if template.stats.is_empty() && template.conditional_stats.is_empty() {
            return None;
        }
        let duration = template.expires_at_ms?;
        if duration <= ms as u64 || duration < 15_000 {
            return None;
        }
        let family = buff_family(key, template.stack_family.as_deref());
        let tag = buff_situational_tag(key);
        if key == "decrease_weight" || !stance && tag.is_some_and(|t| t != "undead") {
            return None;
        }
        let mut roles = 0;
        for (i, &role) in ROLES.iter().enumerate() {
            let role = if matches!(role, "crafter" | "spoiler") {
                "dps"
            } else {
                role
            };
            if rules::support_plan_individual_role_allowed(Some(key), role) {
                roles |= 1 << i;
            }
        }
        let group = rule.target == "party";
        let range = if group {
            rule.radius
        } else {
            rule.cast_range.unwrap_or(def.distance as f64)
        };
        Some(Self {
            template: Arc::new(template),
            ms: ms as u64,
            reuse: reuse.max(0) as u64,
            duration,
            group,
            self_only,
            priority: buff_priority(&family) as i32,
            sale_family: (rule.target == "friendly" && !key.is_empty()
                && !key.starts_with("song_of_") && !key.starts_with("dance_of_")
                && !matches!(key,"kiss_of_eva"|"decrease_weight")).then(|| Arc::from(family)),
            magic: rule.is_magic.unwrap_or(def.spell),
            cost: rule.mp_consume.unwrap_or(lv.mp),
            range: if range > 0. {
                range
            } else if group {
                1000.
            } else {
                600.
            },
            roles,
            needs_shield: !buff_can_target(key, Some(false)),
            undead_only: tag == Some("undead"),
            refresh: rules::support_plan_refresh_threshold_ms(duration as f64) as u64,
        })
    }

    pub fn matches(&self, entry: &ActiveEffect) -> bool {
        let t = &self.template;
        entry.key == t.key
            || entry.id == t.id
            || t.stack_family.is_some() && t.stack_family == entry.stack_family
    }

    pub fn accepts_equipment(&self,shield:bool)->bool{!self.needs_shield || shield}

    pub fn useful(
        &self,
        role: &str,
        shield: bool,
        undead: bool,
        effects: &[ActiveEffect],
        now: u64,
    ) -> bool {
        // Class responses are never routine buffs. Reserve the shared
        // reuse and MP until the encounter meets the HP/pressure condition.
        if Self::class_stance(self.template.id) {
            return false;
        }
        let i = ROLES
            .iter()
            .position(|&r| r == role)
            .unwrap_or(ROLES.len() - 1);
        if !self.group && (self.roles & (1 << i)) == 0
            || self.needs_shield && !shield
            || self.undead_only && !undead
        {
            return false;
        }
        let mut occupied = 0;
        let mut replaces = false;
        for e in effects {
            if e.kind != EffectKind::Buff || e.expires_at_ms.is_some_and(|end| end <= now) {
                continue;
            }
            if !e.toggle {
                occupied += 1;
            }
            if self.matches(e) {
                replaces = true;
                let order =
                    if e.stack_family.is_some() && e.stack_family == self.template.stack_family {
                        e.stack_order.total_cmp(&self.template.stack_order)
                    } else {
                        e.level.cmp(&self.template.level)
                    };
                if order.is_gt()
                    || (order.is_eq()
                        && e.expires_at_ms
                            .is_none_or(|t| t > now.saturating_add(self.refresh)))
                {
                    return false;
                }
            }
        }
        replaces || occupied < rules::BUFF_LIMIT
    }

    pub fn cost_for(&self, b: &BotState) -> f64 {
        let mods = effects::compute_modifiers(&b.buffs.active, 0);
        let base = if let Some(group) = music_group_for_skill(self.template.id as i32) {
            let count = b
                .buffs
                .active
                .iter()
                .filter(|e| {
                    e.id != self.template.id && music_group_for_skill(e.id as i32) == Some(group)
                })
                .count();
            let scale = match group {
                MusicGroup::Song => mods.song_mp_consume_mul,
                MusicGroup::Dance => mods.dance_mp_consume_mul,
            };
            c4_dance_song_mp_cost(self.cost, count, scale)
        } else {
            self.cost
        };
        calc_skill_mp_cost(
            base,
            if self.magic {
                mods.magic_mp_consume_mul
            } else {
                mods.physical_mp_consume_mul
            },
            1.,
        )
    }
}

#[derive(Clone, Debug, Default)]
pub(super) struct Book {
    pub(super) charges: super::tactics::charges::Stack,
    pub active: Vec<ActiveEffect>,
    harm: Option<Box<control::Harm>>,
    pub review: u64,
    // JS Situations.buffFact holds a negative answer until an arrival in
    // town, a new party/death episode or the end of the last hunting buff.
    pub(super) declined: bool,
    covered_until: u64,
    next_expiry: Option<u64>,
    next_pulse: u64,
    // Positive healing still needed to cross the help threshold is tracked
    // per active effect instance, never across a recast or a different source.
    help_hp: Vec<(u64,f64)>,
    sequence: u64,
    pub(super) cooldown: Vec<(u32, u64)>,
    pub(super) potion: Option<Box<super::recovery::Periodic>>,
}

impl Book {
    pub fn on_death(&mut self, now: u64) -> bool {
        self.review = 0;
        self.declined=false;
        self.charges = Default::default();
        self.potion = None;
        self.help_hp.clear();
        self.harm = None;
        let (changed, _) = effects::clear_effects_on_death(&mut self.active, now);
        self.reindex();
        changed
    }

    pub(super) fn dispel(&mut self, keys: &[String], now: u64) -> usize {
        let before = self.active.len();
        self.active.retain(|e| e.toggle || !e.dispellable || e.expires_at_ms.is_some_and(|t| t <= now)
            || !keys.iter().any(|k| k == &e.key));
        if self.active.len() != before {
            self.review = 0;
            self.declined = false;
            self.reindex();
        }
        before - self.active.len()
    }

    pub fn expire(&mut self, now: u64) -> bool {
        self.expire_changes(now).is_some()
    }

    /// None means no expiration. A purely periodic effect does not require
    /// rebuilding a character's equipment, skill choices or damage profile.
    pub fn expire_changes(&mut self, now: u64) -> Option<bool> {
        if self.next_expiry.is_none_or(|t| t > now) {
            return None;
        }
        let removed = effects::prune_expired(&mut self.active, now);
        self.reindex();
        (!removed.is_empty()).then(|| removed.iter().any(ActiveEffect::has_stats))
    }

    pub fn pulse_due(&self, now: u64) -> bool {
        self.next_pulse != 0 && self.next_pulse <= now
    }

    pub fn covered(&self, now: u64) -> bool {
        self.covered_until > now
    }
    pub fn wants_rebuff(&self, now: u64) -> bool {
        !self.declined && !self.covered(now)
    }

    pub fn available(&self, id: u32, now: u64) -> bool {
        !self.cooldown.iter().any(|&(i, t)| i == id && t > now)
    }
    pub fn reserve(&mut self, id: u32, now: u64, duration: u64) {
        self.cooldown.retain(|&(k, t)| t > now && k != id);
        self.cooldown.push((id, now.saturating_add(duration)));
    }

    pub fn start(&mut self, spell: &Buff, now: u64) {
        self.reserve(spell.template.id, now, spell.reuse.max(spell.ms));
        self.review = now.saturating_add(spell.ms);
    }

    pub fn receive(&mut self, effect: ActiveEffect, now: u64) -> bool {
        let applied =
            effects::apply_to_store(&mut self.active, &mut self.sequence, effect, now).is_some();
        self.reindex();
        applied
    }

    pub fn land(&mut self, spell: &Buff, source: i64, now: u64) -> bool {
        let mut eff = (*spell.template).clone();
        eff.source_id = source as u32;
        eff.expires_at_ms = Some(now.saturating_add(spell.duration));
        self.receive(eff, now)
    }

    pub(super) fn saved(&self, now: u64) -> Option<impl serde::Serialize + '_> {
        let carried = self.carried(now.min(i64::MAX as u64) as i64);
        if self.active.is_empty() && self.cooldown.is_empty() && carried.is_none() {
            return None;
        }
        struct Entries<I>(I);
        impl<I: Clone+Iterator> serde::Serialize for Entries<I> where I::Item: serde::Serialize {
            fn serialize<S:serde::Serializer>(&self,ser:S)->Result<S::Ok,S::Error> {
                ser.collect_seq(self.0.clone())
            }
        }
        let active=self.active.iter().filter_map(move |e| {
            let t=e.expires_at_ms.filter(|&t|t>now)?;
            let credit=self.help_hp.iter().find(|v|v.0==e.sequence).map(|v|v.1);
            Some(SavedEffect::new(e, t, credit, self.from_npc(e)))
        });
        let reuse=self.cooldown.iter().filter(move |&&(_,t)|t>now);
        if active.clone().next().is_none() && reuse.clone().next().is_none() && carried.is_none() {
            return None;
        }
        #[derive(serde::Serialize)]
        struct Snapshot<'a, A, C>(A, C, #[serde(skip_serializing_if = "Option::is_none")] Option<&'a Carry>);
        Some(Snapshot(Entries(active), Entries(reuse), carried))
    }

    #[cfg(test)]
    pub fn snapshot(&self, now:u64)->Option<Value> {
        self.saved(now).map(|s|serde_json::to_value(s).unwrap())
    }

    pub fn restore(world: &LoadedWorldData, value: Option<&Value>, now: u64, rewind: u64) -> Self {
        let mut book = Self::default();
        #[derive(serde::Deserialize)]
        struct Snapshot(Vec<SavedEffect>, Vec<(u32, u64)>, #[serde(default)] Option<Carry>);
        let Some(Snapshot(active, cd, carry)) =
            value.and_then(|v| serde_json::from_value::<Snapshot>(v.clone()).ok())
        else {
            return book;
        };
        if let Some(carry) = carry {
            book.restore_carry(carry, now, rewind);
        }
        for SavedEffect(id, rank, source, end, schedule, credit) in active {
            let (hostile, npc, timers) = match schedule {
                Some(Schedule::Hostile { npc, ticks }) => (true, npc, Some(ticks)),
                Some(Schedule::Support(timers)) => (false, false, Some(timers)),
                None => (false, false, None),
            };
            let end = end.saturating_sub(rewind);
            if end <= now {
                continue;
            }
            let def = if npc { world.npc_skill_def(id) } else { world.skill_def(id) };
            let Some(def) = def else {
                continue;
            };
            let Some(lv) = def.resolve_level_def(rank) else {
                continue;
            };
            let rule = resolve_rule(
                id as i32,
                lv.level,
                &def.name,
                lv.power,
                def.buff as f64,
                def.spell,
                def.distance as f64,
            );
            if def.passive
                || rule.not_used_in_c4
                || rule.effect_type.as_deref() != Some(if hostile { "debuff" } else { "buff" })
                || (!hostile && (rule.dot.is_some() || rule.mana_dot.is_some()))
                || rule.operate_type.as_deref() == Some("toggle")
            {
                continue;
            }
            if let Some(mut effect) = effects::landed_effect_from_rule(
                world,
                id,
                rank,
                &def.name,
                def.buff as f64,
                &rule,
                now,
            ) {
                effect.source_id = source;
                effect.expires_at_ms = Some(end.min(effect.expires_at_ms.unwrap_or(0)));
                periodic::restore_timers(&mut effect, timers, now, rewind);
                if hostile {
                    book.receive_harm(effect, npc, now);
                    continue;
                }
                let hot = effect.hot.is_some();
                if book.receive(effect, now) && hot && source>0
                    && let Some(value) = credit.filter(|v|v.is_finite() && *v>0.) {
                    book.help_hp.push((book.sequence,value));
                }
            }
        }
        book.cooldown = cd
            .into_iter()
            .map(|(id, end)| (id, end.saturating_sub(rewind)))
            .filter(|&(_, t)| t > now)
            .take(64)
            .collect();
        book
    }
}

pub(super) fn recompute(bot: &mut BotState, world: &LoadedWorldData) {
    if let Some(previous) = bot.profile.take() {
        profile::refresh(bot, world, previous.kit, &[], false);
    }
}

/// Refresh the current view in the same turn as the effect. Rebuilding the
/// entire actor from SQLite on the next visibility pass creates an interval
/// where a second attack cannot resolve its target or shield.
pub(super) fn recompute_visible(
    bot: &mut BotState,
    world: &LoadedWorldData,
    visibility: &mut super::bot_visibility::BotVisibility,
) {
    if let Some(previous) = bot.profile.take() {
        let combat = profile::recalculate(bot, world, previous.kit, &[], false);
        visibility.update_combat(bot, combat);
    } else {
        visibility.invalidate_stats(bot.id);
    }
}
