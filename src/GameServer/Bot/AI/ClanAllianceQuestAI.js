const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanClanAllianceLandingCandidates', 'botAiPlanClanAlliancePlanTick', 'botAiPlanClanAlliancePickNearest'
])();
const { speech: botText } = require('./BotSpeechLanguage');
const Service = invoke('GameServer/Clan/ClanAllianceService');
const posture = invoke('GameServer/Actor/Generics/Posture');
const Navigation = invoke('GameServer/Bot/AI/CompanionNavigationRecovery');
const Travel = invoke('GameServer/Bot/AI/BotSpotTravel');
const Roles = invoke('GameServer/Bot/AI/BotRoles');
const Rules = Service.Rules;

function returnLanding(session, target) {
    const geo = invoke('GameServer/Geodata/GeodataEngine'), center = Service.loc(target);
    for (const { x, y } of addon.botAiPlanClanAllianceLandingCandidates(center.locX, center.locY, Service.idOf(session))) {
        const z = geo.getHeight(x, y, center.locZ);
        if (Number.isFinite(z) && Math.abs(z - center.locZ) <= 128 && geo.canWalkStraight(x, y, z, center.locX, center.locY, center.locZ)) {
            return { locX: x, locY: y, locZ: z };
        }
    }
    return null;
}

function travel(session, target, reason, quest) {
    session.currentTargetId = null;
    const landing = reason === 'leader' ? returnLanding(session, target) : Service.loc(target);
    if (landing) return Travel.startViaEscape(session, session.actor, { id: `${quest}-${reason}`, name: 'clan quest destination', center: landing }, landing);
    Service.report(session, 'return_landing_blocked', botText('I cannot find a safe landing near you. Please move to open ground so I can return.'));
    return false;
}

function move(session, target, reason, quest = 'alliance') {
    const actor = session.actor;
    if (session.spotRelocation) { Travel.tick(session, actor); return false; }
    if (Service.near(actor, target, 180)) return true;
    const dest = Service.loc(target);
    if (Math.hypot(actor.fetchLocX() - dest.locX, actor.fetchLocY() - dest.locY) > 1500) { travel(session, target, reason, quest); return false; }
    if (Navigation.move(session, actor, dest, `clan_${quest}_${reason}`, { targetActor: target, arrivalRadius: 180 })?.status === 'exhausted') travel(session, target, reason, quest);
    return false;
}

function request(session, work) {
    if (session.clanAlliancePending) return;
    session.clanAlliancePending = true;
    Promise.resolve().then(work).then((res) => {
        if (res?.ok !== false) return;
        session.clanAllianceRetryAt = Date.now() + 10000;
        Service.report(session, `blocked_${res.code}`, res.code === 'chest_retry_costs_10000_adena'
            ? botText('I need 10,000 Adena to retry Athrea\'s chest trial.')
            : botText('My quest step is not ready. I will recheck the assignment shortly.'));
    }).catch((err) => { session.clanAllianceRetryAt = Date.now() + 10000; utils.infoWarn('ClanQuest', 'member task failed: %s', err.message); })
        .finally(() => { session.clanAlliancePending = false; });
}

const REPORT_TEXT = {
    waiting_poison: () => botText('All three Symbols of Loyalty are delivered. Waiting for you to drink the poison.'),
    waiting_symbols: () => botText('My Symbol of Loyalty is handed over. Waiting for the remaining couriers.'),
    waiting_ritual: () => botText('My sacrifice is complete. Waiting for all three offerings before delivering the symbols.'),
    recover_hp_mp: () => botText('I need to recover HP and MP before continuing my assignment.'),
    recover_hp: () => botText('I need to recover HP before continuing my assignment.'),
    altar: () => botText('I am heading to the altar for the loyalty offering.'),
    returning_loyalty: () => botText('I have my Symbol of Loyalty. Returning to hand it to you before the poison trial.'),
    delivered: () => botText('My ingredients are delivered. I am ready to help the party.'),
    returning_ingredients: () => botText('I have the antidote ingredients. Returning to you now.'),
    claim_blood: () => botText('Four BINGOs found. Collecting Blood of Eva from Athrea.'),
    athrea: () => botText('I have my herb. Heading to Athrea for Blood of Eva.')
};

const NPC_TRANSITIONS = {
    altar: [Rules.NPC.altar, 'altar', 'pledge'],
    claim_blood: [Rules.NPC.athrea, 'athrea', 'blood'],
    start_chests: [Rules.NPC.athrea, 'athrea', 'chests']
};

function tick(session, bot, Generics, ai) {
    if (!session.clanAllianceQuest) return false;
    const clanId = Service.clanOf(session), state = Service.records.get(clanId);
    const member = state?.members?.find((m) => m.id === Service.idOf(session));
    if (!Service.active(state) || !member || clanId !== session.clanAllianceQuest.clanId) {
        Service.stopAssignmentAction(session, 'clan_quest_invalid'); session.clanAllianceQuest = null; return false;
    }
    if (bot.isDead()) return false;
    if (Date.now() < Number(session.clanAllianceRespawnUntil || 0)) return true;
    const leader = Service.sessions().find((s) => Service.idOf(s) === state.leaderId && Service.online(s));
    if (!leader || leader.actor.isDead()) { Service.stopAssignmentAction(session, 'clan_quest_leader_unavailable'); return true; }
    if (session.clanAlliancePending) return true;
    if (Date.now() >= Number(session.clanAllianceRefreshAt || 0)) { session.clanAllianceRefreshAt = Date.now() + 5000; request(session, () => Service.snapshot(session)); return true; }
    const ritualComplete = Rules.ritualComplete(state), isCasting = Boolean(bot.state.fetchCasts?.());
    const deliveryComplete = state.stage === 'loyalty' ? member.loyaltyDelivered
        : state.stage === 'gathering' && member.delivered && (!member.blood || member.bloodDelivered);
    const threat = (!deliveryComplete || session.spotRelocation) && !isCasting
        ? invoke('GameServer/Bot/AI/PartyAwareness').npcThreateningActor(session, 2000) : null;
    const plan = addon.botAiPlanClanAlliancePlanTick({
        validState: true, stage: String(state.stage || ''), leaderOnlineAlive: true,
        spotRelocation: Boolean(session.spotRelocation), memberPledged: Boolean(member.pledged),
        memberLoyaltyDelivered: Boolean(member.loyaltyDelivered), memberHerb: Boolean(member.herb),
        memberBlood: Boolean(member.blood), memberDelivered: Boolean(member.delivered),
        memberBloodDelivered: Boolean(member.bloodDelivered), ritualComplete,
        deliveredCount: state.members.filter((m) => m.loyaltyDelivered).length,
        bloodObtained: Boolean(state.bloodObtained), hasChests: Boolean(state.chests),
        chestBingo: Number(state.chests?.bingo || 0), chestDeadline: Number(state.chests?.deadline || 0),
        chestToken: state.chests?.token != null ? String(state.chests.token) : undefined,
        prevActionKey: session.clanAllianceActionKey ? String(session.clanAllianceActionKey) : undefined,
        retryAt: Number(session.clanAllianceRetryAt || 0), nowMs: Date.now(), isCasting, hasThreat: Boolean(threat),
        hpRatio: bot.fetchHp?.() / Math.max(1, bot.fetchMaxHp?.()), mpRatio: bot.fetchMp?.() / Math.max(1, bot.fetchMaxMp?.()),
        needsManaForHerb: Roles.shouldRestForMana(bot), recovering: Boolean(session.clanAllianceRecovering)
    });
    if (plan.kind === 'delivered_done') { if (plan.reportCode) Service.report(session, plan.reportCode, REPORT_TEXT[plan.reportKind]()); return false; }
    if (plan.actionChanged) { Service.stopAssignmentAction(session); delete session.clanAllianceRetryAt; }
    session.clanAllianceActionKey = plan.nextActionKey;
    if (plan.kind === 'casting' || plan.kind === 'retry_wait') return true;
    if (plan.kind === 'defend') {
        if (session.spotRelocation) Travel.cancel(session, bot, 'clan_quest_defense');
        session.currentTargetId = threat.fetchId();
        if (bot.state.fetchSeated?.()) posture(session, bot, false);
        ai.executeCombat(session, bot, threat, Generics, { basicAttackOnly: !!threat.allianceChestToken });
        return true;
    }
    if (plan.kind === 'wait_ritual') { Service.report(session, plan.reportCode, REPORT_TEXT[plan.reportKind]()); return true; }
    if (plan.kind === 'recover') {
        Service.report(session, plan.reportCode, REPORT_TEXT[plan.reportKind]());
        session.clanAllianceRecovering = true;
        bot.automation?.abortAll?.(bot);
        if (!bot.state.fetchSeated?.()) posture(session, bot, true);
        return true;
    }
    session.clanAllianceRecovering = false;
    if (bot.state.fetchSeated?.()) posture(session, bot, false);
    if (NPC_TRANSITIONS[plan.kind]) {
        const [npcId, reason, tx] = NPC_TRANSITIONS[plan.kind];
        Service.report(session, plan.reportCode, REPORT_TEXT[plan.reportKind]());
        const npc = Service.targetNpc(npcId, bot);
        if (npc && move(session, npc, reason)) request(session, () => Service.transition(session, tx));
        return true;
    }
    if (plan.kind === 'return_leader') {
        Service.report(session, plan.reportCode, REPORT_TEXT[plan.reportKind]());
        if (move(session, leader.actor, 'leader')) {
            if (plan.needsDelivery) request(session, () => Service.transition(session, 'deliver'));
            else if (plan.deliveryReturnFalse) return false;
        }
        return true;
    }
    if (plan.kind === 'noop') return true;
    let target;
    if (plan.kind === 'hunt_herb') {
        Service.report(session, 'hunting', botText('I am going to {0} for {1}.', Rules.HERBS.find((h) => h.itemId === member.itemId).area, Rules.ITEMS[member.itemId]));
        target = Service.targetNpc(member.npcId, bot);
    } else {
        Service.report(session, `chests_${state.chests.token}_${state.chests.bingo}`,
            botText('Athrea attempt {0}: {1}/4 BINGOs. Still collecting Blood of Eva.', state.chestAttempts, state.chests.bingo));
        const npcs = invoke('GameServer/World/World').fetchNpcsInRadius(bot.fetchLocX(), bot.fetchLocY(), 2000)
            .filter((n) => n.allianceChestToken === state.chests.token && Number(n.questSpawn?.ownerId) === Service.idOf(session) && !n.isDead());
        const idx = addon.botAiPlanClanAlliancePickNearest(bot.fetchLocX(), bot.fetchLocY(), npcs.map((n) => ({ x: n.fetchLocX(), y: n.fetchLocY() })));
        target = idx != null ? npcs[idx] : undefined;
    }
    if (!target || target.isDead?.()) return true;
    if (!Service.near(bot, target, 1500)) { move(session, target, 'hunt'); return true; }
    if (bot.state.fetchSeated?.()) posture(session, bot, false);
    session.currentTargetId = target.fetchId();
    session.lastDecision = { action: 'clan_quest_hunt', targetId: target.fetchId(), itemId: member.itemId, at: Date.now() };
    ai.executeCombat(session, bot, target, Generics, { basicAttackOnly: !!target.allianceChestToken });
    return true;
}

module.exports = { tick, move };
