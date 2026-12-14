const addon = require('../../../NativeAddon').createRequiredLoader([
    'botLootEtiquetteConstants', 'botLootEtiquetteItemInfo', 'botLootEtiquetteIsNotable',
    'botLootEtiquetteItemDemand', 'botLootEtiquetteCanPlayerReceiveRequest',
    'botLootEtiquetteIsCandidateEligible', 'botLootEtiquettePickBestCandidate',
    'botLootEtiquetteShouldRecordIgnoredRequest', 'botLootEtiquetteMatchTradeRequest'
])();
const { speech: botText } = require('./BotSpeechLanguage');
const DataCache = invoke('GameServer/DataCache');
const BotSocialMemory = invoke('GameServer/Bot/AI/BotSocialMemory');
const BotEventJournal = invoke('GameServer/Bot/AI/BotEventJournal');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const BotEquipmentCompatibility = invoke('GameServer/Bot/AI/BotEquipmentCompatibility');
const BotWeaponCompatibility = invoke('GameServer/Bot/AI/BotWeaponCompatibility');

const C = addon.botLootEtiquetteConstants();
const actorName = (s) => s?.actor?.fetchName?.() || s?.accountId || 'unknown';
const requestList = (s) => (s.pendingLootRequests ||= []);
const reqSnap = (list) => list.map((r) => ({
    botId: Number(r.botId), selfId: Math.trunc(Number(r.selfId)) || 0, expiresAt: Number(r.expiresAt), fulfilled: !!r.fulfilled
}));

function cleanup(session) {
    if (!session?.pendingLootRequests) return;
    const current = Date.now();
    session.pendingLootRequests = session.pendingLootRequests.filter((r) => !r.fulfilled && r.expiresAt > current);
}

function removeRequest(playerSession, botSession, request) {
    if (playerSession?.pendingLootRequests) {
        playerSession.pendingLootRequests = playerSession.pendingLootRequests.filter((e) => e.id !== request.id);
    }
    if (botSession?.pendingLootRequests) {
        botSession.pendingLootRequests = botSession.pendingLootRequests.filter((e) => e.id !== request.id);
    }
    if (botSession?.lastLootRequest?.id === request.id) botSession.lastLootRequest = null;
}

function itemDemand(botSession, info) {
    const classId = botSession.actor.fetchClassId();
    const role = BotRoles.inferRole(botSession.actor);
    const currentWeapon = botSession.actor.backpack?.fetchEquippedWeapon?.();
    return addon.botLootEtiquetteItemDemand({
        role: String(role || ''),
        casterRole: BotWeaponCompatibility.isCasterRole(role, classId),
        casterWeapon: BotWeaponCompatibility.isCasterWeapon(info.kind, info.name, info.pAtk, info.mAtk),
        armorKind: String(BotEquipmentCompatibility.armorKindFor(role, classId) || ''),
        suitableWeapon: BotWeaponCompatibility.isSuitableWeapon(info.kind, info.name, info.pAtk, info.mAtk, role, classId),
        isFistClass: BotWeaponCompatibility.isFistClass(classId),
        usesShield: BotEquipmentCompatibility.usesShield(role, classId),
        candidateWeaponScore: BotWeaponCompatibility.scoreWeapon(info.pAtk, info.mAtk, role, classId),
        currentWeaponScore: currentWeapon
            ? BotWeaponCompatibility.scoreWeapon(currentWeapon.fetchPAtk?.(), currentWeapon.fetchMAtk?.(), role, classId)
            : 0,
        itemName: String(info.name || ''),
        itemKind: String(info.kind || ''),
        price: Number(info.price || 0),
        weapon: !!info.weapon,
        armor: !!info.armor,
        shot: !!info.shot,
        potion: !!info.potion,
        scroll: !!info.scroll
    });
}

function findCandidate(playerSession, npc, info) {
    const BotManager = invoke('GameServer/Bot/BotManager');
    const current = Date.now();
    cleanup(playerSession);
    const existing = reqSnap(requestList(playerSession));
    if (!addon.botLootEtiquetteCanPlayerReceiveRequest(existing, Number(playerSession.lastLootRequestAt || 0), current)) {
        return null;
    }
    const nx = Number(npc.fetchLocX()), ny = Number(npc.fetchLocY()), nz = Number(npc.fetchLocZ());
    const eligible = BotManager.sessions.filter((b) => b.actor
        && b.followPlayerSession === playerSession
        && b.partyCompanion === true
        && b.plan !== 'merchant'
        && addon.botLootEtiquetteIsCandidateEligible(
            Number(b.actor.fetchId()), info.selfId, Number(b.lastLootRequestAt || 0), current,
            Number(b.actor.fetchLocX()), Number(b.actor.fetchLocY()), Number(b.actor.fetchLocZ()),
            nx, ny, nz, existing
        ));
    if (!eligible.length) return null;
    const entries = eligible.map((botSession) => ({ botSession, demand: itemDemand(botSession, info) }));
    const bestIdx = addon.botLootEtiquettePickBestCandidate(entries.map((e) => e.demand.score));
    return bestIdx === null || bestIdx === undefined ? null : entries[bestIdx];
}

function shouldRecordIgnoredRequest(request) {
    const p = request.playerSession?.actor, b = request.botSession?.actor;
    const valid = Boolean(p && b);
    return addon.botLootEtiquetteShouldRecordIgnoredRequest(
        valid,
        valid && request.botSession.followPlayerSession === request.playerSession,
        valid && request.botSession.partyCompanion === true,
        valid && Boolean(b.isDead?.() || b.state?.fetchDead?.()),
        valid ? Number(p.fetchLocX()) : 0, valid ? Number(p.fetchLocY()) : 0, valid ? Number(p.fetchLocZ()) : 0,
        valid ? Number(b.fetchLocX()) : 0, valid ? Number(b.fetchLocY()) : 0, valid ? Number(b.fetchLocZ()) : 0
    );
}

function expireRequest(request) {
    setTimeout(() => {
        if (request.fulfilled) return;
        request.fulfilled = true;
        removeRequest(request.playerSession, request.botSession, request);
        const diag = invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true;
        if (shouldRecordIgnoredRequest(request)) {
            BotSocialMemory.recordEvent(request.playerSession, request.botSession, 'ignored_loot_request', `${request.amount} ${request.itemName}`);
            if (diag) console.info('BotLoot :: %s ignored %s request from %s', actorName(request.playerSession), request.itemName, actorName(request.botSession));
        } else if (diag) {
            console.info('BotLoot :: %s request for %s expired without social penalty', actorName(request.botSession), request.itemName);
        }
    }, C.requestTtlMs);
}

const BotLootEtiquette = {
    itemDemand,
    shouldRecordIgnoredRequest,

    observeDrop(playerSession, npc, selfId, amount) {
        const isBot = playerSession && (playerSession.constructor.name === 'BotSession'
            || (playerSession.accountId && String(playerSession.accountId).startsWith('bot_')));
        const itemSelfId = Number(selfId);
        if (!playerSession?.actor || isBot || !npc || !Number.isFinite(itemSelfId) || itemSelfId === C.adenaId) return;
        const cleanId = Math.trunc(itemSelfId);

        DataCache.fetchItemFromSelfId(cleanId, (itemDetails) => {
            const t = itemDetails.template || {};
            const info = addon.botLootEtiquetteItemInfo(
                cleanId, t.name ? String(t.name) : null, t.kind ? String(t.kind) : null,
                Number(t.price || 0), itemDetails.etc?.rank ? String(itemDetails.etc.rank) : null,
                Number(itemDetails.stats?.pAtk || 0), Number(itemDetails.stats?.mAtk || 0),
                !!itemDetails.etc?.stackable, !!itemDetails.etc?.consumable
            );
            if (!addon.botLootEtiquetteIsNotable(info.selfId, info.kind, info.equipment, info.price, Number(amount))) return;
            const candidate = findCandidate(playerSession, npc, info);
            if (!candidate) return;

            const current = Date.now(), { botSession, demand } = candidate;
            const playerId = playerSession.actor.fetchId(), botId = botSession.actor.fetchId();
            const request = {
                id: `${current}:${playerId}:${botId}:${selfId}`,
                playerSession, botSession, playerId, botId, selfId,
                itemName: info.name, amount, reason: demand.reason, demandScore: demand.score,
                requestedAt: current, expiresAt: current + C.requestTtlMs, fulfilled: false
            };
            requestList(playerSession).push(request);
            requestList(botSession).push(request);
            botSession.lastLootRequest = {
                id: request.id, playerName: actorName(playerSession), itemName: request.itemName,
                amount, reason: request.reason, requestedAt: current, expiresAt: request.expiresAt
            };
            botSession.lastLootRequestAt = current;
            playerSession.lastLootRequestAt = current;

            BotEventJournal.record({
                playerId, botId, eventType: 'loot_request',
                summary: `${botSession.actor.fetchName?.() || 'Bot'} asked for ${amount} ${info.name}.`,
                weight: 3, dedupeKey: `loot:${botId}:${selfId}`, coalesceWindowMs: C.requestTtlMs,
                meta: { itemId: selfId, amount, reason: demand.reason }
            });
            invoke('GameServer/Bot/BotManager').botTell(botSession, playerSession,
                botText("If you don't need {0}, could you trade it to me? I can use it for {1}.", info.name, botText(request.reason)));
            if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) {
                console.info('BotLoot :: %s requested %d %s from %s (%s, score %d)', actorName(botSession), amount, info.name, actorName(playerSession), request.reason, demand.score);
            }
            expireRequest(request);
        });
    },

    resolveTrade(playerSession, botSession, movedItems) {
        if (!playerSession?.pendingLootRequests || !botSession?.actor || !movedItems?.length) return null;
        cleanup(playerSession);
        cleanup(botSession);
        const idx = addon.botLootEtiquetteMatchTradeRequest(
            reqSnap(playerSession.pendingLootRequests),
            Number(botSession.actor.fetchId()),
            movedItems.map((m) => ({ selfId: Math.trunc(Number(m.selfId)) || 0, count: Number(m.count) })),
            Date.now()
        );
        if (idx === null || idx === undefined) return null;
        const request = playerSession.pendingLootRequests[idx];
        request.fulfilled = true;
        removeRequest(playerSession, botSession, request);
        BotEventJournal.record({
            playerId: playerSession.actor?.fetchId?.(), botId: botSession.actor?.fetchId?.(),
            eventType: 'loot_received',
            summary: `${botSession.actor?.fetchName?.() || 'Bot'} received ${request.amount} ${request.itemName}.`,
            weight: 4, dedupeKey: `loot_received:${botSession.actor?.fetchId?.()}:${request.selfId}`,
            coalesceWindowMs: 30000, meta: { itemId: request.selfId, amount: request.amount }
        });
        if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) {
            console.info('BotLoot :: %s fulfilled %s request from %s', actorName(playerSession), request.itemName, actorName(botSession));
        }
        return request;
    }
};

module.exports = BotLootEtiquette;
