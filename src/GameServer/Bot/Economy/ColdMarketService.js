const Diagnostics = require('./EconomyDiagnostics');
const CombinedErrands = require('../Population/CombinedErrandPolicy');
const Packet = require('./StatsPacket');
const ShotStock = invoke('GameServer/Inventory/ShotStock');
const MarketOpportunity = invoke('GameServer/Bot/Economy/MarketOpportunity');
const ItemDisposition = invoke('GameServer/Bot/Economy/ItemDisposition');
const PurchaseFunding = invoke('GameServer/Bot/Economy/PurchaseFunding');
const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const TradeChat = invoke('GameServer/Bot/Economy/ColdMarketTradeChat');
const GoalExecutor = invoke('GameServer/Bot/Goals/GoalExecutor');
const MarketTelemetry = invoke('GameServer/Bot/Economy/MarketTelemetry');
const OfferOrder = require('./OfferOrder');
const OfferQuery = require('./OfferQuery');
const NpcRestock = require('./NpcRestockPlan');
const ColdEconomyDecision = require('../Population/ColdEconomyDecision');
const EconomicTrip = require('./EconomicTrip');
const EconomicValuation = require('./EconomicValuation');
const PriceDecision = require('./PriceDecision');
const Trace = require('../DecisionTrace');
const BoardClaims = require('./BoardClaims');
const GearMarks = require('../AI/GearMarks');
const FailureLog = invoke('FailureLog');
let FixedShotOffersMod = null, SupplierRolesMod = null, MarketDemandMod = null, PlanDemandMod = null;

function purchaseObservation(state, selfId, requested, budget, phase, reason, extra) {
    if (!Diagnostics.active()) return;
    Diagnostics.count('market', phase, reason);
    if (!Trace.detailed(state?.characterId)) return;
    Trace.detail({ owner: Number(state.characterId), phase, reason, item: Number(selfId), requested: Number(requested),
        wallet: Number(state.adena ?? state.inventory?.[57]?.amount), budget, available: budget,
        reserve: Number(Packet.refillReserve(state.stats?.money)), owned: Number(state.inventory?.[selfId]?.amount || 0),
        decisionSeq: Number(state.stats?.decisionSeq), activityLeaf: Number(state.stats?.activityLeaf),
        revision: Number(state.simulation?.revision), wishKey: state.stats?.wishFocus?.[0], town: state.currentRegion,
        errandAt: Number(state.stats?.marketErrand?.at), ...extra });
}

// A bound on an errand the bot has not carried out (no route, a party that
// keeps it): after it the job that sent it plans again.
const ERRAND_MS = CombinedErrands.ERRAND_MS;
// The reasons a gear buy fails on the item itself: the supply retired, the bot's gear rules
// refusing it (already held, a shield under a two-hander). They mark it (GearMarks). A refusal
// of the card's step at the seller (no seller at its price, the price refused, the line taken
// or changed: GearMarks.SELLER_REFUSALS) is the contest at that seller lost, not the item failing: it marks the step's
// quote only (the item at this town and unit price, GearMarks), so the build it wakes reads the
// board as it is now and takes another seller or holds, never the quote its buyer just refused,
// until a posted offer wakes it (offer_posted). Our choice after C4 play: the board is trade
// chat, a player who finds the item sold keeps asking for it, at other stalls. A purse short of
// the step's price (funding_short) marks that quote too (GearMarks.quoteRefused), never the item:
// the build admits a shop step only where its buyer pays it, so a refusal here is the build and
// the buyer disagreeing, and the mark keeps the next build off the same step at the same money
// until the money moves (goal_affordable:focus).
const GEAR_SOURCE_FAILED = new Set(['configured_supply_retired', 'already_owned', 'incompatible_loadout']);

// A failed purchase writes the bot's pre-trade state back as cold. While the
// job awaited the trade the bot may have been activated: its row is hot and
// belongs to the actor in the world (LifeState.hotRow, the AFK sync's rule);
// a cold write here would roll its wallet back although the items moved. The
// hot row is handed back unchanged and the cold side redoes the goal later.
function hotResult(state, reason) {
    const hot = LifeState.hotRow(state.characterId);
    return hot ? { state: hot, purchased: false, reason, wanted: false, remoteOffer: null } : null;
}

function retryAfterFailedPurchase(state, goal, reason) {
    const hot = hotResult(state, reason);
    if (hot) return Promise.resolve(hot);
    if (reason === 'no_affordable_offer') MarketTelemetry.noOffer();
    else if (GearMarks.sellerRefused(reason)) MarketTelemetry.offerChanged();
    else if (reason === 'purchase_failed' || reason === 'persist_failed') MarketTelemetry.purchaseFailed();
    const timestamp = Date.now();
    const retryState = {
        ...state,
        stats: {
            ...(state.stats || {}),
            marketWanted: {
                ...(state.stats?.marketWanted || {}),
                itemId: goal.target.itemId,
                itemName: goal.target.itemName,
                lastMissingAt: timestamp,
                // A want only the wish card backs lives with the build held now (MarketDemandIndex).
                decisionSeq: Number(state.stats?.decisionSeq) || 0,
                // What the bag holds once the want is met: its arrival clears it (BotLifeState.settleMarketWanted).
                held: Number(state.inventory?.[goal.target.itemId]?.amount || 0) + Math.max(1, Number(goal.target.amount) || 1),
                // Backed by the equipment plan: it lives until the plan drops it (MarketDemandIndex).
                plan: invoke('GameServer/Bot/Population/BotLifeState').planWants(state.stats?.equipmentPlan, goal.target.itemId)
            },
            marketLead: null
        }
    };
    const wanted = TradeChat.maybeAnnounceWanted(retryState, goal);
    const returnState = GoalExecutor.finishMarketVisit(wanted.state) || wanted.state;
    return LifeState.upsertState(returnState, 'market_no_offer_return').then((saved) => ({
        state: saved || returnState,
        purchased: false,
        reason,
        wanted: wanted.announced,
        remoteOffer: null
    }));
}

function finishBlockedPurchase(state, reason) {
    const hot = hotResult(state, reason);
    if (hot) return Promise.resolve(hot);
    const stats = {
        ...(state.stats || {}),
        marketWanted: null,
        marketLead: null
    };
    // The gear plan stays: a gear target that failed on the item reaches it as its mark
    // (GearMarks, raised by the caller), which its reviews plan without while the mark lasts.
    const completedState = { ...state, stats, timing: { ...(state.timing || {}), nextResolveAt: Date.now() } };
    const returning = GoalExecutor.finishMarketVisit(completedState) || completedState;
    return LifeState.upsertState(returning, `market_purchase_${reason}`).then((saved) => ({
        state: saved || returning,
        purchased: false,
        reason,
        remoteOffer: null
    }));
}

// A price refusal rejects one quote, not the underlying equipment goal.
// Preserve its plan and let the worker choose again on the saved state.
function replanAfterPriceRefusal(state) {
    const hot = hotResult(state, 'trade_meeting_purchase_price_changed');
    if (hot) return Promise.resolve(hot);
    // A refusal does not write an old state over a newer goal or purchase.
    // The caller asks the worker to review this current native snapshot.
    return Promise.resolve({ state: LifeState.cachedState(state.characterId) || state,
        purchased: false, reason: 'trade_meeting_purchase_price_changed', remoteOffer: null });
}

function priceRefused(state, line, count, board = null) {
    if (line?.custodyPolicy !== 1 && !line?.conditional) return false;
    board ||= invoke('GameServer/AfkTrade/AfkTradeService').boardIndex();
    const indexed = board.records.get(Number(line.recordId))?.find(row => Number(row.lineId) === Number(line.lineId));
    if (!indexed || Number(indexed.revision) !== Number(line.revision ?? line.expectedRevision)
        || Number(indexed.price) !== Number(line.price)) return false;
    return require('./MeetingPriceRefusals').rejects(indexed, count, state);
}

function observePurchase(offer, units, state) {
    try { MarketTelemetry.purchase(offer, units, {
        buyerCharacterId: state.characterId, buyerName: state.name, town: state.currentRegion
    }); } catch (error) { utils.infoWarn('BotMarket', 'committed purchase telemetry deferred: %s', error.message); }
}

// Buys `options.qty` (one by default) of a found offer for a cold bot: a
// board record through AfkTradeService (one deal transaction), otherwise an
// NPC or a configured city merchant. No goal or travel change; an NPC
// purchase records the bot as shopping unless options.keepActivity (a
// purchase made for it where it hunts).
function buyOffer(state, offer, options = {}) {
    if (!options.economyCommand && !MarketOpportunity.botCanBuy(offer)) return Promise.resolve({ purchased: false, blocked: true, reason: 'configured_supply_retired' });
    const qty = Math.max(1, Math.floor(Number(options.qty) || 1));
    const blocker = LifeState.marketPurchaseBlocker(state, offer, qty, { commanded: !!options.economyCommand });
    if (blocker) { if (Diagnostics.active()) purchaseObservation(state, offer.selfId, qty, undefined, 'purchase_refusal', blocker);
        return Promise.resolve({ purchased: false, blocked: true, reason: blocker }); }
    if (['afk_player_store', 'afk_bot_store'].includes(offer.sourceType)) {
        const AfkTrade = invoke('GameServer/AfkTrade/AfkTradeService');
        if (priceRefused(state, offer, qty))
            return Promise.resolve({ purchased: false, blocked: true, reason: 'trade_meeting_purchase_price_changed' });
        return AfkTrade.buyFromShop(
            state.characterId,
            offer.store,
            offer.selfId,
            qty,
            { lineId: offer.lineId, expectedPrice: offer.price, expectedRevision: offer.expectedRevision ?? offer.revision,
                coldState: state, autoEquip: options.autoEquip, economyCommand: options.economyCommand,
                funding: PurchaseFunding.nativeTerms(options, offer.selfId) }
        ).then((trade) => {
            if (trade.pending) return { state: LifeState.cachedState(state.characterId) || state, pending: true, meetingId: trade.meetingId,
                preparation: trade.preparationId || trade.token || null, purchased: false, units: 0, spent: 0 };
            const done = AfkTrade.committedTrade(trade, state.characterId);
            if (!done.committed) throw new Error('cold_state_sync_failed');
            // Native commit includes the buyer's experience exactly once.
            const buyer = done.state || state;
            const units = Number(trade.amount ?? trade.units ?? 0), spent = Number(trade.totalPrice ?? trade.spent ?? 0);
            if (Trace.detailed(state.characterId)) Trace.detail(trade.replayed ? { owner: state.characterId,
                phase: 'purchase_receipt', reason: 'replayed', actual: 0, spent: 0, receiptUnits: units, receiptSpent: spent,
                commandId: trade.economyCommand?.[0], sequence: trade.economyCommand?.[2],
                nativeId: Number(trade.eventId ?? trade.nativeId) } : { owner: state.characterId,
                phase: 'native_purchase', trigger: 'public_quote', reason: trade.replayed ? 'replayed' : 'committed',
                source: offer.sourceType, item: Number(offer.selfId), actual: units, spent, quote: Number(offer.price),
                town: offer.town, recordId: Number(offer.recordId), lineId: Number(offer.lineId),
                revision: Number(offer.expectedRevision ?? offer.revision), nativeId: Number(trade.eventId),
                commandId: trade.economyCommand?.[0], sequence: trade.economyCommand?.[2] });
            if (!trade.replayed) observePurchase(offer, units, buyer);
            if (Object.isExtensible(options)) options.economyCommand = trade.economyCommand;
            return { state: buyer, purchased: units > 0, units, spent, hot: done.hot,
                offer, sellerState: null, economyCommand: trade.economyCommand };
        }).catch((error) => {
            // A meeting in preparation already: one the buyer pays in waits (pending: its
            // command's answer waits for the preparation's end, PopulationService.resolveColdState);
            // any other (the seller's, or one the buyer only sells in) makes the line not for
            // sale to this buyer now, as a store busy with another buyer: the visit goes on as
            // on any line it could not buy (the next line, the NPC, or its end), no cooldown
            // set. As pending, nothing would end that wait: the unchanged row stepped the
            // bot again at once until it ended.
            if (error?.message === 'trade_meeting_preparation_busy') return { state: LifeState.cachedState(state.characterId) || state,
                ...(invoke('GameServer/AfkTrade/TradeMeetingService').paysInPreparation(state.characterId) ? { pending: true } : {}),
                purchased: false, units: 0, spent: 0, reason: 'trade_meeting_preparation_busy' };
            utils.infoWarn('BotMarket', 'AFK market purchase failed for %s: %s', state.name, error.message);
            const back = LifeState.cachedState(state.characterId) || state;
            const refusal = GearMarks.buyRefusal(error, invoke('Database').refused(error));
            // The writer refused for money (the bag, or the step's place in the money queue): a
            // purse short of the line, as the buyer's own check (funding_short).
            if (refusal === 'funding') {
                MarketTelemetry.fundingShort();
                return { state: back, purchased: false, blocked: true, reason: 'funding_short' };
            }
            // A refusal at the seller (its quote marked), the board's or the meeting's other
            // refusals, or another named writer refusal (its facts moved since the decision):
            // under its own name. Anything else, a broken invariant included, failed.
            if (refusal !== 'failed') return { state: back, purchased: false, reason: error?.message };
            FailureLog.note('economy.cold_board_buy', error);
            return { state: back, purchased: false, reason: 'purchase_failed' };
        });
    }
    const reserved = !options.economyCommand;
    if (reserved && !MarketOpportunity.reserve(offer, qty)) return Promise.resolve({ purchased: false, reason: 'offer_changed' });
    return buyNpcStack(state, offer.selfId, qty, Number(offer.price), PurchaseFunding.nativeTerms(options, offer.selfId), options.economyCommand, options.autoEquip).then(async (purchase) => {
        if (!purchase) {
            if (reserved) MarketOpportunity.release(offer, qty);
            return { purchased: false, reason: 'persist_failed' };
        }
        let updated = purchase.state;
        if (Object.isExtensible(options)) options.economyCommand = purchase.economyCommand;
        if (options.autoEquip !== false && Number(offer.equipSlot || 0) > 0) {
            try { updated = await LifeState.syncExternalInventory(state.characterId, 'afk_trade_npc_purchase', updated) || updated; }
            catch (error) { utils.infoWarn('BotMarket', 'committed NPC inventory delivery deferred: %s', error.message); }
        }
        return { state: updated, purchased: purchase.units > 0, units: purchase.units, spent: purchase.spent,
            offer, sellerState: null, hot: !!LifeState.hotRow(state.characterId), economyCommand: purchase.economyCommand };
    }).catch((err) => {
        if (reserved) MarketOpportunity.release(offer, qty);
        utils.infoWarn('BotMarket', 'cold purchase failed for %s: %s', state.name, err.message);
        return { purchased: false, reason: 'purchase_failed' };
    });
}

// What sells an item at a fixed price in each town: the NPC shops and the
// configured reserve (the city stores' shots and reserve gear lines: their stock
// never runs out for a cold bot, as the author's cold NPC restock had it).
// buyer: the bot's state (a reserve row naming its buyers: FixedShotOffers.offers).
function staticOffers(selfId, buyer) {
    return [...MarketOpportunity.npcOffersAll(selfId),
        ...MarketOpportunity.fixedStoreOffers(selfId, buyer)];
}

// The bot's round trip to a town in Adena, from its farming place
// (OfferOrder.tripCost); none to the town it is shopping in.
function tripFrom(state, timestamp = Date.now()) {
    return OfferOrder.purchaseTrip(state, spotId => invoke('GameServer/Bot/AI/SpotService').findById(spotId), timestamp);
}

// Keep the originating valuation through a trip. Zero is a real rate: it
// must not fall back to an unrelated funded item in the current packet.
function fundingTerms(options = {}) {
    const terms = {};
    if (typeof options.raidPreparationId === 'string') terms.raidPreparationId = options.raidPreparationId;
    if (options.wholeWallet === true) terms.wholeWallet = true;
    for (const name of ['r', 'root', 'valueHours', 'survivalCost', 'survivalShare', 'side']) {
        if (options[name] !== undefined && options[name] !== null && Number.isFinite(Number(options[name]))) {
            terms[name] = Number(options[name]);
        }
    }
    return terms;
}

// A buy goal's funding terms for its buyer and the native writer: its root's place in the
// money queue (PurchaseFunding.goalTerms reads the same plan.valueRate). The step is bought
// in town, where the held step's own check reads its purse by that place alone, its value
// per unit having chosen the seller (EconomyContext LEAF_CHECKS.shopping), as the hot buyer
// does (CompanionEquipmentShopping): no value cap, or the buyer refuses what the check admits.
function goalFunding(goal) {
    return goal?.plan?.weaponBridge === true ? { wholeWallet: true } : fundingTerms(PurchaseFunding.goalTerms(goal));
}

// The card's step for an arrival purchase: the plan's unit price, and the
// amount still missing. The goal is read from the held card on this state
// (NeedsEvaluator): its amount is the card's less what reached the bag or
// accepted incoming since the decision, the one progress count (a gear piece
// names none: one). Null when it names no price.
function arrivalStep(goal) {
    const unitPrice = Number(goal?.target?.adena);
    return unitPrice > 0 ? { unitPrice, amount: Math.max(1, Math.ceil(Number(goal.target.amount) || 1)) } : null;
}

// The money the bot's own buy orders hold (its buy shop's escrow) is its own, as the
// planner counts it: a purchase pays PurchaseFunding.payable over the bag and that escrow
// at its place in the money queue (the queue's higher rows already hold the bids' money).
const ownEscrow = state => invoke('GameServer/Bot/Economy/BotAfkMarketService').buyOrderEscrow(state.characterId);

// price: the unit price this money buys at (a board line's, else the NPC's). stepBids: the
// money of the step's own root bids its buyer takes back to pay (PurchaseFunding.payable).
function purchaseMoney(state, plan, spent = 0, price = plan.npcPrice, stepBids = 0) {
    const wallet = PurchaseFunding.budget(state);
    const limit = Number.isFinite(plan.money) ? Math.max(0, plan.money - spent) : Infinity;
    let funded;
    if (plan.purpose === 'clan') {
        // The treasury part was already credited by ClanMarketService. It
        // is excluded from personal free money before adding its remainder.
        const clanPart = Math.min(wallet, Math.max(0, Number(plan.tag?.clanPart || 0) - spent));
        funded = clanPart + PurchaseFunding.payable({ ...state, adena: wallet - clanPart }, ownEscrow(state),
            { free: true, ownClanErrand: { clanId: plan.tag?.clanId, selfId: plan.selfId } });
    } else {
        const terms = fundingTerms(plan);
        const options = { itemId: plan.selfId, ...terms };
        // An old errand has no valuation. It may still restore its actual
        // missing survival kit, never the former general purchasing cap.
        if (!terms.wholeWallet && (plan.purpose === 'shots' || (terms.r === undefined && terms.valueHours === undefined))) {
            const context = plan.economy?.kitCost ? plan.economy
                : invoke('GameServer/Bot/Economy/EconomyContext').keptKit(state, {},
                    plan.purpose === 'shots' ? { refreshBagHours: true } : undefined);
            const survival = PurchaseFunding.stockTerms(null, plan.selfId, PurchaseFunding.survivalTranche(context, plan.selfId, Number(price) || null));
            options.survivalCost = survival.survivalCost;
            if (survival.survivalShare !== undefined) options.survivalShare = survival.survivalShare;
            // The stock wish's rank at the price paid, not the estimate.
            if (plan.purpose === 'shots' && terms.r === undefined) {
                options.quoteScale = PurchaseFunding.quoteScale(context.price?.(plan.selfId), Number(price));
            }
        }
        funded = PurchaseFunding.payable(state, ownEscrow(state), options, null, stepBids);
    }
    return Math.max(0, Math.floor(Math.min(limit, funded)));
}

function purchaseTerms(state, plan, spent = 0, price = plan.npcPrice) {
    const terms = fundingTerms(plan);
    if (plan.purpose === 'clan') return { ...terms, free: true,
        clanPart: Math.min(PurchaseFunding.budget(state), Math.max(0, Number(plan.tag?.clanPart || 0) - spent)) };
    if (!terms.wholeWallet && (plan.purpose === 'shots' || (terms.r === undefined && terms.valueHours === undefined))) {
        const context = plan.economy?.kitCost ? plan.economy
            : invoke('GameServer/Bot/Economy/EconomyContext').keptKit(state, {},
                plan.purpose === 'shots' ? { refreshBagHours: true } : undefined);
        const unitPrice = Number(price) || null;
        const survival = PurchaseFunding.stockTerms(null, plan.selfId, PurchaseFunding.survivalTranche(
            context, plan.selfId, unitPrice));
        terms.survivalCost = survival.survivalCost;
        if (survival.survivalShare !== undefined) terms.survivalShare = survival.survivalShare;
        if (plan.purpose === 'shots' && terms.r === undefined) {
            const scale = PurchaseFunding.quoteScale(context.price?.(plan.selfId), Number(price));
            if (scale > 0) terms.quoteScale = scale;
        }
    }
    return terms;
}

// The one purchase path of a cold bot: every
// board purchase is a trip to the seller's town. planPurchase picks the town
// (OfferQuery.cheapestTown over the board and the NPC shops, the bot's round
// trip included; none to the town it is shopping in); acquire buys there at
// once when the bot stands in it, else leaves it an errand and starts the
// author's market trip (GoalExecutor.beginMarketTravel); on arrival
// tryPurchase buys the errand (buyHere). One trip per purchase.
function planPurchase(state, selfId, amount, options = {}) {
    const { money = Infinity, maxPrice = Infinity, npc = true, towns = null,
        timestamp = Date.now(), cost = null } = options;
    const AfkTrade = invoke('GameServer/AfkTrade/AfkTradeService');
    const board = AfkTrade.boardIndex();
    // The selected executable quote funds its own missing mandatory units.
    // A personal estimate never becomes a second purse held across the trip.
    let fundingContext;
    const accept = line => {
        if (options.npcOnly || options.backedOnly && (line.conditional || line.custodyPolicy === 1)) return false;
        // The lines the bot's build quotes (OfferQuery.admits, the build's reader); a
        // raid's supply too: graded shots sell to bots only from crafters' lines, most
        // of them conditional ads bought in a meeting.
        return OfferQuery.admits(line, state);
    };
    // The units other bots' trips claim are gone for this buyer (OfferQuery.takeableUnits).
    const countOf = line => Math.max(0, OfferQuery.takeableUnits(line, state)
        - (options.claimed?.get(`${line.recordId}:${line.lineId}`) || 0));
    const acceptFill = (line, count) => {
        const refused = priceRefused(state, line, count, board);
        if (refused) options.onPriceRefusal?.(line, count);
        return !refused;
    };
    const moneyForTown = (_town, npcPrice, lines) => {
        if (!options.currentFunding) return money;
        const first = lines.find(line => accept(line) && Number(line.price) > 0 && Number(line.price) <= maxPrice
            && countOf(line) >= 1 && Number(line.ownerId ?? line.sourceId) !== Number(state.characterId)
            && (!(npcPrice > 0) || Number(line.price) <= npcPrice));
        const price = Number(first?.price || npcPrice || 0);
        fundingContext ||= options.economy?.kitCost ? options.economy
            : invoke('GameServer/Bot/Economy/EconomyContext').keptKit(state, {},
                options.purpose === 'shots' ? { refreshBagHours: true } : undefined);
        return purchaseMoney(state, { ...options, economy: fundingContext, selfId: Number(selfId), npcPrice: price });
    };
    let plan;
    if (options.sourcePlan) {
        const source = options.sourcePlan;
        if (!source.town || towns && !towns.includes(source.town) || Number(source.selfId) !== Number(selfId)) return null;
        const quotes = (source.lines || []).map(entry => {
            const quoted = entry.line;
            if (!options.refreshSource) return quoted;
            // Earlier inputs bought from this shop may have advanced its
            // revision. Rebind only the same physical line at the same price
            // and custody; never broaden the producer's accepted sources.
            return board.records.get(Number(quoted.recordId))?.find(line =>
                line.lineId === Number(quoted.lineId) && line.storeType === quoted.storeType
                && line.ownerId === Number(quoted.ownerId) && line.selfId === Number(selfId)
                && line.price === Number(quoted.price) && line.enchant === Number(quoted.enchant || 0)
                && line.custodyPolicy === Number(quoted.custodyPolicy || 0));
        }).filter(Boolean);
        let npcPrice = 0;
        if (npc && Number.isSafeInteger(Number(source.npc)) && Number(source.npc) > 0) {
            const lineCost = (source.lines || []).reduce((sum, entry) => sum + Number(entry.price) * Number(entry.count), 0);
            const price = Number(source.npcPrice ?? (Number(source.cost) - lineCost) / Number(source.npc));
            if (staticOffers(selfId, state).some(offer => offer.town === source.town && Number(offer.price) === price)) npcPrice = price;
        }
        const filled = OfferQuery.fill(quotes, amount, { money: moneyForTown(source.town, npcPrice, quotes), maxPrice, npcPrice,
            excludeOwner: state?.characterId, accept, acceptFill, countOf });
        if (filled.units < amount) options.onUnfilled?.({ amount, planned: Number(source.npc || 0)
            + (source.lines || []).reduce((sum, entry) => sum + Number(entry.count), 0),
            money: moneyForTown(source.town, npcPrice, quotes), cost: Number(source.cost) });
        if (filled.units < amount || !Number.isFinite(Number(source.landed))) return null;
        plan = { ...filled, town: source.town, npcPrice, whole: true, spendBudget: moneyForTown(source.town, npcPrice, quotes),
            landed: filled.cost + Math.max(0, Number(source.landed) - Number(source.cost || 0)) };
    } else {
        plan = OfferQuery.cheapestTown(board, selfId, {
            amount, money, moneyForTown, maxPrice, towns, excludeOwner: state?.characterId, accept, acceptFill, countOf,
            requireRepeatable: options.purpose === 'raid_supply',
            npcOffers: npc ? staticOffers(selfId, state) : [], cost: cost || tripFrom(state, timestamp),
            quoteDepth: options.quoteDepth ? PriceDecision.QUOTE_DEPTH : 0
        });
        // An errand retains its finite quote depth, including a legal NPC
        // remainder. Arrival must not turn that selected source into a
        // partial buy or expand to the full public market.
        if (options.quoteDepth && !plan?.whole) plan = null;
    }
    // A reserved raid needs its whole missing stock. Check the actual mixed
    // quote plus the trip, rather than pricing every unit at the ceiling.
    // Reuse this planning pass at departure and arrival, with no second scan.
    if (options.purpose === 'raid_supply' && plan
        && (plan.units < amount || !Number.isFinite(plan.landed) || plan.landed > money)) plan = null;
    if (Diagnostics.active()) purchaseObservation(state, selfId, amount, money, 'purchase_plan', plan ? 'source_selected' : 'no_affordable_source',
        Trace.detailed(state.characterId) ? { planned: Number(plan?.units || 0), remaining: Math.max(0, amount - Number(plan?.units || 0)),
            cost: Number(plan?.cost), town: plan?.town, source: plan?.npc > 0 ? 'npc_and_board' : 'board', unitPrice: Number(plan?.npcPrice),
            caller: options.purpose || 'planPurchase' } : undefined);
    return plan ? { ...plan, selfId: Number(selfId), amount: Number(amount), money: plan.spendBudget ?? money, ...fundingTerms(options),
        ...(options.purpose ? { purpose: options.purpose } : {}), ...(options.tag ? { tag: options.tag } : {}) } : null;
}

// One new-purchase journey gate, shared by visible/cold goals and errands.
// Accepted obligations have their own custody/route owner; this gate does
// not cancel them or charge an already justified town visit twice.
// A craft's inputs and recipe: the basket that chose them already paid for them.
const CRAFT_PURPOSES = new Set(['wealth_craft', 'recipe', 'craft_input']);
function worthwhileTravel(state, plan, options = {}) {
    if (!plan || !(plan.units > 0)) return false;
    if (CRAFT_PURPOSES.has(options.purpose)) return true;
    if (options.purpose === 'raid_supply' && require('../Population/RaidSupplyPolicy').held(state)?.id === options.raidPreparationId) return true;
    if (options.purpose === 'clan' || options.purpose === 'siege_supply') return true;
    const context = options.economy || ColdEconomyDecision.economyFor(state);
    const route = context.trip?.details ? context.trip.details(plan.town)
        : EconomicTrip.read(state, plan.town, {
            origin: OfferOrder.farmingOrigin(state, id => invoke('GameServer/Bot/AI/SpotService').findById(id)) });
    // Mandatory stock may have no discretionary wish row;
    // its marginal benefit is still the shared stock input.
    const valuation = { ...context, itemUsefulness: id => {
        const known = Number(context.itemUsefulness?.(id));
        if (known > 0) return known;
        for (const kind of ['shots', 'potions', 'scrolls']) {
            const stock = context.stock?.(kind);
            if (Number(stock?.itemId) === Number(id)) return Number(stock.benefitPerUnit || 0);
        }
        return known;
    } };
    return EconomicValuation.tripPays(valuation, plan, route, options);
}
// The visit ended: completed.
function endVisit(current) {
    return { ...current, stats: { ...current.stats,
        townVisit: current.stats?.townVisit ? { ...current.stats.townVisit, completed: true } : null } };
}
// Bounded per-visit guard capping non-sale visits to at most one inline conditional
// meeting per item (shots, safe-enchant scrolls): subsequent passes on the same visit
// fall back to backed shops and NPCs instead of re-staging a conditional ad whether
// the first meeting was refused or only partially filled.
const INLINE_MEETING_LIMIT = 4096;
const inlineMeetingVisits = new Map();
function visitKey(state) {
    const visit = state?.stats?.townVisit;
    return visit ? `${visit.town || ''}:${Number(visit.startedAt || 0)}:${visit.reason || ''}`
        : `${state?.currentRegion || ''}:${Number(state?.timing?.activityStartedAt || 0)}`;
}
function inlineMeetingTried(state, selfId) {
    const id = Number(state?.characterId), item = Number(selfId);
    if (!(id > 0) || !(item > 0)) return false;
    const key = `${id}:${item}`;
    const seen = inlineMeetingVisits.get(key);
    if (seen !== visitKey(state)) return false;
    inlineMeetingVisits.delete(key);
    inlineMeetingVisits.set(key, seen);
    return true;
}
function rememberInlineMeeting(state, selfId) {
    const id = Number(state?.characterId), item = Number(selfId);
    if (!(id > 0) || !(item > 0)) return;
    const key = `${id}:${item}`;
    inlineMeetingVisits.delete(key);
    inlineMeetingVisits.set(key, visitKey(state));
    if (inlineMeetingVisits.size > INLINE_MEETING_LIMIT)
        inlineMeetingVisits.delete(inlineMeetingVisits.keys().next().value);
}

// A supplier's (crafter, spoiler, station trader) board stock of C/B/A gear and a crafter's graded
// shots (CrafterStock) at a town visit. First it pays
// the store the cost of the consigned units it no longer holds (sold on the board, in a
// meeting or while hot), each payment journalled as the fixed_wts purchase it stands
// for; then it restocks on consignment (no adena; stats.gnomeStock owes the units; its
// listing sells them between their cost and their ceiling) from the reserve rows sold
// to its role, each grade within its hourly allowance, and the shots it crafts at the
// cheapest store price. Returns the state.
async function crafterStock(state) {
    const Stock = require('./CrafterStock');
    let current = state;
    if (!Stock.roleOf(current)) return current;
    const parked = new Map(), gradedShots = require('./ProductionPolicy').GRADED_SHOTS;
    if (Stock.isCrafter(current)) {
        const Warehouse = require('./BotWarehouseService');
        const unloaded = await Warehouse.unloadShots(current);
        current = unloaded.state;
        if (unloaded.aborted || LifeState.hotRow(current.characterId)) return current;
        for (const row of await invoke('Database').fetchWarehouseItems(current.characterId)) {
            const id = Number(row.selfId);
            if (gradedShots.has(id)) parked.set(id, Number(parked.get(id) || 0) + Number(row.amount));
        }
        if (parked.size && Stock.carryRoom(current) > 0 && invoke('GameServer/Bot/Economy/BotImprovementService').inTown(current)) {
            const collected = await Warehouse.releaseCold(current, { inTown: true, crafterShotsOnly: true });
            if (collected.aborted || collected.reason === 'economy_state_changed' || LifeState.hotRow(current.characterId)) return collected.state;
            if (collected.released) current = collected.state;
            for (const item of collected.items) parked.set(item.selfId, parked.get(item.selfId) - item.amount);
        }
    }
    const board = invoke('GameServer/AfkTrade/AfkTradeService').boardIndex(), now = Date.now();
    const { SELL } = require('../../AfkTrade/BoardIndex');
    const listed = board.ownerLines(Number(current.characterId)).filter(line => line.storeType === SELL);
    const parkedFor = id => parked.get(id) || 0;
    const heldFor = id => Math.max(0, Number(current.inventory?.[id]?.amount || 0)
        - Number(current.inventory?.[id]?.equippedCount ?? (current.inventory?.[id]?.equipped ? 1 : 0)))
        + parkedFor(id) + listed.filter(line => Number(line.selfId) === id && (!gradedShots.has(id) || line.custodyPolicy !== 1))
            .reduce((sum, line) => sum + Number(line.count || 0), 0);
    for (const pay of Stock.settlement(current, heldFor)) {
        const row = current.stats.gnomeStock[pay.selfId];
        let result;
        try {
            result = await invoke('Database').payConsignment(current.characterId, { amount: pay.money, coldState: current,
                statsPatch: { gnomeStock: { [pay.selfId]: { ...row, owed: Number(row.owed) - pay.units } } } });
        } catch (error) { result = { ok: false, error }; }
        if (!result?.ok) {
            FailureLog.note('economy.consignment_pay', result?.error || Error(result?.reason || 'consignment_pay_refused'));
            break;
        }
        current = require('./NpcPurchaseBasket').acceptResult(current, result);
        // The store row paid: its own role's row of its town, else any store row of the item
        // (a shot has none: the journal names the crafter's town).
        const stores = (FixedShotOffersMod ||= require('./FixedShotOffers')).offers(pay.selfId, current, { consignment: true }),
            ownRows = stores.filter(entry => Array.isArray(entry.buyerClasses) || entry.buyerRole);
        const rows = ownRows.length ? ownRows : stores;
        observePurchase({ ...(rows.find(entry => entry.town === current.currentRegion) || rows[0]),
            selfId: pay.selfId, price: pay.cost, sellerKind: 'fixed' }, pay.units, current);
    }
    // Its store town (SupplierRoles.storeTown), decided here and held until its next
    // restock; the restock stocks for that town's demand, where it lists.
    const storeTown = (SupplierRolesMod ||= require('./SupplierRoles')).storeTown(current);
    const seated = storeTown && storeTown !== current.stats?.storeTown?.town ? { town: storeTown, at: now } : null;
    if (seated && Diagnostics.active()) Diagnostics.count('supplier_town', current.stats?.storeTown ? 'moved' : 'seated', storeTown);
    const town = storeTown || current.stats?.storeTown?.town || current.currentRegion;
    const plan = Stock.restock(current, { offers: Stock.townOffers(current), heldFor, parkedFor, now,
        ...Stock.townSupply(board, town, current.characterId),
        demandFor: id => (MarketDemandMod ||= require('./MarketDemand')).forecast(id, town,
            { board, ownerId: Number(current.characterId), timestamp: now, plans: (PlanDemandMod ||= require('./PlanDemand')).units })?.applicableUnits || 0 });
    const allowance = plan.allowance && Object.fromEntries(Object.entries(plan.allowance).map(([grade, pool]) => [grade, { ...pool }]));
    for (const row of plan.rows) {
        const bought = await buyNpcStack(current, row.selfId, row.amount, row.unit, { free: true }, null, false, { consigned: true })
            || { state: current, units: 0 };
        current = bought.state;
        if (allowance?.[row.grade]) allowance[row.grade].pieces += row.amount - Number(bought.units || 0);
        if (bought.hot) break;
    }
    if (plan.rows.length || seated) current = { ...current, stats: { ...current.stats,
        ...(plan.rows.length ? { gnomeAllowance: allowance } : {}), ...(seated ? { storeTown: seated } : {}) } };
    return current;
}

// A station trader's step (SupplierRoles), on the state its step's saved round left
// (PopulationService.resolveColdState: that save took its board settlements into its bag):
// it settles and restocks its consigned gear
// (crafterStock) and lists its bag on its shop in its own town (the board sale of a
// market visit: BotAfkMarketService.saleDecision, listOnBoard); it steps again at
// its next raise (ColdSimulationKernel: event_driven). Returns the state.
async function stationTraderReview(state, timestamp = Date.now()) {
    let current = await crafterStock(state);
    if (LifeState.hotRow(current.characterId)) return current;
    const Afk = invoke('GameServer/Bot/Economy/BotAfkMarketService');
    const board = await Afk.listOnBoard(current, { decided: Afk.saleDecision(current, { now: timestamp }), now: timestamp });
    current = board.state || current;
    return await LifeState.upsertState(current, 'station_trader_review') || current;
}

// Buys a plan in the town the bot stands in: each board line one deal, then
// the NPC for the rest (also the units of a line that changed meanwhile),
// within the plan's money. Returns { state, units, spent, hot }.
async function buyHere(state, plan, options = {}) {
    const AfkTrade = invoke('GameServer/AfkTrade/AfkTradeService');
    let current = state;
    let units = 0;
    let spent = 0;
    let priceRefused = false;
    let transientReason = null;
    const result = value => {
        const out = priceRefused ? { ...value, priceRefused: true } : value;
        if (transientReason && !out.units && !out.pending && !out.hot) return { ...out, reason: transientReason };
        return out;
    };
    for (const entry of plan.lines || []) {
        if (current.phase !== 'cold' || LifeState.hotRow(current.characterId)) return { state: current, units, spent, hot: true };
        if (units >= plan.amount) break;
        const offer = AfkTrade.offerOf(entry.line, plan.town);
        if (!offer || Number(offer.price) !== Number(entry.price)) {
            transientReason ||= 'offer_changed';
            continue;
        }
        const count = Math.max(0, Math.min(entry.count, plan.amount - units,
            Math.floor(purchaseMoney(current, plan, spent, Number(offer.price)) / Number(offer.price))));
        if (!(count > 0)) continue;
        const bought = await buyOffer(current, offer, { qty: count, autoEquip: options.autoEquip === true, ...purchaseTerms(current, plan, spent, Number(offer.price)) });
        current = bought.state || current;
        if (bought.pending) return result({ state: current, units, spent, pending: true, meetingId: bought.meetingId, preparation: bought.preparation || null });
        if (!bought.purchased) {
            if (bought.reason === 'trade_meeting_purchase_price_changed') priceRefused = true;
            if (['offer_changed', 'trade_meeting_preparation_busy', 'trade_meeting_preparation_changed',
                'trade_meeting_backpressure', 'trade_meeting_purchase_price_changed'].includes(bought.reason)) {
                transientReason ||= bought.reason;
            }
            continue;
        }
        units += Number(bought.units || 0);
        spent += Number(bought.spent || 0);
        if (bought.hot || LifeState.hotRow(current.characterId)) return { state: current, units, spent, hot: true };
    }
    if (current.phase !== 'cold' || LifeState.hotRow(current.characterId)) return { state: current, units, spent, hot: true };
    if (options.skipNpc) return result({ state: current, units, spent, hot: false });
    // A saved plan may predate bot shops using these places or a rate change. Only a current
    // NPC/shot-table quote in this town can supply its remainder.
    const quotedPrice = Number(plan.npcPrice || 0);
    const npcPrice = staticOffers(plan.selfId, current).some((offer) => offer.town === plan.town
        && Number(offer.price) === quotedPrice) ? quotedPrice : 0;
    const money = npcPrice > 0 ? purchaseMoney(current, plan, spent) : 0;
    const rest = npcPrice > 0 ? Math.max(0, Math.min(plan.amount - units, Math.floor(money / npcPrice))) : 0;
    if (Diagnostics.active()) purchaseObservation(current, plan.selfId, plan.amount - units, money, 'npc_remainder',
        !npcPrice ? 'no_current_npc_quote' : rest < plan.amount - units ? 'funding_partial' : 'funded',
        Trace.detailed(current.characterId) ? { planned: rest, actual: units, unitPrice: npcPrice, source: 'npc', town: plan.town } : undefined);
    const realSeller = NpcRestock.quoteFor(plan.selfId, plan.town, npcPrice);
    if (options.deferRealNpc && realSeller) return result({ state: current, units, spent, hot: false,
        ...(priceRefused && rest > 0 ? { npcDeferred: true } : {}) });
    if (rest > 0) {
        let bought;
        // The bot's own goal or errand buy at a real NPC (options.basket) restocks its kit in
        // the same deal, as a player buys his potions with his order; the kit lines are funded
        // by their own survival tranches, as at the visit's restock. A clan errand's deal
        // (options.errand alone) buys the clan's order only: the treasury credit pays for the
        // order, the kit waits for the bot's own restock.
        if (realSeller && (options.basket || options.errand)) {
            const offer = realSeller, kit = !!options.basket && !plan.raidPreparationId && plan.wholeWallet !== true;
            const shots = kit && ShotStock.planForState(current).selfId !== Number(plan.selfId);
            if (shots) {
                const own = await require('./BotWarehouseService').restockPersonalShots(current);
                if (own.aborted || LifeState.hotRow(current.characterId)) return result({ state: own.state, units, spent, hot: true });
                current = own.state;
            }
            const withdrawal = shots && await invoke('GameServer/Clan/ClanConsumableSupply').forColdShots(current, { limitLoad: true });
            if (withdrawal) current = withdrawal.state;
            const baskets = NpcRestock.collect(current, { town: plan.town, seller: offer,
                shots, shotRefillTarget: withdrawal?.target,
                potions: kit
                    && invoke('GameServer/Bot/AI/HealingPotionStock').purchasePotionFor(current).selfId !== Number(plan.selfId),
                scrolls: kit && Number(plan.selfId) !== 736,
                extras: [{ selfId: plan.selfId, amount: rest, offer, funding: purchaseTerms(current, plan, spent),
                    source: options.basket ? 'goal' : undefined, errand: options.errand, autoEquip: options.autoEquip === true }] });
            if (baskets[0]) {
                const Basket = require('./NpcPurchaseBasket'); // lazy: optional, a purchase only
                const receipt = await Basket.purchase(current, baskets[0]).catch(error => {
                    if (!Basket.finalRefusal(error)) throw error;
                    utils.infoWarn('BotMarket', 'goal purchase refused for %s: %s', current.characterId, error.message);
                    return null;
                });
                const line = receipt?.lines.find(row => Number(row.selfId) === Number(plan.selfId));
                bought = receipt?.ok ? { ...receipt, units: Number(line?.amount || 0),
                    spent: Number(line?.amount || 0) * npcPrice } : null;
            }
        } else bought = await buyNpcStack(current, plan.selfId, rest, npcPrice, purchaseTerms(current, plan, spent),
            null, options.autoEquip === true, { errand: options.errand });
        if (bought) {
            current = bought.state;
            units += bought.units;
            spent += bought.spent;
            if (bought.hot || LifeState.hotRow(current.characterId)) return {
                state: LifeState.hotRow(current.characterId) || current, units, spent, hot: true };
        }
    }
    if (Diagnostics.active()) purchaseObservation(state, plan.selfId, plan.amount, plan.money, 'purchase_result',
        units >= plan.amount ? 'filled' : npcPrice > 0 && money < (plan.amount - units) * npcPrice ? 'funding_partial'
            : Number(plan.units || 0) < plan.amount ? 'supply_partial' : 'source_changed_or_refused',
        Trace.detailed(state.characterId) ? { planned: Number(plan.units), actual: units, remaining: Math.max(0, plan.amount - units), spent, town: plan.town } : undefined);
    return result({ state: current, units, spent, hot: false });

}

// The NPC part of a stack purchase, the author's fenced cold write
// (Database.purchaseNpcInventoryItem, as his cold shot restock made it): the
// bag and the wallet in one transaction, the cold state following. null when
// refused.
// attribution.consigned: a supplier's restock from its reserve row on consignment
// (CrafterStock): no adena moves, the units owed are written with the purchase.
async function buyNpcStack(state, selfId, amount, unitPrice, funding = {}, original = null, autoEquip = true, attribution = {}) {
    const Basket = require('./NpcPurchaseBasket');
    const consigned = attribution.consigned === true;
    const seller = consigned ? null : Basket.sellerFor(selfId, state.currentRegion, unitPrice);
    if (!seller) {
        // Configured town merchants retain their native singleton owner;
        // they cannot be attributed to a physical NPC's shop list.
        // A consigned restock executes against the crafter's own offer (a shot has no
        // store row in most towns).
        const configured = () => consigned ? require('./CrafterStock').consignOffer(state, selfId, unitPrice)
            : MarketOpportunity.fixedStoreOffers(selfId, state).find(offer =>
                offer.town === state.currentRegion && Number(offer.price) === unitPrice);
        const offer = configured();
        if (!offer) return null;
        // The row's server stock (FixedShotOffers.take): what it does not hold is refused,
        // and what the purchase did not take goes back.
        const FixedStock = require('./FixedShotOffers');
        const granted = FixedStock.take(selfId, amount);
        if (!(granted > 0)) return null;
        amount = granted;
        const Commit = require('./EconomyCommit');
        const template = require('../../Item/ItemTemplateIndex').find(invoke('GameServer/DataCache').items, Number(selfId));
        let result, admitted;
        try { admitted = await Commit.admit(state, Commit.KINDS.npcBuy, original); } catch (error) {
            FixedStock.restore(selfId, granted);
            throw error;
        }
        try { result = await invoke('Database').purchaseNpcInventoryItem(state.characterId, {
            selfId, amount, unitPrice, autoEquip, consigned, name: template?.template?.name || `Item ${selfId}`,
            stackable: !!template?.etc?.stackable, slot: Number(template?.etc?.slot || 0),
            coldState: admitted.state, economyCommand: admitted.command,
            statsPatch: consigned ? require('./CrafterStock').consignPatch(admitted.state, offer, amount) : null,
            errands: attribution.errand ? [{ errand: attribution.errand, units: amount, spent: amount * unitPrice }] : [],
            funding: { ...funding, itemId: selfId }, validate: () => {
                if (!configured()) throw Error('configured_quote_changed');
            }
        }); } finally {
            Commit.finish(state.characterId, admitted.command);
            FixedStock.restore(selfId, granted - (result?.ok ? Math.min(granted, Number(result.amount) || 0) : 0));
        }
        if (!result?.ok) return null;
        const current = Basket.acceptResult(admitted.state, result);
        // A consigned unit is journalled when the crafter pays for it (crafterStock).
        if (!result.replayed && !consigned) observePurchase(offer, result.amount, current);
        return { ...result, state: current, units: Number(result.amount),
            economyCommand: admitted.command, hot: !!LifeState.hotRow(state.characterId) };
    }
    const purchase = await Basket.purchase(state, { seller, original,
        lines: [{ selfId, amount, unitPrice, autoEquip, funding: { ...funding, itemId: selfId } }] });
    if (!purchase?.ok) return null;

    return purchase;

}

// The bot's errand while it still stands (ERRAND_MS), else null.
function pendingErrand(state, timestamp = Date.now()) {
    const errands = CombinedErrands.pending(state, timestamp);
    return errands.find(errand => errand.town === state?.currentRegion) || errands[0] || null;
}

function errandGoal(errand) {
    return { type: 'market_errand', status: 'active', target: { itemId: errand.selfId, amount: errand.amount },
        plan: { expectedBenefit: 'market_errand', marketTown: errand.town, purpose: errand.purpose } };
}

// Reuse the nullable native tag for the two bounded source flags. A one-
// element route tag replaces null without growing each of eight obligations.
function savedRouteTag(options) {
    if (options.tag != null) return options.tag;
    return options.quoteDepth ? [options.npc === false ? -5 : 5] : options.npc === false ? [-1] : null;
}

function savedRoute(errand) {
    const tag = errand.tag;
    if (Array.isArray(tag) && tag.length === 1 && [5, -5, -1].includes(tag[0])) {
        return { npc: tag[0] > 0, quoteDepth: Math.abs(tag[0]) === 5 ? 5 : undefined, tag: null };
    }
    return { npc: errand.npc !== false && (tag?.offer?.sourceType === undefined || tag.offer.sourceType === 'npc'),
        quoteDepth: errand.quoteDepth, tag };
}

// A cold bot needs `amount` of an item for `purpose` (a shot restock, a
// clan order...): it buys where it stands when that town is the cheapest
// with the trip, else it keeps an errand and goes there. A crafter's input or
// recipe is bought only in the town it stands in, never on an errand (the
// craft is made from the bag, as a C4 crafter does; temporary: cross-town
// craft errands return when the market is redesigned).
// Returns { state, bought, units, traveling, plan }; `persist` false leaves
// the state unsaved (a caller that saves it). A bot in a party keeps the
// errand: its party's market break takes it there (NeedsEvaluator).
async function acquire(state, selfId, amount, options = {}) {
    const current = LifeState.cachedState(state.characterId) || state;
    if (require('../Population/RaidSupplyPolicy').siege(current)) return { state: current, bought: false, units: 0,
        traveling: false, plan: null, reason: 'siege_supply_reserved' };
    // ARCH-NOTE: a saved cap outlives the packet that admitted it. Recheck
    // at planning, arrival and each debit using the originating valuation.
    options = { ...options, currentFunding: true };
    if (options.persist !== false && ['shots', 'raid_supply'].includes(options.purpose)) {
        const withdrawal = await invoke('GameServer/Clan/ClanConsumableSupply')
            .forShotOrder(state, selfId, amount, options, options.existingErrand);
        if (withdrawal) {
            state = withdrawal.state;
            amount -= withdrawal.amount;
            if (amount <= 0) return { state, bought: false, supplied: true, units: withdrawal.amount, spent: 0, traveling: false, plan: null };
        }
    }
    const hasConditionalLine = candidate => !!candidate?.lines?.some(entry => entry.line?.custodyPolicy === 1 || entry.line?.conditional);
    const here = state.activity === 'shopping' ? state.currentRegion : null, craft = CRAFT_PURPOSES.has(options.purpose);
    const visitTown = craft ? here : state.stats?.travel?.townName || here;
    const local = visitTown ? planPurchase(state, selfId, amount, { ...options, towns: [visitTown] }) : null;
    let plan = local || (craft ? null : planPurchase(state, selfId, amount, options));
    if (local && hasConditionalLine(local) && !options.backedOnly && !options.sourcePlan) {
        const alt = planPurchase(state, selfId, amount, { ...options, towns: null, backedOnly: true });
        if (alt && alt.town !== local.town && alt.units >= local.units && Number(alt.landed) < Number(local.landed)) {
            plan = craft ? planPurchase(state, selfId, amount, { ...options, towns: [visitTown], backedOnly: true }) : alt;
        }
    }
    if (Diagnostics.active()) purchaseObservation(state, selfId, amount, options.money, 'acquire_request', plan ? 'planned' : 'no_source',
        Trace.detailed(state.characterId) ? { planned: Number(plan?.units || 0), caller: options.purpose || 'acquire', town: plan?.town } : undefined);
    if (!plan) return { state, bought: false, units: 0, traveling: false, plan: null };
    if (!worthwhileTravel(state, plan, options)) return { state, bought: false, units: 0,
        traveling: false, plan, reason: 'purchase_trip_not_worthwhile' };
    if (state.activity === 'shopping' && plan.town === state.currentRegion) {
        const bought = await buyHere(state, plan);
        return { state: bought.state, bought: bought.units > 0, units: bought.units, spent: bought.spent, traveling: false, plan, hot: bought.hot, pending: !!bought.pending };
    }
    const errand = { selfId: Number(selfId), amount: Number(amount), town: plan.town, money: Number.isFinite(plan.money) ? plan.money : null,
        maxPrice: Number.isFinite(options.maxPrice) ? options.maxPrice : null, purpose: options.purpose || 'supply',
        tag: savedRouteTag(options), at: Number(options.timestamp || Date.now()), ...fundingTerms(options) };
    const withErrand = CombinedErrands.enqueue(state, errand);
    const from = state.activity === 'shopping' ? { ...withErrand, activity: 'hunting' } : withErrand;
    const travel = state.party?.partyId || state.partyId || (state.activity === 'shopping' && state.stats?.townVisit?.completed !== true)
        ? null : GoalExecutor.beginMarketTravel(from, errandGoal(errand));
    if (travel && state.activity === 'shopping') travel.stats.marketReturn = state.stats?.marketReturn || travel.stats.marketReturn;
    const next = travel || withErrand;
    if (Diagnostics.active()) purchaseObservation(state, selfId, amount, options.money, 'market_travel', travel ? 'departed' : state.party?.partyId || state.partyId ? 'party_wait' : 'town_visit_wait',
        Trace.detailed(state.characterId) ? { errandAt: errand.at, town: errand.town, planned: Number(plan.units), caller: errand.purpose } : undefined);
    // errandAt: this call left the errand (a clan credit travels with it).
    if (options.persist === false) return { state: next, bought: false, units: 0, traveling: !!travel, plan, errandAt: errand.at };
    const saved = await LifeState.upsertState(next, travel ? `market_errand_${errand.purpose}` : 'market_errand_kept');
    // The trip decided: its board lines are the bot's until the errand ends (BoardClaims).
    if (saved) BoardClaims.claimErrand(state.characterId, errand, plan.lines);
    return { state: saved || next, bought: false, units: 0, traveling: !!travel && !!saved, plan, errandAt: saved ? errand.at : null };
}

// A selected craft's total inputs, rather than independent blind requests.
// Board inputs keep their deals; local NPC remainders settle by real seller.
// Re-entry checks the current bag, so already acquired inputs are not bought
// again before the craft has actually consumed them.
async function acquireMaterials(state, requirements) {
    if (requirements.length > 12) {
        let current = state, spent = 0, units = 0;
        for (let at = 0; at < requirements.length; at += 12) {
            const part = await acquireMaterials(current, requirements.slice(at, at + 12));
            current = part.state; spent += part.spent; units += part.units;
            if (!part.ready || part.hot) return { ...part, state: current, spent, units };
        }
        return { state: current, ready: true, spent, units };
    }
    let current = state, spent = 0, units = 0, short = '';
    const extras = [];
    let reservedState = null, reserved = null;
    const held = (value, id) => {
        if (reservedState !== value) {
            reserved = invoke('GameServer/Bot/Economy/ItemDisposition').reservedEquipmentAmounts(value);
            reservedState = value;
        }
        return require('./WealthCraftDecision').freeOf(value, id, reserved);
    };
    for (const requirement of requirements) {
        const missing = Math.max(0, Number(requirement.amount) - held(current, requirement.selfId));
        if (!missing) continue;
        const options = requirement.options || {};
        const terms = { ...options, selfId: Number(requirement.selfId),
            money: purchaseMoney(current, { ...options, selfId: Number(requirement.selfId) }) };
        const plan = planPurchase(current, requirement.selfId, missing, terms);
        if (!plan || current.activity !== 'shopping' || plan.town !== current.currentRegion) {
            const bought = await acquire(current, requirement.selfId, missing, options);
            current = bought.state || current; spent += Number(bought.spent || 0); units += Number(bought.units || 0);
            if (bought.pending || bought.hot || bought.traveling || current.stats?.marketErrand) return { ...bought, state: current, ready: false, spent, units };
            short ||= bought.reason || (bought.plan ? 'bought_less' : '');
            continue;
        }
        const board = await buyHere(current, plan, { deferRealNpc: true });
        current = board.state; spent += board.spent; units += board.units;
        if (board.pending) return { ...board, state: current, ready: false, spent, units };
        if (board.hot) return { state: current, ready: false, hot: true, spent, units };
        const left = Math.max(0, Number(requirement.amount) - held(current, requirement.selfId));
        if (left > 0) short ||= 'line_sold';
        const offer = options.npc === false ? null
            : NpcRestock.quoteFor(requirement.selfId, current.currentRegion, Number(plan.npcPrice) || null);
        if (offer && left > 0 && offer.price <= Number(options.maxPrice ?? Infinity)) extras.push({
            selfId: requirement.selfId, amount: left, offer, money: Math.max(0, terms.money - board.spent),
            funding: purchaseTerms(current, { ...terms, npcPrice: offer.price }) });
    }
    const result = await NpcRestock.purchase(current, {
        town: current.currentRegion, extras, potions: false, scrolls: false, shots: false });
    current = result.state;
    for (const receipt of result.receipts) { spent += Number(receipt.spent || 0); units += Number(receipt.units || 0); }
    return { state: current, spent, units, hot: !!LifeState.hotRow(current.characterId), short,
        ready: requirements.every(row => held(current, row.selfId) >= Number(row.amount)) };
}

// A clan errand that ends returns the clan's credit it did not spend, once its
// end is saved. Its goal ends with it: the goal reads the pending errands.
function endErrand(characterId, errand, spent, saved) {
    return saved ? invoke('GameServer/Clan/ClanPurchaseCredit').returnUnspent(characterId, errand, spent) : null;
}

// A wealth craft's errand (an input, or the recipe it learns) that ended without its
// fill: the craft is refused until the bot reads the market anew (WealthCraftDecision's
// refusal mark, the craft's own outcome), so its next step does not send the bot for the
// same purchase again. null: no wealth craft of the bot's sent this errand.
function wealthMiss(state, errand) {
    const job = state.stats?.wealthCraft;
    if (job?.outcome !== 'buying' || !['wealth_craft', 'recipe'].includes(errand.purpose)) return null;
    const recipe = invoke('GameServer/Items/C4RecipeItems').resolveByRecipeId(Number(job.recipeId));
    if (!recipe || errand.purpose === 'recipe' && Number(recipe.recipeItemId) !== Number(errand.selfId)) return null;
    return require('./WealthCraftDecision').refusedMark(state, job.recipeId);
}

// On arrival: the errand of the town the bot stands in, bought there (the
// plan made again for this town, as the board stands now); what it bought
// stays as stats.lastErrand for the job that sent it (a clan's order).
// Returns null without one, or when it lapsed (ERRAND_MS: the job that sent
// it plans again).
async function buyErrand(state, options = {}) {
    let errand = pendingErrand(state);
    if (!errand || state.activity !== 'shopping' || errand.town !== state.currentRegion) return null;
    if (errand.purpose === 'clan' && Number(state.stats?.clanId) !== Number(errand.tag?.clanId)) {
        // The buyer left the clan on its way: the treasury credit it carries is not spent;
        // the errand ends here like one with no plan left, and the credit goes back.
        const dropped = await LifeState.upsertState(CombinedErrands.complete(state, errand), 'market_errand_no_offer');
        const refunded = await endErrand(state.characterId, errand, 0, dropped);
        return { state: refunded?.state || dropped || state, purchased: false, units: 0, reason: 'market_errand_no_offer' };
    }
    // A meeting settles after this lifecycle command has returned. Its
    // delivered materials are already in the bag, while the old errand can
    // still describe the whole earlier deficit. Recompute this producer's
    // missing input before asking another seller for it.
    let amount = Number(errand.amount);
    if (errand.purpose === 'shots') {
        const plan = ShotStock.planForState(state);
        if (ShotStock.isPersonalShot(state, errand.selfId)) {
            const held = Number(state.inventory?.[plan.selfId]?.amount || 0) + ShotStock.beginnerAmount(state, plan);
            const target = require('./TownShotLoad').limitTarget(state, plan, held + amount);
            const own = await require('./BotWarehouseService').restockPersonalShots(state, target, errand);
            if (own.aborted || LifeState.hotRow(state.characterId)) return { state: own.state, purchased: false, reason: 'bot_went_hot' };
            state = own.state;
            const collected = own.items.reduce((total, item) => total + item.amount, 0);
            amount = Math.max(0, target - held - collected);
            if (collected > 0) {
                const active = CombinedErrands.pending(state).find(row => CombinedErrands.key(row) === CombinedErrands.key(errand)
                    && Number(row.at) === Number(errand.at));
                if (!active) return { state, purchased: false, units: collected, reason: 'warehouse_stock_filled' };
                errand = active;
            }
        }
    }
    if (['shots', 'raid_supply'].includes(errand.purpose)) {
        const withdrawal = await invoke('GameServer/Clan/ClanConsumableSupply').forShotOrder(state, errand.selfId, amount, errand, errand);
        if (withdrawal) {
            state = withdrawal.state;
            amount -= withdrawal.amount;
            if (amount <= 0) return { state, purchased: false, improved: true, units: withdrawal.amount, reason: 'clan_stock_filled' };
            errand = { ...errand, amount };
        }
    }
    const job = state.stats?.wealthCraft;
    if (errand.purpose === 'wealth_craft' && job?.outcome === 'buying') {
        const recipe = invoke('GameServer/Items/C4RecipeItems').resolveByRecipeId(Number(job.recipeId));
        const required = recipe && require('./CraftProfitPolicy').requirements(recipe, Number(job.batches));
        if (required?.has(Number(errand.selfId))) {
            const held = require('./WealthCraftDecision').freeOf(state, errand.selfId);
            amount = Math.min(amount, Math.max(0, Number(required.get(Number(errand.selfId))) - held));
        }
    }
    let refusedAtPlanning = false;
    const terms = { towns: [errand.town], purpose: errand.purpose, ...savedRoute(errand), ...fundingTerms(errand),
        ...(errand.purpose === 'clan' ? { backedOnly: true } : {}),
        onPriceRefusal: () => { refusedAtPlanning = true; },
        money: errand.money ?? Infinity, maxPrice: errand.maxPrice ?? Infinity };
    const plan = amount > 0 ? planPurchase(state, errand.selfId, amount,
        { ...terms, money: purchaseMoney(state, { ...terms, selfId: errand.selfId }) }) : null;
    // The bot's own errand restocks its kit in the same deal; a clan errand buys its order alone.
    const bought = plan ? await buyHere(state, plan, { ...options, basket: errand.purpose !== 'clan',
        ...(!options.skipNpc && !plan.lines?.length ? { errand } : {}) }) : { state, units: 0, hot: false };
    if (bought.pending) return { ...bought, purchased: bought.units > 0 };
    if (bought.hot) return { state: bought.state, purchased: bought.units > 0, reason: 'bot_went_hot' };
    const rest = Math.max(0, amount - Number(bought.units || 0));
    if (Diagnostics.active()) purchaseObservation(state, errand.selfId, errand.amount, plan?.money, 'errand_result', rest === 0 ? 'filled' : !plan ? 'no_source' : 'partial',
        Trace.detailed(state.characterId) ? { errandAt: errand.at, actual: Number(bought.units || 0), remaining: rest, spent: Number(bought.spent), town: errand.town } : undefined);
    const active = CombinedErrands.pending(bought.state).find(other => CombinedErrands.key(other) === CombinedErrands.key(errand));
    if (!active || Number(active.at) !== Number(errand.at) || Number(active.amount) !== Number(errand.amount)) {
        return { state: bought.state, purchased: bought.units > 0, units: bought.units, reason: 'errand_changed' };
    }
    const after = CombinedErrands.complete(bought.state, errand);
    // Keep a physical partial fill. A quote/funding refusal with no current
    // plan returns to the originating job instead of retaining a stale cap.
    const remainder = { ...errand, amount: rest,
        ...(errand.purpose === 'clan' ? { tag: { ...errand.tag,
            clanPart: Math.max(0, Number(errand.tag?.clanPart || 0) - Number(bought.spent || 0)) } } : {}) };
    const replan = rest > 0 && (!!bought.priceRefused && !bought.npcDeferred || !plan && refusedAtPlanning);
    const remaining = rest > 0 && plan && !replan ? CombinedErrands.enqueue(after, remainder) : after;
    const refused = rest > 0 && (!plan || replan) ? wealthMiss(remaining, errand) : null;
    const cleared = { ...remaining, stats: { ...remaining.stats, ...(refused ? { wealthRefused: refused } : {}),
        lastErrand: { purpose: errand.purpose, selfId: errand.selfId, units: bought.units, tag: errand.tag || null, at: Date.now() } } };
    const saved = await LifeState.upsertState(cleared, bought.units > 0 ? 'market_errand_bought' : 'market_errand_no_offer');
    const returned = rest === 0 || !plan || replan
        ? await endErrand(state.characterId, errand, bought.spent, saved) : null;
    // A refused purchase with no plan left: the held step failed where it acts.
    if (replan) invoke('GameServer/Bot/AI/DecisionEvents').raiseOn(state.characterId, 'goal_failed', { impossible: true });
    return { state: returned?.state || saved || cleared, purchased: bought.units > 0, units: bought.units,
        reason: bought.units > 0 ? 'market_errand_bought' : 'market_errand_no_offer' };
}

const ColdMarketService = {
    tryPurchase(state, goal, checkedClanStock = false) {
        if (!state || state.phase === 'hot' || state.activity !== 'shopping') return Promise.resolve({ state, purchased: false, reason: 'not_shopping' });
        const errand = pendingErrand(state);
        if (errand?.town === state.currentRegion) return buyErrand(state);
        if (goal?.type === 'market_errand' && errand) {
            // The errand's town is another one: the bot goes on there.
            return acquire(state, errand.selfId, errand.amount, { money: errand.money ?? Infinity,
                maxPrice: errand.maxPrice ?? Infinity, purpose: errand.purpose, towns: [errand.town],
                ...(errand.purpose === 'clan' ? { backedOnly: true } : {}),
                ...savedRoute(errand), ...fundingTerms(errand), existingErrand: errand })
                .then((result) => ({ ...result, purchased: result.bought, improved: result.supplied === true,
                    reason: result.supplied ? 'clan_stock_filled' : 'market_errand_town' }));
        }
        const expectedBenefit = goal?.plan?.expectedBenefit;
        const activeGearPurchase = goal?.type === 'upgrade_gear'
            && (!expectedBenefit || ['market_search_for_weapon', 'market_search_for_gear'].includes(expectedBenefit));
        const activeMaterialPurchase = goal?.type === 'buy_craft_material'
            && (!expectedBenefit || expectedBenefit === 'market_buy_craft_material');
        if ((!activeGearPurchase && !activeMaterialPurchase) || !goal.target?.itemId) {
            return Promise.resolve({ state, purchased: false, reason: 'no_purchase_goal' });
        }
        if (activeMaterialPurchase && (!Number.isSafeInteger(Number(goal.target.amount)) || Number(goal.target.amount) <= 0)) {
            return Promise.resolve({ state, purchased: false, reason: 'purchase_quantity_unknown' });
        }
        const supply = !checkedClanStock && activeMaterialPurchase && Number(state.clanId ?? state.stats?.clanId) > 0
            && invoke('GameServer/Clan/ClanConsumableSupply');
        const leaf = { rootKey: goal.plan?.wishKey, itemId: goal.target.itemId };
        if (supply && supply.isDecision(leaf)) {
            return Promise.resolve(supply.forDecision(state, leaf)).then(withdrawal => {
                if (!withdrawal) return ColdMarketService.tryPurchase(state, goal, true);
                const dyeGap = require('../../Clan/ClanDyeStock').remaining(withdrawal.state, leaf.rootKey, leaf.itemId);
                const amount = dyeGap === null ? Number(goal.target.amount) - withdrawal.amount
                    : Math.min(Number(goal.target.amount), dyeGap);
                if (withdrawal.selfId !== Number(goal.target.itemId) || amount <= 0)
                    return { state: withdrawal.state, purchased: false, improved: true, reason: 'clan_stock_filled' };
                return ColdMarketService.tryPurchase(withdrawal.state, { ...goal, target: { ...goal.target, amount } }, true);
            });
        }
        const detailed = Trace.detailed(state.characterId);
        if (goal.plan?.marketTown && String(goal.plan.marketTown) !== String(state.currentRegion)) {
            if (state.stats?.townVisit && state.stats.townVisit.completed !== true) {
                return Promise.resolve({ state, purchased: false, reason: 'other_town_deferred' });
            }
            const travel = GoalExecutor.beginMarketTravel({ ...state, activity: 'hunting' }, goal);
            if (travel) {
                travel.stats.marketReturn = state.stats?.marketReturn || travel.stats.marketReturn;
                return LifeState.upsertState(travel, 'market_destination_corrected').then((saved) => ({
                    state: saved || state, purchased: false, reason: 'market_destination_corrected'
                }));
            }
            return retryAfterFailedPurchase(state, goal, 'different_market_town');
        }

        const lowTierGearPurchase = activeGearPurchase && Number(state.level || 1) < 40;
        // On arrival the bot buys only the card's step (question 1 = A, user
        // 2026-10-10): this item in this town, at most the plan's unit price,
        // at most what is still missing. A miss is not planned again on main:
        // the worker decides anew and the bot waits for it.
        const arrival = arrivalStep(goal);
        // A missed step failed where it acts (after any return handling): the bot decides anew.
        // A buy that failed on its item here (GEAR_SOURCE_FAILED: a gear piece or a craft
        // material) is a failed errand: its item is marked (GearMarks), so the build it wakes does
        // not send the bot for it again until its source changed (GearMarks.LIFETIME). A refusal
        // at the seller or for money (GearMarks.quoteRefused) marks the step's quote (this town,
        // the card's unit price): the build skips it. Any other miss (a failed write, a busy
        // meeting, a stock limit) marks nothing: neither the seller nor the purse refused.
        const refreshAfter = written => written.then(async result => {
            const key = Number(goal.target.itemId), reason = result?.reason;
            const quote = arrival && GearMarks.quoteRefused(reason) && GearMarks.quoteOf({ town: state.currentRegion, price: arrival.unitPrice });
            const raised = await invoke('GameServer/Bot/AI/DecisionEvents').raiseOn(state.characterId, 'goal_failed',
                GEAR_SOURCE_FAILED.has(reason) ? { impossible: true, kind: 'gear_errand', key, reason }
                    : quote ? { impossible: true, kind: 'gear_errand', key, ...quote, reason } : { impossible: true });
            return raised ? { ...result, state: raised } : result;
        });
        const missed = reason => refreshAfter(retryAfterFailedPurchase(state, goal, reason));
        if (!arrival) return missed('arrival_step_gone');
        // The step's own root bids pay it when the bag alone cannot (the card's bids): their
        // money counts in its purse, and once a seller is chosen the bids the bag needs are
        // taken back and the step is bought from the bag they returned to. No seller, no bid
        // taken back.
        const Bids = invoke('GameServer/Bot/Economy/BotAfkMarketService'), bids = goal.plan?.bids;
        const stepBids = bids?.length ? Bids.stepBidMoney(state.characterId, bids) : 0;
        const freeFor = cost => {
            if (!(stepBids > 0)) return null;
            const clanCredit = typeof PurchaseFunding.clanCredit === 'function' ? PurchaseFunding.clanCredit(state) : 0;
            const bag = Math.max(0, PurchaseFunding.budget(state) - clanCredit);
            const freeing = Bids.freeStepBids(state.characterId, bids, cost, bag);
            return freeing && freeing.then(freed => ColdMarketService.tryPurchase(freed || state, { ...goal, plan: { ...goal.plan, bids: null } }));
        };
        // What the bot may pay (ownEscrow) at the goal root's place in the money queue
        // (a weapon bridge: the whole personal wallet, still protecting pending clan credit).
        let refusedOffer = false, overPlanPrice = false;
        const budget = activeMaterialPurchase ? 0
            : PurchaseFunding.payable(state, ownEscrow(state), PurchaseFunding.goalTerms(goal), null, stepBids);
        // A purse short of one unit at the card's price is refused for money, not for a
        // missing seller: the visit ends, the bot decides anew (the build admits no step its
        // buyer cannot pay, so a refusal here is counted: the build and this buyer disagree).
        const fundingShort = money => {
            if (money >= arrival.unitPrice) return null;
            MarketTelemetry.fundingShort();
            purchaseObservation(state, goal.target.itemId, arrival.amount, money, 'purchase_goal', 'funding_short',
                { unitPrice: arrival.unitPrice, town: state.currentRegion });
            return refreshAfter(finishBlockedPurchase(state, 'funding_short'));
        };
        if (!activeMaterialPurchase) {
            const short = fundingShort(budget);
            if (short) return short;
        }
        const offer = activeMaterialPurchase ? null : MarketOpportunity.bestOffer(goal.target.itemId, {
            town: state.currentRegion, budget,
            buyerCharacterId: state.characterId,
            accept: candidate => {
                if (Number(candidate.price) > arrival.unitPrice) { overPlanPrice = true; return false; }
                if (priceRefused(state, candidate, 1)) { refusedOffer = true; return false; }
                return true;
            }
        });
        if (!offer && !activeMaterialPurchase) {
            if (refusedOffer) return refreshAfter(replanAfterPriceRefusal(state));
            // A stale NG/D goal ends here; the worker's next card replaces it.
            if (lowTierGearPurchase) return refreshAfter(finishBlockedPurchase(state, 'low_tier_offer_missing'));
            // Which side refused (developer counters, market purchase_goal): an offer here above
            // the card's unit price (the planner priced it lower than the shop), else none within
            // the funding the buyer reads (or none at all).
            purchaseObservation(state, goal.target.itemId, 1, budget, 'purchase_goal', overPlanPrice ? 'over_plan_price' : 'none_in_budget',
                { unitPrice: arrival.unitPrice, town: state.currentRegion });
            return missed('no_affordable_offer');
        }
        if (activeMaterialPurchase) {
            // The card's amount less what reached the bag or accepted
            // incoming since; native funding at the root's queue place.
            const terms = { ...goalFunding(goal), purpose: goal.plan?.purpose || 'supply',
                selfId: Number(goal.target.itemId) };
            const money = purchaseMoney(state, terms, 0, undefined, stepBids);
            const short = fundingShort(money);
            if (short) return short;
            const plan = planPurchase(state, terms.selfId, arrival.amount, {
                ...terms, money, towns: [state.currentRegion], maxPrice: arrival.unitPrice,
                npcOnly: goal.plan?.sourceType === 'npc'
                    && invoke('GameServer/Bot/Economy/BotCrystallization').inputAmount(state, terms.selfId) > 0
            });
            if (!plan) return missed('no_affordable_offer');
            const freeing = freeFor(Number(plan.cost));
            if (freeing) return freeing;
            return buyHere(state, plan, { basket: true }).then(bought => {
                if (detailed) Trace.detail({ owner: state.characterId, revision: Number(bought.state?.simulation?.revision),
                    trigger: 'purchase_goal', phase: 'purchase_commit', reason: bought.units >= arrival.amount ? 'filled' : bought.units > 0 ? 'partial' : 'no_fill',
                    item: Number(goal.target.itemId), need: arrival.amount, actual: bought.units,
                    remaining: Math.max(0, arrival.amount - bought.units), spent: bought.spent,
                    town: state.currentRegion, wishKey: goal.plan?.wishKey });
                const result = { ...bought, purchased: bought.units > 0,
                    reason: bought.units > 0 ? 'market_material_bought' : 'market_material_no_fill' };
                // No fill here (not a meeting pending, not a bot gone hot): the step failed, no mark.
                return bought.units > 0 || bought.pending || bought.hot ? result : refreshAfter(Promise.resolve(result));
            });
        }
        if (offer.sourceType === 'npc') {
            const blocker = LifeState.marketPurchaseBlocker(state, offer, 1);
            if (blocker) return refreshAfter(finishBlockedPurchase(state, blocker));
        }
        const freeing = freeFor(Number(offer.price));
        if (freeing) return freeing;
        offer.buyerCharacterId = Number(state.characterId);
        offer.equipSlot = Number(goal.target.itemSlot || 0) || undefined;
        const execution = offer.sourceType === 'npc' ? buyHere(state, { selfId: goal.target.itemId, amount: 1,
            town: state.currentRegion, npcPrice: Number(offer.price), lines: [], ...goalFunding(goal) },
        { basket: true, autoEquip: true })
            .then(bought => ({ ...bought, purchased: bought.units > 0 }))
            // The native writer funds the line by the same terms the offer
            // was budgeted with (a weapon bridge: wholeWallet).
            : buyOffer(state, offer, goalFunding(goal));
        return execution.then((bought) => {
            if (bought.pending) return bought;
            if (!bought.purchased) {
                if (bought.reason === 'trade_meeting_purchase_price_changed') return refreshAfter(replanAfterPriceRefusal(state));
                return refreshAfter(bought.blocked ? finishBlockedPurchase(state, bought.reason) : retryAfterFailedPurchase(state, goal, bought.reason));
            }
            if (detailed) Trace.detail({ owner: state.characterId, trigger: 'purchase_goal', phase: 'purchase_commit', reason: 'filled',
                item: Number(goal.target.itemId), need: 1, actual: Number(bought.units || 0), remaining: 0,
                spent: bought.spent, town: state.currentRegion, source: offer.sourceType,
                recordId: offer.recordId, lineId: offer.lineId, quote: offer.price, wishKey: goal.plan?.wishKey });
            return bought;
        });
    },
    // options.saleVisit (PopulationService saleVisit): the visit came to sell.
    async finishTownErrands(state, options = {}) {
        if (!state || state.activity !== 'shopping' || state.phase === 'hot') return state;
        let current = state;
        // A worker's board plan or an old sale retry can skip the normal sale visit.
        if (state.phase === 'cold' && !options.raidSupplyOnly && !state.stats?.tradeMeeting
            && !invoke('GameServer/AfkTrade/TradeMeetingService').hasPreparation(state.characterId)) {
            const books = ItemDisposition.skillBookSaleCandidates(state);
            if (books.length && invoke('GameServer/Bot/Economy/BotImprovementService').inTown(state)
                && invoke('GameServer/Bot/Population/ColdOccupationSources').hasNpcSellerInTown(state.currentRegion)) {
                current = await LifeState.applyNpcLiquidation(state, books) || state;
                const hot = LifeState.hotRow(state.characterId);
                if (hot) return hot;
            }
        }
        let shotRefillTarget;
        // A finite snapshot; every purchase replans against current quotes and current wallet.
        for (const errand of CombinedErrands.pending(state, Date.now(), state.currentRegion)) {
            if (LifeState.hotRow(current.characterId)) return LifeState.hotRow(current.characterId);
            if (!CombinedErrands.pending(current).some(other => CombinedErrands.key(other) === CombinedErrands.key(errand)
                && Number(other.at) === Number(errand.at) && Number(other.amount) === Number(errand.amount))) continue;
            const next = await buyErrand(CombinedErrands.withPending(current, [errand,
                ...CombinedErrands.pending(current).filter(other => CombinedErrands.key(other) !== CombinedErrands.key(errand))]), { deferRealNpc: true });
            current = next?.state || current;
            if (next?.pending || next?.reason === 'bot_went_hot') return current;
        }
        if (!options.raidSupplyOnly) {
            const own = await require('./BotWarehouseService').restockPersonalShots(current);
            if (own.aborted || LifeState.hotRow(current.characterId)) return own.state;
            current = own.state;
        }
        // A visit already ended leaves any NPC top-up to the basket below.
        if (!options.raidSupplyOnly && current.stats?.townVisit?.completed !== true) {
            const plan = ShotStock.planForState(current);
            const withdrawal = await invoke('GameServer/Clan/ClanConsumableSupply').forColdShots(current, { plan, limitLoad: true });
            if (withdrawal) {
                current = withdrawal.state;
                shotRefillTarget = withdrawal.target;
            }
            // The local NPC's price, else the bot's own (a graded shot's: the crafters' ask
            // ceiling), so a bot in a town without a shot NPC still plans its purchase.
            const localPrices = staticOffers(plan.selfId).filter(offer => offer.town === current.currentRegion);
            const unitPrice = localPrices.length ? Math.min(...localPrices.map(offer => Number(offer.price))) : undefined;
            const context = invoke('GameServer/Bot/Economy/EconomyContext').keptKit(current, {}, { refreshBagHours: true });
            const kit = withdrawal ? invoke('GameServer/Clan/ClanConsumableSupply').refillKit(context, shotRefillTarget) : undefined;
            const targetAmount = require('./TownShotLoad').limitRestock(current, plan, context, kit);
            const restock = ShotStock.restockPlan(current, { plan, unitPrice, kit, context, targetAmount });
            if (restock.needed && restock.amount > 0) {
                const shotStock = context.stock('shots');
                const backedOnly = (shotStock.line > 0 && !shotStock.needed) || inlineMeetingTried(current, plan.selfId);
                const incoming = (withdrawal || shotStock.refillTarget) ? 0 : Math.max(0, Number(current.acceptedIncoming?.[plan.selfId] || 0));
                const desired = Math.max(0, restock.targetAmount - restock.currentAmount - incoming);
                const rawShotCap = Number(restock.unitPrice) > 0 ? Number(restock.unitPrice)
                    : Number(invoke('GameServer/Bot/Population/ColdEconomyDecision').economyFor(current).worth(plan.selfId));
                const maxPrice = Number.isFinite(rawShotCap) && rawShotCap > 0 ? Math.floor(rawShotCap) : Infinity;
                let purchase = desired > 0 ? planPurchase(current, plan.selfId, desired, {
                    towns: [current.currentRegion], money: restock.cost, purpose: 'shots',
                    ...(Number.isFinite(maxPrice) ? { maxPrice } : {}),
                    ...(backedOnly ? { backedOnly: true } : {})
                }) : null;
                if (purchase && !backedOnly && purchase.lines?.some(entry => entry.line?.custodyPolicy === 1 || entry.line?.conditional)) {
                    const alt = planPurchase(current, plan.selfId, desired, {
                        money: restock.cost, purpose: 'shots', backedOnly: true,
                        ...(Number.isFinite(maxPrice) ? { maxPrice } : {})
                    });
                    if (alt && alt.town !== current.currentRegion && alt.units >= purchase.units
                        && Number(alt.landed) < Number(purchase.landed)) {
                        purchase = planPurchase(current, plan.selfId, desired, {
                            towns: [current.currentRegion], money: restock.cost, purpose: 'shots', backedOnly: true,
                            ...(Number.isFinite(maxPrice) ? { maxPrice } : {})
                        });
                    }
                }
                if (purchase) {
                    // a sale visit ends on a pending shot deal like on any other
                    // outcome (no retry on this visit). The ended visit is saved before
                    // the meeting is staged: the meeting pins the row revision, and no
                    // write of this row may follow it on this pass.
                    if (options.saleVisit && purchase.lines?.length) {
                        const ended = endVisit(current);
                        current = await LifeState.upsertState(ended, 'market_visit_end') || ended;
                    }
                    const bought = await buyHere(current, purchase, { deferRealNpc: true });
                    current = bought.state;
                    if (bought.preparation && !options.saleVisit) rememberInlineMeeting(current, plan.selfId);
                    if (bought.hot || bought.pending && !options.saleVisit) return current;
                    // A staged meeting delivers the shots later: the pass ends here and the
                    // NPC basket runs on the next pass, after the preparation settles. A busy
                    // refusal (no preparation) leaves the shortfall to the basket below.
                    if (bought.preparation) return current;
                }
            }
        }
        // The weapon scrolls its safe level takes (ColdSafeEnchantService.scrollPurchase),
        // from this town's board asks only (no store sells them), as a side purchase:
        // the money no queue row holds. A deal staged as a meeting is handled as the
        // shots' above. The next sale listing's safe batch applies them.
        if (!options.raidSupplyOnly && current.stats?.townVisit?.completed !== true) {
            const cheapest = id => Math.min(Infinity, ...staticOffers(id).map(offer => Number(offer.price)).filter(price => price > 0));
            const scrolls = invoke('GameServer/Bot/Economy/ColdSafeEnchantService').scrollPurchase(current,
                id => Number.isFinite(cheapest(id)) ? cheapest(id) : 0);
            const purchase = scrolls && planPurchase(current, scrolls.selfId, scrolls.amount, { towns: [current.currentRegion],
                money: scrolls.money, npc: false, purpose: 'enchant', side: Number.MAX_SAFE_INTEGER,
                ...(inlineMeetingTried(current, scrolls.selfId) ? { backedOnly: true } : {}) });
            if (purchase?.lines?.length) {
                if (options.saleVisit) {
                    const ended = endVisit(current);
                    current = await LifeState.upsertState(ended, 'market_visit_end') || ended;
                }
                const bought = await buyHere(current, purchase, { skipNpc: true });
                current = bought.state;
                if (bought.preparation && !options.saleVisit) rememberInlineMeeting(current, scrolls.selfId);
                if (bought.hot || bought.pending && !options.saleVisit || bought.preparation) return current;
            }
        }
        // A spoiler's board stock of weapon scrolls (ColdSafeEnchantService.scrollRestock):
        // bought here from the reserve (its rows sell only to the spoiler line, within
        // their server stock), each grade at the money its last purchase left.
        if (!options.raidSupplyOnly && current.stats?.townVisit?.completed !== true) {
            const Enchant = invoke('GameServer/Bot/Economy/ColdSafeEnchantService');
            const cheapest = id => Math.min(Infinity, ...staticOffers(id).map(offer => Number(offer.price)).filter(price => price > 0));
            const restock = state => Enchant.scrollRestock(state,
                id => MarketOpportunity.fixedStoreOffers(id, state).some(offer => offer.town === state.currentRegion),
                id => Number.isFinite(cheapest(id)) ? cheapest(id) : 0);
            for (const { selfId } of restock(current)) {
                const row = restock(current).find(entry => entry.selfId === selfId);
                const purchase = row && planPurchase(current, selfId, row.amount, { towns: [current.currentRegion],
                    money: row.money, npcOnly: true, purpose: 'enchant', side: Number.MAX_SAFE_INTEGER });
                if (!purchase) continue;
                const bought = await buyHere(current, purchase, { deferRealNpc: true });
                current = bought.state;
                if (bought.hot) return current;
            }
        }
        const restockConsignment = !options.raidSupplyOnly && current.stats?.townVisit?.completed !== true;
        const stocksShots = restockConsignment && require('./CrafterStock').roleOf(current) === 'crafter';
        if (restockConsignment && !stocksShots) {
            current = await crafterStock(current);
            if (LifeState.hotRow(current.characterId)) return current;
        }
        // Board deals remain at their own owner. Their current NPC remainders,
        // healing kit and escape scrolls share the exact real seller basket.
        const extras = [];
        for (const errand of CombinedErrands.pending(current, Date.now(), current.currentRegion)) {
            const route = savedRoute(errand);
            if (route.npc === false) continue;
            const offer = NpcRestock.quoteFor(errand.selfId, current.currentRegion);
            if (!offer || errand.maxPrice !== null && errand.maxPrice !== undefined && offer.price > errand.maxPrice) continue;
            extras.push({ selfId: errand.selfId, amount: errand.amount, offer, errand, money: errand.money,
                funding: purchaseTerms(current, { ...errand, npcPrice: offer.price }) });
        }
        const bought = await NpcRestock.purchase(current, { town: current.currentRegion, extras, shotRefillTarget,
            ...(options.raidSupplyOnly ? { shots: false, potions: false, scrolls: false } : {}) });
        current = bought.state;
        if (LifeState.hotRow(current.characterId)) return current;
        // The consignment uses the carrying room left by the visit's actual purchases.
        if (stocksShots) {
            current = await crafterStock(current);
            if (LifeState.hotRow(current.characterId)) return current;
        } else if (!options.raidSupplyOnly && !require('./CrafterStock').isCrafter(current)) {
            const unloaded = await require('./BotWarehouseService').unloadShots(current);
            if (unloaded.aborted || LifeState.hotRow(current.characterId)) return unloaded.state;
            current = unloaded.state;
        }
        return endVisit(current);
    },
    buyOffer,
    tripFrom,
    planPurchase,
    buyHere,
    crafterStock,
    stationTraderReview,
    acquire,
    acquireMaterials,
    errandGoal,
    pendingErrand
};

ColdMarketService.ERRAND_MS = ERRAND_MS;
module.exports = ColdMarketService;
