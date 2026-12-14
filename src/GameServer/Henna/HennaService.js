const Database = invoke('Database');
const ServerResponse = invoke('GameServer/Network/Response');
const SystemMessage = invoke('GameServer/Network/Response/SystemMessage');
const DataCache = invoke('GameServer/DataCache');
const World = invoke('GameServer/World/World');
const InventoryMutationQueue = require('../Inventory/InventoryMutationQueue');
const InventoryLimits = require('../Inventory/InventoryLimits');
const NpcObjectIndex = require('../World/NpcObjectIndex');
const CharacterWriteQueue = invoke('GameServer/Persistence/CharacterWriteQueue');

const HennaRules = require('./HennaRules');
const Symbols = HennaRules.serviceView();
const { availableForClass, slotsForClass, cancelFee: cancelFeeFor, totals } = HennaRules;
const STAT_KEYS = ['STR', 'DEX', 'CON', 'INT', 'WIT', 'MEN'];
const SLOT_COUNT = 3;
const SYMBOL_MAKER_RADIUS = 300;
const MAX_INT32 = 0x7fffffff;

const SYSTEM_SYMBOL_ADDED = 877;
const SYSTEM_CANT_DRAW_SYMBOL = 899;
const SYSTEM_EARNED_S2_S1 = 53;

function backpackItems(backpack) {
    if (typeof backpack?.fetchItems === 'function') return backpack.fetchItems();
    return Array.isArray(backpack?.items) ? backpack.items : [];
}

function itemSelfId(entry) {
    return Number(typeof entry?.fetchSelfId === 'function' ? entry.fetchSelfId() : entry?.selfId);
}

function itemAmount(entry) {
    return Number(typeof entry?.fetchAmount === 'function' ? entry.fetchAmount() : entry?.amount);
}

function itemObjectId(entry) {
    return Number(typeof entry?.fetchId === 'function' ? entry.fetchId() : (entry?.objectId ?? entry?.id));
}

function itemEquipped(entry) {
    return Boolean(typeof entry?.fetchEquipped === 'function' ? entry.fetchEquipped() : entry?.equipped);
}

function itemPetLocked(entry) {
    return Boolean(typeof entry?.fetchPetLocked === 'function' ? entry.fetchPetLocked() : entry?.petLocked);
}

function stackPlan(backpack, selfId, required) {
    if (required <= 0) return [];
    const target = Number(selfId);
    const plan = [];
    const seenIds = new Set();
    let remaining = required;
    for (const entry of backpackItems(backpack)) {
        const amount = itemAmount(entry);
        const id = itemObjectId(entry);
        if (itemSelfId(entry) !== target
            || itemEquipped(entry)
            || itemPetLocked(entry)
            || !Number.isSafeInteger(amount)
            || amount <= 0
            || !Number.isSafeInteger(id)
            || id < 1
            || seenIds.has(id)) {
            continue;
        }
        seenIds.add(id);
        const take = Math.min(remaining, amount);
        plan.push({ id, selfId: target, amount: take });
        remaining -= take;
        if (remaining === 0) return plan;
    }
    return null;
}

function canConsumeAllSteps(backpack, steps) {
    const byId = new Map();
    for (const entry of backpackItems(backpack)) {
        const id = itemObjectId(entry);
        if (Number.isSafeInteger(id) && id > 0 && !byId.has(id)) byId.set(id, entry);
    }
    const neededById = new Map();
    for (const step of steps) {
        if (!Number.isSafeInteger(step.id) || step.id < 1
            || !Number.isSafeInteger(step.amount) || step.amount < 1) {
            return false;
        }
        const entry = byId.get(step.id);
        if (!entry || itemSelfId(entry) !== step.selfId || itemEquipped(entry) || itemPetLocked(entry)) {
            return false;
        }
        const available = itemAmount(entry);
        const nextNeeded = (neededById.get(step.id) || 0) + step.amount;
        if (!Number.isSafeInteger(available) || !Number.isSafeInteger(nextNeeded) || nextNeeded > available) {
            return false;
        }
        neededById.set(step.id, nextNeeded);
    }
    return true;
}

function isNearbySymbolMaker(session, actor = session?.actor) {
    if (!session || !actor || session.actor !== actor || session.characterLeaving) return false;
    const talk = session.activeNpcTalk;
    if (!talk) return false;
    const npc = NpcObjectIndex.find(World, Number(talk.objectId));
    if (!npc || Number(npc.fetchSelfId?.()) !== Number(talk.selfId) || npc.isDead?.()) return false;
    const kind = npc.fetchKind?.() || '';
    const title = npc.fetchTitle?.() || '';
    if (kind !== 'SymbolMaker' && !/^Symbol Maker$/i.test(title)) return false;
    const dx = Number(actor.fetchLocX?.()) - Number(npc.fetchLocX?.());
    const dy = Number(actor.fetchLocY?.()) - Number(npc.fetchLocY?.());
    const dz = Math.abs(Number(actor.fetchLocZ?.() ?? 0) - Number(npc.fetchLocZ?.() ?? 0));
    return Number.isFinite(dx) && Number.isFinite(dy) && Number.isFinite(dz)
        && ((dx * dx) + (dy * dy)) <= (SYMBOL_MAKER_RADIUS * SYMBOL_MAKER_RADIUS)
        && dz <= SYMBOL_MAKER_RADIUS;
}

function isBlockedState(session, actor, { checkQueue = true } = {}) {
    if (!session || !actor || !actor.backpack || session.actor !== actor || session.characterLeaving) return true;
    if (checkQueue && InventoryMutationQueue.hasPending(actor)) return true;
    if (actor.isDead?.() || actor.state?.fetchDead?.()) return true;
    if (session.activeTrade || session.trade || session.botTrade) return true;
    if (Number(actor.fetchPrivateStoreType?.() || 0) !== 0) return true;
    if (session.activeEnchantItem) return true;
    if (actor.state?.fetchCombats?.() || actor.state?.fetchHits?.() || actor.state?.fetchCasts?.()) return true;
    return false;
}

function hasRefundCapacity(actor, backpack, dyeSelfId, refund) {
    if (refund <= 0) return true;
    if (!Number.isSafeInteger(refund) || refund > MAX_INT32) return false;
    const list = backpackItems(backpack);
    const existingStack = list.find((entry) => itemSelfId(entry) === Number(dyeSelfId) && itemAmount(entry) > 0);
    if (existingStack) {
        const nextAmount = itemAmount(existingStack) + refund;
        if (!Number.isSafeInteger(nextAmount) || nextAmount > MAX_INT32) return false;
    } else if (list.length >= InventoryLimits.forActor(actor)) {
        return false;
    }
    if (typeof actor.fetchMaxLoad === 'function' && typeof backpack.fetchTotalLoad === 'function') {
        const maxLoad = Number(actor.fetchMaxLoad() || 0);
        const currentLoad = Number(backpack.fetchTotalLoad() || 0);
        if (maxLoad > 0) {
            let weight = 0;
            DataCache.fetchItemFromSelfId(dyeSelfId, (tpl) => {
                weight = Number(tpl?.template?.mass ?? tpl?.mass ?? 0);
            });
            if (weight > 0) {
                const addedLoad = weight * refund;
                if (!Number.isSafeInteger(addedLoad)
                    || !Number.isSafeInteger(currentLoad + addedLoad)
                    || currentLoad + addedLoad > maxLoad) {
                    return false;
                }
            }
        }
    }
    return true;
}

function consumeSteps(backpack, session, steps, onComplete) {
    let index = 0;
    let completed = false;
    const next = () => {
        if (index >= steps.length) {
            completed = true;
            onComplete();
            return;
        }
        const step = steps[index++];
        const ok = backpack.deleteItem(session, step.id, step.amount, next);
        if (ok === false) return;
    };
    next();
    return completed;
}

function fetchSlots(session) {
    if (!Array.isArray(session.hennas)) session.hennas = [null, null, null];
    return session.hennas;
}

function symbolOf(session, slot) {
    const symbolId = fetchSlots(session)[slot - 1];
    return symbolId ? Symbols.symbolStrict(symbolId) : null;
}

function availableFor(session) {
    return availableForClass(session.actor.fetchClassId?.());
}

function fetchDye(session, dyeSelfId) {
    return session.actor.backpack.fetchItemFromSelfId(dyeSelfId) || null;
}

function availableSlots(session) {
    // C4: 0 slots for base class, 2 slots after 1st transfer, 3 slots after 2nd/3rd transfer.
    return slotsForClass(session.actor.fetchClassId?.());
}

function refreshHennaStats(session) {
    const bonuses = totals(fetchSlots(session));
    session.actor.hennaStats = bonuses;
    invoke(path.actor).calculateStats(session, session.actor);
    return bonuses;
}

// Restore persists on the character table, so a missing session row simply means
// the character never drew a tattoo.
function restore(session, { recalculateStats = true } = {}) {
    const actor = session.actor;
    return Database.fetchCharacterHennas(actor.fetchId()).then((rows) => {
        if (session.actor !== actor || session.characterLeaving || session.socket?.destroyed) return;
        const slots = [null, null, null];
        rows.forEach((row) => {
            const slot = Number(row.slot);
            const symbol = Symbols.symbolStrict(Number(row.symbolId));
            if (symbol && slot >= 1 && slot <= SLOT_COUNT) slots[slot - 1] = symbol.id;
        });
        session.hennas = slots;
        // World entry restores effects before calculating the final caps and
        // clamping saved vitals. A henna-only calculation would lose HP/MP
        // supplied by those effects, or replace saved CP with a full bar.
        if (recalculateStats) refreshHennaStats(session);
        else actor.hennaStats = totals(slots);
        session.dataSendToMe(ServerResponse.hennaInfo(session));
        return slots;
    });
}

function sendHennaList(session) {
    const hennas = availableFor(session).map((symbol) => ({
        symbolId: symbol.id,
        dyeSelfId: symbol.dyeSelfId,
        dyeAmount: symbol.dyeAmount,
        price: symbol.price,
        // The reference client only shows symbols whose dye the player is carrying.
        owned: !!fetchDye(session, symbol.dyeSelfId)
    }));
    session.dataSendToMe(ServerResponse.hennaEquipList(session.actor.backpack.fetchTotalAdena(), hennas));
}

function sendHennaItemInfo(session, symbolId) {
    const symbol = Symbols.symbolStrict(Number(symbolId));
    if (!symbol) return;
    session.dataSendToMe(ServerResponse.hennaItemInfo(session.actor, symbol, session.actor.backpack.fetchTotalAdena()));
}

function canDraw(session, symbol) {
    const actor = session?.actor;
    const backpack = actor?.backpack;
    if (!symbol || !actor || !backpack) return 'forbidden';
    if (isBlockedState(session, actor) || !isNearbySymbolMaker(session, actor)) return 'forbidden';
    if (!Symbols.hasSymbolForClass(actor.fetchClassId?.(), symbol.id)) return 'forbidden';
    if (!stackPlan(backpack, symbol.dyeSelfId, symbol.dyeAmount)) return 'missing-dye';
    if (backpack.fetchTotalAdena() < symbol.price || !stackPlan(backpack, 57, symbol.price)) return 'missing-adena';
    if (fetchSlots(session).filter(Boolean).length >= availableSlots(session)) return 'no-slot';
    return null;
}

function drawSymbol(session, symbolId) {
    const actor = session?.actor;
    const symbol = Symbols.symbolStrict(Number(symbolId));
    const reason = canDraw(session, symbol);
    if (reason) {
        if (session && !session.characterLeaving) {
            session.dataSendToMe?.(SystemMessage(SYSTEM_CANT_DRAW_SYMBOL));
        }
        return false;
    }

    const backpack = actor.backpack;
    let drew = false;
    InventoryMutationQueue.run(InventoryMutationQueue.target(actor), () => {
        const failDraw = () => {
            if (session.actor === actor && !session.characterLeaving) {
                session.dataSendToMe?.(SystemMessage(SYSTEM_CANT_DRAW_SYMBOL));
            }
        };
        if (isBlockedState(session, actor, { checkQueue: false })
            || !isNearbySymbolMaker(session, actor)
            || !Symbols.hasSymbolForClass(actor.fetchClassId?.(), symbol.id)) {
            failDraw();
            return;
        }
        const slots = fetchSlots(session);
        const emptySlot = slots.findIndex((slotSymbolId) => !slotSymbolId);
        const dyePlan = stackPlan(backpack, symbol.dyeSelfId, symbol.dyeAmount);
        const adenaPlan = backpack.fetchTotalAdena() >= symbol.price
            ? stackPlan(backpack, 57, symbol.price)
            : null;
        if (emptySlot < 0 || slots.filter(Boolean).length >= availableSlots(session) || !dyePlan || !adenaPlan) {
            failDraw();
            return;
        }
        const steps = [...adenaPlan, ...dyePlan];
        if (!canConsumeAllSteps(backpack, steps)) {
            failDraw();
            return;
        }
        let persistence = Promise.resolve();
        drew = consumeSteps(backpack, session, steps, () => {
            session.hennas[emptySlot] = symbol.id;
            refreshHennaStats(session);
            const characterId = actor.fetchId();
            persistence = Database.setCharacterHenna(characterId, emptySlot + 1, symbol.id)
                .catch((error) => utils.infoWarn('Henna', 'failed to store symbol %s: %s', symbol.id, error.message));
            if (session.actor === actor && !session.characterLeaving) {
                session.dataSendToMe?.(ServerResponse.hennaInfo(session));
                session.dataSendToMe?.(ServerResponse.userInfo(actor));
                session.dataSendToMe?.(SystemMessage(SYSTEM_SYMBOL_ADDED));
            }
        });
        if (!drew) {
            failDraw();
            return;
        }
        return persistence;
    });
    return drew;
}

function fetchRemoveList(session) {
    const hennas = [];
    const symbolName = (symbol) => symbol.name;
    for (let slot = 1; slot <= SLOT_COUNT; slot++) {
        const symbol = symbolOf(session, slot);
        if (symbol) hennas.push({ slot, symbolId: symbol.id, name: symbolName(symbol) });
    }
    return hennas;
}

function snapshotSteps(backpack, steps) {
    const byId = new Map();
    for (const entry of backpackItems(backpack)) {
        const id = itemObjectId(entry);
        if (Number.isSafeInteger(id) && id > 0 && !byId.has(id)) byId.set(id, entry);
    }
    return steps.map((step) => ({
        id: step.id,
        selfId: step.selfId,
        amount: step.amount,
        previousAmount: itemAmount(byId.get(step.id))
    }));
}

async function restoreAdena(session, actor, backpack, snapshots) {
    const canPersist = session?.persistenceMode !== 'ephemeral'
        && (typeof Database.isReady !== 'function' || Database.isReady());
    if (canPersist && typeof CharacterWriteQueue?.flushCharacter === 'function') {
        await CharacterWriteQueue.flushCharacter(actor.fetchId())
            .catch((error) => utils.infoWarn('Henna', 'failed to flush writes before adena restore: %s', error.message));
    }
    for (const snap of snapshots) {
        const list = backpackItems(backpack);
        const existing = list.find((entry) => itemObjectId(entry) === snap.id);
        if (existing) {
            if (canPersist) {
                await Database.updateItemAmount(actor.fetchId(), snap.id, snap.previousAmount)
                    .catch((error) => utils.infoWarn('Henna', 'failed to restore adena stack %s: %s', snap.id, error.message));
            }
            if (typeof backpack.updateAmount === 'function') backpack.updateAmount(snap.id, snap.previousAmount);
            else if (typeof existing.setAmount === 'function') existing.setAmount(snap.previousAmount);
            else existing.amount = snap.previousAmount;
        } else {
            let restored = false;
            if (canPersist && typeof Database.setItemInstances === 'function') {
                try {
                    const rows = await Database.setItemInstances(actor.fetchId(), {
                        selfId: 57, name: 'Adena', amount: snap.amount, enchant: 0, equipped: false, slot: 0
                    });
                    for (const row of rows || []) {
                        if (typeof backpack.insertItem === 'function') {
                            backpack.insertItem(Number(row.insertId), 57, { amount: row.amount, enchant: 0 });
                        } else if (Array.isArray(backpack.items)) {
                            backpack.items.push({ selfId: 57, amount: row.amount, objectId: Number(row.insertId) });
                        }
                    }
                    restored = true;
                } catch (error) {
                    utils.infoWarn('Henna', 'failed to reinsert adena %s: %s', snap.amount, error.message);
                }
            }
            if (!restored && Array.isArray(backpack.items)) {
                backpack.items.push({ selfId: 57, amount: snap.amount, objectId: snap.id });
            }
        }
    }
    if (session.actor === actor && !session.characterLeaving && !session.socket?.destroyed) {
        session.dataSendToMe?.(ServerResponse.userInfo(actor));
        const liveItems = backpackItems(backpack);
        if (typeof backpack.updateAmount === 'function' && liveItems.every((entry) => typeof entry?.fetchId === 'function')) {
            session.dataSendToMe?.(ServerResponse.itemsList(liveItems));
        }
    }
}

function removeSymbol(session, slot, options = {}) {
    const actor = session?.actor;
    const backpack = actor?.backpack;
    const slotNumber = Number(slot);
    if (!Number.isInteger(slotNumber) || slotNumber < 1 || slotNumber > SLOT_COUNT) return false;
    if (isBlockedState(session, actor) || !isNearbySymbolMaker(session, actor)) {
        if (session && !session.characterLeaving) {
            session.dataSendToMe?.(ServerResponse.actionFailed());
        }
        return false;
    }
    const symbol = symbolOf(session, slotNumber);
    if (!symbol) return false;

    const refund = Math.floor(symbol.dyeAmount / 2);
    const cancelFee = cancelFeeFor(symbol);
    if (!hasRefundCapacity(actor, backpack, symbol.dyeSelfId, refund)
        || (cancelFee > 0 && (backpack.fetchTotalAdena() < cancelFee || !stackPlan(backpack, 57, cancelFee)))) {
        session.dataSendToMe?.(ServerResponse.actionFailed());
        return false;
    }

    let accepted = false;
    InventoryMutationQueue.run(InventoryMutationQueue.target(actor), async () => {
        const sendFailed = () => {
            if (session.actor === actor && !session.characterLeaving) {
                session.dataSendToMe?.(ServerResponse.actionFailed());
            }
        };
        if (isBlockedState(session, actor, { checkQueue: false }) || !isNearbySymbolMaker(session, actor)) {
            sendFailed();
            return;
        }
        const current = symbolOf(session, slotNumber);
        if (!current) return;
        const currentRefund = Math.floor(current.dyeAmount / 2);
        const currentCancelFee = cancelFeeFor(current);
        const adenaPlan = currentCancelFee > 0
            ? (backpack.fetchTotalAdena() >= currentCancelFee ? stackPlan(backpack, 57, currentCancelFee) : null)
            : [];
        if (!hasRefundCapacity(actor, backpack, current.dyeSelfId, currentRefund)
            || !adenaPlan
            || (adenaPlan.length > 0 && !canConsumeAllSteps(backpack, adenaPlan))) {
            sendFailed();
            return;
        }
        const adenaSnapshots = adenaPlan.length > 0 ? snapshotSteps(backpack, adenaPlan) : [];
        if (adenaPlan.length > 0) {
            const consumed = consumeSteps(backpack, session, adenaPlan, () => {});
            if (!consumed) {
                sendFailed();
                return;
            }
        }
        accepted = true;

        let refundResult;
        try {
            refundResult = currentRefund > 0
                ? await World.purchaseItem(session, current.dyeSelfId, currentRefund, {}, undefined, actor)
                : true;
        } catch (error) {
            utils.infoWarn('Henna', 'failed to refund dye %s: %s', current.dyeSelfId, error.message);
            refundResult = false;
        }
        if (refundResult === false) {
            if (adenaSnapshots.length > 0) {
                await restoreAdena(session, actor, backpack, adenaSnapshots);
            }
            sendFailed();
            return;
        }

        const characterId = actor.fetchId();
        if (session.actor === actor && symbolOf(session, slotNumber)?.id === current.id) {
            session.hennas[slotNumber - 1] = null;
            refreshHennaStats(session);
        }
        await Database.deleteCharacterHenna(characterId, slotNumber)
            .catch((error) => utils.infoWarn('Henna', 'failed to remove symbol from slot %s: %s', slotNumber, error.message));

        if (session.actor === actor && !session.characterLeaving && !session.socket?.destroyed) {
            if (currentRefund > 0) {
                DataCache.fetchItemFromSelfId(current.dyeSelfId, (item) => {
                    if (session.actor === actor && !session.characterLeaving && !session.socket?.destroyed) {
                        session.dataSendToMe?.(SystemMessage(SYSTEM_EARNED_S2_S1, item.template.name, currentRefund));
                    }
                });
            }
            session.dataSendToMe?.(ServerResponse.hennaInfo(session));
            session.dataSendToMe?.(ServerResponse.userInfo(actor));
            if (typeof options?.onComplete === 'function') {
                options.onComplete(session);
            }
        }
    });
    return accepted;
}

const HennaService = {
    SLOT_COUNT,
    STAT_KEYS,
    symbol: Symbols.symbol,
    isTattooDye: Symbols.isTattooDye,
    isNearbySymbolMaker,
    restore,
    sendHennaList,
    sendHennaItemInfo,
    drawSymbol,
    fetchRemoveList,
    removeSymbol,
    refreshHennaStats,
    availableSlots, availableForClass, slotsForClass, totals
};

module.exports = HennaService;
