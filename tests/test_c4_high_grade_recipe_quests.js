const assert = require('assert');

require('../src/Global');

const DataCache = invoke('GameServer/DataCache');
const C4RecipeItems = invoke('GameServer/Items/C4RecipeItems');
const quests = require('../data/Recipes/c4_high_grade_recipe_quests.json');

// The reference reward tables also supply recipe pools for L2Solo field contracts.
const sGradeSet = [6881, 6883, 6885, 6887, 6891, 6893, 6895, 6897, 6899, 7580];
const sealedJewels = [6847, 6849, 6851];
const expected = {
    358: [5364, 5366, 6329, 6331, 6333, 6335, 6337, 6339],
    372: [5368, 5370, 5380, 5382, 5392, 5394, 5404, 5406, 5426, 5428, 5430, 5432],
    375: [5348, 5350, 5352],
    376: [5332, 5334, 5340, 5346, 5354, 5416, 5418, 5424],
    377: [5336, 5338, 5420, 5422],
    617: sGradeSet,
    619: sGradeSet,
    620: sGradeSet,
    621: sealedJewels,
    622: sealedJewels,
    623: sealedJewels
};

DataCache.init();
const templates = new Set(DataCache.items.map((item) => item.selfId));

assert.deepStrictEqual(quests.map((quest) => quest.quest), Object.keys(expected).map(Number));
quests.forEach((quest) => {
    assert.ok(quest.exchanges.length > 0, `quest ${quest.quest} must have an exchange`);
    const recipes = new Set();
    quest.exchanges.forEach((exchange) => {
        assert.ok(exchange.give.length > 0 && exchange.give.every((item) => item.count > 0),
            `quest ${quest.quest} exchanges must name what is handed in`);
        assert.strictEqual(exchange.outcomes.reduce((sum, outcome) => sum + outcome.chance, 0), 100,
            `quest ${quest.quest} outcome chances must cover every turn-in`);
        exchange.outcomes.flatMap((outcome) => outcome.items || []).forEach((item) => {
            if (C4RecipeItems.resolve(item.selfId)) recipes.add(item.selfId);
            assert.ok(templates.has(item.selfId), `reward ${item.selfId} must have a loaded template`);
        });
    });
    assert.deepStrictEqual([...recipes].sort((a, b) => a - b), expected[quest.quest],
        `quest ${quest.quest} must hand out exactly its Lisvus recipe scrolls`);
});

// Q619 & Q620 Four Sepulchers drop accuracy & mission-room boss exclusion checks.
const q619 = quests.find((quest) => quest.quest === 619);
const q620 = quests.find((quest) => quest.quest === 620);
assert.strictEqual(Object.keys(q619.drops[0].chanceByMonster).length, 121,
    'Q619 Broken Relic Part must cover only the 121 dropping Imperial Tomb / Sepulcher combat monsters');
assert.strictEqual(Object.keys(q619.drops[1].chanceByMonster).length, 121,
    'Q619 Entrance Pass must exclude non-dropping Sepulcher mission-room bosses');
assert.strictEqual(Object.keys(q620.drops[0].chanceByMonster).length, 79,
    'Q620 Sealed Box must cover only the 79 dropping Four Sepulchers room monsters');
for (const excludedId of ['12985', '13000', '13031', '13066', '13078', '13090']) {
    assert.strictEqual(q619.drops[0].chanceByMonster[excludedId], undefined, `Q619 must exclude non-dropping Sepulcher NPC ${excludedId}`);
    assert.strictEqual(q620.drops[0].chanceByMonster[excludedId], undefined, `Q620 must exclude non-dropping Sepulcher NPC ${excludedId}`);
}
assert.strictEqual(q619.drops[0].chanceByMonster['13091'], undefined, 'Q619 must exclude Halisha Treasure Box (13091)');
// Positive controls: Q620 per-type C4 drop rates (51% strong, 44% weak, 10% teleport, 90% scarab boss).
assert.strictEqual(q620.drops[0].chanceByMonster['12955'], 51, 'Q620 strong room boss (12955) drop rate must be 51%');
assert.strictEqual(q620.drops[0].chanceByMonster['12956'], 44, 'Q620 weak room boss (12956) drop rate must be 44%');
assert.strictEqual(q620.drops[0].chanceByMonster['12957'], 10, 'Q620 teleport room boss (12957) drop rate must be 10%');
assert.strictEqual(q620.drops[0].chanceByMonster['12976'], 90, 'Q620 scarab room boss (12976) drop rate must be 90%');

console.log('C4 high-grade recipe quest table checks passed');
