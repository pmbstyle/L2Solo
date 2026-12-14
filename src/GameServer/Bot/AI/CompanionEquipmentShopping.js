const refreshPartyMemberships = require('../../World/PartyMembershipPublication');
const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const GearAcquisitionPlanner = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
const PurchaseFunding = invoke('GameServer/Bot/Economy/PurchaseFunding');
const MarketOpportunity = invoke('GameServer/Bot/Economy/MarketOpportunity');
const TownNpcCatalog = invoke('GameServer/Bot/Economy/TownNpcCatalog');
const DecisionEvents = invoke('GameServer/Bot/AI/DecisionEvents');
const EconomyContext = invoke('GameServer/Bot/Economy/EconomyContext');

const loadAddon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanTravelShopEvalAutoLeaf',
    'botAiPlanTravelShopAcceptHotOffer',
    'botAiPlanTravelShopCanReusePrev',
    'botAiPlanTravelShopPickAltNpc'
]);

const MAX_PURCHASES_PER_VISIT = 12;
const actorAdena = (bot) => Number(bot.backpack?.fetchItemFromSelfId?.(57)?.fetchAmount?.() || 0);
const payable = (state, terms, bids = null) => {
    const Market = invoke('GameServer/Bot/Economy/BotAfkMarketService');
    return PurchaseFunding.payable(state, Market.buyOrderEscrow(state.characterId), terms, null, Market.stepBidMoney(state.characterId, bids));
};
const companionBudget = (state, itemId) => (Array.isArray(state.stats?.money) ? payable(state, PurchaseFunding.companionTerms(itemId)) : 0);

function currentState(session, bot, town, economy = null) {
    const physical = session.partyCompanion === true ? null : economy?.state || EconomyContext.stateForActor(bot, session);
    const previous = session.coldLifeState || {};
    return {
        ...previous, characterId: Number(bot.fetchId()), name: bot.fetchName?.() || previous.name,
        level: Number(bot.fetchLevel?.() || previous.level || 1), adena: actorAdena(bot),
        currentRegion: physical ? physical.currentRegion : town.name,
        loc: physical?.loc || { locX: Number(bot.fetchLocX()), locY: Number(bot.fetchLocY()), locZ: Number(bot.fetchLocZ()) },
        stats: { ...(physical?.stats || {}), ...(previous.stats || {}), classId: Number(bot.fetchClassId?.() ?? previous.stats?.classId ?? 0), role: session.botStatus?.role || previous.stats?.role || null },
        inventory: LifeState.inventorySummaryFromItems(bot.backpack?.fetchItems?.() || [])
    };
}

function affordableOffers(target, state, town) {
    const offer = MarketOpportunity.bestHotOffer(target.selfId, {
        town: town.name, buyerCharacterId: state.characterId, budget: companionBudget(state, target.selfId),
        accept: (c) => c.sourceType === 'npc' || ['afk_player_store', 'afk_bot_store'].includes(c.sourceType) || (c.sourceType === 'private_store' && c.store?.kind === 'player')
    });
    return offer ? [offer] : [];
}

function checkedPlan(session, state, town, options = {}) {
    const addon = loadAddon(), excluded = (options.excludedSlots || []).map(Number);
    if (session.partyCompanion !== true) {
        const economy = DecisionEvents.held(session);
        if (!economy?.decided) return { plan: state.stats?.equipmentPlan || null, offers: [], pending: true };
        const leaf = economy.network.activity, selfId = Number(leaf?.itemId || 0);
        const item = selfId ? require('../../Item/ItemTemplateIndex').find(invoke('GameServer/DataCache').items, selfId) : null;
        const slot = Number(item?.etc?.slot || 0);
        const orderLeaf = leaf?.amount === undefined ? { ...leaf, amount: 1 } : leaf;
        const remaining = leaf?.activity === 'shopping' && selfId && (!leaf.town || leaf.town === town.name) && !(slot > 0 && excluded.includes(slot))
            ? Number(require('../Population/ColdEconomyDecision').remainingToOrder(orderLeaf, state, economy.state || state, selfId) || 0) : 0;
        const ratio = PurchaseFunding.leafRatio(leaf), worthVal = selfId ? economy.worth(selfId) : undefined;
        const fundedState = { ...state, stats: { ...state.stats, ...economy.statsPacket } };
        const hasWeapon = GearAcquisitionPlanner.combatReadiness(state).hasWeapon;
        const prelim = addon.botAiPlanTravelShopEvalAutoLeaf({
            decided: true, activity: String(leaf?.activity || ''), itemId: selfId, leafTown: leaf?.town != null ? String(leaf.town) : undefined,
            townName: String(town.name), slot, excludedSlots: excluded, remaining, ratio, weaponBridge: leaf?.weaponBridge === true, hasWeapon,
            leafUnitPrice: Number(leaf?.unitPrice || 0), worth: worthVal != null ? Number(worthVal) : undefined, payableMoney: 0
        });
        if (prelim.mode !== 'search') return { plan: null, offers: [] };
        const funding = { ...(prelim.hasRatio ? { valueRate: ratio, wishKey: leaf.rootKey } : {}), ...(prelim.bridge ? { weaponBridge: true } : {}) };
        const ev = addon.botAiPlanTravelShopEvalAutoLeaf({
            decided: true, activity: 'shopping', itemId: selfId, leafTown: undefined, townName: String(town.name), slot, excludedSlots: excluded,
            remaining, ratio, weaponBridge: leaf?.weaponBridge === true, hasWeapon, leafUnitPrice: Number(leaf?.unitPrice || 0),
            worth: worthVal != null ? Number(worthVal) : undefined, payableMoney: payable(fundedState, PurchaseFunding.goalTerms({ plan: funding }, selfId), leaf.bids)
        });
        const offer = MarketOpportunity.bestHotOffer(selfId, {
            town: town.name, buyerCharacterId: state.characterId, budget: ev.budget,
            accept: (row) => addon.botAiPlanTravelShopAcceptHotOffer(Number(row.count || 0), ev.amount, String(row.sourceType || ''), row.sourceType === 'private_store' && row.store?.kind === 'player', leaf.sourceType != null ? String(leaf.sourceType) : undefined)
        });
        return {
            statsPacket: economy.statsPacket, offers: offer ? [offer] : [], ...(offer && leaf.bids?.length ? { bids: leaf.bids } : {}),
            plan: offer ? { status: 'active', strategy: 'market', target: { selfId, name: item?.template?.name, slot }, amount: ev.amount, market: { sourceType: offer.sourceType }, ...funding } : null
        };
    }
    const previous = state.stats?.equipmentPlan, offerCache = new Map();
    const offersFor = (target) => { const sid = Number(target?.selfId || 0); if (!offerCache.has(sid)) offerCache.set(sid, affordableOffers(target, state, town)); return offerCache.get(sid); };
    const previousOffers = previous?.target?.selfId ? offersFor(previous.target) : [];
    const owned = Number((state.inventory?.[String(Number(previous?.target?.selfId || 0))] || state.inventory?.[Number(previous?.target?.selfId || 0)])?.amount || 0);
    const pendingAmt = Math.max(1, (previous?.combine?.requirements || []).filter((r) => Number(r.selfId) === Number(previous?.target?.selfId || 0)).reduce((s, r) => s + Number(r.amount || 0), 0));
    if (addon.botAiPlanTravelShopCanReusePrev(String(previous?.strategy || ''), Number(previous?.target?.selfId || 0), Number(previous?.target?.slot || 0), excluded, owned, pendingAmt, previousOffers.length > 0)) {
        return { plan: { ...previous, status: previous.status || 'active' }, offers: previousOffers };
    }
    const plan = GearAcquisitionPlanner.planFor(state, {
        spots: [], findNpcOffer: (t) => offersFor(t).find((o) => o.sourceType === 'npc') || null,
        findMarketOffer: (t) => offersFor(t)[0] || null, excludedSlots: excluded
    });
    return { plan, offers: plan?.target?.selfId ? offersFor(plan.target) : [] };
}

function npcTarget(offer, bot, town) {
    return TownNpcCatalog.targetForNpc(town.name, offer.sourceId, { from: { locX: bot.fetchLocX(), locY: bot.fetchLocY(), locZ: bot.fetchLocZ() } })
        || { actorId: null, npcSelfId: Number(offer.sourceId), name: offer.sourceName || `NPC ${offer.sourceId}`, locX: Number(offer.locX ?? town.x), locY: Number(offer.locY ?? town.y), locZ: Number(offer.locZ ?? town.z), town: town.name };
}

function planErrand(session, bot, town, purchaseCount = 0, excludedSlots = [], economy = null) {
    const errand = errandFor(session, bot, town, purchaseCount, excludedSlots, economy);
    const Marks = require('./GearMarks'), stats = session.coldLifeState?.stats || session.decisionStats;
    return errand && !errand.pending && Marks.marked(stats, Marks.errandKey(errand)) ? null : errand;
}

function errandFor(session, bot, town, purchaseCount = 0, excludedSlots = [], economy = null) {
    if (!town?.name || purchaseCount >= MAX_PURCHASES_PER_VISIT) return null;
    const state = currentState(session, bot, town, economy);
    const unseal = invoke('GameServer/Bot/AI/BotMammonUnseal').plan(session, bot, town, state);
    if (unseal) return unseal;
    const DualCraft = invoke('GameServer/Bot/AI/CompanionDualSwordCrafting'), prepared = DualCraft.plan(session, bot, town, state);
    if (prepared.handled) return prepared.errand;
    const checked = checkedPlan(session, state, town, { excludedSlots, economy });
    if (checked.pending) return { pending: true };
    const plan = checked.plan;
    session.coldLifeState = { ...state, stats: { ...(state.stats || {}), ...checked.statsPacket, equipmentPlan: plan } };
    refreshPartyMemberships([session], invoke);
    const combination = DualCraft.plan(session, bot, town, session.coldLifeState, plan);
    if (combination.handled) return combination.errand;
    if (plan?.status !== 'active' || plan.strategy !== 'market' || !plan.target?.selfId) return null;
    const offer = checked.offers.find((c) => c.sourceType === plan.market?.sourceType) || checked.offers[0];
    if (!offer) return null;
    return {
        kind: offer.sourceType === 'npc' ? 'npc_equipment_purchase' : 'market_purchase', sourceType: offer.sourceType, sourceId: offer.sourceId,
        lineId: Number(offer.lineId || 0) || null, objectId: offer.objectId || null, itemId: Number(plan.target.selfId), itemName: offer.itemName || plan.target.name,
        slot: Number(plan.target.slot || 0), price: Number(offer.price), amount: Math.min(Number(offer.count || Infinity), Number(plan.amount || 1)),
        funding: session.partyCompanion === true ? PurchaseFunding.companionTerms(plan.target.selfId) : PurchaseFunding.nativeTerms(PurchaseFunding.goalTerms({ plan }), plan.target.selfId),
        purchaseCount, excludedSlots: [...excludedSlots], ...(checked.bids ? { bids: checked.bids } : {}),
        target: offer.sourceType === 'npc' ? npcTarget(offer, bot, town) : MarketOpportunity.offerTarget(offer, town.name)
    };
}

function alternateNpcErrand(session, bot, town, errand) {
    if (errand?.kind !== 'npc_equipment_purchase' || !town?.name) return null;
    const state = currentState(session, bot, town), failed = [...new Set([...(errand.failedSourceIds || []).map(Number), Number(errand.sourceId || 0)])];
    const offers = MarketOpportunity.npcOffers(errand.itemId, town.name);
    const idx = loadAddon().botAiPlanTravelShopPickAltNpc(Number(bot.fetchLocX()), Number(bot.fetchLocY()), companionBudget(state, errand.itemId), failed, offers.map((c) => ({ sourceId: Number(c.sourceId || 0), available: c.available !== false, price: Number(c.price || 0), locX: Number(c.locX || 0), locY: Number(c.locY || 0) })));
    const offer = idx != null ? offers[idx] : null;
    return offer ? { ...errand, sourceId: Number(offer.sourceId), itemName: offer.itemName || errand.itemName, price: Number(offer.price), failedSourceIds: failed, target: npcTarget(offer, bot, town) } : null;
}

module.exports = { MAX_PURCHASES_PER_VISIT, alternateNpcErrand, currentState, planErrand };
