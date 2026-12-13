'use strict';
// Pins how the three clan request handlers find their target among online sessions.
const assert = require('assert');
require('../src/Global');

const World = invoke('GameServer/World/World');
const ClanService = invoke('GameServer/Clan/ClanService');
const ClanInviteService = invoke('GameServer/Clan/ClanInviteService');
const ServerResponse = invoke('GameServer/Network/Response');
const RequestJoinPledge = invoke('GameServer/Network/Request/RequestJoinPledge');
const RequestOustPledgeMember = invoke('GameServer/Network/Request/RequestOustPledgeMember');
const RequestPledgePower = invoke('GameServer/Network/Request/RequestPledgePower');
const RequestGiveNickName = invoke('GameServer/Network/Request/RequestGiveNickName');

function makeSession(id, name, clanId = 7) {
    const actor = {
        fetchId: () => id,
        fetchName: () => name,
        fetchClanId: () => clanId,
        fetchClanPrivileges: () => id * 10
    };
    const session = { actor, sent: [], others: [], dataSendToMe(packet) { this.sent.push(packet); }, dataSendToOthers(packet) { this.others.push(packet); } };
    return session;
}

const leader = makeSession(1, 'Leader', 7);
const member = makeSession(2, 'Mina', 7);
const outsider = makeSession(4, 'headless-char-outsider', 99);
const noActor = { actor: null, sent: [], dataSendToMe() {} };
const original = { sessions: World.user?.sessions };
World.user = { sessions: [noActor, leader, member, outsider] };

const clan = { id: 7, name: 'Nocturne', members: [{ id: 1, name: 'Leader' }, { id: 2, name: 'Mina' }, { id: 3, name: 'Offline' }] };
const otherClan = { id: 99, name: 'headless-clan-other', members: [{ id: 4, name: 'headless-char-outsider' }] };
const stubs = {};
function stub(object, key, fn) { stubs[key] = [object, object[key]]; object[key] = fn; }
stub(ClanService, 'clanForActor', (actor) => (actor?.fetchClanId?.() === 99 ? otherClan : clan));
stub(ClanService, 'isLeader', (actor, targetClan) => (
    targetClan === clan ? actor === leader.actor : actor === outsider.actor
));
stub(ClanService, 'canInvite', (requestor, target) => (target ? { ok: true, clan } : { ok: false }));
stub(ClanInviteService, 'isBotSession', () => false);
stub(ServerResponse, 'actionFailed', () => 'failed');
stub(ServerResponse, 'managePledgePower', (privileges) => `power:${privileges}`);
stub(ServerResponse, 'userInfo', (actor) => `user:${actor.fetchId()}`);
stub(ServerResponse, 'pledgeShowInfoUpdate', (target) => `info:${target.id}`);
stub(ServerResponse, 'askJoinPledge', (id, name) => `ask:${id}:${name}`);
stub(ServerResponse, 'pledgeShowMemberListDelete', (name) => `delete:${name}`);
stub(ServerResponse, 'charInfo', () => 'char');
stub(ServerResponse, 'relationChanged', () => 'relation');
const calls = [];
let setPrivilegesHook = null;
let removeMemberHook = null;
let setMemberTitleHook = null;
stub(ClanService, 'setPrivileges', async (actor, target, privileges) => {
    calls.push(['set', actor.fetchId(), target.fetchId(), privileges]);
    if (setPrivilegesHook) return setPrivilegesHook(actor, target, privileges);
    return { ok: true };
});
stub(ClanService, 'removeMemberById', async (target, id, options) => {
    calls.push(['remove', id, options.force, options.actor?.fetchId()]);
    if (removeMemberHook) return removeMemberHook(target, id, options);
    return { ok: true, clan };
});
stub(ClanService, 'setMemberTitle', async (actor, target, title) => {
    calls.push(['title', actor.fetchId(), target.fetchId(), title]);
    if (setMemberTitleHook) return setMemberTitleHook(actor, target, title);
    return { ok: true };
});
stub(ClanService, 'onlineSessions', () => [leader]);

function buffer(...words) {
    const out = Buffer.alloc(1 + words.length * 4);
    words.forEach((word, index) => out.writeInt32LE(word, 1 + index * 4));
    return out;
}

function utf16Packet(opcode, ...strings) {
    const parts = [Buffer.from([opcode])];
    for (const value of strings) {
        parts.push(Buffer.from(value, 'ucs2'), Buffer.alloc(2));
    }
    return Buffer.concat(parts);
}

(async () => {
    // RequestJoinPledge: target resolved by object id (string ids compare as numbers).
    RequestJoinPledge.consume(leader, { targetId: '2' });
    assert.deepStrictEqual(member.sent, ['ask:1:Nocturne']);
    assert.strictEqual(member.pendingClanInvite.invitedActor, member.actor);
    assert.strictEqual(member.pendingClanInvite.clanId, 7);
    member.sent.length = 0;
    RequestJoinPledge.consume(leader, { targetId: 99 });
    assert.deepStrictEqual(leader.sent, ['failed']);
    leader.sent.length = 0;

    // RequestPledgePower: action 2 reads the target's privileges, 3 sets them, a missing target fails.
    RequestPledgePower(leader, buffer(2, 2));
    assert.deepStrictEqual(leader.sent, ['power:20']);
    leader.sent.length = 0;
    RequestPledgePower(leader, buffer(99, 2));
    assert.deepStrictEqual(leader.sent, ['failed']);
    leader.sent.length = 0;
    RequestPledgePower(leader, buffer(2, 3, 5));
    await new Promise((resolve) => setImmediate(resolve));
    assert.deepStrictEqual(calls.splice(0), [['set', 1, 2, 5]]);
    assert.deepStrictEqual(member.sent, ['user:2', 'info:7']);
    assert.deepStrictEqual(leader.sent, []);
    member.sent.length = 0;
    RequestPledgePower(leader, buffer(99, 3, 5));
    assert.deepStrictEqual(leader.sent, ['failed']);
    leader.sent.length = 0;

    // RequestOustPledgeMember: online member gets the actor, offline member goes without it.
    let result = await RequestOustPledgeMember.consume(leader, { name: 'mina' });
    assert.strictEqual(result.ok, true);
    assert.deepStrictEqual(calls.splice(0), [['remove', 2, true, 2]]);
    assert.deepStrictEqual(member.sent, ['user:2', 'delete:Mina']);
    assert.deepStrictEqual(leader.sent, ['delete:Mina', 'info:7']);
    member.sent.length = 0; leader.sent.length = 0;
    result = await RequestOustPledgeMember.consume(leader, { name: 'Offline' });
    assert.strictEqual(result.ok, true);
    assert.deepStrictEqual(calls.splice(0), [['remove', 3, true, undefined]]);
    assert.deepStrictEqual(member.sent, []);
    leader.sent.length = 0;
    result = await RequestOustPledgeMember.consume(leader, { name: 'Nobody' });
    assert.strictEqual(result.code, 'not_member');
    assert.deepStrictEqual(leader.sent, ['failed']);
    leader.sent.length = 0;

    // RequestPledgePower guards: packet length, cross-clan/non-leader authorization, DB error handling, actor pinning.
    const unhandled = [];
    const onUnhandled = (reason) => unhandled.push(reason);
    process.on('unhandledRejection', onUnhandled);
    try {
        // Short buffers rejected without throwing.
        let powerResult = await RequestPledgePower(leader, Buffer.from([0xc0, 0x01, 0x02]));
        assert.strictEqual(powerResult.code, 'malformed_packet');
        assert.deepStrictEqual(leader.sent, ['failed']);
        leader.sent.length = 0;

        powerResult = await RequestPledgePower(leader, buffer(2, 3));
        assert.strictEqual(powerResult.code, 'malformed_packet');
        assert.deepStrictEqual(leader.sent, ['failed']);
        leader.sent.length = 0;

        // Positive control: action 1 lets any clan member read their own privileges.
        powerResult = await RequestPledgePower(member, buffer(0, 1));
        assert.strictEqual(powerResult.ok, true);
        assert.deepStrictEqual(member.sent, ['power:20']);
        member.sent.length = 0;

        // Negative controls for action 2: non-leader and cross-clan target queries are denied.
        powerResult = await RequestPledgePower(member, buffer(1, 2));
        assert.strictEqual(powerResult.code, 'not_authorized');
        assert.deepStrictEqual(member.sent, ['failed']);
        member.sent.length = 0;

        powerResult = await RequestPledgePower(leader, buffer(4, 2));
        assert.strictEqual(powerResult.code, 'not_authorized');
        assert.deepStrictEqual(leader.sent, ['failed']);
        leader.sent.length = 0;

        // Positive control for action 2: leader reading own clan member succeeds.
        powerResult = await RequestPledgePower(leader, buffer(2, 2));
        assert.strictEqual(powerResult.ok, true);
        assert.deepStrictEqual(leader.sent, ['power:20']);
        leader.sent.length = 0;

        // Negative controls for action 3: non-leader and cross-clan privilege edits are denied.
        powerResult = await RequestPledgePower(member, buffer(1, 3, 5));
        assert.strictEqual(powerResult.code, 'not_authorized');
        assert.deepStrictEqual(member.sent, ['failed']);
        assert.deepStrictEqual(calls, []);
        member.sent.length = 0;

        powerResult = await RequestPledgePower(leader, buffer(4, 3, 5));
        assert.strictEqual(powerResult.code, 'not_authorized');
        assert.deepStrictEqual(leader.sent, ['failed']);
        assert.deepStrictEqual(calls, []);
        leader.sent.length = 0;

        // Action 3 DB rejection is caught cleanly without unhandled rejection.
        setPrivilegesHook = async () => { throw new Error('db write failed'); };
        powerResult = await RequestPledgePower(leader, buffer(2, 3, 5));
        assert.strictEqual(powerResult.code, 'privileges_failed');
        assert.deepStrictEqual(leader.sent, ['failed']);
        assert.deepStrictEqual(member.sent, []);
        calls.length = 0;
        leader.sent.length = 0;

        // Action 3 target disconnects mid-flight -> pinned targetActor avoids crash and skips packet sends.
        const savedMemberActor = member.actor;
        setPrivilegesHook = async () => {
            member.actor = null;
            return { ok: true };
        };
        powerResult = await RequestPledgePower(leader, buffer(2, 3, 5));
        assert.strictEqual(powerResult.ok, true);
        assert.deepStrictEqual(member.sent, []);
        assert.deepStrictEqual(leader.sent, []);
        calls.length = 0;

        // Action 3 target switches character mid-flight -> skips sending old member packets to new actor.
        member.actor = savedMemberActor;
        const reloggedActor = { fetchId: () => 20, fetchName: () => 'headless-char-alt', fetchClanId: () => 0 };
        setPrivilegesHook = async () => {
            member.actor = reloggedActor;
            return { ok: true };
        };
        powerResult = await RequestPledgePower(leader, buffer(2, 3, 5));
        assert.strictEqual(powerResult.ok, true);
        assert.deepStrictEqual(member.sent, []);
        assert.deepStrictEqual(leader.sent, []);
        calls.length = 0;
        setPrivilegesHook = null;
        member.actor = savedMemberActor;

        // RequestOustPledgeMember guards: short/unterminated packets and target disconnect/relog during async removal.
        member.others.length = 0;
        result = await RequestOustPledgeMember(leader, Buffer.from([0x27, 0x41]));
        assert.strictEqual(result.code, 'malformed_packet');
        assert.deepStrictEqual(leader.sent, ['failed']);
        leader.sent.length = 0;

        result = await RequestOustPledgeMember(leader, Buffer.from([0x27, 0x4d, 0x00, 0x69, 0x00]));
        assert.strictEqual(result.code, 'malformed_packet');
        assert.deepStrictEqual(leader.sent, ['failed']);
        leader.sent.length = 0;

        removeMemberHook = async () => {
            member.actor = null;
            return { ok: true, clan };
        };
        result = await RequestOustPledgeMember(leader, utf16Packet(0x27, 'Mina'));
        assert.strictEqual(result.ok, true);
        assert.deepStrictEqual(member.sent, []);
        assert.deepStrictEqual(member.others, []);
        assert.deepStrictEqual(leader.sent, ['delete:Mina', 'info:7']);
        calls.length = 0;
        leader.sent.length = 0;

        member.actor = savedMemberActor;
        removeMemberHook = async () => {
            member.actor = reloggedActor;
            return { ok: true, clan };
        };
        result = await RequestOustPledgeMember(leader, utf16Packet(0x27, 'Mina'));
        assert.strictEqual(result.ok, true);
        assert.deepStrictEqual(member.sent, []);
        assert.deepStrictEqual(member.others, []);
        calls.length = 0;
        leader.sent.length = 0;
        removeMemberHook = null;
        member.actor = savedMemberActor;

        // RequestGiveNickName guards: short/unterminated packets, positive control, and target disconnect/relog race.
        let nickResult = await RequestGiveNickName(leader, Buffer.from([0x55, 0x00, 0x00]));
        assert.strictEqual(nickResult.code, 'malformed_packet');
        assert.deepStrictEqual(leader.sent, ['failed']);
        leader.sent.length = 0;

        nickResult = await RequestGiveNickName(leader, Buffer.from([0x55, 0x4d, 0x00, 0x00, 0x00, 0x47, 0x00]));
        assert.strictEqual(nickResult.code, 'malformed_packet');
        assert.deepStrictEqual(leader.sent, ['failed']);
        leader.sent.length = 0;

        // Positive control: live leader renames live online member.
        nickResult = await RequestGiveNickName(leader, utf16Packet(0x55, 'Mina', 'Guardian'));
        assert.strictEqual(nickResult.ok, true);
        assert.deepStrictEqual(calls.splice(0), [['title', 1, 2, 'Guardian']]);
        assert.deepStrictEqual(member.sent, ['user:2']);
        assert.deepStrictEqual(member.others, ['char', 'relation']);
        assert.deepStrictEqual(leader.sent, []);
        member.sent.length = 0;
        member.others.length = 0;

        // Target disconnects during async setMemberTitle -> does not throw and does NOT send actionFailed to leader.
        setMemberTitleHook = async () => {
            member.actor = null;
            return { ok: true };
        };
        nickResult = await RequestGiveNickName(leader, utf16Packet(0x55, 'Mina', 'Scout'));
        assert.strictEqual(nickResult.ok, true);
        assert.deepStrictEqual(member.sent, []);
        assert.deepStrictEqual(member.others, []);
        assert.deepStrictEqual(leader.sent, []);
        calls.length = 0;

        // Target switches character during async setMemberTitle -> does not push updates to new actor or fail leader.
        member.actor = savedMemberActor;
        setMemberTitleHook = async () => {
            member.actor = reloggedActor;
            return { ok: true };
        };
        nickResult = await RequestGiveNickName(leader, utf16Packet(0x55, 'Mina', 'Warden'));
        assert.strictEqual(nickResult.ok, true);
        assert.deepStrictEqual(member.sent, []);
        assert.deepStrictEqual(member.others, []);
        assert.deepStrictEqual(leader.sent, []);
        calls.length = 0;

        // DB failure in setMemberTitle sends actionFailed to live leader.
        member.actor = savedMemberActor;
        setMemberTitleHook = async () => { throw new Error('title db failed'); };
        nickResult = await RequestGiveNickName(leader, utf16Packet(0x55, 'Mina', 'Broken'));
        assert.strictEqual(nickResult.code, 'title_failed');
        assert.deepStrictEqual(leader.sent, ['failed']);
        calls.length = 0;
        leader.sent.length = 0;
        setMemberTitleHook = null;

        await new Promise((resolve) => setImmediate(resolve));
        assert.deepStrictEqual(unhandled, [], 'clan async request handlers must not produce unhandled rejections');
    } finally {
        process.off('unhandledRejection', onUnhandled);
    }

    for (const [key, [object, fn]] of Object.entries(stubs)) object[key] = fn;
    World.user = { sessions: original.sessions || [] };
    console.log('test_clan_request_target_lookup: ok');
})().catch((error) => { console.error(error); process.exit(1); });
