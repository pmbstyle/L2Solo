#!/usr/bin/env node
'use strict';

// Local rebuild. Keep the submitted table until each generator has finished
// its measurements. The spot simulation reads the hunt gear ladders.
const { spawnSync } = require('node:child_process');
const os = require('node:os');
const path = require('node:path');
const { checkTables } = require('./check-tables');

const root = path.resolve(__dirname, '..');
const arg = process.argv.slice(2);
if (arg.length > 1 || arg.length && !/^--jobs=([1-9]|[1-5]\d|6[0-4])$/.test(arg[0])) {
    throw Error('Usage: npm run tables -- [--jobs=4]');
}
const jobs = arg[0] || '--jobs=' + Math.max(1, Math.min(6, os.availableParallelism() - 2));
function run(script, ...args) {
    console.log('Starting', script, ...args);
    const result = spawnSync(process.execPath, ['scripts/' + script, ...args], { cwd: root, stdio: 'inherit',
        env: { ...process.env, L2_TABLES_GEODATA: 'required' } });
    if (result.error) throw result.error;
    if (result.status !== 0) process.exit(result.status || 1);
}

const fresh = new Set(checkTables(root).fresh);
const missing = name => !fresh.has('data/Bots/' + name + '.json');
if (missing('town-ways')) run('generate-town-ways.js');
if (['mobs', 'spots', 'classes', 'gear', 'sources', 'henna', 'rotation', 'corrections', 'ceilings']
    .some(name => missing('hunt/' + name))) run('hunt-tables/build.js', jobs);
if (missing('spot-table')) run('generate-spot-table.js', jobs, '--resume=tmp/spot-cache');
// A changed spawn mix also changes the reward catalogue consumed by hunt.
if (!checkTables(root).fresh.includes('data/Bots/hunt/mobs.json')) run('hunt-tables/build.js', jobs);
run('check-tables.js', '--strict');
