'use strict';

const NpcObjectIndex = require('../NpcObjectIndex');
const NpcShopBuyLists = invoke('GameServer/World/Generics/NpcShopBuyLists');
const NpcExchangeShopLists = require('./NpcExchangeShopLists');

const MERCHANT_INTERACTION_RADIUS = 300;

function isMerchantNpcSelfId(selfId) {
    const id = Number(selfId || 0);
    if (!id) return false;
    return NpcShopBuyLists.fetchForNpc(id).length > 0
        || NpcExchangeShopLists.fetchForNpc(id).length > 0;
}

function hasBlockedShopState(session, actor) {
    if (!session || !actor || !actor.backpack) return true;
    if (session.actor !== actor || session.characterLeaving) return true;
    if (actor.isDead?.() || actor.state?.fetchDead?.()) return true;
    if (session.activeTrade || session.trade || session.botTrade) return true;
    if (Number(actor.fetchPrivateStoreType?.() || 0) !== 0) return true;
    if (session.activeEnchantItem) return true;
    return false;
}

function isNpcWithinRadius(actor, npc, radius = MERCHANT_INTERACTION_RADIUS) {
    if (!actor || !npc) return false;
    const dx = Number(actor.fetchLocX?.()) - Number(npc.fetchLocX?.());
    const dy = Number(actor.fetchLocY?.()) - Number(npc.fetchLocY?.());
    const dz = Math.abs(Number(actor.fetchLocZ?.() ?? 0) - Number(npc.fetchLocZ?.() ?? 0));
    return Number.isFinite(dx) && Number.isFinite(dy) && Number.isFinite(dz)
        && ((dx * dx) + (dy * dy)) <= (radius * radius)
        && dz <= radius;
}

function hasSpatialGrid(world) {
    const grid = world?.npc?.grid;
    if (!grid || typeof world?.fetchNpcsInRadius !== 'function') return false;
    for (const key in grid) {
        if (Object.prototype.hasOwnProperty.call(grid, key)) return true;
    }
    return false;
}

function hasNearbyMerchant(actor, radius = MERCHANT_INTERACTION_RADIUS) {
    if (!actor) return false;
    const locX = Number(actor.fetchLocX?.());
    const locY = Number(actor.fetchLocY?.());
    if (!Number.isFinite(locX) || !Number.isFinite(locY)) return false;
    const world = invoke('GameServer/World/World');
    const candidates = hasSpatialGrid(world)
        ? world.fetchNpcsInRadius(locX, locY, radius)
        : (world?.npc?.spawns || []);
    for (let i = 0; i < candidates.length; i += 1) {
        const npc = candidates[i];
        if (!npc || npc.isDead?.()) continue;
        if (!isMerchantNpcSelfId(npc.fetchSelfId?.())) continue;
        if (isNpcWithinRadius(actor, npc, radius)) return true;
    }
    return false;
}

function isNearbyNpcTalk(session, actor, talk = session?.activeNpcTalk, { requireMerchant = false } = {}) {
    if (!session || !actor || !talk || session.activeNpcTalk !== talk) return false;
    const selfId = Number(talk.selfId || 0);
    if (!selfId) return false;
    if (requireMerchant && !isMerchantNpcSelfId(selfId)) return false;
    const world = invoke('GameServer/World/World');
    const npc = NpcObjectIndex.find(world, Number(talk.objectId));
    if (!npc || Number(npc.fetchSelfId?.()) !== selfId || npc.isDead?.()) return false;
    return isNpcWithinRadius(actor, npc, MERCHANT_INTERACTION_RADIUS);
}

module.exports = {
    MERCHANT_INTERACTION_RADIUS,
    isMerchantNpcSelfId,
    hasBlockedShopState,
    hasNearbyMerchant,
    isNearbyNpcTalk
};
