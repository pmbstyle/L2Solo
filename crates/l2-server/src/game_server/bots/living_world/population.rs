//! One level gate per cohort. Batching and SQLite contention only change how
//! quickly an already admitted cohort is materialized.
use super::{BotState, SimulationConfig};
use crate::config::BotPopulationConfig;
use l2_bot_party_core::tactics_utility::{
    seed_is_playing, seed_next_wave, seed_wave_level_threshold,
};
use l2_cold_world_core::rewards::progression_preset_multiplier;
use serde_json::json;

pub(in crate::game_server::bots) struct Wave {
    pub(super) number: u64,
    // Absolute roster size after this wave, saved even on the very first birth.
    target: usize,
    threshold: f64,
    // LivingWorld appends to the roster. Rebuild these slots on every load.
    pub(super) members: Vec<usize>,
}

fn number(bot: &BotState) -> u64 {
    bot.extra_stats
        .get("populationWave")
        .and_then(|v| v.as_u64())
        .unwrap_or(0)
}

fn playing(bot: &BotState) -> bool {
    seed_is_playing(Some(&bot.activity))
        && !bot.extra_stats.contains_key("craftStationId")
        && !bot.extra_stats.contains_key("stationTrader")
        && !bot.extra_stats.contains_key("nativeCityStore")
}

impl Wave {
    pub(super) fn restore(bots: &[BotState], config: &SimulationConfig) -> Option<Self> {
        let pop = &config.bot_population;
        let size = pop.starter_bots_per_race.saturating_mul(5) as usize;
        if size == 0 || bots.len() >= pop.seed_limit() as usize {
            return None;
        }
        let mut latest = bots.iter().map(number).max().unwrap_or(0);
        let mut target = bots.len();
        let mut members = Vec::new();
        if latest > 0 {
            for (i, bot) in bots.iter().enumerate().filter(|(_, b)| number(b) == latest) {
                members.push(i);
                if let Some(n) = bot
                    .extra_stats
                    .get("nativeWaveTarget")
                    .and_then(|v| v.as_u64())
                {
                    target = target.max(n.min(u64::from(pop.seed_limit())) as usize);
                }
            }
        } else if !bots.is_empty() {
            // Pre-wave saves have no cohort IDs. Use the newest wave-sized group
            // in account sequence order, independent of the SQLite row order.
            members.extend(0..bots.len());
            members.sort_unstable_by_key(|&i| {
                let b = &bots[i];
                let seq = b
                    .account
                    .strip_prefix("bot_pop_")
                    .and_then(|v| v.parse::<u64>().ok());
                std::cmp::Reverse((seq, b.id))
            });
            members.truncate(size);
            if members.iter().any(|&i| playing(&bots[i])) {
                latest = bots.len().div_ceil(size) as u64;
            }
        }
        let multiplier = progression_preset_multiplier(&config.general.progression_preset);
        Some(Self {
            number: latest,
            target,
            threshold: seed_wave_level_threshold(multiplier),
            members,
        })
    }

    pub(super) fn stamp(&self, bot: &mut BotState) {
        bot.extra_stats
            .insert("populationWave".into(), json!(self.number));
        bot.extra_stats
            .insert("nativeWaveTarget".into(), json!(self.target));
    }

    pub(super) fn next_batch(&mut self, bots: &[BotState], pop: &BotPopulationConfig) -> usize {
        let cap = pop.seed_limit() as usize;
        if bots.len() >= cap || pop.starter_bots_per_race == 0 {
            return 0;
        }
        if bots.len() >= self.target {
            let mut sum = 0_u64;
            let mut count = 0_u64;
            for &i in &self.members {
                let bot = &bots[i];
                if playing(bot) {
                    sum += bot.level.max(1) as u64;
                    count += 1;
                }
            }
            let average = sum as f64 / count.max(1) as f64;
            let next = seed_next_wave(
                !bots.is_empty(),
                self.number as f64,
                average,
                self.threshold,
            ) as u64;
            if next <= self.number {
                return 0;
            }
            self.number = next;
            self.members.clear();
            self.target = bots
                .len()
                .saturating_add(pop.starter_bots_per_race.saturating_mul(5) as usize)
                .min(cap);
        }
        (self.target.min(cap) - bots.len()).min(pop.generated_cold_batch_size.max(1) as usize)
    }
}
