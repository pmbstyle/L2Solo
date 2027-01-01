//! Bounded clan-first recruitment for non-raid equipment requests. Clan
//! membership grants priority, never permission to skip kit, route or risk
//! checks. The regular personal matcher gets every unsigned request.
use super::*;
use l2_bot_population_core::clan_party_rules::{
    EqPartyHuntBackoff, EqPartyMemberIn, clan_eq_pty_allowed,
};
use l2_clan_core::{
    equipment::{self, EquipmentCandidate, EquippedItemSummary},
    goal::OperationMemberInput,
};

fn priority(w: &LoadedWorldData, b: &BotState, i: usize) -> Option<EquipmentCandidate> {
    let p = active(b)?;
    let item = b.direct_item()?;
    let slot = i32::try_from(number(&p["target"]["slot"])?).ok()?;
    let equipped = b
        .profile
        .as_ref()?
        .kit
        .items
        .iter()
        .filter(|r| r.equipped)
        .filter_map(|r| {
            Some(EquippedItemSummary {
                slots: vec![r.slot],
                rank: equipment::grade_rank(&w.static_world.get_item_meta(r.self_id)?.rank),
            })
        })
        .collect();
    Some(EquipmentCandidate {
        index: i.try_into().ok()?,
        member_id: b.id as f64,
        level: b.level.into(),
        eligible_pool: true,
        target_self_id: item.into(),
        target_slot_raw: slot.into(),
        target_slot: slot,
        plan_status: "active".into(),
        plan_effort: p["expectedEffort"].as_f64().unwrap_or(0.),
        target_grade: w.static_world.get_item_meta(item)?.rank.clone(),
        role: b.role.clone(),
        equipped,
    })
}

fn can_reach(b: &BotState, s: &BotSpot, gap: i32) -> bool {
    let hunt_backoffs = b
        .extra_stats
        .get("clanHuntBackoffs")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|row| {
            Some(EqPartyHuntBackoff {
                spot_id: row["spotId"].as_str()?.to_owned(),
                until_step: row["untilStep"].as_f64()?,
                started_at: row["startedAt"].as_f64().unwrap_or(0.),
            })
        })
        .collect();
    let facts = EqPartyMemberIn {
        level: b.level.into(),
        step_count: b.risk.step as f64,
        hunt_backoffs,
    };
    clan_eq_pty_allowed(
        &facts,
        &s.key,
        Some("equipment"),
        b.clan_id as f64,
        false,
        s.npc_level,
        0.,
        gap.into(),
    )
}

impl LivingWorld {
    fn field_crew(
        &self,
        w: &LoadedWorldData,
        c: &SimClan,
        lead: usize,
        now: i64,
        size: u8,
    ) -> Option<(Vec<usize>, String, agreement::Assignment)> {
        let (min, max, gap) = self.equipment_hunt_limits(c)?;
        let owner = &self.bots[lead];
        let p = active(owner)?;
        let item = owner.direct_item()?;
        let slot = number(&p["target"]["slot"])?;
        let (key, npc) = validated(self, w, lead)?;
        let d = spot(self, &key, npc)?;
        let spoil = p["next"]["sourceKind"] == "spoil";
        let mut candidates = Vec::new();
        for id in &c.members {
            let Some(&i) = self.by_id.get(id) else {
                continue;
            };
            let b = &self.bots[i];
            if b.clan_id != c.id {
                continue;
            }
            if b.on_equipment_call() {
                return None;
            }
            if !self.cleared_for_hunt(i)
                || self.is_trading(*id)
                || self.changing_kit(*id)
                || !recruitment::free(self, i, now)
                || !allowed(self, b, d, true)
                || !can_reach(b, d, gap)
            {
                continue;
            }
            if i != lead {
                // A second owner can come if their real objective is the same camp.
                if b.direct_hunt() {
                    if !validated(self, w, i).is_some_and(|(k, n)| k == key && n == npc) {
                        continue;
                    }
                } else if b.extra_stats.get(REQUEST).is_some_and(|r| !r.is_null())
                    || b.extra_stats.get(PLAN).is_some_and(|v| {
                        matches!(
                            v["status"].as_str(),
                            Some("active" | "blocked" | "ready_to_craft" | "component_ready")
                        )
                    })
                {
                    continue;
                }
                if !recruitment::compatible(self, &[lead, i], now) {
                    continue;
                }
            }
            candidates.push(OperationMemberInput {
                id: b.id as f64,
                role: b.role.clone(),
                level: b.level.into(),
                available: true,
            });
        }
        let chosen = equipment::equipment_roster(
            &candidates,
            owner.id as f64,
            max.min(size.into()),
            spoil,
            |id| {
                self.by_id
                    .get(&(id as i64))
                    .is_some_and(|&i| self.bots[i].spoiler(w).is_some())
            },
        );
        if chosen.len() < 2 {
            return None;
        }
        let mut team = Vec::with_capacity(chosen.len());
        team.push(lead);
        for id in chosen {
            let &i = self.by_id.get(&(id as i64))?;
            if i != lead && !team.contains(&i) {
                team.push(i)
            }
        }
        if team.len() < 2 || !recruitment::compatible(self, &team, now) {
            return None;
        }
        let task = agreement::Assignment {
            clan_id: c.id,
            beneficiary_id: owner.id,
            item_id: item,
            held_at_start: owns(owner, item),
            npc_id: npc,
            minimum: min.min(team.len()) as u8,
            goal_key: equipment::goal_key(c.id as f64, owner.id as f64, item.into(), slot.into()),
            started_at: now,
        };
        Some((team, key, task))
    }

    pub(in crate::game_server::bots::living_world::parties) fn assist_clan_hunters(
        &mut self,
        w: &LoadedWorldData,
        size: u8,
        now: i64,
        owners: &[usize],
    ) {
        if size < 2 || owners.is_empty() || self.clans.is_empty() {
            return;
        }
        let skip = ((now.max(0) / 15_000) as usize).wrapping_mul(PAGE) % owners.len();
        let mut calls = Vec::<(i64, Vec<usize>)>::new();
        for &i in owners
            .iter()
            .cycle()
            .skip(skip)
            .take(PAGE.min(owners.len()))
        {
            let clan = self.bots[i].clan_id;
            if clan <= 0 || !recruitment::free(self, i, now) {
                continue;
            }
            self.bots[i].gear_progress(&mut self.work, now, 0, 0, false);
            if !self.bots[i].direct_hunt() {
                continue;
            }
            if let Some((_, ids)) = calls.iter_mut().find(|(id, _)| *id == clan) {
                ids.push(i)
            } else if calls.len() < TEAMS {
                calls.push((clan, vec![i]));
            }
        }
        for (clan, ids) in calls {
            let Some(c) = self.clans.iter().find(|c| c.id == clan) else {
                continue;
            };
            if self.equipment_hunt_limits(c).is_none() {
                continue;
            }
            self.work.clan_hunt_reviews += 1;
            let lead = if ids.len() == 1 {
                ids[0]
            } else {
                let pool = ids
                    .iter()
                    .filter_map(|&i| priority(w, &self.bots[i], i))
                    .collect::<Vec<_>>();
                let Some(pick) = equipment::select_target_member(&pool, 0., false, false) else {
                    continue;
                };
                pick.index as usize
            };
            let Some((team, key, task)) = self.field_crew(w, c, lead, now, size) else {
                continue;
            };
            if self
                .sign_hunt(w, &team, &key, task.npc_id, now, Some(&task))
                .is_ok()
            {
                self.work.clan_hunt_teams += 1;
            }
        }
    }
}
