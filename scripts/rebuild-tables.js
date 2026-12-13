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
const arg = process.argv.slice(2);
if (arg.length > 1 || arg.length && !/^--jobs=([1-9]|[1-5]\d|6[0-4])$/.test(arg[0])) {
    throw Error('Usage: npm run tables -- [--jobs=4]');
}
const jobs = arg.length ? Number(arg[0].split('=')[1]) : Math.max(1, Math.min(6, os.availableParallelism() - 2));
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
    const fresh = new Set(checkTables(root).fresh);
    const missing = name => !fresh.has('data/Bots/' + name + '.json');
    const hunt = ['mobs', 'spots', 'classes', 'gear', 'sources', 'henna', 'rotation', 'corrections', 'ceilings']
        .some(name => missing('hunt/' + name));
    // Each route worker loads the full map. Bound their number independently.
    const routes = missing('town-ways') ? Math.min(4, hunt ? Math.ceil(jobs / 2) : jobs) : 0;
    const measure = count => run('hunt-tables/build.js', '--jobs=' + count);
    if (hunt && jobs === 1) await measure(1);
    await Promise.all([routes && ways(routes), hunt && jobs > 1 && measure(jobs - routes)]);
    if (missing('spot-table')) await run('generate-spot-table.js', '--jobs=' + jobs, '--resume=tmp/spot-cache');
    // A changed spawn mix also changes the reward catalogue consumed by hunt.
    if (!checkTables(root).fresh.includes('data/Bots/hunt/mobs.json')) await measure(jobs);
    await run('check-tables.js', '--strict');
}
main().catch(error => { console.error(error); process.exitCode = 1; });
