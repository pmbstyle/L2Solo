//! Directed C4 declarations are the source of truth for humans and bots.
//! Read one clan at a time. A decision is only a proposal until the writer
//! has checked the owner, alliance, headcounts and declaration direction.
use super::*;
use l2_clan_core::clan_rules_ext::{WarClanRef, c4_war_declaration_with_privilege};
use l2_clan_core::social::SocialRelation;
use std::collections::BTreeMap;

#[derive(Default, Debug)]
pub(crate) struct Opponent {
    pub sent: Option<i64>,
    pub received: Option<i64>,
    pub withdrawn: Option<i64>,
    pub contact: i64,
    pub kills: i64,
    pub losses: i64,
    pub victims: i64,
    pub relation: Option<SocialRelation>,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Command {
    pub target: i64,
    pub declare: bool,
    pub reason: &'static str,
}
#[derive(Debug)]
pub(crate) struct Change {
    pub from: i64,
    pub command: Command,
    pub enemy: String,
}

fn roster(db: &Connection, id: i64) -> io::Result<Option<(WarClanRef, String)>> {
    db.prepare_cached(
        "SELECT name,level,allyId,dissolvingExpiryTime,
            (SELECT COUNT(*) FROM characters WHERE clanId=c.id)
            FROM clans c WHERE c.id=?",
    )
    .map_err(sql_err)?
    .query_row([id], |r| {
        Ok((
            WarClanRef {
                id: Some(id as f64),
                level: r.get(1)?,
                ally_id: r.get(2)?,
                dissolving_expiry_time: r.get(3)?,
                members: r.get(4)?,
            },
            r.get(0)?,
        ))
    })
    .optional()
    .map_err(sql_err)
}

impl WorldStore {
    pub(crate) fn war_opponents(
        &self,
        clan: i64,
        now: i64,
        loss_window: i64,
        cooldown: i64,
    ) -> io::Result<BTreeMap<i64, Opponent>> {
        let mut enemies = BTreeMap::<i64, Opponent>::new();
        let mut q = self
            .conn
            .prepare_cached(
                "SELECT attackerClanId,defenderClanId,startedAt
            FROM clan_wars WHERE attackerClanId=?1 OR defenderClanId=?1",
            )
            .map_err(sql_err)?;
        let mut rows = q.query([clan]).map_err(sql_err)?;
        while let Some(r) = rows.next().map_err(sql_err)? {
            let a = r.get::<_, i64>(0).map_err(sql_err)?;
            let b = r.get::<_, i64>(1).map_err(sql_err)?;
            let at = r.get::<_, i64>(2).map_err(sql_err)?;
            if a == clan {
                enemies.entry(b).or_default().sent = Some(at)
            } else {
                enemies.entry(a).or_default().received = Some(at)
            }
        }
        let raw = self
            .conn
            .prepare_cached("SELECT snapshotJson FROM clan_social_memory WHERE clanId=?")
            .map_err(sql_err)?
            .query_row([clan], |r| r.get::<_, String>(0))
            .optional()
            .map_err(sql_err)?;
        if let Some(raw) = raw {
            for rel in social::decode(clan, &raw)?.relations {
                if rel.kind != "clan" || rel.target_id <= 0. {
                    continue;
                }
                let target = rel.target_id as i64;
                if rel.hostility > 0. || enemies.contains_key(&target) {
                    enemies.entry(target).or_default().relation = Some(rel)
                }
            }
        }
        if enemies.is_empty() {
            return Ok(enemies);
        }
        let mut q = self
            .conn
            .prepare_cached(
                "SELECT toClanId,MAX(createdAt) FROM clan_war_events
             WHERE fromClanId=? AND action='withdraw' AND createdAt>? GROUP BY toClanId",
            )
            .map_err(sql_err)?;
        let mut rows = q
            .query(params![clan, now.saturating_sub(cooldown)])
            .map_err(sql_err)?;
        while let Some(r) = rows.next().map_err(sql_err)? {
            if let Some(e) = enemies.get_mut(&r.get::<_, i64>(0).map_err(sql_err)?) {
                e.withdrawn = Some(r.get(1).map_err(sql_err)?);
            }
        }
        // Fetch the last contact even outside the casualty window. A quiet
        // period longer than that window must still see a recent battle.
        let mut q = self
            .conn
            .prepare_cached(
                "SELECT
             CASE WHEN fromClanId=?1 THEN toClanId ELSE fromClanId END AS enemy,MAX(at),
             SUM(CASE WHEN at>=?2 AND fromClanId=?1 THEN killed ELSE 0 END),
             SUM(CASE WHEN at>=?2 AND toClanId=?1 THEN killed ELSE 0 END),
             COUNT(DISTINCT CASE WHEN at>=?2 AND toClanId=?1 AND killed=1 THEN victimId END)
             FROM clan_war_combat WHERE (fromClanId=?1 OR toClanId=?1) AND at<=?3 AND at>=?4
             GROUP BY enemy",
            )
            .map_err(sql_err)?;
        let mut rows = q
            .query(params![
                clan,
                now.saturating_sub(loss_window),
                now,
                now.saturating_sub(86_400_000)
            ])
            .map_err(sql_err)?;
        while let Some(r) = rows.next().map_err(sql_err)? {
            if let Some(e) = enemies.get_mut(&r.get::<_, i64>(0).map_err(sql_err)?) {
                e.contact = r.get(1).map_err(sql_err)?;
                e.kills = r.get(2).map_err(sql_err)?;
                e.losses = r.get(3).map_err(sql_err)?;
                e.victims = r.get(4).map_err(sql_err)?;
            }
        }
        Ok(enemies)
    }

    pub(crate) fn change_bot_war(
        &mut self,
        owner: Owner,
        command: Command,
        now: i64,
        cooldown: i64,
    ) -> io::Result<Option<Change>> {
        let id = owner.clan;
        let Command {
            target,
            declare,
            reason,
        } = command;
        if id <= 0 || target <= 0 || target == id {
            return Ok(None);
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        owner.authorize(&tx, now)?;
        let Some((other, enemy)) = roster(&tx, target)? else {
            return Ok(None);
        };
        let changed = if declare {
            let Some((ours, _)) = roster(&tx, id)? else {
                return Ok(None);
            };
            let (outgoing,incoming,ceased):(i64,Option<i64>,Option<i64>)=tx.query_row(
                "SELECT (SELECT COUNT(*) FROM clan_wars WHERE attackerClanId=?1),
                 (SELECT startedAt FROM clan_wars WHERE attackerClanId=?2 AND defenderClanId=?1),
                 (SELECT MAX(createdAt) FROM clan_war_events WHERE fromClanId=?1 AND toClanId=?2 AND action='withdraw')",
                params![id,target], |r|Ok((r.get(0)?,r.get(1)?,r.get(2)?))).map_err(sql_err)?;
            if c4_war_declaration_with_privilege(
                true,
                Some(&ours),
                Some(&other),
                outgoing as f64,
                incoming.is_some(),
                true,
            )
            .is_some()
                || (reason == "accept_war" && incoming.is_none())
                || ceased.is_some_and(|at| {
                    now.saturating_sub(at) < cooldown && !incoming.is_some_and(|t| t > at)
                })
            {
                return Ok(None);
            }
            tx.execute(
                "INSERT OR IGNORE INTO clan_wars(attackerClanId,defenderClanId,startedAt)
                    VALUES (?,?,?)",
                params![id, target, now],
            )
            .map_err(sql_err)?
        } else {
            tx.execute(
                "DELETE FROM clan_wars WHERE attackerClanId=? AND defenderClanId=?",
                params![id, target],
            )
            .map_err(sql_err)?
        };
        if changed == 0 {
            return Ok(None);
        }
        let action = if declare { "declare" } else { "withdraw" };
        tx.execute(
            "INSERT INTO clan_war_events(fromClanId,toClanId,actorId,action,reason,createdAt)
               VALUES (?,?,?,?,?,?)",
            params![id, target, owner.leader, action, reason, now],
        )
        .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        Ok(Some(Change {
            from: id,
            command,
            enemy,
        }))
    }
}
