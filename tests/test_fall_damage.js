const assert = require('assert');

require('../src/Global');

const EffectStore = invoke('GameServer/Effects/EffectStore');
const SkillModel = invoke('GameServer/Model/Skill');
const GeodataEngine = invoke('GameServer/Geodata/GeodataEngine');
const validatePosition = invoke('GameServer/Network/Request/ValidatePosition');

function actor() {
    return {
        hp: 1000,
        maxHp: 1000,
        x: 100,
        y: 200,
        z: 1000,
        fetchHp() { return this.hp; },
        fetchMaxHp() { return this.maxHp; },
        fetchLocX() { return this.x; },
        fetchLocY() { return this.y; },
        fetchLocZ() { return this.z; },
        isDead: () => false,
        setHp(value) { this.hp = value; },
        statusUpdateVitals() {}
    };
}

const originalHasGeo = GeodataEngine.hasGeo;
GeodataEngine.hasGeo = () => true;
try {
    const unprotected = actor();
    assert.strictEqual(validatePosition.isFalling(unprotected, { locZ: 500 }, 1000), false, 'The first fall report should still accept the landing position');
    assert.strictEqual(unprotected.fetchHp(), 500, 'Fall damage must use C4 height × maxHP / 1000');
    assert.strictEqual(validatePosition.isFalling(unprotected, { locZ: 400 }, 1001), true, 'Falling validation delay must suppress repeated fall damage');
    assert.strictEqual(unprotected.fetchHp(), 500, 'Suppressed fall reports must not deal additional damage');

    const ironBody = actor();
    ironBody.skillset = { fetchSkills: () => [new SkillModel({ selfId: 295, name: 'Iron Body', level: 1, passive: true })] };
    validatePosition.isFalling(ironBody, { locZ: 500 }, 1000);
    assert.strictEqual(ironBody.fetchHp(), 700, 'Iron Body must reduce fall damage by its sourced 40%');

    const danceProtected = actor();
    EffectStore.apply(danceProtected, { key: 'dance_of_protection', id: 311, type: 'buff', stats: { fallMul: 0.7 }, durationMs: 60000 });
    validatePosition.isFalling(danceProtected, { locZ: 500 }, 1000);
    assert.strictEqual(danceProtected.fetchHp(), 650, 'Dance of Protection must reduce fall damage by its sourced 30%');

    // Fall-through: inside the window a report far under the geodata floor is answered with ValidateLocation.
    const originalGetHeight = GeodataEngine.getHeight;
    try {
        const sent = [];
        const e = actor();
        e.fetchId = () => 77;
        e.updatePosition = () => {};
        e.session = { dataSendToMe: (b) => sent.push(b) };
        const session = { actor: e, dataSendToMe: (b) => sent.push(b) };
        const report = (z) => {
            const packet = Buffer.alloc(21);
            [e.x, e.y, z, 0, 0].forEach((v, i) => packet.writeInt32LE(v, 1 + i * 4));
            return validatePosition(session, packet);
        };
        GeodataEngine.getHeight = () => 400;
        session.pendingActorTeleport = { actor: e, sequence: 1 };
        e.updatePosition = () => assert.fail('A report must not move the actor during teleport');
        assert.strictEqual(report(500), false);
        assert.strictEqual(e.hp, 1000);
        assert.strictEqual(e.fallingUntil, undefined);
        assert.strictEqual(sent.length, 0);
        delete session.pendingActorTeleport;
        e.updatePosition = () => {};
        report(500);
        const fall = sent.filter((b) => b[0] === 0x64);
        assert.strictEqual(fall.length, 1, 'Fall damage must send one system message');
        assert.strictEqual(fall[0].readInt32LE(1), 296, 'Fall damage message must be 296');
        assert.strictEqual(fall[0].readInt32LE(9), 1, 'Fall damage argument must be a number');
        assert.strictEqual(fall[0].readInt32LE(13), 500, 'Fall damage message must carry the damage');
        const low = actor();
        low.hp = 100.5;
        const lowSent = [];
        low.session = { dataSendToMe: (b) => lowSent.push(b) };
        validatePosition.isFalling(low, { locZ: 500 }, 1000);
        assert.strictEqual(lowSent.length, 1, 'Fall damage over the HP must still send the message');
        assert.strictEqual(lowSent[0].readInt32LE(9), 1, 'Argument must be a number, not text');
        assert.strictEqual(lowSent[0].readInt32LE(13), 500, 'Message number must equal the computed damage');
        sent.length = 0;
        e.z = 500;
        e.fallingUntil = Date.now() + 10000;
        assert.strictEqual(report(380), false);
        assert.strictEqual(sent.length, 0, 'A report 20 under the floor must get no correction');
        assert.strictEqual(report(-1000), false);
        const corr = sent.filter((b) => b[0] === 0x61);
        assert.strictEqual(corr.length, 1, 'A report more than 100 under the floor must get one ValidateLocation');
        assert.strictEqual(corr[0].readInt32LE(13), 400, 'ValidateLocation must carry the geodata floor z');
    } finally {
        GeodataEngine.getHeight = originalGetHeight;
    }
} finally {
    GeodataEngine.hasGeo = originalHasGeo;
}

verifyUndergroundFallThroughRecovery();

function verifyUndergroundFallThroughRecovery() {
    const State = invoke('GameServer/Model/State');

    function makeValidatePacket(x, y, z, head = 0, vehicleId = 0) {
        const buf = Buffer.alloc(21);
        buf[0] = 0x48;
        buf.writeInt32LE(x, 1);
        buf.writeInt32LE(y, 5);
        buf.writeInt32LE(z, 9);
        buf.writeInt32LE(head, 13);
        buf.writeInt32LE(vehicleId, 17);
        return buf;
    }

    const saved = { hasGeo: GeodataEngine.hasGeo, getHeight: GeodataEngine.getHeight };
    try {
        let floorZ = -2700;
        GeodataEngine.hasGeo = () => true;
        GeodataEngine.getHeight = () => floorZ;

        const makeSession = (startZ, { flying = false, stateWater = false, boatId = 0 } = {}) => {
            const packets = [];
            const a = {
                x: 1000, y: 1000, z: startZ,
                hp: 1000, maxHp: 1000,
                stateWater,
                boatId,
                effects: {},
                state: new State(),
                fetchId: () => 2000019,
                fetchLocX() { return this.x; },
                fetchLocY() { return this.y; },
                fetchLocZ() { return this.z; },
                fetchHp() { return this.hp; },
                fetchMaxHp() { return this.maxHp; },
                setHp(v) { this.hp = v; },
                fetchPrivateStoreType: () => 0,
                isDead: () => false,
                isFlying: () => flying,
                statusUpdateVitals() {},
                updatePosition(data) { this.x = data.locX; this.y = data.locY; this.z = data.locZ; }
            };
            const session = {
                actor: a,
                accountId: 'headless_1',
                dataSendToMe: (pkt) => packets.push(pkt),
                dataSendToOthers: () => {},
                dataSendToMeAndOthers: () => {}
            };
            a.session = session;
            return { actor: a, session, packets };
        };

        // Positive control: normal cliff landing ON the geodata floor (-2000 -> -2700 where floorZ=-2700) applies fall damage and emits NO ValidateLocation (0x61).
        floorZ = -2700;
        const normal = makeSession(-2000);
        validatePosition(normal.session, makeValidatePacket(1000, 1000, -2700));
        assert.strictEqual(normal.actor.z, -2700, 'positive control: normal landing accepts floor Z');
        assert.ok(normal.packets.some((p) => p[0] === 0x64 && p.readInt32LE(1) === 296), 'positive control: normal fall applies SystemMessage 296');
        assert.strictEqual(normal.packets.filter((p) => p[0] === 0x61).length, 0, 'positive control: no ValidateLocation on valid floor');

        // Incremental cliff fall-through (<= 333 per packet, never triggers isFalling) sinks deep under floorZ=-2700.
        floorZ = -2700;
        const inc = makeSession(-2700);
        validatePosition(inc.session, makeValidatePacket(1000, 1000, -2900));
        validatePosition(inc.session, makeValidatePacket(1000, 1000, -3150));
        validatePosition(inc.session, makeValidatePacket(1000, 1000, -3450));
        const incValids = inc.packets.filter((p) => p[0] === 0x61);
        assert.ok(
            incValids.length >= 1,
            'Incremental fall-through beneath geodata floor (>100u below floorZ) must emit ValidateLocation (0x61) back to floorZ'
        );
        assert.strictEqual(incValids[0].readInt32LE(13), -2700, 'ValidateLocation snaps to floorZ=-2700');
        assert.ok(
            inc.actor.z >= -2700,
            `Server actor Z must not persist deep underground (-3450), got z=${inc.actor.z}`
        );

        // First single-packet >333 drop straight underground (1000 -> 500 when floorZ=900) must snap back immediately on Packet 1.
        floorZ = 900;
        const single = makeSession(1000);
        validatePosition(single.session, makeValidatePacket(1000, 1000, 500));
        const singleValids = single.packets.filter((p) => p[0] === 0x61);
        assert.ok(
            singleValids.length >= 1,
            'First >333 drop beneath geodata floor must emit ValidateLocation (0x61) on Packet 1 instead of persisting underground Z'
        );
        assert.strictEqual(singleValids[0].readInt32LE(13), 900, 'ValidateLocation snaps single-packet underground drop to floorZ=900');
        assert.strictEqual(single.actor.z, 900, 'Server actor Z is restored to floorZ=900 on Packet 1');
        assert.strictEqual(single.actor.hp, 1000, 'Underground glitch 100u below start must not apply bogus 500u fall damage');

        // Real cliff fall (1000 -> floorZ=300) that also clips underground to 100 applies true 700u fall damage AND snaps to 300.
        floorZ = 300;
        const cliffClip = makeSession(1000);
        validatePosition(cliffClip.session, makeValidatePacket(1000, 1000, 100));
        assert.strictEqual(cliffClip.actor.z, 300, 'Cliff-fall underground clip snaps actor Z to floorZ=300');
        assert.strictEqual(cliffClip.actor.hp, 300, 'Cliff-fall underground clip applies true 700u fall damage to floorZ');
        assert.ok(cliffClip.packets.some((p) => p[0] === 0x61 && p.readInt32LE(13) === 300), 'Cliff-fall underground clip emits ValidateLocation to floorZ');

        // Two-packet sub-tolerance drift (-2700 -> -2790 -> -2850, floorZ=-2700) must snap back to -2700 on Packet 2.
        floorZ = -2700;
        const twoPacket = makeSession(-2700);
        assert.strictEqual(validatePosition(twoPacket.session, makeValidatePacket(1000, 1000, -2790)), true, 'Packet 1 within tolerance is accepted');
        assert.strictEqual(twoPacket.actor.z, -2790);
        assert.strictEqual(twoPacket.packets.filter((p) => p[0] === 0x61).length, 0);
        assert.strictEqual(validatePosition(twoPacket.session, makeValidatePacket(1000, 1000, -2850)), false, 'Packet 2 past tolerance snaps back');
        const twoPacketValids = twoPacket.packets.filter((p) => p[0] === 0x61);
        assert.strictEqual(twoPacketValids.length, 1, 'Two-packet sub-tolerance drift emits one ValidateLocation on Packet 2');
        assert.strictEqual(twoPacketValids[0].readInt32LE(13), -2700, 'Two-packet drift snaps back to floorZ=-2700');
        assert.strictEqual(twoPacket.actor.z, -2700, 'Server actor Z is restored to floorZ=-2700 on Packet 2');

        // Negative control: walking flat or slightly downhill across a missing-floor cell under a roof/overhang
        // (where geodata resolves upward to roofZ=-3360) must NEVER teleport the actor upward onto the roof.
        floorZ = -3360;
        const flatUnderRoof = makeSession(-3720);
        assert.strictEqual(validatePosition(flatUnderRoof.session, makeValidatePacket(1000, 1000, -3720)), true, 'flat walk under roof is accepted');
        assert.strictEqual(flatUnderRoof.actor.z, -3720, 'flat walk under roof keeps ground Z');
        assert.strictEqual(flatUnderRoof.packets.filter((p) => p[0] === 0x61).length, 0, 'flat walk under roof emits no ValidateLocation');

        const downhillUnderRoof = makeSession(-3720);
        assert.strictEqual(validatePosition(downhillUnderRoof.session, makeValidatePacket(1000, 1000, -3735)), true, 'slight downhill walk under roof is accepted');
        assert.strictEqual(downhillUnderRoof.actor.z, -3735, 'slight downhill walk under roof does not snap upward to roofZ');
        assert.strictEqual(downhillUnderRoof.packets.filter((p) => p[0] === 0x61).length, 0, 'slight downhill walk under roof emits no ValidateLocation');

        // Exemptions: flying, swimming, boat/vehicle, and missing geodata must not snap.
        floorZ = -2700;
        for (const [label, opts, vehicleId] of [
            ['flying', { flying: true }, 0],
            ['swimming', { stateWater: true }, 0],
            ['boat actor', { boatId: 1 }, 0],
            ['boat vehicleId', {}, 42]
        ]) {
            const exempt = makeSession(-2700, opts);
            assert.strictEqual(validatePosition(exempt.session, makeValidatePacket(1000, 1000, -3000, 0, vehicleId)), true, `${label} report is accepted`);
            assert.strictEqual(exempt.packets.filter((p) => p[0] === 0x61).length, 0, `${label} must not emit ValidateLocation`);
        }
        GeodataEngine.hasGeo = () => false;
        const noGeo = makeSession(-2700);
        assert.strictEqual(validatePosition(noGeo.session, makeValidatePacket(1000, 1000, -3000)), true, 'missing geodata report is accepted');
        assert.strictEqual(noGeo.packets.filter((p) => p[0] === 0x61).length, 0, 'missing geodata must not emit ValidateLocation');
    } finally {
        GeodataEngine.hasGeo = saved.hasGeo;
        GeodataEngine.getHeight = saved.getHeight;
    }

    require('./helpers/verify_geodata_when_available')(GeodataEngine, [[17, 25]], 'Talking Island roof overhang ValidatePosition', () => {
        const makeRealSession = (x, y, z) => {
            const packets = [];
            const a = {
                x, y, z,
                hp: 1000, maxHp: 1000,
                effects: {},
                state: new State(),
                fetchId: () => 2000020,
                fetchLocX() { return this.x; },
                fetchLocY() { return this.y; },
                fetchLocZ() { return this.z; },
                fetchHp() { return this.hp; },
                fetchMaxHp() { return this.maxHp; },
                setHp(v) { this.hp = v; },
                fetchPrivateStoreType: () => 0,
                isDead: () => false,
                isFlying: () => false,
                statusUpdateVitals() {},
                updatePosition(data) { this.x = data.locX; this.y = data.locY; this.z = data.locZ; }
            };
            const session = {
                actor: a,
                accountId: 'headless_1',
                dataSendToMe: (pkt) => packets.push(pkt),
                dataSendToOthers: () => {},
                dataSendToMeAndOthers: () => {}
            };
            a.session = session;
            return { actor: a, session, packets };
        };

        for (const [label, x, y, startZ] of [
            ['Talking Island Magic Shop threshold', -84491, 240834, -3720],
            ['Talking Island Magic Shop jamb', -84467, 240859, -3720]
        ]) {
            const roofZ = GeodataEngine.getHeight(x, y, startZ);
            assert.ok(roofZ > startZ + 100, `${label}: installed geodata resolves upward to roof (got ${roofZ} vs ${startZ})`);
            for (const reportZ of [startZ, startZ - 15]) {
                const probe = makeRealSession(x, y, startZ);
                assert.strictEqual(
                    validatePosition(probe.session, makeValidatePacket(x, y, reportZ)),
                    true,
                    `${label} at z=${reportZ} must not be rejected or snapped onto roof`
                );
                assert.strictEqual(probe.actor.z, reportZ, `${label} at z=${reportZ} keeps reported ground Z instead of roof ${roofZ}`);
                assert.strictEqual(probe.packets.filter((p) => p[0] === 0x61).length, 0, `${label} at z=${reportZ} emits no ValidateLocation`);
            }
        }
    });
}

console.log('Fall damage checks passed');
