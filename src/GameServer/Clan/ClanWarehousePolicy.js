const loadNative = require('../../NativeAddon').createRequiredLoader([
    'clanRulesExtWarehouseIsBloodMark',
    'clanRulesExtWarehouseIsCandidate',
    'clanRulesExtWarehouseDepositCandidates'
]);
const ItemTemplateIndex = require('../Item/ItemTemplateIndex');
const DataCache = invoke('GameServer/DataCache');
const ItemDisposition = invoke('GameServer/Bot/Economy/ItemDisposition');

const templateFor = (selfId) => ItemTemplateIndex.find(DataCache.items, selfId) || null;
const kindFor = (item) => String(item?.kind || templateFor(item?.selfId)?.template?.kind || '');
const nameFor = (item) => String(item?.name || templateFor(item?.selfId)?.template?.name || `Item ${item?.selfId || 0}`);
const bloodMarkId = (config) => config?.bloodMarkItemId == null ? undefined : Number(config.bloodMarkItemId);
const isBloodMark = (item, config = {}) => loadNative().clanRulesExtWarehouseIsBloodMark(Number(item?.selfId), bloodMarkId(config));

function isClanWarehouseCandidate(item, config = {}) {
    const selfId = Number(item?.selfId || 0);
    return loadNative().clanRulesExtWarehouseIsCandidate(
        selfId, Number(item?.amount || 0), kindFor(item), Boolean(item?.equipped),
        Number(item?.equippedCount || 0), Number(config?.demand?.[selfId] || 0),
        Boolean(ItemDisposition.isSkillBookItem(item)), Boolean(ItemDisposition.isRecipeItem(item)), bloodMarkId(config)
    );
}

function depositCandidates(state = {}, items = [], warehouseItems = [], config = {}) {
    const list = items || [];
    const reserved = ItemDisposition.reservedEquipmentAmounts(state, { clan: false });
    const packedItems = list.map((item, index) => {
        const selfId = Number(item?.selfId || 0);
        const recipe = Boolean(ItemDisposition.isRecipeItem(item));
        return {
            index: index >>> 0, id: Number(item?.id || 0), selfId, name: nameFor(item), kind: kindFor(item),
            amount: Number(item?.amount || 0), enchant: Number(item?.enchant || 0),
            equipped: Boolean(item?.equipped), equippedCount: Number(item?.equippedCount || 0),
            stackable: templateFor(item?.selfId)?.etc?.stackable === true && !recipe,
            isSkillBook: Boolean(ItemDisposition.isSkillBookItem(item)), isRecipe: recipe,
            demand: Number(config?.demand?.[selfId] || 0)
        };
    });
    const out = loadNative().clanRulesExtWarehouseDepositCandidates(
        packedItems,
        Object.entries(reserved || {}).map(([k, v]) => ({ selfId: Number(k), amount: Number(v || 0) })),
        (warehouseItems || []).map((r) => ({ selfId: Number(r.selfId), amount: Number(r.amount || 0) })),
        bloodMarkId(config)
    );
    return out.map((c) => ({
        ...list[c.index],
        id: c.id, selfId: c.selfId, name: c.name, kind: c.kind,
        amount: c.amount, enchant: c.enchant, stackable: c.stackable,
        recipeLimit: c.recipeLimit, reason: c.reason
    }));
}

module.exports = { depositCandidates, isClanWarehouseCandidate, isBloodMark, kindFor, nameFor };
