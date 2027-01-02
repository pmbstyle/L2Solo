//! Only an actual incident changes directed memory. The bounded list and
//! the encounter are checkpointed with the actor even outside observer range.
use super::*;
use contest::{Affiliation, PersonaTraits, RelationAssess};
use l2_bot_population_core::clan_party_rules::persona_random;

pub(in crate::game_server::bots::living_world) fn persona(b: &BotState) -> PersonaTraits {
    if let Some(persona) = b.persona {
        let t = persona.traits;
        return PersonaTraits {
            sociability: t.sociability,
            commitment: t.commitment,
            caution: t.caution,
            ambition: t.ambition,
            assertiveness: t.assertiveness,
            empathy: t.empathy,
            resilience: t.resilience,
        };
    }
    let seed = b.id.to_string();
    let get = |key: &str| {
        b.extra_stats
            .get("persona")
            .and_then(|v| v.get("traits"))
            .and_then(|v| v.get(key))
            .and_then(Value::as_f64)
            .unwrap_or_else(|| persona_random(&seed, key))
            .clamp(0., 1.)
    };
    PersonaTraits {
        sociability: get("sociability"),
        commitment: get("commitment"),
        caution: get("caution"),
        ambition: get("ambition"),
        assertiveness: get("assertiveness"),
        empathy: get("empathy"),
        resilience: get("resilience"),
    }
}

pub(super) fn relation(a: &BotState, b: &BotState, war: bool, now: i64) -> RelationAssess {
    let own = a.clan_id != 0 && a.clan_id == b.clan_id
        || a.party_id.is_some() && a.party_id == b.party_id;
    let feelings = a.feelings_for(b.id, now);
    let disposition = match feelings {
        None => "unknown",
        Some(v) if v.hostility >= 10. || v.trust <= -10. => "hostile",
        Some(v) if v.trust >= 5. || v.affinity >= 5. => "friendly",
        Some(v) if v.trust < -1. || v.hostility >= 2. => "wary",
        Some(_) => "familiar",
    };
    RelationAssess {
        ready: true,
        revision: a.relations.as_ref().map_or(0., |r| r.revision as f64),
        affiliation: if a.id == b.id {
            Affiliation::SelfRel
        } else if own {
            Affiliation::Own
        } else {
            Affiliation::Stranger
        },
        source_clan_id: a.clan_id as f64,
        target_clan_id: b.clan_id as f64,
        personal: feelings,
        effective: feelings,
        disposition: disposition.into(),
        war_mutual: war,
        ..Default::default()
    }
}

impl LivingWorld {
    pub(in crate::game_server::bots) fn feelings(
        &self,
        x: i64,
        y: i64,
        now: i64,
    ) -> (RelationAssess, RelationAssess) {
        let a = &self.bots[self.by_id[&x]];
        let b = &self.bots[self.by_id[&y]];
        let war = self.mutual(a.clan_id, b.clan_id);
        (relation(a, b, war, now), relation(b, a, war, now))
    }

    pub(super) fn unit(
        &self,
        w: &LoadedWorldData,
        slot: usize,
        now: i64,
    ) -> contest::ContestUnitSpec {
        let b = &self.bots[slot];
        let mut levels = 0.;
        let members = self
            .side_at(slot)
            .into_iter()
            .filter_map(|i| {
                let a = &self.bots[i];
                if a.dead
                    || a.activity != "hunting"
                    || a.mob_id != b.mob_id
                    || a.spot_id != b.spot_id
                {
                    return None;
                }
                let inventory = a
                    .profile
                    .as_ref()?
                    .kit
                    .items
                    .iter()
                    .filter(|it| it.equipped && matches!(it.slot, 7 | 10 | 14 | 15))
                    .filter_map(|it| {
                        Some(contest::EquippedItemSpec {
                            slots: vec![it.slot],
                            rank: w.static_world.get_item_meta(it.self_id)?.rank.clone(),
                            enchant: it.enchant as f64,
                            has_worn_weapon_enchant: false,
                            worn_weapon_enchant: 0.,
                        })
                    })
                    .collect();
                levels += f64::from(a.level);
                let pet = a.servitor.as_ref().filter(|s| s.active(now));
                Some(contest::ContestMemberSpec {
                    character_id: a.id as f64,
                    activity: a.activity.clone(),
                    has_spot_id: true,
                    hp: a.hp,
                    max_hp: a.max_hp,
                    cold_pvp_until: a.flag_until() as f64,
                    summon_active: pet.is_some(),
                    summon_expires_at: pet.map_or(0., |s| now.saturating_add(s.left) as f64),
                    inventory,
                })
            })
            .collect::<Vec<_>>();
        let key = b
            .party_id
            .clone()
            .unwrap_or_else(|| format!("solo:{}", b.id));
        contest::ContestUnitSpec {
            key,
            id: b.id as f64,
            name: b.name.clone(),
            party_id: b.party_id.clone(),
            party_revision: None,
            size: members.len() as f64,
            level: levels / members.len().max(1) as f64,
            hunters: members.len() as f64,
            holds: if b.party_id.is_none() && super::super::grounds::earning::commanded(b) {
                Some("commanded".into())
            } else if b.party_id.is_none() && b.risk.evacuating {
                Some("evacuation".into())
            } else {
                None
            },
            npc_id: b.mob_id as f64,
            hot: b.phase == "hot",
            revision: self.revision as f64,
            karma: b.karma.into(),
            flag_until: b.flag_until() as f64,
            members,
        }
    }
}
