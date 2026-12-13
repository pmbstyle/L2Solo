const refreshPartyMemberships = require('../World/PartyMembershipPublication');
const RealClock = require('../../RealClock');
const Database = invoke('Database');
const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const Policy = invoke('GameServer/Clan/ClanWarehouseEquipmentPolicy');
const Identity = invoke('GameServer/Bot/AI/BotServiceIdentity');

const running = new Map();
const itemCursors = new Map();
const memberCursors = new Map();

function liveRows(actor) {
    return actor.backpack.fetchItems().map((item) => ({
        id: item.fetchId(), selfId: item.fetchSelfId(), amount: item.fetchAmount(),
        enchant: item.fetchEnchantLevel(), equipped: item.fetchEquipped(), slot: item.fetchSlot()
    }));
}

function available(session, clanId) {
    const actor = session?.actor;
    return !!actor?.backpack && Number(actor.fetchClanId()) === Number(clanId)
        && !actor.isDead() && !actor.state?.fetchHits?.() && !actor.state?.fetchCasts?.()
        && !session.activeTrade && !session.trade && !session.activeNegotiation && !session.botTradeReservations?.size
        && !actor.fetchPrivateStoreType?.() && !Identity.isStaticService(session);
}

function publish(session, result) {
    const actor = session.actor;
    const backpack = actor.backpack;
    const ids = new Set(result.returned.map((item) => Number(item.id)));
    for (const item of result.returned) backpack.unequipPaperdoll(Number(item.slot));
    backpack.items = backpack.fetchItems().filter((item) => !ids.has(Number(item.fetchId())));
    const received = Policy.materialize(result.received);
    backpack.items.push(received);
    backpack.equipPaperdoll(result.slot, received.fetchId(), received.fetchSelfId());
    if (session.coldLifeState) {
        session.coldLifeState = result.state;
        refreshPartyMemberships([session], invoke);
    }
    // Persistence already committed both sides of the exchange. Only runtime
    // stats, item skills, toggles, and client appearance need refreshing here.
    invoke(path.actor).calculateStats(session, actor);
    invoke('GameServer/Skills/ToggleSkills').syncEquipment(session, actor);
    const response = invoke('GameServer/Network/Response');
    session.dataSendToMe?.(response.itemsList(backpack.fetchItems()));
    session.dataSendToOthers?.(response.charInfo(actor), actor);
    invoke('GameServer/Clan/ClanConsumableSupply').afterWeaponChange(actor, [result.slot], 'ClanGear');
}

function coldAvailable(characterId) {
    const population = invoke('GameServer/Bot/Population/PopulationService');
    const coordinator = invoke('GameServer/Bot/Population/ColdSimulationCoordinator');
    return !population.resolving && !population.partyFormationRunning
        && !coordinator.commandInflight.has(Number(characterId));
}

async function exchangeCold(request) {
    const coordinator = invoke('GameServer/Bot/Population/ColdSimulationCoordinator');
    const owner = invoke('GameServer/Bot/Population/ColdSimulationOwner');
    // Fence and flush any worker proposal before changing the physical gear.
    // The member keeps its party; the new revision invalidates stale proposals.
    let fence = null;
    try {
        fence = await coordinator.fenceBot(request.characterId);
        if (!fence?.ok || !coldAvailable(request.characterId)) return { ok: false, code: 'member_busy' };
        const state = await LifeState.findByCharacterId(request.characterId);
        const handoff = await owner.handoffToMain(state, { allowParty: true, allowLifecycle: true });
        if (!handoff.ok) return { ok: false, code: 'member_busy' };
        return await LifeState.applyClanWarehouseExchange({ ...request, validateCold: () => coldAvailable(request.characterId) });
    } finally {
        if (fence?.ok) {
            const current = LifeState.cachedState(request.characterId);
            const fenceOptions = Object.hasOwn(fence, 'fenceToken') ? { fenceToken: fence.fenceToken } : undefined;
            if (current?.phase === 'cold') await coordinator.acceptColdState(current, 500, fenceOptions);
            else coordinator.releaseFence?.(request.characterId, null, fence);
        }
    }
}

async function resolve(clanId, options) {
    const deadlineAt = options.deadlineAt ?? RealClock.now() + 100;
    const rows = await Database.fetchClanWarehouseItems(clanId);
    const preferred = new Set(options.preferredIds || []);
    const cursor = itemCursors.get(clanId) || 0;
    const stock = rows.filter((row) => Number(row.amount) > Number(row.reservedAmount || 0)
        && Policy.materialize(row)?.isWearable()).sort((a, b) =>
        Number(preferred.has(b.id)) - Number(preferred.has(a.id))
        || Number(a.id <= cursor) - Number(b.id <= cursor) || a.id - b.id).slice(0, 32);
    if (!stock.length) return { exchanged: 0 };
    const members = await Database.execute([`SELECT c.id, c.classId, c.level, c.name,
        l.phase, l.activity, l.partyId, l.statsJson, l.mindJson
        FROM characters c JOIN bot_life_state l ON l.characterId = c.id
        WHERE c.clanId = ? ORDER BY c.id`, [clanId]], 'clan-gear:members');
    const manager = invoke('GameServer/Bot/BotManager');
    const Goals = invoke('GameServer/Clan/ClanGoalService');
    let exchanged = 0;
    let inspected = 0;
    let pending = false;
    for (const item of stock) {
        if ((inspected > 0 && RealClock.now() >= deadlineAt) || exchanged >= 8) { pending = true; break; }
        let completed = true;
        const memberCursor = memberCursors.get(clanId);
        const memberStart = memberCursor?.itemId === item.id ? memberCursor.memberId : 0;
        const orderedMembers = [...members].sort((a, b) => Number(a.id <= memberStart) - Number(b.id <= memberStart) || a.id - b.id);
        for (const member of orderedMembers) {
            if (inspected > 0 && RealClock.now() >= deadlineAt) { completed = false; pending = true; break; }
            memberCursors.set(clanId, { itemId: item.id, memberId: member.id });
            const session = manager.findSessionById(Number(member.id));
            if (!['hot', 'cold'].includes(member.phase)) continue;
            if (Identity.isStaticService({ ...member, stats: Goals.memberStats(Number(member.id), member.statsJson, member.mindJson) })) continue;
            const inventory = member.phase === 'hot' && session?.actor?.backpack
                ? liveRows(session.actor) : await Database.fetchItems(member.id, 'clan_warehouse_equipment');
            inspected += 1;
            if (!Policy.plan(member, inventory, item)) continue;
            if (member.phase === 'hot' ? !available(session, clanId)
                : !['hunting', 'resting', 'grouped'].includes(member.activity) || !coldAvailable(member.id)) {
                // Retain only an actual compatible exchange awaiting its native
                // availability fence, rather than rediscovering all clans.
                pending = true;
                continue;
            }
            const actor = session?.actor;
            const request = {
                clanId, characterId: member.id, warehouseId: item.id, expectedPhase: member.phase,
                validateLive: (current, persisted) => session?.actor === actor && available(session, clanId)
                    && manager.findSessionById(Number(member.id)) === session
                    && Number(actor.fetchLevel()) === Number(current.level)
                    && Number(actor.fetchClassId()) === Number(current.classId)
                    && Policy.equipmentSignature(liveRows(actor)) === Policy.equipmentSignature(persisted)
            };
            const result = member.phase === 'hot'
                ? await LifeState.applyClanWarehouseExchange(request, (result) => publish(session, result))
                : await exchangeCold(request);
            if (result.ok) {
                exchanged += 1;
                if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info('ClanGear :: %s exchanged warehouse item %d, returned %s', member.name, item.selfId,
                    result.returned.map((old) => `${old.selfId}+${old.enchant}`).join(', ') || 'empty slot');
                break;
            }
            if (['member_busy', 'ownership_conflict'].includes(result.code || result.reason)) pending = true;
        }
        if (completed) {
            itemCursors.set(clanId, Number(item.id));
            memberCursors.delete(clanId);
        }
        await new Promise((resolve) => setImmediate(resolve));
    }
    return { exchanged, pending };
}

function resolveClan(clanId, options = {}) {
    const id = Number(clanId);
    if (running.has(id)) return running.get(id);
    const work = resolve(id, options).finally(() => running.delete(id));
    running.set(id, work);
    return work;
}

module.exports = { resolveClan, available, publish };
