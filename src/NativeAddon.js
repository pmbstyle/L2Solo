'use strict';

// Worker-safe canonical loader for the Rust (`l2-napi`) native addon.
// Zero Database / World / BotManager / Network / Global dependencies so it can
// be imported safely from worker threads and standalone scripts.
//
// Search order:
//   1. `src/native/l2_napi.<platform>-<arch>.node`  (packaged releases & `ensure:native`)
//   2. `crates/l2-napi/l2_napi.<platform>-<arch>.node` (legacy local builds)
//   3. `src/native/l2_napi.node`
//   4. `crates/l2-napi/l2_napi.node`

const fs = require('node:fs');
const path = require('node:path');

// Single JS source of truth matching `crates/l2-napi/src/lib.rs::native_abi_version()`.
const EXPECTED_ABI = 8;

const ROOT_DIR = path.resolve(__dirname, '..');
const NATIVE_DIR = path.join(ROOT_DIR, 'src', 'native');
const LEGACY_DIR = path.join(ROOT_DIR, 'crates', 'l2-napi');

function binaryFilename(platform = process.platform, arch = process.arch) {
    return `l2_napi.${platform}-${arch}.node`;
}

function stampFilename(platform = process.platform, arch = process.arch) {
    return `l2_napi.${platform}-${arch}.stamp`;
}

function candidatePaths({ rootDir = ROOT_DIR, platform = process.platform, arch = process.arch } = {}) {
    const file = binaryFilename(platform, arch);
    return [
        path.join(rootDir, 'src', 'native', file),
        path.join(rootDir, 'crates', 'l2-napi', file),
        path.join(rootDir, 'src', 'native', 'l2_napi.node'),
        path.join(rootDir, 'crates', 'l2-napi', 'l2_napi.node')
    ];
}

function hasRequiredExports(mod, requiredExports) {
    if (!mod || typeof mod !== 'object') return false;
    for (let i = 0; i < requiredExports.length; i++) {
        if (typeof mod[requiredExports[i]] !== 'function') return false;
    }
    return true;
}

// Per-thread cache for default-path resolution so all adapters share one probe.
// `cacheEpoch` increments on `resetCache()` so hot-path `createLoader()` closures
// perform a single integer comparison with zero allocations or Map lookups.
const defaultCache = new Map();
let cacheEpoch = 1;

function resetCache() {
    defaultCache.clear();
    cacheEpoch += 1;
}

function resolveCandidate(expectedAbi = EXPECTED_ABI, requiredExports = [], options = null) {
    if (!Number.isSafeInteger(expectedAbi) || expectedAbi < 1) return null;
    const exportsList = Array.isArray(requiredExports) ? requiredExports : [];
    const useDefaultCache = !options;
    const cacheKey = useDefaultCache ? `${expectedAbi}|${exportsList.join(',')}` : null;
    if (useDefaultCache && defaultCache.has(cacheKey)) {
        return defaultCache.get(cacheKey);
    }

    const candidates = Array.isArray(options?.candidates)
        ? options.candidates
        : candidatePaths(options || undefined);
    const loader = typeof options?.loader === 'function' ? options.loader : require;

    let resolved = null;
    for (let i = 0; i < candidates.length; i++) {
        const candidate = candidates[i];
        if (!candidate || !fs.existsSync(candidate)) continue;
        try {
            const loaded = loader(candidate);
            if (typeof loaded?.nativeAbiVersion === 'function'
                && loaded.nativeAbiVersion() === expectedAbi
                && hasRequiredExports(loaded, exportsList)) {
                resolved = { addon: loaded, path: candidate };
                break;
            }
        } catch {
            // Try the next candidate or fall back cleanly to pure JS.
        }
    }

    if (useDefaultCache) defaultCache.set(cacheKey, resolved);
    return resolved;
}

function loadAddon(expectedAbi = EXPECTED_ABI, requiredExports = [], options = null) {
    return resolveCandidate(expectedAbi, requiredExports, options)?.addon || null;
}

function resolvedPath(expectedAbi = EXPECTED_ABI, requiredExports = [], options = null) {
    return resolveCandidate(expectedAbi, requiredExports, options)?.path || null;
}

function missingAddonError(expectedAbi = EXPECTED_ABI, requiredExports = [], options = null) {
    const platform = options?.platform || process.platform;
    const arch = options?.arch || process.arch;
    const file = binaryFilename(platform, arch);
    const targetLabel = Array.isArray(options?.candidates) && options.candidates.length
        ? options.candidates.join(', ')
        : `src/native/${file}`;
    const exportsLabel = Array.isArray(requiredExports) && requiredExports.length
        ? ` (exports: ${requiredExports.join(', ')})`
        : '';
    return new Error(
        `Rust native addon (${targetLabel}, ABI=${expectedAbi}${exportsLabel}) is required `
        + 'but could not be loaded. Run `npm run build:native` (or `npm run ensure:native`) to build it.'
    );
}

function requireAddon(requiredExports = [], options = null) {
    const expectedAbi = options?.expectedAbi !== undefined ? options.expectedAbi : EXPECTED_ABI;
    const loaded = loadAddon(expectedAbi, requiredExports, options);
    if (!loaded) throw missingAddonError(expectedAbi, requiredExports, options);
    return loaded;
}

// Creates a zero-allocation cached loader bound to one adapter's ABI and exports.
function createLoader(expectedAbi = EXPECTED_ABI, requiredExports = []) {
    const exportsList = Object.freeze(Array.isArray(requiredExports) ? requiredExports.slice() : []);
    let seenEpoch = 0;
    let cached = null;
    return function loadBoundAddon() {
        if (seenEpoch === cacheEpoch) return cached;
        cached = resolveCandidate(expectedAbi, exportsList, null)?.addon || null;
        seenEpoch = cacheEpoch;
        return cached;
    };
}

// Creates a zero-allocation cached loader that throws an actionable build error
// if the required native addon is missing or ABI-mismatched.
function createRequiredLoader(requiredExports = [], expectedAbi = EXPECTED_ABI) {
    const exportsList = Object.freeze(Array.isArray(requiredExports) ? requiredExports.slice() : []);
    const optionalLoader = createLoader(expectedAbi, exportsList);
    return function requireBoundAddon() {
        const loaded = optionalLoader();
        if (!loaded) throw missingAddonError(expectedAbi, exportsList, null);
        return loaded;
    };
}

module.exports = {
    EXPECTED_ABI,
    ROOT_DIR,
    NATIVE_DIR,
    LEGACY_DIR,
    binaryFilename,
    stampFilename,
    candidatePaths,
    loadAddon,
    resolvedPath,
    requireAddon,
    createLoader,
    createRequiredLoader,
    resetCache
};
