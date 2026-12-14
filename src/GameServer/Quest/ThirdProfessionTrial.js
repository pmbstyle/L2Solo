const QuestNative = require('../../QuestNative');

const id = 1001;
const minLevel = 76;

const assignments = QuestNative.thirdProfAssignments().map((a) => ({
    classes: a.classes,
    name: a.name,
    stages: a.stages,
}));

const killNpcs = QuestNative.thirdProfKillNpcs();
const routeCache = new Map();
const standardAssignmentByTarget = new Map();
for (const a of assignments) {
    for (const c of a.classes) standardAssignmentByTarget.set(c, a);
}

function forClass(classId) {
    const key = Number(classId);
    if (!Number.isInteger(key)) return undefined;
    if (routeCache.has(key)) return routeCache.get(key);
    const raw = QuestNative.thirdProfForClass(key);
    const route = raw
        ? { classId: raw.classId, className: raw.className, assignment: assignments[raw.assignmentIndex] }
        : undefined;
    routeCache.set(key, route);
    return route;
}

function readyToFinish(route, variables) {
    if (!route || !variables) return false;
    const routeClassId = Number(route.classId);
    const targetClassId = Number(variables.targetClassId);
    const cond = Number(variables.cond);
    const kills = Number(variables.kills);
    if (!Number.isInteger(routeClassId) || !Number.isInteger(targetClassId) || !Number.isInteger(cond) || !Number.isInteger(kills)) {
        return false;
    }
    const standard = standardAssignmentByTarget.get(routeClassId);
    const stages = route.assignment?.stages;
    const matchesStandard = standard && (
        route.assignment === standard
        || (Array.isArray(stages)
            && stages.length === standard.stages.length
            && stages[stages.length - 1]?.count === standard.stages[standard.stages.length - 1].count)
    );
    if (matchesStandard) {
        return QuestNative.thirdProfReadyToFinishForTarget(routeClassId, targetClassId, cond, kills);
    }
    if (targetClassId !== routeClassId || !Array.isArray(stages) || !stages.length) return false;
    const finalStage = stages.length;
    return cond === finalStage && kills === stages[finalStage - 1]?.count;
}

module.exports = { id, minLevel, forClass, killNpcs, readyToFinish };
