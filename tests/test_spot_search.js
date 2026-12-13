'use strict';
// The one solo spot search (SpotSearch.rank): for each goal (the earning decision's income in
// test_held_earning_spot; an item's source and the leveling list here) bots of one band keep their own
// favourite among the spots within the habit band of the best value, pick after pick; a spot the bot's
// marks refuse is never picked; and the habit asks few verdicts (ground and matchup): the best passing
// one, then only the band's candidates rolling above it.
const assert = require('node:assert/strict');
require('../src/Global');
const Data = invoke('GameServer/DataCache'); Data.init();
const Search = invoke('GameServer/Bot/AI/SpotSearch');
const Planner = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
const Spots = invoke('GameServer/Bot/Population/SpotProfiles');
const Routes = invoke('GameServer/Bot/AI/LevelingRoutes');
const SpotService = invoke('GameServer/Bot/AI/SpotService');

// Two bots of one band whose favourites differ among `ids` (pick(botId) -> spot id).
function twoBots(ids, pick) {
    const picks = new Map();
    for (let id = 993000; id < 993200 && picks.size < ids.length; id++) {
        const spotId = pick(id);
        if (ids.includes(spotId) && !picks.has(spotId)) picks.set(spotId, id);
    }
    assert.deepEqual([...picks.keys()].sort(), [...ids].sort(), 'fixture: bots of one band favour different spots');
    return picks;
}

// An item's source (the gear plan's pick at plan time and at route time): three sources of one item at
// the bot's level, two within the band, one that leaves it.
{
    const level = 30;
    const source = (spotId, expectedYield) => ({ spotId, npcId: 20000 + spotId.length, npcLevel: level, spotLevel: level,
        expectedYield, sourceKind: 'drop', kind: 'drop' });
    const bot = characterId => ({ characterId, level, stats: {} });
    let third = 0.9;
    const sources = () => [source('src-a', 1), source('src-b', 0.95), source('src-c', third)];
    const pick = (characterId, options = {}) => Planner.bestSourceForState(sources(), bot(characterId), options)?.spotId;
    const picks = twoBots(['src-a', 'src-b'], pick);
    third = 0.5;
    for (const [spotId, characterId] of picks) {
        assert.equal(pick(characterId), spotId, 'each keeps its own source after a third leaves the band');
        assert.equal(pick(characterId), spotId, 'and at the next search');
        assert.notEqual(pick(characterId, { excludedSpotIds: new Set([spotId]) }), spotId, 'a marked source in the band is never picked');
    }
    assert.equal(Planner.bestSourceForState(sources(), bot(picks.get('src-b')), { clanCrafting: true })?.spotId, 'src-a',
        'a clan\'s operation takes the best source: no habit');
    // The favourite is counted once per pick the bot takes (the route's or the earning answer: countHabit), never
    // by a check that only asks whether a source exists or a plan-time comparison.
    const Situations = invoke('GameServer/Bot/Situations');
    const habits = () => Situations.counts().raised['spot:habit:other'] || 0;
    const before = habits();
    assert.equal(pick(picks.get('src-b')), 'src-b', 'fixture: its favourite is not the best source');
    assert.equal(habits(), before, 'a check counts no habit');
    assert.equal(pick(picks.get('src-b'), { countHabit: true }), 'src-b');
    assert.equal(habits(), before + 1, 'the pick it takes counts once');
}

// The source pick is by the bot's own value, whatever order the list comes in: the item's source list is
// shared by bots of one level, ranked by the effort of the bot that filled it, and a source one bot must
// fight in a party (its effort raised) another holds alone. Native archer kit; without its armour the
// same archer is weaker.
{
    const inventory = {};
    for (const [id, slots] of [[43, [6]], [50, [9]], [274, [14]], [390, [10]], [412, [11]],
        [847, [1, 2]], [890, [4, 5]], [907, [3]], [1122, [12]]]) {
        inventory[id] = { selfId: id, amount: slots.length, equipped: true, equippedCount: slots.length, equippedSlots: slots, slot: slots[0] };
    }
    const archer = (characterId, kit = inventory) => ({ characterId, level: 31, stats: { classId: 35, role: 'archer' }, inventory: kit });
    const unarmoured = Object.fromEntries(Object.entries(inventory).filter(([id]) => ['274', '847', '890', '907'].includes(id)));
    const strong = Planner.combatReadiness(archer(1)).effectiveLevel, weak = Planner.combatReadiness(archer(1, unarmoured)).effectiveLevel;
    assert(strong > weak, `fixture: armour raises the archer (${weak} -> ${strong})`);
    const easy = { spotId: 'src-easy', npcId: 20001, npcLevel: 25, spotLevel: 25, expectedYield: 1, sourceKind: 'drop', kind: 'drop' };
    const rich = { spotId: 'src-rich', npcId: 20002, spotLevel: (strong + weak) / 2, expectedYield: 1.3, sourceKind: 'drop', kind: 'drop' };
    const order = [easy, rich].sort((a, b) => Planner.sourceEffort(a, archer(1, unarmoured)) - Planner.sourceEffort(b, archer(1, unarmoured)));
    assert.deepEqual(order.map(source => source.spotId), ['src-easy', 'src-rich'], 'fixture: the weaker archer\'s list puts the easy source first');
    for (let characterId = 995000; characterId < 995040; characterId++) {
        assert.equal(Planner.bestSourceForState(order, archer(characterId))?.spotId, 'src-rich',
            `bot ${characterId}: the armoured archer holds the rich source alone and takes it (the easy one is far below its value)`);
    }
}

// The leveling goal (a bot no held answer routes): the game table's list, two suitable camps within the band.
{
    const at = 1800000000000;
    const mage = { classId: 12, level: 29, role: 'mage', maxHp: 592, maxMp: 932,
        pDef: 243, pAtk: 96, mAtk: 162, castSpd: 194, atkSpd: 263, weaponMask: 8,
        equipment: { weaponKind: 'Weapon.Blunt' },
        skills: [{ selfId: 1230, level: 1, spell: true, passive: false, power: 51, mp: 35, hitTime: 4000 }] };
    const camp = id => ({ id, name: id, minLevel: 29, maxLevel: 29, avgLevel: 29, density: 8, tags: [], tagsAuthoritative: true,
        center: { locX: 50000, locY: 150000, locZ: -3000 }, npcEntries: [{ selfId: 156, count: 8 }], levelCounts: { 29: 8 } });
    const catalogue = [camp('camp-a'), camp('camp-b'), camp('camp-c')];
    let third = 92;
    const list = { spoiler: () => null,
        values: () => [{ spotId: 'camp-a', value: 100 }, { spotId: 'camp-b', value: 96 }, { spotId: 'camp-c', value: third }] };
    const bot = characterId => ({ characterId, level: 29, exp: Number(Data.experience[28]) + 100000, phase: 'cold', activity: 'hunting',
        spotId: null, loc: {}, inventory: {}, timing: {}, vitals: { hp: 592, maxHp: 592, mp: 932, maxMp: 932 },
        stats: { classId: 12, classProgressionClassId: 12, classProgressionLevel: 29, deaths: 0 } });
    const options = { matchupProfiles: [mage], timestamp: at, profiles: catalogue, list };
    assert(catalogue.every(spot => SpotService.isSuitable(spot, 29) && Routes.isSpotAllowedForState(spot, bot(1), options)),
        'fixture: every camp suits and admits the mage');
    const pick = (characterId, extra = {}) => Spots.findForState(bot(characterId), { ...options, ...extra })?.id;
    const picks = twoBots(['camp-a', 'camp-b'], pick);
    third = 50;
    for (const [spotId, characterId] of picks) {
        assert.equal(pick(characterId), spotId, 'each keeps its own camp after a third leaves the band');
        assert.equal(pick(characterId), spotId, 'and at the next search');
        assert.notEqual(pick(characterId, { excludedSpotIds: new Set([spotId]) }), spotId, 'a marked camp in the band is never picked');
    }
}

// The habit's verdicts: ten candidates in the band, the first passes: at most two verdicts asked
// (the best one's and the favourite's), whoever the bot.
{
    const candidates = Array.from({ length: 10 }, (_, at) => ({ spot: { id: `band-${at}` }, value: 100 - at }));
    for (let characterId = 994000; characterId < 994050; characterId++) {
        let asked = 0;
        const { pick } = Search.rank({ characterId }, { candidates, sorted: true, value: candidate => candidate.value },
            { allowed: () => { asked++; return true; }, habit: true });
        assert(pick, 'a pick');
        assert(asked <= 2, `bot ${characterId}: ${asked} verdicts asked for one pick`);
    }
}

// The checks cap (maxChecks): a bot's search that asked its first candidates, none passing, while
// more wait unasked finds none by the cap, counted apart from a search that ran out of candidates.
{
    const Situations = invoke('GameServer/Bot/Situations');
    const capped = () => Situations.counts().raised['spot:search:capped'] || 0;
    const candidates = Array.from({ length: 4 }, (_, at) => ({ spot: { id: `capped-${at}` }, value: 10 - at }));
    const search = (maxChecks, allowed = () => false) => Search.rank({ characterId: 994100 }, { candidates, sorted: true,
        value: candidate => candidate.value }, { allowed, maxChecks, count: true }).pick;
    const before = capped();
    assert.equal(search(2), null, 'none of the two asked passes');
    assert.equal(capped(), before + 1, 'the cap left two unasked: counted');
    assert.equal(search(4), null, 'every candidate asked, none passes');
    assert.equal(search(2, candidate => candidate.spot.id === 'capped-1')?.spot.id, 'capped-1', 'a pick inside the cap');
    assert.equal(capped(), before + 1, 'neither counts the cap');
}

// easierGround bounded level-band fallback within the strict EASIER_CHECKS = 128 total probe ceiling:
{
    const Situations = invoke('GameServer/Bot/Situations');
    const capped = () => Situations.counts().raised['spot:search:capped'] || 0;
    const mkSpot = (id, level, density = 10) => ({
        id,
        name: id,
        minLevel: level,
        maxLevel: level,
        avgLevel: level,
        density,
        levelCounts: { [level]: density },
        npcEntries: []
    });
    const state = { characterId: 994200, level: 56, stats: {} };

    // 1. Common path positive control: allowed spot within top 48 linear probes does zero fallback work.
    {
        const profiles = [];
        for (let i = 0; i < 160; i++) profiles.push(mkSpot(`common-${i}`, 50 - Math.floor(i / 20), 20 - (i % 20)));
        let probes = 0;
        const before = capped();
        const pick = Search.easierGround(state, {
            profiles,
            targetLevel: 56,
            excluded: new Set(),
            survives: () => true,
            allowed: spot => { probes++; return spot.id === 'common-5'; },
            mode: 'solo',
            count: true
        });
        assert.equal(pick?.spot.id, 'common-5', 'common path picks top-48 candidate directly');
        assert.equal(probes, 6, 'common path executes exact linear probes with zero fallback overhead');
        assert.equal(capped(), before, 'common path hit does not increment spot:search:capped');
    }

    // 2. Starvation recovery: 150 unallowed Lv 45-50 spots ahead of safe Lv 44 and Lv 35 spots
    //    recovers the highest surviving band (Lv 44) and refines within that band in <= 128 total probes.
    {
        const profiles = [];
        for (let lv = 50; lv >= 45; lv--) {
            for (let i = 0; i < 25; i++) profiles.push(mkSpot(`high-${lv}-${i}`, lv, 30 - i));
        }
        // Band 44: indices 0..1 fail, index 2 passes (exercises Phase 2 refinement above band 40).
        for (let i = 0; i < 5; i++) profiles.push(mkSpot(`band44-${i}`, 44, 30 - i));
        profiles.push(mkSpot('band40-0', 40, 30));
        profiles.push(mkSpot('band35-0', 35, 30));
        const safe = new Set(['band44-2', 'band40-0', 'band35-0']);
        let probes = 0;
        const before = capped();
        const pick = Search.easierGround(state, {
            profiles,
            targetLevel: 56,
            excluded: new Set(),
            survives: () => true,
            allowed: spot => { probes++; return safe.has(spot.id); },
            mode: 'solo',
            count: true
        });
        assert.equal(pick?.spot.id, 'band44-2', 'fallback recovers and refines to highest surviving band (Lv 44)');
        assert(probes > 48 && probes <= 128, `probes stay strictly bounded within 128 (${probes})`);
        assert.equal(capped(), before, 'recovered search must not increment spot:search:capped');

        // Excluded safe spots are never selected even in fallback.
        const excludedPick = Search.easierGround(state, {
            profiles,
            targetLevel: 56,
            excluded: new Set(['band44-2', 'band40-0']),
            survives: () => true,
            allowed: spot => safe.has(spot.id),
            mode: 'solo',
            count: true
        });
        assert.equal(excludedPick?.spot.id, 'band35-0', 'fallback respects excluded set and falls through to Lv 35');
    }

    // 3. Breadth-first reachability across the entire C4 level spectrum (Lv 75 down to Lv 1):
    //    276 unallowed spots across Lv 70..2 ahead of a single safe Lv 1 spot still reaches Lv 1 in <= 128 probes.
    {
        const profiles = [];
        for (let lv = 70; lv >= 2; lv--) {
            for (let i = 0; i < 4; i++) profiles.push(mkSpot(`wide-${lv}-${i}`, lv, 20 - i));
        }
        profiles.push(mkSpot('safe-lv1', 1, 10));
        let probes = 0;
        const pick = Search.easierGround({ characterId: 994201, level: 78, stats: {} }, {
            profiles,
            targetLevel: 78,
            excluded: new Set(),
            survives: () => true,
            allowed: spot => { probes++; return spot.id === 'safe-lv1'; },
            mode: 'solo',
            count: true
        });
        assert.equal(pick?.spot.id, 'safe-lv1', 'breadth-first band sweep reaches Lv 1 across 70 dense unallowed bands');
        assert(probes <= 128, `deep reach stays within strict 128 ceiling (${probes})`);
    }

    // 4. Positive-value band ordering and solo habit preservation in fallback, including
    //    >32 unchecked higher-value spots ahead of best (peers scan from bestIdx + 1)
    //    and strict <= 128 total probe cap across habit peers.
    {
        const profiles = [];
        const values = new Map();
        // 200 unallowed higher-value spots -> 152 remain unchecked in rest ahead of best (> EASIER_HABIT_PEERS).
        for (let i = 0; i < 200; i++) {
            const id = `val-fail-${i}`;
            profiles.push(mkSpot(id, 48, 250 - i));
            values.set(id, { valueHours: 100 - i * 0.1 });
        }
        // Lower-level band (Lv 35) has HIGHER positive value than Lv 40, plus a habit peer in band.
        profiles.push(mkSpot('val-lv40', 40, 20));
        values.set('val-lv40', { valueHours: 30 });
        profiles.push(mkSpot('val-lv35-a', 35, 20));
        values.set('val-lv35-a', { valueHours: 45 });
        profiles.push(mkSpot('val-lv35-b', 35, 19));
        values.set('val-lv35-b', { valueHours: 43 });
        const safe = new Set(['val-lv40', 'val-lv35-a', 'val-lv35-b']);
        const pickFor = (characterId, mode = 'solo') => Search.easierGround({ characterId, level: 56, stats: {} }, {
            profiles,
            targetLevel: 56,
            excluded: new Set(),
            survives: () => true,
            value: spot => values.get(spot.id) || null,
            allowed: spot => safe.has(spot.id),
            mode,
            count: false
        })?.spot.id;
        const picks = twoBots(['val-lv35-a', 'val-lv35-b'], id => pickFor(id, 'solo'));
        assert.equal(pickFor(picks.get('val-lv35-b'), 'party'), 'val-lv35-a',
            'party mode disables habit and picks strict highest value in fallback');
    }

    // 4b. Positive-value fallback with 48 higher unallowed bands + 1 safe spot + 40 unallowed habit peers
    //     never exceeds the strict EASIER_CHECKS (128) total allowed() probe ceiling.
    {
        const profiles = [];
        const values = new Map();
        for (let i = 0; i < 48; i++) {
            const id = `cap-head-${i}`;
            profiles.push(mkSpot(id, 50, 200 - i));
            values.set(id, { valueHours: 200 - i * 0.1 });
        }
        for (let lv = 49; lv >= 2; lv--) {
            for (let j = 0; j < 2; j++) {
                const id = `cap-band-${lv}-${j}`;
                profiles.push(mkSpot(id, lv, 20 - j));
                values.set(id, { valueHours: 60 + lv - j * 0.1 });
            }
        }
        profiles.push(mkSpot('cap-safe', 1, 50));
        values.set('cap-safe', { valueHours: 50 });
        for (let p = 0; p < 40; p++) {
            const id = `cap-peer-${p}`;
            profiles.push(mkSpot(id, 1, 49 - p));
            values.set(id, { valueHours: 49.9 - p * 0.05 });
        }
        let maxProbes = 0;
        for (let cid = 994300; cid < 994340; cid++) {
            let probes = 0;
            const pick = Search.easierGround({ characterId: cid, level: 56, stats: {} }, {
                profiles,
                targetLevel: 56,
                excluded: new Set(),
                survives: () => true,
                value: spot => values.get(spot.id) || null,
                allowed: spot => { probes++; return spot.id === 'cap-safe'; },
                mode: 'solo',
                count: false
            });
            assert.equal(pick?.spot.id, 'cap-safe', `bot ${cid}: returns cap-safe`);
            assert(probes <= 128, `bot ${cid}: total probes ${probes} must stay <= 128`);
            if (probes > maxProbes) maxProbes = probes;
        }
        assert(maxProbes > 48 + 49, `fixture: habit loop actually probed unallowed peers (maxProbes=${maxProbes})`);

        // Positive control on same fixture: allowing cap-peer-0 lets habit pick it while staying <= 128 probes.
        const safePair = new Set(['cap-safe', 'cap-peer-0']);
        let sawPeer = false;
        for (let cid = 994300; cid < 994360; cid++) {
            let probes = 0;
            const pick = Search.easierGround({ characterId: cid, level: 56, stats: {} }, {
                profiles,
                targetLevel: 56,
                excluded: new Set(),
                survives: () => true,
                value: spot => values.get(spot.id) || null,
                allowed: spot => { probes++; return safePair.has(spot.id); },
                mode: 'solo',
                count: false
            });
            assert(probes <= 128, `positive control bot ${cid}: total probes ${probes} must stay <= 128`);
            if (pick?.spot.id === 'cap-peer-0') sawPeer = true;
        }
        assert(sawPeer, 'positive control: habit peer within remaining budget is selectable');
    }

    // 5. Negative controls: strict 128 probe ceiling and exact spot:search:capped semantics when none pass.
    {
        const huge = [];
        for (let lv = 50; lv >= 1; lv--) {
            for (let i = 0; i < 6; i++) huge.push(mkSpot(`none-huge-${lv}-${i}`, lv, 20 - i));
        }
        let probes = 0;
        const before = capped();
        assert.equal(Search.easierGround(state, {
            profiles: huge,
            targetLevel: 56,
            excluded: new Set(),
            survives: () => true,
            allowed: () => { probes++; return false; },
            mode: 'solo',
            count: true
        }), null, 'no allowed candidate anywhere returns null');
        assert.equal(probes, 128, 'unallowed 300-spot tail stops cleanly at exact 128 total probe ceiling');
        assert.equal(capped(), before + 1, 'remaining unasked candidates increment spot:search:capped once');

        // When candidate list fits within total 128 budget (100 > 48 linear, <= 128 total), every candidate is checked -> no capped.
        const smallTail = huge.slice(0, 100);
        let smallProbes = 0;
        const beforeSmall = capped();
        assert.equal(Search.easierGround(state, {
            profiles: smallTail,
            targetLevel: 56,
            excluded: new Set(),
            survives: () => true,
            allowed: () => { smallProbes++; return false; },
            mode: 'solo',
            count: true
        }), null, 'exhausted small tail returns null');
        assert.equal(smallProbes, 100, 'small tail checks every candidate');
        assert.equal(capped(), beforeSmall, 'fully checked small tail does not increment spot:search:capped');
    }
}

// Unique-spot maxChecks counting, bandFallback recovery over capped primary searches,
// and end-to-end EquipmentIncomeRoute.search cap suppression before easierGround:
{
    const Situations = invoke('GameServer/Bot/Situations');
    const Route = invoke('GameServer/Bot/Economy/EquipmentIncomeRoute');
    const SpotEconomics = invoke('GameServer/Bot/Economy/SpotEconomics');
    const Match = invoke('GameServer/Bot/AI/BotTargetMatchup');
    const capped = () => Situations.counts().raised['spot:search:capped'] || 0;
    const mkSpot = (id, level, density = 10) => ({
        id,
        name: id,
        minLevel: level,
        maxLevel: level,
        avgLevel: level,
        density,
        tags: [],
        tagsAuthoritative: true,
        center: { locX: 50000, locY: 150000, locZ: -3000 },
        levelCounts: { [level]: density },
        npcEntries: []
    });

    // 1. Duplicate (spot, shots=true/false) pairs in SpotSearch.rank count unique spots against maxChecks.
    {
        const dupPairs = (count, level = 50) => {
            const out = [];
            for (let i = 0; i < count; i++) {
                const spot = mkSpot(`dup-${i}`, level);
                const score = 1000 - i;
                out.push({ spot, shots: true, score });
                out.push({ spot, shots: false, score: score - 0.1 });
            }
            return out;
        };

        // 20 unique spots (40 duplicate candidates), all failing with maxChecks=32 -> NOT capped.
        const before20 = capped();
        const checked20 = new Set();
        const r20 = Search.rank({ characterId: 994400 },
            { candidates: dupPairs(20), value: c => c.score },
            { allowed: (c, spot) => { checked20.add(spot.id); return false; }, maxChecks: 32, count: true });
        assert.equal(r20.pick, null);
        assert.equal(checked20.size, 20, 'all 20 unique spots checked despite 40 duplicate pairs');
        assert.equal(r20.capped, false, '20 unique spots <= maxChecks 32 must not cap');
        assert.equal(capped(), before20, '20 unique spots must not increment spot:search:capped');

        // 35 unique spots (70 duplicate candidates), spot #25 (ranked index 50 > 32) passes -> found without cap.
        const before35Pass = capped();
        const r35Pass = Search.rank({ characterId: 994400 },
            { candidates: dupPairs(35), value: c => c.score },
            { allowed: (c, spot) => spot.id === 'dup-25', maxChecks: 32, count: true });
        assert.equal(r35Pass.pick?.spot.id, 'dup-25', 'unique-spot counting reaches spot #25 past duplicate index 32');
        assert.equal(r35Pass.pick?.shots, true, 'prefers higher-scoring charge policy of the passing spot');
        assert.equal(r35Pass.capped, false);
        assert.equal(capped(), before35Pass, 'passing search does not increment spot:search:capped');

        // Negative control: 35 unique spots (70 duplicate candidates), all failing -> stops at 32 unique spots and caps once.
        const before35Fail = capped();
        const checked35 = new Set();
        const r35Fail = Search.rank({ characterId: 994400 },
            { candidates: dupPairs(35), value: c => c.score },
            { allowed: (c, spot) => { checked35.add(spot.id); return false; }, maxChecks: 32, count: true });
        assert.equal(r35Fail.pick, null);
        assert.equal(checked35.size, 32, 'negative control stops cleanly at 32 unique spots');
        assert.equal(r35Fail.capped, true, 'negative control reports capped=true when 3 unique spots remain unasked');
        assert.equal(capped(), before35Fail + 1, 'negative control increments spot:search:capped exactly once');
    }

    // 2. SpotSearch.bandFallback recovers safe lower-end in-window spots dropped past top-32 high-level camps.
    {
        const candidates = [];
        // 45 unsafe high-level camps (Lv 53..59, duplicated shots true/false) ahead of a safe Lv 48 spot.
        for (let i = 0; i < 45; i++) {
            const spot = mkSpot(`unsafe-hi-${i}`, 53 + (i % 7));
            candidates.push({ spot, shots: true, score: 500 - i });
            candidates.push({ spot, shots: false, score: 499.5 - i });
        }
        const safeLow = mkSpot('safe-in-window-48', 48);
        candidates.push({ spot: safeLow, shots: true, score: 120 });
        candidates.push({ spot: safeLow, shots: false, score: 110 });

        const before = capped();
        const first = Search.rank({ characterId: 994410, level: 55, stats: {} },
            { candidates, value: c => c.score },
            { allowed: (c, spot) => spot.id === 'safe-in-window-48', maxChecks: 32, mode: 'solo', count: true, countCapped: false });
        assert.equal(first.pick, null, 'fixture: initial 32-spot linear scan misses safe Lv 48 spot');
        assert.equal(first.capped, true);
        assert.equal(capped(), before, 'countCapped=false suppresses premature cap count before fallback');

        const probedSpots = [];
        const recovered = Search.bandFallback({ characterId: 994410, level: 55, stats: {} }, first, {
            allowed: (c, spot) => { probedSpots.push(spot.id); return spot.id === 'safe-in-window-48'; },
            budget: 32,
            mode: 'solo',
            count: true
        });
        assert.equal(recovered.pick?.spot.id, 'safe-in-window-48', 'bandFallback recovers safe lower-end in-window spot');
        assert.equal(recovered.capped, false);
        assert(probedSpots.length <= 32, `bandFallback stays within budget (${probedSpots.length})`);
        assert.equal(new Set(probedSpots).size, probedSpots.length, 'bandFallback never double-probes a spot');

        // Exhausted unchecked tail (all 14 remaining fail <= budget 32) -> capped=false.
        const exhausted = Search.bandFallback({ characterId: 994410, level: 55, stats: {} }, first, {
            allowed: () => false,
            budget: 32,
            mode: 'solo'
        });
        assert.equal(exhausted.pick, null);
        assert.equal(exhausted.capped, false, 'fully checked fallback tail is not capped');

        // Negative control: 48 unchecked spots > budget 16, all failing -> probes <= 16 and reports capped=true.
        const hugeCandidates = [];
        for (let i = 0; i < 80; i++) hugeCandidates.push({ spot: mkSpot(`huge-hi-${i}`, 50 + (i % 10)), shots: true, score: 1000 - i });
        const hugeFirst = Search.rank({ characterId: 994410, level: 55, stats: {} },
            { candidates: hugeCandidates, value: c => c.score },
            { allowed: () => false, maxChecks: 32, count: false });
        let hugeProbes = 0;
        const hugeFallback = Search.bandFallback({ characterId: 994410, level: 55, stats: {} }, hugeFirst, {
            allowed: () => { hugeProbes++; return false; },
            budget: 16,
            mode: 'solo'
        });
        assert.equal(hugeFallback.pick, null);
        assert.equal(hugeProbes, 16, 'negative control stops at fallback budget');
        assert.equal(hugeFallback.capped, true, 'negative control reports capped=true when unchecked spots remain');
    }

    // 3. EquipmentIncomeRoute.search end-to-end: recovers in-window safe spots, suppresses premature
    //    spot:search:capped when easierGround succeeds, and counts once when both fail while capped.
    {
        const origAllowed = Routes.spotAllowedReaderFor;
        const origCreate = SpotEconomics.create;
        const origUpper = Match.soloSpotUpperBound;
        const origProfiles = Match.stateProfiles;
        const spots = [];
        const scoreById = new Map();
        // 72 high-level in-window spots (Lv 53..59) so 32 linear + 32 bandFallback still leaves unasked spots (primaryCapped=true)
        // when all fail, plus 1 safe in-window Lv 42 spot and 1 safe easierGround Lv 30 spot.
        for (let i = 0; i < 72; i++) {
            const id = `eir-hi-${i}`;
            spots.push(mkSpot(id, 53 + (i % 7)));
            scoreById.set(id, 500 - i);
        }
        spots.push(mkSpot('eir-window-low', 42));
        scoreById.set('eir-window-low', 120);
        spots.push(mkSpot('eir-easier-30', 30));
        scoreById.set('eir-easier-30', 80);

        const inWindowIds = spots.filter(s => s.avgLevel >= 40).map(s => s.id);
        const list = { spoiler: () => null, ids: () => inWindowIds };
        const bot = {
            characterId: 994420,
            level: 55,
            adena: 500000,
            phase: 'cold',
            activity: 'hunting',
            spotId: null,
            loc: { locX: 50000, locY: 150000, locZ: -3000 },
            inventory: {},
            timing: {},
            vitals: { hp: 2000, maxHp: 2000, mp: 1000, maxMp: 1000 },
            stats: { classId: 12, wishFocus: ['power:200:14', 1, 500000] }
        };
        let allowedSet = new Set();
        try {
            Routes.spotAllowedReaderFor = () => spot => allowedSet.has(spot.id);
            Match.soloSpotUpperBound = () => () => true;
            Match.stateProfiles = () => [];
            SpotEconomics.create = () => {
                const evaluate = (spot, shots = true) => {
                    const base = scoreById.get(spot.id) || 0;
                    if (!(base > 0)) return null;
                    const factor = shots ? 1 : 0.9;
                    return { income: base * 1000 * factor, expected: base * 1000 * factor, valueHours: base * factor, kills: 10, exp: 100, useShots: shots };
                };
                evaluate.incomeError = 0;
                return evaluate;
            };

            // 3a. Safe lower-end in-window spot (Lv 42, rank 73 > 32) is found by bandFallback (not dropped to easierGround) with 0 cap counts.
            allowedSet = new Set(['eir-window-low', 'eir-easier-30']);
            const beforeWindow = capped();
            const windowRes = Route.search(bot, { spots, list, required: true, maxChecks: 32, timestamp: 1800000000000 });
            assert.equal(windowRes.route?.spot.id, 'eir-window-low', 'EquipmentIncomeRoute recovers safe lower-end in-window spot instead of falling back');
            assert.equal(capped(), beforeWindow, 'in-window recovery does not increment spot:search:capped');

            // 3b. All in-window spots fail (capped at 32+32 < 73) while easierGround Lv 30 spot passes -> NO premature spot:search:capped!
            allowedSet = new Set(['eir-easier-30']);
            const beforeEasier = capped();
            const easierRes = Route.search(bot, { spots, list, required: true, maxChecks: 32, timestamp: 1800000000000 });
            assert.equal(easierRes.route?.spot.id, 'eir-easier-30', 'EquipmentIncomeRoute falls back cleanly to easierGround when window fails');
            assert.equal(capped(), beforeEasier, 'successful easierGround fallback must not fire premature spot:search:capped');

            // 3c. Negative control: both capped in-window search AND easierGround fail -> returns null and counts spot:search:capped ONCE.
            allowedSet = new Set();
            const beforeNone = capped();
            const noneRes = Route.search(bot, { spots, list, required: true, maxChecks: 32, timestamp: 1800000000000 });
            assert.equal(noneRes.route, null, 'negative control returns null when neither window nor easierGround allows a spot');
            assert.equal(capped(), beforeNone + 1, 'negative control increments spot:search:capped exactly once');
        } finally {
            Routes.spotAllowedReaderFor = origAllowed;
            SpotEconomics.create = origCreate;
            Match.soloSpotUpperBound = origUpper;
            Match.stateProfiles = origProfiles;
        }
    }
}

console.log('spot search tests passed');
