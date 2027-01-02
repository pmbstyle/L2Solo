//! The wire layout is shared with PlayerPartyPreset.js. Keep formation and
//! live party numbers out of SQLite. They belong to the current connection.
use super::WorldStore;
use rusqlite::{OptionalExtension, params};

impl WorldStore {
    pub(crate) fn leads_clan(&self, id: i64, clan: i64) -> rusqlite::Result<bool> {
        self.conn
            .prepare_cached(
                "SELECT EXISTS(SELECT 1 FROM clans k JOIN characters c
             ON c.id=k.leaderId AND c.clanId=k.id WHERE k.id=? AND c.id=?)",
            )?
            .query_row([clan, id], |r| r.get(0))
    }

    pub(crate) fn belongs_to_clan(&self, id: i64, clan: i64) -> rusqlite::Result<bool> {
        self.conn
            .prepare_cached("SELECT EXISTS(SELECT 1 FROM characters WHERE id=? AND clanId=?)")?
            .query_row([id, clan], |r| r.get(0))
    }

    pub(crate) fn party_preset(&self, owner: i64) -> rusqlite::Result<Option<String>> {
        self.conn
            .prepare_cached("SELECT rosterJson FROM character_party_presets WHERE characterId=?")?
            .query_row([owner], |row| row.get(0))
            .optional()
    }

    pub(crate) fn save_party_preset(
        &mut self,
        owner: i64,
        data: &str,
        now: i64,
    ) -> rusqlite::Result<()> {
        self.conn
            .prepare_cached(
                "INSERT INTO character_party_presets(characterId,rosterJson,updatedAt)
             VALUES(?,?,?) ON CONFLICT(characterId) DO UPDATE SET
             rosterJson=excluded.rosterJson, updatedAt=excluded.updatedAt",
            )?
            .execute(params![owner, data, now])?;
        Ok(())
    }
}
