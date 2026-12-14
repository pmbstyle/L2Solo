const FailureLog = require('../../../FailureLog');
const refreshPartyMemberships = require('../../World/PartyMembershipPublication');
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const DataCache = invoke('GameServer/DataCache');
const MarketOpportunity = invoke('GameServer/Bot/Economy/MarketOpportunity');
const TradeService = invoke('GameServer/Bot/TradeService');
const ServerResponse = invoke('GameServer/Network/Response');
const TownPathfinder = invoke('GameServer/Bot/AI/TownPathfinder');
const TownRespawn = invoke('GameServer/World/TownRespawn');
const WorkflowTelemetry = invoke('GameServer/Bot/AI/BotWorkflowTelemetry');
const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const PurchaseFunding = invoke('GameServer/Bot/Economy/PurchaseFunding');

const loadAddon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanTravelSupplyOwnsCompanion', 'botAiPlanTravelSupplyIsBoardSource',
    'botAiPlanTravelSupplyValidateReq', 'botAiPlanTravelSupplyValidateOffer',
    'botAiPlanTravelSupplyResolveTown', 'botAiPlanTravelSupplyEvalReceipt',
    'botAiPlanTravelSupplyMatchBoardOffer', 'botAiPlanTravelSupplyEvalPurchaseStep',
    'botAiPlanTravelSupplyEvalPurchaseOutcome', 'botAiPlanTravelSupplyClassifyError'
]);

const MAX_REQUEST_AMOUNT = 5000;
const devDiag = () => invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true;
const isBoardSource = (sourceType) => loadAddon().botAiPlanTravelSupplyIsBoardSource(String(sourceType || ''));
const actorAdena = (actor) => Number(actor?.backpack?.fetchItemFromSelfId?.(57)?.fetchAmount?.() || 0);
const itemTemplate = (selfId) => ItemTemplateIndex.find(DataCache.items, selfId) || null;
const ownsCompanion = (session) => loadAddon().botAiPlanTravelSupplyOwnsCompanion(session?.supplyErrandHidden === true, String(session?.supplyErrandPhase || ''));
const coordOrUndef = (v) => (v != null && String(v).trim() !== '' && Number.isFinite(Number(v)) ? Number(v) : undefined);

function townDestination(offer) {
    const pf = (TownPathfinder.towns || []).filter((t) => t?.center).map((t) => ({ name: String(t.name), locX: Number(t.center.locX), locY: Number(t.center.locY), locZ: Number(t.center.locZ) }));
    const rs = Object.values(TownRespawn.towns || {}).map((t) => ({ name: String(t.name), locX: Number(t.locX), locY: Number(t.locY), locZ: Number(t.locZ) }));
    const res = loadAddon().botAiPlanTravelSupplyResolveTown(String(offer?.town || ''), coordOrUndef(offer?.locX), coordOrUndef(offer?.locY), coordOrUndef(offer?.locZ), pf, rs);
    return res ? { name: res.name, x: res.locX, y: res.locY, z: res.locZ } : null;
}

function request(session, playerSession, itemSelfId, requestedAmount) {
    const addon = loadAddon(), bot = session?.actor, player = playerSession?.actor, selfId = Number(itemSelfId || 0);
    const template = itemTemplate(selfId);
    const rv = addon.botAiPlanTravelSupplyValidateReq(!!bot, !!player, session?.partyCompanion === true, session?.followPlayerSession === playerSession, !!template, Number(requestedAmount || 0), !!(session?.companionShopping || session?.pendingResourceDelivery || session?.activeTrade));
    if (!rv.ok) return { ok: false, reason: rv.reason };
    const amount = rv.amount;
    const Market = MarketOpportunity.bestSupplyOffer(selfId, {
        amount, buyerCharacterId: bot.fetchId(), origin: { locX: bot.fetchLocX(), locY: bot.fetchLocY() },
        state: { ...session.coldLifeState, characterId: bot.fetchId(), level: bot.fetchLevel?.() || session.coldLifeState?.level || 1, loc: { locX: bot.fetchLocX(), locY: bot.fetchLocY(), locZ: bot.fetchLocZ() } }
    });
    const adena = actorAdena(bot);
    const money = Market && isBoardSource(Market.sourceType)
        ? PurchaseFunding.payable({ ...session.coldLifeState, adena }, invoke('GameServer/Bot/Economy/BotAfkMarketService').buyOrderEscrow(bot.fetchId()), PurchaseFunding.companionTerms(selfId))
        : adena;
    const ov = addon.botAiPlanTravelSupplyValidateOffer(!!Market, template?.etc?.stackable === true, amount, Number(Market?.price || 0), money);
    if (!ov.ok) return ov.reason === 'not_enough_adena' ? { ok: false, reason: ov.reason, cost: ov.cost, adena, itemName: Market.itemName } : { ok: false, reason: ov.reason };
    const town = townDestination(Market);
    if (!town) return { ok: false, reason: 'supply_destination_missing' };
    const BotAI = invoke('GameServer/Bot/BotAI'), TownTravel = invoke('GameServer/Bot/AI/BotTownTravel');
    if (TownTravel.inCombat(session, bot)) return { ok: false, reason: 'unsafe_combat_state' };
    const now = Date.now(), workflowId = `supply-${bot.fetchId()}-${player.fetchId()}-${now}-${Math.random().toString(36).slice(2, 8)}`;
    session.resumeAfterShopping = { plan: 'following', followPlayerSession: playerSession, partyCompanion: true, botStay: false, stayLocation: null };
    session.companionShopping = {
        kind: 'player_resource_purchase', playerSession, playerId: player.fetchId(), itemId: selfId, itemName: Market.itemName, amount,
        unitPrice: Number(Market.price), totalCost: ov.cost, sourceType: Market.sourceType, sourceId: Market.sourceId, sourceName: Market.sourceName,
        recordId: Market.recordId, lineId: Market.lineId, workflowId, startedAt: now, expiresAt: now + 600000,
        target: MarketOpportunity.offerTarget({ ...Market, locX: Market.locX ?? town.x, locY: Market.locY ?? town.y, locZ: Market.locZ ?? town.z }, town.name)
    };
    session.shoppingTarget = session.companionShopping.target;
    session.shoppingDoneAnnounced = false; session.currentTargetId = undefined; session.botStay = false;
    bot.unselect?.(); bot.automation?.abortAll?.(bot);
    if (session.supplyErrandHidden !== true) { session.supplyErrandHidden = true; session.dataSendToOthers?.(ServerResponse.deleteOb(bot.fetchId()), bot); }
    const travel = TownTravel.request(session, bot, BotAI, null, {
        allowCompanion: true, preserveShoppingTarget: true, destinationTown: town, forceScrollOfEscape: true, announce: false,
        onArrival: () => { session.supplyErrandPhase = 'shopping'; BotAI.init?.(session); BotAI.wakeup?.(session, { urgent: true }); }
    });
    if (travel === 'deferred' || travel === 'unpaid') {
        TownTravel.clearCombatTrip(session);
        session.companionShopping = undefined; session.shoppingTarget = undefined; session.resumeAfterShopping = undefined; session.supplyErrandHidden = false;
        session.dataSendToOthers?.(ServerResponse.charInfo(bot), bot); session.dataSendToOthers?.(ServerResponse.relationChanged(bot), bot);
        return { ok: false, reason: travel === 'unpaid' ? 'no_travel_fare' : 'unsafe_combat_state' };
    }
    if (travel === 'escape') {
        session.supplyErrandPhase = 'cold'; BotAI.stop?.(session);
        Promise.resolve().then(() => LifeState.markCold(session, 'supply_errand')).then((state) => {
            if (state && session.companionShopping?.workflowId === workflowId) { session.coldLifeState = state; refreshPartyMemberships([session], invoke); }
        }).catch((error) => FailureLog.note('population.mark_cold', error));
    }
    if (devDiag()) WorkflowTelemetry.recordSupply(workflowId, 'requested', { botId: bot.fetchId(), playerId: player.fetchId(), itemSelfId: selfId, amount, cost: ov.cost, sourceType: Market.sourceType, sourceId: Market.sourceId, town: town.name, travel }, 'pending', 'supply_errand_started');
    return { ok: true, outcome: 'pending', reason: 'supply_errand_started', itemSelfId: selfId, itemName: Market.itemName, amount, cost: ov.cost, town: town.name, sourceType: Market.sourceType, workflowId, travel };
}

async function purchaseAtDestination(bot, errand) {
    if (!errand || !bot) return { ok: false, reason: 'missing_supply_errand' };
    const addon = loadAddon(), itemId = Number(errand.itemId), reqAmount = Number(errand.amount), unitPrice = Number(errand.unitPrice);
    if (errand.meetingToken) {
        const receipt = await invoke('GameServer/AfkTrade/TradeMeetingService').receipt(errand.meetingToken, bot.fetchId());
        const item = receipt && !receipt.pending && receipt.outcome === 'completed' ? bot.backpack?.fetchItemFromSelfId?.(itemId) : null;
        const rv = addon.botAiPlanTravelSupplyEvalReceipt(!!receipt, !!receipt?.pending, String(receipt?.outcome || ''), !!item);
        if (!rv.ok) return { ok: false, reason: rv.reason };
        if (rv.pending) return { ok: true, pending: true, meetingId: receipt.meetingId };
        return { ok: true, delta: reqAmount, cost: Number(errand.totalCost), item };
    }
    const boardSource = isBoardSource(errand.sourceType);
    const boardOffer = boardSource ? MarketOpportunity.bestOffer(errand.itemId, {
        town: errand.target?.town, buyerCharacterId: bot.fetchId(),
        accept: (o) => addon.botAiPlanTravelSupplyMatchBoardOffer(Number(o.recordId || 0), Number(o.lineId || 0), Number(o.count || 0), Number(o.price || 0), Number(errand.recordId || 0), Number(errand.lineId || 0), reqAmount, unitPrice)
    }) : null;
    const isFixed = errand.sourceType === 'configured_store';
    const fixedLine = isFixed ? MarketOpportunity.fixedStoreOffers(errand.itemId).find((o) => o.sourceName === errand.sourceName) : null;
    const config = isFixed ? invoke('GameServer/Bot/MerchantStoreConfigs')[errand.sourceName] : null;
    const authoredLine = config?.items?.find((e) => Number(e.selfId) === itemId);
    const sv = addon.botAiPlanTravelSupplyEvalPurchaseStep(!!MarketOpportunity.botCanBuy({ ...errand, selfId: errand.itemId }), String(errand.sourceType || ''), !!boardOffer, !!fixedLine, Number(fixedLine?.price || 0), unitPrice, !!authoredLine);
    if (!sv.ok) {
        if (sv.telemetryStatus && devDiag()) WorkflowTelemetry.recordSupply(errand.workflowId, 'purchase', { botId: bot.fetchId(), itemSelfId: errand.itemId, amount: errand.amount, ...(sv.reason === 'configured_store_price_changed' ? { price: Number(fixedLine.price) } : {}) }, sv.telemetryStatus, sv.reason);
        return sv.reason === 'configured_store_price_changed' ? { ok: false, reason: sv.reason, price: Number(fixedLine.price) } : { ok: false, reason: sv.reason };
    }
    const store = sv.isBoard ? null : { storeType: 1, items: isFixed ? TradeService.normalizeStoreItems({ ...config, items: [{ ...authoredLine, count: reqAmount }] }, { staticStore: true }) : [{ selfId: itemId, price: unitPrice, count: reqAmount }] };
    try {
        const trade = sv.isBoard
            ? await invoke('GameServer/AfkTrade/AfkTradeService').buyFromShop(bot.fetchId(), boardOffer.store, itemId, reqAmount, { lineId: boardOffer.lineId, expectedPrice: unitPrice, coldState: bot.session?.coldLifeState, autoEquip: false, funding: PurchaseFunding.companionTerms(errand.itemId) })
            : await TradeService.buyFromStore(bot, store, itemId, reqAmount, { expectedUnitPrice: unitPrice });
        if (trade.pending) { errand.meetingToken = trade.token || trade.preparationId; return { ok: true, pending: true, meetingId: trade.meetingId }; }
        if (trade.coldState && bot.session) { bot.session.coldLifeState = trade.coldState; refreshPartyMemberships([bot.session], invoke); }
        const bought = sv.isBoard ? { qty: trade.amount, totalAdena: trade.totalPrice } : trade;
        const item = bot.backpack?.fetchItemFromSelfId?.(itemId);
        const ov = addon.botAiPlanTravelSupplyEvalPurchaseOutcome(Number(bought.qty), reqAmount, !!item);
        if (!ov.ok) {
            if (devDiag()) WorkflowTelemetry.recordSupply(errand.workflowId, 'purchase', { botId: bot.fetchId(), itemSelfId: errand.itemId, ...(ov.reason === 'purchase_quantity_mismatch' ? { amount: Number(bought.qty || 0), requestedAmount: reqAmount } : { amount: errand.amount }) }, 'failed', ov.reason);
            return ov.reason === 'purchase_quantity_mismatch' ? { ok: false, reason: ov.reason, bought } : { ok: false, reason: ov.reason };
        }
        if (devDiag()) WorkflowTelemetry.recordSupply(errand.workflowId, 'purchase', { botId: bot.fetchId(), itemSelfId: errand.itemId, amount: Number(bought.qty), cost: Number(bought.totalAdena) });
        return { ok: true, delta: Number(bought.qty), cost: Number(bought.totalAdena), item };
    } catch (error) {
        const reason = addon.botAiPlanTravelSupplyClassifyError(String(error?.message || error || 'purchase_failed'));
        if (devDiag()) WorkflowTelemetry.recordSupply(errand.workflowId, 'purchase', { botId: bot.fetchId(), itemSelfId: errand.itemId, amount: errand.amount }, 'failed', reason);
        return { ok: false, reason };
    }
}

module.exports = { MAX_REQUEST_AMOUNT, actorAdena, itemTemplate, ownsCompanion, purchaseAtDestination, request };
