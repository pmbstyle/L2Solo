//! A pet has its own attack clock and hate entry but no party slot.
//! Only the owner pays resources, receives XP and competes for drops.
use super::actions::Opponent;
use super::*;
use crate::game_server::bots::servitors::{self as pet, Life, Spell};
use l2_bot_ai_core::combat_policy as policy;

#[derive(Default, Debug, Clone)]
pub(in crate::game_server::bots::living_world) struct Summary {
    pub pet: Option<Box<Life>>,
    pub calls: u32,
    pub hits: u32,
    pub heals: u32,
    pub buffs: u32,
    pub tanked: u32,
    pub deaths: u32,
}

impl Fighter<'_> {
    pub(super) fn age_pet(&mut self, world: &LoadedWorldData, at: i64, combat: bool) {
        let slot = &mut self.delta.fight.pets.pet;
        if let Some(pet) = slot
            && !pet.elapse(world, self.epoch.saturating_add(at), combat)
        {
            *slot = None;
        }
    }

    pub(super) fn pet_rest(&self, at: i64, world: &LoadedWorldData) -> Option<policy::PetRestView> {
        let p = self.delta.fight.pets.pet.as_ref()?;
        if !p.active(self.epoch + at) {
            return None;
        }
        let n = world.npc_templates.get(&p.npc)?;
        let healable = self.pet_spell(true, at).is_some();
        policy::pet_heal_rest_view(self.clock.silenced > at, healable, p.hp, n.max_hp)
    }
    fn pet_spell(&self, heal: bool, at: i64) -> Option<Spell> {
        let kit = self.p.tactics.servitors.as_ref()?;
        if self.clock.silenced > at || !l2_hot_combat_core::can_cast(&self.control(at), true)
            || self.delta.hp <= 0.
            || (!heal && kit.corpse && self.clock.corpse_until <= at)
        {
            return None;
        }
        kit.choose(heal, self.delta.hp, self.delta.mp, |id| {
            cooldown(&self.clock.reuse, id) <= at
        })
    }
    /// Support is considered only between pulls. A paid spell can span two
    /// resolution slices or materialize while the owner enters the hot world.
    pub(super) fn prepare_pet(&mut self, world: &LoadedWorldData, at: i64) -> Option<i64> {
        if let Some(until) = self.tend(world, at, true) {
            return Some(until);
        }
        let now = self.epoch.saturating_add(at);
        let kit = self.p.tactics.servitors.as_ref()?;
        let pet = self.delta.fight.pets.pet.as_ref()?;
        if !pet.active(now) || kit.enchants.is_empty() || self.clock.silenced > at
            || !l2_hot_combat_core::can_cast(&self.control(at), true)
        {
            return None;
        }
        if let Some(e) = pet.enchantments.iter().find(|e| e.release > now) {
            return Some(e.release - self.epoch);
        }
        let d = &self.delta;
        let cast = kit.enchants.iter().find(|c| {
            let s = c.spell;
            s.mp <= d.mp
                && s.hp < d.hp
                && cooldown(&self.clock.reuse, s.id) <= at
                && !pet.enchantments.iter().any(|e| {
                    e.until > now
                        && e.template
                            .as_deref()
                            .is_some_and(|t| c.covered(std::slice::from_ref(t), 0))
                })
        })?;
        if self.clock.ready > at {
            return Some(self.clock.ready);
        }
        let d = &mut self.delta;
        let s = cast.spell;
        let shot = d.fight.expenses.charge_hunt(self.bot, true);
        let duration = if shot.spiritshot { s.charged_ms } else { s.ms };
        let summary = &mut d.fight.pets;
        let p = summary.pet.as_mut()?;
        p.enchantments.retain(|e| e.skill != s.id);
        p.enchantments
            .push(pet::Enchantment::begin(cast, now.saturating_add(duration)));
        summary.buffs += 1;
        d.hp -= s.hp;
        d.mp -= s.mp;
        d.fight.skills += 1;
        self.clock.ready = at + duration;
        set_cooldown(&mut self.clock.reuse, s.id, at + s.reuse.max(duration));
        Some(self.clock.ready)
    }
    // Also used in combat. Spending and release are separate: the spell
    // cannot fire early when the enclosing job reaches its time budget.
    pub(super) fn tend(
        &mut self,
        world: &LoadedWorldData,
        at: i64,
        can_raise: bool,
    ) -> Option<i64> {
        let kit = self.p.tactics.servitors.as_ref()?;
        let now = self.epoch.saturating_add(at);
        let heal = if let Some(p) = self.delta.fight.pets.pet.as_ref() {
            let release = p.arrives.max(p.heal_at);
            if release > now {
                return Some(release - self.epoch);
            }
            if !policy::pet_heal_wants(p.hp, world.npc_templates.get(&p.npc)?.max_hp) {
                return None;
            }
            true
        } else {
            if !can_raise || kit.calls.is_empty() {
                return None;
            }
            false
        };
        let spell = self.pet_spell(heal, at)?;
        if self.clock.ready > at {
            return Some(self.clock.ready);
        }
        let d = &mut self.delta;
        let summary = &mut d.fight.pets;
        let mut ms = spell.ms;
        if heal {
            let p = summary.pet.as_mut()?;
            let shots = d.fight.expenses.charge_hunt(self.bot, true);
            if shots.spiritshot {
                ms = spell.charged_ms;
            }
            p.heal = hit::calc_heal_amount(spell.power, shots.spiritshot, shots.blessed_spiritshot);
            p.heal_range = spell.range;
            p.heal_at = now + ms;
            summary.heals += 1;
            d.fight.heals += 1;
        } else {
            summary.pet = Some(Life::begin(world, spell, now)?);
            self.clock.corpse_until = 0;
            summary.calls += 1;
        }
        d.hp -= spell.hp;
        d.mp -= spell.mp;
        d.fight.skills += 1;
        self.clock.ready = at + ms;
        set_cooldown(&mut self.clock.reuse, spell.id, at + spell.reuse);
        Some(self.clock.ready)
    }
    pub(super) fn engage(&mut self, world: &LoadedWorldData, start: i64) {
        if let Some(p) = &mut self.delta.fight.pets.pet
            && let Some(n) = world.npc_templates.get(&p.npc)
        {
            p.hate = 0.;
            p.ready = p.ready.max(self.epoch + start + pet::swing(n));
        }
    }
    pub(super) fn pet_ready(&self) -> i64 {
        self.delta.fight.pets.pet.as_ref().map_or(i64::MAX, |s| {
            s.ready.max(s.disabled).saturating_sub(self.epoch)
        })
    }
    pub(super) fn wound_pet(&mut self, damage: f64, disabled_until: i64) {
        let summary = &mut self.delta.fight.pets;
        if let Some(p) = &mut summary.pet {
            p.disabled = p.disabled.max(self.epoch + disabled_until);
            p.hp = (p.hp - damage.max(0.)).max(0.);
            if p.hp <= 0. {
                summary.pet = None;
                summary.deaths += 1;
            }
        }
    }
    pub(super) fn pet_action(
        &mut self,
        world: &LoadedWorldData,
        at: i64,
        enemy: &mut Target,
        mob: &Opponent<'_>,
        rng: &mut impl ColdRng,
    ) {
        let summary = &mut self.delta.fight.pets;
        let Some(p) = summary.pet.as_mut() else {
            return;
        };
        let Some(n) = world.npc_templates.get(&p.npc) else {
            summary.pet = None;
            return;
        };
        let (attacker, swing) = p.adjusted(n, self.epoch + at);
        p.ready = self.epoch + at + swing;
        summary.hits += 1;
        if !hit::hit_succeeds(n.combat_accuracy(), mob.evasion, rng) {
            return;
        }
        let dmg = hit::melee(&attacker, &mob.stats, false, true, false, 1., 0., rng).damage;
        let taken = crate::game_server::bots::tactics::reflected(dmg, mob.reflect, false);
        enemy.hp -= dmg;
        p.hate = l2_cold_world_core::fight_loop::add_hate(p.hate, dmg);
        self.wound_pet(taken, 0);
    }

    pub(super) fn defer_to_pet(
        &mut self,
        world: &LoadedWorldData,
        at: i64,
        mob: &Opponent<'_>,
        hp: f64,
        solo: bool,
    ) -> bool {
        if self.p.tactics.servitors.is_none() {
            return false;
        }
        let d = &self.delta;
        let p = self.p;
        let attack = p.tactics.choose_attack(
            self.bot,
            d.hp,
            d.mp,
            p.stats.p_atk,
            self.clock.silenced > at,
            |id| cooldown(&self.clock.reuse, id) <= at,
            crate::game_server::bots::tactics::Aim {
                undead: mob.npc.undead,
                party: Some(!solo),
                charges: self.clock.charges.current(at.max(0) as u64),
                control: self.control(at),
                raid: mob.npc.raid_boss,
                opponent: Some((hp, mob.stats.p_def, mob.stats.m_def)),
                terms: Some(&mob.terms),
                expenses: Some(&d.fight.expenses),
                ..Default::default()
            },
        );
        let next = pet::expected_owner(
            attack,
            p.stats.p_atk,
            p.stats.m_atk,
            mob.stats.p_def,
            mob.stats.m_def,
        );
        let exposed = solo
            && d.fight.pets.pet.is_none()
            && (self.clock.hate > 0. || hp < mob.npc.effective_max_hp());
        let raise = !p.tactics.servitors.as_ref().expect("summoner tactics were checked").corpse
            && (!exposed
                || self.pet_spell(false, at).is_some()
                    && !crate::game_server::bots::hot_bot_combat::field::wins_alone(
                        world, self.bot, d.hp, d.mp, mob.npc, hp,
                    ));
        if let Some(deadline) = self.tend(world, at, raise) {
            self.clock.ready = self.clock.ready.max(deadline);
            return true;
        }
        if !solo {
            return false;
        }
        let Some(s) = &self.delta.fight.pets.pet else {
            return false;
        };
        let Some(n) = world.npc_templates.get(&s.npc) else {
            return false;
        };
        let on_owner = self.clock.hate > s.hate;
        if policy::pet_tank_owner_waits(
            s.disabled <= self.epoch + at && s.active(self.epoch + at),
            on_owner,
            self.clock.hate,
            s.hate,
            next,
            pet::expected_melee(s.adjusted(n, self.epoch + at).0.p_atk, mob.stats.p_def),
        ) {
            self.clock.ready = self.pet_ready().max(at + 1);
            return true;
        }
        false
    }
}
