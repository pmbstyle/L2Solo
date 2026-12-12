const refreshPartyMemberships = require('../../World/PartyMembershipPublication');
const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const GearAcquisitionPlanner = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
const PurchaseFunding = invoke('GameServer/Bot/Economy/PurchaseFunding');
const MarketOpportunity = invoke('GameServer/Bot/Economy/MarketOpportunity');
const TownNpcCatalog = invoke('GameServer/Bot/Economy/TownNpcCatalog');
const DecisionEvents = invoke('GameServer/Bot/AI/DecisionEvents');
const EconomyContext = invoke('GameServer/Bot/Economy/EconomyContext');

const MAX_PURCHASES_PER_VISIT = 12;

function actorAdena(bot) {
    return Number(bot.backpack?.fetchItemFromSelfId?.(57)?.fetchAmount?.() || 0);
}

function currentState(session, bot, town, economy = null) {
    // Autonomous shopping shares the physical actor's route inputs. A
    // nearby town is a destination until the actor actually reaches it.
    const physical = session.partyCompanion === true ? null : economy?.state
        || EconomyContext.stateForActor(bot, session);
    const previous = session.coldLifeState || {};
    const inventory = LifeState.inventorySummaryFromItems(bot.backpack?.fetchItems?.() || []);
    return {
        ...previous,
        characterId: Number(bot.fetchId()),
        name: bot.fetchName?.() || previous.name,
        level: Number(bot.fetchLevel?.() || previous.level || 1),
        adena: actorAdena(bot),
        currentRegion: physical ? physical.currentRegion : town.name,
        loc: physical?.loc || {
            locX: Number(bot.fetchLocX()),
            locY: Number(bot.fetchLocY()),
            locZ: Number(bot.fetchLocZ())
        },
        stats: {
            ...(physical?.stats || {}),
            ...(previous.stats || {}),
            classId: Number(bot.fetchClassId?.() ?? previous.stats?.classId ?? 0),
            role: session.botStatus?.role || previous.stats?.role || null
        },
        inventory
    };
}

// What a body may pay at a shop: PurchaseFunding.payable over its own buy orders' escrow,
// as a cold buyer pays; a step's own root bids (bids) count, its buyer takes them back first.
const payable = (state, terms, bids = null) => {
    const Market = invoke('GameServer/Bot/Economy/BotAfkMarketService');
    return PurchaseFunding.payable(state, Market.buyOrderEscrow(state.characterId), terms, null, Market.stepBidMoney(state.characterId, bids));
};

// The purchase writers refuse a wallet with no money packet: such a companion
// plans nothing until its first worker decision writes one.
function companionBudget(state, itemId) {
    return Array.isArray(state.stats?.money) ? payable(state, PurchaseFunding.companionTerms(itemId)) : 0;
}

function affordableOffers(target, state, town) {
    const budget = companionBudget(state, target.selfId);
    const offer = MarketOpportunity.bestHotOffer(target.selfId, {
        town: town.name,
        buyerCharacterId: state.characterId,
        budget,
        accept: (candidate) => candidate.sourceType === 'npc'
            || ['afk_player_store', 'afk_bot_store'].includes(candidate.sourceType)
            || candidate.sourceType === 'private_store' && candidate.store?.kind === 'player'
    });
    return offer ? [offer] : [];
}

function ownedTargetAmount(state, plan) {
    const selfId = Number(plan?.target?.selfId || 0);
    const item = state.inventory?.[String(selfId)] || state.inventory?.[selfId];
    return Number(item?.amount || 0);
}

function pendingTargetAmount(plan) {
    const selfId = Number(plan?.target?.selfId || 0);
    const componentAmount = (plan?.combine?.requirements || [])
        .filter((requirement) => Number(requirement.selfId) === selfId)
        .reduce((sum, requirement) => sum + Number(requirement.amount || 0), 0);
    return Math.max(1, componentAmount);
}

function checkedPlan(session, state, town, options = {}) {
    // Autonomous hot bots buy the same funded leaf as cold actors: the one of
    // the decision the body received (DecisionEvents.held); before the first
    // one the held plan waits. Player companion requests retain their
    // explicitly assigned native errands.
    if (session.partyCompanion !== true) {
        const economy = DecisionEvents.held(session);
        if (!economy?.decided) return { plan: state.stats?.equipmentPlan || null, offers: [], pending: true };
        const leaf = economy.network.activity;
        const selfId = Number(leaf?.itemId || 0);
        if (leaf?.activity !== 'shopping' || !selfId || leaf.town && leaf.town !== town.name) return { plan: null, offers: [] };
        const item = require('../../Item/ItemTemplateIndex').find(invoke('GameServer/DataCache').items, selfId);
        const slot = Number(item?.etc?.slot || 0);
        const excludedSlots = new Set((options.excludedSlots || []).map(Number));
        if (slot > 0 && excludedSlots.has(slot)) return { plan: null, offers: [] };
        const orderLeaf = leaf.amount === undefined ? { ...leaf, amount: 1 } : leaf;
        const remaining = require('../Population/ColdEconomyDecision').remainingToOrder(orderLeaf, state, economy.state || state, selfId);
        if (!(remaining > 0)) return { plan: null, offers: [] };
        const amount = remaining;
        const fundedState = { ...state, stats: { ...state.stats, ...economy.statsPacket } };
        // The leaf's funded root funds it (the card leaf's r), as for a cold goal (PurchaseFunding.goalTerms).
        const ratio = PurchaseFunding.leafRatio(leaf);
        const bridge = leaf.weaponBridge === true && !GearAcquisitionPlanner.combatReadiness(state).hasWeapon;
        const funding = { ...(ratio > 0 ? { valueRate: ratio, wishKey: leaf.rootKey } : {}),
            ...(bridge ? { weaponBridge: true } : {}) };
        const cap = bridge ? (Number(leaf.unitPrice) > 0 ? Number(leaf.unitPrice) : Infinity)
            : (economy.worth(selfId) ?? Infinity);
        const budget = Math.min(payable(fundedState, PurchaseFunding.goalTerms({ plan: funding }, selfId), leaf.bids) / amount, cap);
        const offer = MarketOpportunity.bestHotOffer(selfId, { town: town.name, buyerCharacterId: state.characterId, budget,
            accept: row => Number(row.count) >= amount && (row.sourceType === 'private_store' && row.store?.kind === 'player'
                || !leaf.sourceType || (leaf.sourceType === 'npc' ? row.sourceType === 'npc'
                    : ['afk_player_store', 'afk_bot_store'].includes(row.sourceType))) });
        return { statsPacket: economy.statsPacket, plan: offer ? { status: 'active', strategy: 'market',
            target: { selfId, name: item?.template?.name, slot }, amount,
            market: { sourceType: offer.sourceType }, ...funding } : null, offers: offer ? [offer] : [],
            ...(offer && leaf.bids?.length ? { bids: leaf.bids } : {}) };
    }
    const previous = state.stats?.equipmentPlan;
    const excludedSlots = new Set((options.excludedSlots || []).map(Number));
    const offerCache = new Map();
    const offersFor = (target) => {
        const selfId = Number(target?.selfId || 0);
        if (!offerCache.has(selfId)) offerCache.set(selfId, affordableOffers(target, state, town));
        return offerCache.get(selfId);
    };
    const previousOffers = previous?.target?.selfId ? offersFor(previous.target) : [];
    if (previous?.strategy === 'market'
        && Number(previous.target?.selfId || 0) > 0
        && !excludedSlots.has(Number(previous.target?.slot || 0))
        && ownedTargetAmount(state, previous) < pendingTargetAmount(previous)
        && previousOffers.length > 0) {
        return { plan: { ...previous, status: previous.status || 'active' }, offers: previousOffers };
    }

    const findNpcOffer = (target) => offersFor(target)
        .find((offer) => offer.sourceType === 'npc') || null;
    const findMarketOffer = (target) => offersFor(target)[0] || null;
    const plan = GearAcquisitionPlanner.planFor(state, {
        spots: [],
        findNpcOffer,
        findMarketOffer,
        excludedSlots: [...excludedSlots]
    });
    return { plan, offers: plan?.target?.selfId ? offersFor(plan.target) : [] };
}

function npcTarget(offer, bot, town) {
    return TownNpcCatalog.targetForNpc(town.name, offer.sourceId, {
        from: { locX: bot.fetchLocX(), locY: bot.fetchLocY(), locZ: bot.fetchLocZ() }
    }) || {
        actorId: null,
        npcSelfId: Number(offer.sourceId),
        name: offer.sourceName || `NPC ${offer.sourceId}`,
        locX: Number(offer.locX ?? town.x),
        locY: Number(offer.locY ?? town.y),
        locZ: Number(offer.locZ ?? town.z),
        town: town.name
    };
}

function merchantTarget(offer, town) {
    return MarketOpportunity.offerTarget(offer, town.name);
}

// An errand the bot failed is planned no more while its mark lasts (GearMarks: until its
// source changed): none rather than the same errand again. A quote it was refused is no
// offer it is planned at (MarketOpportunity.bestHotOffer admits the body's own marks).
function planErrand(session, bot, town, purchaseCount = 0, excludedSlots = [], economy = null) {
    const errand = errandFor(session, bot, town, purchaseCount, excludedSlots, economy);
    const Marks = require('./GearMarks'), stats = session.coldLifeState?.stats || session.decisionStats;
    return errand && !errand.pending && Marks.marked(stats, Marks.errandKey(errand)) ? null : errand;
}
function errandFor(session, bot, town, purchaseCount = 0, excludedSlots = [], economy = null) {
    if (!town?.name || purchaseCount >= MAX_PURCHASES_PER_VISIT) return null;
    const state = currentState(session, bot, town, economy);
    const unseal = invoke('GameServer/Bot/AI/BotMammonUnseal').plan(session,bot,town,state);
    if (unseal) return unseal;
    const DualCraft = invoke('GameServer/Bot/AI/CompanionDualSwordCrafting');
    const prepared = DualCraft.plan(session,bot,town,state);
    if (prepared.handled) return prepared.errand;
    const checked = checkedPlan(session, state, town, { excludedSlots, economy });
    if (checked.pending) return { pending: true };
    const plan = checked.plan;
    session.coldLifeState = {
        ...state,
        stats: { ...(state.stats || {}), ...checked.statsPacket, equipmentPlan: plan }
    };
    refreshPartyMemberships([session], invoke);

    const combination = DualCraft.plan(session,bot,town,session.coldLifeState,plan);
    if (combination.handled) return combination.errand;

    if (plan?.status !== 'active' || plan.strategy !== 'market' || !plan.target?.selfId) return null;
    const offers = checked.offers;
    const offer = offers.find((candidate) => candidate.sourceType === plan.market?.sourceType) || offers[0];
    if (!offer) return null;

    return {
        kind: offer.sourceType === 'npc' ? 'npc_equipment_purchase' : 'market_purchase',
        sourceType: offer.sourceType,
        sourceId: offer.sourceId,
        lineId: Number(offer.lineId || 0) || null,
        objectId: offer.objectId || null,
        itemId: Number(plan.target.selfId),
        itemName: offer.itemName || plan.target.name,
        slot: Number(plan.target.slot || 0),
        price: Number(offer.price),
        amount: Math.min(Number(offer.count || Infinity), Number(plan.amount || 1)),
        // The native writer checks the same terms the plan was budgeted with.
        funding: session.partyCompanion === true ? PurchaseFunding.companionTerms(plan.target.selfId)
            : PurchaseFunding.nativeTerms(PurchaseFunding.goalTerms({ plan }), plan.target.selfId),
        purchaseCount,
        excludedSlots: [...excludedSlots],
        // The root's own bids its buyer takes back to pay the step (ShoppingState).
        ...(checked.bids ? { bids: checked.bids } : {}),
        target: offer.sourceType === 'npc'
            ? npcTarget(offer, bot, town)
            : merchantTarget(offer, town)
    };
}

function alternateNpcErrand(session, bot, town, errand) {
    if (errand?.kind !== 'npc_equipment_purchase' || !town?.name) return null;
    const state = currentState(session, bot, town);
    const budget = companionBudget(state, errand.itemId);
    const failedSourceIds = new Set([
        ...(errand.failedSourceIds || []).map(Number),
        Number(errand.sourceId || 0)
    ]);
    const offer = MarketOpportunity.npcOffers(errand.itemId, town.name)
        .filter((candidate) => (
            candidate.available !== false
            && Number(candidate.price || 0) > 0
            && Number(candidate.price) <= budget
            && !failedSourceIds.has(Number(candidate.sourceId))
        ))
        .sort((left, right) => Number(left.price) - Number(right.price)
            || Math.hypot(Number(left.locX) - bot.fetchLocX(), Number(left.locY) - bot.fetchLocY())
                - Math.hypot(Number(right.locX) - bot.fetchLocX(), Number(right.locY) - bot.fetchLocY()))[0];
    if (!offer) return null;

    return {
        ...errand,
        sourceId: Number(offer.sourceId),
        itemName: offer.itemName || errand.itemName,
        price: Number(offer.price),
        failedSourceIds: [...failedSourceIds],
        target: npcTarget(offer, bot, town)
    };
}

module.exports = {
    MAX_PURCHASES_PER_VISIT,
    alternateNpcErrand,
    currentState,
    planErrand
};
