const FailureLog = require('../../FailureLog');
const BeginnerShots = require('../Items/C4BeginnerShots');
const EnchantScrolls = require('../Items/C4EnchantScrolls');
require('../Item/ItemTemplateIndex');
invoke('GameServer/DataCache');
const Database = invoke('Database');
const ServerResponse = invoke('GameServer/Network/Response');
const SpeckMath = invoke('GameServer/SpeckMath');
const WorkflowTelemetry = invoke('GameServer/Bot/AI/BotWorkflowTelemetry');

const TRADE_RANGE = 1500;
const TRADE_TTL_MS = 2 * 60 * 1000;
const COMPLETION_REPLAY_TTL_MS = 15 * 1000;
const MAX_TRADE_LINES = 8;
const MAX_ITEM_AMOUNT = 10000;
const MAX_ADENA_AMOUNT = invoke('GameServer/Bot/Economy/BotEconomyPricing').MAX_ADENA;
const MAX_BOT_GIFT_UNITS = 5000;
const MAX_INVENTORY_ITEMS = 80;
const MIN_ADENA_RETAIN = 1000;
let tradeSequence = 0;

function now() {
    return Date.now();
}

function isBotSession(session) {
    return session && (session.constructor.name === 'BotSession' || (session.accountId && String(session.accountId).startsWith('bot_')));
}

function isRealPlayerSession(session) {
    return !!session?.actor && !isBotSession(session) && session.actor.fetchIsOnline?.() !== false;
}

function actorName(session) {
    return session?.actor?.fetchName?.() || session?.accountId || 'unknown';
}

function recordSupplyTrade(trade, outcome, reason = null, terminal = false, payload = {}) {
    if (!trade?.workflowId) return;
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) WorkflowTelemetry.recordSupply(trade.workflowId, 'trade', {
        botId: trade.botSession?.actor?.fetchId?.() || null,
        playerId: trade.playerSession?.actor?.fetchId?.() || null,
        tradeId: trade.id,
        ...payload
    }, outcome, reason, { terminal });
}

function actorDistance(a, b) {
    return new SpeckMath.Point3D(a.fetchLocX(), a.fetchLocY(), a.fetchLocZ())
        .distance(new SpeckMath.Point3D(b.fetchLocX(), b.fetchLocY(), b.fetchLocZ()));
}

function lineFor(item, count) {
    return {
        item,
        count: Math.max(1, Math.floor(Number(count) || 1)),
        objectId: Number(item.fetchId()),
        selfId: Number(item.fetchSelfId()),
        name: item.fetchName(),
        stackable: !!item.fetchStackable?.(),
        slot: Number(item.fetchSlot?.() || 0),
        enchant: Math.max(0, Number(item.fetchEnchantLevel?.() || 0)),
        petData: item.fetchPetData?.() || null
    };
}

function isIndividualEnchantScroll(item) {
    return !item.fetchStackable?.() && !!EnchantScrolls.resolve(item.fetchSelfId());
}

function resolveInventoryItem(backpack, identifier) {
    const id = Number(identifier);
    if (!backpack || !Number.isInteger(id) || id <= 0) return null;
    const direct = backpack.fetchItemRaw?.(id);
    if (direct) return direct;
    const candidates = (backpack.fetchItems?.() || [])
        .filter((item) => Number(item.fetchSelfId?.()) === id);
    return candidates.length === 1 ? candidates[0] : null;
}

function isSafeOfferItem(item) {
    if (!item || BeginnerShots.isRestricted(item.fetchSelfId?.()) || item.fetchPetLocked?.() || item.fetchEquipped?.()
        || require('../Siege/CastleServices').isRegalia(item.fetchSelfId?.())) return false;
    const kind = String(item.fetchKind?.() || '');
    if (kind === 'Other.Quest' || kind.endsWith('.Quest')) return false;
    if (item.model?.quest === true || item.model?.reserved === true) return false;
    return Number(item.fetchAmount?.() || 0) > 0;
}

function minimumRetain(item) {
    return Number(item.fetchSelfId?.() || 0) === 57 ? MIN_ADENA_RETAIN : 0;
}

function botReservations(session) {
    if (!session.botTradeReservations) session.botTradeReservations = new Map();
    return session.botTradeReservations;
}

function botGiftLedger(session) {
    const ledger = session.botTradeGiftLedger;
    if (!ledger || now() - Number(ledger.startedAt || 0) >= 60 * 60 * 1000) {
        session.botTradeGiftLedger = { startedAt: now(), units: 0 };
    }
    return session.botTradeGiftLedger;
}

function releaseReservations(trade) {
    const bot = trade?.botSession;
    if (!bot) return;
    const reservations = botReservations(bot);
    for (const [objectId, reservation] of reservations.entries()) {
        if (reservation.tradeId === trade.id) reservations.delete(objectId);
    }
}

function clearAttachedTrade(trade) {
    if (!trade) return;
    releaseReservations(trade);
    if (trade.playerSession?.activeTrade === trade) trade.playerSession.activeTrade = null;
    if (trade.botSession?.activeTrade === trade) {
        trade.botSession.activeTrade = null;
        invoke('GameServer/World/World').notifyUserStateChanged(trade.botSession);
    }
}

function sendToPlayer(trade, packet) {
    if (trade?.playerSession?.dataSendToMe) trade.playerSession.dataSendToMe(packet);
}

function cancelTrade(trade, reason = 'cancelled', notify = true) {
    // A committing trade is already being written to the database and that
    // write cannot be undone: the commit wins over a late cancellation.
    if (!trade || ['cancelled', 'committing', 'committed'].includes(trade.state)) return false;
    trade.state = 'cancelled';
    trade.cancelReason = reason;
    if (trade.botSession?.pendingResourceDelivery?.tradeId === trade.id) {
        trade.botSession.pendingResourceDelivery.tradeId = undefined;
        trade.botSession.pendingResourceDelivery.retryAt = now() + 10000;
    }
    recordSupplyTrade(trade, 'cancelled', reason, true);
    if (trade.negotiationId) {
        try { invoke('GameServer/Bot/Economy/BotNegotiationService').cancelForTrade(trade, reason); } catch (error) { FailureLog.note('ai.cleanup.negotiation', error); }
    }
    releaseReservations(trade);
    if (notify) sendToPlayer(trade, ServerResponse.tradeDone(false));
    clearAttachedTrade(trade);
    return true;
}

function tradeIsOpen(trade) {
    if (!trade || trade.state !== 'open') return false;
    if (Number(trade.expiresAt || 0) <= now()) {
        cancelTrade(trade, 'expired');
        return false;
    }
    if (!trade.playerSession?.actor || !trade.botSession?.actor) {
        cancelTrade(trade, 'missing_actor');
        return false;
    }
    // The trade belongs to the characters that opened it; a session that now
    // plays another character gets no packet about it.
    if (trade.playerSession.actor !== trade.playerActor || trade.botSession.actor !== trade.botActor) {
        cancelTrade(trade, 'actor_changed', trade.playerSession.actor === trade.playerActor);
        return false;
    }
    if (trade.playerSession.actor.fetchIsOnline?.() === false || trade.botSession.actor.fetchIsOnline?.() === false) {
        cancelTrade(trade, 'disconnected');
        return false;
    }
    if (trade.botSession.actor.isDead?.() || actorDistance(trade.playerSession.actor, trade.botSession.actor) > TRADE_RANGE) {
        cancelTrade(trade, 'state_changed');
        return false;
    }
    return true;
}

function committingTrade(session) {
    const trade = session?.activeTrade;
    return trade?.state === 'committing' ? trade : null;
}

function activeTradeFor(session) {
    const trade = session?.activeTrade;
    if (!tradeIsOpen(trade)) return null;
    return trade;
}

function attachTrade(trade) {
    trade.playerSession.activeTrade = trade;
    trade.botSession.activeTrade = trade;
}

function activeTradeBetween(playerSession, botSession) {
    const playerTrade = activeTradeFor(playerSession);
    if (playerTrade?.playerSession === playerSession && playerTrade?.botSession === botSession) {
        return playerTrade;
    }

    const botTrade = activeTradeFor(botSession);
    if (botTrade?.playerSession === playerSession && botTrade?.botSession === botSession) {
        return botTrade;
    }

    return null;
}

function createTrade(playerSession, botSession, direction, metadata = {}) {
    return {
        id: `bot-trade-${++tradeSequence}`,
        direction,
        playerSession,
        botSession,
        playerActor: playerSession.actor,
        botActor: botSession.actor,
        playerItems: new Map(),
        botItems: new Map(),
        playerConfirmed: false,
        // A BotSession has no client that can send the second confirmation
        // packet. The server owns that side of the native trade.
        botConfirmed: true,
        state: 'open',
        createdAt: now(),
        expiresAt: now() + TRADE_TTL_MS,
        workflowId: metadata.workflowId || null,
        supplyDelivery: metadata.supplyDelivery === true
    };
}

function canStart(playerSession, botSession, { allowMerchant = false } = {}) {
    if (!isRealPlayerSession(playerSession) || !isBotSession(botSession) || !botSession.actor) return 'invalid_target';
    if (botSession.plan === 'merchant' && !allowMerchant) return 'merchant_store';
    if (actorDistance(playerSession.actor, botSession.actor) > TRADE_RANGE) return 'too_far';
    if (committingTrade(playerSession) || committingTrade(botSession)) return 'trade_committing';
    return null;
}

function startPlayerTrade(playerSession, targetSession) {
    const reason = canStart(playerSession, targetSession);
    if (reason) return { ok: false, reason };

    const existing = activeTradeBetween(playerSession, targetSession);
    if (existing) {
        if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info("BotTrade :: %s reused trade with %s", actorName(playerSession), actorName(targetSession));
        return { ok: true, trade: existing, reused: true };
    }

    cancel(playerSession, 'replaced', false);
    cancel(targetSession, 'replaced', false);

    const trade = createTrade(playerSession, targetSession, 'player_inbound');
    attachTrade(trade);
    targetSession.actor.automation?.abortAll?.(targetSession.actor);
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info("BotTrade :: %s opened trade with %s", actorName(playerSession), actorName(targetSession));
    return { ok: true, trade };
}

function startBuffTrade(playerSession, botSession, offer) {
    const reason = canStart(playerSession, botSession);
    if (reason) return { ok: false, reason };
    if (!offer || Number(offer.playerId) !== Number(playerSession.actor.fetchId())
        || Number(offer.providerId) !== Number(botSession.actor.fetchId())
        || !Number.isSafeInteger(Number(offer.price)) || Number(offer.price) <= 0
        || Number(offer.price) > MAX_ADENA_AMOUNT) return { ok: false, reason: 'invalid_buff_quote' };
    cancel(playerSession, 'replaced', false);
    cancel(botSession, 'replaced', false);
    const trade = createTrade(playerSession, botSession, 'player_inbound');
    trade.buffService = offer;
    attachTrade(trade);
    botSession.actor.automation?.abortAll?.(botSession.actor);
    playerSession.dataSendToMe(ServerResponse.tradeStart(botSession.actor, playerSession.actor.backpack.fetchItems()));
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info('BotTrade :: %s opened buff trade with %s price=%d', actorName(playerSession), actorName(botSession), offer.price);
    return { ok: true, trade };
}

function openBotTrade(botSession, playerSession, negotiation = null, metadata = {}) {
    const reason = canStart(playerSession, botSession, { allowMerchant: !!negotiation });
    if (reason) return { ok: false, reason };
    if (!negotiation && (botSession.partyCompanion !== true || botSession.followPlayerSession !== playerSession)) {
        return { ok: false, reason: 'not_authorized_relationship' };
    }
    if (negotiation && (negotiation.botSession !== botSession || negotiation.playerSession !== playerSession || negotiation.state !== 'accepted')) {
        return { ok: false, reason: 'negotiation_not_ready' };
    }
    if (activeTradeFor(playerSession) || activeTradeFor(botSession)) {
        return { ok: false, reason: 'trade_active' };
    }

    const trade = createTrade(playerSession, botSession, 'bot_outbound', metadata);
    if (negotiation) {
        trade.negotiationId = negotiation.id;
        trade.expectedNegotiatedItem = { objectId: negotiation.itemObjectId, count: negotiation.quantity };
        trade.expectedAdena = negotiation.agreedTotalPrice;
    }
    attachTrade(trade);
    if (playerSession.dataSendToMe) {
        playerSession.dataSendToMe(ServerResponse.tradeStart(
            botSession.actor,
            playerSession.actor.backpack.fetchItems()
        ));
    }
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info("BotTrade :: %s opened outbound trade with %s", actorName(botSession), actorName(playerSession));
    if (negotiation) {
        const offered = offerBotItem(botSession, negotiation.itemObjectId, negotiation.quantity);
        if (!offered.ok) {
            cancelTrade(trade, offered.reason, true);
            return { ok: false, reason: offered.reason };
        }
    }
    return { ok: true, trade };
}

function startBotTrade(botSession, playerSession) {
    return openBotTrade(botSession, playerSession);
}

function startBotTradeWithOffer(botSession, playerSession, objectId, amount, metadata = {}) {
    const opened = openBotTrade(botSession, playerSession, null, metadata);
    if (!opened.ok) return opened;
    const offered = offerBotItem(botSession, objectId, amount, { batchScrolls: true });
    if (!offered.ok) {
        cancelTrade(opened.trade, offered.reason, true);
        return offered;
    }
    return { ...offered, trade: opened.trade };
}

function startNegotiatedTrade(botSession, playerSession, negotiation) {
    return openBotTrade(botSession, playerSession, negotiation);
}

function addPlayerItem(playerSession, objectId, amount) {
    const trade = activeTradeFor(playerSession);
    if (!trade || trade.playerSession !== playerSession) return { ok: false, reason: 'no_active_trade' };
    const item = playerSession.actor.backpack.fetchItemRaw(objectId);
    if (!isSafeOfferItem(item)) return { ok: false, reason: 'item_not_tradable' };
    if (trade.buffService && Number(item.fetchSelfId()) !== 57) return { ok: false, reason: 'buff_adena_only' };
    const current = trade.playerItems.get(Number(objectId));
    if (!current && trade.playerItems.size >= MAX_TRADE_LINES) return { ok: false, reason: 'trade_line_limit' };
    // Player payments use the client's signed 32-bit count, not the ordinary item cap.
    const itemLimit = Number(item.fetchSelfId()) === 57 ? MAX_ADENA_AMOUNT : MAX_ITEM_AMOUNT;
    const limit = trade.buffService ? Number(trade.buffService.price) : itemLimit;
    const qty = Math.max(1, Math.min(limit, Math.floor(Number(amount) || 1)));
    if (isIndividualEnchantScroll(item) && qty > Number(item.fetchAmount()) - (current?.count || 0)) {
        return { ok: false, reason: 'insufficient_item' };
    }
    const nextCount = Math.min(item.fetchAmount(), limit, (current?.count || 0) + qty);
    if (nextCount <= 0 || nextCount + minimumRetain(item) > Number(item.fetchAmount())) return { ok: false, reason: 'insufficient_item' };
    const line = lineFor(item, nextCount);
    trade.playerItems.set(Number(objectId), line);
    trade.playerConfirmed = false;
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info("BotTrade :: %s offered %d %s", actorName(playerSession), line.count, item.fetchName());
    return { ok: true, line };
}

function offerBotItem(botSession, objectId, amount, { batchScrolls = false } = {}) {
    const trade = activeTradeFor(botSession);
    if (!trade || trade.botSession !== botSession) return { ok: false, reason: 'no_active_trade' };
    const item = resolveInventoryItem(botSession.actor.backpack, objectId);
    if (!isSafeOfferItem(item)) return { ok: false, reason: 'item_not_tradable' };
    const canonicalObjectId = Number(item.fetchId());
    const current = trade.botItems.get(canonicalObjectId);
    if (!current && trade.botItems.size >= MAX_TRADE_LINES) return { ok: false, reason: 'trade_line_limit' };

    const requested = Math.max(1, Math.min(MAX_ITEM_AMOUNT, Math.floor(Number(amount) || 1)));
    const reservations = botReservations(botSession);
    const previousReservation = reservations.get(canonicalObjectId);
    if (previousReservation && previousReservation.tradeId !== trade.id) {
        return { ok: false, reason: 'insufficient_item' };
    }
    const alreadyReserved = previousReservation?.tradeId === trade.id ? Number(previousReservation.count || 0) : 0;
    const available = Number(item.fetchAmount()) - alreadyReserved + (current?.count || 0);
    // Bot tools use an absolute desired quantity; the native player packet
    // path still accumulates additions in addPlayerItem above.
    const nextCount = Math.min(available, requested);
    if (nextCount <= 0 || nextCount + minimumRetain(item) > Number(item.fetchAmount())) {
        return { ok: false, reason: 'insufficient_item' };
    }

    const line = lineFor(item, nextCount);
    const lines = [line];
    if (requested > nextCount && isIndividualEnchantScroll(item)) {
        if (!batchScrolls) return { ok: false, reason: 'insufficient_item' };
        let missing = requested - nextCount;
        const copies = botSession.actor.backpack.fetchItems().filter(candidate => {
            const id = Number(candidate.fetchId());
            const reservation = reservations.get(id);
            return id !== canonicalObjectId && Number(candidate.fetchSelfId()) === line.selfId
                && Math.max(0, Number(candidate.fetchEnchantLevel?.() || 0)) === line.enchant
                && isIndividualEnchantScroll(candidate) && isSafeOfferItem(candidate)
                && (!reservation || reservation.tradeId === trade.id);
        });
        // Reuse matching rows already offered before choosing more from the bag.
        copies.sort((a, b) => Number(trade.botItems.has(Number(b.fetchId()))) - Number(trade.botItems.has(Number(a.fetchId()))));
        for (const copy of copies) {
            const count = Math.min(missing, Number(copy.fetchAmount()));
            lines.push(lineFor(copy, count));
            missing -= count;
            if (!missing) break;
        }
        if (missing) return { ok: false, reason: 'insufficient_item' };
        const addedLines = lines.filter(offer => !trade.botItems.has(offer.objectId)).length;
        if (trade.botItems.size + addedLines > MAX_TRADE_LINES) return { ok: false, reason: 'trade_line_limit' };
    }

    if (!trade.supplyDelivery) {
        const delta = lines.reduce((sum, offer) => sum
            + Math.max(0, offer.count - (trade.botItems.get(offer.objectId)?.count || 0)), 0);
        const ledger = botGiftLedger(botSession);
        if (ledger.units + delta > MAX_BOT_GIFT_UNITS) return { ok: false, reason: 'gift_budget_exceeded' };
        ledger.units += delta;
    }
    for (const offer of lines) {
        trade.botItems.set(offer.objectId, offer);
        reservations.set(offer.objectId, { tradeId: trade.id, count: offer.count });
    }
    trade.botConfirmed = true;
    trade.playerConfirmed = false;
    for (const offer of lines) sendToPlayer(trade, ServerResponse.tradeOtherAdd(offer));
    const count = lines.reduce((total, offer) => total + offer.count, 0);
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info("BotTrade :: %s offered %d %s to %s", actorName(botSession), count, item.fetchName(), actorName(trade.playerSession));
    return { ok: true, line, count };
}

function updateOffer(session, objectId, amount) {
    if (isBotSession(session)) return offerBotItem(session, objectId, amount);
    return addPlayerItem(session, objectId, amount);
}

function validateLine(trade, session, line, { botSide = false } = {}) {
    const liveItem = session.actor.backpack.fetchItemRaw(line.objectId);
    if (!isSafeOfferItem(liveItem) || Number(liveItem.fetchSelfId()) !== Number(line.selfId)) return { ok: false, reason: 'item_changed' };
    if (Number(liveItem.fetchAmount()) < Number(line.count)) return { ok: false, reason: 'item_changed' };
    if (Math.max(0, Number(liveItem.fetchEnchantLevel?.() || 0)) !== Number(line.enchant || 0)) return { ok: false, reason: 'item_changed' };
    if (Number(liveItem.fetchAmount()) - Number(line.count) < minimumRetain(liveItem)) return { ok: false, reason: 'retain_minimum' };
    if (botSide) {
        const reservation = botReservations(session).get(line.objectId);
        if (!reservation || reservation.tradeId !== trade.id || Number(reservation.count) !== Number(line.count)) return { ok: false, reason: 'reservation_lost' };
    }
    return { ok: true, item: liveItem };
}

function inventoryCapacity(session, incomingLines, outgoingLines) {
    const inventory = session.actor.backpack.fetchItems();
    const equippedItems = inventory.filter((item) => !!item.fetchEquipped?.()).length;
    const stackableItems = inventory.filter((item) => !!item.fetchStackable?.());
    const existingSelfIds = new Set(stackableItems.map((item) => Number(item.fetchSelfId())));
    const outgoingAmounts = new Map(outgoingLines.map((line) => [Number(line.objectId), Number(line.count)]));
    const remaining = inventory.filter((item) => Number(item.fetchAmount()) > (outgoingAmounts.get(Number(item.fetchId())) || 0));
    const remainingStacks = new Set(remaining.filter((item) => item.fetchStackable?.()).map((item) => Number(item.fetchSelfId())));
    let incomingNew = 0;
    for (const line of incomingLines) {
        if (!line.stackable) incomingNew += Number(line.count);
        else if (!remainingStacks.has(Number(line.selfId))) {
            incomingNew += 1;
            remainingStacks.add(Number(line.selfId));
        }
    }
    const canonicalSlots = new Set(stackableItems.map((item) => Number(item.fetchSelfId()))).size
        + inventory.filter((item) => !item.fetchStackable?.()).length;
    const projectedRawItems = remaining.length + incomingNew;
    const load = inventory.reduce((sum, item) => sum + Number(item.fetchMass?.() || 0) * Number(item.fetchAmount()), 0);
    const lineLoad = lines => lines.reduce((sum, line) => sum + Number(line.item.fetchMass?.() || 0) * Number(line.count), 0);
    const projectedLoad = load - lineLoad(outgoingLines) + lineLoad(incomingLines);
    const maxLoad = session.actor.fetchMaxLoad?.();
    return {
        // Let an already over-capacity character give items away without adding slots.
        ok: projectedRawItems <= Math.max(MAX_INVENTORY_ITEMS, inventory.length),
        // An overloaded character must still be able to give weight away.
        weightOk: !Number.isFinite(maxLoad) || projectedLoad <= Math.max(maxLoad, load),
        load, projectedLoad, maxLoad,
        rawItems: inventory.length,
        equippedItems,
        looseItems: inventory.length - equippedItems,
        stackableItems: stackableItems.length,
        stackableKinds: existingSelfIds.size,
        canonicalSlots,
        incomingLines: incomingLines.length,
        incomingNew,
        projectedRawItems,
        maxItems: MAX_INVENTORY_ITEMS,
        incoming: incomingLines.map((line) => ({
            selfId: Number(line.selfId),
            count: Number(line.count),
            stackable: !!line.stackable,
            name: line.name
        }))
    };
}

function logInventoryCapacity(trade, session, snapshot) {
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info(
        'BotTradeCapacity :: trade=%s receiver=%s receiverType=%s raw=%d equipped=%d loose=%d stackableRows=%d stackableKinds=%d canonical=%d incomingLines=%d incomingNew=%d projectedRaw=%d max=%d accepted=%s incoming=%s',
        trade.id,
        actorName(session),
        isBotSession(session) ? 'bot' : 'player',
        snapshot.rawItems,
        snapshot.equippedItems,
        snapshot.looseItems,
        snapshot.stackableItems,
        snapshot.stackableKinds,
        snapshot.canonicalSlots,
        snapshot.incomingLines,
        snapshot.incomingNew,
        snapshot.projectedRawItems,
        snapshot.maxItems,
        snapshot.ok,
        JSON.stringify(snapshot.incoming)
    );
}

function transferEntries(trade) {
    const entries = [];
    for (const line of trade.playerItems.values()) {
        entries.push({
            direction: 'player_to_bot',
            fromSession: trade.playerSession,
            toSession: trade.botSession,
            fromActor: trade.playerActor,
            toActor: trade.botActor,
            line
        });
    }
    for (const line of trade.botItems.values()) {
        entries.push({
            direction: 'bot_to_player',
            fromSession: trade.botSession,
            toSession: trade.playerSession,
            fromActor: trade.botActor,
            toActor: trade.playerActor,
            line
        });
    }
    return entries;
}

// The database moved the items between the characters remembered before the
// wait. Memory is updated only for a side whose session still plays that
// character: a replaced actor is never saved again (item writes are keyed by
// the session's current actor and a reselected character loads from the
// database), and a new actor must not receive another character's items.
function applyLocalTransfers(moved, entries) {
    const byKey = new Map(entries.map((entry) => [`${entry.fromActor.fetchId()}:${entry.line.objectId}`, entry]));
    moved.forEach((record) => {
        const entry = byKey.get(`${record.fromCharacterId}:${record.sourceItemId}`);
        if (!entry) return;
        if (entry.fromSession.actor === entry.fromActor) {
            const sourceBackpack = entry.fromActor.backpack;
            const sourceItems = sourceBackpack.items || sourceBackpack.fetchItems();
            const sourceItem = sourceItems.find((item) => Number(item.fetchId()) === Number(record.sourceItemId));
            if (sourceItem) {
                if (Number(record.remaining) > 0) sourceItem.setAmount(Number(record.remaining));
                else sourceBackpack.items = sourceItems.filter((item) => Number(item.fetchId()) !== Number(record.sourceItemId));
            }
        }

        if (entry.toSession.actor !== entry.toActor) return;
        const targetBackpack = entry.toActor.backpack;
        const existing = entry.line.stackable
            ? targetBackpack.fetchItemFromSelfId?.(entry.line.selfId)
            : null;
        if (existing) existing.setAmount(Number(existing.fetchAmount()) + Number(entry.line.count));
        else if (targetBackpack.insertItem) {
            targetBackpack.insertItem(Number(record.targetItemId), entry.line.selfId, {
                name: entry.line.name,
                amount: entry.line.count,
                equipped: false,
                slot: entry.line.slot,
                enchant: entry.line.enchant,
                petData: entry.line.petData
            });
        }
    });
}

function publicMoved(entries) {
    return entries.map((entry) => ({
        selfId: entry.line.selfId,
        name: entry.line.name,
        count: entry.line.count,
        enchant: entry.line.enchant,
        direction: entry.direction
    }));
}

async function commit(playerSession) {
    // One commit owner per trade: a confirmation that arrives while the
    // transfer is in the database joins it instead of starting another one.
    const inFlight = committingTrade(playerSession);
    if (inFlight?.playerSession === playerSession && inFlight.commitPromise) {
        return inFlight.commitPromise.then((result) => (result.ok ? { ...result, idempotent: true } : result));
    }

    const replay = completionReplay(playerSession);
    if (replay) return { ...replay.result, idempotent: true };

    const trade = activeTradeFor(playerSession);
    if (!trade || trade.playerSession !== playerSession) return { ok: false, reason: 'no_active_trade' };
    const prepared = prepareCommit(trade);
    if (!prepared.ok) return prepared;

    // Mark the owner before the first await, so a second confirmation or a
    // cancellation sees the commit that is already running.
    trade.state = 'committing';
    trade.commitPromise = finishCommit(trade, playerSession, prepared.entries, prepared.databaseTransfers);
    return trade.commitPromise;
}

// The result of the trade this character completed a moment ago, for a
// repeated confirmation packet of the same trade.
function completionReplay(playerSession) {
    const replay = playerSession?.lastBotTradeCompletion;
    if (playerSession?.activeTrade || !replay || now() - Number(replay.completedAt || 0) > COMPLETION_REPLAY_TTL_MS) return null;
    if (Number(replay.playerId) !== Number(playerSession.actor?.fetchId?.())) return null;
    return replay;
}

function prepareCommit(trade) {
    if (trade.playerItems.size === 0 && trade.botItems.size === 0) {
        const result = { ok: false, reason: 'empty_or_invalid_trade' };
        recordSupplyTrade(trade, 'failed', result.reason, false);
        return result;
    }

    if (trade.negotiationId) {
        const validation = invoke('GameServer/Bot/Economy/BotNegotiationService').validateTrade(trade);
        if (!validation.ok) {
            recordSupplyTrade(trade, 'failed', validation.reason, false);
            return validation;
        }
    }

    const entries = transferEntries(trade);
    for (const entry of entries) {
        const validation = validateLine(trade, entry.fromSession, entry.line, { botSide: entry.fromSession === trade.botSession });
        if (!validation.ok) {
            recordSupplyTrade(trade, 'failed', validation.reason, false);
            return validation;
        }
    }
    const playerCapacity = inventoryCapacity(trade.playerSession, [...trade.botItems.values()], [...trade.playerItems.values()]);
    const botCapacity = inventoryCapacity(trade.botSession, [...trade.playerItems.values()], [...trade.botItems.values()]);
    logInventoryCapacity(trade, trade.playerSession, playerCapacity);
    logInventoryCapacity(trade, trade.botSession, botCapacity);
    if (!playerCapacity.ok || !botCapacity.ok) {
        const result = { ok: false, reason: 'inventory_capacity', capacityBlocked: {
            player: !playerCapacity.ok,
            bot: !botCapacity.ok
        } };
        recordSupplyTrade(trade, 'failed', result.reason, false);
        return result;
    }
    if (!playerCapacity.weightOk || !botCapacity.weightOk) {
        const result = { ok: false, reason: 'inventory_weight', weightBlocked: {
            player: !playerCapacity.weightOk,
            bot: !botCapacity.weightOk
        } };
        recordSupplyTrade(trade, 'failed', result.reason, false);
        return result;
    }

    const databaseTransfers = entries.map((entry) => ({
        fromCharacterId: entry.fromActor.fetchId(),
        toCharacterId: entry.toActor.fetchId(),
        sourceItemId: entry.line.objectId,
        selfId: entry.line.selfId,
        amount: entry.line.count,
        stackable: entry.line.stackable,
        name: entry.line.name,
        slot: entry.line.slot,
        petData: entry.line.petData
    }));
    return { ok: true, entries, databaseTransfers };
}

async function finishCommit(trade, playerSession, entries, databaseTransfers) {
    let moved;
    try {
        moved = await Database.transferInventoryBetweenCharacters(databaseTransfers, { validate() {
            // A queued character flush can change the bag or a weight buff.
            // Read the pinned actors even if a session has switched character.
            const player = inventoryCapacity({ actor: trade.playerActor }, [...trade.botItems.values()], [...trade.playerItems.values()]);
            const bot = inventoryCapacity({ actor: trade.botActor }, [...trade.playerItems.values()], [...trade.botItems.values()]);
            if (!player.weightOk || !bot.weightOk) {
                throw Object.assign(new Error('inventory_weight'), { tradeFailure: {
                    ok: false, reason: 'inventory_weight', weightBlocked: { player: !player.weightOk, bot: !bot.weightOk }
                } });
            }
        } });
    } catch (error) {
        // The transaction wrote nothing: the trade is open again and can be
        // confirmed or cancelled as before.
        trade.state = 'open';
        trade.commitPromise = null;
        const result = error.tradeFailure || { ok: false, reason: 'database_failed', error };
        recordSupplyTrade(trade, 'failed', result.reason, false);
        return result;
    }

    // The database holds the transfer now; the trade is committed even if the
    // memory update below throws, so it never stays in 'committing'. A throw
    // still reaches the caller, but the committed trade is always detached
    // and its reservations released, or both sessions would stay busy.
    trade.state = 'committed';
    trade.commitPromise = null;
    let result;
    try {
        applyLocalTransfers(moved, entries);
        trade.playerConfirmed = true;
        trade.botConfirmed = true;
        trade.completedAt = now();
        result = {
            ok: true,
            tradeId: trade.id,
            direction: trade.direction,
            negotiationId: trade.negotiationId || null,
            partnerSession: trade.botSession,
            // A side whose session plays another character now: the caller sends
            // that session nothing about this trade.
            playerActorChanged: trade.playerSession.actor !== trade.playerActor,
            botActorChanged: trade.botSession.actor !== trade.botActor,
            moved: publicMoved(entries)
        };
        recordSupplyTrade(trade, 'completed', 'native_trade_commit', true, {
            moved: result.moved
        });
        if (trade.negotiationId) {
            try { invoke('GameServer/Bot/Economy/BotNegotiationService').completeTrade(trade); } catch (error) { FailureLog.note('ai.cleanup.negotiation', error); }
        }
    } finally {
        if (trade.botSession.pendingResourceDelivery?.tradeId === trade.id) {
            trade.botSession.pendingResourceDelivery = undefined;
        }
        releaseReservations(trade);
        clearAttachedTrade(trade);
    }
    // Keep replay data serializable and detached from live session graphs.
    playerSession.lastBotTradeCompletion = {
        completedAt: trade.completedAt,
        playerId: Number(trade.playerActor?.fetchId?.()),
        result: { ...result, partnerSession: null }
    };
    const detail = (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) ? result.moved.map((item) => `${item.count} ${item.name}`).join(', ') : null;
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info("BotTrade :: %s completed trade with %s: %s", actorName(trade.playerSession), actorName(trade.botSession), detail);
    return result;
}

function confirmPlayerTrade(playerSession) {
    const inFlight = committingTrade(playerSession);
    if (inFlight?.playerSession === playerSession) return { ok: true, trade: inFlight };
    // A repeated confirmation of a trade that just completed reaches the
    // commit, which answers with the completed result.
    if (completionReplay(playerSession)) return { ok: true, trade: null, replay: true };
    const trade = activeTradeFor(playerSession);
    if (!trade || trade.playerSession !== playerSession) return { ok: false, reason: 'no_active_trade' };

    trade.playerConfirmed = true;
    if (!trade.botConfirmed) return { ok: false, reason: 'bot_not_confirmed' };
    return { ok: true, trade };
}

function cancel(session, reason = 'cancelled', notify = true) {
    const trade = session?.activeTrade;
    return cancelTrade(trade, reason, notify);
}

function cleanup(session, reason = 'lifecycle') {
    const cancelled = cancel(session, reason, true);
    if (cancelled) return true;
    try { return invoke('GameServer/Bot/Economy/BotNegotiationService').cleanup(session, reason); } catch (_) { return false; }
}

function activeTradeSummary(session) {
    const trade = activeTradeFor(session);
    if (!trade) return null;
    const lineSummary = (line) => ({ objectId: line.objectId, selfId: line.selfId, name: line.name, count: line.count, enchant: line.enchant });
    return {
        id: trade.id,
        direction: trade.direction,
        negotiationId: trade.negotiationId || null,
        expectedAdena: trade.expectedAdena || null,
        buffService: !!trade.buffService,
        createdAt: trade.createdAt,
        expiresAt: trade.expiresAt,
        playerConfirmed: trade.playerConfirmed,
        botConfirmed: trade.botConfirmed,
        playerItems: [...trade.playerItems.values()].map(lineSummary),
        botItems: [...trade.botItems.values()].map(lineSummary)
    };
}

module.exports = {
    MAX_BOT_GIFT_UNITS,
    MAX_ITEM_AMOUNT,
    MAX_TRADE_LINES,
    TRADE_RANGE,
    TRADE_TTL_MS,
    activeTradeSummary,
    startBuffTrade,
    resolveInventoryItem,
    addItem: addPlayerItem,
    cancel,
    cleanup,
    commit,
    confirmPlayerTrade,
    isTradableItem: isSafeOfferItem,
    offerBotItem,
    startNegotiatedTrade,
    startBotTrade,
    startBotTradeWithOffer,
    startPlayerTrade,
    updateOffer
};
