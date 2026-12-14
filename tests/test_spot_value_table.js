const assert = require('assert');
const { useRate } = require('./helpers/progressionRate');
const fs = require('fs');
const path = require('path');

require('../src/Global');
const DataCache = invoke('GameServer/DataCache');
DataCache.init();
const Table = invoke('GameServer/Bot/AI/SpotValueTable');

const near = (actual, expected, message) => assert(Math.abs(actual - expected) < 1e-6 * Math.max(1, Math.abs(expected)),
    `${message}: ${actual} != ${expected}`);
// ---------------------------------------------------------------- lookups on a hand-made table
// Spot S (level 18, the spot allows 250 kills per hour) and T (allows 48): dps rows with and without
// shots measured at gap 6, a spoiler row, and the dps curve of the spots' band.
Table.useFile(path.join(__dirname, 'fixtures', 'spot_table.json'));
useRate('x1');

const ref = Table.value('S', 'dps', 24, true);
near(ref.kills, 200, 'at the reference level the row\'s kills');
// ARCH-NOTE: the shipped reader already applies the C4 gap-six XP/SP penalty;
// this older fixture expected unpenalized rewards. Preserve that gameplay rule.
near(ref.exp, 20000 * (5 / 6), 'exp per hour = kills x exp per kill x gap-six penalty');
near(ref.sp, 1000 * (5 / 6), 'SP per hour follows the same C4 penalty');
assert.strictEqual(ref.rewardSource, 'unavailable', 'a combat-only fixture must not invent native reward facts');
near(ref.adena, 0, 'no fabricated adena without an NPC catalog');
near(ref.loot, 0, 'no fabricated loot without an NPC catalog');
near(ref.shots, 800, 'shots per hour');
near(ref.deaths, 0.2, 'deaths per hour = kills x deaths per kill');
near(ref.busyShare, 0.5, 'combat and recovery share of the hour');
assert.strictEqual(ref.stacks, null, 'an old table does not invent zero bag growth');
near(Table.value('S', 'dps', 18).kills, 100, 'at the spot\'s level the curve halves the kills');
near(Table.value('S', 'dps', 18).deaths, 100 * (0.001 + 0.01), 'deaths per kill add the curve\'s difference');
near(Table.value('S', 'dps', 19).kills, 200 * 0.625, 'between measured gaps the curve is linear');
near(Table.value('S', 'dps', 27).adena, 0, 'an old reward curve cannot stand in for actual NPCs');
// Spots down to the first deep-blue level only (9 levels below the bot;
// past it the C4 drop is 30% and less).
assert(Table.value('S', 'dps', 27), 'nine levels above the spot: read');
assert.strictEqual(Table.value('S', 'dps', 28), null, 'ten levels above: not read');
near(Table.value('T', 'dps', 24).kills, 48, 'kills never exceed what the spot\'s monster count allows');
assert.strictEqual(Table.value('S', 'dps', 15), null, 'below the lowest level that finds a safe target: no solo hunt');
assert.strictEqual(Table.value('S', 'dps', 24, false), null, 'no row: no value');
assert.strictEqual(Table.value('X', 'dps', 24), null, 'unknown spot');
assert.strictEqual(Table.value('S', 'healer', 24), null, 'unknown role');
near(Table.value('S', 'spoiler', 18).kills, 150, 'a role without a measured curve keeps its row at every level');
assert.strictEqual(Table.referenceLevel('S', 'spoiler'), 24, 'the level the row was measured at');
// The kill rate alone (FirstPrice's hunt) is value()'s, null where value() is.
for (const [spot, role, level, shots] of [['S', 'dps', 24, true], ['S', 'dps', 18], ['S', 'dps', 19], ['S', 'dps', 28],
    ['T', 'dps', 24], ['S', 'dps', 15], ['S', 'dps', 24, false], ['X', 'dps', 24], ['S', 'healer', 24], ['S', 'spoiler', 18]]) {
    assert.strictEqual(Table.kills(spot, role, level, shots), Table.value(spot, role, level, shots)?.kills ?? null, `${spot} ${role} ${level}`);
}
assert.strictEqual(Table.spotLevel('T'), 18);

// Combat rates remain independent of native reward availability.
useRate('x10');
const x10 = Table.value('S', 'dps', 24, true);
near(x10.kills, ref.kills, 'the rate does not change the fights');
near(x10.exp, ref.exp * 10, 'exp x rate');
near(x10.sp, ref.sp * 10, 'SP x rate');
assert.strictEqual(x10.rewardSource, 'unavailable');
useRate('x50');
near(Table.value('S', 'dps', 24, true).loot, ref.loot * 50 * 0.6, 'and at x50');
near(Table.value('T', 'dps', 24, true).loot, 0, 'rates cannot create missing native loot facts');
useRate('x1');

// New tables report distinct bag slots per hour, with the drop response and
// without multiplying distinct kinds by the drop amount rate.
const scratch = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'spot-stacks-'));
try {
    const fixture = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures', 'spot_table.json'), 'utf8'));
    fixture.rowFields.push('stacks');
    for (const rows of fixture.rows) for (const row of rows) if (row) row.push(.02);
    const file = path.join(scratch, 'table.json');
    fs.writeFileSync(file, JSON.stringify(fixture));
    Table.useFile(file);
    near(Table.value('S', 'dps', 24).stacks, 4, '200 kills x .02 new slots per kill');
    useRate('x10');
    near(Table.value('S', 'dps', 24).stacks, 4 * .8, 'distinct slots use the drop response, not the drop amount');
    useRate('x50');
    near(Table.value('S', 'dps', 24).stacks, 4 * .6, 'the high-rate response also preserves distinct kinds');
    fixture.rows[0][0][fixture.rowFields.indexOf('stacks')] = null;
    fs.writeFileSync(file, JSON.stringify(fixture));
    Table.useFile(file);
    assert.strictEqual(Table.value('S', 'dps', 24).stacks, null, 'an absent regenerated measurement remains unknown');
} finally {
    useRate('x1');
    Table.useFile();
    fs.rmSync(scratch, { recursive: true, force: true });
}

// A per-mob table: a row's kills reach its own cap (the spawns
// its bot may fight), are priced by the species it killed, and take their
// exp gap from those species' levels, not the spot's other mobs.
const mixScratch = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'spot-mix-'));
try {
    const Rewards = require('../src/GameServer/Bot/Economy/SpotRewardExpectation');
    const Index = require('../src/GameServer/Item/ItemTemplateIndex');
    const gapFactor = require('../src/GameServer/Progression/MobExperience').gapFactor;
    const fixture = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures', 'spot_table.json'), 'utf8'));
    // Spot -10_12 of the reward catalog holds NPCs 34, 38 and 380.
    fixture.spots[0][0] = '-10_12';
    fixture.rowFields.push('pull', 'cap', 'mix');
    for (const rows of fixture.rows) for (const row of rows) if (row) row.push(1, 120, [380, 1]);
    const file = path.join(mixScratch, 'table.json');
    fs.writeFileSync(file, JSON.stringify(fixture));
    Table.useFile(file);
    const mixed = Table.value('-10_12', 'dps', 24, true);
    near(mixed.kills, 120, 'the row\'s own cap holds the kills');
    const level = Number(Index.find(DataCache.npcs, 380).template.level);
    near(mixed.exp, 120 * 100 * gapFactor(24 - level), 'the exp gap is the killed species\' level');
    const only = Rewards.value({ id: '-10_12', npcEntries: [{ selfId: 380, count: 1 }], rewards: { adenaMin: 34, adenaMax: 119 } }, 24);
    near(mixed.adena, 120 * only.adena, 'the kills pay as the killed species does');
    const all = Rewards.value({ id: '-10_12', npcEntries: [{ selfId: 34, count: 10 }, { selfId: 38, count: 9 }, { selfId: 380, count: 6 }],
        rewards: { adenaMin: 34, adenaMax: 119 } }, 24);
    assert(Math.abs(only.adena - all.adena) > 0.1, 'the fixture tells the mix from the spawns');
    // The kill cache is keyed by the spot and the row's mix, not the row: a
    // row of the same spot with another mix pays as its own species.
    for (const rows of fixture.rows) for (const row of rows) if (row) row[row.length - 1] = [34, 1];
    fs.writeFileSync(file, JSON.stringify(fixture));
    Table.useFile(file);
    const other = Rewards.value({ id: '-10_12', npcEntries: [{ selfId: 34, count: 1 }], rewards: { adenaMin: 34, adenaMax: 119 } }, 24);
    near(Table.value('-10_12', 'dps', 24, true).adena, 120 * other.adena, 'another mix of the spot pays as its species');
} finally {
    Table.useFile();
    fs.rmSync(mixScratch, { recursive: true, force: true });
}

// The gate per gap (T106): a row read below its reference keeps only the
// species and the cap of the spawns that bot may fight; none closes the row.
// Gaps 0-4: only NPC 380, cap 50; from 6: 380 and 34, cap 120; below 0: none.
const gateScratch = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'spot-gate-'));
try {
    const Rewards = require('../src/GameServer/Bot/Economy/SpotRewardExpectation');
    const fixture = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures', 'spot_table.json'), 'utf8'));
    fixture.spots[0][0] = '-10_12';
    fixture.rowFields.push('pull', 'cap', 'mix', 'gate');
    const gate = fixture.gaps.map(gap => gap < 0 ? 0 : gap < 6 ? 50 * 256 + 1 : 120 * 256 + 3);
    for (const rows of fixture.rows) for (const row of rows) if (row) row.push(1, 120, [380, .5, 34, .5], gate);
    const file = path.join(gateScratch, 'table.json');
    fs.writeFileSync(file, JSON.stringify(fixture));
    Table.useFile(file);
    const rewards = { adenaMin: 34, adenaMax: 119 };
    const at24 = Table.value('-10_12', 'dps', 24, true), at20 = Table.value('-10_12', 'dps', 20, true);
    near(at24.kills, 120, 'at the reference the row\'s cap');
    near(at24.adena, 120 * Rewards.value({ id: '-10_12', npcEntries: [{ selfId: 380, count: 500 }, { selfId: 34, count: 500 }], rewards }, 24).adena,
        'both species pay at the reference');
    near(at20.kills, 50, 'two levels lower the cap of the spawns that bot may fight');
    near(at20.adena, 50 * Rewards.value({ id: '-10_12', npcEntries: [{ selfId: 380, count: 500 }], rewards }, 20).adena,
        'only the species that bot may fight pay');
    assert.strictEqual(Table.value('-10_12', 'dps', 16, true), null, 'a gap where the bot may fight none: no row');
} finally {
    Table.useFile();
    fs.rmSync(gateScratch, { recursive: true, force: true });
}

// The walk of the gap adds to the time of a kill (T106): the row measured the
// walk to its reference's spawns (cap 600: 6 s a mob), the bot two levels
// lower walks to fewer (cap 300: 12 s a mob). The level curve (0.75 of the
// reference's kills at gap 2) moves the rest of a kill's time; the walk is
// the gap's own.
const walkScratch = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'spot-walk-'));
try {
    const fixture = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures', 'spot_table.json'), 'utf8'));
    fixture.spots[0][0] = '-10_12';
    fixture.rowFields.push('pull', 'cap', 'mix', 'gate');
    const write = (name, gate) => {
        const copy = structuredClone(fixture);
        for (const rows of copy.rows) for (const row of rows) if (row) row.push(1, 600, [380, 1], gate);
        const file = path.join(walkScratch, name);
        fs.writeFileSync(file, JSON.stringify(copy));
        return file;
    };
    const besidesWalk = (3600 / 200 - 6) / 0.75;
    Table.useFile(write('same.json', fixture.gaps.map(gap => gap < 0 ? 0 : 600 * 256 + 1)));
    near(Table.value('-10_12', 'dps', 20, true).kills, 3600 / (besidesWalk + 6), 'the same walk: the curve moves the rest of the time');
    Table.useFile(write('walk.json', fixture.gaps.map(gap => gap < 0 ? 0 : gap < 6 ? 300 * 256 + 1 : 600 * 256 + 1)));
    near(Table.value('-10_12', 'dps', 24, true).kills, 200, 'at the reference the measured kills');
    near(Table.value('-10_12', 'dps', 20, true).kills, 3600 / (besidesWalk + 12), 'the longer walk of the gap');
    // The spawns' respawns cap the read (E69 at the read, T106 audit): the
    // row's species gives back 100 mobs an hour, another species 500 more.
    Table.useSpots([{ id: '-10_12', npcEntries: [{ selfId: 380, count: 1, production: 100 }, { selfId: 999, count: 5, production: 500 }] }]);
    near(Table.value('-10_12', 'dps', 24, true).kills, 100, 'no more kills than the species it fights gives back');
    Table.useSpots([]);
} finally {
    Table.useSpots([]);
    Table.useFile();
    fs.rmSync(walkScratch, { recursive: true, force: true });
}

// One time budget per kill: the row's 18 s a kill (kph 200) is 10 s of fight,
// 6 s of rest and 2 s no step counts. Two levels lower the level curve gives
// 0.75 of the kills (24 s a kill) and the fight curve 1.2 of the fight (12 s):
// the rest is what the kill's time leaves (10 s), not the rest curve's 3.0
// (18 s, a kill of 32 s in an hour of 24 s kills). A fight longer than the
// kill's time lengthens the kill: 25 s of fight, no rest, 27 s a kill.
const budgetScratch = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'spot-budget-'));
try {
    const fixture = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures', 'spot_table.json'), 'utf8'));
    fixture.rowFields.push('fight', 'rest', 'taken', 'hpLost', 'mpLost');
    for (const rows of fixture.rows) for (const row of rows) if (row) row.push(10, 6, 0, 0, 0);
    fixture.curveFields.push('fight', 'rest', 'taken');
    const write = (name, fightAtGap2) => {
        const copy = structuredClone(fixture);
        copy.curves.dps['9'].fight = copy.gaps.map(gap => gap === 2 ? fightAtGap2 : 1);
        copy.curves.dps['9'].rest = copy.gaps.map(gap => gap === 2 ? 3 : 1);
        copy.curves.dps['9'].taken = copy.gaps.map(() => 1);
        const file = path.join(budgetScratch, name);
        fs.writeFileSync(file, JSON.stringify(copy));
        return file;
    };
    Table.useFile(write('budget.json', 1.2));
    const reference = Table.cycle('S', 'dps', 24, true);
    near(reference.kph, 200, 'at the reference the row\'s kills');
    near(reference.fight, 10, 'at the reference the row\'s fight');
    near(reference.rest, 6, 'at the reference the row\'s rest');
    const lower = Table.cycle('S', 'dps', 20, true);
    near(lower.kph, 150, 'the level curve\'s kills');
    near(lower.fight, 12, 'the fight curve\'s fight');
    near(lower.rest, 10, 'the rest is what the kill\'s time leaves');
    near(Table.value('S', 'dps', 20, true).busyShare, 150 * 22 / 3600, 'the hour busy: fight and rest of every kill');
    Table.useFile(write('long-fight.json', 2.5));
    const long = Table.cycle('S', 'dps', 20, true);
    near(long.fight, 25, 'the longer fight');
    near(long.rest, 0, 'no time left to rest');
    near(long.kph, 3600 / 27, 'the longer fight lengthens the kill');
    near(Table.value('S', 'dps', 20, true).kills, 3600 / 27, 'the value reads the same kills');
} finally {
    Table.useFile();
    fs.rmSync(budgetScratch, { recursive: true, force: true });
}

// The admitted part of the spawns' production (the fight's soloShareMobs: a
// group's production times its admitted share): a bot that takes 4 in 10 of
// the pulls of both species keeps 0.4 of their 200 mobs an hour.
const shareScratch = fs.mkdtempSync(path.join(require('node:os').tmpdir(), 'spot-share-'));
try {
    const fixture = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures', 'spot_table.json'), 'utf8'));
    fixture.spots[0][0] = '-10_12';
    fixture.rowFields.push('pull', 'cap', 'mix', 'gate', 'gateShare');
    for (const rows of fixture.rows) for (const row of rows) if (row) row.push(1, 3600, [380, .5, 34, .5],
        fixture.gaps.map(() => 3600 * 256 + 3), fixture.gaps.map(() => 0.4));
    const file = path.join(shareScratch, 'table.json');
    fs.writeFileSync(file, JSON.stringify(fixture));
    Table.useFile(file);
    Table.useSpots([{ id: '-10_12', npcEntries: [{ selfId: 380, count: 1, production: 100 }, { selfId: 34, count: 1, production: 100 }] }]);
    near(Table.production('-10_12', 'dps', 24, true), 80, 'the admitted part of the production');
    near(Table.value('-10_12', 'dps', 24, true).kills, 80, 'the kills at most that part');
} finally {
    Table.useSpots([]);
    Table.useFile();
    fs.rmSync(shareScratch, { recursive: true, force: true });
}

// A spotId saved before the cut (a cell piece a spot took in, SpotIndex)
// reads the spot that holds its field now.
Table.useFile(path.join(__dirname, 'fixtures', 'spot_table.json'));
Table.useSpots([{ id: 'S', joins: [{ id: 'S_piece', cell: 'S_piece' }] }, { id: 'T' }]);
try {
    assert.deepStrictEqual(Table.value('S_piece', 'dps', 24, true), Table.value('S', 'dps', 24, true), 'a piece\'s id reads its spot\'s row');
    near(Table.production('S_piece', 'dps', 24, true) ?? 0, Table.production('S', 'dps', 24, true) ?? 0, 'and its production');
    assert.strictEqual(Table.spotLevel('S_piece'), 18, 'and its level');
    assert.strictEqual(Table.referenceLevel('S_piece', 'dps'), 24, 'and its reference level');
    assert.strictEqual(Table.value('X_piece', 'dps', 24, true), null, 'an id no spot holds: no row');
} finally {
    Table.useSpots([]);
    Table.useFile();
}

// The server's catalogue against the table's: one line per catalogue, the
// hunting spots without a row set and the geodata of each side.
{
    const lines = [];
    const saved = { warn: utils.infoWarn, success: utils.infoSuccess };
    utils.infoWarn = (prefix, ...params) => lines.push([prefix, ...params]);
    utils.infoSuccess = (prefix, ...params) => lines.push([prefix, ...params]);
    try {
        Table.useFile(path.join(__dirname, 'fixtures', 'spot_table.json'));
        Table.useSpots([{ id: 'S' }, { id: 'Q' }, { id: 'R', raidBoss: true }]);
        Table.value('S', 'dps', 24, true);
        Table.value('S', 'dps', 20, true);
        Table.production('Q', 'dps', 24, true);
        const ours = lines.filter(([prefix]) => prefix === 'SpotTable');
        assert.strictEqual(ours.length, 1, 'one line per catalogue, not per lookup');
        assert.deepStrictEqual(ours[0].slice(2, 5), [1, 2, null], 'one of two hunting spots missing; the table names no geodata');
        assert.strictEqual(ours[0][5], Table.geodataProfile(), 'the server\'s geodata');
        Table.useSpots([{ id: 'S' }]);
        Table.value('S', 'dps', 24, true);
        assert.deepStrictEqual(lines.filter(([prefix]) => prefix === 'SpotTable').length, 2, 'a new catalogue: a new line');
    } finally {
        utils.infoWarn = saved.warn;
        utils.infoSuccess = saved.success;
        Table.useSpots([]);
        Table.useFile();
    }
}

// ---------------------------------------------------------------- the live native Rust spot evaluator
Table.useFile();
const nativeRoles = Table.roles();
const nativeSpotIds = Table.spotIds();
assert(nativeRoles.length >= 30, `native evaluator exposes every class line (${nativeRoles.length})`);
assert(nativeSpotIds.length > 1500, `native evaluator loads the full spot composition catalog (${nativeSpotIds.length})`);
// The kit's bag hours read every row's new slots and drop load an hour: the
// live evaluator gives a finite stacks >= 0 and a finite load >= 0 across
// representative spots, roles and shot modes.
{
    const bad = [];
    const sampleSpots = nativeSpotIds.filter((_, i) => i % 50 === 0);
    const sampleRoles = ['2', '8', '12', '14', '16', '24', '52', '55'];
    for (const spotId of sampleSpots) {
        const spotLevel = Table.spotLevel(spotId);
        if (!spotLevel) continue;
        const level = Math.min(78, Math.max(1, Math.ceil(spotLevel + 4)));
        for (const role of sampleRoles) {
            for (const shots of [false, true, 2]) {
                const value = Table.value(spotId, role, level, shots);
                if (!value) continue;
                const finite = number => Number.isFinite(number) && number >= 0;
                if (!(value.stacks === null || finite(value.stacks)) || !finite(value.load)) {
                    bad.push(`${spotId} ${role} ${level} ${shots}`);
                }
            }
        }
    }
    assert.deepStrictEqual(bad.slice(0, 10), [], `every live row reads a bag forecast (${bad.length} do not)`);
}

// A few spots of the live native evaluator (rate x1). Bearded Keltir fields (level 2): every role hunts it;
// a dps kills more with shots, more at a higher level, and never more than the spot allows.
Table.useFile();
const keltirNpc = DataCache.npcs.find(npc => npc.template?.name === 'Bearded Keltir' && Number(npc.template?.level) === 1);
assert(keltirNpc);
Table.useSpots([{ id: '-15_42', npcEntries: [{ selfId: keltirNpc.selfId, count: 1 }] }]);
const keltir = Table.value('-15_42', 'dps', 5, true);
const keltirCap = Table.cycle('-15_42', 'dps', 5, true)?.cap;
assert(keltir && keltir.kills > 100 && keltir.kills <= keltirCap && keltir.exp > 0 && keltir.adena > 0, 'a low field gives a dps kills, exp and adena');
assert(Table.value('-15_42', 'dps', 5, false).kills <= keltir.kills, 'shots do not slow a dps');
assert(Table.value('-15_42', 'dps', 12, true).kills >= keltir.kills, 'a higher dps kills at least as fast');
assert(nativeRoles.every((role) => Table.value('-15_42', role, 8, true)), 'every role hunts the newbie field');
// Spot 11_6 (level 43 since T123's level mix): reference level is spotLevel + 6; far below
// the spot there is no solo hunt.
assert.strictEqual(Table.referenceLevel('11_6', 'dps'), Table.spotLevel('11_6') + 6);
assert(Table.value('11_6', 'dps', 50).exp > Table.value('-15_42', 'dps', 8).exp * 5, 'higher spots give much more exp');
assert.strictEqual(Table.value('11_6', 'dps', 30), null, 'no solo hunt far below the spot\'s level');
// Seven Signs catacombs are not solo hunting grounds in the author's rules.
assert(nativeRoles.every((role) => Table.value('8_23:catacomb_of_the_heretics', role, 50) === null), 'catacombs: no solo row');
useRate('x10');
const keltirX10 = Table.value('-15_42', 'dps', 5, true);
near(keltirX10.exp, keltir.exp * 10, 'the live native evaluator scales exp with the rate');
useRate('x1');
// Spot -18_35 (level 13): at gap 8 the gate opens to every spawn and the walk
// to the next mob falls to nothing (cap 3600000); the bot still kills, at
// most what the spawns give back (T106 review: the old walk swap went
// negative there and dropped the spot).
{
    const offline = require('../data/Bots/spot-reward-npcs.json');
    const [, entries] = offline.rows.find(row => row[0] === '-18_35');
    Table.useSpots([{ id: '-18_35', npcEntries: entries.map(([selfId, count]) => ({ selfId, count, production: count * 6 })) }]);
    try {
        for (const line of ['9', '24', '37']) for (const level of [21, 22]) {
            const row = Table.value('-18_35', line, level, true), production = Table.production('-18_35', line, level, true);
            assert(row && row.kills > 0 && Number.isFinite(row.kills), `line ${line} at ${level} hunts -18_35`);
            assert(row.kills <= production + 1e-9, `line ${line} at ${level}: at most the production`);
        }
    } finally { Table.useSpots([]); }
}


// The value memo drops its oldest row at the cap, in insertion order, and a clear restarts the order at the
// first slot. Unknown spot names give one distinct string key each; every call stays a plain memo row.
{
    const Config = require('../src/GameServer/Bot/Population/PopulationConfig');
    const developer = Config.developerDiagnostics;
    const CAP = 32768;
    const started = Date.now();
    Config.developerDiagnostics = true;
    try {
        Table.useFile(path.join(__dirname, 'fixtures', 'spot_table.json'));
        const ask = (name) => {
            const before = Table.cacheStats();
            Table.value(name, 'dps', 24);
            const after = Table.cacheStats();
            return { hit: after.memoHits - before.memoHits === 1, miss: after.memoMisses - before.memoMisses === 1,
                evicted: after.memoEvictions - before.memoEvictions };
        };
        const fill = (prefix, count) => { for (let at = 0; at < count; at++) Table.value(`${prefix}${at}`, 'dps', 24); };
        const evictions = () => Table.cacheStats().memoEvictions;
        const base = evictions();
        fill('wrap', CAP + 1);
        assert.strictEqual(Table.cacheStats().memo, CAP, 'the memo holds the cap');
        assert.strictEqual(evictions() - base, 1, 'one key over the cap drops one row');
        assert(ask('wrap1').hit, 'the second key is still present');
        assert(ask(`wrap${CAP}`).hit, 'the newest key is present');
        // Three more keys drop the next three oldest, in insertion order.
        fill('late', 3);
        assert.strictEqual(evictions() - base, 4);
        assert(ask('wrap4').hit && ask('wrap5').hit, 'wrap4 is the oldest row left');
        for (const name of ['wrap0', 'wrap1', 'wrap2', 'wrap3']) assert(ask(name).miss, `${name} was dropped in order`);
        // A clear restarts the ring at the first slot: the first key after it is the first one dropped.
        Table.useFile(path.join(__dirname, 'fixtures', 'spot_table.json'));
        assert.strictEqual(Table.cacheStats().memo, 0);
        const cleared = evictions();
        fill('again', CAP + 1);
        assert.strictEqual(evictions() - cleared, 1);
        assert(ask('again1').hit, 'after a clear the second key is present');
        assert(ask('again0').miss, 'after a clear the first key is the one dropped');
        assert.strictEqual(Table.cacheStats().memo, CAP);
        // A row that outlives a wrap still reads its own numbers: real rows first, then the ring wraps
        // over the older half of them; the newer half is asked newest first, so no ask drops one unread.
        Table.useFile(path.join(__dirname, 'fixtures', 'spot_table.json'));
        const real = [];
        for (const spot of ['S', 'T']) for (let level = 16; level <= 80; level++) for (const shots of [true, false]) real.push([spot, 'dps', level, shots]);
        const rows = real.map((args) => Table.value(...args));
        fill('pad', CAP - real.length / 2);
        const hits = Table.cacheStats().memoHits;
        for (let at = real.length - 1; at >= 0; at--) assert.deepStrictEqual(Table.value(...real[at]), rows[at], `${real[at]} after the wrap`);
        assert.strictEqual(Table.cacheStats().memoHits - hits, real.length / 2, 'the newer half was read from the memo');
    } finally { Config.developerDiagnostics = developer; Table.useFile(); }
    console.log(`Spot value memo ring order and clear passed in ${Date.now() - started} ms`);
}
{
    // The uncached id view (a bot's own price beliefs) ranks exactly as the shared shortlist rows
    // of the committed table (the fixture has no rewards, so no income).
    Table.useFile();
    {
        for (const [role, level, costs, shots] of [['dps', 24, { shots: 0, potions: 0 }, true],
            ['dps', 30, { shots: 5, potions: 40 }, false], ['spoiler', 20, { shots: 2, potions: 10 }, true]]) {
            const ids = Table.rankedSpotIds(role, level, costs, -15, shots, { spoilSkillLevel: 1 });
            assert.deepStrictEqual(ids, Table.rankedIncome(role, level, costs, -15, shots, { spoilSkillLevel: 1 }).map(row => row.spotId),
                `${role} ${level}: the id view keeps the shortlist order`);
        }
        assert(Table.rankedSpotIds('dps', 24, { shots: 0, potions: 0 }, -15).length > 0, 'the committed table ranks a spot');
    }
}
{
    // Two spots of equal income (the same monsters, the same measured row, no level curve): the list
    // puts the spot whose level is closest to the bot's first, whatever their ids.
    const os = require('os');
    const fixture = { header: { schema: 1, inputs: { bandLevels: 2, maxLevel: 78 } }, roles: ['dps'], shots: [1, 0],
        gaps: [-4, -2, 0, 2, 4, 6, 8], rowFields: ['minGap', 'refGap', 'kph', 'busy', 'deaths', 'exp', 'sp', 'adena', 'loot', 'shots', 'potions'],
        curveFields: ['kph', 'busy', 'deaths', 'exp', 'adena'],
        spots: [['a_far', 20, 30, 250, 1, 1, 1], ['b_near', 24, 30, 250, 1, 1, 1]],
        rows: [[[-4, 0, 100, 9, 0, 100, 5, 30, 20, 0, 0], null], [[-4, 0, 100, 9, 0, 100, 5, 30, 20, 0, 0], null]], curves: {} };
    const file = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'spot-table-')), 'tie.json');
    fs.writeFileSync(file, JSON.stringify(fixture));
    const npcEntries = [{ selfId: 776, count: 17 }, { selfId: 418, count: 6 }];
    Table.useFile(file);
    Table.useSpots([{ id: 'a_far', npcEntries, rewards: { adenaMin: 40, adenaMax: 140 } },
        { id: 'b_near', npcEntries, rewards: { adenaMin: 40, adenaMax: 140 } }]);
    try {
        const ranked = Table.rankedIncome('dps', 23, { shots: 0, potions: 0 });
        assert.strictEqual(ranked.length, 2, 'both spots earn');
        assert.strictEqual(ranked[0].income, ranked[1].income, 'the two spots earn the same');
        assert.deepStrictEqual(ranked.map(row => row.spotId), ['b_near', 'a_far'], 'an income tie goes to the level-23 bot\'s closest spot');
        assert.deepStrictEqual(Table.rankedSpotIds('dps', 23, { shots: 0, potions: 0 }), ['b_near', 'a_far'], 'the id view keeps that order');
        assert.deepStrictEqual(Table.rankedSpotIds('dps', 20, { shots: 0, potions: 0 }), ['a_far', 'b_near'], 'a level-20 bot gets the other one first');
        // The spot search (minGap -7) and the income route (-15) share one basis per role and level.
        const free = { shots: 0, potions: 0 }, bases = Table.cacheStats().bases;
        Table.rankedSpotIds('dps', 23, free, -15);
        assert.strictEqual(Table.cacheStats().bases, bases, 'the wider band reads the basis the narrower one built');
        const wide = Table.rankedSpotIds('dps', 28, free, -15), narrow = Table.rankedSpotIds('dps', 28, free, -7);
        assert(wide.includes('a_far') && !narrow.includes('a_far'), 'a level-8-lower spot is in the wide band only');
        assert.deepStrictEqual(narrow, wide.filter(id => id !== 'a_far'), 'the narrow band keeps the wide order');
    } finally { Table.useSpots([]); Table.useFile(); fs.rmSync(path.dirname(file), { recursive: true, force: true }); }
}
{
    // Ranking by what a spot gives with the bots it holds (T123): a spot one
    // bot farms at 150 kills an hour from spawns giving back 150 ranks below
    // one of 100 kills an hour whose spawns give back 2000, though one bot alone
    // earns more on the first; the rows keep the one bot's income.
    const os = require('os');
    const fixture = { header: { schema: 1, inputs: { bandLevels: 2, maxLevel: 78 } }, roles: ['dps'], shots: [1, 0],
        gaps: [-4, -2, 0, 2, 4, 6, 8], rowFields: ['minGap', 'refGap', 'kph', 'busy', 'deaths', 'exp', 'sp', 'adena', 'loot', 'shots', 'potions'],
        curveFields: ['kph', 'busy', 'deaths', 'exp', 'adena'],
        spots: [['a_small', 24, 30, 2500, 1, 1, 1], ['b_big', 24, 30, 2500, 1, 1, 1]],
        rows: [[[-4, 0, 200, 9, 0, 100, 5, 30, 20, 0, 0], null], [[-4, 0, 100, 9, 0, 100, 5, 30, 20, 0, 0], null]], curves: {} };
    const file = path.join(fs.mkdtempSync(path.join(os.tmpdir(), 'spot-table-')), 'held.json');
    fs.writeFileSync(file, JSON.stringify(fixture));
    const entries = production => [{ selfId: 776, count: 17, production: production * 0.75 }, { selfId: 418, count: 6, production: production * 0.25 }];
    Table.useFile(file);
    Table.useSpots([{ id: 'a_small', npcEntries: entries(150), rewards: { adenaMin: 40, adenaMax: 140 } },
        { id: 'b_big', npcEntries: entries(2000), rewards: { adenaMin: 40, adenaMax: 140 } }]);
    try {
        const ranked = Table.rankedIncome('dps', 24, { shots: 0, potions: 0 });
        assert.deepStrictEqual(ranked.map(row => row.spotId), ['b_big', 'a_small'], 'the spot that holds its bots ranks first');
        assert(ranked[1].income > ranked[0].income, 'one bot alone earns more on the small spot');
        near(ranked[1].kills, 150, 'the small spot\'s row: one bot\'s kills');
        // The best spot of a role and level ranks the same way (one ranking), by exp and by income.
        for (const metric of ['exp', 'income']) {
            const best = Table.best('dps', 24, true, metric);
            assert.strictEqual(best.spotId, 'b_big', `the best ${metric} spot is the one that holds its bots`);
            near(best.kills, 100, `the best ${metric} row: one bot's kills`);
        }
    } finally { Table.useSpots([]); Table.useFile(); fs.rmSync(path.dirname(file), { recursive: true, force: true }); }
}
{
    // One kills-per-hour answer: the hunt cycle's kph is value()'s
    // kills, the production cap included; its cap is the cap the kills meet.
    const offline = require('../data/Bots/spot-reward-npcs.json');
    const spotId = Table.rankedSpotIds('dps', 24, { shots: 0, potions: 0 })[0];
    const [, rows, adenaMin, adenaMax] = offline.rows.find(row => row[0] === spotId);
    Table.useSpots([{ id: spotId, npcEntries: rows.map(([selfId, count]) => ({ selfId, count, production: count * 0.5 })),
        rewards: { adenaMin, adenaMax } }]);
    try {
        const value = Table.value(spotId, 'dps', 24, true), cycle = Table.cycle(spotId, 'dps', 24, true);
        const production = Table.production(spotId, 'dps', 24, true);
        assert(value && cycle && production > 0, 'the spot has its row, its cycle and its production');
        near(value.kills, production, 'the spawns cap the kills');
        near(cycle.kph, value.kills, 'the cycle reads the same kills');
        near(cycle.cap, production, 'its cap is the production');
    } finally { Table.useSpots([]); }
}
{
    // Direct-indexed combat, gate and production edge cases, invalidation and bounded cache turnover.
    const os = require('os');
    const Rewards = require('../src/GameServer/Bot/Economy/SpotRewardExpectation');
    const edgeScratch = fs.mkdtempSync(path.join(os.tmpdir(), 'spot-direct-edge-'));
    try {
        const baseFixture = JSON.parse(fs.readFileSync(path.join(__dirname, 'fixtures', 'spot_table.json'), 'utf8'));
        // Invalid/missing/NaN inputs and unsupported shot mode on a 2-shot table return null cleanly.
        Table.useFile(path.join(__dirname, 'fixtures', 'spot_table.json'));
        for (const args of [['MISSING', 'dps', 24, true], ['S', 'missing_role', 24, true],
            ['S', 'dps', NaN, true], ['S', 'dps', 0, true], ['S', 'dps', -5, true], ['S', 'dps', 24, 2]]) {
            assert.strictEqual(Table.value(...args), null, `invalid value ${args.join(',')}`);
            assert.strictEqual(Table.kills(...args), null, `invalid kills ${args.join(',')}`);
            assert.strictEqual(Table.cycle(...args), null, `invalid cycle ${args.join(',')}`);
            assert.strictEqual(Table.production(...args), null, `invalid production ${args.join(',')}`);
        }
        assert.strictEqual(Table.referenceLevel('S', 'dps', 2), null, 'unsupported shot slot has no reference level');
        assert.strictEqual(Table.best('dps', NaN, true, 'exp'), null, 'NaN level best returns null');
        assert.strictEqual(Table.best('dps', 24, 2, 'exp'), null, 'unsupported shot mode best returns null');

        // Floating-point uniform gaps knot boundary + non-constant curve interpolation:
        // (gaps[3] - gaps[0]) / 0.7 is 2.9999999999999996 in IEEE-754 float64;
        // gateGapIndex must select knot 3 (cap 150, not knot 2 cap 50), and interp/ratioInterp
        // must evaluate both exact knots and interior linear midpoints accurately.
        const floatUniform = structuredClone(baseFixture);
        floatUniform.spots[0] = ['float_spot', 0, 30, 500, 1, 1, 1];
        floatUniform.gaps = [-1, -0.30000000000000004, 0.3999999999999999, 1.0999999999999999, 1.7999999999999998];
        floatUniform.curves = {
            dps: {
                '0': {
                    kph: [0.4, 0.6, 0.8, 1.0, 1.2],
                    busy: [1, 1, 1, 1, 1],
                    deaths: [0, 0, 0, 0, 0],
                    exp: [0.8, 0.9, 1.0, 1.1, 1.2],
                    adena: [1, 1, 1, 1, 1]
                }
            }
        };
        floatUniform.rowFields.push('pull', 'cap', 'mix', 'gate');
        const floatGate = [20 * 256 + 1, 30 * 256 + 1, 50 * 256 + 1, 150 * 256 + 1, 200 * 256 + 1];
        floatUniform.rows[0][0] = [-1, floatUniform.gaps[3], 120, 9, 0, 100, 5, 30, 20, 4, 0.1, 1, 200, [380, 1], floatGate];
        const fFloat = path.join(edgeScratch, 'float_uniform.json');
        fs.writeFileSync(fFloat, JSON.stringify(floatUniform));
        Table.useFile(fFloat);
        Table.useSpots([]);
        const atKnot3 = Table.value('float_spot', 'dps', floatUniform.gaps[3], true);
        near(atKnot3.kills, 120, 'float uniform gap knot 3 selects bucket 3 (not bucket 2 cap 50)');
        near(atKnot3.exp, 120 * 100, 'float uniform gap knot 3 exp ratio is 1');
        const mid34 = (floatUniform.gaps[3] + floatUniform.gaps[4]) / 2;
        const atMid34 = Table.value('float_spot', 'dps', mid34, true);
        const expectedMidKills = 3600 / ((3600 / 120 - 3600 / 150) * 120 / (120 * 1.1) + 3600 / 150);
        near(atMid34.kills, expectedMidKills, 'float uniform interior midpoint interpolates kph curve');
        near(atMid34.exp, expectedMidKills * 100 * (1.15 / 1.1), 'float uniform interior midpoint interpolates exp curve');

        // Extreme float gap span where gapLast - gapFirst overflows to Infinity falls back to linear scan.
        const extremeGaps = structuredClone(baseFixture);
        extremeGaps.spots[0] = ['extreme_spot', 0, 30, 500, 1, 1, 1];
        extremeGaps.gaps = [-1.5e308, 0, 1.5e308];
        extremeGaps.curves = {};
        extremeGaps.rowFields.push('pull', 'cap', 'mix', 'gate');
        extremeGaps.rows[0][0] = [-10, 0, 120, 9, 0, 100, 5, 30, 20, 4, 0.1, 1, 200, [380, 1], [30 * 256 + 1, 80 * 256 + 1, 200 * 256 + 1]];
        const fExtreme = path.join(edgeScratch, 'extreme_gaps.json');
        fs.writeFileSync(fExtreme, JSON.stringify(extremeGaps));
        Table.useFile(fExtreme);
        Table.useSpots([]);
        near(Table.kills('extreme_spot', 'dps', 1, true), 80, 'overflowing gap span falls back cleanly to linear gate scan');

        // Non-uniform gaps + gate without gateShare + duplicate/non-finite/negative production entries.
        const nonUniform = structuredClone(baseFixture);
        nonUniform.spots[0][0] = '-10_12';
        nonUniform.gaps = [-4, -1, 0, 3, 6, 10];
        nonUniform.curves = {};
        nonUniform.rowFields.push('pull', 'cap', 'mix', 'gate');
        const gate = [0, 0, 60 * 256 + 1, 90 * 256 + 1, 180 * 256 + 3, 180 * 256 + 3];
        for (const rows of nonUniform.rows) for (const row of rows) if (row) row.push(1, 180, [380, 0.5, 34, 0.5], gate);
        const f1 = path.join(edgeScratch, 'non_uniform.json');
        fs.writeFileSync(f1, JSON.stringify(nonUniform));
        Table.useFile(f1);

        const spotRewards = { adenaMin: 34, adenaMax: 119 };
        const spotObj = {
            id: '-10_12',
            rewards: spotRewards,
            npcEntries: [
                { selfId: 380, count: 1, production: 30 },
                { selfId: 380, count: 1, production: 15 },
                { selfId: 34, count: 1, production: 50 },
                { selfId: 380, count: 1, production: NaN },
                { selfId: 380, count: 1, production: Infinity }
            ]
        };
        Table.useSpots([spotObj]);
        near(Table.kills('-10_12', 'dps', 20, true), 45, 'non-uniform gap mask=1 sums duplicate 380 entries and skips NaN/Infinity');
        near(Table.kills('-10_12', 'dps', 24, true), 95, 'non-uniform gap mask=3 sums 380 + 34 entries');

        // Invalidation when base.npcEntries mutates in length or array reference on the same base object.
        spotObj.npcEntries.push({ selfId: 380, count: 1, production: 10 });
        near(Table.kills('-10_12', 'dps', 20, true), 55, 'pushing to base.npcEntries invalidates cached production');
        spotObj.npcEntries = [{ selfId: 380, count: 1, production: -5 }, { selfId: 34, count: 1, production: 40 }];
        assert.strictEqual(Table.production('-10_12', 'dps', 20, true), null, 'negative/zero masked production returns null');
        near(Table.kills('-10_12', 'dps', 20, true), 60, 'null production falls back to gate cap');
        near(Table.kills('-10_12', 'dps', 24, true), 35, 'negative + positive masked sum yields net 35');

        // Replacing base spot object invalidates production cache immediately.
        const replacementBase = {
            id: '-10_12',
            rewards: spotRewards,
            npcEntries: [{ selfId: 380, count: 1, production: 25 }, { selfId: 34, count: 1, production: 70 }]
        };
        Table.useSpots([replacementBase]);
        near(Table.kills('-10_12', 'dps', 20, true), 25, 'new base spot updates kills');
        near(Table.production('-10_12', 'dps', 24, true), 95, 'new base spot updates production');
        const bothAdena = Rewards.value({ id: '-10_12', npcEntries: [{ selfId: 380, count: 500 }, { selfId: 34, count: 500 }], rewards: spotRewards }, 24).adena;
        const only34Adena = Rewards.value({ id: '-10_12', npcEntries: [{ selfId: 34, count: 1000 }], rewards: spotRewards }, 24).adena;
        assert(Math.abs(bothAdena - only34Adena) > 0.1, 'test NPCs 380 and 34 have distinct adena yields');
        near(Table.value('-10_12', 'dps', 24, true).adena, 95 * bothAdena, 'mixed table pays combined 380+34 adena');

        // Swapping table file with a different mix on the SAME base object updates production and rewards.
        const mix2 = structuredClone(nonUniform);
        for (const rows of mix2.rows) for (const row of rows) if (row) row[row.length - 2] = [34, 1];
        const f2 = path.join(edgeScratch, 'non_uniform_mix2.json');
        fs.writeFileSync(f2, JSON.stringify(mix2));
        Table.useFile(f2);
        near(Table.kills('-10_12', 'dps', 24, true), 70, 'swapped table file mix reads 34 production only');
        near(Table.production('-10_12', 'dps', 24, true), 70, 'swapped table file updates production()');
        near(Table.value('-10_12', 'dps', 24, true).adena, 70 * only34Adena, 'swapped table file updates killSpot adena');

        // Bounded cache turnover past SPOT_CACHE_LIMIT (8192):
        // 550 spots x 8 roles x 2 shot modes = 8800 distinct killSpot keys (> 8192, flipping hot/warm twice)
        // and 3 distinct gate masks (1, 2, 3) across levels -> 26400 distinct (rowIdx, mask) production queries.
        const big = structuredClone(baseFixture);
        big.rowFields.push('pull', 'cap', 'mix', 'gate');
        const spotCount = 550;
        const mixRoles = ['r0', 'r1', 'r2', 'r3', 'r4', 'r5', 'r6', 'r7'];
        big.roles = mixRoles;
        big.shots = [1, 0];
        big.curves = {};
        big.spots = [];
        big.rows = [];
        const syntheticSpots = [];
        const multiMaskGate = big.gaps.map(g => g < 0 ? 500 * 256 + 1 : g < 4 ? 500 * 256 + 2 : 500 * 256 + 3);
        const only380Adena = Rewards.value({ id: 'ref', npcEntries: [{ selfId: 380, count: 1000 }], rewards: spotRewards }, 24).adena;
        const perRoleExpectedAdena = mixRoles.map((_, r) => {
            const w380 = Math.max(1, Math.round(((r + 1) / 20) * 1000));
            const w34 = Math.max(1, Math.round((1 - (r + 1) / 20) * 1000));
            return {
                shots: Rewards.value({ id: `ref_s_${r}`, npcEntries: [{ selfId: 380, count: w380 }, { selfId: 34, count: w34 }], rewards: spotRewards }, 24).adena,
                bare: Rewards.value({ id: `ref_b_${r}`, npcEntries: [{ selfId: 380, count: w34 }, { selfId: 34, count: w380 }], rewards: spotRewards }, 24).adena
            };
        });
        assert(Math.abs(only380Adena - only34Adena) > 0.1, 'distinct NPC reward check');
        for (let i = 0; i < spotCount; i++) {
            const id = `headless_spot_${i}`;
            big.spots.push([id, 18, 30, 500, 1, 1, 1]);
            const p380 = 20 + (i % 40);
            const p34 = 35 + ((i * 3) % 40);
            syntheticSpots.push({
                id,
                rewards: spotRewards,
                npcEntries: [{ selfId: 380, count: 1, production: p380 }, { selfId: 34, count: 1, production: p34 }]
            });
            const cells = [];
            for (let r = 0; r < mixRoles.length; r++) {
                const s1 = (r + 1) / 20;
                const s2 = 1 - s1;
                const rowWithShots = [-2, 6, 200, 9, 0.001, 100, 5, 30, 20, 4, 0.1, 1, 500, [380, s1, 34, s2], multiMaskGate];
                const rowNoShots = [-2, 6, 180, 9, 0.001, 100, 5, 30, 20, 0, 0.1, 1, 500, [380, s2, 34, s1], multiMaskGate];
                cells.push(rowWithShots, rowNoShots);
            }
            big.rows.push(cells);
        }
        const fBig = path.join(edgeScratch, 'bounded_turnover.json');
        fs.writeFileSync(fBig, JSON.stringify(big));
        Table.useFile(fBig);
        Table.useSpots(syntheticSpots);
        // Exercise 550 * 8 * 2 * 3 = 26400 distinct (rowIdx, mask) production lookups (masks 1, 2, 3).
        for (let i = 0; i < spotCount; i++) {
            const id = `headless_spot_${i}`;
            const p380 = 20 + (i % 40);
            const p34 = 35 + ((i * 3) % 40);
            for (let r = 0; r < mixRoles.length; r++) {
                near(Table.kills(id, mixRoles[r], 16, true), p380, `mask=1 kills ${id} ${r}`);
                near(Table.kills(id, mixRoles[r], 20, true), p34, `mask=2 kills ${id} ${r}`);
                near(Table.kills(id, mixRoles[r], 24, true), p380 + p34, `mask=3 kills ${id} ${r}`);
                near(Table.kills(id, mixRoles[r], 16, false), p380, `mask=1 bare kills ${id} ${r}`);
                near(Table.kills(id, mixRoles[r], 20, false), p34, `mask=2 bare kills ${id} ${r}`);
                near(Table.kills(id, mixRoles[r], 24, false), p380 + p34, `mask=3 bare kills ${id} ${r}`);
            }
        }
        // Cyclic scan resistance (6000 keys in (4096, 8192]) AND bounded eviction past SPOT_CACHE_LIMIT (8192):
        // Spy on Rewards.mixSpot to prove (a) 0 misses on a 2nd sweep of 6000 distinct keys, and
        // (b) strict eviction past 8192 keys (8800 total -> spot 0 evicted, spot 293 retained).
        const origMixSpot = Rewards.mixSpot;
        let mixSpotCalls = 0;
        Rewards.mixSpot = (...args) => { mixSpotCalls++; return origMixSpot(...args); };
        try {
            const cyclicSpots = 375; // 375 * 8 * 2 = 6000 distinct killSpot keys (4096 < 6000 <= 8192)
            for (let i = 0; i < cyclicSpots; i++) {
                const id = `headless_spot_${i}`;
                const expectedProd = (20 + (i % 40)) + (35 + ((i * 3) % 40));
                for (let r = 0; r < mixRoles.length; r++) {
                    const vShots = Table.value(id, mixRoles[r], 24, true);
                    const vBare = Table.value(id, mixRoles[r], 24, false);
                    near(vShots.kills, expectedProd, `cyclic pass1 shots kills ${id} ${r}`);
                    near(vShots.adena, expectedProd * perRoleExpectedAdena[r].shots, `cyclic pass1 shots adena ${id} ${r}`);
                    near(vBare.kills, expectedProd, `cyclic pass1 bare kills ${id} ${r}`);
                    near(vBare.adena, expectedProd * perRoleExpectedAdena[r].bare, `cyclic pass1 bare adena ${id} ${r}`);
                }
            }
            assert.strictEqual(mixSpotCalls, cyclicSpots * mixRoles.length * 2, 'pass 1 builds all 6000 distinct killSpot entries');

            // Clear valueMemo via rate switch (killSpots remains live) and sweep all 6000 keys again: must have 0 misses.
            useRate('x10');
            mixSpotCalls = 0;
            for (let i = 0; i < cyclicSpots; i++) {
                const id = `headless_spot_${i}`;
                const expectedProd = (20 + (i % 40)) + (35 + ((i * 3) % 40));
                for (let r = 0; r < mixRoles.length; r++) {
                    const vShots = Table.value(id, mixRoles[r], 24, true);
                    const vBare = Table.value(id, mixRoles[r], 24, false);
                    near(vShots.kills, expectedProd, `cyclic pass2 shots kills ${id} ${r}`);
                    near(vBare.kills, expectedProd, `cyclic pass2 bare kills ${id} ${r}`);
                }
            }
            assert.strictEqual(mixSpotCalls, 0, '2nd pass over 6000 distinct killSpot keys has 0 cache misses');

            // Insert 175 more spots (2800 more distinct keys -> 8800 total > 8192) to force ring eviction.
            useRate('x1');
            mixSpotCalls = 0;
            for (let i = cyclicSpots; i < spotCount; i++) {
                const id = `headless_spot_${i}`;
                const expectedProd = (20 + (i % 40)) + (35 + ((i * 3) % 40));
                for (let r = 0; r < mixRoles.length; r++) {
                    const vShots = Table.value(id, mixRoles[r], 24, true);
                    const vBare = Table.value(id, mixRoles[r], 24, false);
                    near(vShots.kills, expectedProd, `overflow shots kills ${id} ${r}`);
                    near(vShots.adena, expectedProd * perRoleExpectedAdena[r].shots, `overflow shots adena ${id} ${r}`);
                    near(vBare.kills, expectedProd, `overflow bare kills ${id} ${r}`);
                    near(vBare.adena, expectedProd * perRoleExpectedAdena[r].bare, `overflow bare adena ${id} ${r}`);
                }
            }
            assert.strictEqual(mixSpotCalls, (spotCount - cyclicSpots) * mixRoles.length * 2, 'overflow builds 2800 new entries');

            // Clear valueMemo via rate switch and verify spot 293 (within newest 8192) is a cache hit (0 mixSpot calls)
            // while spot 0 (oldest, evicted past 8192) is recomputed (2 mixSpot calls) with exact values.
            useRate('x10');
            const x10ShotsAdena = Rewards.value({ id: 'ref_x10_s', npcEntries: [{ selfId: 380, count: 50 }, { selfId: 34, count: 950 }], rewards: spotRewards }, 24).adena;
            const x10BareAdena = Rewards.value({ id: 'ref_x10_b', npcEntries: [{ selfId: 380, count: 950 }, { selfId: 34, count: 50 }], rewards: spotRewards }, 24).adena;
            mixSpotCalls = 0;
            for (const [i, expectedMisses] of [[293, 0], [0, 2]]) {
                const before = mixSpotCalls;
                const id = `headless_spot_${i}`;
                const expectedProd = (20 + (i % 40)) + (35 + ((i * 3) % 40));
                const vShots = Table.value(id, 'r0', 24, true);
                const vBare = Table.value(id, 'r0', 24, false);
                near(vShots.kills, expectedProd, `post-turnover shots kills ${id}`);
                near(vShots.adena, expectedProd * x10ShotsAdena, `post-turnover shots adena ${id}`);
                near(vBare.kills, expectedProd, `post-turnover bare kills ${id}`);
                near(vBare.adena, expectedProd * x10BareAdena, `post-turnover bare adena ${id}`);
                assert.strictEqual(mixSpotCalls - before, expectedMisses, `post-turnover mixSpot misses for ${id}`);
            }
            useRate('x1');
        } finally {
            Rewards.mixSpot = origMixSpot;
        }
    } finally {
        useRate('x1');
        Table.useSpots([]);
        Table.useFile();
        fs.rmSync(edgeScratch, { recursive: true, force: true });
    }
}
(async () => {
    // A worker evaluates live native Rust spots via the tiny native descriptor
    // (zero 34 MB SharedArrayBuffer) and matches main bit-for-bit.
    const { Worker } = require('worker_threads');
    Table.useFile();
    const spotIds = Table.rankedSpotIds('dps', 24, { shots: 0, potions: 0 }).slice(0, 3).concat(['-15_42', '11_6']);
    const roles = Table.roles();
    const ask = (T) => spotIds.flatMap(spotId => roles.slice(0, 6).flatMap(role => [8, 24, 50].map(level => ({
        spotId, role, level, value: T.value(spotId, role, level, true), cycle: T.cycle(spotId, role, level, true),
        production: T.production(spotId, role, level, true) }))));
    const expected = JSON.parse(JSON.stringify(ask(Table)));
    const spotTable = Table.sharedDescriptor();
    assert.strictEqual(spotTable.version, 2, 'live native descriptor uses version 2');
    assert.strictEqual(spotTable.mode, 'native', 'live native descriptor runs in native mode');
    assert.strictEqual(spotTable.buffer, undefined, 'live native descriptor carries zero SharedArrayBuffer');
    const code = `
        const { parentPort, workerData } = require('worker_threads');
        require(${JSON.stringify(path.join(__dirname, '../src/Global'))});
        invoke('GameServer/DataCache').init({ validate: false });
        const Table = invoke('GameServer/Bot/AI/SpotValueTable');
        Table.attachShared(workerData.spotTable);
        const spotIds = workerData.spotIds, roles = Table.roles();
        parentPort.postMessage(JSON.stringify((${ask.toString()})(Table)));`;
    const answers = await new Promise((resolve, reject) => {
        const worker = new Worker(code, { eval: true, workerData: { spotTable, spotIds } });
        worker.once('message', resolve);
        worker.once('error', reject);
    });
    assert(expected.some(row => row.value) && expected.some(row => row.cycle?.cap > 0), 'the sample reads live native rows and their gates');
    assert.deepStrictEqual(JSON.parse(answers), expected, 'the worker matches main bit-for-bit in live native mode');

    // Legacy custom-fixture SharedArrayBuffer attachment remains exact when a test loads a custom file.
    const fixtureFile = path.join(__dirname, 'fixtures', 'spot_table.json');
    Table.useFile(fixtureFile);
    const legacyDesc = Table.sharedDescriptor();
    assert(legacyDesc.rows?.buffer instanceof SharedArrayBuffer, 'custom fixture descriptor preserves SharedArrayBuffer sharing');
    const legacyExpected = JSON.parse(JSON.stringify(Table.value('S', 'dps', 24, true)));
    const legacyCode = `
        const { parentPort, workerData } = require('worker_threads');
        require(${JSON.stringify(path.join(__dirname, '../src/Global'))});
        invoke('GameServer/DataCache').init({ validate: false });
        const Table = invoke('GameServer/Bot/AI/SpotValueTable');
        Table.attachShared(workerData.legacyDesc);
        parentPort.postMessage(JSON.stringify(Table.value('S', 'dps', 24, true)));`;
    const legacyAnswer = await new Promise((resolve, reject) => {
        const worker = new Worker(legacyCode, { eval: true, workerData: { legacyDesc } });
        worker.once('message', resolve);
        worker.once('error', reject);
    });
    assert.deepStrictEqual(JSON.parse(legacyAnswer), legacyExpected, 'the worker matches main for shared custom fixture rows');
    Table.useFile();

    // Regression checks: string/invalid/fractional level handling, Paladin Sacrifice exclusion,
    // and setTestOverrides propagation across sharedDescriptor() -> attachShared() in a worker.
    const strRank = Table.rankedSpotIds('dps', '24', { shots: 0, potions: 0 });
    const numRank = Table.rankedSpotIds('dps', 24, { shots: 0, potions: 0 });
    assert(strRank.length > 0 && strRank.length === numRank.length, 'string level must not poison incomeBases cache');
    assert.deepStrictEqual(strRank, numRank, 'string and numeric level rankings must match identically');
    assert.strictEqual(Table.value('-15_42', 'dps', NaN, true), null, 'NaN level returns null from value()');
    assert.strictEqual(Table.kills('-15_42', 'dps', NaN, true), null, 'NaN level returns null from kills()');
    assert.strictEqual(Table.best('dps', 0, true, 'exp'), null, 'non-positive level returns null from best()');
    assert.deepStrictEqual(Table.rankedSpotIds('dps', -5, { shots: 0, potions: 0 }), [], 'negative level returns empty ranking');
    const fracVal = Table.value('5_25', 'dps', 20.6, true);
    const intVal = Table.value('5_25', 'dps', 21, true);
    assert.strictEqual(Boolean(fracVal), Boolean(intVal), 'fractional level rounds consistently in value()');
    assert.strictEqual(
        Table.rankedSpotIds('dps', 20.6, { shots: 0, potions: 0 }, -4).includes('5_25'),
        Table.rankedSpotIds('dps', 21, { shots: 0, potions: 0 }, -4).includes('5_25'),
        'fractional level rounds consistently in rankedSpotIds()'
    );

    const pal60 = Table.cycle('11_-12', '5', 60, true);
    const pal70 = Table.cycle('7_-8', '5', 70, true);
    assert(pal60 && pal60.rest > 0, 'Paladin Lv 60 must retain positive rest time (HP-draining Sacrifice excluded)');
    assert(pal70 && pal70.rest > 0, 'Paladin Lv 70 must retain positive rest time (HP-draining Sacrifice excluded)');

    Table.setTestOverrides({ potionsPerKill: 0.75 });
    try {
        const overrideDesc = Table.sharedDescriptor();
        assert.strictEqual(overrideDesc.overrides?.potionsPerKill, 0.75, 'sharedDescriptor propagates test overrides');
        const mainOverrideRow = Table.value('-15_42', 'dps', 8, true);
        assert(mainOverrideRow && Math.abs(mainOverrideRow.potions - mainOverrideRow.kills * 0.75) < 1e-6,
            'main applies potionsPerKill override');
        const overrideCode = `
            const { parentPort, workerData } = require('worker_threads');
            require(${JSON.stringify(path.join(__dirname, '../src/Global'))});
            invoke('GameServer/DataCache').init({ validate: false });
            const Table = invoke('GameServer/Bot/AI/SpotValueTable');
            Table.attachShared(workerData.overrideDesc);
            parentPort.postMessage(JSON.stringify(Table.value('-15_42', 'dps', 8, true)));`;
        const workerOverrideRow = JSON.parse(await new Promise((resolve, reject) => {
            const worker = new Worker(overrideCode, { eval: true, workerData: { overrideDesc } });
            worker.once('message', resolve);
            worker.once('error', reject);
        }));
        assert.deepStrictEqual(workerOverrideRow, JSON.parse(JSON.stringify(mainOverrideRow)),
            'worker inherits setTestOverrides via sharedDescriptor() -> attachShared()');
    } finally {
        Table.setTestOverrides(null);
    }

    // Boot-thrash, upper-bound soundness & tie-breaking regression (TON14/L2Solo#244):
    // 1. FirstPrice.firstPrice(3948) across the full spot catalog (with real tuple pulls)
    //    does not thrash botBundles (ColdCombatProfile.profileFor stays <= 2500).
    // 2. referenceLevel fast path matches brute-force gap scan (including near MAX_LEVEL),
    //    hits refLevelCache on repeat calls (0 extra NativeEval calls), and invalidates
    //    cleanly on NativeEval.clearCaches().
    // 3. Strict expUpperBoundFromBundle (no caller tolerance) holds for both raw and held
    //    exp including multi-pull entries whose rounded pull parts sum > 1.0.
    // 4. SpotValueTable.best(exp) and best(income) preserve exact winner & tie-breaking
    //    under descending-density buckets, sum(pull_parts) > 1.0, and ULP-close production caps.
    {
        const NativeEval = require('../src/GameServer/Bot/AI/SpotValueNativeEvaluator');
        const ProgressionRates = invoke('GameServer/ProgressionRates');
        const ColdCombatProfile = invoke('GameServer/Bot/Population/ColdCombatProfile');
        const FirstPrice = invoke('GameServer/Bot/Economy/FirstPrice');
        const LevelingRoutes = invoke('GameServer/Bot/AI/LevelingRoutes');
        const cat = NativeEval.loadCatalog();
        let tupleMultiPullCount = 0;
        let pullSumOverOneCount = 0;
        const liveSpots = cat.spots.map((s) => ({
            id: s.id,
            avgLevel: s.avgLevel,
            density: s.density,
            spawnArea: s.spawnArea,
            raidBoss: false,
            npcEntries: s.npcEntries.map((e) => {
                const pulls = e.pulls ? e.pulls.map((p) => [p[0], p[1]]) : undefined;
                if (pulls) {
                    let partSum = 0;
                    for (const p of pulls) {
                        if (p[0] > 1) tupleMultiPullCount++;
                        if (Number.isFinite(p[1]) && p[1] > 0) partSum += p[1];
                    }
                    if (partSum > 1.0) pullSumOverOneCount++;
                }
                return {
                    selfId: e.selfId,
                    count: e.count,
                    production: e.count * 30,
                    pulls
                };
            }),
            rewards: s.rewards
        }));
        assert(tupleMultiPullCount > 100 && pullSumOverOneCount > 10,
            `fixture must exercise real tuple multi-pulls (${tupleMultiPullCount}) and sum(part) > 1 (${pullSumOverOneCount})`);
        Table.useSpots(() => liveSpots);
        const origProfileFor = ColdCombatProfile.profileFor;
        const origRefLevel = NativeEval.referenceLevel;
        let profileBuilds = 0;
        let refEvalCalls = 0;
        ColdCombatProfile.profileFor = function (...args) {
            profileBuilds++;
            return origProfileFor.apply(this, args);
        };
        NativeEval.referenceLevel = function (...args) {
            refEvalCalls++;
            return origRefLevel.apply(this, args);
        };
        try {
            NativeEval.clearCaches();
            const priced = FirstPrice.firstPrice(3948, { spots: liveSpots, timestamp: 1_750_000_000_000 });
            assert(priced && priced.price > 0, 'Blessed Spiritshot: D-Grade produces a positive first price');
            assert(profileBuilds > 0 && profileBuilds <= 2500,
                `FirstPrice(3948) must not thrash bot bundles (expected <= 2500 profileFor builds, got ${profileBuilds})`);

            // Brute-force parity check for referenceLevel fast path (including high-level spots
            // near MAX_LEVEL where avgLevel + REF_GAP > MAX_LEVEL), plus non-vacuous cache hit
            // and NativeEval.clearCaches() invalidation checks.
            const maxGap = ProgressionRates.DEEP_BLUE_LEVEL_GAP;
            const paritySpots = [
                ...liveSpots.slice(0, 12),
                ...liveSpots.filter((s) => s.avgLevel >= NativeEval.MAX_LEVEL - NativeEval.REF_GAP).slice(0, 8)
            ];
            assert(paritySpots.some((s) => s.avgLevel >= NativeEval.MAX_LEVEL - NativeEval.REF_GAP),
                'referenceLevel parity sample must include spots near MAX_LEVEL');
            for (const sp of paritySpots) {
                const spotRec = cat.byId.get(sp.id);
                const fastRl = Table.referenceLevel(sp.id, '2', true);
                let minGap = null;
                for (let gap = -4; gap <= maxGap; gap += 2) {
                    const lvl = spotRec.avgLevel + gap;
                    if (lvl < 1) continue;
                    if (lvl > NativeEval.MAX_LEVEL) break;
                    if (NativeEval.combatForSpot(spotRec, sp, '2', lvl, true, 1)) {
                        minGap = gap;
                        break;
                    }
                }
                const bruteRl = minGap === null
                    ? null
                    : Math.min(NativeEval.MAX_LEVEL, spotRec.avgLevel + Math.max(NativeEval.REF_GAP, minGap));
                assert.strictEqual(fastRl, bruteRl,
                    `referenceLevel fast path must match brute-force scan on ${sp.id} (avgLevel=${spotRec.avgLevel})`);
            }
            const probeSpot = paritySpots[0];
            refEvalCalls = 0;
            const cachedHit = Table.referenceLevel(probeSpot.id, '2', true);
            assert.strictEqual(refEvalCalls, 0,
                'repeated referenceLevel lookup must hit SpotValueTable refLevelCache with 0 NativeEval calls');
            NativeEval.clearCaches();
            const afterClear = Table.referenceLevel(probeSpot.id, '2', true);
            assert.strictEqual(refEvalCalls, 1,
                'NativeEval.clearCaches() must invalidate SpotValueTable refLevelCache');
            assert.strictEqual(afterClear, cachedHit, 'recomputed referenceLevel after cache clear matches');

            // Strict non-vacuous upper-bound check across diverse roles, levels and real-pull live spots.
            const rates = ProgressionRates.profile();
            let rawChecked = 0, heldChecked = 0, maxRawR = 0, maxHeldR = 0;
            const out3 = new Float64Array(3);
            for (const role of ['2', '8', '12', '14', '16', '24', '52', '55']) {
                for (const lvl of [20, 40, 55, 70]) {
                    const scan = NativeEval.prepareBestScan(role, lvl, true, 1);
                    assert(scan, `prepareBestScan succeeds for role ${role} level ${lvl}`);
                    for (let i = 0; i < cat.spots.length; i += 5) {
                        const spotRec = cat.spots[i];
                        const gap = lvl - spotRec.avgLevel;
                        if (gap > maxGap || gap < -4) continue;
                        const liveSpot = liveSpots[i];
                        const room = LevelingRoutes.roomForSpot(liveSpot);
                        const rawUb = NativeEval.expUpperBoundFromBundle(spotRec, liveSpot, scan.bundle, lvl, rates.exp, 0);
                        const heldUb = NativeEval.expUpperBoundFromBundle(spotRec, liveSpot, scan.bundle, lvl, rates.exp, room);
                        if (!NativeEval.evalSpotExpFast(scan, spotRec, liveSpot, out3)) continue;
                        const kills = out3[0];
                        const rawExp = kills * out3[1] * rates.exp;
                        const heldExp = rawExp * Table.huntShare(out3[2], room, kills);
                        if (rawExp > 0) {
                            rawChecked++;
                            assert(Number.isFinite(rawUb) && rawUb > 0 && rawExp <= rawUb,
                                `strict raw expUpperBound violation on ${spotRec.id} role=${role} lvl=${lvl}: ${rawExp} > ${rawUb}`);
                            maxRawR = Math.max(maxRawR, rawExp / rawUb);
                        }
                        if (heldExp > 0) {
                            heldChecked++;
                            assert(Number.isFinite(heldUb) && heldUb > 0 && heldExp <= heldUb,
                                `strict held expUpperBound violation on ${spotRec.id} role=${role} lvl=${lvl}: ${heldExp} > ${heldUb}`);
                            maxHeldR = Math.max(maxHeldR, heldExp / heldUb);
                        }
                    }
                }
            }
            assert(rawChecked > 200 && maxRawR > 0.1, `non-vacuous raw expUpperBound check (${rawChecked}, maxR=${maxRawR})`);
            assert(heldChecked > 200 && maxHeldR > 0.1, `non-vacuous held expUpperBound check (${heldChecked}, maxR=${maxHeldR})`);

            // Exact tie-breaking and sum(pull_parts) > 1.0 winner preservation in SpotValueTable.best().
            // Pick two same-avgLevel spots where lower catalog index has lower density (bucket sort puts
            // higher density first, so both pruning and tie-breaking are directly stressed).
            const pairByLvl = new Map();
            let lowIdxSpot = null, highIdxSpot = null;
            for (const s of cat.spots) {
                if (s.soloExcluded || s.avgLevel < 18 || s.avgLevel > 35 || !s.npcEntries.length) continue;
                const prev = pairByLvl.get(s.avgLevel);
                if (!prev) {
                    pairByLvl.set(s.avgLevel, s);
                } else if (prev.density < s.density) {
                    lowIdxSpot = prev;
                    highIdxSpot = s;
                    break;
                }
            }
            assert(lowIdxSpot && highIdxSpot && lowIdxSpot.index < highIdxSpot.index && lowIdxSpot.density < highIdxSpot.density,
                'catalog must provide a same-level (lowIdx/lowDensity, highIdx/highDensity) spot pair');
            const sharedMobId = lowIdxSpot.npcEntries[0].selfId;
            const probeLvl = lowIdxSpot.avgLevel + 8;

            // Case A: lower-index/lower-density spot has sum(pull_parts) = 1.003 giving strictly higher held EXP.
            const overOneSpots = [
                {
                    id: lowIdxSpot.id,
                    avgLevel: lowIdxSpot.avgLevel,
                    density: lowIdxSpot.density,
                    spawnArea: lowIdxSpot.spawnArea,
                    capacity: 9,
                    raidBoss: false,
                    npcEntries: [{ selfId: sharedMobId, count: 6, production: 90, pulls: [[1, 0.502], [2, 0.501]] }],
                    rewards: lowIdxSpot.rewards
                },
                {
                    id: highIdxSpot.id,
                    avgLevel: highIdxSpot.avgLevel,
                    density: highIdxSpot.density,
                    spawnArea: highIdxSpot.spawnArea,
                    capacity: 9,
                    raidBoss: false,
                    npcEntries: [{ selfId: sharedMobId, count: 6, production: 90.05, pulls: [[1, 1]] }],
                    rewards: lowIdxSpot.rewards
                }
            ];
            const overOneAll = cat.spots.map((s) => {
                if (s.id === lowIdxSpot.id) return overOneSpots[0];
                if (s.id === highIdxSpot.id) return overOneSpots[1];
                return { id: s.id, avgLevel: s.avgLevel, density: s.density, spawnArea: s.spawnArea, raidBoss: true, npcEntries: [], rewards: [] };
            });
            Table.useSpots(() => overOneAll);
            const cLowOverOne = NativeEval.combatForSpot(lowIdxSpot, overOneSpots[0], '2', probeLvl, 1, 99);
            assert(cLowOverOne && cLowOverOne.production > 90.05,
                `positive control: sum(pull_parts)=1.003 must produce > 90.05 (got ${cLowOverOne?.production})`);
            const bestOverOne = Table.best('2', probeLvl, 1, 'exp');
            assert(bestOverOne && bestOverOne.spotId === lowIdxSpot.id,
                `sum(pull_parts) > 1.0 winner (${lowIdxSpot.id}) must not be falsely pruned (got ${bestOverOne?.spotId})`);

            // Case B: exact equal held EXP and held income tie must pick lower catalog index (lowIdxSpot),
            // even though highIdxSpot has higher density and is scanned earlier in the sorted bucket.
            const tieAll = cat.spots.map((s) => {
                if (s.id === lowIdxSpot.id || s.id === highIdxSpot.id) {
                    return {
                        id: s.id,
                        avgLevel: s.avgLevel,
                        density: s.density,
                        spawnArea: s.spawnArea,
                        capacity: 9,
                        raidBoss: false,
                        npcEntries: [{ selfId: sharedMobId, count: 6, production: 90, pulls: [[1, 1]] }],
                        rewards: lowIdxSpot.rewards
                    };
                }
                return { id: s.id, avgLevel: s.avgLevel, density: s.density, spawnArea: s.spawnArea, raidBoss: true, npcEntries: [], rewards: [] };
            });
            Table.useSpots(() => tieAll);
            const bestTieExp = Table.best('2', probeLvl, 1, 'exp');
            assert(bestTieExp && bestTieExp.spotId === lowIdxSpot.id,
                `best(exp) tie must pick lowest catalog index ${lowIdxSpot.id}, got ${bestTieExp?.spotId}`);
            const bestTieInc = Table.best('2', probeLvl, 1, 'income');
            assert(bestTieInc && bestTieInc.spotId === lowIdxSpot.id,
                `best(income) tie must pick lowest catalog index ${lowIdxSpot.id}, got ${bestTieInc?.spotId}`);
        } finally {
            ColdCombatProfile.profileFor = origProfileFor;
            NativeEval.referenceLevel = origRefLevel;
            Table.useSpots([]);
        }
    }
})().then(() => console.log('Spot value table lookups, curves, caps, rates and live native evaluation passed'),
    (error) => { console.error(error); process.exit(1); });
