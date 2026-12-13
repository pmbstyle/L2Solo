const Catalog = require('../../../Items/DimensionalDiamondCatalog');
const ItemTemplateIndex = require('../../../Item/ItemTemplateIndex');
const InventoryLimits = require('../../../Inventory/InventoryLimits');
const InventoryMutationQueue = require('../../../Inventory/InventoryMutationQueue');
const data = Catalog.data;
const Service = invoke('GameServer/Quest/QuestService');
const Profession = invoke('GameServer/SecondProfession');
const DataCache = invoke('GameServer/DataCache');
const Database = invoke('Database');
const Item = invoke('GameServer/Item/Item');
const Response = invoke('GameServer/Network/Response');
const H = require('../../../Quest/SecondProfessionQuest');

const MAX_STACK = 0x7fffffff;

function templateMass(template) {
    return Number(template?.template?.mass ?? template?.mass ?? 0) || 0;
}

function currentLoad(backpack) {
    if (typeof backpack?.fetchTotalLoad === 'function') return Number(backpack.fetchTotalLoad()) || 0;
    return (backpack?.fetchItems?.() || []).reduce((sum, entry) => sum + Number(entry.fetchMass?.() || 0) * Number(entry.fetchAmount?.() || 0), 0);
}

function actorBusy(session, actor) {
    if (!actor || session.characterLeaving || session.persistenceMode === 'ephemeral') return true;
    const isDead = typeof actor.state?.fetchDead === 'function' ? actor.state.fetchDead() : actor.isDead?.();
    if (isDead || actor.fetchIsOnline?.() === false) return true;
    if (actor.fetchPrivateStoreType?.()) return true;
    if (actor.state?.fetchCombats?.() || actor.state?.fetchHits?.() || actor.state?.fetchCasts?.()) return true;
    if (session.actor === actor && (session.activeTrade || session.trade || session.botTrade || session.activeEnchantItem)) return true;
    return false;
}

function checkCapacityAndWeight(actor, recipe) {
    const items = actor.backpack?.fetchItems?.() || [];
    const diamonds = items
        .filter((entry) => Number(entry.fetchSelfId?.()) === 7562 && !entry.fetchEquipped?.() && Number(entry.fetchAmount?.()) > 0)
        .sort((a, b) => Number(a.fetchId?.()) - Number(b.fetchId?.()));
    let remaining = recipe.cost;
    let freedSlots = 0;
    let consumedMass = 0;
    for (const entry of diamonds) {
        const amount = Number(entry.fetchAmount?.() || 0);
        const used = Math.min(remaining, amount);
        if (!used) break;
        remaining -= used;
        consumedMass += Number(entry.fetchMass?.() || 0) * used;
        if (used === amount) freedSlots += 1;
    }
    const existingScroll = items
        .filter((entry) => Number(entry.fetchSelfId?.()) === Number(recipe.itemId) && !entry.fetchEquipped?.() && Number(entry.fetchAmount?.()) > 0)
        .sort((a, b) => Number(a.fetchId?.()) - Number(b.fetchId?.()))[0] || null;
    if (existingScroll) {
        const nextAmount = Number(existingScroll.fetchAmount?.() || 0) + 1;
        if (!Number.isSafeInteger(nextAmount) || nextAmount > MAX_STACK) {
            throw new Error('Inventory stack overflow');
        }
    } else if (freedSlots === 0 && items.length + 1 > InventoryLimits.forActor(actor)) {
        throw new Error('Inventory is full');
    }
    const maxLoad = actor.fetchMaxLoad?.();
    if (typeof maxLoad === 'number' && Number.isFinite(maxLoad) && maxLoad > 0) {
        const scrollTpl = ItemTemplateIndex.find(DataCache.items, Number(recipe.itemId));
        const deltaMass = templateMass(scrollTpl) - consumedMass;
        if (deltaMass > 0 && currentLoad(actor.backpack) + deltaMass > maxLoad) {
            throw new Error('Weight limit exceeded');
        }
    }
}

function render(session, message = '') {
    const links = data.recipes.map(row => `${H.itemName(row.itemId)} - ${row.cost} Dimensional Diamonds `
        + `<a action="bypass -h diamond-exchange ${row.itemId}">Exchange</a><br>`).join('');
    session.dataSendToMe(Response.npcHtml(session.activeNpcTalk.objectId,
        `<html><body>Dimensional Diamond exchange:<br>${message}<br>${links}</body></html>`));
    session.dataSendToMe(Response.actionFailed());
}

module.exports = function diamondExchange(session, parts) {
    const actor = session?.actor, talk = session?.activeNpcTalk;
    const current = () => Boolean(session && actor && session.actor === actor && session.activeNpcTalk === talk && !session.characterLeaving);
    return Service.mutate(session, async () => {
        if (!current()) return;
        if (!Catalog.hasNpc(session.activeNpcTalk?.selfId) || !Profession.nearbyNpc(session) || actorBusy(session, actor)) {
            return session.dataSendToMe(Response.actionFailed());
        }
        if (!parts[1]) return render(session);
        const itemId = Number(parts[1]);
        const recipe = Catalog.recipe(itemId);
        if (!recipe) return;
        const validate = () => {
            if (actorBusy(session, actor)) throw new Error('Exchange is currently unavailable');
            checkCapacityAndWeight(actor, recipe);
        };
        return InventoryMutationQueue.run(InventoryMutationQueue.target(actor), async () => {
            if (!current()) return;
            if (!Catalog.hasNpc(session.activeNpcTalk?.selfId) || !Profession.nearbyNpc(session) || actorBusy(session, actor)) {
                return session.dataSendToMe(Response.actionFailed());
            }
            let rows;
            try {
                validate();
                rows = await Database.exchangeDimensionalDiamond(actor.fetchId(), itemId, { validate });
            } catch (error) {
                if (current()) return render(session, 'The exchange could not be completed. Check your Dimensional Diamonds, bag space and weight.');
                return;
            }
            // A new selection loads its own inventory. Keep an accepted exchange
            // on the original character without refreshing its detached actor.
            if (session.actor !== actor) return;
            for (const row of rows) {
                if (!row.amount) actor.backpack.items = actor.backpack.items.filter(item => item.fetchId() !== row.id);
                else if (actor.backpack.fetchItemRaw(row.id)) actor.backpack.fetchItemRaw(row.id).setAmount(row.amount);
                else actor.backpack.insertItem(row.id, row.selfId, row);
            }
            Item.bindInventory(actor.backpack);
            actor.backpack.inventoryRevision = Number(actor.backpack.inventoryRevision || 0) + 1;
            if (session.characterLeaving) return;
            actor.statusUpdateVitals?.(actor);
            session.dataSendToMe(Response.itemsList(actor.backpack.fetchItems()));
            Service.transmitItemReceived(session, itemId, 1);
            if (current()) return render(session, `Received ${H.itemName(itemId)}.`);
        });
    }).catch(error => {
        utils.infoWarn('Quest', 'diamond exchange failed: %s', error.message);
        if (current()) session.dataSendToMe(Response.actionFailed());
    });
};
