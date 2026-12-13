const ItemTemplateIndex = require('../../../Item/ItemTemplateIndex');
const InventoryMutationQueue = require('../../../Inventory/InventoryMutationQueue');
const NpcIndex = require('../../NpcObjectIndex');
const Service = invoke('GameServer/Items/MammonUnsealService');
const DataCache = invoke('GameServer/DataCache');
const Item = invoke('GameServer/Item/Item');
const World = invoke('GameServer/World/World');

function currentLoad(backpack) {
    if (typeof backpack?.fetchTotalLoad === 'function') return Number(backpack.fetchTotalLoad()) || 0;
    return (backpack?.fetchItems?.() || []).reduce((sum, entry) => sum + Number(entry.fetchMass?.() || 0) * Number(entry.fetchAmount?.() || 0), 0);
}

function templateMass(template) {
    return Number(template?.template?.mass ?? template?.mass ?? 0) || 0;
}

function ensureReady(session, actor) {
    if (!session || !actor || session.actor !== actor || session.characterLeaving) throw Error('mammon_unavailable');
    if (actor.fetchIsOnline?.() === false || session.activeEnchantItem || session.trade) throw Error('mammon_unavailable');
    const npc = NpcIndex.find(World, session.activeNpcTalk?.objectId);
    if (!npc || npc.isDead?.()) throw Error('mammon_unavailable');
}

function checkItemAndWeight(actor, objectId, productId) {
    const item = actor.backpack?.fetchItemRaw?.(Number(objectId));
    if (item?.fetchPetLocked?.()) throw Error('mammon_unavailable');
    const maxLoad = actor?.fetchMaxLoad?.();
    if (typeof maxLoad !== 'number' || !Number.isFinite(maxLoad) || maxLoad <= 0) return;
    const targetTpl = ItemTemplateIndex.find(DataCache.items, Number(productId));
    if (!item || !targetTpl) return;
    const deltaMass = templateMass(targetTpl) - Number(item.fetchMass?.() || 0);
    if (deltaMass > 0 && currentLoad(actor.backpack) + deltaMass > maxLoad) {
        throw Error('mammon_weight_limit');
    }
}

module.exports = async function(session, parts) {
    const actor = session?.actor;
    try {
        ensureReady(session, actor);
        if (parts[1] === 'exchange') {
            await InventoryMutationQueue.run(InventoryMutationQueue.target(actor), async () => {
                const objectId = Number(parts[2]);
                const productId = Number(parts[3]);
                const validate = () => {
                    ensureReady(session, actor);
                    checkItemAndWeight(actor, objectId, productId);
                };
                await Service.exchange(session, objectId, productId, validate);
                if (actor.backpack) {
                    Item.bindInventory(actor.backpack);
                    actor.backpack.inventoryRevision = Number(actor.backpack.inventoryRevision || 0) + 1;
                }
                if (session.actor === actor && !session.characterLeaving) {
                    actor.statusUpdateVitals?.(actor);
                    Service.menu(session, 0, 'Your item has been unsealed.');
                }
            });
        } else {
            Service.menu(session, parts[1] === 'page' ? Number(parts[2]) : 0);
        }
    } catch (error) {
        if (session && session.actor === actor && !session.characterLeaving) {
            session.dataSendToMe?.(invoke('GameServer/Network/Response').actionFailed());
        }
    }
};
