#!/usr/bin/env node
// C4 conformance bridge orchestrator.
//
// Pipeline (write / advisory / blocking modes):
//   1. Run the existing C4 Rust conformance tests (blocking group) and record
//      parsed results in existing-test-results.json.
//   2. Run the Rust oracle-vector adapter runner and write adapter-results.json.
//   3. Run gen-conformance-mapping.mjs --write when present.
//   4. Run gen-conformance-report.mjs --write to refresh the deterministic report,
//      dashboard and clean-core handoff artifacts.
//
// Modes:
//   --advisory (default)  run pipeline, write artifacts; exit 0 even when oracle
//                         vector mismatches or unsupported vectors are reported
//   --write               same as --advisory (explicit write mode)
//   --check               do not run cargo or rewrite files; verify that mapping
//                         and report/handoff artifacts are byte-exact with the
//                         tracked inputs. Combine with --blocking to enforce the
//                         blocking rule set after the drift check.
//   --blocking            run pipeline, write artifacts, then exit 1 when a rule
//                         in blocking-rules.json fails / is unsupported / has no
//                         executor result, or when any existing C4 test failed
//
// Modifiers:
//   --skip-tests          reuse existing-test-results.json (skip cargo test)
//   --skip-adapters       reuse adapter-results.json (skip the Rust adapter runner)
//   --target-dir <dir>    CARGO_TARGET_DIR for cargo commands (default: env
//                         CARGO_TARGET_DIR, else the shared local target dir when
//                         present, else cargo default ./target)
//   --help
//
// Exit codes: 0 success / advisory, 1 check drift or blocking violation,
// 2 infrastructure, parse or configuration error.

import fs from 'node:fs';
import path from 'node:path';
import { spawnSync } from 'node:child_process';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const REPO_ROOT = path.resolve(HERE, '../../..');
const CONFORMANCE_REL = 'verification/c4/conformance';
const PATHS = {
  existingTestResults: path.join(HERE, 'existing-test-results.json'),
  adapterResults: path.join(HERE, 'adapter-results.json'),
  blockingRules: path.join(HERE, 'blocking-rules.json'),
  runtimeWiring: path.join(HERE, 'runtime-wiring.json'),
  runtimeWiringCheck: path.join(HERE, 'check-runtime-wiring.mjs'),
  mapping: path.join(HERE, 'mapping.json'),
  mappingMd: path.join(HERE, 'mapping.md'),
  reportJson: path.join(HERE, 'conformance-report.json'),
  reportMd: path.join(HERE, 'conformance-report.md'),
  handoffMd: path.join(HERE, 'handoff.md'),
  mappingGen: path.join(HERE, 'gen-conformance-mapping.mjs'),
  reportGen: path.join(HERE, 'gen-conformance-report.mjs'),
  oracleVectors: path.join(REPO_ROOT, 'verification/c4/oracle-vectors'),
};

// Existing C4 Rust integration tests (blocking group; also run by pr-checks.yml).
// `c4_conformance_server_pure` exercises public l2-server pure helpers (warehouse_limits).
const EXISTING_TEST_TARGETS = [
  'c4_parity_vectors',
  'c4_reference_vectors',
  'c4_death_oracle_vectors',
  'c4_damage_modifier_oracle_vectors',
  'c4_world_oracle_vectors',
  'c4_conformance_server_pure',
];

// Local worktree convenience: reuse the sibling main checkout's cargo cache
// when present (linked worktrees live at <repo>/.worktrees/<name>). Absent in
// CI and portable across hosts; CARGO_TARGET_DIR or --target-dir override it.
function localSharedTargetDir() {
  const parts = REPO_ROOT.split(path.sep);
  const wt = parts.indexOf('.worktrees');
  const candidates = [];
  if (wt > 0) {
    const ups = Array(parts.length - wt).fill('..');
    candidates.push(path.resolve(REPO_ROOT, ...ups, 'server', 'target'));
  }
  candidates.push(path.resolve(REPO_ROOT, 'target'));
  return candidates.find((dir) => fs.existsSync(dir)) || null;
}

function rel(file) {
  return path.relative(REPO_ROOT, file);
}

function die(message, code = 2) {
  console.error('ERROR: ' + message);
  process.exit(code);
}

function shellQuote(arg) {
  if (/^[A-Za-z0-9_./:=@+-]+$/.test(arg)) return arg;
  return JSON.stringify(arg);
}

function readJson(file, label) {
  if (!fs.existsSync(file)) die('missing ' + (label || rel(file)));
  try {
    return JSON.parse(fs.readFileSync(file, 'utf8'));
  } catch (err) {
    die('cannot parse ' + (label || rel(file)) + ': ' + err.message);
  }
}

function writeJson(file, value) { fs.writeFileSync(file, JSON.stringify(value, null, 2) + '\n'); }

function tail(text, maxLines = 25) {
  const lines = String(text || '').trimEnd().split(/\r?\n/);
  return lines.slice(Math.max(0, lines.length - maxLines)).join('\n');
}

function printUsage() {
  console.log('Usage: node verification/c4/conformance/run-conformance.mjs [mode] [options]');
  console.log('');
  console.log('Modes: --advisory (default), --write, --check, --blocking');
  console.log('Options: --skip-tests, --skip-adapters, --target-dir <dir>, --help');
  console.log('Exit codes: 0 ok/advisory, 1 check drift or blocking violation, 2 infrastructure/parse error.');
}

function parseArgs(argv) {
  const opts = { check: false, blocking: false, write: false, advisory: false, skipTests: false, skipAdapters: false, targetDir: null, help: false };
  for (let i = 0; i < argv.length; i += 1) {
    const arg = argv[i];
    if (arg === '--check') opts.check = true;
    else if (arg === '--blocking') opts.blocking = true;
    else if (arg === '--write') opts.write = true;
    else if (arg === '--advisory') opts.advisory = true;
    else if (arg === '--skip-tests') opts.skipTests = true;
    else if (arg === '--skip-adapters') opts.skipAdapters = true;
    else if (arg === '--target-dir') {
      const value = argv[i + 1];
      if (!value || value.startsWith('--')) die('--target-dir needs a directory path');
      opts.targetDir = value;
      i += 1;
    } else if (arg === '--help' || arg === '-h') opts.help = true;
    else die('unknown argument: ' + arg);
  }
  if (opts.check && (opts.write || opts.advisory)) die('--check cannot be combined with --write/--advisory');
  if (opts.advisory && opts.blocking) die('--advisory and --blocking are mutually exclusive');
  return opts;
}

function resolveTargetDir(opts) {
  if (opts.targetDir) return path.resolve(REPO_ROOT, opts.targetDir);
  if (process.env.CARGO_TARGET_DIR) return process.env.CARGO_TARGET_DIR;
  const shared = localSharedTargetDir();
  if (shared) return shared;
  return null;
}

function cargoInvocation(opts) {
  const cargo = process.env.CARGO || 'cargo';
  const env = { ...process.env };
  const targetDir = resolveTargetDir(opts);
  if (targetDir) env.CARGO_TARGET_DIR = targetDir;
  return { cargo, env, targetDir };
}

function runCargo(cargoInfo, args) {
  console.log('$ ' + [cargoInfo.cargo, ...args].map(shellQuote).join(' '));
  const result = spawnSync(cargoInfo.cargo, args, {
    cwd: REPO_ROOT,
    env: cargoInfo.env,
    encoding: 'utf8',
    maxBuffer: 128 * 1024 * 1024,
  });
  if (result.error) throw new Error('failed to run ' + cargoInfo.cargo + ': ' + result.error.message);
  return { status: result.status, signal: result.signal, stdout: result.stdout || '', stderr: result.stderr || '' };
}

function runNodeScript(scriptPath, args) {
  console.log('$ node ' + shellQuote(rel(scriptPath)) + (args.length ? ' ' + args.join(' ') : ''));
  const result = spawnSync(process.execPath, [scriptPath, ...args], { cwd: REPO_ROOT, stdio: 'inherit' });
  if (result.error) throw new Error('failed to run ' + rel(scriptPath) + ': ' + result.error.message);
  if (result.signal) throw new Error(rel(scriptPath) + ' terminated by signal ' + result.signal);
  return result.status === null ? 2 : result.status;
}

// Parse plain `cargo test` output while capturing stdout and stderr separately.
// Cargo prints `Running tests/<name>.rs (...)` headers on stderr; each test
// binary prints `running N tests`, `test <name> ... ok|FAILED|ignored` and a
// `test result:` summary on stdout in the same order as the headers.
function parseCargoTestOutput(stdout, stderr) {
  const headers = [];
  const runningLine = /^\s*Running\s+(?:unittests\s+)?(\S+)\s+\(/gm;
  let match;
  while ((match = runningLine.exec(stderr)) !== null) headers.push(match[1]);
  const blocks = [];
  let current = null;
  let inFailures = false;
  const summaryRe = /^test result: (?:ok|FAILED)\. (\d+) passed; (\d+) failed; (\d+) ignored; (\d+) measured; (\d+) filtered out/;
  for (const line of stdout.split(/\r?\n/)) {
    if (inFailures) {
      const summary = summaryRe.exec(line);
      if (summary) {
        current.summary = { passed: Number(summary[1]), failed: Number(summary[2]), ignored: Number(summary[3]), measured: Number(summary[4]), filteredOut: Number(summary[5]) };
        inFailures = false;
      }
      continue;
    }
    const runMatch = /^running (\d+) tests?$/.exec(line);
    if (runMatch) {
      current = { declared: Number(runMatch[1]), tests: [], summary: null };
      blocks.push(current);
      continue;
    }
    if (/^failures:$/.test(line)) { inFailures = true; continue; }
    const testMatch = /^test (.+?) \.\.\. (ok|FAILED|ignored)$/.exec(line);
    if (testMatch && current) {
      const raw = testMatch[2];
      current.tests.push({ name: testMatch[1], status: raw === 'ok' ? 'ok' : raw === 'FAILED' ? 'failed' : 'ignored' });
      continue;
    }
    const summary = summaryRe.exec(line);
    if (summary && current) {
      current.summary = { passed: Number(summary[1]), failed: Number(summary[2]), ignored: Number(summary[3]), measured: Number(summary[4]), filteredOut: Number(summary[5]) };
    }
  }
  if (headers.length === 0 && blocks.length === 0) {
    throw new Error('no cargo test output parsed (compile error or tests did not run)');
  }
  if (headers.length !== blocks.length) {
    throw new Error('cannot align ' + headers.length + ' cargo test binary header(s) with ' + blocks.length + ' test output block(s)');
  }
  const binaries = [];
  for (let i = 0; i < headers.length; i += 1) {
    const rawTarget = headers[i];
    const target = path.isAbsolute(rawTarget) ? path.relative(REPO_ROOT, rawTarget) : rawTarget;
    const block = blocks[i];
    if (!block.summary) {
      throw new Error('test binary ' + target + ' produced no test result summary (crashed or aborted?)');
    }
    if (block.tests.length !== block.declared) {
      throw new Error('test binary ' + target + ' declared ' + block.declared + ' test(s) but ' + block.tests.length + ' were parsed');
    }
    const tests = block.tests.slice().sort((a, b) => (a.name < b.name ? -1 : a.name > b.name ? 1 : 0));
    const pass = tests.filter((t) => t.status === 'ok').length;
    const fail = tests.filter((t) => t.status === 'failed').length;
    const ignored = tests.filter((t) => t.status === 'ignored').length;
    if (block.summary.passed !== pass || block.summary.failed !== fail || block.summary.ignored !== ignored) {
      throw new Error('test binary ' + target + ' parsed counts disagree with cargo summary: parsed ' + pass + '/' + fail + '/' + ignored + ', summary ' + block.summary.passed + '/' + block.summary.failed + '/' + block.summary.ignored);
    }
    const binary = path.basename(target).replace(/\.rs$/, '');
    binaries.push({ binary, target, tests, pass, fail, ignored });
  }
  binaries.sort((a, b) => (a.binary < b.binary ? -1 : a.binary > b.binary ? 1 : 0));
  return binaries;
}

function validateExistingTestResults(doc) {
  if (!doc || typeof doc !== 'object') throw new Error('existing-test-results.json is not a JSON object');
  if (doc.schemaVersion !== 1) throw new Error('existing-test-results.json schemaVersion must be 1');
  if (!Array.isArray(doc.binaries)) throw new Error('existing-test-results.json missing binaries[]');
  if (!doc.totals || typeof doc.totals !== 'object') throw new Error('existing-test-results.json missing totals');
}

function validateAdapterResults(doc) {
  if (!doc || typeof doc !== 'object') throw new Error('adapter-results.json is not a JSON object');
  if (doc.schemaVersion !== 1) throw new Error('adapter-results.json schemaVersion must be 1');
  if (!doc.totals || typeof doc.totals !== 'object') throw new Error('adapter-results.json missing totals');
  if (!Array.isArray(doc.rules)) throw new Error('adapter-results.json missing rules[]');
  if (!Array.isArray(doc.failures)) throw new Error('adapter-results.json missing failures[]');
  if (!Array.isArray(doc.unsupported)) throw new Error('adapter-results.json missing unsupported[]');
}

function runExistingTests(cargoInfo) {
  const args = ['test', '--locked', '-p', 'l2-server'];
  for (const target of EXISTING_TEST_TARGETS) args.push('--test', target);
  const result = runCargo(cargoInfo, args);
  const binaries = parseCargoTestOutput(result.stdout, result.stderr);
  const totals = { binaries: binaries.length, tests: 0, pass: 0, fail: 0, ignored: 0 };
  for (const b of binaries) {
    totals.tests += b.tests.length;
    totals.pass += b.pass;
    totals.fail += b.fail;
    totals.ignored += b.ignored;
  }
  const expected = EXISTING_TEST_TARGETS.map((t) => 'tests/' + t + '.rs');
  const ran = new Set(binaries.map((b) => b.target));
  if (result.status === 0) {
    const missing = expected.filter((t) => !ran.has(t));
    if (missing.length > 0) {
      throw new Error('cargo test exited 0 but expected test binaries did not run: ' + missing.join(', '));
    }
  } else if (totals.fail === 0) {
    throw new Error('cargo test exited with status ' + result.status + ' but no failed test was parsed:' + '\n' + tail(result.stderr));
  }
  return {
    schemaVersion: 1,
    tool: 'run-conformance.mjs',
    description: 'Existing C4 Rust conformance test results (blocking group)',
    command: ['cargo', 'test', '--locked', '-p', 'l2-server', ...EXISTING_TEST_TARGETS.flatMap((t) => ['--test', t])],
    targets: expected,
    binaries,
    totals,
    cargoExitCode: result.status,
  };
}

function runAdapters(cargoInfo) {
  const relOut = CONFORMANCE_REL + '/adapter-results.json';
  const args = ['run', '-q', '--locked', '-p', 'l2-c4-conformance', '--', '--out', relOut];
  const result = runCargo(cargoInfo, args);
  if (result.stdout.trim()) console.log(result.stdout.trim());
  if (result.status !== 0) {
    throw new Error('l2-c4-conformance runner exited with status ' + result.status + ':' + '\n' + tail(result.stderr));
  }
  const full = path.join(REPO_ROOT, relOut);
  if (!fs.existsSync(full)) throw new Error('l2-c4-conformance runner did not write ' + relOut);
  let doc;
  try {
    doc = JSON.parse(fs.readFileSync(full, 'utf8'));
  } catch (err) {
    throw new Error('l2-c4-conformance runner wrote invalid JSON at ' + relOut + ': ' + err.message);
  }
  validateAdapterResults(doc);
  return doc;
}

function main() {
  const opts = parseArgs(process.argv.slice(2));
  if (opts.help) { printUsage(); return; }
  if (!fs.existsSync(PATHS.oracleVectors)) die('missing oracle vectors directory ' + rel(PATHS.oracleVectors));
  const mode = opts.check ? 'check' : opts.blocking ? 'blocking' : opts.write ? 'write' : 'advisory';
  console.log('c4-conformance: mode=' + mode + (opts.skipTests ? ' skip-tests' : '') + (opts.skipAdapters ? ' skip-adapters' : ''));

  if (opts.check) {
    for (const file of [PATHS.mapping, PATHS.adapterResults, PATHS.existingTestResults, PATHS.reportJson, PATHS.reportMd]) {
      if (!fs.existsSync(file)) {
        die('missing ' + rel(file) + '; run `node ' + CONFORMANCE_REL + '/run-conformance.mjs --write` first');
      }
    }
    if (fs.existsSync(PATHS.mappingGen)) {
      const mappingStatus = runNodeScript(PATHS.mappingGen, ['--check']);
      if (mappingStatus !== 0) { console.error('FAIL: mapping drift check failed'); process.exit(mappingStatus === 2 ? 2 : 1); }
    } else {
      console.warn('WARN: gen-conformance-mapping.mjs not present; skipping mapping drift check');
    }
    if (!fs.existsSync(PATHS.reportGen)) die('missing ' + rel(PATHS.reportGen));
    const reportStatus = runNodeScript(PATHS.reportGen, ['--check']);
    if (reportStatus !== 0) { console.error('FAIL: report drift check failed'); process.exit(reportStatus === 2 ? 2 : 1); }
    if (!opts.blocking && fs.existsSync(PATHS.runtimeWiringCheck)) {
      const wiringStatus = runNodeScript(PATHS.runtimeWiringCheck, ['--check']);
      if (wiringStatus !== 0) { console.error('FAIL: runtime wiring check failed'); process.exit(wiringStatus === 2 ? 2 : 1); }
    }
  } else {
    const cargoInfo = cargoInvocation(opts);
    if (cargoInfo.targetDir) console.log('cargo target dir: ' + cargoInfo.targetDir);
    if (opts.skipTests) {
      if (!fs.existsSync(PATHS.existingTestResults)) die('--skip-tests requires existing ' + rel(PATHS.existingTestResults));
      try { validateExistingTestResults(readJson(PATHS.existingTestResults)); } catch (err) { die(err.message); }
      console.log('existing tests: reused ' + rel(PATHS.existingTestResults));
    } else {
      const doc = runExistingTests(cargoInfo);
      writeJson(PATHS.existingTestResults, doc);
      console.log('wrote ' + rel(PATHS.existingTestResults) + ': ' + doc.totals.binaries + ' binaries, ' + doc.totals.tests + ' tests, ' + doc.totals.pass + ' pass, ' + doc.totals.fail + ' fail');
    }
    if (opts.skipAdapters) {
      if (!fs.existsSync(PATHS.adapterResults)) die('--skip-adapters requires existing ' + rel(PATHS.adapterResults));
      try { validateAdapterResults(readJson(PATHS.adapterResults)); } catch (err) { die(err.message); }
      console.log('adapters: reused ' + rel(PATHS.adapterResults));
    } else {
      const doc = runAdapters(cargoInfo);
      const t = doc.totals;
      console.log('wrote ' + rel(PATHS.adapterResults) + ': ' + t.rules + ' rules, ' + t.vectors + ' vectors, ' + t.executed + ' executed, ' + t.pass + ' pass, ' + t.fail + ' fail, ' + t.unsupported + ' unsupported');
    }
    if (fs.existsSync(PATHS.mappingGen)) {
      const mappingStatus = runNodeScript(PATHS.mappingGen, ['--write']);
      if (mappingStatus !== 0) die('gen-conformance-mapping.mjs --write failed with status ' + mappingStatus);
    } else {
      console.warn('WARN: gen-conformance-mapping.mjs not present; using existing mapping.json');
    }
    if (!fs.existsSync(PATHS.reportGen)) die('missing ' + rel(PATHS.reportGen));
    const reportStatus = runNodeScript(PATHS.reportGen, ['--write']);
    if (reportStatus !== 0) die('gen-conformance-report.mjs --write failed with status ' + reportStatus);
  }

  if (opts.blocking) {
    if (!fs.existsSync(PATHS.blockingRules)) die('--blocking requires ' + rel(PATHS.blockingRules));
    const report = readJson(PATHS.reportJson);
    const blocking = report.blocking;
    if (!blocking || typeof blocking !== 'object') die('conformance-report.json has no blocking section; regenerate with gen-conformance-report.mjs --write');
    const violations = Array.isArray(blocking.violations) ? blocking.violations : [];
    const configured = Array.isArray(blocking.rules) ? blocking.rules.length : 0;
    const testsLabel = blocking.existingTestsPass ? 'pass' : 'FAIL';
    console.log(`blocking group: ${configured} rule(s); existing C4 tests ${testsLabel}`);
    if (blocking.status !== 'pass' || violations.length > 0) {
      console.error('BLOCKING: FAIL');
      for (const v of violations) {
        if (typeof v === 'string') console.error('  - ' + v);
        else console.error('  - ' + (v.ruleId || v.scope || 'blocking') + ': ' + (Array.isArray(v.reasons) ? v.reasons.join('; ') : JSON.stringify(v)));
      }
      process.exit(1);
    }
    if (!fs.existsSync(PATHS.runtimeWiringCheck)) die('--blocking requires ' + rel(PATHS.runtimeWiringCheck));
    const selftestStatus = runNodeScript(PATHS.runtimeWiringCheck, ['--selftest']);
    if (selftestStatus !== 0) {
      console.error('BLOCKING: FAIL (runtime wiring selftest failed)');
      process.exit(selftestStatus === 2 ? 2 : 1);
    }
    const wiringStatus = runNodeScript(PATHS.runtimeWiringCheck, ['--check']);
    if (wiringStatus !== 0) {
      console.error('BLOCKING: FAIL (runtime wiring check failed)');
      process.exit(wiringStatus === 2 ? 2 : 1);
    }
    console.log('BLOCKING: PASS');
  }
  if (opts.check) console.log('CHECK: OK (mapping and conformance report are in sync)');
  else if (!opts.blocking) console.log('ADVISORY: artifacts written; vector mismatches and unsupported vectors do not fail this mode');
}

try {
  main();
} catch (err) {
  console.error('ERROR: ' + (err && err.message ? err.message : String(err)));
  process.exit(2);
}
