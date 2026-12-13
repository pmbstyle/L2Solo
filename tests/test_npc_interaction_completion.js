const assert = require('assert');

require('../src/Global');

const NpcTalk = invoke('GameServer/World/Generics/NpcTalk');
const NpcTalkResponse = invoke('GameServer/World/Generics/NpcTalkResponse');

const packets = [];
const session = {
    dataSendToMe(packet) {
        packets.push(packet);
    }
};
const npc = {
    fetchSelfId: () => 7004,
    fetchId: () => 123456,
    fetchName: () => 'Test Quest NPC'
};

NpcTalk(session, npc);

assert.strictEqual(packets[0][0], 0x0f, 'NPC interaction should open an HTML window');
assert.strictEqual(packets[1][0], 0x25, 'NPC interaction should terminate with ActionFailed so the selected NPC cannot leave movement blocked');

const bypassPackets = [];
const bypassSession = {
    actor: { fetchId: () => 2201001, fetchName: () => 'headless-char-html' },
    dataSendToMe(packet) {
        bypassPackets.push(packet);
    }
};
NpcTalkResponse(bypassSession, { link: 'html 7004' });

assert.strictEqual(bypassPackets[0][0], 0x0f, 'NPC HTML bypass should open its requested page');
assert.strictEqual(bypassPackets[1][0], 0x25, 'NPC HTML bypass should also terminate the interaction');

// Positive control for legitimate nested Html subdirectory pages.
bypassPackets.length = 0;
NpcTalkResponse(bypassSession, { link: 'html Admin/teleport' });
assert.strictEqual(bypassPackets[0][0], 0x0f, 'legitimate nested Html page inside data/Html must still open');
assert.strictEqual(bypassPackets[1][0], 0x25, 'legitimate nested Html page must still emit ActionFailed');

// Negative guards for path traversal in `html` links (TON14/L2Solo#96).
for (const traversalLink of [
    'html ../Html/126',
    'html ../Html/7004',
    'html ..\\Html\\7004',
    'html /etc/passwd',
    'html Admin/../../Html/7004',
    'html ./7004',
    'html 7004.html'
]) {
    bypassPackets.length = 0;
    NpcTalkResponse(bypassSession, { link: traversalLink });
    assert.strictEqual(bypassPackets.length, 0, `path traversal HTML link must be rejected: ${traversalLink}`);
}

// Negative guards for arbitrary src/ module invocation via bypass command names (TON14/L2Solo#96).
const savedInvoke = global.invoke;
const invokedModules = [];
global.invoke = (moduleName) => {
    invokedModules.push(moduleName);
    return savedInvoke(moduleName);
};
try {
    for (const evilCommand of [
        '../../World',
        '../NpcTalk',
        '..\\NpcTalk',
        './SellJunk',
        'AdminShop/../SellJunk',
        'NonExistentBypass'
    ]) {
        invokedModules.length = 0;
        bypassPackets.length = 0;
        NpcTalkResponse(bypassSession, { link: `${evilCommand} arg1` });
        assert.strictEqual(
            invokedModules.some((mod) => mod.startsWith('GameServer/World/Generics/NpcBypasses/')),
            false,
            `disallowed bypass command must never call invoke(): ${evilCommand}`
        );
        assert.strictEqual(bypassPackets.length, 0, `disallowed bypass command must emit no packets: ${evilCommand}`);
    }

    // Positive control on the same fixture: allowlisted bypass command still dispatches.
    invokedModules.length = 0;
    NpcTalkResponse(bypassSession, { link: 'ui-test' });
    assert.strictEqual(
        invokedModules.includes('GameServer/World/Generics/NpcBypasses/UiTest'),
        true,
        'positive control: allowlisted bypass command must still invoke its NpcBypasses handler'
    );
    assert(bypassPackets.length > 0, 'positive control: allowlisted bypass command must still produce responses');
} finally {
    global.invoke = savedInvoke;
}

// HtmlLink (0x21) packet guard: ignore packets with missing actor, leaving session, or truncated payload,
// while valid packets on the same fixture still open allowed HTML.
const HtmlLink = invoke('GameServer/Network/Request/HtmlLink');
const packetForLink = (text) => Buffer.concat([Buffer.from([0x21]), Buffer.from(`${text}\0`, 'utf16le')]);

bypassPackets.length = 0;
HtmlLink({ dataSendToMe(p) { bypassPackets.push(p); } }, packetForLink('html 7004'));
HtmlLink({ ...bypassSession, characterLeaving: true }, packetForLink('html 7004'));
HtmlLink(bypassSession, Buffer.from([0x21]));
assert.strictEqual(bypassPackets.length, 0, 'HtmlLink must reject missing actor, leaving session, or truncated payload');

bypassPackets.length = 0;
HtmlLink(bypassSession, packetForLink('html 7004'));
assert.strictEqual(bypassPackets[0][0], 0x0f, 'positive control: valid HtmlLink packet must open allowed HTML');
assert.strictEqual(bypassPackets[1][0], 0x25, 'positive control: valid HtmlLink packet must send ActionFailed');

console.log('test_npc_interaction_completion: ok');
