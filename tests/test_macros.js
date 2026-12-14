const assert = require('assert');

require('../src/Global');

const Database = invoke('Database');
const macro = invoke('GameServer/Network/Request/Macro');
const macroList = invoke('GameServer/Network/Response').macroList;

function writeD(value) {
    const data = Buffer.alloc(4);
    data.writeInt32LE(value);
    return data;
}

function writeS(value) {
    return Buffer.concat([Buffer.from(value, 'ucs2'), Buffer.alloc(2)]);
}

function makeMacroPacket(data) {
    const parts = [Buffer.from([0xc1]), writeD(data.id), writeS(data.name), writeS(data.descr), writeS(data.acronym), Buffer.from([data.icon, data.commands.length])];
    data.commands.forEach((command, index) => {
        parts.push(Buffer.from([index + 1, command.type]), writeD(command.d1), Buffer.from([command.d2]), writeS(command.command));
    });
    return Buffer.concat(parts);
}

async function main() {
    const original = {
        fetchMacros: Database.fetchMacros,
        setMacro: Database.setMacro,
        deleteMacro: Database.deleteMacro,
        deleteMacroShortcuts: Database.deleteMacroShortcuts
    };
    const stored = [];
    const deletedShortcuts = [];

    Database.fetchMacros = () => Promise.resolve(stored.map((entry) => ({ ...entry, commands: entry.commands.map((command) => ({ ...command })) })));
    Database.setMacro = (_, entry) => {
        const index = stored.findIndex((item) => item.id === entry.id);
        if (index >= 0) stored.splice(index, 1);
        stored.push({ ...entry, commands: entry.commands.map((command) => ({ ...command })) });
        return Promise.resolve();
    };
    Database.deleteMacro = (_, id) => {
        const index = stored.findIndex((entry) => entry.id === id);
        if (index >= 0) stored.splice(index, 1);
        return Promise.resolve();
    };
    Database.deleteMacroShortcuts = (_, id) => {
        deletedShortcuts.push(id);
        return Promise.resolve();
    };

    try {
        const packets = [];
        const session = {
            actor: { fetchId: () => 42 },
            dataSendToMe: (packet) => packets.push(packet)
        };
        const data = {
            id: 0,
            name: 'Assist',
            descr: 'Assist target',
            acronym: 'AST',
            icon: 3,
            commands: [
                { type: 1, d1: 1216, d2: 1, command: 'Greater Heal' },
                { type: 3, d1: 2, d2: 0, command: 'Attack' }
            ]
        };

        macro(session, makeMacroPacket(data));
        await new Promise((resolve) => setImmediate(resolve));
        await new Promise((resolve) => setImmediate(resolve));

        assert.strictEqual(stored.length, 1, 'C1 must persist a macro');
        assert.strictEqual(stored[0].id, 1000, 'server must allocate the first macro id');
        assert.strictEqual(packets.length, 1, 'creation must synchronize the macro list');
        assert.strictEqual(packets[0][0], 0xe7, 'macro synchronization uses SendMacroList');
        assert.strictEqual(packets[0].readInt32LE(1), 1, 'first update starts revision one');
        assert.strictEqual(packets[0][6], 1, 'packet contains the total macro count');
        assert.strictEqual(packets[0][7], 1, 'packet contains the changed macro');
        assert.strictEqual(packets[0].readInt32LE(8), 1000, 'packet contains the allocated macro id');

        macro(session, Buffer.concat([Buffer.from([0xc2]), writeD(1000)]));
        await new Promise((resolve) => setImmediate(resolve));
        await new Promise((resolve) => setImmediate(resolve));

        assert.strictEqual(stored.length, 0, 'C2 must remove the macro');
        assert.deepStrictEqual(deletedShortcuts, [1000], 'C2 must remove dependent macro shortcuts');
        assert.strictEqual(packets[1][0], 0xe7, 'deletion also synchronizes the list');
        assert.strictEqual(packets[1][6], 0, 'empty macro list reports zero macros');
        assert.strictEqual(packets[1][7], 0, 'empty macro list has no macro payload');

        // E256: the macro write is held while the connection selects another
        // character. The macro stays the first character's; no list reaches the other one.
        const heldWrites = [];
        Database.setMacro = (characterId, entry) => new Promise((resolve) => heldWrites.push(() => {
            stored.push({ ...entry, owner: characterId });
            resolve();
        }));
        const before = packets.length;
        const firstActor = session.actor;
        macro(session, makeMacroPacket({ ...data, name: 'Held' }));
        for (let i = 0; i < 3 && !heldWrites.length; i++) await new Promise((resolve) => setImmediate(resolve));
        assert.strictEqual(heldWrites.length, 1, 'the macro write has started');
        session.actor = { fetchId: () => 43 };
        heldWrites[0]();
        for (let i = 0; i < 3; i++) await new Promise((resolve) => setImmediate(resolve));
        assert.strictEqual(stored.at(-1).owner, 42, 'the macro is stored for the character that made it');
        assert.strictEqual(packets.length, before, 'no macro list reaches the session of another character');

        let releaseDelete;
        Database.deleteMacro = () => new Promise((resolve) => { releaseDelete = resolve; });
        session.actor = firstActor;
        macro(session, Buffer.concat([Buffer.from([0xc2]), writeD(stored.at(-1).id)]));
        session.actor = { fetchId: () => 43 };
        releaseDelete();
        for (let i = 0; i < 5; i++) await new Promise((resolve) => setImmediate(resolve));
        assert.strictEqual(packets.length, before, 'no macro list after a held delete reaches another character');
        Database.deleteMacro = original.deleteMacro;
        session.actor = firstActor;

        const sync = macroList([{
            id: 1001, name: 'Test', descr: '', acronym: 'T', icon: 1,
            commands: [{ type: 4, d1: 2, d2: 3, command: 'Shortcut' }]
        }], 7);
        assert.strictEqual(sync.length, 1);
        assert.strictEqual(sync[0].readInt32LE(1), 7, 'response preserves the supplied revision');
        assert.strictEqual(sync[0][28], 1, 'response serializes the macro icon after its strings');

        // C4 Macro name (1..12), acronym (0..4), truncated-packet, and actor guards.
        {
            const SendPacket = invoke('Packet/Send');
            const origFetch = Database.fetchMacros;
            const origSet = Database.setMacro;
            const origDel = Database.deleteMacro;
            const origDelSc = Database.deleteMacroShortcuts;
            const boundStored = [];
            const boundDeletes = [];
            const boundPackets = [];
            Database.fetchMacros = () => Promise.resolve([...boundStored]);
            Database.setMacro = async (_cid, entry) => { boundStored.push(entry); };
            Database.deleteMacro = async (_cid, id) => { boundDeletes.push(id); };
            Database.deleteMacroShortcuts = async () => {};
            try {
                const boundSession = { actor: { fetchId: () => 42 }, dataSendToMe(p) { boundPackets.push(p); } };
                const makePkt = (name, acronym) => new SendPacket(0xc1)
                    .writeD(0).writeS(name).writeS('ok').writeS(acronym).writeC(0).writeC(1)
                    .writeC(1).writeC(3).writeD(0).writeC(0).writeS('/sit').buffer;

                // Positive control: valid C4 macro (name <= 12, acronym <= 4) persists.
                macro(boundSession, makePkt('Assist', 'AST'));
                await new Promise((r) => setImmediate(r));
                await new Promise((r) => setImmediate(r));
                assert.strictEqual(boundStored.length, 1, 'positive control: valid macro must persist');

                // Bug assertions: oversized name (400, 13 chars), oversized acronym (200, 5 chars),
                // empty name, truncated buffers, and missing actor must be rejected.
                macro(boundSession, makePkt('M'.repeat(400), 'OK'));
                macro(boundSession, makePkt('ValidName', 'A'.repeat(200)));
                macro(boundSession, makePkt('N'.repeat(13), 'ABCD'));
                macro(boundSession, makePkt('ValidName', 'ABCDE'));
                macro(boundSession, makePkt('', 'OK'));
                macro(boundSession, Buffer.from([0xc1, 0, 0, 0]));
                macro(boundSession, new SendPacket(0xc1).writeD(0).writeS('Cut').writeS('').writeS('').writeC(0).writeC(1).buffer);
                macro({ actor: null, dataSendToMe() {} }, makePkt('Assist', 'AST'));
                await new Promise((r) => setImmediate(r));
                await new Promise((r) => setImmediate(r));
                assert.strictEqual(boundStored.length, 1, `Macro must reject oversized name and acronym (stored ${boundStored.length})`);
                assert.strictEqual(boundPackets.length, 1, 'rejected macros must not send MacroList');

                // Exact C4 upper boundaries (name = 12 chars, acronym = 4 chars, and optional empty acronym = 0 chars).
                macro(boundSession, makePkt('A'.repeat(12), 'WXYZ'));
                await new Promise((r) => setImmediate(r));
                await new Promise((r) => setImmediate(r));
                macro(boundSession, makePkt('ExactName123', ''));
                await new Promise((r) => setImmediate(r));
                await new Promise((r) => setImmediate(r));
                assert.strictEqual(boundStored.length, 3, 'exact C4 boundary lengths (name=12, acronym=4 and 0) must persist');
                assert.strictEqual(boundStored[1].name.length, 12);
                assert.strictEqual(boundStored[1].acronym.length, 4);
                assert.strictEqual(boundStored[2].acronym, '');

                // 0xc2 remove guards: truncated buffer, negative id, missing actor are ignored; valid id deletes.
                macro(boundSession, Buffer.from([0xc2, 0, 0]));
                macro(boundSession, new SendPacket(0xc2).writeD(-1).buffer);
                macro({ actor: null, dataSendToMe() {} }, new SendPacket(0xc2).writeD(1000).buffer);
                macro(boundSession, new SendPacket(0xc2).writeD(1000).buffer);
                await new Promise((r) => setImmediate(r));
                await new Promise((r) => setImmediate(r));
                assert.deepStrictEqual(boundDeletes, [1000], 'Macro remove must ignore truncated/negative/actorless packets and delete valid id');
            } finally {
                Database.fetchMacros = origFetch;
                Database.setMacro = origSet;
                Database.deleteMacro = origDel;
                Database.deleteMacroShortcuts = origDelSc;
            }
        }
    } finally {
        Object.assign(Database, original);
    }
}

main().then(() => console.log('Macro tests passed'));
