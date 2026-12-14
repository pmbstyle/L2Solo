'use strict';

const ItemIndex = require('../../Item/ItemTemplateIndex');
const InventoryLimits = require('../../Inventory/InventoryLimits');
const ArrowStock = require('../../Inventory/ArrowStock');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botSurvivalFloorConstants',
    'botSurvivalFloorWeightPenalty',
    'botSurvivalFloorLoadLimit',
    'botSurvivalFloorEvaluate',
    'botSurvivalFloorStateInventory',
    'botSurvivalFloorCastCost',
    'botSurvivalFloorBagMarks'
])();
const { firstWeightStep: FIRST_WEIGHT_STEP, soloBagSlots: SOLO_BAG_SLOTS } = addon.botSurvivalFloorConstants();
const actorBags = new WeakMap();
const actorRetries = new WeakMap();
const inventoryLimit = InventoryLimits.capacity;
const weightPenalty = (load, maximum) => addon.botSurvivalFloorWeightPenalty(Number(load) || 0, Number(maximum) || 0);
const loadLimit = (maximum) => addon.botSurvivalFloorLoadLimit(typeof maximum === 'number' ? maximum : Number(maximum));

function evaluate({ dead = false, hp, mp, manaRequired = false, castCosts = [], slots = 0,
    slotLimit = 80, load = 0, maxLoad = 0 } = {}) {
    return addon.botSurvivalFloorEvaluate({
        dead: Boolean(dead),
        hp: hp === undefined ? Number.NaN : Number(hp),
        mp: mp === undefined ? Number.NaN : Number(mp),
        manaRequired: Boolean(manaRequired),
        castCosts: Array.isArray(castCosts) ? castCosts.map(Number) : [],
        slots: Number(slots),
        slotLimit: Number(slotLimit),
        load: Number(load),
        maxLoad: Number(maxLoad)
    }) ?? null;
}

function stateInventory(state, items = []) {
    const entries = state?.inventory ? Object.values(state.inventory) : [];
    if (!entries.length) return { slots: 0, load: 0 };
    return addon.botSurvivalFloorStateInventory(entries.map((item) => {
        const template = ItemIndex.find(items, Number(item?.selfId));
        return {
            amount: Number(item?.amount || 0),
            stackableFalse: (item?.stackable ?? template?.etc?.stackable) === false,
            instancesLen: Array.isArray(item?.instances) ? item.instances.length : undefined,
            mass: Number(template?.template?.mass ?? item?.mass ?? 0)
        };
    }));
}

function stateCastCosts(state, profile, timestamp) {
    const Profile = invoke('GameServer/Bot/Population/ColdCombatProfile');
    const Rules = invoke('GameServer/Skills/C4SkillRules');
    let sources = null;
    const multiplier = (stat) => Profile.statMultiplier(profile, stat, timestamp,
        sources ||= Profile.fightSources(profile, timestamp).sources);
    return Profile.offensiveSkills(profile).filter((skill) => {
        const semantic = Rules.resolveCached(skill);
        return Number(state.stats?.coldCombat?.cooldowns?.[skill.selfId] || 0) <= timestamp
            && Number(skill.hp || 0) < Number(state.vitals?.hp ?? profile.maxHp)
            && (!semantic.requires?.charges || Number(state.stats?.coldCombat?.charges || 0) >= Number(semantic.requires.charges));
    }).map((skill) => {
        const stat = skill.spell ? 'magicalMpConsumeMul' : 'physicalMpConsumeMul';
        const equipment = skill.spell ? 'magicalMpConsumeRateMul' : 'physicalMpConsumeRateMul';
        return addon.botSurvivalFloorCastCost(Number(skill.mp || 0), multiplier(stat), multiplier(equipment));
    });
}

function saleRetryWaits(floor, state, timestamp, bag = state, asState = () => bag,
    holds = () => invoke('GameServer/Bot/Economy/ItemDisposition').saleRetryHolds({ ...asState(), stats: state.stats })) {
    return floor?.reason === 'overweight' && floor.weightPenalty === 1
        && state?.stats?.marketSellSeen && typeof invoke === 'function' && holds()
        && !(ArrowStock.unused(bag).length > 0
            && invoke('GameServer/Bot/Economy/ItemDisposition').unusedArrowCandidates(asState()).length > 0) ? null : floor;
}

function forState(state, timestamp = Date.now(), inputs = null) {
    if (!state) return null;
    if (state.activity === 'dead' || Number(state.vitals?.hp) <= 0) return { reason: 'dead', action: 'revive' };
    if (inputs || typeof invoke !== 'function') {
        return saleRetryWaits(evaluate({ hp: state.vitals?.hp, mp: state.vitals?.mp, ...stateInventory(state, inputs?.items),
            slotLimit: InventoryLimits.forState(state, inputs || {}), ...inputs }), state, timestamp);
    }
    const Profile = invoke('GameServer/Bot/Population/ColdCombatProfile');
    const Roles = invoke('GameServer/Bot/AI/BotRoles');
    const profile = Profile.profileFor(state, timestamp);
    const manaRequired = Roles.shouldRestForMana(state);
    return saleRetryWaits(evaluate({ hp: state.vitals?.hp, mp: state.vitals?.mp ?? profile.maxMp,
        manaRequired, castCosts: manaRequired ? stateCastCosts(state, profile, timestamp) : [],
        ...stateInventory(state, invoke('GameServer/DataCache').items),
        slotLimit: InventoryLimits.forState(state, profile), maxLoad: profile.maxLoad }), state, timestamp);
}

function bagLoad(state, kitHashes = null) {
    const Profile = invoke('GameServer/Bot/Population/ColdCombatProfile');
    const items = invoke('GameServer/DataCache').items;
    const profile = Profile.profileFor(state, 0, kitHashes ? { kitHashes } : {});
    return { ...stateInventory(state, items), slotLimit: InventoryLimits.forState(state, profile), maxLoad: profile.maxLoad };
}

function bagFor(state, timestamp = Date.now()) {
    if (!state) return null;
    return saleRetryWaits(evaluate({ dead: state.activity === 'dead', hp: state.vitals?.hp, ...bagLoad(state) }), state, timestamp);
}

function bagFloor(state, kitHashes = null) {
    return state ? evaluate(bagLoad(state, kitHashes)) : null;
}

function actorInventory(actor) {
    const backpack = actor.backpack;
    if (!backpack) return { slots: 0, load: 0 };
    const items = backpack.fetchItems?.() || [];
    const revision = Number(backpack.inventoryRevision || 0);
    const cached = actorBags.get(backpack);
    if (cached?.items === items && cached.count === items.length && cached.revision === revision) return cached;
    invoke('GameServer/Model/Item').bindInventory(backpack, items);
    const bag = { items, count: items.length, revision, slots: items.length, load: backpack.fetchTotalLoad?.() || 0 };
    actorBags.set(backpack, bag);
    return bag;
}

function bagMarks(actor) {
    const bag = actorInventory(actor);
    return addon.botSurvivalFloorBagMarks(bag.slots, bag.load, InventoryLimits.forActor(actor), actor.fetchMaxLoad?.() || 0);
}

function actorRetryHolds(actor, state) {
    const bag = actorInventory(actor), seen = state?.stats?.marketSellSeen, held = actorRetries.get(actor.backpack);
    if (held?.items === bag.items && held.count === bag.count && held.revision === bag.revision && held.seen === seen) return held.holds;
    const holds = invoke('GameServer/Bot/Economy/ItemDisposition').saleRetryHolds({
        ...invoke('GameServer/Bot/Economy/MarketListingPolicy').actorState({ actor, coldLifeState: state }), stats: state.stats });
    actorRetries.set(actor.backpack, { items: bag.items, count: bag.count, revision: bag.revision, seen, holds });
    return holds;
}

function forActor(actor, state = null, timestamp = Date.now()) {
    if (!actor) return null;
    const Attack = invoke('GameServer/Actor/Attack');
    const Roles = invoke('GameServer/Bot/AI/BotRoles');
    const manaRequired = Roles.shouldRestForMana(actor);
    const mask = manaRequired ? Attack.weaponMaskFor(actor) : 0;
    const costs = !manaRequired ? [] : (actor.skillset?.fetchSkills?.() || []).filter((skill) => {
        const semantic = skill.fetchSemantic?.() || {};
        return !skill.fetchPassive?.() && semantic.target === 'enemy' && !semantic.notUsedInC4
            && (!semantic.requires?.weaponsAllowed || (Number(semantic.requires.weaponsAllowed) & mask) !== 0)
            && Number(semantic.requires?.charges || 0) <= Number(actor.fetchCharges?.() || 0)
            && (!actor.canUseSkill || actor.canUseSkill(skill))
            && Number(skill.fetchConsumedHp?.() || 0) < Number(actor.fetchHp?.());
    }).map((skill) => Attack.prototype.skillMpCost(actor, skill));
    return saleRetryWaits(evaluate({ dead: actor.isDead?.() === true, hp: actor.fetchHp?.(), mp: actor.fetchMp?.(),
        manaRequired, castCosts: costs,
        ...actorInventory(actor), slotLimit: InventoryLimits.forActor(actor), maxLoad: actor.fetchMaxLoad?.() || 0 }),
    state, timestamp, actor, () => invoke('GameServer/Bot/Economy/MarketListingPolicy').actorState({ actor, coldLifeState: state }),
    () => actorRetryHolds(actor, state));
}

module.exports = { evaluate, forState, bagFor, bagFloor, forActor, bagMarks, stateInventory, inventoryLimit, weightPenalty, loadLimit, FIRST_WEIGHT_STEP, SOLO_BAG_SLOTS };
