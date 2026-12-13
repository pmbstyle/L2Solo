'use strict';

const { test, after } = require('node:test');
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const os = require('node:os');
const crypto = require('node:crypto');
const { EventEmitter } = require('node:events');
const { fork } = require('node:child_process');
const net = require('node:net');
const archiver = require('archiver');
const { Controller } = require('../main/controller.cjs');
const { RuntimeManager, prepareRuntime, targetFor } = require('../main/runtime.cjs');
const { ReleaseCatalog } = require('../main/release-catalog.cjs');
const { LauncherUpdates, validateFeed } = require('../main/launcher-updates.cjs');
const { platforms, requiredServerFiles, assetUrl, listReleases, selectRelease, latestRelease, launcherRelease, validateManifest, validateLauncherManifest, channelOf, newerVersion, ReleaseNotFoundError } = require('../main/releases.cjs');
const { applyRelease, extractRelease, markerPath, journalPath, recover } = require('../main/installer.cjs');
const { writeJson, readJson, sha256, canonicalPath, managedPath } = require('../main/files.cjs');
const { collect, verifyTarget, feeds, feedsForChannel } = require('../scripts/launcher-assets.cjs');
const { publish: publishRelease, serverInstallers } = require('../scripts/publish-release.cjs');
const { plan } = require('../scripts/release-plan.cjs');
const { prepare: preparePreview } = require('../scripts/prepare-preview.cjs');
const { databaseSchema, validateNativeHeader, collectNativeBinaries } = require('../scripts/package-server.cjs');
const { prepareWorld, query } = require('./world-fixture.cjs');
const { acquireDatabaseAccess, rejectUpdateBeforeMigrations } = require('../../scripts/database-access.js');

const temporary = fs.mkdtempSync(path.join(os.tmpdir(), 'l2solo-updates-'));
after(() => fs.rmSync(temporary, { recursive: true, force: true, maxRetries: 10 }));
const directory = name => fs.mkdtempSync(path.join(temporary, `${name}-`));
const put = (root, name, value) => { const file = path.join(root, name); fs.mkdirSync(path.dirname(file), { recursive: true }); fs.writeFileSync(file, value); };
async function waitFor(condition) {
    const deadline = Date.now() + 10000;
    while (!condition()) { if (Date.now() > deadline) throw new Error('Timed out waiting for launcher state.'); await new Promise(resolve => setTimeout(resolve, 15)); }
}
async function launcherFixture(version = '1.3.0', sourceCommit = 'a'.repeat(40)) {
    const root = directory('launcher-assets');
    const artifacts = ['mac-arm64.dmg', 'mac-arm64.zip', 'mac-x64.dmg', 'mac-x64.zip', 'linux-x86_64.AppImage', 'linux-amd64.deb', 'windows-x64-Setup.exe', 'windows-x64-Portable.exe'];
    for (const suffix of artifacts) put(root, `L2Solo-Launcher-${version}-${suffix}`, `original signed installer ${version} ${suffix}`);
    for (const [target, filename] of Object.entries(feedsForChannel(channelOf(version)))) {
        const suffix = { 'darwin-arm64': 'mac-arm64.zip', 'darwin-x64': 'mac-x64.zip', 'linux-x64': 'linux-x86_64.AppImage', 'win32-x64': 'windows-x64-Setup.exe' }[target];
        const name = `L2Solo-Launcher-${version}-${suffix}`;
        const bytes = fs.readFileSync(path.join(root, name));
        put(root, filename, JSON.stringify({ version, files: [{ url: name, size: bytes.length, sha512: crypto.createHash('sha512').update(bytes).digest('base64') }] }));
    }
    const manifest = await collect(root, version, sourceCommit);
    const release = { tag_name: manifest.tag, draft: false, prerelease: channelOf(version) === 'preview', assets: [
        { name: 'launcher-release.json', browser_download_url: assetUrl(manifest.tag, 'launcher-release.json') },
        ...manifest.assets.map(asset => ({ ...asset, size: asset.bytes, browser_download_url: assetUrl(manifest.tag, asset.name) }))
    ] };
    return { root, manifest, release, fetcher: async url => url.includes('api.github.com') ? Response.json([release])
        : new Response(fs.readFileSync(path.join(root, new URL(url).pathname.split('/').pop()))) };
}

test('native Linux installer names remain unchanged in stable and preview manifests and downloads', async () => {
    for (const version of ['1.3.0', '1.3.0-preview.1']) {
        const item = await launcherFixture(version);
        const expected = [`L2Solo-Launcher-${version}-linux-x86_64.AppImage`, `L2Solo-Launcher-${version}-linux-amd64.deb`];
        assert.deepEqual(item.manifest.installers['linux-x64'], expected);
        assert.deepEqual(await verifyTarget(item.root, version, 'linux-x64'), expected);
        const info = JSON.parse(fs.readFileSync(path.join(item.root, item.manifest.feeds['linux-x64']), 'utf8'));
        assert.equal(info.files[0].url, expected[0]);
        for (const name of expected) assert.equal(await sha256(path.join(item.root, name)), item.manifest.assets.find(asset => asset.name === name).sha256);
    }
});

test('native artifact verification works before aggregation and rejects missing files and wrong platform feeds', async () => {
    const item = await launcherFixture(), root = directory('native-linux-artifacts'), target = 'linux-x64';
    for (const name of [...item.manifest.installers[target], item.manifest.feeds[target]]) put(root, name, fs.readFileSync(path.join(item.root, name)));
    assert.deepEqual(await verifyTarget(root, '1.3.0', target), item.manifest.installers[target]);
    const appImage = path.join(root, item.manifest.installers[target][0]);
    fs.renameSync(appImage, `${appImage}.missing`);
    await assert.rejects(verifyTarget(root, '1.3.0', target), /Missing installer/);
    fs.renameSync(`${appImage}.missing`, appImage);
    fs.appendFileSync(appImage, 'corrupt');
    await assert.rejects(verifyTarget(root, '1.3.0', target), /does not match/);
    const feed = item.manifest.feeds[target];
    fs.copyFileSync(path.join(item.root, item.manifest.feeds['darwin-arm64']), path.join(item.root, feed));
    await assert.rejects(verifyTarget(item.root, '1.3.0', target), /must reference/);
});

test('legacy Linux x64 aliases remain supported but duplicate format candidates are rejected', async () => {
    const item = await launcherFixture();
    const appImage = item.manifest.installers['linux-x64'][0], deb = item.manifest.installers['linux-x64'][1];
    const legacyAppImage = appImage.replace('x86_64', 'x64'), legacyDeb = deb.replace('amd64', 'x64');
    fs.copyFileSync(path.join(item.root, appImage), path.join(item.root, legacyAppImage));
    await assert.rejects(collect(item.root, '1.3.0'), /Ambiguous installer/);
    fs.unlinkSync(path.join(item.root, appImage));
    fs.renameSync(path.join(item.root, deb), path.join(item.root, legacyDeb));
    const file = path.join(item.root, item.manifest.feeds['linux-x64']), info = JSON.parse(fs.readFileSync(file, 'utf8'));
    info.files[0].url = legacyAppImage;
    put(item.root, item.manifest.feeds['linux-x64'], JSON.stringify(info));
    const manifest = await collect(item.root, '1.3.0');
    assert.deepEqual(manifest.installers['linux-x64'], [legacyAppImage, legacyDeb]);
});

test('component discovery ignores repository Latest, drafts and prereleases and compares versions numerically', async () => {
    const items = [
        { tag_name: 'server-v1.9.0' }, { tag_name: 'launcher-v2.1.0' }, { tag_name: 'server-v1.10.0' },
        { tag_name: 'server-v9.0.0', draft: true }, { tag_name: 'server-v8.0.0', prerelease: true }, { tag_name: 'geodata-v99.0.0' },
        { tag_name: 'v2026.10.30', assets: [] }
    ];
    assert.equal(selectRelease(items, 'server').tag_name, 'server-v1.10.0');
    assert.equal(selectRelease(items, 'launcher').tag_name, 'launcher-v2.1.0');
    assert.equal(selectRelease(items, 'launcher', '3.0.0'), undefined);
    const urls = [];
    const fetched = await listReleases(async url => { urls.push(url); return Response.json(items); });
    assert.equal(selectRelease(fetched, 'server').tag_name, 'server-v1.10.0');
    assert.ok(urls.every(url => !url.endsWith('/latest')));
    const pkg = { version: '1.10.0', l2soloRelease: { minimumLauncherVersion: '0.2.0', runtimeVersion: '22.23.0' } };
    const app = { version: '2.1.0', serverRuntimeVersion: '22.23.0' };
    assert.equal(plan('server-v1.10.0', pkg, app).component, 'server');
    assert.equal(plan('launcher-v2.1.0', pkg, app).component, 'launcher');
    assert.equal(plan('server-v1.10.0', { ...pkg, l2soloRelease: { ...pkg.l2soloRelease, runtimeVersion: '24.0.0' } }, app).runtime, '24.0.0');
    assert.throws(() => plan('server-v2.1.0', pkg, app), /tag must match/);
});

test('release catalog shares concurrent checks, persists its cache and refreshes on request', async () => {
    const userData = directory('catalog');
    let calls = 0;
    const fetcher = async () => { calls++; await new Promise(resolve => setTimeout(resolve, 20)); return Response.json([{ tag_name: 'server-v1.0.0' }]); };
    const catalog = new ReleaseCatalog({ userData, fetcher });
    await Promise.all([catalog.releases(true), catalog.releases(true)]);
    assert.equal(calls, 1);
    const offline = new ReleaseCatalog({ userData, fetcher: async () => { throw new Error('offline'); } });
    assert.equal((await offline.releases())[0].tag_name, 'server-v1.0.0');
    await assert.rejects(offline.releases(true), /offline/);
    assert.equal((await offline.releases())[0].tag_name, 'server-v1.0.0');
});

test('stable and preview discovery stay separate and preview build numbers compare numerically', async () => {
    const items = [
        { tag_name: 'server-v9.0.0' }, { tag_name: 'launcher-v9.0.0' },
        { tag_name: 'server-v0.1.0-preview.9', prerelease: true }, { tag_name: 'server-v0.1.0-preview.10', prerelease: true },
        { tag_name: 'server-v0.1.0-preview.99', prerelease: false }, { tag_name: 'server-v0.1.0-preview.100', prerelease: true, draft: true },
        { tag_name: 'launcher-v0.2.0-preview.10', prerelease: true }
    ];
    const fetched = await listReleases(async () => Response.json(items));
    assert.equal(selectRelease(fetched, 'server').tag_name, 'server-v9.0.0');
    assert.equal(selectRelease(fetched, 'server', '0.0.0', 'preview').tag_name, 'server-v0.1.0-preview.10');
    assert.equal(selectRelease(fetched, 'launcher', '0.0.0', 'preview').tag_name, 'launcher-v0.2.0-preview.10');
    assert.equal(newerVersion('0.2.0-preview.10', '0.2.0-preview.9'), true);
    assert.equal(newerVersion('0.2.0', '0.2.0-preview.999'), true);
    assert.equal(newerVersion('0.2.0-preview.10', '0.2.0'), false);
    assert.equal(newerVersion('0.3.0-preview.1', '0.2.0'), true);
});

test('successful checks without channel releases clear stale updates and report no updates', async () => {
    for (const channel of ['stable', 'preview']) {
        const opposite = channel === 'stable' ? '-preview.1' : '';
        const releases = ['server', 'launcher'].map(component => ({ tag_name: `${component}-v1.0.0${opposite}`, prerelease: Boolean(opposite) }));
        const catalog = { releases: async () => releases };
        const controller = new Controller({ userData: directory('no-releases'), nodePath: process.execPath, catalog, channel });
        controller.latest = { tag: 'server-v0.1.0' };
        controller.state.latest = { tag: 'server-v0.1.0', updateAvailable: true };
        controller.state.updateCheckError = 'Previous check failed';
        const result = await controller.checkUpdates();
        assert.equal(result.updateCheckStatus, 'checked');
        assert.equal(result.updateCheckError, null);
        assert.equal(result.latest, null);
        assert.equal(controller.latest, null);
        assert.equal(result.error, null);
        await assert.rejects(controller.findRelease(), ReleaseNotFoundError);

        const service = new LauncherUpdates({ controller, catalog, channel, currentVersion: '0.2.0', packaged: false });
        service.latest = { tag: 'launcher-v0.3.0' };
        Object.assign(service.state, { status: 'error', availableVersion: '0.3.0', notes: 'Old notes', url: 'https://l2solo.com', error: 'Previous check failed' });
        await service.check();
        assert.equal(service.state.status, 'current');
        for (const field of ['availableVersion', 'notes', 'url', 'error']) assert.equal(service.state[field], null, field);
        assert.equal(service.latest, null);
        assert.throws(() => service.installerUrl(), /Check for launcher updates first/);
    }
});

test('failed update requests remain errors rather than reporting current versions', async () => {
    const failures = [
        { fetcher: async () => { throw new Error('Network unavailable'); }, message: /Network unavailable/ },
        ...[404, 429, 503].map(status => ({ fetcher: async () => new Response('', { status }),
            message: status === 404 ? /Update information could not be found/ : status === 429 ? /request limit/ : /HTTP 503/ }))
    ];
    for (const { fetcher, message } of failures) {
        const controller = new Controller({ userData: directory('failed-update'), nodePath: process.execPath, fetcher });
        const service = new LauncherUpdates({ controller, catalog: controller.catalog, currentVersion: '0.2.0', packaged: false, fetcher });
        await assert.rejects(controller.checkUpdates(), message);
        assert.equal(controller.state.updateCheckStatus, 'error');
        assert.match(controller.state.updateCheckError, message);
        await assert.rejects(service.check(), message);
        assert.equal(service.state.status, 'error');
        assert.match(service.state.error, message);
        controller.catalog.releases = async () => [];
        await controller.checkUpdates();
        await service.check();
        assert.equal(controller.state.updateCheckError, null);
        assert.equal(service.state.error, null);
    }
});

test('missing release assets remain check failures', async () => {
    const releases = ['server', 'launcher'].map(component => ({ tag_name: `${component}-v1.0.0`, assets: [] }));
    const catalog = { releases: async () => releases };
    const controller = new Controller({ userData: directory('incomplete-releases'), nodePath: process.execPath, catalog });
    const service = new LauncherUpdates({ controller, catalog, currentVersion: '0.2.0', packaged: false });
    await assert.rejects(controller.checkUpdates(), /does not contain launcher installation files/);
    await assert.rejects(service.check(), /launcher release is incomplete/);
    assert.equal(controller.state.updateCheckStatus, 'error');
    assert.equal(service.state.status, 'error');
});

function previewPackages(sequence = 10, sourceCommit = 'a'.repeat(40)) {
    const root = directory('preview-packages');
    for (const name of ['package.json', 'package-lock.json', 'launcher/package.json', 'launcher/package-lock.json',
        'release-notes/launcher.md', 'release-notes/server.md']) put(root, name, fs.readFileSync(path.resolve(__dirname, '../..', name)));
    const result = preparePreview(root, sequence, sourceCommit);
    return { root, ...result };
}

test('preview preparation stamps both component locks and isolated application identity from one source', async () => {
    const item = previewPackages();
    const server = await readJson(path.join(item.root, 'package.json')), launcher = await readJson(path.join(item.root, 'launcher/package.json'));
    assert.equal(plan(item.serverTag, server, launcher).channel, 'preview');
    assert.equal(plan(item.launcherTag, server, launcher).channel, 'preview');
    assert.equal(server.l2soloRelease.minimumLauncherVersion, launcher.version);
    assert.equal(launcher.build.appId, 'com.l2solo.launcher.preview');
    assert.equal(launcher.build.productName, 'L2Solo Launcher Preview');
    assert.equal(launcher.name, 'l2solo-launcher-preview');
    assert.equal(launcher.build.linux.executableName, 'l2solo-launcher-preview');
    assert.equal(launcher.releaseChannel, 'preview');
    for (const [directory, version] of [['', server.version], ['launcher', launcher.version]]) {
        const lock = await readJson(path.join(item.root, directory, 'package-lock.json'));
        assert.equal(lock.version, version); assert.equal(lock.packages[''].version, version);
        assert.equal(lock.name, directory ? launcher.name : server.name);
        assert.equal(lock.packages[''].name, lock.name);
    }
    assert.throws(() => preparePreview(item.root, 11, 'invalid'), /full source commit/);
    assert.throws(() => preparePreview(item.root, 11, 'a'.repeat(40)), /stable base versions/);
});

test('preview feeds and installer reuse require the matching preview launcher and source commit', async () => {
    const item = await launcherFixture('0.2.0-preview.10');
    const manifest = { tag: 'server-v0.1.0-preview.10', minimumLauncherVersion: '0.2.0-preview.10', sourceCommit: 'a'.repeat(40) };
    assert.equal(await serverInstallers(directory('paired-preview'), manifest, item.fetcher), '0.2.0-preview.10');
    assert.ok(Object.values(item.manifest.feeds).every(name => name.startsWith('preview-')));
    await assert.rejects(launcherRelease(item.fetcher), /No compatible stable/);
    await assert.rejects(serverInstallers(directory('wrong-preview-source'), { ...manifest, sourceCommit: 'b'.repeat(40) }, item.fetcher), /same source commit/);
    const newer = await launcherFixture('0.2.0-preview.11');
    await assert.rejects(serverInstallers(directory('wrong-preview-build'), manifest, newer.fetcher), /No compatible preview/);
    assert.equal(await serverInstallers(directory('retry-older-preview'), manifest, item.fetcher, [newer.release, item.release]), '0.2.0-preview.10');
    const broken = { ...item.manifest, channel: 'stable' };
    assert.throws(() => validateLauncherManifest(broken, broken.tag), /channel or source/);
    assert.throws(() => validateLauncherManifest({ ...item.manifest, sourceCommit: undefined }, item.manifest.tag), /channel or source/);
});

test('preview application updater uses only its preview feed and previous preview blockmap', async () => {
    const item = await launcherFixture('0.2.0-preview.10');
    for (const platform of ['win32', 'linux']) {
        const updater = new EventEmitter();
        updater.checkForUpdates = async () => ({ updateInfo: { version: item.manifest.version } });
        updater.downloadUpdate = async () => {};
        const controller = { state: {}, publish() {} };
        const service = new LauncherUpdates({ controller, catalog: { releases: async () => [item.release, { tag_name: 'launcher-v9.0.0' }] },
            currentVersion: '0.2.0-preview.9', channel: 'preview', packaged: true, platform, arch: 'x64', appImage: true,
            fetcher: item.fetcher, createUpdater: options => { assert.equal(options.channel, 'preview-x64'); return updater; } });
        await service.check(); await service.download(); await service.downloadPromise;
        assert.equal(service.state.status, 'downloaded');
        assert.equal(updater.allowPrerelease, true); assert.equal(updater.allowDowngrade, false);
        assert.equal(updater.previousBlockmapBaseUrlOverride, assetUrl('launcher-v0.2.0-preview.9', 'placeholder').replace(/[^/]+$/, ''));
    }
});

test('preview publication targets the tested commit and never changes the stable Latest release', async () => {
    const packages = previewPackages(), item = await launcherFixture(packages.launcherVersion);
    let draft = false; const calls = [], uploaded = [];
    const ghClient = args => {
        calls.push(args);
        if (args[1] === 'view') {
            if (!draft) throw new Error('release not found');
            return JSON.stringify(args.at(-1) === 'assets' ? { assets: uploaded } : { isDraft: true, targetCommitish: packages.sourceCommit });
        }
        if (args[1] === 'create') draft = true;
        if (args[1] === 'upload') uploaded.push({ name: path.basename(args[3]), size: fs.statSync(args[3]).size });
        return '';
    };
    await publishRelease({ tag: packages.launcherTag, directory: item.root, packageRoot: packages.root, ghClient,
        sourceCommit: packages.sourceCommit, fetcher: async () => Response.json([]) });
    const create = calls.find(args => args[1] === 'create'), edit = calls.at(-1);
    assert.ok(create.includes('--prerelease')); assert.ok(create.includes('--latest=false'));
    assert.equal(create[create.indexOf('--target') + 1], packages.sourceCommit);
    assert.ok(!create.includes('--verify-tag'));
    assert.ok(edit.includes('--prerelease=true')); assert.ok(edit.includes('--latest=false'));
    assert.match(fs.readFileSync(edit[edit.indexOf('--notes-file') + 1], 'utf8'), /Preview build from develop/);
    await publishRelease({ tag: packages.launcherTag, directory: item.root, packageRoot: packages.root,
        sourceCommit: packages.sourceCommit, fetcher: item.fetcher, ghClient: args => {
            if (args[0] === 'api') return JSON.stringify(item.release);
            assert.equal(args[1], 'view', 'Retry must never replace a published preview launcher');
            return JSON.stringify({ isDraft: false, isPrerelease: true, targetCommitish: packages.sourceCommit });
        } });
    await assert.rejects(publishRelease({ tag: packages.launcherTag, directory: item.root, packageRoot: packages.root,
        sourceCommit: packages.sourceCommit, fetcher: item.fetcher, ghClient: () => JSON.stringify({ isDraft: false, isPrerelease: true, targetCommitish: 'b'.repeat(40) }) }), /source commit/);
});

test('preview server publication discovers its exact launcher even when the anonymous release list is stale', async () => {
    const packages = previewPackages(12), item = await launcherFixture(packages.launcherVersion);
    const server = await serverFixture(oldScript, packages.serverTag, 2, { minimumLauncherVersion: packages.launcherVersion });
    const root = directory('preview-server-publication'), uploaded = [], calls = [];
    put(root, 'l2solo-release.json', JSON.stringify(server.manifest));
    put(root, server.manifest.archive.name, Buffer.from(await (await server.fetcher(assetUrl(server.manifest.tag, server.manifest.archive.name))).arrayBuffer()));
    const ghClient = args => {
        calls.push(args);
        if (args[0] === 'api') {
            assert.equal(args[1], `repos/pmbstyle/L2Solo/releases/tags/${packages.launcherTag}`);
            return JSON.stringify(item.release);
        }
        if (args[1] === 'view') {
            if (args.at(-1) === 'assets') return JSON.stringify({ assets: uploaded });
            throw new Error('release not found');
        }
        if (args[1] === 'upload') uploaded.push({ name: path.basename(args[3]), size: fs.statSync(args[3]).size });
        return '';
    };
    await publishRelease({ tag: packages.serverTag, directory: root, packageRoot: packages.root, sourceCommit: packages.sourceCommit,
        ghClient, fetcher: async url => {
            assert.ok(!url.includes('api.github.com'), 'Preview publication must not depend on the cached release list');
            return item.fetcher(url);
        } });
    assert.equal(calls.filter(args => args[0] === 'api').length, 1);
    assert.ok(calls.at(-1).includes('--prerelease=true')); assert.ok(calls.at(-1).includes('--latest=false'));
    assert.deepEqual((await readJson(path.join(root, 'l2solo-release.json'))).launcher, { version: item.manifest.version, tag: item.manifest.tag });
    for (const name of Object.values(item.manifest.installers).flat()) assert.equal(await sha256(path.join(root, name)), await sha256(path.join(item.root, name)));
    for (const invalid of [{ ...item.release, draft: true }, { ...item.release, tag_name: 'launcher-v0.2.0-preview.99' }]) {
        await assert.rejects(publishRelease({ tag: packages.serverTag, directory: root, packageRoot: packages.root, sourceCommit: packages.sourceCommit,
            fetcher: item.fetcher, ghClient: args => {
                if (args[0] === 'api') return JSON.stringify(invalid);
                if (args[1] === 'view') throw new Error('release not found');
                throw new Error('Must not publish a server with an unavailable companion release');
            } }), /has not finished publication/);
    }
});

test('server release reuses the exact compatible installers and leaves launcher update metadata canonical', async () => {
    const item = await launcherFixture();
    const root = directory('server-publish');
    const manifest = { minimumLauncherVersion: '1.2.0' };
    assert.equal(await serverInstallers(root, manifest, item.fetcher), '1.3.0');
    for (const name of Object.values(item.manifest.installers).flat()) assert.equal(await sha256(path.join(root, name)), await sha256(path.join(item.root, name)));
    assert.deepEqual(manifest.launcher, { version: '1.3.0', tag: 'launcher-v1.3.0' });
    assert.equal(fs.existsSync(path.join(root, 'latest-x64.yml')), false);
    await assert.rejects(serverInstallers(directory('incompatible'), { minimumLauncherVersion: '2.0.0' }, item.fetcher), /No compatible/);
    put(root, item.manifest.installers['win32-x64'][0], 'corrupt');
    await assert.rejects(serverInstallers(root, manifest, item.fetcher), /checksum mismatch/);
});

test('launcher manifest and feeds reject missing platforms, foreign URLs and mismatched file hashes', async () => {
    const item = await launcherFixture();
    const selected = await launcherRelease(item.fetcher);
    assert.equal(selected.version, '1.3.0');
    const broken = structuredClone(item.manifest); delete broken.feeds['darwin-arm64'];
    assert.throws(() => validateLauncherManifest(broken, broken.tag), /Missing launcher update feed/);
    const target = 'win32-x64', name = item.manifest.feeds[target];
    const info = JSON.parse(fs.readFileSync(path.join(item.root, name), 'utf8'));
    info.files[0].url = 'https://example.com/foreign.exe';
    const text = JSON.stringify(info), manifest = structuredClone(item.manifest);
    Object.assign(manifest.assets.find(asset => asset.name === name), { bytes: Buffer.byteLength(text), sha256: crypto.createHash('sha256').update(text).digest('hex') });
    assert.throws(() => validateFeed(text, manifest, target), /does not match/);
    const invalid = structuredClone(item.manifest); invalid.assets[0].sha256 = 'wrong';
    assert.throws(() => validateLauncherManifest(invalid, invalid.tag), /Invalid launcher release asset/);
});

test('release publisher exposes a complete draft only after every asset is uploaded and verified', async () => {
    const item = await launcherFixture(require('../package.json').version);
    const calls = [], uploaded = [];
    let draft = false;
    const ghClient = args => {
        calls.push(args);
        if (args[1] === 'create') { draft = true; return ''; }
        if (args[1] === 'upload') { uploaded.push({ name: path.basename(args[3]), size: fs.statSync(args[3]).size }); return ''; }
        if (args[1] === 'view') {
            if (!draft) throw new Error('release not found');
            return JSON.stringify(args.at(-1) === 'assets' ? { assets: uploaded } : { body: 'Generated component notes', isDraft: true });
        }
        assert.equal(args[1], 'edit');
        assert.equal(uploaded.length, item.manifest.assets.length + 1);
        assert.ok(args.includes('--draft=false')); assert.ok(args.includes('--latest=false'));
        return '';
    };
    await publishRelease({ tag: item.manifest.tag, directory: item.root, ghClient,
        fetcher: async () => Response.json([{ tag_name: 'server-v9.0.0' }, { tag_name: 'launcher-v0.1.0' }]) });
    const create = calls.find(args => args[1] === 'create');
    assert.ok(create.includes('--notes-file'));
    assert.ok(!create.includes('--generate-notes'));
    const notes = fs.readFileSync(path.join(__dirname, '../../release-notes/launcher.md'), 'utf8').trim();
    assert.equal(fs.readFileSync(create[create.indexOf('--notes-file') + 1], 'utf8'), `${notes}\n`);
    assert.equal(calls.at(-1)[1], 'edit');
    await assert.rejects(publishRelease({ tag: item.manifest.tag, directory: item.root,
        ghClient: () => JSON.stringify({ isDraft: false }), fetcher: async () => { throw new Error('Must not fetch a published version'); } }), /already published/);
    draft = true;
    await assert.rejects(publishRelease({ tag: item.manifest.tag, directory: item.root,
        fetcher: async () => Response.json([]), ghClient: args => {
            if (args[1] === 'edit') throw new Error('Must not publish an incomplete draft');
            return args.at(-1) === 'assets' ? JSON.stringify({ assets: [] }) : JSON.stringify({ isDraft: true });
        } }), /missing or unexpected assets/);
});

test('Node runtime targets use official platform archive names and stable runtime versions', () => {
    assert.equal(targetFor('22.23.0', 'win32', 'x64').archive, 'node-v22.23.0-win-x64.zip');
    assert.equal(targetFor('22.23.0', 'darwin', 'arm64').archive, 'node-v22.23.0-darwin-arm64.tar.gz');
    assert.equal(targetFor('22.23.0', 'linux', 'x64').archive, 'node-v22.23.0-linux-x64.tar.gz');
    assert.throws(() => targetFor('22.23.0-preview.1'), /Unsupported/);
});

test('Windows runtime ZIP rejects a symlink followed by a duplicate file without writing outside staging', async () => {
    const root = directory('runtime-symlink'), archive = path.join(root, 'runtime.zip');
    const sentinel = path.join(root, 'outside.txt');
    put(root, 'outside.txt', 'original');
    const target = targetFor('22.23.0', 'win32', 'x64');
    await new Promise((resolve, reject) => {
        const zip = archiver('zip'), output = fs.createWriteStream(archive);
        output.on('close', resolve); output.on('error', reject); zip.on('error', reject); zip.pipe(output);
        zip.symlink(`${target.basename}/node.exe`, sentinel);
        zip.append('overwritten', { name: `${target.basename}/node.exe` });
        zip.finalize().catch(reject);
    });
    const bytes = fs.readFileSync(archive), checksum = await sha256(archive);
    await assert.rejects(prepareRuntime(path.join(root, 'output'), { version: '22.23.0', platform: 'win32', arch: 'x64',
        fetcher: async url => new Response(url.endsWith('SHASUMS256.txt') ? `${checksum}  ${target.archive}\n` : bytes) }), /Unsafe Node.js archive entry/);
    assert.equal(fs.readFileSync(sentinel, 'utf8'), 'original');
});

test('private Node runtime survives application changes, repairs corruption and never needs system installation', async () => {
    const userData = directory('runtime-profile');
    const runtime = new RuntimeManager({ userData, bundledNode: process.execPath, defaultVersion: process.versions.node,
        fetcher: async () => { throw new Error('No network allowed'); } });
    const cached = await runtime.ensure();
    assert.ok(cached.startsWith(path.join(userData, 'runtimes')));
    assert.notEqual(cached, process.execPath);
    const metadata = await readJson(path.join(path.dirname(cached), 'runtime.json'));
    assert.equal(metadata.version, process.versions.node);
    assert.equal(await sha256(cached), metadata.executableSha256);
    const movedApp = new RuntimeManager({ userData, bundledNode: path.join(temporary, 'old-app-removed'), defaultVersion: process.versions.node });
    assert.equal(await movedApp.ensure(), cached);
    fs.writeFileSync(cached, 'damaged');
    assert.equal(await runtime.ensure(), cached);
    assert.equal(await sha256(cached), await sha256(process.execPath));
    let requests = 0;
    await assert.rejects(prepareRuntime(directory('invalid-runtime'), { version: '22.23.0', fetcher: async url => {
        requests++;
        return new Response(url.endsWith('SHASUMS256.txt') ? `${'0'.repeat(64)}  ${targetFor('22.23.0').archive}\n` : 'corrupt archive');
    } }), /checksum mismatch/);
    assert.equal(requests, 2);
});

test('launcher downloads in the background and installs only after graceful server shutdown', async () => {
    const item = await launcherFixture();
    const controller = new EventEmitter();
    controller.state = {}; controller.publish = () => {};
    controller.child = { pid: 1 }; controller.busy = false;
    const order = [];
    controller.stop = async () => { order.push('stop'); controller.child = null; controller.releasePromise = Promise.resolve().then(() => order.push('drained')); };
    const updater = new EventEmitter();
    updater.checkForUpdates = async () => ({ updateInfo: { version: item.manifest.version } });
    let finishDownload;
    updater.downloadUpdate = () => new Promise(resolve => { finishDownload = resolve; });
    updater.quitAndInstall = () => order.push('install');
    const service = new LauncherUpdates({ controller, catalog: { releases: async () => [item.release] }, currentVersion: '1.2.0',
        packaged: true, platform: 'win32', arch: 'x64', fetcher: item.fetcher, createUpdater: options => {
            assert.equal(options.channel, 'latest-x64'); assert.ok(options.url.includes('/launcher-v1.3.0/')); return updater;
        }, beforeInstall: () => order.push('quit-authorized') });
    await service.check(); await service.download();
    await waitFor(() => finishDownload);
    assert.deepEqual(order, []); assert.ok(controller.child);
    assert.equal(updater.autoInstallOnAppQuit, false);
    assert.equal(updater.previousBlockmapBaseUrlOverride, 'https://github.com/pmbstyle/L2Solo/releases/download/launcher-v1.2.0/');
    await assert.rejects(service.install(), /Download the launcher/);
    finishDownload(); await service.downloadPromise;
    controller.busy = true;
    await assert.rejects(service.install(), /current server operation/);
    controller.busy = false;
    await service.install();
    assert.deepEqual(order, ['stop', 'drained', 'quit-authorized', 'install']);
    assert.equal(service.state.status, 'installing');
});

test('certificate-free macOS updates use the matching DMG and never stop the server or invoke a native updater', async () => {
    const item = await launcherFixture();
    for (const arch of ['arm64', 'x64']) {
        const controller = { state: {}, publish() {}, child: { pid: 1 }, stop() { throw new Error('Manual download must not stop the server'); } };
        const service = new LauncherUpdates({ controller, catalog: { releases: async () => [item.release] }, currentVersion: '1.2.0',
            packaged: true, platform: 'darwin', arch, fetcher: item.fetcher, createUpdater() { throw new Error('Must not create the signed-app updater'); } });
        await service.check();
        assert.equal(service.state.supported, false);
        assert.equal(service.state.status, 'available');
        assert.equal(service.installerUrl(), assetUrl('launcher-v1.3.0', `L2Solo-Launcher-1.3.0-mac-${arch}.dmg`));
        await assert.rejects(service.download(), /Download this launcher update from GitHub/);
        service.state.status = 'downloaded';
        await assert.rejects(service.install(), /Download the installer/);
        assert.ok(controller.child);
        assert.equal(controller.appUpdating, undefined);
    }
    const pkg = require('../package.json');
    assert.equal(pkg.build.forceCodeSigning, false);
    assert.equal(pkg.build.mac.identity, '-');
    assert.equal(pkg.build.mac.notarize, false);
});

test('certificate-free builds keep automatic NSIS/AppImage updates and route portable/DEB downloads correctly', async () => {
    const item = await launcherFixture();
    const cases = [
        { platform: 'win32', portable: false, supported: true, suffix: 'windows-x64-Setup.exe' },
        { platform: 'win32', portable: true, supported: false, suffix: 'windows-x64-Portable.exe' },
        { platform: 'linux', appImage: true, supported: true, suffix: 'linux-x86_64.AppImage' },
        { platform: 'linux', appImage: false, supported: false, suffix: 'linux-amd64.deb' }
    ];
    for (const entry of cases) {
        const controller = { state: {}, publish() {} };
        const service = new LauncherUpdates({ controller, catalog: { releases: async () => [item.release] }, currentVersion: '1.2.0',
            packaged: true, arch: 'x64', fetcher: item.fetcher, ...entry });
        await service.check();
        assert.equal(service.state.supported, entry.supported);
        assert.equal(service.installerUrl(), assetUrl('launcher-v1.3.0', `L2Solo-Launcher-1.3.0-${entry.suffix}`));
    }
});

async function serverFixture(script, tag = 'v0.1.0', schemaVersion = 1, { sourceCommit = 'a'.repeat(40), minimumLauncherVersion = '0.2.0', migrationNames } = {}) {
    const stage = directory('server-stage');
    const migrationCheckpoint = schemaVersion === 2
        ? "if(process.env.L2NODE_UPDATE_TRIAL==='1'){require('./database-access.js').beginUpdateMigrations(process.cwd(),JSON.parse(process.env.L2NODE_UPDATE_DATABASES));}\n" : '';
    const contents = { 'package.json': JSON.stringify({ version: tag.replace(/^(server-)?v/, '') }),
        'config/default.ini': '[Database]\npath = tmp/world-data.sqlite\nhistoryPath = tmp/world-history.sqlite\n[General]\nmaxLevel = 78\n',
        'scripts/run-server.js': migrationCheckpoint + script, 'scripts/geodata-release.json': '{}',
        'scripts/database-access.js': fs.readFileSync(path.resolve(__dirname, '../../scripts/database-access.js'), 'utf8'),
        'scripts/geodata-bootstrap.js': 'module.exports={async inspectDirectory(){return {valid:true,fileCount:1}},async ensureGeodata(){return {valid:true,fileCount:1}}};',
        'src/NodeL2.js': '// entry', 'src/Server.js': '// listeners', 'scripts/launcher-population.js': '// status' };
    const files = [];
    for (const [name, value] of Object.entries(contents)) { put(stage, name, value); files.push({ path: name, bytes: Buffer.byteLength(value), sha256: await sha256(path.join(stage, name)) }); }
    const archive = path.join(directory('server-archive'), `L2Solo-Server-${tag.replace(/^server-/, '')}.zip`);
    await new Promise((resolve, reject) => {
        const zip = archiver('zip'), output = fs.createWriteStream(archive);
        output.on('close', resolve); zip.on('error', reject); zip.pipe(output);
        for (const file of files) zip.file(path.join(stage, file.path), { name: file.path });
        zip.finalize().catch(reject);
    });
    const bytes = fs.readFileSync(archive);
    const manifest = validateManifest({ schemaVersion, tag, minimumLauncherVersion,
        ...(channelOf(tag) === 'preview' ? { sourceCommit, channel: 'preview' } : {}),
        ...(schemaVersion === 2 ? { component: 'server', version: tag.replace(/^(server-)?v/, ''), databaseSchemaVersion: 1, startupProtocolVersion: 2, runtime: { version: process.versions.node },
            ...(migrationNames ? { databaseMigrationNames: migrationNames } : {}) } : {}),
        archive: { name: path.basename(archive), bytes: bytes.length, sha256: await sha256(archive) }, files }, tag);
    const release = { tag_name: tag, prerelease: channelOf(tag) === 'preview', assets: [{ name: 'l2solo-release.json', browser_download_url: assetUrl(tag, 'l2solo-release.json') },
        { name: manifest.archive.name, size: bytes.length, browser_download_url: assetUrl(tag, manifest.archive.name) }] };
    return { stage, manifest, release, fetcher: async url => url.includes('api.github.com') ? Response.json([release])
        : url.endsWith('l2solo-release.json') ? Response.json(manifest) : new Response(bytes) };
}
const oldScript = "console.log('GameServer :: successful init'); process.on('message',m=>{if(m.type==='shutdown')process.exit(0)});process.on('disconnect',()=>process.exit(0));";
const trialReady = `${oldScript}\nprocess.send({type:'launcher:initialized'});for(const service of ['AuthServer','GameServer'])process.send({type:'launcher:listening',service});`;
const migration = `const path=require('node:path'),{DatabaseSync}=require('node:sqlite');
    const world=new DatabaseSync(path.join(process.env.L2NODE_RUNTIME_DIR,'world-data.sqlite'));
    world.exec('CREATE TABLE failed_migration(value TEXT)');world.close();
    const history=new DatabaseSync(path.join(process.env.L2NODE_RUNTIME_DIR,'world-history.sqlite'));
    history.exec("UPDATE bot_life_events SET summary='during-update'");history.close();`;
async function upgrade(script, timeout = 5000, confirmDatabaseRestore = async () => { throw new Error('Unexpected database restore prompt'); }) {
    const root = directory('world');
    const initial = await serverFixture(oldScript);
    await applyRelease(root, initial.stage, initial.manifest);
    put(root, 'config/local.ini', ''); prepareWorld(root, process.execPath);
    const next = await serverFixture(script, 'server-v0.2.0', 2);
    const controller = new Controller({ userData: directory('world-profile'), nodePath: process.execPath, fetcher: next.fetcher, startupTimeout: timeout, confirmDatabaseRestore });
    await controller.choose(root); await controller.install();
    assert.equal(controller.state.updatePending, true);
    return { root, controller, initial };
}

test('installation keeps its selected release and runtime when a background check finds a newer incompatible release', async () => {
    for (const phase of ['runtime', 'archive']) {
        const current = await serverFixture(oldScript, 'server-v0.1.0', 2);
        const newer = await serverFixture(oldScript + '\n// newer release', 'server-v0.2.0', 2);
        newer.manifest.minimumLauncherVersion = '99.0.0';
        newer.manifest.runtime.version = '24.0.0';
        const root = directory(`release-race-${phase}`), selectedRuntimes = [];
        let controller, installing = false, discoveredNewer = false;
        const discoverNewer = async () => { discoveredNewer = true; await controller.checkUpdates(); };
        const runtimeManager = { async ensure(version) {
            selectedRuntimes.push(version);
            if (installing && phase === 'runtime' && !discoveredNewer) await discoverNewer();
            return process.execPath;
        } };
        const fetcher = async url => {
            if (phase === 'archive' && url === assetUrl(current.manifest.tag, current.manifest.archive.name) && !discoveredNewer) await discoverNewer();
            if (url.includes('api.github.com')) return (discoveredNewer ? newer : current).fetcher(url);
            return (url.includes(`/${newer.manifest.tag}/`) ? newer : current).fetcher(url);
        };
        controller = new Controller({ userData: directory(`race-profile-${phase}`), nodePath: process.execPath, runtimeManager, fetcher });
        await controller.choose(root);
        installing = true;
        await controller.install();
        assert.equal(discoveredNewer, true, phase);
        assert.deepEqual(selectedRuntimes.filter(Boolean), [current.manifest.runtime.version], phase);
        assert.equal(controller.state.version, current.manifest.tag, phase);
        assert.equal((await readJson(markerPath(root))).tag, current.manifest.tag, phase);
        assert.equal((await readJson(path.join(root, 'package.json'))).version, '0.1.0', phase);
        assert.equal(controller.state.latest.tag, newer.manifest.tag, phase);
        assert.equal(controller.state.latest.updateAvailable, true, phase);
        assert.equal(controller.state.latest.launcherUpdateRequired, true, phase);
        assert.ok(controller.state.logs.some(entry => entry.line.startsWith(`Installed ${current.manifest.tag}:`)), phase);
    }
});

const configuredMigration = `const fs=require('node:fs'),path=require('node:path'),{DatabaseSync}=require('node:sqlite');
    fs.writeFileSync('tmp/trial-started','yes');
    const ini=fs.readFileSync(process.env.L2NODE_CONFIG_FILE,'utf8');
    const world=new DatabaseSync(path.resolve(ini.match(/^path\\s*=\\s*(.+)$/m)[1]));
    world.exec('CREATE TABLE wrong_world_migration(value INTEGER)');world.close();
    const history=new DatabaseSync(path.resolve(ini.match(/^historyPath\\s*=\\s*(.+)$/m)[1]));
    history.exec("UPDATE bot_life_events SET summary='wrong-world-migration'");history.close();process.exit(7);`;
function alternateWorld(root) {
    const paths = [path.join(root, 'tmp/other-world.sqlite'), path.join(root, 'tmp/other-history.sqlite')];
    fs.copyFileSync(path.join(root, 'tmp/world-data.sqlite'), paths[0]);
    fs.copyFileSync(path.join(root, 'tmp/world-history.sqlite'), paths[1]);
    return paths;
}

test('pending trial starts changed world/history paths silently without changing either pair', async () => {
    for (const changed of ['world', 'history', 'both', 'during-preparation']) {
        const { root, controller } = await upgrade(trialReady);
        const original = [path.join(root, 'tmp/world-data.sqlite'), path.join(root, 'tmp/world-history.sqlite')];
        const other = alternateWorld(root);
        const files = [...original, ...other], hashes = await Promise.all(files.map(sha256));
        const local = path.join(root, 'config/local.ini'), ini = fs.readFileSync(local, 'utf8');
        const modified = ini.replace('path = tmp/world-data.sqlite', `path = ${changed === 'history' ? original[0] : other[0]}`)
            .replace('historyPath = tmp/world-history.sqlite', `historyPath = ${changed === 'world' ? original[1] : other[1]}`);
        const prepare = controller.ensureGeodata.bind(controller);
        if (changed === 'during-preparation') controller.ensureGeodata = async () => { await prepare(); fs.writeFileSync(local, modified); };
        else fs.writeFileSync(local, modified);
        try {
            await controller.start();
            await waitFor(() => controller.state.phase === 'running');
            assert.equal(controller.state.error, null, changed);
            assert.equal(fs.existsSync(journalPath(root)), false, changed);
            assert.deepEqual(await Promise.all(files.map(sha256)), hashes, changed);
        } finally { await controller.stop(); }
    }
});

test('pending trial starts a copied database at the same configured path without a warning or restore prompt', async () => {
    const { root, controller } = await upgrade(trialReady);
    const world = path.join(root, 'tmp/world-data.sqlite'), moved = `${world}.original`;
    const [other] = alternateWorld(root);
    fs.renameSync(world, moved);
    fs.copyFileSync(other, world);
    try {
        query(root, process.execPath, 'UPDATE characters SET level=70 RETURNING id');
        const hash = await sha256(world);
        await controller.start();
        await waitFor(() => controller.state.phase === 'running');
        assert.equal(controller.state.error, null);
        assert.equal(await sha256(world), hash);
        assert.equal(fs.existsSync(journalPath(root)), false);
    } finally { await controller.stop(); }
});

test('declining recovery after a migration failure preserves the replacement pair and asks only after failure', async () => {
    let prompts = 0, answer;
    const choice = new Promise(resolve => { answer = resolve; });
    const { root, controller } = await upgrade(configuredMigration, 5000, async () => { prompts++; return choice; });
    const original = await readJson(journalPath(root));
    const paths = [path.join(root, 'tmp/world-data.sqlite'), path.join(root, 'tmp/world-history.sqlite')];
    const replacements = alternateWorld(root);
    for (const [index, file] of paths.entries()) {
        fs.renameSync(file, `${file}.original`);
        fs.renameSync(replacements[index], file);
    }
    query(root, process.execPath, 'UPDATE characters SET level=70 RETURNING id');
    query(root, process.execPath, "UPDATE bot_life_events SET summary='imported-world' RETURNING id", true);
    assert.equal(prompts, 0);
    try {
        await controller.start();
        await waitFor(() => prompts === 1);
        const hashes = await Promise.all(paths.map(sha256));
        assert.equal(controller.busy, true, 'recovery waits for the answer');
        assert.equal((await readJson(markerPath(root))).tag, 'server-v0.2.0', 'no code rollback before the answer');
        assert.equal(query(root, process.execPath, "SELECT name FROM sqlite_master WHERE name='wrong_world_migration'").length, 1);
        answer(false);
        await controller.releasePromise;
        for (const file of original.databaseBackup.files) {
            assert.equal(await sha256(path.join(root, '.l2solo/backups', original.id, 'databases', file.name)), file.sha256,
                'the earlier snapshot remains available');
        }
        assert.equal((await readJson(markerPath(root))).tag, 'v0.1.0');
        assert.equal(fs.existsSync(journalPath(root)), false);
        assert.deepEqual(await Promise.all(paths.map(sha256)), hashes, 'No keeps the current pair byte-for-byte');
        assert.equal(query(root, process.execPath, 'SELECT level FROM characters LIMIT 1')[0].level, 70);
        assert.equal(query(root, process.execPath, 'SELECT summary FROM bot_life_events LIMIT 1', true)[0].summary, 'wrong-world-migration');
        assert.equal(prompts, 1);
        const restarted = new Controller({ userData: directory('declined-profile'), nodePath: process.execPath,
            confirmDatabaseRestore: async () => { throw new Error('Must not ask again'); } });
        await restarted.choose(root);
        assert.deepEqual(await Promise.all(paths.map(sha256)), hashes);
    } finally { answer(false); await controller.stop(); }
});

test('pending trial accepts a retargeted database symlink without a warning', { skip: process.platform === 'win32' ? 'Creating symlinks requires Windows developer mode or elevation.' : false }, async () => {
    const { root, controller } = await upgrade(trialReady);
    const world = path.join(root, 'tmp/world-data.sqlite'), moved = `${world}.original`;
    const [other] = alternateWorld(root);
    fs.renameSync(world, moved);
    fs.symlinkSync(other, world);
    try {
        await controller.start();
        await waitFor(() => controller.state.phase === 'running');
        assert.equal(controller.state.error, null);
        assert.equal(fs.existsSync(journalPath(root)), false);
    } finally { await controller.stop(); }
});

test('a refused startup preserves a replacement world when recovery resumes after a launcher restart', async () => {
    const { root } = await upgrade(configuredMigration);
    const world = path.join(root, 'tmp/world-data.sqlite'), moved = `${world}.original`;
    const journal = await readJson(journalPath(root));
    fs.renameSync(world, moved);
    fs.copyFileSync(moved, world);
    query(root, process.execPath, "UPDATE characters SET name='ReplacementWorld' WHERE id=11 RETURNING name");
    const expectedHash = await sha256(world);
    const expectedHistoryHash = await sha256(path.join(root, 'tmp/world-history.sqlite'));
    await writeJson(journalPath(root), { ...journal, phase: 'starting' });
    rejectUpdateBeforeMigrations(root, journal.databaseBackup.files);
    assert.equal((await readJson(journalPath(root))).phase, 'rejected');
    const restarted = new Controller({ userData: directory('refused-profile'), nodePath: process.execPath });
    await restarted.choose(root);
    assert.equal((await readJson(markerPath(root))).tag, 'v0.1.0');
    assert.equal(await sha256(world), expectedHash);
    assert.equal(await sha256(path.join(root, 'tmp/world-history.sqlite')), expectedHistoryHash);
    assert.equal(fs.existsSync(journalPath(root)), false);
});

test('a crash before the server database guard preserves a replacement world without a rejection marker', async () => {
    const { root } = await upgrade(configuredMigration);
    const world = path.join(root, 'tmp/world-data.sqlite'), moved = `${world}.original`;
    const journal = await readJson(journalPath(root));
    fs.renameSync(world, moved); fs.copyFileSync(moved, world);
    query(root, process.execPath, "UPDATE characters SET name='ReplacementBeforeGuard' WHERE id=11 RETURNING name");
    const hash = await sha256(world);
    await writeJson(journalPath(root), { ...journal, phase: 'starting' });
    const restarted = new Controller({ userData: directory('pre-guard-crash-profile'), nodePath: process.execPath });
    await restarted.choose(root);
    assert.equal((await readJson(markerPath(root))).tag, 'v0.1.0');
    assert.equal(await sha256(world), hash);
    assert.equal(fs.existsSync(journalPath(root)), false);
});

test('legacy recovery asks before restoring a changed database and honors No', async () => {
    const { root } = await upgrade(configuredMigration);
    const world = path.join(root, 'tmp/world-data.sqlite'), moved = `${world}.original`;
    const journal = await readJson(journalPath(root));
    fs.renameSync(world, moved); fs.copyFileSync(moved, world);
    query(root, process.execPath, "UPDATE characters SET name='LegacyReplacement' WHERE id=11 RETURNING name");
    const hash = await sha256(world);
    await writeJson(journalPath(root), { ...journal, startupProtocolVersion: 1, phase: 'starting' });
    let prompts = 0;
    const restarted = new Controller({ userData: directory('legacy-recovery-profile'), nodePath: process.execPath,
        confirmDatabaseRestore: async () => { prompts++; return false; } });
    await restarted.choose(root);
    assert.equal(prompts, 1);
    assert.equal(await sha256(world), hash);
    assert.equal(fs.readFileSync(path.join(root, 'scripts/run-server.js'), 'utf8'), oldScript);
    assert.equal(fs.existsSync(journalPath(root)), false);
});

test('an interrupted database rollback can resume after its own file replacements', async () => {
    const { root, controller } = await upgrade(configuredMigration);
    const journal = await readJson(journalPath(root));
    await writeJson(journalPath(root), { ...journal, phase: 'migrating' });
    query(root, process.execPath, "UPDATE characters SET name='InterruptedMigration' WHERE id=11 RETURNING name");
    const release = await controller.guard();
    try {
        await assert.rejects(recover(root, () => {}, { confirmDatabaseRestore: async () => true, restoreDatabases: async current => {
            await controller.helper('update-data.cjs', ['restore', JSON.stringify({ id: current.id, ...current.databaseBackup })]);
            throw new Error('Simulated interruption after database replacement');
        } }), /Simulated interruption/);
    } finally { await release(); }
    assert.equal((await readJson(journalPath(root))).phase, 'recovering');
    assert.equal((await readJson(journalPath(root))).databaseRestoreDecision, true);
    const restarted = new Controller({ userData: directory('resume-rollback-profile'), nodePath: process.execPath,
        confirmDatabaseRestore: async () => { throw new Error('The saved Yes decision must not prompt again'); } });
    await restarted.choose(root);
    assert.equal((await readJson(markerPath(root))).tag, 'v0.1.0');
    assert.equal(query(root, process.execPath, 'SELECT name FROM characters WHERE id=11')[0].name, 'Bot');
    assert.equal(fs.existsSync(journalPath(root)), false);
});

test('an interrupted code recovery retains the saved No answer and never restores databases', async () => {
    const { root } = await upgrade(configuredMigration);
    const journal = await readJson(journalPath(root));
    await writeJson(journalPath(root), { ...journal, phase: 'migrating' });
    query(root, process.execPath, "UPDATE characters SET name='KeepAfterFailure' WHERE id=11 RETURNING name");
    const world = path.join(root, 'tmp/world-data.sqlite'), hash = await sha256(world);
    const copy = fs.promises.copyFile;
    let prompts = 0;
    try {
        fs.promises.copyFile = async () => { throw new Error('Interrupted code recovery'); };
        await assert.rejects(recover(root, () => {}, {
            confirmDatabaseRestore: async () => { prompts++; return false; },
            restoreDatabases: async () => { throw new Error('Database restore must not run'); }
        }), /Interrupted code recovery/);
    } finally { fs.promises.copyFile = copy; }
    assert.equal(prompts, 1);
    assert.equal((await readJson(journalPath(root))).databaseRestoreDecision, false);
    const restarted = new Controller({ userData: directory('resume-declined-profile'), nodePath: process.execPath,
        confirmDatabaseRestore: async () => { throw new Error('The saved No decision must not prompt again'); } });
    await restarted.choose(root);
    assert.equal(await sha256(world), hash);
    assert.equal((await readJson(markerPath(root))).tag, 'v0.1.0');
    assert.equal(fs.existsSync(journalPath(root)), false);
});

test('recovery of an older journal pins confirmed destinations across interruption and configuration changes', async () => {
    let prompts = 0;
    const { root, controller } = await upgrade(configuredMigration, 5000, async journal => {
        prompts++;
        assert.ok(journal.startupDatabasePaths[0].path.endsWith('other-world.sqlite'));
        return true;
    });
    const journal = await readJson(journalPath(root));
    await writeJson(journalPath(root), { ...journal, phase: 'migrating' });
    const other = alternateWorld(root);
    const local = path.join(root, 'config/local.ini'), ini = fs.readFileSync(local, 'utf8');
    fs.writeFileSync(local, ini.replace('path = tmp/world-data.sqlite', `path = ${other[0]}`)
        .replace('historyPath = tmp/world-history.sqlite', `historyPath = ${other[1]}`));
    query(root, process.execPath, "UPDATE characters SET name='KeepOriginalPair' WHERE id=11 RETURNING name");
    const originalPaths = [path.join(root, 'tmp/world-data.sqlite'), path.join(root, 'tmp/world-history.sqlite')];
    const originalHashes = await Promise.all(originalPaths.map(sha256));
    const helper = controller.helper.bind(controller);
    controller.helper = async (filename, args, ...rest) => {
        if (filename === 'update-data.cjs' && args[0] === 'restore') throw new Error('Interrupted before database restore');
        return helper(filename, args, ...rest);
    };
    const release = await controller.guard();
    try { await assert.rejects(controller.recoverUpdate(), /Interrupted before database restore/); }
    finally { await release(); }
    assert.equal(prompts, 1);
    const pending = await readJson(journalPath(root));
    assert.equal(pending.databaseRestoreDecision, true);
    assert.deepEqual(pending.startupDatabasePaths.map(file => file.canonicalPath), other.map(canonicalPath));
    fs.writeFileSync(local, ini);
    const restarted = new Controller({ userData: directory('pinned-recovery-profile'), nodePath: process.execPath,
        confirmDatabaseRestore: async () => { throw new Error('Must not ask again'); } });
    await restarted.choose(root);
    assert.deepEqual(await Promise.all(originalPaths.map(sha256)), originalHashes, 'later config edits must not retarget the confirmed restore');
    assert.deepEqual(await Promise.all(other.map(sha256)), journal.databaseBackup.files.map(file => file.sha256));
});

test('recovery locks the recorded world even when an interrupted install is missing its entry point', async () => {
    const { root, controller } = await upgrade(configuredMigration);
    fs.rmSync(path.join(root, 'scripts/run-server.js'));
    controller.state.installed = false;
    const release = acquireDatabaseAccess(path.join(root, 'tmp/world-data.sqlite'));
    try {
        await assert.rejects(controller.guard().then(async unlock => {
            await unlock();
            throw new Error('Recovery did not lock the recorded world');
        }), /world is in use/);
    } finally { release(); }
});

test('restore refuses overlapping world/history destinations before changing either database', async () => {
    const { root, controller } = await upgrade(configuredMigration);
    const journal = await readJson(journalPath(root));
    const paths = [path.join(root, 'tmp/world-data.sqlite'), path.join(root, 'tmp/world-history.sqlite')];
    const hashes = await Promise.all(paths.map(sha256));
    const files = journal.databaseBackup.files.map(file => ({ ...file, path: paths[0], canonicalPath: canonicalPath(paths[0]) }));
    const release = await controller.guard();
    try {
        await assert.rejects(controller.helper('update-data.cjs', ['restore', JSON.stringify({ id: journal.id, files })]), /different database files/);
    } finally { await release(); }
    assert.deepEqual(await Promise.all(paths.map(sha256)), hashes);
});

test('confirmed recovery restores the pair used by the failed startup after database paths were changed', async () => {
    let prompts = 0;
    const { root, controller } = await upgrade(configuredMigration, 5000, async journal => {
        prompts++;
        assert.ok(journal.startupDatabasePaths[0].path.endsWith('other-world.sqlite'));
        return true;
    });
    const originalPaths = [path.join(root, 'tmp/world-data.sqlite'), path.join(root, 'tmp/world-history.sqlite')];
    const originalHashes = await Promise.all(originalPaths.map(sha256));
    const other = alternateWorld(root);
    const local = path.join(root, 'config/local.ini');
    fs.writeFileSync(local, fs.readFileSync(local, 'utf8').replace('path = tmp/world-data.sqlite', `path = ${other[0]}`)
        .replace('historyPath = tmp/world-history.sqlite', `historyPath = ${other[1]}`));
    await controller.start();
    await waitFor(() => !controller.child && !controller.busy);
    await controller.releasePromise;
    assert.equal(prompts, 1);
    assert.deepEqual(await Promise.all(other.map(sha256)), originalHashes, 'Yes restores the failed pair to the saved snapshot');
    assert.deepEqual(await Promise.all(originalPaths.map(sha256)), originalHashes, 'the original file locations stay untouched');
});

test('recovery with no pre-update database files keeps current data without a restore prompt', async () => {
    const { root, controller } = await upgrade(configuredMigration);
    const journal = await readJson(journalPath(root));
    await writeJson(journalPath(root), { ...journal, phase: 'migrating', databaseBackup: {
        files: journal.databaseBackup.files.map(file => ({ ...file, existed: false }))
    } });
    const paths = [path.join(root, 'tmp/world-data.sqlite'), path.join(root, 'tmp/world-history.sqlite')];
    const hashes = await Promise.all(paths.map(sha256));
    const release = await controller.guard();
    try { await controller.recoverUpdate(); } finally { await release(); }
    assert.deepEqual(await Promise.all(paths.map(sha256)), hashes);
    assert.equal(fs.existsSync(journalPath(root)), false);
});

test('failed migration startup restores both databases only after the user chooses Yes', async () => {
    let prompts = 0;
    const { root, controller } = await upgrade(`${migration}\nprocess.exit(7);`, 5000, async journal => {
        prompts++;
        assert.equal(journal.phase, 'migrating');
        assert.equal(journal.startupDatabasePaths.length, 2);
        return true;
    });
    assert.equal(prompts, 0);
    await assert.rejects(controller.wipe('all', 'WIPE ALL'), /pending update/);
    await controller.start();
    await waitFor(() => !controller.child && !controller.busy);
    await controller.releasePromise;
    assert.equal(prompts, 1);
    assert.equal((await readJson(markerPath(root))).tag, 'v0.1.0');
    assert.equal(fs.readFileSync(path.join(root, 'scripts/run-server.js'), 'utf8'), oldScript);
    assert.deepEqual(query(root, process.execPath, "SELECT name FROM sqlite_master WHERE name='failed_migration'"), []);
    assert.ok(query(root, process.execPath, 'SELECT summary FROM bot_life_events', true).every(row => row.summary === 'original'));
    assert.match(controller.state.error, /Previous server files and world data were restored/);
    await controller.start(); await waitFor(() => controller.state.phase === 'running'); await controller.stop();
});

test('an imported newer world is rejected before replacing code or changing its databases', async () => {
    const root = directory('future-world');
    const initial = await serverFixture(oldScript);
    await applyRelease(root, initial.stage, initial.manifest);
    put(root, 'config/local.ini', ''); prepareWorld(root, process.execPath);
    query(root, process.execPath, 'INSERT INTO schema_migrations(version, appliedAt) VALUES (999, 1) RETURNING version');
    const next = await serverFixture(oldScript + '\n// new code', 'server-v0.2.0', 2);
    const controller = new Controller({ userData: directory('future-profile'), nodePath: process.execPath, fetcher: next.fetcher });
    await controller.choose(root);
    await assert.rejects(controller.install(), /schema 999 requires a newer server/);
    assert.equal(fs.readFileSync(path.join(root, 'scripts/run-server.js'), 'utf8'), oldScript);
    assert.equal((await readJson(markerPath(root))).tag, 'v0.1.0');
    assert.equal(query(root, process.execPath, 'SELECT MAX(version) AS version FROM schema_migrations')[0].version, 999);
    assert.equal(fs.existsSync(journalPath(root)), false);
});

test('an imported world with a named migration the release does not know is rejected before replacing code', async () => {
    const root = directory('future-named-world');
    const initial = await serverFixture(oldScript);
    await applyRelease(root, initial.stage, initial.manifest);
    put(root, 'config/local.ini', ''); prepareWorld(root, process.execPath);
    query(root, process.execPath, "INSERT INTO named_migrations(name, appliedAt) VALUES ('known-step', 1), ('from-a-newer-build', 1) RETURNING name");
    const next = await serverFixture(oldScript + '\n// new code', 'server-v0.2.0', 2, { migrationNames: ['known-step'] });
    const controller = new Controller({ userData: directory('future-named-profile'), nodePath: process.execPath, fetcher: next.fetcher });
    await controller.choose(root);
    await assert.rejects(controller.install(), /migration from-a-newer-build requires a newer server/);
    assert.equal(fs.readFileSync(path.join(root, 'scripts/run-server.js'), 'utf8'), oldScript);
    assert.equal((await readJson(markerPath(root))).tag, 'v0.1.0');
    assert.equal(fs.existsSync(journalPath(root)), false);
});

test('the update snapshot checks numbered and named migrations against the release', async () => {
    const root = directory('schema-guard-world');
    const initial = await serverFixture(oldScript);
    await applyRelease(root, initial.stage, initial.manifest);
    put(root, 'config/local.ini', ''); prepareWorld(root, process.execPath);
    const controller = new Controller({ userData: directory('schema-guard-profile'), nodePath: process.execPath });
    await controller.choose(root);
    const snapshot = guard => controller.helper('update-data.cjs', ['snapshot', JSON.stringify({ id: crypto.randomUUID(), ...controller.worldOptions(), ...guard })]);
    query(root, process.execPath, "INSERT INTO schema_migrations(version, appliedAt) VALUES (83, 1) RETURNING version");
    query(root, process.execPath, "INSERT INTO named_migrations(name, appliedAt) VALUES ('drop-unused-bot-life-indexes', 1) RETURNING name");
    assert.equal((await snapshot({ maximumSchemaVersion: 83, knownMigrationNames: ['drop-unused-bot-life-indexes', 'later-step'] })).files.length, 2);
    await assert.rejects(snapshot({ maximumSchemaVersion: 83, knownMigrationNames: ['later-step'] }), /migration drop-unused-bot-life-indexes requires a newer server/);
    await assert.rejects(snapshot({ maximumSchemaVersion: 83 }), /migration drop-unused-bot-life-indexes requires a newer server/,
        'a release without the list predates named migrations');
    assert.equal((await snapshot({})).files.length, 2, 'a schema 1 manifest names no schema and is not checked');
    query(root, process.execPath, "INSERT INTO schema_migrations(version, appliedAt) VALUES (84, 1) RETURNING version");
    await assert.rejects(snapshot({ maximumSchemaVersion: 83, knownMigrationNames: ['drop-unused-bot-life-indexes'] }), /schema 84 requires a newer server/);
});

test('the server package reads numbered and named migrations from the database source', () => {
    const source = `migrations.push([1, () => a()]);\n    migrations.push([7, () => b()]);
    const namedMigrations = [
        // ['commented-out', () => no()],
        ['first-step', () => connection.exec('x')],
        ['second.step_2', () => {
            ['not', 'a', 'migration'].forEach(run);
        }]
    ];
    const later = [['outside-the-list', () => {}]];`;
    assert.deepEqual(databaseSchema(source), { databaseSchemaVersion: 7, databaseMigrationNames: ['first-step', 'second.step_2'] });
    assert.throws(() => databaseSchema('migrations.push([1, () => a()]);'), /Cannot determine/);
    const real = databaseSchema(fs.readFileSync(path.resolve(__dirname, '../../src/Database.js'), 'utf8'));
    assert.equal(real.databaseSchemaVersion, 83, 'numbered migrations end at 83');
    assert.ok(real.databaseMigrationNames.includes('drop-unused-bot-life-indexes'));
    assert.ok(real.databaseMigrationNames.includes('c4-grand-boss-respawn-windows'));
    const manifest = { schemaVersion: 2, component: 'server', tag: 'server-v0.2.0', version: '0.2.0', minimumLauncherVersion: '0.2.0',
        databaseSchemaVersion: 83, startupProtocolVersion: 2, runtime: { version: process.versions.node },
        archive: { name: 'L2Solo-Server-v0.2.0.zip', bytes: 1, sha256: 'a'.repeat(64) }, files: requiredServerFiles.map(file => ({ path: file, bytes: 1, sha256: 'a'.repeat(64) })) };
    assert.equal(validateManifest({ ...manifest, databaseMigrationNames: real.databaseMigrationNames }, manifest.tag).databaseMigrationNames, real.databaseMigrationNames);
    for (const databaseMigrationNames of [['same', 'same'], [''], ['../escape'], [7], 'first-step']) {
        assert.throws(() => validateManifest({ ...manifest, databaseMigrationNames }, manifest.tag), /Invalid server runtime or compatibility/);
    }
});

test('server packaging stages cross-platform native addons under src/native and rejects invalid artifacts', async () => {
    const makeElf = (machine) => {
        const buf = Buffer.alloc(24);
        buf.set([0x7f, 0x45, 0x4c, 0x46, 2, 1, 1, 0], 0);
        buf.writeUInt16LE(machine, 18);
        return buf;
    };
    const makePe = (machine, peOffset = 64) => {
        const buf = Buffer.alloc(peOffset + 8);
        buf[0] = 0x4d; buf[1] = 0x5a;
        buf.writeUInt32LE(peOffset, 0x3c);
        buf.set([0x50, 0x45, 0x00, 0x00], peOffset);
        buf.writeUInt16LE(machine, peOffset + 4);
        return buf;
    };
    const makeMachO = (cpuType) => {
        const buf = Buffer.alloc(16);
        buf.writeUInt32BE(0xcffaedfe, 0);
        buf.writeUInt32LE(cpuType, 4);
        return buf;
    };

    const sampleHeaders = {
        'linux-x64': makeElf(0x003e),
        'win32-x64': makePe(0x8664, 128),
        'darwin-x64': makeMachO(0x01000007),
        'darwin-arm64': makeMachO(0x0100000c)
    };
    for (const target of platforms) {
        assert.equal(managedPath(`src/native/l2_napi.${target}.node`), `src/native/l2_napi.${target}.node`);
        assert.equal(validateNativeHeader(target, sampleHeaders[target]), true);
    }
    assert.throws(() => managedPath('crates/l2-napi/l2_napi.linux-x64.node'), /cannot replace user data/);
    // Negative controls: OS swaps, architecture swaps, and truncated buffers.
    assert.equal(validateNativeHeader('win32-x64', sampleHeaders['linux-x64']), false);
    assert.equal(validateNativeHeader('linux-x64', sampleHeaders['darwin-arm64']), false);
    assert.equal(validateNativeHeader('darwin-x64', sampleHeaders['darwin-arm64']), false);
    assert.equal(validateNativeHeader('darwin-arm64', sampleHeaders['darwin-x64']), false);
    assert.equal(validateNativeHeader('linux-x64', makeElf(0x00b7)), false);
    assert.equal(validateNativeHeader('win32-x64', makePe(0x014c)), false);
    assert.equal(validateNativeHeader('darwin-arm64', Buffer.from([0x00, 0x01])), false);

    // Optional mode with no native directory stages nothing; requireAll rejects it.
    assert.deepEqual(await collectNativeBinaries(directory('stage-empty')), []);
    await assert.rejects(collectNativeBinaries(directory('stage-missing-dir'), { requireAll: true }), /L2SOLO_NATIVE_DIR is required/);

    // Positive control: all 4 targets + ignored .stamp/.DS_Store stage cleanly into src/native/.
    const nativeDir = directory('native-all');
    for (const target of platforms) put(nativeDir, `l2_napi.${target}.node`, sampleHeaders[target]);
    put(nativeDir, 'l2_napi.linux-x64.stamp', 'a'.repeat(64));
    put(nativeDir, '.DS_Store', 'ignored');
    const stageAll = directory('stage-all');
    const staged = await collectNativeBinaries(stageAll, { nativeDir, requireAll: true });
    assert.deepEqual(staged, platforms.map(target => `src/native/l2_napi.${target}.node`).sort());
    for (const rel of staged) {
        assert.equal(fs.existsSync(path.join(stageAll, rel)), true);
        if (process.platform !== 'win32') {
            assert.equal(fs.statSync(path.join(stageAll, rel)).mode & 0o111, 0o111);
        }
    }

    // Negative control: missing target rejected under requireAll.
    const partialDir = directory('native-partial');
    put(partialDir, 'l2_napi.linux-x64.node', sampleHeaders['linux-x64']);
    await assert.rejects(collectNativeBinaries(directory('stage-partial'), { nativeDir: partialDir, requireAll: true }), /Missing required native binaries/);

    // Negative control: mismatched OS binary header rejected.
    const wrongOsDir = directory('native-wrong-os');
    put(wrongOsDir, 'l2_napi.win32-x64.node', sampleHeaders['linux-x64']);
    await assert.rejects(collectNativeBinaries(directory('stage-wrong-os'), { nativeDir: wrongOsDir }), /header does not match win32-x64/);

    // Negative control: swapped macOS architecture (darwin-arm64 in darwin-x64 filename) rejected.
    const swappedMacDir = directory('native-swapped-mac');
    put(swappedMacDir, 'l2_napi.darwin-x64.node', sampleHeaders['darwin-arm64']);
    await assert.rejects(collectNativeBinaries(directory('stage-swapped-mac'), { nativeDir: swappedMacDir }), /header does not match darwin-x64/);

    // Negative control: unexpected filename rejected.
    const unexpectedDir = directory('native-unexpected');
    put(unexpectedDir, 'l2_napi.windows-x64.node', sampleHeaders['win32-x64']);
    await assert.rejects(collectNativeBinaries(directory('stage-unexpected'), { nativeDir: unexpectedDir }), /Unexpected native release artifact/);

    // Negative control: empty binary rejected.
    const emptyBinDir = directory('native-empty-bin');
    put(emptyBinDir, 'l2_napi.linux-x64.node', Buffer.alloc(0));
    await assert.rejects(collectNativeBinaries(directory('stage-empty-bin'), { nativeDir: emptyBinDir }), /empty or invalid/);

    // Negative control: symbolic link rejected (Unix).
    if (process.platform !== 'win32') {
        const symlinkDir = directory('native-symlink');
        const realBin = path.join(directory('native-outside'), 'real.node');
        fs.writeFileSync(realBin, sampleHeaders['linux-x64']);
        fs.symlinkSync(realBin, path.join(symlinkDir, 'l2_napi.linux-x64.node'));
        await assert.rejects(collectNativeBinaries(directory('stage-symlink'), { nativeDir: symlinkDir }), /symbolic link/);
    }

    // End-to-end archive extraction, installation (+x mode), and upgrade replacement of src/native/*.node.
    async function buildNativeRelease(version, nativeBytes) {
        const relStage = directory(`native-release-stage-${version}`);
        const baseFiles = {};
        for (const file of requiredServerFiles) baseFiles[file] = file === 'package.json' ? JSON.stringify({ name: 'nodel2', version }) : '// ok';
        const manifestFiles = [];
        for (const [rel, body] of Object.entries(baseFiles)) {
            put(relStage, rel, body);
            manifestFiles.push({ path: rel, bytes: Buffer.byteLength(body), sha256: await sha256(path.join(relStage, rel)) });
        }
        const nativeRel = 'src/native/l2_napi.linux-x64.node';
        put(relStage, nativeRel, nativeBytes);
        manifestFiles.push({ path: nativeRel, bytes: nativeBytes.length, sha256: await sha256(path.join(relStage, nativeRel)) });
        const archivePath = path.join(directory(`native-zip-${version}`), `L2Solo-Server-v${version}.zip`);
        await new Promise((resolve, reject) => {
            const zip = archiver('zip');
            const stream = fs.createWriteStream(archivePath);
            stream.on('close', resolve); zip.on('error', reject); zip.pipe(stream);
            for (const file of manifestFiles) zip.file(path.join(relStage, file.path), { name: file.path, mode: file.path.endsWith('.node') ? 0o755 : 0o644 });
            zip.finalize().catch(reject);
        });
        const tag = `server-v${version}`;
        const manifest = validateManifest({
            schemaVersion: 2, component: 'server', tag, version,
            minimumLauncherVersion: '0.2.0', databaseSchemaVersion: 83, startupProtocolVersion: 2,
            runtime: { version: process.versions.node },
            archive: { name: `L2Solo-Server-v${version}.zip`, bytes: fs.statSync(archivePath).size, sha256: await sha256(archivePath) },
            files: manifestFiles
        }, tag);
        return { archivePath, manifest, nativeRel };
    }

    const v1Bytes = Buffer.concat([sampleHeaders['linux-x64'], Buffer.from('v1-payload')]);
    const v2Bytes = Buffer.concat([sampleHeaders['linux-x64'], Buffer.from('v2-payload-updated')]);
    const rel1 = await buildNativeRelease('0.2.0', v1Bytes);
    const rel2 = await buildNativeRelease('0.3.0', v2Bytes);

    const unpacked1 = directory('native-unpacked-1');
    await extractRelease(rel1.archivePath, unpacked1, rel1.manifest);
    const installRoot = directory('native-installed');
    await applyRelease(installRoot, unpacked1, rel1.manifest);
    const installedNative = path.join(installRoot, rel1.nativeRel);
    assert.deepEqual(fs.readFileSync(installedNative), v1Bytes);
    if (process.platform !== 'win32') {
        assert.notEqual(fs.statSync(installedNative).mode & 0o111, 0, 'installed .node binary must preserve +x permission');
    }

    // Upgrade replacement updates the .node binary and backs up the prior version cleanly.
    const unpacked2 = directory('native-unpacked-2');
    await extractRelease(rel2.archivePath, unpacked2, rel2.manifest);
    const upgraded = await applyRelease(installRoot, unpacked2, rel2.manifest);
    assert.deepEqual(fs.readFileSync(installedNative), v2Bytes);
    assert.deepEqual(fs.readFileSync(path.join(upgraded.backup, rel1.nativeRel)), v1Bytes);
    if (process.platform !== 'win32') {
        assert.notEqual(fs.statSync(installedNative).mode & 0o111, 0, 'upgraded .node binary must preserve +x permission');
    }
});

test('successful trial requires both bound ports and initialized world before admitting players', async () => {
    const script = `${migration}\nprocess.on('message',m=>{if(m.type==='launcher:update-commit'){require('fs').writeFileSync('tmp/players-admitted','yes')} if(m.type==='shutdown')process.exit(0)});
        process.on('disconnect',()=>process.exit(0));
        process.send({type:'launcher:initialized'}); process.send({type:'launcher:listening',service:'GameServer'});
        setTimeout(()=>{if(require('fs').existsSync('tmp/players-admitted'))process.exit(9);process.send({type:'launcher:listening',service:'AuthServer'})},75);`;
    const { root, controller } = await upgrade(script);
    await controller.start();
    try { await waitFor(() => controller.state.phase === 'running' && fs.existsSync(path.join(root, 'tmp/players-admitted'))); }
    finally { await controller.stop(); }
    assert.equal(fs.existsSync(journalPath(root)), false);
    assert.equal((await readJson(markerPath(root))).tag, 'server-v0.2.0');
    assert.equal(query(root, process.execPath, "SELECT name FROM sqlite_master WHERE name='failed_migration'").length, 1);
    const restarted = new Controller({ userData: directory('restart-profile'), nodePath: process.execPath });
    await restarted.choose(root);
    assert.ok(query(root, process.execPath, 'SELECT summary FROM bot_life_events', true).every(row => row.summary === 'during-update'));
});

test('startup timeout and process interruption offer world recovery', async () => {
    const { root, controller } = await upgrade(`${migration}\nprocess.on('message',m=>{if(m.type==='shutdown')process.exit(0)});`, 150, async () => true);
    await controller.start(); await waitFor(() => !controller.child && !controller.busy); await controller.releasePromise;
    assert.equal((await readJson(markerPath(root))).tag, 'v0.1.0');
    assert.deepEqual(query(root, process.execPath, "SELECT name FROM sqlite_master WHERE name='failed_migration'"), []);
    const second = await upgrade(oldScript);
    const journal = await readJson(journalPath(second.root));
    await writeJson(journalPath(second.root), { ...journal, phase: 'migrating' });
    query(second.root, process.execPath, "UPDATE bot_life_events SET summary='interrupted' RETURNING summary", true);
    const restarted = new Controller({ userData: directory('recovery-profile'), nodePath: process.execPath, confirmDatabaseRestore: async () => true });
    await restarted.choose(second.root);
    assert.equal((await readJson(markerPath(second.root))).tag, 'v0.1.0');
    assert.ok(query(second.root, process.execPath, 'SELECT summary FROM bot_life_events', true).every(row => row.summary === 'original'));
});

test('release updates replace local code in Git working copies after an explicit install', async () => {
    const initial = await serverFixture(oldScript);
    const nextScript = `${oldScript}\n// new release`;
    const next = await serverFixture(nextScript, 'server-v0.2.0');
    for (const gitType of ['directory', 'file']) {
        const root = directory(`git-${gitType}`);
        await applyRelease(root, initial.stage, initial.manifest);
        if (gitType === 'directory') fs.unlinkSync(markerPath(root));
        const gitFile = gitType === 'directory' ? '.git/HEAD' : '.git';
        const gitContents = gitType === 'directory' ? 'ref: refs/heads/local-branch\n' : 'gitdir: elsewhere\n';
        put(root, gitFile, gitContents);
        const localScript = `${oldScript}\n// local edits`;
        put(root, 'scripts/run-server.js', localScript);
        const controller = new Controller({ userData: directory('git-profile'), nodePath: process.execPath, fetcher: next.fetcher });
        await controller.choose(root);
        await controller.checkUpdates();
        assert.equal(controller.state.latest.updateAvailable, true);
        assert.equal(fs.readFileSync(path.join(root, 'scripts/run-server.js'), 'utf8'), localScript);
        await controller.downloadServerUpdate(); await controller.preparePromise;
        assert.equal(controller.state.serverDownload.status, 'ready');
        assert.equal(fs.readFileSync(path.join(root, 'scripts/run-server.js'), 'utf8'), localScript);
        await controller.install();
        assert.equal(controller.state.version, next.manifest.tag);
        assert.equal((await readJson(markerPath(root))).tag, next.manifest.tag);
        assert.equal(fs.readFileSync(path.join(root, 'scripts/run-server.js'), 'utf8'), nextScript);
        assert.equal(fs.readFileSync(path.join(root, gitFile), 'utf8'), gitContents);
    }
});

test('server archive downloads while the old world runs and is reused when applying offline', async () => {
    const root = directory('background-world');
    const initial = await serverFixture(oldScript);
    await applyRelease(root, initial.stage, initial.manifest);
    put(root, 'config/local.ini', ''); prepareWorld(root, process.execPath);
    const next = await serverFixture(`${migration}\nprocess.exit(1);`, 'server-v0.2.0', 2);
    let archives = 0;
    const fetcher = async (url, options) => { if (url.endsWith('.zip')) archives++; return next.fetcher(url, options); };
    const controller = new Controller({ userData: directory('background-profile'), nodePath: process.execPath, fetcher, confirmDatabaseRestore: async () => true });
    await controller.choose(root); await controller.start();
    try {
        await waitFor(() => controller.state.phase === 'running');
        await controller.downloadServerUpdate(); await controller.preparePromise;
        assert.equal(controller.state.serverDownload.status, 'ready');
        assert.equal(controller.state.phase, 'running'); assert.ok(controller.child);
        assert.equal(archives, 1);
    } finally { await controller.stop(); }
    await controller.install();
    assert.equal(archives, 1);
    assert.equal(controller.state.updatePending, true);
    await controller.start(); await waitFor(() => !controller.child && !controller.busy); await controller.releasePromise;
    assert.equal((await readJson(markerPath(root))).tag, 'v0.1.0');
});

test('a preview server upgrades the previous preview world while stable installations remain separate', async () => {
    const root = directory('preview-world');
    const initial = await serverFixture(oldScript, 'server-v0.1.0-preview.9', 2, { minimumLauncherVersion: '0.2.0-preview.9' });
    await applyRelease(root, initial.stage, initial.manifest);
    put(root, 'config/local.ini', ''); prepareWorld(root, process.execPath);
    const owner = path.join(root, '.l2solo/folder.json');
    const stable = new Controller({ userData: directory('stable-profile'), nodePath: process.execPath });
    await assert.rejects(stable.choose(root), /belongs to the preview channel/);
    assert.equal(fs.existsSync(owner), false);
    const ready = `${migration}\nconsole.log('GameServer :: successful init');
        process.on('message',m=>{if(m.type==='shutdown')process.exit(0)});process.on('disconnect',()=>process.exit(0));
        for(const service of ['AuthServer','GameServer'])process.send({type:'launcher:listening',service});process.send({type:'launcher:initialized'});`;
    const next = await serverFixture(ready, 'server-v0.1.0-preview.10', 2, { minimumLauncherVersion: '0.2.0-preview.10' });
    const controller = new Controller({ userData: directory('preview-profile'), nodePath: process.execPath, channel: 'preview',
        launcherVersion: '0.2.0-preview.10', fetcher: next.fetcher });
    await controller.choose(root); await controller.install();
    assert.equal(controller.state.releaseChannel, 'preview');
    assert.equal((await readJson(owner)).channel, 'preview');
    assert.equal(controller.state.updatePending, true);
    await controller.start();
    try { await waitFor(() => controller.state.phase === 'running'); }
    finally { await controller.stop(); }
    assert.equal((await readJson(markerPath(root))).tag, 'server-v0.1.0-preview.10');
    assert.equal(fs.existsSync(journalPath(root)), false);
    assert.equal(query(root, process.execPath, "SELECT name FROM sqlite_master WHERE name='failed_migration'").length, 1);
    const reserved = directory('stable-reserved');
    await stable.choose(reserved);
    await assert.rejects(controller.choose(reserved), /belongs to the stable channel/);
    assert.equal((await readJson(path.join(reserved, '.l2solo/folder.json'))).channel, 'stable');
});

function prepareStartupFixture(root) {
    for (const name of ['src/NodeL2.js', 'src/RealClock.js', 'src/Server.js', 'src/Packet/Frame.js', 'src/Global.js', 'scripts/database-access.js']) {
        const target = path.join(root, name);
        fs.mkdirSync(path.dirname(target), { recursive: true });
        fs.copyFileSync(path.resolve(__dirname, '../..', name), target);
    }
}

test('real server TCP listeners reject players until the launcher commits the initialized world', async () => {
    const root = directory('startup-protocol');
    prepareStartupFixture(root);
    const env = { ...process.env, L2NODE_UPDATE_TRIAL: '1', L2NODE_LAUNCHER_STATUS: '0', L2SOLO_FIXTURE_SOURCE_ROOT: fs.realpathSync(root) };
    const databases = ['world.sqlite', 'world.history.sqlite'].map(name => ({
        path: path.join(fs.realpathSync(root), name), canonicalPath: canonicalPath(path.join(root, name)), existed: false
    }));
    env.L2NODE_UPDATE_DATABASES = JSON.stringify(databases);
    await writeJson(journalPath(root), { id: crypto.randomUUID(), startupProtocolVersion: 2, phase: 'starting',
        databaseBackup: { files: databases }, operations: [] });
    delete env.NODE_OPTIONS; delete env.ELECTRON_RUN_AS_NODE;
    const child = fork(path.join(__dirname, 'startup-fixture.cjs'), [], { cwd: root, env, silent: true });
    const messages = []; let stderr = '', exited = false;
    child.on('message', message => messages.push(message)); child.on('exit', () => { exited = true; });
    child.stderr.on('data', data => { stderr += data; });
    const read = port => new Promise((resolve, reject) => {
        let text = '';
        const socket = net.connect(port, '127.0.0.1');
        socket.setTimeout(3000, () => { socket.destroy(); reject(new Error('Session probe timed out.')); });
        socket.on('data', data => { text += data; }); socket.on('end', () => resolve(text));
        socket.on('error', error => error.code === 'ECONNRESET' ? resolve(text) : reject(error));
    });
    try {
        await waitFor(() => exited || messages.filter(message => message.type === 'launcher:listening').length === 2 && messages.some(message => message.type === 'launcher:initialized'));
        assert.equal(exited, false, stderr);
        assert.equal((await readJson(journalPath(root))).phase, 'migrating');
        const ports = messages.filter(message => message.type === 'launcher:listening').map(message => message.port);
        assert.deepEqual(await Promise.all(ports.map(read)), ['', '']);
        assert.equal(messages.some(message => message.type === 'fixture:observer'), false);
        child.send({ type: 'launcher:update-commit' });
        await waitFor(() => messages.some(message => message.type === 'fixture:observer'));
        assert.deepEqual(await Promise.all(ports.map(read)), ['player-admitted', 'player-admitted']);
    } finally {
        if (!exited) child.send({ type: 'shutdown' });
        await waitFor(() => exited);
    }
});

test('real server starts the configured database pair even when the update snapshot describes other files', async () => {
    const root = directory('startup-path-mismatch');
    prepareStartupFixture(root);
    const env = { ...process.env, L2NODE_UPDATE_TRIAL: '1', L2NODE_LAUNCHER_STATUS: '0', L2SOLO_FIXTURE_SOURCE_ROOT: fs.realpathSync(root),
        L2NODE_UPDATE_DATABASES: JSON.stringify(['snapshot-world.sqlite', 'snapshot-world.history.sqlite'].map(name => ({
            path: path.join(root, name), canonicalPath: canonicalPath(path.join(root, name)), existed: false
        }))) };
    delete env.NODE_OPTIONS; delete env.ELECTRON_RUN_AS_NODE;
    await writeJson(journalPath(root), { id: crypto.randomUUID(), startupProtocolVersion: 2, phase: 'starting',
        databaseBackup: { files: JSON.parse(env.L2NODE_UPDATE_DATABASES) }, operations: [] });
    const child = fork(path.join(__dirname, 'startup-fixture.cjs'), [], { cwd: root, env, silent: true });
    const messages = []; let stderr = '', exited = false;
    child.on('message', message => messages.push(message)); child.on('exit', () => { exited = true; });
    child.stderr.on('data', data => { stderr += data; });
    try {
        await waitFor(() => exited || messages.some(message => message.type === 'launcher:initialized'));
        assert.equal(exited, false, stderr);
        assert.equal(messages.some(message => message.type === 'launcher:initialized'), true);
        assert.equal(fs.existsSync(path.join(root, 'world.sqlite.access.sqlite')), true);
        const journal = await readJson(journalPath(root));
        assert.equal(journal.phase, 'migrating');
        assert.deepEqual(journal.startupDatabasePaths.map(file => file.path),
            [path.join(fs.realpathSync(root), 'world.sqlite'), path.join(fs.realpathSync(root), 'world.history.sqlite')]);
    } finally {
        if (!exited) child.send({ type: 'shutdown' });
        await waitFor(() => exited);
    }
});
