const DataCache = invoke('GameServer/DataCache');
const ServerResponse = invoke('GameServer/Network/Response');
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const Limits = require('../../Inventory/InventoryLimits');
const Mutations = require('../../Inventory/InventoryMutationQueue');

const MAX_INT32 = 0x7fffffff;

function validatePurchaseBasket(actor, items, purchaseOptions) {
    const backpack = actor?.backpack;
    if (!actor || !backpack || !Array.isArray(items) || items.length === 0) {
        return { ok: false, kind: 'actionFailed' };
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
    let addedMass = 0;
    for (const item of items) {
        const selfId = item?.selfId;
        const template = Number.isSafeInteger(selfId) ? ItemTemplateIndex.find(DataCache.items, selfId) : null;
        if (!template || !Number.isSafeInteger(item.amount) || item.amount < 1 || item.amount > MAX_INT32) {
            return { ok: false, kind: 'actionFailed' };
        }
        if ((template.etc?.stackable ?? template.stackable) === true) {
            const nextAmount = (stackTotals.get(selfId) || 0) + item.amount;
            if (!Number.isSafeInteger(nextAmount) || nextAmount > MAX_INT32) {
                return { ok: false, kind: 'actionFailed' };
            }
            if (!stackTotals.has(selfId)) slots += 1;
            stackTotals.set(selfId, nextAmount);
        } else {
            slots += item.amount;
        }
        if (slots > Limits.forActor(actor)) {
            return { ok: false, kind: 'actionFailed' };
        }
        const unitMass = Math.max(0, Number(template.template?.mass ?? template.mass ?? 0));
        if (unitMass > 0) {
            const lineMass = unitMass * item.amount;
            if (!Number.isSafeInteger(lineMass) || !Number.isSafeInteger(addedMass + lineMass)) {
                return { ok: false, kind: 'actionFailed' };
            }
            addedMass += lineMass;
        }
    }
    const maxLoad = typeof actor.fetchMaxLoad === 'function' ? Number(actor.fetchMaxLoad() || 0) : 0;
    const currentLoad = typeof backpack.fetchTotalLoad === 'function' ? Number(backpack.fetchTotalLoad() || 0) : null;
    if (purchaseOptions.free !== true && addedMass > 0 && maxLoad > 0
        && currentLoad !== null && Number.isFinite(currentLoad)
        && currentLoad + addedMass > maxLoad) {
        return { ok: false, kind: 'actionFailed' };
    }
    // Calculate total cost from explicit shop quotes only (never un-shopped defaults)
    let totalCost = 0;
    const lineCosts = [];
    if (purchaseOptions.free !== true) {
        if (!(purchaseOptions.prices instanceof Map)) {
            return { ok: false, kind: 'actionFailed' };
        }
        for (const item of items) {
            if (!purchaseOptions.prices.has(item.selfId)) {
                return { ok: false, kind: 'actionFailed' };
            }
            const price = purchaseOptions.prices.get(item.selfId);
            if (!Number.isSafeInteger(price) || price < 1 || price > MAX_INT32) {
                return { ok: false, kind: 'actionFailed' };
            }
            const lineCost = price * item.amount;
            if (!Number.isSafeInteger(lineCost) || lineCost > MAX_INT32 || totalCost + lineCost > MAX_INT32) {
                return { ok: false, kind: 'actionFailed' };
            }
            lineCosts.push(lineCost);
            totalCost += lineCost;
        }
        if (totalCost <= 0) {
            return { ok: false, kind: 'actionFailed' };
        }
    } else {
        for (let i = 0; i < items.length; i++) lineCosts.push(0);
    }

    const totalAdena = backpack.fetchTotalAdena();
    if (totalCost > 0 && totalAdena < totalCost) {
        return { ok: false, kind: 'insufficientAdena', totalCost, totalAdena };
    }
    if (totalCost > 0 && !backpack.fetchItemFromSelfId(57)) {
        return { ok: false, kind: 'noAdena' };
    }

    return { ok: true, totalCost, lineCosts };
}

function isActiveSession(session, actor) {
    return Boolean(session && session.actor === actor && !session.characterLeaving && !session.socket?.destroyed);
}

function rejectPurchase(session, actor, check) {
    if (!isActiveSession(session, actor)) return false;
    if (check.kind === 'insufficientAdena') {
        session.dataSendToMe?.(ServerResponse.speak(actor, {
            kind: 0,
            text: `You do not have enough Adena. Required: ${check.totalCost}, available: ${check.totalAdena}`
        }));
    } else if (check.kind === 'noAdena') {
        session.dataSendToMe?.(ServerResponse.speak(actor, { kind: 0, text: 'You do not have any Adena.' }));
    } else {
        session.dataSendToMe?.(ServerResponse.actionFailed());
    }
    return false;
}

function purchaseItems(session, items, purchaseOptions = {}) {
    const actor = session?.actor;
    const backpack = actor?.backpack;
    const free = purchaseOptions?.free === true;
    const prices = purchaseOptions?.prices instanceof Map ? new Map(purchaseOptions.prices) : null;
    const basket = Array.isArray(items)
        ? items.map((item) => ({ selfId: item?.selfId, amount: item?.amount }))
        : null;
    const validate = typeof purchaseOptions?.validate === 'function' ? purchaseOptions.validate : null;
    const frozenOptions = { free, prices };

    if (validate && !validate()) {
        return rejectPurchase(session, actor, { kind: 'actionFailed' });
    }
    const initial = validatePurchaseBasket(actor, basket, frozenOptions);
    if (!initial.ok) {
        return rejectPurchase(session, actor, initial);
    }

    const world = this;
    return Mutations.run(backpack, async () => {
        if (!isActiveSession(session, actor) || (validate && !validate())) {
            return rejectPurchase(session, actor, { kind: 'actionFailed' });
        }
        const check = validatePurchaseBasket(actor, basket, frozenOptions);
        if (!check.ok) {
            return rejectPurchase(session, actor, check);
        }

        if (check.totalCost > 0) {
            const adenaItem = backpack.fetchItemFromSelfId(57);
            if (!adenaItem) {
                return rejectPurchase(session, actor, { kind: 'noAdena' });
            }
            let paid = false;
            backpack.deleteItem(session, adenaItem.fetchId(), check.totalCost, () => {
                paid = true;
            });
            if (!paid) {
                return rejectPurchase(session, actor, { kind: 'actionFailed' });
            }
        } else if (!free) {
            return rejectPurchase(session, actor, { kind: 'actionFailed' });
        }

        // Deliver every purchased item immediately to the paying actor under the
        // character's inventory queue so actor switches or back-to-back packets
        // cannot redirect deliveries or bypass slot/stack bounds. If any line
        // fails to persist, stop and refund the undelivered portion of the charge.
        let deliveredCost = 0;
        for (let i = 0; i < basket.length; i++) {
            const item = basket[i];
            let result;
            let deliveryError = null;
            try {
                result = await world.purchaseItem(session, item.selfId, item.amount, undefined, undefined, actor);
            } catch (err) {
                deliveryError = err;
            }
            if (deliveryError || result === false) {
                if (deliveryError) {
                    utils.infoWarn('GameServer', 'Purchase failed actor=%s item=%s error=%s',
                        actor.fetchId?.(), item.selfId, deliveryError?.message || String(deliveryError));
                }
                const refund = check.totalCost - deliveredCost;
                if (refund > 0) {
                    try {
                        const refunded = await world.purchaseItem(session, 57, refund, undefined, undefined, actor);
                        if (refunded === false) {
                            utils.infoWarn('GameServer', 'Purchase refund failed actor=%s refund=%s error=%s',
                                actor.fetchId?.(), refund, 'item award returned false');
                        }
                    } catch (refundErr) {
                        utils.infoWarn('GameServer', 'Purchase refund failed actor=%s refund=%s error=%s',
                            actor.fetchId?.(), refund, refundErr?.message || String(refundErr));
                    }
                }
                if (isActiveSession(session, actor)) {
                    session.dataSendToMe?.(ServerResponse.actionFailed());
                }
                return false;
            }
            deliveredCost += check.lineCosts[i];
        }
        return true;
    }).catch((err) => {
        utils.infoWarn('GameServer', 'Purchase failed actor=%s error=%s',
            actor.fetchId?.(), err?.message || String(err));
        if (isActiveSession(session, actor)) {
            session.dataSendToMe?.(ServerResponse.actionFailed());
        }
        return false;
    });
}

module.exports = purchaseItems;
