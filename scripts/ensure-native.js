#!/usr/bin/env node
'use strict';

// Ensure the optional Rust napi-rs addon (`src/native/l2_napi.<platform>-<arch>.node`)
// is present, loadable, ABI-compatible, and up to date with `crates/` sources.
//
// Usage:
//   node scripts/ensure-native.js               # verify or build locally (pure-JS fallback if cargo missing)
//   node scripts/ensure-native.js --required    # verify or build; exit 1 if unavailable
//   node scripts/ensure-native.js --check       # verify only (never invokes cargo or modifies files); exit 1 if missing/stale/bad ABI
//   node scripts/ensure-native.js --force       # force release rebuild

const fs = require('node:fs');
const path = require('node:path');
const NativeAddon = require('../src/NativeAddon');
const {
    hasCargo,
    resolveExpectedAbi,
    rustSourceFingerprint,
    probeNativeBinary,
    buildNative
} = require('./build-native');

const DEFAULT_ROOT = path.resolve(__dirname, '..');

function parseArgs(argv) {
    const opts = {
        required: false,
        check: false,
        force: false,
        quiet: false,
        outDir: null
    };
    for (const arg of argv) {
        if (arg === '--required') opts.required = true;
        else if (arg === '--check') opts.check = true;
        else if (arg === '--force') opts.force = true;
        else if (arg === '--quiet') opts.quiet = true;
        else if (arg.startsWith('--out-dir=')) {
            const value = arg.slice('--out-dir='.length).trim();
            if (!value) throw new Error('--out-dir requires a non-empty path');
            opts.outDir = path.resolve(process.cwd(), value);
        } else {
            throw new Error(`Unknown argument: ${arg}`);
        }
    }
    if (opts.check && opts.force) {
        throw new Error('--check cannot be combined with --force');
    }
    return opts;
}

function removeStaleArtifacts(binaryPath, stampPath) {
    fs.rmSync(binaryPath, { force: true });
    fs.rmSync(stampPath, { force: true });
    NativeAddon.resetCache();
}

function ensureNative({
    root = DEFAULT_ROOT,
    outDir = null,
    required = false,
    check = false,
    force = false,
    quiet = false,
    env = process.env,
    platform = process.platform,
    arch = process.arch,
    jsExpectedAbi = NativeAddon.EXPECTED_ABI,
    hasCargoFn = hasCargo,
    probeFn = probeNativeBinary,
    buildFn = buildNative,
    log = console.log,
    errorLog = console.error
} = {}) {
    const resolvedRoot = path.resolve(root);
    const resolvedOutDir = outDir ? path.resolve(outDir) : path.join(resolvedRoot, 'src', 'native');
    const binaryPath = path.join(resolvedOutDir, NativeAddon.binaryFilename(platform, arch));
    const stampPath = path.join(resolvedOutDir, NativeAddon.stampFilename(platform, arch));
    const relBinary = path.relative(resolvedRoot, binaryPath) || binaryPath;

    if (env?.L2NODE_DISABLE_NATIVE === '1') {
        if (required) {
            const message = 'Native    :: L2NODE_DISABLE_NATIVE=1 cannot be used with --required';
            errorLog(message);
            return { ok: false, status: 'disabled', reason: message, binaryPath, abi: null };
        }
        if (!quiet) log('Native    :: skipped (L2NODE_DISABLE_NATIVE=1)');
        return { ok: true, status: 'disabled', reason: null, binaryPath, abi: null };
    }

    const hasWorkspace = fs.existsSync(path.join(resolvedRoot, 'crates', 'l2-napi', 'Cargo.toml'));
    let expectedAbi;
    try {
        expectedAbi = resolveExpectedAbi(resolvedRoot, jsExpectedAbi);
    } catch (error) {
        const message = `Native    :: ${error.message}`;
        errorLog(message);
        return { ok: false, status: 'failed', reason: error.message, binaryPath, abi: null };
    }
    const fingerprint = hasWorkspace ? rustSourceFingerprint(resolvedRoot, { platform, arch, jsExpectedAbi }) : null;

    const existingBinary = fs.existsSync(binaryPath);
    let reason = force ? 'forced rebuild requested' : 'native binary not found';
    if (!force && existingBinary) {
        let stampFresh = true;
        if (hasWorkspace && fs.existsSync(stampPath)) {
            const currentStamp = fs.readFileSync(stampPath, 'utf8').trim();
            if (currentStamp !== fingerprint) {
                stampFresh = false;
                reason = 'Rust sources changed since last build (stale stamp)';
            }
        }
        if (stampFresh) {
            const probe = probeFn(binaryPath, expectedAbi);
            if (probe.ok) {
                if (!quiet) log(`Native    :: ready (${relBinary}, ABI=${probe.abi})`);
                return { ok: true, status: 'ready', reason: null, binaryPath, abi: probe.abi };
            }
            reason = probe.reason;
        }
    }

    if (check) {
        const message = `Native    :: check failed (${reason}): ${relBinary}`;
        errorLog(message);
        return { ok: false, status: 'failed', reason, binaryPath, abi: null };
    }

    if (!hasWorkspace) {
        if (required) {
            const message = `Native    :: required prebuilt addon unavailable (${reason}): ${relBinary}`;
            errorLog(message);
            return { ok: false, status: 'failed', reason, binaryPath, abi: null };
        }
        if (existingBinary && !force) removeStaleArtifacts(binaryPath, stampPath);
        if (!quiet) {
            const removedNote = existingBinary && !force ? '; removed invalid binary' : '';
            log(`Native    :: prebuilt addon unavailable (${reason})${removedNote}; using pure-JS fallback`);
        }
        return { ok: true, status: 'fallback', reason, binaryPath, abi: null };
    }

    if (!hasCargoFn()) {
        if (required) {
            const message = `Native    :: cargo not found (${reason}); install Rust toolchain or provide prebuilt ${relBinary}`;
            errorLog(message);
            return { ok: false, status: 'failed', reason: 'cargo not found', binaryPath, abi: null };
        }
        // Never leave a stale/invalid binary active on disk while claiming pure-JS fallback;
        // preserve an unprobed binary when `--force` skipped validation.
        if (existingBinary && !force) removeStaleArtifacts(binaryPath, stampPath);
        if (!quiet) {
            const removedNote = existingBinary && !force ? ` (removed stale ${relBinary})` : '';
            log(`Native    :: cargo not found${removedNote}; using pure-JS fallback`);
        }
        return { ok: true, status: 'fallback', reason: 'cargo not found', binaryPath, abi: null };
    }

    const built = buildFn({
        root: resolvedRoot,
        outDir: resolvedOutDir,
        writeStamp: true,
        quiet,
        jsExpectedAbi
    });
    return { ok: true, status: 'built', reason: null, binaryPath: built.destPath, abi: built.abi };
}

if (require.main === module) {
    try {
        const opts = parseArgs(process.argv.slice(2));
        const result = ensureNative(opts);
        if (!result.ok) process.exit(1);
    } catch (error) {
        console.error(`Native    :: ${error.message}`);
        process.exit(1);
    }
}

module.exports = {
    parseArgs,
    ensureNative
};
