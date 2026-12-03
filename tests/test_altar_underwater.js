const assert = require('node:assert/strict');
const { mock } = require('node:test');
require('../src/Global');
const Response = invoke('GameServer/Network/Response');
const check = invoke('GameServer/Actor/Generics/UnderwaterCheck');
const original = Response.skillDurationBar;
const originalCharInfo = Response.charInfo;
Response.skillDurationBar = (duration, color) => ({ duration, color });
const packets = [];
const observedWaterStates = [];
Response.charInfo = actor => ({ swimming: actor.stateWater });
const session = {
    dataSendToMe: packet => packets.push(packet),
    dataSendToOthers: packet => observedWaterStates.push(packet.swimming)
};
const actor = {
    x: -44015, y: 80000, z: -3900, stateWater: false,
    fetchLocX() { return this.x; },
    fetchLocY() { return this.y; },
    fetchLocZ() { return this.z; }
};
function at(x, y, z, expected) {
    Object.assign(actor, { x, y, z });
    packets.length = 0;
    check(session, actor);
    assert.equal(actor.stateWater, expected, `water at ${x}, ${y}, ${z}`);
    if (!expected) assert(!packets.some(p => p.duration > 0), 'dry land cannot start the breath gauge');
}
try {
    at(-44015, 80000, -3900, false);
    at(-44225, 79721, -3652, false);
    at(-44015, 80500, -4100, false);
    at(-60000, 70000, -4000, true); // Sea in the northwest of region 18_20.
    assert.deepEqual(packets, [{ duration: 60000, color: 2 }]);
    at(-60000, 70000, -4000, true);
    assert.equal(packets.length, 0, 'movement underwater must not reset the timer');
    at(-44015, 80000, -3900, false);
    assert.deepEqual(packets, [{ duration: 0, color: 2 }], 'returning to the altar clears the gauge');
    assert.deepEqual(observedWaterStates, [true, false], 'observers receive one update on water entry and one on exit');
    at(-60000, 70000, -3800, false); // Above the sea surface.
    at(-55000, 79100, -5000, true); // Necropolis horizontal passage.
    at(-55000, 79100, -4800, false);
    at(-55700, 79100, -3500, true); // Entrance shaft has a higher surface.
    at(-55700, 79100, -2900, false);
    at(-55700, 80000, -5000, false); // Outside the passage footprint.
    at(-55700, 79100, -5500, false); // Below its vertical bounds.
    at(10000, 15000, -4400, false); // Dry Dark Elven Village.
    at(-110000, 110000, -4000, true); // Lisvus sea zone 15000.
    at(67500, 69500, -3900, false); // Leto Shaman ground, north of the river.
    assert.deepEqual(packets, [{ duration: 0, color: 2 }], 'entering Oren dry land clears an existing gauge');
    at(70000, 60000, -4000, false); // Low ground west of Oren, region 22_19.
    at(80000, 70000, -4000, false); // Hunting grounds east of the river.
    at(87000, 40000, -4000, true); // Northern water volume.
    at(87000, 40000, -3800, false);
    at(84000, 40000, -4000, false); // Beyond the northern water footprint.
    at(68000, 80000, -4000, true); // Western river.
    at(68000, 80000, -4000, true);
    assert.equal(packets.length, 0, 'Oren water movement must not reset the timer');
    at(71000, 80000, -4000, false);
    at(80000, 95000, -4000, true); // Southern river.
    at(80000, 95000, -3800, false);
    at(74200, 78300, -3500, true); // Apostate entrance shaft.
    at(74200, 78300, -3300, false);
    at(75000, 78300, -5500, true); // Apostate horizontal passage.
    at(75000, 78300, -5100, false);
    at(75000, 78300, -5900, false);
    at(75000, 79000, -5500, false);
    console.log('Altar and Oren: dry land, water volumes and breath gauge transitions passed');
} finally {
    check.stop(actor);
    Response.skillDurationBar = original;
    Response.charInfo = originalCharInfo;
    delete session.dataSendToOthers;
}

const Sets = invoke('GameServer/Items/C4ArmorSets');
const actorGenerics = invoke(path.actor);
const receivedHit = actorGenerics.receivedHit;
const damage = [];
actorGenerics.receivedHit = (_session, target, amount, options) => {
    assert.equal(target, actor);
    assert.equal(options.source, null);
    damage.push(amount);
};
actor.fetchMaxHp = () => 1250;
session.actor = actor;
mock.timers.enable({ apis: ['setTimeout'] });
Response.skillDurationBar = (duration, color) => ({ duration, color });
try {
    at(-16733, 13822, -4840, false); // Dry room in Catacomb of Dark Omens.
    mock.timers.tick(62000);
    assert.equal(actor.waterTimer, undefined);
    assert.deepEqual(damage, [], 'a low underground floor cannot cause drowning');
    at(-22770, 13500, -3300, true); // The same catacomb's flooded entrance.
    assert.deepEqual(packets, [{ duration: 60000, color: 2 }]);
    check.stop(actor);
    for (const skillId of [3525, 3527, 3529]) {
        const set = Sets.ARMOR_SETS.find(row => row.skillId === skillId);
        const components = [set.chest, set.legs, set.head, set.gloves, set.feet].filter(Boolean);
        Sets.sync(actor, components.map(id => ({ fetchSelfId: () => id, fetchEquipped: () => true })));
        damage.length = 0;
        at(-60000, 70000, -4000, true);
        assert.deepEqual(packets, [{ duration: 60200, color: 2 }]);
        Sets.sync(actor, []);
        mock.timers.tick(60199);
        assert.deepEqual(damage, []);
        mock.timers.tick(1);
        assert.deepEqual(damage, [12.5]);
        mock.timers.tick(1000);
        assert.deepEqual(damage, [12.5, 12.5]);
        at(-60000, 70000, -3800, false);
        mock.timers.tick(2000);
        assert.deepEqual(damage, [12.5, 12.5], 'surfacing cancels drowning');
    }
    at(-110000, 110000, -4000, true);
    assert.deepEqual(packets, [{ duration: 60000, color: 2 }]);
    check.stop(actor);
    mock.timers.tick(62000);
    assert.deepEqual(damage, [12.5, 12.5], 'teardown cancels the pending first tick');
    const doomHeavy = Sets.ARMOR_SETS.find(row => row.skillId === 3525);
    Sets.sync(actor, [doomHeavy.chest, doomHeavy.head, doomHeavy.gloves, doomHeavy.feet].map(id => ({
        fetchSelfId: () => id, fetchEquipped: () => true
    })));
    invoke('GameServer/Effects/EffectStore').apply(actor, { id: 1073, key: 'kiss_of_eva', stats: { breath: 5 } });
    at(-60000, 70000, -4000, true);
    assert.deepEqual(packets, [{ duration: 300200, color: 2 }], 'Kiss of Eva multiplies the base before adding Doom breathing time');
} finally {
    check.stop(actor);
    mock.timers.reset();
    actorGenerics.receivedHit = receivedHit;
    Response.skillDurationBar = original;
}
