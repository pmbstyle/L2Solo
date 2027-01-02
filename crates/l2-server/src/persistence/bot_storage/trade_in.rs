//! Commit a worn replacement alongside the crystal balance or second
//! sword debit. The equipped source retains its object ID.
use super::*;

#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct Worn {
    pub object: i64,
    pub item: u32,
    pub slot: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Upgrade {
    pub source: Worn,
    pub legs: Option<Worn>,
    pub shield: Option<i64>,
    pub result: ItemRecord,
}

impl Upgrade {
    #[cfg(feature = "bots")]
    pub(crate) fn project(&self, items: &mut Vec<ItemRecord>) {
        if let Some(it) = items
            .iter_mut()
            .find(|it| it.id == self.source.object && it.self_id == self.source.item)
        {
            it.clone_from(&self.result);
        }
        if let Some(id) = self.shield
            && let Some(it) = items.iter_mut().find(|i| i.id == id)
        {
            it.equipped = false;
            it.slot = 0;
        }
        if let Some(legs) = self.legs {
            items.retain(|it| it.id != legs.object);
        }
    }

    pub(super) fn apply(&self, tx: &Transaction<'_>, owner: i64) -> io::Result<()> {
        let stale = || io::Error::new(io::ErrorKind::InvalidData, "stale equipped upgrade");
        if let Some(legs) = self.legs {
            if tx
                .execute(
                    "DELETE FROM items WHERE characterId=?1 AND id=?2 AND selfId=?3
                AND slot=?4 AND equipped=1 AND amount=1 AND enchant=0 AND petData IS NULL",
                    params![owner, legs.object, legs.item, legs.slot],
                )
                .map_err(sql_err)?
                != 1
            {
                return Err(stale());
            }
        }
        if let Some(id) = self.shield {
            if tx
                .execute(
                    "UPDATE items SET equipped=0,slot=0 WHERE characterId=?1 AND id=?2
                    AND equipped=1 AND slot=8 AND amount=1",
                    params![owner, id],
                )
                .map_err(sql_err)?
                != 1
            {
                return Err(stale());
            }
        }
        let old = self.source;
        let new = &self.result;
        if tx
            .execute(
                "UPDATE items SET selfId=?1,name=?2,slot=?3
            WHERE characterId=?4 AND id=?5 AND selfId=?6 AND slot=?7
            AND equipped=1 AND amount=1 AND enchant=0 AND petData IS NULL
            AND NOT EXISTS (SELECT 1 FROM items other WHERE other.characterId=?4
                AND other.id<>?5 AND other.equipped=1 AND (other.slot=?3
                OR (?3=14 AND other.slot IN (7,8)) OR (?3=15 AND other.slot IN (10,11))))",
                params![
                    new.self_id,
                    new.name,
                    new.slot,
                    owner,
                    old.object,
                    old.item,
                    old.slot
                ],
            )
            .map_err(sql_err)?
            != 1
        {
            return Err(stale());
        }
        Ok(())
    }
}
