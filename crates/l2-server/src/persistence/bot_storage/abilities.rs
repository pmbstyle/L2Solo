//! The weapon remains equipped on its original object. A failure after
//! debiting materials also rolls back the life row and castle finances.
use super::*;

pub(crate) struct Installation<'a> {
    pub weapon: i64,
    pub enchant: i16,
    pub crystal: i64,
    pub recipe: &'a str,
    pub smith: u32,
    pub tax: i64,
    pub updates: &'a [CastleFinanceUpdate],
    pub income: &'a [CastleTaxIncomeEntry],
}

impl WorldStore {
    pub(crate) fn install_bot_ability(
        &mut self,
        row: BotLifeRow,
        bag: Inventory<'_>,
        operation: Installation<'_>,
    ) -> io::Result<()> {
        let owner = row.character_id;
        let invalid =
            || io::Error::new(io::ErrorKind::InvalidData, "stale bot weapon ability order");
        if row.level < 40
            || row.adena < 0
            || operation.tax < 0
            || bag.owner != owner
            || !bag.items.is_empty()
            || !bag.souls.is_empty()
            || !bag.objects.is_empty()
            || !bag.recipes.is_empty()
            || !bag.storage.is_empty()
        {
            return Err(invalid());
        }
        self.with_bot_batch(&[row],&[],&[bag],|tx,w|{
            let w=w.ok_or_else(invalid)?;
            let r=w.souls.installs.get(operation.recipe).ok_or_else(invalid)?;
            let result=w.item_wire.get(&r.product).ok_or_else(invalid)?;
            if !w.souls.blacksmiths.contains(&operation.smith) || result.stackable || result.slot==0
                || !soul::active(tx,owner)?
                || soul::held_crystal(tx,w,owner)?!=Some(Debit{object:operation.crystal,id:r.crystal})
                || operation.enchant<0
                || tx.execute("DELETE FROM items WHERE id=?1 AND characterId=?2 AND selfId=?3 AND amount=1 AND equipped=0 AND petData IS NULL",
                    params![operation.crystal,owner,r.crystal]).map_err(sql_err)?!=1{return Err(invalid());}
            tx_consume_item_across_stacks(tx,owner,r.gem,r.units)?;
            if tx.execute("UPDATE items SET selfId=?1,name=?2,slot=?3
                    WHERE characterId=?4 AND id=?5 AND selfId=?6 AND enchant=?7
                    AND equipped=1 AND amount=1 AND petData IS NULL",
                    params![r.product,result.name,result.slot,owner,operation.weapon,r.source,operation.enchant])
                .map_err(sql_err)?!=1{return Err(invalid());}
            for update in operation.updates{tx_save_castle_finance(tx,update)?;}
            for entry in operation.income{tx_record_castle_tax_income(tx,entry)?;}
            Ok(())
        })?;
        Ok(())
    }
}
