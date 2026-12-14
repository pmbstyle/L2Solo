const { isMainThread } = require('node:worker_threads');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botHealingPotionConstants',
    'botHealingPotionPurchaseId',
    'botHealingPotionKeptAmounts',
    'botHealingPotionLocalNpcPrice',
    'botHealingPotionRestockPlan',
    'botHealingPotionSelectPotion',
    'botHealingPotionColdEffectFor'
])();
const ConsumableRestock = invoke('GameServer/Inventory/ConsumableRestock');
const PurchaseFunding = invoke('GameServer/Bot/Economy/PurchaseFunding');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const StaticMerchantPricing = invoke('GameServer/Bot/Economy/StaticMerchantPricing');
const C4ItemSkills = invoke('GameServer/Items/C4ItemSkills');
const EffectStore = invoke('GameServer/Effects/EffectStore');

const CONSTS = addon.botHealingPotionConstants();
const POTIONS = Object.freeze(CONSTS.potions.map((p) => Object.freeze({
    selfId: p.selfId, name: p.name, heal: p.heal, hot: p.hot, effect: p.effect ?? null
})));
const POTION_IDS = Object.freeze(POTIONS.map((p) => p.selfId));
const HOT_EFFECT_KEYS = Object.freeze(POTIONS.filter((p) => p.hot).map((p) => p.effect));
const {
    desiredHpRatio: DESIRED_HP_RATIO,
    meleeUseHpRatio: MELEE_USE_HP_RATIO,
    rangedUseHpRatio: RANGED_USE_HP_RATIO,
    quickUseHpRatio: QUICK_USE_HP_RATIO,
    hotTicks: HOT_TICKS,
    hotTickMs: HOT_TICK_MS,
    hotMs: HOT_MS
} = CONSTS;

const POTION_BY_ID = new Map(POTIONS.map((p, idx) => [p.selfId, { potion: p, idx }]));
const detailsFor = (selfId) => POTION_BY_ID.get(Number(selfId))?.potion || null;
const roleFor = (value) => (typeof value === 'string' ? value : BotRoles.inferRole(value));
function useThreshold(value) {
    const role = roleFor(value);
    return BotRoles.isRanged(role) || role === 'healer' || (typeof value !== 'string' && BotRoles.shouldRestForMana(value))
        ? RANGED_USE_HP_RATIO : MELEE_USE_HP_RATIO;
}

function targetAmountFor(value) {
    const Economy = invoke('GameServer/Bot/Economy/EconomyContext');
    return Economy.keptTargets(value?.backpack ? Economy.stateForActor(value) : value).potions.target;
}

const purchaseQuotes = new Map();
function purchasePotionFor(value) {
    const selfId = addon.botHealingPotionPurchaseId(Number(value?.fetchLevel?.() ?? value?.level ?? 1) || 1);
    const price = StaticMerchantPricing.botBuyPrice(selfId);
    const held = purchaseQuotes.get(selfId);
    if (held?.price === price) return held;
    const quote = Object.freeze({ ...detailsFor(selfId), price });
    purchaseQuotes.set(selfId, quote);
    return quote;
}

function operationalReserve(value) {
    return PurchaseFunding.operatingReserve(value?.backpack
        ? invoke('GameServer/Bot/Economy/EconomyContext').stateForActor(value, value.session) : value);
}

const inventoryRows = (inventory = {}) => (Array.isArray(inventory) ? inventory : Object.values(inventory || {}));

function amountInInventory(inventory, selfId) {
    const row = inventoryRows(inventory).find((item) => Number(item?.selfId) === Number(selfId));
    return Math.max(0, Number(row?.amount || 0));
}

function actorAmount(actor, selfId) {
    return Math.max(0, Number(actor?.backpack?.fetchItemFromSelfId?.(selfId)?.fetchAmount?.() || 0));
}

function heldAmount(value, inventory, selfId) {
    if (!inventory) return actorAmount(value, selfId);
    return Array.isArray(inventory)
        ? amountInInventory(inventory, selfId)
        : Math.max(0, Number(inventory[String(selfId)]?.amount || 0));
}

function amountsMap(value, options = {}, includeEmergency = false) {
    const inventory = options.inventory || value?.inventory;
    const rows = addon.botHealingPotionKeptAmounts(
        purchasePotionFor(value).selfId,
        Math.max(0, Number(options.targetAmount ?? targetAmountFor(value)) || 0),
        POTION_IDS.map((id) => heldAmount(value, inventory, id)),
        includeEmergency
    );
    const out = {};
    for (const row of rows) out[row.selfId] = row.amount;
    return out;
}

const stockAmounts = (value, options = {}) => amountsMap(value, options, false);
const keptAmounts = (value, options = {}) => amountsMap(value, options, true);

function localNpcPrice(potion, town) {
    if (!town) return 0;
    const offers = invoke('GameServer/Bot/Economy/MarketOpportunity').npcOffers(potion.selfId, town)
        .map((o) => ({ available: o.available !== false, price: Number(o.price || 0) }));
    return offers.length ? addon.botHealingPotionLocalNpcPrice(offers) : 0;
}

function restockPlan(value, options = {}) {
    const potion = options.potion || purchasePotionFor(value);
    const Economy = invoke('GameServer/Bot/Economy/EconomyContext');
    const state = value?.backpack ? Economy.stateForActor(value) : value;
    const context = options.context || (isMainThread || options.targetAmount !== undefined ? Economy.keptKit(state) : Economy.forState(state));
    const { row: stock, estimate } = Economy.visitStock(context, options.kit, 'potions');
    const targetAmount = Math.max(0, Number(options.targetAmount ?? stock.target) || 0);
    const currentAmount = options.inventory
        ? amountInInventory(options.inventory, potion.selfId)
        : value?.inventory ? amountInInventory(value.inventory, potion.selfId) : actorAmount(value, potion.selfId);
    const stockAmount = Object.values(stockAmounts(value, { inventory: options.inventory, targetAmount }))
        .reduce((sum, amount) => sum + amount, 0);
    const adena = Math.max(0, Number(options.adena ?? value?.adena
        ?? value?.backpack?.fetchItemFromSelfId?.(57)?.fetchAmount?.() ?? 0));
    const unitPrice = Math.max(0, Number(options.unitPrice ?? potion.price) || 0);
    const reserve = Math.max(0, Number(options.reserve ?? context.refillReserve) || 0);
    const wish = context.network?.queue?.find((row) => Number(row.object?.itemId) === Number(potion.selfId));
    const fundedState = context.statsPacket ? { ...state, stats: { ...state.stats, money: context.statsPacket.money } } : state;
    const allowance = PurchaseFunding.stockAllowance(
        fundedState, wish, potion.selfId,
        PurchaseFunding.survivalTranche(context, potion.selfId, unitPrice),
        PurchaseFunding.quoteScale(estimate, unitPrice)
    );
    const math = addon.botHealingPotionRestockPlan(targetAmount, currentAmount, stockAmount, adena, unitPrice, reserve, Number(allowance));
    return { potion, ...math };
}

function purchaseLine(plan) {
    return {
        selfId: plan.potion.selfId, name: plan.potion.name, currentAmount: plan.currentAmount,
        amount: plan.amount, unitPrice: plan.unitPrice, cost: plan.cost, adena: plan.adena
    };
}

function purchaseActorRestock(actor, options = {}) {
    if (!actor?.backpack || typeof actor.fetchId !== 'function') {
        return Promise.resolve({ ok: false, reason: 'missing_actor' });
    }
    const plan = restockPlan(actor, options);
    if (!plan.needed) return Promise.resolve({ ok: true, changed: false, ...plan });
    if (!plan.affordable) return Promise.resolve({ ok: false, reason: 'wallet_reserve', ...plan });
    return ConsumableRestock.buyForActor(actor, purchaseLine(plan)).then((bought) => (bought.ok
        ? { ok: true, changed: true, ...plan, nextAdena: bought.nextAdena, nextAmount: bought.nextAmount }
        : { ok: false, reason: bought.reason, ...plan }));
}

const activePotionHot = (actor) => EffectStore.list(actor).some((effect) => HOT_EFFECT_KEYS.includes(effect.key));

function targetAlive(target) {
    if (!target) return false;
    if (typeof target.isDead === 'function' && target.isDead()) return false;
    if (target.state?.fetchDead?.()) return false;
    return Number(target.fetchHp?.() ?? target.hp ?? 1) > 0;
}

function heldPotionCounts(inventory) {
    const counts = [0, 0, 0, 0, 0];
    if (!inventory) return counts;
    let seen = 0;
    if (Array.isArray(inventory)) {
        for (let i = 0; i < inventory.length; i++) {
            const item = inventory[i], entry = POTION_BY_ID.get(Number(item?.selfId));
            if (entry && !(seen & (1 << entry.idx))) {
                seen |= 1 << entry.idx;
                counts[entry.idx] = Math.max(0, Number(item.amount || 0));
            }
        }
        return counts;
    }
    for (const key in inventory) {
        if (!Object.hasOwn(inventory, key)) continue;
        const item = inventory[key], entry = POTION_BY_ID.get(Number(item?.selfId));
        if (entry && !(seen & (1 << entry.idx))) {
            seen |= 1 << entry.idx;
            counts[entry.idx] = Math.max(0, Number(item.amount || 0));
        }
    }
    return counts;
}

function selectPotion(inventory, hp, maxHp, roleOrActor, options = {}) {
    const safeMaxHp = Math.max(1, Number(maxHp || hp || 1));
    const safeHp = Math.max(0, Number(hp || 0));
    const hpRatio = safeHp / safeMaxHp;
    let role = '', shouldRest = false;
    if (!options.dangerMoment) {
        if (options.pvp) {
            if (hpRatio > DESIRED_HP_RATIO) return null;
        } else {
            if (hpRatio > MELEE_USE_HP_RATIO) return null;
            role = roleFor(roleOrActor);
            if (BotRoles.isRanged(role) || role === 'healer') {
                if (hpRatio > RANGED_USE_HP_RATIO) return null;
            } else {
                shouldRest = Boolean(typeof roleOrActor !== 'string' && BotRoles.shouldRestForMana(roleOrActor));
                if (hpRatio > (shouldRest ? RANGED_USE_HP_RATIO : MELEE_USE_HP_RATIO)) return null;
            }
        }
    }
    const counts = heldPotionCounts(inventory);
    if (!(counts[0] > 0 || counts[1] > 0 || counts[2] > 0 || counts[3] > 0 || counts[4] > 0)) return null;
    const idx = addon.botHealingPotionSelectPotion(
        counts, safeHp, safeMaxHp, role, shouldRest,
        Boolean(options.dangerMoment), Boolean(options.pvp), Boolean(options.activeHot)
    );
    return idx === undefined || idx === null ? null : POTIONS[idx];
}

function actorInventory(actor) {
    return (actor?.backpack?.fetchItems?.() || []).map((item) => ({
        selfId: Number(item.fetchSelfId?.() || 0),
        amount: Number(item.fetchAmount?.() || 0),
        objectId: Number(item.fetchId?.() || 0),
        source: item
    }));
}

function drinkFromBag(session, actor, potion, inventory) {
    const item = inventory.find((entry) => entry.selfId === potion.selfId && entry.amount > 0);
    if (!item?.objectId) return false;
    const itemSkill = C4ItemSkills.resolve(potion.selfId);
    const skill = itemSkill && actor.backpack.buildItemSkill?.(itemSkill);
    if (!skill || actor.canUseSkill?.(skill) === false) return false;
    actor.backpack.useItem(session, item.objectId);
    return true;
}

function tryUseInCombat(session, actor, target, options = {}) {
    if (!session || !actor || !targetAlive(target) || actor.state?.fetchDead?.()) return null;
    const activeHot = activePotionHot(actor);
    if (actor.state?.fetchCasts?.() || (activeHot && !options.pvp)) return null;
    const targetId = Number(target.fetchId?.() ?? target.id ?? 0);
    if (!options.dangerMoment && !options.pvp && session.dangerMoment?.targetId === targetId) return null;
    const inventory = options.inventory || actorInventory(actor);
    const potion = selectPotion(inventory, actor.fetchHp?.(), actor.fetchMaxHp?.(), actor, { ...options, activeHot });
    if (!potion || !drinkFromBag(session, actor, potion, inventory)) return null;
    session.lastCombatDecision = {
        action: 'use_healing_potion',
        reason: options.dangerMoment ? 'danger_moment' : 'low_hp_active_combat',
        role: roleFor(options.role || actor),
        itemId: potion.selfId,
        itemName: potion.name,
        hp: Number(actor.fetchHp?.() || 0),
        maxHp: Number(actor.fetchMaxHp?.() || 0),
        targetId: targetId || null,
        at: Date.now()
    };
    return potion;
}

function debitColdPotion(inventory, potion) {
    const key = Object.keys(inventory || {}).find((entryKey) => (
        Number(inventory[entryKey]?.selfId ?? entryKey) === potion.selfId
        && Number(inventory[entryKey]?.amount || 0) > 0
    ));
    if (key === undefined) return false;
    inventory[key] = { ...inventory[key], amount: Math.max(0, Number(inventory[key].amount || 0) - 1) };
    return true;
}

function consumeColdPotion(inventory, hp, maxHp, roleOrActor, options = {}) {
    const potion = selectPotion(inventory, hp, maxHp, roleOrActor, options);
    return potion && debitColdPotion(inventory, potion) ? potion : null;
}

function coldEffectFor(potion, usedAt = 0) {
    if (!potion) return null;
    const entry = POTION_BY_ID.get(Number(potion.selfId));
    if (entry) {
        const res = addon.botHealingPotionColdEffectFor(entry.idx, Number(usedAt || 0));
        return res ? { immediateHeal: res.immediateHeal, hot: res.hot ?? null } : null;
    }
    if (!potion.hot) return { immediateHeal: potion.heal, hot: null };
    return { immediateHeal: 0, hot: { heal: potion.heal / HOT_TICKS, remaining: HOT_TICKS, intervalMs: HOT_TICK_MS, nextAt: Number(usedAt || 0) + HOT_TICK_MS } };
}

function coldPurchasePatch(state, options = {}) {
    const plan = restockPlan(state, { ...options, inventory: state?.inventory || {} });
    return plan.affordable ? ConsumableRestock.coldPatch(state, purchaseLine(plan)) : null;
}

module.exports = {
    DESIRED_HP_RATIO, HOT_EFFECT_KEYS, HOT_MS, MELEE_USE_HP_RATIO, POTIONS, POTION_IDS,
    QUICK_USE_HP_RATIO, RANGED_USE_HP_RATIO, activePotionHot, actorInventory, amountInInventory,
    coldEffectFor, coldPurchasePatch, consumeColdPotion, debitColdPotion, drinkFromBag, heldAmount,
    operationalReserve, purchaseActorRestock, purchasePotionFor, restockPlan, stockAmounts,
    keptAmounts, localNpcPrice, selectPotion, targetAmountFor, tryUseInCombat, useThreshold
};
