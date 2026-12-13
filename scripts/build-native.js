#!/usr/bin/env node
'use strict';

// Optional cross-platform builder for the Rust napi-rs worker acceleration addon.
// The server runs identically in pure JS when the native addon is absent or when
// `L2NODE_DISABLE_NATIVE=1` is set; this script compiles `crates/l2-napi` in
// release mode and installs `src/native/l2_napi.<platform>-<arch>.node`.

const crypto = require('node:crypto');
const fs = require('node:fs');
const path = require('node:path');
const { spawnSync } = require('node:child_process');
const NativeAddon = require('../src/NativeAddon');

const DEFAULT_ROOT = path.resolve(__dirname, '..');

const CARGO_TARGET_TO_NODE = Object.freeze({
    'x86_64-unknown-linux-gnu': { platform: 'linux', arch: 'x64' },
    'x86_64-unknown-linux-musl': { platform: 'linux', arch: 'x64' },
    'aarch64-unknown-linux-gnu': { platform: 'linux', arch: 'arm64' },
    'x86_64-pc-windows-msvc': { platform: 'win32', arch: 'x64' },
    'aarch64-pc-windows-msvc': { platform: 'win32', arch: 'arm64' },
    'x86_64-apple-darwin': { platform: 'darwin', arch: 'x64' },
    'aarch64-apple-darwin': { platform: 'darwin', arch: 'arm64' }
});

const PROBE_SCRIPT = [
    'const mod = require(process.argv[1]);',
    'if (typeof mod?.nativeAbiVersion !== "function") { console.error("missing nativeAbiVersion()"); process.exit(2); }',
    'process.stdout.write(String(mod.nativeAbiVersion()));'
].join(' ');

function cargoExecutable() {
    return process.platform === 'win32' ? 'cargo.exe' : 'cargo';
}

function hasCargo() {
    const check = spawnSync(cargoExecutable(), ['--version'], {
        stdio: 'ignore',
        windowsHide: true
    });
    return !check.error && check.status === 0;
}

function artifactNameForPlatform(platform) {
    if (platform === 'win32') return 'l2_napi.dll';
    if (platform === 'darwin') return 'libl2_napi.dylib';
    return 'libl2_napi.so';
}

function resolveTarget(targetTriple = null) {
    const effectiveTriple = targetTriple || process.env.CARGO_BUILD_TARGET || null;
    if (!effectiveTriple) {
        const platform = process.platform;
        const arch = process.arch;
        return {
            targetTriple: null,
            explicitCargoTarget: false,
            platform,
            arch,
            artifactName: artifactNameForPlatform(platform),
            nodeFilename: NativeAddon.binaryFilename(platform, arch),
            stampFilename: NativeAddon.stampFilename(platform, arch),
            isNativeHost: true
        };
    }

    const mapped = CARGO_TARGET_TO_NODE[effectiveTriple];
    if (!mapped) {
        throw new Error(`Unsupported --target triple: ${effectiveTriple}`);
    }
    return {
        targetTriple: effectiveTriple,
        explicitCargoTarget: Boolean(targetTriple),
        platform: mapped.platform,
        arch: mapped.arch,
        artifactName: artifactNameForPlatform(mapped.platform),
        nodeFilename: NativeAddon.binaryFilename(mapped.platform, mapped.arch),
        stampFilename: NativeAddon.stampFilename(mapped.platform, mapped.arch),
        isNativeHost: mapped.platform === process.platform && mapped.arch === process.arch
    };
}

function expectedAbiFromSource(root = DEFAULT_ROOT) {
    const libPath = path.join(root, 'crates', 'l2-napi', 'src', 'lib.rs');
    if (!fs.existsSync(libPath)) return null;
    const source = fs.readFileSync(libPath, 'utf8');
    const match = source.match(/pub\s+fn\s+native_abi_version\s*\(\s*\)\s*->\s*u32\s*\{\s*(\d+)\s*\}/);
    if (!match) {
        throw new Error(`Could not parse native_abi_version() from ${libPath}`);
    }
    return Number(match[1]);
}

function resolveExpectedAbi(root = DEFAULT_ROOT, jsExpectedAbi = NativeAddon.EXPECTED_ABI) {
    const sourceAbi = expectedAbiFromSource(root);
    if (sourceAbi !== null && sourceAbi !== jsExpectedAbi) {
        throw new Error(
            `Native ABI drift: crates/l2-napi/src/lib.rs exports ABI=${sourceAbi} `
            + `but src/NativeAddon.js expects ABI=${jsExpectedAbi}`
        );
    }
    return jsExpectedAbi;
}

function collectRustFiles(dir, baseRoot, out) {
    if (!fs.existsSync(dir)) return;
    const entries = fs.readdirSync(dir, { withFileTypes: true })
        .sort((a, b) => a.name.localeCompare(b.name));
    for (const entry of entries) {
        if (entry.name === 'target' || entry.name === '.lake' || entry.name === 'node_modules') continue;
        const full = path.join(dir, entry.name);
        if (entry.isDirectory()) {
            collectRustFiles(full, baseRoot, out);
        } else if (entry.isFile() && entry.name.endsWith('.rs')) {
            out.push(path.relative(baseRoot, full).split(path.sep).join('/'));
        }
    }
}

function rustSourceFingerprint(root = DEFAULT_ROOT, {
    platform = process.platform,
    arch = process.arch,
    jsExpectedAbi = NativeAddon.EXPECTED_ABI
} = {}) {
    const sourceAbi = expectedAbiFromSource(root);
    const files = [];
    for (const top of ['Cargo.toml', 'Cargo.lock', 'rust-toolchain.toml', '.cargo/config.toml']) {
        if (fs.existsSync(path.join(root, top))) files.push(top);
    }

    const cratesDir = path.join(root, 'crates');
    if (fs.existsSync(cratesDir)) {
        const crates = fs.readdirSync(cratesDir, { withFileTypes: true })
            .filter((entry) => entry.isDirectory())
            .sort((a, b) => a.name.localeCompare(b.name));
        for (const crate of crates) {
            const crateDir = path.join(cratesDir, crate.name);
            const manifest = path.join(crateDir, 'Cargo.toml');
            if (!fs.existsSync(manifest)) continue;
            files.push(`crates/${crate.name}/Cargo.toml`);
            if (fs.existsSync(path.join(crateDir, 'build.rs'))) {
                files.push(`crates/${crate.name}/build.rs`);
            }
            collectRustFiles(path.join(crateDir, 'src'), root, files);
        }
    }

    files.sort();
    const hash = crypto.createHash('sha256');
    hash.update(`v2\0${platform}\0${arch}\0${sourceAbi ?? ''}\0${jsExpectedAbi}\0`);
    for (const rel of files) {
        const data = fs.readFileSync(path.join(root, rel));
        hash.update(`${rel}\0${data.length}\0`);
        hash.update(data);
        hash.update('\0');
    }
    return hash.digest('hex');
}

// Probe in an isolated child process so the OS unloads the shared library
// immediately (preventing Windows DLL file-locking errors on rebuild and stale
// dlopen handle reuse on Unix).
function probeNativeBinary(binaryPath, expectedAbi = NativeAddon.EXPECTED_ABI) {
    if (!binaryPath) {
        return { ok: false, abi: null, reason: 'native binary path is empty' };
    }
    const resolvedBinary = path.resolve(binaryPath);
    if (!fs.existsSync(resolvedBinary)) {
        return { ok: false, abi: null, reason: 'native binary not found' };
    }
    const stat = fs.lstatSync(resolvedBinary);
    if (!stat.isFile() || stat.size === 0) {
        return { ok: false, abi: null, reason: 'native binary is empty or not a regular file' };
    }
    const res = spawnSync(process.execPath, ['-e', PROBE_SCRIPT, resolvedBinary], {
        encoding: 'utf8',
        timeout: 15000,
        windowsHide: true
    });
    if (res.error) {
        return { ok: false, abi: null, reason: `failed to probe binary: ${res.error.message}` };
    }
    if (res.status !== 0) {
        const firstLine = String(res.stderr || res.stdout || '').trim().split(/\r?\n/)[0];
        const statusDesc = res.signal ? `signal ${res.signal}` : `exit ${res.status}`;
        const detail = firstLine || statusDesc;
        return { ok: false, abi: null, reason: `failed to load binary (${detail})` };
    }
    const abi = Number(String(res.stdout || '').trim());
    if (!Number.isSafeInteger(abi) || abi < 1) {
        return { ok: false, abi: null, reason: `invalid nativeAbiVersion() output: ${JSON.stringify(res.stdout)}` };
    }
    if (expectedAbi !== null && abi !== expectedAbi) {
        return { ok: false, abi, reason: `ABI mismatch (binary=${abi}, expected=${expectedAbi})` };
    }
    return { ok: true, abi, reason: null };
}

function atomicWriteText(destPath, content) {
    fs.mkdirSync(path.dirname(destPath), { recursive: true });
    const tmpPath = `${destPath}.${process.pid}.${crypto.randomBytes(6).toString('hex')}.tmp`;
    try {
        fs.writeFileSync(tmpPath, content, 'utf8');
        fs.renameSync(tmpPath, destPath);
    } finally {
        fs.rmSync(tmpPath, { force: true });
    }
}

function buildNative({
    root = DEFAULT_ROOT,
    outDir = null,
    target = null,
    skipVerify = false,
    writeStamp = null,
    quiet = false,
    jsExpectedAbi = NativeAddon.EXPECTED_ABI
} = {}) {
    const resolvedRoot = path.resolve(root);
    const expectedAbi = resolveExpectedAbi(resolvedRoot, jsExpectedAbi);
    const defaultOutDir = path.join(resolvedRoot, 'src', 'native');
    const resolvedOutDir = outDir ? path.resolve(outDir) : defaultOutDir;
    const isDefaultOutDir = resolvedOutDir === defaultOutDir;
    const resolved = resolveTarget(target);

    const cargo = cargoExecutable();
    const cargoArgs = ['build', '--release', '-p', 'l2-napi'];
    if (resolved.explicitCargoTarget) {
        cargoArgs.push('--target', resolved.targetTriple);
    }

    const build = spawnSync(cargo, cargoArgs, {
        cwd: resolvedRoot,
        stdio: quiet ? ['ignore', 'ignore', 'inherit'] : 'inherit'
    });
    if (build.error) {
        throw new Error(`Failed to invoke ${cargo}: ${build.error.message}`);
    }
    if (build.status !== 0) {
        throw new Error(`Cargo build failed with exit code ${build.status || 1}`);
    }

    const targetDir = process.env.CARGO_TARGET_DIR
        ? path.resolve(resolvedRoot, process.env.CARGO_TARGET_DIR)
        : path.join(resolvedRoot, 'target');
    const srcPath = resolved.targetTriple
        ? path.join(targetDir, resolved.targetTriple, 'release', resolved.artifactName)
        : path.join(targetDir, 'release', resolved.artifactName);
    if (!fs.existsSync(srcPath)) {
        throw new Error(`Expected compiled native library not found: ${srcPath}`);
    }

    // Stage into a sibling `.tmp.node` file and verify it BEFORE atomically
    // replacing `destPath`, so a failed verification never destroys an existing
    // working binary or exposes an unverified binary to concurrent readers.
    fs.mkdirSync(resolvedOutDir, { recursive: true });
    const destPath = path.join(resolvedOutDir, resolved.nodeFilename);
    const tmpPath = path.join(
        resolvedOutDir,
        `.${resolved.nodeFilename}.${process.pid}.${crypto.randomBytes(6).toString('hex')}.tmp.node`
    );
    let abi = expectedAbi;
    try {
        fs.copyFileSync(srcPath, tmpPath);
        if (process.platform !== 'win32') {
            fs.chmodSync(tmpPath, 0o755);
        }
        if (resolved.isNativeHost && !skipVerify) {
            const probe = probeNativeBinary(tmpPath, expectedAbi);
            if (!probe.ok) {
                throw new Error(`Compiled native addon failed verification (${probe.reason}): ${destPath}`);
            }
            abi = probe.abi;
        }
        fs.renameSync(tmpPath, destPath);
    } finally {
        fs.rmSync(tmpPath, { force: true });
    }
    NativeAddon.resetCache();

    if (isDefaultOutDir) {
        const legacyPath = path.join(resolvedRoot, 'crates', 'l2-napi', resolved.nodeFilename);
        fs.rmSync(legacyPath, { force: true });
    }

    const shouldWriteStamp = writeStamp !== null ? Boolean(writeStamp) : (isDefaultOutDir && resolved.isNativeHost);
    let stampPath = null;
    if (shouldWriteStamp) {
        stampPath = path.join(resolvedOutDir, resolved.stampFilename);
        const fingerprint = rustSourceFingerprint(resolvedRoot, {
            platform: resolved.platform,
            arch: resolved.arch,
            jsExpectedAbi
        });
        atomicWriteText(stampPath, `${fingerprint}\n`);
    }

    const sizeBytes = fs.statSync(destPath).size;
    if (!quiet) {
        const relDest = path.relative(resolvedRoot, destPath) || destPath;
        const sizeKb = (sizeBytes / 1024).toFixed(1);
        const abiLabel = abi !== null ? `, ABI=${abi}` : '';
        console.log(`Built ${relDest} (${sizeKb} KB${abiLabel})`);
    }

    return {
        destPath,
        stampPath,
        abi,
        sizeBytes,
        platform: resolved.platform,
        arch: resolved.arch
    };
}

function parseArgs(argv) {
    const opts = { outDir: null, target: null, skipVerify: false, quiet: false };
    for (const arg of argv) {
        if (arg.startsWith('--out-dir=')) {
            const value = arg.slice('--out-dir='.length).trim();
            if (!value) throw new Error('--out-dir requires a non-empty path');
            opts.outDir = path.resolve(process.cwd(), value);
        } else if (arg.startsWith('--target=')) {
            const value = arg.slice('--target='.length).trim();
            if (!value) throw new Error('--target requires a non-empty triple');
            opts.target = value;
        } else if (arg === '--skip-verify') {
            opts.skipVerify = true;
        } else if (arg === '--quiet') {
            opts.quiet = true;
        } else {
            throw new Error(`Unknown argument: ${arg}`);
        }
    }
    return opts;
}

if (require.main === module) {
    try {
        buildNative(parseArgs(process.argv.slice(2)));
    } catch (error) {
        console.error(error.message);
        process.exit(1);
    }
}

module.exports = {
    CARGO_TARGET_TO_NODE,
    cargoExecutable,
    hasCargo,
    resolveTarget,
    expectedAbiFromSource,
    resolveExpectedAbi,
    rustSourceFingerprint,
    probeNativeBinary,
    buildNative,
    parseArgs
};
