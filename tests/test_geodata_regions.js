require('../src/Global');
const assert = require('assert');
const GeodataEngine = invoke('GameServer/Geodata/GeodataEngine');

const cases = [
    ['Talking Island', -84108, 244604, '17_25'],
    ['Gludin', -80752, 149776, '17_22'],
    ['Gludio', -12736, 122816, '19_21'],
    ['Dion', 15631, 142885, '20_22'],
    ['Oren', 82960, 53177, '22_19'],
    ['Giran', 113845, 144186, '23_22'],
    ['Aden', 147450, 26741, '24_18'],
    ['Dwarven Village', 116226, -178529, '23_12'],
    ['Antharas', 185708, 114298, '25_21']
];

for (const [name, x, y, expected] of cases) {
    assert.strictEqual(GeodataEngine.getRegionKey(x, y), expected, name);
}

(async () => {
    const fs = require('fs'), os = require('os'), path = require('path');
    const { Worker } = require('worker_threads');
    const root = fs.mkdtempSync(path.join(os.tmpdir(), 'l2solo-geodata-directory-'));
    const selected = path.join(root, 'selected'), decoy = path.join(root, 'decoy');
    const originalDirectory = process.env.L2NODE_GEODATA_DIR;
    let worker;
    try {
        for (const [directory, height] of [[selected, 120], [decoy, 512]]) {
            fs.mkdirSync(directory);
            const region = Buffer.alloc(256 * 256 * 3);
            for (let offset = 0; offset < region.length; offset += 3) region.writeInt16LE(height, offset + 1);
            fs.writeFileSync(path.join(directory, '17_25.l2j'), region);
        }
        process.env.L2NODE_GEODATA_DIR = selected;
        const descriptor = GeodataEngine.sharedDescriptor();
        assert.strictEqual(descriptor.directory, selected);
        process.env.L2NODE_GEODATA_DIR = decoy;
        assert.strictEqual(GeodataEngine.getGeodataDir(), selected,
            'an existing catalog must retain its selected directory until restart');
        assert.strictEqual(GeodataEngine.getHeight(-84108, 244604, 0), 120);
        worker = new Worker(`
            const { parentPort, workerData } = require('worker_threads');
            require(workerData.globalPath);
            const geo = invoke('GameServer/Geodata/GeodataEngine');
            geo.attachShared(workerData.descriptor);
            parentPort.postMessage({ directory: geo.getGeodataDir(),
                height: geo.getHeight(-84108, 244604, 0), regions: geo.sharedDescriptor().regions.length });
        `, { eval: true, workerData: { descriptor, globalPath: path.resolve(__dirname, '../src/Global.js') },
            env: { ...process.env, L2NODE_GEODATA_DIR: decoy } });
        const answer = await new Promise((resolve, reject) => { worker.once('message', resolve); worker.once('error', reject); });
        assert.deepStrictEqual(answer, { directory: selected, height: 120, regions: 1 },
            'workers must use the main thread catalog even when their environment points elsewhere');

        // Exercise native findNearbyFieldPosts: NeedRegion auto-load, step=56 & step=16,
        // overflow drain (>1024), maxVisited=0/invalid/points=[], virtual obstacles, and siege barriers.
        const SiegeRules = invoke('GameServer/Siege/Rules');
        const SiegeBarriers = invoke('GameServer/Siege/Barriers');
        const VirtualObstacles = invoke('GameServer/Geodata/VirtualObstacles/index');
        const center = { locX: -84108, locY: 244604, locZ: 120 };
        const field = { bounds: [center.locX - 2000, center.locY - 2000, -100, center.locX + 2000, center.locY + 2000, 400] };

        const posts56 = GeodataEngine.findNearbyFieldPosts(center, field, 56, 224, 512);
        assert.ok(posts56.length > 0, 'positive control: flat region yields nearby field posts');
        assert.ok(posts56.every((p) => p.locZ === 120 && Math.hypot(p.locX - center.locX, p.locY - center.locY) <= 224));

        const posts16 = GeodataEngine.findNearbyFieldPosts(center, field, 16, 128, 512);
        assert.ok(posts16.length > 0, 'step=16 yields modulo-48 posts on flat region');
        assert.ok(posts16.every((p) => ((p.locX - center.locX) % 48) === 0 && ((p.locY - center.locY) % 48) === 0),
            'step=16 must filter yielded posts to 48-unit offsets from center');

        const overflowPosts = GeodataEngine.findNearbyFieldPosts(center, field, 48, 1100, 16384);
        assert.ok(overflowPosts.length > 1024, 'large radius must exercise pending_path overflow drain (>1024 posts)');

        // Negative controls: maxVisited=0/negative/NaN, invalid step/radius, empty polygon points: [].
        assert.deepStrictEqual(GeodataEngine.findNearbyFieldPosts(center, field, 56, 224, 0), []);
        assert.deepStrictEqual(GeodataEngine.findNearbyFieldPosts(center, field, 56, 224, -5), []);
        assert.deepStrictEqual(GeodataEngine.findNearbyFieldPosts(center, field, 56, 224, Number.NaN), []);
        assert.deepStrictEqual(GeodataEngine.findNearbyFieldPosts(center, field, 0, 224, 512), []);
        assert.deepStrictEqual(GeodataEngine.findNearbyFieldPosts(center, field, 56, -1, 512), []);
        assert.deepStrictEqual(GeodataEngine.findNearbyFieldPosts(center, { bounds: field.bounds, points: [] }, 56, 224, 512), []);

        // Virtual obstacle must block posts overlapping the obstacle circle.
        const savedObstacles = VirtualObstacles.obstaclesByRegion;
        try {
            VirtualObstacles.obstaclesByRegion = {
                ...savedObstacles,
                '17_25': [{ region: '17_25', buildings: [{ type: 'circle', x: center.locX + 56, y: center.locY, r: 40 }] }]
            };
            const blockedPosts = GeodataEngine.findNearbyFieldPosts(center, field, 56, 224, 512);
            assert.strictEqual(blockedPosts.some((p) => p.locX === center.locX + 56 && p.locY === center.locY), false,
                'virtual obstacle must exclude blocked post');
            assert.ok(posts56.some((p) => p.locX === center.locX + 56 && p.locY === center.locY),
                'positive control: post was present without virtual obstacle');
        } finally {
            VirtualObstacles.obstaclesByRegion = savedObstacles;
        }

        // Closed siege barrier must block findNearbyFieldPosts flood across the gate leaf.
        const gludio = SiegeRules.CASTLES[0];
        const gate = gludio.doors[0];
        const gateZ = Math.trunc(gate.position.locZ);
        const [bMinX, bMinY, , bMaxX, bMaxY] = gate.bounds;
        const horizontalLeaf = (bMaxX - bMinX) >= (bMaxY - bMinY);
        const gateField = {
            bounds: horizontalLeaf
                ? [bMinX + 8, gate.position.locY - 300, gateZ - 200, bMaxX - 8, gate.position.locY + 300, gateZ + 200]
                : [gate.position.locX - 300, bMinY + 8, gateZ - 200, gate.position.locX + 300, bMaxY - 8, gateZ + 200]
        };
        const gateCenter = horizontalLeaf
            ? { locX: gate.position.locX, locY: gate.position.locY - 112, locZ: gateZ }
            : { locX: gate.position.locX - 112, locY: gate.position.locY, locZ: gateZ };
        const crossed = (p) => (horizontalLeaf ? p.locY > gate.position.locY : p.locX > gate.position.locX);
        const openGatePosts = GeodataEngine.findNearbyFieldPosts(gateCenter, gateField, 56, 280, 512);
        assert.ok(openGatePosts.some(crossed), 'positive control: open siege gate allows flood across gate plane');
        SiegeBarriers.setClosed(gludio.id, new Set([gate.id]));
        try {
            const closedGatePosts = GeodataEngine.findNearbyFieldPosts(gateCenter, gateField, 56, 280, 512);
            assert.strictEqual(closedGatePosts.some(crossed), false,
                'closing a siege door must block all field posts on the far side of the gate');
            assert.ok(closedGatePosts.length < openGatePosts.length,
                'closing a siege door must reduce reachable field posts across the barrier');
        } finally {
            SiegeBarriers.setClosed(gludio.id, new Set());
        }

        console.log('Geodata region mapping, external directory and shared worker checks passed');
    } finally {
        await worker?.terminate();
        if (originalDirectory === undefined) delete process.env.L2NODE_GEODATA_DIR;
        else process.env.L2NODE_GEODATA_DIR = originalDirectory;
        fs.rmSync(root, { recursive: true, force: true });
    }
})().catch(error => { console.error(error); process.exitCode = 1; });
