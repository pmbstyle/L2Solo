'use strict';

const NativeAddon = require('../../NativeAddon');
const { ROLES, COST_RATE, traderGrades } = require('./Economy/SupplierRoles');

const loadAddon = NativeAddon.createRequiredLoader(['botMerchantBuildStores']);
const SUPPLIER_CLASSES = Object.freeze([...ROLES.spoiler.classes, ...ROLES.crafter.classes]);
const TRADER_TOWNS = ['Gludin', 'Gludio', 'Dion', 'Giran', 'Oren', "Hunter's Village", 'Heine', 'Aden', 'Goddard', 'Rune'];
const gradesByTown = Object.fromEntries(TRADER_TOWNS.map((town) => [town, traderGrades(town)]));

const stores = {};
for (const entry of loadAddon().botMerchantBuildStores({
    costRate: Number(COST_RATE),
    supplierClasses: SUPPLIER_CLASSES,
    spoilerClasses: ROLES.spoiler.classes,
    traderGrades: gradesByTown
})) {
    stores[entry.name] = entry.store;
}

module.exports = stores;
