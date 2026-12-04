// Called under the actor's inventory queue. Publish the balances from the
// committed NPC transaction, including when the sale creates an Adena stack.
module.exports = async function commit(actor, requested, validate) {
    const backpack = actor.backpack;
    const lines = requested.map(({ objectId, selfId, amount, price, expectedAmount }) =>
        ({ objectId, selfId, amount, price, expectedAmount }));
    const result = await invoke('Database').sellItemsToNpc(actor.fetchId(), lines, validate);
    for (const sold of result.sold) {
        const item = requested.find(line => line.objectId === sold.objectId).item;
        if (sold.amount) item.setAmount(sold.amount);
        else backpack.items = backpack.items.filter(candidate => candidate !== item);
        backpack.onInventoryChange?.(item.fetchSelfId());
    }
    if (result.adena) {
        const adena = backpack.fetchItems().find(item => item.fetchId() === Number(result.adena.id));
        if (adena) adena.setAmount(Number(result.adena.amount));
        else backpack.insertItem(Number(result.adena.id), 57, { amount: Number(result.adena.amount) });
    }
    backpack.inventoryRevision = Number(backpack.inventoryRevision || 0) + 1;
    invoke('GameServer/Item/Item').bindInventory(backpack);
};
