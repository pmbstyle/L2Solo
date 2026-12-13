'use strict';

const applyExchange = require('../../Inventory/ApplyExchange');

// Read inside the writer queue. No state is published until inventory and event both commit.
module.exports = ({ one, all, write, enqueue, performTransaction, withCharacterFlush,
    withCharacterFlushes, bagRevisionSet, syncInventorySummaryUnsafe }) => ({
    sevenSignsTransaction(characterId, prepare, publish, coldIds) {
        const operation = 'event:seven-signs';
        const commit = () => enqueue(() => {
            const result = performTransaction(() => {
                const row = one('SELECT state FROM seven_signs WHERE id=1');
                const beforeState = row ? row.state : null;
                const plan = prepare(beforeState ? JSON.parse(beforeState) : null);
                if (coldIds) {
                    const Summary = require('../../Bot/Population/InventorySummary');
                    plan.updated = [];
                    for (const id of coldIds) {
                        const bot = one("SELECT * FROM bot_life_state WHERE characterId=? AND phase='cold'", [id]);
                        if (!bot) continue;
                        const bag = Summary.read(bot.inventorySummary);
                        const touched = plan.visit(bot, bag);
                        if (!touched?.size) continue;
                        // The cold bag owns virtual drops. Materialize only the affected stacks,
                        // including zero amounts so the last physical copy is removed.
                        syncInventorySummaryUnsafe(id, bag, touched);
                        for (const selfId of touched) if (!bag[selfId].amount) delete bag[selfId];
                        const saved = Summary.saved(bag);
                        write(`UPDATE bot_life_state SET inventorySummary=?, ${bagRevisionSet('?')},
                            adena=?, simulationRevision=simulationRevision+1 WHERE characterId=?`,
                        [saved, saved, touched.has(57) ? (bag[57]?.amount || 0) : bot.adena, id]);
                        plan.updated.push(one('SELECT * FROM bot_life_state WHERE characterId=?', [id]));
                    }
                }
                const inventory = characterId ? applyExchange({ all, write }, characterId, plan) : null;
                if (plan.transform) {
                    const { objectId, from, to, name, slot } = plan.transform;
                    const row = one('SELECT * FROM items WHERE id=? AND characterId=?', [objectId, characterId]);
                    if (!row || row.selfId !== from || row.amount !== 1 || row.equipped || !plan.usable(row))
                        throw Error('Equipment changed.');
                    write('UPDATE items SET selfId=?, name=?, slot=? WHERE id=? AND characterId=?',
                        [to, name, slot, objectId, characterId]);
                    inventory.transformed = { ...row, selfId: to, name, slot };
                }
                const nextState = JSON.stringify(plan.state);
                if (nextState !== beforeState) {
                    write('INSERT INTO seven_signs(id,state) VALUES (1,?) ON CONFLICT(id) DO UPDATE SET state=excluded.state',
                        [nextState]);
                }
                return { plan, inventory };
            }, operation);
            publish(result.plan, result.inventory);
            return result.plan;
        }, { operation });
        if (coldIds) return withCharacterFlushes(coldIds, commit);
        return characterId ? withCharacterFlush(characterId, commit) : commit();
    }
});
