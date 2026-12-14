'use strict';
// Version 1 of the board command's typed root certificate. Thin JS facade over Rust `l2-napi`.
const Funding = require('./PurchaseFunding');
const Packet = require('./StatsPacket');
const { admits } = require('./OfferQuery');
const native = require('../../../NativeAddon').createRequiredLoader([
    'botEcoTradeRootTuple', 'botEcoTradeRootKey', 'botEcoTradeDecode', 'botEcoTradeEncode',
    'botEcoTradeIsNativeSource', 'botEcoTradeNpcOwnsPurchase', 'botEcoTradePurchaseWorth',
    'botEcoTradeShotRecipeCap', 'botEcoTradeMeetingTerms', 'botEcoTradeWatchRows',
    'botEcoTradePreparedProject', 'botEcoTradeMergeRetainedProjects', 'botEcoTradeMeetingPurchase'
]);
let ClanCraftingPolicyMod = null;
const toU32 = v => (Number.isSafeInteger(Number(v)) && Number(v) >= 0 && Number(v) <= 0xffffffff ? Number(v) : 0);
const toLimit = v => {
    if (v === undefined) return 0xffffffff;
    const n = Number(v);
    if (n === Infinity || n > 0xffffffff) return 0xffffffff;
    return Number.isFinite(n) && n >= 1 ? Math.trunc(n) : 0;
};
const isNativeSource = source => native().botEcoTradeIsNativeSource(String(source || ''));
const rootTuple = key => native().botEcoTradeRootTuple(String(key));
const rootKey = (kind, a, b) => native().botEcoTradeRootKey(Number(kind), Number(a), Number(b));
const purchaseWorth = (intent, moneyPrice) => native().botEcoTradePurchaseWorth(
    intent?.key ? String(intent.key) : undefined, Number(intent?.valueHours), Number(intent?.amount), Number(intent?.worth), Number(moneyPrice));
const decode = row => { if (!Array.isArray(row)) throw Error('trade_intent_invalid_certificate'); return native().botEcoTradeDecode(row.map(v => (typeof v === 'number' ? v : NaN))); };
const encode = row => native().botEcoTradeEncode({
    itemId: Number(row.itemId ?? row.selfId), amount: Number(row.amount ?? row.count), price: Number(row.price),
    key: String(row.key), recipeId: Number(row.recipeId || 0), valueHours: Number(row.valueHours), valueRate: Number(row.valueRate)
});
function npcOwnsPurchase(economy, selfId) {
    const id = Number(selfId), plan = economy?.network?.plans?.get?.(`item:${id}`);
    return Boolean(plan && Array.isArray(economy?.watchList)) && native().botEcoTradeNpcOwnsPurchase(Boolean(economy.intentPending),
        plan.sourceType != null ? String(plan.sourceType) : undefined, plan.quoted === true, plan.executable === true,
        economy.watchList.map(r => toU32(r.itemId)), toU32(id));
}
function shotRecipeCap(state, selfId, spendable = Infinity) {
    const id = Number(selfId), wanted = state?.stats?.shotRecipeDemand;
    if (!Number.isSafeInteger(id) || id < 1 || Number(wanted?.itemId) !== id || !Number.isFinite(wanted.maxSpend)) return Infinity;
    const recipe = require('../../Items/C4RecipeItems').resolveByRecipeId(Number(wanted.recipeId));
    return recipe ? native().botEcoTradeShotRecipeCap(
        { itemId: toU32(wanted.itemId), recipeId: toU32(wanted.recipeId), maxSpend: Number(wanted.maxSpend), batches: Number(wanted.batches || 0), inputCash: Number(wanted.inputCash ?? -1) },
        { recipeId: toU32(recipe.recipeId), recipeItemId: toU32(recipe.recipeItemId), productId: toU32(recipe.productId), productCount: Number(recipe.productCount || 0) },
        toU32(id), Number(spendable)) : Infinity;
}
function meetingTerms(lines, side) {
    if (typeof side !== 'number' || !Number.isSafeInteger(side)) return { r: Infinity };
    const mapped = (lines || []).filter(l => typeof l?.payer === 'number' && Number.isSafeInteger(l.payer)).map(l => ({
        payer: l.payer, certificate: Array.isArray(l.certificate) ? l.certificate.map(v => (typeof v === 'number' ? v : NaN)) : undefined
    }));
    const res = native().botEcoTradeMeetingTerms(mapped, side);
    return res.root != null ? { r: res.r, root: res.root } : { r: res.r };
}
const fromNativeRow = r => ({
    itemId: r.itemId, amount: r.amount, worth: r.worth, ...(r.kind != null ? { kind: r.kind } : {}),
    key: r.key, recipeId: r.recipeId, valueHours: r.valueHours, valueRate: r.valueRate,
    ...(r.quote != null ? { quote: r.quote } : {}), ...(r.retainedProject === true ? { retainedProject: true } : {}),
    ...(r.shotRecipeInvestment === true ? { shotRecipeInvestment: true } : {})
});
const toNativeRow = r => ({
    itemId: toU32(r.itemId), amount: Number(r.amount), worth: Number(r.worth),
    kind: r.kind != null ? String(r.kind) : undefined, key: String(r.key || ''), recipeId: Number(r.recipeId || 0),
    valueHours: Number(r.valueHours), valueRate: Number(r.valueRate),
    quote: r.quote ? { price: Number(r.quote.price), town: String(r.quote.town || ''), amount: Number(r.quote.amount) } : undefined,
    retainedProject: r.retainedProject === true ? true : undefined, shotRecipeInvestment: r.shotRecipeInvestment === true ? true : undefined
});
function flattenQueue(queue, worth) {
    const nodes = [], seen = new Map(), worthIds = new Set();
    const collectId = key => {
        if (typeof key === 'string' && key.startsWith('item:')) {
            const id = Number(key.slice(5).trim());
            if (Number.isSafeInteger(id) && id > 0 && id <= 0xffffffff) worthIds.add(id);
        }
    };
    const addNode = plan => {
        if (!plan || typeof plan !== 'object') return undefined;
        if (seen.has(plan)) return seen.get(plan);
        const idx = nodes.length; nodes.push(null); seen.set(plan, idx);
        const reqs = (plan.requirements || []).map(r => (collectId(r.key), { key: String(r.key || ''), amount: Number(r.amount || 0), planIdx: addNode(r.plan) }));
        nodes[idx] = { missingAmount: Number(plan.missingAmount || 0), kind: String(plan.kind || ''),
            sourceType: plan.sourceType != null ? String(plan.sourceType) : undefined, quoted: plan.quoted === true, executable: plan.executable === true,
            unitPrice: Number(plan.unitPrice || 0), availableUnits: Number(plan.availableUnits), town: plan.town != null ? String(plan.town) : undefined,
            recipeId: Number(plan.recipeId || 0), keyInputs: Array.isArray(plan.keyInputs) ? plan.keyInputs.map(String) : [],
            requirements: reqs, executionIdx: addNode(plan.execution), intentionPathIdx: addNode(plan.intentionPath) };
        return idx;
    };
    const mapped = (queue || []).map(w => (collectId(w.key), {
        key: String(w.key || ''), hasObjectTarget: Boolean(w.object?.itemId || w.object?.materials),
        objectItemId: w.object?.itemId != null ? toU32(w.object.itemId) || undefined : undefined,
        objectKind: w.object?.kind != null ? String(w.object.kind) : undefined, objectAmount: Number(w.object?.amount || 0),
        valueHours: Number(w.valueHours || 0), ratio: Number(w.ratio || 0), funded: w.funded === true, supported: w.supported !== false,
        resolved: w.resolved !== false, price: Number(w.price || 0), reserved: Number(w.reserved || 0), planIdx: addNode(w.plan)
    }));
    return { queue: mapped, nodes, worthList: typeof worth === 'function' ? [...worthIds].map(itemId => ({ itemId, worth: Number(worth(itemId)) })) : [] };
}
const toNetSnapshot = (network, queue) => ({
    quantityPrepared: network.quantityPrepared === true, moneyPrice: Number(network.moneyPrice || 0), hourAdena: Number(network.hourAdena || 0), queue,
    gap: network.gap ? { key: network.gap.key ? String(network.gap.key) : '', itemId: toU32(network.gap.object?.itemId),
        supported: true, resolved: true, funded: false, ratio: Number(network.gap.ratio || 0), price: Number(network.gap.price || 0), reserved: Number(network.gap.reserved || 0) } : undefined,
    activity: network.activity ? { kind: String(network.activity.kind || ''), activity: String(network.activity.activity || ''),
        sourceType: network.activity.sourceType != null ? String(network.activity.sourceType) : undefined,
        quoted: network.activity.quoted === true, executable: network.activity.executable === true, itemId: toU32(network.activity.itemId),
        town: network.activity.town != null ? String(network.activity.town) : undefined, amount: Number(network.activity.amount || 0),
        unitPrice: Number(network.activity.unitPrice || 0), availableUnits: Number(network.activity.availableUnits || 0),
        valueHours: Number(network.activity.valueHours || 0), rootKey: String(network.activity.rootKey || '') } : undefined
});
function watchRows(queue, worth, rowOf = null) {
    const { queue: mapped, nodes, worthList } = flattenQueue(queue, worth);
    const rows = native().botEcoTradeWatchRows(mapped, nodes, worthList)?.map(fromNativeRow) ?? null;
    if (!rows || typeof rowOf !== 'function') return rows;
    const byKey = new Map((queue || []).map(w => [w.key, w]));
    return rows.map(r => rowOf(byKey.get(r.key), r));
}
function preparedProject(network, worth, limit, state, survivalReserve) {
    const { queue: mapped, nodes, worthList } = flattenQueue(network.queue, worth);
    const wanted = state?.stats?.shotRecipeDemand;
    let shotCtx;
    if (wanted && Number(wanted.maxSpend) > 0 && Number.isFinite(Number(wanted.maxSpend)) && Number.isSafeInteger(wanted.batches) && wanted.batches >= 1) {
        const recipe = require('../../Items/C4RecipeItems').resolveByRecipeId(Number(wanted.recipeId));
        if (recipe) shotCtx = {
            demand: { itemId: toU32(wanted.itemId), recipeId: toU32(wanted.recipeId), maxSpend: Number(wanted.maxSpend), batches: Number(wanted.batches), inputCash: Number(wanted.inputCash ?? -1) },
            recipe: { recipeId: toU32(recipe.recipeId), recipeItemId: toU32(recipe.recipeItemId), productId: toU32(recipe.productId), productCount: Number(recipe.productCount || 0) },
            adena: Funding.budget(state, 0), escrow: 0, clanCredit: Funding.clanCredit(state), survivalReserve: survivalReserve ?? Funding.operatingReserve(state), raidBudget: undefined
        };
    }
    return native().botEcoTradePreparedProject(toNetSnapshot(network, mapped), nodes, worthList, toLimit(limit), shotCtx)?.map(fromNativeRow) ?? null;
}
function project(state, network, projection, worth, limit = 3, board = null, routeDetails = null, survivalReserve = null) {
    void projection;
    if (!network?.quantityPrepared) return null;
    const regular = preparedProject(network, worth, limit, state, survivalReserve);
    if (!regular) return null;
    const retained = retainedProjectIntents(state, network, worth, board, routeDetails);
    return retained.length ? native().botEcoTradeMergeRetainedProjects(regular.map(toNativeRow), retained.map(toNativeRow), toLimit(limit), Number(network.moneyPrice || 0)).map(fromNativeRow) : regular;
}
function retainedProjectIntents(state, network, worth, board = null, routeDetails = null) {
    const owner = state?.stats?.equipmentPlan;
    const activePersonal = owner?.strategy === 'craft' && !owner.clanGoal && ['active', 'component_ready', 'ready_to_craft'].includes(owner.status)
        && ['b', 'a', 's'].includes(invoke('GameServer/Item/ItemTemplateIndex').find(invoke('GameServer/DataCache').items, Number(owner.target?.selfId))?.etc?.rank)
        && !invoke('GameServer/Bot/AI/GearAcquisitionPlanner').equipmentTargetFulfilled(state, owner);
    const includeOwner = !!owner?.recipeId && (owner.status === 'deferred' && owner.reason === 'wish_focus'
        || !!owner.clanGoal && ['active', 'component_ready', 'ready_to_craft'].includes(owner.status) || activePersonal);
    if (!owner?.inputPreparation && !includeOwner) return [];
    const Disposition = invoke('GameServer/Bot/Economy/ItemDisposition'), Warehouse = invoke('GameServer/Bot/Economy/PersonalWarehouseIndex');
    if (!Warehouse.ready()) return [];
    const own = includeOwner ? {} : Disposition.equipmentMaterialAmounts(state, owner), stored = Warehouse.inventory(state);
    const production = Disposition.productionInputAmounts(state), clan = invoke('GameServer/Clan/ClanSupplyPolicy').reservedAmounts(state);
    const freeAmount = invoke('GameServer/Bot/Economy/WealthCraftDecision').freeAmount, rate = Number(network.moneyPrice);
    if (!(rate > 0) || !Number.isFinite(rate)) return [];
    const rawPacketRate = Packet.hasMoney(state?.stats?.money) ? Number(Packet.moneyPrice(state.stats.money)) : 0;
    const fundingRate = Funding.significant(Math.max(Number.isFinite(rawPacketRate) && rawPacketRate > 0 ? rawPacketRate : 0, rate));
    const rows = [], seen = new Set();
    for (let saved = includeOwner ? owner : owner?.inputPreparation; saved && !seen.has(saved); saved = saved.inputPreparation) {
        seen.add(saved);
        if (!saved.recipeId || !saved.target?.selfId || !saved.target?.slot || saved.clanGoal && saved !== owner
            || saved !== owner && owner?.strategy === 'craft' && Number(saved.target.selfId) === Number(owner?.target?.selfId) && Number(saved.target.slot) === Number(owner?.target?.slot)) continue;
        const plan = Disposition.equipmentInputPlan(state, saved);
        if (!['active', 'component_ready', 'ready_to_craft'].includes(plan?.status) || plan.strategy !== 'craft') continue;
        const recipe = invoke('GameServer/Items/C4RecipeItems').resolveByRecipeId(plan.recipeId);
        const part = recipe?.materials?.find(row => Number(row.selfId) !== Number(recipe.recipeItemId));
        if (!part) continue;
        const inputs = (ClanCraftingPolicyMod ||= require('../../Clan/ClanCraftingPolicy')).recipeForProvider(recipe, plan.craftProviders?.[recipe.recipeId]).materials || [];
        const ids = new Set([Number(part.selfId), Number(recipe.recipeItemId)]), key = `power:${Number(plan.target.selfId)}:${Number(plan.target.slot)}`;
        for (const input of inputs) {
            const id = Number(input.selfId), required = Number(input.amount);
            if (!ids.has(id) || !Number.isSafeInteger(required) || required < 1) continue;
            const item = { ...(state.inventory?.[id] || {}), selfId: id }, bag = Math.max(0, Number(item.amount || 0));
            const held = Number(own[id] || 0) + Number(production[id] || 0) + Number(clan[id] || 0);
            const priority = Math.max(held, Number(item.equippedCount || (item.equipped ? bag : 0)), Number(item.protectedAmount || 0),
                Number(item.reservedAmount || 0), Number(item.starterMobLootAmount || 0), Number(state.stats?.clanMaterialDemand?.[id] || 0));
            const blocked = item.protected || item.acceptedCustomer || item.assignedClan || item.available === false;
            const bank = blocked ? 0 : Math.max(0, Number(stored[id]?.amount || 0) - Number(stored[id]?.reservedAmount || 0) - Math.max(0, priority - bag));
            const captured = saved.clanGoal ? Math.max(freeAmount(state, item, { [id]: held }) + bank,
                Number(saved.materials?.find(row => Number(row.selfId) === id)?.owned || 0)) : freeAmount(state, item, { [id]: held }) + bank;
            const amount = Math.max(0, required - captured - Number(state.acceptedIncoming?.[id] || 0));
            if (!Number.isSafeInteger(amount) || !amount) continue;
            let estimate = Number(worth(id)) || Number(invoke('GameServer/Bot/Economy/MarketCounters').firstPrice(id));
            if (board?.list) {
                const offers = board.list(id, 1), money = offers.length && routeDetails ? Funding.spendable(state, 0, { r: fundingRate, root: Packet.rootId(key) }) : 0;
                let quote = null;
                for (let at = 0; at < Math.min(offers.length, 20); at++) {
                    const row = offers[at];
                    if (Number(row.ownerId) === Number(state.characterId) || !(Number(row.count) > 0) || !(Number(row.price) > 0) || Number(row.enchant || 0) || !admits(row, state)) continue;
                    if (routeDetails) {
                        const route = routeDetails(row.town);
                        if (row.custodyPolicy !== 1 || route?.known !== true || !Number.isFinite(route.fees) || route.fees < 0
                            || !Number.isFinite(route.hours) || route.hours < 0 || Number(row.price) * Math.min(amount, Number(row.count)) + route.fees > money) continue;
                    }
                    quote = row; break;
                }
                const targetValue = Number(worth(plan.target.selfId)) || Number(invoke('GameServer/Bot/Economy/MarketCounters').firstPrice(plan.target.selfId));
                const ceiling = id === Number(recipe.recipeItemId) ? targetValue : targetValue / required;
                if (quote && ceiling > 0) estimate = Math.max(estimate, Math.min(Number(quote.price), ceiling));
            }
            if (!(estimate > 0) || !Number.isFinite(estimate)) continue;
            rows.push({ itemId: id, amount, worth: estimate, key, recipeId: Number(recipe.recipeId), retainedProject: true, valueHours: amount * estimate * rate, valueRate: fundingRate });
        }
        for (const [id, amount] of Object.entries(Disposition.equipmentMaterialAmounts(state, saved))) own[id] = Number(own[id] || 0) + Number(amount || 0);
    }
    return rows;
}
function meetingPurchase(network, intents, { selfId, count, price, town, enchant = 0 }, state = null) {
    if (!network?.quantityPrepared) return null;
    const { queue: mapped, nodes } = flattenQueue(network.queue, null), list = intents || [];
    const st = state ? {
        wishFocusFirst: state.stats?.wishFocus?.[0] != null ? String(state.stats.wishFocus[0]) : undefined,
        moneyPacket: Array.isArray(state.stats?.money) ? state.stats.money.map(v => (typeof v === 'number' ? v : NaN)) : undefined
    } : undefined;
    const res = native().botEcoTradeMeetingPurchase(toNetSnapshot(network, mapped), nodes, list.map(toNativeRow),
        { selfId: toU32(selfId), count: Number(count), price: Number(price), town: String(town || ''), enchant: Math.trunc(Number(enchant) || 0) }, st);
    if (res.ordinaryIdx != null) return list[res.ordinaryIdx];
    return res.row ? fromNativeRow(res.row) : null;
}
module.exports = { rootTuple, rootKey, meetingTerms, encode, decode, project, watchRows, retainedProjectIntents, purchaseWorth, meetingPurchase, npcOwnsPurchase, isNativeSource, shotRecipeCap };
