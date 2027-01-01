//! Encode immutable slices directly into the checkpoint row. No cloning
//! imported stats or expanding the fight, timers and journals into JSON trees.
use super::*;
use serde::{Serialize, Serializer, ser::SerializeMap};

struct Stats<'a>(&'a BotState, i64);

impl Serialize for Stats<'_> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let Self(bot, now) = *self;
        let mut m = serializer.serialize_map(None)?;
        for (key, value) in &bot.extra_stats {
            if MANAGED_STATS_KEYS.contains(&key.as_str())
                || bot.provisions.is_some() && matches!(key.as_str(), "kitRates" | "nativeKit")
                || matches!(
                    key.as_str(),
                    "nativeFlagUntil" | "nativeRelations" | "partyHistory"
                )
                || key == "nativePartySlot"
                    && !bot
                        .party_id
                        .as_deref()
                        .is_some_and(|p| p.starts_with("native_party_"))
            {
                continue;
            }
            m.serialize_entry(key, value)?;
        }
        m.serialize_entry("native", &true)?;
        bot.decisions.encode(&mut m)?;
        if let Some(q) = &bot.ambition {
            m.serialize_entry("nativeAmbition", q)?;
        }
        if !bot.history.is_empty() {
            m.serialize_entry("partyHistory", &bot.history)?;
        }
        if let Some(relations) = &bot.relations {
            m.serialize_entry("nativeRelations", relations)?;
        }
        if bot.flag_until_ms > now {
            m.serialize_entry("nativeFlagUntil", &bot.flag_until_ms)?;
        }
        if bot.dead {
            m.serialize_entry("nativeRespawnAt", &bot.respawn_at_ms)?;
        }
        if let Some(trip) = &bot.errand {
            m.serialize_entry("nativeErrand", trip)?;
        }
        if let Some(stock) = bot.market_stock {
            m.serialize_entry("nativeMarketStock", &stock)?;
        }
        if bot.kill_progress > 0. && bot.activity == "hunting" && !bot.dead && bot.phase == "cold" {
            m.serialize_entry("nativeKillProgress", &bot.kill_progress)?;
        }
        if let Some(plan) = &bot.provisions {
            plan.encode(&mut m)?;
        }
        if let Some(journal) = &bot.learning {
            journal.encode(&mut m)?;
        }
        if let Some(agreement) = bot.agreement.as_ref().filter(|a| a.saved(bot)) {
            m.serialize_entry("nativePartyAgreement", agreement)?;
        }
        if let Some(memory) = &bot.hunt {
            m.serialize_entry("nativeHunt", memory)?;
        }
        if let Some(pet) = &bot.servitor
            && !bot.dead
            && pet.alive()
        {
            m.serialize_entry("nativeServitor", pet)?;
        }
        if bot.hunt.is_none() && !bot.dead && bot.buffs.charges.current(now.max(0) as u64) > 0 {
            m.serialize_entry("nativeCharges", &bot.buffs.charges)?;
        }
        if let Some(potion) = &bot.buffs.potion {
            m.serialize_entry("nativePotion", potion)?;
        }
        if bot.buffs.declined {
            m.serialize_entry("nativeRebuffDone", &true)?;
        }
        if let Some(snapshot) = bot.buffs.saved(now.max(0) as u64) {
            m.serialize_entry("nativeBuffs", &snapshot)?;
        }
        m.serialize_entry("role", &bot.role)?;
        m.serialize_entry("town", &bot.town)?;
        bot.risk.encode(&mut m, bot.party_id.as_deref())?;
        m.serialize_entry("kills", &bot.kills)?;
        m.serialize_entry("deaths", &bot.deaths)?;
        m.serialize_entry("clanId", &bot.clan_id)?;
        m.serialize_entry("karma", &bot.karma)?;
        m.serialize_entry("mobId", &bot.mob_id)?;
        m.serialize_entry("merchantTitle", &bot.merchant_title)?;
        m.end()
    }
}
pub(in crate::game_server::bots::living_world) fn encode(bot: &BotState, now: i64) -> String {
    // Reserve only for the lifetime of this batch. Veterans commonly
    // carry both a relationship journal and a provisioning plan.
    let capacity = if bot.relations.is_some() {
        2048
    } else if bot.hunt.is_some() {
        1280
    } else {
        512
    };
    let mut buffer = Vec::with_capacity(
        capacity
            + usize::from(bot.learning.is_some()) * 512
            + usize::from(bot.provisions.is_some()) * 512,
    );
    serde_json::to_writer(&mut buffer, &Stats(bot, now)).expect("serializable living bot state");
    String::from_utf8(buffer).expect("serde_json emits UTF-8")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::game_server::bots::bot_visibility::tests::make_test_bot;

    #[test]
    fn parallel_rows_match_sequential_order_timers_and_pending_skill_exclusions() {
        let mut l = LivingWorld::default();
        let seed = make_test_bot(&LoadedWorldData::minimal_builtin(), 0, 10, 20, 30);
        for id in 1..=1037 {
            let mut b = seed.clone();
            b.id = id;
            b.name = format!("Camp-{id}");
            b.flag_until_ms = id * 2;
            l.bots.push(b);
        }
        for blocked in [false, true] {
            if blocked {
                l.pending_training.extend([1, 23, 192, 193, 518, 1037]);
            }
            let expected: Vec<_> = l
                .bots
                .iter()
                .filter(|b| !l.pending_training.contains(&b.id))
                .map(|b| bot_life_row(b, 1000))
                .collect();
            assert_eq!(l.snapshot_rows(&l.bots, 1000), expected);
        }
    }
}
