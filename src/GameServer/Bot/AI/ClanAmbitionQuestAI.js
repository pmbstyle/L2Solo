const Rules = require('../../Clan/ClanAmbitionRules');
const posture = invoke('GameServer/Actor/Generics/Posture');
const ClanRules = require('../../Clan/ClanRules');
const NpcIndex = require('../../World/NpcObjectIndex');
const Service = invoke('GameServer/Clan/ClanAmbitionService');
const { ITEM, MOB } = Rules;
const MANAGER = 7191; // High Priest Hollint's Oren dialog offers clan services.
const NPC_STEPS = { 1: 'meet_martien', 3: 'second', 4: 'meet_smith', 6: 'third', 7: 'meet_rodemai',
    8: 'riddle', 9: 'cemetery', 11: 'return_scepter', 12: 'finish' };
const world = () => invoke('GameServer/World/World');
const moves = () => invoke('GameServer/Bot/AI/ClanAllianceQuestAI');
const activationRetry = new Map();
const pendingActivations = new Map();
const deathState = new Map();
const DEATH_BACKOFF_THRESHOLD = 3;
const DEATH_BACKOFF_BASE_MS = 10 * 60 * 1000;
const DEATH_BACKOFF_MAX_MS = 60 * 60 * 1000;
const DEATH_STATE_LIMIT = 512;
const transientActivationRefusals = new Set([
    'in_transit', 'activation_pending', 'player_invite_pending', 'cold_pvp_settling',
    'already_grouped', 'siege_supply_reserved', 'party_meeting_trip',
    'party_transition_pending', 'party_not_ready', 'no_safe_activation_placement',
    'activation_prepare_failed', 'craft_recipe_sync_failed',
    'encounter_transition_pending', 'encounter_not_ready', 'encounter_fence_failed', 'encounter_changed',
    'encounter_no_safe_placement', 'encounter_spawn_failed', 'encounter_expired_during_spawn'
]);
const COST = ClanRules.LEVEL_REQUIREMENTS[4].sp;

function nearest(bot, npcs) {
    let target = null;
    let distance = Infinity;
    for (const npc of npcs) {
        if (npc.isDead?.() || npc.fetchHp?.() <= 0) continue;
        const proximity = Service.distance(bot, npc);
        if (proximity >= distance) continue;
        target = npc;
        distance = proximity;
    }
    return target;
}

function talk(bot, event, target = nearest(bot, NpcIndex.ofTemplate(world(), Rules.TALK[event].npc))) {
    return { event, target };
}

function hunt(bot, ids) {
    const candidates = ids.flatMap(id => [...NpcIndex.ofTemplate(world(), id)]).filter(npc => !npc.questSpawn);
    return { target: nearest(bot, candidates) };
}

function nextAction(session, bot, state, items) {
    const owned = kind => nearest(bot, Service.encounters(session, state.attempt, kind));
    if (Rules.count(items, ITEM.seal)) return bot.fetchSp() >= COST
        ? { event: 'raise', target: nearest(bot, NpcIndex.ofTemplate(world(), MANAGER)) } : null;
    const cond = state.cond || 0;
    if (cond === 13) return talk(bot, 'restore_seal');
    if (NPC_STEPS[cond]) return talk(bot, NPC_STEPS[cond]);
    if (cond === 0) return talk(bot, 'start');
    if (cond === 2) {
        const missing = Rules.EGGS.filter(([id, amount]) => Rules.count(items, id) < amount);
        if (!missing.length) return talk(bot, 'eggs');
        const farming = missing.flatMap(([id]) => id === ITEM.thunder ? [MOB.thunder] : id === ITEM.drake ? [MOB.drake] : []);
        if (farming.length) return hunt(bot, farming);
        for (const [event, corpse] of Object.entries(Rules.CORPSES)) {
            if (state[event]?.kills >= (corpse.ambush || 0)) continue;
            const blitz = owned(event);
            return blitz ? { target: blitz } : talk(bot, event);
        }
        return null;
    }
    if (cond === 5) return Rules.has(items, Rules.GOLEM) ? talk(bot, 'research') : hunt(bot, [MOB.soldier, MOB.scout]);
    if (cond === 10) {
        if (Rules.count(items, ITEM.key) < Rules.KEYS) {
            const keymaster = owned('keymaster');
            return keymaster ? { target: keymaster } : hunt(bot, [MOB.guard]);
        }
        const coffer = owned('coffer');
        return coffer ? talk(bot, 'coffer', coffer) : hunt(bot, [MOB.keeper]);
    }
    return null;
}

function request(session, work) {
    session.clanAmbitionPending = true;
    Promise.resolve().then(work).then(result => {
        if (result?.ok === false) session.clanAmbitionRetryAt = Date.now() + 5000;
    }).catch(error => {
        session.clanAmbitionRetryAt = Date.now() + 5000;
        utils.infoWarn('ClanQuest', 'ambition step failed: %s', error.message);
    }).finally(() => { session.clanAmbitionPending = false; });
}

function progressKey(state, items) {
    const attempt = state?.attempt ?? '';
    const cond = Number(state?.cond || 0);
    let itemTotal = 0;
    for (const amount of Object.values(items || {})) itemTotal += Number(amount || 0);
    let corpseKills = 0;
    for (const event of Object.keys(Rules.CORPSES)) corpseKills += Number(state?.[event]?.kills || 0);
    return `${attempt}:${cond}:${itemTotal}:${corpseKills}`;
}

function setDeathState(id, entry) {
    if (!deathState.has(id) && deathState.size >= DEATH_STATE_LIMIT) {
        const now = Date.now();
        for (const [key, value] of deathState) {
            if (value.backoffUntil > 0 && value.backoffUntil <= now) deathState.delete(key);
        }
        if (deathState.size >= DEATH_STATE_LIMIT) {
            deathState.delete(deathState.keys().next().value);
        }
    }
    deathState.set(id, entry);
}

function lacksCombatShots(bot) {
    const weapon = bot?.backpack?.fetchEquippedWeapon?.();
    if (!weapon) return false;
    const ShotStock = invoke('GameServer/Inventory/ShotStock');
    const plan = ShotStock.planForActor(bot);
    if (!plan) return false;
    const rawPerAction = plan.kind === 'soulshot' ? weapon.fetchSoulshot?.() : weapon.fetchSpiritshot?.();
    if (rawPerAction !== undefined && Number(rawPerAction) <= 0) return false;
    const perAction = Math.max(1, Number(rawPerAction) || 1);
    const shotIds = ShotStock.combatShotIds(plan);
    const amountOf = selfId => {
        const direct = bot.backpack.fetchItemFromSelfId?.(selfId);
        if (direct) return Math.max(0, Number(direct.fetchAmount?.() || 0));
        if (typeof bot.backpack.fetchItems === 'function') {
            let sum = 0;
            for (const item of bot.backpack.fetchItems() || []) {
                if (Number(item?.fetchSelfId?.()) === Number(selfId)) sum += Math.max(0, Number(item.fetchAmount?.() || 0));
            }
            return sum;
        }
        return 0;
    };
    return !shotIds.some(selfId => amountOf(selfId) >= perAction);
}

function cancelAmbitionTravel(session, reason) {
    if (String(session.spotRelocation?.spotId).startsWith('ambition-'))
        invoke('GameServer/Bot/AI/BotSpotTravel').cancel(session, session.actor, reason);
}

function release(session) {
    if (!session.clanAmbitionActive) return;
    session.clanAmbitionActive = false;
    session.clanAmbitionRecovering = false;
    session.currentTargetId = null;
    cancelAmbitionTravel(session, 'clan_ambition_ended');
}

function onDeath(session, bot = session?.actor) {
    if (!session || !bot || !session.clanAmbitionActive || session.clanAmbitionDeathRecorded) return false;
    session.clanAmbitionDeathRecorded = true;
    session.clanAmbitionRecovering = false;
    cancelAmbitionTravel(session, 'clan_ambition_death');
    const id = Number(bot.fetchId?.());
    if (!Number.isSafeInteger(id) || id <= 0) return false;
    const key = progressKey(Service.state(session), Service.inventoryCounts(session));
    const current = deathState.get(id);
    const entry = current && current.progressKey === key
        ? current
        : { progressKey: key, deaths: 0, backoffCount: 0, backoffUntil: 0 };
    entry.deaths += 1;
    const shouldBackoff = entry.deaths >= DEATH_BACKOFF_THRESHOLD || lacksCombatShots(bot);
    if (shouldBackoff) {
        entry.backoffCount += 1;
        const delay = Math.min(DEATH_BACKOFF_MAX_MS, DEATH_BACKOFF_BASE_MS * (2 ** Math.min(3, entry.backoffCount - 1)));
        entry.backoffUntil = Date.now() + delay;
    }
    setDeathState(id, entry);
    if (shouldBackoff) {
        release(session);
        const clanId = Number(bot.fetchClanId?.());
        if (Number.isSafeInteger(clanId) && clanId > 0) {
            const Database = invoke('Database');
            if (Database?.isReady?.() && typeof Database.enqueueClanAction === 'function') {
                try {
                    Promise.resolve(Database.enqueueClanAction({
                        clanId,
                        actionKey: `clan:${clanId}:ambition-backoff:${id}:${entry.backoffCount}:${entry.backoffUntil}`,
                        actionType: 'goal_plan',
                        priority: 75,
                        availableAt: entry.backoffUntil,
                        coalescePending: true,
                        payload: { reason: 'clan_ambition_death_backoff' }
                    })).catch(error => utils.infoWarn('ClanQuest', 'ambition backoff wakeup failed: %s', error.message));
                } catch (error) {
                    utils.infoWarn('ClanQuest', 'ambition backoff wakeup failed: %s', error.message);
                }
            }
        }
    }
    return true;
}

function tick(session, bot, Generics, ai) {
    if (!bot?.isDead?.()) session.clanAmbitionDeathRecorded = false;
    const id = Number(bot?.fetchId?.());
    const eligible = Service.eligible(session);
    const siegeRecallActive = Boolean(session.botSiegeCastleId
        || require('../../Siege/Runtime').hasActiveSiegeRecall(session));
    if (!eligible || bot.fetchLevel() < Rules.BOT_MIN_LEVEL || session.partyCompanion
        || session.followPlayerSession || session.clanCommandParty?.active || session.supplyErrandPhase || session.clanHallVisit
        || session.activeTrade || session.activeNegotiation || session.plan === 'merchant' || siegeRecallActive) {
        if (!eligible && Number.isSafeInteger(id) && id > 0) deathState.delete(id);
        release(session);
        return false;
    }
    if (session.clanAmbitionPending || session.clanAmbitionRetryAt > Date.now()) return !!session.clanAmbitionActive;
    if (!session.questStatesLoaded) {
        request(session, () => invoke('GameServer/Quest/QuestService').ensureLoaded(session));
        return false;
    }
    const state = Service.state(session);
    const items = Service.inventoryCounts(session);
    const key = progressKey(state, items);
    const deathEntry = Number.isSafeInteger(id) && id > 0 ? deathState.get(id) : null;
    if (deathEntry) {
        if (deathEntry.progressKey !== key) {
            deathState.delete(id);
        } else if (deathEntry.backoffUntil > Date.now()) {
            release(session);
            return false;
        }
    }
    const step = nextAction(session, bot, state, items);
    if (!step) {
        if (Number.isSafeInteger(id) && id > 0) deathState.delete(id);
        release(session);
        return false;
    }
    session.clanAmbitionActive = true;
    const threat = invoke('GameServer/Bot/AI/PartyAwareness').npcThreateningActor(session, 1200);
    const target = threat || step.target;
    if (!target) return true;
    const fighting = !!threat || !step.event;
    const hp = bot.fetchHp() / bot.fetchMaxHp();
    const mp = bot.fetchMp() / bot.fetchMaxMp();
    const mana = fighting && invoke('GameServer/Bot/AI/BotRoles').shouldRestForMana(bot);

    if (!threat && (hp < 0.35 || mana && mp < 0.2
        || session.clanAmbitionRecovering && (hp < 0.85 || mana && mp < 0.8))) {
        session.clanAmbitionRecovering = true;
        session.currentTargetId = null;
        posture(session, bot, true);
        bot.automation.replenishVitals(bot);
        return true;
    }
    session.clanAmbitionRecovering = false;
    posture(session, bot, false);
    if (!threat && (session.spotRelocation || !fighting || Service.distance(bot, target) > 1200)) {
        if (!moves().move(session, target, String(target.fetchSelfId()), 'ambition')) return true;
    }
    if (fighting) {
        session.currentTargetId = target.fetchId();
        ai.executeCombat(session, bot, target, Generics);
    } else {
        session.currentTargetId = null;
        request(session, () => step.event === 'raise' ? Service.raise(session) : Service.event(session, step.event, target));
    }
    return true;
}

async function requestLeader(clan) {
    const id = Number(clan.leaderId);
    const leader = clan.members.find(member => Number(member.characterId) === id);
    if (!leader || leader.level < Rules.BOT_MIN_LEVEL || !String(leader.accountName).startsWith('bot_')) return;
    const life = invoke('GameServer/Bot/Population/BotLifeState').cachedState(id);
    const now = Date.now();
    const deathUntil = deathState.get(id)?.backoffUntil || 0;
    if (life?.phase !== 'cold') {
        activationRetry.delete(id);
        return deathUntil > now ? deathUntil : undefined;
    }
    const sealHeld = Object.values(leader.inventory || {}).some(item => Number(item.selfId) === ITEM.seal);
    if (sealHeld && life.sp < COST) return;
    if (deathUntil > now) return deathUntil;
    const dueAt = activationRetry.get(id);
    if (dueAt > now) return dueAt;
    activationRetry.delete(id);
    const retryLater = () => {
        const next = Date.now() + invoke('GameServer/Clan/ClanSimulationConfig').actionRetryMs;
        activationRetry.set(id, next);
        return next;
    };
    if (life.stats?.playerPartyTakeover || life.stats?.tradeMeeting || life.stats?.partyMeeting
        || life.stats?.partyMarketReturn
        || ['dead', 'merchant', 'crafting'].includes(life.activity)
        || (life.stats?.coldCompetition?.wait?.combat && life.stats.coldCompetition.wait.until > Date.now())
        || require('../../Siege/Runtime').isBotSiegeRecallActive(id)
        || require('../Population/RaidSupplyPolicy').occupation(life)
        || invoke('GameServer/AfkTrade/TradeMeetingService').hasPreparation(id)) return retryLater();
    const hotActivation = invoke('GameServer/Bot/Population/HotActivation');
    if (hotActivation.pending.has(id) || hotActivation.hasPlayerInvite?.(id)) return retryLater();
    const pvpRuntime = invoke('GameServer/Bot/Population/PvpEncounterRuntime');
    const encounter = pvpRuntime.active(life);
    if (encounter && (life.party?.partyId || !pvpRuntime.pending.has(encounter.key))) return retryLater();
    if (pendingActivations.has(id)) return pendingActivations.get(id);
    const population = invoke('GameServer/Bot/Population/PopulationService');
    const pending = (async () => {
        let target = life;
        if (target.party?.partyId) {
            if (target.activity === 'traveling' && target.stats?.travel?.reason !== 'party_spot_replan') return retryLater();
            if (target.activity === 'pk_hunting') return undefined;
            target = await population.releaseForClanAmbition(target);
            if (!target || target.party?.partyId) return retryLater();
            if (target.phase !== 'cold') return undefined;
        }
        const result = await population.requestActivation(target, 'clan_ambition');
        return result?.ok === false && transientActivationRefusals.has(result.reason) ? retryLater() : undefined;
    })().finally(() => pendingActivations.delete(id));
    pendingActivations.set(id, pending);
    return pending;
}

module.exports = { tick, requestLeader, release, onDeath };
