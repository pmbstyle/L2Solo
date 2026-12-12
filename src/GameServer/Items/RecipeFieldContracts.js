const catalog = require('../../../data/Recipes/c4_high_grade_recipe_quests.json');
const RecipeItems = require('./C4RecipeItems');

function contract(sourceId, definition) {
    const source = catalog.find(row => row.quest === sourceId);
    const pools = source.exchanges.map(exchange => ({
        name: exchange.option,
        recipes: [...new Set(exchange.outcomes.filter(outcome => outcome.chance > 0)
            .flatMap(outcome => (outcome.items || []).map(item => item.selfId)))].filter(id => RecipeItems.resolve(id))
    }));
    if (pools.some(pool => !pool.recipes.length)) throw new Error(`Recipe contract Q${definition.id} has an empty reward pool`);
    return { ...definition, npc: source.startNpc, pools, rewardIds: [...new Set(pools.flatMap(pool => pool.recipes))] };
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
    })
];

module.exports = { contracts };
