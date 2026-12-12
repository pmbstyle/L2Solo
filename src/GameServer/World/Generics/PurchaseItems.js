const DataCache = invoke('GameServer/DataCache');
const ServerResponse = invoke('GameServer/Network/Response');
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const Limits = require('../../Inventory/InventoryLimits');

const MAX_INT32 = 0x7fffffff;

function purchaseItems(session, items, purchaseOptions = {}) {
    const actor = session.actor;
    const backpack = actor.backpack;
    if (!Array.isArray(items) || items.length === 0) {
        session.dataSendToMe(ServerResponse.actionFailed());
        return false;
    }
    const stackTotals = new Map();
    let slots = 0;
    for (const item of backpack.fetchItems()) {
        if (item.fetchStackable()) {
            const selfId = Number(item.fetchSelfId());
            stackTotals.set(selfId, (stackTotals.get(selfId) || 0) + Number(item.fetchAmount() || 0));
            slots += 1;
        } else {
            slots += item.fetchAmount();
        }
    }
    // Validate the complete basket before charging. Splitting equipment into
    // physical copies must never turn a client count into unbounded DB work,
    // and cumulative stack counts must remain representable in C4 Int32.
    for (const item of items) {
        const selfId = item?.selfId;
        const template = Number.isSafeInteger(selfId) ? ItemTemplateIndex.find(DataCache.items, selfId) : null;
        if (!template || !Number.isSafeInteger(item.amount) || item.amount < 1 || item.amount > MAX_INT32) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return false;
        }
        if ((template.etc?.stackable ?? template.stackable) === true) {
            const nextAmount = (stackTotals.get(selfId) || 0) + item.amount;
            if (!Number.isSafeInteger(nextAmount) || nextAmount > MAX_INT32) {
                session.dataSendToMe(ServerResponse.actionFailed());
                return false;
            }
            if (!stackTotals.has(selfId)) slots += 1;
            stackTotals.set(selfId, nextAmount);
        } else {
            slots += item.amount;
        }
        if (slots > Limits.forActor(actor)) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return false;
        }
    }
    // 1. Calculate total cost from explicit shop quotes only (never un-shopped defaults)
    let totalCost = 0;
    if (purchaseOptions.free !== true) {
        if (!(purchaseOptions.prices instanceof Map)) {
            session.dataSendToMe(ServerResponse.actionFailed());
            return false;
        }
        for (const item of items) {
            if (!purchaseOptions.prices.has(item.selfId)) {
                session.dataSendToMe(ServerResponse.actionFailed());
                return false;
            }
            const price = purchaseOptions.prices.get(item.selfId);
            if (!Number.isSafeInteger(price) || price < 1 || price > MAX_INT32) {
                session.dataSendToMe(ServerResponse.actionFailed());
                return false;
            }
            const lineCost = price * item.amount;
            if (!Number.isSafeInteger(lineCost) || lineCost > MAX_INT32 || totalCost + lineCost > MAX_INT32) {
                session.dataSendToMe(ServerResponse.actionFailed());
                return false;
            }
            totalCost += lineCost;
        }
    }

    const totalAdena = backpack.fetchTotalAdena();

    if (totalCost > 0 && totalAdena < totalCost) {
        session.dataSendToMe(ServerResponse.speak(actor, { kind: 0, text: `You do not have enough Adena. Required: ${totalCost}, available: ${totalAdena}` }));
        return false;
    }

    // Deduct Adena if needed
    if (totalCost > 0) {
        const adenaItem = backpack.fetchItemFromSelfId(57);
        if (adenaItem) {
            backpack.deleteItem(session, adenaItem.fetchId(), totalCost, () => {
                let timer = 0;
                items.forEach((item) => {
                    setTimeout(() => {
                        this.purchaseItem(session, item.selfId, item.amount);
                    }, timer += 100);
                });
            });
        } else {
            session.dataSendToMe(ServerResponse.speak(actor, { kind: 0, text: "You do not have any Adena." }));
        }
    } else if (purchaseOptions.free === true) {
        // Free / Admin purchase
        let timer = 0;
        items.forEach((item) => {
            setTimeout(() => {
                this.purchaseItem(session, item.selfId, item.amount);
            }, timer += 100);
        });
    } else {
        session.dataSendToMe(ServerResponse.actionFailed());
        return false;
    }
}

module.exports = purchaseItems;
