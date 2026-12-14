const { canDeposit } = require('./WarehouseItemRules');
const ItemTemplateIndex = require('../Item/ItemTemplateIndex');
const InventoryMutationQueue = require('../Inventory/InventoryMutationQueue');
const Database = invoke('Database');
const DataCache = invoke('GameServer/DataCache');
const Item = invoke('GameServer/Item/Item');
const ItemSlot = invoke('GameServer/Item/ItemSlot');
const PersonalWarehouse = invoke('GameServer/Warehouse/PersonalWarehouse');
const ClanService = invoke('GameServer/Clan/ClanService');
const ClanRules = invoke('GameServer/Clan/ClanRules');
const CharacterWriteQueue = invoke('GameServer/Persistence/CharacterWriteQueue');
const WithdrawLimits = require('./WarehouseWithdrawLimits');
const EconomyNative = require('../EconomyNative');

const MAX_LINES = 100;
let transferSequence = 0;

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

function clanFor(session) {
    const actor = session?.actor;
    const clan = ClanService.clanForActor(actor);
    if (!actor || !clan || Number(clan.level) < 1) throw new Error('a level 1 clan is required');
    return clan;
}

function assertActive(session, mode) {
    const actor = session?.actor;
    if (!actor || session.characterLeaving
        || actor.isDead?.() || actor.state?.fetchDead?.()
        || session.activeTrade || session.trade || session.botTrade
        || Number(actor.fetchPrivateStoreType?.() || 0) !== 0
        || session.activeEnchantItem
        || !PersonalWarehouse.isWarehouseNpc(session)) {
        throw new Error('warehouse NPC is no longer active');
    }
    const clan = clanFor(session);
    if (session.activeWarehouse?.type !== 'clan'
        || Number(session.activeWarehouse?.clanId) !== Number(clan.id)
        || session.activeWarehouse?.mode !== mode) {
        throw new Error('clan warehouse window is no longer active');
    }
    return clan;
}

function canView(session, clan = clanFor(session)) {
    return ClanRules.hasPrivilege(session.actor, ClanRules.CP_CL_VIEW_WAREHOUSE)
        && Number(session.actor.fetchClanId()) === Number(clan.id);
}

function canWithdraw(session, clan = clanFor(session)) {
    return canView(session, clan) && ClanService.isLeader(session.actor, clan);
}

function list(clanId) {
    return Database.fetchClanWarehouseItems(clanId).then((rows) => rows.map((row) => warehouseItem({
        ...row,
        amount: Math.max(0, Number(row.amount) - Number(row.reservedAmount || 0))
    })).filter((item) => item && item.fetchAmount() > 0));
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

function resolveKey(clanId, characterId, operation) {
    transferSequence = (transferSequence + 1) % Number.MAX_SAFE_INTEGER;
    return `player:${operation}:${clanId}:${characterId}:${Date.now()}:${transferSequence}`;
}

function rebindBackpack(backpack) {
    if (!backpack) return;
    Item.bindInventory(backpack);
    backpack.inventoryRevision = Number(backpack.inventoryRevision || 0) + 1;
}

async function deposit(session, lines) {
    const expectedActor = session?.actor;
    const outcome = await InventoryMutationQueue.run(InventoryMutationQueue.target(expectedActor), async () => {
        if (!expectedActor || session?.actor !== expectedActor || session.characterLeaving) {
            throw new Error('clan warehouse window is no longer active');
        }
        const clan = assertActive(session, 'deposit');
        const actor = expectedActor;
        const talk = session.activeNpcTalk;
        const backpack = actor.backpack;
        await CharacterWriteQueue.flushCharacter(actor.fetchId());
        const inventory = backpack.fetchItems().filter(canDeposit);
        if (!validateLines(lines, inventory)) throw new Error('invalid clan warehouse deposit');

        const transfers = lines.map((line) => {
            const source = inventory.find((item) => Number(item.fetchId()) === Number(line.objectId));
            return {
                item: {
                    id: source.fetchId(),
                    selfId: source.fetchSelfId(),
                    name: source.fetchName?.(),
                    kind: source.fetchKind?.(),
                    stackable: source.fetchStackable?.(),
                    petData: source.fetchPetData?.()
                },
                amount: Number(line.amount),
                resolveKey: resolveKey(clan.id, actor.fetchId(), 'deposit')
            };
        });
        const results = await Database.transferPlayerInventoryBatchToClanWarehouse({
            clanId: clan.id,
            characterId: actor.fetchId(),
            transfers,
            feePerSlot: EconomyNative.WAREHOUSE_DEPOSIT_FEE_PER_SLOT,
            validate: () => {
                if (session.actor !== actor || session.activeNpcTalk !== talk || assertActive(session, 'deposit').id !== clan.id)
                    throw Error('clan warehouse window is no longer active');
            }
        });
        results.forEach((transferred) => {
            const source = inventory.find((item) => Number(item.fetchId()) === Number(transferred.sourceItemId));
            if (!source) return;
            if (Number(transferred.inventoryAmount) <= 0) {
                backpack.items = backpack.items.filter((item) => item !== source);
            } else {
                source.setAmount(transferred.inventoryAmount);
            }
        });
        for (const deduction of results.feeDeductions || []) {
            const adenaRow = backpack.fetchItems().find((item) => Number(item.fetchId()) === Number(deduction.id));
            if (!adenaRow) continue;
            if (Number(deduction.inventoryAmount) <= 0) {
                backpack.items = backpack.items.filter((item) => item !== adenaRow);
            } else {
                adenaRow.setAmount(deduction.inventoryAmount);
            }
        }
        if (results.length || results.feeDeductions?.length) rebindBackpack(backpack);
        return { clanId: clan.id, results };
    });
    await invoke('GameServer/Clan/ClanWarehouseEquipmentService').resolveClan(outcome.clanId, {
        preferredIds: outcome.results.flatMap((result) => result.warehouseIds || [result.warehouseId])
    }).catch((error) => utils.infoWarn('ClanGear', 'exchange deferred: %s', error.message));
    return list(outcome.clanId);
}

function withdraw(session, lines) {
    const expectedActor = session?.actor;
    return InventoryMutationQueue.run(InventoryMutationQueue.target(expectedActor), async () => {
        if (!expectedActor || session?.actor !== expectedActor || session.characterLeaving) {
            throw new Error('clan warehouse window is no longer active');
        }
        const clan = assertActive(session, 'withdraw');
        if (!canWithdraw(session, clan)) throw new Error('only the clan leader may withdraw');
        const actor = expectedActor;
        const talk = session.activeNpcTalk;
        const backpack = actor.backpack;
        const assertWithdrawContext = () => {
            const activeClan = assertActive(session, 'withdraw');
            if (session.actor !== actor || session.activeNpcTalk !== talk
                || Number(activeClan.id) !== Number(clan.id)) {
                throw Error('clan warehouse window is no longer active');
            }
            if (!canWithdraw(session, activeClan)) throw Error('only the clan leader may withdraw');
        };
        await CharacterWriteQueue.flushCharacter(actor.fetchId());
        const stored = await list(clan.id);
        assertWithdrawContext();
        if (!validateLines(lines, stored, { withdraw: true })) throw new Error('invalid clan warehouse withdrawal');
        if (!lines.length) return stored;

        const selected = lines.map((line) => {
            const source = stored.find((item) => Number(item.fetchId()) === Number(line.objectId));
            return { item: source, amount: Number(line.amount) };
        });
        WithdrawLimits.assertActorCapacity(actor, selected);

        const transfers = selected.map(({ item: source, amount }) => ({
            item: {
                id: source.fetchId(),
                selfId: source.fetchSelfId(),
                name: source.fetchName?.(),
                stackable: source.fetchStackable?.() === true,
                mass: source.fetchMass?.()
            },
            amount,
            resolveKey: resolveKey(clan.id, actor.fetchId(), 'withdraw')
        }));
        const results = await Database.transferClanWarehouseBatchToPlayerInventory({
            clanId: clan.id,
            characterId: actor.fetchId(),
            transfers,
            maxLoad: () => actor.fetchMaxLoad?.(),
            validate: () => {
                assertWithdrawContext();
                WithdrawLimits.assertActorCapacity(actor, selected);
            }
        });
        for (const transferred of results) {
            const target = backpack.fetchItems().find((item) => Number(item.fetchId()) === Number(transferred.inventoryId));
            if (target) {
                target.setAmount(transferred.inventoryAmount);
            } else {
                const added = warehouseItem({
                    id: transferred.inventoryId,
                    selfId: transferred.selfId,
                    amount: transferred.inventoryAmount,
                    petData: transferred.petData,
                    enchant: transferred.enchant
                });
                if (added) backpack.items.push(added);
            }
        }
        if (results.length) rebindBackpack(backpack);
        return list(clan.id);
    });
}

module.exports = { clanFor, canView, canWithdraw, list, deposit, withdraw };
