#!/usr/bin/env node
'use strict';

// Local rebuild. Keep the submitted table until each generator has finished
// its measurements. The spot simulation reads the hunt gear ladders.
const { spawn } = require('node:child_process');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { checkTables } = require('./check-tables');

const root = path.resolve(__dirname, '..');
const huntTables = ['mobs', 'spots', 'classes', 'gear', 'sources', 'henna', 'rotation', 'corrections', 'ceilings'];

function plan(fresh) {
    const missing = name => !fresh.includes('data/Bots/' + name + '.json');
    const spot = missing('spot-table');
    // A new reward catalogue invalidates every hunt fingerprint. Defer all
    // measurements until then, keeping a resumed spot run's gear file intact.
    const needed = spot ? ['classes', 'gear'] : huntTables;
    return { spot, ways: missing('town-ways'), hunt: needed.filter(name => missing('hunt/' + name)) };
}

function run(script, ...args) {
    console.log('Starting', script, ...args);
    return new Promise((resolve, reject) => {
        const child = spawn(process.execPath, ['scripts/' + script, ...args], { cwd: root, stdio: 'inherit',
            env: { ...process.env, L2_TABLES_GEODATA: 'required' } });
        child.once('error', reject);
        child.once('exit', code => code === 0 ? resolve() : reject(Error(script + ' exited with ' + code)));
    });
}

async function ways(count) {
    if (count === 1) return run('generate-town-ways.js');
    const dir = fs.mkdtempSync(path.join(os.tmpdir(), 'l2-ways-'));
    try {
        const tasks = Array.from({ length: count }, (_, i) => run('generate-town-ways.js',
            '--shard=' + (i + 1) + '/' + count, '--out=' + path.join(dir, i + '.json')));
        const results = await Promise.allSettled(tasks);
        const failed = results.find(result => result.status === 'rejected');
        if (failed) throw failed.reason;
        await run('generate-town-ways.js', '--merge', '--parts=' + dir);
    } finally {
        fs.rmSync(dir, { recursive: true, force: true });
    }
}

async function main() {
    const argv = process.argv.slice(2);
    let jobs = Math.max(1, Math.min(6, os.availableParallelism() - 2));
    let force = false;
    for (const arg of argv) {
        if (arg === '--force') {
            force = true;
        } else if (/^--jobs=([1-9]|[1-5]\d|6[0-4])$/.test(arg)) {
            jobs = Number(arg.split('=')[1]);
        } else {
            throw Error('Usage: npm run tables -- [--jobs=4] [--force]');
        }
    }
    const first = plan(force ? [] : checkTables(root).fresh);
    // Each route worker loads the full map. Bound their number independently.
    const routes = first.ways ? Math.min(4, first.hunt.length ? Math.ceil(jobs / 2) : jobs) : 0;
    const measure = (tables, count) => tables.length && run('hunt-tables/build.js',
        '--jobs=' + count, '--tables=' + tables.join(','));
    if (jobs === 1) await measure(first.hunt, 1);
    await Promise.all([routes && ways(routes), jobs > 1 && measure(first.hunt, jobs - routes)]);
    if (first.spot) {
        await run('generate-spot-table.js', '--jobs=' + jobs, '--resume=tmp/spot-cache');
        const freshAfter = checkTables(root).fresh;
        const rebuiltSet = new Set([
            'data/Bots/spot-table.json',
            'data/Bots/town-ways.json',
            'data/Bots/hunt/classes.json',
            'data/Bots/hunt/gear.json'
        ]);
        const after = plan(force ? freshAfter.filter(file => rebuiltSet.has(file)) : freshAfter);
        if (after.spot) throw Error('Spot table still invalid after generation');
        await measure(after.hunt, jobs);
    }
    await run('check-tables.js', '--strict');
}
if (require.main === module) main().catch(error => { console.error(error); process.exitCode = 1; });
module.exports = { plan };
