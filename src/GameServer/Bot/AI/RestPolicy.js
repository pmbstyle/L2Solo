const addon = require('../../../NativeAddon').createRequiredLoader([
    'botRestPolicyThresholds', 'botRestPolicyPetRested', 'botRestPolicyBelowLines',
    'botRestPolicyRestedLine', 'botRestPolicyPartyHuntLine', 'botRestPolicyRestOver',
    'botRestPolicyRaidReady', 'botRestPolicySitsToRest'
])();
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const DataCache = invoke('GameServer/DataCache');
const C4SkillRules = invoke('GameServer/Skills/C4SkillRules');
const ColdCombatProfile = invoke('GameServer/Bot/Population/ColdCombatProfile');

const THRESHOLDS = addon.botRestPolicyThresholds();
const huntLine = addon.botRestPolicyPartyHuntLine(false);
const healerLine = addon.botRestPolicyPartyHuntLine(true);

const restsForMana = (subject, party = false) => (party ? BotRoles.needsPartyManaRecovery(subject) : BotRoles.shouldRestForMana(subject));
const sitsForMana = (subject, party = false) => restsForMana(subject, party) || (!party && healsWithMana(subject));
const restWaitsForMana = (subject, party = false) => (party ? restsForMana(subject) : sitsForMana(subject));

const manaHealers = new Map();
let healerTree = null;
function healsWithMana(subject) {
    const classId = Number(BotRoles.classIdOf(subject));
    const level = Number(typeof subject?.fetchLevel === 'function' ? subject.fetchLevel() : subject?.level);
    if (!Number.isInteger(classId) || classId < 0 || !(level > 0)) return false;
    if (healerTree !== DataCache.skillTree) { manaHealers.clear(); healerTree = DataCache.skillTree; }
    const key = classId * 1000 + level;
    let heals = manaHealers.get(key);
    if (heals !== undefined) return heals;
    const SoloSelfHeal = invoke('GameServer/Bot/AI/SoloSelfHeal');
    heals = ColdCombatProfile.skillsFor({ level, stats: { classId } }, classId, level).some((skill) => {
        if (skill.passive || !(Number(skill.mp) > 0)) return false;
        const semantic = C4SkillRules.resolveCached(skill);
        return SoloSelfHeal.selfHeal(semantic, null, true) && semantic.effectType !== 'buff'
            && semantic.condition?.actorHpPercentAtMost === undefined;
    });
    manaHealers.set(key, heals);
    return heals;
}

function belowLines(subject, hpRatio, mpRatio, options, manaRule) {
    const locked = Boolean(options?.locked), party = Boolean(options?.party);
    const lim = locked ? THRESHOLDS.locked : party ? THRESHOLDS.party : THRESHOLDS.solo;
    const hp = Number(hpRatio), mp = Number(mpRatio);
    const mana = !(hp < lim.hp) && mp < lim.mp ? Boolean(manaRule(subject, options?.party === true)) : false;
    const pet = options?.pet;
    return addon.botRestPolicyBelowLines(hp, mp, mana, party, locked, Boolean(pet), pet?.healable === true, pet ? Number(pet.ratio) : 0);
}

const needsRest = (subject, hpRatio, mpRatio, options = {}) => belowLines(subject, hpRatio, mpRatio, options, sitsForMana);
const needsRetreat = (subject, hpRatio, mpRatio, options = {}) => belowLines(subject, hpRatio, mpRatio, options, restsForMana);
const petRested = (pet) => (!pet ? true : addon.botRestPolicyPetRested(true, pet.healable === true, Number(pet.ratio)));

function restedLine(persona = null) {
    const raw = persona?.traits?.caution;
    return addon.botRestPolicyRestedLine(raw === undefined ? Number.NaN : Number(raw));
}

const partyHuntLine = (subject) => (BotRoles.isHealer(subject) ? healerLine : huntLine);

function restOver(vitals, { mana = false, pet = null, party = false, persona = null, whole = false, line = null } = {}) {
    const rawCaution = persona?.traits?.caution;
    return addon.botRestPolicyRestOver(
        Number(vitals?.hp) || 0, Number(vitals?.maxHp) || 0,
        Number(vitals?.mp) || 0, Number(vitals?.maxMp) || 0,
        Boolean(mana), Boolean(party), Boolean(whole),
        rawCaution === undefined ? Number.NaN : Number(rawCaution),
        line ? Number(line.hp) : undefined, line ? Number(line.mp) : undefined,
        Boolean(pet), pet?.healable === true, pet ? Number(pet.ratio) : 0
    );
}

function raidReady(subject, vitals = subject?.vitals || {}, paidCost = null) {
    return addon.botRestPolicyRaidReady(
        Number(vitals.hp), Number(vitals.maxHp), Number(vitals.mp), Number(vitals.maxMp),
        Number(paidCost?.hp) || 0, Number(paidCost?.mp) || 0, Boolean(restsForMana(subject, true))
    );
}

function sitsToRest(seated, standing, missingHp, missingMp, mana) {
    return addon.botRestPolicySitsToRest(
        Number(seated?.hp) || 0, Number(seated?.mp) || 0,
        Number(standing?.hp) || 0, Number(standing?.mp) || 0,
        Number(missingHp), Number(missingMp), Boolean(mana)
    );
}

module.exports = { THRESHOLDS, restsForMana, sitsForMana, restWaitsForMana, needsRest, needsRetreat, petRested, restedLine, partyHuntLine, restOver, raidReady, sitsToRest };
