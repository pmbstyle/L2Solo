const QuestNative = require('../../QuestNative');

const SOULSHOT = 5789;
const SPIRITSHOT = 5790;
const ELIGIBLE = 1;
const NOT_ELIGIBLE = 0;
const UNKNOWN = -1;

function policy() {
    const configured = String(options.default.General?.newbieRewardPolicy ?? 'strict').toLowerCase();
    return ['strict', 'grant', 'always'].includes(configured) ? configured : 'strict';
}

function isEligible(actor) {
    const flag = Number(actor.fetchNewbie?.() ?? actor.newbie ?? UNKNOWN);
    return QuestNative.beginnerIsEligible(policy(), Number.isFinite(flag) ? flag : UNKNOWN);
}

function isMage(actor, orcUsesSoulshots = false) {
    const classId = Number(actor.fetchClassId?.() ?? actor.classId ?? -1);
    const race = Number(actor.fetchRace?.() ?? actor.race ?? -1);
    if (!Number.isFinite(classId)) return false;
    return QuestNative.beginnerIsMage(classId, Number.isFinite(race) ? race : -1, Boolean(orcUsesSoulshots));
}

function plan(actor, { threshold, soulshots, spiritshots = 0, orcUsesSoulshots = false }) {
    const flag = Number(actor.fetchNewbie?.() ?? actor.newbie ?? UNKNOWN);
    const race = Number(actor.fetchRace?.() ?? actor.race ?? -1);
    const classId = Number(actor.fetchClassId?.() ?? actor.classId ?? -1);
    const shots = Number(actor.fetchNewbieShotsReceived?.() ?? actor.newbieShotsReceived ?? 0);
    const res = QuestNative.beginnerPlan(
        policy(),
        Number.isFinite(flag) ? flag : UNKNOWN,
        Number.isFinite(race) ? race : -1,
        Number.isFinite(classId) ? classId : -1,
        Number.isFinite(shots) ? Math.max(0, shots) : 0,
        threshold,
        soulshots,
        spiritshots,
        Boolean(orcUsesSoulshots),
    );
    return res ? { items: [[res.itemId, res.amount]], received: res.received, voice: res.voice } : null;
}

function flagForNewCharacter(existingCharactersOnAccount) {
    return QuestNative.beginnerFlagForNewChar(policy(), existingCharactersOnAccount);
}

module.exports = {
    SOULSHOT, SPIRITSHOT, ELIGIBLE, NOT_ELIGIBLE, UNKNOWN,
    policy, isEligible, isMage, plan, flagForNewCharacter,
};
