const ItemTemplateIndex = require('../Item/ItemTemplateIndex');
const InventoryLimits = require('../Inventory/InventoryLimits');
const InventoryMutationQueue = require('../Inventory/InventoryMutationQueue');
const BeginnerShots = require('../Items/C4BeginnerShots');
const Rules = require('./PetRules');
const { gear } = require('../../../data/Pets/c4-gear.json');
const Database = invoke('Database');
const DataCache = invoke('GameServer/DataCache');
const Item = invoke('GameServer/Item/Item');
const Response = invoke('GameServer/Network/Response');
function runtime() { return invoke('GameServer/Pets/PetRuntime'); }
function items(pet) {
    return (pet.petData?.inventory || []).map(row => {
        let result;
        DataCache.fetchItemFromSelfId(row.selfId, template => { result = new Item(row.id, { ...utils.crushOb(template), ...row }); });
        return result;
    }).filter(Boolean);
}
function equipmentStats(pet) {
    const result = { pAtk: 0, mAtk: 0, pDef: 0, mDef: 0 };
    for (const item of pet.petData.inventory) {
        const entry = gear[item.selfId];
        if (!item.equipped || !entry || !compatible(pet, entry)) continue;
        for (const stat of Object.keys(result)) result[stat] += entry.stats[stat] || 0;
        if (entry.slot === 'weapon') {
            result.atkSpd = entry.stats.pAtkSpd;
            result.critical = entry.stats.rCrit;
        }
    }
    return result;
}
function compatible(pet, entry) {
    const type = Rules.typeForNpc(pet.fetchSelfId());
    return !type?.ownerShare && entry.category === type?.category;
}
function publish(pet) { pet.ownerSession?.dataSendToMe?.(Response.petItemList(items(pet))); }
function queue(pet, work) {
    const task = (pet.inventoryTail || Promise.resolve()).catch(() => {}).then(work);
    pet.inventoryTail = task.catch(() => {});
    return task;
}
function active(session) {
    const pet = session?.actor?.pet;
    if (!pet?.petData || session.characterLeaving || session.persistenceMode === 'ephemeral'
        || pet.evolving || pet.ownerTeleport || pet.petData.dead || pet.petData.expired
        || session.actor.isDead?.() || session.actor.fetchIsOnline?.() === false || session.actor.mounted || session.actor.fetchMounted?.()) return null;
    if (session.activeTrade || session.trade || session.botTrade || session.activeEnchantItem
        || session.actor.fetchPrivateStoreType?.() || session.actor.fetchStoreType?.()) return null;
    return pet;
}
function isRestrictedForPet(item) {
    const selfId = Number(item.fetchSelfId?.());
    return item.fetchKind().includes('Quest')
        || item.model?.quest === true
        || item.model?.reserved === true
        || !!Rules.TYPES[selfId]
        || BeginnerShots.isRestricted(selfId)
        || require('../Siege/CastleServices').isRegalia(selfId)
        || !!item.fetchEquipped()
        || !!item.fetchPetLocked?.();
}
function playerLoad(backpack) {
    if (typeof backpack?.fetchTotalLoad === 'function') return Number(backpack.fetchTotalLoad()) || 0;
    return (backpack?.fetchItems?.() || []).reduce((sum, entry) => sum + Number(entry.fetchMass?.() || 0) * Number(entry.fetchAmount?.() || 0), 0);
}
function checkPlayerWithdrawLimits(actor, item, amount) {
    const bag = actor.backpack;
    const bagItems = bag.fetchItems();
    const existingStack = item.fetchStackable()
        ? bagItems.find((entry) => Number(entry.fetchSelfId()) === Number(item.fetchSelfId()) && !entry.fetchPetData?.())
        : null;
    if (!existingStack && bagItems.length + 1 > InventoryLimits.forActor(actor)) {
        throw new Error('Inventory is full');
    }
    const maxLoad = actor.fetchMaxLoad?.();
    if (typeof maxLoad === 'number' && Number.isFinite(maxLoad) && maxLoad > 0) {
        const addedLoad = Number(item.fetchMass?.() || 0) * amount;
        if (addedLoad > 0 && playerLoad(bag) + addedLoad > maxLoad) {
            throw new Error('Weight limit exceeded');
        }
    }
}
async function apply(pet, command) {
    const session = pet.ownerSession;
    const actor = session?.actor;
    if (!actor || actor.pet !== pet || pet.petData.dead || pet.petData.expired) throw new Error('Pet inventory unavailable');
    if (session.persistenceMode === 'ephemeral') throw new Error('Pet inventory is unavailable in ephemeral encounters');
    return InventoryMutationQueue.run(InventoryMutationQueue.target(actor), async () => {
        if (session.actor !== actor || session.characterLeaving || actor.pet !== pet || pet.petData.dead || pet.petData.expired) {
            throw new Error('Pet inventory unavailable');
        }
        if (session.persistenceMode === 'ephemeral') throw new Error('Pet inventory is unavailable in ephemeral encounters');
        await runtime().persist(pet);
        const result = await Database.transferPetInventory(actor.fetchId(), pet.fetchPetControlItemObjectId(), command);
        pet.petData.inventory = result.inventory;
        if (result.currentFeed !== undefined) pet.setCurrentFeed(result.currentFeed);
        const row = result.playerItem;
        if (row) {
            const existing = actor.backpack.fetchItemRaw(row.id);
            if (!row.amount) {
                actor.backpack.items = actor.backpack.items.filter(item => item.fetchId() !== row.id);
            } else if (existing) {
                existing.setAmount(row.amount);
            } else {
                actor.backpack.insertItem(row.id, row.selfId, row);
            }
            Item.bindInventory(actor.backpack);
            actor.backpack.inventoryRevision = Number(actor.backpack.inventoryRevision || 0) + 1;
            actor.backpack.onInventoryChange?.(row.selfId);
        }
        actor.backpack.fetchItemRaw(pet.fetchPetControlItemObjectId())?.setPetData(runtime().snapshot(pet));
        runtime().applyStats(pet);
        pet.setHp(Math.min(pet.fetchHp(), pet.fetchMaxHp()));
        if (session.actor === actor && !session.characterLeaving) {
            publish(pet);
            if (row) actor.statusUpdateVitals?.(actor);
            session.dataSendToMe?.(Response.itemsList(actor.backpack.fetchItems()));
            runtime().publish(pet);
        }
        return result;
    });
}
function transfer(session, itemId, amount, direction) {
    const pet = active(session);
    if (!pet) return Promise.reject(new Error('No active pet'));
    const actor = session.actor;
    return queue(pet, async () => {
        const checkTransfer = () => {
            if (active(session) !== pet || session.actor !== actor) throw new Error('Pet changed');
            const currentItem = direction === 'deposit'
                ? actor.backpack.fetchItemRaw(itemId)
                : items(pet).find(item => item.fetchId() === itemId);
            if (!currentItem || !Number.isSafeInteger(amount) || amount < 1 || amount > currentItem.fetchAmount()
                || (!currentItem.fetchStackable() && amount !== 1)) {
                throw new Error('Invalid item transfer');
            }
            if (direction === 'deposit') {
                if (isRestrictedForPet(currentItem)) throw new Error('Item cannot be transferred');
                const petWeight = items(pet).reduce((sum, entry) => sum + entry.fetchMass() * entry.fetchAmount(), 0);
                if (petWeight + currentItem.fetchMass() * amount > Rules.POLICY.inventoryWeight) {
                    throw new Error('Pet weight limit');
                }
            } else if (direction === 'withdraw') {
                if (currentItem.fetchEquipped()) throw new Error('Item cannot be transferred');
                checkPlayerWithdrawLimits(actor, currentItem, amount);
            } else {
                throw new Error('Invalid item transfer');
            }
            return currentItem;
        };
        const item = checkTransfer();
        return apply(pet, { direction, itemId, amount, stackable: item.fetchStackable(), validate: checkTransfer });
    });
}
function foodValue(itemId) {
    const itemSkill = invoke('GameServer/Items/C4ItemSkills').resolve(itemId);
    if (!itemSkill) return 0;
    const template = ItemTemplateIndex.findStrictRequired(DataCache.skills, itemSkill.skillId);
    if (!template) return 0;
    const Skill = invoke('GameServer/Model/Skill');
    return Number(new Skill({ ...utils.crushOb(template), ...template.levels[0] }).fetchSemantic().feed) || 0;
}
async function consumeFood(pet, item) {
    const feed = foodValue(item.fetchSelfId());
    if (feed <= 0) throw new Error('Unknown pet food');
    const session = pet.ownerSession;
    const actor = session?.actor;
    // The transfer writes the feed with the food; apply sets it in memory.
    await apply(pet, { direction: 'consume', itemId: item.fetchId(), amount: 1, feed });
    if (session?.actor === actor && !session.characterLeaving) {
        session.dataSendToMe?.(Response.consoleText(1527, [{ kind: 3, value: item.fetchSelfId() }]));
        runtime().publish(pet);
    }
}
function use(session, itemId) {
    const pet = active(session);
    if (!pet) return Promise.reject(new Error('No active pet'));
    return queue(pet, async () => {
        if (active(session) !== pet) throw new Error('Pet changed');
        const item = items(pet).find(item => item.fetchId() === itemId);
        if (!item) throw new Error('Pet item missing');
        if (Rules.typeForNpc(pet.fetchSelfId()).food.includes(item.fetchSelfId())) return consumeFood(pet, item);
        const entry = gear[item.fetchSelfId()];
        if (!entry || !compatible(pet, entry)) throw new Error('Incompatible pet equipment');
        return apply(pet, { direction: 'equip', itemId, amount: 1, equipped: !item.fetchEquipped(),
            equipIds: Object.keys(gear).filter(id => gear[id].slot === entry.slot).map(Number) });
    });
}
function autoFeed(pet) {
    return queue(pet, async () => {
        if (pet.ownerSession?.actor?.pet !== pet || pet.petData.dead || pet.petData.expired) return;
        const ids = Rules.typeForNpc(pet.fetchSelfId()).food;
        const available = items(pet);
        const food = ids.map(id => available.find(item => item.fetchSelfId() === id)).find(Boolean);
        if (food) await consumeFood(pet, food);
    });
}
function autoFeedMounted(pet) {
    return queue(pet, async () => {
        const session = pet.ownerSession;
        const actor = session?.actor;
        if (!actor || session.characterLeaving || actor.pet !== pet || !(actor.fetchMounted?.() || actor.mounted)) return;
        if (session.persistenceMode === 'ephemeral') return;
        await InventoryMutationQueue.run(InventoryMutationQueue.target(actor), async () => {
            if (session.actor !== actor || session.characterLeaving || actor.pet !== pet || !(actor.fetchMounted?.() || actor.mounted)) return;
            if (session.persistenceMode === 'ephemeral') return;
            const food = Rules.typeForNpc(pet.fetchSelfId()).food.map(id => actor.backpack.fetchItemFromSelfId(id)).find(Boolean);
            if (!food) return;
            await runtime().persist(pet);
            const result = await Database.feedMountedPet(actor.fetchId(), pet.fetchPetControlItemObjectId(), food.fetchId(), foodValue(food.fetchSelfId()));
            if (result.remaining) {
                food.setAmount(result.remaining);
            } else {
                actor.backpack.items = actor.backpack.items.filter(item => item !== food);
                Item.bindInventory(actor.backpack);
                actor.backpack.inventoryRevision = Number(actor.backpack.inventoryRevision || 0) + 1;
                actor.backpack.onInventoryChange?.(food.fetchSelfId());
            }
            pet.setCurrentFeed(result.currentFeed);
            if (session.actor === actor && !session.characterLeaving) {
                actor.statusUpdateVitals?.(actor);
                session.dataSendToMe?.(Response.itemsList(actor.backpack.fetchItems()));
            }
        });
    });
}
function rename(session, name) {
    const pet = active(session);
    if (!pet || pet.petData.name || !/^[A-Za-z0-9]{2,16}$/.test(name)) return Promise.reject(new Error('Invalid pet name'));
    pet.petData.name = name;
    pet.model.name = name;
    runtime().publish(pet);
    return runtime().persist(pet);
}
module.exports = { items, equipmentStats, compatible, publish, active, transfer, use, autoFeed, autoFeedMounted, rename, foodValue, gear };
