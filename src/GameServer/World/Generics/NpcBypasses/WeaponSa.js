const ItemTemplateIndex = require('../../../Item/ItemTemplateIndex');
const InventoryMutationQueue = require('../../../Inventory/InventoryMutationQueue');
const Service = invoke('GameServer/Items/WeaponSAService');
const Catalog = invoke('GameServer/Items/C4WeaponSAExchange');
const DataCache = invoke('GameServer/DataCache');
const Database = invoke('Database');
const Item = invoke('GameServer/Item/Item');

function currentLoad(backpack) {
    if (typeof backpack?.fetchTotalLoad === 'function') return Number(backpack.fetchTotalLoad()) || 0;
    return (backpack?.fetchItems?.() || []).reduce((sum, entry) => sum + Number(entry.fetchMass?.() || 0) * Number(entry.fetchAmount?.() || 0), 0);
}

function templateMass(template) {
    return Number(template?.template?.mass ?? template?.mass ?? 0) || 0;
}

function checkWeightLimit(actor, context) {
    if (!context || context.actor !== actor) return;
    const recipe = Catalog.resolve(context.npcId, context.recipeId);
    const productTpl = recipe && ItemTemplateIndex.find(DataCache.items, recipe.productId);
    const maxLoad = actor?.fetchMaxLoad?.();
    if (!recipe || !productTpl || typeof maxLoad !== 'number' || !Number.isFinite(maxLoad) || maxLoad <= 0) return;
    const sourceMass = Number(context.item?.fetchMass?.() || 0);
    const productMass = templateMass(productTpl);
    const costsMass = Catalog.costs(recipe, context.tax).reduce((sum, cost) => {
        const costTpl = ItemTemplateIndex.find(DataCache.items, cost.selfId);
        return sum + templateMass(costTpl) * Number(cost.amount || 0);
    }, 0);
    const deltaMass = productMass - sourceMass - costsMass;
    if (deltaMass > 0 && currentLoad(actor.backpack) + deltaMass > maxLoad) {
        throw Error('weapon_sa_weight_limit');
    }
}

module.exports = async function weaponSA(session, parts) {
    const actor = session?.actor;
    const context = parts[1] === 'apply' ? session?.activeWeaponSA : null;
    const operation = context?.recipeId
        ? (Catalog.resolve(context.npcId, context.recipeId)?.operation || 'install')
        : 'install';
    try {
        if (!actor || session.characterLeaving || session.trade) throw Error('weapon_sa_unavailable');
        if (parts[1] === 'apply' && parts.length === 3) {
            await InventoryMutationQueue.run(InventoryMutationQueue.target(actor), async () => {
                const matchedContext = context && context.token === parts[2] && context.actor === actor ? context : null;
                const validateInTx = () => {
                    if (session.actor !== actor || session.characterLeaving || session.trade) throw Error('weapon_sa_unavailable');
                    checkWeightLimit(actor, matchedContext);
                };
                validateInTx();
                const result = await Database.withWeaponSAValidator(validateInTx, () => Service.exchange(session, parts[2]));
                if (actor.backpack) {
                    Item.bindInventory(actor.backpack);
                    actor.backpack.inventoryRevision = Number(actor.backpack.inventoryRevision || 0) + 1;
                }
                if (session.actor === actor && !session.characterLeaving) {
                    actor.statusUpdateVitals?.(actor);
                    Service.menu(session, result.operation, 0, `Special ability ${result.operation === 'install' ? 'installed' : 'removed'}. Enchantment +${result.weapon.enchant} preserved.`);
                }
            });
        } else if (parts[1] === 'preview' && parts.length === 4) Service.preview(session, Number(parts[2]), parts[3]);
        else if (parts[1] === 'menu' && parts.length <= 4) Service.menu(session, parts[2], parts[3]);
        else throw Error('Unknown weapon service.');
    } catch (error) {
        if (session && session.actor === actor && !session.characterLeaving) {
            session.dataSendToMe?.(invoke('GameServer/Network/Response').actionFailed());
            const message = error.message === 'weapon_sa_tax_changed'
                ? 'The castle tax changed. Select the weapon to see the new price.'
                : error.message === 'weapon_sa_weight_limit'
                    ? 'You are carrying too much weight to complete this weapon exchange.'
                    : 'Exchange unavailable. Check your materials, unequip the weapon and select it again.';
            try { Service.menu(session, operation, 0, message); } catch { /* menu unavailable after rejection */ }
        }
        utils.infoWarn('WeaponSA', 'exchange rejected: %s', error.message);
    }
};
