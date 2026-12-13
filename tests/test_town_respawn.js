const assert = require('assert');

require('../src/Global');

const TownRespawn = invoke('GameServer/World/TownRespawn');
const BotAI = invoke('GameServer/Bot/BotAI');
const WorldAreaCatalog = invoke('GameServer/World/WorldAreaCatalog');
const LevelingRoutes = invoke('GameServer/Bot/AI/LevelingRoutes');
const C4SevenSignsDungeonTeleports = invoke('GameServer/World/C4SevenSignsDungeonTeleports');

assert.strictEqual(
    WorldAreaCatalog.matches({ id: 'unconstrained_regression', name: 'Invalid catch-all' }, { locX: 0, locY: 0, locZ: 0 }),
    false,
    'an area without spatial constraints must not capture every world coordinate'
);

assert.deepStrictEqual(
    TownRespawn.getRespawnCoords(76000, 144000),
    { locX: 83446, locY: 147904, locZ: -3400 },
    'a player who dies near Giran should respawn beside the Giran gatekeeper'
);

assert.strictEqual(
    TownRespawn.getRegionGroup(49315, 248452, -5960),
    'ti_village',
    'the underground layer of cell 21_25 should resolve Elven Ruins to Talking Island'
);

const elvenRuins = WorldAreaCatalog.resolve({ locX: 45596, locY: 247589, locZ: -6518 });
assert.strictEqual(elvenRuins?.name, 'Elven Ruins', 'underground Elven Ruins coordinates must have a canonical game-area name');
assert.strictEqual(elvenRuins?.mapLayer, 'dungeon', 'Elven Ruins must not be projected onto the surface world map');
const decoratedElvenSpot = WorldAreaCatalog.decorateSpot({
    id: '7_41',
    name: 'Skeleton fields',
    density: 78,
    center: { locX: 45596, locY: 247589, locZ: -6518 }
});
assert.strictEqual(decoratedElvenSpot.name, 'Elven Ruins', 'canonical area metadata must replace generated mob-field labels');
assert.strictEqual(LevelingRoutes.roomForSpot(decoratedElvenSpot), 36,
    'a dense Elven Ruins room holds what its own spawns feed, capped like any field');
assert.strictEqual(decoratedElvenSpot.tagsAuthoritative, true, 'area tags must override incidental mob-name tags');
assert.strictEqual(
    WorldAreaCatalog.resolve({ locX: 45596, locY: 247589, locZ: -3400 }),
    null,
    'the surface layer above Elven Ruins must not inherit the dungeon identity'
);

const mithrilMines = WorldAreaCatalog.resolve({ locX: 176673, locY: -177656, locZ: 801 });
assert.strictEqual(mithrilMines?.name, 'Mithril Mines', 'the detached mine spawn cell must have its canonical game-area name');
assert.strictEqual(mithrilMines?.mapLayer, 'dungeon', 'Mithril Mines must not be projected into the sea on the surface atlas');
const decoratedMithrilSpot = WorldAreaCatalog.decorateSpot({
    id: '29_-30',
    name: 'Akaste Bone Soldier fields',
    density: 5,
    center: { locX: 176673, locY: -177656, locZ: 801 }
});
assert.strictEqual(decoratedMithrilSpot.name, 'Mithril Mines', 'mob-derived Akaste labels must be replaced by the canonical mine name');
assert.strictEqual(LevelingRoutes.roomForSpot(decoratedMithrilSpot), 9,
    'a five-spawn mine room holds one party, not the whole mine');
assert.deepStrictEqual(decoratedMithrilSpot.localStarterRegions, ['dwarf'], 'the low-level mine route must remain local to dwarven starters');
assert.strictEqual(decoratedMithrilSpot.tagsAuthoritative, true, 'canonical mine tags must override incidental mob-name tags');
assert.strictEqual(
    WorldAreaCatalog.resolve({ locX: 175301, locY: -186816, locZ: -1360 }),
    null,
    'the northeast coast surface overlapping cell 25_12 must not inherit the Mithril Mines identity'
);

C4SevenSignsDungeonTeleports.DUNGEONS.forEach((dungeon) => {
    const [insideX, insideY, insideZ] = dungeon.outside.destination;
    const [outsideX, outsideY, outsideZ] = dungeon.outside.spawn;
    const area = WorldAreaCatalog.resolve({ locX: insideX, locY: insideY, locZ: insideZ });
    assert.strictEqual(area?.name, dungeon.name, `${dungeon.name} interior must resolve to its canonical area`);
    assert.ok(area?.tags.includes('catacomb'),
        `${dungeon.name} must retain the shared Seven Signs routing tag`);
    assert.strictEqual(area?.tags.includes('necropolis'), dungeon.name.startsWith('Necropolis'),
        `${dungeon.name} must retain the precise dungeon subtype`);
    assert.deepStrictEqual(
        WorldAreaCatalog.publicArea(area).mapAnchor,
        { locX: outsideX, locY: outsideY, locZ: outsideZ },
        `${dungeon.name} must project to its authoritative outside Gatekeeper Ziggurat`
    );
    assert.strictEqual(
        WorldAreaCatalog.resolve({ locX: outsideX, locY: outsideY, locZ: outsideZ }),
        null,
        `${dungeon.name} outside entrance must remain on the surface layer`
    );
});

assert.deepStrictEqual(
    TownRespawn.getRespawnCoords(49315, 248452, -5960),
    { locX: -84058, locY: 244604, locZ: -3728 },
    'a player who dies inside Elven Ruins should respawn beside the Talking Island gatekeeper'
);

assert.deepStrictEqual(
    TownRespawn.getRespawnCoords(49315, 248452, -3400),
    { locX: 83446, locY: 147904, locZ: -3400 },
    'the surface layer of the same map cell must continue to resolve to Giran'
);

const otherDungeonRoutes = [
    {
        name: 'Elven Fortress',
        loc: [29294, 74968, -3776],
        respawn: { locX: 46976, locY: 51511, locZ: -2976 }
    },
    {
        name: 'Cave of Trials',
        loc: [9340, -112509, -2536],
        respawn: { locX: -45214, locY: -112512, locZ: -256 }
    },
    {
        name: 'Abandoned Coal Mines',
        loc: [139714, -177456, -1536],
        respawn: { locX: 115122, locY: -178176, locZ: -880 }
    },
    {
        name: 'Mithril Mines',
        loc: [171946, -173352, 3448],
        respawn: { locX: 115122, locY: -178176, locZ: -880 }
    }
];
otherDungeonRoutes.forEach(({ name, loc, respawn }) => {
    assert.deepStrictEqual(
        TownRespawn.getRespawnCoords(...loc),
        respawn,
        `${name} should keep its native starter-village restart route`
    );
});

assert.deepStrictEqual(
    TownRespawn.getRespawnCoords(-82000, 151000),
    { locX: -80702, locY: 149776, locZ: -3040 },
    'a player who dies near Gludin should respawn beside the Gludin gatekeeper'
);

assert.deepStrictEqual(
    TownRespawn.getChaoticRespawnCoords(76000, 144000, () => 0),
    { locX: 74450, locY: 144238, locZ: -3730 },
    'a PK who dies near Giran must use the first sourced chaotic restart point, not the town gatekeeper'
);

assert.deepStrictEqual(
    TownRespawn.getChaoticRespawnCoords(49315, 248452, -5960, () => 0),
    { locX: -79411, locY: 240677, locZ: -3450 },
    'a PK who dies inside Elven Ruins should use a Talking Island chaotic restart point'
);

assert.deepStrictEqual(
    TownRespawn.getChaoticRespawnCoords(-12000, 122000, () => 0.99),
    { locX: -19040, locY: 121632, locZ: -3200 },
    'a PK who dies in the Gludio region must remain within Gludio chaotic restart points'
);

assert.deepStrictEqual(
    TownRespawn.getRespawnCoords(166612, 20436),
    { locX: 146787, locY: 25807, locZ: -2008 },
    'Cemetery belongs to the Aden restart region, not Oren'
);

assert.deepStrictEqual(
    TownRespawn.getRespawnCoords(146828, -12859),
    { locX: 146787, locY: 25807, locZ: -2008 },
    'Blazing Swamp belongs to the Aden restart region, not Oren'
);

assert.strictEqual(
    BotAI.getClosestTown(76000, 144000).name,
    'Giran',
    'bots should use the same nearest-town source as player respawns'
);

assert.strictEqual(
    BotAI.getClosestTown(49315, 248452, -5960).name,
    'Talking Island',
    'bots should use the same Z-aware Elven Ruins routing as players'
);

// Floran's map cell (20_23) restarts a character without karma at Dion, as
// in C4; the town centre (shops, nearest town) and the PK points stay in Floran.
for (const [label, locX, locY, locZ] of [
    ['Floran village', 17144, 170156, -3504],
    ['Floran farmland', 26810, 172787, -3376]
]) {
    assert.deepStrictEqual(TownRespawn.getRespawnCoords(locX, locY, locZ),
        { locX: 15681, locY: 142885, locZ: -2704 },
        `a death without karma in ${label} should restart beside the Dion gatekeeper`);
    const chaotic = TownRespawn.getChaoticRespawnCoords(locX, locY, locZ, () => 0);
    assert.deepStrictEqual(chaotic, { locX: 17555, locY: 170393, locZ: -3451 },
        `a death with karma in ${label} should keep the Floran PK point`);
}
assert.strictEqual(TownRespawn.getClosestTown(17144, 170156, -3504).name, 'Floran Village',
    'Floran stays the nearest town for its village');
assert.deepStrictEqual(
    [TownRespawn.towns.floran_village.locX, TownRespawn.towns.floran_village.locY],
    [17144, 170156],
    'the Floran town centre stays in the village'
);

// C4 town peace zones are the town outlines: a town square is peace, the
// hunting fields around a town are not, and Floran Village is no peace zone.
for (const [key, town] of Object.entries(TownRespawn.towns)) {
    assert.strictEqual(utils.isInPeaceZone(town.locX, town.locY), key !== 'floran_village',
        `${town.name} square ${key === 'floran_village' ? 'stays open to PvP' : 'is a peace zone'}`);
    assert.strictEqual(utils.isInPeaceZone(town.locX, town.locY, town.locZ), key !== 'floran_village',
        `${town.name} 3D square coordinate obeys C4 vertical bounds`);
}
// Vertical Z-bound negative control: far beneath Giran is not inside Giran's peace zone.
assert.strictEqual(utils.isInPeaceZone(83396, 147904, -9000), false,
    'coordinates far below a town Z range must not be treated as a peace zone');
// Optional Z parsing: blank/boolean/non-finite inputs behave as omitted (2D), while finite 0 is enforced.
for (const omittedZ of [undefined, null, Number.NaN, '', '   ', false, true]) {
    assert.strictEqual(utils.isInPeaceZone(83396, 147904, omittedZ), true,
        `Giran peace query with omitted Z (${String(omittedZ)}) must fall back to 2D`);
    assert.strictEqual(utils.isInTownZone(83396, 147904, omittedZ), true,
        `Giran town query with omitted Z (${String(omittedZ)}) must fall back to 2D`);
    assert.strictEqual(utils.isInPeaceZone(-79652, 86528, omittedZ), false,
        `underground vestibule must not match omitted Z (${String(omittedZ)})`);
}
assert.strictEqual(utils.isInPeaceZone(83396, 147904, 0), false,
    'finite Z=0 above Giran maxZ (-1598) must be rejected');
assert.strictEqual(utils.isInTownZone(83396, 147904, 0), false,
    'finite Z=0 above Giran maxZ (-1598) must be rejected by isInTownZone');
assert.strictEqual(utils.isInPeaceZone(-44836, -112524, 0), true,
    'positive control: finite Z=0 inside Orc Village [-397, 603] must match');
assert.strictEqual(utils.isInPeaceZone(-79652, 86528, 0), false,
    'finite Z=0 above underground vestibule must not match');
// Non-town C4 peace zones (starting temples, Ivory Tower, Hardin's Academy, harbors, Monster Derby Track):
// protected from PvP (isInPeaceZone) without becoming open-shop towns (isInTownZone === false).
for (const [label, x, y, z] of [
    ['Human Mage starting temple', -90806, 248152, -3500],
    ['Human Fighter starting temple', -71738, 257933, -3000],
    ['Ivory Tower', 85326, 16188, -3672],
    ['Hardin Private Academy', 105718, 113600, -3200],
    ['Monster Derby Track', 13060, 182121, -3560],
    ['Gludin Harbor', -91887, 149883, -3620],
    ['Giran Harbor', 49740, 186616, -3480],
    ['Seven Signs underground vestibule (3D)', -79652, 86528, -5100]
]) {
    assert.strictEqual(utils.isInPeaceZone(x, y, z), true, `${label} must be a C4 peace zone`);
    assert.strictEqual(utils.isInTownZone(x, y, z), false, `${label} must not be classified as a shop town`);
}
// Underground Seven Signs vestibule must not leak upward to surface coordinates.
assert.strictEqual(utils.isInPeaceZone(-79652, 86528, -3200), false,
    'surface coordinates above an underground Seven Signs vestibule must remain combat-eligible');
assert.strictEqual(utils.isInPeaceZone(-79652, 86528), false,
    '2D peace queries without Z must not trigger strictly underground vestibules');
// Refined Rune Castle Town polygon has >4 vertices and covers upper Rune Temple.
const zoneData = require('../data/World/c4_town_zones.json');
const runeTown = zoneData.towns.find((t) => t.townId === 14);
assert.ok(runeTown.outline.length > 4, 'Rune Castle Town must use a refined multi-vertex C4 polygon');
assert.ok(zoneData.towns.every((t) => Number.isFinite(t.minZ) && Number.isFinite(t.maxZ) && t.minZ < t.maxZ),
    'all 16 towns must specify valid C4 minZ/maxZ bounds');
assert.strictEqual(utils.isInPeaceZone(38096, -46976, 899), true, 'Upper Rune Temple must be inside Rune peace zone');
for (const [label, locX, locY] of [['Pobby fields 5.6k east of Oren', 87696, 56090],
    ['Ghost of Rebellion Soldier fields 7k from Rune', 50323, -44993], ['Elder Keltir fields beside Talking Island', -81832, 247712]]) {
    assert.strictEqual(utils.isInPeaceZone(locX, locY), false, `${label} is a hunting ground, not a peace zone`);
}
for (const [group, points] of Object.entries(TownRespawn.CHAOTIC_RESPAWNS)) {
    for (const [locX, locY] of points) {
        assert.strictEqual(utils.isInPeaceZone(locX, locY), false, `the ${group} red-name restart ${locX},${locY} lies outside the town`);
    }
}

console.log('Town respawn regression checks passed');
