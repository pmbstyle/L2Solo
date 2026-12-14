const assert = require('assert');

require('../src/Global');

const World = invoke('GameServer/World/World');
const BotManager = invoke('GameServer/Bot/BotManager');
const LifeState = invoke('GameServer/Bot/Population/BotLifeState');
const ReceivePacket = invoke('Packet/Receive');

function decode(packet) {
    const received = new ReceivePacket(packet);
    received.readD().readD().readS().readS();
    return { kind: received.data[1], text: received.data[3] };
}

async function main() {
    const originalFindSessionByName = BotManager.findSessionByName;
    const originalSessions = BotManager.sessions;
    const originalFindByName = LifeState.findByName;
    const originalEveryState = LifeState.everyState;
    const packets = [];
    const player = {
        actor: { fetchId: () => 9910, fetchName: () => 'NameTester' },
        dataSendToMe(packet) { packets.push(packet); }
    };
    try {
        BotManager.sessions = [{ actor: { fetchName: () => 'FennaHaven' } }];
        BotManager.findSessionByName = () => null;
        LifeState.findByName = async () => null;
        LifeState.everyState = () => [{ name: 'EloraHaven' }];

        const handled = await World.messageBotByName(player, player.actor, 'FenaHaven', 'hello', 'client_tell');
        assert.strictEqual(handled, false);
        const reply = decode(packets[0]);
        assert.strictEqual(reply.kind, 0);
        assert.match(reply.text, /Did you mean "FennaHaven"/i);
    } finally {
        BotManager.findSessionByName = originalFindSessionByName;
        BotManager.sessions = originalSessions;
        LifeState.findByName = originalFindByName;
        LifeState.everyState = originalEveryState;
    }
    const { Worker } = require('node:worker_threads');
    const path = require('node:path');
    const workerRes = await new Promise((resolve, reject) => {
        const w = new Worker(`
            const assert = require('node:assert/strict');
            const path = require('node:path');
            const { parentPort, workerData } = require('node:worker_threads');
            const root = workerData.root;
            const SpotRisk = require(path.join(root, 'src', 'GameServer', 'Bot', 'Population', 'SpotRiskPolicy'));
            const NameGen = require(path.join(root, 'src', 'GameServer', 'Bot', 'Population', 'BotNameGenerator'));
            const CompactBytes = require(path.join(root, 'src', 'GameServer', 'Bot', 'Economy', 'CompactBytes'));
            const EquipCompat = require(path.join(root, 'src', 'GameServer', 'Bot', 'AI', 'BotEquipmentCompatibility'));
            const GearHints = require(path.join(root, 'src', 'GameServer', 'Bot', 'AI', 'GearSkillHints'));
            const NativeAddon = require(path.join(root, 'src', 'NativeAddon'));
            const addon = NativeAddon.requireAddon(['botEquipCompatProfileFor', 'botGearHintsForCharacter', 'botPricePhi', 'botPriceSaleOutcome', 'botPriceChooseAsk', 'botPricePrepareAskGrid']);

            // SpotRiskPolicy positive/negative, NaN backoff sorting safety, and bad timestamp parity.
            const p = SpotRisk.recordResolve({}, { spotId: 'spot_a', fights: 2, wins: 0, deaths: 2, timestamp: 1000 });
            assert.equal(SpotRisk.deathPressure({ stats: { spotRisk: p } }, 'spot_a').reason, 'death_pressure');
            assert.equal(SpotRisk.deathPressure({ stats: { spotRisk: p } }, 'spot_b'), null);
            const withNaN = SpotRisk.withBackoff({ stats: { stepCount: 10, spotBackoffs: [{ spotId: 'bad', untilStep: Number.NaN }] } }, { spotId: 'spot_a', reason: 'death_pressure' }, 1000);
            assert.ok(withNaN.stats.spotBackoffs.some((b) => b.spotId === 'spot_a'));
            const badTs = SpotRisk.withBackoff({ stats: { stepCount: 10 } }, { spotId: 'spot_a', startedAt: 'bad' }, 5000);
            assert.ok(Number.isNaN(badTs.stats.spotBackoffs[0].startedAt));

            // BotNameGenerator deterministic & explicit null negative control.
            const n1 = NameGen.nameFor(42, { classId: 12, race: 0, role: 'mage' });
            assert.equal(n1, NameGen.nameFor(42, { classId: 12, race: 0, role: 'mage' }));
            assert.match(n1, /^[A-Za-z0-9]{4,16}$/);
            assert.equal(NameGen.resolveCategory(null), null);

            // CompactBytes round-trip + double ToNumber coercion + lone surrogate & non-canonical base64 rejection.
            const cw = CompactBytes.writer();
            cw.uint(300); cw.signed(-77); cw.number(1.5); cw.text('Giran'); cw.double(null); cw.double('42');
            const r = CompactBytes.reader(cw.finish());
            assert.equal(r.uint(), 300);
            assert.equal(r.signed(), -77);
            assert.equal(r.number(), 1.5);
            assert.equal(r.text(), 'Giran');
            assert.equal(r.double(), 0);
            assert.equal(r.double(), 42);
            assert.equal(r.done(), true);
            assert.throws(() => CompactBytes.writer().text('\\uD800'), /compact text/);
            assert.equal(CompactBytes.fromBase64('AAC=', 2), null);
            assert.equal(CompactBytes.fromBase64('AA==', Number.NaN), null);
            assert.deepEqual(Array.from(CompactBytes.fromBase64('AAE=', 2)), [0, 1]);

            // EquipCompat / GearHints / PriceDecision direct native checks + FFI boundary safety.
            assert.equal(EquipCompat.profileFor(null, 50).weaponHint, 'one_handed_blunt');
            assert.equal(Object.is(EquipCompat.baseClassId(-0), -0), true);
            assert.equal(GearHints.gradeForLevel(40).rank, 'c');
            assert.equal(addon.botGearHintsForCharacter(12, 0, 'mage').tier, 'starter_nuker');
            assert.equal(addon.botGearHintsForCharacter(12, -5, 'mage').tier, 's_grade_nuker');
            const cont = SpotRisk.withBackoff(
                { stats: { stepCount: 10, spotBackoffs: [{ spotId: 's1', untilStep: 50, startedAt: 0, attempts: 2 }] } },
                { spotId: 's1', startedAt: 0 },
                5000
            );
            assert.equal(cont.stats.spotBackoffs[0].attempts, 2, 'zero/omitted startedAt must preserve continuing episode');
            assert.equal(cont.stats.spotBackoffs[0].untilStep, 130);
            assert.ok(Math.abs(addon.botPricePhi(0) - 0.5) < 1e-6);
            assert.equal(addon.botPriceSaleOutcome(10, 5, 5, 0, 100, 10, 0, 0).sold, 5);
            assert.equal(addon.botPriceSaleOutcome(Number.NaN, 5, 5, 0, 100, 10, 0, 0).known, false);
            const empty = new Float64Array(0);
            assert.throws(
                () => addon.botPriceChooseAsk(
                    Math.log(100), 0.1, 10, 10, 0, Infinity, true, 5, 0, false, false,
                    0.01, 0.5, 0.5, 1, 0, empty, empty, 0, empty,
                    new Float64Array([1, 1, 0, 1, 1, 1e20]),
                    new Float64Array([0.1, 100, 10, 10, 10, 1, 0]),
                    () => 0.5
                ),
                /truncated packed ask grid entries/
            );
            assert.throws(
                () => addon.botPricePrepareAskGrid(
                    Math.log(100), 0.1, 10, 10, 0, Infinity, true, 5, 0, false, false,
                    0.01, 0.5, 0.5, empty, empty, 1000
                ),
                /exceeds ask grid size/
            );
            const nanDemandRes = addon.botPricePrepareAskGrid(
                Math.log(100), 0.1, 10, 10, 0, Infinity, true, 5, 0, false, false,
                0.01, 0.5, 0.5, empty, new Float64Array([Number.NaN, 0, 5, 0, 0, 0, 0]), 1
            );
            assert.equal(nanDemandRes.packed.length, 0, 'NaN price index must be ignored');

            // Worker purity check: zero forbidden server modules loaded.
            const forbidden = Object.keys(require.cache).filter((f) => /[\\\\/]src[\\\\/](Database\\.js$|Global\\.js$|GameServer[\\\\/](World[\\\\/]World\\.js$|Bot[\\\\/]BotManager\\.js$|Network[\\\\/]))/.test(f));
            assert.deepEqual(forbidden, [], 'worker-safe bot-policy modules must load zero forbidden modules');
            parentPort.postMessage({ ok: true });
        `, { eval: true, workerData: { root: path.resolve(__dirname, '..') } });
        w.on('message', resolve);
        w.on('error', reject);
        w.on('exit', (code) => { if (code !== 0) reject(new Error(`BotPolicy worker exited ${code}`)); });
    });
    assert.strictEqual(workerRes.ok, true);

    // PriceDecision regression checks: custom askGrid external source, mutated entries, and lazy standing atPrice.
    const PriceDecision = invoke('GameServer/Bot/Economy/PriceDecision');
    const belief = { mu: Math.log(1000), sigma: 0.1 };
    const trader = { wait: 0.01, assertiveness: 0.5, caution: 0.5, understanding: 0.3 };
    let atPriceCalls = 0;
    const spyMarket = {
        known: false, buyback: 100, keepValue: 100, ownTrip: 0, units: 5,
        applicableUnits: 5, delayHours: 1, rivals: [],
        demand: { alternatives: [{ delayHours: 1, atPrice: () => { atPriceCalls++; return { applicableUnits: 5 }; } }] }
    };
    const unknownAsk = PriceDecision.chooseAsk(belief, spyMarket, trader, ['k'], 500);
    assert.strictEqual(unknownAsk.known, false);
    assert.strictEqual(atPriceCalls, 0, 'unknown market must not invoke atPrice(current)');

    const extSrc = { origin: 'external_custom', authority: { revision: 777 } };
    const customGrid = {
        width: 0.1, reference: 1000, npcValue: 100, keep: 100, keepValue: 100, known: true, hasDemandMeta: true,
        entries: [{ price: 900, rawUtility: 900, demands: [{ source: extSrc, applicableUnits: 5, willingUnits: 5, delayHours: 0, netDemand: 5, discount: 1 }] }]
    };
    const customRes = PriceDecision.chooseAsk(belief, { ...spyMarket, known: true, demand: { alternatives: [] } }, trader, ['k'], 0, customGrid);
    assert.strictEqual(customRes.price, 900);
    assert.strictEqual(customRes.demandOrigin, 'external_custom');
    assert.strictEqual(customRes.demandRevision, 777);

    const prepared = PriceDecision.prepareAskGrid(belief, { ...spyMarket, known: true, demand: { applicableUnits: 5, delayHours: 1 } }, trader);
    prepared.entries = [{ price: 777, rawUtility: 777, demands: [{ source: extSrc, applicableUnits: 5, willingUnits: 5, delayHours: 0, netDemand: 5, discount: 1 }] }];
    const mutatedRes = PriceDecision.chooseAsk(belief, { ...spyMarket, known: true, demand: { applicableUnits: 5, delayHours: 1 } }, trader, ['k'], 0, prepared);
    assert.strictEqual(mutatedRes.price, 777, 'mutated askGrid.entries must be honored by chooseAsk');
    console.log('Bot name suggestion checks passed');
}

main().catch((error) => {
    console.error(error);
    process.exitCode = 1;
});
