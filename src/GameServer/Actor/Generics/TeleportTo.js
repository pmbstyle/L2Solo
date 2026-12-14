const ServerResponse = invoke('GameServer/Network/Response');

const COMPANION_TELEPORT_OFFSETS = [
    { locX: 80, locY: 0 },
    { locX: -80, locY: 0 },
    { locX: 0, locY: 80 },
    { locX: 0, locY: -80 },
    { locX: 60, locY: 60 },
    { locX: -60, locY: -60 },
    { locX: 60, locY: -60 },
    { locX: -60, locY: 60 }
];

function isBotSession(session) {
    return session?.botSession === true
        || session?.constructor?.name === 'BotSession'
        || String(session?.accountId || '').startsWith('bot_');
}

function commandPartyMembers(leaderSession) {
    if (!leaderSession?.commandParties?.size) return [];
    const ClanCommandParty = invoke('GameServer/Bot/AI/ClanCommandParty');
    return [...leaderSession.commandParties.values()]
        .filter((group) => ClanCommandParty.current(group))
        .flatMap((group) => ClanCommandParty.roster(group));
}

function syncPartyCompanions(leaderSession, destination, Generics, companions = null, options = {}) {
    if (isBotSession(leaderSession)) {
        return 0;
    }

    const PartyCompanionService = invoke('GameServer/Bot/AI/PartyCompanionService');
    const SupplyErrand = invoke('GameServer/Bot/AI/BotSupplyErrand');
    const activeCompanions = companions
        || [...new Set([...PartyCompanionService.membersForLeader(leaderSession), ...commandPartyMembers(leaderSession)])];
    let moved = 0;

    activeCompanions.forEach((companionSession) => {
        if (!companionSession?.actor || companionSession === leaderSession) {
            return;
        }

        // A hidden supply errand keeps its companion; the errand's return
        // places it beside the leader wherever the leader is by then.
        if (SupplyErrand.ownsCompanion(companionSession)) {
            return;
        }

        const companion = companionSession.actor;
        if (require('../../Events/SevenSigns/World').blockedDungeon(companion, destination)) return;
        if (PartyCompanionService.staysOutOfTown(companion, destination)) {
            return;
        }
        const offset = COMPANION_TELEPORT_OFFSETS[moved % COMPANION_TELEPORT_OFFSETS.length];
        const companionDestination = {
            locX: destination.locX + offset.locX,
            locY: destination.locY + offset.locY,
            locZ: destination.locZ
        };
        moved += 1;

        // A leader's teleport ends a field recovery attempt. Revive first because
        // TeleportTo deliberately rejects dead actors, then place every active
        // companion beside the leader instead of leaving it on the former spot.
        if (companion.isDead?.()) {
            Generics.revive(companionSession, companion, { delayMs: 0 });
        }
        if (companion.state?.fetchSeated?.() || companion.state?.fetchAnimated?.()) {
            clearTimeout(companion.postureTimer);
            companion.postureTimer = null;
            if (companion.castleChair != null) companion.castleChair = null;
            companion.state.setSeated?.(false);
            companion.state.setAnimated?.(false);
        }

        companionSession.deathTimerStart = undefined;
        companionSession.currentTargetId = undefined;
        companionSession.incomingThreatId = undefined;
        companionSession.incomingThreatAt = undefined;
        companionSession.returnToPartyAfterSupport = false;
        companionSession.resumeAfterBuff = undefined;
        companionSession.companionShopping = undefined;
        companionSession.shoppingTarget = undefined;
        companionSession.preShopLocation = undefined;
        companionSession.plan = 'following';
        // Keep an explicit Hold order, but move its anchor to the leader's new
        // location. A teleport must not silently turn a player command off.
        companionSession.stayLocation = companionSession.botStay ? { ...companionDestination } : null;
        companion.unselect?.();
        Generics.teleportTo(
            companionSession,
            companion,
            companionDestination,
            options.immediate ? { immediate: true, followCompanions: false } : { followCompanions: false }
        );
    });

    return moved;
}

function teleportTo(session, actor, coords, options = {}) {
    const Generics = invoke(path.actor);

    if (actor.isDead() && !options.allowDead) {
        return false;
    }
    if (!isBotSession(session)) invoke('GameServer/Bot/AI/BotRaidSafety').endPlayerPartyRaid(session);

    // NOTE: Do NOT override coords.locZ with GeodataEngine.getHeight() here.
    // Teleport destinations (from teleports.json, spawn coords, etc.) already have
    // correct Z values taken from authentic L2J server data. Overriding with geodata
    // produces wrong Z (e.g. underground layer, water level) causing the actor to
    // fall through terrain. Geodata Z-correction is only appropriate during movement.

    actor.clearDestId();
    actor.automation.abortAll(actor);
    if (session.playerSiegeCastle) {
        const from = { locX: actor.fetchLocX(), locY: actor.fetchLocY(), locZ: actor.fetchLocZ() };
        require('../../Siege/MovementReport').record(session, 'teleport', Math.round(Math.hypot(
            coords.locX - from.locX, coords.locY - from.locY, coords.locZ - from.locZ)), {
            from, to: coords, reason: options.siegeReason || 'unspecified', previousAction: session.lastDecision?.action
        });
    }
    const PetTravel = invoke('GameServer/Pets/PetTravel');
    const movedPets = PetTravel.begin(session, actor);
    const teleportId = actor.teleportSequence = (actor.teleportSequence || 0) + 1;
    const pendingTeleport = session.pendingActorTeleport = { actor, sequence: teleportId, destination: coords };
    session.dataSendToMeAndOthers(ServerResponse.teleportToLocation(actor.fetchId(), coords), actor);

    // Turns out to be a viable solution
    const arrive = () => {
        if (actor.teleportSequence !== teleportId || session.actor !== actor) {
            if (session.pendingActorTeleport === pendingTeleport) {
                delete session.pendingActorTeleport;
                invoke('GameServer/World/World').notifyUserStateChanged(session);
            }
            return;
        }
        Generics.updatePosition(session, actor, coords, { immediateNpcInfo: true, forceRefresh: true });
        PetTravel.finish(session, actor, movedPets, coords);
        // A player lands among bots the client is loading: they are shown now, not at
        // the next activation scan.
        if (!isBotSession(session)) invoke('GameServer/Bot/Population/PopulationService').requestPhaseScan(actor.fetchId());

        // The leader must be at the destination before companions receive an
        // AI wakeup. Otherwise their follow tick still reads the old leader
        // position and immediately schedules a catch-up teleport backwards.
        if (options.followCompanions !== false) syncPartyCompanions(session, coords, Generics, null, options);
        if (session.pendingActorTeleport === pendingTeleport) {
            delete session.pendingActorTeleport;
            invoke('GameServer/World/World').notifyUserStateChanged(session);
        }

        if (typeof options.onArrival === 'function') {
            Promise.resolve().then(() => options.onArrival(coords)).catch(error => {
                utils.infoWarn('TeleportTo', 'arrival delivery failed for %d: %s', actor.fetchId(), error.message);
            });
        }

        // Wake up bot AI after teleportation is complete and position updated
        if (session.aiActive) {
            const BotAI = invoke('GameServer/Bot/BotAI');
            BotAI.wakeup(session, { urgent: options.urgentWakeup === true });
        }
    };
    if (options.immediate) arrive();
    else setTimeout(arrive, 1000);
    return true;
}

module.exports = teleportTo;
module.exports.syncPartyCompanions = syncPartyCompanions;
