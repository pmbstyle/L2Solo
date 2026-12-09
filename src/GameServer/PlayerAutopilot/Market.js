const Trade = require('../Bot/TradeService');
const Offers = require('../Bot/Economy/MarketOpportunity');
const Economy = require('../Bot/Economy/EconomyContext');
const Gear = require('../Bot/AI/GearAcquisitionPlanner');
const Navigation = require('../Bot/AI/CompanionNavigationRecovery');
const Counter = require('../Bot/AI/TownNpcApproach');
const Transit = require('../Bot/AI/TownTransitPolicy');
const Payment = require('../Bot/Travel/TripPayment');
const Capacity = require('../Inventory/PickupCapacity');
const Limits = require('../Inventory/InventoryLimits');
const Afk = require('../AfkTrade/AfkTradeService');
const Inventory = require('../Inventory/InventoryMutationQueue');
const Templates = require('../Item/ItemTemplateIndex');
const Npcs = require('../World/NpcObjectIndex');
const World = invoke('GameServer/World/World');
const Database = invoke('Database');
const RECHECK_MS = 30000;

function atStall(offer) {
    return !!offer?.store && !offer.store.conditional && !!(offer.session?.actor || offer.projection?.actor);
}

function trader(offer) {
    return offer.sourceType === 'npc' ? Npcs.nearTemplate(World, offer.sourceId, offer.locX, offer.locY, 300)
        : offer.projection?.actor || offer.session?.actor;
}

function atScrollCounter(actor, merchant) {
    return require('../Siege/CastleServices').near(actor, merchant) &&
        Counter.canInteract(Counter.pointOf(actor), Counter.npcTarget(merchant));
}

function choose(run) {
    const { session, wish } = run, actor = session.actor;
    const state = Economy.stateForActor(actor, session);
    const plan = state.stats.equipmentPlan;
    const town = invoke('GameServer/Bot/BotAI').getClosestTown(actor.fetchLocX(), actor.fetchLocY(), actor.fetchLocZ());
    const shopping = wish?.activity === 'shopping' && wish.itemId > 0;
    const itemId = shopping ? wish.itemId : plan?.target?.selfId;
    if (itemId) {
        const template = Templates.find(invoke('GameServer/DataCache').items, itemId);
        const gear = Number(template?.etc?.slot) > 0;
        const need = shopping ? require('../Bot/Population/ColdEconomyDecision').remainingToOrder(wish, state)
            : state.inventory[itemId]?.amount ? 0 : 1;
        const budget = Math.max(0, state.adena - (plan?.market?.reserve ?? Gear.operationalAdenaReserve(state)));
        const gearQuote = shopping ? wish.unitPrice : plan?.market?.price;
        const cap = gear ? Math.min(gearQuote || Infinity, Gear.progressionPriceCap(template.etc.rank, state.level))
            : Number(wish?.unitPrice || wish?.price) || Number(template?.template?.price) || 0;
        if (need > 0 && (!gear || run.goal.permissions.changeEquipment) && cap > 0 && budget > 0) {
            const offer = Offers.hotOffers(itemId, { buyerCharacterId: run.id, budget: Math.min(budget, cap),
                town: shopping && wish.town || plan?.market?.town || town.name,
                accept: offer => atStall(offer) || offer.sourceType === 'npc' && !!trader(offer) })[0];
            if (offer) return { offer, itemId, buying: true, amount: Math.min(need, gear ? 1 : Infinity,
                offer.count, Math.floor(budget / offer.price)), price: offer.price, objectId: offer.objectId };
        }
    }
    const buyer = Trade.findAfkBuyerForActor(actor, town, state, { accept: atStall });
    if (!buyer) return null;
    const { offer, sale } = buyer;
    const line = offer.storeItem;
    const item = Trade.sellableActorItems(actor, state).find(item => Number(item.fetchSelfId()) === Number(line.selfId)
        && (run.goal.lootPolicy === 'bot' || !run.cargo?.has(item.fetchId()))
        && Number(item.fetchEnchantLevel() || 0) === Number(line.enchant || 0));
    if (!item || !sale[line.selfId]) return null;
    return { offer, buying: false, itemId: line.selfId, objectId: item.fetchId(), price: line.price,
        amount: Math.min(item.fetchAmount(), sale[line.selfId], line.count) };
}

async function buyFromNpc(run, visit) {
    const { session } = run, { offer, itemId, amount, price } = visit;
    const actor = session.actor, merchant = trader(offer);
    if (!merchant || merchant.isDead()) return;
    const shop = require('../Siege/CastleServices');
    const validate = () => {
        const inReach = visit.reserveScroll ? atScrollCounter(actor, merchant) :
            Math.hypot(actor.fetchLocX() - merchant.fetchLocX(), actor.fetchLocY() - merchant.fetchLocY(),
                actor.fetchLocZ() - merchant.fetchLocZ()) <= 150;
        if (!inReach || run.reason || actor.isDead() || trader(offer) !== merchant || merchant.isDead())
            throw Error('npc_seller_changed');
    };
    validate();
    session.activeNpcTalk = { objectId: merchant.fetchId() };
    try {
        const castleTax = shop.shopTaxes(session, [{ selfId: itemId, price }]);
        if (castleTax) {
            const context = session.activeNpcShop = { itemIds: new Set([itemId]), castleTax };
            await shop.purchaseTaxedShop(session, context, [{ selfId: itemId, amount }]);
        } else {
            const result = await Database.purchaseNpcInventoryBasket(run.id, { seller: offer, autoEquip: false,
                lines: [{ selfId: itemId, amount, unitPrice: price }], validate() {
                    validate();
                    if (shop.shopTaxes(session, [])) throw Error('npc_quote_changed');
                } });
            if (result.ok) Afk.syncOnlineInventory(run.id, await Database.fetchItems(run.id));
        }
    } finally {
        session.activeNpcTalk = null;
        session.activeNpcShop = null;
    }
}

function transact(run, visit) {
    const actor = run.session.actor, { offer, itemId, amount, objectId, price, buying } = visit;
    const store = offer.store;
    if (run.reason || actor.isDead() || amount < 1) return;
    if (visit.reserveScroll) {
        if (run.goal.lootPolicy !== 'bot' || !needsScroll(actor)) return;
    } else if (!run.goal.permissions.marketTrade) return;
    if (buying && Capacity.check(actor, itemId, amount, {}).reason) return;
    if (offer.sourceType === 'npc') return buyFromNpc(run, visit);
    if (buying && offer.storeItem?.count < amount) return;
    if (store.afkTrade) {
        const options = { lineId: offer.storeItem.afkTradeLineId, expectedPrice: price, expectedRevision: visit.revision, objectId };
        return buying ? Afk.buyFromShop(run.id, store, itemId, amount, options)
            : Afk.sellToShop(run.id, store, itemId, amount, options);
    }
    const options = { objectId, expectedUnitPrice: price, expectedRevision: visit.revision };
    return buying ? Trade.buyFromStore(actor, store, itemId, amount, options) : Trade.sellToStore(actor, store, itemId, amount, options);
}

function needsScroll(actor) {
    return !Payment.hasActorScroll(actor) && Payment.actorAdena(actor) > 0 &&
        actor.backpack.fetchItems().length + 1 < Limits.forActor(actor);
}

// Buy one return scroll with the character's Adena on a town visit, even if
// player-market trading is disabled. Leave a free slot for the next hunt.
function stockScroll(run) {
    const { session } = run, actor = session.actor, now = Date.now();
    if (run.goal.lootPolicy !== 'bot' || (!run.marketVisit && (now < run.nextScrollCheck || !needsScroll(actor)))) return false;
    if (session.activeTrade || session.spotRelocation || session.hotBackgroundPartyId ||
        actor.state.fetchCombats() || actor.isBlocked() || session.currentTargetId) return false;
    if (!run.marketVisit) {
        if (session.pendingPathRequest || actor.state.inMotion()) return false;
        run.nextScrollCheck = now + RECHECK_MS;
        const town = Transit.townAt(actor);
        if (!town || Capacity.check(actor, Payment.SCROLL_OF_ESCAPE, 1, {}).reason) return false;
        const from = Counter.pointOf(actor);
        const offers = Offers.npcOffers(Payment.SCROLL_OF_ESCAPE, town)
            .filter(offer => offer.available && offer.price <= Payment.actorAdena(actor) &&
                !(run.scrollSellerRetry?.get(offer.sourceId) > now) && trader(offer)?.isDead() === false);
        const distance = offer => Math.hypot(from.locX - offer.locX, from.locY - offer.locY);
        offers.sort((a, b) => distance(a) - distance(b));
        const offer = offers[0];
        if (!offer) return false;
        run.marketVisit = { offer, buying: true, reserveScroll: true, itemId: Payment.SCROLL_OF_ESCAPE,
            amount: 1, price: offer.price, started: now };
    }
    return run.marketVisit.reserveScroll ? visitTrader(run) : false;
}

function tick(run) {
    const { session } = run, actor = session.actor, now = Date.now();
    if (session.plan !== 'hunting' || session.spotRelocation ||
        actor.state.fetchCombats() || actor.isBlocked() || session.currentTargetId || session.activeTrade) return false;
    if (stockScroll(run)) return true;
    if (!run.goal.permissions.marketTrade || run.marketVisit?.reserveScroll) return false;
    if (!run.marketVisit) {
        if (now < run.nextMarketCheck || actor.state.inMotion() || session.pendingPathRequest) return false;
        run.nextMarketCheck = now + RECHECK_MS;
        const visit = choose(run);
        if (!visit) return false;
        run.marketVisit = { ...visit, revision: visit.offer.store?.revision, started: now };
    }
    return visitTrader(run);
}

function visitTrader(run) {
    const { session } = run, actor = session.actor, now = Date.now();
    const visit = run.marketVisit, offer = visit.offer;
    const seller = trader(offer);
    const target = Offers.offerTarget(offer);
    if (seller && seller.fetchIsOnline?.() !== false && !seller.isDead() && now - visit.started < 120000) {
        run.activity = (visit.buying ? 'Buying from ' : 'Selling to ') + target.name;
        const inReach = visit.reserveScroll ? atScrollCounter(actor, seller) :
            Math.hypot(actor.fetchLocX() - seller.fetchLocX(), actor.fetchLocY() - seller.fetchLocY(), actor.fetchLocZ() - seller.fetchLocZ()) <= 140;
        if (inReach) {
            run.marketTrade = Inventory.run(actor.backpack, async () => {
                try { await transact(run, visit); }
                finally {
                    if (!visit.buying && run.goal.lootPolicy === 'bot') require('./Cargo').afterMarketSale(run, visit.objectId);
                }
            })
                .then(() => { run.wish = null; run.nextReview = 0; })
                .catch(error => utils.infoWarn('Autopilot', 'market for %d: %s', run.id, error.message))
                .finally(() => { run.marketTrade = null; });
        } else {
            const plan = visit.reserveScroll && Counter.plan(session, actor, Counter.npcTarget(seller), 'autopilot_market');
            if (Navigation.move(session, actor, plan?.destination || target, 'autopilot_market',
                { targetActor: visit.reserveScroll ? null : seller, arrivalRadius: plan?.arrivalRadius ?? 100 }).status !== 'exhausted') return true;
        }
    }
    if (visit.reserveScroll) {
        if (!run.marketTrade) (run.scrollSellerRetry ||= new Map()).set(offer.sourceId, now + 120000);
        run.nextScrollCheck = run.marketTrade ? now + RECHECK_MS : now;
        Counter.reset(session);
    }
    Navigation.clear(session);
    run.marketVisit = null;
    run.nextMarketCheck = now + RECHECK_MS;
    return !!run.marketTrade;
}

module.exports = { tick, stockScroll };
