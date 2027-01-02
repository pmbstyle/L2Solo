//! Autonomous clan titles only fill genuinely blank bot entries. Validate
//! the complete batch before committing any name or recording its event.
use super::*;
use l2_clan_core::lifecycle::{CLAN_PRIV_GIVE_TITLE, CLAN_TITLE_MIN_LEVEL, MAX_CLAN_TITLE_UTF16};
use rusqlite::TransactionBehavior;
use serde_json::{Value, json};
use std::collections::HashSet;

pub(crate) const BATCH: usize = 8;
pub(crate) fn clean(s: &str) -> String {
    s.split_whitespace().collect::<Vec<_>>().join(" ")
}
pub(crate) fn title(s: &str) -> Option<String> {
    let text = clean(s);
    ((2..=MAX_CLAN_TITLE_UTF16).contains(&text.len())
        && text.as_bytes()[0].is_ascii_alphanumeric()
        && text
            .bytes()
            .all(|ch| ch.is_ascii_alphanumeric() || b" '&+.,:!?-".contains(&ch)))
    .then_some(text)
}

impl WorldStore {
    pub(crate) fn title_history(&self, id: i64) -> io::Result<Vec<Value>> {
        let mut q = self
            .conn
            .prepare_cached(
                "SELECT eventType,goalType,plan,reasonCode FROM clan_goal_events
            WHERE clanId=? ORDER BY occurredAt DESC,id DESC LIMIT 5",
            )
            .map_err(sql_err)?;
        q.query_map([id], |r| {
            Ok(
                json!({"event":r.get::<_,String>(0)?,"goal":r.get::<_,String>(1)?,
            "route":r.get::<_,String>(2)?,"reason":r.get::<_,String>(3)?}),
            )
        })
        .map_err(sql_err)?
        .collect::<Result<Vec<_>, _>>()
        .map_err(sql_err)
    }
    pub(crate) fn title_goal(&self, id: i64) -> io::Result<Option<Value>> {
        let raw = strategy::state_json(&self.conn, id)?;
        let state: Value = serde_json::from_str(&raw).map_err(|_| stale())?;
        if state.get("mode").is_some_and(|v| v != "autonomous") {
            return Err(stale());
        }
        let g = &state["goal"];
        Ok(g.is_object().then(||{
            let name=["itemName","npcName","name"].into_iter().find_map(|k|g["target"][k].as_str()).unwrap_or_default();
            json!({"type":g["type"].as_str().unwrap_or_default(),"status":g["status"].as_str().unwrap_or_default(),
                "route":g["plan"]["kind"].as_str().unwrap_or_default(),"target":name})
        }))
    }
    pub(crate) fn apply_bot_titles(
        &mut self,
        who: Owner,
        roster: &[i64],
        assignments: &[(i64, String)],
        now: i64,
    ) -> io::Result<Vec<(i64, String)>> {
        if who.level < CLAN_TITLE_MIN_LEVEL || assignments.is_empty() || assignments.len() > BATCH {
            return Err(stale());
        }
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        who.authorize(&tx, now)?;
        if !strategy::roster_matches(&tx, who.clan, roster)? {
            return Err(stale());
        }
        let raw = strategy::state_json(&tx, who.clan)?;
        let state: Value = serde_json::from_str(&raw).map_err(|_| stale())?;
        if state.get("mode").is_some_and(|v| v != "autonomous") {
            return Err(stale());
        }
        let mut taken = HashSet::new();
        let mut blank = HashSet::new();
        let mut bots = HashSet::new();
        {
            let mut q = tx
                .prepare_cached(
                    "SELECT c.id,c.title,b.characterId FROM characters c
                LEFT JOIN bot_life_state b ON b.characterId=c.id WHERE c.clanId=?",
                )
                .map_err(sql_err)?;
            let mut rows = q.query([who.clan]).map_err(sql_err)?;
            while let Some(r) = rows.next().map_err(sql_err)? {
                let name = clean(&r.get::<_, String>(1).map_err(sql_err)?);
                if name.is_empty() {
                    blank.insert(r.get::<_, i64>(0).map_err(sql_err)?);
                } else {
                    taken.insert(name.to_ascii_lowercase());
                }
                if let Some(id) = r.get::<_, Option<i64>>(2).map_err(sql_err)? {
                    bots.insert(id);
                }
            }
        }
        let mut updates = vec![];
        for (id, text) in assignments {
            let text = title(text).ok_or_else(stale)?;
            if !bots.remove(id) || !taken.insert(text.to_ascii_lowercase()) {
                return Err(stale());
            }
            // An officer can fill a blank while the request is running.
            if blank.remove(id) {
                tx.prepare_cached("UPDATE characters SET title=? WHERE id=? AND clanId=?")
                    .and_then(|mut q| q.execute(params![text, id, who.clan]))
                    .map_err(sql_err)?;
                updates.push((*id, text));
            }
        }
        if !updates.is_empty() {
            let rows = updates
                .iter()
                .map(|(id, t)| json!({"characterId":id,"title":t}))
                .collect::<Vec<_>>();
            tx.prepare_cached(
                "INSERT INTO clan_goal_events(clanId,eventType,reasonCode,payloadJson,occurredAt)
                VALUES(?,'llm_titles_assigned','clan_identity',?,?)",
            )
            .and_then(|mut q| {
                q.execute(params![
                    who.clan,
                    json!({"assignments":rows}).to_string(),
                    now
                ])
            })
            .map_err(sql_err)?;
        }
        tx.commit().map_err(sql_err)?;
        Ok(updates)
    }

    /// Use the ordinary C4 permission and string rules for a player's order.
    /// The target is a simulated member, so it has no TCP session of its own.
    pub(crate) fn give_bot_title(
        &mut self,
        clan: i64,
        officer: i64,
        member: i64,
        text: &str,
    ) -> io::Result<bool> {
        if text.encode_utf16().count() > MAX_CLAN_TITLE_UTF16 {
            return Ok(false);
        }
        self.conn
            .prepare_cached(
                "UPDATE characters SET title=?1 WHERE id=?2 AND clanId=?3
            AND EXISTS(SELECT 1 FROM bot_life_state WHERE characterId=?2)
            AND EXISTS(SELECT 1 FROM clans c JOIN characters a ON a.clanId=c.id
                WHERE c.id=?3 AND c.level>=?4 AND a.id=?5
                AND (c.leaderId=a.id OR a.clanPrivileges & ?6 = ?6))",
            )
            .and_then(|mut q| {
                q.execute(params![
                    text,
                    member,
                    clan,
                    CLAN_TITLE_MIN_LEVEL,
                    officer,
                    CLAN_PRIV_GIVE_TITLE
                ])
            })
            .map(|n| n == 1)
            .map_err(sql_err)
    }
}
