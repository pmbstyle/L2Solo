const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanPartyConstants', 'botAiPlanPartyNormalizeDistribution', 'botAiPlanPartyApplySettingsPatch',
    'botAiPlanPartyShouldClearPuller', 'botAiPlanPartyHasCapacity', 'botAiPlanPartyCanAttachRoster',
    'botAiPlanPartyShouldUpdateMember', 'botAiPlanPartyPositionChanged', 'botAiPlanPartyRoleFormationSlot',
    'botAiPlanPartyFormationPosition', 'botAiPlanPartyFormationTarget', 'botAiPlanPartyEvalRegroup',
    'botAiPlanPartyPlanRegroup', 'botAiPlanPartyPlanHold', 'botAiPlanPartyAdenaAllocations',
    'botAiPlanPartyResolveLoot', 'botAiPlanPartySelectAvailableLoot', 'botAiPlanPartyRankGroundLootPickers',
    'botAiPlanPartyPickupNeedsAttention', 'botAiPlanPartyEvalPickupStep'
])();
const FailureLog = require('../../../FailureLog');
const posture = invoke('GameServer/Actor/Generics/Posture');
const refreshPartyMemberships = require('../../World/PartyMembershipPublication');
const ServerResponse = invoke('GameServer/Network/Response');
const PartyAwareness = invoke('GameServer/Bot/AI/PartyAwareness');
const PartyCombatState = invoke('GameServer/Bot/AI/PartyCombatState');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const BotEventJournal = invoke('GameServer/Bot/AI/BotEventJournal');
const Karma = invoke('GameServer/Karma');
const GroundItems = require('../../World/GroundItems');

const C = addon.botAiPlanPartyConstants();
const DEFAULT_PARTY_DISTRIBUTION = C.defaultPartyDistribution;
const PARTY_LOOT_RADIUS = C.partyLootRadius;
const PARTY_GROUND_LOOT_LEASH_RADIUS = C.partyGroundLootLeashRadius;
const GROUND_LOOT_SCAN_INTERVAL_MS = C.groundLootScanIntervalMs;
const MAX_PARTY_MEMBERS = C.maxPartyMembers;
const MAX_COMPANIONS = C.maxCompanions;
const DEFAULT_PARTY_SETTINGS = { ...C.defaultSettings, pullerId: C.defaultSettings.pullerId ?? null };
const capacityReservations = new WeakMap();

const world = () => invoke('GameServer/World/World');
const hasOwn = (object, key) => Object.prototype.hasOwnProperty.call(object || {}, key);
const botSessions = () => invoke('GameServer/Bot/BotManager').sessions || [];
const isAliveOnline = (session) => session?.actor && session.actor.fetchIsOnline?.() === true && !session.actor.isDead?.();

const toRustSettings = (s) => ({
    distribution: Number(s.distribution ?? DEFAULT_PARTY_DISTRIBUTION),
    movementMode: String(s.movementMode || 'follow'),
    combatMode: String(s.combatMode || 'assist'),
    pullMode: String(s.pullMode || 'auto'),
    pullerId: s.pullerId != null ? Number(s.pullerId) : undefined,
    lootPickupEnabled: s.lootPickupEnabled !== false,
    itemLastLootIndex: Number(s.itemLastLootIndex ?? -1)
});

function normalizeDistribution(distribution) {
    if (distribution === undefined || distribution === null) return DEFAULT_PARTY_DISTRIBUTION;
    const value = Number(distribution);
    return addon.botAiPlanPartyNormalizeDistribution(Number.isFinite(value) ? value : undefined);
}

function settingsForLeader(leaderSession) {
    const group = leaderSession?.clanCommandParty;
    if (group?.active) {
        group.settings ||= { ...DEFAULT_PARTY_SETTINGS, pullMode: 'off' };
        const main = settingsForLeader(group.commander);
        group.settings.distribution = main.distribution;
        group.settings.lootPickupEnabled = main.lootPickupEnabled;
        group.settings.combatMode = main.combatMode;
        return group.settings;
    }
    if (!leaderSession) return { ...DEFAULT_PARTY_SETTINGS };
    leaderSession.partyCompanionSettings ||= { ...DEFAULT_PARTY_SETTINGS };
    for (const key of Object.keys(DEFAULT_PARTY_SETTINGS)) {
        if (!hasOwn(leaderSession.partyCompanionSettings, key)) leaderSession.partyCompanionSettings[key] = DEFAULT_PARTY_SETTINGS[key];
    }
    return leaderSession.partyCompanionSettings;
}

const getSettings = (leaderSession) => ({ ...settingsForLeader(leaderSession) });

function recordPartyJournal(playerId, botId, eventType, summary, weight, dedupeKey, meta, coalesceWindowMs = 5000) {
    const payload = { playerId, botId, eventType, summary, weight, dedupeKey, meta };
    if (coalesceWindowMs != null) payload.coalesceWindowMs = coalesceWindowMs;
    BotEventJournal.record(payload);
}

function updateSettings(leaderSession, patch = {}) {
    const settings = settingsForLeader(leaderSession);
    const patched = addon.botAiPlanPartyApplySettingsPatch(toRustSettings(settings), {
        distribution: patch.distribution !== undefined && patch.distribution !== null ? Number(patch.distribution) : undefined,
        movementMode: typeof patch.movementMode === 'string' ? patch.movementMode : undefined,
        combatMode: typeof patch.combatMode === 'string' ? patch.combatMode : undefined,
        pullMode: typeof patch.pullMode === 'string' ? patch.pullMode : undefined,
        hasPullerId: patch.pullerId !== undefined,
        pullerId: patch.pullerId != null ? Number(patch.pullerId) : undefined,
        lootPickupEnabled: typeof patch.lootPickupEnabled === 'boolean' ? patch.lootPickupEnabled : undefined,
        itemLastLootIndex: patch.itemLastLootIndex !== undefined && patch.itemLastLootIndex !== null ? Number(patch.itemLastLootIndex) : undefined
    });
    Object.assign(settings, patched, { pullerId: patched.pullerId ?? null });
    const next = getSettings(leaderSession);
    const leaderId = leaderSession?.actor?.fetchId?.(), leaderName = leaderSession?.actor?.fetchName?.() || 'Leader';
    const dedupeKey = `policy:${leaderId}:${JSON.stringify(patch)}`;
    membersForLeader(leaderSession).forEach((companionSession) => {
        companionSession.autoTaunt = next.pullMode !== 'off';
        if (next.lootPickupEnabled === false) cancelGroundPickup(companionSession);
        recordPartyJournal(leaderId, companionSession.actor?.fetchId?.(), 'policy_change',
            `${leaderName} changed party policy for ${companionSession.actor?.fetchName?.() || 'the companion'}.`,
            2, dedupeKey, { patch, settings: next }, 15000);
    });
    if (hasOwn(patch, 'lootPickupEnabled')) {
        leaderSession.lastGroundLootScanAt = 0;
        invoke('GameServer/Bot/AI/ClanCommandParty').syncLoot(leaderSession);
    }
    return next;
}

const distributionForLeader = (leaderSession) => normalizeDistribution(settingsForLeader(leaderSession).distribution);

function setDistribution(leaderSession, distribution) {
    const settings = settingsForLeader(leaderSession);
    const next = normalizeDistribution(distribution);
    if (settings.distribution !== next) {
        settings.distribution = next;
        // Turn order is meaningful only for the currently selected rule.
        settings.itemLastLootIndex = -1;
        for (const group of leaderSession.commandParties?.values() || []) {
            if (group.settings) group.settings.itemLastLootIndex = -1;
        }
        const leaderId = leaderSession?.actor?.fetchId?.(), leaderName = leaderSession?.actor?.fetchName?.() || 'Leader';
        const dedupeKey = `distribution:${leaderId}:${next}`;
        membersForLeader(leaderSession).forEach((companionSession) => {
            recordPartyJournal(leaderId, companionSession.actor?.fetchId?.(), 'policy_change',
                `${leaderName} changed loot distribution to ${next}.`, 2, dedupeKey, { distribution: next }, 15000);
        });
    }
    return settings.distribution;
}

// A companion with karma does not follow the player into a town (peace zone).
function staysOutOfTown(companion, destination) {
    return Karma.closesTowns(companion?.fetchKarma?.())
        && utils.isInPeaceZone(Number(destination?.locX), Number(destination?.locY), destination?.locZ);
}

const isActiveCompanion = (session, leaderSession) => !!(session && session.actor && session.followPlayerSession === leaderSession && session.partyCompanion === true);

function distance2d(a, b) {
    const dx = a.fetchLocX() - b.fetchLocX(), dy = a.fetchLocY() - b.fetchLocY();
    return Math.sqrt((dx * dx) + (dy * dy));
}

function partyLeaderSession(session) {
    if (session?.hotBackgroundPartyId) return invoke('GameServer/Bot/AI/HotBackgroundParty').leader(session);
    if (session?.partyCompanion === true && session.followPlayerSession) return session.followPlayerSession;
    return session;
}

function membersForLeader(leaderSession) {
    if (!leaderSession) return [];
    const group = leaderSession.clanCommandParty;
    if (group?.active) return invoke('GameServer/Bot/AI/ClanCommandParty').roster(group).filter(s => s !== group.owner);
    if (leaderSession.hotBackgroundPartyId) return invoke('GameServer/Bot/AI/HotBackgroundParty').partyRoster(leaderSession).filter(s => s !== leaderSession);
    return botSessions().filter((session) => isActiveCompanion(session, leaderSession));
}

function reservationsForLeader(leaderSession, create = false) {
    if (!leaderSession || (typeof leaderSession !== 'object' && typeof leaderSession !== 'function')) return null;
    let reservations = capacityReservations.get(leaderSession);
    if (!reservations && create) { reservations = new Set(); capacityReservations.set(leaderSession, reservations); }
    return reservations || null;
}

function hasCapacity(leaderSession, companionSession = null, reservation = companionSession) {
    const reservations = reservationsForLeader(leaderSession), group = leaderSession?.clanCommandParty;
    const isCommand = Boolean(group?.active);
    return addon.botAiPlanPartyHasCapacity(
        isActiveCompanion(companionSession, leaderSession), Boolean(reservation && reservations?.has(reservation)),
        isCommand, isCommand ? Number(group.members.size) : membersForLeader(leaderSession).length, Number(reservations?.size || 0)
    );
}

function reserveCapacity(leaderSession, reservation) {
    if (!reservation) return false;
    const reservations = reservationsForLeader(leaderSession, true);
    if (reservations.has(reservation)) return true;
    if (!hasCapacity(leaderSession, null, null)) return false;
    reservations.add(reservation);
    return true;
}

function releaseCapacity(leaderSession, reservation) {
    const reservations = reservationsForLeader(leaderSession);
    if (!reservations || !reservation) return false;
    const released = reservations.delete(reservation);
    if (reservations.size === 0) capacityReservations.delete(leaderSession);
    return released;
}

function lootMembersForLeader(leaderSession, target) {
    const members = [leaderSession, ...membersForLeader(leaderSession)].filter(isAliveOnline);
    if (!target?.fetchLocX || !target?.fetchLocY) return members;
    return members.filter((m) => m.actor?.fetchLocX && distance2d(m.actor, target) <= PARTY_LOOT_RADIUS);
}

function canPickupLoot(session) {
    if (!session?.partyCompanion && !autonomousLootBot(session)) return true;
    return settingsForLeader(partyLeaderSession(session)).lootPickupEnabled !== false;
}

function cancelGroundPickup(session) {
    const actor = session?.actor;
    if (!actor) return;
    if (session.partyGroundPickupInProgress || actor.storedPickup) {
        if (!actor.state?.fetchCasts?.()) actor.automation?.abortAll?.(actor);
        actor.state?.setPickinUp?.(false);
    }
    session.partyGroundPickupAttempt = Number(session.partyGroundPickupAttempt || 0) + 1;
    session.partyGroundPickupQueue = [];
    session.partyGroundPickupInProgress = false;
    session.partyGroundPickupRun = null;
    delete actor.storedPickup;
}

const groundPickupRunning = (session) => session?.partyGroundPickupRun != null
    && Number(session.actor?.automation?.pickupGeneration || 0) === session.partyGroundPickupRun;

const collectingGroundLoot = (session) => !!session?.partyGroundPickupInProgress && isAliveOnline(session)
    && (session.partyGroundPickupRun == null || groundPickupRunning(session));

function canPickGroundLoot(session, leaderSession, item) {
    const actor = session?.actor;
    if (!canPickupLoot(session)) return false;
    if (!(isActiveCompanion(session, leaderSession) || autonomousLootBot(session)
        && partyLeaderSession(session) === leaderSession) || !isAliveOnline(session)) return false;
    if (['getting_buffed', 'shopping', 'merchant'].includes(session.plan)) return false;
    const pullState = leaderSession?.partyPullState || {};
    if (['approach', 'aggro', 'return'].includes(pullState.phase)
        && Number(actor?.fetchId?.()) === Number(pullState.pullerId || 0)) return false;
    // Companion pickup uses the server-side queue; clear stale client storedPickup state.
    if (actor?.storedPickup) delete actor.storedPickup;
    return distance2d(actor, item) <= PARTY_GROUND_LOOT_LEASH_RADIUS;
}

const reachesGroundLoot = (session, item) => invoke('GameServer/Automation').pickupRun(session.actor, item).inReach;
const autonomousLootBot = (session) => !!session && !session.partyCompanion && (session.hotBackgroundPartyId
    || session.botSession === true || String(session.accountId || '').startsWith('bot_'));

function groundLootPickers(leaderSession) {
    const group = leaderSession?.clanCommandParty;
    if (group?.active) return invoke('GameServer/Bot/AI/ClanCommandParty').roster(group);
    return [...(autonomousLootBot(leaderSession) ? [leaderSession] : []), ...membersForLeader(leaderSession)];
}

const groundLootOwnerId = (session) => partyLeaderSession(session)?.clanCommandParty?.lootLeaderId
    || Number(partyLeaderSession(session)?.actor?.fetchId?.() || 0);
const groundLootOwnerKey = (session) => partyLeaderSession(session)?.clanCommandParty?.lootKey || groundLootOwnerId(session);
const isOwnedPartyGroundLoot = (leaderSession, item) => { const owner = groundLootOwnerKey(leaderSession); return !!owner && GroundItems.ownerOf(item) === owner; };
const ownedGroundLoot = (leaderSession) => GroundItems.ownedBy(world().items, groundLootOwnerKey(leaderSession));
const isInsidePartyGroundLootLeash = (leaderSession, item) => {
    const anchor = leaderSession?.clanCommandParty?.active ? leaderSession.clanCommandParty.commander.actor : leaderSession?.actor;
    return !!anchor && distance2d(anchor, item) <= PARTY_GROUND_LOOT_LEASH_RADIUS;
};
const partyCombatInProgress = (leaderSession) => PartyCombatState.isActive(leaderSession, { ignoreTravellingPuller: true });
const canLootDuringCombat = (session, leaderSession, item) => invoke('GameServer/Bot/AI/PartyCombatLootPolicy')
    .allowed(session, leaderSession, item, [leaderSession, ...membersForLeader(leaderSession)]);

function pickupContext(session, leaderSession, now) {
    const actor = session?.actor, pull = leaderSession?.partyPullState || {};
    const actorCasts = !!actor?.state?.fetchCasts?.();
    const pendingSupportCastExpiresAt = Number(session?.pendingSupportCast?.expiresAt || 0);
    const anyMemberDead = [leaderSession, ...membersForLeader(leaderSession)].some((m) => m?.actor?.isDead?.());
    const plan = String(session?.plan || '');
    const actorId = Number(actor?.fetchId?.() || 0);
    const pullPhase = String(pull.phase || '');
    const pullerId = Number(pull.pullerId || 0);
    const earlyAttention = !!session?.pvpDefense || !!actor?.isDead?.() || actorCasts
        || !!session?.pendingSupportApproach || pendingSupportCastExpiresAt > now
        || anyMemberDead || ['getting_buffed', 'shopping', 'merchant'].includes(plan);
    return {
        actorCasts, pendingSupportCastExpiresAt, now, anyMemberDead, plan, actorId, pullPhase, pullerId,
        inCombat: earlyAttention ? false : (partyCombatInProgress(leaderSession) || hasCampThreat(leaderSession))
    };
}

function groundPickupNeedsAttention(session, leaderSession, item, now = Date.now(), ctx = pickupContext(session, leaderSession, now)) {
    return addon.botAiPlanPartyPickupNeedsAttention({
        pvpDefense: !!session.pvpDefense, actorDead: !!session.actor?.isDead?.(), actorCasts: ctx.actorCasts,
        pendingSupportApproach: !!session.pendingSupportApproach, pendingSupportCastExpiresAt: ctx.pendingSupportCastExpiresAt,
        now, anyMemberDead: ctx.anyMemberDead, plan: ctx.plan, actorId: ctx.actorId,
        pullPhase: ctx.pullPhase, pullerId: ctx.pullerId,
        partyCombatActive: ctx.inCombat, campThreat: false,
        canLootDuringCombat: canLootDuringCombat(session, leaderSession, item)
    });
}

function queuedGroundLootIds(leaderSession) {
    return new Set(groundLootPickers(leaderSession).flatMap((m) => m.partyGroundPickupQueue || []).map((e) => Number(e?.id || 0)).filter(Boolean));
}

function lootBagsKey(leaderSession) {
    return [leaderSession, ...membersForLeader(leaderSession)].map(member => {
        const bp = member?.actor?.backpack;
        return `${bp?.fetchItems?.().length}:${bp?.fetchTotalLoad?.()}:${member?.actor?.fetchMaxLoad?.()}`;
    }).join('|');
}

function availableGroundLoot(leaderSession) {
    const anchor = leaderSession?.clanCommandParty?.active ? leaderSession.clanCommandParty.commander.actor : leaderSession?.actor;
    if (!anchor) return [];
    const membersXy = [leaderSession, ...membersForLeader(leaderSession)].filter(isAliveOnline)
        .map((m) => ({ locX: Number(m.actor.fetchLocX()), locY: Number(m.actor.fetchLocY()) }));
    const queuedIds = queuedGroundLootIds(leaderSession);
    const owned = [...ownedGroundLoot(leaderSession)].filter((item) => item?.fetchId && item?.fetchLocX && item?.fetchLocY);
    let bags;
    const selected = addon.botAiPlanPartySelectAvailableLoot(Number(anchor.fetchLocX()), Number(anchor.fetchLocY()), membersXy,
        owned.map((item) => {
            const id = Number(item.fetchId());
            return {
                id, locX: Number(item.fetchLocX()), locY: Number(item.fetchLocY()), queued: queuedIds.has(id),
                refusedForCurrentBags: item.partyLootRefusedBags !== undefined && item.partyLootRefusedBags === (bags ??= lootBagsKey(leaderSession))
            };
        }));
    return selected.map((idx) => owned[idx]);
}

function hasCampThreat(leaderSession) {
    if (!world().user?.sessions) return false;
    const threat = PartyAwareness.findThreatTargetingPartyProjected(leaderSession);
    if (!threat) return false;
    const pullState = leaderSession?.partyPullState || {};
    const travellingPull = ['approach', 'aggro', 'return'].includes(pullState.phase);
    return !(travellingPull && Number(threat.actor?.fetchId?.()) === Number(pullState.targetId || 0));
}

function reconcileGroundLoot(looterSession) {
    const leaderSession = partyLeaderSession(looterSession);
    if (!leaderSession || settingsForLeader(leaderSession).lootPickupEnabled === false) return 0;
    if (ownedGroundLoot(leaderSession).size === 0 && !groundLootPickers(leaderSession).some(m => m.partyGroundPickupQueue?.length)) return 0;

    const now = Date.now();
    if (now - Number(leaderSession.lastGroundLootScanAt || 0) < GROUND_LOOT_SCAN_INTERVAL_MS) return 0;
    const combat = partyCombatInProgress(leaderSession) || hasCampThreat(leaderSession);
    if (combat && !groundLootPickers(leaderSession).some(member => member.partyCompanion
        && invoke('GameServer/Bot/AI/PartyCombatLootPolicy').idleSupport(member.actor)
        && (collectingGroundLoot(member) || now - Number(member.partyCombatLootReadyAt || 0) <= 1500))) return 0;
    if (combat) {
        for (const member of groundLootPickers(leaderSession)) {
            const queue = member.partyGroundPickupQueue || [];
            for (let index = queue.length - 1; index >= 0; index--) {
                if (index === 0 && collectingGroundLoot(member)) continue;
                const item = (world().items?.spawns || []).find(entry => Number(entry.fetchId()) === Number(queue[index].id));
                if (!canLootDuringCombat(member, leaderSession, item)) queue.splice(index, 1);
            }
        }
    }
    const items = availableGroundLoot(leaderSession);
    leaderSession.lastGroundLootScanAt = now;
    return items.reduce((assigned, item) => assigned + Number(!!queueRandomGroundPickup(leaderSession, item)), 0);
}

function nearestGroundLootPicker(looterSession, item) {
    const leaderSession = partyLeaderSession(looterSession);
    if (!leaderSession || !item || settingsForLeader(leaderSession).lootPickupEnabled === false) return null;
    if (!isOwnedPartyGroundLoot(leaderSession, item) || !isInsidePartyGroundLootLeash(leaderSession, item)) return null;

    const inCombat = partyCombatInProgress(leaderSession) || hasCampThreat(leaderSession), pickers = groundLootPickers(leaderSession);
    const ranked = addon.botAiPlanPartyRankGroundLootPickers(Number(item.fetchLocX()), Number(item.fetchLocY()), inCombat,
        pickers.map((member) => ({
            actorId: Number(member?.actor?.fetchId?.() || 0),
            locX: Number(member?.actor?.fetchLocX?.() || 0), locY: Number(member?.actor?.fetchLocY?.() || 0),
            eligible: canPickGroundLoot(member, leaderSession, item),
            combatAllowed: inCombat ? canLootDuringCombat(member, leaderSession, item) : false
        })));
    if (inCombat) {
        const readyIdx = ranked.combatIndices.find((idx) => reachesGroundLoot(pickers[idx], item));
        if (readyIdx !== undefined) return pickers[readyIdx];
    }
    const idx = ranked.allIndices.find((i) => reachesGroundLoot(pickers[i], item));
    return idx !== undefined ? pickers[idx] : null;
}

function startQueuedGroundPickup(pickerSession) {
    const picker = pickerSession?.actor, queue = pickerSession?.partyGroundPickupQueue;
    if (!canPickupLoot(pickerSession)) {
        if (pickerSession?.partyGroundPickupInProgress || queue?.length || picker?.storedPickup) {
            cancelGroundPickup(pickerSession);
        }
        return false;
    }
    if (!picker || !queue?.length) return false;
    const now = Date.now();
    const leaderSession = partyLeaderSession(pickerSession), pickup = queue[0];
    const queuedItem = (world().items?.spawns || []).find((item) => Number(item?.fetchId?.()) === Number(pickup?.id)) || null;
    const ctx = pickupContext(pickerSession, leaderSession, now);
    const partyNeedsAttention = groundPickupNeedsAttention(pickerSession, leaderSession, queuedItem, now, ctx);
    const invalidPickup = !queuedItem || !isOwnedPartyGroundLoot(leaderSession, queuedItem)
        || !isInsidePartyGroundLootLeash(leaderSession, queuedItem)
        || (picker ? distance2d(picker, queuedItem) > PARTY_GROUND_LOOT_LEASH_RADIUS : true);
    const step = addon.botAiPlanPartyEvalPickupStep({
        ...ctx,
        canPickupLoot: canPickupLoot(pickerSession),
        hasActiveCleanupState: !!(pickerSession?.partyGroundPickupInProgress || queue?.length || picker?.storedPickup),
        hasPicker: !!picker, queueLen: queue?.length || 0, inProgress: !!pickerSession?.partyGroundPickupInProgress,
        running: groundPickupRunning(pickerSession), actorHits: !!picker?.state?.fetchHits?.(),
        actorPickinUp: !!picker?.state?.fetchPickinUp?.(), actorSeated: !!picker?.state?.fetchSeated?.(),
        partyNeedsAttention, invalidPickup,
        itemValidAndReachable: !invalidPickup && canPickGroundLoot(pickerSession, leaderSession, queuedItem) && reachesGroundLoot(pickerSession, queuedItem)
    });

    if (step.action === 'cancel_return_false') { cancelGroundPickup(pickerSession); return false; }
    if (step.action === 'return_false') return false;
    if (step.action === 'keep_running') return true;
    if (step.releaseInProgress) {
        if (step.abortAutomation) picker.automation?.abortAll?.(picker);
        picker.state?.setPickinUp?.(false);
        pickerSession.partyGroundPickupInProgress = false;
        pickerSession.partyGroundPickupRun = null;
        pickerSession.partyGroundPickupAttempt = Number(pickerSession.partyGroundPickupAttempt || 0) + 1;
        if (step.dropHead) queue.shift();
    }
    if (step.action === 'abort_return_false' || step.action === 'defer_return_false') return false;
    if (step.action === 'drop_head_retry') { queue.shift(); return startQueuedGroundPickup(pickerSession); }

    pickerSession.partyGroundPickupInProgress = true;
    if (step.setCombatRole) {
        pickerSession.roleDecision = {
            role: BotRoles.inferRole(picker), action: 'collect_party_loot', reason: 'safe_combat_loot', targetId: pickup.id, at: now
        };
    }
    const attempt = Number(pickerSession.partyGroundPickupAttempt || 0) + 1;
    pickerSession.partyGroundPickupAttempt = attempt;
    pickerSession.partyGroundPickupRun = null;
    if (step.action === 'wait_swing') return true;
    if (step.standUp) posture(pickerSession, picker, false);

    const Generics = invoke(path.actor);
    Generics.stopAutomation(pickerSession, picker);
    pickerSession.partyGroundPickupRun = Number(picker.automation?.pickupGeneration || 0);
    Generics.pickupExec(pickerSession, picker, pickup, () => {
        if (Number(pickerSession.partyGroundPickupAttempt) !== attempt) return;
        picker.state?.setPickinUp?.(false);
        if (queue[0]?.id === pickup.id) queue.shift();
        else { const index = queue.findIndex((entry) => entry.id === pickup.id); if (index >= 0) queue.splice(index, 1); }
        pickerSession.partyGroundPickupInProgress = false;
        pickerSession.partyGroundPickupRun = null;
        startQueuedGroundPickup(pickerSession);
        reconcileGroundLoot(pickerSession);
    }, () => pickerSession.actor === picker && canPickupLoot(pickerSession) && Number(pickerSession.partyGroundPickupAttempt) === attempt
        && partyLeaderSession(pickerSession) === leaderSession && isOwnedPartyGroundLoot(leaderSession, queuedItem)
        && isInsidePartyGroundLootLeash(leaderSession, queuedItem) && !groundPickupNeedsAttention(pickerSession, leaderSession, queuedItem));
    return true;
}

function queueRandomGroundPickup(looterSession, item) {
    const pickerSession = nearestGroundLootPicker(looterSession, item);
    if (!pickerSession) return null;
    pickerSession.partyGroundPickupQueue ??= [];
    pickerSession.partyGroundPickupQueue.push({ id: item.fetchId() });
    startQueuedGroundPickup(pickerSession);
    return pickerSession;
}

function formationRosterArgs(session, members) {
    const idx = members.indexOf(session), list = idx >= 0 ? members : [session];
    return {
        ids: list.map((m) => Number(m?.actor?.fetchId?.() || 0)),
        roles: list.map((m) => BotRoles.inferRole(m?.actor)),
        targetIdx: idx >= 0 ? idx : 0
    };
}

function roleFormationSlot(session, members, { distinct = false } = {}) {
    const { ids, roles, targetIdx } = formationRosterArgs(session, members);
    const res = addon.botAiPlanPartyRoleFormationSlot(ids, roles, targetIdx, Boolean(distinct));
    return { index: res.index, role: res.role, offset: { locX: res.locX, locY: res.locY } };
}

const formationSlotFor = (companionSession) => roleFormationSlot(companionSession, membersForLeader(companionSession?.followPlayerSession));

function formationPosition(center, offset, head, scale = 1) {
    const p = addon.botAiPlanPartyFormationPosition(Number(center.locX), Number(center.locY), Number(center.locZ || 0),
        Number(offset.locX), Number(offset.locY), Number(head || 0), Number(scale));
    return { locX: p.locX, locY: p.locY, locZ: center.locZ };
}

function formationTargetFor(companionSession) {
    const commandTarget = invoke('GameServer/Bot/AI/ClanCommandParty').formationTarget(companionSession);
    if (commandTarget) return commandTarget;
    const leader = companionSession?.followPlayerSession?.actor;
    if (!leader) return null;

    const members = membersForLeader(companionSession.followPlayerSession);
    const regroup = regroupDirective(companionSession.followPlayerSession);
    const compId = Number(companionSession.actor?.fetchId?.());
    const inRegroup = !!(regroup && regroup.memberIds.includes(compId));
    const regroupCount = inRegroup ? members.filter((m) => regroup.memberIds.includes(Number(m.actor?.fetchId?.()))).length : 0;
    const { ids, roles, targetIdx } = formationRosterArgs(companionSession, members);
    const res = addon.botAiPlanPartyFormationTarget(
        Number(leader.fetchLocX()), Number(leader.fetchLocY()), Number(leader.fetchLocZ() || 0), Number(leader.fetchHead?.() || 0),
        ids, roles, targetIdx, inRegroup, inRegroup ? Number(regroup.radius) : 0, regroupCount
    );
    const out = { locX: res.locX, locY: res.locY, locZ: leader.fetchLocZ(), slot: res.slot };
    if (res.regroup) out.regroup = true;
    return out;
}

function regroupDirective(leaderSession, now = Date.now()) {
    const directive = leaderSession?.partyRegroupDirective;
    if (!directive) return null;
    if (Number(directive.expiresAt || 0) <= now) { delete leaderSession.partyRegroupDirective; return null; }
    return directive;
}

function regroupActive(leaderSession, now = Date.now()) {
    const directive = leaderSession?.partyRegroupDirective;
    if (!directive) return false;
    const members = membersForLeader(leaderSession).filter((m) => directive.memberIds.includes(Number(m.actor?.fetchId?.())));
    const distances = members.map((member) => {
        const target = formationTargetFor(member);
        return target ? distance2d(member.actor, { fetchLocX: () => target.locX, fetchLocY: () => target.locY }) : undefined;
    });
    const evalRes = addon.botAiPlanPartyEvalRegroup(true, !!directive.active, Number(directive.expiresAt || 0), now, distances);
    if (evalRes.expired || evalRes.completed) delete leaderSession.partyRegroupDirective;
    return evalRes.active;
}

const returnsByItself = (member) => member.plan === 'getting_buffed' && member.resumeAfterBuff?.waitForSafePartyReturn === true;

function endTownErrand(member) {
    if (returnsByItself(member)) return;
    const kind = member.companionShopping?.kind || (member.plan === 'getting_buffed' ? 'newbie_guide' : undefined);
    const ended = member.plan === 'shopping' || member.plan === 'getting_buffed';
    if (member.plan === 'shopping') invoke('GameServer/Bot/AI/States/ShoppingState').endCompanionErrand(member, member.actor);
    else if (member.plan === 'getting_buffed') invoke('GameServer/Bot/AI/States/GettingBuffedState').endCompanionVisit(member, member.actor);
    if (ended) {
        member.roleDecision = {
            role: BotRoles.inferRole(member.actor), action: 'recall', reason: 'recalled_by_leader', errand: kind, at: Date.now()
        };
    }
}

function resetCompanionState(companionSession, plan, clearFollow = false) {
    if (clearFollow) { companionSession.followPlayerSession = null; companionSession.partyCompanion = false; }
    companionSession.plan = plan;
    companionSession.botStay = false;
    companionSession.stayLocation = null;
    companionSession.currentTargetId = undefined;
    companionSession.incomingThreatId = undefined;
    companionSession.incomingThreatAt = undefined;
    companionSession.partyPuller = false;
    companionSession.roleDecision = null;
    companionSession.lastFollowMoveTarget = null;
    companionSession.stuckTicks = 0;
}

function beginRegroup(leaderSession, options = {}) {
    const leader = leaderSession?.actor, SupplyErrand = invoke('GameServer/Bot/AI/BotSupplyErrand');
    const all = leader ? membersForLeader(leaderSession) : [];
    const reqRadius = Number(options.radius), reqBy = options.requestedBy != null ? Number(options.requestedBy) : undefined;
    const leaderId = leader?.fetchId?.();
    const plan = addon.botAiPlanPartyPlanRegroup(
        !!leader, leaderId != null ? Number(leaderId) : undefined, Date.now(),
        Number.isFinite(reqRadius) ? reqRadius : undefined, reqBy != null && Number.isFinite(reqBy) ? reqBy : undefined,
        all.map((m) => ({
            actorId: Number(m.actor.fetchId()), ownsSupplyErrand: !!SupplyErrand.ownsCompanion(m),
            isMerchant: m.plan === 'merchant', returnsByItself: returnsByItself(m)
        }))
    );
    if (!plan.ok) return { ok: false, reason: plan.reason };

    const affected = plan.affectedIndices.map((idx) => all[idx]);
    leaderSession.partyRegroupDirective = {
        active: true, radius: plan.radius, memberIds: plan.memberIds,
        startedAt: plan.startedAt, expiresAt: plan.expiresAt, requestedBy: options.requestedBy || leader.fetchId?.() || null
    };
    leaderSession.partyPullState = {};
    const dedupeKey = `regroup:${leaderId}:${plan.startedAt}`;
    const summary = `${leader.fetchName?.() || 'Leader'} called the party into a compact formation.`;
    affected.forEach((member) => {
        endTownErrand(member); cancelCompanionAction(member);
        member.botStay = false; member.stayLocation = null; member.plan = 'following';
        member.currentTargetId = undefined; member.lastFollowMoveTarget = null; member.actor?.unselect?.();
        recordPartyJournal(leaderId, member.actor?.fetchId?.(), 'party_regroup', summary, 3, dedupeKey,
            { radius: plan.radius, affected: affected.length }, null);
    });
    return { ok: true, radius: plan.radius, affected: affected.length, deferred: plan.deferred, expiresAt: plan.expiresAt };
}

function holdParty(leaderSession) {
    const leader = leaderSession?.actor, SupplyErrand = invoke('GameServer/Bot/AI/BotSupplyErrand');
    const all = leader ? membersForLeader(leaderSession) : [];
    const plan = addon.botAiPlanPartyPlanHold(!!leader, all.map((m) => ({ plan: String(m.plan || ''), ownsSupplyErrand: !!SupplyErrand.ownsCompanion(m) })));
    if (!plan.ok) return { ok: false, reason: plan.reason };

    delete leaderSession.partyRegroupDirective;
    leaderSession.partyPullState = {};
    const affected = plan.affectedIndices.map((idx) => all[idx]);
    affected.forEach((member) => {
        cancelCompanionAction(member); resetCompanionState(member, 'following'); member.botStay = true;
        member.stayLocation = { locX: member.actor.fetchLocX(), locY: member.actor.fetchLocY(), locZ: member.actor.fetchLocZ() };
        member.actor.unselect?.();
    });
    return { ok: true, affected: affected.length };
}

const partyActorsForLeader = (leaderSession) => [leaderSession?.actor, ...membersForLeader(leaderSession).map((m) => m.actor)]
    .filter((actor) => actor?.fetchIsOnline?.() !== false);

function positionChanged(session, actor) {
    const prev = session?.lastPartyPosition, next = { locX: actor.fetchLocX(), locY: actor.fetchLocY(), locZ: actor.fetchLocZ() };
    session.lastPartyPosition = next;
    return addon.botAiPlanPartyPositionChanged(
        prev ? Number(prev.locX) : undefined, prev ? Number(prev.locY) : undefined, prev ? Number(prev.locZ) : undefined,
        Number(next.locX), Number(next.locY), Number(next.locZ)
    );
}

function sendPartyPositions(leaderSession, sourceSession = null, force = false) {
    const leader = leaderSession?.actor;
    if (!leader || !leaderSession?.dataSendToMe || membersForLeader(leaderSession).length === 0) return false;
    if (!force && sourceSession?.actor && !positionChanged(sourceSession, sourceSession.actor)) return false;
    leaderSession.dataSendToMe(ServerResponse.partyMemberPosition(partyActorsForLeader(leaderSession)));
    return true;
}

function sendPartyWindow(leaderSession, distribution = 0) {
    const leader = leaderSession?.actor;
    if (!leader || !leaderSession.dataSendToMe) return;
    const memberSessions = membersForLeader(leaderSession), members = memberSessions.map((s) => s.actor).filter(Boolean);
    leaderSession.dataSendToMe(ServerResponse.partySmallWindowDeleteAll());
    if (members.length > 0) {
        leaderSession.dataSendToMe(ServerResponse.partySmallWindowAll(leader.fetchId(), distribution, members));
        sendPartyPositions(leaderSession, null, true);
        leaderSession.dataSendToMe(ServerResponse.partySpelled.fromActor(leader));
        memberSessions.forEach((m) => { if (m.actor) leaderSession.dataSendToMe(ServerResponse.partySpelled.fromActor(m.actor)); });
    }
}

function restoreJoiningCompanion(session, bot) {
    bot.automation?.stopReplenish?.();
    if (typeof bot.setHp === 'function' && typeof bot.fetchMaxHp === 'function') bot.setHp(bot.fetchMaxHp());
    if (typeof bot.setMp === 'function' && typeof bot.fetchMaxMp === 'function') bot.setMp(bot.fetchMaxMp());
    if (bot.state?.fetchSeated?.() === true) posture(session, bot, false);
}

function renderPanel(leaderSession) {
    if (!leaderSession?.actor) return;
    try { invoke('GameServer/World/Generics/NpcBypasses/CompanionControl')?.render?.(leaderSession); }
    catch (err) { utils.infoWarn('BotParty', 'companion panel refresh failed: %s', err.message); }
}

function refreshLeaderView(leaderSession, options = {}) {
    if (leaderSession?.partyPresetOperation && !membersForLeader(leaderSession).length) invoke('GameServer/Bot/AI/PlayerPartyPreset').cancel(leaderSession);
    if (leaderSession?.commandParties?.size && !membersForLeader(leaderSession).length) invoke('GameServer/Bot/AI/ClanCommandParty').dismissAll(leaderSession);
    if (options.rebuildWindow !== false) sendPartyWindow(leaderSession, distributionForLeader(leaderSession));
    if (options.refreshPanel !== false) renderPanel(leaderSession);
}

function cancelCompanionAction(companionSession) {
    const actor = companionSession?.actor;
    if (!actor) return;
    actor.attack?.abortCast?.(companionSession, actor);
    actor.attack?.clearTimers?.();
    actor.attack?.resetQueuedEvent?.();
    actor.state?.setHits?.(false);
    actor.state?.setCasts?.(false);
    actor.automation?.abortAll?.(actor);
    invoke('GameServer/Bot/AI/BotSupportPlanner').cancelSupportCast(companionSession, actor);
}

function detachState(companionSession, plan = 'hunting', preserveTakeover = false, preserveConstActivity = false) {
    invoke('GameServer/Bot/AI/ClanCommandParty').memberDetached(companionSession);
    try { invoke('GameServer/Bot/BotTradeService').cleanup(companionSession, 'party_detach'); } catch (error) { FailureLog.note('ai.cleanup.trade', error); }
    invoke('GameServer/Bot/AI/HotBotPolicyOverlay').clearForPartyDetach(companionSession);
    cancelCompanionAction(companionSession);
    resetCompanionState(companionSession, plan, true);
    const ConstSession = invoke('GameServer/Bot/AI/ConstPartySession'), pausedConst = ConstSession.has(companionSession);
    if (!preserveTakeover && !pausedConst) invoke('GameServer/Bot/Population/BotLifeState').releasePlayerPartyTakeover(companionSession);
    refreshPartyMemberships([companionSession], invoke);
    companionSession.lastPartyMemberUpdateAt = undefined;
    companionSession.lastPartyMemberDead = undefined;
    companionSession.actor?.unselect?.();
    if (pausedConst && !preserveConstActivity) ConstSession.resume(companionSession);
}

function clearPullerIfDetached(leaderSession, companionSession) {
    const settings = settingsForLeader(leaderSession), compId = companionSession?.actor?.fetchId?.();
    if (!addon.botAiPlanPartyShouldClearPuller(
        String(settings.pullMode || ''), settings.pullerId != null ? Number(settings.pullerId) : undefined, compId != null ? Number(compId) : undefined
    )) return false;
    settings.pullMode = 'auto';
    settings.pullerId = null;
    leaderSession.partyPullState = {};
    return true;
}

function bindCompanionSession(leaderSession, companionSession, autoTaunt) {
    companionSession.followPlayerSession = leaderSession;
    companionSession.partyCompanion = true;
    resetCompanionState(companionSession, 'following');
    companionSession.autoTaunt = autoTaunt;
    companionSession.actor?.unselect?.();
}

const PartyCompanionService = {
    isActiveCompanion, MAX_PARTY_MEMBERS, MAX_COMPANIONS, membersForLeader, hasCapacity, reserveCapacity, releaseCapacity,
    activeActorsForLeader: (leaderSession) => membersForLeader(leaderSession).map((session) => session.actor).filter(Boolean),
    formationSlotFor, roleFormationSlot, formationPosition, formationTargetFor, staysOutOfTown,
    beginRegroup, endTownErrand, holdParty, regroupActive, sendPartyPositions,
    lootMembersForLeader, distributionForLeader, getSettings, canPickupLoot, cancelGroundPickup, updateSettings,
    queueRandomGroundPickup, startQueuedGroundPickup, collectingGroundLoot, reconcileGroundLoot,
    groundLootLeader: partyLeaderSession, groundLootOwnerId, groundLootOwnerKey, lootBagsKey,
    refreshPanel: (leaderSession) => renderPanel(leaderSession),

    updatePosition(session, actor) {
        const leaderSession = partyLeaderSession(session);
        if (!leaderSession || !actor || (session !== leaderSession && !isActiveCompanion(session, leaderSession))) return false;
        return sendPartyPositions(leaderSession, session, false);
    },

    syncClientDistribution(leaderSession, distribution) {
        if (!leaderSession?.actor || !Number.isInteger(distribution) || distribution < 0 || distribution > 4) return false;
        leaderSession.clientPartyLootDistributionKnown = true;
        const changed = distributionForLeader(leaderSession) !== distribution;
        setDistribution(leaderSession, distribution);
        if (changed && membersForLeader(leaderSession).length > 0) {
            sendPartyWindow(leaderSession, distribution);
            if (leaderSession.nativePartyUiOpen) renderPanel(leaderSession);
        }
        return true;
    },

    rebuildWindow(leaderSession, distribution) {
        const effective = arguments.length > 1 ? setDistribution(leaderSession, distribution) : distributionForLeader(leaderSession);
        sendPartyWindow(leaderSession, effective);
    },

    updateActorEffects(session) {
        const actor = session?.actor;
        if (!actor) return false;
        if (session.partyCompanion === true && session.followPlayerSession?.dataSendToMe) {
            session.followPlayerSession.dataSendToMe(ServerResponse.partySpelled.fromActor(actor));
            return true;
        }
        if (membersForLeader(session).length > 0 && session.dataSendToMe) {
            session.dataSendToMe(ServerResponse.partySpelled.fromActor(actor));
            return true;
        }
        return false;
    },

    resolveLootSession(looterSession, selfId, target, { spoil = false, canReceive = () => true } = {}) {
        const leaderSession = partyLeaderSession(looterSession), members = lootMembersForLeader(leaderSession, target);
        if (!leaderSession || members.length <= 1) return looterSession;
        const background = leaderSession.hotBackgroundPartyId
            ? invoke('GameServer/Bot/Population/BackgroundPartyState').find(leaderSession.hotBackgroundPartyId) : null;
        const agreement = background?.stats?.agreement, settings = settingsForLeader(leaderSession);
        const distribution = distributionForLeader(leaderSession), needMode = agreement?.mode === 'need';
        // lazy: cycle DecisionEvents loads this module through its economy imports.
        const DecisionEvents = needMode ? invoke('GameServer/Bot/AI/DecisionEvents') : null;
        const checkReceive = (agreement && ['turn', 'random', 'need'].includes(agreement.mode))
            || (!agreement && [1, 2, 3, 4].includes(distribution));
        const help = agreement?.help;
        const res = addon.botAiPlanPartyResolveLoot({
            selfId: Number(selfId), spoil: Boolean(spoil), looterInMembers: members.includes(looterSession),
            distribution, itemLastLootIndex: Number.isFinite(Number(settings.itemLastLootIndex)) ? Number(settings.itemLastLootIndex) : -1,
            randUnit: Math.random(), hasAgreement: Boolean(agreement),
            agreementMode: typeof agreement?.mode === 'string' ? agreement.mode : undefined,
            agreementSpoil: typeof agreement?.spoil === 'string' ? agreement.spoil : undefined,
            helpFunded: help?.status === 'funded', helpItemId: help?.itemId != null ? Number(help.itemId) : undefined,
            helpPayerId: help?.payerId != null ? Number(help.payerId) : undefined,
            members: members.map((session) => ({
                actorId: Number(session.actor.fetchId()), canReceive: checkReceive ? Boolean(canReceive(session)) : true,
                usefulness: needMode && world().isBotSession(session) ? Number(DecisionEvents.held(session).itemUsefulness(Number(selfId))) || 0 : 0
            }))
        });
        if (res.nextLastLootIndex != null) settings.itemLastLootIndex = res.nextLastLootIndex;
        if (res.target === 'member' && res.memberIndex != null) return members[res.memberIndex];
        if (res.target === 'null') return null;
        return res.target === 'leader' ? (leaderSession || looterSession) : looterSession;
    },

    adenaAllocations(looterSession, amount, target) {
        const leaderSession = partyLeaderSession(looterSession), members = lootMembersForLeader(leaderSession, target);
        const split = addon.botAiPlanPartyAdenaAllocations(Number(amount) || 0, Math.max(1, members.length));
        if (!split.length) return [];
        if (!leaderSession || members.length <= 1) return [{ session: looterSession, amount: split[0] }];
        return split.map((share, idx) => ({ session: members[idx], amount: share }));
    },

    bringToLeader(leaderSession, companionSession) {
        if (!isActiveCompanion(companionSession, leaderSession)) return false;
        let destination = formationTargetFor(companionSession);
        if (!destination) return false;
        const anchor = companionSession.clanCommandParty?.commander?.actor || leaderSession.actor;
        const geo = invoke('GameServer/Geodata/GeodataEngine');
        if (geo.hasGeo(anchor.fetchLocX(), anchor.fetchLocY())) {
            const floor = geo.straightMoveEnd(anchor.fetchLocX(), anchor.fetchLocY(), anchor.fetchLocZ(), destination.locX, destination.locY, destination.locZ);
            destination = { ...destination, locX: floor.locX, locY: floor.locY, locZ: floor.locZ };
        }
        if (require('../../Events/SevenSigns/World').blockedDungeon(companionSession.actor, destination)
            || staysOutOfTown(companionSession.actor, destination)) return false;
        companionSession.lastFollowMoveTarget = null;
        companionSession.stuckTicks = 0;
        try {
            return invoke(path.actor).teleportTo(companionSession, companionSession.actor, destination,
                { urgentWakeup: true, siegeReason: 'party regroup' }) !== false;
        } catch (err) {
            utils.infoWarn('BotParty', 'failed to bring %s to party leader: %s', companionSession.actor?.fetchName?.() || 'unknown', err.message || err);
            return false;
        }
    },

    canAttachRoster(leaderSession, companionSessions, options = {}) {
        const leader = leaderSession?.actor, roster = Array.isArray(companionSessions) ? companionSessions : [];
        const TradeMeeting = require('../../AfkTrade/TradeMeetingService');
        const expectedPartyId = options.expectedBackgroundPartyId || undefined;
        return addon.botAiPlanPartyCanAttachRoster({
            leaderHasActor: !!leader, leaderOnline: leader?.fetchIsOnline?.() !== false, leaderDead: !!leader?.isDead?.(),
            existingMemberCount: membersForLeader(leaderSession).length, reservationCount: Number(reservationsForLeader(leaderSession)?.size || 0),
            hasDuplicateMember: new Set(roster).size !== roster.length,
            expectedBackgroundPartyId: expectedPartyId ? String(expectedPartyId) : undefined,
            members: roster.map((s) => {
                const bot = s?.actor, okActor = !!(bot && bot.fetchIsOnline?.() !== false && !bot.isDead?.());
                return {
                    hasActor: !!bot, online: bot?.fetchIsOnline?.() !== false, dead: !!bot?.isDead?.(),
                    canJoinTrade: okActor ? !!TradeMeeting.canJoinParty(bot.fetchId(), s.coldLifeState, s) : true,
                    alreadyAttached: !!(s?.partyCompanion === true || s?.followPlayerSession),
                    hotCompetitionCommit: !!s?.hotCompetitionCommit,
                    hotBackgroundPartyId: s?.hotBackgroundPartyId ? String(s.hotBackgroundPartyId) : undefined
                };
            })
        });
    },

    attachRoster(leaderSession, companionSessions, options = {}) {
        const roster = Array.isArray(companionSessions) ? companionSessions : [];
        const validation = this.canAttachRoster(leaderSession, roster, options);
        if (!validation.ok) return validation;
        const leader = leaderSession.actor, statesById = new Map((options.lifeStates || []).map((s) => [Number(s?.characterId || 0), s]));
        if (hasOwn(options, 'distribution')) setDistribution(leaderSession, options.distribution);
        else settingsForLeader(leaderSession);

        const autoTaunt = settingsForLeader(leaderSession).pullMode !== 'off', BotAI = invoke('GameServer/Bot/BotAI');
        roster.forEach((companionSession) => {
            const bot = companionSession.actor;
            cancelCompanionAction(companionSession);
            bot.automation?.stopReplenish?.();
            if (bot.state?.fetchSeated?.() === true) posture(companionSession, bot, false);
            companionSession.hotBackgroundPartyId = null;
            companionSession.coldLifeState = statesById.get(Number(bot.fetchId?.())) || companionSession.coldLifeState;
            bindCompanionSession(leaderSession, companionSession, autoTaunt);
            BotAI.cancelScheduledTick(companionSession);
        });
        refreshPartyMemberships(roster, invoke);
        leaderSession.dataSendToMe?.(ServerResponse.joinParty(1));
        roster.forEach((c) => { if (!this.bringToLeader(leaderSession, c)) BotAI.wakeup(c, { urgent: true }); });
        refreshLeaderView(leaderSession);

        const leaderId = leader.fetchId(), leaderName = leader.fetchName?.() || 'the player', bgId = options.expectedBackgroundPartyId || null;
        roster.forEach((c) => recordPartyJournal(leaderId, c.actor.fetchId(), 'party_join',
            `${c.actor.fetchName?.() || 'Companion'} joined ${leaderName}'s party with its full roster.`,
            5, `party_takeover:${leaderId}:${c.actor.fetchId()}`, { backgroundPartyId: bgId }));
        return { ok: true, reason: 'party_taken_over', count: roster.length };
    },

    attach(leaderSession, companionSession, options = {}) {
        const leader = leaderSession?.actor, bot = companionSession?.actor;
        if (!leader || !bot) return false;
        if (!require('../../AfkTrade/TradeMeetingService').canJoinParty(bot.fetchId(), companionSession.coldLifeState, companionSession)) return false;
        if (companionSession.hotBackgroundPartyId || companionSession.hotCompetitionCommit) return false;
        const reservation = options.capacityReservation || companionSession;
        if (!hasCapacity(leaderSession, companionSession, reservation)) return false;
        releaseCapacity(leaderSession, reservation);

        const previousLeader = companionSession.followPlayerSession;
        if (hasOwn(options, 'distribution')) setDistribution(leaderSession, options.distribution);
        else distributionForLeader(leaderSession);

        cancelCompanionAction(companionSession);
        if (options.sendJoin !== false) leaderSession.dataSendToMe(ServerResponse.joinParty(1));
        restoreJoiningCompanion(companionSession, bot);
        companionSession.lastPartyMemberUpdateAt = 0;
        companionSession.lastPartyMemberDead = undefined;
        bindCompanionSession(leaderSession, companionSession, settingsForLeader(leaderSession).pullMode !== 'off');
        invoke('GameServer/Bot/AI/ClanCommandParty').memberAttached(leaderSession, companionSession);
        refreshPartyMemberships([companionSession], invoke);

        const BotAI = invoke('GameServer/Bot/BotAI');
        BotAI.cancelScheduledTick(companionSession);
        const arrivalPending = this.bringToLeader(leaderSession, companionSession);
        invoke('GameServer/Bot/AI/ClanCommandParty').applyMemberOrder(companionSession, { joining: true });
        if (previousLeader && previousLeader !== leaderSession) refreshLeaderView(previousLeader);
        refreshLeaderView(leaderSession);
        if (!arrivalPending) BotAI.wakeup(companionSession, { urgent: true });
        recordPartyJournal(leader.fetchId(), bot.fetchId(), 'party_join',
            `${bot.fetchName?.() || 'Companion'} joined ${leader.fetchName?.() || 'the player'}'s party.`,
            5, `party_join:${leader.fetchId()}:${bot.fetchId()}`);
        return true;
    },

    detach(leaderSession, companionSession, options = {}) {
        if (!isActiveCompanion(companionSession, leaderSession)) return false;
        const event = options.event || null, source = options.source || 'party';
        if (event) invoke('GameServer/Bot/AI/BotSocialMemory').recordEvent(leaderSession, companionSession, event, source);
        clearPullerIfDetached(leaderSession, companionSession);
        detachState(companionSession, options.plan || 'hunting', options.preserveTakeover === true, options.preserveConstActivity === true);
        if (options.message) invoke('GameServer/Bot/BotManager').botSay(companionSession, options.message);
        refreshLeaderView(leaderSession, options);
        recordPartyJournal(leaderSession.actor?.fetchId?.(), companionSession.actor?.fetchId?.(), 'party_leave',
            `${companionSession.actor?.fetchName?.() || 'Companion'} left the party.`,
            5, `party_leave:${leaderSession.actor?.fetchId?.()}:${companionSession.actor?.fetchId?.()}`, { event, source });
        return true;
    },

    detachAll(leaderSession, options = {}) {
        if (leaderSession?.partyPresetOperation) invoke('GameServer/Bot/AI/PlayerPartyPreset').cancel(leaderSession);
        invoke('GameServer/Bot/AI/ClanCommandParty').dismissAll(leaderSession);
        const members = membersForLeader(leaderSession), Takeover = invoke('GameServer/Bot/AI/PlayerPartyTakeover');
        const restoration = options.restoreAutonomousParty === false || members.some(m => invoke('GameServer/Bot/AI/ConstPartySession').has(m))
            ? null : Takeover.restorationTarget(leaderSession, members);
        members.forEach((m) => this.detach(leaderSession, m, { ...options, preserveTakeover: !!restoration, rebuildWindow: false, refreshPanel: false }));
        refreshLeaderView(leaderSession, options);
        const constResumes = members.map(m => m.constPartyResumePromise).filter(Boolean);
        if (constResumes.length) leaderSession.constPartyResumePromise = Promise.all(constResumes);
        if (restoration) {
            const p = Takeover.restoreAutonomousParty({ ...restoration, companionSessions: members, source: options.source || 'player_party_released' })
                .catch((error) => { utils.infoWarn('BotParty', 'failed to restore autonomous party %s: %s', restoration.partyId, error?.message || error); return { ok: false, reason: 'party_restore_failed' }; })
                .then(async (result) => {
                    if (!result?.ok) { const Life = invoke('GameServer/Bot/Population/BotLifeState'); await Promise.all(members.map(m => Life.releasePlayerPartyTakeover(m))); }
                    return result;
                });
            leaderSession.partyTakeoverRestorePromise = p;
            p.finally(() => { if (leaderSession.partyTakeoverRestorePromise === p) leaderSession.partyTakeoverRestorePromise = null; });
        }
        return members.length;
    },

    clearCompanion(companionSession, options = {}) {
        const leaderSession = companionSession?.followPlayerSession || null;
        if (!companionSession?.partyCompanion) return false;
        if (leaderSession) clearPullerIfDetached(leaderSession, companionSession);
        detachState(companionSession, options.plan || 'hunting', options.preserveTakeover === true, options.preserveConstActivity === true);
        if (leaderSession) refreshLeaderView(leaderSession, options);
        return true;
    },

    updateMember(companionSession, options = {}) {
        if (!companionSession?.followPlayerSession || companionSession.partyCompanion !== true || !companionSession.actor) return false;
        const leaderSession = companionSession.followPlayerSession;
        if (!leaderSession.actor?.fetchIsOnline?.()) return false;
        const actor = companionSession.actor, dead = actor.state?.fetchDead?.() === true || Number(actor.fetchHp?.()) <= 0;
        const decision = addon.botAiPlanPartyShouldUpdateMember(
            options.force === true, companionSession.lastPartyMemberDead, dead,
            companionSession.lastPartyMemberUpdateAt != null ? Number(companionSession.lastPartyMemberUpdateAt) : undefined, Date.now()
        );
        if (decision.shouldSend) {
            leaderSession.dataSendToMe(ServerResponse.partySmallWindowUpdate(actor));
            companionSession.lastPartyMemberUpdateAt = decision.nextLastUpdateAt;
            companionSession.lastPartyMemberDead = decision.nextLastDead;
        }
        sendPartyPositions(leaderSession, companionSession, false);
        return true;
    }
};

module.exports = PartyCompanionService;
