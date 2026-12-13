const ClassProgression = require('../ClassProgression');

const id = 1001;
const minLevel = 76;
const assignments = [
    {
        classes: [88, 89, 90, 91, 99, 100, 106, 107, 113, 114],
        name: 'Hold the Road',
        stages: [
            { area: 'Blazing Swamp', targets: [1109, 1112], count: 6 },
            { area: 'Wall of Argos', targets: [1301, 1302], count: 6 }
        ]
    },
    {
        classes: [92, 93, 101, 102, 108, 109],
        name: 'Clear the Scout Route',
        stages: [
            { area: 'Wall of Argos', targets: [1296, 1297], count: 6 },
            { area: 'Wall of Argos', targets: [1304, 1305], count: 6 }
        ]
    },
    {
        classes: [94, 95, 96, 103, 104, 110, 111, 115],
        name: 'Contain the Disturbance',
        stages: [
            { area: 'Valley of Saints', targets: [1535, 1537], count: 6 },
            { area: 'Blazing Swamp', targets: [1114, 1115], count: 6 }
        ]
    },
    {
        classes: [97, 98, 105, 112, 116],
        name: 'Protect the Relief Patrol',
        stages: [
            { area: 'Forest of the Dead', targets: [1551, 1552, 1557, 1561, 1562], count: 6 },
            { area: 'Forest of the Dead', targets: [1574, 1576, 1577, 1578, 1579], count: 6 }
        ]
    },
    {
        classes: [117, 118],
        name: 'Reopen the Supply Line',
        stages: [
            { area: 'Garden of Beasts', targets: [1282, 1283, 1284, 1285, 1286, 1287, 1288, 1289], count: 6 },
            { area: 'Hot Springs', targets: [1315, 1320], count: 6 }
        ]
    }
];

const byParentClass = new Map(assignments.flatMap(assignment => assignment.classes.map(classId => {
    const target = ClassProgression.getThirdClass(classId);
    return [target.parentClassId, { classId, className: target.name, assignment }];
})));
const killNpcs = [...new Set(assignments.flatMap(assignment => assignment.stages.flatMap(stage => stage.targets)))];

function forClass(classId) {
    return byParentClass.get(Number(classId));
}

function readyToFinish(route, variables) {
    if (!route || Number(variables.targetClassId) !== route.classId) return false;
    const finalStage = route.assignment.stages.length;
    return Number(variables.cond) === finalStage
        && Number(variables.kills) === route.assignment.stages[finalStage - 1].count;
}

module.exports = { id, minLevel, forClass, killNpcs, readyToFinish };
