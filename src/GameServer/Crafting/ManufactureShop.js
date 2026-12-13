const ItemTemplateIndex = require('../Item/ItemTemplateIndex');
const InventoryLimits = require('../Inventory/InventoryLimits');
const InventoryMutationQueue = require('../Inventory/InventoryMutationQueue');
const posture = invoke('GameServer/Actor/Generics/Posture');
const C4RecipeItems = invoke('GameServer/Items/C4RecipeItems');
const ServerResponse = invoke('GameServer/Network/Response');
const Database = invoke('Database');
const CharacterWriteQueue = invoke('GameServer/Persistence/CharacterWriteQueue');
const DataCache = invoke('GameServer/DataCache');
const Item = invoke('GameServer/Item/Item');
const { materialPlan } = invoke('GameServer/Crafting/CraftMaterials');
const CraftWorkshopService = invoke('GameServer/Bot/Economy/CraftWorkshopService');
const World = invoke('GameServer/World/World');
const PrivateStoreTrade = invoke('GameServer/PrivateStoreTrade');

const MANUFACTURE = 5;
const MANUFACTURE_MANAGE = 6;
const MAX_RECIPES = 100;
const MAX_STACK = 0x7fffffff;
const activeCrafters = new Set();

function isPublicCraftStation(session) {
    return /^bot_craft_\d+$/i.test(String(session?.accountId || ''));
}

function shop(actor) {
    const store = actor.model || actor;
    if (!store.manufactureShop) store.manufactureShop = { type: 'dwarven', title: '', entries: [] };
    if (!store.manufactureShop.type) store.manufactureShop.type = 'dwarven';
    return store.manufactureShop;
}

function knownRecipe(actor, recipeId, type) {
    const recipe = C4RecipeItems.resolveByRecipeId(recipeId);
    return recipe?.type === type && actor.backpack?.fetchRecipeBook?.(actor, type)
        .some((entry) => Number(entry.recipeId) === Number(recipeId)) ? recipe : null;
}

function craftLevel(actor, type) {
    return type === 'dwarven'
        ? Number(actor.backpack?.fetchDwarvenCraftLevel?.(actor) || 0)
        : Number(actor.backpack?.fetchCommonCraftLevel?.(actor) || 0);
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

function checkCustomerLimits(customer, crafter, consumed, product, template, price) {
    const items = customer.backpack.fetchItems();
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
    let customerAdenaRow = null;
    for (const entry of items) {
        const id = Number(entry.fetchId());
        if (Number(entry.fetchSelfId()) === 57 && Number(entry.fetchAmount()) > 0 && (!customerAdenaRow || id < Number(customerAdenaRow.fetchId()))) {
            customerAdenaRow = entry;
        }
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
    if (price > 0) {
        if (!customerAdenaRow || Number(customerAdenaRow.fetchAmount()) < price) return false;
        if (Number(customerAdenaRow.fetchAmount()) === price) freedSlots += 1;
    }
    const projectedProduct = existingProductAmount + Number(product.amount);
    if (!Number.isSafeInteger(projectedProduct) || projectedProduct <= 0 || projectedProduct > MAX_STACK) return false;

    if (price > 0) {
        let crafterAdenaRow = null;
        for (const entry of crafter.backpack?.fetchItems?.() || []) {
            if (Number(entry.fetchSelfId()) === 57 && Number(entry.fetchAmount()) > 0
                && (!crafterAdenaRow || Number(entry.fetchId()) < Number(crafterAdenaRow.fetchId()))) {
                crafterAdenaRow = entry;
            }
        }
        const projectedFee = Number(crafterAdenaRow?.fetchAmount?.() || 0) + price;
        if (!Number.isSafeInteger(projectedFee) || projectedFee > MAX_STACK) return false;
    }

    const neededSlots = hasRemainingProductStack ? 0 : (product.stackable ? 1 : Number(product.amount));
    const netAddedSlots = neededSlots - freedSlots;
    if (netAddedSlots > 0 && items.length + netAddedSlots > InventoryLimits.forActor(customer)) return false;

    const maxLoad = customer.fetchMaxLoad?.();
    if (typeof maxLoad === 'number' && Number.isFinite(maxLoad) && maxLoad > 0) {
        const productMass = Number(template?.template?.mass ?? template?.etc?.mass ?? template?.mass ?? 0) || 0;
        const deltaLoad = (productMass * Number(product.amount)) - consumedLoad;
        if (deltaLoad > 0 && actorLoad(customer.backpack) + deltaLoad > maxLoad) return false;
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

function hasActiveTrade(session) {
    return Boolean(session?.activeTrade || session?.trade || session?.botTrade);
}

function canManage(actor, session, recipeType) {
    if (!actor || session?.characterLeaving || actor.isDead?.() || actor.fetchIsOnline?.() === false) return false;
    if (hasActiveTrade(session) || session?.activeEnchantItem) return false;
    if (actor.fetchMounted?.() || actor.mounted) return false;
    if (actor.state?.fetchCasts?.() || actor.state?.fetchHits?.() || actor.state?.fetchCombats?.()) return false;
    const storeType = Number(actor.fetchPrivateStoreType?.() || 0);
    if (storeType !== 0 && storeType !== MANUFACTURE && storeType !== MANUFACTURE_MANAGE) return false;
    return craftLevel(actor, recipeType) > 0;
}

function applyMaterials(actor, consumed, sources) {
    const changed = [];
    sources.forEach((source) => {
        const item = consumed.find((entry) => Number(entry.item.fetchId()) === Number(source.id))?.item;
        if (!item) return;
        changed.push(item.fetchSelfId());
        if (source.amount === 0) actor.backpack.items = actor.backpack.fetchItems().filter((entry) => entry !== item);
        else item.setAmount(source.amount);
    });
    rebindBackpack(actor, changed);
}

function applyItem(actor, id, amount, data) {
    const item = actor.backpack.fetchItems().find((entry) => Number(entry.fetchId()) === Number(id));
    if (item) item.setAmount(amount);
    else actor.backpack.items.push(new Item(id, data));
    rebindBackpack(actor, [data?.selfId]);
}

function applyAdena(actor, result) {
    if (!result) return;
    const item = actor.backpack.fetchItems().find((entry) => Number(entry.fetchId()) === Number(result.id))
        || actor.backpack.fetchItems().find((entry) => Number(entry.fetchSelfId()) === 57);
    if (Number(result.amount) <= 0) {
        if (item) {
            actor.backpack.items = actor.backpack.fetchItems().filter((entry) => entry !== item);
            rebindBackpack(actor, [57]);
        }
        return;
    }
    if (item) {
        item.setAmount(result.amount);
        return;
    }
    const template = ItemTemplateIndex.find(DataCache.items, 57);
    if (template) {
        actor.backpack.items.push(new Item(result.id, {
            ...utils.crushOb(template), amount: result.amount, equipped: false, slot: 0
        }));
        rebindBackpack(actor, [57]);
    }
}

function distanceAllows(customer, crafter) {
    const dx = Number(customer?.fetchLocX?.()) - Number(crafter?.fetchLocX?.());
    const dy = Number(customer?.fetchLocY?.()) - Number(crafter?.fetchLocY?.());
    return Number.isFinite(dx) && Number.isFinite(dy) && ((dx * dx) + (dy * dy)) <= (150 * 150);
}

function findSession(id) {
    const BotManager = invoke('GameServer/Bot/BotManager');
    return BotManager.findSessionById?.(id) || (World.user?.sessions || []).find((session) => (
        Number(session.actor?.fetchId?.()) === Number(id)
    )) || null;
}

function broadcastState(session, actor) {
    session.dataSendToMe?.(ServerResponse.userInfo(actor));
    session.dataSendToOthers?.(ServerResponse.charInfo(actor), actor);
}

function openManageWindow(session, recipeType) {
    const actor = session?.actor;
    if (!canManage(actor, session, recipeType)) return false;
    shop(actor).type = recipeType;
    actor.setPrivateStoreType(MANUFACTURE_MANAGE);
    posture(session, actor, false);
    broadcastState(session, actor);
    session.dataSendToMe(ServerResponse.recipeShopManageList(actor));
    return true;
}

function open(session, type = 'dwarven') {
    const actor = session?.actor;
    const recipeType = type === 'common' ? 'common' : 'dwarven';
    if (!canManage(actor, session, recipeType)) return false;
    const AfkTrade = invoke('GameServer/AfkTrade/AfkTradeService');
    if (!AfkTrade.findOwnerProjection?.(actor.fetchId())) return openManageWindow(session, recipeType);
    return AfkTrade.stop(actor.fetchId()).then(() => {
        if (session.actor !== actor || session.characterLeaving) return false;
        const ok = openManageWindow(session, recipeType);
        if (!ok) session.dataSendToMe?.(ServerResponse.actionFailed());
        return ok;
    }).catch((error) => {
        utils.infoWarn('Crafting', 'manufacture open failed: %s', error?.message || error);
        if (session?.actor === actor && !session.characterLeaving) session.dataSendToMe?.(ServerResponse.actionFailed());
        return false;
    });
}

function title(session, value) {
    const actor = session?.actor;
    if (!actor || Number(actor.fetchPrivateStoreType?.()) !== MANUFACTURE_MANAGE) return false;
    shop(actor).title = String(value || '').slice(0, 52);
    return true;
}

function publish(session, entries) {
    const actor = session?.actor;
    if (!actor || Number(actor.fetchPrivateStoreType?.()) !== MANUFACTURE_MANAGE
        || !canManage(actor, session, shop(actor).type)
        || !Array.isArray(entries) || entries.length > MAX_RECIPES) return false;
    const seen = new Set();
    const valid = entries.map((entry) => ({ recipeId: Number(entry.recipeId), price: Number(entry.price) }))
        .every((entry) => Number.isSafeInteger(entry.recipeId) && Number.isSafeInteger(entry.price)
            && entry.price >= 0 && entry.price <= MAX_STACK
            && !seen.has(entry.recipeId) && (seen.add(entry.recipeId) || true) && knownRecipe(actor, entry.recipeId, shop(actor).type));
    if (!valid || entries.length === 0) return false;
    shop(actor).entries = entries.map((entry) => ({ recipeId: Number(entry.recipeId), price: Number(entry.price) }));
    actor.setPrivateStoreType(MANUFACTURE);
    posture(session, actor, true);
    broadcastState(session, actor);
    session.dataSendToMeAndOthers?.(ServerResponse.recipeShopMsg(actor), actor);
    CraftWorkshopService.registerPlayer(session);
    return true;
}

function makeInfo(session, crafterId, recipeId) {
    const crafterSession = findSession(crafterId);
    const crafter = crafterSession?.actor;
    const recipe = C4RecipeItems.resolveByRecipeId(recipeId);
    const entry = shop(crafter || {}).entries.find((candidate) => Number(candidate.recipeId) === Number(recipeId));
    if (!crafter || !recipe || !entry || Number(crafter.fetchPrivateStoreType?.()) !== MANUFACTURE || !distanceAllows(session?.actor, crafter)) {
        session?.dataSendToMe?.(ServerResponse.actionFailed());
        return false;
    }
    session.dataSendToMe?.(ServerResponse.recipeShopItemInfo(crafter, recipe.recipeId, -1));
    return true;
}

function previous(session) {
    const customer = session?.actor;
    const crafter = session?.viewedPrivateStoreSeller;
    if (!customer || !crafter || Number(crafter.fetchPrivateStoreType?.()) !== MANUFACTURE || !distanceAllows(customer, crafter)) {
        session?.dataSendToMe?.(ServerResponse.actionFailed());
        return false;
    }
    session.dataSendToMe?.(ServerResponse.recipeShopSellList(crafter, customer));
    return true;
}

async function craft(session, crafterId, recipeId, random = Math.random, order = {}) {
    const customer = session?.actor;
    const crafterSession = findSession(crafterId);
    const crafter = crafterSession?.actor;
    const recipe = C4RecipeItems.resolveByRecipeId(recipeId);
    const entry = shop(crafter || {}).entries.find((candidate) => Number(candidate.recipeId) === Number(recipeId));
    const customerId = Number(customer?.fetchId?.());
    const actorId = Number(crafter?.fetchId?.());
    const publicStation = isPublicCraftStation(crafterSession);
    const fail = () => {
        if (session && session.actor === customer && !session.characterLeaving) {
            if (crafter && recipe) session.dataSendToMe?.(ServerResponse.recipeShopItemInfo(crafter, recipe.recipeId, 0));
            session.dataSendToMe?.(ServerResponse.actionFailed());
        }
        return false;
    };
    if (!customer || !crafter || customer === crafter || !recipe || !entry
        || session.characterLeaving || session.persistenceMode === 'ephemeral'
        || !Number.isSafeInteger(customerId) || !Number.isSafeInteger(actorId)) return fail();

    const batches = order.batches ?? 1;
    if (!Number.isSafeInteger(batches) || batches < 1 || batches > 64) return fail();
    if (order.botOrder && recipe.successRate < 100 && batches !== 1) return fail();
    const template = productTemplate(recipe);
    if (!template) return fail();
    const unitPrice = Number(entry.price), price = unitPrice * batches;
    if (!Number.isSafeInteger(price) || price < 0 || price > MAX_STACK) return fail();

    const inputs = publicStation ? require('./StationRecipe').forStation(recipe) : recipe;
    const product = {
        selfId: recipe.productId,
        name: template.template?.name || '',
        amount: recipe.productCount * batches,
        stackable: !!template.etc?.stackable,
        slot: template.etc?.slot || 0
    };

    return InventoryMutationQueue.runMany([crafter, customer], async () => {
        if (session.actor !== customer || session.characterLeaving || session.persistenceMode === 'ephemeral'
            || crafterSession.actor !== crafter || findSession(actorId) !== crafterSession
            || customer.isDead?.() || crafter.isDead?.()
            || customer.fetchIsOnline?.() === false || crafter.fetchIsOnline?.() === false
            || hasActiveTrade(session) || session.activeEnchantItem
            || (!order.botOrder && (customer.state?.fetchCombats?.() || customer.state?.fetchHits?.() || customer.state?.fetchCasts?.()))
            || Number(customer.fetchPrivateStoreType?.() || 0) !== 0
            || Number(crafter.fetchPrivateStoreType?.()) !== MANUFACTURE || recipe.type !== shop(crafter).type
            || !shop(crafter).entries.includes(entry) || Number(entry.price) !== unitPrice
            || (order.expectedPrice != null && Number(order.expectedPrice) !== unitPrice)
            || !knownRecipe(crafter, recipe.recipeId, recipe.type) || craftLevel(crafter, recipe.type) < recipe.level
            || (!publicStation && Number(crafter.fetchMp?.() || 0) < recipe.mpCost * batches) || !distanceAllows(customer, crafter)
            || activeCrafters.has(actorId)) return fail();

        const consumed = materialPlan(customer.backpack, inputs.materials.map(row => ({ ...row, amount: row.amount * batches })));
        if (!consumed || Number(customer.backpack.fetchTotalAdena?.() || 0) < price) return fail();
        if (!order.botOrder && !checkCustomerLimits(customer, crafter, consumed, product, template, price)) return fail();

        const crafterMp = publicStation ? Number(crafter.fetchMp()) : Number(crafter.fetchMp()) - recipe.mpCost * batches;
        const validate = () => {
            if (session.actor !== customer || session.characterLeaving || session.persistenceMode === 'ephemeral'
                || crafterSession.actor !== crafter || findSession(actorId) !== crafterSession
                || order.botOrder && !(World.user?.sessions || []).includes(session)
                || customer.isDead?.() || crafter.isDead?.() || customer.fetchIsOnline?.() === false || crafter.fetchIsOnline?.() === false
                || hasActiveTrade(session) || session.activeEnchantItem
                || (!order.botOrder && (customer.state?.fetchCombats?.() || customer.state?.fetchHits?.() || customer.state?.fetchCasts?.()))
                || Number(crafter.fetchPrivateStoreType?.()) !== MANUFACTURE || Number(customer.fetchPrivateStoreType?.() || 0) !== 0
                || !shop(crafter).entries.includes(entry) || Number(entry.price) !== unitPrice
                || order.expectedPrice != null && Number(order.expectedPrice) !== unitPrice
                || !knownRecipe(crafter, recipe.recipeId, recipe.type) || craftLevel(crafter, recipe.type) < recipe.level
                || !distanceAllows(customer, crafter) || !publicStation && Number(crafter.fetchMp()) < recipe.mpCost * batches
                || !consumedValid(customer, consumed)
                || (price > 0 && Number(customer.backpack.fetchTotalAdena?.() || 0) < price)
                || (!order.botOrder && !checkCustomerLimits(customer, crafter, consumed, product, template, price)))
                throw Error('player_workshop_changed');
            return { crafterMp: Number(crafter.fetchMp()) - (publicStation ? 0 : recipe.mpCost * batches) };
        };
        let committed;
        activeCrafters.add(actorId);
        try {
            await Promise.all([CharacterWriteQueue.flushCharacter(actorId), CharacterWriteQueue.flushCharacter(customerId)]);
            validate();
            const success = order.botOrder || recipe.successRate >= 100 || (Number(random()) * 100) < recipe.successRate;
            const result = await Database.craftForCustomer(actorId, customerId, {
                materials: consumed.map(({ item, amount }) => ({ id: item.fetchId(), selfId: item.fetchSelfId(), amount })),
                product: success ? product : null,
                crafterMp,
                price,
                adena: { name: 'Adena' }, validate,
                economyCommand: order.economyCommand, funding: order.funding,
                liveWorkshop: order.botOrder ? { recipeId: recipe.recipeId, batches, unitPrice, publicStation } : null,
                fundingPacket: order.botOrder ? () => session.coldLifeState?.stats?.money : null, random
            });
            committed = { ...result, committed: true, success: result.success ?? success };
            crafter.setMp?.(result.crafterMp ?? crafterMp);
            applyMaterials(customer, consumed, result.sources);
            if (committed.success) applyItem(customer, result.product.id, result.product.amount, {
                ...utils.crushOb(template), amount: product.amount, equipped: false, slot: product.slot
            });
            applyAdena(customer, result.customerAdena);
            applyAdena(crafter, result.crafterAdena);
            if (session.actor === customer && !session.characterLeaving) {
                customer.statusUpdateVitals?.(customer);
                session.dataSendToMe?.(ServerResponse.itemsList(customer.backpack.fetchItems()));
                session.dataSendToMe?.(ServerResponse.recipeShopItemInfo(crafter, recipe.recipeId, committed.success ? 1 : 0));
            }
            if (crafterSession?.actor === crafter && !crafterSession.characterLeaving) {
                crafter.statusUpdateVitals?.(crafter);
                crafter.automation?.replenishVitals?.(crafter);
                crafterSession.dataSendToMe?.(ServerResponse.itemsList(crafter.backpack.fetchItems()));
            }
            if (order.botOrder && session.coldLifeState) {
                PrivateStoreTrade.syncInventory(session, customer, await Database.fetchItems(customerId), price,
                    { ...order.funding, itemId: recipe.productId });
            }
            return order.botOrder ? committed : committed.success;
        } catch (error) {
            if (committed) {
                utils.infoWarn('Crafting', 'presentation after committed manufacture: %s', error.message);
                return order.botOrder ? committed : committed.success;
            }
            utils.infoWarn('Crafting', 'manufacture rejected: %s', error.message || error);
            return fail();
        } finally {
            activeCrafters.delete(actorId);
        }
    });
}

module.exports = { MANUFACTURE, MANUFACTURE_MANAGE, shop, open, title, publish, makeInfo, previous, craft };
