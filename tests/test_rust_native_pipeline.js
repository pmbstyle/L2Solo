'use strict';

const assert = require('node:assert/strict');
const fs = require('node:fs');
const os = require('node:os');
const path = require('node:path');
const { Worker } = require('node:worker_threads');

const NativeAddon = require('../src/NativeAddon');
const buildNativeMod = require('../scripts/build-native');
const ensureNativeMod = require('../scripts/ensure-native');

const ROOT = path.resolve(__dirname, '..');

function writeFile(filePath, content) {
    fs.mkdirSync(path.dirname(filePath), { recursive: true });
    fs.writeFileSync(filePath, content);
}

async function runWorkerPurityCheck() {
    const workerModules = [
        path.join(ROOT, 'src', 'NativeAddon.js'),
        path.join(ROOT, 'src', 'GameServer', 'Bot', 'Economy', 'WishNetworkNative.js'),
        path.join(ROOT, 'src', 'GameServer', 'Bot', 'Population', 'ColdCombatProfileNative.js'),
        path.join(ROOT, 'src', 'GameServer', 'Bot', 'AI', 'BotTargetMatchupNative.js'),
        path.join(ROOT, 'src', 'GameServer', 'Bot', 'AI', 'BotCombatUtilityNative.js'),
        path.join(ROOT, 'src', 'GameServer', 'Bot', 'AI', 'GearAcquisitionPlannerNative.js'),
        path.join(ROOT, 'src', 'GameServer', 'Geodata', 'GeodataEngineNative.js'),
        path.join(ROOT, 'src', 'GameServer', 'C4RulesNative.js'),
        path.join(ROOT, 'src', 'GameServer', 'EconomyNative.js'),
        path.join(ROOT, 'src', 'GameServer', 'World', 'SpatialNative.js'),
        path.join(ROOT, 'src', 'GameServer', 'Bot', 'AI', 'SpotEvalNative.js'),
        path.join(ROOT, 'src', 'GameServer', 'Bot', 'Travel', 'TownWaysNative.js'),
        path.join(ROOT, 'src', 'GameServer', 'Bot', 'Travel', 'TownWays.js'),
        path.join(ROOT, 'src', 'PersistNative.js'),
        path.join(ROOT, 'src', 'C4ProtocolNative.js'),
        path.join(ROOT, 'src', 'NetTokioNative.js'),
        path.join(ROOT, 'src', 'GameServer', 'World', 'HotWorldNative.js'),
        path.join(ROOT, 'src', 'GameServer', 'WorldDataNative.js'),
        path.join(ROOT, 'src', 'QuestNative.js')
    ];
    const loadedModules = await new Promise((resolve, reject) => {
        const worker = new Worker(
            `const { parentPort, workerData } = require('node:worker_threads');
             for (const p of workerData.modPaths) require(p);
             parentPort.postMessage(Object.keys(require.cache));`,
            { eval: true, workerData: { modPaths: workerModules } }
        );
        worker.on('message', resolve);
        worker.on('error', reject);
        worker.on('exit', (code) => {
            if (code !== 0) reject(new Error(`Worker exited with code ${code}`));
        });
    });

    // Positive control: all native adapter modules + NativeAddon loaded in the worker.
    for (const basename of [
        'NativeAddon.js',
        'WishNetworkNative.js',
        'ColdCombatProfileNative.js',
        'BotTargetMatchupNative.js',
        'BotCombatUtilityNative.js',
        'GearAcquisitionPlannerNative.js',
        'GeodataEngineNative.js',
        'C4RulesNative.js',
        'EconomyNative.js',
        'SpatialNative.js',
        'SpotEvalNative.js',
        'TownWaysNative.js',
        'TownWays.js',
        'PersistNative.js',
        'C4ProtocolNative.js',
        'NetTokioNative.js',
        'HotWorldNative.js',
        'WorldDataNative.js',
        'QuestNative.js'
    ]) {
        assert.ok(
            loadedModules.some((entry) => entry.endsWith(path.sep + basename) || entry.endsWith('/' + basename)),
            `Worker purity check must observe ${basename} in require.cache`
        );
    }

    // Negative control: zero forbidden main-only server modules loaded.
    const forbidden = ['Database.js', 'Network.js', 'World.js', 'BotManager.js', 'Global.js'];
    const hits = loadedModules.filter((entry) => forbidden.some((name) => entry.endsWith(path.sep + name) || entry.endsWith('/' + name)));
    assert.deepEqual(hits, [], `Native adapters must remain worker-safe; loaded forbidden modules: ${hits.join(', ')}`);
}

function testCandidateOrderAndFallback(tmpRoot) {
    const abi = NativeAddon.EXPECTED_ABI;
    const platform = 'linux';
    const arch = 'x64';
    const expected = NativeAddon.candidatePaths({ rootDir: tmpRoot, platform, arch });
    assert.deepEqual(expected, [
        path.join(tmpRoot, 'src', 'native', 'l2_napi.linux-x64.node'),
        path.join(tmpRoot, 'crates', 'l2-napi', 'l2_napi.linux-x64.node'),
        path.join(tmpRoot, 'src', 'native', 'l2_napi.node'),
        path.join(tmpRoot, 'crates', 'l2-napi', 'l2_napi.node')
    ]);

    for (const file of expected) writeFile(file, 'placeholder');

    const stubA = { tag: 'src-native', nativeAbiVersion: () => abi, NativeWishGraph: () => {} };
    const stubB = { tag: 'crates-legacy', nativeAbiVersion: () => abi, NativeWishGraph: () => {}, ExtraSym: () => {} };

    // Positive control: src/native wins over legacy crates/l2-napi.
    const first = NativeAddon.loadAddon(abi, ['NativeWishGraph'], {
        rootDir: tmpRoot,
        platform,
        arch,
        loader: (p) => (p === expected[0] ? stubA : stubB)
    });
    assert.equal(first, stubA);
    assert.equal(NativeAddon.resolvedPath(abi, ['NativeWishGraph'], {
        rootDir: tmpRoot,
        platform,
        arch,
        loader: (p) => (p === expected[0] ? stubA : stubB)
    }), expected[0]);

    // Negative control 1: ABI mismatch on candidate 0 falls through to candidate 1.
    const wrongAbi = NativeAddon.loadAddon(abi, ['NativeWishGraph'], {
        rootDir: tmpRoot,
        platform,
        arch,
        loader: (p) => (p === expected[0] ? { nativeAbiVersion: () => abi - 1, NativeWishGraph: () => {} } : stubB)
    });
    assert.equal(wrongAbi, stubB);

    // Negative control 2: missing required export on candidate 0 falls through to candidate 1.
    const missingExport = NativeAddon.loadAddon(abi, ['NativeWishGraph', 'ExtraSym'], {
        rootDir: tmpRoot,
        platform,
        arch,
        loader: (p) => (p === expected[0] ? stubA : stubB)
    });
    assert.equal(missingExport, stubB);

    // Negative control 3: load throw on candidate 0 falls through to candidate 1.
    const throwFirst = NativeAddon.loadAddon(abi, ['NativeWishGraph'], {
        rootDir: tmpRoot,
        platform,
        arch,
        loader: (p) => {
            if (p === expected[0]) throw new Error('simulated dlopen error');
            return stubB;
        }
    });
    assert.equal(throwFirst, stubB);

    // Positive control for requireAddon + negative controls for missing/invalid ABI.
    const requiredOk = NativeAddon.requireAddon(['NativeWishGraph'], {
        rootDir: tmpRoot,
        platform,
        arch,
        expectedAbi: abi,
        loader: (p) => (p === expected[0] ? stubA : stubB)
    });
    assert.equal(requiredOk, stubA);

    const none = NativeAddon.loadAddon(99, ['NativeWishGraph'], {
        rootDir: tmpRoot,
        platform,
        arch,
        loader: () => stubA
    });
    assert.equal(none, null);
    assert.throws(
        () => NativeAddon.requireAddon(['NativeWishGraph'], {
            rootDir: tmpRoot,
            platform,
            arch,
            expectedAbi: 99,
            loader: () => stubA
        }),
        /npm run build:native/
    );
    assert.throws(
        () => NativeAddon.requireAddon(['NativeWishGraph'], {
            rootDir: tmpRoot,
            platform,
            arch,
            expectedAbi: Number.NaN,
            loader: () => stubA
        }),
        /npm run build:native/
    );
    assert.throws(
        () => NativeAddon.requireAddon(['NativeWishGraph'], {
            rootDir: tmpRoot,
            platform,
            arch,
            expectedAbi: 1.5,
            loader: () => stubA
        }),
        /npm run build:native/
    );
    assert.throws(
        () => NativeAddon.requireAddon(['NativeWishGraph'], {
            candidates: ['/nonexistent/custom_addon.node'],
            expectedAbi: abi,
            loader: () => stubA
        }),
        /\/nonexistent\/custom_addon\.node/
    );
    const missingRequiredLoader = NativeAddon.createRequiredLoader(['NativeNonExistent'], 9999);
    assert.throws(() => missingRequiredLoader(), /npm run build:native/);

    // Default cache + createLoader + resetCache() behavior.
    const missLoader = NativeAddon.createLoader(9999, ['NativeNonExistent']);
    assert.equal(missLoader(), null);
    assert.equal(missLoader(), null);
    NativeAddon.resetCache();
    assert.equal(missLoader(), null);
}

function testBuildHelpers(tmpRoot) {
    const repoAbi = buildNativeMod.expectedAbiFromSource(ROOT);
    assert.equal(repoAbi, NativeAddon.EXPECTED_ABI, 'Rust native_abi_version() must match NativeAddon.EXPECTED_ABI');
    assert.equal(buildNativeMod.resolveExpectedAbi(ROOT), NativeAddon.EXPECTED_ABI);

    // Packaged root (no crates/) falls back to NativeAddon.EXPECTED_ABI.
    const emptyRoot = path.join(tmpRoot, 'packaged-no-crates');
    fs.mkdirSync(emptyRoot, { recursive: true });
    assert.equal(buildNativeMod.expectedAbiFromSource(emptyRoot), null);
    assert.equal(buildNativeMod.resolveExpectedAbi(emptyRoot), NativeAddon.EXPECTED_ABI);

    // Negative control: Rust vs JS ABI drift must throw.
    const driftRoot = path.join(tmpRoot, 'abi-drift');
    writeFile(path.join(driftRoot, 'crates', 'l2-napi', 'src', 'lib.rs'), 'pub fn native_abi_version() -> u32 { 99 }\n');
    assert.throws(() => buildNativeMod.resolveExpectedAbi(driftRoot, NativeAddon.EXPECTED_ABI), /Native ABI drift/);

    // Fingerprint determinism, sensitivity to .rs/.cargo/toolchain changes, insensitivity to .lean files.
    const wsRoot = path.join(tmpRoot, 'ws');
    writeFile(path.join(wsRoot, 'Cargo.toml'), '[workspace]\n');
    writeFile(path.join(wsRoot, 'Cargo.lock'), 'version = 3\n');
    writeFile(path.join(wsRoot, 'crates', 'l2-napi', 'Cargo.toml'), '[package]\nname = "l2-napi"\n');
    writeFile(path.join(wsRoot, 'crates', 'l2-napi', 'src', 'lib.rs'), `pub fn native_abi_version() -> u32 { ${NativeAddon.EXPECTED_ABI} }\n`);
    writeFile(path.join(wsRoot, 'crates', 'l2-wish-lean', 'Proofs.lean'), '-- lean proof\n');

    const fp1 = buildNativeMod.rustSourceFingerprint(wsRoot, { platform: 'linux', arch: 'x64' });
    const fp2 = buildNativeMod.rustSourceFingerprint(wsRoot, { platform: 'linux', arch: 'x64' });
    assert.equal(fp1, fp2);
    assert.match(fp1, /^[a-f0-9]{64}$/);

    // Editing a Lean file (non-Cargo crate) must not trigger Rust rebuild.
    writeFile(path.join(wsRoot, 'crates', 'l2-wish-lean', 'Proofs.lean'), '-- lean proof updated\n');
    assert.equal(buildNativeMod.rustSourceFingerprint(wsRoot, { platform: 'linux', arch: 'x64' }), fp1);

    // Adding .cargo/config.toml must invalidate the fingerprint.
    writeFile(path.join(wsRoot, '.cargo', 'config.toml'), '[build]\n');
    const fpCargo = buildNativeMod.rustSourceFingerprint(wsRoot, { platform: 'linux', arch: 'x64' });
    assert.notEqual(fpCargo, fp1);

    // Editing a Rust file must invalidate the fingerprint.
    writeFile(
        path.join(wsRoot, 'crates', 'l2-napi', 'src', 'lib.rs'),
        `pub fn native_abi_version() -> u32 { ${NativeAddon.EXPECTED_ABI} }\n// edit\n`
    );
    const fp3 = buildNativeMod.rustSourceFingerprint(wsRoot, { platform: 'linux', arch: 'x64' });
    assert.notEqual(fp3, fpCargo);

    // Target triple resolution (explicit, CARGO_BUILD_TARGET env, and negative control).
    assert.equal(buildNativeMod.resolveTarget('x86_64-unknown-linux-gnu').nodeFilename, 'l2_napi.linux-x64.node');
    assert.equal(buildNativeMod.resolveTarget('x86_64-pc-windows-msvc').artifactName, 'l2_napi.dll');
    assert.equal(buildNativeMod.resolveTarget('x86_64-apple-darwin').artifactName, 'libl2_napi.dylib');
    assert.equal(buildNativeMod.resolveTarget('aarch64-apple-darwin').nodeFilename, 'l2_napi.darwin-arm64.node');
    assert.throws(() => buildNativeMod.resolveTarget('wasm32-unknown-unknown'), /Unsupported --target/);

    const prevCargoTarget = process.env.CARGO_BUILD_TARGET;
    try {
        process.env.CARGO_BUILD_TARGET = 'aarch64-apple-darwin';
        const envResolved = buildNativeMod.resolveTarget();
        assert.equal(envResolved.targetTriple, 'aarch64-apple-darwin');
        assert.equal(envResolved.explicitCargoTarget, false);
        assert.equal(envResolved.nodeFilename, 'l2_napi.darwin-arm64.node');
    } finally {
        if (prevCargoTarget === undefined) delete process.env.CARGO_BUILD_TARGET;
        else process.env.CARGO_BUILD_TARGET = prevCargoTarget;
    }

    // Probe negative controls on missing, empty, and corrupt binaries.
    assert.equal(buildNativeMod.probeNativeBinary(path.join(tmpRoot, 'missing.node'), NativeAddon.EXPECTED_ABI).ok, false);
    const emptyBin = path.join(tmpRoot, 'empty.node');
    writeFile(emptyBin, '');
    assert.equal(buildNativeMod.probeNativeBinary(emptyBin, NativeAddon.EXPECTED_ABI).ok, false);
    const corruptBin = path.join(tmpRoot, 'corrupt.node');
    writeFile(corruptBin, 'not a native shared library');
    assert.equal(buildNativeMod.probeNativeBinary(corruptBin, NativeAddon.EXPECTED_ABI).ok, false);
}

function testEnsureNativeMatrix(tmpRoot) {
    const abi = NativeAddon.EXPECTED_ABI;

    // Argument parsing positive + negative controls.
    assert.deepEqual(ensureNativeMod.parseArgs(['--required', '--quiet']), {
        required: true, check: false, force: false, quiet: true, outDir: null
    });
    assert.throws(() => ensureNativeMod.parseArgs(['--check', '--force']), /cannot be combined/);
    assert.throws(() => ensureNativeMod.parseArgs(['--unknown-flag']), /Unknown argument/);

    const wsRoot = path.join(tmpRoot, 'ensure-ws');
    writeFile(path.join(wsRoot, 'Cargo.toml'), '[workspace]\n');
    writeFile(path.join(wsRoot, 'crates', 'l2-napi', 'Cargo.toml'), '[package]\nname = "l2-napi"\n');
    writeFile(path.join(wsRoot, 'crates', 'l2-napi', 'src', 'lib.rs'), `pub fn native_abi_version() -> u32 { ${abi} }\n`);

    const binPath = path.join(wsRoot, 'src', 'native', NativeAddon.binaryFilename('linux', 'x64'));
    const stampPath = path.join(wsRoot, 'src', 'native', NativeAddon.stampFilename('linux', 'x64'));
    const validFp = buildNativeMod.rustSourceFingerprint(wsRoot, { platform: 'linux', arch: 'x64' });
    const noop = () => {};
    let lastExpectedAbi = undefined;
    const okProbe = (_path, expected) => {
        lastExpectedAbi = expected;
        return { ok: expected === abi, abi, reason: expected === abi ? null : 'mismatch' };
    };
    let buildCalls = 0;
    const fakeBuild = ({ outDir }) => {
        buildCalls++;
        const dest = path.join(outDir, NativeAddon.binaryFilename('linux', 'x64'));
        writeFile(dest, 'built-binary');
        return { destPath: dest, abi };
    };

    // 1. Rust vs JS ABI drift fails loudly.
    const driftRes = ensureNativeMod.ensureNative({
        root: wsRoot, jsExpectedAbi: abi + 1, platform: 'linux', arch: 'x64',
        probeFn: okProbe, buildFn: fakeBuild, log: noop, errorLog: noop
    });
    assert.equal(driftRes.ok, false);
    assert.match(driftRes.reason, /Native ABI drift/);

    // 2. Missing binary: --check fails without invoking buildFn.
    const missingCheck = ensureNativeMod.ensureNative({
        root: wsRoot, check: true, platform: 'linux', arch: 'x64',
        probeFn: okProbe, buildFn: fakeBuild, log: noop, errorLog: noop
    });
    assert.equal(missingCheck.ok, false);
    assert.equal(buildCalls, 0);

    // 3. Missing binary + no cargo fails with actionable build hint (no pure-JS fallback).
    const errors = [];
    const noCargo = ensureNativeMod.ensureNative({
        root: wsRoot, platform: 'linux', arch: 'x64',
        hasCargoFn: () => false, probeFn: okProbe, buildFn: fakeBuild,
        log: noop, errorLog: (msg) => errors.push(msg)
    });
    assert.equal(noCargo.ok, false);
    assert.equal(noCargo.status, 'failed');
    assert.match(errors.at(-1), /npm run build:native/);

    // 4. Binary present without stamp: --check --required validates ABI against NativeAddon.EXPECTED_ABI.
    writeFile(binPath, 'ci-artifact');
    const ciArtifactCheck = ensureNativeMod.ensureNative({
        root: wsRoot, check: true, required: true, platform: 'linux', arch: 'x64',
        probeFn: okProbe, buildFn: fakeBuild, log: noop, errorLog: noop
    });
    assert.equal(ciArtifactCheck.ok, true);
    assert.equal(ciArtifactCheck.status, 'ready');
    assert.equal(ciArtifactCheck.abi, abi);
    assert.equal(lastExpectedAbi, abi);
    assert.equal(buildCalls, 0);

    // 5. Matching stamp: instant ready, zero rebuild even when cargo is absent.
    writeFile(stampPath, `${validFp}\n`);
    const freshReady = ensureNativeMod.ensureNative({
        root: wsRoot, check: true, required: true, platform: 'linux', arch: 'x64',
        hasCargoFn: () => false, probeFn: okProbe, buildFn: fakeBuild, log: noop, errorLog: noop
    });
    assert.equal(freshReady.ok, true);
    assert.equal(freshReady.status, 'ready');
    assert.equal(buildCalls, 0);

    // 6. Stale stamp: --check fails read-only; missing cargo removes stale artifacts and fails cleanly.
    writeFile(stampPath, '0'.repeat(64) + '\n');
    const staleCheck = ensureNativeMod.ensureNative({
        root: wsRoot, check: true, platform: 'linux', arch: 'x64',
        probeFn: okProbe, buildFn: fakeBuild, log: noop, errorLog: noop
    });
    assert.equal(staleCheck.ok, false);
    assert.match(staleCheck.reason, /stale stamp/);
    assert.equal(fs.existsSync(binPath), true, '--check must remain strictly read-only');

    const staleNoCargo = ensureNativeMod.ensureNative({
        root: wsRoot, platform: 'linux', arch: 'x64',
        hasCargoFn: () => false, probeFn: okProbe, buildFn: fakeBuild, log: noop, errorLog: noop
    });
    assert.equal(staleNoCargo.ok, false);
    assert.equal(staleNoCargo.status, 'failed');
    assert.equal(fs.existsSync(binPath), false, 'stale binary must be removed when cargo is unavailable');
    assert.equal(fs.existsSync(stampPath), false, 'stale stamp must be removed alongside stale binary');

    // 7. Stale stamp with cargo available triggers rebuild.
    writeFile(binPath, 'old-binary');
    writeFile(stampPath, '0'.repeat(64) + '\n');
    const staleRebuild = ensureNativeMod.ensureNative({
        root: wsRoot, platform: 'linux', arch: 'x64',
        hasCargoFn: () => true, probeFn: okProbe, buildFn: fakeBuild, log: noop, errorLog: noop
    });
    assert.equal(staleRebuild.ok, true);
    assert.equal(staleRebuild.status, 'built');
    assert.equal(buildCalls, 1);

    // 8. --force rebuilds when cargo exists, fails without deleting an unprobed binary if cargo is missing.
    writeFile(stampPath, `${validFp}\n`);
    const forcedNoCargo = ensureNativeMod.ensureNative({
        root: wsRoot, force: true, platform: 'linux', arch: 'x64',
        hasCargoFn: () => false, probeFn: okProbe, buildFn: fakeBuild, log: noop, errorLog: noop
    });
    assert.equal(forcedNoCargo.ok, false);
    assert.equal(forcedNoCargo.status, 'failed');
    assert.equal(fs.existsSync(binPath), true, '--force without cargo must not delete an unprobed binary');

    const forced = ensureNativeMod.ensureNative({
        root: wsRoot, force: true, platform: 'linux', arch: 'x64',
        hasCargoFn: () => true, probeFn: okProbe, buildFn: fakeBuild, log: noop, errorLog: noop
    });
    assert.equal(forced.ok, true);
    assert.equal(forced.status, 'built');
    assert.equal(buildCalls, 2);

    // 9. Packaged server root (no crates/): missing addon fails cleanly; prebuilt addon validates ABI without cargo.
    const pkgRoot = path.join(tmpRoot, 'packaged');
    fs.mkdirSync(pkgRoot, { recursive: true });
    const pkgMissing = ensureNativeMod.ensureNative({
        root: pkgRoot, platform: 'linux', arch: 'x64',
        hasCargoFn: () => false, probeFn: okProbe, buildFn: fakeBuild, log: noop, errorLog: noop
    });
    assert.equal(pkgMissing.ok, false);
    assert.equal(pkgMissing.status, 'failed');

    const pkgBin = path.join(pkgRoot, 'src', 'native', NativeAddon.binaryFilename('linux', 'x64'));
    writeFile(pkgBin, 'prebuilt');
    lastExpectedAbi = undefined;
    const pkgReady = ensureNativeMod.ensureNative({
        root: pkgRoot, required: true, check: true, platform: 'linux', arch: 'x64',
        hasCargoFn: () => false, probeFn: okProbe, buildFn: fakeBuild, log: noop, errorLog: noop
    });
    assert.equal(pkgReady.ok, true);
    assert.equal(pkgReady.status, 'ready');
    assert.equal(lastExpectedAbi, abi, 'packaged mode must still enforce NativeAddon.EXPECTED_ABI');

    const pkgBadAbi = ensureNativeMod.ensureNative({
        root: pkgRoot, required: true, check: true, platform: 'linux', arch: 'x64',
        probeFn: (_p, expected) => ({ ok: false, abi: expected - 1, reason: 'ABI mismatch' }),
        buildFn: fakeBuild, log: noop, errorLog: noop
    });
    assert.equal(pkgBadAbi.ok, false);
}

function testLiveAdapters() {
    const expectedAbi = NativeAddon.EXPECTED_ABI;
    const liveBinary = NativeAddon.resolvedPath(expectedAbi);
    assert.ok(liveBinary, 'Native addon must be present and ABI-compatible');

    // Positive control: probe works with both absolute and relative paths.
    const probeAbs = buildNativeMod.probeNativeBinary(liveBinary, expectedAbi);
    assert.equal(probeAbs.ok, true, `Live native binary failed probe: ${probeAbs.reason}`);
    assert.equal(probeAbs.abi, expectedAbi);

    const relToCwd = path.relative(process.cwd(), liveBinary);
    const probeRel = buildNativeMod.probeNativeBinary(relToCwd, expectedAbi);
    assert.equal(probeRel.ok, true, `Relative path probe failed for ${relToCwd}: ${probeRel.reason}`);
    assert.equal(probeRel.abi, expectedAbi);

    // Positive control: createLoader() and createRequiredLoader() return identical addon and survive resetCache().
    const loader = NativeAddon.createLoader(expectedAbi, ['NativeWishGraph', 'NativeGeodataWorld']);
    const loaded1 = loader();
    const loaded2 = loader();
    assert.ok(loaded1);
    assert.equal(loaded1, loaded2);
    NativeAddon.resetCache();
    assert.equal(loader(), loaded1);

    const requiredLoader = NativeAddon.createRequiredLoader(['NativeWishGraph'], expectedAbi);
    const req1 = requiredLoader();
    const req2 = requiredLoader();
    assert.equal(req1, loaded1);
    assert.equal(req2, loaded1);
    NativeAddon.resetCache();
    assert.equal(requiredLoader(), loaded1);

    // All wave adapters (Waves 1–6A) are Rust-only and load the required live addon directly.
    const WishNetworkNative = require('../src/GameServer/Bot/Economy/WishNetworkNative');
    const BotTargetMatchupNative = require('../src/GameServer/Bot/AI/BotTargetMatchupNative');
    const ColdCombatProfileNative = require('../src/GameServer/Bot/Population/ColdCombatProfileNative');
    const GearAcquisitionPlannerNative = require('../src/GameServer/Bot/AI/GearAcquisitionPlannerNative');
    const GeodataEngineNative = require('../src/GameServer/Geodata/GeodataEngineNative');
    const C4RulesNative = require('../src/GameServer/C4RulesNative');

    assert.ok(WishNetworkNative.loadNativeAddon(), 'WishNetworkNative should load live addon');
    assert.ok(BotTargetMatchupNative.loadNativeAddon(), 'BotTargetMatchupNative should load live addon');
    assert.ok(ColdCombatProfileNative.loadNativeAddon(), 'ColdCombatProfileNative should load live addon');
    assert.ok(GearAcquisitionPlannerNative.loadNativeAddon(), 'GearAcquisitionPlannerNative should load live addon');
    assert.ok(GeodataEngineNative.loadNativeAddon(), 'GeodataEngineNative should load live addon');

    // Wave 6A C4RulesNative canonical contracts + negative controls.
    assert.equal(C4RulesNative.baseStatMod(C4RulesNative.STAT_WIT, 20), 1.0);
    assert.equal(C4RulesNative.baseStatMod(C4RulesNative.STAT_WIT, 30), 1.63);
    assert.equal(C4RulesNative.baseStatMod(C4RulesNative.STAT_WIT, 40), 2.65);
    assert.equal(C4RulesNative.baseStatMod(C4RulesNative.STAT_MEN, 10), 1.11);
    assert.equal(C4RulesNative.baseStatMod(C4RulesNative.STAT_MEN, 20), 1.22);
    assert.equal(C4RulesNative.baseStatMod(C4RulesNative.STAT_DEX, 10), 0.92);
    assert.equal(C4RulesNative.clampCritRate(650), 500);
    assert.equal(C4RulesNative.clampCritRate(420), 420);
    assert.equal(C4RulesNative.clampPatkSpd(1900), 1500);
    assert.equal(C4RulesNative.clampCastSpd(2400), 1999);
    assert.equal(C4RulesNative.clampRunSpd(290), 250);
    assert.equal(C4RulesNative.defaultWeaponEnchantChance(true), 40);
    assert.equal(C4RulesNative.defaultWeaponEnchantChance(false), 66);
    assert.equal(C4RulesNative.isMagicWeapon({ selfId: 6579, kind: 'Weapon.Blunt', pAtk: 225, mAtk: 175 }), true);
    assert.equal(C4RulesNative.isMagicWeapon({ selfId: 6366, kind: 'Weapon.Blunt', pAtk: 274, mAtk: 175 }), true);
    assert.equal(C4RulesNative.isMagicWeapon({ selfId: 6364, kind: 'Weapon.Sword', pAtk: 281, mAtk: 132 }), false);
    assert.equal(C4RulesNative.isMagicWeapon({ selfId: 6369, kind: 'Weapon.Blunt', pAtk: 342, mAtk: 132 }), false);
    assert.equal(C4RulesNative.enchantStatBonus({ selfId: 6364, kind: 'Weapon.Sword', slot: 7, rank: 'S' }, 'weapon', 'pAtk', 10), 85);
    assert.equal(C4RulesNative.enchantStatBonus({ selfId: 6369, kind: 'Weapon.Blunt', slot: 14, rank: 'S', pAtk: 342, mAtk: 132 }, 'weapon', 'pAtk', 10), 102);
    assert.equal(C4RulesNative.enchantStatBonus({ selfId: 6366, kind: 'Weapon.Blunt', slot: 14, rank: 'S', pAtk: 274, mAtk: 175 }, 'weapon', 'pAtk', 10), 85);
    assert.equal(C4RulesNative.enchantStatBonus({ selfId: 6580, kind: 'Weapon.Dual', slot: 14, rank: 'S' }, 'weapon', 'pAtk', 10), 102);
    assert.equal(C4RulesNative.enchantStatBonus({ selfId: 6371, kind: 'Weapon.DualFist', slot: 14, rank: 'S' }, 'weapon', 'pAtk', 10), 102);
    assert.equal(C4RulesNative.enchantStatBonus({ selfId: 6370, kind: 'Weapon.Pole', slot: 14, rank: 'S' }, 'weapon', 'pAtk', 10), 102);
    assert.equal(C4RulesNative.deathExpLossBps(10, false), 1000);
    assert.equal(C4RulesNative.deathExpLossBps(25, false), 700);
    assert.equal(C4RulesNative.deathExpLossBps(76, false), 400);
    assert.equal(C4RulesNative.deathExpLossBps(76, true), 100);
    assert.equal(C4RulesNative.calcResurrectRestorePct(70, 20), 70);
    assert.equal(C4RulesNative.calcResurrectRestorePct(70, 30), 90);
    assert.equal(C4RulesNative.weightPenaltyGrade(499, 1000), 0);
    assert.equal(C4RulesNative.weightPenaltyGrade(500, 1000), 1);
    assert.equal(C4RulesNative.weightPenaltyGrade(1000 * (2 / 3) - 1e-9, 1000), 1);
    assert.equal(C4RulesNative.weightPenaltyGrade(1000 * (2 / 3), 1000), 2);
    assert.equal(C4RulesNative.weightPenaltyGrade(667, 1000), 2);
    assert.equal(C4RulesNative.weightPenaltyGrade(800, 1000), 3);
    assert.equal(C4RulesNative.weightPenaltyGrade(1000, 1000), 4);
    assert.equal(C4RulesNative.weightPenaltyGrade(Infinity, 2840), 4);
    assert.equal(C4RulesNative.weightPenaltyGrade(1000, Infinity), 0);
    assert.equal(C4RulesNative.weightPenaltyGrade(Infinity, Infinity), 0);
    assert.equal(C4RulesNative.weightPenaltyGrade(Number.NaN, 1000), 0);
    assert.equal(C4RulesNative.servitorExpPenaltyPct(1331), 5);
    assert.equal(C4RulesNative.servitorExpPenaltyPct(1276), 10);
    assert.equal(C4RulesNative.servitorExpPenaltyPct(25), 15);
    assert.equal(C4RulesNative.servitorExpPenaltyPct(1111), 30);
    assert.equal(C4RulesNative.servitorExpPenaltyPct(1225), 90);
    assert.equal(C4RulesNative.servitorExpPenaltyPct(13), 0);
    assert.equal(C4RulesNative.hennaSlots(1), 0);
    assert.equal(C4RulesNative.hennaSlots(2), 2);
    assert.equal(C4RulesNative.hennaSlots(3), 3);
    assert.equal(C4RulesNative.hennaCancelFee(37000), 7400);
    assert.equal(C4RulesNative.raidCurseApplies(49, 40), true);
    assert.equal(C4RulesNative.raidCurseApplies(48, 40), false);
    assert.equal(C4RulesNative.npcBuyPrice(0), 0);
    assert.equal(C4RulesNative.npcBuyPrice(100), 50);

    // Wave 6B EconomyNative (l2-economy-verified + l2-sim-clock) contracts + negative controls.
    const EconomyNative = require('../src/GameServer/EconomyNative');
    assert.deepEqual(EconomyNative.transferAdena(1000, 500, 400), { fromAdena: 600, toAdena: 900 });
    assert.equal(EconomyNative.transferAdena(100, 500, 101), null, 'insufficient funds must reject');
    assert.equal(EconomyNative.transferAdena(100, EconomyNative.MAX_ADENA, 1), null, 'Int32 cap overflow must reject');
    assert.equal(EconomyNative.transferAdena(100, 0, -1), null, 'negative transfer must reject');
    assert.equal(EconomyNative.transferAdena(100, 0, 1.5), null, 'fractional transfer must reject');
    assert.equal(EconomyNative.transferAdena(100, 0, Number.NaN), null, 'NaN transfer must reject');
    assert.equal(EconomyNative.transferAdena(100, 0, Infinity), null, 'Infinity transfer must reject');

    assert.deepEqual(EconomyNative.splitStack(10, 4), { remaining: 6, taken: 4 });
    assert.equal(EconomyNative.splitStack(10, 0), null, 'zero split must reject');
    assert.equal(EconomyNative.splitStack(10, 11), null, 'oversplit must reject');
    assert.deepEqual(EconomyNative.mergeStacks(EconomyNative.MAX_STACK - 2, 5), { dst: EconomyNative.MAX_STACK, leftover: 3 });
    assert.deepEqual(EconomyNative.mergeStacks(100, 50, 200), { dst: 150, leftover: 0 });
    assert.equal(EconomyNative.mergeStacks(100, 50, 0), null, 'zero maxStack must reject');

    assert.equal(EconomyNative.warehouseDepositFee(0), 0);
    assert.equal(EconomyNative.warehouseDepositFee(3), 90);
    assert.equal(EconomyNative.warehouseDepositFee(-1), null);
    assert.deepEqual(
        EconomyNative.warehouseDeposit({ invAdena: 100, whAdena: 0, invItem: 10, whItem: 5 }, 4, 30),
        { invAdena: 70, whAdena: 0, invItem: 6, whItem: 9 }
    );
    assert.equal(
        EconomyNative.warehouseDeposit({ invAdena: 29, whAdena: 0, invItem: 10, whItem: 5 }, 4, 30),
        null,
        'insufficient adena for warehouse fee must reject'
    );
    assert.deepEqual(
        EconomyNative.warehouseWithdraw({ invAdena: 70, whAdena: 0, invItem: 6, whItem: 9 }, 4),
        { invAdena: 70, whAdena: 0, invItem: 10, whItem: 5 }
    );
    assert.equal(
        EconomyNative.warehouseWithdraw({ invAdena: 70, whAdena: 0, invItem: 6, whItem: 9 }, 10),
        null,
        'over-withdraw must reject'
    );

    assert.deepEqual(EconomyNative.applyEnchant(3, 3, 20, true, false), { level: 4, broken: false });
    assert.deepEqual(EconomyNative.applyEnchant(3, 3, 20, false, false), { level: 0, broken: true });
    assert.deepEqual(EconomyNative.applyEnchant(5, 3, 20, false, true), { level: 0, broken: false });
    assert.deepEqual(EconomyNative.applyEnchant(2, 3, 20, false, false), { level: 3, broken: false },
        'safe enchant below safeLevel always succeeds without breaking');
    assert.equal(EconomyNative.applyEnchant(20, 3, 20, true, false), null, 'at maxEnchant must reject');
    assert.equal(EconomyNative.applyEnchant(-1, 3, 20, true, false), null, 'negative enchant must reject');
    assert.equal(EconomyNative.applyEnchant(10, 3, Number.NaN, true, false), null, 'NaN maxLevel must reject instead of unlimited');
    assert.deepEqual(EconomyNative.applyEnchant(10, 3, undefined, true, false), { level: 11, broken: false });

    assert.equal(EconomyNative.siegeMassTeleporterDelayMs(false), 30_000);
    assert.equal(EconomyNative.siegeMassTeleporterDelayMs(true), 480_000);

    // Deterministic NativeSimClock, NativeSimRng, and O(1) NativeTimingWheel contracts.
    const clock = EconomyNative.createSimClock(1_000);
    assert.equal(clock.nowMs(), 1_000);
    assert.equal(clock.currentTick(), 0);
    assert.equal(clock.advanceTick(250), 1_250);
    assert.equal(clock.currentTick(), 1);
    clock.setNowMs(2_000);
    assert.equal(clock.nowMs(), 2_000);
    assert.throws(() => clock.advanceTick(-1), /safe non-negative integer/);
    assert.throws(() => clock.setNowMs(Number.NaN), /safe non-negative integer/);
    const nearMaxClock = EconomyNative.createSimClock(Number.MAX_SAFE_INTEGER - 2);
    assert.throws(() => nearMaxClock.advanceTick(5), /JS safe integer range/);
    assert.equal(nearMaxClock.nowMs(), Number.MAX_SAFE_INTEGER - 2);

    const rngA = EconomyNative.createSimRng(42, 0);
    const rngB = EconomyNative.createSimRng(42, 0);
    const seqA = [rngA.nextFloat(), rngA.nextFloat(), rngA.rangeU32(10, 100)];
    const seqB = [rngB.nextFloat(), rngB.nextFloat(), rngB.rangeU32(10, 100)];
    assert.deepEqual(seqA, seqB, 'identical seeds must produce bit-identical RNG streams');
    assert.ok(seqA[0] >= 0 && seqA[0] < 1 && seqA[1] >= 0 && seqA[1] < 1);
    assert.ok(seqA[2] >= 10 && seqA[2] < 100);

    const wheel = EconomyNative.createTimingWheel(100);
    assert.equal(wheel.nowMs(), 100);
    const tImmediate = wheel.schedule(0, 99);
    assert.equal(wheel.nextDeadlineMs(), 100);
    assert.deepEqual(wheel.advanceTo(50), [], 'advancing to past timestamp is a safe no-op');
    assert.deepEqual(wheel.advanceTo(100), [99], 'zero-delay timer fires immediately at current timestamp');
    assert.ok(tImmediate > 0);
    const tLate = wheel.schedule(1_000_000, 101);
    const tPromoteCancel = wheel.schedule(70_000, 102);
    const tEarlyB = wheel.schedule(50, 202);
    const tEarlyA = wheel.schedule(50, 201);
    const tCanceled = wheel.schedule(40, 203);
    assert.equal(wheel.pendingCount(), 5);
    assert.equal(wheel.nextDeadlineMs(), 140);
    assert.equal(wheel.cancel(tCanceled), true);
    assert.equal(wheel.cancel(tCanceled), false);
    assert.equal(wheel.pendingCount(), 4);
    assert.equal(wheel.nextDeadlineMs(), 150);
    assert.deepEqual(wheel.advanceTo(149), []);
    assert.deepEqual(wheel.advanceTo(150), [202, 201], 'same-deadline timers fire in ascending timer_id order');
    assert.equal(wheel.pendingCount(), 2);
    assert.equal(wheel.nextDeadlineMs(), 70_100);
    // Advance across WHEEL_SPAN_MS boundary so tPromoteCancel promotes into near wheel, then cancel it cleanly.
    assert.deepEqual(wheel.advanceTo(66_000), []);
    assert.equal(wheel.cancel(tPromoteCancel), true, 'canceling promoted overflow timer succeeds');
    assert.equal(wheel.pendingCount(), 1);
    assert.equal(wheel.nextDeadlineMs(), 1_000_100);
    assert.deepEqual(wheel.advanceTo(1_000_100), [101], 'overflow BTreeMap timers fire cleanly at exact deadline');
    assert.equal(wheel.pendingCount(), 0);
    assert.equal(wheel.nextDeadlineMs(), null);
    assert.ok(tLate > 0 && tEarlyA > tEarlyB);
    const maxWheel = EconomyNative.createTimingWheel(Number.MAX_SAFE_INTEGER - 5);
    assert.throws(() => maxWheel.schedule(10, 42), /JS safe integer range/);
    assert.equal(maxWheel.pendingCount(), 0);

    // Wave 7A SpatialNative (l2-spatial-core) contracts + negative controls.
    const SpatialNative = require('../src/GameServer/World/SpatialNative');
    assert.throws(() => SpatialNative.createSpatialGrid(0), /cell_size/);
    assert.throws(() => SpatialNative.createSpatialGrid(Number.NaN), /cell_size/);
    assert.throws(() => SpatialNative.createSpatialGrid(Number.MIN_VALUE), /cell_size/);
    const grid = SpatialNative.createSpatialGrid(6000);
    assert.equal(grid.upsert(1, 100, 100), true);
    assert.equal(grid.upsert(2, 400, 100), true);
    assert.equal(grid.upsert(3, 20000, 20000), true);
    assert.equal(grid.upsert(4, Number.NaN, 0), false, 'NaN coords must be rejected');
    assert.equal(grid.upsert(Number.NaN, 0, 0), false, 'NaN id must be rejected');
    assert.equal(grid.upsert(-1, 0, 0), false, 'negative id must be rejected');
    assert.equal(grid.upsert(1.5, 0, 0), false, 'fractional id must be rejected');
    assert.equal(grid.len(), 3);
    assert.deepEqual(Array.from(grid.queryRadius(100, 100, 300)), [1, 2]);
    assert.deepEqual(Array.from(grid.queryRadius(100, 100, 299.9)), [1]);
    assert.equal(grid.upsert(3, 150, 100), true);
    assert.deepEqual(Array.from(grid.queryRadius(100, 100, 100)), [1, 3]);
    assert.equal(grid.remove(Number.NaN), false);
    assert.equal(grid.remove(1), true);
    assert.equal(grid.remove(1), false);
    assert.deepEqual(Array.from(grid.queryRadius(100, 100, 100)), [3]);
    grid.clear();
    assert.equal(grid.len(), 0);

    // Large radius overflowing i32 cell bounds must fall back to full entry scan instead of returning [].
    const unitGrid = SpatialNative.createSpatialGrid(1);
    assert.equal(unitGrid.upsert(1, 0, 0), true);
    assert.deepEqual(Array.from(unitGrid.queryRadius(0, 0, 3e9)), [1]);

    const adaptive = SpatialNative.createAdaptiveSpatialIndex();
    assert.equal(adaptive.rebuild(new Uint32Array([10, 20, 30]), new Float64Array([0, 500, 9000]), new Float64Array([0, 0, 0])), 3);
    assert.equal(adaptive.usesMorton(), false);
    assert.deepEqual(Array.from(adaptive.queryRadius(0, 0, 500)), [10, 20]);
    assert.deepEqual(adaptive.queryNearest(200, 0, 1000), [10, 200]);
    assert.equal(adaptive.queryNearest(200, 0, 100), null);
    assert.throws(() => adaptive.rebuild(new Uint32Array([1]), new Float64Array([0, 1]), new Float64Array([0])), /identical lengths/);

    const w = 5, h = 3, l = 2;
    const all2d = SpatialNative.FF_NORTH | SpatialNative.FF_SOUTH | SpatialNative.FF_EAST | SpatialNative.FF_WEST;
    const nswe = new Uint8Array(w * h * l);
    for (let y = 0; y < h; y++) for (let x = 0; x < w; x++) if (!(x === 2 && y !== 1)) nswe[y * w + x] = all2d;
    nswe[2 * w + 1] |= SpatialNative.FF_RAMP_UP;
    nswe[(h + 2) * w + 1] = SpatialNative.FF_EAST | SpatialNative.FF_RAMP_DOWN;
    nswe[(h + 2) * w + 2] = SpatialNative.FF_EAST | SpatialNative.FF_WEST;
    nswe[(h + 2) * w + 3] = SpatialNative.FF_WEST | SpatialNative.FF_RAMP_DOWN;
    nswe[2 * w + 3] |= SpatialNative.FF_RAMP_UP;
    const ff = SpatialNative.createFlowField25D(w, h, l, nswe);
    assert.ok(ff.recompute(0, 4, 1) > 0);
    assert.deepEqual(ff.sample(0, 0, 1), [1, 0, 0, 4]);
    assert.equal(ff.setBlocked(0, 2, 1, true), true);
    ff.recompute(0, 4, 1);
    assert.equal(ff.sample(0, 2, 1), null, 'blocked gate cell must be unreachable');
    const detoured = ff.sample(0, 0, 1);
    assert.ok(detoured && detoured[3] > 4, 'closing gate reroutes through layer-1 bridge');
    assert.equal(ff.sample(0, 1, 2)?.[2], 1, 'ramp steers up to layer 1');
    // Strict integer & buffer validation on FlowField25D FFI boundaries.
    assert.throws(() => SpatialNative.createFlowField25D(0, 3, 1, new Uint8Array(0)), RangeError);
    assert.throws(() => SpatialNative.createFlowField25D(-4294967294, 1, 1, new Uint8Array([15, 15])), RangeError);
    assert.throws(() => SpatialNative.createFlowField25D(2.9, 1, 1, new Uint8Array([15, 15])), RangeError);
    assert.throws(() => SpatialNative.createFlowField25D(2, 1, 1, 2), TypeError);
    assert.equal(ff.sample(0, Number.NaN, 0), null);
    assert.equal(ff.sample(-4294967296, 0, 0), null);
    assert.equal(ff.sample(0, 1.5, 0), null);
    assert.equal(ff.setBlocked(0, Number.NaN, 0, true), false);
    assert.equal(ff.setBlocked(-1, 0, 0, true), false);
    assert.throws(() => ff.recompute(0, Number.NaN, 0), /non-negative 32-bit integers/);
    assert.throws(() => ff.recompute(5, 0, 0), /out of bounds/);

    // Wave 7B SpotEvalNative + TownWaysNative (l2-spot-eval-core) contracts + negative controls.
    const SpotEvalNative = require('../src/GameServer/Bot/AI/SpotEvalNative');
    assert.throws(() => SpotEvalNative.createSpotEvalEngine(0), /positive 32-bit integer/);
    assert.throws(() => SpotEvalNative.createSpotEvalEngine(Number.NaN), /positive 32-bit integer/);
    const spotEval = SpotEvalNative.createSpotEvalEngine(4);
    const botBare = SpotEvalNative.packBotSpec({
        level: 40, maxHp: 1600, maxMp: 450,
        pAtk: 240, pAtkRnd: 10, mAtk: 60, critRate: 44, pDef: 260, mDef: 210, dex: 30,
        accuracy: 95, evasion: 88, normalSwingMs: 850,
        hpRegenStandPerS: 4, mpRegenStandPerS: 1.8, hpRegenSitPerS: 28, mpRegenSitPerS: 6.5,
        shotMode: SpotEvalNative.SHOT_NONE, shotsPerHit: 2, potionHeal: 250
    });
    const botShots = SpotEvalNative.packBotSpec({
        level: 40, maxHp: 1600, maxMp: 450,
        pAtk: 240, pAtkRnd: 10, mAtk: 60, critRate: 44, pDef: 260, mDef: 210, dex: 30,
        accuracy: 95, evasion: 88, normalSwingMs: 850,
        hpRegenStandPerS: 4, mpRegenStandPerS: 1.8, hpRegenSitPerS: 28, mpRegenSitPerS: 6.5,
        shotMode: SpotEvalNative.SHOT_PLAIN, shotsPerHit: 2, potionHeal: 250
    });
    const mob = SpotEvalNative.packMobSpec({
        npcId: 20100, level: 40, maxHp: 1500,
        pAtk: 180, pAtkRnd: 10, mAtk: 80, critRate: 44, pDef: 210, mDef: 170, dex: 30,
        accuracy: 90, evasion: 84, meleeMs: 1400,
        exp: 2400, sp: 180, adenaAvg: 380, lootAvg: 120, spawnCapKph: 600, pullSize: 1
    });
    const emptyF64 = new Float64Array(0);
    const bareRaw = spotEval.simulateExpectedFight(botBare, emptyF64, emptyF64, mob);
    const shotsRaw = spotEval.getOrEvalFight(2, 40, 1, 20100, 1, botShots, emptyF64, emptyF64, mob);
    const shotsHit = spotEval.getOrEvalFight(2, 40, 1, 20100, 1, botShots, emptyF64, emptyF64, mob);
    const bareRes = SpotEvalNative.decodeFightResult(bareRaw);
    const shotsRes = SpotEvalNative.decodeFightResult(shotsRaw);
    assert.equal(bareRes.survived, true);
    assert.equal(shotsRes.survived, true);
    assert.ok(shotsRes.kph > bareRes.kph * 1.4, 'soulshots must boost KPH');
    assert.deepEqual(Array.from(shotsHit), Array.from(shotsRaw));
    assert.deepEqual(spotEval.cacheStats(), [1, 1, 0]);
    assert.throws(() => spotEval.getOrEvalFight(Number.NaN, 40, 1, 20100, 1, botShots, emptyF64, emptyF64, mob), /EvalCacheKey/);

    const dropStreams = SpotEvalNative.packDropStreams([
        { chancePerKill: 0.05, stackable: true, isSpoil: false },
        { chancePerKill: 0.01, stackable: false, isSpoil: false }
    ]);
    const stacksX1 = spotEval.expectedStacksPerHour(100, dropStreams, 1, 1, 1, 1);
    const stacksX10 = spotEval.expectedStacksPerHour(100, dropStreams, 10, 10, 1, 1);
    assert.ok(stacksX1 > 1.9 && stacksX10 > stacksX1);
    assert.equal(spotEval.expectedStacksPerHour(0, dropStreams, 1, 1, 1, 1), 0);

    const spotRow = SpotEvalNative.decodeSpotRow(
        spotEval.evaluateSpot(new Float64Array([1, 1]), shotsRaw, 500, dropStreams, 1, 1, 1)
    );
    assert.ok(spotRow.kph > 0 && spotRow.kph <= 500 && spotRow.stacksPerHour > 0);

    // Negative controls on SpotEval FFI flags, NaN booleans, non-finite inputs, and evaluateSpot overflow.
    const badFlagsBot = Float64Array.from(botShots);
    badFlagsBot[35] = Infinity;
    assert.throws(() => spotEval.simulateExpectedFight(badFlagsBot, emptyF64, emptyF64, mob), /exact u32/);
    const badShotModeBot = Float64Array.from(botShots);
    badShotModeBot[35] = 3 << 3;
    assert.throws(() => spotEval.simulateExpectedFight(badShotModeBot, emptyF64, emptyF64, mob), /shot_mode/);
    const nanPet = SpotEvalNative.packPetSpec({ maxHp: 2500, pAtk: 100, pDef: 200, mDef: 200, accuracy: 90, evasion: 80, tanksPull: false });
    nanPet[32] = Number.NaN;
    const nanPetRes = SpotEvalNative.decodeFightResult(spotEval.simulateExpectedFight(botBare, emptyF64, nanPet, mob));
    assert.ok(nanPetRes.takenPerKill > 0, 'NaN tanksPull must evaluate to false, not shield owner');
    const nanSpellMob = Float64Array.from(mob);
    nanSpellMob[40] = Number.NaN;
    const nanSpellRes = SpotEvalNative.decodeFightResult(spotEval.simulateExpectedFight(botBare, emptyF64, emptyF64, nanSpellMob));
    assert.ok(nanSpellRes.takenPerKill > 0, 'NaN spellShare must not wipe out mob physical DPS');
    const nanPotBot = SpotEvalNative.packBotSpec({
        level: 40, maxHp: 1600, maxMp: 450,
        pAtk: 240, pAtkRnd: 10, mAtk: 60, critRate: 44, pDef: 260, mDef: 210, dex: 30,
        accuracy: 95, evasion: 88, normalSwingMs: 850, potionHeal: 250, potionThresholdRatio: Number.NaN
    });
    assert.equal(nanPotBot[41], 0.55, 'packBotSpec must replace NaN potionThresholdRatio with default');
    const infFight = Float64Array.from(shotsRaw);
    infFight[0] = Infinity;
    infFight[11] = Infinity;
    const nanAdmittedRow = SpotEvalNative.decodeSpotRow(
        spotEval.evaluateSpot(new Float64Array([1, Number.NaN]), shotsRaw, 500, dropStreams, 1, 1, 1)
    );
    assert.equal(nanAdmittedRow.kph, 0, 'NaN admitted flag must be false');
    const mixedInfRow = SpotEvalNative.decodeSpotRow(
        spotEval.evaluateSpot(new Float64Array([1, 1, 1, 1]), new Float64Array([...shotsRaw, ...infFight]), 500, dropStreams, 1, 1, 1)
    );
    assert.ok(Number.isFinite(mixedInfRow.kph) && Number.isFinite(mixedInfRow.expPerHour), 'non-finite species must not leak NaN');
    const hugeWeightRow = SpotEvalNative.decodeSpotRow(
        spotEval.evaluateSpot(new Float64Array([1e308, 1, 1e308, 1]), new Float64Array([...shotsRaw, ...shotsRaw]), 500, dropStreams, 1, 1, 1)
    );
    assert.equal(hugeWeightRow.kph, 0, 'overflowing weight_sum must return empty zero row');
    assert.throws(() => spotEval.evaluateSpot(new Float64Array([1]), shotsRaw, 500, dropStreams, 1, 1, 1), /stride/);

    const TownWaysNative = require('../src/GameServer/Bot/Travel/TownWaysNative');
    const tw = TownWaysNative.createTownWayEngine();
    const twOut = new Float64Array([0, 0, 0, 500, 0, 0, 1000, 0, 0]);
    const twIdx = tw.addWay('s1', 'gludio', twOut, false, emptyF64, emptyF64, new Uint32Array(0));
    assert.equal(tw.wayCount(), 1);
    assert.equal(tw.lookupWayIdx('s1'), twIdx);
    assert.deepEqual(tw.wayPointByIdx(twIdx, 0, 0, 0, true, false, false, 0, 0, 0), [500, 0, 0]);
    assert.equal(tw.wayPointByIdx(Number.NaN, 0, 0, 0, true, false, false, 0, 0, 0), null);
    assert.equal(TownWaysNative.reachedOn([{ locX: 0, locY: 0, locZ: 0 }, { locX: 500, locY: 0, locZ: 0 }], { locX: 480, locY: 0, locZ: 0 }), 1);
    assert.deepEqual(TownWaysNative.nextPoint([{ locX: 0, locY: 0, locZ: 0 }, { locX: 500, locY: 0, locZ: 0 }], { locX: 10, locY: 0, locZ: 0 }), { locX: 500, locY: 0, locZ: 0 });
    assert.throws(() => tw.addWay('bad', 'gludio', new Float64Array([0, 0]), false, emptyF64, emptyF64, new Uint32Array(0)), /multiple of 3/);
    assert.throws(() => tw.addWay('trail', 'gludio', twOut, false, emptyF64, new Float64Array([1, 2, 3, 4, 5, 6]), new Uint32Array([3])), /spur_lengths sum/);
    assert.throws(() => tw.addTownSpur('gludio', true, Number.NaN, false, 0, 0, 0, twOut, 0, emptyF64), /npc_id/);
    assert.throws(() => tw.addTownSpur('gludio', true, 7301, false, 0, 0, 0, twOut, 9, emptyF64), /into_mode/);
    tw.addTownSpur('gludio', true, 7301, false, 0, 0, 0, new Float64Array([1000, 500, 0, 1000, 0, 0]), 0, emptyF64);
    assert.equal(tw.serviceRoute('gludio', Number.NaN, 0, 0, 7301, 1000, 500, 0), null, 'NaN from coordinates must return null serviceRoute');
    assert.ok(tw.serviceRoute('gludio', 0, 0, 0, 7301, 1000, 500, 0), 'positive control: valid from coordinates return serviceRoute');

    // Wave 8 PersistNative (l2-persist-core WAL + Chunked CoW snapshots + crash recovery).
    const PersistNative = require('../src/PersistNative');
    assert.equal(PersistNative.crc32(Buffer.from('123456789')), 0xCBF43926, 'IEEE CRC32 check vector');
    assert.throws(() => PersistNative.recoverHotWal('', 'tok'), TypeError);
    assert.throws(() => PersistNative.recoverHotWal(path.join(os.tmpdir(), 'unused-hot'), ''), TypeError);
    assert.throws(() => loaded1.persistRecoverHotWal(path.join(os.tmpdir(), 'unused-hot'), 'tok', 0, [1], true), /even length/);
    const hotJournal = PersistNative.createHotCharacterJournal();
    assert.equal(hotJournal.isWalAttached(), false);
    assert.equal(hotJournal.pendingCount(), 0);
    hotJournal.recordExperience(42, 20, 1234, 567);
    hotJournal.recordItemAmount(42, 100, 5);
    assert.equal(hotJournal.pendingCount(), 1);
    const hotFid = hotJournal.takeCharacter(42);
    assert.ok(hotFid >= 1);
    assert.equal(hotJournal.snapshotFlush(hotFid)[0].state.character.level, 20);
    hotJournal.finishFlush(hotFid, []);
    assert.equal(hotJournal.pendingCount(), 0);
    assert.throws(() => PersistNative.openPersistWorld('', 10, 0), TypeError);
    assert.throws(() => new loaded1.NativePersistWorld('', 10, 0), /non-empty path/);
    assert.throws(() => loaded1.persistRecoverSummary(''), /non-empty path/);
    assert.throws(() => PersistNative.openPersistWorld(path.join(os.tmpdir(), 'unused-persist'), 0, 0), /bot_count/);
    const persistDir = fs.mkdtempSync(path.join(os.tmpdir(), 'l2solo-persist-napi-'));
    try {
        const pw = PersistNative.openPersistWorld(persistDir, 300, 10000);
        try {
            assert.equal(pw.botCount(), 300);
            assert.equal(pw.totalAdenaStr(), '3000000');
            assert.throws(() => pw.triggerDeltaSnapshot(true), /no dirty chunks|no full base snapshot/);
            assert.equal(pw.transferAdena(0, 260, 2500), true);
            assert.equal(pw.transferAdena(0, 1, 999999), false, 'overdraft must reject without mutating');
            assert.equal(pw.transferAdena(Number.NaN, 1, 100), false, 'NaN bot id must reject');
            assert.equal(pw.setItem(0, 57, 2_147_483_648), false, 'adena item 57 above MAX_ADENA must reject');
            assert.equal(pw.updateVitals(1, 850.5, 220, 1000, -2000, -3100, 2, 42), true);
            assert.equal(pw.updateVitals(1, Number.NaN, 220, 1000, -2000, -3100, 2, 42), false, 'NaN hp must reject');
            assert.equal(pw.updateVitals(1, -1, 220, 1000, -2000, -3100, 2, 42), false, 'negative hp must reject');
            assert.throws(() => pw.triggerFullSnapshot(true), /commit pending ops/);
            const seq1 = pw.commitBatch(1, true);
            assert.equal(seq1, 1);
            assert.throws(() => pw.triggerDeltaSnapshot(true), /no full base snapshot/);
            const [snapSeq, snapBytes] = pw.triggerFullSnapshot(true);
            assert.equal(snapSeq, 1);
            assert.ok(snapBytes > 44);
            assert.equal(pw.dirtyChunkCount(), 0);
            assert.throws(() => pw.triggerDeltaSnapshot(true), /no dirty chunks/);
            assert.equal(pw.setProgress(5, 12, 55, 987654321, 123456), true);
            const seq2 = pw.commitBatch(2, true);
            assert.equal(seq2, 2);
            const [deltaSeq, deltaBytes] = pw.triggerDeltaSnapshot(true);
            assert.equal(deltaSeq, 2);
            assert.ok(deltaBytes > 44);
            assert.equal(pw.transferAdena(260, 10, 1000), true);
            assert.equal(pw.commitBatch(3, true), 3);
            assert.equal(pw.totalAdenaStr(), '3000000', 'exact adena conservation');
            assert.equal(pw.flush(), true);
        } finally {
            pw.close();
        }
        // Closed store must reject all mutating, snapshot, and flush calls cleanly.
        assert.throws(() => pw.transferAdena(0, 1, 10), /closed or faulted/);
        assert.throws(() => pw.updateVitals(0, 10, 10, 0, 0, 0, 0, 0), /closed or faulted/);
        assert.throws(() => pw.setProgress(0, 1, 1, 0, 0), /closed or faulted/);
        assert.throws(() => pw.setItem(0, 100, 1), /closed or faulted/);
        assert.throws(() => pw.commitBatch(4, true), /closed/);
        assert.throws(() => pw.triggerFullSnapshot(true), /closed/);
        assert.throws(() => pw.triggerDeltaSnapshot(true), /closed/);
        assert.throws(() => pw.flush(), /closed/);

        // Append a simulated torn SIGKILL tail to the active WAL segment.
        const walFile = fs.readdirSync(persistDir).filter((f) => /^wal_\d+\.log$/.test(f)).sort().at(-1);
        assert.ok(walFile, 'active WAL segment must exist');
        const walFullPath = path.join(persistDir, walFile);
        fs.appendFileSync(walFullPath, Buffer.from('L2WL\x01\x02\x03GARBAGE'));
        const sizeWithTornTail = fs.statSync(walFullPath).size;

        // recoverSummary must be strictly read-only (detects torn tail without mutating file).
        const summary = PersistNative.recoverSummary(persistDir);
        assert.deepEqual(summary, {
            hasBaseSnap: true,
            snapshotSeq: 1,
            lastSeq: 3,
            deltaApplied: true,
            replayedBatches: 1,
            tornTailsDetected: 1,
            botCount: 300
        });
        assert.equal(fs.statSync(walFullPath).size, sizeWithTornTail, 'recoverSummary must not mutate WAL file');

        // Reopening with wrong bot_count against existing snapshot must throw.
        assert.throws(() => PersistNative.openPersistWorld(persistDir, 50, 0), /bot_count mismatch/);

        // Reopening with matching bot_count trims the torn tail and recovers exact state.
        const reopened = PersistNative.openPersistWorld(persistDir, 300, 0);
        try {
            assert.ok(fs.statSync(walFullPath).size < sizeWithTornTail, 'openPersistWorld must trim torn WAL tail');
            assert.equal(PersistNative.recoverSummary(persistDir).tornTailsDetected, 0);
            assert.equal(reopened.totalAdenaStr(), '3000000');
            assert.equal(PersistNative.decodeBotRecord(reopened.getBot(0)).adena, 7500);
            assert.equal(PersistNative.decodeBotRecord(reopened.getBot(260)).adena, 11500);
            assert.equal(PersistNative.decodeBotRecord(reopened.getBot(10)).adena, 11000);
            assert.equal(PersistNative.decodeBotRecord(reopened.getBot(5)).level, 55);
            assert.equal(PersistNative.decodeBotRecord(reopened.getBot(1)).spotId, 42);
            assert.equal(reopened.getBot(Number.NaN), null);
        } finally {
            reopened.close();
        }

        // Corrupted world_v2.delta must fall back cleanly to world_v2.snap + WAL replay.
        const deltaPath = path.join(persistDir, 'world_v2.delta');
        const deltaBytesBuf = fs.readFileSync(deltaPath);
        deltaBytesBuf[Math.floor(deltaBytesBuf.length / 2)] ^= 0xFF;
        fs.writeFileSync(deltaPath, deltaBytesBuf);
        const fallbackSummary = PersistNative.recoverSummary(persistDir);
        assert.equal(fallbackSummary.hasBaseSnap, true);
        assert.equal(fallbackSummary.deltaApplied, false);
        assert.equal(fallbackSummary.lastSeq, 3);
        assert.equal(fallbackSummary.replayedBatches, 2);

        // Corrupted world_v2.snap must be rejected by both recoverSummary and openPersistWorld.
        const snapPath = path.join(persistDir, 'world_v2.snap');
        const snapBytesBuf = fs.readFileSync(snapPath);
        snapBytesBuf[Math.floor(snapBytesBuf.length / 2)] ^= 0xFF;
        fs.writeFileSync(snapPath, snapBytesBuf);
        assert.throws(() => PersistNative.recoverSummary(persistDir), /stream_snap_crc_mismatch/);
        assert.throws(() => PersistNative.openPersistWorld(persistDir, 300, 0), /stream_snap_crc_mismatch/);
    } finally {
        fs.rmSync(persistDir, { recursive: true, force: true });
    }

    // Pipelined async commits (>128 group-commit boundary), 256-slot recipient cap, and async snapshot fault propagation.
    const pipeDir = fs.mkdtempSync(path.join(os.tmpdir(), 'l2solo-persist-pipe-'));
    try {
        const pipe = PersistNative.openPersistWorld(pipeDir, 10, 10000);
        try {
            // Fill bot 2 with 256 non-adena items after zeroing its adena; transfer to bot 2 must reject cleanly.
            assert.equal(pipe.setItem(2, 57, 0), true);
            for (let slot = 0; slot < 256; slot++) {
                assert.equal(pipe.setItem(2, 1000 + slot, 1), true);
            }
            assert.equal(pipe.transferAdena(0, 2, 100), false, '256-slot full recipient must reject adena transfer');
            assert.equal(PersistNative.decodeBotRecord(pipe.getBot(0)).adena, 10000, 'sender untouched on recipient cap reject');
            pipe.commitBatch(1, true);
            pipe.triggerFullSnapshot(true);

            // Pipeline 150 async commits (>128 group-commit drain size) + async delta snapshot + flush.
            for (let i = 0; i < 150; i++) {
                assert.equal(pipe.transferAdena(0, 1, 10), true);
                pipe.commitBatch(2 + i, false);
            }
            pipe.triggerDeltaSnapshot(false);
            assert.equal(pipe.flush(), true);
            assert.equal(PersistNative.decodeBotRecord(pipe.getBot(0)).adena, 8500);
            assert.equal(PersistNative.decodeBotRecord(pipe.getBot(1)).adena, 11500);

            // Force async full snapshot write failure and confirm sticky fault + empty commitBatch throws.
            assert.equal(pipe.transferAdena(0, 1, 10), true);
            pipe.commitBatch(200, true);
            fs.mkdirSync(path.join(pipeDir, 'world_v2.snap.tmp'));
            pipe.triggerFullSnapshot(false);
            assert.equal(pipe.flush(), false, 'flush must report false after async full snapshot failure');
            assert.equal(pipe.isFaulted(), true, 'isFaulted must be true after async full snapshot failure');
            assert.throws(() => pipe.commitBatch(201, true), /wal persistence faulted/);
        } finally {
            pipe.close();
        }
    } finally {
        fs.rmSync(pipeDir, { recursive: true, force: true });
    }

    // Wave 9 HotWorldNative (l2-hot-world-core AoSoA-16 + Multi-Rate 32 Hz + batch aggro + flow steering).
    const HotWorldNative = require('../src/GameServer/World/HotWorldNative');
    const mrClock = HotWorldNative.createMultiRateClock(5_000);
    assert.equal(mrClock.tick(), 0);
    assert.equal(mrClock.advanceSteps(320), 320);
    assert.equal(mrClock.nowMs(), 15_000, '320 steps at 32 Hz = exact 10,000 ms without drift');
    assert.equal(HotWorldNative.isTierDue(0, HotWorldNative.TIER_IDLE_1HZ, 0), true);
    assert.equal(HotWorldNative.isTierDue(1, HotWorldNative.TIER_IDLE_1HZ, 0), false);
    assert.equal(HotWorldNative.periodFromTargetMs(32, 250), 8);
    assert.equal(HotWorldNative.periodFromTargetMs(32, 62), 1, 'period must never exceed target_ms via floor truncation');
    assert.equal(HotWorldNative.periodFromTargetMs(1500, 1), 1, 'non-divisible base_hz must not exceed target_ms');
    const nearOverflowClock = HotWorldNative.createMultiRateClock(Math.floor((Number.MAX_SAFE_INTEGER - 31_250) / 1000));
    assert.throws(() => nearOverflowClock.advanceSteps(100), /safe microsecond range/);
    assert.equal(HotWorldNative.assignLodTier(3500, HotWorldNative.TIER_IDLE_1HZ, false, false, 3500, 4000, 3500, 6000, 9000), HotWorldNative.TIER_FULL_32HZ);
    assert.equal(HotWorldNative.assignLodTier(3900, HotWorldNative.TIER_FULL_32HZ, false, false, 3500, 4000, 3500, 6000, 9000), HotWorldNative.TIER_FULL_32HZ);
    assert.equal(HotWorldNative.assignLodTier(4001, HotWorldNative.TIER_FULL_32HZ, false, false, 3500, 4000, 3500, 6000, 9000), HotWorldNative.TIER_FAR_4HZ);
    assert.equal(HotWorldNative.assignLodTier(7500, HotWorldNative.TIER_IDLE_1HZ, false, false, 3500, 4000, 3500, 6000, 9000), HotWorldNative.TIER_OUTER_2HZ);
    assert.equal(HotWorldNative.assignLodTier(9500, HotWorldNative.TIER_IDLE_1HZ, false, false, 3500, 4000, 3500, 6000, 9000), HotWorldNative.TIER_IDLE_1HZ);
    assert.equal(HotWorldNative.assignLodTier(50_000, HotWorldNative.TIER_IDLE_1HZ, false, false, 3500, 4000, 3500, 6000, Infinity), HotWorldNative.TIER_OUTER_2HZ, 'infinite keepHotRadius must stay outer instead of throwing');
    assert.throws(() => HotWorldNative.isTierDue(0, 99, 0), /tier out of range/);
    assert.throws(() => HotWorldNative.assignLodTier(100, 0, false, false, Number.NaN, 4000, 3500, 6000, 9000), /finite and non-negative/);

    const hw = HotWorldNative.createHotWorld(1024);
    assert.equal(hw.isEmpty(), true);
    assert.throws(() => HotWorldNative.createHotWorld(0), /HotWorldEngine::new/);
    assert.throws(() => HotWorldNative.createHotWorld(0.001), /HotWorldEngine::new/, 'tiny cell sizes that overflow i32 grid keys must reject');
    const packedBatch = HotWorldNative.packEntitySpecs([
        { entityId: 1, flags: HotWorldNative.FLAG_ALIVE | HotWorldNative.FLAG_REAL_PLAYER, hp: 1000, maxHp: 1000, mp: 500, maxMp: 500, x: 0, y: 0, z: 0 },
        { entityId: 10, flags: HotWorldNative.FLAG_ALIVE | HotWorldNative.FLAG_BOT | HotWorldNative.FLAG_SEATED, hp: 400, maxHp: 1000, mp: 100, maxMp: 500, hpRegen: 20, mpRegen: 10, x: 100, y: 0, z: 0, moveSpeed: 200 },
        { entityId: 11, flags: HotWorldNative.FLAG_ALIVE | HotWorldNative.FLAG_BOT | HotWorldNative.FLAG_SILENT_MOVING, hp: 1000, maxHp: 1000, x: 200, y: 0, z: 0, moveSpeed: 200 },
        { entityId: 100, flags: HotWorldNative.FLAG_ALIVE | HotWorldNative.FLAG_NPC | HotWorldNative.FLAG_HOSTILE, hp: 1500, maxHp: 1500, x: 300, y: 0, z: 0, aggroRadius: 500 },
        { entityId: 101, flags: HotWorldNative.FLAG_ALIVE | HotWorldNative.FLAG_NPC | HotWorldNative.FLAG_HOSTILE | HotWorldNative.FLAG_RAID_BOSS, hp: 9000, maxHp: 9000, x: 350, y: 0, z: 0, aggroRadius: 500 }
    ]);
    assert.equal(hw.upsertEntitiesBatch(packedBatch), 5);
    assert.equal(hw.len(), 5);
    assert.equal(hw.isEmpty(), false);
    assert.equal(hw.blockCount(), 1);
    assert.equal(hw.realPlayerCount(), 1);

    // Negative controls on batch length & invalid specs mid-batch (must reject atomically without mutating world).
    assert.throws(() => hw.upsertEntitiesBatch(new Float64Array(5)), /multiple of 18/);
    assert.throws(() => hw.upsertEntity(HotWorldNative.packEntitySpec({ entityId: 999, flags: 1 << 30 })), /invalid entity flags/);
    const partialInvalidBatch = HotWorldNative.packEntitySpecs([
        { entityId: 901, flags: HotWorldNative.FLAG_ALIVE | HotWorldNative.FLAG_BOT, hp: 100, maxHp: 100, x: 0, y: 0, z: 0 },
        { entityId: 902, flags: HotWorldNative.FLAG_ALIVE | HotWorldNative.FLAG_BOT, hp: 100, maxHp: 100, x: 20_000_000, y: 0, z: 0 }
    ]);
    assert.throws(() => hw.upsertEntitiesBatch(partialInvalidBatch), /entity coordinates out of range/);
    assert.equal(hw.len(), 5, 'invalid element mid-batch must not commit earlier valid element');
    assert.equal(hw.getEntity(901), null);

    // Multi-rate parity across 32 ticks: tier 0 and tier 5 must accumulate identical regen and travel distance.
    const parityWorld = HotWorldNative.createHotWorld(1024);
    parityWorld.upsertEntitiesBatch(HotWorldNative.packEntitySpecs([
        { entityId: 1, flags: HotWorldNative.FLAG_ALIVE | HotWorldNative.FLAG_BOT, hp: 0, maxHp: 1000, hpRegen: 32, x: 0, y: 0, z: 0, moveSpeed: 320, lodTier: HotWorldNative.TIER_FULL_32HZ },
        { entityId: 2, flags: HotWorldNative.FLAG_ALIVE | HotWorldNative.FLAG_BOT, hp: 0, maxHp: 1000, hpRegen: 32, x: 0, y: 0, z: 0, moveSpeed: 320, lodTier: HotWorldNative.TIER_IDLE_1HZ },
        { entityId: 3, flags: HotWorldNative.FLAG_ALIVE | HotWorldNative.FLAG_BOT | HotWorldNative.FLAG_SEATED, hp: 1, maxHp: 1000, mp: 1, maxMp: 500, cp: 1, maxCp: 300, hpRegen: 0, mpRegen: 0, cpRegen: 0, x: 0, y: 0, z: 0 }
    ]));
    parityWorld.setDestination(1, 1000, 0, 0, 320);
    parityWorld.setDestination(2, 1000, 0, 0, 320);
    for (let tick = 0; tick < 32; tick++) {
        parityWorld.stepVitals(HotWorldNative.BASE_DT_SEC, true);
        parityWorld.stepMovement(HotWorldNative.BASE_DT_SEC, true);
        parityWorld.advanceTick();
    }
    const pTier0 = HotWorldNative.decodeEntitySnapshot(parityWorld.getEntity(1));
    const pTier5 = HotWorldNative.decodeEntitySnapshot(parityWorld.getEntity(2));
    assert.ok(Math.abs(pTier0.hp - 32) < 1e-3 && Math.abs(pTier5.hp - 32) < 1e-3, 'multi-rate regen must match across tiers');
    assert.ok(Math.abs(pTier0.x - 320) < 1e-2 && Math.abs(pTier5.x - 320) < 1e-2, 'multi-rate movement must match across tiers');
    // Extreme dt_sec on zero-regen seated entity must not NaN-heal to maxHp/maxMp/maxCp.
    parityWorld.stepVitals(3.4028234663852886e38, false);
    const seatedZero = HotWorldNative.decodeEntitySnapshot(parityWorld.getEntity(3));
    assert.equal(seatedZero.hp, 1);
    assert.equal(seatedZero.mp, 1);
    assert.equal(seatedZero.cp, 1);

    // AoSoA vitals regen (seated 1.5x) & movement interpolation.
    const regenIds = hw.stepVitals(2.0, false);
    assert.deepEqual(Array.from(regenIds), [10]);
    assert.equal(HotWorldNative.decodeEntitySnapshot(hw.getEntity(10)).hp, 460);
    assert.equal(hw.setDestination(10, 500, 0, 0, 200), true);
    assert.deepEqual(Array.from(hw.stepMovement(1.0, false)), []);
    assert.equal(HotWorldNative.decodeEntitySnapshot(hw.getEntity(10)).x, 300);
    assert.deepEqual(Array.from(hw.stepMovement(1.0, false)), [10]);
    assert.equal(HotWorldNative.decodeEntitySnapshot(hw.getEntity(10)).x, 500);

    // Coarse-grained C4 aggro sweep: bot 11 is SilentMoving so only Raid Boss 101 aggros it.
    const aggroPairs = HotWorldNative.decodeAggroPairs(hw.sweepAggro(10_000, 1200, 400, 250));
    assert.ok(aggroPairs.some((p) => p.actorId === 10 && p.npcId === 100));
    assert.ok(!aggroPairs.some((p) => p.actorId === 11 && p.npcId === 100), 'ordinary mob ignores silent moving bot');
    assert.ok(aggroPairs.some((p) => p.actorId === 11 && p.npcId === 101), 'raid boss sees through silent move');

    // Batch LOD evaluation & cache-isolated FlowField25D siege steering.
    const lodRows = HotWorldNative.decodeLodResults(hw.evaluateLod(1500, 2000, 3500, 6000, 9000));
    assert.equal(lodRows.length, 2);
    assert.equal(lodRows.find((r) => r.entityId === 10).tier, HotWorldNative.TIER_FULL_32HZ);

    const hwFlow = SpatialNative.createFlowField25D(4, 1, 1, new Uint8Array([15, 15, 15, 15]));
    hwFlow.recompute(0, 3, 0);
    hw.setPosition(10, 16, 16, -3000);
    const steered = HotWorldNative.decodeFlowSteering(
        hw.steerFromFlowField(hwFlow, 0, 0, 32, new Float64Array([-3000]), new Uint32Array([10]), 200)
    );
    assert.deepEqual(steered, [{ entityId: 10, nextX: 48, nextY: 16, nextZ: -3000, distToGoal: 3 }]);
    assert.equal(hw.removeEntity(10), true);
    assert.equal(hw.getEntity(10), null);
    assert.equal(hw.len(), 4);

    // Wave 10A: coarse-grained native `wishAdmitGear` / `admitGearNative` batch admission,
    // including shared-stock re-allocation, pending reasons, re-entrancy guard, and FFI bounds.
    const WishNative = require('../src/GameServer/Bot/Economy/WishNetworkNative');
    const Valuation = require('../src/GameServer/Bot/Economy/EconomicValuation');
    const descMap = new Map([
        ['item:10', { key: 'item:10', price: 50, paths: [{ kind: 'buy', price: 50, available: true, executable: false, availableUnits: 0, quoted: false }] }],
        ['item:20', { key: 'item:20', price: 100, paths: [{ kind: 'craft', costHours: 0.01, quoted: true, grossRequirements: [{ key: 'item:10', amount: 1 }] }] }],
        ['item:21', {
            key: 'item:21',
            price: 100,
            paths: [
                { kind: 'craft', costHours: 0.01, quoted: true, grossRequirements: [{ key: 'item:10', amount: 1 }] },
                { kind: 'buy', price: 10000, available: true, executable: true, availableUnits: 5, quoted: true }
            ]
        }],
        ['item:30', { key: 'item:30', price: 50000, paths: [{ kind: 'buy', price: 50000, available: true, executable: true, availableUnits: 1, quoted: true }] }],
        ['item:99', { key: 'item:99', price: 1, paths: [{}, {}, {}, {}, {}] }]
    ]);
    const mkCand = (itemId, slot, family, keys, valueHours, extra = {}) => ({
        candidate: { item: { selfId: itemId }, slot, firstWeaponGrade: Boolean(extra.firstWeaponGrade) },
        family,
        keys,
        node: {
            key: `power:${itemId}:${slot}`,
            need: 'power',
            object: { itemId, slot },
            price: descMap.get(`item:${itemId}`)?.price ?? 0,
            valueHours,
            progressionPriority: extra.progressionPriority || 0,
            benefitPerHour: extra.benefitPerHour || 0,
            notBeforeHours: 0,
            horizonHours: extra.horizonHours ?? 100,
            paths: [{ requirements: [{ key: `item:${itemId}`, amount: 1 }] }]
        }
    });
    let nestedChecked = false;
    const admitRes = WishNative.admitGearNative({
        gear: [
            mkCand(20, 7, 'weapon', ['item:10', 'item:20'], 10),
            mkCand(21, 5, 5, ['item:10', 'item:21'], 6),
            mkCand(30, 6, 6, ['item:30'], 10, { benefitPerHour: 1, horizonHours: 10 }),
            mkCand(99, 8, 8, ['item:99'], 10)
        ],
        descriptors: descMap,
        hourAdena: 1000,
        riskWeight: 1,
        wallet: 20000,
        refillReserve: 0,
        luxury: false,
        completionKey: null,
        stockFor: (id) => {
            if (!nestedChecked) {
                nestedChecked = true;
                // Synchronous re-entrancy inside `stockFor` must not corrupt outer scratch buffers.
                const nested = WishNative.admitGearNative({
                    gear: [mkCand(21, 5, 5, ['item:10', 'item:21'], 6)],
                    descriptors: descMap,
                    hourAdena: 1000,
                    wallet: 20000,
                    Valuation
                });
                assert.equal(nested.admitted.length, 1);
            }
            return id === 10 ? { owned: 1, incoming: 0 } : { owned: 0, incoming: 0 };
        },
        Valuation
    });
    assert.equal(nestedChecked, true, 'stockFor callback ran with synchronous nested admitGearNative');
    assert.equal(admitRes.rounds, 2, 'shared material claim triggers round 2 re-evaluation');
    assert.equal(admitRes.evaluations, 7, '4 initial + 1 round-2 + 2 shared-stock re-alloc evaluations');
    assert.deepEqual(admitRes.admitted.map(e => [e.witness.key, e.witness.price]), [
        ['power:20:7', 0],
        ['power:21:5', 10000]
    ]);
    assert.deepEqual(admitRes.pending, [
        { key: 'power:99:8', reason: 'evaluation_limit' },
        { key: 'power:30:6', reason: 'not_ready_in_horizon' }
    ]);
    const wishAddon = WishNative.loadNativeAddon();
    assert.throws(
        () => wishAddon.wishAdmitGear(
            new Int32Array(4), new Float64Array(3),
            new Int32Array(0), new Float64Array(0),
            new Int32Array(0), new Float64Array(0),
            new Int32Array(0), new Float64Array(0),
            new Int32Array(0), new Float64Array(0),
            new Int32Array(0),
            new Int32Array(0), new Float64Array(0), new Float64Array(0),
            new Int32Array(8), new Float64Array(8)
        ),
        /header buffer too small/
    );

    // Regression: conflicting `{ tripFees, tripHours }` under the same `(tripScope, town)` key
    // stays isolated per candidate arena instead of globally colliding across descriptors.
    const tripDescs = new Map([
        ['item:501', { key: 'item:501', price: 500, paths: [{ kind: 'buy', price: 500, available: true, executable: true, availableUnits: 5, quoted: true, town: 'Giran', tripScope: 'market', tripFees: 100, tripHours: 0.2 }] }],
        ['item:502', { key: 'item:502', price: 500, paths: [{ kind: 'buy', price: 500, available: true, executable: true, availableUnits: 5, quoted: true, town: 'Giran', tripScope: 'market', tripFees: 9000, tripHours: 2.0 }] }]
    ]);
    const tripRes = WishNative.admitGearNative({
        gear: [
            { candidate: { item: { selfId: 501 }, slot: 7 }, family: 'w1', keys: ['item:501'], node: { key: 'power:501:7', need: 'power', price: 500, valueHours: 20, paths: [{ requirements: [{ key: 'item:501', amount: 1 }] }] } },
            { candidate: { item: { selfId: 502 }, slot: 5 }, family: 'a2', keys: ['item:502'], node: { key: 'power:502:5', need: 'power', price: 500, valueHours: 20, paths: [{ requirements: [{ key: 'item:502', amount: 1 }] }] } }
        ],
        descriptors: tripDescs,
        hourAdena: 1000,
        wallet: 50000,
        Valuation
    });
    const byTripKey = new Map(tripRes.admitted.map(e => [e.witness.key, e.witness.price]));
    assert.equal(byTripKey.get('power:501:7'), 600, 'first candidate pays its own 100 trip fee');
    assert.equal(byTripKey.get('power:502:5'), 9500, 'second candidate keeps its own 9000 trip fee');

    // Regression: missing/non-string `node.key` records `evaluation_limit` without crashing localeCompare,
    // `progress` scales remaining valueHours, and `horizonHours: null` matches JS `Number(null) === 0`.
    const edgeDescs = new Map([
        ['item:601', { key: 'item:601', price: 1000, paths: [{ kind: 'buy', price: 1000, available: true, executable: true, availableUnits: 1, quoted: true }] }]
    ]);
    const edgeRes = WishNative.admitGearNative({
        gear: [
            { candidate: { item: { selfId: 601 }, slot: 7 }, family: 'bad', keys: ['item:601'], node: { key: null, need: 'power', price: 1000, valueHours: 10, paths: [{ requirements: [{ key: 'item:601', amount: 1 }] }] } },
            { candidate: { item: { selfId: 601 }, slot: 5 }, family: 'prog', keys: ['item:601'], node: { key: 'power:601:5', need: 'power', price: 1000, valueHours: 10, progress: 0.5, paths: [{ requirements: [{ key: 'item:601', amount: 1 }] }] } },
            { candidate: { item: { selfId: 601 }, slot: 6 }, family: 'nullh', keys: ['item:601'], node: { key: 'power:601:6', need: 'power', price: 1000, valueHours: 20, benefitPerHour: 1, horizonHours: null, paths: [{ requirements: [{ key: 'item:601', amount: 1 }] }] } },
            { candidate: { item: { selfId: 601 }, slot: 8 }, family: 'undefh', keys: ['item:601'], node: { key: 'power:601:8', need: 'power', price: 1000, valueHours: 20, benefitPerHour: 1, paths: [{ requirements: [{ key: 'item:601', amount: 1 }] }] } }
        ],
        descriptors: edgeDescs,
        hourAdena: 100,
        wallet: 0,
        Valuation
    });
    const edgeAdmitted = new Map(edgeRes.admitted.map(e => [e.witness.key, e.witness.valueHours]));
    assert.equal(edgeAdmitted.get('power:601:5'), 5, 'progress 0.5 halves remaining valueHours');
    assert.equal(edgeAdmitted.get('power:601:8'), 10, 'horizonHours: undefined uses Infinity and keeps ready value 20 - 10 = 10');
    assert.equal(edgeAdmitted.has('power:601:6'), false, 'horizonHours: null matches JS 0 < null === false -> not_ready_in_horizon');
    assert.deepEqual(edgeRes.pending, [
        { key: null, reason: 'evaluation_limit' },
        { key: 'power:601:6', reason: 'not_ready_in_horizon' }
    ]);

    // Negative control: `n_trip_keys > n_paths` is rejected upfront before allocating trip lookup vectors.
    assert.throws(
        () => wishAddon.wishAdmitGear(
            new Int32Array([0, 0, 0, 1, 0, 0, 0, 0, 4, 4, 40]), new Float64Array(3),
            new Int32Array(0), new Float64Array(0),
            new Int32Array(0), new Float64Array(0),
            new Int32Array(0), new Float64Array(0),
            new Int32Array(0), new Float64Array(0),
            new Int32Array(0),
            new Int32Array(0), new Float64Array(0), new Float64Array(0),
            new Int32Array(8), new Float64Array(8)
        ),
        /n_trip_keys exceeds n_paths/
    );

    // Regression: non-transitive / NaN progressionPriority across 16 candidates sorts safely without panicking.
    const nanGear = [];
    for (let i = 0; i < 16; i += 1) {
        nanGear.push({
            candidate: { item: { selfId: 601 }, slot: i, firstWeaponGrade: i % 3 === 0 },
            family: `f${i}`,
            keys: ['item:601'],
            node: { key: `power:nan:${i}`, need: 'power', price: 1000, valueHours: 10 + (i % 3), progressionPriority: i % 4 === 1 ? NaN : (i % 2), paths: [{ requirements: [{ key: 'item:601', amount: 1 }] }] }
        });
    }
    const nanRes = WishNative.admitGearNative({ gear: nanGear, descriptors: edgeDescs, hourAdena: 1000, wallet: 50000, Valuation });
    assert.equal(nanRes.admitted.length, 4);

    // Regression: direct `-1` output-buffer overflow retry contract and upfront RangeError guard.
    const smallOutI32 = new Int32Array(5);
    const smallOutF64 = new Float64Array(1);
    const ovCounts = new Int32Array([1, 1, 0, 0, 1, 1, 0, 0, 4, 4, 40]);
    const ovParams = new Float64Array([1000, 5000, 0]);
    const ovDescI32 = new Int32Array([1, 0, 1]);
    const ovDescF64 = new Float64Array([500]);
    const ovPathI32 = new Int32Array([2, 1 | 2 | 4 | 8 | 16 | 64, -1, 0, 0, 0, 0, 0]);
    const ovPathF64 = new Float64Array([0, 0, 0, 500, 0, 0.5, 0.5, 1, 1, 5, Infinity, 0, 1, 0, 0]);
    const ovCandI32 = new Int32Array([0, 0, 0, 1, 0, 0, 8, 0, 0]);
    const ovCandF64 = new Float64Array([500, 10, 0, 0, 0, 100, 0]);
    const ovCandKeys = new Int32Array([0]);
    const ovStatus = wishAddon.wishAdmitGear(
        ovCounts, ovParams, ovDescI32, ovDescF64, ovPathI32, ovPathF64,
        new Int32Array(0), new Float64Array(0), ovCandI32, ovCandF64, ovCandKeys,
        new Int32Array(0), new Float64Array(0), new Float64Array(0),
        smallOutI32, smallOutF64
    );
    assert.equal(ovStatus, -1, 'undersized output buffer returns -1 overflow');
    assert.equal(smallOutI32[0], 8, 'required i32 length reported in outI32[0]');
    assert.equal(smallOutI32[1], 3, 'required f64 length reported in outI32[1]');
    const retryI32 = new Int32Array(smallOutI32[0]);
    const retryF64 = new Float64Array(smallOutI32[1]);
    const retryStatus = wishAddon.wishAdmitGear(
        ovCounts, ovParams, ovDescI32, ovDescF64, ovPathI32, ovPathF64,
        new Int32Array(0), new Float64Array(0), ovCandI32, ovCandF64, ovCandKeys,
        new Int32Array(0), new Float64Array(0), new Float64Array(0),
        retryI32, retryF64
    );
    assert.equal(retryStatus, 1, 'retry with reported output sizes succeeds');
    assert.equal(retryI32[3], 1, '1 admitted witness unpacked');
    assert.throws(
        () => WishNative.admitGearNative({ gear: new Array(513), descriptors: edgeDescs, Valuation }),
        RangeError
    );

    // Wave 10B: NativeCombatSkillSet + combatPolicyAdjustment + combatManaPriceRate.
    const liveAddon = NativeAddon.requireAddon([
        'NativeCombatSkillSet',
        'selectCombatSkillsEphemeral',
        'combatPolicyAdjustment',
        'combatManaPriceRate'
    ]);
    assert.throws(
        () => new liveAddon.NativeCombatSkillSet(new Int32Array(0), new Float64Array(0), 257),
        /MAX_COMBAT_SKILLS/,
        'NativeCombatSkillSet must reject skill counts exceeding MAX_COMBAT_SKILLS'
    );
    assert.equal(liveAddon.combatPolicyAdjustment(400, 40, 10, 100, 0, 1, 0.10), 10);
    assert.equal(liveAddon.combatPolicyAdjustment(100, 600, 10, 100, 999, 3, 0.10), 68);
    assert.equal(liveAddon.combatManaPriceRate(true, false, false, 1500, 100, 1, 30, 0, 100, 100, 900, 0, 5000, 300, 333, 0, 0), 0);
    const positiveRate = liveAddon.combatManaPriceRate(true, false, false, 1500, 100, 1, 30, 0, 100, 100, 900, 300, 5000, 300, 333, 0, 0);
    assert.ok(Number.isFinite(positiveRate) && positiveRate > 0.5, `expected positive mana price rate, got ${positiveRate}`);

    // Wave 11A: NativeMatchupProfileSet dynamic-vitals survival & readiness FFI bounds.
    const matchupAddon = NativeAddon.requireAddon(['NativeNpcCatalog', 'NativeMatchupProfileSet']);
    assert.equal(typeof matchupAddon.NativeMatchupProfileSet.prototype.evalSoloSurvivalCatalog, 'function');
    assert.equal(typeof matchupAddon.NativeMatchupProfileSet.prototype.evalSoloSurvivalAdhoc, 'function');
    const emptyCat = new matchupAddon.NativeNpcCatalog();
    const emptySet = new matchupAddon.NativeMatchupProfileSet(
        0, -1, -1, new Int32Array(0), new Float64Array(0), 0, new Int32Array(0), new Float64Array(0)
    );
    const survOut = new Float64Array(4);
    assert.equal(
        emptySet.evalSoloSurvivalCatalog(emptyCat, 999999, 1, NaN, false, 1.0, 0, Infinity, Infinity, 0, NaN, NaN, NaN, survOut),
        -1,
        'missing NPC returns -1 from evalSoloSurvivalCatalog'
    );
    assert.throws(
        () => emptySet.evalSoloSurvivalCatalog(emptyCat, 1, 1, NaN, false, 1.0, 0, Infinity, Infinity, 99, NaN, NaN, NaN, survOut),
        /pet_mode/,
        'invalid pet_mode must fail cleanly'
    );
    assert.throws(
        () => emptySet.evalSoloSurvivalCatalog(emptyCat, 1, 1, NaN, false, 1.0, 0, Infinity, Infinity, 0, NaN, NaN, NaN, new Float64Array(2)),
        /out_f64/,
        'undersized out_f64 buffer must fail cleanly'
    );
    assert.throws(
        () => emptySet.evalSoloSurvivalAdhoc(
            0, 0, 0, new Float64Array(23), new Float64Array(9), 0, new Int32Array(0), new Float64Array(0),
            1, 1, 100, false, 500, false, 1.0, 0, Infinity, Infinity, 0, NaN, NaN, NaN,
            new Int32Array([0]), new Int32Array(0), new Float64Array(0), survOut
        ),
        /custom_ch_counts length mismatch/,
        'extra custom_ch_counts entries when n_prof === 0 must fail cleanly'
    );

    // Shared StaticWorldData (Arc<StaticWorldData>) build, bounds, stacks, upper stats & crate bridges.
    const worldAddon = NativeAddon.requireAddon([
        'NativeWorldData',
        'tryAttachSharedWorldData',
        'clearSharedWorldData',
        'NativeNpcCatalog',
        'NativePlannerCatalog',
        'NativeSpotEvalEngine'
    ]);
    assert.throws(
        () => worldAddon.NativeWorldData.build(
            1, 0, false,
            new Uint32Array([1864]), new Uint32Array(2), new Float64Array(16),
            new Uint32Array(0), new Uint32Array(0), new Uint32Array(0),
            new Float64Array(0), new Float64Array(0), new Uint8Array(0), new Uint32Array(0),
            new Uint32Array(0), new Uint32Array(0), new Float64Array(0),
            new Float64Array(0)
        ),
        /item buffer length mismatch/,
        'NativeWorldData.build must reject undersized item_u32 buffer'
    );
    assert.throws(
        () => worldAddon.NativeWorldData.build(
            1, 0, false,
            new Uint32Array(0), new Uint32Array(0), new Float64Array(0),
            new Uint32Array(0), new Uint32Array(0), new Uint32Array(0),
            new Float64Array(0), new Float64Array(0), new Uint8Array(0), new Uint32Array(0),
            new Uint32Array(0), new Uint32Array(0), new Float64Array(0),
            new Float64Array(1025)
        ),
        /MAX_WORLD_EXP_LEVELS/,
        'NativeWorldData.build must reject oversized experience table'
    );
    const localWorld = worldAddon.NativeWorldData.build(
        0x11223344, 0x55667788, false,
        new Uint32Array([1864, 129]),
        new Uint32Array([0, 0, 0, 1, 0, 0, 0, 0]),
        new Float64Array(32),
        new Uint32Array([20100]),
        new Uint32Array([3]),
        new Uint32Array([1]),
        new Float64Array([120, 10, 0, 100]),
        new Float64Array([120, 10, 100, 100]),
        new Uint8Array([0, 1, 0, 0]),
        new Uint32Array([2, 1, 1, 1]),
        new Uint32Array([57, 1864, 129, 9991, 1864]),
        new Uint32Array([100, 200, 1, 1, 1, 1, 1, 1, 1, 2]),
        new Float64Array([70, 30, 100, 50, 50]),
        new Float64Array([0, 68, 4200000000])
    );
    assert.equal(localWorld.itemsLen(), 2);
    assert.equal(localWorld.rewardsLen(), 1);
    const npcStats = new Float64Array(23);
    npcStats[0] = 40; npcStats[1] = 1500; npcStats[2] = 200; npcStats[3] = 100;
    npcStats[4] = 220; npcStats[5] = 220; npcStats[6] = 180; npcStats[7] = 180;
    npcStats[8] = 220; npcStats[9] = 180; npcStats[10] = 1; npcStats[11] = 1;
    npcStats[12] = 90; npcStats[13] = 85; npcStats[19] = 40; npcStats[20] = 120;
    npcStats[21] = 1400; npcStats[22] = 1.25;
    const npcVuln = new Float64Array(9).fill(1);
    npcVuln[0] = 1.25;
    localWorld.registerNpc(
        20100, 1, 0, 0, 0, npcStats, npcVuln, new Float64Array([10, 3200, 320]),
        0, new Int32Array(0), new Float64Array(0), new Float64Array(0)
    );
    // Register a protected raid (flag bit 3 = 8) that must stay excluded from solo spot upper stats.
    localWorld.registerNpc(
        25001, 1 | 8 | 16, 0, 0, 0, npcStats, npcVuln, new Float64Array([10, 999999, 99999]),
        0, new Int32Array(0), new Float64Array(0), new Float64Array(0)
    );
    assert.equal(localWorld.hasNpc(20100), true);
    assert.deepEqual(Array.from(localWorld.missingNpcIds(new Uint32Array([20100, 25001, 0, 20999, 20999]))), [0, 20999]);
    const upperOut = new Float64Array(10);
    localWorld.computeSpotUpperStats(
        new Uint32Array([20100, 25001]),
        new Float64Array([4, 1]),
        new Float64Array([120, 10]),
        new Uint32Array([0, 1]),
        new Uint32Array([1, 1]),
        new Uint32Array([2, 1]),
        new Float64Array([1, 1]),
        upperOut
    );
    assert.equal(upperOut[0], 3200, 'protected raid exp must not leak into solo upper stats');
    assert.equal(upperOut[2], 1500, 'minMobHp must reflect huntable mob');
    assert.equal(upperOut[5], 2, 'maxPull must reflect huntable mob pull');
    assert.ok(Math.abs(upperOut[6] - 1.25) < 1e-12, 'maxMobVuln must reflect mob vulnerability');
    // Stacks from shared StaticWorldData rewards:
    // stackable 1864 combined p=0.65, stackable 9991 (omitted overall -> stream_overall=100) p=1.0, non-stack 129 p=0.10.
    const worldStacks = spotEval.expectedSpotStacksPerHour(localWorld, 100, new Float64Array([20100, 1]), 1, 1, 1, 2);
    const expectedStacks = ((1 - Math.exp(-100 * 0.65 * 2)) + (1 - Math.exp(-100 * 1.0 * 2)) + (100 * 0.10 * 2)) / 2;
    assert.ok(Math.abs(worldStacks - expectedStacks) < 1e-9, `expected ${expectedStacks}, got ${worldStacks}`);
    assert.equal(spotEval.expectedSpotStacksPerHour(localWorld, 0, new Float64Array([20100, 1]), 1, 1, 1, 2), 0);

    // Non-vacuous NativeNpcCatalog.fromWorldData check: huntable NPC known vs missing NPC unknown.
    const worldNpcCat = worldAddon.NativeNpcCatalog.fromWorldData(localWorld);
    const profI32 = new Int32Array(4);
    const profF64 = new Float64Array(62);
    profF64[0] = 40; profF64[1] = 2000; profF64[2] = 1000; profF64[3] = 1000;
    profF64[4] = 300; profF64[5] = 10; profF64[6] = 100; profF64[11] = 300; profF64[12] = 300;
    profF64[15] = 30; profF64[16] = 300; profF64[17] = 10; profF64[18] = 100; profF64[23] = 300;
    profF64[24] = 300; profF64[27] = 30; profF64[28] = 95; profF64[29] = 90; profF64[30] = 600;
    profF64[31] = 40; profF64[32] = 125; profF64[35] = 1; profF64[46] = 1; profF64[47] = 1;
    for (let k = 48; k < 56; k++) profF64[k] = 1;
    const probeSet = new matchupAddon.NativeMatchupProfileSet(
        1, -1, -1, profI32, profF64, 0, new Int32Array(0), new Float64Array(0)
    );
    const allowedOut = new Uint32Array(1);
    const verdictOut = new Float64Array(2);
    assert.equal(
        probeSet.evalEntryVerdict(worldNpcCat, 20100, false, 0, 1, new Uint32Array([1]), new Float64Array([1]), allowedOut, verdictOut),
        1,
        'NativeNpcCatalog.fromWorldData must resolve registered NPC 20100'
    );
    assert.ok(verdictOut[0] > 0, 'registered NPC verdict efficiency must be positive');
    assert.equal(
        probeSet.evalEntryVerdict(worldNpcCat, 999999, false, 0, 1, new Uint32Array([1]), new Float64Array([1]), allowedOut, verdictOut),
        0,
        'NativeNpcCatalog.fromWorldData must return 0 for missing NPC 999999'
    );

    // Non-vacuous NativePlannerCatalog.fromWorldData check:
    // item 1864 resolves positive yield, item 9991 (omitted overall -> 0 in planner) resolves not found!
    const worldPlanCat = worldAddon.NativePlannerCatalog.fromWorldData(localWorld);
    const spotIdx = worldPlanCat.pushSpot(
        'test_spot',
        new Float64Array([40, 40, 40, 12, 40, 40]),
        new Int32Array([2, 0, -1]),
        new Int32Array([40]),
        new Float64Array([12]),
        new Uint32Array(0)
    );
    worldPlanCat.setItemSources(
        1864,
        1,
        new Uint32Array([0, spotIdx, 20100, 1 | 8]),
        new Float64Array([40, 40, 0, 0, 0, 0, 0, 40])
    );
    worldPlanCat.setItemSources(
        9991,
        1,
        new Uint32Array([0, spotIdx, 20100, 0 | 8]),
        new Float64Array([40, 40, 0, 0, 0, 0, 0, 40])
    );
    const pF64 = new Float64Array([40, 40, 0, 0, 0, 0, 0, 0, 1, 1, 1, 1]);
    const pI32 = new Int32Array([1 | 8, 6, 0]);
    const outI32 = new Int32Array(2);
    const outF64 = new Float64Array(3);
    const found1864 = worldPlanCat.bestSourceForItem(
        1864, '1', pF64, pI32, new Uint8Array(0), new Float64Array(0), new Uint32Array(0), outI32, outF64
    );
    assert.equal(found1864, true, 'NativePlannerCatalog.fromWorldData must resolve item 1864 from shared rewards');
    assert.ok(outF64[1] > 0 && outF64[2] > 0, 'resolved spoil chance and expected yield must be positive');
    const found9991 = worldPlanCat.bestSourceForItem(
        9991, '1', pF64, pI32, new Uint8Array(0), new Float64Array(0), new Uint32Array(0), outI32, outF64
    );
    assert.equal(found9991, false, 'omitted overall (0) must yield no planner source even when stream_overall defaults to 100');

    // Negative controls + live `NativeStatCatalog.fromWorldData` checks for character/rest/formula tables.
    const emptyCharTables = {
        classVitalIds: new Uint32Array([12]),
        classVitalLens: new Uint32Array([0, 1, 1]),
        classVitalF64: new Float64Array([100, 50]),
        revitalizeHp: new Float64Array(0),
        revitalizeMp: new Float64Array(0),
        classTemplateIds: new Uint32Array(0),
        classTemplateRaces: new Uint32Array(0),
        classTemplateF64: new Float64Array(0),
        treeClassIds: new Uint32Array(0),
        treeEntryCounts: new Uint32Array(0),
        treeSkillIds: new Uint32Array(0),
        treeRowCounts: new Uint32Array(0),
        treeRowPLevels: new Float64Array(0),
        treeRowSkillLevels: new Uint32Array(0),
        treeRowPassiveFlags: new Uint8Array(0)
    };
    assert.throws(
        () => worldAddon.NativeWorldData.build(
            1, 2, false,
            new Uint32Array(0), new Uint32Array(0), new Float64Array(0),
            new Uint32Array(0), new Uint32Array(0), new Uint32Array(0),
            new Float64Array(0), new Float64Array(0), new Uint8Array(0), new Uint32Array(0),
            new Uint32Array(0), new Uint32Array(0), new Float64Array(0), new Float64Array(0),
            emptyCharTables
        ),
        'NativeWorldData.build must reject empty class vital curve length'
    );
    const charWorld = worldAddon.NativeWorldData.build(
        7, 8, false,
        new Uint32Array(0), new Uint32Array(0), new Float64Array(0),
        new Uint32Array(0), new Uint32Array(0), new Uint32Array(0),
        new Float64Array(0), new Float64Array(0), new Uint8Array(0), new Uint32Array(0),
        new Uint32Array(0), new Uint32Array(0), new Float64Array(0), new Float64Array(0),
        {
            classVitalIds: new Uint32Array([12]),
            classVitalLens: new Uint32Array([2, 2, 2]),
            classVitalF64: new Float64Array([100, 140, 60, 90, 40, 55]),
            revitalizeHp: new Float64Array([0, 2.0, 2.5]),
            revitalizeMp: new Float64Array([0, 1.0, 1.4]),
            classTemplateIds: new Uint32Array([12]),
            classTemplateRaces: new Uint32Array([0]),
            classTemplateF64: new Float64Array([22, 21, 27, 41, 20, 39, 3, 6, 54, 41, 40, 300, 333, 120]),
            treeClassIds: new Uint32Array([12]),
            treeEntryCounts: new Uint32Array([1]),
            treeSkillIds: new Uint32Array([1297]),
            treeRowCounts: new Uint32Array([2]),
            treeRowPLevels: new Float64Array([1, 2]),
            treeRowSkillLevels: new Uint32Array([1, 2]),
            treeRowPassiveFlags: new Uint8Array([1, 1])
        }
    );
    assert.equal(charWorld.classVitalsLen(), 1);
    assert.equal(charWorld.classTemplatesLen(), 1);
    assert.equal(charWorld.skillTreesLen(), 1);
    assert.equal(charWorld.treeSkillLevel(12, 2, 1297), 2);
    assert.deepEqual(Array.from(charWorld.treePassives(12, 2)), [1297, 2]);
    const worldStatCat = worldAddon.NativeStatCatalog.fromWorldData(charWorld);
    const restOut = new Float64Array(7);
    worldStatCat.evalRestDecision(
        12, 2, NaN, NaN, 1, 1, 0, 50, true, 0, new Uint32Array(3),
        0, new Uint32Array(0), new Float64Array(0), new Uint16Array(0), new Float64Array(0),
        0, new Uint32Array(0), new Uint32Array(0), restOut
    );
    assert.ok(restOut[0] > restOut[2] && restOut[1] > restOut[3], 'without standing passive seated regen beats standing');
    assert.equal(restOut[4], 0, 'sitting chosen when seated regen is faster');
    assert.ok(restOut[6] >= 8000, 'estimateRestMs enforces 8000ms floor');
    const fpOut = new Float64Array(12);
    const fpTerms = new Float64Array(29);
    fpTerms.fill(1, 6, 12);
    fpTerms[12] = 1; fpTerms[14] = 1; fpTerms[16] = 1; fpTerms[18] = 1; fpTerms[20] = 1;
    fpTerms[22] = 1; fpTerms[23] = 1; fpTerms[26] = 1; fpTerms[27] = 1;
    worldStatCat.evalFormulaPower(
        12, 2, true,
        new Float64Array([22, 21, 27, 41, 20, 39]),
        new Float64Array([3, 6, 54, 41, 300, 0, 0, 40]),
        fpTerms, fpOut
    );
    assert.ok(fpOut[0] > 100 && fpOut[10] === 27 && fpOut[11] === 39, 'evalFormulaPower reads shared class vitals and returns CON/MEN');

    // Standing-wins Clear Mind case at the N-API level (regMpAdd +5 when seated == false).
    const clearMindCond = new Uint32Array(10);
    clearMindCond[0] = 4; // COND_REQ_SEATED_FALSE
    clearMindCond[8] = 0;
    clearMindCond[9] = 1;
    worldStatCat.registerPassive(
        1297, 2,
        new Uint32Array(8), 0, 0, 1,
        clearMindCond, new Float64Array([0]),
        new Uint16Array([67]), new Float64Array([5.0])
    );
    worldStatCat.evalRestDecision(
        12, 2, NaN, NaN, 1, 1, 0, 50, true, 0, new Uint32Array(3),
        0, new Uint32Array(0), new Float64Array(0), new Uint16Array(0), new Float64Array(0),
        1, new Uint32Array([1297]), new Uint32Array([2]), restOut
    );
    assert.equal(restOut[4], 1, 'standing wins at N-API level when Clear Mind makes standing MP faster');
    assert.ok(restOut[3] > restOut[1], 'standing MP tick exceeds seated MP tick with Clear Mind');

    // Posture saturation: posture=256 must NOT wrap to 0 (seated); must fall back to standing (x1.1).
    const pos256 = new Float64Array(2);
    const posStand = new Float64Array(2);
    worldStatCat.evalRestRegen(
        12, 2, NaN, NaN, 256, 1, 1, 0, new Uint32Array(3),
        0, new Uint32Array(0), new Float64Array(0), new Uint16Array(0), new Float64Array(0),
        0, new Uint32Array(0), new Uint32Array(0), pos256
    );
    worldStatCat.evalRestRegen(
        12, 2, NaN, NaN, 1, 1, 1, 0, new Uint32Array(3),
        0, new Uint32Array(0), new Float64Array(0), new Uint16Array(0), new Float64Array(0),
        0, new Uint32Array(0), new Uint32Array(0), posStand
    );
    assert.equal(pos256[0], posStand[0], 'posture 256 saturates to standing HP regen');
    assert.equal(pos256[1], posStand[1], 'posture 256 saturates to standing MP regen');

    // Explicit empty setRevitalizeHp/Mp on fromWorldData catalog clears world revitalize to 0.
    worldStatCat.setRevitalizeHp(new Float64Array(0));
    worldStatCat.setRevitalizeMp(new Float64Array(0));
    worldStatCat.evalRestRegen(
        12, 2, NaN, NaN, 0, 1, 1, 0, new Uint32Array(3),
        0, new Uint32Array(0), new Float64Array(0), new Uint16Array(0), new Float64Array(0),
        0, new Uint32Array(0), new Uint32Array(0), pos256
    );
    assert.equal(pos256[0], 0, 'empty setRevitalizeHp overrides shared world hp to 0');
    assert.equal(pos256[1], 0, 'empty setRevitalizeMp overrides shared world mp to 0');
}

async function runCrossThreadWorldDataShareTest() {
    const workerScript = `(() => {
        const { parentPort, workerData } = require('node:worker_threads');
        const path = require('node:path');
        const ROOT = workerData.root;
        require(path.join(ROOT, 'src', 'Global'));
        const DataCache = invoke('GameServer/DataCache');
        DataCache.init({ validate: false });
        const WorldDataNative = require(path.join(ROOT, 'src', 'GameServer', 'WorldDataNative'));
        const ItemTemplateIndex = require(path.join(ROOT, 'src', 'GameServer', 'Item', 'ItemTemplateIndex'));
        const HuntingTargetPolicy = invoke('GameServer/Bot/AI/BotHuntingTargetPolicy');

        if (workerData.mode === 'pre_boot_reward_mutate') {
            const r0 = DataCache.npcRewards.find((r) => Array.isArray(r.rewards) && r.rewards.length > 0);
            const idx = DataCache.npcRewards.indexOf(r0);
            DataCache.npcRewards[idx] = {
                ...r0,
                rewards: r0.rewards.map((g) => ({ ...g, overall: 0 }))
            };
            ItemTemplateIndex.invalidate(DataCache.npcRewards);
            const st = WorldDataNative.current();
            parentPort.postMessage({ instanceId: st.instanceId });
            return;
        }
        if (workerData.mode === 'edge_cases') {
            const ColdNative = require(path.join(ROOT, 'src', 'GameServer', 'Bot', 'Population', 'ColdCombatProfileNative'));
            const ColdRest = require(path.join(ROOT, 'src', 'GameServer', 'Bot', 'Population', 'ColdRest'));
            const baseKit = {
                version: 1, capturedAt: 0, classId: undefined, characterId: null,
                base: { str: 40, dex: 30, con: 43, int: 21, wit: 11, men: 25, pAtk: 4, mAtk: 6, pDef: 80, mDef: 41, crit: 40, atkSpd: 300 },
                equipment: {}, skills: [], level: 40, race: 0
            };
            const missingClassRunSpd = ColdNative.profileNumbers(baseKit, [], 0, { night: false }).runSpd;
            const negClassRunSpd = ColdNative.profileNumbers({ ...baseKit, classId: -1 }, [], 0, { night: false }).runSpd;
            const missingClassRestHp = ColdRest.coldRestRegenPerTick({ level: 40 }, { timestamp: 0 }).hp;
            const negClassTreeLen = ColdRest.treeProfile(-1, 40).skills.length;
            const coercedRest = ColdRest.coldRestRegenPerTick({ level: 40, classId: 12 }, { hpMultiplier: '2', timestamp: 0 }).hp;
            const baseRest = ColdRest.coldRestRegenPerTick({ level: 40, classId: 12 }, { timestamp: 0 }).hp;
            const undefMissing = ColdRest.restRegenPerTick({ level: 40, classId: 12 }, undefined, 100, { timestamp: 0 });
            const nullMissing = ColdRest.restSeconds({ level: 40, classId: 12 }, null, 100, { timestamp: 0 });
            const nonTypedBufPower = ColdNative.evalFormulaPower(
                { level: 40, classId: 12, nativeBuf: new Array(29).fill(1) },
                {}, baseKit.base, baseKit.base, true
            );

            // Plain-object revitalize boundary (key 1024 ignored, key 1023 accepted) + NaN non-thrash.
            const origRev = DataCache.revitalize;
            DataCache.revitalize = { hp: { 1023: 3.0, 1024: 5.0 }, mp: { 1: 1.0 } };
            const revBoundaryOk = WorldDataNative.current().epoch > 0;
            DataCache.revitalize = { hp: NaN, mp: NaN };
            const e1 = WorldDataNative.current().epoch;
            const e2 = WorldDataNative.current().epoch;
            DataCache.revitalize = origRev;

            // Out-of-range skill level (> 0xFFFF) in skillTree must not collide with (sid+1, lv-65536).
            const origTree = DataCache.skillTree;
            const origSkills = DataCache.skills;
            DataCache.skills = [
                { selfId: 1, template: { passive: true }, levels: [{ level: 1 }] },
                { selfId: 2, template: { passive: true }, levels: [{ level: 1 }] },
                ...origSkills
            ];
            DataCache.skillTree = [
                { classId: 12, skills: [{ selfId: 1, levels: [{ pLevel: 1, level: 70000 }] }] }
            ];
            ColdRest.coldRestRegenPerTick({ level: 40, classId: 12 }, { timestamp: 0 });
            const collidedTick = ColdRest.coldRestRegenPerTick(
                { level: 40, classId: 12 },
                { profile: { skills: [{ selfId: 2, level: 4464, passive: true }], equipment: {}, effects: [] }, timestamp: 0 }
            );
            DataCache.skillTree = origTree;
            DataCache.skills = origSkills;

            // Prepending { classId: undefined } to classTemplates must NOT overwrite class 0 (first-match-wins).
            const origCt = DataCache.classTemplates;
            const c0HpBefore = ColdRest.coldRestRegenPerTick({ level: 40, classId: 0 }, { timestamp: 0 }).hp;
            DataCache.classTemplates = [{ classId: undefined, base: { con: 99, men: 99 }, speed: { run: 222 } }, ...origCt];
            const c0HpAfter = ColdRest.coldRestRegenPerTick({ level: 40, classId: 0 }, { timestamp: 0 }).hp;
            DataCache.classTemplates = origCt;

            // Duplicate non-passive skill appended to DataCache.skills must NOT shadow first passive row;
            // non-finite tree row level must return 0 in treeSkillLevel and 1 in treePassives.
            DataCache.skills = [...origSkills, { selfId: 214, template: { passive: false }, levels: [{ level: 1 }] }];
            const firstMatchPassive214 = Array.from(WorldDataNative.current().treePassives(12, 50)).includes(214);
            DataCache.skills = origSkills;
            DataCache.skillTree = [{ classId: 12, skills: [{ selfId: 214, levels: [{ pLevel: 1, level: undefined }] }] }];
            const undefTreeLv = WorldDataNative.current().treeSkillLevel(12, 5, 214);
            const undefPassivePairs = Array.from(WorldDataNative.current().treePassives(12, 5));
            DataCache.skillTree = origTree;

            parentPort.postMessage({
                missingClassRunSpd,
                negClassRunSpd,
                missingClassRestHp,
                negClassTreeLen,
                coercedRatio: coercedRest / baseRest,
                undefMissingHp: undefMissing.hp,
                nullMissingSec: nullMissing,
                nonTypedBufMaxHp: nonTypedBufPower.maxHp,
                revBoundaryOk,
                nanStable: e1 === e2,
                collidedOk: Number.isFinite(collidedTick.hp),
                class0Unshadowed: c0HpBefore === c0HpAfter,
                firstMatchPassive214,
                undefTreeLv,
                undefPassivePairs
            });
            return;
        }
        if (workerData.mode === 'pre_boot_revitalize_mutate') {
            DataCache.revitalize = { ...DataCache.revitalize, mp: DataCache.revitalize.mp.map((v) => v * 2) };
            const st = WorldDataNative.current();
            parentPort.postMessage({ instanceId: st.instanceId });
            return;
        }
        if (workerData.mode === 'pre_boot_hook_patch') {
            HuntingTargetPolicy.canHunt = () => false;
            const st = WorldDataNative.current();
            WorldDataNative.ensureNpc(st, workerData.probeNpcId);
            parentPort.postMessage({ instanceId: st.instanceId });
            return;
        }

        const st1 = WorldDataNative.current();
        const result = {
            instanceId: st1.instanceId,
            epoch: st1.epoch,
            itemsLen: st1.world.itemsLen(),
            rewardsLen: st1.world.rewardsLen(),
            classVitalsLen: st1.world.classVitalsLen(),
            classTemplatesLen: st1.world.classTemplatesLen(),
            skillTreesLen: st1.world.skillTreesLen(),
            createItemLv41: st1.treeSkillLevel(57, 41, 172),
            sorc50HasClearMind: Array.from(st1.treePassives(12, 50)).includes(1297)
        };
        if (workerData.mode === 'register') {
            const probe = DataCache.npcs.find((n) => HuntingTargetPolicy.canHunt(n));
            const probeId = Number(probe.selfId);
            WorldDataNative.ensureNpc(st1, probeId);
            result.probeNpcId = probeId;
            result.hasProbeAfter = st1.world.hasNpc(probeId);
            result.hasProbeColdAfter = st1.world.hasNpcCold(probeId);
            // Regression check: old state handle methods remain safe after resetState().
            WorldDataNative.resetState();
            result.oldStateSafeAfterReset = st1.ensureNpc(probeId);
        } else if (workerData.mode === 'check_and_mutate') {
            result.sawProbeFromPeer = st1.world.hasNpc(workerData.probeNpcId);
            result.sawProbeColdFromPeer = st1.world.hasNpcCold(workerData.probeNpcId);
            const orig0 = DataCache.npcs[0];
            DataCache.npcs[0] = { ...orig0 };
            ItemTemplateIndex.invalidate(DataCache.npcs);
            const st2 = WorldDataNative.current();
            result.mutatedEpoch = st2.epoch;
            result.mutatedInstanceId = st2.instanceId;
            DataCache.npcs[0] = orig0;
            ItemTemplateIndex.invalidate(DataCache.npcs);
        }
        parentPort.postMessage(result);
    })();`;
    const runWorker = (workerData) => new Promise((resolve, reject) => {
        const w = new Worker(workerScript, { eval: true, workerData });
        w.on('message', resolve);
        w.on('error', reject);
        w.on('exit', (code) => {
            if (code !== 0) reject(new Error(`WorldData worker exited with code ${code}`));
        });
    });

    // Run pre-boot hook-patched worker FIRST to prove it cannot poison clean workers that boot next.
    const wHookPatch = await runWorker({ root: ROOT, mode: 'pre_boot_hook_patch', probeNpcId: 1 });
    const w1 = await runWorker({ root: ROOT, mode: 'register' });
    const w2 = await runWorker({ root: ROOT, mode: 'check_and_mutate', probeNpcId: w1.probeNpcId });
    const wRewardMut = await runWorker({ root: ROOT, mode: 'pre_boot_reward_mutate' });
    const wRevMut = await runWorker({ root: ROOT, mode: 'pre_boot_revitalize_mutate' });
    const wEdge = await runWorker({ root: ROOT, mode: 'edge_cases' });
    assert.ok(w1.itemsLen > 5000 && w1.rewardsLen > 3000, 'real datapack loaded into StaticWorldData');
    assert.equal(wEdge.missingClassRunSpd, 0, 'undefined classId must not alias class 0 runSpd');
    assert.equal(wEdge.negClassRunSpd, 0, 'negative classId must not alias class 0 runSpd');
    assert.ok(wEdge.missingClassRestHp < 6, 'undefined classId rest regen uses fallback CON=1, not Human Fighter CON=43');
    assert.equal(wEdge.negClassTreeLen, 0, 'negative classId treeProfile must be empty');
    assert.ok(Math.abs(wEdge.coercedRatio - 2) < 1e-12, 'string hpMultiplier coerces cleanly');
    assert.ok(wEdge.undefMissingHp > 0 && Number.isFinite(wEdge.nullMissingSec), 'undefined/null missingHp coerce cleanly');
    assert.ok(wEdge.nonTypedBufMaxHp > 0, 'non-Float64Array terms.nativeBuf falls back cleanly');
    assert.equal(wEdge.revBoundaryOk, true, 'plain-object revitalize key 1024 does not exceed MAX_WORLD_REVITALIZE_LEN');
    assert.equal(wEdge.nanStable, true, 'NaN revitalize does not thrash WorldDataNative.current()');
    assert.equal(wEdge.collidedOk, true, 'out-of-range tree passive level (> 0xFFFF) does not collide in registeredPassives');
    assert.equal(wEdge.class0Unshadowed, true, 'invalid classTemplate classId must not overwrite class 0');
    assert.equal(wEdge.firstMatchPassive214, true, 'packCharacterTables must use first-match skill lookup');
    assert.equal(wEdge.undefTreeLv, 0, 'non-finite tree row level yields 0 in treeSkillLevel');
    assert.deepEqual(wEdge.undefPassivePairs, [], 'non-finite tree row level is ineligible in SkillRankIndex and omitted from treePassives');
    assert.equal(w1.classVitalsLen, 89, 'all 89 C4 class vitals loaded into shared StaticWorldData');
    assert.equal(w1.classTemplatesLen, 89, 'all 89 C4 class templates loaded into shared StaticWorldData');
    assert.ok(w1.skillTreesLen >= 89, 'merged cold-lineage skill trees loaded into shared StaticWorldData');
    assert.equal(w1.createItemLv41, 4, 'Warsmith lv41 Create Item matches skill tree');
    assert.equal(w1.sorc50HasClearMind, true, 'Sorcerer lv50 treePassives includes Clear Mind (1297)');
    assert.ok(w1.probeNpcId > 0, 'found real huntable probe NPC in DataCache.npcs');
    assert.equal(w1.hasProbeAfter, true, 'worker 1 populated probe NPC into shared StaticWorldData');
    assert.equal(w1.hasProbeColdAfter, true, 'worker 1 populated probe NPC cold skills into shared StaticWorldData');
    assert.equal(w1.oldStateSafeAfterReset, true, 'old state handle ensureNpc remains bound after resetState');
    assert.notEqual(wHookPatch.instanceId, w1.instanceId, 'pre-boot monkey-patched worker must not poison canonical shared Arc');
    assert.equal(w2.instanceId, w1.instanceId, 'worker 2 must attach zero-copy to the exact same Arc<StaticWorldData>');
    assert.equal(w2.sawProbeFromPeer, true, 'worker 2 must immediately observe NPC registered by worker 1');
    assert.equal(w2.sawProbeColdFromPeer, true, 'worker 2 must immediately observe NPC cold skills registered by worker 1');
    assert.ok(w2.mutatedEpoch > w2.epoch, 'replacing DataCache.npcs row must bump WorldDataNative epoch');
    assert.notEqual(w2.mutatedInstanceId, w1.instanceId, 'mutated fixture must isolate into a local Arc<StaticWorldData>');
    assert.notEqual(wRewardMut.instanceId, w1.instanceId, 'mutating reward overall before boot must produce distinct fingerprint');
    assert.notEqual(wRevMut.instanceId, w1.instanceId, 'mutating revitalize.mp before boot must produce distinct fingerprint');

    // M2B-1: C4ProtocolNative Blowfish-ECB, XOR cipher, Auth codecs, and FFI boundary guards.
    const C4ProtocolNative = require('../src/C4ProtocolNative');
    const c4Addon = NativeAddon.requireAddon(C4ProtocolNative.REQUIRED_EXPORTS);
    assert.ok(c4Addon && typeof c4Addon.c4BlowfishEncipher === 'function');

    // Canonical OpenSSL bf-ecb + swap32 vector (positive control + roundtrip + Uint8Array key).
    const l2Key = '[;\']94-31==-%&@!^+]\u0000';
    const authPlain = Buffer.from('0b010203040000000000000000000000', 'hex');
    const authEnc = C4ProtocolNative.blowfishEncipher(l2Key, authPlain);
    assert.deepEqual(authEnc, Buffer.from('99a55f0dd86cea71183028f621087eaf', 'hex'));
    assert.deepEqual(C4ProtocolNative.blowfishDecipher(l2Key, authEnc), authPlain);
    const rawKeyBuf = Buffer.from([1, 2, 3, 4, 5, 6, 7, 8]);
    const rawKeyU8 = new Uint8Array([1, 2, 3, 4, 5, 6, 7, 8]);
    assert.deepEqual(
        C4ProtocolNative.blowfishEncipher(rawKeyU8, authPlain),
        C4ProtocolNative.blowfishEncipher(rawKeyBuf, authPlain),
        'Uint8Array Blowfish key must be treated as raw bytes matching Buffer'
    );
    // Negative controls: invalid key types, bad key length & unaligned data must throw cleanly.
    assert.throws(() => C4ProtocolNative.blowfishEncipher(null, authPlain), TypeError);
    assert.throws(() => C4ProtocolNative.blowfishEncipher(undefined, authPlain), TypeError);
    assert.throws(() => C4ProtocolNative.blowfishEncipher(Buffer.alloc(0), authPlain), /key length/);
    assert.throws(() => C4ProtocolNative.blowfishEncipher(Buffer.alloc(57, 1), authPlain), /key length/);
    assert.throws(() => C4ProtocolNative.blowfishDecipher(l2Key, Buffer.alloc(7)), /multiple of 8/);

    // NativeC4XorCipher disabled no-op + independent 2-packet C4 rolling vector + bad key guard.
    const xorKey = Buffer.from([0x94, 0x35, 0x00, 0x00, 0xa1, 0x6c, 0x54, 0x87]);
    const srvXor = C4ProtocolNative.createXorCipher(xorKey);
    const cliXor = C4ProtocolNative.createXorCipher(xorKey);
    assert.equal(srvXor.isEnabled(), false);
    const pkt1Plain = Buffer.from([0x01, 0x02, 0x03, 0x04, 0x05, 0x06, 0x07, 0x08]);
    const noOpCopy = Buffer.from(pkt1Plain);
    srvXor.encryptInPlace(noOpCopy);
    assert.deepEqual(noOpCopy, pkt1Plain, 'disabled XOR cipher must be a no-op');
    srvXor.enable();
    cliXor.enable();
    assert.equal(srvXor.isEnabled(), true);
    const pkt1 = Buffer.from(pkt1Plain);
    srvXor.encryptInPlace(pkt1);
    assert.deepEqual(pkt1, Buffer.from([0x95, 0xa2, 0xa1, 0xa5, 0x01, 0x6b, 0x38, 0xb7]));
    cliXor.decryptInPlace(pkt1);
    assert.deepEqual(pkt1, pkt1Plain, 'enabled XOR cipher packet 1 must roundtrip');
    const pkt2 = Buffer.alloc(8, 0);
    srvXor.encryptInPlace(pkt2);
    assert.deepEqual(
        pkt2,
        Buffer.from([0x9c, 0xa9, 0xa9, 0xa9, 0x08, 0x64, 0x30, 0xb7]),
        'C4 XOR rolling key must advance key[0..4] by packet length and keep key[4..8] fixed'
    );
    cliXor.decryptInPlace(pkt2);
    assert.deepEqual(pkt2, Buffer.alloc(8, 0), 'enabled XOR cipher packet 2 must roundtrip');
    assert.throws(() => C4ProtocolNative.createXorCipher(Buffer.alloc(4)), /8 bytes/);

    // Auth decoders positive + negative (truncated) controls.
    const ggReqBuf = Buffer.alloc(21);
    ggReqBuf[0] = 0x07;
    ggReqBuf.writeInt32LE(0x12345678, 1);
    assert.equal(C4ProtocolNative.authDecodeGg(ggReqBuf), 0x12345678);
    assert.throws(() => C4ProtocolNative.authDecodeGg(Buffer.from([0x07, 1, 2])), /unexpected EOF/);

    const loginReqBuf = Buffer.alloc(133);
    loginReqBuf[0] = 0x00;
    loginReqBuf.fill(0xab, 1, 129);
    loginReqBuf.writeInt32LE(-42, 129);
    const decodedLogin = C4ProtocolNative.authDecodeLogin(loginReqBuf);
    assert.equal(decodedLogin.sessionId, -42);
    assert.equal(decodedLogin.rsaBlock.length, 128);
    assert.equal(decodedLogin.rsaBlock[0], 0xab);
    assert.throws(() => C4ProtocolNative.authDecodeLogin(Buffer.alloc(64)), /unexpected EOF/);

    const slReqBuf = Buffer.alloc(9);
    slReqBuf[0] = 0x05;
    slReqBuf.writeInt32LE(111, 1);
    slReqBuf.writeInt32LE(222, 5);
    assert.deepEqual(C4ProtocolNative.authDecodeServerList(slReqBuf), { key1: 111, key2: 222 });
    assert.throws(() => C4ProtocolNative.authDecodeServerList(Buffer.alloc(5)), /unexpected EOF/);

    const glReqBuf = Buffer.alloc(10);
    glReqBuf[0] = 0x02;
    glReqBuf.writeInt32LE(333, 1);
    glReqBuf.writeInt32LE(444, 5);
    glReqBuf[9] = 7;
    assert.deepEqual(C4ProtocolNative.authDecodeGameLogin(glReqBuf), { key1: 333, key2: 444, serverId: 7 });
    assert.throws(() => C4ProtocolNative.authDecodeGameLogin(Buffer.alloc(9)), /unexpected EOF/);

    // GameServer encoder FFI boundary negative controls (zero panics across FFI).
    assert.throws(() => C4ProtocolNative.encodeEmpty(256), /u8 range/);
    assert.throws(() => C4ProtocolNative.encodeAttack(1, 2, 10, 0, 0, 0, 0, new Int32Array([1, 2])), /multiple of 3/);
    assert.throws(() => C4ProtocolNative.encodePartyMemberPosition(new Int32Array([1, 2, 3])), /multiple of 4/);
    assert.throws(() => C4ProtocolNative.encodeSkillCoolTime(new Int32Array([1, 2])), /multiple of 4/);
    assert.throws(() => C4ProtocolNative.encodeStatusUpdate(1, new Int32Array([9]), new Float64Array(0)), /equal length/);
    assert.throws(() => C4ProtocolNative.encodeSsqStatus(new Float64Array(4)), /16 numeric fields/);
    assert.throws(() => C4ProtocolNative.encodeCipherInit(Buffer.alloc(3)), /8 bytes/);

    // Entity, economy, and social packet encoder FFI boundary negative controls.
    assert.throws(() => C4ProtocolNative.encodeUserInfo(new Int32Array(10), new Float64Array(6), 'A', '', new Int32Array(0)), /92 elements/);
    assert.throws(() => C4ProtocolNative.encodeCharInfo(new Int32Array(10), new Float64Array(4), 'A', '', new Int32Array(0)), /42 elements/);
    assert.throws(() => C4ProtocolNative.encodeNpcInfo(new Int32Array(5), new Float64Array(3), 'N', ''), /19 elements/);
    assert.throws(() => C4ProtocolNative.encodePetInfo(new Int32Array(5), 8, 24, 'P', ''), /39 elements/);
    assert.throws(() => C4ProtocolNative.encodePetStatusUpdate(new Int32Array(4)), /15 elements/);
    assert.throws(() => C4ProtocolNative.encodeCharSelectInfo(['A'], [], new Int32Array(47), new Float64Array(4)), /1 elements/);
    assert.throws(() => C4ProtocolNative.encodeCharSelected(new Int32Array(5), 100, 50, 'A', ''), /21 elements/);
    assert.throws(() => C4ProtocolNative.encodeItemsList(false, new Float64Array(3)), /multiple of 8/);
    assert.throws(() => C4ProtocolNative.encodeTradeOwnAdd(new Float64Array(3)), /7 elements/);
    assert.throws(() => C4ProtocolNative.encodeMultiSellList(1, 1, true, 40, new Int32Array([100000, 1, 0, 0, 1, 2]), new Int32Array([1, 0, 1])), /ingredients count mismatch/);
    assert.throws(() => C4ProtocolNative.encodeMultiSellList(1, 1, true, 40, new Int32Array([100000, 1, 0, 0, 1, -1]), new Int32Array(0)), /non-negative/);
    assert.throws(() => C4ProtocolNative.encodeAbnormalStatusUpdate(new Int32Array([1, 2])), /multiple of 3/);
    assert.throws(() => C4ProtocolNative.encodeHennaInfo(new Int32Array(4), new Int32Array(0)), /6 elements/);
    assert.throws(() => C4ProtocolNative.encodeMacroListPacket(1, 1, true, 1, 'm', '', '', 0, new Int32Array([1, 2, 3]), []), /1 elements/);
    assert.throws(() => C4ProtocolNative.encodePartySmallWindowAll(1, 0, ['A'], new Int32Array(4)), /9 elements/);
    assert.throws(() => C4ProtocolNative.encodePledgeShowMemberListAll(new Int32Array(4), 'C', 'L', '', [], new Int32Array(0)), /9 elements/);
    assert.throws(() => C4ProtocolNative.encodeQuestList(new Int32Array([1])), /multiple of 2/);
    assert.throws(() => C4ProtocolNative.encodeShortcutInit(new Int32Array([1, 2])), /multiple of 5/);
    assert.throws(() => C4ProtocolNative.encodeSkillsList(new Int32Array([1, 2])), /multiple of 3/);

    // NetTokioNative FFI boundary checks (NativeTcpFramer + NativeTcpServer).
    const NetTokioNative = require('../src/NetTokioNative');
    const framer = NetTokioNative.createTcpFramer();
    const pushed = framer.push(Buffer.from([4, 0, 0x0a, 0x0b]));
    assert.equal(pushed.frames.length, 1);
    assert.deepEqual(pushed.frames[0], Buffer.from([4, 0, 0x0a, 0x0b]));
    assert.equal(pushed.invalidSize, undefined);
    const badFrame = framer.push(Buffer.from([0, 0]));
    assert.equal(badFrame.invalidSize, 0);
    assert.equal(framer.pendingBytes(), 0);
    assert.throws(() => NetTokioNative.bindTcpServer('127.0.0.1', 65536, () => {}), RangeError);
    assert.throws(() => NetTokioNative.bindTcpServer('127.0.0.1', '', () => {}), RangeError);
    assert.throws(() => NetTokioNative.bindTcpServer('127.0.0.1', null, () => {}), RangeError);
    assert.throws(() => NetTokioNative.bindTcpServer('127.0.0.1', false, () => {}), RangeError);
    const netAddon = NativeAddon.requireAddon(['NativeTcpServer']);
    assert.throws(() => netAddon.NativeTcpServer.bind('127.0.0.1', 65536, () => {}), /0\.\.=65535/);
    assert.throws(() => netAddon.NativeTcpServer.bind('127.0.0.1', -4294967296, () => {}), /0\.\.=65535/);
    assert.throws(() => netAddon.NativeTcpServer.bind('127.0.0.1', Number.NaN, () => {}), /0\.\.=65535/);
    assert.throws(() => netAddon.NativeTcpServer.bind('127.0.0.1', 1.5, () => {}), /0\.\.=65535/);
    assert.throws(() => netAddon.NativeTcpServer.bind('127.0.0.1', -1, () => {}), /0\.\.=65535/);
    const probeSrv = NetTokioNative.bindTcpServer('127.0.0.1', 0, () => {});
    try {
        assert.ok(probeSrv.port() > 0);
        assert.equal(probeSrv.connectionCount(), 0);
        assert.throws(() => probeSrv.send(0, Buffer.alloc(1)), /positive safe integer/);
        assert.throws(() => probeSrv.send(Number.NaN, Buffer.alloc(1)), /positive safe integer/);
        assert.throws(() => probeSrv.end(-1, null), /positive safe integer/);
        assert.throws(() => probeSrv.closeConnection(1.5), /positive safe integer/);
        assert.equal(probeSrv.send(999999, Buffer.alloc(1)), false);
        assert.equal(probeSrv.closeConnection(999999), false);
    } finally {
        probeSrv.close();
    }

    // M2B-4 GameServer request decoder & SSQ status FFI boundary checks.
    const Frame = require('../src/Packet/Frame');
    const actionBuf = Buffer.alloc(18);
    actionBuf[0] = 0x04;
    actionBuf.writeInt32LE(20001, 1);
    actionBuf.writeInt32LE(100, 5);
    actionBuf.writeInt32LE(-200, 9);
    actionBuf.writeInt32LE(-3400, 13);
    actionBuf[17] = 1;
    const decAction = C4ProtocolNative.decodeFields(actionBuf, 'ddddc');
    assert.deepEqual(decAction.ints, [20001, 100, -200, -3400, 1]);
    assert.equal(decAction.endOffset, 18);
    assert.throws(() => C4ProtocolNative.decodeFields(actionBuf, 'x'), /unsupported field spec/);
    assert.throws(() => C4ProtocolNative.decodeFields(Buffer.from([0x04, 1, 2]), 'd'), /unexpected EOF/);

    // Unterminated UTF-16LE string must throw Frame.unterminated and increment refusal counter.
    const beforeUnterm = Frame.refusals().unterminated;
    assert.throws(
        () => C4ProtocolNative.decodeSpeak(Buffer.from([0x38, 0x41, 0x00, 0x42, 0x00])),
        (err) => err && err.code === 'PACKET_STRING_UNTERMINATED'
    );
    assert.equal(Frame.refusals().unterminated, beforeUnterm + 1);

    // Raw N-API f64 integer validation & paired positive controls for all 15 M2B-4 decoders.
    const reqAddon = NativeAddon.requireAddon(['c4DecodePurchase', 'c4DecodePrivateStoreBuyRows', 'c4DecodeSetPledgeCrest']);
    assert.throws(() => reqAddon.c4DecodePurchase(Buffer.alloc(9), -1), /non-negative 32-bit integer/);
    assert.throws(() => reqAddon.c4DecodePurchase(Buffer.alloc(9), Number.NaN), /non-negative 32-bit integer/);
    assert.throws(() => reqAddon.c4DecodePurchase(Buffer.alloc(9), 1.5), /non-negative 32-bit integer/);
    assert.throws(() => reqAddon.c4DecodePurchase(Buffer.alloc(9), -4294967296), /non-negative 32-bit integer/);
    assert.throws(() => reqAddon.c4DecodePrivateStoreBuyRows(Buffer.alloc(9), -1), /non-negative 32-bit integer/);
    assert.throws(() => reqAddon.c4DecodeSetPledgeCrest(Buffer.alloc(9), Number.NaN), /non-negative 32-bit integer/);
    assert.throws(() => C4ProtocolNative.decodePurchase(Buffer.alloc(9)), /non-negative 32-bit integer/);
    assert.throws(() => C4ProtocolNative.decodeSell(Buffer.alloc(9), null), /non-negative 32-bit integer/);
    assert.throws(() => C4ProtocolNative.decodePrivateStoreBuyRows(Buffer.alloc(9), undefined), /non-negative 32-bit integer/);
    assert.throws(() => C4ProtocolNative.decodeSetPledgeCrest(Buffer.alloc(9), null), /non-negative 32-bit integer/);

    // Speak (Tell vs normal).
    const ucs2 = (s) => Buffer.concat([Buffer.from(s, 'ucs2'), Buffer.alloc(2)]);
    const speakTell = Buffer.concat([Buffer.from([0x38]), ucs2('hi'), Buffer.from([2, 0, 0, 0]), ucs2('Alice')]);
    assert.deepEqual(C4ProtocolNative.decodeSpeak(speakTell), { text: 'hi', kind: 2, target: 'Alice' });
    const speakAll = Buffer.concat([Buffer.from([0x38]), ucs2('yo'), Buffer.from([0, 0, 0, 0])]);
    const speakAllDec = C4ProtocolNative.decodeSpeak(speakAll);
    assert.deepEqual(speakAllDec, { text: 'yo', kind: 0 });
    assert.equal(speakAllDec.target, undefined);

    // Purchase (exact length, trailing rejection, 148-slot cap).
    const purBuf = Buffer.alloc(9 + 148 * 8);
    purBuf[0] = 0x1f;
    purBuf.writeInt32LE(42, 1);
    purBuf.writeInt32LE(148, 5);
    purBuf.writeInt32LE(17, 9);
    purBuf.writeInt32LE(5, 13);
    const purRes = C4ProtocolNative.decodePurchase(purBuf, 148);
    assert.equal(purRes.listId, 42);
    assert.equal(purRes.itemsFlat.length, 296);
    assert.equal(purRes.itemsFlat[0], 17);
    assert.equal(purRes.itemsFlat[1], 5);
    assert.equal(C4ProtocolNative.decodePurchase(Buffer.concat([purBuf, Buffer.from([0])]), 148), null);

    // Sell (exact length + trailing rejection).
    const sellBuf = Buffer.alloc(9 + 12);
    sellBuf[0] = 0x1e;
    sellBuf.writeInt32LE(1, 1);
    sellBuf.writeInt32LE(1, 5);
    sellBuf.writeInt32LE(9001, 9);
    sellBuf.writeInt32LE(17, 13);
    sellBuf.writeInt32LE(3, 17);
    assert.deepEqual(Array.from(C4ProtocolNative.decodeSell(sellBuf, 148)), [9001, 17, 3]);
    assert.equal(C4ProtocolNative.decodeSell(Buffer.concat([sellBuf, Buffer.from([0])]), 148), null);

    // Warehouse lines (exact length + non-Buffer rejection).
    const whBuf = Buffer.alloc(5 + 8);
    whBuf[0] = 0x31;
    whBuf.writeInt32LE(1, 1);
    whBuf.writeInt32LE(501, 5);
    whBuf.writeInt32LE(25, 9);
    assert.deepEqual(Array.from(C4ProtocolNative.decodeWarehouseLines(whBuf)), [501, 25]);
    assert.equal(C4ProtocolNative.decodeWarehouseLines(null), null);

    // PrivateStore row decoders (including signed i16 enchant, skipped h fields, and huge-count OOM guard).
    const psBuyBuf = Buffer.alloc(9 + 12);
    psBuyBuf.writeInt32LE(101, 9);
    psBuyBuf.writeInt32LE(4, 13);
    psBuyBuf.writeInt32LE(777, 17);
    assert.deepEqual(Array.from(C4ProtocolNative.decodePrivateStoreBuyRows(psBuyBuf, 1)), [101, 4, 777]);
    assert.deepEqual(Array.from(C4ProtocolNative.decodePrivateStoreListSellRows(psBuyBuf, 1)), [101, 4, 777]);
    assert.throws(() => C4ProtocolNative.decodePrivateStoreBuyRows(psBuyBuf, 1_000_000_000), /invalid/);

    const psSellBuf = Buffer.alloc(9 + 20);
    psSellBuf.writeInt32LE(201, 9);
    psSellBuf.writeInt32LE(129, 13);
    psSellBuf.writeInt16LE(99, 17);
    psSellBuf.writeInt16LE(88, 19);
    psSellBuf.writeInt32LE(2, 21);
    psSellBuf.writeInt32LE(500, 25);
    assert.deepEqual(Array.from(C4ProtocolNative.decodePrivateStoreSellRows(psSellBuf, 1)), [201, 129, 2, 500]);

    const psListBuyBuf = Buffer.alloc(5 + 16);
    psListBuyBuf.writeInt32LE(1864, 5);
    psListBuyBuf.writeInt16LE(-32768, 9);
    psListBuyBuf.writeInt16LE(7, 11);
    psListBuyBuf.writeInt32LE(1, 13);
    psListBuyBuf.writeInt32LE(10, 17);
    assert.deepEqual(Array.from(C4ProtocolNative.decodePrivateStoreListBuyRows(psListBuyBuf, 1)), [1864, -32768, 1, 10]);

    // RecipeShopListSet.
    const rslBuf = Buffer.alloc(5 + 8);
    rslBuf.writeInt32LE(1, 1);
    rslBuf.writeInt32LE(50, 5);
    rslBuf.writeInt32LE(1200, 9);
    assert.deepEqual(Array.from(C4ProtocolNative.decodeRecipeShopListSet(rslBuf)), [50, 1200]);

    // MacroMake (positive .type property + unterminated command string negative control).
    const macroBuf = Buffer.concat([
        Buffer.from([0xc1, 0, 0, 0, 0]),
        ucs2('Heal'), ucs2('Desc'), ucs2('HL'),
        Buffer.from([2, 1, 1, 3, 0x04, 0x05, 0, 0, 0]),
        ucs2('/sit')
    ]);
    const macroParsed = C4ProtocolNative.decodeMacroMake(macroBuf);
    assert.equal(macroParsed.name, 'Heal');
    assert.equal(macroParsed.commands.length, 1);
    assert.equal(macroParsed.commands[0].type, 3);
    assert.equal(macroParsed.commands[0].command, '/sit');
    const badMacroBuf = macroBuf.subarray(0, macroBuf.length - 2);
    const beforeMacroUnterm = Frame.refusals().unterminated;
    assert.throws(() => C4ProtocolNative.decodeMacroMake(badMacroBuf), (err) => err && err.code === 'PACKET_STRING_UNTERMINATED');
    assert.equal(Frame.refusals().unterminated, beforeMacroUnterm + 1);

    // PledgeCrest (5B vs 9B), SetPledgeCrest (all 4 outcomes), PledgePower, ClanWarName.
    const crest5 = Buffer.alloc(5);
    crest5.writeInt32LE(321, 1);
    assert.deepEqual(C4ProtocolNative.decodePledgeCrest(crest5), { crestId: 321, clanId: 0 });
    const crest9 = Buffer.alloc(9);
    crest9.writeInt32LE(321, 1);
    crest9.writeInt32LE(77, 5);
    assert.deepEqual(C4ProtocolNative.decodePledgeCrest(crest9), { crestId: 321, clanId: 77 });

    assert.equal(C4ProtocolNative.decodeSetPledgeCrest(Buffer.alloc(3), 256).status, 'truncated_header');
    const crestBig = Buffer.alloc(5);
    crestBig.writeInt32LE(300, 1);
    assert.equal(C4ProtocolNative.decodeSetPledgeCrest(crestBig, 256).status, 'invalid_size');
    const crestShort = Buffer.alloc(6);
    crestShort.writeInt32LE(8, 1);
    assert.equal(C4ProtocolNative.decodeSetPledgeCrest(crestShort, 256).status, 'truncated_data');
    const crestOk = Buffer.concat([Buffer.from([0x53, 4, 0, 0, 0]), Buffer.from('DDS ')]);
    const crestOkRes = C4ProtocolNative.decodeSetPledgeCrest(crestOk, 256);
    assert.equal(crestOkRes.status, 'ok');
    assert.deepEqual(crestOkRes.data, Buffer.from('DDS '));

    const ppBuf = Buffer.alloc(13);
    ppBuf.writeInt32LE(55, 1);
    ppBuf.writeInt32LE(3, 5);
    ppBuf.writeInt32LE(0x1ff, 9);
    assert.deepEqual(C4ProtocolNative.decodePledgePower(ppBuf), { memberId: 55, action: 3, privileges: 0x1ff });
    assert.equal(C4ProtocolNative.decodePledgePower(ppBuf.subarray(0, 9)), null);

    const cwBuf = Buffer.concat([Buffer.from([0x4d]), ucs2('Alpha')]);
    assert.equal(C4ProtocolNative.decodeClanWarName(cwBuf), 'Alpha');
    assert.equal(C4ProtocolNative.decodeClanWarName(Buffer.concat([cwBuf, Buffer.from([0])])), null);

    assert.throws(() => C4ProtocolNative.encodeSsqStatusPage2(1, new Int32Array(4), new Int32Array(10), new Uint8Array(10), []), /5 elements/);
    assert.throws(() => C4ProtocolNative.encodeSsqStatusPage3(1, new Int32Array(2), new Int32Array(3), new Int32Array(3)), /3 elements/);
    assert.throws(() => C4ProtocolNative.encodeSsqStatusPage4(4, 1, 2, new Int32Array(3), new Int32Array(2)), /3 elements/);
}

async function runColdWorldCoreTest() {
    const workerScript = `
        const assert = require('node:assert/strict');
        const path = require('node:path');
        const { parentPort, workerData } = require('node:worker_threads');
        require(path.join(workerData.root, 'src/Global'));
        const DataCache = invoke('GameServer/DataCache');
        DataCache.init();
        const WorldDataNative = invoke('GameServer/WorldDataNative');
        const Drops = invoke('GameServer/Bot/Population/BackgroundDropResolver');
        const ColdKillRewards = invoke('GameServer/Bot/Population/ColdKillRewards');
        const ColdMobAction = invoke('GameServer/Bot/Population/ColdMobAction');
        const SpotRewardExpectation = require(path.join(workerData.root, 'src/GameServer/Bot/Economy/SpotRewardExpectation'));
        const ws = WorldDataNative.current();

        // Positive + negative controls for defeatedNpcId normalization (negative must not wrap to u32::MAX).
        const gremlinSpot = { id: 'cw_gremlin', avgLevel: 1, npcEntries: [{ selfId: 1, count: 1 }] };
        const negRes = Drops.rewardDataForSpot(gremlinSpot, () => 0, -1);
        assert.equal(Number(negRes?.selfId), 1, 'negative npcSelfId falls back to spot candidate roll');
        const missingRes = Drops.rewardDataForSpot({ id: 'cw_none', npcEntries: [{ selfId: 999999, count: 1 }] }, () => 0, 999999);
        assert.equal(missingRes, null, 'unknown npcSelfId returns null');

        // Custom JS rng exceptions must propagate cleanly out of Rust NativeColdWorld without swallowing.
        assert.throws(
            () => Drops.rewardDataForSpot(gremlinSpot, () => { throw new Error('custom_rng_boom'); }, 0),
            /custom_rng_boom/,
            'custom JS rng error must propagate from resolveRewardNpcId'
        );
        assert.throws(
            () => ColdKillRewards.roll({
                spot: gremlinSpot,
                kills: [{ npcSelfId: 1 }],
                killerLevel: 1,
                rng: () => { throw new Error('kill_rng_boom'); }
            }),
            /kill_rng_boom/,
            'custom JS rng error must propagate from rollColdKills'
        );

        // Boundary validation: undersized native buffers must throw clean napi errors (never panic).
        assert.throws(() => ws.coldWorld.actionMix(1, new Float64Array(4), new Uint32Array(4), new Float64Array(9), new Float64Array(8)), /too small/);
        assert.throws(() => ws.coldWorld.actionMix(1, new Float64Array(34), new Uint32Array(4), new Float64Array(9), new Float64Array(2)), /too small/);
        assert.throws(() => ws.coldWorld.expectedNpcReward(1, 1, 1, new Float64Array(6), new Float64Array(3)), /out_f64/);
        assert.throws(() => ws.coldWorld.controlLandChance(new Float64Array(3), new Uint32Array(2)), /too small/);

        // Positive + negative control for SpotRewardExpectation analytical valuation.
        const ev = SpotRewardExpectation.value(gremlinSpot, 1);
        assert.ok(ev && ev.adena > 0 && ev.drop > 0 && ev.load > 0 && ev.spoil === 0, 'positive control: Gremlin expectation');
        assert.equal(SpotRewardExpectation.value({ id: 'cw_empty', npcEntries: [] }, 1), null, 'negative control: empty spot');
        assert.equal(SpotRewardExpectation.value('non_object_spot', 1), null, 'negative control: truthy non-object spot returns null');

        // Exact C4 base-stat resist translation (CON / MEN / WIT / NONE) via native controlLandChance.
        const ctrlP = new Float64Array([50, 100, 100, 40, 40, 40, 2, 0, 1, 43]);
        const conCh = ws.coldWorld.controlLandChance(ctrlP, new Uint32Array([1, 1]));
        const menCh = ws.coldWorld.controlLandChance(ctrlP, new Uint32Array([1, 2]));
        const witCh = ws.coldWorld.controlLandChance(ctrlP, new Uint32Array([1, 3]));
        const noneCh = ws.coldWorld.controlLandChance(ctrlP, new Uint32Array([1, 0]));
        assert.ok(Math.abs(conCh - 38.6370135) < 1e-4, 'CON base-stat resist applies CON bonus table');
        assert.ok(Math.abs(menCh - 39.6795522) < 1e-4, 'MEN base-stat resist applies MEN bonus table');
        assert.ok(Math.abs(witCh - 12.8886396) < 1e-4, 'WIT base-stat resist applies WIT bonus table');
        assert.ok(Math.abs(noneCh - 52.0) < 1e-6, 'NONE base-stat resist leaves base chance unscaled');

        // maxItems NaN and fractional parity in rollRewardsForFight.
        const nanMax = Drops.rollRewardsForFight({ spot: gremlinSpot, killerLevel: 1, npcSelfId: 1, rng: () => 0, maxItems: NaN });
        assert.equal(nanMax.items.length, 0, 'maxItems=NaN yields 0 non-adena items');
        const halfMax = Drops.rollRewardsForFight({ spot: gremlinSpot, killerLevel: 1, npcSelfId: 1, rng: () => 0, maxItems: 0.5 });
        assert.equal(halfMax.items.length, 1, 'maxItems=0.5 rounds up via ceil to 1 item');

        // In-place spot mutation must not return stale packed entries.
        const mutSpot = { id: 'cw_mut', avgLevel: 1, npcEntries: [{ selfId: 1, count: 1 }] };
        assert.equal(Number(Drops.rewardDataForSpot(mutSpot, () => 0, 0)?.selfId), 1);
        mutSpot.npcEntries[0].selfId = 1509;
        assert.equal(Number(Drops.rewardDataForSpot(mutSpot, () => 0, 0)?.selfId), 1509, 'in-place npcEntries mutation takes effect immediately');

        // Monkey-patched Math.random must be respected instead of bypassed by Rust FastRng.
        const origRandom = Math.random;
        let patchedCalls = 0;
        Math.random = () => { patchedCalls++; return 0.0; };
        try {
            Drops.rewardDataForSpot(gremlinSpot, Math.random, 0);
            assert.ok(patchedCalls > 0, 'monkey-patched Math.random must be invoked');
        } finally {
            Math.random = origRandom;
        }

        // Duplicate selfId empty-first + non-empty-second name lookup, drop-name override isolation, and push invalidation.
        const origRewardsLen = DataCache.npcRewards.length;
        try {
            const dupId = 993101;
            const ovId = 993102;
            DataCache.npcRewards.push(
                { selfId: dupId, template: { name: 'Synthetic Dup Mob' }, rewards: [], spoils: [] },
                { selfId: dupId, template: { name: 'Synthetic Dup Mob' }, rewards: [{ overall: 100, items: [{ selfId: 57, min: 500, max: 500, chance: 100 }] }], spoils: [] },
                { selfId: ovId, template: { name: 'Synthetic Ov Mob' }, rewards: [{ overall: 100, items: [{ selfId: 1864, min: 1, max: 1, chance: 100 }] }], spoils: [] },
                { selfId: ovId, template: { name: 'Synthetic Ov Mob' }, rewards: [{ overall: 100, items: [{ selfId: 1864, name: 'SYNTH_BLEED', min: 1, max: 1, chance: 100 }] }], spoils: [] }
            );
            const dupSpot = { id: 'cw_dup', avgLevel: 1, npcNames: ['Synthetic Dup Mob'] };
            const dupRoll = Drops.rollRewardsForFight({ spot: dupSpot, killerLevel: 1, npcSelfId: 0, rng: () => 0 });
            assert.equal(dupRoll?.adena, 500, 'name-resolved duplicate selfId uses non-empty second row');
            const ovRoll = Drops.rollRewardsForFight({ spot: { id: 'cw_ov', avgLevel: 1, npcEntries: [{ selfId: ovId, count: 1 }] }, killerLevel: 1, npcSelfId: ovId, rng: () => 0 });
            assert.notEqual(ovRoll?.items?.[0]?.name, 'SYNTH_BLEED', 'second duplicate row drop-name override must not bleed onto first row');
            // Push another duplicate row onto existing selfId and verify WorldDataNative.current() invalidates.
            const prevEpoch = WorldDataNative.current().epoch;
            DataCache.npcRewards.push({ selfId: dupId, template: { name: 'Synthetic Dup Extra' }, rewards: [], spoils: [] });
            assert.ok(WorldDataNative.current().epoch > prevEpoch, 'pushing duplicate selfId onto DataCache.npcRewards invalidates WorldDataNative');
        } finally {
            DataCache.npcRewards.length = origRewardsLen;
            WorldDataNative.resetState();
        }

        // Lazy ColdMobAction.coldMobFight.skills getter, actionMix missing accur/evasion/mDef, reachOf undefined atkRadius, hitSucceeds strict <, and dual-throw error priority.
        const casterNpc = DataCache.npcs.find((n) => {
            if (n.template?.ai && String(n.template.ai).toLowerCase() !== 'mage') return false;
            const sks = invoke('GameServer/Npc/NpcSkills').combatSkillsFor({ fetchSelfId: () => Number(n.selfId) });
            return sks.some((s) => s.fetchTargetKind?.() === 'enemy' && s.fetchSpell?.() === true
                && Number(s.fetchDistance?.()) >= 200 && !s.fetchSemantic?.()?.effect);
        });
        assert.ok(casterNpc, 'datapack contains a ranged spellcasting monster');
        const casterStats = invoke('GameServer/Bot/Population/ColdCombatProfile').npcCombatStats(casterNpc);
        const fight = ColdMobAction.coldMobFight(casterStats);
        assert.equal(fight.hasSkills, true);
        assert.equal(ColdMobAction.meleeOnly(casterStats), false, 'ranged spellcaster is not meleeOnly');
        assert.ok(ColdMobAction.reachOf(casterStats, fight) >= 200, 'ranged spellcaster reach >= 200');
        assert.ok(ColdMobAction.reachOf({ ...casterStats, atkRadius: undefined }, fight) >= 200, 'reachOf scans skills when atkRadius is undefined');
        assert.ok(Array.isArray(fight.skills) && fight.skills.length > 0, 'lazy .skills getter returns combat skill list');

        // actionMix with missing profile.mDef excludes spells; missing accur/evasion uses expectedHitChance = 1.0.
        const noMdefMix = ColdMobAction.actionMix(casterStats, { profile: { level: 40, pDef: 200, maxHp: 1000, dex: 30, effects: [], skills: [] } }, 0, fight);
        assert.equal(noMdefMix.spellPerAction, 0, 'actionMix excludes spells when profile.mDef is missing');
        const noAccMix = ColdMobAction.actionMix(
            { selfId: 0, level: 10, pAtk: 100, pAtkRnd: 0, atkSpd: 300, castSpd: 333, critRate: 0, atkRadius: 40 },
            { profile: { level: 10, pDef: 100, mDef: 100, maxHp: 1000, dex: 30, effects: [], skills: [] } }
        );
        assert.ok(Math.abs(noAccMix.perAction - 70) < 1e-6, 'actionMix uses expectedHitChance=1.0 when accur/evasion omitted');

        // hitSucceeds strict '<': rng() === hitChance (0.8) must miss (0 damage), 0.7999 must hit.
        const bareMob = { selfId: 0, level: 10, pAtk: 100, pAtkRnd: 0, atkSpd: 300, castSpd: 333, accur: 80, critRate: 0, maxHp: 100, maxMp: 0, revMp: 0 };
        const bareTarget = { state: { characterId: 1 }, profile: { level: 10, pDef: 100, mDef: 100, evasion: 80, maxHp: 1000, dex: 30, effects: [], skills: [] } };
        const missHit = ColdMobAction.coldMobAction(bareMob, ColdMobAction.coldMobFight(bareMob), bareTarget, { time: 0, at: 0, rng: () => 0.8 });
        assert.equal(missHit.damage, 0, 'rng() === hitChance must miss');
        const landHit = ColdMobAction.coldMobAction(bareMob, ColdMobAction.coldMobFight(bareMob), bareTarget, { time: 0, at: 0, rng: () => 0.7999 });
        assert.equal(landHit.damage, 70, 'positive control: rng() < hitChance must hit');

        // Dual-throw priority: when resist lookup fails on a debuff skill, first error propagates without extra rng draw.
        const debuffNpc = DataCache.npcs.find((n) => {
            const sks = invoke('GameServer/Npc/NpcSkills').combatSkillsFor({ fetchSelfId: () => Number(n.selfId) });
            const hasBuff = sks.some((s) => s.fetchTargetKind?.() === 'self' && s.fetchSemantic?.()?.effectType === 'buff' && s.fetchSemantic?.()?.effect);
            if (hasBuff) return false;
            return sks.some((s) => s.fetchTargetKind?.() === 'enemy' && ['hard_control', 'sleep', 'root', 'mute', 'debuff'].includes(invoke('GameServer/Npc/NpcCombatChoice').category(s))
                && (Number(s.fetchSemantic?.()?.durationMs) > 0 || invoke('GameServer/Combat/HitRules').dotOf(s.fetchSemantic?.() || {}, s.fetchLevel?.(), s.fetchPower?.())));
        });
        assert.ok(debuffNpc, 'datapack contains a debuff/control monster without self-buff');
        const debuffStats = invoke('GameServer/Bot/Population/ColdCombatProfile').npcCombatStats(debuffNpc);
        const debuffFight = ColdMobAction.coldMobFight(debuffStats);
        let dualRngDraws = 0;
        let drawsAtThrow = -1;
        const ProfileMod = invoke('GameServer/Bot/Population/ColdCombatProfile');
        const origStatAdd = ProfileMod.statAdd;
        ProfileMod.statAdd = () => { drawsAtThrow = dualRngDraws; throw new Error('FIRST_RESIST_BOOM'); };
        try {
            assert.throws(
                () => ColdMobAction.coldMobAction(debuffStats, debuffFight, {
                    state: { characterId: 1 },
                    profile: { level: 40, pDef: 300, mDef: 300, evasion: 50, maxHp: 1000, dex: 30, shieldPDef: 0, shieldRate: 0, effects: [], skills: [] },
                    vitals: { hp: 1000, maxHp: 1000 }
                }, {
                    time: 0, at: 0, rng: () => {
                        dualRngDraws++;
                        if (drawsAtThrow >= 0) throw new Error('SECOND_RNG_BOOM');
                        return 0.0;
                    }
                }),
                /FIRST_RESIST_BOOM/,
                'resistCb throw must abort immediately before subsequent rng draw'
            );
            assert.ok(drawsAtThrow > 0, 'positive control: select_skill invoked rng before resistCb');
            assert.equal(dualRngDraws, drawsAtThrow, 'rng must not be called again after resistCb throws');
        } finally {
            ProfileMod.statAdd = origStatAdd;
        }

        assert.throws(
            () => ColdMobAction.coldMobAction(casterStats, fight, {
                state: { characterId: 1 },
                profile: { level: 40, pDef: 300, mDef: 300, evasion: 50, maxHp: 1000, dex: 30, shieldPDef: 0, shieldRate: 0, effects: [], skills: [] },
                vitals: { hp: 1000, maxHp: 1000 }
            }, { time: 0, at: 0, rng: () => { throw new Error('mob_action_rng_boom'); } }),
            /mob_action_rng_boom/,
            'custom JS rng error must propagate from coldMobAction'
        );

        // Cold solo fight & flee: NativeColdBotSkills + runSoloFight + runColdFlee FFI contracts, error propagation, and stat-boundary yield.
        const BackgroundResolver = invoke('GameServer/Bot/Population/BackgroundResolver');
        const ColdClassPolicy = invoke('GameServer/Bot/Population/ColdClassPolicy');
        const wsFight = WorldDataNative.current();
        const emptySet = invoke('GameServer/Bot/AI/BotCombatUtilityNative').compileSkillSet([]);
        const emptyBotSkills = new wsFight.NativeColdBotSkills(emptySet, new Uint32Array(0), new Float64Array(0), []);
        assert.deepEqual(emptyBotSkills.effectSkillTraits(), [], 'empty NativeColdBotSkills has no effect traits');
        assert.throws(
            () => new wsFight.NativeColdBotSkills(emptySet, new Uint32Array(9), new Float64Array(0), []),
            /mismatch|length/i,
            'NativeColdBotSkills rejects mismatched u32/f64/strs lengths'
        );
        const zeroF64 = new Float64Array(0), zeroU32 = new Uint32Array(0);
        assert.throws(
            () => wsFight.runSoloFight(wsFight.coldWorld, emptyBotSkills, new Float64Array(10), new Int32Array(14),
                new Float64Array(27), zeroF64, zeroF64, zeroF64, new Float64Array(55), new Int32Array(38),
                zeroF64, zeroU32, zeroF64, [], zeroF64, [], zeroF64, [], zeroF64, null),
            /cfg_f64 too small/,
            'runSoloFight rejects undersized cfg_f64'
        );
        assert.throws(
            () => wsFight.runColdFlee(wsFight.coldWorld, new Float64Array(66), new Int32Array(14),
                new Float64Array(27), zeroF64, zeroF64, new Float64Array(10), new Int32Array(38),
                zeroU32, zeroF64, [], [], zeroF64, 1000, null),
            /state_f64 too small/,
            'runColdFlee rejects undersized state_f64'
        );

        // Positive + negative control: resolveFight with expiring mid-fight buff & custom rng throw propagation.
        const tsFight = 1_791_060_000_000;
        const synthState = {
            characterId: 777001, classId: 0, level: 20,
            vitals: { hp: 800, maxHp: 800, mp: 300, maxMp: 300 },
            inventory: { 2: { selfId: 2, amount: 1, equipped: true, slot: 14 } },
            stats: {
                coldCombat: {
                    classId: 0, skills: [], cooldowns: {},
                    effects: [{ id: 1068, key: 'might', type: 'buff', level: 1, expiresAt: tsFight + 500, stats: { pAtkMul: 1.5 } }]
                }
            }
        };
        const synthSpot = { id: 'cold_fight_synth', avgLevel: 10, mob: { hp: 30000, damage: 12 } };
        const profSynth = invoke('GameServer/Bot/Population/ColdCombatProfile').fightProfile(synthState, tsFight);
        assert.ok(ColdClassPolicy.coldFightProfile(profSynth).nativeBotSkills, 'coldFightProfile compiles NativeColdBotSkills');
        const buffExpiryFight = BackgroundResolver.resolveFight({
            state: synthState, spot: synthSpot, rng: () => 0.5, timestamp: tsFight, fightLimitMs: 30000, maxActions: 100
        });
        assert.equal(buffExpiryFight.won, true, 'positive control: resolveFight completes cleanly across mid-fight buff expiry');
        assert.ok(buffExpiryFight.debug.durationMs >= 500 && buffExpiryFight.debug.actions >= 3, 'fight spanned past the 500ms buff expiry boundary');
        assert.throws(
            () => BackgroundResolver.resolveFight({
                state: synthState, spot: synthSpot, rng: () => { throw new Error('solo_fight_rng_boom'); },
                timestamp: tsFight, fightLimitMs: 30000, maxActions: 100
            }),
            /solo_fight_rng_boom/,
            'custom JS rng throw must propagate out of runSoloFight'
        );

        // Expired saved summon on a bot without regular summon skills (Necromancer) must be cleared on first bot turn.
        const PveEncounter = invoke('GameServer/Bot/Population/ColdPveEncounter');
        const necroSpot = { id: 'necro_exp_spot', avgLevel: 50, mob: { hp: 50000, damage: 10 } };
        const necroMob = { level: 50, maxHp: 50000, pAtk: 10, pAtkRnd: 0, pDef: 200, mDef: 200, accur: 50, evasion: 50, critical: 0, atkSpd: 253, mAtk: 1, castSpd: 333 };
        const necroBase = {
            characterId: 777002, classId: 13, level: 55,
            vitals: { hp: 2000, maxHp: 2000, mp: 1800, maxMp: 1800 },
            inventory: { 2: { selfId: 2, amount: 1, equipped: true, slot: 14 } },
            stats: {
                coldCombat: {
                    classId: 13, skills: [], cooldowns: {}, effects: [],
                    summon: { active: true, skillId: 1129, hp: 500, maxHp: 500, expiresAt: tsFight - 1000 }
                }
            }
        };
        const necroEnc = PveEncounter.save(null, PveEncounter.key([necroBase], necroSpot), necroMob, 50000, tsFight, { botReadyAt: 0, mobReadyAt: 500 });
        const necroRes = BackgroundResolver.resolveFight({
            state: { ...necroBase, stats: { ...necroBase.stats, pveEncounter: necroEnc } },
            spot: necroSpot, rng: () => 0.5, timestamp: tsFight, fightLimitMs: 5000, maxActions: 20
        });
        assert.ok(!necroRes.avoided && necroRes.debug.actions > 0, 'positive control: necro engaged combat');
        assert.equal(necroRes.summon, null, 'expired saved summon must be cleared on bot turn');

        // Stunned pet before JS petTarget is initialized must sync petTarget.readyAt so owner attacks instead of waiting.
        const stunNpc = DataCache.npcs.find((n) => {
            if (Number(n.template?.level) < 50) return false;
            const sks = invoke('GameServer/Npc/NpcSkills').combatSkillsFor({ fetchSelfId: () => Number(n.selfId) });
            return sks.length === 1 && sks[0].fetchTargetKind?.() === 'enemy'
                && invoke('GameServer/Npc/NpcCombatChoice').category(sks[0]) === 'hard_control'
                && Number(sks[0].fetchSemantic?.()?.durationMs) > 0;
        });
        assert.ok(stunNpc, 'datapack contains a hard_control stun mob');
        const stunSpot = { id: 'stun_pet_spot', avgLevel: Number(stunNpc.level || 50), npcEntries: [{ selfId: Number(stunNpc.selfId), count: 1 }] };
        const stunMob = { ...invoke('GameServer/Bot/Population/ColdCombatProfile').npcCombatStats(stunNpc), maxHp: 40000 };
        const wlSkills = invoke('GameServer/Bot/Population/ColdCombatProfile').skillsFor({ classId: 14, level: 60 });
        const wlBase = {
            characterId: 777003, classId: 14, level: 60,
            vitals: { hp: 300, maxHp: 2000, mp: 2000, maxMp: 2000 },
            inventory: { 2: { selfId: 2, amount: 1, equipped: true, slot: 14 }, 1061: { selfId: 1061, amount: 5 } },
            stats: {
                coldCombat: {
                    classId: 14, skills: wlSkills, cooldowns: {}, effects: [],
                    summon: { active: true, skillId: 1276, hp: 5000, maxHp: 5000, expiresAt: tsFight + 1e7 }
                }
            }
        };
        const stunEnc = PveEncounter.save(null, PveEncounter.key([wlBase], stunSpot), stunMob, 40000, tsFight,
            { botReadyAt: 0, mobReadyAt: 100, ownerHate: 950, petHate: 1000 });
        const wlStunRes = BackgroundResolver.resolveFight({
            state: { ...wlBase, stats: { ...wlBase.stats, pveEncounter: stunEnc } },
            spot: stunSpot, targetNpcId: Number(stunNpc.selfId),
            rng: () => 0.001, timestamp: tsFight, fightLimitMs: 12000, maxActions: 48
        });
        assert.equal(wlStunRes.debug.petWaits, 0, 'owner must not wait for a stunned pet when petTarget was initially unset');
        assert.ok(wlStunRes.debug.skillUses > 0, 'positive control: owner attacks while pet is stunned');

        // Subnormal speed_gap in runColdFlee must not overflow exposed_ms into an infinite chase loop.
        const fleeCfgF64 = new Float64Array(66), fleeCfgI32 = new Int32Array(14), fleeVulns = new Float64Array(27);
        const fleeStF64 = new Float64Array(55), fleeStI32 = new Int32Array(38);
        fleeCfgF64[31] = 1000; fleeCfgF64[49] = 1000; fleeCfgF64[52] = 40; fleeCfgF64[53] = 100; fleeCfgF64[65] = 100 + Number.MIN_VALUE;
        fleeStF64[12] = 0; fleeStF64[13] = 1000; fleeStF64[16] = 1000; fleeStF64[21] = 300;
        wsFight.runColdFlee(wsFight.coldWorld, fleeCfgF64, fleeCfgI32, fleeVulns, zeroF64, zeroF64,
            fleeStF64, fleeStI32, zeroU32, zeroF64, [], [], zeroF64, 1000, null);
        assert.equal(fleeStF64[54], 1000, 'subnormal speed_gap chase terminates cleanly');

        const forbidden = Object.keys(require.cache).filter((f) => /[\\\\/]src[\\\\/](Database\\.js$|GameServer[\\\\/](World[\\\\/]World\\.js$|Bot[\\\\/]BotManager\\.js$|Network[\\\\/]))/.test(f));
        assert.deepEqual(forbidden, [], 'cold-world modules must remain worker-pure');
        parentPort.postMessage({ ok: true });
    `;
    const res = await new Promise((resolve, reject) => {
        const w = new Worker(workerScript, { eval: true, workerData: { root: ROOT } });
        w.on('message', resolve);
        w.on('error', reject);
        w.on('exit', (code) => { if (code !== 0) reject(new Error(`ColdWorld worker exited ${code}`)); });
    });
    assert.equal(res.ok, true);
}

function testQuestNative() {
    const QuestNative = require('../src/QuestNative');

    // Positive + negative controls for BeginnerReward (including fractional boundaries).
    assert.equal(QuestNative.beginnerIsEligible('strict', 1), true);
    assert.equal(QuestNative.beginnerIsEligible('strict', -1), false);
    assert.equal(QuestNative.beginnerIsEligible('strict', 1.5), false, 'fractional flag must not truncate to ELIGIBLE');
    assert.equal(QuestNative.beginnerIsEligible('grant', -1), true);
    assert.equal(QuestNative.beginnerIsEligible('grant', 1.5), true, 'fractional flag falls through to UNKNOWN under grant');
    assert.equal(QuestNative.beginnerIsEligible('always', 0), true);
    assert.equal(QuestNative.beginnerIsMage(10, 0, true), true);
    assert.equal(QuestNative.beginnerIsMage(10.5, 0, true), false, 'fractional classId must not truncate to mage class');
    assert.equal(QuestNative.beginnerIsMage(4294967296 + 10, 0, true), false, 'out-of-i32 classId must not wrap modulo 2^32 to mage class');
    assert.equal(QuestNative.toFiniteIntOr(1e12, 0), 2147483647, 'toFiniteIntOr must clamp to i32 max');
    assert.equal(QuestNative.toFiniteIntOr(-1e12, 0), -2147483648, 'toFiniteIntOr must clamp to i32 min');
    assert.equal(QuestNative.beginnerIsMage(49, 3, true), false, 'Orc mystic must use soulshots when orcUsesSoulshots=true');
    assert.equal(QuestNative.beginnerIsMage(49, 3, false), true);
    assert.equal(QuestNative.beginnerFlagForNewChar('strict', 0), 1);
    assert.equal(QuestNative.beginnerFlagForNewChar('strict', 0.5), 0, 'fractional existing-char count must not truncate to 0');
    assert.equal(QuestNative.beginnerFlagForNewChar('strict', 2), 0);
    assert.equal(QuestNative.normalizeQuestAdenaRate(0), 0, 'explicit 0 questAdenaRate must not coerce to 1');
    assert.equal(QuestNative.normalizeQuestAdenaRate(2.5), 2.5);
    assert.equal(QuestNative.normalizeQuestAdenaRate(Number.NaN), 1);
    assert.equal(QuestNative.clampU32(5_000_000_000), 0xFFFFFFFF);
    assert.equal(QuestNative.clampU32(-4), 0);
    assert.deepEqual(
        QuestNative.beginnerPlan('strict', 1, 0, 10, 0, 1, 6000, 3000, true),
        { itemId: 5790, amount: 3000, received: 1, voice: 'tutorial_voice_027' },
    );
    assert.equal(QuestNative.beginnerPlan('strict', 1, 0, 10, 1, 1, 6000, 3000, true), null);

    // Registry metadata + declarative definitions.
    assert.deepEqual(QuestNative.equipmentTools([104, 999, 403]), [748, 1181, 1182]);
    assert.ok(QuestNative.disabledReason(11));
    assert.equal(QuestNative.disabledReason(34), null);
    assert.equal(QuestNative.exportLowLevelDefs().length, 36);
    assert.equal(QuestNative.exportBeginnerDefs().length, 5);

    // Builtin & custom JSON declarative quest positive + negative controls.
    const q325 = QuestNative.createBuiltinDeclarative(325);
    assert.equal(q325.id, 325);
    assert.equal(q325.eventNpc('sell_parts'), 7434);
    assert.equal(q325.eventNpc('quit'), 7434);
    assert.throws(() => QuestNative.createBuiltinDeclarative(999999), /unknown builtin declarative quest/);
    assert.throws(() => QuestNative.validateDeclarativeJson('{"id":1}'), /Invalid quest definition/);
    assert.throws(
        () => QuestNative.createJsonDeclarative('{"id":1,"name":"Bad","startNpc":1,"stages":[{"type":"NOPE"}]}'),
        /Unsupported quest stage NOPE/,
    );

    // JS RNG error & NaN propagation from Rust quest engine.
    const rngCtx = {
        status: 'started',
        variables: [{ key: 'cond', value: '2' }],
        level: 20,
        race: 0,
        classId: 0,
        newbieFlag: 0,
        newbieShotsReceived: 0,
        newbiePolicy: 'strict',
        questAdenaRate: 1,
        itemCounts: [],
        unequippedItemCounts: [],
    };
    assert.throws(
        () => q325.onKill(rngCtx, 26, () => { throw new Error('QUEST_RNG_BOOM'); }),
        /QUEST_RNG_BOOM/,
        'thrown error inside JS rng callback must propagate across N-API',
    );
    assert.throws(
        () => q325.onKill(rngCtx, 26, () => Number.NaN),
        /non-finite/,
        'NaN from JS rng callback must reject instead of silently turning into 0',
    );

    // ForestWatch, RecipeFieldContract, and ThirdProfessionTrial FFI checks.
    const f1002 = QuestNative.forestMeta(1002);
    assert.equal(f1002.id, 1002);
    assert.equal(f1002.nextId, 1003);
    assert.throws(() => QuestNative.forestMeta(9999), /unknown forest watch quest/);
    assert.ok(QuestNative.recipeCapacityMessage('quest_reward_slots'));
    assert.equal(QuestNative.recipeCapacityMessage('unknown_code'), null);
    assert.equal(QuestNative.thirdProfAssignments().length, 5);
    assert.equal(QuestNative.thirdProfForClass(2).classId, 88);
    assert.equal(QuestNative.thirdProfForClass(2.5), null, 'fractional classId must not match a route');
    assert.equal(QuestNative.thirdProfForClass(999), null);
    assert.equal(QuestNative.thirdProfReadyToFinish(2, 88, 2, 6), true);
    assert.equal(QuestNative.thirdProfReadyToFinish(2, 88, 1, 6), false);
    assert.equal(QuestNative.thirdProfReadyToFinishForTarget(88, 88, 2, 6), true);
    assert.equal(QuestNative.thirdProfReadyToFinishForTarget(88, 88, 1, 6), false);

    // ThirdProfessionTrial wrapper parity (cloned routes, synthetic routes, fractional rejection).
    const Trial = require('../src/GameServer/Quest/ThirdProfessionTrial');
    const duelistRoute = Trial.forClass(2);
    assert.equal(duelistRoute.classId, 88);
    assert.equal(Trial.forClass(2.5), undefined);
    assert.equal(Trial.readyToFinish(duelistRoute, { targetClassId: '88', cond: '2', kills: '6' }), true);
    assert.equal(Trial.readyToFinish({ ...duelistRoute }, { targetClassId: '88', cond: '2', kills: '6' }), true, 'shallow-cloned route must work without WeakMap');
    assert.equal(Trial.readyToFinish(duelistRoute, { targetClassId: '88', cond: '2.5', kills: '6' }), false, 'fractional cond must be rejected');
    assert.equal(Trial.readyToFinish({ classId: 999, assignment: { stages: [{ count: 3 }] } }, { targetClassId: 999, cond: 1, kills: 3 }), true);
    assert.equal(Trial.readyToFinish({ classId: 999, assignment: { stages: [{ count: 3 }] } }, { targetClassId: 999, cond: 1, kills: 2 }), false);

    // DeclarativeQuest explicit zero questAdenaRate vs positive control rate=1.
    const adenaDef = QuestNative.createJsonDeclarative(JSON.stringify({
        id: 9100,
        name: 'Zero Rate Check',
        minLevel: 1,
        startNpc: 100,
        beginnerReward: null,
        stages: [{ type: 'COMPLETE', npc: 100, takes: [[500, 1]] }],
        reward: { adena: 1000 },
    }));
    const adenaCtxBase = {
        status: 'started',
        variables: [{ key: 'cond', value: '1' }],
        level: 10,
        race: 0,
        classId: 0,
        newbieFlag: 0,
        newbieShotsReceived: 0,
        newbiePolicy: 'strict',
        itemCounts: [{ id: 500, amount: 1 }],
        unequippedItemCounts: [{ id: 500, amount: 1 }],
    };
    const paidOut = adenaDef.onTalk({ ...adenaCtxBase, questAdenaRate: 1 }, 100, [], [], () => 0);
    assert.deepEqual(paidOut.step.gives, [{ id: 57, amount: 1000 }], 'positive control: rate=1 pays adena');
    const zeroOut = adenaDef.onTalk({ ...adenaCtxBase, questAdenaRate: 0 }, 100, [], [], () => 0);
    assert.deepEqual(zeroOut.step.gives, [], 'rate=0 must pay 0 adena without coercing to 1');
}

async function main() {
    const tmpRoot = fs.mkdtempSync(path.join(os.tmpdir(), 'l2solo-native-pipeline-'));
    try {
        await runWorkerPurityCheck();
        testCandidateOrderAndFallback(tmpRoot);
        testBuildHelpers(tmpRoot);
        testEnsureNativeMatrix(tmpRoot);
        testLiveAdapters();
        testQuestNative();
        await runColdWorldCoreTest();
        await runCrossThreadWorldDataShareTest();
        console.log('test_rust_native_pipeline: PASS');
    } finally {
        fs.rmSync(tmpRoot, { recursive: true, force: true });
    }
}

main().catch((err) => {
    console.error(err);
    process.exit(1);
});
