const loadNative = require('../../NativeAddon').createRequiredLoader([
    'clanRulesExtWarehouseEquipSignature',
    'clanRulesExtWarehouseEquipInventoryMatches',
    'clanRulesExtWarehouseEquipStockAvailable',
    'clanRulesExtWarehouseEquipReturnedIndices'
]);
const DataCache = invoke('GameServer/DataCache');
const Item = invoke('GameServer/Item/Item');
const BackpackModel = invoke('GameServer/Model/Backpack');
const Upgrade = invoke('GameServer/Bot/AI/BotEquipmentUpgrade');
const EnchantRules = invoke('GameServer/Items/C4EnchantRules');
let templateSource = null;
let templateIndex = new Map();

function materialize(row, scored = false) {
    if (templateSource !== DataCache.items) {
        templateSource = DataCache.items;
        templateIndex = new Map((templateSource || []).map((item) => [Number(item.selfId), utils.crushOb(item)]));
    }
    const details = templateIndex.get(Number(row.selfId));
    if (!details) return null;
    const item = new Item(Number(row.id), {
        ...details, ...row, name: row.name || details.name, kind: row.kind || details.kind, equipped: !!row.equipped,
        slot: row.equipped && Number(row.slot) > 0 ? Number(row.slot) : Number(details.slot || 0)
    });
    if (scored) {
        for (const [method, stat] of [['fetchPAtk', 'pAtk'], ['fetchMAtk', 'mAtk'], ['fetchPDef', 'pDef'], ['fetchMDef', 'mDef']]) {
            const value = Number(item[method]()) + EnchantRules.statBonus(item, stat);
            item[method] = () => value;
        }
    }
    return item;
}

const packRows = (rows) => (rows || []).map((row) => ({
    id: Number(row.id), selfId: Number(row.selfId), amount: Number(row.amount),
    enchant: Number(row.enchant || 0), slot: Number(row.slot), equipped: Boolean(row.equipped)
}));

const equipmentSignature = (rows) => loadNative().clanRulesExtWarehouseEquipSignature(packRows(rows));

function inventoryMatches(rows, inventory) {
    const planner = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
    const entries = Object.values(inventory || {}).flatMap((entry) => {
        if (!materialize(entry)?.isWearable()) return [];
        return [{
            selfId: Number(entry.selfId), amount: Number(entry.amount),
            expectedSlots: planner.equippedSlotsFor(entry, entry.slot).map(Number)
        }];
    });
    return loadNative().clanRulesExtWarehouseEquipInventoryMatches(packRows(rows), entries);
}

function plan(member, rows, stock) {
    const native = loadNative();
    if (!native.clanRulesExtWarehouseEquipStockAvailable(Number(stock.amount), Number(stock.reservedAmount || 0))) return null;
    const candidate = materialize({ ...stock, id: -1, amount: 1, equipped: false }, true);
    if (!candidate?.isWearable()) return null;
    const backpack = new BackpackModel(Array.from({ length: 16 }, () => ({})));
    backpack.items = rows.filter((row) => row.equipped).map((row) => materialize(row, true)).filter(Boolean);
    for (const item of backpack.items) backpack.equipPaperdoll(item.fetchSlot(), item.fetchId(), item.fetchSelfId());
    if (candidate.fetchSlot() === 8 && backpack.items.some((item) => item.fetchSlot() === 14)) return null;
    backpack.items.push(candidate);
    const actor = { backpack, fetchLevel: () => Number(member.level), fetchClassId: () => Number(member.classId) };
    const upgrade = Upgrade.findBestUpgrades({ actor }).find((entry) => entry.item === candidate);
    if (!upgrade || upgrade.stopgap) return null;
    const indices = native.clanRulesExtWarehouseEquipReturnedIndices(packRows(rows), upgrade.slot | 0);
    if (!indices) return null;
    return { slot: upgrade.slot, returned: indices.map((i) => rows[i]), score: upgrade.score };
}

module.exports = { plan, materialize, equipmentSignature, inventoryMatches };
