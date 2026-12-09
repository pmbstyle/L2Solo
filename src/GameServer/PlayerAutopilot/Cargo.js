const Database = invoke('Database');
const Disposition = require('../Bot/Economy/ItemDisposition');
const Arrows = require('../Inventory/ArrowStock');
const Limits = require('../Inventory/InventoryLimits');
const Sale = require('../Items/NpcSellRules');
const commitNpcSale = require('../Inventory/CommitNpcSale');
const { canDeposit } = require('../Warehouse/WarehouseItemRules');

function destination(item, goal) {
    const selfId = item.fetchSelfId();
    if (selfId === 57 || !canDeposit(item)) return null;
    const row = { selfId, kind: item.fetchKind(), name: item.fetchName() };
    // Autonomous world bots receive their skills for free. A player's books,
    // recipes, equipment upgrades and crafting inputs are worth keeping.
    if (selfId !== goal.itemId && !item.fetchEnchantLevel() && !item.fetchPetData()
        && Sale.canSell(item) && item.fetchPrice() <= Disposition.NPC_LIQUIDATION_MAX_UNIT_PRICE
        && (Arrows.isArrow(row) || Disposition.isStarterEquipment(row)
            || (['Other.Potion', 'Other.Scroll'].includes(row.kind) && Disposition.isSpareConsumable(row))))
        return 'merchant';
    return 'warehouse';
}

// Object IDs distinguish equipment copies. For a merged stack, keep the
// pre-pickup balance even if some of the newly gathered units are consumed.
function record(run, awards) {
    for (const { id, amount } of awards) {
        const item = run.session.actor.backpack.fetchItems().find(item => item.fetchId() === id);
        if (!item || item.fetchSelfId() === 57 || !canDeposit(item)) continue;
        const held = run.cargo.get(id);
        const before = item.fetchAmount() - amount;
        const oldLoot = held ? Math.max(0, Math.min(held.amount, before - held.keep)) : 0;
        run.cargo.set(id, { keep: before - oldLoot, amount: oldLoot + amount });
    }
}

function botTownLots(session, items, requiredTrip = false) {
    const policy = require('../Bot/Economy/MarketListingPolicy');
    const state = require('../Bot/Economy/EconomyContext').stateForActor(session.actor, session);
    state.inventory = invoke('GameServer/Bot/Population/BotLifeState').inventorySummaryFromItems(items);
    const decision = policy.evaluate(state, { unlimited: true, allowPreTradeCleanup: true });
    const storage = [...decision.warehouse];
    const marks = require('../Bot/Population/SurvivalFloor').bagMarks(session.actor);
    // Free market stock can wait in the warehouse if the bag fills. Keep
    // goods in hand for an agreed buyer when market trading is allowed.
    if (requiredTrip || marks.weight || marks.full) {
        const waiting = session.autopilotPermissions?.marketTrade ? decision.listings
            : decision.listings.concat(decision.answers.map(answer => answer.item));
        storage.push(...waiting.filter(lot => Disposition.isWarehouseCandidate({ ...lot, amount: lot.count })));
    }
    return { merchant: policy.actorLots(items, decision.npc, Sale.canSell),
        warehouse: policy.actorLots(items, storage, canDeposit) };
}

function includeStartingSurplus(run) {
    const actor = run.session.actor, items = actor.backpack.fetchItems();
    if (items.length < Limits.forActor(actor)) return;
    const lots = botTownLots(run.session, items);
    for (const item of items) {
        const selected = (lots.merchant.get(item) || 0) + (lots.warehouse.get(item) || 0);
        if (!selected || item.fetchSelfId() === 57 || !canDeposit(item)) continue;
        // Only this part of an existing stack is eligible. Recheck the bot rules at the counter.
        const id = item.fetchId(), total = item.fetchAmount();
        const keep = Math.min(run.cargo.get(id)?.keep ?? total, Math.max(0, total - selected));
        run.cargo.set(id, { keep, amount: total - keep });
    }
}

function townLoads(run) {
    const result = { merchant: [], warehouse: [] };
    const items = run.session.actor.backpack.fetchItems();
    const ids = new Set(items.map(item => item.fetchId()));
    for (const id of run.cargo.keys()) if (!ids.has(id)) run.cargo.delete(id);
    if (!run.cargo.size) return result;
    const lots = run.goal.lootPolicy === 'bot' ? botTownLots(run.session, items, run.trip?.required) : null;
    for (const item of items) {
        const id = item.fetchId(), held = run.cargo.get(id);
        if (!held) continue;
        let remaining = Math.min(held.amount, item.fetchAmount() - held.keep);
        const fixed = lots ? null : destination(item, run.goal);
        for (const role of ['merchant', 'warehouse']) {
            if (!lots && role !== fixed) continue;
            const amount = lots ? Math.min(remaining, lots[role].get(item) || 0) : remaining;
            if (amount <= 0) continue;
            result[role].push({ item, id, selfId: item.fetchSelfId(), amount, stackable: item.fetchStackable() === true });
            remaining -= amount;
        }
    }
    return result;
}

async function deposit(run, deposits, validate) {
    const backpack = run.session.actor.backpack;
    const results = await Database.transferPlayerWarehouseBatch(run.id, run.account, deposits, 'deposit', validate);
    for (const result of results) {
        const item = backpack.fetchItems().find(item => item.fetchId() === result.sourceItemId);
        if (!result.inventoryAmount) backpack.items = backpack.items.filter(candidate => candidate !== item);
        else backpack.updateAmount(result.sourceItemId, result.inventoryAmount);
        backpack.onInventoryChange?.(item.fetchSelfId());
    }
    invoke('GameServer/Item/Item').bindInventory(backpack);
    backpack.inventoryRevision = Number(backpack.inventoryRevision || 0) + 1;
}

function hasRoomForPayout(actor, selected) {
    const bag = actor.backpack.fetchItems();
    return bag.length < Limits.forActor(actor) || bag.some(item => item.fetchSelfId() === 57)
        || selected.some(line => line.amount === line.item.fetchAmount());
}

async function unload(run, role, validate, storeSaleLots = false) {
    const loads = townLoads(run);
    const selected = storeSaleLots && role === 'warehouse' ? loads.merchant : loads[role];
    if (!selected.length) return;
    if (role === 'merchant') {
        const actor = run.session.actor;
        if (!hasRoomForPayout(actor, selected)) return 'No room for the Adena payout.';
        const sale = selected.map(({ id, selfId, item, amount }) => ({ objectId: id, selfId, item, amount,
            expectedAmount: item.fetchAmount(), price: Sale.npcBuyPrice(item.fetchPrice()) }));
        await commitNpcSale(actor, sale, () => {
            validate();
            if (sale.some(line => !Sale.canSell(line.item) || line.item.fetchAmount() !== line.expectedAmount))
                throw Error('Sale items changed');
        });
        for (const line of selected) release(run, line);
        return;
    }
    // A full warehouse can still accept another stack of a resource it has.
    // Settle each accepted line before trying the next one.
    let full = false;
    for (const line of selected) {
        try {
            await deposit(run, [line], () => {
                validate();
                if (!canDeposit(line.item)) throw Error('Warehouse item changed');
            });
            release(run, line);
        } catch (error) {
            if (error.message !== 'personal warehouse is full') throw error;
            full = true;
        }
    }
    if (full) return 'Warehouse full.';
}

function release(run, line) {
    const held = run.cargo.get(line.id);
    held.amount -= line.amount;
    if (held.amount <= 0 || line.item.fetchAmount() <= held.keep) run.cargo.delete(line.id);
}

function afterMarketSale(run, id) {
    const held = run.cargo?.get(id);
    if (!held) return;
    const item = run.session.actor.backpack.fetchItems().find(item => item.fetchId() === id);
    held.amount = Math.min(held.amount, Math.max(0, (item?.fetchAmount() || 0) - held.keep));
    if (!held.amount) run.cargo.delete(id);
}

module.exports = { record, includeStartingSurplus, townLoads, deposit, unload, afterMarketSale, hasRoomForPayout };
