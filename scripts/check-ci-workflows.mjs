#!/usr/bin/env node
// Repo-local CI workflow consistency lint (Node builtins only; no external YAML
// parser or actionlint dependency needed in CI).
//
// Validates the CI hardening invariants:
//   - single-source toolchain pins: .node-version (Node 22.23.0) matches
//     package.json l2soloRelease.runtimeVersion and launcher.serverRuntimeVersion;
//     Lean 4.36.0, Aeneas nightly-2026.12.11-0a8562f, Charon 3f69bd9f... and
//     Rust stable 1.100.1 / Charon nightly-2026-11-25 are pinned in composites
//     and consistent with verification scripts;
//   - workflows use .github/actions composites instead of direct setup-node /
//     setup-python actions and do not hardcode floating Node '22';
//   - PR workflows serialize runs with concurrency cancel-in-progress: true;
//   - path-filtered PR workflows include .github/actions/**;
//   - every job declares timeout-minutes;
//   - C4/Lean/issue guards are wired: c4-spec runs the stale-reference guard
//     (--check + --selftest), pr-checks runs the issue-token guard with
//     pull-requests: read and the CI lint job, c4-conformance keeps the
//     --check --blocking gate, and lean-verification passes the pinned Charon
//     nightly;
//   - all referenced actions use version tags/SHAs (no @main/@master/@HEAD).
//
// Usage: node scripts/check-ci-workflows.mjs
import fs from 'node:fs';
import path from 'node:path';
import { fileURLToPath } from 'node:url';

const HERE = path.dirname(fileURLToPath(import.meta.url));
const ROOT = path.resolve(HERE, '..');

const errors = [];
const infos = [];

const read = (rel) => fs.readFileSync(path.join(ROOT, rel), 'utf8');
const exists = (rel) => fs.existsSync(path.join(ROOT, rel));

function fail(msg) { errors.push(msg); }
function info(msg) { infos.push(msg); }

// 1. Single-source pins.
if (!exists('.node-version')) {
  fail('missing .node-version (single source for the Node runtime pin)');
} else {
  const nodeVersion = read('.node-version').trim();
  const pkg = JSON.parse(read('package.json'));
  const launcherPkg = JSON.parse(read('launcher/package.json'));
  if (!/^\d+\.\d+\.\d+$/.test(nodeVersion)) fail('.node-version must be an exact x.y.z version, got ' + nodeVersion);
  if (pkg.l2soloRelease?.runtimeVersion !== nodeVersion) {
    fail('package.json l2soloRelease.runtimeVersion (' + pkg.l2soloRelease?.runtimeVersion + ') != .node-version (' + nodeVersion + ')');
  }
  if (launcherPkg.serverRuntimeVersion !== nodeVersion) {
    fail('launcher/package.json serverRuntimeVersion (' + launcherPkg.serverRuntimeVersion + ') != .node-version (' + nodeVersion + ')');
  }
  if (nodeVersion !== '22.23.0') fail('.node-version expected 22.23.0 for this hardening pass, got ' + nodeVersion);
  info('.node-version = ' + nodeVersion + ' (matches package.json + launcher/package.json)');
}

const compositeFiles = [
  '.github/actions/setup-node/action.yml',
  '.github/actions/setup-python/action.yml',
  '.github/actions/setup-lean/action.yml',
  '.github/actions/setup-aeneas/action.yml',
  '.github/actions/setup-rust/action.yml'
];
for (const rel of compositeFiles) {
  if (!exists(rel)) fail('missing composite action ' + rel);
}
const readComposite = (name) => (exists('.github/actions/' + name + '/action.yml') ? read('.github/actions/' + name + '/action.yml') : '');

if (exists('.github/actions/setup-lean/action.yml')) {
  const lean = readComposite('setup-lean');
  if (!/default: '4\.36\.0'/.test(lean)) fail('setup-lean composite must pin Lean default 4.36.0');
  if (!/actions\/cache@v4/.test(lean)) fail('setup-lean composite must cache ~/.elan');
  info('Lean pin: 4.36.0 (composite, cached ~/.elan)');
}
if (exists('.github/actions/setup-aeneas/action.yml')) {
  const aeneas = readComposite('setup-aeneas');
  if (!/default: 'nightly-2026\.12\.11-0a8562f'/.test(aeneas)) fail('setup-aeneas composite must default to Aeneas nightly-2026.12.11-0a8562f');
  if (!/default: '3f69bd9f4c823f77943875ae377a43b7e2c3117a'/.test(aeneas)) fail('setup-aeneas composite must pin Charon commit 3f69bd9f4c823f77943875ae377a43b7e2c3117a');
  if (!/actions\/cache@v4/.test(aeneas)) fail('setup-aeneas composite must cache the pinned toolchain');
  const installer = exists('verification/install-toolchain.sh') ? read('verification/install-toolchain.sh') : '';
  if (!installer.includes('nightly-2026.12.11-0a8562f')) fail('verification/install-toolchain.sh Aeneas default drifted from composite pin');
  if (!installer.includes('3f69bd9f4c823f77943875ae377a43b7e2c3117a')) fail('verification/install-toolchain.sh Charon default drifted from composite pin');
  if (!installer.includes('EXPECTED_CHARON_COMMIT="${EXPECTED_CHARON_COMMIT:-')) fail('install-toolchain.sh must allow EXPECTED_CHARON_COMMIT override from the composite action');
  info('Aeneas pin: nightly-2026.12.11-0a8562f + Charon 3f69bd9f... (composite + install-toolchain.sh)');
}
if (exists('.github/actions/setup-rust/action.yml')) {
  const rust = readComposite('setup-rust');
  if (!/default: '1\.100\.1'/.test(rust)) fail('setup-rust composite must pin stable default 1.100.1');
  if (!/nightly-2026-11-25/.test(rust)) fail('setup-rust composite must document/accept Charon nightly-2026-11-25');
  if (!/Swatinem\/rust-cache@v2/.test(rust)) fail('setup-rust composite must enable Swatinem/rust-cache');
  const pinMatch = rust.match(/default:\s*'([^']+)'/);
  if (pinMatch) {
    const pinned = pinMatch[1];
    if (exists('Cargo.toml')) {
      const rvMatch = read('Cargo.toml').match(/^rust-version\s*=\s*"([^"]+)"/m);
      if (!rvMatch) {
        fail(`Cargo.toml [workspace.package] is missing rust-version (expected ${pinned})`);
      } else if (rvMatch[1] !== pinned) {
        fail(`Cargo.toml [workspace.package] rust-version (${rvMatch[1]}) drifted from setup-rust pin (${pinned})`);
      }
    }
    if (exists('clippy.toml')) {
      const msrvMatch = read('clippy.toml').match(/^msrv\s*=\s*"([^"]+)"/m);
      if (!msrvMatch) {
        fail(`clippy.toml is missing msrv (expected ${pinned})`);
      } else if (msrvMatch[1] !== pinned) {
        fail(`clippy.toml msrv (${msrvMatch[1]}) drifted from setup-rust pin (${pinned})`);
      }
    }
  }
  const extract = exists('verification/aeneas/extract-lean.sh') ? read('verification/aeneas/extract-lean.sh') : '';
  if (!extract.includes('nightly-2026-11-25')) fail('verification/aeneas/extract-lean.sh RUSTUP_TOOLCHAIN default drifted from Charon nightly-2026-11-25');
  info('Rust pin: stable 1.100.1 + Charon nightly-2026-11-25 (composite, rust-cache, Cargo.toml/clippy.toml MSRV)');
}
if (exists('.github/actions/setup-python/action.yml')) {
  const py = readComposite('setup-python');
  if (!/default: '3\.14'/.test(py)) fail('setup-python composite must pin Python 3.14');
  info('Python pin: 3.14 (composite)');
}
if (exists('.github/actions/setup-node/action.yml')) {
  const node = readComposite('setup-node');
  if (!/node-version-file: \.node-version/.test(node)) fail('setup-node composite must read .node-version');
  if (!/actions\/setup-node@v4/.test(node)) fail('setup-node composite must use actions/setup-node@v4');
  info('Node pin: .node-version via setup-node composite');
}

// 2. Workflow checks.
const workflowDir = path.join(ROOT, '.github/workflows');
const workflowFiles = fs.existsSync(workflowDir)
  ? fs.readdirSync(workflowDir).filter((f) => /\.ya?ml$/.test(f)).sort()
  : [];
if (workflowFiles.length === 0) fail('no workflow files found under .github/workflows');
const workflows = {};
for (const file of workflowFiles) workflows[file] = fs.readFileSync(path.join(workflowDir, file), 'utf8');

for (const [file, text] of Object.entries(workflows)) {
  const isPr = /^on:\s*\n(?:.*\n)*?\s{2}pull_request:/m.test(text) || /^on:\s*pull_request:/m.test(text);
  // Action version pin: no branch refs.
  for (const m of text.matchAll(/uses:\s*([^\s#]+)/g)) {
    const ref = m[1];
    if (/@(main|master|HEAD|latest)$/i.test(ref)) fail(file + ': action ref must be a version tag/SHA, got ' + ref);
    if (/^actions\/setup-node@/.test(ref)) fail(file + ': use ./.github/actions/setup-node instead of actions/setup-node directly');
    if (/^actions\/setup-python@/.test(ref)) fail(file + ': use ./.github/actions/setup-python instead of actions/setup-python directly');
  }
  // Explicit node-version only allowed as setup-node composite input (release plan runtime override).
  const lines = text.split(/\r?\n/);
  for (let i = 0; i < lines.length; i += 1) {
    if (/^\s*node-version:/.test(lines[i])) {
      const context = lines.slice(Math.max(0, i - 4), i).join('\n');
      if (!/uses:\s*\.\/\.github\/actions\/setup-node/.test(context)) {
        fail(file + ':' + (i + 1) + ': node-version must not be hardcoded in workflows; use the setup-node composite (.node-version)');
      }
      if (/node-version:\s*['"]?22['"]?\s*$/.test(lines[i])) fail(file + ':' + (i + 1) + ': floating Node 22 pin is forbidden (use .node-version composite)');
    }
  }
  if (isPr) {
    if (!/^concurrency:/m.test(text)) fail(file + ': PR workflow missing concurrency group');
    if (!/cancel-in-progress:\s*true/m.test(text)) fail(file + ': PR workflow must set cancel-in-progress: true');
    if (/^\s{4}paths:/m.test(text)) {
      // Extract the paths block (indented list until a non-list line at same/shallower indent).
      const pathLines = [];
      let inPaths = false;
      let pathIndent = 0;
      for (const line of lines) {
        if (/^\s+paths:\s*$/.test(line)) {
          inPaths = true;
          pathIndent = line.match(/^\s*/)[0].length;
          continue;
        }
        if (inPaths) {
          const indent = line.match(/^\s*/)[0].length;
          if (line.trim().startsWith('- ') && indent > pathIndent) pathLines.push(line.trim());
          else if (line.trim() === '') continue;
          else if (indent <= pathIndent) break;
        }
      }
      if (!pathLines.some((l) => l === "- '.github/actions/**'")) {
        fail(file + ': PR path filter must include .github/actions/** (toolchain-pin changes)');
      }
      if (!pathLines.some((l) => l === "- '.node-version'")) {
        fail(file + ': PR path filter must include .node-version (single-source Node pin)');
      }
    }
    info(file + ': pull_request concurrency + path filter checked');
  }
  // Every job declares timeout-minutes.
  const jobStart = lines.findIndex((l) => /^jobs:\s*$/.test(l));
  if (jobStart === -1) {
    fail(file + ': missing jobs section');
  } else {
    const jobs = [];
    for (let i = jobStart + 1; i < lines.length; i += 1) {
      const m = lines[i].match(/^ {2}([A-Za-z0-9_-]+):\s*$/);
      if (m) jobs.push({ name: m[1], line: i });
    }
    for (let j = 0; j < jobs.length; j += 1) {
      const start = jobs[j].line + 1;
      const end = j + 1 < jobs.length ? jobs[j + 1].line : lines.length;
      const block = lines.slice(start, end).join('\n');
      if (!/^ {4}timeout-minutes:\s*\d+/m.test(block)) fail(file + ': job ' + jobs[j].name + ' is missing timeout-minutes');
    }
    info(file + ': ' + jobs.length + ' job(s) have timeout-minutes');
  }
}

const wf = (name) => workflows[name] || '';
function jobBlock(text, jobName) {
  const lines = text.split(/\r?\n/);
  const start = lines.findIndex((l) => l === '  ' + jobName + ':');
  if (start === -1) return '';
  let end = lines.length;
  for (let i = start + 1; i < lines.length; i += 1) {
    if (/^ {2}[A-Za-z0-9_-]+:\s*$/.test(lines[i])) { end = i; break; }
  }
  return lines.slice(start, end).join('\n');
}
if (Object.keys(workflows).length > 0) {
  // c4-verification guard wiring.
  const c4v = wf('c4-verification.yml');
  if (!c4v) fail('missing c4-verification.yml');
  else {
    for (const needle of [
      'node verification/c4/check-reference-status.mjs --check',
      'node verification/c4/check-reference-status.mjs --selftest',
      'uses: ./.github/actions/setup-lean',
      'uses: ./.github/actions/setup-python',
      'uses: ./.github/actions/setup-node',
      'uses: ./.github/actions/setup-aeneas',
      // C4/Lean coverage required by the CI coverage audit.
      'bash verification/check-proofs.sh c4-spec',
      'bash verification/check-proofs.sh c4-refinement',
      'node verification/c4/gen-oracle-vectors.mjs --check',
      'node verification/c4/gen-crosscutting-catalog.mjs --check',
      'python3 verification/c4/check-citations.py --check',
      'python3 verification/c4/check-jsref-symbols.py --check',
      'python3 verification/c4/check-coverage.py --check',
      'node verification/c4/gen-depth-matrix.mjs --check',
      'python3 verification/c4/check-depth.py --check --strict',
      'python3 verification/c4/check-theorem-audits.py --check',
      'node verification/c4/data-audit/check_item_inventory_integrity.mjs --check'
    ]) {
      if (!c4v.includes(needle)) fail('c4-verification.yml missing required wiring: ' + needle);
    }
    for (const job of ['c4-spec', 'c4-refinement']) {
      const block = jobBlock(c4v, job);
      if (!block) { fail('c4-verification.yml missing job ' + job); continue; }
      if (!/uses: \.\/\.github\/actions\/setup-python/.test(block)) fail('c4-verification.yml job ' + job + ' must set up pinned Python 3.14 (setup-python)');
      if (!/uses: \.\/\.github\/actions\/setup-lean/.test(block)) fail('c4-verification.yml job ' + job + ' must set up pinned Lean 4.36.0 (setup-lean)');
    }
    const specBlock = jobBlock(c4v, 'c4-spec');
    const guardIdx = specBlock.indexOf('check-reference-status.mjs --check');
    const leanIdx = specBlock.indexOf('verification/check-proofs.sh c4-spec');
    const nodeSetupIdx = specBlock.indexOf('uses: ./.github/actions/setup-node');
    const pySetupIdx = specBlock.indexOf('uses: ./.github/actions/setup-python');
    const leanSetupIdx = specBlock.indexOf('uses: ./.github/actions/setup-lean');
    if (guardIdx === -1 || leanIdx === -1 || guardIdx > leanIdx) fail('c4-verification.yml should run the stale-reference guard before the c4-spec Lean build (fail fast)');
    if (nodeSetupIdx === -1 || pySetupIdx === -1 || leanSetupIdx === -1 || guardIdx < nodeSetupIdx || guardIdx > pySetupIdx || guardIdx > leanSetupIdx) {
      fail('c4-verification.yml c4-spec should run the Node-only stale-reference guard after setup-node and before setup-python/setup-lean (fail fast)');
    }
    if (!/fetch-depth:\s*0/.test(c4v)) fail('c4-verification.yml must keep fetch-depth: 0');
    info('c4-verification.yml: stale-reference guard (--check + --selftest) wired into c4-spec after setup-node and before setup-python/setup-lean/Lean build; full C4 check list + strict depth covered');
  }
  // pr-checks: Rust/smoke gates + CI workflow lint; the lightweight issue-token guard
  // moved to issue-token-guard.yml so PR body edits do not re-run the expensive Rust tests.
  const pr = wf('pr-checks.yml');
  if (!pr) fail('missing pr-checks.yml');
  else {
    for (const needle of [
      'node scripts/check-ci-workflows.mjs',
      'ci-lint:'
    ]) {
      if (!pr.includes(needle)) fail('pr-checks.yml missing required wiring: ' + needle.replace(/\\/g, '\\'));
    }
    if (pr.includes('issue-token-guard:') || pr.includes('check-pr-issue-tokens.js')) {
      fail('pr-checks.yml must not run the issue-token guard; it lives in issue-token-guard.yml so PR body edits do not re-run Rust tests');
    }
    if (pr.includes('verify-base-c4.mjs')) {
      fail('pr-checks.yml must not reference legacy verify-base-c4.mjs; use l2-base-c4-verifier -- --selftest');
    }
    for (const deletedSmoke of [
      'scripts/live-exp-smoke.js',
      'scripts/live-party-trade-smoke.js',
      'scripts/live-no-bots-smoke.js',
      'scripts/live-death-quest-smoke.js',
      'scripts/live-echelon2-smoke.js',
      'scripts/live-c4-e2e-suite.js',
      'scripts/live-npc-dialog-oracle.js'
    ]) {
      if (pr.includes(deletedSmoke)) {
        fail('pr-checks.yml must not reference deleted legacy smoke ' + deletedSmoke + '; use l2-base-c4-verifier --ci-smoke');
      }
    }
    for (const job of ['rust-workspace-tests', 'rust-base-game', 'rust-live-smokes', 'ci-lint']) {
      if (!jobBlock(pr, job)) fail('pr-checks.yml missing required parallel job: ' + job);
    }
    const wsBlock = jobBlock(pr, 'rust-workspace-tests') || '';
    if (!wsBlock.includes('fetch-depth: 0')) {
      fail('pr-checks.yml rust-workspace-tests must set fetch-depth: 0 for --clippy-diff base ref resolution');
    }
    const prNonComment = pr.split(/\r?\n/).filter((l) => !/^\s*#/.test(l)).join('\n');
    for (const needle of [
      'rustup component add clippy',
      'cargo test --workspace --locked',
      'cargo test -p l2-server --no-default-features --lib --bins --tests --locked',
      'cargo tree -p l2-server --no-default-features --locked',
      'cargo tree -p l2-base-c4-verifier --locked',
      'l2-base-c4-verifier -- --selftest',
      'l2-base-c4-verifier -- --ci-guard',
      'l2-base-c4-verifier -- --clippy-diff',
      'l2-base-c4-verifier --ci-smoke --binary target/release/l2-server --suite exp',
      'l2-base-c4-verifier --ci-smoke --binary target/release/l2-server --suite party-trade',
      'l2-base-c4-verifier --ci-smoke --binary target/release/l2-server --suite no-bots',
      'node scripts/check-syntax.js',
      'node scripts/check-tables.js --strict',
      'Live TCP EXP smoke',
      'Live TCP party and trade smoke',
      'Live TCP no-bots player-core smoke'
    ]) {
      if (!prNonComment.includes(needle)) fail('pr-checks.yml missing required test gate: ' + needle);
    }
    info('pr-checks.yml: 4 parallel jobs (workspace-tests + base-game + live-smokes + ci-lint) & Rust static/clippy guards wired');
  }
  // Lightweight issue-token guard workflow (also triggered on PR body edits).
  const ig = wf('issue-token-guard.yml');
  if (!ig) fail('missing issue-token-guard.yml');
  else {
    for (const needle of [
      'issue-token-guard:',
      'contents: read',
      'pull-requests: read',
      'node scripts/check-pr-issue-tokens.js --selftest',
      'scripts/check-pr-issue-tokens.js',
      '--event-file "$GITHUB_EVENT_PATH"',
      '--commits-file "$RUNNER_TEMP/pr-tokens/commits.json"',
      'gh api --paginate --slurp',
      'uses: ./.github/actions/setup-node',
      'workflow_dispatch:'
    ]) {
      if (!ig.includes(needle)) fail('issue-token-guard.yml missing required wiring: ' + needle);
    }
    const typesMatch = ig.match(/types:\s*\[([^\]]*)\]/);
    if (!typesMatch) {
      fail('issue-token-guard.yml must declare pull_request types including opened, synchronize, reopened, edited');
    } else {
      const types = typesMatch[1].split(',').map((t) => t.trim());
      for (const t of ['opened', 'synchronize', 'reopened', 'edited']) {
        if (!types.includes(t)) fail('issue-token-guard.yml pull_request types missing ' + t + ' (edited is required so PR body edits re-run the guard)');
      }
    }
    if (!/if: github\.event_name == 'pull_request'/.test(ig)) fail('issue-token-guard.yml job must be gated to pull_request events');
    const guardJob = jobBlock(ig, 'issue-token-guard');
    if (!/permissions:[\s\S]*?pull-requests:\s*read/.test(guardJob)) fail('issue-token-guard.yml job must grant pull-requests: read for the commits API');
    if (!/timeout-minutes:\s*5\b/.test(guardJob)) fail('issue-token-guard.yml job timeout-minutes must be 5');
    if (!/cancel-in-progress:\s*true/.test(ig)) fail('issue-token-guard.yml must set cancel-in-progress: true');
    info('issue-token-guard.yml: lightweight guard on opened/synchronize/reopened/edited (event payload + commits API, pull-requests: read, concurrency) wired');
  }
  // c4-conformance keeps blocking gate + rust/node composites.
  const c4c = wf('c4-conformance.yml');
  if (!c4c) fail('missing c4-conformance.yml');
  else {
    if (!c4c.includes('run-conformance.mjs --check --blocking')) fail('c4-conformance.yml must keep --check --blocking gate');
    for (const needle of ['run-conformance.mjs --advisory', 'cargo build --locked -p l2-c4-conformance']) {
      if (!c4c.includes(needle)) fail('c4-conformance.yml missing required pipeline step: ' + needle);
    }
    if (!c4c.includes('uses: ./.github/actions/setup-rust')) fail('c4-conformance.yml must use setup-rust composite');
    if (!c4c.includes('uses: ./.github/actions/setup-node')) fail('c4-conformance.yml must use setup-node composite');
    if (!/fetch-depth:\s*0/.test(c4c)) fail('c4-conformance.yml must keep fetch-depth: 0');
    info('c4-conformance.yml: blocking gate + composites preserved');
  }
  // lean-verification pinned nightly + composites.
  const lv = wf('lean-verification.yml');
  if (!lv) fail('missing lean-verification.yml');
  else {
    for (const needle of [
      'uses: ./.github/actions/setup-node',
      'uses: ./.github/actions/setup-python',
      'uses: ./.github/actions/setup-rust',
      'uses: ./.github/actions/setup-aeneas',
      'uses: ./.github/actions/setup-lean',
      'nightly: nightly-2026-11-25',
      // Lean verification coverage required by the CI coverage audit (all 8 verified pairs).
      'bash verification/aeneas/verify.sh',
      'node verification/aeneas/gen-js-vectors.mjs --check',
      'python3 verification/c4/check-theorem-audits.py --check',
      'Static sorry/admit scan (all 8 Lean crates)'
    ]) {
      if (!lv.includes(needle)) fail('lean-verification.yml missing required wiring: ' + needle);
    }
    const nightlyCount = (lv.match(/nightly: nightly-2026-11-25/g) || []).length;
    if (nightlyCount < 2) fail('lean-verification.yml must pass the pinned Charon nightly to both lean-proofs and promoted-lean-proofs');
    if ((lv.match(/uses: \.\/\.github\/actions\/setup-python/g) || []).length < 3) fail('lean-verification.yml must use setup-python in all 3 jobs (progression-core + lean-proofs + promoted-lean-proofs)');
    if ((lv.match(/uses: \.\/\.github\/actions\/setup-rust/g) || []).length < 3) fail('lean-verification.yml must use setup-rust in progression-core, lean-proofs and promoted-lean-proofs');
    if ((lv.match(/uses: \.\/\.github\/actions\/setup-aeneas/g) || []).length < 2) fail('lean-verification.yml must use setup-aeneas in lean-proofs and promoted-lean-proofs');
    if ((lv.match(/uses: \.\/\.github\/actions\/setup-lean/g) || []).length < 2) fail('lean-verification.yml must use setup-lean in lean-proofs and promoted-lean-proofs');
    for (const job of ['progression-core', 'lean-proofs', 'promoted-lean-proofs']) {
      const block = jobBlock(lv, job);
      if (!block) { fail('lean-verification.yml missing job ' + job); continue; }
      if (!/uses: \.\/\.github\/actions\/setup-python/.test(block)) {
        fail('lean-verification.yml job ' + job + ' must set up pinned Python 3.14 (setup-python); verify.sh/check-proofs.sh call check-theorem-audits.py');
      }
    }
    for (const job of ['lean-proofs', 'promoted-lean-proofs']) {
      const block = jobBlock(lv, job);
      const pyIdx = block.indexOf('uses: ./.github/actions/setup-python');
      const verifyIdx = block.indexOf('bash verification/aeneas/verify.sh');
      if (pyIdx === -1 || verifyIdx === -1 || pyIdx > verifyIdx) {
        fail('lean-verification.yml job ' + job + ' must set up Python before running verify.sh');
      }
      if (!/uses: \.\/\.github\/actions\/setup-lean/.test(block)) fail('lean-verification.yml job ' + job + ' must set up Lean 4.36.0');
      if (!/uses: \.\/\.github\/actions\/setup-aeneas/.test(block)) fail('lean-verification.yml job ' + job + ' must set up pinned Aeneas/Charon');
      if (!/uses: \.\/\.github\/actions\/setup-rust/.test(block)) fail('lean-verification.yml job ' + job + ' must set up pinned Rust + Charon nightly');
    }
    if (/rustup toolchain install stable|if ! \(rustc -vV/.test(lv)) fail('lean-verification.yml must not install floating stable Rust; use setup-rust composite');
    info('lean-verification.yml: all 3 jobs use pinned Python 3.14; pinned stable + Charon nightly + Lean/Aeneas composites; all 8 verified pairs (extraction drift + proofs + axiom audits + sorry scan) covered');
  }
  // launcher/release composites.
  const launcher = wf('launcher.yml');
  if (!launcher) fail('missing launcher.yml');
  else {
    if (!launcher.includes('uses: ./.github/actions/setup-node')) fail('launcher.yml must use setup-node composite');
    if (!/cache:\s*'true'/.test(launcher)) fail('launcher.yml should enable npm cache via setup-node composite');
    const launcherNonComment = launcher.split(/\r?\n/).filter((l) => !/^\s*#/.test(l)).join('\n');
    if (launcherNonComment.includes('crates/')) {
      fail('launcher.yml does not install Rust or read crates/**; do not trigger 3-OS Electron builds on Rust crate commits');
    }
    if (!launcherNonComment.includes('macos-15-intel')) {
      fail('launcher.yml must target macos-15-intel (x64 pool, matching release.yml) to avoid GitHub hosted macOS arm64 runner acquisition drops');
    }
    info('launcher.yml: Node pin composite + npm cache + crates-free triggers + macos-15-intel pool');
  }
  const rel = wf('release.yml');
  if (!rel) fail('missing release.yml');
  else {
    if (!rel.includes('uses: ./.github/actions/setup-rust')) fail('release.yml must use setup-rust composite');
    if (!rel.includes('uses: ./.github/actions/setup-node')) fail('release.yml must use setup-node composite');
    if (!/cancel-in-progress:\s*false/.test(rel)) fail('release.yml must keep cancel-in-progress: false');
    info('release.yml: pinned Node/Rust composites + release concurrency preserved');
  }
}

for (const i of infos) console.log('info: ' + i);
if (errors.length > 0) {
  console.error('FAIL: CI workflow consistency lint found ' + errors.length + ' issue(s):');
  for (const e of errors) console.error('  - ' + e);
  process.exit(1);
}
console.log('OK: CI workflow consistency lint passed (' + workflowFiles.length + ' workflows, ' + compositeFiles.length + ' composites, single-source pins verified)');
