const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanClanAmbCreate', 'botAiPlanClanAmbEvalRecovery', 'botAiPlanClanAmbIsTransientRefusal'
])();
const Rules = require('../../Clan/ClanAmbitionRules');
const posture = invoke('GameServer/Actor/Generics/Posture');
const ClanRules = require('../../Clan/ClanRules');
const NpcIndex = require('../../World/NpcObjectIndex');
const Service = invoke('GameServer/Clan/ClanAmbitionService');
const { ITEM } = Rules;
const COST = ClanRules.LEVEL_REQUIREMENTS[4].sp;
const world = () => invoke('GameServer/World/World');
const moves = () => invoke('GameServer/Bot/AI/ClanAllianceQuestAI');
const engine = addon.botAiPlanClanAmbCreate();
const pendingActivations = new Map();

const packState = (s) => ({
    attempt: s?.attempt != null ? String(s.attempt) : undefined,
    cond: Number(s?.cond || 0),
    fritzKills: s?.fritz?.kills != null ? Number(s.fritz.kills) : undefined,
    lutzKills: s?.lutz?.kills != null ? Number(s.lutz.kills) : undefined,
    kurtzKills: s?.kurtz?.kills != null ? Number(s.kurtz.kills) : undefined
});
const packItems = (items) => Object.entries(items || {}).map(([id, amount]) => {
    const n = Number(id);
    return { id: Number.isInteger(n) && n >= 0 ? n : 0, amount: Math.trunc(Number(amount || 0)) };
});

function nearest(bot, npcs) {
    let target = null, distance = Infinity;
    for (const npc of npcs) {
        if (npc.isDead?.() || npc.fetchHp?.() <= 0) continue;
        const d = Service.distance(bot, npc);
        if (d < distance) { target = npc; distance = d; }
    }
    return target;
}
const talk = (bot, event, target = nearest(bot, NpcIndex.ofTemplate(world(), Rules.TALK[event].npc))) => ({ event, target });
const hunt = (bot, ids) => ({ target: nearest(bot, ids.flatMap((id) => [...NpcIndex.ofTemplate(world(), id)]).filter((n) => !n.questSpawn)) });

function resolveStep(session, bot, state, plan) {
    if (!plan) return null;
    if (plan.kind === 'talk') return { event: plan.event, target: nearest(bot, NpcIndex.ofTemplate(world(), plan.npcId)) };
    if (plan.kind === 'hunt') return hunt(bot, plan.mobIds);
    const enc = nearest(bot, Service.encounters(session, state.attempt, plan.encounterKind));
    if (plan.kind === 'encounter_or_talk') return enc ? { target: enc } : talk(bot, plan.event);
    if (plan.kind === 'encounter_or_hunt') return enc ? { target: enc } : hunt(bot, plan.mobIds);
    return enc ? talk(bot, plan.event, enc) : hunt(bot, plan.mobIds);
}

function request(session, work) {
    session.clanAmbitionPending = true;
    Promise.resolve().then(work).then((res) => { if (res?.ok === false) session.clanAmbitionRetryAt = Date.now() + 5000; })
        .catch((err) => { session.clanAmbitionRetryAt = Date.now() + 5000; utils.infoWarn('ClanQuest', 'ambition step failed: %s', err.message); })
        .finally(() => { session.clanAmbitionPending = false; });
}

function lacksCombatShots(bot) {
    const weapon = bot?.backpack?.fetchEquippedWeapon?.();
    if (!weapon) return false;
    const ShotStock = invoke('GameServer/Inventory/ShotStock'), plan = ShotStock.planForActor(bot);
    if (!plan) return false;
    const rawPer = plan.kind === 'soulshot' ? weapon.fetchSoulshot?.() : weapon.fetchSpiritshot?.();
    if (rawPer !== undefined && Number(rawPer) <= 0) return false;
    const perAction = Math.max(1, Number(rawPer) || 1);
    return !ShotStock.combatShotIds(plan).some((selfId) => {
        const direct = bot.backpack.fetchItemFromSelfId?.(selfId);
        if (direct) return Math.max(0, Number(direct.fetchAmount?.() || 0)) >= perAction;
        if (typeof bot.backpack.fetchItems !== 'function') return false;
        let sum = 0;
        for (const item of bot.backpack.fetchItems() || []) {
            if (Number(item?.fetchSelfId?.()) === Number(selfId)) sum += Math.max(0, Number(item.fetchAmount?.() || 0));
        }
        return sum >= perAction;
    });
}

function cancelAmbitionTravel(session, reason) {
    if (String(session.spotRelocation?.spotId).startsWith('ambition-')) invoke('GameServer/Bot/AI/BotSpotTravel').cancel(session, session.actor, reason);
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
    const res = engine.recordDeath(id, packState(Service.state(session)), packItems(Service.inventoryCounts(session)), lacksCombatShots(bot), Date.now());
    if (res.shouldBackoff) {
        release(session);
        const clanId = Number(bot.fetchClanId?.()), Database = invoke('Database');
        if (Number.isSafeInteger(clanId) && clanId > 0 && Database?.isReady?.() && typeof Database.enqueueClanAction === 'function') {
            try {
                Promise.resolve(Database.enqueueClanAction({
                    clanId, actionKey: `clan:${clanId}:ambition-backoff:${id}:${res.backoffCount}:${res.backoffUntil}`,
                    actionType: 'goal_plan', priority: 75, availableAt: res.backoffUntil, coalescePending: true,
                    payload: { reason: 'clan_ambition_death_backoff' }
                })).catch((err) => utils.infoWarn('ClanQuest', 'ambition backoff wakeup failed: %s', err.message));
            } catch (err) { utils.infoWarn('ClanQuest', 'ambition backoff wakeup failed: %s', err.message); }
        }
    }
    return true;
}

function tick(session, bot, Generics, ai) {
    if (!bot?.isDead?.()) session.clanAmbitionDeathRecorded = false;
    const id = Number(bot?.fetchId?.()), validId = Number.isSafeInteger(id) && id > 0 ? id : undefined;
    const eligible = Service.eligible(session);
    const siegeRecall = Boolean(session.botSiegeCastleId || require('../../Siege/Runtime').hasActiveSiegeRecall(session));
    if (!eligible || bot.fetchLevel() < Rules.BOT_MIN_LEVEL || session.partyCompanion || session.followPlayerSession
        || session.clanCommandParty?.active || session.supplyErrandPhase || session.clanHallVisit || session.activeTrade
        || session.activeNegotiation || session.plan === 'merchant' || siegeRecall) {
        if (!eligible && validId) engine.clearDeathState(validId);
        release(session);
        return false;
    }
    if (session.clanAmbitionPending || session.clanAmbitionRetryAt > Date.now()) return !!session.clanAmbitionActive;
    if (!session.questStatesLoaded) { request(session, () => invoke('GameServer/Quest/QuestService').ensureLoaded(session)); return false; }
    const state = Service.state(session), items = Service.inventoryCounts(session);
    const step = resolveStep(session, bot, state, engine.checkTickAction(validId, true, packState(state), packItems(items), Number(bot.fetchSp()), COST, Date.now()));
    if (!step) { release(session); return false; }
    session.clanAmbitionActive = true;
    const threat = invoke('GameServer/Bot/AI/PartyAwareness').npcThreateningActor(session, 1200);
    const target = threat || step.target;
    if (!target) return true;
    const fighting = !!threat || !step.event;
    const mana = fighting && invoke('GameServer/Bot/AI/BotRoles').shouldRestForMana(bot);
    if (addon.botAiPlanClanAmbEvalRecovery(!!threat, bot.fetchHp() / bot.fetchMaxHp(), bot.fetchMp() / bot.fetchMaxMp(), mana, Boolean(session.clanAmbitionRecovering))) {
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
    if (fighting) { session.currentTargetId = target.fetchId(); ai.executeCombat(session, bot, target, Generics); }
    else { session.currentTargetId = null; request(session, () => step.event === 'raise' ? Service.raise(session) : Service.event(session, step.event, target)); }
    return true;
}

async function requestLeader(clan) {
    const id = Number(clan.leaderId), leader = clan.members.find((m) => Number(m.characterId) === id);
    if (!leader || leader.level < Rules.BOT_MIN_LEVEL || !String(leader.accountName).startsWith('bot_')) return;
    const life = invoke('GameServer/Bot/Population/BotLifeState').cachedState(id), now = Date.now();
    const sealHeld = Object.values(leader.inventory || {}).some((item) => Number(item.selfId) === ITEM.seal);
    const gate = engine.checkLeaderGate(id, life?.phase === 'cold', sealHeld, Number(life?.sp || 0), COST, false, now);
    if (gate.decision !== 'proceed') return gate.retryAt ?? undefined;
    const retryLater = () => engine.setActivationRetry(id, invoke('GameServer/Clan/ClanSimulationConfig').actionRetryMs, Date.now());
    const hotAct = invoke('GameServer/Bot/Population/HotActivation'), pvp = invoke('GameServer/Bot/Population/PvpEncounterRuntime');
    const encounter = pvp.active(life);
    if (life.stats?.playerPartyTakeover || life.stats?.tradeMeeting || life.stats?.partyMeeting || life.stats?.partyMarketReturn
        || ['dead', 'merchant', 'crafting'].includes(life.activity)
        || (life.stats?.coldCompetition?.wait?.combat && life.stats.coldCompetition.wait.until > now)
        || require('../../Siege/Runtime').isBotSiegeRecallActive(id) || require('../Population/RaidSupplyPolicy').occupation(life)
        || invoke('GameServer/AfkTrade/TradeMeetingService').hasPreparation(id)
        || hotAct.pending.has(id) || hotAct.hasPlayerInvite?.(id)
        || (encounter && (life.party?.partyId || !pvp.pending.has(encounter.key)))) return retryLater();
    if (pendingActivations.has(id)) return pendingActivations.get(id);
    const pop = invoke('GameServer/Bot/Population/PopulationService');
    const pending = (async () => {
        let target = life;
        if (target.party?.partyId) {
            if (target.activity === 'traveling' && target.stats?.travel?.reason !== 'party_spot_replan') return retryLater();
            if (target.activity === 'pk_hunting') return undefined;
            target = await pop.releaseForClanAmbition(target);
            if (!target || target.party?.partyId) return retryLater();
            if (target.phase !== 'cold') return undefined;
        }
        const res = await pop.requestActivation(target, 'clan_ambition');
        return res?.ok === false && addon.botAiPlanClanAmbIsTransientRefusal(res.reason ?? undefined) ? retryLater() : undefined;
    })().finally(() => pendingActivations.delete(id));
    pendingActivations.set(id, pending);
    return pending;
}

module.exports = { tick, requestLeader, release, onDeath };
