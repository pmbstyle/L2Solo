//! SQL boundary for player-led Q501. Only the player branch uses this
//! journal. The autonomous clan trial shares the table, never the row.
use super::*;
use l2_clan_core::alliance::{Action, Changes, PROOF, QUEST_ID, Quest, Refusal, Stage};
use l2_clan_core::clan_rules_ext::{ALLIANCE_ITEMS, evaluate_clan_sp_reward};
mod inventory;
#[cfg(test)]
mod tests;

pub(crate) struct Request<'a> {
    pub clan: i64,
    pub actor: i64,
    pub now: i64,
    pub rate: f64,
    /// None starts a trial. A delayed action must still name the attempt.
    pub action: Option<Action<'a>>,
    pub started_at: Option<i64>,
}

#[derive(Debug)]
pub(crate) struct Receipt {
    pub state: Quest,
    pub changed: Vec<i64>,
    pub sacrifice: bool,
    pub wallet: Option<i64>,
    pub sp: Option<i64>,
}

type ResultStep = io::Result<Result<Receipt, &'static str>>;

fn decode(raw: &str) -> io::Result<Quest> {
    serde_json::from_str(raw).map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))
}
fn read(db: &Connection, clan: i64) -> io::Result<Option<String>> {
    db.prepare_cached("SELECT stateJson FROM clan_alliance_quests WHERE clanId=?")
        .map_err(sql_err)?
        .query_row([clan], |r| r.get(0))
        .optional()
        .map_err(sql_err)
}

pub(super) fn proof_allowed(db: &Connection, clan: i64, leader: i64) -> io::Result<bool> {
    let Some(raw) = read(db, clan)? else {
        return Ok(true);
    };
    Ok(decode(&raw).is_ok_and(|q| q.stage == Stage::Completed && q.leader_id == leader))
}

fn save(tx: &Transaction<'_>, clan: i64, q: &Quest) -> io::Result<()> {
    let raw = serde_json::to_string(q).map_err(io::Error::other)?;
    tx.execute(
        "INSERT INTO clan_alliance_quests(clanId,stateJson) VALUES(?,?)
        ON CONFLICT(clanId) DO UPDATE SET stateJson=excluded.stateJson",
        params![clan, raw],
    )
    .map_err(sql_err)?;
    let status = if q.stage.active() {
        "started"
    } else {
        "created"
    };
    let vars = format!("{{\"cond\":{}}}", q.stage.condition());
    tx.execute("INSERT INTO character_quests(characterId,questId,state,variables)
        SELECT id,?,?,? FROM characters WHERE id=?
        ON CONFLICT(characterId,questId) DO UPDATE SET state=excluded.state, variables=excluded.variables",
        params![QUEST_ID,status,vars,q.leader_id]).map_err(sql_err)?;
    Ok(())
}

fn member(db: &Connection, clan: i64, id: i64) -> io::Result<bool> {
    db.prepare_cached("SELECT EXISTS(SELECT 1 FROM characters WHERE id=? AND clanId=?)")
        .map_err(sql_err)?
        .query_row(params![id, clan], |r| r.get(0))
        .map_err(sql_err)
}

fn valid(
    db: &Connection,
    clan: i64,
    leader: i64,
    level: i32,
    q: &Quest,
    now: i64,
) -> io::Result<bool> {
    if q.expired(now)
        || level != 3
        || q.leader_id != leader
        || !q.roster_valid()
        || !member(db, clan, leader)?
    {
        return Ok(false);
    }
    for m in &q.members {
        if !member(db, clan, m.id)? {
            return Ok(false);
        }
    }
    Ok(true)
}

fn message(reason: Refusal) -> &'static str {
    match reason {
        Refusal::ChooseThree => "three_clan_members_required",
        Refusal::SelectCourierFirst => "select_courier_first",
        Refusal::RitualIncomplete => "ritual_not_complete",
        Refusal::InvalidAssignment => "invalid_assignment",
        Refusal::MissingItems => "missing_item",
        Refusal::Expired => "poison_expired",
        Refusal::WrongChest => "wrong_chest",
        Refusal::NoDrop => "no_drop",
        Refusal::Inactive => "quest_not_active",
        Refusal::WrongStep => "quest_step_not_ready",
    }
}

impl WorldStore {
    pub(crate) fn player_trials(&self) -> io::Result<Vec<(i64, Quest)>> {
        let mut stmt=self.conn.prepare_cached(
            "SELECT clanId,stateJson FROM clan_alliance_quests WHERE
             CASE WHEN json_valid(stateJson) THEN json_extract(stateJson,'$.kind')='player'
               AND json_extract(stateJson,'$.stage') IN ('started','loyalty','gathering','cured') ELSE 0 END
             ORDER BY clanId").map_err(sql_err)?;
        let entries = stmt
            .query_map([], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, String>(1)?)))
            .map_err(sql_err)?;
        let mut out = Vec::new();
        for row in entries {
            let (clan, raw) = row.map_err(sql_err)?;
            match decode(&raw) {
                Ok(q) => out.push((clan, q)),
                Err(e) => eprintln!("[alliance] unreadable clan {clan} journal: {e}"),
            }
        }
        Ok(out)
    }

    /// Use on login, roster changes and the absolute poison deadline.
    /// Background ticks can use the in-memory board between these checks.
    pub(crate) fn check_player_trial(
        &mut self,
        clan: i64,
        now: i64,
    ) -> io::Result<Option<Receipt>> {
        let Some(raw) = read(&self.conn, clan)? else {
            return Ok(None);
        };
        let Ok(q) = decode(&raw) else { return Ok(None) };
        if !q.stage.active() {
            return Ok(None);
        }
        let Some(c) = self.clan_by_id(clan) else {
            return Ok(None);
        };
        if valid(&self.conn, clan, c.leader_id, c.level, &q, now)? {
            return Ok(None);
        }
        let request = Request {
            clan,
            actor: q.leader_id,
            now,
            rate: 0.,
            action: Some(Action::Fail),
            started_at: Some(q.started_at),
        };
        Ok(self.alliance_step(request, None)?.ok())
    }

    /// The actor's bot row, when present, is a tentative snapshot taken
    /// after the bag checkpoint. The retry fee is paid from its own wallet.
    pub(crate) fn alliance_step(
        &mut self,
        r: Request<'_>,
        mut bot: Option<BotLifeRow>,
    ) -> ResultStep {
        let started = self.sqlite_write_start();
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        let Some((leader, level, name)) = tx
            .query_row(
                "SELECT c.leaderId, c.level, COALESCE(a.username,'') FROM clans c
             LEFT JOIN characters a ON a.id=c.leaderId WHERE c.id=?",
                [r.clan],
                |row| {
                    Ok((
                        row.get::<_, i64>(0)?,
                        row.get::<_, i32>(1)?,
                        row.get::<_, String>(2)?,
                    ))
                },
            )
            .optional()
            .map_err(sql_err)?
        else {
            return Ok(Err("clan_required"));
        };
        let saved = match read(&tx, r.clan)? {
            Some(raw) => match decode(&raw) {
                Ok(q) => Some(q),
                Err(_) => return Ok(Err("player_clan_required")),
            },
            None => None,
        };
        if r.started_at
            != saved
                .as_ref()
                .filter(|q| q.stage.active())
                .map(|q| q.started_at)
        {
            return Ok(Err("attempt_changed"));
        }
        let stale = if let Some(q) = saved.as_ref().filter(|q| q.stage.active()) {
            !valid(&tx, r.clan, leader, level, q, r.now)?
        } else {
            false
        };
        if !stale {
            if level != 3 || !member(&tx, r.clan, r.actor)? {
                return Ok(Err("clan_level_three_required"));
            }
            if name.starts_with("bot_") || name.is_empty() {
                return Ok(Err("player_clan_required"));
            }
            if let Some(Action::Assign { id, .. }) = r.action
                && !member(&tx, r.clan, id)?
            {
                return Ok(Err("invalid_assignment"));
            }
        }
        let (mut quest, changes) = if stale {
            let mut q = saved.expect("stale quest was loaded");
            q.stage = Stage::Failed;
            bot = None;
            (
                q,
                Changes {
                    cleanup: true,
                    ..Default::default()
                },
            )
        } else if let Some(op) = r.action {
            let Some(mut q) = saved else {
                return Ok(Err("quest_not_active"));
            };
            if op == Action::Ritual {
                for id in q.selection {
                    if !member(&tx, r.clan, id)? {
                        return Ok(Err("three_clan_members_required"));
                    }
                }
            }
            let edits = match q.advance(r.actor, op, r.now) {
                Ok(changes) => changes,
                Err(e) => return Ok(Err(message(e))),
            };
            (q, edits)
        } else {
            if r.actor != leader || saved.as_ref().is_some_and(|q| q.stage.active()) {
                return Ok(Err("quest_step_not_ready"));
            }
            let started: usize = tx.query_row(
                "SELECT COUNT(*) FROM character_quests WHERE characterId=? AND questId<>? AND state='started'",
                params![leader, QUEST_ID], |row| row.get(0),
            ).map_err(sql_err)?;
            if started >= l2_quest_core::runtime_rules::MAX_ACTIVE_QUESTS as usize {
                return Ok(Err("quest_limit"));
            }
            let proof: bool = tx.query_row("SELECT EXISTS(SELECT 1 FROM items WHERE characterId=? AND selfId=? AND amount>0)",
                params![leader,PROOF],|row|row.get(0)).map_err(sql_err)?;
            if proof {
                return Ok(Err("already_has_proof"));
            }
            (Quest::new(leader, r.now), Changes::default())
        };
        let mut owners = vec![r.actor];
        if r.actor != quest.leader_id {
            owners.push(quest.leader_id);
        }
        flush_pending_chars_in_tx(&tx, &self.pending, &owners)?;
        if let Some(b) = &bot {
            if b.character_id != r.actor || b.adena < 0 || !b.account_name.starts_with("bot_") {
                return Ok(Err("invalid_courier"));
            }
            let matches: bool = tx.query_row(
                "SELECT EXISTS(SELECT 1 FROM characters c JOIN bot_life_state l ON l.characterId=c.id
                 WHERE c.id=? AND c.username=? AND l.accountName=c.username AND c.clanId=?)",
                params![b.character_id,b.account_name,r.clan],
                |row|row.get(0),
            ).map_err(sql_err)?;
            if !matches {
                return Ok(Err("invalid_courier"));
            }
        }
        let mut changed = Vec::new();
        if let Err(reason) = inventory::apply(&tx, &mut quest, &changes, &mut bot, &mut changed)? {
            return Ok(Err(reason));
        }
        let wallet = bot.as_ref().map(|b| b.adena);
        if let Some(row) = bot {
            Self::write_bot_life_rows(&tx, &[row])?;
        }
        let mut sp = None;
        if changes.reward_sp {
            let before = tx
                .query_row("SELECT sp FROM characters WHERE id=?", [leader], |row| {
                    row.get::<_, i64>(0)
                })
                .map_err(sql_err)?;
            let Some(grant) =
                evaluate_clan_sp_reward(QUEST_ID.into(), r.rate, before).filter(|v| v.reward >= 0)
            else {
                return Ok(Err("invalid_reward"));
            };
            tx.execute(
                "UPDATE characters SET sp=? WHERE id=?",
                params![grant.sp_after, leader],
            )
            .map_err(sql_err)?;
            sp = Some(grant.sp_after);
        }
        save(&tx, r.clan, &quest)?;
        tx.commit().map_err(sql_err)?;
        self.finish_sqlite_write(started);
        for id in owners {
            self.pending.remove(&id);
        }
        Ok(Ok(Receipt {
            state: quest,
            changed,
            sacrifice: changes.sacrifice,
            wallet,
            sp,
        }))
    }
}
