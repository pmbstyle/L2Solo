//! Same one-pool representation as BotPullEstimate.pullView. A fight
//! retains its sampled size and pressure through clock and save boundaries.
use super::*;
use crate::game_server::bots::{hunting_spots::Pulls, matchup};
use l2_bot_party_core::hunt_combat::{pack_factor, roll_pulls};
use l2_matchup_core::{CompiledProfileSet, NpcRecord, SOLO_GATE_MARGIN, VitalsOverride};

const LIMIT: usize = l2_spot_eval_core::MAX_PULL_SIZE;
#[derive(Clone, Copy, Debug, Serialize, Deserialize)]
pub(super) struct Pull {
    count: u16,
    pressure: f64,
}

impl Pull {
    pub(super) fn new(count: u16, area_share: f64) -> Self {
        let count = count.clamp(1, LIMIT as u16);
        Self {
            count,
            pressure: pack_factor(f64::from(count), area_share),
        }
    }
    pub(super) fn len(self) -> u16 {
        self.count
    }
}

impl Target {
    pub(super) fn count(&self) -> u16 {
        self.pull.map_or(1, |v| v.count.clamp(1, LIMIT as u16))
    }
    pub(super) fn pressure(&self) -> f64 {
        self.pull
            .map_or(1., |v| v.pressure.clamp(1., f64::from(self.count())))
    }
    pub(super) fn capacity(&self, one: f64) -> f64 {
        one * f64::from(self.count())
    }
    // Drain, life steal, half-kill and lethal are limited to the current
    // enemy's remaining life. Empty/dead members never fund extra healing.
    pub(super) fn one_hp(&self, unit: f64) -> f64 {
        if self.count() == 1 || unit <= 0. {
            return self.hp;
        }
        self.hp - ((self.hp / unit).ceil() - 1.).max(0.) * unit
    }
}

pub(super) fn choose(
    table: &Pulls,
    team: &[Fighter<'_>],
    world: &LoadedWorldData,
    npc: &NpcTemplate,
    at: i64,
    rng: &mut impl ColdRng,
) -> Option<Pull> {
    let mut people = Vec::with_capacity(team.len() + 1);
    for f in team.iter().filter(|f| f.delta.hp > 0.) {
        let d = &f.delta;
        let Some(owner) = matchup::profile(f.bot, d.hp, d.mp) else {
            continue;
        };
        people.push(owner);
        if let Some(pet) = d.fight.pets.pet.as_ref().filter(|p| p.alive())
            && let Some(body) = world.npc_templates.get(&pet.npc)
            && let Some(row) = matchup::pet_stats(
                f.bot,
                body,
                pet.hp,
                pet.arrives.saturating_sub(f.epoch + at).max(0),
                d.mp,
            )
        {
            people.push(row);
        }
    }
    if people.is_empty() {
        return None;
    }
    let pair = (people.len() == 2 && people[1].servitor).then_some((0, 1));
    let solo = team.len() == 1;
    let side = CompiledProfileSet::new(people, pair).ok()?;
    let monster = matchup::npc(world, npc);
    let mut allowed = [(0., 0.); LIMIT];
    let mut shares = [None; LIMIT + 1];
    let mut len = 0;
    // One forecast per distinct whole size. A fractional group (minion
    // rows use their mean) must never turn into fractional drops.
    for &(rolled, weight) in &table.weights {
        if weight <= 0. || rolled.round() > LIMIT as f64 {
            continue;
        }
        let n = rolled.round().max(1.) as usize;
        let count = n as f64;
        let share = shares[n].get_or_insert_with(|| admitted(&side, solo, &monster, count));
        if share.is_none() {
            continue;
        }
        if len > 0 && allowed[len - 1].0 == count {
            allowed[len - 1].1 += weight;
        } else {
            allowed[len] = (count, weight);
            len += 1;
        }
    }
    if len == 0 {
        return None;
    }
    let roll = if len == 1 { 0. } else { rng.next_f64() };
    let count = roll_pulls(&allowed[..len], roll) as usize;
    Some(Pull::new(count as u16, shares[count]??))
}

// Refusing an encounter and picking a replacement must ask exactly the
// same question. A party cannot spend a member's health twice, nor rely on
// a summon that has not yet been cast.
fn admitted(side: &CompiledProfileSet, solo: bool, monster: &NpcRecord, count: f64) -> Option<f64> {
    let pressure = pack_factor(count, 0.);
    let result = side.eval_solo_survival_npc(
        monster,
        count,
        pressure,
        monster.p_atk * pressure,
        monster.p_atk,
        count > 1.,
        monster.max_hp * count,
        false,
        SOLO_GATE_MARGIN,
        &VitalsOverride::full(),
        None,
    );
    let eligible = if solo { result.ready } else { result.eligible };
    (eligible || result.survival_ratio_null).then_some(result.area_share)
}

pub(in crate::game_server::bots::living_world) struct Roster {
    side: CompiledProfileSet,
    solo: bool,
}

impl Roster {
    pub(in crate::game_server::bots::living_world) fn new<'a>(
        world: &LoadedWorldData,
        members: impl Iterator<Item = &'a BotState>,
        now: i64,
    ) -> Option<Self> {
        let mut people = Vec::new();
        let mut owners = 0;
        for b in members {
            people.push(matchup::profile(b, b.hp, b.mp)?);
            owners += 1;
            if b.servitor.as_ref().is_some_and(|p| p.alive())
                && let Some(pet) = matchup::pet_profile(world, b, now.max(0) as u64)
            {
                people.push(pet)
            }
        }
        let pair = (people.len() == 2 && people[1].servitor).then_some((0, 1));
        Some(Self {
            side: CompiledProfileSet::new(people, pair).ok()?,
            solo: owners == 1,
        })
    }

    pub(in crate::game_server::bots::living_world) fn allows(
        &self,
        monster: &NpcRecord,
        table: Option<&Pulls>,
    ) -> bool {
        let weights = table.map_or(&[(1., 1.)][..], |t| t.weights.as_slice());
        weights.iter().any(|&(size, weight)| {
            weight > 0.
                && size.round() <= LIMIT as f64
                && admitted(&self.side, self.solo, monster, size.round().max(1.)).is_some()
        })
    }
}
