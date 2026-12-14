const assert = require('assert');

require('../src/Global');

// Two 6000-unit grids. Spot ids: hot hunting (HuntingState) and the spot
// catalogue (SpotService) must put a point in the same cell, since hot target
// scoring compares a monster's cell with the bot's spot. NPC lookup: a radius
// search over 3x3 cells must find every NPC the client can see.

const Data = invoke('GameServer/DataCache');
const Npc = invoke('GameServer/Npc/Npc');
const Scorer = invoke('GameServer/Bot/AI/BotTargetScorer');
const SpotService = invoke('GameServer/Bot/AI/SpotService');
const Hunting = invoke('GameServer/Bot/AI/States/HuntingState');
const World = invoke('GameServer/World/World');
const Geo = invoke('GameServer/Geodata/GeodataEngine');
Data.init();

const savedScan = World.fetchNpcsInRadius;
const savedSight = Geo.canWalkStraight;
const savedScore = Scorer.score;
const savedNpc = World.npc;

function spotIdChecks() {
    const template = Data.npcs.find((npc) => npc.template?.kind === 'Monster' && Number(npc.template?.level) === 20);
    assert(template, 'fixture: a level 20 monster template');
    const monster = (id, locX, locY) => {
        const npc = new Npc(id, { ...utils.crushOb(template), locX, locY, locZ: 0, head: 0 });
        npc.fetchPassiveSkills = () => [];
        return npc;
    };
    const hunterAt = (locX, locY) => ({
        fetchClassId: () => 0, fetchLevel: () => 20, fetchLocX: () => locX, fetchLocY: () => locY, fetchLocZ: () => 0,
        fetchHp: () => 1000, fetchMaxHp: () => 1000, fetchMp: () => 300, fetchMaxMp: () => 300,
        fetchCollectivePAtk: () => 500, fetchCollectiveMAtk: () => 100, fetchCollectivePDef: () => 500,
        backpack: { fetchTotalWeaponKind: () => 'Weapon.Sword' }, skillset: { skills: [] }
    });
    const contexts = [];
    Scorer.score = (context) => {
        contexts.push(context);
        return savedScore(context);
    };
    Geo.canWalkStraight = () => true;
    // Cell borders on both axes, on both sides of zero.
    const cases = [
        { bot: [5999, 100], npcs: [[5990, 100], [6001, 100], [6000, 100]] },
        { bot: [-1, -1], npcs: [[0, 0], [-6000, -1], [-6001, -6001]] },
        { bot: [12001, -5999], npcs: [[11999, -5999], [12001, -6001]] }
    ];
    let id = 930000;
    for (const { bot, npcs } of cases) {
        const hunter = hunterAt(...bot);
        const monsters = npcs.map(([locX, locY]) => monster(id++, locX, locY));
        World.fetchNpcsInRadius = () => monsters;
        contexts.length = 0;
        Hunting.findPreferredMonster({ actor: hunter, plan: 'hunting' }, hunter, 2500);
        assert.strictEqual(contexts.length, monsters.length, 'fixture: every monster is scored');
        for (const context of contexts) {
            assert(SpotService.containsLocation({ id: context.currentSpotId },
                { locX: bot[0], locY: bot[1], locZ: 0 }), `bot cell ${context.currentSpotId} at ${bot}`);
        }
        monsters.forEach((npc, index) => {
            const loc = { locX: npc.fetchLocX(), locY: npc.fetchLocY(), locZ: 0 };
            assert(SpotService.containsLocation({ id: contexts[index].npcSpotId }, loc),
                `monster cell ${contexts[index].npcSpotId} at ${loc.locX},${loc.locY}`);
        });
    }
}

function npcGridChecks() {
    World.fetchNpcsInRadius = savedScan;
    const at = (locX, locY) => ({ fetchLocX: () => locX, fetchLocY: () => locY });
    const center = [5999, 5999];
    const visible = [at(11998, 5999), at(5999 + 4241, 5999 + 4241), at(-1, 5999), at(5999, 1), at(5999, 11999)];
    const hidden = [at(12000, 5999), at(5999 + 4243, 5999 + 4243)];
    World.npc = { grid: {} };
    for (const npc of [...visible, ...hidden]) {
        const key = World.npcGridKey(npc);
        (World.npc.grid[key] ||= []).push(npc);
    }
    const found = World.fetchNpcsInRadius(center[0], center[1], 6000);
    assert.deepStrictEqual(new Set(found), new Set(visible),
        'a radius search finds every NPC within the visibility radius, across cell borders');
}

function numericGridMirrorChecks() {
    World.fetchNpcsInRadius = savedScan;
    const movable = (id, locX, locY) => ({
        id,
        locX,
        locY,
        fetchId() { return this.id; },
        fetchLocX() { return this.locX; },
        fetchLocY() { return this.locY; }
    });

    // Positive control: indexSpawnsInGrid + addNpcToGrid uses numeric gridByCode mirror.
    const a = movable(940001, 100, 100);
    const b = movable(940002, 5990, 100);
    const far = movable(940003, 15000, 15000);
    World.npc = { spawns: [a, b, far], grid: {} };
    World.indexSpawnsInGrid();
    assert.strictEqual(World.npc.gridMirror, World.npc.grid);
    assert.ok(World.npc.gridByCode instanceof Map);
    assert.deepStrictEqual(new Set(World.fetchNpcsInRadius(100, 100, 6000)), new Set([a, b]));
    assert.deepStrictEqual(World.fetchNpcsInRadius(100, 100, -1), []);
    assert.deepStrictEqual(World.fetchNpcsInRadius(100, 100, Number.NaN), []);
    assert.deepStrictEqual(World.fetchNpcsInRadius(Number.NaN, 100, 1000), []);
    assert.deepStrictEqual(World.fetchNpcsInRadius(100, Infinity, 1000), []);
    assert.deepStrictEqual(new Set(World.fetchNpcsInRadius(100, 100, Infinity)), new Set([a, b]));

    // Moving an NPC tracked in gridKeys without gridCodes must still prune empty source sector from gridByCode.
    const migrant = movable(940004, 100, 100);
    const preKeys = new WeakMap([[migrant, '0_0']]);
    World.npc = { spawns: [migrant], grid: { '0_0': [migrant] }, gridKeys: preKeys };
    migrant.locX = 7000;
    World.addNpcToGrid(migrant);
    assert.strictEqual(World.npc.grid['0_0'], undefined);
    assert.strictEqual(World.npc.gridByCode.has((0 + 32768) * 65536 + (0 + 32768)), false,
        'empty moved-from sector must be deleted from gridByCode even without prior gridCodes');
    assert.deepStrictEqual(World.fetchNpcsInRadius(7000, 100, 500), [migrant]);

    // Pre-existing sector added directly to World.npc.grid after mirror init must sync into gridByCode.
    const manualExisting = movable(940005, 13000, 100);
    const addedLater = movable(940006, 13100, 100);
    World.npc.grid['2_0'] = [manualExisting];
    World.addNpcToGrid(addedLater);
    assert.deepStrictEqual(new Set(World.fetchNpcsInRadius(13050, 100, 500)), new Set([manualExisting, addedLater]));

    // Non-canonical keys ('1_', '01_0') must not overwrite canonical '1_0' during rebuild.
    const realNpc = movable(940007, 7000, 100);
    const ghostA = movable(940008, 7000, 100);
    const ghostB = movable(940009, 7000, 100);
    const freshNpc = movable(940010, 100, 100);
    World.npc = {
        spawns: [realNpc, freshNpc],
        grid: { '1_0': [realNpc], '1_': [ghostA], '01_0': [ghostB] }
    };
    World.addNpcToGrid(freshNpc);
    assert.deepStrictEqual(World.fetchNpcsInRadius(7000, 100, 500), [realNpc],
        'non-canonical keys must never clobber canonical gridByCode cells');

    // Missing gridByCode while gridMirror === grid must safely rebuild without throwing.
    delete World.npc.gridByCode;
    const recovered = movable(940011, 100, 200);
    World.addNpcToGrid(recovered);
    assert.ok(World.npc.gridByCode instanceof Map);
    assert.ok(World.fetchNpcsInRadius(100, 200, 500).includes(recovered));

    // Swap-pop removal keeps remaining sector entries intact and cleans up empty cells.
    assert.strictEqual(World.removeNpcFromGrid(freshNpc), true);
    assert.strictEqual(World.fetchNpcsInRadius(100, 100, 500).includes(freshNpc), false);
    assert.strictEqual(World.fetchNpcsInRadius(100, 200, 500).includes(recovered), true);

    // Out-of-int16-cell-range coordinates (> 32767 cells) fall back to string-keyed lookup cleanly.
    const edgeCoord = 32768 * 6000 + 100;
    const farEdge = movable(940012, edgeCoord, 100);
    World.addNpcToGrid(farEdge);
    assert.deepStrictEqual(World.fetchNpcsInRadius(edgeCoord, 100, 500), [farEdge]);
}

try {
    spotIdChecks();
    npcGridChecks();
    numericGridMirrorChecks();
    console.log('World grid checks passed');
} finally {
    World.fetchNpcsInRadius = savedScan;
    Geo.canWalkStraight = savedSight;
    Scorer.score = savedScore;
    World.npc = savedNpc;
}
