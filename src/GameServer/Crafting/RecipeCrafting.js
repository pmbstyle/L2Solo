const ItemTemplateIndex = require('../Item/ItemTemplateIndex');
const InventoryLimits = require('../Inventory/InventoryLimits');
const InventoryMutationQueue = require('../Inventory/InventoryMutationQueue');
const C4RecipeItems = invoke('GameServer/Items/C4RecipeItems');
const ServerResponse = invoke('GameServer/Network/Response');
const Database = invoke('Database');
const CharacterWriteQueue = invoke('GameServer/Persistence/CharacterWriteQueue');
const DataCache = invoke('GameServer/DataCache');
const Item = invoke('GameServer/Item/Item');
const { materialPlan } = invoke('GameServer/Crafting/CraftMaterials');

const MAX_STACK = 0x7fffffff;

// The C4 client can repeat a craft packet while the recipe result dialog is
// still visible. Keep this lock server-side so a single material snapshot can
// never produce more than one item.
const activeCrafters = new Set();

function craftLevelFor(actor, recipe) {
    return recipe.type === 'dwarven'
        ? actor.backpack?.fetchDwarvenCraftLevel?.(actor)
        : actor.backpack?.fetchCommonCraftLevel?.(actor);
}

function hasLearnedRecipe(actor, recipe) {
    return actor.backpack?.fetchRecipeBook?.(actor, recipe.type)
        .some((known) => Number(known.recipeId) === Number(recipe.recipeId));
}

function sendMakeInfo(session, recipe, status) {
    session.dataSendToMe?.(ServerResponse.recipeItemMakeInfo(
        recipe.recipeId,
        session.actor,
        recipe.type === 'dwarven',
        status
    ));
}

function fail(session, recipe = null) {
    if (!session || session.characterLeaving) return false;
    if (recipe && session.actor) sendMakeInfo(session, recipe, 0);
    session.dataSendToMe?.(ServerResponse.actionFailed());
    return false;
}

function productTemplate(recipe) {
    return ItemTemplateIndex.find(DataCache.items, recipe.productId) || null;
}

function rebindBackpack(actor, selfIds = []) {
    if (!actor?.backpack) return;
    Item.bindInventory(actor.backpack);
    actor.backpack.inventoryRevision = Number(actor.backpack.inventoryRevision || 0) + 1;
    for (const selfId of new Set(selfIds.filter((id) => Number.isFinite(Number(id))))) {
        actor.backpack.onInventoryChange?.(Number(selfId));
    }
}

function actorLoad(backpack) {
    if (typeof backpack?.fetchTotalLoad === 'function') return Number(backpack.fetchTotalLoad()) || 0;
    return (backpack?.fetchItems?.() || []).reduce((sum, entry) => sum + Number(entry.fetchMass?.() || 0) * Number(entry.fetchAmount?.() || 0), 0);
}

function checkCraftLimits(actor, consumed, product, template) {
    const items = actor.backpack.fetchItems();
    const consumedAmounts = new Map();
    let consumedLoad = 0;
    for (const entry of consumed || []) {
        const id = Number(entry.item.fetchId());
        consumedAmounts.set(id, (consumedAmounts.get(id) || 0) + Number(entry.amount));
        consumedLoad += Number(entry.item.fetchMass?.() || 0) * Number(entry.amount);
    }
    let freedSlots = 0;
    let existingProductAmount = 0;
    let hasRemainingProductStack = false;
    let lowestProductStackId = Infinity;
    for (const entry of items) {
        const id = Number(entry.fetchId());
        const remaining = Number(entry.fetchAmount()) - (consumedAmounts.get(id) || 0);
        if (remaining <= 0) {
            freedSlots += 1;
            continue;
        }
        if (product.stackable && Number(entry.fetchSelfId()) === Number(product.selfId) && id < lowestProductStackId) {
            lowestProductStackId = id;
            existingProductAmount = remaining;
            hasRemainingProductStack = true;
        }
    }
    const projectedAmount = existingProductAmount + Number(product.amount);
    if (!Number.isSafeInteger(projectedAmount) || projectedAmount <= 0 || projectedAmount > MAX_STACK) return false;

    const neededSlots = hasRemainingProductStack ? 0 : (product.stackable ? 1 : Number(product.amount));
    const netAddedSlots = neededSlots - freedSlots;
    if (netAddedSlots > 0 && items.length + netAddedSlots > InventoryLimits.forActor(actor)) return false;

    const maxLoad = actor.fetchMaxLoad?.();
    if (typeof maxLoad === 'number' && Number.isFinite(maxLoad) && maxLoad > 0) {
        const productMass = Number(template?.template?.mass ?? template?.etc?.mass ?? template?.mass ?? 0) || 0;
        const deltaLoad = (productMass * Number(product.amount)) - consumedLoad;
        if (deltaLoad > 0 && actorLoad(actor.backpack) + deltaLoad > maxLoad) return false;
    }
    return true;
}

function consumedValid(actor, consumed) {
    const items = actor?.backpack?.fetchItems?.() || [];
    const requiredByItem = new Map();
    for (const entry of consumed || []) {
        if (!entry?.item || !items.includes(entry.item)) return false;
        if (entry.item.fetchEquipped?.() || entry.item.fetchPetLocked?.()) return false;
        requiredByItem.set(entry.item, (requiredByItem.get(entry.item) || 0) + Number(entry.amount || 0));
    }
    for (const [entryItem, needed] of requiredByItem.entries()) {
        if (!Number.isSafeInteger(needed) || needed <= 0 || Number(entryItem.fetchAmount?.() || 0) < needed) return false;
    }
    return true;
}

function canHumanCraft(session, actor, recipe) {
    if (!session || !actor || session.actor !== actor || session.characterLeaving) return false;
    if (session.persistenceMode === 'ephemeral') return false;
    if (actor.isDead?.() || actor.fetchIsOnline?.() === false) return false;
    if (Number(actor.fetchPrivateStoreType?.() || 0) > 0) return false;
    if (session.activeTrade || session.botTrade || session.activeEnchantItem) return false;
    if (actor.state?.fetchCombats?.() || actor.state?.fetchHits?.() || actor.state?.fetchCasts?.()) return false;
    if (!hasLearnedRecipe(actor, recipe) || Number(craftLevelFor(actor, recipe) || 0) < recipe.level) return false;
    return true;
}

function applyCommittedMaterials(actor, consumed, sources) {
    const changedSelfIds = [];
    sources.forEach((source) => {
        const item = consumed.find((entry) => Number(entry.item.fetchId()) === Number(source.id))?.item;
        if (!item) return;
        changedSelfIds.push(item.fetchSelfId());
        if (source.amount === 0) {
            actor.backpack.items = actor.backpack.fetchItems().filter((entry) => entry !== item);
        } else {
            item.setAmount(source.amount);
        }
    });
    rebindBackpack(actor, changedSelfIds);
}

function applyCommittedCraft(actor, consumed, product, template, result) {
    applyCommittedMaterials(actor, consumed, result.sources);
    const existing = actor.backpack.fetchItems().find((item) => Number(item.fetchId()) === Number(result.product.id));
    if (existing) {
        existing.setAmount(result.product.amount);
    } else {
        actor.backpack.items.push(new Item(result.product.id, {
            ...utils.crushOb(template),
            amount: product.amount,
            equipped: false,
            slot: product.slot
        }));
    }
    rebindBackpack(actor, [product.selfId]);
}

async function craftSelf(session, recipeId, random = Math.random, options = {}) {
    const actor = session?.actor;
    const actorId = Number(actor?.fetchId?.());
    const recipe = C4RecipeItems.resolveByRecipeId(recipeId);
    const bot = session?.botSession === true || session?.constructor?.name === 'BotSession'
        || String(session?.accountId || '').startsWith('bot_');
    if (!actor || !recipe) return fail(session);
    if (!Number.isFinite(actorId)) return fail(session, recipe);
    const template = productTemplate(recipe);
    if (!template) return fail(session, recipe);
    const product = {
        selfId: recipe.productId,
        name: template.template?.name || '',
        amount: recipe.productCount,
        stackable: !!template.etc?.stackable,
        slot: template.etc?.slot || 0
    };

    const Commit = require('../Bot/Economy/EconomyCommit');
    return InventoryMutationQueue.run(InventoryMutationQueue.target(actor), async () => {
        if (session.actor !== actor || session.characterLeaving) return false;
        if (!options.economyCommand && (bot
            ? (actor.isDead?.() || Number(actor.fetchPrivateStoreType?.() || 0) > 0)
            : !canHumanCraft(session, actor, recipe))) {
            return fail(session);
        }
        if (activeCrafters.has(actorId)) return fail(session, recipe);
        if (!options.economyCommand && bot && (!hasLearnedRecipe(actor, recipe) || Number(craftLevelFor(actor, recipe) || 0) < recipe.level)) {
            return fail(session, recipe);
        }
        if (!options.economyCommand && Number(actor.fetchMp?.() || 0) < recipe.mpCost) return fail(session, recipe);

        const consumed = materialPlan(actor.backpack, recipe.materials);
        if (!consumed && !options.economyCommand) return fail(session, recipe);
        if (!options.economyCommand && !bot && !checkCraftLimits(actor, consumed, product, template)) {
            return fail(session, recipe);
        }
        const mp = Number(actor.fetchMp?.() || 0) - recipe.mpCost;

        activeCrafters.add(actorId);
        let command = null, committed = null;
        try {
            await CharacterWriteQueue.flushCharacter(actorId);
            if (bot) {
                const state = invoke('GameServer/Bot/Population/BotLifeState').cachedState(actorId);
                if (!state) throw Error('economy_owner_missing');
                const admitted = await Commit.admit(state, Commit.KINDS.craft, options.economyCommand);
                command = admitted.command;
                if (Object.isExtensible(options)) options.economyCommand = command;
            }
            const drawn = bot ? true : recipe.successRate >= 100 || (Number(random()) * 100) < recipe.successRate;
            const result = await Database.craftInventoryItems(actorId, {
                materials: (consumed || []).map(({ item, amount }) => ({ id: item.fetchId(), selfId: item.fetchSelfId(), amount })),
                product: drawn ? product : null, mp, economyCommand: command,
                recipeId: bot ? recipe.recipeId : 0, random,
                // The hot body owns its vitals: its MP now, read after validate in the transaction.
                liveMp: () => Number(actor.fetchMp?.() || 0),
                validate: bot ? () => {
                    const registered = invoke('GameServer/World/World').registeredActorById(actorId);
                    if (registered?.session !== session || registered?.actor !== actor || session.actor !== actor
                        || actor.isDead?.() || Number(actor.fetchPrivateStoreType?.() || 0) > 0
                        || !hasLearnedRecipe(actor, recipe) || Number(craftLevelFor(actor, recipe)) < recipe.level) throw Error('craft_actor_changed');
                } : () => {
                    if (!canHumanCraft(session, actor, recipe)) throw Error('craft_actor_changed');
                    if (!consumedValid(actor, consumed)) throw Error('craft_material_changed');
                    const currentMp = Number(actor.fetchMp?.() || 0);
                    if (currentMp < recipe.mpCost) throw Error('craft_mp_changed');
                    if (!checkCraftLimits(actor, consumed, product, template)) throw Error('craft_inventory_limit');
                    return { mp: currentMp - recipe.mpCost };
                }
            });
            committed = result;
            const success = bot ? result.success : drawn;
            if (result.coldLifeRow) Commit.acceptRow(result.coldLifeRow);
            if (result.replayed) {
                const rows = await Database.fetchItems(actorId, 'recipe_craft_self');
                actor.backpack.items = rows.map(row => {
                    const data = ItemTemplateIndex.find(DataCache.items, Number(row.selfId));
                    return new Item(row.id, { ...utils.crushOb(data || {}), amount: row.amount,
                        enchant: row.enchant, equipped: !!row.equipped, slot: row.slot });
                });
                rebindBackpack(actor, rows.map((row) => row.selfId));
            } else if (success) applyCommittedCraft(actor, consumed, product, template, result);
            else applyCommittedMaterials(actor, consumed, result.sources);
            if (!result.replayed) {
                actor.setMp?.(result.mp !== undefined ? Number(result.mp) : Math.max(0, Number(actor.fetchMp?.() || 0) - recipe.mpCost));
            }
            if (session.actor === actor && !session.characterLeaving) {
                actor.statusUpdateVitals?.(actor);
                actor.automation?.replenishVitals?.(actor);
                session.dataSendToMe?.(ServerResponse.itemsList(actor.backpack.fetchItems()));
                sendMakeInfo(session, recipe, success ? 1 : 0);
            }
            return success;
        } catch (error) {
            utils.infoWarn('Crafting', 'craft rejected: %s', error.message || error);
            if (committed?.committed) return !!committed.success;
            // The act refused the craft and committed nothing: say why, so a bot's held
            // craft is marked refused (HotWealthCraftService) instead of tried again.
            if (Object.isExtensible(options)) options.refused = String(error.message || error);
            return session.actor === actor && !session.characterLeaving ? fail(session, recipe) : false;
        } finally {
            Commit.finish(actorId, command);
            activeCrafters.delete(actorId);
        }
    });
}

module.exports = {
    craftSelf,
    materialPlan
};
