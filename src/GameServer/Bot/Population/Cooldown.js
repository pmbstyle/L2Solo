const FailureLog = require('../../../FailureLog');
const World     = invoke('GameServer/World/World');
const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const Metrics   = invoke('GameServer/Bot/Population/PopulationMetrics');
const ServerResponse = invoke('GameServer/Network/Response');
const ColdSimulationCoordinator = invoke('GameServer/Bot/Population/ColdSimulationCoordinator');

function removeFromClientWorld(session) {
    const objectId = session?.actor?.fetchId?.();
    if (!objectId) return;

    // A bot can have been visible to a player before walking out of the
    // server's 6000-unit visibility radius.  At cooldown time that player is
    // no longer returned by fetchVisibleUsers(), so broadcasting through the
    // normal proximity path leaves a stale client-side character behind.
    const packet = ServerResponse.deleteOb(objectId);
    World.user.sessions.forEach((viewer) => {
        if (viewer !== session && typeof viewer.dataSendToMe === 'function') {
            viewer.dataSendToMe(packet);
        }
    });
}

function isVisibleToRealPlayer(session) {
    if (!session || !session.actor) return false;
    const visibleUsers = typeof World.fetchVisibleRealPlayers === 'function'
        ? World.fetchVisibleRealPlayers(session, session.actor)
        : World.fetchVisibleUsers(session, session.actor);
    return visibleUsers.some((user) => (
        user.actor &&
        user.accountId &&
        !String(user.accountId).startsWith('bot_')
    ));
}

const Cooldown = {
    removeFromClientWorld,
    transitionToColdState(session, state, reason = 'transition') {
        if (!session || !session.actor || !state) return Promise.resolve({ ok: false, reason: 'missing_state' });
        const transitionStartedAt = Date.now();
        const BotManager = invoke('GameServer/Bot/BotManager');
        // A failed trade cleanup can leave a player's trade window open with a bot that is gone.
        try { invoke('GameServer/Bot/BotTradeService').cleanup(session, 'cold_transition'); } catch (error) { FailureLog.note('ai.cleanup.trade', error); }
        try { invoke('GameServer/Bot/AI/BotAmbientDirector').cleanup(session, 'cold_transition'); } catch (error) { FailureLog.note('ai.cleanup.ambient', error); }
        // The hand-back of a hot row (a sold-out merchant leaves without markCold).
        return LifeState.upsertState({ ...state, phase: 'cold' }, reason, { releaseHot: true }).then((saved) => {
            if (!saved) return { ok: false, reason: 'state_save_failed' };
            LifeState.setSessionSnapshotsAuthority(session, saved);

            return ColdSimulationCoordinator.acceptColdState(saved, 500, { releaseFence: false }).then((accepted) => {
                if (!accepted.ok) {
                    return LifeState.markHot(session, 'cold_worker_handoff_timeout').then(() => ({
                        ok: false,
                        reason: accepted.reason || 'cold_worker_handoff_failed',
                        state: LifeState.cachedState(saved.characterId) || saved
                    }));
                }

                const BotAI = invoke('GameServer/Bot/BotAI');
                BotAI.stop(session);
                removeFromClientWorld(session);
                if (session.actor && typeof session.actor.destructor === 'function') {
                    session.actor.destructor();
                }
                World.removeUser(session);
                BotManager.sessions = BotManager.sessions.filter((candidate) => candidate !== session);
                session.actor = null;

                if (invoke('GameServer/Bot/Population/PopulationConfig').developerDiagnostics === true) console.info('BotPopulation :: cooled %s reason=%s', saved.name, reason);
                Metrics.recordCooldown(Date.now() - transitionStartedAt);
                return { ok: true, state: saved, reason };
            });
        });
    },

    canCooldown(session, options = {}) {
        if (!session || !session.actor) return { ok: false, reason: 'missing_actor' };
        if (session.constActivityPaused) return { ok: false, reason: 'const_activity_paused' };
        if (session.hotCompetitionCommit) return { ok: false, reason: 'social_party_commit' };
        const encounterHandoff = options.encounterKey && session.pvpEncounter?.key === options.encounterKey;
        if (!encounterHandoff && (session.pvpDefense || session.pvpRevenge || session.pendingPvpProvocation)) return { ok: false, reason: 'pvp_active' };
        if (session.plan === 'merchant' && !session.coldMarketState && !session.coldCraftState) return { ok: false, reason: 'merchant' };
        if ((session.pkProfile || session.plan === 'pk_hunting') && !options.allowPk) return { ok: false, reason: 'pk_active' };
        if (session.clanAllianceQuest) return { ok: false, reason: 'player_clan_quest' };
        if (session.clanAmbitionActive && !options.pauseClanAmbition) return { ok: false, reason: 'clan_ambition' };
        // A supply errand on its way back owns the row's hot write (BotTownTravel.returnSupplyHot).
        if (session.supplyErrandPhase === 'returning') return { ok: false, reason: 'supply_errand_returning' };
        if (session.partyCompanion === true || session.followPlayerSession) return { ok: false, reason: 'player_party' };
        if (session.trade || session.activeTrade) return { ok: false, reason: 'trade_active' };
        if (session.activeNegotiation) return { ok: false, reason: 'negotiation_active' };
        if (session.actor.state.fetchDead && session.actor.state.fetchDead()) return { ok: false, reason: 'dead_visible_state' };
        if (!options.ignoreVisibility && isVisibleToRealPlayer(session)) return { ok: false, reason: 'visible_to_player' };
        return { ok: true, reason: 'eligible' };
    },

    cooldown(session, reason = 'cooldown', options = {}) {
        const encounter = session?.pvpEncounter || session?.coldLifeState?.stats?.pvpEncounter;
        if (encounter) return invoke('GameServer/Bot/Population/PvpEncounterLifecycle').cooldown(encounter, reason, options);
        if (session?.hotBackgroundPartyId) {
            return invoke('GameServer/Bot/Population/HotPartyLifecycle').cooldown(session.hotBackgroundPartyId, reason, options);
        }
        const eligibility = this.canCooldown(session, options);
        if (!eligibility.ok) {
            return Promise.resolve({ ok: false, reason: eligibility.reason });
        }

        return LifeState.markCold(session, reason).then((state) => {
            if (!state) return { ok: false, reason: 'state_save_failed' };
            return this.transitionToColdState(session, state, reason);
        });
    }
};

module.exports = Cooldown;
