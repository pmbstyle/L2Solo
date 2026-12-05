'use strict';

// Temporary current-visit lines; the existing NPC owner commits each real
// seller separately. No saved basket, second wallet, or catalogue scan.
const Funding = require('./PurchaseFunding');
const Economy = require('./EconomyContext');
const ShotLoad = require('./TownShotLoad');
const DecisionEvents = invoke('GameServer/Bot/AI/DecisionEvents');
const Diagnostics = require('./EconomyDiagnostics');
const ArrowStock = require('../../Inventory/ArrowStock');
const Trace = require('../DecisionTrace');
const LIMIT = 12;
const sellerKey = seller => [seller.town, seller.sourceId, seller.locX, seller.locY, seller.locZ].join(':');
function quoteFor(selfId, town, price = null, seller = null) {
    const offers = invoke('GameServer/Bot/Economy/MarketOpportunity').npcOffers(selfId, town);
    let best = null;
    for (const offer of offers) {
        if (!(offer.price > 0) || price !== null && Number(offer.price) !== Number(price)
            || seller && sellerKey(offer) !== sellerKey(seller)) continue;
        if (!best || offer.price < best.price) best = offer;
    }
    return best;
}
function observePlan(state, current, selfId, amount, count, available, offer, attribution, reason) {
    if (!Diagnostics.active()) return;
    const price = Number(offer.price);
    Diagnostics.count('npc_plan', count > 0 ? 'planned' : 'refused', reason);
    if (Trace.detailed(state.characterId)) Trace.detail({ owner: Number(state.characterId),
        phase: 'npc_plan', reason, caller: 'NpcRestockPlan', item: Number(selfId),
        requested: amount, planned: count, available, budget: available, wallet: Number(current.adena),
        unitPrice: price, npcId: Number(offer.sourceId), town: offer.town,
        source: attribution.errand?.purpose || attribution.source || 'stock', errandAt: Number(attribution.errand?.at),
        decisionSeq: Number(state.stats?.decisionSeq), activityLeaf: Number(state.stats?.activityLeaf),
        revision: Number(state.simulation?.revision), wishKey: state.stats?.wishFocus?.[0] });
}
function collect(state, options = {}) {
    const town = options.town || state.currentRegion;
    if (Diagnostics.active()) Diagnostics.count('npc_plan', 'request', 'collect');
    if (!town) return [];
    const started = Diagnostics.active() ? performance.now() : 0;
    let current = { ...state, phase: 'cold', inventory: { ...state.inventory } };
    const Shot = invoke('GameServer/Inventory/ShotStock');
    const Potions = invoke('GameServer/Bot/AI/HealingPotionStock');
    const survivalIds = new Set([736, Shot.planForState(current).selfId, Potions.purchasePotionFor(current).selfId]);
    // The visit's funding and amounts, over the bag after the purchases before
    // (the wallet after the sale). Funding ranks each wish at the bot's own
    // estimate: main's kit at its own prices (EconomyContext.keptKit), the
    // worker's build. Amounts are that same kit's rates priced at this town's
    // quotes, unless the visit holds its own (a hot visit: options.kit, fixed
    // after its sale).
    const onMain = require('node:worker_threads').isMainThread;
    // Each line pays PurchaseFunding.payable: the bag and the bot's own buy orders' escrow
    // (the board's records live on main).
    const escrow = onMain ? invoke('GameServer/Bot/Economy/BotAfkMarketService').buyOrderEscrow(state.characterId) : 0;
    const quote = id => quoteFor(id, town, null, options.seller)?.price;
    let preparedState = null, prepared = null, kitState = null, visitKit = null;
    const economics = () => {
        if (preparedState !== current) {
            prepared = onMain ? Economy.keptKit(current) : Economy.forState(current);
            preparedState = current;
        }
        return prepared;
    };
    const kit = () => {
        if (options.kit) return options.kit;
        if (kitState !== current) {
            // The worker's amounts read the rates of the build that funds them.
            const rates = onMain ? undefined : economics()?.plan?.rates;
            visitKit = Economy.keptKit(current, {}, { quote, ...(rates ? { rates } : {}) });
            kitState = current;
        }
        return visitKit;
    };
    const baskets = new Map();
    let order = 0;
    const add = (selfId, amount, offer, terms = {}, attribution = {}) => {
        if (order >= LIMIT || !offer || offer.town !== town || !(amount > 0)
            || options.seller && sellerKey(offer) !== sellerKey(options.seller)) return;
        const price = Number(offer.price);
        const survival = attribution.survival ?? (attribution.survivalCost !== undefined ? null
            : survivalIds.has(Number(selfId)) ? Funding.survivalTranche(economics(), selfId, price) : null);
        const funding = { ...terms, itemId: Number(selfId), ...(survival
            ? Funding.stockTerms(null, Number(selfId), survival) : { survivalCost: attribution.survivalCost ?? 0 }) };
        const cap = attribution.money == null ? Infinity : Math.max(0, Number(attribution.money));
        const template = require('../../Item/ItemTemplateIndex').find(invoke('GameServer/DataCache').items, Number(selfId));
        const maximum = template?.etc?.stackable ? Number.MAX_SAFE_INTEGER : 10000;
        let desired = Math.floor(amount);
        if (attribution.errand?.purpose === 'shots') {
            const plan = Shot.planForState(current);
            if (Shot.isPersonalShot(current, selfId)) {
                const held = Number(current.inventory?.[selfId]?.amount || 0) + Shot.beginnerAmount(current, plan);
                desired = ShotLoad.limitTarget(current, plan, held + desired) - held;
            }
        }
        const available = Funding.payable(current, escrow, funding);
        const count = Math.min(maximum, desired, Math.floor(Math.min(cap, available) / price),
            ArrowStock.admitted(current, selfId, desired));
        if (!(count > 0)) {
            if (Diagnostics.active()) observePlan(state, current, selfId, amount, 0, available, offer, attribution, 'no_units');
            return;
        }
        const key = sellerKey(offer);
        if (!baskets.has(key)) baskets.set(key, { seller: offer, lines: [] });
        const basket = baskets.get(key);
        let line = basket.lines.find(row => row.selfId === Number(selfId));
        if (line && (line.unitPrice !== price || line.amount + count > maximum
            || !Number.isSafeInteger(line.amount + count))) {
            if (Diagnostics.active()) observePlan(state, current, selfId, amount, 0, available, offer, attribution, 'line_changed');
            return;
        }
        if (Diagnostics.active()) observePlan(state, current, selfId, amount, count, available, offer, attribution,
            count < desired ? 'partial' : 'funded');
        if (!line) {
            line = { selfId: Number(selfId), amount: 0, unitPrice: price, fundingParts: [],
                autoEquip: attribution.autoEquip === true, errands: [] };
            basket.lines.push(line);
        }
        line.amount += count;
        line.fundingParts.push({ amount: count, funding, order: order++ });
        if (attribution.errand) line.errands.push({ errand: attribution.errand, units: count, spent: count * price });
        // The virtual purchase is a new state and bag (readers key on their identity).
        const adena = Math.max(0, Number(current.adena || 0) - count * price), inventory = { ...current.inventory };
        inventory[selfId] = { ...inventory[selfId], selfId: Number(selfId), amount: Number(inventory[selfId]?.amount || 0) + count };
        inventory[57] = { ...inventory[57], selfId: 57, amount: adena };
        current = { ...current, adena, inventory,
            stats: { ...current.stats, money: Funding.packetAfterPurchase(current.stats?.money, count * price, funding) } };
    };
    // Preserve the existing survival ordering: potions, escape scroll, work,
    // then shots. Each next shortage and allowance sees the virtual purchase.
    if (options.potions !== false) {
        const potion = Potions.purchasePotionFor(current), offer = quoteFor(potion.selfId, town, null, options.seller);
        if (offer) {
            const context = economics();
            const plan = Potions.restockPlan(current, { potion, unitPrice: offer.price, context, kit: kit() });
            add(potion.selfId, plan.amount, offer, {}, { survival: Funding.survivalTranche(context, potion.selfId, offer.price) });
        }
    }
    if (options.scrolls !== false) {
        const Scrolls = invoke('GameServer/Bot/Travel/ScrollStock');
        const offer = quoteFor(736, town, null, options.seller);
        if (offer) {
            const context = economics();
            const plan = Scrolls.restockPlan(current, { unitPrice: offer.price, context, kit: kit() });
            add(736, plan.amount, offer, plan.funding, { survival: Funding.survivalTranche(context, 736, offer.price) });
        }
    }
    const extras = (options.extras || []).slice(0, LIMIT);
    for (const extra of extras.filter(row => !ArrowStock.isArrow(row))) {
        const offer = extra.offer || quoteFor(extra.selfId, town, extra.unitPrice ?? null, options.seller);
        add(extra.selfId, extra.amount, offer, extra.funding, extra);
    }
    if (options.shots !== false) {
        const shot = Shot.planForState(current), offer = quoteFor(shot.selfId, town, null, options.seller);
        if (offer) {
            const context = economics();
            const shotKit = options.shotRefillTarget === undefined ? kit()
                : invoke('GameServer/Clan/ClanConsumableSupply').refillKit(kit(), options.shotRefillTarget);
            const targetAmount = ShotLoad.limitRestock(current, shot, context, shotKit);
            const plan = Shot.restockPlan(current, { plan: shot, unitPrice: offer.price, potionUnitPrice: 0,
                context, kit: shotKit, targetAmount });
            add(shot.selfId, plan.npcAmount, offer, {}, { survival: Funding.survivalTranche(context, shot.selfId, offer.price) });
        }
    }
    // Arrow capacity sees every other funded item in this restock first.
    for (const extra of extras.filter(ArrowStock.isArrow)) {
        const offer = extra.offer || quoteFor(extra.selfId, town, extra.unitPrice ?? null, options.seller);
        add(extra.selfId, extra.amount, offer, extra.funding, extra);
    }
    if (Diagnostics.active()) Diagnostics.duration('npc_plan', performance.now() - started);
    return [...baskets.values()];
}
async function purchase(state, options = {}) {
    let current = state;
    const receipts = [];
    const Basket = require('./NpcPurchaseBasket'); // lazy: optional, a purchase only
    for (const basket of collect(state, options)) {
        let bought;
        try { bought = await Basket.purchase(current, basket); }
        catch (error) {
            if (!Basket.finalRefusal(error)) throw error;
            utils.infoWarn('BotMarket', 'restock refused for %s: %s', state.characterId, error.message);
            break;
        }
        receipts.push(bought);
        current = bought.state || current;
        if (bought.hot) break;
    }
    return { state: current, receipts };
}
async function purchaseForActor(actor, options = {}) {
    if (options.shots !== false && require('./BotWarehouseService').hasActorShotWithdrawal(actor, actor.session?.coldLifeState)) {
        options = { ...options, shots: false };
    }
    if (options.shots !== false && options.clanShots !== false && Number(actor.fetchClanId?.()) > 0) {
        const plan = invoke('GameServer/Inventory/ShotStock').planForActor(actor);
        if (!options.extras?.some(row => Number(row.selfId) === plan.selfId)) {
            const withdrawal = await invoke('GameServer/Clan/ClanConsumableSupply').forActorShots(actor, { plan, kit: options.kit, limitLoad: true });
            if (withdrawal) options = { ...options, shotRefillTarget: withdrawal.target };
        }
    }
    // The money packet of the decision the body holds (DecisionEvents.held).
    let statsPacket = DecisionEvents.held(actor.session)?.statsPacket;
    const state = Economy.stateForActor(actor);
    state.maxLoad = actor.fetchMaxLoad?.();
    state.stats = { ...state.stats, ...statsPacket };
    const receipts = [];
    for (const basket of collect(state, options)) {
        const bought = await require('./NpcPurchaseBasket').purchaseForActor(actor, {
            ...basket, statsPacket });
        receipts.push(bought);
        if (bought.state?.stats?.money) statsPacket = { ...statsPacket, money: bought.state.stats.money };
        if (bought.hot === false || !bought.ok || actor.session?.actor !== actor) break;
    }
    return { ok: receipts.every(row => row.ok), receipts,
        units: receipts.reduce((sum, row) => sum + Number(row.units || 0), 0),
        spent: receipts.reduce((sum, row) => sum + Number(row.spent || 0), 0) };
}
module.exports = { LIMIT, sellerKey, quoteFor, collect, purchase, purchaseForActor };
