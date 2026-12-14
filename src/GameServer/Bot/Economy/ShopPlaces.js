'use strict';

const NativeAddon = require('../../../NativeAddon');

const loadAddon = NativeAddon.createRequiredLoader([
    'botShopPlacesSpacing',
    'botShopPlacesPlazas',
    'botShopPlacesCreate',
    'botShopPlacesHasPlaza',
    'botShopPlacesIsOnSquareByIndex',
    'botShopPlacesIsStallAreaByIndex',
    'botShopPlacesStallBounds',
    'botShopPlacesFillCenter',
    'botShopPlacesCandidates'
]);

const addon = loadAddon();
const registry = addon.botShopPlacesCreate();
const SPACING = addon.botShopPlacesSpacing();
const freezeDeep = (value) => (value && typeof value === 'object'
    ? Object.freeze(Array.isArray(value)
        ? value.map(freezeDeep)
        : Object.fromEntries(Object.entries(value).map(([k, v]) => [k, freezeDeep(v)])))
    : value);
const rawPlazas = addon.botShopPlacesPlazas();
const PLAZA_INDEX = new Map(rawPlazas.map((p, idx) => [p.name, idx]));
const PLAZAS = Object.freeze(Object.fromEntries(
    rawPlazas.map(({ name, ...rest }) => [name, freezeDeep(rest)])
));
const SHOP_TOWNS = Object.freeze(Object.keys(PLAZAS).filter((town) => PLAZAS[town].botShops !== false));

const hasPlaza = (town) => PLAZA_INDEX.has(String(town || ''));
const isOnSquare = (town, loc = {}) => {
    const idx = PLAZA_INDEX.get(String(town || ''));
    return idx !== undefined && addon.botShopPlacesIsOnSquareByIndex(idx, Number(loc?.locX), Number(loc?.locY));
};
const isStallArea = (town, loc = {}) => {
    const idx = PLAZA_INDEX.get(String(town || ''));
    return idx !== undefined && addon.botShopPlacesIsStallAreaByIndex(idx, Number(loc?.locX), Number(loc?.locY));
};

function stallBounds(town) {
    const bounds = addon.botShopPlacesStallBounds(String(town || ''));
    if (!bounds) throw new TypeError(`Unknown plaza: ${town}`);
    return bounds;
}

function fillCenter(town) {
    const center = addon.botShopPlacesFillCenter(String(town || ''));
    if (!center) throw new TypeError(`Unknown plaza: ${town}`);
    return center;
}

function occupy(owner, town, loc = {}) {
    registry.occupy(String(owner), String(town || ''), Number(loc?.locX), Number(loc?.locY));
}

function release(owner) {
    registry.release(String(owner));
}

function releaseStates() {
    registry.releaseStates();
}

function ensureBuilt(town) {
    if (registry.isTownBuilt(town)) return;
    const Geo = invoke('GameServer/Geodata/GeodataEngine');
    const Placement = invoke('GameServer/Bot/Population/ActivationPlacement');
    const rowZ = PLAZAS[town].locZ;
    const raw = loadAddon().botShopPlacesCandidates(town);
    const surviving = new Int32Array((raw.length / 2) * 3);
    let count = 0;
    for (let i = 0; i < raw.length; i += 2) {
        const locX = raw[i];
        const locY = raw[i + 1];
        const locZ = Geo.getHeight(locX, locY, rowZ);
        const loc = { locX, locY, locZ };
        if (Geo.hasGeo(locX, locY) && !Placement.resolve({ loc }, { keepStoreLocation: true, storeLoc: loc })) continue;
        const o = count * 3;
        surviving[o] = locX;
        surviving[o + 1] = locY;
        surviving[o + 2] = locZ;
        count++;
    }
    registry.initTown(town, surviving.subarray(0, count * 3));
    const configs = invoke('GameServer/Bot/MerchantStoreConfigs');
    for (const [name, store] of Object.entries(configs)) {
        if (store && store.town === town) occupy(`static:${name}`, store.town, store);
    }
}

function take(town, owner) {
    if (!hasPlaza(town)) return null;
    const key = String(town);
    ensureBuilt(key);
    return registry.take(key, String(owner)) ?? null;
}

function places(town) {
    if (!hasPlaza(town)) return [];
    const key = String(town);
    ensureBuilt(key);
    return registry.places(key);
}

function freeCount(town) {
    if (!hasPlaza(town)) return 0;
    const key = String(town);
    ensureBuilt(key);
    return registry.freeCount(key);
}

const stateOwner = (characterId) => `state:${Number(characterId)}`;
const afkOwner = (ownerId) => `afk:${Number(ownerId)}`;

function syncState(characterId, state = {}) {
    const owner = stateOwner(characterId);
    const craftShop = state?.activity === 'crafting' ? state.stats?.craftShop : null;
    if (!craftShop?.town) {
        registry.release(owner);
        return;
    }
    const loc = craftShop.loc || state.loc;
    registry.syncState(owner, String(craftShop.town), Number(loc?.locX), Number(loc?.locY));
}

const fullReason = (town) => `plaza_full:${town}`;
const _resetForTests = () => { registry.reset(); };

module.exports = {
    SPACING,
    PLAZAS,
    SHOP_TOWNS,
    afkOwner,
    fillCenter,
    freeCount,
    fullReason,
    hasPlaza,
    isOnSquare,
    isStallArea,
    occupy,
    places,
    release,
    releaseStates,
    stallBounds,
    stateOwner,
    syncState,
    take,
    _resetForTests
};
