const assert = require('assert');
const http = require('http');
const { once } = require('events');
const { mock } = require('node:test');
const { setImmediate: flushTasks } = require('node:timers/promises');
const { runInNewContext } = require('node:vm');
require('../src/Global');
const Observer = invoke('WorldObserver/WorldObserverServer');
const ClanService = invoke('GameServer/Clan/ClanService');
const SiegeRuntime = require('../src/GameServer/Siege/Runtime');
const { CastleSiege } = require('../src/GameServer/Siege/CastleSiege');
const { CASTLES, freshBattle } = require('../src/GameServer/Siege/Rules');

async function verifySieges(origin) {
    const endpoint = `${origin}/observer/api/sieges`;
    const read = async () => {
        const response = await fetch(endpoint);
        assert.strictEqual(response.status, 200);
        assert.strictEqual(response.headers.get('cache-control'), 'no-store');
        return response.json();
    };
    const disabled = await read();
    assert.strictEqual(disabled.enabled, false);
    assert.deepStrictEqual(disabled.castles, []);
    const post = await fetch(endpoint, { method: 'POST' });
    assert.strictEqual(post.status, 405);
    assert.strictEqual(post.headers.get('allow'), 'GET');

    const now = Date.now();
    const config = { applicationLead: 60000, interval: 45000 };
    const clans = new Map([[10, 'Keepers'], [11, 'Vanguard'], [12, 'Allies'], [13, 'Applicants'], [14, 'OtherCastle']]);
    const runtime = { castleFor: id => id === 14 ? 3 : 0 };
    const sieges = new Map(CASTLES.map(castle => {
        const startsAt = now + castle.id * 120000;
        const state = { startsAt, endsAt: startsAt + 60000, owner: 0, registrations: {}, battle: null };
        if (castle.id === 2) Object.assign(state, {
            startsAt: now - 30000, endsAt: now + 30000, owner: 10,
            registrations: { 11: 'attacker', 12: 'defender', 13: 'pending', 14: 'attacker', 15: 'attacker' },
            battle: freshBattle(10), residence: { tax: 12, treasury: 6400 }
        });
        if (castle.id === 3) state.owner = 14;
        const siege = new CastleSiege(castle, null, { loadCastleSiege: () => state }, config, () => now, runtime);
        return [castle.id, siege];
    }));
    const lookupSiege = mock.method(SiegeRuntime, 'battlefield', id => sieges.get(id));
    const taxIncome = mock.method(SiegeRuntime, 'taxIncome24h', () => [{ castleId: 2, amount: 1280 }]);
    const lookupClan = mock.method(ClanService, 'findById', id => clans.has(id) ? { id, name: clans.get(id) } : null);
    try {
        const data = await read();
        assert.strictEqual(data.enabled, true);
        assert(Number.isFinite(data.serverTime));
        assert.deepStrictEqual(data.castles.map(castle => castle.id), [2, 1, 3, 4, 5, 6, 7]);
        assert.deepStrictEqual(data.castles[0], {
            id: 2, name: 'Dion', startsAt: now - 30000, endsAt: now + 30000, nextSiegeAt: now + 105000,
            active: true, registrationOpen: false,
            owner: { id: 10, name: 'Keepers' }, taxRate: 12, treasury: 6400, taxIncome24h: 1280, registrations: [
                { id: 11, name: 'Vanguard', side: 'attacker' }, { id: 12, name: 'Allies', side: 'defender' },
                { id: 13, name: 'Applicants', side: 'pending' }, { id: 10, name: 'Keepers', side: 'defender' }
            ]
        });
        assert.strictEqual(data.castles[1].owner, null);
        assert.strictEqual(data.castles[1].taxRate, 0);
        assert.strictEqual(data.castles[1].treasury, 0);
        assert.strictEqual(data.castles[1].taxIncome24h, 0);
        assert.strictEqual(data.castles[1].registrationOpen, true);
        assert.strictEqual(data.castles[1].nextSiegeAt, data.castles[1].startsAt);
        assert.deepStrictEqual(data.castles[1].registrations, []);

        const { state } = sieges.get(2);
        state.owner = 11;
        state.battle.formerOwners.push(10);
        const afterCapture = await read();
        const captured = afterCapture.castles[0];
        assert.strictEqual(captured.owner.id, 11);
        assert.deepStrictEqual(Object.fromEntries(captured.registrations.map(clan => [clan.id, clan.side])), {
            10: 'attacker', 11: 'defender', 12: 'attacker', 13: 'pending'
        });
        return afterCapture;
    } finally {
        lookupClan.mock.restore();
        lookupSiege.mock.restore();
        taxIncome.mock.restore();
    }
}

async function verifySiegePage(origin, data) {
    const script = await fetch(`${origin}/observer/castleSieges.js`);
    assert.strictEqual(script.status, 200);
    const message = { textContent: '' };
    const list = { innerHTML: '', querySelectorAll: () => [] };
    const host = { hidden: true, querySelector: key => key === '[data-siege-list]' ? list : message };
    const window = {
        WorldObserverFormat: require('../src/WorldObserver/public/format'),
        WorldObserverSpaRouter: require('../src/WorldObserver/public/spaRouter')
    };
    let elapsed = 0, tick, timeout, attempts = 0;
    runInNewContext(await script.text(), {
        observerText: require('../src/WorldObserver/public/i18n').text,
        window, document: { hidden: false }, performance: { now: () => elapsed }, AbortController,
        setTimeout(callback) { timeout = callback; return callback; },
        clearTimeout(callback) { if (timeout === callback) timeout = null; },
        setInterval(callback) { tick = callback; return callback; },
        async fetch(url, { signal }) {
            assert.strictEqual(url, '/observer/api/sieges');
            attempts += 1;
            if (attempts === 1) return new Promise((resolve, reject) => {
                signal.addEventListener('abort', () => reject(signal.reason), { once: true });
            });
            return { ok: true, json: async () => data };
        }
    });
    window.WorldObserverCastleSieges.create(host).show(true);
    assert.strictEqual(attempts, 1);
    timeout();
    await flushTasks();
    assert.match(message.textContent, /Retrying/);
    elapsed = 30000;
    tick();
    await flushTasks();
    assert.strictEqual(attempts, 2);
    assert.strictEqual(message.textContent, '');
    assert.strictEqual(timeout, null);
    const [active] = data.castles;
    assert.match(list.innerHTML, new RegExp(`Siege ends in[\\s\\S]*data-siege-deadline="${active.endsAt}"`));
    assert.match(list.innerHTML, new RegExp(`Next siege in[\\s\\S]*data-siege-deadline="${active.nextSiegeAt}"`));
    assert.match(list.innerHTML, /Unapproved defender requests<\/h3><ul><li><a [^>]+>Applicants<\/a>/);
    assert.match(list.innerHTML, /Treasury<\/dt><dd>6,400 Adena/);
    assert.match(list.innerHTML, /Tax income \(24h\)<\/dt><dd>1,280 Adena/);
}

(async () => {
    const server = http.createServer(Observer.route);
    server.listen(0, '127.0.0.1');
    await once(server, 'listening');
    const origin = `http://127.0.0.1:${server.address().port}`;
    try {
        await Promise.all(['/observer/overview', '/observer/characters?kind=services', '/observer/parties?q=Leader', '/observer/dungeons/cruma_tower', '/observer/actors/player/7', '/observer/rankings', '/observer/raid-bosses', '/observer/sieges', '/observer/sieges/'].map(async route => {
            const response = await fetch(origin + route);
            assert.strictEqual(response.status, 200, `${route} must support direct visits and reload`);
            const html = await response.text();
            assert(html.includes('/observer/appShell.js'));
            assert(html.includes('/observer/appearance.js'));
            if (route.startsWith('/observer/sieges')) assert(html.includes('/observer/castleSieges.js'));
        }));
        const sieges = await verifySieges(origin);
        await verifySiegePage(origin, sieges);
        const map = await fetch(origin + '/observer/map-tiles/20_20.webp');
        assert.strictEqual(map.status, 200);
        assert.strictEqual(map.headers.get('content-type'), 'image/webp');
        const bytes = Buffer.from(await map.arrayBuffer());
        assert.strictEqual(bytes.toString('ascii', 8, 12), 'WEBP');
        for (const [id, file] of [[1869, 'etc_lump_gray_i00.png'], [2133, 'etc_bead_red_i00.png'],
            [2389, 'armor_t75_l_i00.png'], [6592, 'weapon_angel_slayer_i01.png']]) {
            const detail = await fetch(`${origin}/observer/api/knowledge/items/${id}`);
            assert.strictEqual(detail.status, 200);
            const { iconUrl } = await detail.json();
            assert.strictEqual(iconUrl, `/observer/item-icons/${file}`, `item ${id} must resolve its C4 texture`);
            const texture = await fetch(origin + iconUrl);
            assert.strictEqual(texture.status, 200);
            assert.strictEqual(texture.headers.get('content-type'), 'image/png');
            assert.strictEqual(Buffer.from(await texture.arrayBuffer()).toString('ascii', 1, 4), 'PNG');
        }
        for (const [route, script] of [['/observer/market', 'market.js'], ['/observer/database/items/71', 'knowledge-base.js']]) {
            const response = await fetch(origin + route);
            assert.strictEqual(response.status, 200);
            const html = await response.text();
            assert(html.includes(script));
            assert(html.includes('/observer/appShell.js'));
            assert(html.includes('/observer/format.js'), `${route} must load the shared formatter`);
        }
        const index = await (await fetch(origin + '/observer/overview')).text();
        assert(index.includes('/observer/format.js'), 'the overview page must load the shared formatter');
        const shared = await fetch(origin + '/observer/format.js');
        assert.strictEqual(shared.status, 200);
        assert(shared.headers.get('content-type').startsWith('application/javascript'));
        assert((await shared.text()).includes('WorldObserverFormat'));
        assert.strictEqual((await fetch(origin + '/observer/unknown-section')).status, 404);
        console.log('Observer application HTTP routes: direct visits, shared appearance/navigation and local WebP assets passed');
    } finally { await new Promise(resolve => server.close(resolve)); }
})().catch(error => { console.error(error); process.exitCode = 1; });
