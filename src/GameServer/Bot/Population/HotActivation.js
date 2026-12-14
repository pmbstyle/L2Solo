const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const BackgroundPartyState = invoke('GameServer/Bot/Population/BackgroundPartyState');
const Metrics = invoke('GameServer/Bot/Population/PopulationMetrics');
const ActivationPlacement = invoke('GameServer/Bot/Population/ActivationPlacement');
const CraftShopService = invoke('GameServer/Bot/Economy/CraftShopService');
const ColdSimulationOwner = invoke('GameServer/Bot/Population/ColdSimulationOwner');
const ColdSimulationCoordinator = invoke('GameServer/Bot/Population/ColdSimulationCoordinator');
const ColdTrip = invoke('GameServer/Bot/Population/ColdTrip');
const SpotService = invoke('GameServer/Bot/AI/SpotService');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPopAoActivationPreGate', 'botPopAoActivationPostGate'
])();
const pendingActivations = new Set();
const transitions = new Set();
const playerInvitations = new Set();

function refused(reason, state) {
    Metrics.recordActivationRefusal(reason);
    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info(
        'BotPopulation :: refused activation for %s reason=%s activity=%s spot=%s loc=%d,%d,%d',
        state?.name, reason, state?.activity || 'hunting', state?.spotId || 'none',
        Number(state?.loc?.locX) || 0, Number(state?.loc?.locY) || 0, Number(state?.loc?.locZ) || 0);
    return { ok: false, reason, state };
}

const spotSnapshot = spot => spot ? {
    id: spot.id, name: spot.name, center: { ...spot.center }, minLevel: spot.minLevel,
    maxLevel: spot.maxLevel, avgLevel: spot.avgLevel, density: spot.density, npcNames: [...(spot.npcNames || [])]
} : null;

function activationDistance(placement, options) {
    const a = placement?.loc, b = options?.playerLoc;
    if (!a || !b) return 'n/a';
    const dx = Number(a.locX || 0) - Number(b.locX || 0), dy = Number(a.locY || 0) - Number(b.locY || 0);
    const dist = Math.sqrt(dx * dx + dy * dy);
    return Number.isFinite(dist) ? String(Math.round(dist)) : 'n/a';
}

const onRoad = s => s?.activity === 'traveling' && !!s.stats?.travel?.run
    && (s.stats.travel.arrivalActivity || 'hunting') === 'hunting';

function releaseBackgroundParty(state, reason) {
    const partyId = state?.party?.partyId;
    if (!partyId) return Promise.resolve(state);
    if (invoke('GameServer/Bot/Population/HotPartyLifecycle').pending.has(partyId)
        || BackgroundPartyState.find(partyId)?.status === 'hot') return Promise.reject(Error('party_transition_pending'));

    return BackgroundPartyState.setStatus(partyId, 'dissolved', `hot_activation_${reason}`)
        .then(saved => {
            if (!saved) throw Error('background_party_release_failed');
            return LifeState.releaseDissolvedPartyMembers(partyId, `hot_activation_${reason}`);
        })
        .then((cleared) => {
            const refreshed = LifeState.cachedState(state.characterId);
            if (refreshed && !refreshed.party?.partyId) return refreshed;
            if (Number(cleared || 0) <= 0 || refreshed?.party?.partyId) {
                throw new Error(`background_party_release_failed:${partyId}`);
            }
            return {
                ...state,
                activity: state.activity === 'grouped' ? 'hunting' : state.activity,
                party: { ...(state.party || {}), partyId: null, leaderId: null }
            };
        });
}

function restoreColdAfterActivationFailure(state, fence = null) {
    if (!state?.characterId) return Promise.resolve({ ok: false, reason: 'missing_state' });
    const current = LifeState.cachedState(state.characterId) || state;
    if (current.phase !== 'cold') {
        if (fence?.ok) ColdSimulationCoordinator.releaseFence?.(state.characterId, null, fence);
        return Promise.resolve({ ok: false, reason: 'not_cold' });
    }
    return ColdSimulationCoordinator.acceptColdState(current, 500, fence).then((accepted) => {
        if (!accepted?.ok) utils.infoWarn('BotPopulation', 'failed to return %s to cold worker after activation failure: %s', state.name, accepted?.reason || 'unknown');
        return accepted;
    }).catch((error) => {
        utils.infoWarn('BotPopulation', 'failed to return %s to cold worker after activation failure: %s', state.name, error?.message || error);
        return { ok: false, reason: error?.message || 'cold_restore_failed' };
    });
}

const HotActivation = {
    pending: transitions,
    hasPlayerInvite: characterId => playerInvitations.has(Number(characterId)),

    holdForPlayerInvite(characterIds) {
        const ids = [...new Set(characterIds.map(Number))];
        if (ids.some(id => transitions.has(id) || playerInvitations.has(id))) return null;
        ids.forEach(id => playerInvitations.add(id));
        return () => ids.forEach(id => playerInvitations.delete(id));
    },

    activate(stateOrName, reason = 'activation', options = {}) {
        const transitionStartedAt = Date.now();
        const loadState = typeof stateOrName === 'string'
            ? LifeState.findByName(stateOrName) : Promise.resolve(stateOrName);

        return loadState.then((state) => {
            if (!state) return { ok: false, reason: 'missing_state' };
            const supply = require('./RaidSupplyPolicy'), reserved = LifeState.cachedState(state.characterId) || state;
            if (reason !== 'castle_siege' && supply.siege(reserved)) return refused('siege_supply_reserved', reserved);
            if (state.stats?.partyMarketReturn?.cleanupReason === 'trade_meeting') return refused('party_meeting_trip', state);
            if (playerInvitations.has(state.characterId) && !options.clanLeaderInvite) return { ok: false, reason: 'player_invite_pending', state };
            if ((['remote_invite', 'party_invite'].includes(reason) || reason === 'clan_ambition') && state.party?.partyId) {
                return { ok: false, reason: 'already_grouped', state };
            }
            const pvpRuntime = invoke('GameServer/Bot/Population/PvpEncounterRuntime');
            const encounter = pvpRuntime.active(state), shownAt = Date.now();
            const gate = addon.botPopAoActivationPreGate({
                reason: String(reason), now: shownAt, phase: String(state.phase || ''), activity: String(state.activity || ''),
                hasAccountName: Boolean(state.accountName),
                reservedSiege: reason !== 'castle_siege' && Boolean(supply.siege(reserved)),
                cleanupReasonTradeMeeting: state.stats?.partyMarketReturn?.cleanupReason === 'trade_meeting',
                playerInvitePending: playerInvitations.has(state.characterId),
                hasParty: Boolean(state.party?.partyId),
                hasEncounter: Boolean(encounter),
                encounterPending: Boolean(encounter && pvpRuntime.pending.has(encounter.key)),
                coldPvpCombat: Boolean(state.stats?.coldCompetition?.wait?.combat),
                coldPvpUntil: Number(state.stats?.coldCompetition?.wait?.until ?? Number.NaN),
                constPartySession: Boolean(state.stats?.constPartySession),
                hasTravelRun: Boolean(state.stats?.travel?.run),
                travelArrivalActivity: state.stats?.travel?.arrivalActivity != null ? String(state.stats.travel.arrivalActivity) : undefined,
                travelMethodGatekeeper: state.stats?.travel?.method === 'gatekeeper_spot',
                hasMammonReturn: Boolean(state.stats?.mammonReturn),
                hasCraftShop: Boolean(state.stats?.craftShop),
                activationPending: pendingActivations.has(state.characterId),
                clanLeaderInvite: Boolean(options.clanLeaderInvite),
                constParty: Boolean(options.constParty),
                interruptBackgroundActivity: options.interruptBackgroundActivity === true,
                pkEncounter: options.pkEncounter === true,
                hasSiegeRallyPlacement: Boolean(options.siegeRallyPlacement)
            });
            if (gate.action === 'refuse') return refused(gate.reason, gate.useReserved ? reserved : state);
            if (gate.action === 'fail') return gate.includeState ? { ok: false, reason: gate.reason, state } : { ok: false, reason: gate.reason };
            if (gate.action === 'delegate_pvp') return invoke('GameServer/Bot/Population/PvpEncounterLifecycle').activate(encounter, reason, options);
            if (gate.action === 'delegate_party') return invoke('GameServer/Bot/Population/HotPartyLifecycle').activate(state.party.partyId, reason, options);

            const appearance = s => gate.walker && onRoad(s) ? { ...s, loc: ColdTrip.positionAt(s, shownAt) } : s;
            state = appearance(state);
            const craftShop = gate.needCraftShop ? CraftShopService.profileFor(state) : null;
            const resolvePlacement = (s) => {
                const placement = {
                    ...options,
                    keepStoreLocation: options.keepStoreLocation || !!craftShop || gate.mammonVisit,
                    storeLoc: craftShop?.loc || s.loc,
                    ...(gate.walker && onRoad(s) ? { roadFrom: s.stats.travel.run.from, roadFromLanding: gate.roadFromLanding } : {})
                };
                const siege = reason === 'castle_siege' && !placement.keepStoreLocation && !placement.playerLoc && !placement.forceNearPlayer;
                if (siege && options.forceSiegeRally) return options.siegeRallyPlacement?.();
                return ActivationPlacement.resolve(s, placement)
                    || (siege ? ActivationPlacement.recoverSiegeLocation(s.loc) || options.siegeRallyPlacement?.() : null);
            };
            let placement = resolvePlacement(state);
            if (!placement) return refused('no_safe_activation_placement', state);
            pendingActivations.add(state.characterId);
            transitions.add(state.characterId);

            const BotManager = invoke('GameServer/Bot/BotManager');
            let craftActivation = false, releasedForActivation = false, fencedForActivation = false;
            let activationFence = null, economyDecision = null, walkTo = null, post = null;
            return ColdSimulationCoordinator.fenceBot(state.characterId).then((fence) => {
                activationFence = fence; fencedForActivation = true;
                if (!fence.ok && fence.reason !== 'worker_not_ready') {
                    utils.infoWarn('ColdWorker', 'activation fence fallback for %s: %s', state.name, fence.reason);
                }
                const current = appearance(LifeState.cachedState(state.characterId) || state);
                const postEncounter = reason === 'clan_ambition' ? pvpRuntime.active(current) : null;
                post = addon.botPopAoActivationPostGate({
                    reason: String(reason), now: Date.now(), currentActivity: String(current.activity || ''),
                    reservedSiege: reason !== 'castle_siege' && Boolean(supply.siege(current)),
                    cleanupReasonTradeMeeting: current.stats?.partyMarketReturn?.cleanupReason === 'trade_meeting',
                    hasParty: Boolean(current.party?.partyId), soloOnly: gate.soloOnly, playerInvite: gate.playerInvite,
                    hasEncounter: Boolean(postEncounter),
                    encounterPending: Boolean(postEncounter && pvpRuntime.pending.has(postEncounter.key)),
                    coldPvpCombat: Boolean(current.stats?.coldCompetition?.wait?.combat),
                    coldPvpUntil: Number(current.stats?.coldCompetition?.wait?.until ?? Number.NaN),
                    hasTravelRun: Boolean(current.stats?.travel?.run),
                    travelArrivalActivity: current.stats?.travel?.arrivalActivity != null ? String(current.stats.travel.arrivalActivity) : undefined,
                    walker: gate.walker, leavesTrip: gate.leavesTrip, rallying: gate.rallying,
                    mammonVisit: gate.mammonVisit, hasCraftShop: Boolean(craftShop),
                    hasMammonReturn: Boolean(current.stats?.mammonReturn),
                    hasSiegeSupplyPrep: Boolean(current.stats?.siegeSupplyPreparation),
                    interruptBackgroundActivity: options.interruptBackgroundActivity === true,
                    recoverOnActivation: options.recoverOnActivation === true,
                    readyOnActivation: options.readyOnActivation === true,
                    forceNearPlayer: Boolean(options.forceNearPlayer)
                });
                if (!post.ok) {
                    if (post.refusalReason === 'in_transit') state = current;
                    throw Object.assign(Error(post.refusalReason),
                        post.partyRefusal ? { partyRefusal: true } : { activationRefusal: post.refusalReason });
                }
                const moved = current.spotId !== state.spotId
                    || ['locX', 'locY', 'locZ'].some(key => current.loc?.[key] !== state.loc?.[key]);
                state = current;
                if (post.buildWalkTo) {
                    const travel = current.stats.travel;
                    const spotId = travel.spotId || SpotService.findCurrentSpot(travel.run.to)?.id || null;
                    walkTo = spotId ? { spotId, destination: { ...travel.run.to }, trip: travel } : null;
                }
                if (moved) {
                    placement = resolvePlacement(current);
                    if (!placement) throw Object.assign(Error('no_safe_activation_placement'),
                        { activationRefusal: 'no_safe_activation_placement' });
                }
                if (post.checkEconomyDecision) {
                    const decisions = invoke('GameServer/Bot/Population/ColdEconomyDecision');
                    economyDecision = decisions.current(current, fence.economyDecision) ? fence.economyDecision : null;
                }
                return ColdSimulationOwner.handoffToMain(current);
            }).then((handoff) => {
                if (!handoff.ok) throw new Error(`simulation_owner_handoff_failed:${handoff.reason}`);
                state = { ...state, simulation: { ...state.simulation, revision: handoff.revision } };
                if (post.clearSiegeSupply) {
                    state = { ...state, stats: { ...state.stats, siegeSupplyPreparation: null, marketReturn: null } };
                }
                if (post.resetTravelToHunting) {
                    state = {
                        ...state, activity: 'hunting',
                        ...(walkTo ? { spotId: walkTo.spotId, currentRegion: state.stats.travel.regionName || state.currentRegion } : {}),
                        timing: { ...(state.timing || {}), activityStartedAt: Date.now(), nextResolveAt: Date.now() + 1000 },
                        stats: { ...(state.stats || {}), travel: null }
                    };
                }
                return releaseBackgroundParty(state, reason);
            }).then((releasedState) => {
                state = releasedState; releasedForActivation = true; craftActivation = !!craftShop;
                const recipesReady = craftShop ? CraftShopService.ensureRecipes(state.characterId, craftShop) : Promise.resolve();
                return recipesReady.then(() => Promise.resolve(BotManager.loadAndSpawnBot(state.accountName, {
                    name: state.name, homeRegion: state.homeRegion, plan: post.plan,
                    backgroundActivity: state.activity || 'hunting',
                    currentSpot: walkTo ? null : spotSnapshot(placement.spot), walkTo, spawnReady: true,
                    readyOnActivation: post.readyOnActivation,
                    locX: placement.loc?.locX, locY: placement.loc?.locY, locZ: placement.loc?.locZ,
                    keepStoreLocation: post.keepStoreLocation,
                    coldLifeState: !craftShop ? state : null,
                    economyDecision: !craftShop ? economyDecision : null,
                    populationLocationPolicy: post.populationLocationPolicy,
                    coldCraftState: craftShop ? state : null, manufactureShop: craftShop
                })).then((session) => {
                    if (!session) throw new Error('bot_spawn_failed');
                    if (activationFence?.ok) ColdSimulationCoordinator.releaseFence?.(state.characterId, null, activationFence);
                    const pendingTimer = setTimeout(() => { pendingActivations.delete(state.characterId); }, 10000);
                    pendingTimer.unref?.();
                    if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info(
                        'BotPopulation :: requested activation for %s reason=%s activity=%s plan=%s spot=%s loc=%d,%d,%d playerDist=%s ready=%s',
                        state.name, reason, state.activity || 'hunting', post.plan, placement.spot?.id || state.spotId || 'none',
                        placement.loc?.locX || 0, placement.loc?.locY || 0, placement.loc?.locZ || 0,
                        activationDistance(placement, options), (options.recoverOnActivation || options.readyOnActivation) ? 'yes' : 'no');
                    Metrics.recordActivation(Date.now() - transitionStartedAt);
                    return { ok: true, state, reason };
                }));
            }).catch((error) => {
                const restore = releasedForActivation || fencedForActivation
                    ? restoreColdAfterActivationFailure(state, activationFence) : Promise.resolve(null);
                return restore.then(() => {
                    pendingActivations.delete(state.characterId);
                    const failureReason = error.activationRefusal || (error.partyRefusal ? 'already_grouped'
                        : craftActivation ? 'craft_recipe_sync_failed' : 'activation_prepare_failed');
                    if (error.activationRefusal) refused(error.activationRefusal, state);
                    else utils.infoWarn('BotPopulation', 'activation failed for %s: %s', state.name, error.message || error);
                    return { ok: false, reason: failureReason, state };
                });
            }).finally(() => transitions.delete(state.characterId));
        });
    }
};

module.exports = HotActivation;
