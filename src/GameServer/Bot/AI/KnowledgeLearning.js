const Config = invoke('GameServer/Bot/Population/PopulationConfig');
const DataCache = invoke('GameServer/DataCache');
const Formulas = invoke('GameServer/Formulas');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiDialogueLearningLearnedError', 'botAiDialogueLearningGradeOfLevel',
    'botAiDialogueLearningComputeStages', 'botAiDialogueLearningHalfLifeOf'
])();

const STAGE_KILL_FRACTION = 0.25, FIRST_ECONOMIC_HALF_LIFE = 3, INCOME_ERROR_FLOOR = 0.03;
let stageRows = null;

function learnedError(base, floor, points, halfLife) {
    const out = addon.botAiDialogueLearningLearnedError(Number(base), Number(floor), Number(points), Number(halfLife));
    if (!out.ok) throw new RangeError(out.err);
    return out.value;
}
function stages() {
    if (stageRows) return stageRows;
    const exp = Array.isArray(DataCache.experience) ? DataCache.experience.map(Number) : [];
    const npcs = Array.isArray(DataCache.npcs) ? DataCache.npcs.map((n) => ({
        selfId: Number(n.selfId), level: Number(n.template?.level), isMonster: n.template?.kind === 'Monster',
        raidBoss: Boolean(n.raidBoss || n.template?.raidBoss),
        reward: Formulas.calcAcquiredExp(Number(n.template?.level), Number(n.rewards?.exp))
    })) : [];
    const out = addon.botAiDialogueLearningComputeStages(exp, npcs);
    if (!out.ok) throw new Error(out.err);
    return (stageRows = Object.freeze(out.rows.map((r) => Object.freeze(r))));
}
function halfLifeOf(grade, domain = 'mobs') {
    const out = addon.botAiDialogueLearningHalfLifeOf(stages(), String(grade), String(domain));
    if (!out.ok) throw new RangeError(out.err);
    return out.value;
}

module.exports = {
    knowledgeEnabled: () => Config.knowledgeErrorsEnabled !== false, learnedError, INCOME_ERROR_FLOOR, stages, halfLifeOf,
    gradeOfLevel: (level) => addon.botAiDialogueLearningGradeOfLevel(Number(level)),
    stageError: (base, floor, points, grade, domain = 'mobs') => learnedError(base, floor, points, halfLifeOf(grade, domain)),
    STAGE_KILL_FRACTION, FIRST_ECONOMIC_HALF_LIFE
};
