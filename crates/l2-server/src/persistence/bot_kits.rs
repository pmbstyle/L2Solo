//! One committed equipment batch, consumed by the next simulation update.
//! The population writer already owns this connection. Read back actual
//! rows there, without deriving an inventory from the requested operations.
use super::*;

pub(super) struct Page {
    revision: (u64, i64),
    kits: HashMap<i64, StoredBotKit>,
}

impl WorldStore {
    fn kit_revision(&self) -> Option<(u64, i64)> {
        // data_version only covers commits through *other* connections.
        // total_changes also catches intervening writes by players here.
        let other = self
            .conn
            .query_row("PRAGMA data_version", [], |r| r.get(0))
            .ok()?;
        Some((self.conn.total_changes(), other))
    }

    pub(crate) fn prefetch_bot_kits(&mut self, ids: impl IntoIterator<Item = i64>) {
        self.prefetched_kits = None;
        let Some(revision) = self.kit_revision() else {
            return;
        };
        let mut kits = HashMap::new();
        // Hard bound even if a future warehouse transfer grows to a clan.
        for id in ids.into_iter().take(8) {
            if let std::collections::hash_map::Entry::Vacant(slot) = kits.entry(id)
                && let Ok(kit) = self.load_bot_kit(id)
            {
                slot.insert(kit);
            }
        }
        if !kits.is_empty() {
            self.prefetched_kits = Some(Page { revision, kits });
        }
    }

    pub(crate) fn take_prefetched_kits(&mut self) -> HashMap<i64, StoredBotKit> {
        self.prefetched_kits
            .take()
            .filter(|page| self.kit_revision() == Some(page.revision))
            .map(|page| page.kits)
            .unwrap_or_default()
    }

    /// An unreadable skill must not turn into a legitimate empty skill
    /// list. The caller retains the old profile and retries the entire read.
    pub(crate) fn load_bot_kit(&self, id: i64) -> io::Result<StoredBotKit> {
        let tx = self.conn.unchecked_transaction().map_err(sql_err)?;
        let items = self.load_items(id)?;
        let skills = tx
            .prepare_cached(Self::CHARACTER_SKILLS)
            .map_err(sql_err)?
            .query_map([id], Self::skill_row)
            .map_err(sql_err)?
            .collect::<rusqlite::Result<Vec<_>>>()
            .map_err(sql_err)?;
        tx.commit().map_err(sql_err)?;
        Ok(StoredBotKit { items, skills })
    }
}
