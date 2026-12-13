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

const DEFAULT_PARTY_DISTRIBUTION = 1;
const DEFAULT_PARTY_SETTINGS = {
    distribution: DEFAULT_PARTY_DISTRIBUTION,
    movementMode: 'follow',
    combatMode: 'assist',
    pullMode: 'auto',
    pullerId: null,
    lootPickupEnabled: true,
    itemLastLootIndex: -1
};
const PARTY_LOOT_RADIUS = 2500;
const PARTY_GROUND_LOOT_LEASH_RADIUS = 1200;
const GROUND_LOOT_SCAN_INTERVAL_MS = 500;
const MAX_PARTY_MEMBERS = 9;
const MAX_COMPANIONS = MAX_PARTY_MEMBERS - 1;
const capacityReservations = new WeakMap();
const PARTY_POSITION_UPDATE_DISTANCE = 150;
const PARTY_MEMBER_UPDATE_INTERVAL_MS = 1000;
const DEFAULT_REGROUP_RADIUS = 50;
const MIN_REGROUP_RADIUS = 40;
const MAX_REGROUP_RADIUS = 150;
const REGROUP_TTL_MS = 20000;
const FORMATION_OFFSETS = [
    { locX: -90, locY: -70 },
    { locX: -90, locY: 70 },
    { locX: -170, locY: -120 },
    { locX: -170, locY: 120 },
    { locX: -250, locY: 0 },
    { locX: -250, locY: -170 },
    { locX: -250, locY: 170 },
    { locX: -330, locY: 0 }
];
const ROLE_FORMATION_OFFSETS = {
    // Local +X is in front of the leader. Tanks screen the group while the
    // support line remains behind it; pull travel still overrides this slot.
    tank: [
        { locX: 90, locY: 0 },
        { locX: 45, locY: -90 },
        { locX: 45, locY: 90 }
    ],
    dagger: [
        { locX: 15, locY: -125 },
        { locX: 15, locY: 125 }
    ],
    dps: FORMATION_OFFSETS,
    archer: [
        { locX: -160, locY: -135 },
        { locX: -160, locY: 135 }
    ],
    mage: [
        { locX: -205, locY: -95 },
        { locX: -205, locY: 95 }
    ],
    healer: [
        { locX: -285, locY: -70 },
        { locX: -285, locY: 70 }
    ],
    buffer: [
        { locX: -330, locY: 0 },
        { locX: -275, locY: 145 }
    ],
    crafter: [
        { locX: -250, locY: 145 },
        { locX: -250, locY: -145 }
    ]
};

function world() {
    return invoke('GameServer/World/World');
}

function hasOwn(object, key) {
    return Object.prototype.hasOwnProperty.call(object || {}, key);
}

function normalizeDistribution(distribution) {
    if (distribution === undefined || distribution === null) return DEFAULT_PARTY_DISTRIBUTION;
    const value = Number(distribution);
    return Number.isFinite(value) ? value : DEFAULT_PARTY_DISTRIBUTION;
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
    if (!leaderSession.partyCompanionSettings) {
        leaderSession.partyCompanionSettings = { ...DEFAULT_PARTY_SETTINGS };
    }
    Object.keys(DEFAULT_PARTY_SETTINGS).forEach((key) => {
        if (!hasOwn(leaderSession.partyCompanionSettings, key)) {
            leaderSession.partyCompanionSettings[key] = DEFAULT_PARTY_SETTINGS[key];
        }
    });
    return leaderSession.partyCompanionSettings;
}

function getSettings(leaderSession) {
    return { ...settingsForLeader(leaderSession) };
}

function updateSettings(leaderSession, patch = {}) {
    const settings = settingsForLeader(leaderSession);
    Object.keys(patch).forEach((key) => {
        if (patch[key] !== undefined && (patch[key] !== null || key === 'pullerId')) {
            settings[key] = patch[key];
        }
    });
    const next = getSettings(leaderSession);
    membersForLeader(leaderSession).forEach((companionSession) => {
        companionSession.autoTaunt = next.pullMode !== 'off';
        if (next.lootPickupEnabled === false) cancelGroundPickup(companionSession);
        BotEventJournal.record({
            playerId: leaderSession?.actor?.fetchId?.(),
            botId: companionSession.actor?.fetchId?.(),
            eventType: 'policy_change',
            summary: `${leaderSession.actor?.fetchName?.() || 'Leader'} changed party policy for ${companionSession.actor?.fetchName?.() || 'the companion'}.`,
            weight: 2,
            dedupeKey: `policy:${leaderSession.actor?.fetchId?.()}:${JSON.stringify(patch)}`,
            coalesceWindowMs: 15000,
            meta: { patch, settings: next }
        });
    });
    if (hasOwn(patch, 'lootPickupEnabled')) {
        leaderSession.lastGroundLootScanAt = 0;
        invoke('GameServer/Bot/AI/ClanCommandParty').syncLoot(leaderSession);
    }
    return next;
}

function distributionForLeader(leaderSession) {
    return normalizeDistribution(settingsForLeader(leaderSession).distribution);
}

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
        membersForLeader(leaderSession).forEach((companionSession) => {
            BotEventJournal.record({
                playerId: leaderSession?.actor?.fetchId?.(),
                botId: companionSession.actor?.fetchId?.(),
                eventType: 'policy_change',
                summary: `${leaderSession.actor?.fetchName?.() || 'Leader'} changed loot distribution to ${next}.`,
                weight: 2,
                dedupeKey: `distribution:${leaderSession.actor?.fetchId?.()}:${next}`,
                coalesceWindowMs: 15000,
                meta: { distribution: next }
            });
        });
    }
    return settings.distribution;
}

function botSessions() {
    const BotManager = invoke('GameServer/Bot/BotManager');
    return BotManager.sessions || [];
}

// A companion with karma does not follow the player into a town (peace zone):
// it waits where it is and catches up once the player is outside a town again.
function staysOutOfTown(companion, destination) {
    return Karma.closesTowns(companion?.fetchKarma?.())
        && utils.isInPeaceZone(Number(destination?.locX), Number(destination?.locY), destination?.locZ);
}

function isActiveCompanion(session, leaderSession) {
    return !!(
        session &&
        session.actor &&
        session.followPlayerSession === leaderSession &&
        session.partyCompanion === true
    );
}

function distance2d(a, b) {
    const dx = a.fetchLocX() - b.fetchLocX();
    const dy = a.fetchLocY() - b.fetchLocY();
    return Math.sqrt((dx * dx) + (dy * dy));
}

function isAliveOnline(session) {
    const actor = session?.actor;
    return actor && actor.fetchIsOnline?.() === true && !actor.isDead?.();
}

function partyLeaderSession(session) {
    if (session?.hotBackgroundPartyId) return invoke('GameServer/Bot/AI/HotBackgroundParty').leader(session);
    if (session?.partyCompanion === true && session.followPlayerSession) {
        return session.followPlayerSession;
    }
    return session;
}

function membersForLeader(leaderSession) {
    if (!leaderSession) return [];
    const group = leaderSession.clanCommandParty;
    if (group?.active) return invoke('GameServer/Bot/AI/ClanCommandParty').roster(group).filter(s => s !== group.owner);
    if (leaderSession.hotBackgroundPartyId) {
        return invoke('GameServer/Bot/AI/HotBackgroundParty').partyRoster(leaderSession).filter(s => s !== leaderSession);
    }
    return botSessions().filter((session) => isActiveCompanion(session, leaderSession));
}

function reservationsForLeader(leaderSession, create = false) {
    if (!leaderSession || (typeof leaderSession !== 'object' && typeof leaderSession !== 'function')) return null;
    let reservations = capacityReservations.get(leaderSession);
    if (!reservations && create) {
        reservations = new Set();
        capacityReservations.set(leaderSession, reservations);
    }
    return reservations || null;
}

function hasCapacity(leaderSession, companionSession = null, reservation = companionSession) {
    if (isActiveCompanion(companionSession, leaderSession)) return true;
    const reservations = reservationsForLeader(leaderSession);
    if (reservation && reservations?.has(reservation)) return true;
    const group = leaderSession?.clanCommandParty;
    if (group?.active) return group.members.size + Number(reservations?.size || 0) < MAX_PARTY_MEMBERS;
    return membersForLeader(leaderSession).length + Number(reservations?.size || 0) < MAX_COMPANIONS;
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
    const members = [leaderSession, ...membersForLeader(leaderSession)]
        .filter(isAliveOnline);

    if (!target?.fetchLocX || !target?.fetchLocY) {
        return members;
    }

    return members.filter((memberSession) => (
        memberSession.actor?.fetchLocX &&
        distance2d(memberSession.actor, target) <= PARTY_LOOT_RADIUS
    ));
}

function randomMember(members) {
    if (members.length === 0) return null;
    const index = Math.min(members.length - 1, Math.floor(Math.random() * members.length));
    return members[index];
}

function nextTurnMember(leaderSession, members, canReceive = () => true) {
    if (members.length === 0) return null;

    const settings = settingsForLeader(leaderSession);
    const rawLastIndex = Number(settings.itemLastLootIndex);
    const lastIndex = Number.isFinite(rawLastIndex) ? rawLastIndex : -1;
    for (let offset = 1; offset <= members.length; offset++) {
        const nextIndex = (lastIndex + offset) % members.length;
        if (!canReceive(members[nextIndex])) continue;
        settings.itemLastLootIndex = nextIndex;
        return members[nextIndex];
    }
    return null;
}

function canPickupLoot(session) {
    if (!session?.partyCompanion && !autonomousLootBot(session)) return true;
    return settingsForLeader(partyLeaderSession(session)).lootPickupEnabled !== false;
}

function cancelGroundPickup(session) {
    const actor = session?.actor;
    if (!actor) return;
    if (session.partyGroundPickupInProgress || actor.storedPickup) {
        // Support may already own automation after interrupting a pickup.
        if (!actor.state?.fetchCasts?.()) actor.automation?.abortAll?.(actor);
        actor.state?.setPickinUp?.(false);
    }
    session.partyGroundPickupAttempt = Number(session.partyGroundPickupAttempt || 0) + 1;
    session.partyGroundPickupQueue = [];
    session.partyGroundPickupInProgress = false;
    session.partyGroundPickupRun = null;
    delete actor.storedPickup;
}

// The run to the head drop is in flight: Automation has not dropped the
// pickup this body requested (any abort of its movement changes the generation).
function groundPickupRunning(session) {
    const run = session?.partyGroundPickupRun;
    return run != null && Number(session.actor?.automation?.pickupGeneration || 0) === run;
}

// This body is collecting: it has taken its head drop and the take is still
// live, either waiting for its own swing to end (C4: no pickup while
// attacking; no run requested yet) or running to it. A take whose run was
// dropped is released at the next pickup tick, and a dead or offline body
// collects nothing.
function collectingGroundLoot(session) {
    return !!session?.partyGroundPickupInProgress && isAliveOnline(session)
        && (session.partyGroundPickupRun == null || groundPickupRunning(session));
}

function canPickGroundLoot(session, leaderSession, item) {
    const actor = session?.actor;
    if (!canPickupLoot(session)) return false;
    if (!(isActiveCompanion(session, leaderSession) || autonomousLootBot(session)
        && partyLeaderSession(session) === leaderSession) || !isAliveOnline(session)) return false;
    // A finished fight often leaves the whole party seated.  Ground loot is
    // still available then: the chosen companion stands, picks it up and the
    // normal following/resting logic puts it back into formation afterwards.
    if (['getting_buffed', 'shopping', 'merchant'].includes(session.plan)) return false;
    const pullState = leaderSession?.partyPullState || {};
    if (
        ['approach', 'aggro', 'return'].includes(pullState.phase) &&
        Number(actor?.fetchId?.()) === Number(pullState.pullerId || 0)
    ) return false;
    // Companion pickup uses the server-side queue.  A stale storedPickup is
    // from the player ValidatePosition path and will never complete for a bot;
    // leaving it in place permanently excludes that companion from all later
    // ground drops.
    if (actor?.storedPickup) {
        delete actor.storedPickup;
    }
    return distance2d(actor, item) <= PARTY_GROUND_LOOT_LEASH_RADIUS;
}

// A pickup is one straight run (Automation.pickupRun). A body with no
// straight run to within reach of the drop does not take it. Our choice: a bot
// does not walk round an obstacle to a drop; the drop waits on the ground for
// a member with a clear line, or for this body from where it stands at a
// later loot scan.
function reachesGroundLoot(session, item) {
    return invoke('GameServer/Automation').pickupRun(session.actor, item).inReach;
}

function autonomousLootBot(session) {
    return !!session && !session.partyCompanion && (session.hotBackgroundPartyId
        || session.botSession === true || String(session.accountId || '').startsWith('bot_'));
}

function groundLootPickers(leaderSession) {
    const group = leaderSession?.clanCommandParty;
    if (group?.active) return invoke('GameServer/Bot/AI/ClanCommandParty').roster(group);
    return [...(autonomousLootBot(leaderSession) ? [leaderSession] : []), ...membersForLeader(leaderSession)];
}

function isOwnedPartyGroundLoot(leaderSession, item) {
    const owner = groundLootOwnerKey(leaderSession);
    return !!owner && GroundItems.ownerOf(item) === owner;
}

// The drops on the ground made for this leader's party (GroundItems).
function groundLootOwnerId(session) {
    const owner = partyLeaderSession(session);
    return owner?.clanCommandParty?.lootLeaderId || Number(owner?.actor?.fetchId?.() || 0);
}

function groundLootOwnerKey(session) {
    return partyLeaderSession(session)?.clanCommandParty?.lootKey || groundLootOwnerId(session);
}

function ownedGroundLoot(leaderSession) {
    return GroundItems.ownedBy(world().items, groundLootOwnerKey(leaderSession));
}

function isInsidePartyGroundLootLeash(leaderSession, item) {
    const anchor = leaderSession?.clanCommandParty?.active ? leaderSession.clanCommandParty.commander.actor : leaderSession?.actor;
    return !!anchor && distance2d(anchor, item) <= PARTY_GROUND_LOOT_LEASH_RADIUS;
}

function partyCombatInProgress(leaderSession) {
    // While the designated puller is travelling, its own movement/aggro must
    // not keep old drops locked. Every other real hostile action still does.
    return PartyCombatState.isActive(leaderSession, { ignoreTravellingPuller: true });
}

function canLootDuringCombat(session, leaderSession, item) {
    return invoke('GameServer/Bot/AI/PartyCombatLootPolicy').allowed(
        session, leaderSession, item, [leaderSession, ...membersForLeader(leaderSession)]
    );
}

function groundPickupNeedsAttention(session, leaderSession, item) {
    const pull = leaderSession?.partyPullState || {};
    return !!session.pvpDefense
        || session.actor?.isDead?.() || session.actor?.state?.fetchCasts?.()
        || session.pendingSupportApproach || Number(session.pendingSupportCast?.expiresAt || 0)>Date.now()
        || [leaderSession, ...membersForLeader(leaderSession)].some(member=>member?.actor?.isDead?.())
        || ['getting_buffed','shopping','merchant'].includes(session.plan)
        || ['approach','aggro','return'].includes(pull.phase) && Number(session.actor.fetchId())===Number(pull.pullerId || 0)
        || ((partyCombatInProgress(leaderSession) || hasCampThreat(leaderSession)) && !canLootDuringCombat(session,leaderSession,item));
}

function queuedGroundLootIds(leaderSession) {
    return new Set(groundLootPickers(leaderSession)
        .flatMap((memberSession) => memberSession.partyGroundPickupQueue || [])
        .map((entry) => Number(entry?.id || 0))
        .filter(Boolean));
}

// The party's bags as the pickup claim reads them (PickupCapacity): a drop the
// claim refused for room (PickupItem) waits until this changes, instead of
// sending a companion to it again on every scan.
function lootBagsKey(leaderSession) {
    return [leaderSession, ...membersForLeader(leaderSession)].map(member => {
        const backpack = member?.actor?.backpack;
        return `${backpack?.fetchItems?.().length}:${backpack?.fetchTotalLoad?.()}:${member?.actor?.fetchMaxLoad?.()}`;
    }).join('|');
}

function availableGroundLoot(leaderSession) {
    const members = [leaderSession, ...membersForLeader(leaderSession)]
        .filter(isAliveOnline);
    const queuedIds = queuedGroundLootIds(leaderSession);
    let bags;
    return [...ownedGroundLoot(leaderSession)]
        .filter((item) => item?.fetchId && item?.fetchLocX && item?.fetchLocY)
        .filter((item) => !queuedIds.has(Number(item.fetchId())))
        .filter((item) => item.partyLootRefusedBags === undefined || item.partyLootRefusedBags !== (bags ??= lootBagsKey(leaderSession)))
        .filter((item) => isInsidePartyGroundLootLeash(leaderSession, item))
        .filter((item) => members.some((memberSession) => distance2d(memberSession.actor, item) <= PARTY_GROUND_LOOT_LEASH_RADIUS))
        .sort((a, b) => Number(a.fetchId()) - Number(b.fetchId()));
}

function hasCampThreat(leaderSession) {
    if (!world().user?.sessions) return false;

    const threat = PartyAwareness.findThreatTargetingPartyProjected(leaderSession);
    if (!threat) return false;

    const pullState = leaderSession?.partyPullState || {};
    const travellingPull = ['approach', 'aggro', 'return'].includes(pullState.phase);
    // The single mob a distant puller is deliberately bringing home is not
    // camp combat yet. Any other incoming target must preempt ground pickup.
    return !(
        travellingPull &&
        Number(threat.actor?.fetchId?.()) === Number(pullState.targetId || 0)
    );
}

function reconcileGroundLoot(looterSession) {
    const leaderSession = partyLeaderSession(looterSession);
    if (!leaderSession || settingsForLeader(leaderSession).lootPickupEnabled === false) return 0;
    // Nothing of the party's on the ground and no pickup queued: no work, and
    // no combat or threat question to ask (most hot hunters, most ticks).
    if (ownedGroundLoot(leaderSession).size === 0
        && !groundLootPickers(leaderSession).some(member => member.partyGroundPickupQueue?.length)) return 0;

    const now = Date.now();
    if (now - Number(leaderSession.lastGroundLootScanAt || 0) < GROUND_LOOT_SCAN_INTERVAL_MS) return 0;
    const combat = partyCombatInProgress(leaderSession) || hasCampThreat(leaderSession);
    if (combat && !groundLootPickers(leaderSession).some(member=>member.partyCompanion
        && invoke('GameServer/Bot/AI/PartyCombatLootPolicy').idleSupport(member.actor)
        && (collectingGroundLoot(member) || now-Number(member.partyCombatLootReadyAt || 0)<=1500))) return 0;
    if (combat) {
        // Pending orders assigned before combat may belong to a fighter.
        // Release them for an idle support; never replace an in-flight FIFO.
        for (const member of groundLootPickers(leaderSession)) {
            const queue = member.partyGroundPickupQueue || [];
            for (let index=queue.length-1;index>=0;index--) {
                if (index===0 && collectingGroundLoot(member)) continue;
                const item = (world().items?.spawns || []).find(item=>Number(item.fetchId())===Number(queue[index].id));
                if (!canLootDuringCombat(member,leaderSession,item)) queue.splice(index,1);
            }
        }
    }
    const items = availableGroundLoot(leaderSession);
    // While the party has drops nobody could take (combat, out of the leash,
    // no room), they are retried at most every GROUND_LOOT_SCAN_INTERVAL_MS
    // for the whole party: what frees them (combat end, a picker walking
    // back) has no one event. Fresh NPC drops do not wait for this scan:
    // NpcRewards queues them directly at spawn; a finished pickup reconciles.
    leaderSession.lastGroundLootScanAt = now;
    if (items.length === 0) return 0;

    return items
        .reduce((assigned, item) => assigned + Number(!!queueRandomGroundPickup(leaderSession, item)), 0);
}

function nearestGroundLootPicker(looterSession, item) {
    const leaderSession = partyLeaderSession(looterSession);
    if (!leaderSession || !item || settingsForLeader(leaderSession).lootPickupEnabled === false) return null;
    if (!isOwnedPartyGroundLoot(leaderSession, item) || !isInsidePartyGroundLootLeash(leaderSession, item)) return null;

    const pickers = groundLootPickers(leaderSession)
        .filter((memberSession) => canPickGroundLoot(memberSession, leaderSession, item))
        .sort((a, b) => (
            distance2d(a.actor, item) - distance2d(b.actor, item) ||
            Number(a.actor.fetchId()) - Number(b.actor.fetchId())
        ));
    if (partyCombatInProgress(leaderSession) || hasCampThreat(leaderSession)) {
        const ready = pickers.find(member=>canLootDuringCombat(member,leaderSession,item) && reachesGroundLoot(member,item));
        if (ready) return ready;
    }
    return pickers.find(member => reachesGroundLoot(member, item)) || null;
}

function startQueuedGroundPickup(pickerSession) {
    const picker = pickerSession?.actor;
    if (!canPickupLoot(pickerSession)) {
        if (pickerSession?.partyGroundPickupInProgress || pickerSession?.partyGroundPickupQueue?.length || picker?.storedPickup) {
            cancelGroundPickup(pickerSession);
        }
        return false;
    }
    const queue = pickerSession?.partyGroundPickupQueue;
    if (!picker || !queue?.length) return false;
    const now = Date.now();
    const leaderSession = partyLeaderSession(pickerSession);
    const pullState = leaderSession?.partyPullState || {};
    const pickup = queue[0];
    const queuedItem = (world().items?.spawns || [])
        .find((item) => Number(item?.fetchId?.()) === Number(pickup?.id));
    const partyNeedsAttention = groundPickupNeedsAttention(pickerSession,leaderSession,queuedItem);
    const invalidPickup = !queuedItem ||
        !isOwnedPartyGroundLoot(leaderSession, queuedItem) ||
        !isInsidePartyGroundLootLeash(leaderSession, queuedItem) ||
        distance2d(picker, queuedItem) > PARTY_GROUND_LOOT_LEASH_RADIUS;
    if (pickerSession.partyGroundPickupInProgress) {
        const running = groundPickupRunning(pickerSession);
        // This is a handled AI action. Falling through into FollowingState
        // would issue a formation move, cancel the pickup timer and make the
        // bot visibly run out and back without collecting anything. Combat,
        // revival and a broken leash still outrank loot and must reclaim the
        // current tick immediately.
        if ((running || picker.state?.fetchHits?.()) && !partyNeedsAttention && !invalidPickup) return true;
        // No run is in flight any more: the swing it waited for has ended, or
        // a competing order made Automation drop the run without PickupExec's
        // completion. The head drop is released here and taken again below.
        // A support cast may already have taken ownership of automation.
        if (running && !picker.state?.fetchCasts?.()) picker.automation?.abortAll?.(picker);
        picker.state?.setPickinUp?.(false);
        pickerSession.partyGroundPickupInProgress = false;
        pickerSession.partyGroundPickupRun = null;
        // Invalidate a completion that was already queued before abortAll.
        // The item stays queued across transient combat and can retry later.
        pickerSession.partyGroundPickupAttempt = Number(pickerSession.partyGroundPickupAttempt || 0) + 1;
        if (invalidPickup) queue.shift();
        if (partyNeedsAttention || invalidPickup) return false;
    }
    // A queued drop is lower priority than a resurrection.  This also
    // protects queues that were assigned before a companion died, rather
    // than letting the only living support bot run away from the corpse.
    if ([leaderSession, ...membersForLeader(leaderSession)].some((memberSession) => memberSession?.actor?.isDead?.())) {
        return false;
    }
    // Re-check transient plans at execution time. A queue may have been
    // built while following and become stale after it starts a town/support
    // action. Merely assigning a bot as puller is not combat: when no pull
    // is in progress it may collect ground loot like every other companion.
    if (
        ['getting_buffed', 'shopping', 'merchant'].includes(pickerSession.plan) ||
        (
            ['approach', 'aggro', 'return'].includes(pullState.phase) &&
            Number(picker.fetchId?.()) === Number(pullState.pullerId || 0)
        )
    ) return false;
    if (partyNeedsAttention || picker.state?.fetchCasts?.()
        || Number(pickerSession.pendingSupportCast?.expiresAt || 0) > now) return false;
    if (picker.state?.fetchPickinUp?.()) return false;

    if (!queuedItem ||
        !isOwnedPartyGroundLoot(leaderSession, queuedItem) ||
        !isInsidePartyGroundLootLeash(leaderSession, queuedItem) ||
        !canPickGroundLoot(pickerSession, leaderSession, queuedItem) ||
        !reachesGroundLoot(pickerSession, queuedItem)) {
        queue.shift();
        return startQueuedGroundPickup(pickerSession);
    }
    pickerSession.partyGroundPickupInProgress = true;
    if (partyCombatInProgress(leaderSession) || hasCampThreat(leaderSession)) {
        pickerSession.roleDecision = {
            role:BotRoles.inferRole(picker),action:'collect_party_loot',reason:'safe_combat_loot',
            targetId:pickup.id,at:now
        };
    }
    const attempt = Number(pickerSession.partyGroundPickupAttempt || 0) + 1;
    pickerSession.partyGroundPickupAttempt = attempt;
    pickerSession.partyGroundPickupRun = null;
    // A body collects after its own swing, never inside it (C4: no pickup
    // while attacking). The drop is its next action; the swing's end runs it.
    if (picker.state?.fetchHits?.()) return true;
    if (picker.state?.fetchSeated?.()) {
        posture(pickerSession, picker, false);
    }
    const Generics = invoke(path.actor);
    Generics.stopAutomation(pickerSession, picker);
    pickerSession.partyGroundPickupRun = Number(picker.automation?.pickupGeneration || 0);
    Generics.pickupExec(pickerSession, picker, pickup, () => {
        if (Number(pickerSession.partyGroundPickupAttempt) !== attempt) return;
        picker.state?.setPickinUp?.(false);
        if (queue[0]?.id === pickup.id) {
            queue.shift();
        } else {
            const index = queue.findIndex((entry) => entry.id === pickup.id);
            if (index >= 0) queue.splice(index, 1);
        }
        pickerSession.partyGroundPickupInProgress = false;
        pickerSession.partyGroundPickupRun = null;
        startQueuedGroundPickup(pickerSession);
        // A completed queue entry can make another idle ground drop eligible
        // immediately. Do not wait for a later AI cadence just because the
        // original drop was assigned while the party was still fighting.
        reconcileGroundLoot(pickerSession);
    }, () => pickerSession.actor === picker
        && canPickupLoot(pickerSession)
        && Number(pickerSession.partyGroundPickupAttempt) === attempt
        && partyLeaderSession(pickerSession) === leaderSession
        && isOwnedPartyGroundLoot(leaderSession,queuedItem)
        && isInsidePartyGroundLootLeash(leaderSession,queuedItem)
        && !groundPickupNeedsAttention(pickerSession,leaderSession,queuedItem));
    return true;
}

function queueRandomGroundPickup(looterSession, item) {
    const pickerSession = nearestGroundLootPicker(looterSession, item);
    if (!pickerSession) return null;

    const pickup = { id: item.fetchId() };
    // Keep an independent FIFO because a mob can drop Adena and items in
    // the same reward pass while Automation has only one pickup timer.
    pickerSession.partyGroundPickupQueue ??= [];
    pickerSession.partyGroundPickupQueue.push(pickup);
    startQueuedGroundPickup(pickerSession);
    return pickerSession;
}

function roleFormationSlot(session, members, { distinct = false } = {}) {
    const index = Math.max(0, members.indexOf(session));
    const role = BotRoles.inferRole(session?.actor);
    const sameRoleIndex = members
        .filter((memberSession) => BotRoles.inferRole(memberSession.actor) === role)
        .sort((a, b) => Number(a.actor?.fetchId?.()) - Number(b.actor?.fetchId?.()))
        .indexOf(session);
    const offsets = ROLE_FORMATION_OFFSETS[role] || FORMATION_OFFSETS;
    const ordinal = Math.max(0, sameRoleIndex);
    const offset = offsets[ordinal % offsets.length];
    const row = distinct ? Math.floor(ordinal / offsets.length) : 0;
    return { index, role, offset: row ? { ...offset, locX: offset.locX - 110 * row } : offset };
}

function formationSlotFor(companionSession) {
    return roleFormationSlot(companionSession, membersForLeader(companionSession?.followPlayerSession));
}

function formationPosition(center, offset, head, scale = 1) {
    // C4 heading is a 16-bit turn where zero faces +X.
    const radians = (Number(head || 0) / 65536) * Math.PI * 2;
    const cos = Math.cos(radians);
    const sin = Math.sin(radians);
    return {
        locX: Math.round(center.locX + scale * (offset.locX * cos - offset.locY * sin)),
        locY: Math.round(center.locY + scale * (offset.locX * sin + offset.locY * cos)),
        locZ: center.locZ
    };
}

function formationTargetFor(companionSession) {
    const commandTarget = invoke('GameServer/Bot/AI/ClanCommandParty').formationTarget(companionSession);
    if (commandTarget) return commandTarget;
    const leader = companionSession?.followPlayerSession?.actor;
    if (!leader) return null;

    const slot = formationSlotFor(companionSession);
    const regroup = regroupDirective(companionSession.followPlayerSession);
    if (regroup && regroup.memberIds.includes(Number(companionSession.actor?.fetchId?.()))) {
        const members = membersForLeader(companionSession.followPlayerSession)
            .filter((member) => regroup.memberIds.includes(Number(member.actor?.fetchId?.())));
        const count = Math.max(1, members.length);
        const angle = ((Math.PI * 2) * slot.index / count) +
            ((Number(leader.fetchHead?.() || 0) / 65536) * Math.PI * 2);
        return {
            locX: Math.round(leader.fetchLocX() + Math.cos(angle) * regroup.radius),
            locY: Math.round(leader.fetchLocY() + Math.sin(angle) * regroup.radius),
            locZ: leader.fetchLocZ(),
            slot: slot.index,
            regroup: true
        };
    }
    const center = { locX: leader.fetchLocX(), locY: leader.fetchLocY(), locZ: leader.fetchLocZ() };
    return { ...formationPosition(center, slot.offset, leader.fetchHead?.()), slot: slot.index };
}

function regroupDirective(leaderSession, now = Date.now()) {
    const directive = leaderSession?.partyRegroupDirective;
    if (!directive) return null;
    if (Number(directive.expiresAt || 0) <= now) {
        delete leaderSession.partyRegroupDirective;
        return null;
    }
    return directive;
}

function regroupActive(leaderSession, now = Date.now()) {
    const directive = regroupDirective(leaderSession, now);
    if (!directive?.active) return false;
    const members = membersForLeader(leaderSession)
        .filter((member) => directive.memberIds.includes(Number(member.actor?.fetchId?.())));
    const complete = members.length === 0 || members.every((member) => {
        const target = formationTargetFor(member);
        return target && distance2d(member.actor, {
            fetchLocX: () => target.locX,
            fetchLocY: () => target.locY
        }) <= 55;
    });
    if (complete) {
        delete leaderSession.partyRegroupDirective;
        return false;
    }
    return true;
}

// A guide visit that is the return from a death respawn walks back by its own
// safe-teleport gate; a recall does not cut it.
function returnsByItself(member) {
    return member.plan === 'getting_buffed' && member.resumeAfterBuff?.waitForSafePartyReturn === true;
}

// A town errand or guide visit of a companion ends where it stands; the
// leader's recall (Regroup, summon) is answered by following again.
function endTownErrand(member) {
    if (returnsByItself(member)) return;
    const kind = member.companionShopping?.kind || (member.plan === 'getting_buffed' ? 'newbie_guide' : undefined);
    const ended = member.plan === 'shopping' || member.plan === 'getting_buffed';
    if (member.plan === 'shopping') invoke('GameServer/Bot/AI/States/ShoppingState').endCompanionErrand(member, member.actor);
    else if (member.plan === 'getting_buffed') invoke('GameServer/Bot/AI/States/GettingBuffedState').endCompanionVisit(member, member.actor);
    if (ended) {
        member.roleDecision = {
            role: BotRoles.inferRole(member.actor),
            action: 'recall',
            reason: 'recalled_by_leader',
            errand: kind,
            at: Date.now()
        };
    }
}

function beginRegroup(leaderSession, options = {}) {
    const leader = leaderSession?.actor;
    if (!leader) return { ok: false, reason: 'missing_party_leader' };
    // A companion on a hidden supply errand is left alone (its escape cast
    // would break on the action cancel); the regroup does not wait for it.
    const SupplyErrand = invoke('GameServer/Bot/AI/BotSupplyErrand');
    // The leader's Regroup is answered by every companion except one on a
    // player-requested supply errand or keeping a store; a town errand or
    // guide visit ends and the companion comes back.
    const allMembers = membersForLeader(leaderSession).filter((member) => !SupplyErrand.ownsCompanion(member));
    const members = allMembers.filter((member) => member.plan !== 'merchant' && !returnsByItself(member));
    if (members.length === 0) return { ok: false, reason: 'no_party_companions' };
    const requestedRadius = Number(options.radius);
    const radius = Math.max(MIN_REGROUP_RADIUS, Math.min(
        MAX_REGROUP_RADIUS,
        Number.isFinite(requestedRadius) ? Math.round(requestedRadius) : DEFAULT_REGROUP_RADIUS
    ));

    leaderSession.partyRegroupDirective = {
        active: true,
        radius,
        memberIds: members.map((member) => Number(member.actor.fetchId())),
        startedAt: Date.now(),
        expiresAt: Date.now() + REGROUP_TTL_MS,
        requestedBy: options.requestedBy || leader.fetchId?.() || null
    };
    // Cancel the current delivery, not the configured pull policy. Once the
    // compact formation is reached (or expires), normal pulling may resume.
    leaderSession.partyPullState = {};
    members.forEach((member) => {
        endTownErrand(member);
        cancelCompanionAction(member);
        member.botStay = false;
        member.stayLocation = null;
        member.plan = 'following';
        member.currentTargetId = undefined;
        member.lastFollowMoveTarget = null;
        member.actor?.unselect?.();
        BotEventJournal.record({
            playerId: leader.fetchId?.(),
            botId: member.actor?.fetchId?.(),
            eventType: 'party_regroup',
            summary: `${leader.fetchName?.() || 'Leader'} called the party into a compact formation.`,
            weight: 3,
            dedupeKey: `regroup:${leader.fetchId?.()}:${leaderSession.partyRegroupDirective.startedAt}`,
            meta: { radius, affected: members.length }
        });
    });
    return {
        ok: true,
        radius,
        affected: members.length,
        deferred: allMembers.length - members.length,
        expiresAt: leaderSession.partyRegroupDirective.expiresAt
    };
}

function holdParty(leaderSession) {
    const leader = leaderSession?.actor;
    if (!leader) return { ok: false, reason: 'missing_party_leader' };
    // A companion on a hidden supply errand is left alone: its return places it
    // beside the leader and would never clear a Hold anchor stored in town.
    const SupplyErrand = invoke('GameServer/Bot/AI/BotSupplyErrand');
    const members = membersForLeader(leaderSession)
        .filter((member) => !['shopping', 'getting_buffed', 'merchant'].includes(member.plan))
        .filter((member) => !SupplyErrand.ownsCompanion(member));
    if (!members.length) return { ok: false, reason: 'no_party_companions' };

    // A hold order is a per-member position anchor. It intentionally does not
    // change the configured pull policy permanently; regroup/follow can clear
    // the temporary order later.
    delete leaderSession.partyRegroupDirective;
    leaderSession.partyPullState = {};
    members.forEach((member) => {
        cancelCompanionAction(member);
        member.botStay = true;
        member.stayLocation = {
            locX: member.actor.fetchLocX(),
            locY: member.actor.fetchLocY(),
            locZ: member.actor.fetchLocZ()
        };
        member.currentTargetId = undefined;
        member.lastFollowMoveTarget = null;
        member.plan = 'following';
        member.actor.unselect?.();
    });
    return { ok: true, affected: members.length };
}

function partyActorsForLeader(leaderSession) {
    return [leaderSession?.actor, ...membersForLeader(leaderSession).map((memberSession) => memberSession.actor)]
        .filter((actor) => actor?.fetchIsOnline?.() !== false);
}

function positionChanged(session, actor) {
    const previous = session?.lastPartyPosition;
    const next = { locX: actor.fetchLocX(), locY: actor.fetchLocY(), locZ: actor.fetchLocZ() };
    session.lastPartyPosition = next;
    if (!previous) return true;

    const dx = next.locX - previous.locX;
    const dy = next.locY - previous.locY;
    const dz = next.locZ - previous.locZ;
    return (dx * dx) + (dy * dy) + (dz * dz) >= PARTY_POSITION_UPDATE_DISTANCE * PARTY_POSITION_UPDATE_DISTANCE;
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

    const memberSessions = membersForLeader(leaderSession);
    const members = memberSessions
        .map((session) => session.actor)
        .filter(Boolean);

    leaderSession.dataSendToMe(ServerResponse.partySmallWindowDeleteAll());
    if (members.length > 0) {
        leaderSession.dataSendToMe(ServerResponse.partySmallWindowAll(leader.fetchId(), distribution, members));
        sendPartyPositions(leaderSession, null, true);
        leaderSession.dataSendToMe(ServerResponse.partySpelled.fromActor(leader));
        memberSessions.forEach((memberSession) => {
            if (memberSession.actor) {
                leaderSession.dataSendToMe(ServerResponse.partySpelled.fromActor(memberSession.actor));
            }
        });
    }
}

function restoreJoiningCompanion(session, bot) {
    bot.automation?.stopReplenish?.();
    // Joining the player party is a recovery convenience, not a revive or
    // level-up: restore exactly the requested HP and MP, leaving CP intact.
    if (typeof bot.setHp === 'function' && typeof bot.fetchMaxHp === 'function') {
        bot.setHp(bot.fetchMaxHp());
    }
    if (typeof bot.setMp === 'function' && typeof bot.fetchMaxMp === 'function') {
        bot.setMp(bot.fetchMaxMp());
    }

    if (bot.state?.fetchSeated?.() === true) {
        posture(session, bot, false);
    }
}

function renderPanel(leaderSession) {
    if (!leaderSession?.actor) return;
    try {
        const CompanionControl = invoke('GameServer/World/Generics/NpcBypasses/CompanionControl');
        if (CompanionControl?.render) {
            CompanionControl.render(leaderSession);
        }
    } catch (err) {
        utils.infoWarn('BotParty', 'companion panel refresh failed: %s', err.message);
    }
}

function refreshLeaderView(leaderSession, options = {}) {
    if (leaderSession?.partyPresetOperation && !membersForLeader(leaderSession).length) {
        invoke('GameServer/Bot/AI/PlayerPartyPreset').cancel(leaderSession);
    }
    if (leaderSession?.commandParties?.size && !membersForLeader(leaderSession).length) {
        invoke('GameServer/Bot/AI/ClanCommandParty').dismissAll(leaderSession);
    }
    if (options.rebuildWindow !== false) {
        sendPartyWindow(leaderSession, distributionForLeader(leaderSession));
    }
    if (options.refreshPanel !== false) {
        renderPanel(leaderSession);
    }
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
    companionSession.plan = plan;
    companionSession.followPlayerSession = null;
    companionSession.partyCompanion = false;
    const ConstSession = invoke('GameServer/Bot/AI/ConstPartySession');
    const pausedConst = ConstSession.has(companionSession);
    if (!preserveTakeover && !pausedConst) invoke('GameServer/Bot/Population/BotLifeState').releasePlayerPartyTakeover(companionSession);
    refreshPartyMemberships([companionSession], invoke);
    companionSession.botStay = false;
    companionSession.stayLocation = null;
    companionSession.currentTargetId = undefined;
    companionSession.incomingThreatId = undefined;
    companionSession.incomingThreatAt = undefined;
    companionSession.partyPuller = false;
    companionSession.roleDecision = null;
    companionSession.lastPartyMemberUpdateAt = undefined;
    companionSession.lastPartyMemberDead = undefined;
    companionSession.actor?.unselect?.();
    if (pausedConst && !preserveConstActivity) ConstSession.resume(companionSession);
}

function clearPullerIfDetached(leaderSession, companionSession) {
    const settings = settingsForLeader(leaderSession);
    if (settings.pullMode !== 'bot' || Number(settings.pullerId || 0) !== Number(companionSession?.actor?.fetchId?.())) {
        return false;
    }
    settings.pullMode = 'auto';
    settings.pullerId = null;
    leaderSession.partyPullState = {};
    return true;
}

const PartyCompanionService = {
    isActiveCompanion,

    MAX_PARTY_MEMBERS,
    MAX_COMPANIONS,

    membersForLeader,

    hasCapacity,
    reserveCapacity,
    releaseCapacity,

    activeActorsForLeader(leaderSession) {
        return membersForLeader(leaderSession).map((session) => session.actor).filter(Boolean);
    },

    formationSlotFor,
    roleFormationSlot,
    formationPosition,

    formationTargetFor,

    staysOutOfTown,

    beginRegroup,
    endTownErrand,
    holdParty,

    regroupActive,

    sendPartyPositions,

    updatePosition(session, actor) {
        const leaderSession = partyLeaderSession(session);
        if (!leaderSession || !actor) return false;
        if (session !== leaderSession && !isActiveCompanion(session, leaderSession)) return false;
        return sendPartyPositions(leaderSession, session, false);
    },

    lootMembersForLeader,

    distributionForLeader,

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

    getSettings,

    canPickupLoot,
    cancelGroundPickup,

    updateSettings,

    rebuildWindow(leaderSession, distribution) {
        const effectiveDistribution = arguments.length > 1
            ? setDistribution(leaderSession, distribution)
            : distributionForLeader(leaderSession);
        sendPartyWindow(leaderSession, effectiveDistribution);
    },

    refreshPanel(leaderSession) {
        renderPanel(leaderSession);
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
        const leaderSession = partyLeaderSession(looterSession);
        const members = lootMembersForLeader(leaderSession, target);
        if (!leaderSession || members.length <= 1) return looterSession;

        const background = leaderSession.hotBackgroundPartyId
            ? invoke('GameServer/Bot/Population/BackgroundPartyState').find(leaderSession.hotBackgroundPartyId) : null;
        const agreement = background?.stats?.agreement;
        if (agreement) {
            const payer = agreement.help?.status === 'funded' && Number(agreement.help.itemId) === Number(selfId)
                ? members.find(member => Number(member.actor.fetchId()) === Number(agreement.help.payerId)) : null;
            if (payer) return payer;
            if (spoil && agreement.spoil === 'spoiler') return looterSession;
            if (agreement.mode === 'turn') return nextTurnMember(leaderSession, members, canReceive);
            if (agreement.mode === 'random') return randomMember(members.filter(canReceive));
            if (agreement.mode === 'need') {
                // Each bot's item value from the decision its body holds
                // (DecisionEvents.held): an item outside its listed values
                // scores 0, and so does the player, who holds no bot decision
                // (reached only with a party agreement, which player parties do not carry).
                // lazy: cycle DecisionEvents loads this module through its economy imports.
                const DecisionEvents = invoke('GameServer/Bot/AI/DecisionEvents');
                const scores = members.filter(canReceive).map(session => ({ session, value: world().isBotSession(session)
                    ? DecisionEvents.held(session).itemUsefulness(Number(selfId)) : 0 }));
                const best = Math.max(...scores.map(entry => Number(entry.value) || 0));
                return randomMember(scores.filter(entry => Number(entry.value) === best).map(entry => entry.session));
            }
        }
        const distribution = distributionForLeader(leaderSession);
        if (distribution === 1 || distribution === 2) {
            return randomMember(members.filter(canReceive));
        }
        if (distribution === 3 || distribution === 4) {
            return nextTurnMember(leaderSession, members, canReceive);
        }
        return members.includes(looterSession) ? looterSession : (leaderSession || looterSession);
    },

    adenaAllocations(looterSession, amount, target) {
        const total = Math.max(0, Math.floor(Number(amount) || 0));
        if (total <= 0) return [];

        const leaderSession = partyLeaderSession(looterSession);
        const members = lootMembersForLeader(leaderSession, target);
        if (!leaderSession || members.length <= 1) {
            return [{ session: looterSession, amount: total }];
        }

        const share = Math.floor(total / members.length);
        let remainder = total - (share * members.length);
        return members
            .map((memberSession) => {
                const extra = remainder > 0 ? 1 : 0;
                remainder -= extra;
                return { session: memberSession, amount: share + extra };
            })
            .filter((entry) => entry.amount > 0);
    },

    queueRandomGroundPickup,

    startQueuedGroundPickup,
    collectingGroundLoot,

    reconcileGroundLoot,
    groundLootLeader: partyLeaderSession,
    groundLootOwnerId,
    groundLootOwnerKey,
    lootBagsKey,

    bringToLeader(leaderSession, companionSession) {
        if (!isActiveCompanion(companionSession, leaderSession)) return false;
        let destination = formationTargetFor(companionSession);
        if (!destination) return false;
        // A formation offset inherits the leader's height. Follow the actual floor
        // from the leader before placing a body on a slope or beside a wall.
        const anchor = companionSession.clanCommandParty?.commander?.actor || leaderSession.actor;
        const geo = invoke('GameServer/Geodata/GeodataEngine');
        if (geo.hasGeo(anchor.fetchLocX(), anchor.fetchLocY())) {
            const floor = geo.straightMoveEnd(anchor.fetchLocX(), anchor.fetchLocY(), anchor.fetchLocZ(),
                destination.locX, destination.locY, destination.locZ);
            destination = { ...destination, locX: floor.locX, locY: floor.locY, locZ: floor.locZ };
        }
        if (require('../../Events/SevenSigns/World').blockedDungeon(companionSession.actor, destination)) return false;
        if (staysOutOfTown(companionSession.actor, destination)) return false;

        companionSession.lastFollowMoveTarget = null;
        companionSession.stuckTicks = 0;
        try {
            return invoke(path.actor).teleportTo(
                companionSession,
                companionSession.actor,
                destination,
                { urgentWakeup: true, siegeReason: 'party regroup' }
            ) !== false;
        } catch (err) {
            utils.infoWarn(
                'BotParty',
                'failed to bring %s to party leader: %s',
                companionSession.actor?.fetchName?.() || 'unknown',
                err.message || err
            );
            return false;
        }
    },

    canAttachRoster(leaderSession, companionSessions, options = {}) {
        const leader = leaderSession?.actor;
        const roster = Array.isArray(companionSessions) ? companionSessions : [];
        if (!leader || leader.fetchIsOnline?.() === false || leader.isDead?.()) {
            return { ok: false, reason: 'player_unavailable' };
        }
        if (membersForLeader(leaderSession).length > 0 || reservationsForLeader(leaderSession)?.size) {
            return { ok: false, reason: 'player_party_not_empty' };
        }
        if (roster.length < 2 || roster.length > MAX_COMPANIONS || new Set(roster).size !== roster.length) {
            return { ok: false, reason: 'invalid_party_roster' };
        }
        const expectedPartyId = options.expectedBackgroundPartyId || null;
        for (const companionSession of roster) {
            const bot = companionSession?.actor;
            if (!bot || bot.fetchIsOnline?.() === false || bot.isDead?.()) {
                return { ok: false, reason: 'party_member_unavailable' };
            }
            if (!require('../../AfkTrade/TradeMeetingService').canJoinParty(bot.fetchId(), companionSession.coldLifeState, companionSession)) {
                return { ok: false, reason: 'party_trade_busy' };
            }
            if (companionSession.partyCompanion === true || companionSession.followPlayerSession) {
                return { ok: false, reason: 'party_member_already_attached' };
            }
            if (companionSession.hotCompetitionCommit) {
                return { ok: false, reason: 'party_special_operation' };
            }
            if (expectedPartyId && companionSession.hotBackgroundPartyId !== expectedPartyId) {
                return { ok: false, reason: 'party_roster_changed' };
            }
        }
        return { ok: true, reason: 'ready' };
    },

    attachRoster(leaderSession, companionSessions, options = {}) {
        const roster = Array.isArray(companionSessions) ? companionSessions : [];
        const validation = this.canAttachRoster(leaderSession, roster, options);
        if (!validation.ok) return validation;

        const leader = leaderSession.actor;
        const statesById = new Map((options.lifeStates || [])
            .map((state) => [Number(state?.characterId || 0), state]));
        if (hasOwn(options, 'distribution')) {
            setDistribution(leaderSession, options.distribution);
        } else {
            settingsForLeader(leaderSession);
        }

        // Change runtime ownership for the whole roster before any party UI
        // or AI tick can observe a partly transferred autonomous party.
        roster.forEach((companionSession) => {
            const bot = companionSession.actor;
            cancelCompanionAction(companionSession);
            bot.automation?.stopReplenish?.();
            if (bot.state?.fetchSeated?.() === true) {
                posture(companionSession, bot, false);
            }
            companionSession.hotBackgroundPartyId = null;
            companionSession.coldLifeState = statesById.get(Number(bot.fetchId?.())) || companionSession.coldLifeState;
            companionSession.plan = 'following';
            companionSession.followPlayerSession = leaderSession;
            companionSession.partyCompanion = true;
            companionSession.botStay = false;
            companionSession.stayLocation = null;
            companionSession.currentTargetId = undefined;
            companionSession.incomingThreatId = undefined;
            companionSession.incomingThreatAt = undefined;
            companionSession.partyPuller = false;
            companionSession.roleDecision = null;
            companionSession.lastFollowMoveTarget = null;
            companionSession.stuckTicks = 0;
            companionSession.autoTaunt = settingsForLeader(leaderSession).pullMode !== 'off';
            bot.unselect?.();
            invoke('GameServer/Bot/BotAI').cancelScheduledTick(companionSession);
        });
        refreshPartyMemberships(roster, invoke);

        leaderSession.dataSendToMe?.(ServerResponse.joinParty(1));
        roster.forEach((companionSession) => {
            if (!this.bringToLeader(leaderSession, companionSession)) {
                invoke('GameServer/Bot/BotAI').wakeup(companionSession, { urgent: true });
            }
        });
        refreshLeaderView(leaderSession);

        roster.forEach((companionSession) => {
            const bot = companionSession.actor;
            BotEventJournal.record({
                playerId: leader.fetchId(),
                botId: bot.fetchId(),
                eventType: 'party_join',
                summary: `${bot.fetchName?.() || 'Companion'} joined ${leader.fetchName?.() || 'the player'}'s party with its full roster.`,
                weight: 5,
                dedupeKey: `party_takeover:${leader.fetchId()}:${bot.fetchId()}`,
                coalesceWindowMs: 5000,
                meta: { backgroundPartyId: options.expectedBackgroundPartyId || null }
            });
        });
        return { ok: true, reason: 'party_taken_over', count: roster.length };
    },

    attach(leaderSession, companionSession, options = {}) {
        const leader = leaderSession?.actor;
        const bot = companionSession?.actor;
        if (!leader || !bot) return false;
        if (!require('../../AfkTrade/TradeMeetingService').canJoinParty(bot.fetchId(), companionSession.coldLifeState, companionSession)) return false;
        // An autonomous hot roster has one lifecycle owner. Do not leave its
        // other actors orphaned by attaching a single member to a player.
        if (companionSession.hotBackgroundPartyId || companionSession.hotCompetitionCommit) return false;
        const reservation = options.capacityReservation || companionSession;
        if (!hasCapacity(leaderSession, companionSession, reservation)) return false;
        releaseCapacity(leaderSession, reservation);

        const previousLeader = companionSession.followPlayerSession;
        if (hasOwn(options, 'distribution')) {
            setDistribution(leaderSession, options.distribution);
        } else {
            distributionForLeader(leaderSession);
        }

        // A hot bot may accept while it is still fighting or moving in its
        // old solo context. Clear those server-owned timers before changing
        // ownership; unselecting or teleporting alone does not stop Attack.
        cancelCompanionAction(companionSession);

        if (options.sendJoin !== false) {
            leaderSession.dataSendToMe(ServerResponse.joinParty(1));
        }

        restoreJoiningCompanion(companionSession, bot);
        companionSession.plan = 'following';
        companionSession.followPlayerSession = leaderSession;
        companionSession.partyCompanion = true;
        companionSession.lastPartyMemberUpdateAt = 0;
        companionSession.lastPartyMemberDead = undefined;
        invoke('GameServer/Bot/AI/ClanCommandParty').memberAttached(leaderSession, companionSession);
        refreshPartyMemberships([companionSession], invoke);
        companionSession.botStay = false;
        companionSession.stayLocation = null;
        companionSession.currentTargetId = undefined;
        companionSession.partyPuller = false;
        companionSession.actor?.unselect?.();
        companionSession.autoTaunt = settingsForLeader(leaderSession).pullMode !== 'off';

        // Do not let an old solo AI timeout fire between the teleport packet
        // and its delayed authoritative position update. TeleportTo performs
        // one urgent wakeup after that update completes.
        invoke('GameServer/Bot/BotAI').cancelScheduledTick(companionSession);
        const arrivalPending = this.bringToLeader(leaderSession, companionSession);
        invoke('GameServer/Bot/AI/ClanCommandParty').applyMemberOrder(companionSession, { joining: true });

        if (previousLeader && previousLeader !== leaderSession) {
            refreshLeaderView(previousLeader);
        }

        refreshLeaderView(leaderSession);
        // If the actor could not teleport, preserve the old urgent catch-up
        // fallback rather than leaving it without a scheduled AI tick.
        if (!arrivalPending) {
            invoke('GameServer/Bot/BotAI').wakeup(companionSession, { urgent: true });
        }
        invoke('GameServer/Bot/AI/BotEventJournal').record({
            playerId: leader.fetchId(),
            botId: bot.fetchId(),
            eventType: 'party_join',
            summary: `${bot.fetchName?.() || 'Companion'} joined ${leader.fetchName?.() || 'the player'}'s party.`,
            weight: 5,
            dedupeKey: `party_join:${leader.fetchId()}:${bot.fetchId()}`,
            coalesceWindowMs: 5000
        });
        return true;
    },

    detach(leaderSession, companionSession, options = {}) {
        if (!isActiveCompanion(companionSession, leaderSession)) return false;

        const BotManager = invoke('GameServer/Bot/BotManager');
        const BotSocialMemory = invoke('GameServer/Bot/AI/BotSocialMemory');
        const event = options.event || null;
        const source = options.source || 'party';

        if (event) {
            BotSocialMemory.recordEvent(leaderSession, companionSession, event, source);
        }

        clearPullerIfDetached(leaderSession, companionSession);
        detachState(companionSession, options.plan || 'hunting', options.preserveTakeover === true, options.preserveConstActivity === true);

        if (options.message) {
            BotManager.botSay(companionSession, options.message);
        }

        refreshLeaderView(leaderSession, options);
        invoke('GameServer/Bot/AI/BotEventJournal').record({
            playerId: leaderSession.actor?.fetchId?.(),
            botId: companionSession.actor?.fetchId?.(),
            eventType: 'party_leave',
            summary: `${companionSession.actor?.fetchName?.() || 'Companion'} left the party.`,
            weight: 5,
            dedupeKey: `party_leave:${leaderSession.actor?.fetchId?.()}:${companionSession.actor?.fetchId?.()}`,
            coalesceWindowMs: 5000,
            meta: { event: event || null, source }
        });
        return true;
    },

    detachAll(leaderSession, options = {}) {
        if (leaderSession?.partyPresetOperation) invoke('GameServer/Bot/AI/PlayerPartyPreset').cancel(leaderSession);
        invoke('GameServer/Bot/AI/ClanCommandParty').dismissAll(leaderSession);
        const members = membersForLeader(leaderSession);
        const Takeover = invoke('GameServer/Bot/AI/PlayerPartyTakeover');
        const restoration = options.restoreAutonomousParty === false || members.some(member => invoke('GameServer/Bot/AI/ConstPartySession').has(member))
            ? null
            : Takeover.restorationTarget(leaderSession, members);
        members.forEach((memberSession) => {
            this.detach(leaderSession, memberSession, {
                ...options,
                preserveTakeover: !!restoration,
                rebuildWindow: false,
                refreshPanel: false
            });
        });
        refreshLeaderView(leaderSession, options);
        const constResumes = members.map(member => member.constPartyResumePromise).filter(Boolean);
        if (constResumes.length) leaderSession.constPartyResumePromise = Promise.all(constResumes);
        if (restoration) {
            const restorationPromise = Takeover.restoreAutonomousParty({
                ...restoration,
                companionSessions: members,
                source: options.source || 'player_party_released'
            }).catch((error) => {
                utils.infoWarn('BotParty', 'failed to restore autonomous party %s: %s',
                    restoration.partyId, error?.message || error);
                return { ok: false, reason: 'party_restore_failed' };
            }).then(async (result) => {
                if (!result?.ok) {
                    const Life = invoke('GameServer/Bot/Population/BotLifeState');
                    await Promise.all(members.map(member => Life.releasePlayerPartyTakeover(member)));
                }
                return result;
            });
            leaderSession.partyTakeoverRestorePromise = restorationPromise;
            restorationPromise.finally(() => {
                if (leaderSession.partyTakeoverRestorePromise === restorationPromise) {
                    leaderSession.partyTakeoverRestorePromise = null;
                }
            });
        }
        return members.length;
    },

    clearCompanion(companionSession, options = {}) {
        const leaderSession = companionSession?.followPlayerSession || null;
        if (!companionSession?.partyCompanion) return false;
        if (leaderSession) clearPullerIfDetached(leaderSession, companionSession);
        detachState(companionSession, options.plan || 'hunting', options.preserveTakeover === true, options.preserveConstActivity === true);
        if (leaderSession) {
            refreshLeaderView(leaderSession, options);
        }
        return true;
    },

    updateMember(companionSession, options = {}) {
        if (!companionSession?.followPlayerSession || companionSession.partyCompanion !== true || !companionSession.actor) {
            return false;
        }

        const leaderSession = companionSession.followPlayerSession;
        if (!leaderSession.actor?.fetchIsOnline?.()) return false;
        const actor = companionSession.actor;
        const dead = actor.state?.fetchDead?.() === true || Number(actor.fetchHp?.()) <= 0;
        const stateChanged = companionSession.lastPartyMemberDead !== undefined && companionSession.lastPartyMemberDead !== dead;
        const now = Date.now();
        if (options.force === true || stateChanged || now - Number(companionSession.lastPartyMemberUpdateAt || 0) >= PARTY_MEMBER_UPDATE_INTERVAL_MS) {
            leaderSession.dataSendToMe(ServerResponse.partySmallWindowUpdate(actor));
            companionSession.lastPartyMemberUpdateAt = now;
            companionSession.lastPartyMemberDead = dead;
        }
        // PartySpelled is sent by updateActorEffects when an effect actually
        // changes. Re-emitting it every bot AI tick flooded the C4 client.
        sendPartyPositions(leaderSession, companionSession, false);
        return true;
    }
};

module.exports = PartyCompanionService;
