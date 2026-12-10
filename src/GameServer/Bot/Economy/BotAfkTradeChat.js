const { speech: botText, intentText } = require('../AI/BotSpeechLanguage');
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const AfkTrade = invoke('GameServer/AfkTrade/AfkTradeService');
const Negotiation = invoke('GameServer/Bot/Economy/BotNegotiationService');
const BotMarketPricing = invoke('GameServer/Bot/Economy/BotMarketPricing');
const DataCache = invoke('GameServer/DataCache');

const BUY_NEGOTIATION_MS = 90 * 1000;
const buyNegotiations = new Map();

function buyKey(ownerId, playerId) { return `${ownerId}:${playerId}`; }

function activeBuy(shop, playerSession) {
    const key = buyKey(shop.store.ownerId, playerSession?.actor?.fetchId?.());
    const offer = buyNegotiations.get(key);
    if (!offer) return null;
    if (offer.expiresAt <= Date.now() || offer.shopId !== shop.store.shopId
        || offer.revision !== shop.store.revision) {
        buyNegotiations.delete(key);
        return null;
    }
    return offer;
}

function activeShop(state) {
    const projection = AfkTrade.findOwnerProjection(state?.characterId);
    const store = projection?.actor?.fetchPrivateStore?.();
    return store?.botOwned && [AfkTrade.SELL, AfkTrade.BUY].includes(Number(store.storeType))
        ? { session: projection.session, store } : null;
}

function priceInMessage(message) {
    const compact = message.match(/(?<![\w.,+-])(\d+(?:[.,]\d+)?)\s*([km])\b/i);
    if (compact) {
        const multiplier = compact[2].toLowerCase() === 'm' ? 1000000 : 1000;
        const amount = Number(compact[1].replace(',', '.')) * multiplier;
        if (Number.isSafeInteger(amount) && amount > 0) return amount;
    }
    const plain = message.match(/(?<![\w.,+-])(\d+(?:[.,\s]+\d+)*)\s*(?:adena|\u0430\u0434\u0435\u043d[\u0430-\u044f]*)(?![\p{L}\p{N}_])/iu)
        || message.match(/(?:offer|pay|\u043f\u0440\u0435\u0434\u043b\u0430\u0433\u0430\u044e|\u0434\u0430\u043c|for|\u0437\u0430)\s+(\d+(?:[.,\s]+\d+)*)/i);
    if (!plain) return 0;
    // Prices are whole Adena. Read the whole token before validating it so a
    // decimal or malformed grouping can never turn into a smaller offer.
    const token = plain[1].replace(/\s/g, ' ');
    if (!/^\d+$/.test(token) && !/^\d{1,3}([., ])\d{3}(?:\1\d{3})*$/.test(token)) return 0;
    const amount = Number(token.replace(/[., ]/g, ''));
    return Number.isSafeInteger(amount) && amount > 0 ? amount : 0;
}

function mentionedLine(lines, message, allowSingleLine = true) {
    const candidates = lines.filter((line) => Number(line.count) > 0).map((line) => {
        const name = String(line.name || '').toLowerCase();
        const words = name.split(/[^a-z0-9]+/).filter((word) => word.length >= 4);
        const hits = words.filter((word) => message.includes(word)).length;
        return { line, score: message.includes(name) ? 100 + hits : hits };
    }).filter((candidate) => candidate.score > 0)
        .sort((a, b) => b.score - a.score);
    if (candidates.length && (candidates.length === 1 || candidates[0].score > candidates[1].score)) {
        return candidates[0].line;
    }
    return allowSingleLine && lines.filter((line) => Number(line.count) > 0).length === 1
        ? lines.find((line) => Number(line.count) > 0) : null;
}

function context(state, playerSession = null) {
    const shop = activeShop(state);
    if (!shop) return null;
    const active = Number(shop.store.storeType) === AfkTrade.BUY
        ? activeBuy(shop, playerSession)
        : Negotiation.activeSummary(shop.session);
    const ownActive = active && (!active.playerName
        || active.playerName === playerSession?.actor?.fetchName?.());
    return {
        purpose: 'shop_listings_not_equipped_items',
        side: Number(shop.store.storeType) === AfkTrade.BUY ? 'buy' : 'sell',
        town: shop.store.town,
        items: shop.store.items.filter((line) => Number(line.count) > 0).map((line) => ({
            selfId: Number(line.selfId), name: line.name,
            count: Number(line.count), unitPrice: Number(line.price),
            grade: ItemTemplateIndex.find(DataCache.items, line.selfId)?.etc?.rank
        })),
        activeNegotiation: Boolean(ownActive)
    };
}

function parse(state, text, playerSession = null) {
    const shop = activeShop(state);
    if (!shop) return null;
    const message = String(text || '').trim();
    const lower = intentText(message).toLowerCase();
    const buying = Number(shop.store.storeType) === AfkTrade.BUY;
    const active = buying ? activeBuy(shop, playerSession) : Negotiation.activeSummary(shop.session);
    const ownActive = active && (!active.playerName
        || active.playerName === playerSession?.actor?.fetchName?.());
    const quantityAcceptance = lower.match(/(?:,\s*|\s+)for\s+(one|[1-9]\d*)[.!?\s]*$/i);
    const acceptanceText = quantityAcceptance ? lower.slice(0, quantityAcceptance.index).trim() : lower;
    const acceptedQuantity = quantityAcceptance && Number(quantityAcceptance[1] === 'one' ? 1 : quantityAcceptance[1]);
    if (ownActive && (!quantityAcceptance || acceptedQuantity === Number(active.quantity))
        && /^(?:accept|agree|deal|yes|yep|sure|ok|okay|\u0441\u043e\u0433\u043b\u0430\u0441\u0435\u043d|\u0441\u043e\u0433\u043b\u0430\u0441\u043d\u0430|\u0434\u043e\u0433\u043e\u0432\u043e\u0440\u0438\u043b\u0438\u0441\u044c|\u0431\u0435\u0440\u0443|\u0434\u0430|\u0430\u0433\u0430)(?:[,\s]+(?:please|thanks|thank you|the offer|that price))?[.!?\s]*$/i.test(acceptanceText)) {
        return { ...shop, action: 'accept' };
    }
    if (ownActive && /^(?:decline|cancel|\u043e\u0442\u043c\u0435\u043d\u0430|\u043d\u0435\u0442|\u043f\u0435\u0440\u0435\u0434\u0443\u043c\u0430\u043b)(?:[\s,!.?]|$)/i.test(lower)) {
        return { ...shop, action: 'decline' };
    }
    if (/(?:update|change|refresh).{0,16}(?:shop|store|price)|(?:\u043e\u0431\u043d\u043e\u0432\u0438|\u043f\u043e\u043c\u0435\u043d\u044f\u0439|\u0438\u0437\u043c\u0435\u043d\u0438).{0,16}(?:\u043b\u0430\u0432\u043a|\u043c\u0430\u0433\u0430\u0437\u0438\u043d|\u0446\u0435\u043d)/i.test(lower)) {
        return { ...shop, action: 'status' };
    }
    const price = priceInMessage(lower);
    const tradeCue = buying
        ? /\b(?:sell|offer|vendo|vender|vends|vendre|ofrezco|ofereço|propose)\b|\u043f\u0440\u043e\u0434\u0430\u043c|\u043f\u0440\u043e\u0434\u0430\u044e|\u043f\u0440\u0435\u0434\u043b\u0430\u0433\u0430\u044e/i.test(lower)
        : /\b(?:offer|buy|pay|compro|comprar|achete|achète|acheter|ofrezco|ofereço|propose)\b|\u043f\u0440\u0435\u0434\u043b\u0430\u0433\u0430\u044e|\u043a\u0443\u043f\u043b\u044e|\u0434\u0430\u043c\s|\u0442\u043e\u0440\u0433/i.test(lower);
    const namedLine = mentionedLine(shop.store.items, lower, false);
    // A preposition or an ordinary future shopping remark is not an offer.
    // Incomplete help needs an actual listed item and a trading verb.
    if (!(price && (tradeCue || namedLine) || tradeCue && namedLine)) return null;
    const quantityMatch = lower.match(/(?:x|\u0445|×)\s*(\d+)/i);
    const quantity = quantityMatch ? Number(quantityMatch[1]) : 1;
    const line = mentionedLine(shop.store.items, lower);
    if (!price || !line || !Number.isSafeInteger(price) || !Number.isSafeInteger(quantity)) {
        return { ...shop, action: 'help' };
    }
    return { ...shop, action: ownActive ? 'counter' : 'quote',
        itemId: Number(line.selfId), quantity, totalPrice: price };
}

function intentForAction(state, playerSession, action, data = {}) {
    const shop = activeShop(state);
    if (!shop) return null;
    if (action === 'shop_status') return { ...shop, action: 'status' };
    if (action === 'shop_accept') return { ...shop, action: 'accept' };
    if (action === 'shop_decline') return { ...shop, action: 'decline' };
    if (action !== 'shop_offer') return null;
    const itemId = Number(data.shopItemId);
    const quantity = Number(data.shopQuantity || 1);
    const totalPrice = Number(data.shopTotalPrice);
    if (!shop.store.items.some((line) => Number(line.selfId) === itemId && Number(line.count) >= quantity)
        || !Number.isSafeInteger(quantity) || quantity < 1
        || !Number.isSafeInteger(totalPrice) || totalPrice < 1) {
        return { ...shop, action: 'help' };
    }
    const active = Number(shop.store.storeType) === AfkTrade.BUY
        ? activeBuy(shop, playerSession) : Negotiation.activeSummary(shop.session);
    const ownActive = active && (!active.playerName
        || active.playerName === playerSession?.actor?.fetchName?.());
    return { ...shop, action: ownActive ? 'counter' : 'quote', itemId, quantity, totalPrice };
}

function buyPriceLimit(line) {
    const template = ItemTemplateIndex.findRequired(DataCache.items, line.selfId);
    const reference = BotMarketPricing.referencePrice({
        selfId: line.selfId, basePrice: Number(template?.template?.price || line.price),
        enchant: line.enchant
    });
    return Math.max(Number(line.price), Math.min(
        Math.floor(reference * 0.95), Math.floor(Number(line.price) * 1.12)
    ));
}

async function handleBuy(playerSession, intent) {
    const shop = intent.store;
    const key = buyKey(shop.ownerId, playerSession?.actor?.fetchId?.());
    const current = activeBuy(intent, playerSession);
    if (intent.action === 'decline') {
        buyNegotiations.delete(key);
        return { handled: true, ok: true, action: 'shop_decline',
            reply: botText("No deal. My buy shop keeps its current bid.") };
    }
    if (intent.action === 'accept' && !current) return {
        handled: true, ok: false, action: 'shop_accept', reason: 'shop_offer_changed',
        reply: botText("That offer has changed. Check my shop and send a new price.")
    };
    if (intent.action === 'accept') {
        const line = shop.items.find((item) => Number(item.afkTradeLineId) === current.lineId);
        if (!line || Number(line.count) < current.quantity) {
            buyNegotiations.delete(key);
            return { handled: true, ok: false, action: 'shop_accept', reason: 'shop_offer_changed',
                reply: botText("That offer has changed. Check my shop and send a new price.") };
        }
        try {
            const updated = await AfkTrade.repriceBot(shop.ownerId, current.lineId,
                current.unitPrice, current.revision, current.quantity);
            buyNegotiations.delete(key);
            return { handled: true, ok: true, action: 'shop_accept',
                reply: botText("Deal. My buy shop now offers {0} Adena each for {1}x {2}.", current.unitPrice, current.quantity, line.name),
                store: updated };
        } catch (error) {
            buyNegotiations.delete(key);
            return { handled: true, ok: false, action: 'shop_accept', reason: error.message,
                reply: botText("I cannot fund that price now. Check my shop and try again.") };
        }
    }
    const line = shop.items.find((item) => Number(item.selfId) === intent.itemId);
    if (!line || intent.quantity < 1 || intent.quantity > Number(line.count)
        || intent.totalPrice % intent.quantity !== 0) return {
        handled: true, ok: false, action: 'shop_quote', reason: 'invalid_shop_offer',
        reply: botText("Tell me: sell Item Name x1 for 500 Adena. Use a whole price per item.")
    };
    const proposed = intent.totalPrice / intent.quantity;
    const limit = buyPriceLimit(line);
    const unitPrice = Math.min(proposed, limit);
    const offer = { shopId: shop.shopId, revision: shop.revision,
        lineId: line.afkTradeLineId, quantity: intent.quantity, unitPrice,
        expiresAt: Date.now() + BUY_NEGOTIATION_MS };
    buyNegotiations.set(key, offer);
    return { handled: true, ok: true,
        action: intent.action === 'counter' ? 'shop_counter' : 'shop_quote',
        reply: botText("I can pay {0} Adena for {1}x {2}. Reply accept, or send another offer.", unitPrice * intent.quantity, intent.quantity, line.name),
        negotiation: offer };
}

async function handle(playerSession, state, intent) {
    if (!intent) return null;
    const bot = intent.session;
    if (intent.action === 'status') {
        const lines = intent.store.items.filter((line) => Number(line.count) > 0)
            .map((line) => botText("{0}x {1} at {2} Adena each", line.count, line.name, line.price));
        return { handled: true, ok: true, action: 'shop_status',
            reply: lines.length
                ? botText("My shop currently lists {0}. Send me a price offer to change a listing.", lines.join('; '))
                : botText("My shop has no available stock right now.") };
    }
    if (intent.action === 'help') return {
        handled: true, ok: false, reason: 'shop_offer_format', action: 'shop_quote',
        reply: Number(intent.store.storeType) === AfkTrade.BUY
            ? botText("Tell me: sell Item Name x1 for 500 Adena. I can negotiate only listed items.")
            : botText("Tell me: offer 500 Adena for Item Name x1. I can negotiate only listed stock.")
    };
    if (Number(intent.store.storeType) === AfkTrade.BUY) return handleBuy(playerSession, intent);
    if (['quote', 'counter'].includes(intent.action)) {
        const line = intent.store.items.find((item) => Number(item.selfId) === Number(intent.itemId));
        const quantity = Number(intent.quantity);
        const unitPrice = Number(intent.totalPrice) / quantity;
        const lots = invoke('GameServer/Bot/Economy/BotAfkMarketService');
        if (line && (!Number.isSafeInteger(unitPrice)
            || !lots.viableSellLine({ ...line, count: quantity, price: unitPrice }))) {
            return { handled: true, ok: false, reason: 'invalid_shop_offer', action: 'shop_quote',
                reply: botText("Offer a positive whole quantity and a whole Adena price per item.") };
        }
    }
    let result;
    if (intent.action === 'quote') {
        result = Negotiation.quoteItem(bot, playerSession,
            intent.itemId, intent.quantity, intent.totalPrice);
    } else if (intent.action === 'counter') {
        const active = Negotiation.activeSummary(bot);
        result = active && Number(active.itemSelfId) === Number(intent.itemId)
            ? Negotiation.counterOffer(bot, playerSession, intent.totalPrice)
            : { ok: false, reason: 'negotiation_item_changed' };
    } else if (intent.action === 'accept') {
        result = await Negotiation.acceptPrice(bot, playerSession);
    } else {
        result = Negotiation.declinePrice(bot, playerSession);
    }
    if (!result?.ok) return { handled: true, ok: false,
        reason: result?.reason || 'shop_negotiation_failed', action: `shop_${intent.action}`,
        reply: result?.reason === 'price_out_of_bounds'
            ? botText("That price is outside the range I can accept.")
            : botText("That offer is no longer available. Check my shop and try again.") };
    const quote = result.negotiation;
    const reply = intent.action === 'accept'
        ? botText("Deal. My shop now lists {0}x {1} for {2} Adena each.", quote.quantity, quote.itemName, quote.currentUnitPrice)
        : intent.action === 'decline'
            ? botText("No deal. My shop keeps its current price.")
            : botText("I can do {0} Adena for {1}x {2}. Reply accept, or send another offer.", quote.currentTotalPrice, quote.quantity, quote.itemName);
    return { handled: true, ok: true, reason: result.reason || `shop_${intent.action}`,
        action: `shop_${intent.action}`, reply, negotiation: quote };
}

module.exports = { context, handle, intentForAction, parse };
