'use strict';

// A command party owns its ordinary nine-person support/loot scope. Only
// offensive decisions and movement orders are shared with the commander.
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiPlanClanCmdParse', 'botAiPlanClanCmdFormationTarget', 'botAiPlanClanCmdRegroupCheck',
    'botAiPlanClanCmdCanAttack', 'botAiPlanClanCmdPrepareRaid', 'botAiPlanClanCmdFormatPartyLine'
])();
const publish = require('../../World/PartyMembershipPublication');
const posture = invoke('GameServer/Actor/Generics/Posture');
const { randomUUID } = require('node:crypto');
const groupFor = (s) => s?.clanCommandParty?.active ? s.clanCommandParty : null;
const commanderFor = (s) => groupFor(s)?.commander || s;
const companion = () => invoke('GameServer/Bot/AI/PartyCompanionService');
const awareness = () => invoke('GameServer/Bot/AI/PartyAwareness');
const loc = (a) => ({ locX: a.fetchLocX(), locY: a.fetchLocY(), locZ: a.fetchLocZ() });
const distance = (a, b) => Math.hypot(a.locX - b.locX, a.locY - b.locY, a.locZ - b.locZ);
const roster = (group) => [...group.members].filter((s) => s.actor && s.clanCommandParty === group);
const wake = (group) => roster(group).forEach((s) => invoke('GameServer/Bot/BotAI').wakeup(s, { urgent: true }));
const reply = (player, text) => player.dataSendToMe(invoke('GameServer/Network/Response').speak(player.actor, { kind: 0, text }));
const eachResumeFollow = (s, fn) => ['resumeAfterBuff', 'resumeAfterShopping'].forEach((k) => { if (s[k]?.plan === 'following') fn(s[k], k); });

function authorized(player) {
    const actor = player?.actor;
    if (!actor || actor.fetchIsOnline?.() === false || player.partyCompanion) return false;
    const clan = invoke('GameServer/Clan/ClanService').findById(Number(actor.fetchClanId?.()));
    return !!clan && Number(clan.leaderId) === Number(actor.fetchId());
}

const current = (group) => group.active && group.commander.actor === group.commanderActor
    && authorized(group.commander) && group.commander.commandParties?.get(group.number) === group;

function combatSessions(owner, options = {}) {
    const commander = commanderFor(owner), own = awareness().partySessions(commander, options);
    if (!commander?.commandParties?.size) return own;
    const members = [...own, ...[...commander.commandParties.values()].filter(current).flatMap(roster)];
    return [...new Set(members)].filter((s) => options.includeDead || (s.actor?.fetchIsOnline?.() !== false && !s.actor?.isDead?.()));
}

function setLeader(group, leader) {
    const prev = group.owner;
    for (const key of ['partyRevivalAttempt', 'pvpHealClaims']) {
        if (prev && prev !== leader && prev[key]) { leader[key] = prev[key]; delete prev[key]; }
    }
    group.owner = leader;
    for (const s of roster(group)) {
        s.followPlayerSession = leader;
        eachResumeFollow(s, (r) => { r.followPlayerSession = leader; });
    }
    publish(roster(group), invoke);
    awareness().invalidateThreatProjection(group.commander);
}

function memberAttached(owner, session) {
    const group = groupFor(owner);
    if (!group) return;
    session.clanCommandParty = group;
    group.members.add(session);
    if (group.owner === owner && !group.leaderAssigned) {
        group.leaderAssigned = true;
        group.lootLeaderId = session.actor.fetchId();
        setLeader(group, session);
    }
    session.followPlayerSession = group.owner;
    awareness().invalidateThreatProjection(group.commander);
}

function memberDetached(session) {
    const group = session.clanCommandParty;
    eachResumeFollow(session, (r, k) => { Object.assign(r, { plan: 'hunting', followPlayerSession: null, partyCompanion: false }); delete session[k]; });
    if (session.preBuffPlan === 'following') session.preBuffPlan = 'hunting';
    if (!group) return;
    group.members.delete(session);
    delete session.clanCommandParty;
    if (group.active) {
        if (!group.members.size) { group.active = false; group.commander.commandParties?.delete(group.number); }
        else if (group.owner === session) setLeader(group, roster(group)[0]);
        awareness().invalidateThreatProjection(group.commander);
    }
}

function dismiss(group) {
    group.active = false;
    group.commander.commandParties?.delete(group.number);
    for (const session of roster(group)) {
        const opts = { source: 'command_party_dismissed', rebuildWindow: false, refreshPanel: false };
        if (!companion().detach(group.owner, session, opts) && !companion().clearCompanion(session, opts)) memberDetached(session);
        invoke('GameServer/Bot/BotAI').wakeup(session, { urgent: true });
    }
    awareness().invalidateThreatProjection(group.commander);
}

const dismissAll = (commander) => [...(commander?.commandParties?.values() || [])].forEach(dismiss);

async function recruit(group, name, isCurrent) {
    const commander = group.commander, partyOwner = group.owner;
    const invitationCurrent = () => current(group) && group.owner === partyOwner && (!isCurrent || isCurrent());
    if (!invitationCurrent()) return false;
    const subject = invoke('GameServer/Bot/BotManager').findSessionByName(name)
        || await invoke('GameServer/Bot/Population/BotLifeState').findByName(name);
    if (!invitationCurrent() || !subject || !invoke('GameServer/Bot/AI/ClanLeaderPartyInvite').isLeaderFor(commander, subject)) return false;
    if (groupFor(subject) === group) return true;
    if (subject.partyCompanion && subject.followPlayerSession === commander) return false;
    return invoke('GameServer/Bot/AI/ClanLeaderPartyInvite').request(commander, commander.actor, subject,
        undefined, 'command_party_invite', { partyOwner, isCurrent: invitationCurrent });
}

function applyMemberOrder(session, { joining = false } = {}) {
    const group = groupFor(session);
    if (!group) return;
    session.botStay = group.movement === 'hold';
    session.stayLocation = session.botStay
        ? ((joining || session.pendingActorTeleport ? formationTarget(session) : null) || loc(session.actor)) : null;
    eachResumeFollow(session, (r) => { r.botStay = session.botStay; r.stayLocation = session.stayLocation; });
}

function movement(group, order) {
    if (order === 'regroup') group.beforeRegroup = group.movement === 'regroup' ? group.beforeRegroup : group.movement;
    group.movement = order;
    group.regroupUntil = order === 'regroup' ? Date.now() + 20000 : 0;
    for (const s of roster(group)) {
        const away = ['shopping', 'getting_buffed', 'merchant'].includes(s.plan) || !!s.supplyErrandPhase;
        applyMemberOrder(s, { joining: away });
        if (away) continue;
        s.lastFollowMoveTarget = null;
        if (!s.actor.state?.fetchCasts?.()) invoke('GameServer/Bot/AI/BotPvpTactics').stop(s, s.actor);
        s.currentTargetId = undefined;
        s.actor.unselect?.();
    }
    wake(group);
}

function formationTarget(session) {
    const group = groupFor(session);
    if (!group || !current(group)) return null;
    const c = group.commander.actor, index = Math.max(0, roster(group).indexOf(session));
    return addon.botAiPlanClanCmdFormationTarget(c.fetchLocX(), c.fetchLocY(), c.fetchLocZ(), Number(c.fetchHead?.() || 0), group.number, index);
}

function regrouping(group) {
    if (group.movement !== 'regroup') return false;
    const alive = roster(group).filter((s) => !s.actor.isDead?.());
    const targets = alive.map((s) => formationTarget(s)), allHave = targets.every(Boolean);
    const dists = allHave ? alive.map((s, i) => distance(loc(s.actor), targets[i])) : [];
    const res = addon.botAiPlanClanCmdRegroupCheck(group.movement, Number(group.regroupUntil || 0), Date.now(), allHave, dists);
    if (res.expired) movement(group, group.beforeRegroup || 'follow');
    return res.active;
}

function handleMovement(session, bot) {
    const group = groupFor(session);
    if (!group || !regrouping(group)) return false;
    if (bot.state?.fetchCasts?.()) return true;
    session.currentTargetId = undefined;
    const target = formationTarget(session);
    if (!target) return false;
    if (distance(loc(bot), target) > 100 && !bot.state?.fetchTowards?.() && invoke('GameServer/Effects/EffectRestrictions').canMove(bot)) {
        bot.moveTo({ from: loc(bot), to: target });
    }
    session.lastDecision = { action: 'command_party_regroup', at: Date.now() };
    return true;
}

function canAttack(session, target) {
    if (!target) return true;
    const group = groupFor(session), commander = group?.commander || session?.followPlayerSession;
    if (session?.partyCompanion && commander?.commandParties?.size) {
        const Safety = invoke('GameServer/Bot/AI/BotRaidSafety');
        if (Safety.isProtectedRaidEntity(target) && !Safety.canEngagePlayerPartyRaid(session, target, commander)) return false;
    }
    const id = target.fetchId?.(), siegeMatch = Boolean(session.botSiegeParty && session.siegeMonsterId && session.siegeMonsterId === id);
    const outcome = addon.botAiPlanClanCmdCanAttack(
        Boolean(group), Boolean(group && !siegeMatch && regrouping(group)),
        Boolean(session.botSiegeParty), siegeMatch, Boolean(session.botStay), Boolean(session.stayLocation),
        session.stayLocation ? distance(session.stayLocation, loc(target)) : 0,
        Boolean(session.playerSiegeCastle), Boolean(session.siegeDefensePost),
        Boolean(id && (session.siegeFocusId === id || session.siegePvpFocus?.id === id)), target.siegeType === 'guard'
    );
    if (outcome === 'allow') return true;
    if (outcome === 'check_siege_defender') {
        const siege = require('../../Siege/Runtime');
        return siege.participant(session.actor) === 'defender'
            && (siege.enemies(session.actor, target) || (target.siegeType === 'flag' && siege.canHarm(session.actor, target)));
    }
    return outcome === 'check_guard_attacking' && Boolean(require('../../Siege/BotSiegeTargets').guardAttackingParty(session, target));
}

function canTaunt(session, target) {
    const group = groupFor(session);
    if (!group) return true;
    if (invoke('GameServer/Bot/AI/BotRaidSafety').isRaidBoss(target)) return false;
    const victimId = Number(target.fetchDestId?.());
    return !combatSessions(group.commander).some((m) => m !== session && Number(m.actor.fetchId()) === victimId
        && invoke('GameServer/Bot/AI/BotSkillCapabilities').aggressionSkill(m.actor));
}

const followBody = (session, partySession = session.followPlayerSession) => {
    const group = groupFor(session);
    return group && session === group.owner && !session.botStay && current(group) ? group.commander : partySession;
};

function followLeader(session, bot) {
    const group = groupFor(session);
    if (!group || session !== group.owner || session.currentTargetId || bot.state?.fetchCasts?.() || bot.state?.fetchHits?.()) return false;
    const target = session.botStay ? session.stayLocation : formationTarget(session);
    if (!target || distance(loc(bot), target) <= 100 || bot.state?.fetchTowards?.()) return true;
    if (invoke('GameServer/Effects/EffectRestrictions').canMove(bot)) bot.moveTo({ from: loc(bot), to: target });
    return true;
}

function syncLoot(commander) {
    for (const group of commander?.commandParties?.values() || []) {
        if (!group.active) continue;
        group.owner.lastGroundLootScanAt = 0;
        if (!companion().getSettings(commander).lootPickupEnabled) roster(group).forEach((m) => companion().cancelGroundPickup(m));
    }
}

function prepareRaid(group, session, Generics, bossId, { combat = false } = {}) {
    if (group.raidReadyFor === bossId) return false;
    const members = roster(group).filter((s) => !s.actor.isDead?.() && s.actor.fetchIsOnline?.() !== false);
    const Support = invoke('GameServer/Bot/AI/BotSupportPlanner');
    const waiting = (m) => !!(m.activeSupportCast && m.actor.state?.fetchCasts?.()) || Number(m.pendingSupportCast?.expiresAt || 0) > Date.now();
    const pending = members.some(waiting);
    const action = pending ? null : Support.nextPartyAction(members.map((s) => ({ actor: s.actor, leader: s === group.owner })),
        members.map((s) => s.actor), { partyMusicLast: true });
    if (action?.provider === session.actor) {
        const bot = session.actor;
        invoke('GameServer/Bot/AI/BotPvpTactics').stop(session, bot);
        if (bot.state?.fetchSeated?.()) posture(session, bot, false);
        Support.queueSupportCast(session, action);
        Generics.skillExec(session, bot, { id: action.target.fetchId(), selfId: action.skill.fetchSelfId(), ctrl: false });
    }
    const step = addon.botAiPlanClanCmdPrepareRaid(pending, Boolean(action), combat, action?.provider === session.actor, waiting(session),
        !combat && !pending && !action && members.every((s) => invoke('GameServer/Bot/AI/RestPolicy').raidReady(s.actor,
            { hp: s.actor.fetchHp(), maxHp: s.actor.fetchMaxHp(), mp: s.actor.fetchMp(), maxMp: s.actor.fetchMaxMp() })));
    if (step === 2) session.actor.automation?.replenishVitals?.(session.actor);
    if (step === 3) group.raidReadyFor = bossId;
    return step === 1 || step === 2;
}

function handleCommand(player, text, isCurrent) {
    const cmd = addon.botAiPlanClanCmdParse(String(text || ''));
    if (!cmd.matched) return false;
    if (!authorized(player) || !companion().membersForLeader(player).length) { reply(player, 'A clan leader with an active main party is required.'); return true; }
    if (cmd.action === 'parties') {
        for (const g of player.commandParties?.values() || []) {
            const members = roster(g);
            reply(player, addon.botAiPlanClanCmdFormatPartyLine(g.number, g.owner.actor?.fetchName?.() || undefined, members.length,
                g.movement, members.map((s) => s.actor.fetchName()), members.map((s) => Boolean(s.actor.isDead?.()))));
        }
        if (!player.commandParties?.size) reply(player, 'No additional parties.');
        return true;
    }
    if (cmd.action === 'createparty') {
        if (!cmd.arg) { reply(player, 'Usage: .createparty <leader>'); return true; }
        player.commandParties ||= new Map();
        const number = (player.nextCommandPartyNumber || 0) + 1;
        player.nextCommandPartyNumber = number;
        const group = { number, commander: player, commanderActor: player.actor, members: new Set(), lootKey: `command:${randomUUID()}`, active: true, movement: 'follow' };
        group.owner = { actor: player.actor, clanCommandParty: group, dataSendToMe() {}, dataSendToOthers() {}, dataSendToMeAndOthers() {} };
        player.commandParties.set(number, group);
        group.pending = recruit(group, cmd.arg, isCurrent).then((ok) => {
            if (!ok || !current(group)) { dismiss(group); if (player.actor === group.commanderActor && (!isCurrent || isCurrent())) reply(player, `Could not create p${number}.`); }
            else if (!isCurrent || isCurrent()) reply(player, `Created p${number}, leader ${group.owner.actor.fetchName()}.`);
        }).catch((error) => { dismiss(group); utils.infoWarn('ClanParty', 'create failed: %s', error.message); });
        return true;
    }
    if (cmd.kind === 'movement') {
        const { selector, order } = cmd;
        if (selector === 'main' || selector === 'all') {
            if (order === 'hold') { if (companion().holdParty(player).ok) companion().updateSettings(player, { movementMode: 'hold' }); }
            else if (order === 'regroup') companion().beginRegroup(player);
            else {
                delete player.partyRegroupDirective;
                companion().updateSettings(player, { movementMode: 'follow' });
                companion().membersForLeader(player).forEach((s) => {
                    s.botStay = false; s.stayLocation = null;
                    eachResumeFollow(s, (r) => { r.botStay = false; r.stayLocation = null; });
                    invoke('GameServer/Bot/BotAI').wakeup(s, { urgent: true });
                });
            }
        }
        (selector === 'all' ? [...(player.commandParties?.values() || [])] : [player.commandParties?.get(cmd.partyNumber)].filter(Boolean)).forEach((g) => movement(g, order));
        reply(player, `${selector}: ${order}.`);
        return true;
    }
    const group = player.commandParties?.get(cmd.partyNumber);
    if (!group?.active) { reply(player, 'That party does not exist.'); return true; }
    if (cmd.action === 'dismiss') { dismiss(group); return true; }
    if (!group.leaderAssigned) { reply(player, 'That party is not ready.'); return true; }
    if (cmd.action === 'invite') {
        if (!cmd.arg) { reply(player, 'Specify a character name.'); return true; }
        group.pending = (group.pending || Promise.resolve()).then(() => recruit(group, cmd.arg, isCurrent)).then((ok) => {
            if (player.actor === group.commanderActor && (!isCurrent || isCurrent())) reply(player, ok ? `Joined p${group.number}: ${cmd.arg}.` : `Could not invite ${cmd.arg}.`);
        }).catch((error) => utils.infoWarn('ClanParty', 'invite failed: %s', error.message));
    } else {
        const member = roster(group).find((s) => s.actor.fetchName().toLowerCase() === cmd.arg?.toLowerCase());
        if (!member) { reply(player, 'Character is not in that party.'); return true; }
        if (cmd.action === 'leader') setLeader(group, member);
        else companion().detach(group.owner, member, { source: 'command_party_kick' });
    }
    return true;
}

module.exports = { groupFor, commanderFor, authorized, current, roster, combatSessions, memberAttached, memberDetached,
    dismiss, dismissAll, recruit, movement, applyMemberOrder, formationTarget, followBody, followLeader, syncLoot, prepareRaid, regrouping, handleMovement, canAttack, canTaunt, handleCommand };
