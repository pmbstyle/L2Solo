const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiCombatRestThresholds', 'botAiCombatRestPetRested', 'botAiCombatRestBelowLines', 'botAiCombatRestRestedLine',
    'botAiCombatRestPartyHuntLine', 'botAiCombatRestOver', 'botAiCombatRestRaidReady', 'botAiCombatRestSitsToRest'
])();
const BotRoles = invoke('GameServer/Bot/AI/BotRoles'), DataCache = invoke('GameServer/DataCache');
const C4SkillRules = invoke('GameServer/Skills/C4SkillRules'), ColdCombatProfile = invoke('GameServer/Bot/Population/ColdCombatProfile');

const THRESHOLDS = addon.botAiCombatRestThresholds();
const restsForMana = (subject, party = false) => party ? BotRoles.needsPartyManaRecovery(subject) : BotRoles.shouldRestForMana(subject);
const sitsForMana = (subject, party = false) => restsForMana(subject, party) || (!party && healsWithMana(subject));
const restWaitsForMana = (subject, party = false) => party ? restsForMana(subject) : sitsForMana(subject, false);

const manaHealers = new Map();
let healerTree = null;
function healsWithMana(subject) {
    const classId = Number(BotRoles.classIdOf(subject)), level = Number(typeof subject?.fetchLevel === 'function' ? subject.fetchLevel() : subject?.level);
    if (!Number.isInteger(classId) || classId < 0 || !(level > 0)) return false;
    if (healerTree !== DataCache.skillTree) { manaHealers.clear(); healerTree = DataCache.skillTree; }
    const key = classId * 1000 + level;
    let heals = manaHealers.get(key);
    if (heals !== undefined) return heals;
    const SoloSelfHeal = invoke('GameServer/Bot/AI/SoloSelfHeal');
    heals = ColdCombatProfile.skillsFor({ level, stats: { classId } }, classId, level).some((skill) => {
        if (skill.passive || !(Number(skill.mp) > 0)) return false;
        const semantic = C4SkillRules.resolveCached(skill);
        return SoloSelfHeal.selfHeal(semantic, null, true) && semantic.effectType !== 'buff' && semantic.condition?.actorHpPercentAtMost === undefined;
    });
    manaHealers.set(key, heals);
    return heals;
}

const belowLines = (subject, hpRatio, mpRatio, options, manaRule) => {
    const pet = options?.pet, hp = hpRatio === undefined ? NaN : Number(hpRatio), mp = mpRatio === undefined ? NaN : Number(mpRatio);
    return addon.botAiCombatRestBelowLines(hp, mp, Boolean(options?.locked), Boolean(options?.party),
        mp < 0.95 ? Boolean(manaRule(subject, options?.party === true)) : false, Boolean(pet), pet?.healable === true, pet ? Number(pet.ratio) : 0);
};

const needsRest = (subject, hpRatio, mpRatio, options = {}) => belowLines(subject, hpRatio, mpRatio, options, sitsForMana);
const needsRetreat = (subject, hpRatio, mpRatio, options = {}) => belowLines(subject, hpRatio, mpRatio, options, restsForMana);
const petRested = (pet) => addon.botAiCombatRestPetRested(Boolean(pet), pet?.healable === true, pet ? Number(pet.ratio) : 0);
const restedLine = (persona = null) => addon.botAiCombatRestRestedLine(persona?.traits?.caution === undefined ? NaN : Number(persona.traits.caution));
const partyHuntLine = (subject) => addon.botAiCombatRestPartyHuntLine(BotRoles.isHealer(subject));
const restOver = (vitals, { mana = false, pet = null, party = false, persona = null, whole = false, line = null } = {}) =>
    addon.botAiCombatRestOver(Number(vitals?.hp) || 0, Number(vitals?.mp) || 0, Math.max(1, Number(vitals?.maxHp) || 0), Math.max(1, Number(vitals?.maxMp) || 0),
        Boolean(mana), Boolean(pet), pet?.healable === true, pet ? Number(pet.ratio) : 0, Boolean(party),
        persona?.traits?.caution === undefined ? NaN : Number(persona.traits.caution), Boolean(whole), Boolean(line), Number(line?.hp), Number(line?.mp));
function raidReady(subject, vitals = subject?.vitals || {}, paidCost = null) {
    const hp = vitals.hp === undefined ? NaN : Number(vitals.hp), maxHp = vitals.maxHp === undefined ? NaN : Number(vitals.maxHp), paidHp = Number(paidCost?.hp) || 0;
    return addon.botAiCombatRestRaidReady(hp, maxHp, vitals.mp === undefined ? NaN : Number(vitals.mp), vitals.maxMp === undefined ? NaN : Number(vitals.maxMp),
        paidHp, Number(paidCost?.mp) || 0, Number.isFinite(hp + Math.max(0, paidHp)) && Number.isFinite(maxHp) && maxHp > 0 ? restsForMana(subject, true) : false);
}
const sitsToRest = (seated, standing, missingHp, missingMp, mana) => addon.botAiCombatRestSitsToRest(
    Number(seated?.hp) || 0, Number(seated?.mp) || 0, Number(standing?.hp) || 0, Number(standing?.mp) || 0,
    missingHp === undefined ? NaN : Number(missingHp), missingMp === undefined ? NaN : Number(missingMp), Boolean(mana));

module.exports = { THRESHOLDS, restsForMana, sitsForMana, restWaitsForMana, needsRest, needsRetreat, petRested, restedLine, partyHuntLine, restOver, raidReady, sitsToRest };
