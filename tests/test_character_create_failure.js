const assert = require('assert');
const fs = require('fs');
const path = require('path');

require('../src/Global');

const Database      = invoke('Database');
const DataCache     = invoke('GameServer/DataCache');
const Shared        = invoke('GameServer/Network/Shared');
const gameAuthLogin = invoke('GameServer/Network/Request/AuthLogin');
const createNewChar = invoke('GameServer/Network/Request/CreateNewChar');

const CHAR_CREATE_SUCCESS = 0x19;
const CHAR_CREATE_FAIL = 0x1a;
const CREATION_FAILED  = 0x00;
const TOO_MANY_CHARS   = 0x01;
const NAME_TOO_LONG    = 0x03;
const INCORRECT_NAME   = 0x04;

// The latin-1 reading of the raw bytes a non-English keyboard layout puts into
// the login field, which is what the client hands over when it goes wrong.
const BAD_NAME = Buffer.from([0xe2, 0xfb, 0xf4, 0xe2, 0xf4, 0xfb]).toString('latin1');

const databasePath = path.join(process.cwd(), 'tmp', 'test-character-create-failure.sqlite');
const historyPath = databasePath.replace(/\.sqlite$/, '.history.sqlite');

for (const base of [databasePath, historyPath]) {
    for (const suffix of ['', '-wal', '-shm', '.orphan']) {
        fs.rmSync(`${base}${suffix}`, { force: true });
    }
}
options.default.Database.path = path.relative(process.cwd(), databasePath);

Database.init();

// The spawn and class lookups run before the account check, so the request has
// something to work with until it reaches the part that fails.
DataCache.newbieSpawns = [
    { classId: 0, spawns: [{ locX: 0, locY: 0, locZ: 0 }] },
    { classId: 53, spawns: [{ locX: 0, locY: 0, locZ: 0 }] }
];
DataCache.newbieItems = [];
DataCache.newbieShortcuts = [];
DataCache.items = [];
DataCache.fetchSkillTreeFromClassId = () => {};
Shared.fetchClassInformation = (classId) => Promise.resolve({
    vitals: { maxHp: 100, maxMp: 50 },
    template: { race: classId === 53 ? 4 : 0 }
});

function newSession(accountId) {
    return {
        accountId,
        socket: { destroyed: false, destroy() { this.destroyed = true; } },
        responses: [],
        errors: [],
        error(error) {
            this.errors.push(error);
        },
        setAccountId(username) {
            this.accountId = username;
        },
        dataSendToMe(packet) {
            this.responses.push(packet);
        }
    };
}

function waitForResponse(session) {
    return new Promise((resolve, reject) => {
        const deadline = Date.now() + 4000;
        const poll = () => {
            if (session.responses.length) return resolve(session.responses[0]);
            if (Date.now() > deadline) return reject(new Error('no server response'));
            return setTimeout(poll, 5);
        };
        return poll();
    });
}

function createCharPacket(name) {
    const parts = [Buffer.from([0x00]), Buffer.from(name, 'ucs2'), Buffer.alloc(2)];

    // Race, sex, classId and the stat block the client always zeroes out.
    for (let i = 0; i < 12; i++) parts.push(Buffer.alloc(4));
    return Buffer.concat(parts);
}

function loginPacket(username) {
    return Buffer.concat([
        Buffer.from([0x00]),
        Buffer.from(username, 'ucs2'),
        Buffer.alloc(2),
        Buffer.alloc(4),
        Buffer.alloc(4)
    ]);
}

// Nothing may crash the process on the way to the response.
process.on('unhandledRejection', (error) => {
    console.error('unhandled rejection:', error);
    process.exit(1);
});

(async () => {
    // The login server used to be able to store an account of nothing but bad
    // characters, after which creating a character threw with nobody handling
    // the rejection and the whole game server went down with it.
    const orphan = newSession(BAD_NAME);

    createNewChar(orphan, createCharPacket('CrashProbe'));

    const failed = await waitForResponse(orphan);
    assert.strictEqual(failed[0], CHAR_CREATE_FAIL, 'the client is told the character was not created');
    assert.strictEqual(failed.readUInt32LE(1), CREATION_FAILED, 'the client sees a plain creation failure');
    assert.deepStrictEqual(
        await Database.fetchCharacters(BAD_NAME),
        [],
        'no character may be left behind for an account that does not exist'
    );

    // The same bad name straight from the client never becomes a session.
    const badLogin = newSession(undefined);

    gameAuthLogin(badLogin, loginPacket(BAD_NAME));

    assert.strictEqual(badLogin.accountId, undefined, 'an unusable account name never opens a session');
    assert.strictEqual(badLogin.socket.destroyed, true, 'the connection carrying it is dropped');
    assert.strictEqual(badLogin.errors.length, 1, 'the drop is reported once');

    // C4 character creation validation: name rules, race/class pairing, appearance bounds, and 7-char cap.
    {
        const SendPacket = invoke('Packet/Send');
        await Database.createAccount('headless-acc-122', 'test');
        const makePacket = (name, race, classId, { sex = 0, hair = 0, hairColor = 0, face = 0 } = {}) => new SendPacket(0x0b)
            .writeS(name)
            .writeD(race).writeD(sex).writeD(classId)
            .writeD(0).writeD(0).writeD(0).writeD(0).writeD(0).writeD(0)
            .writeD(hair).writeD(hairColor).writeD(face).buffer;
        const makeSession = (accountId = 'headless-acc-122') => ({
            accountId,
            socket: { destroyed: false },
            sent: [],
            dataSendToMe(p) { this.sent.push(p); }
        });

        // Positive control: valid Human Fighter succeeds (0x19 CharCreateSuccess).
        const okSess = makeSession();
        await createNewChar(okSess, makePacket('ValidHero122', 0, 0));
        assert.strictEqual(okSess.sent[0]?.[0], CHAR_CREATE_SUCCESS, 'positive control: valid character must succeed');

        // Bug assertions: illegal names, race/class mismatch, out-of-range race, and appearance bounds return CharCreateFail (0x1a).
        const badCases = [
            ['empty name', '', 0, 0, {}, INCORRECT_NAME],
            ['name > 16 chars', 'a'.repeat(40), 0, 0, {}, NAME_TOO_LONG],
            ['17-char boundary name', 'a'.repeat(17), 0, 0, {}, NAME_TOO_LONG],
            ['non-alphanumeric name', 'bad name!@#', 0, 0, {}, INCORRECT_NAME],
            ['underscore name', 'bad_name', 0, 0, {}, INCORRECT_NAME],
            ['Human race=0 with Dwarf classId=53', 'BadMix122', 0, 53, {}, CREATION_FAILED],
            ['out-of-range race=999', 'BadRace122', 999, 0, {}, CREATION_FAILED],
            ['non-starter classId=88', 'BadClass122', 0, 88, {}, CREATION_FAILED],
            ['invalid sex=2', 'BadSex122', 0, 0, { sex: 2 }, CREATION_FAILED],
            ['negative sex=-1', 'BadSexNeg122', 0, 0, { sex: -1 }, CREATION_FAILED],
            ['male hair=5 out of range', 'BadMHair122', 0, 0, { sex: 0, hair: 5 }, CREATION_FAILED],
            ['female hair=7 out of range', 'BadFHair122', 0, 0, { sex: 1, hair: 7 }, CREATION_FAILED],
            ['hairColor=4 out of range', 'BadColor122', 0, 0, { hairColor: 4 }, CREATION_FAILED],
            ['face=3 out of range', 'BadFace122', 0, 0, { face: 3 }, CREATION_FAILED]
        ];
        for (const [label, name, race, classId, appearance, expectedReason] of badCases) {
            const s = makeSession();
            await createNewChar(s, makePacket(name, race, classId, appearance));
            assert.strictEqual(s.sent[0]?.[0], CHAR_CREATE_FAIL, `${label} must return CharCreateFail (0x1a)`);
            assert.strictEqual(s.sent[0]?.readUInt32LE(1), expectedReason, `${label} must send reason 0x${expectedReason.toString(16)}`);
        }

        // Positive controls: max valid C4 appearance bounds (female hair=6, hairColor=3, face=2, matching Dwarf race=4/classId=53, 16-char name).
        const dwarfFemale = makeSession();
        await createNewChar(dwarfFemale, makePacket('ValidFemale122AB', 4, 53, { sex: 1, hair: 6, hairColor: 3, face: 2 }));
        assert.strictEqual(dwarfFemale.sent[0]?.[0], CHAR_CREATE_SUCCESS, 'positive control: valid 16-char female Dwarf with max appearance bounds succeeds');

        // 7-character-per-account cap: characters 3..7 succeed, character 8 fails with TOO_MANY_CHARACTERS (0x01).
        for (let slot = 3; slot <= 7; slot++) {
            const s = makeSession();
            await createNewChar(s, makePacket(`CapHero${slot}x122`, 0, 0, { sex: 0, hair: 4, hairColor: 3, face: 2 }));
            assert.strictEqual(s.sent[0]?.[0], CHAR_CREATE_SUCCESS, `positive control: character #${slot} of 7 must succeed`);
        }
        const eighth = makeSession();
        await createNewChar(eighth, makePacket('CapHero8x122', 0, 0));
        assert.strictEqual(eighth.sent[0]?.[0], CHAR_CREATE_FAIL, '8th character on same account must fail');
        assert.strictEqual(eighth.sent[0]?.readUInt32LE(1), TOO_MANY_CHARS, '8th character must return TOO_MANY_CHARACTERS (0x01)');
        assert.strictEqual((await Database.fetchCharacters('headless-acc-122')).length, 7, 'account must remain capped at 7 characters');

        // Fail closed when Database.fetchCharacters returns a non-array value.
        const origFetchCharacters = Database.fetchCharacters;
        Database.fetchCharacters = () => Promise.resolve(null);
        try {
            const badListSession = makeSession();
            await createNewChar(badListSession, makePacket('NonArrayList122', 0, 0));
            assert.strictEqual(badListSession.sent[0]?.[0], CHAR_CREATE_FAIL, 'non-array character list must fail closed');
            assert.strictEqual(badListSession.sent[0]?.readUInt32LE(1), CREATION_FAILED, 'non-array character list must return CREATION_FAILED (0x00)');
        } finally {
            Database.fetchCharacters = origFetchCharacters;
        }
    }

    await Database.close();
    for (const base of [databasePath, historyPath]) {
        for (const suffix of ['', '-wal', '-shm', '.orphan']) {
            fs.rmSync(`${base}${suffix}`, { force: true });
        }
    }
    console.log('character creation failure handling ok');
})().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
