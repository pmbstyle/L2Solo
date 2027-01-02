//! Quest 501 for autonomous clans (ClanAllianceRepository.resolveBotClanAlliance).
//! Four generated members must qualify throughout the trial. No offline
//! accrual, no leader inventory mutation, no write to a player's quest.
use super::*;
use l2_clan_core::clan_rules_ext::{ALLIANCE_BOT_GAME_MINUTES, ALLIANCE_BOT_LEVEL};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
const GAME_MINUTE: i64 = 10_000;
const REQUIRED: i64 = ALLIANCE_BOT_GAME_MINUTES as i64 * GAME_MINUTE;

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct Trial {
    kind: String,
    stage: String,
    leader_id: i64,
    members: Vec<i64>,
    elapsed_ms: i64,
    last_tick: i64,
    epoch: String,
}

fn advance(
    saved: Option<Trial>,
    leader: i64,
    mut ready: BTreeSet<i64>,
    epoch: &str,
    now: i64,
) -> Option<Trial> {
    if !ready.contains(&leader) || ready.len() < 4 {
        let mut state = saved?;
        state.elapsed_ms = 0;
        state.stage = "waiting".into();
        state.last_tick = now;
        return Some(state);
    }
    if let Some(mut state) = saved.filter(|s| {
        s.leader_id == leader
            && s.stage == "running"
            && s.members.len() == 4
            && s.members.first() == Some(&leader)
            && s.members.iter().collect::<BTreeSet<_>>().len() == 4
            && s.members.iter().all(|id| ready.contains(id))
    }) {
        if state.epoch == epoch {
            state.elapsed_ms = state
                .elapsed_ms
                .saturating_add(now.saturating_sub(state.last_tick).max(0))
                .clamp(0, REQUIRED);
        }
        state.last_tick = now;
        state.epoch = epoch.into();
        return Some(state);
    }
    ready.remove(&leader);
    let members = std::iter::once(leader)
        .chain(ready.into_iter().take(3))
        .collect();
    Some(Trial {
        kind: "bot".into(),
        stage: "running".into(),
        leader_id: leader,
        members,
        elapsed_ms: 0,
        last_tick: now,
        epoch: epoch.into(),
    })
}

impl WorldStore {
    pub(crate) fn trial_for_clan(
        &mut self,
        owner: Owner,
        leader: &BotLifeRow,
        bag: &bot_storage::Inventory<'_>,
        eligible: &[i64],
        epoch: &str,
        now: i64,
    ) -> io::Result<Option<Promotion>> {
        if owner.level != 3 || owner.leader != leader.character_id || bag.owner != owner.leader {
            return Err(stale());
        }
        let key = owner.clan;
        let raw = self
            .conn
            .prepare_cached("SELECT stateJson FROM clan_alliance_quests WHERE clanId=?")
            .map_err(sql_err)?
            .query_row([key], |r| r.get::<_, String>(0))
            .optional()
            .map_err(sql_err)?;
        let saved = if let Some(data) = raw.as_ref() {
            let value =
                serde_json::from_str::<serde_json::Value>(data).map_err(io::Error::other)?;
            if value["kind"] != "bot" {
                return Ok(None);
            }
            Some(serde_json::from_value::<Trial>(value).map_err(io::Error::other)?)
        } else {
            None
        };
        if eligible.len() < 4 && saved.as_ref().is_none_or(|t| t.stage == "waiting") {
            return Ok(None);
        }
        let mut valid = BTreeSet::new();
        if eligible.len() >= 4 {
            let mut q = self
                .conn
                .prepare_cached(
                    "SELECT b.characterId FROM characters c
                JOIN bot_life_state b ON b.characterId=c.id WHERE c.clanId=? AND b.level>=?
                AND substr(b.accountName,1,4)='bot_'",
                )
                .map_err(sql_err)?;
            let ids = q
                .query_map(params![key, ALLIANCE_BOT_LEVEL], |r| r.get::<_, i64>(0))
                .map_err(sql_err)?;
            for id in ids {
                let id = id.map_err(sql_err)?;
                if eligible.contains(&id) {
                    valid.insert(id);
                }
            }
        }
        let Some(mut state) = advance(saved, owner.leader, valid, epoch, now) else {
            return Ok(None);
        };
        let req = clan_level_requirement(3).ok_or_else(stale)?;
        let promote = state.elapsed_ms >= REQUIRED && leader.sp >= req.sp;
        let sp = if promote {
            leader.sp - req.sp
        } else {
            leader.sp
        };
        if promote {
            state.stage = "completed".into()
        }
        let encoded = serde_json::to_string(&state).map_err(io::Error::other)?;
        let rows = if promote {
            std::slice::from_ref(leader)
        } else {
            &[]
        };
        let bags = if promote {
            std::slice::from_ref(bag)
        } else {
            &[]
        };
        let (items, ()) = self.with_bot_batch(rows, &[], bags, |tx, _| {
            owner.authorize(tx, now)?;
            let accepted = tx
                .execute(
                    "INSERT INTO clan_alliance_quests(clanId,stateJson) VALUES (?1,?2)
                ON CONFLICT(clanId) DO UPDATE SET stateJson=excluded.stateJson WHERE stateJson=?3",
                    params![key, encoded, raw],
                )
                .map_err(sql_err)?;
            if accepted != 1 {
                return Err(stale());
            }
            if promote {
                if tx
                    .execute(
                        "UPDATE clans SET level=4 WHERE id=? AND leaderId=? AND level=3",
                        params![key, owner.leader],
                    )
                    .map_err(sql_err)?
                    != 1
                {
                    return Err(stale());
                }
                if tx
                    .execute(
                        "UPDATE bot_life_state SET sp=? WHERE characterId=? AND sp=?",
                        params![sp, owner.leader, leader.sp],
                    )
                    .map_err(sql_err)?
                    != 1
                {
                    return Err(stale());
                }
                tx.execute(
                    "UPDATE characters SET sp=? WHERE id=?",
                    params![sp, owner.leader],
                )
                .map_err(sql_err)?;
                tx.execute(
                    "UPDATE clan_simulation_clans SET stateJson=json_set(stateJson,
                    '$.level',4,'$.goal',NULL,'$.updatedAt',?1),updatedAt=?1 WHERE clanId=?2",
                    params![now, key],
                )
                .map_err(sql_err)?;
            }
            Ok(())
        })?;
        Ok(promote.then_some(Promotion {
            level: 4,
            sp,
            proof: None,
            items,
        }))
    }
}
