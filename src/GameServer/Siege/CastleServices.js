const { distance, position, contains, side, territoryCastleId } = require('./Rules');
const ClanRules = require('../Clan/ClanRules');
const ItemTemplates = require('../Item/ItemTemplateIndex');
const InventoryLimits = require('../Inventory/InventoryLimits');
const InventoryQueue = require('../Inventory/InventoryMutationQueue');
const NpcIndex = require('../World/NpcObjectIndex');
const MercTickets = require('../Items/C4MercTickets');
const GroundItems = require('../World/GroundItems');
const { MAX_ADENA, taxQuote, distributeTax } = require('./CastleFinance');

const CROWN = 6841;
const DAY = 86400000;
const functions = {
    hp: { 80: 1000, 120: 1500, 180: 2250, 240: 3270, 300: 5166 },
    mp: { 5: 2000, 15: 6500, 30: 13750, 40: 20000 },
    exp: { 15: 9000, 25: 15000, 35: 21000, 50: 30000 },
    teleport: { 1: 7000, 2: 14000 },
    support: { 1: 7000, 2: 21000, 3: 37000, 4: 52000 }
};
const functionPeriod = kind => kind === 'teleport' ? 7 * DAY : DAY;

const response = () => invoke('GameServer/Network/Response');
const template = id => ItemTemplates.find(invoke('GameServer/DataCache').items, id);
const clanId = actor => Number(actor?.fetchClanId?.() || 0);

function isOwner(siege, actor) {
    return Boolean(siege?.state.owner) && siege.state.owner === clanId(actor);
}

function isLord(siege, actor) {
    return isOwner(siege, actor) && Number(invoke('GameServer/Clan/ClanService').findById(siege.state.owner)?.leaderId) === actor.fetchId();
}

function canManage(siege, actor, privilege = ClanRules.CP_CS_OTHER_RIGHTS) {
    return isOwner(siege, actor) && (privilege !== ClanRules.CP_CS_DISMISS || !siege.active())
        && (isLord(siege, actor) || ClanRules.hasPrivilege(actor, privilege));
}

function canUse(siege, actor, role) {
    if (!siege || !actor || actor.isDead?.() || actor.state?.fetchDead?.()
        || actor.fetchIsOnline?.() === false && actor.session?.characterLeaving) return false;
    if (role === 'mass' || role === 'teleporter') return siege.active()
        ? side(siege.state, clanId(actor)) === 'defender' && siege.admitsCharacter(actor)
        : isOwner(siege, actor);
    if (!isOwner(siege, actor) || siege.active() && !siege.admitsCharacter(actor)) return false;
    return !['mercenary', 'wyvern'].includes(role) || isLord(siege, actor);
}

function near(actor, npc) {
    return actor && npc && !npc.siegeRemoved && !npc.isDead?.() && distance(position(actor), position(npc)) <= 250;
}

function teleport(session, destination) {
    invoke(path.actor).teleportTo(session, session.actor, destination, { immediate: true, followCompanions: false });
}

// Castle teleporter routes belong to the live NPC and are checked again on arrival.
function useTeleporter(siege, session, npc, routeId) {
    if (!siege.objects.has(npc) || npc.siegeKey !== 'teleporter' || !near(session.actor, npc)
        || !canUse(siege, session.actor, 'teleporter')) return false;
    const route = npc.castleRoutes?.find(row => row[0] === routeId && !row[5]);
    if (!route || require('./Barriers').blocks(session.actor.fetchLocX(), session.actor.fetchLocY(), session.actor.fetchLocZ(),
        npc.fetchLocX(), npc.fetchLocY(), npc.fetchLocZ())) return false;
    const [, , locX, locY, locZ] = route;
    teleport(session, { locX, locY, locZ, head: 0 });
    return true;
}

function inMassZone(siege, coords) {
    return contains(coords, siege.definition.residence.mass.bounds);
}

function massDelay(siege) {
    const EconomyNative = require('../EconomyNative');
    const allTowersDead = siege.active()
        && siege.definition.lifeTowers.every(tower => siege.state.battle.towers[tower.id] === 0);
    return EconomyNative.siegeMassTeleporterDelayMs(allTowersDead);
}

function requestMass(siege, actor) {
    if (!canUse(siege, actor, 'mass') || !inMassZone(siege, position(actor))) throw Error('Step onto the teleport platform first.');
    siege.massAt ||= siege.clock() + massDelay(siege);
}

function tick(siege, now) {
    if (siege.massAt && now >= siege.massAt) {
        siege.massAt = 0;
        const [x1, y1, x2, y2, locZ] = siege.definition.residence.mass.arrival;
        for (const session of siege.world.user?.sessions || []) {
            const actor = session.actor;
            if (!actor?.fetchIsOnline?.() || !canUse(siege, actor, 'mass') || !inMassZone(siege, position(actor))) continue;
            const locX = Math.floor(Math.min(x1, x2) + Math.random() * (Math.abs(x2 - x1) + 1));
            const locY = Math.floor(Math.min(y1, y2) + Math.random() * (Math.abs(y2 - y1) + 1));
            teleport(session, { locX, locY, locZ, head: actor.fetchHead?.() || 0 });
        }
    }

    const residence = siege.state.residence;
    if (!residence) return;
    const expired = Object.entries(residence.functions || {}).filter(([, value]) => value.until <= now);
    if (!expired.length) return;
    const next = structuredClone(siege.state);
    siege.store.renewCastleFunctions(siege.definition.id, next, now, spend => {
        for (const [kind, value] of expired) {
            const fee = functions[kind][value.level];
            const period = functionPeriod(kind);
            const periods = Math.floor((now - value.until) / period) + 1;
            if (!spend(fee * periods)) delete next.residence.functions[kind];
            else next.residence.functions[kind].until += period * periods;
        }
    });
    siege.state = next;
}

function functionLevel(siege, kind) {
    const value = siege?.state.residence?.functions?.[kind];
    return value?.until > siege.clock() ? value.level : 0;
}

function isRegalia(id) {
    return Number(id) >= 6834 && Number(id) <= CROWN;
}

function canWearRegalia(actor, itemId) {
    const runtime = require('./Runtime');
    const siege = runtime.battlefield(runtime.castleFor(clanId(actor)));
    return itemId === CROWN ? isLord(siege, actor) : siege?.definition.residence.goods.some(([id]) => id === itemId);
}

function revalidateRegalia(session, { publish = true } = {}) {
    const actor = session?.actor;
    if (!actor?.backpack) return;
    const slots = new Set(actor.backpack.fetchItems()
        .filter(item => item.fetchEquipped() && isRegalia(item.fetchSelfId()) && !canWearRegalia(actor, item.fetchSelfId()))
        .map(item => item.fetchSlot()));
    if (!slots.size) return;

    for (const slot of slots) actor.backpack.unequipGear(session, slot, { allowDead: true, quiet: !publish, syncToggles: publish });
    if (publish) {
        const packets = response();
        session.dataSendToMe?.(packets.itemsList(actor.backpack.fetchItems()));
        session.dataSendToMe?.(packets.userInfo(actor));
        session.dataSendToOthers?.(packets.charInfo(actor), actor);
    }
}

function recovery(actor, kind) {
    const runtime = require('./Runtime');
    const siege = runtime.battlefield(runtime.castleFor(clanId(actor)));
    if (!siege || kind !== 'exp' && !contains(position(actor), siege.definition.castleGrounds)) return 0;
    return functionLevel(siege, kind);
}

function assertPermission(ok) {
    if (!ok) throw Error('You do not have permission for this castle service.');
}

function bounded(value, max = MAX_ADENA) {
    const n = Number(value);
    if (!Number.isSafeInteger(n) || n < 0 || n > max) throw Error('Enter a valid whole amount.');
    return n;
}

function transactionBusy(session, actor) {
    return !actor || session.activeTrade || session.botTrade || actor.fetchPrivateStoreType?.()
        || session.activeEnchantItem || session.persistenceMode === 'ephemeral';
}

function exchange(session, siege, validate, build) {
    const actor = session.actor;
    if (session.castleServicePending || transactionBusy(session, actor)) throw Error('Finish your other transaction first.');
    session.castleServicePending = true;
    const prepare = () => {
        if (require('./Runtime').battlefield(siege.definition.id) !== siege) throw Error('This castle service is no longer active.');
        siege.tick();
        if (session.actor !== actor || session.characterLeaving) throw Error('Your castle interaction has ended.');
        if (transactionBusy(session, actor)) throw Error('Finish your other transaction first.');
        validate();
        const state = structuredClone(siege.state);
        const residence = state.residence ??= {};
        const plan = build(residence, state) || {};
        const take = plan.take || [];
        const give = (plan.give || []).map(([selfId, amount]) => {
            const row = template(selfId);
            if (!row) throw Error('This castle item is unavailable.');
            return { selfId, name: row.template.name, amount, slot: row.etc.slot || 0, stackable: row.etc.stackable === true };
        });
        const backpack = actor.backpack;
        const mass = rows => rows.reduce((sum, [id, count]) => {
            const unit = Math.max(0, Number(template(id)?.template.mass || 0));
            const next = sum + unit * count;
            return Number.isSafeInteger(next) ? next : Infinity;
        }, 0);
        const addedMass = give.length ? mass(plan.give) : 0;
        const overweight = addedMass > 0 && backpack.fetchTotalLoad() + addedMass - mass(take) > actor.fetchMaxLoad();
        return {
            take, give, overweight, state: plan.save ? state : null, capacity: InventoryLimits.forActor(actor),
            otherCastles: (plan.otherCastles || []).map(([castle, state]) => [castle.definition.id, state]),
            taxIncome: plan.taxIncome || [], taxAt: siege.clock(),
            usable(row) {
                const item = backpack.fetchItemRaw(row.id);
                return item && item.fetchSelfId() === row.selfId && item.fetchAmount() === row.amount
                    && !item.fetchEquipped() && !item.fetchPetLocked?.();
            },
            publish({ changed, inserted }) {
                if (plan.save) siege.state = state;
                for (const [castle, next] of plan.otherCastles || []) castle.state = next;
                const removed = [];
                for (const row of changed) {
                    if (row.amount) backpack.updateAmount(row.id, row.amount);
                    else removed.push(row);
                }
                if (removed.length) {
                    const removedIds = new Set(removed.map(row => row.id));
                    backpack.items = backpack.items.filter(item => !removedIds.has(item.fetchId()));
                    invoke('GameServer/Item/Item').bindInventory(backpack);
                    backpack.inventoryRevision = Number(backpack.inventoryRevision || 0) + 1;
                    for (const row of removed) backpack.onInventoryChange?.(row.selfId);
                }
                for (const row of inserted) backpack.insertItem(row.id, row.selfId, row);
                if (session.actor !== actor) return;
                if (changed.length || inserted.length) {
                    session.dataSendToMe(response().itemsList(backpack.fetchItems()));
                    session.dataSendToMe(response().userInfo(actor));
                }
                plan.after?.();
            }
        };
    };
    return InventoryQueue.run(InventoryQueue.target(actor), () => {
        if (session.actor !== actor || session.characterLeaving) throw Error('Your castle interaction has ended.');
        if (transactionBusy(session, actor)) throw Error('Finish your other transaction first.');
        return siege.store.castleServiceTransaction(siege.definition.id, actor.fetchId(), prepare);
    }).finally(() => { session.castleServicePending = false; });
}

function treasury(data, adjustment) {
    const balance = (data.treasury || 0) + adjustment;
    if (balance < 0) throw Error('The castle treasury does not have enough Adena.');
    if (balance > MAX_ADENA) throw Error('The castle treasury is full.');
    data.treasury = balance;
}

function shopTaxes(session, entries = []) {
    const npc = NpcIndex.find(invoke('GameServer/World/World'), session.activeNpcTalk?.objectId);
    if (!npc) return null;
    const siege = require('./Runtime').battlefield(territoryCastleId(position(npc)));
    if (!siege?.state.owner || !siege.state.residence?.tax) return null;
    return { siege, npc, talk: session.activeNpcTalk, owner: siege.state.owner, rate: taxQuote(siege, 100),
        basePrices: new Map(entries.map(row => [row.selfId, row.price])) };
}

function purchaseTaxedShop(session, context, lines) {
    const quote = context.castleTax;
    if (!Array.isArray(lines) || !lines.length || lines.length > 100) throw Error('Invalid shop order.');
    const validate = () => {
        const { siege, npc, talk, owner, rate } = quote;
        if (session.activeNpcShop !== context || session.activeNpcTalk !== talk || !near(session.actor, npc)
            || session.actor.isDead() || siege.state.owner !== owner || taxQuote(siege, 100) !== rate)
            throw Error('The shop quote has changed. Reopen the buy list.');
    };
    return exchange(session, quote.siege, validate, residence => {
        const counts = new Map();
        let subtotal = 0;
        for (const { selfId, amount } of lines) {
            if (!context.itemIds.has(selfId) || selfId === 57) throw Error('Unknown shop item.');
            const count = bounded(amount, 5000);
            if (!count) throw Error('Enter a positive quantity.');
            counts.set(selfId, bounded((counts.get(selfId) || 0) + count, 5000));
            subtotal = bounded(subtotal + quote.basePrices.get(selfId) * count);
        }
        const tax = taxQuote(quote.siege, subtotal);
        const charge = bounded(subtotal + tax);
        const { income, otherCastles } = distributeTax(quote.siege, residence, tax);
        return { take: charge ? [[57, charge]] : [], give: [...counts], save: true, otherCastles, taxIncome: income };
    });
}

function setTax(data, value) {
    data.tax = bounded(value, require('../Events/SevenSigns').taxLimit());
}

function setFunction(siege, data, kind, value) {
    const level = bounded(value, 300);
    if (!Object.hasOwn(functions, kind) || level && !functions[kind][level]) throw Error('Unknown castle service level.');
    data.functions ??= {};
    if (!level) delete data.functions[kind];
    else data.functions[kind] = { level, until: siege.clock() + functionPeriod(kind) };
    return { take: level ? [[57, functions[kind][level]]] : [], save: true };
}

function placeMercenary(session, item) {
    const runtime = require('./Runtime');
    const actor = session.actor;
    const siege = runtime.battlefield(runtime.castleFor(clanId(actor)));
    const itemId = item.fetchSelfId();
    const ticket = MercTickets.resolve(itemId);
    assertPermission(isLord(siege, actor));
    if (ticket?.castleId !== siege.definition.id) throw Error('This mercenary ticket belongs to a different castle.');
    const coords = position(actor);
    const validate = () => {
        if (siege.active()) throw Error('Mercenaries cannot be posted during a siege.');
        assertPermission(canUse(siege, actor, 'mercenary'));
        if (!contains(coords, siege.definition.residence.mercenaryZone)) throw Error('Post the mercenary within your castle siege grounds.');
        if (distance(coords, position(actor)) > 60) throw Error('Stay at the position where you want to post the mercenary.');
    };
    validate();
    return exchange(session, siege, validate, data => {
        const placed = data.mercenaries ??= [];
        if (placed.length >= ticket.castleLimit || placed.filter(guard => guard.npcId === ticket.npcId).length >= ticket.typeLimit)
            throw Error('You have reached the limit for posting this mercenary.');
        if (placed.some(guard => distance(coords, guard) < ticket.minDistance))
            throw Error('This position is too close to another mercenary.');
        const guard = { ...coords, npcId: ticket.npcId };
        placed.push(guard);
        return { take: [[itemId, 1, item.fetchId()]], save: true, after() {
            spawnMercenaryTicket(siege, guard);
            siege.previewMercenary(guard);
            serviceMessage(session, 'Mercenary posted here for the next siege.');
        } };
    });
}

function serviceMessage(session, text) {
    session.dataSendToMe(response().speak(session.actor, { kind: 0, text }));
}

function guardPositionKey({ locX, locY, locZ }) {
    return `${locX}:${locY}:${locZ}`;
}

function spawnMercenaryTicket(siege, guard) {
    const itemId = MercTickets.itemIdForGuard(siege.definition.id, guard.npcId);
    if (!itemId) return;
    const key = guardPositionKey(guard);
    siege.world.spawnItem(null, itemId, 1, guard, item => {
        item.castleMercenary = { siege, key };
        siege.mercenaryTickets.set(key, item);
    });
}

function removeMercenaryTicket(siege, key) {
    const item = siege.mercenaryTickets.get(key);
    if (!item) return;
    siege.mercenaryTickets.delete(key);
    const index = siege.world.items.spawns.indexOf(item);
    if (index === -1) return;
    GroundItems.take(siege.world.items, index);
    require('../World/GroundItemVisibility').deleteKnownItem(siege.world, item.fetchId());
}

function clearMercenaryTickets(siege) {
    for (const key of siege.mercenaryTickets.keys()) removeMercenaryTicket(siege, key);
}

async function recoverMercenary(session, item) {
    const { siege, key } = item.castleMercenary;
    const actor = session.actor;
    const companions = () => invoke('GameServer/Bot/AI/PartyCompanionService').membersForLeader(session);
    const validate = () => {
        assertPermission(canUse(siege, actor, 'mercenary') && siege.mercenaryTickets.get(key) === item
            && distance(position(actor), position(item)) <= 90);
        if (session.partyCompanion || companions().length) throw Error('Leave your party before picking up a mercenary ticket.');
    };
    try {
        validate();
        await exchange(session, siege, validate, data => {
            const index = data.mercenaries.findIndex(guard => guardPositionKey(guard) === key);
            assertPermission(index >= 0);
            data.mercenaries.splice(index, 1);
            return { give: [[item.fetchSelfId(), 1]], save: true, after() {
                removeMercenaryTicket(siege, key);
                serviceMessage(session, 'Mercenary posting ticket recovered.');
            } };
        });
    } catch (error) {
        if (session.actor === actor && !session.characterLeaving) serviceMessage(session, error.message);
    }
}

function banish(siege) {
    siege.evictInside(actor => isOwner(siege, actor));
}

module.exports = { CROWN, functions, template, isOwner, isLord, canUse, canManage, near, exchange, taxQuote,
    isRegalia, canWearRegalia, revalidateRegalia,
    treasury, shopTaxes, purchaseTaxedShop, setTax, setFunction, functionLevel, recovery, bounded, assertPermission, teleport, useTeleporter,
    requestMass, massDelay, tick, placeMercenary, spawnMercenaryTicket, clearMercenaryTickets, recoverMercenary, banish };
