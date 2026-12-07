const { speech: botText } = require('./BotSpeechLanguage');
const ChatterItems = require('./BotChatterItems');

const PRIORITIES = Object.freeze({
    critical: { dedupeMs: 3000, partyCooldownMs: 0 },
    coordination: { dedupeMs: 12000, partyCooldownMs: 7000 },
    informational: { dedupeMs: 30000, partyCooldownMs: 15000 },
    social: { dedupeMs: 180000, partyCooldownMs: 180000 },
    direct: { dedupeMs: 3000, partyCooldownMs: 0 }
});

const RESULT_TIMEOUT_MS = 35000;
const EVENT_HISTORY_MS = Math.max(...Object.values(PRIORITIES).map((priority) => priority.dedupeMs));

function leaderFor(session) {
    return session?.partyCompanion === true ? session.followPlayerSession || null : null;
}

function stateFor(session, allowStandalone = false) {
    const owner = leaderFor(session) || (allowStandalone ? session : null);
    if (!owner) return null;
    if (!owner.botPartyChat) {
        owner.botPartyChat = {
            events: {},
            lastPartyMessageAt: 0,
            sequence: 0
        };
    }
    return owner.botPartyChat;
}

function clean(text) {
    return String(text || '').replace(/\s+/g, ' ').trim().slice(0, 120);
}

function chooseText(entry, state) {
    if (entry.text) return clean(entry.text);
    const templates = Array.isArray(entry.templates) ? entry.templates : [];
    if (templates.length === 0) return '';
    const index = state.sequence % templates.length;
    state.sequence += 1;
    return clean(templates[index]);
}

function canSend(state, entry, now) {
    Object.entries(state.events).forEach(([key, at]) => {
        if (now - Number(at || 0) > EVENT_HISTORY_MS) delete state.events[key];
    });
    const priority = PRIORITIES[entry.priority] || PRIORITIES.coordination;
    const dedupeMs = Number.isFinite(Number(entry.dedupeMs))
        ? Math.max(0, Number(entry.dedupeMs))
        : priority.dedupeMs;
    const previous = Number(state.events[entry.key] || 0);
    if (previous && now - previous < dedupeMs) return false;
    if (priority.partyCooldownMs > 0 && now - Number(state.lastPartyMessageAt || 0) < priority.partyCooldownMs) {
        return false;
    }
    return true;
}

function announceNpcAdd(session, npc, protectedActor) {
    const npcId = Number(npc?.fetchId?.() || 0);
    const protectedId = Number(protectedActor?.fetchId?.() || 0);
    if (!npcId || !protectedId) return false;

    const npcName = npc.fetchName?.() || botText("A mob");
    const protectedName = protectedActor.fetchName?.() || botText("a party member");
    return announce(session, {
        priority: 'critical',
        dedupeMs: 45000,
        key: `add:${npcId}:${protectedId}`,
        templates: [
            botText("Add on {0}: {1}.", protectedName, npcName),
            botText("{0} is on {1} — assist.", npcName, protectedName)
        ]
    });
}

function announceHealManaShortage(session, target) {
    const targetId = Number(target?.fetchId?.() || 0);
    if (!targetId) return false;

    const targetName = target.fetchName?.() || botText("the party");
    return announce(session, {
        priority: 'critical',
        dedupeMs: 30000,
        key: `heal-low-mp:${targetId}`,
        templates: [
            botText("No MP for a heal on {0}.", targetName),
            botText("I need MP before I can heal {0}.", targetName)
        ]
    });
}

function announce(session, entry = {}) {
    if (!session?.actor || !entry.key) return false;
    // A factual reply to a direct player request also matters outside a
    // companion party. Ambient and coordination events remain party-only.
    const state = stateFor(session, !!entry.targetSession);
    if (!state) return false;

    const now = Number(entry.now || Date.now());
    if (!canSend(state, entry, now)) return false;
    const text = chooseText(entry, state);
    if (!text || ChatterItems.mentionsRoutineSupply(text)) return false;

    const BotManager = invoke('GameServer/Bot/BotManager');
    const sent = entry.targetSession
        ? BotManager.botTell(session, entry.targetSession, text)
        : BotManager.botPartySay(session, text);
    if (sent === false) return false;

    state.events[entry.key] = now;
    state.lastPartyMessageAt = now;
    return true;
}

function expectSkillResult(session, request = {}) {
    if (!session?.actor || !request.target || !request.skill) return false;
    session.pendingPartyChatResult = {
        targetId: Number(request.target.fetchId?.() || 0),
        skillId: Number(request.skill.fetchSelfId?.() || 0),
        kind: request.kind || 'support',
        targetSession: request.targetSession || null,
        expiresAt: Date.now() + RESULT_TIMEOUT_MS
    };
    return true;
}

function didLand(outcome) {
    return !!(
        outcome?.effect ||
        outcome?.resurrected ||
        Number(outcome?.heal || 0) > 0 ||
        Number(outcome?.mpRestore || 0) > 0 ||
        Number(outcome?.cpRestore || 0) > 0
    );
}

function recordSupportCredit(session, request, target, skill) {
    const leaderSession = session?.partyCompanion === true ? session.followPlayerSession : null;
    if (!leaderSession?.actor) return false;
    const targetId = Number(target?.fetchId?.() || 0);
    const belongsToParty = targetId === Number(leaderSession.actor.fetchId?.() || 0) ||
        (invoke('GameServer/Bot/BotManager').sessions || []).some(candidate => (
            candidate?.partyCompanion === true &&
            candidate.followPlayerSession === leaderSession &&
            Number(candidate.actor?.fetchId?.() || 0) === targetId
        ));
    if (!belongsToParty) return false;
    const now = Date.now();
    const key = `${request.kind}:${target?.fetchId?.() || 0}:${skill?.fetchSelfId?.() || 0}`;
    session.partySupportSocialCredit ??= new Map();
    const previousAt = Number(session.partySupportSocialCredit.get(key) || 0);
    if (now - previousAt < 60000) return false;
    session.partySupportSocialCredit.set(key, now);
    if (session.partySupportSocialCredit.size > 100) {
        for (const [entryKey, at] of session.partySupportSocialCredit) {
            if (now - Number(at) >= 60000) session.partySupportSocialCredit.delete(entryKey);
        }
    }
    invoke('GameServer/Bot/AI/BotSocialMemory').recordEvent(
        leaderSession,
        session,
        'supported_party',
        `${request.kind} ${skill?.fetchSelfId?.() || 0} on ${target?.fetchId?.() || 0}`
    );
    return true;
}

function resultEntry(request, target, skill) {
    const targetName = target.fetchName?.() || botText("the party");
    const skillName = skill.fetchName?.() || 'Support';
    if (request.kind === 'emergency_heal') {
        return {
            priority: 'critical',
            key: `emergency-heal:${target.fetchId?.() || targetName}`,
            templates: [
                botText("Emergency heal landed on {0}.", targetName),
                botText("{0} is stabilized.", targetName)
            ]
        };
    }
    if (request.kind === 'resurrection') {
        return {
            priority: 'critical',
            key: `resurrection:${target.fetchId?.() || targetName}`,
            templates: [
                botText("{0} is back up.", targetName),
                botText("Resurrection landed on {0}.", targetName)
            ]
        };
    }
    if (request.kind === 'heal') {
        return {
            priority: 'direct',
            key: `direct-heal:${target.fetchId?.() || targetName}:${skill.fetchSelfId?.() || skillName}`,
            targetSession: request.targetSession,
            templates: [
                botText("{0}, {1} landed.", targetName, skillName),
                botText("{0}, you're healed.", targetName)
            ]
        };
    }
    return {
        priority: 'direct',
        key: `direct-support:${target.fetchId?.() || targetName}:${skill.fetchSelfId?.() || skillName}`,
        targetSession: request.targetSession,
        templates: [
            botText("{0} is up on {1}.", skillName, targetName),
            botText("{0} has {1} now.", targetName, skillName)
        ]
    };
}

function confirmSkillResult(session, actor, target, skill, outcome) {
    const request = session?.pendingPartyChatResult;
    if (!request || Number(request.expiresAt || 0) <= Date.now()) {
        if (session) session.pendingPartyChatResult = undefined;
        return false;
    }
    const doesNotMatchRequest = (
        Number(request.targetId) !== Number(target?.fetchId?.() || 0) ||
        Number(request.skillId) !== Number(skill?.fetchSelfId?.() || 0)
    );
    if (doesNotMatchRequest) return false;

    session.pendingPartyChatResult = undefined;
    if (!didLand(outcome)) return false;
    recordSupportCredit(session, request, target, skill);
    return announce(session, resultEntry(request, target, skill));
}

function cancelExpectedSkillResult(session, actor, target, skill) {
    const request = session?.pendingPartyChatResult;
    if (!request) return false;
    if (
        Number(request.targetId) !== Number(target?.fetchId?.() || 0) ||
        Number(request.skillId) !== Number(skill?.fetchSelfId?.() || 0)
    ) {
        return false;
    }
    session.pendingPartyChatResult = undefined;
    return true;
}

module.exports = {
    PRIORITIES,
    RESULT_TIMEOUT_MS,
    EVENT_HISTORY_MS,
    announce,
    announceNpcAdd,
    announceHealManaShortage,
    expectSkillResult,
    confirmSkillResult,
    cancelExpectedSkillResult,
    didLand
};
