//! Evidence belongs to the same SQLite transaction as its economic or combat
//! outcome. Group by clan so a single fight never rewrites a snapshot per hit.
use super::*;
use l2_clan_core::social::{self, ApplyContext, SocialEvent, SocialSnapshot};
use std::collections::{BTreeMap, HashMap};

const DAY: i64 = 86_400_000;

#[derive(Clone, Debug)]
pub(crate) struct Report {
    pub episode: String,
    pub at: i64,
    pub kind: &'static str,
    /// Victim / beneficiary and their clan at the time of the action.
    pub witness: i64,
    pub observer: i64,
    /// Attacker / helper and their clan at the time of the action.
    pub subject: i64,
    pub actor: i64,
    pub responsibility: &'static str,
    /// Captured from the authoritative bilateral declarations when the
    /// action happened. A later peace or declaration cannot change guilt.
    pub authorised: bool,
}

struct Memory {
    leader: i64,
    empathy: f64,
    assertiveness: f64,
    snapshot: SocialSnapshot,
    changed: bool,
}

fn bad_data(e: impl std::fmt::Display) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, e.to_string())
}

pub(super) fn decode(clan: i64, raw: &str) -> io::Result<SocialSnapshot> {
    let snap: SocialSnapshot = serde_json::from_str(raw).map_err(bad_data)?;
    if snap.clan_id != clan as f64 || snap.version != 1 {
        return Err(bad_data("unsupported or misattributed clan memory"));
    }
    Ok(snap)
}

fn load(tx: &Transaction<'_>, id: i64) -> io::Result<Option<Memory>> {
    let raw = tx
        .prepare_cached(
            "SELECT c.leaderId,m.snapshotJson,
        CASE WHEN json_valid(p.traitsJson) THEN json_extract(p.traitsJson,'$.empathy') END,
        CASE WHEN json_valid(p.traitsJson) THEN json_extract(p.traitsJson,'$.assertiveness') END
        FROM clans c LEFT JOIN bot_personas p ON p.characterId=c.leaderId
        LEFT JOIN clan_social_memory m ON m.clanId=c.id WHERE c.id=?",
        )
        .map_err(sql_err)?
        .query_row([id], |r| {
            Ok((
                r.get(0)?,
                r.get::<_, Option<String>>(1)?,
                r.get::<_, Option<f64>>(2)?.unwrap_or(0.5),
                r.get::<_, Option<f64>>(3)?.unwrap_or(0.5),
            ))
        })
        .optional()
        .map_err(sql_err)?;
    let Some((leader, json, empathy, assertiveness)) = raw else {
        return Ok(None);
    };
    // Do not replace an unreadable existing history with an empty one.
    let snapshot = match json {
        Some(data) => decode(id, &data)?,
        None => SocialSnapshot {
            version: 1,
            clan_id: id as f64,
            revision: 0.,
            replay_floor: -1.,
            relations: vec![],
            recent: vec![],
        },
    };
    Ok(Some(Memory {
        leader,
        empathy,
        assertiveness,
        snapshot,
        changed: false,
    }))
}

pub(super) fn persist(tx: &Transaction<'_>, reports: &[Report], now: i64) -> io::Result<()> {
    if reports.is_empty() {
        return Ok(());
    }
    let mut memories = BTreeMap::new();
    let mut members = HashMap::new();
    let mut combat = false;
    for r in reports {
        if r.witness <= 0
            || r.subject <= 0
            || r.witness == r.subject
            || (r.observer <= 0 && r.actor <= 0)
        {
            continue;
        }
        let fact = social::validate_evidence(
            &r.episode,
            r.observer as f64,
            r.actor as f64,
            r.responsibility,
            true,
            None,
        )
        .map_err(bad_data)?;
        let key = format!("{}:{}:{}:{}", r.episode, r.kind, r.witness, r.subject);
        if r.observer > 0
            && r.actor > 0
            && r.observer != r.actor
            && matches!(r.kind, "attacked" | "killed")
        {
            tx.prepare_cached("INSERT OR IGNORE INTO clan_war_combat
                (eventKey,fromClanId,toClanId,attackerId,victimId,at,killed) VALUES (?,?,?,?,?,?,?)")
                .map_err(sql_err)?.execute(params![key,r.actor,r.observer,r.subject,r.witness,r.at,r.kind=="killed"]).map_err(sql_err)?;
            combat = true;
        }
        if r.authorised || matches!(r.responsibility, "defense" | "unknown") {
            continue;
        }
        for c in [r.observer, r.actor] {
            if c > 0
                && let std::collections::btree_map::Entry::Vacant(e) = memories.entry(c)
            {
                e.insert(load(tx, c)?);
            }
        }
        let target_leader_id = memories
            .get(&r.actor)
            .and_then(Option::as_ref)
            .map(|m| m.leader as f64);
        let current_target_clan_id = if r.actor > 0 {
            let id = match members.entry(r.subject) {
                std::collections::hash_map::Entry::Occupied(e) => *e.get(),
                std::collections::hash_map::Entry::Vacant(e) => {
                    let id = tx
                        .prepare_cached("SELECT COALESCE(clanId,0) FROM characters WHERE id=?")
                        .map_err(sql_err)?
                        .query_row([r.subject], |row| row.get::<_, i64>(0))
                        .optional()
                        .map_err(sql_err)?
                        .unwrap_or_default();
                    *e.insert(id)
                }
            };
            Some(id as f64)
        } else {
            None
        };
        let event = SocialEvent {
            key,
            kind: "character".into(),
            event_type: r.kind.into(),
            source_id: r.witness as f64,
            target_id: r.subject as f64,
            at: r.at as f64,
            clan: Some(fact),
        };
        for c in [r.observer, if r.actor != r.observer { r.actor } else { 0 }] {
            let Some(Some(m)) = memories.get_mut(&c) else {
                continue;
            };
            let ctx = ApplyContext {
                authorised_war: r.authorised,
                current_target_clan_id,
                target_leader_id,
                leader_empathy: m.empathy,
                leader_assertiveness: m.assertiveness,
            };
            m.changed |=
                social::apply_event_mut(&mut m.snapshot, &event, now as f64, &ctx).is_some();
        }
    }
    if combat {
        tx.prepare_cached("DELETE FROM clan_war_combat WHERE at<?")
            .map_err(sql_err)?
            .execute([now.saturating_sub(DAY)])
            .map_err(sql_err)?;
    }
    let mut stamp = None;
    for (id, m) in memories {
        let Some(m) = m.filter(|m| m.changed) else {
            continue;
        };
        let after = match stamp {
            Some(last) => last,
            None => tx
                .query_row(
                    "SELECT COALESCE(MAX(updatedAt),0) FROM clan_social_memory",
                    [],
                    |r| r.get::<_, i64>(0),
                )
                .map_err(sql_err)?,
        };
        let at = now.max(after.saturating_add(1));
        stamp = Some(at);
        let json = serde_json::to_string(&m.snapshot).map_err(bad_data)?;
        tx.prepare_cached("INSERT INTO clan_social_memory(clanId,snapshotJson,updatedAt) VALUES (?,?,?)
           ON CONFLICT(clanId) DO UPDATE SET snapshotJson=excluded.snapshotJson,updatedAt=excluded.updatedAt")
          .map_err(sql_err)?.execute(params![id,json,at]).map_err(sql_err)?;
    }
    Ok(())
}

impl WorldStore {
    pub(crate) fn commit_bot_reports(
        &mut self,
        rows: &[BotLifeRow],
        grants: &[(i64, Arc<[NewSkillSpec]>)],
        bags: &[bot_storage::Inventory<'_>],
        reports: &[Report],
        market: &crate::persistence::bot_market::Batch,
    ) -> io::Result<Vec<(i64, ItemRecord)>> {
        if reports.is_empty() && market.empty() {
            return self.commit_bot_batch(rows, grants, bags);
        }
        let now = rows
            .first()
            .map_or(0, |r| r.updated_at)
            .max(reports.iter().map(|r| r.at).max().unwrap_or(0));
        self.with_bot_batch(rows, grants, bags, |tx, _| {
            if !reports.is_empty() { persist(tx, reports, now)?; }
            market.persist(tx)
        })
        .map(|(items, ())| items)
    }
}
