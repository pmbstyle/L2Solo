const ItemTemplateIndex = require('./Item/ItemTemplateIndex');
const InventoryMutationQueue = require('./Inventory/InventoryMutationQueue');
const C4EnchantRules = invoke('GameServer/Items/C4EnchantRules');
const Database = invoke('Database');
const DataCache = invoke('GameServer/DataCache');
const Item = invoke('GameServer/Item/Item');
const ServerResponse = invoke('GameServer/Network/Response');
const CharacterWriteQueue = invoke('GameServer/Persistence/CharacterWriteQueue');

const GRADES = {
    d: { level: 1, crystalId: 1458 },
    c: { level: 2, crystalId: 1459 },
    b: { level: 3, crystalId: 1460 },
    a: { level: 4, crystalId: 1461 },
    s: { level: 5, crystalId: 1462 }
};
const activeCrystallizers = new Set();

function canCrystallize(session, actor, item, count) {
    if (!session || !actor || session.actor !== actor || session.characterLeaving) return null;
    if (session.persistenceMode === 'ephemeral') return null;
    if (actor.isDead?.() || actor.fetchIsOnline?.() === false) return null;
    if (Number(actor.fetchPrivateStoreType?.() || 0) !== 0) return null;
    if (session.activeTrade || session.botTrade || session.activeEnchantItem) return null;
    if (actor.state?.fetchCombats?.() || actor.state?.fetchHits?.() || actor.state?.fetchCasts?.()) return null;
    if (Number(count) !== 1 || !item || item.isWearable?.() === false) return null;
    if (item.fetchAmount() !== 1 || item.fetchEquipped() || item.fetchPetLocked?.()) return null;
    const skill = actor.skillset?.fetchSkill?.(248);
    const grade = GRADES[String(item.fetchRank?.() || '').toLowerCase()];
    const amount = C4EnchantRules.crystalCount(item);
    if (!grade || !Number.isSafeInteger(amount) || amount <= 0 || Number(skill?.fetchLevel?.() || 0) < grade.level) {
        return null;
    }
    return { grade, amount };
}

async function crystallize(session, objectId, count) {
    const actor = session?.actor;
    const actorId = Number(actor?.fetchId?.());
    if (!actor || !Number.isSafeInteger(actorId) || actorId <= 0 || session.characterLeaving) {
        if (session && !session.characterLeaving) session.dataSendToMe?.(ServerResponse.actionFailed());
        return false;
    }

    return InventoryMutationQueue.run(InventoryMutationQueue.target(actor), async () => {
        if (session.actor !== actor || session.characterLeaving) return false;
        const item = actor.backpack?.fetchItemRaw?.(objectId);
        const plan = canCrystallize(session, actor, item, count);
        if (!plan || activeCrystallizers.has(actorId)) {
            if (!session.characterLeaving) session.dataSendToMe?.(ServerResponse.actionFailed());
            return false;
        }
        const crystal = ItemTemplateIndex.find(DataCache.items, plan.grade.crystalId);
        if (!crystal) {
            if (!session.characterLeaving) session.dataSendToMe?.(ServerResponse.actionFailed());
            return false;
        }

        const sourceId = item.fetchId();
        const sourceSelfId = item.fetchSelfId();
        const expectedEnchant = Math.max(0, Number(item.fetchEnchantLevel?.() || 0));
        const validate = () => {
            const currentItem = actor.backpack?.fetchItemRaw?.(sourceId);
            const currentPlan = canCrystallize(session, actor, currentItem, count);
            if (currentItem !== item || !currentPlan
                || currentItem.fetchSelfId() !== sourceSelfId
                || Math.max(0, Number(currentItem.fetchEnchantLevel?.() || 0)) !== expectedEnchant
                || currentPlan.grade.crystalId !== plan.grade.crystalId
                || currentPlan.amount !== plan.amount) {
                throw new Error('crystallize_state_changed');
            }
        };

        activeCrystallizers.add(actorId);
        try {
            await CharacterWriteQueue.flushCharacter(actorId);
            const result = await Database.crystallizeInventoryItem(actorId, {
                sourceId,
                sourceSelfId,
                expectedEnchant,
                crystalId: plan.grade.crystalId,
                crystalName: crystal.template?.name || '',
                crystalAmount: plan.amount,
                validate
            });
            actor.backpack.items = actor.backpack.items.filter((entry) => entry !== item);
            const existing = actor.backpack.fetchItemRaw(result.id);
            if (existing) {
                existing.setAmount(result.amount);
            } else {
                actor.backpack.items.push(new Item(result.id, {
                    ...utils.crushOb(crystal),
                    amount: result.amount,
                    equipped: false,
                    slot: 0
                }));
            }
            Item.bindInventory(actor.backpack);
            actor.backpack.inventoryRevision = Number(actor.backpack.inventoryRevision || 0) + 1;
            actor.backpack.onInventoryChange?.(sourceSelfId);
            actor.backpack.onInventoryChange?.(plan.grade.crystalId);
            if (session.actor === actor && !session.characterLeaving) {
                actor.statusUpdateVitals?.(actor);
                session.dataSendToMe?.(ServerResponse.itemsList(actor.backpack.fetchItems()));
            }
            return true;
        } catch (error) {
            utils.infoWarn('Crystallize', 'rejected %s: %s', actor.fetchName(), error.message);
            if (session.actor === actor && !session.characterLeaving) {
                session.dataSendToMe?.(ServerResponse.actionFailed());
            }
            return false;
        } finally {
            activeCrystallizers.delete(actorId);
        }
    });
}

module.exports = { crystallize };
