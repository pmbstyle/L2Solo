//! Keep the warehouse row until the transaction that credits the bag.
//! Swords can share a template, never an object id. Weapons with enchant,
//! pet data or a non-unit amount are not raw materials.
use super::*;
use l2_items_core::dual_swords::COMBINATIONS;

pub(super) fn eligible(world: Option<&LoadedWorldData>, id: u32) -> bool {
    world
        .and_then(|w| w.item_wire.get(&id))
        .is_some_and(|w| !w.stackable)
        && COMBINATIONS
            .iter()
            .any(|q| q.left_id as u32 == id || q.right_id as u32 == id)
}

pub(super) fn settle(
    tx: &Transaction<'_>,
    world: Option<&LoadedWorldData>,
    batch: &Inventory<'_>,
) -> io::Result<()> {
    let mut del=tx.prepare_cached("DELETE FROM warehouse_items WHERE id=?1 AND characterId=?2 AND selfId=?3 AND enchant=0 AND amount=1 AND petData IS NULL").map_err(sql_err)?;
    for (n, row) in batch.blades.iter().enumerate() {
        let copies = batch.blades[..=n].iter().filter(|s| s.id == row.id).count() as i64;
        if row.object <= 0
            || !eligible(world, row.id)
            || !batch.items.iter().any(|i| {
                i.self_id == row.id && !i.stackable && i.amount >= copies && i.enchant == 0
            })
            || del
                .execute(params![row.object, batch.owner, row.id])
                .map_err(sql_err)?
                != 1
        {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "warehouse sword changed during withdrawal",
            ));
        }
    }
    Ok(())
}
