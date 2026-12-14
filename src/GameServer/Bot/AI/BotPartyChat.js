const { speech: botText } = require('./BotSpeechLanguage');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiDialoguePartyChatPrepare', 'botAiDialoguePartyChatDidLand'
])();

const PRIORITIES = Object.freeze({
    critical: { dedupeMs: 3000, partyCooldownMs: 0 }, coordination: { dedupeMs: 12000, partyCooldownMs: 7000 },
    informational: { dedupeMs: 30000, partyCooldownMs: 15000 }, social: { dedupeMs: 180000, partyCooldownMs: 180000 },
    direct: { dedupeMs: 3000, partyCooldownMs: 0 }
});
const RESULT_TIMEOUT_MS = 35000, EVENT_HISTORY_MS = 180000;
const idOf = (x) => Number(x?.fetchId?.() || x?.fetchSelfId?.() || 0);
const stateFor = (s, standalone = false) => {
    const owner = (s?.partyCompanion === true ? s.followPlayerSession : null) || (standalone ? s : null);
    return owner ? (owner.botPartyChat ||= { events: {}, lastPartyMessageAt: 0, sequence: 0 }) : null;
};

function announce(session, entry = {}) {
    const state = stateFor(session, !!entry.targetSession);
    if (!session?.actor || !entry.key || !state) return false;
    const now = Number(entry.now || Date.now());
    const res = addon.botAiDialoguePartyChatPrepare(
        Object.entries(state.events).map(([key, at]) => ({ key, at: Number(at || 0) })),
        Number(state.lastPartyMessageAt || 0), Number(state.sequence || 0), String(entry.priority || ''),
        Number.isFinite(Number(entry.dedupeMs)) ? Number(entry.dedupeMs) : undefined, String(entry.key),
        entry.text ? String(entry.text) : undefined, Array.isArray(entry.templates) ? entry.templates.map(String) : [], now
    );
    for (const k of res.expiredKeys) delete state.events[k];
    state.sequence = res.nextSequence;
    if (!res.allowed) return false;
    const BotManager = invoke('GameServer/Bot/BotManager');
    const sent = entry.targetSession ? BotManager.botTell(session, entry.targetSession, res.chosenText) : BotManager.botPartySay(session, res.chosenText);
    if (sent === false) return false;
    state.events[entry.key] = now;
    state.lastPartyMessageAt = now;
    return true;
}

function announceNpcAdd(session, npc, protectedActor) {
    const nid = idOf(npc), pid = idOf(protectedActor);
    if (!nid || !pid) return false;
    const nName = npc.fetchName?.() || botText("A mob"), pName = protectedActor.fetchName?.() || botText("a party member");
    return announce(session, {
        priority: 'critical', dedupeMs: 45000, key: `add:${nid}:${pid}`,
        templates: [botText("Add on {0}: {1}.", pName, nName), botText("{0} is on {1} — assist.", nName, pName)]
    });
}

function announceHealManaShortage(session, target) {
    const tid = idOf(target);
    if (!tid) return false;
    const tName = target.fetchName?.() || botText("the party");
    return announce(session, {
        priority: 'critical', dedupeMs: 30000, key: `heal-low-mp:${tid}`,
        templates: [botText("No MP for a heal on {0}.", tName), botText("I need MP before I can heal {0}.", tName)]
    });
}

const didLand = (o) => addon.botAiDialoguePartyChatDidLand(!!o?.effect, !!o?.resurrected, Number(o?.heal || 0), Number(o?.mpRestore || 0), Number(o?.cpRestore || 0));

function recordSupportCredit(session, request, target, skill) {
    const leader = session?.partyCompanion === true ? session.followPlayerSession : null;
    const tid = idOf(target);
    const belongs = leader?.actor && (tid === idOf(leader.actor) || (invoke('GameServer/Bot/BotManager').sessions || [])
        .some((c) => c?.partyCompanion === true && c.followPlayerSession === leader && idOf(c.actor) === tid));
    if (!belongs) return false;
    const now = Date.now(), key = `${request.kind}:${tid}:${idOf(skill)}`, map = (session.partySupportSocialCredit ??= new Map());
    if (now - Number(map.get(key) || 0) < 60000) return false;
    map.set(key, now);
    if (map.size > 100) for (const [k, at] of map) if (now - Number(at) >= 60000) map.delete(k);
    invoke('GameServer/Bot/AI/BotSocialMemory').recordEvent(leader, session, 'supported_party', `${request.kind} ${idOf(skill)} on ${tid}`);
    return true;
}

function resultEntry(request, target, skill) {
    const tName = target.fetchName?.() || botText("the party"), sName = skill.fetchName?.() || 'Support';
    const tid = target.fetchId?.() || tName, sid = skill.fetchSelfId?.() || sName;
    if (request.kind === 'emergency_heal') return { priority: 'critical', key: `emergency-heal:${tid}`, templates: [botText("Emergency heal landed on {0}.", tName), botText("{0} is stabilized.", tName)] };
    if (request.kind === 'resurrection') return { priority: 'critical', key: `resurrection:${tid}`, templates: [botText("{0} is back up.", tName), botText("Resurrection landed on {0}.", tName)] };
    if (request.kind === 'heal') return { priority: 'direct', key: `direct-heal:${tid}:${sid}`, targetSession: request.targetSession, templates: [botText("{0}, {1} landed.", tName, sName), botText("{0}, you're healed.", tName)] };
    return { priority: 'direct', key: `direct-support:${tid}:${sid}`, targetSession: request.targetSession, templates: [botText("{0} is up on {1}.", sName, tName), botText("{0} has {1} now.", tName, sName)] };
}

function expectSkillResult(session, request = {}) {
    if (!session?.actor || !request.target || !request.skill) return false;
    session.pendingPartyChatResult = { targetId: idOf(request.target), skillId: idOf(request.skill), kind: request.kind || 'support', targetSession: request.targetSession || null, expiresAt: Date.now() + RESULT_TIMEOUT_MS };
    return true;
}

function confirmSkillResult(session, actor, target, skill, outcome) {
    const req = session?.pendingPartyChatResult;
    if (!req || Number(req.expiresAt || 0) <= Date.now()) { if (session) session.pendingPartyChatResult = undefined; return false; }
    if (Number(req.targetId) !== idOf(target) || Number(req.skillId) !== idOf(skill)) return false;
    session.pendingPartyChatResult = undefined;
    if (!didLand(outcome)) return false;
    recordSupportCredit(session, req, target, skill);
    return announce(session, resultEntry(req, target, skill));
}

function cancelExpectedSkillResult(session, actor, target, skill) {
    const req = session?.pendingPartyChatResult;
    if (!req || Number(req.targetId) !== idOf(target) || Number(req.skillId) !== idOf(skill)) return false;
    session.pendingPartyChatResult = undefined;
    return true;
}

module.exports = { PRIORITIES, RESULT_TIMEOUT_MS, EVENT_HISTORY_MS, announce, announceNpcAdd, announceHealManaShortage, expectSkillResult, confirmSkillResult, cancelExpectedSkillResult, didLand };
