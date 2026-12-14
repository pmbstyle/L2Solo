const { isDeepStrictEqual } = require('node:util');
const addon = require('../../../NativeAddon').createRequiredLoader([
    'botAiGearEquippedSlotsFor', 'botAiGearItemScore', 'botAiGearIsRealCatalogItem', 'botAiGearSuitable',
    'botAiGearOwnedItemFitsBuild', 'botAiGearIsSlotUpgrade', 'botAiGearCurrentSlotScore', 'botAiGearEquipmentCandidate',
    'botAiGearEquipmentItemBetter', 'botAiGearProgressionPriceCap', 'botAiGearCombatReadiness',
    'botAiGearPartyNeedAssessment', 'botAiGearSourceEffort', 'botAiGearSourceFloorsBelow', 'botAiGearEquipUpgrades',
    'botAiGearShortlistIndices', 'botAiGearOpportunityScore', 'botAiGearPickPreferredCandidate',
    'botAiGearFilterPreferredCandidates', 'botAiGearChooseBridgeIndex', 'botAiGearStaticNpcUpgrade',
    'botAiGearWithinExpectedKillLimit', 'botAiGearRecoveryWake',
    'botAiGearEquipmentTargetFulfilled', 'botAiGearIsClanOwnedPlan', 'botAiGearDirectPlanFailure',
    'botAiGearPartyRouteFailure', 'botAiGearCraftPlanFailure', 'botAiGearLevelingRecovery',
    'botAiGearIsPlanSourceEligible', 'botAiGearReplanContext', 'botAiGearFinalizeMetadata',
    'botAiGearShouldFinishPreviousPlan', 'botAiGearScoreSpot', 'botAiGearSameObjective',
    'botAiGearRetargetPlan', 'botAiGearDecideRawPlanStrategy', 'botAiGearAbandonAcquisition',
    'botAiGearClanGoalPlanLocked', 'botAiGearClanPlanKeptAgainst', 'botAiGearDecideNoGradeStrategy'
])();
const Sources = require('../../Items/ItemAcquisitionCatalog');
const ClanCrafting = require('../../Clan/ClanCraftingPolicy');
const ItemTemplateIndex = require('../../Item/ItemTemplateIndex');
const GameCatalogue = require('../../Knowledge/GameDataCatalogue').native();
const DataCache = invoke('GameServer/DataCache');
const C4RecipeItems = invoke('GameServer/Items/C4RecipeItems');
const C4DualSwordCombinations = invoke('GameServer/Items/C4DualSwordCombinations');
const ProgressionRates = invoke('GameServer/ProgressionRates');
const BotRoles = invoke('GameServer/Bot/AI/BotRoles');
const LevelingRoutes = invoke('GameServer/Bot/AI/LevelingRoutes');
const HuntEfficiency = invoke('GameServer/Bot/AI/BotHuntEfficiency');
const BotEquipmentCompatibility = invoke('GameServer/Bot/AI/BotEquipmentCompatibility');
const { GRADES: RANKS, rankOf: rankIndex, gradeForLevel } = invoke('GameServer/Bot/AI/GearGradeRule');
const CraftShopService = invoke('GameServer/Bot/Economy/CraftShopService');
// Common materials have hundreds of sources. Retain only their sorted index
// positions per shared input key, rather than a plain source object per row.
// ARCH-NOTE: PERF on 1,000 native states/2,045 spots: retained heap plus
// numeric backing falls 37.80 -> 6.78 MB; all source rows/order/targets match.
// Mean lookup 0.49 -> 0.62 ms. FIFO/key semantics stay intact; per-decision
// sourceCache still shares the plain result until that decision returns.
const MAX_RESOLVED_SOURCE_CACHE = 128;
const MAX_SOURCE_YIELDS = 16384;
let sourceIndexCache = { byItemId: null, resolved: new Map(), yields: new Map(),
    plainYields: new Map(), deepYields: new Map(), plainRatesKey: null, huntable: new Map() };
const GearAcquisitionPlannerNative = require('./GearAcquisitionPlannerNative');
const BotGear = invoke('GameServer/Bot/AI/BotGear');
const PurchaseFunding = invoke('GameServer/Bot/Economy/PurchaseFunding');
const GearLifecycle = invoke('GameServer/Bot/AI/GearLifecycle');
const Progression = invoke('GameServer/Bot/AI/PersonalGearProgression');
const MarketOpportunity = invoke('GameServer/Bot/Economy/MarketOpportunity');
const OfferOrder = require('../Economy/OfferOrder');
const SpotIndex = require('./SpotIndex');
const SpotSearch = require('./SpotSearch');
const SpotEconomics = require('../Economy/SpotEconomics');
const NpcShopBuyLists = invoke('GameServer/World/Generics/NpcShopBuyLists');
const BotRaidSafety = invoke('GameServer/Bot/AI/BotRaidSafety');
const BotHuntingTargetPolicy = invoke('GameServer/Bot/AI/BotHuntingTargetPolicy');
const Diagnostics = require('../Economy/EconomyDiagnostics');
const BotTargetScorer = invoke('GameServer/Bot/AI/BotTargetScorer');
const BotTargetMatchup = invoke('GameServer/Bot/AI/BotTargetMatchup');
const InventorySummary = invoke('GameServer/Bot/Population/InventorySummary');
const SpotRiskPolicy = invoke('GameServer/Bot/Population/SpotRiskPolicy');
const BotHuntingGroundPolicy = invoke('GameServer/Bot/AI/BotHuntingGroundPolicy');
const Trace = require('../DecisionTrace');

const ARMOR_SLOTS = new Set([6, 9, 10, 11, 12, 15]);
const JEWEL_SLOTS = new Set([1, 2, 3, 4, 5]);
// Saved plans older than this version are re-planned (BotLifeState, ClanEquipmentPlanner).
// 17: the income model is the bot's measured hour value (BotHuntEfficiency.hourValue).
const RATE_MODEL_VERSION = 17;
const RAID_MIN_ROSTER_LABOR = 7;
const DIRECT_FAILURE_RESOLVE_LIMIT = 8;
const PARTY_ROUTE_FAILURE_ATTEMPT_LIMIT = 2;
const PAIRED_SLOTS = Object.freeze({ 1: 2, 2: 1, 4: 5, 5: 4 });
const NPC_GEAR_MAX_RANK = 'd';

function rateProfileSignature() {
    const rates = ProgressionRates.profile();
    return [rates.preset, rates.drop, rates.spoil, rates.adena].join(':');
}

function withRateProfile(plan) {
    if (!plan || typeof plan !== 'object') return plan;
    return {
        ...plan,
        rateModelVersion: RATE_MODEL_VERSION,
        rateProfileSignature: rateProfileSignature()
    };
}

const optClassId = (v) => (v === null || v === undefined || v === '' ? undefined : ((n) => (Number.isInteger(n) && n >= 0 ? n : undefined))(Number(v)));

function packItem(item = {}) {
    const etc = item.etc || {}, stats = item.stats || {}, tpl = item.template || {};
    return {
        selfId: Number(item.selfId || 0), slot: Number(etc.slot || 0), rank: String(etc.rank || 'none'),
        kind: String(tpl.kind || ''), name: String(tpl.name ?? ''), pAtk: Number(stats.pAtk || 0),
        mAtk: Number(stats.mAtk || 0), pDef: Number(stats.pDef || 0), mDef: Number(stats.mDef || 0),
        mp: Number(etc.mp || 0), maxMp: Number(stats.maxMp ?? etc.mp ?? 0),
        price: Number(tpl.price || 0), isReal: isRealCatalogItem(item)
    };
}

function packRecoveryEntry(e = {}) {
    return {
        targetId: Number(e.targetId || 0),
        npcId: e.npcId != null ? Number(e.npcId) : undefined,
        itemId: e.itemId != null ? Number(e.itemId) : undefined,
        reason: String(e.reason || ''), failedAt: Number(e.failedAt || 0),
        until: e.until != null ? Number(e.until) : undefined,
        wake: Array.isArray(e.wake) ? e.wake.map(Number) : undefined
    };
}

function packPlan(plan) {
    if (!plan || typeof plan !== 'object') return null;
    const amtObj = plan.acquisitionProgress?.amounts, lr = plan.levelingRecovery, tp = plan.targetProgress;
    return {
        status: plan.status ? String(plan.status) : undefined, strategy: plan.strategy ? String(plan.strategy) : undefined,
        reason: plan.reason ? String(plan.reason) : undefined, grade: plan.grade ? String(plan.grade) : undefined,
        plannedForLevel: Number(plan.plannedForLevel || 0), rateModelVersion: Number(plan.rateModelVersion || 0),
        rateProfileSignature: String(plan.rateProfileSignature || ''), expectedKills: Number(plan.expectedKills || 0),
        expectedEffort: Number(plan.expectedEffort || 0),
        expectedKillsLimit: plan.expectedKillsLimit != null ? Number(plan.expectedKillsLimit) : undefined,
        startedAt: plan.startedAt != null ? Number(plan.startedAt) : undefined,
        partyNeed: plan.partyNeed ? String(plan.partyNeed) : undefined,
        partyNeedReason: plan.partyNeedReason ? String(plan.partyNeedReason) : undefined,
        requiresParty: plan.requiresParty === true, targetSelfId: Number(plan.target?.selfId || 0),
        targetSlot: Number(plan.target?.slot || 0),
        combineResultId: plan.combine?.resultId != null ? Number(plan.combine.resultId) : undefined,
        nextSpotId: plan.next?.spotId != null ? String(plan.next.spotId) : undefined,
        nextNpcId: Number(plan.next?.npcId || 0), nextItemId: Number(plan.next?.itemId || 0),
        nextSourceKind: plan.next?.sourceKind ? String(plan.next.sourceKind) : undefined,
        nextRaidBoss: plan.next?.raidBoss === true, nextRaidBossTemplateId: Number(plan.next?.raidBossTemplateId || 0),
        clanId: Number(plan.clanGoal?.clanId || 0), clanGoalKey: String(plan.clanGoal?.goalKey || ''),
        weaponBridge: plan.weaponBridge === true,
        targetProgress: tp ? { npcId: Number(tp.npcId || 0), resolves: Number(tp.resolves || 0), targetKills: Number(tp.targetKills || 0) } : undefined,
        recoveryTargets: Array.isArray(plan.recoveryTargets) ? plan.recoveryTargets.map(packRecoveryEntry) : undefined,
        levelingRecovery: lr ? {
            reason: String(lr.reason || ''), startedAt: Number(lr.startedAt || 0), resumeLevel: Number(lr.resumeLevel || 1),
            resumeExp: Number(lr.resumeExp || 0), targetId: Number(lr.targetId || 0), npcId: Number(lr.npcId || 0),
            spotId: lr.spotId != null ? String(lr.spotId) : undefined
        } : undefined,
        progBaselineLevel: plan.progressionBaseline?.level != null ? Number(plan.progressionBaseline.level) : undefined,
        progBaselineExp: plan.progressionBaseline?.exp != null ? Number(plan.progressionBaseline.exp) : undefined,
        stallKills: plan.stall?.kills != null ? Number(plan.stall.kills) : undefined,
        hasAcquisitionProgress: Boolean(plan.acquisitionProgress),
        acquisitionProgressAmounts: amtObj ? Object.entries(amtObj).map(([id, amount]) => ({ id, amount: Number(amount || 0) })) : undefined
    };
}

function unpackRecoveryEntry(e) {
    const out = { targetId: e.targetId, npcId: e.npcId ?? null, reason: e.reason, failedAt: e.failedAt };
    if (e.itemId !== undefined) out.itemId = e.itemId;
    if (e.until !== undefined) out.until = e.until;
    if (e.wake !== undefined) out.wake = e.wake;
    return out;
}

function unpackLevelingRecovery(lr) {
    return lr ? { ...lr, spotId: lr.spotId ?? null } : null;
}

function withinExpectedKillLimit(plan, maxExpectedKills = Infinity) {
    return addon.botAiGearWithinExpectedKillLimit(
        String(plan?.strategy || ''), plan?.expectedEffort != null ? Number(plan.expectedEffort) : undefined,
        plan?.expectedKills != null ? Number(plan.expectedKills) : undefined,
        plan?.expectedKillsLimit != null ? Number(plan.expectedKillsLimit) : undefined,
        maxExpectedKills === Infinity ? undefined : Number(maxExpectedKills)
    );
}

function catalogItem(selfId) {
    return ItemTemplateIndex.findLast(DataCache.items, selfId, catalogItem) || null;
}

function catalogNpc(selfId) {
    return ItemTemplateIndex.find(DataCache.npcs, selfId) || null;
}

function isRealCatalogItem(item = {}) {
    const selfId = Number(item.selfId || 0);
    const isQuest = item.template?.kind === 'Other.Quest'
        || catalogItem(selfId)?.template?.kind === 'Other.Quest';
    return addon.botAiGearIsRealCatalogItem(selfId, item.template?.name ?? null, Boolean(isQuest));
}

function roleFor(state = {}) {
    if (BotRoles.isSpoiler(state)) return 'spoiler';
    return state.party?.role || state.stats?.role || BotRoles.inferRole({
        classId: Number(state.stats?.classId || state.classId || 0), characterId: state.characterId
    }) || 'dps';
}

function excludedTargetIds(options = {}) {
    return new Set((options.excludedTargetIds || []).map(Number).filter((selfId) => selfId > 0));
}

function classIdFor(state = {}) {
    return Number(state.stats?.classId ?? state.classId ?? 0);
}

function pairedSlots(slot) {
    const value = Number(slot || 0);
    return PAIRED_SLOTS[value] ? [value, PAIRED_SLOTS[value]].sort((a, b) => a - b) : [value];
}

function equippedSlotsFor(entry = {}, fallbackSlot = 0) {
    return addon.botAiGearEquippedSlotsFor(
        entry.amount != null ? Number(entry.amount) : undefined,
        Number(entry.slot || 0),
        Number(fallbackSlot || 0),
        Boolean(entry.equipped),
        Array.isArray(entry.equippedSlots) ? entry.equippedSlots.map(Number) : undefined
    );
}


function isCraftService(state = {}) {
    return state.activity === 'crafting'
        && !!state.stats?.craftShop
        && (Boolean(state.stats?.craftStationId) || Number(state.stats?.generatedIndex || 0) >= 10000);
}

function inventoryMap(inventory = {}) {
    return Array.isArray(inventory)
        ? new Map(inventory.map((item) => [Number(item.selfId), Number(item.amount || 0)]))
        : new Map(Object.values(inventory).map((item) => [Number(item.selfId), Number(item.amount || 0)]));
}

function inventoryItems(inventory = {}) {
    const rows = Array.isArray(inventory) ? inventory : Object.values(inventory);
    return rows.flatMap((row) => {
        if (Number(row?.amount || 0) < 1) return [];
        const item = catalogItem(row.selfId);
        return item ? [item] : [];
    });
}

function equippedInventoryItems(inventory = {}) {
    const rows = Array.isArray(inventory) ? inventory : Object.values(inventory);
    return rows.flatMap((row) => {
        if (Number(row?.amount || 0) < 1) return [];
        const item = catalogItem(row.selfId);
        if (!item) return [];
        return equippedSlotsFor(row, item.etc?.slot).map((slot) => ({
            ...item,
            etc: { ...(item.etc || {}), slot }
        }));
    });
}

function hasEquippedTwoHandedWeapon(state = {}) {
    return equippedInventoryItems(state.inventory).some((item) => (
        Number(item.etc?.slot || 0) === 14
        && String(item.template?.kind || '').startsWith('Weapon.')
    ));
}

function missingRequiredDualSword(state = {}, role = roleFor(state), classId = classIdFor(state)) {
    const allowedKinds = BotEquipmentCompatibility.weaponKindsFor(role, classId);
    if (allowedKinds.length !== 1 || allowedKinds[0] !== 'Weapon.Dual') return false;
    return !equippedInventoryItems(state.inventory).some((item) => item.template?.kind === 'Weapon.Dual');
}

function itemScore(item, role, classId) {
    return addon.botAiGearItemScore(packItem(item), String(role || ''), optClassId(classId));
}

function recoveryWake(state = {}) {
    return addon.botAiGearRecoveryWake(
        Number(state.level || 1),
        equippedInventoryItems(state.inventory).map(packItem),
        Boolean(state.party?.partyId)
    );
}

// One planner decision judges the same bot against every candidate source
// (partyNeedAssessmentForSource per drop source, per material source), and
// its readiness depends only on the bot. Like ClanRaidPolicy's per-pass
// readiness cache, it is computed once per bot object for the duration of
// one planner decision (see readinessScoped below). Within a
// call the planner changes equipment only on copied states/inventories.
let readinessScope = null;
const MAX_SOURCE_ASSESSMENTS = 128;
const SUPPORT_ROLES = new Set(['healer', 'buffer']);
const SOURCE_ASSESSMENTS = Object.freeze({
    missing_weapon: Object.freeze({ need: 'required', reason: 'missing_weapon' }),
    unprepared_support: Object.freeze({ need: 'required', reason: 'unprepared_support' }),
    underleveled: Object.freeze({ need: 'required', reason: 'underleveled' }),
    tight_level_margin: Object.freeze({ need: 'preferred', reason: 'tight_level_margin' }),
    solo_ready: Object.freeze({ need: 'solo_ok', reason: 'solo_ready' })
});

function readinessRecord(state) {
    if (!readinessScope || !state || typeof state !== 'object') return null;
    let record = readinessScope.get(state);
    if (!record) {
        record = { readiness: computeCombatReadiness(state), assessments: null };
        readinessScope.set(state, record);
    }
    return record;
}

function combatReadiness(state = {}) {
    const record = readinessRecord(state);
    return record ? { ...record.readiness } : computeCombatReadiness(state);
}

function computeCombatReadiness(state = {}) {
    const role = roleFor(state);
    const classId = classIdFor(state);
    const interimClassId = BotEquipmentCompatibility.interimClassIdFor(classId);
    const interimRole = interimClassId
        ? roleFor({ ...state, party: null, stats: { ...(state.stats || {}), classId: interimClassId, role: undefined } })
        : role;
    return addon.botAiGearCombatReadiness(
        Number(state.level || 1),
        String(role || ''),
        optClassId(classId),
        String(interimRole || ''),
        equippedInventoryItems(state.inventory).map(packItem)
    );
}

function suitable(item, state, role, requiredRank = gradeForLevel(state.level)) {
    if (!item) return false;
    const slot = Number(item.etc?.slot || 0);
    return addon.botAiGearSuitable(
        packItem(item),
        String(role || ''),
        optClassId(classIdFor(state)),
        String(requiredRank || 'none'),
        slot === 8 && hasEquippedTwoHandedWeapon(state)
    );
}

// Compatibility and the acquisition ceiling, independent of a desired grade.
// Shared wish targets/recovery can buy a useful lower-grade improvement.
function considerable(item, state = {}, role = roleFor(state), acquisitionRank = Progression.acquisitionRankFor(state)) {
    const rank = String(item?.etc?.rank || 'none').toLowerCase();
    return Sources.hasSource(item?.selfId) && RANKS.includes(rank) && rankIndex(rank) <= rankIndex(acquisitionRank)
        && suitable(item, state, role, rank);
}

// The C preparation lifts the ceiling to its level's grade, as for the wish
// that chose the target; only a target above the plain one pays the assess.
function acquisitionTargetAllowed(state = {}, plan = {}) {
    const target = catalogItem(plan?.combine?.resultId || plan?.target?.selfId);
    if (target && Progression.marketOnly(state, target)
        && (plan.strategy !== 'market' || !(Number(plan.market?.price) > 0)
            || Number(plan.market.price) > PurchaseFunding.budget(state))) return false;
    const rank = rankIndex(target?.etc?.rank);
    return !target || rank <= rankIndex(Progression.acquisitionRankFor(state))
        || rank <= rankIndex(gradeForLevel(Progression.PREPARED_LEVEL)) && Progression.preparing(state);
}

function missingPairedMilestoneSlot(state, item, progression) {
    const slot = Number(item?.etc?.slot || 0);
    if (!progression.required || rankIndex(item.etc?.rank) < (progression.rank || 2) || !PAIRED_SLOTS[slot]) return 0;
    const worn = equippedSlotsFor(state.inventory?.[item.selfId], slot);
    return pairedSlots(slot).find(side => progression.gaps.has(side) && !worn.includes(side)) || 0;
}

function ownedItemFitsBuild(item, role, classId) {
    return Boolean(item) && addon.botAiGearOwnedItemFitsBuild(packItem(item), String(role || ''), optClassId(classId));
}

function isSlotUpgrade(item, ownedItems, role, classId) {
    return Boolean(item) && addon.botAiGearIsSlotUpgrade(
        packItem(item), ownedItems.map(packItem), String(role || ''), optClassId(classId)
    );
}

function slotPriority(item) {
    const slot = Number(item?.etc?.slot || 0);
    if (BotEquipmentCompatibility.isWeaponSlot(slot)) return 8;
    if (ARMOR_SLOTS.has(slot)) return 4;
    return JEWEL_SLOTS.has(slot) ? 1 : 0;
}

function currentSlotScore(item, ownedItems = [], role, classId) {
    return item ? addon.botAiGearCurrentSlotScore(
        packItem(item), ownedItems.map(packItem), String(role || ''), optClassId(classId)
    ) : 0;
}

function candidateEffort(candidate, state, options = {}) {
    const item = candidate?.item;
    if (!item) return Infinity;
    const spots = options.spots || [];
    const offer = marketOfferForTarget(item, state, options);
    const marketEffortValue = offer
        ? (PurchaseFunding.spendable(state, options.buyOrderEscrow, { upperBound: true }) >= Number(offer.price || 0)
            ? 4
            : marketEffort(offer, state))
        : Infinity;
    // A few callers only ask for a deterministic preferred item (tests,
    // diagnostics and a pre-route preview). Do not scan every NPC reward and
    // every component tree when no spot atlas is available.
    if (!spots.length) return marketEffortValue;
    const direct = bestDirectSource(item.selfId, spots, state, options);
    const directEffort = direct ? sourceEffort(direct, state, options) : Infinity;
    if (!candidate.recipe) return Math.min(directEffort, marketEffortValue);

    // Price NPC-bought blacksmith inputs before filtering out recipes whose
    // drop sources have become too low-level for the buyer.
    const blades = combinationPurchase(candidate.recipe, state, options);
    const bladeEffort = blades
        ? 8 + (blades.cost <= PurchaseFunding.spendable(state, options.buyOrderEscrow, { upperBound: true })
            ? 4 : blades.cost / expectedAdenaPerKill(state))
        : Infinity;

    const allowedRecipeIds = options.allowedRecipeIds || stationRecipeIds();
    let missingRoute = false;
    const materialEffort = missingMaterials(candidate.recipe, state.inventory)
        .filter((material) => material.missing > 0)
        .reduce((sum, material) => {
            const source = farmSourceForMaterial(material.selfId, state, spots, allowedRecipeIds, material.missing, new Set(), options);
            if (!source) {
                missingRoute = true;
                return sum;
            }
            return sum + source.effort;
        }, 8);
    return Math.min(directEffort, marketEffortValue, bladeEffort, missingRoute ? Infinity : materialEffort);
}

function shortlistCandidates(candidates = [], options = {}) {
    if (options.recipeId) return candidates;
    const indices = addon.botAiGearShortlistIndices(
        candidates.map((c, index) => ({
            index,
            selfId: Number(c.item.selfId || 0),
            slot: Number(c.item.etc?.slot || 0),
            price: Number(c.item.template?.price || 0)
        })),
        false,
        Number(options.shortlistOffset || 0)
    );
    return indices.map((i) => candidates[i]);
}

function progressionPriceCap(rank, level) {
    return addon.botAiGearProgressionPriceCap(String(rank || ''), Number(level || 1));
}

function opportunityScore(candidate, state, options = {}, precomputedEffort = undefined) {
    const role = roleFor(state);
    const classId = classIdFor(state);
    const ownedItems = inventoryItems(state.inventory);
    const effort = precomputedEffort === undefined
        ? candidateEffort(candidate, state, options)
        : precomputedEffort;
    return addon.botAiGearOpportunityScore(
        itemScore(candidate.item, role, classId),
        currentSlotScore(candidate.item, ownedItems, role, classId),
        slotPriority(candidate.item),
        Number(candidate.item.template?.price || 0),
        Number(effort),
        Boolean(candidate.recipe)
    );
}

function equipmentCandidate(item, state, role = roleFor(state)) {
    if (!item) return false;
    const slot = Number(item.etc?.slot || 0);
    return addon.botAiGearEquipmentCandidate(
        packItem(item),
        Number(state.level || 1),
        String(role || ''),
        optClassId(classIdFor(state)),
        slot === 8 && hasEquippedTwoHandedWeapon(state)
    );
}
function equipmentItemBetter(item, current, role, classId) {
    return addon.botAiGearEquipmentItemBetter(
        packItem(item),
        current ? packItem(current) : undefined,
        String(role || ''),
        optClassId(classId)
    );
}

// An entry equipping never touches: no paperdoll slot in its template or its
// own record, worn in no slot, no per-copy instances (InventorySummary.
// completeInstances skips a stackable one). It is never a candidate, never
// a conflict and never worn, so its answer is its copy (passCopy).
function passesThrough(value, item) {
    return !(Number(item?.etc?.slot || 0) > 0) && !(Number(value?.slot || 0) > 0)
        && !(Array.isArray(value?.equippedSlots) && value.equippedSlots.some(slot => Number(slot) > 0))
        && (value?.stackable === true || !Array.isArray(value?.instances));
}
function passCopy(value) {
    return { ...value, ...(Array.isArray(value?.equippedSlots) ? { equippedSlots: [...value.equippedSlots] } : {}) };
}
// The answers of the latest equips (equipInventoryUpgrades), newest last. One
// reads, besides the catalogue: the role (roleFor), the class, the grade of
// the level, whether the state's own bag wears a two-handed weapon (a
// shield's suitability: read only for a shield user whose bag holds one) and the bag's
// gear entries (in order, by value; the others pass through, passesThrough).
// A cold hunt window equips the same gear each round, twice
// (BotLifeState.prepareResolve). Kept by count, not by bot; a new catalogue
// (DataCache.items or newbieItems replaced or grown) drops them all.
const EQUIP_ANSWERS = 16;
let equipAnswers = { items: null, length: 0, newbie: null, rows: [] };
// The gear a bot wears from its bag. The piece a shot kit holds to crystallize
// (ItemDisposition.kitGear) is not worn: one unworn, unenchanted copy is kept out of
// the choice and comes back as it was; a copy already worn stays worn.
function equipInventoryUpgrades(state = {}, inventory = {}) {
    const id = invoke('GameServer/Bot/Economy/ItemDisposition').kitGear(state), held = id ? inventory?.[id] : null;
    if (!held || !(Number(held.amount) > Number(held.equippedCount || (held.equipped ? 1 : 0)))) return equipFrom(state, inventory);
    const instances = held.instances;
    const kept = Array.isArray(instances) ? instances.filter(row => !row.equipped && !Number(row.enchant))
        .sort((a, b) => Number(b.id) - Number(a.id))[0] : !Number(held.enchant) ? {} : null;
    if (!kept) return equipFrom(state, inventory);
    const visible = { ...inventory };
    if (Number(held.amount) === 1) delete visible[id];
    else visible[id] = { ...held, amount: Number(held.amount) - 1,
        ...(instances ? { instances: instances.filter(row => row.id !== kept.id) } : {}) };
    const selected = equipFrom({ ...state, inventory: visible }, visible);
    const chosen = selected[id] || { ...held, equipped: false, equippedCount: 0, equippedSlots: [] };
    return { ...selected, [id]: { ...chosen, amount: Number(held.amount),
        ...(instances ? { instances: instances.map(row => row.id === kept.id ? { ...row, equipped: false }
            : chosen.instances?.find(item => item.id === row.id) || row) } : {}) } };
}
function equipFrom(state, inventory) {
    const role = roleFor(state);
    const classId = classIdFor(state);
    const entries = Object.entries(inventory || {});
    const gear = [];
    let shield = false;
    for (const [key, value] of entries) {
        const item = ItemTemplateIndex.find(DataCache.items, value?.selfId);
        if (passesThrough(value, item)) continue;
        // A gear entry under another key than its id: equip writes its id's key.
        if (key !== String(value?.selfId)) return equipUpgradesOf(state, inventory, role, classId);
        if (Number(item?.etc?.slot) === 8) shield = true;
        gear.push([key, value]);
    }
    const grade = gradeForLevel(state.level);
    const twoHanded = shield && BotEquipmentCompatibility.usesShield(role, classId) ? hasEquippedTwoHandedWeapon(state) : null;
    if (equipAnswers.items !== DataCache.items || equipAnswers.length !== DataCache.items?.length
        || equipAnswers.newbie !== DataCache.newbieItems) {
        equipAnswers = { items: DataCache.items, length: DataCache.items?.length, newbie: DataCache.newbieItems, rows: [] };
    }
    const rows = equipAnswers.rows;
    let row = null;
    for (let at = rows.length - 1; at >= 0 && !row; at--) {
        const held = rows[at];
        if (held.role === role && held.classId === classId && held.grade === grade && held.twoHanded === twoHanded
            && held.gear.length === gear.length
            && held.gear.every(([key, value], index) => key === gear[index][0] && isDeepStrictEqual(value, gear[index][1]))) row = held;
    }
    if (Diagnostics.active()) Diagnostics.count('equip_upgrades', 'answers', row ? 'hit' : 'built');
    if (row) {
        return Object.fromEntries(entries.map(([key, value]) => [key, row.out.has(key) ? structuredClone(row.out.get(key)) : passCopy(value)]));
    }
    const next = equipUpgradesOf(state, inventory, role, classId);
    rows.push({ role, classId, grade, twoHanded, gear: gear.map(([key, value]) => [key, structuredClone(value)]),
        out: new Map(gear.map(([key]) => [key, structuredClone(next[key])])) });
    if (rows.length > EQUIP_ANSWERS) rows.shift();
    return next;
}
function equipUpgradesOf(state, inventory, role, classId) {
    const rawEntries = Object.values(inventory || {});
    let starters = null;
    const packed = rawEntries.map((entry) => {
        const item = ItemTemplateIndex.find(DataCache.items, entry?.selfId);
        const isWeapon = String(item?.template?.kind || '').startsWith('Weapon.');
        if (isWeapon && !starters) {
            starters = require('../../Knowledge/StarterItemCatalog').ids(DataCache.newbieItems, 'strict', classId);
        }
        return {
            item: item ? packItem(item) : { selfId: Number(entry?.selfId || 0), slot: Number(entry?.slot || 0), isReal: false },
            amount: Number(entry?.amount || 0),
            entrySlot: Number(entry?.slot || 0),
            equipped: Boolean(entry?.equipped),
            explicitSlots: Array.isArray(entry?.equippedSlots) ? entry.equippedSlots.map(Number) : undefined,
            isStarter: Boolean(isWeapon && starters?.has(Number(entry?.selfId)))
        };
    });
    const results = addon.botAiGearEquipUpgrades(
        packed, Number(state.level || 1), String(role || ''), optClassId(classId), hasEquippedTwoHandedWeapon(state)
    );
    const next = Object.fromEntries(Object.entries(inventory || {}).map(([key, value]) => [key, passCopy(value)]));
    for (let i = 0; i < results.length; i++) {
        const res = results[i], orig = rawEntries[res.entryIndex];
        if (!res.touched) continue;
        const k = String(orig.selfId);
        next[k] = {
            ...(next[k] || passCopy(orig)),
            equipped: res.equipped,
            equippedCount: res.equippedCount,
            equippedSlots: res.equippedSlots,
            slot: res.equipped ? res.slot : (next[k]?.slot ?? orig?.slot)
        };
    }
    Object.values(next).forEach((owned) => {
        if (!Array.isArray(owned?.instances)) return;
        Object.assign(owned, InventorySummary.completeInstances(owned));
    });
    return next;
}

function allowedCraftRecipe(recipe, provider) {
    return Sources.allowsRecipe(recipe, { station: !provider || provider.publicStation === true });
}

function preferredTarget(state = {}, options = {}) {
    const role = roleFor(state), classId = classIdFor(state);
    const progression = Progression.acquisitionAssessment(state);
    const missingDualSword = missingRequiredDualSword(state, role, classId);
    const owned = inventoryMap(state.inventory), ownedItems = inventoryItems(state.inventory);
    const craftRecipes = options.craftRecipes
        ? options.craftRecipes.filter((recipe) => recipe.type === 'dwarven' && allowedCraftRecipe(recipe, options.craftProviders?.[recipe.recipeId]))
        : CraftShopService.publishedStationRecipes().recipes;
    const recipes = [...craftRecipes, ...C4DualSwordCombinations.loadRecipes()]
        .filter((recipe) => allowedCraftRecipe(recipe, options.craftProviders?.[recipe.recipeId]))
        .map((recipe) => require('../../Clan/ClanCraftingPolicy').recipeForProvider(recipe, options.craftProviders?.[recipe.recipeId]));
    const recipeRank = options.recipeId
        ? String(ItemTemplateIndex.findRequired(DataCache.items || [], recipes.find((r) => Number(r.recipeId) === Number(options.recipeId))?.productId)?.etc?.rank || '')
        : null;
    const excluded = excludedTargetIds(options);
    if (!options.recipeId && !options.wishTargetId && progression.required && progression.rank === 3
        && rankIndex(gradeForLevel(state.level)) >= 4) {
        const ready = BotGear.currentRankRows(DataCache.items, gradeForLevel(state.level))
            .filter((item) => !excluded.has(Number(item.selfId)) && suitable(item, state, role, gradeForLevel(state.level))
                && Progression.priority(item, Number(item.etc?.slot), progression) > 0 && isSlotUpgrade(item, ownedItems, role, classId))
            .map((item) => ({ item, offer: marketOfferForTarget(item, state, { ...options, maxMarketPrice: PurchaseFunding.budget(state) }) }))
            .filter((row) => row.offer && Number(row.offer.price) <= PurchaseFunding.budget(state))
            .sort((left, right) => Number(left.offer.price) - Number(right.offer.price));
        if (ready.length) return { item: ready[0].item, slot: Number(ready[0].item.etc?.slot), recipe: null };
    }
    const excludedMaterials = new Set((options.excludedMaterialIds || []).map(Number));
    const acquisitionState = options.wishTargetId ? Progression.preparation(state, progression) || state : state;
    const selectedItem = options.wishTargetId && catalogItem(options.wishTargetId);
    const readyHigher = selectedItem && Progression.marketOnly(state, selectedItem, progression)
        && marketOfferForTarget(selectedItem, state, { ...options, maxMarketPrice: PurchaseFunding.budget(state) });
    const acquisitionRank = readyHigher ? gradeForLevel(state.level)
        : Progression.acquisitionRankFor(acquisitionState, acquisitionState === state ? progression : undefined);
    const closesC = progression.required && rankIndex(gradeForLevel(state.level)) > rankIndex('c');
    const targetSlotFor = (item) => Number(options.wishSlot || missingPairedMilestoneSlot(state, item, progression) || item.etc?.slot || 0);
    const rawItems = options.wishTargetId
        ? [catalogItem(options.wishTargetId)].filter(Boolean)
        : BotGear.currentRankRows(DataCache.items, recipeRank || acquisitionRank);
    const packedRecipes = recipes.map((r, index) => {
        const prov = options.craftProviders?.[r.recipeId];
        return {
            index, recipeId: Number(r.recipeId), productId: Number(r.productId),
            providerRank: !prov || prov.publicStation ? 2 : prov.known ? 1 : 0,
            successRate: Number(r.successRate || 0),
            needsExcludedMaterial: recipeNeedsExcludedMaterial(r, state, excludedMaterials)
        };
    });
    const packedItems = rawItems.map((item, index) => {
        const slot = targetSlotFor(item), paired = missingPairedMilestoneSlot(state, item, progression);
        return {
            index, item: packItem(item), slot, priority: closesC ? Progression.priority(item, slot, progression) : 1,
            marketOnly: Progression.marketOnly(state, item, progression), hasSource: Sources.hasSource(item.selfId),
            hasMarketOffer: Boolean(excludedMaterials.size && marketOfferForTarget(item, state, options)),
            missingPairedSlot: paired,
            hasEquippedWishSlot: Boolean(options.wishTargetId && PAIRED_SLOTS[options.wishSlot]
                && equippedSlotsFor(state.inventory?.[item.selfId], item.etc?.slot).includes(Number(options.wishSlot)))
        };
    });
    const filtered = addon.botAiGearFilterPreferredCandidates({
        recipes: packedRecipes, items: packedItems, ownedItems: ownedItems.map(packItem),
        ownedAmounts: [...owned.entries()].map(([id, amount]) => ({ id: String(id), amount })),
        level: Number(state.level || 1), role: String(role || ''), classId: optClassId(classId),
        acquisitionRank, requiredRank: recipeRank || acquisitionRank,
        wishTargetId: options.wishTargetId ? Number(options.wishTargetId) : undefined,
        wishSlot: options.wishSlot ? Number(options.wishSlot) : undefined,
        recipeId: options.recipeId ? Number(options.recipeId) : undefined,
        clanCrafting: Boolean(options.clanCrafting), closesC, missingDualSword,
        hasTwoHanded: hasEquippedTwoHandedWeapon(options.wishTargetId ? acquisitionState : state),
        excludedTargetIds: [...excluded]
    });
    if (!filtered.length) return null;
    const candidatePool = filtered.map((c) => ({
        item: rawItems[c.itemIndex], slot: c.slot, recipe: c.recipeIndex != null ? recipes[c.recipeIndex] : null
    }));
    const effortOptions = options.allowedRecipeIds ? options : { ...options, allowedRecipeIds: stationRecipeIds() };
    const liveAvailability = (options.spots || []).length > 0;
    const candidates = [];
    for (let offset = 0; ; offset += 3) {
        const batch = shortlistCandidates(candidatePool, { ...options, shortlistOffset: offset });
        if (!batch.length) break;
        candidates.push(...batch.map((candidate) => {
            const effort = candidateEffort(candidate, state, effortOptions);
            return { candidate, effort, score: opportunityScore(candidate, state, effortOptions, effort) };
        }));
        if (options.recipeId || !liveAvailability || candidates.some((entry) => Number.isFinite(entry.effort))) break;
    }
    const pickedIdx = addon.botAiGearPickPreferredCandidate(
        candidates.map((entry, index) => ({
            index, selfId: Number(entry.candidate.item.selfId || 0), slot: Number(entry.candidate.item.etc?.slot || 0),
            price: Number(entry.candidate.item.template?.price || 0), effort: entry.effort, score: entry.score
        })),
        liveAvailability, Number(state.characterId || 0)
    );
    return pickedIdx != null ? candidates[pickedIdx]?.candidate || null : null;
}

function preferredDropTarget(state = {}, options = {}) {
    const role = roleFor(state);
    const classId = classIdFor(state);
    const owned = inventoryMap(state.inventory);
    const excluded = excludedTargetIds(options);
    const candidates = BotGear.currentRankRows(DataCache.items, 'none')
        .filter((item) => Sources.hasSource(item.selfId) && suitable(item, state, role, 'none'))
        .filter((item) => !excluded.has(Number(item.selfId)))
        .filter((item) => Number(owned.get(Number(item.selfId)) || 0) < 1)
        .sort((a, b) => itemScore(b, role, classId) - itemScore(a, role, classId) || Number(b.template?.price || 0) - Number(a.template?.price || 0));
    // Live-route filter keyed on the atlas, not the crowd: see preferredTarget.
    if (!(options.spots || []).length) return candidates[0] || null;
    return candidates.find((item) => targetHasAvailableRoute(item, state, options)) || null;
}

function preferredNoGradeTarget(state = {}, options = {}) {
    const role = roleFor(state);
    const ownedItems = inventoryItems(state.inventory);
    const classId = Number(state.stats?.classId || state.classId || 0);
    const planned = BotGear.planFor({ classId, level: Math.max(GearLifecycle.GEAR_FOCUS_LEVEL, Number(state.level || 1)) });
    const uniqueItems = new Set();
    const excluded = excludedTargetIds(options);

    const candidates = planned.items
        .map((desired) => ItemTemplateIndex.find(DataCache.items, desired.selfId))
        .filter(isRealCatalogItem)
        .filter(item => Sources.hasSource(item.selfId))
        .filter((item) => !excluded.has(Number(item.selfId)))
        .filter((item) => {
            if (uniqueItems.has(Number(item.selfId))) return false;
            uniqueItems.add(Number(item.selfId));
            return isSlotUpgrade(item, ownedItems, role, classId);
        })
        .sort((a, b) => GearLifecycle.slotPriority(b.etc?.slot) - GearLifecycle.slotPriority(a.etc?.slot)
            || Number(a.template?.price || 0) - Number(b.template?.price || 0));
    // Live-route filter keyed on the atlas, not the crowd: see preferredTarget.
    if (!(options.spots || []).length) return candidates[0] || null;
    return candidates.find((item) => targetHasAvailableRoute(item, state, options)) || null;
}

// Where the bot buys from: a caller that has no spot list passes the origin
// it computed from its own (OfferOrder.farmingOrigin).
function offerOrigin(state, options) {
    return options.origin || OfferOrder.farmingOrigin(state, (spotId) => SpotIndex.spotById(options.spots, spotId));
}

// The buyer's trip cost to each town (OfferOrder.tripCost) from where it buys.
function offerTripCost(state, options) {
    return OfferOrder.tripCost(state, { origin: offerOrigin(state, options) });
}

function marketOfferForTarget(target, state = {}, options = {}) {
    if (!target) return null;
    const maxPrice = options.maxMarketPrice === undefined ? Infinity : Math.max(0, Number(options.maxMarketPrice) || 0);
    const usable = (offer) => offer && offer.available !== false
        && Number(offer.count ?? 1) > 0 && Number(offer.price) > 0 && Number(offer.price) <= maxPrice;
    const origin = offerOrigin(state, options);
    if (typeof options.findMarketOffer === 'function') {
        const offer = options.findMarketOffer(target, state, origin);
        return usable(offer) ? offer : null;
    }
    const towns = [...new Set([
        state.currentRegion,
        ...Object.keys(MarketOpportunity.TOWN_NPC_SELLERS || {}),
        'Giran'
    ].filter(Boolean))];
    return MarketOpportunity.bestOffer(target.selfId, {
        towns,
        budget: maxPrice,
        buyerCharacterId: state.characterId,
        cost: offerTripCost(state, options),
        accept: usable
    });
}

// What one kill earns the bot: its measured hour value per kill. Table hunt
// by design: the money packet is positional with a checked length
// (Database.js) and carries no per-kill value.
function expectedAdenaPerKill(state = {}) {
    return HuntEfficiency.hourValue(state).perKill;
}

function marketEffort(offer, state) {
    return offer ? Number(offer.price || Infinity) / expectedAdenaPerKill(state) : Infinity;
}

// Callers pass the bot's own buy-order escrow as options.buyOrderEscrow: the
// worker cannot see AFK shops, so the main thread hands it over.
const operationalAdenaReserve = PurchaseFunding.operatingReserve;

// Where, at what price and from whom a plan buys, and the reserve it keeps:
// every purchase keeps the operating reserve, whoever sells the item.
function marketTerms(state, offer, options = {}) {
    return {
        town: offer.town || 'Giran',
        price: Number(offer.price),
        sourceType: offer.sourceType,
        reserve: options.reserve === undefined
            ? operationalAdenaReserve(state, options.buyOrderEscrow)
            : Number(options.reserve || 0)
    };
}

function marketPlan(state = {}, target, offer, options = {}) {
    const role = roleFor(state);
    const targetSlot = Number(options.targetSlot || target.etc?.slot || 0);
    return {
        status: 'active',
        phase: GearLifecycle.phaseFor(state),
        grade: Progression.acquisitionRankFor(state),
        role,
        strategy: 'market',
        partyNeed: 'solo_ok',
        partyNeedReason: options.reason || 'market_fallback',
        requiresParty: false,
        rateModelVersion: RATE_MODEL_VERSION,
        expectedKills: Math.ceil(marketEffort(offer, state)),
        target: { selfId: Number(target.selfId), name: target.template?.name || `Item ${target.selfId}`, slot: targetSlot },
        market: marketTerms(state, offer, options),
        recipeId: null,
        materials: [],
        next: null
    };
}

function npcOfferForTarget(target, state = {}, options = {}) {
    if (!target) return null;
    const origin = offerOrigin(state, options);
    if (typeof options.findNpcOffer === 'function') {
        const offer = options.findNpcOffer(target, state, origin);
        return offer?.sourceType === 'npc' ? offer : null;
    }
    if (typeof options.findMarketOffer === 'function') {
        const offer = options.findMarketOffer(target, state, origin);
        return offer?.sourceType === 'npc' ? offer : null;
    }
    return OfferOrder.best(MarketOpportunity.npcOffersAll(target.selfId) || [], { cost: offerTripCost(state, options) });
}

function staticNpcItems(options = {}) {
    if (typeof options.findMarketOffer === 'function') return DataCache.items || [];
    return BotGear.currentNpcRows(DataCache.items, NpcShopBuyLists);
}

function npcAdequacyLevel(state = {}) {
    return Number(state.level || 1) < 20 ? Number(state.level || 1) : 20;
}

function desiredNpcSlots(state = {}, plan = BotGear.planFor({ classId: classIdFor(state), level: npcAdequacyLevel(state) })) {
    const order = [7, 14, 10, 15, 11, 8, 6, 9, 12, 3, 1, 2, 4, 5];
    return (plan.items || []).map((item) => Number(item.slot || 0)).filter(Boolean)
        // A class may support both a one-handed blunt and a polearm.  Its
        // profile therefore permits shields, but a currently adequate
        // two-handed weapon makes the shield slot unavailable until the bot
        // actually transitions back to a one-handed weapon.
        .filter((slot) => slot !== 8 || !hasEquippedTwoHandedWeapon(state))
        .sort((left, right) => order.indexOf(left) - order.indexOf(right));
}

function equippedItemAtSlot(state = {}, slot) {
    const wanted = Number(slot || 0);
    return equippedInventoryItems(state.inventory).find((item) => (
        ownedItemFitsBuild(item, roleFor(state), classIdFor(state)) && (BotEquipmentCompatibility.isWeaponSlot(wanted)
            ? BotEquipmentCompatibility.isWeaponSlot(Number(item.etc?.slot || 0))
            : Number(item.etc?.slot || 0) === wanted
                // Full-body armour occupies both paperdoll body slots. Treat
                // it as the current chest/legs item while evaluating the NPC
                // bridge kit, otherwise a stronger full-body set repeatedly
                // generates weaker chest and legs purchases.
                || Number(item.etc?.slot || 0) === 15 && [10, 11].includes(wanted))
    )) || null;
}

function npcCandidatesForSlot(state = {}, desiredSlot, maxRank, options = {}) {
    const role = roleFor(state);
    const classId = classIdFor(state);
    const requiredDualSword = Number(desiredSlot) === 14 && missingRequiredDualSword(state, role, classId);
    const current = equippedItemAtSlot(state, desiredSlot);
    const currentRank = rankIndex(current?.etc?.rank);
    const currentScore = current ? itemScore(current, role, classId) : 0;
    const excluded = excludedTargetIds(options);
    return BotGear.currentSlotRows(staticNpcItems(options), Number(desiredSlot || 0), true)
        .filter((item) => !excluded.has(Number(item.selfId)))
        .filter((item) => Number(state.inventory?.[String(item.selfId)]?.amount || 0) < 1)
        .filter((item) => rankIndex(item.etc?.rank) <= rankIndex(maxRank))
        .filter((item) => suitable(item, state, role, item.etc?.rank))
        .filter((item) => requiredDualSword
            || rankIndex(item.etc?.rank) > currentRank
            || itemScore(item, role, classId) > currentScore)
        .map((item) => ({ item, offer: npcOfferForTarget(item, state, options) }))
        .filter(({ offer }) => offer)
        .sort((left, right) => rankIndex(right.item.etc?.rank) - rankIndex(left.item.etc?.rank)
            || Number(left.offer.price) - Number(right.offer.price)
            || itemScore(right.item, role, classId) - itemScore(left.item, role, classId));
}

// What a bot may spend on NPC gear: its purchase budget (wallet plus its own
// buy-order escrow: a bid for the target holds its money) above the operating reserve.
// The shop step is paid from the bag (PurchaseFunding.payable: the network's step rule).
function npcPurchaseBudget(state = {}, options = {}) {
    // ARCH-NOTE: a missing usable weapon is survival; its bridge, bought at an NPC only,
    // may spend the whole bag, as its buyer pays (the money bids hold buys nothing there).
    const reserveOptions = { upperBound: true };
    return { reserve: options.weaponBridge ? 0 : operationalAdenaReserve(state),
        spendable: options.weaponBridge ? PurchaseFunding.budget(state)
            : PurchaseFunding.spendable(state, options.buyOrderEscrow, reserveOptions) };
}

function staticNpcUpgradePlan(state = {}, options = {}) {
    if (!GearLifecycle.isGearFocusActive(state)) return null;
    const targetRank = npcTargetRank(state);
    const { reserve, spendable } = npcPurchaseBudget(state, options);
    const excludedSlots = new Set((options.excludedSlots || []).map(Number));
    const role = roleFor(state);
    const classId = classIdFor(state);
    const baseline = BotGear.planFor({ classId, level: npcAdequacyLevel(state) });
    const slots = desiredNpcSlots(state, baseline).filter((slot) => !excludedSlots.has(Number(slot)));
    const requiredDual = missingRequiredDualSword(state);
    const starterWeapon = BotGear.planFor({ classId, level: 1 }).items
        .find((item) => BotEquipmentCompatibility.isWeaponSlot(Number(item.slot)));
    const starterTemplate = catalogItem(starterWeapon?.selfId);
    const currentWeapon = equippedItemAtSlot(state, 7);
    const hasUpgradedWeapon = Boolean(currentWeapon && (rankIndex(currentWeapon.etc?.rank) > rankIndex('none')
        || starterTemplate && itemScore(currentWeapon, role, classId) > itemScore(starterTemplate, role, classId)));
    const baselineArmor = new Map(baseline.items
        .filter((item) => ARMOR_SLOTS.has(Number(item.slot)))
        .map((item) => [Number(item.slot), catalogItem(item.selfId)]));
    let dual = null;
    const candidatesBySlot = new Map();
    const slotInputs = slots.map((slot) => {
        const current = equippedItemAtSlot(state, slot);
        const list = npcCandidatesForSlot(state, slot, targetRank, options);
        candidatesBySlot.set(slot, list);
        if (!list.length && requiredDual && slot === 14 && !dual) {
            dual = dualSwordBridgePlan(state, options);
        }
        const armor = baselineArmor.get(slot);
        return {
            slot,
            hasCurrent: Boolean(current),
            currentRank: String(current?.etc?.rank || 'none'),
            currentScore: current ? itemScore(current, role, classId) : 0,
            baselineArmorScore: armor ? itemScore(armor, role, classId) : undefined,
            candidates: list.map((c, candidateIndex) => ({
                candidateIndex,
                slot,
                price: Number(c.offer.price),
                itemScore: itemScore(c.item, role, classId)
            }))
        };
    });
    const decision = addon.botAiGearStaticNpcUpgrade(
        slotInputs,
        Number(state.level || 1),
        targetRank,
        spendable,
        requiredDual,
        Boolean(dual),
        Boolean(dual && weaponBridgeFunded(dual, state, options)),
        hasUpgradedWeapon
    );
    if (decision.kind === 'dual_bridge') return dual;
    if (decision.kind !== 'candidate') return null;
    const picked = candidatesBySlot.get(decision.slot)?.[decision.candidateIndex];
    return picked ? marketPlan(state, picked.item, picked.offer, {
        targetSlot: decision.slot,
        reason: decision.reason,
        reserve
    }) : null;
}

function npcTargetRank(state = {}) {
    return rankIndex(gradeForLevel(state.level)) >= rankIndex('d') ? NPC_GEAR_MAX_RANK : 'none';
}

function staticNpcKitAdequate(state = {}, options = {}) {
    const targetRank = npcTargetRank(state);
    // A filled no-grade paperdoll is not a finished starter kit while the
    // current NPC catalog still contains an affordable, stronger item. This
    // distinction matters for hot companions: they may arrive in town with a
    // stale "complete" snapshot even though their live Adena now covers an
    // upgrade.
    const npcUpgrade = Object.prototype.hasOwnProperty.call(options, 'evaluatedNpcUpgrade')
        ? options.evaluatedNpcUpgrade
        : staticNpcUpgradePlan(state, options);
    if (targetRank === 'none' && npcUpgrade) return false;
    return desiredNpcSlots(state).every((slot) => {
        const current = equippedItemAtSlot(state, slot);
        return current && rankIndex(current.etc?.rank) >= rankIndex(targetRank);
    });
}

// A profession change may invalidate the equipped weapon while an older
// higher-grade farm or clan objective is still active.  Establish a usable
// NPC-bought bridge before continuing that longer route; otherwise archers
// can spend thousands of fights carrying the dagger from their former class.
// The weapon comes before armour here, and is chosen by the same rule as the
// dual-sword bridge, so an unaffordable kit weapon cannot keep the bot unarmed.
function npcWeaponBridgePlan(state = {}, options = {}) {
    const armed = combatReadiness(state).hasWeapon
        || combatReadiness({ ...state, inventory: equipInventoryUpgrades(state, state.inventory || {}) }).hasWeapon;
    if (missingRequiredDualSword(state)) {
        // An interim weapon leaves an unfunded dual sword in the kit order
        // instead of a bridge that would hold back every other purchase.
        const dual = dualSwordBridgePlan(state, options);
        return dual && (!armed || weaponBridgeFunded(dual, state, options)) ? dual : null;
    }
    if (armed || !GearLifecycle.isGearFocusActive(state)) return null;
    const slot = desiredNpcSlots(state).find((entry) => BotEquipmentCompatibility.isWeaponSlot(entry));
    if (!slot) return null;
    const role = roleFor(state);
    const classId = classIdFor(state);
    const targetRank = npcTargetRank(state);
    const candidates = npcCandidatesForSlot(state, slot, targetRank, options)
        .map((candidate) => ({ ...candidate, cost: Number(candidate.offer.price) }))
        .sort((left, right) => left.cost - right.cost
            || itemScore(right.item, role, classId) - itemScore(left.item, role, classId));
    // The bridge weapon keeps no level reserve (PurchaseFunding.operatingReserve).
    const { reserve, spendable } = npcPurchaseBudget(state, { ...options, weaponBridge: true });
    const choice = chooseBridge(candidates, spendable, rankIndex(targetRank));
    if (!choice) return null;
    return { ...marketPlan(state, choice.item, choice.offer, { targetSlot: slot, reason: 'npc_progression', reserve }),
        weaponBridge: true, partyNeedReason: 'weapon_bridge' };
}

// Funded = the bot can pay now for what its weapon bridge still needs: every
// blade of a dual-sword combination (a plan with `combine`: bridgeCost, above
// the operating reserve, as dualSwordBridgePlan chose it), or the single NPC weapon (the whole wallet,
// as npcWeaponBridgePlan chose it).
function weaponBridgeFunded(plan, state, options = {}) {
    if (plan.combine) return Number(plan.bridgeCost || 0) <= npcPurchaseBudget(state, options).spendable;
    return Number(plan.market?.price || 0) <= npcPurchaseBudget(state, { ...options, weaponBridge: true }).spendable;
}

function chooseBridge(candidates, spendable, bridgeRank, keepId = 0) {
    if (!candidates.length) return null;
    const idx = addon.botAiGearChooseBridgeIndex(
        candidates.map((entry, index) => ({
            index,
            selfId: Number(entry.item?.selfId || 0),
            rank: String(entry.item?.etc?.rank || 'none'),
            cost: Number(entry.cost),
            score: 0
        })),
        Number(spendable),
        Number(bridgeRank || 0),
        Number(keepId || 0)
    );
    return idx != null ? candidates[idx] : null;
}

// Body armour of the wrong class: the kit's next NPC purchase when it is a body piece.
function npcClassArmorBridgePlan(state = {}, options = {}) {
    const role = roleFor(state);
    const incompatibleBody = equippedInventoryItems(state.inventory).some(item => (
        [10, 11, 15].includes(Number(item.etc?.slot))
        && !ownedItemFitsBuild(item, role, classIdFor(state))
    ));
    if (!incompatibleBody) return null;
    const plan = staticNpcUpgradePlan(state, options);
    return plan && [10, 11, 15].includes(Number(plan.target?.slot))
        ? { ...plan, equipmentBridge: true, partyNeedReason: 'class_armor_bridge' } : null;
}

// The bridges in their order: a usable weapon before armour of the class.
const NPC_BRIDGES = [npcWeaponBridgePlan, npcClassArmorBridgePlan];

// The bridge the bot's gear plan follows, funded or saved for.
function npcEquipmentBridgePlan(state = {}, options = {}) {
    for (const bridge of NPC_BRIDGES) {
        const plan = bridge(state, options);
        if (plan) return plan;
    }
    return null;
}

// Funded = the bot can pay for the bridge now (weaponBridgeFunded for a
// weapon; the armour from what it may spend on that item, escrow included: its own order
// for it holds its money, taken back by its buyer: BotAfkMarketService.freeStepBids).
function bridgeFunded(plan, state, options = {}) {
    return plan.weaponBridge ? weaponBridgeFunded(plan, state, options)
        : Number(plan.market?.price) <= PurchaseFunding.spendable(state, options.buyOrderEscrow, { itemId: plan.target?.selfId });
}

// Why a party member leaves its party to fix its kit: it has no usable
// weapon, or it wears body armour of the wrong class, and it can pay for the
// NPC replacement now. A C4 player without a proper weapon still parties and
// earns his share there; leaving helps only when he can buy the weapon now.
// An unfunded bridge stays the gear plan (saving for it), not a reason to
// leave; the next bridge in order still is, when funded.
function equipmentBridgeReason(state = {}, options = {}) {
    for (const bridge of NPC_BRIDGES) {
        const plan = bridge(state, options);
        if (plan && bridgeFunded(plan, state, options)) return plan.partyNeedReason;
    }
    return null;
}

function marketPlanForTarget(state = {}, targetId, options = {}) {
    const target = ItemTemplateIndex.find(DataCache.items, targetId);
    const role = roleFor(state);
    const ownedItems = inventoryItems(state.inventory);
    const acquisitionState = Progression.preparation(state) || state;
    if (!target || !considerable(target, acquisitionState, role)) return null;
    const pairedSlot = missingPairedMilestoneSlot(state, target, Progression.acquisitionAssessment(state));
    if (!pairedSlot && !isSlotUpgrade(target, ownedItems, role, classIdFor(state))) return null;
    const offer = marketOfferForTarget(target, state, options);
    return offer ? marketPlan(state, target, offer, { buyOrderEscrow: options.buyOrderEscrow, targetSlot: pairedSlot }) : null;
}

function fundedMarketPlanForTarget(state = {}, targetId, options = {}) {
    const market = marketPlanForTarget(state, targetId, options);
    return market && Number(market.market.price) > 0
        && Number(market.market.price) <= PurchaseFunding.spendable(state, options.buyOrderEscrow, { itemId: market.target?.selfId })
        ? market : null;
}

function marketRecoveryPlanForTarget(state = {}, targetId, options = {}) {
    const exact = marketPlanForTarget(state, targetId, options);
    if (exact) return exact;
    const failedTarget = ItemTemplateIndex.find(DataCache.items, targetId);
    if (!failedTarget) return null;
    const role = roleFor(state);
    const classId = classIdFor(state);
    const ownedItems = inventoryItems(state.inventory);
    // Once the requested upgrade has been acquired, recovery is complete.
    // Do not turn one failed weapon route into an endless sequence of
    // same-slot market replacements.
    if (!considerable(failedTarget, state, role)
        || !isSlotUpgrade(failedTarget, ownedItems, role, classId)) return null;
    const failedSlot = BotEquipmentCompatibility.isWeaponSlot(Number(failedTarget.etc?.slot || 0))
        ? 'weapon'
        : Number(failedTarget.etc?.slot || 0);
    const excluded = excludedTargetIds(options);
    const cap = progressionPriceCap(gradeForLevel(state.level), state.level);
    const alternatives = BotGear.currentSlotRows(DataCache.items, failedSlot)
        .filter((item) => Number(item.selfId) !== Number(targetId))
        .filter((item) => !excluded.has(Number(item.selfId)))
        .filter((item) => considerable(item, state, role))
        .filter((item) => isSlotUpgrade(item, ownedItems, role, classId))
        .filter((item) => Number(item.template?.price || 0) <= cap)
        .map((item) => ({ item, offer: marketOfferForTarget(item, state, options) }))
        .filter((candidate) => candidate.offer)
        .sort((left, right) => Number(left.offer.price) - Number(right.offer.price)
            || itemScore(right.item, role, classId) - itemScore(left.item, role, classId));
    return alternatives[0]
        ? marketPlan(state, alternatives[0].item, alternatives[0].offer, { buyOrderEscrow: options.buyOrderEscrow })
        : null;
}

function targetCombatCounter(state = {}, npcId) {
    // Population totals count a shared party encounter only on its telemetry
    // owner; the bot's own counter of its current target covers every member.
    const telemetry = state.stats?.targetCombat || {};
    const counter = Number(telemetry.targetNpcId || 0) === Number(npcId)
        ? telemetry
        : telemetry.populationTargets?.[String(Number(npcId))] || {};
    return {
        npcId: Number(npcId || 0),
        resolves: Number(counter.resolves || 0),
        targetKills: Number(counter.targetKills || 0)
    };
}

function isClanOwnedPlan(plan = {}) {
    return addon.botAiGearIsClanOwnedPlan(
        plan?.clanGoal?.clanId != null ? Number(plan.clanGoal.clanId) : undefined,
        plan?.clanGoal?.goalKey != null ? String(plan.clanGoal.goalKey) : undefined
    );
}

function equipmentTargetFulfilled(state = {}, plan = {}) {
    const targetId = Number(plan?.target?.selfId || 0);
    const item = targetId ? state?.inventory?.[String(targetId)] : null;
    return addon.botAiGearEquipmentTargetFulfilled(
        targetId,
        plan?.combine?.resultId != null ? Number(plan.combine.resultId) : undefined,
        Number(plan?.target?.slot || 0),
        Boolean(item?.equipped),
        item?.equipped ? equippedSlotsFor(item, item.slot) : []
    );
}

function clanGoalPlanLocked(state = {}, plan = state?.stats?.equipmentPlan) {
    const npcId = Number(plan?.next?.npcId || 0);
    return addon.botAiGearClanGoalPlanLocked(
        packPlan(plan) || undefined,
        acquisitionTargetAllowed(state, plan),
        Boolean(levelingRecoveryFor(state, plan)),
        equipmentTargetFulfilled(state, plan),
        require('./EquipmentAcquisitionProgress').componentAcquired(state, plan),
        !npcId || isPlanSourceViableForState(state, plan)
    );
}

// Whether the clan-locked plan held (clanGoalPlanLocked on `held`, whose plan and
// facts count) stands against another plan: the one owner of the answer for a gear
// selection, a save and a party re-plan. `bag` is the state whose inventory is true
// for this write (a save's incoming bag; else the held copy). It gives way to a plan
// carrying the same clan goal, to a weapon bridge while the bag holds no usable
// weapon (a C4 player without a weapon buys one first; the clan goal returns at the
// clan's next goal review), and once the bag wears the clan's target.
function clanPlanKeptAgainst(held = {}, plan = null, bag = held) {
    const current = held?.stats?.equipmentPlan;
    if (!isClanOwnedPlan(current)) return false;
    return addon.botAiGearClanPlanKeptAgainst(
        packPlan(current),
        plan?.clanGoal?.goalKey != null ? String(plan.clanGoal.goalKey) : undefined,
        plan?.weaponBridge === true,
        combatReadiness(bag).hasWeapon,
        equipmentTargetFulfilled(bag, current),
        clanGoalPlanLocked(held, current)
    );
}

function isBotEligibleSourceNpcId(npcId) {
    const npc = catalogNpc(npcId);
    return !!npc && BotHuntingTargetPolicy.canHunt(npc);
}

function isPlanSourceEligible(plan = {}) {
    const npcId = Number(plan?.next?.npcId || 0);
    if (!npcId) return true;
    if (isBotEligibleSourceNpcId(npcId)) return true;
    const npc = catalogNpc(npcId);
    return addon.botAiGearIsPlanSourceEligible(packPlan(plan), false, BotRaidSafety.isRaidBoss(npc));
}

function sourceWithinVoluntaryHuntBand(state = {}, source = {}) {
    if (source?.sourceKind === 'raid' || source?.raidBoss === true) return true;
    const botLevel = Number(state.level || 0);
    const sourceLevel = Number(source.npcLevel || source.spotLevel || 0);
    return gapWithinVoluntaryBand(state, botLevel && sourceLevel ? sourceLevel - botLevel : null);
}

// Whether an npc-minus-bot level gap (null: nothing to judge) lies in the bot's voluntary
// hunt band: the equipment earning route's floor while the bot is on it, else the
// ordinary hunt's (sourceMinLevelGap). The route is read only for a gap to judge.
function gapWithinVoluntaryBand(state = {}, gap = null) {
    return gap === null || gap >= sourceMinLevelGap(state.economicLower
        || invoke('GameServer/Bot/Economy/EquipmentIncomeRoute').economicHunt(state));
}

// The plan's source npc level minus the bot's; null for a raid, a plan with no npc or
// an unknown level.
function planSourceLevelGap(state = {}, plan = {}) {
    if (plan?.next?.sourceKind === 'raid' || plan?.next?.raidBoss === true) return null;
    const npcId = Number(plan?.next?.npcId || 0);
    const npc = npcId ? catalogNpc(npcId) : null;
    const npcLevel = Number(npc?.template?.level || npc?.level || 0), botLevel = Number(state.level || 0);
    return npcLevel && botLevel ? npcLevel - botLevel : null;
}

// The lowest npc-minus-bot level gap a bot hunts voluntarily: an equipment
// earning route admits fifteen levels below, an ordinary hunt the scorer's.
function sourceMinLevelGap(economicLower) {
    return economicLower ? -15 : BotTargetScorer.MIN_LEVEL_GAP;
}

// How many of the voluntary hunt floors (sourceMinLevelGap: the ordinary hunt's,
// then the equipment earning route's) the plan's source npc stands below the bot's
// level: 0, 1 or 2; a raid or a plan with no npc 0. Read without the bot's wish
// focus (which route it is on), so a focus change moves nothing. The bands are our
// choice, not C4.
function sourceFloorsBelow(state = {}, plan = {}) {
    const gap = planSourceLevelGap(state, plan);
    return addon.botAiGearSourceFloorsBelow(gap === null ? undefined : gap, BotTargetScorer.MIN_LEVEL_GAP);
}

function isPlanSourceViableForState(state = {}, plan = {}, options = {}) {
    if (!isPlanSourceEligible(plan)) return false;
    if (plan?.next?.sourceKind === 'raid' || plan?.next?.raidBoss === true) return true;
    const npcId = Number(plan?.next?.npcId || 0);
    if (!npcId) return true;
    if (!gapWithinVoluntaryBand(state, planSourceLevelGap(state, plan))) return false;
    const allowed = options.spots && soloPlanSourceReader(state, plan, options.spots, options);
    return !allowed || allowed(SpotIndex.spotById(options.spots, plan.next.spotId), npcId);
}

function directPlanFailure(state = {}, plan = {}, timestamp = Date.now()) {
    if (plan?.status !== 'active' || plan.strategy !== 'direct_drop') return null;
    const targetId = Number(plan.target?.selfId || 0), npcId = Number(plan.next?.npcId || 0);
    if (!targetId || !npcId) return null;
    const target = ItemTemplateIndex.find(DataCache.items, targetId);
    if (!target || !isSlotUpgrade(target, inventoryItems(state.inventory), roleFor(state), classIdFor(state))) return null;
    const f = addon.botAiGearDirectPlanFailure(packPlan(plan), true, targetCombatCounter(state, npcId), Number(timestamp));
    return f ? { reason: f.reason, targetId: f.targetId, npcId: f.npcId, resolves: f.resolves, targetKills: f.targetKills, ageMs: f.ageMs } : null;
}

function partyRouteFailure(state = {}, plan = {}, timestamp = Date.now()) {
    const request = state.stats?.partyRequest;
    const f = addon.botAiGearPartyRouteFailure(
        packPlan(plan) || {},
        request?.status != null ? String(request.status) : undefined,
        Number(request?.attempts || 0),
        Number(request?.targetId || request?.itemId || 0),
        Number(request?.npcId || 0),
        Number(timestamp)
    );
    return f ? { reason: f.reason, targetId: f.targetId, npcId: f.npcId, resolves: f.resolves, targetKills: f.targetKills, attempts: f.attempts, ageMs: f.ageMs } : null;
}

// A craft route's stall (GearStall: equipmentPlan.stall { kills, kind }), stamped by
// finalizePlan, judged by craftPlanFailure; kept on the plan so it survives travel,
// idle steps and restarts.
const { killsOf, stallBudget } = require('./GearStall');
const GearMarks = require('./GearMarks');

function abandonAcquisition(state, itemId, timestamp = Date.now(), reason = 'market_unfilled') {
    const plan = state.stats?.equipmentPlan;
    const out = addon.botAiGearAbandonAcquisition(
        packPlan(plan) || undefined,
        (plan?.materials || []).map((m) => Number(m.selfId || 0)),
        Number(itemId || 0),
        Number(state.level || 1),
        recoveryWake(state),
        String(reason),
        Number(timestamp)
    );
    if (!out.changed) return state;
    return { ...state, stats: { ...state.stats, partyRequest: null, marketWanted: null,
        equipmentPlan: { status: 'abandoned', strategy: 'none', grade: out.grade,
            reason, recoveryTargets: out.recoveryTargets.map(unpackRecoveryEntry), target: null, next: null, materials: [] } } };
}

function craftProgress(state, plan) {
    // Count only useful ingredients, including nested recipes. Extra common
    // drops beyond the recipe's needs must not mask a missing rare blade/edge.
    const requirements = {};
    const visit = (recipe, crafts = 1, seen = new Set()) => {
        if (!recipe || seen.has(recipe.recipeId)) return;
        const nextSeen = new Set(seen).add(recipe.recipeId);
        for (const material of recipe.materials || []) {
            const required = Number(material.amount || 0) * crafts;
            requirements[material.selfId] = (requirements[material.selfId] || 0) + required;
            const component = C4RecipeItems.resolveByProductId(material.selfId);
            if (component) visit(component, Math.ceil(required / Math.max(1, Number(component.productCount || 1))), nextSeen);
        }
    };
    visit(C4RecipeItems.resolveByRecipeId(plan.recipeId) || C4DualSwordCombinations.resolveByRecipeId(plan.recipeId));
    return Object.fromEntries(Object.entries(requirements).map(([id, required]) => (
        [id, Math.min(required, Number(state.inventory?.[id]?.amount || 0))]
    )));
}

function recipeNeedsExcludedMaterial(recipe, state, excluded, seen = new Set()) {
    if (!excluded.size || !recipe || seen.has(recipe.recipeId)) return false;
    const nextSeen = new Set(seen).add(recipe.recipeId);
    return (recipe.materials || []).some((material) => {
        if (Number(state.inventory?.[material.selfId]?.amount || 0) >= Number(material.amount)) return false;
        return excluded.has(Number(material.selfId))
            || recipeNeedsExcludedMaterial(C4RecipeItems.resolveByProductId(material.selfId), state, excluded, nextSeen);
    });
}

function levelingRecoveryInputs(state, plan) {
    const stored = plan?.levelingRecovery;
    const spotId = stored ? (stored.spotId ? String(stored.spotId) : null) : plan?.next?.spotId;
    const hasActiveBackoff = Boolean(stored && spotId && SpotRiskPolicy.activeBackoffs(state).some((entry) => entry.spotId === spotId));
    const pressure = spotId && (stored || (plan?.status === 'active' && ['direct_drop', 'craft'].includes(plan.strategy)))
        ? SpotRiskPolicy.deathPressure(state, spotId) : null;
    const level = Number(state.level || 1);
    const death = state.stats?.deathExperience;
    const acquisitionLevel = !stored && plan?.status === 'active' && ['direct_drop', 'craft'].includes(plan.strategy)
        && Progression.preparing(state) ? Progression.PREPARED_LEVEL : level;
    return {
        exp: Number(state.exp || 0),
        acquisitionLevel,
        expLost: Number(death?.expLost || 0),
        penaltyAppliedAt: Number(death?.penaltyAppliedAt || 0),
        expBeforeDeath: Number(death?.expBeforeDeath || 0),
        hasActiveBackoff,
        deathPressureReason: pressure ? (pressure.reason || 'death_pressure') : undefined
    };
}

function replanContextFor(state = {}, previousPlan = null, timestamp = Date.now()) {
    const wake = recoveryWake(state);
    const sourceNpcId = Number(previousPlan?.next?.npcId || 0);
    const lr = levelingRecoveryInputs(state, previousPlan);
    const directTargetId = Number(previousPlan?.target?.selfId || 0);
    const directTarget = previousPlan?.status === 'active' && previousPlan.strategy === 'direct_drop' && directTargetId && sourceNpcId
        ? ItemTemplateIndex.find(DataCache.items, directTargetId) : null;
    const directUpgradeOk = Boolean(directTarget && isSlotUpgrade(directTarget, inventoryItems(state.inventory), roleFor(state), classIdFor(state)));
    const request = state.stats?.partyRequest;
    const craftAmounts = previousPlan?.status === 'active' && previousPlan.strategy === 'craft' && previousPlan.acquisitionProgress
        ? Object.entries(craftProgress(state, previousPlan)).map(([id, amount]) => ({ id, amount })) : undefined;
    const targetSupported = (!previousPlan?.target?.selfId || Sources.hasSource(previousPlan.target.selfId))
        && (!previousPlan?.recipeId || allowedCraftRecipe(previousPlan.recipeId, previousPlan.craftProviders?.[previousPlan.recipeId]));
    const out = addon.botAiGearReplanContext({
        previousPlan: packPlan(previousPlan) || undefined,
        currentGrade: Progression.acquisitionRankFor(state),
        currentLevel: Number(state.level || 1),
        currentRateSignature: rateProfileSignature(),
        wake,
        targetSupported,
        acquisitionAllowed: acquisitionTargetAllowed(state, previousPlan),
        sourceAllowed: !sourceNpcId || isPlanSourceEligible(previousPlan),
        sourceViable: !sourceNpcId || isPlanSourceViableForState(state, previousPlan),
        isRaidEligibleNpc: true,
        currentCounter: directUpgradeOk ? targetCombatCounter(state, sourceNpcId) : undefined,
        requestStatus: request?.status != null ? String(request.status) : undefined,
        requestAttempts: Number(request?.attempts || 0),
        requestTargetId: Number(request?.targetId || request?.itemId || 0),
        requestNpcId: Number(request?.npcId || 0),
        kills: killsOf(state),
        craftAmounts,
        ...lr,
        gearMarkKeys: GearMarks.keys(state.stats),
        timestamp: Number(timestamp)
    });
    const invalidSource = out.invalidSourceReason
        ? (out.invalidSourceNpcId != null
            ? { npcId: out.invalidSourceNpcId, reason: out.invalidSourceReason }
            : { reason: out.invalidSourceReason })
        : null;
    const failure = out.failure ? {
        reason: out.failure.reason,
        targetId: out.failure.targetId,
        npcId: out.failure.npcId,
        ...(out.failure.itemId !== undefined ? { itemId: out.failure.itemId } : {}),
        resolves: out.failure.resolves,
        targetKills: out.failure.targetKills,
        ...(out.failure.attempts !== undefined ? { attempts: out.failure.attempts } : {}),
        ...(out.failure.ageMs !== undefined ? { ageMs: out.failure.ageMs } : {})
    } : null;
    return {
        levelingRecovery: unpackLevelingRecovery(out.levelingRecovery),
        planCurrent: out.planCurrent,
        routeCurrent: out.routeCurrent,
        invalidSource,
        failure,
        recoveryTargets: out.recoveryTargets.map(unpackRecoveryEntry),
        excludedTargetIds: out.excludedTargetIds,
        excludedMaterialIds: out.excludedMaterialIds,
        forceMarketTargetId: out.forceMarketTargetId ?? null
    };
}

function finalizePlan(state = {}, previousPlan = null, rawPlan = {}, context = {}, timestamp = Date.now()) {
    const recovery = context.levelingRecovery || levelingRecoveryFor(state, previousPlan, timestamp);
    if (recovery) return levelingRecoveryPlan(state, recovery, previousPlan);
    const clanLocked = clanGoalPlanLocked(state, previousPlan);
    if (clanLocked && context?.allowClanGoalReplan !== true) return previousPlan;
    const currentCounter = rawPlan?.status === 'active' && rawPlan.strategy === 'direct_drop'
        ? targetCombatCounter(state, rawPlan.next?.npcId) : undefined;
    const amounts = rawPlan?.strategy === 'craft' ? craftProgress(state, rawPlan) : null;
    const meta = addon.botAiGearFinalizeMetadata({
        previousPlan: packPlan(previousPlan) || undefined,
        rawPlan: packPlan(rawPlan) || {},
        contextRecoveryTargets: (context.recoveryTargets || []).map(packRecoveryEntry),
        hasLevelingRecovery: false,
        clanLocked: false,
        allowClanReplan: context?.allowClanGoalReplan === true,
        level: Number(state.level || 1),
        exp: Number(state.exp || 0),
        wake: recoveryWake(state),
        currentCounter,
        craftAmounts: amounts ? Object.entries(amounts).map(([id, amount]) => ({ id, amount })) : undefined,
        kills: killsOf(state),
        stallBudget: stallBudget(),
        timestamp: Number(timestamp)
    });
    const previousProgress = previousPlan?.acquisitionProgress;
    return {
        ...rawPlan,
        grade: meta.grade,
        ...(amounts ? {
            acquisitionProgress: meta.updateCraftProgress ? { at: timestamp, amounts } : previousProgress,
            stall: meta.updateStall ? { kills: meta.stallKills, kind: 'craft' } : previousPlan.stall
        } : {}),
        ...(meta.keepClanGoal ? { clanGoal: { ...previousPlan.clanGoal } } : {}),
        startedAt: meta.startedAt,
        plannedForLevel: meta.plannedForLevel,
        progressionBaseline: { level: meta.baselineLevel, exp: meta.baselineExp },
        recoveryTargets: meta.recoveryTargets.map(unpackRecoveryEntry),
        ...(meta.targetProgress ? { targetProgress: meta.targetProgress } : {})
    };
}

function levelingRecoveryFor(state = {}, plan = state.stats?.equipmentPlan, timestamp = Date.now()) {
    if (!plan) return null;
    const lr = levelingRecoveryInputs(state, plan);
    return unpackLevelingRecovery(addon.botAiGearLevelingRecovery(
        packPlan(plan),
        Number(state.level || 1),
        lr.exp,
        lr.acquisitionLevel,
        lr.expLost,
        lr.penaltyAppliedAt,
        lr.expBeforeDeath,
        lr.hasActiveBackoff,
        lr.deathPressureReason,
        Number(timestamp)
    ));
}

function levelingRecoveryPlan(state, recovery, previousPlan = state.stats?.equipmentPlan) {
    return withRateProfile({
        status: 'deferred', phase: 'leveling', strategy: 'none',
        reason: recovery.reason, grade: gradeForLevel(state.level),
        target: null, next: null, materials: [], recipeId: null,
        levelingRecovery: recovery,
        recoveryTargets: previousPlan?.recoveryTargets || []
    });
}

function itemDropChance(reward, itemId, kind = 'drop') {
    return itemDropYield(reward, itemId, kind).chance;
}

function itemDropYield(reward, itemId, kind = 'drop', context = {}) {
    return (reward?.[kind === 'spoil' ? 'spoils' : 'rewards'] || []).reduce((sum, group) => {
        const matchingItems = (group.items || []).filter((item) => Number(item.selfId) === Number(itemId));
        if (kind === 'drop') {
            const roll = ProgressionRates.rewardGroupRoll(group, kind, context, () => 0);
            const groupChance = Number(roll.chance || 0) / 100;
            const selectionChance = matchingItems.reduce((itemSum, item) => (
                itemSum + ProgressionRates.dropItemSelectionChance(group, item, roll.itemRate)
            ), 0);
            const selectedYield = matchingItems.reduce((itemSum, item) => (
                itemSum
                + ProgressionRates.dropItemSelectionChance(group, item, roll.itemRate)
                    * ProgressionRates.expectedDropAmount(group, item, roll.itemRate)
            ), 0);
            return {
                chance: sum.chance + groupChance * selectionChance,
                expectedYield: sum.expectedYield + groupChance * selectedYield
            };
        }

        const plans = matchingItems.map(item => ProgressionRates.spoilItemPlan(group, item, context));
        return {
            chance: sum.chance + plans.reduce((total, plan) => total + plan.chance, 0),
            expectedYield: sum.expectedYield + plans.reduce((total, plan) => total + plan.expectedYield, 0)
        };
    }, { chance: 0, expectedYield: 0 });
}

function soloSafeForSource(state = {}, source = {}) {
    // A target can be much stronger than the average of a mixed-level grid.
    // Safety must be evaluated against the NPC that actually drops the item,
    // not against incidental low-level mobs around it.
    return partyNeedForSource(state, source) === 'solo_ok';
}

function sourceEffort(source = {}, state = {}, options = {}) {
    const isRaid = source?.sourceKind === 'raid' || source?.raidBoss === true;
    const est = isRaid ? (source.raidEstimate || options.raidEstimate) : null;
    return addon.botAiGearSourceEffort(
        Number(source.expectedYield || 0),
        Boolean(isRaid),
        Number(source.raidRosterSize || options.raidRosterSize || 0),
        est ? {
            successChance: est.successChance != null ? Number(est.successChance) : undefined,
            preparationSeconds: est.preparationSeconds != null ? Number(est.preparationSeconds) : undefined,
            fightSeconds: est.fightSeconds != null ? Number(est.fightSeconds) : undefined,
            recoverySeconds: est.recoverySeconds != null ? Number(est.recoverySeconds) : undefined
        } : undefined,
        isRaid ? false : soloSafeForSource(state, source)
    );
}

function partyNeedAssessmentForSource(state = {}, source = {}) {
    const isRaid = source?.sourceKind === 'raid' || source?.raidBoss === true;
    if (isRaid) return { need: 'required', reason: 'raid_roster_required' };
    const record = readinessRecord(state);
    const readiness = record ? record.readiness : computeCombatReadiness(state);
    return SOURCE_ASSESSMENTS[sourceAssessmentReasonAt(record, readiness, sourceTargetLevel(source))];
}

function sourceTargetLevel(source) {
    return targetLevelOf(source?.npcLevel, source?.spotLevel);
}

function targetLevelOf(npcLevel, spotLevel) {
    return Number(npcLevel || spotLevel || Infinity);
}

// The level a source fact judges an index record by: sourceTargetLevel of
// its sourceTargetOf view, without building that object per record.
function sourceRecordTargetLevel(entry) {
    return targetLevelOf(sourceRecordNpcLevel(entry), sourceRecordSpotLevel(entry.spot));
}

// The bot's verdict on one non-raid record, as soloSafeForSource gives it
// for the record's target: solo_ready only.
function soloSafeAtLevel(readiness, targetLevel) {
    // An unknown (NaN) target level never yields a negative margin: solo,
    // unless a hard party need (bound -Infinity) rules every level out.
    const bound = soloLevelBound(readiness);
    return bound !== -Infinity && !(targetLevel > bound);
}

// One decision's answer per target level, shared by partyNeedAssessmentForSource
// and the source fact walk. Many items share the same target level. Keep only
// primitive answers in this decision's existing scope; overflow computes normally.
function sourceAssessmentReasonAt(record, readiness, targetLevel) {
    if (record?.assessments?.has(targetLevel)) return record.assessments.get(targetLevel);
    const reason = sourceAssessmentReason(readiness, targetLevel);
    if (record) {
        record.assessments ||= new Map();
        if (record.assessments.size < MAX_SOURCE_ASSESSMENTS) record.assessments.set(targetLevel, reason);
    }
    return reason;
}

function sourceAssessmentReason(readiness, targetLevel) {
    const hard = hardPartyReason(readiness);
    if (hard) return hard;
    if (soloSafeAtLevel(readiness, targetLevel)) return 'solo_ready';
    return readiness.effectiveLevel - targetLevel < -2 ? 'underleveled' : 'tight_level_margin';
}

function hardPartyReason(readiness) {
    if (!readiness.hasWeapon) return 'missing_weapon';
    // A support with no weapon/armour cannot be treated as a safe solo farmer,
    // even when the level arithmetic happens to look favourable.  This is a
    // hard party need, while a normally equipped bot near the target level can
    // still progress alone and merely advertise a preferred party.
    if (SUPPORT_ROLES.has(readiness.role) && readiness.armorCount < 2) return 'unprepared_support';
    return null;
}

// The highest target level the bot farms alone: a target is solo_ready
// exactly when its level <= this bound (the margin effectiveLevel - level is
// not negative). -Infinity: a hard party need, nothing is solo. An unknown
// (NaN) effective level never yields a negative margin: every level is solo.
// A NaN target level (a non-numeric npcLevel) is solo too: soloSafeAtLevel.
function soloLevelBound(readiness) {
    if (hardPartyReason(readiness)) return -Infinity;
    return Number.isNaN(readiness.effectiveLevel) ? Infinity : readiness.effectiveLevel;
}

function partyNeedForSource(state = {}, source = {}) {
    return partyNeedAssessmentForSource(state, source).need;
}

function partyNeedReasonForSource(state = {}, source = {}) {
    return partyNeedAssessmentForSource(state, source).reason;
}

function targetHasAvailableRoute(target, state = {}, options = {}) {
    if (!target) return false;
    if (marketOfferForTarget(target, state, options)) return true;
    return !!bestDirectSource(target.selfId, options.spots || [], state, options);
}

function bestDirectSource(itemId, spots = [], state = {}, options = {}) {
    if (Array.isArray(spots) && spots.length) {
        const nativeResult = GearAcquisitionPlannerNative.bestDirectSourceForItem(
            module.exports, itemId, spots, state, options
        );
        if (nativeResult !== undefined) return nativeResult;
    }
    return bestSourceForState(sourceForItem(itemId, spots, state, options), state, options);
}

// An item's source for the bot: the one spot search's source goal (SpotSearch.rank) over the item's sources,
// ranked by this bot's value: the list's order (sourceForItem) is the effort of the bot that filled its
// shared cache, whose key holds no readiness (sourceEffort's solo-safe factor), nor a raid's estimate.
// The goal's window: a clan operation's level cap (maxSourceLevel), the bot's voluntary hunt band; a
// source the bot holds solo first, else one that needs a party (a clan's crafting takes either). The
// value: yield per effort, so the habit band (a solo bot's favourite camp among sources within it) holds
// the pick across searches while the sources stay in it; a clan's operation has no habit.
// options.sourceAllowed: the caller's verdict (a route's ground, target and kit), asked in value order.
// The excluded spots (options.excludedSpotIds) are the search's exclusions. options.countHabit: the pick
// is the route's answer (SpotSearch.rank count).
function bestSourceForState(sources = [], state = {}, options = {}) {
    const listed = options.excludedSpotIds;
    const excluded = listed instanceof Set ? listed : Array.isArray(listed) ? new Set(listed.map(String)) : null;
    const capped = Number.isFinite(options.maxSourceLevel);
    const goal = safe => ({ candidates: sources, raid: true, spot: source => source, id: source => source.spotId,
        fits: source => !(capped && !(source?.sourceKind === 'raid' || source?.raidBoss)
            && sourceTargetLevel(source) > options.maxSourceLevel)
            && sourceWithinVoluntaryHuntBand(state, source) && (!safe || soloSafeForSource(state, source)),
        value: source => 1 / sourceEffort(source, state, options) });
    const ctx = { excluded, allowed: options.sourceAllowed || null, verdicts: new Map(), mode: options.mode,
        count: options.countHabit === true, ...(options.clanCrafting ? { habit: false } : {}) };
    return options.clanCrafting ? SpotSearch.rank(state, goal(false), ctx).pick
        : SpotSearch.rank(state, goal(true), ctx).pick || SpotSearch.rank(state, goal(false), ctx).pick;
}

function itemIdForPlan(plan = {}) {
    return plan.strategy === 'direct_drop'
        ? Number(plan.target?.selfId || 0)
        : Number(plan.next?.itemId || 0);
}

function plannedMaterialAcquired(state, plan) {
    return plan?.strategy === 'craft' && Number(plan.next?.requiredTotal || 0) > 0
        && Number(state.inventory?.[plan.next.itemId]?.amount || 0) >= Number(plan.next.requiredTotal);
}

// Ordinary solo acquisition and routing must choose the same executable
// source: its field, target and room. Group objectives retain their own
// admission and recruitment rules, including explicit clan raids.
function soloPlanSourceReader(state, plan, spots, options = {}) {
    if (plan?.status !== 'active' || !['direct_drop', 'craft'].includes(plan.strategy)
        || !plan.next?.spotId || !plan.next?.npcId || state.party?.partyId || state.partyId
        || ['party', 'duo'].includes(LevelingRoutes.modeForState(state, options))
        || plan.requiresParty || plan.partyNeed && plan.partyNeed !== 'solo_ok'
        || options.clanCrafting || plan.next.sourceKind === 'raid' || plan.next.raidBoss) return null;
    const allowed = sourceRouteReader(state, { ...options, spots });
    // The crowd is read at arrival (design rules), never at the choice.
    return (spot, npcId) => !!spot && allowed(spot, npcId);
}

// The plan's source now: none for a plan in leveling recovery (the bot hunts for its lost level), a craft
// plan whose material is in the bag, or a target the bot may not acquire; else the item's best source
// (bestSourceForState). options.unlisted (the solo route, BotRoute.huntSpot): with no source picked, the
// plan's own source when the item's list misses it (another level's yield, a spoil source picked with a
// partner), under the same verdict and exclusions; one the list holds was refused by the search (its
// window, the verdict, the marks): none.
function bestSourceForPlan(state = {}, plan = {}, spots = [], options = {}) {
    if (!acquisitionTargetAllowed(state, plan)) return null;
    if (levelingRecoveryFor(state, plan, options.timestamp)) return null;
    if (plan?.status !== 'active' || plannedMaterialAcquired(state, plan)) return null;
    const itemId = itemIdForPlan(plan);
    if (!itemId) return null;
    // A caller's own verdict (a solo bot's route, BotRoute.huntSpot: the same source route reader; a party's
    // ground) stands in for the solo plan's.
    const reader = options.sourceAllowed ? null : soloPlanSourceReader(state, plan, spots, options);
    if (!reader && options.unlisted !== true && Array.isArray(spots) && spots.length) {
        const nativeResult = GearAcquisitionPlannerNative.bestDirectSourceForItem(module.exports, itemId, spots, state, options);
        if (nativeResult !== undefined) return nativeResult;
    }
    const allowed = reader ? source => reader(SpotIndex.spotById(spots, source.spotId), source.npcId) : options.sourceAllowed;
    const sources = sourceForItem(itemId, spots, state, options);
    const best = bestSourceForState(sources, state, reader ? { ...options, sourceAllowed: allowed } : options);
    const next = plan.next;
    if (best || !options.unlisted || next?.spotId == null
        || sources.some(source => String(source.spotId) === String(next.spotId) && Number(source.npcId) === Number(next.npcId))) return best;
    if (new Set([...(options.excludedSpotIds || [])].map(String)).has(String(next.spotId))) return null;
    return !allowed || allowed({ spotId: next.spotId, npcId: next.npcId }) ? next : null;
}

function safeFallbackForPlan(state = {}, plan = {}, spots = [], options = {}) {
    if (!acquisitionTargetAllowed(state, plan)) return null;
    if (!plan || !['active', 'blocked'].includes(plan.status)) return null;
    const itemId = plan.strategy === 'direct_drop'
        ? Number(plan.target?.selfId || 0)
        : Number(plan.next?.itemId || 0);
    if (!itemId) return null;
    return bestSourceForState(sourceForItem(itemId, spots, state, options)
        .filter((source) => soloSafeForSource(state, source)), state, options);
}

function retargetPlanSource(state = {}, plan = {}, source = null) {
    if (!source || !plan || !['direct_drop', 'craft'].includes(plan.strategy)) return plan;
    const itemId = itemIdForPlan(plan);
    if (!itemId) return plan;
    const assessment = partyNeedAssessmentForSource(state, source);
    const next = {
        spotId: source.spotId, npcId: Number(source.npcId || 0) || null, npcName: source.npcName || null,
        kind: source.kind || 'drop', sourceKind: source.sourceKind || source.kind || 'drop',
        raidBoss: source.raidBoss === true, sharedEncounter: source.sharedEncounter === true,
        raidRosterSize: Number(source.raidRosterSize || 0) || null,
        raidBossTemplateId: Number(source.raidBossTemplateId || 0) || null,
        itemId, amount: plan.next?.amount || 1, requiredTotal: plan.next?.requiredTotal
    };
    const materials = plan.strategy === 'craft'
        ? (plan.materials || []).map((m) => (Number(m.selfId) === itemId ? { ...m, sourceSpotId: source.spotId } : m))
        : plan.materials;
    const dec = addon.botAiGearRetargetPlan(
        plan.strategy,
        plan.expectedKillsLimit != null ? Number(plan.expectedKillsLimit) : undefined,
        plan.targetProgress ? { npcId: Number(plan.targetProgress.npcId || 0), resolves: Number(plan.targetProgress.resolves || 0), targetKills: Number(plan.targetProgress.targetKills || 0) } : undefined,
        Number(source.npcId || 0), Number(source.expectedYield || 0),
        plan.strategy === 'direct_drop' ? sourceEffort(source, state) : 0,
        targetCombatCounter(state, source.npcId)
    );
    if (dec.blocked) {
        return withRateProfile({ ...plan, status: 'blocked', reason: 'equipment_effort_limit', strategy: 'none',
            target: null, recipeId: null, expectedKills: 0, materials: [], next: null });
    }
    return withRateProfile({
        ...plan, next, materials, partyNeed: assessment.need, partyNeedReason: assessment.reason,
        requiresParty: assessment.need === 'required',
        ...(plan.strategy === 'direct_drop' ? { expectedKills: dec.expectedKills, expectedEffort: dec.expectedEffort, targetProgress: dec.targetProgress } : {})
    });
}

function replacementPlanFor(state = {}, previousPlan = {}, spots = [], options = {}) {
    const recovery = options.levelingRecovery || levelingRecoveryFor(state, previousPlan, options.timestamp);
    if (recovery) return levelingRecoveryPlan(state, recovery, previousPlan);
    const offerOptions = { ...options, origin: offerOrigin(state, { ...options, spots }) };
    const weaponBridge = npcEquipmentBridgePlan(state, offerOptions);
    if (weaponBridge) return weaponBridge;
    const targetId = Number(previousPlan?.target?.selfId || 0);
    const excluded = new Set((options.excludedTargetIds || []).map(Number).filter(Boolean));
    if (!excluded.has(targetId) && acquisitionTargetAllowed(state, previousPlan)) {
        // Check before refreshing collected inputs: a newly listed finished
        // item is still a valid shortcut while the recipe is in preparation.
        if (!options.finishedOfferChecked && previousPlan.strategy === 'craft' && ['active', 'component_ready'].includes(previousPlan.status)) {
            const market = fundedMarketPlanForTarget(state, targetId, offerOptions);
            if (market) return market;
        }
        if (plannedMaterialAcquired(state, previousPlan)) {
            const refreshed = planFor(state, { ...options, spots, recipeId: previousPlan.recipeId });
            if (['active', 'component_ready', 'ready_to_craft', 'complete'].includes(refreshed?.status)) return refreshed;
        }
        // A new funded listing can replace a retained farm or craft route on
        // the next resolve, without waiting for that route to fail first.
        if (['direct_drop', 'craft'].includes(previousPlan.strategy) && !(options.finishedOfferChecked && previousPlan.strategy === 'craft')
            && previousPlan.status === 'active') {
            const market = fundedMarketPlanForTarget(state, targetId, offerOptions);
            if (market) return market;
        }
        const source = bestSourceForPlan(state, previousPlan, spots, options);
        if (source) return retargetPlanSource(state, previousPlan, source);
    }
    const market = targetId ? marketPlanForTarget(state, targetId, offerOptions) : null;
    if (market) return market;
    if (targetId) excluded.add(targetId);
    const planner = module.exports.planFor || planFor;
    const replacement = planner(state, {
        ...options,
        spots,
        excludedTargetIds: [...excluded]
    });
    if (replacement?.status !== 'blocked') return replacement;
    return {
        status: 'complete',
        reason: 'no_available_equipment_alternative',
        strategy: 'none',
        recipeId: null,
        materials: [],
        next: null
    };
}

// Empty selections preserve the real shared view and its derived caches.
const NO_SOURCES = GameCatalogue.sourceIndexFor();
function sourceIndexFor(spots = []) {
    const byItemId = GameCatalogue.sourceIndexFor(spots);
    if (byItemId !== NO_SOURCES && byItemId !== sourceIndexCache.byItemId) {
        sourceIndexCache = { byItemId, resolved: new Map(), yields: new Map(),
            plainYields: new Map(), deepYields: new Map(), plainRatesKey: null, huntable: new Map() };
    }
    return byItemId;
}

// The hunt-rule view of an index record: the fields the band, party and
// capacity rules read. Materialized sources and source facts share it.
function sourceTargetOf(entry) {
    const { reward, spot, kind } = entry, raidBoss = spot?.raidBoss === true;
    return { npcId: Number(reward.selfId), npcLevel: sourceRecordNpcLevel(entry), spotId: spot.id,
        spotLevel: sourceRecordSpotLevel(spot), sourceKind: raidBoss ? 'raid' : kind, raidBoss };
}
function sourceRecordNpcLevel({ spot, npcLevel }) {
    return Number(npcLevel || spot?.avgLevel || 1);
}
function sourceRecordSpotLevel(spot) {
    return Number(spot.avgLevel || 1);
}

// One materialized source of an index record for a killer level.
function materializeSource(entry, itemId, killerLevel, ratesKey) {
    const { reward, spot, kind } = entry, target = sourceTargetOf(entry);
    const { chance, expectedYield } = dropYieldFor(reward, itemId, kind, target.npcLevel, killerLevel, ratesKey);
    if (!chance) return null;
    return {
        npcId: target.npcId,
        npcName: reward.template?.name || `NPC ${reward.selfId}`,
        kind,
        chance,
        expectedYield,
        spotId: target.spotId,
        spotLevel: target.spotLevel,
        npcLevel: target.npcLevel,
        capacity: LevelingRoutes.capacityForSpot(spot),
        sourceKind: target.sourceKind,
        raidBoss: target.raidBoss,
        sharedEncounter: spot?.sharedEncounter === true,
        raidEstimate: spot?.raidEstimate || null,
        raidRosterSize: spot?.raidBoss === true
            ? Math.max(RAID_MIN_ROSTER_LABOR, Number(spot.raidRosterSize || 0))
            : null,
        raidBossTemplateId: spot?.raidBoss === true
            ? Number(spot.raidBossTemplateId || reward.selfId)
            : null
    };
}

function sourceForItem(itemId, spots = [], state = {}, options = {}) {
    if (Progression.marketOnly(state, catalogItem(itemId))) return [];
    if (Progression.isCGradeHelmet(catalogItem(itemId))) return [];
    const sourceCache = options.sourceCache;
    const spoilCapable = options.spoilCapable === true || roleFor(state) === 'spoiler';
    const allowRaidSources = options.allowRaidSources === true;
    // The list's members and yields read the item, the killer's level, spoil and raid admission (and the
    // rates: resolvedKey). Its order (effort) also reads the filling bot's readiness and a raid's estimate,
    // not keyed: a reader that needs its own best ranks by its own value (bestSourceForState).
    const cacheKey = `${Number(itemId)}:${Number(state.level || 0)}:${spoilCapable ? 1 : 0}:${allowRaidSources ? 1 : 0}`;
    if (sourceCache?.has(cacheKey)) return sourceCache.get(cacheKey);
    const sourceIndex = sourceIndexFor(spots);
    // The resolved lists below belong to the cached spot list; no spots means none.
    if (sourceIndex === NO_SOURCES) {
        sourceCache?.set(cacheKey, []);
        return [];
    }
    const ratesKey = sourceYieldRatesKey();
    const resolvedKey = `${cacheKey}:${ratesKey}`;
    const entries = sourceIndex.get(Number(itemId)) || [];
    const materialize = entry => materializeSource(entry, itemId, Number(state.level || 0), ratesKey);
    const cached = sourceIndexCache.resolved.get(resolvedKey);
    if (cached) {
        const sources = Array.from(cached, ordinal => materialize(entries[ordinal]));
        sourceCache?.set(cacheKey, sources);
        return sources;
    }
    const ranked = entries.flatMap((entry, ordinal) => {
        if ((entry.kind === 'spoil' && !spoilCapable) || (entry.spot?.raidBoss === true && !allowRaidSources)) return [];
        const source = materialize(entry);
        return source ? [{ source, ordinal, effort: sourceEffort(source, state, options) }] : [];
    })
        // Effort once per source, not once per comparison.
        .sort((a, b) => a.effort - b.effort || b.source.expectedYield - a.source.expectedYield);
    const sources = ranked.map(entry => entry.source);
    if (sourceIndexCache.resolved.size >= MAX_RESOLVED_SOURCE_CACHE) {
        sourceIndexCache.resolved.delete(sourceIndexCache.resolved.keys().next().value);
    }
    const Ordinals = entries.length <= 65536 ? Uint16Array : Uint32Array;
    sourceIndexCache.resolved.set(resolvedKey, Ordinals.from(ranked, entry => entry.ordinal));
    sourceCache?.set(cacheKey, sources);
    return sources;
}

function sourceCacheSize() {
    return { resolved: sourceIndexCache.resolved.size,
        packedBytes: [...sourceIndexCache.resolved.values()].reduce((bytes, row) => bytes + row.byteLength, 0),
        yields: sourceYieldCount() };
}

function sourceYieldRatesKey() {
    const rates = ProgressionRates.profile();
    return `${rates.drop}:${rates.spoil}:${rates.adena}`;
}

// One synchronous projection reads one rate profile. Reuse the planner's
// bounded yield pairs without its route sorting or NPC-level fallback.
function sourceYieldReaderFor(killerLevel) {
    const ratesKey = sourceYieldRatesKey();
    return (source, itemId) => dropYieldFor(source.reward, itemId, source.kind,
        source.npcLevel, killerLevel, ratesKey);
}

// Finite farm and spoil facts of one item for one bot:
// every known source, eligible by the rules the bot hunts and spoils by, or
// with the reason it is not. Hours for `units` come from the spot's kills
// per hour (the same SpotEconomics row the bot chooses spots by) times the
// yield and the NPC's share of the spot. An hour there costs the bot its own
// hour (1, the hour measure) less what the spot gives back (valueHours);
// travel to a spot other than the current one is a round trip to the
// spot's regional town. Unknown is explicit, never free.
// invoke(), not require(): a require() in the per-source loop re-resolved the
// module path on every ready source (21% of the cold worker in a live profile).
// A spot's regional town depends only on its fixed centre and the static
// town regions: one answer per planning spot object, no per-bot state.
const spotTowns = new WeakMap();
function* spotTown(spot) {
    if (!spotTowns.has(spot)) spotTowns.set(spot, spot.center ? (yield* invoke('GameServer/Bot/Economy/EconomicTrip').regionalTown(spot.center))?.name || null : null);
    return spotTowns.get(spot);
}
// A driver slices the loop per SOURCE_FACT_STEP records: a step per record
// cost more than the record itself (the wish drains it synchronously).
// options.readyOnly (the wish's case): only ready facts are returned and
// refusals are never built as objects (74% of records). options.counts (a
// Map, for diagnostics) counts every record by 'ready' or its reason, in
// record order; it implies readyOnly.
// The synchronous wish reader's bestForWish keeps one winner using scalar
// spoilOnly, progressionRequired and hourAdena inputs; all rows are still read.
const SOURCE_FACT_STEP = 64;
function sourceSpoilerFor(state) {
    return invoke('GameServer/Bot/Population/ColdKillRewards').spoilerFor(state,
        { skills: invoke('GameServer/Bot/Population/ColdCombatProfile').skillsFor(state) }) || false;
}
function writeReadySourceFact(fact, kind, spotId, npcId, itemId, units, expectedYield,
    perHour, hours, valueHours, netHourCost, town, tripHours, tripFees, costHours) {
    fact.kind = kind; fact.spotId = spotId; fact.npcId = npcId;
    fact.itemId = itemId; fact.units = units; fact.expectedYield = expectedYield;
    fact.status = 'ready'; fact.perHour = perHour; fact.hours = hours;
    fact.valueHours = valueHours; fact.netHourCost = netHourCost;
    fact.town = town; fact.tripHours = tripHours; fact.tripFees = tripFees;
    fact.costHours = costHours;
    return fact;
}
// A source is executable only on ground the solo route executor admits.
// The bot's ground verdict per planning spot: the clauses only its build
// moves (the spot's raid flag, the level fit, the kit matchup of the bot
// alone), 2 bits per spot at its ordinal in `spots` (SpotIndex.ordinalFor):
// 0 unknown, 1 allowed, 2 refused, filled as the walk asks. The wish build
// keeps the record with the bot's held build (EconomyContext, dropped when its
// kit fact moved: PIECE_FACTS.ground); kept = that record, or null.
// The reads the kit fact does not name are checked by each reader against
// the copies beside the bits: the list's length, the economic hunt (the
// bot's wish focus), the matchup's highest target level (LevelingRoutes
// safetyOptions: the recovery penalty, whose clean wins move no section, and
// the route mode), the party ground flag (BotHuntingGroundPolicy) and the
// solo profile key (BotTargetMatchup.profileKey: alive, the summon beside it,
// the kind of shot), read with the bot ready (BotTargetMatchup.readyProfiles).
// The spot exclusions (step-counted marks, no section) are never kept.
const GROUND_ALLOWED = 1, GROUND_REFUSED = 2;
// Kept verdicts dropped because shots ended or came back (the health line).
let sourceShotFlips = 0;
function sourceGround(spots = [], kept = null) {
    return kept?.spots === spots ? kept : { spots, length: -1, targetLevel: -1, grouped: null,
        solo: null, cells: null, economicCells: null, species: null };
}
// Diagnostics only: one reused reader in 64 also checks its kept cells
// against a fresh verdict (source_route:ground:checked|disagree).
let groundShadows = 0;
// options.ground: a sourceGround record to read and fill (counted as
// source_route:ground:reuse|build); without one a call-local record over
// options.spots. options.matchupProfiles: the state's solo profiles at this
// timestamp, when the caller already read them (the build's income route).
// Each (spot, species) of a spot list has one ordinal: a kept ground holds two
// bits per pair, shared by no bot, indexed by this one table per list.
const SPECIES_SPOT_SHIFT = 2 ** 20;
const speciesIndexes = new WeakMap();
function speciesPairs(spots) {
    let index = speciesIndexes.get(spots);
    if (!index) {
        index = new Map();
        spots.forEach((spot, at) => {
            for (const id of spot.npcEntries?.length ? spot.npcEntries.map(row => row.selfId) : spot.npcSelfIds || [])
                if (!index.has(at * SPECIES_SPOT_SHIFT + Number(id))) index.set(at * SPECIES_SPOT_SHIFT + Number(id), index.size);
        });
        speciesIndexes.set(spots, index);
    }
    return index;
}
const speciesPair = (spots, at, npcId) => speciesPairs(spots).get(at * SPECIES_SPOT_SHIFT + Number(npcId));

function sourceRouteReader(state, options = {}) {
    const timestamp = options.timestamp ?? Date.now();
    const excluded = SpotRiskPolicy.excludedSpotIdsForStates([state], timestamp);
    const Spots = invoke('GameServer/Bot/AI/SpotService');
    const economicHunt = invoke('GameServer/Bot/Economy/EquipmentIncomeRoute').economicHunt(state);
    const soloOptions = { timestamp, mode: 'solo' };
    const targetLevel = LevelingRoutes.safetyOptions(state, soloOptions).maxTargetLevel ?? 0;
    // The hunting-ground clause admits party-only ground to a grouped bot.
    const grouped = BotHuntingGroundPolicy.isParty(state, { mode: 'solo' });
    const level = Number(state.level || 1);
    // The solo profiles, read once per reader: up front for a kept record
    // (their key is one of its copies), else at the first matchup clause.
    // A source is a spot picked ahead: the bot's side reads ready, so a
    // fight's HP and MP move no verdict and shots only when they end or return.
    const readProfiles = () => BotTargetMatchup.readyProfiles(
        options.matchupProfiles || BotTargetMatchup.stateProfiles(state, soloOptions), state, timestamp);
    let profiles = options.matchupProfiles || options.ground ? readProfiles() : null;
    const solo = profiles && BotTargetMatchup.profileKey(profiles);
    const ground = options.ground || sourceGround(options.spots || []);
    const spots = ground.spots;
    // The level clause reads the economic hunt, which turns with the bot's
    // focus: each side keeps its own cells, so the turn moves neither.
    const reused = ground.cells !== null && ground.length === spots.length
        && ground.targetLevel === targetLevel && ground.grouped === grouped && ground.solo === solo;
    // Diagnostics: what moved the kept cells.
    const moved = Diagnostics.active() && !reused ? ground.cells === null ? 'first'
        : ground.targetLevel !== targetLevel ? 'target_level' : ground.grouped !== grouped ? 'grouped' : ground.solo !== solo ? 'kit' : 'spots' : '';
    if (!reused && ground.cells !== null && ground.solo >= 0 && solo >= 0
        && BotTargetMatchup.shotKindOfKey(ground.solo) !== BotTargetMatchup.shotKindOfKey(solo)) sourceShotFlips++;
    if (!reused) Object.assign(ground, { length: spots.length, targetLevel, grouped, solo,
        cells: new Uint8Array((spots.length + 3) >> 2), economicCells: null, species: null });
    const cells = economicHunt ? ground.economicCells ||= new Uint8Array(ground.cells.length) : ground.cells;
    const diagnostic = Diagnostics.active();
    if (diagnostic && options.ground) Diagnostics.count('source_route', 'ground', reused ? 'reuse' : 'build');
    if (diagnostic && options.ground && !reused) Diagnostics.count('source_route', 'ground_moved', moved);
    // A sampled reader notes the ordinals it checked or filled itself.
    const shadow = diagnostic && reused && (Trace.detailed(state.characterId) || (++groundShadows & 63) === 0)
        ? new Set() : null;
    // An excluded spot counts once per reader, as each refusal used to.
    const countedExcluded = diagnostic ? new Set() : null;
    // The first kept clause that refuses the spot, cheap ones first: the
    // matchup verdict (profiles, NPC verdicts) is the costly one.
    const refusal = spot => {
        if (spot.raidBoss === true) return 'raid';
        if (!Spots.isSuitable(spot, level, soloOptions)
            && !(economicHunt && Number(spot.avgLevel || spot.minLevel || 1) >= level - 15)) return 'level';
        profiles ||= readProfiles();
        if (!LevelingRoutes.isSpotAllowedForState(spot, state, { ...soloOptions, matchupProfiles: profiles })) return 'matchup';
        return null;
    };
    const reader = (spot, npcId = 0) => {
        const at = SpotIndex.ordinalFor(spots, spot), shift = (at & 3) << 1;
        let cell = at < 0 ? 0 : cells[at >> 2] >> shift & 3;
        if (shadow && cell && !shadow.has(at)) {
            shadow.add(at);
            Diagnostics.count('source_route', 'ground', 'checked');
            if ((refusal(spot) ? GROUND_REFUSED : GROUND_ALLOWED) !== cell) Diagnostics.count('source_route', 'ground', 'disagree');
        }
        if (cell === GROUND_REFUSED) return false;
        if (excluded.size && excluded.has(String(spot.id))) {
            if (countedExcluded && !countedExcluded.has(spot)) {
                countedExcluded.add(spot);
                Diagnostics.count('source_route', 'refused', 'excluded');
            }
            return false;
        }
        if (!cell) {
            const refused = refusal(spot);
            if (refused && diagnostic) Diagnostics.count('source_route', 'refused', refused);
            cell = refused ? GROUND_REFUSED : GROUND_ALLOWED;
            if (at >= 0) { cells[at >> 2] |= cell << shift; shadow?.add(at); }
        }
        if (cell !== GROUND_ALLOWED) return false;
        if (!npcId) return true;
        // A safe field may contain a species whose every pull the native
        // fight refuses. That species cannot supply this item, even when
        // the other mobs make the field's overall safety fraction pass.
        const entry = spot.npcEntries?.length
            ? spot.npcEntries.find(row => Number(row.selfId) === Number(npcId))
            : spot.npcSelfIds?.some(id => Number(id) === Number(npcId)) ? { selfId: npcId, count: 1 } : null;
        if (!entry) return false;
        const verdict = () => BotTargetMatchup.speciesPulls(profiles, entry,
            { soloSafety: true, maxTargetLevel: targetLevel || null })?.canHunt === true;
        const pair = options.ground && at >= 0 ? speciesPair(spots, at, npcId) : undefined;
        if (pair !== undefined) {
            ground.species ||= new Uint8Array((speciesPairs(spots).size + 3) >> 2);
            const known = ground.species[pair >> 2] >> ((pair & 3) << 1) & 3;
            if (known) {
                if (shadow) {
                    Diagnostics.count('source_route', 'species', 'checked');
                    if ((verdict() ? GROUND_ALLOWED : GROUND_REFUSED) !== known) Diagnostics.count('source_route', 'species', 'disagree');
                }
                return known === GROUND_ALLOWED;
            }
        }
        profiles ||= readProfiles();
        if (!profiles.length) return true;
        const can = verdict();
        if (pair !== undefined) ground.species[pair >> 2] |= (can ? GROUND_ALLOWED : GROUND_REFUSED) << ((pair & 3) << 1);
        return can;
    };
    // What a verdict reads beside the ground's own cells (kept, or filled by
    // this reader: their identity is the rest): named, for a holder of facts
    // made with this reader (KeptSourceFacts).
    reader.inputs = () => [['economicHunt', economicHunt], ['excluded', [...excluded].map(String).sort().join(',')]];
    GearAcquisitionPlannerNative.attachRouteMeta(reader, state, {
        ground, hasGroundOption: !!options.ground, spots, economicHunt, targetLevel, grouped, excluded,
        getProfiles: () => (profiles ||= readProfiles())
    });
    return reader;
}

// What a wish's sourceFacts walk reads of the bot and the world beside its
// options (the spot values, the route reader, trips, the spoiler and the band
// it is given): named, for a holder of its facts (KeptSourceFacts).
function sourceFactInputs(state = {}) {
    return [['rates', sourceYieldRatesKey()], ['level', Number(state.level || 0)],
        ['readiness', JSON.stringify(combatReadiness(state))],
        ['current', String(state.stats?.travel?.spotId || state.spotId || null)]];
}
function* sourceFacts(state = {}, itemId, units = 1, options = {}) {
    const timestamp = options.timestamp ?? Date.now();
    const bestForWish = options.bestForWish;
    const counts = options.counts || null;
    const routeAllowed = options.routeAllowed || sourceRouteReader(state, { ...options, timestamp });
    if (bestForWish && !counts && !Diagnostics.active()) {
        const nativeFacts = yield* GearAcquisitionPlannerNative.bestWishSourceFact(
            module.exports, state, itemId, units, { ...options, timestamp }, routeAllowed
        );
        if (nativeFacts !== undefined) return nativeFacts;
    }
    const ratesKey = sourceYieldRatesKey(), killerLevel = Number(state.level || 0);
    const entries = sourceIndexFor(options.spots || []).get(Number(itemId)) || [];
    const spotValue = options.spotValue
        || SpotEconomics.create(state, { timestamp });
    const trips = options.trips || new Map();
    const current = String(state.stats?.travel?.spotId || state.spotId || null);
    const spoilOnly = bestForWish?.spoilOnly, progressionRequired = bestForWish?.progressionRequired;
    const hourAdena = bestForWish?.hourAdena;
    const readyOnly = !!(counts || options.readyOnly || bestForWish);
    const minGap = sourceMinLevelGap(!!options.economicLower);
    let spoiler = options.spoiler;
    let readiness = null;
    const readReadiness = () => {
        if (readiness === null) {
            const scoped = readinessRecord(state);
            readiness = scoped ? scoped.readiness : computeCombatReadiness(state);
        }
        return readiness;
    };

    const facts = [];
    let bestCost, processed = 0, boundSkipped = 0, boundWalked = 0;
    const recordBound = Boolean(bestForWish && Diagnostics.active());
    for (let ordinal = 0; ordinal < entries.length; ordinal++) {
        const entry = entries[ordinal], { spot, kind } = entry, npcLevel = sourceRecordNpcLevel(entry);
        const value = dropYieldFor(entry.reward, itemId, kind, npcLevel, killerLevel, ratesKey);
        if (!value.chance) continue;
        if (processed++ % SOURCE_FACT_STEP === 0) yield 'source';
        const expectedYield = value.expectedYield;
        const npcId = Number(entry.reward.selfId);
        let status = 'ineligible', reason = spot?.raidBoss === true ? 'raid' : null;
        if (!reason && kind === 'spoil') {
            if (spoiler === undefined) spoiler = sourceSpoilerFor(state);
            if (!spoiler) reason = 'spoil_skill';
        }
        const staticHuntable = reason ? true : sourceNpcHuntable(npcId);
        if (!reason && !staticHuntable) reason = 'cannot_hunt';
        if (!reason && killerLevel && npcLevel && npcLevel - killerLevel < minGap) reason = 'level_band';
        if (!reason && (kind === 'raid' || !soloSafeAtLevel(readReadiness(), sourceRecordTargetLevel(entry)))) {
            reason = 'party_needed';
        }
        if (recordBound && spot?.raidBoss !== true && (reason === 'spoil_skill' ? sourceNpcHuntable(npcId) : staticHuntable)) {
            if (reason === 'spoil_skill' || reason === 'level_band' || reason === 'party_needed') boundSkipped++;
            else boundWalked++;
        }
        if (!reason && !routeAllowed(spot, npcId)) reason = 'route_ineligible';

        let row = null, perHour = 0, trip = null, town = null;
        if (!reason) {
            status = 'unknown';
            row = spotValue(spot);
            perHour = Number(row?.kills) * expectedYield
                * Number(entry.sourceCount || 0) / Math.max(1, Number(entry.totalCount || 0));
            if (!(perHour > 0)) reason = 'yield';
            else if (!Number.isFinite(row.valueHours)) reason = 'income';
        }
        if (!reason) {
            trip = { known: true, hours: 0, fees: 0 };
            if (String(spot.id) !== current) {
                town = spotTowns.has(spot) ? spotTowns.get(spot) : yield* spotTown(spot);
                if (town && !trips.has(town)) trips.set(town, options.trip ? options.trip.details(town)
                    : yield* invoke('GameServer/Bot/Economy/EconomicTrip').details(state, town));
                trip = town ? trips.get(town) : { known: false };
            }
            if (!trip?.known) reason = 'route';
        }
        if (counts) counts.set(reason || 'ready', (counts.get(reason || 'ready') || 0) + 1);
        if (reason) {
            if (!readyOnly) facts.push({ kind, spotId: spot.id, npcId, itemId: Number(itemId), units, expectedYield, status, reason });
            continue;
        }
        const hours = units / perHour, netHourCost = Math.max(0, 1 - row.valueHours);
        const spotId = spot.id, factItemId = Number(itemId), valueHours = row.valueHours;
        const tripHours = trip.hours, tripFees = trip.fees, costHours = hours * netHourCost + trip.hours;
        if (bestForWish) {
            if (spoilOnly && kind !== 'spoil') continue;
            const cost = progressionRequired ? hours + tripHours + tripFees / Math.max(1, hourAdena) : costHours;
            if (facts.length && !(cost < bestCost)) continue;
            bestCost = cost;
        }
        const fact = writeReadySourceFact(bestForWish ? facts[0] || {} : {}, kind, spotId, npcId,
            factItemId, units, expectedYield, perHour, hours, valueHours, netHourCost, town, tripHours, tripFees, costHours);
        if (bestForWish) facts[0] = fact;
        else facts.push(fact);
    }
    if (recordBound) {
        Diagnostics.count('source_bound', 'skip', 'records', boundSkipped);
        Diagnostics.count('source_bound', 'walk', 'records', boundWalked);
    }
    return facts;
}

// A drop yield depends only on the reward, the item and the deep-blue level
// penalty: keep it as a number pair per rate profile. Craft routes evaluate
// many materials, so the bounded source lists above are rebuilt often; this
// keeps a rebuild from recomputing every reward roll.
// Without a deep-blue penalty (every fact the hunt band admits) the pair is
// keyed by numbers, not a five-part string: the same bound, a cheaper read.
// A deep-blue drop or spoil with a whole penalty is keyed by numbers too, in
// its own map: its string key was built and hashed on every read.
const PLAIN_YIELD_ITEMS = 2 ** 20;
// npc, item, kind and a 7-bit penalty (0..100) stay below 2 ** 53.
const DEEP_YIELD_NPCS = 2 ** 24;
function dropYieldFor(reward, itemId, kind, npcLevel, killerLevel, ratesKey) {
    const npcId = Number(reward.selfId), item = Number(itemId);
    const penalty = Math.min(100, ProgressionRates.deepBluePenaltyPercent(npcLevel, killerLevel));
    if ((kind === 'drop' || kind === 'spoil') && Number.isInteger(npcId) && npcId >= 0 && npcId < 2 ** 31
        && Number.isInteger(item) && item >= 0 && item < PLAIN_YIELD_ITEMS
        && (penalty === 0 || (npcId < DEEP_YIELD_NPCS && Number.isInteger(penalty)))) {
        if (sourceIndexCache.plainRatesKey !== ratesKey) {
            sourceIndexCache.plainYields = new Map();
            sourceIndexCache.deepYields = new Map();
            sourceIndexCache.plainRatesKey = ratesKey;
        }
        const pair = (npcId * PLAIN_YIELD_ITEMS + item) * 2 + (kind === 'spoil' ? 1 : 0);
        const map = penalty === 0 ? sourceIndexCache.plainYields : sourceIndexCache.deepYields;
        const key = penalty === 0 ? pair : pair * 128 + penalty;
        let value = map.get(key);
        if (!value) {
            value = itemDropYield(reward, itemId, kind, { npcLevel, killerLevel });
            if (sourceYieldCount() >= MAX_SOURCE_YIELDS) evictSourceYield();
            map.set(key, value);
        }
        return value;
    }
    const key = `${ratesKey}:${reward.selfId}:${itemId}:${kind}:${penalty}`;
    let value = sourceIndexCache.yields.get(key);
    if (!value) {
        value = itemDropYield(reward, itemId, kind, { npcLevel, killerLevel });
        if (sourceYieldCount() >= MAX_SOURCE_YIELDS) evictSourceYield();
        sourceIndexCache.yields.set(key, value);
    }
    return value;
}

function sourceYieldCount() {
    const { plainYields, deepYields, yields } = sourceIndexCache;
    return yields.size + (plainYields?.size || 0) + (deepYields?.size || 0);
}

// The yield maps share one bound; the largest gives up its oldest pair.
function evictSourceYield() {
    const { plainYields, deepYields, yields } = sourceIndexCache;
    let map = yields;
    if (plainYields && plainYields.size >= map.size) map = plainYields;
    if (deepYields && deepYields.size > map.size) map = deepYields;
    map.delete(map.keys().next().value);
}

// A catalog NPC's huntability is static per loaded NPC table (the index
// cache is rebuilt when that table changes).
function sourceNpcHuntable(npcId) {
    const huntable = sourceIndexCache.huntable;
    if (!huntable.has(npcId)) huntable.set(npcId, isBotEligibleSourceNpcId(npcId));
    return huntable.get(npcId);
}

function stationRecipeIds() {
    return CraftShopService.publishedStationRecipes().ids;
}

// This is route evidence for the clan planner; the shared wish graph owns
// the purchases and both physical crystallizations. Only authored NPC stock
// and Luxury exchanges can establish this renewable material source.
function crystalSupplyForMaterial(state, requiredAmount, options) {
    if (Number(state.level) < 52) return null;
    const Crystals = invoke('GameServer/Bot/Economy/BotCrystallization');
    const Luxury = invoke('GameServer/Bot/Economy/BotLuxuryExchange');
    let inputs = options.sourceCache?.get('crystal_supply_inputs');
    if (inputs === undefined) {
        // The quote's native trip cost is charged once below. Executable
        // leaves still require the worker's prepared trip to Giran.
        const trip = { known: true, hours: 0, fees: 0 };
        const offers = new Map();
        const purchase = id => {
            if (!offers.has(id)) offers.set(id, npcOfferForTarget(catalogItem(id), state, options));
            const offer = offers.get(id);
            return offer?.town === 'Giran' && Number(offer.price) > 0
                ? { ...offer, availableUnits: Infinity, tripHours: 0, tripFees: 0 } : null;
        };
        const d = Crystals.choices(state, purchase, trip).find(row => row.selfId && purchase(row.selfId));
        const dOffer = d && offers.get(d.selfId);
        const choices = d ? Crystals.choices(state, id => {
            const exchange = Luxury.recipes().get(id);
            return exchange ? { price: exchange.materials[0].amount * dOffer.price / d.net,
                sourceType: 'luxury', availableUnits: Infinity, tripHours: 0, tripFees: 0 } : null;
        }, trip, 0, 'c') : [];
        inputs = d ? { d, dOffer, choices } : null;
        options.sourceCache?.set('crystal_supply_inputs', inputs);
    }
    if (!inputs) return null;
    const { d, dOffer, choices } = inputs;
    const costs = choices.filter(row => row.selfId).map(row => {
        const exchange = Luxury.recipes().get(row.selfId);
        if (!exchange) return Infinity;
        const batches = Math.ceil(requiredAmount / row.net);
        const needD = Math.max(0, exchange.materials[0].amount * batches - Number(state.inventory?.[1458]?.amount || 0));
        return Math.ceil(needD / d.net) * Number(dOffer?.price || 0);
    });
    const price = Math.min(...costs);
    if (!Number.isFinite(price)) return null;
    return { kind: 'crystal_supply', itemId: 1459, requiredAmount,
        requiredTotal: requiredAmount + Number(state.inventory?.[1459]?.amount || 0),
        effort: 16 + (price <= PurchaseFunding.spendable(state, options.buyOrderEscrow, { upperBound: true })
            ? 4 : marketEffort({ ...dOffer, price }, state)) };
}

function farmSourceForMaterial(itemId, state, spots, allowedRecipeIds, requiredAmount = 1, visited = new Set(), options = {}) {
    if (visited.has(Number(itemId))) return null;
    if (Number(itemId) === 1459) {
        const supply = crystalSupplyForMaterial(state, requiredAmount, options);
        if (supply) return supply;
    }
    const purchase = marketOfferForTarget(catalogItem(itemId), state, options);
    if (purchase && Number(purchase.price) > 0 && (purchase.sourceType === 'npc'
        || Number(purchase.count ?? purchase.amount) >= requiredAmount)) return {
        kind: 'material_market', itemId: Number(itemId), requiredAmount,
        requiredTotal: requiredAmount + Number(state.inventory?.[itemId]?.amount || 0),
        effort: Number(purchase.price) * requiredAmount <= PurchaseFunding.spendable(state, options.buyOrderEscrow, { upperBound: true })
            ? 4 : marketEffort({ ...purchase, price: Number(purchase.price) * requiredAmount }, state)
    };
    const direct = bestDirectSource(itemId, spots, state, options);
    const directRoute = direct ? { ...direct, itemId: Number(itemId), requiredAmount,
        requiredTotal: requiredAmount + Number(state.inventory?.[itemId]?.amount || 0),
        effort: requiredAmount * sourceEffort(direct, state, options) } : null;
    const preparedComponent = options.recipeCatalog?.get(Number(itemId));
    const nativeComponent = preparedComponent || C4RecipeItems.resolveByProductId(itemId);
    const component = preparedComponent || nativeComponent && ClanCrafting.recipeForProvider(nativeComponent, options.craftProviders?.[nativeComponent.recipeId]);
    if (!component || !allowedRecipeIds.has(Number(component.recipeId))) return directRoute;
    const nextVisited = new Set(visited).add(Number(itemId));
    const crafts = Math.max(1, Math.ceil(requiredAmount / Math.max(1, Number(component.productCount || 1))));
    const routes = [];
    for (const ingredient of component.materials || []) {
        const owned = Number(state.inventory?.[ingredient.selfId]?.amount || 0);
        const required = Number(ingredient.amount || 0) * crafts;
        if (owned >= required) continue;
        const source = farmSourceForMaterial(ingredient.selfId, state, spots, allowedRecipeIds, required - owned, nextVisited, options);
        // A recipe is viable only if every missing ingredient has a route.
        if (!source) return directRoute;
        routes.push(source);
    }
    const effort = 8 + routes.reduce((sum, route) => sum + route.effort, 0);
    if (directRoute && directRoute.effort <= effort) return directRoute;
    const next = routes.slice().sort((left, right) => right.effort - left.effort)[0];
    return { ...(next || { itemId: Number(itemId), requiredAmount }), effort };
}

function hasReadyCraftComponent(recipe, state, allowedRecipeIds, visited = new Set(), options = {}) {
    if (!recipe || visited.has(Number(recipe.recipeId))) return false;
    const nextVisited = new Set(visited).add(Number(recipe.recipeId));
    for (const material of recipe.materials || []) {
        const owned = Number(inventoryMap(state.inventory).get(Number(material.selfId)) || 0);
        if (owned >= Number(material.amount || 0)) continue;
        const preparedComponent = options.recipeCatalog?.get(Number(material.selfId));
        const nativeComponent = preparedComponent || C4RecipeItems.resolveByProductId(material.selfId);
        const component = preparedComponent || nativeComponent && ClanCrafting.recipeForProvider(nativeComponent, options.craftProviders?.[nativeComponent.recipeId]);
        if (!component || !allowedRecipeIds.has(Number(component.recipeId))) continue;
        if ((component.materials || []).every((ingredient) => (
            Number(inventoryMap(state.inventory).get(Number(ingredient.selfId)) || 0) >= Number(ingredient.amount || 0)
        )) || hasReadyCraftComponent(component, state, allowedRecipeIds, nextVisited, options)) return true;
    }
    return false;
}

function missingMaterials(recipe, inventory) {
    const owned = inventoryMap(inventory);
    return (recipe?.materials || []).map((material) => ({
        selfId: Number(material.selfId),
        amount: Number(material.amount || 0),
        owned: Number(owned.get(Number(material.selfId)) || 0),
        missing: Math.max(0, Number(material.amount || 0) - Number(owned.get(Number(material.selfId)) || 0))
    }));
}

function combinationMetadata(recipe) {
    if (!C4DualSwordCombinations.isCombination(recipe)) return null;
    return {
        type: 'dual_sword',
        resultId: Number(recipe.productId),
        stationId: recipe.station?.id || null,
        npcId: Number(recipe.station?.npcId || 0) || null,
        requirements: (recipe.materials || []).map((material) => ({
            selfId: Number(material.selfId),
            amount: Number(material.amount || 0)
        }))
    };
}

function combinationPurchase(recipe, state, options = {}) {
    if (!C4DualSwordCombinations.isCombination(recipe)) return null;
    const materials = missingMaterials(recipe, state.inventory);
    const purchases = [];
    for (const material of materials.filter(entry => entry.missing > 0)) {
        const item = catalogItem(material.selfId);
        const offer = options.npcOnly
            ? npcOfferForTarget(item, state, options) : marketOfferForTarget(item, state, options);
        if (!offer || offer.available === false || Number(offer.count ?? Infinity) < material.missing) return null;
        purchases.push({ material, item, offer });
    }
    return { materials, purchases,
        cost: purchases.reduce((sum, entry) => sum + Number(entry.offer.price) * entry.material.missing, 0) };
}

function dualSwordBridgePlan(state, options = {}) {
    if (!missingRequiredDualSword(state)) return null;
    const role = roleFor(state);
    const maxRank = rankIndex(Progression.acquisitionRankFor(state));
    const excluded = excludedTargetIds(options);
    const offers = new Map();
    const purchaseOptions = { ...options, npcOnly: true, findNpcOffer: item => {
        if (!offers.has(item.selfId)) offers.set(item.selfId, npcOfferForTarget(item, state, options));
        return offers.get(item.selfId);
    } };
    const candidates = C4DualSwordCombinations.loadRecipes().filter(recipe => Sources.allowsRecipe(recipe)).flatMap(recipe => {
        const item = catalogItem(recipe.productId);
        if (!item || rankIndex(item.etc?.rank) > maxRank || excluded.has(Number(item.selfId))
            || !suitable(item, state, role, item.etc?.rank)) return [];
        const purchase = combinationPurchase(recipe, state, purchaseOptions);
        return purchase ? [{ item, recipe, ...purchase }] : [];
    }).sort((left, right) => left.cost - right.cost
        || itemScore(right.item, role, classIdFor(state)) - itemScore(left.item, role, classIdFor(state))
        || Number(left.item.selfId) - Number(right.item.selfId));
    // A started combination is kept: its first blade may already be owned.
    const previousId = Number(state.stats?.equipmentPlan?.weaponBridge && state.stats.equipmentPlan.combine?.resultId);
    const { spendable } = npcPurchaseBudget(state, options);
    const target = chooseBridge(candidates, spendable, Math.min(maxRank, rankIndex('c')), previousId);
    if (!target) return null;
    const common = { weaponBridge: true, partyNeedReason: 'weapon_bridge', bridgeCost: target.cost,
        grade: target.item.etc.rank, combine: combinationMetadata(target.recipe) };
    if (target.purchases.length) {
        const { item, offer } = target.purchases[0];
        return { ...marketPlan(state, item, offer, { buyOrderEscrow: options.buyOrderEscrow }),
            materials: target.materials, ...common };
    }
    return { status: 'ready_to_craft', strategy: 'craft', role, phase: GearLifecycle.phaseFor(state),
        target: { selfId: Number(target.item.selfId), name: target.item.template.name, slot: Number(target.item.etc.slot) },
        recipeId: target.recipe.recipeId, materials: target.materials, next: null,
        requiresParty: false, partyNeed: 'solo_ok', expectedKills: 0,
        rateModelVersion: RATE_MODEL_VERSION, ...common };
}

function combinationBladeMarketPlan(target, materials, state, planningOptions) {
    const combine = combinationMetadata(target?.recipe);
    if (!combine) return null;
    const candidates = materials
        .filter((material) => Number(material.missing || 0) > 0)
        .map((material) => {
            const item = catalogItem(material.selfId);
            return item ? { material, item, offer: marketOfferForTarget(item, state, planningOptions) } : null;
        })
        .filter((candidate) => candidate?.offer)
        .sort((left, right) => Number(left.offer.price || Infinity) - Number(right.offer.price || Infinity));
    const selected = candidates[0];
    if (!selected) return null;
    return {
        ...marketPlan(state, selected.item, selected.offer, {
            reason: 'dual_sword_blade',
            reserve: operationalAdenaReserve(state, planningOptions.buyOrderEscrow)
        }),
        grade: String(target.item.etc?.rank || gradeForLevel(state.level)).toLowerCase(),
        materials,
        combine
    };
}

function rawPlanFor(state = {}, options = {}, planMemo = null) {
    if (options.wishTargetId && !Sources.hasSource(options.wishTargetId)
        || options.recipeId && !allowedCraftRecipe(options.recipeId, options.craftProviders?.[options.recipeId])) return {
        status: 'blocked', reason: 'unsupported_item_source', strategy: 'none', target: null,
        recipeId: null, materials: [], next: null
    };
    if (isCraftService(state)) {
        return { status: 'service', strategy: 'none', recipeId: null, materials: [], next: null };
    }
    if (!options.wishTargetId && !GearLifecycle.isGearFocusActive(state)) {
        return {
            status: 'deferred',
            phase: GearLifecycle.phaseFor(state),
            strategy: 'none',
            recipeId: null,
            materials: [],
            next: null
        };
    }
    if (!options.recipeId && missingRequiredDualSword(state)) {
        const bridge = npcWeaponBridgePlan(state, options);
        if (bridge) return bridge;
    }
    const planningOptions = {
        ...options,
        allowedRecipeIds: options.allowedRecipeIds || stationRecipeIds(),
        recipeCatalog: options.craftRecipes ? new Map(options.craftRecipes.filter(recipe => allowedCraftRecipe(recipe, options.craftProviders?.[recipe.recipeId])).map(recipe =>
            [Number(recipe.productId), require('../../Clan/ClanCraftingPolicy').recipeForProvider(recipe, options.craftProviders?.[recipe.recipeId])])) : null,
        sourceCache: options.sourceCache || new Map()
    };
    GearAcquisitionPlannerNative.attachPlanMemo(planningOptions, state, planMemo);
    const preparedTarget = !options.recipeId && (options.wishTargetId || rankIndex(gradeForLevel(state.level)) > rankIndex('d'))
        ? preferredTarget(state, planningOptions)
        : null;
    const preparedCraftReady = preparedTarget?.recipe
        && missingMaterials(preparedTarget.recipe, state.inventory)
            .every((material) => material.missing <= 0);
    const forcedMarketPlan = marketRecoveryPlanForTarget(state, options.forceMarketTargetId, options);
    if (forcedMarketPlan) return forcedMarketPlan;
    if (!options.recipeId && !options.wishTargetId && !preparedCraftReady) {
        const npcPlan = staticNpcUpgradePlan(state, planningOptions);
        if (npcPlan) return npcPlan;
        if (rankIndex(gradeForLevel(state.level)) <= rankIndex('d') && staticNpcKitAdequate(state, {
            ...planningOptions,
            evaluatedNpcUpgrade: npcPlan
        })) {
            return { status: 'complete', reason: 'npc_adequate_kit', strategy: 'none', recipeId: null, materials: [], next: null };
        }
    }
    if (!GearLifecycle.allowsCrafting(state) || gradeForLevel(state.level) === 'none') {
        const target = preparedTarget?.item || preferredNoGradeTarget(state, planningOptions) || preferredDropTarget(state, planningOptions);
        const source = target
            ? bestDirectSource(target.selfId, planningOptions.spots || [], state, planningOptions)
            : null;
        const offer = marketOfferForTarget(target, state, planningOptions);
        const directEffort = source ? sourceEffort(source, state, planningOptions) : Infinity;
        const ngStrategy = addon.botAiGearDecideNoGradeStrategy(
            Boolean(target), Boolean(source), Boolean(offer), marketEffort(offer, state), directEffort
        );
        const sourceAssessment = source ? partyNeedAssessmentForSource(state, source) : null;
        return ngStrategy === 'market' ? {
            status: 'active', phase: GearLifecycle.phaseFor(state), grade: 'none', role: roleFor(state), strategy: 'market', requiresParty: false,
            rateModelVersion: RATE_MODEL_VERSION, expectedKills: Math.ceil(marketEffort(offer, state)),
            target: { selfId: Number(target.selfId), name: target.template?.name || `Item ${target.selfId}`, slot: Number(target.etc?.slot || 0) },
            market: marketTerms(state, offer, { buyOrderEscrow: planningOptions.buyOrderEscrow }),
            recipeId: null, materials: [], next: null
        } : ngStrategy === 'direct_drop' ? {
            status: 'active', grade: 'none', role: roleFor(state), strategy: 'direct_drop',
            partyNeed: sourceAssessment.need, partyNeedReason: sourceAssessment.reason,
            requiresParty: sourceAssessment.need === 'required', rateModelVersion: RATE_MODEL_VERSION,
            expectedKills: Math.ceil(1 / Math.max(source.expectedYield, 0.000001)), expectedEffort: Math.ceil(directEffort),
            target: { selfId: Number(target.selfId), name: target.template?.name || `Item ${target.selfId}`, slot: Number(target.etc?.slot || 0) },
            recipeId: null, materials: [], next: { ...source, itemId: Number(target.selfId) }
        } : { status: 'no_grade_drop_only', grade: 'none', role: roleFor(state), strategy: 'direct_drop', rateModelVersion: RATE_MODEL_VERSION, recipeId: null, materials: [], next: null };
    }
    const target = preparedTarget || preferredTarget(state, planningOptions);
    if (!target) return { status: 'complete', reason: 'no_missing_craftable_upgrade' };

    const spots = options.spots || [];
    const materials = target.recipe ? missingMaterials(target.recipe, state.inventory) : [];
    const bladeMarketPlan = combinationBladeMarketPlan(target, materials, state, planningOptions);
    if (bladeMarketPlan) return bladeMarketPlan;
    const direct = bestDirectSource(target.item.selfId, spots, state, planningOptions);
    const allowedRecipeIds = planningOptions.allowedRecipeIds;
    const materialPlans = materials.map((material) => ({
        ...material,
        source: material.missing > 0
            ? farmSourceForMaterial(material.selfId, state, spots, allowedRecipeIds, material.missing, new Set(), planningOptions)
            : null
    }));
    const missingMaterialPlans = materialPlans.filter((material) => material.missing > 0);
    const canonical = target.recipe && C4RecipeItems.resolveByRecipeId(target.recipe.recipeId);
    const part = canonical?.materials?.find(row => Number(row.selfId) !== Number(canonical.recipeItemId));
    const partItem = part && catalogItem(part.selfId);
    const keyIds = rankIndex(target.item.etc?.rank) >= 3 && partItem?.template?.kind === 'Other.Material'
        ? new Set([Number(part.selfId), Number(canonical.recipeItemId)]) : null;
    const keyMissing = keyIds ? missingMaterialPlans.filter(row => keyIds.has(Number(row.selfId))) : [];
    const offer = marketOfferForTarget(target.item, state, planningOptions);
    const missingPool = keyMissing.length ? keyMissing : missingMaterialPlans;
    const totalMissingEfforts = missingMaterialPlans.map((m) => m.source?.effort ?? Infinity);
    const directAssessment = direct ? partyNeedAssessmentForSource(state, direct) : null;
    const decision = addon.botAiGearDecideRawPlanStrategy({
        targetRank: String(target.item.etc?.rank || 'none'),
        hasRecipe: Boolean(target.recipe),
        hasDirect: Boolean(direct),
        directYield: Number(direct?.expectedYield || 0),
        directEffort: direct ? sourceEffort(direct, state, planningOptions) : Infinity,
        directSoloSafe: Boolean(direct && directAssessment.need === 'solo_ok'),
        directIsRaid: direct?.raidBoss === true,
        clanCrafting: Boolean(options.clanCrafting),
        hasOffer: Boolean(offer),
        offerPrice: Number(offer?.price || 0),
        offerEffort: offer ? marketEffort(offer, state) : Infinity,
        spendableUpperBound: PurchaseFunding.spendable(state, planningOptions.buyOrderEscrow, { upperBound: true }),
        missingIndices: missingMaterialPlans.map((_, idx) => idx),
        missingEfforts: totalMissingEfforts,
        hasKeyMissing: keyMissing.length > 0,
        hasReadyCraftComponent: Boolean(target.recipe && missingMaterialPlans.length > 0 && !keyMissing.length
            && hasReadyCraftComponent(target.recipe, state, allowedRecipeIds, new Set(), planningOptions))
    });
    const nextMaterial = decision.strategy === 'craft'
        ? missingPool.slice().sort((a, b) => (b.source?.effort ?? Infinity) - (a.source?.effort ?? Infinity))[0] || null
        : null;
    const next = decision.strategy === 'direct_drop'
        ? direct && { ...direct, itemId: Number(target.item.selfId) }
        : decision.strategy === 'craft' ? nextMaterial?.source && { ...nextMaterial.source } : null;
    const nextAssessment = !decision.readyToCraft && !decision.componentReady && next?.spotId
        ? partyNeedAssessmentForSource(state, next)
        : { need: 'solo_ok', reason: 'solo_ready' };
    const partyNeed = nextAssessment.need;
    const combine = combinationMetadata(target.recipe);
    return {
        status: decision.status,
        phase: GearLifecycle.phaseFor(state),
        grade: String(target.item.etc?.rank || gradeForLevel(state.level)).toLowerCase(),
        role: roleFor(state),
        rateModelVersion: RATE_MODEL_VERSION,
        target: { selfId: Number(target.item.selfId), name: target.item.template?.name || `Item ${target.item.selfId}`, slot: Number(target.slot || target.item.etc?.slot || 0) },
        recipeId: target.recipe ? Number(target.recipe.recipeId) : null,
        strategy: decision.strategy,
        partyNeed,
        partyNeedReason: nextAssessment.reason,
        requiresParty: partyNeed === 'required',
        expectedKills: next ? decision.expectedKills : 0,
        expectedEffort: next ? decision.expectedEffort : 0,
        market: decision.buy ? marketTerms(state, offer, { buyOrderEscrow: planningOptions.buyOrderEscrow }) : null,
        materials: materialPlans.map(({ source, ...material }) => ({
            ...material,
            sourceSpotId: source?.spotId || null
        })),
        next: next ? { spotId: next.spotId, npcId: next.npcId, npcName: next.npcName, kind: next.kind,
            sourceKind: next.sourceKind || next.kind, raidBoss: next.raidBoss === true,
            sharedEncounter: next.sharedEncounter === true,
            raidRosterSize: Number(next.raidRosterSize || 0) || null,
            raidEstimate: next.raidEstimate || null,
            raidBossTemplateId: Number(next.raidBossTemplateId || 0) || null,
            itemId: next.itemId, amount: next.requiredAmount || 1, requiredTotal: next.requiredTotal } : null,
        ...(combine ? { combine } : {})
    };
}

function planFor(state = {}, options = {}) {
    const recovery = options.levelingRecovery || levelingRecoveryFor(state, state.stats?.equipmentPlan, options.timestamp);
    if (recovery) return levelingRecoveryPlan(state, recovery);
    const excluded = new Set((options.excludedTargetIds || []).map(Number).filter(Boolean));
    const maxExpectedKills = Number(options.maxExpectedKills);
    const planMemo = GearAcquisitionPlannerNative.createPlanMemo(options, state);
    let plan;
    for (let attempt = 0; attempt < 8; attempt++) {
        plan = rawPlanFor(state, { ...options, excludedTargetIds: [...excluded] }, planMemo);
        if (withinExpectedKillLimit(plan, maxExpectedKills)) break;
        const targetId = Number(plan?.target?.selfId || 0);
        if (!targetId || excluded.has(targetId)) break;
        excluded.add(targetId);
    }
    if (!withinExpectedKillLimit(plan, maxExpectedKills)) {
        return withRateProfile({
            status: 'blocked',
            reason: 'equipment_effort_limit',
            strategy: 'none',
            target: null,
            recipeId: null,
            materials: [],
            next: null
        });
    }
    return withRateProfile(plan);
}

function shouldFinishPreviousPlan(previous, refreshed) {
    if (!previous || !refreshed) return false;
    const mats = refreshed.materials || [];
    return addon.botAiGearShouldFinishPreviousPlan(
        previous.grade != null ? String(previous.grade) : undefined,
        previous.strategy != null ? String(previous.strategy) : undefined,
        refreshed.grade != null ? String(refreshed.grade) : undefined,
        refreshed.status != null ? String(refreshed.status) : undefined,
        mats.map((m) => Number(m.missing || 0)),
        mats.map((m) => Number(m.amount || 0))
    );
}

function scoreSpot(spot, plan) {
    return addon.botAiGearScoreSpot(
        spot?.id != null ? String(spot.id) : undefined,
        plan?.status != null ? String(plan.status) : undefined,
        plan?.next?.spotId != null ? String(plan.next.spotId) : undefined
    );
}

function sameObjective(left, right) {
    return addon.botAiGearSameObjective(
        Number(left?.target?.selfId || 0),
        left?.next?.spotId != null ? String(left.next.spotId) : undefined,
        Number(right?.target?.selfId || 0),
        right?.next?.spotId != null ? String(right.next.spotId) : undefined
    );
}

// Each such external call is one planner decision: the outermost one opens the
// readiness scope and closes it on return, so no result outlives the call.
function readinessScoped(fn) {
    return function scopedPlannerCall(...args) {
        if (readinessScope) return fn.apply(this, args);
        readinessScope = new WeakMap();
        try {
            return fn.apply(this, args);
        } finally {
            readinessScope = null;
        }
    };
}

module.exports = { equipmentCandidate, equipmentItemBetter, RATE_MODEL_VERSION, DIRECT_FAILURE_RESOLVE_LIMIT, PARTY_ROUTE_FAILURE_ATTEMPT_LIMIT, gradeForLevel, isCraftService, roleFor, itemScore, isRealCatalogItem, suitable, considerable, isSlotUpgrade, combatReadiness, progressionPriceCap, operationalAdenaReserve, equippedSlotsFor, equipInventoryUpgrades, preferredTarget, preferredDropTarget, preferredNoGradeTarget, marketOfferForTarget, marketPlanForTarget, fundedMarketPlanForTarget, marketRecoveryPlanForTarget, staticNpcUpgradePlan, staticNpcKitAdequate, npcWeaponBridgePlan, npcEquipmentBridgePlan, equipmentBridgeReason, itemDropChance, itemDropYield, sourceIndexFor, partyNeedForSource, partyNeedReasonForSource, soloSafeForSource, sourceEffort, sourceWithinVoluntaryHuntBand, bestSourceForState, bestSourceForPlan, safeFallbackForPlan, retargetPlanSource, replacementPlanFor, sourceForItem, farmSourceForMaterial, missingMaterials, directPlanFailure, partyRouteFailure, abandonAcquisition, replanContextFor, levelingRecoveryFor, rateProfileSignature, withinExpectedKillLimit, isBotEligibleSourceNpcId, isPlanSourceEligible, isPlanSourceViableForState, isClanOwnedPlan, equipmentTargetFulfilled, clanGoalPlanLocked, clanPlanKeptAgainst, sourceFloorsBelow, finalizePlan, planFor, shouldFinishPreviousPlan, scoreSpot, sameObjective };

// One decision outside this module (a wish review) that judges a bot against
// many sources shares its readiness the same way.
function withReadiness(fn) {
    return readinessScoped(fn)();
}
module.exports.withReadiness = withReadiness;
module.exports.acquisitionTargetAllowed = acquisitionTargetAllowed;
module.exports.sourceCacheSize = sourceCacheSize;
module.exports.sourceYieldReaderFor = sourceYieldReaderFor;
module.exports.sourceFacts = sourceFacts;
module.exports.sourceFactInputs = sourceFactInputs;
module.exports.sourceRouteReader = sourceRouteReader;
module.exports.sourceGround = sourceGround;
module.exports.sourceShotFlipCount = () => sourceShotFlips;

// Only the exports that judge a bot against several sources share readiness.
for (const name of ['preferredTarget', 'preferredDropTarget', 'preferredNoGradeTarget', 'staticNpcUpgradePlan',
    'staticNpcKitAdequate', 'npcWeaponBridgePlan', 'npcEquipmentBridgePlan', 'sourceEffort', 'bestSourceForState',
    'bestSourceForPlan', 'safeFallbackForPlan', 'retargetPlanSource', 'replacementPlanFor', 'sourceForItem',
    'farmSourceForMaterial', 'planFor']) {
    module.exports[name] = readinessScoped(module.exports[name]);
}
