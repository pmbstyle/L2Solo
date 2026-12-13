const ServerResponse = invoke('GameServer/Network/Response');
const ItemDisposition = invoke('GameServer/Bot/Economy/ItemDisposition');
const ShotStock = invoke('GameServer/Inventory/ShotStock');
const NpcSellRules = invoke('GameServer/Items/NpcSellRules');
const BotWarehouse = invoke('GameServer/Bot/Economy/BotWarehouseService');
const MarketListingPolicy = invoke('GameServer/Bot/Economy/MarketListingPolicy');
const commitNpcSale = require('../../../Inventory/CommitNpcSale');
const Mutations = require('../../../Inventory/InventoryMutationQueue');
const InventoryLimits = require('../../../Inventory/InventoryLimits');
const MerchantGuard = require('../NpcMerchantGuard');

const MAX_ADENA = 0x7fffffff;

class SellJunkRejected extends Error {}

function isBotSession(session) {
    return Boolean(
        session?.botSession
        || String(session?.accountId || '').startsWith('bot_')
        || (session?.coldLifeState && !session?.accountId)
    );
}

// The player's "sell unequipped junk": everything unequipped the NPC buys,
// except shots and what a pending warehouse visit will store.
function playerSales(session, actor) {
    const items = actor.backpack.fetchItems();
    const protectPendingWarehouseItems = session.plan === 'shopping'
        && session.shoppingWarehouseDone !== true;
    return ItemDisposition.unreservedActorItems(session.coldLifeState, items)
        .filter(item => NpcSellRules.canSell(item)
            && !ShotStock.SHOT_IDS.includes(Number(item.fetchSelfId()))
            && (!protectPendingWarehouseItems || !ItemDisposition.isWarehouseCandidate(item)))
        .map((item) => ({ item, amount: item.fetchAmount() }));
}

// A bot sells what the cold visit would sell to the NPC (one rule for hot and
// cold bots, MarketListingPolicy.npcSaleForActor). Recipes it can learn are
// learned first, as on the cold path.
async function botSales(session, actor) {
    await BotWarehouse.learnActorRecipes(actor, session.coldLifeState, session);
    const selling = MarketListingPolicy.npcSaleCandidatesForActor(session);
    return Array.from(MarketListingPolicy.actorLots(actor.backpack.fetchItems(), selling, NpcSellRules.canSell),
        ([item, amount]) => ({ item, amount }));
}

function canNotifyActor(session, actor) {
    return Boolean(actor && session?.actor === actor && !session?.characterLeaving && !session?.socket?.destroyed);
}

function sellBlockReason(session, actor, { requireMerchant, talk }) {
    if (MerchantGuard.hasBlockedShopState(session, actor)) return 'blocked_state';
    if (requireMerchant
        && !MerchantGuard.isNearbyNpcTalk(session, actor, talk, { requireMerchant: true })
        && !MerchantGuard.hasNearbyMerchant(actor)) {
        return 'no_merchant';
    }
    return null;
}

function notifyBlocked(session, actor, reason, { requireMerchant }) {
    if (!canNotifyActor(session, actor)) return;
    session.dataSendToMe?.(ServerResponse.actionFailed());
    if (requireMerchant) {
        const text = reason === 'no_merchant'
            ? 'You must be near a merchant to sell items.'
            : 'You cannot sell items right now.';
        session.dataSendToMe?.(ServerResponse.speak(actor, { kind: 0, text }));
    }
}

async function sellJunk(session) {
    const actor = session?.actor;
    const backpack = actor?.backpack;
    const talk = session?.activeNpcTalk || null;
    const botAccount = String(session?.accountId || '').startsWith('bot_');
    const requireMerchant = !isBotSession(session);

    const initialBlock = sellBlockReason(session, actor, { requireMerchant, talk });
    if (initialBlock) {
        notifyBlocked(session, actor, initialBlock, { requireMerchant });
        return { count: 0, payout: 0 };
    }

    return Mutations.run(Mutations.target(actor), async () => {
        const preBlock = sellBlockReason(session, actor, { requireMerchant, talk });
        if (preBlock) {
            notifyBlocked(session, actor, preBlock, { requireMerchant });
            return { count: 0, payout: 0 };
        }

        const sales = (botAccount ? await botSales(session, actor) : playerSales(session, actor))
            .filter((sale) => Number.isSafeInteger(Number(sale.amount)) && Number(sale.amount) > 0);

        const postBlock = sellBlockReason(session, actor, { requireMerchant, talk });
        if (postBlock) {
            notifyBlocked(session, actor, postBlock, { requireMerchant });
            return { count: 0, payout: 0 };
        }

        if (sales.length === 0) {
            if (canNotifyActor(session, actor)) {
                session.dataSendToMe?.(ServerResponse.speak(actor, { kind: 0, text: "You have no unequipped items to sell." }));
            }
            return { count: 0, payout: 0 };
        }

        const batch = sales.length > InventoryLimits.MAX_CAPACITY
            ? sales.slice(0, InventoryLimits.MAX_CAPACITY)
            : sales;

        let totalAdenaPayout = 0;
        const soldDetails = [];
        const requested = [];
        const seen = new Set();

        for (const { item, amount: rawAmount } of batch) {
            const amount = Number(rawAmount);
            const objectId = Number(item.fetchId());
            const selfId = Number(item.fetchSelfId());
            const currentAmount = Number(item.fetchAmount());
            const sellPrice = NpcSellRules.npcBuyPrice(item.fetchPrice());

            if (!NpcSellRules.canSell(item) || selfId === 57 || seen.has(objectId)
                || !Number.isSafeInteger(objectId) || objectId < 1
                || !Number.isSafeInteger(amount) || amount < 1 || amount > currentAmount
                || !Number.isSafeInteger(sellPrice) || sellPrice < 0) {
                throw new SellJunkRejected('invalid junk sale item');
            }
            seen.add(objectId);

            const payout = sellPrice * amount;
            if (!Number.isSafeInteger(payout) || payout < 0 || !Number.isSafeInteger(totalAdenaPayout + payout)) {
                throw new SellJunkRejected('npc_sale_payout_overflow');
            }

            totalAdenaPayout += payout;
            soldDetails.push(`${amount}x ${item.fetchName()} (+${payout} Adena)`);
            requested.push({
                objectId,
                selfId,
                amount,
                price: sellPrice,
                expectedAmount: currentAmount,
                item
            });
        }

        const currentAdena = backpack.fetchItems()
            .filter((entry) => Number(entry.fetchSelfId()) === 57)
            .reduce((sum, entry) => sum + Number(entry.fetchAmount() || 0), 0);
        if (!Number.isSafeInteger(currentAdena + totalAdenaPayout) || currentAdena + totalAdenaPayout > MAX_ADENA) {
            throw new SellJunkRejected('npc_sale_adena_overflow');
        }

        const validate = () => {
            if (sellBlockReason(session, actor, { requireMerchant, talk })) {
                throw new SellJunkRejected('sell-junk session state changed');
            }
            for (const line of requested) {
                if (!backpack.fetchItems().includes(line.item)
                    || !NpcSellRules.canSell(line.item)
                    || Number(line.item.fetchAmount()) !== line.expectedAmount) {
                    throw new SellJunkRejected('sell-junk item changed');
                }
            }
        };

        await commitNpcSale(actor, requested, validate);

        if (canNotifyActor(session, actor)) {
            session.dataSendToMe?.(ServerResponse.itemsList(backpack.fetchItems()));
            session.dataSendToMe?.(ServerResponse.userInfo(actor));
            session.dataSendToMe?.(ServerResponse.speak(actor, { kind: 0, text: `Sold: ${soldDetails.join(', ')}` }));
            session.dataSendToMe?.(ServerResponse.speak(actor, { kind: 0, text: `Successfully sold ${requested.length} items. Gained +${totalAdenaPayout} Adena!` }));
        }

        return { count: requested.reduce((sum, line) => sum + line.amount, 0), payout: totalAdenaPayout };
    });
}

// The NPC dialog does not await its handlers: a failure is logged here. A
// bot's town visit awaits `sell` itself: { count, payout } or a rejection.
module.exports = function(session) {
    const actor = session?.actor;
    return sellJunk(session).catch((error) => {
        if (error instanceof SellJunkRejected) {
            if (canNotifyActor(session, actor)) {
                session.dataSendToMe?.(ServerResponse.actionFailed());
            }
            return;
        }
        if (canNotifyActor(session, actor)) {
            session.dataSendToMe?.(ServerResponse.actionFailed());
        }
        utils.infoWarn('SellJunk', 'junk sale failed for %s: %s', actor?.fetchName?.() || 'unknown', error?.message || String(error));
    });
};
module.exports.sell = sellJunk;
