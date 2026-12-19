'use strict';
const assert = require('node:assert/strict');
require('../src/Global');
const data = invoke('GameServer/DataCache');
data.init();
const Native = require('../src/GameServer/AfkTrade/NativeBoard');
const { BoardIndex, SELL, BUY } = require('../src/GameServer/AfkTrade/BoardIndex');
const board = new BoardIndex();
const template = id => require('../src/GameServer/Item/ItemTemplateIndex').find(data.items, id);
const afk = { hasOffer: line => line.ownerId !== 777, isBoardReady: () => true, boardIndex: () => board, itemName: id => template(id).template.name,
    offerOf: line => ({ sourceName: 'Onca', itemName: afk.itemName(line.selfId) }) };
const workshops = { boardRecords: () => [] };
const service = require('../src/GameServer/AfkTrade/PlayerBoardService').create({ afk: () => afk, workshops: () => workshops });
const window = require('../src/GameServer/AfkTrade/PlayerBoardWindow').create({
    afk: () => afk, service: () => service, workshops: () => workshops, townOf: () => 'Giran'
});
const handle = Native.create({ window: () => window });
const session = { accountId: 'catalog-test', actor: { fetchId: () => 8, fetchHp: () => 100 }, dataSendToMe: () => {} };
const view = () => session.nativeBoardModel;
const send = (verb, value) => handle(session, ['native-board', verb, String(session.nativeBoardEpoch), String(session.nativeBoardRevision), String(value)]);
const choose = row => send('run', session.nativeBoardActions.findIndex(a => a.command === row.select.command) + 1);
const click = role => {
    const i = session.nativeBoardActions.findIndex(a => a.role === role);
    assert(i >= 0, role);
    return send('run', i + 1);
};
let id = 0;
function offer(selfId, ownerId = 100, town = 'Giran', storeType = SELL) {
    board.put({ id: ++id, kind: 'shop', storeType, ownerId, town, revision: 1,
        lines: [{ lineId: id, selfId, count: 1000, price: id * 15 }] });
}
function snapshot(name, model = view()) {
    const wire = Native.encode({...session}, model);
    assert(wire.startsWith(Native.PREFIX_V4));
    if (process.env.L2_BOARD_FIXTURES) require('node:fs').writeFileSync(require('node:path').join(process.env.L2_BOARD_FIXTURES, name + '.txt'), wire);
}
async function main() {
    for (const item of [80,46,46,902,1864,1666,2511,1060,57]) offer(item);
    offer(46, 8);
    offer(80, 777);
    offer(46, 99, 'Dion');
    offer(46, 99, 'Giran', BUY);
    for (const item of data.items.filter(r => r.template?.kind?.startsWith('Weapon.') && r.selfId !== 80).slice(0, 12)) offer(item.selfId);
    window.open(session);
    await handle(session, ['native-board', 'open', '4']);
    assert.equal(view().screen, 'categories');
    const category = name => view().rows.find(r => r.name === name);
    assert.equal(category('Armor').quantity, '2 offers');
    assert.equal(category('Armor').mode, '1 item');
    assert.equal(category('Weapons').quantity, '13 offers');
    snapshot('categories');
    const detail = { screen: 'detail', title: 'Buy items', itemId: 46, itemName: 'Bronze Helmet',
        message: 'Agree to reserve the goods and payment. Stay at the meeting point until the merchant arrives.',
        details: [['Quantity','1'],['Price each','66,736 a'],['Total','66,736 a'],['Merchant','Onca'],['Town','Giran'],['Class ID',57],['Class','Warsmith'],['Clan','Artisans']],
        actions: [{role:'primary',label:'Agree and wait',command:'board agree'}, {role:'quantity',label:'Set quantity',command:'board quantity'}, {role:'back',label:'Back to market',command:'board list sell Giran 46 -'}] };
    snapshot('confirm',detail);
    snapshot('directions', { ...detail, title: 'Meet the merchant',
        message:'Go to the marked meeting point, then try again. The merchant comes after you agree.',
        details:[['Price','66,736 a each'], ...detail.details.slice(3), ['Radar','Location marked']],
        actions:[{role:'primary',label:'Try again',command:'board answer shop 1 1 46 66736 1'},detail.actions[2]] });
    await choose(category('Weapons'));
    snapshot('products');
    const grade = label => {
        const id = session.nativeBoardActions.findIndex(a => a.role === 'grade' && a.label === label);
        assert(id >= 0, label);
        return send('run', id + 1);
    };
    await grade('A');
    assert.deepEqual(view().rows.map(r => r.itemId), [80]);
    await choose(view().rows[0]);
    await click('back');
    assert.deepEqual(view().rows.map(r => r.itemId), [80]);
    await grade('No-grade');
    assert(view().rows.every(r => template(r.itemId).etc.rank === 'none'));
    await grade('All grades');
    await click('next');
    assert.equal(view().page, 2);
    const names = view().rows.map(r => r.name);
    await choose(view().rows[0]);
    assert.equal(view().screen, 'list');
    await click('back');
    assert.deepEqual(view().rows.map(r => r.name), names);
    assert.equal(view().page, 2);
    await send('search', 'Bronze%20Helmet');
    assert.equal(view().rows.length, 1);
    await choose(view().rows[0]);
    assert.equal(view().rows.length, 2);
    snapshot('compare');
    const life = invoke('GameServer/Bot/Population/BotLifeState');
    const clans = invoke('GameServer/Clan/ClanService');
    const original = [life.cachedState, clans.clanOfMember, service.answer];
    try {
        life.cachedState = () => ({ stats: { classId: 57 } });
        clans.clanOfMember = () => ({ name: 'Artisans' });
        const merchant = { ok: true, ownerId: 100, ownerName: 'Onca', town: 'Giran', selfId: 46, side: SELL };
        service.answer = async () => ({ ...merchant, action: 'locate', shopId: 456,
            loc: {locX:83400, locY:148600, locZ:-3400} });
        const locate = view().rows[0].locate.command;
        await send('run', session.nativeBoardActions.findIndex(a => a.command === locate) + 1);
        assert.equal(view().title, 'Find the shop');
        assert.deepEqual(view().details.at(-1), ['Waypoint','83400,148600,456']);
        snapshot('shop');
        await click('untrack');
        assert(!session.playerBoardWaypoint);
        assert(!view().details.some(d => d[0] === 'Waypoint'));
        const probe = { ...session, nativeBoardOpen: true };
        await window.answer(probe, { selfId: 46, price: 30, locateOnly: true });
        assert.equal(probe.playerBoardWaypoint.shopId, 456);
        service.answer = async () => ({ ok: true, action: 'store_opened', shopId: 456 });
        await window.answer(probe, { selfId: 46 });
        assert(!probe.playerBoardWaypoint);
        assert(!probe.nativeBoardOpen);
        service.answer = async () => ({ ...merchant, action: 'meet', conditional: true, enchant: 7,
            loc: {locX:83400, locY:148600, locZ:-3400} });
        const primary = view().rows[0].primary.command;
        await send('run', session.nativeBoardActions.findIndex(a => a.command === primary) + 1);
        assert.equal(view().screen, 'detail');
        assert.equal(session.playerBoardWaypoint.x, 83400);
        assert.equal(view().itemName, '+7 Bronze Helmet');
        assert.deepEqual(view().details.slice(-4,-1), detail.details.slice(-3));
        service.answer = async () => ({ ...merchant, action: 'confirm_trade', amount: 1, price: 66736, total: 66736 });
        await click('primary');
        assert.deepEqual(view().details.slice(0,-1), detail.details);
        await click('back');
        assert.equal(view().screen, 'list');
        await click('untrack');
        assert(!session.playerBoardWaypoint);
    } finally {
        [life.cachedState, clans.clanOfMember, service.answer] = original;
    }
    await click('back');
    assert.equal(view().title, 'Search results');
    await click('back');
    assert.equal(view().screen, 'categories');
    await send('town', 0);
    assert.equal(category('Armor').quantity, '3 offers');
    await send('type', 'meeting');
    assert.equal(view().rows.length, 0);
    await send('type', 'shop');
    assert.equal(category('Armor').quantity, '3 offers');
    await click('buy');
    assert.equal(category('Armor').quantity, '1 offer');
    await click('workshop');
    assert.equal(view().rows.length, 0);
    console.log('PASS V4 lot counts, visibility, filtering, paging and return from comparison');
}
main().catch(e => { console.error(e); process.exitCode = 1; });
