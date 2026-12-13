const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const Database = invoke('Database');
const DataCache = invoke('GameServer/DataCache');
const ItemDisposition = invoke('GameServer/Bot/Economy/ItemDisposition');
const ColdSafeEnchantService = invoke('GameServer/Bot/Economy/ColdSafeEnchantService');
const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const CrafterStock = require('./CrafterStock');
const { GRADED_SHOTS } = require('./ProductionPolicy');
const Floor = require('../Population/SurvivalFloor');
const ShotStock = require('../../Inventory/ShotStock');
const { carryRoom } = require('./TownShotLoad');
const depositQueues = new Map();
const craftStageChecks = new Map();
const CRAFT_STAGE_CACHE_MS = 30000;
const CRAFT_STAGE_CACHE_LIMIT = 1024;
const { MAX_GEAR_COPIES_PER_TYPE } = require('./WarehouseRules');
const Situations = require('../Situations');
const Mutations = require('../../Inventory/InventoryMutationQueue');

function serializeDeposit(characterId, work) {
    const key = Number(characterId);
    const previous = depositQueues.get(key) || Promise.resolve();
    const next = previous.catch(() => {}).then(work);
    depositQueues.set(key, next);
    return next.finally(() => {
        if (depositQueues.get(key) === next) depositQueues.delete(key);
    });
}

function itemData(item) {
    return {
        id: Number(item.fetchId?.() || item.id),
        selfId: Number(item.fetchSelfId?.() || item.selfId),
        name: item.fetchName?.() || item.name || '',
        amount: Number(item.fetchAmount?.() || item.amount || 0),
        equipped: !!(item.fetchEquipped?.() || item.equipped),
        rank: item.fetchRank?.() || item.rank || 'none',
        kind: item.fetchKind?.() || item.kind || '',
        enchant: Number(item.fetchEnchantLevel?.() ?? item.enchant ?? 0) || 0,
        stackable: !!(item.fetchStackable?.() || item.stackable),
        petData: item.fetchPetData?.() || item.petData
    };
}

function itemKind(item) {
    return String(item?.kind || templateFor(item?.selfId)?.template?.kind || '');
}

function isGear(item) {
    const kind = itemKind(item);
    return kind.startsWith('Weapon.') || kind.startsWith('Armor.');
}

function retentionAmount(item, storedAmount = 0) {
    const amount = Math.max(0, Number(item?.amount || 0));
    if (!isGear(item)) return amount;
    return Math.min(amount, Math.max(0, MAX_GEAR_COPIES_PER_TYPE - Number(storedAmount || 0)));
}

function storedAmounts(items = []) {
    return (items || []).reduce((amounts, item) => {
        const selfId = Number(item?.selfId || 0);
        if (selfId > 0) amounts.set(selfId, Number(amounts.get(selfId) || 0) + Number(item?.amount || 0));
        return amounts;
    }, new Map());
}

function overflowCandidate(item, count) {
    const amount = Math.max(0, Number(count || 0));
    if (!isGear(item) || amount <= 0) return null;
    return {
        selfId: Number(item.selfId),
        name: item.name || templateFor(item.selfId)?.template?.name || `Item ${item.selfId}`,
        count: amount
    };
}

async function learnActorRecipes(actor, state = null, session = null, { recipeIds = null } = {}) {
    const backpack = actor?.backpack;
    if (!session || !backpack?.fetchItems || !backpack.deleteItem || !backpack.registerRecipe || !backpack.hasRecipe) return [];
    const craftLevel = Number(backpack.fetchDwarvenCraftLevel?.(actor) || 0);
    if (craftLevel <= 0) return [];
    const accepted = LifeState.cachedState(Number(actor.fetchId())) || state;
    if (!recipeIds) {
        const leaf = invoke('GameServer/Bot/Population/ColdSimulationCoordinator').economyDecisions.decided(accepted)?.activity;
        recipeIds = leaf?.activity === 'crafting' && Number(leaf.recipeId) > 0 ? [Number(leaf.recipeId)] : [];
    }
    if (!recipeIds.length) return [];

    const craftState = {
        ...(state || {}),
        classId: Number(actor.fetchClassId?.() || state?.classId || state?.stats?.classId || 0),
        level: Number(actor.fetchLevel?.() || state?.level || 1),
        craftLevel,
        stats: { ...(state?.stats || {}), dwarvenCraftLevel: craftLevel }
    };
    const learned = [];
    for (const source of backpack.fetchItems().slice()) {
        const item = itemData(source);
        const info = ItemDisposition.recipeInfo(item);
        if (!info || !recipeIds.includes(Number(info.recipe.recipeId)) || backpack.hasRecipe(actor, info.recipe.recipeId)) continue;
        const decision = ItemDisposition.recipeDisposition(craftState, item, []);
        if (decision?.action !== 'learn') continue;
        if (actor.isDead?.()) continue;

        const Commit = require('./EconomyCommit');
        const current = LifeState.cachedState(Number(actor.fetchId())) || state;
        if (!current || current.phase !== 'hot') continue;
        const admitted = await Commit.admit(current, Commit.KINDS.learn);
        let registered;
        try { registered = await Database.learnColdRecipes(actor.fetchId(), [info.recipe], null, {
            economyCommand: admitted.command, validate: () => {
                const registered = invoke('GameServer/World/World').registeredActorById(Number(actor.fetchId()));
                if (registered?.session !== session || registered?.actor !== actor || session.actor !== actor || actor.isDead?.()
                    || Number(backpack.fetchDwarvenCraftLevel?.(actor) || 0) < Number(info.recipe.level)) throw Error('recipe_actor_changed');
            }
        }); } finally { Commit.finish(actor.fetchId(), admitted.command); }
        if (registered.coldLifeRow) Commit.acceptRow(registered.coldLifeRow);
        if (registered.learned?.length) {
            const book = backpack.fetchRecipeBook?.(actor, info.recipe.type);
            if (book && !book.some(entry => Number(entry.recipeId) === Number(info.recipe.recipeId))) book.push(Object.fromEntries(
                ['recipeId', 'recipeItemId', 'level', 'productId', 'productCount', 'successRate', 'mpCost'].map(key => [key, info.recipe[key]])));
            const remaining = Number(source.fetchAmount?.() || item.amount) - 1;
            if (remaining > 0) source.setAmount?.(remaining);
            else backpack.items = backpack.fetchItems().filter(entry => entry !== source);
            invoke('GameServer/Bot/Economy/CraftWorkshopService').recipeLearned(actor.fetchId());
            learned.push({ selfId: item.selfId, recipeId: info.recipe.recipeId, name: item.name });
        }
    }
    return learned;
}

async function depositActorUnlocked(actor, state = null, session = null, { unload = false, validate = null } = {}) {
    const backpack = actor?.backpack;
    if (!backpack || !actor?.fetchId) return { count: 0, items: [] };

    const learned = await learnActorRecipes(actor, state, session);
    const retained = storedAmounts(await Database.fetchWarehouseItems(actor.fetchId()));
    const stored = [];
    for (const { source, item, storable } of storableActorItems(actor, state, session?.shoppingNpcSale, { unload })) {
        const amount = retentionAmount({ ...item, amount: storable }, retained.get(item.selfId));
        if (amount <= 0) continue;
        const result = await Database.transferInventoryToWarehouse(actor.fetchId(), { ...item, amount }, { validate });
        if (Number(result.inventoryAmount) === 0) backpack.items = backpack.items.filter((entry) => entry !== source);
        else source.setAmount(result.inventoryAmount);
        retained.set(item.selfId, Number(retained.get(item.selfId) || 0) + amount);
        stored.push({ selfId: item.selfId, name: item.name, amount });
    }
    return { count: stored.reduce((sum, item) => sum + item.amount, 0), items: stored, learned };
}

function depositActor(actor, state = null, session = null) {
    if (!actor?.backpack || !actor?.fetchId) return Promise.resolve({ count: 0, items: [] });
    return serializeDeposit(actor.fetchId(), () => depositActorUnlocked(actor, state, session));
}

// The actor's warehouse candidates and the amount of each that may be stored:
// what the town visit sells to the NPC (npcSale, by selfId) stays in the bag for that sale.
// An unload (a party companion's overweight or full-slot errand, AI/CompanionInventoryCleanup)
// also stores free stock past them, until the bag is below weight and slot pressure.
function storableActorItems(actor, state = null, npcSale = null, { unload = false } = {}) {
    const rows = candidateActorItems(actor, state, npcSale);
    if (!unload) return rows;
    const weighted = [...rows, ...weightExcess(actor, state, rows)];
    return [...weighted, ...slotExcess(actor, state, weighted)];
}

function crafterShotExcess(state, room) {
    if (!(room < 0)) return [];
    const candidates = ItemDisposition.saleCandidates(state, { unlimited: true })
        .filter(item => GRADED_SHOTS.has(item.selfId))
        .map(item => ({ item, mass: Number(templateFor(item.selfId)?.template?.mass || 0) }))
        .filter(row => row.mass > 0)
        .sort((a, b) => b.mass - a.mass || b.item.count - a.item.count || a.item.selfId - b.item.selfId);
    const deposits = [];
    for (const { item, mass } of candidates) {
        if (room >= 0) break;
        const amount = Math.min(item.count, Math.ceil(-room / mass));
        deposits.push({ ...item, amount, stackable: true });
        room += amount * mass;
    }
    return deposits;
}

function personalShotExcess(state, room) {
    if (!(room < 0)) return [];
    const plan = ShotStock.planForState(state);
    const item = state.inventory?.[plan.selfId];
    if (!item || !(plan.perAction > 0) || !ShotStock.SHOT_IDS.includes(Number(plan.selfId))) return [];
    const template = templateFor(plan.selfId);
    const mass = Number(template?.template?.mass || 0);
    if (!(mass > 0)) return [];
    const stock = invoke('GameServer/Bot/Economy/EconomyContext').keptTargets(state).shots;
    const beginner = ShotStock.beginnerAmount(state, plan);
    const charge = Math.max(0, plan.perAction - beginner);
    const target = Number(stock.refillTarget ?? stock.target ?? item.amount) - beginner;
    const fitting = Number(item.amount) + Math.floor(room / mass);
    const keep = Math.max(charge, Math.min(target, fitting));
    const free = ItemDisposition.saleFreeAmount(state, item, ItemDisposition.saleReservations(state));
    const amount = Math.min(free, Math.floor(Number(item.amount) - keep));
    return amount > 0 ? [{ ...item, amount, stackable: true }] : [];
}

function shotExcess(state, room) {
    if (!(room < 0)) return [];
    if (!CrafterStock.isCrafter(state)) return personalShotExcess(state, room);
    const deposits = crafterShotExcess(state, room);
    let remainingRoom = room;
    let remainingInventory = state.inventory;
    if (deposits.length) {
        remainingInventory = { ...(state.inventory || {}) };
        for (const item of deposits) {
            const id = Number(item.selfId);
            const deposited = Number(item.amount || 0);
            remainingRoom += deposited * Number(templateFor(id)?.template?.mass || 0);
            const current = remainingInventory[id];
            if (current) {
                const left = Math.max(0, Number(current.amount || 0) - deposited);
                if (left > 0) remainingInventory[id] = { ...current, amount: left };
                else delete remainingInventory[id];
            }
        }
    }
    if (!(remainingRoom < 0)) return deposits;
    const personal = personalShotExcess(
        remainingInventory === state.inventory ? state : { ...state, inventory: remainingInventory },
        remainingRoom
    );
    if (!personal.length) return deposits;
    const merged = deposits.map(item => ({ ...item }));
    for (const extra of personal) {
        const existing = merged.find(item => Number(item.selfId) === Number(extra.selfId));
        if (existing) existing.amount = Number(existing.amount || 0) + Number(extra.amount || 0);
        else merged.push(extra);
    }
    return merged;
}

function personalShotRequest(state, { plan = ShotStock.planForState(state), room, targetAmount } = {}) {
    if (!ShotStock.isPersonalShot(state, plan.selfId)) return null;
    const stock = invoke('GameServer/Bot/Economy/EconomyContext').keptTargets(state).shots;
    const target = Number(targetAmount ?? stock.refillTarget ?? stock.target);
    const held = Number(state.inventory?.[plan.selfId]?.amount || 0) + ShotStock.beginnerAmount(state, plan)
        + Number(state.acceptedIncoming?.[plan.selfId] || 0);
    if (!(target > held)) return null;
    const amount = Math.min(Math.floor(target - held), loadUnits(room ?? carryRoom(state), templateFor(plan.selfId)));
    return amount > 0 ? { selfId: plan.selfId, amount, reason: 'shots' } : null;
}

function actorCarryRoom(actor) {
    const maximum = actor.fetchMaxLoad?.();
    const load = actor.backpack.fetchTotalLoad?.();
    return maximum > 0 && Number.isFinite(load) ? Floor.loadLimit(maximum) - load : 0;
}

// A companion can neither leave its party for a market trip nor list loot, so
// what keeps it past the penalty is stored, heaviest first, shots last: never
// worn gear, quest or reserved items (unreservedActorItems), arrows (ArrowStock
// keeps their stock, the NPC buys the rest), skill books, beginner shots,
// Adena, or the last combat charge of a consumable.
function weightExcess(actor, state, chosen) {
    const backpack = actor?.backpack, maximum = actor?.fetchMaxLoad?.();
    if (!backpack || !(maximum > 0)) return [];
    let excess = Number(backpack.fetchTotalLoad?.() || 0) - invoke('GameServer/Bot/Population/SurvivalFloor').loadLimit(maximum)
        - chosen.reduce((sum, row) => sum + row.storable * Number(row.source.fetchMass?.() || 0), 0);
    if (!(excess > 0)) return [];
    const Shot = invoke('GameServer/Inventory/ShotStock');
    const Beginner = invoke('GameServer/Items/C4BeginnerShots');
    const Arrows = require('../../Inventory/ArrowStock');
    const { canDeposit } = require('../../Warehouse/WarehouseItemRules');
    const taken = new Map(chosen.map(row => [row.source, row.storable]));
    const sources = backpack.fetchItems();
    const current = state ? { ...state, inventory: LifeState.inventorySummaryFromItems(sources) } : null;
    const weapon = backpack.fetchEquippedWeapon?.();
    const rows = (current ? ItemDisposition.unreservedActorItems(current, sources) : sources)
        .filter(source => canDeposit(source) && !source.fetchEquipped?.() && !Beginner.isRestricted(source.fetchSelfId())
            && !Arrows.isArrow(source) && !ItemDisposition.isSkillBookItem({ selfId: source.fetchSelfId() })
            && Number(source.fetchMass?.()) > 0)
        .map(source => {
            const shot = Shot.SHOT_IDS.includes(source.fetchSelfId());
            const charge = shot ? Number(Shot.kindForSelfId(source.fetchSelfId()) === 'soulshot'
                ? weapon?.fetchSoulshot?.() : weapon?.fetchSpiritshot?.()) || 1
                : source.fetchKind?.() === 'Other.Potion' ? 1 : 0;
            const free = Math.max(0, source.fetchAmount() - charge - Number(taken.get(source) || 0));
            return { source, mass: Number(source.fetchMass()), free, shot };
        })
        .sort((a, b) => Number(a.shot) - Number(b.shot) || b.mass * b.free - a.mass * a.free);
    const result = [];
    for (const row of rows) {
        if (excess <= 0) break;
        const storable = Math.min(row.free, Math.ceil(excess / row.mass));
        if (storable <= 0) continue;
        result.push({ source: row.source, item: itemData(row.source), storable });
        excess -= storable * row.mass;
    }
    return result;
}

function slotExcess(actor, state, chosen) {
    const backpack = actor?.backpack;
    if (!backpack) return [];
    const InventoryLimits = require('../../Inventory/InventoryLimits');
    const { SCROLL_OF_ESCAPE } = require('../Travel/TripPayment');
    const excludedIds = new Set([57, 5575, SCROLL_OF_ESCAPE]);
    const sources = backpack.fetchItems?.() || [];
    const limit = InventoryLimits.forActor(actor);
    const taken = new Map();
    for (const row of chosen) {
        taken.set(row.source, (taken.get(row.source) || 0) + Number(row.storable || 0));
    }
    let remainingSlots = sources.filter(source => Number(source.fetchAmount?.() || 0) > Number(taken.get(source) || 0)).length;
    if (remainingSlots < limit) return [];
    const targetSlots = Math.floor(limit * 0.6);
    const Shot = invoke('GameServer/Inventory/ShotStock');
    const Beginner = invoke('GameServer/Items/C4BeginnerShots');
    const Arrows = require('../../Inventory/ArrowStock');
    const { canDeposit } = require('../../Warehouse/WarehouseItemRules');
    const current = state ? { ...state, inventory: LifeState.inventorySummaryFromItems(sources) } : null;
    const rows = (current ? ItemDisposition.unreservedActorItems(current, sources) : sources)
        .filter(source => {
            const selfId = Number(source.fetchSelfId?.() || 0);
            return canDeposit(source) && !source.fetchEquipped?.() && !excludedIds.has(selfId)
                && !Beginner.isRestricted(selfId) && !Arrows.isArrow(source)
                && !ItemDisposition.isSkillBookItem({ selfId })
                && !Shot.SHOT_IDS.includes(selfId) && source.fetchKind?.() !== 'Other.Potion';
        })
        .map(source => ({
            source,
            remaining: Math.max(0, Number(source.fetchAmount?.() || 0) - Number(taken.get(source) || 0)),
            mass: Number(source.fetchMass?.() || 0)
        }))
        .filter(row => row.remaining > 0)
        .sort((a, b) => b.mass * b.remaining - a.mass * a.remaining || a.source.fetchSelfId() - b.source.fetchSelfId());
    const result = [];
    for (const row of rows) {
        if (remainingSlots <= targetSlots) break;
        result.push({ source: row.source, item: itemData(row.source), storable: row.remaining });
        remainingSlots -= 1;
    }
    return result;
}

function candidateActorItems(actor, state = null, npcSale = null) {
    const selling = new Map(npcSale || []);
    if (state && invoke('GameServer/Bot/AI/PersonalGearProgression').adventurer(state)) {
        const sources = actor?.backpack?.fetchItems?.().slice() || [];
        const inventory = LifeState.inventorySummaryFromItems(sources);
        for (const [id, item] of Object.entries(inventory)) inventory[id] = { ...state.inventory?.[id], ...item };
        const actual = { ...state, inventory };
        const wanted = new Map(ItemDisposition.warehouseCandidates(actual).map(item => [Number(item.selfId), Number(item.amount)]));
        const room = actorCarryRoom(actor);
        const shots = shotExcess(actual, room);
        for (const item of shots) wanted.set(item.selfId, item.amount);
        const result = [];
        for (const source of sources) {
            const item = itemData(source), id = item.selfId;
            if (item.equipped || !(wanted.get(id) > 0)) continue;
            const sold = Math.min(item.amount, Number(selling.get(id) || 0));
            selling.set(id, Number(selling.get(id) || 0) - sold);
            const storable = Math.min(Number(wanted.get(id)), Math.max(0, item.amount - sold));
            if (storable > 0) { wanted.set(id, Number(wanted.get(id)) - storable); result.push({ source, item, storable }); }
        }
        return result;
    }
    const rows = [];
    for (const source of ItemDisposition.unreservedActorItems(state, actor?.backpack?.fetchItems?.().slice() || [])) {
        const item = itemData(source);
        if (!ItemDisposition.isWarehouseCandidate(item)) continue;
        const sold = Math.min(Number(item.amount || 0), Number(selling.get(item.selfId) || 0));
        selling.set(item.selfId, Number(selling.get(item.selfId) || 0) - sold);
        if (Number(item.amount || 0) > sold) rows.push({ source, item, storable: Number(item.amount || 0) - sold });
    }
    return rows;
}

function hasActorDepositCandidates(actor, state = null, npcSale = null, options = {}) {
    return storableActorItems(actor, state, npcSale, options).length > 0;
}

function isAtWarehouseService(actor, target) {
    if (!actor || target?.serviceRole !== 'warehouse') return false;
    const npc = (invoke('GameServer/World/World').npc?.spawns || []).find((candidate) => (
        Number(candidate.fetchId?.() || 0) === Number(target.actorId || 0)
        && Number(candidate.fetchSelfId?.() || 0) === Number(target.npcSelfId || 0)
    ));
    if (!npc || !/^Warehouse (Keeper|Chief|Freightman)$/i.test(npc.fetchTitle?.() || '')) return false;
    return Math.hypot(
        Number(actor.fetchLocX?.()) - Number(npc.fetchLocX?.()),
        Number(actor.fetchLocY?.()) - Number(npc.fetchLocY?.())
    ) <= 300;
}

// A hot bot's warehouse stop. Each write runs after the bag's queued
// mutations and rechecks, in its transaction, that the actor still stands at
// the warehouse and is free (actorAtWarehouse). options.unload: see storableActorItems.
function depositActorAtWarehouse(actor, state, session, target, { unload = false } = {}) {
    if (!isAtWarehouseService(actor, target)) {
        return Promise.reject(new Error('warehouse NPC is no longer active'));
    }
    const validate = () => actorAtWarehouse(actor, session, target);
    return serializeDeposit(actor.fetchId(), () => Mutations.run(actor.backpack, async () => {
        const released = await releaseActorAtWarehouse(actor, state, session, target);
        if (released.length) session.shoppingNpcSale = invoke('GameServer/Bot/Economy/MarketListingPolicy').npcSaleForActor(session);
        validate();
        const deposited = await depositActorUnlocked(actor, state, session, { unload, validate });
        return { ...deposited, released };
    }));
}

function actorAtWarehouse(actor, session, target) {
    if (session && session.actor !== actor || actor.isDead?.() || actor.fetchIsOnline?.() === false
        || !isAtWarehouseService(actor, target) || session?.activeTrade || session?.trade || session?.activeNegotiation
        || actor.fetchPrivateStoreType?.()) throw new Error('warehouse_actor_changed');
}

function hasActorWithdrawalCandidates(actor, state) {
    if (!invoke('GameServer/Bot/AI/PersonalGearProgression').adventurer(state)) return false;
    const stock = invoke('GameServer/Bot/Economy/PersonalWarehouseIndex').inventory({ characterId: actor?.fetchId?.() });
    const ids = Object.keys(stock).map(Number);
    if (!ids.length) return false;
    const plan = ShotStock.planForActor(actor);
    if (ids.some(id => id !== plan.selfId)) return true;
    const current = actorShotState(actor, state);
    return !ShotStock.isPersonalShot(current, plan.selfId) || !!personalShotRequest(current, { plan, room: actorCarryRoom(actor) });
}

function actorShotState(actor, state) {
    const current = invoke('GameServer/Bot/Economy/MarketListingPolicy').actorState({ actor, coldLifeState: state });
    const packet = invoke('GameServer/Bot/AI/DecisionEvents').held(actor.session)?.statsPacket;
    if (packet) current.stats = { ...current.stats, ...packet };
    return current;
}

function hasActorShotWithdrawal(actor, state) {
    const plan = ShotStock.planForActor(actor);
    const stock = invoke('GameServer/Bot/Economy/PersonalWarehouseIndex').inventory({ characterId: actor.fetchId() });
    if (!stock[plan.selfId]) return false;
    const current = actorShotState(actor, state);
    return !!personalShotRequest(current, { plan, room: actorCarryRoom(actor) });
}
async function releaseActorAtWarehouse(actor, state, session, target) {
    if (!hasActorWithdrawalCandidates(actor, state)) return [];
    const id = Number(actor.fetchId()), rows = await Database.fetchWarehouseItems(id);
    const current = invoke('GameServer/Bot/Economy/MarketListingPolicy').actorState(session);
    for (const [key, item] of Object.entries(current.inventory)) current.inventory[key] = { ...state?.inventory?.[key], ...item };
    const policy = require('./CraftWarehousePolicy');
    const craft = policy.planFor(current) ? policy.stage(current, rows)?.requests || [] : [];
    const reserved = storedReservations(current, rows, craft);
    const shots = personalShotRequest(actorShotState(actor, state), { plan: ShotStock.planForActor(actor), room: actorCarryRoom(actor) });
    const requests = [...(shots ? [shots] : []), ...craft, ...marketRequests(current, rows, reserved)], released = [];
    const validate = () => actorAtWarehouse(actor, session, target);
    for (const request of requests.slice(0, 16)) {
        let left = request.amount;
        for (const row of rows.filter(row => Number(row.selfId) === request.selfId
            && Number(row.enchant || 0) === Number(request.enchant || 0))) {
            if (!(left > 0)) break;
            const template = templateFor(row.selfId);
            const cap = request.reason === 'shots' || request.reason === 'market' && GRADED_SHOTS.has(request.selfId) && CrafterStock.isCrafter(current)
                ? loadUnits(actorCarryRoom(actor), template) : Infinity;
            const amount = Math.min(left, Number(row.amount), cap);
            if (!(amount > 0)) continue;
            const item = { ...row, amount, stackable: template?.etc?.stackable === true };
            validate();
            const moved = await Database.transferWarehouseToInventory(id, item, { validate });
            const held = actor.backpack.fetchItemRaw(moved.inventoryId);
            if (held) held.setAmount(moved.inventoryAmount);
            else actor.backpack.insertItem(moved.inventoryId, row.selfId, { amount: moved.inventoryAmount,
                enchant: moved.enchant, petData: moved.petData, equipped: false, slot: 0 });
            row.amount -= item.amount; left -= item.amount;
            released.push({ selfId: row.selfId, amount: item.amount, reason: request.reason });
        }
    }
    return released;
}

async function depositColdUnlocked(state, candidates, validate = null) {
    const [rows, warehouseRows] = await Promise.all([
        Database.fetchItems(state.characterId, 'warehouse_deposit_cold'),
        Database.fetchWarehouseItems(state.characterId)
    ]);
    const retained = storedAmounts(warehouseRows);
    const stored = [];
    const overflow = [];
    const stopped = () => ({ state: LifeState.cachedState(state.characterId) || state,
        count: stored.reduce((sum, item) => sum + item.amount, 0), items: stored, overflow,
        aborted: true, reason: 'economy_state_changed' });
    try {
        for (const candidate of candidates) {
            const amount = retentionAmount(candidate, retained.get(Number(candidate.selfId)));
            let remaining = amount;
            const excess = overflowCandidate(candidate, Number(candidate.amount || 0) - amount);
            const sources = rows
                .filter((row) => Number(row.selfId) === Number(candidate.selfId) && !row.equipped)
                .sort((left, right) => Number(right.enchant || 0) - Number(left.enchant || 0) || Number(left.id) - Number(right.id));
            // Do not change the cold summary when the physical row changed under us.
            if (sources.reduce((sum, source) => sum + Number(source.amount || 0), 0) < Number(candidate.amount || 0)) continue;
            if (excess) overflow.push(excess);
            let deposited = null;
            const craftDepositTarget = Number(candidate.craftDepositTarget || 0)
                || (!ShotStock.SHOT_IDS.includes(Number(candidate.selfId)) && invoke('GameServer/Bot/AI/PersonalGearProgression').adventurer(state)
                    ? Number(state.stats?.equipmentPlan?.inputPreparation?.target?.selfId || 0) : 0);
            for (const source of sources) {
                if (remaining <= 0) break;
                const amount = Math.min(remaining, Number(source.amount || 0));
                const before = LifeState.cachedState(state.characterId);
                const transfer = await Database.transferInventoryToWarehouse(state.characterId, {
                    id: source.id,
                    selfId: candidate.selfId,
                    name: candidate.name,
                    amount,
                    stackable: !!candidate.stackable,
                    petData: source.petData
                }, { coldState: state, craftDepositTarget, craftDepositKind: candidate.craftDepositKind || null, validate });
                source.amount = Number(source.amount || 0) - amount;
                remaining -= amount;
                if (!deposited) { deposited = { selfId: candidate.selfId, name: candidate.name, amount: 0 }; stored.push(deposited); }
                deposited.amount += amount;
                if (before && LifeState.cachedState(state.characterId) !== before) return stopped();
                if (!transfer?.coldLifeRow) throw new Error('warehouse_projection_missing');
                const projected = LifeState.acceptInventoryProjection(transfer.coldLifeRow);
                if (!projected) return stopped();
                // Keep the visit's unsaved metadata; only inventory authority
                // comes from the committed physical projection.
                state = { ...state, inventory: projected.inventory, adena: projected.adena,
                    vitals: projected.vitals, simulation: projected.simulation, updatedAt: projected.updatedAt,
                    ...(craftDepositTarget ? { stats: { ...state.stats, craftWarehouseDepositTarget: craftDepositTarget,
                        ...(candidate.craftDepositKind ? { craftWarehouseDepositKind: candidate.craftDepositKind } : {}) } } : {}) };
            }
            retained.set(Number(candidate.selfId), Number(retained.get(Number(candidate.selfId)) || 0) + amount);
        }
    } catch (error) {
        if (error?.message === 'economy_state_changed' || error?.message === 'warehouse_owner_changed') return stopped();
        throw error;
    }
    if (!stored.length && !overflow.length) return { state, count: 0, items: [], overflow: [] };
    const depositedState = {
        ...state,
        stats: stored.length
            ? { ...(state.stats || {}), lastWarehouseDeposit: { items: stored, at: Date.now(),
                ...(state.stats?.equipmentPlan?.inputPreparation?.target?.selfId
                    ? { projectTarget: Number(state.stats.equipmentPlan.inputPreparation.target.selfId) } : {}) } }
            : { ...(state.stats || {}) }
    };
    // Room to store is not a sale decision. Excess copies stay in the bag
    // for the market visit's common disposition, without a separate payout.
    return {
        state: depositedState,
        count: stored.reduce((sum, item) => sum + item.amount, 0),
        items: stored,
        overflow
    };
}

function depositCold(state) {
    const candidates = ItemDisposition.warehouseCandidates(state);
    if (!state || !candidates.length) {
        return Promise.resolve({ state, count: 0, items: [] });
    }
    return serializeDeposit(state.characterId, () => depositColdUnlocked(state, candidates));
}

function unloadShots(state) {
    const ready = current => current?.phase === 'cold' && current.activity === 'shopping'
        && !current.stats?.tradeMeeting && !invoke('GameServer/AfkTrade/TradeMeetingService').hasPreparation(current.characterId)
        && invoke('GameServer/Bot/Economy/BotImprovementService').inTown(current);
    if (!ready(state) || !Floor.bagFloor(state)?.weightPenalty) return Promise.resolve({ state, count: 0, items: [] });
    return serializeDeposit(state.characterId, () => {
        const current = LifeState.cachedState(state.characterId) || state;
        if (!ready(current)) return { state: current, count: 0, items: [] };
        const room = carryRoom(current);
        const candidates = shotExcess(current, room);
        if (!candidates.length) return { state, count: 0, items: [] };
        const validate = () => {
            if (!ready(LifeState.cachedState(state.characterId) || current)) throw Error('economy_state_changed');
        };
        return depositColdUnlocked(current, candidates, validate);
    });
}

function loadUnits(room, template) {
    const mass = Number(template?.template?.mass || 0);
    return mass > 0 ? Math.max(0, Math.floor(room / mass)) : Infinity;
}

function templateFor(selfId) {
    return ItemTemplateIndex.findLast(DataCache.items, selfId, templateFor) || null;
}

function craftRequests(state, warehouseItems) {
    const plan = ItemDisposition.equipmentInputPlan(state);
    if (!['active', 'component_ready', 'ready_to_craft'].includes(plan?.status) || plan.strategy !== 'craft') return [];
    const Crafting = require('../../Clan/ClanCraftingPolicy');
    return Crafting.warehouseMaterials(plan, state.inventory || {}, warehouseItems || [])
        .map(item => ({ ...item, reason: 'craft' }));
}

function relevantCraftItemIds(state, plan) {
    const ids = new Set();
    const add = value => { const id = Number(value); if (id > 0 && id !== 57) ids.add(id); };
    const Recipes = invoke('GameServer/Items/C4RecipeItems');
    const visitedRecipes = new Set();
    const addRecipe = recipe => {
        if (!recipe || visitedRecipes.has(Number(recipe.recipeId))) return;
        visitedRecipes.add(Number(recipe.recipeId));
        add(recipe.recipeItemId);
        add(recipe.productId);
        for (const row of recipe.materials || []) {
            add(row.selfId);
            const primary = Recipes.resolveByProductId?.(Number(row.selfId));
            if (primary) addRecipe(primary);
            for (const variant of Recipes.resolveVariantsByProductId?.(Number(row.selfId)) || []) addRecipe(variant);
        }
    };
    const seenPlans = new Set();
    for (const root of [plan, state.stats?.equipmentPlan]) {
        for (let node = root; node && !seenPlans.has(node); node = node.inputPreparation) {
            seenPlans.add(node);
            add(node.target?.selfId);
            for (const row of node.materials || []) add(row.selfId);
            for (const row of node.exchange?.materials || []) add(row.selfId);
            for (const row of node.combine?.requirements || []) add(row.selfId);
            for (const key of Object.keys(node.heldInputs || {})) add(key);
            if (Number(node.recipeId) > 0) addRecipe(Recipes.resolveByRecipeId(Number(node.recipeId)));
            for (const entry of Object.values(node.componentRecipes || {})) {
                const rid = Number(entry?.recipeId ?? entry);
                if (rid > 0) addRecipe(Recipes.resolveByRecipeId(rid));
            }
        }
    }
    for (const map of [
        ItemDisposition.retainedEquipmentAmounts(state),
        ItemDisposition.productionInputAmounts(state),
        invoke('GameServer/Clan/ClanSupplyPolicy').reservedAmounts(state),
        state.stats?.clanMaterialDemand
    ]) {
        for (const key of Object.keys(map || {})) add(key);
    }
    return ids;
}

// A no-op review is common while a bot accumulates the remaining materials.
// Hash only craft/plan-relevant bag entries so consumables (SoE, shots, potions,
// arrows) and unrelated mob drops do not invalidate dedup or the stage cache.
function craftBagIdentity(state, plan = state.stats?.equipmentPlan || {}) {
    const relevant = relevantCraftItemIds(state, plan);
    const inventory = state.inventory || {};
    const items = [...relevant].sort((a, b) => a - b).flatMap(id => {
        const item = inventory[id];
        if (!item) return [];
        return [[
            item.selfId, item.amount, item.equippedCount, item.equipped, item.protected, item.protectedAmount,
            item.reservedAmount, item.acceptedCustomer, item.assignedClan, item.available, item.starterMobLootAmount
        ]];
    });
    return require('node:crypto').createHash('sha256').update(JSON.stringify([items,
        plan.recipeId, plan.target, plan.status, plan.strategy, plan.outputAmount, plan.craftProviders, plan.componentRecipes,
        plan.exchange, plan.materials, plan.heldInputs,
        plan.inputPreparation, state.stats?.shotCraft?.preparing, state.stats?.wealthCraft,
        state.stats?.clanMaterialDemand, invoke('GameServer/Clan/ClanSupplyPolicy').contentIdentity(state)
    ])).digest('hex');
}

function returnStage(state, stock, identity, bagIdentity, timestamp) {
    const id = Number(state.characterId), previous = craftStageChecks.get(id);
    if (previous && previous.identity === identity && previous.bag === bagIdentity && timestamp - previous.at < CRAFT_STAGE_CACHE_MS)
        return previous.stage;
    const stage = require('./CraftWarehousePolicy').stage(state, stock());
    if (craftStageChecks.size >= CRAFT_STAGE_CACHE_LIMIT && !craftStageChecks.has(id))
        craftStageChecks.delete(craftStageChecks.keys().next().value);
    craftStageChecks.set(id, { identity, bag: bagIdentity, at: timestamp, stage });
    return stage;
}

// A kit parked during a different objective can require a warehouse visit
// after it becomes the active objective again. Only that recorded deposit
// can trigger a trip, once per warehouse contents, after the current fight.
// decided: the step took the build, whose waking situation asks a failed
// visit again; else it goes once per contents and bag. A party member makes no
// warehouse trip mid-hunt.
function beginCraftReturn(state, timestamp = Date.now(), { decided = false } = {}) {
    const savedPlan = state?.stats?.equipmentPlan;
    if (state?.phase !== 'cold' || state.activity !== 'hunting' || state.party?.partyId || state.partyId
        || state.stats?.marketReturn || state.stats?.tradeMeeting || !savedPlan || savedPlan.status === 'deferred') return null;
    const plan = ItemDisposition.equipmentInputPlan(state, savedPlan);
    if (plan?.clanGoal || !['craft', 'luxury_exchange'].includes(plan?.strategy)
        || !['active', 'component_ready', 'ready_to_craft'].includes(plan.status)) return null;
    const Index = invoke('GameServer/Bot/Economy/PersonalWarehouseIndex');
    if (!Index.ready() || !Index.hasItems(state)) return null;
    const identity = Index.contentIdentity(state), previous = state.stats?.craftWarehouseVisit;
    const bagIdentity = craftBagIdentity(state, plan);
    if (!identity || !decided && Number(previous?.target) === Number(plan.target.selfId) && previous?.identity === identity
        && previous?.bagIdentity === bagIdentity) return null;
    let warehouse;
    const stock = () => warehouse ||= Object.values(Index.inventory(state));
    const stage = returnStage(state, stock, identity, bagIdentity, timestamp);
    // Older parked plans retain their existing one-time collection path.
    const legacy = state.stats?.craftWarehouseDepositKind !== 'active'
        && Number(state.stats?.craftWarehouseDepositTarget) === Number(plan.target?.selfId);
    const requests = stage ? stage.requests : legacy ? craftRequests(state, stock()) : [];
    if (!requests.length) return null;
    const town = invoke('GameServer/World/TownRespawn').getClosestTown(state.loc?.locX, state.loc?.locY, state.loc?.locZ);
    if (!town) return null;
    const trip = invoke('GameServer/Bot/Population/ColdTrip').toTown(state, {
        to: { locX: town.locX, locY: town.locY, locZ: town.locZ }, townName: town.name,
        regionName: town.name, arrivalActivity: 'shopping', reason: 'craft_warehouse'
    }, timestamp, {
        marketReturn: { loc: { ...state.loc }, spotId: state.spotId || null, regionName: state.currentRegion || null },
        craftWarehouseVisit: { target: Number(plan.target.selfId), identity, bagIdentity, at: timestamp }
    });
    if (trip?.stats?.craftWarehouseVisit) {
        trip.stats.craftWarehouseVisit.bagIdentity = craftBagIdentity(trip, plan);
    }
    return trip;
}

function marketRequests(state, warehouseItems, reserved = new Map(), options = {}) {
    const economy = options.economy || require('../Population/ColdEconomyDecision').economyFor(state);
    const inventory = { ...(state.inventory || {}) };
    const summary = LifeState.inventorySummaryFromItems(warehouseItems);
    for (const [key, item] of Object.entries(summary)) {
        const owned = inventory[key];
        inventory[key] = { ...item, ...owned, amount: Number(owned?.amount || 0) + item.amount,
            ...(item.instances ? { instances: [...(owned?.instances || []), ...item.instances] } : {}) };
    }
    // A temporary inventory for the one common E choice. It is never saved:
    // only selected physical rows move and the transaction commits the real
    // bag projection alongside them.
    // Warehouse units in this temporary bag are not counted again as occupied
    // room. Only the stock reserved to remain there limits the E keep option.
    const Index = invoke('GameServer/Bot/Economy/PersonalWarehouseIndex');
    const decision = invoke('GameServer/Bot/Economy/BotAfkMarketService').saleDecision(
        { ...state, inventory, [Index.STOCK_INCLUDED]: true }, { ...options, economy, stored: reserved });
    const inBag = new Map(ItemDisposition.saleCandidates(state, { unlimited: true })
        .map((item) => [`${Number(item.selfId)}:${Number(item.enchant || 0)}`, Number(item.count)]));
    const inWarehouse = new Map();
    for (const row of warehouseItems) {
        const key = `${Number(row.selfId)}:${Number(row.enchant || 0)}`;
        inWarehouse.set(key, Number(inWarehouse.get(key) || 0) + Number(row.amount));
    }
    // Allocate the bag and warehouse stock to selected buyers before using
    // the remainder to stock the board or sell to an NPC.
    const choices = [
        ...decision.answers.map((answer) => ({ ...answer.item, count: answer.count, town: answer.line.town })),
        ...decision.listings,
        ...decision.npc
    ];
    return choices.flatMap((item) => {
        const selfId = Number(item.selfId);
        const enchant = Number(item.enchant || 0);
        const key = `${selfId}:${enchant}`;
        const stored = Number(inWarehouse.get(key) || 0);
        const carried = Number(inBag.get(key) || 0);
        const fromBag = Math.min(carried, Number(item.count));
        const amount = Math.min(Math.max(0, stored - (reserved.get(selfId) || 0)), Number(item.count) - fromBag);
        if (fromBag > 0) inBag.set(key, carried - fromBag);
        if (amount > 0) inWarehouse.set(key, stored - amount);
        return amount > 0 ? [{ selfId, amount, enchant, reason: 'market', town: item.town || null }] : [];
    });
}

function canRelease(state, options = {}) {
    return options.inTown === true && !!state && state.phase === 'cold'
        && !(state.party?.partyId || state.partyId) && ['hunting', 'resting', 'shopping', 'merchant'].includes(state.activity)
        && (!(options.crafterShotsOnly || options.personalShots) || !state.stats?.tradeMeeting
            && !invoke('GameServer/AfkTrade/TradeMeetingService').hasPreparation(state.characterId));
}

let CraftWarehousePolicy = null;
function materialRequests(state, warehouseItems) {
    // ARCH-NOTE: the legacy plan and captured worker materials can describe
    // the same recipe gap. Reserve/withdraw that gap once across both readers.
    const merged = new Map();
    const Policy = (CraftWarehousePolicy ||= require('./CraftWarehousePolicy'));
    const craft = Policy.planFor(state) ? Policy.stage(state, warehouseItems)?.requests || [] : craftRequests(state, warehouseItems);
    for (const request of [...craft, ...ColdSafeEnchantService.warehouseRequests(state, warehouseItems)]) {
        const key = `${request.selfId}:${request.reason}${request.reason === 'market' ? `:${Number(request.enchant || 0)}` : ''}`;
        const previous = merged.get(key);
        merged.set(key, previous ? { ...previous, amount: Math.max(previous.amount, request.amount) } : request);
    }
    return [...merged.values()];
}

function releaseCold(state, options = {}) {
    if (!canRelease(state, options)) return Promise.resolve({ state, released: false, items: [] });
    return serializeDeposit(state.characterId, () => releaseColdUnlocked(state, options));
}

function restockPersonalShots(state, targetAmount, errand = null) {
    const options = { inTown: true, personalShots: { targetAmount, errand } };
    const unchanged = { state, released: false, items: [] };
    if (state?.activity !== 'shopping' || !canRelease(state, options)
        || !invoke('GameServer/Bot/Economy/BotImprovementService').inTown(state)) return Promise.resolve(unchanged);
    const request = personalShotRequest(state, options.personalShots);
    if (!request) return Promise.resolve(unchanged);
    const index = invoke('GameServer/Bot/Economy/PersonalWarehouseIndex');
    if (index.ready() && !index.inventory(state)[request.selfId]) return Promise.resolve(unchanged);
    return releaseCold(state, options);
}

async function releaseColdUnlocked(state, options = {}) {
    if (!canRelease(state, options)) {
        return { state, released: false, items: [] };
    }
    const recordStage = (stage, startedAt) => options.onStage?.(stage, Date.now() - startedAt);
    const fetchStartedAt = Date.now();
    const warehouseItems = await Database.fetchWarehouseItems(state.characterId)
        .finally(() => recordStage('item_fetch', fetchStartedAt));
    // The read yielded to lifecycle writers. Plan with their latest goals and
    // reservations rather than merely checking whether the old owner survives.
    state = LifeState.cachedState(state.characterId) || state;
    if (!canRelease(state, options)) return { state, released: false, items: [] };
    if (!warehouseItems.length) return { state, released: false, items: [] };

    if (options.personalShots) {
        const request = personalShotRequest(state, options.personalShots);
        return releaseRequests(state, warehouseItems, request ? [request] : [], options);
    }

    const planStartedAt = Date.now();
    const materials = options.crafterShotsOnly ? [] : materialRequests(state, warehouseItems);
    const reserved = storedReservations(state, warehouseItems, materials);
    // options.before: the state the step began from. What a visit fetches to sell is
    // read once, as it arrives (the place of that step hears everything: Situations.place).
    const sells = !options.before || !Situations.gated(Situations.place(state, options.before));
    const stockForSale = options.crafterShotsOnly ? warehouseItems.filter(item => GRADED_SHOTS.has(Number(item.selfId))) : warehouseItems;
    const selling = sells && stockForSale.length ? marketRequests(state, stockForSale, reserved, options) : [];
    recordStage('item_plan', planStartedAt);
    return releaseRequests(state, warehouseItems, [...materials, ...selling], options);
}

function storedReservations(state, warehouseItems, materials) {
    const reserved = materials.reduce((amounts, item) => amounts.set(
        item.selfId,
        Number(amounts.get(item.selfId) || 0) + Number(item.amount || 0)
    ), new Map());
    // A not-yet-ready stage stays in custody, including crystals and other
    // supplements that the clan's material-withdrawal helper omits.
    const policy = (CraftWarehousePolicy ||= require('./CraftWarehousePolicy')), active = policy.planFor(state);
    if (active) {
        const stock = policy.available(state, warehouseItems);
        const demand = ItemDisposition.equipmentMaterialAmounts({ ...state, inventory: stock.combined }, state.stats.equipmentPlan);
        for (const [id, needed] of Object.entries(demand)) {
            const keep = Math.min(Number(stock.warehouse[id] || 0), Math.max(0, Number(needed) - Number(stock.bag[id] || 0)));
            reserved.set(Number(id), Math.max(Number(reserved.get(Number(id)) || 0), keep));
        }
    }
    const summary = LifeState.inventorySummaryFromItems(warehouseItems);
    const parked = ItemDisposition.storedEquipmentAmounts(state, summary);
    for (const id of new Set([...Object.keys(parked.primary), ...Object.keys(parked.retained)])) {
        const keep = Number(parked.primary[id] || 0) + Number(parked.retained[id] || 0);
        reserved.set(Number(id), Math.max(Number(reserved.get(Number(id)) || 0), keep));
    }
    return reserved;
}

async function releaseRequests(state, warehouseItems, requested, options = {}) {
    const current = LifeState.cachedState(state.characterId) || state;
    if (!canRelease(current, options) || current !== state) return { state: current, released: false, items: [], reason: 'economy_state_changed' };
    const recordStage = (stage, startedAt) => options.onStage?.(stage, Date.now() - startedAt);
    if (!requested.length) return { state, released: false, items: [] };

    const rowsByItem = new Map();
    for (const row of warehouseItems) {
        const id = Number(row.selfId);
        if (!rowsByItem.has(id)) rowsByItem.set(id, []);
        rowsByItem.get(id).push(row);
    }
    const released = [];
    const timestamp = Date.now();
    let shotErrand = options.personalShots?.errand;
    let atomicSnapshot = false;
    let recorded = false;
    const recordWithdrawal = async () => {
        if (!released.length || recorded) return;
        recorded = true;
        const row = await Database.patchWarehouseWithdrawal(state.characterId, withdrawalRecord(released, timestamp));
        if (row) state = LifeState.acceptWarehouseWithdrawal(row) || state;
    };
    const stopped = async () => {
        await recordWithdrawal();
        return { state: LifeState.cachedState(state.characterId) || state,
            released: released.length > 0, items: released, reason: 'economy_state_changed', aborted: true };
    };
    const transferStartedAt = Date.now();
    try {
        for (const request of requested) {
            const { reason } = request;
            const selfId = Number(request.selfId);
            const cappedShot = reason === 'shots' || reason === 'market' && GRADED_SHOTS.has(selfId) && CrafterStock.isCrafter(state);
            let remaining = Number(request.amount || 0);
            for (const row of rowsByItem.get(selfId) || []) {
                if (!(remaining > 0)) break;
                if (Number(row.amount) <= 0 || (reason === 'market' || reason === 'shots') && Number(row.enchant || 0) !== Number(request.enchant || 0)) continue;
                const latest = LifeState.cachedState(state.characterId) || state;
                // The requests are tied to this planning snapshot. A changed
                // goal between rows waits for another bounded release attempt.
                if (!canRelease(latest, options) || latest !== state) return stopped();
                const template = templateFor(row.selfId);
                const amount = Math.min(remaining, Number(row.amount),
                    cappedShot ? loadUnits(carryRoom(state), template) : Infinity);
                if (!(amount > 0)) break;
                const withdrawal = { selfId: Number(row.selfId), name: row.name || template?.template?.name || `Item ${row.selfId}`, amount, reason };
                const inTown = options.inTown === true
                    && invoke('GameServer/Bot/Economy/BotImprovementService').inTown(state);
                if (!inTown) return stopped();
                const transfer = await Database.transferWarehouseToInventory(state.characterId, {
                    id: Number(row.id),
                    selfId: Number(row.selfId),
                    name: row.name || template?.template?.name || `Item ${row.selfId}`,
                    amount,
                    stackable: !!template?.etc?.stackable
                }, { coldState: state, inTown, shotErrand });
                row.amount = Number(row.amount) - amount;
                remaining -= amount;
                released.push(withdrawal);
                if (transfer?.coldLifeRow) {
                    // Physical stock and its projection already committed in
                    // one transaction. Never overwrite a newer cache/owner
                    // with the row returned by an earlier awaited transfer.
                    if ((LifeState.cachedState(state.characterId) || state) !== state) return stopped();
                    state = (shotErrand ? LifeState.acceptLifecycleRow(transfer.coldLifeRow)
                        : LifeState.acceptInventoryProjection(transfer.coldLifeRow)) || state;
                    atomicSnapshot = true;
                }
                if (shotErrand) shotErrand = { ...shotErrand, amount: Number(shotErrand.amount) - amount };
            }
        }
    } catch (error) {
        if (error?.message === 'economy_state_changed' || error?.message === 'warehouse_owner_changed') return stopped();
        await recordWithdrawal();
        throw error;
    } finally {
        recordStage('item_transfer', transferStartedAt);
    }
    if (!released.length) return { state, released: false, items: [] };
    await recordWithdrawal();

    const refreshStartedAt = Date.now();
    // The native transfer already returned the real bag. The fallback only
    // supports callers/test adapters using the original row-only return shape.
    const refreshed = atomicSnapshot ? state : await LifeState.refreshInventory(state);
    recordStage('item_refresh', refreshStartedAt);
    if ((LifeState.cachedState(state.characterId) || state) !== state || !canRelease(state, options)) return stopped();
    const enchantStartedAt = Date.now();
    let enchantResult;
    try {
        enchantResult = released.some((item) => item.reason === 'enchant')
            ? await ColdSafeEnchantService.enchantSafe(refreshed)
            : { state: refreshed, enchanted: false, operations: [] };
    } finally {
        recordStage('item_enchant', enchantStartedAt);
    }
    const releasedState = LifeState.cachedState(state.characterId) || enchantResult.state || refreshed;
    if (!canRelease(releasedState, options)) return stopped();
    if (atomicSnapshot) return { state: releasedState, released: true, items: released };
    const releasedForMarket = released.some((item) => item.reason === 'market');
    const nextState = {
        ...releasedState,
        stats: {
            ...(releasedState.stats || {}),
            marketSellSeen: releasedForMarket ? null : releasedState.stats?.marketSellSeen,
            lastWarehouseWithdrawal: withdrawalRecord(released, timestamp)
        },
        timing: {
            ...(releasedState.timing || {}),
            nextResolveAt: releasedState.activity === 'hunting'
                ? timestamp
                : releasedState.timing?.nextResolveAt
        }
    };
    // Native withdrawal persisted only its own metadata in the transaction;
    // a full lifecycle upsert here would overwrite concurrent goals/stats.
    return { state: nextState, released: true, items: released };
}

function withdrawalRecord(items, at) {
    return require('../LastOperations').compact({ at: Number(at) },
        items.map(item => [Number(item.selfId), Number(item.amount), item.reason === 'market' ? 1 : 0]), { marketFirst: true });
}

module.exports = {
    hasActorWithdrawalCandidates,
    hasActorShotWithdrawal,
    MAX_GEAR_COPIES_PER_TYPE,
    depositActor,
    depositActorAtWarehouse,
    storableActorItems,
    hasActorDepositCandidates,
    isAtWarehouseService,
    depositCold,
    unloadShots,
    restockPersonalShots,
    learnActorRecipes,
    itemData,
    retentionAmount,
    craftRequests,
    beginCraftReturn,
    marketRequests,
    withdrawalRecord,
    releaseCold,
};
