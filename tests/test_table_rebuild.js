'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
require('../src/Global');
const { checkpoint, runPool } = require('../scripts/generate-spot-table');
const { merge } = require('../scripts/hunt-tables/parallel');
const { plan } = require('../scripts/rebuild-tables');

async function main() {
    const gear = ['classes', 'gear'].map(name => 'data/Bots/hunt/' + name + '.json');
    assert.deepEqual(plan([]), { spot: true, ways: true, hunt: ['classes', 'gear'] });
    assert.deepEqual(plan(gear).hunt, [], 'resuming a spot build keeps its gear file');
    const base = ['data/Bots/spot-reward-npcs.json', 'data/Bots/town-ways.json'];
    const all = plan(base).hunt;
    assert.equal(all.length, 9, 'new reward catalogue invalidates all hunt tables');
    assert.deepEqual(plan([...base, ...gear]).hunt, ['mobs', 'spots', 'sources', 'henna', 'rotation', 'corrections', 'ceilings']);
    const fresh = base.concat(all.map(name => 'data/Bots/hunt/' + name + '.json'));
    assert.deepEqual(plan(fresh), { spot: false, ways: false, hunt: [] });
    assert.deepEqual(plan(fresh.slice(0, -1)).hunt, ['ceilings']);

    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'table-resume-'));
    try {
        const tasks = [{ point: 'A' }, { point: 'B' }, { point: 'C' }];
        const log = (inputs = 'v1', work = tasks) => checkpoint(dir, 'curves', inputs, work);
        const first = log();
        first.save(2, { kph: 41 });
        first.save(0, null);
        fs.appendFileSync(path.join(dir, fs.readdirSync(dir)[0]), '\npartial write');
        const second = log();
        assert.equal(second.results[0], null, 'a rejected hunt is a completed task');
        assert.equal(second.results[1], undefined);
        second.save(1, { kph: 27 });
        assert.deepEqual(await runPool('no-catalogue', tasks, 3, log()), [null, { kph: 27 }, { kph: 41 }]);
        assert.equal(log('v2').results[0], undefined);
        assert.equal(log('v1', [...tasks].reverse()).results[0], undefined);
    } finally {
        fs.rmSync(dir, { recursive: true, force: true });
    }

    const rows = [10, 40, 30, 20, 80].map((kph, index) =>
        [index, 20, 'ref', 1, 1, 'phys', 'solo', 0, kph, 1, 0, 0, 10, 2, 0, 0]);
    const parts = [0, 1, 2].map(index => ({
        body: { sample: rows.filter((_, i) => i % 3 === index), hours: 0.5 }, counts: { tasks: 5 }
    }));
    const result = merge('corrections', parts);
    assert.deepEqual(result.body.sample, rows);
    assert.deepEqual(result.body.corrections, { 'phys|solo': [3, 0.5, 5] });
    assert.equal(result.counts.simulatedHours, 2.5);
    const rotation = merge('rotation', [['0', '2'], ['1']].map(keys => ({
        body: { rows: Object.fromEntries(keys.map(key => [key, { 0: [1] }])) },
        counts: { classes: keys.length, rows: keys.length, runs: keys.length * 6 }
    })));
    assert.deepEqual(Object.keys(rotation.body.rows), ['0', '1', '2']);
    assert.deepEqual(rotation.counts, { classes: 3, rows: 3, runs: 18 });
    const keys = Object.keys(require('../data/Bots/hunt/rotation.json').rows);
    const shares = [0, 1, 2, 3].map(index => {
        const group = keys.filter((_, i) => i % 4 === index);
        return { body: { rows: Object.fromEntries(group.map(key => [key, { 0: [[1, 2]] }])) },
            counts: { classes: group.length, kits: group.length, ceilings: group.length * 2 } };
    });
    const ceilings = merge('ceilings', shares);
    assert.deepEqual(Object.keys(ceilings.body.rows), keys);
    assert.equal(ceilings.counts.ceilings, keys.length * 2);
    console.log('PASS table checkpoint recovery, input isolation and serial merge order');
}

main().catch(error => { console.error(error); process.exitCode = 1; });
