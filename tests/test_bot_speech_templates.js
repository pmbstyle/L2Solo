const assert = require('assert');
const fs = require('fs');
const path = require('path');
const { Worker } = require('worker_threads');
const espree = require('espree');
require('../src/Global');
const Speech = invoke('GameServer/Bot/AI/BotSpeechTemplates');
const BotAI = invoke('GameServer/Bot/BotAI');
const TownChatter = invoke('GameServer/Bot/AI/TownChatter');
const Budget = invoke('GameServer/Bot/AI/BotChatterBudget');

const values = { item: 'Sword of Revolution', seller: 'Graham', count: 0 };
const purchased = Speech.lines('town.npc-gear-purchased', values);
assert(purchased.length >= 3);
assert(purchased.every(text => text.includes(values.item) && !/Upgrade found|equipped|secured/.test(text)),
    'purchase chatter should sound conversational and must not assert an unconfirmed equip');
assert(Speech.lines('town.supply-purchased', values).some(text => text.includes('0')),
    'zero is a valid supplied value, not a missing placeholder');
assert.deepStrictEqual(Speech.lines('town.npc-gear-purchased'), [], 'missing item data must not leak template tokens');
assert.deepStrictEqual(Speech.lines('missing-key'), []);
assert(Speech.lines('town.supply-return.ready').every(text => !/delivered|complete/i.test(text)),
    'arriving at camp is not the same as transferring supplies');

// Validate production call sites against the catalogue, including alternate
// failure branches. A typo or omitted argument otherwise silently loses chat.
const files = [
    'AI/States/ShoppingState.js', 'AI/States/GettingBuffedState.js', 'AI/States/HuntingState.js',
    'AI/States/RestingState.js', 'AI/BotTownTravel.js', 'AI/BotConversation.js',
    'Population/BotGlobalChat.js', 'BotAI.js'
];
let checked = 0;
for (const file of files) {
    const tree = espree.parse(fs.readFileSync(`src/GameServer/Bot/${file}`, 'utf8'), { ecmaVersion: 'latest' });
    const walk = (node) => {
        if (!node || typeof node !== 'object') return;
        if (node.type === 'CallExpression' && node.callee.type === 'MemberExpression' &&
            node.callee.object.name === 'Speech' && node.arguments[0]?.type === 'Literal') {
            const key = node.arguments[0].value;
            assert(Object.hasOwn(Speech.catalog, key), `${file}: unknown speech key ${key}`);
            const supplied = new Set((node.arguments[1]?.properties || []).map(property => property.key.name));
            const flags = new Set((node.arguments[2]?.properties || []).map(property => property.key.name));
            for (const variant of Speech.catalog[key]) {
                if (typeof variant !== 'string') assert(flags.has(variant.when), `${key}: missing condition ${variant.when}`);
                for (const text of typeof variant === 'string' ? [variant] : [variant.yes, variant.no]) {
                    for (const match of text.matchAll(/\{(\w+)\}/g)) assert(supplied.has(match[1]), `${key}: missing ${match[1]}`);
                }
            }
            checked++;
        }
        for (const value of Object.values(node)) {
            if (Array.isArray(value)) value.forEach(walk);
            else if (value && typeof value === 'object') walk(value);
        }
    }
    walk(tree);
}
assert(checked >= 60);
assert(BotAI.getRandomPhrase('foundTarget', 'Keltir').includes('Keltir'));
assert(BotAI.getRandomPhrase('victory'));

Budget.reset();
const messages = [];
const solo = { actor: { fetchId: () => 21 } };
const ai = { say(_session, text) { messages.push(text); } };
assert(TownChatter.say(solo, ai, 'npc-gear-purchased', purchased, { now: 100000 }));
assert(!TownChatter.say(solo, ai, 'npc-gear-purchased', purchased, { now: 100001 }));
assert.strictEqual(messages.length, 1, 'external templates must retain the existing topic cooldown');
assert(purchased.includes(messages[0]));
Budget.reset();

(async () => {
    const workerRes = await new Promise((resolve, reject) => {
        const w = new Worker(`
            const assert = require('assert');
            const path = require('path');
            const { parentPort, workerData } = require('worker_threads');
            const root = workerData.root;
            const addon = require(path.join(root, 'src/NativeAddon')).createRequiredLoader([])();
            const SpeechMod = require(path.join(root, 'src/GameServer/Bot/AI/BotSpeechTemplates'));
            const ShopPlaces = require(path.join(root, 'src/GameServer/Bot/Economy/ShopPlaces'));
            const WeaponCompat = require(path.join(root, 'src/GameServer/Bot/AI/BotWeaponCompatibility'));
            const EconomicTrip = require(path.join(root, 'src/GameServer/Bot/Economy/EconomicTrip'));

            // Positive and negative controls across all l2-bot-ops-core submodules inside a clean worker thread.
            assert.equal(SpeechMod.lines('missing-key').length, 0);
            assert.ok(SpeechMod.lines('town.npc-gear-purchased', { item: 'Elven Sword', seller: 'Graham' }).length >= 3);
            assert.equal(ShopPlaces.hasPlaza('Giran'), true);
            assert.equal(ShopPlaces.hasPlaza('Nowhere'), false);
            assert.equal(WeaponCompat.isCasterRole('mage', 12), true);
            assert.equal(WeaponCompat.isCasterRole('dps', 1), false);
            assert.equal(EconomicTrip.read(null, 'Giran').known, false);
            assert.equal(addon.botRolesInferRole(12, null, null), 'mage');
            assert.equal(addon.botRolesInferRole(null, null, null), 'dps');
            assert.equal(addon.botRolesIsRangedActor(12, null, null), true);
            assert.equal(addon.botRolesIsRangedActor(1, null, null), false);
            assert.equal(addon.botTownPathTowns().length, 6);
            assert.equal(addon.botNpcApproachNormalizedHeading(65536), 0);
            assert.equal(
                addon.botNpcApproachWithinReach({ locX: Number.NaN, locY: 0, locZ: 0 }, { locX: 0, locY: 0, locZ: 0 }, 300, 64),
                false,
                'NaN coordinates must never pass within_reach'
            );
            assert.equal(
                addon.botNpcApproachLosSamples({ locX: Number.NaN, locY: 0, locZ: 0 }, { locX: 0, locY: 0, locZ: 0 }),
                null,
                'NaN coordinates must return null LOS samples'
            );
            assert.equal(addon.botRoutesCatalog().length, 12);
            const budget = new addon.BotInferenceBudgetNative();
            assert.equal(budget.bucketCount(), 0);
            // Regression: monotonic seqId across resetAll and full inFlight cleanup across resetBot.
            const gCfg = { maxConcurrentRequests: 4, maxTokens: 1000 };
            const r1 = budget.reserve(10, { now: 1000, pumpNow: 1000, estimatedPromptTokens: 100, maxCompletionTokens: 50 }, gCfg);
            budget.resetAll();
            const r2 = budget.reserve(20, { now: 2000, pumpNow: 2000, estimatedPromptTokens: 500, maxCompletionTokens: 200 }, gCfg);
            assert.notEqual(r1.outcome.reservation.seqId, r2.outcome.reservation.seqId);
            assert.equal(budget.settle(r1.outcome.reservation.seqId, { promptTokens: 1, completionTokens: 1 }, 2000, gCfg).settled, false);
            assert.equal(budget.globalStatus(2000, 2000, gCfg).status.inFlight, 1);
            budget.resetAll();
            budget.reserve(10, { now: 1000, pumpNow: 1000, estimatedPromptTokens: 100, maxCompletionTokens: 50 }, gCfg);
            budget.reserve(10, { now: 70000, pumpNow: 70000, estimatedPromptTokens: 999999, maxCompletionTokens: 50 }, gCfg);
            budget.resetBot(10, 70000, gCfg);
            assert.equal(budget.globalStatus(70000, 70000, gCfg).status.inFlight, 0, 'resetBot must release orphaned global inFlight slots');
            // Regression: extreme Int32Array coordinates in ShopPlaces.initTown must not overflow.
            const reg = addon.botShopPlacesCreate();
            reg.initTown('Giran', new Int32Array([-2147483648, -2147483648, 0, 2147483647, 2147483647, 0]));
            assert.equal(reg.places('Giran').length, 2);
            const stores = addon.botMerchantBuildStores({
                costRate: 1.05,
                supplierClasses: [54, 55, 56, 57],
                spoilerClasses: [54, 55],
                traderGrades: { Giran: ['d', 'c'] }
            });
            assert.equal(stores.length, 45);

            // Worker purity check: zero forbidden server modules loaded.
            const forbidden = Object.keys(require.cache).filter((f) => /[\\\\/]src[\\\\/](Database\\.js$|Global\\.js$|GameServer[\\\\/](World[\\\\/]World\\.js$|Bot[\\\\/]BotManager\\.js$|Network[\\\\/]))/.test(f));
            assert.deepEqual(forbidden, [], 'worker-safe bot-ops modules must load zero forbidden modules');
            parentPort.postMessage({ ok: true });
        `, { eval: true, workerData: { root: path.resolve(__dirname, '..') } });
        w.on('message', resolve);
        w.on('error', reject);
        w.on('exit', (code) => { if (code !== 0) reject(new Error(`BotOps worker exited ${code}`)); });
    });
    assert.strictEqual(workerRes.ok, true);
    console.log(`Speech catalogue checks passed (${checked} production references)`);
})().catch((err) => {
    console.error(err);
    process.exit(1);
});
