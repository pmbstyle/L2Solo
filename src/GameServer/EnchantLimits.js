const WireH = invoke('Packet/WireH');

const MAX_ENCHANT_LEVEL = WireH.MAX_SIGNED_H;
const CONFIG_KEYS = Object.freeze(Object.assign(Object.create(null), {
    weapon: 'maxWeapon',
    armor: 'maxArmor',
    accessory: 'maxAccessory'
}));

function clampLevel(value) {
    return WireH.bounded(value);
}

function levelOf(item) {
    return clampLevel(item?.fetchEnchantLevel?.() ?? item?.model?.enchant ?? item?.enchant ?? 0);
}

function maxFor(category, config) {
    const key = CONFIG_KEYS[category];
    const raw = key ? config?.[key] : undefined;
    if (raw === undefined || raw === null || typeof raw === 'boolean'
        || (typeof raw === 'string' && raw.trim() === '')) {
        return MAX_ENCHANT_LEVEL;
    }
    const value = Number(raw);
    if (!Number.isFinite(value) || value < 1) return MAX_ENCHANT_LEVEL;
    return Math.min(Math.floor(value), MAX_ENCHANT_LEVEL);
}

module.exports = {
    MAX_ENCHANT_LEVEL,
    clampLevel,
    levelOf,
    maxFor
};
