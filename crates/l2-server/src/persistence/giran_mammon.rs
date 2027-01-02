//! The permanent Giran service is separate from the Seven Signs forge.
//! Preserve the object, enchantment and paperdoll slot. Check the original
//! owner, template, quantity and equipment state again inside the transaction.
use super::*;
use std::sync::LazyLock;

#[derive(serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Recipe {
    source_id: u32,
    pub product_id: u32,
    #[cfg_attr(not(feature = "bots"), allow(dead_code))]
    pub style: Option<String>,
}

#[derive(serde::Deserialize)]
struct File {
    recipes: Vec<Recipe>,
}

static TABLE: LazyLock<std::collections::HashMap<u32, Vec<Recipe>>> = LazyLock::new(|| {
    let file: File = serde_json::from_str(include_str!("../../../../data/Items/c4_unseal.json"))
        .expect("invalid C4 unseal catalog");
    let mut groups = std::collections::HashMap::<u32, Vec<Recipe>>::new();
    for recipe in file.recipes {
        groups.entry(recipe.source_id).or_default().push(recipe);
    }
    groups
});

pub(crate) fn options(item: u32) -> &'static [Recipe] {
    TABLE.get(&item).map(Vec::as_slice).unwrap_or_default()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct Exchange {
    source: u32,
    result: ItemRecord,
}

impl Exchange {
    pub(crate) fn prepare(w: &LoadedWorldData, from: &ItemRecord, to: u32) -> Option<Self> {
        if from.id <= 0
            || from.amount != 1
            || from.enchant < 0
            || !options(from.self_id).iter().any(|r| r.product_id == to)
        {
            return None;
        }
        let a = w.item_wire.get(&from.self_id)?;
        let b = w.item_wire.get(&to)?;
        if a.stackable
            || b.stackable
            || a.slot != b.slot
            || from.class1 != a.class1
            || from.class2 != a.class2
        {
            return None;
        }
        Some(Self {
            source: from.self_id,
            result: ItemRecord {
                self_id: to,
                name: b.name.clone(),
                class1: b.class1,
                class2: b.class2,
                ..from.clone()
            },
        })
    }

    #[cfg(feature = "bots")]
    pub(crate) fn project(&self, items: &mut [ItemRecord]) {
        if let Some(i) = items.iter_mut().find(|r| {
            r.id == self.result.id
                && r.self_id == self.source
                && r.enchant == self.result.enchant
                && r.equipped == self.result.equipped
                && r.amount == 1
        }) {
            i.clone_from(&self.result);
        }
    }

    pub(super) fn apply(&self, tx: &Transaction<'_>, owner: i64) -> io::Result<()> {
        let r = &self.result;
        let n=tx.execute(
            "UPDATE items SET selfId=?1,name=?2 WHERE id=?3 AND characterId=?4 AND selfId=?5
             AND amount=1 AND enchant=?6 AND equipped=?7 AND (equipped=0 OR slot=?8) AND petData IS NULL",
            params![r.self_id,r.name,r.id,owner,self.source,r.enchant,r.equipped,r.slot],
        ).map_err(sql_err)?;
        if n != 1 {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "stale sealed item",
            ));
        }
        Ok(())
    }
}
impl WorldStore {
    /// A player has to unequip first. Bot checkpoint exchanges can preserve
    /// a worn item only when both templates use the very same slot.
    pub(crate) fn unseal_in_giran(&mut self, owner: i64, exchange: Exchange) -> io::Result<()> {
        if exchange.result.equipped {
            return Err(io::Error::new(io::ErrorKind::InvalidInput, "item equipped"));
        }
        let tx = self
            .conn
            .transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)
            .map_err(sql_err)?;
        flush_pending_chars_in_tx(&tx, &self.pending, &[owner])?;
        tx_require_character(&tx, owner)?;
        exchange.apply(&tx, owner)?;
        tx.commit().map_err(sql_err)?;
        self.pending.remove(&owner);
        Ok(())
    }
}
