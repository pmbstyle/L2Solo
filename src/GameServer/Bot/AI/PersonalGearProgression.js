'use strict';

const addon = require('../../../NativeAddon').createRequiredLoader([
    'botPersonalGearConstants', 'botPersonalGearIsAdventurer', 'botPersonalGearIsCGradeHelmet',
    'botPersonalGearIsMarketOnlyTier', 'botPersonalGearBaselineParams', 'botPersonalGearEvaluateGaps',
    'botPersonalGearNeedsBGradeReassess', 'botPersonalGearAcquisitionRank',
    'botPersonalGearGapSlotLookup', 'botPersonalGearEvalPriority',
    'botPersonalGearPrepEligible', 'botPersonalGearAllowsCGrade'
])();
const Data = invoke('GameServer/DataCache');
const Index = invoke('GameServer/Item/ItemTemplateIndex');
const StarterItemCatalog = require('../../Knowledge/StarterItemCatalog');
const { GRADES: RANKS } = invoke('GameServer/Bot/AI/GearGradeRule');

const { preparedLevel: PREPARED_LEVEL } = addon.botPersonalGearConstants();

const adventurer = (state = {}) => addon.botPersonalGearIsAdventurer(
    Boolean(state.stats?.craftStationId),
    state.activity ? String(state.activity) : undefined,
    Boolean(state.stats?.craftShop),
    Number(state.stats?.generatedIndex)
);

const personal = (state = {}) => adventurer(state) && !invoke('GameServer/Clan/ClanSupplyPolicy').hasWarehouse(state);
const isCGradeHelmet = (item) => addon.botPersonalGearIsCGradeHelmet(item?.etc?.rank ? String(item.etc.rank) : undefined, Number(item?.etc?.slot));
const levelNum = (state) => (state?.level === undefined ? Number.NaN : Number(state.level));

function assess(state = {}, minimumRank = null) {
    if (!adventurer(state)) return { required: false, gaps: new Map() };
    const Planner = invoke('GameServer/Bot/AI/GearAcquisitionPlanner');
    const Gear = invoke('GameServer/Bot/AI/BotGear');
    const Compatibility = invoke('GameServer/Bot/AI/BotEquipmentCompatibility');
    const classId = Number(state.stats?.classId ?? state.classId ?? 0), role = Planner.roleFor(state);
    const params = addon.botPersonalGearBaselineParams(Number(state.level) || 1, minimumRank ?? undefined);
    const baseline = Gear.planFor({ classId, level: params.baselineLevel }, { shared: true });
    const starters = StarterItemCatalog.snapshotIds(Data.newbieItems, assess, true);
    const equipped = new Map();
    for (const row of Object.values(state.inventory || {})) {
        const item = Index.find(Data.items, row.selfId);
        if (!item || !Planner.equipmentCandidate(item, state, role)) continue;
        for (const slot of Planner.equippedSlotsFor(row, item.etc?.slot)) equipped.set(slot, item);
    }
    const weapon = equipped.get(7) || equipped.get(14), twoHanded = !!equipped.get(14);
    const entries = [];
    for (const entry of baseline.items) {
        const slot = Number(entry.slot);
        if (slot === 8 && twoHanded) continue;
        let current = Compatibility.isWeaponSlot(slot) ? weapon
            : equipped.get(slot) || ([10, 11].includes(slot) ? equipped.get(15) : null);
        if (slot === 15 && !current && equipped.has(10) && equipped.has(11)) {
            const chest = equipped.get(10), legs = equipped.get(11);
            current = {
                selfId: chest.selfId,
                starterKit: starters.has(Number(chest.selfId)) || starters.has(Number(legs.selfId)),
                etc: {
                    slot: 15,
                    rank: RANKS[Math.min(RANKS.indexOf(chest.etc?.rank || 'none'), RANKS.indexOf(legs.etc?.rank || 'none'))],
                    mp: Number(chest.etc?.mp || 0) + Number(legs.etc?.mp || 0)
                },
                stats: { pDef: Number(chest.stats?.pDef || 0) + Number(legs.stats?.pDef || 0) }
            };
        }
        const reference = Index.find(Data.items, entry.selfId);
        const minScore = params.level < 20 && reference ? Planner.itemScore(reference, role, classId) : 0;
        const starter = Boolean(current && (current.starterKit || starters.has(Number(current.selfId))));
        const currentScore = current && params.level < 20 && !starter ? Planner.itemScore(current, role, classId) : 0;
        entries.push({
            slot,
            empty: !current,
            currentRank: current?.etc?.rank ? String(current.etc.rank) : undefined,
            currentStarter: starter,
            currentScore,
            minScore
        });
    }
    const evaluated = addon.botPersonalGearEvaluateGaps(params.level, params.rank, twoHanded, entries);
    const gaps = new Map(evaluated.gaps.map((g) => [g.slot, g]));
    return { required: evaluated.required, gaps, starters, role, classId, rank: params.rank };
}

const acquisitionAssessment = (state = {}, current = assess(state)) => (
    addon.botPersonalGearNeedsBGradeReassess(Boolean(current.required), Number(state.level)) ? assess(state, 3) : current
);

const marketOnly = (state, item, assessment = null) => (
    addon.botPersonalGearIsMarketOnlyTier(Number(item?.etc?.slot), item?.etc?.rank ? String(item.etc.rank) : undefined)
    && Boolean((assessment || acquisitionAssessment(state)).required)
);

function acquisitionRankFor(state = {}, assessment = null) {
    const rank = invoke('GameServer/Bot/AI/GearAcquisitionPlanner').gradeForLevel(state.level);
    if (!assessment && RANKS.indexOf(rank) <= 2) return rank;
    const cur = assessment || assess(state);
    return addon.botPersonalGearAcquisitionRank(String(rank), Boolean(cur.required), cur.rank ?? undefined);
}

function gapFor(slot, assessment) {
    const hit = addon.botPersonalGearGapSlotLookup(Number(slot), [...assessment.gaps.keys()]);
    return hit === undefined ? null : assessment.gaps.get(hit) || null;
}

function priority(item, slot, assessment) {
    const gap = gapFor(slot, assessment);
    if (!gap) return 0;
    const isStarter = assessment.starters.has(Number(item.selfId));
    const score = gap.rank === 0 && !isStarter
        ? invoke('GameServer/Bot/AI/GearAcquisitionPlanner').itemScore(item, assessment.role, assessment.classId)
        : 0;
    return addon.botPersonalGearEvalPriority(
        item.etc?.rank ? String(item.etc.rank) : undefined, isStarter, score, gap.rank, gap.minScore, gap.priority
    );
}

const preparing = (state, assessment) => (
    addon.botPersonalGearPrepEligible(personal(state), levelNum(state)) && !(assessment || assess(state)).required
);
const preparation = (state, assessment) => (preparing(state, assessment) ? futureState(state) : null);
const allowsCGradeAcquisition = (state) => adventurer(state) && addon.botPersonalGearAllowsCGrade(
    true, Number(state.level), Number(state.level) >= 40 ? false : personal(state)
);

function futureState(state) {
    const exp = Number(Data.experience[PREPARED_LEVEL - 1]);
    const next = { ...state, level: PREPARED_LEVEL, exp, stats: { ...state.stats, exp } };
    next.inventory = invoke('GameServer/Bot/AI/GearAcquisitionPlanner').equipInventoryUpgrades(next, state.inventory);
    return next;
}

function preparedAmounts(state) {
    if (!addon.botPersonalGearPrepEligible(personal(state), levelNum(state))) return {};
    if (!Object.values(state.inventory || {}).some((row) => Number(row.amount) > 0 && Index.find(Data.items, row.selfId)?.etc?.rank === 'c')) return {};
    const reserved = {};
    for (const row of Object.values(futureState(state).inventory)) {
        if (Index.find(Data.items, row.selfId)?.etc?.rank === 'c' && row.equippedCount > 0) reserved[row.selfId] = Number(row.equippedCount);
    }
    return reserved;
}

module.exports = { personal, adventurer, assess, acquisitionAssessment, marketOnly, acquisitionRankFor, gapFor, priority, PREPARED_LEVEL, preparing, preparation, preparedAmounts, allowsCGradeAcquisition, isCGradeHelmet };
