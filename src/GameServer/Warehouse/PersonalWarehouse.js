const { canDeposit } = require('./WarehouseItemRules');
const ItemTemplateIndex = require('../Item/ItemTemplateIndex');
const InventoryMutationQueue = require('../Inventory/InventoryMutationQueue');
const NpcObjectIndex = require('../World/NpcObjectIndex');
const Database = invoke('Database');
const DataCache = invoke('GameServer/DataCache');
const Item = invoke('GameServer/Item/Item');
const ItemSlot = invoke('GameServer/Item/ItemSlot');
const World = invoke('GameServer/World/World');
const CharacterWriteQueue = invoke('GameServer/Persistence/CharacterWriteQueue');
const Limits = require('./PersonalWarehouseLimits');
const WithdrawLimits = require('./WarehouseWithdrawLimits');
const EconomyNative = require('../EconomyNative');

const MAX_LINES = 100;
const INTERACTION_RADIUS = 300;

function hasBlockedState(session, actor = session?.actor) {
    if (!session || !actor || session.actor !== actor || session.characterLeaving) return true;
    if (actor.isDead?.() || actor.state?.fetchDead?.()) return true;
    if (session.activeTrade || session.trade || session.botTrade) return true;
    if (Number(actor.fetchPrivateStoreType?.() || 0) !== 0) return true;
    if (session.activeEnchantItem) return true;
    return false;
}

function isWarehouseNpc(session) {
    if (hasBlockedState(session)) return false;
    const active = session.activeNpcTalk;
    const actor = session.actor;
    const npc = NpcObjectIndex.find(World, Number(active?.objectId));
    if (npc?.siegeType === 'service') return npc.fetchSelfId() === Number(active?.selfId) &&
        require('../Siege/CastleNpc').warehouseAccess(session, npc);
    if (!npc || !actor || !/^Warehouse (Keeper|Chief|Freightman)$/i.test(npc.fetchTitle?.() || '')) return false;
    if (Number(npc.fetchSelfId?.()) !== Number(active?.selfId)) return false;
    const dx = Number(actor.fetchLocX?.()) - Number(npc.fetchLocX?.());
    const dy = Number(actor.fetchLocY?.()) - Number(npc.fetchLocY?.());
    return Number.isFinite(dx) && Number.isFinite(dy) && ((dx * dx) + (dy * dy)) <= (INTERACTION_RADIUS * INTERACTION_RADIUS);
}

function templateFor(selfId) {
    return ItemTemplateIndex.find(DataCache.items, selfId);
}

function warehouseItem(row) {
    const template = templateFor(row.selfId);
    if (!template) return null;
    const details = utils.crushOb(template);
    return new Item(Number(row.id), {
        ...details,
        amount: Number(row.amount),
        enchant: Number(row.enchant || 0),
        petData: row.petData,
        equipped: false,
        slot: ItemSlot.canonicalSlot(row.selfId, details.slot)
    });
}

function list(owner) {
    const rows = Limits.isPlayer(owner)
        ? Database.fetchPlayerWarehouseItems(owner.actor.fetchId(), owner.accountId)
        : Database.fetchWarehouseItems(typeof owner === 'object' ? owner.actor.fetchId() : owner);
    return rows
        .then((rows) => rows.map(warehouseItem).filter(Boolean));
}

function assertWindowActive(session, actor, talk, activeWindow) {
    if (hasBlockedState(session, actor) || session.activeNpcTalk !== talk || !isWarehouseNpc(session)) {
        throw Error('warehouse NPC is no longer active');
    }
    if (activeWindow && session.activeWarehouse !== activeWindow) {
        throw Error('warehouse window is no longer active');
    }
}

function rebindBackpack(backpack) {
    if (!backpack) return;
    Item.bindInventory(backpack);
    backpack.inventoryRevision = Number(backpack.inventoryRevision || 0) + 1;
}

async function playerTransfer(session, lines, mode) {
    const actor = session.actor;
    const backpack = actor.backpack;
    const talk = session.activeNpcTalk;
    const activeWindow = session.activeWarehouse;
    await CharacterWriteQueue.flushCharacter(actor.fetchId());
    const isWithdraw = mode === 'withdraw';
    const items = mode === 'deposit' ? backpack.fetchItems().filter(canDeposit) : await list(session);
    assertWindowActive(session, actor, talk, activeWindow);
    if (!validateLines(lines, items, { withdraw: isWithdraw })) {
        throw Error(`invalid warehouse ${mode === 'deposit' ? 'deposit' : 'withdrawal'}`);
    }
    const selected = lines.map(line => {
        const source = items.find(item => Number(item.fetchId()) === Number(line.objectId));
        return { item: source, amount: Number(line.amount) };
    });
    if (isWithdraw) WithdrawLimits.assertActorCapacity(actor, selected);
    const transfers = selected.map(({ item: source, amount }) => ({
        id: Number(source.fetchId()),
        selfId: Number(source.fetchSelfId()),
        amount,
        stackable: source.fetchStackable?.() === true,
        mass: source.fetchMass?.()
    }));
    const results = await Database.transferPlayerWarehouseBatch(actor.fetchId(), session.accountId, transfers, mode, () => {
        assertWindowActive(session, actor, talk, activeWindow);
        if (isWithdraw) WithdrawLimits.assertActorCapacity(actor, selected);
    }, isWithdraw
        ? { maxLoad: () => actor.fetchMaxLoad?.() }
        : { feePerSlot: EconomyNative.WAREHOUSE_DEPOSIT_FEE_PER_SLOT });
    // Publish to the live backpack only after the entire selected batch commits.
    for (const result of results) {
        if (mode === 'deposit') {
            const source = backpack.fetchItems().find(item => Number(item.fetchId()) === result.sourceItemId);
            if (result.inventoryAmount === 0) backpack.items = backpack.items.filter(item => item !== source);
            else if (source) source.setAmount(result.inventoryAmount);
        } else {
            const target = backpack.fetchItems().find(item => Number(item.fetchId()) === result.inventoryId);
            if (target) target.setAmount(result.inventoryAmount);
            else {
                const added = warehouseItem({ ...result, id: result.inventoryId, amount: result.inventoryAmount });
                if (added) backpack.items.push(added);
            }
        }
    }
    for (const deduction of results.feeDeductions || []) {
        const adenaRow = backpack.fetchItems().find(item => Number(item.fetchId()) === deduction.id);
        if (!adenaRow) continue;
        if (deduction.inventoryAmount === 0) backpack.items = backpack.items.filter(item => item !== adenaRow);
        else adenaRow.setAmount(deduction.inventoryAmount);
    }
    if (results.length || results.feeDeductions?.length) rebindBackpack(backpack);
    return list(session);
}

function validateLines(lines, items, { withdraw = false } = {}) {
    const seen = new Set();
    return Array.isArray(lines) && lines.length <= MAX_LINES && lines.every((line) => {
        const id = Number(line?.objectId);
        const amount = Number(line?.amount);
        if (!Number.isSafeInteger(id) || id <= 0
            || !Number.isSafeInteger(amount) || amount <= 0 || amount > WithdrawLimits.MAX_AMOUNT
            || seen.has(id)) {
            return false;
        }
        seen.add(id);
        const item = items.find((candidate) => !candidate.fetchPetLocked?.() && Number(candidate.fetchId()) === id);
        if (!item || amount > Number(item.fetchAmount())) return false;
        if (withdraw && !(item.fetchStackable?.() === true && !item.fetchPetData?.()) && amount !== 1) return false;
        return true;
    });
}

function deposit(session, lines) {
    const expectedActor = session?.actor;
    return InventoryMutationQueue.run(InventoryMutationQueue.target(expectedActor), async () => {
        if (!expectedActor || session?.actor !== expectedActor || session.characterLeaving || !isWarehouseNpc(session)) {
            throw new Error('warehouse NPC is no longer active');
        }
        if (Limits.isPlayer(session)) return playerTransfer(session, lines, 'deposit');
        const actor = expectedActor;
        const backpack = actor.backpack;
        await CharacterWriteQueue.flushCharacter(actor.fetchId());
        const inventory = backpack.fetchItems().filter(canDeposit);
        if (!validateLines(lines, inventory)) throw new Error('invalid warehouse deposit');

        const stored = await list(actor.fetchId());
        let mutated = false;
        try {
            for (const line of lines) {
                const source = inventory.find((item) => Number(item.fetchId()) === Number(line.objectId));
                const amount = Number(line.amount);
                const target = source.fetchStackable?.() && stored.find((item) => (
                    item.fetchStackable?.() && Number(item.fetchSelfId()) === Number(source.fetchSelfId())
                ));

                const transferred = await Database.transferInventoryToWarehouse(actor.fetchId(), {
                    id: source.fetchId(), selfId: source.fetchSelfId(), name: source.fetchName?.(), amount,
                    stackable: source.fetchStackable?.(), petData: source.fetchPetData?.(), enchant: source.fetchEnchantLevel?.()
                });
                if (target) {
                    target.setAmount(transferred.warehouseAmount);
                } else {
                    const added = warehouseItem({
                        id: transferred.warehouseId, selfId: source.fetchSelfId(), amount,
                        petData: source.fetchPetData?.(), enchant: transferred.enchant
                    });
                    if (added) stored.push(added);
                }

                if (transferred.inventoryAmount === 0) {
                    backpack.items = backpack.items.filter((item) => item !== source);
                } else {
                    source.setAmount(transferred.inventoryAmount);
                }
                mutated = true;
            }
        } finally {
            if (mutated) rebindBackpack(backpack);
        }
        return stored;
    });
}

function withdraw(session, lines) {
    const expectedActor = session?.actor;
    return InventoryMutationQueue.run(InventoryMutationQueue.target(expectedActor), async () => {
        if (!expectedActor || session?.actor !== expectedActor || session.characterLeaving || !isWarehouseNpc(session)) {
            throw new Error('warehouse NPC is no longer active');
        }
        if (Limits.isPlayer(session)) return playerTransfer(session, lines, 'withdraw');
        const actor = expectedActor;
        const talk = session.activeNpcTalk;
        const activeWindow = session.activeWarehouse;
        const backpack = actor.backpack;
        await CharacterWriteQueue.flushCharacter(actor.fetchId());
        const stored = await list(actor.fetchId());
        assertWindowActive(session, actor, talk, activeWindow);
        if (!validateLines(lines, stored, { withdraw: true })) throw new Error('invalid warehouse withdrawal');
        if (!lines.length) return stored;

        const selected = lines.map((line) => {
            const source = stored.find((item) => Number(item.fetchId()) === Number(line.objectId));
            return { item: source, amount: Number(line.amount) };
        });
        WithdrawLimits.assertActorCapacity(actor, selected);

        const useAtomicBatch = typeof Database.transferWarehouseBatchToInventory === 'function'
            && Database.transferWarehouseToInventory === Database.nativeTransferWarehouseToInventory;
        if (useAtomicBatch) {
            const transfers = selected.map(({ item: source, amount }) => ({
                id: Number(source.fetchId()),
                selfId: Number(source.fetchSelfId()),
                name: source.fetchName?.(),
                amount,
                stackable: source.fetchStackable?.() === true,
                mass: source.fetchMass?.()
            }));
            const results = await Database.transferWarehouseBatchToInventory(actor.fetchId(), transfers, {
                maxLoad: () => actor.fetchMaxLoad?.(),
                validate: () => {
                    assertWindowActive(session, actor, talk, activeWindow);
                    WithdrawLimits.assertActorCapacity(actor, selected);
                }
            });
            // Publish to the live backpack only after the entire selected batch commits.
            for (const transferred of results) {
                const target = backpack.fetchItems().find((item) => Number(item.fetchId()) === Number(transferred.inventoryId));
                if (target) {
                    target.setAmount(transferred.inventoryAmount);
                } else {
                    const added = warehouseItem({
                        ...transferred,
                        id: transferred.inventoryId,
                        amount: transferred.inventoryAmount
                    });
                    if (added) backpack.items.push(added);
                }
            }
            if (results.length) rebindBackpack(backpack);
            return list(actor.fetchId());
        }

        let mutated = false;
        try {
            for (let index = 0; index < selected.length; index += 1) {
                const { item: source, amount } = selected[index];
                const stackable = source.fetchStackable?.() === true && !source.fetchPetData?.();
                const transferred = await Database.transferWarehouseToInventory(actor.fetchId(), {
                    id: source.fetchId(), selfId: source.fetchSelfId(), name: source.fetchName?.(), amount,
                    stackable
                }, {
                    validate: () => {
                        assertWindowActive(session, actor, talk, activeWindow);
                        WithdrawLimits.assertActorCapacity(actor, selected.slice(index));
                    }
                });
                const target = stackable && (
                    backpack.fetchItems().find((item) => (
                        Number(item.fetchId()) === Number(transferred.inventoryId)
                        && Number(item.fetchSelfId()) === Number(source.fetchSelfId())
                    ))
                    || backpack.fetchItems().find((item) => (
                        item.fetchStackable?.() === true
                        && !item.fetchPetData?.()
                        && Number(item.fetchSelfId()) === Number(source.fetchSelfId())
                        && Number(item.fetchEnchantLevel?.() || 0) === Number(source.fetchEnchantLevel?.() || 0)
                    ))
                );
                if (target) {
                    target.setAmount(transferred.inventoryAmount);
                } else {
                    const added = warehouseItem({
                        id: transferred.inventoryId, selfId: source.fetchSelfId(), amount: transferred.inventoryAmount ?? amount,
                        petData: transferred.petData, enchant: transferred.enchant
                    });
                    if (added) backpack.items.push(added);
                }

                if (transferred.warehouseAmount === 0) {
                    stored.splice(stored.indexOf(source), 1);
                } else {
                    source.setAmount(transferred.warehouseAmount);
                }
                mutated = true;
            }
        } finally {
            if (mutated) rebindBackpack(backpack);
        }
        return stored;
    });
}

module.exports = { isWarehouseNpc, list, deposit, withdraw };
