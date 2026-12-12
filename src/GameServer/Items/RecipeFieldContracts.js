const catalog = require('../../../data/Recipes/c4_high_grade_recipe_quests.json');
const RecipeItems = require('./C4RecipeItems');
const { npcId: caveSurveyor } = require('../World/GiantsCaveSurveyor');

function contract(sourceId, { poolNames, ...definition }) {
    const source = catalog.find(row => row.quest === sourceId);
    const pools = source.exchanges.map((exchange, index) => ({
        name: poolNames?.[index] ?? exchange.option,
        recipes: [...new Set(exchange.outcomes.filter(outcome => outcome.chance > 0)
            .flatMap(outcome => (outcome.items || []).map(item => item.selfId)))].filter(id => RecipeItems.resolve(id))
    }));
    if (pools.some(pool => !pool.recipes.length)) throw new Error(`Recipe contract Q${definition.id} has an empty reward pool`);
    return { npc: source.startNpc, ...definition, pools, rewardIds: [...new Set(pools.flatMap(pool => pool.recipes))] };
}

const contracts = [
    contract(358, {
        id: 1007,
        moduleName: 'Q1007_ScoutTheForbiddenGateway',
        name: 'Scout the Forbidden Gateway',
        level: 63,
        brief: 'Aden needs an updated survey of the road through the Forbidden Gateway. Oltlin will exchange a completed patrol report for one shield or jewelry recipe.',
        hunts: [{ name: 'Forbidden Gateway patrol', targets: [672, 673], count: 150 }]
    }),
    contract(372, {
        id: 1008,
        moduleName: 'Q1008_MapTheTowerGarrison',
        name: 'Map the Tower Garrison',
        level: 64,
        brief: 'Walderal is mapping which parts of the Tower of Insolence are still defended. Survey all three sections for a recipe from an armor set of your choice.',
        hunts: [
            { name: 'Lower garrison', targets: [817, 821, 825], count: 60 },
            { name: 'Platinum Tribe posts', targets: [823, 826, 827, 828, 829], count: 45 },
            { name: 'Upper garrison', targets: [830, 831, 1062, 1069], count: 45 }
        ]
    }),
    contract(375, {
        id: 1009,
        moduleName: 'Q1009_ChartTheDeepLair',
        name: 'Chart the Deep Lair',
        level: 65,
        brief: "Manakia needs a count of Cave Howlers and Kariks in the deepest passages of Antharas' Lair. Bring back your survey for one robe recipe.",
        hunts: [
            { name: 'Cave passages', targets: [624], count: 60 },
            { name: 'Karik tunnels', targets: [629], count: 45 }
        ]
    }),
    contract(617, {
        id: 1010,
        moduleName: 'Q1010_SurveyTheFurnaceRoad',
        name: 'Survey the Furnace Road',
        npc: 8274,
        level: 74,
        partyKillCredit: true,
        brief: 'Fundin is planning a supply route through the Forge of the Gods. Survey the entrance from Goddard and the tunnels beyond it for one S-grade weapon recipe.',
        hunts: [
            { name: 'Forge entrance', targets: [1376, 1377, 1378, 1394, 1652], count: 120 },
            { name: 'Tepra tunnels', targets: [1379, 1380, 1381, 1653], count: 80 }
        ]
    }),
    contract(619, {
        id: 1011,
        moduleName: 'Q1011_SurveyTheImperialGuard',
        name: 'Survey the Imperial Guard',
        npc: 8263,
        level: 74,
        partyKillCredit: true,
        brief: 'Liesel is preparing a survey of the Imperial Tomb. File separate counts for the entrance creatures and the imperial garrison for one S-grade weapon recipe.',
        hunts: [
            { name: 'Tomb entrance', targets: [1396, 1397, 1398, 1399, 1402, 1403], count: 120 },
            { name: 'Imperial garrison', targets: [1406, 1407, 1408, 1409, 1414, 1415, 1416, 1417], count: 80 }
        ]
    }),
    contract(376, {
        id: 1012,
        moduleName: 'Q1012_MapTheUpperCaverns',
        name: 'Map the Upper Caverns',
        npc: caveSurveyor,
        level: 51,
        partyKillCredit: true,
        brief: 'Mara is drawing a safe route through the upper galleries of the Giants’ Cave. Count the creatures on both stretches of the route and bring her your survey for an A-grade armor recipe.',
        poolNames: ['Tallum Robe Pieces', 'Light Body Armor', 'Heavy Body Armor', 'Leg Armor'],
        hunts: [
            { name: 'Upper galleries', targets: [647, 648], count: 60 },
            { name: 'Side chambers', targets: [649, 650], count: 40 }
        ]
    }),
    contract(377, {
        id: 1013,
        moduleName: 'Q1013_SurveyTheLowerVaults',
        name: 'Survey the Lower Vaults',
        npc: caveSurveyor,
        level: 57,
        requiresContractId: 1012,
        partyKillCredit: true,
        brief: 'The upper route is on the map. Survey the lower passages held by the Lesser Giants. Mara will let you choose a category for your A-grade armor recipe.',
        poolNames: ['Light Body Armor', 'Heavy Body Armor'],
        hunts: [
            { name: 'Lower passages', targets: [654, 656], count: 60 },
            { name: 'Elder chambers', targets: [657, 658], count: 40 }
        ]
    })
];

module.exports = { contracts };
