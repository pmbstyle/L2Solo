//! Shared C4 friendship records. Selection and friendship removal must
//! commit together even if an import or a second connection touches a row.
use super::WorldStore;
use rusqlite::{Result, TransactionBehavior, params};

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Selection {
    Selected,
    Removed,
    NotFriend,
    Full,
}

impl WorldStore {
    pub(crate) fn bot_friends(&self, player: i64) -> Result<Vec<(i64, bool)>> {
        let mut stmt = self.conn.prepare_cached(
            "SELECT f.botId, r.botId IS NOT NULL FROM bot_friendships f
             LEFT JOIN bot_friend_roster r ON r.playerId=f.playerId AND r.botId=f.botId
             WHERE f.playerId=? AND f.status='accepted' ORDER BY r.selectedAt, f.botId",
        )?;
        stmt.query_map([player], |row| Ok((row.get(0)?, row.get(1)?)))?
            .collect()
    }
    pub(crate) fn bot_friend(&self, player: i64, bot: i64) -> Result<bool> {
        self.conn.prepare_cached(
            "SELECT EXISTS(SELECT 1 FROM bot_friendships WHERE playerId=? AND botId=? AND status='accepted')"
        )?.query_row([player,bot],|row|row.get(0))
    }
    pub(crate) fn request_bot_friend(
        &mut self,
        player: i64,
        bot: i64,
        accepted: bool,
        now: i64,
    ) -> Result<bool> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "INSERT INTO bot_friendships(playerId,botId,status,createdAt,updatedAt)
             VALUES (?1,?2,?3,?4,?4)
             ON CONFLICT(playerId,botId) DO UPDATE SET status=excluded.status,updatedAt=excluded.updatedAt
             WHERE bot_friendships.status<>'accepted'",
            params![player,bot,if accepted {"accepted"}else{"declined"},now])?;
        let friend = tx.query_row(
            "SELECT status='accepted' FROM bot_friendships WHERE playerId=? AND botId=?",
            [player, bot],
            |row| row.get(0),
        )?;
        tx.commit()?;
        Ok(friend)
    }
    pub(crate) fn remove_bot_friend(&mut self, player: i64, bot: i64) -> Result<bool> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        tx.execute(
            "DELETE FROM bot_friend_roster WHERE playerId=? AND botId=?",
            [player, bot],
        )?;
        let deleted = tx.execute(
            "DELETE FROM bot_friendships WHERE playerId=? AND botId=?",
            [player, bot],
        )?;
        tx.commit()?;
        Ok(deleted > 0)
    }
    pub(crate) fn toggle_const(&mut self, player: i64, bot: i64, now: i64) -> Result<Selection> {
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        let key = [player, bot];
        if !tx.query_row("SELECT EXISTS(SELECT 1 FROM bot_friendships WHERE playerId=? AND botId=? AND status='accepted')",key,|row|row.get::<_,bool>(0))?{
            return Ok(Selection::NotFriend)
        }
        let result = if tx.execute(
            "DELETE FROM bot_friend_roster WHERE playerId=? AND botId=?",
            key,
        )? == 1
        {
            Selection::Removed
        } else if tx.query_row(
            "SELECT COUNT(*) FROM bot_friend_roster WHERE playerId=?",
            [player],
            |row| row.get::<_, i64>(0),
        )? >= 8
        {
            Selection::Full
        } else {
            tx.execute(
                "INSERT INTO bot_friend_roster(playerId,botId,selectedAt) VALUES(?,?,?)",
                [player, bot, now],
            )?;
            Selection::Selected
        };
        tx.commit()?;
        Ok(result)
    }
}
