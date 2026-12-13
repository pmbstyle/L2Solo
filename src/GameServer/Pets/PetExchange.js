const ItemTemplateIndex = require('../Item/ItemTemplateIndex');
const InventoryLimits = require('../Inventory/InventoryLimits');
const InventoryMutationQueue = require('../Inventory/InventoryMutationQueue');
const { randomBytes } = require('crypto');
const { managers, tickets } = require('./PetExchangeData');
const NpcIndex = require('../World/NpcObjectIndex');
const World = invoke('GameServer/World/World');
const Database = invoke('Database');
const DataCache = invoke('GameServer/DataCache');
const Item = invoke('GameServer/Item/Item');
const Response = invoke('GameServer/Network/Response');

function templateMass(template) {
    return Number(template?.template?.mass ?? template?.mass ?? 0) || 0;
}

function currentLoad(backpack) {
    if (typeof backpack?.fetchTotalLoad === 'function') return Number(backpack.fetchTotalLoad()) || 0;
    return (backpack?.fetchItems?.() || []).reduce((sum, entry) => sum + Number(entry.fetchMass?.() || 0) * Number(entry.fetchAmount?.() || 0), 0);
}

function manager(session) {
    const actor = session?.actor;
    const talk = session?.activeNpcTalk;
    const npc = NpcIndex.find(World, talk?.objectId);
    if (!actor || !npc || session.characterLeaving || !managers.has(npc.fetchSelfId()) || npc.fetchSelfId() !== talk?.selfId
        || npc.isDead?.() || actor.isDead?.() || actor.fetchIsOnline?.() === false
        || actor.state?.fetchCombats?.() || actor.state?.fetchHits?.() || actor.state?.fetchCasts?.()
        || session.activeTrade || session.trade || session.botTrade || session.activeEnchantItem
        || actor.fetchPrivateStoreType?.() || session.persistenceMode === 'ephemeral'
        || Math.hypot(actor.fetchLocX() - npc.fetchLocX(), actor.fetchLocY() - npc.fetchLocY()) > 200
        || Math.abs(actor.fetchLocZ() - npc.fetchLocZ()) > 200) throw new Error('Speak to a nearby Pet Manager to exchange your ticket.');
    return npc;
}
function menu(session, message = '') {
    const npc = manager(session);
    const token = randomBytes(16).toString('hex');
    session.activePetExchange = { token, objectId: npc.fetchId() };
    const links = Object.entries(tickets).map(([id, entry]) =>
        `<a action="bypass -h pet-exchange exchange ${token} ${id}">Exchange one ticket for ${entry.name}</a><br>`).join('');
    session.dataSendToMe(Response.npcHtml(npc.fetchId(), `<html><body>Pet Manager:<br>${message}<br>One matching ticket is required for each pet.<br>${links}<br>Use the received item to summon your pet. Feed baby pets with Baby Spice.</body></html>`));
    session.dataSendToMe(Response.actionFailed());
}
async function exchange(session, token, ticketId) {
    const actor = session?.actor;
    if (!actor || session.characterLeaving) throw new Error('Open the ticket exchange menu again.');
    const entry = tickets[ticketId];
    if (!entry) throw new Error('Unknown pet ticket.');
    const collarTpl = ItemTemplateIndex.find(DataCache.items, entry.itemId);
    if (!collarTpl) throw new Error('Pet item is unavailable.');
    return InventoryMutationQueue.run(InventoryMutationQueue.target(actor), async () => {
        if (session.actor !== actor || session.characterLeaving) throw new Error('Pet Manager interaction changed.');
        const npc = manager(session);
        const context = session.activePetExchange;
        if (session.petExchangePending || !context || context.token !== token || context.objectId !== npc.fetchId()) {
            throw new Error('Open the ticket exchange menu again.');
        }
        const ticket = actor.backpack.fetchItems()
            .find((item) => Number(item.fetchSelfId()) === Number(ticketId) && !item.fetchEquipped?.() && !item.fetchPetLocked?.() && Number(item.fetchAmount()) >= 1);
        if (!ticket) throw new Error('You do not have the matching Pet Exchange Ticket.');
        const checkTicketAndLimits = () => {
            const currentNpc = manager(session);
            if (session.actor !== actor || currentNpc.fetchId() !== npc.fetchId()) throw new Error('Pet Manager interaction changed.');
            const currentTicket = actor.backpack.fetchItemRaw(ticket.fetchId());
            if (currentTicket !== ticket || currentTicket.fetchEquipped?.() || currentTicket.fetchPetLocked?.() || currentTicket.fetchAmount() < 1) {
                throw new Error('You do not have the matching Pet Exchange Ticket.');
            }
            const items = actor.backpack.fetchItems();
            if (currentTicket.fetchAmount() > 1 && items.length >= InventoryLimits.forActor(actor)) {
                throw new Error('Inventory is full');
            }
            const maxLoad = actor.fetchMaxLoad?.();
            if (typeof maxLoad === 'number' && Number.isFinite(maxLoad) && maxLoad > 0) {
                const deltaMass = templateMass(collarTpl) - Number(currentTicket.fetchMass?.() || 0);
                if (deltaMass > 0 && currentLoad(actor.backpack) + deltaMass > maxLoad) {
                    throw new Error('Weight limit exceeded');
                }
            }
        };
        checkTicketAndLimits();
        session.activePetExchange = null;
        session.petExchangePending = true;
        try {
            const result = await Database.exchangePetTicket(actor.fetchId(), ticket.fetchId(), { validate: checkTicketAndLimits });
            if (result.remaining) ticket.setAmount(result.remaining);
            else actor.backpack.items = actor.backpack.items.filter(item => item.fetchId() !== ticket.fetchId());
            actor.backpack.insertItem(result.id, result.selfId, { amount: 1 });
            Item.bindInventory(actor.backpack);
            actor.backpack.inventoryRevision = Number(actor.backpack.inventoryRevision || 0) + 1;
            if (session.actor === actor && !session.characterLeaving) {
                actor.statusUpdateVitals?.(actor);
                session.dataSendToMe(Response.itemsList(actor.backpack.fetchItems()));
                session.dataSendToMe(Response.consoleText(54, [{ kind: 3, value: result.selfId }]));
            }
            return result;
        } finally {
            session.petExchangePending = false;
        }
    });
}
module.exports = { menu, exchange, managers };
