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

console.log('spot search tests passed');
