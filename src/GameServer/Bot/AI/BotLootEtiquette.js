const { speech: botText } = require('./BotSpeechLanguage');
const DataCache = invoke('GameServer/DataCache');
const SpeckMath = invoke('GameServer/SpeckMath');
const BotSocialMemory = invoke('GameServer/Bot/AI/BotSocialMemory');
const BotEventJournal = invoke('GameServer/Bot/AI/BotEventJournal');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const BotEquipmentCompatibility = invoke('GameServer/Bot/AI/BotEquipmentCompatibility');
const BotWeaponCompatibility = invoke('GameServer/Bot/AI/BotWeaponCompatibility');

const ADENA_ID = 57;
const REQUEST_RANGE = 1600;
const REQUEST_TTL_MS = 180000;
const REQUEST_COOLDOWN_MS = 120000;
const PLAYER_REQUEST_COOLDOWN_MS = 90000;
const IGNORE_PENALTY_RANGE = REQUEST_RANGE * 1.5;
const MAX_PENDING_REQUESTS = 1;
const MIN_DEMAND_SCORE = 3;

function now() {
    return Date.now();
}

function isBotSession(session) {
    return session && (session.constructor.name === 'BotSession' || (session.accountId && String(session.accountId).startsWith('bot_')));
}

function actorName(session) {
    return session?.actor?.fetchName?.() || session?.accountId || 'unknown';
}

function actorDistance(a, b) {
    return new SpeckMath.Point3D(a.fetchLocX(), a.fetchLocY(), a.fetchLocZ())
        .distance(new SpeckMath.Point3D(b.fetchLocX(), b.fetchLocY(), b.fetchLocZ()));
}

function requestList(session) {
    if (!session.pendingLootRequests) {
        session.pendingLootRequests = [];
    }

    return session.pendingLootRequests;
}

function cleanup(session) {
    if (!session?.pendingLootRequests) return;
    const current = now();
    session.pendingLootRequests = session.pendingLootRequests.filter((request) => !request.fulfilled && request.expiresAt > current);
}

function removeRequest(playerSession, botSession, request) {
    if (playerSession?.pendingLootRequests) {
        playerSession.pendingLootRequests = playerSession.pendingLootRequests.filter((entry) => entry.id !== request.id);
    }

    if (botSession?.pendingLootRequests) {
        botSession.pendingLootRequests = botSession.pendingLootRequests.filter((entry) => entry.id !== request.id);
    }

    if (botSession?.lastLootRequest?.id === request.id) {
        botSession.lastLootRequest = null;
    }
}

function itemInfo(itemDetails, selfId) {
    const template = itemDetails.template || {};
    const kind = template.kind || '';
    const name = template.name || `item ${selfId}`;

    return {
        selfId,
        name,
        kind,
        price: Number(template.price || 0),
        rank: itemDetails.etc?.rank || 'none',
        pAtk: Number(itemDetails.stats?.pAtk || 0),
        mAtk: Number(itemDetails.stats?.mAtk || 0),
        stackable: !!itemDetails.etc?.stackable,
        weapon: kind.startsWith('Weapon.'),
        armor: kind.startsWith('Armor.'),
        material: kind === 'Other.Material',
        recipe: kind === 'Other.Recipe',
        shot: kind === 'Other.Shot',
        potion: kind === 'Other.Potion',
        scroll: kind === 'Other.Scroll',
        equipment: kind.startsWith('Weapon.') || kind.startsWith('Armor.'),
        consumable: !!itemDetails.etc?.consumable || kind.includes('Potion') || kind.includes('Shot')
    };
}

function isNotable(info, amount) {
    if (!info || info.selfId === ADENA_ID) return false;
    if (info.kind === 'Other.Arrow') return false;
    if (info.equipment) return true;
    if (info.price >= 75) return true;
    if (amount > 1 && info.price >= 10) return true;
    return false;
}

function addDemand(result, score, reason) {
    result.score += score;
    if (reason && !result.reasons.includes(reason)) {
        result.reasons.push(reason);
    }
}

function itemDemand(botSession, info) {
    const result = { score: 0, reasons: [] };
    const classId = botSession.actor.fetchClassId();
    const role = BotRoles.inferRole(botSession.actor);
    const name = info.name.toLowerCase();
    const weaponType = info.kind.replace('Weapon.', '');
    const armorType = info.kind.replace('Armor.', '');
    const casterRole = BotWeaponCompatibility.isCasterRole(role, classId);
    const casterWeapon = BotWeaponCompatibility.isCasterWeapon(info.kind, info.name, info.pAtk, info.mAtk);
    const armorKind = BotEquipmentCompatibility.armorKindFor(role, classId).replace('Armor.', '');
    const suitableWeapon = BotWeaponCompatibility.isSuitableWeapon(
        info.kind,
        info.name,
        info.pAtk,
        info.mAtk,
        role,
        classId
    );
    const currentWeapon = botSession.actor.backpack?.fetchEquippedWeapon?.();
    const candidateWeaponScore = BotWeaponCompatibility.scoreWeapon(info.pAtk, info.mAtk, role, classId);
    const currentWeaponScore = currentWeapon
        ? BotWeaponCompatibility.scoreWeapon(currentWeapon.fetchPAtk?.(), currentWeapon.fetchMAtk?.(), role, classId)
        : 0;
    const weaponUpgrade = candidateWeaponScore > currentWeaponScore;

    if (info.weapon) {
        if (role === 'archer' && suitableWeapon && weaponUpgrade && weaponType === 'Bow') addDemand(result, 6, 'archer weapon');
        else if (role === 'dagger' && suitableWeapon && weaponUpgrade && weaponType === 'Knife') addDemand(result, 6, 'dagger weapon');
        else if (BotWeaponCompatibility.isFistClass(classId) && suitableWeapon && weaponUpgrade && ['Fist', 'DualFist'].includes(weaponType)) addDemand(result, 6, 'fist weapon');
        else if (casterRole && casterWeapon && weaponUpgrade) addDemand(result, 6, 'caster weapon');
        else if (role === 'tank' && suitableWeapon && weaponUpgrade && ['Sword', 'Blunt'].includes(weaponType)) addDemand(result, 4, 'frontline weapon');
        else if (!casterRole && suitableWeapon && weaponUpgrade && ['Knife', 'Sword', 'GreatSword', 'Pole', 'Blunt', 'Dual'].includes(weaponType)) addDemand(result, 4, 'damage weapon');
    }

    if (info.armor) {
        if (armorType === 'Shield' && BotEquipmentCompatibility.usesShield(role, classId)) {
            addDemand(result, role === 'tank' ? 6 : 4, role === 'tank' ? 'tank gear' : 'combat gear');
        } else if ([armorKind, 'Wear', 'Jewel'].includes(armorType)) {
            addDemand(result, role === 'tank' ? 6 : 4, casterRole ? 'caster gear' : 'combat gear');
        }
    }

    if (info.shot) {
        if (name.includes('spiritshot') && casterRole) addDemand(result, 5, 'caster shots');
        else if (name.includes('soulshot') && !casterRole) addDemand(result, 4, 'weapon shots');
    }

    if (info.potion && (role === 'healer' || role === 'buffer' || role === 'tank')) {
        addDemand(result, 3, 'survival supplies');
    }

    if (info.scroll && name.includes('enchant')) {
        addDemand(result, 3, 'enchant scroll');
    }

    if (info.price >= 250000) addDemand(result, 3, 'valuable drop');
    else if (info.price >= 10000) addDemand(result, 1, 'valuable drop');

    return {
        ...result,
        reason: result.reasons[0] || 'useful item'
    };
}

function findCandidate(playerSession, npc, info) {
    const BotManager = invoke('GameServer/Bot/BotManager');
    const current = now();

    cleanup(playerSession);

    const existingRequests = requestList(playerSession);
    if (existingRequests.length >= MAX_PENDING_REQUESTS) return null;
    if (current - (playerSession.lastLootRequestAt || 0) < PLAYER_REQUEST_COOLDOWN_MS) return null;

    return BotManager.sessions
        .filter((botSession) => (
            botSession.actor &&
            botSession.followPlayerSession === playerSession &&
            botSession.partyCompanion === true &&
            botSession.plan !== 'merchant' &&
            actorDistance(botSession.actor, npc) <= REQUEST_RANGE &&
            current - (botSession.lastLootRequestAt || 0) >= REQUEST_COOLDOWN_MS &&
            !existingRequests.some((request) => request.botId === botSession.actor.fetchId() && request.selfId === info.selfId)
        ))
        .map((botSession) => ({
            botSession,
            demand: itemDemand(botSession, info)
        }))
        .filter((entry) => entry.demand.score >= MIN_DEMAND_SCORE)
        .sort((a, b) => b.demand.score - a.demand.score)[0] || null;
}

function shouldRecordIgnoredRequest(request) {
    if (!request.playerSession?.actor || !request.botSession?.actor) return false;
    if (request.botSession.followPlayerSession !== request.playerSession) return false;
    if (request.botSession.partyCompanion !== true) return false;
    if (request.botSession.actor.isDead?.() || request.botSession.actor.state?.fetchDead?.()) return false;

    return actorDistance(request.playerSession.actor, request.botSession.actor) <= IGNORE_PENALTY_RANGE;
}

function expireRequest(request) {
    setTimeout(() => {
        if (request.fulfilled) return;

        request.fulfilled = true;
        removeRequest(request.playerSession, request.botSession, request);
        if (shouldRecordIgnoredRequest(request)) {
            BotSocialMemory.recordEvent(
                request.playerSession,
                request.botSession,
                'ignored_loot_request',
                `${request.amount} ${request.itemName}`
            );
            if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info("BotLoot :: %s ignored %s request from %s", actorName(request.playerSession), request.itemName, actorName(request.botSession));
        } else {
            if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info("BotLoot :: %s request for %s expired without social penalty", actorName(request.botSession), request.itemName);
        }
    }, REQUEST_TTL_MS);
}

const BotLootEtiquette = {
    itemDemand,
    shouldRecordIgnoredRequest,

    observeDrop(playerSession, npc, selfId, amount) {
        if (!playerSession?.actor || isBotSession(playerSession) || !npc || selfId === ADENA_ID) {
            return;
        }

        DataCache.fetchItemFromSelfId(selfId, (itemDetails) => {
            const info = itemInfo(itemDetails, selfId);
            if (!isNotable(info, amount)) return;

            const candidate = findCandidate(playerSession, npc, info);
            if (!candidate) return;

            const current = now();
            const { botSession, demand } = candidate;
            const request = {
                id: `${current}:${playerSession.actor.fetchId()}:${botSession.actor.fetchId()}:${selfId}`,
                playerSession,
                botSession,
                playerId: playerSession.actor.fetchId(),
                botId: botSession.actor.fetchId(),
                selfId,
                itemName: info.name,
                amount,
                reason: demand.reason,
                demandScore: demand.score,
                requestedAt: current,
                expiresAt: current + REQUEST_TTL_MS,
                fulfilled: false
            };

            requestList(playerSession).push(request);
            requestList(botSession).push(request);
            botSession.lastLootRequest = {
                id: request.id,
                playerName: actorName(playerSession),
                itemName: request.itemName,
                amount,
                reason: request.reason,
                requestedAt: current,
                expiresAt: request.expiresAt
            };
            botSession.lastLootRequestAt = current;
            playerSession.lastLootRequestAt = current;

            BotEventJournal.record({
                playerId: playerSession.actor.fetchId(),
                botId: botSession.actor.fetchId(),
                eventType: 'loot_request',
                summary: `${botSession.actor.fetchName?.() || 'Bot'} asked for ${amount} ${info.name}.`,
                weight: 3,
                dedupeKey: `loot:${botSession.actor.fetchId()}:${selfId}`,
                coalesceWindowMs: REQUEST_TTL_MS,
                meta: { itemId: selfId, amount, reason: demand.reason }
            });

            const BotManager = invoke('GameServer/Bot/BotManager');
            BotManager.botTell(botSession, playerSession, botText("If you don't need {0}, could you trade it to me? I can use it for {1}.", info.name, botText(request.reason)));
            if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info("BotLoot :: %s requested %d %s from %s (%s, score %d)", actorName(botSession), amount, info.name, actorName(playerSession), request.reason, demand.score);
            expireRequest(request);
        });
    },

    resolveTrade(playerSession, botSession, movedItems) {
        if (!playerSession?.pendingLootRequests || !botSession?.actor || !movedItems?.length) {
            return null;
        }

        cleanup(playerSession);
        cleanup(botSession);

        const request = playerSession.pendingLootRequests.find((entry) => (
            !entry.fulfilled &&
            entry.botId === botSession.actor.fetchId() &&
            movedItems.some((item) => item.selfId === entry.selfId && item.count > 0)
        ));

        if (!request) return null;

        request.fulfilled = true;
        removeRequest(playerSession, botSession, request);
        BotEventJournal.record({
            playerId: playerSession.actor?.fetchId?.(),
            botId: botSession.actor?.fetchId?.(),
            eventType: 'loot_received',
            summary: `${botSession.actor?.fetchName?.() || 'Bot'} received ${request.amount} ${request.itemName}.`,
            weight: 4,
            dedupeKey: `loot_received:${botSession.actor?.fetchId?.()}:${request.selfId}`,
            coalesceWindowMs: 30000,
            meta: { itemId: request.selfId, amount: request.amount }
        });
        if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info("BotLoot :: %s fulfilled %s request from %s", actorName(playerSession), request.itemName, actorName(botSession));
        return request;
    }
};

module.exports = BotLootEtiquette;
