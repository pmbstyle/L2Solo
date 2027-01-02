//! Immutable spawn index shared by seed, restore and subsequent hunts.
//! A character level has one ordered candidate list. No allocation or town
//! lookup on the per-character path, including a full-population restore.
use super::{
    living_world::{BotSpot, BotState, hash64, is_mainland_spot, spot_town},
    profile::Profile,
};
use crate::data_loader::{LoadedWorldData, NpcTemplate};
use l2_bot_party_core::hunt_combat::{
    MIN_SOLO_POWER_RATIO, PowerRatioInput, TargetRole, target_power_ratio,
};

mod catalog;
mod pulls;
pub(super) use pulls::Pulls;
mod areas;
mod ground;
mod upgrade;
pub(super) use upgrade::Upgrade;
pub(super) use ground::{Ground,ground_grade};
pub(super) use catalog::{Habitat, build_spots, huntable};

#[derive(Default)]
pub(super) struct HuntingSpots {
    legacy: std::collections::HashMap<usize, usize>,
    // A field keeps its identity if adding a dungeon changed later ordinals.
    grid_keys: std::collections::HashMap<Box<str>,usize>,
    levels: Vec<Vec<usize>>,
    starters: std::collections::HashMap<(&'static str, i32), Vec<usize>>,
    soul_sources: Vec<Vec<usize>>,
    anchors: std::collections::HashMap<(u32, i32, i32, i32), usize>,
    pub field_count: usize,
    pub near_level: Vec<Vec<usize>>,
    arrivals: std::collections::HashMap<usize, Vec<usize>>,
}

impl HuntingSpots {
    pub fn build(spots: &[BotSpot], cap: u32) -> Self {
        let towns: Vec<_> = spots.iter().map(spot_town).collect();
        let mainland: Vec<_> = towns.iter()
            .map(|town| !l2_bot_economy_core::market_town_policy::is_starter_village(town))
            .collect();
        // Do not size this structure from an unbounded external configuration.
        let levels: Vec<Vec<usize>> = (0..=cap.min(100))
            .map(|level| candidates(spots, &mainland, level as i32))
            .collect();
        // Index home fields once for the first walk and later level changes.
        let mut starters = std::collections::HashMap::<_, Vec<usize>>::new();
        for (level, band) in levels.iter().enumerate().take(20).skip(1) {
            for &i in band {
                if !mainland[i] {
                    starters.entry((towns[i], level as i32)).or_default().push(i);
                }
            }
        }
        let mut legacy = std::collections::HashMap::new();
        for (i, spot) in spots.iter().enumerate() {
            if let Some(old) = spot
                .key
                .strip_prefix("native_spot_")
                .and_then(|k| k.rsplit_once('_'))
                .and_then(|(_, s)| s.parse().ok())
                && old != i
            {
                legacy.insert(old, i);
            }
        }
        let mut grid_keys = std::collections::HashMap::new();
        let mut anchors = std::collections::HashMap::with_capacity(spots.len());
        let mut field_count = 0;
        let mut near_level = vec![Vec::new();levels.len()];
        let mut arrivals = std::collections::HashMap::<usize,Vec<usize>>::new();
        for (i, s) in spots.iter().enumerate() {
            if let Some((id,_)) = s.key.strip_prefix("native_grid_").and_then(|k|k.rsplit_once('_')) {
                grid_keys.insert(Box::<str>::from(id),i);
            }
            anchors.entry((s.npc_id, s.x, s.y, s.z)).or_insert(i);
            field_count = field_count.max(s.habitat.field);
            if s.habitat.field != 0 {
                let room = arrivals.entry(s.habitat.field).or_default();
                if room.is_empty() && s.habitat.density >= 3 {
                    let band = s.habitat.band;
                    for level in band.start..=band.end {
                        if let Some(rows) = near_level.get_mut(level as usize) {
                            rows.push(i);
                        }
                    }
                }
                room.push(i);
            }
        }
        Self {
            levels,
            starters,
            soul_sources: Vec::new(),
            legacy,
            grid_keys,
            anchors,
            field_count,
            near_level,
            arrivals,
        }
    }

    /// Restrict quest preferences to the same level bands as a normal
    /// hunting route. Share one index even with thousands of active goals.
    pub fn index_souls(&mut self, world: &LoadedWorldData, spots: &[BotSpot]) {
        self.soul_sources = self.levels.iter().map(|band| {
            band.iter().copied().filter(|&i| {
                world.souls.sources.get(&spots[i].npc_id).is_some_and(|r| !r.boss())
            }).collect()
        }).collect();
    }

    pub fn soul_source<'a>(&self, world: &LoadedWorldData, spots: &'a [BotSpot], b: &BotState, stage: u8) -> Option<&'a BotSpot> {
        if b.party_id.is_none() && b.risk.target(b.level)<b.level {return None}
        let list = self.soul_sources.get(b.level as usize)?;
        let p = b.profile.as_ref()?;
        let start = hash64(b.id as u64 ^ b.kills.rotate_left(24)) as usize % list.len().max(1);
        list[start..].iter().chain(&list[..start]).take(24)
            .filter_map(|&i| {
                let spot = spots.get(i)?;
                if !spot.habitat.ground.allows(b) || b.party_id.is_none() && !b.risk.permits(self,spots,b.level,spot)
                    || spot.npc_level > b.level as f64 + 2.
                    || !world.souls.sources.get(&spot.npc_id)?.admits(stage) {
                    return None;
                }
                let npc = world.npc_templates.get(&spot.npc_id)?;
                if power(p, b.max_hp, npc) < MIN_SOLO_POWER_RATIO {
                    return None;
                }
                let size = spot.habitat.pulls.as_ref().map_or(1., |g| g.mean);
                let seconds = size * npc.effective_max_hp() / p.dps(npc).max(0.01);
                let risk = (seconds * npc.atk_spd.max(1) as f64 / 500.).ceil()
                    * l2_matchup_core::pack_factor(size, 0.)
                    * (70. * npc.p_atk / p.stats.p_def.max(1.)).max(1.)
                    * l2_matchup_core::expected_hit_chance(npc.combat_accuracy(), p.evasion);
                if seconds > 40. || risk > b.max_hp * 0.55 { return None; }
                let walk = (f64::from(b.loc_x)-f64::from(spot.x)).hypot(f64::from(b.loc_y)-f64::from(spot.y));
                Some((walk / 8000. + seconds + (b.level as f64 - spot.npc_level).abs(),spot))
            })
            .min_by(|a,b|a.0.total_cmp(&b.0)).map(|(_,s)|s)
    }

    pub fn arrivals<'a>(&'a self, spots: &'a [BotSpot], key: &str) -> impl Iterator<Item=&'a BotSpot> {
        self.saved(spots,key)
            .and_then(|s| self.arrivals.get(&s.habitat.field))
            .into_iter().flatten().map(|&i| &spots[i])
    }

    pub fn same_cell(at: (i32,i32,i32), point: (i32,i32,i32)) -> bool {
        at.0.div_euclid(catalog::CELL) == point.0.div_euclid(catalog::CELL)
            && at.1.div_euclid(catalog::CELL) == point.1.div_euclid(catalog::CELL)
            && at.2.abs_diff(point.2) < 500
    }

    pub fn saved<'a>(&self, spots: &'a [BotSpot], key: &str) -> Option<&'a BotSpot> {
        if let Some(id)=key.strip_prefix("native_grid_").and_then(|v|v.strip_suffix("_v2")) {
            return self.grid_keys.get(id).and_then(|&i|spots.get(i)).filter(|s|s.key==key);
        }
        // The final component is the spawn ordinal. If a data update reordered
        // spawns, reject a mismatched NPC instead of using another species.
        let ordinal = key.rsplit_once('_')?.1.parse::<usize>().ok()?;
        let i = if key.starts_with("native_spot_") {
            *self.legacy.get(&ordinal).unwrap_or(&ordinal)
        } else {
            ordinal
        };
        spots.get(i).filter(|spot| spot.key == key)
    }

    /// Recover a pre-update ordinal only with a matching NPC *and* position.
    /// A missing or incompatible key must not reassign a partial kill.
    pub fn restored<'a>(
        &self,
        spots: &'a [BotSpot],
        key: &str,
        x: i32,
        y: i32,
        z: i32,
    ) -> Option<&'a BotSpot> {
        let exact = self.saved(spots, key);
        if exact.is_some_and(|s| (s.x, s.y, s.z) == (x, y, z)) {
            return exact;
        }
        let id = key
            .strip_prefix("native_spot_")
            .or_else(|| key.strip_prefix("native_grid_"))
            .and_then(|s| s.split_once('_'))
            .and_then(|(s, _)| s.parse::<u32>().ok());
        id.and_then(|id| self.anchors.get(&(id, x, y, z)))
            .and_then(|&i| spots.get(i))
            .or(exact)
            .or_else(|| {
                let (stem,ordinal) = key.strip_prefix("native_grid_")?.rsplit_once('_')?;
                ordinal.parse::<usize>().ok()?;
                self.grid_keys.get(stem).and_then(|&i|spots.get(i))
            })
    }

    pub fn choices(&self, level: i32) -> &[usize] {
        self.levels
            .get(level as usize)
            .map_or(&[], |v| v.as_slice())
    }

    /// Prefer nearby fields for new hunters and missing starter itineraries.
    /// Vary the distance by one short run to spread a wave across fields.
    pub fn starter_field<'a>(
        &self,
        spots: &'a [BotSpot],
        bot: &BotState,
        salt: u64,
    ) -> Option<&'a BotSpot> {
        self.starters
            .get(&(bot.current_region.as_str(), bot.level))?
            .iter()
            .copied()
            .filter(|&i| spots[i].habitat.ground.allows(bot))
            .min_by_key(|&i| {
                let s = &spots[i];
                let dx = i64::from(s.x) - i64::from(bot.loc_x);
                let dy = i64::from(s.y) - i64::from(bot.loc_y);
                let distance = (dx * dx + dy * dy).isqrt() as u64;
                (s.npc_level > f64::from(bot.level) + 1., distance + hash64(salt ^ i as u64) % 1200)
            })
            .map(|i| &spots[i])
    }

    pub fn local_fields<'a>(
        &'a self, spots: &'a [BotSpot], town: &'static str, level: i32,
    ) -> impl Iterator<Item = &'a BotSpot> {
        self.starters.get(&(town, level)).into_iter().flatten().map(|&i| &spots[i])
    }

    pub fn pick_for_level<'a>(
        &self,
        spots: &'a [BotSpot],
        level: i32,
        salt: u64,
        home: Option<&str>,
        accept: impl Fn(&BotSpot) -> bool,
    ) -> Option<&'a BotSpot> {
        if let Some(town) = home
            && let Some(band) = self.starters.get(&(town, level))
        {
            let first = hash64(salt) as usize % band.len();
            if let Some(spot) = band[first..].iter().chain(&band[..first])
                .map(|&i| &spots[i]).find(|s| accept(s))
            {
                return Some(spot);
            }
        }
        self.pick_available(spots, level, salt, accept)
    }

    pub fn pick<'a>(&self, spots: &'a [BotSpot], level: i32, salt: u64) -> Option<&'a BotSpot> {
        self.pick_available(spots,level,salt,|_|true)
    }

    pub fn pick_available<'a>(&self, spots: &'a [BotSpot], level:i32, salt:u64, accept: impl Fn(&BotSpot)->bool) -> Option<&'a BotSpot> {
        if spots.is_empty() {
            return None;
        }
        let fallback;
        let choices = if let Some(list) = self.levels.get(level as usize) {
            list
        } else {
            let mainland: Vec<_> = spots.iter().map(is_mainland_spot).collect();
            fallback = candidates(spots, &mainland, level);
            &fallback
        };
        let hash = hash64(salt) as usize;
        // Preserve the original draw. Probe neighbours only when it is
        // forbidden. A recovering hunter may need the next lower band.
        if choices.is_empty() {
            return spots.get(hash % spots.len()).filter(|s| accept(s));
        }
        for band in [choices.as_slice(),self.choices((level-4).max(1)),self.choices((level-8).max(1))] {
            let first = hash % band.len().max(1);
            if let Some(s) = band[first..].iter().chain(&band[..first]).take(40)
                .filter_map(|&i|spots.get(i)).find(|s|accept(s)) {
                return Some(s);
            }
        }
        None
    }
}

fn candidates(spots: &[BotSpot], mainland: &[bool], level: i32) -> Vec<usize> {
    for width in [if level < 10 { 3.0 } else { 4.0 }, 8.0] {
        let mut choices: Vec<_> = spots
            .iter()
            .enumerate()
            .filter(|(_, s)| (s.npc_level - f64::from(level)).abs() <= width)
            .map(|(idx, _)| idx)
            .collect();
        if !choices.is_empty() {
            if level >= 20 && choices.iter().any(|&i| mainland[i]) {
                choices.retain(|&i| mainland[i]);
            }
            return choices;
        }
    }
    Vec::new()
}

fn power(profile: &Profile, hp: f64, npc: &NpcTemplate) -> f64 {
    let stats = profile.stats;
    let mage = profile.tactics.attacks.iter().any(|a| a.skill.magic);
    target_power_ratio(&PowerRatioInput {
        role: if mage {
            TargetRole::Mage
        } else {
            TargetRole::Other
        },
        bot_p_atk: stats.p_atk,
        bot_m_atk: stats.m_atk,
        bot_p_def: stats.p_def,
        bot_max_hp: hp,
        npc_p_atk: npc.p_atk,
        npc_p_def: npc.p_def,
        npc_m_def: npc.m_def,
        npc_max_hp: npc.effective_max_hp(),
        bot_offense_ratio: 0.,
    })
    .unwrap_or(1.)
}

impl HuntingSpots {
    /// Recovery for a solo hunter who cannot win the normal level match.
    /// Examine a bounded sample per level band. Keep the current spot when
    /// feasible and never mint an equipment kit for a restored character.
    pub fn safer<'a>(
        &self,
        spots: &'a [BotSpot],
        world: &LoadedWorldData,
        bot: &BotState,
    ) -> Option<&'a BotSpot> {
        let p = bot.profile.as_deref()?;
        let current = world.npc_templates.get(&bot.mob_id)?;
        let target = bot.risk.target(bot.level);
        let blocked = !bot.ground.allows(bot) || bot.risk.avoids(&bot.spot_id) || (target < bot.level && bot.mob_level > f64::from(target));
        if !blocked && target == bot.level
            && p.weapon.is_armed()
            && power(p, bot.max_hp, current) >= MIN_SOLO_POWER_RATIO
        {
            return None;
        }
        let evaluate = |npc: &NpcTemplate| {
            let time = npc.effective_max_hp() / p.dps(npc).max(0.01);
            let strikes = (time * npc.atk_spd.max(1) as f64 / 500.).ceil();
            let exposure = strikes
                * (70. * npc.p_atk / p.stats.p_def.max(1.)).max(1.)
                * l2_matchup_core::expected_hit_chance(npc.combat_accuracy(), p.evasion);
            (time, exposure / bot.max_hp.max(1.))
        };
        let (time, risk) = evaluate(current);
        if risk < 0.6 && time < 45. && !blocked {
            return None;
        }
        let mut best = None;
        let mut score = f64::NEG_INFINITY;
        let seed = hash64(bot.id as u64 ^ bot.deaths.rotate_left(32));
        for gap in [0, 4, 7, 11, 16, 22, 30, 40, 52, 65] {
            let level = (target - gap).max(1) as usize;
            let Some(indices) = self.levels.get(level) else {
                continue;
            };
            for i in 0..indices.len().min(12) {
                let k = hash64(seed.wrapping_add(i as u64)) as usize % indices.len();
                let spot = &spots[indices[k]];
                if spot.npc_id == bot.mob_id || spot.npc_level > bot.level as f64 + 2.
                    || !bot.risk.permits(self,spots,bot.level,spot) || !spot.habitat.ground.allows(bot) {
                    continue;
                }
                let Some(npc) = world.npc_templates.get(&spot.npc_id) else {
                    continue;
                };
                let (seconds, danger) = evaluate(npc);
                if danger > 0.55 || seconds > 40. {
                    continue;
                }
                let (exp, _) = l2_cold_world_core::rewards::mob_experience_rewards(
                    spot.npc_exp,
                    spot.npc_sp,
                    bot.level as f64,
                    spot.npc_level,
                );
                let walking = (spot.spacing - p.attack_range).max(0.) / p.run_speed.max(1.);
                let value = exp / (seconds + walking + 0.45 + danger * 30.);
                if value > score {
                    best = Some(spot);
                    score = value;
                }
            }
            if best.is_some() || level == 1 {
                break;
            }
        }
        best
    }
}
