const assert = require('assert');
require('../src/Global');

const Database = invoke('Database');
const register = invoke('GameServer/Network/Request/AddShortcut');
const remove = invoke('GameServer/Network/Request/RemoveShortcut');
const init = invoke('GameServer/Network/Response/ShortcutInit');
const { refreshSkills } = invoke('GameServer/Shortcuts');

function fields(packet, offset, count) {
    return Array.from({ length: count }, (_, i) => packet.readInt32LE(offset + i * 4));
}

async function main() {
    const original = {
        deleteShortcut: Database.deleteShortcut,
        setShortcut: Database.setShortcut,
        fetchShortcuts: Database.fetchShortcuts
    };
    let level = 40;
    const skillset = { fetchSkill: id => id === 92 ? {
        fetchLevel: () => level, fetchPassive: () => false
    } : id === 999 ? { fetchPassive: () => true } : undefined };
    const stored = [];
    const packets = [];
    const session = {
        actor: { fetchId: () => 42, skillset },
        dataSendToMe: packet => packets.push(packet)
    };
    let deletes = 0;
    Database.deleteShortcut = async () => { deletes++; };
    // Models the UPSERT on (characterId, slot): the slot is replaced in place.
    const upsert = (row) => {
        const index = stored.findIndex(entry => entry.slot === row.slot);
        if (index >= 0) stored.splice(index, 1, { ...row }); else stored.push({ ...row });
    };
    Database.setShortcut = async (_, row) => upsert(row);
    Database.fetchShortcuts = async () => stored.map(row => ({ ...row }));
    const request = (kind, slot, id) => {
        const buffer = Buffer.alloc(17);
        buffer[0] = 0x33;
        [kind, slot, id, 1].forEach((value, i) => buffer.writeInt32LE(value, 1 + i * 4));
        return register(session, buffer);
    };
    try {
        await request(2, 13, 92);
        assert.equal(packets[0][0], 0x44);
        assert.equal(packets[1][0], 0xc1, 'registering a skill synchronizes cooldowns');
        assert.deepStrictEqual(fields(packets[0], 1, 5), [2, 13, 92, 40, 1]);
        for (const kind of [1, 3, 4, 5]) {
            await request(kind, kind + 20, 123);
            assert.deepStrictEqual(fields(packets.at(-1), 1, 4), [kind, kind + 20, 123, 1]);
        }
        const login = init(await Database.fetchShortcuts(), skillset);
        assert.equal(login[0], 0x45);
        assert.equal(login.readInt32LE(1), 5);
        assert.deepStrictEqual(fields(login, 5, 5), [2, 13, 92, 40, 1]);
        for (let i = 0; i < 4; i++) {
            assert.deepStrictEqual(fields(login, 25 + i * 16, 4), [i === 0 ? 1 : i + 2, stored[i + 1].slot, 123, 1]);
        }
        const count = packets.length;
        await request(2, 13, 998);
        await request(2, 13, 999);
        assert.equal(packets.length, count, 'unknown/passive skills must not replace a slot');
        assert.equal(stored[0].id, 92);
        level = 41;
        await refreshSkills(session, session.actor);
        assert.equal(packets.length, count + 1, 'only skill slots need refreshing');
        assert.deepStrictEqual(fields(packets.at(-1), 1, 5), [2, 13, 92, 41, 1]);
        assert.equal(init(stored, skillset).readInt32LE(17), 41, 'login resolves current level from legacy rows');
        await refreshSkills({ ...session, accountId: 'bot_42' }, session.actor);
        assert.equal(packets.length, count + 1);

        // E256: the shortcut write is held while the connection selects another
        // character. The slot stays the first character's; no shortcut packet reaches the other one.
        const owners = [];
        let releaseSet;
        Database.setShortcut = (characterId, row) => new Promise((resolve) => {
            releaseSet = () => { owners.push(characterId); upsert(row); resolve(); };
        });
        const firstActor = session.actor;
        const held = request(2, 14, 92);
        for (let i = 0; i < 3 && !releaseSet; i++) await new Promise((resolve) => setImmediate(resolve));
        session.actor = { fetchId: () => 43, skillset: { fetchSkill: () => undefined } };
        releaseSet();
        await held;
        assert.deepStrictEqual(owners, [42], 'the shortcut is stored for the character that made it');
        assert.equal(packets.length, count + 1, 'no shortcut packet reaches the session of another character');
        session.actor = firstActor;
        assert.equal(deletes, 0, 'adding a shortcut relies on the UPSERT and issues no separate delete');

        // C4 AddShortcut & RemoveShortcut bounds validation (slots 0..119, kinds 1..5, id >= 0, packet length, actor guard).
        {
            const origSet = Database.setShortcut;
            const origDelete = Database.deleteShortcut;
            const persisted = [];
            const deletedSlots = [];
            const boundPackets = [];
            Database.setShortcut = async (_cid, row) => { persisted.push({ ...row }); };
            Database.deleteShortcut = async (_cid, slot) => { deletedSlots.push(slot); };
            try {
                const boundSession = {
                    actor: {
                        fetchId: () => 42,
                        skillset: { fetchSkill: (id) => id === 92 ? { fetchLevel: () => 1, fetchPassive: () => false } : undefined }
                    },
                    dataSendToMe(packet) { boundPackets.push(packet); }
                };
                const sendSc = (kind, slot, id = 1, targetSession = boundSession) => {
                    const buf = Buffer.alloc(17);
                    buf[0] = 0x33;
                    [kind, slot, id, 1].forEach((v, i) => buf.writeInt32LE(v, 1 + i * 4));
                    return register(targetSession, buf);
                };
                const sendRm = (slot, targetSession = boundSession) => {
                    const buf = Buffer.alloc(5);
                    buf[0] = 0x35;
                    buf.writeInt32LE(slot, 1);
                    return remove(targetSession, buf);
                };

                // Positive control: valid C4 shortcut (kind 1 = item, slot 0..119) persists.
                await sendSc(1, 0, 100);
                assert.strictEqual(persisted.length, 1, 'positive control: valid shortcut must persist');

                // Bug assertions: out-of-range slots and invalid kinds must not persist.
                await sendSc(1, -1, 100);
                await sendSc(1, 120, 100);
                await sendSc(1, 999999, 100);
                await sendSc(99, 1, 100);
                await sendSc(-1, 2, 100);
                await sendSc(0, 3, 100);
                await sendSc(6, 4, 100);
                await sendSc(1, 5, -1);
                await register(boundSession, Buffer.from([0x33, 1, 0, 0]));
                await sendSc(1, 6, 100, { actor: null, dataSendToMe() {} });
                assert.strictEqual(persisted.length, 1, `AddShortcut must reject out-of-range slots and invalid kinds (stored ${persisted.length})`);
                assert.strictEqual(boundPackets.length, 1, 'rejected AddShortcut requests must send no packets');

                // Exact upper boundary and all valid C4 kinds (1..5, including id = 0 action Sit/Stand).
                await sendSc(1, 119, 100);
                await sendSc(2, 10, 92);
                await sendSc(3, 11, 0);
                await sendSc(4, 12, 1000);
                await sendSc(5, 13, 50);
                assert.strictEqual(persisted.length, 6, 'all C4 kinds (1..5), id=0, and upper slot 119 must persist');
                assert.strictEqual(persisted[1].slot, 119);
                assert.strictEqual(persisted[3].id, 0);

                // RemoveShortcut bounds: valid boundary slots 0 and 119 delete; invalid slots, truncated packets, and missing actor are ignored.
                await sendRm(0);
                await sendRm(119);
                await sendRm(-1);
                await sendRm(120);
                await sendRm(999999);
                await remove(boundSession, Buffer.from([0x35, 0x00]));
                await sendRm(0, { actor: null });
                assert.deepStrictEqual(deletedSlots, [0, 119], 'RemoveShortcut must delete only slots within 0..119');
            } finally {
                Database.setShortcut = origSet;
                Database.deleteShortcut = origDelete;
            }
        }
        console.log('Shortcut packet and skill refresh tests passed');
    } finally {
        Object.assign(Database, original);
    }
}

main().catch(error => { console.error(error); process.exitCode = 1; });
