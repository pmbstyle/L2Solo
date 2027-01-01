//! A job owns one encounter, including the timeline of all its participants.
//! Rayon reads immutable profiles and emits per-member deltas. Only the world
//! thread changes inventories, social state, advancement or the hot world.
use super::*;
use crate::data_loader::NpcTemplate;
use crate::game_server::bots::{loot::Bag, profile::Profile};
use l2_bot_ai_core::combat_policy::{rest_below_lines, rest_over};
use l2_cold_world_core::{
    hit_rules::{self as hit, CombatView},
    rng::ColdRng,
};
use serde::{Deserialize, Serialize};

mod actions;
mod assembly;
mod healing;
mod threat;
mod effects;
pub(super) mod pulls;
mod servitors;
mod buffs;
pub(super) use buffs::preview_raid;
mod casts;
pub(super) use {actions::view as hit_view, casts::Paid};
mod rescue;
mod rewards;
mod soul;

fn zero_time(v:&i64)->bool { *v==0 }

const MAX_GROUP: usize = 9;
const MAX_ENCOUNTER_MS: i64 = 600_000;
const MAX_ACTIONS_PER_MEMBER: usize = 48;
const REST_STEP: i64 = 3_000;

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub(in crate::game_server::bots) struct Memory {
    // Deadlines are remaining milliseconds at a checkpoint. No offline catchup.
    ready: i64,
    #[serde(skip_serializing_if = "Option::is_none")]
    rng: Option<u64>,
    #[serde(skip_serializing_if = "Stack::empty")]
    charges: Stack,
    #[serde(skip_serializing_if = "zero_time")]
    disabled: i64,
    silenced: i64,
    rooted: i64,
    resting: bool,
    hate: f64,
    #[serde(skip_serializing_if = "zero_time")]
    corpse_until:i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    reuse: Vec<(u32, i64)>,
    #[serde(skip_serializing_if = "recovery::Dots::is_empty")]
    dot: recovery::Dots,
    #[serde(skip_serializing_if = "Option::is_none")]
    potion: Option<Periodic>,
    #[serde(skip_serializing_if = "Option::is_none")]
    target: Option<Box<Target>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    opening: Option<Box<buffs::Opening>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    rescue: Option<Box<rescue::Pending>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    cast: Option<casts::Paid>,
}

impl Memory {
    pub(in crate::game_server::bots) fn engaged(&self) -> bool {
        self.target.is_some()
            || self.cast.is_some()
            || self.opening.is_some()
            || self.rescue.is_some()
            || !self.dot.is_empty()
    }
}

use crate::game_server::bots::recovery::{self, Periodic};
use crate::game_server::bots::tactics::charges::Stack;

impl Memory {
    /// Preserve elapsed cooldown and already purchased doses, but never carry
    /// a simulated monster, hate table or pending loot into the visible world.
    pub(super) fn release(self, bot: &mut BotState) {
        if bot.dead {
            return;
        }
        let base = bot.last_resolved_ms.max(0) as u64;
        bot.buffs.charges = self.charges.absolute(base);
        bot.buffs.carry(crate::game_server::bots::buffs::Carry {
            disabled: self.disabled, rooted: self.rooted, silenced: self.silenced, dot: self.dot,
        }, bot.last_resolved_ms);
        for (id, delay) in self.reuse {
            if delay > 0 {
                bot.buffs.reserve(id, base, delay as u64);
            }
        }
        if self.ready > 0 {
            bot.buffs
                .reserve(recovery::ACTION_LOCK, base, self.ready as u64);
        }
        if let Some(mut p) = self.potion {
            p.at = bot.last_resolved_ms.saturating_add(p.at);
            bot.buffs.potion = Some(Box::new(p));
        }
    }

    pub(super) fn import_timers(bot: &mut BotState) {
        if bot.hunt.is_none() && (bot.buffs.potion.is_some() || !bot.buffs.cooldown.is_empty()
            || !bot.buffs.charges.empty() || bot.buffs.carried(bot.last_resolved_ms).is_some())
        {
            let mut memory = Self::enter(bot);
            if let Some(c) = bot.buffs.take_carried(bot.last_resolved_ms) {
                memory.disabled = c.disabled;
                memory.ready = memory.ready.max(c.disabled);
                memory.silenced = c.silenced;
                memory.rooted = c.rooted;
                memory.dot = c.dot;
            }
            bot.hunt = Some(memory);
            bot.buffs.charges = Stack::default();
            bot.buffs.potion = None;
        }
    }

    fn enter(bot: &BotState) -> Box<Self> {
        let base = bot.last_resolved_ms.max(0) as u64;
        let mut m = Box::<Self>::default();
        m.charges = bot.buffs.charges.remaining(base);
        for &(id, end) in &bot.buffs.cooldown {
            if end <= base {
                continue;
            }
            let remaining = (end - base).min(i64::MAX as u64) as i64;
            if id == recovery::ACTION_LOCK {
                m.ready = remaining;
            } else {
                m.reuse.push((id, remaining));
            }
        }
        if let Some(mut p) = bot.buffs.potion.as_deref().cloned() {
            p.at = p.at.saturating_sub(bot.last_resolved_ms).max(0);
            m.potion = Some(p);
        }
        m
    }
}

#[derive(Clone, Debug, Default, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Target {
    #[serde(skip_serializing_if = "Option::is_none")]
    pace: Option<Box<crate::game_server::bots::tactics::healing::Pace>>,
    #[serde(skip_serializing_if = "recovery::Dots::is_empty")]
    dots: recovery::Dots,
    #[serde(skip_serializing_if = "Option::is_none")]
    pull: Option<pulls::Pull>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    marks: Vec<economy::soul::absorption::Mark>,
    roster: u64,
    npc: u32,
    hp: f64,
    mp: f64,
    ready: i64,
    started: i64,
    mp_at: i64,
    debuff_at: i64,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    reuse: Vec<(u32, i64)>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    buffs: Vec<u32>,
}

fn rebase(cds: &mut Vec<(u32, i64)>, dt: i64) {
    cds.retain_mut(|(_, t)| {
        *t = t.saturating_sub(dt);
        *t > 0
    });
}

fn cooldown(cds: &[(u32, i64)], id: u32) -> i64 {
    cds.iter().find(|(k, _)| *k == id).map_or(0, |&(_, t)| t)
}

fn set_cooldown(cds: &mut Vec<(u32, i64)>, id: u32, at: i64) {
    if let Some(cd) = cds.iter_mut().find(|(key, _)| *key == id) {
        cd.1 = at;
    } else {
        cds.push((id, at));
    }
}

#[derive(Default, Debug, Clone)]
pub(super) struct ResultState {
    pub pets:servitors::Summary,
    pub memory: Option<Box<Memory>>,
    pub effects: Option<Box<crate::game_server::bots::buffs::Book>>,
    pub stats_changed: bool,
    pub expenses: Bag,
    pub material_cursor: Option<u32>,
    pub party_cursor: Option<u32>,
    pub party_loot_checks: u32,
    pub party_loot_redirects: u32,
    pub party_loot_refusals: u32,
    pub gear_transfers: Vec<usize>,
    pub focus_casts: u32,
    pub charge_spenders: u32,
    pub blow_attacks: u32,
    pub blows_landed: u32,
    pub lethal_strikes: u32,
    pub cold_debuff_rolls: u32,
    pub cold_debuffs: u32,
    pub cold_holds: u32,
    pub cold_periodic: u32,
    pub mob_debuffs: u32,
    pub died_to_group: bool,
    pub killer: u32,
    pub area_casts: u32,
    pub area_targets: u32,
    pub group_pulls: u32,
    pub group_members: u32,
    pub declined_groups: u32,
    pub no_prey: bool,
    pub soul_casts: u32,
    pub soul_rolls: u32,
    pub soul_growth: u32,
    pub soul_breaks: u32,
    pub died: bool,
    pub exp_lost: i64,
    pub hits: u64,
    pub skills: u64,
    pub heals: u64,
    pub between_heals: u32,
    pub solo_heals: u32,
    pub credited: Vec<(i64,i64)>,
    pub shared: Vec<super::super::shared_hunt::Receipt>,
    pub incoming: u64,
    pub kills: u64,
    pub rested_ms: i64,
    pub rest_drinks: u32,
    pub played_ms: i64,
    pub roster_key: u64,
    pub roster: Option<Arc<str>>,
    pub retreated: bool,
}

#[derive(Debug)]
pub(super) struct Job {
    members: [usize; MAX_GROUP],
    count: usize,
    pub(super) assembling: bool,
}

impl Job {
    fn solo(slot: usize) -> Self {
        let mut members = [0; MAX_GROUP];
        members[0] = slot;
        Self { members, count: 1, assembling: false }
    }
    pub(super) fn slots(&self) -> &[usize] {
        &self.members[..self.count]
    }
}

pub(super) fn plan(living: &LivingWorld, due: &[usize], now: i64, parties: bool) -> Vec<Job> {
    if !parties || living.parties.is_empty() || due.is_empty() {
        return due.iter().copied().map(Job::solo).collect();
    }
    let competing = crate::game_server::bots::cold_olympiad::active_and_hvb_match_participants(&living.cold_olympiad);
    let mut claimed = vec![false; living.bots.len()];
    let mut jobs = Vec::with_capacity(due.len());
    // Preserve roster order and the ownership checks below. Sparse slices
    // only need parties containing a due member. During initial hydration a
    // roster may not be indexed yet, so fall back to the complete pass.
    let mut active=Vec::new();
    if due.len().saturating_mul(4) < living.bots.len() {
        active.resize(living.parties.len(),false);
        for &i in due {
            let b=&living.bots[i];
            let Some(party)=&b.party_id else{continue};
            let Some(&p)=living.party_slots.get(&b.id)
                .filter(|&&p|living.parties.get(p).is_some_and(|g|g.id==*party))
            else{active.clear();break};
            active[p]=true;
        }
    }
    for (index,party) in living.parties.iter().enumerate() {
        if !active.is_empty() && !active[index]{continue}
        let mut job = Job {
            assembling: false,
            members: [0; MAX_GROUP],
            count: 0,
        };
        let mut is_due = false;
        for id in &party.members {
            let Some(&slot) = living.by_id.get(id) else {
                continue;
            };
            let bot = &living.bots[slot];
            if claimed[slot]
                || bot.party_id.as_deref() != Some(party.id.as_str())
                || bot.dead
                || bot.phase != "cold"
                || bot.activity != "hunting"
                || bot.observing_raid.is_some()
                || competing.contains(&bot.id)
                || bot.war_patrol()
                || bot.last_resolved_ms >= now
                || bot.profile.is_none()
                || is_seated_bot(bot)
                || bot.spot_id.is_empty()
            {
                continue;
            }
            if job.count > 0 {
                let leader = &living.bots[job.members[0]];
                if leader.spot_id != bot.spot_id
                    || leader.mob_id != bot.mob_id
                    || job.slots().contains(&slot)
                {
                    continue;
                }
            }
            is_due |= bot.next_resolve_ms <= now;
            job.members[job.count] = slot;
            job.count += 1;
            if job.count == MAX_GROUP {
                break;
            }
        }
        if job.count < 2 || !is_due {
            continue;
        }
        for &slot in job.slots() {
            claimed[slot] = true;
        }
        jobs.push(job);
    }
    jobs.extend(due.iter().filter(|&&i| !claimed[i]).copied().map(Job::solo));
    jobs
}

struct Fighter<'a> {
    bot: &'a BotState,
    p: &'a Profile,
    clock: Box<Memory>,
    epoch: i64,
    delta: BotDelta,
}

fn start_delta(bot: &BotState, now: i64) -> BotDelta {
    BotDelta {
        exp: bot.exp,
        sp: bot.sp,
        adena: bot.adena,
        kills: 0,
        level: bot.level,
        class_id: bot.class_id,
        max_hp: bot.max_hp,
        max_mp: bot.max_mp,
        hp: bot.hp,
        mp: bot.mp,
        progress: 0.,
        last_resolved_ms: now,
        next_resolve_ms: now.saturating_add(RESOLVE_MS),
        drops: Vec::new(),
        fight: ResultState {
            pets:servitors::Summary {pet:bot.servitor.clone(),..Default::default()},
            ..Default::default()
        },
    }
}

impl<'a> Fighter<'a> {
    fn new(bot: &'a BotState, now: i64) -> Self {
        Self {
            bot,
            p: bot.profile.as_deref().expect("validated hunter"),
            clock: bot.hunt.clone().unwrap_or_else(|| Memory::enter(bot)),
            epoch: bot.last_resolved_ms,
            delta: start_delta(bot, now),
        }
    }

    #[inline]
    fn book(&self) -> &crate::game_server::bots::buffs::Book {
        self.delta.fight.effects.as_deref().unwrap_or(&self.bot.buffs)
    }

    #[inline]
    fn absolute(&self, at: i64) -> u64 {
        self.epoch.saturating_add(at).max(0) as u64
    }

    #[inline]
    fn control(&self, at: i64) -> l2_hot_combat_core::EffectImpairments {
        self.book().control(self.absolute(at))
    }

    #[inline]
    fn available_at(&self, at: i64, walking: bool) -> i64 {
        let now = self.absolute(at);
        let until = self.book().blocked_until(now, walking);
        let due = if until <= now { 0 } else { at.saturating_add((until - now).min(i64::MAX as u64) as i64) };
        if walking {
            due.max(self.clock.rooted).max(self.clock.disabled)
        } else {
            due.max(self.clock.ready).max(self.clock.disabled)
        }
    }

    fn regen(&mut self, world:&LoadedWorldData, from: i64, until: i64, seated: bool, moving: bool, combat:bool) {
        if self.delta.hp <= 0. || until <= from {
            return;
        }
        if self.delta.fight.pets.pet.is_some() {
            self.age_pet(world,until,combat);
        }
        let d = &mut self.delta;
        let amount =
            (until - from) as f64 / 1_000. * l2_stat_core::regen_state_multiplier(seated, moving);
        if seated {
            d.fight.rested_ms += until - from;
        }
        d.hp = (d.hp + amount * self.p.hp_regen + Periodic::tick(&mut self.clock.potion, until))
            .min(d.max_hp);
        d.mp = (d.mp + amount * self.p.mp_regen).min(d.max_mp);
        if let Some(book) = &mut d.fight.effects {
            let at=self.epoch.saturating_add(until).max(0);
            let (hp, mp, sources) = book.pulse_for(at as u64,self.bot.id,d.hp,d.max_hp,combat);
            for source in sources {
                if !d.fight.credited.iter().any(|v|v.0==i64::from(source)) {
                    d.fight.credited.push((source.into(),at));
                }
            }
            d.hp = (d.hp + hp).min(d.max_hp);
            d.mp = (d.mp + mp).clamp(0., d.max_mp);
        }
        self.clock.dot.advance(&mut d.hp, until);
    }

    fn needs_rest(&self,world:&LoadedWorldData,at:i64,party: bool) -> bool {
        let d = &self.delta;
        if d.hp <= 0. {
            return false;
        }
        let mana = if self.clock.resting && party {
            self.p.tactics.rest_mana
        } else {
            self.p.tactics.sits_for_mana(party)
        };
        let pet=self.pet_rest(at,world);
        let (healable,ratio)=pet.map_or((false,1.),|p|(p.healable,p.ratio));
        if self.clock.resting {
            return !rest_over(
                d.hp, d.mp, d.max_hp, d.max_mp, mana, pet.is_some(), healable, ratio, party, 0.5, false, false,
                0., 0.,
            );
        }
        rest_below_lines(
            d.hp / d.max_hp.max(1.),
            d.mp / d.max_mp.max(1.),
            false,
            party,
            mana,
            pet.is_some(),
            healable,
            ratio,
        )
    }

    fn complete(mut self, dt: i64, world: &LoadedWorldData, max_level: u32) -> BotDelta {
        if self.delta.hp <= 0. {
            self.delta.fight.pets.pet=None;
            self.die(world, max_level);
        } else {
            self.clock.ready = (self.clock.ready - dt).max(0);
            self.clock.corpse_until=(self.clock.corpse_until-dt).max(0);
            self.clock.silenced = (self.clock.silenced - dt).max(0);
            self.clock.rooted = (self.clock.rooted - dt).max(0);
            self.clock.charges = self.clock.charges.remaining(dt.max(0) as u64);
            rebase(&mut self.clock.reuse, dt);
            self.clock.disabled = (self.clock.disabled - dt).max(0);
            self.clock.dot.shift(-dt);
            if let Some(effect) = &mut self.clock.potion {
                effect.at = (effect.at - dt).max(0);
            }
            self.delta.fight.memory = Some(self.clock);
        }
        self.delta.class_id =
            resolve_profession_class(self.bot.class_id, self.delta.level, self.bot.id);
        self.delta
    }
}

impl Job {
    #[cfg(test)]
    pub fn resolve(&self,bots:&[BotState],world:&LoadedWorldData,now:i64,rates:&RateProfile,cap:u32)->Vec<(usize,BotDelta)>{
        self.resolve_priced(bots,world,now,rates,cap,&learning::Prices::default())
    }

    pub fn resolve_priced(
        &self,
        bots: &[BotState],
        world: &LoadedWorldData,
        now: i64,
        rates: &RateProfile,
        cap: u32,
        prices:&learning::Prices,
    ) -> Vec<(usize, BotDelta)> {
        if self.waiting_on_support(bots) {
            return Vec::new();
        }
        let first = &bots[self.members[0]];
        let Some(npc) = world.npc_templates.get(&first.mob_id).filter(|n| {
            n.is_attackable()
                && !n.raid_boss
                && first.mob_exp > 0.
                && first.mob_max_hp > 1.
                && first.profile.is_some()
        }) else {
            // Imported life rows may point to a removed template; synthetic
            // fixtures use a one-HP placeholder. They cannot use live stats.
            return self
                .slots()
                .iter()
                .map(|&i| {
                    let d = if self.assembling {
                        let mut d = start_delta(&bots[i], now);
                        d.fight.no_prey = true;
                        d
                    } else {
                        simulate_hunt(&bots[i], world, now, rates, cap)
                    };
                    (i, d)
                })
                .collect();
        };
        let mut fighters: Vec<_> = self
            .slots()
            .iter()
            .map(|&i| Fighter::new(&bots[i], now))
            .collect();
        // A newly assembled party can only fight for the time shared by all
        // members since their last hot/cold handoff.
        let start = fighters
            .iter()
            .map(|f| f.bot.last_resolved_ms)
            .max()
            .unwrap_or(now);
        let dt = now.saturating_sub(start).clamp(0, MAX_DT_MS);
        let roster = fighters.iter().fold(0, |h, f| hash64(h ^ f.bot.id as u64));
        let mut rng = fighters[0].clock.rng.map_or_else(
            || FastRng::from_seed(hash64(roster ^ start as u64)),
            FastRng::resume,
        );
        let mut target = fighters[0].clock.target.take().filter(|t| {
            t.roster == roster && t.npc == first.mob_id && t.hp > 0. && t.hp <= t.capacity(first.mob_max_hp)
        });
        for f in &mut fighters {
            f.epoch = now.saturating_sub(dt);
            if f.delta.fight.pets.pet.is_some(){f.age_pet(world,0,false);}
            f.clock.target = None;
        }
        // An approach which reaches the slice boundary is still a walk.
        // Register its pull only after the party actually reaches the mob.
        let mut entering = target.as_ref().is_some_and(|t| t.started >= 0);
        let mut foe = target
            .as_ref()
            .map(|t| actions::Opponent::new(npc, world, t));
        let mut at = 0;
        let mut actions_left = MAX_ACTIONS_PER_MEMBER * (1 + self.count);
        let mut finished = false;
        while at < dt && actions_left > 0 && !finished {
            if fighters.iter().all(|f| f.delta.hp <= 0.) {
                break;
            }
            if target.is_none() {
                // Finish the current pull, including casts already paid for.
                // Leave the next pull to the dispatcher, even at high time scales.
                if self.count == 1 && (first.order_wait_until_ms > now
                || (first.recruit_review == Some(RecruitCheck::AfterPull) && at > 0))
                && !fighters[0].clock.engaged() {
                    break;
                }
                // A paid offensive cast cannot follow a target into the next
                // spawn. A heal may still finish on the original living party.
                for f in &mut fighters {
                    if f.clock.cast.is_some_and(|c| c.recipient == 0) {
                        f.clock.cast = None;
                    }
                }
                if let Some((idx, f)) = fighters
                    .iter()
                    .enumerate()
                    .filter(|(_, f)| f.delta.hp > 0. && f.clock.cast.is_some())
                    .min_by_key(|(_, f)| f.clock.ready)
                {
                    let until = f.clock.ready.clamp(at, dt);
                    for f in &mut fighters {
                        f.regen(world,at, until, false, false, false);
                    }
                    at = until;
                    if at >= dt {
                        break;
                    }
                    let paid = fighters[idx]
                        .clock
                        .cast
                        .take()
                        .expect("cast reached its release time");
                    if fighters[idx].delta.hp > 0. {
                        casts::heal(&mut fighters, idx, at, paid, world,false);
                    }
                    actions_left -= 1;
                    continue;
                }
                // Settle paid actions and ongoing damage. Neither a raid
                // reservation nor an incomplete roster opens a fresh pull.
                if self.assembling || first.observing_raid.is_some() {
                    for f in &mut fighters {
                        if self.assembling {
                            f.delta.fight.no_prey = f.delta.fight.kills == 0;
                        }
                        f.regen(world, at, dt, false, false, false);
                    }
                    at = dt;
                    break;
                }
                // Summon before pulling. Other party members wait on the same
                // world timeline, so simultaneous casts overlap.
                let mut release=at;
                for f in &mut fighters {
                    if f.delta.hp>0. && f.p.tactics.servitors.is_some()
                        && let Some(end)=f.prepare_pet(world,at) {
                        release=release.max(end.min(dt));
                    }
                }
                if release>at {
                    for f in &mut fighters { f.regen(world,at,release,false,false,false); }
                    at=release;
                    actions_left-=1;
                    continue;
                }
                let mut needs_rest = fighters.iter().any(|f| f.needs_rest(world,at,self.count > 1));
                if self.count == 1 && fighters[0].p.tactics.heals_solo
                    && let Some(until) = fighters[0].recover_before_pull(at, needs_rest)
                {
                    let end = until.min(dt);
                    fighters[0].regen(world, at, end, false, false, false);
                    at = end;
                    actions_left -= 1;
                    continue;
                }
                let can_leave = fighters.iter().map(|f| f.available_at(at, true)).max().unwrap_or(at);
                if !needs_rest && can_leave > at {
                    // No spawn or reward is reserved while the group is still
                    // held. A hit can wake the actor during an existing pull.
                    let until = can_leave.min(dt);
                    for f in &mut fighters {
                        f.regen(world, at, until, false, false, false);
                    }
                    at = until;
                    continue;
                }
                let mut count = 1;
                let mut pull = None;
                if !needs_rest && let Some(table) = first.pulls.as_ref() {
                    if let Some(choice) = pulls::choose(table, &fighters, world, npc, at, &mut rng) {
                        count = choice.len();
                        if count > 1 {
                            pull = Some(choice);
                        }
                    } else {
                        // Re-check after rest if recovery will improve the
                        // odds. Otherwise leave the field without a fake kill.
                        for f in &mut fighters {
                            f.clock.resting = true;
                            f.clock.resting = f.needs_rest(world, at, self.count > 1);
                            needs_rest |= f.clock.resting;
                        }
                        if !needs_rest {
                            fighters[0].delta.fight.declined_groups += 1;
                            // No attack occurred. Do not report a lost fight
                            // or poison risk and net-income observations.
                            for f in &mut fighters {
                                f.delta.fight.no_prey = true;
                                // The unused part of this slice is real time,
                                // even when no safe destination exists today.
                                f.regen(world, at, dt, true, false, false);
                            }
                            at = dt;
                            break;
                        }
                    }
                }
                if needs_rest {
                    let until = (at + REST_STEP).min(dt);
                    for f in &mut fighters {
                        f.clock.resting = f.needs_rest(world,at,self.count > 1);
                        if self.count==1 && f.clock.resting && f.clock.potion.is_none()
                            && cooldown(&f.clock.reuse,recovery::POTION_REUSE)<=at
                            && f.clock.cast.is_none() && f.clock.opening.is_none()
                            && f.pet_rest(at,world).is_none_or(|p| l2_bot_ai_core::combat_policy::rest_pet_rested(true,p.healable,p.ratio))
                            && let Some(dose)=recovery::rest_drink(f.bot,&mut f.delta.fight.expenses,f.delta.hp,f.delta.mp,at,|id|prices.price(id))
                        {
                            f.clock.potion=dose.hot;
                            f.delta.fight.rest_drinks+=1;
                            set_cooldown(&mut f.clock.reuse,recovery::POTION_REUSE,at+recovery::DRINK_MS);
                        }
                        f.regen(world,at, until,true,false,false);
                    }
                    at = until;
                    continue;
                }
                for f in &mut fighters {
                    f.clock.resting = false;
                    f.clock.hate = 0.;
                }
                // The encounter opens at the next available spawn, with
                // distance reduced by the lead member's actual weapon reach.
                let profile = fighters[0].p;
                let reach = profile
                    .tactics
                    .attacks
                    .iter()
                    .find(|a| (!a.conditions.undead || npc.undead)
                        && a.conditions.stocked(fighters[0].bot, Some(&fighters[0].delta.fight.expenses)))
                    .map_or(profile.attack_range, |a| {
                        a.skill.range.max(profile.attack_range)
                    });
                let walk = ((first.spacing - reach).max(0.) / profile.run_speed.max(1.) * 1000.)
                    .round()
                    .max(450.) as i64;
                let started = at + walk;
                for f in &mut fighters {
                    if f.delta.fight.pets.pet.is_some(){f.engage(world,started);}
                    f.clock.corpse_until=0;
                }
                let t = Box::new(Target {
                    roster,
                    npc: first.mob_id,
                    hp: first.mob_max_hp * f64::from(count),
                    pull,
                    mp: npc.max_mp,
                    ready: started + 500,
                    started,
                    mp_at: started,
                    debuff_at: started - 6000,
                    ..Default::default()
                });
                entering = true;
                foe = Some(actions::Opponent::new(npc, world, &t));
                target = Some(t);
            }
            let enemy = target.as_mut().expect("combat target was selected");
            let mob = foe.as_mut().expect("combat target has a live opponent");
            if at < enemy.started {
                let until = enemy.started.min(dt);
                for f in &mut fighters {
                    f.regen(world,at, until,false,true,false);
                }
                at = until;
                if at >= dt {
                    break;
                }
            }
            if entering {
                entering = false;
                if enemy.count() > 1 {
                    fighters[0].delta.fight.group_pulls += 1;
                    fighters[0].delta.fight.group_members += u32::from(enemy.count());
                }
            }
            if at - enemy.started >= MAX_ENCOUNTER_MS {
                for f in &mut fighters {
                    f.delta.fight.retreated = true;
                }
                target = None;
                break;
            }
            let Some((idx, actor)) = fighters
                .iter()
                .enumerate()
                .filter(|(_, f)| f.delta.hp > 0.)
                .min_by_key(|(_, f)| f.available_at(at, false).min(f.pet_ready()))
            else {
                break;
            };
            let pet_ready=actor.pet_ready();
            let ready = actor.available_at(at, false);
            let pet_acts=pet_ready<=ready && pet_ready<=enemy.ready;
            let bot_acts = ready <= enemy.ready;
            let until = ready.min(pet_ready).min(enemy.ready).clamp(at, dt);
            for f in &mut fighters {
                f.regen(world,at, until, false, false, true);
            }
            at = until;
            threat::tick_dots(enemy, &mut fighters, at);
            if at >= dt {
                break;
            }
            actions_left -= 1;
            let overhit = if pet_acts {
                if fighters[idx].delta.hp>0. {
                    fighters[idx].pet_action(world,at,enemy,mob,&mut rng);
                }
                Default::default()
            } else if bot_acts {
                if fighters[idx].delta.hp <= 0. {
                    continue;
                }
                actions::act(&mut fighters, idx, at, mob, enemy, world, &mut rng)
            } else {
                let (index, pet) = match threat::focus(&mut fighters, at, &mut rng) {
                    Some(threat::Focus::Strike(i, pet)) => (i, pet),
                    Some(threat::Focus::Stand(until)) => {
                        enemy.ready = until;
                        actions_left += 1;
                        continue;
                    }
                    None => break,
                };
                let victim = &mut fighters[index];
                mob.act(world, enemy, victim, pet, at, &mut rng);
                if victim.delta.hp <= 0. {
                    victim.delta.fight.died_to_group = enemy.count() > 1;
                    victim.delta.fight.killer = mob.npc.self_id;
                }
                Default::default()
            };
            if enemy.hp <= 0. {
                if !enemy.marks.is_empty() && (pet_acts || bot_acts) {
                    soul::resolve(world,&mut fighters[idx],enemy,at,&mut rng);
                }
                for f in &mut fighters {
                    if f.clock.cast.is_some_and(|c| c.recipient == 0) {
                        f.clock.cast = None;
                    }
                }
                let active = at.saturating_sub(enemy.started);
                let moment = fighters[0].epoch.saturating_add(at);
                // Pay each defeated enemy once. Only the final one can
                // receive over-hit, and the party shared the same fight time.
                for _ in 1..enemy.count() {
                    rewards::kill(&mut fighters, world, rates, cap, Default::default(), &mut rng, (moment, 0));
                }
                rewards::kill(&mut fighters, world, rates, cap, overhit, &mut rng, (moment,active));
                if let Some(f)=fighters.iter_mut().find(|f|f.delta.hp>0. && f.delta.fight.pets.pet.is_none() &&
                    f.p.tactics.servitors.as_ref().is_some_and(|k|k.corpse && !k.calls.is_empty())) {
                    f.clock.corpse_until=at.saturating_add(15_000);
                }
                target = None;
                // Stop at an advancement boundary so that newly learned skills
                // and effective vitals are used in the next fight.
                // Commit contract receipts before another target is selected.
                // The unspent time is retained by the normal resume path.
                finished = fighters[0].bot.material_team() || fighters
                    .iter()
                    .any(|f| f.delta.level != f.bot.level || f.delta.hp <= 0.
                    // Do not award the next pull under a fulfilled promise.
                    // Settle the loot and escrow before resuming the clock.
                    || !f.delta.drops.is_empty() && f.bot.direct_item().is_some_and(|wanted|
                        f.delta.drops.iter().any(|item| item.self_id == wanted && item.amount > 0)));
            }
        }
        fighters[0].clock.rng = Some(rng.checkpoint());
        let resume = at < dt && !fighters.iter().any(|f| f.delta.fight.retreated || f.delta.fight.no_prey);
        if let Some(mut t) = target {
            if let Some(pace) = &mut t.pace {
                pace.at = pace.at.saturating_sub(at);
            }
            t.dots.shift(-at);
            t.ready = (t.ready - at).max(0);
            t.started -= at;
            t.mp_at -= at;
            t.debuff_at -= at;
            rebase(&mut t.reuse, at);
            for m in &mut t.marks { m.complete = m.complete.saturating_sub(at).max(0); }
            fighters[0].delta.progress =
                (1. - t.hp / t.capacity(first.mob_max_hp)).clamp(0., 1. - f64::EPSILON);
            fighters[0].clock.target = Some(t);
        }
        // JS BackgroundPartyResolver uses the sorted IDs of the actual
        // fighters. Build the string only on a completed group sample.
        let mut names = None;
        self.slots()
            .iter()
            .copied()
            .zip(fighters.into_iter().map(|f| {
                let mut d = f.complete(at, world, cap);
                d.fight.played_ms = if self.assembling && d.fight.no_prey { 0 } else { at };
                d.fight.roster_key = roster;
                if self.count > 1 && (d.kills > 0 || d.fight.died || d.fight.retreated) {
                    let key = names.get_or_insert_with(|| {
                        let mut ids = self.members;
                        ids[..self.count].sort_unstable_by_key(|&i| bots[i].id);
                        let roster = ids[..self.count].iter()
                            .map(|&i| bots[i].id.to_string()).collect::<Vec<_>>().join(",");
                        Arc::<str>::from(roster)
                    });
                    d.fight.roster = Some(std::sync::Arc::clone(key));
                }
                if resume && !d.fight.died {
                    d.last_resolved_ms = now - dt + at;
                    d.next_resolve_ms = now + 1;
                }
                d
            }))
            .collect()
    }
}

#[cfg(test)]
mod tests;
