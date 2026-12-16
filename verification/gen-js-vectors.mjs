#!/usr/bin/env node
// Generates crates/l2-progression-verified/testdata/js_progression_vectors.tsv from the
// pinned pre-cutover JavaScript reference (ProgressionCap.js) and the canonical C4
// experience table. Run from anywhere; paths resolve relative to this file.
//
//   node verification/gen-js-vectors.mjs           # regenerate vectors
//   node verification/gen-js-vectors.mjs --check   # fail if committed vectors differ
//
// Requires Node 22+ and a full git clone containing commit b7df731ac (the JS cutover base).
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, rmSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { dirname, join, resolve } from 'node:path';
import { fileURLToPath } from 'node:url';
import { createRequire } from 'node:module';

const HERE = dirname(fileURLToPath(import.meta.url));
const REPO = resolve(HERE, '..');
const JS_REF_COMMIT = 'b7df731ac2c00d773611f4e354ed4615398aa414';
const JS_REF_PATH = 'src/GameServer/Progression/ProgressionCap.js';
const TABLE_PATH = 'data/Templates/Experience/experience.json';
const OUT_PATH = 'crates/l2-progression-verified/testdata/js_progression_vectors.tsv';

const table = JSON.parse(readFileSync(join(REPO, TABLE_PATH), 'utf8'));
if (!Array.isArray(table) || table.length !== 80) {
  throw new Error('unexpected C4 experience table shape: ' + table.length);
}

const tmp = mkdtempSync(join(tmpdir(), 'l2-progression-js-'));
let Cap;
try {
  const src = execFileSync('git', ['-C', REPO, 'show', JS_REF_COMMIT + ':' + JS_REF_PATH], {
    encoding: 'utf8',
    maxBuffer: 8 * 1024 * 1024,
  });
  const file = join(tmp, 'ProgressionCap.js');
  writeFileSync(file, src);
  // ProgressionCap.js only touches invoke() at module load for DataCache; every call
  // below passes explicit config+table so defaults are never evaluated.
  globalThis.invoke = () => ({});
  const require = createRequire(import.meta.url);
  Cap = require(file);
} finally {
  rmSync(tmp, { recursive: true, force: true });
}

const cfg = (cap) => ({ General: { maxLevel: cap }, Progression: { contentCap: cap } });
const cfgDefaultCap = (cap) => ({ General: { maxLevel: cap } });

const rows = [];
const emit = (...cols) => rows.push(cols.join('\t'));

// effectiveLevelCap: explicit contentCap, plus the default (unset contentCap == maxLevel).
for (let max = 1; max <= 78; max += 1) {
  for (let content = 1; content <= max; content += 1) {
    emit('effective_level_cap', max, content, Cap.effectiveLevelCap(cfg(max).General.maxLevel === max ? { General: { maxLevel: max }, Progression: { contentCap: content } } : cfg(max)));
  }
  emit('effective_level_cap', max, max, Cap.effectiveLevelCap(cfgDefaultCap(max)));
}

// clampLevel: every valid cap and boundary levels.
for (let cap = 1; cap <= 78; cap += 1) {
  const levels = [0, 1, 2, Math.max(0, cap - 1), cap, cap + 1, 78, 79, 100, 4294967295];
  for (const level of new Set(levels)) {
    emit('clamp_level', level, cap, Cap.clampLevel(level, cfg(cap)));
  }
}

// maximumAllowedExperience: every valid cap 1..=78.
for (let cap = 1; cap <= 78; cap += 1) {
  emit('maximum_allowed_experience', cap, Cap.maximumAllowedExperience(cfg(cap), table));
}

// applyAward: cap clamping, exact boundaries, multi-threshold awards.
const caps = [1, 2, 3, 5, 10, 20, 40, 50, 76, 77, 78];
for (const cap of caps) {
  const maxAllowed = Cap.maximumAllowedExperience(cfg(cap), table);
  const currents = new Set([0, 1, 67, 68, 362, 363, 1167, 1168, 10000, Math.max(0, maxAllowed - 1), maxAllowed, maxAllowed + 1, maxAllowed + 1000]);
  for (let lv = 1; lv <= Math.min(cap + 2, 80); lv += 1) {
    currents.add(table[lv - 1]);
    if (table[lv - 1] > 0) currents.add(table[lv - 1] - 1);
  }
  const requests = [0, 1, 30, 67, 68, 100, 362, 363, 1000, 10000, 1000000, 1000000000];
  for (const current of currents) {
    for (const requested of requests) {
      if (current + requested > Number.MAX_SAFE_INTEGER) continue;
      const a = Cap.applyAward(current, requested, cfg(cap), table);
      emit('apply_exp_award', cap, current, requested, a.totalExp, a.accepted, a.discarded);
    }
  }
}

// levelForExperience: totals at and around every threshold, plus clamp boundaries.
for (const cap of [1, 2, 3, 5, 10, 20, 40, 50, 76, 77, 78]) {
  const maxAllowed = Cap.maximumAllowedExperience(cfg(cap), table);
  const totals = new Set([0, 1, 67, 68, 362, 363, 1167, 1168, maxAllowed - 1, maxAllowed, maxAllowed + 1, 1000000000, 9007199254740991]);
  for (let lv = 1; lv <= Math.min(cap + 3, 80); lv += 1) {
    totals.add(table[lv - 1]);
    if (table[lv - 1] > 0) totals.add(table[lv - 1] - 1);
  }
  for (const total of totals) {
    for (const fallback of [0, 1, 2, 5, 40, 78, 999]) {
      const level = Cap.levelForExperience(total, fallback, cfg(cap), table);
      emit('level_for_experience', cap, total, fallback, level);
    }
  }
}

// resolveExpProgression: award + internally clamped level resolution.
for (const cap of [1, 3, 10, 40, 78]) {
  const maxAllowed = Cap.maximumAllowedExperience(cfg(cap), table);
  const currents = [0, 68, 1000, Math.max(0, maxAllowed - 1), maxAllowed, maxAllowed + 1000];
  const requests = [0, 1, 30, 1000, 1000000, 1000000000];
  for (const current of currents) {
    for (const requested of requests) {
      const a = Cap.applyAward(current, requested, cfg(cap), table);
      for (const currentLevel of [1, 2, 10, 40, 78, 999]) {
        const level = Cap.levelForExperience(a.totalExp, currentLevel, cfg(cap), table);
        emit('resolve_exp_progression', cap, current, requested, currentLevel, a.totalExp, a.accepted, a.discarded, level);
      }
    }
  }
}

const content = rows.join('\n') + '\n';
const outFile = join(REPO, OUT_PATH);
if (process.argv.includes('--check')) {
  const old = readFileSync(outFile, 'utf8');
  if (old !== content) {
    console.error('JS progression vectors are out of date: regenerate with node verification/gen-js-vectors.mjs');
    process.exit(1);
  }
  console.log('JS progression vectors up to date (' + rows.length + ' rows)');
} else {
  writeFileSync(outFile, content);
  console.log('wrote ' + OUT_PATH + ' (' + rows.length + ' rows)');
}
