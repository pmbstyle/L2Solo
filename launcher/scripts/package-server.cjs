'use strict';

const fs = require('node:fs');
const path = require('node:path');
const { execFileSync, spawnSync } = require('node:child_process');
const archiver = require('archiver');
const { sha256, managedPath, writeJson } = require('../main/files.cjs');
const { validateManifest, requiredServerFiles, platforms } = require('../main/releases.cjs');
const { plan } = require('./release-plan.cjs');

const root = path.resolve(__dirname, '../..');
const output = path.resolve(process.env.L2SOLO_RELEASE_OUTPUT || path.join(root, 'launcher/dist/server'));

async function collect(directory, base, files = []) {
    for (const entry of await fs.promises.readdir(directory, { withFileTypes: true })) {
        const absolute = path.join(directory, entry.name);
        const relative = path.relative(base, absolute).split(path.sep).join('/');
        if (relative === 'node_modules/.bin' || entry.name === '.DS_Store') continue;
        if (entry.isSymbolicLink()) throw new Error(`Release cannot contain symbolic links: ${relative}`);
        if (entry.isDirectory()) await collect(absolute, base, files);
        else if (entry.isFile()) files.push({ path: managedPath(relative), bytes: (await fs.promises.stat(absolute)).size, sha256: await sha256(absolute) });
    }
    return files;
}

function databaseSchema(root = path.resolve(__dirname, '../..')) {
    const raw = fs.readFileSync(path.join(root, 'database/schema-compat.json'), 'utf8');
    const parsed = JSON.parse(raw);
    const versions = Array.isArray(parsed?.databaseMigrationNames) ? parsed.databaseMigrationNames : null;
    if (!Number.isSafeInteger(parsed?.databaseSchemaVersion) || parsed.databaseSchemaVersion < 1 || !versions
        || versions.some(name => typeof name !== 'string')) throw new Error('Cannot determine the packaged database schema version.');
    return { databaseSchemaVersion: parsed.databaseSchemaVersion, databaseMigrationNames: versions };
}

// Verify OS executable magic bytes AND CPU architecture so a cross-platform
// artifact mixup (including darwin-x64 vs darwin-arm64) cannot ship in a release.
function validateNativeHeader(target, header, peHeader = null) {
    if (!Buffer.isBuffer(header)) return false;
    if (target === 'linux-x64') {
        // ELF64 little-endian, e_machine = EM_X86_64 (0x003e) at offset 18.
        return header.length >= 20
            && header[0] === 0x7f && header[1] === 0x45 && header[2] === 0x4c && header[3] === 0x46
            && header[4] === 2 && header[5] === 1
            && header.readUInt16LE(18) === 0x003e;
    }
    if (target === 'darwin-x64' || target === 'darwin-arm64') {
        // Mach-O 64-bit little-endian (MH_MAGIC_64) with exact CPU_TYPE_X86_64 or CPU_TYPE_ARM64.
        const expectedCpu = target === 'darwin-x64' ? 0x01000007 : 0x0100000c;
        return header.length >= 8
            && header.readUInt32BE(0) === 0xcffaedfe
            && header.readUInt32LE(4) === expectedCpu;
    }
    if (target === 'win32-x64') {
        // DOS MZ stub with e_lfanew pointing to PE\0\0 + IMAGE_FILE_MACHINE_AMD64 (0x8664).
        if (header.length < 64 || header[0] !== 0x4d || header[1] !== 0x5a) return false;
        const peOffset = header.readUInt32LE(0x3c);
        if (peOffset < 64) return false;
        const peSlice = Buffer.isBuffer(peHeader)
            ? peHeader
            : (header.length >= peOffset + 6 ? header.subarray(peOffset, peOffset + 6) : null);
        return Boolean(peSlice)
            && peSlice.length >= 6
            && peSlice[0] === 0x50 && peSlice[1] === 0x45 && peSlice[2] === 0x00 && peSlice[3] === 0x00
            && peSlice.readUInt16LE(4) === 0x8664;
    }
    return false;
}

async function verifyNativeBinaryFile(target, filePath) {
    const handle = await fs.promises.open(filePath, 'r');
    try {
        const header = Buffer.alloc(64);
        const { bytesRead } = await handle.read(header, 0, 64, 0);
        const view = header.subarray(0, bytesRead);
        if (target === 'win32-x64' && bytesRead >= 64 && view[0] === 0x4d && view[1] === 0x5a) {
            const peOffset = view.readUInt32LE(0x3c);
            if (peOffset < 64) return false;
            const peBuf = Buffer.alloc(6);
            const peRead = await handle.read(peBuf, 0, 6, peOffset);
            return validateNativeHeader(target, view, peBuf.subarray(0, peRead.bytesRead));
        }
        return validateNativeHeader(target, view);
    } finally {
        await handle.close();
    }
}

function serverBinaryName(target) {
    return `l2-server.${target}${target === 'win32-x64' ? '.exe' : ''}`;
}

async function collectServerBinaries(stage, { binaryDir = '', requireAll = false } = {}) {
    const trimmed = String(binaryDir || '').trim();
    if (!trimmed) {
        if (requireAll) throw new Error('L2SOLO_BINARY_DIR is required when L2SOLO_REQUIRE_ALL_BINARIES is enabled.');
        return [];
    }

    const resolvedDir = path.resolve(trimmed);
    let dirStat;
    try {
        dirStat = await fs.promises.lstat(resolvedDir);
    } catch (error) {
        if (error.code === 'ENOENT') throw new Error(`Server binary directory not found: ${resolvedDir}`);
        throw error;
    }
    if (dirStat.isSymbolicLink() || !dirStat.isDirectory()) {
        throw new Error(`Server binary directory must be a real directory: ${resolvedDir}`);
    }

    const expectedByFile = new Map(platforms.map(target => [serverBinaryName(target), target]));
    const entries = await fs.promises.readdir(resolvedDir, { withFileTypes: true });
    const staged = [];
    const seenTargets = new Set();

    for (const entry of entries) {
        if (entry.name === '.DS_Store' || entry.name.endsWith('.stamp')) continue;
        const target = expectedByFile.get(entry.name);
        if (!target) throw new Error(`Unexpected server release artifact: ${entry.name}`);
        if (entry.isSymbolicLink()) throw new Error(`Server release artifact cannot be a symbolic link: ${entry.name}`);
        const source = path.join(resolvedDir, entry.name);
        const stat = await fs.promises.lstat(source);
        if (stat.isSymbolicLink() || !stat.isFile() || stat.size < 8) {
            throw new Error(`Server release artifact is empty or invalid: ${entry.name}`);
        }
        if (!(await verifyNativeBinaryFile(target, source))) {
            throw new Error(`Server release artifact header does not match ${target}: ${entry.name}`);
        }
        const relative = managedPath(`bin/${entry.name}`);
        const destination = path.join(stage, relative);
        await fs.promises.mkdir(path.dirname(destination), { recursive: true });
        await fs.promises.copyFile(source, destination);
        if (process.platform !== 'win32') await fs.promises.chmod(destination, 0o755);
        seenTargets.add(target);
        staged.push(relative);
    }

    if (requireAll) {
        const missing = platforms.filter(target => !seenTargets.has(target));
        if (missing.length) {
            throw new Error(`Missing required server binaries for platforms: ${missing.join(', ')}`);
        }
    }
    return staged.sort();
}

async function main() {
    const pkg = require(path.join(root, 'package.json'));
    const tag = process.env.RELEASE_TAG || `server-v${pkg.version}`;
    const release = plan(tag);
    if (release.component !== 'server') throw new Error('A server tag is required.');
    await fs.promises.mkdir(output, { recursive: true });
    const stage = await fs.promises.mkdtemp(path.join(output, '.server-'));
    try {
        // Git's allowlist excludes live worlds, local keys, geodata and backups.
        const tracked = execFileSync('git', ['ls-files', '-z', '--', 'src', 'scripts', 'data', 'database',
            'config/default.ini', 'config/local.example.ini', 'package.json', 'package-lock.json', 'LICENSE', 'README.md'], { cwd: root }).toString().split('\0').filter(Boolean);
        // Explicit public entry points and the lockfile also support a local
        // pre-commit build; arbitrary untracked files are never included.
        // Platform binaries are collected separately from L2SOLO_BINARY_DIR.
        // Stage launcher-owned server helper scripts into scripts/ in the release archive
        // so already-shipped launcher binaries keep their expected installed layout.
        const serverScripts = execFileSync('git', ['ls-files', '-z', '--', 'launcher/server-scripts'], { cwd: root }).toString().split('\0').filter(Boolean);
        const stagedScriptNames = new Set(serverScripts.map(rel => 'scripts/' + rel.slice('launcher/server-scripts/'.length)));
        for (const required of [...requiredServerFiles, 'package-lock.json']) {
            if (!required.startsWith('bin/') && !stagedScriptNames.has(required) && !tracked.includes(required)) tracked.push(required);
        }
        for (const relative of tracked) {
            if (relative.endsWith('.DS_Store')) continue;
            managedPath(relative);
            if (!(await fs.promises.lstat(path.join(root, relative))).isFile()) throw new Error(`Not a regular release file: ${relative}`);
            const target = path.join(stage, relative);
            await fs.promises.mkdir(path.dirname(target), { recursive: true });
            await fs.promises.copyFile(path.join(root, relative), target);
        }
        for (const relative of serverScripts) {
            if (relative.endsWith('.DS_Store')) continue;
            const releaseRelative = 'scripts/' + relative.slice('launcher/server-scripts/'.length);
            managedPath(releaseRelative);
            if (!(await fs.promises.lstat(path.join(root, relative))).isFile()) throw new Error(`Not a regular release file: ${relative}`);
            const target = path.join(stage, releaseRelative);
            await fs.promises.mkdir(path.dirname(target), { recursive: true });
            await fs.promises.copyFile(path.join(root, relative), target);
        }
        const stagedBinaries = await collectServerBinaries(stage, {
            binaryDir: process.env.L2SOLO_BINARY_DIR || process.env.L2SOLO_NATIVE_DIR || '',
            requireAll: process.env.L2SOLO_REQUIRE_ALL_BINARIES === '1' || process.env.L2SOLO_REQUIRE_ALL_NATIVE === '1'
        });
        const npm = process.platform === 'win32' ? 'npm.cmd' : 'npm';
        const installed = spawnSync(npm, ['ci', '--omit=dev', '--ignore-scripts', '--no-audit', '--no-fund'], {
            cwd: stage, stdio: 'inherit', shell: process.platform === 'win32'
        });
        if (installed.status !== 0) throw new Error('Server dependencies could not be installed.');
        const files = (await collect(stage, stage)).sort((a, b) => a.path.localeCompare(b.path));
        const name = `L2Solo-Server-v${pkg.version}.zip`;
        const archivePath = path.join(output, name);
        await new Promise((resolve, reject) => {
            const stream = fs.createWriteStream(archivePath);
            const zip = archiver('zip', { zlib: { level: 9 } });
            stream.on('close', resolve);
            stream.on('error', reject);
            zip.on('error', reject);
            zip.on('warning', reject);
            zip.pipe(stream);
            for (const file of files) zip.file(path.join(stage, file.path), { name: file.path, mode: file.path.startsWith('bin/') ? 0o755 : 0o644 });
            zip.finalize().catch(reject);
        });
        const schema = databaseSchema(root);
        const manifest = validateManifest({ schemaVersion: 2, component: 'server', tag, version: pkg.version, channel: release.channel,
            sourceCommit: process.env.RELEASE_SOURCE_SHA || execFileSync('git', ['rev-parse', 'HEAD'], { cwd: root, encoding: 'utf8' }).trim(),
            ...schema, startupProtocolVersion: 2,
            minimumLauncherVersion: pkg.l2soloRelease.minimumLauncherVersion, runtime: { version: pkg.l2soloRelease.runtimeVersion },
            archive: { name, bytes: (await fs.promises.stat(archivePath)).size, sha256: await sha256(archivePath) }, files }, tag);
        await writeJson(path.join(output, 'l2solo-release.json'), manifest);
        const binarySummary = stagedBinaries.length ? `, ${stagedBinaries.length} native binaries` : '';
        console.log(`Packaged ${tag}: ${files.length} verified files${binarySummary}, ${(manifest.archive.bytes / 1024 ** 2).toFixed(1)} MB`);
    } finally { await fs.promises.rm(stage, { recursive: true, force: true }); }
}
if (require.main === module) main().catch(error => { console.error(error); process.exitCode = 1; });
module.exports = { databaseSchema, validateNativeHeader, collectServerBinaries, serverBinaryName };
