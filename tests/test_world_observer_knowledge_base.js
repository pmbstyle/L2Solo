const assert = require('assert');
const { useRate } = require('./helpers/progressionRate');
const fs = require('fs');
const path = require('path');

require('../src/Global');

const ProgressionRates = invoke('GameServer/ProgressionRates');
const { createKnowledgeBaseService, itemCategory, npcCombatTraits, playerFacingItem, spawnMapPoints } = require('../src/WorldObserver/KnowledgeBaseService');
const { createExportedCatalogue } = require('../src/GameServer/Knowledge/ExportedCatalogueAdapter');
const { create } = require('../src/GameServer/Knowledge/GameDataCatalogue');
const DataCache = invoke('GameServer/DataCache'), NativeRecipes = require('../src/GameServer/Items/C4RecipeItems');
const beforeNative = { items: DataCache.items, npcs: DataCache.npcs, spawns: DataCache.npcSpawns, recipes: NativeRecipes.loadedSource() };
let ownedExport, sharedExport, npcReads = 0;

const previousPreset = process.env.L2NODE_PROGRESSION_RATE;
const dataDir = path.join(__dirname, '..', 'data', 'KnowledgeBase');
const service = createKnowledgeBaseService({
    dataDir,
    progressionRates: ProgressionRates,
    iconFor: (item, id) => ({ url: `/observer/item-icons/${Number(id)}.png` }),
    catalogueFactory: (data, options) => {
        ownedExport = data;
        const catalogue = createExportedCatalogue(data, options);
        return { ...catalogue, npc: id => { npcReads++; return catalogue.npc(id); } };
    }
});

try {
    useRate('x1');
    const meta = service.meta();
    assert.strictEqual(meta.counts.items, require('../data/KnowledgeBase/manifest.json').counts.items);
    assert.strictEqual(meta.counts.mobs, require('../data/KnowledgeBase/manifest.json').counts.mobs);
    assert.strictEqual(meta.rateProfile.drop, 1);
    assert.deepStrictEqual(meta.npcFilters.weaknesses.map(({ key }) => key), [
        'blunt', 'holy', 'bow', 'fire', 'water', 'wind', 'earth', 'dark'
    ]);
    assert.deepStrictEqual(meta.npcFilters.hpMultipliers.map(({ value }) => value), [0.5, 2, 3, 4, 5, 6, 9]);
    const weaponDirectory = meta.itemDirectory.find((entry) => entry.key === 'weapons');
    // Regeneration includes the branch's existing C4 special-ability variants and 5284 Zweihander.
    assert.strictEqual(weaponDirectory.total, 859);
    assert.strictEqual(weaponDirectory.grades.find((grade) => grade.key === 'd').count, 121);
    assert.deepStrictEqual(meta.itemDirectory.find((entry) => entry.key === 'materials').grades, [
        { key: 'no-grade', count: 610 }
    ]);

    const itemSearch = service.listItems({ q: 'short sword', limit: 10 });
    const skillSearch = service.listSkills({ q: 'NPC Wind Strike', limit: 6 });
    assert(skillSearch.items.some(skill => skill.name === 'NPC Wind Strike'));
    const skillDetail = service.skillDetail(skillSearch.items.find(skill => skill.name === 'NPC Wind Strike').id);
    assert.strictEqual(skillDetail.name, 'NPC Wind Strike');
    assert(skillDetail.observation.includes('not proof this bot learned'));
    const nativeSkillService = createKnowledgeBaseService({ dataDir, progressionRates: ProgressionRates,
        catalogueFactory: (data, options) => { sharedExport = data; return createExportedCatalogue(data, options); },
        nativeSkills: () => [{ selfId: 3, template: { name: 'Power Strike', distance: 50 }, levels: [{ level: 1, mp: 10, power: 25 }, { level: 2, mp: 10, power: 27 }] }] });
    assert(nativeSkillService.listSkills({ q: 'Power Strike' }).items.some(skill => skill.id === 3 && skill.name === 'Power Strike'));
    assert.strictEqual(nativeSkillService.skillDetail(3).levelCount, 2);
    assert.strictEqual(nativeSkillService.skillDetail(3).mpCost, 10);
    assert.deepStrictEqual(itemSearch.items.map((item) => item.id), [1]);
    assert.strictEqual(itemSearch.items[0].category, 'weapons');
    assert.strictEqual(itemSearch.items[0].iconUrl, '/observer/item-icons/1.png');
    assert.strictEqual(itemCategory('Other.Material'), 'materials');
    assert.strictEqual(playerFacingItem({ name: '_' }), false);
    assert.strictEqual(playerFacingItem({ name: '(Not used) Cord' }), false);
    assert.strictEqual(playerFacingItem({ name: 'Short Sword' }), true);

    // Non-empty item queries must rank exact matches first, then prefix matches, then substring matches,
    // while empty queries preserve pure alphabetical pagination.
    const steelById = service.listItems({ q: '1880', limit: 5 });
    assert.ok(steelById.items.some((item) => Number(item.id) === 1880), 'positive control: ID search "1880" returns Steel');
    const bloodsteel = service.listItems({ q: 'bloodsteel', limit: 5 });
    assert.ok(bloodsteel.items.some((item) => /bloodsteel/i.test(item.name)), 'positive control: "bloodsteel" returns Bloodsteel item');
    const steelTop5 = service.listItems({ q: 'steel', limit: 5 });
    assert.strictEqual(
        Number(steelTop5.items[0]?.id),
        1880,
        `listItems({ q: 'steel', limit: 5 }) must rank exact match Steel (1880) first, got ${JSON.stringify(steelTop5.items.map((i) => `${i.id}:${i.name}`))}`
    );
    const steelTop12 = service.listItems({ q: 'steel', limit: 12 });
    assert.ok(steelTop12.items.some((item) => Number(item.id) === 1880), 'listItems({ q: "steel", limit: 12 }) must include Steel (1880)');
    const steelAll = service.listItems({ q: 'steel', limit: 100 }).items;
    const prefixIndices = steelAll
        .map((item, idx) => (item.name.toLowerCase().startsWith('steel') && Number(item.id) !== 1880 ? idx : -1))
        .filter((idx) => idx >= 0);
    const substringIdx = steelAll.findIndex((item) => !item.name.toLowerCase().startsWith('steel'));
    assert.ok(prefixIndices.length > 0, 'datapack includes prefix matches starting with "steel"');
    assert.ok(substringIdx >= 0, 'datapack includes mid-string substring matches containing "steel"');
    assert.ok(prefixIndices.at(-1) < substringIdx,
        `every prefix match must rank ahead of the first mid-string substring match (last prefix ${prefixIndices.at(-1)} vs first substring ${substringIdx})`);
    const emptyPage1 = service.listItems({ q: '', page: 1, limit: 20 });
    const sortedEmptyNames = [...emptyPage1.items].map((i) => i.name).sort((a, b) => a.localeCompare(b));
    assert.deepStrictEqual(emptyPage1.items.map((i) => i.name), sortedEmptyNames,
        'empty query must preserve pure alphabetical sorting');

    const npcPage = service.listNpcs({ minLevel: 1, maxLevel: 2, limit: 100 });
    assert.ok(npcPage.items.length > 0);
    assert.ok(npcPage.items.every((npc) => npc.level >= 1 && npc.level <= 2));
    assert.deepStrictEqual([...npcPage.items].sort((left, right) => left.level - right.level), npcPage.items);

    const fireAndX2 = service.listNpcs({ weakness: 'fire', hpMultiplier: '2', limit: 100 });
    assert.ok(fireAndX2.items.length > 0);
    assert.ok(fireAndX2.items.every((npc) => npc.weaknesses.includes('fire') && npc.hpMultiplier === 2));
    assert.ok(fireAndX2.items.some((npc) => npc.id === 81), 'Ant Overseer must match its passive fire weakness and x2 HP');
    const halfHp = service.listNpcs({ hpMultiplier: '0.5', limit: 100 });
    // 44 before the high-grade C4 slices added 11 half-HP group leaders,
    // 55 before the group leaders' minions added 21 half-HP minions,
    // 76 before the Mobius spawns brought 16 more with their Lisvus templates (T43),
    // 92 before the Mobius minion rows brought 3 more half-HP minions (T48).
    assert.strictEqual(halfHp.total, 95);
    assert.ok(halfHp.items.every((npc) => npc.hpMultiplier === 0.5));
    assert.strictEqual(service.listNpcs({ q: 'Marsh Stalker', weakness: 'fire' }).total, 0,
        'an active fire-weakness debuff must not be treated as the caster weakness');
    const elementalWeaknesses = service.listNpcs({ weakness: 'earth,water', limit: 100 });
    assert.ok(elementalWeaknesses.items.length > 0);
    assert.ok(elementalWeaknesses.items.every((npc) => npc.weaknesses.some((key) => ['earth', 'water'].includes(key))),
        'multiple weaknesses must use OR semantics');

    assert.deepStrictEqual(npcCombatTraits({ skillIds: ['active', 'passive'] }, new Map([
        ['active', { passive: false, semantic: { target: 'enemy', stats: { fireVuln: 1.5, maxHpMul: 9 } } }],
        ['passive', { passive: true, semantic: { target: 'self', stats: { bowWpnVuln: 1.2, maxHpMul: 3 } } }]
    ])), { weaknesses: ['bow'], hpMultiplier: 3 });

    const shortSword = service.itemDetail(1);
    assert.deepStrictEqual(service.itemOverview(1), {
        id: shortSword.id,
        name: shortSword.name,
        kind: shortSword.kind,
        category: shortSword.category,
        grade: shortSword.grade,
        price: shortSword.price,
        iconUrl: shortSword.iconUrl,
        hasDropSources: shortSword.hasDropSources,
        hasSpoilSources: shortSword.hasSpoilSources,
        sourceCount: shortSword.sourceCount
    });
    const blackWolf = shortSword.sources.drops.find((npc) => npc.id === 317);
    assert.strictEqual(blackWolf.chancePercent, 1.0393); // Lisvus 317: 10393 / 1e6
    assert.equal(service.itemDetail(5556).name, 'Star Ornament');
    assert.equal(service.itemDetail(5556).event, 'christmas');
    assert.equal(service.itemOverview(5563).name, 'Echo Crystal - 2nd Carol');
    assert.equal(service.itemOverview(5563).event, 'christmas');
    const exported = service.catalogue();
    nativeSkillService.catalogue();
    assert.equal(sharedExport, ownedExport, 'services over one data directory share one loaded copy (the game dialogs and the observer)');
    const raw = (name) => JSON.parse(fs.readFileSync(path.join(dataDir, `${name}.json`), 'utf8'));
    const rawItems = raw('items'), rawMobs = raw('mobs'), rawSpawns = raw('spawns');
    const rawShortSword = rawItems.find((item) => item.id === 1);
    // Full records are read from disk on demand: each is the generated record (an item's sources through
    // sourcesForItem only), for every 20th record and the first and last.
    const sampled = (rows) => rows.filter((row, index) => index % 20 === 0 || index === rows.length - 1);
    sampled(rawItems).forEach((item) => assert.deepStrictEqual(exported.item(item.id), { ...item, sources: null }, `item ${item.id} record`));
    sampled(rawSpawns).forEach((spawn) => assert.deepStrictEqual(exported.spawn(spawn.id), spawn, `spawn ${spawn.id} record`));
    const rawSpawnById = new Map(rawSpawns.map((spawn) => [spawn.id, spawn]));
    sampled(rawMobs).forEach((mob) => {
        assert.deepStrictEqual(exported.npc(mob.id), mob, `mob ${mob.id} record`);
        assert.deepStrictEqual(exported.spawnsForNpc(mob.id), mob.spawnIds.map((id) => rawSpawnById.get(id)), `mob ${mob.id} spawns`);
        // Reward groups are kept compact in memory: the same rolls as the generated groups, at the generated x1 rates.
        const detail = service.npcDetail(mob.id);
        for (const [field, kind] of [['drops', 'drop'], ['spoils', 'spoil']]) {
            assert.deepStrictEqual(detail[field].map((group) => [group.groupIndex, group.items.map((item) => [item.itemId, item.name])]),
                mob[field].map((group) => [group.groupIndex, group.items.map((item) => [item.itemId, item.sourceName])]), `mob ${mob.id} ${kind} groups`);
            detail[field].forEach((group, groupIndex) => group.items.forEach((item, itemIndex) => {
                const generated = mob[field][groupIndex].items[itemIndex].rateProfiles.x1;
                assert.ok(Math.abs(item.chancePercent - generated.chancePercent) <= 1e-8
                    && Math.abs(item.expectedAmountPerKill - generated.expectedAmountPerKill) <= 1e-8, `mob ${mob.id} ${kind} ${item.itemId} x1 rate`);
            }));
        }
        assert.deepStrictEqual([detail.dropCount, detail.spoilCount, detail.spawnCount],
            [mob.drops.flatMap((group) => group.items).length, mob.spoils.flatMap((group) => group.items).length, mob.spawnIds.length]);
    });
    const mobIdRecords = (records) => records.map(({ mobId }) => ({ mobId }));
    assert.deepEqual(exported.sourcesForItem(1, { kind: 'drop' }), mobIdRecords(rawShortSword.sources.drops));
    assert.equal(exported.sourcesForItem(1), null);
    assert.deepStrictEqual(exported.potentialSpawnData().definitions, rawSpawns);
    assert.deepEqual(service.relations('item', 1, { spots: [] }), { kind: 'item', id: 1, origin: 'exported',
        recipes: { available: false, origin: null, revision: null, producedBy: null, usedBy: null },
        sources: { available: true, origin: 'exported', revision: ownedExport.manifest?.generatedAt || null,
            drops: mobIdRecords(rawShortSword.sources.drops), spoils: mobIdRecords(rawShortSword.sources.spoils) },
        selectedSources: { available: false, origin: null, revision: null, rows: null } });

    // The service keeps only the mob id and count of each generated source record: the item answers must be the
    // ones the full records give. Every item's counts and source mobs; full detail for a sample and the largest.
    const summaryKeys = Object.keys(service.listNpcs({ limit: 1 }).items[0]);
    const round8 = (value) => Number(Number(value).toFixed(8));
    const expectedSourceRows = (itemId, kind, records) => records
        .map(({ mobId }) => service.npcDetail(mobId)).filter(Boolean)
        .map((npc) => {
            const rolls = npc[kind].flatMap((group) => group.items).filter((roll) => roll.itemId === itemId);
            const miss = rolls.reduce((left, roll) => left * (1 - Math.max(0, Math.min(100, roll.chancePercent)) / 100), 1);
            return { ...Object.fromEntries(summaryKeys.map((key) => [key, npc[key]])),
                chancePercent: round8((1 - miss) * 100),
                expectedAmountPerKill: round8(rolls.reduce((sum, roll) => sum + roll.expectedAmountPerKill, 0)) };
        })
        .sort((left, right) => left.level - right.level || left.name.localeCompare(right.name));
    let detailedItems = 0;
    rawItems.forEach((raw, index) => {
        const { drops, spoils } = raw.sources;
        const overview = service.itemOverview(raw.id);
        assert.deepStrictEqual([overview.hasDropSources, overview.hasSpoilSources, overview.sourceCount],
            [drops.length > 0, spoils.length > 0, drops.length + spoils.length], `item ${raw.id} source counts`);
        for (const kind of ['drops', 'spoils']) {
            assert.deepStrictEqual(exported.sourcesForItem(raw.id, { kind }), mobIdRecords(raw.sources[kind]),
                `item ${raw.id} ${kind} mobs in catalogue order`);
        }
        if (index % 25 && drops.length + spoils.length < 300) return;
        const detail = service.itemDetail(raw.id);
        for (const kind of ['drops', 'spoils']) {
            assert.deepStrictEqual(detail.sources[kind], expectedSourceRows(raw.id, kind, raw.sources[kind]),
                `item ${raw.id} ${kind} detail`);
        }
        detailedItems++;
    });
    assert.ok(detailedItems > 200, 'a sample of item details, incl. the largest source lists');
    service.listItems({ q: 'sword', limit: 100 }).items.forEach((row) => assert.deepStrictEqual(row, service.itemOverview(row.id)));
    assert.equal(exported.recipesForProduct(1), null, 'missing recipe data is unavailable, not an empty recipe list');
    const fixtureRecipes = [{ recipeId: 7, productId: 1 }], fixtureSpots = [{ spot: { id: 'selected' }, count: 0 }];
    const nativeFixture = create({ origin: 'native-fixture',
        capabilities: ({ spots } = {}) => ({ recipes: true, selectedSpots: Array.isArray(spots), npcShops: false, potentialSpawns: true }),
        recipesForProduct: () => fixtureRecipes, recipesUsing: () => [], selectedNpcSpots: () => fixtureSpots,
        selectedSourcesForItem: () => [] });
    const combined = createExportedCatalogue(ownedExport, { nativeCatalogue: nativeFixture });
    assert.equal(combined.recipesForProduct(1), fixtureRecipes);
    assert.equal(combined.relations('npc', 317, { spots: [] }).selectedSpots.rows, fixtureSpots);
    assert.deepStrictEqual(combined.item(1), exported.item(1), 'explicit native relations do not replace exported legacy detail rows');

    const mobs = rawMobs;
    const mobById = new Map(mobs.map(npc => [npc.id, npc]));
    let checkedRelations = 0;
    for (const npc of mobs.filter(npc => npc.minions?.length || npc.minionOf?.length)) {
        const detail = service.npcDetail(npc.id);
        for (const [field, idField] of [['minions', 'minionId'], ['minionOf', 'bossId']]) {
            const relations = npc[field] || [];
            assert.strictEqual(detail[field].length, relations.length);
            relations.forEach((relation, index) => {
                const expected = mobById.get(Number(relation[idField] ?? relation));
                assert.ok(expected, 'raid relations must reference a real NPC');
                assert.strictEqual(detail[field][index].id, expected.id);
                assert.strictEqual(detail[field][index].name, expected.name);
                assert.strictEqual(detail[field][index].level, expected.level);
                checkedRelations++;
            });
        }
    }
    assert.ok(checkedRelations > 0, 'exercise both minion and parent raid links from the generated catalog');

    const gremlinX1 = service.npcDetail(1);
    assert.strictEqual(gremlinX1.drops[1].items[0].chancePercent, 6.99759273);
    // Gremlin has no C4 spawn (Mobius places none, T43); a spawned mob shows its points.
    assert.deepStrictEqual(gremlinX1.spawns, []);
    assert.ok(service.npcDetail(558).spawns.flatMap((spawn) => spawn.mapPoints).length > 0);

    useRate('x50');
    const gremlinX50 = service.npcDetail(1);
    assert.strictEqual(gremlinX50.rateProfile.drop, 50);
    assert.strictEqual(gremlinX50.drops[1].items[0].chancePercent, 33.49182068);
    assert.strictEqual(gremlinX50.spoils[0].items[0].chancePercent, 100);
    assert.strictEqual(gremlinX50.spoils[0].items[0].expectedAmountPerKill, 6.03015);
    assert.deepStrictEqual([gremlinX50.spoils[0].items[0].minAmount, gremlinX50.spoils[0].items[0].maxAmount], [6, 7]);
    const keltirAdena = service.npcDetail(481).drops.flatMap((group) => group.items)
        .find((item) => item.itemId === 57);
    assert.deepStrictEqual({
        min: keltirAdena.minAmount,
        max: keltirAdena.maxAmount,
        chance: keltirAdena.chancePercent,
        expected: keltirAdena.expectedAmountPerKill
    }, { min: 280, max: 420, chance: 100, expected: 350 }); // Lisvus 8-12 at 70 %, x50: 35 rolls

    assert.deepStrictEqual(spawnMapPoints({ possibleLocations: [{ locX: 10, locY: 20, locZ: -30 }] }), [
        { locX: 10, locY: 20, locZ: -30, source: 'location' }
    ]);
    assert.deepStrictEqual(spawnMapPoints({ zone: { id: 'test', bounds: [
        { locX: 0, locY: 10, minZ: -20, maxZ: 0 },
        { locX: 20, locY: 30, minZ: -40, maxZ: -20 }
    ] } }), [{ locX: 10, locY: 20, locZ: -20, source: 'zone', zoneId: 'test' }]);

    const html = fs.readFileSync(path.join(__dirname, '..', 'src', 'WorldObserver', 'public', 'knowledge-base.html'), 'utf8');
    const app = fs.readFileSync(path.join(__dirname, '..', 'src', 'WorldObserver', 'public', 'knowledge-base.js'), 'utf8');
    const mapHtml = fs.readFileSync(path.join(__dirname, '..', 'src', 'WorldObserver', 'public', 'index.html'), 'utf8');
    assert.match(html, /Aden Archives/);
    assert.match(html, /data-kind="items"/);
    assert.match(html, /data-kind="npcs"/);
    assert.match(html, /id="npcWeaknessFilter"/);
    assert.match(html, /id="npcHpMultiplierFilter"/);
    assert.match(html, /id="itemDirectory"/);
    assert.doesNotMatch(html, /id="itemCategory"/);
    assert.doesNotMatch(html, /Browse by type and grade/);
    assert.match(app, /\/observer\/api\/knowledge\/\$\{state\.kind\}/);
    assert.match(app, /function showItemDirectory\(\)/);
    assert.match(app, /data-item-category=/);
    assert.match(app, /number\(Math\.round\(Number\(npc\.expectedAmountPerKill/);
    assert.doesNotMatch(app, /expectedAmountPerKill \|\| 0\)\.toFixed\(4\)/);
    assert.match(app, /Show .* locations on map/);
    assert.match(app, /params\.set\('weakness', state\.weaknesses\.join\(','\)\)/);
    assert.match(app, /params\.set\('hpMultiplier', state\.hpMultipliers\.join\(','\)\)/);
    assert.match(app, /npcCombatTraitMarkup\(npc\)/,
        'NPC detail cards must show their HP multiplier and weakness badges');
    assert.match(app, /observerText\('Weak to \{0\}', text\(npcWeaknessLabel\(key\)\)\)/,
        'NPC detail weakness labels must reuse the searchable filter vocabulary');
    assert.match(app, /\], \{ whole: true \}\)\}/,
        'NPC detail stat grids must render whole values');
    assert.match(mapHtml, /href="\/observer\/database\/items"/);
    assert.match(mapHtml, /id="npcSpawnLayer"/);
    assert(npcReads > 1, 'npcDetail reads the mob record through the common interface');
    assert.deepEqual({ items: DataCache.items, npcs: DataCache.npcs, spawns: DataCache.npcSpawns, recipes: NativeRecipes.loadedSource() }, beforeNative,
        'standalone exported reference never initializes the native datapack/recipe source');
} finally {
    useRate(previousPreset);
}

console.log('World observer knowledge base checks passed');
